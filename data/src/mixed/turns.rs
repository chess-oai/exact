//! Child turns and their request sets, scoped to their executor.
use super::*;

pub(super) fn key(rust: bool, target: Option<Target>, source: &str, args: &[Value]) -> Key {
    let mut bytes = Vec::new();
    for a in args {
        bytes.extend(a.to_bytes());
    }
    (rust, target, source.to_string(), bytes)
}

pub(super) struct ResetCall<'a>(&'a Store, Option<u64>);

impl<'a> ResetCall<'a> {
    pub(super) fn set(store: &'a Store, call: Option<u64>) -> Self {
        let prior = store.call();
        store.set_call(call);
        Self(store, prior)
    }
}

impl Drop for ResetCall<'_> {
    fn drop(&mut self) {
        self.0.set_call(self.1);
    }
}

pub(super) fn recorded_key(recorded: &Recorded) -> Key {
    match recorded {
        Recorded::WorkerTurn { key, .. } => key.clone(),
        Recorded::Answer {
            rust,
            target,
            source,
            args,
            ..
        }
        | Recorded::Resume {
            rust,
            target,
            source,
            args,
            ..
        } => key(*rust, *target, source, args),
    }
}

/// The store a child is called with: `store`'s entries its `grants` admit,
/// its facts, and the id of the call being made.
pub(super) fn child_store_parsed(
    grants: &exact_runner::ParsedGrants,
    store: &Store,
    call: Option<u64>,
) -> Store {
    let mut local = Store::new_parsed(grants, envelope::snapshot_parsed(store, grants));
    local.set_facts(exact_runner::CallFacts {
        call,
        ..store.facts()
    });
    local
}

#[cfg(test)]
pub(super) fn child_store(grants: &str, store: &Store, call: Option<u64>) -> Store {
    child_store_parsed(&exact_runner::ParsedGrants::parse(grants), store, call)
}

impl<J: DataSource, R: DataSource> Mixed<J, R> {
    pub(super) fn sync_generations(&mut self) {
        for rust in [false, true] {
            let at = rust as usize;
            if self.generations[at]
                .as_ref()
                .and_then(|m| m.failure())
                .is_none()
            {
                continue;
            }
            self.continuations.retain(|_, (owner, _, _)| *owner != rust);
            self.recorded
                .retain(|_, (_, call)| recorded_key(call).0 != rust);
            self.stages.retain(|(key, _), _| key.0 != rust);
            for set in &mut self.sets {
                let retired = match &set.running {
                    Some(Running::Turn { key, .. }) => key.0 == rust,
                    Some(Running::Delivery { .. }) => !rust,
                    None => false,
                };
                if retired {
                    set.running = None;
                    set.busy = false;
                }
                set.held.retain(|t| self.recorded.contains_key(t));
            }
            if !rust {
                self.deliveries.clear();
                self.delivery_waiters.clear();
                self.delivery_phases.clear();
                self.delivery_routes.clear();
            }
            self.abandon_turn_obs(|_, owner| owner == rust);
            if !rust {
                self.abandon_all_deliveries();
            }
            let child: &dyn DataSource = if rust { &self.rust } else { &self.javascript };
            self.generations[at] = child.module_identity("").map(|m| m.instance());
        }
    }

    pub(super) fn record_turn_obs(
        &mut self,
        token: u64,
        rust: bool,
        local: &Store,
        result: &Result<Option<Answer>, DataError>,
    ) {
        let (draws, clocks) = (local.entropy_draws(), local.clock_reads());
        // A body read's handle is in process only: the envelope drops it.
        let pull = match result {
            Ok(Some(Answer::Later(request))) => request.fetch_body_pull.clone(),
            _ => None,
        };
        if draws > 0 || clocks > 0 || pull.is_some() {
            self.turn_obs.insert(token, (rust, draws, clocks, pull));
        }
    }

    pub(super) fn record_delivery_obs(&mut self, kept: u64, local: &Store) {
        let (draws, clocks) = (local.entropy_draws(), local.clock_reads());
        if draws > 0 || clocks > 0 {
            self.delivery_obs.insert(kept, (draws, clocks));
        }
    }

    pub(super) fn take_turn_obs(&mut self, token: u64, parsed: bool) -> Option<BodyPull> {
        let (rust, draws, clocks, pull) = self.turn_obs.remove(&token)?;
        if !parsed {
            self.record_abandoned_obs(rust, draws, clocks);
            return None;
        }
        pull
    }

    pub(super) fn take_delivery_obs(&mut self, kept: u64, parsed: bool) {
        if let Some((draws, clocks)) = self.delivery_obs.remove(&kept) {
            if !parsed {
                self.record_abandoned_obs(false, draws, clocks);
            }
        }
    }

    pub(super) fn abandon_turn_obs(&mut self, pred: impl Fn(u64, bool) -> bool) {
        let gone: Vec<u64> = self
            .turn_obs
            .iter()
            .filter_map(|(&token, &(rust, _, _, _))| pred(token, rust).then_some(token))
            .collect();
        for token in gone {
            self.take_turn_obs(token, false);
        }
    }

    pub(super) fn abandon_all_deliveries(&mut self) {
        for (_, (draws, clocks)) in std::mem::take(&mut self.delivery_obs) {
            self.record_abandoned_obs(false, draws, clocks);
        }
    }

    pub(super) fn abandon_unlisted_turns(&mut self) {
        let live: HashSet<u64> = self
            .stages
            .values()
            .flatten()
            .filter_map(|s| match s {
                Stage::Turn(t) => Some(*t),
                Stage::Yielded(_) => None,
            })
            .collect();
        self.abandon_turn_obs(|token, _| !live.contains(&token));
    }

    fn record_abandoned_obs(&mut self, rust: bool, draws: usize, clocks: usize) {
        self.abandoned_draws = self.abandoned_draws.saturating_add(draws);
        self.abandoned_clocks = self.abandoned_clocks.saturating_add(clocks);
        self.abandoned_entropy[rust as usize] |= draws > 0;
        self.abandoned_clock[rust as usize] |= clocks > 0;
    }

    pub(super) fn flush_abandoned(&mut self, store: &Store) {
        store.observe_entropy_draws(std::mem::take(&mut self.abandoned_draws));
        store.observe_clock_reads(std::mem::take(&mut self.abandoned_clocks));
    }

    pub(super) fn mixed_ambient_taint(&self, source: &str) -> (bool, bool) {
        if source.is_empty() {
            let (jc, je) = self.javascript.ambient_taint("");
            let (rc, re) = self.rust.ambient_taint("");
            return (
                jc || rc || self.abandoned_clock[0] || self.abandoned_clock[1],
                je || re || self.abandoned_entropy[0] || self.abandoned_entropy[1],
            );
        }
        match self.owner(source) {
            Ok(rust) => {
                let (c, e) = if rust {
                    self.rust.ambient_taint(source)
                } else {
                    self.javascript.ambient_taint(source)
                };
                (
                    c || self.abandoned_clock[rust as usize],
                    e || self.abandoned_entropy[rust as usize],
                )
            }
            Err(_) => (false, false),
        }
    }

    pub(super) fn start_delivery(&mut self, token: u64, store: &Store) -> Dispatch {
        let set = self.set_of[0].expect("an ordered delivery");
        if self.sets[set].busy {
            self.delivery_waiters.insert(token);
            return Dispatch::Held;
        }
        let Some((kept, outcome)) = self.deliveries.remove(&token) else {
            return Dispatch::Missing;
        };
        self.delivery_waiters.remove(&token);
        self.sets[set].busy = true;
        self.sets[set].running = Some(Running::Delivery {
            kept,
            token,
            child: None,
        });
        let mut local = child_store_parsed(&self.child_grants[0], store, None);
        let result = self
            .javascript
            .module_delivery(&mut local, kept, outcome)
            .map(|request| request.map_or(Answer::Now(Value::Unit), Answer::Later));
        self.record_delivery_obs(kept, &local);
        let outcome = envelope::encode(result, &mut local, vec![]);
        Dispatch::Run(Work::Now(Box::new(move || outcome)))
    }

    pub(super) fn clear_delivery(&mut self, set: usize, kept: u64) {
        if matches!(
            self.sets[set].running,
            Some(Running::Delivery { kept: k, .. }) if k == kept
        ) {
            self.sets[set].running = None;
        }
        self.sets[set].busy = false;
    }

    pub(super) fn clear_missing_delivery(&mut self, outer: u64) {
        if let Some(set) = self.set_of[0] {
            if matches!(
                self.sets[set].running,
                Some(Running::Delivery { token, .. }) if token == outer
            ) {
                if let Some(Running::Delivery { kept, .. }) = self.sets[set].running.take() {
                    self.delivery_phases.remove(&kept);
                }
                self.sets[set].busy = false;
            }
        }
    }

    pub(super) fn route_delivery(
        &mut self,
        request: Option<Request>,
    ) -> Result<Option<Request>, DataError> {
        let Some(mut request) = request else {
            return Ok(None);
        };
        let child = request
            .continuation
            .ok_or_else(|| unavailable("a module delivery must yield a continuation"))?;
        let token = self.token()?;
        self.delivery_routes.insert(token, child);
        request.continuation = Some(token);
        request.grants = Some(self.javascript.grants().into());
        Ok(Some(request))
    }

    /// A report goes out under the JavaScript child's grants. One with a
    /// continuation (a body read run on as module work) is dispatched by
    /// token, so it takes one of this composer's, as a delivery's does.
    pub(super) fn route_report(
        &mut self,
        mut report: exact_runner::Report,
    ) -> exact_runner::Report {
        report.request.grants = Some(self.javascript.grants().into());
        if let Some(child) = report.request.continuation.take() {
            match self.token() {
                Ok(token) => {
                    self.delivery_routes.insert(token, child);
                    report.request.continuation = Some(token);
                }
                // With no continuation the host refuses the read, and it fails.
                Err(e) => self.logs.push(format!("report {}: {e}", report.token)),
            }
        }
        report
    }

    /// Record an ordered member's call; it runs at dispatch, one turn at a
    /// time per set, against the store as committed then.
    pub(super) fn record(
        &mut self,
        set: usize,
        k: Key,
        recorded: Recorded,
    ) -> Result<Answer, DataError> {
        let instance = self.generations[k.0 as usize].clone();
        let token = self.token()?;
        let fetch = match &recorded {
            Recorded::Resume { fetch, .. } => *fetch,
            _ => None,
        };
        self.recorded.insert(token, (set, recorded));
        self.stages
            .entry((k, fetch))
            .or_default()
            .push_back(Stage::Turn(token));
        let mut request = Request::source_turn::<crate::host_work::OrderedTurn>(token);
        request.fetch = fetch;
        request.module = instance;
        Ok(Answer::Later(request))
    }

    pub(super) fn child_answer(
        &mut self,
        rust: bool,
        target: Option<Target>,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        if rust {
            crate::answer(&mut self.rust, target, store, source, args)
        } else {
            crate::answer(&mut self.javascript, target, store, source, args)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn child_parse_fetch(
        &mut self,
        rust: bool,
        target: Option<Target>,
        request: (Option<u64>, Option<u64>),
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        let (fetch, continuation) = request;
        let child: &mut dyn DataSource = if rust {
            &mut self.rust
        } else {
            &mut self.javascript
        };
        match target {
            Some(target) => child.parse_fetch_for(target, fetch, store, source, args, outcome),
            None => child
                .parse_tool(fetch, continuation, store, source, args, outcome)
                .map(Some),
        }
    }

    pub(super) fn answer_with(
        &mut self,
        target: Option<Target>,
        store: &mut Store,
        source: &str,
        args: &[Value],
    ) -> Result<Answer, DataError> {
        self.sync_generations();
        let rust = self.owner(source)?;
        if let Some(set) = self.set_of[rust as usize] {
            return self.record(
                set,
                key(rust, target, source, args),
                Recorded::Answer {
                    rust,
                    call: store.call(),
                    target,
                    source: source.to_string(),
                    args: args.to_vec(),
                },
            );
        }
        let grants = self.child_grants(rust);
        let answer = store.with_grants(&grants, |store| {
            self.child_answer(rust, target, store, source, args)
        })?;
        self.route_set(
            rust,
            target,
            answer,
            target.is_none() && exact_runner::is_package_handler(source),
        )
    }

    pub(super) fn parse_with(
        &mut self,
        target: Option<Target>,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let call_key = key(self.owner(source)?, target, source, args);
        // Without a fetch, only a single request can identify the reply (LLP 1162 D2).
        let mut requests = self.stages.keys().filter(|(k, _)| *k == call_key);
        let fetch = requests.next().and_then(|(_, fetch)| *fetch);
        if requests.next().is_some() {
            return Err(unavailable(format!(
                "`{source}`: more than one request is in flight; the reply must name its fetch"
            )));
        }
        self.parse_with_fetch(target, fetch, store, source, args, outcome)?
            .ok_or_else(|| unavailable("the answer still has requests in flight"))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse_with_fetch(
        &mut self,
        target: Option<Target>,
        fetch: Option<u64>,
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        self.parse_with_request(target, (fetch, None), store, source, args, outcome)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn parse_with_request(
        &mut self,
        target: Option<Target>,
        request: (Option<u64>, Option<u64>),
        store: &mut Store,
        source: &str,
        args: &[Value],
        outcome: Outcome,
    ) -> Result<Option<Answer>, DataError> {
        let (fetch, continuation) = request;
        let rust = self.owner(source)?;
        let grants = self.child_grants(rust);
        if let Some(set) = self.set_of[rust as usize] {
            let call_key = key(rust, target, source, args);
            let k = (call_key.clone(), fetch);
            let stage = self.stages.get_mut(&k).and_then(|stages| {
                let pos = match continuation {
                    Some(token) => stages.iter().position(|s| match s {
                        Stage::Turn(t) => *t == token,
                        Stage::Yielded(t) => *t == Some(token),
                    })?,
                    None => 0,
                };
                stages.remove(pos)
            });
            if self.stages.get(&k).is_some_and(VecDeque::is_empty) {
                self.stages.remove(&k);
            }
            return match stage {
                Some(Stage::Turn(token)) => {
                    // The reserved turn ended, however it ended.
                    self.sets[set].busy = false;
                    let child = match self.sets[set].running.take() {
                        Some(Running::Turn { child, .. }) => child,
                        _ => None,
                    };
                    let answer = if self.child_placement(rust) == Placement::Worker {
                        store.with_grants(&grants, |store| {
                            self.child_parse_fetch(
                                rust,
                                target,
                                (fetch, child),
                                store,
                                source,
                                args,
                                outcome,
                            )
                        })
                    } else {
                        let pull = self.take_turn_obs(token, envelope::is_turn(&outcome));
                        if !envelope::is_turn(&outcome) {
                            self.flush_abandoned(store);
                        }
                        let mut logs = Vec::new();
                        let mut answer = store.with_grants(&grants, |store| {
                            envelope::apply_optional(outcome, store, &mut logs, &mut Vec::new())
                        });
                        if let (Ok(Some(Answer::Later(request))), Some(pull)) = (&mut answer, pull)
                        {
                            request.fetch_body_pull = Some(pull);
                        }
                        self.logs.extend(logs);
                        answer
                    };
                    match answer {
                        Ok(Some(Answer::Later(request))) => {
                            let worker_turn = request
                                .due_ms
                                .and(request.continuation)
                                .filter(|_| self.child_placement(rust) == Placement::Worker);
                            let answer = self.route_set(
                                rust,
                                target,
                                Answer::Later(request),
                                target.is_none() && exact_runner::is_package_handler(source),
                            )?;
                            let stage = if let (Some(child), Answer::Later(request)) =
                                (worker_turn, &answer)
                            {
                                // A timer token names the worker's next turn, whose reply
                                // is an envelope. It reserves the set again at dispatch.
                                let token = request.continuation.expect("a routed worker turn");
                                self.continuations.remove(&token);
                                self.recorded.insert(
                                    token,
                                    (
                                        set,
                                        Recorded::WorkerTurn {
                                            key: call_key.clone(),
                                            child,
                                            call: store.call(),
                                        },
                                    ),
                                );
                                Stage::Turn(token)
                            } else {
                                Stage::Yielded(match &answer {
                                    Answer::Later(r) => r.continuation,
                                    _ => None,
                                })
                            };
                            let next_fetch = match &answer {
                                Answer::Later(r) => r.fetch,
                                _ => None,
                            };
                            self.stages
                                .entry((call_key.clone(), next_fetch))
                                .or_default()
                                .push_back(stage);
                            if let Some(target) = target {
                                for (fetch, continuation) in self
                                    .more
                                    .get(&target)
                                    .into_iter()
                                    .flatten()
                                    .map(|r| (r.fetch, r.continuation))
                                {
                                    self.stages
                                        .entry((call_key.clone(), fetch))
                                        .or_default()
                                        .push_back(Stage::Yielded(continuation));
                                }
                            }
                            Ok(Some(answer))
                        }
                        other => other,
                    }
                }
                Some(Stage::Yielded(token)) => {
                    let continuation = token.and_then(|token| {
                        self.continuations.remove(&token).map(|(_, child, _)| child)
                    });
                    self.record(
                        set,
                        call_key,
                        Recorded::Resume {
                            fetch,
                            continuation,
                            call: store.call(),
                            rust,
                            target,
                            source: source.to_string(),
                            args: args.to_vec(),
                            outcome,
                        },
                    )
                    .map(Some)
                }
                None if self.child_placement(rust) == Placement::Worker => Ok(None),
                None => Err(unavailable(format!(
                    "`{source}`: a reply for an answer not in flight"
                ))),
            };
        }
        let answer = store.with_grants(&grants, |store| {
            self.child_parse_fetch(rust, target, (fetch, None), store, source, args, outcome)
        })?;
        answer
            .map(|a| {
                self.route_set(
                    rust,
                    target,
                    a,
                    target.is_none() && exact_runner::is_package_handler(source),
                )
            })
            .transpose()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    // A child's store took the clock and the call id but not the page, so its `authCallback()` picked the browser's.
    #[test]
    fn a_child_store_takes_every_fact_of_the_call() {
        let mut store = Store::new("", []);
        store.set_facts(exact_runner::CallFacts {
            clock_ms: 5.,
            epoch_at_zero: 7.,
            call: Some(1),
            web_callback: Some("https://app.example/oauth/callback".into()),
            app_origin: true,
        });
        let child = child_store("", &store, Some(2));
        assert_eq!(
            child.facts(),
            exact_runner::CallFacts {
                call: Some(2),
                ..store.facts()
            }
        );
    }

    /// The host work these tests hand out (LLP 1047.001 D12).
    struct TestWork;
    impl exact_runner::HostWork for TestWork {}

    #[derive(Default)]
    struct Source {
        identity: exact_runner::ModuleIdentity,
        next: u64,
        discarded: Vec<u64>,
        grants: &'static str,
    }

    impl DataSource for Source {
        fn grants(&self) -> &str {
            self.grants
        }

        fn module_identity(&self, _: &str) -> Option<exact_runner::ModuleIdentity> {
            Some(self.identity.clone())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("done"))
        }

        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            self.next += 1;
            Ok(Answer::Later(Request::continuation::<TestWork>(self.next)))
        }

        fn parse(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            if source == "feed" {
                if matches!(outcome, Outcome::Message(_)) {
                    self.next += 1;
                    return Ok(Answer::Later(Request::continuation::<TestWork>(self.next)));
                }
                if matches!(outcome, Outcome::Storage(_)) {
                    return Ok(Answer::Later(Request::continuation::<TestWork>(self.next)));
                }
            }
            Ok(Answer::Now(Value::str("done")))
        }

        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            Some(Box::new(Dispatch::again_outcome))
        }

        fn parse_fetch_for(
            &mut self,
            _: Target,
            fetch: Option<u64>,
            store: &mut Store,
            source: &str,
            args: &[Value],
            outcome: Outcome,
        ) -> Result<Option<Answer>, DataError> {
            if fetch == Some(123) {
                return Ok(None);
            }
            self.parse(store, source, args, outcome).map(Some)
        }

        fn discard(&mut self, token: u64) {
            self.discarded.push(token);
        }
    }

    #[test]
    fn script_messages_go_only_to_a_child_with_browser_automation() {
        for (js, rust, expected) in [
            ("", "", None),
            ("browser.automation", "", Some(false)),
            ("", "browser.automation", Some(true)),
            ("browser.automation", "browser.automation", Some(false)),
        ] {
            let module = |grants| Source {
                grants,
                ..Default::default()
            };
            let mixed = Mixed::new(module(js), module(rust), &[], &[]).unwrap();
            assert_eq!(mixed.owner(exact_runner::SCRIPT_MESSAGE).ok(), expected);
        }
    }

    #[test]
    fn retirement_clears_tool_routes_without_a_reply() {
        let mut mixed = Mixed::new(Source::default(), Source::default(), &["tool:h"], &[]).unwrap();
        let mut store = Store::default();
        for _ in 0..32 {
            let Answer::Later(request) = mixed.answer(&mut store, "tool:h", &[]).unwrap() else {
                panic!("tool")
            };
            assert!(matches!(
                mixed.dispatch(request.continuation.unwrap(), &store),
                Dispatch::Run(_)
            ));
        }
        mixed.javascript.identity.retire("heap exhausted".into());
        mixed.take_aborted();
        assert!(mixed.continuations.is_empty());
        assert!(mixed.recorded.is_empty());
        assert!(mixed.stages.is_empty());
        assert!(mixed.deliveries.is_empty());
        assert!(mixed.delivery_phases.is_empty());
        assert!(mixed.delivery_routes.is_empty());
        assert!(mixed.delivery_waiters.is_empty());
    }

    #[test]
    fn untargeted_calls_live_until_completion_or_cancellation() {
        let mut mixed = Mixed::new(Source::default(), Source::default(), &["tool:h"], &[]).unwrap();
        let mut store = Store::default();
        for cancel in [false, true] {
            let Answer::Later(request) = mixed.answer(&mut store, "tool:h", &[]).unwrap() else {
                panic!("handler continuation")
            };
            let token = request.continuation.unwrap();
            assert!(matches!(mixed.dispatch(token, &store), Dispatch::Run(_)));
            mixed.forgotten(&store, &[]);
            assert_eq!(
                mixed.continuations.len(),
                1,
                "untargeted work is still live"
            );
            if cancel {
                mixed.discard(token);
                assert_eq!(mixed.javascript.discarded, [2]);
            } else {
                mixed
                    .parse_tool(
                        None,
                        Some(token),
                        &mut store,
                        "tool:h",
                        &[],
                        Dispatch::again_outcome(),
                    )
                    .unwrap();
            }
            assert!(
                mixed.continuations.is_empty(),
                "finished work leaves no route"
            );
        }
    }

    #[test]
    fn overlapping_untargeted_calls_keep_their_own_routes() {
        for cancel in [false, true] {
            let mut mixed =
                Mixed::new(Source::default(), Source::default(), &["tool:h"], &[]).unwrap();
            let mut store = Store::default();
            let mut tokens = Vec::new();
            for _ in 0..2 {
                let Answer::Later(request) = mixed.answer(&mut store, "tool:h", &[]).unwrap()
                else {
                    panic!("handler continuation")
                };
                tokens.push(request.continuation.unwrap());
            }
            mixed.forgotten(&store, &[]);
            for token in &tokens {
                assert!(
                    matches!(mixed.dispatch(*token, &store), Dispatch::Run(_)),
                    "a later call must not consume an earlier continuation"
                );
            }
            mixed
                .parse_tool(
                    None,
                    Some(tokens[0]),
                    &mut store,
                    "tool:h",
                    &[],
                    Dispatch::again_outcome(),
                )
                .unwrap();
            assert_eq!(
                mixed.continuations.len(),
                1,
                "the second call is still outstanding"
            );
            if cancel {
                mixed.discard(tokens[1]);
                assert_eq!(mixed.javascript.discarded, [2]);
            } else {
                mixed
                    .parse_tool(
                        None,
                        Some(tokens[1]),
                        &mut store,
                        "tool:h",
                        &[],
                        Dispatch::again_outcome(),
                    )
                    .unwrap();
            }
            assert!(mixed.continuations.is_empty());
        }
    }

    #[test]
    fn yielding_mapper_routes_end_with_each_turn() {
        let mut mixed = Mixed::new(Source::default(), Source::default(), &["feed"], &[]).unwrap();
        let mut store = Store::default();
        let target = Target::Resource(0);
        for _ in 0..32 {
            let mut answer = mixed
                .parse_for(
                    target,
                    &mut store,
                    "feed",
                    &[],
                    Outcome::Message(Default::default()),
                )
                .unwrap();
            for outcome in [Outcome::Storage(Vec::new()), Dispatch::again_outcome()] {
                let Answer::Later(request) = answer else {
                    panic!("yielding mapper")
                };
                assert_eq!(
                    mixed.continuations.len(),
                    1,
                    "only the outstanding turn needs a route"
                );
                assert!(matches!(
                    mixed.dispatch(request.continuation.unwrap(), &store),
                    Dispatch::Run(_)
                ));
                assert_eq!(
                    mixed.continuations.len(),
                    0,
                    "a mapper dispatch consumes its route"
                );
                answer = mixed
                    .parse_for(target, &mut store, "feed", &[], outcome)
                    .unwrap();
            }
            assert_eq!(answer, Answer::Now(Value::str("done")));
            assert!(
                mixed.continuations.is_empty(),
                "a completed mapper leaves no route"
            );
        }
    }

    #[test]
    fn another_fetch_keeps_an_outstanding_continuations_route() {
        for dispatched in [false, true] {
            let mut mixed =
                Mixed::new(Source::default(), Source::default(), &["feed"], &[]).unwrap();
            let mut store = Store::default();
            let target = Target::Resource(0);
            let Answer::Later(request) = mixed.answer_for(target, &mut store, "feed", &[]).unwrap()
            else {
                panic!("continuation")
            };
            let token = request.continuation.unwrap();
            if dispatched {
                assert!(matches!(mixed.dispatch(token, &store), Dispatch::Run(_)));
            }
            assert_eq!(
                mixed
                    .parse_fetch_for(
                        target,
                        Some(123),
                        &mut store,
                        "feed",
                        &[],
                        Dispatch::again_outcome(),
                    )
                    .unwrap(),
                None
            );
            assert_eq!(mixed.continuations.contains_key(&token), !dispatched);
            if !dispatched {
                assert!(matches!(mixed.dispatch(token, &store), Dispatch::Run(_)));
            }
            mixed
                .parse_for(target, &mut store, "feed", &[], Dispatch::again_outcome())
                .unwrap();
            assert!(mixed.continuations.is_empty());
        }
    }
    #[test]
    fn repeated_successful_tool_fetches_leave_no_bookkeeping() {
        struct Fetches(u64);
        impl DataSource for Fetches {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
            fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
                self.0 += 1;
                let mut r = Request::get("https://test.invalid/");
                r.fetch = Some(self.0);
                Ok(Answer::Later(r))
            }
            fn parse_tool(
                &mut self,
                fetch: Option<u64>,
                _: Option<u64>,
                _: &mut Store,
                _: &str,
                _: &[Value],
                _: Outcome,
            ) -> Result<Answer, DataError> {
                assert_eq!(fetch, Some(self.0));
                Ok(Answer::Now(Value::Unit))
            }
        }
        let mut mixed = Mixed::new(Fetches(0), Source::default(), &["tool:fetch"], &[]).unwrap();
        let mut store = Store::default();
        for _ in 0..32 {
            let Answer::Later(r) = mixed.answer(&mut store, "tool:fetch", &[]).unwrap() else {
                panic!("fetch")
            };
            mixed
                .parse_tool(
                    r.fetch,
                    r.continuation,
                    &mut store,
                    "tool:fetch",
                    &[],
                    Dispatch::again_outcome(),
                )
                .unwrap();
            assert!(mixed.continuations.is_empty());
            assert!(mixed.recorded.is_empty());
            assert!(mixed.stages.is_empty());
            assert!(mixed.more.is_empty());
        }
    }

    struct DeliverySource {
        identity: exact_runner::ModuleIdentity,
        placement: Placement,
        grants: &'static str,
        next: u64,
        delivery_request: Option<Request>,
        retire_on_delivery: bool,
        discarded: Vec<u64>,
    }

    impl DeliverySource {
        fn new(placement: Placement, grants: &'static str) -> Self {
            Self {
                identity: Default::default(),
                placement,
                grants,
                next: 100,
                delivery_request: None,
                retire_on_delivery: false,
                discarded: Vec::new(),
            }
        }
    }

    impl DataSource for DeliverySource {
        fn placement(&self) -> Placement {
            self.placement
        }
        fn grants(&self) -> &str {
            self.grants
        }
        fn module_identity(&self, _: &str) -> Option<exact_runner::ModuleIdentity> {
            Some(self.identity.clone())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("ok"))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            if self.placement == Placement::Worker {
                self.next += 1;
                Ok(Answer::Later(Request::continuation::<TestWork>(self.next)))
            } else {
                Ok(Answer::Now(Value::str("ok")))
            }
        }
        fn parse(
            &mut self,
            store: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            if self.placement == Placement::Worker {
                envelope::apply(outcome, store, &mut Vec::new())
            } else {
                Ok(Answer::Now(Value::str("ok")))
            }
        }
        fn dispatch(&mut self, _: u64, _: &Store) -> Dispatch {
            let outcome = envelope::encode(
                Ok(Answer::Now(Value::str("ok"))),
                &mut Store::default(),
                vec![],
            );
            Dispatch::Run(Work::Now(Box::new(move || outcome)))
        }
        fn module_delivery(
            &mut self,
            _: &mut Store,
            _: u64,
            _: Outcome,
        ) -> Result<Option<Request>, DataError> {
            if self.retire_on_delivery {
                self.identity.retire("heap exhausted".into());
                return Err(DataError::Unavailable("heap exhausted".into()));
            }
            Ok(self.delivery_request.take())
        }
        fn discard(&mut self, token: u64) {
            self.discarded.push(token);
        }
    }

    fn run_now(dispatch: Dispatch) -> Outcome {
        match dispatch {
            Dispatch::Run(Work::Now(work)) => work(),
            _ => panic!("expected immediate work"),
        }
    }

    #[test]
    fn js_retirement_during_ordered_delivery_unblocks_the_ordered_set() {
        // Both worker-placed JS (phase 2 active) and main-placed JS sharing a secret with a Rust worker (phase 1 active).
        for (js_placement, rust_placement) in [
            (Placement::Worker, Placement::Main),
            (Placement::Main, Placement::Worker),
        ] {
            let mut js = DeliverySource::new(js_placement, "secret.keep shared");
            if js_placement == Placement::Worker {
                js.delivery_request = Some(Request::continuation::<TestWork>(77));
            } else {
                js.retire_on_delivery = true;
            }
            let rust = DeliverySource::new(rust_placement, "secret.keep shared");
            let mut mixed = Mixed::new(js, rust, &["js"], &["rust"]).unwrap();
            let mut store = Store::new("secret.keep shared", []);

            let first = mixed
                .module_delivery(&mut store, 11, Dispatch::again_outcome())
                .unwrap()
                .unwrap();
            let delivery_token = first.continuation.unwrap();
            let rust_turn = match mixed.answer(&mut store, "rust", &[]).unwrap() {
                Answer::Later(r) => r.continuation.unwrap(),
                _ => panic!("ordered turn"),
            };

            let phase1 = run_now(mixed.dispatch(delivery_token, &store));
            assert!(mixed.sets[0].busy);
            assert!(matches!(
                mixed.sets[0].running,
                Some(Running::Delivery { kept: 11, .. })
            ));
            // A Rust turn dispatched while the delivery holds the set waits behind it.
            assert!(matches!(mixed.dispatch(rust_turn, &store), Dispatch::Held));

            if js_placement == Placement::Worker {
                // Phase 1 routes the worker's own continuation into phase 2; then the JS VM retires on OOM.
                let routed = mixed
                    .module_delivery(&mut store, 11, phase1)
                    .unwrap()
                    .unwrap();
                let outer = routed.continuation.unwrap();
                assert!(matches!(
                    mixed.sets[0].running,
                    Some(Running::Delivery {
                        kept: 11,
                        token,
                        child: Some(77)
                    }) if token == outer
                ));
                assert!(matches!(mixed.dispatch(outer, &store), Dispatch::Run(_)));
                mixed.javascript.identity.retire("heap exhausted".into());
            }
            // Runner collects aborts and drops the retired module_work ticket without calling module_delivery again.
            mixed.take_aborted();
            assert!(!mixed.sets[0].busy, "retirement must clear busy");
            assert!(mixed.sets[0].running.is_none());
            assert!(mixed.deliveries.is_empty());
            assert!(mixed.delivery_waiters.is_empty());
            assert!(mixed.delivery_phases.is_empty());
            assert!(mixed.delivery_routes.is_empty());

            // The held Rust turn releases immediately, and a fresh JS turn also runs after it finishes.
            let mut released = mixed.release(&store);
            assert_eq!(released.len(), 1);
            let (token, dispatch) = released.pop().unwrap();
            assert_eq!(token, rust_turn);
            let outcome = run_now(dispatch);
            assert_eq!(
                mixed.parse(&mut store, "rust", &[], outcome).unwrap(),
                Answer::Now(Value::str("ok"))
            );
            mixed.javascript.retire_on_delivery = false;
            let next_js = match mixed.answer(&mut store, "js", &[]).unwrap() {
                Answer::Later(r) => r.continuation.unwrap(),
                _ => panic!("ordered turn"),
            };
            assert!(matches!(mixed.dispatch(next_js, &store), Dispatch::Run(_)));
        }
    }

    #[test]
    fn discarding_an_ordered_delivery_clears_busy_and_forwards_to_javascript() {
        let mut js = DeliverySource::new(Placement::Worker, "secret.keep shared");
        js.delivery_request = Some(Request::continuation::<TestWork>(88));
        let rust = DeliverySource::new(Placement::Main, "secret.keep shared");
        let mut mixed = Mixed::new(js, rust, &["js"], &["rust"]).unwrap();
        let mut store = Store::new("secret.keep shared", []);

        // 1. Discard a queued delivery before it starts.
        let queued = mixed
            .module_delivery(&mut store, 1, Dispatch::again_outcome())
            .unwrap()
            .unwrap()
            .continuation
            .unwrap();
        mixed.discard(queued);
        assert!(mixed.deliveries.is_empty());
        assert!(mixed.delivery_phases.is_empty());
        assert!(!mixed.sets[0].busy);

        // 2. Discard an in-flight delivery during phase 1.
        let phase1_token = mixed
            .module_delivery(&mut store, 2, Dispatch::again_outcome())
            .unwrap()
            .unwrap()
            .continuation
            .unwrap();
        let _ = run_now(mixed.dispatch(phase1_token, &store));
        assert!(mixed.sets[0].busy);
        mixed.discard(phase1_token);
        assert!(!mixed.sets[0].busy);
        assert!(mixed.sets[0].running.is_none());
        assert!(mixed.delivery_phases.is_empty());

        // 3. Discard a routed worker delivery in phase 2: unblocks set and discards child token.
        mixed.javascript.delivery_request = Some(Request::continuation::<TestWork>(99));
        let start_token = mixed
            .module_delivery(&mut store, 3, Dispatch::again_outcome())
            .unwrap()
            .unwrap()
            .continuation
            .unwrap();
        let waiting = match mixed.answer(&mut store, "rust", &[]).unwrap() {
            Answer::Later(r) => r.continuation.unwrap(),
            _ => panic!("ordered turn"),
        };
        let phase1 = run_now(mixed.dispatch(start_token, &store));
        assert!(matches!(mixed.dispatch(waiting, &store), Dispatch::Held));
        let outer = mixed
            .module_delivery(&mut store, 3, phase1)
            .unwrap()
            .unwrap()
            .continuation
            .unwrap();
        mixed.discard(outer);
        assert!(!mixed.sets[0].busy);
        assert!(mixed.sets[0].running.is_none());
        assert!(mixed.delivery_phases.is_empty());
        assert!(mixed.delivery_routes.is_empty());
        assert_eq!(mixed.javascript.discarded, [99]);
        let released = mixed.release(&store);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].0, waiting);
    }

    #[test]
    fn delivery_route_error_clears_busy_and_unblocks_the_ordered_set() {
        let mut js = DeliverySource::new(Placement::Worker, "secret.keep shared");
        // Returning a Request without a continuation forces route_delivery to fail.
        js.delivery_request = Some(Request::get("https://invalid.test/"));
        let rust = DeliverySource::new(Placement::Main, "secret.keep shared");
        let mut mixed = Mixed::new(js, rust, &["js"], &["rust"]).unwrap();
        let mut store = Store::new("secret.keep shared", []);

        let delivery_token = mixed
            .module_delivery(&mut store, 5, Dispatch::again_outcome())
            .unwrap()
            .unwrap()
            .continuation
            .unwrap();
        let waiting = match mixed.answer(&mut store, "rust", &[]).unwrap() {
            Answer::Later(r) => r.continuation.unwrap(),
            _ => panic!("ordered turn"),
        };
        let phase1 = run_now(mixed.dispatch(delivery_token, &store));
        assert!(matches!(mixed.dispatch(waiting, &store), Dispatch::Held));
        assert!(mixed.module_delivery(&mut store, 5, phase1).is_err());
        assert!(!mixed.sets[0].busy);
        assert!(mixed.sets[0].running.is_none());
        assert!(mixed.delivery_phases.is_empty());
        assert!(mixed.delivery_routes.is_empty());

        let released = mixed.release(&store);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].0, waiting);
    }
}
