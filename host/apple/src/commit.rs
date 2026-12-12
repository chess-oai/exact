//! Receipt publication and the presentation that follows it.
use super::*;

impl<D: DataSource> Host<D> {
    /// Fill `out` with the event kinds `view` handles, reusing its buffer.
    pub(super) fn handlers_into(&self, view: ViewId, out: &mut Vec<EventKind>) {
        out.clear();
        let Some(node) = self
            .runner
            .plan_site_of(view)
            .filter(|_| self.runner.kernel().node(view).is_some())
        else {
            return;
        };
        let plan = self.runner.plan();
        out.extend(
            plan.node(node)
                .handlers
                .iter()
                .map(|h| plan.handler(h).event),
        );
    }

    /// [`crate::link::TurnMotion`]'s commit: what Core Animation can play
    /// of the motion a commit's sync started, and the rest resampled.
    pub(crate) fn lower_committed_motion(&mut self, sync: &MotionSync) {
        let runner = &self.runner;
        svg_lower::eligibility(
            runner.kernel(),
            &mut self.engine,
            sync,
            self.svg.box_motion,
            self.svg.live_filters,
            &|v| !runner.handlers_of(v).is_empty(),
        );
        svg_lower::hand_over_paths(runner.kernel(), &mut self.engine, self.svg.live_filters);
        // A reveal changes a held play without changing its style row.
        for (key, _) in &sync.animations {
            if let Some(view) = self.keys.get(&node_key(*key)).copied() {
                self.svg.element(runner.kernel(), view);
            }
        }
        for view in svg_lower::resample(
            runner.kernel(),
            &mut self.engine,
            self.svg.live_filters,
            &|v| !runner.handlers_of(v).is_empty(),
        ) {
            self.svg.element(self.runner.kernel(), view);
        }
    }

    pub(super) fn commit(&mut self, receipts: &[Timed], error: Option<String>) -> String {
        self.commit_into(receipts, error, Batch::new())
    }

    pub(super) fn commit_event(
        &mut self,
        receipts: &[Timed],
        error: Option<String>,
        strip_prevent: bool,
        needs_apply: bool,
    ) -> String {
        let mut batch = Batch::new();
        batch.needs_apply = needs_apply;
        let (mut batch, error) = self.commit_tree_inner(receipts, error, batch, strip_prevent);
        let arrange = self.arrange_after_commit(&mut batch);
        self.group_after_commit(&mut batch);
        self.commit_finish(batch, error.or(arrange))
    }

    pub(super) fn commit_into(
        &mut self,
        receipts: &[Timed],
        error: Option<String>,
        batch: Batch,
    ) -> String {
        let (mut batch, error) = self.commit_tree(receipts, error, batch);
        // A receipt can end an Arrange contact; its terminal runs at receipt time.
        let arrange = self.arrange_after_commit(&mut batch);
        self.group_after_commit(&mut batch);
        self.commit_finish(batch, error.or(arrange))
    }

    /// The receipts into the mirror, the engine and layout; not yet presented.
    pub(super) fn commit_tree(
        &mut self,
        receipts: &[Timed],
        error: Option<String>,
        batch: Batch,
    ) -> (Batch, Option<String>) {
        self.commit_tree_inner(receipts, error, batch, false)
    }

    fn commit_tree_inner(
        &mut self,
        receipts: &[Timed],
        error: Option<String>,
        mut batch: Batch,
        strip_prevent: bool,
    ) -> (Batch, Option<String>) {
        let _roles = self.runner.bind_roles(); // Its own, crossing (LLP 1121 stage 5).
        let height_target_error = self.apply_receipts(receipts, &mut batch, true);
        // A route the commits show in place of another, or present, waits for the block its host gives it once the
        // platform has placed its controller, so it is laid out once, in that block (LLP 1123, "A route in place of
        // another", "a presented owner waits for its block")
        if !receipts.is_empty() {
            let created: Vec<NodeKey> = (receipts.iter())
                .flat_map(|t| t.receipt.created.iter().copied())
                .collect();
            self.runner.kernel_mut().hold_in_place(&created);
            self.runner.kernel_mut().hold_presented(&created, false);
        }
        // An advance, a list's feedback, an action, a pump of replies or a
        // module's event whose commits changed no node (state nothing shows;
        // a `sent` reader answered at each MIDI message's time, LLP 1125 D6,
        // read by nothing on screen; a scroll that mounted no row) lays out
        // only what such a commit can move (`inert_layout`), not a whole
        // layout and paint order walk.
        let inert = self.inert_entry && receipts.iter().all(|t| unchanged(&t.receipt));
        let layout_error = if height_target_error.is_some() {
            self.clear_renewed_measures();
            self.layout_owed = true;
            height_target_error
        } else if inert {
            self.clear_renewed_measures();
            self.inert_layout(&mut batch, !receipts.is_empty()).err()
        } else {
            // The flag ends with this layout, even when a panic unwinds
            // through it to a caller that keeps the host
            self.presence.committed = !receipts.is_empty();
            let laid =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.layout(&mut batch)));
            self.presence.committed = false;
            self.clear_renewed_measures();
            laid.unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                .err()
        };
        if layout_error.is_some() && !receipts.is_empty() {
            self.emit_ranks(&mut batch);
        }
        if let Some(canvas) = self.turn.canvas {
            (canvas.turn)(self, &mut batch);
        }
        let surfaces = self.runner.take_surface_updates();
        if !self.holds_told.quit_drain {
            for s in surfaces {
                batch.surface(&s);
            }
        }
        // The capabilities the actions called, after their commits, in order.
        self.emit_router(&mut batch);
        let commands = self.runner.take_commands();
        if !self.holds_told.quit_drain {
            for c in commands {
                if strip_prevent && c.name == "preventDefault" {
                    continue;
                }
                batch.command(&c.name, &c.args, c.source);
            }
        }
        batch.timed(&mut self.runner, false);
        (batch, error.or(layout_error))
    }

    /// Publish `receipts` into the mirror, batch, flat state, and motion engine;
    /// `auto_register_heights`: an app's commit may adopt a height owner, a
    /// layout's own slack receipt never does.
    fn apply_receipts(
        &mut self,
        receipts: &[Timed],
        batch: &mut Batch,
        auto_register_heights: bool,
    ) -> Option<String> {
        self.native_retire_removed_owner(batch);
        self.native_note_receipts(receipts);
        // A commit that changed no node cannot move a route's overflow; marking
        // it would wake a reply pump after every firing of an idle timer.
        self.route_overflow.dirty |= receipts.iter().any(|t| !unchanged(&t.receipt));
        self.close_new_top_layer(receipts);
        if receipts.iter().any(|t| !unchanged(&t.receipt)) {
            if self.runner.roots() != self.roots {
                self.flat.order_all_dirty = true;
            }
            for t in receipts {
                for key in &t.receipt.destroyed {
                    if let Some(&id) = self.keys.get(key) {
                        self.flat.potentials.remove(&id);
                        if self.roots.contains(&id) {
                            self.flat.order_all_dirty = true;
                        }
                    }
                }
            }
            self.note_receipts_for_order(receipts);
            self.prepare_flat(batch);
        }
        let mut repaint = Vec::new();
        let mut omitted_gone = IdSet::default();
        let mut omitted_owners = IdSet::default();
        let mut omitted_unknown_owner = false;
        // A box whose transform carried overflow was destroyed or lost it: the
        // scrollers it left, which its new parent chain does not reach, re-measure.
        let mut lost_transform = false;
        let mut handlers = Vec::new();
        let mut touched_emit = Vec::new();
        let mut reconcile_fields = Vec::new();
        for t in receipts {
            let r = &t.receipt;
            // Flights capture their leavers before an exit takes them
            // out of the presenter's maps (LLP 1013.000 D4.1).
            self.begin_flights(r, batch);
            if let Some(motion) = self.turn.motion {
                (motion.exits)(self, r, batch);
            }
            for key in &r.destroyed {
                if let Some(id) = self.keys.remove(key) {
                    lost_transform |= self.mirror.get(&id).is_some_and(|m| m.overflow_transform);
                    self.ranks.remove(&id);
                    self.flat.potentials.remove(&id);
                    self.flat.paths.remove(&id);
                    self.paint.runs.remove(&id);
                    self.paint.opacities.remove(&id);
                    self.paint.visibilities.remove(&id);
                    self.paint.run_visibilities.remove(&id);
                    if let Some((owner, _)) = self.inline_runs.remove(&id) {
                        self.dirty_paragraphs.insert(owner);
                    } else if self.svg.destroyed(id) {
                        self.mirror.remove(&id);
                    } else if !self.native_selected_id(id) {
                        let omitted = self.flat.nodes.remove(&id);
                        if omitted {
                            omitted_gone.insert(id);
                            if let Some(owner) = self.flat.hit_owner.remove(&id) {
                                omitted_owners.insert(owner);
                                self.flat.dirty_hit_parents.insert(owner);
                            } else {
                                omitted_unknown_owner = true;
                                self.flat.dirty_hits_all = true;
                            }
                        }
                        self.mirror.remove(&id);
                        self.end_flight_of(id);
                        let motion = self.turn.motion;
                        let held = motion.is_some_and(|m| (m.exit_holds)(self, id, batch));
                        if !held && !omitted {
                            batch.destroy(id);
                        }
                    }
                    self.transform_drags.remove(id);
                }
            }
            repaint.extend(self.renew_views(r, batch));
            for key in &r.created {
                if let Some(node) = self.runner.kernel().node_by_key(*key) {
                    let id = node.id;
                    self.handlers_into(id, &mut handlers);
                    self.create(id, &handlers, batch);
                }
            }
            for key in &r.touched {
                if let Some(node) = self.runner.kernel().node_by_key(*key) {
                    let id = node.id;
                    let had = self.mirror.get(&id).is_some_and(|m| m.overflow_transform);
                    if self.prepare_touched_node(id, node.paragraph_stamp(), batch)
                        && !touched_emit.contains(&id)
                    {
                        touched_emit.push(id);
                    }
                    lost_transform |=
                        had && !self.mirror.get(&id).is_some_and(|m| m.overflow_transform);
                }
            }
            if let Some(k) = r.reconcile_field {
                reconcile_fields.push(k);
            }
        }
        let empty_owners = IdSet::default();
        self.withdraw_flat_hits(
            &omitted_gone,
            if omitted_unknown_owner {
                &empty_owners
            } else {
                &omitted_owners
            },
            batch,
        );
        // The `portal` movers placement moved this batch or before.
        let mut movers: Vec<ViewId> = self.declared_told.iter().map(|&(m, _)| m).collect();
        if !receipts.is_empty() {
            self.tell_declared_parents(batch);
            movers.extend(self.declared_told.iter().map(|&(m, _)| m));
        }
        // Receipts share the final kernel tree. A parent touched by an early
        // timer can already name a child created by a later timer in this seek.
        // All surviving views must exist before any final child list is attached.
        let mut parents: Vec<ViewId> = (receipts.iter())
            .flat_map(|t| t.receipt.created.iter().chain(t.receipt.touched.iter()))
            .filter_map(|key| self.runner.kernel().node_by_key(*key).map(|n| n.id))
            .collect();
        // A list that receives a mover goes first, so a presenter moves its
        // view in one step: AppKit keeps the focus of a view it moves, not of
        // one removed and then added (LLP 1013.002 D5).
        if !movers.is_empty() {
            parents.sort_by_key(|&id| !self.receives(id, &movers));
        }
        for id in parents {
            if !self.flat.nodes.is_empty() {
                if self.flat.nodes.contains(&id) {
                    self.flat.paths_dirty = true;
                    if let Some(parent) = self.presented_parent(id) {
                        self.flat.dirty_hit_parents.insert(parent);
                    }
                } else if self.flat.hits.contains_key(&id) {
                    self.flat.dirty_hit_parents.insert(id);
                    self.flat.paths_dirty = true;
                } else if let Some(node) = self.runner.kernel().node(id) {
                    let mut saw_flat = false;
                    for c in node.children() {
                        if self.flat.nodes.contains(&c) {
                            saw_flat = true;
                            self.flat.dirty_path_nodes.insert(c);
                        }
                    }
                    if saw_flat {
                        self.flat.dirty_hit_parents.insert(id);
                    }
                }
            }
            self.emit_children(id, batch);
            if lost_transform {
                self.queue_ancestor_scrollers(id);
            }
        }
        for id in std::mem::take(&mut self.flat.parents) {
            if self.runner.kernel().node(id).is_some() {
                self.emit_children(id, batch);
                if lost_transform {
                    self.queue_ancestor_scrollers(id);
                }
            }
        }
        self.refresh_flat_paths();
        let roots = self.runner.roots();
        if roots != self.roots {
            self.roots = roots.clone();
            self.flat.order_all_dirty = true;
            batch.roots(&roots);
        }
        if !receipts.is_empty() {
            self.emit_title(batch);
            if self.has_heads {
                self.emit_route_head_titles(batch);
            }
        }
        let mut height_target_error = None;
        // Runner receipts retain due-time order. Unobserved motion starts at
        // that due time; a late receipt cannot rewind an already presented
        // frame/hold. Match Web's floor at the engine's current presentation
        // time, not this batch's final time. No timer work enters pointer moves.
        for (i, t) in receipts.iter().enumerate() {
            let seek = self.engine.advance(self.engine_time(t.at_ms));
            debug_assert!(seek.is_ok(), "the clock never runs backwards here");
            let (first, kernel) = (self.before_first_frame(), self.runner.kernel_mut());
            kernel.coalesce_restated(&t.receipt, &mut self.engine, first);
            let mut sync = self.runner.kernel().motion_sync(&t.receipt);
            self.presence.looks.apply(self.runner.kernel(), &mut sync);
            self.spare_exits(&mut sync);
            let applied = sync.apply(&mut self.engine);
            debug_assert!(applied.is_ok(), "kernel rows are always valid engine input");
            if let Some(motion) = self.turn.motion {
                (motion.commit)(self, &sync);
                (motion.play_exits)(self, batch);
            }
            self.start_flights(&t.receipt);
            if let Some(motion) = self.turn.motion {
                (motion.seed_layout)(self, &t.receipt, batch);
            }
            self.sync_paint(&t.receipt, batch);
            if let Some(drag) = self.turn.drag {
                (drag.reconcile_heights)(self, batch, auto_register_heights);
            }
            let synced = self.sync_height_owner();
            debug_assert!(synced.is_ok(), "validated height sync");
            if let Some(motion) = self.turn.motion {
                if let Err(error) = (motion.heights)(self) {
                    height_target_error.get_or_insert(error);
                }
            }
            // Latest target/declaration must reach the held slot before an
            // invalidated header or transform drag cancels it (negative delays
            // sample at once). A view change's restated `translate` belongs to
            // its own receipt, the last.
            if i + 1 == receipts.len() {
                self.restate_translation(batch);
            }
            if let Some(drag) = self.turn.drag {
                (drag.cancel_invalid_height)(self);
                (drag.reconcile_transforms)(self, batch);
            }
        }
        let seek = self.engine.advance(self.engine_time(self.now_ms));
        debug_assert!(seek.is_ok(), "the clock never runs backwards here");
        for id in touched_emit {
            self.emit_updated_node(id, None, batch);
        }
        self.emit_paragraphs(batch);
        for key in reconcile_fields {
            if let Some(node) = self.runner.kernel().node_by_key(key) {
                // A textarea is sent its value as written: the Markdown editor
                // keeps its source's CR (LLP 1045), matching `paragraph.rs`.
                let value = if node.node_type == NodeType::TextInput
                    && node.props.str(PropId::SemanticTag) == Some("textarea")
                {
                    node.props.str(PropId::Value).unwrap_or("").to_owned()
                } else {
                    exact_kernel::control::bound_value(node.node_type, node.props).into_owned()
                };
                batch.props(node.id, &[("value", value)], &[]);
            }
        }
        self.repaint_renewed(&repaint, batch);
        height_target_error
    }

    /// Measure laid-out rows and publish any slack-spacer receipt into `batch`.
    pub(super) fn sync_laid_out_slack(&mut self, batch: &mut Batch) -> Result<bool, String> {
        if self.native_mode() {
            return Ok(false);
        }
        let measured = self.runner.measure_laid_out_rows();
        let Some(receipt) = measured.map_err(|e| format!("{e:?}"))? else {
            return Ok(false);
        };
        debug_assert!(receipt.exits.is_empty() && receipt.handoffs.is_empty());
        let _roles = self.runner.bind_roles(); // Its own, crossing (LLP 1121 stage 5).
        let at_ms = self.now_ms;
        (self.apply_receipts(&[Timed { at_ms, receipt }], batch, false)).map_or(Ok(true), Err)
    }

    pub(super) fn emit_route_head_titles(&mut self, batch: &mut Batch) {
        if cfg!(any(target_os = "ios", test)) {
            for (id, title) in self.runner.route_head_titles() {
                if let Some(view) = self.mirror.get_mut(&id) {
                    view.derived_prop(
                        id,
                        PropId::HeadTitle.name(),
                        title.map(str::to_owned),
                        batch,
                    );
                }
            }
        }
    }

    /// @ref LLP 1038 D7 — report the final revision even if the selected visit stayed the same.
    pub(super) fn emit_router(&mut self, batch: &mut Batch) {
        let revision = self.runner.router_revision();
        let change = self.runner.take_router_change();
        if revision != self.reported_router_revision || change.is_some() {
            self.reported_router_revision = revision;
            batch.router(revision, change.as_ref());
        }
    }

    /// Persist, then the presentation after every commit in the batch.
    pub(super) fn commit_finish(&mut self, mut batch: Batch, error: Option<String>) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        self.persist();
        self.emit_language(&mut batch);
        if let Some(drag) = self.turn.drag {
            (drag.emit_transforms)(self, &mut batch);
        }
        self.present(&mut batch, false);
        self.finish(batch, error)
    }

    /// Like [`Self::commit_finish`], also flagging any failed `persist()` store
    /// write (including writes produced during `resize_rounds`) as an error and
    /// returning `(batch_json, ok)` in lockstep with the emitted batch.
    pub(super) fn commit_finish_checked(
        &mut self,
        mut batch: Batch,
        error: Option<String>,
        error_prefix: Option<&str>,
    ) -> (String, bool) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        self.persist();
        self.emit_language(&mut batch);
        if let Some(drag) = self.turn.drag {
            (drag.emit_transforms)(self, &mut batch);
        }
        self.present(&mut batch, false);
        self.finish_checked(batch, error, error_prefix, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::MonospaceMeasurer;
    use exact_runner::{DataError, Event};

    struct NoData;
    impl DataSource for NoData {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    #[test]
    fn reconciled_textarea_keeps_raw_cr_and_crlf_while_input_strips_line_breaks() {
        let app = "component App\n  state body = \"a\\u{000D}\\nb\\u{000D}c\"\n  state line = \"x\\u{000D}\\ny\"\n  action ignore(next: string)\n    body = body\n    line = line\n  view\n    column\n      textarea value=body input=ignore testId=\"ta\"\n      input value=line input=ignore testId=\"inp\"\n";
        let plan = contract::compile(app).unwrap().encode();
        let (mut host, _) = Host::boot(
            &plan,
            NoData,
            Box::new(MonospaceMeasurer::default()),
            300.0,
            200.0,
        )
        .unwrap();
        let view = |host: &Host<NoData>, test_id: &str| {
            let k = host.runner.kernel();
            k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
        };
        let ta = view(&host, "ta");
        let inp = view(&host, "inp");

        let ta_batch: serde_json::Value =
            serde_json::from_str(&host.dispatch(ta, Event::Input("edited".into()))).unwrap();
        let ta_value = ta_batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "props" && op["id"] == ta)
            .and_then(|op| op["set"]["value"].as_str());
        assert_eq!(ta_value, Some("a\r\nb\rc"));

        let inp_batch: serde_json::Value =
            serde_json::from_str(&host.dispatch(inp, Event::Input("edited".into()))).unwrap();
        let inp_value = inp_batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|op| op["op"] == "props" && op["id"] == inp)
            .and_then(|op| op["set"]["value"].as_str());
        assert_eq!(inp_value, Some("xy"));
    }
}
