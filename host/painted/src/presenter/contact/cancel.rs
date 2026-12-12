//! Primary-contact and whole-stream pointer cancellation.
use super::*;

impl<D: DataSource> Presenter<D> {
    pub(super) fn end_contact(
        &mut self,
        held: &Hold,
        end: HoldEnd,
        now_ms: f64,
    ) -> Result<(), String> {
        match held.kind {
            HeldKind::Arrange(token) => self.end_arrange(token, None, now_ms).map(|_| ()),
            HeldKind::Transform { pair, .. } => self.end_transform_drag(pair, None, now_ms),
            HeldKind::Height { .. } => self.cancel_height_drag(held, end, now_ms),
            HeldKind::Swipe { .. } => self.end_swipe(held, end, now_ms),
        }
    }

    /// The device's pointer is gone (a lost device, a dropped report, a
    /// refused mapping, a window without the focus): its contact and every
    /// button, none of which is down any more.
    pub fn pointer_lost(&mut self, now_ms: f64) -> Result<(), String> {
        // A press a frame's guest holds ends too.
        #[cfg(target_os = "linux")]
        self.web_pointer_lost();
        self.pressed = 0;
        self.pointers.cancelled = 0;
        let result = self.pointer_abandoned(now_ms);
        self.pointers.clear_page_down(true);
        #[cfg(any(target_os = "android", test))]
        self.pointers.clear_pen();
        self.agent_contact = crate::agent::contact::AgentContact::None;
        result
    }

    /// Escape abandons the contact and what each button holds. The buttons
    /// stay down: their releases are still to come.
    pub fn pointer_abandoned(&mut self, now_ms: f64) -> Result<(), String> {
        self.cancel_aux(self.contact_canvas(), now_ms);
        self.pointers.cancelled |= self.pressed & super::super::pointer::POINTER_BUTTONS;
        self.pointer_cancel(now_ms)
    }

    /// End a mouse gesture whose button sample was lost while keeping any direct contact.
    pub fn mouse_buttons_lost(&mut self, now_ms: f64) -> Result<(), String> {
        use super::super::pointer::{DIRECT_BUTTONS, POINTER_BUTTONS};
        let owner = self
            .contact_owner()
            .or_else(|| self.stage_owner())
            .or(self.top.overlay.pressed)
            .or(self.brush.scrollbars.pressed)
            .or_else(|| self.painted_menu_owner())
            .or_else(|| self.pointer_held.map(|_| self.pointers.primary.0));
        let result = if owner.is_some_and(|kind| kind != PointerKind::Mouse) {
            self.cancel_aux(self.contact_canvas(), now_ms);
            if self.pointer_held.is_some() && self.pointers.primary.0 == PointerKind::Mouse {
                let at = self.pointers.primary_at;
                debug_assert!(at.is_some());
                self.pointer_lifted_by(at, None, now_ms)
                    .0
                    .map_or(Ok(()), Err)
            } else {
                self.pointer_buttons &= 1;
                Ok(())
            }
        } else {
            self.pointer_abandoned(now_ms)
        };
        self.buttons_released(POINTER_BUTTONS & !DIRECT_BUTTONS);
        result
    }

    /// Escape, wheel takeover, disconnection, or an invalidated binding sends
    /// pointercancel before a pan that began releases at rest. The
    /// button may still be down: its release is the shell's to say.
    pub fn pointer_cancel(&mut self, now_ms: f64) -> Result<(), String> {
        self.cancel_pointer_parts(now_ms, 0)
    }

    /// Cancel prior contacts and chrome except the `keep` bitmask (`1` stage, `2` overlay,
    /// `4` scrollbars, `8` pending popover light-dismiss), preserving the new press's
    /// uncancelled state.
    pub(in crate::presenter) fn cancel_before_chrome(
        &mut self,
        now_ms: f64,
        keep: u8,
    ) -> Result<(), String> {
        let bit = self.pointer_kind.press_bit();
        let result = self.cancel_pointer_parts(now_ms, keep);
        self.pointers.cancelled |= self.pressed & super::super::pointer::PRIMARY_BUTTONS & !bit;
        self.pointers.cancelled &= !bit;
        result
    }

    fn cancel_pointer_parts(&mut self, now_ms: f64, keep: u8) -> Result<(), String> {
        self.advance_overdue(now_ms);
        if keep & 8 == 0 {
            self.top.popover_down = None;
        }
        self.brush.ripples.input(now_ms);
        let stage = (keep & 1 == 0).then(|| self.stage_contact()).flatten();
        let mut chrome = 0u32;
        if let Some(c) = stage {
            chrome |= c.owner.press_bit();
        }
        if keep & 1 == 0 {
            self.stage_cancel(now_ms);
        }
        if keep & 2 == 0 {
            if let Some(owner) = self.top.overlay.pressed {
                chrome |= owner.press_bit();
            }
            if let Some(owner) = self.painted_menu_owner() {
                chrome |= owner.press_bit();
            }
            self.overlay_pointer_cancel();
        }
        self.field_drag = None;
        self.mouse_selection.release();
        self.end_range_drag();
        self.forget_range_drag();
        if keep & 4 == 0 {
            if let Some(owner) = self.brush.scrollbars.pressed {
                chrome |= owner.press_bit();
            }
            self.brush.scrollbars.drag = None;
            self.brush.scrollbars.pressed = None;
        }
        self.pointers.cancelled |= self.pressed & chrome;
        let at = self
            .contact
            .as_ref()
            .map(|c| c.position)
            .or_else(|| stage.map(|c| c.at))
            .or_else(|| self.agent_contact.position())
            .or(self.pointers.primary_at)
            .or(self.pointer)
            .unwrap_or((0., 0.));
        let mark = self.hatch_pointer_mark(crate::hatches::Phase::Cancel, at.0, at.1);
        let result = self.pointer_abandon(now_ms);
        self.cancel_ripple();
        self.refresh_feedback();
        if keep == 0 {
            self.settle_wheel_snaps();
        }
        self.hatch_pointer(mark, crate::hatches::Phase::Cancel, at.0, at.1);
        result
    }

    /// Retire a non-gesture press contact whose target left while a mounted
    /// ancestor still holds the pointer path (#2778): drop press/click/feedback
    /// on the removed leaf without cancelling `pointer_held` or secondary fingers.
    pub(super) fn retire_contact_only(&mut self, now_ms: f64) {
        let Some(contact) = self.contact.take() else {
            return;
        };
        self.brush.ripples.input(now_ms);
        if let Some(key) = contact.feedback {
            self.press_feedback(key, Edge::Cancel, now_ms);
            self.dirty = true;
        }
        if self.pointer_owner() != Some(contact.press.0) {
            self.pointers.cancelled |= self.pressed & contact.press.0.press_bit();
        }
        self.field_drag = None;
        self.mouse_selection.release();
        self.end_range_drag();
        self.forget_range_drag();
        self.set_collection_interaction(None);
        self.cancel_ripple();
        self.refresh_feedback();
    }

    /// Cancel the whole touch stream: secondary fingers and the primary contact.
    fn pointer_abandon(&mut self, now_ms: f64) -> Result<(), String> {
        #[cfg(any(target_os = "android", test))]
        self.cancel_fingers(now_ms);
        crate::presenter::pointer::cancel_all(self, now_ms, true);
        self.abandon_primary(now_ms)
    }

    /// Cancel only the primary contact (sending `pointercancel` before any
    /// `panrelease(0, 0)` or hold/group cancellation), preserving secondary fingers.
    pub(super) fn abandon_primary(&mut self, now_ms: f64) -> Result<(), String> {
        let owner = self
            .contact_owner()
            .or_else(|| self.pointer_held.as_ref().map(|_| self.pointers.primary.0))
            .unwrap_or(self.pointer_kind);
        self.pointers.cancelled |= self.pressed & owner.press_bit();
        let contact = if self.contact.is_some() {
            self.pointer_sample(0., 0., now_ms)?;
            self.contact.take()
        } else {
            None
        };
        let at = contact
            .as_ref()
            .map(|contact| contact.position)
            .or_else(|| self.agent_contact.position());
        let mut result = self
            .defer_role_recovery(|p| p.pointer_lifted_by(at, None, now_ms))
            .0
            .map_or(Ok(()), Err);
        let Some(contact) = contact else {
            return result;
        };
        if let Some(canvas) = contact.canvas {
            let (x, y) = contact.position;
            self.cancel_canvas(canvas, x, y, now_ms);
        }
        if let Some(key) = contact.feedback {
            self.press_feedback(key, Edge::Cancel, now_ms);
            self.dirty = true;
        }
        let ended = contact.hold.as_ref().map_or(Ok(()), |held| {
            self.end_contact(held, HoldEnd::Cancel, now_ms)
        });
        result = result.and(ended);
        if contact.group {
            result = result.and(self.end_group(false, now_ms).map(|_| ()));
        }
        if let (true, Some(Candidate::Pan(key))) = (contact.panning, contact.candidate) {
            if let Some(error) = self.release_pan(key, (0., 0.), now_ms) {
                result = result.and(Err(error));
            }
        }
        if !contact.group
            && !contact
                .hold
                .as_ref()
                .is_some_and(|h| matches!(h.kind, HeldKind::Arrange(_)))
        {
            self.set_collection_interaction(None);
        }
        if self.host.end_drag_layers() {
            self.dirty = true;
        }
        result
    }
}
