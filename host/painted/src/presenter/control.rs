//! Form controls, activated (LLP 1069.001 D4, D7, D9): a press on a
//! checkbox toggles it, as a click does on the web, and reports the new
//! state as HTML's `input` then `change`.
use super::*;

/// Fixed geometry used by painted non-neutral fallbacks. Text-bearing controls
/// are measured from their painted labels in `size_controls` instead.
fn fixed_painted_size(
    kind: exact_kernel::ControlKind,
    control_size: exact_kernel::ControlSize,
) -> Option<(f32, f32)> {
    if kernel_sized(kind) {
        return None;
    }
    let scale = exact_kernel::control::size_scale(control_size);
    match kind {
        exact_kernel::ControlKind::Checkbox | exact_kernel::ControlKind::Radio => {
            Some((13.0 * scale, 13.0 * scale))
        }
        exact_kernel::ControlKind::Switch => Some((38.0 * scale, 22.0 * scale)),
        // Linux's file picker activation is native, but its visible control
        // is the same painted square as a checkbox until the picker opens.
        exact_kernel::ControlKind::File => Some((13.0 * scale, 13.0 * scale)),
        exact_kernel::ControlKind::Range => Some((129.0, 16.0 * scale)),
        _ => None,
    }
}

/// Whether the kernel sizes `kind` from the look's rows as it lays it out,
/// with nothing reported over that: under the neutral look a mark, sized by
/// its font (LLP 1115.000 D17), and under the Material look its checkbox,
/// radio and switch, Material's (`paint/material.rs`).
fn kernel_sized(kind: exact_kernel::ControlKind) -> bool {
    use exact_kernel::ControlKind::{Checkbox, Radio, Range, Switch};
    (crate::paint::look::neutral() && matches!(kind, Checkbox | Radio | Switch | Range))
        || (crate::paint::look::material() && matches!(kind, Checkbox | Radio | Switch))
}

impl<D: DataSource> Presenter<D> {
    /// Toggle `id` if it is an enabled checkbox; false if it is not one. A
    /// bound checkbox draws the committed `checked`, so an action that
    /// refuses the toggle leaves it where it was; an unbound one keeps its
    /// own state here.
    pub(crate) fn toggle_control(&mut self, id: ViewId, now_ms: f64) -> bool {
        let press = self.control_press_target(id);
        self.toggle_control_with_press(id, now_ms, press, false)
    }

    fn control_press_target(&self, id: ViewId) -> Option<ViewId> {
        self.host
            .runner()
            .handlers_of(id)
            .contains(&EventKind::Press)
            .then_some(id)
    }

    pub(crate) fn press_control_at(
        &mut self,
        id: ViewId,
        point: (f32, f32),
        now_ms: f64,
        click: Option<ViewId>,
        mouse_click: bool,
    ) -> bool {
        let target = if mouse_click {
            click
        } else {
            self.control_press_target(id)
        };
        let control = self.host.kernel().node(id).map(|node| node.key);
        if self.press_range(id, point) {
            if let Some(target) = target.filter(|_| control.is_some_and(|key| self.input_live(key)))
            {
                self.dispatch_press(target, now_ms, true);
            }
            return true;
        }
        self.click_control(id, now_ms, target, mouse_click)
    }

    /// Whether a date or time control's press opens the platform's picker:
    /// where a shell takes requests (LLP 1115.001.000 D1), or the agent
    /// holds one.
    pub(crate) fn date_picks(&self) -> bool {
        self.has_shell() || self.agent
    }

    /// A key's default action at a focused control that a key clicks: what
    /// a click does there, its `press` and then its default. Space toggles
    /// a checkbox or a switch, and Enter does not, as in Chrome and the
    /// WAI-ARIA Authoring Practices' checkbox and switch patterns
    /// (https://www.w3.org/WAI/ARIA/apg/patterns/checkbox/; LLP 1069.001 D7:
    /// "Keyboard: Space toggles"); Space or Enter opens a file, date or
    /// time control's picker, as the browser's button in it takes them.
    /// False when the key clicks nothing at `id`.
    pub(crate) fn key_click(&mut self, id: ViewId, name: &str, now_ms: f64) -> bool {
        use exact_kernel::ControlKind;
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        let clicks = match ControlKind::of(node.node_type, node.props) {
            Some(ControlKind::Checkbox | ControlKind::Switch) => name == " ",
            Some(ControlKind::File) => matches!(name, " " | "Enter"),
            Some(ControlKind::Date | ControlKind::Time | ControlKind::DateTimeLocal) => {
                self.date_picks() && matches!(name, " " | "Enter")
            }
            _ => false,
        };
        if !clicks {
            return false;
        }
        self.click_control(id, now_ms, self.control_press_target(id), false)
    }

    /// Activate a control and deliver its `press`. Direct taps carry their release point.
    pub(crate) fn click_control(
        &mut self,
        id: ViewId,
        now_ms: f64,
        press: Option<ViewId>,
        mouse_click: bool,
    ) -> bool {
        use exact_kernel::ControlKind;
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        let kind = ControlKind::of(node.node_type, node.props);
        let pointed = mouse_click || self.press_point.is_some();
        if kind == Some(ControlKind::Radio) {
            self.activate_radio(id, now_ms, press, pointed);
            return true;
        }
        if matches!(
            kind,
            Some(
                ControlKind::File
                    | ControlKind::Date
                    | ControlKind::Time
                    | ControlKind::DateTimeLocal
                    | ControlKind::Select
            )
        ) {
            if node.props.bool(PropId::Disabled) == Some(true) {
                return true;
            }
            let key = node.key;
            return self.defer_role_recovery(|p| {
                p.dispatch_control_press(press, now_ms, pointed);
                // Picker and menu defaults read the committed control, which its
                // click may have removed, disabled or replaced.
                let Some(node) = p.host.kernel().node_by_key(key).filter(|node| {
                    node.props.bool(PropId::Disabled) != Some(true)
                        && ControlKind::of(node.node_type, node.props) == kind
                }) else {
                    return true;
                };
                p.toggle_control_with_press(node.id, now_ms, None, false)
            });
        }
        self.toggle_control_with_press(id, now_ms, press, mouse_click)
    }

    fn toggle_control_with_press(
        &mut self,
        id: ViewId,
        now_ms: f64,
        press: Option<ViewId>,
        mouse_click: bool,
    ) -> bool {
        self.advance_overdue(now_ms);
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        if node.node_type != NodeType::Control {
            return false;
        }
        // A native button presses as any button does (LLP 1069.011 D3); a
        // progress takes no press, as a box does (LLP 1069.001, amended
        // 2026-10-07).
        if matches!(node.props.str(PropId::Type), Some("button" | "progress")) {
            return false;
        }
        if node.props.bool(PropId::Disabled) == Some(true) {
            return true;
        }
        // A visible file input's press opens its picker (LLP 1069.002 D1).
        if node.props.str(PropId::Type) == Some("file") {
            match node.props.str(PropId::Id).map(str::to_owned) {
                Some(name) => self.show_picker(&name),
                None => self.host.log("picker: refused: a file input needs an id"),
            }
            return true;
        }
        // A date or time control's press opens the platform's picker; where
        // none opens (desktop Linux, Windows) it has no default action.
        if matches!(
            exact_kernel::ControlKind::of(node.node_type, node.props),
            Some(
                exact_kernel::ControlKind::Date
                    | exact_kernel::ControlKind::Time
                    | exact_kernel::ControlKind::DateTimeLocal
            )
        ) {
            if self.date_picks() {
                self.pick(id);
            }
            return true;
        }
        // A select's press opens its menu (D7).
        if node.props.str(PropId::Type) == Some("select") {
            self.open_menu(id, false);
            return true;
        }
        // A radio checks, and only checks (x2apps survey #2).
        if exact_kernel::ControlKind::of(node.node_type, node.props)
            == Some(exact_kernel::ControlKind::Radio)
        {
            self.check_radio(id, now_ms);
            return true;
        }
        let bound = node.props.bool(PropId::Checked);
        let on = !bound
            .or_else(|| self.controls.get(&id).copied())
            .unwrap_or(false);
        if bound.is_none() {
            self.controls.insert(id, on);
        }
        self.dirty = true;
        // HTML checks the control before click, then emits input and change.
        self.defer_role_recovery(|p| {
            let mut dispatched = p.dispatch_control_press(press, now_ms, mouse_click);
            for (event, kind) in [
                (Event::Input(on.into()), EventKind::Input),
                (Event::Change(on.into()), EventKind::Change),
            ] {
                if let Some(e) = dispatched.then(|| p.blur_disabled_now()).flatten() {
                    eprintln!("exact: {e}");
                }
                if p.host.runner().handlers_of(id).contains(&kind) {
                    if let Some(e) = p.host.dispatch_at(id, event, now_ms) {
                        eprintln!("exact: {e}");
                    }
                    dispatched = true;
                }
            }
            if dispatched {
                if let Some(e) = p.after_commit() {
                    eprintln!("exact: {e}");
                }
            }
        });
        true
    }

    pub(super) fn dispatch_control_press(
        &mut self,
        target: Option<ViewId>,
        now_ms: f64,
        mouse_click: bool,
    ) -> bool {
        let Some(target) = target else {
            return false;
        };
        if mouse_click {
            self.dispatch_press(target, now_ms, true);
            return true;
        }
        let sample = self.press_point.take();
        let press = pointer::press_event(sample, self.modifiers());
        if let Some(e) = self.host.dispatch_at(target, press, now_ms) {
            eprintln!("exact: {e}");
        }
        true
    }

    /// A control's value set as the platform would on a choice or a
    /// release (LLP 1069.001 D4, D9): HTML's `input` then `change`, each
    /// where the node hears it; the runner's refusal (a value no option
    /// has) is the error.
    pub(crate) fn set_control_value(&mut self, id: ViewId, value: &str) -> Result<String, String> {
        let node = self.host.kernel().node(id).ok_or(format!("no view {id}"))?;
        if node.props.bool(PropId::Disabled) == Some(true) {
            return Err(format!("view {id} is disabled"));
        }
        // A radio takes `true`, checked as a click checks it; HTML has no
        // way to uncheck one but checking another (x2apps survey #2).
        if self.is_radio(id) {
            match value {
                "true" => {
                    let now = self.host.now();
                    self.check_radio(id, now);
                }
                "false" => {
                    return Err(format!(
                        "radio {id}: a radio is unchecked by checking another of its group"
                    ))
                }
                _ => return Err(format!("radio {id} takes true, not {value:?}")),
            }
            return Ok(format!(
                "{{\"typed\":{id},\"checked\":{},\"delivery\":\"recognized\"}}",
                self.radio_checked(id)
            ));
        }
        // A checkbox (or `switch`) takes `true` or `false`, and is toggled
        // when that differs, as a click does (the web host's typeControl).
        if matches!(
            exact_kernel::ControlKind::of(node.node_type, node.props),
            Some(exact_kernel::ControlKind::Checkbox | exact_kernel::ControlKind::Switch)
        ) {
            let on = match value {
                "true" => true,
                "false" => false,
                _ => return Err(format!("checkbox {id} takes true or false, not {value:?}")),
            };
            let checked = |p: &mut Self| {
                let bound = p
                    .host
                    .kernel()
                    .node(id)
                    .and_then(|n| n.props.bool(PropId::Checked));
                bound
                    .or_else(|| p.controls.get(&id).copied())
                    .unwrap_or(false)
            };
            if checked(self) != on {
                let now = self.host.now();
                self.toggle_control(id, now);
            }
            return Ok(format!(
                "{{\"typed\":{id},\"checked\":{},\"delivery\":\"recognized\"}}",
                checked(self)
            ));
        }
        // A select takes an enabled option's value, else its one label
        // (Playwright's `selectOption`; kanban F17, shop F10).
        let mut value = value.to_owned();
        if node.props.str(PropId::Type) == Some("select") {
            let choices = self.host.kernel().select_choices(id);
            let enabled: Vec<_> = choices.iter().filter(|c| !c.disabled).collect();
            let labelled: Vec<_> = enabled.iter().filter(|c| c.label == value.trim()).collect();
            if !enabled.iter().any(|c| c.value == value) && labelled.len() == 1 {
                value = labelled[0].value.clone();
            } else if !enabled.iter().any(|c| c.value == value) {
                return Err(format!(
                    "select {id} has no enabled option {value:?}{} (options: {})",
                    if labelled.len() > 1 {
                        " (that label is on more than one option: choose by value)"
                    } else {
                        ""
                    },
                    enabled
                        .iter()
                        .map(|c| format!("{:?} {:?}", c.value, c.label))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        self.commit_control_value(id, &value, &[EventKind::Input, EventKind::Change])
    }

    /// `value` chosen at control `id`: each of `kinds`, HTML's `input` and
    /// `change` in that order, where the node hears it. An action of these
    /// that assigns what the bound value reads shows that value, an equal
    /// one too; otherwise the choice is kept until the bound value changes
    /// (LLP 1069.001 D4). The agent's answer, or the dispatch's error.
    pub(crate) fn commit_control_value(
        &mut self,
        id: ViewId,
        value: &str,
        kinds: &[EventKind],
    ) -> Result<String, String> {
        // A select's open list closes when the select commits a value; a
        // value another control commits leaves it open.
        if self.menu == Some(id) || self.select_surface() == Some(id) {
            self.close_menu();
        }
        let now = self.host.now();
        self.advance_overdue(now);
        let before = self.chosen.get(&id).cloned();
        // Watched from here: a commit of these actions that writes the value ends the watch.
        self.host.watch_value(id);
        let (error, after) = self.defer_role_recovery(|p| {
            let mut error = None;
            let mut dispatched = false;
            // What `change` carries: the value the control shows after its
            // `input`, as the web's `change` reads the element that action left.
            let mut carried = std::borrow::Cow::Borrowed(value);
            for &kind in kinds {
                let event = match kind {
                    EventKind::Input => Event::Input(value.into()),
                    _ => Event::Change((&*carried).into()),
                };
                // A control its input disabled loses the focus before its change.
                if dispatched {
                    error = error.or(p.blur_disabled_now());
                }
                if p.host.runner().handlers_of(id).contains(&kind) {
                    error = error.or(p.host.dispatch_at(id, event, now));
                    dispatched = true;
                    if kind == EventKind::Input && !p.host.values.watching(id) {
                        carried = p.bound_text(id).into();
                    }
                }
            }
            (error, p.after_commit())
        });
        let committed = !self.host.values.watching(id);
        if let Some(e) = error.or(after) {
            return Err(e);
        }
        let mut shown = self.bound_text(id);
        // A date, range or select keeps a choice its actions did not commit
        // until its bound value changes, as the web build's does
        // (`paint::control::choice`; kanban2 #5).
        if shown != value && !committed {
            self.host.watch_value(id);
            self.chosen.insert(id, (value.to_owned(), shown.clone()));
            shown = value.to_owned();
        } else {
            self.host.unwatch_value(id);
            self.chosen.remove(&id);
        }
        // A choice nothing binds shows without a commit.
        if self.chosen.get(&id) != before.as_ref() {
            self.dirty = true;
        }
        Ok(format!(
            "{{\"typed\":{id},\"value\":{},\"delivery\":\"recognized\"}}",
            {
                let mut s = String::new();
                quote(&shown, &mut s);
                s
            }
        ))
    }

    /// The open menu's rows and panel, under its select's painted box (above
    /// it when it would leave the viewport), as wide as the widest label. A
    /// menu longer than the room on either side takes the roomier and
    /// scrolls, as WinUI's `ComboBox` and Android's `Spinner` hold theirs to
    /// the window.
    pub(super) fn menu_geometry(
        &self,
    ) -> Option<(crate::paint::control::MenuPaint, display_frame::WitnessMenu)> {
        use crate::paint::control::{accent, MenuPaint, MENU_PAD};
        let id = self.menu?;
        if !self.select_list_allowed(id) {
            return None;
        }
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let b = self.boxes.iter().find(|b| b.id == id)?;
        let style = node.computed_style(exact_kernel::StyleMask::INHERITED);
        let choices = kernel.select_choices(id);
        let mut text = self.text.borrow_mut();
        let mut width = b.rect.2;
        let mut row = 0f32;
        for c in &choices {
            let p = text.paragraph(&crate::paint::text_spec(&style, &c.label), None);
            width = width.max(p.width + 32.0);
            row = row.max(p.height + 8.0);
        }
        if crate::paint::look::neutral() {
            // The look's menu row is no shorter than this (LLP 1115.000 D17).
            use exact_kernel::generated::metric::MENU_ROW_HEIGHT;
            row = row.max(crate::paint::look::px(MENU_ROW_HEIGHT, style.font_size));
        }
        let full = row * choices.len() as f32 + 2.0 * MENU_PAD;
        let (x, y, _, h) = b.rect;
        let below = y + h + 2.0;
        let (room_below, room_above) = ((self.viewport.1 - below).max(0.0), (y - 2.0).max(0.0));
        let (top, mut height) = if full <= room_below {
            (below, full)
        } else if full <= room_above {
            (y - 2.0 - full, full)
        } else if room_below >= room_above {
            (below, room_below)
        } else {
            (0.0, room_above)
        };
        // With less than a row's room on either side, the window's height.
        if height < full.min(row + 2.0 * MENU_PAD) {
            height = full.min(self.viewport.1);
        }
        let top = top.clamp(0.0, (self.viewport.1 - height).max(0.0));
        let left = x.min(self.viewport.0 - width).max(0.0);
        let offset = self.menu_scroll.clamp(0.0, full - height);
        let rect = (left, top, width, height);
        let witness = display_frame::WitnessMenu {
            select: id,
            key: node.key,
            serial: self.top.menu_serial,
            rect,
            row,
            offset,
            rows: choices
                .iter()
                .map(|c| (c.view, kernel.node(c.view).expect("choice node exists").key))
                .collect(),
        };
        let paint = MenuPaint {
            serial: self.top.menu_serial,
            rect,
            row,
            offset,
            chosen: self.menu_row.or_else(|| self.selected_row(id)),
            rows: choices.into_iter().map(|c| (c.label, c.disabled)).collect(),
            // In the select's scheme (LLP 1034 §8), else the app's.
            accent: accent(&node, node.color_scheme_dark().unwrap_or(self.brush.dark)),
            style,
        };
        Some((paint, witness))
    }

    pub(crate) fn menu_paint(&self) -> Option<crate::paint::control::MenuPaint> {
        self.menu_geometry().map(|(menu, _)| menu)
    }

    /// Activate a painted option or dismiss its list.
    pub(crate) fn menu_press(&mut self, choice: Option<exact_kernel::Choice>) -> Option<ViewId> {
        let id = self.live_painted_menu()?;
        self.close_menu();
        self.alert_close_hints(choice.as_ref().map(|_| id), 0, self.host.now());
        if let Some(choice) = choice {
            if let Err(e) = self.set_control_value(id, &choice.value) {
                self.host.log(format!("select: {e}"));
            }
        }
        Some(id)
    }

    /// Each control's painted size, which Linux reports as the other hosts
    /// do (LLP 1069.001 D3). Fixed painted widgets use the geometry their
    /// painter was designed for; fields measure the text they paint.
    pub(crate) fn size_controls(&mut self) {
        if !self.host.kernel().has_type(NodeType::Control) {
            return;
        }
        let mut sizes = Vec::new();
        // What the kernel sizes forgets what was reported for it (a switch
        // that became a checkbox).
        let mut forgotten = Vec::new();
        {
            let kernel = self.host.kernel();
            let mut text = self.text.borrow_mut();
            for id in kernel.preorder_where(&self.host.roots(), |kind, _| kind == NodeType::Control)
            {
                let Some(node) = kernel.node(id) else {
                    continue;
                };
                let Some(kind) = exact_kernel::ControlKind::of(node.node_type, node.props) else {
                    continue;
                };
                let neutral = crate::paint::look::neutral();
                // The neutral look's file field is its button and its
                // words, in the field's own type.
                if neutral && kind == exact_kernel::ControlKind::File {
                    sizes.push((id, crate::paint::neutral::file_size(&mut text, &node)));
                    continue;
                }
                if let Some(size) = fixed_painted_size(kind, node.style.control_size) {
                    sizes.push((id, size));
                    continue;
                }
                if kernel_sized(kind) {
                    forgotten.push(id);
                    continue;
                }
                // And its date fields are the kernel's size for one, the
                // browser's own control's, which the value drawn here fits.
                let bare = node.style.appearance == exact_kernel::Appearance::None;
                if neutral
                    && !bare
                    && matches!(
                        kind,
                        exact_kernel::ControlKind::Date
                            | exact_kernel::ControlKind::Time
                            | exact_kernel::ControlKind::DateTimeLocal
                    )
                {
                    forgotten.push(id);
                    continue;
                }
                // Native buttons measure synchronously through TextMeasurer before layout.
                if kind == exact_kernel::ControlKind::Button {
                    continue;
                }
                // A select fits its widest option; a date control its widest
                // painted value (LLP 1069.001 D3).
                let labels: Vec<String> = match kind {
                    exact_kernel::ControlKind::Select => kernel
                        .select_choices(id)
                        .into_iter()
                        .map(|c| c.label)
                        .collect(),
                    exact_kernel::ControlKind::Date
                    | exact_kernel::ControlKind::Time
                    | exact_kernel::ControlKind::DateTimeLocal => {
                        date_samples(&node, self.brush.dates.as_ref())
                    }
                    _ => continue,
                };
                let style = node.computed_style(exact_kernel::StyleMask::INHERITED);
                let (mut w, mut h) = (0f32, 0f32);
                for label in &labels {
                    let p = text.paragraph(&crate::paint::text_spec(&style, label), None);
                    w = w.max(p.width);
                    h = h.max(p.height);
                }
                if bare {
                    // Only the value is painted; padding and border belong to the author's box.
                    let height = if h == 0.0 {
                        style
                            .line_height
                            .resolve(style.font_size)
                            .unwrap_or(style.font_size * 1.2)
                    } else {
                        h
                    };
                    // The intrinsic-size API requires positive dimensions, even with no options.
                    sizes.push((id, (w.ceil().max(1.0), height.ceil().max(1.0))));
                    continue;
                }
                if neutral {
                    // The look's select, as the page's sheet sizes it (LLP
                    // 1115.000 D17): the control's line round its widest
                    // option, a field's padding before it and room for the
                    // caret after, on the select's own line.
                    use crate::paint::look::{number, px};
                    use exact_kernel::generated::metric;
                    let em = style.font_size;
                    let line = px(metric::CONTROL_LINE, em);
                    let inline = px(metric::FIELD_PADDING_INLINE, em)
                        + px(metric::SELECT_PADDING_END, em)
                        + 2.0 * line;
                    let high = number(metric::SELECT_LINE_HEIGHT) * em + 2.0 * line;
                    sizes.push((id, ((w + inline).ceil(), high)));
                    continue;
                }
                // Material's filled field round the text and its trailing icon.
                if h == 0.0 {
                    h = style.font_size * 1.2;
                }
                let size = node.style.control_size;
                let high = (h + 2.0 * crate::paint::material::inset_for(size))
                    .max(crate::paint::material::height_for(size));
                sizes.push((
                    id,
                    (
                        (w + crate::paint::material::with_icon_for(size)).ceil(),
                        high.ceil(),
                    ),
                ));
            }
        }
        let reports = (sizes.into_iter().map(|(id, size)| (id, Some(size))))
            .chain(forgotten.into_iter().map(|id| (id, None)));
        for (id, size) in reports {
            if let Some(e) = self.host.set_intrinsic(id, size) {
                self.host.log(e);
            }
        }
    }
}

/// What a date control may show, to fit the widest: HTML's widest values,
/// in the device's writing where its shell told it (`paint/dates.rs`), with
/// the seconds where the value or its `step` has them, and its own value.
fn date_samples(
    node: &exact_kernel::NodeRef<'_>,
    dates: Option<&crate::paint::dates::Dates>,
) -> Vec<String> {
    let kind = node.props.str(PropId::Type).unwrap_or("date");
    let value = node.props.str(PropId::Value).unwrap_or("");
    let step = node
        .props
        .str(PropId::Step)
        .and_then(|s| s.parse::<f64>().ok());
    let seconds =
        step.is_some_and(|s| s % 60.0 != 0.0) || value.len() > "00:00".len() && kind == "time";
    let clock = |h: u32| match seconds {
        true => format!("{h:02}:58:58"),
        false => format!("{h:02}:58"),
    };
    let mut samples: Vec<String> = match kind {
        "date" => (1..=12).map(|m| format!("2000-{m:02}-28")).collect(),
        "time" => vec![clock(11), clock(23)],
        _ => (1..=12)
            .flat_map(|m| [11, 23].map(|h| format!("2000-{m:02}-28T{}", clock(h))))
            .collect(),
    };
    samples.push(value.to_string());
    for s in &mut samples {
        if let Some(shown) = dates.and_then(|d| d.show(kind, s)) {
            *s = shown;
        }
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::fixed_painted_size;
    use exact_kernel::ControlKind;

    #[test]
    fn mouse_picker_and_menu_defaults_read_the_press_commit() {
        use super::*;
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        for kind in ["date", "time", "datetime-local", "select"] {
            for mutation in ["value", "disable", "remove"] {
                for feedback in ["", "-exact-press-opacity=0.5"] {
                    let (before, after) = match kind {
                        "date" => ("2026-10-19", "2026-10-20"),
                        "time" => ("10:00", "11:00"),
                        "datetime-local" => ("2026-10-19T10:00", "2026-10-20T11:00"),
                        _ => ("first", "second"),
                    };
                    let (tag, children) = if kind == "select" {
                        ("select".into(), "\n          option \"First\" value=\"first\"\n          option \"Second\" value=\"second\"")
                    } else {
                        (format!("input type=\"{kind}\""), "")
                    };
                    let source = format!(
                        r#"component App
  state value = "{before}"
  state disabled = false
  state showing = true
  state presses = 0
  action pressed
    presses = presses + 1
    value = "{after}"
    disabled = {disable}
    showing = {show}
  view
    column width=300 height=200
      if showing
        {tag} testId="control" width=160 height=40 value=value disabled=disabled press=pressed {feedback}{children}
"#,
                        disable = mutation == "disable",
                        show = mutation != "remove"
                    );
                    let (mut p, error) = Presenter::boot_with(
                        &crate::test_plan(&source),
                        (),
                        (300., 200.),
                        1.,
                        PathBuf::new(),
                        PainterChoice::Cpu,
                    )
                    .unwrap();
                    assert!(error.is_none(), "{error:?}");
                    p.agent = true;
                    let k = p.host.kernel();
                    let control = k.node_by_key(k.find_by_test_id("control")[0]).unwrap().id;
                    let (x, y, w, h) = p.rect_of(control).unwrap();
                    p.pointer_down(x + w / 2., y + h / 2., 0.).unwrap();
                    p.pointer_up(x + w / 2., y + h / 2., 1.).unwrap();
                    let held = p
                        .host
                        .runner()
                        .device_holds()
                        .iter()
                        .find(|h| h.node == Some(control))
                        .map(|h| {
                            serde_json::from_str::<serde_json::Value>(&h.args).unwrap()["value"]
                                .as_str()
                                .unwrap()
                                .to_string()
                        });
                    actual.push((
                        kind,
                        mutation,
                        feedback,
                        p.menu,
                        held,
                        p.host.runner().slot("presses").cloned(),
                    ));
                    let opens = mutation == "value";
                    expected.push((
                        kind,
                        mutation,
                        feedback,
                        (opens && kind == "select").then_some(control),
                        (opens && kind != "select").then(|| after.to_string()),
                        Some(exact_runner::Value::Number(1.)),
                    ));
                }
            }
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn mouse_control_defaults_keep_press_order_and_focus() {
        use super::*;
        let mut actual = Vec::new();
        let mut expected = Vec::new();
        for kind in [
            "range",
            "radio",
            "checkbox",
            "select",
            "file",
            "date",
            "time",
            "datetime-local",
            "link",
        ] {
            for own in [true, false] {
                for feedback in ["", "-exact-press-opacity=0.5"] {
                    let handler = if own { "press=pressed" } else { "" };
                    let (tag, children) = match kind {
                        "select" => (
                            "select".to_string(),
                            "\n          option \"First\" value=\"first\"",
                        ),
                        "link" => ("button href=\"#next\"".to_string(), ""),
                        _ => (format!("input type=\"{kind}\""), ""),
                    };
                    let changes = matches!(kind, "range" | "radio" | "checkbox");
                    let events = if changes {
                        "input=edited change=changed"
                    } else {
                        ""
                    };
                    let value_type = match kind {
                        "checkbox" => "bool",
                        "range" => "number",
                        _ => "string",
                    };
                    let source = format!(
                        r#"component App
  state ready = false
  state seen = ""
  action pressed
    seen = `${{seen}}press `
    ready = true
  action edited(v: {value_type})
    seen = `${{seen}}input `
  action changed(v: {value_type})
    seen = `${{seen}}change `
  view
    column width=300 height=200
      box width=200 height=80 press=pressed {feedback}
        {tag} id="control" testId="control" width=160 height=40 {handler} {feedback} {events}{children}
      input testId="editor" autofocus=ready width=100 height=40
      text seen testId="seen"
"#
                    );
                    let (mut p, error) = Presenter::boot_with(
                        &crate::test_plan(&source),
                        (),
                        (300., 200.),
                        1.,
                        PathBuf::new(),
                        PainterChoice::Cpu,
                    )
                    .unwrap();
                    assert!(error.is_none(), "{error:?}");
                    p.agent = true;
                    let id = |p: &Presenter<()>, name| {
                        let k = p.host.kernel();
                        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
                    };
                    let control = id(&p, "control");
                    let editor = id(&p, "editor");
                    let (x, y, w, h) = p.rect_of(control).unwrap();
                    p.pointer_down(x + w * 0.75, y + h / 2., 1.).unwrap();
                    p.pointer_up(x + w * 0.75, y + h / 2., 2.).unwrap();
                    let seen = p
                        .host
                        .kernel()
                        .node(id(&p, "seen"))
                        .unwrap()
                        .props
                        .str(PropId::Text)
                        .unwrap()
                        .to_string();
                    let check_focus = own || kind == "link";
                    actual.push((kind, own, feedback, seen, p.focus().filter(|_| check_focus)));
                    let events = match kind {
                        "range" => "input change press ",
                        "checkbox" | "radio" => "press input change ",
                        "link" if !own => "",
                        _ => "press ",
                    };
                    expected.push((
                        kind,
                        own,
                        feedback,
                        events.to_string(),
                        check_focus.then_some(if own { editor } else { control }),
                    ));
                }
            }
        }
        assert_eq!(actual, expected);
    }

    /// Where no picker opens (desktop Linux, Windows), a press on a date or
    /// time control has no default action: it is no checkbox to toggle.
    #[test]
    fn a_date_or_time_press_without_a_picker_does_nothing() {
        use super::*;
        let source = r#"component App
  state seen = ""
  action edited(v)
    seen = `${seen}input `
  action changed(v)
    seen = `${seen}change `
  view
    column
      input type="date" testId="day" value="2026-10-19" input=edited change=changed width=160 height=40
      input type="time" testId="at" value="10:00" change=changed width=160 height=40
      input type="datetime-local" testId="when" value="2026-10-19T10:00" change=changed width=160 height=40
      text seen testId="seen"
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (300., 300.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.agent = false;
        assert!(!p.date_picks());
        let id = |p: &Presenter<()>, name| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        for (i, name) in ["day", "at", "when"].into_iter().enumerate() {
            let (x, y, w, h) = p.rect_of(id(&p, name)).unwrap();
            let t = 1000. * i as f64;
            p.pointer_down(x + w / 2., y + h / 2., t + 1.).unwrap();
            p.pointer_up(x + w / 2., y + h / 2., t + 2.).unwrap();
        }
        let k = p.host.kernel();
        let seen = k.node(id(&p, "seen")).unwrap().props.str(PropId::Text);
        assert_eq!((seen, &p.controls), (Some(""), &BTreeMap::new()));
    }

    #[test]
    fn fixed_controls_report_the_geometry_linux_paints() {
        let medium = exact_kernel::ControlSize::Medium;
        assert_eq!(
            fixed_painted_size(ControlKind::Checkbox, medium),
            Some((13.0, 13.0))
        );
        assert_eq!(
            fixed_painted_size(ControlKind::Radio, medium),
            Some((13.0, 13.0))
        );
        assert_eq!(
            fixed_painted_size(ControlKind::Switch, medium),
            Some((38.0, 22.0))
        );
        assert_eq!(
            fixed_painted_size(ControlKind::File, medium),
            Some((13.0, 13.0))
        );
        assert_eq!(
            fixed_painted_size(ControlKind::Range, medium),
            Some((129.0, 16.0))
        );
        assert_eq!(fixed_painted_size(ControlKind::Select, medium), None);
        assert_eq!(fixed_painted_size(ControlKind::Date, medium), None);
        assert_eq!(fixed_painted_size(ControlKind::Time, medium), None);
        assert_eq!(fixed_painted_size(ControlKind::DateTimeLocal, medium), None);
        assert_eq!(
            fixed_painted_size(ControlKind::Progress, medium),
            None,
            "the kernel's 20 × 20"
        );
        assert_eq!(
            fixed_painted_size(ControlKind::ProgressBar, medium),
            None,
            "the kernel's `10em` by `1em`, under the plan's `width: 100%`"
        );
        assert_eq!(
            fixed_painted_size(ControlKind::Range, exact_kernel::ControlSize::Small),
            Some((129.0, 14.0))
        );
        assert_eq!(
            fixed_painted_size(ControlKind::Checkbox, exact_kernel::ControlSize::Large),
            Some((14.625, 14.625))
        );
    }

    /// LLP 1069.001, amended 2026-10-07: a progress is painted as one still
    /// frame of UIKit's spokes in its `color`, centred in its box, and a
    /// press on it is its ancestor's, as on a box.
    #[test]
    fn a_progress_paints_still_spokes_in_its_color_and_takes_no_press() {
        let app = "component App\n  view\n    column width=100 height=100 background-color=\"#ffffff\" align-items=\"flex-start\"\n      progress testId=\"spin\" width=40 height=40 color=\"#ff0000\"\n";
        let (mut p, error) = super::Presenter::boot_with(
            &crate::test_plan(app),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            super::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let spin = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("spin")[0]).unwrap().id
        };
        let (x, y, w, h) = p.rect_of(spin).unwrap();
        assert_eq!((w, h), (40.0, 40.0));
        let mut at = |dx: f32, dy: f32| {
            let c = p
                .frame()
                .pixel((x + dx) as u32, (y + dy) as u32)
                .unwrap()
                .demultiply();
            [c.red(), c.green(), c.blue()]
        };
        assert_eq!(at(20.0, 4.0), [0xff, 0, 0], "the top spoke, at full ink");
        assert_eq!(at(20.0, 20.0), [0xff, 0xff, 0xff], "the centre is clear");
        assert_eq!(at(2.0, 2.0), [0xff, 0xff, 0xff], "the corners are clear");
        let now = p.host().now();
        assert!(
            !p.toggle_control(spin, now),
            "a press passes to its ancestor"
        );
        assert_eq!(
            p.type_text(spin, "50"),
            Err(format!("view {spin} is not an input"))
        );
    }

    /// LLP 1116 D8: a determinate progress is painted as UIKit's progress
    /// view: a 4 px track across its box, centred, filled with the accent
    /// to its value; as wide as its column and `1em` tall (LLP 1115.000
    /// D10.2: 160 by 16 before, HTML's box); a press is its ancestor's.
    #[test]
    fn a_progress_bar_paints_its_value_in_the_accent_and_takes_no_press() {
        let app = "component App\n  view\n    column width=200 height=100 background-color=\"#ffffff\" align-items=\"flex-start\"\n      progress testId=\"bar\" value=3 max=4 accent-color=\"#ff0000\"\n";
        let (mut p, error) = super::Presenter::boot_with(
            &crate::test_plan(app),
            (),
            (200., 100.),
            1.,
            std::path::PathBuf::new(),
            super::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let bar = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("bar")[0]).unwrap().id
        };
        let (x, y, w, h) = p.rect_of(bar).unwrap();
        assert_eq!((w, h), (200.0, 16.0));
        let mut at = |dx: f32, dy: f32| {
            let c = p
                .frame()
                .pixel((x + dx) as u32, (y + dy) as u32)
                .unwrap()
                .demultiply();
            [c.red(), c.green(), c.blue()]
        };
        assert_eq!(at(60.0, 8.0), [0xff, 0, 0], "filled to three quarters");
        assert_eq!(at(140.0, 8.0), [0xff, 0, 0], "of 200: to 150");
        let rest = at(180.0, 8.0);
        assert!(rest[0] < 0xff && rest[0] == rest[1], "the track: {rest:?}");
        assert_eq!(at(60.0, 2.0), [0xff, 0xff, 0xff], "above the track");
        let now = p.host().now();
        assert!(
            !p.toggle_control(bar, now),
            "a press passes to its ancestor"
        );
    }
}

#[cfg(test)]
#[path = "material_tests.rs"]
pub(super) mod material_tests;

#[cfg(test)]
#[path = "material_type_tests.rs"]
mod material_type_tests;

#[cfg(test)]
#[path = "range_tests.rs"]
pub(super) mod range_tests;

#[cfg(test)]
#[path = "select_tests.rs"]
mod select_tests;

#[cfg(test)]
#[path = "material_touch_tests.rs"]
mod material_touch_tests;

#[cfg(test)]
#[path = "material_switch_tests.rs"]
mod material_switch_tests;

#[cfg(test)]
#[path = "accent_tests.rs"]
mod accent_tests;
