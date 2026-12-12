//! Listen-only outside pointer button observation on Windows (`globalPointer`,
//! LLP 1133.025 D3a).
//!
//! A dedicated hook thread installs `WH_MOUSE_LL`, ignores moves and wheel
//! events immediately, never swallows or modifies input (always returning
//! `CallNextHookEx`), and pushes button edges over a bounded non-blocking
//! channel to a dispatch thread. The dispatch thread resolves mixed-DPI
//! coordinates in LLP 1178 D2 CSS pixels via [`crate::displays::pointer`] and
//! notifies subscribed sessions.

use exact_painted::desktop::PointerEdge;

const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MBUTTONDOWN: u32 = 0x0207;
const WM_MBUTTONUP: u32 = 0x0208;
const WM_XBUTTONDOWN: u32 = 0x020B;
const WM_XBUTTONUP: u32 = 0x020C;

/// Maps a Win32 mouse message and `MSLLHOOKSTRUCT.mouseData` to `(down, button)`
/// using UI Events `MouseEvent.button` numbering (`0` primary, `1` middle, `2`
/// secondary, `3` X1, `4` X2). Returns `None` for non-button messages (moves,
/// wheel, unknown X buttons).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn parse_mouse_message(msg: u32, mouse_data: u32) -> Option<(bool, i32)> {
    let xbutton = (mouse_data >> 16) & 0xFFFF;
    match msg {
        WM_LBUTTONDOWN => Some((true, 0)),
        WM_LBUTTONUP => Some((false, 0)),
        WM_MBUTTONDOWN => Some((true, 1)),
        WM_MBUTTONUP => Some((false, 1)),
        WM_RBUTTONDOWN => Some((true, 2)),
        WM_RBUTTONUP => Some((false, 2)),
        WM_XBUTTONDOWN if xbutton == 1 => Some((true, 3)),
        WM_XBUTTONDOWN if xbutton == 2 => Some((true, 4)),
        WM_XBUTTONUP if xbutton == 1 => Some((false, 3)),
        WM_XBUTTONUP if xbutton == 2 => Some((false, 4)),
        _ => None,
    }
}

/// Filters outside button edges while keeping press/release pairs intact across
/// drags (LLP 1133.025 D3a):
/// - A press outside our process starts an outside pair; its release is emitted
///   even if the pointer drags over our own window.
/// - A press inside our process starts an in-app pair; neither its press nor
///   its release is emitted, even if dragged outside.
/// - A release with no matching observed press is emitted only if outside.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Default)]
pub(crate) struct OutsideTracker {
    down_outside: [bool; 8],
    down_inside: [bool; 8],
}

#[cfg_attr(not(windows), allow(dead_code))]
impl OutsideTracker {
    pub(crate) fn on_edge(&mut self, down: bool, button: i32, outside: bool) -> bool {
        let Some(slot) = usize::try_from(button)
            .ok()
            .filter(|&i| i < self.down_outside.len())
        else {
            return outside;
        };
        if down {
            self.down_outside[slot] = outside;
            self.down_inside[slot] = !outside;
            outside
        } else if self.down_outside[slot] {
            self.down_outside[slot] = false;
            true
        } else if self.down_inside[slot] {
            self.down_inside[slot] = false;
            false
        } else {
            outside
        }
    }
}

/// Extends 32-bit monotonic Win32 tick timestamps (`MSLLHOOKSTRUCT.time`) to
/// monotonic `f64` milliseconds across 49.7-day wraparound.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Default)]
pub(crate) struct TickExtender {
    last: Option<(u32, u64)>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl TickExtender {
    pub(crate) fn extend(&mut self, raw: u32) -> f64 {
        let ms = match self.last {
            None => {
                let acc = u64::from(raw);
                self.last = Some((raw, acc));
                acc
            }
            Some((prev, acc)) => {
                let delta = raw.wrapping_sub(prev);
                if delta < 0x8000_0000 {
                    let next = acc + u64::from(delta);
                    self.last = Some((raw, next));
                    next
                } else {
                    acc
                }
            }
        };
        ms as f64
    }
}

/// Converts a physical screen point on `hmonitor` into LLP 1178 D2 CSS screen
/// coordinates using the shared Windows display layout (`crate::displays`).
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn to_screen_css(
    monitors: &[crate::displays::Monitor],
    hmonitor: isize,
    at: [i32; 2],
) -> (f64, f64) {
    if monitors.is_empty() {
        return (f64::from(at[0]), f64::from(at[1]));
    }
    let on = monitors
        .iter()
        .position(|m| m.id.0 == hmonitor)
        .unwrap_or(0);
    match crate::displays::pointer(monitors, None, on, at, None) {
        Some(p) => (p.at[0], p.at[1]),
        None => (f64::from(at[0]), f64::from(at[1])),
    }
}

/// Builds a [`PointerEdge`] from decoded fields.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn make_edge(
    down: bool,
    screen: (f64, f64),
    button: i32,
    modifiers: [bool; 4],
    time_stamp: f64,
) -> PointerEdge {
    PointerEdge {
        down,
        screen_x: screen.0,
        screen_y: screen.1,
        button,
        alt_key: modifiers[0],
        ctrl_key: modifiers[1],
        meta_key: modifiers[2],
        shift_key: modifiers[3],
        time_stamp,
    }
}

#[cfg(windows)]
pub(super) use imp::PointerObserver;

#[cfg(windows)]
mod imp {
    #![allow(unsafe_code)]
    use super::{make_edge, parse_mouse_message, to_screen_css, OutsideTracker, TickExtender};
    use exact_painted::desktop::PointerEdge;
    use std::ptr::null_mut;
    use std::sync::{mpsc, Arc, Mutex};
    use std::thread::JoinHandle;
    use windows_sys::Win32::{
        Foundation::{LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST},
        System::Threading::GetCurrentProcessId,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                CallNextHookEx, GetMessageW, GetWindowThreadProcessId, PostThreadMessageW,
                SetWindowsHookExW, UnhookWindowsHookEx, WindowFromPoint, MSG, MSLLHOOKSTRUCT,
                WH_MOUSE_LL, WM_QUIT,
            },
        },
    };

    type Callback = Box<dyn Fn(PointerEdge) + Send + Sync>;
    type Sessions = Arc<Mutex<Vec<(String, Callback)>>>;

    /// Capacity of the non-blocking hook-to-dispatch channel.
    const QUEUE_CAP: usize = 256;

    #[derive(Clone, Copy)]
    struct RawEdge {
        down: bool,
        button: i32,
        pt: [i32; 2],
        outside: bool,
        modifiers: [bool; 4],
        time: u32,
    }

    static HOOK_TX: Mutex<Option<mpsc::SyncSender<RawEdge>>> = Mutex::new(None);

    /// Manages a single process-wide `WH_MOUSE_LL` hook shared by active
    /// `globalPointer` sessions. Installs on first subscriber and tears down on
    /// last unsubscribe or drop.
    #[derive(Default)]
    pub(crate) struct PointerObserver {
        sessions: Sessions,
        running: Option<RunningHook>,
    }

    struct RunningHook {
        hook_thread_id: u32,
        hook_thread: Option<JoinHandle<()>>,
        dispatch_thread: Option<JoinHandle<()>>,
    }

    impl PointerObserver {
        pub(crate) fn start(&mut self, session: &str, on_edge: Callback) -> bool {
            {
                let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                sessions.retain(|(s, _)| s != session);
                sessions.push((session.to_owned(), on_edge));
            }
            if self.running.is_some() {
                return true;
            }
            match RunningHook::spawn(self.sessions.clone()) {
                Some(hook) => {
                    self.running = Some(hook);
                    true
                }
                None => {
                    let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                    sessions.retain(|(s, _)| s != session);
                    false
                }
            }
        }

        pub(crate) fn stop(&mut self, session: &str) {
            let empty = {
                let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
                sessions.retain(|(s, _)| s != session);
                sessions.is_empty()
            };
            if empty {
                self.running = None;
            }
        }
    }

    impl Drop for PointerObserver {
        fn drop(&mut self) {
            self.sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            self.running = None;
        }
    }

    impl RunningHook {
        fn spawn(sessions: Sessions) -> Option<Self> {
            let (tx, rx) = mpsc::sync_channel::<RawEdge>(QUEUE_CAP);
            *HOOK_TX.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);

            let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, ()>>(1);
            let hook_thread = std::thread::Builder::new()
                .name("exact-global-pointer-hook".into())
                .spawn(move || {
                    let hook = unsafe {
                        SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), null_mut(), 0)
                    };
                    if hook.is_null() {
                        let _ = ready_tx.send(Err(()));
                        return;
                    }
                    let tid =
                        unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
                    let _ = ready_tx.send(Ok(tid));
                    let mut msg: MSG = unsafe { std::mem::zeroed() };
                    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {}
                    unsafe {
                        UnhookWindowsHookEx(hook);
                    }
                })
                .ok()?;

            let hook_thread_id = match ready_rx.recv() {
                Ok(Ok(tid)) => tid,
                _ => {
                    *HOOK_TX.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    let _ = hook_thread.join();
                    return None;
                }
            };

            let dispatch_thread = std::thread::Builder::new()
                .name("exact-global-pointer-dispatch".into())
                .spawn(move || dispatch_loop(rx, sessions))
                .ok();
            let Some(dispatch_thread) = dispatch_thread else {
                unsafe {
                    PostThreadMessageW(hook_thread_id, WM_QUIT, 0, 0);
                }
                *HOOK_TX.lock().unwrap_or_else(|e| e.into_inner()) = None;
                let _ = hook_thread.join();
                return None;
            };

            Some(Self {
                hook_thread_id,
                hook_thread: Some(hook_thread),
                dispatch_thread: Some(dispatch_thread),
            })
        }
    }

    impl Drop for RunningHook {
        fn drop(&mut self) {
            unsafe {
                PostThreadMessageW(self.hook_thread_id, WM_QUIT, 0, 0);
            }
            if let Some(handle) = self.hook_thread.take() {
                let _ = handle.join();
            }
            *HOOK_TX.lock().unwrap_or_else(|e| e.into_inner()) = None;
            if let Some(handle) = self.dispatch_thread.take() {
                let _ = handle.join();
            }
        }
    }

    fn key_down(vk: u16) -> bool {
        unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
    }

    unsafe extern "system" fn low_level_mouse_proc(
        code: i32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if code >= 0 && lparam != 0 {
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            if let Some((down, button)) = parse_mouse_message(wparam as u32, info.mouseData) {
                let hwnd = unsafe { WindowFromPoint(info.pt) };
                let outside = if hwnd.is_null() {
                    true
                } else {
                    let mut pid: u32 = 0;
                    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
                    pid != unsafe { GetCurrentProcessId() }
                };
                let edge = RawEdge {
                    down,
                    button,
                    pt: [info.pt.x, info.pt.y],
                    outside,
                    modifiers: [
                        key_down(VK_MENU),
                        key_down(VK_CONTROL),
                        key_down(VK_LWIN) || key_down(VK_RWIN),
                        key_down(VK_SHIFT),
                    ],
                    time: info.time,
                };
                if let Ok(guard) = HOOK_TX.try_lock() {
                    if let Some(tx) = guard.as_ref() {
                        let _ = tx.try_send(edge);
                    }
                }
            }
        }
        unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
    }

    fn dispatch_loop(rx: mpsc::Receiver<RawEdge>, sessions: Sessions) {
        let mut tracker = OutsideTracker::default();
        let mut ticks = TickExtender::default();
        while let Ok(raw) = rx.recv() {
            if !tracker.on_edge(raw.down, raw.button, raw.outside) {
                continue;
            }
            let hmon = unsafe {
                MonitorFromPoint(
                    POINT {
                        x: raw.pt[0],
                        y: raw.pt[1],
                    },
                    MONITOR_DEFAULTTONEAREST,
                )
            } as isize;
            let monitors = crate::displays::monitors_best_effort().unwrap_or_default();
            let screen = to_screen_css(&monitors, hmon, raw.pt);
            let time_stamp = ticks.extend(raw.time);
            let edge = make_edge(raw.down, screen, raw.button, raw.modifiers, time_stamp);
            let guard = sessions.lock().unwrap_or_else(|e| e.into_inner());
            for (_, cb) in guard.iter() {
                cb(edge);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::displays::Monitor;

    #[test]
    fn mouse_messages_map_only_button_edges_to_ui_events_buttons() {
        assert_eq!(parse_mouse_message(WM_LBUTTONDOWN, 0), Some((true, 0)));
        assert_eq!(parse_mouse_message(WM_LBUTTONUP, 0), Some((false, 0)));
        assert_eq!(parse_mouse_message(WM_MBUTTONDOWN, 0), Some((true, 1)));
        assert_eq!(parse_mouse_message(WM_MBUTTONUP, 0), Some((false, 1)));
        assert_eq!(parse_mouse_message(WM_RBUTTONDOWN, 0), Some((true, 2)));
        assert_eq!(parse_mouse_message(WM_RBUTTONUP, 0), Some((false, 2)));
        assert_eq!(
            parse_mouse_message(WM_XBUTTONDOWN, 1 << 16),
            Some((true, 3))
        );
        assert_eq!(parse_mouse_message(WM_XBUTTONUP, 1 << 16), Some((false, 3)));
        assert_eq!(
            parse_mouse_message(WM_XBUTTONDOWN, 2 << 16),
            Some((true, 4))
        );
        assert_eq!(parse_mouse_message(WM_XBUTTONUP, 2 << 16), Some((false, 4)));
        // Moves, wheel events and unknown X buttons are ignored.
        assert_eq!(parse_mouse_message(0x0200, 0), None); // WM_MOUSEMOVE
        assert_eq!(parse_mouse_message(0x020A, 120 << 16), None); // WM_MOUSEWHEEL
        assert_eq!(parse_mouse_message(0x020E, 120 << 16), None); // WM_MOUSEHWHEEL
        assert_eq!(parse_mouse_message(WM_XBUTTONDOWN, 3 << 16), None);
    }

    #[test]
    fn outside_tracker_keeps_drag_pairs_and_drops_in_app_clicks() {
        let mut t = OutsideTracker::default();
        // Outside click: both down and up emitted.
        assert!(t.on_edge(true, 0, true));
        assert!(t.on_edge(false, 0, true));
        // Outside press dragged over our own window: release still emitted.
        assert!(t.on_edge(true, 0, true));
        assert!(t.on_edge(false, 0, false));
        // Inside click: neither emitted.
        assert!(!t.on_edge(true, 0, false));
        assert!(!t.on_edge(false, 0, false));
        // Inside press dragged outside: neither emitted.
        assert!(!t.on_edge(true, 2, false));
        assert!(!t.on_edge(false, 2, true));
        // Orphan release (held before subscription): outside emitted, inside dropped.
        assert!(t.on_edge(false, 1, true));
        assert!(!t.on_edge(false, 1, false));
    }

    #[test]
    fn tick_extender_is_monotonic_across_u32_wraparound() {
        let mut ticks = TickExtender::default();
        let a = ticks.extend(u32::MAX - 10);
        let b = ticks.extend(5);
        assert_eq!(b - a, 16.0);
        // Slightly out-of-order timestamp never moves backward.
        let c = ticks.extend(3);
        assert_eq!(c, b);
        let d = ticks.extend(15);
        assert_eq!(d - b, 10.0);
    }

    #[test]
    fn mixed_dpi_coordinates_match_llp_1178_display_layout() {
        // Primary 1920x1080 at 100% scale, secondary to the right 3840x2160 at 200% scale.
        let primary = Monitor {
            rect: [0, 0, 1920, 1080],
            work: [0, 0, 1920, 1040],
            scale: 1.0,
            primary: true,
            id: (1, Vec::new(), None, String::new()),
            ..Monitor::default()
        };
        let secondary = Monitor {
            rect: [1920, 0, 5760, 2160],
            work: [1920, 0, 5760, 2120],
            scale: 2.0,
            primary: false,
            id: (2, Vec::new(), None, String::new()),
            ..Monitor::default()
        };
        let monitors = [primary, secondary];
        assert_eq!(to_screen_css(&monitors, 1, [320, 140]), (320.0, 140.0));
        // 400 physical px right of secondary origin (1920) at 200% scale = 1920 + 200 = 2120 CSS px.
        assert_eq!(to_screen_css(&monitors, 2, [2320, 400]), (2120.0, 200.0));
        // Empty monitor list falls back cleanly to raw physical coords.
        assert_eq!(to_screen_css(&[], 0, [-50, 80]), (-50.0, 80.0));
    }
}
