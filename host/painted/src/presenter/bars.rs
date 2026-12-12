//! Structure as the platform's bars (LLP 1115.001 D11): where a shell has
//! bars, a route's `header` is Material 3's top app bar and the navigation
//! root's `tablist` its navigation bar. What counts as either is the
//! kernel's rule (`exact_kernel::bars`), which the iOS host reads too; the
//! host takes what a bar stands for out of the page (`crate::bars`); and
//! what each bar looks like is Material's (`bars/look.rs`), never UIKit's.
//!
//! **Who has them.** A shell that shows bars says so
//! ([`Presenter::serve_bars`]: the Canvas host's reader, as it boots).
//! With no such shell (desktop Linux, a headless run, the agent) nothing
//! here runs: the header and the tablist are laid out and painted in the
//! page as written, as they always were.
//!
//! **Where they are.** Not in the page. The top bar is at the window's top
//! under the status bar, whose area is the bar's own colour; the navigation
//! bar is at the window's bottom over the gesture bar, likewise. Each is a
//! picture of its own that the shell shows in a view of its own over the
//! page, as it shows the top layer's surfaces (`top.rs`), so a keyboard
//! that ends the page's viewport does not move the navigation bar: it
//! covers it, as it covers a Material app's. The page's routes are inset by
//! the room the bars take of them ([`Presenter::fit_bars`]), which is none
//! for a navigation bar a keyboard covers.
//!
//! **What crosses.** Out, with each stream and not on the channel, so that
//! a bar and the page under it change in one frame
//! ([`Presenter::reader_bars`]): each bar's frame in the window and its
//! picture, when either is not what the shell was last told. In, one call
//! ([`Presenter::bar_tool`]): a touch in a bar at its own points.
//!
//! **What a touch does.** The Up arrow goes Back, in Back's order (D6,
//! [`Presenter::system_back`]). A header's button is pressed as a touch in
//! the page would press it, a popover's invoker included. A destination is
//! pressed too; one tapped again while it is selected and its stack is at
//! its root scrolls that route's content to its top, as iOS does (LLP
//! 1115.000 D11.3).
use super::top::shape;
use super::top::SurfacePainter;
use super::*;
use crate::paint::look::over;

mod badge;
mod hover;
pub(super) mod look;
mod sheet;
use crate::paint::ripple::Ripple;
pub use look::{Badge, BadgePicture, Bottom, Button, Tab, Target, Top, What};
use look::{BarColors, BarInk, Inputs, Layout, Lit, TitleOpacity};

/// The top app bar, as the shell names it.
pub const TOP: i32 = 1;
/// The navigation bar.
pub const BOTTOM: i32 = 2;
/// The active modal sheet's projected top app bar (LLP 1156.008.001 B5).
pub const SHEET_TOP: i32 = 3;

/// A bar as it shows: what it says, how it was measured, and its frame in
/// the window (x, y, width, height; points).
struct Shown<P> {
    plan: P,
    layout: Layout,
    frame: [f32; 4],
}

/// What a bar's picture was made from besides what it says: when none of
/// it changed, a bar that says the same is the same.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    /// The top bar's scheme and the bottom bar's: each its node's.
    dark: [bool; 2],
    contrast: bool,
    font_scale: f32,
    window: (f32, f32),
    edges: [f32; 4],
    /// The colours a bar is drawn in, light and dark, which a new palette
    /// changes.
    colors: [[[u8; 4]; 9]; 2],
    /// Whether `-exact-secondary-label` is unset (light, dark), since moving
    /// between unset fallback and an explicit override with identical RGBA
    /// changes `subtitle_ink_on`'s Material baseline fallback.
    secondary_unset: [bool; 2],
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SheetKey {
    route: ViewId,
    epoch: u64,
    width_bits: u32,
    scrolled: bool,
    scroller: Option<ViewId>,
    dark: bool,
    backdrop: [u8; 4],
    roles_gen: u64,
    contrast: bool,
}

/// A bar's picture and its frame in the window.
pub(super) type BarPicture = (std::rc::Rc<crate::paint::tape::Tape>, crate::paint::Rect4);

type SheetBarAccess = (
    Top,
    [f32; 4],
    Vec<Target>,
    Vec<(ViewId, Rect4)>,
    TitleOpacity,
);

/// What the presenter keeps of its shell's bars.
#[derive(Default)]
pub(super) struct State {
    /// The shell's painter: `Some` on a host whose shell shows bars.
    painter: Option<Box<dyn SurfacePainter>>,
    /// The kernel epoch the bars were last read at, whether the content
    /// had then scrolled, and what else they were measured for.
    read: Option<(u64, bool)>,
    /// Decoded picture identities (`Arc::as_ptr`) for active top-bar badge
    /// pictures, so an avatar finishing decode repaints the top bar in place.
    pictures: Vec<(ViewId, usize)>,
    /// Role table generation last read by `sync_bars`, outside `Seen` so an
    /// unused role edit re-reads plans without forcing a repaint or dropping holds.
    roles_gen: u64,
    seed: Option<([u8; 3], f32)>,
    seen: Option<Seen>,
    authored: [BarColors; 2],
    device_inks: look::ink::DeviceInks,
    ink_changed: [bool; 3],
    /// The scroller the top bar's "on scroll" colour follows.
    scroller: Option<ViewId>,
    top: Option<Shown<Top>>,
    title_opacity: TitleOpacity,
    bottom: Option<Shown<Bottom>>,
    /// The top open modal sheet's projected bar, in window coordinates.
    sheet_top: Option<(ViewId, Shown<Top>)>,
    sheet_key: Option<SheetKey>,
    /// The target a finger holds: the bar, and its place among the targets.
    pressed: Option<(i32, usize)>,
    /// The ripple of the last target a finger held (LLP 1115.001 D9), and
    /// the clock the shell was last told it at.
    ripple: Option<(i32, usize, Ripple)>,
    rippled: Option<f64>,
    /// The target a TV remote's focus is on, lit as a held one is (LLP
    /// 1115.001.003 D4): the bar, and its place among the targets.
    focused: Option<(i32, usize)>,
    /// The target a mouse or pen hovers in a bar's pane.
    hovered: Option<(i32, usize)>,
    /// Moved on whenever a bar's picture or frame changes.
    revision: u32,
    /// The revision the shell was last told, whether the bars were the
    /// stage's (`stage.rs`), and whether the content had scrolled.
    told: Option<(u32, bool, bool)>,
}

impl State {
    /// A replacement invalidates node references held by the old bars.
    pub(super) fn replaced(&mut self) {
        self.read = None;
        self.roles_gen = 0;
        self.pictures.clear();
        self.scroller = None;
        self.title_opacity = TitleOpacity::OPAQUE;
        self.sheet_top = None;
        self.sheet_key = None;
        self.pressed = None;
        self.focused = None;
        self.hovered = None;
        self.ripple = None;
    }

    /// A per-view scheme change happens outside the kernel epoch.
    pub(super) fn invalidate_scheme(&mut self) {
        self.read = None;
        self.sheet_key = None;
    }
}

/// A bar for a driver and a test: what it is and what can be touched.
pub struct Bar<'a> {
    /// Its frame in the window: x, y, width, height, points.
    pub frame: [f32; 4],
    /// What can be touched, each box in the bar's own points.
    pub targets: &'a [Target],
    /// Each text it shows, by the node it stands for, with its box in the
    /// bar's own points.
    pub texts: Vec<(ViewId, Rect4)>,
}

/// Whether a node scrolls up and down by its own saying: its `overflow-y`,
/// or, with none written, its kind (a `scroll`, a `list`). A sideways
/// scroller, whose other axis only follows it, is not one.
fn scrolls_down(node: &exact_kernel::NodeRef<'_>) -> bool {
    match node.style.mask.has(exact_kernel::StyleId::OverflowY) {
        true => matches!(node.style.overflow_y, Overflow::Scroll | Overflow::Auto),
        false => node.node_type.scrolls_by_default(),
    }
}

/// A disabled header, tablist or other ancestor disables a projected item
/// as it disables the item's press in the page.
fn disabled_above(kernel: &exact_kernel::Kernel, node: &exact_kernel::NodeRef<'_>) -> bool {
    std::iter::successors(node.parent.and_then(|id| kernel.node(id)), |n| {
        n.parent.and_then(|id| kernel.node(id))
    })
    .any(|n| n.props.bool(PropId::Disabled) == Some(true))
}

impl<D: DataSource> Presenter<D> {
    /// A shell shows this presenter's bars from now on, drawn through
    /// `painter` (LLP 1115.001 D11): a route's header and the root's
    /// tablist leave the page for them. A host with no such shell keeps
    /// painting both in the page.
    pub fn serve_bars(&mut self, painter: Box<dyn SurfacePainter>) -> Option<String> {
        self.bars.painter = Some(painter);
        self.host.navigation.bars.presents = true;
        if self.window().is_some() {
            self.fit_window()
        } else {
            self.fit_bars()
        }
    }

    /// Whether a shell shows bars.
    pub fn has_bars(&self) -> bool {
        self.bars.painter.is_some()
    }

    /// The shell was made again: it is told its bars anew.
    pub(super) fn bars_reset(&mut self) {
        self.bars.told = None;
    }

    /// The window, the system's bars at its top and bottom, and its safe
    /// sides (left, right), with the page's frame in it; a host whose shell
    /// told no window has the viewport and no insets.
    fn bar_window(&self) -> ((f32, f32), [f32; 4], [f32; 4]) {
        let frame = self.chrome().frame;
        match self.window() {
            Some(w) => {
                // A TV's overscan margin too, as the page's (LLP 1115.001.003 D7).
                let overscan = self.tv_margin(w.size);
                let safe: [f32; 4] =
                    std::array::from_fn(|i| w.bars[i].max(w.cutout[i]).max(overscan[i]));
                (w.size, safe, frame)
            }
            None => (self.viewport, [0.0; 4], frame),
        }
    }

    fn bar_font_scale(&self) -> f32 {
        let scale = self.text_scale;
        if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        }
    }

    /// Tell the host the room the bars take of a route, as the window, the
    /// page's place in it and the keyboard now have it: the top bar's 64
    /// under the status bar, less what of that is outside the page; the
    /// navigation bar's height over the gesture bar, less what of it is
    /// under the page's end (all of it, where a keyboard ended the page
    /// above the bar). The tree is laid out again where that changed.
    pub(super) fn fit_bars(&mut self) -> Option<String> {
        self.bars.painter.as_ref()?;
        let (window, safe, frame) = self.bar_window();
        let scale = self.bar_font_scale();
        let sheet = (
            look::top_content_height(scale, false),
            look::top_content_height(scale, true),
        );
        let rooms = Some((
            (safe[0] + sheet.0 - frame[1]).max(0.0),
            (frame[1] + frame[3] - (window.1 - safe[2] - look::nav_height(scale))).max(0.0),
            (frame[1] + frame[3] - (window.1 - safe[2])).max(0.0),
        ));
        let (subtitled, rooms_before) =
            ((safe[0] + sheet.1 - frame[1]).max(0.0), self.owner_rooms());
        match self.host.set_bar_rooms(rooms, subtitled, sheet) {
            Ok(true) => self.after_commit(),
            Ok(false) => self.sync_owners_if_rooms_moved(rooms_before),
            Err(e) => Some(e),
        }
    }

    /// The route whose bar shows: the one of the root's that is neither
    /// hidden nor inert, or, under a sheet, the page the sheet covers, whose
    /// bar is drawn under the scrim.
    pub(super) fn bar_route(&self) -> Option<ViewId> {
        let bars = self.host.bars();
        let live = |id: &ViewId| self.host.route_visibility(*id) == (false, false);
        let route = bars.stacks.iter().flatten().copied().find(live);
        if !self.sheet_open() {
            return route;
        }
        let stack = bars
            .stacks
            .iter()
            .find(|s| route.is_some_and(|r| s.contains(&r)))?;
        let barred = |id: &ViewId| bars.routes.iter().any(|r| !r.sheet && r.route == *id);
        (stack.iter().copied())
            .filter(|id| !self.host.route_visibility(*id).0)
            .find(barred)
    }

    fn bar_header(&self) -> Option<&crate::navigation::RouteBar> {
        let route = self.bar_route()?;
        self.host
            .bars()
            .routes
            .iter()
            .find(|r| !r.sheet && r.route == route)
    }

    fn sheet_route_header(&self, route: ViewId) -> Option<&crate::navigation::RouteBar> {
        self.host
            .bars()
            .routes
            .iter()
            .find(|r| r.sheet && r.route == route)
    }

    fn bar_nodes(&self) -> [Option<ViewId>; 2] {
        [
            self.bar_header().map(|r| r.shape.header),
            self.host.bars().tabs.as_ref().map(|t| t.tablist),
        ]
    }

    fn bar_colors(&self, id: Option<ViewId>, dark: bool) -> BarColors {
        self.bar_colors_over(id, dark, || self.window_background())
    }

    fn bar_colors_over(
        &self,
        id: Option<ViewId>,
        dark: bool,
        backdrop: impl FnOnce() -> [u8; 4],
    ) -> BarColors {
        let kernel = self.host.kernel();
        let Some(node) = id.and_then(|id| kernel.node(id)) else {
            return BarColors::default();
        };
        use exact_kernel::StyleId;
        let has = |style: StyleId| node.style.written.has(style) && node.style.mask.has(style);
        let (paint, authored_ink) = {
            let _accent = crate::paint::tree_accent_scope(kernel, &node);
            let paint = has(StyleId::BackgroundColor).then(|| {
                crate::paint::rgba(
                    node.style
                        .background_color
                        .unwrap_or_else(|| node.text_color())
                        .resolve(dark),
                )
            });
            let authored_ink = has(StyleId::TextColor)
                .then(|| crate::paint::rgba(node.text_color().resolve(dark)));
            (paint, authored_ink)
        };
        let container = paint.map(|paint| {
            let ground = if paint[3] == 255 {
                paint
            } else {
                over(paint, backdrop())
            };
            look::BarFill { paint, ground }
        });
        let ink = authored_ink.map(BarInk::Authored).or_else(|| {
            container.map(|fill| BarInk::Derived(crate::paint::look::ink_on(fill.ground)))
        });
        BarColors {
            container,
            ink,
            seed: None,
        }
    }

    pub(super) fn bar_icon_appearance(&self) -> [Option<bool>; 2] {
        let [top, bottom] = self.bar_nodes();
        // A sheet covers the navigation band with its own foot.
        [top, bottom.filter(|_| !self.sheet_open())].map(|id| {
            let id = id?;
            let colors = self.bar_colors(Some(id), self.dark_at(id));
            let ink = colors.ink?.color();
            let light = crate::paint::look::ink_on(ink)[0] == 0;
            // Preserve a legible midtone when Android can draw only white or black.
            if let Some(fill) = colors.container.map(|f| f.paint).filter(|c| c[3] == 255) {
                let ground = crate::paint::look::luminance(fill) + 0.05;
                let foreground = crate::paint::look::luminance(ink) + 0.05;
                let ratio = foreground.max(ground) / foreground.min(ground);
                let binary_ratio = if light { 1.05 / ground } else { ground / 0.05 };
                if binary_ratio < 3.0 && ratio >= 3.0 {
                    return Some(!light);
                }
            }
            Some(light)
        })
    }

    /// A route's content scroller (LLP 1115.000 D11.1, the iOS host's
    /// `contentScroller`): the one its `navigationScroll` names, else the
    /// shallowest node under it that scrolls up and down, in tree order at
    /// each depth, eight levels down at most.
    fn content_scroller(&self, route: ViewId) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let vertical = |id: ViewId| kernel.node(id).is_some_and(|n| scrolls_down(&n));
        let named = kernel
            .node(route)?
            .props
            .str(PropId::NavigationScroll)
            .filter(|name| !name.is_empty());
        if let Some(name) = named {
            return (kernel.find_by_id(name).into_iter())
                .filter_map(|key| kernel.node_by_key(key))
                .map(|n| n.id)
                .find(|id| vertical(*id) && self.is_inside(*id, route));
        }
        // A screen's scroller is near its top: a level wider than a
        // screen's own boxes (a list's rows) holds none worth the walk.
        let mut level = vec![route];
        for _ in 0..8 {
            if let Some(hit) = level.iter().copied().find(|id| vertical(*id)) {
                return Some(hit);
            }
            level = (level.iter())
                .filter_map(|id| kernel.node(*id))
                .filter(|n| n.style.display != exact_kernel::Display::None)
                .flat_map(|n| n.children())
                .collect();
            if level.is_empty() || level.len() > 256 {
                break;
            }
        }
        None
    }

    /// Whether the content has scrolled under the top bar: its route's
    /// scroller is off its top, or, with none, the page itself is.
    fn bar_scrolled(&self) -> bool {
        match self.bars.scroller {
            Some(id) => self.scroll.get(&id).is_some_and(|at| at.1 > 0.5),
            None => self.page.1 > 0.5,
        }
    }

    fn reader_bar_scrolled(&self, staged: bool) -> bool {
        self.bars.top.is_some() && !staged && self.bar_scrolled()
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn bar_scroll_changed(&self) -> bool {
        let staged = self.stage_draws_bars();
        self.bars.painter.is_some()
            && (self.bars.told.map(|(_, _, scrolled)| scrolled)
                != Some(self.reader_bar_scrolled(staged))
                || (!staged && self.bars.title_opacity != self.current_top_title_opacity()))
    }

    fn route_title_opacity(&self, r: &crate::navigation::RouteBar) -> TitleOpacity {
        TitleOpacity::resolve(
            self.host.kernel(),
            r,
            |node, ancestor| self.is_inside(node, ancestor),
            |id| self.host.presented(id).opacity,
        )
    }

    pub(super) fn current_top_title_opacity(&self) -> TitleOpacity {
        self.bar_header()
            .map_or(TitleOpacity::OPAQUE, |r| self.route_title_opacity(r))
    }

    /// A header's button as the top bar shows it.
    fn bar_button(&self, id: ViewId, dark: bool) -> Option<Button> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let badge = Badge::read(kernel, id, |n| self.dark_at(n), &self.images.bitmaps);
        let row = shape::row(kernel, &node, false);
        // The colour its author wrote on it wins (LLP 1115: author >
        // platform); one it only inherits leaves Material's.
        let tint = self.authored_text_color(Some(id));
        let item_badge = if badge.is_none() {
            kernel
                .press_face(id)
                .and_then(|f| f.item_badge)
                .map(|b| look::ItemBadge {
                    text: b.text,
                    fill: crate::paint::rgba(b.background.resolve(dark)),
                    ink: b.foreground.map(|c| crate::paint::rgba(c.resolve(dark))),
                })
        } else {
            None
        };
        Some(Button {
            node: id,
            title: row.title,
            direction: row.direction,
            symbol: if badge.is_some() { None } else { row.symbol },
            symbol_direction: row.symbol_direction,
            badge,
            item_badge,
            // An inert button is no enabled item, as an inert tab is none,
            // and nor is one under a disabled header or box: a press on it
            // in the page reaches nothing (`press_enabled`).
            enabled: row.enabled
                && !self.host.authored_visibility(id).1
                && !disabled_above(kernel, &node),
            destructive: row.destructive,
            tint,
        })
    }

    /// Keep lifted top-bar badge pictures loading while their header is outside the page, and
    /// return their decoded bitmap identities so a load replaces the fallback face in place.
    fn sync_bar_badge_images(&mut self) -> Vec<(ViewId, usize)> {
        let side = (badge::BADGE_SIZE * self.brush.scale.max(1.0))
            .round()
            .max(1.0) as u32;
        let mut sizes = BTreeMap::new();
        let (_, _, sheets, crossing) = self.sheet_bar_slots();
        let k = self.host.kernel();
        let sheet_h = |key| {
            k.node_by_key(key)
                .and_then(|n| self.sheet_route_header(n.id))
        };
        let mut headers: Vec<_> = self.bar_header().into_iter().collect();
        headers.extend(
            sheets
                .into_iter()
                .map(|(_, s)| s)
                .chain(crossing)
                .filter_map(sheet_h),
        );
        for r in headers {
            for id in r.shape.leading.iter().chain(&r.shape.trailing) {
                let pic = if r.shape.items.contains(id) {
                    k.header_badge(*id)
                        .and_then(|b| b.picture)
                        .and_then(|p| k.node(p))
                } else {
                    None
                };
                if let Some(p) = pic {
                    sizes.insert(p.id, (side, crate::paint::object_fit_of(&p)));
                }
            }
        }
        if self.images.bar_sizes != sizes {
            (self.images.bar_sizes, self.images.settled) = (sizes, None);
            if let Some(error) = self.sync_images() {
                self.host.log(error);
            }
        }
        let bitmaps = &self.images.bitmaps;
        let ptr = |id| {
            bitmaps
                .get(id)
                .map_or(0, |b| std::sync::Arc::as_ptr(b) as usize)
        };
        self.images
            .bar_sizes
            .keys()
            .map(|id| (*id, ptr(id)))
            .collect()
    }

    /// The colour the author wrote directly on `id`, resolving roles and light-dark
    /// in that node's own scheme; inherited or cleared text colour leaves the bar's role intact.
    fn authored_text_color(&self, id: Option<ViewId>) -> Option<[u8; 4]> {
        let id = id?;
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        (node.style.written.has(exact_kernel::StyleId::TextColor)
            && node.style.mask.has(exact_kernel::StyleId::TextColor))
        .then(|| {
            let _accent = crate::paint::tree_accent_scope(kernel, &node);
            crate::paint::rgba(node.text_color().resolve(self.dark_at(id)))
        })
    }

    fn top_plan(&self, r: &crate::navigation::RouteBar) -> Top {
        let kernel = self.host.kernel();
        // A readout (`role="status"`, LLP 1075.003 §9.15) is no
        // button, and Material's top app bar has no item for it.
        let buttons = |ids: &[ViewId]| -> Vec<Button> {
            (ids.iter())
                .filter(|id| r.shape.items.contains(id))
                .filter_map(|id| self.bar_button(*id, self.dark_at(*id)))
                .collect()
        };
        let title = (r.shape.heading)
            .and_then(|heading| kernel.bar_text(heading))
            .unwrap_or_default();
        let subtitle_node = r.subtitle.filter(|_| !title.is_empty());
        let subtitle = subtitle_node
            .and_then(|id| kernel.bar_text(id))
            .unwrap_or_default();
        let subtitle_node = subtitle_node.filter(|_| !subtitle.is_empty());
        let subtitle_direction = subtitle_node
            .and_then(|id| kernel.node(id))
            .map_or(exact_kernel::Direction::Ltr, |node| {
                node.computed_row(exact_kernel::StyleId::Direction, |s| s.direction)
            });
        Top {
            route: r.route,
            heading: r.shape.heading,
            direction: kernel
                .node(r.shape.header)
                .unwrap()
                .computed_row(exact_kernel::StyleId::Direction, |s| s.direction),
            title,
            title_direction: r
                .shape
                .heading
                .and_then(|id| kernel.node(id))
                .map_or(exact_kernel::Direction::Ltr, |node| {
                    node.computed_row(exact_kernel::StyleId::Direction, |s| s.direction)
                }),
            title_color: self.authored_text_color(r.shape.heading),
            subtitle_node,
            subtitle,
            subtitle_direction,
            subtitle_color: self.authored_text_color(subtitle_node),
            up: r.pushed,
            leading: buttons(&r.shape.leading),
            trailing: buttons(&r.shape.trailing),
            scrolled: false,
        }
    }

    /// What the bars say now, from the host's projection: the top bar of
    /// the route that shows, less whether it has scrolled, and the
    /// navigation bar.
    fn read_bars(&self) -> (Option<Top>, Option<Bottom>) {
        let kernel = self.host.kernel();
        let bars = self.host.bars();
        let top = self.bar_header().map(|r| self.top_plan(r));
        let bottom = bars.tabs.as_ref().map(|tabs| Bottom {
            tablist: tabs.tablist,
            direction: kernel
                .node(tabs.tablist)
                .unwrap()
                .computed_row(exact_kernel::StyleId::Direction, |s| s.direction),
            tabs: (tabs.tabs.iter())
                .filter_map(|id| {
                    let node = kernel.node(*id)?;
                    let row = shape::row(kernel, &node, false);
                    Some(Tab {
                        node: *id,
                        label: row.title,
                        direction: row.direction,
                        symbol: row.symbol,
                        symbol_direction: row.symbol_direction,
                        selected: node.props.bool(PropId::AccessibilitySelected) == Some(true),
                        enabled: row.enabled
                            && !self.host.authored_visibility(*id).1
                            && !disabled_above(kernel, &node),
                        badge: kernel.press_face(*id).and_then(|face| face.badge),
                    })
                })
                .collect(),
        });
        (top, bottom)
    }

    /// Bring the bars up to date with the tree, the window, the device and
    /// how far the content has scrolled. Nothing is read or measured again
    /// while none of those changed.
    fn sync_bars(&mut self) {
        if self.bars.painter.is_none() {
            return;
        }
        let _roles = self.host.runner().bind_roles(); // The bars' look resolves them.
        let (window, safe, _) = self.bar_window();
        let font_scale = self.bar_font_scale();
        // Each bar is in the scheme of the node it shows (LLP 1034 §8).
        let nodes = self.bar_nodes();
        let dark = nodes.map(|id| id.map_or(self.dark(), |id| self.dark_at(id)));
        let seed = self.host.bars().root.and_then(|root| {
            let node = self.host.kernel().node(root)?;
            node.style
                .accent_color
                .filter(|_| node.style.written.has(exact_kernel::StyleId::AccentColor))
                .map(|c| {
                    let [r, g, b, _] = crate::paint::rgba(c.resolve(self.dark_at(root)));
                    ([r, g, b], self.colors.material_contrast)
                })
        });
        let authored = std::array::from_fn(|i| self.bar_colors(nodes[i], dark[i]));
        let seed_changed = self.bars.seed != seed;
        let epoch = self.host.kernel().epoch();
        if self.bars.read.map(|read| read.0) != Some(epoch) {
            // Only a route with a top bar has a scroller the bar follows.
            let route = self.bar_route();
            let barred = (self.host.bars().routes.iter()).any(|r| Some(r.route) == route);
            self.bars.scroller = route
                .filter(|_| barred)
                .and_then(|route| self.content_scroller(route));
        }
        use super::palette::{material, Material};
        use super::top::look::Role;
        let colors = [false, true].map(|dark| {
            let [a, b, c, d, e] = [
                Role::Surface,
                Role::SurfaceContainer,
                Role::OnSurface,
                Role::OnSurfaceVariant,
                Role::Primary,
            ]
            .map(|role| role.color(dark));
            // And those the navigation bar reads by Material's names.
            let [f, g, h, i] = [
                Material::OnSurfaceVariant,
                Material::SecondaryContainer,
                Material::Secondary,
                Material::OnSecondaryContainer,
            ]
            .map(|role| material(role, dark).unwrap_or_default());
            [a, b, c, d, e, f, g, h, i]
        });
        let seen = Seen {
            dark,
            contrast: crate::paint::look::contrast().is_some(),
            font_scale,
            window,
            edges: safe,
            colors,
            secondary_unset: [false, true].map(look::ink::secondary_label_unset),
        };
        let roles_gen = exact_kernel::style::roles::generation();
        let pictures = self.sync_bar_badge_images();
        let title_opacity = self.current_top_title_opacity();
        let title_opacity_changed = self.bars.title_opacity != title_opacity;
        self.bars.title_opacity = title_opacity;
        let read = (epoch, self.bar_scrolled());
        // The same look as before: a bar that says the same is not
        // measured again, so a commit elsewhere in the tree shapes no text.
        let same = self.bars.seen.as_ref() == Some(&seen);
        let same_geometry = self.bars.seen.as_ref().is_some_and(|prev| {
            prev.font_scale == seen.font_scale
                && prev.window == seen.window
                && prev.edges == seen.edges
        });
        let inks = std::mem::take(&mut self.bars.ink_changed);
        if same
            && self.bars.roles_gen == roles_gen
            && !inks.contains(&true)
            && !seed_changed
            && self.bars.authored == authored
            && self.bars.read == Some(read)
            && self.bars.pictures == pictures
        {
            if title_opacity_changed {
                self.bars.revision += 1;
            }
            self.sync_sheet_bar();
            return;
        }
        let (top, bottom) = self.read_bars();
        let top = top.map(|top| Top {
            scrolled: read.1,
            ..top
        });
        let inputs = |edge: f32, i: usize| Inputs {
            device_inks: &self.bars.device_inks,
            colors: BarColors {
                seed,
                ..authored[i]
            },
            dark: dark[i],
            font_scale,
            width: window.0,
            edge,
            sides: (safe[3], safe[1]),
        };
        let text = self.text.clone();
        let top_changed = !same || self.bars.top.as_ref().map(|s| &s.plan) != top.as_ref();
        let bottom_changed = !same || self.bars.bottom.as_ref().map(|s| &s.plan) != bottom.as_ref();
        let [primary, secondary, error] = inks;
        let primary =
            seed_changed || (primary && seed.is_none() && authored[0].container.is_some());
        let repaint_top = top_changed
            || self.bars.authored[0] != authored[0]
            || ((primary || error)
                && top.as_ref().is_some_and(|t| {
                    t.leading.iter().chain(&t.trailing).any(|b| {
                        b.enabled
                            && b.tint.is_none()
                            && if b.destructive {
                                error && (b.symbol.is_none() || authored[0].ink.is_none())
                            } else {
                                primary && b.symbol.is_none()
                            }
                    })
                }));
        let repaint_bottom = bottom_changed
            || (secondary && authored[1].container.is_some() && seed.is_none())
            || self.bars.authored[1] != authored[1]
            || (seed_changed
                && bottom
                    .as_ref()
                    .is_some_and(|b| b.tabs.iter().any(|t| t.selected)));
        fn keep_target<P>(
            old: Option<&Shown<P>>,
            new: Option<&Shown<P>>,
            changed: bool,
            same: bool,
            idx: usize,
        ) -> bool {
            if !changed {
                return true;
            }
            if !same {
                return false;
            }
            let (Some(old), Some(new)) = (old, new) else {
                return false;
            };
            match (old.layout.targets.get(idx), new.layout.targets.get(idx)) {
                (Some(a), Some(b)) => a.what == b.what && a.rect == b.rect && b.enabled,
                _ => false,
            }
        }
        let old_top = repaint_top.then(|| self.bars.top.take()).flatten();
        if repaint_top {
            self.bars.top = top.map(|plan| {
                let layout = Layout::top(&mut text.borrow_mut(), &plan, &inputs(safe[0], 0));
                let frame = [0.0, 0.0, layout.size.0, layout.size.1];
                Shown {
                    plan,
                    layout,
                    frame,
                }
            });
        }
        let old_bottom = repaint_bottom.then(|| self.bars.bottom.take()).flatten();
        if repaint_bottom {
            self.bars.bottom = bottom.map(|plan| {
                let layout = Layout::bottom(&mut text.borrow_mut(), &plan, &inputs(safe[2], 1));
                let frame = [0.0, window.1 - layout.size.1, layout.size.0, layout.size.1];
                Shown {
                    plan,
                    layout,
                    frame,
                }
            });
        }
        (self.bars.read, self.bars.seen, self.bars.roles_gen) = (Some(read), Some(seen), roles_gen);
        self.bars.pictures = pictures;
        if top_changed || bottom_changed {
            let valid = |which: i32, idx: usize| match which {
                TOP => keep_target(
                    old_top.as_ref().or(self.bars.top.as_ref()),
                    self.bars.top.as_ref(),
                    top_changed,
                    same_geometry,
                    idx,
                ),
                BOTTOM => keep_target(
                    old_bottom.as_ref().or(self.bars.bottom.as_ref()),
                    self.bars.bottom.as_ref(),
                    bottom_changed,
                    same_geometry,
                    idx,
                ),
                _ => false,
            };
            if self.bars.pressed.is_some_and(|(w, i)| !valid(w, i)) {
                self.bars.pressed = None;
            }
            if self.bars.focused.is_some_and(|(w, i)| !valid(w, i)) {
                self.bars.focused = None;
            }
            if self.bars.ripple.is_some_and(|(w, i, _)| !valid(w, i)) {
                self.bars.ripple = None;
            }
        }
        self.bars.authored = authored;
        self.bars.seed = seed;
        self.bars.sheet_key = None;
        self.sync_sheet_bar();
        if repaint_top || repaint_bottom || title_opacity_changed {
            self.bars.revision += 1;
        }
    }

    /// The bars as they now show, for a driver and a test.
    pub fn bars(&mut self) -> (Option<Bar<'_>>, Option<Bar<'_>>) {
        self.sync_bars();
        let top = self.bars.top.as_ref().map(|s| Bar {
            frame: s.frame,
            targets: &s.layout.targets,
            texts: s.layout.texts(),
        });
        let bottom = self.bars.bottom.as_ref().map(|s| Bar {
            frame: s.frame,
            targets: &s.layout.targets,
            texts: s.layout.texts(),
        });
        (top, bottom)
    }

    /// Each bar's picture, recorded for the stage to draw in the page, and
    /// its frame in the window.
    pub(super) fn bar_pictures(&mut self) -> (Option<BarPicture>, Option<BarPicture>) {
        self.sync_bars();
        let text = self.text.clone();
        let title_opacity = self.bars.title_opacity;
        let picture = |layout: &Layout, opacity: TitleOpacity| {
            crate::paint::stage::picture(|backend| {
                layout.paint_with_title_opacity(backend, &mut text.borrow_mut(), None, opacity)
            })
        };
        let rect = |f: [f32; 4]| (f[0], f[1], f[2], f[3]);
        (
            (self.bars.top.as_ref()).map(|s| (picture(&s.layout, title_opacity), rect(s.frame))),
            (self.bars.bottom.as_ref()).map(|s| {
                (
                    crate::paint::stage::picture(|backend| {
                        s.layout.paint(backend, &mut text.borrow_mut(), None)
                    }),
                    rect(s.frame),
                )
            }),
        )
    }

    /// Moved on whenever a bar's picture or frame changes.
    pub(super) fn bars_revision(&mut self) -> u32 {
        self.sync_bars();
        self.bars.revision
    }

    /// What the top bar says, and the navigation bar.
    pub fn bar_plans(&mut self) -> (Option<&Top>, Option<&Bottom>) {
        self.sync_bars();
        (
            self.bars.top.as_ref().map(|s| &s.plan),
            self.bars.bottom.as_ref().map(|s| &s.plan),
        )
    }

    fn bar_targets(&self, which: i32) -> Option<(&[Target], [f32; 4])> {
        match which {
            TOP => (self.bars.top.as_ref()).map(|s| (&s.layout.targets[..], s.frame)),
            BOTTOM => (self.bars.bottom.as_ref()).map(|s| (&s.layout.targets[..], s.frame)),
            SHEET_TOP => {
                (self.bars.sheet_top.as_ref()).map(|(_, s)| (&s.layout.targets[..], s.frame))
            }
            _ => None,
        }
    }

    /// What the shell is told of its bars with a stream, when that is not
    /// what it was last told (`None`), in its pixels (`scale` to a point):
    /// a count, then for each bar which it is ([`TOP`], [`BOTTOM`]), its
    /// frame in the window (x, y, width, height), a count of words and
    /// that many: its picture, an op stream of its own, whole. A bar a
    /// statement leaves out is gone.
    pub fn reader_bars(&mut self, scale: f32) -> Option<Vec<i32>> {
        self.bars.painter.as_ref()?;
        self.sync_bars();
        self.sync_bar_focus();
        self.ripple_bars();
        // While the stage draws them in the page, the shell shows none.
        let staged = self.stage_draws_bars();
        let told = (self.bars.revision, staged, self.reader_bar_scrolled(staged));
        if self.bars.told == Some(told) {
            return None;
        }
        self.bars.told = Some(told);
        if staged {
            return Some(vec![0]);
        }
        let text = self.text.clone();
        let (now, still) = self.bar_clock();
        let (ripple, focused, hovered) = (self.bars.ripple, self.bars.focused, self.bars.hovered);
        let lit = |which: i32| -> Option<Lit> {
            match ripple.filter(|r| r.0 == which) {
                Some((_, index, r)) => Some((index, Some((r, now, still)))),
                None => focused.filter(|f| f.0 == which).map(|f| (f.1, None)),
            }
        };
        let hovered_for = |which: i32| hovered.filter(|h| h.0 == which).map(|h| h.1);
        let px = |v: f32| (v * scale).round() as i32;
        let title_opacity = self.bars.title_opacity;
        let painter = self.bars.painter.as_mut()?;
        let mut out = vec![0];
        let shown = [
            (TOP, self.bars.top.as_ref().map(|s| (&s.layout, s.frame))),
            (
                BOTTOM,
                self.bars.bottom.as_ref().map(|s| (&s.layout, s.frame)),
            ),
        ];
        for (which, bar) in shown {
            let Some((layout, frame)) = bar else {
                continue;
            };
            let stream = painter.record(layout.size, scale, &mut |backend| {
                layout.paint_bar(
                    backend,
                    &mut text.borrow_mut(),
                    lit(which),
                    hovered_for(which),
                    if which == TOP {
                        title_opacity
                    } else {
                        TitleOpacity::OPAQUE
                    },
                )
            });
            out[0] += 1;
            out.extend([
                which,
                px(frame[0]),
                px(frame[1]),
                px(frame[2]),
                px(frame[3]),
            ]);
            out.push(stream.len() as i32);
            out.extend(stream.iter().map(|word| *word as i32));
        }
        Some(out)
    }

    /// The host's clock, and whether motion is removed, for a bar's ripple.
    fn bar_clock(&self) -> (f64, bool) {
        let still = self.host.runner().viewport().preferences.reduced_motion;
        (self.host.now(), still)
    }

    /// A bar's ripple moves on: its picture is made again at each new
    /// instant of the clock while it moves, once more at rest, and once
    /// gone without it.
    fn ripple_bars(&mut self) {
        let (now, still) = self.bar_clock();
        let Some((_, _, ripple)) = self.bars.ripple else {
            return;
        };
        let told = self.bars.rippled;
        if ripple.gone(now, still) {
            self.bars.ripple = None;
            self.bars.revision += 1;
        } else if told != Some(now)
            && (ripple.moving(now, still) || told.is_none_or(|t| ripple.moving(t, still)))
        {
            self.bars.rippled = Some(now);
            self.bars.revision += 1;
        }
    }

    /// Whether a bar's ripple owes a frame: it moves, or is to be taken away.
    pub(super) fn bars_ripple_moving(&self) -> bool {
        let (now, still) = self.bar_clock();
        (self.bars.ripple).is_some_and(|(_, _, r)| r.moving(now, still) || r.gone(now, still))
    }

    /// The agent's clock: a bar's held ripple is at rest, a released one gone.
    pub(super) fn land_bar_ripple(&mut self) {
        let now = self.host.now();
        if let Some((_, _, ripple)) = &mut self.bars.ripple {
            if !ripple.land(now) {
                self.bars.ripple = None;
            }
            self.bars.revision += 1;
        }
    }

    /// The tab's route to scroll to its top when its destination is tapped
    /// again: the selected tab's, whose stack is at its root.
    fn reselected_root(&self, tab: ViewId) -> Option<ViewId> {
        let bars = self.host.bars();
        let index = bars.tabs.as_ref()?.tabs.iter().position(|t| *t == tab)?;
        let stack = bars.stacks.get(index)?;
        let shows = self.bar_route()?;
        (stack.len() == 1 && stack[0] == shows).then_some(shows)
    }

    /// A person chose what `what` is. Its press carries `(0, 0)` page coordinates:
    /// the bar is the shell's, outside the page, and a popover it opens hangs from the
    /// item (`surface_anchor`), as the Mac's toolbar item's (LLP 1021 D2).
    pub(super) fn bar_choose(&mut self, what: What, press: Option<pointer::Press>, now: f64) {
        let ptr = press.is_some();
        self.press_point = press;
        match what {
            What::Up => _ = self.system_back_with(now, ptr),
            What::Item(node) => {
                if self.top_invoker(node) == Some(node) {
                    self.invoke(node, now, ptr);
                } else if let Some(link) = self.link_on(node) {
                    // A handlerless link takes the item's press (LLP 1141.004 D1).
                    self.follow_press_link(node, link, now);
                } else {
                    self.activate_with(node, now, ptr);
                }
            }
            What::Tab(node) => {
                // Read before the tab's press, scrolled after it. The scroll
                // gives way to a `scrollIntoView` the press asked for in the
                // screen's list, landed or already shown: the author's
                // answer to the tap wins over the platform's (LLP 1070.000
                // §2.6). Every list's latest request is read before the
                // press: the press may make the screen's list, or make
                // another list the screen's.
                let root = self.reselected_root(node);
                let before: Vec<(ViewId, u64)> = root.map_or_else(Vec::new, |_| {
                    (self.host.collections_shallow().iter())
                        .map(|c| (c.view, c.request))
                        .collect()
                });
                if (self.host.runner().handlers_of(node)).contains(&EventKind::Press) {
                    self.press_then_follow(node, now, ptr);
                } else if let Some(key) = self.host.kernel().node(node).map(|n| n.key) {
                    self.follow_invocation(key, node, now);
                }
                let scroller = root
                    .filter(|route| self.reselected_root(node) == Some(*route))
                    .and_then(|route| self.content_scroller(route))
                    .filter(|id| {
                        let latest = self.host.collection(*id).map_or(0, |c| c.request);
                        latest == before.iter().find(|b| b.0 == *id).map_or(0, |b| b.1)
                    });
                if let Some(id) = scroller {
                    let (x, y) = self.scroll_of(id);
                    // Material's destination tapped again returns to its top as a scroll the person sees, as
                    // Compose's `animateScrollToItem(0)` and Views' `smoothScrollToPosition(0)` do: a glide where
                    // the platform animates (`reveal_glides`), else at once.
                    if y != 0.0 && self.reveal_glides(None) {
                        self.person_scrolls += 1;
                        self.cancel_anchor_correction(id);
                        self.collection_reader_moves(id);
                        self.begin_glide(id, (x, y), (x, 0.0));
                    } else {
                        self.scroll_to(id, (x, 0.0));
                    }
                }
            }
        }
        self.press_point = None;
    }

    /// What the shell says happened in bar `which` ([`TOP`], [`BOTTOM`]):
    /// a touch (0 down, 1 up, 2 move, 3 cancel) at (`x`, `y`), points from
    /// the bar's own top left, with Android's `MotionEvent` tool type. A
    /// target is lit while a finger holds it and chosen when the finger lifts
    /// in it; a finger that leaves it lets go.
    pub fn bar_tool(&mut self, which: i32, action: i32, (x, y): (f32, f32), tool: i32, now: f64) {
        self.advance_overdue(now);
        // The finger itself, which a move off its target leaves down: only
        // its lift or its cancel ends it. Each bar is a view of its own, with
        // a finger of its own.
        let (bit, slot) = if which == BOTTOM { (64, 1) } else { (32, 0) };
        let m = &mut self.pointers.held_mask[slot];
        match action {
            0 => {
                self.pressed |= bit;
                *m = pointer::tool_device(tool)
                    .unwrap_or(PointerKind::Touch)
                    .bit();
                if pointer::tool_device(tool) != Some(PointerKind::Mouse) {
                    self.clear_bar_hover(which);
                }
            }
            2 if tool != 0 && self.pressed & bit != 0 => *m = (tool as u8) & 3,
            1 | 3 => {
                self.pressed &= !bit;
                *m = 0;
            }
            _ => {}
        }
        // Under a sheet or modal box the bars are the page's, under its scrim, and inert.
        if self.sheet_open() {
            return;
        }
        if self.alert_inert() {
            if action == 0 {
                if self.dismissible_alert().is_some_and(|a| !a.modal) {
                    if self.dismiss_popovers_for(None, now) {
                        self.executor.notify();
                    }
                } else if self.alert_light_dismiss() {
                    self.alert_close_request(now);
                    self.executor.notify();
                }
            }
            return;
        }
        let lookup = |p: &mut Self| {
            p.sync_bars();
            match which {
                TOP => p.bars.top.as_ref().map(|s| &s.layout),
                BOTTOM => p.bars.bottom.as_ref().map(|s| &s.layout),
                _ => None,
            }
            .and_then(|layout| {
                let index = layout.target_at(x, y)?;
                let target = layout.targets[index];
                target
                    .enabled
                    .then_some((index, target.what, target.held_at(x, y)))
            })
        };
        let mut at = lookup(self);
        if action == 0 {
            let node = at.and_then(|(_, what, _)| match what {
                What::Item(id) | What::Tab(id) => Some(id),
                What::Up => None,
            });
            if self.dismiss_popovers_for(node, now) {
                self.executor.notify();
                at = lookup(self);
            }
        }
        let at = at.map(|(index, what, point)| {
            if action == 0 {
                let now = now.max(self.host.now());
                self.bars.ripple = Some((which, index, Ripple::new(Some(point), now)));
                self.bars.rippled = None;
            }
            (index, what)
        });
        let held = self.bars.pressed.filter(|p| p.0 == which).map(|p| p.1);
        let before = self.bars.pressed;
        let mut chosen = None;
        match action {
            0 => self.bars.pressed = at.map(|(index, _)| (which, index)),
            2 if held != at.map(|a| a.0) => self.bars.pressed = None,
            2 => {}
            1 => {
                chosen = at.filter(|(index, _)| held == Some(*index)).map(|a| a.1);
                self.bars.pressed = None;
            }
            _ => self.bars.pressed = None,
        }
        if self.bars.pressed != before {
            if self.bars.pressed.is_none() {
                let now = now.max(self.host.now());
                if let Some((_, _, ripple)) = &mut self.bars.ripple {
                    ripple.release(now, false);
                }
            }
            self.bars.revision += 1;
            self.executor.notify();
        }
        if let Some(what) = chosen {
            self.bar_choose(what, Some(((0., 0.), (1, pointer::tool_label(tool)))), now);
        }
    }

    /// The authored Back controls the Up arrow stands for on `route` (the
    /// header items in neither of the bar's lists).
    pub(super) fn bar_back_controls(
        &self,
        route: ViewId,
        sheet: bool,
    ) -> impl Iterator<Item = ViewId> + '_ {
        (self.host.bars().routes.iter())
            .find(move |r| r.sheet == sheet && r.route == route)
            .into_iter()
            .flat_map(|r| {
                let shape = &r.shape;
                (shape.items.iter())
                    .copied()
                    .filter(|i| !shape.leading.contains(i) && !shape.trailing.contains(i))
            })
    }

    /// The bar's target that stands for the authored node `id`: a header's
    /// button or a tab by its own node (or a node inside it), and the Up
    /// arrow by the Back control it stands for on a pushed route (the item
    /// of the header that is in neither of the bar's lists).
    pub(super) fn bar_target(&self, id: ViewId) -> Option<(i32, Target)> {
        let stands = |node: ViewId| node == id || self.is_inside(id, node);
        let sheet_open = self.sheet_open();
        let active_top = if sheet_open {
            self.bars.sheet_top.as_ref().map(|(_, s)| s)
        } else {
            self.bars.top.as_ref()
        };
        let up = active_top
            .filter(|s| s.plan.up)
            .is_some_and(|s| self.bar_back_controls(s.plan.route, sheet_open).any(stands));
        self.bar_channels().iter().copied().find_map(|which| {
            let (targets, _) = self.bar_targets(which)?;
            (targets.iter().copied())
                .find(|t| match t.what {
                    What::Up => up,
                    What::Item(node) | What::Tab(node) => stands(node),
                })
                .map(|t| (which, t))
        })
    }

    /// Whether `id` shows in a bar and not in the page: the agent's
    /// `reveal` has nothing to scroll into view before a tap on it.
    pub(crate) fn bar_node(&mut self, id: ViewId) -> bool {
        self.sync_bars();
        self.bar_target(id).is_some()
    }

    /// The box in the window, points, of the bar's target that stands for
    /// `id`: where a menu its button opens hangs.
    pub(super) fn bar_box(&mut self, id: ViewId) -> Option<Rect4> {
        self.sync_bars();
        let (which, target) = self.bar_target(id)?;
        let (_, frame) = self.bar_targets(which)?;
        let (x, y, w, h) = target.rect;
        Some((frame[0] + x, frame[1] + y, w, h))
    }

    /// The bars' targets a TV remote can move the focus to (LLP 1115.001.003
    /// D4): each enabled header button and destination, by its authored
    /// node, with its box in the page's coordinates. The Up arrow has no
    /// node; Back does what it does.
    fn bar_channels(&self) -> &'static [i32] {
        if self.sheet_open() {
            &[SHEET_TOP]
        } else {
            &[TOP, BOTTOM]
        }
    }

    pub(super) fn bar_stops(&mut self) -> Vec<(ViewId, Rect4)> {
        self.sync_bars();
        let page = self.page_origin();
        let mut stops = Vec::new();
        for which in self.bar_channels().iter().copied() {
            let Some((targets, frame)) = self.bar_targets(which) else {
                continue;
            };
            for t in targets.iter().filter(|t| t.enabled) {
                if let What::Item(node) | What::Tab(node) = t.what {
                    let (x, y, w, h) = t.rect;
                    stops.push((node, (frame[0] + x - page.0, frame[1] + y - page.1, w, h)));
                }
            }
        }
        stops
    }

    /// Light the bar target the focus is on, and tell the shell the bar
    /// again when that changed.
    fn sync_bar_focus(&mut self) {
        let focused = self.focus.filter(|_| self.remote()).and_then(|id| {
            self.bar_channels().iter().copied().find_map(|which| {
                let (targets, _) = self.bar_targets(which)?;
                let at = targets
                    .iter()
                    .position(|t| matches!(t.what, What::Item(n) | What::Tab(n) if n == id))?;
                Some((which, at))
            })
        });
        if focused != self.bars.focused {
            self.bars.focused = focused;
            self.bars.revision += 1;
        }
    }

    /// The agent's `tap` on a node a bar stands for: its target is chosen,
    /// as a finger lifting in it chooses it. `None` for any other node.
    pub(super) fn bar_tap(&mut self, id: ViewId, ptr: bool) -> Option<Result<String, String>> {
        self.sync_bars();
        let (which, target) = self.bar_target(id)?;
        let name = match which {
            TOP => "top",
            BOTTOM => "bottom",
            _ => "sheet",
        };
        if !target.enabled {
            return Some(Err(format!("view {id} is disabled in the {name} bar")));
        }
        let now = self.host.now();
        let node = match target.what {
            What::Item(n) | What::Tab(n) => Some(n),
            What::Up => None,
        };
        if self.dismiss_popovers_for(node, now) {
            self.sync_bars();
            let Some((_, live)) = self.bar_target(id) else {
                return Some(Ok(format!("{{\"tapped\":{id},\"bar\":\"{name}\"}}")));
            };
            if !live.enabled {
                return Some(Ok(format!("{{\"tapped\":{id},\"bar\":\"{name}\"}}")));
            }
        }
        let sample = ptr.then_some(((0., 0.), (1, pointer::HOST_POINTER_KIND.label())));
        self.bar_choose(target.what, sample, now);
        Some(Ok(format!("{{\"tapped\":{id},\"bar\":\"{name}\"}}")))
    }

    /// Each projected bar's label, frame in page coordinates, and whether it sits
    /// along the top edge.
    pub(super) fn bar_frames_in_page(&mut self) -> Vec<(&'static str, Rect4, bool)> {
        self.sync_bars();
        let (ox, oy) = self.page_origin();
        let to_page = |f: [f32; 4]| (f[0] - ox, f[1] - oy, f[2], f[3]);
        let mut out = Vec::new();
        if self.sheet_open() {
            if let Some((_, shown)) = self.bars.sheet_top.as_ref() {
                out.push(("Material sheet top app bar", to_page(shown.frame), true));
            }
            return out;
        }
        if let Some(shown) = self.bars.top.as_ref() {
            out.push(("Material top app bar", to_page(shown.frame), true));
        }
        if let Some(shown) = self.bars.bottom.as_ref() {
            out.push(("Material navigation bar", to_page(shown.frame), false));
        }
        out
    }

    /// The bars for the agent's `state`: each one's frame in the window,
    /// what it says, and each target's authored node and box in the window.
    pub fn bars_json(&mut self) -> serde_json::Value {
        self.sync_bars();
        let targets = |shown: &[Target], frame: [f32; 4]| -> Vec<serde_json::Value> {
            (shown.iter())
                .map(|t| {
                    let (x, y, w, h) = t.rect;
                    let (kind, id) = match t.what {
                        What::Up => ("up", serde_json::Value::Null),
                        What::Item(node) => ("item", node.into()),
                        What::Tab(node) => ("tab", node.into()),
                    };
                    serde_json::json!({"kind": kind, "id": id, "enabled": t.enabled,
                        "x": r2(frame[0] + x), "y": r2(frame[1] + y), "w": r2(w), "h": r2(h)})
                })
                .collect()
        };
        let frame = |f: [f32; 4]| serde_json::json!({"x": r2(f[0]), "y": r2(f[1]), "w": r2(f[2]), "h": r2(f[3])});
        let top = self.bars.top.as_ref().map(|s| {
            let subtitle_node = s.plan.subtitle_node.filter(|_| !s.plan.subtitle.is_empty());
            serde_json::json!({"route": s.plan.route, "title": s.plan.title, "heading": s.plan.heading,
                "subtitle": subtitle_node.map(|_| s.plan.subtitle.as_str()), "subtitleNode": subtitle_node,
                "up": s.plan.up, "scrolled": s.plan.scrolled, "frame": frame(s.frame),
                "targets": targets(&s.layout.targets, s.frame)})
        });
        let bottom = self.bars.bottom.as_ref().map(|s| {
            let tabs: Vec<_> = (s.plan.tabs.iter())
                .map(
                    |t| serde_json::json!({"id": t.node, "label": t.label, "selected": t.selected}),
                )
                .collect();
            serde_json::json!({"tablist": s.plan.tablist, "tabs": tabs, "frame": frame(s.frame),
                "targets": targets(&s.layout.targets, s.frame)})
        });
        let sheet = self.top_sheet().map(|(id, _)| id);
        serde_json::json!({"top": top, "bottom": bottom, "sheet": sheet})
    }
}

#[cfg(test)]
#[path = "bars_tests.rs"]
pub(in crate::presenter) mod tests;
