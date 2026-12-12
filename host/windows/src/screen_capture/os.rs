//! GDI all-display stills and Win32 window discovery / identity.
#![allow(unsafe_code)]

use super::{process_name_parts, HitTarget, WindowCheck, WindowInfo, WindowKey};
use exact_painted::screen_capture::Failure;
use std::mem::size_of;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
        Gdi::*,
    },
    System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::HiDpi::{
        SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    },
    UI::WindowsAndMessaging::*,
};

const MAX_ENUM_WINDOWS: usize = 4096;
const MAX_TITLE_UNITS: usize = 4096;
const MAX_PATH_UNITS: usize = 1024;
const MAX_CLASS_UNITS: usize = 128;

/// Enumeration, window bounds, and BitBlt all use physical pixels, including without HWND.
pub(crate) struct Dpi(DPI_AWARENESS_CONTEXT);
impl Dpi {
    pub(crate) fn new() -> Self {
        Self(unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) })
    }
}
impl Drop for Dpi {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { SetThreadDpiAwarenessContext(self.0) };
        }
    }
}

struct Bitmap {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.memory.is_null() {
                DeleteDC(self.memory);
            }
            if !self.screen.is_null() {
                ReleaseDC(null_mut(), self.screen);
            }
        }
    }
}

struct ProcessHandle(HANDLE);
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn failure(op: &str) -> Failure {
    let err = std::io::Error::last_os_error();
    ("EncodingError", format!("{op}: {err}"))
}

/// Plain all-display GDI still (`SRCCOPY | CAPTUREBLT`) with no capture border.
pub(super) fn capture_gdi(r: [i32; 4], (w, h): (u32, u32)) -> Result<Vec<u8>, Failure> {
    let _dpi = Dpi::new();
    let width = i32::try_from(w).map_err(|_| failure("display width"))?;
    let height = i32::try_from(h).map_err(|_| failure("display height"))?;
    unsafe {
        let mut image = Bitmap {
            screen: GetDC(null_mut()),
            memory: null_mut(),
            bitmap: null_mut(),
            previous: null_mut(),
        };
        if image.screen.is_null() {
            return Err(failure("GetDC"));
        }
        image.memory = CreateCompatibleDC(image.screen);
        if image.memory.is_null() {
            return Err(failure("CreateCompatibleDC"));
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = null_mut();
        image.bitmap = CreateDIBSection(
            image.screen,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        if image.bitmap.is_null() || bits.is_null() {
            return Err(failure("CreateDIBSection"));
        }
        image.previous = SelectObject(image.memory, image.bitmap);
        if image.previous.is_null() || image.previous as isize == -1 {
            image.previous = null_mut();
            return Err(failure("SelectObject"));
        }
        if BitBlt(
            image.memory,
            0,
            0,
            width,
            height,
            image.screen,
            r[0],
            r[1],
            SRCCOPY | CAPTUREBLT,
        ) == 0
        {
            return Err(failure("BitBlt"));
        }
        // CreateDIBSection requires a GDI flush before reading its memory:
        // https://learn.microsoft.com/windows/win32/api/wingdi/nf-wingdi-createdibsection
        if GdiFlush() == 0 {
            return Err(failure("GdiFlush"));
        }
        let count = width as usize * height as usize * 4;
        let mut pixels = std::slice::from_raw_parts(bits.cast::<u8>(), count).to_vec();
        super::rgba(&mut pixels);
        Ok(pixels)
    }
}

fn rect_array(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

fn open_process_limited(pid: u32) -> Option<ProcessHandle> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    (!handle.is_null()).then_some(ProcessHandle(handle))
}

fn process_created(pid: u32) -> u64 {
    let Some(proc) = open_process_limited(pid) else {
        return 0;
    };
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    if unsafe { GetProcessTimes(proc.0, &mut created, &mut exit, &mut kernel, &mut user) } == 0 {
        return 0;
    }
    (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
}

fn process_app_info(pid: u32) -> (String, Option<String>) {
    let Some(proc) = open_process_limited(pid) else {
        return (String::new(), None);
    };
    let mut buf = vec![0u16; MAX_PATH_UNITS];
    let mut len = buf.len() as u32;
    if unsafe { QueryFullProcessImageNameW(proc.0, 0, buf.as_mut_ptr(), &mut len) } == 0 || len == 0
    {
        return (String::new(), None);
    }
    let full = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    process_name_parts(&full)
}

fn window_key(hwnd: HWND) -> Option<WindowKey> {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
        return None;
    }
    let mut pid = 0u32;
    let tid = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if tid == 0 || pid == 0 {
        return None;
    }
    Some(WindowKey {
        hwnd: hwnd as isize,
        pid,
        created: process_created(pid),
    })
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; MAX_CLASS_UNITS];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())])
}

fn window_title(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let cap = ((len as usize) + 1).min(MAX_TITLE_UNITS);
    let mut buf = vec![0u16; cap];
    let read = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if read <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(read as usize).min(buf.len())])
}

fn is_shell_desktop(hwnd: HWND) -> bool {
    let shell = unsafe { GetShellWindow() };
    let desktop = unsafe { GetDesktopWindow() };
    if hwnd == shell || hwnd == desktop {
        return true;
    }
    matches!(window_class_name(hwnd).as_str(), "Progman" | "WorkerW")
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            std::ptr::from_mut(&mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    hr == 0 && cloaked != 0
}

fn is_click_through(hwnd: HWND) -> bool {
    let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if (ex & WS_EX_LAYERED != 0) && (ex & WS_EX_TRANSPARENT != 0) {
        return true;
    }
    if ex & WS_EX_LAYERED != 0 {
        let (mut alpha, mut flags) = (255u8, 0u32);
        if unsafe { GetLayeredWindowAttributes(hwnd, null_mut(), &mut alpha, &mut flags) } != 0
            && (flags & LWA_ALPHA != 0)
            && alpha == 0
        {
            return true;
        }
    }
    false
}

/// Physical `(window_rect, extended_frame_bounds)` for `hwnd`.
fn window_bounds(hwnd: HWND) -> Option<([i32; 4], [i32; 4])> {
    let mut win_rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut win_rect) } == 0 {
        return None;
    }
    let win = rect_array(win_rect);
    let mut ext_rect = RECT::default();
    let hr = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            std::ptr::from_mut(&mut ext_rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    let ext = if hr == 0 { rect_array(ext_rect) } else { win };
    (ext[2] > ext[0] && ext[3] > ext[1]).then_some((win, ext))
}

fn is_capturable_top_level(hwnd: HWND, for_point_hit: bool) -> bool {
    if hwnd.is_null() || unsafe { IsWindow(hwnd) } == 0 {
        return false;
    }
    if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
        return false;
    }
    if unsafe { IsWindowVisible(hwnd) } == 0 || unsafe { IsIconic(hwnd) } != 0 {
        return false;
    }
    if is_shell_desktop(hwnd) || is_cloaked(hwnd) {
        return false;
    }
    if for_point_hit && is_click_through(hwnd) {
        return false;
    }
    true
}

fn read_window_info(hwnd: HWND) -> Option<WindowInfo> {
    let key = window_key(hwnd)?;
    let (window_rect, ext_bounds) = window_bounds(hwnd)?;
    let title = window_title(hwnd);
    let (app_name, process_name) = process_app_info(key.pid);
    Some(WindowInfo {
        key,
        title,
        app_name,
        process_name,
        window_rect,
        ext_bounds,
    })
}

/// True while the window still exists (including while minimized), so session
/// handles survive minimize and restore and are pruned once closed.
pub(super) fn is_window_live(key: WindowKey) -> bool {
    window_key(key.hwnd as HWND) == Some(key)
}

/// Inspect a handle's live capturable state without allocating app metadata.
pub(super) fn window_state(key: WindowKey) -> WindowCheck {
    let _dpi = Dpi::new();
    let hwnd = key.hwnd as HWND;
    if !is_window_live(key) || !is_capturable_top_level(hwnd, false) {
        return WindowCheck::GoneOrHidden;
    }
    match window_bounds(hwnd) {
        Some((_, ext_bounds)) => WindowCheck::Present(ext_bounds),
        None => WindowCheck::GoneOrHidden,
    }
}

/// Full metadata and bounds for an existing handle's window if currently capturable.
pub(super) fn window_info_for_key(key: WindowKey) -> Option<WindowInfo> {
    let _dpi = Dpi::new();
    let hwnd = key.hwnd as HWND;
    if !is_window_live(key) || !is_capturable_top_level(hwnd, false) {
        return None;
    }
    read_window_info(hwnd)
}

struct Region(HRGN);
impl Drop for Region {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DeleteObject(self.0) };
        }
    }
}

/// True when physical point `at` falls inside `hwnd`'s window region (or `hwnd`
/// has no custom region). `GetWindowRgn` coordinates are relative to
/// `GetWindowRect`'s upper-left corner.
fn point_in_window_region(hwnd: HWND, win_rect: [i32; 4], at: [i32; 2]) -> bool {
    let rgn = Region(unsafe { CreateRectRgn(0, 0, 0, 0) });
    if rgn.0.is_null() {
        return true;
    }
    let kind = unsafe { GetWindowRgn(hwnd, rgn.0) };
    if kind == ERROR {
        // No custom region is set on this window; full bounds apply.
        return true;
    }
    if kind == NULLREGION {
        return false;
    }
    let local_x = at[0].saturating_sub(win_rect[0]);
    let local_y = at[1].saturating_sub(win_rect[1]);
    unsafe { PtInRegion(rgn.0, local_x, local_y) != 0 }
}

struct EnumHit {
    point: [i32; 2],
    seen: usize,
    found: HWND,
}

unsafe extern "system" fn enum_at_point(hwnd: HWND, lparam: LPARAM) -> i32 {
    let state = unsafe { &mut *(lparam as *mut EnumHit) };
    if state.seen >= MAX_ENUM_WINDOWS {
        return 0;
    }
    state.seen += 1;
    if !is_capturable_top_level(hwnd, true) {
        return 1;
    }
    if let Some((win_rect, ext)) = window_bounds(hwnd) {
        if super::point_in_window(ext, state.point, || {
            point_in_window_region(hwnd, win_rect, state.point)
        }) {
            state.found = hwnd;
            return 0;
        }
    }
    1
}

fn enum_window_at_point(at: [i32; 2]) -> Option<isize> {
    let mut state = EnumHit {
        point: at,
        seen: 0,
        found: null_mut(),
    };
    unsafe {
        EnumWindows(
            Some(enum_at_point),
            std::ptr::from_mut(&mut state) as LPARAM,
        )
    };
    (!state.found.is_null()).then_some(state.found as isize)
}

/// Topmost capturable window that receives a click at physical point `at`.
/// Uses Win32 `WindowFromPoint` so shaped windows (`SetWindowRgn`) and
/// per-pixel transparent holes (`UpdateLayeredWindow`) fall through to the
/// window underneath, then resolves the hit window to its `GA_ROOT` top-level
/// window. Falls back to region-aware Z-order enumeration only when
/// `WindowFromPoint` hits a non-capturable non-shell overlay.
pub(super) fn window_at_physical_point(at: [i32; 2]) -> Option<WindowInfo> {
    let _dpi = Dpi::new();
    let hit = unsafe { WindowFromPoint(POINT { x: at[0], y: at[1] }) };
    let target = if hit.is_null() {
        HitTarget::DesktopOrNone
    } else {
        let root = unsafe { GetAncestor(hit, GA_ROOT) };
        let root = if root.is_null() { hit } else { root };
        if is_shell_desktop(hit) || is_shell_desktop(root) {
            HitTarget::DesktopOrNone
        } else if is_capturable_top_level(root, true) && window_bounds(root).is_some() {
            HitTarget::Capturable(root as isize)
        } else {
            HitTarget::SkipOverlay
        }
    };
    let found = super::resolve_window_at_point(target, || enum_window_at_point(at))?;
    read_window_info(found as HWND)
}

struct EnumPid {
    pid: u32,
    seen: usize,
    found: HWND,
}

unsafe extern "system" fn enum_for_pid(hwnd: HWND, lparam: LPARAM) -> i32 {
    let state = unsafe { &mut *(lparam as *mut EnumPid) };
    if state.seen >= MAX_ENUM_WINDOWS {
        return 0;
    }
    state.seen += 1;
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == state.pid && is_capturable_top_level(hwnd, false) && window_bounds(hwnd).is_some() {
        state.found = hwnd;
        return 0;
    }
    1
}

/// Foreground capturable top-level window (or its process's topmost capturable
/// window when foreground is a non-capturable helper), excluding the desktop shell.
pub(super) fn frontmost_window() -> Option<WindowInfo> {
    let _dpi = Dpi::new();
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_null() || is_shell_desktop(fg) {
        return None;
    }
    let root = unsafe { GetAncestor(fg, GA_ROOT) };
    let candidate = if root.is_null() { fg } else { root };
    if is_shell_desktop(candidate) {
        return None;
    }
    if is_capturable_top_level(candidate, false) {
        if let Some(info) = read_window_info(candidate) {
            return Some(info);
        }
    }
    let mut pid = 0u32;
    let _ = unsafe { GetWindowThreadProcessId(candidate, &mut pid) };
    if pid == 0 {
        return None;
    }
    let mut state = EnumPid {
        pid,
        seen: 0,
        found: null_mut(),
    };
    unsafe { EnumWindows(Some(enum_for_pid), std::ptr::from_mut(&mut state) as LPARAM) };
    if state.found.is_null() {
        return None;
    }
    read_window_info(state.found)
}
