//! The monitors, the pointer and their changes, read from Windows.
#![allow(unsafe_code)]
use super::{Client, Monitor};
use exact_painted::desktop::{Pointer, Screens, WindowBounds, WindowBoundsError};
use std::cell::{Cell, OnceCell, RefCell};
use std::mem::{align_of, offset_of, size_of};
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::{Arc, Mutex, MutexGuard};
use windows::{Foundation::TypedEventHandler, UI::ViewManagement::UISettings};
use windows_sys::Win32::{
    Devices::Display::*,
    Foundation::{
        ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, ERROR_NOT_SUPPORTED, ERROR_SUCCESS, HWND,
        LPARAM, POINT, RECT,
    },
    Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR,
        MONITORINFOEXW, MONITOR_DEFAULTTONEAREST,
    },
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

// The values `super::built_in` reads are Windows's.
const _: () = assert!(
    super::INTERNAL == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
        && super::DISPLAYPORT_EMBEDDED == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
        && super::UDI_EMBEDDED == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
        && super::LVDS == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
        && size_of::<super::DevBroadcastHdr>() == size_of::<DEV_BROADCAST_HDR>()
        && align_of::<super::DevBroadcastHdr>() == align_of::<DEV_BROADCAST_HDR>()
        && offset_of!(super::DevBroadcastHdr, size) == offset_of!(DEV_BROADCAST_HDR, dbch_size)
        && offset_of!(super::DevBroadcastHdr, devicetype)
            == offset_of!(DEV_BROADCAST_HDR, dbch_devicetype)
        && size_of::<super::DevBroadcastInterface>()
            == size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>()
        && align_of::<super::DevBroadcastInterface>()
            == align_of::<DEV_BROADCAST_DEVICEINTERFACE_W>()
        && offset_of!(super::DevBroadcastInterface, data1)
            == offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_classguid)
        && offset_of!(super::DevBroadcastInterface, name)
            == offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_name)
        && offset_of!(windows_sys::core::GUID, data1) == 0
        && offset_of!(windows_sys::core::GUID, data2) == 4
        && offset_of!(windows_sys::core::GUID, data3) == 6
        && offset_of!(windows_sys::core::GUID, data4) == 8
        && super::DBT_DEVTYP_DEVICEINTERFACE == DBT_DEVTYP_DEVICEINTERFACE
        && super::MONITOR_GUID.0 == GUID_DEVINTERFACE_MONITOR.data1
        && super::MONITOR_GUID.1 == GUID_DEVINTERFACE_MONITOR.data2
        && super::MONITOR_GUID.2 == GUID_DEVINTERFACE_MONITOR.data3
        && u64::from_ne_bytes(super::MONITOR_GUID.3)
            == u64::from_ne_bytes(GUID_DEVINTERFACE_MONITOR.data4)
        && offset_of!(DISPLAYCONFIG_SOURCE_DEVICE_NAME, header) == 0
        && offset_of!(DISPLAYCONFIG_TARGET_DEVICE_NAME, header) == 0
        && super::WIN32_ERROR_SUCCESS == ERROR_SUCCESS
        && super::WIN32_ERROR_ACCESS_DENIED == ERROR_ACCESS_DENIED
        && super::WIN32_ERROR_NOT_SUPPORTED == ERROR_NOT_SUPPORTED
        && super::WIN32_ERROR_INSUFFICIENT_BUFFER == ERROR_INSUFFICIENT_BUFFER
);

/// A session's label and what to call when the displays change.
type Watcher = (String, Box<dyn Fn() + Send>);

/// The sessions reading the displays. The window's subclass tells them on
/// the loop's thread, and the Text size setting's handler on one of WinRT's.
type Watchers = Arc<Mutex<Vec<Watcher>>>;

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn tell(watchers: &Watchers) {
    for (_, changed) in locked(watchers).iter() {
        changed();
    }
}

/// What the window's subclass shares with the service, both on the loop's
/// thread.
#[derive(Default)]
struct Watch {
    screen_changed: Option<Box<dyn Fn(bool)>>,
    watchers: Watchers,
    /// The monitor the window was on when last compared.
    on: Cell<isize>,
}

impl Watch {
    fn display_changed(&self, monitor_geometry: bool) {
        tell(&self.watchers);
        self.window_changed(monitor_geometry);
    }

    fn window_changed(&self, monitor_geometry: bool) {
        if let Some(changed) = &self.screen_changed {
            changed(monitor_geometry);
        }
    }
}

/// The host's display service for the session window `hwnd`.
struct Displays {
    hwnd: isize,
    /// The window's least client size in CSS pixels, for where it will show.
    minimum: (f32, f32),
    watch: Rc<Watch>,
    /// Whether the display changes are heard.
    hears: Cell<bool>,
    /// The system's settings, made at the first read, for the Text size
    /// setting; `None` where WinRT has none, which reads as the default.
    settings: OnceCell<Option<UISettings>>,
}

/// Report the displays to every session on this thread, measured against
/// the session window `hwnd`, whose client area is at least `minimum` CSS
/// pixels.
pub(crate) fn install(hwnd: isize, minimum: (f32, f32), changed: impl Fn(bool) + 'static) {
    let displays = Rc::new(Displays {
        hwnd,
        minimum,
        watch: Rc::new(Watch {
            screen_changed: Some(Box::new(changed)),
            ..Watch::default()
        }),
        hears: Cell::new(false),
        settings: OnceCell::new(),
    });
    displays.hear_window();
    CURRENT.with(|current| *current.borrow_mut() = Some(displays.clone()));
    exact_painted::desktop::install_displays(displays);
}

thread_local! {
    static CURRENT: RefCell<Option<Rc<Displays>>> = const { RefCell::new(None) };
}

pub(crate) fn orientation() -> Option<exact_runner::ScreenOrientation> {
    CURRENT.with(|current| {
        let current = current.borrow();
        let on = unsafe { MonitorFromWindow(current.as_ref()?.window(), MONITOR_DEFAULTTONEAREST) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if unsafe { GetMonitorInfoW(on, (&mut info as *mut MONITORINFOEXW).cast()) } == 0 {
            return None;
        }
        let rect = info.monitorInfo.rcMonitor;
        Some(
            crate::orientation::screen(&info.szDevice).unwrap_or_else(|| {
                exact_runner::ScreenOrientation::rotated(
                    rect.bottom - rect.top >= rect.right - rect.left,
                    0,
                )
            }),
        )
    })
}

const WM_APP_FLUSH: u32 = WM_APP + 1;
const WATCH_FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const WATCH_MONITORS_MAX: usize = 64;
const REGDB_E_CLASSNOTREG: i32 = 0x80040154u32 as i32;

#[derive(Clone)]
struct WatchHandle {
    hwnd: isize,
    thread: std::thread::ThreadId,
    flush: Arc<super::WatchFlush>,
    settings: Option<UISettings>,
}

struct WatchWindow {
    destroyed: Cell<bool>,
    flush: Arc<super::WatchFlush>,
    settings: Option<UISettings>,
    /// One hidden Per-Monitor-V2 probe window per active monitor `(HMONITOR, HWND)`
    /// so secondary displays deliver `WM_DPICHANGED` to `"exact-monitor-watch"`.
    probes: RefCell<Vec<(isize, isize)>>,
    /// True whenever probe synchronization or monitor enumeration failed, or an
    /// active monitor lacked a probe; `WM_APP_FLUSH` retries before completing.
    probes_dirty: Cell<bool>,
}

static TRACKER: Mutex<super::MonitorTracker> = Mutex::new(super::MonitorTracker::new());
static MONITOR_WATCH: Mutex<Option<WatchHandle>> = Mutex::new(None);

/// Open `UISettings` for tracked snapshots. Returns `Ok(None)` only when the OS
/// does not register `UISettings` (`REGDB_E_CLASSNOTREG`); propagates other
/// WinRT activation failures instead of silently assuming 100 % Text size.
fn open_watch_settings() -> Result<Option<UISettings>, String> {
    exact_painted::com::ensure_mta().map_err(|hr| format!("CoIncrementMTAUsage: {hr}"))?;
    match UISettings::new() {
        Ok(settings) => Ok(Some(settings)),
        Err(err) if err.code().0 == REGDB_E_CLASSNOTREG => Ok(None),
        Err(err) => Err(format!("UISettings::new: {err}")),
    }
}

/// Read `UISettings.TextScaleFactor` inside [`TRACKER`], failing tracked
/// snapshots cleanly instead of coercing WinRT errors to `1.0`.
fn tracked_text_size(settings: Option<&UISettings>) -> Result<f32, String> {
    let Some(s) = settings else {
        return Ok(1.);
    };
    let factor = s
        .TextScaleFactor()
        .map_err(|err| format!("UISettings.TextScaleFactor: {err}"))?;
    if !factor.is_finite() || factor <= 0. {
        return Err(format!(
            "UISettings.TextScaleFactor: invalid value {factor}"
        ));
    }
    Ok((factor as f32).max(1.))
}

/// Keep one hidden Per-Monitor-V2 probe window positioned inside each active
/// monitor's `rcMonitor` so every monitor delivers `WM_DPICHANGED`. Must be
/// called outside [`TRACKER`] so synchronous Win32 window messages cannot re-enter.
fn sync_monitor_probes(
    owner: HWND,
    probes: &RefCell<Vec<(isize, isize)>>,
    monitors: &[(isize, [i32; 4])],
) -> bool {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let active = &monitors[..monitors.len().min(WATCH_MONITORS_MAX)];
    let mut list = probes.borrow_mut();
    let mut to_destroy = Vec::new();
    list.retain(|&(hmon, hwnd)| {
        let keep = active.iter().any(|&(m, _)| m == hmon);
        if !keep {
            to_destroy.push(hwnd);
        }
        keep
    });
    drop(list);
    for hwnd in to_destroy {
        unsafe { DestroyWindow(hwnd as HWND) };
    }
    let mut ok = monitors.len() <= WATCH_MONITORS_MAX;
    for &(hmon, rect) in active {
        let [x, y] = super::probe_origin(rect);
        let existing = probes
            .borrow()
            .iter()
            .find(|&&(m, _)| m == hmon)
            .map(|&(_, h)| h);
        if let Some(hwnd) = existing {
            if unsafe {
                SetWindowPos(
                    hwnd as HWND,
                    null_mut(),
                    x,
                    y,
                    1,
                    1,
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOSENDCHANGING,
                )
            } == 0
            {
                probes.borrow_mut().retain(|&(_, h)| h != hwnd);
                unsafe { DestroyWindow(hwnd as HWND) };
                ok = false;
            }
            continue;
        }
        // Owned by the hidden control window rather than `WS_EX_TOOLWINDOW` so
        // Windows 10/11 omits it from Alt+Tab/taskbar without dropping WM_DPICHANGED.
        let probe = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                windows_sys::w!("STATIC"),
                std::ptr::null(),
                WS_POPUP,
                x,
                y,
                1,
                1,
                owner,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        if probe.is_null() {
            ok = false;
            continue;
        }
        if unsafe { SetWindowSubclass(probe, Some(dpi_probe_proc), 0, hmon as usize) } == 0 {
            unsafe { DestroyWindow(probe) };
            ok = false;
            continue;
        }
        probes.borrow_mut().push((hmon, probe as isize));
    }
    ok
}

fn destroy_monitor_probes(probes: &RefCell<Vec<(isize, isize)>>) {
    let all = std::mem::take(&mut *probes.borrow_mut());
    for (_, hwnd) in all {
        unsafe { DestroyWindow(hwnd as HWND) };
    }
}

/// Synchronize hidden Per-Monitor-V2 probe windows only from a complete monitor
/// enumeration so transient enumeration failures never destroy existing probes.
fn resync_probes(owner: HWND, watch: &WatchWindow) -> Result<(), String> {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let monitors = match enum_monitors().complete() {
        Ok(list) => list,
        Err(err) => {
            watch.probes_dirty.set(true);
            return Err(err);
        }
    };
    let probe_targets: Vec<(isize, [i32; 4])> = monitors
        .iter()
        .map(|(h, i)| (*h as isize, rect_of(i.monitorInfo.rcMonitor)))
        .collect();
    if sync_monitor_probes(owner, &watch.probes, &probe_targets) {
        watch.probes_dirty.set(false);
        Ok(())
    } else {
        watch.probes_dirty.set(true);
        Err("monitor DPI probe registration failed".into())
    }
}

unsafe extern "system" fn dpi_probe_proc(
    window: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    data: usize,
) -> isize {
    unsafe {
        match message {
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(dpi_probe_proc), subclass);
            }
            WM_DPICHANGED => {
                locked(&TRACKER).on_monitor_dpi_changed(data as isize);
                return 0;
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

type WatchReady = Result<(isize, std::thread::ThreadId, Option<UISettings>), String>;

/// Start the dedicated hidden top-level monitor watcher lazily on the first
/// named capture so non-capturing and all-display apps pay nothing before
/// first frame and named capture does not depend on a session HWND.
fn ensure_monitor_watch() -> Result<WatchHandle, String> {
    let mut active = locked(&MONITOR_WATCH);
    if let Some(handle) = active.as_ref() {
        return Ok(handle.clone());
    }
    let flush = Arc::new(super::WatchFlush::new());
    let thread_flush = flush.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel::<WatchReady>(1);
    std::thread::Builder::new()
        .name("exact-monitor-watch".into())
        .spawn(move || run_monitor_watch(tx, thread_flush))
        .map_err(|e| format!("monitor watch thread: {e}"))?;
    match rx.recv() {
        Ok(Ok((hwnd, thread, settings))) => {
            let handle = WatchHandle {
                hwnd,
                thread,
                flush,
                settings,
            };
            *active = Some(handle.clone());
            Ok(handle)
        }
        Ok(Err(err)) => Err(err),
        Err(_) => Err("monitor watch thread exited during startup".into()),
    }
}

/// Drain every `WM_DEVICECHANGE`, `WM_DISPLAYCHANGE`, and `WM_DPICHANGED`
/// already queued on the monitor watcher thread before reconciling [`TRACKER`].
/// On Win32, `GetMessageW` delivers pending sent messages before a posted `WM_APP_FLUSH`.
fn flush_monitor_watch(handle: &WatchHandle) -> Result<(), String> {
    debug_assert_ne!(std::thread::current().id(), handle.thread);
    let token = Arc::as_ptr(&handle.flush) as usize;
    handle.flush.flush(WATCH_FLUSH_TIMEOUT, || {
        if unsafe { PostMessageW(handle.hwnd as HWND, WM_APP_FLUSH, token, handle.hwnd) } == 0 {
            return Err(format!("PostMessageW: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    })
}

fn run_monitor_watch(
    ready: std::sync::mpsc::SyncSender<WatchReady>,
    flush: Arc<super::WatchFlush>,
) {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let settings = match open_watch_settings() {
        Ok(settings) => settings,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    // A hidden top-level window (not HWND_MESSAGE) receives both broadcast
    // WM_DISPLAYCHANGE and RegisterDeviceNotificationW WM_DEVICECHANGE.
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            windows_sys::w!("STATIC"),
            std::ptr::null(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        let _ = ready.send(Err(format!(
            "CreateWindowExW: {}",
            std::io::Error::last_os_error()
        )));
        return;
    }
    let win = Rc::new(WatchWindow {
        destroyed: Cell::new(false),
        flush: flush.clone(),
        settings: settings.clone(),
        probes: RefCell::new(Vec::new()),
        probes_dirty: Cell::new(false),
    });
    let data = Rc::into_raw(win.clone());
    // The window owns this Rc until WM_NCDESTROY.
    if unsafe { SetWindowSubclass(hwnd, Some(monitor_watch_proc), 0, data as usize) } == 0 {
        let err = std::io::Error::last_os_error();
        unsafe {
            drop(Rc::from_raw(data));
            DestroyWindow(hwnd);
        }
        let _ = ready.send(Err(format!("SetWindowSubclass: {err}")));
        return;
    }
    let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
        dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
        dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
        dbcc_classguid: GUID_DEVINTERFACE_MONITOR,
        ..Default::default()
    };
    let notify = unsafe {
        RegisterDeviceNotificationW(
            hwnd,
            std::ptr::from_ref(&filter).cast(),
            DEVICE_NOTIFY_WINDOW_HANDLE,
        )
    };
    if notify.is_null() {
        let err = std::io::Error::last_os_error();
        unsafe { DestroyWindow(hwnd) };
        let _ = ready.send(Err(format!("RegisterDeviceNotificationW: {err}")));
        return;
    }
    if let Err(err) = resync_probes(hwnd, &win) {
        destroy_monitor_probes(&win.probes);
        unsafe {
            UnregisterDeviceNotification(notify);
            DestroyWindow(hwnd);
        }
        let _ = ready.send(Err(err));
        return;
    }
    let text_token = match settings.as_ref() {
        Some(s) => {
            let changed = TypedEventHandler::new(|_, _| {
                locked(&TRACKER).on_text_scale_change();
                Ok(())
            });
            match s.TextScaleFactorChanged(&changed) {
                Ok(token) => Some(token),
                Err(err) => {
                    destroy_monitor_probes(&win.probes);
                    unsafe {
                        UnregisterDeviceNotification(notify);
                        DestroyWindow(hwnd);
                    }
                    let _ = ready.send(Err(format!("UISettings.TextScaleFactorChanged: {err}")));
                    return;
                }
            }
        }
        None => None,
    };
    locked(&TRACKER).watch(true);
    if ready
        .send(Ok((
            hwnd as isize,
            std::thread::current().id(),
            settings.clone(),
        )))
        .is_ok()
    {
        let mut msg = MSG::default();
        while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    if let (Some(s), Some(token)) = (settings.as_ref(), text_token) {
        let _ = s.RemoveTextScaleFactorChanged(token);
    }
    destroy_monitor_probes(&win.probes);
    unsafe {
        UnregisterDeviceNotification(notify);
        if !win.destroyed.get() {
            DestroyWindow(hwnd);
        }
    }
    {
        let mut active = locked(&MONITOR_WATCH);
        locked(&TRACKER).watch(false);
        *active = None;
    }
    flush.close();
}

unsafe extern "system" fn monitor_watch_proc(
    window: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    data: usize,
) -> isize {
    unsafe {
        match message {
            WM_NCDESTROY => {
                let watch = data as *const WatchWindow;
                destroy_monitor_probes(&(*watch).probes);
                (*watch).destroyed.set(true);
                RemoveWindowSubclass(window, Some(monitor_watch_proc), subclass);
                drop(Rc::from_raw(watch));
                PostQuitMessage(0);
            }
            WM_APP_FLUSH => {
                let watch = data as *const WatchWindow;
                if wparam == Arc::as_ptr(&(*watch).flush) as usize && lparam == window as isize {
                    let res = if (*watch).probes_dirty.get() {
                        resync_probes(window, &*watch)
                    } else {
                        Ok(())
                    };
                    (*watch).flush.complete_one(res);
                    return 0;
                }
            }
            WM_DEVICECHANGE => {
                let watch = data as *const WatchWindow;
                if wparam == DBT_DEVICEREMOVECOMPLETE as usize && lparam != 0 {
                    if let Some(path) = super::removed_monitor_path(lparam as *const u8) {
                        locked(&TRACKER).on_device_removed(&path);
                    }
                }
                if matches!(
                    wparam as u32,
                    DBT_DEVICEREMOVECOMPLETE | DBT_DEVICEARRIVAL | DBT_DEVNODES_CHANGED
                ) {
                    if let Err(err) = resync_probes(window, &*watch) {
                        let covered: Vec<isize> =
                            (*watch).probes.borrow().iter().map(|&(m, _)| m).collect();
                        locked(&TRACKER).on_probe_gap(&covered, &err);
                    }
                }
            }
            WM_DISPLAYCHANGE => {
                let watch = data as *const WatchWindow;
                let _dpi = crate::screen_capture::os::Dpi::new();
                let probe_err = resync_probes(window, &*watch).err();
                let covered: Vec<isize> =
                    (*watch).probes.borrow().iter().map(|&(m, _)| m).collect();
                let mut tracker = locked(&TRACKER);
                if tracker.is_watching() {
                    match tracked_text_size((*watch).settings.as_ref()) {
                        Ok(text_size) => {
                            let enumerated = enum_monitors();
                            let mut read_err = enumerated.error.or(probe_err);
                            let mut verified = Vec::with_capacity(enumerated.items.len());
                            let mut missing_probe = false;
                            for (h, i) in enumerated.items {
                                let hmon = h as isize;
                                if !covered.contains(&hmon) {
                                    missing_probe = true;
                                    if read_err.is_none() {
                                        read_err = Some("monitor DPI probe missing".into());
                                    }
                                    continue;
                                }
                                let (mut dpi, mut unused) = (96, 96);
                                let hr =
                                    GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused);
                                if hr < 0 {
                                    if read_err.is_none() {
                                        read_err = Some(format!(
                                            "GetDpiForMonitor: HRESULT 0x{:08x}",
                                            hr as u32
                                        ));
                                    }
                                    continue;
                                }
                                verified.push((
                                    hmon,
                                    text(&i.szDevice).to_vec(),
                                    rect_of(i.monitorInfo.rcMonitor),
                                    super::scale(dpi.max(1), text_size).to_bits(),
                                ));
                            }
                            if missing_probe {
                                (*watch).probes_dirty.set(true);
                            }
                            tracker.on_display_change(&verified, read_err.as_deref());
                        }
                        Err(err) => {
                            tracker.on_display_change(&[], Some(&err));
                        }
                    }
                }
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

fn new_settings() -> Option<UISettings> {
    exact_painted::com::ensure_mta().ok()?;
    UISettings::new().ok()
}

fn text_size_of(s: Option<&UISettings>) -> f32 {
    s.and_then(|s| s.TextScaleFactor().ok())
        .map_or(1., |v| (v as f32).max(1.))
}

fn rect_of(r: RECT) -> [i32; 4] {
    [r.left, r.top, r.right, r.bottom]
}

fn enum_monitors() -> super::SnapshotPart<(HMONITOR, MONITORINFOEXW)> {
    let mut state = super::SnapshotPart::ok(Vec::new());
    let ptr = std::ptr::from_mut(&mut state) as LPARAM;
    let ok = unsafe { EnumDisplayMonitors(null_mut(), std::ptr::null(), Some(each), ptr) };
    if ok == 0 && state.error.is_none() {
        state.error = Some(format!(
            "EnumDisplayMonitors: {}",
            std::io::Error::last_os_error()
        ));
    }
    state
}

/// The current session window's client area, if a session window is installed on this thread.
pub(crate) fn current_client() -> Option<Client> {
    CURRENT.with(|current| current.borrow().as_deref().and_then(Displays::client))
}

/// Best-effort enumeration of live monitors for display geometry and window lookups.
pub(crate) fn monitors_best_effort() -> Result<Vec<Monitor>, String> {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let text_size = CURRENT.with(|current| match current.borrow().as_deref() {
        Some(d) => d.text_size(),
        None => text_size_of(new_settings().as_ref()),
    });
    monitors_snapshot(text_size).best_effort()
}

/// Convert a CSS-pixel `setBounds` rectangle into `(physical_outer, work_area, target_dpi)`
/// using the same monitor layout and Text size setting as `getScreenDetails()`.
pub(crate) fn target_monitor_for_css(
    css: [f64; 4],
) -> Result<([i32; 4], [i32; 4], u32), &'static str> {
    let monitors = monitors_best_effort().map_err(|_| "no display")?;
    let (phys, best) = super::css_rect_to_physical(&monitors, css)?;
    let monitor = &monitors[best];
    let (mut dpi, mut unused) = (96, 96);
    if unsafe {
        GetDpiForMonitor(
            monitor.id.0 as HMONITOR,
            MDT_EFFECTIVE_DPI,
            &mut dpi,
            &mut unused,
        )
    } < 0
        || dpi == 0
    {
        dpi = (monitor.scale * 96.0).round().max(96.0) as u32;
    }
    Ok((phys, monitor.work, dpi))
}

/// No HWND is needed to enumerate the real desktop. A hidden window's
/// clientRect is where it will show, at the DPI it will then have
/// (`crate::placement`); a session without one reports null clientRect.
/// When `track` is true (a named display capture), the standalone monitor
/// watcher is started lazily on first use, pending watcher notifications are
/// drained, and live monitor instances are reconciled from a complete snapshot
/// (reading `TextScaleFactor` inside [`TRACKER`] from the cached `UISettings`);
/// all-display capture (`track == false`) keeps best-effort display-config metadata.
pub(crate) fn capture_snapshot(
    track: bool,
) -> Result<Vec<(exact_painted::desktop::Screen, Monitor)>, String> {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let client = current_client();
    let monitors = if track {
        let watch = ensure_monitor_watch()?;
        flush_monitor_watch(&watch)?;
        super::MonitorTracker::snapshot(&TRACKER, || {
            let text_size = tracked_text_size(watch.settings.as_ref())?;
            monitors_snapshot(text_size).complete()
        })?
    } else {
        monitors_best_effort()?
    };
    Ok(super::capture_rects(&monitors, client))
}

/// Drain pending watcher notifications and verify that `monitor` is still the
/// same live monitor instance (`Ok(true)`), distinguishing a real change or
/// removal (`Ok(false)` -> `NotFoundError`) from an unresolved read failure
/// (`Err(reason)` -> `EncodingError`).
pub(crate) fn verify_tracked_monitor(monitor: &Monitor) -> Result<bool, String> {
    let _dpi = crate::screen_capture::os::Dpi::new();
    let watch = ensure_monitor_watch()?;
    flush_monitor_watch(&watch)?;
    super::MonitorTracker::verify_snapshot(&TRACKER, monitor, || {
        let text_size = tracked_text_size(watch.settings.as_ref())?;
        monitors_snapshot(text_size).complete()
    })
}

unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, state: LPARAM) -> i32 {
    let state = unsafe { &mut *(state as *mut super::SnapshotPart<(HMONITOR, MONITORINFOEXW)>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast()) } == 0 {
        if state.error.is_none() {
            state.error = Some(format!(
                "GetMonitorInfoW: {}",
                std::io::Error::last_os_error()
            ));
        }
        // Keep enumerating so best-effort display readers retain other monitors.
        return 1;
    }
    state.items.push((monitor, info));
    1
}

/// A fixed UTF-16 buffer up to its terminator.
fn text(wide: &[u16]) -> &[u16] {
    &wide[..wide.iter().position(|&c| c == 0).unwrap_or(wide.len())]
}

type Target = (Vec<u16>, String, bool, Option<(u32, i32, u32)>, String);

/// Each active path's GDI device name (`\\.\DISPLAY1`), its monitor's EDID
/// name, whether it is a built-in panel, its target, and its PnP interface path.
/// Returns `Ok(empty)` in Remote Desktop / non-WDDM sessions (`ERROR_ACCESS_DENIED`
/// / `ERROR_NOT_SUPPORTED`), and marks transient failures as incomplete so
/// capture reconciliation preserves tracked monitor instances.
fn targets() -> super::SnapshotPart<Target> {
    let flags = QDC_ONLY_ACTIVE_PATHS;
    let mut path = Vec::new();
    let mut queried = false;
    for _ in 0..4 {
        let (mut paths, mut modes) = (0, 0);
        let rc = unsafe { GetDisplayConfigBufferSizes(flags, &mut paths, &mut modes) };
        match super::classify_display_config(rc) {
            super::DisplayConfigStatus::Ok => {}
            super::DisplayConfigStatus::Unavailable => {
                return super::SnapshotPart::ok(Vec::new());
            }
            super::DisplayConfigStatus::Retry | super::DisplayConfigStatus::Failed(_) => {
                return super::SnapshotPart::err(format!(
                    "GetDisplayConfigBufferSizes: error {rc}"
                ));
            }
        }
        path.resize(paths as usize, DISPLAYCONFIG_PATH_INFO::default());
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        let (p, m) = (path.as_mut_ptr(), mode.as_mut_ptr());
        let rc = unsafe { QueryDisplayConfig(flags, &mut paths, p, &mut modes, m, null_mut()) };
        match super::classify_display_config(rc) {
            super::DisplayConfigStatus::Ok => {
                path.truncate(paths as usize);
                queried = true;
                break;
            }
            super::DisplayConfigStatus::Retry => path.clear(),
            super::DisplayConfigStatus::Unavailable => {
                return super::SnapshotPart::ok(Vec::new());
            }
            super::DisplayConfigStatus::Failed(_) => {
                return super::SnapshotPart::err(format!("QueryDisplayConfig: error {rc}"));
            }
        }
    }
    if !queried {
        return super::SnapshotPart::err(
            "QueryDisplayConfig: topology changed across retries".into(),
        );
    }
    let header = |kind, size: usize, adapter, id| DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size as u32,
        adapterId: adapter,
        id,
    };
    let mut out = super::SnapshotPart::ok(Vec::with_capacity(path.len()));
    for p in &path {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                p.sourceInfo.adapterId,
                p.sourceInfo.id,
            ),
            ..Default::default()
        };
        let rc = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut source).cast()) };
        if rc != 0 {
            if out.error.is_none() {
                out.error = Some(format!("DisplayConfigGetDeviceInfo(source): error {rc}"));
            }
            continue;
        }
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
            header: header(
                DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(),
                p.targetInfo.adapterId,
                p.targetInfo.id,
            ),
            ..Default::default()
        };
        // Bit 0 is `friendlyNameFromEdid`: without it the name is not the monitor's.
        let rc = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut target).cast()) };
        let ok = match super::classify_display_config(rc as u32) {
            super::DisplayConfigStatus::Ok => true,
            super::DisplayConfigStatus::Unavailable => false,
            super::DisplayConfigStatus::Retry | super::DisplayConfigStatus::Failed(_) => {
                if out.error.is_none() {
                    out.error = Some(format!("DisplayConfigGetDeviceInfo(target): error {rc}"));
                }
                false
            }
        };
        let named = ok && unsafe { target.flags.Anonymous.value } & 1 != 0;
        let s = |w, on| String::from_utf16_lossy(if on { text(w) } else { &[] });
        let (a, tid) = (p.targetInfo.adapterId, p.targetInfo.id);
        out.items.push((
            text(&source.viewGdiDeviceName).to_vec(),
            s(&target.monitorFriendlyDeviceName, named),
            super::built_in(p.targetInfo.outputTechnology),
            Some((a.LowPart, a.HighPart, tid)),
            s(&target.monitorDevicePath, ok),
        ));
    }
    out
}

/// Every monitor, at the Text size setting `text_size`.
fn monitors_snapshot(text_size: f32) -> super::SnapshotPart<Monitor> {
    let enumerated = enum_monitors();
    let targets = targets();
    let mut error = enumerated.error.or(targets.error);
    let items = enumerated
        .items
        .into_iter()
        .map(|(handle, info)| {
            let (mut dpi, mut unused) = (96, 96);
            let hr = unsafe { GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi, &mut unused) };
            if hr < 0 {
                if error.is_none() {
                    error = Some(format!("GetDpiForMonitor: HRESULT 0x{:08x}", hr as u32));
                }
                dpi = 96;
            }
            let device_wide = text(&info.szDevice);
            let (label, internal, target, path) = targets
                .items
                .iter()
                .find(|t| t.0 == device_wide)
                .map(|t| (t.1.clone(), t.2, t.3, t.4.clone()))
                .unwrap_or_default();
            Monitor {
                rect: rect_of(info.monitorInfo.rcMonitor),
                work: rect_of(info.monitorInfo.rcWork),
                scale: super::scale(dpi.max(1), text_size),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                internal,
                label,
                id: (handle as isize, device_wide.to_vec(), target, path),
                instance: 0,
            }
        })
        .collect();
    super::SnapshotPart { items, error }
}

impl Displays {
    fn window(&self) -> HWND {
        self.hwnd as HWND
    }

    fn client(&self) -> Option<Client> {
        let shown = crate::placement::shown_now(self.hwnd, self.minimum)?;
        (shown.client.dpi != 0).then_some(shown.client)
    }

    fn settings(&self) -> Option<&UISettings> {
        self.settings.get_or_init(new_settings).as_ref()
    }

    /// `UISettings.TextScaleFactor`, which Chromium reads for the same
    /// product (`ui/display/win/uwp_text_scale_factor.cc`): 1 or more, and 1
    /// where it cannot be read.
    fn text_size(&self) -> f32 {
        text_size_of(self.settings())
    }

    /// The monitors, and the index of the one holding most of the window.
    /// Keeps every monitor that succeeded even if another vanished mid-read.
    fn read(&self) -> (Vec<Monitor>, Option<usize>) {
        let read = monitors_snapshot(self.text_size()).items;
        let on = unsafe { MonitorFromWindow(self.window(), MONITOR_DEFAULTTONEAREST) } as isize;
        let current = read.iter().position(|m| m.id.0 == on);
        (read, current)
    }

    /// The first displays resource starts watching the Text size setting.
    fn hear(&self) {
        if self.hears.replace(true) {
            return;
        }
        if let Some(settings) = self.settings() {
            let watchers = self.watch.watchers.clone();
            let changed = TypedEventHandler::new(move |_, _| {
                tell(&watchers);
                Ok(())
            });
            // The registration lasts as long as `settings`, which this keeps.
            if let Err(error) = settings.TextScaleFactorChanged(&changed) {
                eprintln!("exact-windows: text-size changes for the displays: {error}");
            }
        }
    }

    fn hear_window(&self) {
        let on = unsafe { MonitorFromWindow(self.window(), MONITOR_DEFAULTTONEAREST) };
        self.watch.on.set(on as isize);
        let data = Rc::into_raw(self.watch.clone());
        // The window owns this reference until WM_NCDESTROY.
        if unsafe { SetWindowSubclass(self.window(), Some(heard), 0, data as usize) } == 0 {
            unsafe { drop(Rc::from_raw(data)) };
            eprintln!("exact-windows: could not observe display changes");
        }
    }
}

impl exact_painted::desktop::Displays for Displays {
    fn screens(&self) -> Screens {
        let (read, current) = self.read();
        super::screens(&read, current, self.client())
    }

    fn pointer(&self) -> Option<Pointer> {
        let mut at = POINT { x: 0, y: 0 };
        // Fails where the process may not read the input desktop.
        if unsafe { GetCursorPos(&mut at) } == 0 {
            return None;
        }
        let (read, current) = self.read();
        let holder = unsafe { MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST) } as isize;
        let on = read.iter().position(|m| m.id.0 == holder)?;
        super::pointer(&read, current, on, [at.x, at.y], self.client())
    }

    fn window_bounds(&self) -> Result<WindowBounds, WindowBoundsError> {
        let outer = crate::placement::outer_bounds_now(self.hwnd, self.minimum).ok_or(
            WindowBoundsError::InvalidState("getWindowBounds needs a session window"),
        )?;
        let (read, current) = self.read();
        super::physical_rect_to_css(&read, current, outer)
            .ok_or(WindowBoundsError::NotSupported("no display"))
    }

    fn watch_displays(&self, session: &str, changed: Box<dyn Fn() + Send>) {
        locked(&self.watch.watchers).push((session.to_owned(), changed));
        self.hear();
    }

    fn unwatch_displays(&self, session: &str) {
        locked(&self.watch.watchers).retain(|(s, _)| s != session);
    }
}

unsafe extern "system" fn heard(
    window: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    data: usize,
) -> isize {
    unsafe {
        let watch = data as *const Watch;
        match message {
            WM_NCDESTROY => {
                RemoveWindowSubclass(window, Some(heard), subclass);
                drop(Rc::from_raw(watch));
            }
            WM_DISPLAYCHANGE => (*watch).display_changed(true),
            WM_DPICHANGED => (*watch).display_changed(false),
            WM_STYLECHANGED if wparam as i32 == GWL_STYLE => {
                let style = &*(lparam as *const STYLESTRUCT);
                if (style.styleOld ^ style.styleNew) & WS_OVERLAPPEDWINDOW != 0 {
                    (*watch).window_changed(false);
                }
            }
            WM_SHOWWINDOW => (*watch).window_changed(false),
            WM_SETTINGCHANGE if wparam == SPI_SETWORKAREA as usize => tell(&(*watch).watchers),
            WM_WINDOWPOSCHANGED => {
                let on = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) as isize;
                if (*watch).on.replace(on) != on {
                    (*watch).display_changed(false);
                }
            }
            _ => {}
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}
