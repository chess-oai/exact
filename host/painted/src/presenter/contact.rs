//! One native primary contact; property-specific policy stays in its helper.
use super::*;
mod cancel;
mod candidate;
#[cfg(test)]
#[path = "contact/clip_keyframes_tests.rs"]
mod clip_keyframes_tests;
pub(super) mod crossing;
#[cfg(test)]
#[path = "contact/crossing_tests.rs"]
mod crossing_tests;
mod hold;
mod lift;
mod mouse;
mod pinch;
pub(super) mod policy;
mod time;
use crate::host::press::Edge;
use crate::surfaces::controls::PressTarget;
pub(super) use candidate::Candidate;
use crossing::{Crossing, Slop};
use exact_kernel::{NodeKey, TransformDragBinding};
use exact_motion::{HoldEnd, HoldStart, Value, VelocityTracker};
pub(super) use hold::Hold;
#[cfg(any(target_os = "android", all(test, unix)))]
pub(crate) use time::InputClock;

#[derive(Clone, Copy)]
pub(super) enum HeldKind {
    Arrange(exact_runner::ReorderToken),
    Transform {
        binding: TransformDragBinding,
        pair: exact_motion::TransformHold,
        time_offset: f64,
        revision: u64,
    },
    Swipe {
        companions: [Option<HoldStart>; 2],
        ways: super::swipe::Ways,
    },
    Height {
        handle: NodeKey,
        target: NodeKey,
        list: Option<height_drag::ListDrag>,
    },
}
#[derive(Default)]
pub(super) struct Contact {
    /// The geometric down hit; a control's expanded margin can have none.
    hit: Option<NodeKey>,
    /// The Material control the touch activates, chosen at down apart from
    /// `hit`, which feedback and gesture discovery use.
    activation: Option<NodeKey>,
    candidate: Option<Candidate>,
    /// The candidates after `candidate`, in precedence order, until the slop.
    rest: Vec<Candidate>,
    origin: (f32, f32),
    position: (f32, f32),
    last_ms: f64,
    event_ms: f64,
    pub(super) hold: Option<Hold>,
    pinch: Option<pinch::Pinch>,
    /// A grouped row lifted: its ghost follows (`group.rs`).
    group: bool,
    panning: bool,
    /// Every sample since down, for a pan's release velocity (LLP 1057 §10.6).
    pan_velocity: VelocityTracker,
    retained: Option<super::retained_action::RetainedContact>,
    feedback: Option<NodeKey>,
    /// Keep the activation route chosen at down when feedback gains or loses paint.
    press_activates: bool,
    press_cancelled: bool,
    /// Mouse focus was decided on down; its prior focus, possibly none.
    focus_before_down: Option<Option<ViewId>>,
    focus_blocked: bool,
    /// The canvas that owns this contact and sees its down, moves and up.
    canvas: Option<ViewId>,
    /// Directions CSS keeps from platform panning, and the transform's own
    /// claims within that walk. Both are captured before `pointerdown`.
    touch: policy::PanSet,
    transform_claim: policy::PanSet,
    /// Whether a finger stays the page's past the slop, decided at its
    /// first move past it and kept, as the reader decides once whose the
    /// drag is.
    kept: Option<bool>,
    /// The owning device plus `(click count >= 1, device label)` of the contact that went down.
    press: (PointerKind, (u32, &'static str)),
}
impl Contact {
    fn new(
        origin: (f32, f32),
        last_ms: f64,
        event_ms: f64,
        press: (PointerKind, (u32, &'static str)),
    ) -> Self {
        Self {
            origin,
            position: origin,
            last_ms,
            event_ms,
            press,
            ..Self::default()
        }
    }
}
impl Contact {
    fn owns_gesture(&self) -> bool {
        self.canvas.is_some()
            || self.group
            || self.retained.is_some()
            || self.hold.is_some()
            || self.panning
            || matches!(self.candidate, Some(Candidate::Pan(_)))
    }
    #[cfg(any(target_os = "android", test))]
    pub(super) fn record_pan_sample(&mut self, x: f32, y: f32, at_ms: f64) -> bool {
        if !self.panning
            || self.canvas.is_some()
            || self.pinch.is_some()
            || self.hold.is_some()
            || self.group
        {
            return false;
        }
        self.pan_velocity
            .push(at_ms / 1000., Value::new(x as f64, y as f64));
        true
    }
}
impl<D: DataSource> Presenter<D> {
    /// Whether a contact that went down on `hit` is still canvas `canvas`'s
    /// input: the contact's own, and each other finger's on Android.
    pub(crate) fn canvas_input_live(&self, hit: NodeKey, canvas: ViewId) -> bool {
        self.input_live(hit)
            && (self.host.kernel().node_by_key(hit))
                .is_some_and(|n| self.input_surface(n.id) == Some(canvas))
    }
    fn contact_live(&self, contact: &Contact) -> bool {
        if let Some(canvas) = contact.canvas {
            return contact
                .hit
                .is_some_and(|hit| self.canvas_input_live(hit, canvas));
        }
        if contact.group {
            return self.group_live();
        }
        if let Some(retained) = &contact.retained {
            return self.retained_contact_live(retained)
                && contact
                    .hold
                    .as_ref()
                    .is_none_or(|h| self.host.has_hold(h.motion().token));
        }
        match &contact.hold {
            Some(held) => {
                held.primary.is_none_or(|m| self.host.has_hold(m.token))
                    && match held.kind {
                        HeldKind::Arrange(token) => self.arrange_live(token),
                        HeldKind::Transform {
                            binding,
                            pair,
                            revision,
                            ..
                        } => {
                            self.host.transform_hold_live(pair, binding)
                                && self.transform_revision(binding) == Some(revision)
                        }
                        HeldKind::Height { handle, target, .. } => {
                            self.input_live(handle)
                                && self.host.height_drag_target(handle) == Some(target)
                        }
                        HeldKind::Swipe { .. } => {
                            matches!(contact.candidate, Some(Candidate::Swipe(key)) if self.input_live(key))
                        }
                    }
            }
            None => {
                contact.hit.is_none_or(|hit| self.input_live(hit))
                    && (contact.panning
                        || contact
                            .activation
                            .is_none_or(|key| self.touch_activation_live(key)))
                    && contact
                        .feedback
                        .filter(|_| contact.press_activates)
                        .is_none_or(|key| {
                            self.input_live(key)
                                && self.host.kernel().node_by_key(key).is_some_and(|n| {
                                    n.props.link().is_some()
                                        || (self.host.runner().handlers_of(n.id))
                                            .contains(&EventKind::Press)
                                })
                        })
                    && match contact.candidate {
                        Some(Candidate::Pan(key)) => {
                            self.input_live(key)
                                && self.host.kernel().node_by_key(key).is_some_and(|n| {
                                    self.host
                                        .runner()
                                        .handlers_of(n.id)
                                        .contains(&EventKind::Pan)
                                })
                        }
                        _ => true,
                    }
            }
        }
    }
    fn pointer_sample(&self, x: f32, y: f32, now_ms: f64) -> Result<(), String> {
        if !x.is_finite()
            || !y.is_finite()
            || !now_ms.is_finite()
            || now_ms < self.host.now()
            || self.contact.as_ref().is_some_and(|c| now_ms < c.last_ms)
        {
            Err("invalid pointer sample or clock".into())
        } else {
            Ok(())
        }
    }
    /// Retire after commits even when the target itself was untouched.
    pub(super) fn retire_pointer(&mut self) {
        if self.pointer_walking {
            return;
        }
        #[cfg(any(target_os = "android", test))]
        self.retire_fingers(self.pointer_now());
        // A control chosen in its margin that can no longer take the release
        // is dropped alone: the contact stays its geometric hit's, which may
        // still pan. A contact on the control, or on no box, goes with it.
        let margin_retired = self.contact.as_ref().is_some_and(|c| {
            c.activation.is_some_and(|key| {
                c.hit.is_some_and(|hit| self.depth(hit, key).is_none())
                    && !self.touch_activation_live(key)
            })
        });
        if margin_retired {
            self.contact.as_mut().unwrap().activation = None;
        }
        if self.contact.as_ref().is_some_and(|c| !self.contact_live(c)) {
            if self.contact.as_ref().is_some_and(|c| c.retained.is_some()) {
                // Cancel only our token, at the already accepted Host time. An
                // invalid future sample must not strand a hold or advance time.
                let contact = self.contact.take().unwrap();
                if let Some(held) = contact.hold {
                    if let Err(error) = self.end_contact(&held, HoldEnd::Cancel, self.host.now()) {
                        self.host.log(error);
                    }
                }
                self.set_collection_interaction(None);
            } else if self.contact.as_ref().is_some_and(|c| !c.owns_gesture())
                && self.pointer_holder_live()
            {
                self.retire_contact_only(self.pointer_now());
            } else if let Err(error) = self.pointer_cancel(self.pointer_now()) {
                self.host.log(error);
            }
        }
        if self.pointer_held.is_some() && !self.pointer_holder_live() {
            if self
                .contact_owner()
                .is_some_and(|c| Some(c) != self.pointer_owner())
            {
                let owner = self.pointers.primary.0;
                self.pointers.cancelled |= self.pressed & owner.press_bit();
                let at = self.pointers.primary_at;
                if let Some(error) = self.pointer_lifted_by(at, None, self.pointer_now()).0 {
                    self.host.log(error);
                }
            } else if let Err(error) = self.pointer_cancel(self.pointer_now()) {
                self.host.log(error);
            }
        }
        self.retire_secondary_pointers(self.pointer_now());
    }
    /// Only after a successful, matching, current-origin picture installation.
    /// Same-A repaints retain their contact; foreign/duplicate ACKs never enter.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(super) fn retire_acknowledged_pointer(&mut self) {
        let stale = self
            .contact
            .as_ref()
            .and_then(|c| c.retained.as_ref())
            .is_some_and(|c| !self.retained_contact_picture_current(c));
        if stale {
            let contact = self.contact.take().unwrap();
            if let Some(held) = contact.hold {
                match self.host.snap_retained_motion(held.motion().token) {
                    Ok(changed) => self.dirty |= changed,
                    Err(error) => self.host.log(error),
                }
            }
            self.set_collection_interaction(None);
        }
        self.retire_retained_motion_picture();
    }
    pub(super) fn pointer_now(&self) -> f64 {
        self.contact
            .as_ref()
            .map_or(self.host.now(), |c| self.host.now().max(c.last_ms))
    }
    /// The device that owns the active contact, if any.
    pub(crate) fn contact_owner(&self) -> Option<PointerKind> {
        self.contact.as_ref().map(|c| c.press.0)
    }
    pub(crate) fn stage_owner(&self) -> Option<PointerKind> {
        self.stage_contact().map(|c| c.owner)
    }
    /// The node the held contact went down on.
    pub(super) fn contact_hit(&self) -> Option<NodeKey> {
        self.contact.as_ref().and_then(|contact| contact.hit)
    }
    /// The node a live contact presses now, inside its current tracking box.
    pub(super) fn contact_press(&self) -> Option<NodeKey> {
        let c = self.contact.as_ref()?;
        let key = c.feedback?;
        self.feedback_contains(key, c.position.0, c.position.1)
            .then_some(key)
    }
    /// Whether a contact pressing `key` is inside it at (`x`, `y`): in its
    /// own hit area, or in the hit slop of an inline run inside it, which
    /// reaches past its box, wherever the contact began.
    fn feedback_contains(&self, key: NodeKey, x: f32, y: f32) -> bool {
        self.node_feedback_contains(key, x, y) || self.inline_slop_inside(key, x, y)
    }
    /// Whether `id`, which a touch went down on, may still take the press
    /// of a lift inside it that does not hit it: shown in the acknowledged
    /// picture, rendered, out of flight and taking the pointer, as hitting
    /// it again would require.
    fn holds_release(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        kernel.node(id).is_some_and(|node| {
            self.display.allows(kernel, id)
                && self.focus_refusal(id).is_none()
                && node.computed_row(exact_kernel::StyleId::PointerEvents, |s| s.pointer_events)
                    != exact_kernel::PointerEvents::None
        })
    }
    /// Whether an inline run of a paragraph inside `key` takes (`x`, `y`)
    /// with its hit slop.
    fn inline_slop_inside(&self, key: NodeKey, x: f32, y: f32) -> bool {
        let Some(owner) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
            return false;
        };
        self.boxes.iter().any(|b| {
            b.id != owner
                && self
                    .brush
                    .inline_text
                    .get(&b.id)
                    .is_some_and(|inline| inline.may_have_slop())
                && self.paragraph_inline_slop_contains(&b.for_hit(), x, y)
                && self.is_inside(b.id, owner)
        })
    }
    fn node_feedback_contains(&self, key: NodeKey, x: f32, y: f32) -> bool {
        let Some(node) = self.host.kernel().node_by_key(key) else {
            return false;
        };
        let kernel = self.host.kernel();
        match self.boxes.iter().find(|b| b.id == node.id).cloned() {
            Some(b) => {
                let clipped = self
                    .host
                    .presented_clip(node.id)
                    .as_ref()
                    .map_or(node.style.rare.clip_path.has_path(), |c| c.has_path());
                let b = b.for_hit().unpressed(clipped);
                (b.contains(x, y) && crate::paint::hits(kernel, &b, x, y))
                    || crate::paint::slop_hits(kernel, &b, x, y)
                    || self.paragraph_inline_slop_contains(&b, x, y)
            }
            None => self.inline_feedback_contains(node.id, x, y),
        }
    }
    /// Where the held contact is, if one is held.
    pub fn contact_position(&self) -> Option<(f32, f32)> {
        (self.contact.as_ref().map(|c| c.position)).or_else(|| self.stage_contact().map(|c| c.at))
    }
    /// Settle press feedback after a contact phase on a held clock (LLP 1061 D2, D7).
    pub(crate) fn land_presses(&mut self) {
        self.host.land_presses();
        self.brush.ripples.land(self.host.now());
        self.land_bar_ripple();
        self.land_surface_ripple();
        self.dirty = true;
    }
    /// A held Arrange's preview again where the contact is, after an edge
    /// scroll moved the list under it (the page's `sampleMove` after its
    /// scroll): no pointer event, and no second edge step.
    pub(super) fn resample_arrange(&mut self, now_ms: f64) -> Result<bool, String> {
        let Some(mut contact) = self.contact.take() else {
            return Ok(false);
        };
        let Some(held) = contact
            .hold
            .as_mut()
            .filter(|h| matches!(h.kind, HeldKind::Arrange(_)))
        else {
            self.contact = Some(contact);
            return Ok(false);
        };
        let dy = contact.position.1 as f64 - contact.origin.1 as f64;
        let result = self.sample_arrange(held, dy, contact.position, now_ms);
        if self.contact_live(&contact) {
            self.contact = Some(contact);
        } else {
            let _ = self.end_contact(contact.hold.as_ref().unwrap(), HoldEnd::Cancel, now_ms);
        }
        result
    }

    /// Record the pointer before any handler can move focus. Android also
    /// hides the current ring when a finger or pen enters touch mode.
    pub(crate) fn touched(&mut self) {
        self.brush.pointer_modality = true;
        if self.brush.touch_mode && self.contact_is_direct() {
            let ringless = self.focus.and_then(|id| self.unringed(id));
            self.dirty |= self.brush.ringless != ringless;
            self.brush.ringless = ringless;
        }
    }

    /// Whether the web host prevents pointerdown's default focus for this hit.
    /// Swipe and reorder prevent moves, not the down.
    pub(crate) fn pointerdown_prevents_focus(&self, hit: ViewId) -> bool {
        let kernel = self.host.kernel();
        let Some(hit_key) = kernel.node(hit).map(|n| n.key) else {
            return true;
        };
        let (mut editor, mut press, mut button) = (None, None, None);
        let (mut retain, mut interactive, mut height) = (false, false, false);
        let mut at = Some(hit);
        while let Some(id) = at {
            let Some(n) = kernel.node(id) else { break };
            let kind = exact_kernel::ControlKind::of(n.node_type, n.props);
            let field = n.node_type == NodeType::TextInput
                || kind.is_some_and(|kind| {
                    !matches!(
                        kind,
                        exact_kernel::ControlKind::Button
                            | exact_kernel::ControlKind::Progress
                            | exact_kernel::ControlKind::ProgressBar
                    )
                });
            if field && editor.is_none() {
                editor = Some(n.key);
            }
            let control = n.node_type == NodeType::Pressable
                || kind == Some(exact_kernel::ControlKind::Button);
            interactive |= field || control;
            if control && n.props.str(PropId::Href).is_none() && button.is_none() {
                button = Some(id);
            }
            if press.is_none()
                && (control
                    || self
                        .host
                        .runner()
                        .handlers_of(id)
                        .contains(&EventKind::Press))
            {
                press = Some(n.key);
            }
            retain |= n.props.bool(PropId::RetainFocus) == Some(true);
            // Unlike transform drag, height drag does not exclude an inner
            // generic press handler; only HTML controls and editors exclude it.
            height |= self.input_live(n.key) && self.host.height_drag_target(n.key).is_some();
            at = n.parent;
        }
        if retain && editor.is_none() {
            return true;
        }
        if let Some(button) = button.filter(|_| kernel.has_prop(PropId::ContextTarget)) {
            for preview in kernel.preorder_where(&kernel.roots(), |_, props| {
                props.str(PropId::ContextTarget).is_some()
            }) {
                let mut at = kernel.node(preview).and_then(|n| n.parent);
                while let Some(id) = at {
                    let Some(n) = kernel.node(id).filter(|n| n.parent.is_some()) else {
                        break;
                    };
                    if n.layout_position().is_out_of_flow() {
                        if self.is_inside(button, id) {
                            return true;
                        }
                        break;
                    }
                    at = n.parent;
                }
            }
        }
        if !interactive && (height || self.transform_candidate(hit_key).is_some()) {
            return true;
        }
        if let Some(Candidate::Pan(pan)) = self.pan_candidate(hit_key) {
            let inside = |key| self.depth(key, pan).is_some_and(|depth| depth > 0);
            let own_editor = editor == Some(pan)
                && kernel.node_by_key(pan).is_some_and(|n| {
                    exact_kernel::ControlKind::of(n.node_type, n.props)
                        != Some(exact_kernel::ControlKind::Select)
                });
            return !own_editor && !editor.is_some_and(inside) && !press.is_some_and(inside);
        }
        false
    }
    /// Primary down shared by evdev, VNC, and explicitly labeled agent
    /// synthesis; then the node's `pointerdown` (LLP 1005 §3), which the
    /// contact never waits for.
    pub fn pointer_down(&mut self, x: f32, y: f32, now_ms: f64) -> Result<bool, String> {
        self.pointer_down_counted(x, y, now_ms, now_ms, (1, self.pointer_kind.label()))
    }

    /// Primary down whose press reports `device` (`None` -> `""`) without changing `pointer_kind`.
    pub fn pointer_down_device(
        &mut self,
        (x, y): (f32, f32),
        now: f64,
        dev: Option<PointerKind>,
    ) -> Result<bool, String> {
        self.pointer_down_counted(x, y, now, now, (1, dev.map_or("", PointerKind::label)))
    }

    pub(super) fn pointer_down_counted(
        &mut self,
        x: f32,
        y: f32,
        now_ms: f64,
        event_ms: f64,
        (clicks, device): (u32, &'static str),
    ) -> Result<bool, String> {
        self.advance_overdue(now_ms);
        self.with_hit_time(now_ms, |p| {
            p.defer_role_recovery(|p| {
                p.pointer_down_inner((x, y), (now_ms, event_ms), (clicks, device))
            })
        })
    }

    fn pointer_down_inner(
        &mut self,
        (x, y): (f32, f32),
        (now_ms, event_ms): (f64, f64),
        (clicks, device): (u32, &'static str),
    ) -> Result<bool, String> {
        // Before anything routes it: a scrollbar's, a sheet's or a menu's
        // press makes no contact, and holds a replacement all the same.
        if let Some(prev) = self.agent_contact.supersede() {
            self.buttons_released(prev.press_bit());
        }
        let bit = self.pointer_kind.press_bit();
        self.pressed |= bit;
        self.pointers.cancelled &= !bit;
        self.pointers.held_mask[3] |= self.pointer_kind.bit();
        self.brush.ripples.input(now_ms);
        // A finger of an earlier touch whose up never came.
        #[cfg(any(target_os = "android", test))]
        self.cancel_fingers(now_ms);
        super::pointer::cancel_all(self, now_ms, false);
        self.touched();
        if !self.shape_surface_open() {
            self.top.overlay.pressed = None;
        }
        let click = (clicks.max(1), device);
        if self.overlay_at(0, (x, y), Some(click), now_ms) {
            self.cancel_before_chrome(now_ms, 2)?;
            return Ok(true);
        }
        if self.scrollbar_pointer(0, x, y) {
            self.cancel_before_chrome(now_ms, 4)?;
            return Ok(true);
        }
        // A hatch observes after this dispatch, and claims nothing
        // (LLP 1075.003.000.001 §2.2.2); so for a move, an up and a cancel.
        // Under an open surface of the top layer the page takes no touch.
        if self.top_takes_pointer(x, y, false, now_ms) || self.alert_pointer_down(x, y, now_ms) {
            return Ok(false);
        }
        if self.stage_down(x, y, now_ms, event_ms, click) {
            self.cancel_before_chrome(now_ms, 1 | 8)?;
            return Ok(true);
        }
        let mark = self.hatch_pointer_mark(crate::hatches::Phase::Down, x, y);
        // The presenter's double-tap deadline runs on the session clock.
        self.zoom_contact_down((x, y), now_ms, event_ms);
        let result = match self.contact_down(x, y, now_ms, event_ms, click) {
            Ok(taken) => {
                // Keep the down target's identity before its handler can remove it.
                let focus = self.contact.as_ref().and_then(|c| {
                    let hit = c.hit?;
                    let node = self.host.kernel().node_by_key(hit)?;
                    let field = node.node_type == NodeType::TextInput;
                    (c.canvas.is_none()
                        && c.retained.is_none()
                        && !crate::fields::hosts(&node)
                        && (field || (c.candidate.is_none() && !c.group)))
                        .then_some((
                            hit,
                            c.origin,
                            field,
                            !field && self.pointerdown_prevents_focus(node.id),
                        ))
                });
                let from = self.commands.len();
                match self.pointer_pressed(x, y, now_ms) {
                    Some(error) => Err(error),
                    None => {
                        let blocked = self.prevented_since(from);
                        if let Some(contact) = &mut self.contact {
                            contact.focus_blocked = blocked;
                        }
                        if let Some((key, point, field, retains)) = focus {
                            self.focus_on_down(key, point, now_ms, field, retains);
                        }
                        if let Some(key) = self.contact.as_ref().and_then(|c| {
                            (c.canvas.is_none() && c.retained.is_none())
                                .then_some(c.hit)
                                .flatten()
                        }) {
                            self.begin_range_drag(key, (x, y));
                        }
                        if !blocked {
                            let target = self
                                .contact
                                .as_ref()
                                .filter(|c| {
                                    c.canvas.is_none()
                                        && c.retained.is_none()
                                        && c.candidate.is_none()
                                })
                                .and_then(|c| c.hit);
                            self.begin_reader_drag(target, x, y, clicks);
                        }
                        Ok(taken)
                    }
                }
            }
            Err(e) => Err(e),
        };
        self.refresh_feedback();
        self.hatch_pointer(mark, crate::hatches::Phase::Down, x, y);
        // A contact that may drag a sheet is taken, whatever it presses.
        result.map(|taken| taken || self.stage_drag_pending())
    }
    fn focus_on_down(
        &mut self,
        key: NodeKey,
        point: (f32, f32),
        now_ms: f64,
        field: bool,
        retains: bool,
    ) {
        if self.contact_is_direct() || self.menu.is_some() {
            return;
        }
        let hit = self.host.kernel().node_by_key(key).map(|n| n.id);
        if let Some(contact) = self.contact.as_mut().filter(|c| c.hit == Some(key)) {
            contact.focus_before_down = Some(self.focus);
            if contact.focus_blocked {
                return;
            }
        }
        let editing = self
            .focus
            .and_then(|id| self.host.kernel().node(id))
            .is_some_and(|node| node.node_type == NodeType::TextInput);
        if hit.map_or(retains, |id| {
            self.pointerdown_prevents_focus(id) || (editing && self.control_target(id).is_some())
        }) {
            return;
        }
        if hit.is_none_or(|id| {
            field
                && (!self.input_live(key)
                    || !self.focusable(id)
                    || self.focus_refusal(id).is_some())
        }) {
            // A field hidden, disabled or removed by pointerdown still blurs
            // the old editor. Keep any surviving contact for up or cancellation.
            if let Some(error) = self.set_focus(None, now_ms) {
                eprintln!("exact: {error}");
            }
            self.queue_collections();
            return;
        }
        self.focus_for_press(hit.unwrap(), point, now_ms, false);
    }
    fn contact_down(
        &mut self,
        x: f32,
        y: f32,
        now_ms: f64,
        event_ms: f64,
        click: (u32, &'static str),
    ) -> Result<bool, String> {
        let press = (self.pointer_kind, click);
        self.pointer_sample(x, y, now_ms)?;
        if self.host.content_region().is_some() {
            if let Some(view) = self
                .hit(x, y)
                .filter(|id| self.brush.region_blocks_action(*id))
            {
                let Some(hit) = self.host.kernel().node(view).map(|n| n.key) else {
                    return Ok(false);
                };
                let Some(retained) = self.retained_down(hit) else {
                    self.retire_pointer();
                    return Ok(false);
                };
                self.cancel_before_down(now_ms)?;
                // Cancellation may run layout/effects; it must not rebind A.
                if !self.retained_contact_live(&retained) {
                    return Ok(false);
                }
                let candidate = retained.swipe_target().map(|t| Candidate::Swipe(t.key));
                self.contact = Some(Contact {
                    hit: Some(hit),
                    candidate,
                    retained: Some(retained),
                    ..Contact::new((x, y), now_ms, event_ms, press)
                });
                self.set_collection_interaction(Some(view));
                return Ok(true);
            }
        }
        self.cancel_before_down(now_ms)?;
        let view = self.hit(x, y);
        let activation = if self.direct() && crate::paint::look::material() {
            self.touch_target(view, x, y)
                .and_then(|id| self.touch_control(id))
        } else {
            None
        };
        let hit = view.and_then(|id| self.host.kernel().node(id).map(|n| n.key));
        if hit.is_none() && activation.is_none() {
            if let Some(error) = self.set_focus(None, now_ms) {
                return Err(error);
            }
            self.queue_collections();
            return Ok(false);
        }
        if let Some(hit_key) = hit.filter(|hit| !self.input_live(*hit)) {
            // A disabled target cannot press or focus, but a drag starting on it
            // can still reach a live ancestor `pan` (LLP 1133.008 D8 item 6).
            if !self.input_allowed(hit_key) {
                return Ok(false);
            }
            let Some(Candidate::Pan(pan_key)) = self.pan_candidate(hit_key) else {
                return Ok(false);
            };
            let touch = self.pan_touch_claim(hit_key, pan_key);
            let mut pan_velocity = VelocityTracker::new();
            pan_velocity.push(event_ms / 1000., Value::new(x as f64, y as f64));
            self.contact = Some(Contact {
                candidate: Some(Candidate::Pan(pan_key)),
                pan_velocity,
                touch,
                ..Contact::new((x, y), now_ms, event_ms, press)
            });
            self.set_collection_interaction(view);
            return Ok(true);
        }
        let mut rest = hit.map_or_else(Vec::new, |hit| self.candidates(hit));
        // A swipe yields the edge the system's own gesture starts from.
        if self.in_gesture_edge(x) {
            rest.retain(|c| !matches!(c, Candidate::Swipe(_)));
        }
        let arrange = rest
            .iter()
            .find(|c| matches!(c, Candidate::Arrange(_)))
            .copied();
        self.prepare_arrange_down(arrange)?;
        let view = hit.and_then(|hit| self.host.kernel().node_by_key(hit).map(|n| n.id));
        if hit.is_some() && view.is_none() {
            return Ok(false);
        }
        // A canvas holds the contact itself: it sees the down now and every
        // move until the up, so a drag (mouse look) reaches its world.
        let canvas = if rest.is_empty() {
            view.and_then(|view| self.canvas_contact_target(view))
        } else {
            None
        };
        if let Some(canvas) =
            canvas.filter(|_| self.canvas_contact_down(view.unwrap(), x, y, now_ms))
        {
            self.contact = Some(Contact {
                hit,
                rest,
                canvas: Some(canvas),
                ..Contact::new((x, y), now_ms, event_ms, press)
            });
            return Ok(true);
        }
        let pressed = view.and_then(|view| self.press_target(view, (x, y)));
        // `-exact-press-haptic` plays at the press, the host's own as the
        // scale and paint below are (LLP 1077 D14; LLP 1061 D7).
        if let Some(id) = pressed {
            self.press_haptic(id);
        }
        let feedback = pressed
            .or_else(|| {
                view.and_then(|id| self.feedback_at(id)).filter(|id| {
                    self.host
                        .kernel()
                        .node(*id)
                        .is_some_and(|n| crate::host::press::native_button(&n))
                })
            })
            .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
        // Feedback tracks the current geometry without its paint offset.
        let press_activates = feedback.is_some_and(|key| {
            self.host
                .kernel()
                .node_by_key(key)
                .is_some_and(|node| crate::host::press::shows(&node))
        });
        if let Some(key) = feedback {
            self.press_feedback(key, Edge::Down, now_ms);
            self.dirty = true;
        }
        let (touch, transform_claim) = hit.map_or(Default::default(), |hit| {
            let (allowed, ends) = policy::walk(self.host.kernel(), hit);
            let claim = rest.iter().find_map(|c| match *c {
                Candidate::Transform(b) => {
                    Some(self.transform_claim(b, self.claim_scope(hit, b.handle, ends), x))
                }
                _ => None,
            });
            (allowed.kept(), claim.unwrap_or_default())
        });
        let candidate = (!rest.is_empty()).then(|| rest.remove(0));
        let mut pan_velocity = VelocityTracker::new();
        pan_velocity.push(event_ms / 1000., Value::new(x as f64, y as f64));
        self.contact = Some(Contact {
            hit,
            activation,
            candidate,
            rest,
            pan_velocity,
            feedback,
            press_activates,
            touch,
            transform_claim,
            ..Contact::new((x, y), now_ms, event_ms, press)
        });
        self.set_collection_interaction(view);
        Ok(true)
    }
    /// The canvas holding the contact, if one does.
    pub(crate) fn contact_canvas(&self) -> Option<u32> {
        self.contact.as_ref().and_then(|c| c.canvas)
    }
    pub(super) fn contact_has_gesture(&self) -> bool {
        self.contact
            .as_ref()
            .is_some_and(|c| c.hold.is_some() || c.group || c.panning)
    }
    /// The canvas a free pointer at a viewport point is over, where a press
    /// there would be the canvas's own.
    pub(crate) fn hover_canvas(&mut self, x: f32, y: f32) -> Option<u32> {
        let hit = self.hit(x, y)?;
        self.canvas_contact_target(hit)
    }
    /// Recognize one dominant axis. Recognition has zero displacement at catch.
    pub fn pointer_move(&mut self, x: f32, y: f32, now_ms: f64) -> Result<bool, String> {
        self.pointer_move_at(x, y, now_ms, now_ms)
    }
    /// [`Presenter::pointer_move`] for a move that happened at `event_ms`
    /// on the session clock, which velocity reads.
    /// Dispatch and presentation use `now_ms`.
    pub(crate) fn pointer_move_at(
        &mut self,
        x: f32,
        y: f32,
        now_ms: f64,
        event_ms: f64,
    ) -> Result<bool, String> {
        self.pointer_move_with_slop(x, y, now_ms, event_ms, Slop::Local)
    }

    pub(super) fn pointer_move_with_slop(
        &mut self,
        x: f32,
        y: f32,
        now_ms: f64,
        event_ms: f64,
        slop: Slop,
    ) -> Result<bool, String> {
        self.advance_overdue(now_ms);
        self.handler_tap_moved((x, y), event_ms);
        if self.brush.winui_focus {
            self.brush.pointer_modality = true;
        }
        // A sheet's scrim, or its drag once past the slop (`stage/touch.rs`).
        if self.stage_move(x, y, now_ms, event_ms, slop)? {
            self.clear_popover_down(self.pointer_kind);
            return Ok(true);
        }
        if self.overlay_at(2, (x, y), None, now_ms) || self.scrollbar_pointer(2, x, y) {
            return Ok(true);
        }
        self.popover_move_check((x, y), slop);
        let mark = self.hatch_pointer_mark(crate::hatches::Phase::Move, x, y);
        let hover = self.pointer_can_hover();
        let moved = self.pointer_moved((x, y), (now_ms, event_ms), hover, slop);
        // The device's motion belongs to this move alone, sent or not.
        self.clear_raw_motion();
        // A node's `pointermove` (LLP 1056 §3 stage 3), as pan's, per move.
        let over = match moved.is_ok() {
            true => self.pointer_moved_over(x, y, now_ms),
            false => None,
        };
        self.refresh_feedback();
        self.hatch_pointer(mark, crate::hatches::Phase::Move, x, y);
        over.map_or(moved, Err)
    }
    fn pointer_moved(
        &mut self,
        (x, y): (f32, f32),
        (now_ms, event_ms): (f64, f64),
        hover: bool,
        slop: Slop,
    ) -> Result<bool, String> {
        self.retire_pointer();
        if self
            .contact_owner()
            .or_else(|| self.pointer_owner())
            .is_some_and(|c| c != self.pointer_kind)
        {
            return Ok(false);
        }
        let at = hover.then_some((x, y));
        if let Some(error) = self.hover_at(at, now_ms) {
            return Err(error);
        }
        if self.contact.is_none() {
            // A canvas under a free pointer sees it move, as the web's
            // pointermove (mouse look, hover aims).
            if hover && self.pointer_held.is_none() && self.pointer_can_free_move() {
                if let Some(canvas) = self.hover_canvas(x, y) {
                    self.canvas_pointer(canvas, "move", 0, x, y, now_ms);
                }
            }
            return Ok(false);
        }
        self.pointer_sample(x, y, now_ms)?;
        self.boxes();
        let previous = self.contact.as_ref().unwrap().position;
        if self.drag_reader(x, y, previous) {
            if let Some(c) = &mut self.contact {
                c.position = (x, y);
                c.last_ms = now_ms;
                c.event_ms = event_ms;
            }
            return Ok(true);
        }
        let mut contact = self.contact.take().unwrap();
        contact.last_ms = now_ms;
        contact.event_ms = event_ms;
        if self.drag_field(x, y) || self.drag_range((x, y)) {
            contact.position = (x, y);
            self.contact = Some(contact);
            return Ok(true);
        }
        if let Some(canvas) = contact.canvas {
            // At the screen's edge the position stops; the device's motion does not.
            let moved = (x, y) != contact.position || self.has_raw_motion();
            contact.position = (x, y);
            self.contact = Some(contact);
            return Ok(!moved || self.canvas_pointer(canvas, "move", 1, x, y, now_ms));
        }
        contact
            .pan_velocity
            .push(event_ms / 1000., Value::new(x as f64, y as f64));
        if let Some(key) = contact.feedback {
            let edge = match self.feedback_contains(key, x, y) {
                true => Edge::Down,
                false => Edge::Cancel,
            };
            self.press_feedback(key, edge, now_ms);
            self.dirty = true;
        }
        let origin = (contact.origin.0 as f64, contact.origin.1 as f64);
        let dx = x as f64 - origin.0;
        let crossing = slop.at(origin, (x as f64, y as f64), self.slop);
        let unowned = matches!(slop, Slop::ReaderUnowned);
        let pending = contact.hold.is_none() && !contact.group && !contact.panning;
        if pending {
            contact = match self.resolve_pending_slop(contact, slop, crossing, (x, y), dx, now_ms) {
                Ok(contact) => contact,
                Err(accepted) => return Ok(accepted),
            };
        }
        if let Some(Candidate::Pan(key)) = contact.candidate {
            let from = if contact.panning {
                contact.position
            } else {
                contact.origin
            };
            let dx = x as f64 - from.0 as f64;
            let dy = y as f64 - from.1 as f64;
            contact.position = (x, y);
            if contact.panning || crossing.is_some() || unowned {
                contact.panning = true;
                if let Some(key) = contact.feedback.take() {
                    self.press_feedback(key, Edge::Cancel, now_ms);
                }
                let view = self.host.kernel().node_by_key(key).unwrap().id;
                let error = if dx != 0. || dy != 0. {
                    self.host
                        .dispatch_at(view, Event::Pan(dx, dy), now_ms)
                        .or(self.after_commit())
                } else {
                    None
                };
                self.dirty = true;
                if self.contact_live(&contact) {
                    self.contact = Some(contact);
                } else {
                    self.contact = Some(contact);
                    let cancel = self.abandon_primary(self.pointer_now()).err();
                    return error.or(cancel).map_or(Ok(true), Err);
                }
                return error.map_or(Ok(true), Err);
            }
            self.contact = Some(contact);
            return Ok(false);
        }
        contact.position = (x, y);
        if contact.group {
            let moved = self.move_group((x, y));
            if self.group_live() {
                self.contact = Some(contact);
            } else {
                self.contact = Some(contact);
                let _ = self.abandon_primary(self.pointer_now());
            }
            return moved;
        }
        if contact.hold.is_none() {
            let Some(crossing) = crossing else {
                self.contact = Some(contact);
                return Ok(false);
            };
            if contact.candidate.is_some() {
                if let Some(key) = contact.feedback.take() {
                    self.press_feedback(key, Edge::Cancel, now_ms);
                }
            }
            if let Some(Candidate::Group(binding)) = contact.candidate {
                return match self.begin_group(binding, contact.origin, now_ms) {
                    Ok(true) => {
                        contact.group = true;
                        let moved = self.move_group((x, y));
                        self.contact = Some(contact);
                        moved
                    }
                    Ok(false) => {
                        self.set_collection_interaction(None);
                        Ok(false)
                    }
                    Err(error) => {
                        self.set_collection_interaction(None);
                        Err(error)
                    }
                };
            }
            let begin = match contact.candidate {
                Some(Candidate::Arrange(binding)) if crossing.vertical() => {
                    self.begin_arrange(binding, now_ms)
                }
                Some(Candidate::Transform(binding))
                    if Candidate::Transform(binding).accepts(crossing) =>
                {
                    self.begin_transform_drag(binding, now_ms, event_ms)
                }
                Some(Candidate::Height { handle, target }) if crossing.vertical() => {
                    self.begin_height_drag(handle, target, now_ms, event_ms)
                }
                Some(Candidate::Swipe(key))
                    if crossing.sideways
                        && (contact.retained.is_some() || self.input_live(key)) =>
                {
                    let ways = match &contact.retained {
                        Some(retained) => retained.swipe_ways(),
                        None => self.swipe_ways(key),
                    };
                    // A start against the node's ways is its only while a
                    // caught hold returns that way.
                    if !ways.starts(dx, 0.) {
                        self.tick(now_ms);
                        if contact
                            .retained
                            .as_ref()
                            .is_some_and(|r| !self.retained_contact_live(r))
                        {
                            self.set_collection_interaction(None);
                            return Ok(false);
                        }
                        let view = self.host.kernel().node_by_key(key).unwrap().id;
                        if !ways.starts(dx, self.host.presented(view).translate.0 as f64) {
                            self.set_collection_interaction(None);
                            return Ok(false);
                        }
                    }
                    self.begin_swipe(key, ways, now_ms, event_ms)
                }
                _ => {
                    // A finger is the platform's to pan with past the slop,
                    // except along a direction its `touch-action` keeps; which,
                    // by its first move past it, for the rest of the touch.
                    let kept = *contact
                        .kept
                        .get_or_insert(contact.touch.intersects(crossing.direction()));
                    if (contact.press_activates && contact.feedback.is_some())
                        || (contact.candidate.is_none()
                            && contact.retained.is_none()
                            && (!self.contact_is_direct() || kept))
                    {
                        if matches!(slop, Slop::Reader(Some(_))) && !contact.press_activates {
                            contact.press_cancelled = true;
                        }
                        self.contact = Some(contact);
                    } else {
                        if let Some(key) = contact.feedback {
                            self.press_feedback(key, Edge::Cancel, now_ms);
                            self.dirty = true;
                        }
                        self.set_collection_interaction(None);
                    }
                    return Ok(false);
                }
            };
            match begin {
                Ok(Some(held)) => {
                    if let Some(target) = contact.retained.as_ref().and_then(|c| c.swipe_target()) {
                        if !self.begin_retained_motion(target, held.motion().token) {
                            self.end_contact(&held, HoldEnd::Cancel, self.host.now())?;
                            self.set_collection_interaction(None);
                            return Ok(false);
                        }
                    }
                    contact.hold = Some(held);
                    contact.origin = (x, y);
                }
                Ok(None) => {
                    self.set_collection_interaction(None);
                    return Ok(false);
                }
                Err(error) => {
                    self.set_collection_interaction(None);
                    return Err(error);
                }
            }
        }
        let held = contact.hold.as_mut().unwrap();
        let result = match held.kind {
            HeldKind::Arrange(_) => self.move_arrange(
                held,
                y as f64 - contact.origin.1 as f64,
                (x, y),
                now_ms,
                event_ms,
            ),
            HeldKind::Transform { .. } => self.move_transform_drag(
                held,
                Value {
                    x: x as f64 - contact.origin.0 as f64,
                    y: y as f64 - contact.origin.1 as f64,
                    ..Value::ZERO
                },
                contact.pinch.map(|pinch| pinch.position()),
                now_ms,
                event_ms,
            ),
            HeldKind::Height { .. } => self.move_height_drag(
                held,
                Value::new((contact.origin.0 - x) as f64, (contact.origin.1 - y) as f64),
                now_ms,
                event_ms,
            ),
            HeldKind::Swipe { .. } => {
                self.move_swipe(held, x as f64 - contact.origin.0 as f64, now_ms, event_ms)
            }
        };
        if self.contact_live(&contact) {
            self.contact = Some(contact);
        } else {
            self.contact = Some(contact);
            let cancel = self.abandon_primary(self.pointer_now()).err();
            return result.and_then(|moved| cancel.map_or(Ok(moved), Err));
        }
        result
    }
    /// Accepted final sample, typed action while held, end once, pin released last.
    pub fn pointer_up(&mut self, x: f32, y: f32, now_ms: f64) -> Result<bool, String> {
        self.pointer_up_at(x, y, now_ms, now_ms)
    }
    /// [`Presenter::pointer_up`] for a lift at `event_ms` on the session clock.
    pub(crate) fn pointer_up_at(
        &mut self,
        x: f32,
        y: f32,
        now_ms: f64,
        event_ms: f64,
    ) -> Result<bool, String> {
        self.advance_overdue(now_ms);
        let (k, bit) = (self.pointer_kind, self.pointer_kind.press_bit());
        self.pressed &= !bit;
        self.pointers.cancelled &= !bit;
        self.pointers.held_mask[3] &= !k.bit();
        self.brush.ripples.input(now_ms);
        if self.stage_up(x, y, now_ms, event_ms)? {
            self.alert_pointer_up(x, y, now_ms, true, false);
            if self.agent_contact.kind() == Some(k) {
                self.agent_contact = crate::agent::contact::AgentContact::None;
            }
            return Ok(true);
        }
        if self.overlay_at(1, (x, y), None, now_ms) || self.scrollbar_pointer(1, x, y) {
            self.clear_popover_down(k);
            if self.agent_contact.kind() == Some(k) {
                self.agent_contact = crate::agent::contact::AgentContact::None;
            }
            return Ok(true);
        }
        if self.contact_owner().is_some_and(|c| c != k)
            || (self.contact.is_none()
                && self.pointer_held.is_some()
                && self.pointers.primary.0 != k)
            || self.brush.scrollbars.pressed.is_some_and(|p| p != k)
            || self.stage_contact().is_some_and(|c| c.owner != k)
            || self.top.overlay.pressed.is_some_and(|p| p != k)
            || self.painted_menu_owner().is_some_and(|p| p != k)
        {
            return Ok(false);
        }
        self.agent_contact = crate::agent::contact::AgentContact::None;
        let mark = self.hatch_pointer_mark(crate::hatches::Phase::Up, x, y);
        let result = self.with_hit_time(now_ms, |p| {
            p.defer_role_recovery(|p| p.pointer_lift(x, y, now_ms, event_ms))
        });
        self.field_drag = None;
        self.mouse_selection.release();
        self.forget_range_drag();
        self.refresh_feedback();
        self.settle_wheel_snaps();
        self.hatch_pointer(mark, crate::hatches::Phase::Up, x, y);
        result
    }
    pub(super) fn disarm_plain_press(&mut self) {
        self.clear_popover_down(self.pointer_kind);
        if let Some(contact) = &mut self.contact {
            contact.press_cancelled |= !contact.press_activates;
        }
    }

    fn pointer_lift(&mut self, x: f32, y: f32, now_ms: f64, event_ms: f64) -> Result<bool, String> {
        // The physical release target precedes authored pointerup mutations.
        // The retained pointerup path is not the mouse's hit at release.
        let click = (!self.contact_is_direct())
            .then(|| self.mouse_click_target(x, y))
            .flatten();
        // DOM's order: the node's `pointerup`, then any click.
        if self.pointers.primary.0 == self.pointer_kind {
            if let Some(error) = self.pointer_lifted(Some((x, y)), now_ms) {
                self.clear_popover_down(self.pointer_kind);
                return Err(error);
            }
        }
        self.retire_pointer();
        // A pen lift is a contact sample. Only a separate proximity move can start hover.
        let hover = self.pointer_kind == PointerKind::Mouse;
        if self.contact.is_none() {
            let completed = !self.popover_dragged(x, y);
            self.end_range_drag();
            self.alert_pointer_up(x, y, now_ms, completed, false);
            return self
                .hover_at(hover.then_some((x, y)), now_ms)
                .map_or(Ok(false), Err);
        }
        self.pointer_sample(x, y, now_ms)?;
        if let Some(held) = self.contact.as_mut().and_then(|c| c.hold.as_mut()) {
            held.lifting = true;
        }
        self.handler_tap_moved((x, y), event_ms);
        let slop = if self.contact_is_direct() {
            self.reader.lifting_slop.unwrap_or(Slop::Local)
        } else {
            Slop::Local
        };
        let moved = self.pointer_moved((x, y), (now_ms, event_ms), hover, slop);
        self.clear_raw_motion();
        let accepted = match moved {
            Ok(accepted) => accepted,
            Err(error) => {
                let _ = self.pointer_cancel(now_ms);
                return Err(error);
            }
        };
        // A range's `change` precedes the click, as HTML's does.
        let dragged = self.popover_dragged(x, y);
        self.end_range_drag();
        let Some(contact) = self.contact.take() else {
            self.alert_pointer_up(x, y, now_ms, false, false);
            return Ok(false);
        };
        self.alert_pointer_up(
            x,
            y,
            now_ms,
            !dragged && contact.is_plain_tap(),
            contact.is_canvas(),
        );
        if let Some(canvas) = contact.canvas {
            return Ok(self.canvas_pointer(canvas, "up", 0, x, y, now_ms));
        }
        let feedback = contact.feedback;
        let arranged = contact.group
            || contact
                .hold
                .as_ref()
                .is_some_and(|h| matches!(h.kind, HeldKind::Arrange(_)));
        let result = if contact.group {
            // Up anywhere drops on the sticky target (LLP 1094 D8).
            self.end_group(true, now_ms)
        } else if let Some(held) = contact.hold {
            if !accepted {
                self.end_contact(&held, HoldEnd::Cancel, now_ms)
                    .map(|_| false)
            } else {
                match held.kind {
                    HeldKind::Arrange(token) => {
                        self.end_arrange(token, Some(&held.velocity), now_ms)
                    }
                    HeldKind::Height { .. } => self.finish_height_drag(&held, now_ms),
                    HeldKind::Transform { .. } => {
                        self.finish_transform_drag(&held, contact.pinch.is_some(), now_ms)
                    }
                    HeldKind::Swipe { ways, .. } => {
                        let current = self
                            .host
                            .engine()
                            .value(held.motion().token.node(), held.motion().token.property())
                            .unwrap_or(Value::ZERO)
                            .x;
                        let mut error = None;
                        if let Some(kind) = ways
                            .completes(current)
                            .filter(|_| self.host.has_hold(held.motion().token))
                        {
                            if let Some(retained) = &contact.retained {
                                let delivered = match retained.swipe_for(kind) {
                                    Some(target) => self.retained_swipe_dispatch(
                                        target,
                                        held.motion().token,
                                        now_ms,
                                    ),
                                    None => Ok(false),
                                };
                                match delivered {
                                    Ok(false) => {
                                        let ended =
                                            self.end_swipe(&held, HoldEnd::Cancel, self.host.now());
                                        if let Some(key) = feedback {
                                            self.press_feedback(key, Edge::Cancel, now_ms);
                                            self.dirty = true;
                                        }
                                        self.set_collection_interaction(None);
                                        return ended.map(|_| false);
                                    }
                                    Err(e) => error = Some(e),
                                    Ok(true) => {}
                                }
                            } else {
                                error = self
                                    .host
                                    .dispatch_held(held.motion().token, kind, now_ms)
                                    .err();
                                error = error.or(self.after_commit());
                            }
                        }
                        let velocity = held.release_velocity();
                        let ended = self.end_swipe(&held, HoldEnd::Release { velocity }, now_ms);
                        error.map_or(ended.map(|_| true), Err)
                    }
                }
            }
        } else if contact.panning {
            // The last delta went out above; then the release, once.
            let velocity = contact.pan_velocity.estimate(event_ms / 1000.);
            match contact.candidate {
                Some(Candidate::Pan(key)) => self
                    .release_pan(key, (velocity.x, velocity.y), now_ms)
                    .map_or(Ok(true), Err),
                _ => Ok(true),
            }
        } else if contact.press_cancelled {
            Ok(false)
        } else if !self.contact_is_direct() && contact.retained.is_none() {
            if let Some(hit) = click
                .filter(|_| self.menu.is_none())
                .and_then(|key| self.host.kernel().node_by_key(key))
            {
                let (id, key) = (hit.id, hit.key);
                // Click targeting does not change the focus decided on down.
                let focus = contact
                    .focus_before_down
                    .or_else(|| (Some(key) != contact.hit).then_some(self.focus));
                let s = Some(((x, y), contact.press.1));
                self.with_press(s, |p| {
                    p.press_hit_after_down(id, (x, y), now_ms, focus, PressTarget::Clicked)
                });
            }
            Ok(false)
        } else if self.zoom_contact_lifted((x, y)) {
            Ok(false)
        } else if let Some(container) = self.tap_waits(contact.hit) {
            // A double tap could zoom here: the press waits for it (§3 rule 5).
            self.hold_press(container, contact, (x, y), now_ms);
            Ok(false)
        } else {
            self.press_and_double_tap(contact, x, y, now_ms, event_ms)
        };
        // Resolve the lift and its caret before the quick tap can change paint geometry.
        if let Some(key) = feedback {
            self.press_feedback(key, Edge::Up, now_ms);
            self.dirty = true;
        }
        if !arranged {
            self.set_collection_interaction(None);
        }
        if self.host.end_drag_layers() {
            self.dirty = true;
        }
        result
    }
}

#[cfg(test)]
#[path = "precedence_tests.rs"]
mod precedence_tests;

#[cfg(test)]
#[path = "press_paint_tests.rs"]
mod press_paint_tests;
