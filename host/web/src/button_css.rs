/// Whether the node uses the platform button face.
pub fn is_native_button(node_type: exact_kernel::NodeType, props: &exact_kernel::PropList) -> bool {
    node_type == exact_kernel::NodeType::Control
        && props.str(exact_kernel::PropId::Type) == Some("button")
}

/// The words for what a native button's author wrote of its size and padding, which the neutral
/// look reads: `data-exact-said`'s, and the tokens of a breakpoint's rule (the JS build's
/// `--exact-said-<word>`).
pub fn button_size_words(written: exact_kernel::StyleMask) -> impl Iterator<Item = &'static str> {
    use exact_kernel::StyleId::{
        Height, MaxHeight, MaxWidth, PaddingBottom, PaddingLeft, PaddingRight, PaddingTop, Width,
    };
    [
        ("width", &[Width][..]),
        ("max-width", &[MaxWidth][..]),
        ("height", &[Height][..]),
        ("max-height", &[MaxHeight][..]),
        ("padding-inline", &[PaddingLeft, PaddingRight][..]),
        ("padding-block", &[PaddingTop, PaddingBottom][..]),
    ]
    .into_iter()
    .filter_map(move |(word, ids)| ids.iter().any(|id| written.has(*id)).then_some(word))
}

/// A bare button's inline padding that `css` declares, copied to the custom properties a checked
/// menu's mark column adds to (neutral.css): the sheet cannot read the author's padding itself.
pub fn mark_padding(css: &str) -> String {
    let mut copies = String::new();
    for row in css.split(';') {
        for side in ["padding-left:", "padding-right:", "padding-inline-start:"] {
            if let Some(value) = row.strip_prefix(side) {
                copies.push_str("--exact-");
                copies.push_str(side);
                copies.push_str(value);
                copies.push(';');
            }
        }
    }
    copies
}

/// Face layout metadata beside the authored CSS; reset on each native button so
/// a parent's gap/direction/alignment never configures its semantic children.
pub(super) fn rows(
    style: &exact_kernel::StyleProps,
    out: &mut String,
    authored: &dyn Fn(&mut String, exact_kernel::StyleId) -> bool,
) {
    use exact_kernel::{FlexDirection, StyleId, TextAlign, WhiteSpace};
    for (id, value, gap, space) in [
        (
            StyleId::ColumnGap,
            style.column_gap,
            "--exact-button-column-gap",
            "--exact-button-column-space",
        ),
        (
            StyleId::RowGap,
            style.row_gap,
            "--exact-button-row-gap",
            "--exact-button-row-space",
        ),
    ] {
        if style.mask.has(id) {
            out.push_str(gap);
            out.push(':');
            if !authored(out, id) {
                out.push_str(&format!("{value}px"));
            }
            out.push(';');
            out.push_str(space);
            out.push_str(":\"\";");
        }
    }
    if style.mask.has(StyleId::FlexDirection) {
        let column = matches!(
            style.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        );
        out.push_str(if column {
            "--exact-button-leading-subtitle-areas:\"image\" \"space\" \"title\" \"subtitle\";--exact-button-trailing-subtitle-areas:\"title\" \"subtitle\" \"space\" \"image\";--exact-button-space-width:0px;--exact-button-space-height:var(--exact-button-row-gap,1em);--exact-button-columns:minmax(var(--exact-button-title-min,min-content),auto);--exact-button-space:var(--exact-button-row-space);--exact-button-stacked:1;"
        } else {
            "--exact-button-leading-subtitle-areas:\"image space title\" \"image space subtitle\";--exact-button-trailing-subtitle-areas:\"title space image\" \"subtitle space image\";--exact-button-space-width:var(--exact-button-column-gap,auto);--exact-button-space-height:0px;--exact-button-columns:auto auto minmax(var(--exact-button-title-min,min-content),auto);--exact-button-space:var(--exact-button-column-space);"
        });
    }
    // @ref LLP 1116 D1 — the title column keeps its min-content floor
    // (index.html), so a narrow row never cuts a word; a title the author
    // keeps to one line may still truncate.
    if style.mask.has(StyleId::WhiteSpace)
        && matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre)
    {
        out.push_str("--exact-button-title-min:0px;");
    }
    if style.mask.has(StyleId::FlexDirection) {
        out.push_str(if matches!(style.flex_direction, FlexDirection::Column | FlexDirection::ColumnReverse) {
            "--exact-button-leading-areas:\"image\" \"space\" \"title\";--exact-button-trailing-areas:\"title\" \"space\" \"image\";"
        } else {
            "--exact-button-leading-areas:\"image space title\";--exact-button-trailing-areas:\"title space image\";"
        });
    }
    if style.mask.has(StyleId::TextAlign) {
        let align = match style.text_align {
            TextAlign::Left | TextAlign::Start => "start",
            TextAlign::Right | TextAlign::End => "end",
            _ => "center",
        };
        out.push_str("--exact-button-align:");
        out.push_str(align);
        out.push(';');
    }
}

/// Face layout metadata for a native button's `@media` rule (`host/web-js/src/media.rs`),
/// mirroring [`face`] and resetting base overrides when the rule switches direction, wrap,
/// line clamp, display or clears a face row.
pub fn media_face_rows(
    style: &exact_kernel::StyleProps,
    clears: &[exact_kernel::StyleId],
    css: &mut String,
) {
    use exact_kernel::{Display, FlexDirection, StyleId, WhiteSpace};
    let authored_css = css.clone();
    rows(style, css, &|out, id| {
        let property = match id {
            StyleId::RowGap => "row-gap:",
            StyleId::ColumnGap => "column-gap:",
            _ => return false,
        };
        if let Some(value) = authored_css
            .split(';')
            .find_map(|row| row.strip_prefix(property))
        {
            out.push_str(value);
            true
        } else {
            false
        }
    });
    if style.mask.has(StyleId::FlexDirection)
        && !matches!(
            style.flex_direction,
            FlexDirection::Column | FlexDirection::ColumnReverse
        )
    {
        css.push_str("--exact-button-stacked:initial;");
    }
    if style.mask.has(StyleId::WhiteSpace)
        && !matches!(style.white_space, WhiteSpace::Nowrap | WhiteSpace::Pre)
    {
        css.push_str("--exact-button-title-min:initial;");
    }
    if style.mask.has(StyleId::LineClamp) {
        *css = css.replace("display:-webkit-box;", "");
        if style.line_clamp > 0 {
            css.push_str(&format!(
                "--exact-button-clamp:{};--exact-button-title-display:-webkit-box;--exact-button-title-overflow:hidden;",
                style.line_clamp
            ));
        } else {
            css.push_str(
                "--exact-button-clamp:initial;--exact-button-title-display:initial;--exact-button-title-overflow:initial;",
            );
        }
    }
    if style.mask.has(StyleId::Display) && style.display != Display::None {
        css.push_str("display:grid;");
    }
    for &id in clears {
        match id {
            StyleId::ColumnGap => {
                css.push_str("--exact-button-column-gap:initial;--exact-button-column-space:\" \";");
            }
            StyleId::RowGap => {
                css.push_str("--exact-button-row-gap:initial;--exact-button-row-space:\" \";");
            }
            StyleId::FlexDirection => css.push_str(
                "--exact-button-leading-areas:initial;--exact-button-trailing-areas:initial;--exact-button-leading-subtitle-areas:initial;--exact-button-trailing-subtitle-areas:initial;--exact-button-space-width:initial;--exact-button-space-height:initial;--exact-button-columns:initial;--exact-button-space:var(--exact-button-column-space);--exact-button-stacked:initial;",
            ),
            StyleId::WhiteSpace => css.push_str("--exact-button-title-min:initial;"),
            StyleId::TextAlign => css.push_str("--exact-button-align:initial;"),
            StyleId::LineClamp => css.push_str(
                "--exact-button-clamp:initial;--exact-button-title-display:initial;--exact-button-title-overflow:initial;",
            ),
            StyleId::Display => css.push_str("display:grid;"),
            _ => {}
        }
    }
}

/// Project a native button and its semantic face rows before browser layout.
pub(super) fn face(node: &exact_kernel::NodeFacts<'_>, mut css: String) -> String {
    use exact_kernel::{NodeType, StyleId};
    if is_native_button(node.node_type, node.props) {
        let authored_css = css.clone();
        rows(node.style, &mut css, &|out, id| {
            let property = match id {
                StyleId::RowGap => "row-gap:",
                StyleId::ColumnGap => "column-gap:",
                _ => return false,
            };
            if let Some(value) = authored_css
                .split(';')
                .find_map(|row| row.strip_prefix(property))
            {
                out.push_str(value);
                true
            } else {
                false
            }
        });
        // Children are semantic face fields, arranged by the browser before paint.
        if node.style.display != exact_kernel::Display::None {
            css.push_str("display:grid;");
        }
        if node.style.mask.has(StyleId::LineClamp) {
            css = css.replace("display:-webkit-box;", "");
            if node.style.line_clamp > 0 {
                css.push_str(&format!(
                    "--exact-button-clamp:{};--exact-button-title-display:-webkit-box;--exact-button-title-overflow:hidden;",
                    node.style.line_clamp
                ));
            }
        }
    }
    if node.node_type == NodeType::Pressable {
        css.push_str(&mark_padding(&css));
    }
    // A face text's own clamp overrides the button's inherited clamp.
    if node.node_type == NodeType::Text && node.style.mask.has(StyleId::LineClamp) {
        css.push_str(&format!(
            "--exact-button-clamp:{};--exact-button-title-display:{};--exact-button-title-overflow:{};",
            node.style.line_clamp,
            if node.style.line_clamp > 0 {
                "-webkit-box"
            } else {
                "block"
            },
            if node.style.line_clamp > 0 {
                "hidden"
            } else {
                "clip"
            }
        ));
    }
    if node.node_type == NodeType::Image {
        for (id, name) in [(StyleId::FontSize, "size"), (StyleId::FontWeight, "weight")] {
            if node.style.mask.has(id) {
                css.push_str(&format!("--exact-symbol-{name}-authored:1;"));
            }
        }
    }
    css
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_column_without_authored_gap_uses_a_font_line_box() {
        use exact_kernel::{StyleId, StyleProps, StyleValue};
        let mut style = StyleProps::default();
        style
            .set_dynamic(StyleId::FlexDirection, &StyleValue::Text("column".into()))
            .unwrap();
        let mut css = String::new();
        super::rows(&style, &mut css, &|_, _| false);
        assert!(
            css.contains("--exact-button-space-height:var(--exact-button-row-gap,1em);"),
            "{css}"
        );
        // A column says so, for its symbol's overhang (neutral.css).
        assert!(css.contains("--exact-button-stacked:1;"), "{css}");
        style
            .set_dynamic(StyleId::RowGap, &StyleValue::Number(0.0))
            .unwrap();
        css.clear();
        super::rows(&style, &mut css, &|_, _| false);
        assert!(css.contains("--exact-button-row-gap:0px;"), "{css}");
    }

    #[test]
    fn a_bare_button_copies_its_inline_padding_for_the_menu_mark() {
        use exact_kernel::{NodeFacts, NodeType, PropList, StyleProps};
        let style = StyleProps::default();
        let props = PropList::new();
        let node = |node_type| NodeFacts {
            id: 1,
            node_type,
            style: &style,
            props: &props,
            is_root: false,
            inline_run: false,
            symbol_color: false,
            has_looks: false,
        };
        let written = "padding-top:4px;padding-right:calc(2px + 1em);padding-left:4px;";
        assert_eq!(
            super::face(&node(NodeType::Pressable), written.into()),
            format!("{written}--exact-padding-right:calc(2px + 1em);--exact-padding-left:4px;")
        );
        // The sheet's mirrored side, the end of an unsaid pair, is not the mark's.
        let unsaid = "padding-inline-start:8px;padding-inline-end:8px;";
        assert_eq!(
            super::face(&node(NodeType::Pressable), unsaid.into()),
            format!("{unsaid}--exact-padding-inline-start:8px;")
        );
        assert_eq!(super::face(&node(NodeType::View), written.into()), written);
    }
}
