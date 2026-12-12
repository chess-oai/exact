//! Subprocess `DataSource` proxy to `exact-js-bake --web-ts` (expo/exact#3608).
//! Keeps `exact-logic-bake` independent of Hermes so Rust-only web builds never
//! link or fetch Hermes, while enforcing a hard wall-clock backstop over the
//! child's interruptible Hermes deadline.

use exact_logic::exact_plan::Value;
use exact_runner::failure::FailureCode;
use exact_runner::{Answer, DataError, DataSource, InFlight, Request, Store, Target};
use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

const INIT_BACKSTOP: Duration = Duration::from_secs(30);
const CALL_BACKSTOP: Duration = Duration::from_secs(10);

pub(crate) struct TsProxy {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Result<String, String>>,
    reader: Option<std::thread::JoinHandle<()>>,
    app_id: String,
    grants: String,
    ambient: (bool, bool),
    fatal: Rc<RefCell<Option<String>>>,
}

impl Drop for TsProxy {
    fn drop(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
    }
}

fn decode_bytes(v: &Json) -> Result<Vec<u8>, String> {
    let arr = v.as_array().ok_or("ts proxy: expected byte array")?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let b = item
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .ok_or("ts proxy: byte out of range")?;
        out.push(b);
    }
    Ok(out)
}

fn encode_target(target: Option<Target>) -> Json {
    match target {
        None => Json::Null,
        Some(Target::Resource(row)) => json!({"kind": "resource", "row": row}),
        Some(Target::Mutation(row)) => json!({"kind": "mutation", "row": row}),
        Some(Target::Sent(row, send)) => json!({"kind": "sent", "row": row, "send": send}),
    }
}

fn decode_error(reply: &Json) -> DataError {
    let message = reply["message"]
        .as_str()
        .unwrap_or("TypeScript source failed")
        .to_owned();
    match reply["variant"].as_str() {
        Some("unknown") => DataError::UnknownSource(message),
        Some("bad_args") => DataError::BadArguments(message),
        Some("deferred") => DataError::DeferredAtBake {
            message,
            warning: reply["warning"].as_bool().unwrap_or(false),
            fact: reply["fact"].as_bool().unwrap_or(false),
        },
        Some("interface") => DataError::Interface(message),
        Some("failed") => {
            let code = reply["code"]
                .as_str()
                .and_then(FailureCode::from_name)
                .unwrap_or(FailureCode::Error);
            let reason = reply["reason"].as_str().unwrap_or("").to_owned();
            DataError::Failed(code, message, reason)
        }
        Some("overrun") => DataError::Overrun(message),
        _ => DataError::Unavailable(message),
    }
}

impl TsProxy {
    pub(crate) fn spawn(
        runner: &Path,
        script: &Path,
        plan: &Path,
        fatal: Rc<RefCell<Option<String>>>,
    ) -> Result<Self, String> {
        let mut child = Command::new(runner)
            .arg("--web-ts")
            .arg(script)
            .arg(plan)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("{}: {e}", runner.display()))?;
        let stdin = child.stdin.take().ok_or("ts proxy stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("ts proxy stdout unavailable")?;
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.to_string()));
                        break;
                    }
                }
            }
        });
        let mut proxy = Self {
            child,
            stdin: Some(stdin),
            lines: rx,
            reader: Some(reader),
            app_id: String::new(),
            grants: String::new(),
            ambient: (false, false),
            fatal,
        };
        let hello = proxy.recv_json("module initialization", INIT_BACKSTOP)?;
        if !hello["ok"].as_bool().unwrap_or(false) {
            return Err(hello["error"]
                .as_str()
                .unwrap_or("app.ts module initialization failed")
                .to_owned());
        }
        proxy.app_id = hello["appId"]
            .as_str()
            .ok_or("ts proxy handshake missing appId")?
            .to_owned();
        proxy.grants = hello["grants"]
            .as_str()
            .ok_or("ts proxy handshake missing grants")?
            .to_owned();
        proxy.update_ambient(&hello["ambient"]);
        Ok(proxy)
    }

    pub(crate) fn reset(&mut self) -> Result<(), String> {
        let reply = self.exchange(&json!({"op": "reset"}), "module reset")?;
        self.ambient = (false, false);
        self.update_ambient(&reply["ambient"]);
        Ok(())
    }

    fn kill_now(&mut self) {
        self.stdin.take();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn record_fatal(&mut self, msg: String) -> String {
        let mut slot = self.fatal.borrow_mut();
        if slot.is_none() {
            *slot = Some(msg.clone());
        }
        let kept = slot.clone().unwrap_or(msg);
        drop(slot);
        self.kill_now();
        kept
    }

    fn protocol_err(&mut self, msg: String) -> DataError {
        DataError::Interface(self.record_fatal(msg))
    }

    fn recv_json(&mut self, op: &str, timeout: Duration) -> Result<Json, String> {
        let line = match self.lines.recv_timeout(timeout) {
            Ok(Ok(line)) => line,
            Ok(Err(e)) => {
                let msg = format!("ts proxy read failed during {op}: {e}");
                return Err(self.record_fatal(msg));
            }
            Err(RecvTimeoutError::Timeout) => {
                let msg = format!(
                    "app.ts {op} exceeded the {} ms web-bake deadline",
                    timeout.as_millis()
                );
                return Err(self.record_fatal(msg));
            }
            Err(RecvTimeoutError::Disconnected) => {
                let msg = format!("ts proxy exited unexpectedly during {op}");
                return Err(self.record_fatal(msg));
            }
        };
        serde_json::from_str(&line).map_err(|e| {
            let msg = format!("ts proxy invalid JSON during {op}: {e}");
            self.record_fatal(msg)
        })
    }

    fn exchange(&mut self, req: &Json, op: &str) -> Result<Json, String> {
        let Some(stdin) = self.stdin.as_mut() else {
            let msg = format!("ts proxy closed before {op}");
            return Err(self.record_fatal(msg));
        };
        if let Err(e) = writeln!(stdin, "{req}").and_then(|_| stdin.flush()) {
            let msg = format!("ts proxy write failed during {op}: {e}");
            return Err(self.record_fatal(msg));
        }
        let reply = self.recv_json(op, CALL_BACKSTOP)?;
        if !reply["ok"].as_bool().unwrap_or(false) {
            let msg = reply["error"]
                .as_str()
                .unwrap_or("ts proxy error")
                .to_owned();
            return Err(self.record_fatal(msg));
        }
        if reply["kind"].as_str() == Some("timeout") {
            let msg = reply["message"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| format!("app.ts {op} exceeded the web-bake deadline"));
            return Err(self.record_fatal(msg));
        }
        Ok(reply)
    }

    fn update_ambient(&mut self, v: &Json) {
        if let Some(arr) = v.as_array().filter(|a| a.len() == 2) {
            self.ambient.0 |= arr[0].as_bool().unwrap_or(false);
            self.ambient.1 |= arr[1].as_bool().unwrap_or(false);
        }
    }

    fn call_answer(
        &mut self,
        target: Option<Target>,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        let snapshot: Vec<Json> = store
            .snapshot()
            .into_iter()
            .map(|(k, v)| json!([k, v]))
            .collect();
        let req = json!({
            "op": "answer",
            "target": encode_target(target),
            "source": source,
            "args": Value::list(args.to_vec()).to_bytes(),
            "snapshot": snapshot,
            "clockMs": store.clock_ms(),
            "epochAtZero": store.epoch_at_zero(),
            "call": store.call(),
        });
        let op = format!("source `{source}`");
        let reply = self.exchange(&req, &op).map_err(DataError::Unavailable)?;
        self.update_ambient(&reply["ambient"]);
        if let Some(writes) = reply["writes"].as_array() {
            for w in writes {
                let name = match w["name"].as_str() {
                    Some(name) => name,
                    None => return Err(self.protocol_err("ts proxy write missing name".into())),
                };
                let durable = w["durable"].as_bool().unwrap_or(false);
                if w["value"].is_null() {
                    let res = if durable {
                        store.forget_durable(name)
                    } else {
                        store.forget(name)
                    };
                    res.map_err(DataError::from)?;
                } else {
                    let bytes = match decode_bytes(&w["value"]) {
                        Ok(b) => b,
                        Err(e) => return Err(self.protocol_err(e)),
                    };
                    let text = match std::str::from_utf8(&bytes) {
                        Ok(t) => t,
                        Err(e) => {
                            return Err(self.protocol_err(format!("ts proxy write non-utf8: {e}")))
                        }
                    };
                    let res = if durable {
                        store.set_durable(name, text)
                    } else {
                        store.set(name, text)
                    };
                    res.map_err(DataError::from)?;
                }
            }
        }
        if let Some(obs) = reply["obs"].as_array().filter(|a| a.len() >= 4) {
            let reads = obs[0].as_u64().unwrap_or(0) as usize;
            let draws = obs[1].as_u64().unwrap_or(0) as usize;
            let clocks = obs[2].as_u64().unwrap_or(0) as usize;
            let natives = obs[3].as_u64().unwrap_or(0) as usize;
            let facts = obs.get(4).and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            store.observe_entropy_draws(draws);
            store.observe_fact_reads(facts);
            store.observe_clock_reads(clocks);
            store.observe_native_calls(natives);
            let extra_reads = reads
                .saturating_sub(draws.saturating_add(facts).saturating_add(natives))
                .min(65_536);
            for _ in 0..extra_reads {
                store.observe_external_read();
            }
        }
        if let Some(keys) = reply["readKeys"].as_array() {
            let names: Vec<String> = keys
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            store.observe_read_keys(&names);
        }
        if reply["unkeyedRead"].as_bool().unwrap_or(false) {
            store.observe_unkeyed_secret_read();
        }
        if let Some(keys) = reply["writtenKeys"].as_array() {
            let names: Vec<String> = keys
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            store.observe_written_keys(&names);
        }
        if reply["unkeyedWrite"].as_bool().unwrap_or(false) {
            store.observe_unkeyed_secret_write();
        }
        match reply["kind"].as_str() {
            Some("now") => {
                let bytes = match decode_bytes(&reply["value"]) {
                    Ok(b) => b,
                    Err(e) => return Err(self.protocol_err(e)),
                };
                let value = match Value::from_bytes(&bytes) {
                    Ok(v) => v,
                    Err(e) => return Err(self.protocol_err(format!("ts proxy value: {e:?}"))),
                };
                Ok(Answer::Now(value))
            }
            Some("later") => {
                let url = reply["url"].as_str().unwrap_or("");
                let mut req = Request::get(url);
                req.continuation = reply["continuation"].as_u64();
                Ok(Answer::Later(req))
            }
            Some("err") => Err(decode_error(&reply)),
            other => Err(self.protocol_err(format!("ts proxy unknown answer kind: {other:?}"))),
        }
    }
}

impl DataSource for TsProxy {
    fn app_id(&self) -> &str {
        &self.app_id
    }

    fn grants(&self) -> &str {
        &self.grants
    }

    fn ambient_taint(&self, _source: &str) -> (bool, bool) {
        self.ambient
    }

    fn render_web(&mut self, _render: Option<std::sync::Arc<exact_runner::RenderWeb>>) {
        let _ = self.exchange(&json!({"op": "render_web"}), "render_web");
    }

    fn discard(&mut self, token: u64) {
        let _ = self.exchange(&json!({"op": "discard", "token": token}), "discard");
    }

    fn forgotten(&mut self, _store: &Store, _in_flight: &[InFlight<'_>]) {
        let _ = self.exchange(&json!({"op": "forgotten"}), "forgotten");
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        let req = json!({
            "op": "query",
            "source": source,
            "args": Value::list(args.to_vec()).to_bytes(),
        });
        let op = format!("source `{source}`");
        let reply = self.exchange(&req, &op).map_err(DataError::Unavailable)?;
        self.update_ambient(&reply["ambient"]);
        match reply["kind"].as_str() {
            Some("now") => {
                let bytes = match decode_bytes(&reply["value"]) {
                    Ok(b) => b,
                    Err(e) => return Err(self.protocol_err(e)),
                };
                match Value::from_bytes(&bytes) {
                    Ok(v) => Ok(v),
                    Err(e) => Err(self.protocol_err(format!("ts proxy value: {e:?}"))),
                }
            }
            Some("err") => Err(decode_error(&reply)),
            other => Err(self.protocol_err(format!("ts proxy unknown query kind: {other:?}"))),
        }
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.call_answer(None, store, source, args)
    }

    fn answer_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.call_answer(Some(target), store, source, args)
    }
}

/// Shared handle to a running [`TsProxy`] child so each web-bake launch pass
/// can compose a fresh [`exact_data::Mixed`] instance after [`TsProxy::reset`]
/// without respawning `exact-js-bake` or recompiling bytecode.
pub(crate) struct TsProxyHandle {
    inner: Rc<RefCell<TsProxy>>,
    app_id: Rc<str>,
    grants: Rc<str>,
}

impl TsProxyHandle {
    pub(crate) fn new(inner: Rc<RefCell<TsProxy>>) -> Self {
        let (app_id, grants) = {
            let proxy = inner.borrow();
            (Rc::from(proxy.app_id()), Rc::from(proxy.grants()))
        };
        Self {
            inner,
            app_id,
            grants,
        }
    }
}

impl DataSource for TsProxyHandle {
    fn app_id(&self) -> &str {
        &self.app_id
    }

    fn grants(&self) -> &str {
        &self.grants
    }

    fn ambient_taint(&self, source: &str) -> (bool, bool) {
        self.inner.borrow().ambient_taint(source)
    }

    fn render_web(&mut self, render: Option<std::sync::Arc<exact_runner::RenderWeb>>) {
        self.inner.borrow_mut().render_web(render);
    }

    fn discard(&mut self, token: u64) {
        self.inner.borrow_mut().discard(token);
    }

    fn forgotten(&mut self, store: &Store, in_flight: &[InFlight<'_>]) {
        self.inner.borrow_mut().forgotten(store, in_flight);
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        self.inner.borrow_mut().query(source, args)
    }

    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.inner.borrow_mut().answer(store, source, args)
    }

    fn answer_for(
        &mut self,
        target: Target,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.inner
            .borrow_mut()
            .answer_for(target, store, source, args)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use contract::web_bake::{self, BakeOptions};
    use exact_data::Mixed;
    use std::os::unix::fs::PermissionsExt;

    struct RustOk;
    impl DataSource for RustOk {
        fn app_id(&self) -> &str {
            "test.proxy"
        }
        fn grants(&self) -> &str {
            "net.fetch https://example.test\n"
        }
        fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(s.into()))
        }
        fn answer(&mut self, _: &mut Store, s: &str, _: &[Value]) -> Result<Answer, DataError> {
            match s {
                "rustLive" => Ok(Answer::Later(Request::get("https://example.test/live"))),
                "rustSeed" => Ok(Answer::Now(Value::str("seed"))),
                _ => Err(DataError::UnknownSource(s.into())),
            }
        }
    }

    #[test]
    fn non_timeout_proxy_failures_abort_mixed_bake_instead_of_deferring() {
        let src = "component App
  resource label = tsLabel() as shape string
  resource shop = rustLive() as shape string else rustSeed()
  view
    column
      text label
      text shop
";
        let plan = contract::compile(src).unwrap();
        let dir = std::env::temp_dir().join(format!("exact-ts-proxy-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dummy = dir.join("dummy");
        std::fs::write(&dummy, b"").unwrap();
        let hello = r#"{"ok":true,"appId":"test.proxy","grants":"","ambient":[false,false]}"#;

        for (name, second_line, expected) in [
            (
                "disconnect",
                "",
                "exited unexpectedly during source `tsLabel`",
            ),
            (
                "bad-json",
                "printf 'not-json\\n'",
                "invalid JSON during source `tsLabel`",
            ),
            (
                "ok-false",
                r#"printf '{"ok":false,"error":"proxy boom"}\n'"#,
                "proxy boom",
            ),
            (
                "bad-kind",
                r#"printf '{"ok":true,"kind":"mystery"}\n'"#,
                "unknown answer kind",
            ),
        ] {
            let script = dir.join(format!("fake-{name}.sh"));
            std::fs::write(
                &script,
                format!("#!/bin/sh\nprintf '%s\\n' '{hello}'\nread -r _line\n{second_line}\n"),
            )
            .unwrap();
            let mut perms = std::fs::metadata(&script).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&script, perms).unwrap();

            let fatal = Rc::new(RefCell::new(None));
            let proxy = Rc::new(RefCell::new(
                TsProxy::spawn(&script, &dummy, &dummy, Rc::clone(&fatal)).unwrap(),
            ));
            let rust_sources = vec!["rustLive".to_owned(), "rustSeed".to_owned()];
            let err = web_bake::bake_with_options(
                plan.clone(),
                || {
                    Mixed::new(
                        TsProxyHandle::new(Rc::clone(&proxy)),
                        RustOk,
                        &["tsLabel"],
                        &["rustLive", "rustSeed"],
                    )
                    .map_err(|e| format!("{e}"))
                },
                BakeOptions {
                    rust_sources: Some(&rust_sources),
                    validate_only: true,
                    fatal: Some(Rc::clone(&fatal)),
                    ..BakeOptions::default()
                },
            )
            .unwrap_err();
            assert!(err.contains(expected), "{name}: got {err:?}");
            assert!(
                fatal
                    .borrow()
                    .as_deref()
                    .is_some_and(|m| m.contains(expected)),
                "{name}: fatal cell = {:?}",
                fatal.borrow()
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ts_proxy_resets_ambient_taint_between_launches() {
        let dir = std::env::temp_dir().join(format!("exact-ts-proxy-reset-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let dummy = dir.join("dummy");
        std::fs::write(&dummy, b"").unwrap();
        let script = dir.join("fake-reset.sh");
        let hello = r#"{"ok":true,"appId":"test.proxy","grants":"","ambient":[true,false]}"#;
        let reset_reply = r#"{"ok":true,"appId":"test.proxy","grants":"","ambient":[false,false]}"#;
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s\\n' '{hello}'\nread -r line\ncase \"$line\" in *'\"op\":\"reset\"'*) printf '%s\\n' '{reset_reply}' ;; *) printf '%s\\n' '{{\"ok\":false,\"error\":\"expected reset\"}}' ;; esac\n"
            ),
        )
        .unwrap();
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();

        let fatal = Rc::new(RefCell::new(None));
        let mut proxy = TsProxy::spawn(&script, &dummy, &dummy, Rc::clone(&fatal)).unwrap();
        assert_eq!(proxy.ambient_taint("any"), (true, false));
        proxy.reset().unwrap();
        assert_eq!(proxy.ambient_taint("any"), (false, false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
