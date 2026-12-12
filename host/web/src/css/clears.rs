//! Explicit CSS clears use the host's mapping for non-CSS rows.
use super::{side_or_property, StyleId, StyleProps};

/// False lets the existing special lowering serialize the row's initial
/// value, or report an unsupported row. Those rows are not CSS properties.
/// A padding or margin side clears the property its value would declare.
pub(super) fn push(out: &mut String, style: &StyleProps, id: StyleId, press: bool) -> bool {
    use StyleId::*;
    // @ref LLP 1123 D17 — a form the browser has no counterpart for clears nothing, as it writes nothing
    if super::browserless_form(id).is_some() {
        return false;
    }
    match id {
        ObjectPosition => out.push_str("--exact-object-position:50% 50%;object-position:50% 50%;"),
        ObjectFit => out.push_str("object-fit:unset;--exact-tint-size:100% 100%;"),
        TintColor | ExitAnimation | DragTimeline | AnimationTimeline | AnimationRange
        | TimelineScope | SafeAreaProperties | LayoutTransition | PressScale | PressHaptic
        | ControlCornerStyle | Fit | LineClamp | RotateAxis | TranslateZ | TranslatePercent
        | SymbolRendering | TintAdjustment | SymbolPalette | SymbolValue | SymbolEffect
        | ContentTransition | HoverEffect | SmartInvert | AnimationTrigger | AnchorTop
        | AnchorBottom => return false,
        // The name and the drag code's copy of it (css.rs).
        ScrollTimelineName => {
            out.push_str("scroll-timeline-name:unset;--exact-scroll-timeline:unset;")
        }
        ViewTimelineName => out.push_str("view-timeline-name:unset;--exact-view-timeline:unset;"),
        // `scale` remains the feedback product; an unset own factor is one.
        Scale if press => out.push_str("--exact-scale:1;--exact-scale-y:1;"),
        AccentColor => out.push_str("accent-color:unset;--exact-accent:unset;"),
        // A clear is unsaid, as `auto` is (selection.rs): no declaration, so the
        // page's sheet decides.
        UserSelect => {}
        // Bare-node `outline="unset"` leaves the platform focus ring intact: `outline-style`
        // is non-inherited, so `outline-style:unset` computes to `none` and hides the UA
        // `:focus-visible` ring. `:focus-visible` looks emit their own clear in `looks::declarations`.
        OutlineStyle => {}
        // Which names a pair's sides take writes nothing (css.rs), so neither does a clear.
        PaddingInlineSides | MarginInlineSides | InsetInlineSides => {}
        // The absent part uses the shell's platform placeholder fallback.
        PlaceholderColor => out.push_str("--exact-placeholder-color:initial;"),
        // Clearing `text-decoration-color` returns to `currentcolor` (the placeholder's foreground on empty fields).
        TextDecorationColor => {
            out.push_str("text-decoration-color:var(--exact-decoration-current,currentcolor);")
        }
        // And the platform's dim beneath a dialog.
        BackdropColor => out.push_str("--exact-backdrop-color:initial;"),
        BackdropPartFilter => out.push_str("--exact-backdrop-filter:initial;"),
        // Cleared control size returns to unsaid inheritance/UA font and platform touch floor.
        ControlSize => {
            out.push_str("--exact-control-font-size:initial;--exact-touch-floor:initial;")
        }
        // No pressed paint is no declaration: the glue and the shell's
        // dim read one's presence (LLP 1061 D7).
        PressOpacity
        | PressOpacityTo
        | PressBackgroundColor
        | PressColor
        | PressTranslate
        | PressTranslatePercent
        | PressTransition => {}
        // Both spellings, as a value writes them (css.rs, LLP 1019 D12).
        FontSmoothing => {
            out.push_str("-webkit-font-smoothing:unset;-moz-osx-font-smoothing:unset;")
        }
        BoxDecorationBreak => {
            out.push_str("-webkit-box-decoration-break:unset;box-decoration-break:unset;")
        }
        _ => {
            side_or_property(out, style, id);
            out.push_str(":unset;");
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use exact_kernel::{StyleId, StyleProps};

    /// Every row's name has a place in the cache, the rows past a `u8`
    /// style id included.
    #[test]
    fn every_rows_name_is_cached() {
        for id in StyleId::ALL {
            super::super::property(&mut String::new(), id);
        }
    }

    /// A cleared row unsets every property its value writes, so neither
    /// spelling of an authored class's font smoothing paints.
    #[test]
    fn a_cleared_font_smoothing_unsets_both_spellings() {
        let mut style = StyleProps::default();
        style.written.set(StyleId::FontSmoothing);
        let css = super::super::css_text(&style, &[]).0;
        assert!(
            css.contains("-webkit-font-smoothing:unset;-moz-osx-font-smoothing:unset;"),
            "{css}"
        );
    }

    /// A cleared side of a pair written logically unsets the logical
    /// property its value would declare, not the physical one, which right
    /// to left is the other side. The rows that mark a pair logical are no
    /// declaration, set or cleared, and nothing is skipped.
    #[test]
    fn a_cleared_logical_side_unsets_its_logical_property() {
        let mut style = StyleProps::default();
        let rows = [
            (StyleId::PaddingInlineSides, "logical"),
            (StyleId::PaddingRight, "12px"),
            (StyleId::InsetInlineSides, "logical"),
            (StyleId::Right, "8px"),
        ];
        for (id, text) in rows {
            style
                .set_dynamic(id, &exact_kernel::StyleValue::Text(text.into()))
                .unwrap();
        }
        style.written.set(StyleId::PaddingLeft);
        style.written.set(StyleId::Left);
        style.written.set(StyleId::MarginInlineSides);
        let (css, skipped) = super::super::css_text(&style, &[]);
        assert!(css.contains("padding-inline-end:12px;"), "{css}");
        assert!(css.contains("padding-inline-start:unset;"), "{css}");
        assert!(css.contains("inset-inline-end:8px;"), "{css}");
        assert!(css.contains("inset-inline-start:unset;"), "{css}");
        assert!(!css.contains("padding-left"), "{css}");
        assert!(!css.contains("left:unset"), "{css}");
        assert!(!css.contains("inline-sides"), "{css}");
        assert!(skipped.is_empty(), "{skipped:?}");
    }

    #[test]
    fn a_cleared_box_decoration_break_unsets_both_spellings() {
        let mut style = StyleProps::default();
        style.written.set(StyleId::BoxDecorationBreak);
        let css = super::super::css_text(&style, &[]).0;
        assert!(
            css.contains("-webkit-box-decoration-break:unset;box-decoration-break:unset;"),
            "{css}"
        );
    }

    #[test]
    fn a_cleared_outline_style_omits_unset_on_a_bare_node() {
        let mut style = StyleProps::default();
        style.written.set(StyleId::OutlineStyle);
        let (css, skipped) = super::super::css_text(&style, &[]);
        assert!(!css.contains("outline-style"), "{css}");
        assert!(skipped.is_empty(), "{skipped:?}");
    }
}
