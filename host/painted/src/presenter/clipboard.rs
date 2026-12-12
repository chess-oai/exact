//! Desktop text editing through the shell's clipboard.
use super::*;
use crate::surfaces::controls::disabled_control;
use exact_runner::{FieldSelection, InputDetails, SelectionDirection};

/// Plain text and the document handles offered by a paste.
#[derive(Default)]
pub struct Paste {
    /// The text to offer to the field's default paste.
    pub text: Option<String>,
    /// The files to offer to an authored paste handler.
    pub files: Vec<String>,
}

/// The clipboard owned by the window's platform adapter.
pub trait Clipboard {
    /// Read Unicode text, or `None` when the clipboard contains another format.
    fn read_text(&mut self) -> Result<Option<String>, String>;
    /// Read the paste, collecting files only when an authored listener can use them.
    fn read_paste(&mut self, _with_files: bool) -> Result<Paste, String> {
        Ok(Paste {
            text: self.read_text()?,
            files: Vec::new(),
        })
    }
    /// Replace the clipboard's contents with Unicode text.
    fn write_text(&mut self, text: &str) -> Result<(), String>;
}

impl<D: DataSource> Presenter<D> {
    /// Enable desktop clipboard shortcuts for this window.
    pub fn set_clipboard(&mut self, clipboard: Box<dyn Clipboard>) {
        self.clipboard = Some(clipboard);
    }

    /// The editing chord a key is with the modifiers held: `a`, `c`, `x` or `v`.
    fn clipboard_chord(&self, name: &str) -> Option<&'static str> {
        let modifiers = self.modifiers();
        if modifiers.alt || modifiers.meta {
            return None;
        }
        if modifiers.ctrl && name.eq_ignore_ascii_case("a") {
            return Some("a");
        }
        if self.clipboard.is_none() {
            return None;
        }
        let key = name.to_ascii_lowercase();
        Some(match (key.as_str(), modifiers.ctrl, modifiers.shift) {
            ("insert", true, false) | ("c", true, _) => "c",
            ("insert", false, true) | ("v", true, _) => "v",
            ("delete", false, true) | ("x", true, _) => "x",
            _ => return None,
        })
    }

    pub(super) fn clipboard_key(&mut self, id: ViewId, name: &str, now: f64) -> bool {
        self.clipboard_chord(name)
            .is_some_and(|action| self.clipboard_action(id, action, now))
    }

    fn clipboard_event_kind(&self, name: &str) -> Option<EventKind> {
        Some(match self.clipboard_chord(name)? {
            "c" => EventKind::Copy,
            "x" => EventKind::Cut,
            "v" => EventKind::Paste,
            _ => return None,
        })
    }

    /// A copy, cut or paste chord with nothing focused: the first root's
    /// handler hears the event, a paste with what the clipboard holds, as
    /// the DOM's goes to `<body>` (docs/contract-grammar.md#clipboard).
    /// True when the handler prevented the key's default.
    pub(super) fn root_clipboard_key(&mut self, name: &str, now: f64) -> bool {
        let Some(kind) = self.clipboard_event_kind(name) else {
            return false;
        };
        let root = (self.host.roots().first().copied())
            .filter(|root| self.host.runner().handlers_of(*root).contains(&kind));
        root.is_some()
            && self
                .clipboard_event_at(kind, root, now)
                .is_some_and(|(_, prevented)| prevented)
    }

    /// A copy, cut or paste chord with a non-field focused: the nearest
    /// handler on or above the focused node hears the event, a paste with what
    /// the clipboard holds. True when a handler was dispatched.
    pub(super) fn focused_clipboard_key(&mut self, id: ViewId, name: &str, now: f64) -> bool {
        let Some(kind) = self.clipboard_event_kind(name) else {
            return false;
        };
        let Some(listener) = self.clipboard_listener(id, kind) else {
            return false;
        };
        let _ = self.clipboard_event_at(kind, Some(listener), now);
        true
    }

    /// The clipboard event `kind` at `listener`, a paste with what the
    /// clipboard holds: the paste's text and whether a handler prevented the
    /// default, or `None` when nothing follows (a clipboard that is empty or
    /// cannot be read, a dispatch that failed).
    fn clipboard_event_at(
        &mut self,
        kind: EventKind,
        listener: Option<ViewId>,
        now: f64,
    ) -> Option<(Option<String>, bool)> {
        let Paste { text, files } = if kind == EventKind::Paste {
            match self.clipboard.as_mut()?.read_paste(listener.is_some()) {
                Ok(paste) => paste,
                Err(error) => {
                    self.host.log(error);
                    return None;
                }
            }
        } else {
            Paste::default()
        };
        if kind == EventKind::Paste && text.is_none() && files.is_empty() {
            return None;
        }
        let from = self.commands.len();
        if let Some(view) = listener {
            let had_files = !files.is_empty();
            let picked: Vec<_> = files
                .into_iter()
                .filter_map(|path| match exact_data::documents::size(&path, 0) {
                    Ok(s) => Some(exact_runner::Picked::from_document(path, s.bytes, s.folder)),
                    Err(why) => {
                        self.host
                            .log(format!("paste: {path}: size could not be read: {why}"));
                        None
                    }
                })
                .collect();
            if kind == EventKind::Paste
                && had_files
                && picked.is_empty()
                && text.as_deref().unwrap_or("").is_empty()
            {
                self.host.log("paste: no file could be opened");
                return None;
            }
            let error = self.host.dispatch_at(
                view,
                Event::Clipboard(kind, text.clone().unwrap_or_default(), picked),
                now,
            );
            if let Some(error) = error.or(self.after_commit()) {
                self.host.log(error);
                return None;
            }
        }
        Some((text, self.prevented_since(from)))
    }

    pub(super) fn clipboard_listener(&self, id: ViewId, kind: EventKind) -> Option<ViewId> {
        let mut at = Some(id);
        while let Some(view) = at {
            if self.host.runner().handlers_of(view).contains(&kind) {
                return Some(view);
            }
            at = self.host.kernel().node(view).and_then(|n| n.parent);
        }
        None
    }

    pub(super) fn clipboard_action(&mut self, id: ViewId, key: &str, now: f64) -> bool {
        if key == "a" {
            let value = self.field_text(id);
            let selection = FieldSelection {
                start: 0,
                end: field::utf16_len(&value),
                direction: SelectionDirection::None,
            };
            self.mark_field(id, &value, selection, false);
            self.field_select(id, &value, selection, now);
            self.dirty = true;
            return true;
        }
        if self.clipboard.is_none() {
            return false;
        }
        let Some(node) = self.host.kernel().node(id) else {
            return true;
        };
        let readonly = node.props.bool(PropId::Editable) == Some(false);
        let password = node.props.str(PropId::Type) == Some("password");
        if (readonly && key != "c") || (password && key != "v") {
            return true;
        }
        let kind = match key {
            "c" => EventKind::Copy,
            "x" => EventKind::Cut,
            _ => EventKind::Paste,
        };
        let listener = self.clipboard_listener(id, kind);
        let Some((text, prevented)) = self.clipboard_event_at(kind, listener, now) else {
            return true;
        };
        if prevented
            || self.focus != Some(id)
            || self
                .host
                .kernel()
                .node(id)
                .is_none_or(|n| disabled_control(&n))
        {
            return true;
        }
        if kind == EventKind::Paste {
            if let Some(text) = text {
                self.paste_field(id, &text, now);
            }
            return true;
        }
        let value = self.field_text(id);
        let selection = self.field_selection(id);
        let selected =
            &value[field::byte_at(&value, selection.start)..field::byte_at(&value, selection.end)];
        if selected.is_empty() {
            return true;
        }
        if let Err(error) = self.clipboard.as_mut().unwrap().write_text(selected) {
            self.host.log(error);
            return true;
        }
        if kind == EventKind::Cut {
            let (next, after) = field::replace(&value, selection, "");
            if let Some(error) = self.edit_field(
                id,
                next,
                field::EditSelection::Presenter(after),
                now,
                InputDetails {
                    input_type: "deleteByCut".into(),
                    data: None,
                    cancelable: true,
                    is_composing: false,
                },
            ) {
                self.host.log(error);
            }
        }
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc};

    pub(in crate::presenter) struct Memory(pub(in crate::presenter) Rc<RefCell<String>>);
    impl Clipboard for Memory {
        fn read_text(&mut self) -> Result<Option<String>, String> {
            Ok(Some(self.0.borrow().clone()))
        }
        fn write_text(&mut self, text: &str) -> Result<(), String> {
            *self.0.borrow_mut() = text.into();
            Ok(())
        }
    }
    fn fixture(extra: &str, attributes: &str) -> (Presenter<()>, ViewId, Rc<RefCell<String>>) {
        let tag = if attributes.contains("type=") {
            "input"
        } else {
            "textarea"
        };
        let source = format!("component App\n{extra}  view\n    {tag} value=\"seed\" testId=\"field\" width=300 height=100 {attributes}\n");
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(&source),
            (),
            (400., 400.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let id = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("field")[0])
            .unwrap()
            .id;
        p.set_focus(Some(id), 0.);
        let text = Rc::new(RefCell::new("café\r\n🦀".into()));
        p.set_clipboard(Box::new(Memory(text.clone())));
        (p, id, text)
    }
    pub(in crate::presenter) fn chord(p: &mut Presenter<()>, key: &str) {
        let code = format!("Key{}", key.to_ascii_uppercase());
        p.hardware_key("ControlLeft", "Control", true, false);
        p.hardware_key(&code, key, true, false);
        p.hardware_key(&code, key, false, false);
        p.hardware_key("ControlLeft", "Control", false, false);
    }

    fn insert_chord(p: &mut Presenter<()>, modifier: &str, key: &str) {
        let code = format!("{modifier}Left");
        p.hardware_key(&code, modifier, true, false);
        p.hardware_key(key, key, true, false);
        p.hardware_key(key, key, false, false);
        p.hardware_key(&code, modifier, false, false);
    }

    #[test]
    fn select_all_without_a_clipboard() {
        let (mut p, id, _) = fixture("", "");
        p.clipboard = None;
        chord(&mut p, "a");
        let selection = p.field_selection(id);
        assert_eq!((selection.start, selection.end), (0, 4));
        chord(&mut p, "x");
        assert_eq!(p.field_text(id), "seed");
    }

    #[test]
    fn insert_delete_clipboard_chords_preserve_unicode_and_undo() {
        let (mut p, id, text) = fixture("", "");
        chord(&mut p, "a");
        insert_chord(&mut p, "Shift", "Insert");
        let value = "café\n🦀";
        assert_eq!(p.field_text(id), value);
        assert_eq!(p.field_selection(id), FieldSelection::caret(7));
        chord(&mut p, "a");
        insert_chord(&mut p, "Control", "Insert");
        assert_eq!(&*text.borrow(), value);
        *text.borrow_mut() = "different".into();
        insert_chord(&mut p, "Shift", "Delete");
        assert_eq!(p.field_text(id), "");
        assert_eq!(&*text.borrow(), value);
        chord(&mut p, "z");
        assert_eq!(p.field_text(id), value);
        chord(&mut p, "z");
        assert_eq!(p.field_text(id), "seed");
        assert!(!p.modifiers().ctrl && !p.modifiers().shift);
    }

    #[test]
    fn insert_delete_clipboard_chords_obey_field_and_handler_restrictions() {
        for (extra, attrs, modifier, key) in [
            ("", "readonly=true", "Shift", "Insert"),
            ("", "readonly=true", "Shift", "Delete"),
            ("", "type=\"password\"", "Control", "Insert"),
            ("", "type=\"password\"", "Shift", "Delete"),
            (
                "  action block(k: string)\n    if k == \"Insert\"\n      preventDefault()\n",
                "key=block",
                "Shift",
                "Insert",
            ),
            (
                "  action block\n    preventDefault()\n",
                "paste=block",
                "Shift",
                "Insert",
            ),
            (
                "  action block\n    preventDefault()\n",
                "cut=block",
                "Shift",
                "Delete",
            ),
            (
                "  action block\n    preventDefault()\n",
                "beforeinput=block",
                "Shift",
                "Insert",
            ),
        ] {
            let (mut p, id, text) = fixture(extra, attrs);
            chord(&mut p, "a");
            insert_chord(&mut p, modifier, key);
            assert_eq!(p.field_text(id), "seed", "{attrs}: {modifier}+{key}");
            assert_eq!(&*text.borrow(), "café\r\n🦀", "{attrs}: {modifier}+{key}");
        }
    }
    /// With nothing focused the first root's `copy`, `cut` and `paste`
    /// handlers hear the chord, a paste with the clipboard's text, as the
    /// DOM's go to `<body>` (docs/contract-grammar.md#clipboard).
    #[test]
    fn a_clipboard_chord_with_nothing_focused_reaches_the_first_root() {
        let source = r#"component App
  state heard = ""
  action copied
    heard = `${heard}copy;`
  action cutting
    heard = `${heard}cut;`
  action pasted(e: ClipboardEvent)
    heard = `${heard}paste ${e.text};`
  view
    column copy=copied cut=cutting paste=pasted width=300 height=200
      text "Words"
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (400., 400.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.set_clipboard(Box::new(Memory(Rc::new(RefCell::new("café".into())))));
        for key in ["c", "x", "v"] {
            chord(&mut p, key);
        }
        assert_eq!(
            p.host.runner().slot("heard"),
            Some(&exact_runner::Value::str("copy;cut;paste café;"))
        );
        assert_eq!(p.focus(), None);
    }

    #[test]
    fn desktop_clipboard_replaces_selection_and_round_trips_unicode() {
        let (mut p, id, text) = fixture("", "");
        chord(&mut p, "a");
        chord(&mut p, "v");
        assert_eq!(p.field_text(id), "café\n🦀");
        assert_eq!(p.field_selection(id), FieldSelection::caret(7));
        chord(&mut p, "a");
        chord(&mut p, "c");
        assert_eq!(&*text.borrow(), "café\n🦀");
        chord(&mut p, "x");
        assert_eq!(p.field_text(id), "");
        chord(&mut p, "v");
        assert_eq!(p.field_text(id), "café\n🦀");
        assert!(!p.modifiers().ctrl);
    }
    #[test]
    fn desktop_document_selection_crosses_lines_and_readonly_text() {
        for attributes in ["", "readonly=true"] {
            let (mut p, id, _) = fixture("", attributes);
            let value = "first line\nsecond 🦀 line";
            let seeded = p.apply_field_edit(
                id,
                value.into(),
                field::EditSelection::Presenter(FieldSelection::at_end(value)),
                "seed".into(),
                0.,
                Default::default(),
            );
            assert!(seeded.is_none(), "{seeded:?}");
            p.hardware_key("ControlLeft", "Control", true, false);
            p.hardware_key("Home", "Home", true, false);
            p.hardware_key("Home", "Home", false, false);
            assert_eq!(p.field_selection(id), FieldSelection::caret(0));
            p.hardware_key("ShiftLeft", "Shift", true, false);
            p.hardware_key("End", "End", true, false);
            p.hardware_key("End", "End", false, false);
            let selection = p.field_selection(id);
            assert_eq!(
                (selection.start, selection.end),
                (0, field::utf16_len(value))
            );
            assert_eq!(selection.direction, SelectionDirection::Forward);
            p.hardware_key("ShiftLeft", "Shift", false, false);
            p.hardware_key("End", "End", true, false);
            p.hardware_key("End", "End", false, false);
            assert_eq!(p.field_selection(id), FieldSelection::at_end(value));
            p.hardware_key("ControlLeft", "Control", false, false);
            p.hardware_key("Home", "Home", true, false);
            p.hardware_key("Home", "Home", false, false);
            assert_eq!(p.field_selection(id), FieldSelection::caret(11));
            if !attributes.is_empty() {
                p.hardware_key("Backspace", "Backspace", true, false);
                p.hardware_key("Backspace", "Backspace", false, false);
                assert_eq!(p.field_text(id), value);
            }
        }
    }
    #[test]
    fn desktop_clipboard_respects_handlers_readonly_and_password_fields() {
        for (extra, attrs, key) in [
            (
                "  action block(k: string)\n    if k == \"v\"\n      preventDefault()\n",
                "key=block",
                "v",
            ),
            ("  action block\n    preventDefault()\n", "paste=block", "v"),
            (
                "  action block\n    preventDefault()\n",
                "beforeinput=block",
                "x",
            ),
            ("", "readonly=true", "x"),
            ("", "readonly=true", "v"),
            ("", "type=\"password\"", "c"),
        ] {
            let (mut p, id, text) = fixture(extra, attrs);
            chord(&mut p, "a");
            chord(&mut p, key);
            assert_eq!(p.field_text(id), "seed", "{attrs}: {key}");
            if key != "x" {
                assert_eq!(&*text.borrow(), "café\r\n🦀", "{attrs}");
            }
        }
    }

    #[test]
    fn pasted_file_carries_disk_size_and_keeps_contract_record() {
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        struct WithFiles {
            text: Option<String>,
            files: Vec<String>,
        }
        impl Clipboard for WithFiles {
            fn read_text(&mut self) -> Result<Option<String>, String> {
                Ok(self.text.clone())
            }
            fn read_paste(&mut self, with_files: bool) -> Result<Paste, String> {
                Ok(Paste {
                    text: self.text.clone(),
                    files: if with_files {
                        self.files.clone()
                    } else {
                        Vec::new()
                    },
                })
            }
            fn write_text(&mut self, _: &str) -> Result<(), String> {
                Ok(())
            }
        }

        let dir = TempDir(
            std::env::temp_dir().join(format!("exact-painted-paste-size-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(&dir.0).unwrap();
        let file = dir.0.join("clip.png");
        let other = dir.0.join("other.txt");
        std::fs::write(&file, [0u8; 17]).unwrap();
        std::fs::write(&other, b"owned elsewhere").unwrap();
        let temp = exact_data::documents::Temporary::new(&file, 0).unwrap();
        let other_owner = 8_777;
        let other_doc = exact_data::documents::mint(&other, other_owner).unwrap();
        let doc = temp.path().to_owned();

        let source = r#"component App
  state pasted = ""
  state pastedText = ""
  state pastes = 0
  action onPaste(e: ClipboardEvent)
    pastes = pastes + 1
    pasted = e.files.map(f => `${f.path}|${f.name}|${f.type}|${f.size}`).join(";")
    pastedText = e.text
  view
    column paste=onPaste width=300 height=200
      text pasted
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (400., 400.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.set_clipboard(Box::new(WithFiles {
            text: Some("caption".into()),
            files: vec![doc.clone(), other_doc.clone()],
        }));
        chord(&mut p, "v");

        let Some(Event::Clipboard(EventKind::Paste, text, files)) =
            p.host.last_event.as_ref().map(Event::bare)
        else {
            panic!("expected paste event, got {:?}", p.host.last_event);
        };
        assert_eq!(text, "caption");
        assert_eq!(files.len(), 1);
        assert_eq!(
            (
                files[0].path.as_str(),
                files[0].name.as_str(),
                files[0].mime.as_str(),
                files[0].size,
                files[0].width,
                files[0].height,
                files[0].duration,
            ),
            (
                doc.as_str(),
                "clip.png",
                "image/png",
                17.0,
                None,
                None,
                None
            )
        );
        assert_eq!(
            p.host.runner().slot("pasted"),
            Some(&exact_runner::Value::str(&format!(
                "{doc}|clip.png|image/png|17"
            )))
        );
        assert_eq!(
            p.host.runner().slot("pastedText"),
            Some(&exact_runner::Value::str("caption"))
        );
        assert!(
            p.host
                .runner()
                .journal()
                .any(|l| l.contains(&other_doc) && l.contains("size could not be read")),
            "{:?}",
            p.host.runner().journal().collect::<Vec<_>>()
        );
        // Pasting only an unreadable file with no text journals and skips dispatch.
        p.set_clipboard(Box::new(WithFiles {
            text: None,
            files: vec![other_doc.clone()],
        }));
        chord(&mut p, "v");
        assert_eq!(
            p.host.runner().slot("pastes"),
            Some(&exact_runner::Value::Number(1.0))
        );
        assert!(
            p.host
                .runner()
                .journal()
                .any(|l| l.contains("paste: no file could be opened")),
            "{:?}",
            p.host.runner().journal().collect::<Vec<_>>()
        );
        exact_data::documents::forget(other_owner);
    }

    #[test]
    fn focused_non_field_hears_clipboard_chords_and_respects_prevent_default() {
        let source = r#"component App
  state log = ""
  state block = false
  action onCopy
    log = `${log}copy,`
  action onCut
    log = `${log}cut,`
  action onPaste(event: ClipboardEvent)
    log = `${log}paste:${event.text},`
  action onKey(k: string)
    if block && k != ""
      preventDefault()
  action toggleBlock
    block = !block
  view
    column width=300 height=200 paste=onPaste
      button "Cell" testId="cell" copy=onCopy cut=onCut key=onKey
      button "Block" testId="block" press=toggleBlock
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (300., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let cell = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("cell")[0])
            .unwrap()
            .id;
        let block = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("block")[0])
            .unwrap()
            .id;
        p.set_clipboard(Box::new(Memory(Rc::new(RefCell::new("hello".into())))));
        p.set_focus(Some(cell), 0.);

        chord(&mut p, "c");
        chord(&mut p, "x");
        chord(&mut p, "v");
        assert_eq!(
            p.host.runner().slot("log"),
            Some(&exact_runner::Value::str("copy,cut,paste:hello,")),
            "focused non-field must hear own copy/cut and bubbled paste"
        );

        // `preventDefault()` on `key` suppresses clipboard chords.
        p.tap(block).unwrap();
        p.set_focus(Some(cell), 10.);
        chord(&mut p, "c");
        chord(&mut p, "x");
        chord(&mut p, "v");
        assert_eq!(
            p.host.runner().slot("log"),
            Some(&exact_runner::Value::str("copy,cut,paste:hello,")),
            "preventDefault on key must suppress non-field clipboard chords"
        );
    }
}
