//! Line breaks in what a person types or pastes into a field, against
//! Chrome 158 and 159, and in the bound value a typed text is kept against.
use super::*;
use crate::hatches::{install, Context, Element, Hatches};
use crate::presenter::clipboard::tests::{chord, Memory};
use std::{cell::RefCell, rc::Rc};

fn boot(source: &str) -> Presenter<()> {
    let (p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (400., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn recording_field(
    tag: &str,
    value: &str,
    limit: Option<u32>,
    (start, end): (u32, u32),
) -> (Presenter<()>, ViewId) {
    let limit = limit.map_or_else(String::new, |n| format!("maxlength={n}"));
    let p = boot(&format!(
        r#"component App
  state events = ""
  action before(e: InputEvent)
    events = `before:${{e.inputType}}:${{match e.data {{ case some(data) => data, case none => "<null>" }}}}|`
  action edited(v: string, e: InputEvent)
    events = `${{events}}input:${{e.inputType}}:${{match e.data {{ case some(data) => data, case none => "<null>" }}}}:${{e.selectionStart}}-${{e.selectionEnd}}|`
  action selected(e: InputEvent)
    setSelectionRange("editor", {start}, {end})
  view
    column
      {tag} id="editor" testId="editor" value="{value}" {limit} beforeinput=before input=edited select=selected
      text events testId="events"
"#
    ));
    let editor = id(&p, "editor");
    (p, editor)
}

fn assert_edit(
    p: &Presenter<()>,
    editor: ViewId,
    (value, caret): (&str, u32),
    (kind, raw, data): (&str, &str, Option<&str>),
) {
    let expected_input = data.map_or_else(String::new, |data| {
        format!("input:{kind}:{data}:{caret}-{caret}|")
    });
    let events = p.host().kernel().node(id(p, "events")).unwrap();
    assert_eq!(
        (
            p.field_text(editor).as_str(),
            p.field_selection(editor),
            events.props.str(PropId::Text),
        ),
        (
            value,
            FieldSelection::caret(caret),
            Some(format!("before:{kind}:{raw}|{expected_input}").as_str()),
        ),
        "{kind} {raw:?}"
    );
}

#[test]
fn an_input_takes_typed_line_breaks_as_chrome_does() {
    for (before, selection, text, limit, value, caret, data) in [
        ("", (0, 0), "a\nb", None, "a b", 3, Some("a b")),
        ("", (0, 0), "a\r\nb\n", None, "a b", 3, Some("a b")),
        ("xy", (2, 2), "a\n\n\nb", None, "xya   b", 7, Some("a   b")),
        ("xy", (1, 1), "p\r\nq\n", None, "xp qy", 5, Some("p q")),
        ("xy", (0, 2), "\n", None, "xy", 1, None),
        ("xyz", (0, 3), "\n", None, "xyz", 1, None),
        ("xyz", (1, 1), "\n", None, "xyz", 2, None),
        ("xy", (2, 2), "\n", None, "xy", 2, None),
        ("xyz", (0, 2), "\n\n", None, "z", 1, Some("")),
        ("xyz", (0, 2), "\r", None, "z", 1, Some("")),
        ("xyz", (0, 2), "\r\n", None, "z", 1, Some("")),
        ("xyz", (1, 1), "\n\n", None, "xyz", 3, None),
        ("xyz", (1, 1), "\r", None, "xyz", 2, None),
        ("", (0, 0), "a\nbc", Some(3), "a b", 3, Some("a b")),
        ("ab", (2, 2), "\n\nc", Some(3), "ab ", 3, Some(" ")),
    ] {
        let (mut p, editor) = recording_field("input", before, limit, selection);
        p.type_text(editor, text).unwrap();
        assert_edit(&p, editor, (value, caret), ("insertText", text, data));
    }
}

#[test]
fn an_input_takes_pasted_line_breaks_as_chrome_does() {
    for (before, (start, end), text, limit, value, caret, data) in [
        ("xy", (1, 1), "p\nq\n", None, "xp qy", 4, "p q"),
        ("xy", (1, 1), "p\r\nq\r\n\r\n", None, "xp qy", 4, "p q"),
        ("xy", (1, 1), " \n ", None, "x   y", 4, "   "),
        ("xy", (1, 1), "a\n \nb", None, "xa   by", 6, "a   b"),
        ("xy", (0, 2), "\n", None, "", 0, "<null>"),
        ("xy", (1, 1), "\n", None, "xy", 1, "<null>"),
        ("xy", (1, 1), "\r\n", None, "xy", 1, "<null>"),
        ("", (0, 0), "a\nbc", Some(3), "a b", 3, "a b"),
        ("ab", (2, 2), "\n\nc", Some(3), "ab ", 3, " "),
        ("abc", (3, 3), "x", Some(3), "abc", 3, "<null>"),
        ("abc", (1, 2), "xy\nz", Some(3), "axc", 2, "x"),
    ] {
        let (mut p, editor) = recording_field("input", before, limit, (start, end));
        assert!(p.set_focus(Some(editor), 0.).is_none());
        let selection = FieldSelection {
            start,
            end,
            direction: SelectionDirection::None,
        };
        p.mark_field(editor, before, selection, true);
        p.clipboard(editor, "paste", text).unwrap();
        assert_edit(
            &p,
            editor,
            (value, caret),
            ("insertFromPaste", text, Some(data)),
        );
    }
}

#[test]
fn a_textarea_takes_typed_and_pasted_line_breaks_as_line_feeds() {
    // Chrome 159 advances the caret by the length of the text as given.
    let (mut p, editor) = recording_field("textarea", "xy", None, (1, 1));
    p.type_text(editor, "a\r\nb").unwrap();
    let typed = ("insertText", "a\r\nb", Some("a\nb"));
    assert_edit(&p, editor, ("xa\nby", 5), typed);

    let (mut p, editor) = recording_field("textarea", "", None, (0, 0));
    let typed = "a\nb\r\nc\rd";
    let value = "a\nb\nc\nd";
    p.type_text(editor, typed).unwrap();
    assert_edit(&p, editor, (value, 7), ("insertText", typed, Some(value)));

    let pasted = "e\r\nf\rg\n";
    let inserted = "e\nf\ng\n";
    p.clipboard(editor, "paste", pasted).unwrap();
    assert_edit(
        &p,
        editor,
        ("a\nb\nc\nde\nf\ng\n", 13),
        ("insertFromPaste", pasted, Some(inserted)),
    );
}

#[test]
fn a_keys_text_reaches_a_field_by_the_fields_rule() {
    for (tag, key, text, value) in [
        ("input", "a", "a\nb", "a b"),
        ("input", "\n", "\n", ""),
        ("textarea", "a", "a\r\nb", "a\nb"),
    ] {
        let mut p = boot(&format!(
            "component App\n  view\n    {tag} testId=\"editor\" value=\"\"\n"
        ));
        let editor = id(&p, "editor");
        assert!(p.set_focus(Some(editor), 0.).is_none());
        p.hardware_key_typing("KeyA", key, text, false);
        p.hardware_key("KeyA", key, false, false);
        assert_eq!(p.field_text(editor), value, "{tag} {text:?}");
    }
}

#[test]
fn a_keyboard_paste_carries_the_clipboards_line_endings_and_inserts_by_the_fields_rule() {
    for (tag, value) in [
        ("input", "p q r"),
        ("input type=\"unknown\"", "p q r"),
        ("textarea", "p\nq\nr"),
    ] {
        let mut p = boot(&format!(
            r#"component App
  state heard = ""
  action pasted(e: ClipboardEvent)
    heard = e.text
  action before(e: InputEvent)
    heard = `${{heard}}|${{match e.data {{ case some(data) => data, case none => "<null>" }}}}`
  view
    column
      {tag} testId="editor" value="" paste=pasted beforeinput=before
      text heard testId="heard"
"#
        ));
        let editor = id(&p, "editor");
        assert!(p.set_focus(Some(editor), 0.).is_none());
        let copied = "p\r\nq\rr";
        p.set_clipboard(Box::new(Memory(Rc::new(RefCell::new(copied.into())))));
        chord(&mut p, "v");
        let heard = p.host().kernel().node(id(&p, "heard")).unwrap();
        assert_eq!(
            (p.field_text(editor).as_str(), heard.props.str(PropId::Text)),
            (value, Some(format!("{copied}|{copied}").as_str())),
            "{tag}"
        );
    }
}

#[test]
fn the_hatch_limits_then_sanitizes_a_whole_field_value() {
    #[derive(Default)]
    struct ReplaceField;
    impl Hatches for ReplaceField {
        fn element(&mut self, e: &Element, _: &mut Context<'_, Self>) {
            if e.is_new() {
                e.input("a\r\nb\rc\nz");
            }
        }
    }

    let mut p = boot(
        r#"component App
  view
    column
      input hatch="replace" testId="line" value="old" maxlength=7
      textarea hatch="replace" testId="area" value="old" maxlength=7
"#,
    );
    p.set_hatches(Some(install::<ReplaceField>(&["replace"])));
    let _ = p.frame();
    p.first_pixel();
    p.hatch_turn();
    for (name, value, caret) in [("line", "abc", 3), ("area", "a\nb\nc\n", 6)] {
        let field = id(&p, name);
        assert_eq!(
            (p.field_text(field), p.field_selection(field)),
            (value.into(), FieldSelection::caret(caret)),
            "{name}"
        );
    }
}

#[test]
fn the_hatch_sanitizes_number_url_and_email_values_per_html() {
    #[derive(Default)]
    struct WriteEach;
    impl Hatches for WriteEach {
        fn element(&mut self, e: &Element, _: &mut Context<'_, Self>) {
            if !e.is_new() {
                return;
            }
            match e.data("send").as_deref() {
                Some("bad-num") => e.input("abc"),
                Some("plus-num") => e.input("+12"),
                Some("good-num") => e.input("-1.5e2"),
                Some("url") => e.input(" \thttps://a.test\r\n "),
                Some("email") => e.input(" \ta@b.c\u{c} "),
                _ => {}
            }
        }
    }

    let mut p = boot(
        r#"component App
  view
    column
      input hatch="w" data-send="bad-num" type="number" testId="bad-num" value="7"
      input hatch="w" data-send="plus-num" type="number" testId="plus-num" value="7"
      input hatch="w" data-send="good-num" type="number" testId="good-num" value="7"
      input hatch="w" data-send="url" type="url" testId="url" value="old"
      input hatch="w" data-send="email" type="email" testId="email" value="old"
"#,
    );
    p.set_hatches(Some(install::<WriteEach>(&["w"])));
    let _ = p.frame();
    p.first_pixel();
    p.hatch_turn();
    for (name, expected) in [
        ("bad-num", ""),
        ("plus-num", ""),
        ("good-num", "-1.5e2"),
        ("url", "https://a.test"),
        ("email", "a@b.c"),
    ] {
        let field = id(&p, name);
        assert_eq!(p.field_text(field), expected, "{name}");
        assert_eq!(
            p.field_selection(field),
            FieldSelection::caret(expected.encode_utf16().count() as u32),
            "{name}"
        );
    }
}

#[test]
fn url_and_email_trim_bound_outer_whitespace_but_keep_typed_trailing_space_draft() {
    let mut p = boot(
        r#"component App
  state addr = " \t\u{000c}a@b.c \t "
  state link = " \thttps://a.test\u{000c} "
  action setAddr(v: string)
    addr = v
  action setLink(v: string)
    link = v
  view
    column width=400 height=600
      input testId="email" type="email" value=addr input=setAddr
      input testId="url" type="url" value=link input=setLink
"#,
    );
    let email = id(&p, "email");
    let url = id(&p, "url");
    assert_eq!(p.field_text(email), "a@b.c");
    assert_eq!(p.field_text(url), "https://a.test");
    p.type_text(email, "a@b.c ").unwrap();
    p.type_text(url, "https://a.test ").unwrap();
    assert_eq!(p.field_text(email), "a@b.c ");
    assert_eq!(p.field_text(url), "https://a.test ");
}

#[test]
fn typed_text_outlasts_a_bound_value_that_changes_only_in_line_breaks() {
    let mut p = boot(
        r#"component App
  state lineValue = "a\nb"
  state areaValue = "a\u{000d}\nb"
  action join
    lineValue = "ab"
    areaValue = "a\nb"
  action other
    lineValue = "abc"
    areaValue = "a\nbc"
  view
    column width=400 height=600
      input testId="line" value=lineValue
      textarea testId="area" value=areaValue
      button "Join" press=join testId="join" height=30
      button "Other" press=other testId="other" height=30
"#,
    );
    let line = id(&p, "line");
    let area = id(&p, "area");
    let selection = FieldSelection {
        start: 1,
        end: 3,
        direction: SelectionDirection::Backward,
    };
    for (field, bound) in [(line, "ab"), (area, "a\nb")] {
        assert_eq!(p.field_text(field), bound);
        p.type_text(field, "typed").unwrap();
        assert_eq!(p.field_text(field), "typed");
        p.mark_field(field, "typed", selection, true);
    }
    p.tap(id(&p, "join")).unwrap();
    for field in [line, area] {
        assert_eq!(p.field_text(field), "typed");
        assert_eq!(p.field_selection(field), selection);
    }
    p.tap(id(&p, "other")).unwrap();
    assert_eq!(p.field_text(line), "abc");
    assert_eq!(p.field_text(area), "a\nbc");
}

#[test]
fn an_input_with_invalid_type_behaves_as_text_for_maxlength_line_breaks_selection_and_filtering() {
    // Bound value strips line breaks, typing honours maxlength, and selection API
    // reports the true caret (not clamped to end like email/number) and admits setRangeText.
    let mut p = boot(
        r#"component App
  state v = "a\nb"
  state sel = ""
  action onInput(next: string, e: InputEvent)
    v = next.replaceAll("!", "")
    sel = `${e.selectionStart}-${e.selectionEnd}`
  action selectMid
    setSelectionRange("u", 1, 1)
  action replaceMid
    setRangeText("u", "Z", 1, 2, "end")
  view
    column width=400 height=600
      input id="u" testId="u" type="unknown" value=v maxlength=4 input=onInput
      text sel testId="sel"
      button "Mid" press=selectMid testId="mid" height=30
      button "Replace" press=replaceMid testId="replace" height=30
"#,
    );
    let field = id(&p, "u");
    // Bound line breaks are stripped as HTML's text state does.
    assert_eq!(p.field_text(field), "ab");
    assert!(p.set_focus(Some(field), 0.).is_none());

    // Selection API works: setSelectionRange moves caret to 1-1 and typing reports it.
    p.tap(id(&p, "mid")).unwrap();
    p.run_commands(<()>::default);
    assert_eq!(p.field_selection(field), FieldSelection::caret(1));
    assert!(p.set_focus(Some(field), 0.).is_none());

    // Filtering rewrite (`!` stripped) preserves the caret through `after_field_input`'s
    // `filtering_field` path rather than jumping to the end.
    p.field_key(field, "!", 0.);
    assert_eq!(p.field_text(field), "ab");
    assert_eq!(p.field_selection(field), FieldSelection::caret(1));
    let sel_text = p
        .host()
        .kernel()
        .node(id(&p, "sel"))
        .unwrap()
        .props
        .str(PropId::Text);
    assert_eq!(sel_text, Some("2-2"));

    // Typing respects `maxlength=4` (only 2 chars fit into "ab").
    p.field_key(field, "w", 0.);
    p.field_key(field, "x", 0.);
    p.field_key(field, "y", 0.);
    assert_eq!(p.field_text(field), "awxb");
    assert_eq!(p.field_selection(field), FieldSelection::caret(3));

    // `setRangeText` is admitted (not refused as lacking a selection API).
    p.tap(id(&p, "replace")).unwrap();
    p.run_commands(<()>::default);
    assert_eq!(p.field_text(field), "aZxb");
    assert_eq!(p.field_selection(field), FieldSelection::caret(2));

    // Whole-field typing also honours `maxlength=4`.
    p.type_text(field, "123456").unwrap();
    assert_eq!(p.field_text(field), "1234");
}
