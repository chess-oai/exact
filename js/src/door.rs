//! The one door from the module into Rust (`__exact_host`), and the
//! malloc'd strings it hands back.
use super::{crypto, pure, wire, HostState};
use std::ffi::{c_char, c_void};

pub(crate) fn fetch(
    state: &mut HostState,
    ticket: &str,
    wire: &str,
    body: Option<&[u8]>,
) -> Result<Option<String>, String> {
    let ticket = ticket
        .parse::<u64>()
        .map_err(|_| "fetch: a ticket that is not a number")?;
    let (request, same) = wire::request_from_json(wire, body).map_err(|e| format!("fetch: {e}"))?;
    if let Some(r) = state.render.as_ref().filter(|_| same) {
        r.same_origin_fetches.lock().unwrap().insert(ticket);
    }
    state.requests.push((ticket, request));
    Ok(None)
}

/// The one door from the module into Rust (`__exact_host` in the prelude).
///
/// # Safety
/// Called by the shim on the engine's thread with `ctx` the `HostState` the
/// engine was created with, and `a`/`b` valid for `a_len`/`b_len` bytes for
/// the call. The strings carry their lengths, not a terminator: a JavaScript
/// string may hold U+0000.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe extern "C" fn host_door(
    ctx: *mut c_void,
    op: u32,
    a: *const c_char,
    a_len: usize,
    b: *const c_char,
    b_len: usize,
    out: *mut *mut c_char,
    out_len: *mut usize,
) -> i32 {
    let state = &mut *(ctx as *mut HostState);
    let a = String::from_utf8_lossy(std::slice::from_raw_parts(a as *const u8, a_len));
    let b = String::from_utf8_lossy(std::slice::from_raw_parts(b as *const u8, b_len));
    let reply: Result<Option<String>, String> = match op {
        #[cfg(all(test, exact_js_engine))]
        254 => {
            super::feed_seam_tests::mark(&a);
            Ok(None)
        }
        op if state.refused_ops.contains(&op) => Err(format!("__exact_host: no op {op}")),
        1 => fetch(state, &a, &b, None),
        // A locked presence name throws `InvalidAccessError` (LLP 1133.010 D5).
        2 => match state.store {
            Some(s) => (*s)
                .read(&a)
                .map(|v| v.map(str::to_string))
                .map_err(store_error),
            // An absence it cannot know would read as "nothing kept" (a
            // signed-out session): refused as a write is (LLP 1146 D3).
            None if state.between_answers => Err(no_store("store.get")),
            None => Ok(None),
        },
        3 => match state.store {
            Some(s) => (*s).set(&a, &b).map(|_| None).map_err(|e| match e {
                exact_runner::StoreError::NotSupported(_) => store_error(e),
                e => format!("store.set: {e:?}"),
            }),
            None if state.between_answers => Err(no_store("store.set")),
            None => Err("store.set: no store at bake".into()),
        },
        4 => match state.store {
            Some(s) => (*s)
                .forget(&a)
                .map(|_| None)
                .map_err(|e| format!("store.forget: {e:?}")),
            None if state.between_answers => Err(no_store("store.forget")),
            None => Err("store.forget: no store at bake".into()),
        },
        // Storage's availability, as the prelude's refusal code (kanban
        // F28): none at bake or in a validation pass (the device answers what
        // either leaves pending); none for a drive that names no scratch
        // store; none where the host configured no directories.
        5 if b == "admitReadRange" => super::storage::admit_read_range(&state.io_grants, &a),
        5 => match state.store {
            Some(store) => {
                // A read even at bake: the build compiles no answer that tried.
                (*store).observe_external_read();
                if state.deferring() {
                    Err("bake".into())
                } else {
                    // `a` is the path a file operation names: a document
                    // needs no app storage, as for a Rust source; nor does a
                    // `home:` or `bundle:` path (LLP 1133.007 D6).
                    let document = (state.documents && a.starts_with("doc:/"))
                        || a.starts_with("home:/")
                        || a.starts_with("bundle:/")
                        || ibex2::stdlib::fs::is_known_folder(&a);
                    super::storage::refusal(true, state.storage || document, state.agent.is_some())
                }
            }
            // No answer's store: a background round (LLP 1097 D5) or a
            // let-go chain (splitter rough 7). Storage is live, with the
            // same refusal codes as an answer's call, not the bake's.
            None if state.between_answers => {
                let document = (state.documents && a.starts_with("doc:/"))
                    || a.starts_with("home:/")
                    || a.starts_with("bundle:/")
                    || ibex2::stdlib::fs::is_known_folder(&a);
                super::storage::refusal(
                    !state.deferring(),
                    state.storage || document,
                    state.agent.is_some(),
                )
            }
            None => Err("bake".into()),
        },
        6 => {
            if a == "kind" {
                // A native executor can always link a module; no read.
                Ok(Some("native".into()))
            } else if a == "available" {
                // Only a linked, configured module: false at bake, validation, agent, or unlinked.
                if let Some(store) = state.store {
                    (*store).observe_fact();
                }
                Ok((state.native.is_some() || state.hosted).then(|| "native".into()))
            } else if a == "watch" {
                // The answer watches a device topic; its announcement asks
                // the answer again (LLP 1016.002).
                if let Some(store) = state.store {
                    (*store).observe_topic(&b);
                }
                Ok(None)
            } else if a == "announce" {
                // A durable write the app's other sessions are told of (LLP
                // 1030.004 D2). With no store (between answers) the prelude
                // keeps it for the next call that has one.
                Ok(state.store.map(|store| {
                    (*store).announce_topic(&b);
                    "announced".into()
                }))
            } else if a == "kept" {
                // What the app keeps across launches (LLP 1069.010.000 D5):
                // the device's, and a candidate on trial changes none of it.
                if let Some(store) = state.store {
                    (*store).observe_external_read();
                }
                if state.baking || (state.validating && !b.is_empty()) {
                    Err("bake".into())
                } else {
                    super::storage::kept(state.kept, &mut state.replacing, &b)
                }
            } else if a == "later" {
                Ok(state.later.then(|| "later".into()))
            } else {
                if let Some(store) = state.store {
                    (*store).observe_native_call();
                }
                // A synchronous package read belongs to the host, even when
                // the app has a native data module of its own.
                let parsed = serde_json::from_str::<serde_json::Value>(&b).ok();
                let sync_form = parsed.as_ref().and_then(exact_runner::Native::sync_form);
                let extension = state.hosted_call.is_some() && sync_form.is_some();
                let deferring = state.deferring();
                match (&mut state.native, state.store) {
                    // Bake and candidate validation link no live app module:
                    // the prelude throws storage's `code: 'bake'` refusal so
                    // validation defers the resource until live activation
                    // adopts the module (LLP 1067 D4, #2470).
                    _ if deferring => Err("bake".into()),
                    (_, Some(store)) if extension => {
                        // A clipboard write-order reservation checks origin and any resolved
                        // `app:/` read paths before taking an Android sequence ticket, so a
                        // tool, wake, or ungranted-path call never supersedes an admitted write
                        // (LLP 1133.006 D2). Refused calls skip reservation and fall through to
                        // normal runner admission for the exact error and journal entry.
                        let skip = sync_form == Some(("clipboard", "writeOrder")) && {
                            let args = parsed.as_ref().map(|v| &v["args"]);
                            let checking = args
                                .and_then(|a| a["order"].as_str())
                                .is_some_and(|o| !o.is_empty());
                            !checking && {
                                let denied_path = args
                                    .and_then(|a| a["paths"].as_array())
                                    .is_some_and(|paths| {
                                        paths.iter().any(|p| {
                                            p.as_str().is_none_or(|path| {
                                                !super::storage::admit_app_read(
                                                    &state.io_grants,
                                                    path,
                                                )
                                            })
                                        })
                                    });
                                !(*store).app_origin() || denied_path
                            }
                        };
                        if skip {
                            Ok(Some(r#"{"skip":true}"#.into()))
                        } else {
                            let call = state.hosted_call.as_ref().expect("checked above");
                            call(b.as_bytes())
                                .map(|reply| Some(String::from_utf8_lossy(&reply).into_owned()))
                        }
                    }
                    (Some(module), Some(_)) => exact_js_value::json::parse(b.as_bytes())
                        .map(serde_json::Value::from)
                        .map_err(|error| error.to_string())
                        .and_then(|request| module.call(&request))
                        .map(|reply| Some(reply.to_string())),
                    // The host's app module, on this thread (LLP 1067.000 D9).
                    (None, Some(_)) if state.hosted => match &state.hosted_call {
                        Some(call) => call(b.as_bytes())
                            .map(|reply| Some(String::from_utf8_lossy(&reply).into_owned())),
                        None => Err("the app's module answers no native.call".into()),
                    },
                    _ if state.between_answers => Err(no_store("native.call")),
                    (None, Some(_)) => Err(
                        "NotSupportedError: no app native module is installed for native.call"
                            .into(),
                    ),
                    _ => Err(
                        "native storage is unavailable during bake or in an unconfigured host"
                            .into(),
                    ),
                }
            }
        }
        7 => pure::call(&a, &b).map(Some),
        // The answer drew randomness (LLP 1069.005 D2, LLP 1195.000 D2.3/D2.5):
        // `a == "ambient"` is `Math.random()`, which also latches module-sticky
        // entropy taint even when no store is attached (module init).
        8 if a != "ambient"
            && state.store.is_none()
            && state.between_answers
            && !state.in_background =>
        {
            Err(no_store("crypto"))
        }
        8 => {
            if a == "ambient" {
                state.module_tainted_entropy = true;
            }
            if let Some(store) = state.store {
                (*store).observe_entropy();
            }
            Ok(None)
        }
        9 => wire::canvas_measure(state.canvas.as_ref(), &a).map(Some),
        // Under the agent, `b` bytes of its repeatable stream as hex; else
        // nothing, and the draw is the OS's (LLP 1069.005 D2b).
        11 => {
            let wanted = b.parse::<usize>().unwrap_or(0).min(65_536);
            // Said once, at the first draw of any bytes (the prelude's probe at load asks for none): a
            // drive against a server that remembers a client (a session id it drew) meets the same
            // client at every launch, and nothing else shows why.
            if let Some(seed) = state.agent_unsaid.take_if(|_| wanted > 0) {
                state.journal.push(format!("crypto: the driver seeds this launch's randomness (seed {seed}), so each launch at that seed draws the same bytes; --seed <n> draws others (LLP 1069.005 D2b)"));
            }
            Ok(state.agent.as_mut().map(|stream| {
                let mut bytes = vec![0; wanted];
                stream.fill(&mut bytes);
                crypto::hex(&bytes)
            }))
        }
        10 => Ok(wire::canvas_image(state.canvas.as_ref(), &a)),
        // Whether this host listens (LLP 1133.005 §8): the desktop's, where
        // the prelude installs `exactListen`.
        12 if a == "listen" => {
            Ok(cfg!(any(target_os = "macos", target_os = "linux")).then(|| "1".into()))
        }
        // Whether this is a bake: the prelude marks a stream's refused
        // options there, as storage's refusal is (LLP 1016.000 D11).
        12 if a == "bake" => Ok(state.baking.then(|| "1".into())),
        12 if a == "host" || a == "process" => {
            if let Some(s) = state
                .store
                .filter(|_| a == "process" || state.render.is_none() || state.deferring())
            {
                (*s).observe_fact();
            }
            let live = state.store.is_some() && !state.deferring();
            Ok(live.then(|| match (a.as_ref(), state.render.is_some()) {
                ("host", true) => "web".into(),
                ("host", false) => "native".into(),
                (_, true) => "render".into(),
                (_, false) => exact_data::crypto::process_id(state.agent_seed),
            }))
        }
        12 if a == "render-origin" => Ok(state.render.as_ref().map(|r| {
            if let Some(s) = state.store.filter(|_| b == "1") {
                (*s).observe_fact();
            }
            r.origin.clone().unwrap_or_default()
        })),
        12 if a == "render-base" => Ok(state.render.as_ref().and_then(|r| r.url.clone())),
        // A render's default locale (`render_web`), which the prelude gives a
        // formatter that names none; elsewhere none, and the engine's own is
        // the platform's.
        12 if a == "locale" => Ok(state.render.is_some().then(|| {
            if state.language.is_empty() {
                "en-US".into()
            } else {
                state.language.clone()
            }
        })),
        // Under the agent, the session's IANA time zone (default UTC) so
        // omitted-zone `Intl.DateTimeFormat` and `Date.prototype.toLocale*String`
        // follow it even where the engine's ICU ignores `TZ` (Android).
        12 if a == "timeZone" => Ok((state.agent.is_some()
            || std::env::var("EXACT_AGENT").as_deref() == Ok("1"))
        .then(|| {
            std::env::var("EXACT_AGENT_TIME_ZONE")
                .ok()
                .filter(|z| !z.is_empty())
                .unwrap_or_else(|| "UTC".into())
        })),
        12 => Ok(crypto::auth_callback(state, &a)),
        // A journal line the runtime writes (LLP 1097 D8): a failed or
        // refused storage operation, an unhandled rejection. `logs` reads
        // it as it is, where `console` lines are marked as the app's.
        13 => {
            state.journal.push(a.into_owned());
            Ok(Some("1".into()))
        }
        // A socket operation a mutation's source or a mapper call staged
        // (14), or a turn of an answer sent (17), on the stream of fetch
        // ticket `a` (LLP 1016.000 D7 and its amendment of 2026-10-18;
        // `socket.rs`).
        14 | 17 => match (a.parse::<u64>(), super::socket::op_from_json(&b)) {
            (Ok(ticket), Ok(sent)) if op == 17 => {
                state.answer_ops.push((ticket, sent));
                Ok(None)
            }
            (Ok(ticket), Ok(staged)) => {
                state.socket_ops.push((ticket, staged));
                Ok(None)
            }
            (Err(_), _) => Err("socket: a ticket that is not a number".into()),
            (_, Err(e)) => Err(e),
        },
        // Turn-start socket snapshot for stream ticket `a` (D7, #3003):
        // `b == ""` -> buffered bytes (+ this turn's answer ops);
        // `b == "messages"` -> buffered outbound data frames (+ this turn's answer ops);
        // `b == "open"` -> `"1"` if the runner still holds `ticket` open (`ready_state == 1`), else `"0"`.
        15 => Ok(Some({
            let ticket = a.parse::<u64>().ok();
            let entry = state
                .socket_buffered
                .iter()
                .find(|(s, ..)| Some(*s) == ticket);
            if b == "open" {
                if ticket.is_some_and(|t| state.socket_closed.contains(&t)) {
                    "0".to_string()
                } else {
                    "1".to_string()
                }
            } else if b == "messages" {
                let start = entry.map_or(0, |(.., msgs)| *msgs as u64);
                let handed = (state.answer_ops.iter())
                    .filter(|(t, op)| Some(*t) == ticket && op.is_data_frame())
                    .count() as u64;
                start.saturating_add(handed).to_string()
            } else {
                let start = entry.map_or(0, |(_, buffered, _)| *buffered);
                let handed = (state.answer_ops.iter())
                    .filter(|(t, _)| Some(*t) == ticket)
                    .map(|(_, op)| op.size() as u64);
                (start + handed.sum::<u64>()).to_string()
            }
        })),
        // A fetch the module withdrew before it was handed out (D7: a
        // mutation that also sent on a socket; or one the app aborted).
        16 => {
            let ticket = a.parse::<u64>().ok();
            if let Some(t) = ticket {
                state.bodies.discard(t);
            }
            state.requests.retain(|(t, _)| Some(*t) != ticket);
            Ok(None)
        }
        // A presence name's occupancy, never its value (LLP 1133.010 D5): a
        // value is kept, locked or not (18); kept locked or awaiting the move
        // (19); this device keeps locked secrets now (20). Each a device read.
        18..=20 if state.store.is_none() && state.between_answers => Err(no_store(match op {
            18 => "store.has",
            19 => "store.locked",
            _ => "store.protect",
        })),
        18 => match state.store {
            Some(s) => (*s)
                .try_has(&a)
                .map(|yes| Some(if yes { "1" } else { "0" }.to_string()))
                .map_err(store_error),
            None => Ok(None),
        },
        19..=20 => Ok(state.store.map(|s| {
            let yes = match op {
                19 => (*s).locked(&a),
                _ => {
                    (*s).observe_external_read();
                    (*s).presence_capable()
                }
            };
            if yes { "1" } else { "0" }.to_string()
        })),
        // The runner's clock as this call began, ms: when a timer the answer
        // arms is due (time.js `timers`). None at bake.
        21 => Ok(state.store.map(|s| (*s).clock_ms().to_string())),
        // Module work's state (LLP 1146 D2, module-work.js `__exact_module_work`):
        // what may still settle a waiting answer.
        22 => match serde_json::from_str::<serde_json::Value>(&b) {
            Ok(v) => {
                state.module_outstanding = v["outstanding"].as_u64().unwrap_or(0) as usize;
                Ok(None)
            }
            Err(e) => Err(format!("module work state: {e}")),
        },
        // A handed-out fetch the app aborted: the runner cancels its request
        // and resumes the answer that awaits it (`Module::take_aborted`).
        23 => match a.parse::<u64>() {
            Ok(ticket) => {
                state.aborted.push(ticket);
                Ok(None)
            }
            Err(_) => Err("abort: a ticket that is not a number".into()),
        },
        27 => {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if id < (1 << 53) {
                Ok(Some(id.to_string()))
            } else {
                Err("data module request ids exhausted".into())
            }
        }
        24 | 26 if state.baking || state.validating || state.readonly_secrets => Err(
            "shared secrets are unavailable during bake, validation, or a read-only snapshot"
                .into(),
        ),
        24..=26 => state.secrets.door(op, &a, &b, state.store.map(|s| &mut *s)),
        // A setting a launch may give (LLP 1153.002 D2): the launch's value
        // for the name `a`, which the bundle's launch module asks for.
        28 => Ok(super::launch::value(state, &a)),
        // A fetch an error event's listener made (LLP 1175 D3): its request
        // goes out as a report, not with an answer. `b` is "1" when the
        // listener interrupted the turn the engine runs now, whose reporter
        // it then takes; else no answer's.
        29 => {
            let ticket = a.parse::<u64>().ok();
            match state.requests.iter().position(|(t, _)| Some(*t) == ticket) {
                Some(at) => {
                    let (ticket, request) = state.requests.remove(at);
                    let by = match (&*b, state.turn) {
                        ("1", Some(by)) => by,
                        _ => exact_runner::Reporter::None,
                    };
                    state.reports.push((ticket, request, by));
                    Ok(None)
                }
                None => Err("report: no such request".into()),
            }
        }
        // Ambient wall/monotonic clock read (LLP 1195.000 D2.1, D2.2, D2.5):
        // latches persistent module clock taint (even with no store at init)
        // and records `observe_clock` on the store, returning "{epoch},{clock_ms}".
        30 => {
            state.module_tainted_clock = true;
            let (epoch, clock_ms) = match state.store {
                Some(store) => {
                    (*store).observe_clock();
                    let store_epoch = (*store).epoch_at_zero();
                    if store_epoch > 0.0 {
                        state.epoch_at_zero = store_epoch;
                    }
                    let epoch = if state.baking {
                        0.0
                    } else if store_epoch > 0.0 {
                        store_epoch
                    } else {
                        state.epoch_at_zero
                    };
                    (epoch, (*store).clock_ms())
                }
                None => (
                    if state.baking {
                        0.0
                    } else {
                        state.epoch_at_zero
                    },
                    0.0,
                ),
            };
            Ok(Some(format!("{epoch},{clock_ms}")))
        }
        // Isolated --seed substream for Math.random() (LLP 1195.000 D2.3, D2.5):
        // separate from op 11 (`crypto.getRandomValues`) so SDK jitter never shifts
        // cryptographic UUIDs. Returns 7 random bytes as hex under agent, else None.
        31 => {
            let stream = if a == "init" {
                state.agent_random_init.as_mut()
            } else {
                state.agent_random.as_mut()
            };
            Ok(stream.map(|s| {
                let mut bytes = [0u8; 7];
                s.fill(&mut bytes);
                crypto::hex(&bytes)
            }))
        }
        32 => super::response_body::door(state, &a, &b),
        other => Err(format!("__exact_host: no op {other}")),
    };
    *out = std::ptr::null_mut();
    *out_len = 0;
    let (status, text) = match reply {
        Ok(None) => return 0,
        Ok(Some(text)) => (0, text),
        Err(text) => (1, text),
    };
    *out = c_string(&text);
    *out_len = text.len();
    status
}

/// Why a store operation is refused where the executor offers no store:
/// the continuation of an answer that was let go, or background work
/// (LLP 1146 D3).
pub(crate) fn no_store(operation: &str) -> String {
    format!("{operation}: no store here, in background work or the continuation of an answer that was let go. Read the store before the answer's first await. A write that must stand goes after a request with effects (a POST), whose continuation keeps the store.")
}

/// A store refusal as the prelude names it: its message starts with the
/// error's name (`InvalidAccessError: …`, `NotSupportedError: …`).
pub(crate) fn store_error(e: exact_runner::StoreError) -> String {
    match exact_runner::DataError::from(e) {
        exact_runner::DataError::Unavailable(message) => message,
        other => other.to_string(),
    }
}

/// A malloc'd copy the shim frees.
pub(crate) fn c_string(text: &str) -> *mut c_char {
    let bytes = text.as_bytes();
    // SAFETY: malloc'd with room for the NUL; the shim `free`s it.
    unsafe {
        let p = libc_malloc(bytes.len() + 1) as *mut u8;
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
        *p.add(bytes.len()) = 0;
        p as *mut c_char
    }
}

extern "C" {
    #[link_name = "malloc"]
    fn libc_malloc(size: usize) -> *mut c_void;
}
