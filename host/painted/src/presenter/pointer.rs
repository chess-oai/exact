//! `pointerdown`, `pointerup` and `pointermove` (LLP 1005 §3; LLP 1056 §3
//! stage 3): DOM's events beside the contact, which they never take from.
//! The down and the up bubble (Charlie, 2026-10-15): every enabled node
//! from the press up that hears either holds the pointer until it lifts or is cancelled, innermost first, and the innermost hearing any of the
//! three also hears its moves; a free pointer's moves go to the innermost
//! node under it that hears them. Each carries the
//! `PointerEvent` record from the node's content box. The pointer is a mouse
//! (evdev, VNC: id 1) unless the shell says what touched the screen
//! ([`Presenter::set_pointer_kind`]: Android's reader names a finger or a pen
//! with each touch, and phased agent contacts are fingers unless `mouse: true`,
//! id 2 as on iOS); DOM's 0.5 of pressure while down either way. A wheel over a
//! node is DOM's `wheel` first (studio diary R3).
use super::*;
use exact_runner::{Event, KeyModifiers, MouseEvent, PointerEvent};

/// What the pointer is: DOM's `pointerType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PointerKind {
    /// A mouse: it hovers, and a focus it gives shows its ring.
    #[default]
    Mouse = 0,
    /// A finger on the screen.
    Touch = 1,
    /// A stylus on the screen.
    Pen = 2,
}

impl PointerKind {
    /// DOM's keyword.
    pub(crate) fn label(self) -> &'static str {
        ["mouse", "touch", "pen"][self as usize]
    }
    /// Non-mouse device bit for window-wide `isPrimary` tracking (`0` mouse, `1` touch, `2` pen).
    pub(crate) fn bit(self) -> u8 {
        self as u8
    }
    /// Bit on `Presenter.pressed` for this device's primary contact (`1` mouse, `128` touch, `256` pen).
    pub(crate) fn press_bit(self) -> u32 {
        [1, 128, 256][self as usize]
    }
}

pub(crate) const HOST_POINTER_KIND: PointerKind = if cfg!(target_os = "android") {
    PointerKind::Touch
} else {
    PointerKind::Mouse
};

/// DOM `pointerType` for an Android `MotionEvent` tool type (`0` unknown -> `None` / `""`).
pub(crate) fn tool_device(tool: i32) -> Option<PointerKind> {
    match tool {
        1 => Some(PointerKind::Touch),
        2 | 4 => Some(PointerKind::Pen),
        3 => Some(PointerKind::Mouse),
        _ => None,
    }
}

pub(crate) fn tool_label(tool: i32) -> &'static str {
    tool_device(tool).map_or("", PointerKind::label)
}

/// `(click count >= 1, device label)` and viewport point behind a pointer press.
pub(crate) type Click = (u32, &'static str);
pub(crate) type Press = ((f32, f32), Click);

pub(crate) fn press_event(sample: Option<Press>, held: KeyModifiers) -> Event {
    let mut mouse = MouseEvent::from_point(sample.map(|(p, _)| (p.0.into(), p.1.into())), held);
    if let Some((_, (detail, kind))) = sample {
        debug_assert!(matches!(kind, "" | "mouse" | "pen" | "touch"));
        mouse.detail = i32::try_from(detail.max(1)).unwrap_or(i32::MAX);
        mouse.pointer_type = kind;
    }
    Event::pressed(mouse)
}

/// One active non-primary finger tracked for `pointer*` observers (#3002).
pub(super) struct Finger {
    contact: (PointerKind, u32, bool),
    held: exact_kernel::NodeKey,
    path: Vec<exact_kernel::NodeKey>,
    at: (f32, f32),
}

/// Direct primary bits (`Touch` 128, `Pen` 256) and all pointer button bits on `Presenter.pressed`
/// (primary mouse 1 + aux 2..=16 + direct primary), excluding shell bar touch bits (32, 64).
pub(super) const DIRECT_BUTTONS: u32 = 128 | 256;
pub(super) const PRIMARY_BUTTONS: u32 = 1 | DIRECT_BUTTONS;
pub(super) const POINTER_BUTTONS: u32 = 0x1f | DIRECT_BUTTONS;

#[cfg(any(target_os = "android", test))]
#[derive(Clone, Copy)]
enum PenPhase {
    Hover,
    Down { from_hover: bool },
    Up(i64),
    HoverExit(i64),
}

/// Presenter-scoped touch ID counter and secondary multi-touch contacts (LLP 1005 §Events, #3002).
#[derive(Default)]
pub(crate) struct Contacts {
    next_id: u32,
    #[cfg(any(target_os = "android", test))]
    pen_proximity: Option<(u32, PenPhase)>,
    pub(super) primary: (PointerKind, u32, bool),
    /// Non-mouse device bits (`PointerKind::bit`): `[top bar, bottom bar, external window, primary page]`.
    pub(crate) held_mask: [u8; 4],
    /// Physical arrival-time `isPrimary` for the next Android down, consumed once and cleared on exit.
    pub(crate) down_primary: Option<bool>,
    pub(super) primary_at: Option<(f32, f32)>,
    /// A pen is above the screen, where the shell hears it hover
    /// ([`Presenter::pointer_hover`]); its next contact puts it on the screen.
    pub(super) pen_above: bool,
    /// Held pointer button bits whose contact was cancelled while still down.
    pub(super) cancelled: u32,
    pub(super) fingers: BTreeMap<i32, Finger>,
    pub(crate) other_fingers: BTreeMap<i32, PointerKind>,
}

impl Contacts {
    fn id_for(&mut self, kind: PointerKind) -> u32 {
        if kind == PointerKind::Mouse {
            1
        } else {
            self.next_id = self.next_id.saturating_add(1).max(2);
            self.next_id
        }
    }

    fn down_id(&mut self, kind: PointerKind) -> u32 {
        self.pen_id(kind).unwrap_or_else(|| self.id_for(kind))
    }

    fn pen_id(&self, kind: PointerKind) -> Option<u32> {
        #[cfg(any(target_os = "android", test))]
        if kind == PointerKind::Pen {
            return self.pen_proximity.map(|(id, _)| id);
        }
        let _ = kind;
        None
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn android_pen_sample(&mut self, action: i32, at_ns: i64) {
        use PenPhase::*;
        // Android can send hover exit and down (or up and hover enter)
        // for one physical sample. Retain the identity across that boundary.
        let same_sample = |at| at_ns >= 0 && at == at_ns;
        let down = |id, from_hover| Some((id, Down { from_hover }));
        self.pen_proximity = match (action, self.pen_proximity) {
            (0, Some((id, Hover))) => down(id, true),
            (0, Some((id, HoverExit(at)))) if same_sample(at) => down(id, true),
            (0, _) => down(self.id_for(PointerKind::Pen), false),
            (1, Some((id, Down { from_hover }))) => {
                Some((id, if from_hover { Hover } else { Up(at_ns) }))
            }
            (3, _) => None,
            (6, Some((id, Up(at)))) if same_sample(at) => Some((id, Hover)),
            (6, state @ Some((_, Hover | Down { .. }))) => state,
            (6, _) => Some((self.id_for(PointerKind::Pen), Hover)),
            (7, Some((id, Hover))) => Some((id, HoverExit(at_ns))),
            (_, state) => state,
        };
    }

    #[cfg(any(target_os = "android", test))]
    pub(super) fn clear_pen(&mut self) {
        self.pen_proximity = None;
    }

    /// Clear page and external window contacts while preserving Material bar holds (`held_mask[0..2]`).
    pub(crate) fn clear_page_down(&mut self, clear_other: bool) {
        (self.held_mask[2], self.held_mask[3]) = (0, 0);
        if clear_other {
            self.other_fingers.clear();
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) fn has_primary<D: DataSource>(p: &Presenter<D>) -> bool {
    p.pointer_held.is_some()
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn android_finger<D: DataSource>(
    p: &mut Presenter<D>,
    source_id: i32,
    action: i32,
    (x, y): (f32, f32),
    (kind, is_primary): (PointerKind, Option<bool>),
    (now_ms, at_ns): (f64, i64),
) -> bool {
    if kind == PointerKind::Pen
        || (action == 3
            && (p
                .pointers
                .fingers
                .get(&source_id)
                .is_some_and(|f| f.contact.0 == PointerKind::Pen)
                || p.pointers.other_fingers.get(&source_id) == Some(&PointerKind::Pen)))
    {
        p.pointers.android_pen_sample(action, at_ns);
    }
    p.pointers.down_primary = (action == 0).then_some(is_primary).flatten();
    let took = finger(p, source_id, action, x, y, kind, now_ms);
    p.pointers.down_primary = None;
    took
}

fn record_at(
    offset: (f32, f32),
    (x, y): (f32, f32),
    (button, buttons): (i8, u8),
    (kind, id, is_primary): (PointerKind, u32, bool),
    held: exact_runner::KeyModifiers,
) -> Option<PointerEvent> {
    let (label, p) = (kind.label(), if buttons != 0 { 0.5 } else { 0.0 });
    let mut r = PointerEvent::parse(&format!(
        "{},{},{button},{buttons},{p},{label},{id},{x},{y}",
        offset.0, offset.1
    ))?;
    // The modifiers held (gallery F20), as a `MouseEvent` has them.
    r.held = held;
    r.is_primary = is_primary;
    Some(r)
}

fn record_for<D: DataSource>(
    p: &mut Presenter<D>,
    view: ViewId,
    (x, y): (f32, f32),
    button: i8,
    buttons: u8,
    contact: (PointerKind, u32, bool),
) -> Option<PointerEvent> {
    let (ox, oy, _, _) = p.rect_of(view)?;
    let kernel = p.host.kernel();
    let (left, top, _, _) = exact_kernel::svg::scene::content_box(kernel, &kernel.node(view)?);
    record_at(
        (x - ox - left, y - oy - top),
        (x, y),
        (button, buttons),
        contact,
        p.modifiers(),
    )
}

fn finish_finger<D: DataSource>(
    p: &mut Presenter<D>,
    e: Finger,
    at: (f32, f32),
    lifted: bool,
    now_ms: f64,
) {
    let spec = if lifted {
        (0, 0, EventKind::Pointerup)
    } else {
        (-1, 0, EventKind::Pointercancel)
    };
    p.walk_pointer(&e.path, at, spec, e.contact, now_ms, 3);
}

/// Input for a secondary contact without taking the active gesture (LLP 1005 §3).
/// Phases are down (0), up (1), move (2), and cancel (3).
pub fn finger<D: DataSource>(
    p: &mut Presenter<D>,
    source_id: i32,
    action: i32,
    x: f32,
    y: f32,
    kind: PointerKind,
    now_ms: f64,
) -> bool {
    match action {
        0 => {
            if let Some(stale) = p.pointers.fingers.remove(&source_id) {
                let at = stale.at;
                finish_finger(p, stale, at, false, now_ms);
            }
            p.pointers.other_fingers.remove(&source_id);
            let is_primary = p.take_is_primary(kind, true);
            let Some(held) = p.pointer_target_down(x, y) else {
                if kind != PointerKind::Mouse {
                    p.pointers.other_fingers.insert(source_id, kind);
                }
                return false;
            };
            let Some(held_key) = p.host.kernel().node(held).map(|n| n.key) else {
                return false;
            };
            let path = p.pointer_path_keys(held);
            let contact = (kind, p.pointers.down_id(kind), is_primary);
            p.pointers.fingers.insert(
                source_id,
                Finger {
                    contact,
                    held: held_key,
                    path: path.clone(),
                    at: (x, y),
                },
            );
            p.walk_pointer(
                &path,
                (x, y),
                (0, 1, EventKind::Pointerdown),
                contact,
                now_ms,
                3,
            );
            true
        }
        2 => {
            let Some(entry) = p.pointers.fingers.get_mut(&source_id) else {
                return false;
            };
            entry.at = (x, y);
            let (held, contact) = (entry.held, entry.contact);
            let Some(view) = p.host.kernel().node_by_key(held).map(|n| n.id) else {
                return true;
            };
            let Some(record) = record_for(p, view, (x, y), -1, 1, contact) else {
                return true;
            };
            if let Some(error) = p.pointer_dispatch(
                view,
                EventKind::Pointermove,
                Event::Pointermove(record),
                now_ms,
            ) {
                p.host.log(error);
            }
            true
        }
        1 | 3 => {
            p.pointers.other_fingers.remove(&source_id);
            let Some(entry) = p.pointers.fingers.remove(&source_id) else {
                return false;
            };
            finish_finger(p, entry, (x, y), action == 1, now_ms);
            true
        }
        _ => false,
    }
}

/// Cancel every active secondary pointer contact (scroll takeover or abandoned touch).
/// With `keep_down`, cancelled non-mouse contacts stay in `other_fingers` until lifted.
pub(super) fn cancel_all<D: DataSource>(p: &mut Presenter<D>, now_ms: f64, keep_down: bool) {
    for (id, entry) in std::mem::take(&mut p.pointers.fingers) {
        if keep_down && entry.contact.0 != PointerKind::Mouse {
            p.pointers.other_fingers.insert(id, entry.contact.0);
        }
        let at = entry.at;
        finish_finger(p, entry, at, false, now_ms);
    }
}

const KINDS: [EventKind; 4] = [
    EventKind::Pointerdown,
    EventKind::Pointerup,
    EventKind::Pointercancel,
    EventKind::Pointermove,
];

impl<D: DataSource> Presenter<D> {
    /// What the pointer is from now on (LLP 1115.001 D7.4): told by a shell
    /// that knows, with each contact. Finger and pen presses leave no focus ring.
    pub fn set_pointer_kind(&mut self, kind: PointerKind) {
        self.pointer_kind = kind;
        self.pointers.pen_above = false;
    }

    pub(crate) fn pointer_kind(&self) -> PointerKind {
        self.pointer_kind
    }

    /// Whether the pointer touches the screen itself (a finger, a pen on
    /// it): it is nowhere between contacts, so nothing is hovered. A pen the
    /// shell hears above the screen hovers, as a pen does on the web.
    pub(crate) fn direct(&self) -> bool {
        match self.pointer_kind {
            PointerKind::Mouse => false,
            PointerKind::Touch => true,
            PointerKind::Pen => !self.pointers.pen_above,
        }
    }

    pub(super) fn pointer_can_hover(&self) -> bool {
        match self.pointer_kind {
            PointerKind::Mouse => true,
            PointerKind::Touch => false,
            PointerKind::Pen => self.pressed & PointerKind::Pen.press_bit() == 0,
        }
    }

    /// Stylus proximity is separate from contact; its exit must not end a drag.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn pen_hover(&mut self, at: Option<(f32, f32)>, now_ms: f64) -> Result<(), String> {
        if let Some((x, y)) = at {
            if self.pressed & PointerKind::Pen.press_bit() != 0 {
                return Ok(());
            }
            if self.pointer_held.is_some()
                || self.contact_owner().is_some()
                || self.stage_owner().is_some()
            {
                // The pen can hover while another device owns the drag.
                let id = self
                    .pointers
                    .pen_id(PointerKind::Pen)
                    .expect("stylus in proximity");
                let contact = (
                    PointerKind::Pen,
                    id,
                    self.contact_is_primary(PointerKind::Pen, true),
                );
                let error = self.hover_at(Some((x, y)), now_ms).or_else(|| {
                    let hit = self.hit(x, y)?;
                    let view = self.pointer_node(hit, &[EventKind::Pointermove])?;
                    self.dispatch_pointer_move(view, (x, y), 0, contact, now_ms)
                });
                self.refresh_feedback();
                return error.map_or(Ok(()), Err);
            } else {
                self.set_pointer_kind(PointerKind::Pen);
                self.pointer_move(x, y, now_ms)?;
            }
        } else if self.pointer_kind == PointerKind::Pen
            || matches!(
                self.pointers.pen_proximity,
                Some((_, PenPhase::HoverExit(_)))
            )
        {
            let error = self.hover_at(None, now_ms);
            self.refresh_feedback();
            if let Some(error) = error {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn with_pointer<R>(&mut self, k: PointerKind, f: impl FnOnce(&mut Self) -> R) -> R {
        let prev = std::mem::replace(&mut self.pointer_kind, k);
        let out = f(self);
        self.pointer_kind = prev;
        out
    }

    /// The innermost enabled node from `hit` up that hears one of `kinds`.
    /// A `wheel` is heard by a disabled box too, as by a `<div disabled>`
    /// in Chrome; only a disabled form control is out (review b5-b 4).
    pub(super) fn pointer_node(&self, hit: ViewId, kinds: &[EventKind]) -> Option<ViewId> {
        if self.host.route_visibility(hit).1 {
            return None;
        }
        let kernel = self.host.kernel();
        let mut at = Some(hit);
        while let Some(n) = at {
            let node = kernel.node(n)?;
            let hears = self.host.runner().handlers_of(n);
            let out = if kinds == [EventKind::Wheel] {
                crate::surfaces::controls::disabled_control(&node)
            } else {
                node.props.bool(PropId::Disabled) == Some(true)
            };
            if !out && !self.host.route_visibility(n).1 && kinds.iter().any(|k| hears.contains(k)) {
                return Some(n);
            }
            at = self.listener_parent(kernel, n);
        }
        None
    }

    /// Track externally held non-mouse contacts for window-wide `isPrimary` (LLP 1005 §3).
    pub fn set_window_contacts(&mut self, down: &[(u64, PointerKind)], held: Option<u64>) {
        let f = |m, &(id, k): &(u64, PointerKind)| m | if Some(id) != held { k.bit() } else { 0 };
        self.pointers.held_mask[2] = down.iter().fold(0, f);
    }

    fn contact_is_primary(&self, kind: PointerKind, include_primary: bool) -> bool {
        let b = kind.bit();
        let n = if include_primary { 4 } else { 3 };
        b == 0
            || !(self.pointers.held_mask[..n].iter().any(|m| m & b != 0)
                || self.pointers.fingers.values().any(|f| f.contact.0 == kind)
                || self.pointers.other_fingers.values().any(|&k| k == kind))
    }

    fn primary_contact(&self) -> (PointerKind, u32, bool) {
        if self.pointer_held.is_some() {
            return self.pointers.primary;
        }
        let k = self.pointer_kind;
        let id = self.pointers.pen_id(k).unwrap_or_else(|| {
            if k == PointerKind::Mouse {
                1
            } else {
                self.pointers.primary.1.max(2)
            }
        });
        (k, id, self.contact_is_primary(k, false))
    }

    /// The record of a viewport point as `view` sees it, from its content
    /// box, and the viewport point itself (`clientX`, LLP 1094 D11): the
    /// button that changed (DOM's number, -1 for none) and those held.
    pub(super) fn pointer_record(
        &mut self,
        view: ViewId,
        x: f32,
        y: f32,
        button: i8,
        buttons: u8,
    ) -> Option<PointerEvent> {
        let contact = self.primary_contact();
        record_for(self, view, (x, y), button, buttons, contact)
    }

    /// Like [`Self::pointer_record`], but keeps the viewport point, contact
    /// and modifiers with `(0, 0)` offsets when `view` has no painted box
    /// (for instance a `visibility="hidden"` inline ancestor).
    pub(super) fn pointer_record_or_client(
        &mut self,
        view: ViewId,
        x: f32,
        y: f32,
        button: i8,
        buttons: u8,
    ) -> Option<PointerEvent> {
        let contact = self.primary_contact();
        self.pointer_record_with_contact_or_client(view, x, y, button, buttons, contact)
    }

    pub(super) fn pointer_record_with_contact_or_client(
        &mut self,
        view: ViewId,
        x: f32,
        y: f32,
        button: i8,
        buttons: u8,
        contact: (PointerKind, u32, bool),
    ) -> Option<PointerEvent> {
        record_for(self, view, (x, y), button, buttons, contact).or_else(|| {
            record_at(
                (0.0, 0.0),
                (x, y),
                (button, buttons),
                contact,
                self.modifiers(),
            )
        })
    }

    pub(super) fn pointer_dispatch(
        &mut self,
        view: ViewId,
        kind: EventKind,
        event: Event,
        now_ms: f64,
    ) -> Option<String> {
        if !self.host.runner().handlers_of(view).contains(&kind) {
            return None;
        }
        self.host
            .dispatch_at(view, event, now_ms)
            .or(self.after_commit())
    }

    pub(crate) fn pointer_owner(&self) -> Option<PointerKind> {
        self.pointer_held.map(|_| self.pointers.primary.0)
    }

    pub(crate) fn pointer_primary_position(&self) -> Option<(f32, f32)> {
        self.pointer_held.and(self.pointers.primary_at)
    }

    pub(super) fn pointer_holder_live(&self) -> bool {
        self.pointer_held.is_some_and(|key| self.input_allowed(key))
    }

    /// Retire secondary fingers whose held target is no longer allowed input,
    /// keeping non-mouse contacts in `other_fingers` until their real lift.
    pub(super) fn retire_secondary_pointers(&mut self, now_ms: f64) {
        let dead: Vec<i32> = self
            .pointers
            .fingers
            .iter()
            .filter_map(|(&id, f)| (!self.input_allowed(f.held)).then_some(id))
            .collect();
        for id in dead {
            let Some(entry) = self.pointers.fingers.remove(&id) else {
                continue;
            };
            if entry.contact.0 != PointerKind::Mouse {
                self.pointers.other_fingers.insert(id, entry.contact.0);
            }
            let at = entry.at;
            finish_finger(self, entry, at, false, now_ms);
        }
    }

    /// The button went down at a viewport point.
    pub(super) fn pointer_pressed(&mut self, x: f32, y: f32, now_ms: f64) -> Option<String> {
        self.pointer_pressed_with(x, y, 1, now_ms)
    }

    fn take_is_primary(&mut self, kind: PointerKind, include_primary: bool) -> bool {
        self.pointers
            .down_primary
            .take()
            .unwrap_or_else(|| self.contact_is_primary(kind, include_primary))
    }

    fn pointer_target_down(&mut self, x: f32, y: f32) -> Option<ViewId> {
        let hit = self.hit(x, y);
        self.hold_input(hit);
        hit.and_then(|h| self.pointer_node(h, &KINDS))
    }

    fn pointer_path_keys(&self, held: ViewId) -> Vec<exact_kernel::NodeKey> {
        let mut keys = Vec::new();
        let mut at = Some(held);
        while let Some(view) = at.and_then(|n| self.pointer_node(n, &KINDS[..3])) {
            if let Some(node) = self.host.kernel().node(view) {
                keys.push(node.key);
            }
            at = self.listener_parent(self.host.kernel(), view);
        }
        keys
    }

    /// Bubble `kind` along `path`. `flags`: bit 0 logs errors instead of returning, bit 1 retires.
    fn walk_pointer(
        &mut self,
        path: &[exact_kernel::NodeKey],
        at: (f32, f32),
        (button, buttons, kind): (i8, u8, EventKind),
        contact: (PointerKind, u32, bool),
        now_ms: f64,
        flags: u8,
    ) -> Option<String> {
        let mut error = None;
        let outer = std::mem::replace(&mut self.pointer_walking, true);
        self.stopped();
        for &key in path {
            let Some(node) = self.host.kernel().node_by_key(key) else {
                continue;
            };
            if kind == EventKind::Pointerdown && node.props.bool(PropId::Disabled) == Some(true) {
                continue;
            }
            let view = node.id;
            let Some(record) = record_for(self, view, at, button, buttons, contact) else {
                continue;
            };
            let event = match kind {
                EventKind::Pointerdown => Event::Pointerdown(record),
                EventKind::Pointerup => Event::Pointerup(record),
                _ => Event::Pointercancel(record),
            };
            if let Some(e) = self.pointer_dispatch(view, kind, event, now_ms) {
                if flags & 1 != 0 {
                    self.host.log(e);
                } else {
                    error = error.or(Some(e));
                }
            }
            if self.stopped() {
                break;
            }
        }
        self.pointer_walking = outer;
        if flags & 2 != 0 {
            self.retire_pointer();
        }
        error
    }

    /// A button went down with no other held, any button, as in a browser
    /// (review b5-b 1): the innermost node hearing the pointer holds it,
    /// and its `pointerdown` bubbles to every node above that hears it.
    pub(crate) fn pointer_pressed_with(
        &mut self,
        x: f32,
        y: f32,
        buttons: u8,
        now_ms: f64,
    ) -> Option<String> {
        // A press on a held node lets its hold go (LLP 1122 D8).
        let held = self.pointer_target_down(x, y)?;
        let path = self.pointer_path_keys(held);
        self.pointer_held = self.host.kernel().node(held).map(|n| n.key);
        self.pointer_path = path.clone();
        self.pointer_buttons = buttons;
        let kind = self.pointer_kind;
        let id = self.pointers.down_id(kind);
        let contact = (kind, id, self.take_is_primary(kind, false));
        self.pointers.primary = contact;
        self.pointers.primary_at = self.pointer_held.map(|_| (x, y));
        let spec = (dom_button(buttons), buttons, EventKind::Pointerdown);
        self.walk_pointer(&path, (x, y), spec, contact, now_ms, 2)
    }

    /// Whether a handler run since `commands` held `from` called
    /// `preventDefault()`. Those calls are taken: the event that queued them
    /// has its answer. One an earlier event queued is not this event's, and
    /// stays for the loop's drain, which drops it.
    pub(super) fn prevented_since(&mut self, from: usize) -> bool {
        let tail = self.commands.split_off(from.min(self.commands.len()));
        let queued = self.commands.len() + tail.len();
        (self.commands).extend(tail.into_iter().filter(|c| c.name != "preventDefault"));
        self.commands.len() != queued
    }

    /// A walk ended: a contact one of its handlers retired is cancelled now.
    fn walked(&mut self, outer: bool) {
        self.pointer_walking = outer;
        self.retire_pointer();
    }

    /// Whether the dispatch just made called `stopPropagation()`, which ends
    /// this event's bubbling there, as the DOM's does; the command is the
    /// event's, never one for the host to run.
    fn stopped(&mut self) -> bool {
        let queued = self.commands.len();
        self.commands.retain(|c| c.name != "stopPropagation");
        self.commands.len() != queued
    }

    pub(crate) fn clear_cancelled_buttons(&mut self, bits: u32) {
        self.pointers.cancelled &= !bits;
    }

    /// Whether the pointer can emit free (uncaptured) move events: a mouse can
    /// unless a held button's contact was cancelled; a pen can while hovering
    /// with no pointer button held; touch never emits free moves.
    pub(super) fn pointer_can_free_move(&self) -> bool {
        debug_assert_eq!(self.pointers.cancelled & !self.pressed, 0);
        let mask = if self.direct() {
            self.pointer_kind.press_bit()
        } else {
            0x1f
        };
        self.pointers.cancelled & mask == 0
            && (!self.contact_is_direct()
                || (self.pointer_kind == PointerKind::Pen && self.pressed & mask == 0))
    }

    /// The pointer moved: the held node's move, or a free pointer's over
    /// the innermost node hearing one.
    pub(super) fn pointer_moved_over(&mut self, x: f32, y: f32, now_ms: f64) -> Option<String> {
        let (view, buttons) = match self.pointer_held {
            Some(key) if self.pointers.primary.0 == self.pointer_kind => {
                self.pointers.primary_at = Some((x, y));
                (
                    self.host.kernel().node_by_key(key)?.id,
                    self.pointer_buttons,
                )
            }
            Some(_) => return None,
            None if self.contact.is_none() && self.pointer_can_free_move() => {
                let hit = self.hit(x, y)?;
                (self.pointer_node(hit, &[EventKind::Pointermove])?, 0)
            }
            None => return None,
        };
        self.dispatch_pointer_move(view, (x, y), buttons, self.primary_contact(), now_ms)
    }

    fn dispatch_pointer_move(
        &mut self,
        view: ViewId,
        at: (f32, f32),
        buttons: u8,
        contact: (PointerKind, u32, bool),
        now_ms: f64,
    ) -> Option<String> {
        let record = record_for(self, view, at, -1, buttons, contact)?;
        self.pointer_dispatch(
            view,
            EventKind::Pointermove,
            Event::Pointermove(record),
            now_ms,
        )
    }

    /// A button other than the primary over no canvas: the first button
    /// down with none held is a `pointerdown`, the last up a `pointerup`,
    /// and a chord changes the held buttons the moves report. True when a
    /// `pointerup` handler prevented its default (a back or forward
    /// button's history step, LLP 1115.000 D5.5).
    pub(crate) fn aux_pointer(
        &mut self,
        before: u32,
        after: u32,
        x: f32,
        y: f32,
        now_ms: f64,
    ) -> bool {
        self.advance_overdue(now_ms);
        self.defer_role_recovery(|p| p.aux_pointer_inner(before, after, x, y, now_ms))
    }

    fn aux_pointer_inner(&mut self, before: u32, after: u32, x: f32, y: f32, now_ms: f64) -> bool {
        let primary = self.pointer_buttons & 1;
        let buttons = primary | after as u8;
        let mut prevented = false;
        let error = if self.pointer_held.is_none() && before == 0 && after != 0 {
            // Any button's press outside a popover light-dismisses it on release (HTML).
            if self.dismissible_alert().is_some_and(|a| !a.modal) {
                self.alert_pointer_down(x, y, now_ms);
            }
            self.pointer_pressed_with(x, y, after as u8, now_ms)
        } else if self.pointer_held.is_some() && buttons == 0 {
            let error;
            (error, prevented) = self.pointer_lifted_by(
                Some((x, y)),
                Some(dom_button((before & !after) as u8)),
                now_ms,
            );
            self.alert_pointer_up(x, y, now_ms, true, false);
            error
        } else {
            if self.pointer_held.is_some() {
                self.pointer_buttons = buttons;
            }
            if before != 0 && buttons == 0 {
                self.alert_pointer_up(x, y, now_ms, true, false);
            }
            None
        };
        if let Some(e) = error {
            eprintln!("exact: {e}");
        }
        prevented
    }

    /// The held pointer lifted: `pointerup`
    /// for every node that held it still in the tree, innermost first.
    pub(super) fn pointer_lifted(&mut self, at: Option<(f32, f32)>, now_ms: f64) -> Option<String> {
        self.pointer_lifted_by(at, Some(0), now_ms).0
    }

    /// A released button or a cancelled contact (no button changed).
    pub(super) fn pointer_lifted_by(
        &mut self,
        at: Option<(f32, f32)>,
        button: Option<i8>,
        now_ms: f64,
    ) -> (Option<String>, bool) {
        if self.pointer_held.take().is_none() {
            debug_assert!(self.pointers.primary_at.is_none());
            return (None, false);
        }
        let contact = self.pointers.primary;
        let primary_at = self.pointers.primary_at.take();
        self.pointer_buttons = 0;
        let path = std::mem::take(&mut self.pointer_path);
        let Some(at) = at
            .or(self.contact_position())
            .or(primary_at)
            .or(self.pointer)
        else {
            return (None, false);
        };
        let from = self.commands.len();
        let spec = match button {
            Some(b) => (b, 0, EventKind::Pointerup),
            None => (-1, 0, EventKind::Pointercancel),
        };
        let error = self.walk_pointer(&path, at, spec, contact, now_ms, 0);
        (error, self.prevented_since(from))
    }

    /// DOM's `wheel` at a viewport point (studio diary R3): every enabled
    /// node from the hit up that hears it, innermost first, as it bubbles,
    /// each with its `WheelEvent` (pixels, the web's sign), until one calls
    /// `stopPropagation()`. Returns `(prevented, dispatched)`: when `prevented`
    /// is true the caller does not scroll; when `dispatched` is false no
    /// handler ran and the precomputed hit remains valid.
    pub(crate) fn wheel_event(
        &mut self,
        hit: Option<ViewId>,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
    ) -> (bool, bool) {
        let mut path = Vec::new();
        let mut at = hit;
        while let Some(id) = at.and_then(|id| self.pointer_node(id, &[EventKind::Wheel])) {
            path.push(id);
            at = self.listener_parent(self.host.kernel(), id);
        }
        if path.is_empty() {
            return (false, false);
        }
        (
            self.defer_role_recovery(|p| p.wheel_event_inner(path, x, y, dx, dy)),
            true,
        )
    }

    fn wheel_event_inner(&mut self, path: Vec<ViewId>, x: f32, y: f32, dx: f32, dy: f32) -> bool {
        let mut prevented = false;
        let outer = std::mem::replace(&mut self.pointer_walking, true);
        self.stopped();
        for view in path {
            let Some(point) = self.pointer_record(view, x, y, -1, 0) else {
                continue;
            };
            let wheel = exact_runner::WheelEvent {
                offset_x: point.offset_x,
                offset_y: point.offset_y,
                delta_x: f64::from(dx),
                delta_y: f64::from(dy),
                delta_mode: 0.0,
                held: point.held,
            };
            let now = self.pointer_now();
            let from = self.commands.len();
            if let Some(error) =
                self.pointer_dispatch(view, EventKind::Wheel, Event::Wheel(wheel), now)
            {
                self.host.log(error);
            }
            prevented |= self.prevented_since(from);
            if self.stopped() {
                break;
            }
        }
        self.walked(outer);
        prevented
    }
}

#[cfg(test)]
#[path = "touch_tests.rs"]
mod touch_tests;

#[cfg(test)]
#[path = "primary_tests.rs"]
mod primary_tests;

#[cfg(test)]
#[path = "pointer_holder_tests.rs"]
mod pointer_holder_tests;

/// DOM's `MouseEvent.button` for the lowest of `buttons`' bits (UI Events):
/// primary 1 is 0, auxiliary 4 is 1, secondary 2 is 2, back 8 is 3 and
/// forward 16 is 4.
pub(crate) fn dom_button(buttons: u8) -> i8 {
    match buttons.isolate_lowest_one() {
        2 => 2,
        4 => 1,
        8 => 3,
        16 => 4,
        _ => 0,
    }
}
