//! Faces of iOS navigation bar items (LLP 1141.004 D1).
use super::header_bar::{blank, empty, filled, has_face_source, part, symbol, Part, Place};
use super::header_rows::{HeaderNode, HeaderRegion};
use super::{has, literal, BOXES};
use crate::controls::literals;
use crate::prose::lowers_to_text;
use contract_syntax::{media::media_of, Attr, Expr, Span};
use exact_kernel::{PropId, StyleId};

/// A button shows one symbol, one text or both, directly or through plain
/// layout boxes. A symbol can have a badge beside it, and a lone filled
/// box is a badge face. A choice can supply missing parts.
pub(super) fn face(button: HeaderNode<'_>) -> Option<&'static str> {
    let hidden_part = |k: HeaderNode<'_>| {
        k.element().is_some_and(|(tag, _, attrs)| {
            (lowers_to_text(tag) || tag == "image") && visibility(attrs, Vis::Shown) == Vis::Hidden
        })
    };
    let kids: Vec<_> = button
        .children()
        .filter(|k| !matches!(part(*k), Part::Hidden) && !hidden_part(*k))
        .collect();
    if let [only] = kids[..] {
        if is_box(only) && filled(only) {
            return badge(only);
        }
    }

    let parts = button.regions()[0].walk_regions_with((true, Vis::Shown), |k, &(_, vis)| {
        let next_vis = k
            .element()
            .map_or(vis, |(_, _, attrs)| visibility(attrs, vis));
        let plain = matches!(part(k), Part::Box)
            && !filled(k)
            && k.element()
                .is_some_and(|(_, _, attrs)| box_face_layout_only(attrs));
        [plain.then_some((false, next_vis)), None]
    });
    let (mut symbols, mut texts) = (0, 0);
    let (mut boxed, mut words, mut has_badge, mut hidden_parts) = (false, false, false, false);
    let (mut doubt, mut other) = (false, false);
    for (k, (direct, inherited)) in parts {
        match part(k) {
            Part::Hidden => continue,
            Part::Doubt => {
                doubt = true;
                continue;
            }
            _ => {}
        }
        if direct && kids.len() > 1 && is_box(k) && filled(k) {
            if let Some((_, bad_text)) = item_badge(k.regions()[0]) {
                if has_badge {
                    return Some("holds more than one badge");
                }
                if !badge_box_rows(k, true) {
                    return Some("holds a badge whose box writes more than its fill, colour, corners, size, position and layout");
                }
                if bad_text {
                    return Some(
                        "holds a badge whose text is not plain words, or writes more than its colour, size and weight",
                    );
                }
                has_badge = true;
                continue;
            }
        }
        let (tag, _, attrs) = k.element().expect("a known button part");
        let vis = visibility(attrs, inherited);
        match tag {
            "image" if symbol(k) => {
                if vis == Vis::Hidden {
                    hidden_parts = true;
                    continue;
                }
                if vis == Vis::Doubt {
                    doubt = true;
                } else {
                    symbols += 1;
                }
                let mut extra = attrs.iter().map(row).filter(|name| {
                    !sits(name) && !SYMBOL_ROWS.contains(name) && *name != "visibility"
                });
                if extra.clone().any(|name| name == "color") {
                    return Some("writes on its symbol more than where it sits, `font-size`, `font-weight` or its accessible name (write `color` on the button)");
                }
                if extra.next().is_some() {
                    return Some("writes on its symbol more than where it sits, `font-size`, `font-weight` or its accessible name");
                }
            }
            tag if lowers_to_text(tag) => {
                if vis == Vis::Hidden {
                    hidden_parts = true;
                    continue;
                }
                if vis == Vis::Doubt {
                    doubt = true;
                } else {
                    texts += 1;
                    words |= !blank(k);
                }
                if !plain_part(k, attrs) {
                    return Some("holds a text with runs, Markdown, a link or a press of its own");
                }
                if tag_writes_font(tag) {
                    return Some("holds a text whose tag sets a font the bar does not draw");
                }
                if !attrs
                    .iter()
                    .map(row)
                    .all(|name| sits(name) || text_content(name) || name == "visibility")
                {
                    return Some("writes on its text more than where it sits (write `color` and font on the button)");
                }
            }
            "image" => {
                if vis == Vis::Hidden {
                    hidden_parts = true;
                    continue;
                }
                if vis == Vis::Doubt {
                    doubt = true;
                    continue;
                }
                return Some("holds a picture, which a button shows only as a badge's");
            }
            _ if is_box(k) && !filled(k) => {
                boxed = true;
                if !box_face_layout_only(attrs) {
                    return Some("holds a box that writes more than where it sits and how it lays out its contents");
                }
            }
            _ => other = true,
        }
    }
    if symbols > 1 || other && !doubt {
        return Some("holds more than one symbol and one text");
    }
    if has_badge && symbols == 0 && !doubt {
        return Some("holds a badge and no symbol (before iOS 26 the bar draws a badge only onto the item's symbol)");
    }
    if !doubt && symbols == 0 && !words {
        if boxed {
            return Some("holds a box with no symbol or words to draw");
        }
        if texts > 0 || hidden_parts {
            return Some("holds no symbol or words to draw");
        }
    }
    (texts > 1).then_some("holds more than one text, but the bar shows only one")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vis {
    Shown,
    Hidden,
    Doubt,
}

fn visibility(attrs: &[Attr], inherited: Vis) -> Vis {
    let mut current = inherited;
    for a in attrs {
        if a.name == "visibility" {
            let Some(values) = literals(&a.value) else {
                current = Vis::Doubt;
                continue;
            };
            let mut next = None;
            for word in values {
                let one = if word.eq_ignore_ascii_case("hidden")
                    || word.eq_ignore_ascii_case("collapse")
                {
                    Vis::Hidden
                } else if word.eq_ignore_ascii_case("visible")
                    || word.eq_ignore_ascii_case("initial")
                {
                    Vis::Shown
                } else if word.eq_ignore_ascii_case("inherit") || word.eq_ignore_ascii_case("unset")
                {
                    inherited
                } else {
                    Vis::Doubt
                };
                next = match next {
                    None => Some(one),
                    Some(prev) if prev == one => Some(prev),
                    Some(_) => Some(Vis::Doubt),
                };
            }
            current = next.unwrap_or(Vis::Doubt);
        } else if row(a) == "visibility" {
            current = Vis::Doubt;
        }
    }
    current
}

fn is_box(node: HeaderNode<'_>) -> bool {
    node.element()
        .is_some_and(|(tag, _, _)| BOXES.contains(&tag))
}

/// A symbol's badge holds at most one nonblank text in each rendering.
/// Read the arms of `if` and `match`. Other uncertain children rule out a badge.
fn item_badge(region: HeaderRegion<'_>) -> Option<(Place, bool)> {
    let (mut place, mut bad_text) = (Place::Free, false);
    for child in region.roots() {
        let next = if child.is_choice() {
            let [first, second] = child.regions();
            let (first, bad_first) = item_badge(first)?;
            let (second, bad_second) = item_badge(second)?;
            bad_text |= bad_first || bad_second;
            Place::join([first, second])
        } else {
            match part(child) {
                Part::Doubt | Part::Hidden => return None,
                _ if child
                    .element()
                    .is_some_and(|(tag, _, _)| lowers_to_text(tag))
                    && !blank(child) =>
                {
                    bad_text |= badge_part(child).is_err();
                    Place::Taken
                }
                _ => return None,
            }
        };
        place = match (place, next) {
            (Place::Free, x) | (x, Place::Free) => x,
            // Separate choices may be exclusive.
            (Place::Maybe, Place::Maybe) => Place::Maybe,
            _ => return None,
        };
    }
    Some((place, bad_text))
}

fn box_face_layout_only(attrs: &[Attr]) -> bool {
    attrs
        .iter()
        .map(row)
        .all(|name| sits(name) || BOX_LAYOUT.contains(&name) || name == "visibility")
}

fn plain_part(node: HeaderNode<'_>, attrs: &[Attr]) -> bool {
    node.children().next().is_none()
        && !has(attrs, "markup")
        && !has(attrs, "href")
        && !has(attrs, "press")
}

/// Whether the tag sets a font, which the bar's type replaces: a fixed font
/// row, or `strong`, whose weight the kernel adds by its semantic tag
/// (`strong_text`).
fn tag_writes_font(tag: &str) -> bool {
    crate::tags::tag(tag).is_some_and(|tag| {
        tag.fixed_styles.iter().any(|(style, _)| {
            matches!(
                style,
                StyleId::FontStyle | StyleId::FontWeight | StyleId::FontSize | StyleId::FontFamily
            )
        }) || tag.fixed_props.contains(&(PropId::SemanticTag, "strong"))
    })
}

/// A live `time`'s instant and format, which the runner turns into the node's words.
fn text_content(name: &str) -> bool {
    matches!(name, "datetime" | "format")
}

/// A badge's filled box supplies the outline. Its one part supplies the
/// text's size, weight and colour, the symbol's colour or the picture's fit.
fn badge(boxed: HeaderNode<'_>) -> Option<&'static str> {
    if !badge_box_rows(boxed, false) {
        return Some("is a badge whose box writes more than its fill, corners, size and layout");
    }
    match badge_parts(boxed.regions()[0]) {
        Ok(Place::Free) => Some("is a badge with no text, symbol or picture"),
        Ok(_) => None,
        Err(why) => Some(why),
    }
}

fn badge_box_rows(boxed: HeaderNode<'_>, beside_symbol: bool) -> bool {
    boxed.element().is_some_and(|(_, _, attrs)| {
        attrs.iter().map(row).all(|name| {
            sits(name)
                || BOX_LAYOUT.contains(&name)
                || BADGE_ROWS.contains(&name)
                || beside_symbol && (ITEM_BADGE_ROWS.contains(&name) || name.starts_with("inset"))
        })
    })
}

fn badge_parts(region: HeaderRegion<'_>) -> Result<Place, &'static str> {
    region.roots().try_fold(Place::Free, |place, node| {
        match (place, badge_part(node)?) {
            (Place::Free, x) | (x, Place::Free) => Ok(x),
            // Separate choices may be exclusive.
            (Place::Maybe, Place::Maybe) => Ok(Place::Maybe),
            _ => Err(
                "is a badge holding more than one part, but the bar shows only one text, symbol or picture",
            ),
        }
    })
}

fn badge_part(node: HeaderNode<'_>) -> Result<Place, &'static str> {
    if node.is_choice() {
        let [first, second] = node.regions();
        return Ok(Place::join([badge_parts(first)?, badge_parts(second)?]));
    }
    match part(node) {
        Part::Hidden => return Ok(Place::Free),
        Part::Doubt => return Ok(Place::Maybe),
        _ => {}
    }
    let (tag, positional, attrs) = node.element().expect("a known badge part");
    let text = lowers_to_text(tag);
    if text && empty(node) || tag == "image" && !has_face_source(positional) {
        return Ok(Place::Free);
    }
    let rows: &[&str] = match (tag, positional.first()) {
        _ if text => &["color", "font-size", "font-weight"],
        ("image", Some(Expr::Str(_, _))) if symbol(node) => &["color"],
        ("image", Some(Expr::Str(_, _))) => &["object-fit"],
        ("image", _) => &["color", "object-fit"],
        _ => return Err("is a badge that can show only a text, symbol or picture"),
    };
    if text && tag_writes_font(tag) {
        return Err("is a badge holding a text whose tag sets a font the bar does not draw");
    }
    if !plain_part(node, attrs)
        || !attrs.iter().map(row).all(|name| {
            sits(name)
                || matches!(name, "aria-label" | "alt")
                || rows.contains(&name)
                || text && text_content(name)
        })
    {
        return Err("is a badge whose part writes more than the text's size and weight, the text or symbol's colour, or the picture's fit");
    }
    Ok(Place::Taken)
}

/// The row `a` writes, for the name lists below: a `@media` block's row is
/// the row it sets at some widths. A state part's row keeps its own name,
/// which no list holds: the bar draws no state written on a part of a face.
fn row(a: &Attr) -> &str {
    media_of(&a.name).map_or(a.name.as_str(), |(_, row)| row)
}

/// Whether the attribute `name` says only where an element sits, which the
/// bar's item replaces: its size, flex, margin and padding, and names.
fn sits(name: &str) -> bool {
    matches!(
        name,
        "width"
            | "height"
            | "min-width"
            | "min-height"
            | "max-width"
            | "max-height"
            | "flex"
            | "flex-grow"
            | "flex-shrink"
            | "flex-basis"
            | "align-self"
            | "aria-hidden"
            | "testId"
            | "id"
            | "key"
    ) || name.starts_with("margin")
        || name.starts_with("padding")
}

/// The symbol's type and the name it contributes to the button.
const SYMBOL_ROWS: &[&str] = &["font-size", "font-weight", "aria-label", "alt"];
/// Layout the bar replaces on a box around a button or badge face.
const BOX_LAYOUT: &[&str] = &[
    "display",
    "flex-direction",
    "align-items",
    "justify-content",
    "gap",
    "row-gap",
    "column-gap",
    "box-sizing",
];
/// A badge box's fill, corners and remaining layout rows.
const BADGE_ROWS: &[&str] = &[
    "background-color",
    "background",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "overflow",
    "aspect-ratio",
];
const ITEM_BADGE_ROWS: &[&str] = &[
    "color", "position", "top", "right", "bottom", "left", "z-index",
];

pub(super) fn hidden_visibility(node: HeaderNode<'_>) -> bool {
    node.element().is_some_and(|(_, _, attrs)| {
        matches!(literal(attrs, "visibility"), Some("hidden" | "collapse"))
    })
}

pub(super) fn interactive_text(text: HeaderNode<'_>) -> bool {
    let shown =
        |node: HeaderNode<'_>| !matches!(part(node), Part::Hidden) && !hidden_visibility(node);
    text.subtree()
        .walk_regions_with((), move |node, _| [shown(node).then_some(()); 2])
        .any(|(node, ())| {
            shown(node)
                && node.element().is_some_and(|(_, positional, attrs)| {
                    has(attrs, "press")
                        || follows_href(attrs)
                        || has_markdown_link(positional, attrs)
                })
        })
}

fn has_markdown_link(positional: &[Expr], attrs: &[Attr]) -> bool {
    literal(attrs, "markup") == Some("markdown")
        && positional.first().is_some_and(expr_has_markdown_link)
}

fn markdown_has_link(text: &str) -> bool {
    exact_markdown::style(text, None)
        .spans
        .iter()
        .any(|span| span.style & exact_markdown::LINK != 0 && !span.href.is_empty())
}

fn expr_has_markdown_link(expr: &Expr) -> bool {
    match expr {
        Expr::Str(s, _) => markdown_has_link(s),
        Expr::Template(parts, _) => {
            // Substitute a plain word for each interpolation so template links
            // like `[${label}](/details)` still parse while plain `${n} items` do not.
            let mut sample = String::new();
            for part in parts {
                match part {
                    contract_syntax::TemplatePart::Text(t) => sample.push_str(t),
                    contract_syntax::TemplatePart::Expr(_) => sample.push('x'),
                }
            }
            markdown_has_link(&sample)
        }
        Expr::Ternary(_, a, b, _) => expr_has_markdown_link(a) || expr_has_markdown_link(b),
        Expr::Let { body, .. } | Expr::Typed(body, _, _) => expr_has_markdown_link(body),
        _ => false,
    }
}

fn follows_href(attrs: &[Attr]) -> bool {
    attrs
        .iter()
        .rev()
        .find(|attr| attr.name == "href")
        .is_some_and(|attr| {
            literals(&attr.value).is_none_or(|values| values.iter().any(|s| !s.is_empty()))
        })
}

/// The first part of a readout that the bar does not draw, and why: it holds
/// words, symbols, dots and boxes, and one `progress` per rendering; nothing
/// that presses, no field, no picture. Each `if` and `match` arm is read as if
/// taken.
pub(super) fn readout_part(
    readout: HeaderNode<'_>,
    may_hide_or_keep: bool,
) -> Option<(Span, String)> {
    const INTERACTIVE: &str = "a text that presses or follows a link";
    fn walk_region(
        region: HeaderRegion<'_>,
        check_links: bool,
    ) -> Result<(Place, Option<Span>), (Span, String)> {
        let mut place = Place::Free;
        let mut first_spinner = None;
        for k in region.roots() {
            let next = if k.is_choice() {
                let [first, second] = k.regions();
                let (a, sa) = walk_region(first, check_links)?;
                let (b, sb) = walk_region(second, check_links)?;
                (Place::join([a, b]), sa.or(sb))
            } else {
                match (part(k), k.element()) {
                    (Part::Hidden | Part::Doubt, _) => continue,
                    (Part::Text, _) if check_links && interactive_text(k) => {
                        return Err((k.span(), INTERACTIVE.to_string()));
                    }
                    (Part::Text, _) => continue,
                    (Part::Box, _) => {
                        walk_region(k.regions()[0], check_links && !hidden_visibility(k))?
                    }
                    (Part::Other, Some(("image", _, _))) if symbol(k) => continue,
                    (Part::Other, Some(("progress", _, _))) => (Place::Taken, Some(k.span())),
                    (Part::Pressable, _) => return Err((k.span(), "a button".to_string())),
                    (_, Some((tag, _, _))) => return Err((k.span(), format!("this `{tag}`"))),
                    _ => return Err((k.span(), "this node".to_string())),
                }
            };
            place = match (place, next.0) {
                (Place::Free, x) => {
                    first_spinner = next.1;
                    x
                }
                (x, Place::Free) => x,
                // Separate choices may be exclusive.
                (Place::Maybe, Place::Maybe) => Place::Maybe,
                _ => {
                    return Err((
                        next.1.or(first_spinner).unwrap_or_else(|| k.span()),
                        "a second `progress`".to_string(),
                    ));
                }
            };
        }
        Ok((place, first_spinner))
    }
    if !may_hide_or_keep
        && readout
            .element()
            .is_some_and(|(tag, _, _)| lowers_to_text(tag))
        && interactive_text(readout)
    {
        return Some((readout.span(), INTERACTIVE.into()));
    }
    walk_region(
        readout.regions()[0],
        !may_hide_or_keep && !hidden_visibility(readout),
    )
    .err()
}
