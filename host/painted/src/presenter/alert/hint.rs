//! HTML's `hint` popover stack beside the top layer's other surfaces: which
//! open box a press or a point reaches, which hints a press or an opening
//! closes, and which boxes paint and take input above an open shell surface
//! or painted select list (LLP 1021 D2).
use super::*;

/// Pending non-modal popover light-dismiss state captured on `pointerdown`,
/// applied only on a completed tap at `pointerup` (HTML's "light dismiss
/// open popovers" / Chromium, expo/exact#3179).
#[derive(Clone, Copy)]
pub(in crate::presenter) struct PopoverDown {
    owner: PointerKind,
    origin: (f32, f32),
    target: Option<(NodeKey, PopoverKind)>,
}

impl<D: DataSource> Presenter<D> {
    pub(in crate::presenter) fn has_hint_popover(&self) -> bool {
        self.alerts
            .iter()
            .any(|a| self.alert_stack(a) == Some(PopoverKind::Hint))
    }
    /// The owner of the hint stack: what its first hint was shown from.
    pub(in crate::presenter) fn first_hint_owner(&self) -> Option<NodeKey> {
        let alert = (self.alerts.iter())
            .find(|a| self.alert_stack(a) == Some(PopoverKind::Hint))
            .map(|a| (a.serial, a.hint_owner));
        let list = self.hint_surface().map(|l| (l.order, l.owner));
        [alert, list]
            .into_iter()
            .flatten()
            .min_by_key(|&(order, _)| order)
            .and_then(|(_, owner)| owner)
    }
    /// The owner of the hint stack a hint shown at `target` from `invoker`
    /// joins above its hint `ancestor`: that ancestor's owner, else the
    /// newest `auto` popover or surface that holds either.
    pub(in crate::presenter) fn hint_owner_for(
        &self,
        ancestor: Option<NodeKey>,
        target: ViewId,
        invoker: Option<ViewId>,
    ) -> Option<NodeKey> {
        let owner_of = |key| match self.alerts.iter().find(|a| a.key == key) {
            Some(a) => a.hint_owner,
            None => (self.hint_surface().filter(|l| l.key == key)).and_then(|l| l.owner),
        };
        (ancestor.and_then(owner_of))
            .or_else(|| self.popover_ancestor(PopoverKind::Auto, target, invoker))
    }
    /// The open surface's place in the top layer: the shell's surface's
    /// or the painted select menu's.
    pub(in crate::presenter) fn surface_order(&self) -> Option<u32> {
        self.shape_surface_meta()
            .map(|(_, s, _)| s)
            .or_else(|| self.menu.map(|_| self.top.menu_serial))
    }
    pub(in crate::presenter) fn hint_holds_above(&self, id: ViewId, min_serial: u32) -> bool {
        self.alerts.iter().any(|a| {
            a.serial > min_serial
                && self.alert_stack(a) == Some(PopoverKind::Hint)
                && self.open_holds_key(a.key, id)
        })
    }
    /// Whether `open` paints and takes input above the surface `serial`:
    /// a hint opened after it does, and anything opened after a manual select.
    pub(in crate::presenter) fn alert_over_surface(&self, open: &Open, serial: u32) -> bool {
        open.serial > serial
            && (self.manual_surface() || self.alert_stack(open) == Some(PopoverKind::Hint))
    }
    /// Whether the focus is in a hint opened after the surface `serial`
    /// beside it (not over a modal one, nor a status item's own window):
    /// the focused control then takes the keys and text, not the surface.
    pub(in crate::presenter) fn focus_in_hint_above(&self, serial: u32) -> bool {
        !self.modal_surface_open()
            && !self.detached_surface_open()
            && self
                .focus
                .is_some_and(|id| self.hint_holds_above(id, serial))
    }
    pub(in crate::presenter) fn hint_holds(&self, id: ViewId) -> bool {
        self.hint_holds_above(id, 0)
    }
    pub(in crate::presenter) fn alert_at_above(&mut self, x: f32, y: f32, min_serial: u32) -> bool {
        if !self.alerts.iter().any(|a| a.serial > min_serial) {
            return false;
        }
        let Some(hit) = self.hit(x, y) else {
            return false;
        };
        self.alerts
            .iter()
            .any(|a| a.serial > min_serial && self.open_holds_key(a.key, hit))
    }
    /// The node of a box painted above the surface at `order` at the
    /// viewport point (`x`, `y`), as a pointer there finds it: of a hint
    /// opened after it, or of any box opened after a manual select.
    pub(in crate::presenter) fn box_above(&mut self, order: u32, x: f32, y: f32) -> Option<ViewId> {
        let hit = if self.manual_surface() {
            self.hit(x, y)
        } else {
            self.hint_hit_at(x, y)
        }?;
        (self.alerts.iter())
            .any(|a| self.alert_over_surface(a, order) && self.open_holds_key(a.key, hit))
            .then_some(hit)
    }
    /// The roots of the boxes painted above the open surface.
    pub(in crate::presenter) fn surface_access_alerts(&self) -> Vec<ViewId> {
        let Some(order) = self.surface_order() else {
            return Vec::new();
        };
        let k = self.host.kernel();
        (self.alerts.iter())
            .filter(|a| self.alert_over_surface(a, order))
            .filter_map(|a| k.node_by_key(a.key).map(|n| n.id))
            .collect()
    }
    pub(super) fn popover_hit(
        &self,
        id: ViewId,
        hint_only: bool,
        min_serial: u32,
        allow_invoker: bool,
    ) -> Option<(NodeKey, PopoverKind)> {
        let invoker = allow_invoker || (hint_only && self.hint_holds_above(id, min_serial));
        self.alerts.iter().rev().find_map(|a| {
            if a.serial <= min_serial {
                return None;
            }
            let stack = self
                .alert_stack(a)
                .filter(|&s| !hint_only || s == PopoverKind::Hint)?;
            (self.open_holds_key(a.key, id) || (invoker && self.open_invoker_holds(a.key, id)))
                .then_some((a.key, stack))
        })
    }
    pub(in crate::presenter) fn hint_hit_at(&mut self, x: f32, y: f32) -> Option<ViewId> {
        if !self.display.contains(x, y) || !self.has_hint_popover() {
            return None;
        }
        self.boxes();
        self.painted_hit(&self.boxes, x, y, PaintHit::Published)
    }
    /// Whether a press in a hint dismisses the open surface: one the press
    /// is outside of, unless it owns the hint stack or is in it (a select
    /// shown as a hint, which the hints opened after it stack on).
    pub(super) fn surface_dismissed_by_hint(&self) -> bool {
        self.menu.is_some()
            || self.shape_surface_meta().is_some_and(|(k, _, m)| {
                !m && self.surface_outside()
                    && self.hint_surface().is_none()
                    && self.first_hint_owner() != Some(k)
            })
    }
    pub(in crate::presenter) fn hint_over_surface(
        &mut self,
        x: f32,
        y: f32,
        min_serial: u32,
        outside: bool,
    ) -> bool {
        let allow = outside && self.surface_dismissed_by_hint();
        self.hint_hit_at(x, y)
            .and_then(|id| self.popover_hit(id, true, min_serial, allow))
            .is_some()
    }
    pub(in crate::presenter) fn press_hint_surface(
        &mut self,
        target: Option<ViewId>,
        min_serial: u32,
        allow_page_invoker: bool,
        now: f64,
    ) -> bool {
        let dismiss = self.surface_dismissed_by_hint();
        let Some((hint, _)) = target
            .and_then(|id| self.popover_hit(id, true, min_serial, allow_page_invoker && dismiss))
        else {
            return false;
        };
        self.alert_close_stack_after(Some(hint), PopoverKind::Hint, now);
        if dismiss {
            if self.menu.is_some() {
                self.close_painted_menu();
            } else {
                self.dismiss_shape_surface(now);
            }
        }
        true
    }
    /// The newest open popover of `stack` that holds `target` or its
    /// `invoker`. The shell's surface is one: in the hint stack a select it
    /// shows as a hint, in the `auto` stack any surface but a modal one.
    pub(in crate::presenter) fn popover_ancestor(
        &self,
        stack: PopoverKind,
        target: ViewId,
        invoker: Option<ViewId>,
    ) -> Option<NodeKey> {
        let holds = |key| {
            self.open_holds_key(key, target) || invoker.is_some_and(|s| self.open_holds_key(key, s))
        };
        let alert = (self.alerts.iter().rev())
            .find(|a| self.alert_stack(a) == Some(stack) && holds(a.key))
            .map(|a| (a.key, a.serial));
        let surface = match stack {
            PopoverKind::Hint => self.hint_surface().map(|l| (l.key, l.order)),
            _ => (self.shape_surface_meta())
                .filter(|&(.., modal)| !modal)
                .map(|(k, s, _)| (k, s)),
        };
        let surface = surface.filter(|&(k, _)| holds(k));
        [alert, surface]
            .into_iter()
            .flatten()
            .max_by_key(|&(_, serial)| serial)
            .map(|(key, _)| key)
    }
    pub(in crate::presenter) fn opens_in_hint_stack(
        &self,
        id: ViewId,
        key: NodeKey,
        invoker: Option<ViewId>,
    ) -> bool {
        match self.popover_kind(key) {
            Some(PopoverKind::Hint) => true,
            Some(PopoverKind::Auto) => self
                .popover_ancestor(PopoverKind::Hint, id, invoker)
                .is_some(),
            _ => false,
        }
    }
    pub(in crate::presenter) fn alert_above_surface(&self) -> bool {
        let Some(alert) = self.dismissible_alert() else {
            return false;
        };
        self.surface_order().is_some_and(|s| alert.serial > s)
    }
    pub(super) fn alert_close_where(
        &mut self,
        pred: impl Fn(&Self, &Open) -> bool,
        now: f64,
    ) -> bool {
        let keys: Vec<_> = self
            .alerts
            .iter()
            .rev()
            .filter(|a| pred(self, a))
            .map(|a| a.key)
            .collect();
        for &key in &keys {
            self.alert_close_key(key, now);
        }
        !keys.is_empty()
    }
    pub(in crate::presenter) fn alert_close_stack_after(
        &mut self,
        keep: Option<NodeKey>,
        stack: PopoverKind,
        now: f64,
    ) -> bool {
        // `keep` may be the shell's surface. A select it shows as a hint is
        // in the hint stack, so it closes after a hint that comes before it.
        let serial_of = |k: NodeKey| {
            (self.alerts.iter().find(|a| a.key == k).map(|a| a.serial)).or_else(|| {
                (self.shape_surface_meta())
                    .filter(|&(key, ..)| key == k)
                    .map(|(_, order, _)| order)
            })
        };
        let after = keep.and_then(serial_of).unwrap_or(0);
        let list = (self.hint_surface())
            .filter(|l| stack == PopoverKind::Hint && l.order > after)
            .map(|l| l.key);
        if let Some(key) = list {
            self.close_target(key, now);
        }
        let closed = self.alert_close_where(
            |p, a| a.serial > after && p.alert_stack(a) == Some(stack),
            now,
        );
        closed || list.is_some()
    }
    pub(in crate::presenter) fn alert_close_hints(
        &mut self,
        keep: Option<ViewId>,
        after: u32,
        now: f64,
    ) -> bool {
        let hold = keep
            .and_then(|id| {
                self.alerts
                    .iter()
                    .rev()
                    .find(|a| {
                        self.alert_stack(a) == Some(PopoverKind::Hint)
                            && self.open_holds_key(a.key, id)
                    })
                    .map(|a| a.serial)
            })
            .unwrap_or(0);
        let floor = after.max(hold);
        self.alert_close_where(
            |p, a| a.serial > floor && p.alert_stack(a) == Some(PopoverKind::Hint),
            now,
        )
    }
    /// Close the hints opened after `above` that depend on `owner`: shown
    /// from it or from inside it, or written inside it. A select shown as a
    /// hint is one of them.
    pub(in crate::presenter) fn alert_close_hints_of(
        &mut self,
        owner: NodeKey,
        above: u32,
        now: f64,
    ) {
        let owned =
            |p: &Self, key: NodeKey, hint_owner: Option<NodeKey>, invoker: Option<ViewId>| {
                hint_owner == Some(owner)
                    || (p.host.kernel().node_by_key(key))
                        .is_some_and(|n| p.open_holds_key(owner, n.id))
                    || invoker.is_some_and(|s| p.open_holds_key(owner, s))
            };
        let list = (self.hint_surface())
            .filter(|l| l.order > above && owned(self, l.key, l.owner, l.invoker))
            .map(|l| l.key);
        if let Some(key) = list {
            self.close_target(key, now);
        }
        self.alert_close_where(
            |p, a| {
                a.serial > above
                    && p.alert_stack(a) == Some(PopoverKind::Hint)
                    && owned(p, a.key, a.hint_owner, p.invoker_id(a))
            },
            now,
        );
    }
    /// HTML's light dismiss past the topmost clicked popover `target` (its
    /// "hide all popovers until"): past a hint, the hints after it and the
    /// `auto` popovers after the hint stack's owner; past an `auto` popover,
    /// every hint and the `auto` popovers after it; with none, every hint
    /// and every `auto` popover. Whether any closed.
    pub(in crate::presenter) fn alert_close_non_modal_popovers(&mut self, now: f64) {
        self.alert_close_where(|p, a| !a.modal && !p.manual_popover(a), now);
    }
    /// Light-dismiss open non-modal popovers for a press on a chrome bar,
    /// hosted field, or hosted module (`node`: the authored node pressed, so
    /// a button targeting an open popover or a hosted control inside one keeps
    /// its own popover open).
    pub(in crate::presenter) fn dismiss_popovers_for(
        &mut self,
        node: Option<ViewId>,
        now: f64,
    ) -> bool {
        if self.dismissible_alert().is_none_or(|a| a.modal) || !self.alert_light_dismiss() {
            return false;
        }
        let target = node.and_then(|id| self.popover_hit(id, false, 0, true));
        self.close_popovers_until(target, now)
    }
    pub(in crate::presenter) fn close_popovers_until(
        &mut self,
        target: Option<(NodeKey, PopoverKind)>,
        now: f64,
    ) -> bool {
        let (keep_hint, keep_auto) = match target {
            Some((key, PopoverKind::Hint)) => (Some(key), self.first_hint_owner()),
            Some((key, PopoverKind::Auto)) => (None, Some(key)),
            _ => (None, None),
        };
        let hints = self.alert_close_stack_after(keep_hint, PopoverKind::Hint, now);
        let autos = self.alert_close_stack_after(keep_auto, PopoverKind::Auto, now);
        hints || autos
    }
    /// Light dismiss for a press on a row of the open surface, the same for
    /// a pointer and the agent's tap. The topmost clicked popover is the
    /// surface itself: in the hint stack when it is a hint or a hint holds
    /// it or its invoker, else in the `auto` stack. A select shown in the
    /// `manual` state is in neither, so it is the newest open popover that
    /// holds the select. A modal surface keeps only the hints that hold it.
    /// Whether any closed.
    pub(in crate::presenter) fn surface_press_dismiss(&mut self, now: f64) -> bool {
        let Some((key, _, modal)) = self.shape_surface_meta() else {
            return false;
        };
        let Some((node, invoker)) = self.surface_node_invoker() else {
            return false;
        };
        if modal {
            let target = self.popover_hit(node, false, 0, false);
            return self.close_popovers_until(target, now);
        }
        let target = if self.manual_surface() {
            self.popover_hit(node, false, 0, false)
        } else {
            let hint = self.popover_ancestor(PopoverKind::Hint, node, invoker);
            Some(hint.map_or((key, PopoverKind::Auto), |k| (k, PopoverKind::Hint)))
        };
        self.close_popovers_until(target, now)
    }

    fn popover_target_at(
        &mut self,
        x: f32,
        y: f32,
        hit: Option<ViewId>,
    ) -> Option<(NodeKey, PopoverKind)> {
        hit.and_then(|id| self.popover_hit(id, false, 0, true))
            .or_else(|| {
                if hit.is_some_and(|id| self.in_popover(id)) {
                    return None;
                }
                let (_, what, _) = self.sheet_bar_target_at(x, y)?;
                let node = match what {
                    bars::What::Item(id) | bars::What::Tab(id) => id,
                    bars::What::Up => return None,
                };
                self.popover_hit(node, false, 0, true)
            })
    }

    /// Record pointer-down target for non-modal popover light dismiss so
    /// dismissal waits for a completed tap on pointer-up rather than firing on
    /// finger-down (which would break scrolling beneath the popover). Modal
    /// dialogs still block the inert page and handle `closedby="any"` on down.
    pub(in crate::presenter) fn alert_pointer_down(&mut self, x: f32, y: f32, now: f64) -> bool {
        self.top.popover_down = None;
        let Some(top) = self.dismissible_alert() else {
            return false;
        };
        let (top_key, top_modal) = (top.key, top.modal);
        let hit = self.hit(x, y);
        if top_modal {
            if hit.is_some_and(|id| self.open_holds_key(top_key, id)) {
                return false;
            }
            if self.alert_light_dismiss() {
                self.alert_close_request(now);
            }
            return true;
        }
        if self.alert_light_dismiss() {
            let target = self.popover_target_at(x, y, hit);
            self.top.popover_down = Some(PopoverDown {
                owner: self.pointer_kind,
                origin: (x, y),
                target,
            });
        }
        self.alert_inert() && !hit.is_some_and(|id| self.alert_holds(id))
    }

    /// Immediate single-point light dismiss for an atomic addressed agent tap.
    pub(in crate::presenter) fn alert_light_dismiss_at(&mut self, x: f32, y: f32, now: f64) {
        self.top.popover_down = None;
        if self.dismissible_alert().is_none_or(|a| a.modal) || !self.alert_light_dismiss() {
            return;
        }
        let hit = self.hit(x, y);
        let target = self.popover_target_at(x, y, hit);
        self.close_popovers_until(target, now);
    }

    fn popover_slop_crossed(
        &self,
        origin: (f32, f32),
        at: (f32, f32),
        slop: super::contact::crossing::Slop,
    ) -> bool {
        use super::contact::crossing::Slop;
        matches!(slop, Slop::ReaderUnowned | Slop::ReaderDisarm)
            || slop.at(origin, at, self.slop).is_some()
    }

    /// Disarm pending popover light dismiss once a direct touch/pen moves past
    /// touch slop so a scroll or drag never dismisses the popover on lift.
    pub(in crate::presenter) fn popover_move_check(
        &mut self,
        at: (f32, f32),
        slop: super::contact::crossing::Slop,
    ) {
        let Some(down) = self.top.popover_down else {
            return;
        };
        if down.owner != self.pointer_kind || down.owner == PointerKind::Mouse {
            return;
        }
        if self.popover_slop_crossed(down.origin, at, slop) {
            self.top.popover_down = None;
        }
    }

    pub(in crate::presenter) fn clear_popover_down(&mut self, owner: PointerKind) {
        if self.top.popover_down.is_some_and(|d| d.owner == owner) {
            self.top.popover_down = None;
        }
    }

    pub(in crate::presenter) fn popover_dragged(&self, x: f32, y: f32) -> bool {
        self.mouse_selection.moved
            || self
                .field_drag
                .as_ref()
                .is_some_and(|drag| drag.moved((x, y)))
            || self.range_drag_moved((x, y))
    }

    /// Complete non-modal popover light dismiss on `pointerup` when the contact
    /// finished as a tap (not cancelled or turned into a scroll/drag) and down
    /// and up agree on the topmost clicked popover (HTML's `sameTarget`).
    pub(in crate::presenter) fn alert_pointer_up(
        &mut self,
        x: f32,
        y: f32,
        now: f64,
        completed: bool,
        canvas: bool,
    ) {
        let Some(down) = self
            .top
            .popover_down
            .filter(|d| d.owner == self.pointer_kind)
        else {
            return;
        };
        self.top.popover_down = None;
        if !completed {
            return;
        }
        use super::contact::crossing::Slop;
        let slop = if canvas {
            Some(Slop::Local)
        } else if down.owner != PointerKind::Mouse {
            Some(if self.contact_is_direct() {
                self.reader.lifting_slop.unwrap_or(Slop::Local)
            } else {
                Slop::Local
            })
        } else {
            None
        };
        if slop.is_some_and(|slop| self.popover_slop_crossed(down.origin, (x, y), slop)) {
            return;
        }
        if self.dismissible_alert().is_none_or(|a| a.modal) || !self.alert_light_dismiss() {
            return;
        }
        let hit = self.hit(x, y);
        let up_target = self.popover_target_at(x, y, hit);
        if down.target == up_target {
            self.close_popovers_until(up_target, now);
        }
    }
}
