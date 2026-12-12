//! Per-settlement side effects deferred until the final pass publishes, so a
//! resource whose gate closes in a later pass leaves no trace of an earlier
//! pass's working answer, failure, kept admission, or request generation
//! (LLP 1161.002 D2).
use crate::perf::ResourceWork;
use crate::runner::{kept_wait::Waiting, lines, DataSource, Runner};
use exact_plan::Value;

/// Saved pre-settlement row flags restored if a later pass closes the gate.
struct SavedRow {
    row: usize,
    kept_admitted: bool,
    waiting: Option<Waiting>,
    stale: bool,
    fact_reader: bool,
    replay_unsafe: bool,
    source_fault_value: bool,
    fault_row: bool,
    refused_len: usize,
}

/// Deferred side effects collected across passes of one [`Runner::settle_pass`].
#[derive(Default)]
pub(super) struct PassEffects {
    keeps: Vec<(usize, Vec<Value>, Value)>,
    failures: Vec<(usize, String, bool, bool)>,
    inspections: Vec<(usize, ResourceWork)>,
    saved: Vec<SavedRow>,
}

impl PassEffects {
    /// Remember `i`'s pre-settlement flags once, before an open-gate pass mutates them.
    pub(super) fn note_open<D: DataSource>(&mut self, r: &Runner<D>, i: usize) {
        if self.saved.iter().any(|s| s.row == i) {
            return;
        }
        let row = &r.resources[i];
        self.saved.push(SavedRow {
            row: i,
            kept_admitted: row.kept_admitted,
            waiting: row.waiting.clone(),
            stale: row.stale,
            fact_reader: row.fact_reader,
            replay_unsafe: row.replay_unsafe,
            source_fault_value: row.source_fault_value,
            fault_row: row.fault_row,
            refused_len: r.keeping.refused.len(),
        });
    }

    /// Remember `i`'s pre-settlement inspection counters once, before `inspect_request`.
    pub(super) fn note_inspection<D: DataSource>(&mut self, r: &Runner<D>, i: usize) {
        if !r.ids.work.resource_inspection || self.inspections.iter().any(|(row, _)| *row == i) {
            return;
        }
        self.inspections.push((i, r.resources[i].inspection));
    }

    /// Drop any pending kept-answer or failure side effect from an earlier pass for `i`.
    pub(super) fn clear_row(&mut self, i: usize) {
        self.keeps.retain(|(row, ..)| *row != i);
        self.failures.retain(|(row, ..)| *row != i);
    }

    /// Defer `keep_answer` for `i` until `publish_settlement`.
    pub(super) fn keep_answer(&mut self, i: usize, args: Vec<Value>, value: Value) {
        self.clear_row(i);
        self.keeps.push((i, args, value));
    }

    /// Defer failure counting and journaling for `i` until `publish_settlement`.
    pub(super) fn record_failure(
        &mut self,
        i: usize,
        message: String,
        overrun: bool,
        source_fault: bool,
    ) {
        self.clear_row(i);
        self.failures.push((i, message, overrun, source_fault));
    }

    /// Undo any side effects an earlier pass of this settlement recorded for `i`
    /// before its gate closed in a later pass.
    pub(super) fn revert_closed<D: DataSource>(&mut self, r: &mut Runner<D>, i: usize) {
        self.clear_row(i);
        if let Some(pos) = self.inspections.iter().position(|(row, _)| *row == i) {
            let (_, prev) = self.inspections.swap_remove(pos);
            r.resources[i].inspection = prev;
        }
        if let Some(pos) = self.saved.iter().position(|s| s.row == i) {
            let saved = self.saved.swap_remove(pos);
            let row = &mut r.resources[i];
            row.kept_admitted = saved.kept_admitted;
            row.waiting = saved.waiting;
            row.stale = saved.stale;
            row.fact_reader = saved.fact_reader;
            row.replay_unsafe = saved.replay_unsafe;
            row.source_fault_value = saved.source_fault_value;
            row.fault_row = saved.fault_row;
            let mut idx = 0usize;
            r.keeping.refused.retain(|(row, ..)| {
                let keep = idx < saved.refused_len || *row != i;
                idx += 1;
                keep
            });
        }
    }

    /// Pick the state `i` sleeps on when its gate closes: a geometry delivery
    /// that already installed `i` in an earlier pass keeps the answer it served
    /// (LLP 1123 D6); any other row reverts earlier-pass effects and sleeps on
    /// its committed state (LLP 1161.002 D2).
    pub(super) fn closed_state<D: DataSource>(
        &mut self,
        r: &mut Runner<D>,
        i: usize,
        working: &mut Option<crate::runner::ResourceState>,
        want_args: Option<&[Value]>,
    ) -> Option<crate::runner::ResourceState> {
        let delivered = working
            .as_ref()
            .is_some_and(|s| r.geometry.installs(i, &s.args));
        if !delivered {
            self.revert_closed(r, i);
        }
        if let Some(waiting) = &mut r.resources[i].waiting {
            waiting.slept = true;
        }
        r.clear_failed(i);
        r.forget_deferred(i);
        if delivered {
            return working.take();
        }
        let committed = r.work_state(i);
        let paged = want_args
            .filter(|_| committed.is_none())
            .and_then(|args| r.seed_member(i, args, None));
        committed.or(paged).or_else(|| r.held_state(i))
    }

    /// Commit the final pass's kept answers and failure counts/alerts.
    pub(super) fn publish<D: DataSource>(self, r: &mut Runner<D>) {
        for (i, message, overrun, source_fault) in self.failures {
            r.count_failure_with(i, source_fault);
            let name = r.plan.str(r.resource_row(i).name);
            r.source_alert(lines::failed_now(name, &message), overrun);
        }
        for (i, args, value) in self.keeps {
            r.keep_answer(i, &args, &value);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{Answer, DataError, DataSource, Runner, Store, Value};
    use exact_kernel::Kernel;
    use std::cell::Cell;
    use std::rc::Rc;

    struct TwoPassSource {
        close_gate: bool,
        fail_a: bool,
        a_calls: Rc<Cell<usize>>,
    }

    impl DataSource for TwoPassSource {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }

        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match source {
                "fetchA" => {
                    self.a_calls.set(self.a_calls.get() + 1);
                    if self.fail_a {
                        return Err(DataError::Unavailable("pass 1 failed".into()));
                    }
                    let arg = args[0].as_str().unwrap_or("");
                    Ok(Answer::Now(Value::str(&format!("ans:{arg}"))))
                }
                "checkGate" => Ok(Answer::Now(Value::Bool(!self.close_gate))),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }

    // `a` is declared before `gate`: when `arg` and `tick` change together,
    // pass 1 evaluates `a` while `gate` still holds `true`, then evaluates
    // `gate` which turns `false`, causing pass 2 to close `a`'s gate.
    const APP: &str = r#"component App
  state arg = "v1"
  state tick = 0
  resource a = fetchA(arg) when gate as shape string keep
  resource gate = checkGate(tick) as shape bool
  action step
    arg = "v2"
    tick = tick + 1
  action reopen
    tick = tick + 1
  view
    column
      text a
      text `${gate}`
"#;

    #[test]
    fn a_gate_closed_in_a_later_settlement_pass_sleeps_on_committed_state() {
        for fail_pass1 in [false, true] {
            let a_calls = Rc::new(Cell::new(0));
            let mut r = Runner::boot(
                contract::compile(APP).unwrap(),
                TwoPassSource {
                    close_gate: false,
                    fail_a: false,
                    a_calls: a_calls.clone(),
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            r.measure(true, false);
            r.ids.work.resource_inspection = true;
            assert_eq!(r.resource("a"), Some(&Value::str("ans:v1")));
            assert_eq!(a_calls.get(), 1);
            let req_before = r.resources[0].inspection.request;
            let failures_before = r.ids.work.failures.first().map_or(0, |f| f.count);
            let journal_before = r.journal().count();

            r.data().close_gate = true;
            r.data().fail_a = fail_pass1;
            r.act("step", vec![]).unwrap();

            assert_eq!(
                r.resource("a"),
                Some(&Value::str("ans:v1")),
                "fail_pass1={fail_pass1}: closed gate must sleep on committed value, not pass 1's"
            );
            assert!(
                r.failed_resources().is_empty(),
                "fail_pass1={fail_pass1}: pass 1 failure must not stand after gate closes"
            );
            assert_eq!(
                r.ids.work.failures.first().map_or(0, |f| f.count),
                failures_before,
                "fail_pass1={fail_pass1}: failure count must not advance"
            );
            assert_eq!(
                r.resources[0].inspection.request, req_before,
                "fail_pass1={fail_pass1}: request generation must not advance for an ask that no longer stands"
            );
            assert!(
                !r.journal()
                    .skip(journal_before)
                    .any(|line| line.contains("pass 1 failed")),
                "fail_pass1={fail_pass1}: pass 1 failure must not be journaled"
            );

            // Reopening the gate at `v2` must ask `fetchA("v2")` again (pass 1's `keep_answer` was not kept).
            let calls_before_reopen = a_calls.get();
            r.data().close_gate = false;
            r.data().fail_a = false;
            r.act("reopen", vec![]).unwrap();
            assert_eq!(
                a_calls.get(),
                calls_before_reopen + 1,
                "fail_pass1={fail_pass1}: pass 1's keep_answer must not have been stored"
            );
            assert_eq!(r.resource("a"), Some(&Value::str("ans:v2")));
        }
    }
}
