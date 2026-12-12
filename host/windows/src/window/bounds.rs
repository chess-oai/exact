//! Windows `setBounds` placement/animation and `setAspectRatio` live-resize
//! enforcement (`WM_SIZING`, LLP 1178 D1).
//!
//! Pure [`BoundsMotion`] state is unit-tested on macOS too; the `#[cfg(windows)]`
//! adapter applies `SetWindowPos`, installs the `WM_SIZING` subclass, and tests
//! against a real hidden Win32 `HWND`.

use crate::placement::{ease_in_out_cubic, interpolate_rect, Rect};
use std::time::{Duration, Instant};

/// Animation duration for `setBounds(..., true)`, matching AppKit's default resize.
pub(crate) const BOUNDS_ANIMATION_DURATION: Duration = Duration::from_millis(200);
/// Step cadence while animating bounds.
pub(crate) const BOUNDS_STEP_INTERVAL: Duration = Duration::from_millis(16);

/// In-flight animated `setBounds` transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ActiveMotion {
    start: Rect,
    target: Rect,
    expected: Rect,
    started: Instant,
    next_step: Instant,
    duration: Duration,
}

/// Pure state machine for animated `setBounds` transitions, shared with unit tests.
#[derive(Default)]
pub(crate) struct BoundsMotion {
    active: Option<ActiveMotion>,
}

impl BoundsMotion {
    /// Start a new animated transition from `start` to `target`, replacing any prior one.
    pub(crate) fn start(&mut self, start: Rect, target: Rect, now: Instant, duration: Duration) {
        if start == target || duration.is_zero() {
            self.active = None;
            return;
        }
        self.active = Some(ActiveMotion {
            start,
            target,
            expected: start,
            started: now,
            next_step: now + BOUNDS_STEP_INTERVAL,
            duration,
        });
    }

    /// Cancel any in-flight bounds animation.
    #[cfg(windows)]
    pub(crate) fn cancel(&mut self) {
        self.active = None;
    }

    /// Next instant the event loop should wake to advance an active animation.
    pub(crate) fn next_step(&self) -> Option<Instant> {
        self.active.map(|m| m.next_step)
    }

    /// Advance the animation at `now` if due. Cancels without moving when
    /// `actual` differs from the last rectangle this animation set (user drag,
    /// snap, or another caller intervened).
    pub(crate) fn step(&mut self, now: Instant, actual: Rect) -> Option<Rect> {
        let mut motion = self.active?;
        if actual != motion.expected {
            self.active = None;
            return None;
        }
        if now < motion.next_step {
            return None;
        }
        let elapsed = now.saturating_duration_since(motion.started);
        if elapsed >= motion.duration {
            self.active = None;
            return Some(motion.target);
        }
        let progress = ease_in_out_cubic(elapsed.as_secs_f64() / motion.duration.as_secs_f64());
        let next = interpolate_rect(motion.start, motion.target, progress);
        motion.expected = next;
        motion.next_step = (now + BOUNDS_STEP_INTERVAL).min(motion.started + motion.duration);
        self.active = Some(motion);
        (next != actual).then_some(next)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use super::{BoundsMotion, BOUNDS_ANIMATION_DURATION};
    use crate::placement::{self, Rect};
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Instant;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        UI::{
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GetClientRect, GetWindowRect, IsIconic, IsZoomed, ShowWindow, SW_RESTORE,
                WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_SIZING,
            },
        },
    };
    use winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    const SUBCLASS_ID: usize = 0x4558_4153; // "EXAS"

    struct AspectState {
        ratio: Cell<Option<f64>>,
        min_size: (f32, f32),
        prev_client: Cell<Option<(i32, i32)>>,
        fullscreen: Cell<bool>,
    }

    #[derive(Default)]
    pub(crate) struct WindowBounds {
        motion: BoundsMotion,
        aspect: Option<Rc<AspectState>>,
    }

    impl WindowBounds {
        pub(crate) fn install(&mut self, hwnd: isize, min_size: (f32, f32)) {
            let state = Rc::new(AspectState {
                ratio: Cell::new(None),
                min_size,
                prev_client: Cell::new(None),
                fullscreen: Cell::new(false),
            });
            let raw = Rc::into_raw(state.clone());
            // The HWND owns this Rc until WM_NCDESTROY; all reads/writes run on the UI thread.
            if unsafe {
                SetWindowSubclass(hwnd as HWND, Some(sizing_proc), SUBCLASS_ID, raw as usize)
            } == 0
            {
                unsafe { drop(Rc::from_raw(raw)) };
                eprintln!("exact-windows: could not install aspect-ratio window hook");
                return;
            }
            self.aspect = Some(state);
        }

        pub(crate) fn set_aspect_ratio(&mut self, ratio: f64) {
            if let Some(state) = &self.aspect {
                state.ratio.set((ratio > 0.0).then_some(ratio));
            }
        }

        pub(crate) fn set_fullscreen(&mut self, active: bool) {
            if active {
                self.motion.cancel();
            }
            if let Some(state) = &self.aspect {
                state.fullscreen.set(active);
            }
        }

        pub(crate) fn cancel(&mut self) {
            self.motion.cancel();
        }

        pub(crate) fn next_step(&self) -> Option<Instant> {
            self.motion.next_step()
        }

        /// Apply `setBounds(rect, animate)` to `window`. Returns `Ok(true)` if the
        /// window moved/resized immediately or started animating.
        pub(crate) fn apply(
            &mut self,
            window: &Window,
            css_rect: [f64; 4],
            animate: bool,
            min_size: (f32, f32),
            custom_titlebar: bool,
            hidden: bool,
            fullscreen: bool,
            agent: bool,
        ) -> Result<bool, String> {
            self.motion.cancel();
            if fullscreen {
                return Err("the window is in full screen".into());
            }
            let hwnd =
                hwnd_of(window).ok_or_else(|| "the window handle is unavailable".to_owned())?;
            if unsafe { IsIconic(hwnd) } != 0 {
                return Err("the window is minimized".into());
            }
            let (phys, work, target_dpi) =
                crate::displays::target_monitor_for_css(css_rect).map_err(str::to_owned)?;
            let min_outer = placement::minimum_outer_at_dpi(
                hwnd as isize,
                min_size,
                target_dpi,
                custom_titlebar,
            );
            let target = placement::clamp_bounds_rect(phys, work, min_outer);
            if !hidden && unsafe { IsZoomed(hwnd) } != 0 {
                unsafe { ShowWindow(hwnd, SW_RESTORE) };
            }
            let mut start_rect = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut start_rect) } == 0 {
                return Err(format!(
                    "GetWindowRect: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let start = [
                start_rect.left,
                start_rect.top,
                start_rect.right,
                start_rect.bottom,
            ];
            if target == start {
                return Ok(false);
            }
            let should_animate =
                animate && !hidden && !agent && !crate::appearance::reduced_motion();
            if should_animate {
                self.motion
                    .start(start, target, Instant::now(), BOUNDS_ANIMATION_DURATION);
                return Ok(true);
            }
            placement::apply_outer_rect(hwnd as isize, target)?;
            Ok(true)
        }

        pub(crate) fn tick(&mut self, window: &Window, now: Instant) -> bool {
            if self.motion.next_step().is_none() {
                return false;
            }
            let Some(hwnd) = hwnd_of(window) else {
                self.motion.cancel();
                return false;
            };
            let mut actual = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut actual) } == 0 {
                self.motion.cancel();
                return false;
            }
            let actual: Rect = [actual.left, actual.top, actual.right, actual.bottom];
            let Some(next) = self.motion.step(now, actual) else {
                return false;
            };
            if let Err(error) = placement::apply_outer_rect(hwnd as isize, next) {
                eprintln!("exact-windows: setBounds: {error}");
                self.motion.cancel();
                return false;
            }
            true
        }
    }

    fn hwnd_of(window: &Window) -> Option<HWND> {
        let Ok(handle) = window.window_handle() else {
            return None;
        };
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    unsafe extern "system" fn sizing_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        subclass: usize,
        data: usize,
    ) -> LRESULT {
        unsafe {
            let state = data as *const AspectState;
            match message {
                WM_NCDESTROY => {
                    RemoveWindowSubclass(window, Some(sizing_proc), subclass);
                    drop(Rc::from_raw(state));
                }
                WM_ENTERSIZEMOVE => {
                    let mut client = RECT::default();
                    if GetClientRect(window, &mut client) != 0 {
                        (*state)
                            .prev_client
                            .set(Some((client.right, client.bottom)));
                    }
                }
                WM_EXITSIZEMOVE => {
                    (*state).prev_client.set(None);
                }
                WM_SIZING if lparam != 0 => {
                    if let Some(ratio) = (*state).ratio.get() {
                        if !(*state).fullscreen.get() && IsZoomed(window) == 0 {
                            let mut win = RECT::default();
                            let mut client = RECT::default();
                            if GetWindowRect(window, &mut win) != 0
                                && GetClientRect(window, &mut client) != 0
                            {
                                let chrome = (
                                    (win.right - win.left) - client.right,
                                    (win.bottom - win.top) - client.bottom,
                                );
                                let dpi = GetDpiForWindow(window).max(96);
                                let scale = f64::from(dpi) / 96.0;
                                let min_client = (
                                    (f64::from((*state).min_size.0.max(0.0)) * scale).ceil() as i32,
                                    (f64::from((*state).min_size.1.max(0.0)) * scale).ceil() as i32,
                                );
                                let rect_ptr = lparam as *mut RECT;
                                let r = *rect_ptr;
                                let adjusted = placement::constrain_aspect_sizing(
                                    [r.left, r.top, r.right, r.bottom],
                                    (*state).prev_client.get(),
                                    wparam as u32,
                                    chrome,
                                    min_client,
                                    ratio,
                                );
                                *rect_ptr = RECT {
                                    left: adjusted[0],
                                    top: adjusted[1],
                                    right: adjusted[2],
                                    bottom: adjusted[3],
                                };
                                (*state).prev_client.set(Some((
                                    adjusted[2] - adjusted[0] - chrome.0,
                                    adjusted[3] - adjusted[1] - chrome.1,
                                )));
                                return 1;
                            }
                        }
                    }
                }
                _ => {}
            }
            DefSubclassProc(window, message, wparam, lparam)
        }
    }

    #[cfg(test)]
    mod os_tests {
        use super::*;
        use windows_sys::core::w;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, SendMessageW, WMSZ_BOTTOMRIGHT, WMSZ_RIGHT,
            WS_OVERLAPPEDWINDOW,
        };

        #[test]
        fn live_hwnd_enforces_aspect_ratio_on_wm_sizing_and_unlocks_on_zero() {
            unsafe {
                let hwnd = CreateWindowExW(
                    0,
                    w!("STATIC"),
                    w!("Exact bounds test"),
                    WS_OVERLAPPEDWINDOW,
                    120,
                    120,
                    480,
                    300,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                );
                assert!(!hwnd.is_null());
                let mut bounds = WindowBounds::default();
                bounds.install(hwnd as isize, (160., 90.));

                let mut win = RECT::default();
                let mut client = RECT::default();
                assert_ne!(GetWindowRect(hwnd, &mut win), 0);
                assert_ne!(GetClientRect(hwnd, &mut client), 0);
                let chrome_w = (win.right - win.left) - client.right;
                let chrome_h = (win.bottom - win.top) - client.bottom;

                // Lock to 16:9 and simulate dragging the right edge to client width 640.
                bounds.set_aspect_ratio(16.0 / 9.0);
                let mut proposed = RECT {
                    left: 120,
                    top: 120,
                    right: 120 + 640 + chrome_w,
                    bottom: 120 + 500 + chrome_h,
                };
                let handled = SendMessageW(
                    hwnd,
                    WM_SIZING,
                    WMSZ_RIGHT as usize,
                    std::ptr::from_mut(&mut proposed) as isize,
                );
                assert_eq!(handled, 1);
                let cw = (proposed.right - proposed.left) - chrome_w;
                let ch = (proposed.bottom - proposed.top) - chrome_h;
                assert_eq!((cw, ch), (640, 360));

                // Unlock with 0: WM_SIZING leaves proposed rect untouched.
                bounds.set_aspect_ratio(0.0);
                let mut free = RECT {
                    left: 120,
                    top: 120,
                    right: 120 + 640 + chrome_w,
                    bottom: 120 + 500 + chrome_h,
                };
                SendMessageW(
                    hwnd,
                    WM_SIZING,
                    WMSZ_BOTTOMRIGHT as usize,
                    std::ptr::from_mut(&mut free) as isize,
                );
                assert_eq!(
                    (
                        free.right - free.left - chrome_w,
                        free.bottom - free.top - chrome_h
                    ),
                    (640, 500)
                );

                // Verify outer_bounds_now + SetWindowPos round-trip on live Win32 HWND.
                let target = [140, 150, 620, 452];
                placement::apply_outer_rect(hwnd as isize, target).unwrap();
                assert_eq!(
                    placement::outer_bounds_now(hwnd as isize, (160., 90.)),
                    Some(target)
                );

                // Round-trip through the live OS monitor layout (same space as getScreenDetails).
                if let Ok(monitors) = crate::displays::monitors_best_effort() {
                    if !monitors.is_empty() {
                        let details = crate::displays::screens(&monitors, Some(0), None);
                        let primary = &details.screens[details.current];
                        let want = [
                            primary.avail[0] + 12.0,
                            primary.avail[1] + 12.0,
                            480.0,
                            302.0,
                        ];
                        let (phys, work, dpi) = crate::displays::target_monitor_for_css(want)
                            .expect("live monitor target");
                        let min_outer =
                            placement::minimum_outer_at_dpi(hwnd as isize, (160., 90.), dpi, false);
                        let clamped = placement::clamp_bounds_rect(phys, work, min_outer);
                        placement::apply_outer_rect(hwnd as isize, clamped).unwrap();
                        let actual_phys =
                            placement::outer_bounds_now(hwnd as isize, (160., 90.)).unwrap();
                        let got =
                            crate::displays::physical_rect_to_css(&monitors, Some(0), actual_phys)
                                .expect("css bounds on live monitor");
                        assert!((got.screen_x - want[0]).abs() <= 1.0, "{got:?} vs {want:?}");
                        assert!((got.screen_y - want[1]).abs() <= 1.0, "{got:?} vs {want:?}");
                        assert!(
                            (got.outer_width - want[2]).abs() <= 1.0,
                            "{got:?} vs {want:?}"
                        );
                        assert!(
                            (got.outer_height - want[3]).abs() <= 1.0,
                            "{got:?} vs {want:?}"
                        );
                    }
                }

                assert_ne!(DestroyWindow(hwnd), 0);
            }
        }
    }
}

#[cfg(windows)]
pub(crate) use os::WindowBounds;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_motion_interpolates_to_target_and_cancels_on_external_move() {
        let t0 = Instant::now();
        let start = [100, 100, 500, 400];
        let target = [200, 150, 800, 650];
        let mut motion = BoundsMotion::default();
        motion.start(start, target, t0, BOUNDS_ANIMATION_DURATION);
        assert!(motion.next_step().is_some());

        // Midpoint step moves smoothly between start and target.
        let mid = motion
            .step(t0 + Duration::from_millis(100), start)
            .expect("midpoint step");
        assert_eq!(mid, [150, 125, 650, 525]);

        // External move invalidates and cancels the animation without fighting it.
        assert_eq!(
            motion.step(t0 + Duration::from_millis(150), [300, 300, 700, 600]),
            None
        );
        assert!(motion.next_step().is_none());

        // Uninterrupted run lands on exact target at end of duration.
        motion.start(start, target, t0, BOUNDS_ANIMATION_DURATION);
        let first = motion
            .step(t0 + Duration::from_millis(50), start)
            .expect("first step");
        let landed = motion
            .step(t0 + BOUNDS_ANIMATION_DURATION, first)
            .expect("final target");
        assert_eq!(landed, target);
        assert!(motion.next_step().is_none());
    }
}
