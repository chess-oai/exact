//! The window a device's shell shows the page in, edge to edge (LLP 1115.001
//! D3.3, D3.4, D3.6): the shell tells its size and the raw insets the system
//! reports, and pads nothing itself. The presenter alone decides what they
//! mean, so no inset is applied twice:
//!
//! - **The viewport.** Under `viewport-fit="cover"` on the first root the
//!   page is laid out in the whole window and `env(safe-area-inset-*)`
//!   answers the system bars and the display cutout. Without it the page is
//!   laid out inside them and the four are zero, as a browser lays out a page
//!   that did not ask for the edges.
//! - **The keyboard.** A software keyboard ends the layout viewport at its
//!   top (`interactive-widget="resizes-content"`, the default on a phone as
//!   LLP 1116 D2 has it on iOS), where the bottom inset is the keyboard's and
//!   not the navigation bar's; the field being edited is then kept in view.
//!   `overlays-content` on the root lays nothing out again. The overlap is
//!   `layout.env["keyboard-inset-height"]` and `exactViewport().keyboardHeight`
//!   either way.
//! - **What the shell draws.** Where the page is in the window, the colour
//!   behind it and into the edges it keeps out of, and whether the scheme is
//!   dark, plus the status bar's independent icon appearance ([`Chrome`]).
//!
//! Desktop Linux has no shell that calls this: its viewport is the display,
//! and its insets stay zero.
use super::*;
#[path = "keyboard.rs"]
mod keyboard;

impl<D: DataSource> Presenter<D> {
    /// Settle any timers due at or before `at_ms` before adopting `at_ms` as a
    /// geometry commit's timestamp, so due timers observe the pre-resize state
    /// and start their transitions at their own due times.
    pub(super) fn geometry_clock(&mut self, at_ms: Option<f64>) -> Option<f64> {
        let t = at_ms.filter(|t| t.is_finite())?;
        if self.host.acts.sync_dispatch > 0 || self.host.acts.settling {
            return None;
        }
        if t > self.host.now() && self.host.timer_due_ms().is_some_and(|due| due <= t) {
            if let Some(error) = self.settling(|p| p.settle(t)) {
                self.host.log(error);
            }
        }
        Some(t)
    }

    /// Resize the viewport (and optionally update display scale atomically),
    /// returning `(committed, error)` so post-commit layout errors stay
    /// distinct from pre-commit refusals.
    pub(crate) fn resize_scaled_at(
        &mut self,
        width: f32,
        height: f32,
        scale: Option<f32>,
        at_ms: Option<f64>,
    ) -> (bool, Option<String>) {
        if let Some(s) = scale {
            if !s.is_finite() || s <= 0.0 {
                return (
                    false,
                    Some("display scale must be finite and positive".into()),
                );
            }
        }
        let at_ms = if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            self.geometry_clock(at_ms)
        } else {
            None
        };
        #[cfg(target_os = "android")]
        let prev_scale = self.brush.scale;
        #[cfg(target_os = "android")]
        let density_changed = scale.is_some_and(|s| {
            let changed = self.text.borrow_mut().set_advance_density(s);
            if changed {
                self.host.runner_mut().kernel_mut().remeasure_text();
            }
            changed
        });
        match self.host.resize_scaled_at(width, height, scale, at_ms) {
            crate::host::ViewOutcome::Refused(error) => {
                #[cfg(target_os = "android")]
                if density_changed {
                    self.text.borrow_mut().set_advance_density(prev_scale);
                    self.host.runner_mut().kernel_mut().remeasure_text();
                }
                (false, Some(error))
            }
            crate::host::ViewOutcome::Unchanged => (false, None),
            crate::host::ViewOutcome::Committed(layout_err) => {
                if let Some(s) = scale {
                    self.dirty |= self.brush.scale != s;
                    self.brush.scale = s;
                }
                let finish_err = self.finish_resize(width, height);
                (true, layout_err.or(finish_err))
            }
        }
    }

    /// Publish the size, scale, display mode, full-screen state and title-bar area of one native window frame.
    pub fn set_window_display(
        &mut self,
        viewport: (f32, f32),
        scale: f32,
        mode: exact_runner::viewport::DisplayMode,
        fullscreen: bool,
        area: Option<exact_kernel::Rect>,
    ) -> Option<String> {
        let at_ms = self.live_time();
        self.set_window_display_at(viewport, scale, mode, fullscreen, area, at_ms)
            .1
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn set_window_display_at(
        &mut self,
        (width, height): (f32, f32),
        scale: f32,
        mode: exact_runner::viewport::DisplayMode,
        fullscreen: bool,
        area: Option<exact_kernel::Rect>,
        at_ms: Option<f64>,
    ) -> (bool, Option<String>) {
        if !scale.is_finite() || scale <= 0.0 {
            return (
                false,
                Some("display scale must be finite and positive".into()),
            );
        }
        let at_ms = if width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0 {
            self.geometry_clock(at_ms)
        } else {
            None
        };
        let area_changed = self.host.kernel().env().titlebar_area != area;
        match self
            .host
            .set_window_display_at(width, height, scale, mode, fullscreen, area, at_ms)
        {
            crate::host::ViewOutcome::Refused(error) => (false, Some(error)),
            crate::host::ViewOutcome::Unchanged => (false, None),
            crate::host::ViewOutcome::Committed(layout_err) => {
                self.dirty |= area_changed || self.brush.scale != scale;
                self.brush.scale = scale;
                let finish_err = self.finish_resize(width, height);
                (true, layout_err.or(finish_err))
            }
        }
    }

    pub(super) fn finish_resize(&mut self, width: f32, height: f32) -> Option<String> {
        let geometry_changed = self.viewport != (width, height);
        self.field_reveal |= geometry_changed;
        self.dirty |= geometry_changed;
        self.viewport = (width, height);
        crate::desktop::surface(self.viewport, self.brush.scale, self.pointer);
        self.images.fit(self.viewport, self.brush.scale);
        if geometry_changed {
            self.collection.advance_all();
        }
        let error = self.after_commit();
        if error.is_none() {
            return self.retry_pending_device();
        }
        error
    }
}

/// A window's size and the system's insets on it, in points; each inset is
/// top, right, bottom, left.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Window {
    /// The window's width and height.
    pub size: (f32, f32),
    /// The status, navigation and caption bars.
    pub bars: [f32; 4],
    /// The display's cutout.
    pub cutout: [f32; 4],
    /// The software keyboard.
    pub keyboard: [f32; 4],
    /// The edges the system's own gestures start from (Back's sides, Home's
    /// bottom). An authored swipe yields the sides to them (D7.5,
    /// [`Presenter::in_gesture_edge`]).
    pub gestures: [f32; 4],
}

/// What the shell draws around the page, from [`Presenter::chrome`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Chrome {
    /// Where the page is in the window: x, y, width, height, in points.
    pub frame: [f32; 4],
    /// The colour behind the page and in the edges it is kept out of (RGBA):
    /// the first root's own background where it paints an opaque one, as a
    /// browser carries the root's background over the whole canvas; else the
    /// platform's surface for the scheme (`Canvas`, LLP 1115 D2).
    pub background: [u8; 4],
    /// Whether the page's scheme is dark.
    pub dark: bool,
    /// Light Android navigation icons, resolved independently of the status bar.
    pub navigation_light_icons: bool,
    /// Light status bar icons, resolved independently of the scheme (LLP 1105 D7).
    pub status_light_icons: bool,
    /// Whether the system bars give way to the page (`system-bars-hidden`,
    /// resolved as the style is).
    pub bars_hidden: bool,
}

/// What a software keyboard does to the page (`interactive-widget`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Keyboard {
    /// The layout viewport ends at its top.
    #[default]
    ResizesContent,
    ResizesVisual,
    /// Nothing is laid out again.
    Overlays,
}

/// What the presenter keeps of the window.
#[derive(Default)]
pub(super) struct State {
    pub(super) status_bar: status_bar::State,
    pub(super) window: Option<Window>,
    /// Pending display scale from a refused window report, retried with the window.
    pub(super) pending_scale: Option<f32>,
    pub(super) feature: Option<folding::Feature>,
    pub(super) has_hinge: bool,
    /// The page's frame in the window as last fitted.
    frame: Option<[f32; 4]>,
    /// The keyboard's overlap with the frame the page would have without it.
    pub(super) keyboard: f32,
    /// The software keyboard's depth at the window's bottom as its inset animation shows it now, points, while one runs
    /// (`Presenter::set_keyboard_progress`): what an owner's update reports (LLP 1123 D7); the page frame keeps the window's.
    pub(super) keyboard_progress: Option<f32>,
    /// Counts `Presenter::sync_owners` passes so `set_window` can sync owners when `fit_window`
    /// completes without an intervening sync.
    pub(super) owner_syncs: u64,
    /// The field to keep in view once the page has been painted in the
    /// viewport a keyboard left it ([`Presenter::reveal_owed`]).
    reveal: Option<ViewId>,
    /// The frame whose page holds the platform's focus (the Android
    /// reader's [`Presenter::reader_frame_focused`]): a keyboard that rises
    /// for a field in it keeps the frame in view.
    guest: Option<(ViewId, exact_kernel::NodeKey, u64)>,
    /// LLP 1039 D11: resting keyboard overlap reconciliation state.
    d11: keyboard::State,
}

impl<D: DataSource> Presenter<D> {
    /// The software keyboard's depth at the window's bottom as its inset animation shows it, points, while one runs, or
    /// `None` once it ends (LLP 1123 D7): each owner's update follows the keyboard as it moves, which the window's inset
    /// tells only at its ends; each owner clears or insets its progress immediately while the
    /// page frame keeps the window's.
    pub fn set_keyboard_progress(&mut self, depth: Option<f32>) {
        let next = depth.filter(|d| d.is_finite() && *d >= 0.0);
        if self.window.keyboard_progress == next {
            return;
        }
        self.window.keyboard_progress = next;
        if self.window.window.is_some() {
            self.sync_owners();
        }
    }

    /// The activity tells the feature and window together. After a real
    /// hinge is seen, the cover display also gets its fold from the device.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn folding_feature(&mut self, state: i32, axis: i32, bounds: [f32; 2]) {
        self.window.feature = (state != 0).then_some(folding::Feature {
            posture: if state == 2 {
                exact_runner::Posture::Folded
            } else {
                exact_runner::Posture::Continuous
            },
            axis,
            bounds,
        });
        self.window.has_hinge |= self.window.feature.is_some();
    }

    /// The shell's window and its insets, whenever either changes: the page
    /// is laid out in it again ([`Presenter::fit_window`]).
    pub fn set_window(&mut self, window: Window) -> Option<String> {
        let at_ms = self.live_time();
        self.set_window_at(window, None, at_ms).1
    }

    pub(super) fn set_window_at(
        &mut self,
        window: Window,
        scale: Option<f32>,
        at_ms: Option<f64>,
    ) -> (bool, Option<String>) {
        if let Some(s) = scale {
            if !s.is_finite() || s <= 0.0 {
                return (
                    false,
                    Some("display scale must be finite and positive".into()),
                );
            }
        }
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite() && *x >= 0.0);
        if !(window.size.0 > 0.0 && window.size.1 > 0.0)
            || !finite(&[window.size.0, window.size.1])
            || ![window.bars, window.cutout, window.keyboard, window.gestures]
                .iter()
                .all(|side| finite(side))
        {
            return (false, Some(format!("window refused: {window:?}")));
        }
        self.window.window = Some(window);
        if let Some(s) = scale {
            self.window.pending_scale = (s != self.brush.scale).then_some(s);
        }
        // A window that lays nothing out still changes what each owner reads of it, its keyboard first (D7)
        let synced = self.window.owner_syncs;
        let (committed, error) = self.fit_window_at(at_ms);
        let error = self.sync_owners_after(synced, error);
        if error.is_none() {
            return (committed, self.retry_pending_device());
        }
        (committed, error)
    }

    /// The window the shell last told, if it has told one.
    pub fn window(&self) -> Option<&Window> {
        self.window.window.as_ref()
    }

    /// The keyboard policy the first root declares for the window, for the kernel (LLP 1123 D7).
    /// The painted presenter has no separate visual viewport and resizes on `resizes-visual` (`window_policy`),
    /// so it reports `ResizesContent` there to match what the stage does.
    pub(super) fn window_keyboard_policy(&self) -> Option<exact_kernel::KeyboardPolicy> {
        self.window.window?;
        Some(match self.window_policy().1 {
            Keyboard::ResizesContent | Keyboard::ResizesVisual => {
                exact_kernel::KeyboardPolicy::ResizesContent
            }
            Keyboard::Overlays => exact_kernel::KeyboardPolicy::OverlaysContent,
        })
    }

    /// What the first root says of the window: whether the page covers it
    /// (`viewport-fit="cover"`), and what a keyboard does.
    fn window_policy(&self) -> (bool, Keyboard) {
        let kernel = self.host.kernel();
        let root = self.host.runner().roots().first().copied();
        let prop = |id| {
            root.and_then(|root| kernel.node(root))
                .and_then(|n| n.props.str(id))
        };
        let keyboard = match prop(PropId::InteractiveWidget) {
            Some("overlays-content") => Keyboard::Overlays,
            // `resizes-visual` (the page pans under a viewport that keeps
            // its size) needs a visual viewport this presenter does not
            // have: it resizes, which keeps the field in view the same.
            Some("resizes-visual") => Keyboard::ResizesVisual,
            _ => Keyboard::ResizesContent,
        };
        (prop(PropId::ViewportFit) == Some("cover"), keyboard)
    }

    /// A TV's screen may overscan its edges: Android TV keeps content 5% in
    /// from each (48 dp at the sides and 27 dp above and below its 960 × 540
    /// dp), as Apple TV's safe area keeps it in (LLP 1115.001.003 D7). The
    /// margin is the safe area's on a TV, and nothing elsewhere; top, right,
    /// bottom, left.
    pub(super) fn tv_margin(&self, (width, height): (f32, f32)) -> [f32; 4] {
        const MARGIN: f32 = 0.05;
        match self.device.as_ref().is_some_and(|d| d.tv) {
            true => [
                height * MARGIN,
                width * MARGIN,
                height * MARGIN,
                width * MARGIN,
            ],
            false => [0.0; 4],
        }
    }

    /// Lay the page out in the window the shell told, as the first root's
    /// `viewport-fit` and `interactive-widget` say now. The shell's host
    /// calls it before a paint as well, since a commit may have changed
    /// either; nothing happens when the page already fits, or on a host
    /// whose shell told no window.
    pub fn fit_window(&mut self) -> Option<String> {
        let at_ms = self.live_time();
        self.fit_window_at(at_ms).1
    }

    pub(crate) fn fit_window_at(&mut self, at_ms: Option<f64>) -> (bool, Option<String>) {
        let Some(window) = self.window.window else {
            return (false, None);
        };
        let (cover, policy) = self.window_policy();
        let overscan = self.tv_margin(window.size);
        let safe: [f32; 4] =
            std::array::from_fn(|i| window.bars[i].max(window.cutout[i]).max(overscan[i]));
        // LLP 1123 D1 rule 3: under `viewport-fit="auto"` with a primary
        // navigation container served by the shell's bars, the document covers
        // the whole window while `env()` stays 0; routes clear their own bands
        // and the session root exposes the window safe area as local insets.
        let wants_whole = self.has_bars()
            && self.host.kernel().has_prop(PropId::NavigationBack)
            && !self
                .host
                .kernel()
                .preorder_where(&self.host.roots(), |_, props| {
                    props.str(PropId::NavigationBack).is_some()
                })
                .is_empty();
        let whole = cover || wants_whole;
        let whole_auto = whole && !cover;
        let (mut frame, mut env, mut window_safe) = match whole {
            true => (
                [0.0, 0.0, window.size.0, window.size.1],
                if cover { safe } else { [0.0; 4] },
                safe,
            ),
            false => (
                [
                    safe[3],
                    safe[0],
                    (window.size.0 - safe[3] - safe[1]).max(1.0),
                    (window.size.1 - safe[0] - safe[2]).max(1.0),
                ],
                [0.0; 4],
                [0.0; 4],
            ),
        };
        // The keyboard's top edge in the window, and how much of the frame
        // it covers (or the agent's synthetic overlap, LLP 1039 D11).
        let top = window.size.1 - window.keyboard[2];
        let host_keyboard = match window.keyboard[2] > 0.0 {
            true => (frame[1] + frame[3] - top).clamp(0.0, frame[3]),
            false => 0.0,
        };
        let keyboard = self.keyboard_effective_overlap(host_keyboard);
        let unobscured_frame = frame;
        if keyboard > 0.0 && policy != Keyboard::Overlays {
            frame[3] = (frame[3] - keyboard).max(1.0);
            // The keyboard's edge has no inset of its own (the web's reading).
            env[2] = 0.0;
            window_safe[2] = 0.0;
        }
        // The bands an edge box's background reaches into (D3.7): none when the
        // document covers the window, and none at a keyboard's edge.
        let bands = match whole {
            true => [0.0; 4],
            false => [
                safe[0],
                safe[1],
                match keyboard > 0.0 && policy != Keyboard::Overlays {
                    true => 0.0,
                    false => safe[2],
                },
                safe[3],
            ],
        };
        let session_band = window_safe;
        let rose = keyboard > self.window.keyboard;
        let moved = self.window.keyboard != keyboard;
        let bands_moved = self.brush.bands != bands;
        let synced = self.window.owner_syncs;
        let scale = self.window.pending_scale.filter(|&s| s != self.brush.scale);
        // The size, the insets and the keyboard's overlap in one commit (LLP
        // 1039 D9): a reader of `height` and `keyboardHeight` never sees the
        // keys without the viewport they shrank, nor a rotation's insets
        // with the size before it.
        let size = (frame[2], frame[3]);
        let size = (size != self.viewport).then_some(size);
        let segments = self.window.has_hinge.then(|| {
            self.window
                .feature
                .map(|feature| {
                    feature.segments(
                        unobscured_frame,
                        frame[3],
                        policy == Keyboard::ResizesVisual,
                    )
                })
                .unwrap_or_default()
        });
        let (committed, mut error) = self.fit_view_at(
            size,
            scale,
            env,
            session_band,
            (window_safe, whole_auto),
            moved.then_some(keyboard),
            segments,
            at_ms,
            frame,
            bands,
        );
        if committed || error.is_none() {
            self.dirty |= self.window.frame != Some(frame) || moved || bands_moved;
            self.brush.bands = bands;
            self.window.frame = Some(frame);
            self.window.keyboard = keyboard;
            self.did_accept_keyboard_overlap(keyboard);
            if bands_moved && self.window.owner_syncs == synced {
                self.sync_owners();
            }
            // The shell's bars take their room of the page as it is now placed.
            error = error.or(self.fit_bars());
            // The field being edited stays above the keyboard, or the frame
            // whose page has the keyboard, as Apple's hosts reveal a frame whose
            // field became first responder. Where a picture is shown, the boxes
            // a reveal goes by are that picture's, painted before the keyboard
            // rose: the field is kept in view once the page has been painted in
            // its new viewport.
            let guest = (self.window.guest)
                .filter(|&(id, key, session)| self.live_frame(id, key, session))
                .map(|(id, ..)| id);
            if let Some(field) = guest.or(self.focus).filter(|_| rose) {
                match self.display.attached() {
                    true => self.window.reveal = Some(field),
                    false => self.keep_in_view(field, reveal::Cause::InsetAdjustment),
                }
            }
        }
        (committed, error)
    }

    /// The host told what changed of the view (`Host::set_view`), and the
    /// presenter follows a new size as [`Presenter::resize`] does; nothing
    /// when nothing changed.
    #[allow(clippy::too_many_arguments)]
    fn fit_view_at(
        &mut self,
        size: Option<(f32, f32)>,
        scale: Option<f32>,
        insets: [f32; 4],
        session_band: [f32; 4],
        bar_safe: ([f32; 4], bool),
        keyboard: Option<f32>,
        segments: Option<folding::Segments>,
        at_ms: Option<f64>,
        frame: [f32; 4],
        bands: [f32; 4],
    ) -> (bool, Option<String>) {
        let env = self.host.kernel().env();
        let bars = self.host.bars();
        let insets_moved = [env.top, env.right, env.bottom, env.left] != insets
            || self.host.kernel().session_band() != session_band
            || bars.window_safe != Some(bar_safe.0)
            || bars.whole_auto != bar_safe.1;
        let segments = segments.filter(|s| {
            s.fold != self.host.runner().viewport().fold
                || s.rects.as_ref().map_or(&[][..], |r| &r[..]) != env.segments
        });
        if size.is_none()
            && scale.is_none()
            && keyboard.is_none()
            && !insets_moved
            && segments.is_none()
        {
            self.window.pending_scale = None;
            return (false, None);
        }
        let at_ms = self.geometry_clock(at_ms);
        #[cfg(target_os = "android")]
        let prev_scale = self.brush.scale;
        #[cfg(target_os = "android")]
        let density_changed = scale.is_some_and(|s| {
            let changed = self.text.borrow_mut().set_advance_density(s);
            if changed {
                self.host.runner_mut().kernel_mut().remeasure_text();
            }
            changed
        });
        let segments = segments.map(|s| (s.fold, s.rects.map(Vec::from).unwrap_or_default()));
        let layout_err = match self.host.set_window_view_at(
            size,
            scale,
            Some(insets),
            Some(session_band),
            Some(bar_safe),
            keyboard,
            segments,
            at_ms,
        ) {
            crate::host::ViewOutcome::Unchanged => {
                self.window.pending_scale = None;
                return (false, None);
            }
            crate::host::ViewOutcome::Committed(err) => err,
            crate::host::ViewOutcome::Refused(e) => {
                #[cfg(target_os = "android")]
                if density_changed {
                    self.text.borrow_mut().set_advance_density(prev_scale);
                    self.host.runner_mut().kernel_mut().remeasure_text();
                }
                return (false, Some(e));
            }
        };
        // A cover can move content without changing the kernel's commit epoch.
        self.dirty = true;
        self.window.pending_scale = None;
        self.brush.bands = bands;
        self.window.frame = Some(frame);
        if let Some(s) = scale {
            self.brush.scale = s;
        }
        if let Some(size) = size {
            self.field_reveal = true;
            self.viewport = size;
            self.collection.advance_all();
        }
        if size.is_some() || scale.is_some() {
            crate::desktop::surface(self.viewport, self.brush.scale, self.pointer);
            self.images.fit(self.viewport, self.brush.scale);
        }
        let after = self.after_commit();
        (true, layout_err.or(after))
    }

    /// After a picture is shown: the field a keyboard rose under is kept in
    /// view by that picture's boxes, the first that have the port the
    /// keyboard left.
    // Only a host that shows pictures calls it (`display_complete`).
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", target_os = "android", test)),
        allow(dead_code)
    )]
    pub(super) fn reveal_owed(&mut self) {
        if let Some(field) = self.window.reveal.take() {
            self.keep_in_view(field, reveal::Cause::InsetAdjustment);
        }
    }

    /// A keyboard inset or deferred `scrollIntoView` waits for its target's picture.
    #[cfg(target_os = "linux")]
    pub(super) fn reveal_waits_for_picture(&self) -> bool {
        self.window.reveal.is_some() || !self.pending_scroll_reveals.is_empty()
    }

    /// The reader's or the host's web view for iframe `id` took the
    /// platform's focus (a field in its page did) or lost it, for this
    /// session and allocation.
    pub(crate) fn reader_frame_focused(
        &mut self,
        id: ViewId,
        key: exact_kernel::NodeKey,
        session: u64,
        focused: bool,
    ) {
        if focused && self.live_frame(id, key, session) {
            if !self.top_inert(id) {
                let now = self.host.now();
                self.dismiss_popovers_for(Some(id), now);
            }
            self.window.guest = Some((id, key, session));
            // Focused while the keyboard is already up (moving from a field to the frame's).
            if self.window.keyboard > 0.0 {
                self.keep_in_view(id, reveal::Cause::InsetAdjustment);
            }
        } else if !focused && self.window.guest == Some((id, key, session)) {
            self.window.guest = None;
        }
    }

    pub(super) fn live_frame(&self, id: ViewId, key: exact_kernel::NodeKey, session: u64) -> bool {
        session == self.brush.native_session
            && (self.host.kernel().node(id)).is_some_and(|node| {
                node.key == key && node.node_type == exact_kernel::NodeType::WebView
            })
    }

    pub(super) fn window_background(&self) -> [u8; 4] {
        let kernel = self.host.kernel();
        self.host
            .runner()
            .roots()
            .first()
            .and_then(|root| kernel.node(*root))
            .and_then(|n| {
                // The root's own accent and scheme, as the painted root reads them.
                let _accent = crate::paint::accent_scope(&n);
                n.style
                    .background_color
                    .map(|c| crate::paint::rgba(c.resolve(self.dark_at(n.id))))
            })
            .filter(|c| c[3] == 255)
            .unwrap_or_else(|| crate::paint::page_color(self.dark()))
    }

    /// What the shell draws around the page; on a host that told no window,
    /// the viewport at the origin.
    pub fn chrome(&self) -> Chrome {
        let _roles = self.host.runner().bind_roles(); // Its session's (LLP 1121 stage 5).
        let bars = self.status_bar();
        Chrome {
            frame: self
                .window
                .frame
                .unwrap_or([0.0, 0.0, self.viewport.0, self.viewport.1]),
            background: self.window_background(),
            dark: self.dark(),
            status_light_icons: bars.light_icons,
            navigation_light_icons: bars.navigation_light_icons,
            bars_hidden: bars.hidden,
        }
    }

    /// Whether a contact down at `x` (viewport points) starts in a side of
    /// the window the system's own gesture starts from: Back's, on a phone
    /// with gesture navigation. An authored swipe yields that edge to it
    /// (LLP 1115.001 D7.5; LLP 1057.001 precedence rule 1), by the width the
    /// system says it is: nothing on a phone with a button for Back, and
    /// nothing on a host whose shell told no window, where no system
    /// gesture starts from a side. (UIKit and the web yield a fixed width,
    /// `exact_motion::gesture::SWIPE_EDGE`.)
    pub(super) fn in_gesture_edge(&self, x: f32) -> bool {
        let Some(window) = self.window.window else {
            return false;
        };
        let at = self.page_origin().0 + x;
        at < window.gestures[3] || at >= window.size.0 - window.gestures[1]
    }

    /// Where the page's top left is in the window, points: (0, 0) where
    /// the shell told no window or the page covers it.
    pub(crate) fn page_origin(&self) -> (f32, f32) {
        self.window
            .frame
            .map_or((0.0, 0.0), |frame| (frame[0], frame[1]))
    }

    /// The software keyboard's top edge in page coordinates when open, or `None` when closed.
    pub(super) fn keyboard_top_in_page(&self) -> Option<f32> {
        if self.window.keyboard <= 0.0 {
            return None;
        }
        Some(match self.window_policy().1 {
            Keyboard::Overlays => (self.viewport.1 - self.window.keyboard).max(0.0),
            Keyboard::ResizesContent | Keyboard::ResizesVisual => self.viewport.1,
        })
    }

    /// `layout.env`'s insets (LLP 1012 §1): the four safe-area insets the
    /// kernel resolves `env()` with, and the keyboard's overlap.
    pub(super) fn env_insets(&self) -> [f32; 5] {
        let env = self.host.kernel().env();
        [
            env.top,
            env.right,
            env.bottom,
            env.left,
            self.window.keyboard,
        ]
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
