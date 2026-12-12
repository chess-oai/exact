use super::*;

impl Contact {
    pub(super) fn is_plain_tap(&self) -> bool {
        !self.group && self.hold.is_none() && !self.panning && !self.press_cancelled
    }

    pub(super) fn is_canvas(&self) -> bool {
        self.canvas.is_some()
    }
}

impl<D: DataSource> Presenter<D> {
    /// A press at its lift at (`x`, `y`): the control its feedback showed,
    /// the activation chosen at its down, or what it went down on. A finger
    /// or pen presses that while the lift is inside it and it still takes
    /// the pointer, though another node is in front there now, as UIKit and
    /// Android views track a touch; a retained mouse contact presses it only
    /// where the lift hits it again, as a click goes to what its down and up
    /// share.
    pub(in crate::presenter) fn press_lifted(
        &mut self,
        contact: Contact,
        x: f32,
        y: f32,
        now_ms: f64,
    ) -> Result<bool, String> {
        let sample = Some(((x, y), contact.press.1));
        if let Some(key) = contact.feedback.filter(|_| contact.press_activates) {
            let hit = contact
                .hit
                .and_then(|hit| self.host.kernel().node_by_key(hit).map(|n| n.id));
            let expanded = contact.activation.is_some_and(|target| {
                self.depth(target, key).is_some()
                    && self.touch_activation_contains(target, None, x, y)
            });
            if (self.feedback_contains(key, x, y) || expanded) && self.input_live(key) {
                if let Some(id) = self
                    .host
                    .kernel()
                    .node_by_key(key)
                    .filter(|n| {
                        // A hidden ancestor still hears a visible descendant's click.
                        self.holds_release(n.id)
                            || hit.is_some_and(|hit| {
                                self.holds_release(hit) && self.is_inside(hit, n.id)
                            })
                    })
                    .map(|n| n.id)
                {
                    // Focus is decided from what the finger touched, as
                    // `press_at` decides it: a `retainFocus` child counts.
                    let hit = hit.unwrap_or(id);
                    self.note_press_from(hit, contact.focus_before_down.unwrap_or(self.focus));
                    if contact.focus_before_down.is_none()
                        && !contact.focus_blocked
                        && !self.pointerdown_prevents_focus(hit)
                    {
                        self.focus_for_press(hit, (x, y), now_ms, self.contact_is_direct());
                    }
                    let link = self.target_link(hit, (x, y));
                    if self.link_listener(hit, id, link.as_ref())
                        || link.as_ref().is_some_and(|link| link.owner == id)
                            && self.top_invoker(id) == Some(id)
                    {
                        self.with_press(sample, |p| {
                            if !p.press_control_at(id, (x, y), now_ms, None, false) {
                                p.activate(id, now_ms);
                            }
                        });
                    }
                    if let Some(link) = link {
                        self.follow_press_link(hit, link, now_ms);
                    }
                }
            }
            Ok(false)
        } else if let Some(key) = contact.activation {
            if self.menu.is_none() {
                let at = self
                    .hit(x, y)
                    .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
                if self.touch_activation_contains(key, at, x, y) {
                    if let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) {
                        let f = contact.focus_before_down;
                        self.with_press(sample, |p| {
                            p.press_hit_after_down(id, (x, y), now_ms, f, PressTarget::Touched)
                        });
                    }
                }
            }
            Ok(false)
        } else {
            let at = self
                .hit(x, y)
                .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
            let touched = contact
                .hit
                .and_then(|hit| self.host.kernel().node_by_key(hit).map(|n| n.id));
            // A retained target is checked against its captured route when
            // pressed: `holds_release` refuses every node of a retained region.
            let held = contact.hit.filter(|&hit| {
                at == Some(hit)
                    || (self.contact_is_direct()
                        && (contact.retained.is_some()
                            || touched.is_some_and(|id| self.holds_release(id)))
                        && self.feedback_contains(hit, x, y))
            });
            if let Some(hit) = held {
                if let Some(retained) = &contact.retained {
                    if let Some(target) = &retained.press {
                        self.with_press(sample, |p| p.retained_press_target(target, now_ms));
                    }
                } else if self.menu.is_none() {
                    let f = contact.focus_before_down;
                    if at == Some(hit) {
                        self.with_press(sample, |p| p.press_at_after_down(x, y, now_ms, f));
                    } else if let Some(id) = touched {
                        self.with_press(sample, |p| {
                            p.press_hit_after_down(id, (x, y), now_ms, f, PressTarget::Touched)
                        });
                    }
                }
            }
            Ok(false)
        }
    }
}
