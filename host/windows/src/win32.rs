//! The window thread owns the STA and posts input, including during native
//! move and resize loops. It neither calls the engine nor borrows its state.
use crate::{Animation, Display, Frame, Held, Input, Message, Program, Quad, Targets, TextLayer};
use exact_plan::Plan;
use std::{
    ptr::{null, null_mut},
    sync::mpsc::{self, RecvTimeoutError, TrySendError},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Ole::*},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[cfg(feature = "post-attention")]
pub(crate) mod attention;
#[cfg(feature = "before-unload")]
mod closing;
mod keys;
#[cfg(feature = "shortcut-menu")]
mod menu;
#[cfg(feature = "shortcut-menu")]
pub(crate) mod shortcut;

#[cfg(feature = "fields")]
pub(crate) mod entry;
#[cfg(feature = "system-theme")]
mod theme;

const STOPPED: u32 = WM_APP + 1;
const CAPTION: u32 = WM_APP + 4;
#[cfg(feature = "post-attention")]
const ATTENTION: u32 = WM_APP + 10;
#[cfg(feature = "copy-text")]
const WRITE: u32 = WM_APP + 2;
#[cfg(feature = "copy-text")]
pub(crate) mod copies;
#[cfg(feature = "folder-drop")]
mod incoming;
#[cfg(feature = "player")]
pub(super) mod playback;
#[cfg(feature = "text-export")]
pub(crate) mod save;
#[cfg(feature = "player")]
mod transport;
const INITIAL: (i32, i32) = (640, 480);

fn error(operation: &str) -> String {
    format!("{operation}: {}", std::io::Error::last_os_error())
}

#[cfg(feature = "warp")]
mod composition;
#[cfg(feature = "quads")]
mod quads;
#[cfg(feature = "warp")]
mod retained;

#[cfg(feature = "warp")]
mod alarm;
#[cfg(feature = "fields")]
mod input;
#[cfg(all(feature = "warp", not(feature = "fields")))]
use alarm::{channel, Receiver, Sender};
#[cfg(feature = "fields")]
use input::{Receiver, Sender};
#[cfg(not(any(feature = "warp", feature = "fields")))]
use mpsc::{sync_channel as channel, Receiver, SyncSender as Sender};

struct App<C: crate::Sources> {
    calls: C,
    program: Program,
    animation: Option<Animation<C>>,
}

pub fn run(plan: Plan) -> Result<(), String> {
    run_program(Program::admit(plan, "/")?)
}

pub fn run_program(program: Program) -> Result<(), String> {
    start(program, ())
}

/// Launch the plan built into a product with the provider for this window.
pub fn run_with_calls<C: crate::Sources>(plan: Plan, calls: C) -> Result<(), String> {
    start(Program::checked(plan, "/", &calls)?, calls)
}

fn start<C: crate::Sources>(program: Program, calls: C) -> Result<(), String> {
    #[cfg(feature = "directwrite")]
    let program = program.with_directwrite();
    launch(App {
        program,
        calls,
        animation: None,
    })
}

#[cfg(feature = "quads")]
pub fn run_animated(plan: Plan, animation: Animation) -> Result<(), String> {
    launch(App {
        program: Program::admit(plan, "/")?,
        calls: (),
        animation: Some(animation),
    })
}

fn launch<C: crate::Sources>(app: App<C>) -> Result<(), String> {
    let style = if cfg!(feature = "warp") {
        WS_EX_NOREDIRECTIONBITMAP
    } else {
        0
    };
    unsafe { window(Some(procedure), style, |hwnd| pump(hwnd, app)) }
}

/// Run one window on an OLE STA.
///
/// # Safety
/// Supply a window procedure that handles callbacks from creation through
/// destruction, including messages before the pump starts. It must never
/// unwind across the Win32 boundary.
pub unsafe fn with_window(
    proc: WNDPROC,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    window(proc, 0, pump)
}

#[cfg(feature = "file-picker")]
/// Keep the UI thread initialized from the startup dialog through window exit.
pub fn run_desktop(title: &str, launch: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    let result = apartment().and_then(|_ui| launch());
    result.inspect_err(|error| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(error.as_str()),
            &HSTRING::from(title),
            MB_ICONERROR,
        );
    })
}

fn apartment() -> Result<impl Drop, String> {
    let result = unsafe { OleInitialize(null()) };
    if result < 0 {
        return Err(format!("OleInitialize failed ({result:#x})"));
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    Ok(Apartment)
}

unsafe fn window(
    proc: WNDPROC,
    style: WINDOW_EX_STYLE,
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    let _apartment = apartment()?;
    if SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2).is_null() {
        return Err(error("SetThreadDpiAwarenessContext"));
    }
    let sized = |hwnd| initial_size(hwnd).and_then(|()| pump(hwnd));
    with_window_class(proc, w!("ExactWindow"), w!("Exact"), style, INITIAL, sized)
}

/// Run a window with a caller-owned apartment, DPI policy and message loop.
///
/// # Safety
/// Keep the class and caption strings valid through destruction. The procedure
/// must handle callbacks from creation through destruction without unwinding.
/// Return from the pump on the owning thread.
pub unsafe fn with_window_class(
    proc: WNDPROC,
    name: windows_sys::core::PCWSTR,
    caption: windows_sys::core::PCWSTR,
    style: WINDOW_EX_STYLE,
    size: (i32, i32),
    pump: impl FnOnce(HWND) -> Result<(), String>,
) -> Result<(), String> {
    let class = WNDCLASSW {
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        lpszClassName: name,
        lpfnWndProc: proc,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(error("RegisterClassW"));
    }
    let hwnd = CreateWindowExW(
        style,
        class.lpszClassName,
        caption,
        WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        size.0,
        size.1,
        null_mut(),
        null_mut(),
        class.hInstance,
        null(),
    );
    struct Window(HWND, WNDCLASSW);
    impl Drop for Window {
        fn drop(&mut self) {
            unsafe {
                if IsWindow(self.0) != 0 {
                    DestroyWindow(self.0);
                }
                UnregisterClassW(self.1.lpszClassName, self.1.hInstance);
            }
        }
    }
    let _window = Window(hwnd, class);
    if hwnd.is_null() {
        return Err(error("CreateWindowExW"));
    }
    pump(hwnd)
}

/// Read the current client extent.
///
/// # Safety
/// Pass a live window on its owning thread.
pub unsafe fn client_size(hwnd: HWND) -> Result<(u32, u32), String> {
    let mut rect = RECT::default();
    if GetClientRect(hwnd, &mut rect) == 0 {
        return Err(error("GetClientRect"));
    }
    Ok((rect.right as u32, rect.bottom as u32))
}

#[cfg(feature = "slider")]
pub(super) type Drag = std::sync::Arc<std::sync::Mutex<Option<i32>>>;

struct Port {
    #[cfg(feature = "slider")]
    drag: std::cell::RefCell<Drag>,
    #[cfg(feature = "before-unload")]
    guard: Option<closing::Guard>,
    #[cfg(feature = "folder-drop")]
    folders: Option<incoming::Folders>,
    #[cfg(feature = "player")]
    media_keys: bool,
    #[cfg(feature = "fields")]
    child: std::cell::OnceCell<crate::field::Control>,
    hwnd: HWND,
    targets: Targets,
    tx: Sender<Message>,
}

impl Drop for Port {
    fn drop(&mut self) {
        unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
        #[cfg(feature = "fields")]
        if let Some(control) = self.child.get() {
            unsafe {
                SetWindowLongPtrW(control.hwnd.0, GWLP_USERDATA, 0);
                DestroyWindow(control.hwnd.0);
                UnregisterClassW(w!("ExactField"), GetModuleHandleW(null()));
            }
        }
    }
}

unsafe fn initial_size(hwnd: HWND) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    if dpi == 0 {
        return Err("GetDpiForWindow returned no DPI".into());
    }
    let physical = |n| (n * dpi as i32 + 48) / USER_DEFAULT_SCREEN_DPI as i32;
    let mut rect = RECT {
        right: physical(INITIAL.0),
        bottom: physical(INITIAL.1),
        ..Default::default()
    };
    if AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0, dpi) == 0 {
        return Err(error("AdjustWindowRectExForDpi"));
    }
    position(hwnd, rect, SWP_NOMOVE)
}

#[cfg(any(feature = "system-theme", feature = "titlebar"))]
pub(super) unsafe fn frame_attribute(hwnd: HWND, attribute: i32, value: u32) {
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    DwmSetWindowAttribute(hwnd, attribute as u32, (&raw const value).cast(), 4);
}

pub(super) unsafe fn position(
    hwnd: HWND,
    r: RECT,
    flags: SET_WINDOW_POS_FLAGS,
) -> Result<(), String> {
    let size = (r.right - r.left, r.bottom - r.top);
    let flags = flags | SWP_NOZORDER | SWP_NOACTIVATE;
    if SetWindowPos(hwnd, null_mut(), r.left, r.top, size.0, size.1, flags) == 0 {
        return Err(error("SetWindowPos"));
    }
    Ok(())
}

unsafe fn pump<C: crate::Sources>(hwnd: HWND, app: App<C>) -> Result<(), String> {
    let dpi = GetDpiForWindow(hwnd);
    let size = client_size(hwnd)?;
    let handle = hwnd as usize;
    let targets = Targets {
        #[cfg(feature = "player")]
        playback: app
            .calls
            .media()
            .filter(|_| C::SYSTEM_PLAYBACK && C::MEDIA_KEYS)
            .map(|files| {
                let count = match files {
                    crate::MediaFiles::Snapshots(items) => items.len(),
                    crate::MediaFiles::Selected(items) => items.len(),
                };
                std::sync::Arc::new(playback::Status::new(C::SYSTEM_TRACKS, count).into())
            }),
        caption: app.program.caption.then(Default::default),
        #[cfg(feature = "post-attention")]
        attention: C::POST_ATTENTION.is_some().then(Default::default),
        ..Default::default()
    };
    #[cfg(feature = "player")]
    if C::TEXT_EXPORT {
        targets.copies.lock().unwrap().playlist = app.calls.playlist_names().cloned();
    }
    #[cfg(not(feature = "fields"))]
    let (tx, rx) = channel(256);
    #[cfg(feature = "fields")]
    let (tx, rx) = input::channel(256, |event: &Message| {
        matches!(&event.field, Some(crate::field::Event::Edit(edit))
            if !edit.composing && edit.inserted.len() <= 4)
    });
    #[cfg(feature = "before-unload")]
    let (guard, decisions) = closing::pair(app.program.guarded);
    let port = Box::new(Port {
        #[cfg(feature = "slider")]
        drag: Default::default(),
        #[cfg(feature = "before-unload")]
        guard,
        #[cfg(feature = "folder-drop")]
        folders: C::OPEN_FOLDER.map(incoming::Folders::new),
        #[cfg(feature = "player")]
        media_keys: C::MEDIA_KEYS && app.calls.media().is_some(),
        #[cfg(feature = "fields")]
        child: Default::default(),
        hwnd,
        targets: targets.clone(),
        tx,
    });
    SetLastError(0);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*port as *const Port as isize);
    if GetLastError() != 0 {
        return Err(error("SetWindowLongPtrW"));
    }
    #[cfg(feature = "folder-drop")]
    if port.folders.is_some() {
        windows::Win32::UI::Shell::DragAcceptFiles(windows::Win32::Foundation::HWND(hwnd), true);
    }
    // A late answer must not keep the input channel connected after close.
    let notify = cfg!(feature = "system-theme")
        || !C::NAMES.is_empty()
        || !app.program.app.plan().fetches.is_empty();
    #[cfg(feature = "player")]
    let notify = notify || app.calls.media().is_some();
    let notifier = notify.then(|| std::sync::Arc::new(port.tx.clone()));
    let sender = notifier.as_ref().map(std::sync::Arc::downgrade);
    #[cfg(feature = "system-theme")]
    let _theme = theme::watch(hwnd, targets.clone(), sender.clone().unwrap());
    ShowWindow(hwnd, SW_SHOWNORMAL);
    let worker = thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let result = std::panic::catch_unwind(move || {
                engine(
                    handle,
                    app,
                    size,
                    dpi,
                    targets,
                    rx,
                    sender,
                    #[cfg(feature = "before-unload")]
                    decisions,
                )
            });
            PostMessageW(handle as HWND, STOPPED, 0, 0);
            result.map_err(|_| "engine panicked".to_string())?
        })
        .map_err(|e| format!("engine thread: {e}"))?;
    #[cfg(feature = "player")]
    let mut panel = None;
    let mut msg = MSG::default();
    let status = loop {
        match GetMessageW(&mut msg, null_mut(), 0, 0) {
            -1 => break Err(error("GetMessageW")),
            0 if msg.wParam == 0 => break Ok(()),
            0 if msg.wParam == 2 => break Err("Windows input queue exceeded 256 messages".into()),
            0 => break Err("window procedure failed".into()),
            #[cfg(feature = "player")]
            _ if msg.hwnd == hwnd && msg.message == transport::UPDATE => {
                transport::update(&mut panel, &port);
            }
            _ => {
                #[cfg(feature = "fields")]
                if C::SINGLE_INPUT {
                    match port.field_key(&msg) {
                        Ok(true) => continue,
                        Ok(false) => (),
                        Err(e) => break Err(e.to_string()),
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    };
    #[cfg(feature = "player")]
    drop(panel);
    drop(notifier);
    drop(port);
    worker.join().map_err(|_| "worker failed")??;
    status
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    std::panic::catch_unwind(|| handle(hwnd, message, wparam, lparam)).unwrap_or_else(|_| {
        PostQuitMessage(1);
        0
    })
}

unsafe fn handle(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let sender = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Port;
    if sender.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    #[cfg(feature = "post-attention")]
    if hwnd == (*sender).hwnd
        && matches!(
            message,
            ATTENTION | WM_SIZE | WM_CLOSE | WM_ENDSESSION | WM_NCDESTROY
        )
    {
        if let Some(slot) = (*sender).targets.attention.clone() {
            let start = message == ATTENTION;
            let act = if start {
                let skip = IsIconic(hwnd) == 0 || GetForegroundWindow() == hwnd;
                slot.lock().unwrap().take(skip)
            } else {
                slot.lock()
                    .unwrap()
                    .resize(message == WM_SIZE && wparam == SIZE_MINIMIZED as usize)
            };
            if act {
                FlashWindowEx(&FLASHWINFO {
                    cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                    hwnd,
                    dwFlags: if start { FLASHW_TRAY } else { FLASHW_STOP },
                    uCount: 1,
                    dwTimeout: 0,
                });
            }
        }
        if message == ATTENTION {
            return 0;
        }
    }
    #[cfg(feature = "before-unload")]
    if hwnd == (*sender).hwnd && closing::handle(&*sender, message) {
        return 0;
    }
    #[cfg(feature = "folder-drop")]
    if message == WM_DROPFILES {
        incoming::receive(hwnd, wparam, (*sender).folders.as_ref());
        return 0;
    }
    if message == CAPTION {
        if let Some(slot) = &(*sender).targets.caption {
            let title = slot.lock().unwrap().take();
            if let Some(title) = title {
                if SetWindowTextW(hwnd, title.as_ptr()) == 0 {
                    PostQuitMessage(1);
                }
            }
        }
        return 0;
    }
    #[cfg(feature = "fields")]
    if let Some(result) = (*sender).field_message(hwnd, message, wparam, lparam) {
        return result.unwrap_or_else(|e| {
            eprintln!("Windows input failed: {e}");
            PostQuitMessage(1);
            0
        });
    }
    let tx = (*sender).tx.clone();
    let targets = (*sender).targets.clone();
    #[cfg(feature = "player")]
    if matches!(message, WM_SIZE | WM_CLOSE) || message == WM_ENDSESSION && wparam != 0 {
        transport::minimize(
            &*sender,
            message == WM_SIZE && wparam == SIZE_MINIMIZED as usize,
        );
    }
    #[cfg(feature = "copy-text")]
    let foreground =
        || GetForegroundWindow() == hwnd && GetFocus() == hwnd && IsWindowVisible(hwnd) != 0;
    let send = |event: Message, _press: bool| {
        #[cfg(feature = "copy-text")]
        let mut event = event;
        #[cfg(feature = "copy-text")]
        if _press && foreground() {
            event.press = Some(targets.copies.lock().unwrap().interval());
        }
        // Losing an up or cancel can leave a different control armed.
        if let Err(TrySendError::Full(_)) = tx.try_send(event) {
            PostQuitMessage(2);
        }
    };
    #[cfg(feature = "shortcut-menu")]
    if message == shortcut::SHOW {
        if let Some(event) = shortcut::show(hwnd, &targets) {
            send(event, true);
        }
        return 0;
    }
    #[cfg(feature = "copy-text")]
    match message {
        WM_KILLFOCUS | WM_CANCELMODE | WM_CLOSE | WM_ENDSESSION => {
            let mut pending = targets.copies.lock().unwrap();
            pending.cancel();
            #[cfg(feature = "text-export")]
            if message == WM_CLOSE || message == WM_ENDSESSION && wparam != 0 {
                pending.closed = true;
            }
        }
        #[cfg(feature = "text-export")]
        save::PICK | save::FAILED => {
            save::handle(&*sender, message, foreground());
            return 0;
        }
        WRITE => {
            let text = targets.copies.lock().unwrap().take();
            if let Some(text) = text.filter(|_| foreground()) {
                let owner = windows::Win32::Foundation::HWND(hwnd);
                if let Err(error) = crate::clipboard::write(owner, std::iter::once(text.as_str())) {
                    eprintln!("Windows could not copy text: {error}");
                }
            }
            return 0;
        }
        _ => {}
    }
    let post = |input| {
        let press = matches!(input, Input::Up(..) | Input::Stroke(_, _, false));
        send(targets.capture(input), press);
    };
    let x = lparam as i16 as i32;
    let y = (lparam >> 16) as i16 as i32;
    match message {
        WM_CLOSE => post(Input::Close),
        WM_QUERYENDSESSION => return 1,
        #[cfg(feature = "before-unload")]
        WM_ENDSESSION if wparam != 0 && (*sender).guard.is_some() => PostQuitMessage(0),
        WM_ENDSESSION if wparam != 0 => post(Input::Close),
        STOPPED => PostQuitMessage(0),
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_PAINT => {
            paint_window(hwnd, None);
            // DirectComposition retains the visual across exposure.
            #[cfg(not(feature = "warp"))]
            post(Input::Expose);
        }
        WM_SIZE if wparam == SIZE_MINIMIZED as usize => post(Input::Size(0, 0)),
        WM_SIZE | WM_DPICHANGED => {
            if message == WM_DPICHANGED && position(hwnd, *(lparam as *const RECT), 0).is_err() {
                PostQuitMessage(1);
                return 0;
            }
            // A DPI change need not resize the client. A nested WM_SIZE
            // may report the same extent and DPI, which dispatch ignores.
            match client_size(hwnd) {
                Ok(size) => post(Input::Resize(size, GetDpiForWindow(hwnd))),
                Err(_) => PostQuitMessage(1),
            }
        }
        WM_LBUTTONDOWN => {
            #[cfg(feature = "slider")]
            (*sender).drag.take();
            post(Input::Down(x, y));
            SetCapture(hwnd);
        }
        #[cfg(feature = "slider")]
        WM_MOUSEMOVE if GetCapture() == hwnd => {
            // One replaceable sample per capture. A release carries its own final position.
            let drag = (*sender).drag.borrow().clone();
            let mut sample = drag.lock().unwrap();
            if sample.replace(x).is_none() {
                let mut event = targets.capture(Input::Drag(x));
                event.drag = Some(drag.clone());
                if tx.try_send(event).is_err() {
                    *sample = None;
                }
            }
        }
        WM_LBUTTONUP => {
            post(Input::Up(x, y));
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
        WM_CAPTURECHANGED | WM_KILLFOCUS | WM_CANCELMODE => {
            post(Input::Cancel);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_CONTEXTMENU if wparam == hwnd as usize => {
            if (x, y) == (-1, -1) {
                post(Input::Context(None));
            } else {
                let mut point = POINT { x, y };
                let mut client = RECT::default();
                if ScreenToClient(hwnd, &mut point) == 0
                    || GetClientRect(hwnd, &mut client) == 0
                    || PtInRect(&client, point) == 0
                {
                    return DefWindowProcW(hwnd, message, wparam, lparam);
                }
                post(Input::Context(Some((point.x, point.y))));
            }
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let mut point = POINT { x, y };
            if ScreenToClient(hwnd, &mut point) != 0 {
                let [dx, dy] = crate::wheel_delta(message, wparam);
                post(if dx == 0. {
                    Input::Wheel(point.x, point.y, dy)
                } else {
                    Input::Horizontal(point.x, point.y, dx)
                });
            }
        }
        #[cfg(feature = "player")]
        WM_APPCOMMAND if (*sender).media_keys => {
            let Some(key) = playback::media_key(lparam) else {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            };
            if matches!(key, "MediaTrackNext" | "MediaTrackPrevious")
                && targets
                    .playback
                    .as_ref()
                    .is_some_and(|slot| slot.lock().unwrap().navigation().strong_count() != 0)
            {
                return 1;
            }
            let event = targets.capture(Input::Stroke(key, Held::default(), false));
            send(event, false);
            return 1;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let held = Held {
                shift: GetKeyState(VK_SHIFT as i32) < 0,
                control: GetKeyState(VK_CONTROL as i32) < 0,
                alt: GetKeyState(VK_MENU as i32) < 0,
                meta: GetKeyState(VK_LWIN as i32) < 0 || GetKeyState(VK_RWIN as i32) < 0,
            };
            let Some(name) = keys::name(message, wparam as u16, held) else {
                return DefWindowProcW(hwnd, message, wparam, lparam);
            };
            post(Input::Stroke(name, held, lparam & (1 << 30) != 0));
        }
        _ => return DefWindowProcW(hwnd, message, wparam, lparam),
    }
    0
}

fn engine<C: crate::Sources>(
    handle: usize,
    mut app: App<C>,
    size: (u32, u32),
    dpi: u32,
    targets: Targets,
    rx: Receiver<Message>,
    sender: Option<std::sync::Weak<Sender<Message>>>,
    #[cfg(feature = "before-unload")] decisions: Option<closing::Decisions>,
) -> Result<(), String> {
    #[cfg(feature = "player")]
    let audio = app.calls.media();
    let window = targets.clone();
    let wake = move || {
        if let Some(tx) = sender.as_ref().and_then(std::sync::Weak::upgrade) {
            // A full channel already has a turn waiting to drain the mailbox.
            let _ = tx.try_send(window.capture(Input::Tick));
        }
    };
    let mut display = Display::start(
        &app.program,
        app.calls,
        size,
        dpi,
        targets.clone(),
        wake.clone(),
    )?;
    #[cfg(feature = "quads")]
    if app.animation.is_none() {
        app.animation = Animation::from_contract(&mut display.host);
    }
    #[cfg(feature = "copy-text")]
    let press = {
        let current = std::rc::Rc::new(std::cell::Cell::new(None));
        #[cfg(feature = "text-export")]
        if C::TEXT_EXPORT {
            let turn = current.clone();
            let copies = targets.copies.clone();
            display.host.on_text_export(move |name, text| {
                copies
                    .lock()
                    .unwrap()
                    .offer(turn.get(), name, text, || unsafe {
                        PostMessageW(handle as HWND, save::PICK, 0, 0) != 0
                    });
            });
        }
        let turn = current.clone();
        let copies = targets.copies.clone();
        display.host.on_copy(move |text| {
            let queued = copies.lock().unwrap().queue(turn.get(), text, || unsafe {
                PostMessageW(handle as HWND, WRITE, 0, 0) != 0
            });
            if !queued {
                eprintln!("Windows declined a stale, invalid or excess clipboard write");
            }
        });
        current
    };
    let start = Instant::now();
    let now = move || start.elapsed().as_secs_f64() * 1000.0;
    display.host.lend_clock(Box::new(now))?;

    #[cfg(feature = "warp")]
    let premultiplied = cfg!(feature = "quads")
        && retained::input_driven(&mut display.host, app.animation.as_ref());

    // One frame in flight. Only the engine thread waits for the result.
    let (frames, incoming) = mpsc::sync_channel::<(Frame, Vec<Quad>, (u32, u32), TextLayer)>(0);
    let (results, done) = mpsc::sync_channel(0);
    thread::scope(|scope| {
        #[cfg(feature = "player")]
        let playback = audio.map(|files| {
            let slot = targets.playback.clone();
            let publish = move |paused| transport::publish(handle, slot.as_deref(), paused);
            let playback = playback::Playback::start(
                scope,
                files,
                C::MEDIA_TIME,
                C::MEDIA_SEEK,
                wake,
                publish,
            );
            if C::MEDIA_SEEK {
                display.host.on_media_seek(playback.seeker());
            }
            if C::VIDEO {
                display.host.pictures_with(playback.pictures());
            }
            playback
        });
        scope.spawn(move || {
            let aware =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            if aware.is_null() {
                let failure = error("SetThreadDpiAwarenessContext");
                if incoming.recv().is_ok() {
                    let _ = results.send(Err(failure));
                }
                return;
            }
            #[cfg(feature = "warp")]
            let mut present = composition::presenter(handle, premultiplied);
            #[cfg(not(feature = "warp"))]
            let present = |frame: &Frame, _: &[Quad], pixels, _: &TextLayer| {
                blit(handle as HWND, frame, pixels)
            };
            for (frame, batch, pixels, text) in incoming {
                if results
                    .send(present(&frame, &batch, pixels, &text).map(|_| (frame, batch)))
                    .is_err()
                {
                    break;
                }
            }
        });
        let show = move |frame: Frame, batch: Vec<Quad>, pixels, text| {
            frames
                .send((frame, batch, pixels, text))
                .map_err(|_| "presenter stopped")?;
            done.recv().map_err(|_| "presenter stopped")?
        };
        let mut input = targets.capture(Input::Tick);
        let mut pending = None;
        let mut minimized = false;
        #[cfg(feature = "post-attention")]
        let mut minimized_at = 0;
        let mut caption = String::new();
        loop {
            #[cfg(feature = "slider")]
            if let Some(drag) = input.drag.take() {
                if let Some(x) = drag.lock().unwrap().take() {
                    input.input = Input::Drag(x);
                }
            }
            #[cfg(feature = "text-export")]
            if let Some(job) = input.save.take() {
                job.write(handle, &targets)?;
            }
            #[cfg(feature = "system-theme")]
            display
                .host
                .set_dark(targets.dark.load(std::sync::atomic::Ordering::Acquire));
            #[cfg(feature = "post-attention")]
            if matches!(input.input, Input::Size(..) | Input::Resize(..)) {
                minimized_at = input.minimized_at;
            }
            match input.input {
                Input::Size(w, h) | Input::Resize((w, h), _) => minimized = w == 0 || h == 0,
                _ => (),
            }
            if app.animation.is_none() {
                input = display.sample(input, &mut pending, || rx.try_recv().ok())?;
            }
            #[cfg(feature = "copy-text")]
            press.set(input.press);
            #[cfg(feature = "shortcut-menu")]
            let request = shortcut::receive(&mut display, &mut input)?;
            #[cfg(feature = "before-unload")]
            let requested = matches!(input.input, Input::Close);
            let running = if cfg!(feature = "quads") {
                let animation = app.animation.as_mut().map(|a| (a, start.elapsed()));
                display.composed_text(input, animation, &show)?
            } else {
                display.deliver(input, |frame, pixels| {
                    show(frame, Vec::new(), pixels, TextLayer::default()).map(|(f, _)| f)
                })?
            };
            #[cfg(feature = "copy-text")]
            press.set(None);
            if !running {
                #[cfg(feature = "before-unload")]
                if let Some(decisions) = &decisions {
                    if !closing::commit(handle, decisions, &display)? {
                        display.host.take_close();
                        input = targets.capture(Input::Tick);
                        continue;
                    }
                }
                break;
            }
            #[cfg(feature = "post-attention")]
            if let Some(slot) = &targets.attention {
                if display.host.take_post_attention()
                    && minimized
                    && slot.lock().unwrap().request(minimized_at)
                {
                    if unsafe { PostMessageW(handle as HWND, ATTENTION, 0, 0) } == 0 {
                        slot.lock().unwrap().take(true);
                    }
                }
            }
            if let Some(slot) = &targets.caption {
                let title = display
                    .host
                    .title()
                    .filter(|s| !s.is_empty() && s.len() <= 4096 && !s.contains('\0'))
                    .unwrap_or("Exact");
                if title != caption {
                    title.clone_into(&mut caption);
                    let wide = title.encode_utf16().chain([0]).collect();
                    let notify = slot.lock().unwrap().replace(wide).is_none();
                    if notify && unsafe { PostMessageW(handle as HWND, CAPTION, 0, 0) } == 0 {
                        return Err(error("posting the window title"));
                    }
                }
            }
            #[cfg(feature = "fields")]
            if C::SINGLE_INPUT && !minimized {
                entry::publish(handle, &mut display)?;
            }
            #[cfg(feature = "before-unload")]
            if requested {
                closing::notify(handle)?;
            }
            #[cfg(feature = "shortcut-menu")]
            if let Some(at) = request {
                shortcut::queue(handle, &display, at)?;
            }
            #[cfg(feature = "player")]
            if let Some(player) = &playback {
                let companion = display.host.companion();
                let mut tracks = companion.audio.values();
                let track = tracks.next();
                if tracks.next().is_some() {
                    return Err("Windows supports one active media element.".into());
                }
                let video = C::VIDEO
                    && track.is_some_and(|t| {
                        companion
                            .nodes
                            .get(&t.node)
                            .is_some_and(|meta| meta.semantic_tag.as_deref() != Some("audio"))
                    });
                // A clock repaint changes the revision stamped on queued controls.
                if C::MEDIA_TIME && pending.is_none() {
                    pending = rx.try_recv().ok();
                }
                let idle = C::MEDIA_TIME && pending.is_none() && !display.host.pointer_pressed();
                let volume = track.and_then(|t| companion.audio_volume.get(&t.node).copied());
                if let (Some(track), Some(event)) =
                    (track, player.update(track, volume, video, minimized, idle))
                {
                    display.host.audio_event(&track.clone(), event)?;
                    pending.get_or_insert_with(|| targets.capture(Input::Tick));
                }
            }
            let clock = start.elapsed();
            let deadline = display
                .host
                .deadline()
                .map(|at| Duration::from_secs_f64(at / 1000.0));
            let sample = app
                .animation
                .as_ref()
                .filter(|_| !minimized)
                .and_then(Animation::deadline);
            input = if let Some(event) = pending.take() {
                event
            } else {
                match deadline.into_iter().chain(sample).min() {
                    Some(at) => {
                        let wait = at.saturating_sub(clock);
                        match rx.recv_timeout(wait) {
                            Ok(event) => event,
                            Err(RecvTimeoutError::Timeout) => targets.capture(Input::Tick),
                            Err(RecvTimeoutError::Disconnected) => break,
                        }
                    }
                    None => match rx.recv() {
                        Ok(event) => event,
                        Err(_) => break,
                    },
                }
            };
            // Neither a continuous input stream nor a timer faster than
            // the display should starve the other.
            display.host.wake(now())?;
        }
        Ok(())
    })
}

/// A complete, top-down CPU frame retained for repaint.
pub struct Bitmap {
    frame: Frame,
    #[cfg(feature = "titlebar")]
    caption: Option<crate::titlebar::Cutout>,
}

#[cfg(feature = "titlebar")]
impl Bitmap {
    /// Follow the live caption even while repainting an older frame.
    pub fn reserve_caption(&mut self, cutout: &crate::titlebar::Cutout) {
        self.caption = Some(cutout.clone());
    }
}

impl TryFrom<Frame> for Bitmap {
    type Error = String;

    fn try_from(frame: Frame) -> Result<Self, String> {
        if frame.width > i32::MAX as u32
            || frame.height > i32::MAX as u32
            || frame.pixels.is_empty()
            || (frame.width as usize).checked_mul(frame.height as usize) != Some(frame.pixels.len())
        {
            return Err("expected a full CPU frame".into());
        }
        Ok(Self {
            frame,
            #[cfg(feature = "titlebar")]
            caption: None,
        })
    }
}

/// Validate the update region and repaint it if a frame is available.
///
/// # Safety
/// Call only while handling WM_PAINT on this window's owning thread.
pub unsafe fn paint_window(hwnd: HWND, bitmap: Option<&Bitmap>) {
    let mut paint = PAINTSTRUCT::default();
    let dc = BeginPaint(hwnd, &mut paint);
    if let Some(bitmap) = bitmap {
        #[cfg(feature = "titlebar")]
        if let Some(caption) = &bitmap.caption {
            caption.clear(dc);
        }
        let frame = &bitmap.frame;
        let (w, h) = (frame.width, frame.height);
        let pixels = frame.pixels.as_ptr().cast();
        let info = info(frame);
        SetDIBitsToDevice(dc, 0, 0, w, h, 0, 0, 0, h, pixels, &info, DIB_RGB_COLORS);
    }
    EndPaint(hwnd, &paint);
}

// The shared painter stores opaque 0xFFRRGGBB pixels. A negative height
// selects top-down rows, so the DIB needs no conversion or row reversal.
fn info(frame: &Frame) -> BITMAPINFO {
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = frame.width as i32;
    info.bmiHeader.biHeight = -(frame.height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info
}

#[cfg(not(feature = "warp"))]
fn blit(hwnd: HWND, frame: &Frame, (w, h): (u32, u32)) -> Result<(), String> {
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return Err(error("GetDC"));
        }
        let mode = SetStretchBltMode(dc, COLORONCOLOR);
        let rows = StretchDIBits(
            dc,
            0,
            0,
            w as i32,
            h as i32,
            0,
            0,
            frame.width as i32,
            frame.height as i32,
            frame.pixels.as_ptr().cast(),
            &info(frame),
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        ReleaseDC(hwnd, dc);
        if mode == 0 || (rows <= 0 && IsIconic(hwnd) == 0) {
            return Err("could not display the window frame".into());
        }
    }
    Ok(())
}
