//! The parts of a route header the Mac's toolbar can draw.

use super::{
    badge_face, filled, has, has_press, has_spoken_text, holds_heading, is_back, literal,
    lowers_to_text, opted_out, part, symbol, top_layer, Bar, HeaderNode, Part, Place, TextStyles,
    BOXES,
};
use contract_syntax::{Attr, Expr, Span};

/// Whether the Mac's toolbar draws a readout (`MacBarFace`): a text, a
/// symbol, or a box of words, symbols and dots; anything else (a spinner, a
/// picture, a control) it has no face for. A part the compiler cannot see is
/// given the benefit.
fn mac_draws(readout: HeaderNode<'_>) -> bool {
    match readout.element() {
        Some((tag, _, _)) if lowers_to_text(tag) => true,
        Some(("image", _, _)) => symbol(readout),
        Some((tag, _, _)) if BOXES.contains(&tag) => readout.children().all(|k| match part(k) {
            Part::Text | Part::Hidden | Part::Doubt => true,
            Part::Box => mac_draws(k),
            Part::Other => symbol(k),
            _ => false,
        }),
        Some(_) => false,
        None => true,
    }
}

/// Whether `button` lowered as a native button (`TextStyle.native`), or was
/// not reached by lowering (given the benefit). One lowered more than one way
/// (a slot's fill placed twice) is read as custom.
fn is_native_button(button: HeaderNode<'_>, lowered: &TextStyles) -> bool {
    let (Some(("button", _, _)), Some(instance)) = (button.element(), button.instance()) else {
        return false;
    };
    let site = lowered.get(&(button.span(), instance, "button".into()));
    !matches!(site, Some(style) if style.as_ref().and_then(|s| s.native) != Some(true))
}

/// `HeaderMac.showable` accepts every native button (lowering admits only a
/// symbol as its image), and of a custom button a badge, a painted face or a
/// toolbar item of text and at most one image. A `button` lowering did not
/// reach is given the benefit. One it lowered more than one way (a slot's
/// fill placed twice) is read as a custom button.
fn mac_button(button: HeaderNode<'_>, lowered: &TextStyles) -> bool {
    if is_native_button(button, lowered) {
        return true;
    }
    // `HeaderMac`'s `textOnly` reads the node kind that the tag lowers to.
    fn text_only(node: HeaderNode<'_>) -> bool {
        matches!(part(node), Part::Doubt)
            || node
                .element()
                .is_some_and(|(tag, _, _)| lowers_to_text(tag))
                && node.children().all(text_only)
    }

    let mut images = 0;
    let ordinary = button.children().all(|child| {
        if matches!(child.element(), Some(("image", _, _))) && child.children().next().is_none() {
            images += 1;
            true
        } else {
            text_only(child)
        }
    });
    if ordinary && images <= 1 {
        return true;
    }
    let mut shown = button
        .children()
        .filter(|k| !matches!(part(*k), Part::Hidden));
    (shown
        .next()
        .is_some_and(|child| badge_face(child).0 != Place::Free)
        && shown.next().is_none())
        || mac_painted(button, false) == Some(true)
}

/// `MacBarFace` needs a sized dot or text with an authored font and a
/// nonempty `drawnContent`.
fn mac_painted(node: HeaderNode<'_>, inherited_font: bool) -> Option<bool> {
    fn writes_font(attrs: &[Attr]) -> bool {
        ["font", "font-family", "font-size", "font-weight"]
            .iter()
            .any(|name| has(attrs, name))
    }
    let font = inherited_font || node.element().is_some_and(|(_, _, a)| writes_font(a));
    node.children().try_fold(false, |painted, child| {
        let qualifies = match part(child) {
            Part::Hidden => false,
            Part::Doubt => true,
            Part::Text => child.element().is_some_and(|(_, _, attrs)| {
                (font || writes_font(attrs)) && has_spoken_text(child)
            }),
            Part::Box if mac_dot(child) => true,
            Part::Box => mac_painted(child, font)?,
            Part::Other if symbol(child) => false,
            _ => return None,
        };
        Some(painted || qualifies)
    })
}

fn mac_dot(node: HeaderNode<'_>) -> bool {
    let Some((_, _, attrs)) = node.element() else {
        return false;
    };
    let positive = |name| {
        attrs
            .iter()
            .rev()
            .find(|a| a.name == name)
            .is_some_and(|a| match &a.value {
                Expr::Number(n, _) => *n > 0.,
                // The kernel resolves relative lengths with the layout's font and viewport.
                Expr::Str(s, _) => s
                    .strip_suffix("px")
                    .unwrap_or(s)
                    .parse::<f64>()
                    .map_or(true, |n| n > 0.),
                _ => true,
            })
    };
    filled(node)
        && positive("width")
        && positive("height")
        && node
            .children()
            .all(|child| matches!(part(child), Part::Hidden))
}

/// Whether the Mac's toolbar may show a tablist as its segments
/// (`HeaderMac.titleTabs`): two or more tabs, each a `button role="tab"` that
/// presses and shows a title alone. Tabs or titles the compiler cannot see
/// (an `if`, a `for`, a use, a computed text) are given the benefit.
fn mac_tabs(list: HeaderNode<'_>, lowered: &TextStyles) -> bool {
    let mut tabs = 0;
    for k in list.children() {
        match part(k) {
            Part::Hidden => continue,
            Part::Doubt => return true,
            _ => {}
        }
        let Some(("button", _, attrs)) = k.element() else {
            return false;
        };
        if literal(attrs, "role") != Some("tab") || !has(attrs, "press") || !mac_title(k, lowered) {
            return false;
        }
        tabs += 1;
    }
    tabs >= 2
}

/// Whether a tab shows a title alone (`HeaderMac.titleTabs`): for a native
/// button, non-empty words and no symbol (a badge beside the title stays
/// admitted because `HeaderMac.titleTabs` checks `tab.face?.symbol == nil`);
/// for a custom button, texts and nothing else, one of them words (an
/// `aria-label` is no title).
fn mac_title(tab: HeaderNode<'_>, lowered: &TextStyles) -> bool {
    if is_native_button(tab, lowered) {
        let mut words = false;
        for (node, ()) in tab.regions()[0].walk_regions_with((), |k, _| {
            [matches!(part(k), Part::Box).then_some(()), None]
        }) {
            match (part(node), node.element()) {
                (Part::Hidden, _) => {}
                (Part::Doubt, _) => words = true,
                (_, Some(("image", positional, _))) if matches!(positional.first(), Some(Expr::Str(s, _)) if s.starts_with("symbol:")) =>
                {
                    return false;
                }
                (_, Some((tag, positional, _))) if lowers_to_text(tag) => {
                    words |= !matches!(positional.first(), Some(Expr::Str(s, _)) if s.is_empty());
                }
                _ => {}
            }
        }
        return words;
    }
    let mut words = false;
    for t in tab.children() {
        match (part(t), t.element()) {
            (Part::Hidden, _) => {}
            (Part::Doubt, _) => words = true,
            (_, Some((tag, positional, _))) if lowers_to_text(tag) => {
                words |= !matches!(positional.first(), Some(Expr::Str(s, _)) if s.is_empty());
            }
            _ => return false,
        }
    }
    words
}

/// The first part of `header` the Mac's toolbar has no place for, and why, as
/// `HeaderMac.read` decides (LLP 1115.002 D2): it walks boxes, takes the
/// heading, the first text after it as the window's subtitle, the buttons
/// whose face an item shows, the readouts it draws, one search field of its
/// own and one tablist of titles; anything else keeps the whole header in
/// the page. Give the named Back control the benefit on any route.
/// Each arm of a choice is read alone from the places as they
/// stand before it, and what a part is because of a place (a second search
/// field, a text after the subtitle) is said only when it holds however the
/// choices go (`Place`).
pub(super) fn mac_refusal(
    bar: &Bar<'_>,
    header: HeaderNode<'_>,
    back: Option<&str>,
    lowered: &TextStyles,
) -> Option<(Span, &'static str)> {
    // The heading passed, the subtitle, the search field, the tablist.
    const PASSED: usize = 0;
    const SUBTITLE: usize = 1;
    const SEARCH: usize = 2;
    const TABLIST: usize = 3;
    fn walk<'a>(
        bar: &Bar<'_>,
        nodes: impl Iterator<Item = HeaderNode<'a>>,
        back: Option<&str>,
        lowered: &TextStyles,
        at: &mut [Place; 4],
        kept: bool,
    ) -> Option<(Span, &'static str)> {
        for k in nodes {
            if bar.unchecked_items.contains(&k.site()) {
                continue;
            }
            let what = match part(k) {
                _ if k.is_choice() => {
                    let mut ends = Vec::new();
                    for (index, arm) in k.regions().into_iter().enumerate() {
                        if bar.titled_arms.contains(&(k.site(), index)) {
                            continue;
                        }
                        let mut one = *at;
                        if let Some(found) = walk(bar, arm.roots(), back, lowered, &mut one, kept) {
                            return Some(found);
                        }
                        ends.push(one);
                    }
                    for (i, place) in at.iter_mut().enumerate() {
                        *place = Place::join(ends.iter().map(|e| e[i]));
                    }
                    continue;
                }
                Part::Hidden => {
                    let layer = k.element()
                        .filter(|(_, _, attrs)| literal(attrs, "display") != Some("none"))
                        .and_then(|(tag, _, attrs)| top_layer(tag, attrs));
                    if let Some(what) = layer {
                        return Some((k.span(), what));
                    }
                    continue;
                }
                Part::Doubt => continue,
                Part::Search if opted_out(k) => "a search field the app draws (`appearance=\"none\"`)",
                Part::Search if kept => "a search field in a box that writes `appearance=\"none\"`",
                Part::Search if at[SEARCH] == Place::Taken => "a second search field",
                Part::Tablist if opted_out(k) => "a tablist that writes `appearance=\"none\"`",
                Part::Tablist if kept => "a tablist in a box that writes `appearance=\"none\"`",
                Part::Tablist if at[TABLIST] == Place::Taken => "a second tablist",
                Part::Tablist if !mac_tabs(k, lowered) => {
                    "a tablist that is not two or more tabs each showing a title alone"
                }
                Part::Search => {
                    at[SEARCH] = Place::Taken;
                    continue;
                }
                Part::Tablist => {
                    at[TABLIST] = Place::Taken;
                    continue;
                }
                Part::Heading => {
                    at[PASSED] = Place::Taken;
                    continue;
                }
                Part::Text => match (at[PASSED], at[SUBTITLE]) {
                    (Place::Taken, Place::Taken) | (Place::Free, _) => {
                        "a text that is neither its heading nor the one after it"
                    }
                    (Place::Taken, _) => {
                        at[SUBTITLE] = Place::Taken;
                        continue;
                    }
                    (Place::Maybe, subtitle) => {
                        at[SUBTITLE] = Place::join([subtitle, Place::Taken]);
                        continue;
                    }
                },
                Part::Status if mac_draws(k) => continue,
                Part::Status => "a readout holding more than words, symbols and dots",
                Part::Pressable if has_press(k) && holds_heading(k) => "a pressable title",
                Part::Pressable if is_back(k, back) => continue,
                Part::Pressable if opted_out(k) => "a button that writes `appearance=\"none\"`",
                Part::Pressable if mac_button(k, lowered) => continue,
                Part::Pressable => "a button without a supported toolbar face",
                Part::Box => match walk(bar, k.children(), back, lowered, at, kept || opted_out(k)) {
                    Some(found) => return Some(found),
                    None => continue,
                },
                Part::Other => "an element other than its heading, its subtitle, buttons, readouts, a search field and a tablist",
            };
            return Some((k.span(), what));
        }
        None
    }
    let mut at = [Place::Free; 4];
    walk(bar, header.children(), back, lowered, &mut at, false)
}
