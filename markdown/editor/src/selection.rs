//! The editor's single-selection and caret rules (LLP 1045 D5/D6, LLP 1045.000 D5).
//!
//! One selection (`Editor::sel`) is the sole authority:
//! - a caret placed on either legal edge of hidden syntax stays on that edge
//!   when faces arrive or the source restyles;
//! - a caret in an illegal place (out of bounds, mid-surrogate, inside an atom,
//!   strictly inside a hidden run, or before a line prefix) moves at once;
//! - an edit that names its own target range edits that normalized range.

use exact_markdown as md;
use md::Range;

use crate::text;
use crate::{Change, Editor, Facts, Selected};

impl Editor {
    /// The selection, in source code units, start before end.
    pub fn selection(&self) -> (u32, u32) {
        self.sel
    }

    /// Which side of hidden syntax a caret at `p` is drawn on: true for after.
    pub fn draws_after(&self, p: u32) -> bool {
        let c = self.proj.cluster(p);
        c.0 != c.1 && p == c.1
    }

    /// The app's `setSelectionRange`, in source code units. A caret in hidden
    /// syntax moves to the visible edge the platform can draw it at
    /// (LLP 1045 D6); a range is kept as given, but for an end inside an
    /// atom, which goes to the atom's outer edge (LLP 1045.000 D5).
    pub fn set_selection(&mut self, from: u32, to: u32) -> Change {
        let (from, to) = self.clamp((from, to));
        self.pending = [None; 4];
        self.continuation = None;
        self.sel = if from == to {
            let c = self.canonical_caret(from);
            (c, c)
        } else {
            self.proj.outward((from, to))
        };
        Change {
            source: false,
            place: true,
        }
    }

    /// Select everything.
    pub fn select_all(&mut self) -> Change {
        self.sel = (0, self.len());
        self.pending = [None; 4];
        self.continuation = None;
        Change {
            source: false,
            place: true,
        }
    }

    /// The platform selection moved to `from..to`. `placed` is the selection
    /// the host last put there itself, whose echo changes nothing.
    pub fn select(&mut self, from: u32, to: u32, placed: Option<(u32, u32)>) -> Selected {
        let raw = (from.min(to).min(self.len()), from.max(to).min(self.len()));
        let (from, to) = self.clamp((from, to));
        if let Some(p) = placed {
            let p = self.clamp(p);
            if p == (from, to)
                || (self.proj.visible(p.0) == self.proj.visible(from)
                    && self.proj.visible(p.1) == self.proj.visible(to))
            {
                return Selected::Ignore;
            }
        }
        let same_caret = from == to
            && self.sel.0 == self.sel.1
            && self.proj.visible(from) == self.proj.visible(self.sel.0);
        if !same_caret {
            self.pending = [None; 4];
            self.continuation = None;
        }
        if from == to {
            if same_caret {
                let cur = self.keep_caret(self.sel.0);
                self.sel = (cur, cur);
                if raw != (from, to)
                    || !self.is_legal_caret(from)
                    || (cur != from && cur == self.canonical_caret(from))
                {
                    return Selected::Place;
                }
                return Selected::Emit;
            }
            let c = self.canonical_caret(from);
            self.sel = (c, c);
            if (c, c) != raw {
                return Selected::Place;
            }
        } else {
            let inside = |p: u32| Some(self.proj.cluster(p)).filter(|c| c.0 < p && p < c.1);
            let (a, b) = self.proj.outward((from, to));
            self.sel = (inside(a).map_or(a, |c| c.0), inside(b).map_or(b, |c| c.1));
            if self.sel != raw && ((a, b) != (from, to) || (from, to) != raw) {
                return Selected::Place;
            }
        }
        Selected::Emit
    }

    /// The source a copy of the selection takes: whole syntax at its edges.
    pub fn copy_range(&self) -> Option<(u32, u32)> {
        let (mut a, mut b) = self.sel;
        if a == b {
            return None;
        }
        let ca = self.proj.cluster(a);
        if ca.1 == a {
            a = ca.0;
        }
        let cb = self.proj.cluster(b);
        if cb.0 == b {
            b = cb.1;
        }
        Some((a, b))
    }

    /// The selection's formats for a toolbar, pending formats applied.
    pub fn facts(&self) -> Facts {
        let sel = self.continuation.map_or(self.sel, |(a, _)| (a, a));
        let s = if self.markdown {
            md::selection(&self.utf8, Range::new(sel.0, sel.1))
        } else {
            md::Selection::literal()
        };
        let mut formats: Vec<&str> = s.formats.split_whitespace().collect();
        for (format, on) in self.pending() {
            formats.retain(|f| *f != format.name());
            if on {
                formats.push(format.name());
            }
        }
        let mut facts = Facts {
            formats: formats.join(" "),
            mixed: s.mixed,
            link: s.link,
            unavailable: s.unavailable,
            atom: String::new(),
        };
        // Exactly one atom: its source, its destination as a link's (one
        // link, so not mixed, as `wire::selection_with` reports it), and no
        // `link` command over it (LLP 1045.000 D3, D5).
        if let Some(atom) = self
            .proj
            .one_atom(self.sel.0, self.sel.1)
            .and_then(|(a, _)| self.styled.atoms.iter().find(|x| x.range.start == a))
        {
            facts.atom.clone_from(&atom.source);
            if !atom.href.is_empty() {
                facts.link.clone_from(&atom.href);
                facts.mixed = false;
            }
            if !facts.unavailable.split(' ').any(|c| c == "link") {
                if !facts.unavailable.is_empty() {
                    facts.unavailable.push(' ');
                }
                facts.unavailable.push_str("link");
            }
        }
        facts
    }

    pub(crate) fn clamp(&self, range: (u32, u32)) -> (u32, u32) {
        text::clamp_range(&self.source, range)
    }

    pub(crate) fn is_legal_caret(&self, p: u32) -> bool {
        p <= self.len() && text::off_surrogate(&self.source, p) == p && self.proj.can_hold_caret(p)
    }

    pub(crate) fn canonical_caret(&self, p: u32) -> u32 {
        self.proj.canonical(text::off_surrogate(&self.source, p))
    }

    pub(crate) fn keep_caret(&self, p: u32) -> u32 {
        self.proj.keep_caret(text::off_surrogate(&self.source, p))
    }

    pub(crate) fn keep_selection(&self, sel: (u32, u32)) -> (u32, u32) {
        let (a, b) = self.clamp(sel);
        if a == b {
            let c = self.keep_caret(a);
            (c, c)
        } else {
            self.proj.outward((a, b))
        }
    }

    /// Normalize an explicit edit target range: non-collapsed ranges take any
    /// entered atom whole; a collapsed target at the same visible caret keeps
    /// the editor's side of hidden syntax, otherwise moves to canonical.
    pub(crate) fn target_range(&self, target: (u32, u32)) -> (u32, u32) {
        let (a, b) = self.clamp(target);
        if a == b {
            if self.sel.0 == self.sel.1 && self.proj.visible(a) == self.proj.visible(self.sel.0) {
                let c = self.keep_caret(self.sel.0);
                (c, c)
            } else {
                let c = self.canonical_caret(a);
                (c, c)
            }
        } else {
            self.proj.outward((a, b))
        }
    }
}

#[cfg(test)]
mod tests {
    use exact_markdown::Atoms;

    use crate::{Editor, Input, SelectionMode};

    const KINDS: &str = r#"[{"name":"citation","link":"cite:"},{"name":"mention","prefix":"@"}]"#;
    const FACES: &[&str] = &[
        "[]",
        r#"[{"source":"@ada","label":"Ada"}]"#,
        r#"[{"source":"@ada","label":"Ada L"},{"source":"@bob","label":"Bob"}]"#,
    ];
    const DOCS: &[&str] = &[
        "hi @ada ~~b~~",
        "# Head\n- **item** @ada [link](u)",
        "a 😀 **b** @ada ~~c~~ @bob ",
        "**@ada** [Q](cite:1)",
        "x ` a ` y\n```\ncode\n```",
    ];
    const TOKENS: &[&str] = &["x", " ", "~", "*", "`", "@ada ", "😀", "~~b~~", "hello", ""];

    fn u(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    fn next(seed: &mut u64) -> u64 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *seed >> 32
    }

    fn check_invariant(e: &Editor, step: &str) {
        let len = e.len();
        let (a, b) = e.selection();
        assert!(
            a <= b && b <= len,
            "{step}: out-of-order/bounds ({a}, {b}) len={len}"
        );
        assert!(
            String::from_utf16(e.source()).is_ok(),
            "{step}: invalid UTF-16 source"
        );
        if a == b {
            assert!(
                e.is_legal_caret(a),
                "{step}: illegal caret {a} in {:?}",
                String::from_utf16(e.source()).unwrap()
            );
        } else {
            assert!(
                crate::text::off_surrogate(e.source(), a) == a
                    && crate::text::off_surrogate(e.source(), b) == b,
                "{step}: range ({a}, {b}) splits a surrogate pair"
            );
            assert!(
                e.proj.inside_atom(a).is_none() && e.proj.inside_atom(b).is_none(),
                "{step}: range ({a}, {b}) enters an atom in {:?}",
                String::from_utf16(e.source()).unwrap()
            );
        }
    }

    #[test]
    fn single_selection_invariant_holds_across_randomized_operations() {
        let mut seed = 0x2789_cafe_u64;
        for run in 0..80 {
            let mut e = Editor::new();
            let doc = DOCS[(next(&mut seed) as usize) % DOCS.len()];
            e.load(&u(doc));
            e.set_atoms(Atoms::parse(
                KINDS,
                FACES[(next(&mut seed) as usize) % FACES.len()],
            ));
            check_invariant(&e, "init");
            let mut now = 0.0;
            for op_i in 0..40 {
                now += 50.0;
                let len = e.len() + 2;
                let r1 = (next(&mut seed) as u32) % (len + 1);
                let r2 = (next(&mut seed) as u32) % (len + 1);
                let (a, b) = if next(&mut seed).is_multiple_of(2) {
                    (r1, r1)
                } else {
                    (r1.min(r2), r1.max(r2))
                };
                let tok = TOKENS[(next(&mut seed) as usize) % TOKENS.len()];
                let target = next(&mut seed).is_multiple_of(2).then_some((a, b));
                let tag = format!("run={run} op={op_i}");
                match next(&mut seed) % 16 {
                    0 => {
                        e.select(a, b, None);
                    }
                    1 => {
                        e.set_selection(a, b);
                    }
                    2 => {
                        e.select_all();
                    }
                    3 => {
                        let f = FACES[(next(&mut seed) as usize) % FACES.len()];
                        e.set_atoms(Atoms::parse(KINDS, f));
                    }
                    4 => {
                        e.before_input(Input::Text, &u(tok), target, now);
                    }
                    5 => {
                        e.before_input(Input::Replacement, &u(tok), target, now);
                    }
                    6 => {
                        e.before_input(Input::Paste, &u(tok), target, now);
                    }
                    7 => {
                        e.before_input(Input::Paragraph, &[], target, now);
                    }
                    8 => {
                        let inp = [
                            Input::Backward,
                            Input::Forward,
                            Input::WordBackward,
                            Input::WordForward,
                            Input::OtherBackward,
                        ][(next(&mut seed) as usize) % 5];
                        e.before_input(inp, &[], target, now);
                    }
                    9 => {
                        let cmd = [
                            "bold", "italic", "strike", "code", "heading1", "bullet", "quote",
                        ][(next(&mut seed) as usize) % 7];
                        e.command(cmd, "", now);
                    }
                    10 => {
                        e.undo();
                    }
                    11 => {
                        e.redo();
                    }
                    12 => {
                        let mode = [
                            SelectionMode::Preserve,
                            SelectionMode::Select,
                            SelectionMode::Start,
                            SelectionMode::End,
                        ][(next(&mut seed) as usize) % 4];
                        e.replace(a, b, &u(tok), mode, now);
                    }
                    13 => {
                        let unchanged = next(&mut seed).is_multiple_of(2);
                        if unchanged {
                            let cur = e.source().to_vec();
                            e.reconcile(&cur, Some((a, b)), now);
                        } else {
                            let mut next_src = e.source().to_vec();
                            let (lo, hi) = (a.min(e.len()) as usize, b.min(e.len()) as usize);
                            let (lo, hi) = (lo.min(hi), lo.max(hi));
                            next_src.splice(lo..hi, u(tok));
                            let caret = (lo + u(tok).len()) as u32;
                            e.reconcile(&next_src, Some((caret, caret)), now);
                        }
                    }
                    14 => {
                        let mut next_src = e.source().to_vec();
                        next_src.extend_from_slice(&u(tok));
                        e.rewrite_value(&next_src, next(&mut seed).is_multiple_of(2));
                    }
                    _ => {
                        e.compose(now);
                    }
                }
                check_invariant(&e, &tag);
            }
        }
    }
}
