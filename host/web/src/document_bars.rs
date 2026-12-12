//! LLP 1115.000 D4.15 — a page built ahead of time marks the header that is
//! its route's bar `data-exact-bar`, by the kernel's rule
//! (`exact_kernel::bars::header_bar`), as navigation.js marks it (`barItems`).
//! The mark sizes the bar's symbols (neutral.css), so they are the bar's size
//! before the page adopts. A site's header is marked `data-exact-site`
//! instead ([`site_header`]), so it is drawn as written before then too.

use super::Source;
use exact_kernel::{NodeFacts, PropId, SortedMap, SortedSet, ViewId};
use exact_plan::EventKind;

/// The page's nodes and which hear `press`, as the kernel's header rule reads
/// a tree ([`exact_kernel::bars::Tree`]).
struct BarTree<'t, S: Source> {
    src: &'t S,
    handlers: &'t SortedMap<ViewId, Vec<EventKind>>,
}

impl<S: Source> exact_kernel::bars::Tree for BarTree<'_, S> {
    type Node = ViewId;
    fn facts(&self, id: ViewId) -> u32 {
        let Some(node) = self.src.facts(id) else {
            return 0;
        };
        let props = node.props;
        let press = self
            .handlers
            .get(&id)
            .is_some_and(|kinds| kinds.contains(&EventKind::Press));
        // A button that shows or toggles a popover, or shows a dialog
        // modally or closes one (`fact::COMMANDS`): `Invocation` restated over the source's names,
        // since `Invocation::of` resolves a name through a kernel and a
        // render's tree (`DocTree`) has none.
        let named = |prop| {
            let name = props.str(prop).filter(|name| !name.is_empty())?;
            self.src.facts(self.src.resolve(id, name)?)
        };
        let button = node.node_type == exact_kernel::NodeType::Pressable
            || exact_kernel::ControlKind::of(node.node_type, props)
                == Some(exact_kernel::ControlKind::Button);
        let is = |prop, words: &[&str]| {
            props
                .str(prop)
                .is_some_and(|w| words.iter().any(|v| w.eq_ignore_ascii_case(v)))
        };
        let opens = button
            && match named(PropId::Commandfor) {
                Some(commanded) => {
                    (commanded.props.get(PropId::Popover).is_some()
                        && is(PropId::Command, &["show-popover", "toggle-popover"]))
                        || (commanded.props.str(PropId::SemanticTag) == Some("dialog")
                            && is(PropId::Command, &["show-modal", "close"]))
                }
                None => {
                    named(PropId::Popovertarget)
                        .is_some_and(|t| t.props.get(PropId::Popover).is_some())
                        && !is(PropId::Popovertargetaction, &["hide"])
                }
            };
        exact_kernel::bars::fact::of(&node, press, opens, None)
    }
    /// A `head` is no child to the rule, as it is none to navigation.js's
    /// (`barItems`), which reads the page's elements.
    fn children(&self, id: ViewId) -> Vec<ViewId> {
        let shown = |child: &ViewId| {
            self.src
                .facts(*child)
                .is_none_or(|node| !node.node_type.is_metadata())
        };
        let mut children = self.src.children(id).into_owned();
        children.retain(shown);
        children
    }
}

/// The header iOS makes `route`'s bar of, if any, unless it is a site's
/// ([`site_header`]), which the web draws as written.
pub(super) fn bar_header<S: Source>(
    src: &S,
    handlers: &SortedMap<ViewId, Vec<EventKind>>,
    route: ViewId,
) -> Option<ViewId> {
    exact_kernel::bars::header_bar(&BarTree { src, handlers }, route, false)
        .map(|shape| shape.header)
        .filter(|header| !site_header(src, *header))
}

/// LLP 1153 D8 — whether `header` is a site's: it holds a `nav` anywhere,
/// a popover's too, or more than one link outside any `popover` or
/// `dialog` in it (a menu's links are its button's, as an app bar's are).
/// The shell draws it as written, with no app bar (`data-exact-site`), as
/// navigation.js `siteHeader` decides on a live page.
pub(super) fn site_header<S: Source>(src: &S, header: ViewId) -> bool {
    exact_kernel::bars::site_header(
        &BarTree {
            src,
            handlers: &SortedMap::new(),
        },
        header,
    )
}

/// Mark the headers of `node` that are a site's ([`site_header`]) when it
/// is a route, as `navigation.project` marks them: any node with a
/// `navigationKey`, whether or not its root names a Back control.
pub(super) fn mark_sites<S: Source>(
    src: &S,
    node: &NodeFacts<'_>,
    children: &[ViewId],
    sites: &mut SortedSet<ViewId>,
) {
    if node.props.str(PropId::NavigationKey).is_none() {
        return;
    }
    for &child in children {
        let header = src
            .facts(child)
            .is_some_and(|c| c.props.str(PropId::SemanticTag) == Some("header"));
        if header && site_header(src, child) {
            sites.insert(child);
        }
    }
}

/// Mirror `routes.js` `isDialogFrame`: a modal/popover route (or its single wrapper child) whose
/// first rendered child is an unauthored heading+button `header` with at most one non-layer sibling.
fn is_dialog_frame<S: Source>(src: &S, children: &[ViewId], sites: &SortedSet<ViewId>) -> bool {
    let mut visible = children
        .iter()
        .copied()
        .filter(|&c| src.facts(c).is_some_and(|n| !n.node_type.is_metadata()));
    let Some(first) = visible.next() else {
        return false;
    };
    let Some(first_node) = src.facts(first) else {
        return false;
    };
    if first_node.props.str(PropId::SemanticTag) != Some("header") {
        return false;
    }
    if sites.contains(&first)
        || first_node.style.appearance == exact_kernel::Appearance::None
        || site_header(src, first)
    {
        return false;
    }
    let (mut has_heading, mut has_button) = (false, false);
    for child in src.children(first).iter().copied() {
        let Some(n) = src.facts(child) else {
            continue;
        };
        if n.node_type.is_metadata() {
            continue;
        }
        let tag = super::tag_of(&n, false);
        let is_heading = matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            || n.props.str(PropId::AccessibilityRole) == Some("heading");
        if is_heading {
            has_heading = true;
        } else if tag == "button" {
            has_button = true;
        } else {
            return false;
        }
    }
    if !has_heading || !has_button {
        return false;
    }
    let mut bodies = 0u32;
    for sibling in visible {
        let Some(n) = src.facts(sibling) else {
            continue;
        };
        if n.props.str(PropId::SemanticTag) == Some("dialog")
            || n.props.get(PropId::Popover).is_some()
        {
            continue;
        }
        bodies += 1;
        if bodies > 1 {
            return false;
        }
    }
    true
}

/// Mark a route with `navigationBar="transparent"` and its first live child `<header>` (when not
/// drawn as written) so server-rendered pages paint the bar clear over its content before the
/// runtime measures `--exact-bar-height` (`routes.js` `clearBar`, `neutral.css`). Returns the
/// attribute value for `data-exact-bar-route` (`"ssr"` unless the header wrote `margin-bottom`,
/// else `""`) and records the same mark for the header's `data-exact-clear`.
pub(super) fn mark_clear_bar<S: Source>(
    src: &S,
    node: &NodeFacts<'_>,
    children: &[ViewId],
    sites: &SortedSet<ViewId>,
    clear_bars: &mut SortedMap<ViewId, &'static str>,
) -> Option<&'static str> {
    if node.props.str(PropId::NavigationKey).is_none()
        || node.props.str(PropId::NavigationBack).is_some()
        || node.props.str(PropId::NavigationBar) != Some("transparent")
    {
        return None;
    }
    let first = children
        .iter()
        .copied()
        .find(|&c| src.facts(c).is_some_and(|n| !n.node_type.is_metadata()))?;
    let header = src.facts(first)?;
    if header.props.str(PropId::SemanticTag) != Some("header")
        || sites.contains(&first)
        || (header.style.written.has(exact_kernel::StyleId::Appearance)
            && header.style.appearance == exact_kernel::Appearance::None)
        || site_header(src, first)
    {
        return None;
    }
    let value = if header
        .style
        .written
        .has(exact_kernel::StyleId::MarginBottom)
    {
        ""
    } else {
        "ssr"
    };
    clear_bars.insert(first, value);
    Some(value)
}

/// Mark modal/popover routes with `data-exact-dialog-frame` (`route` or `box` + `inner` on the
/// wrapper child) on SSR pages, matching `navigation/routes.js` `syncDialogFrame` (#3648).
pub(super) fn mark_dialog_frame<S: Source>(
    src: &S,
    id: ViewId,
    node: &NodeFacts<'_>,
    children: &[ViewId],
    sites: &SortedSet<ViewId>,
    frames: &mut SortedMap<ViewId, &'static str>,
) {
    if !matches!(
        node.props.str(PropId::NavigationPresentation),
        Some("modal" | "popover")
    ) {
        return;
    }
    if is_dialog_frame(src, children, sites) {
        frames.insert(id, "route");
        return;
    }
    let first = children
        .iter()
        .copied()
        .find(|&c| src.facts(c).is_some_and(|n| !n.node_type.is_metadata()));
    if let Some(box_id) = first {
        let box_children = src.children(box_id);
        if is_dialog_frame(src, &box_children, sites) {
            frames.insert(id, "box");
            frames.insert(box_id, "inner");
        }
    }
}
