//! Input delivered by a platform's top-layer window.
use super::*;

impl<D: DataSource> Presenter<D> {
    /// Whether a press is down in the window of the surface that is open.
    pub(in crate::presenter) fn surface_pressed(&self) -> bool {
        let open = self.top.open.as_ref().map(|open| open.serial);
        self.surface_press.is_some() && self.surface_press == open
    }

    /// What the shell says happened in the window of surface `serial`
    /// ([`event`]): a touch at (`x`, `y`) of the surface, in points from
    /// its top left, with Android's `MotionEvent` tool type; a key; a
    /// dismissal; a refusal. What it says of a surface that is no longer the
    /// one open is dropped.
    pub fn surface_tool(&mut self, serial: u32, what: i32, at: (f32, f32), tool: i32, now_ms: f64) {
        self.advance_overdue(now_ms);
        self.defer_role_recovery(|p| p.surface_tool_inner(serial, what, at, tool, now_ms));
    }

    fn surface_tool_inner(
        &mut self,
        serial: u32,
        what: i32,
        (x, y): (f32, f32),
        tool: i32,
        now_ms: f64,
    ) {
        // A press in the surface's own window reaches no `pointer_down`. Its
        // lift, its cancel or the window's end ends it; a key does not.
        match what {
            0 => self.surface_press = Some(serial),
            1 | 3 | event::DISMISSED | event::REFUSED if self.surface_press == Some(serial) => {
                self.surface_press = None
            }
            _ => {}
        }
        if self.top.open.as_ref().map(|open| open.serial) != Some(serial) {
            return;
        }
        let key = match what {
            event::ENTER => Some("Enter"),
            event::SPACE => Some(" "),
            event::TAB | event::TAB_BACK => Some("Tab"),
            event::UP => Some("ArrowUp"),
            event::DOWN => Some("ArrowDown"),
            event::LEFT => Some("ArrowLeft"),
            event::RIGHT => Some("ArrowRight"),
            event::ESCAPE => Some("Escape"),
            _ => None,
        };
        // Record the input's modality before delivering it, as the page's
        // input does: the focus restored when the surface closes follows it.
        if let Some(key) = key {
            self.key_shows_ring(key);
        }
        match what {
            0 => {
                self.touched();
                if pointer::tool_device(tool) != Some(PointerKind::Mouse) {
                    self.clear_surface_hover(serial);
                }
            }
            2 if self.brush.winui_focus => self.brush.pointer_modality = true,
            _ => {}
        }
        match what {
            0..=3 => self.surface_touch(what, (x, y), Some((1, pointer::tool_label(tool))), now_ms),
            event::DISMISSED => {
                let open = self.top.open.as_ref().unwrap();
                let (node, modal, order) = (open.node, open.modal, open.order);
                // The shell's window is already gone. HTML permits ignoring
                // cancelation when the UA cannot honor it; cancel still fires.
                if modal {
                    self.dialog_close_prevented(node, now_ms);
                }
                if self.top.open.as_ref().is_some_and(|o| o.serial == serial) {
                    self.close_surface(now_ms);
                    if !modal {
                        self.alert_close_hints(Some(node), order, now_ms);
                    }
                }
            }
            event::OUTSIDE => {
                if self.modal_surface_open() && self.alert_above_surface() {
                    self.close_popovers_until(None, now_ms);
                } else if self.surface_outside() {
                    self.dismiss_shape_surface(now_ms);
                }
            }
            event::REFUSED => {
                self.host.log(format!(
                    "the top layer's surface {serial} was refused: the shell could not make its window"
                ));
                self.close_surface(now_ms);
            }
            event::ENTER | event::SPACE | event::ESCAPE => {
                let surface = if what == event::ESCAPE {
                    "Escape"
                } else {
                    "Enter"
                };
                // A key the surface leaves (beside a manual select, or for
                // a control focused in a hint above it) takes the page's
                // path, as from the page's window: Escape closes the newest
                // open box, and Enter or Space activates the focus.
                if !self.surface_key(surface, now_ms) {
                    self.key_down(key.unwrap_or(surface), now_ms);
                }
            }
            // What the surface leaves goes the page's way, the window's
            // Shift with it.
            event::TAB | event::TAB_BACK | event::UP | event::DOWN | event::LEFT | event::RIGHT
                if self.surface_leaves_keys() =>
            {
                let held = exact_runner::KeyModifiers {
                    shift: what == event::TAB_BACK,
                    ..Default::default()
                };
                let name = key.unwrap_or_default();
                self.with_pointer_modifiers(held, |p| p.key_down(name, now_ms));
            }
            event::TAB | event::DOWN => self.surface_step(false),
            event::TAB_BACK | event::UP => self.surface_step(true),
            event::LEFT | event::RIGHT => self.surface_horizontal(what == event::LEFT, now_ms),
            _ => {}
        }
    }
    /// A mouse or pen above the screen hovering the window of surface `serial`,
    /// at (`x`, `y`) points from the surface's top left, or leaving it (`None`).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn surface_hover(
        &mut self,
        serial: u32,
        kind: PointerKind,
        at: Option<(f32, f32)>,
        now_ms: f64,
    ) -> Result<(), String> {
        debug_assert_ne!(kind, PointerKind::Touch, "a finger hovers nothing");
        self.advance_overdue(now_ms);
        if self.top.open.as_ref().map(|o| o.serial) != Some(serial) {
            return Ok(());
        }
        let held = self.held_down() || self.surface_pressed();
        if !held {
            self.pointer_kind = kind;
            self.pointers.pen_above = kind == PointerKind::Pen && at.is_some();
        }
        let Some((x, y)) = at else {
            self.clear_surface_hover(serial);
            self.hover_point = None;
            let error = self.hover_node_within(None, None, now_ms);
            self.refresh_feedback();
            return error.map_or(Ok(()), Err);
        };
        if held {
            return Ok(());
        }
        self.sync_surface();
        let Some(open) = self.top.open.as_mut().filter(|o| o.serial == serial) else {
            return Ok(());
        };
        let (w, h) = open.layout.size;
        let inside = x >= 0.0 && y >= 0.0 && x < w && y < h;
        let raw = inside.then(|| open.layout.target_at(x, y)).flatten();
        let enabled = raw.filter(|i| open.layout.targets[*i].enabled);
        let root = open.node;
        let hit = inside.then(|| raw.map(|i| open.layout.targets[i].node).unwrap_or(root));
        if open.hovered != enabled {
            open.hovered = enabled;
            open.revision += 1;
            self.executor.notify();
        }
        self.hover_point = None;
        let error = self.hover_node_within(hit, Some(root), now_ms);
        self.refresh_feedback();
        error.map_or(Ok(()), Err)
    }

    /// Clear the visual hover state on surface `serial` if it is currently open.
    pub(crate) fn clear_surface_hover(&mut self, serial: u32) {
        if let Some(open) = self.top.open.as_mut().filter(|o| o.serial == serial) {
            if open.hovered.take().is_some() {
                open.revision += 1;
                self.executor.notify();
            }
        }
    }

    /// CSS `cursor` at (`x`, `y`) points inside surface `serial`, or `Auto` if closed or outside.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn surface_cursor(&self, serial: u32, (x, y): (f32, f32)) -> exact_kernel::Cursor {
        let Some(open) = self.top.open.as_ref().filter(|o| o.serial == serial) else {
            return exact_kernel::Cursor::Auto;
        };
        let (w, h) = open.layout.size;
        if x < 0.0 || y < 0.0 || x >= w || y >= h {
            return exact_kernel::Cursor::Auto;
        }
        let node = open
            .layout
            .target_at(x, y)
            .map(|i| open.layout.targets[i].node)
            .unwrap_or(open.node);
        self.host
            .kernel()
            .node(node)
            .map_or(exact_kernel::Cursor::Auto, |n| {
                n.computed_style(exact_kernel::StyleMask::INHERITED).cursor
            })
    }

    /// Enter a menu surface that a key opened, as HTML's popover focusing
    /// steps do: at its `autofocus` row where a key can land on one, else at
    /// its first row ([`Self::surface_edge`]). A select's list is entered at
    /// its first enabled option. Whether it went to the first.
    pub(super) fn surface_enter(&mut self) -> bool {
        let kernel = self.host.kernel();
        let autofocus = (self.top.open.as_ref())
            .filter(|open| open.kind == SurfaceKind::Menu && self.select_surface().is_none())
            .and_then(|open| {
                (open.layout.targets.iter()).find(|row| {
                    key_lands(kernel, row, false)
                        && kernel
                            .node(row.node)
                            .and_then(|n| n.props.bool(PropId::Autofocus))
                            == Some(true)
                })
            })
            .map(|row| row.node);
        if let Some(row) = autofocus {
            self.surface_focus(row, true);
            return false;
        }
        self.surface_edge(false);
        true
    }

    /// Move focus to the first or last row of an open menu surface that a
    /// key can land on ([`key_lands`]).
    pub(super) fn surface_edge(&mut self, last: bool) {
        let kernel = self.host.kernel();
        let select = self.select_surface().is_some();
        let Some(open) = self
            .top
            .open
            .as_ref()
            .filter(|o| o.kind == SurfaceKind::Menu)
        else {
            return;
        };
        let targets = &open.layout.targets;
        let eligible = |row: &Target| key_lands(kernel, row, select);
        let next = if last {
            targets.iter().rposition(eligible)
        } else {
            targets.iter().position(eligible)
        };
        if let Some(row) = next.map(|i| targets[i].node) {
            self.surface_focus(row, true);
            return;
        }
        if let Some(open) = self.top.open.as_mut().filter(|o| o.focused.is_some()) {
            open.focused = None;
            open.revision += 1;
            self.executor.notify();
        }
    }

    /// Whether a surface's ripple owes a frame: it moves, or is to be taken away.
    pub(in crate::presenter) fn surface_ripple_moving(&self) -> bool {
        let (now, still) = self.surface_clock();
        (self.top.open.as_ref())
            .and_then(|open| open.ripple)
            .is_some_and(|(_, r)| r.moving(now, still) || r.gone(now, still))
    }

    /// The agent's clock: a surface's held ripple is at rest, a released one gone.
    pub(in crate::presenter) fn land_surface_ripple(&mut self) {
        let now = self.host.now();
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        if let Some((_, ripple)) = &mut open.ripple {
            if !ripple.land(now) {
                open.ripple = None;
            }
            open.revision += 1;
        }
    }

    /// A touch in the surface: a row ripples while a finger holds it, and
    /// chosen when the finger lifts in it. A finger that leaves its row
    /// lets go of it. In a menu taller than its window, a finger that moves
    /// past the touch slop scrolls the rows instead, and chooses none.
    pub(super) fn surface_touch(
        &mut self,
        action: i32,
        (x, y): (f32, f32),
        c: Option<Click>,
        now_ms: f64,
    ) {
        // A manual select a modal box makes inert takes a touch as cancelled:
        // it chooses nothing, whenever the box opened.
        let action = if self.manual_surface_inert() {
            3
        } else {
            action
        };
        // Material's surfaces ripple; WinUI's do not.
        let ripples = !self.top.overlay.enabled;
        let now = now_ms.max(self.host.now());
        let mut pre_hit = None;
        if action == 0 {
            if let Some(open) = self.top.open.as_ref() {
                let serial = open.serial;
                let hit = open
                    .layout
                    .target_at(x, y)
                    .filter(|i| open.layout.targets[*i].enabled)
                    .map(|i| {
                        let node = open.layout.targets[i].node;
                        (node, self.host.kernel().node(node).map(|n| n.key))
                    });
                if self.surface_press_dismiss(now) {
                    self.sync_surface();
                    pre_hit = Some((serial, hit));
                }
            }
        }
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        let at = if let Some((serial, hit)) = pre_hit {
            if open.serial != serial {
                return;
            }
            let live_at = open
                .layout
                .target_at(x, y)
                .filter(|i| open.layout.targets[*i].enabled);
            match (hit, live_at) {
                (Some((node, key)), Some(i)) => {
                    let live_id = match key {
                        Some(k) => self.host.kernel().node_by_key(k).map(|n| n.id),
                        None => Some(node),
                    };
                    (live_id == Some(open.layout.targets[i].node)).then_some(i)
                }
                _ => None,
            }
        } else {
            open.layout
                .target_at(x, y)
                .filter(|i| open.layout.targets[*i].enabled)
        };
        let before = open.pressed.map(|p| p.0);
        let mut chosen = None;
        let mut scrolled = false;
        match action {
            0 => {
                open.pressed = at.map(|i| (i, c.unwrap_or((1, ""))));
                open.drag = open.layout.menu_scroll().map(|_| (y, y, false));
                if let Some(index) = at.filter(|_| ripples) {
                    let point = open.layout.targets[index].held_at(x, y);
                    open.ripple = Some((index, Ripple::new(Some(point), now)));
                    open.rippled = None;
                }
            }
            2 if open.drag.is_some() => {
                let (start, last, moving) = open.drag.unwrap();
                // Android's touch slop (`ViewConfiguration`), 8 dp.
                let moving = moving || (y - start).abs() > 8.0;
                if moving {
                    open.pressed = None;
                    scrolled = open.layout.scroll_content(last - y);
                }
                open.drag = Some((start, if moving { y } else { last }, moving));
            }
            2 if before != at => open.pressed = None,
            2 => {}
            1 => {
                chosen = open
                    .pressed
                    .take()
                    .filter(|p| Some(p.0) == at)
                    .map(|(i, p)| (i, c.unwrap_or(p)));
                open.drag = None;
            }
            _ => {
                open.pressed = None;
                open.drag = None;
            }
        }
        if before.is_some() && open.pressed.is_none() {
            // A finger that scrolled the rows, or was taken, pressed none.
            let cancelled = scrolled || action == 3;
            if let Some((_, ripple)) = &mut open.ripple {
                if !ripple.release(now, cancelled) {
                    open.ripple = None;
                }
            }
        }
        if open.pressed.map(|p| p.0) != before || scrolled {
            open.revision += 1;
            self.executor.notify();
        }
        if let Some((index, click)) = chosen {
            let pressed = self.surface_client((x, y)).map(|pt| (pt, click));
            self.choose(index, now_ms, pressed);
        }
    }

    pub(in crate::presenter) fn top_takes_pointer(
        &mut self,
        x: f32,
        y: f32,
        inside: bool,
        now_ms: f64,
    ) -> bool {
        let Some((order, modal)) = self.top.open.as_ref().map(|o| (o.order, o.modal)) else {
            return false;
        };
        if self.manual_surface() {
            return false;
        }
        let outside = self.surface_outside();
        if !modal {
            let min_serial = if inside { order } else { 0 };
            let hit = self.hint_hit_at(x, y);
            if self.press_hint_surface(hit, min_serial, !inside, now_ms) {
                return false;
            }
        }
        if modal && self.alert_above_surface() {
            self.close_popovers_until(None, now_ms);
        } else if outside {
            self.dismiss_shape_surface(now_ms);
            self.alert_close_hints(None, 0, now_ms);
        }
        true
    }

    /// Whether the surface a desktop paints over the page covers the point
    /// the agent's tap aims at: `aim`, in the viewport, where the tap names
    /// one, else in `id`'s box as `addressed_tap.rs` aims.
    fn surface_covers(&mut self, id: ViewId, aim: Option<(f32, f32)>) -> bool {
        let Some(open) =
            (self.top.open.as_ref()).filter(|o| self.top.overlay.enabled && !o.detached)
        else {
            return false;
        };
        let [width, height] = [open.frame[2], open.frame[3]].map(|v| v as f32 / open.scale);
        let Some((left, top)) = self.surface_client((0., 0.)) else {
            return false;
        };
        let aim = aim.or_else(|| {
            let b = self.box_of(id)?;
            Some(crate::paint::tap_point(self.host.kernel(), &b).unwrap_or_else(|| b.center()))
        });
        aim.is_some_and(|(x, y)| x >= left && y >= top && x < left + width && y < top + height)
    }

    /// The box of the open surface's row whose node is `id`, in the
    /// viewport: the box a tap at a point names it in. None in a status
    /// item's own window.
    pub(in crate::presenter) fn surface_row_box(&self, id: ViewId) -> Option<Rect4> {
        let open = self.top.open.as_ref().filter(|o| !o.detached)?;
        let (x, y, w, h) = open.layout.targets.iter().find(|t| t.node == id)?.rect;
        let (x, y) = self.surface_client((x, y))?;
        Some((x, y, w, h))
    }

    /// What a desktop paints above the open surface `serial` at `at`, a
    /// point of its own space where the agent's tap lands on a row.
    fn box_over_surface(&mut self, serial: u32, at: (f32, f32)) -> Option<ViewId> {
        let open = (self.top.open.as_ref())
            .filter(|o| self.top.overlay.enabled && !o.detached && o.serial == serial)?;
        let order = open.order;
        let (x, y) = self.surface_client(at)?;
        self.box_above(order, x, y)
    }

    /// The row of the open surface `serial` whose node is the one `row_key`
    /// names (`id` without a key), where it can be chosen.
    fn live_surface_row(
        &self,
        serial: u32,
        id: ViewId,
        row_key: Option<exact_kernel::NodeKey>,
    ) -> Option<usize> {
        let open = self.top.open.as_ref().filter(|o| o.serial == serial)?;
        let live_id = match row_key {
            Some(key) => self.host.kernel().node_by_key(key)?.id,
            None => id,
        };
        (open.layout.targets.iter()).position(|t| t.node == live_id && t.enabled)
    }

    /// The agent's `tap` while a surface is open: a row is chosen by its
    /// authored node; a hint target proceeds into the hint; any other node
    /// dismisses a menu (and hints) or hints above a modal alert. `aim`: the
    /// viewport point the tap names in `id`'s box (a row's, for a row), if
    /// it names one.
    pub(in crate::presenter) fn surface_tap(
        &mut self,
        id: ViewId,
        aim: Option<(f32, f32)>,
        ptr: bool,
    ) -> Option<Result<String, String>> {
        if self.top.open.is_none() && !self.alerts.is_empty() {
            return self.alert_outside_tap(id);
        }
        let open = self.top.open.as_ref()?;
        let (serial, order, pop, modal, detached) = (
            open.serial,
            open.order,
            open.node,
            open.modal,
            open.detached,
        );
        let mut row = open.layout.targets.iter().position(|t| t.node == id);
        let mut target_id = id;
        let mut aim_in_surface = false;
        let aim_by_point = row.is_none()
            && self.top.overlay.enabled
            && !detached
            && aim.is_some()
            && (id == pop || self.is_inside(pop, id));
        if aim_by_point {
            if let Some(((ax, ay), (left, top))) = aim.zip(self.surface_client((0., 0.))) {
                let [width, height] = [open.frame[2], open.frame[3]].map(|v| v as f32 / open.scale);
                let (lx, ly) = (ax - left, ay - top);
                if lx >= 0. && ly >= 0. && lx < width && ly < height {
                    aim_in_surface = true;
                    if let Some(hit) = open.layout.target_at(lx, ly) {
                        row = Some(hit);
                        target_id = open.layout.targets[hit].node;
                    }
                }
            }
        }
        let enabled = row.is_some_and(|index| open.layout.targets[index].enabled);
        // Where the tap lands on a row, in the surface's own space: the
        // point it names, else the row's middle.
        let local = row.map(|index| {
            let (x, y, w, h) = open.layout.targets[index].rect;
            match aim.zip(self.surface_client((0., 0.))) {
                Some(((ax, ay), (left, top))) => (ax - left, ay - top),
                None => (x + w / 2., y + h / 2.),
            }
        });
        let manual = self.manual_surface();
        let outside = self.surface_outside();
        let now = self.host.now();
        // A modal box that does not hold a manual select makes its rows inert too.
        if manual && self.manual_surface_inert() {
            return self.alert_outside_tap(id);
        }
        // An explicit point on an ancestor landing on a box above the overlay
        // surface reaches that box (a hint or alert) instead of the surface.
        if aim_by_point {
            if let Some((ax, ay)) = aim {
                if manual && self.alert_at_above(ax, ay, order) {
                    return self.alert_outside_tap(id);
                }
                if !manual && !modal {
                    let min_serial = if aim_in_surface { order } else { 0 };
                    let hit = (!aim_in_surface || self.alert_above_surface())
                        .then(|| self.hint_hit_at(ax, ay))
                        .flatten();
                    if self.press_hint_surface(hit, min_serial, !aim_in_surface, now) {
                        return None;
                    }
                }
            }
        }
        // A node a manual select's list covers is reached only in a box
        // opened above the list, as a pointer at the tap's aim point is.
        if manual && row.is_none() {
            if aim_in_surface {
                return Some(Ok(format!("{{\"tapped\":{pop},\"surface\":{serial}}}")));
            }
            let above = |p: &Self| {
                (p.alerts.iter())
                    .any(|a| p.alert_over_surface(a, order) && p.open_holds_key(a.key, id))
            };
            if self.surface_covers(id, aim) && !above(self) {
                return Some(Err(format!(
                    "view {id} is covered by the open surface (view {pop})"
                )));
            }
            return self.alert_outside_tap(id);
        }
        if let Some(cover) = local.and_then(|at| self.box_over_surface(serial, at)) {
            return Some(Err(format!(
                "view {target_id} is covered by view {cover}, opened above the surface (view {pop})"
            )));
        }
        if row.is_none() && aim_in_surface {
            return Some(Ok(format!("{{\"tapped\":{pop},\"surface\":{serial}}}")));
        }
        if row.is_none() && !modal {
            // What the surface covers is reached only in a hint opened above it.
            let covered = self.surface_covers(id, aim);
            let min_serial = if covered { order } else { 0 };
            let target = match aim {
                Some((ax, ay)) if !covered || self.alert_above_surface() => {
                    self.hint_hit_at(ax, ay)
                }
                Some(_) => None,
                None => Some(id),
            };
            if self.press_hint_surface(target, min_serial, !covered, now) {
                return None;
            }
            if covered {
                return Some(Err(format!(
                    "view {id} is covered by the open surface (view {pop})"
                )));
            }
        }
        Some(match row {
            Some(_) if !enabled => Err(format!(
                "view {target_id} is disabled in the open surface (view {pop})"
            )),
            Some(_) => {
                let row_key = self.host.kernel().node(target_id).map(|n| n.key);
                if self.surface_press_dismiss(now) {
                    self.sync_surface();
                }
                if let Some(index) = self.live_surface_row(serial, target_id, row_key) {
                    let pressed = ptr
                        .then(|| local.and_then(|at| self.surface_client(at)))
                        .flatten()
                        .map(|p| (p, (1, pointer::HOST_POINTER_KIND.label())));
                    self.choose(index, now, pressed);
                }
                Ok(format!("{{\"tapped\":{target_id},\"surface\":{serial}}}"))
            }
            None if outside || (modal && self.alert_above_surface()) => {
                let dismissed = if modal && self.alert_above_surface() {
                    let top = self.dismissible_alert().map(|a| a.serial);
                    self.close_popovers_until(None, now);
                    top.filter(|s| !self.alerts.iter().any(|a| a.serial == *s))
                } else {
                    self.dismiss_shape_surface(now);
                    self.alert_close_hints(None, 0, now);
                    (!self.top.open.as_ref().is_some_and(|o| o.serial == serial)).then_some(serial)
                };
                let dismissed = dismissed.map_or_else(|| "null".into(), |s| s.to_string());
                Ok(format!("{{\"tapped\":{id},\"dismissed\":{dismissed}}}"))
            }
            None => Err(format!(
                "view {id} is under the open alert (view {pop}): the page is inert until it closes"
            )),
        })
    }
}

/// Whether a key can land on `row` of a menu surface, on entry or by Home
/// and End: it takes a press and, outside a select's list, no `aria-disabled`
/// holds at it (`Kernel::role_menu_disabled`, LLP 1166.000 D4). A select's
/// list reads only `disabled`, as a native select does. Where the page would
/// lay the row out is not read, since the surface shows the row itself: a
/// select's options and a tray menu declared in a `display: none` box are
/// laid out nowhere in the page.
fn key_lands(kernel: &exact_kernel::Kernel, row: &Target, select: bool) -> bool {
    row.enabled && (select || !kernel.role_menu_disabled(row.node))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{boot, tap};
    use super::*;

    /// A press in the surface's own window is down until that pointer
    /// lifts or is cancelled, or the surface goes: a key leaves it down,
    /// and a replacement waiting (LLP 1029.000.002 D9).
    #[test]
    fn a_key_leaves_a_surfaces_press_down() {
        let mut p = boot();
        p.serve_overlays();
        p.frame();
        tap(&mut p, "more").unwrap();
        let open = p.top.open.as_ref().unwrap();
        let (serial, (x, y, w, h)) = (open.serial, open.layout.targets[0].rect);
        let (x, y) = (x + w / 2., y + h / 2.);
        p.surface_tool(serial, 0, (x, y), 1, 1.);
        p.surface_tool(serial, event::DOWN, (0., 0.), 0, 2.);
        assert_eq!(p.interaction_hold(), Some("pointer"));
        p.surface_tool(serial, 2, (x, y), 1, 3.);
        assert_eq!(p.interaction_hold(), Some("pointer"));
        p.surface_tool(serial, 3, (x, y), 1, 4.);
        assert_eq!(p.interaction_hold(), None);
    }
}
