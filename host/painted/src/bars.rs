//! Structure projected into a shell's bars (LLP 1115.001 D11): where a
//! shell has bars of the platform's (Android's reader: Material's top app
//! bar and its navigation bar, `presenter/bars.rs`), a route's `header` is
//! the top bar and the navigation root's `tablist` the navigation bar, by
//! the rule every such host reads (`exact_kernel::bars`).
//!
//! This is the host's half: after each commit it reads the first navigation
//! root's routes and tabs by that rule, and takes what a bar stands for out
//! of the page, as iOS does (`HostCover`, LLP 1075.003 §3.5):
//!
//! - the header a top bar replaces takes no room and is neither painted nor
//!   hit ([`crate::navigation::Navigation::lifted`]). A header that holds a
//!   search field or a tablist keeps those in the page under the bar: then
//!   only what the bar shows of it (the heading, its buttons, whatever else
//!   holds neither) is taken out;
//! - the tablist the navigation bar replaces, likewise: one that holds the
//!   root's tabpanels keeps them in the page;
//! - each route is inset by the room its bars take: the top bar's at its
//!   top edge, the navigation bar's at its bottom, and the window's unsafe
//!   bands at either side of a covered page;
//! - a route the shell shows in a sheet (a `modal` one, or one pushed
//!   inside it, LLP 1115.001 D10, LLP 1156.008.001 B5) projects a header-shaped
//!   `header` into the sheet's own Material 3 small top app bar (64 dp floor,
//!   growing with `font_scale`) beneath its drag handle and reserves both at
//!   its top edge (plus the gesture bar at its foot, `presenter/stage.rs`).
//!   `navigationBar="none"` on the route or `appearance="none"` on `header`
//!   leaves the header in flow when an app draws or sizes its own sheet bar;
//! - each route so inset is a content owner whose local insets are that
//!   room, and the page's side insets, which its content reads as
//!   `var(--exact-safe-area-inset-*)` (LLP 1123 D9).
//!
//! The room is the shell's to say ([`Host::set_bar_room`]: it depends on
//! the window, the system's insets and the keyboard, which the presenter
//! holds). A shell without bars leaves the authored header and tablist in
//! the page.
use super::Host;
use crate::navigation::{sheet_of, Presented, RouteBar};
use exact_kernel::{
    Appearance, Bar, Dimension, Display, HeaderShape, HostCover, Kernel, NodeRef, Overflow,
    PositionType, PropId, RootTabs, StyleId, ViewId, Visibility,
};
use exact_plan::EventKind;
use exact_runner::DataSource;
use std::collections::{BTreeMap, BTreeSet};

/// Whether `node` is `ancestor` or inside it.
fn within(kernel: &Kernel, node: ViewId, ancestor: ViewId) -> bool {
    let mut at = Some(node);
    while let Some(id) = at {
        if id == ancestor {
            return true;
        }
        at = kernel.node(id).and_then(|n| n.parent);
    }
    false
}

/// The nodes of a header its bar stands for: the header itself, or, where
/// it holds a search field or a tablist (which stay in the page under the
/// bar), every part of it that holds neither.
fn lifted(kernel: &Kernel, shape: &HeaderShape<ViewId>) -> Vec<ViewId> {
    let kept: Vec<ViewId> = shape
        .search
        .into_iter()
        .chain(shape.segments)
        .chain(shape.kept.iter().copied())
        .collect();
    covered(kernel, shape.header, &kept)
}

const UNBOUNDED: [f32; 4] = [
    f32::NEG_INFINITY,
    f32::NEG_INFINITY,
    f32::INFINITY,
    f32::INFINITY,
];

fn map_rect(ts: tiny_skia::Transform, [l, t, r, b]: [f32; 4]) -> [f32; 4] {
    if ts.is_identity() {
        return [l, t, r, b];
    }
    let mut pts = [
        tiny_skia::Point::from_xy(l, t),
        tiny_skia::Point::from_xy(r, t),
        tiny_skia::Point::from_xy(r, b),
        tiny_skia::Point::from_xy(l, b),
    ];
    ts.map_points(&mut pts);
    let mut min_x = pts[0].x;
    let mut max_x = pts[0].x;
    let mut min_y = pts[0].y;
    let mut max_y = pts[0].y;
    for p in &pts[1..] {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    [min_x, min_y, max_x, max_y]
}

fn intersect_rect(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let l = a[0].max(b[0]);
    let t = a[1].max(b[1]);
    let r = a[2].min(b[2]);
    let bt = a[3].min(b[3]);
    (r > l && bt > t).then_some([l, t, r, bt])
}

fn node_clip(node: &NodeRef<'_>, mapped: [f32; 4], clip: [f32; 4]) -> (bool, Option<[f32; 4]>) {
    let cp = &node.style.rare.clip_path;
    let (ox, oy) = crate::paint::effective_overflow(node);
    let clips_x = ox != Overflow::Visible || cp.has_path() || cp.url().is_some();
    let clips_y = oy != Overflow::Visible || cp.has_path() || cp.url().is_some();
    if !clips_x && !clips_y {
        return (false, Some(clip));
    }
    let own = [
        if clips_x {
            mapped[0]
        } else {
            f32::NEG_INFINITY
        },
        if clips_y {
            mapped[1]
        } else {
            f32::NEG_INFINITY
        },
        if clips_x { mapped[2] } else { f32::INFINITY },
        if clips_y { mapped[3] } else { f32::INFINITY },
    ];
    (clips_y, intersect_rect(own, clip))
}

/// Accumulated transform and clip rect from `id`'s ancestors in root-to-parent order.
fn ancestor_space(kernel: &Kernel, id: ViewId) -> Option<(tiny_skia::Transform, [f32; 4])> {
    let mut chain = Vec::new();
    let mut cur = kernel.node(id)?.parent;
    while let Some(p) = cur {
        chain.push(p);
        cur = kernel.node(p).and_then(|n| n.parent);
    }
    let mut ts = tiny_skia::Transform::identity();
    let mut clip = UNBOUNDED;
    for anc_id in chain.into_iter().rev() {
        let anc = kernel.node(anc_id)?;
        let f = anc.frame;
        let presented = crate::paint::Presented::from_node(&anc);
        if presented.is_singular() {
            return None;
        }
        ts = ts.pre_concat(presented.node_transform(&anc, (f.x, f.y, f.width, f.height)));
        if crate::paint::space::is_singular_affine(ts) {
            return None;
        }
        let mapped = map_rect(ts, [f.x, f.y, f.x + f.width, f.y + f.height]);
        clip = node_clip(&anc, mapped, clip).1?;
    }
    Some((ts, clip))
}

/// The lowest visible painted bottom edge of `id` in page coordinates, seeded
/// with ancestor transforms and clips and honoring CSS containing-block rules,
/// or `None` when nothing visible paints.
fn row_bottom(kernel: &Kernel, id: ViewId) -> Option<f32> {
    let (ts, clip) = ancestor_space(kernel, id)?;
    row_bottom_walk(kernel, id, ts, clip, false, false, false)
}

fn row_bottom_walk(
    kernel: &Kernel,
    id: ViewId,
    ts: tiny_skia::Transform,
    clip: [f32; 4],
    in_subtree: bool,
    abs_cb: bool,
    fixed_cb: bool,
) -> Option<f32> {
    let node = kernel.node(id)?;
    let arena = kernel.arena();
    if node.node_type.is_metadata()
        || node.style.display == Display::None
        || node.props.str(PropId::SemanticTag) == Some("dialog")
        || kernel.host_block(id).is_some()
        || arena
            .slot_of(id)
            .and_then(|s| arena.cover(s))
            .is_some_and(HostCover::hides_content)
    {
        return None;
    }
    let pos = node.layout_position();
    if in_subtree
        && ((pos == PositionType::Absolute && !abs_cb) || (pos == PositionType::Fixed && !fixed_cb))
    {
        return None;
    }
    let f = node.frame;
    let presented = crate::paint::Presented::from_node(&node);
    if presented.is_singular() {
        return None;
    }
    let world_ts = ts.pre_concat(presented.node_transform(&node, (f.x, f.y, f.width, f.height)));
    if crate::paint::space::is_singular_affine(world_ts) {
        return None;
    }
    let mapped = map_rect(world_ts, [f.x, f.y, f.x + f.width, f.y + f.height]);
    let (clips_y, next_clip) = node_clip(&node, mapped, clip);
    let visible = node.computed_row(StyleId::Visibility, |s| s.visibility) == Visibility::Visible;
    let own_bottom = (visible && f.width > 0.0 && f.height > 0.0)
        .then(|| intersect_rect(mapped, clip).map(|c| c[3]))
        .flatten();
    if clips_y && own_bottom.is_some() {
        return own_bottom;
    }
    let Some(child_clip) = next_clip else {
        return own_bottom;
    };
    let next_fixed_cb = fixed_cb || node.is_fixed_containing_block();
    let next_abs_cb = abs_cb || next_fixed_cb || pos != PositionType::Static;
    own_bottom
        .into_iter()
        .chain(node.children().into_iter().filter_map(|child| {
            row_bottom_walk(
                kernel,
                child,
                world_ts,
                child_clip,
                true,
                next_abs_cb,
                next_fixed_cb,
            )
        }))
        .reduce(f32::max)
}

/// The vertical spacing removed if `list` switches from an in-flow `Room` back
/// to `display: none` under `Whole`: its non-auto resolved vertical margins
/// plus one column `row_gap` from its flex parent.
fn removable_tablist_spacing(kernel: &Kernel, list: &NodeRef<'_>) -> f32 {
    let margins = kernel.resolved_margins(list.key).unwrap_or([0.0; 4]);
    let top = if matches!(list.style.margin_top, Dimension::Auto) {
        0.0
    } else {
        margins[0]
    };
    let bottom = if matches!(list.style.margin_bottom, Dimension::Auto) {
        0.0
    } else {
        margins[2]
    };
    let gap = list
        .parent
        .and_then(|p| kernel.node(p))
        .map_or(0.0, |p| p.style.row_gap.max(0.0));
    (top + bottom + gap).max(0.0)
}

/// The room `tabs.tablist` keeps (`HostCover::Room`) so visible rows written
/// between the panels and the tablist (including `navigationTabAccessory`,
/// which painted hosts render in the page) rest flush on the navigation bar
/// instead of behind it, or `None` when `HostCover::Whole` applies
/// (LLP 1083.000 D4).
fn bar_room(kernel: &Kernel, tabs: &RootTabs, below: f32, viewport_height: f32) -> Option<f32> {
    const EPS: f32 = 0.01;
    if below <= 0.0 || tabs.rows_above.is_empty() {
        return None;
    }
    let end = tabs
        .rows_above
        .iter()
        .filter_map(|&id| row_bottom(kernel, id))
        .reduce(f32::max)?;
    let arena = kernel.arena();
    let current = arena
        .slot_of(tabs.tablist)
        .and_then(|slot| arena.cover(slot));
    let room = match current {
        Some(HostCover::Room(asked)) => {
            let laid = kernel.node(tabs.tablist).map_or(0.0, |n| n.frame.height);
            if (laid - asked).abs() >= 0.5 {
                return Some(asked);
            }
            asked
        }
        _ => 0.0,
    };
    let bar_top = viewport_height - below;
    let needed = (room + end - bar_top).clamp(0.0, below);
    if needed >= EPS {
        if matches!(current, Some(HostCover::Room(_))) && (needed - room).abs() < EPS {
            return Some(room);
        }
        return Some(needed);
    }
    if matches!(current, Some(HostCover::Room(_))) {
        let list = kernel.node(tabs.tablist)?;
        let removable = removable_tablist_spacing(kernel, &list);
        if removable > 0.0 && end + room + removable >= bar_top + EPS {
            return Some(0.0);
        }
    }
    None
}

/// The nodes that cover `node` but for `kept`, which stay in the page: the
/// node itself, or, where it holds any of them, every part of it that
/// holds none.
fn covered(kernel: &Kernel, node: ViewId, kept: &[ViewId]) -> Vec<ViewId> {
    if !kept.iter().any(|k| within(kernel, *k, node)) {
        return vec![node];
    }
    fn walk(kernel: &Kernel, node: ViewId, kept: &[ViewId], out: &mut Vec<ViewId>) {
        for child in kernel.node(node).map(|n| n.children()).unwrap_or_default() {
            if kept.contains(&child) {
                continue;
            }
            match kept.iter().any(|k| within(kernel, *k, child)) {
                true => walk(kernel, child, kept, out),
                false => out.push(child),
            }
        }
    }
    let mut out = Vec::new();
    walk(kernel, node, kept, &mut out);
    out
}

impl<D: DataSource> Host<D> {
    /// What the shell's bars are made from, as of the last commit.
    pub fn bars(&self) -> &crate::navigation::Projection {
        &self.navigation.bars
    }

    /// Hidden and inert, as [`Host::route_visibility`] has them, but for what
    /// a shell's bar stands for: a node of a header the bar replaces is
    /// out of the page, and still its route's own to press.
    pub(crate) fn authored_visibility(&self, id: ViewId) -> (bool, bool) {
        self.navigation
            .visibility_of(self.runner.kernel(), id, false)
    }

    pub(crate) fn navigation_root_active(&self, id: ViewId) -> bool {
        self.navigation.root_active(self.runner.kernel(), id)
    }

    /// The room a shell's bars take of a route (the top bar from its top
    /// edge, the navigation bar from its bottom, and the system's bar under
    /// a sheet's foot; points), or `None` for a shell with no bars. The tree
    /// is projected again and, where what the bars cover changed, laid out:
    /// whether it was.
    pub fn set_bar_room(&mut self, room: Option<(f32, f32, f32)>) -> Result<bool, String> {
        let above = room.map_or(0.0, |r| r.0);
        let sheet_above = if self.navigation.bars.sheet_above != (0.0, 0.0) {
            self.navigation.bars.sheet_above
        } else {
            (above, above)
        };
        self.set_bar_rooms(room, above, sheet_above)
    }

    /// Like [`Host::set_bar_room`], with a separate top room for routes whose
    /// header projects a supporting subtitle (LLP 1115.001 D11) and status-free
    /// heights for modal sheet route headers (LLP 1156.008.001 B5).
    pub fn set_bar_rooms(
        &mut self,
        room: Option<(f32, f32, f32)>,
        subtitled_above: f32,
        sheet_above: (f32, f32),
    ) -> Result<bool, String> {
        let subtitled_above = if room.is_some() { subtitled_above } else { 0.0 };
        let sheet_above = if room.is_some() {
            sheet_above
        } else {
            (0.0, 0.0)
        };
        if self.navigation.bars.room == room
            && self.navigation.bars.subtitled_above == subtitled_above
            && self.navigation.bars.sheet_above == sheet_above
        {
            return Ok(false);
        }
        self.navigation.bars.room = room;
        self.navigation.bars.subtitled_above = subtitled_above;
        self.navigation.bars.sheet_above = sheet_above;
        if room.is_none() {
            self.navigation.bars.sheet_top_insets.clear();
        }
        self.safe_area.owner_snapshot = None;
        match self.project_bars() {
            true => self.layout().map(|_| true),
            false => Ok(false),
        }
    }

    /// Update each open modal sheet's top status-bar overlap for
    /// `navigationFullSizeContent="true"` (LLP 1115.001 D10) and re-project
    /// bars when any sheet's overlap changed; whether a layout is owed, which
    /// the stage makes with the sheets' blocks.
    pub(crate) fn set_sheet_top_insets(
        &mut self,
        insets: BTreeMap<exact_kernel::NodeKey, f32>,
    ) -> bool {
        if self.navigation.bars.sheet_top_insets == insets {
            return false;
        }
        self.navigation.bars.sheet_top_insets = insets;
        self.safe_area.owner_snapshot = None;
        // The stage lays out once with the sheets' blocks (`place_sheets`)
        self.project_bars()
    }

    /// The host places status items from now on (LLP 1133.025 D4): each
    /// `-exact-menu="status"` button takes no room in the page and is
    /// neither painted nor hit, as the Mac hides the button its status item
    /// stands for.
    pub fn place_status_items(&mut self) -> Result<(), String> {
        self.navigation.status_items = true;
        match self.project_bars() {
            true => self.layout().map(|_| ()),
            false => Ok(()),
        }
    }

    pub(crate) fn show_authored_popovers(&mut self, ids: Vec<ViewId>) -> Result<(), String> {
        self.navigation.shown_popovers = ids;
        self.project_bars();
        self.layout().map(|_| ())
    }

    /// Read the navigation root's bars from the tree as it now stands and
    /// tell the kernel what they cover; whether that changed (a layout is
    /// then owed, which a commit's own follows with). When called from a
    /// commit's navigation projection that will lay out
    /// (`from_commit`), applies stable non-full-size, non-fitted sheet route
    /// band changes matching the settled owner snapshot before the commit lays
    /// out so toggles such as `navigationGrabber` settle in one layout pass.
    pub(crate) fn project_bars(&mut self) -> bool {
        let from_commit = std::mem::take(&mut self.navigation.bars.from_commit);
        let kernel = self.runner.kernel();
        let room = self.navigation.bars.room;
        let root = room
            .filter(|_| kernel.has_prop(PropId::NavigationBack))
            .and_then(|_| {
                kernel
                    .preorder_where(&self.runner.roots(), |_, props| {
                        props.str(PropId::NavigationBack).is_some()
                    })
                    .into_iter()
                    .next()
            });
        let mut wanted: BTreeMap<ViewId, HostCover> = BTreeMap::new();
        // Where a shell shows the top layer in windows of its own (D10), a
        // popover is never the page's: it takes no room there, as the web
        // gives a closed one none. In the page's flow it took its rows'
        // height, which Shelf's row menu took of the list above it.
        if self.navigation.top_layer && kernel.has_prop(PropId::Popover) {
            let popovers = kernel.preorder_where(&self.runner.roots(), |_, props| {
                props.str(PropId::Popover).is_some()
            });
            // A closed one that holds a shown one (the menu a shell shows in
            // its own window, with a tooltip written in it) keeps its box,
            // out of flow and never drawn, for the shown one to lie in.
            let shown = &self.navigation.shown_popovers;
            let holders: BTreeSet<ViewId> = (shown.iter())
                .flat_map(|id| std::iter::successors(Some(*id), |id| kernel.node(*id)?.parent))
                .collect();
            wanted.extend(
                popovers
                    .into_iter()
                    .filter(|id| !holders.contains(id))
                    .map(|id| (id, HostCover::Whole)),
            );
        }
        if self.navigation.status_items {
            let placed = exact_runner::desktop::buttons(&self.runner, "status");
            wanted.extend(placed.into_iter().map(|id| (id, HostCover::Whole)));
        }
        let (mut routes, mut tabs, mut stacks) = (Vec::new(), None, Vec::new());
        let (mut bands, mut chrome, mut sheet_modals) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        let (mut kept_tablist, mut tracked_tablist) = (None, None);
        if let (Some(root), Some((above, below, foot))) = (root, room) {
            let back = kernel
                .node(root)
                .and_then(|n| n.props.str(PropId::NavigationBack))
                .filter(|name| !name.is_empty());
            let pressed = |id: ViewId| self.runner.handlers_of(id).contains(&EventKind::Press);
            let (found, all) = crate::navigation::stacks(kernel, root);
            let authored_tablist = found.as_ref().and_then(|tabs| {
                kernel.node(tabs.tablist).and_then(|n| {
                    (n.style.appearance == Appearance::None
                        && n.style.written.has(StyleId::Appearance)
                        && n.style.display != Display::None)
                        .then_some(tabs.tablist)
                })
            });
            let platform_tabs = found.filter(|tabs| {
                kernel.node(tabs.tablist).is_some_and(|n| {
                    !(n.style.appearance == Appearance::None
                        && n.style.written.has(StyleId::Appearance))
                })
            });
            // A sidebar footer has no destination in a bottom bar, including when the bar is hidden.
            if let Some(footer) = platform_tabs
                .as_ref()
                .and_then(|tabs| tabs.footer.filter(|_| tabs.allows_sidebar(kernel, root)))
            {
                wanted.insert(footer, HostCover::Whole);
            }
            let found = platform_tabs.filter(|tabs| {
                kernel
                    .node(tabs.tablist)
                    .is_some_and(|n| n.style.display != Display::None)
            });
            let below = if found.is_some() { below } else { 0.0 };
            let (width, height) = self.viewport();
            if let Some(tabs) = &found {
                if let Some(room) = bar_room(kernel, tabs, below, height) {
                    wanted.insert(tabs.tablist, HostCover::Room(room));
                } else {
                    // A tablist may hold the root's panels: those, and their routes,
                    // stay in the page.
                    for id in covered(kernel, tabs.tablist, &tabs.panels) {
                        wanted.insert(id, HostCover::Whole);
                    }
                }
            }
            let env = kernel.arena().env();
            let safe = self
                .navigation
                .bars
                .window_safe
                .unwrap_or([env.top, env.right, env.bottom, env.left]);
            let (sheet_margin, _) = crate::presenter::sheet_span(width);
            let sides = |x: f32, end: f32| {
                (
                    (safe[3] - x.max(0.)).max(0.),
                    (safe[1] - (width - end).max(0.)).max(0.),
                )
            };
            let vertical = |y: f32, end: f32| {
                (
                    (safe[0] - y.max(0.)).max(0.),
                    (safe[2] - (height - end).max(0.)).max(0.),
                )
            };
            // Under `viewport-fit="auto"` with a navigation root covering the
            // whole window, clear an authored custom tablist (`appearance="none"`)
            // of the window's unsafe edges it reaches, as iOS does (LLP 1123 D1).
            if self.navigation.bars.whole_auto {
                if let Some(tablist) =
                    authored_tablist.filter(|id| !all.iter().any(|stack| stack.contains(id)))
                {
                    if let Some(n) = kernel.node(tablist) {
                        tracked_tablist = Some((tablist, n.frame));
                        if n.frame.width > 0.0 && n.frame.height > 0.0 {
                            let (x, y) = (n.frame.x, n.frame.y);
                            let (left, right) = sides(x, x + n.frame.width);
                            let (top, bottom) = vertical(y, y + n.frame.height);
                            let cover = [top, right, bottom, left];
                            if cover != [0.0; 4] {
                                wanted.insert(tablist, HostCover::Edges(cover));
                                kept_tablist = Some(tablist);
                            }
                        }
                    }
                }
            }
            for stack in &all {
                let kinds: Vec<Presented> = (stack.iter())
                    .map(|r| {
                        kernel
                            .node(*r)
                            .map_or(Presented::Pushed, |n| Presented::of(&n))
                    })
                    .collect();
                for (index, route) in stack.iter().enumerate() {
                    let Some(node) = kernel.node(*route) else {
                        continue;
                    };
                    if let Some(sheet) = sheet_of(&kinds, index) {
                        let modal = kernel.node(stack[sheet]).expect("a live sheet route");
                        let pushed = index > sheet;
                        let shape = kernel.header_shape(*route, back, pushed, &pressed);
                        let asked_none = node.props.str(PropId::NavigationBar) == Some("none");
                        let shows =
                            Bar::of(asked_none, shape.is_some(), pushed, false) == Bar::Header;
                        let mut bar_top = 0.0;
                        if let Some(shape) = shape.filter(|_| shows) {
                            let subtitle = kernel.header_subtitle(&shape);
                            bar_top = if subtitle.is_some() {
                                self.navigation.bars.sheet_above.1
                            } else {
                                self.navigation.bars.sheet_above.0
                            };
                            for id in lifted(kernel, &shape) {
                                wanted.insert(id, HostCover::Whole);
                            }
                            routes.push(RouteBar {
                                route: *route,
                                pushed,
                                shape,
                                subtitle,
                                sheet: true,
                            });
                        }
                        let top_inset = self
                            .navigation
                            .bars
                            .sheet_top_insets
                            .get(&modal.key)
                            .copied()
                            .unwrap_or(0.0);
                        let cover = [
                            top_inset + crate::presenter::sheet_handle(&modal) + bar_top,
                            (safe[1] - sheet_margin).max(0.0),
                            foot,
                            (safe[3] - sheet_margin).max(0.0),
                        ];
                        bands.insert(*route, cover);
                        let fitted = crate::presenter::sheet_detent(&modal)
                            .is_some_and(|d| d.split_whitespace().any(|w| w == "fit-content"));
                        sheet_modals.insert(
                            *route,
                            crate::navigation::SheetModal {
                                modal: modal.key,
                                full_size: crate::presenter::sheet_full_size(&modal),
                                fitted,
                            },
                        );
                        continue;
                    }
                    // A presented route starts a stack of its own (LLP
                    // 1035.001 D4): it is not pushed, and its Back control
                    // is an item of its bar.
                    let presented = node.props.presentation().is_some();
                    let pushed = index > 0 && !presented;
                    let shape = kernel.header_shape(*route, back, pushed, &pressed);
                    let asked_none = node.props.str(PropId::NavigationBar) == Some("none");
                    // Android's Back is the system's, not a bar's button: a
                    // pushed route with no header of the bar's has no bar.
                    let shows = Bar::of(asked_none, shape.is_some(), pushed, false) == Bar::Header;
                    let mut top = 0.0;
                    if let Some(shape) = shape.filter(|_| shows) {
                        let subtitle = kernel.header_subtitle(&shape);
                        top = if subtitle.is_some() {
                            self.navigation.bars.subtitled_above
                        } else {
                            above
                        };
                        for id in lifted(kernel, &shape) {
                            wanted.insert(id, HostCover::Whole);
                        }
                        routes.push(RouteBar {
                            route: *route,
                            pushed,
                            shape,
                            subtitle,
                            sheet: false,
                        });
                    }
                    // Each route's update carries the band its bars take (LLP 1123 D2, D3).
                    let band = [top.max(safe[0]), safe[1], below.max(safe[2]), safe[3]];
                    bands.insert(*route, band);
                    chrome.insert(*route, [top, 0.0, below, 0.0]);
                }
            }
            stacks = all;
            tabs = found;
        }
        // A split reserves the detail column on the list route's right. Apply both
        // claims together so changing a cutout cannot replace the column's cover.
        for (key, (id, split)) in &self.navigation.split.covers {
            if kernel.node_by_key(*key).is_none() {
                continue;
            }
            let cover = match (wanted.get(id), split) {
                (Some(HostCover::Edges(a)), HostCover::Edges(b)) => {
                    HostCover::Edges(std::array::from_fn(|i| a[i].max(b[i])))
                }
                (Some(cover), _) if cover.hides_content() => *cover,
                _ => *split,
            };
            wanted.insert(*id, cover);
        }
        // Each route's update carries the band its bars take, which its content root clears
        // (LLP 1123 D2, D3): no cover pads an owner, while what a bar or the shell takes whole and non-owner
        // page chrome (an authored custom tablist under `viewport-fit="auto"`, D1) keep theirs.
        wanted.retain(|id, cover| cover.hides_content() || Some(*id) == kept_tablist);
        let bars = &mut self.navigation.bars;
        let band_changed = bars.bands != bands || bars.chrome != chrome;
        bars.routes = routes;
        bars.bands = bands;
        bars.sheet_modals = sheet_modals;
        bars.authored_tablist = tracked_tablist;
        (bars.root, bars.tabs, bars.stacks, bars.chrome) = (root, tabs, stacks, chrome);
        let before = std::mem::replace(&mut bars.covers, wanted);
        self.navigation.lifted = (self.navigation.bars.covers.iter())
            .filter(|(_, cover)| cover.hides_content())
            .map(|(id, _)| *id)
            .collect();
        // Against what the kernel holds, not what it was last told: a node
        // that went took its cover with it, and its id may be another's now.
        let mut changed = false;
        let cur_rooms = (
            self.navigation.bars.room,
            self.navigation.bars.subtitled_above,
            self.navigation.bars.sheet_above,
        );
        let env = self.runner.kernel().arena().env();
        let cur_env_safe = [env.top, env.right, env.bottom, env.left];
        if from_commit
            && self.navigation.bars.presents
            && self.safe_area.owner_snapshot.as_ref().is_some_and(|snap| {
                snap.rooms == cur_rooms
                    && snap.tabs_shown == self.navigation.bars.tabs.is_some()
                    && snap.window_safe == self.navigation.bars.window_safe
                    && snap.env_safe == cur_env_safe
                    && snap.viewport == self.viewport
            })
        {
            let bar_shape = |list: &[RouteBar], id: ViewId| {
                list.iter()
                    .find(|r| r.route == id)
                    .map(|r| r.subtitle.is_some())
            };
            let split = self.navigation.split.active.as_ref();
            let snap = self.safe_area.owner_snapshot.as_ref().unwrap();
            let updates: Vec<(
                ViewId,
                exact_kernel::NodeKey,
                exact_kernel::OwnerUpdate,
                [f32; 4],
            )> = self
                .navigation
                .bars
                .bands
                .iter()
                .filter_map(|(&id, &band)| {
                    let sheet = self.navigation.bars.sheet_modals.get(&id).copied()?;
                    if sheet.full_size || sheet.fitted {
                        return None;
                    }
                    if self
                        .navigation
                        .bars
                        .sheet_top_insets
                        .get(&sheet.modal)
                        .copied()
                        .unwrap_or(0.0)
                        != 0.0
                    {
                        return None;
                    }
                    if split.is_some_and(|s| s.column(id).is_some()) {
                        return None;
                    }
                    let kernel = self.runner.kernel();
                    kernel.host_block(id)?;
                    let key = kernel.node(id)?.key;
                    let settled = snap.routes.get(&key)?;
                    if settled.band == band
                        || settled.sheet != Some(sheet)
                        || settled.bar_shape != bar_shape(&self.navigation.bars.routes, id)
                    {
                        return None;
                    }
                    let mut next = settled.update.clone();
                    next.band = Some(band);
                    Some((id, key, next, band))
                })
                .collect();
            let kernel = self.runner.kernel_mut();
            for (id, key, next, band) in updates {
                if let Ok(owed) = kernel.update_owner(id, next.clone()) {
                    changed |= owed;
                    if let Some(settled) = self
                        .safe_area
                        .owner_snapshot
                        .as_mut()
                        .and_then(|s| s.routes.get_mut(&key))
                    {
                        settled.update = next;
                        settled.band = band;
                    }
                }
            }
        }
        let kernel = self.runner.kernel_mut();
        let held = |kernel: &Kernel, id: ViewId| {
            let arena = kernel.arena();
            arena.slot_of(id).and_then(|slot| arena.cover(slot))
        };
        for id in before.keys() {
            if !self.navigation.bars.covers.contains_key(id) && held(kernel, *id).is_some() {
                changed |= kernel.set_host_cover(*id, None).is_ok();
            }
        }
        for (id, cover) in &self.navigation.bars.covers {
            if held(kernel, *id) != Some(*cover) {
                match kernel.set_host_cover(*id, Some(*cover)) {
                    Ok(()) => changed = true,
                    Err(e) => eprintln!("exact: bars: {e:?}"),
                }
            }
        }
        changed || band_changed
    }
}
