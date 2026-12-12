//! A select's menu as the top layer's (LLP 1069.001 D7, LLP 1115.001 D10,
//! LLP 1115.004 D10.4). Where a shell presents the top layer (Android's
//! windows, the overlays of Windows and Linux), a select's options open as
//! its menu, a popup of the platform's, as Material's exposed dropdown
//! menu, Android's `Spinner` and WinUI's `ComboBox` open theirs: a row for
//! each option, the chosen one checked, hung under the select and no
//! narrower than it (a `ComboBox` opens its list over its box instead,
//! which is not built). Choosing a row sets the select's value as a press
//! on the painted menu's row does (`select.rs`), which is what a host with
//! no top layer shows.
//!
//! The select keeps the focus while its menu is open, as a combobox keeps
//! it with its listbox open; the surface's focused row is the combobox's
//! active descendant. Its accessibility is a listbox of options
//! (`access/surface.rs`), as HTML-AAM maps a `select`'s popup.
use super::*;
use exact_kernel::ControlKind;

/// How [`Presenter::open_surface`] is opening a top-layer surface.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::presenter) enum SurfaceOpen {
    /// By the target's `popover` state (`showPopover`, `popovertarget`).
    Popover,
    /// `showModal`, `command="show-modal"`.
    Modal,
    /// A `<select>` control's own option list.
    SelectList,
    /// A status item's menu or submenu: the host's own window, whatever
    /// its `popover` state (LLP 1133.025 D4).
    Status,
}

impl<D: DataSource> Presenter<D> {
    /// Whether `id` is a select.
    pub(in crate::presenter) fn is_select(&self, id: ViewId) -> bool {
        (self.host.kernel().node(id))
            .is_some_and(|n| ControlKind::of(n.node_type, n.props) == Some(ControlKind::Select))
    }

    /// The select whose menu is the open surface.
    pub(in crate::presenter) fn select_surface(&self) -> Option<ViewId> {
        let open = self.top.open.as_ref()?;
        self.is_select(open.node).then_some(open.node)
    }

    /// Whether the open manual select is inert: a modal box is open that
    /// does not hold it (HTML's blocked by a modal dialog).
    pub(in crate::presenter) fn manual_surface_inert(&self) -> bool {
        self.manual_surface()
            && self
                .select_surface()
                .is_some_and(|id| !self.alert_allows(id))
    }

    /// Select `id`'s menu: an item for each option, the chosen one checked.
    /// None for a disabled select or one with no option.
    pub(super) fn select_plan(&self, id: ViewId) -> Option<Plan> {
        let node = self.host.kernel().node(id)?;
        if node.props.bool(PropId::Disabled) == Some(true) {
            return None;
        }
        let chosen = self.selected_row(id);
        let choices = self.host.kernel().select_choices(id);
        let rows = (choices.into_iter().enumerate()).map(|(at, choice)| {
            Entry::Item(Row {
                node: choice.view,
                title: choice.label,
                menu_label: None,
                subtitle: None,
                direction: self.host.kernel().node(choice.view).map_or_else(
                    || shape::direction(&node),
                    |option| shape::direction(&option),
                ),
                symbol: None,
                symbol_direction: shape::direction(&node),
                destructive: false,
                enabled: !choice.disabled,
                cancel: false,
                checked: chosen == Some(at),
                checkable: true,
                opens: None,
            })
        });
        let rows: Vec<Entry> = rows.collect();
        (!rows.is_empty()).then_some(Plan::Menu {
            entries: rows,
            surface: None,
        })
    }

    /// How wide select `id` is painted: its menu is no narrower.
    pub(super) fn select_width(&mut self, id: ViewId) -> Option<f32> {
        if !self.is_select(id) {
            return None;
        }
        self.box_of(id).map(|b| b.rect.2)
    }

    /// The select whose option list is the open shape surface.
    pub(in crate::presenter) fn select_list_surface(&self) -> Option<ViewId> {
        self.top
            .open
            .as_ref()
            .filter(|o| o.select_list)
            .map(|o| o.node)
    }

    /// Whether `id` owns the currently open shape surface as a select option list.
    pub(in crate::presenter) fn select_list_surface_of(&self, id: ViewId) -> bool {
        self.select_list_surface() == Some(id)
    }

    /// Whether `id` is a live, enabled, interactive `<select>` whose option
    /// list may open or stay open (not hidden, inert under a modal, or inside
    /// a closed dialog/popover).
    pub(in crate::presenter) fn select_list_allowed(&self, id: ViewId) -> bool {
        self.is_select(id) && self.focusable(id) && self.focus_refusal(id).is_none()
    }

    /// The select whose option list is the open surface, retiring it without
    /// refocusing if the select is no longer eligible.
    pub(in crate::presenter) fn live_select_surface(&mut self) -> Option<ViewId> {
        let id = self.select_list_surface()?;
        if !self.select_list_allowed(id) {
            self.close_shape_surface(self.host.now(), false);
            return None;
        }
        Some(id)
    }

    /// Close any prior shape surface and any unrelated non-manual popover
    /// before opening select `id`'s option list. Holders of `id` and manual
    /// popovers stay open; a manual select's list waits aside
    /// (`open_surface`).
    pub(in crate::presenter) fn close_unrelated_for_select(&mut self, id: ViewId, now_ms: f64) {
        let holder_hint = self
            .alerts
            .iter()
            .rev()
            .find(|a| {
                self.open_holds_key(a.key, id)
                    && self.alert_stack(a) == Some(exact_kernel::PopoverKind::Hint)
            })
            .map(|a| a.serial);
        // The list stacks on the hint that holds the select, so that hint
        // and its ancestors stay open when the surface they were shown from
        // gives the shell's window up to the list. A hint written inside
        // that surface goes with it.
        if let Some(open) = self.top.open.as_ref().filter(|_| !self.manual_surface()) {
            let inside = self.open_holds_key(open.key, id);
            let keep = holder_hint.filter(|_| !inside).unwrap_or(0);
            self.close_shape_surface_above(keep, now_ms, false);
        }
        let keep_owner = holder_hint.and_then(|_| self.first_hint_owner());
        let unrelated: Vec<NodeKey> = self
            .alerts
            .iter()
            .rev()
            .filter(|a| {
                !a.modal
                    && !self.manual_popover(a)
                    && !self.open_holds_key(a.key, id)
                    && !holder_hint.is_some_and(|s| {
                        a.serial <= s
                            && self.alert_stack(a) == Some(exact_kernel::PopoverKind::Hint)
                    })
                    && keep_owner != Some(a.key)
            })
            .map(|a| a.key)
            .collect();
        for key in unrelated {
            self.alert_close_key(key, now_ms);
        }
    }

    /// Retire an open select list owned by a descendant of `holder_key` without
    /// refocusing the select inside its closing holder.
    pub(in crate::presenter) fn retire_select_list_in(&mut self, holder_key: NodeKey, now_ms: f64) {
        if self
            .menu
            .is_some_and(|id| self.open_holds_key(holder_key, id))
        {
            self.close_painted_menu();
        }
        if self
            .top
            .open
            .as_ref()
            .is_some_and(|o| o.select_list && self.open_holds_key(holder_key, o.node))
        {
            self.close_shape_surface(now_ms, false);
        }
    }

    /// A select's option list belongs to its control, so the control's dialog or
    /// popover stays open while unrelated auto popovers still close. An authored
    /// `showPopover()`/`showModal()` replaces prior non-manual surfaces even
    /// when its target is a `<select>`.
    pub(super) fn replace_for_open(
        &mut self,
        id: ViewId,
        key: NodeKey,
        mode: SurfaceOpen,
        invoker: Option<ViewId>,
        now_ms: f64,
    ) -> Option<NodeKey> {
        if mode == SurfaceOpen::SelectList {
            debug_assert!(self.is_select(id));
            self.close_unrelated_for_select(id, now_ms);
            Some(key)
        } else if mode == SurfaceOpen::Popover {
            self.replace_popover_surface(invoker, now_ms)
        } else {
            self.replace_surface(invoker, now_ms)
        }
    }

    /// The outermost closing holder recorded where focus returns after replacement.
    pub(super) fn select_holder_to_replace(
        &self,
        id: ViewId,
    ) -> Option<&crate::presenter::alert::Open> {
        if !self
            .top
            .open
            .as_ref()
            .is_some_and(|o| o.select_list && o.node == id)
        {
            return None;
        }
        self.alerts
            .iter()
            .find(|a| !self.manual_popover(a) && self.open_holds_key(a.key, id))
    }

    /// Open select `id`'s menu as the top layer's, scrolled to its chosen
    /// row. `keyboard`: a key opened it, and the surface's focus starts at
    /// the chosen row, as it does on a TV.
    pub(in crate::presenter) fn present_select(&mut self, id: ViewId, keyboard: bool) {
        if !self.select_list_allowed(id) {
            return;
        }
        let (Some(_), Some(node)) = (self.select_plan(id), self.host.kernel().node(id)) else {
            return;
        };
        let key = node.key;
        let now = self.host.now();
        if !self.open_surface(
            (id, key),
            SurfaceOpen::SelectList,
            (Some(id), None),
            None,
            None,
            now,
        ) {
            return;
        }
        let keys = keyboard || self.remote();
        let open = self.top.open.as_mut().expect("opened select surface");
        debug_assert_eq!(open.key, key);
        let chosen = open.plan.rows().position(|row| row.checked);
        if let Some(at) = chosen {
            open.layout.reveal_menu_target(at);
        }
        if keys {
            match chosen.filter(|&at| open.layout.targets[at].enabled) {
                Some(at) => open.focused = Some(at),
                None => self.surface_step(false),
            }
        }
        self.surface_changed();
    }

    /// Row `index` of the open select's menu chosen: the menu closes and
    /// the select takes the row's option, `input` then `change`. Whether
    /// it was chosen.
    pub(super) fn choose_option(&mut self, select: ViewId, index: usize, now_ms: f64) -> bool {
        let open = self.top.open.as_ref();
        let Some(row) = open.and_then(|o| o.plan.rows().nth(index).filter(|r| r.enabled)) else {
            return false;
        };
        let view = row.node;
        self.close_surface(now_ms);
        let choices = self.host.kernel().select_choices(select);
        let Some(choice) = choices.iter().find(|c| c.view == view && !c.disabled) else {
            return false;
        };
        let done = self.set_control_value(select, &choice.value);
        if let Err(e) = &done {
            self.host.log(format!("select: {e}"));
        }
        done.is_ok()
    }

    /// A service chooses option `view` of the open select's menu: whether
    /// it was chosen.
    pub(in crate::presenter) fn choose_surface_option(&mut self, view: ViewId) -> bool {
        let (Some(select), Some(open)) = (self.select_surface(), self.top.open.as_ref()) else {
            return false;
        };
        let Some(index) = open.layout.targets.iter().position(|t| t.node == view) else {
            return false;
        };
        let now = self.host.now();
        self.choose_option(select, index, now)
    }

    /// A service scrolls the open select's menu by what it shows, less a
    /// row kept in view: whether it moved.
    pub(in crate::presenter) fn scroll_select_surface(&mut self, forward: bool) -> bool {
        let Some(open) = self
            .top
            .open
            .as_mut()
            .filter(|o| o.layout.menu_scroll().is_some())
        else {
            return false;
        };
        let shows = open
            .layout
            .menu_clip()
            .map_or(open.layout.size.1, |clip| clip.3);
        let row = open.layout.targets.first().map_or(shows, |t| t.rect.3);
        let step = (shows - row).max(row).max(1.0);
        self.scroll_surface_by(if forward { step } else { -step })
    }

    /// Put the open select's menu's focus at row `at`, scrolled into view.
    pub(in crate::presenter) fn focus_select_row(&mut self, at: usize) {
        let row = (self.top.open.as_ref()).and_then(|o| o.layout.targets.get(at).map(|t| t.node));
        if let Some(row) = row {
            self.surface_focus(row, true);
        }
    }

    /// A key at the open select's menu before the surface's own
    /// (`surface_key`), as the painted menu takes it (`select.rs`): Tab
    /// closes it and goes on to move the focus; Enter or Space with no row
    /// focused closes it; the arrows start from the chosen row; Home, End,
    /// PageUp and PageDown move among the enabled rows; a letter moves to
    /// the next row its label starts with. `None`: the surface's own keys
    /// take it; else whether the menu took it.
    pub(super) fn select_surface_key(&mut self, name: &str, now_ms: f64) -> Option<bool> {
        let select = self.select_surface()?;
        let chord = self.modifiers().ctrl || self.modifiers().meta;
        let open = self.top.open.as_ref()?;
        let targets = &open.layout.targets;
        let enabled: Vec<usize> = (0..targets.len()).filter(|&i| targets[i].enabled).collect();
        let chosen = open.plan.rows().position(|row| row.checked);
        let at = open.focused.or(chosen);
        let shows = open
            .layout
            .menu_clip()
            .map_or(open.layout.size.1, |clip| clip.3);
        let row = targets.first().map_or(shows, |t| t.rect.3).max(1.0);
        let page = ((shows / row).floor().max(2.0) as usize) - 1;
        let manual = !open.select_list && self.manual_surface();
        let to = match name {
            "Tab" => {
                if !manual {
                    self.close_surface(now_ms);
                }
                return Some(false);
            }
            "Enter" | " " if open.focused.is_none() => {
                if manual {
                    return Some(false);
                }
                self.close_surface(now_ms);
                return Some(true);
            }
            "ArrowDown" | "ArrowUp" if open.focused.is_none() && chosen.is_some() => chosen,
            "Home" => enabled.first().copied(),
            "End" => enabled.last().copied(),
            "PageDown" => {
                let goal = at.map_or(0, |at| at + page);
                (enabled
                    .iter()
                    .rev()
                    .find(|&&i| i <= goal && at.is_none_or(|at| i > at)))
                .or_else(|| enabled.iter().find(|&&i| at.is_none_or(|at| i > at)))
                .copied()
            }
            "PageUp" => {
                let goal = at.map_or(0, |at| at.saturating_sub(page));
                (enabled
                    .iter()
                    .find(|&&i| i >= goal && at.is_none_or(|at| i < at)))
                .or_else(|| enabled.iter().rev().find(|&&i| at.is_none_or(|at| i < at)))
                .copied()
            }
            s if s.chars().count() == 1 && s != " " && !chord => {
                let choices = self.host.kernel().select_choices(select);
                Self::typed_row(&choices, at, s)
            }
            _ => return None,
        };
        // The arrows go on to step from the chosen row.
        let step = matches!(name, "ArrowDown" | "ArrowUp");
        if let Some(to) = to {
            self.focus_select_row(to);
        }
        (!step).then_some(true)
    }
}

#[cfg(test)]
#[path = "select_tests.rs"]
mod tests;
