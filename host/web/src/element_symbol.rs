//! Symbol image attributes and the document's mask (LLP 1121 D10).

use exact_kernel::{Direction, NodeFacts, ObjectFit, PropId, SortedMap, StyleId};
use std::fmt::Write;

/// What a symbol is sized and drawn by, as the document's tree says it: the
/// font size and weight and the direction, each the nearest written one, and
/// the node's own `object-fit`. A document has no computed style, so what
/// only the browser knows (a state look, a rule of the neutral look, the
/// title a button's symbol follows) is the page's pass's to write.
#[derive(Clone, Copy)]
pub(in crate::host) struct SymbolStyle {
    font: f64,
    weight: u16,
    said_weight: bool,
    rtl: bool,
    fit: Option<ObjectFit>,
    /// Under a `role="menu"`, whose buttons the neutral look weighs.
    menu: bool,
}

/// The weight a native button starts at, which its rule says as an author's
/// row would: the shell's (index.html `button[data-button-style]`), and in a
/// menu the neutral look's (neutral.css).
const BUTTON_WEIGHT: u16 = 500;
const MENU_BUTTON_WEIGHT: u16 = 400;

impl SymbolStyle {
    /// A page's start: CSS's initial font, in the page's direction.
    pub(in crate::host) fn new(direction: &str) -> Self {
        Self {
            font: 16.,
            weight: 400,
            said_weight: false,
            rtl: direction == "rtl",
            fit: None,
            menu: false,
        }
    }

    /// The style at `node`, whose element is a `tag` with `props`, given its
    /// parent's. A text style fills its weight unless an ancestor said one
    /// (text_style.rs `fills`), and a `button` with a `data-button-style`
    /// that writes none starts at its rule's.
    pub(in crate::host) fn at(
        mut self,
        node: &NodeFacts<'_>,
        tag: &str,
        props: &SortedMap<String, String>,
    ) -> Self {
        let style = node.style;
        if style.mask.has(StyleId::FontSize) {
            // The decimal the host writes as CSS: for a size in pixels, the double a browser computes with. A
            // relative size is the kernel's 32-bit product, whose last digits the pass's own may not share.
            self.font = crate::css::num(style.font_size).parse().unwrap();
        }
        if style.mask.has(StyleId::FontWeight) {
            self.weight = style.font_weight;
            self.said_weight = true;
        } else if let Some((weight, shorthand)) = crate::css::text_style::weight_fill(node) {
            if shorthand || !self.said_weight {
                self.weight = weight;
                self.said_weight = shorthand;
            }
        } else if tag == "button"
            && props.contains_key("data-button-style")
            && !style.written.has(StyleId::FontWeight)
        {
            self.weight = if self.menu {
                MENU_BUTTON_WEIGHT
            } else {
                BUTTON_WEIGHT
            };
            self.said_weight = true;
        }
        self.menu |= props.get("role").is_some_and(|role| role == "menu");
        self.fit = style
            .mask
            .has(StyleId::ObjectFit)
            .then_some(style.object_fit);
        if style.mask.has(StyleId::Direction) {
            self.rtl = style.direction == Direction::Rtl;
        }
        self
    }
}

/// A served symbol's source, and its mask appended to `style`. The source is
/// transparent and sized: it gives the image its natural size, as the live
/// renderer sizes it (`symbol-scale` ems for a symbol drawn for an SF Symbol,
/// neutral.css). The mask draws the path with no script; an empty path has
/// none, and the page's rule draws nothing for it (index.html).
pub(in crate::host) fn document_symbol(
    source: &str,
    props: &SortedMap<String, String>,
    symbol: SymbolStyle,
    style: &mut String,
) -> String {
    let path = props.get("data-symbol-path").map_or("", String::as_str);
    let [x, y, w, h] = symbol_box(props.get("data-symbol-viewbox").map_or("", String::as_str));
    let path_only = source.starts_with("symbol:icon||");
    let point = symbol.font
        * if !path.is_empty() && !path_only {
            symbol_scale()
        } else {
            1.
        };
    let (width, height) = if path_only {
        (point * (w / w.max(h)), point * (h / w.max(h)))
    } else {
        (point, point)
    };
    if !path.is_empty() {
        let filled = props.contains_key("data-symbol-fill");
        let nonzero = props.contains_key("data-symbol-nonzero");
        let mirror = symbol.rtl && props.contains_key("data-symbol-mirror");
        let paint = if filled {
            let rule = if nonzero { "nonzero" } else { "evenodd" };
            format!("fill='black' fill-rule='{rule}'")
        } else {
            let stroke =
                exact_num::js(1.1 + (f64::from(symbol.weight.clamp(100, 900)) - 100.) / 400.);
            format!(
                "fill='none' stroke='black' stroke-width='{stroke}' stroke-linecap='round' stroke-linejoin='round'"
            )
        };
        // Match symbolMask in symbol-geometry.js, including Number::toString and its escape.
        let mut svg = String::from("<svg xmlns='http://www.w3.org/2000/svg' ");
        if width == height {
            let size = exact_num::js(width);
            write!(svg, "width='{size}' height='{size}' ").unwrap();
        }
        let [min_x, min_y, box_width, box_height] = [x, y, w, h].map(exact_num::js);
        write!(svg, "viewBox='{min_x} {min_y} {box_width} {box_height}'>").unwrap();
        if mirror {
            let translate = exact_num::js(2. * x + w);
            write!(svg, "<g transform='translate({translate} 0) scale(-1 1)'>").unwrap();
        }
        for d in path.split(';') {
            write!(svg, "<path d='{d}' {paint}/>").unwrap();
        }
        if mirror {
            svg.push_str("</g>");
        }
        svg.push_str("</svg>");
        style.push_str("--exact-symbol-mask:url(\"data:image/svg+xml,");
        for byte in svg.bytes() {
            if matches!(byte, b' '..=b'~') && !b"%#<>\"\\".contains(&byte) {
                style.push(char::from(byte));
            } else {
                write!(style, "%{byte:02X}").unwrap();
            }
        }
        style.push_str("\");");
        // The page's rule fits a mask by the property a build writes beside `object-fit` (index.html, css.rs), which
        // a media block's rule can change. Two fits keep the natural size, which is this picture's alone. `none`
        // takes the mask's own, which a path-only icon's mask does not carry (`symbolMask`): `symbolFit`'s size. A
        // `scale-down` rule reads `--exact-tint-fit`: no larger than the box, which the pass measures when it runs.
        let [w, h] = [width, height].map(exact_num::js);
        match symbol.fit {
            Some(ObjectFit::None) if width != height => {
                write!(style, "--exact-symbol-fit:{w}px {h}px;").unwrap()
            }
            Some(ObjectFit::ScaleDown) => {
                write!(style, "--exact-tint-fit:min(100%,{w}px) min(100%,{h}px);").unwrap()
            }
            _ => {}
        }
    }

    // symbolPlaceholder rounds the source, independently of the mask's dimensions.
    let side = |px: f64| exact_num::js((px * 1000.).round() / 1000.);
    let (width, height) = (side(width), side(height));
    let ratio = if width == height {
        String::new()
    } else {
        format!(" viewBox='0 0 {width} {height}'")
    };
    format!("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='{width}' height='{height}'{ratio}/%3E")
}

/// `symbolBox` (symbol-geometry.js): shares the kernel's SVG 2 `viewBox` grammar.
fn symbol_box(text: &str) -> [f64; 4] {
    exact_kernel::object::view_box_f64(text)
}

/// The neutral look's `symbol-scale`.
fn symbol_scale() -> f64 {
    use exact_kernel::generated::{metric, METRICS};
    use exact_kernel::style::metrics::{value, Column};
    match value(&METRICS[metric::SYMBOL_SCALE], Column::Neutral) {
        exact_kernel::MetricValue::Number(n) => n,
        _ => 1.0,
    }
}

/// The source of a raster image with a `-exact-tint-color`, a template
/// (LLP 1011 §3): its alpha masks the tint. The page's sheet holds what every
/// such picture shares, keyed on `data-exact-tinted` (index.html), and the
/// picture's style holds its file as `mask-image`.
pub(super) fn tinted_raster<'a>(node: &super::NodeFacts<'a>) -> Option<&'a str> {
    (node.node_type == exact_kernel::NodeType::Image && node.style.mask.has(StyleId::TintColor))
        .then(|| node.props.str(PropId::ImageSource))
        .flatten()
        .filter(|s| !s.starts_with("symbol:"))
}

/// Populates the tinted mark, symbol attributes and the authored-sizing mark for an `Image` node.
/// The sizing mark keeps the zero-specificity default symbol box (`1em * scale`)
/// from overriding single-axis sizing, `aspect-ratio`, `border-box` padding,
/// inset stretching, or flex/grid sizing.
pub(super) fn image_marks(out: &mut SortedMap<String, String>, node: &super::NodeFacts<'_>) {
    if tinted_raster(node).is_some() {
        out.insert("data-exact-tinted".into(), String::new());
        // CSS fetches a mask in CORS mode. The picture is fetched in it too, so
        // that one response answers both: WebKit shares none between the two
        // modes, and would fetch the file twice.
        out.get_or_insert_with("crossorigin".into(), String::new);
    }
    let source = node.props.str(PropId::ImageSource);
    let may_be_symbol = source.is_none() || source.is_some_and(|s| s.starts_with("symbol:"));
    if may_be_symbol && has_authored_sizing(&node.style.written) {
        out.insert("data-symbol-sized".into(), String::new());
    }
    let Some(role) = source.and_then(|s| s.strip_prefix("symbol:")) else {
        return;
    };
    // A role, an icon token's form, or `sf/` a role's Apple name (LLP 1121 D10).
    let symbol = exact_kernel::symbol_path(role);
    out.insert("data-symbol-source".into(), format!("symbol:{role}"));
    match exact_kernel::Icon::parse(role).filter(|i| i.path.is_empty() && !i.svg.is_empty()) {
        // An icon's SVG that is no template: the page draws the file.
        Some(icon) => {
            out.insert("src".into(), format!("assets/{}", icon.svg));
            out.insert("data-symbol-file".into(), String::new());
        }
        None => {
            out.insert(
                "data-symbol-path".into(),
                symbol.map(|s| s.d).unwrap_or("").into(),
            );
        }
    }
    fill_marks(out, role, symbol);
    // Decorative unless the author named it (`alt`, `aria-label`).
    if !out.contains_key("alt") {
        out.insert("alt".into(), String::new());
    }
}

fn has_authored_sizing(written: &exact_kernel::StyleMask) -> bool {
    use StyleId::{
        AlignSelf, AspectRatio, Bottom, BoxSizing, FlexBasis, FlexGrow, Height, Left, Right, Top,
        Width,
    };
    [
        Width,
        Height,
        AspectRatio,
        BoxSizing,
        Top,
        Right,
        Bottom,
        Left,
        FlexGrow,
        FlexBasis,
        AlignSelf,
    ]
    .iter()
    .any(|&id| written.has(id))
}

/// A filled path is a silhouette, drawn filled, not stroked: a role's
/// even-odd, an icon's paths each by its rule (`d`s joined by `;`): nonzero,
/// or even-odd where its SVG says so (`data-symbol-evenodd`; glue.js writes
/// each `<path>`'s `fill-rule` from it). A nonzero icon's attributes are as
/// before. `role`: the source after `symbol:`; `symbol`: its path.
fn fill_marks(
    out: &mut SortedMap<String, String>,
    role: &str,
    symbol: Option<exact_kernel::SymbolPath<'_>>,
) {
    if symbol.is_some_and(|s| s.filled) {
        out.insert("data-symbol-fill".into(), String::new());
    }
    if symbol.is_some_and(|s| s.mirror) {
        out.insert("data-symbol-mirror".into(), String::new());
    }
    if let Some(s) = symbol.filter(|s| s.filled && !s.even_odd) {
        out.insert("data-symbol-nonzero".into(), String::new());
        out.insert("data-symbol-viewbox".into(), s.view_box.into());
    } else if let Some(s) =
        symbol.filter(|s| s.filled && s.even_odd && exact_kernel::Icon::parse(role).is_some())
    {
        out.insert("data-symbol-evenodd".into(), String::new());
        out.insert("data-symbol-viewbox".into(), s.view_box.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_box_matches_svg2_grammar_shared_with_kernel_and_js() {
        for (input, expected) in [
            ("0 0 13 24", [0.0, 0.0, 13.0, 24.0]),
            ("  0, 0, 13, 24  ", [0.0, 0.0, 13.0, 24.0]),
            ("0,0,13,24", [0.0, 0.0, 13.0, 24.0]),
            ("0 , 0 , 13 , 24", [0.0, 0.0, 13.0, 24.0]),
            ("-2.1 1.8 13.3 24", [-2.1, 1.8, 13.3, 24.0]),
            ("0 0 +13 24", [0.0, 0.0, 13.0, 24.0]),
            ("0 0 .5 24", [0.0, 0.0, 0.5, 24.0]),
            ("0 0 1e2 24", [0.0, 0.0, 100.0, 24.0]),
            ("0 0 1e+2 2.5e-1", [0.0, 0.0, 100.0, 0.25]),
            ("0 0\t13\n24", [0.0, 0.0, 13.0, 24.0]),
            ("0\r0\x0c13 24", [0.0, 0.0, 13.0, 24.0]),
            ("-0 0 13 24", [0.0, 0.0, 13.0, 24.0]),
        ] {
            assert_eq!(symbol_box(input), expected, "{input:?}");
        }
        for invalid in [
            "",
            "   ",
            "0 0 13 24,",
            ",0 0 13 24",
            ",0 13 24",
            "0,,0 13 24",
            "0, ,0 13 24",
            "0 0 0x10 24",
            "0 0 0b10 24",
            "0 0 0o10 24",
            "0 0 13. 24",
            "0 0 . 24",
            "0 0 1e 24",
            "0 0 1e+ 24",
            "0-1 13 24",
            "0 0\u{00a0}13 24",
            "0 0\x0b13 24",
            "0 0 0 24",
            "0 0 13 0",
            "0 0 -13 24",
            "0 0 13 -24",
            "0 0 NaN 24",
            "0 0 Infinity 24",
            "0 0 inf 24",
            "0 0 1e40 24",
            "0 0 1e-50 24",
            "0 0 13",
            "0 0 13 24 5",
        ] {
            assert_eq!(symbol_box(invalid), [0.0, 0.0, 24.0, 24.0], "{invalid:?}");
        }
    }
}
