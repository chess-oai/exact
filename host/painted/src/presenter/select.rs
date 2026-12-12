//! A select's painted menu and its keys (LLP 1069.001 D7), as the WAI-ARIA
//! Authoring Practices' select-only combobox has them: a focused select
//! opens on Space, Enter or an arrow, and a letter chooses the next option
//! its label starts with; an open menu's arrows, Home, End, PageUp and
//! PageDown move among its enabled rows, Enter or Space chooses one, a
//! letter moves to one, and Escape, Tab and system Back close it. A menu
//! longer than the window is held to it and scrolls, as WinUI's `ComboBox`
//! and Android's `Spinner` hold theirs.
use super::*;

impl<D: DataSource> Presenter<D> {
    pub(super) fn select_list_owner(&self) -> Option<ViewId> {
        self.menu.or_else(|| self.select_list_surface())
    }

    pub(super) fn sync_painted_select(&mut self) {
        let _ = self.live_painted_menu();
    }

    /// The open painted select while its `<select>` is still live and eligible;
    /// otherwise retires it. A missing box in the previous display frame only
    /// means its geometry is pending and never retires the list.
    pub(crate) fn live_painted_menu(&mut self) -> Option<ViewId> {
        let id = self.menu?;
        if self.select_list_allowed(id) {
            Some(id)
        } else {
            self.close_painted_menu();
            None
        }
    }

    /// The painted menu currently visible in the acknowledged display frame,
    /// provided it still belongs to the open `<select>`'s live node key.
    pub(super) fn acknowledged_painted_menu(&self) -> Option<display_frame::WitnessMenu> {
        let id = self.menu?;
        let key = self.host.kernel().node(id)?.key;
        self.display
            .menu_witness()
            .filter(|m| m.select == id && m.key == key)
            .cloned()
    }

    /// A painted menu still shown by the last acknowledged display frame after
    /// the live list retired (for example, its `<select>` became disabled) and
    /// before a frame without the list is acknowledged.
    pub(super) fn stale_painted_menu(&self) -> Option<display_frame::WitnessMenu> {
        (self.menu.is_none() && self.display.attached())
            .then(|| self.display.menu_witness().cloned())
            .flatten()
    }

    /// The open painted select's currently shown menu: the acknowledged display
    /// frame's snapshot when a display is attached, else freshly computed from
    /// current boxes.
    pub(super) fn shown_painted_menu(&mut self) -> Option<display_frame::WitnessMenu> {
        self.live_painted_menu()?;
        if self.display.attached() {
            self.acknowledged_painted_menu()
        } else {
            self.boxes();
            self.menu_geometry().map(|(_, witness)| witness)
        }
    }

    /// The painted option identity at (`x`, `y`) inside `menu`.
    pub(super) fn witness_menu_row_at(
        menu: &display_frame::WitnessMenu,
        x: f32,
        y: f32,
    ) -> Option<(ViewId, exact_kernel::NodeKey)> {
        let (left, top, width, height) = menu.rect;
        if !(x >= left && x < left + width && y >= top && y < top + height && menu.row > 0.0) {
            return None;
        }
        let index = ((y - top - crate::paint::control::MENU_PAD + menu.offset) / menu.row).floor();
        (index >= 0.0)
            .then(|| menu.rows.get(index as usize).copied())
            .flatten()
    }

    /// Verify a painted option identity against the live kernel under `select`.
    pub(super) fn live_menu_choice(
        &self,
        select: ViewId,
        option: ViewId,
        key: exact_kernel::NodeKey,
    ) -> Option<exact_kernel::Choice> {
        let kernel = self.host.kernel();
        kernel.node(option).filter(|n| n.key == key)?;
        kernel
            .select_choices(select)
            .into_iter()
            .find(|c| c.view == option)
    }

    /// Whether (`x`, `y`) lies inside the acknowledged viewport (or the current
    /// viewport when no display is attached).
    pub(super) fn point_in_viewport(&self, x: f32, y: f32) -> bool {
        let (w, h) = self.display.viewport().unwrap_or(self.viewport);
        x.is_finite() && y.is_finite() && x >= 0.0 && y >= 0.0 && x < w && y < h
    }

    /// The live, enabled choice at (`x`, `y`) in an already-resolved `menu` snapshot.
    pub(super) fn menu_choice_in(
        &self,
        menu: &display_frame::WitnessMenu,
        x: f32,
        y: f32,
    ) -> Option<exact_kernel::Choice> {
        if !self.point_in_viewport(x, y) {
            return None;
        }
        let (option, key) = Self::witness_menu_row_at(menu, x, y)?;
        self.live_menu_choice(menu.select, option, key)
            .filter(|c| !c.disabled)
    }

    /// The live, enabled choice at (`x`, `y`) in the currently shown painted menu.
    pub(crate) fn menu_choice_at(&mut self, x: f32, y: f32) -> Option<exact_kernel::Choice> {
        if !self.point_in_viewport(x, y) {
            return None;
        }
        let menu = self.shown_painted_menu()?;
        self.menu_choice_in(&menu, x, y)
    }

    /// The select whose list is open, retiring a list whose select is no longer eligible.
    pub(super) fn live_select_list_owner(&mut self) -> Option<ViewId> {
        self.live_painted_menu()
            .or_else(|| self.live_select_surface())
    }

    /// Center of row `at`'s visible intersection with `menu`'s panel and the
    /// viewport; `None` when the row has no visible area on screen.
    pub(super) fn painted_menu_row_point(
        &self,
        menu: &display_frame::WitnessMenu,
        at: usize,
    ) -> Option<(f32, f32)> {
        let (mx, my, mw, mh) = menu.rect;
        if at >= menu.rows.len() || mw <= 0.0 || mh <= 0.0 || menu.row <= 0.0 {
            return None;
        }
        let (vw, vh) = self.display.viewport().unwrap_or(self.viewport);
        let pad = crate::paint::control::MENU_PAD;
        let row_top = my + pad + at as f32 * menu.row - menu.offset;
        let row_bottom = row_top + menu.row;
        let left = mx.max(0.0);
        let right = (mx + mw).min(vw);
        let top = row_top.max(my).max(0.0);
        let bottom = row_bottom.min(my + mh).min(vh);
        if !(left < right && top < bottom) {
            return None;
        }
        let px = (left + right) / 2.0;
        let py = (top + bottom) / 2.0;
        let index = ((py - my - pad + menu.offset) / menu.row).floor();
        (px >= mx
            && px < mx + mw
            && py >= my
            && py < my + mh
            && index == at as f32
            && self.point_in_viewport(px, py))
        .then_some((px, py))
    }

    /// Scroll the open painted select menu so row `at` (option `id`) is in
    /// view, without changing the keyboard-highlighted row.
    pub(super) fn reveal_painted_menu_option(
        &mut self,
        at: usize,
        id: ViewId,
    ) -> Result<String, String> {
        let Some(before) = self.menu_now() else {
            return Err(format!("no view {id} on screen"));
        };
        let pad = crate::paint::control::MENU_PAD;
        let (vw, _) = self.display.viewport().unwrap_or(self.viewport);
        let row_mid = |m: &crate::paint::control::MenuPaint| {
            let (mx, my, mw, _) = m.rect;
            let (left, right) = (mx.max(0.0), (mx + mw).min(vw));
            let x = if left < right {
                (left + right) / 2.0
            } else {
                mx + mw / 2.0
            };
            (x, my + pad + (at as f32 + 0.5) * m.row - m.offset)
        };
        let from = row_mid(&before);
        let shows = (before.rect.3 - 2.0 * pad).max(0.0);
        let (top, bottom) = (at as f32 * before.row, (at + 1) as f32 * before.row);
        let next = if shows < before.row {
            top + (before.row - shows) / 2.0
        } else if top < before.offset {
            top
        } else if bottom > before.offset + shows {
            bottom - shows
        } else {
            before.offset
        };
        if next != before.offset {
            let start = before.offset;
            self.menu_scroll = next;
            if let Some(after) = self.menu_now() {
                self.menu_scroll = after.offset;
                if after.offset != start {
                    self.dirty = true;
                    let to = row_mid(&after);
                    return Ok(format!(
                        "{{\"revealed\":{id},\"scrolled\":true,\"from\":[{},{}],\"to\":[{},{}]}}",
                        num(r2(from.0)),
                        num(r2(from.1)),
                        num(r2(to.0)),
                        num(r2(to.1)),
                    ));
                }
            }
        }
        Ok(format!("{{\"revealed\":{id},\"scrolled\":false}}"))
    }

    /// The row of select `id`'s chosen option: its choice since its bound
    /// value changed, else the option the kernel chose.
    pub(super) fn selected_row(&self, id: ViewId) -> Option<usize> {
        let node = self.host.kernel().node(id)?;
        let choices = self.host.kernel().select_choices(id);
        match crate::paint::control::choice(&node, self.chosen.get(&id)) {
            Some(value) => choices.iter().position(|c| c.value == value),
            None => {
                let chosen = self.host.kernel().select_chosen(id).map(|c| c.view);
                choices.iter().position(|c| Some(c.view) == chosen)
            }
        }
    }

    /// The open menu as it paints now, from fresh boxes.
    pub(super) fn menu_now(&mut self) -> Option<crate::paint::control::MenuPaint> {
        self.menu?;
        self.boxes();
        self.menu_paint()
    }

    /// Open select `id`'s menu at its chosen row: the top layer's where a
    /// shell presents one (`top/select.rs`), else painted over the frame.
    /// `keyboard`: a key opened it.
    pub(super) fn open_menu(&mut self, id: ViewId, keyboard: bool) {
        if !self.select_list_allowed(id) {
            return;
        }
        if self.has_windows() {
            self.present_select(id, keyboard);
            return;
        }
        let now = self.host.now();
        self.close_unrelated_for_select(id, now);
        if !self.select_list_allowed(id) {
            return;
        }
        self.overlay_pointer_cancel();
        self.boxes();
        self.menu = Some(id);
        self.top.menu_serial = self.next_surface_serial();
        self.menu_row = None;
        self.menu_scroll = 0.0;
        if let Some(at) = self.menu_now().and_then(|m| m.chosen) {
            self.reveal_menu_row(at);
        }
        self.dirty = true;
        self.back_changed();
    }

    pub(super) fn close_painted_menu(&mut self) -> bool {
        self.menu_row = None;
        self.menu_scroll = 0.0;
        self.top.menu_serial = 0;
        let open = self.menu.take().is_some();
        if open {
            self.clear_painted_menu_pointer();
            self.dirty = true;
            self.back_changed();
        }
        open
    }

    pub(super) fn dismiss_select_or_hint(&mut self, now: f64) {
        if self.alert_above_surface() {
            self.alert_close_request(now);
        } else {
            self.close_menu();
        }
    }

    /// Close the open menu; false when none was open. A select shown in
    /// the `manual` state is no menu: only `hidePopover`, a change of its
    /// state or a choice in its own list closes it.
    pub(super) fn close_menu(&mut self) -> bool {
        if self.select_surface().is_some() && !self.manual_surface() {
            self.close_surface(self.host.now());
            return true;
        }
        self.close_painted_menu()
    }

    /// Scroll the open menu so that row `at` shows, and put the keys there.
    fn reveal_menu_row(&mut self, at: usize) {
        if self.select_surface().is_some() {
            self.focus_select_row(at);
            return;
        }
        self.menu_row = Some(at);
        self.dirty = true;
        let Some(menu) = self.menu_now() else {
            return;
        };
        let shows = menu.rect.3 - 2.0 * crate::paint::control::MENU_PAD;
        let (top, bottom) = (at as f32 * menu.row, (at + 1) as f32 * menu.row);
        if top < menu.offset {
            self.menu_scroll = top;
        } else if bottom > menu.offset + shows {
            self.menu_scroll = bottom - shows;
        }
    }

    /// A wheel over the open menu scrolls it; elsewhere it is the page's.
    pub(super) fn menu_wheel(&mut self, x: f32, y: f32, dy: f32) -> bool {
        let Some(menu) = self.menu_now() else {
            return false;
        };
        let (mx, my, mw, mh) = menu.rect;
        if x < mx || x >= mx + mw || y < my || y >= my + mh {
            return false;
        }
        self.menu_scroll = menu.offset + dy;
        // Held to the menu's range, as its geometry holds it.
        if let Some(menu) = self.menu_now() {
            self.menu_scroll = menu.offset;
        }
        self.dirty = true;
        true
    }

    /// The row a letter moves to: the next enabled one after `after`
    /// (wrapping) whose label starts with `letter`, ignoring case, as a
    /// browser's select types ahead.
    pub(super) fn typed_row(
        choices: &[exact_kernel::Choice],
        after: Option<usize>,
        letter: &str,
    ) -> Option<usize> {
        let letter = letter.to_lowercase();
        let n = choices.len();
        let from = after.map_or(0, |at| at + 1);
        (0..n).map(|k| (from + k) % n).find(|&i| {
            !choices[i].disabled
                && choices[i]
                    .label
                    .trim_start()
                    .to_lowercase()
                    .starts_with(&letter)
        })
    }

    /// A key while a menu is open: true when the menu took it. Tab closes
    /// the menu and goes on to move the focus; a chord with Control or Meta
    /// is the page's shortcut.
    pub(super) fn menu_key(&mut self, name: &str) -> bool {
        let Some(id) = self.live_painted_menu() else {
            return false;
        };
        if self.focus_in_hint_above(self.top.menu_serial) {
            return false;
        }
        let menu = self.menu_now();
        let chord = self.modifiers().ctrl || self.modifiers().meta;
        let choices = self.host.kernel().select_choices(id);
        let enabled: Vec<usize> = (0..choices.len())
            .filter(|&i| !choices[i].disabled)
            .collect();
        let at = menu.as_ref().map_or_else(
            || self.menu_row.or_else(|| self.selected_row(id)),
            |m| m.chosen,
        );
        let page = menu.as_ref().map_or(1, |m| {
            ((m.rect.3 - 2.0 * crate::paint::control::MENU_PAD) / m.row)
                .floor()
                .max(2.0) as usize
                - 1
        });
        let down = |goal: usize| {
            let past = |&&i: &&usize| at.is_none_or(|at| i > at);
            (enabled.iter().rev().filter(past).find(|&&i| i <= goal))
                .or_else(|| enabled.iter().find(past))
                .copied()
        };
        let up = |goal: usize| {
            let before = |&&i: &&usize| at.is_none_or(|at| i < at);
            (enabled.iter().filter(before).find(|&&i| i >= goal))
                .or_else(|| enabled.iter().rev().find(before))
                .copied()
        };
        let to = match name {
            "Escape" => {
                self.dismiss_select_or_hint(self.host.now());
                return true;
            }
            "Tab" => {
                self.close_menu();
                return false;
            }
            "Enter" | " " => {
                match at.filter(|at| enabled.contains(at)) {
                    Some(at) => {
                        if let Err(e) = self.set_control_value(id, &choices[at].value) {
                            self.host.log(format!("select: {e}"));
                        }
                    }
                    None => {
                        self.close_menu();
                    }
                }
                return true;
            }
            _ if chord => return false,
            "ArrowDown" => down(at.map_or(0, |at| at + 1)),
            "ArrowUp" => up(at.map_or(0, |at| at.saturating_sub(1))),
            "PageDown" => down(at.map_or(0, |at| at + page)),
            "PageUp" => up(at.map_or(0, |at| at.saturating_sub(page))),
            "Home" => enabled.first().copied(),
            "End" => enabled.last().copied(),
            s if s.chars().count() == 1 => Self::typed_row(&choices, at, s),
            _ => None,
        };
        if let Some(to) = to {
            self.reveal_menu_row(to);
        }
        true
    }

    /// A key at a focused select whose menu is closed: true when it took
    /// it. Space, Enter, the arrows and F4 open the menu; Home and End open
    /// it at the first or last option; a letter chooses the next option its
    /// label starts with, `input` then `change`.
    pub(super) fn select_key(&mut self, id: ViewId, name: &str) -> bool {
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        if exact_kernel::ControlKind::of(node.node_type, node.props)
            != Some(exact_kernel::ControlKind::Select)
        {
            return false;
        }
        let chord = self.modifiers().ctrl || self.modifiers().meta;
        let choices = self.host.kernel().select_choices(id);
        let enabled = || (0..choices.len()).filter(|&i| !choices[i].disabled);
        match name {
            " " | "Enter" | "ArrowDown" | "ArrowUp" | "F4" => self.open_menu(id, true),
            "Home" | "End" => {
                let at = match name {
                    "Home" => enabled().next(),
                    _ => enabled().next_back(),
                };
                self.open_menu(id, true);
                if let Some(at) = at {
                    self.reveal_menu_row(at);
                }
            }
            s if s.chars().count() == 1 && !chord => {
                let at = self.selected_row(id);
                if let Some(to) = Self::typed_row(&choices, at, s).filter(|to| Some(*to) != at) {
                    if let Err(e) = self.set_control_value(id, &choices[to].value) {
                        self.host.log(format!("select: {e}"));
                    }
                }
            }
            _ => return false,
        }
        true
    }
}
