//! The window's place on its monitor: kept reachable when a display's scale
//! changes, and foreseen for a hidden window, which takes a scale change
//! only when it next shows.
//!
//! Windows sends `WM_DPICHANGED` when "the DPI of the monitor hosting the
//! window changes", and a window's DPI "always equals the last DPI sent by
//! WM_DPICHANGED"
//! ([WM_DPICHANGED](https://learn.microsoft.com/windows/win32/hidpi/wm-dpichanged)).
//! A window that is hidden or cloaked when the scale changes is sent none
//! unless Windows moves it, as it refits a maximized one to the new work
//! area: on Windows 11 25H2 it keeps its old DPI until it is uncloaked or
//! moved, and a `ShowWindow` under DWM's cloak does not deliver it. The change
//! keeps the window's outer top left, and winit keeps the client's logical
//! size, so the place it takes is foreseeable ([`shown`]). A capture taken
//! while the window is hidden describes that place, the coordinate space
//! the app draws in once the window shows, and the show moves the window
//! there before its first frame ([`take_dpi`]).

/// Left, top, right, bottom, in physical pixels.
pub(crate) type Rect = [i32; 4];

/// The session window as Windows reports it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Frame {
    /// Visible and not cloaked by the app. The shell's cloak, on another
    /// virtual desktop, leaves the window where the session's viewport is.
    pub(crate) on_screen: bool,
    pub(crate) state: State,
    /// `GetDpiForWindow`.
    pub(crate) dpi: u32,
    /// The effective DPI of the monitor holding most of the window.
    pub(crate) monitor_dpi: u32,
    /// `GetWindowRect`.
    pub(crate) outer: Rect,
    /// The client area in screen coordinates.
    pub(crate) client: Rect,
    /// The frame's thickness on each side at `monitor_dpi`
    /// (`AdjustWindowRectExForDpi`).
    pub(crate) margins: Rect,
    /// That monitor's work area.
    pub(crate) work: Rect,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum State {
    Normal,
    Minimized,
    Maximized,
    /// Covering its monitor, which winit does not resize for a new DPI.
    Fullscreen,
}

/// Where the window is, or will be once it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    pub(crate) outer: Rect,
    pub(crate) client: crate::displays::Client,
}

/// The DPI the window draws at once it is on screen: its own while it is
/// there, its monitor's while it is not.
pub(crate) fn shown_dpi(on_screen: bool, window: u32, monitor: u32) -> u32 {
    if on_screen || monitor == 0 {
        window
    } else {
        monitor
    }
}

/// The window's place once it shows, with `minimum` the client's least
/// size in CSS pixels. A window taking a new DPI keeps its outer top left
/// (Windows's suggested rectangle keeps it for a scale change in place) and
/// its client's logical size, rounded as winit rounds it, and is then kept
/// in the work area as [`fit`] keeps it. A maximized window fills the work
/// area with its sizing borders beyond it; a fullscreen one keeps its
/// rectangle. A minimized window is described as it is.
pub(crate) fn shown(frame: &Frame, minimum: (f32, f32)) -> Shown {
    let on_screen = frame.on_screen || frame.state == State::Minimized;
    let dpi = shown_dpi(on_screen, frame.dpi, frame.monitor_dpi);
    let place = |outer: Rect| Shown {
        outer,
        client: crate::displays::Client {
            origin: [outer[0] + frame.margins[0], outer[1] + frame.margins[1]],
            dpi,
        },
    };
    if dpi == frame.dpi || frame.dpi == 0 {
        return Shown {
            outer: frame.outer,
            client: crate::displays::Client {
                origin: [frame.client[0], frame.client[1]],
                dpi,
            },
        };
    }
    let [left, top, right, bottom] = frame.margins;
    let work = frame.work;
    match frame.state {
        State::Maximized => {
            return place([
                work[0] - left,
                work[1] - bottom,
                work[2] + right,
                work[3] + bottom,
            ])
        }
        State::Fullscreen => return place(frame.outer),
        State::Normal | State::Minimized => {}
    }
    // winit's arithmetic: to logical pixels at the old scale, then to
    // physical ones at the new.
    let [from, to] = [frame.dpi, dpi].map(|dpi| f64::from(dpi) / 96.);
    let length = |a: i32, b: i32| (f64::from(b - a) / from * to).round() as i32;
    let width = length(frame.client[0], frame.client[2]) + left + right;
    let height = length(frame.client[1], frame.client[3]) + top + bottom;
    let least = |css: f32| (f64::from(css) * to).ceil() as i32;
    let [x, y] = [frame.outer[0], frame.outer[1]];
    place(fit_rect(
        [x, y, x + width, y + height],
        work,
        (
            least(minimum.0) + left + right,
            least(minimum.1) + top + bottom,
        ),
    ))
}

pub(crate) fn fit_rect(rect: Rect, work: Rect, minimum: (i32, i32)) -> Rect {
    let width = (rect[2] - rect[0]).min((work[2] - work[0]).max(minimum.0));
    let height = (rect[3] - rect[1]).min((work[3] - work[1]).max(minimum.1));
    let left = rect[0].clamp(work[0], (work[2] - width).max(work[0]));
    let top = rect[1].clamp(work[1], (work[3] - height).max(work[1]));
    [left, top, left + width, top + height]
}

/// Fit a requested physical outer rectangle inside `work`, enforcing at least
/// `minimum` outer dimensions (at least 1×1 physical pixel).
pub(crate) fn clamp_bounds_rect(rect: Rect, work: Rect, minimum: (i32, i32)) -> Rect {
    let min_w = minimum.0.max(1);
    let min_h = minimum.1.max(1);
    let width = (rect[2] - rect[0]).max(min_w);
    let height = (rect[3] - rect[1]).max(min_h);
    fit_rect(
        [
            rect[0],
            rect[1],
            rect[0].saturating_add(width),
            rect[1].saturating_add(height),
        ],
        work,
        (min_w, min_h),
    )
}

/// Win32 `WM_SIZING` edge identifiers, verified against `windows_sys` in `os`.
pub(crate) const WMSZ_LEFT: u32 = 1;
pub(crate) const WMSZ_RIGHT: u32 = 2;
pub(crate) const WMSZ_TOP: u32 = 3;
pub(crate) const WMSZ_TOPLEFT: u32 = 4;
pub(crate) const WMSZ_TOPRIGHT: u32 = 5;
pub(crate) const WMSZ_BOTTOM: u32 = 6;
pub(crate) const WMSZ_BOTTOMLEFT: u32 = 7;
pub(crate) const WMSZ_BOTTOMRIGHT: u32 = 8;

/// Constrain a proposed outer `WM_SIZING` rectangle so its client area keeps
/// `width / height == ratio` while respecting `min_client` and anchoring the
/// edge or corner opposite the handle `edge`.
pub(crate) fn constrain_aspect_sizing(
    proposed: Rect,
    prev_client: Option<(i32, i32)>,
    edge: u32,
    chrome: (i32, i32),
    min_client: (i32, i32),
    ratio: f64,
) -> Rect {
    if !ratio.is_finite() || ratio <= 0.0 {
        return proposed;
    }
    let chrome_w = chrome.0.max(0);
    let chrome_h = chrome.1.max(0);
    let min_cw = min_client.0.max(1);
    let min_ch = min_client.1.max(1);
    let eff_min_cw = min_cw.max((f64::from(min_ch) * ratio).ceil() as i32).max(1);
    let eff_min_ch = min_ch
        .max((f64::from(eff_min_cw) / ratio).round() as i32)
        .max(1);
    let cw = (proposed[2] - proposed[0] - chrome_w).max(eff_min_cw);
    let ch = (proposed[3] - proposed[1] - chrome_h).max(eff_min_ch);
    let width_drives = match edge {
        WMSZ_LEFT | WMSZ_RIGHT => true,
        WMSZ_TOP | WMSZ_BOTTOM => false,
        WMSZ_TOPLEFT | WMSZ_TOPRIGHT | WMSZ_BOTTOMLEFT | WMSZ_BOTTOMRIGHT => match prev_client {
            Some((pw, ph)) => (f64::from((cw - pw).abs()) / ratio) >= f64::from((ch - ph).abs()),
            None => true,
        },
        _ => return proposed,
    };
    let (target_cw, target_ch) = if width_drives {
        let mut tw = cw.max(eff_min_cw);
        let th = (f64::from(tw) / ratio).round().max(f64::from(eff_min_ch)) as i32;
        if th == eff_min_ch {
            tw = (f64::from(th) * ratio).round().max(f64::from(eff_min_cw)) as i32;
        }
        (tw, th)
    } else {
        let mut th = ch.max(eff_min_ch);
        let tw = (f64::from(th) * ratio).round().max(f64::from(eff_min_cw)) as i32;
        if tw == eff_min_cw {
            th = (f64::from(tw) / ratio).round().max(f64::from(eff_min_ch)) as i32;
        }
        (tw, th)
    };
    let out_w = target_cw.saturating_add(chrome_w);
    let out_h = target_ch.saturating_add(chrome_h);
    let [mut left, mut top, mut right, mut bottom] = proposed;
    match edge {
        WMSZ_LEFT => {
            left = right - out_w;
            bottom = top + out_h;
        }
        WMSZ_RIGHT => {
            right = left + out_w;
            bottom = top + out_h;
        }
        WMSZ_TOP => {
            top = bottom - out_h;
            right = left + out_w;
        }
        WMSZ_BOTTOM => {
            bottom = top + out_h;
            right = left + out_w;
        }
        WMSZ_TOPLEFT => {
            left = right - out_w;
            top = bottom - out_h;
        }
        WMSZ_TOPRIGHT => {
            right = left + out_w;
            top = bottom - out_h;
        }
        WMSZ_BOTTOMLEFT => {
            left = right - out_w;
            bottom = top + out_h;
        }
        WMSZ_BOTTOMRIGHT => {
            right = left + out_w;
            bottom = top + out_h;
        }
        _ => {}
    }
    [left, top, right, bottom]
}

/// Smooth cubic ease-in-out curve on `[0, 1]`.
pub(crate) fn ease_in_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// Interpolate a physical outer rectangle from `start` to `target` at eased `progress`.
pub(crate) fn interpolate_rect(start: Rect, target: Rect, progress: f64) -> Rect {
    if progress <= 0.0 {
        return start;
    }
    if progress >= 1.0 {
        return target;
    }
    let mix = |a: i32, b: i32| (f64::from(a) + f64::from(b - a) * progress).round() as i32;
    let left = mix(start[0], target[0]);
    let top = mix(start[1], target[1]);
    let width = mix(start[2] - start[0], target[2] - target[0]).max(1);
    let height = mix(start[3] - start[1], target[3] - target[1]).max(1);
    [left, top, left + width, top + height]
}

#[cfg(windows)]
pub(crate) use os::{
    apply_outer_rect, fit, minimum_outer_at_dpi, outer_bounds_now, shown_now, take_dpi,
};

#[cfg(all(windows, test))]
pub(crate) use os::frame as test_frame;

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use super::{fit_rect, Frame, Rect, Shown, State};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::{
            Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWM_CLOAKED_APP},
            Gdi::{
                ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO,
                MONITOR_DEFAULTTONEAREST,
            },
        },
        UI::{
            HiDpi::{
                AdjustWindowRectExForDpi, GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI,
            },
            WindowsAndMessaging::{
                GetClientRect, GetWindowLongW, GetWindowPlacement, GetWindowRect, IsIconic,
                IsWindowVisible, IsZoomed, SetWindowPos, GWL_EXSTYLE, GWL_STYLE, SWP_NOACTIVATE,
                SWP_NOSIZE, SWP_NOZORDER, WINDOWPLACEMENT, WMSZ_BOTTOM, WMSZ_BOTTOMLEFT,
                WMSZ_BOTTOMRIGHT, WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT,
            },
        },
    };
    use winit::{
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::Window,
    };

    const _: () = assert!(
        super::WMSZ_LEFT == WMSZ_LEFT
            && super::WMSZ_RIGHT == WMSZ_RIGHT
            && super::WMSZ_TOP == WMSZ_TOP
            && super::WMSZ_TOPLEFT == WMSZ_TOPLEFT
            && super::WMSZ_TOPRIGHT == WMSZ_TOPRIGHT
            && super::WMSZ_BOTTOM == WMSZ_BOTTOM
            && super::WMSZ_BOTTOMLEFT == WMSZ_BOTTOMLEFT
            && super::WMSZ_BOTTOMRIGHT == WMSZ_BOTTOMRIGHT
    );

    fn rect(r: RECT) -> Rect {
        [r.left, r.top, r.right, r.bottom]
    }

    /// The monitor holding most of the window `hwnd`: its rectangle and work area.
    fn monitor(hwnd: HWND) -> Option<(Rect, Rect)> {
        let mut monitor = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let on = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        (unsafe { GetMonitorInfoW(on, &mut monitor) } != 0)
            .then(|| (rect(monitor.rcMonitor), rect(monitor.rcWork)))
    }

    /// The window `hwnd` as Windows reports it now.
    pub(crate) fn frame(hwnd: HWND) -> Option<Frame> {
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        let mut origin = POINT { x: 0, y: 0 };
        if unsafe {
            GetWindowRect(hwnd, &mut outer) == 0
                || GetClientRect(hwnd, &mut client) == 0
                || ClientToScreen(hwnd, &mut origin) == 0
        } {
            return None;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let (mut monitor_dpi, mut unused) = (0, 0);
        let on = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if unsafe { GetDpiForMonitor(on, MDT_EFFECTIVE_DPI, &mut monitor_dpi, &mut unused) } < 0 {
            monitor_dpi = 0;
        }
        let mut cloaked = 0u32;
        let read = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                size_of_val(&cloaked) as u32,
            )
        };
        let on_screen =
            unsafe { IsWindowVisible(hwnd) } != 0 && (read < 0 || cloaked & DWM_CLOAKED_APP == 0);
        let mut margins = RECT::default();
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let extended = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        let at = if monitor_dpi == 0 { dpi } else { monitor_dpi };
        if unsafe { AdjustWindowRectExForDpi(&mut margins, style, 0, extended, at) } == 0 {
            return None;
        }
        // Without its monitor, the window is not fitted to a work area.
        let unbounded = [i32::MIN / 4, i32::MIN / 4, i32::MAX / 4, i32::MAX / 4];
        let (bounds, work) = monitor(hwnd).unwrap_or((unbounded, unbounded));
        let state = if unsafe { IsIconic(hwnd) } != 0 {
            State::Minimized
        } else if unsafe { IsZoomed(hwnd) } != 0 {
            State::Maximized
        } else if rect(outer) == bounds {
            State::Fullscreen
        } else {
            State::Normal
        };
        // A custom frame may already extend the client through its top
        // margin. Keep that zero inset when predicting a hidden DPI change.
        let top = if state == State::Normal && origin.y == outer.top {
            0
        } else {
            -margins.top
        };
        Some(Frame {
            on_screen,
            state,
            dpi,
            monitor_dpi,
            outer: rect(outer),
            client: [
                origin.x,
                origin.y,
                origin.x + client.right,
                origin.y + client.bottom,
            ],
            margins: [-margins.left, top, margins.right, margins.bottom],
            work,
        })
    }

    /// Where the window `hwnd` is, or will be once it shows.
    pub(crate) fn shown_now(hwnd: isize, minimum: (f32, f32)) -> Option<Shown> {
        frame(hwnd as HWND).map(|frame| super::shown(&frame, minimum))
    }

    /// The window's outer physical bounds for `getWindowBounds()`: returns the
    /// live/foreseen outer rect, or the restored normal frame when minimized
    /// (avoiding Windows' iconic `(-32000, -32000)` sentinel).
    pub(crate) fn outer_bounds_now(hwnd: isize, minimum: (f32, f32)) -> Option<Rect> {
        let raw = hwnd as HWND;
        let f = frame(raw)?;
        if f.state == State::Minimized {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if unsafe { GetWindowPlacement(raw, &mut wp) } != 0 {
                let normal = rect(wp.rcNormalPosition);
                if let Some((bounds, work)) = monitor(raw) {
                    let dx = work[0] - bounds[0];
                    let dy = work[1] - bounds[1];
                    return Some([
                        normal[0] + dx,
                        normal[1] + dy,
                        normal[2] + dx,
                        normal[3] + dy,
                    ]);
                }
                return Some(normal);
            }
        }
        Some(super::shown(&f, minimum).outer)
    }

    /// Physical minimum outer dimensions for `hwnd` at `dpi` given logical
    /// minimum client size `minimum`.
    pub(crate) fn minimum_outer_at_dpi(
        hwnd: isize,
        minimum: (f32, f32),
        dpi: u32,
        custom_titlebar: bool,
    ) -> (i32, i32) {
        let raw = hwnd as HWND;
        let dpi = dpi.max(96);
        let scale = f64::from(dpi) / 96.0;
        let min_cw = (f64::from(minimum.0.max(0.0)) * scale).ceil() as i32;
        let min_ch = (f64::from(minimum.1.max(0.0)) * scale).ceil() as i32;
        let mut margins = RECT::default();
        let style = unsafe { GetWindowLongW(raw, GWL_STYLE) } as u32;
        let extended = unsafe { GetWindowLongW(raw, GWL_EXSTYLE) } as u32;
        let (chrome_w, chrome_h) =
            if unsafe { AdjustWindowRectExForDpi(&mut margins, style, 0, extended, dpi) } != 0 {
                let top = if custom_titlebar { 0 } else { -margins.top };
                (-margins.left + margins.right, top + margins.bottom)
            } else {
                (0, 0)
            };
        ((min_cw + chrome_w).max(1), (min_ch + chrome_h).max(1))
    }

    /// Place `hwnd` at physical outer rectangle `target`. If moving across
    /// monitors triggers synchronous `WM_DPICHANGED` and winit overrides the
    /// size, apply `target` a second time at the destination DPI.
    pub(crate) fn apply_outer_rect(hwnd: isize, target: Rect) -> Result<(), String> {
        let raw = hwnd as HWND;
        let flags = SWP_NOACTIVATE | SWP_NOZORDER;
        let [left, top, right, bottom] = target;
        let width = (right - left).max(1);
        let height = (bottom - top).max(1);
        if unsafe { SetWindowPos(raw, std::ptr::null_mut(), left, top, width, height, flags) } == 0
        {
            return Err(format!("SetWindowPos: {}", std::io::Error::last_os_error()));
        }
        let mut actual = RECT::default();
        if unsafe { GetWindowRect(raw, &mut actual) } != 0
            && rect(actual) != target
            && unsafe { SetWindowPos(raw, std::ptr::null_mut(), left, top, width, height, flags) }
                == 0
        {
            return Err(format!("SetWindowPos: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }

    /// While the window `hwnd` is shown under DWM's cloak, before its first
    /// frame: it takes the DPI a scale change while it was hidden left
    /// pending, and the place `shown`, foreseen before the show, says.
    /// Moving the window a pixel toward the middle of its monitor makes
    /// Windows send `WM_DPICHANGED`, which winit handles; the place then
    /// overrides winit's. A minimized, maximized or fullscreen window is
    /// left to Windows.
    pub(crate) fn take_dpi(hwnd: isize, shown: Shown) {
        let hwnd = hwnd as HWND;
        let [left, top, right, bottom] = shown.outer;
        let pending = unsafe { GetDpiForWindow(hwnd) } != shown.client.dpi;
        let state = frame(hwnd).map(|f| f.state);
        if !pending || state != Some(State::Normal) {
            return;
        }
        let Some((bounds, _)) = monitor(hwnd) else {
            return;
        };
        let on = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let flags = SWP_NOZORDER | SWP_NOACTIVATE;
        let mut now = RECT::default();
        unsafe {
            GetWindowRect(hwnd, &mut now);
            let toward = if now.left + now.right < bounds[0] + bounds[2] {
                1
            } else {
                -1
            };
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                now.left + toward,
                now.top,
                0,
                0,
                flags | SWP_NOSIZE,
            );
            // Without the new DPI, a size set now would be scaled again when it arrives.
            if GetDpiForWindow(hwnd) == shown.client.dpi
                && MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == on
            {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    left,
                    top,
                    right - left,
                    bottom - top,
                    flags,
                );
            } else {
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    now.left,
                    now.top,
                    0,
                    0,
                    flags | SWP_NOSIZE,
                );
            }
        }
    }

    pub(crate) fn fit(window: &Window, minimum: (f32, f32)) -> bool {
        if window.fullscreen().is_some()
            || window.is_maximized()
            || window.is_minimized() == Some(true)
        {
            return false;
        }
        let Ok(handle) = window.window_handle() else {
            return false;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return false;
        };
        let hwnd = handle.hwnd.get() as HWND;
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        // All coordinates are physical pixels in this per-monitor-aware process.
        if unsafe { GetWindowRect(hwnd, &mut outer) == 0 || GetClientRect(hwnd, &mut client) == 0 }
        {
            return false;
        }
        let Some((_, work)) = monitor(hwnd) else {
            return false;
        };
        let scale = window.scale_factor();
        let minimum = (
            (f64::from(minimum.0) * scale).ceil() as i32 + outer.right - outer.left - client.right,
            (f64::from(minimum.1) * scale).ceil() as i32 + outer.bottom - outer.top - client.bottom,
        );
        let outer = rect(outer);
        let fitted = fit_rect(outer, work, minimum);
        if fitted == outer {
            return false;
        }
        let [left, top, right, bottom] = fitted;
        unsafe {
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                left,
                top,
                right - left,
                bottom - top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            ) != 0
        }
    }
}

#[cfg(test)]
mod tests;
