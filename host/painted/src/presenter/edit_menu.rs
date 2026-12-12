//! The shell's text menu uses the same editing operations as keyboard shortcuts.
use super::*;
use crate::surfaces::controls::disabled_control;
use exact_kernel::NodeKey;
use exact_runner::{FieldSelection, InputDetails};

/// Standard commands in a desktop text editor's context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum EditAction {
    /// Restore the preceding edit.
    Undo = 1,
    /// Reapply the last undone edit.
    Redo,
    /// Copy the selection and remove it.
    Cut,
    /// Copy the selection.
    Copy,
    /// Insert clipboard text at the selection.
    Paste,
    /// Remove the selection.
    Delete,
    /// Select the whole value.
    SelectAll,
}

/// A menu for one live field and selection. Its commands cannot migrate to
/// another allocation, value, or selection while the shell opens the menu.
#[derive(Clone, Debug)]
pub struct EditMenu {
    key: NodeKey,
    value: String,
    selection: FieldSelection,
    enabled: u16,
    /// Whether Paste can deliver clipboard files to an authored listener.
    pub paste_files: bool,
    /// Menu anchor in logical viewport coordinates.
    pub point: (f32, f32),
}
impl EditMenu {
    /// Whether the field permits this command. The shell also checks whether
    /// the clipboard offers content before enabling Paste.
    pub fn enabled(&self, action: EditAction) -> bool {
        self.enabled & (1 << action as u32) != 0
    }
}

impl<D: DataSource> Presenter<D> {
    /// A secondary click's context menu on hosts without a native text-editing
    /// menu (Linux). Authored `contextmenu` handlers bubble with cancellation
    /// and `stopPropagation`; the nearest `contextPopover` opens at `point`
    /// unless the node is inert, while `preventDefault()` suppresses only the
    /// host's default menu.
    pub fn context_menu_at_point(&mut self, point: (f32, f32)) {
        if self.shape_surface_open() {
            return;
        }
        if let Some(id) = self.hit(point.0, point.1) {
            let _ = self.context_menu_default(id, point, true);
        }
    }

    /// A secondary click's default menu. Authored context menus and handlers
    /// run first; disabled, covered and hosted fields have no painted-field menu.
    pub fn edit_menu_at(&mut self, point: (f32, f32)) -> Option<EditMenu> {
        if self.shape_surface_open() {
            return None;
        }
        let id = self.hit(point.0, point.1)?;
        self.open_edit_menu(id, point, true)
    }

    pub(super) fn agent_contextmenu_at(&mut self, point: (f32, f32)) -> Result<(), String> {
        if self.shape_surface_open() {
            return Ok(());
        }
        if let Some(id) = self.hit(point.0, point.1) {
            if self.context_menu_default(id, point, true) {
                // The desktop agent runs headless: it cannot show a native menu.
                return Err("native text editing menu is unavailable through the agent".into());
            }
        }
        Ok(())
    }

    /// Handle the context-menu key or Shift+F10 on hosts without a native
    /// text-editing menu (Linux). `false` leaves the key to the ordinary path.
    pub fn context_menu_key(&mut self, code: &str, key: &str, repeat: bool) -> bool {
        self.context_menu_key_inner(code, key, repeat, false).0
    }

    /// Handle the context-menu key or Shift+F10, including key handlers and
    /// their cancellation. `false` leaves the key to the ordinary input path.
    pub fn edit_menu_key(
        &mut self,
        code: &str,
        key: &str,
        repeat: bool,
    ) -> (bool, Option<EditMenu>) {
        self.context_menu_key_inner(code, key, repeat, true)
    }

    fn context_menu_key_inner(
        &mut self,
        code: &str,
        key: &str,
        repeat: bool,
        native_edit: bool,
    ) -> (bool, Option<EditMenu>) {
        let held = self.modifiers();
        let asks = key == "ContextMenu" || (key == "F10" && held.shift);
        if !asks || held.ctrl || held.alt || held.meta || self.shape_surface_open() {
            return (false, None);
        }
        let Some(id) = self.focus else {
            return (false, None);
        };
        if self.top_inert(id) {
            return (false, None);
        }
        let now = self.host.now();
        let mark = self.hatch_key_mark();
        self.hold_input(self.focus);
        self.key_shows_ring(key);
        if self.shortcut(key, code, repeat, now) {
            self.hatch_key(mark, key, code, true, repeat);
            return (true, None);
        }
        let (error, prevented) = self.key_event(EventKind::Key, key, code, repeat, now);
        if let Some(error) = error {
            self.host.log(error);
        }
        let menu = if prevented || repeat || self.focus != Some(id) {
            None
        } else {
            let rect = if self.menu_field(id) {
                self.caret_frame().or_else(|| self.rect_of(id))
            } else {
                self.rect_of(id)
            };
            rect.and_then(|r| {
                let point = (r.0, r.1 + r.3);
                if native_edit {
                    self.open_edit_menu(id, point, false)
                } else {
                    let _ = self.context_menu_default(id, point, false);
                    None
                }
            })
        };
        self.hatch_key(mark, key, code, true, repeat);
        (true, menu)
    }

    fn menu_field(&self, id: ViewId) -> bool {
        self.host.kernel().node(id).is_some_and(|n| {
            n.node_type == NodeType::TextInput
                && !crate::fields::hosts(&n)
                && !disabled_control(&n)
                && self.focus_refusal(id).is_none()
        })
    }

    fn open_edit_menu(&mut self, id: ViewId, point: (f32, f32), mouse: bool) -> Option<EditMenu> {
        if !self.context_menu_default(id, point, mouse) {
            return None;
        }
        let key = self.host.kernel().node(id)?.key;
        let now = self.host.now();
        if let Some(error) = self.set_focus(Some(id), now) {
            self.host.log(error);
        }
        if self.focus != Some(id) || !self.input_live(key) || !self.menu_field(id) {
            return None;
        }
        if mouse {
            let value = self.field_text(id);
            let selection = self.field_selection(id);
            let field_point = self
                .boxes
                .iter()
                .find(|b| b.id == id)
                .map_or(point, |b| b.field_point(point.0, point.1));
            let hit = self
                .current_field(id, &value)
                .and_then(|f| f.hit(field_point.0, field_point.1));
            if selection.start == selection.end
                || hit.is_none_or(|c| c.offset < selection.start || c.offset > selection.end)
            {
                self.press_field(id, point.0, point.1);
            }
        }
        Some(self.make_edit_menu(id, point))
    }

    /// Dispatch authored `contextmenu` handlers and `contextPopover` for `id`,
    /// reporting whether the native text-editing default menu is still needed.
    /// Handlers get `point` from each listener's own content box (or `(0, 0)`
    /// offsets with the viewport point when a listener has no painted box, such
    /// as a `visibility="hidden"` inline ancestor): DOM `button` 2 for a
    /// secondary click and 0 for the keyboard menu key, with `buttons` 0.
    fn context_menu_default(&mut self, id: ViewId, point: (f32, f32), mouse: bool) -> bool {
        self.defer_role_recovery(|p| p.context_menu_default_inner(id, point, mouse))
    }

    fn context_menu_default_inner(&mut self, id: ViewId, point: (f32, f32), mouse: bool) -> bool {
        let Some(node) = self.host.kernel().node(id) else {
            return false;
        };
        let key = node.key;
        let now = self.host.now();
        // Snapshot the context path before any handler changes the tree.
        let mut path = Vec::new();
        let mut at = Some(id);
        let mut popover = None;
        while let Some(node) = at.and_then(|id| self.host.kernel().node(id)) {
            if node.props.bool(PropId::Disabled) == Some(true) {
                break;
            }
            if popover.is_none() {
                popover = node
                    .props
                    .str(PropId::ContextPopover)
                    .filter(|s| !s.is_empty())
                    .map(|s| (node.key, s.to_owned()));
            }
            if self
                .host
                .runner()
                .handlers_of(node.id)
                .contains(&EventKind::Contextmenu)
            {
                path.push((node.key, node.id));
            }
            at = node.parent;
        }
        // Each record is captured at `point` before handlers run: an earlier
        // handler may move or hide a later listener.
        let path: Vec<_> = path
            .into_iter()
            .map(|(key, view)| {
                let record = if mouse {
                    self.pointer_record_or_client(view, point.0, point.1, 2, 0)
                } else {
                    self.pointer_record_with_contact_or_client(
                        view,
                        point.0,
                        point.1,
                        0,
                        0,
                        (PointerKind::Mouse, 1, false),
                    )
                };
                (key, record)
            })
            .collect();
        let mut prevented = false;
        for (key, record) in path {
            let Some(node) = self.host.kernel().node_by_key(key) else {
                continue;
            };
            let from = self.commands.len();
            let event = record.map_or(Event::Contextmenu, Event::ContextmenuAt);
            let error = self.host.dispatch_at(node.id, event, now);
            if let Some(error) = error.or(self.after_commit()) {
                self.host.log(error);
            }
            prevented |= self.prevented_since(from);
            let queued = self.commands.len();
            self.commands.retain(|c| c.name != "stopPropagation");
            if self.commands.len() != queued {
                break;
            }
        }
        if self.top_inert(id) || self.host.route_visibility(id).1 {
            return false;
        }
        if let Some((invoker_key, name)) = popover {
            if let Some(invoker) = self.host.kernel().node_by_key(invoker_key) {
                if !self.top_inert(invoker.id) && !self.host.route_visibility(invoker.id).1 {
                    self.present(
                        self.element(&name),
                        &name,
                        Some(invoker.id),
                        Some(point),
                        top::SurfaceOpen::Popover,
                        now,
                    );
                }
            }
            return false;
        }
        if prevented {
            return false;
        }
        self.input_live(key) && self.menu_field(id)
    }

    fn make_edit_menu(&self, id: ViewId, point: (f32, f32)) -> EditMenu {
        let node = self.host.kernel().node(id).expect("a checked live field");
        let value = self.field_text(id);
        let selection = self.field_selection(id);
        let editable = node.props.bool(PropId::Editable) != Some(false);
        let selected = selection.start != selection.end;
        let copy = selected
            && node.props.str(PropId::Type) != Some("password")
            && self.clipboard.is_some();
        let mut enabled = 0;
        for (action, yes) in [
            (
                EditAction::Undo,
                editable && self.field_history.available(id, &value, false),
            ),
            (
                EditAction::Redo,
                editable && self.field_history.available(id, &value, true),
            ),
            (EditAction::Cut, editable && copy),
            (EditAction::Copy, copy),
            (EditAction::Paste, editable && self.clipboard.is_some()),
            (EditAction::Delete, editable && selected),
            (
                EditAction::SelectAll,
                !value.is_empty()
                    && (selection.start != 0 || selection.end != field::utf16_len(&value)),
            ),
        ] {
            if yes {
                enabled |= 1 << action as u32;
            }
        }
        EditMenu {
            key: node.key,
            value,
            selection,
            enabled,
            paste_files: self.clipboard_listener(id, EventKind::Paste).is_some(),
            point,
        }
    }

    /// Whether the menu still describes the focused text field and selection.
    pub fn edit_menu_valid(&self, menu: &EditMenu) -> bool {
        if self.shape_surface_open() || !self.input_live(menu.key) {
            return false;
        }
        self.host.kernel().node_by_key(menu.key).is_some_and(|n| {
            self.focus == Some(n.id)
                && self.menu_field(n.id)
                && self.field_text(n.id) == menu.value
                && self.field_selection(n.id) == menu.selection
        })
    }

    /// Execute a selected command through its normal cancelable editing path.
    pub fn edit_menu_action(&mut self, menu: &EditMenu, action: EditAction) {
        if !self.edit_menu_valid(menu) {
            return;
        }
        let id = self.host.kernel().node_by_key(menu.key).unwrap().id;
        if !self.make_edit_menu(id, menu.point).enabled(action) {
            return;
        }
        let now = self.host.now();
        match action {
            EditAction::Undo | EditAction::Redo => {
                self.history_action(id, action == EditAction::Redo, now);
            }
            EditAction::Cut | EditAction::Copy | EditAction::Paste | EditAction::SelectAll => {
                let key = match action {
                    EditAction::Cut => "x",
                    EditAction::Copy => "c",
                    EditAction::Paste => "v",
                    _ => "a",
                };
                self.clipboard_action(id, key, now);
            }
            EditAction::Delete => {
                let (next, selection) = field::replace(&menu.value, menu.selection, "");
                if let Some(error) = self.edit_field(
                    id,
                    next,
                    field::EditSelection::Presenter(selection),
                    now,
                    InputDetails {
                        input_type: "deleteContentForward".into(),
                        data: None,
                        cancelable: true,
                        is_composing: false,
                    },
                ) {
                    self.host.log(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    struct Memory(Rc<RefCell<String>>);
    impl clipboard::Clipboard for Memory {
        fn read_text(&mut self) -> Result<Option<String>, String> {
            Ok(Some(self.0.borrow().clone()))
        }
        fn write_text(&mut self, text: &str) -> Result<(), String> {
            *self.0.borrow_mut() = text.into();
            Ok(())
        }
    }
    fn fixture(extra: &str, attrs: &str) -> (Presenter<()>, ViewId, Rc<RefCell<String>>) {
        let source = format!("component App\n{extra}  view\n    column\n      input value=\"café 界 🦀\" testId=\"editor\" width=300 height=48 appearance=\"none\" {attrs}\n");
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(&source),
            (),
            (400., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let k = p.host.kernel();
        let id = k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id;
        let clipboard = Rc::new(RefCell::new("paste 🦀".into()));
        p.set_clipboard(Box::new(Memory(clipboard.clone())));
        p.set_focus(Some(id), 0.);
        p.frame();
        (p, id, clipboard)
    }
    fn menu(p: &mut Presenter<()>) -> EditMenu {
        let (handled, menu) = p.edit_menu_key("ContextMenu", "ContextMenu", false);
        assert!(handled);
        menu.expect("an enabled field has an editing menu")
    }
    fn command(p: &mut Presenter<()>, action: EditAction) {
        let menu = menu(p);
        assert!(menu.enabled(action), "{action:?}");
        p.edit_menu_action(&menu, action);
    }

    #[test]
    fn menu_edits_preserve_unicode_and_share_clipboard_and_undo() {
        let (mut p, id, clipboard) = fixture("", "");
        let original = p.field_text(id);
        let first = menu(&mut p);
        assert!(!first.enabled(EditAction::Copy));
        assert!(!first.enabled(EditAction::Delete));
        assert!(!first.enabled(EditAction::Undo));
        command(&mut p, EditAction::SelectAll);
        command(&mut p, EditAction::Copy);
        assert_eq!(*clipboard.borrow(), original);
        command(&mut p, EditAction::Cut);
        assert_eq!(p.field_text(id), "");
        command(&mut p, EditAction::Undo);
        assert_eq!(p.field_text(id), original);
        assert_eq!(p.field_selection(id).end, field::utf16_len(&original));
        command(&mut p, EditAction::Redo);
        assert_eq!(p.field_text(id), "");
        *clipboard.borrow_mut() = "paste 🦀".into();
        command(&mut p, EditAction::Paste);
        assert_eq!(p.field_text(id), "paste 🦀");
        command(&mut p, EditAction::SelectAll);
        command(&mut p, EditAction::Delete);
        assert_eq!(p.field_text(id), "");
        assert_eq!(
            *clipboard.borrow(),
            "paste 🦀",
            "Delete must not change the clipboard"
        );
        command(&mut p, EditAction::Undo);
        assert_eq!(p.field_text(id), "paste 🦀");
    }

    #[test]
    fn menus_respect_readonly_password_disabled_and_stale_selections() {
        for attrs in ["readonly=true", "type=\"password\"", "disabled=true", ""] {
            let (mut p, id, clipboard) = fixture("", attrs);
            if attrs == "disabled=true" {
                assert!(p.edit_menu_at((20., 20.)).is_none());
                continue;
            }
            command(&mut p, EditAction::SelectAll);
            let menu = menu(&mut p);
            let readonly = attrs == "readonly=true";
            let password = attrs.starts_with("type=");
            assert_eq!(menu.enabled(EditAction::Copy), !password);
            assert_eq!(menu.enabled(EditAction::Cut), !readonly && !password);
            assert_eq!(menu.enabled(EditAction::Paste), !readonly);
            assert_eq!(menu.enabled(EditAction::Delete), !readonly);
            let before = p.field_text(id);
            p.mark_field(id, &before, FieldSelection::caret(0), false);
            p.edit_menu_action(&menu, EditAction::Paste);
            assert_eq!(
                p.field_text(id),
                before,
                "a stale selection cannot receive a menu command"
            );
            assert_eq!(*clipboard.borrow(), "paste 🦀");
            let fresh = p.make_edit_menu(id, (0., 0.));
            p.set_focus(None, 1.);
            assert!(!p.edit_menu_valid(&fresh));
        }
    }

    #[test]
    fn context_and_key_handlers_cancel_without_swallowing_later_keys() {
        for (blocked, attrs) in [
            (
                "  action block\n    preventDefault()\n",
                "contextmenu=block",
            ),
            (
                "  action block(key: string)\n    preventDefault()\n",
                "key=block",
            ),
        ] {
            let (mut p, id, _) = fixture(blocked, attrs);
            p.hold_modifier("ShiftLeft", true);
            let (handled, menu) = p.edit_menu_key("F10", "F10", false);
            assert!(handled);
            assert!(menu.is_none());
            p.hold_modifier("ShiftLeft", false);
            assert!(!p.edit_menu_key("KeyA", "a", false).0);
            assert_eq!(p.focus, Some(id));
        }
        let (mut p, _, _) = fixture("", "");
        p.hold_modifier("ShiftLeft", true);
        assert!(p.edit_menu_key("F10", "F10", false).1.is_some());
        assert!(p.edit_menu_key("F10", "F10", true).1.is_none());
        p.hold_modifier("ShiftLeft", false);
        assert!(!p.edit_menu_key("F10", "F10", false).0);
    }

    #[test]
    fn right_click_preserves_a_selection_inside_it_and_moves_outside_it() {
        let (mut p, id, _) = fixture("", "");
        command(&mut p, EditAction::SelectAll);
        let selection = p.field_selection(id);
        p.frame();
        let field = p.current_field(id, &p.field_text(id)).unwrap();
        let first = field.caret_frame(crate::text::field::Cursor {
            offset: 1,
            upstream: false,
        });
        let at = (first.0 + 0.1, first.1 + first.3 / 2.);
        assert!(p.edit_menu_at(at).is_some());
        assert_eq!(p.field_selection(id), selection);
        p.mark_field(
            id,
            &p.field_text(id),
            FieldSelection {
                start: 0,
                end: 1,
                ..FieldSelection::caret(0)
            },
            false,
        );
        let outside = p.edit_menu_at((250., 20.)).unwrap();
        assert!(!outside.enabled(EditAction::Copy));
        assert_eq!(
            p.field_selection(id),
            FieldSelection::at_end(&p.field_text(id))
        );
    }

    #[test]
    fn agent_contextmenu_refuses_native_editing_menus_without_moving_focus_or_selection() {
        for (focused, end) in [(false, 0), (true, 0), (true, 1)] {
            let (mut p, id, _) = fixture("", "");
            p.serve_overlays();
            if !focused {
                p.set_focus(None, 0.);
            }
            let selection = FieldSelection {
                end,
                ..FieldSelection::caret(0)
            };
            p.mark_field(id, &p.field_text(id), selection, false);
            let focus = p.focus;
            let reply: serde_json::Value = serde_json::from_str(&crate::agent::answer(
                &mut p,
                &format!(r#"{{"op":"tap","id":{id},"contextmenu":true,"at":[250,20]}}"#),
            ))
            .unwrap();
            assert!(
                reply["error"]
                    .as_str()
                    .is_some_and(|s| s.contains("native text editing menu")),
                "{reply}"
            );
            assert_eq!(p.focus, focus);
            assert_eq!(p.field_selection(id), selection);
            let menu = p.edit_menu_at((250., 20.)).unwrap();
            assert!(p.edit_menu_valid(&menu));
            assert_eq!(p.focus, Some(id));
            assert_eq!(
                p.field_selection(id),
                FieldSelection::at_end(&p.field_text(id))
            );
        }
    }

    #[test]
    fn agent_contextmenu_keeps_authored_field_menus_and_cancellation() {
        for named in [false, true] {
            let extra = format!(
                "  state opened = 0\n  action open\n    opened = opened + 1\n{}",
                if named { "" } else { "    preventDefault()\n" }
            );
            let attrs = if named {
                "contextmenu=open contextPopover=\"menu\"\n      column id=\"menu\" popover=\"auto\" role=\"menu\"\n        button \"Item\" press=open"
            } else {
                "contextmenu=open"
            };
            let (mut p, id, _) = fixture(&extra, attrs);
            p.serve_overlays();
            p.set_focus(None, 0.);
            let selection = p.field_selection(id);
            let reply: serde_json::Value = serde_json::from_str(&crate::agent::answer(
                &mut p,
                &format!(r#"{{"op":"tap","id":{id},"contextmenu":true}}"#),
            ))
            .unwrap();
            assert_eq!(reply["tapped"], id, "{reply}");
            assert_eq!(
                p.host.runner().slot("opened"),
                Some(&exact_runner::Value::Number(1.))
            );
            assert_eq!(p.surface().is_some(), named);
            assert_eq!(p.focus, None);
            assert_eq!(p.field_selection(id), selection);
        }
    }

    #[test]
    fn menu_edit_default_obeys_clipboard_and_beforeinput_cancellation() {
        for attrs in ["paste=block", "beforeinput=block"] {
            let (mut p, id, _) = fixture("  action block\n    preventDefault()\n", attrs);
            let before = p.field_text(id);
            command(&mut p, EditAction::SelectAll);
            command(&mut p, EditAction::Paste);
            assert_eq!(p.field_text(id), before, "{attrs}");
            assert!(!menu(&mut p).enabled(EditAction::Undo));
        }
    }

    #[test]
    fn context_menu_at_point_bubbles_cancels_stops_at_disabled_and_opens_popover() {
        let source = r#"component App
  state log = ""
  action onParent
    log = `${log}P`
  action onChild
    log = `${log}C`
  action onStop
    log = `${log}S`
    stopPropagation()
  action onCancel
    log = `${log}X`
    preventDefault()
  view
    column width=400 height=300 contextmenu=onParent
      column testId="bubbler" width=100 height=40 contextmenu=onChild contextPopover="menu"
        text "Bubble"
      column testId="stopper" width=100 height=40 contextmenu=onStop contextPopover="menu"
        text "Stop"
      column testId="canceler" width=100 height=40 contextmenu=onCancel contextPopover="menu"
        text "Cancel"
      button testId="disabled" disabled=true width=100 height=40 contextmenu=onChild contextPopover="menu"
        text "Off"
      column id="menu" popover="auto" role="menu"
        button "Item" press=onChild
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.serve_overlays();
        p.frame();
        let center = |p: &mut Presenter<()>, tid: &str| {
            let k = p.host.kernel();
            let id = k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id;
            let r = p.rect_of(id).unwrap();
            (r.0 + r.2 / 2., r.1 + r.3 / 2.)
        };
        let log_val = |p: &Presenter<()>| {
            p.host
                .runner()
                .slot("log")
                .and_then(|v| v.as_str())
                .expect("log string")
                .to_string()
        };

        // Bubbles child -> parent and opens contextPopover when not prevented.
        let at = center(&mut p, "bubbler");
        p.context_menu_at_point(at);
        assert_eq!(log_val(&p), "CP");
        assert!(p.surface().is_some());
        p.dismiss_surface(1.);
        assert!(p.surface().is_none());

        // stopPropagation stops parent handler while still opening the popover.
        let at = center(&mut p, "stopper");
        p.context_menu_at_point(at);
        assert_eq!(log_val(&p), "CPS");
        assert!(p.surface().is_some());
        p.dismiss_surface(2.);

        // preventDefault hides only the host's default menu, so contextPopover still opens.
        let at = center(&mut p, "canceler");
        p.context_menu_at_point(at);
        assert_eq!(log_val(&p), "CPSXP");
        assert!(p.surface().is_some());
        p.dismiss_surface(3.);
        assert!(p.surface().is_none());

        // Disabled node stops the context-menu walk.
        let at = center(&mut p, "disabled");
        p.context_menu_at_point(at);
        assert_eq!(log_val(&p), "CPSXP");
        assert!(p.surface().is_none());
    }

    #[test]
    fn preventing_contextmenu_keeps_context_popover_unless_inert_and_hides_edit_menu() {
        let source = r#"component App
  state makeInert = false
  state seen = 0
  action prevent
    seen = seen + 1
    preventDefault()
  action preventAndInert
    seen = seen + 1
    makeInert = true
    preventDefault()
  view
    column width=300 height=240
      box testId="live" width=120 height=40 contextmenu=prevent contextPopover="menu"
      box testId="inert-box" inert=makeInert width=120 height=40 contextmenu=preventAndInert contextPopover="menu"
      input testId="field" value="hello" width=120 height=40 contextmenu=prevent
      column id="menu" popover="auto" role="menu"
        button "Item" press=prevent
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (300., 240.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.serve_overlays();
        p.frame();
        let center = |p: &mut Presenter<()>, name: &str| {
            let k = p.host.kernel();
            let id = k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
            let (x, y, w, h) = p.rect_of(id).unwrap();
            (x + w / 2., y + h / 2.)
        };

        // Preventing contextmenu on a live node still opens its contextPopover.
        let at = center(&mut p, "live");
        assert!(p.edit_menu_at(at).is_none());
        assert!(p.surface().is_some());
        p.dismiss_surface(1.);
        assert!(p.surface().is_none());

        // Preventing contextmenu on a field with no contextPopover suppresses the host edit menu.
        let at = center(&mut p, "field");
        assert!(p.edit_menu_at(at).is_none());
        assert!(p.surface().is_none());

        // Making the node inert in contextmenu keeps its contextPopover shut.
        let at = center(&mut p, "inert-box");
        assert!(p.edit_menu_at(at).is_none());
        assert!(p.surface().is_none());
    }

    #[test]
    fn contextmenu_carries_its_point_from_each_listener_for_clicks_and_keys() {
        let source = r#"component App
  state log = ""
  state gone = false
  action inner(e: PointerEvent)
    log = `${log}inner ${e.button}@${e.clientX},${e.clientY} `
    if e.button == 2
      gone = true
  action outer(e: PointerEvent)
    log = `${log}outer ${e.button}@${e.offsetX},${e.offsetY} `
  view
    column width=400 height=300
      column testId="outer" width=200 height=100 padding=10 margin-top=20 contextmenu=outer display=(gone ? "none" : "flex")
        button testId="target" width=100 height=40 contextmenu=inner
          text "Target"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let view = |p: &Presenter<()>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (target, outer) = (view(&p, "target"), view(&p, "outer"));
        let (x, y, w, h) = p.rect_of(target).unwrap();
        let key_at = (x, y + h);
        let at = (x + w / 2., y + h / 2.);
        let (ox, oy, ..) = p.rect_of(outer).unwrap();
        p.set_focus(Some(target), 0.);
        assert!(p.context_menu_key("ContextMenu", "ContextMenu", false));
        p.context_menu_at_point(at);
        // Both the keyboard menu key (at bottom-left of target) and the click
        // pass their points; the click's inner handler hides the outer
        // listener, which still hears the click's record from its prior box.
        let want = format!(
            "inner 0@{},{} outer 0@{},{} inner 2@{},{} outer 2@{},{} ",
            key_at.0,
            key_at.1,
            key_at.0 - ox - 10.,
            key_at.1 - oy - 10.,
            at.0,
            at.1,
            at.0 - ox - 10.,
            at.1 - oy - 10.
        );
        assert_eq!(
            p.host.runner().slot("log").and_then(|v| v.as_str()),
            Some(want.as_str())
        );
        assert!(p.rect_of(outer).is_none(), "the outer listener is hidden");
    }

    #[test]
    fn secondary_click_on_visible_word_keeps_viewport_point_for_hidden_inline_listener() {
        let source = r#"component App
  state seen = ""
  action onMenu(e: PointerEvent)
    seen = `${e.button}@${e.clientX},${e.clientY}/${e.offsetX},${e.offsetY}`
  view
    column width=360 height=240 padding=24
      text
        text visibility="hidden" contextmenu=onMenu
          text "Visible" testId="word" visibility="visible"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (360., 240.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host.kernel();
        let word = k.node_by_key(k.find_by_test_id("word")[0]).unwrap().id;
        let (x, y, w, h) = p.rect_of(word).unwrap();
        let at = (x + w / 2., y + h / 2.);
        assert!(at.0 > 0. && at.1 > 0., "word rect must be away from origin");
        p.context_menu_at_point(at);
        let want = format!("2@{},{}/0,0", at.0, at.1);
        assert_eq!(
            p.host.runner().slot("seen").and_then(|v| v.as_str()),
            Some(want.as_str())
        );
    }

    #[test]
    fn context_menu_key_opens_popover_and_respects_key_cancel_on_non_field_focus() {
        let source = r#"component App
  state opens = 0
  state blockKey = false
  action opened
    opens = opens + 1
  action onKey(key: string)
    if blockKey
      preventDefault()
  view
    column width=400 height=200
      button testId="target" width=120 height=40 key=onKey contextmenu=opened contextPopover="menu"
        text "Target"
      column id="menu" popover="auto" role="menu"
        button "Item" press=opened
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.serve_overlays();
        p.frame();
        let target = {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id("target")[0]).unwrap().id
        };
        // Nothing focused: key passes through unhandled.
        assert!(!p.context_menu_key("ContextMenu", "ContextMenu", false));
        assert_eq!(
            p.host.runner().slot("opens"),
            Some(&exact_runner::Value::Number(0.))
        );

        // Focused button: ContextMenu opens contextPopover and fires contextmenu.
        p.set_focus(Some(target), 1.);
        assert!(p.context_menu_key("ContextMenu", "ContextMenu", false));
        assert_eq!(
            p.host.runner().slot("opens"),
            Some(&exact_runner::Value::Number(1.))
        );
        assert!(p.surface().is_some());
        p.dismiss_surface(2.);

        // Repeat press is handled but does not reopen the menu.
        assert!(p.context_menu_key("ContextMenu", "ContextMenu", true));
        assert_eq!(
            p.host.runner().slot("opens"),
            Some(&exact_runner::Value::Number(1.))
        );
        assert!(p.surface().is_none());

        // Shift+F10 also opens contextPopover on focused button.
        p.hold_modifier("ShiftLeft", true);
        assert!(p.context_menu_key("F10", "F10", false));
        p.hold_modifier("ShiftLeft", false);
        assert_eq!(
            p.host.runner().slot("opens"),
            Some(&exact_runner::Value::Number(2.))
        );
        assert!(p.surface().is_some());
        p.dismiss_surface(3.);

        // Unshifted F10 is not a context-menu key.
        assert!(!p.context_menu_key("F10", "F10", false));
    }

    #[test]
    fn edit_menu_works_inside_a_modal_dialog_and_blocks_inert_background() {
        let source = r##"component App
  state bg = "background"
  state val = "hello"
  action open
    showModal("sheet")
  action setBg(v: string)
    bg = v
  action setVal(v: string)
    val = v
  view
    column width=400 height=300 background-color="#ffffff" padding=16 gap=8
      input testId="bg" value=bg input=setBg width=200 height=36
      button "Open" press=open testId="open" height=36
      dialog id="sheet" closedby="any" aria-label="Edit" width=320 height=160 background-color="#ffffff" padding=16
        button "First" height=36
        input testId="dlg-input" value=val input=setVal width=200 height=36
"##;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let clipboard = Rc::new(RefCell::new(String::from("pasted")));
        p.set_clipboard(Box::new(Memory(clipboard)));
        p.serve_overlays();
        p.frame();
        let node_id = |p: &Presenter<()>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (open, bg, dlg) = (
            node_id(&p, "open"),
            node_id(&p, "bg"),
            node_id(&p, "dlg-input"),
        );
        let (ox, oy, ow, oh) = p.rect_of(open).unwrap();
        p.press_at(ox + ow / 2., oy + oh / 2., 1.);
        p.run_commands(|| ());
        p.frame();
        assert!(p.alert_inert());

        // Background field outside the modal dialog gets no edit menu.
        let (bx, by, bw, bh) = p.rect_of(bg).unwrap();
        assert!(p.edit_menu_at((bx + bw / 2., by + bh / 2.)).is_none());

        // Painted field inside the modal dialog opens and executes its edit menu.
        let (dx, dy, dw, dh) = p.rect_of(dlg).unwrap();
        let menu = p
            .edit_menu_at((dx + dw / 2., dy + dh / 2.))
            .expect("edit menu opens inside modal dialog");
        assert!(p.edit_menu_valid(&menu));
        p.edit_menu_action(&menu, EditAction::SelectAll);
        let selected = p
            .edit_menu_key("ContextMenu", "ContextMenu", false)
            .1
            .expect("ContextMenu key opens edit menu inside modal dialog");
        p.edit_menu_action(&selected, EditAction::Paste);
        assert_eq!(p.field_text(dlg), "pasted");
    }
}
