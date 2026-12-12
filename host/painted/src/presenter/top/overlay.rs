//! Desktop top-layer surfaces share the page's renderer and input dispatch.
use super::*;

struct PaintedMenuPress {
    owner: PointerKind,
    origin: (f32, f32),
    direct: bool,
    moved: bool,
    absorb: bool,
}

impl PaintedMenuPress {
    fn check_slop(&mut self, x: f32, y: f32, slop: f64) {
        if self.direct && !self.moved {
            let dx = f64::from(x) - f64::from(self.origin.0);
            let dy = f64::from(y) - f64::from(self.origin.1);
            let dist = dx.abs().max(dy.abs());
            if !dist.is_finite() || dist > slop {
                self.moved = true;
            }
        }
    }
}

#[derive(Default)]
pub(in crate::presenter) struct State {
    pub enabled: bool,
    pub(in crate::presenter) pressed: Option<PointerKind>,
    painted_menu: Option<PaintedMenuPress>,
    painted_menu_aux: u32,
    select_back_held: bool,
    keyboard: bool,
    pixels: Option<((u32, u32, u32), Arc<Pixmap>)>,
    shadow: Option<crate::paint::DialogShadow>,
}

impl<D: DataSource> Presenter<D> {
    pub(in crate::presenter) fn overlay_input(&mut self, keyboard: bool) {
        if !cfg!(target_os = "windows")
            || !self.top.overlay.enabled
            || self.top.overlay.keyboard == keyboard
        {
            return;
        }
        self.top.overlay.keyboard = keyboard;
        if let Some(open) = self
            .top
            .open
            .as_mut()
            .filter(|o| o.kind == SurfaceKind::Alert)
        {
            open.revision += 1;
            self.dirty = true;
            self.executor.notify();
        }
    }

    pub(in crate::presenter) fn overlay_pointer_cancel(&mut self) {
        self.top.overlay.pressed = None;
        self.top.overlay.painted_menu = None;
        self.top.overlay.painted_menu_aux = 0;
        self.top.overlay.select_back_held = false;
        if !self.top.overlay.enabled {
            return;
        }
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        let pressed = open.pressed.take().is_some();
        let hovered = open.hovered.take().is_some();
        let scrollbar = open.layout.cancel_menu_pointer();
        if pressed || hovered || scrollbar {
            open.revision += 1;
            self.dirty = true;
            self.executor.notify();
        }
    }

    pub(in crate::presenter) fn clear_painted_menu_pointer(&mut self) {
        self.top.overlay.painted_menu = None;
    }

    pub(crate) fn clear_painted_menu_aux(&mut self) {
        self.top.overlay.painted_menu_aux = 0;
    }

    /// Absorb non-back auxiliary mouse buttons while a neutral painted select
    /// list is open (or still shown in the last acknowledged display frame at
    /// `(x, y)`), unless the press hits a hint above the list.
    pub(crate) fn painted_menu_aux(&mut self, bit: u32, down: bool, x: f32, y: f32) -> bool {
        if !down {
            let held = self.top.overlay.painted_menu_aux & bit != 0;
            self.top.overlay.painted_menu_aux &= !bit;
            return held;
        }
        if self.top.overlay.enabled {
            return false;
        }
        let in_rect = |r: Rect4| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3;
        let cover = if self.live_painted_menu().is_some() {
            let in_menu = self.shown_painted_menu().is_some_and(|m| in_rect(m.rect));
            let min_serial = if in_menu { self.top.menu_serial } else { 0 };
            !self.hint_over_surface(x, y, min_serial, !in_menu)
        } else {
            self.stale_painted_menu().is_some_and(|m| {
                self.point_in_viewport(x, y)
                    && in_rect(m.rect)
                    && self.box_above(m.serial, x, y).is_none()
            })
        };
        if cover {
            self.top.overlay.painted_menu_aux |= bit;
            true
        } else {
            false
        }
    }

    pub(crate) fn overlay_pointer_held(&self) -> bool {
        self.top.overlay.pressed.is_some() || self.top.overlay.painted_menu.is_some()
    }

    pub(in crate::presenter) fn painted_menu_owner(&self) -> Option<PointerKind> {
        self.top.overlay.painted_menu.as_ref().map(|p| p.owner)
    }

    fn take_overlay_press(&mut self) -> bool {
        let k = self.pointer_kind;
        self.top.overlay.pressed.take_if(|p| *p == k).is_some()
    }

    pub(crate) fn select_mouse_back(&mut self, down: bool, now: f64) -> bool {
        if down && self.live_select_list_owner().is_some() {
            self.top.overlay.select_back_held = true;
            return true;
        }
        if !down && std::mem::take(&mut self.top.overlay.select_back_held) {
            self.dismiss_select_or_hint(now);
            return true;
        }
        false
    }

    pub(in crate::presenter) fn overlay_wheel(&mut self, x: f32, y: f32, delta: f32) -> bool {
        if !self.top.overlay.enabled {
            return false;
        }
        let Some(open) = self.top.open.as_ref() else {
            return false;
        };
        let [left, top, width, height] = open.frame.map(|v| v as f32 / open.scale);
        let inside = x >= left && y >= top && x < left + width && y < top + height;
        let (order, modal, detached) = (open.order, open.modal, open.detached);
        let content = !detached && open.layout.content_contains(x - left, y - top);
        // The page beside a manual select, and a box above the surface, take their own wheel.
        let page = if self.manual_surface() {
            self.manual_surface_inert() || !inside || self.alert_at_above(x, y, order)
        } else {
            let min_serial = if inside { order } else { 0 };
            !modal && !detached && self.hint_over_surface(x, y, min_serial, false)
        };
        if page {
            return false;
        }
        if content {
            self.overlay_scroll(delta);
        }
        true
    }

    pub(in crate::presenter) fn overlay_scroll(&mut self, delta: f32) -> bool {
        if !self.top.overlay.enabled || self.top.open.is_none() {
            return false;
        }
        self.scroll_surface_by(delta);
        true
    }

    pub(in crate::presenter) fn scroll_surface_by(&mut self, delta: f32) -> bool {
        let Some(open) = self.top.open.as_mut() else {
            return false;
        };
        if !open.layout.scroll_content(delta) {
            return false;
        }
        open.hovered = None;
        open.pressed = None;
        open.revision += 1;
        self.dirty = true;
        self.executor.notify();
        true
    }

    pub(in crate::presenter) fn overlay_scroll_key(&mut self, name: &str) -> bool {
        if !self.top.overlay.enabled {
            return false;
        }
        let Some(open) = self
            .top
            .open
            .as_ref()
            .filter(|o| o.kind == SurfaceKind::Alert)
        else {
            return false;
        };
        let delta = match name {
            "PageDown" => open.layout.size.1 / 2.,
            "PageUp" => -open.layout.size.1 / 2.,
            "Home" => -f32::MAX,
            "End" => f32::MAX,
            _ => return false,
        };
        self.overlay_scroll(delta)
    }

    /// Present menus and confirmations over the page in the desktop window.
    pub fn serve_overlays(&mut self) {
        self.top.overlay.enabled = true;
        self.host.top_layer(true);
    }

    pub(in crate::presenter) fn prepare_overlay(&mut self) {
        if !self.top.overlay.enabled {
            return;
        }
        // A status item's menu is painted into its own window (`status.rs`).
        let Some(open) = self.top.open.as_ref().filter(|open| !open.detached) else {
            self.top.overlay.pixels = None;
            self.top.overlay.shadow = None;
            self.brush.set_top_surface(None);
            return;
        };
        let stamp = (open.serial, open.revision, self.brush.scale.to_bits());
        if self.top.overlay.pixels.as_ref().map(|p| p.0) != Some(stamp) {
            let mut raster = Raster::new();
            raster.page([0; 4]);
            raster.begin(open.layout.size.0, open.layout.size.1, self.brush.scale);
            let feedback = look::Feedback {
                pressed: open.pressed.map(|p| p.0),
                focused: open.focused.filter(|_| {
                    !cfg!(target_os = "windows")
                        || open.kind != SurfaceKind::Alert
                        || self.top.overlay.keyboard
                }),
                hovered: open.hovered,
                ripple: None,
            };
            open.layout
                .paint(&mut raster, &mut self.text.borrow_mut(), feedback);
            match raster.finish() {
                Ok(pixels) => self.top.overlay.pixels = Some((stamp, Arc::new(pixels))),
                Err(error) => {
                    self.host.log(error);
                    return;
                }
            }
        }
        let [x, y, w, h] = open.frame.map(|v| v as f32 / open.scale);
        // A forced palette's scrim stays, as in the page's (`alert.rs`).
        let scrim = match open.inputs.contrast {
            Some(p) => [p.window[0], p.window[1], p.window[2], 204],
            None => self
                .backdrop(open.node, open.inputs.dark)
                .unwrap_or([0, 0, 0, 80]),
        };
        let filter = self.backdrop_filter(open.node);
        let manual = self.manual_surface();
        let shadow = &mut self.top.overlay.shadow;
        if cfg!(target_os = "windows")
            && open.kind == SurfaceKind::Alert
            && open.inputs.contrast.is_none()
        {
            if !shadow
                .as_ref()
                .is_some_and(|s| s.matches((w, h), self.brush.scale, open.inputs.dark))
            {
                *shadow =
                    crate::paint::DialogShadow::new((w, h), self.brush.scale, open.inputs.dark);
            }
        } else {
            *shadow = None;
        }
        self.brush.set_top_surface(Some(crate::paint::TopSurface {
            order: open.order,
            manual,
            rect: (x, y, w, h),
            pixels: self.top.overlay.pixels.as_ref().unwrap().1.clone(),
            modal: open.kind == SurfaceKind::Alert,
            scrim,
            filter,
            shadow: shadow
                .as_ref()
                .map(|s| (s.pixels.clone(), s.rect((x, y, w, h)))),
        }));
    }

    /// Capture the whole click, including the release after an outside
    /// dismissal. The page's whole window is outside a status item's menu.
    pub(crate) fn overlay_at(
        &mut self,
        phase: i32,
        (x, y): (f32, f32),
        c: Option<Click>,
        now: f64,
    ) -> bool {
        if !self.top.overlay.enabled {
            // A painted select list can extend beyond its dialog or popover's hit area.
            return match phase {
                0 => {
                    let open = self.live_painted_menu();
                    if let Some(select) = open {
                        let in_menu = self.shown_painted_menu().is_some_and(|m| {
                            let (mx, my, mw, mh) = m.rect;
                            x >= mx && y >= my && x < mx + mw && y < my + mh
                        });
                        let min_serial = if in_menu { self.top.menu_serial } else { 0 };
                        let hit = (!in_menu || self.alert_above_surface())
                            .then(|| self.hint_hit_at(x, y))
                            .flatten();
                        if self.press_hint_surface(hit, min_serial, !in_menu, now) {
                            return false;
                        }
                        if in_menu {
                            self.alert_close_hints(Some(select), 0, now);
                        }
                        self.top.overlay.painted_menu =
                            self.point_in_viewport(x, y).then_some(PaintedMenuPress {
                                owner: self.pointer_kind,
                                origin: (x, y),
                                direct: self.contact_is_direct(),
                                moved: false,
                                absorb: false,
                            });
                        return true;
                    }
                    self.top.overlay.painted_menu = None;
                    // While the last acknowledged display frame still shows a retired
                    // painted menu, absorb presses inside its rectangle without choosing.
                    if let Some(stale) = self.stale_painted_menu().filter(|m| {
                        self.point_in_viewport(x, y)
                            && x >= m.rect.0
                            && y >= m.rect.1
                            && x < m.rect.0 + m.rect.2
                            && y < m.rect.1 + m.rect.3
                    }) {
                        if self.box_above(stale.serial, x, y).is_some() {
                            return false;
                        }
                        self.top.overlay.painted_menu = Some(PaintedMenuPress {
                            owner: self.pointer_kind,
                            origin: (x, y),
                            direct: self.contact_is_direct(),
                            moved: false,
                            absorb: true,
                        });
                        return true;
                    }
                    false
                }
                2 => {
                    let Some(press) = self
                        .top
                        .overlay
                        .painted_menu
                        .as_mut()
                        .filter(|p| p.owner == self.pointer_kind)
                    else {
                        return false;
                    };
                    press.check_slop(x, y, self.slop);
                    true
                }
                1 => {
                    let k = self.pointer_kind;
                    let Some(mut press) = self.top.overlay.painted_menu.take_if(|p| p.owner == k)
                    else {
                        return false;
                    };
                    press.check_slop(x, y, self.slop);
                    if press.absorb || press.moved || !self.point_in_viewport(x, y) {
                        return true;
                    }
                    let choice = self.menu_choice_at(x, y);
                    self.menu_press(choice);
                    true
                }
                _ => self.top.overlay.painted_menu.is_some(),
            };
        }
        if self.top.open.as_ref().is_some_and(|open| open.detached) {
            if phase == 0 {
                return self.top_takes_pointer(x, y, false, now);
            }
            return !self.page_pointer_captured();
        }
        self.menu_pointer(phase, (x, y), c, now)
    }

    /// Whether the page holds the pointer that is down: a contact, a press
    /// on a node, or a scrollbar's track or thumb. Its moves and its lift
    /// are the page's until it lets go, over a surface too.
    fn page_pointer_captured(&self) -> bool {
        self.contact.is_some()
            || self.pointer_held.is_some()
            || self.brush.scrollbars.pressed.is_some()
            || self.brush.scrollbars.drag.is_some()
    }

    /// A pointer at (`x`, `y`) in the space the open surface's frame is in.
    pub(super) fn menu_pointer(
        &mut self,
        phase: i32,
        at: (f32, f32),
        c: Option<Click>,
        now: f64,
    ) -> bool {
        if phase == 0 {
            self.overlay_input(false);
        }
        self.sync_surface();
        let Some(open) = self.top.open.as_ref() else {
            return phase == 1 && self.take_overlay_press();
        };
        if phase != 0
            && self
                .top
                .overlay
                .pressed
                .is_some_and(|p| p != self.pointer_kind)
        {
            return true;
        }
        let [left, top, width, height] = open.frame.map(|v| v as f32 / open.scale);
        let (vx, vy) = at;
        let (x, y) = (vx - left, vy - top);
        let inside = x >= 0. && y >= 0. && x < width && y < height;
        let (before, detached, modal, order, manual) = (
            (open.serial, open.revision),
            open.detached,
            open.modal,
            open.order,
            self.manual_surface(),
        );
        let min_serial = if inside { order } else { 0 };
        let over_alert = !detached
            && if manual {
                self.manual_surface_inert() || self.alert_at_above(vx, vy, min_serial)
            } else {
                !modal
                    && (!inside || self.alert_above_surface())
                    && self.hint_over_surface(vx, vy, min_serial, !inside)
            };
        let open = self.top.open.as_mut().unwrap();
        let (scrollbar, changed) = if over_alert && self.top.overlay.pressed.is_none() {
            (false, false)
        } else {
            open.layout.menu_pointer(phase, x, y)
        };
        if changed {
            open.revision += 1;
            self.dirty = true;
        }
        if scrollbar {
            open.hovered = None;
            open.pressed = None;
            if phase == 0 {
                self.top.overlay.pressed = Some(self.pointer_kind);
            } else if phase == 1 {
                self.take_overlay_press();
            }
            return true;
        }
        let at = (inside && !over_alert)
            .then(|| open.layout.target_at(x, y))
            .flatten()
            .filter(|i| open.layout.targets[*i].enabled);
        let open = self.top.open.as_mut().unwrap();
        if open.hovered != at {
            open.hovered = at;
            open.revision += 1;
            self.dirty = true;
        }
        match phase {
            0 if inside && !over_alert => {
                self.surface_touch(0, (x, y), c, now);
                self.top.overlay.pressed = self.top.open.is_some().then_some(self.pointer_kind);
            }
            0 => {
                let taken = if detached {
                    self.dismiss_shape_surface(now);
                    true
                } else {
                    self.top_takes_pointer(vx, vy, inside, now)
                };
                self.top.overlay.pressed =
                    (taken && self.top.open.is_none()).then_some(self.pointer_kind);
                return taken;
            }
            1 if self.take_overlay_press() => self.surface_touch(1, (x, y), None, now),
            1 if manual || self.page_pointer_captured() => return false,
            2 if self.top.overlay.pressed == Some(self.pointer_kind) => {
                self.surface_touch(2, (x, y), None, now)
            }
            2 if over_alert || self.page_pointer_captured() || manual && !inside => return false,
            2 => {
                let open = self.top.open.as_mut().unwrap();
                if open.kind != SurfaceKind::Alert && open.focused != at {
                    open.focused = at;
                    open.revision += 1;
                }
            }
            _ => {}
        }
        if self.top.open.as_ref().map(|o| (o.serial, o.revision)) != Some(before) {
            self.dirty = true;
        }
        true
    }
}
