//! Linux desktop window display service, `setBounds`, and `setAspectRatio`
//! (Wayland & X11, LLP 1178 D1).
//!
//! Pure Rust except for the `#[cfg(target_os = "linux")]` `winit` adapter so
//! X11 positioning/resizing, Wayland resize-only + positioning refusal,
//! aspect-ratio enforcement, and bounds animation are unit-tested on macOS too.

use crate::desktop_window::WindowBackend;
use exact_painted::desktop::{Displays, Pointer, Screen, Screens, WindowBounds, WindowBoundsError};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Animation duration for `setBounds(..., true)`, matching macOS and Windows.
pub(crate) const BOUNDS_ANIMATION_DURATION: Duration = Duration::from_millis(200);
/// Step interval while animating bounds.
pub(crate) const BOUNDS_STEP_INTERVAL: Duration = Duration::from_millis(16);

/// Message logged on Wayland when `setBounds` resizes without moving.
pub(crate) const WAYLAND_POSITION_REFUSED: &str =
    "Wayland prohibits global window positioning (NotSupportedError); applied size only";

/// Snapshot of one desktop monitor reported by winit.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct MonitorSnapshot {
    /// Physical top-left `[x, y]`.
    pub(crate) position: [i32; 2],
    /// Physical size `[width, height]`.
    pub(crate) size: [u32; 2],
    /// Output scale factor.
    pub(crate) scale: f64,
    /// Connector or monitor name, if known.
    pub(crate) name: String,
    /// Whether this monitor is the primary display.
    pub(crate) primary: bool,
    /// Whether this monitor currently holds the session window.
    pub(crate) current: bool,
}

/// Snapshot of the active Linux desktop window and its monitors.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DesktopSnapshot {
    /// Wayland or X11.
    pub(crate) backend: WindowBackend,
    /// Whether a mapped session window exists now (`false` while hidden under `keepRunning`).
    pub(crate) has_window: bool,
    /// Outer top-left in physical pixels (`None` on Wayland).
    pub(crate) outer_position: Option<[i32; 2]>,
    /// Inner top-left in physical pixels (`None` on Wayland).
    pub(crate) inner_position: Option<[i32; 2]>,
    /// Outer frame size in physical pixels.
    pub(crate) outer_size: [u32; 2],
    /// Inner client size in physical pixels.
    pub(crate) inner_size: [u32; 2],
    /// Window scale factor.
    pub(crate) scale: f64,
    /// Observed desktop monitors.
    pub(crate) monitors: Vec<MonitorSnapshot>,
}

impl DesktopSnapshot {
    /// Initial snapshot before a surface is created.
    pub(crate) fn empty(backend: WindowBackend) -> Self {
        Self {
            backend,
            has_window: false,
            outer_position: None,
            inner_position: None,
            outer_size: [0, 0],
            inner_size: [0, 0],
            scale: 1.0,
            monitors: Vec::new(),
        }
    }
}

type Watcher = (String, Box<dyn Fn() + Send>);

/// `exact_painted::desktop::Displays` implementation for Linux desktop windows.
pub(crate) struct DesktopDisplays {
    state: RefCell<DesktopSnapshot>,
    watchers: RefCell<Vec<Watcher>>,
}

impl DesktopDisplays {
    /// Create a desktop display service for `backend`.
    pub(crate) fn new(backend: WindowBackend) -> Rc<Self> {
        Rc::new(Self {
            state: RefCell::new(DesktopSnapshot::empty(backend)),
            watchers: RefCell::new(Vec::new()),
        })
    }

    /// Replace the snapshot and notify watchers when displays or `currentScreen` changed.
    pub(crate) fn update(&self, next: DesktopSnapshot) {
        let notify = {
            let mut state = self.state.borrow_mut();
            let before = build_screens(&state);
            let after = build_screens(&next);
            let changed = state.has_window && before != after;
            *state = next;
            changed
        };
        if notify {
            for (_, changed) in self.watchers.borrow().iter() {
                changed();
            }
        }
    }

    /// Mark the session window hidden (`keepRunning` surface withdrawal).
    pub(crate) fn clear_window(&self) {
        let mut state = self.state.borrow_mut();
        state.has_window = false;
        state.outer_position = None;
        state.inner_position = None;
        state.outer_size = [0, 0];
        state.inner_size = [0, 0];
    }
}

fn is_internal_connector(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.starts_with("EDP") || upper.starts_with("LVDS") || upper.starts_with("DSI")
}

fn build_screens(state: &DesktopSnapshot) -> Screens {
    if state.monitors.is_empty() {
        let scale = if state.scale.is_finite() && state.scale > 0.0 {
            state.scale
        } else {
            1.0
        };
        let w = f64::from(state.inner_size[0]) / scale;
        let h = f64::from(state.inner_size[1]) / scale;
        if w <= 0.0 || h <= 0.0 {
            return Screens {
                screens: Vec::new(),
                current: 0,
            };
        }
        let rect = [0.0, 0.0, w, h];
        return Screens {
            screens: vec![Screen {
                rect,
                avail: rect,
                scale,
                primary: true,
                internal: false,
                label: String::new(),
                client: Some(rect),
            }],
            current: 0,
        };
    }

    let win_scale = if state.scale.is_finite() && state.scale > 0.0 {
        state.scale
    } else {
        1.0
    };
    let mut entries: Vec<(bool, Screen)> = state
        .monitors
        .iter()
        .map(|m| {
            let scale = if m.scale.is_finite() && m.scale > 0.0 {
                m.scale
            } else {
                1.0
            };
            let rect = [
                f64::from(m.position[0]) / scale,
                f64::from(m.position[1]) / scale,
                f64::from(m.size[0]) / scale,
                f64::from(m.size[1]) / scale,
            ];
            let client = state.inner_position.map(|[cx, cy]| {
                [
                    f64::from(m.position[0] - cx) / win_scale,
                    f64::from(m.position[1] - cy) / win_scale,
                    f64::from(m.size[0]) / win_scale,
                    f64::from(m.size[1]) / win_scale,
                ]
            });
            (
                m.current,
                Screen {
                    rect,
                    avail: rect,
                    scale,
                    primary: m.primary,
                    internal: is_internal_connector(&m.name),
                    label: m.name.clone(),
                    client,
                },
            )
        })
        .collect();
    entries.sort_by(|(_, a), (_, b)| {
        a.rect[0]
            .total_cmp(&b.rect[0])
            .then_with(|| a.rect[1].total_cmp(&b.rect[1]))
    });
    let current = entries
        .iter()
        .position(|(is_cur, _)| *is_cur)
        .or_else(|| entries.iter().position(|(_, s)| s.primary))
        .unwrap_or(0);
    Screens {
        screens: entries.into_iter().map(|(_, s)| s).collect(),
        current,
    }
}

impl Displays for DesktopDisplays {
    fn screens(&self) -> Screens {
        build_screens(&self.state.borrow())
    }

    fn pointer(&self) -> Option<Pointer> {
        None
    }

    fn window_bounds(&self) -> Result<WindowBounds, WindowBoundsError> {
        let state = self.state.borrow();
        if !state.has_window
            || state.outer_size[0] == 0
            || state.outer_size[1] == 0
            || !state.scale.is_finite()
            || state.scale <= 0.0
        {
            return Err(WindowBoundsError::InvalidState(
                "getWindowBounds needs a session window",
            ));
        }
        let Some([px, py]) = state.outer_position else {
            return Err(WindowBoundsError::NotSupported(match state.backend {
                WindowBackend::Wayland => "Wayland does not expose global window position",
                WindowBackend::X11 => "the window server did not report window position",
            }));
        };
        let scale = state.scale;
        Ok(WindowBounds {
            screen_x: f64::from(px) / scale,
            screen_y: f64::from(py) / scale,
            outer_width: f64::from(state.outer_size[0]) / scale,
            outer_height: f64::from(state.outer_size[1]) / scale,
        })
    }

    fn watch_displays(&self, session: &str, changed: Box<dyn Fn() + Send>) {
        self.watchers
            .borrow_mut()
            .push((session.to_owned(), changed));
    }

    fn unwatch_displays(&self, session: &str) {
        self.watchers.borrow_mut().retain(|(s, _)| s != session);
    }
}

/// Minimal surface to query and update bounds on a Linux desktop window.
pub(crate) trait Platform {
    /// Current outer top-left in physical pixels, or `None` when unsupported (Wayland).
    fn outer_position(&self) -> Option<[i32; 2]>;
    /// Current outer size in physical pixels.
    fn outer_size(&self) -> [u32; 2];
    /// Current inner client size in physical pixels.
    fn inner_size(&self) -> [u32; 2];
    /// Output scale factor.
    fn scale_factor(&self) -> f64;
    /// Whether the window is minimized.
    fn is_minimized(&self) -> bool;
    /// Whether the window is maximized.
    fn is_maximized(&self) -> bool;
    /// Whether the window is currently fullscreen.
    fn is_fullscreen(&self) -> bool;
    /// Move the outer top-left to physical `[x, y]` (X11).
    fn set_outer_position(&self, pos: [i32; 2]);
    /// Request a logical inner client size `[width, height]`.
    fn request_inner_size(&self, size: [f64; 2]);
}

#[cfg(target_os = "linux")]
impl Platform for winit::window::Window {
    fn outer_position(&self) -> Option<[i32; 2]> {
        self.outer_position().ok().map(|p| [p.x, p.y])
    }

    fn outer_size(&self) -> [u32; 2] {
        let s = self.outer_size();
        [s.width, s.height]
    }

    fn inner_size(&self) -> [u32; 2] {
        let s = self.inner_size();
        [s.width, s.height]
    }

    fn scale_factor(&self) -> f64 {
        self.scale_factor()
    }

    fn is_minimized(&self) -> bool {
        self.is_minimized().unwrap_or(false)
    }

    fn is_maximized(&self) -> bool {
        self.is_maximized()
    }

    fn is_fullscreen(&self) -> bool {
        self.fullscreen().is_some()
    }

    fn set_outer_position(&self, pos: [i32; 2]) {
        self.set_outer_position(winit::dpi::PhysicalPosition::new(pos[0], pos[1]));
    }

    fn request_inner_size(&self, size: [f64; 2]) {
        let _ = self.request_inner_size(winit::dpi::LogicalSize::new(size[0], size[1]));
    }
}

/// Capture a [`DesktopSnapshot`] from a live Linux `winit::window::Window`.
#[cfg(target_os = "linux")]
pub(crate) fn snapshot_window(
    window: &winit::window::Window,
    backend: WindowBackend,
) -> DesktopSnapshot {
    let primary = window.primary_monitor();
    let current = window.current_monitor();
    let same = |a: &winit::monitor::MonitorHandle, b: &Option<winit::monitor::MonitorHandle>| {
        b.as_ref().is_some_and(|m| {
            m.position() == a.position() && m.size() == a.size() && m.name() == a.name()
        })
    };
    let monitors = window
        .available_monitors()
        .map(|m| {
            let pos = m.position();
            let size = m.size();
            MonitorSnapshot {
                position: [pos.x, pos.y],
                size: [size.width, size.height],
                scale: m.scale_factor(),
                name: m.name().unwrap_or_default(),
                primary: same(&m, &primary),
                current: same(&m, &current),
            }
        })
        .collect();
    let outer = window.outer_size();
    let inner = window.inner_size();
    DesktopSnapshot {
        backend,
        has_window: true,
        outer_position: window.outer_position().ok().map(|p| [p.x, p.y]),
        inner_position: window.inner_position().ok().map(|p| [p.x, p.y]),
        outer_size: [outer.width, outer.height],
        inner_size: [inner.width, inner.height],
        scale: window.scale_factor(),
        monitors,
    }
}

fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Constrain physical inner client size `size` to `width / height == ratio`
/// while honoring `min_phys`. Returns `size` unchanged when already within 1 px
/// of the target ratio so rounding never bounces.
pub(crate) fn enforce_aspect_inner(
    size: [u32; 2],
    prev: Option<[u32; 2]>,
    min_phys: [u32; 2],
    ratio: f64,
) -> [u32; 2] {
    if !ratio.is_finite() || ratio <= 0.0 || size[0] == 0 || size[1] == 0 {
        return size;
    }
    let min_w = min_phys[0].max(1);
    let min_h = min_phys[1].max(1);
    let eff_min_w = min_w.max((f64::from(min_h) * ratio).ceil() as u32).max(1);
    let eff_min_h = min_h
        .max((f64::from(eff_min_w) / ratio).round() as u32)
        .max(1);

    let w = size[0].max(eff_min_w);
    let h = size[1].max(eff_min_h);
    let expected_h = (f64::from(w) / ratio).round() as i64;
    let expected_w = (f64::from(h) * ratio).round() as i64;
    if size[0] >= eff_min_w
        && size[1] >= eff_min_h
        && ((i64::from(h) - expected_h).abs() <= 1 || (i64::from(w) - expected_w).abs() <= 1)
    {
        return size;
    }

    let width_drives = match prev {
        Some([pw, ph]) => {
            let dw = (i64::from(w) - i64::from(pw)).abs() as f64 / ratio;
            let dh = (i64::from(h) - i64::from(ph)).abs() as f64;
            dw >= dh
        }
        None => true,
    };
    if width_drives {
        let mut tw = w.max(eff_min_w);
        let th = (f64::from(tw) / ratio).round().max(f64::from(eff_min_h)) as u32;
        if th == eff_min_h {
            tw = (f64::from(th) * ratio).round().max(f64::from(eff_min_w)) as u32;
        }
        [tw, th]
    } else {
        let mut th = h.max(eff_min_h);
        let tw = (f64::from(th) * ratio).round().max(f64::from(eff_min_w)) as u32;
        if tw == eff_min_w {
            th = (f64::from(tw) / ratio).round().max(f64::from(eff_min_h)) as u32;
        }
        [tw, th]
    }
}

#[derive(Clone, Copy, Debug)]
struct ActiveAnimation {
    start_pos: Option<[i32; 2]>,
    target_pos: Option<[i32; 2]>,
    expected_pos: Option<[i32; 2]>,
    start_inner: [f64; 2],
    target_inner: [f64; 2],
    expected_inner_phys: [u32; 2],
    started: Instant,
    next_step: Instant,
    duration: Duration,
}

/// Manages `setBounds` placement/animation and `setAspectRatio` enforcement on Linux.
#[derive(Default)]
pub(crate) struct WindowBoundsController {
    aspect_ratio: Option<f64>,
    prev_inner: Option<[u32; 2]>,
    last_enforced_from: Option<[u32; 2]>,
    animation: Option<ActiveAnimation>,
}

impl WindowBoundsController {
    /// Set (`ratio > 0`) or clear (`ratio == 0`) the content aspect ratio lock.
    pub(crate) fn set_aspect_ratio(&mut self, ratio: f64) {
        self.aspect_ratio = (ratio.is_finite() && ratio > 0.0).then_some(ratio);
        self.last_enforced_from = None;
    }

    /// Currently locked aspect ratio, if any.
    #[cfg(test)]
    pub(crate) fn aspect_ratio(&self) -> Option<f64> {
        self.aspect_ratio
    }

    /// Cancel any in-flight bounds animation (for example on hide or fullscreen).
    pub(crate) fn cancel(&mut self) {
        self.animation = None;
    }

    /// Next instant the event loop should wake to advance a bounds animation.
    pub(crate) fn next_step(&self) -> Option<Instant> {
        self.animation.map(|a| a.next_step)
    }

    /// Apply `setBounds(rect, animate)`. Returns `Ok(Some(note))` when Wayland
    /// resized the window while refusing global positioning, `Ok(None)` on full
    /// X11 placement, or `Err(reason)` when refused outright.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_bounds(
        &mut self,
        window: Option<&impl Platform>,
        backend: WindowBackend,
        rect: [f64; 4],
        animate: bool,
        min_size: Option<(f32, f32)>,
        fullscreen: bool,
        reduced_motion: bool,
        agent: bool,
        now: Instant,
    ) -> Result<Option<&'static str>, &'static str> {
        self.animation = None;
        self.last_enforced_from = None;
        let Some(window) = window else {
            return Err("the window is hidden");
        };
        if fullscreen || window.is_fullscreen() {
            return Err("the window is in full screen");
        }
        if window.is_minimized() {
            return Err("the window is minimized");
        }
        let scale = window.scale_factor();
        if !scale.is_finite() || scale <= 0.0 {
            return Err("window scale is unavailable");
        }
        let outer = window.outer_size();
        let inner = window.inner_size();
        let chrome_w = f64::from(outer[0].saturating_sub(inner[0])) / scale;
        let chrome_h = f64::from(outer[1].saturating_sub(inner[1])) / scale;
        let (min_w, min_h) = min_size.map_or((1.0, 1.0), |(w, h)| {
            (f64::from(w).max(1.0), f64::from(h).max(1.0))
        });
        let target_inner = [
            (rect[2] - chrome_w).max(min_w),
            (rect[3] - chrome_h).max(min_h),
        ];
        let start_inner = [f64::from(inner[0]) / scale, f64::from(inner[1]) / scale];

        let (target_pos, note) = match backend {
            WindowBackend::X11 => {
                let px = (rect[0] * scale).round();
                let py = (rect[1] * scale).round();
                let in_i32 =
                    |v: f64| v.is_finite() && v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX);
                if !in_i32(px) || !in_i32(py) {
                    return Err("frame exceeds screen coordinates");
                }
                (Some([px as i32, py as i32]), None)
            }
            WindowBackend::Wayland => (None, Some(WAYLAND_POSITION_REFUSED)),
        };

        let start_pos = target_pos.and_then(|_| window.outer_position());
        let pos_changes = target_pos.is_some() && target_pos != start_pos;
        let size_changes = (target_inner[0] - start_inner[0]).abs() >= 0.5
            || (target_inner[1] - start_inner[1]).abs() >= 0.5;
        let should_animate = animate && !agent && !reduced_motion && (pos_changes || size_changes);
        if should_animate {
            self.animation = Some(ActiveAnimation {
                start_pos,
                target_pos,
                expected_pos: start_pos,
                start_inner,
                target_inner,
                expected_inner_phys: inner,
                started: now,
                next_step: now + BOUNDS_STEP_INTERVAL,
                duration: BOUNDS_ANIMATION_DURATION,
            });
            return Ok(note);
        }
        if let Some(pos) = target_pos {
            window.set_outer_position(pos);
        }
        if size_changes {
            window.request_inner_size(target_inner);
        }
        self.prev_inner = Some([
            (target_inner[0] * scale).round().max(1.0) as u32,
            (target_inner[1] * scale).round().max(1.0) as u32,
        ]);
        Ok(note)
    }

    /// Advance an active `setBounds` animation at `now`. Cancels without moving
    /// if the user or window manager moved or resized the window externally.
    pub(crate) fn tick(&mut self, window: &impl Platform, now: Instant) -> bool {
        let Some(mut anim) = self.animation else {
            return false;
        };
        let actual_inner = window.inner_size();
        let actual_pos = anim.expected_pos.and_then(|_| window.outer_position());
        let pos_intervened = anim
            .expected_pos
            .is_some_and(|exp| actual_pos.is_some_and(|act| act != exp));
        let size_intervened =
            (i64::from(actual_inner[0]) - i64::from(anim.expected_inner_phys[0])).abs() > 2
                || (i64::from(actual_inner[1]) - i64::from(anim.expected_inner_phys[1])).abs() > 2;
        if pos_intervened || size_intervened {
            self.animation = None;
            return false;
        }
        if now < anim.next_step {
            return false;
        }
        let scale = window.scale_factor().max(0.01);
        let elapsed = now.saturating_duration_since(anim.started);
        if elapsed >= anim.duration {
            self.animation = None;
            if let Some(pos) = anim.target_pos {
                window.set_outer_position(pos);
            }
            window.request_inner_size(anim.target_inner);
            self.prev_inner = Some([
                (anim.target_inner[0] * scale).round().max(1.0) as u32,
                (anim.target_inner[1] * scale).round().max(1.0) as u32,
            ]);
            return true;
        }
        let progress = ease_in_out_cubic(elapsed.as_secs_f64() / anim.duration.as_secs_f64());
        let mix_f = |a: f64, b: f64| a + (b - a) * progress;
        let next_inner = [
            mix_f(anim.start_inner[0], anim.target_inner[0]).max(1.0),
            mix_f(anim.start_inner[1], anim.target_inner[1]).max(1.0),
        ];
        let next_pos = match (anim.start_pos, anim.target_pos) {
            (Some([sx, sy]), Some([tx, ty])) => Some([
                mix_f(f64::from(sx), f64::from(tx)).round() as i32,
                mix_f(f64::from(sy), f64::from(ty)).round() as i32,
            ]),
            (_, target) => target,
        };
        if let Some(pos) = next_pos {
            window.set_outer_position(pos);
        }
        window.request_inner_size(next_inner);
        anim.expected_pos = next_pos;
        anim.expected_inner_phys = [
            (next_inner[0] * scale).round().max(1.0) as u32,
            (next_inner[1] * scale).round().max(1.0) as u32,
        ];
        anim.next_step = (now + BOUNDS_STEP_INTERVAL).min(anim.started + anim.duration);
        self.animation = Some(anim);
        true
    }

    /// Enforce any locked content aspect ratio after a resize event.
    pub(crate) fn on_resized(
        &mut self,
        window: &impl Platform,
        new_inner_phys: [u32; 2],
        min_size: Option<(f32, f32)>,
        fullscreen: bool,
    ) {
        if new_inner_phys[0] == 0 || new_inner_phys[1] == 0 {
            return;
        }
        if self.animation.is_some() {
            return;
        }
        let Some(ratio) = self.aspect_ratio else {
            self.prev_inner = Some(new_inner_phys);
            self.last_enforced_from = None;
            return;
        };
        if fullscreen || window.is_fullscreen() || window.is_maximized() || window.is_minimized() {
            self.prev_inner = Some(new_inner_phys);
            return;
        }
        // Guard against a tiling WM or compositor refusing our resize request and
        // re-sending the exact same out-of-ratio size.
        if self.last_enforced_from == Some(new_inner_phys) {
            self.prev_inner = Some(new_inner_phys);
            return;
        }
        let scale = window.scale_factor();
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        let min_phys = min_size.map_or([1, 1], |(w, h)| {
            [
                (f64::from(w.max(0.0)) * scale).ceil().max(1.0) as u32,
                (f64::from(h.max(0.0)) * scale).ceil().max(1.0) as u32,
            ]
        });
        let adjusted = enforce_aspect_inner(new_inner_phys, self.prev_inner, min_phys, ratio);
        if adjusted == new_inner_phys {
            self.prev_inner = Some(new_inner_phys);
            self.last_enforced_from = None;
            return;
        }
        self.last_enforced_from = Some(new_inner_phys);
        self.prev_inner = Some(adjusted);
        window.request_inner_size([
            f64::from(adjusted[0]) / scale,
            f64::from(adjusted[1]) / scale,
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockWindow {
        pos: RefCell<Option<[i32; 2]>>,
        inner: RefCell<[u32; 2]>,
        chrome: [u32; 2],
        scale: f64,
        minimized: bool,
        maximized: bool,
        fullscreen: bool,
        moves: RefCell<Vec<[i32; 2]>>,
        resizes: RefCell<Vec<[f64; 2]>>,
    }

    impl MockWindow {
        fn new(pos: Option<[i32; 2]>, inner: [u32; 2], chrome: [u32; 2], scale: f64) -> Self {
            Self {
                pos: RefCell::new(pos),
                inner: RefCell::new(inner),
                chrome,
                scale,
                minimized: false,
                maximized: false,
                fullscreen: false,
                moves: RefCell::new(Vec::new()),
                resizes: RefCell::new(Vec::new()),
            }
        }
    }

    impl Platform for MockWindow {
        fn outer_position(&self) -> Option<[i32; 2]> {
            *self.pos.borrow()
        }

        fn outer_size(&self) -> [u32; 2] {
            let i = *self.inner.borrow();
            [i[0] + self.chrome[0], i[1] + self.chrome[1]]
        }

        fn inner_size(&self) -> [u32; 2] {
            *self.inner.borrow()
        }

        fn scale_factor(&self) -> f64 {
            self.scale
        }

        fn is_minimized(&self) -> bool {
            self.minimized
        }

        fn is_maximized(&self) -> bool {
            self.maximized
        }

        fn is_fullscreen(&self) -> bool {
            self.fullscreen
        }

        fn set_outer_position(&self, pos: [i32; 2]) {
            self.moves.borrow_mut().push(pos);
            *self.pos.borrow_mut() = Some(pos);
        }

        fn request_inner_size(&self, size: [f64; 2]) {
            self.resizes.borrow_mut().push(size);
            *self.inner.borrow_mut() = [
                (size[0] * self.scale).round().max(1.0) as u32,
                (size[1] * self.scale).round().max(1.0) as u32,
            ];
        }
    }

    #[test]
    fn desktop_displays_reports_x11_bounds_wayland_not_supported_and_hidden_invalid_state() {
        let x11 = DesktopDisplays::new(WindowBackend::X11);
        assert_eq!(
            x11.window_bounds(),
            Err(WindowBoundsError::InvalidState(
                "getWindowBounds needs a session window"
            ))
        );
        x11.update(DesktopSnapshot {
            backend: WindowBackend::X11,
            has_window: true,
            outer_position: Some([200, 100]),
            inner_position: Some([200, 160]),
            outer_size: [960, 604],
            inner_size: [960, 544],
            scale: 2.0,
            monitors: vec![MonitorSnapshot {
                position: [0, 0],
                size: [3840, 2160],
                scale: 2.0,
                name: "eDP-1".into(),
                primary: true,
                current: true,
            }],
        });
        assert_eq!(
            x11.window_bounds(),
            Ok(WindowBounds {
                screen_x: 100.0,
                screen_y: 50.0,
                outer_width: 480.0,
                outer_height: 302.0,
            })
        );
        let screens = x11.screens();
        assert_eq!(screens.screens.len(), 1);
        assert!(screens.screens[0].internal);
        assert_eq!(screens.screens[0].rect, [0.0, 0.0, 1920.0, 1080.0]);
        assert_eq!(
            screens.screens[0].client,
            Some([-100.0, -80.0, 1920.0, 1080.0])
        );

        x11.clear_window();
        assert_eq!(
            x11.window_bounds(),
            Err(WindowBoundsError::InvalidState(
                "getWindowBounds needs a session window"
            ))
        );

        let wayland = DesktopDisplays::new(WindowBackend::Wayland);
        wayland.update(DesktopSnapshot {
            backend: WindowBackend::Wayland,
            has_window: true,
            outer_position: None,
            inner_position: None,
            outer_size: [960, 604],
            inner_size: [960, 544],
            scale: 2.0,
            monitors: Vec::new(),
        });
        assert_eq!(
            wayland.window_bounds(),
            Err(WindowBoundsError::NotSupported(
                "Wayland does not expose global window position"
            ))
        );
    }

    #[test]
    fn x11_set_bounds_moves_and_resizes_and_wayland_resizes_with_position_notice() {
        let now = Instant::now();
        let mut ctrl = WindowBoundsController::default();

        // X11: moves outer position and subtracts frame chrome for inner size.
        let x11_win = MockWindow::new(Some([0, 0]), [600, 400], [0, 64], 2.0);
        let note = ctrl
            .apply_bounds(
                Some(&x11_win),
                WindowBackend::X11,
                [12.0, 24.0, 480.0, 302.0],
                false,
                Some((200.0, 150.0)),
                false,
                false,
                false,
                now,
            )
            .unwrap();
        assert_eq!(note, None);
        assert_eq!(*x11_win.pos.borrow(), Some([24, 48]));
        assert_eq!(*x11_win.inner.borrow(), [960, 540]);

        // Wayland: resizes inner size and returns explicit positioning notice.
        let wl_win = MockWindow::new(None, [600, 400], [0, 64], 2.0);
        let note = ctrl
            .apply_bounds(
                Some(&wl_win),
                WindowBackend::Wayland,
                [12.0, 24.0, 480.0, 302.0],
                false,
                Some((200.0, 150.0)),
                false,
                false,
                false,
                now,
            )
            .unwrap();
        assert_eq!(note, Some(WAYLAND_POSITION_REFUSED));
        assert!(wl_win.moves.borrow().is_empty());
        assert_eq!(*wl_win.inner.borrow(), [960, 540]);

        // Hidden, minimized, and fullscreen windows refuse cleanly.
        assert_eq!(
            ctrl.apply_bounds(
                Option::<&MockWindow>::None,
                WindowBackend::X11,
                [0.0, 0.0, 480.0, 302.0],
                false,
                None,
                false,
                false,
                false,
                now,
            ),
            Err("the window is hidden")
        );
        assert_eq!(
            ctrl.apply_bounds(
                Some(&x11_win),
                WindowBackend::X11,
                [0.0, 0.0, 480.0, 302.0],
                false,
                None,
                true,
                false,
                false,
                now,
            ),
            Err("the window is in full screen")
        );
    }

    #[test]
    fn set_bounds_animation_respects_reduced_motion_agent_and_external_intervention() {
        let t0 = Instant::now();
        let mut ctrl = WindowBoundsController::default();

        // Reduced motion or frozen agent clock collapses animation to one step.
        for (reduced, agent) in [(true, false), (false, true)] {
            let win = MockWindow::new(Some([0, 0]), [400, 300], [0, 0], 1.0);
            ctrl.apply_bounds(
                Some(&win),
                WindowBackend::X11,
                [100.0, 80.0, 600.0, 400.0],
                true,
                None,
                false,
                reduced,
                agent,
                t0,
            )
            .unwrap();
            assert!(ctrl.next_step().is_none());
            assert_eq!(*win.pos.borrow(), Some([100, 80]));
            assert_eq!(*win.inner.borrow(), [600, 400]);
        }

        // Normal animate steps smoothly and lands on exact target.
        let win = MockWindow::new(Some([0, 0]), [400, 300], [0, 0], 1.0);
        ctrl.apply_bounds(
            Some(&win),
            WindowBackend::X11,
            [100.0, 80.0, 600.0, 400.0],
            true,
            None,
            false,
            false,
            false,
            t0,
        )
        .unwrap();
        assert!(ctrl.next_step().is_some());
        assert!(ctrl.tick(&win, t0 + Duration::from_millis(100)));
        assert_eq!(*win.pos.borrow(), Some([50, 40]));
        assert_eq!(*win.inner.borrow(), [500, 350]);
        assert!(ctrl.tick(&win, t0 + BOUNDS_ANIMATION_DURATION));
        assert_eq!(*win.pos.borrow(), Some([100, 80]));
        assert_eq!(*win.inner.borrow(), [600, 400]);
        assert!(ctrl.next_step().is_none());

        // External move cancels animation without overwriting user's position.
        ctrl.apply_bounds(
            Some(&win),
            WindowBackend::X11,
            [300.0, 200.0, 700.0, 500.0],
            true,
            None,
            false,
            false,
            false,
            t0,
        )
        .unwrap();
        *win.pos.borrow_mut() = Some([42, 42]);
        assert!(!ctrl.tick(&win, t0 + Duration::from_millis(50)));
        assert!(ctrl.next_step().is_none());
        assert_eq!(*win.pos.borrow(), Some([42, 42]));

        // Explicit cancel (hide / fullscreen) stops an active animation.
        ctrl.apply_bounds(
            Some(&win),
            WindowBackend::X11,
            [300.0, 200.0, 700.0, 500.0],
            true,
            None,
            false,
            false,
            false,
            t0,
        )
        .unwrap();
        assert!(ctrl.next_step().is_some());
        ctrl.cancel();
        assert!(ctrl.next_step().is_none());
    }

    #[test]
    fn aspect_ratio_constrains_resizes_guards_loops_and_unlocks_on_zero() {
        let win = MockWindow::new(None, [640, 360], [0, 0], 1.0);
        let mut ctrl = WindowBoundsController::default();
        ctrl.on_resized(&win, [640, 360], Some((160.0, 90.0)), false);

        ctrl.set_aspect_ratio(16.0 / 9.0);
        assert_eq!(ctrl.aspect_ratio(), Some(16.0 / 9.0));

        // Wider drag adjusts height to match 16:9.
        *win.inner.borrow_mut() = [800, 360];
        ctrl.on_resized(&win, [800, 360], Some((160.0, 90.0)), false);
        assert_eq!(*win.inner.borrow(), [800, 450]);

        // Repeat notification for an ignored resize does not loop forever.
        win.resizes.borrow_mut().clear();
        ctrl.on_resized(&win, [800, 360], Some((160.0, 90.0)), false);
        assert!(win.resizes.borrow().is_empty());

        // Unlock with 0: arbitrary resize is left alone.
        ctrl.set_aspect_ratio(0.0);
        assert_eq!(ctrl.aspect_ratio(), None);
        *win.inner.borrow_mut() = [500, 500];
        ctrl.on_resized(&win, [500, 500], Some((160.0, 90.0)), false);
        assert_eq!(*win.inner.borrow(), [500, 500]);
    }
}
