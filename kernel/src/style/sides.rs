//! CSS's one-to-four-value box shorthands: `padding`, `margin`, `inset`,
//! `border-width`, `border-style`, `border-color`, `scroll-padding`,
//! `scroll-margin` (CSS Box 4 §6, CSS Backgrounds 3 §4, CSS Position 3 §3.1,
//! CSS Scroll Snap 1 §6), `border-radius` (CSS Backgrounds 3 §5.1) and
//! Exact's `-exact-hit-slop`, `-exact-additional-safe-area`,
//! `-exact-safe-area-padding` (LLP 1123 D11), `-exact-layout-margins` and
//! `-exact-directional-layout-margins` (D8, the latter top, leading, bottom,
//! trailing), `-exact-scroll-content-inset`, the two indicator insets (D14)
//! and `-exact-safe-area-extend-bounds` (D13), spelled as `padding` is. The
//! compiler splits a literal, or a template at its text's white space, into
//! its four rows, as the browser expands the shorthand, and refuses another
//! computed list (LLP 1001 §1): no row splits one.

use super::{Dimension, StyleProps};
use crate::generated::{Direction, InlineSides, StyleId};

/// The shorthands' rows, in top, right, bottom, left order, and
/// `border-radius`'s corners in top-left, top-right, bottom-right,
/// bottom-left order, which CSS fills from fewer values the same way.
pub const FAMILIES: [[StyleId; 4]; 20] = [
    [
        StyleId::PaddingTop,
        StyleId::PaddingRight,
        StyleId::PaddingBottom,
        StyleId::PaddingLeft,
    ],
    [
        StyleId::MarginTop,
        StyleId::MarginRight,
        StyleId::MarginBottom,
        StyleId::MarginLeft,
    ],
    [
        StyleId::BorderWidthTop,
        StyleId::BorderWidthRight,
        StyleId::BorderWidthBottom,
        StyleId::BorderWidthLeft,
    ],
    [
        StyleId::BorderStyleTop,
        StyleId::BorderStyleRight,
        StyleId::BorderStyleBottom,
        StyleId::BorderStyleLeft,
    ],
    [
        StyleId::BorderColorTop,
        StyleId::BorderColorRight,
        StyleId::BorderColorBottom,
        StyleId::BorderColorLeft,
    ],
    [StyleId::Top, StyleId::Right, StyleId::Bottom, StyleId::Left],
    [
        StyleId::ScrollPaddingTop,
        StyleId::ScrollPaddingRight,
        StyleId::ScrollPaddingBottom,
        StyleId::ScrollPaddingLeft,
    ],
    [
        StyleId::ScrollMarginTop,
        StyleId::ScrollMarginRight,
        StyleId::ScrollMarginBottom,
        StyleId::ScrollMarginLeft,
    ],
    [
        StyleId::BorderRadiusTopLeft,
        StyleId::BorderRadiusTopRight,
        StyleId::BorderRadiusBottomRight,
        StyleId::BorderRadiusBottomLeft,
    ],
    [
        StyleId::HitSlopTop,
        StyleId::HitSlopRight,
        StyleId::HitSlopBottom,
        StyleId::HitSlopLeft,
    ],
    [
        StyleId::AdditionalSafeAreaTop,
        StyleId::AdditionalSafeAreaRight,
        StyleId::AdditionalSafeAreaBottom,
        StyleId::AdditionalSafeAreaLeft,
    ],
    [
        StyleId::SafeAreaPaddingTop,
        StyleId::SafeAreaPaddingRight,
        StyleId::SafeAreaPaddingBottom,
        StyleId::SafeAreaPaddingLeft,
    ],
    [
        StyleId::LayoutMarginTop,
        StyleId::LayoutMarginRight,
        StyleId::LayoutMarginBottom,
        StyleId::LayoutMarginLeft,
    ],
    [
        StyleId::LayoutMarginTop,
        StyleId::LayoutMarginLeading,
        StyleId::LayoutMarginBottom,
        StyleId::LayoutMarginTrailing,
    ],
    [
        StyleId::ScrollContentInsetTop,
        StyleId::ScrollContentInsetRight,
        StyleId::ScrollContentInsetBottom,
        StyleId::ScrollContentInsetLeft,
    ],
    [
        StyleId::ScrollVerticalIndicatorInsetsTop,
        StyleId::ScrollVerticalIndicatorInsetsRight,
        StyleId::ScrollVerticalIndicatorInsetsBottom,
        StyleId::ScrollVerticalIndicatorInsetsLeft,
    ],
    [
        StyleId::ScrollHorizontalIndicatorInsetsTop,
        StyleId::ScrollHorizontalIndicatorInsetsRight,
        StyleId::ScrollHorizontalIndicatorInsetsBottom,
        StyleId::ScrollHorizontalIndicatorInsetsLeft,
    ],
    [
        StyleId::SafeAreaExtendBoundsTop,
        StyleId::SafeAreaExtendBoundsRight,
        StyleId::SafeAreaExtendBoundsBottom,
        StyleId::SafeAreaExtendBoundsLeft,
    ],
    [
        StyleId::ListCellMarginsTop,
        StyleId::ListCellMarginsRight,
        StyleId::ListCellMarginsBottom,
        StyleId::ListCellMarginsLeft,
    ],
    [
        StyleId::ListBackgroundInsetsTop,
        StyleId::ListBackgroundInsetsRight,
        StyleId::ListBackgroundInsetsBottom,
        StyleId::ListBackgroundInsetsLeft,
    ],
];

impl StyleProps {
    fn hit_slop_sides(&self) -> [&Dimension; 4] {
        let r = &self.rare;
        [
            &r.hit_slop_top,
            &r.hit_slop_right,
            &r.hit_slop_bottom,
            &r.hit_slop_left,
        ]
    }

    /// False when all four `-exact-hit-slop` sides are stored as zero
    /// points, so [`Self::hit_slop`] is zero without resolving them.
    pub fn may_have_hit_slop(&self) -> bool {
        !self.rare.is_initial()
            && self
                .hit_slop_sides()
                .into_iter()
                .any(|side| !matches!(side, Dimension::Points(points) if *points == 0.0))
    }

    /// How far past each side of its border box, in top, right, bottom,
    /// left order, the node takes a pointer (`-exact-hit-slop`, Charlie,
    /// 2026-11-10): none on a box that clips its overflow, which clips its
    /// own slop as the browser clips the pseudo-element the web draws it
    /// with. A negative length a binding gave is none.
    pub fn hit_slop(&self, env: &super::Env) -> [f32; 4] {
        if self.overflow_x != super::Overflow::Visible
            || self.overflow_y != super::Overflow::Visible
        {
            return [0.0; 4];
        }
        self.hit_slop_sides().map(|d| d.at_basis(env, 0.0).max(0.0))
    }
}

/// A shorthand's values, split where CSS splits them: at white space (CSS
/// Syntax 3 §4.2: space, tab and the three newlines, never U+0085 or a
/// no-break space) outside parentheses, so `light-dark(#fff, #000)` and
/// `calc(50% - 4px)` are one value.
pub fn values(text: &str) -> Vec<&str> {
    let (mut values, mut depth, mut start) = (Vec::new(), 0usize, None);
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ' ' | '\t' | '\n' | '\r' | '\u{c}' if depth == 0 => {
                if let Some(s) = start.take() {
                    values.push(&text[s..i]);
                }
                continue;
            }
            _ => {}
        }
        start.get_or_insert(i);
    }
    if let Some(s) = start {
        values.push(&text[s..]);
    }
    values
}

/// Which of `count` values (one to four) row `index` takes. CSS: top;
/// right = top; bottom = top; left = right.
pub fn pick(count: usize, index: usize) -> usize {
    match (count, index) {
        (0 | 1, _) => 0,
        (2, i) => i % 2,
        (3, 3) => 1,
        (_, i) => i,
    }
}

/// Whether `text` has a `/` outside parentheses: `border-radius`'s
/// elliptical form (`10px / 20px`, `10px/20px`), which no row holds. One
/// inside a function (`calc(10px / 2)`) is the function's.
pub fn elliptical(text: &str) -> bool {
    let mut depth = 0usize;
    text.chars().any(|c| {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        c == '/' && depth == 0
    })
}

/// A box's padding, margin or inset pair, whose left and right sides CSS also
/// names by the inline axis (CSS Logical Properties 1 §4.2, §4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pair {
    /// `padding-left` and `padding-right`.
    Padding,
    /// `margin-left` and `margin-right`.
    Margin,
    /// `left` and `right`.
    Inset,
}

impl Pair {
    /// All pairs.
    pub const ALL: [Self; 3] = [Self::Padding, Self::Margin, Self::Inset];

    /// Its left and right rows, and the row that says whether they were
    /// written as the inline start and end.
    pub const fn rows(self) -> [StyleId; 3] {
        use StyleId::*;
        [
            [PaddingLeft, PaddingRight, PaddingInlineSides],
            [MarginLeft, MarginRight, MarginInlineSides],
            [Left, Right, InsetInlineSides],
        ][self as usize]
    }

    /// The pair `side`, a left or right row, is one side of.
    pub fn of(side: StyleId) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.rows()[..2].contains(&side))
    }
}

impl StyleProps {
    /// The value of `side`, a pair's left or right row.
    fn side(&self, side: StyleId) -> &Dimension {
        match side {
            StyleId::PaddingLeft => &self.padding_left,
            StyleId::PaddingRight => &self.padding_right,
            StyleId::MarginLeft => &self.margin_left,
            StyleId::MarginRight => &self.margin_right,
            StyleId::Left => &self.left,
            _ => &self.right,
        }
    }

    /// Whether `pair`'s left and right rows hold its inline start and end,
    /// which the node's own `direction` places (LLP 1001 §1): its author
    /// wrote them as CSS's logical properties, or wrote neither side and
    /// only the platform's sheet set them, which mirror right to left as
    /// UIKit's own layouts do (a grouped row's inset past its leading symbol
    /// is on its right), unless one names an edge (a safe area's, a layout
    /// region's), which stays on it. A side its author wrote physically
    /// stays where it was written.
    pub fn inline_relative(&self, pair: Pair) -> bool {
        let [left, right, _] = pair.rows();
        let logical = match pair {
            Pair::Padding => self.rare.padding_inline_sides,
            Pair::Margin => self.rare.margin_inline_sides,
            Pair::Inset => self.rare.inset_inline_sides,
        } == InlineSides::Logical;
        logical
            || !self.written.has(left)
                && !self.written.has(right)
                && [left, right].iter().all(|s| self.side(*s).directionless())
    }

    /// Whether `pair`'s rows stand on the other sides under `direction`:
    /// right to left, an [`Self::inline_relative`] pair's start is its right.
    pub fn mirrors(&self, pair: Pair, direction: Direction) -> bool {
        direction == Direction::Rtl && self.inline_relative(pair)
    }

    /// `pair`'s left and right sides under `direction`, the one answer
    /// layout, placement and every host's reader of a side take.
    pub fn physical(&self, pair: Pair, direction: Direction) -> [&Dimension; 2] {
        self.physical_rows(pair, direction).map(|s| self.side(s))
    }

    /// The rows that hold [`Self::physical`]'s left and right: a reader
    /// that asks whether a side was set asks them.
    pub fn physical_rows(&self, pair: Pair, direction: Direction) -> [StyleId; 2] {
        let [left, right, _] = pair.rows();
        if self.mirrors(pair, direction) {
            [right, left]
        } else {
            [left, right]
        }
    }

    /// Its padding, margin and inset pairs where `direction`, the node's
    /// computed one, places them, the rows' set and written bits with them,
    /// for a reader that takes `padding_left` or `left` as the left: the Apple
    /// host's style record and the shared top-layer placement (`position_try`).
    /// The rows that mark a pair logical are cleared; a pair its author left
    /// unsaid would mirror again, so a placed style is not placed again or
    /// read through [`Self::physical`].
    pub fn place_sides(&mut self, direction: Direction) {
        for pair in Pair::ALL {
            let [left, right, mark] = pair.rows();
            if self.mirrors(pair, direction) {
                let [l, r] = self.physical(pair, direction).map(Dimension::clone);
                match pair {
                    Pair::Padding => (self.padding_left, self.padding_right) = (l, r),
                    Pair::Margin => (self.margin_left, self.margin_right) = (l, r),
                    Pair::Inset => (self.left, self.right) = (l, r),
                }
                // Flipping both bits where one is set swaps them.
                let both = crate::StyleMask::of(left).union(crate::StyleMask::of(right));
                for mask in [&mut self.mask, &mut self.written] {
                    if mask.intersect(both).count() == 1 {
                        *mask = mask.minus(both).union(both.minus(*mask));
                    }
                }
            }
            let current = match pair {
                Pair::Padding => self.rare.padding_inline_sides,
                Pair::Margin => self.rare.margin_inline_sides,
                Pair::Inset => self.rare.inset_inline_sides,
            };
            if current != InlineSides::Physical {
                match pair {
                    Pair::Padding => self.rare.padding_inline_sides = InlineSides::Physical,
                    Pair::Margin => self.rare.margin_inline_sides = InlineSides::Physical,
                    Pair::Inset => self.rare.inset_inline_sides = InlineSides::Physical,
                }
            }
            self.mask.clear(mark);
            self.written.clear(mark);
        }
    }
}

impl crate::NodeRef<'_> {
    /// `pair`'s left and right sides as layout places them, under the node's
    /// computed `direction` ([`StyleProps::physical`]).
    pub fn physical_sides(&self, pair: Pair) -> [Dimension; 2] {
        let direction = self.computed_row(StyleId::Direction, |s| s.direction);
        self.style.physical(pair, direction).map(Dimension::clone)
    }

    /// [`Self::computed_style`] of `rows` with its pairs placed under the
    /// node's computed `direction` ([`StyleProps::place_sides`]).
    pub fn placed_style(&self, rows: crate::StyleMask) -> StyleProps {
        let mut style = self.computed_style(rows);
        style.place_sides(self.computed_row(StyleId::Direction, |s| s.direction));
        style
    }
}

/// `style`'s padding, margin and inset pairs in its engine style `s`, whose
/// other passes set them physically, as they stand under `direction`.
pub(crate) fn place_pairs(style: &StyleProps, direction: Direction, s: &mut taffy::style::Style) {
    if style.mirrors(Pair::Padding, direction) {
        std::mem::swap(&mut s.padding.left, &mut s.padding.right);
    }
    if style.mirrors(Pair::Margin, direction) {
        std::mem::swap(&mut s.margin.left, &mut s.margin.right);
    }
    if style.mirrors(Pair::Inset, direction) {
        std::mem::swap(&mut s.inset.left, &mut s.inset.right);
    }
}

impl Dimension {
    /// Whether it means the same on either side: not an edge's inset (a
    /// safe area's, a layout region's, a viewport segment's), nor a math
    /// tree, which can hold one.
    pub fn directionless(&self) -> bool {
        !matches!(self, Self::Env(..) | Self::Segment(..) | Self::Compare(..))
    }
}

/// Whether CSS text `text`, a value or a template's literal part, reads an
/// edge's inset by name, fallbacks included: `env()`'s safe area or layout
/// region at an edge or a viewport segment's `top`, `right`, `bottom` or
/// `left`, or a `var()` observation of an edge or an owner segment's edge
/// field (LLP 1123 D9, D10, D16). An observation of the inline `start` or
/// `end` follows the direction; `env(titlebar-area-*)` and a segment's
/// `width` and `height` name no edge.
pub fn reads_edge(text: &str) -> bool {
    use super::calc::{Family, SegmentRead};
    use super::env::{Edge, KeyboardInsetVar, Region, SegmentVar, ENV_NAMES};
    use cssparser::{ParseError, Parser, Token};
    let segment_edge = |var: SegmentVar| !matches!(var, SegmentVar::Width | SegmentVar::Height);
    let keyboard_edge =
        |var: KeyboardInsetVar| !matches!(var, KeyboardInsetVar::Width | KeyboardInsetVar::Height);
    let named = |function: &str, name: &str| match function {
        "env" => {
            name.strip_prefix(ENV_NAMES[0].0)
                .and_then(Edge::from_name)
                .is_some()
                || Region::from_name(name).is_some()
                || (name.strip_prefix(ENV_NAMES[1].0))
                    .and_then(SegmentVar::from_name)
                    .is_some_and(segment_edge)
                || KeyboardInsetVar::from_name(name).is_some_and(keyboard_edge)
        }
        _ => {
            Family::observed(name).is_some_and(|(_, _, side)| !side.logical())
                || SegmentRead::named(name).is_some_and(|(var, ..)| segment_edge(var))
        }
    };
    // Every token is read: a block left unread is a parse error. Past the
    // kernel's nesting limit the value is refused as a length anyway.
    fn walk(p: &mut Parser<'_>, named: &dyn Fn(&str, &str) -> bool, depth: usize) -> bool {
        let mut reads = false;
        while let Ok(token) = p.next() {
            let function = match token {
                Token::Function(f) if f.eq_ignore_ascii_case("env") => "env",
                Token::Function(f) if f.eq_ignore_ascii_case("var") => "var",
                Token::Function(_) | Token::ParenthesisBlock => "",
                _ => continue,
            };
            if depth == super::calc::MAX_DEPTH {
                break;
            }
            let _ = p.parse_nested_block(|p| {
                reads |= !function.is_empty()
                    && matches!(p.next(), Ok(Token::Ident(name)) if named(function, name));
                reads |= walk(p, named, depth + 1);
                Ok::<_, ParseError<()>>(())
            });
        }
        reads
    }
    walk(&mut Parser::new(text), &named, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_split_at_css_white_space_outside_parentheses() {
        assert_eq!(values(" 1px  2px\t3px "), ["1px", "2px", "3px"]);
        assert_eq!(values("8px calc(50% - 4px)"), ["8px", "calc(50% - 4px)"]);
        // CSS white space only: U+0085 and a no-break space are in a value.
        assert_eq!(values("1px\u{85}2px\u{a0}3px").len(), 1);
        assert_eq!(values("1px\r\n\u{c}2px"), ["1px", "2px"]);
        assert_eq!([0, 1, 2, 3].map(|i| pick(3, i)), [0, 1, 2, 1]);
        assert!(elliptical("10px / 20px") && elliptical("10px/20px"));
        assert!(!elliptical("calc(20px / 2) 0"));
    }

    /// An edge's inset by any of its names, fallbacks and math included;
    /// a length that follows the direction or names no edge is none.
    #[test]
    fn a_text_reads_an_edge_by_its_inset_names_only() {
        for text in [
            "env(safe-area-inset-left)",
            "calc(env(safe-area-inset-right) + 8px)",
            "env(-exact-layout-margins-inset-left)",
            "env(viewport-segment-left 1 0)",
            "env(keyboard-inset-left)",
            "calc(env(keyboard-inset-right) + 8px)",
            "var(--exact-viewport-segment-left-1-0, 4px)",
            "max(8px, var(--exact-keyboard-inset-bottom))",
            "var(--exact-window-safe-area-inset-right)",
            "var(--gutter, env(safe-area-inset-top))",
        ] {
            assert!(reads_edge(text), "{text}");
        }
        for text in [
            "8px",
            "calc(50% - 4px)",
            "env(titlebar-area-width, 8px)",
            "env(keyboard-inset-width)",
            "env(keyboard-inset-height, 0px)",
            "env(viewport-segment-width 0 0)",
            "var(--exact-viewport-segment-height-0-0)",
            "var(--exact-bar-inset-start)",
            "var(--gutter)",
        ] {
            assert!(!reads_edge(text), "{text}");
        }
    }

    /// Placed right to left, a logical pair's rows hold its left and right,
    /// their set and written bits with them, and no row marks it logical;
    /// left to right, or written physically, it stays as it was.
    #[test]
    fn a_placed_pair_holds_its_left_and_right() {
        let mut s = StyleProps::default();
        let rows = [
            (StyleId::MarginInlineSides, "logical"),
            (StyleId::MarginLeft, "8px"),
        ];
        for (id, text) in rows {
            s.set_dynamic(id, &crate::StyleValue::Text(text.into()))
                .unwrap();
            s.written.set(id);
        }
        let mut placed = s.clone();
        placed.place_sides(Direction::Rtl);
        assert_eq!(
            [&placed.margin_left, &placed.margin_right],
            [&s.margin_right, &s.margin_left]
        );
        for mask in [placed.mask, placed.written] {
            assert!(mask.has(StyleId::MarginRight) && !mask.has(StyleId::MarginLeft));
            assert!(!mask.has(StyleId::MarginInlineSides));
        }
        assert!(!placed.inline_relative(Pair::Margin));
        let mut ltr = s.clone();
        ltr.place_sides(Direction::Ltr);
        assert_eq!(
            [&ltr.margin_left, &ltr.margin_right],
            [&s.margin_left, &s.margin_right]
        );
        let mut physical = StyleProps::default();
        physical
            .set_dynamic(StyleId::MarginLeft, &crate::StyleValue::Text("8px".into()))
            .unwrap();
        physical.written.set(StyleId::MarginLeft);
        let mut placed = physical.clone();
        placed.place_sides(Direction::Rtl);
        assert!(placed == physical, "a physical pair moved");

        let mut inset = StyleProps::default();
        for (id, text) in [
            (StyleId::InsetInlineSides, "logical"),
            (StyleId::Left, "12px"),
        ] {
            inset
                .set_dynamic(id, &crate::StyleValue::Text(text.into()))
                .unwrap();
            inset.written.set(id);
        }
        let mut placed = inset.clone();
        placed.place_sides(Direction::Rtl);
        assert_eq!([&placed.left, &placed.right], [&inset.right, &inset.left]);
        for mask in [placed.mask, placed.written] {
            assert!(mask.has(StyleId::Right) && !mask.has(StyleId::Left));
            assert!(!mask.has(StyleId::InsetInlineSides));
        }
        assert!(!placed.inline_relative(Pair::Inset));
    }

    #[test]
    fn place_sides_on_ltr_style_keeps_rare_initial() {
        let mut plain = StyleProps::default();
        plain
            .set_dynamic(StyleId::PaddingLeft, &crate::StyleValue::Text("8px".into()))
            .unwrap();
        assert!(plain.rare.is_initial());
        plain.place_sides(Direction::Ltr);
        assert!(
            plain.rare.is_initial(),
            "placing an LTR physical style must not allocate rare rows"
        );
        plain.place_sides(Direction::Rtl);
        assert!(
            plain.rare.is_initial(),
            "placing an RTL physical style without logical marks must not allocate rare rows"
        );
    }

    #[test]
    fn hit_slop_is_skipped_only_when_every_side_is_zero_points() {
        let mut p = StyleProps::default();
        assert!(!p.may_have_hit_slop());
        p.rare.hit_slop_top = Dimension::Points(-0.);
        assert!(!p.rare.is_initial());
        assert!(!p.may_have_hit_slop());
        p.rare.hit_slop_left = Dimension::Env(crate::style::Edge::Left, 0.);
        assert!(p.may_have_hit_slop());
    }
}
