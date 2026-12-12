//! One primary Arrange contact and its terminal settling lease; no item graph.
use super::arrange_geometry::{finite, Mapping};
use super::contact::{Candidate, HeldKind, Hold};
use super::*;
use exact_kernel::{motion::motion_node, NodeKey};
use exact_motion::{HoldEnd, HoldToken, Property, Value, VelocityTracker};
use exact_runner::{ReorderBinding, ReorderToken};

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Active,
    Committing,
    Settling,
}

pub(super) struct State {
    binding: ReorderBinding,
    token: ReorderToken,
    hold: HoldToken,
    pin: ViewId,
    pin_owned: bool,
    mapping: Mapping,
    scroll: f32,
    phase: Phase,
    // Edge scrolling starts with the first drag sample after the row lifts.
    point: Option<(f32, f32)>,
    edge_clock: Option<f64>,
    sample_ms: Option<f64>,
    velocity_ms: Option<f64>,
}
impl<D: DataSource> Presenter<D> {
    pub(super) fn cancel_reorder(&mut self, id: &str) -> Result<(), String> {
        let token = self.group.as_ref().map(|s| s.token).or_else(|| {
            self.arrange
                .as_ref()
                .filter(|s| s.phase == Phase::Active)
                .map(|s| s.token)
        });
        let Some(token) = token else { return Ok(()) };
        let source = self.host.kernel().node_by_key(token.list());
        if source.and_then(|n| n.props.str(PropId::Id)) != Some(id)
            || self
                .host
                .runner()
                .reorder_frame(token)
                .is_none_or(|f| f.phase != exact_runner::ReorderPhase::Active)
        {
            return Ok(());
        }
        let now = self.host.now();
        if self.group.is_some() {
            if !self.group_keyed() {
                self.contact.take();
            }
            self.end_group(false, now)?;
        } else {
            self.contact.take_if(|c| {
                c.hold
                    .as_ref()
                    .is_some_and(|h| matches!(h.kind, HeldKind::Arrange(t) if t == token))
            });
            self.end_arrange(token, None, now)?;
        }
        Ok(())
    }
    pub(super) fn arrange_candidate(&self, hit: NodeKey) -> Option<Candidate> {
        if !self.input_live(hit) {
            return None;
        }
        let mut at = Some(hit);
        while let Some(key) = at {
            let node = self.host.kernel().node_by_key(key)?;
            if node.props.str(PropId::ReorderFor).is_some() {
                let binding = self.host.runner().reorder_binding(key)?;
                self.arrange_mapping(binding)?;
                // A grouped list's row lifts as a ghost (LLP 1094 D6).
                if self.group_of(&binding).is_some() {
                    return Some(Candidate::Group(binding));
                }
                return Some(Candidate::Arrange(binding));
            }
            if node.node_type == NodeType::TextInput
                || self
                    .host
                    .runner()
                    .handlers_of(node.id)
                    .contains(&EventKind::Press)
            {
                return None;
            }
            at = node
                .parent
                .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
        }
        None
    }
    pub(super) fn arrange_live(&self, token: ReorderToken) -> bool {
        self.arrange.as_ref().is_some_and(|s| {
            s.token == token
                && s.phase == Phase::Active
                && self.host.has_hold(s.hold)
                && self.host.runner().has_reorder(token)
                && self
                    .host
                    .runner()
                    .reorder_geometry(s.binding.list)
                    .is_some_and(|g| self.reorder_facts_current(&g))
                && self.host.runner().reorder_binding(s.binding.handle) == Some(s.binding)
                && self.input_live(s.binding.handle)
                && self.arrange_mapping(s.binding).as_ref() == Some(&s.mapping)
        })
    }
    // Feedback must retain the common source-key lease even when its old grip died.
    pub(super) fn arrange_pin(&self) -> Option<(ViewId, ViewId)> {
        let Some(s) = self.arrange.as_ref() else {
            return self.group_pin();
        };
        if !s.pin_owned {
            return None;
        }
        self.host.runner().reorder_frame(s.token)?;
        self.host.kernel().node_by_key(s.binding.wrapper)?;
        Some((s.pin, self.host.kernel().node_by_key(s.binding.list)?.id))
    }
    pub(super) fn arrange_pin_transfer(&mut self, view: Option<ViewId>) {
        self.group_pin_transfer(view);
        if let Some(s) = self.arrange.as_mut() {
            if view != Some(s.pin) {
                s.pin_owned = false;
            }
        }
    }
    pub(super) fn prepare_arrange_down(
        &mut self,
        candidate: Option<Candidate>,
    ) -> Result<(), String> {
        let Some(old) = self.arrange.as_ref() else {
            return Ok(());
        };
        // Transfer the SAME interaction slot before finish: an offscreen source
        // must not unmount between old terminal cleanup and its new catch.
        let keep =
            matches!(candidate,Some(Candidate::Arrange(b)) if b.wrapper == old.binding.wrapper);
        if keep {
            let list = self
                .host
                .kernel()
                .node_by_key(old.binding.list)
                .map(|n| n.id);
            if let Some(id) = self
                .host
                .kernel()
                .node_by_key(old.binding.wrapper)
                .map(|n| n.id)
            {
                self.set_collection_interaction(Some(id));
                let refined = match list {
                    Some(list) => self.refine_collection(list),
                    None => self.refine_collections(),
                };
                if let Some(e) = refined {
                    return Err(e);
                }
            }
        }
        self.finish_arrange_lease(keep)
    }
    pub(super) fn begin_arrange(
        &mut self,
        binding: ReorderBinding,
        now: f64,
    ) -> Result<Option<Hold>, String> {
        if self.arrange.is_some() {
            return Ok(None);
        }
        let Some(pin) = self.host.kernel().node_by_key(binding.handle).map(|n| n.id) else {
            return Ok(None);
        };
        self.set_collection_interaction(Some(pin));
        let refined = match self.host.kernel().node_by_key(binding.list).map(|n| n.id) {
            Some(list) => self.refine_collection(list),
            None => self.refine_collections(),
        };
        if let Some(e) = refined {
            return Err(e);
        }
        let Some(mapping) = self.arrange_mapping(binding) else {
            return Ok(None);
        };
        let Some(geometry) = self.host.runner().reorder_geometry(binding.list) else {
            return Ok(None);
        };
        if !self.reorder_facts_current(&geometry) {
            return Ok(None);
        }
        let Some((token, primary)) = self.host.arrange_begin(binding, geometry, now)? else {
            return Ok(None);
        };
        let list = self.host.kernel().node_by_key(binding.list).unwrap().id;
        self.arrange = Some(State {
            binding,
            token,
            hold: primary.token,
            pin,
            pin_owned: true,
            mapping,
            scroll: self.scroll_of(list).1,
            phase: Phase::Active,
            point: None,
            edge_clock: None,
            sample_ms: None,
            velocity_ms: None,
        });
        self.brush.lift.arrange = Some((binding.list, binding.wrapper));
        self.dirty = true;
        Ok(Some(Hold {
            primary: Some(primary),
            velocity: VelocityTracker::new(),
            kind: HeldKind::Arrange(token),
            sampled: None,
            lifting: false,
        }))
    }
    pub(super) fn seed_arrange_velocity(&mut self, held: &mut Hold, event_ms: f64) {
        let Some(wrapper) = self.arrange.as_ref().map(|s| s.binding.wrapper) else {
            return;
        };
        let Some(base) = self.arrange_base(wrapper) else {
            return;
        };
        let primary = held.motion();
        let visual = Value {
            x: base.x + primary.value.x,
            y: base.y + primary.value.y,
            ..Value::ZERO
        };
        held.sample(event_ms, visual, visual);
        if let Some(s) = self.arrange.as_mut() {
            s.velocity_ms = held.sampled.map(|(at, _)| at);
        }
    }
    pub(super) fn move_arrange(
        &mut self,
        held: &mut Hold,
        dy: f64,
        point: (f32, f32),
        now: f64,
        event_ms: f64,
    ) -> Result<bool, String> {
        let accepted = self.sample_arrange_at(held, dy, point, now, event_ms)?;
        // The page's edge scroll runs on animation frames. A live move's frames
        // are `tick`'s; an agent drag's moves carry their own times while the
        // runner's clock stands and no frame runs, so each stands for the
        // frames the page runs between two of the driver's events.
        if event_ms > now && self.step_arrange(event_ms) {
            return self.sample_arrange_at(held, dy, point, now, event_ms);
        }
        // Out of the band, the edge's clock stops, as the page's pump does at
        // its next frame: coming back starts it again.
        if self.arrange_edge().is_none() {
            if let Some(s) = self.arrange.as_mut() {
                s.edge_clock = None;
            }
        }
        Ok(accepted)
    }
    pub(super) fn sample_arrange(
        &mut self,
        held: &mut Hold,
        dy: f64,
        point: (f32, f32),
        now: f64,
    ) -> Result<bool, String> {
        let event_ms = self
            .arrange
            .as_mut()
            .and_then(|s| s.sample_ms.take())
            .unwrap_or(now);
        self.sample_arrange_at(held, dy, point, now, event_ms)
    }
    fn sample_arrange_at(
        &mut self,
        held: &mut Hold,
        dy: f64,
        point: (f32, f32),
        now: f64,
        event_ms: f64,
    ) -> Result<bool, String> {
        let HeldKind::Arrange(token) = held.kind else {
            unreachable!()
        };
        if !self.arrange_live(token) {
            return Ok(false);
        }
        let s = self.arrange.as_ref().unwrap();
        let b = s.binding;
        let list = self.host.kernel().node_by_key(b.list).unwrap().id;
        let value = Value {
            x: held.motion().value.x,
            y: held.motion().value.y + dy + (self.scroll_of(list).1 - s.scroll) as f64,
            ..Value::ZERO
        };
        if !finite(value) {
            return Err("Arrange position outside finite layout range".into());
        }
        self.host.arrange_clock(now)?;
        if !self.host.hold_update(held.motion().token, value, now)? {
            return Ok(false);
        }
        // A hold seek may advance a concurrent Height curve. Refine actual layout
        // before certifying this point, and never discard the other dirty properties.
        self.clamp_scroll();
        if let Some(e) = self.refine_collection(list) {
            return Err(e);
        }
        if !self.arrange_live(token) {
            return Ok(false);
        }
        let base = self.arrange_base(b.wrapper).unwrap();
        let visual = Value {
            x: base.x + value.x,
            y: base.y + value.y,
            ..Value::ZERO
        };
        held.sample(event_ms, visual, visual);
        let s = self.arrange.as_mut().unwrap();
        s.velocity_ms = held.sampled.map(|(at, _)| at);
        s.point = Some(point);
        let port = s.mapping.port;
        let g = self.host.runner().reorder_geometry(b.list).unwrap();
        let y = point.1 as f64 - port.1 as f64 + g.scroll_top;
        let accepted = self.host.arrange_preview(token, g, y)?;
        self.dirty = true;
        Ok(accepted)
    }
    pub(super) fn end_arrange(
        &mut self,
        token: ReorderToken,
        drop_velocity: Option<&VelocityTracker>,
        now: f64,
    ) -> Result<bool, String> {
        let Some(hold) = self
            .arrange
            .as_ref()
            .filter(|s| s.token == token && s.phase == Phase::Active)
            .map(|s| s.hold)
        else {
            return Ok(false);
        };
        let live = self.arrange_live(token);
        // Stale cleanup has no new clock. Accepted receipt paths already sought
        // the latest declaration at receipt time before retire_pointer calls us.
        let now = if live {
            self.host.arrange_clock(now)?;
            now
        } else {
            self.host.now()
        };
        let sample_ms = self
            .arrange
            .as_ref()
            .and_then(|s| s.velocity_ms)
            .unwrap_or(now);
        let velocity = if let Some(tracker) = drop_velocity.filter(|_| live) {
            tracker.estimate(sample_ms / 1000.)
        } else {
            Value::ZERO
        };
        if !velocity.x.is_finite() || !velocity.y.is_finite() {
            return Err("invalid Arrange velocity".into());
        }
        let captures = self
            .host
            .runner()
            .reorder_frame(token)
            .map(|f| f.wrappers)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|w| {
                let base = self.arrange_base(w.wrapper)?;
                let p = self
                    .host
                    .engine()
                    .value(motion_node(w.wrapper), Property::Translate)?;
                let value = Value {
                    x: base.x + p.x,
                    y: base.y + p.y,
                    ..Value::ZERO
                };
                Some((w.wrapper, value))
            })
            .collect::<Vec<_>>();
        if captures.iter().any(|(_, v)| !finite(*v)) {
            return Err("invalid Arrange capture".into());
        }
        self.arrange.as_mut().unwrap().phase = Phase::Committing;
        self.arrange.as_mut().unwrap().edge_clock = None;
        let mut error = None;
        let accepted = if drop_velocity.is_some() && live {
            let g = self.host.runner().reorder_geometry(token.list()).unwrap();
            match self.host.arrange_drop(token, hold, g) {
                Ok(v) => v,
                Err(e) => {
                    error = Some(e);
                    false
                }
            }
        } else {
            false
        };
        if !accepted {
            error = error.or(self.host.arrange_cancel(token).err());
        }
        error = error.or(self.after_commit());
        // The action and feedback have completed. Rebase only surviving exact
        // generations; deletion/replacement cannot attach motion to a new row.
        let source = self.arrange.as_ref().unwrap().binding.wrapper;
        for (key, visual) in captures {
            let Some(base) = self.arrange_base(key) else {
                continue;
            };
            let value = Value {
                x: visual.x - base.x,
                y: visual.y - base.y,
                ..Value::ZERO
            };
            if !finite(value) {
                error = error.or(Some("invalid Arrange rebase".into()));
                continue;
            }
            if key == source {
                if self.host.has_hold(hold) {
                    error = error.or(self.host.hold_update(hold, value, now).err());
                }
            } else {
                error = error.or(self.host.arrange_rebase_neighbor(key, value, now).err());
            }
        }
        error = error.or(self
            .host
            .hold_end(hold, HoldEnd::Release { velocity }, now)
            .err());
        self.dirty = true;
        self.arrange.as_mut().unwrap().phase = Phase::Settling;
        self.arrange_settled();
        error.map_or(Ok(accepted), Err)
    }
    fn finish_arrange_lease(&mut self, keep: bool) -> Result<(), String> {
        let Some(s) = self.arrange.take() else {
            return Ok(());
        };
        self.brush.lift.arrange = None;
        let result = self.host.arrange_finish(s.token);
        if !keep && s.pin_owned && self.collection_interaction() == Some(s.pin) {
            self.set_collection_interaction(None);
        }
        self.queue_collections();
        self.dirty = true;
        result
    }
    pub(super) fn arrange_settled(&mut self) {
        self.land_group(self.host.now());
        let finished = self.arrange.as_ref().is_some_and(|s| {
            s.phase == Phase::Settling
                && (!self
                    .host
                    .engine()
                    .is_active(motion_node(s.binding.wrapper), Property::Translate)
                    || self.host.runner().reorder_frame(s.token).is_none())
        });
        if finished {
            if let Err(e) = self.finish_arrange_lease(false) {
                self.host.log(e);
            }
        }
    }
    /// Existing display pump demand: held-only Arrange is quiescent except when
    /// the pointer's edge zone can advance this actual clamped scrollport; a
    /// frame task wants every frame (LLP 1073 D5).
    /// Advance the host clock on a due `wake_due_ms()` before asking: a
    /// sleeping step is demand only once that clock has reached its edge.
    pub fn needs_animation_frame(&self) -> bool {
        self.host
            .motion_due_ms()
            .is_some_and(|due| due <= self.host.now())
            || self
                .lowered_svg_hover_due_ms()
                .is_some_and(|due| due <= self.live_time().unwrap_or_else(|| self.host.now()))
            || self.host.canvas_wants_frame()
            || self.wants_frames()
            || self.arrange_edge().is_some()
            || self.group_needs_frame()
            || self.drag_needs_frame()
            || self.field_drag_edge().is_some()
            || self.brush.moving()
            || self.bars_ripple_moving()
            || self.surface_ripple_moving()
            || self.surfaces.owes_records()
            || self.stage_moving()
            || self.glides_moving()
            || self.zooms_moving()
    }
    pub(super) fn arrange_edge(&self) -> Option<(ViewId, f64, f64)> {
        let s = self.arrange.as_ref()?;
        if !self.arrange_live(s.token) {
            return None;
        }
        let id = self.host.kernel().node_by_key(s.binding.list)?.id;
        let g = self.host.runner().reorder_geometry(s.binding.list)?;
        let offset = s.point?.1 as f64 - s.mapping.port.1 as f64;
        let direction = if offset < 32. {
            -1.
        } else if offset > g.port_height - 32. {
            1.
        } else {
            return None;
        };
        // The page's room, within what this scrollport can actually scroll to:
        // a step that would land where it is (a remainder `f32` cannot add)
        // is no room.
        let top = self.scroll_of(id).1;
        let max = *self.collection_scroll_limits().get(&id)?;
        let available = if direction < 0. {
            g.scroll_top.min(top as f64)
        } else {
            (g.total_extent - g.port_height - g.scroll_top).min((max - top) as f64)
        };
        let reaches = ((top as f64 + direction * available) as f32).clamp(0., max) != top;
        (available > 0. && reaches).then_some((id, direction, available))
    }
    pub(super) fn tick_arrange(&mut self, now: f64) {
        self.retire_pointer();
        self.arrange_settled();
        self.tick_group(now);
        if !self.step_arrange(now) {
            return;
        }
        let sample_ms = self.contact_event_ms(Some(now)).unwrap_or(now);
        if let Some(s) = self.arrange.as_mut() {
            s.sample_ms = Some(sample_ms);
        }
        if let Err(e) = self.resample_arrange(now) {
            self.host.log(e);
        }
    }
    fn step_arrange(&mut self, at: f64) -> bool {
        let Some((id, direction, available)) = self.arrange_edge() else {
            if let Some(s) = self.arrange.as_mut() {
                s.edge_clock = None;
            }
            return false;
        };
        if !at.is_finite() {
            return false;
        }
        let s = self.arrange.as_mut().unwrap();
        let owner = s.token;
        // Frames run on the runner's clock, which an agent drag's event clock
        // runs ahead of: a time at or before the last step counts nothing.
        let dt = match s.edge_clock {
            Some(last) if at <= last => return false,
            Some(last) => (at - last).min(32.),
            None => 0.,
        };
        s.edge_clock = Some(at);
        if dt == 0. {
            return false;
        }
        let max = self.collection_scroll_limits()[&id];
        let old = self.scroll_of(id).1;
        let next = (old as f64 + direction * available.min(720. * dt / 1000.)) as f32;
        let next = next.clamp(0., max);
        if next == old {
            self.arrange.as_mut().unwrap().edge_clock = None;
            return false;
        }
        self.scroll.entry(id).or_default().1 = next;
        self.scroll_end_moved(id, Completion::Edge(owner));
        self.publish_scroll();
        self.collection_scrolled_by_arrange(id);
        if self.arrange_edge().is_none() {
            if let Some(s) = self.arrange.as_mut() {
                s.edge_clock = None;
            }
        }
        true
    }

    pub(super) fn scroll_edge_owned(&self, token: ReorderToken) -> bool {
        self.arrange.as_ref().is_some_and(|s| s.token == token)
            || self.group.as_ref().is_some_and(|s| s.token == token)
    }

    pub(super) fn scroll_edge_active(&self, view: ViewId, token: ReorderToken) -> bool {
        (self.arrange.as_ref().is_some_and(|s| s.token == token)
            && self.arrange_edge().is_some_and(|e| e.0 == view))
            || (self.group.as_ref().is_some_and(|s| s.token == token)
                && self.group_edge().is_some_and(|e| e.0 == view))
    }
}

#[cfg(test)]
#[path = "arrange_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "arrange_mouse_tests.rs"]
mod mouse_tests;

#[cfg(test)]
mod velocity_tests {
    use super::*;
    use exact_motion::Property;
    use exact_runner::{DataError, Value as AppValue};

    struct Rows(Vec<AppValue>);
    impl DataSource for Rows {
        fn query(&mut self, _: &str, _: &[AppValue]) -> Result<AppValue, DataError> {
            Ok(AppValue::list(self.0.clone()))
        }
    }

    #[test]
    fn arrange_drop_velocity_follows_event_time_under_a_still_clock() {
        let source = r##"component App
  state count = 0
  resource items = rows() as shape string[]
  action drop(item: string, before: option<string>)
    count = count + 1
  view
    column width="100%" height="100%"
      list id="items" testId="list" width=240 height=320 virtualized=true reorderdrop=drop
        for id in items key=id
          box height=40 padding-left=0 padding-right=0 testId=`row-${id}`
            box height=40 width="100%" reorderFor="items" testId=`grip-${id}`
"##;
        let run = |hold_before_lift: bool| -> f64 {
            let (mut p, error) = Presenter::boot_with(
                &crate::test_plan(source),
                Rows((0..10).map(|i| AppValue::str(&i.to_string())).collect()),
                (320., 360.),
                1.,
                PathBuf::new(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(error.is_none(), "{error:?}");
            for _ in 0..3 {
                p.frame();
            }
            let grip = p.host().kernel().find_by_test_id("grip-0")[0];
            let grip_id = p.host().kernel().node_by_key(grip).unwrap().id;
            let rect = p.rect_of(grip_id).unwrap();
            let (x, y) = (rect.0 + rect.2 / 2., rect.1 + rect.3 / 2.);
            let wrapper = p
                .host()
                .runner()
                .reorder_binding(grip)
                .expect("reorder binding")
                .wrapper;
            // Drag briskly downward with advancing event times while the driver clock stays at 0 ms.
            p.pointer_down_at(x, y, 0., 0.).unwrap();
            assert!(p.pointer_move_at(x, y + 10., 0., 16.).unwrap());
            assert!(p.pointer_move_at(x, y + 34., 0., 32.).unwrap());
            assert!(p.pointer_move_at(x, y + 58., 0., 48.).unwrap());
            assert!(p.pointer_move_at(x, y + 82., 0., 64.).unwrap());
            let lift_ms = if hold_before_lift { 300. } else { 64. };
            assert!(p.pointer_up_at(x, y + 82., 0., lift_ms).unwrap());
            assert_eq!(p.host().now(), 0., "driver clock stayed still");
            p.advance(16.);
            p.host()
                .engine()
                .value(motion_node(wrapper), Property::Translate)
                .expect("settling spring value")
                .y
        };
        let brisk = run(false);
        let still = run(true);
        assert!(
            brisk > still + 5.,
            "brisk downward drag under a still driver clock must carry positive drop velocity (brisk={brisk}, still={still})"
        );
    }
}
