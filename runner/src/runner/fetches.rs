//! Sources declared in Contract (LLP 1162.001): the runner writes the
//! request from the plan's row and the call's arguments, the host runs it as
//! it runs any source's, and the runner reads the reply into the shape. No
//! data module is asked.

use super::*;
use crate::failure::FailureCode;
use crate::fetch_template::{self as template, Part};
use crate::request::{Answer, Outcome, Response};
use exact_js_value::Shape;
use exact_plan::TypesId;
use serde_json::Value as Json;

fn failed(code: FailureCode, message: String) -> DataError {
    DataError::Failed(code, message, String::new())
}

impl<D: DataSource> Runner<D> {
    /// Whether `source` can be asked now: the data module's once it is
    /// ready, a declared source always, since no module answers it.
    pub(super) fn source_ready(&self, source: &str) -> bool {
        self.data_source_ready() || self.plan.fetch_named(source).is_some()
    }

    /// Whether row `i`'s arguments read a resource currently showing a boot
    /// stand-in (a placeholder, a build-time answer at mismatched arguments,
    /// or a store reader's empty-store bake at a launch whose store holds
    /// secrets). Holding a declared fetch whose arguments read a stand-in
    /// avoids sending a request for non-launch arguments before `data_ready`.
    pub(super) fn args_read_stand_in(
        &self,
        i: usize,
        observed: Option<&[Option<crate::instance::DepReads>]>,
        work: &super::settlement::Work,
    ) -> bool {
        let deps = self.sites.deps();
        let mut seen_derives = vec![false; self.plan.derives.len()];
        let mut queue: Vec<crate::instance::Input> = Vec::new();
        if let Some(obs_list) = observed {
            for reads in obs_list.iter().flatten() {
                queue.extend(deps.inputs(reads));
            }
        } else {
            let site = self
                .member(i)
                .map_or_else(|| self.owned_row(i).map_or(i, |o| o.site), |m| m.family);
            queue.extend(deps.inputs(&deps.resource_args[site]));
        }
        if let Some(m) = self.member(i) {
            queue.extend(deps.inputs(&deps.resource_each[m.family]));
        }
        while let Some(input) = queue.pop() {
            match input {
                crate::instance::Input::Resource(r) => {
                    if self.showing_boot_stand_in(r, work) {
                        return true;
                    }
                }
                crate::instance::Input::Derive(d) => {
                    if let Some(seen) = seen_derives.get_mut(d) {
                        if !*seen {
                            *seen = true;
                            queue.extend(deps.inputs(&deps.derives[d]));
                        }
                    }
                }
                _ => {}
            }
        }
        false
    }

    fn showing_boot_stand_in(&self, r: usize, work: &super::settlement::Work) -> bool {
        if self
            .plan
            .resources
            .get(r)
            .is_some_and(|row| row.each.len > 0)
        {
            return (self.plan.resources.len()..self.resources.len())
                .filter(|&m| self.member(m).is_some_and(|mem| mem.family == r))
                .any(|m| self.showing_boot_stand_in(m, work));
        }
        let Some(slot) = work.slot(r) else {
            return false;
        };
        let Some(state) = work.states[slot].as_ref() else {
            return false;
        };
        // Only rows waiting on `data_ready` can hold a boot stand-in.
        if !self.resources[r].stale && self.source_ready(self.plan.str(self.resource_row(r).source))
        {
            return false;
        }
        state.placeholder
            || work.awaiting[slot]
            || (self.resources[r].store_reader
                && state.value.is_compiled()
                && self.store.opened_with_secrets())
    }

    /// The request declared source `source` makes for `args` (D1): a
    /// resource's is a read, a send's a write (D4).
    pub(super) fn fetch_answer(
        &mut self,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        let plan = &self.plan;
        let row = plan.fetch_named(source).expect("a declared source").clone();
        let names: Vec<&str> = plan.fetch_parts(row.params).map(|(n, _)| n).collect();
        let url = template::expand(plan.str(row.url), |part| match part {
            Part::Param(name) => {
                template::argument(&names, args, name).map(|t| template::encode(&t))
            }
            Part::Secret(_) => None,
        })
        .ok_or_else(|| {
            DataError::BadArguments(format!("{source}: an argument its URL names is not text"))
        })?;
        let mut request = Request::get(&url);
        request.method = plan.str(row.method).to_string();
        // Its own origin is its scope: a redirect elsewhere is refused as
        // for any request (D3).
        request.grants = Some(format!("net.fetch {}", plan.str(row.origin)));
        let store = &self.store;
        for (name, value) in plan.fetch_parts(row.headers) {
            let mut absent = None;
            let filled = template::expand(value, |part| match part {
                Part::Param(n) => template::argument(&names, args, n),
                Part::Secret(secret) => match store.read(secret) {
                    Ok(Some(v)) => Some(v.to_string()),
                    _ => {
                        absent = Some(secret.to_string());
                        None
                    }
                },
            });
            match filled {
                Some(v) if !v.contains(['\r', '\n', '\0']) => {
                    request.headers.push((name.to_string(), v))
                }
                Some(_) => {
                    return Err(failed(
                        FailureCode::Error,
                        format!("{source}: the header `{name}` would have a line break"),
                    ))
                }
                None => {
                    let secret = absent.unwrap_or_default();
                    return Err(failed(
                        FailureCode::Refused,
                        format!("{source}: the kept secret `{secret}` its header `{name}` names is absent or not granted, so nothing was sent"),
                    ));
                }
            }
        }
        let has = |request: &Request, header: &str| {
            (request.headers.iter()).any(|(n, _)| n.eq_ignore_ascii_case(header))
        };
        if !has(&request, "accept") {
            request
                .headers
                .push(("Accept".into(), "application/json".into()));
        }
        let body = plan.str(row.body);
        if !body.is_empty() {
            let signature = &plan.sources[row.source.0 as usize];
            let mut variables = serde_json::Map::new();
            for (i, name) in names.iter().enumerate() {
                let ty = plan.source_params[(signature.params.start as usize) + i].ty;
                let shape = Shape::from_plan(plan, ty).map_err(DataError::Unavailable)?;
                let value = args.get(i).ok_or_else(|| {
                    DataError::BadArguments(format!("{source}: argument {} is missing", i + 1))
                })?;
                let json = exact_js_value::to_json(value, &shape)
                    .map_err(|e| DataError::BadArguments(format!("{source}: `{name}`: {e}")))?;
                variables.insert(name.to_string(), json);
            }
            let json = match body {
                "graphql" => serde_json::json!({
                    "query": plan.str(row.document),
                    "variables": variables,
                }),
                _ => Json::Object(variables),
            };
            request.body = json.to_string().into_bytes();
            if !has(&request, "content-type") {
                request
                    .headers
                    .push(("Content-Type".into(), "application/json".into()));
            }
        }
        if let Some((_, note)) = self.seams.unanswered_source {
            note(&mut self.data, Ok(source));
        }
        Ok(Answer::Later(request))
    }

    /// The reply to declared source `source`'s request, read into `ty` (D2),
    /// or the failure a TypeScript source's would be (D5).
    pub(super) fn fetch_parse(
        &mut self,
        ty: TypesId,
        source: &str,
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let row = self
            .plan
            .fetch_named(source)
            .expect("a declared source")
            .clone();
        let body = match outcome {
            Outcome::Response(Response { status, body, .. }) if (200..300).contains(&status) => {
                body
            }
            Outcome::Response(Response { status, .. }) => {
                return Err(failed(
                    FailureCode::Error,
                    format!("{source}: HTTP {status} from {}", self.plan.str(row.origin)),
                ))
            }
            Outcome::Failed { kind, message } => {
                return Err(failed(FailureCode::of_kind(kind), message))
            }
            _ => return Err(failed(FailureCode::Error, format!("{source}: no response"))),
        };
        let pointer = self.plan.str(row.pointer);
        let shaped = |why: String| failed(FailureCode::Shape, format!("{source}: {why}"));
        let shape = Shape::from_plan(&self.plan, ty).map_err(DataError::Unavailable)?;
        let value = if self.plan.str(row.body) != "graphql" && pointer.is_empty() {
            let text = std::str::from_utf8(&body).map_err(|e| {
                failed(
                    FailureCode::Error,
                    format!("{source}: the reply is not JSON: {e}"),
                )
            })?;
            exact_js_value::project_json_text(text, &shape)
                .map_err(|e| {
                    failed(
                        FailureCode::Error,
                        format!("{source}: the reply is not JSON: {e}"),
                    )
                })?
                .map_err(shaped)?
        } else {
            let json: Json = serde_json::from_slice(&body).map_err(|e| {
                failed(
                    FailureCode::Error,
                    format!("{source}: the reply is not JSON: {e}"),
                )
            })?;
            if self.plan.str(row.body) == "graphql" {
                if let Some((message, code)) = template::graphql_error(&json) {
                    return Err(DataError::Failed(
                        FailureCode::Error,
                        format!("{source}: {message}"),
                        code,
                    ));
                }
            }
            let at = template::pointer(&json, pointer)
                .ok_or_else(|| shaped(format!("the reply has nothing at `{pointer}`")))?;
            exact_js_value::project_json(at, &shape).map_err(shaped)?
        };
        if !value.conforms(&self.plan, ty) {
            return Err(shaped(crate::conform::mismatch(&self.plan, &value, ty)));
        }
        Ok(Answer::Now(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DataError, DataSource, Runner};
    use exact_kernel::Kernel;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    struct DeferredAuth {
        ready: Arc<AtomicBool>,
        token: String,
    }

    impl DataSource for DeferredAuth {
        fn ready(&self) -> bool {
            self.ready.load(Ordering::Relaxed)
        }
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            store: &mut crate::Store,
            name: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "session" => {
                    let stored = store.read("token").ok().flatten().map(str::to_owned);
                    Ok(Answer::Now(Value::record(vec![Value::str(
                        stored.as_deref().unwrap_or(&self.token),
                    )])))
                }
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "secret.keep token\nnet.fetch https://api.example\n"
        }
    }

    const DECLARED_APP: &str = r#"shape Session
  user: string

shape Profile
  name: string

source fetchProfile(user: string) as shape Profile
  url "https://api.example/users/{user}"

component App
  resource sess = session() as shape Session else empty(user="guest")
  derive target = sess.user
  resource profile = fetchProfile(target) as shape Profile else empty(name="loading")
  view
    text profile.name
"#;

    #[test]
    fn declared_fetch_holds_at_boot_when_args_read_placeholder_and_asks_at_data_ready() {
        let plan = contract::compile(DECLARED_APP).unwrap();
        let ready = Arc::new(AtomicBool::new(false));
        let source = DeferredAuth {
            ready: ready.clone(),
            token: "alice".into(),
        };
        let mut r = Runner::boot_stored(
            plan,
            source,
            Kernel::with_monospace(),
            vec![],
            Default::default(),
            "/",
        )
        .unwrap();
        // `user` shows its placeholder before `data_ready`, so `profile` must hold
        // rather than sending a request for `"guest"`.
        assert!(
            r.take_requests().is_empty(),
            "declared fetch must not ask with stand-in placeholder args at boot"
        );
        assert!(r.resources.iter().any(|row| row.pending));

        ready.store(true, Ordering::Relaxed);
        r.data_ready().unwrap();
        let reqs = r.take_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].request.url, "https://api.example/users/alice");
    }

    #[test]
    fn declared_fetch_holds_at_boot_for_store_reader_bake_with_secrets_but_asks_on_fresh_install() {
        let bake_user = |mut plan: exact_plan::Plan| -> exact_plan::Plan {
            let val = Value::record(vec![Value::str("guest")]).to_bytes();
            let v_off = plan.data.len() as u32;
            plan.data.to_mut().extend_from_slice(&val);
            let args = Value::list(vec![]).to_bytes();
            let a_off = plan.data.len() as u32;
            plan.data.to_mut().extend_from_slice(&args);
            let user = &mut plan.resources[0];
            user.initial = exact_plan::Bytes {
                offset: v_off,
                len: val.len() as u32,
            };
            user.initial_args = exact_plan::Bytes {
                offset: a_off,
                len: args.len() as u32,
            };
            user.reader = true;
            plan
        };
        // Test both with and without an `else` placeholder on the store reader.
        for no_else in [false, true] {
            let src = if no_else {
                DECLARED_APP.replace(" else empty(user=\"guest\")", "")
            } else {
                DECLARED_APP.to_string()
            };
            let plan = bake_user(contract::compile(&src).unwrap());

            // 1. Launch with secrets: empty-store bake is a stand-in, so hold until `data_ready`.
            let ready = Arc::new(AtomicBool::new(false));
            let mut with_secrets = Runner::boot_stored(
                plan.clone(),
                DeferredAuth {
                    ready: ready.clone(),
                    token: "fallback".into(),
                },
                Kernel::with_monospace(),
                vec![("token".into(), b"carol".to_vec())],
                Default::default(),
                "/",
            )
            .unwrap();
            assert!(
                with_secrets.take_requests().is_empty(),
                "no_else={no_else}: declared fetch must hold when store reader's bake is empty-store stand-in"
            );
            ready.store(true, Ordering::Relaxed);
            with_secrets.data_ready().unwrap();
            let reqs = with_secrets.take_requests();
            assert_eq!(reqs.len(), 1, "no_else={no_else}");
            assert_eq!(reqs[0].request.url, "https://api.example/users/carol");

            // 2. Fresh install (no secrets): empty-store bake is the launch's own, so ask at boot.
            let mut fresh = Runner::boot_stored(
                plan,
                DeferredAuth {
                    ready: Arc::new(AtomicBool::new(false)),
                    token: "guest".into(),
                },
                Kernel::with_monospace(),
                vec![],
                Default::default(),
                "/",
            )
            .unwrap();
            let reqs = fresh.take_requests();
            assert_eq!(
                reqs.len(),
                1,
                "no_else={no_else}: fresh install should ask declared fetch at boot"
            );
            assert_eq!(reqs[0].request.url, "https://api.example/users/guest");
        }
    }

    #[test]
    fn declared_fetch_with_constant_args_still_asks_at_boot() {
        let source = r#"shape Item
  id: string

source fetchItem(id: string) as shape Item
  url "https://api.example/items/{id}"

component App
  resource item = fetchItem("fixed") as shape Item else empty(id="")
  view
    text item.id
"#;
        let plan = contract::compile(source).unwrap();
        let mut r = Runner::boot_stored(
            plan,
            DeferredAuth {
                ready: Arc::new(AtomicBool::new(false)),
                token: String::new(),
            },
            Kernel::with_monospace(),
            vec![],
            Default::default(),
            "/",
        )
        .unwrap();
        let reqs = r.take_requests();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].request.url, "https://api.example/items/fixed");
    }
}
