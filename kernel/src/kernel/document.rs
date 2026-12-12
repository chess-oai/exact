//! Document inheritance and atomic application of a producer batch.
use super::*;

pub(super) type RemovedFocus = (crate::RoleRecovery, Option<String>, u64);
pub(crate) type CapturedFocus = (ViewId, NodeKey, RemovedFocus);
pub(super) struct WatchTarget {
    id: ViewId,
    key: NodeKey,
    keep_disabled: bool,
    stop_at: Option<ViewId>,
}
#[derive(Default)]
pub(super) struct FocusWatch {
    watching: bool,
    target: Option<WatchTarget>,
    removed: Option<RemovedFocus>,
    autofocus_seen: Vec<NodeKey>,
    autofocus_yield: bool,
}

impl Kernel {
    /// Keep removal history for a host that defers view reports across commits.
    /// Start only if the kernel retains a tree and has never allocated a view.
    pub fn with_view_retirement_tracking(mut self) -> Self {
        // A replacement can inherit its epoch before it allocates its first view.
        if !self.is_detached() && self.document_commit.is_none() && self.arena.slot_space() == 0 {
            self.arena.retired_views.get_or_insert_default();
        }
        self
    }

    /// With tracking enabled, whether this incarnation allocated the ID and
    /// has since removed it. A reallocated ID is live until its next removal.
    pub fn view_was_removed(&self, view: ViewId) -> bool {
        self.arena
            .retired_views
            .as_ref()
            .is_some_and(|retired| self.arena.slot_of(view).is_none() && retired.contains(view))
    }

    /// A kernel that keeps nothing: each batch is counted and answered with
    /// an empty receipt, and no node is created, checked or stored. For a
    /// render that writes its document from the runner's instance tree
    /// instead of from a kernel's nodes (LLP 1048.004), which checks what the
    /// kernel would have refused as it writes, and falls back to a kernel
    /// render when it finds one. Its runner reads no nodes back.
    pub fn detached() -> Self {
        let mut kernel = Self::with_monospace_on_demand();
        kernel.detached = true;
        kernel
    }

    /// The initial containing block's writing direction.
    pub fn document_direction(&self) -> crate::Direction {
        self.arena.document_style.direction
    }

    /// Whether this kernel keeps nothing ([`Kernel::detached`]).
    pub fn is_detached(&self) -> bool {
        self.detached
    }

    /// Watch `id` so a destroying commit snapshots its `roles`-table recovery
    /// order (LLP 1166.000 D6); disabling, hiding, or marking it inert drops the watch.
    pub fn watch_focus(
        &mut self,
        id: Option<ViewId>,
        keep_disabled: bool,
        stop_at: Option<ViewId>,
    ) {
        self.focus_watch.watching = true;
        self.focus_watch.removed = None;
        self.focus_watch.target = id.and_then(|id| {
            let key = self.node(id)?.key;
            Some(WatchTarget {
                id,
                key,
                keep_disabled,
                stop_at,
            })
        });
    }

    /// Whether the host uses kernel focus watching.
    pub fn watching_focus(&self) -> bool {
        self.focus_watch.watching
    }
    /// Take the recovery order, element ID, and batch captured on removal.
    pub fn take_removed_focus(&mut self) -> Option<RemovedFocus> {
        self.focus_watch.removed.take()
    }
    /// Whether a captured removal still awaits host service.
    pub fn has_removed_focus(&self) -> bool {
        self.focus_watch.removed.is_some()
    }
    /// Whether a commit changed an unprocessed autofocus candidate or its ancestry.
    pub fn has_autofocus_yield(&self) -> bool {
        self.focus_watch.autofocus_yield
    }

    /// Record host-processed `autofocus` nodes and clear any pending autofocus yield.
    pub fn sync_autofocus(&mut self, processed: impl IntoIterator<Item = ViewId>) {
        self.focus_watch.autofocus_yield = false;
        self.focus_watch.autofocus_seen.clear();
        if !self.arena.has_prop(PropId::Autofocus) {
            return;
        }
        let seen = &mut self.focus_watch.autofocus_seen;
        for id in processed {
            if let Some(slot) = self.arena.slot_of(id) {
                if self.arena.props(slot).bool(PropId::Autofocus) == Some(true) {
                    seen.push(self.arena.key(slot));
                }
            }
        }
    }

    /// Align a removal with the tail batch of the same logical commit.
    pub fn align_removed_focus_batch(&mut self, from: u64, to: u64) {
        if let Some((_, _, b)) = self
            .focus_watch
            .removed
            .as_mut()
            .filter(|(_, _, b)| *b == from)
        {
            *b = to;
        }
    }

    fn capture_removed_focus(&self, ops: Option<&[Op]>, batch: u64) -> Option<CapturedFocus> {
        let w = self.focus_watch.target.as_ref()?;
        if ops.is_some_and(|o| !o.iter().any(|op| matches!(op, Op::DestroyView { .. }))) {
            return None;
        }
        let node = self.node(w.id).filter(|n| n.key == w.key)?;
        let recovery = self.role_recovery_order_in(w.id, w.stop_at.as_slice())?;
        Some((
            w.id,
            w.key,
            (
                recovery,
                node.props.str(PropId::Id).map(str::to_owned),
                batch,
            ),
        ))
    }

    fn finish_removed_focus(&mut self, captured: Option<CapturedFocus>, receipt: &CommitReceipt) {
        if let Some(w) = self.focus_watch.target.as_ref() {
            if self.node(w.id).is_none_or(|n| n.key != w.key) {
                self.focus_watch.removed = captured
                    .filter(|(i, k, _)| *i == w.id && *k == w.key)
                    .map(|(_, _, r)| r);
                self.focus_watch.target = None;
            } else if self.hidden_in(w.id, true, w.stop_at.as_slice()) == Some(true)
                || self.focus_lost(w.id, w.keep_disabled, w.stop_at.as_slice())
            {
                self.focus_watch.target = None;
            }
        }
        let changed = receipt
            .created
            .iter()
            .chain(&receipt.touched)
            .chain(&receipt.reparented);
        let a = &self.arena;
        if !self.focus_watch.watching
            || self.focus_watch.autofocus_yield
            || !a.has_prop(PropId::Autofocus)
            || changed.clone().next().is_none()
        {
            return;
        }
        self.focus_watch.autofocus_yield = self
            .preorder_where(&self.roots(), |_, p| {
                p.bool(PropId::Autofocus) == Some(true)
            })
            .into_iter()
            .any(|id| {
                let origin = a.slot_of(id).expect("preorder returned a live node");
                if self.focus_watch.autofocus_seen.contains(&a.key(origin)) {
                    return false;
                }
                std::iter::successors(Some(origin), |&slot| a.parent(slot))
                    .take(a.live_count())
                    .any(|slot| changed.clone().any(|&key| a.key(slot) == key))
            });
    }

    /// Decode one EXWF frame and apply it.
    pub fn apply_frame(&mut self, bytes: &[u8]) -> Result<CommitReceipt, KernelError> {
        let frame = wire::decode(bytes)?;
        self.apply(frame.root_id, frame.batch, &frame.ops)
    }

    /// Apply ops in-process. Validation covers the whole batch before any write;
    /// a rejection leaves everything untouched.
    pub fn apply(
        &mut self,
        root_id: u32,
        batch: u64,
        ops: &[Op],
    ) -> Result<CommitReceipt, KernelError> {
        self.apply_document(root_id, batch, ops, None)
    }

    /// Apply a batch with its document language and direction. Authored CSS
    /// direction still wins; otherwise nodes inherit the document's direction.
    pub fn apply_document(
        &mut self,
        root_id: u32,
        batch: u64,
        ops: &[Op],
        language: Option<(&str, crate::Direction)>,
    ) -> Result<CommitReceipt, KernelError> {
        if self.document_commit.is_some() {
            return Err(KernelError::DocumentCommit(
                "a document commit is already active",
            ));
        }
        if self.detached {
            return Ok(CommitReceipt {
                batch,
                root_id,
                epoch: self.epoch,
                ..CommitReceipt::default()
            });
        }
        let captured = self.capture_removed_focus(Some(ops), batch);
        let ops_affect_pairs = ops_affect_shared_elements(ops);
        let mut value_targets = Vec::new();
        capture_value_targets(&self.arena, ops, &mut value_targets);
        let changed_language =
            language.is_some_and(|(lang, _)| lang != self.arena.document_language);
        let next_epoch = self.epoch + 1;
        let mut unmirrored = Unmirrored;
        let target = Target {
            arena: &mut self.arena,
            layout: match self.layout.as_deref_mut() {
                Some(layout) => layout,
                None => &mut unmirrored,
            },
            selectors: &mut self.selectors,
        };
        let receipt = match language {
            Some(language) => {
                txn::apply_document(target, ops, batch, root_id, next_epoch, Some(language))
            }
            None => txn::apply(target, ops, batch, root_id, next_epoch),
        }?;
        self.finish_removed_focus(captured, &receipt);
        if changed_language {
            self.measurer.set_language(&self.arena.document_language);
        }
        Ok(self.publish_document_commit(receipt, ops_affect_pairs, value_targets))
    }

    /// Begin one logical commit, resolving computed styles without publishing
    /// a receipt, epoch, region observation or timeline bindings. Callers may
    /// read computed nodes between phases, but must finish before presenting or
    /// laying out the tree. A rejected initial validation changes nothing.
    /// Only one commit may be active; ordinary apply calls are refused meanwhile.
    pub fn begin_document_commit(
        &mut self,
        root_id: u32,
        batch: u64,
        ops: &[Op],
        language: Option<(&str, crate::Direction)>,
    ) -> Result<(), KernelError> {
        if self.document_commit.is_some() {
            return Err(KernelError::DocumentCommit(
                "a document commit is already active",
            ));
        }
        let mut commit = Box::new(txn::DocumentCommit::new(batch, root_id, self.epoch + 1));
        self.document_commit_shared_elements = false;
        self.document_commit_values.clear();
        if !self.detached {
            commit.removed_focus = self.capture_removed_focus(None, batch);
        }
        self.apply_document_phase(ops, language, &mut commit)?;
        self.document_commit = Some(commit);
        Ok(())
    }

    /// Apply another phase and resolve its computed styles, preserving lifecycle
    /// identity from earlier phases. Each phase validates before its own writes.
    /// Any phase failure makes this commit unfinishable: earlier phases remain
    /// applied and no rollback is promised. The owner must poison its runner and
    /// reset/re-snapshot rather than present or continue the partial tree.
    pub fn continue_document_commit(&mut self, ops: &[Op]) -> Result<(), KernelError> {
        let mut commit = self
            .document_commit
            .take()
            .ok_or(KernelError::DocumentCommit("no document commit is active"))?;
        let result = if commit.failed {
            Err(KernelError::DocumentCommit(
                "the active document commit failed; reset required",
            ))
        } else {
            self.apply_document_phase(ops, None, &mut commit)
        };
        commit.failed |= result.is_err();
        self.document_commit = Some(commit);
        result
    }

    /// Finalize lifecycle facts once and publish one logical receipt and epoch.
    /// No intermediate phase enters receipt history, region observation or
    /// timeline resolution. Detached kernels retain their ordinary empty-receipt
    /// behavior, including unchanged epoch and no retained receipt history.
    pub fn finish_document_commit(&mut self) -> Result<CommitReceipt, KernelError> {
        let commit = self
            .document_commit
            .as_ref()
            .ok_or(KernelError::DocumentCommit("no document commit is active"))?;
        if commit.failed {
            return Err(KernelError::DocumentCommit(
                "the active document commit failed; reset required",
            ));
        }
        let mut commit = self
            .document_commit
            .take()
            .expect("active commit checked above");
        let removed_focus = commit.removed_focus.take();
        let ops_affect_pairs = std::mem::take(&mut self.document_commit_shared_elements);
        let value_targets = std::mem::take(&mut self.document_commit_values);
        let mut receipt = txn::finish_document(&self.arena, *commit);
        if self.detached {
            receipt.epoch = self.epoch;
            return Ok(receipt);
        }
        self.finish_removed_focus(removed_focus, &receipt);
        if !self.awaiting.is_empty() {
            let arena = &self.arena;
            self.awaiting.retain(|key| arena.resolve(*key).is_some());
        }
        Ok(self.publish_document_commit(receipt, ops_affect_pairs, value_targets))
    }

    fn apply_document_phase(
        &mut self,
        ops: &[Op],
        language: Option<(&str, crate::Direction)>,
        commit: &mut txn::DocumentCommit,
    ) -> Result<(), KernelError> {
        if self.detached {
            return Ok(());
        }
        let changed_language =
            language.is_some_and(|(lang, _)| lang != self.arena.document_language);
        let ops_affect_pairs = ops_affect_shared_elements(ops);
        let mut phase_values = std::mem::take(&mut self.document_commit_values);
        capture_value_targets(&self.arena, ops, &mut phase_values);
        let mut unmirrored = Unmirrored;
        let result = txn::continue_document(
            Target {
                arena: &mut self.arena,
                layout: match self.layout.as_deref_mut() {
                    Some(layout) => layout,
                    None => &mut unmirrored,
                },
                selectors: &mut self.selectors,
            },
            ops,
            language,
            commit,
        );
        self.document_commit_values = phase_values;
        result?;
        self.document_commit_shared_elements |= ops_affect_pairs;
        if changed_language {
            self.measurer.set_language(&self.arena.document_language);
        }
        Ok(())
    }

    fn publish_document_commit(
        &mut self,
        mut receipt: CommitReceipt,
        ops_affect_pairs: bool,
        value_targets: Vec<(NodeKey, String)>,
    ) -> CommitReceipt {
        let changed = !receipt.created.is_empty()
            || !receipt.destroyed.is_empty()
            || !receipt.touched.is_empty();
        if changed {
            self.epoch = receipt.epoch;
            if ops_affect_pairs
                || !receipt.created.is_empty()
                || !receipt.destroyed.is_empty()
                || !receipt.display_changed.is_empty()
                || !receipt.reparented.is_empty()
            {
                self.shared_element_epoch += 1;
            }
            self.arena.observations.clear_scroll_max();
        }
        for key in &receipt.destroyed {
            self.value_revisions.remove(key);
        }
        for (key, old_shown) in value_targets {
            if let Some(slot) = self.arena.resolve(key) {
                if shown_value(&self.arena, slot) != old_shown {
                    *self.value_revisions.entry(key).or_insert(0) += 1;
                }
            }
        }
        // A row destroyed before it showed stops waiting; live generations
        // awaited during a multi-phase commit remain held.
        if !receipt.destroyed.is_empty() && !self.awaiting.is_empty() {
            let arena = &self.arena;
            self.awaiting.retain(|key| arena.resolve(*key).is_some());
        }
        receipt.epoch = self.epoch;
        // @ref LLP 1057.003 D4 — timeline names resolve against the tree
        // this commit left.
        receipt.timelines = crate::timeline::refresh(&mut self.arena, &receipt);
        if self.receipts.len() == RECEIPT_RING {
            self.receipts.pop_front();
        }
        let region_dropped = self
            .region
            .as_mut()
            .is_some_and(|r| !r.observe(&self.arena, &receipt));
        if region_dropped {
            self.region = None;
        }
        if let Some(tree) = self.layout.as_deref_mut().and_then(LayoutMirror::tree) {
            if tree.has_button_work() {
                for &key in &receipt.reparented {
                    if let Some(slot) = self.arena.resolve(key) {
                        tree.button_slot_moved(&self.arena, slot);
                    }
                }
                for &key in &receipt.touched {
                    if let Some(slot) = self.arena.resolve(key) {
                        tree.observe_button_edit(&self.arena, slot);
                    }
                }
                for &key in &receipt.created {
                    if let Some(slot) = self.arena.resolve(key) {
                        if tree.button_index_has(slot) {
                            tree.observe_button_edit(&self.arena, slot);
                        }
                    }
                }
                if region_dropped {
                    tree.mark_all_button_widths_changed();
                }
            }
        }
        self.receipts.push_back(RetainedReceipt::new(&receipt));
        if changed {
            self.wide_changed();
        }
        receipt
    }
}

fn ops_affect_shared_elements(ops: &[Op]) -> bool {
    ops.iter().any(|op| {
        matches!(
            op,
            Op::CreateView { .. }
                | Op::DestroyView { .. }
                | Op::SetChildren { .. }
                | Op::AttachRoot { .. }
                | Op::SetProp {
                    prop: PropId::SharedElement,
                    ..
                }
                | Op::ClearProp {
                    prop: PropId::SharedElement,
                    ..
                }
        )
    })
}

fn shown_value(arena: &NodeArena, slot: u32) -> String {
    let props = arena.props(slot);
    if arena.node_type(slot) == NodeType::TextInput {
        crate::control::bound_field_value(props).into_owned()
    } else {
        props.str(PropId::Value).unwrap_or("").to_owned()
    }
}

fn capture_value_targets(arena: &NodeArena, ops: &[Op], out: &mut Vec<(NodeKey, String)>) {
    for op in ops {
        let id = match op {
            Op::SetProp {
                id,
                prop: PropId::Value,
                ..
            }
            | Op::ClearProp {
                id,
                prop: PropId::Value,
            } => *id,
            _ => continue,
        };
        let Some(slot) = arena.slot_of(id) else {
            continue;
        };
        let key = arena.key(slot);
        if !out.iter().any(|(k, _)| *k == key) {
            out.push((key, shown_value(arena, slot)));
        }
    }
}
