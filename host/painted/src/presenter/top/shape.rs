//! What an authored subtree is to the top layer (LLP 1115.001 D10): the
//! shape rule, read from the kernel's tree.
//!
//! **An alert** (LLP 1115 D6) is an `alertdialog`, a `dialog` or a popover,
//! whose rows are explanatory text, actions (a `button` with a `press` that
//! also closes it) and one cancel (a closing `button` with no `press`), with
//! at most three buttons (the cancel alone is the one-button alert): the rule the Apple hosts follow
//! (`ConfirmationShape.swift`, `AlertsMac.swift`'s `plan`). Its title is the
//! `aria-label`, else its first line; its message is the rest.
//!
//! **A menu** (LLP 1021 D3) is a popover that is no confirmation: each
//! `button` row with a `press` is an item (its title, its symbol, whether it
//! is destructive, disabled or checked), a row that opens another menu is
//! that menu's opener, a `role="group"` row is a section of its own items
//! headed by its `aria-label`, an `hr` row is a separator, and any other row
//! keeps the popover from being a menu, as Apple's `MenuShape.swift` rules.
//!
//! The rule itself, what counts as an alert and what its words are, is the
//! kernel's (`exact_kernel::confirmation`), which lowering and the Apple
//! hosts read too. What is here is the reading of the kernel's tree: which
//! rows are text, actions and the cancel.
//!
//! **An alert's outside** (LLP 1115.000 D13.4) is its `closedby`, read as it
//! stands, written or implied: `any` lets a tap outside dismiss it, which is
//! what a Material dialog does unless told otherwise; `closerequest`, what
//! lowering implies for the shape, leaves Back and Escape alone to cancel
//! it; `none` refuses those too.
pub use exact_kernel::confirmation::{alert_text, is_alert};
use exact_kernel::{
    ControlKind, Direction, Display, Invocation, Kernel, NodeKey, NodeRef, NodeType, PropId,
    StyleId, ViewId,
};

/// One row a person can choose: an alert's button or a menu's item.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The authored `button`.
    pub node: ViewId,
    /// What it says.
    pub title: String,
    /// A menu item's supporting text and its computed direction.
    pub subtitle: Option<(String, Direction)>,
    /// The menu item's accessible name when it differs from the painted title.
    pub menu_label: Option<String>,
    /// The title's computed direction, from its text node or the button's label.
    pub direction: Direction,
    /// Its symbol role (`delete`), for a menu's leading symbol.
    pub symbol: Option<String>,
    /// The symbol image's computed direction (from the image child, else the button).
    pub symbol_direction: Direction,
    /// `destructive`.
    pub destructive: bool,
    /// Not `disabled`.
    pub enabled: bool,
    /// The alert's cancel: it closes and runs nothing.
    pub cancel: bool,
    /// `aria-checked`.
    pub checked: bool,
    /// Carries `aria-checked` or a checkable menuitem role, so sibling rows
    /// reserve the leading check column even when unchecked.
    pub checkable: bool,
    /// What it opens, for a row that opens a submenu or a dialog.
    pub opens: Option<Opens>,
}

/// What a row opens in its menu's place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opens {
    /// The popover or the dialog.
    pub target: NodeKey,
    /// The target is itself a menu, so the row opens a submenu.
    pub menu: bool,
}

/// Explicitly written container style overrides on a menu popover (LLP
/// 1115.001 D10, #1956). Populated only for `popover` menus, never `<select>`.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuSurface {
    /// Explicitly written `background-color` on the menu popover node.
    pub background: Option<exact_kernel::ColorValue>,
    /// Nearest authored `accent-color` for resolving `AccentColor` in `background`.
    pub accent: Option<exact_kernel::ColorValue>,
    /// Explicitly written `border-radius` corners and resolution environment.
    pub radii: Option<([exact_kernel::Dimension; 4], exact_kernel::Env)>,
}

impl MenuSurface {
    fn read(kernel: &Kernel, pop: &NodeRef<'_>) -> Option<Self> {
        let written = pop.style.written;
        let background = written.has(StyleId::BackgroundColor).then(|| {
            pop.style
                .background_color
                .unwrap_or_else(|| pop.text_color())
        });
        let radius_written = [
            StyleId::BorderRadiusTopLeft,
            StyleId::BorderRadiusTopRight,
            StyleId::BorderRadiusBottomRight,
            StyleId::BorderRadiusBottomLeft,
        ]
        .into_iter()
        .any(|id| written.has(id));
        let radii = radius_written.then(|| {
            let env = kernel.env_of(pop.id);
            let corners = [
                pop.style.border_radius_top_left.clone(),
                pop.style.border_radius_top_right.clone(),
                pop.style.border_radius_bottom_right.clone(),
                pop.style.border_radius_bottom_left.clone(),
            ]
            .map(|d| d.resolve(&env));
            (corners, env)
        });
        if background.is_none() && radii.is_none() {
            return None;
        }
        Some(Self {
            background,
            accent: crate::paint::accent_of(pop),
            radii,
        })
    }
}

impl Row {
    pub(in crate::presenter) fn menu_name(&self) -> String {
        self.menu_label.as_ref().unwrap_or(&self.title).clone()
    }
}

/// What the top layer shows for one authored subtree.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    /// Material's basic dialog.
    Alert {
        /// The dialog's own written family; an inherited family stays on the page.
        font_family: Option<u16>,
        /// The headline.
        title: Option<String>,
        /// The authored text node backing `title`, when it did not come from `aria-label`.
        title_node: Option<ViewId>,
        /// The title's computed direction, from its text node or the dialog's label.
        title_direction: Direction,
        /// The supporting text.
        message: Option<String>,
        /// The authored text nodes backing `message`, in the order they are joined.
        message_nodes: Vec<ViewId>,
        /// Each message line's computed direction, in the order it is joined.
        message_directions: Vec<Direction>,
        /// The buttons as presented: the cancel, then the actions in the
        /// order the author wrote them.
        rows: Vec<Row>,
        /// Back and Escape cancel it (`closedby` is not `none`).
        cancellable: bool,
        /// A tap outside dismisses it (`closedby` is `any`).
        outside: bool,
    },
    /// Material's menu.
    Menu {
        /// The menu's items, headers, and separators.
        entries: Vec<Entry>,
        /// Authored container overrides for popover menus (`None` for `<select>`).
        surface: Option<Box<MenuSurface>>,
    },
}

/// One line of a menu.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// A row a person can choose.
    Item(Row),
    /// A line where the author wrote a separator, or around a section.
    Separator,
    /// A section's title (a `role="group"` row's `aria-label`), and the
    /// group's node and computed direction.
    Header(String, ViewId, Direction),
}

impl Plan {
    /// The rows a person can choose, in order.
    pub fn rows(&self) -> impl Iterator<Item = &Row> {
        match self {
            Plan::Alert { rows, .. } => rows.iter().collect::<Vec<_>>(),
            Plan::Menu { entries, .. } => (entries.iter())
                .filter_map(|e| match e {
                    Entry::Item(row) => Some(row),
                    _ => None,
                })
                .collect(),
        }
        .into_iter()
    }
}

pub(super) fn is_button(node: &NodeRef<'_>) -> bool {
    node.node_type == NodeType::Pressable
        || ControlKind::of(node.node_type, node.props) == Some(ControlKind::Button)
}

fn is_dialog(node: &NodeRef<'_>) -> bool {
    node.props.str(PropId::SemanticTag) == Some("dialog")
}

/// Whether `node` is presented as a confirmation: a `dialog`, or an
/// `alertdialog` popover.
pub fn is_confirmation(node: &NodeRef<'_>) -> bool {
    is_dialog(node) || node.props.str(PropId::AccessibilityRole) == Some("alertdialog")
}

/// Whether pressing `row` closes `pop` shown modally or as a popover, as
/// HTML resolves what it invokes (`Invocation::closes`).
fn closes(kernel: &Kernel, row: &NodeRef<'_>, pop: &NodeRef<'_>, modal: bool) -> bool {
    Invocation::of(kernel, row).is_some_and(|i| i.closes(pop, modal))
}

/// A node's text: a `text`'s own as it is read (`NodeRef::read_runs`: an
/// image in it is its label), white space collapsed; else its children's, a
/// space between them, less what is hidden from assistive technology (a
/// submenu row's `›`) and, unless `unshown`, what is `display: none` and a
/// text `visibility` hides. A label reference reads a subtree whole, shown
/// or not (accname 1.2 step 2B:
/// https://www.w3.org/TR/accname-1.2/#computation-steps).
fn text_of(node: &NodeRef<'_>, unshown: bool) -> String {
    if node.node_type == NodeType::Text {
        if !unshown && !node.shows_in_face() {
            return String::new();
        }
        let text = node.read_runs().concat();
        return text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    node.child_nodes()
        .filter(|n| {
            (unshown || n.style.display != Display::None)
                && n.props.bool(PropId::AccessibilityElementsHidden) != Some(true)
        })
        .map(|n| text_of(&n, unshown))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A confirmation's rows: its children, read through the `message` box of
/// texts and the `actions` box of buttons the compiler groups an alert into
/// (`alertPart`, contract/lower/src/alert_parts.rs) so a host that draws it
/// can scroll its message. A box holding anything else stays a row of its
/// own, which no confirmation's shape admits.
fn confirmation_rows<'k>(kernel: &'k Kernel, pop: &NodeRef<'k>) -> Vec<NodeRef<'k>> {
    let node = |id| kernel.node(id);
    (pop.children().into_iter().filter_map(node))
        .flat_map(|row| {
            let rows: Vec<NodeRef<'k>> = row.children().into_iter().filter_map(node).collect();
            let all = |keep: fn(&NodeRef<'_>) -> bool| rows.iter().all(keep);
            let crossed = row.node_type == NodeType::View
                && match row.props.str(PropId::AlertPart) {
                    Some("message") => all(|r| r.node_type == NodeType::Text),
                    Some("actions") => all(is_button),
                    _ => false,
                };
            if crossed {
                rows
            } else {
                vec![row]
            }
        })
        .collect()
}

pub(in crate::presenter) fn direction(node: &NodeRef<'_>) -> Direction {
    node.computed_row(StyleId::Direction, |s| s.direction)
}

/// A button's row: its face's title, else its label, else its text.
pub(in crate::presenter) fn row(kernel: &Kernel, node: &NodeRef<'_>, cancel: bool) -> Row {
    let face = kernel.press_face(node.id).unwrap_or_default();
    let has_nested = node.child_nodes().any(|child| {
        child.shows_in_face() && !matches!(child.node_type, NodeType::Text | NodeType::Image)
    });
    let title_node = (!has_nested && face.title.is_some())
        .then(|| {
            node.child_nodes()
                .find(|child| child.node_type == NodeType::Text && child.shows_in_face())
        })
        .flatten();
    let symbol_node = face.symbol.as_ref().and_then(|_| {
        node.child_nodes()
            .find(|child| child.node_type == NodeType::Image && child.shows_in_face())
    });
    let title = face
        .title
        .filter(|_| !has_nested)
        .or(face.label)
        .unwrap_or_else(|| text_of(node, false));
    Row {
        node: node.id,
        title,
        subtitle: None,
        menu_label: None,
        direction: title_node
            .as_ref()
            .map_or_else(|| direction(node), direction),
        symbol: face.symbol,
        symbol_direction: symbol_node
            .as_ref()
            .map_or_else(|| direction(node), direction),
        destructive: node.props.bool(PropId::Destructive) == Some(true),
        enabled: node.props.bool(PropId::Disabled) != Some(true),
        cancel,
        checked: node.props.str(PropId::AccessibilityChecked) == Some("true"),
        checkable: node.props.str(PropId::AccessibilityChecked).is_some()
            || matches!(
                node.props.str(PropId::AccessibilityRole),
                Some("menuitemcheckbox" | "menuitemradio")
            ),
        opens: None,
    }
}

impl<D: super::DataSource> super::Presenter<D> {
    /// Native buttons have a subtitle slot. A custom button supplies it with two
    /// stacked texts in flow. Side-by-side or positioned texts share one title.
    pub(super) fn menu_row(&self, node: &NodeRef<'_>) -> Row {
        let kernel = self.host.kernel();
        let mut item = row(kernel, node, false);
        let children: Vec<_> = node.child_nodes().filter(NodeRef::shows_in_face).collect();
        let texts: Vec<_> = children
            .iter()
            .filter(|n| n.node_type == NodeType::Text)
            .collect();
        let simple = children
            .iter()
            .all(|n| matches!(n.node_type, NodeType::Text | NodeType::Image));
        let pair = match texts.as_slice() {
            [title, detail] if simple && children.len() <= 3 => {
                node.node_type != NodeType::Pressable || {
                    let stacked = match node.style.display {
                        exact_kernel::Display::Block => true,
                        exact_kernel::Display::Flex => matches!(
                            node.style.flex_direction,
                            exact_kernel::FlexDirection::Column
                                | exact_kernel::FlexDirection::ColumnReverse
                        ),
                        _ => false,
                    };
                    stacked
                        && [title, detail]
                            .iter()
                            .all(|n| !n.layout_position().is_out_of_flow())
                }
            }
            _ => false,
        };
        if simple {
            let (titles, details) = texts.split_at(if pair { 1 } else { texts.len() });
            let mut words = titles
                .iter()
                .filter_map(|n| Some((kernel.bar_text(n.id)?, direction(n))));
            if let Some((first, dir)) = words.next() {
                item.direction = dir;
                item.title = std::iter::once(first)
                    .chain(words.map(|(text, _)| text))
                    .collect::<Vec<_>>()
                    .join(" ");
            } else {
                item.title = node
                    .props
                    .str(PropId::AccessibilityLabel)
                    .unwrap_or_default()
                    .into();
                item.direction = direction(node);
            }
            item.subtitle = details
                .first()
                .and_then(|n| Some((kernel.bar_text(n.id)?, direction(n))));
        }
        let name = self.access_label(node).unwrap_or_else(|| {
            if !simple || texts.is_empty() {
                return self.access_words(node, true);
            }
            texts
                .iter()
                .filter(|n| n.props.bool(PropId::AccessibilityElementsHidden) != Some(true))
                .map(|n| {
                    self.access_label(n)
                        .unwrap_or_else(|| self.access_words(n, true))
                })
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(if pair { ", " } else { " " })
        });
        // The projected action has its own title even when all of its source
        // text is decorative and the author supplied no other name.
        let name = if name.is_empty() {
            std::iter::once(item.title.as_str())
                .chain(item.subtitle.as_ref().map(|(text, _)| text.as_str()))
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            name
        };
        item.menu_label = (name != item.title).then_some(name);
        item
    }
}

/// The alert `pop` is, or `None` for any other shape. `pressed` says
/// whether a node has a `press` handler.
/// `modal`: `pop` shows modally, which a `dialog`'s `close` ends, rather than
/// as a popover, which `hide-popover` ends.
pub fn alert(
    kernel: &Kernel,
    pop: ViewId,
    pressed: &dyn Fn(ViewId) -> bool,
    modal: bool,
) -> Option<Plan> {
    let pop = kernel.node(pop)?;
    if pop.props.str(PropId::AccessibilityRole) != Some("alertdialog")
        || !(is_dialog(&pop) || pop.props.str(PropId::Popover).is_some())
    {
        return None;
    }
    let children = confirmation_rows(kernel, &pop);
    let button = |n: &&NodeRef<'_>| is_button(n);
    let actions: Vec<&NodeRef<'_>> = (children.iter().filter(button))
        .filter(|n| pressed(n.id))
        .collect();
    let cancels: Vec<&NodeRef<'_>> = (children.iter().filter(button))
        .filter(|n| !pressed(n.id) && closes(kernel, n, &pop, modal))
        .collect();
    let texts: Vec<&NodeRef<'_>> = (children.iter())
        .filter(|n| n.node_type == NodeType::Text)
        .collect();
    let enabled = |n: &&NodeRef<'_>| n.props.bool(PropId::Disabled) != Some(true);
    // With no action it is the one-button alert, which tells; with actions,
    // one must be choosable.
    if children.len() != actions.len() + cancels.len() + texts.len()
        || !actions.iter().all(|n| closes(kernel, n, &pop, modal))
        || !(actions.is_empty() || actions.iter().any(enabled))
    {
        return None;
    }
    let mut text_lines: Vec<(ViewId, String, Direction)> = texts
        .iter()
        .map(|n| (n.id, text_of(n, false), direction(n)))
        .filter(|(_, line, _)| !line.is_empty())
        .collect();
    let lines: Vec<String> = text_lines.iter().map(|(_, line, _)| line.clone()).collect();
    if !is_alert(lines.len(), actions.len(), cancels.len()) {
        return None;
    }
    let label = pop
        .props
        .str(PropId::AccessibilityLabel)
        .filter(|l| !l.is_empty());
    let (title, message) = alert_text(label, &lines);
    let (title_node, title_direction) = if label.is_some() {
        (None, direction(&pop))
    } else {
        let (id, _, dir) = text_lines.remove(0);
        (Some(id), dir)
    };
    let (message_nodes, message_directions): (Vec<_>, Vec<_>) =
        text_lines.into_iter().map(|(id, _, dir)| (id, dir)).unzip();
    debug_assert_eq!(message_nodes.len(), message_directions.len());
    let mut rows: Vec<Row> = cancels
        .first()
        .map(|n| row(kernel, n, true))
        .into_iter()
        .collect();
    rows.extend(actions.iter().map(|n| row(kernel, n, false)));
    Some(Plan::Alert {
        font_family: pop
            .style
            .written
            .has(StyleId::FontFamily)
            .then(|| pop.computed_row(StyleId::FontFamily, |s| s.font_family)),
        title,
        title_node,
        title_direction,
        message,
        message_nodes,
        message_directions,
        rows,
        cancellable: pop.props.str(PropId::Closedby) != Some("none"),
        outside: pop.props.str(PropId::Closedby) == Some("any"),
    })
}

/// The menu `pop` is, or `None` for a popover that is a confirmation or has
/// no item. `pressed` says whether a node has a `press` handler.
pub fn menu(
    kernel: &Kernel,
    pop: ViewId,
    pressed: &dyn Fn(ViewId) -> bool,
    is_menu: &dyn Fn(NodeKey) -> bool,
    project: impl Fn(&NodeRef<'_>) -> Row,
) -> Option<Plan> {
    let pop = kernel.node(pop)?;
    pop.props.str(PropId::Popover)?;
    if is_confirmation(&pop) {
        return None;
    }
    // A context menu's preview and a submenu written inside its parent are
    // no rows of it, nor is what titles a menu or section (`aria-labelledby`).
    let rows = |node: &NodeRef<'_>| -> (Vec<ViewId>, Option<ViewId>) {
        let titles: Vec<&str> = (node.props.str(PropId::AccessibilityLabelledBy))
            .filter(|_| is_section(node) || is_menu_role(node))
            .map_or_else(Vec::new, |refs| refs.split_ascii_whitespace().collect());
        let mut titled_child = None;
        let out = (node.children().into_iter())
            .filter(|id| {
                kernel.node(*id).is_some_and(|n| {
                    if n.props.bool(PropId::ContextPreview) == Some(true)
                        || is_popover_only(kernel, &n, 0)
                    {
                        return false;
                    }
                    if n.props
                        .str(PropId::Id)
                        .is_some_and(|name| titles.contains(&name))
                    {
                        titled_child.get_or_insert(*id);
                        return false;
                    }
                    true
                })
            })
            .collect();
        (out, titled_child)
    };
    // The item a row is, if it is one.
    let item = |id: ViewId| -> Option<Row> {
        let node = kernel.node(id)?;
        // What a row opens: another popover, or a dialog by `show-modal`.
        let opens = (Invocation::of(kernel, &node))
            .filter(|i| i.opens() && i.target != pop.key)
            .map(|i| i.target);
        (is_button(&node) && (pressed(node.id) || opens.is_some())).then(|| Row {
            opens: opens.map(|target| Opens {
                target,
                menu: is_menu(target),
            }),
            ..project(&node)
        })
    };
    let rule = |entries: &mut Vec<Entry>| {
        if entries.last().is_some_and(|e| *e != Entry::Separator) {
            entries.push(Entry::Separator);
        }
    };
    let mut entries: Vec<Entry> = Vec::new();
    let (mut top_rows, titled_child) = rows(&pop);
    if is_menu_role(&pop) {
        if let Some(title_id) = titled_child {
            if let Some(title) = section_title(kernel, &pop) {
                let dir = kernel
                    .node(title_id)
                    .map_or_else(|| direction(&pop), |n| direction(&n));
                entries.push(Entry::Header(title, title_id, dir));
            }
        } else if let Some(first_id) = top_rows.first().copied() {
            if let Some(first) = kernel.node(first_id) {
                if is_menu_heading_text(kernel, &first, pressed) {
                    top_rows.remove(0);
                    let title = text_of(&first, false);
                    if !title.is_empty() {
                        entries.push(Entry::Header(title, first.id, direction(&first)));
                    }
                }
            }
        }
    }
    for id in top_rows {
        let Some(node) = kernel.node(id) else {
            continue;
        };
        if is_divider(&node) {
            rule(&mut entries);
        } else if is_section(&node) {
            // A section holds button rows only. Anything else in it, a
            // field or another group, keeps the popover from being a menu,
            // so it is painted as written, as Apple's `menuShaped` rules.
            let (rows, _) = rows(&node);
            if !(rows.iter()).all(|id| kernel.node(*id).is_some_and(|n| is_button(&n))) {
                return None;
            }
            let items: Vec<Entry> = rows.into_iter().filter_map(item).map(Entry::Item).collect();
            if items.is_empty() {
                continue;
            }
            rule(&mut entries);
            if let Some(title) = section_title(kernel, &node) {
                entries.push(Entry::Header(title, node.id, direction(&node)));
            }
            entries.extend(items);
            entries.push(Entry::Separator);
        } else if is_button(&node) {
            if let Some(row) = item(id) {
                entries.push(Entry::Item(row));
            }
        } else {
            return None;
        }
    }
    if entries.last() == Some(&Entry::Separator) {
        entries.pop();
    }
    let surface = MenuSurface::read(kernel, &pop).map(Box::new);
    entries
        .iter()
        .any(|e| matches!(e, Entry::Item(_)))
        .then_some(Plan::Menu { entries, surface })
}

fn is_divider(node: &NodeRef<'_>) -> bool {
    node.props.str(PropId::SemanticTag) == Some("hr")
}

/// Whether `node` is a nested popover or a plain container whose only children
/// are nested popovers (such as an `inert` wrapper around a menu tooltip):
/// closed popovers contribute no flow content, so it is no menu row.
fn is_popover_only(kernel: &Kernel, node: &NodeRef<'_>, depth: u8) -> bool {
    if node.props.str(PropId::Popover).is_some() {
        return true;
    }
    if depth >= 8
        || node.node_type != NodeType::View
        || is_button(node)
        || is_divider(node)
        || is_section(node)
    {
        return false;
    }
    let children = node.children();
    !children.is_empty()
        && children.into_iter().all(|id| {
            kernel
                .node(id)
                .is_some_and(|c| is_popover_only(kernel, &c, depth + 1))
        })
}

fn is_menu_role(node: &NodeRef<'_>) -> bool {
    node.props.str(PropId::AccessibilityRole) == Some("menu")
}

/// Whether `node` is a plain non-interactive `text` row that may title a
/// `role="menu"` popover when it appears first (LLP 1021 D3).
fn is_menu_heading_text(
    kernel: &Kernel,
    node: &NodeRef<'_>,
    pressed: &dyn Fn(ViewId) -> bool,
) -> bool {
    if node.node_type != NodeType::Text
        || is_button(node)
        || pressed(node.id)
        || node.props.str(PropId::Href).is_some()
        || node.props.str(PropId::Popovertarget).is_some()
        || node.props.str(PropId::Commandfor).is_some()
        || node.props.str(PropId::ContextPopover).is_some()
    {
        return false;
    }
    let interactive_role = node.props.str(PropId::AccessibilityRole).is_some_and(|r| {
        matches!(
            r,
            "button"
                | "link"
                | "checkbox"
                | "radio"
                | "switch"
                | "menuitem"
                | "menuitemcheckbox"
                | "menuitemradio"
        )
    });
    if interactive_role {
        return false;
    }
    node.children()
        .into_iter()
        .filter_map(|id| kernel.node(id))
        .filter(|c| c.style.display != Display::None)
        .all(|c| is_menu_heading_text(kernel, &c, pressed))
}

/// Whether a row of a menu is a section of rows (`role="group"`, as
/// WAI-ARIA's menu pattern groups items; LLP 1021 D3, amended 2026-11-12).
fn is_section(node: &NodeRef<'_>) -> bool {
    !is_button(node) && node.props.str(PropId::AccessibilityRole) == Some("group")
}

/// A section's title, its accessible name as accname's first steps give
/// it: the text of what its `aria-labelledby` names (each by its own
/// `aria-label`, else its text), else its `aria-label`; `None` for neither.
/// A title written in the section and named so is drawn by the web as
/// written, and is no row here.
fn section_title(kernel: &Kernel, node: &NodeRef<'_>) -> Option<String> {
    let named = node.props.str(PropId::AccessibilityLabelledBy).map(|refs| {
        (refs.split_ascii_whitespace())
            .filter_map(|name| kernel.find_by_id(name).into_iter().next())
            .filter_map(|key| kernel.node_by_key(key))
            .map(|n| match n.props.str(PropId::AccessibilityLabel) {
                Some(own) if !own.is_empty() => own.to_owned(),
                _ => text_of(&n, true),
            })
            .filter(|words| !words.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    });
    let label = node
        .props
        .str(PropId::AccessibilityLabel)
        .map(str::to_owned);
    (named.into_iter().chain(label)).find(|words| !words.is_empty())
}

#[cfg(test)]
#[path = "shape_tests.rs"]
mod tests;
