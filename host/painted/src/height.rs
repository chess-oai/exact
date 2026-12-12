//! One explicitly registered numeric border-box panel. No gesture recognition.
use super::*;
use exact_kernel::{BoxSizing, CommitReceipt, Offer, PresentedHeight};

impl<D: DataSource> Host<D> {
    /// Register one panel at the current clock. Invalid replacement is atomic.
    /// This trial requires one root and explicit border-box authoring: a frame's
    /// height is then the actual used CSS height, including min/max constraints.
    pub fn set_height_owner(&mut self, view: Option<ViewId>) -> Result<(), String> {
        let next = view
            .map(|view| {
                let key = self.kernel().node(view).ok_or("unknown height owner")?.key;
                Ok::<_, String>(key)
            })
            .transpose()?;
        if next == self.height_owner {
            return Ok(());
        }
        if let Some(key) = next {
            self.validate_height_owner(key)?;
        }
        if let Some(old) = self.height_owner {
            self.engine
                .remove_property(motion_node(old), Property::Height);
        }
        self.height_owner = next;
        self.height_bindings.automatic = false;
        self.retire_height_binding();
        self.layout()?;
        self.present();
        Ok(())
    }

    /// Generation-bound registration. Temporary ineligibility retires playback,
    /// but keeps registration; destruction requires explicit registration again.
    pub fn height_owner(&self) -> Option<NodeKey> {
        self.height_owner
    }

    pub(super) fn validate_height_owner(&self, key: NodeKey) -> Result<(), String> {
        if self.runner.roots().len() != 1 {
            return Err("height requires a single root".into());
        }
        let node = self
            .kernel()
            .node_by_key(key)
            .ok_or("unknown height owner")?;
        if node.style.box_sizing != BoxSizing::BorderBox {
            return Err("height trial requires box-sizing: border-box".into());
        }
        let (hidden, inert) = self.route_visibility(node.id);
        if hidden || inert || self.kernel().height_target(key).is_none() {
            return Err("height owner is hidden, detached, or not numeric px".into());
        }
        Ok(())
    }

    pub(super) fn sync_height_owner(&mut self) -> Result<(), String> {
        let Some(key) = self.height_owner else {
            return Ok(());
        };
        let mut sync = self.kernel().height_motion_sync(key);
        if self.validate_height_owner(key).is_err() {
            sync = MotionSync {
                retired: vec![(motion_node(key), Property::Height)],
                ..Default::default()
            };
        }
        if self.kernel().node_by_key(key).is_none() {
            self.height_owner = None;
        }
        sync.apply(&mut self.engine)
            .map_err(|e| format!("height sync: {e:?}"))
    }

    pub(super) fn height_active(&self) -> bool {
        self.height_owner
            .is_some_and(|key| self.engine.is_active(motion_node(key), Property::Height))
    }

    fn current_height_projection(&self) -> Result<Option<PresentedHeight>, String> {
        self.height_owner
            .filter(|_| self.height_active())
            .map(|node| {
                let value = self
                    .engine
                    .value(motion_node(node), Property::Height)
                    .expect("active height slot");
                Ok(PresentedHeight {
                    node,
                    epoch: self.kernel().epoch(),
                    px: height_px(value.x)?,
                })
            })
            .transpose()
    }

    /// The size a text field's own font starts at, `px` points, where the
    /// page's initial 16 is not it: a shell that hosts the platform's field
    /// sets it by the device's font scale (LLP 1115.001 D8), and under the
    /// Material look a button's with it, whose title is label-large in sp.
    /// Laid out again when a field read it; whether anything changed.
    pub fn set_field_font_size(&mut self, px: f32) -> Result<bool, String> {
        let mut styles = crate::paint::control::control_text_styles();
        styles.field.size = px;
        styles.textarea.size = px;
        if crate::paint::look::material() {
            styles.button.size = px;
        }
        self.set_control_text_styles(styles)
    }

    pub(crate) fn set_control_text_scale(&mut self, scale: f32) -> Result<bool, String> {
        // Under the neutral look controls follow the root font size rather than
        // Material's fixed control text styles (LLP 1104 D4; LLP 1115.000 D17).
        if crate::paint::look::neutral() {
            return Ok(false);
        }
        let mut styles = crate::paint::control::control_text_styles();
        for font in [&mut styles.field, &mut styles.textarea, &mut styles.button] {
            font.size *= scale;
        }
        self.set_control_text_styles(styles)
    }

    pub(crate) fn set_control_text_styles(
        &mut self,
        styles: exact_kernel::ControlTextStyles,
    ) -> Result<bool, String> {
        let field_fonts = (!crate::paint::look::neutral())
            .then(|| crate::paint::control::control_field_fonts(&styles));
        let kernel = self.runner.kernel_mut();
        let env = exact_kernel::Env {
            control_text_styles: Some(styles),
            field_fonts,
            ..kernel.env().clone()
        };
        match kernel.set_env(env) {
            Ok(true) => self.layout_unauthored().map(|_| true),
            Ok(false) => Ok(false),
            Err(e) => Err(format!("field font: {e:?}")),
        }
    }

    // Mandatory layout entries always reconcile eligibility and use fresh epochs.
    // Failed layout invalidates this cache; unchanged samples must retry recovery.
    pub(crate) fn layout(&mut self) -> Result<bool, String> {
        if !self.runner.kernel().restated_is_empty() {
            self.seek_for_restate();
        }
        let laid_out = self.layout_rows();
        self.restate_translation();
        laid_out
    }

    pub(super) fn note_receipt(&mut self, r: &CommitReceipt, at_ms: f64) {
        self.snap_changes.commit(self.runner.kernel(), r);
        self.flow_damage.commit(self.runner.kernel(), r);
        self.row_dirty.commit(r, at_ms);
        for key in &r.destroyed {
            self.forget_height_handle(*key);
            self.forget_transform_handle(*key);
            if let Some(id) = self.keys.remove(key) {
                self.presented.remove(&id);
                self.transformed_presented.remove(&id);
                self.values.replace(id);
            }
        }
        for key in &r.created {
            if let Some(node) = self.runner.kernel().node_by_key(*key) {
                self.keys.insert(*key, node.id);
            }
        }
    }

    /// Advance the engine to `at_ms` and tell it `r`'s motion. A pointer sample may
    /// advance presentation past an overdue timer. Keep runner due-time order, but never
    /// replay the engine backwards, nor run it past the host's clock: a live runner
    /// observes an input's commit at a sample after the input's time, and the gesture
    /// that follows (a release ending its hold) runs on at it.
    pub(super) fn sync_motion_receipt(&mut self, r: &CommitReceipt, at_ms: f64, pan: bool) {
        let t = (at_ms.min(self.now_ms) / 1000.0).max(self.engine.now());
        let seek = self.engine.advance(t);
        debug_assert!(seek.is_ok(), "the clock never runs backwards here");
        let first = self.before_first_present();
        let k = self.runner.kernel_mut();
        k.coalesce_restated(r, &mut self.engine, first);
        let mut sync = k.motion_sync(r);
        self.looks_shown.motion.apply(k, &mut sync);
        self.promote_drag_layers(&sync, pan);
        let applied = sync.apply(&mut self.engine);
        debug_assert!(applied.is_ok(), "kernel rows are always valid engine input");
        self.relook(r);
        self.retire_svg_geometry(&sync.retired);
        self.lower_eligibility(&sync);
    }

    fn layout_rows(&mut self) -> Result<bool, String> {
        let mut changed = self.layout_anchored()?;
        if changed && !self.navigation.bars.stacks.is_empty() {
            // Clearance can change an intrinsically sized route's box and move
            // its edges again. Use the same bound as the UIKit cover delivery.
            for _ in 0..8 {
                if !self.project_bars() || !self.layout_anchored()? {
                    break;
                }
            }
        }
        // Measure settled rows after bar-clearance reflow (LLP 1010 §6.5); re-lay out
        // at most twice (inner list, then enclosing list) when a slack spacer moves.
        if self.content_region.is_none() {
            for _ in 0..2 {
                let measured = self.runner.measure_laid_out_rows();
                let Some(r) = measured.map_err(|e| format!("{e:?}"))? else {
                    break;
                };
                debug_assert!(r.exits.is_empty() && r.handoffs.is_empty());
                // Apply translates restated on the nodes this receipt touches before its motion sync coalesces them away
                self.restate_translation();
                self.note_receipt(&r, self.now_ms);
                self.sync_motion_receipt(&r, self.now_ms, false);
                self.layout_anchored()?;
                changed = true;
            }
        }
        self.scroll_anchors
            .laid_out(self.runner.kernel(), &self.runner.roots());
        // @ref LLP 1057.003 D5 — scroll and view timelines, placed from
        // the layout; feed any known presenter scroll offset before installing
        // bindings so a freshly paused consumer locks at that offset, not 0.
        let placed = self.runner.kernel_mut().place_timelines();
        for s in self.runner.kernel().timeline_scrollers() {
            let (x, y) = self.runner.scroll_offset((!s.page).then_some(s.view));
            self.engine.set_scroll_offset(s.node, x, y);
        }
        for &(node, binding) in &placed {
            self.engine.set_animation_timeline(node, binding);
        }
        self.relower(placed.iter().map(|(node, _)| *node));
        Ok(changed)
    }

    fn layout_anchored(&mut self) -> Result<bool, String> {
        if crate::paint::look::neutral() {
            let handlers = self.runner.handlers();
            self.runner.kernel_mut().project_bar_symbols(&|id| {
                handlers
                    .get(&id)
                    .is_some_and(|kinds| kinds.contains(&exact_plan::EventKind::Press))
            });
        }
        if let Some((text, installed)) = self.font_sync.as_mut() {
            if self.runner.runtime_font_count() != *installed {
                text.borrow_mut().install_runtime(
                    self.runner.plan().stacks.len(),
                    &self.runner.runtime_font_stacks(),
                );
                *installed = self.runner.runtime_font_count();
            }
        }
        #[cfg(test)]
        {
            self.layout_calls += 1;
        }
        self.height_layout_valid = false;
        self.sync_height_owner()?;
        let projection = self.current_height_projection()?;
        let (w, h) = self.viewport;
        if let Some(region) = &mut self.content_region {
            region.validate_lifetime(self.runner.kernel())?;
            if projection.is_some() {
                return Err("content region does not compose with height projection".into());
            }
            let roots = self.runner.roots();
            if roots.len() != 1 {
                return Err("content region lost its single root".into());
            }
            region.collection_context(self.runner.kernel(), &self.runner.collections())?;
            let changed =
                region.layout(self.runner.kernel_mut(), roots[0], Offer::definite(w, h))?;
            if let Some(receipt) = region.receipt() {
                self.runner.report_flow_skipped(&receipt.shell.flow_skipped);
                self.runner.moved(&receipt.shell.changed);
                self.flow_damage.layout(&receipt.shell);
                self.row_dirty.layout(&receipt.shell);
                if !receipt.shell.restyled.is_empty() {
                    self.safe_area.note_restyled();
                }
            }
            self.height_projection = None;
            self.height_layout_valid = true;
            return Ok(changed);
        }
        let mut changed = false;
        for root in self.runner.roots() {
            let kernel = self.runner.kernel_mut();
            let receipt = crate::text::cache::deferring_eviction(|| {
                kernel.compute_layout_presented(root, Offer::definite(w, h), projection.as_slice())
            })
            .map_err(|e| format!("layout: {e:?}"))?;
            // @ref LLP 1043.000 §3 D4/D7 — flow-only changes damage the paragraph.
            self.runner.report_flow_skipped(&receipt.flow_skipped);
            self.runner
                .report_fragment_skipped(&receipt.fragment_skipped);
            self.runner.moved(&receipt.changed);
            self.flow_damage.layout(&receipt);
            self.row_dirty.layout(&receipt);
            if !receipt.restyled.is_empty() {
                self.safe_area.note_restyled();
            }
            changed |= !receipt.changed.is_empty()
                || !receipt.flow_changed.is_empty()
                || !receipt.restyled.is_empty();
        }
        self.height_projection = projection;
        self.height_layout_valid = true;
        Ok(changed)
    }

    // Compare projected CSS samples, not is_active: a held panel is active but
    // quiescent. Translate ticks and identical held updates must not call layout.
    pub(super) fn layout_motion(&mut self) -> Result<bool, String> {
        if self.height_layout_valid && self.current_height_projection()? == self.height_projection {
            Ok(false)
        } else {
            self.layout()
        }
    }

    pub(super) fn present_hold(&mut self) -> Result<(), String> {
        let result = self.layout_motion();
        // Drain every property dirtied by advance, not just the held property.
        self.present();
        result.map(|_| ())
    }
}

#[cfg(test)]
#[path = "height_tests.rs"]
mod tests;

fn height_px(raw: f64) -> Result<f32, String> {
    if !raw.is_finite() || raw > f32::MAX as f64 {
        return Err("height presentation exceeds finite layout range".into());
    }
    Ok(raw.max(0.) as f32)
}
