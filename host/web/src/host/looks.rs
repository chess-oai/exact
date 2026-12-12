//! A node's `:hover` and `:focus-visible` looks on the page (LLP 1121 D8,
//! stage 8 B), as one rule a state in the page's looks sheet, composed in
//! that order over the node's inline base, so rows a look doesn't name show
//! the base. They show at once (no transition: a look's colours snap, under
//! Reduce Motion too), and under the shell's pressed paint, which `:active`
//! lowers to (LLP 1061 D7, the input glue's important rule per painting node).

use super::*;
use exact_kernel::{StyleId, StyleProps, LOOK_HOVER};

/// Each look's declarations; a look with none is left out. `css` writes
/// them ([`crate::css::css_text`], or the JS target's relative form).
pub fn declarations(
    looks: &[(u8, StyleProps)],
    css: impl Fn(&StyleProps) -> String,
) -> Vec<(u8, String)> {
    (looks.iter())
        .map(|(state, look)| {
            let mut decls = css(look);
            // `clears::push` omits `outline-style:unset` for bare nodes so static `outline="unset"`
            // never hides the UA `:focus-visible` ring; `:focus-visible` rewrites it to `revert!important`.
            if *state == exact_kernel::LOOK_FOCUS_VISIBLE
                && look.written.has(StyleId::OutlineStyle)
                && !look.mask.has(StyleId::OutlineStyle)
            {
                decls.push_str("outline-style:unset;");
            }
            (*state, decls)
        })
        .filter(|(_, css)| !css.is_empty())
        .collect()
}

/// The looks' [`declarations`] for the element `at` selects, as page rules,
/// empty for none: `:hover` (where a pointer hovers and the last one used
/// was no finger, the input glue's `data-exact-input`), then
/// `:focus-visible`, the last winning, each also where it is held; a
/// disabled node takes none.
pub fn rules(at: &str, looks: &[(u8, String)]) -> String {
    let mut out = String::new();
    for (state, css) in looks {
        let (shadow, own): (Vec<_>, Vec<_>) = css
            .split_terminator(';')
            .partition(|row| row.trim_start().starts_with("box-shadow:"));
        let mut invalid_outline = String::new();
        let mut rows = String::new();
        let mut held_rows = String::new();
        let mut has_solid_outline = false;
        let mut has_outline_style = false;
        let mut wrote_offset = false;
        let mut held_differs = false;
        for row in &own {
            let trimmed = row.trim_start();
            if let Some(scale) = trimmed.strip_prefix("scale:") {
                let decl = format!(
                    "--exact-scale:{scale}!important;scale:calc(var(--exact-scale,1) * var(--exact-press-factor,1))!important;"
                );
                rows.push_str(&decl);
                held_rows.push_str(&decl);
            } else if *state == exact_kernel::LOOK_FOCUS_VISIBLE
                && trimmed == "outline-offset:unset"
            {
                // `outline-offset` is only written in `:focus-visible`, so omitting `unset`
                // keeps the platform stylesheet's offset (`2px`, `-2px`, `0`) intact.
            } else if *state == exact_kernel::LOOK_FOCUS_VISIBLE
                && matches!(
                    trimmed,
                    "outline-style:unset" | "outline-width:unset" | "outline-color:unset"
                )
            {
                // `outline-style` is not inherited, so CSS `unset` resolves to `initial` (`none`);
                // `revert` restores the browser's focus ring over a base `outline="none"`, and
                // the companion rule below restores Exact's invalid-field focus ring (`index.html`).
                // On a held unfocused node (`[data-exact-held~=focus-visible]`), `revert` consults
                // the browser's unfocused state (`none`), so give the held rule the platform ring.
                let prop = trimmed.split_once(':').expect("colon").0;
                if prop == "outline-style" {
                    has_outline_style = true;
                }
                write!(rows, "{prop}:revert!important;").expect("a String");
                let held_decl = match prop {
                    "outline-style" => "outline-style:auto!important;",
                    "outline-width" => "outline-width:1px!important;",
                    _ => "outline-color:AccentColor!important;outline-color:-webkit-focus-ring-color!important;",
                };
                held_rows.push_str(held_decl);
                held_differs = true;
                let invalid_val = match prop {
                    "outline-style" => "solid",
                    "outline-width" => "2px",
                    _ => "var(--exact-system-red)",
                };
                write!(invalid_outline, "{prop}:{invalid_val}!important;").expect("a String");
            } else {
                if trimmed == "outline-style:solid" {
                    has_solid_outline = true;
                    has_outline_style = true;
                } else if trimmed.starts_with("outline-style:") {
                    has_outline_style = true;
                } else if trimmed.starts_with("outline-offset:") {
                    wrote_offset = true;
                }
                write!(rows, "{row}!important;").expect("a String");
                write!(held_rows, "{row}!important;").expect("a String");
            }
        }
        // A hover look is the whole hover, as `:active` is the whole press: it
        // replaces the neutral look's unsaid wash on this node, and a bar
        // button's dim (neutral.css, LLP 1129), and no image of the author's.
        if *state == LOOK_HOVER {
            let clear = "--exact-hover-wash:none!important;--exact-hover-dim:1!important;";
            rows.push_str(clear);
            held_rows.push_str(clear);
        }
        // Bare controls restore `outline: revert; outline-offset: 2px` in
        // index.html; an authored solid `:focus-visible outline` without an
        // explicit `outline-offset` (including when cleared with `unset`)
        // starts at CSS's initial `0px`, not that 2px.
        if *state == exact_kernel::LOOK_FOCUS_VISIBLE && has_solid_outline && !wrote_offset {
            rows.push_str("outline-offset:0px!important;");
            held_rows.push_str("outline-offset:0px!important;");
        }
        if !rows.is_empty() {
            if held_differs {
                // Emit the held rule before real `:focus-visible` (equal specificity) so a
                // really-focused element keeps `revert!important`, while an unfocused held
                // element shows the platform ring without moving keyboard focus.
                write!(
                    out,
                    "{at}[data-exact-held~=focus-visible]{ENABLED}{{{held_rows}}}{at}:focus-visible{ENABLED}{{{rows}}}",
                )
                .expect("a String");
            } else {
                holding(&mut out, *state, at, &rows, str::to_string);
            }
        }
        // When `:focus-visible` restyles `outline-offset` alone, an unfocused held element
        // receives neither UA `:focus-visible` nor `index.html`'s bare-control `outline: revert`.
        // Apply the platform ring (and invalid-field ring) non-`!important` at one `#exact-root`
        // specificity so it beats `all: unset` and `#exact-root [data-native]` while yielding to
        // any authored `outline="none"` (`#exact-root#exact-root` / inline).
        if *state == exact_kernel::LOOK_FOCUS_VISIBLE && wrote_offset && !has_outline_style {
            let held = format!(
                "#exact-root {at}[data-exact-held~=focus-visible]:not(:focus-visible){ENABLED}"
            );
            write!(
                out,
                "{held}{{{HELD_PLATFORM_OUTLINE}}}{held}{INVALID_FIELD}{{{HELD_INVALID_OUTLINE}}}",
            )
            .expect("a String");
        }
        if !invalid_outline.is_empty() {
            // Match `index.html`'s invalid-field focus ring selector (LLP 1116.005 D8),
            // which `revert!important` above otherwise discards as an author-origin rule.
            holding(&mut out, *state, at, &invalid_outline, |owner| {
                format!("{owner}{INVALID_FIELD}")
            });
        }
        if !shadow.is_empty() {
            // A grouped section owns the state, including hover over its
            // header, but casts on the card. `each` may wrap the section.
            let section =
                ":where(:is([data-liststyle],[data-liststyle]>[data-exact-list-item])>section)";
            let rows = shadow
                .iter()
                .map(|row| format!("{row}!important;"))
                .collect::<String>();
            holding(&mut out, *state, at, &rows, |owner| {
                format!("{owner}:not({section}),{owner}{section}>div")
            });
        }
    }
    out
}

/// How many looks, nearest first, whose colour reaches a boundary `modes.js`
/// names by position (`data-x-lc="1:M 2:N"`); one further out takes the last.
pub const LOOK_DEPTH: usize = 3;

/// A selector, for [`colour_below`], of the boundaries under a holder that
/// the JS target marks with look set `set` (`modes.js`, `data-x-lc`). A
/// nearer position repeats its attribute more, so the nearest look that
/// holds wins, as CSS inheritance would have it.
pub fn marked(set: usize) -> impl Fn(&str) -> String {
    let below: Vec<String> = (1..=LOOK_DEPTH)
        .map(|k| format!("[data-x-lc~=\"{k}:{set}\"]").repeat(LOOK_DEPTH + 1 - k))
        .collect();
    move |holder| {
        (below.iter())
            .map(|b| format!(":where({holder}) {b}"))
            .collect::<Vec<_>>()
            .join(",")
    }
}

/// Each look's `color` as page rules, in [`rules`]' order, on the
/// boundaries that `below` selects under the holder `at` selects; `below`
/// takes the holder's selector while the state holds. Empty for none. A mode
/// or `color-scheme` boundary that does not set its own colour writes an
/// inherited token colour again on itself, in its own modes (LLP 1121 D7),
/// which would stop the look's; a rule on the boundary gives it the look's
/// colour, which its subtree inherits. The holder is in `:where()`, so the
/// boundary's own look wins.
pub fn colour_below(at: &str, looks: &[(u8, String)], below: impl Fn(&str) -> String) -> String {
    let mut out = String::new();
    for (state, css) in looks {
        let row = (css.split_terminator(';')).find(|row| row.trim_start().starts_with("color:"));
        if let Some(row) = row {
            holding(&mut out, *state, at, &format!("{row}!important;"), &below);
        }
    }
    out
}

/// A disabled box says `disabled` (a bool's text; none, or "false", is enabled).
const ENABLED: &str = ":not(:disabled,[disabled]:not([disabled=\"false\"]))";
const INVALID_FIELD: &str = ":is(input[data-native],:is(textarea,div:where(.exact-plain-atom-editor))[data-native],input[data-exact-field],select:not([multiple]))[aria-invalid=\"true\"]";
const HELD_PLATFORM_OUTLINE: &str = "outline-style:auto;outline-width:1px;outline-color:AccentColor;outline-color:-webkit-focus-ring-color;";
const HELD_INVALID_OUTLINE: &str =
    "outline-style:solid;outline-width:2px;outline-color:var(--exact-system-red);";

/// Companion rules emitted after a `@media` rule containing `outline-style:revert;` so an
/// unfocused held node (`[data-exact-held~=focus-visible]`) gets the platform ring (and an
/// invalid field keeps Exact's invalid-field ring on both held and real `:focus-visible`) at
/// the same specificity as `selector`, via `:where(...)`, so any later `@media` `outline="none"`
/// still wins in cascade order.
pub fn media_outline_revert_rules(cond: &str, selector: &str) -> String {
    format!(
        "@media {cond}{{{selector}:where([data-exact-held~=focus-visible]:not(:focus-visible){ENABLED}){{{HELD_PLATFORM_OUTLINE}}}{selector}:where(:is([data-exact-held~=focus-visible],:focus-visible){ENABLED}{INVALID_FIELD}){{{HELD_INVALID_OUTLINE}}}}}"
    )
}

/// `rows` as look `state`'s rule on what `selector` makes of each selector
/// of the element `at` selects while the state holds (that selector itself,
/// for the element's own rule).
fn holding(out: &mut String, state: u8, at: &str, rows: &str, selector: impl Fn(&str) -> String) {
    match state {
        // A held state (LLP 1122 D8, `data-exact-held`) is the state's own
        // rule, whatever the pointer (the input glue's `hold`).
        LOOK_HOVER => write!(
            out,
            "@media (any-hover:hover){{{}{{{rows}}}}}{}{{{rows}}}",
            selector(&format!(
                ":where(html:not([data-exact-input=touch])) {at}:hover{ENABLED}"
            )),
            selector(&format!("{at}[data-exact-held~=hover]{ENABLED}")),
        ),
        _ => write!(
            out,
            "{},{}{{{rows}}}",
            selector(&format!("{at}:focus-visible{ENABLED}")),
            selector(&format!("{at}[data-exact-held~=focus-visible]{ENABLED}")),
        ),
    }
    .expect("a String");
}

/// The element of view `id`.
fn view(id: ViewId) -> String {
    format!("[data-view=\"{id}\"]")
}

/// Whether a node with `style` sets its own colour, which the colour above
/// it does not reach: written, not a clear and not a boundary's implied row.
fn sets_colour(style: &StyleProps) -> bool {
    style.mask.has(StyleId::TextColor) && style.written.has(StyleId::TextColor)
}

/// What a mode or `color-scheme` boundary (LLP 1121 D7) that does not set
/// its own colour takes from above it, as `modes.js` finds it on the JS
/// target.
struct Above {
    /// The views whose colour reaches it, nearest first: those up to the
    /// nearest that sets its colour, that one included. Their looks' colour
    /// and their press's colour reach it (a press's only when
    /// [`Above::from`] is set).
    views: Vec<ViewId>,
    /// The nearest view that sets its colour, when the boundary writes that
    /// colour again (its implied row): a press on that view, or on a view
    /// between it and the boundary, paints the boundary too (the input
    /// glue's `pressBelow`).
    from: Option<ViewId>,
}

impl<D: DataSource> Host<D> {
    /// What view `id` takes from above it as a boundary; `None` for a view
    /// that is no boundary or sets its own colour.
    fn above(&self, id: ViewId) -> Option<Above> {
        let kernel = self.runner.kernel();
        let node = kernel.node(id)?;
        if !self.runner.is_boundary(id) || sets_colour(node.style) {
            return None;
        }
        let (mut views, mut from) = (Vec::new(), None);
        let mut up = node.parent.and_then(|p| kernel.node(p));
        while let Some(at) = up {
            views.push(at.id);
            if sets_colour(at.style) {
                from = node.style.mask.has(StyleId::TextColor).then_some(at.id);
                break;
            }
            up = at.parent.and_then(|p| kernel.node(p));
        }
        Some(Above { views, from })
    }

    /// Boundary `id`'s rules from the views above it, the farthest first so
    /// that the nearest wins: each view's look colour, resolved in the
    /// boundary's tuple. When the boundary writes the nearest view's colour
    /// again, also each pressable view's press colour
    /// (`--exact-press-color-below-<view>`): resolved there when it read a
    /// token, else `initial`, so that the input glue takes the pressed view's
    /// own press colour, not one an outer boundary resolved in its tuple. The
    /// glue paints the boundary with it when that view is pressed.
    fn boundary_rules(&self, id: ViewId, above: &Above) -> String {
        let (at, fonts) = (view(id), &self.font_names);
        let kernel = self.runner.kernel();
        let tuple = self.runner.tuple_at(id);
        let (mut out, mut presses) = (String::new(), String::new());
        for &up in above.views.iter().rev() {
            let looks = self.runner.looks_in(up, tuple);
            let looks = declarations(&looks, |l| crate::css::css_text(l, fonts).0);
            out += &colour_below(&view(up), &looks, |h| format!(":where({h}) {at}"));
            let pressable = kernel
                .node(up)
                .is_some_and(|n| n.style.mask.has(StyleId::PressColor));
            if above.from.is_some() && pressable {
                let press = self.runner.row_in(up, StyleId::PressColor, tuple);
                let colour =
                    press.map_or_else(|| "initial".into(), |p| crate::css::colour(p.press_color));
                write!(presses, "--exact-press-color-below-{up}:{colour};").expect("a String");
            }
        }
        if !presses.is_empty() {
            write!(out, "{at}{{{presses}}}").expect("a String");
        }
        out
    }

    /// Send view `id`'s look rules, and as a boundary its `data-exact-from`,
    /// when they changed (`""` and `None` clear them). A boundary's rules
    /// from above it ([`Host::boundary_rules`]) come before its own.
    pub(in crate::host) fn emit_looks(&mut self, id: ViewId, batch: &mut Batch) {
        let Some(node) = self.runner.kernel().node(id) else {
            return;
        };
        let above = self.above(id);
        let mut out = above
            .as_ref()
            .map_or_else(String::new, |a| self.boundary_rules(id, a));
        let fonts = &self.font_names;
        out += &rules(
            &view(id),
            &declarations(node.looks(), |l| crate::css::css_text(l, fonts).0),
        );
        let from = above.as_ref().and_then(|a| a.from);
        match above {
            Some(_) => self.boundaries.insert(id),
            None => self.boundaries.remove(&id),
        };
        let m = self.mirror.entry(id).or_default();
        if out != m.looks {
            batch.looks(id, &out);
            m.looks = out;
        }
        if from != m.from {
            match from {
                Some(from) => batch.props(id, &[(FROM, from.to_string())], &[]),
                None => batch.props(id, &[], &[FROM]),
            }
            m.from = from;
        }
    }

    /// Each boundary's look rules and `data-exact-from` again, after a
    /// batch that commits, as `modes.js` writes them after each commit: a
    /// look, a colour or a pin above one may change with nothing of its own.
    pub(in crate::host) fn emit_boundaries(&mut self, batch: &mut Batch) {
        for id in self.boundaries.clone() {
            self.emit_looks(id, batch);
        }
    }

    /// Forget destroyed view `id`'s looks: its mirror, and its look rules on
    /// the page.
    pub(in crate::host) fn forget_looks(&mut self, id: ViewId, batch: &mut Batch) {
        self.boundaries.remove(&id);
        if self.mirror.remove(&id).is_some_and(|m| !m.looks.is_empty()) {
            batch.looks(id, "");
        }
    }
}

/// A boundary's attribute naming [`Above::from`].
const FROM: &str = "data-exact-from";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_compose_hover_then_focus_over_the_base() {
        let mut hover = StyleProps::default().with_rows(|rows| {
            rows.opacity = 0.5;
        });
        hover.mask.set(exact_kernel::StyleId::Opacity);
        let looks = [
            (LOOK_HOVER, hover.clone()),
            (exact_kernel::LOOK_FOCUS_VISIBLE, hover),
        ];
        let css = rules(
            "[data-view=\"4\"]",
            &declarations(&looks, |l| crate::css::css_text(l, &[]).0),
        );
        let at = |s: &str| css.find(s).unwrap_or_else(|| panic!("{s} in {css}"));
        assert!(at(":hover") < at("[data-exact-held~=hover]"), "{css}");
        assert!(
            at("[data-exact-held~=hover]") < at(":focus-visible"),
            "{css}"
        );
        assert!(
            css.contains("[data-exact-held~=focus-visible]"),
            "a held state's rule: {css}"
        );
        assert!(css.contains("opacity:0.5!important"), "{css}");
        assert_eq!(
            css.matches("--exact-hover-wash:none!important;--exact-hover-dim:1!important").count(),
            2,
            "the hover replaces the unsaid wash and a bar button's dim, held too, and the focus does not: {css}"
        );
        assert!(
            !css.contains("transition"),
            "the rules add no transition: {css}"
        );
        assert!(rules("x", &[]).is_empty(), "no looks, no rule");
    }

    #[test]
    fn looks_emit_text_decoration_and_focus_visible_outline() {
        use exact_kernel::{StyleId, StyleValue, LOOK_FOCUS_VISIBLE};
        let mut hover = StyleProps::default();
        for (id, text) in [
            (StyleId::TextDecorationLine, "underline"),
            (StyleId::TextDecorationStyle, "wavy"),
            (StyleId::TextDecorationColor, "#cc0000"),
            (StyleId::TextDecorationThickness, "2px"),
        ] {
            hover
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let mut focus_no_offset = StyleProps::default();
        for (id, text) in [
            (StyleId::OutlineStyle, "solid"),
            (StyleId::OutlineWidth, "2px"),
            (StyleId::OutlineColor, "#0066cc"),
        ] {
            focus_no_offset
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        let mut focus_with_offset = focus_no_offset.clone();
        focus_with_offset
            .set_dynamic(StyleId::OutlineOffset, &StyleValue::Text("4px".into()))
            .unwrap();

        let css = rules(
            "[data-view=\"9\"]",
            &declarations(
                &[(LOOK_HOVER, hover), (LOOK_FOCUS_VISIBLE, focus_no_offset)],
                |l| crate::css::css_text(l, &[]).0,
            ),
        );
        for decl in [
            "text-decoration-line:underline!important;",
            "text-decoration-style:wavy!important;",
            "text-decoration-color:rgba(204,0,0,1)!important;",
            "text-decoration-thickness:2px!important;",
            "outline-style:solid!important;",
            "outline-width:2px!important;",
            "outline-color:rgba(0,102,204,1)!important;",
            "outline-offset:0px!important;",
        ] {
            assert!(css.contains(decl), "missing `{decl}` in {css}");
        }

        let offset_css = rules(
            "[data-view=\"10\"]",
            &declarations(&[(LOOK_FOCUS_VISIBLE, focus_with_offset)], |l| {
                crate::css::css_text(l, &[]).0
            }),
        );
        assert!(
            offset_css.contains("outline-offset:4px!important;"),
            "{offset_css}"
        );
        assert!(
            !offset_css.contains("outline-offset:0px!important;"),
            "{offset_css}"
        );

        let mut focus_unset = StyleProps::default();
        for id in [
            StyleId::OutlineWidth,
            StyleId::OutlineStyle,
            StyleId::OutlineColor,
        ] {
            focus_unset.written.set(id);
        }
        let unset_css = rules(
            "[data-view=\"11\"]",
            &declarations(&[(LOOK_FOCUS_VISIBLE, focus_unset)], |l| {
                crate::css::css_text(l, &[]).0
            }),
        );
        for decl in [
            "outline-style:revert!important;",
            "outline-width:revert!important;",
            "outline-color:revert!important;",
            "outline-style:auto!important;",
            "outline-width:1px!important;",
            "outline-color:AccentColor!important;outline-color:-webkit-focus-ring-color!important;",
            "[aria-invalid=\"true\"]{",
            "outline-style:solid!important;",
            "outline-width:2px!important;",
            "outline-color:var(--exact-system-red)!important;",
        ] {
            assert!(unset_css.contains(decl), "missing `{decl}` in {unset_css}");
        }
        assert!(
            unset_css.find("[data-exact-held~=focus-visible]").unwrap()
                < unset_css.find(":focus-visible").unwrap(),
            "held focus rule precedes real :focus-visible so real focus keeps revert: {unset_css}"
        );
        assert!(!unset_css.contains("outline-style:unset"), "{unset_css}");

        // Clearing `outline-offset` with `unset` beside a solid outline still zeroes the bare
        // control's 2px platform offset, matching omitting `outline-offset`.
        let mut focus_solid_unset_offset = StyleProps::default();
        for (id, text) in [
            (StyleId::OutlineStyle, "solid"),
            (StyleId::OutlineWidth, "2px"),
            (StyleId::OutlineColor, "#cc0000"),
        ] {
            focus_solid_unset_offset
                .set_dynamic(id, &StyleValue::Text(text.into()))
                .unwrap();
        }
        focus_solid_unset_offset.written.set(StyleId::OutlineOffset);
        let unset_offset_css = rules(
            "[data-view=\"12\"]",
            &declarations(&[(LOOK_FOCUS_VISIBLE, focus_solid_unset_offset)], |l| {
                crate::css::css_text(l, &[]).0
            }),
        );
        assert!(
            unset_offset_css.contains("outline-offset:0px!important;"),
            "solid outline with cleared outline-offset must emit 0px: {unset_offset_css}"
        );
        assert!(
            !unset_offset_css.contains("outline-offset:unset"),
            "{unset_offset_css}"
        );

        // Offset-only `:focus-visible` gives held unfocused elements the platform ring (and
        // invalid-field ring) non-`!important` so explicit `outline="none"` still wins.
        let mut focus_offset_only = StyleProps::default();
        focus_offset_only
            .set_dynamic(StyleId::OutlineOffset, &StyleValue::Text("4px".into()))
            .unwrap();
        let offset_only_css = rules(
            "[data-view=\"13\"]",
            &declarations(&[(LOOK_FOCUS_VISIBLE, focus_offset_only)], |l| {
                crate::css::css_text(l, &[]).0
            }),
        );
        assert!(
            offset_only_css.contains(
                "#exact-root [data-view=\"13\"][data-exact-held~=focus-visible]:not(:focus-visible)"
            ),
            "{offset_only_css}"
        );
        assert!(
            offset_only_css.contains("outline-style:auto;outline-width:1px;"),
            "{offset_only_css}"
        );
        assert!(
            offset_only_css
                .contains("[aria-invalid=\"true\"]{outline-style:solid;outline-width:2px;"),
            "{offset_only_css}"
        );

        // `:hover` `currentcolor` decoration uses `--exact-decoration-current` (resolved to
        // placeholder ink on empty fields by `neutral.css`/`markup-editor.js`, else `currentcolor`).
        let mut hover_current = StyleProps::default();
        hover_current
            .set_dynamic(
                StyleId::TextDecorationLine,
                &StyleValue::Text("underline".into()),
            )
            .unwrap();
        hover_current
            .set_dynamic(
                StyleId::TextDecorationColor,
                &StyleValue::Text("currentcolor".into()),
            )
            .unwrap();
        let current_css = rules(
            "[data-view=\"14\"]",
            &declarations(&[(LOOK_HOVER, hover_current)], |l| {
                crate::css::css_text(l, &[]).0
            }),
        );
        assert!(
            current_css.contains(
                "text-decoration-color:var(--exact-decoration-current,currentcolor)!important;"
            ),
            "{current_css}"
        );
        assert!(
            !css.contains("--exact-decoration-current"),
            "explicit decoration color must not reference --exact-decoration-current: {css}"
        );
    }
}
