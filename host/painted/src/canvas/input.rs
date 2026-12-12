//! A driver's scroll steps and the reader's touches (LLP 1076 §3.3): a
//! driver's scroll moves the feed (a finger's is `scroll.rs`), and a touch
//! is the presenter's pointer at the view's pixels. Each touch says what touched (LLP 1115.001 D7.4): this entry is
//! where a finger is told from a mouse, while desktop Linux's own inputs
//! (evdev, VNC) remain a mouse and painted agent contacts default to a finger unless `mouse: true`.

#[cfg(target_os = "android")]
use super::{CanvasHost, Section};
use crate::presenter::{pointer, PointerKind, Presenter};
use exact_kernel::{Cursor, NodeType};
use exact_runner::DataSource;

/// High bits on Android's `tool` carry arrival-time `isPrimary` (bit 8 known, bit 9 primary).
pub(crate) fn decode_tool(tool: i32) -> (i32, Option<bool>) {
    (
        tool & 0xff,
        (tool & 0x100 != 0).then_some(tool & 0x200 != 0),
    )
}

/// What touched, by Android's tool type: a mouse (3) is a mouse, a stylus
/// or its eraser (2, 4) a pen, and anything else a finger.
pub(super) fn pointer_kind(tool: i32) -> PointerKind {
    pointer::tool_device(decode_tool(tool).0).unwrap_or(PointerKind::Touch)
}

/// Translate one Android touch sample (physical pixels and Android's tool type)
/// into presenter input: 0 down, 1 up, 2 move, 3 cancel, 4 long press,
/// 6 stylus hover, 7 stylus proximity exit. The pointer that hovers the view is
/// told of it next ([`Hovering::touched`]).
pub(crate) fn deliver_touch<D: DataSource>(
    p: &mut Presenter<D>,
    hovering: &mut Hovering,
    scale: f32,
    action: i32,
    point: (f32, f32),
    tool: i32,
    (now, at, at_ns): (f64, f64, i64),
    crossing: Option<i32>,
) -> ((f32, f32), Result<(), String>) {
    debug_assert!(scale.is_finite() && scale > 0.0);
    let (raw, primary) = decode_tool(tool);
    let kind = pointer::tool_device(raw);
    let (x, y) = (point.0 / scale, point.1 / scale);
    if kind == Some(PointerKind::Pen) {
        p.pointers.android_pen_sample(action, at_ns);
    }
    if matches!(action, 6 | 7) {
        debug_assert_eq!(kind, Some(PointerKind::Pen));
        return ((x, y), p.pen_hover((action == 6).then_some((x, y)), now));
    }
    let resolved = kind.unwrap_or(PointerKind::Touch);
    p.set_pointer_kind(resolved);
    p.pointers.down_primary = (action == 0).then_some(primary).flatten();
    let r = if matches!(action, 1 | 2) {
        p.transform_finger((u64::MAX, (x, y)), None, action, now, at)
    } else {
        Ok(false)
    }
    .and_then(|took| {
        if took {
            Ok(())
        } else {
            p.reader_touch_with_crossing(
                action,
                (x, y),
                pointer::tool_label(raw),
                (now, at),
                crossing.filter(|_| raw != 3),
            )
        }
    });
    p.pointers.down_primary = None;
    let hovered = hovering.touched(p, scale, action, resolved, now);
    ((x, y), r.and(hovered))
}

/// Which Android view owns the resting hover pointer.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HoverTarget {
    Page,
    Surface(u32),
    Bar(i32),
}

/// The mouse, or the pen above the screen, that the reader's views hear
/// hover apart from their contacts (Android's hover events), and the pointer
/// icon they show for it.
#[derive(Default)]
pub(super) struct Hovering {
    /// What rests over the page or a pane and where in its pixels; `None`
    /// once it left, while a press of its own is down, and once a pen
    /// touched the screen. Keeping the target prevents an out-of-order
    /// cross-window hover exit from clearing a newer window's hover.
    resting: Option<(HoverTarget, PointerKind, (f32, f32))>,
    /// Display scale of the last hover/follow turn, for resolving pane points.
    scale: f32,
    /// The `PointerIcon` type the views were last given; `None`: their own.
    given: Option<i32>,
    /// A hover, a contact or a paint came since the views were last asked:
    /// the pointer, or what is under it, may have moved.
    stale: bool,
}

impl Hovering {
    /// The mouse, or a pen above the screen (`pen`), hovers the page at the
    /// window's pixels, or left it (`None`): the presenter hovers the page's
    /// point there ([`Presenter::pointer_hover`]).
    pub(super) fn hover<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        scale: f32,
        pen: bool,
        at: Option<(f32, f32)>,
        now: f64,
        at_ns: i64,
    ) -> Result<(), String> {
        self.hover_in(HoverTarget::Page, p, scale, pen, at, now, at_ns)
    }

    /// A mouse or pen hovering the window of surface `serial`, in pixels from
    /// its top left, or leaving it (`None`).
    #[cfg(any(target_os = "android", test))]
    pub(super) fn surface_hover<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        scale: f32,
        serial: u32,
        pen: bool,
        at: Option<(f32, f32)>,
        now: f64,
        at_ns: i64,
    ) -> Result<(), String> {
        self.hover_in(HoverTarget::Surface(serial), p, scale, pen, at, now, at_ns)
    }

    /// A mouse or pen hovering bar `which`, in pixels from its top left, or
    /// leaving it (`None`).
    #[cfg(any(target_os = "android", test))]
    pub(super) fn bar_hover<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        scale: f32,
        which: i32,
        pen: bool,
        at: Option<(f32, f32)>,
        now: f64,
        at_ns: i64,
    ) -> Result<(), String> {
        self.hover_in(HoverTarget::Bar(which), p, scale, pen, at, now, at_ns)
    }

    fn hover_in<D: DataSource>(
        &mut self,
        target: HoverTarget,
        p: &mut Presenter<D>,
        scale: f32,
        pen: bool,
        at: Option<(f32, f32)>,
        now: f64,
        at_ns: i64,
    ) -> Result<(), String> {
        debug_assert!(scale.is_finite() && scale > 0.0);
        debug_assert!(at.is_none_or(|(x, y)| x.is_finite() && y.is_finite()));
        self.scale = scale;
        let kind = if pen {
            PointerKind::Pen
        } else {
            PointerKind::Mouse
        };
        #[cfg(any(target_os = "android", test))]
        if pen {
            p.pointers
                .android_pen_sample(if at.is_some() { 6 } else { 7 }, at_ns);
        }
        #[cfg(not(any(target_os = "android", test)))]
        let _ = at_ns;
        if at.is_none() {
            // A cross-window exit arriving after the new window's enter must not clear the new target.
            if self.resting.is_some_and(|(cur, _, _)| cur != target) {
                return Ok(());
            }
            self.resting = None;
            self.stale = true;
            return match target {
                HoverTarget::Page => p.pointer_hover(kind, None, now),
                #[cfg(any(target_os = "android", test))]
                HoverTarget::Surface(serial) => p.surface_hover(serial, kind, None, now),
                #[cfg(any(target_os = "android", test))]
                HoverTarget::Bar(which) => p.bar_hover(which, kind, None, now),
                #[cfg(not(any(target_os = "android", test)))]
                HoverTarget::Surface(_) | HoverTarget::Bar(_) => Ok(()),
            };
        }
        let point = at.unwrap();
        #[cfg(any(target_os = "android", test))]
        if let HoverTarget::Surface(serial) = target {
            if p.surface().map(|s| s.serial) != Some(serial) {
                return Ok(());
            }
        }
        if let Some((prev, _, _)) = self.resting.filter(|(prev, _, _)| *prev != target) {
            match prev {
                HoverTarget::Page => {
                    let _ = p.hover_at(None, now);
                }
                #[cfg(any(target_os = "android", test))]
                HoverTarget::Surface(serial) => p.clear_surface_hover(serial),
                #[cfg(any(target_os = "android", test))]
                HoverTarget::Bar(which) => p.clear_bar_hover(which),
                #[cfg(not(any(target_os = "android", test)))]
                HoverTarget::Surface(_) | HoverTarget::Bar(_) => {}
            }
        }
        self.resting = Some((target, kind, point));
        self.stale = true;
        match target {
            HoverTarget::Page => p.pointer_hover(kind, Some(page_point(p, scale, point)), now),
            #[cfg(any(target_os = "android", test))]
            HoverTarget::Surface(serial) => {
                p.surface_hover(serial, kind, Some((point.0 / scale, point.1 / scale)), now)
            }
            #[cfg(any(target_os = "android", test))]
            HoverTarget::Bar(which) => {
                p.bar_hover(which, kind, Some((point.0 / scale, point.1 / scale)), now)
            }
            #[cfg(not(any(target_os = "android", test)))]
            HoverTarget::Surface(_) | HoverTarget::Bar(_) => Ok(()),
        }
    }

    /// A surface event ran (`CanvasHost::surface`): clear resting hover on a
    /// non-mouse press, dismissal or close, and mark the pointer icon stale.
    #[cfg(any(target_os = "android", test))]
    pub(super) fn surface_changed<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        serial: u32,
        what: i32,
        tool: i32,
    ) {
        self.stale = true;
        let Some((HoverTarget::Surface(cur), _, _)) = self.resting else {
            return;
        };
        if cur != serial {
            return;
        }
        let clear = (what == 0 && pointer_kind(tool) != PointerKind::Mouse)
            || what == crate::presenter::top::event::DISMISSED
            || what == crate::presenter::top::event::REFUSED
            || p.surface().map(|s| s.serial) != Some(serial);
        if clear {
            self.resting = None;
        }
    }

    /// A bar touch ran (`CanvasHost::bar`): clear resting hover on a non-mouse
    /// press and mark the pointer icon stale.
    #[cfg(any(target_os = "android", test))]
    pub(super) fn bar_changed(&mut self, which: i32, what: i32, tool: i32) {
        self.stale = true;
        if what == 0
            && pointer_kind(tool) != PointerKind::Mouse
            && self
                .resting
                .is_some_and(|(target, _, _)| target == HoverTarget::Bar(which))
        {
            self.resting = None;
        }
    }

    /// A contact by `kind`, `action` as [`deliver_touch`]'s, which the
    /// presenter heard. It ends only its own pointer's rest: the mouse's
    /// press is the presenter's own pointer until Android hovers it again
    /// after the release, and a pen on the screen hovers no more. A cancel
    /// of the mouse's press is the shell taking it (a scroll, a hosted
    /// view), so the mouse hovers nothing until then, as a browser's pointer
    /// leaves after `pointercancel`. A finger or a pen leaves the mouse
    /// where it rests, which hovers once both its contact ended and the
    /// shell said the touch let go ([`Self::touching`]), in either order:
    /// the reader holds a touch's later events behind its down's hit reply,
    /// but not its word that the touch let go.
    fn touched<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        scale: f32,
        action: i32,
        kind: PointerKind,
        now: f64,
    ) -> Result<(), String> {
        if self
            .resting
            .is_some_and(|(target, resting, _)| target == HoverTarget::Page && resting == kind)
        {
            self.resting = None;
        }
        self.stale = true;
        match (kind, action) {
            (PointerKind::Mouse, 3) => p.pointer_hover(kind, None, now),
            (PointerKind::Touch | PointerKind::Pen, 1 | 3) => {
                self.follow(p, scale);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The shell says a touch by `kind` came down on the view (`Some`), or
    /// that the last one let go (`None`), whoever it gives the touch to (a
    /// scroll, a field, a hosted view; [`Presenter::set_touching`]). A
    /// finger or a pen ends the hover of the pointer resting there, as one
    /// the presenter hears does; the mouse's own press keeps it. Once the
    /// touch let go, what rests there hovers ([`Self::follow`]). Whether a
    /// turn is wanted: for the hover that ended, a replacement the touch
    /// held, or a pointer resting there.
    pub(super) fn touching<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        scale: f32,
        down: Option<PointerKind>,
        now: f64,
    ) -> bool {
        let waiting = p.set_touching(down.is_some());
        let Some(kind) = down else {
            self.follow(p, scale);
            return waiting || self.resting.is_some();
        };
        let Some((HoverTarget::Page, resting, _)) =
            self.resting.filter(|_| kind != PointerKind::Mouse)
        else {
            return waiting;
        };
        self.stale = true;
        if let Err(e) = p.pointer_hover(resting, None, now) {
            p.host_mut().log(e);
        }
        true
    }

    /// After a paint, or once a touch let go: the presenter hovers what
    /// rests over the view or pane under it now ([`Presenter::pointer_rest`]),
    /// else follows its own pointer, an agent's ([`Presenter::follow_pointer`]).
    pub(super) fn follow<D: DataSource>(&mut self, p: &mut Presenter<D>, scale: f32) {
        self.scale = scale;
        match self.resting {
            Some((HoverTarget::Page, kind, at)) => p.pointer_rest(kind, page_point(p, scale, at)),
            #[cfg(any(target_os = "android", test))]
            Some((HoverTarget::Surface(serial), kind, (x, y))) => {
                let now = p.host().now();
                if p.surface().map(|s| s.serial) == Some(serial) {
                    if let Err(e) = p.surface_hover(serial, kind, Some((x / scale, y / scale)), now)
                    {
                        p.host_mut().log(e);
                    }
                } else {
                    self.resting = None;
                    if let Some(e) = p.hover_at(None, now) {
                        p.host_mut().log(e);
                    }
                }
            }
            #[cfg(any(target_os = "android", test))]
            Some((HoverTarget::Bar(which), kind, (x, y))) => {
                let now = p.host().now();
                if let Err(e) = p.bar_hover(which, kind, Some((x / scale, y / scale)), now) {
                    p.host_mut().log(e);
                }
            }
            #[cfg(not(any(target_os = "android", test)))]
            Some((HoverTarget::Surface(_) | HoverTarget::Bar(_), _, _)) => {}
            None => p.follow_pointer(),
        }
        self.stale = true;
    }

    /// The icon for the views to show, once it differs from what they were
    /// last given: `Some(None)` for the platform's own.
    pub(super) fn icon<D: DataSource>(&mut self, p: &mut Presenter<D>) -> Option<Option<i32>> {
        if let Some((HoverTarget::Surface(serial), _, _)) = self.resting {
            if p.surface().map(|s| s.serial) != Some(serial) {
                self.resting = None;
                self.stale = true;
            }
        }
        if !std::mem::take(&mut self.stale) {
            return None;
        }
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let icon = match self.resting {
            #[cfg(any(target_os = "android", test))]
            Some((HoverTarget::Surface(serial), _, (x, y))) => {
                pointer_icon(p.surface_cursor(serial, (x / scale, y / scale)))
            }
            #[cfg(any(target_os = "android", test))]
            Some((HoverTarget::Bar(which), _, (x, y))) => {
                pointer_icon(p.bar_cursor(which, (x / scale, y / scale)))
            }
            _ => p.hover_point().and_then(|(x, y)| icon_at(p, x, y)),
        };
        if icon == self.given {
            return None;
        }
        self.given = icon;
        Some(icon)
    }
}

/// The page's point, in points, under a point of the window in pixels, as
/// the page is placed in the window now.
fn page_point<D: DataSource>(p: &Presenter<D>, scale: f32, (x, y): (f32, f32)) -> (f32, f32) {
    let (left, top) = p.page_origin();
    (x / scale - left, y / scale - top)
}

/// The `PointerIcon` type for the CSS `cursor` at a viewport point, or
/// `None` for the view's own. A view the reader hosts under the page (a
/// frame's WebView, a module's view) then shows its own there, as an
/// iframe's document sets the cursor over it.
fn icon_at<D: DataSource>(p: &mut Presenter<D>, x: f32, y: f32) -> Option<i32> {
    let hosted = p
        .hit(x, y)
        .and_then(|id| p.host().kernel().node(id))
        .is_some_and(|n| matches!(n.node_type, NodeType::NativeView | NodeType::WebView));
    if hosted {
        return None;
    }
    pointer_icon(p.cursor_at(x, y))
}

/// Android's `PointerIcon` system type for a CSS `cursor` keyword (API 24,
/// <https://developer.android.com/reference/android/view/PointerIcon>), or
/// `None` for `auto`: the view then names no icon and Android's own shows,
/// a hosted field's I-beam or else the arrow. Where Android has no icon of
/// the keyword's own, its nearest: `progress` waits, `not-allowed` is
/// no-drop, `move` is all-scroll and a one-sided resize is its axis's
/// double arrow.
pub(super) fn pointer_icon(cursor: Cursor) -> Option<i32> {
    const NULL: i32 = 0;
    const ARROW: i32 = 1000;
    const CONTEXT_MENU: i32 = 1001;
    const HAND: i32 = 1002;
    const HELP: i32 = 1003;
    const WAIT: i32 = 1004;
    const CELL: i32 = 1006;
    const CROSSHAIR: i32 = 1007;
    const TEXT: i32 = 1008;
    const VERTICAL_TEXT: i32 = 1009;
    const ALIAS: i32 = 1010;
    const COPY: i32 = 1011;
    const NO_DROP: i32 = 1012;
    const ALL_SCROLL: i32 = 1013;
    const HORIZONTAL_DOUBLE_ARROW: i32 = 1014;
    const VERTICAL_DOUBLE_ARROW: i32 = 1015;
    const TOP_RIGHT_DIAGONAL_DOUBLE_ARROW: i32 = 1016;
    const TOP_LEFT_DIAGONAL_DOUBLE_ARROW: i32 = 1017;
    const ZOOM_IN: i32 = 1018;
    const ZOOM_OUT: i32 = 1019;
    const GRAB: i32 = 1020;
    const GRABBING: i32 = 1021;
    Some(match cursor {
        Cursor::Auto => return None,
        Cursor::None => NULL,
        Cursor::Default => ARROW,
        Cursor::ContextMenu => CONTEXT_MENU,
        Cursor::Pointer => HAND,
        Cursor::Help => HELP,
        Cursor::Progress | Cursor::Wait => WAIT,
        Cursor::Cell => CELL,
        Cursor::Crosshair => CROSSHAIR,
        Cursor::Text => TEXT,
        Cursor::VerticalText => VERTICAL_TEXT,
        Cursor::Alias => ALIAS,
        Cursor::Copy => COPY,
        Cursor::NoDrop | Cursor::NotAllowed => NO_DROP,
        Cursor::Move | Cursor::AllScroll => ALL_SCROLL,
        Cursor::EResize | Cursor::WResize | Cursor::EwResize | Cursor::ColResize => {
            HORIZONTAL_DOUBLE_ARROW
        }
        Cursor::NResize | Cursor::SResize | Cursor::NsResize | Cursor::RowResize => {
            VERTICAL_DOUBLE_ARROW
        }
        Cursor::NeResize | Cursor::SwResize | Cursor::NeswResize => TOP_RIGHT_DIAGONAL_DOUBLE_ARROW,
        Cursor::NwResize | Cursor::SeResize | Cursor::NwseResize => TOP_LEFT_DIAGONAL_DOUBLE_ARROW,
        Cursor::ZoomIn => ZOOM_IN,
        Cursor::ZoomOut => ZOOM_OUT,
        Cursor::Grab => GRAB,
        Cursor::Grabbing => GRABBING,
    })
}

/// [`CanvasHost::pointer_icon`]'s answer while the view shows the icon it
/// was last given (`0`, also the JVM default for an unshadowed `Int`).
#[cfg(any(target_os = "android", test))]
pub const ICON_UNCHANGED: i32 = 0;

/// [`CanvasHost::pointer_icon`]'s answer for `cursor: none` (`PointerIcon.TYPE_NULL`,
/// whose Android value `0` is reserved for [`ICON_UNCHANGED`]).
#[cfg(any(target_os = "android", test))]
pub(super) const ICON_HIDE: i32 = -2;

#[cfg(any(target_os = "android", test))]
pub(super) fn encode_pointer_icon(icon: Option<Option<i32>>) -> i32 {
    debug_assert!(icon.is_none_or(|t| t.is_none_or(|t| t >= 0)));
    match icon {
        None => ICON_UNCHANGED,
        Some(None) => -1,
        Some(Some(0)) => ICON_HIDE,
        Some(Some(t)) => t,
    }
}

#[cfg(target_os = "android")]
impl<D: DataSource + Default> CanvasHost<D> {
    /// A driver from outside (a benchmark's, a test's) scrolls the feed by
    /// `dy` pixels: the scroller a finger last moved, else what is under
    /// the viewport's center.
    pub fn scroll(&mut self, dy: f32) {
        let (x, y) = (self.viewport.0 / 2.0, self.viewport.1 / 2.0);
        let _s = Section::begin(c"exact scroll");
        self.driven();
        self.scroll_hold.note_scroll(self.prefetching);
        self.scrolled_at = self.now();
        self.travel.scrolled(dy / self.scale, self.scrolled_at);
        self.p.hold_collections(self.prefetching);
        // The feed: the scroller the first wheel at the centre took, moved
        // directly after (a nested list under the centre would take it).
        let moved = self
            .feed
            .is_some_and(|id| self.p.scroll_by(id, dy / self.scale));
        if !moved && self.feed.is_none() {
            self.p.wheel_at(x, y, 0.0, dy / self.scale);
            self.feed = self.p.last_wheel();
        }
        self.p.hold_collections(false);
    }

    /// Selection commands use the reader's pixel coordinates and return visible handle
    /// geometry, or the selected text for a clipboard or share action.
    #[cfg(target_os = "android")]
    pub fn reader_selection(&mut self, action: i32, x: f32, y: f32) -> Option<String> {
        let (now, scale) = (self.now(), self.scale);
        let reply = self.p.person(now, |p| {
            p.reader_select(action, x / scale, y / scale, scale)
        })?;
        Some(match reply {
            serde_json::Value::String(text) => text,
            geometry => geometry.to_string(),
        })
    }

    /// A touch (0 down, 1 up, 2 move, 3 cancel) at pixels, by Android's
    /// tool type `tool`: a mouse (3) is a mouse, a stylus or its eraser (2,
    /// 4) a pen, and anything else a finger. Action 4 is no new touch: the
    /// one that is down has been held still for the system's long-press
    /// time, which the reader measures; what names a context menu there
    /// takes it ([`crate::presenter::Presenter::long_press`]), and the
    /// touch then presses nothing when it lifts. `at_ns`: when it happened,
    /// the `MotionEvent`'s time (`CLOCK_MONOTONIC`, `SystemClock`'s
    /// uptime), or -1 for one the reader made itself.
    pub fn touch(
        &mut self,
        action: i32,
        x: f32,
        y: f32,
        tool: i32,
        at_ns: i64,
        crossing: i32,
    ) -> Option<[i32; 4]> {
        let _s = Section::begin(c"exact touch");
        if matches!(action, 6 | 7) {
            let now = self.now();
            let (_, result) = deliver_touch(
                &mut self.p,
                &mut self.hovering,
                self.scale,
                action,
                (x, y),
                tool,
                (now, now, at_ns),
                None,
            );
            if let Err(error) = result {
                self.p.host_mut().log(error);
            }
            return None;
        }
        if action == 5 {
            let now = self.now();
            let at = self.input_clock.android(false, at_ns, now);
            let (px, py) = (x / self.scale, y / self.scale);
            if self.p.record_pan_sample(px, py, at) {
                return None;
            }
            return self.touch(2, x, y, tool, at_ns, crossing);
        }
        let waited = self.p.waits_on_pair();
        self.scroll_hold.touch(action);
        self.force |= action != 2;
        if action != 2 && self.painted_once {
            self.p.slice_collections(self.feed, Some(0), 0.0);
            self.responding = true;
            self.lead = false;
            self.travel.stopped();
        }
        if action == 0 {
            self.p.pointers.other_fingers.clear();
        }
        let now = self.now();
        let at = self.input_clock.android(action == 0, at_ns, now);
        let scale = self.scale;
        let hovering = &mut self.hovering;
        let ((x, y), r) = self.p.person_if(now, action != 3, |p| {
            deliver_touch(
                p,
                hovering,
                scale,
                action,
                (x, y),
                tool,
                (now, at, at_ns),
                Some(crossing),
            )
        });
        self.touched(action, x, y, now, r);
        if waited {
            self.p.note_pair(self.scale);
        }
        if action == 1 {
            if let Some((id, velocity, [kx, ky])) = self.p.take_height_scroll_release() {
                return Some([
                    id as i32,
                    (velocity * self.scale).to_bits() as i32,
                    kx.to_bits() as i32,
                    ky.to_bits() as i32,
                ]);
            }
        }
        None
    }

    /// Whether a touch is down on the reader's view, said where Android
    /// delivers it and before the reader routes it, and what touched at its
    /// down (`tool`, as [`CanvasHost::touch`]'s)
    /// ([`crate::presenter::Presenter::set_touching`]). A finger or a pen
    /// ends the hover of the mouse resting there until it lets go
    /// ([`Hovering::touching`]). Whether a turn is wanted.
    pub fn touching(&mut self, on: bool, tool: i32) -> bool {
        let now = self.now();
        let down = on.then(|| pointer_kind(tool));
        self.hovering.touching(&mut self.p, self.scale, down, now)
    }

    /// A mouse or touchpad with no button down, or a pen above the screen
    /// (`pen`), moved over the view to (`x`, `y`), the window's pixels, or
    /// left it (`left`) ([`Hovering::hover`]).
    pub fn hover(&mut self, x: f32, y: f32, pen: bool, left: bool, at_ns: i64) {
        let _s = Section::begin(c"exact hover");
        let at = (!left).then_some((x, y));
        let now = self.now();
        if let Err(e) = self
            .hovering
            .hover(&mut self.p, self.scale, pen, at, now, at_ns)
        {
            self.p.host_mut().log(e);
        }
    }

    /// A mouse or pen hovering the window of surface `serial`, in pixels from
    /// its top left, or leaving it (`left`) ([`Hovering::surface_hover`]).
    pub fn surface_hover(
        &mut self,
        serial: u32,
        x: f32,
        y: f32,
        pen: bool,
        left: bool,
        at_ns: i64,
    ) {
        let _s = Section::begin(c"exact surface hover");
        self.end_scroll();
        let at = (!left).then_some((x, y));
        let now = self.now();
        if let Err(e) =
            self.hovering
                .surface_hover(&mut self.p, self.scale, serial, pen, at, now, at_ns)
        {
            self.p.host_mut().log(e);
        }
    }

    /// A mouse or pen hovering bar `which`, in pixels from its top left, or
    /// leaving it (`left`) ([`Hovering::bar_hover`]).
    pub fn bar_hover(&mut self, which: i32, x: f32, y: f32, pen: bool, left: bool, at_ns: i64) {
        let _s = Section::begin(c"exact bar hover");
        self.end_scroll();
        let at = (!left).then_some((x, y));
        let now = self.now();
        if let Err(e) = self
            .hovering
            .bar_hover(&mut self.p, self.scale, which, pen, at, now, at_ns)
        {
            self.p.host_mut().log(e);
        }
    }

    /// After a turn that painted: what the layout, a scroll, the tree or
    /// the page's place in the window moved under a resting mouse or pen
    /// is hovered ([`Hovering::follow`]), and its icon asked again. Hits
    /// read the boxes of the last paint, so a frame or a reader's scroll
    /// step that only moves that paint ([`CanvasHost::moved`]) has nothing
    /// new under the pointer; the paint that follows it, at most `MOVES`
    /// moves on and once the moves stop, has.
    pub(super) fn follow_hover(&mut self) {
        self.hovering.follow(&mut self.p, self.scale);
    }

    /// The `PointerIcon` type for the view to show under the mouse or pen
    /// over it, asked after each turn: -1 for the view's own, [`ICON_HIDE`]
    /// for `cursor: none` (`TYPE_NULL`), or [`ICON_UNCHANGED`] (0) while it
    /// shows what it was last given.
    pub fn pointer_icon(&mut self) -> i32 {
        encode_pointer_icon(self.hovering.icon(&mut self.p))
    }

    /// A finger past the touch's first (0 down, 1 up, 2 move, 3 cancel) at
    /// pixels, by Android's pointer `id`: the canvas holding the touch takes
    /// it first. A second finger can join a photo hold. Other recognizers
    /// keep their first contact, and an ordinary pending press is cancelled.
    /// `peer`: another finger down at that sample and where it was then (-1
    /// the touch's own; NaN none), so a pair moved in one sample is measured
    /// as one.
    #[allow(clippy::too_many_arguments)]
    pub fn finger(
        &mut self,
        action: i32,
        id: i32,
        x: f32,
        y: f32,
        tool: i32,
        at_ns: i64,
        peer: i32,
        primary: (f32, f32),
    ) {
        let _s = Section::begin(c"exact finger");
        // The reader waits on what a second finger makes of the touch.
        let waited = action == 0 || self.p.waits_on_pair();
        let now = self.now();
        let (raw, is_primary) = decode_tool(tool);
        let kind = pointer::tool_device(raw).unwrap_or(PointerKind::Touch);
        let scale = self.scale;
        let mut routed = false;
        let (took_force, cancel_primary) = self.p.person_if(now, action != 3, |p| {
            let taken = p.canvas_finger(id, action, x / scale, y / scale, now);
            if taken {
                return (false, false);
            }
            let pos = (x / scale, y / scale);
            let event = self.input_clock.android(false, at_ns, now);
            let fid = id as u64;
            let own = u64::try_from(peer).unwrap_or(u64::MAX);
            let first = (own, (primary.0 / scale, primary.1 / scale));
            let peer = primary.0.is_finite().then_some(first);
            let result = if action == 0 && raw != 1 {
                Ok(p.tracking_transform_pinch())
            } else {
                p.transform_finger((fid, pos), peer, action, now, event)
                    .and_then(|took| {
                        if !took && action == 0 && peer.is_some_and(|p| p.0 == u64::MAX) {
                            p.begin_transform_pinch(first, fid, pos, event)
                        } else {
                            Ok(took)
                        }
                    })
            };
            match result {
                Ok(false) => {
                    routed = true;
                    let took = pointer::android_finger(
                        p,
                        id,
                        action,
                        pos,
                        (kind, is_primary),
                        (now, at_ns),
                    );
                    if took {
                        (action != 2, false)
                    } else {
                        (
                            false,
                            action == 0 && !crate::presenter::pointer::has_primary(p),
                        )
                    }
                }
                Err(e) => {
                    p.host_mut().log(e);
                    (false, false)
                }
                _ => (false, false),
            }
        });
        self.force |= took_force;
        if cancel_primary {
            self.touch(3, x, y, 0, -1, 0);
        }
        if !routed && action == 0 && kind != PointerKind::Mouse {
            self.p.pointers.other_fingers.insert(id, kind);
        } else if !routed && matches!(action, 1 | 3) {
            self.p.pointers.other_fingers.remove(&id);
        }
        if waited {
            self.p.note_pair(self.scale);
        }
    }

    /// What became of the pair of fingers the reader waits on, once
    /// ([`crate::presenter::Presenter::note_pair`]).
    pub fn paired(&mut self) -> Option<Vec<i32>> {
        self.p.take_pair()
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
