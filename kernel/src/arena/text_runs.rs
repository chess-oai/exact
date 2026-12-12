//! The text runs a box's leaves make (LLP 1064 D5, LLP 1011.002): their text as shown, their
//! leaves in order, and a reservation's text.

use std::borrow::Cow;

use super::NodeArena;
use crate::generated::{FieldSizing, NodeType, PropId, StyleId, Visibility};
use crate::text::{RunRows, TextRun};

impl NodeArena {
    pub(crate) fn reservation_text<'a>(
        &self,
        slot: u32,
        text: &'a str,
    ) -> std::borrow::Cow<'a, str> {
        let rows = RunRows::from_rows(self.style(slot), |rows, take| {
            self.copy_inherited(slot, rows, take);
        });
        rows.hyphens.shown(crate::text::case::shown(
            rows.transform,
            text,
            Default::default(),
        ))
    }

    /// [`Self::text_runs`] at `scale` of their size (a fit's measurement).
    pub(crate) fn text_runs_at<'a>(&'a self, slot: u32, scale: f32, out: &mut Vec<TextRun<'a>>) {
        let start = out.len();
        let rows = RunRows::from_rows(&self.styles[slot as usize], |rows, take| {
            self.copy_inherited(slot, rows, take);
        });
        self.text_runs_after(
            slot,
            rows,
            out,
            &mut crate::text::case::WordBoundary::default(),
        );
        if scale != 1.0 {
            for run in &mut out[start..] {
                run.style = run.style.scaled(scale);
                run.edges = run.edges.scaled(scale);
                run.clone_edges = run.clone_edges.scaled(scale);
            }
        }
    }

    fn text_runs_after<'a>(
        &'a self,
        slot: u32,
        rows: RunRows,
        out: &mut Vec<TextRun<'a>>,
        boundary: &mut crate::text::case::WordBoundary,
    ) {
        let rows = if self.strong_text(slot) {
            rows.stronger()
        } else {
            rows
        };
        let s = slot as usize;
        match self.node_types[s] {
            NodeType::TextInput => {
                let mut style = rows.style();
                self.embolden(slot, &mut style);
                // An input has a line box even when empty (the web's
                // `<input>`): its value, else its placeholder, else one space.
                let props = &self.props[s];
                // Fixed controls have a preferred size independent of their
                // current value. HTML's default character width is 20; a
                // textarea's default is two rows. Explicit CSS dimensions
                // still win in layout. Content sizing measures the live value.
                let textarea = props.str(PropId::SemanticTag) == Some("textarea");
                let content_sizing = self.styles[s].field_sizing == FieldSizing::Content;
                let text = if content_sizing {
                    let value = crate::control::bound_field_value(props);
                    if value.is_empty() {
                        props
                            .str(PropId::Placeholder)
                            .filter(|p| !p.is_empty())
                            .unwrap_or(" ")
                            .into()
                    } else {
                        value
                    }
                } else if textarea {
                    "00000000000000000000\n00000000000000000000".into()
                } else {
                    "00000000000000000000".into()
                };
                let caret_line = content_sizing && textarea && text.ends_with('\n');
                out.push(TextRun::new(text, style));
                // Shapers can omit a terminal break. Keep the final caret line in the measurement.
                if caret_line {
                    out.push(TextRun::new("\u{200b}", style));
                }
            }
            _ => {
                if let Some(text) = self.props[s].str(PropId::Text) {
                    let shown = if self.markup(slot) == crate::text::Markup::Markdown
                        || self.has_atoms(slot)
                    {
                        text.into()
                    } else {
                        rows.hyphens.shown(crate::text::case::shown(
                            rows.transform,
                            text,
                            *boundary,
                        ))
                    };
                    boundary.push(text);
                    let mut style = rows.style();
                    // Bold Text (LLP 1115.000 D12.3), as `text_style` reads it.
                    self.embolden(slot, &mut style);
                    out.push(TextRun::new(shown, style));
                } else {
                    for child in &self.children[s] {
                        match self.node_types[*child as usize] {
                            NodeType::Text if self.is_shown_run(*child) => {
                                let rows = self.run_style_rows(*child, rows);
                                let first = out.len();
                                self.text_runs_after(*child, rows, out, boundary);
                                // Its box's edges beside its first and last runs; an
                                // inner box's are already there.
                                let edges = crate::text::inline_box::inline_edges(self, *child);
                                if out.len() > first {
                                    out[first].edges.start += edges.start;
                                    let last = out.len() - 1;
                                    out[last].edges.end += edges.end;
                                    if self.styles[*child as usize].rare.box_decoration_break
                                        == crate::BoxDecorationBreak::Clone
                                    {
                                        for (i, run) in out[first..=last].iter_mut().enumerate() {
                                            let at = first + i;
                                            run.clone_edges.start += edges.start;
                                            run.clone_edges.end += edges.end;
                                            if at > first {
                                                run.clone_edges.join_start += edges.start;
                                            }
                                            if at < last {
                                                run.clone_edges.join_end += edges.end;
                                            }
                                        }
                                    }
                                }
                            }
                            // Its alignment reads its parent's font (CSS 2
                            // §10.8.1), so its run is in the paragraph's style.
                            NodeType::Image if self.is_run_image(*child) => {
                                out.push(TextRun {
                                    text: boundary.inline_box(),
                                    style: rows.style(),
                                    edges: Default::default(),
                                    clone_edges: Default::default(),
                                    inline: Some(
                                        crate::text::inline_box::inline_image(self, *child)
                                            .reserved,
                                    ),
                                });
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    /// The string the `Text` leaf at `slot` shows: its `text` prop as its
    /// paragraph's runs carry it ([`Self::text_runs`]), for a host that
    /// paints from props rather than from runs. `capitalize` reads the
    /// runs before this one, so it asks the whole paragraph.
    pub fn shown_text(&self, slot: u32) -> Option<std::borrow::Cow<'_, str>> {
        let text = self.props[slot as usize].str(PropId::Text)?;
        let transform = self
            .computed_source(slot, StyleId::TextTransform)
            .text_transform;
        let hyphens = self.computed_source(slot, StyleId::Hyphens).hyphens;
        if self.node_types[slot as usize] != NodeType::Text
            || self.markup(slot) == crate::text::Markup::Markdown
            || self.has_atoms(slot)
        {
            return Some(text.into());
        }
        if transform != crate::TextTransform::Capitalize {
            return Some(hyphens.shown(transform.apply(text, "")));
        }
        let mut owner = slot;
        while self.is_inline_run(owner) {
            owner = self.parents[owner as usize]?;
        }
        let (mut runs, mut leaves) = (Vec::new(), Vec::new());
        self.text_runs(owner, &mut runs);
        self.text_leaves(owner, &mut leaves);
        let at = leaves.iter().position(|leaf| *leaf == slot)?;
        runs.into_iter().nth(at).map(|run| run.text)
    }

    /// Whether every advance along the lines of the paragraph `slot` owns is at least zero: no
    /// negative `text-indent`, and no run with a negative `letter-spacing` or an inline box with a
    /// negative padding, border or margin beside it. Then no part of a line is wider than the
    /// line, so the max-content lines are its lines at any width they fit, and its min-content
    /// width is at most its max-content width.
    pub(crate) fn advances_forward(&self, slot: u32) -> bool {
        self.computed_source(slot, StyleId::TextIndent).text_indent >= 0.0
            && self.runs_advance_forward(slot)
    }

    fn runs_advance_forward(&self, slot: u32) -> bool {
        self.computed_source(slot, StyleId::LetterSpacing)
            .letter_spacing
            >= 0.0
            && (self.props[slot as usize].str(PropId::Text).is_some()
                || self.children[slot as usize].iter().all(|&child| {
                    self.node_types[child as usize] != NodeType::Text
                        || !self.is_shown_run(child)
                        || {
                            let edges = crate::text::inline_box::inline_edges(self, child);
                            edges.start >= 0.0
                                && edges.end >= 0.0
                                && self.runs_advance_forward(child)
                        }
                }))
    }

    /// The leaves [`Self::text_runs`] makes a run of, in its order: its
    /// texts, and its images (LLP 1011.002).
    pub fn text_leaves(&self, slot: u32, out: &mut Vec<u32>) {
        if self.props[slot as usize].str(PropId::Text).is_some() {
            return out.push(slot);
        }
        for child in &self.children[slot as usize] {
            match self.node_types[*child as usize] {
                NodeType::Text if self.is_shown_run(*child) => self.text_leaves(*child, out),
                NodeType::Image if self.is_run_image(*child) => out.push(*child),
                _ => {}
            }
        }
    }

    /// Whether `leaf` or any ancestor up to and including `root` has `aria-hidden="true"`.
    fn aria_hidden_within(&self, mut leaf: u32, root: u32) -> bool {
        loop {
            if self.props(leaf).bool(PropId::AccessibilityElementsHidden) == Some(true) {
                return true;
            }
            if leaf == root {
                return false;
            }
            let Some(parent) = self.parent(leaf) else {
                return false;
            };
            leaf = parent;
        }
    }

    /// [`crate::NodeRef::read_runs`] of the paragraph at `slot`.
    pub(crate) fn read_runs(&self, slot: u32) -> Vec<Cow<'_, str>> {
        self.collect_runs(slot, false)
    }

    /// Spoken words of the paragraph at `slot`: [`Self::read_runs`] with every
    /// `aria-hidden` run (or run inside an `aria-hidden` ancestor) omitted.
    pub(crate) fn spoken_runs(&self, slot: u32) -> Vec<Cow<'_, str>> {
        self.collect_runs(slot, true)
    }

    fn collect_runs(&self, slot: u32, omit_aria_hidden: bool) -> Vec<Cow<'_, str>> {
        let (mut runs, mut leaves) = (Vec::new(), Vec::new());
        self.text_runs(slot, &mut runs);
        self.text_leaves(slot, &mut leaves);
        runs.into_iter()
            .zip(leaves)
            .map(|(run, leaf)| {
                if omit_aria_hidden && self.aria_hidden_within(leaf, slot) {
                    return "".into();
                }
                if run.inline.is_none() {
                    let markdown = self.markup(leaf) == crate::text::Markup::Markdown;
                    let atoms = self.has_atoms(leaf);
                    if markdown || atoms {
                        let markup_atoms = self.markup_atoms(leaf);
                        if let Some(plain) = crate::text::read_markup(
                            &run.text,
                            markdown,
                            markup_atoms.kinds,
                            markup_atoms.faces,
                            omit_aria_hidden,
                        ) {
                            return Cow::Owned(plain);
                        }
                    }
                    return run.text;
                }
                let props = self.props(leaf);
                if props.bool(PropId::AccessibilityElementsHidden) == Some(true)
                    || self.computed_source(leaf, StyleId::Visibility).visibility
                        != Visibility::Visible
                {
                    return "".into();
                }
                props.str(PropId::AccessibilityLabel).unwrap_or("").into()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_runs_flatten_inline_children() {
        let mut arena = NodeArena::new();
        let p = arena.alloc(1, NodeType::Text).unwrap();
        let r1 = arena.alloc(2, NodeType::Text).unwrap();
        let r2 = arena.alloc(3, NodeType::Text).unwrap();
        arena.set_children(p, vec![r1, r2]);
        arena.set_parent(r1, Some(p));
        arena.set_parent(r2, Some(p));
        arena.set_prop(r1, PropId::Text, "Hello ".into());
        arena.set_prop(r2, PropId::Text, "world".into());
        arena.style_mut(r2).font_size = 20.0;
        let mut runs = Vec::new();
        arena.text_runs(p, &mut runs);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "Hello ");
        assert_eq!(runs[1].text, "world");
        assert_eq!(runs[1].style.font_size, 20.0);
        assert!(arena.is_inline_run(r1));
        assert_eq!(arena.measure_owner(r2), p);
        // An own `text` prop suppresses the children.
        arena.set_prop(p, PropId::Text, "override".into());
        let mut runs = Vec::new();
        arena.text_runs(p, &mut runs);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "override");
    }

    #[test]
    fn read_runs_and_press_face_read_markdown_through_linked_reader() {
        fn stub_reader(
            source: &str,
            markdown: bool,
            _kinds: &str,
            _faces: &str,
            spoken: bool,
        ) -> String {
            if markdown {
                let plain = source.replace("**", "");
                if spoken && plain == "Save (S)" {
                    return "Save".into();
                }
                return plain;
            }
            source.to_owned()
        }
        crate::text::link_markup_reader(stub_reader);

        let mut arena = NodeArena::new();
        let button = arena.alloc(1, NodeType::Pressable).unwrap();
        let label = arena.alloc(2, NodeType::Text).unwrap();
        arena.set_children(button, vec![label]);
        arena.set_parent(label, Some(button));
        arena.set_prop(label, PropId::Markup, "markdown".into());
        arena.set_prop(label, PropId::Text, "**Save**".into());

        // `text_runs` keeps raw Markdown source for measure and paint.
        let mut runs = Vec::new();
        arena.text_runs(label, &mut runs);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "**Save**");

        // `read_runs`, `spoken_runs`, and `press_face` read plain display text.
        assert_eq!(arena.read_runs(label), vec![Cow::Borrowed("Save")]);
        assert_eq!(arena.spoken_runs(label), vec![Cow::Borrowed("Save")]);
        let face = arena.press_face(button).unwrap();
        assert!(face.fits);
        assert_eq!(face.title.as_deref(), Some("Save"));
        assert_eq!(face.spoken_title, None);

        // Spoken overrides propagate when spoken text differs from drawn text.
        arena.set_prop(label, PropId::Text, "**Save** (S)".into());
        let face = arena.press_face(button).unwrap();
        assert_eq!(face.title.as_deref(), Some("Save (S)"));
        assert_eq!(face.spoken_title.as_deref(), Some("Save"));
    }
}
