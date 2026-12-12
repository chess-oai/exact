//! Regression tests for the editor's single-selection caret rule (#2789):
//! - the editor keeps one selection;
//! - a caret placed on either legal side of hidden syntax stays on that side
//!   when faces arrive;
//! - a caret in a place no caret can be is moved at once;
//! - an edit that names its own range edits that range.

use exact_markdown::Atoms;
use exact_markdown_editor::{Change, Editor, Input, Outcome, Selected, SelectionMode};

const KINDS: &str = r#"[{"name":"citation","link":"cite:"},{"name":"mention","prefix":"@"},{"name":"file","link":"relative"}]"#;
const ADA: &str = r#"[{"source":"@ada","label":"Ada"}]"#;
const ADA2: &str = r#"[{"source":"@ada","label":"Ada L"}]"#;

fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

fn s(units: &[u16]) -> String {
    String::from_utf16(units).expect("editor source must stay valid UTF-16")
}

struct Driver {
    e: Editor,
    now: f64,
}

impl Driver {
    fn open(text: &str, faces: &str) -> Self {
        let mut e = Editor::new();
        e.load(&u(text));
        e.set_atoms(Atoms::parse(KINDS, faces));
        Self { e, now: 0.0 }
    }

    fn tick(&mut self) -> f64 {
        self.now += 40.0;
        self.now
    }

    fn source(&self) -> String {
        s(self.e.source())
    }

    fn type_(&mut self, text: &str) {
        for ch in text.chars() {
            let data = ch.to_string();
            let now = self.tick();
            if self.e.before_input(Input::Text, &u(&data), None, now) == Outcome::Native {
                let (a, b) = self.e.selection();
                let mut next = self.e.source().to_vec();
                let units = u(&data);
                next.splice(a as usize..b as usize, units.iter().copied());
                let at = a + units.len() as u32;
                let now = self.tick();
                self.e.reconcile(&next, Some((at, at)), now);
            }
        }
    }

    fn set_faces(&mut self, faces: &str) -> Change {
        self.e.set_atoms(Atoms::parse(KINDS, faces))
    }
}

#[test]
fn a_caret_after_a_closing_marker_stays_outside_when_faces_arrive() {
    for (open, close, format, follow, follow2) in [
        ("~~", "~~", "strike", "x", "y"),
        ("**", "**", "bold", "x", "y"),
        ("*", "*", "italic", "x", "y"),
        ("__", "__", "bold", " x", " y"),
        ("_", "_", "italic", " x", " y"),
        ("`", "`", "code", "x", "y"),
        ("***", "***", "bold", "x", "y"),
    ] {
        let mut d = Driver::open("", "[]");
        d.type_(&format!("hi @ada {open}b{close}"));
        let end = d.e.source().len() as u32;
        assert_eq!(d.e.selection(), (end, end), "{open}b{close}");
        assert!(d.e.draws_after(end), "{open}b{close}");
        assert!(!d.e.facts().formats.contains(format), "{open}b{close}");

        // Face arrival, rename and withdrawal leave the placed side untouched.
        for faces in [ADA, ADA2, "[]", ADA] {
            let change = d.set_faces(faces);
            assert!(!change.place, "{open}b{close} {faces}");
            assert_eq!(d.e.selection(), (end, end), "{open}b{close} {faces}");
            assert!(
                !d.e.facts().formats.contains(format),
                "{open}b{close} {faces}"
            );
        }

        // A DOM echo at the same visible edge (`("b", 1)`) keeps the outside caret.
        let inner = end - close.len() as u32;
        assert_eq!(d.e.select(inner, inner, None), Selected::Emit);
        assert_eq!(d.e.selection(), (end, end), "{open}b{close}");

        // Undo returns to the outside caret and survives another face update.
        d.now += 2000.0;
        d.type_(follow);
        assert_eq!(
            d.source(),
            format!("hi @ada {open}b{close}{follow}"),
            "{open}b{close}"
        );
        assert!(!d.e.facts().formats.contains(format), "{open}b{close}");

        let now = d.tick();
        d.e.command("undo", "", now);
        assert_eq!(
            d.source(),
            format!("hi @ada {open}b{close}"),
            "{open}b{close}"
        );
        assert_eq!(d.e.selection(), (end, end), "{open}b{close}");
        assert!(!d.set_faces(ADA2).place);
        d.type_(follow2);
        assert_eq!(
            d.source(),
            format!("hi @ada {open}b{close}{follow2}"),
            "{open}b{close}"
        );
    }

    // The inside side of the same closing marker also stays inside on face arrival.
    let mut d = Driver::open("hi @ada ~~b~~", "[]");
    assert_eq!(d.e.selection(), (11, 11));
    assert!(!d.set_faces(ADA).place);
    assert_eq!(d.e.selection(), (11, 11));
    assert_eq!(d.e.facts().formats, "strike");
    d.type_("x");
    assert_eq!(d.source(), "hi @ada ~~bx~~");

    // A caret after a closing marker with trailing text keeps its side too.
    let mut d = Driver::open("hi @ada ~~b~ tail", "[]");
    d.e.set_selection(12, 12);
    d.type_("~");
    assert_eq!(d.source(), "hi @ada ~~b~~ tail");
    assert_eq!(d.e.selection(), (13, 13));
    assert!(!d.set_faces(ADA).place);
    d.type_("x");
    assert_eq!(d.source(), "hi @ada ~~b~~x tail");

    // Return inside a formatted list item puts the caret after `- **`; faces keep it there.
    let mut d = Driver::open("- @ada **bold**", "[]");
    d.e.set_selection(11, 11);
    let now = d.tick();
    assert!(matches!(
        d.e.before_input(Input::Paragraph, &[], None, now),
        Outcome::Handled(_)
    ));
    assert_eq!(d.source(), "- @ada **bo**\n- **ld**");
    assert_eq!(d.e.selection(), (18, 18));
    assert!(!d.set_faces(ADA).place);
    assert_eq!(d.e.selection(), (18, 18));
    d.type_("X");
    assert_eq!(d.source(), "- @ada **bo**\n- **Xld**");
}

#[test]
fn autocorrect_after_a_closing_marker_replaces_its_named_range() {
    // Reproduces #2789: after typing a closing marker, autocorrect replaces its
    // named target range instead of appending at the caret after the marker.
    for (open, close) in [("~~", "~~"), ("**", "**"), ("*", "*"), ("`", "`")] {
        let mut d = Driver::open("", "[]");
        d.type_(&format!("hi @ada {open}helo{close}"));
        let word_start = (8 + open.len()) as u32;
        let word_end = word_start + 4;
        assert!(!d.set_faces(ADA).place);

        let now = d.tick();
        let out = d.e.before_input(
            Input::Replacement,
            &u("hello"),
            Some((word_start, word_end)),
            now,
        );
        assert!(matches!(out, Outcome::Handled(_)), "{open}helo{close}");
        assert_eq!(
            d.source(),
            format!("hi @ada {open}hello{close}"),
            "{open}helo{close}"
        );
        assert_eq!(
            d.e.selection(),
            (word_start + 5, word_start + 5),
            "{open}helo{close}"
        );
    }

    // Replacing a word earlier on the line after closing a marker.
    let mut d = Driver::open("", "[]");
    d.type_("hii @ada ~~b~~");
    d.set_faces(ADA);
    let now = d.tick();
    d.e.before_input(Input::Replacement, &u("hi"), Some((0, 3)), now);
    assert_eq!(d.source(), "hi @ada ~~b~~");
    assert_eq!(d.e.selection(), (2, 2));

    // Replacing a word while emphasis continuation is active clears continuation.
    let mut d = Driver::open("**helo**", "[]");
    d.type_(" ");
    assert_eq!(d.source(), "**helo** ");
    let now = d.tick();
    d.e.before_input(Input::Replacement, &u("hello"), Some((2, 6)), now);
    assert_eq!(d.source(), "**hello** ");
    assert_eq!(d.e.selection(), (7, 7));

    // A replacement target entering an atom takes the atom whole.
    let mut d = Driver::open("", "[]");
    d.type_("hi @ada ~~b~~");
    d.set_faces(ADA);
    let now = d.tick();
    d.e.before_input(Input::Replacement, &u("Ada"), Some((4, 7)), now);
    assert_eq!(d.source(), "hi Ada ~~b~~");

    // An empty replacement cleans up orphaned delimiters.
    let mut d = Driver::open("", "[]");
    d.type_("hi @ada ~~helo~~");
    d.set_faces(ADA);
    let now = d.tick();
    d.e.before_input(Input::Replacement, &[], Some((10, 14)), now);
    assert_eq!(d.source(), "hi @ada ");
    assert_eq!(d.e.selection(), (8, 8));
}

#[test]
fn an_edit_that_names_its_own_range_edits_that_range() {
    // Input::Text with an explicit non-collapsed range edits that range.
    let mut d = Driver::open("alpha beta gamma", "[]");
    assert_eq!(d.e.selection(), (16, 16));
    let now = d.tick();
    let out =
        d.e.before_input(Input::Text, &u("BETA"), Some((6, 10)), now);
    assert!(matches!(out, Outcome::Handled(_)));
    assert_eq!(d.source(), "alpha BETA gamma");
    assert_eq!(d.e.selection(), (10, 10));

    // Input::Text with a collapsed target away from the caret is handled, not Native.
    let mut d = Driver::open("alpha beta", "[]");
    let now = d.tick();
    let out = d.e.before_input(Input::Text, &u("!"), Some((5, 5)), now);
    assert!(matches!(out, Outcome::Handled(_)));
    assert_eq!(d.source(), "alpha! beta");
    assert_eq!(d.e.selection(), (6, 6));

    // Input::Paste with an explicit target range replaces that range even when
    // the caret sits after a closing marker.
    let mut d = Driver::open("", "[]");
    d.type_("hi @ada ~~b~~");
    let now = d.tick();
    d.e.before_input(Input::Paste, &u("hey"), Some((0, 2)), now);
    assert_eq!(d.source(), "hey @ada ~~b~~");
    assert_eq!(d.e.selection(), (3, 3));

    // Input::Paragraph with an explicit target range splits at that range.
    let mut d = Driver::open("alpha beta gamma", "[]");
    let now = d.tick();
    d.e.before_input(Input::Paragraph, &[], Some((5, 11)), now);
    assert_eq!(d.source(), "alpha\ngamma");
    assert_eq!(d.e.selection(), (6, 6));

    // A collapsed target at the same visible position as the caret keeps its side.
    let mut d = Driver::open("", "[]");
    d.type_("hi @ada ~~b~~");
    let now = d.tick();
    d.e.before_input(Input::Replacement, &u("x"), Some((11, 11)), now);
    assert_eq!(d.source(), "hi @ada ~~b~~x");

    // A collapsed target before a heading prefix moves past the prefix.
    let mut d = Driver::open("# Title", "[]");
    let now = d.tick();
    d.e.before_input(Input::Replacement, &u("X"), Some((0, 0)), now);
    assert_eq!(d.source(), "# XTitle");
}

#[test]
fn an_invalid_caret_is_moved_at_once_across_every_entry_point() {
    // 1. Face arrives while caret sits inside the gated token.
    let mut d = Driver::open("hi @ada ~~b~~", "[]");
    d.e.set_selection(5, 5);
    let change = d.set_faces(ADA);
    assert!(change.place && !change.source);
    assert_eq!(d.e.selection(), (7, 7));

    // 2. Deleting a line above a heading moves the caret past `# ` at once.
    let mut d = Driver::open("a\n# b", "[]");
    d.e.set_selection(0, 2);
    let now = d.tick();
    d.e.before_input(Input::Backward, &[], None, now);
    assert_eq!(d.source(), "# b");
    assert_eq!(d.e.selection(), (2, 2));
    d.type_("X");
    assert_eq!(d.source(), "# Xb");

    // 3. Deleting a space that forms an atom moves the caret out of the atom at once.
    let mut d = Driver::open("@a da ", ADA);
    d.e.set_selection(3, 3);
    let now = d.tick();
    d.e.before_input(Input::Backward, &[], None, now);
    assert_eq!(d.source(), "@ada ");
    assert_eq!(d.e.atoms().len(), 1);
    assert_eq!(d.e.selection(), (4, 4));

    // 4. Undo into a snapshot whose saved caret is now inside an atom moves it at once.
    let mut d = Driver::open("hi @ada there", "[]");
    d.e.set_selection(5, 5);
    d.type_("x");
    assert_eq!(d.source(), "hi @axda there");
    d.set_faces(ADA);
    let now = d.tick();
    d.e.command("undo", "", now);
    assert_eq!(d.source(), "hi @ada there");
    assert_eq!(d.e.atoms().len(), 1);
    assert_eq!(d.e.selection(), (7, 7));

    // 5. Unchanged reconcile_range normalizes an invalid or newly-collapsed caret at once.
    let mut d = Driver::open("[word](url)", "[]");
    d.e.set_selection(4, 5);
    let now = d.tick();
    let change =
        d.e.reconcile_range(0, 11, &u("[word](url)"), Some((5, 5)), now);
    assert!(!change.source && change.place);
    assert_eq!(d.e.selection(), (11, 11));

    let mut d = Driver::open("a **b** c", "[]");
    let now = d.tick();
    let change =
        d.e.reconcile_range(0, 9, &u("a **b** c"), Some((3, 3)), now);
    assert!(!change.source && change.place);
    assert_eq!(d.e.selection(), (2, 2));

    // 6. Mid-surrogate caret moves off the surrogate interior at once and never splits emoji.
    let mut d = Driver::open("a 😀 b", "[]");
    d.e.set_selection(3, 3);
    assert_eq!(d.e.selection(), (4, 4));
    assert_eq!(d.e.select(3, 3, None), Selected::Place);
    assert_eq!(d.e.selection(), (4, 4));
    d.type_("x");
    assert_eq!(d.source(), "a 😀x b");

    // 7. setRangeText ending inside a hidden prefix moves past the prefix at once.
    let mut d = Driver::open("hello", "[]");
    let now = d.tick();
    d.e.replace(0, 5, &u("# title"), SelectionMode::Start, now);
    assert_eq!(d.source(), "# title");
    assert_eq!(d.e.selection(), (2, 2));

    // 8. rewrite_value preserves an outside closing-marker caret and expands atom ranges outward.
    let mut d = Driver::open("", "[]");
    d.type_("hi ~~b~~");
    assert_eq!(d.e.selection(), (8, 8));
    d.e.rewrite_value(&u("hey hi ~~b~~"), false);
    assert_eq!(d.e.selection(), (12, 12));

    let mut d = Driver::open("hi @ada there", ADA);
    d.e.set_selection(1, 10);
    d.e.rewrite_value(&u("hi @ada there!"), false);
    assert_eq!(d.e.selection(), (1, 10));
    d.e.set_selection(0, 2);
    d.e.rewrite_value(&u("@ada there"), false);
    let (a, b) = d.e.selection();
    assert!(a == b || (a == 0 && b >= 4), "{a}..{b}");
}

#[test]
fn set_value_and_replace_keep_a_placed_outside_caret_and_valid_ranges() {
    let mut d = Driver::open("", "[]");
    d.type_("hi @ada ~~b~~");
    assert_eq!(d.e.selection(), (13, 13));
    let now = d.tick();
    d.e.replace(0, 2, &u("hello"), SelectionMode::Preserve, now);
    assert_eq!(d.source(), "hello @ada ~~b~~");
    assert_eq!(d.e.selection(), (16, 16));
    d.type_("!");
    assert_eq!(d.source(), "hello @ada ~~b~~!");

    // Select mode inside an atom expands outward to cover the whole atom.
    let mut d = Driver::open("a [Quote](cite:1) b", "[]");
    let now = d.tick();
    d.e.replace(3, 8, &u("Other"), SelectionMode::Select, now);
    assert_eq!(d.source(), "a [Other](cite:1) b");
    assert_eq!(d.e.selection(), (2, 17));
}
