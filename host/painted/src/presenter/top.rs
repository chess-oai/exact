//! The top layer (LLP 1115.001 D10): on hosts whose shell makes windows, an
//! alert-shaped `alertdialog` and a menu popover render in separate platform
//! windows (Material 3 `Dialog` / `PopupWindow` on Android, WinUI
//! ContentDialog / MenuFlyout on Windows, `top/overlay.rs`). Other dialogs
//! and popovers lay out and paint their authored subtrees in the window
//! (`alert.rs`, LLP 1115.004 D10.7).
//!
//! The shape rule (`top/shape.rs`) reads the subtree's title, message, buttons
//! or menu items, `top/look.rs` paints Material's component into an op stream,
//! and `requests.rs` (kind 7) sends it to the shell; [`Presenter::surface_tool`]
//! receives pointer, key and dismissal events back. While open, modal surfaces
//! make the page inert and restore focus on close; Back/Escape fire `cancel` on
//! modal dialogs before closing unless prevented, and system Back checks open
//! surfaces before routes ([`Presenter::system_back`]).
use super::*;
use crate::paint::ripple::Ripple;
use exact_kernel::invocation::Action;
use exact_kernel::NodeKey;
use std::cell::RefCell;

pub(super) mod area;
mod input;
mod inspect;
mod invoke;
pub(super) mod look;
mod overlay;
mod present;
mod select;
pub(crate) mod shape;
mod status;
pub use look::Target;
use look::{Inputs, Layout};
pub(in crate::presenter) use select::SurfaceOpen;
pub use shape::{Entry, Opens, Plan, Row};
pub use status::{StatusItem, StatusMenu, StatusMenuAction, StatusMenuEntry, EXIT};

/// What a shell's windows are drawn from: it records what `paint` draws
/// for a surface of `size` points at `scale` pixels a point, and returns
/// the words its window replays. A recording is whole: it defines every
/// face it draws with.
pub trait SurfacePainter {
    /// Record one surface's picture.
    fn record(
        &mut self,
        size: (f32, f32),
        scale: f32,
        paint: &mut dyn FnMut(&mut dyn Backend),
    ) -> Vec<u32>;
}

/// What a surface is, and the window its shell makes for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceKind {
    /// Material's basic dialog, in a dialog window: modal, over a scrim.
    Alert = 1,
    /// Material's menu, in a popup window at its invoker.
    Menu = 2,
}

/// The top layer's surface as its shell is told it (request kind 7).
#[derive(Debug, Clone, PartialEq)]
pub struct Surface {
    /// Names this opening. Never reused; what the shell says back names it.
    pub serial: u32,
    /// What to show, or `None`: this surface closed.
    pub kind: Option<SurfaceKind>,
    /// Bit 0: Back and Escape dismiss it. Bit 1: a tap outside dismisses it.
    /// Bits 2 and 3: the corner of a menu its motion grows from, the one
    /// at its anchor (bit 2 its right side, bit 3 its bottom).
    pub flags: u32,
    /// Where its window goes in the page's window, and its size, in pixels
    /// (x, y, width, height). An alert's place is the platform's: centred.
    pub frame: [i32; 4],
    /// Its container's corner radius and its elevation, in pixels.
    pub shape: (f32, f32),
    /// Its picture, as the shell's painter recorded it.
    pub stream: Vec<u32>,
}

impl Surface {
    /// The words after a request's count: the serial, what it is (0 closed,
    /// 1 an alert, 2 a menu), the flags, the frame, the radius and the
    /// elevation as float bits, then the stream's count and its words.
    pub(super) fn encode(&self, out: &mut Vec<i32>) {
        let what = self.kind.map_or(0, |kind| kind as i32);
        out.extend([self.serial as i32, what, self.flags as i32]);
        out.extend(self.frame);
        out.extend([self.shape.0.to_bits() as i32, self.shape.1.to_bits() as i32]);
        out.push(self.stream.len() as i32);
        out.extend(self.stream.iter().map(|word| *word as i32));
    }
}

/// What the shell says happened in a surface's window, beside a touch
/// (0 down, 1 up, 2 move, 3 cancel): the numbers [`Presenter::surface_tool`]
/// takes.
pub mod event {
    /// The system dismissed the window: a tap outside a menu, Back, Escape.
    pub const DISMISSED: i32 = 8;
    /// The shell could not make the window.
    pub const REFUSED: i32 = 9;
    /// A press on the backdrop outside an alert's window, which the shell
    /// sends whatever flags it was told: a close request while the
    /// dialog's `closedby` is `any`, which its `cancel` may refuse, so the
    /// shell leaves its window open.
    pub const OUTSIDE: i32 = 10;
    /// Enter, on a hardware keyboard.
    pub const ENTER: i32 = 16;
    /// Tab, and Shift+Tab.
    pub const TAB: i32 = 17;
    /// See `TAB`.
    pub const TAB_BACK: i32 = 18;
    /// The arrows: up, down, left, right.
    pub const UP: i32 = 19;
    /// See `UP`.
    pub const DOWN: i32 = 20;
    /// See `UP`.
    pub const LEFT: i32 = 21;
    /// See `UP`.
    pub const RIGHT: i32 = 22;
    /// Space.
    pub const SPACE: i32 = 23;
    /// Escape, on a hardware keyboard.
    pub const ESCAPE: i32 = 24;
}

use pointer::{Click, Press};

/// The surface that is open.
pub(super) struct Open {
    serial: u32,
    /// Its place in the top layer, which a box's serial is compared with to
    /// paint and take input above it: the serial it first opened with. A
    /// manual select that waited aside opens again under a new serial in
    /// its old place, as HTML's top layer keeps it showing there.
    order: u32,
    /// Moved on whenever its picture or its place changes.
    revision: u32,
    /// The revision at which the layout was last measured.
    measured: u32,
    key: NodeKey,
    node: ViewId,
    pub(super) kind: SurfaceKind,
    /// Opened by `show-modal`, not as a popover: HTML's popover commands
    /// leave it open, and its dialog `close` closes only this mode.
    pub(super) modal: bool,
    /// Opened as a `<select>` control's option list (not authored `showPopover`).
    select_list: bool,
    /// The `popover` state it opened in, when opened as a popover: a change
    /// of state hides it (HTML's popover attribute change steps).
    popover: Option<exact_kernel::PopoverKind>,
    /// Opened in the `hint` state: the `auto` popover or surface that owns
    /// the hint stack it joined (`alert::Open::hint_owner`).
    hint_owner: Option<NodeKey>,
    /// What opened it: where a menu hangs.
    invoker: Option<ViewId>,
    /// Where a context menu was asked for, viewport points.
    point: Option<(f32, f32)>,
    /// The node that held the focus before it opened.
    restore: Option<ViewId>,
    plan: Plan,
    inputs: Inputs,
    /// A menu's anchor in the window, points.
    anchor: Rect4,
    layout: Layout,
    /// The shell's frame in window pixels, its display scale and motion origin.
    frame: [i32; 4],
    scale: f32,
    origin: u32,
    /// The row under the finger (with its click count and device), and the row a keyboard focused.
    pressed: Option<(usize, Click)>,
    /// The ripple of the last row a finger held (LLP 1115.001 D9), and the
    /// clock the shell was last told it at.
    ripple: Option<(usize, Ripple)>,
    rippled: Option<f64>,
    /// Where a finger that went down in a scrolling menu went down and
    /// last was, and whether it has moved far enough to scroll it.
    drag: Option<(f32, f32, bool)>,
    focused: Option<usize>,
    hovered: Option<usize>,
    /// The kernel epoch its plan was read at, and the palette revision it measured with.
    epoch: u64,
    palette: u64,
    /// Persistent `position-area` fallback choice across re-measures and moves (#2788).
    placement: area::History,
    /// A status item's menu, in its host's window of its own, not the page's.
    detached: bool,
}

impl Open {
    /// How it was opened.
    fn mode(&self) -> SurfaceOpen {
        match (self.modal, self.detached, self.select_list) {
            (true, ..) => SurfaceOpen::Modal,
            (_, true, _) => SurfaceOpen::Status,
            (_, _, true) => SurfaceOpen::SelectList,
            _ => SurfaceOpen::Popover,
        }
    }

    /// Whether a tap outside dismisses it: a menu always, an alert when its
    /// `closedby` is `any`.
    pub(super) fn outside(&self) -> bool {
        match &self.plan {
            Plan::Alert { outside, .. } => *outside,
            Plan::Menu { .. } => true,
        }
    }
}

/// The open surface when it is a `<select>` shown as a popover in the
/// `hint` state: HTML's hint stack holds it.
#[derive(Clone, Copy)]
pub(super) struct HintList {
    pub(super) key: NodeKey,
    /// Its place in the top layer.
    pub(super) order: u32,
    /// The `auto` popover or surface that owns the hint stack it joined.
    pub(super) owner: Option<NodeKey>,
    pub(super) invoker: Option<ViewId>,
}

/// What the presenter keeps of the top layer.
#[derive(Default)]
pub(super) struct State {
    pub(super) overlay: overlay::State,
    pub(in crate::presenter) menu_serial: u32,
    /// The shell's painter: `Some` on a host whose shell makes windows.
    painter: Option<Box<dyn SurfacePainter>>,
    pub(super) open: Option<Open>,
    pub(super) toggles: Vec<(NodeKey, bool, bool)>,
    pub(super) closes: Vec<NodeKey>,
    /// The last serial given.
    last: u32,
    /// The surface the shell shows as it was last told: serial and revision.
    told: Option<(u32, u32)>,
    /// How many long presses a node has taken ([`Presenter::long_press`]):
    /// a reader that compares it across a contact knows whether its own was.
    long_presses: u32,
    /// The node whose drag the held finger lifts when it moves on past the
    /// slop after its long press opened a menu, and where it was held.
    pub(super) lift: Option<(ViewId, f32, f32)>,
    /// The status item's menu that is open or opening (`top/status.rs`).
    status: Option<status::Menu>,
    /// A manual select waiting for the window another surface holds.
    aside: Option<present::Aside>,
    /// Its Exit was chosen, and the host has not yet taken it.
    exited: bool,
    /// Pending non-modal popover light-dismiss state captured on `pointerdown`.
    pub(in crate::presenter) popover_down: Option<alert::PopoverDown>,
}

/// The open surface, for a driver and a test.
pub struct Shown<'a> {
    /// Its serial.
    pub serial: u32,
    /// Changes when the surface's presentation or item geometry changes.
    pub revision: u32,
    /// What it is.
    pub kind: SurfaceKind,
    /// The authored `dialog` or popover.
    pub node: ViewId,
    /// What it says.
    pub plan: &'a Plan,
    /// Its size, points.
    pub size: (f32, f32),
    /// The visible content of an overflowing desktop menu.
    pub clip: Option<Rect4>,
    /// The menu's current and maximum vertical scroll offsets.
    pub scroll: Option<(f32, f32)>,
    /// Its rows' boxes in the window, in the plan's order: how a node
    /// inside a window is addressed.
    pub targets: &'a [Target],
    /// The row a finger holds, if one does.
    pub pressed: Option<usize>,
    /// Each text it shows, by the node it stands for (an alert's headline
    /// and supporting text by the surface's own), with its box, points.
    pub texts: Vec<(ViewId, Rect4)>,
}

impl<D: DataSource> Presenter<D> {
    pub(super) fn next_surface_serial(&mut self) -> u32 {
        self.top.last += 1;
        self.top.last
    }

    /// A shell makes this presenter's top layer as windows from now on,
    /// drawn through `painter` (LLP 1115.001 D10). A host with no such
    /// shell keeps what it did: no top layer.
    pub fn serve_windows(&mut self, painter: Box<dyn SurfacePainter>) {
        self.top.painter = Some(painter);
        self.host.top_layer(true);
    }

    /// Whether a shell makes windows.
    pub(crate) fn has_windows(&self) -> bool {
        self.top.painter.is_some() || self.top.overlay.enabled
    }

    pub(super) fn separate_surface_windows(&self) -> bool {
        self.top.painter.is_some()
    }

    pub(super) fn desktop_overlays(&self) -> bool {
        self.top.overlay.enabled
    }

    /// The surface that is open, if one is.
    pub fn surface(&self) -> Option<Shown<'_>> {
        self.top.open.as_ref().map(|open| Shown {
            serial: open.serial,
            revision: open.revision,
            kind: open.kind,
            node: open.node,
            plan: &open.plan,
            size: open.layout.size,
            clip: open.layout.menu_clip(),
            scroll: open.layout.menu_scroll(),
            targets: &open.layout.targets,
            pressed: open.pressed.map(|p| p.0),
            texts: open.layout.texts(),
        })
    }

    pub(super) fn popup_layout(&self) -> Option<(u32, u32, f32)> {
        let open = self.top.open.as_ref().filter(|open| open.detached)?;
        Some((open.serial, open.measured, open.layout.content_offset()))
    }

    /// Whether a surface is open: the page is then inert.
    #[cfg(test)]
    pub(crate) fn top_open(&self) -> bool {
        self.top.open.is_some() || !self.alerts.is_empty()
    }

    /// Whether `id` (a `popover` or `dialog` view) is open as a shell surface or painted alert.
    pub(crate) fn is_top_layer_open(&self, id: ViewId) -> bool {
        if self.top.open.as_ref().is_some_and(|o| o.node == id) {
            return true;
        }
        let Some(key) = self.host.kernel().node(id).map(|n| n.key) else {
            return false;
        };
        self.alerts.iter().any(|a| a.key == key)
    }

    pub(super) fn surface_mark(&self) -> (Option<u32>, Option<u32>) {
        (
            self.top.open.as_ref().map(|o| o.serial),
            self.alerts.last().map(|a| a.serial),
        )
    }

    /// Whether a covering shape surface is open (excludes manual `<select>` popovers).
    pub(super) fn shape_surface_open(&self) -> bool {
        self.top.open.is_some() && !self.manual_surface()
    }

    pub(super) fn modal_surface_open(&self) -> bool {
        self.top.open.as_ref().is_some_and(|o| o.modal)
    }

    pub(super) fn detached_surface_open(&self) -> bool {
        self.top.open.as_ref().is_some_and(|o| o.detached)
    }

    /// The host was replaced (a reload): its tree is another, and the new
    /// one is told again whether a top layer is presented.
    pub(super) fn top_replaced(&mut self) {
        self.alerts.clear();
        self.brush.alerts.clear();
        self.host.top_layer(self.has_windows());
        self.top.status = None;
        self.top.overlay.pressed = None;
        self.clear_painted_menu_pointer();
        self.top.aside = None;
        self.top.popover_down = None;
        if self.top.open.take().is_some() {
            self.surface_changed();
        }
    }

    /// The shell was made again: it is told the open surface anew.
    pub(super) fn surface_reset(&mut self) {
        self.top.told = None;
    }

    fn surface_changed(&mut self) {
        self.dirty |= self.top.overlay.enabled;
        self.report_top_layer();
        self.back_changed();
        self.holds_changed();
        // The shell comes for the statement whether or not a frame follows.
        self.executor.notify();
    }

    /// What `pop` is to the top layer, opened as `mode` asks: an alert, a
    /// menu, or nothing it shows. A select is its options' menu.
    pub(in crate::presenter) fn surface_plan(
        &self,
        pop: ViewId,
        mode: SurfaceOpen,
    ) -> Option<Plan> {
        if !self.shell_presents(pop, mode) {
            return None;
        }
        // A row opens its submenu as its menu was opened: a status item's in its window.
        let opens = match mode {
            SurfaceOpen::Status => SurfaceOpen::Status,
            _ => SurfaceOpen::Popover,
        };
        let targets = RefCell::new(BTreeMap::new());
        self.surface_plan_with(pop, mode, &|key| {
            *targets.borrow_mut().entry(key).or_insert_with(|| {
                let Some(t) = (self.host.kernel().node_by_key(key))
                    .filter(|t| self.shell_presents(t.id, opens))
                else {
                    return false;
                };
                match self.surface_shape(t.id, opens) {
                    Some(Plan::Menu { .. }) => true,
                    None if opens == SurfaceOpen::Popover
                        && t.props.str(PropId::AccessibilityRole) == Some("menu") =>
                    {
                        self.host
                            .runner()
                            .handlers_of(t.id)
                            .contains(&EventKind::Toggle)
                    }
                    _ => false,
                }
            })
        })
    }

    /// Whether the shell may present `pop` as its alert or menu: shown
    /// modally, a select, a status item's menu (the host's own), or a page
    /// popover in HTML's `auto` state. A `hint` or `manual` popover keeps
    /// its own dismissal rules, so the page paints it (LLP 1021 D2).
    fn shell_presents(&self, pop: ViewId, mode: SurfaceOpen) -> bool {
        mode != SurfaceOpen::Popover
            || self.is_select(pop)
            || (self.host.kernel().node(pop)).and_then(|n| exact_kernel::PopoverKind::of(&n))
                == Some(exact_kernel::PopoverKind::Auto)
    }

    /// `pop`'s shape as a popover, whatever its `popover` state, for a
    /// reader of no row's [`shape::Opens::menu`]: no target is read, and
    /// each `menu` is false.
    fn surface_shape(&self, pop: ViewId, mode: SurfaceOpen) -> Option<Plan> {
        self.surface_plan_with(pop, mode, &|_| false)
    }

    /// [`Self::surface_plan`], asking `is_menu` whether a row's target is a
    /// menu: two menus may open each other, so a target's own rows are not
    /// planned to answer it.
    fn surface_plan_with(
        &self,
        pop: ViewId,
        mode: SurfaceOpen,
        is_menu: &dyn Fn(NodeKey) -> bool,
    ) -> Option<Plan> {
        if self.is_select(pop) {
            return self.select_plan(pop);
        }
        let modal = mode == SurfaceOpen::Modal;
        let runner = self.host.runner();
        let pressed = |id: ViewId| runner.handlers_of(id).contains(&EventKind::Press);
        let kernel = self.host.kernel();
        let plan = shape::alert(kernel, pop, &pressed, modal).or_else(|| {
            // Painted non-menu popovers (#3179) and literal `anchor()` popovers
            // (#3150) open through `alert_present` rather than as shell menus.
            if (mode != SurfaceOpen::Status
                && self.painted_surface(Some(pop), false)
                && !self.menu_role(Some(pop)))
                || (mode == SurfaceOpen::Popover && self.anchor_popover(pop))
            {
                return None;
            }
            if self.top.overlay.enabled {
                let role = kernel.node(pop)?.props.str(PropId::AccessibilityRole);
                let menu = role == Some("menu")
                    || role.is_none()
                        && kernel
                            .preorder_where(&[pop], |kind, _| kind == NodeType::TextInput)
                            .is_empty();
                if !menu {
                    return None;
                }
            }
            let mut plan = shape::menu(kernel, pop, &pressed, is_menu, |node| {
                if self.top.overlay.enabled {
                    shape::row(kernel, node, false)
                } else {
                    self.menu_row(node)
                }
            });
            // Desktop overlays (WinUI MenuFlyout) ignore authored container overrides.
            if self.top.overlay.enabled {
                if let Some(Plan::Menu { surface, .. }) = &mut plan {
                    *surface = None;
                }
            }
            plan
        });
        self.with_exit(pop, plan)
    }

    /// The window the shell told, and how far a menu keeps from its top and
    /// bottom: Material's 48, or the system's bars where they are taller.
    fn surface_window(&self) -> ((f32, f32), (f32, f32)) {
        if let Some(status) = &self.top.status {
            return (status.room, (0.0, 0.0));
        }
        if self.top.overlay.enabled {
            return (self.viewport, (4.0, 4.0));
        }
        match self.window() {
            Some(w) => {
                let inset = |i: usize| w.bars[i].max(w.cutout[i]).max(48.0);
                (w.size, (inset(0), inset(2)))
            }
            None => (self.viewport, (48.0, 48.0)),
        }
    }

    fn surface_inputs(&self, node: ViewId) -> Inputs {
        let scale = self.text_scale;
        let (window, margins) = self.surface_window();
        Inputs {
            direction: self
                .host
                .kernel()
                .node(node)
                .map_or(exact_kernel::Direction::Ltr, |n| {
                    n.computed_row(exact_kernel::StyleId::Direction, |s| s.direction)
                }),
            dark: self.dark_at(node),
            contrast: self.colors.contrast.palette,
            bold_text: self.host.kernel().bold_text_weights(0),
            font_scale: if scale.is_finite() && scale > 0.0 {
                scale
            } else {
                1.0
            },
            window,
            room: window.1 - margins.0 - margins.1,
        }
    }

    /// `plan` measured for `pop` in the look of this host's top layer.
    fn measure_surface(&mut self, plan: &Plan, pop: ViewId, inputs: &Inputs) -> Layout {
        let _roles = self.host.runner().bind_roles();
        let measure = if self.top.overlay.enabled {
            Layout::desktop
        } else {
            Layout::of
        };
        let mut layout = measure(&mut self.text.borrow_mut(), plan, pop, inputs);
        // A status menu's window is the system's to round, border and shadow.
        if self.top.status.is_some() {
            layout.radius = 0.0;
        }
        if let Some(width) = self.select_width(pop) {
            layout.widen(
                width.min(inputs.window.0),
                !self.top.overlay.enabled && inputs.direction == exact_kernel::Direction::Rtl,
            );
        }
        layout
    }

    /// Context-click point for `open`, or its current computed `left`/`top` inset point.
    fn surface_point(&self, open: &Open) -> Option<(f32, f32)> {
        open.point
            .or_else(|| self.popover_inset_point(Some(open.key), open.modal))
    }

    /// Where the open menu hangs, in the window's points: the point a
    /// context menu was asked at (or its current inset point), else its invoker's box as last painted.
    fn surface_anchor(&mut self) -> Rect4 {
        let Some((invoker, point)) = self
            .top
            .open
            .as_ref()
            .map(|o| (o.invoker, self.surface_point(o)))
        else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let [px, py, ..] = self.chrome().frame;
        if let Some((x, y)) = point {
            return (px + x, py + y, 0.0, 0.0);
        }
        // A button its shell's top bar shows hangs its menu from the bar.
        if let Some(at) = invoker.and_then(|id| self.bar_box(id)) {
            return at;
        }
        let b = invoker.and_then(|id| self.box_of(id));
        b.map_or((px, py, 0.0, 0.0), |b| {
            (px + b.rect.0, py + b.rect.1, b.rect.2, b.rect.3)
        })
    }

    /// How `target` is open: `Some(true)` modally, `Some(false)` as a
    /// popover, `None` when it is not the open surface.
    fn open_mode(&self, target: NodeKey) -> Option<bool> {
        self.alert_mode(target)
            .or_else(|| {
                (self.top.open.as_ref())
                    .filter(|open| open.key == target)
                    .map(|open| open.modal)
            })
            .or_else(|| self.aside_is(target).then_some(false))
    }

    /// The element an action's command names by `id`, by a button's rule
    /// (`exact_kernel::invocation::element`).
    pub(super) fn element(&self, name: &str) -> Option<NodeKey> {
        exact_kernel::invocation::element(self.host.kernel(), name)
    }

    /// Close the specific open surface `target` (shell surface or authored alert/popover).
    pub(super) fn close_target(&mut self, target: NodeKey, now_ms: f64) {
        if self.top.open.as_ref().is_some_and(|o| o.key == target) {
            self.close_shape_surface(now_ms, true);
            return;
        }
        if self.close_aside(target) {
            return;
        }
        self.alert_close_key(target, now_ms);
    }

    pub(super) fn close_surface(&mut self, now_ms: f64) {
        if self.top.open.is_some() {
            self.close_shape_surface(now_ms, true);
            return;
        }
        if !self.alerts.is_empty() {
            self.alert_close(now_ms);
        }
    }

    pub(super) fn close_shape_surface(&mut self, now_ms: f64, restore_focus: bool) {
        self.close_shape_surface_above(0, now_ms, restore_focus);
    }

    /// [`Self::close_shape_surface`], leaving open the hints opened up to
    /// `above` that depend on it.
    pub(super) fn close_shape_surface_above(
        &mut self,
        above: u32,
        now_ms: f64,
        restore_focus: bool,
    ) {
        let Some(open) = self.top.open.take() else {
            return;
        };
        self.alert_close_hints_of(open.key, above, now_ms);
        self.update_hosted_back();
        if open.detached {
            self.top.status = None;
            self.top.overlay.pressed = None;
        }
        self.report_top_layer();
        self.queue_surface_closed(open.key, open.modal);
        if restore_focus && self.focus.is_none() {
            let back = open.restore.filter(|id| {
                self.host.kernel().node(*id).is_some()
                    && self.focusable(*id)
                    && self.focus_refusal(*id).is_none()
            });
            if back.is_some() {
                if let Some(e) = self.set_focus(back, now_ms) {
                    self.host.log(e);
                }
            }
        }
        self.surface_changed();
        self.restore_aside(now_ms);
    }

    /// Back, Escape or a tap outside, where the surface's own rule lets it
    /// go: a menu always, an alert unless its `closedby` is `none`. Whether
    /// a surface was open to take it.
    pub(super) fn dismiss_surface(&mut self, now_ms: f64) -> bool {
        self.defer_role_recovery(|p| {
            if p.alert_above_surface() {
                return p.alert_close_request(now_ms);
            }
            p.dismiss_shape_surface_inner(now_ms)
        })
    }

    /// The node of the open surface and what opened it.
    pub(super) fn surface_node_invoker(&self) -> Option<(ViewId, Option<ViewId>)> {
        (self.top.open.as_ref()).map(|o| (o.node, o.invoker))
    }

    /// The open surface when it is a `<select>` shown as a popover in the
    /// `hint` state.
    pub(super) fn hint_surface(&self) -> Option<HintList> {
        (self.top.open.as_ref())
            .filter(|o| o.popover == Some(exact_kernel::PopoverKind::Hint))
            .map(|o| HintList {
                key: o.key,
                order: o.order,
                owner: o.hint_owner,
                invoker: o.invoker,
            })
    }

    /// Whether the open surface is a `<select>` shown as a popover in the
    /// `manual` state: it takes no light dismiss, Back or Escape, and the
    /// page beside it stays live.
    pub(super) fn manual_surface(&self) -> bool {
        (self.top.open.as_ref())
            .is_some_and(|o| !o.detached && o.popover == Some(exact_kernel::PopoverKind::Manual))
    }

    pub(super) fn surface_outside(&self) -> bool {
        self.top.open.as_ref().is_some_and(Open::outside) && !self.manual_surface()
    }

    pub(super) fn dismiss_shape_surface(&mut self, now_ms: f64) -> bool {
        self.defer_role_recovery(|p| p.dismiss_shape_surface_inner(now_ms))
    }

    fn dismiss_shape_surface_inner(&mut self, now_ms: f64) -> bool {
        let Some(open) = &self.top.open else {
            return self.alert_close_request(now_ms);
        };
        if self.manual_surface() {
            return self.alert_close_request(now_ms);
        }
        let may = match &open.plan {
            Plan::Alert { cancellable, .. } => *cancellable,
            Plan::Menu { .. } => true,
        };
        let (serial, node, modal) = (open.serial, open.node, open.modal);
        if may
            && (!modal || !self.dialog_close_prevented(node, now_ms))
            && self.top.open.as_ref().is_some_and(|o| o.serial == serial)
        {
            self.close_surface(now_ms);
        }
        true
    }

    /// HTML's cancel is sent only for a person's close request, before close.
    pub(super) fn dialog_close_prevented(&mut self, id: ViewId, now: f64) -> bool {
        let at = self.drain_due_for_cancel(now);
        if self.host.kernel().node(id).is_none() || self.host.runner().is_poisoned() {
            return false;
        }
        let sync = self.host.acts.sync_dispatch > 0;
        let from = self.commands.len();
        let error = self.host.dispatch_at(id, Event::Cancel, at);
        let arrival = self.host.runner().take_arrival_prevented();
        if let Some(error) = error.or(self.after_commit()) {
            self.host.log(error);
        }
        self.commands.retain(|c| c.name != "stopPropagation");
        let prevented = self.prevented_since(from);
        if sync {
            prevented
        } else {
            arrival.unwrap_or(false)
        }
    }

    /// A point of the open surface's own space in the page's, where its
    /// row's `MouseEvent` has `clientX`/`clientY` (LLP 1021 D2).
    /// Its frame is in the window's pixels, the rest in points.
    pub(super) fn surface_client(&self, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let open = self.top.open.as_ref()?;
        let [px, py, ..] = self.chrome().frame;
        Some((
            open.frame[0] as f32 / open.scale + x - px,
            open.frame[1] as f32 / open.scale + y - py,
        ))
    }

    /// Row `index` chosen; `pressed`, the pointer sample that chose it.
    pub(super) fn choose(&mut self, index: usize, now_ms: f64, pressed: Option<Press>) {
        self.defer_role_recovery(|p| p.choose_inner(index, now_ms, pressed));
    }

    fn choose_inner(&mut self, index: usize, now_ms: f64, pressed: Option<Press>) {
        if let Some(select) = self.select_surface() {
            self.choose_option(select, index, now_ms);
            return;
        }
        let Some(open) = &self.top.open else {
            return;
        };
        let Some(row) = open.plan.rows().nth(index).filter(|r| r.enabled).cloned() else {
            return;
        };
        let (invoker, point, menu, serial) = (
            open.invoker,
            self.surface_point(open),
            open.key,
            open.serial,
        );
        let status = self.top.status.clone().filter(|_| open.detached);
        self.top.exited |= status.is_some() && row.node == EXIT;
        let key = self.host.kernel().node(row.node).map(|node| node.key);
        let keeps = !row.cancel && self.keeps_open(row.node);
        if !keeps {
            self.close_surface(now_ms);
        }
        if self
            .host
            .runner()
            .handlers_of(row.node)
            .contains(&EventKind::Press)
            && !row.cancel
        {
            let press = pointer::press_event(pressed, self.modifiers());
            let error = self.host.dispatch_at(row.node, press, now_ms);
            if let Some(e) = error.or(self.after_commit()) {
                eprintln!("exact: {e}");
            }
        }
        // What the surviving row opens once its `press` has run, as HTML
        // resolves a button's invocation after its listeners: a submenu, or
        // a dialog by `show-modal`, in the menu's place. A kept row whose
        // `press` gave it an invocation closes the menu then, if the commit
        // has not closed it already.
        let kernel = self.host.kernel();
        if keeps {
            let row = key.and_then(|key| kernel.node_by_key(key));
            if row.is_none_or(|row| exact_kernel::Invocation::of(kernel, &row).is_none()) {
                return;
            }
            if self
                .top
                .open
                .as_ref()
                .is_some_and(|open| open.serial == serial)
            {
                self.close_shape_surface(now_ms, true);
            }
        }
        let kernel = self.host.kernel();
        let opens = (key.and_then(|key| kernel.node_by_key(key)))
            .filter(|row| row.props.bool(PropId::Disabled) != Some(true))
            .and_then(|row| exact_kernel::Invocation::of(kernel, &row))
            .filter(|i| i.opens() && i.target != menu);
        if let Some(i) = opens {
            let name = self.name_of(i.target);
            let modal = i.action == Action::ShowModal;
            // A status menu's submenu takes its place in its window.
            self.top.status = status.filter(|_| !modal).map(|mut status| {
                status.parents.push((menu, row.node));
                status
            });
            let mode = match (modal, &self.top.status) {
                (true, _) => SurfaceOpen::Modal,
                (false, Some(_)) => SurfaceOpen::Status,
                (false, None) => SurfaceOpen::Popover,
            };
            self.present(Some(i.target), &name, invoker, point, mode, now_ms);
            if self.top.open.as_ref().is_none_or(|open| !open.detached) {
                self.top.status = None;
            }
        }
    }

    /// Whether a surface is open to take the keys ([`Self::surface_key`]).
    pub(crate) fn surface_takes_keys(&self) -> bool {
        self.alert_takes_back() || self.top.open.is_some() || self.menu.is_some()
    }

    pub(super) fn desktop_surface_access(&self) -> Option<(Option<ViewId>, (f32, f32))> {
        let open = self.top.open.as_ref()?;
        let focused = open
            .focused
            .and_then(|i| open.layout.targets.get(i))
            .map(|t| t.node);
        Some((
            focused,
            (
                if open.detached {
                    0.
                } else {
                    open.frame[0] as f32 / open.scale
                },
                if open.detached {
                    0.
                } else {
                    open.frame[1] as f32 / open.scale
                },
            ),
        ))
    }

    /// A key while a surface is open goes to it and to nothing of the page.
    /// Tab and Up/Down move its focus; Right opens a menu row's submenu;
    /// Left/Right move between an alert's buttons. Enter and Space choose
    /// the focused row, and Escape dismisses the surface.
    pub(super) fn surface_key(&mut self, name: &str, now_ms: f64) -> bool {
        if !matches!(
            name,
            "" | "Unidentified"
                | "Shift"
                | "Control"
                | "Alt"
                | "Meta"
                | "CapsLock"
                | "NumLock"
                | "ScrollLock"
        ) {
            self.overlay_input(true);
        }
        if self.top.open.is_none() {
            return false;
        }
        let manual = self.manual_surface();
        if self.surface_leaves_keys()
            || manual && (name == "Escape" || self.back_key(name) || self.forward_key(name))
        {
            return false;
        }
        if self.overlay_scroll_key(name) {
            return true;
        }
        if let Some(taken) = self.select_surface_key(name, now_ms) {
            return taken;
        }
        if self.surface_type_ahead(name, now_ms) {
            return true;
        }
        match name {
            "Escape" => {
                self.dismiss_surface(now_ms);
            }
            "Tab" if !manual => self.surface_step(self.modifiers().shift),
            "ArrowDown" => self.surface_step(false),
            "ArrowUp" => self.surface_step(true),
            "ArrowLeft" | "ArrowRight" => self.surface_horizontal(name == "ArrowLeft", now_ms),
            "Home" | "End" if self.top.overlay.enabled => self.surface_edge(name == "End"),
            "Enter" | " " => {
                if let Some(index) = self.top.open.as_ref().and_then(|open| open.focused) {
                    self.choose_with_keyboard(index, now_ms);
                } else if manual {
                    return false;
                }
            }
            _ if manual => return false,
            _ => {}
        }
        true
    }

    /// Whether the open surface leaves the keys to the page's focus: a
    /// control focused in a hint above it, or beside a manual select, or a
    /// manual select a modal box makes inert.
    pub(super) fn surface_leaves_keys(&self) -> bool {
        self.surface_order()
            .is_some_and(|order| self.focus_in_hint_above(order))
            || self.manual_surface() && (self.focus.is_some() || self.manual_surface_inert())
    }

    /// Move between alert buttons, or open a submenu to the right.
    /// Detached status menus keep their parent in `status.rs`.
    fn surface_horizontal(&mut self, backward: bool, now_ms: f64) {
        let Some(open) = self.top.open.as_ref() else {
            return;
        };
        if open.kind == SurfaceKind::Alert {
            let mirrored =
                !self.top.overlay.enabled && open.inputs.direction == exact_kernel::Direction::Rtl;
            self.surface_step(backward != mirrored);
        } else if !backward {
            let index = open.focused.filter(|index| {
                open.plan
                    .rows()
                    .nth(*index)
                    .is_some_and(|row| row.enabled && row.opens.is_some())
            });
            if let Some(index) = index {
                self.choose_with_keyboard(index, now_ms);
            }
        }
    }

    fn choose_with_keyboard(&mut self, index: usize, now_ms: f64) {
        let serial = self.top.last;
        self.choose(index, now_ms, None);
        if self
            .top
            .open
            .as_ref()
            .is_some_and(|open| open.serial != serial && open.focused.is_none())
        {
            self.surface_step(false);
        }
    }

    /// An authored focus command selects the row in its shell window,
    /// leaving the page's focus set aside until the surface closes. A
    /// control focused where the surface left it the keys (beside a manual
    /// select, or in a hint above the surface) gives them up to the row.
    pub(super) fn surface_focus(&mut self, id: ViewId, reveal: bool) -> bool {
        if self.manual_surface_inert() {
            return false;
        }
        let row =
            |open: &Open| (open.layout.targets.iter()).position(|r| r.node == id && r.enabled);
        let Some((serial, order)) = (self.top.open.as_ref())
            .filter(|o| row(o).is_some())
            .map(|o| (o.serial, o.order))
        else {
            return false;
        };
        if self.focus.is_some() && (self.manual_surface() || self.focus_in_hint_above(order)) {
            if let Some(e) = self.set_focus(None, self.host.now()) {
                self.host.log(e);
            }
        }
        // A blur handler may have closed or changed the surface.
        let Some((open, index)) = (self.top.open.as_mut())
            .filter(|o| o.serial == serial)
            .and_then(|o| row(o).map(|index| (o, index)))
        else {
            return false;
        };
        let revealed = reveal && open.layout.reveal_menu_target(index);
        if open.focused != Some(index) || revealed {
            open.focused = Some(index);
            open.revision += 1;
            self.executor.notify();
        }
        true
    }

    /// Move the surface's own focus to the next row that can be chosen
    /// (`backward`: the one before), from none to the first (the last).
    fn surface_step(&mut self, backward: bool) {
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        let targets = &open.layout.targets;
        let n = targets.len();
        let from = open.focused;
        let order = if from.is_some() {
            open.layout.focus_order()
        } else {
            (0..n).collect()
        };
        let from = from.and_then(|i| order.iter().position(|v| *v == i));
        let next = (1..=n)
            .map(|step| match (from, backward) {
                (Some(at), false) => (at + step) % n,
                (Some(at), true) => (at + n - step) % n,
                (None, false) => step - 1,
                (None, true) => n - step,
            })
            .map(|i| order[i])
            .find(|i| targets[*i].enabled);
        let revealed = next.is_some_and(|i| open.layout.reveal_menu_target(i));
        if next.is_some() && (next != open.focused || revealed) {
            open.focused = next;
            open.revision += 1;
            self.executor.notify();
        }
    }

    /// A printable key in a menu focuses the row it starts, by the kernel's
    /// type-ahead (`Kernel::role_type_ahead`), from the focused row or, with
    /// none, from the first. Whether a row took it: one that starts none, or
    /// Space with no search under way, goes on to the menu's other keys.
    fn surface_type_ahead(&mut self, name: &str, now_ms: f64) -> bool {
        let held = self.modifiers();
        let Some(open) = self
            .top
            .open
            .as_ref()
            .filter(|open| open.kind == SurfaceKind::Menu)
        else {
            return false;
        };
        if held.ctrl || held.alt || held.meta {
            return false;
        }
        let from = open
            .focused
            .map_or(open.node, |i| open.layout.targets[i].node);
        let mut typed = std::mem::take(&mut self.type_ahead);
        let step = self
            .host
            .kernel()
            .role_type_ahead(from, name, now_ms, &mut typed);
        self.type_ahead = typed;
        let (Some(step), Some(open)) = (step, self.top.open.as_mut()) else {
            return false;
        };
        let targets = &open.layout.targets;
        let Some(next) = step.order.iter().find_map(|id| {
            targets
                .iter()
                .position(|row| row.node == *id && row.enabled)
        }) else {
            return false;
        };
        let revealed = open.layout.reveal_menu_target(next);
        if open.focused != Some(next) || revealed {
            open.focused = Some(next);
            open.revision += 1;
            self.executor.notify();
        }
        true
    }

    /// Whether a surface of the top layer (a popover's, a menu's) is open over the page: nothing under it is the
    /// agent's to scroll clear of a sticky box (`clear_of_sticky`).
    pub(super) fn surface_open(&self) -> bool {
        self.top.open.is_some()
    }

    /// Whether `id` is a row of the open surface, by its authored node: it
    /// shows in the surface's window, so the agent's `reveal` has nothing
    /// to scroll into view before a tap on it.
    pub(super) fn surface_row(&self, id: ViewId) -> bool {
        (self.top.open.as_ref())
            .is_some_and(|open| open.layout.targets.iter().any(|t| t.node == id))
    }

    pub(super) fn queue_surface_closed(&mut self, key: NodeKey, modal: bool) {
        self.queue_toggle(key, false);
        if modal
            && self
                .host
                .kernel()
                .node_by_key(key)
                .is_some_and(|n| n.props.str(PropId::SemanticTag) == Some("dialog"))
        {
            self.top.closes.push(key);
        }
    }

    pub(super) fn queue_toggle(&mut self, key: NodeKey, open: bool) {
        if let Some((_, _, new)) = self.top.toggles.iter_mut().find(|(k, _, _)| *k == key) {
            *new = open;
        } else {
            self.top.toggles.push((key, !open, open));
        }
    }

    pub(super) fn dispatch_toggles(&mut self) {
        for key in std::mem::take(&mut self.top.closes) {
            let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
                continue;
            };
            if let Some(error) = self
                .host
                .dispatch_at(id, Event::Close, self.host.now())
                .or(self.after_commit())
            {
                self.host.log(error);
            }
        }
        for (key, old_open, new_open) in std::mem::take(&mut self.top.toggles) {
            let Some(node) = self.host.kernel().node_by_key(key) else {
                continue;
            };
            if node.props.str(PropId::Popover).is_none()
                || !self
                    .host
                    .runner()
                    .handlers_of(node.id)
                    .contains(&EventKind::Toggle)
            {
                continue;
            }
            let id = node.id;
            if let Some(error) = self
                .host
                .dispatch_at(id, Event::Toggle { old_open, new_open }, self.host.now())
                .or(self.after_commit())
            {
                self.host.log(error);
            }
        }
    }

    /// Before the shell is told: an open surface whose node is gone, whose
    /// route no longer shows or whose rows are no longer its shape closes,
    /// running nothing; one that says something else, or is shown under
    /// another colour or type preference or window, is measured again. A
    /// manual select waiting aside is checked too (`sync_aside`).
    pub(super) fn sync_surface(&mut self) {
        self.sync_aside();
        let Some(open) = &self.top.open else {
            return;
        };
        let (key, pop, kind, read, select_list, popover) = (
            open.key,
            open.node,
            open.kind,
            open.epoch,
            open.select_list,
            open.popover,
        );
        let kernel = self.host.kernel();
        let epoch = kernel.epoch();
        let node = kernel.node_by_key(key).filter(|node| node.id == pop);
        let shows = node.is_some_and(|node| {
            if select_list {
                self.select_list_allowed(pop)
            } else {
                !node
                    .parent
                    .is_some_and(|parent| self.host.route_visibility(parent).1)
                    && (popover.is_none() || exact_kernel::PopoverKind::of(&node) == popover)
            }
        });
        let plan = match (shows, epoch == read) {
            (false, _) => None,
            (true, true) => Some(open.plan.clone()),
            (true, false) => self
                .surface_plan(pop, open.mode())
                .filter(|plan| matches!(plan, Plan::Alert { .. }) == (kind == SurfaceKind::Alert)),
        };
        let Some(plan) = plan else {
            let now = self.host.now();
            self.close_surface(now);
            return;
        };
        let inputs = self.surface_inputs(pop);
        let anchor = self.surface_anchor();
        let palette = self.colors.revision();
        let again = (self.top.open.as_ref())
            .is_some_and(|o| plan != o.plan || inputs != o.inputs || palette != o.palette);
        let layout = again.then(|| self.measure_surface(&plan, pop, &inputs));
        let warn_radius = layout.as_ref().is_some_and(|l| l.non_uniform_radius)
            && !(self.top.open.as_ref()).is_some_and(|o| o.layout.non_uniform_radius);
        if warn_radius {
            self.host.log("menu border-radius: Android PopupWindow honors only one uniform circular radius; keeping 4 dp");
        }
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        open.epoch = epoch;
        if let Some(mut layout) = layout {
            if let Some((offset, _)) = open.layout.menu_scroll() {
                layout.scroll_content(offset);
            }
            let same_targets = open.layout.same_targets(&layout);
            // The focus follows its row's node, not its index.
            let focused = (open.focused).and_then(|i| open.layout.targets.get(i).map(|t| t.node));
            open.layout = layout;
            (open.plan, open.inputs, open.palette) = (plan, inputs, palette);
            if !same_targets {
                (open.pressed, open.ripple, open.hovered, open.drag) = (None, None, None, None);
            }
            let targets = &open.layout.targets;
            open.focused = focused.and_then(|node| targets.iter().position(|t| t.node == node));
            if !same_targets {
                if let Some(index) = open.focused {
                    open.layout.reveal_menu_target(index);
                }
            }
            open.revision += 1;
            open.measured = open.revision;
        }
        if anchor != open.anchor {
            open.anchor = anchor;
            open.revision += 1;
        }
        self.place_surface();
        self.report_top_layer();
    }

    fn place_surface(&mut self) {
        let (window, margins) = self.surface_window();
        let scale = self.brush.scale;
        let area_menu = self.top.open.as_ref().and_then(|open| {
            if open.kind != SurfaceKind::Menu
                || open.detached
                || open.select_list
                || open.point.is_some()
                || open.invoker.is_none()
            {
                return None;
            }
            let k = self.host.kernel();
            let node = k.node_by_key(open.key)?;
            let style = node.placed_style(exact_kernel::StyleMask::INHERITED);
            (style.position_area != exact_kernel::PositionArea::None)
                .then(|| (style, k.env_of(node.id), k.document_direction()))
        });
        let safe_y = if self.top.overlay.enabled {
            (0.0, 0.0)
        } else {
            self.window()
                .map(|w| (w.bars[0].max(w.cutout[0]), w.bars[2].max(w.cutout[2])))
                .unwrap_or((0.0, 0.0))
        };
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        let (at, origin) = match open.kind {
            SurfaceKind::Alert if self.top.overlay.enabled => (
                (
                    (window.0 - open.layout.size.0).max(0.) / 2.,
                    (window.1 - open.layout.size.1).max(0.) / 2.,
                ),
                0,
            ),
            SurfaceKind::Alert => ((0.0, 0.0), 0),
            SurfaceKind::Menu if open.detached => ((0.0, 0.0), 0),
            SurfaceKind::Menu => {
                let at = if let Some((style, env, dir)) = area_menu {
                    area::menu_origin(
                        &style,
                        &env,
                        dir,
                        open.anchor,
                        open.layout.size,
                        window,
                        safe_y,
                        &mut open.placement,
                    )
                } else {
                    open.placement = area::History::default();
                    let direction = if self.top.overlay.enabled {
                        exact_kernel::Direction::Ltr
                    } else {
                        open.inputs.direction
                    };
                    look::place(open.anchor, open.layout.size, window, margins, direction)
                };
                (at, look::origin(open.anchor, at, open.layout.size))
            }
        };
        let px = |v: f32| (v * scale).round() as i32;
        let frame = [
            px(at.0),
            px(at.1),
            px(open.layout.size.0),
            px(open.layout.size.1),
        ];
        if (frame, scale, origin) != (open.frame, open.scale, open.origin) {
            (open.frame, open.scale, open.origin) = (frame, scale, origin);
            open.revision += 1;
        }
    }

    /// Report the shell's frame in viewport points and whether it opened
    /// modally. A popover leaves the document reachable to structural reads.
    /// Native alerts, as on Apple, report no authored geometry, and a
    /// select's menu is no authored node's.
    /// Frames go in the order they paint and are hit, the topmost last.
    pub(super) fn report_top_layer(&mut self) {
        let over = (self.top.open.as_ref()).filter(|o| !o.modal && !o.detached);
        let ([mut frames, above], mut modal) = self.alert_top_layer_frames(over.map(|o| o.order));
        if let Some(open) = self.top.open.as_ref().filter(|o| !self.is_select(o.node)) {
            let rect = match open.kind {
                SurfaceKind::Alert => [0.0; 4],
                // In its host's window, which the page's points do not reach.
                SurfaceKind::Menu if open.detached => [0.0; 4],
                SurfaceKind::Menu => {
                    let [px, py, ..] = self.chrome().frame;
                    let [x, y, w, h] = open.frame.map(|v| f64::from(v) / f64::from(open.scale));
                    [x - f64::from(px), y - f64::from(py), w, h]
                }
            };
            if open.modal {
                modal = Some(frames.len());
            }
            frames.push((open.node, rect, None));
        }
        frames.extend(above);
        self.host.runner_mut().top_layer_frames(&frames, modal);
    }

    /// The open surface as the shell is told it: its frame in the window
    /// and its picture, recorded by the shell's painter.
    fn surface_statement(&mut self) -> Option<Surface> {
        let text = self.text.clone();
        let open = self.top.open.as_ref()?;
        let scale = open.scale;
        let layout = &open.layout;
        let (now, still) = self.surface_clock();
        let feedback = look::Feedback {
            pressed: open.pressed.map(|p| p.0),
            focused: open.focused,
            hovered: open.hovered,
            ripple: open
                .ripple
                .map(|(index, ripple)| (index, ripple, now, still)),
        };
        let painter = self.top.painter.as_mut()?;
        let stream = painter.record(layout.size, scale, &mut |backend| {
            layout.paint(backend, &mut text.borrow_mut(), feedback)
        });
        let manual = self.manual_surface();
        let cancellable = match &open.plan {
            Plan::Alert { cancellable, .. } => *cancellable,
            Plan::Menu { .. } => !manual,
        };
        Some(Surface {
            serial: open.serial,
            kind: Some(open.kind),
            flags: u32::from(cancellable)
                | u32::from(open.outside() && !manual) << 1
                | open.origin << 2,
            frame: open.frame,
            shape: (layout.radius * scale, layout.elevation * scale),
            stream,
        })
    }

    /// Tell the shell the top layer's surface when it is not what it was
    /// last told: the one it shows closed, another opened, or the one open
    /// changed its picture or its place. Queued with the shell's other
    /// statements (`tell_shell`), on the one channel out.
    pub(super) fn tell_surface(&mut self) {
        if self.top.painter.is_none() {
            return;
        }
        self.sync_surface();
        self.ripple_surface();
        let now = self
            .top
            .open
            .as_ref()
            .map(|open| (open.serial, open.revision));
        if now == self.top.told {
            return;
        }
        let gone = self
            .top
            .told
            .filter(|told| now.map(|n| n.0) != Some(told.0));
        if let Some((serial, _)) = gone {
            self.queue(Request::Surface(Surface {
                serial,
                kind: None,
                flags: 0,
                frame: [0; 4],
                shape: (0.0, 0.0),
                stream: Vec::new(),
            }));
        }
        if let Some(surface) = self.surface_statement() {
            self.queue(Request::Surface(surface));
        }
        self.top.told = now;
    }

    /// The host's clock, and whether motion is removed, for a surface's ripple.
    fn surface_clock(&self) -> (f64, bool) {
        let still = self.host.runner().viewport().preferences.reduced_motion;
        (self.host.now(), still)
    }

    /// A surface's ripple moves on: its picture is made again at each new
    /// instant of the clock while it moves, once more at rest, and once
    /// gone without it, as a bar's is (`bars.rs`).
    fn ripple_surface(&mut self) {
        let (now, still) = self.surface_clock();
        let Some(open) = self.top.open.as_mut() else {
            return;
        };
        let Some((_, ripple)) = open.ripple else {
            return;
        };
        let told = open.rippled;
        if ripple.gone(now, still) {
            open.ripple = None;
            open.revision += 1;
        } else if told != Some(now)
            && (ripple.moving(now, still) || told.is_none_or(|t| ripple.moving(t, still)))
        {
            open.rippled = Some(now);
            open.revision += 1;
        }
    }
}

#[cfg(test)]
#[path = "top_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "top_invocation_tests.rs"]
mod invocation_tests;

#[cfg(test)]
#[path = "top_section_tests.rs"]
mod section_tests;

#[cfg(test)]
#[path = "top_keep_tests.rs"]
mod keep_tests;
