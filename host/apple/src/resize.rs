//! The element resize event's rounds after layout (`exact_runner`'s
//! `resize`), run before a batch is finished, so the presenter hears the
//! resized handlers' commits in the batch whose layout raised them.
use super::*;

#[cfg(test)]
#[path = "geometry_facts_tests.rs"]
mod geometry_facts_tests;

#[cfg(test)]
#[path = "collection_settle_tests.rs"]
mod collection_settle_tests;

impl<D: DataSource> Host<D> {
    /// Commit a collection feedback turn and, when post-layout measurement
    /// (`measure_laid_out`) exposed newly visible unmounted rows in a
    /// synchronous build, continue realizing them into the same batch.
    pub(super) fn commit_collection_feedback(&mut self, bytes: &[u8], now_ms: f64) -> String {
        let decoded = exact_runner::CollectionFeedback::decode_with_fill(bytes).ok();
        match self.runner.collection_feedback_bytes(bytes) {
            Ok(mut result) => {
                let initial_built = self.runner.last_collection_built();
                if result.receipts.is_empty() && result.error.is_none() {
                    return self.finish_collection();
                }
                self.now_ms = self.now_ms.max(now_ms);
                for timed in &mut result.receipts {
                    timed.at_ms = self.now_ms;
                }
                let error = result.error.map(|e| format!("{e:?}"));
                let can_continue = error.is_none();
                self.in_inert_entry(|host| {
                    let (mut batch, mut error) =
                        host.commit_tree(&result.receipts, error, Batch::new());
                    if can_continue
                        && error.is_none()
                        && !host.native_mode()
                        && !host.layout_owed
                        && !host.layout_withheld
                    {
                        if let Some((fb, fill)) = decoded {
                            if !fill.create_only && !fill.no_build {
                                let mut built_total = initial_built.min(u32::MAX as usize) as u32;
                                let continuation = exact_runner::CollectionFeedback {
                                    measurements: Vec::new(),
                                    ..fb
                                };
                                for _ in 0..3 {
                                    let next_fill = if fill.glimpse {
                                        let Some(limit) = fill.limit else { break };
                                        let remaining = limit.saturating_sub(built_total);
                                        if remaining == 0 {
                                            break;
                                        }
                                        exact_runner::CollectionFill {
                                            limit: Some(remaining),
                                            continue_visible: true,
                                            ..fill
                                        }
                                    } else {
                                        exact_runner::CollectionFill {
                                            limit: fill.limit.map(|_| 0),
                                            continue_visible: true,
                                            ..fill
                                        }
                                    };
                                    match host
                                        .runner
                                        .collection_feedback_filled(continuation.clone(), next_fill)
                                    {
                                        Ok(mut next) => {
                                            if next.receipts.is_empty() {
                                                break;
                                            }
                                            let added = host
                                                .runner
                                                .last_collection_built()
                                                .min(u32::MAX as usize)
                                                as u32;
                                            built_total = built_total.saturating_add(added);
                                            for timed in &mut next.receipts {
                                                timed.at_ms = host.now_ms;
                                            }
                                            let (next_batch, next_err) =
                                                host.commit_tree(&next.receipts, None, batch);
                                            batch = next_batch;
                                            error = error.or(next_err);
                                            if added == 0
                                                || error.is_some()
                                                || host.layout_owed
                                                || host.layout_withheld
                                            {
                                                break;
                                            }
                                        }
                                        Err(e) => {
                                            error.get_or_insert(format!("{e:?}"));
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let arrange = host.arrange_after_commit(&mut batch);
                    host.group_after_commit(&mut batch);
                    host.commit_finish(batch, error.or(arrange))
                })
            }
            Err(error) => self.finish(Batch::new(), Some(format!("{error:?}"))),
        }
    }

    pub(super) fn finish_collection(&mut self) -> String {
        // A moved slack spacer lays out, which reads role colours (LLP 1121 stage 5).
        let _roles = self.runner.bind_roles();
        // Rearming an edge changes its window even without a view receipt.
        let mut batch = Batch::new();
        let (laid_out, error) = match self.sync_laid_out_slack(&mut batch) {
            Ok(true) => (true, self.layout(&mut batch).err()),
            Ok(false) => (false, self.emit_collections(&mut batch).err()),
            Err(error) => (false, Some(error)),
        };
        let deadline = self.runner.collection_timer_due_ms();
        if !laid_out
            && error.is_none()
            && self.finished_deadline == Some(self.route_overflow_due(deadline))
            && !self.presence.unauthored
            && !self.layout_owed
            && !self.layout_withheld
            && self
                .doc_watch
                .as_ref()
                .is_none_or(|watch| !watch.needs_retry())
            && self.canvas_captures.is_empty()
            && self.canvas_capture_waiting.is_empty()
        {
            // A preload may journal from another thread between reports.
            if let Some(preloads) = &self.preloads {
                for fact in preloads.journal() {
                    self.runner.log(format!(
                        "preload {} {} {:?}",
                        fact.name, fact.origin, fact.outcome
                    ));
                }
            }
            self.request_route_overflow();
            if batch.repeatable()
                && self.finished_deadline == Some(self.route_overflow_due(deadline))
            {
                if let Some(key) = self.quiet_collection_key() {
                    if let Some((previous, reply, bin)) = &self.quiet_collection {
                        if *previous == key && bin.is_some() == crate::batch::is_binary_wire() {
                            if let Some(bytes) = bin {
                                crate::batch::put_binary_wire(bytes.clone());
                            }
                            return reply.clone();
                        }
                    }
                }
            }
            self.state_onto(&mut batch);
            return self.write_batch(batch, None, true);
        }
        self.finish(batch, error)
    }

    pub(super) fn quiet_collection_key(&self) -> Option<[u64; 8]> {
        if self.stored
            || self.window_state_changed
            || !self.preload_content.is_empty()
            || !self.engine.quiescent()
            || self.engine.spatial()
        {
            return None;
        }
        self.runner.collection_reply_key()
    }

    pub(super) fn finish(&mut self, batch: Batch, error: Option<String>) -> String {
        self.finish_checked(batch, error, None, false).0
    }

    /// Runs final presentation, resize settlement, and batch encoding, returning
    /// `(batch_json, ok)` where `ok` reflects the exact final error (including any
    /// late resize-round error or, when `require_persisted`, failed store write)
    /// encoded into the batch.
    pub(super) fn finish_checked(
        &mut self,
        mut batch: Batch,
        error: Option<String>,
        error_prefix: Option<&str>,
        require_persisted: bool,
    ) -> (String, bool) {
        #[cfg(test)]
        {
            self.finish_passes += 1;
        }
        // A host's fact laid out again (a native control's measured size, an
        // inset, the text size): a box already moving was retargeted from where
        // it shows, and its new frame and offset go in one batch. Without the
        // offset the presenter showed the new frame with the old offset until
        // the next tick, which then put the box back where it started (#134).
        if self.presence.unauthored {
            self.present(&mut batch, false);
        }
        // Clear the mark first: the resize handlers below commit the app's own moves
        self.presence.unauthored = false;
        let _roles = self.runner.bind_roles(); // Its own, crossing (LLP 1121 stage 5).
        if let Some(documents) = self.turn.documents {
            documents(self);
        }
        let (mut batch, error) = self.resize_rounds(batch, error);
        let error = error.or_else(|| {
            (require_persisted && !self.pending_store_writes.is_empty())
                .then(|| "store persistence failed; retry required".to_string())
        });
        let error = error.map(|e| match error_prefix {
            Some(prefix) if !e.starts_with(prefix) => format!("{prefix}{e}"),
            _ => e,
        });
        let ok = error.is_none();
        self.emit_prose_markers(&mut batch);
        self.route_overflow.settled =
            error.is_none() && !batch.layout_provisional && !self.layout_owed;
        if let Some(canvas) = self.turn.canvas {
            (canvas.captures)(self, &mut batch);
        }
        self.state_onto(&mut batch);
        (self.write_batch(batch, error.as_deref(), true), ok)
    }

    /// Observe the viewport at the host's time, laying out due timer commits
    /// before resize notifications choose their depth threshold.
    pub fn resize_at(&mut self, width: f32, height: f32, now_ms: f64) -> String {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let candidate = exact_runner::Viewport {
            width: f64::from(width),
            height: f64::from(height),
            ..self.runner.viewport()
        };
        if let Err(e) = candidate.validate() {
            return self.refuse_call(format!("viewport: {e:?}"));
        }
        if let Err(batch) = self.advance_clock(now_ms) {
            return batch;
        }
        let owned = self.runner.enter_fire_budget();
        let (batch, error) = self.settle_resize_clock(Batch::new(), None);
        let out = if batch.needs_apply {
            self.defer_pending_view(super::fold::PendingView::resize(
                (width, height),
                self.now_ms,
            ));
            self.finish(batch, error)
        } else if let Some(mut pending) = self.presence.pending_view.take() {
            pending.merge(super::fold::PendingView::resize(
                (width, height),
                self.now_ms,
            ));
            self.apply_pending_view(pending, batch, error).0
        } else {
            self.resize_inner((width, height), None, None, true, batch, error, None)
                .0
        };
        if owned {
            self.runner.clear_fire_budget();
        }
        out
    }

    pub(super) fn commit_settled_receipts(
        &mut self,
        receipts: &[Timed],
        error: Option<String>,
        batch: Batch,
    ) -> (Batch, Option<String>) {
        if receipts.is_empty() {
            return (batch, error);
        }
        let (mut batch, error) = self.commit_tree(receipts, error, batch);
        let arrange = self.arrange_after_commit(&mut batch);
        self.group_after_commit(&mut batch);
        self.persist();
        self.emit_language(&mut batch);
        if let Some(drag) = self.turn.drag {
            (drag.emit_transforms)(self, &mut batch);
        }
        self.present(&mut batch, false);
        (batch, error.or(arrange))
    }

    pub(super) fn settle_resize_clock(
        &mut self,
        mut batch: Batch,
        error: Option<String>,
    ) -> (Batch, Option<String>) {
        let advanced = self.runner.advance_timed(self.now_ms);
        let error = error.or_else(|| advanced.error.map(|e| format!("{e:?}")));
        batch.needs_apply |= advanced.needs_apply;
        self.commit_settled_receipts(&advanced.receipts, error, batch)
    }

    /// Deliver the element resize event as the browser's loop does (Resize
    /// Observer 1 §3.4.1): every `resize` node whose content box changed,
    /// each round deeper than the last one's shallowest, each round's
    /// commits laid out and presented into `batch` before the next looks.
    pub(super) fn resize_rounds(
        &mut self,
        batch: Batch,
        error: Option<String>,
    ) -> (Batch, Option<String>) {
        let owned = self.runner.enter_fire_budget();
        let out = self.resize_rounds_budgeted(batch, error);
        if owned {
            self.runner.clear_fire_budget();
        }
        out
    }

    fn resize_rounds_budgeted(
        &mut self,
        mut batch: Batch,
        mut error: Option<String>,
    ) -> (Batch, Option<String>) {
        // Settle timers due before the first round when the host's clock moved
        // ahead of the runner without already settling (e.g. a tick before an
        // inset change). Never settle again between rounds: a shared budget
        // bounds firing and a newly armed `change` action waits for the next turn.
        if !self.runner.resize_due(0).is_empty()
            && !batch.needs_apply
            && error.is_none()
            && self.runner.now_ms() < self.now_ms
        {
            (batch, error) = self.settle_resize_clock(batch, error);
        }
        let mut depth = 0;
        loop {
            let due = self.runner.resize_due(depth);
            let Some(&(_, _, shallowest)) = due.first() else {
                break;
            };
            depth = shallowest + 1;
            let mut receipts = Vec::new();
            {
                let prev = self.in_resize.replace(true);
                struct Reset<'a>(&'a std::cell::Cell<bool>, bool);
                impl Drop for Reset<'_> {
                    fn drop(&mut self) {
                        self.0.set(self.1);
                    }
                }
                let _guard = Reset(&self.in_resize, prev);
                for (view, rect, _) in due {
                    if !self.runner.resize_delivered(view, rect) {
                        continue;
                    }
                    match self.runner.dispatch(view, Event::Resize(rect)) {
                        Ok(receipt) => receipts.push(Timed {
                            at_ms: self.now_ms,
                            receipt,
                        }),
                        Err(e) => {
                            error.get_or_insert(format!("{e:?}"));
                        }
                    }
                }
            }
            if receipts.is_empty() {
                continue;
            }
            let (next, e) = self.commit_tree(&receipts, None, batch);
            batch = next;
            let arrange = self.arrange_after_commit(&mut batch);
            error = error.or(e).or(arrange);
            self.persist();
            self.emit_language(&mut batch);
            if let Some(drag) = self.turn.drag {
                (drag.emit_transforms)(self, &mut batch);
            }
            self.present(&mut batch, false);
        }
        // Answer the geometry facts this layout changed, in a commit of their own laid out in
        // turn (LLP 1123 D6); the runner stops a chain of them at its bound
        match self.runner.refresh_geometry() {
            Ok(Some(receipt)) => {
                let timed = Timed {
                    at_ms: self.now_ms,
                    receipt,
                };
                let (next, e) = self.commit_tree(&[timed], None, batch);
                batch = next;
                let arrange = self.arrange_after_commit(&mut batch);
                self.persist();
                self.emit_language(&mut batch);
                if let Some(drag) = self.turn.drag {
                    (drag.emit_transforms)(self, &mut batch);
                }
                self.present(&mut batch, false);
                return self.resize_rounds(batch, error.or(e).or(arrange));
            }
            Ok(None) => {}
            Err(e) => {
                error.get_or_insert(format!("{e:?}"));
            }
        }
        self.resize_pending = self.runner.resize_settled();
        // Layout-only batches also owe SVG scenes, even without motion or a commit.
        self.emit_svg(&mut batch);
        (batch, error)
    }

    /// The SVG scenes, when the composition links SVG, and then the box
    /// animations this batch owes, when anything can move.
    pub(super) fn emit_svg(&mut self, batch: &mut Batch) {
        if let Some(scenes) = self.turn.svg {
            scenes(self, batch);
        }
        if let Some(motion) = self.turn.motion {
            (motion.turn)(self, batch);
        }
    }

    /// [`crate::link::TurnMotion`]'s turn: the boxes' lowered animations.
    pub(crate) fn emit_box_motion(&mut self, batch: &mut Batch) {
        self.svg
            .emit_boxes(self.runner.kernel(), &self.engine, batch);
    }

    /// [`crate::link::TurnLinks`]'s SVG scenes.
    pub(crate) fn emit_svg_scenes(&mut self, batch: &mut Batch) {
        for note in self.svg.emit_scenes(
            self.runner.kernel(),
            &self.engine,
            &self.paint.motion,
            batch,
        ) {
            self.runner.log(note);
        }
    }

    /// [`crate::link::TurnLinks`]'s documents.
    pub(crate) fn sync_documents(&mut self) {
        crate::doc_watch::sync(&mut self.doc_watch, &mut self.runner);
    }
}

impl<D: DataSource> Host<D> {
    /// IntersectionObserver queues one sampled batch per turn, unlike resize's
    /// depth loop. Run at the next pump, after the presenter applied the last
    /// batch. A callback's changed geometry is sampled on the following wake.
    pub(super) fn intersect_round(
        &mut self,
        batch: Batch,
        mut error: Option<String>,
    ) -> (Batch, Option<String>) {
        let due = self.runner.intersect_due();
        let mut receipts = Vec::new();
        for entry in due {
            if !self.runner.intersect_delivered(&entry) {
                continue;
            }
            match self.runner.dispatch(
                entry.view,
                Event::Intersect {
                    is_intersecting: entry.is_intersecting,
                    intersection_ratio: entry.intersection_ratio,
                },
            ) {
                Ok(receipt) => receipts.push(Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Err(e) => {
                    error.get_or_insert(format!("{e:?}"));
                }
            }
        }
        if receipts.is_empty() {
            return (batch, error);
        }
        let (mut batch, error) = self.commit_tree(&receipts, error, batch);
        let arrange = self.arrange_after_commit(&mut batch);
        self.persist();
        self.emit_language(&mut batch);
        if let Some(drag) = self.turn.drag {
            (drag.emit_transforms)(self, &mut batch);
        }
        self.present(&mut batch, false);
        self.resize_rounds(batch, error.or(arrange))
    }
}

#[cfg(test)]
mod intersect_tests {
    use super::*;
    struct Empty;
    impl DataSource for Empty {
        fn query(
            &mut self,
            name: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(name.into()))
        }
    }

    #[test]
    fn resize_observes_the_hosts_clock_and_arms_its_timer_there() {
        let plan = contract::compile(
            r#"component App
  state started = false
  state observed = -1
  state ended = -1
  task finish when started
    after(100, finish)
  action finish
    ended = performanceNow()
  action resized(w: number, h: number, r: DOMRectReadOnly)
    if w > 100
      observed = performanceNow()
      started = true
  view
    view width="100%" height=20 resize=resized
"#,
        )
        .unwrap()
        .encode();
        let (mut h, _) = Host::boot(
            &plan,
            Empty,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            100.,
            100.,
        )
        .unwrap();
        h.tick(500.);
        h.resize(200., 100.);
        assert_eq!(
            h.runner.slot("observed"),
            Some(&exact_plan::Value::Number(500.))
        );
        assert_eq!(h.runner.timer_due_ms(), Some(600.));
        h.advance(600.);
        assert_eq!(
            h.runner.slot("ended"),
            Some(&exact_plan::Value::Number(600.))
        );
    }

    #[test]
    fn timers_layout_before_resize_gathers_its_shallowest_notification() {
        let plan = contract::compile(
            r#"component App
  state wide = false
  state parentWidth = 0
  state childWidth = 0
  task grow mount
    after(100, grow)
  action grow
    wide = true
  action parent(w: number, h: number, r: DOMRectReadOnly)
    parentWidth = w
  action child(w: number, h: number, r: DOMRectReadOnly)
    childWidth = w
  view
    view width=(wide ? 300 : 100) resize=parent
      view width="100%" height=20 resize=child
"#,
        )
        .unwrap()
        .encode();
        let (mut h, _) = Host::boot(
            &plan,
            Empty,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            100.,
            100.,
        )
        .unwrap();
        h.now_ms = 200.;
        h.resize(200., 100.);
        assert_eq!(
            h.runner.slot("parentWidth"),
            Some(&exact_plan::Value::Number(300.))
        );
        assert_eq!(
            h.runner.slot("childWidth"),
            Some(&exact_plan::Value::Number(300.))
        );
    }

    #[test]
    fn native_intersect_mount_and_scroll_without_a_scroll_handler() {
        use exact_plan::Value;
        let source = include_str!("../../../scripts/fixtures/intersect.contract");
        let plan = contract::compile(source).unwrap().encode();
        let (mut h, batch) = Host::boot(
            &plan,
            Empty,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            400.0,
            400.0,
        )
        .unwrap();
        let batch: serde_json::Value = serde_json::from_str(&batch).unwrap();
        h.fulfill_all(vec![], 0.0);
        assert!(batch["error"].is_null(), "{batch}");
        assert_eq!(
            h.runner().slot("count").and_then(Value::as_number),
            Some(1.0)
        );
        assert_eq!(h.runner().slot("inside"), Some(&Value::Bool(false)));
        let key = h.runner().kernel().find_by_test_id("port")[0];
        let root = h.runner().kernel().arena().local_id(key.index);
        for (top, count, inside) in [(60.0, 2.0, true), (100.0, 2.0, true), (211.0, 3.0, false)] {
            h.runner_mut().scrolled(Some(root), 0.0, top);
            let batch: serde_json::Value =
                serde_json::from_str(&h.fulfill_all(vec![], 0.0)).unwrap();
            assert!(batch["error"].is_null(), "{batch}");
            assert_eq!(
                h.runner().slot("count").and_then(Value::as_number),
                Some(count)
            );
            assert_eq!(h.runner().slot("inside"), Some(&Value::Bool(inside)));
        }
    }
    #[test]
    fn native_intersect_waits_for_presented_authored_scroll() {
        use exact_plan::Value;
        let source = include_str!("../../../scripts/fixtures/intersect.contract")
            .replace("testId=\"port\"", "testId=\"port\" scrollTop=150");
        let plan = contract::compile(&source).unwrap().encode();
        let (mut h, _) = Host::boot(
            &plan,
            Empty,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            400.0,
            400.0,
        )
        .unwrap();
        assert_eq!(
            h.runner().slot("count"),
            Some(&Value::Number(0.0)),
            "the presenter has not applied the batch yet"
        );
        let key = h.runner().kernel().find_by_test_id("port")[0];
        let root = h.runner().kernel().arena().local_id(key.index);
        h.runner_mut().scrolled(Some(root), 0.0, 150.0);
        h.fulfill_all(vec![], 0.0);
        assert_eq!(h.runner().slot("count"), Some(&Value::Number(1.0)));
        assert_eq!(h.runner().slot("inside"), Some(&Value::Bool(true)));
        assert_eq!(h.runner().slot("ratio"), Some(&Value::Number(1.0)));
    }

    #[test]
    fn settle_resize_clock_defers_viewport_change_until_yielded_change_runs() {
        use exact_plan::Value;
        let source = r#"shape Viewport
  width: number
  height: number
component App
  resource vp = exactViewport() as shape Viewport
  state armed = false
  state seen = 0
  state rseen = 0
  action arm
    focus("field")
    armed = true
  action record
    seen = vp.height
  action resized(w: number, h: number, r: DOMRectReadOnly)
    rseen = h
  task t mount
    after(100, arm)
  task w when armed key=armed
    change(record)
  view
    column width="100%" height="100%" resize=resized
      input id="field" aria-label="field" height=20
"#;
        let plan = contract::compile(source).unwrap().encode();
        for via_view in [false, true] {
            let (mut h, _) = Host::boot(
                &plan,
                Empty,
                Box::new(exact_kernel::MonospaceMeasurer::default()),
                400.,
                200.,
            )
            .unwrap();
            let b0: serde_json::Value = serde_json::from_str(&if via_view {
                h.set_view_at(
                    None,
                    None,
                    None,
                    Some((400., 600.)),
                    None,
                    None,
                    None,
                    None,
                    &[],
                    &[],
                    crate::host::OwnerReports::default(),
                    Some(100.),
                )
            } else {
                h.resize_at(400., 600., 100.)
            })
            .unwrap();
            assert!(b0["error"].is_null(), "{b0}");
            assert_eq!(h.runner.slot("armed"), Some(&Value::Bool(true)));
            assert_eq!(
                h.runner.slot("seen"),
                Some(&Value::Number(0.)),
                "change must not run in the arming batch (via_view={via_view})"
            );
            assert_eq!(
                h.viewport(),
                (400., 200.),
                "viewport resize must wait for the yielded change action (via_view={via_view})"
            );
            assert_eq!(b0["timer_due_ms"].as_f64(), Some(100.));
            let b1: serde_json::Value = serde_json::from_str(&h.advance(100.)).unwrap();
            assert!(b1["error"].is_null(), "{b1}");
            assert_eq!(
                h.runner.slot("seen"),
                Some(&Value::Number(200.)),
                "yielded change must observe the pre-resize viewport (via_view={via_view})"
            );
            assert_eq!(b1["timer_due_ms"].as_f64(), Some(100.));
            let b2: serde_json::Value = serde_json::from_str(&h.advance(100.)).unwrap();
            assert!(b2["error"].is_null(), "{b2}");
            assert_eq!(h.viewport(), (400., 600.));
            assert_eq!(h.runner.slot("rseen"), Some(&Value::Number(600.)));
            assert!(b2["timer_due_ms"].is_null(), "{b2}");
        }
    }

    #[test]
    fn resize_rounds_shares_one_fire_budget_and_defers_newly_armed_change() {
        use exact_plan::Value;
        let source = r#"component App
  state n = 0
  state armed = false
  state ran = false
  action inc
    n = n + 1
  action mark
    ran = true
  action resized(w: number, h: number, r: DOMRectReadOnly)
    if h == 600
      armed = true
  task tick mount
    every(1, inc)
  task w when armed key=armed
    change(mark)
  view
    column width="100%" height="100%" resize=resized
      view width=10 height=10
"#;
        let plan = contract::compile(source).unwrap().encode();
        let (mut h, _) = Host::boot(
            &plan,
            Empty,
            Box::new(exact_kernel::MonospaceMeasurer::default()),
            400.,
            200.,
        )
        .unwrap();
        let b0: serde_json::Value = serde_json::from_str(&h.resize_at(400., 600., 5000.)).unwrap();
        assert_eq!(
            b0["error"],
            serde_json::json!("TimerFireLimit { limit: 4096 }"),
            "{b0}"
        );
        assert_eq!(
            h.runner.slot("n"),
            Some(&Value::Number(4096.)),
            "resize_rounds must not grant another fire budget"
        );
        assert_eq!(h.runner.slot("armed"), Some(&Value::Bool(true)));
        assert_eq!(
            h.runner.slot("ran"),
            Some(&Value::Bool(false)),
            "change armed during resize_rounds must wait for the next batch"
        );
        let _ = h.advance(5000.);
        let _ = h.advance(5000.);
        assert_eq!(h.runner.slot("ran"), Some(&Value::Bool(true)));
    }
}
