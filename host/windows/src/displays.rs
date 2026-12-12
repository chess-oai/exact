//! The displays and the pointer (LLP 1178 D1, D2, D6): this host's
//! `exact_painted::desktop::Displays`, which `@exact/window-management` reads.
//!
//! - Windows reports each monitor in physical pixels, and the web's space is
//!   CSS pixels with one origin. The monitors are laid out into it as
//!   Chromium lays them out (`ui/display/win/screen_win.cc`,
//!   `scaling_util.cc`, `ui/display/display_layout.cc`): each rectangle over
//!   its own scale, then placed against the neighbour it touches, the primary
//!   first, and moved apart where rounding made two overlap. The layout's
//!   arithmetic is `f32` because Chromium's is, and a monitor's scale is
//!   Chromium's ([`scale`]), so an app reads what a page in Chrome reads on
//!   the same machine.
//! - `clientRect`, `clientX` and `clientY` are not in that space. A window
//!   has one scale, its DPI's, so each is a physical position less the
//!   client area's origin, over the window's scale. A hidden window's client
//!   area and scale are those it will have once shown (`crate::placement`).
//! - `currentScreen` is `MonitorFromWindow`'s nearest monitor, which holds
//!   the largest part of the window; the pointer's is `MonitorFromPoint`'s.
//! - While a session reads the displays, a subclass of the window hears
//!   `WM_DISPLAYCHANGE`, `WM_DPICHANGED` and the work area's
//!   `WM_SETTINGCHANGE`, and compares the window's monitor after each
//!   `WM_WINDOWPOSCHANGED`, since a move between two monitors at one scale
//!   sends none of the first three; `UISettings` tells of the Text size
//!   setting.
//! - A run with no window has no monitors to measure against: its one
//!   display is the buffer it paints ([`install_headless`]).

use exact_painted::desktop::{Pointer, Screen, Screens, WindowBounds};
#[cfg(any(windows, test))]
use std::collections::VecDeque;
#[cfg(any(windows, test))]
use std::sync::{mpsc, Mutex};
#[cfg(any(windows, test))]
use std::time::Duration;

#[cfg(windows)]
mod os;
#[cfg(windows)]
pub(crate) use os::{
    capture_snapshot, current_client, install, monitors_best_effort, orientation,
    target_monitor_for_css, verify_tracked_monitor,
};

#[cfg(any(windows, test))]
pub(super) fn screen_orientation(
    width: u32,
    height: u32,
    turns: u32,
) -> exact_runner::ScreenOrientation {
    let natural_portrait = if turns.is_multiple_of(2) {
        height >= width
    } else {
        width >= height
    };
    // DMDO measures the panel counterclockwise. The content turns the other way.
    exact_runner::ScreenOrientation::rotated(natural_portrait, ((4 - turns) % 4) as u8)
}

/// A live monitor's OS identity: `(HMONITOR, szDevice, target, monitorDevicePath)`.
/// `target` is `None` and `path` is empty when `QueryDisplayConfig` has no path (e.g. RDP).
pub(crate) type MonitorId = (isize, Vec<u16>, Option<(u32, i32, u32)>, String);

/// A live monitor's GDI identity, desktop rectangle, and scale bits:
/// `(HMONITOR, szDevice, rcMonitor, scale_bits)`.
#[cfg(any(windows, test))]
pub(crate) type LiveMonitor = (isize, Vec<u16>, [i32; 4], u32);

/// Center point strictly inside a monitor's physical `rcMonitor`, used to
/// place each per-monitor hidden DPI probe window.
#[cfg(any(windows, test))]
pub(crate) fn probe_origin([left, top, right, bottom]: [i32; 4]) -> [i32; 2] {
    let mid = |a: i32, b: i32| a + ((i64::from(b) - i64::from(a)) / 2) as i32;
    [mid(left, right), mid(top, bottom)]
}

#[cfg(any(windows, test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct TrackedMonitor {
    id: MonitorId,
    rect: [i32; 4],
    scale: u32,
    label: String,
    instance: u64,
}

#[cfg(any(windows, test))]
impl TrackedMonitor {
    fn matches_monitor(&self, m: &Monitor) -> bool {
        self.id == m.id
            && self.rect == m.rect
            && self.scale == m.scale.to_bits()
            && self.label == m.label
    }

    fn matches_live(&self, (h, d, r, s): &LiveMonitor) -> bool {
        *h == self.id.0 && d == &self.id.1 && *r == self.rect && *s == self.scale
    }
}

/// One monitor as Windows reports it to a per-monitor-aware process.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Monitor {
    /// `rcMonitor`, in physical pixels: left, top, right, bottom.
    pub(crate) rect: [i32; 4],
    /// `rcWork`: the monitor less the taskbar and other app bars.
    pub(crate) work: [i32; 4],
    /// Physical pixels to each CSS pixel of the screens' space ([`scale`]).
    pub(crate) scale: f32,
    /// `MONITORINFOF_PRIMARY`: the monitor at the origin.
    pub(crate) primary: bool,
    /// A panel built into the device, by its output technology.
    pub(crate) internal: bool,
    /// The monitor's name from its EDID, or empty.
    pub(crate) label: String,
    pub(crate) id: MonitorId,
    /// Monotonic live instance id assigned by [`MonitorTracker`].
    pub(crate) instance: u64,
}

/// Upper bound on unresolved monitor notification errors retained per tracker.
#[cfg(any(windows, test))]
pub(crate) const UNRESOLVED_MAX: usize = 64;

#[cfg(any(windows, test))]
#[derive(Clone, Debug, PartialEq, Eq)]
struct UnresolvedMonitor {
    instance: u64,
    hmonitor: isize,
    path: String,
    error: String,
}

#[cfg(any(windows, test))]
pub(crate) fn same_monitor(a: &Monitor, b: &Monitor) -> bool {
    a.instance != 0
        && a.instance == b.instance
        && a.id == b.id
        && a.rect == b.rect
        && a.scale.to_bits() == b.scale.to_bits()
        && a.label == b.label
}

/// Tracks live monitor instances across snapshots and source-specific OS
/// notifications (`WM_DEVICECHANGE`, per-monitor `WM_DPICHANGED`,
/// `WM_DISPLAYCHANGE`, and system-wide `TextScaleFactorChanged`) so a replaced,
/// relocated, or rescaled monitor gets a new instance id without evicting
/// unaffected monitors. Assigns non-zero instance ids only while the monitor
/// watcher is active (`watchers > 0`).
#[cfg(any(windows, test))]
#[derive(Default)]
pub(crate) struct MonitorTracker {
    next_id: u64,
    watchers: usize,
    live: Vec<TrackedMonitor>,
    unresolved: VecDeque<UnresolvedMonitor>,
}

#[cfg(any(windows, test))]
impl MonitorTracker {
    pub(crate) const fn new() -> Self {
        Self {
            next_id: 0,
            watchers: 0,
            live: Vec::new(),
            unresolved: VecDeque::new(),
        }
    }

    pub(crate) fn is_watching(&self) -> bool {
        self.watchers > 0
    }

    pub(crate) fn watch(&mut self, active: bool) {
        if active {
            self.watchers += 1;
        } else {
            debug_assert!(self.watchers > 0);
            self.watchers = self.watchers.saturating_sub(1);
            if self.watchers == 0 {
                self.live.clear();
                self.unresolved.clear();
            }
        }
    }

    fn record_unresolved(&mut self, m: &TrackedMonitor, error: &str) {
        if self.unresolved.len() >= UNRESOLVED_MAX {
            self.unresolved.pop_front();
        }
        self.unresolved.push_back(UnresolvedMonitor {
            instance: m.instance,
            hmonitor: m.id.0,
            path: m.id.3.clone(),
            error: error.to_owned(),
        });
        debug_assert!(self.unresolved.len() <= UNRESOLVED_MAX);
    }

    /// Enumerate and reconcile under one lock so an older enumeration cannot
    /// commit after a newer one and evict a newly attached monitor, and an
    /// incomplete enumeration or display-config query leaves live instances
    /// intact.
    pub(crate) fn snapshot<E>(
        lock: &Mutex<Self>,
        f: impl FnOnce() -> Result<Vec<Monitor>, E>,
    ) -> Result<Vec<Monitor>, E> {
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut monitors = f()?;
        g.reconcile(&mut monitors);
        Ok(monitors)
    }

    /// Reconcile a fresh complete monitor snapshot under one lock and verify
    /// whether `m` is still the same live monitor instance (`Ok(true)`), was
    /// genuinely changed or removed (`Ok(false)` -> `NotFoundError`), or had an
    /// unresolved notification read failure (`Err(reason)` -> `EncodingError`).
    pub(crate) fn verify_snapshot(
        lock: &Mutex<Self>,
        m: &Monitor,
        f: impl FnOnce() -> Result<Vec<Monitor>, String>,
    ) -> Result<bool, String> {
        let mut g = lock.lock().unwrap_or_else(|e| e.into_inner());
        let mut monitors = f()?;
        g.reconcile(&mut monitors);
        g.check_monitor(&monitors, m)
    }

    pub(crate) fn check_monitor(&self, monitors: &[Monitor], m: &Monitor) -> Result<bool, String> {
        if m.instance == 0 {
            return Ok(false);
        }
        if monitors.iter().any(|n| same_monitor(n, m)) {
            return Ok(true);
        }
        if let Some(u) = self.unresolved.iter().find(|u| u.instance == m.instance) {
            return Err(u.error.clone());
        }
        Ok(false)
    }

    pub(crate) fn reconcile(&mut self, monitors: &mut [Monitor]) {
        if self.watchers == 0 {
            self.live.clear();
            self.unresolved.clear();
            for m in monitors {
                m.instance = 0;
            }
            return;
        }
        let mut prev = std::mem::take(&mut self.live);
        for m in monitors {
            m.instance = 0;
            if m.id.0 != 0 && !m.id.1.is_empty() {
                m.instance = if let Some(i) = prev.iter().position(|t| t.matches_monitor(m)) {
                    prev.swap_remove(i).instance
                } else {
                    self.next_id += 1;
                    self.next_id
                };
                self.live.push(TrackedMonitor {
                    id: m.id.clone(),
                    rect: m.rect,
                    scale: m.scale.to_bits(),
                    label: m.label.clone(),
                    instance: m.instance,
                });
            }
        }
    }

    /// Prune any live monitor matching a removed `WM_DEVICECHANGE` interface
    /// path (case-insensitively), leaving unaffected monitors intact.
    pub(crate) fn on_device_removed(&mut self, path: &str) {
        if self.watchers == 0 {
            return;
        }
        self.live
            .retain(|m| m.id.3.is_empty() || !m.id.3.eq_ignore_ascii_case(path));
        self.unresolved
            .retain(|u| u.path.is_empty() || !u.path.eq_ignore_ascii_case(path));
    }

    /// Prune only the monitor whose per-monitor probe window received
    /// `WM_DPICHANGED`, catching 100% -> 150% -> 100% scale restores without
    /// evicting unaffected monitors.
    pub(crate) fn on_monitor_dpi_changed(&mut self, hmonitor: isize) {
        if self.watchers == 0 {
            return;
        }
        self.live.retain(|m| m.id.0 != hmonitor);
        self.unresolved.retain(|u| u.hmonitor != hmonitor);
    }

    /// A system-wide Text size change scales every monitor's CSS crop.
    pub(crate) fn on_text_scale_change(&mut self) {
        if self.watchers == 0 {
            return;
        }
        self.live.clear();
        self.unresolved.clear();
    }

    /// Mark any tracked monitor whose DPI probe window is missing as unresolved
    /// (`EncodingError`) while preserving monitors whose probes remain active.
    pub(crate) fn on_probe_gap(&mut self, covered_hmonitors: &[isize], error: &str) {
        if self.watchers == 0 {
            return;
        }
        let prev = std::mem::take(&mut self.live);
        for m in prev {
            if covered_hmonitors.contains(&m.id.0) {
                self.live.push(m);
            } else {
                self.record_unresolved(&m, error);
            }
        }
    }

    /// Reconcile live monitor instances on `WM_DISPLAYCHANGE`: retain every
    /// monitor whose `(HMONITOR, szDevice, rcMonitor, scale_bits)` matched in
    /// `verified`, evict monitors verified as changed (or absent when `error`
    /// is `None`), and record unread monitors as unresolved (`EncodingError`)
    /// when `error` is `Some` so a read failure on one display never evicts
    /// unaffected monitors or masquerades as `NotFoundError`.
    pub(crate) fn on_display_change(&mut self, verified: &[LiveMonitor], error: Option<&str>) {
        if self.watchers == 0 {
            return;
        }
        let prev = std::mem::take(&mut self.live);
        for m in prev {
            if verified.iter().any(|c| m.matches_live(c)) {
                self.live.push(m);
            } else if verified.iter().any(|c| c.0 == m.id.0) {
                // Read succeeded for this monitor and its geometry or scale changed.
            } else if let Some(err) = error {
                self.record_unresolved(&m, err);
            }
        }
        if error.is_none() {
            self.unresolved
                .retain(|u| verified.iter().any(|c| c.0 == u.hmonitor));
        }
    }
}

/// Bounded FIFO barrier that lets named capture snapshots drain any
/// `WM_DEVICECHANGE` and `WM_DISPLAYCHANGE` messages already queued on
/// `"exact-monitor-watch"` before reading [`MonitorTracker`].
#[cfg(any(windows, test))]
pub(crate) const WATCH_FLUSH_MAX: usize = 64;

#[cfg(any(windows, test))]
type FlushWaiter = mpsc::SyncSender<Result<(), String>>;

#[cfg(any(windows, test))]
pub(crate) struct WatchFlush {
    state: Mutex<(bool, VecDeque<FlushWaiter>)>,
}

#[cfg(any(windows, test))]
impl WatchFlush {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new((false, VecDeque::new())),
        }
    }

    /// Post one flush message (without blocking or re-entering `complete_one`)
    /// and wait up to `timeout` for the watcher thread to pump it.
    pub(crate) fn flush(
        &self,
        timeout: Duration,
        post: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let rx = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if state.0 {
                return Err("monitor watch thread stopped".into());
            }
            if state.1.len() >= WATCH_FLUSH_MAX {
                return Err("monitor watch flush queue full".into());
            }
            post()?;
            let (tx, rx) = mpsc::sync_channel(1);
            state.1.push_back(tx);
            debug_assert!(state.1.len() <= WATCH_FLUSH_MAX);
            rx
        };
        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => Err("monitor watch thread stopped".into()),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("monitor watch flush timed out".into()),
        }
    }

    /// Signal the oldest queued flush when the watcher pumps `WM_APP_FLUSH`.
    pub(crate) fn complete_one(&self, result: Result<(), String>) {
        let waiter = {
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.1.pop_front()
        };
        if let Some(tx) = waiter {
            let _ = tx.send(result);
        }
    }

    /// Reject future flushes and wake pending waiters when the watcher exits.
    pub(crate) fn close(&self) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state.0 = true;
        state.1.clear();
    }
}

/// Partial or complete outcome of enumerating monitors or querying display
/// configuration. `getScreenDetails`, `getPointerPosition`, and all-display
/// capture keep partial entries and best-effort metadata; named capture
/// reconciliation requires `complete()`.
#[cfg(any(windows, test))]
pub(crate) struct SnapshotPart<T> {
    pub(crate) items: Vec<T>,
    pub(crate) error: Option<String>,
}

#[cfg(any(windows, test))]
impl<T> SnapshotPart<T> {
    pub(crate) fn ok(items: Vec<T>) -> Self {
        Self { items, error: None }
    }

    pub(crate) fn err(error: String) -> Self {
        Self {
            items: Vec::new(),
            error: Some(error),
        }
    }

    pub(crate) fn complete(self) -> Result<Vec<T>, String> {
        match self.error {
            Some(err) => Err(err),
            None => Ok(self.items),
        }
    }

    /// Keep every readable item for best-effort callers (such as all-display
    /// capture when `DisplayConfigGetDeviceInfo` transiently fails on a name),
    /// propagating the error only when no item could be read.
    pub(crate) fn best_effort(self) -> Result<Vec<T>, String> {
        if self.items.is_empty() {
            if let Some(err) = self.error {
                return Err(err);
            }
        }
        Ok(self.items)
    }
}

/// Win32 status codes for `GetDisplayConfigBufferSizes`, `QueryDisplayConfig`,
/// and `DisplayConfigGetDeviceInfo`, verified against `windows_sys` in `os.rs`.
#[cfg(any(windows, test))]
pub(crate) const WIN32_ERROR_SUCCESS: u32 = 0;
#[cfg(any(windows, test))]
pub(crate) const WIN32_ERROR_ACCESS_DENIED: u32 = 5;
#[cfg(any(windows, test))]
pub(crate) const WIN32_ERROR_NOT_SUPPORTED: u32 = 50;
#[cfg(any(windows, test))]
pub(crate) const WIN32_ERROR_INSUFFICIENT_BUFFER: u32 = 122;

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayConfigStatus {
    /// Call succeeded.
    Ok,
    /// Retry `GetDisplayConfigBufferSizes` + `QueryDisplayConfig`.
    Retry,
    /// Supported no-CCD environment (Remote Desktop `ERROR_ACCESS_DENIED` or
    /// non-WDDM driver `ERROR_NOT_SUPPORTED`).
    Unavailable,
    /// Transient or unexpected error; capture reconciliation must not commit.
    Failed(u32),
}

#[cfg(any(windows, test))]
pub(crate) fn classify_display_config(code: u32) -> DisplayConfigStatus {
    match code {
        WIN32_ERROR_SUCCESS => DisplayConfigStatus::Ok,
        WIN32_ERROR_INSUFFICIENT_BUFFER => DisplayConfigStatus::Retry,
        WIN32_ERROR_ACCESS_DENIED | WIN32_ERROR_NOT_SUPPORTED => DisplayConfigStatus::Unavailable,
        other => DisplayConfigStatus::Failed(other),
    }
}

/// Windows `DEV_BROADCAST_HDR` / `DEV_BROADCAST_DEVICEINTERFACE_W` constants
/// and layout, verified against `windows_sys` in `os.rs`.
#[cfg(any(windows, test))]
pub(crate) const DBT_DEVTYP_DEVICEINTERFACE: u32 = 5;
#[cfg(any(windows, test))]
pub(crate) const MONITOR_GUID: (u32, u16, u16, [u8; 8]) = (
    0xe6f07b5f,
    0xee97,
    0x4a90,
    [0xb0, 0x76, 0x33, 0xf5, 0x7b, 0xf4, 0xea, 0xa7],
);

#[cfg(any(windows, test))]
#[repr(C)]
pub(crate) struct DevBroadcastHdr {
    pub(crate) size: u32,
    pub(crate) devicetype: u32,
    pub(crate) reserved: u32,
}

#[cfg(any(windows, test))]
#[repr(C)]
pub(crate) struct DevBroadcastInterface {
    pub(crate) size: u32,
    pub(crate) devicetype: u32,
    pub(crate) reserved: u32,
    pub(crate) data1: u32,
    pub(crate) data2: u16,
    pub(crate) data3: u16,
    pub(crate) data4: [u8; 8],
    pub(crate) name: [u16; 1],
}

/// Decode a `WM_DEVICECHANGE` (`DBT_DEVICEREMOVECOMPLETE`) `lparam` buffer as
/// a monitor device-interface path without forming `&DevBroadcastInterface` or
/// `&[u16; 1]` references that narrow provenance past `dbcc_name`.
#[cfg(any(windows, test))]
#[allow(unsafe_code)]
pub(crate) unsafe fn removed_monitor_path(raw: *const u8) -> Option<String> {
    use std::mem::{align_of, offset_of, size_of};
    use std::ptr::addr_of;
    let dev = raw.cast::<DevBroadcastInterface>();
    if raw.is_null() || !dev.is_aligned() {
        return None;
    }
    let hdr = raw.cast::<DevBroadcastHdr>();
    let (size, kind) = unsafe {
        (
            addr_of!((*hdr).size).read() as usize,
            addr_of!((*hdr).devicetype).read(),
        )
    };
    if kind != DBT_DEVTYP_DEVICEINTERFACE || size < size_of::<DevBroadcastInterface>() {
        return None;
    }
    let guid = unsafe {
        (
            addr_of!((*dev).data1).read(),
            addr_of!((*dev).data2).read(),
            addr_of!((*dev).data3).read(),
            addr_of!((*dev).data4).read(),
        )
    };
    if guid != MONITOR_GUID {
        return None;
    }
    let off = offset_of!(DevBroadcastInterface, name);
    debug_assert!(off % align_of::<u16>() == 0 && size >= off);
    let wide = unsafe { std::slice::from_raw_parts(raw.add(off).cast::<u16>(), (size - off) / 2) };
    let wide = &wide[..wide.iter().position(|&c| c == 0).unwrap_or(wide.len())];
    (!wide.is_empty()).then(|| String::from_utf16_lossy(wide))
}

/// A monitor's scale: its effective DPI over 96, times `text`, the system's
/// Text size setting (1 at its default), as Chromium's
/// `GetScaleFactorsForDPI` has it. This host applies the text size to type
/// and leaves the viewport in the DPI's pixels, so `clientRect`, `clientX`
/// and `clientY` do not change with it.
pub(crate) fn scale(dpi: u32, text: f32) -> f32 {
    dpi as f32 / 96. * text
}

/// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`'s values for a panel built into
/// the device ([wingdi.h](https://learn.microsoft.com/windows/win32/api/wingdi/ne-wingdi-displayconfig_video_output_technology)).
/// A display driver reports a MIPI DSI panel as LVDS
/// ([`D3DKMDT_VOT_LVDS`](https://learn.microsoft.com/windows-hardware/drivers/ddi/d3dkmdt/ne-d3dkmdt-_d3dkmdt_video_output_technology)).
pub(crate) const INTERNAL: i32 = i32::MIN;
pub(crate) const DISPLAYPORT_EMBEDDED: i32 = 11;
pub(crate) const UDI_EMBEDDED: i32 = 13;
pub(crate) const LVDS: i32 = 6;

/// Whether an output of `technology` is a panel built into the device.
/// Chromium's `IsInternalOutputTechnology` leaves LVDS out, so `isInternal`
/// is true here and false in Chrome for a device whose panel is LVDS or
/// DSI; neither connects a monitor on a cable, and the Linux host counts
/// both.
pub(crate) fn built_in(technology: i32) -> bool {
    matches!(
        technology,
        INTERNAL | DISPLAYPORT_EMBEDDED | UDI_EMBEDDED | LVDS
    )
}

/// A run with no window paints a buffer, and that buffer is its one display
/// (LLP 1178 D6), as on the Linux host: its viewport at its scale, and the
/// pointer the run draws.
pub(crate) fn install_headless() {
    exact_painted::desktop::install_headless_displays();
}

/// The session window's client area: its top left in physical pixels, and
/// the window's DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Client {
    pub(crate) origin: [i32; 2],
    pub(crate) dpi: u32,
}

/// A rectangle in whole CSS pixels: x, y, width, height.
type Css = [i32; 4];

/// The side of its parent a monitor lies on.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

/// Where a monitor lies against the one it touches: the side, and how far
/// along it, from the parent's start or (`from_end`) back from its end.
struct Placement {
    parent: usize,
    child: usize,
    side: Side,
    from_end: bool,
    offset: i32,
}

/// `rect` over `scale`, grown to whole pixels: `gfx::ScaleToEnclosingRect`
/// of `1.0f / scale`, which multiplies. Dividing by the scale is not the
/// same `f32` arithmetic: 1680 pixels at 1.75 are 961 this way, as in
/// Chrome, and 960 that way.
fn enclosing([left, top, right, bottom]: [i32; 4], scale: f32) -> Css {
    if scale == 1. {
        return [left, top, right - left, bottom - top];
    }
    let by = 1. / scale;
    let floor = |v: i32| (v as f32 * by).floor() as i32;
    let ceil = |v: i32| (v as f32 * by).ceil() as i32;
    let (x, y) = (floor(left), floor(top));
    let r = if right == left { x } else { ceil(right) };
    let b = if bottom == top { y } else { ceil(bottom) };
    [x, y, r - x, b - y]
}

/// The overlap of two physical rectangles on each axis, as its start and
/// end; they touch where an axis's start equals its end.
fn overlap(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}

/// Whether two monitors share an edge or a corner (`DisplayInfosTouch`).
fn touch(a: [i32; 4], b: [i32; 4]) -> bool {
    let [left, top, right, bottom] = overlap(a, b);
    (left == right && a[1] <= b[3] && b[1] <= a[3])
        || (top == bottom && a[0] <= b[2] && b[0] <= a[2])
}

/// `CalculateDisplayPosition`, for two monitors that touch.
fn side(parent: [i32; 4], current: [i32; 4]) -> Side {
    let [left, top, right, bottom] = overlap(parent, current);
    if left == right && top == bottom {
        // They touch at a corner.
        if parent[3] == top {
            Side::Bottom
        } else if parent[0] == left {
            Side::Left
        } else {
            Side::Top
        }
    } else if left == right && parent[1] <= current[3] && current[1] <= parent[3] {
        if parent[0] == left {
            Side::Left
        } else {
            Side::Right
        }
    } else if parent[1] == top {
        Side::Top
    } else {
        Side::Bottom
    }
}

/// `offset` of `length` physical pixels, as the same share of the length
/// over `scale` (`ScaleOffset`).
fn scale_offset(length: i32, scale: f32, offset: i32) -> i32 {
    let scaled = length as f32 / scale;
    let share = offset as f32 / length as f32;
    (scaled * share).floor() as i32
}

/// `CalculateDisplayPlacement`.
fn placement(monitors: &[Monitor], parent: usize, child: usize) -> Placement {
    let (p, c) = (&monitors[parent], &monitors[child]);
    let side = side(p.rect, c.rect);
    let axis = usize::from(matches!(side, Side::Left | Side::Right));
    // Along the shared edge, from the parent's start.
    let start = p.rect[axis];
    let parent_end = p.rect[axis + 2] - start;
    let (begin, end) = (c.rect[axis] - start, c.rect[axis + 2] - start);
    let (from_end, offset) = if parent_end == end && begin != 0 {
        (true, 0)
    } else if (0..=parent_end).contains(&begin) {
        (false, scale_offset(parent_end, p.scale, begin))
    } else if (0..=parent_end).contains(&end) {
        (true, scale_offset(parent_end, p.scale, parent_end - end))
    } else {
        (false, scale_offset(end - begin, c.scale, begin))
    };
    Placement {
        parent,
        child,
        side,
        from_end,
        offset,
    }
}

/// `DisplayLayout::ApplyDisplayPlacement`: the child's origin from its
/// parent's laid-out rectangle.
fn place(p: &Placement, rects: &mut [Css]) {
    let (parent, target) = (rects[p.parent], rects[p.child]);
    let along = if matches!(p.side, Side::Top | Side::Bottom) {
        2
    } else {
        3
    };
    let mut offset = p.offset;
    if p.from_end {
        offset = parent[along] - offset - target[along];
    }
    let offset = offset.min(parent[along]).max(-target[along]);
    let [x, y] = match p.side {
        Side::Top => [parent[0] + offset, parent[1] - target[3]],
        Side::Right => [parent[0] + parent[2], parent[1] + offset],
        Side::Bottom => [parent[0] + offset, parent[1] + parent[3]],
        Side::Left => [parent[0] - target[2], parent[1] + offset],
    };
    (rects[p.child][0], rects[p.child][1]) = (x, y);
}

/// `DeIntersectDisplays`: each monitor, nearest the primary first, is moved
/// off those before it by the shorter of the two moves that clear it.
fn separate(primary: usize, parents: &[Option<usize>], rects: &mut [Css]) {
    let depth = |mut i: usize| {
        let mut depth = 0;
        while i != primary && depth < 100 {
            match parents[i] {
                Some(parent) => i = parent,
                None => return 100,
            }
            depth += 1;
        }
        depth
    };
    let distance = |r: Css| i64::from(r[0]).pow(2) + i64::from(r[1]).pow(2);
    let mut order: Vec<usize> = (0..rects.len()).collect();
    order.sort_by_key(|&i| (depth(i), distance(rects[i]), i));
    for at in 1..order.len() {
        let target = order[at];
        for &source in &order[..at] {
            let (s, t) = (rects[source], rects[target]);
            let width = (s[0] + s[2]).min(t[0] + t[2]) - s[0].max(t[0]);
            let height = (s[1] + s[3]).min(t[1] + t[3]) - s[1].max(t[1]);
            if width <= 0 || height <= 0 {
                continue;
            }
            let clear = |axis: usize| {
                if t[axis] >= 0 {
                    s[axis] + s[axis + 2] - t[axis]
                } else {
                    s[axis] - (t[axis] + t[axis + 2])
                }
            };
            let (dx, dy) = (clear(0), clear(1));
            if dx.abs() <= dy.abs() {
                rects[target][0] += dx;
            } else {
                rects[target][1] += dy;
            }
        }
    }
}

/// Each monitor's rectangle and work area in the web's space
/// (`DisplayInfosToScreenWinDisplays`). A monitor that touches no other
/// keeps its own rectangle over its scale.
fn layout(monitors: &[Monitor]) -> Vec<(Css, Css)> {
    let mut rects: Vec<Css> = (monitors.iter())
        .map(|m| enclosing(m.rect, m.scale))
        .collect();
    let works: Vec<Css> = (monitors.iter())
        .map(|m| enclosing(m.work, m.scale))
        .collect();
    let insets: Vec<[i32; 2]> = (rects.iter().zip(&works))
        .map(|(r, w)| [w[0] - r[0], w[1] - r[1]])
        .collect();
    if let Some(primary) = monitors.iter().position(|m| m.primary) {
        let mut parents = vec![None; monitors.len()];
        let mut remaining: Vec<usize> = (0..monitors.len()).filter(|&i| i != primary).collect();
        let mut available = vec![primary];
        while let Some(parent) = available.pop() {
            let (touching, apart): (Vec<usize>, Vec<usize>) = (remaining.iter().copied())
                .partition(|&i| touch(monitors[parent].rect, monitors[i].rect));
            remaining = apart;
            for child in touching {
                // A parent is placed before its children are found.
                place(&placement(monitors, parent, child), &mut rects);
                parents[child] = Some(parent);
                available.push(child);
            }
        }
        separate(primary, &parents, &mut rects);
    }
    (rects.into_iter().zip(works).zip(insets))
        .map(|((r, w), [dx, dy])| (r, [r[0] + dx, r[1] + dy, w[2], w[3]]))
        .collect()
}

/// The monitors as the Window Management API's screens, in its order (by
/// `left`, then `top`), with each of `picks`, an index into `monitors`,
/// as that monitor's place in the order.
fn arrange<const N: usize>(
    monitors: &[Monitor],
    placed: &[(Css, Css)],
    client: Option<Client>,
    picks: [usize; N],
) -> (Vec<Screen>, [usize; N]) {
    let order = order(placed);
    let screens = (order.iter())
        .map(|&i| {
            let (m, (rect, work)) = (&monitors[i], placed[i]);
            let [left, top, right, bottom] = m.rect.map(f64::from);
            Screen {
                rect: rect.map(f64::from),
                avail: work.map(f64::from),
                scale: f64::from(m.scale),
                primary: m.primary,
                internal: m.internal,
                label: m.label.clone(),
                client: client.map(|c| {
                    let scale = f64::from(c.dpi) / 96.;
                    let [x, y] = c.origin.map(f64::from);
                    [
                        (left - x) / scale,
                        (top - y) / scale,
                        (right - left) / scale,
                        (bottom - top) / scale,
                    ]
                }),
            }
        })
        .collect();
    let ordered = |pick: usize| order.iter().position(|&i| i == pick).unwrap_or(0);
    (screens, picks.map(ordered))
}

fn order(placed: &[(Css, Css)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..placed.len()).collect();
    order.sort_by_key(|&i| (placed[i].0[0], placed[i].0[1]));
    order
}

/// Each screen as the display list and pointer report it, with its monitor,
/// whose physical pixels a capture reads at fractional DPI too.
pub(crate) fn capture_rects(
    monitors: &[Monitor],
    client: Option<Client>,
) -> Vec<(Screen, Monitor)> {
    let placed = layout(monitors);
    let (screens, _) = arrange(monitors, &placed, client, []);
    screens
        .into_iter()
        .zip(order(&placed).into_iter().map(|i| monitors[i].clone()))
        .collect()
}

/// The monitor `currentScreen` names: the window's, else the primary.
fn current_of(monitors: &[Monitor], current: Option<usize>) -> usize {
    current
        .or(monitors.iter().position(|m| m.primary))
        .unwrap_or(0)
}

/// `ScreenDetails`: `current` is the monitor holding most of the session's
/// window, by its index, or `None` with no window.
pub(crate) fn screens(
    monitors: &[Monitor],
    current: Option<usize>,
    client: Option<Client>,
) -> Screens {
    let picks = [current_of(monitors, current)];
    let (screens, [current]) = arrange(monitors, &layout(monitors), client, picks);
    Screens { screens, current }
}

/// `ScreenToDIPPoint`: from the holder's physical origin to its laid-out one,
/// divided once, so a point beside the origin is as near as `at / scale`
/// (-3 px at 125 % is -2.4, not -2048 + 2045.6). Shared by pointer reporting
/// and desktop accessibility hit testing so both round identically.
pub(crate) fn screen_coordinate(origin: f64, scale: f64, at: i32, first: i32) -> f64 {
    (origin * scale + f64::from(at - first)) / scale
}

/// `PointerPosition` for a pointer at the physical position `at`, on the
/// monitor `on`.
pub(crate) fn pointer(
    monitors: &[Monitor],
    current: Option<usize>,
    on: usize,
    at: [i32; 2],
    client: Option<Client>,
) -> Option<Pointer> {
    let holder = monitors.get(on)?;
    let placed = layout(monitors);
    let scale = f64::from(holder.scale);
    let origin = placed[on].0;
    let from = |axis: usize| {
        screen_coordinate(f64::from(origin[axis]), scale, at[axis], holder.rect[axis])
    };
    let picks = [current_of(monitors, current), on];
    let (screens, [current, on]) = arrange(monitors, &placed, client, picks);
    Some(Pointer {
        at: [from(0), from(1)],
        client: client.map(|c| {
            let scale = f64::from(c.dpi) / 96.;
            [0, 1].map(|axis| f64::from(at[axis] - c.origin[axis]) / scale)
        }),
        screens: Screens { screens, current },
        on,
    })
}

/// Convert a desktop CSS-pixel point `[x, y]` (from `getPointerPosition` /
/// `getWindowAtPoint`) to Windows physical pixels `[px, py]` using the same
/// Chromium layout as [`pointer`].
#[cfg(any(windows, test))]
pub(crate) fn css_point_to_physical(monitors: &[Monitor], [x, y]: [f64; 2]) -> Option<[i32; 2]> {
    if !x.is_finite() || !y.is_finite() || monitors.is_empty() {
        return None;
    }
    let placed = layout(monitors);
    let idx = placed.iter().position(|(r, _)| {
        let [ox, oy, ow, oh] = r.map(f64::from);
        x >= ox && y >= oy && x < ox + ow && y < oy + oh
    })?;
    let m = &monitors[idx];
    if m.rect[2] <= m.rect[0] || m.rect[3] <= m.rect[1] || m.scale <= 0. {
        return None;
    }
    let origin = placed[idx].0;
    let scale = f64::from(m.scale);
    let axis = |a: usize, v: f64| {
        // Adding 1e-6 before flooring preserves exact 1:1 round-trips of physical
        // pixels produced by `pointer()` at fractional scales and Text sizes.
        let delta = ((v - f64::from(origin[a])) * scale + 1e-6).floor() as i64;
        let lo = i64::from(m.rect[a]);
        let hi = i64::from(m.rect[a + 2]) - 1;
        lo.saturating_add(delta).clamp(lo, hi) as i32
    };
    Some([axis(0, x), axis(1, y)])
}

/// Map a desktop CSS-pixel point `[x, y]` through the holding display (or the
/// nearest valid display if outside) from pre-laid-out `(css_rect, phys_rect, scale)`
/// entries, rejecting non-finite results with `TypeError`.
#[cfg(any(windows, test))]
fn css_point_in_rects(
    rects: &[([f64; 4], [i32; 4], f32)],
    [x, y]: [f64; 2],
) -> Result<Option<[f64; 2]>, exact_painted::screen_capture::Failure> {
    use exact_painted::screen_capture::selection;
    if !x.is_finite() || !y.is_finite() {
        return Err(selection::invalid());
    }
    let valid = |(_, phys, scale): &([f64; 4], [i32; 4], f32)| {
        phys[2] > phys[0] && phys[3] > phys[1] && *scale > 0.
    };
    let Some(&(css_rect, phys, scale)) = rects
        .iter()
        .find(|entry| {
            let [ox, oy, ow, oh] = entry.0;
            valid(entry) && x >= ox && y >= oy && x < ox + ow && y < oy + oh
        })
        .or_else(|| {
            rects.iter().filter(|entry| valid(entry)).min_by(|a, b| {
                let metric = |[ox, oy, ow, oh]: [f64; 4]| {
                    let cx = x.clamp(ox, ox + ow);
                    let cy = y.clamp(oy, oy + oh);
                    let dist = (x - cx).hypot(y - cy);
                    // When |x| or |y| is so large that x - cx loses low bits,
                    // prefer the display edge furthest in the point's direction.
                    (dist, -cx * x.signum(), -cy * y.signum())
                };
                let (da, xa, ya) = metric(a.0);
                let (db, xb, yb) = metric(b.0);
                da.total_cmp(&db)
                    .then_with(|| xa.total_cmp(&xb))
                    .then_with(|| ya.total_cmp(&yb))
            })
        })
    else {
        return Ok(None);
    };
    let scale = f64::from(scale);
    let mapped = selection::finite_point([
        f64::from(phys[0]) + (x - css_rect[0]) * scale,
        f64::from(phys[1]) + (y - css_rect[1]) * scale,
    ])?;
    Ok(Some(mapped))
}

/// Map a desktop CSS-pixel point `[x, y]` through the already-laid-out display
/// snapshot returned by [`capture_rects`] without re-running `layout` in sorted
/// order, rejecting non-finite overflow with `TypeError`.
#[cfg(any(windows, test))]
pub(crate) fn displays_css_point_to_physical(
    displays: &[(Screen, Monitor)],
    css: [f64; 2],
) -> Result<Option<[f64; 2]>, exact_painted::screen_capture::Failure> {
    let rects: Vec<_> = displays
        .iter()
        .map(|(s, m)| (s.rect, m.rect, m.scale))
        .collect();
    css_point_in_rects(&rects, css)
}

/// Map a desktop CSS-pixel point `[x, y]` through its holding display (or the
/// nearest valid display if on or outside an outer display edge) into continuous
/// Windows physical desktop pixels `[px, py]`, inverse to [`pointer`].
#[cfg(any(windows, test))]
pub(crate) fn css_point_to_physical_f64(
    monitors: &[Monitor],
    css: [f64; 2],
) -> Result<Option<[f64; 2]>, exact_painted::screen_capture::Failure> {
    let placed = layout(monitors);
    let rects: Vec<_> = placed
        .iter()
        .zip(monitors)
        .map(|((r, _), m)| (r.map(f64::from), m.rect, m.scale))
        .collect();
    css_point_in_rects(&rects, css)
}

/// Map a desktop CSS-pixel click `[x, y]` through its own display into physical
/// image pixels relative to a captured surface whose top-left is `origin`.
#[cfg(any(windows, test))]
pub(crate) fn map_css_point_to_physical_origin(
    monitors: &[Monitor],
    css: [f64; 2],
    origin: [i32; 2],
) -> Result<Option<[f64; 2]>, exact_painted::screen_capture::Failure> {
    let Some([px, py]) = css_point_to_physical_f64(monitors, css)? else {
        return Ok(None);
    };
    let mapped = exact_painted::screen_capture::selection::finite_point([
        px - f64::from(origin[0]),
        py - f64::from(origin[1]),
    ])?;
    Ok(Some(mapped))
}

/// Convert a window's physical visual rectangle `[left, top, right, bottom]`
/// (`DWMWA_EXTENDED_FRAME_BOUNDS`) into desktop CSS `[x, y, width, height]` and
/// return the display holding the largest part of the window.
#[cfg(any(windows, test))]
pub(crate) fn window_frame_and_screen(
    monitors: &[Monitor],
    client: Option<Client>,
    phys: [i32; 4],
) -> Option<([f64; 4], Screen)> {
    if phys[2] <= phys[0] || phys[3] <= phys[1] || monitors.is_empty() {
        return None;
    }
    let best = monitors
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let w = i64::from(phys[2].min(m.rect[2])) - i64::from(phys[0].max(m.rect[0]));
            let h = i64::from(phys[3].min(m.rect[3])) - i64::from(phys[1].max(m.rect[1]));
            (w > 0 && h > 0 && m.scale > 0.).then(|| (i, (w as u128) * (h as u128)))
        })
        .max_by_key(|&(_, area)| area)?
        .0;
    let placed = layout(monitors);
    let m = &monitors[best];
    let origin = placed[best].0;
    let scale = f64::from(m.scale);
    let from = |a: usize, p: i32| (f64::from(origin[a]) * scale + f64::from(p - m.rect[a])) / scale;
    let frame = [
        from(0, phys[0]),
        from(1, phys[1]),
        f64::from(phys[2] - phys[0]) / scale,
        f64::from(phys[3] - phys[1]) / scale,
    ];
    let (screens, [at]) = arrange(monitors, &placed, client, [best]);
    Some((frame, screens.into_iter().nth(at)?))
}

/// Convert the session window's physical outer frame `[left, top, right, bottom]`
/// into CSS-pixel [`WindowBounds`] in the exact display-list space of [`screens`].
/// Falls back to `current` or the primary monitor when the frame lies outside
/// every monitor rectangle.
pub(crate) fn physical_rect_to_css(
    monitors: &[Monitor],
    current: Option<usize>,
    phys: [i32; 4],
) -> Option<WindowBounds> {
    if phys[2] <= phys[0] || phys[3] <= phys[1] || monitors.is_empty() {
        return None;
    }
    let best = monitors
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let w = i64::from(phys[2].min(m.rect[2])) - i64::from(phys[0].max(m.rect[0]));
            let h = i64::from(phys[3].min(m.rect[3])) - i64::from(phys[1].max(m.rect[1]));
            (w > 0 && h > 0 && m.scale > 0.).then(|| (i, (w as u128) * (h as u128)))
        })
        .max_by_key(|&(_, area)| area)
        .map(|(i, _)| i)
        .or_else(|| current.filter(|&i| monitors.get(i).is_some_and(|m| m.scale > 0.)))
        .or_else(|| monitors.iter().position(|m| m.primary && m.scale > 0.))
        .or_else(|| monitors.iter().position(|m| m.scale > 0.))?;
    let placed = layout(monitors);
    let m = &monitors[best];
    let origin = placed[best].0;
    let scale = f64::from(m.scale);
    let from = |a: usize, p: i32| (f64::from(origin[a]) * scale + f64::from(p - m.rect[a])) / scale;
    Some(WindowBounds {
        screen_x: from(0, phys[0]),
        screen_y: from(1, phys[1]),
        outer_width: f64::from(phys[2] - phys[0]) / scale,
        outer_height: f64::from(phys[3] - phys[1]) / scale,
    })
}

/// Convert a CSS-pixel outer frame `[x, y, width, height]` from `setBounds` into
/// physical Windows coordinates `[left, top, right, bottom]` and the index of the
/// target monitor in `monitors`, inverse to [`physical_rect_to_css`].
pub(crate) fn css_rect_to_physical(
    monitors: &[Monitor],
    css: [f64; 4],
) -> Result<([i32; 4], usize), &'static str> {
    if !css.iter().all(|v| v.is_finite()) || css[2] <= 0. || css[3] <= 0. {
        return Err("expected a finite DOMRect with positive dimensions and an optional boolean");
    }
    if !(css[0] + css[2]).is_finite() || !(css[1] + css[3]).is_finite() {
        return Err("frame exceeds screen coordinates");
    }
    if monitors.is_empty() {
        return Err("no display");
    }
    let placed = layout(monitors);
    let valid = |i: usize| {
        let m = &monitors[i];
        m.rect[2] > m.rect[0] && m.rect[3] > m.rect[1] && m.scale > 0.
    };
    let best = placed
        .iter()
        .enumerate()
        .filter(|&(i, _)| valid(i))
        .filter_map(|(i, (r, _))| {
            let [ox, oy, ow, oh] = r.map(f64::from);
            let w = (css[0] + css[2]).min(ox + ow) - css[0].max(ox);
            let h = (css[1] + css[3]).min(oy + oh) - css[1].max(oy);
            (w > 0. && h > 0.).then_some((i, w * h))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
        .or_else(|| {
            let cx = css[0] + css[2] * 0.5;
            let cy = css[1] + css[3] * 0.5;
            placed
                .iter()
                .enumerate()
                .filter(|&(i, _)| valid(i))
                .min_by(|&(ia, (ra, _)), &(ib, (rb, _))| {
                    let dist = |r: &Css| {
                        let [ox, oy, ow, oh] = r.map(f64::from);
                        let dx = cx - cx.clamp(ox, ox + ow);
                        let dy = cy - cy.clamp(oy, oy + oh);
                        dx.hypot(dy)
                    };
                    dist(ra).total_cmp(&dist(rb)).then_with(|| ia.cmp(&ib))
                })
                .map(|(i, _)| i)
        })
        .ok_or("no display")?;
    let m = &monitors[best];
    let origin = placed[best].0;
    let scale = f64::from(m.scale);
    let left_f = (f64::from(m.rect[0]) + (css[0] - f64::from(origin[0])) * scale).round();
    let top_f = (f64::from(m.rect[1]) + (css[1] - f64::from(origin[1])) * scale).round();
    let width_f = (css[2] * scale).round().max(1.0);
    let height_f = (css[3] * scale).round().max(1.0);
    let right_f = left_f + width_f;
    let bottom_f = top_f + height_f;
    let in_i32 = |v: f64| v.is_finite() && v >= f64::from(i32::MIN) && v <= f64::from(i32::MAX);
    if !in_i32(left_f) || !in_i32(top_f) || !in_i32(right_f) || !in_i32(bottom_f) {
        return Err("frame exceeds screen coordinates");
    }
    let (left, top, right, bottom) = (left_f as i32, top_f as i32, right_f as i32, bottom_f as i32);
    if right <= left || bottom <= top {
        return Err("frame exceeds screen coordinates");
    }
    Ok(([left, top, right, bottom], best))
}

#[cfg(test)]
mod tests;
