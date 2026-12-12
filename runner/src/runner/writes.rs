//! Optimistic writes: a record per send to a mutation that declares
//! `refreshes`, and the overlay that shows them over each refreshed
//! resource's answer.
//!
//! A record is made when the send is accepted and lives in the commit's
//! checkpoint. It is pending until its final reply lands, then landed until
//! each refreshed resource has an answer, asked after the landing, that the
//! source's overlay does not keep it over. A pending record that ends
//! without landing is removed. A newer send to a newest-wins mutation ends
//! its older pending records; a queue's and a parallel one's keep theirs,
//! and a parallel mutation's are matched to their sends by send number
//! (LLP 1161.000 D3).

use super::*;

#[derive(Clone, Debug)]
pub(super) struct WriteRecord {
    /// The send's id and its place in send order.
    pub(super) id: u64,
    pub(super) mutation: usize,
    /// The cause of the commit that sent it: `data_ready`, which first
    /// shows a write made before it, joins it (LLP 1133.023 D7a).
    pub(super) cause: provenance::Cause,
    /// A parallel mutation's send number ([`Target::Sent`]); 0 for any
    /// other mutation's.
    pub(super) send: u64,
    pub(super) source: String,
    pub(super) args: Vec<Value>,
    pub(super) landed: Option<Landed>,
}

#[derive(Clone, Debug)]
pub(super) struct Landed {
    pub(super) reply: Value,
    /// The sequence when it landed: an answer asked later can retire it.
    pub(super) at: u64,
    /// The refreshed resources it still shows in, with lists expanded to
    /// their member rows.
    pub(super) showing: Vec<usize>,
}

/// The write records and the one sequence that orders sends, landings and
/// asks.
#[derive(Clone, Debug, Default)]
pub(super) struct Writes {
    pub(super) records: Vec<WriteRecord>,
    pub(super) seq: u64,
}

impl Writes {
    pub(super) fn tick(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// The landed writes a settlement's answers retired, each with the row it no
/// longer shows in.
pub(super) type Retired = std::collections::BTreeSet<(u64, usize)>;

/// A resource's last overlay, by what it was computed from.
#[derive(Clone)]
pub(super) struct OverlayCache {
    answer: crate::held::Held,
    args: Vec<Value>,
    writes: Vec<(u64, bool, bool)>,
    shown: crate::held::Held,
}

impl<D: DataSource> Runner<D> {
    /// What a resource shows, by name: its answer with the writes that
    /// affect it laid over it, as derives and views read it.
    pub fn shown_resource(&self, name: &str) -> Option<&Value> {
        self.resource_rows()
            .position(|r| self.plan.str(r.name) == name)
            .and_then(|i| self.shown_resource_at(i))
    }

    /// What the plan's `i`th resource shows ([`Runner::shown_resource`]).
    pub(crate) fn shown_resource_at(&self, i: usize) -> Option<&Value> {
        let held = crate::vm::Column::rows(&self.resources, |row| &row.value)
            .get(i)?
            .as_ref()?;
        Some(held.get(&self.plan))
    }

    /// The writes shown over resources, in send order: each send's id, its
    /// mutation, and whether its reply has landed (the agent's `state.writes`).
    pub fn writes(&self) -> Vec<(u64, &str, bool)> {
        self.writes
            .records
            .iter()
            .map(|w| {
                let name = self.mutation_name(w.mutation);
                (w.id, name, w.landed.is_some())
            })
            .collect()
    }

    /// A send (`target`) was accepted. A newer send to a newest-wins
    /// mutation ends the older pending ones (LLP 1092 D1).
    pub(super) fn accept_write(
        &mut self,
        target: Target,
        source: &str,
        args: &[Value],
        cause: provenance::Cause,
    ) -> Option<u64> {
        let m = target.mutation()?;
        if self.mutation_row(m).refreshes.len == 0 {
            return None;
        }
        // Recorded before the older sends end, so ending them does not ask
        // their resources again while this one still shows in them
        let id = self.writes.tick();
        self.writes.records.push(WriteRecord {
            id,
            mutation: m,
            cause,
            send: match target {
                Target::Sent(_, n) => n,
                _ => 0,
            },
            source: source.to_string(),
            args: args.to_vec(),
            landed: None,
        });
        if self.mutation_row(m).mode == MutationMode::Newest {
            self.end_pending(m, Some(id));
        }
        Some(id)
    }

    /// Replacing a tail would move its write after newer pending writes.
    /// An overlay shared with any of them must keep send order (LLP 1161.000 D3).
    pub(super) fn has_intervening_write(&self, m: usize, tail: Option<u64>) -> bool {
        let Some(tail) = tail else { return false };
        let refreshes = self.declared_refreshes(m);
        self.writes
            .records
            .iter()
            .rev()
            .take_while(|w| w.id > tail)
            .any(|w| {
                w.landed.is_none()
                    && self
                        .declared_refreshes(w.mutation)
                        .iter()
                        .any(|r| refreshes.contains(r))
            })
    }

    /// The pending record a reply to `target` belongs to: a parallel send's
    /// own, a queue's oldest (its head), a newest-wins mutation's newest.
    fn in_flight_write(&self, target: Target) -> Option<usize> {
        let m = target.mutation()?;
        let mut pending = (self.writes.records.iter().enumerate())
            .filter(|(_, r)| r.mutation == m && r.landed.is_none())
            .map(|(i, _)| i);
        match (target, self.mutation_row(m).mode) {
            (Target::Sent(_, n), _) => pending.find(|i| self.writes.records[*i].send == n),
            (_, MutationMode::Queue) => pending.next(),
            _ => pending.next_back(),
        }
    }

    /// The pending record `write` names (a ticket's), or for a send asked
    /// just now (`None`), `target`'s in flight.
    fn pending_write(&self, target: Target, write: Option<u64>) -> Option<usize> {
        match write {
            Some(id) => self
                .writes
                .records
                .iter()
                .position(|r| r.id == id && r.landed.is_none()),
            None => self.in_flight_write(target),
        }
    }

    /// The id of the write a send (`target`) asked now carries on its ticket.
    pub(super) fn asked_write(&self, target: Target) -> Option<u64> {
        (self.in_flight_write(target)).map(|i| self.writes.records[i].id)
    }

    /// A send's (`target`'s; `write`, its ticket's) reply landed: it shows
    /// until each refreshed resource has an answer asked after now that
    /// includes it. A stream's later messages land nothing more.
    pub(super) fn land_write(&mut self, target: Target, write: Option<u64>, reply: &Value) {
        let (Some(i), Some(m)) = (self.pending_write(target, write), target.mutation()) else {
            return;
        };
        let at = self.writes.tick();
        // The runner's own resources show their facts, never a write.
        let showing: Vec<usize> = self
            .declared_refreshes(m)
            .into_iter()
            .flat_map(|r| {
                if self.is_family(r) {
                    self.resources
                        .iter()
                        .map(|row| &row.member)
                        .enumerate()
                        .filter(|(_, row)| row.as_ref().is_some_and(|m| m.family == r && !m.gone))
                        .map(|(i, _)| i)
                        .collect()
                } else {
                    vec![r]
                }
            })
            .filter(|r| {
                !exact_plan::runner_owned_source(self.plan.str(self.resource_row(*r).source))
            })
            .collect();
        // Shown nowhere, it has nothing to wait for
        if showing.is_empty() {
            self.writes.records.remove(i);
            return;
        }
        self.writes.records[i].landed = Some(Landed {
            reply: reply.clone(),
            at,
            showing,
        });
    }

    /// A send (`target`) ended without landing: its record goes, and
    /// each refreshed resource is read again to reconcile.
    pub(super) fn end_write(&mut self, target: Target, write: Option<u64>) -> bool {
        let (Some(i), Some(m)) = (self.pending_write(target, write), target.mutation()) else {
            return false;
        };
        self.writes.records.remove(i);
        self.reconcile_after(m);
        true
    }

    /// Every pending record of `m` but `except` ends: an assignment to its
    /// slot, or a newer send (`except`).
    pub(super) fn end_pending(&mut self, m: usize, except: Option<u64>) {
        let before = self.writes.records.len();
        self.writes
            .records
            .retain(|r| r.mutation != m || r.landed.is_some() || Some(r.id) == except);
        if self.writes.records.len() != before {
            self.reconcile_after(m);
        }
    }

    /// Each resource `m` refreshes is asked again, unless another pending
    /// write still shows in it (its own end asks). The ask reconciles: a
    /// refusal marks the resource failed and keeps its answer, and never
    /// refuses the commit that publishes the end.
    pub(super) fn reconcile_after(&mut self, m: usize) {
        for r in self.declared_refreshes(m) {
            let still =
                self.writes.records.iter().any(|w| {
                    w.landed.is_none() && self.declared_refreshes(w.mutation).contains(&r)
                });
            if !still {
                self.force_refresh(r);
                self.owe(&[r]);
            }
        }
    }

    /// The asks of `owed` reconcile: a refusal fails the resource instead
    /// of refusing the commit.
    pub(super) fn owe(&mut self, owed: &[usize]) {
        for i in owed {
            if !self.reconciling.contains(i) {
                self.reconciling.push(*i);
            }
        }
    }

    /// Propagate a family row's forced refresh and reconciliation debt to each
    /// of its listed members in `order`.
    pub(super) fn propagate_family_refresh(
        &mut self,
        family: usize,
        order: &[usize],
        waiting: &[usize],
        force: &mut Vec<usize>,
        refreshing: &mut Vec<usize>,
    ) {
        if force.contains(&family) {
            for &m in order {
                if !refreshing.contains(&m) {
                    refreshing.push(m);
                    if waiting.binary_search(&m).is_err() {
                        force.push(m);
                    }
                }
            }
        }
        if self.reconciling.contains(&family) {
            self.owe(order);
        }
    }

    /// The records showing in resource `i`, in the order an overlay sees
    /// them (LLP 1161.000 D3): those landed, in the order they landed, then
    /// those still out, in send order. Only a parallel mutation's land out
    /// of send order. A landed write shows in no row `retired` pairs it with.
    fn writes_for(&self, i: usize, retired: &Retired) -> Vec<&WriteRecord> {
        let declared = self.member(i).map_or(i, |m| m.family);
        let mut writes: Vec<&WriteRecord> = (self.writes.records.iter())
            .filter(|r| match &r.landed {
                Some(l) => l.showing.iter().any(|&row| {
                    (row == i || self.member(row).is_some_and(|m| m.family == i))
                        && !retired.contains(&(r.id, row))
                }),
                None => self.declared_refreshes(r.mutation).contains(&declared),
            })
            .collect();
        writes.sort_by_key(|r| r.landed.as_ref().map_or((1, r.id), |l| (0, l.at)));
        writes
    }

    /// While a list still shows a landed write, its joining members show it too.
    pub(super) fn join_member_writes(&mut self, family: usize, member: usize) {
        for w in &mut self.writes.records {
            if let Some(l) = &mut w.landed {
                if !l.showing.contains(&member)
                    && l.showing.iter().any(|&i| {
                        self.resources[i]
                            .member
                            .as_ref()
                            .is_some_and(|m| m.family == family)
                    })
                {
                    l.showing.push(member);
                }
            }
        }
    }

    /// The settlement stood: each landed write stops showing in the rows whose
    /// answers retired it and in the members that left, and a write no row
    /// shows is gone.
    pub(super) fn retire_writes(&mut self, retired: &Retired, leaving: &[usize]) {
        if retired.is_empty() && leaving.is_empty() {
            return;
        }
        for w in &mut self.writes.records {
            if let Some(l) = &mut w.landed {
                l.showing
                    .retain(|i| !leaving.contains(i) && !retired.contains(&(w.id, *i)));
            }
        }
        self.writes
            .records
            .retain(|w| w.landed.as_ref().is_none_or(|l| !l.showing.is_empty()));
    }

    /// Whether any write shows in resource `i` (it is not carried).
    pub(super) fn written(&self, i: usize) -> bool {
        !self.writes_for(i, &Retired::new()).is_empty()
    }

    /// What resource `i` shows: `answer`, asked at `origin`, or the source's
    /// overlay of the writes showing in it. A landed write the answer was
    /// asked after is answered by it and retired from `i`, unless the overlay
    /// keeps it: the pair joins `retired`, which hides the write from `i` in
    /// the settlement's later passes, and its record stays until the
    /// settlement stands ([`Self::retire_writes`]), for a member that joins
    /// the list meanwhile. An overlay outside the resource's shape, or one
    /// that fails, is journaled and counts as none: the answer shows.
    pub(super) fn shown(
        &mut self,
        i: usize,
        args: &[Value],
        answer: &crate::held::Held,
        origin: u64,
        retired: &mut Retired,
    ) -> crate::held::Held {
        if self.writes.records.is_empty() {
            if self.resources[i].overlay.is_some() {
                self.resources[i].overlay = None;
            }
            return answer.clone();
        }
        let row = self.resource_row(i);
        let source = self.plan.str(row.source).to_string();
        let resource = self.plan.str(row.name).to_string();
        let writes: Vec<WriteRecord> = if exact_plan::runner_owned_source(&source) {
            Vec::new()
        } else {
            self.writes_for(i, retired).into_iter().cloned().collect()
        };
        if writes.is_empty() {
            if self.resources[i].overlay.is_some() {
                self.resources[i].overlay = None;
            }
            return answer.clone();
        }
        let answered = |w: &WriteRecord| w.landed.as_ref().is_some_and(|l| l.at < origin);
        let key: Vec<(u64, bool, bool)> = writes
            .iter()
            .map(|w| (w.id, w.landed.is_some(), answered(w)))
            .collect();
        if let Some(o) = &self.resources[i].overlay {
            if crate::held::Held::same(&o.answer, answer) && o.args == args && o.writes == key {
                return o.shown.clone();
            }
        }
        let names: Vec<String> = writes
            .iter()
            .map(|w| self.mutation_name(w.mutation).to_string())
            .collect();
        let list: Vec<Write<'_>> = writes
            .iter()
            .zip(&names)
            .map(|(w, name)| Write {
                id: w.id,
                mutation: name,
                source: &w.source,
                args: &w.args,
                reply: w.landed.as_ref().map(|l| &l.reply),
                answered: answered(w),
            })
            .collect();
        // A source its host holds overlays nothing yet, as one not loaded.
        let result = match self.source_held() {
            true => Ok(None),
            false => (self.data).overlay(&source, args, answer.get(&self.plan), &list),
        };
        drop(list);
        self.take_data_logs();
        let (shown, keep) = match result {
            Ok(Some(o)) if self.check_shape(i, &o.value).is_ok() => {
                self.log(format!("overlay {resource} ({} writes)", writes.len()));
                // An equal value keeps its object, so readers are not asked again.
                let value = crate::held::Held::new(o.value);
                let value = match &self.resources[i].overlay {
                    Some(last) if crate::held::Held::equivalent(&last.shown, &value) => {
                        last.shown.clone()
                    }
                    _ => value,
                };
                (value, o.keep)
            }
            // Outside its shape, it counts as none
            Ok(Some(_)) => {
                self.log(format!(
                    "overlay {resource}: outside its shape, so its answer shows"
                ));
                (answer.clone(), Vec::new())
            }
            Ok(None) => (answer.clone(), Vec::new()),
            Err(e) => {
                self.log(format!(
                    "overlay {resource} failed, so its answer shows: {e:?}"
                ));
                (answer.clone(), Vec::new())
            }
        };
        // Answered writes the overlay did not keep are retired from `i`.
        let retires = |&(id, _, answered): &(u64, bool, bool)| answered && !keep.contains(&id);
        retired.extend(key.iter().filter(|k| retires(k)).map(|k| (k.0, i)));
        // Keyed by what remains, so the next settlement reuses it
        let remaining: Vec<(u64, bool, bool)> = key.into_iter().filter(|k| !retires(k)).collect();
        self.resources[i].overlay = Some(OverlayCache {
            answer: answer.clone(),
            args: args.to_vec(),
            writes: remaining,
            shown: shown.clone(),
        });
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::Kernel;

    struct FamilySource {
        fail_item: bool,
        version: u32,
    }

    impl DataSource for FamilySource {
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
                "fetchItem" => {
                    if self.fail_item {
                        return Err(DataError::Unavailable("item unavailable".into()));
                    }
                    self.version += 1;
                    let id = args[0].as_str().unwrap_or("");
                    Ok(Answer::Now(Value::str(&format!("{id}:v{}", self.version))))
                }
                "save" => Ok(Answer::Later(Request::post_json(
                    "https://example.test/save",
                    "{}",
                ))),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }

    const APP: &str = r#"component App
  state ids = ["a", "b"]
  state denom = 1
  derive ratio = 1 / denom
  resource items = fetchItem(id) for id in ids key=id as shape string
  mutation saved as shape string refreshes items
  action kick
    send saved = save()
  action cancel
    saved = none
  action refuse_unrelated
    denom = 0
  view
    column
      text `${ratio}`
      for item in items key=item
        text item
"#;

    #[test]
    fn reconciling_list_family_fails_members_cleanly_and_clears_family_row() {
        // Case 1: member refusal during reconciliation fails the list instead of refusing the commit.
        {
            let mut r = Runner::boot(
                contract::compile(APP).unwrap(),
                FamilySource {
                    fail_item: false,
                    version: 0,
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            r.act("kick", vec![]).unwrap();
            let _ = r.take_requests();
            r.data().fail_item = true;
            // Ending the write without landing owes reconciliation on `items`.
            r.act("cancel", vec![]).expect(
                "member refusal during reconciliation must fail the list, not refuse cancel",
            );
            assert!(
                r.reconciling.is_empty(),
                "family reconciliation row must not stay owed after settlement"
            );
            assert!(
                !r.failed_resources().is_empty(),
                "failed reconciling member must mark the list failed"
            );
        }

        // Case 2: members answer cleanly; `reconciling` is cleared so a later unrelated refused commit cannot fail `items`.
        {
            let mut r = Runner::boot(
                contract::compile(APP).unwrap(),
                FamilySource {
                    fail_item: false,
                    version: 0,
                },
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            r.act("kick", vec![]).unwrap();
            let _ = r.take_requests();
            r.act("cancel", vec![]).unwrap();
            assert!(
                r.reconciling.is_empty(),
                "family reconciliation row must be cleared once members answer"
            );
            assert!(r.failed_resources().is_empty());
            // An unrelated refused commit must leave `items` healthy.
            assert!(r.act("refuse_unrelated", vec![]).is_err());
            assert!(
                r.failed_resources().is_empty(),
                "unrelated refused commit must not fail a reconciled list family"
            );
        }
    }
}
