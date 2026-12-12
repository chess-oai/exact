//! The desktop modules' host services on Windows (LLP 1133.025 D11 item 2,
//! `exact_painted::desktop`): hot keys by `RegisterHotKey`, attention by
//! `FlashWindowEx`, and the login item as a development build's `Run` value.
//!
//! - **Hot keys** are registered to a message-only window, so `WM_HOTKEY`
//!   reaches its procedure from the event loop and from any modal loop on
//!   the thread: the file dialog's, the edit menu's, a window's move or size
//!   loop ([RegisterHotKey](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-registerhotkey)).
//!   A modal loop dispatches a message for no window to nothing, so a chord
//!   registered with a null window was lost while one ran. If the window
//!   cannot be made, hot keys go to the thread, and the event loop's message
//!   hook still hears them.
//!   One registration per chord serves every reader of it; a press raises
//!   each reader's event as an activation (D11 item 3). `MOD_NOREPEAT`
//!   keeps a held chord to one press unless a reader asked for repeat
//!   (`windows.repeat`, D8): `WM_HOTKEY` does not mark a repeat, so while
//!   any reader of a chord asks for one, the chord is registered without
//!   the flag and every reader of it hears each repeat. The registration
//!   is made again as readers attach and leave. A modifier pair needs a
//!   low-level keyboard hook, which is not built: it answers `not-allowed`.
//! - **Print Screen alone** can be consumed by Snipping Tool even when
//!   `RegisterHotKey` succeeds (#195). A nonzero DWORD or an unreadable
//!   `HKCU\Control Panel\Keyboard\PrintScreenKeyForSnippingEnabled`
//!   answers `reserved`. A missing value is reserved from build 22000,
//!   or when the build cannot be read; an explicit zero permits registration.
//!   While a session reads it, a thread waits on that key
//!   ([RegNotifyChangeKeyValue](https://learn.microsoft.com/windows/win32/api/winreg/nf-winreg-regnotifychangekeyvalue))
//!   and, when the answer flips, has the session ask its readings again
//!   (#503): a reader of a chord the system took is dropped, and one of a
//!   chord it gave back is registered. Nothing intercepts the key itself.
//! - **Attention** flashes the taskbar button until the window comes to
//!   the front, or three times for an informational request, or the
//!   author's `windows.count` times, which beats `critical`
//!   ([FlashWindowEx](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-flashwindowex)).
//!   A hidden window has no taskbar button, so nothing is asked.
//! - **The login item** is a value under `HKCU\…\CurrentVersion\Run` named
//!   for the app, whose command line carries `--login` (and `hidden`);
//!   Settings › Apps › Startup turning it off writes `StartupApproved\Run`,
//!   which reads `requires-approval`. An installed build's startup task
//!   (Q13) is not built; this is what every build uses until it is.

#[cfg(windows)]
pub(super) use imp::Desktop;

mod pointer;

/// `aria-keyshortcuts` modifier names and their `MOD_*` bits.
const MODIFIERS: [(&str, u32); 4] = [("Alt", 1), ("Control", 2), ("Shift", 4), ("Meta", 8)];

/// A chord as `RegisterHotKey` takes it, `(MOD_* bits, virtual key)`, or
/// why it is not one: `None` for a key this table has no code for.
#[cfg_attr(not(windows), allow(dead_code))]
fn chord(keys: &str) -> Result<(u32, u32), &'static str> {
    if exact_runner::desktop::single_side_shortcut(keys).map_err(|_| "invalid")? {
        return Err("unsupported");
    }
    let parts: Vec<&str> = keys.split('+').collect();
    let (key, modifiers) = parts.split_last().ok_or("invalid")?;
    if let [a, b] = parts[..] {
        if a == b && MODIFIERS.iter().any(|(m, _)| *m == a) {
            return Err("not-allowed");
        }
    }
    let mut bits = 0;
    for m in modifiers {
        let (_, bit) = MODIFIERS.iter().find(|(n, _)| n == m).ok_or("invalid")?;
        bits |= bit;
    }
    Ok((bits, virtual_key(key).ok_or("invalid")?))
}

/// How attention flashes, `(until the window comes to the front, flashes)`:
/// the author's count when there is one (LLP 1133.025 D8), else until the
/// front for a critical request and three times for an informational one.
#[cfg_attr(not(windows), allow(dead_code))]
fn flash(critical: bool, count: Option<u32>) -> (bool, u32) {
    match count {
        Some(n) => (false, n),
        None if critical => (true, 0),
        None => (false, 3),
    }
}

/// `VK_SNAPSHOT`, the Print Screen key.
const PRINT_SCREEN: u32 = 0x2C;

/// A missing DWORD is `Ok(None)`; read errors include a wrong registry type.
/// Unknown ownership refuses bare Print Screen, including an unknown build
/// when the setting is missing. Build 22000 is the conservative Windows 11 cutoff.
#[cfg_attr(not(windows), allow(dead_code))]
fn available_chord(
    chord: (u32, u32),
    snipping: Result<Option<u32>, u32>,
    windows_build: Option<u32>,
) -> Result<(u32, u32), &'static str> {
    if chord == (0, PRINT_SCREEN) {
        let free = match snipping {
            Ok(Some(value)) => value == 0,
            Ok(None) => windows_build.is_some_and(|build| build < 22000),
            Err(_) => false,
        };
        if !free {
            return Err("reserved");
        }
    }
    Ok(chord)
}

/// Bare Print Screen's availability as last read, so that a change under
/// the keyboard's registry key asks readers again only when it flips.
#[cfg_attr(not(windows), allow(dead_code))]
struct PrintScreen(bool);

#[cfg_attr(not(windows), allow(dead_code))]
impl PrintScreen {
    fn new(snipping: Result<Option<u32>, u32>, windows_build: Option<u32>) -> PrintScreen {
        PrintScreen(available_chord((0, PRINT_SCREEN), snipping, windows_build).is_ok())
    }

    /// Takes a new reading; true when bare Print Screen's availability changed.
    fn flipped(&mut self, snipping: Result<Option<u32>, u32>, windows_build: Option<u32>) -> bool {
        let was = self.0;
        *self = PrintScreen::new(snipping, windows_build);
        was != self.0
    }
}

/// The virtual-key code of an `aria-keyshortcuts` key name: a letter,
/// digit or punctuation key, F1–F24, or a named key (`KeyboardEvent.key`'s
/// names). Punctuation is the US layout's key for the character, as macOS
/// takes its `kVK_ANSI_` key.
fn virtual_key(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase() as u32);
        }
        // The `VK_OEM_*` codes.
        return Some(match c {
            ';' => 0xBA,
            '=' => 0xBB,
            ',' => 0xBC,
            '-' => 0xBD,
            '.' => 0xBE,
            '/' => 0xBF,
            '`' => 0xC0,
            '[' => 0xDB,
            '\\' => 0xDC,
            ']' => 0xDD,
            '\'' => 0xDE,
            _ => return None,
        });
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then(|| 0x6F + n);
    }
    Some(match key {
        "Space" | " " => 0x20,
        "Enter" => 0x0D,
        "Escape" => 0x1B,
        "Tab" => 0x09,
        "Backspace" => 0x08,
        "Delete" => 0x2E,
        "Insert" => 0x2D,
        "Home" => 0x24,
        "End" => 0x23,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "ArrowLeft" => 0x25,
        "ArrowUp" => 0x26,
        "ArrowRight" => 0x27,
        "ArrowDown" => 0x28,
        "PrintScreen" => PRINT_SCREEN,
        _ => return None,
    })
}

/// The command line a `Run` value starts the app with.
#[cfg_attr(not(windows), allow(dead_code))]
fn run_value(exe: &str, hidden: bool) -> String {
    format!("\"{exe}\" --login{}", if hidden { " hidden" } else { "" })
}

/// The launch the login item made, from the process's arguments: whether
/// its registration asked `hidden`, or `None` for any other launch.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn login_launch(args: &[String]) -> Option<bool> {
    let at = args.iter().position(|a| a == "--login")?;
    Some(args.get(at + 1).is_some_and(|a| a == "hidden"))
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use exact_painted::desktop::{HotkeyEvent, Login, Refusal, Services};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use windows_sys::Win32::{
        Foundation::{
            GetLastError, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DATA, ERROR_PATH_NOT_FOUND,
            ERROR_SUCCESS, HWND,
        },
        System::Registry::{
            RegCloseKey, RegDeleteKeyValueW, RegGetValueW, RegNotifyChangeKeyValue, RegOpenKeyExW,
            RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_NOTIFY,
            KEY_QUERY_VALUE, REG_NOTIFY_CHANGE_LAST_SET, REG_SZ, RRF_RT_REG_BINARY,
            RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
        },
        UI::{
            Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, FlashWindowEx, GetForegroundWindow,
                IsWindowVisible, FLASHWINFO, FLASHW_TIMERNOFG, FLASHW_TRAY, HWND_MESSAGE, MSG,
                WM_HOTKEY, WM_NCDESTROY,
            },
        },
    };

    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const KEYBOARD: &str = r"Control Panel\Keyboard";
    /// `RegisterHotKey` fails so when another app holds the chord.
    const ERROR_HOTKEY_ALREADY_REGISTERED: u32 = 1409;

    struct Reader {
        session: String,
        id: String,
        repeat: bool,
        raises: HotkeyEvent,
    }
    struct Chord {
        keys: String,
        atom: i32,
        readers: Vec<Reader>,
        /// Whether the chord is registered without `MOD_NOREPEAT`.
        repeats: bool,
    }

    /// The sessions to ask again when bare Print Screen flips, by session.
    type Watchers = Arc<Mutex<Vec<(String, Box<dyn Fn() + Send>)>>>;

    /// The host's one hot-key table, taskbar button and launch.
    pub(crate) struct Desktop {
        name: String,
        hwnd: Cell<isize>,
        /// The message-only window hot keys are registered to, or 0 for the
        /// thread when it could not be made.
        listener: Cell<isize>,
        chords: RefCell<Vec<Chord>>,
        next: Cell<i32>,
        launch: Option<bool>,
        /// Wakes the event loop, whose next turn raises a press.
        wake: RefCell<Option<Box<dyn Fn()>>>,
        watchers: Watchers,
        /// Whether the thread that waits on the keyboard's key has started.
        watching: Cell<bool>,
        /// Process-wide listen-only outside pointer observer (`globalPointer`).
        pointer: RefCell<super::pointer::PointerObserver>,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// A message-only window whose procedure raises `desktop`'s hot keys, or
    /// null when it cannot be made. Made on the event loop's thread, which
    /// dispatches its messages.
    fn listen(desktop: std::rc::Weak<Desktop>) -> HWND {
        let class = wide("Static");
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        if window.is_null() {
            return window;
        }
        let data = Box::into_raw(Box::new(desktop));
        // The window holds the box until WM_NCDESTROY.
        if unsafe { SetWindowSubclass(window, Some(hear), 0, data as usize) } == 0 {
            unsafe {
                drop(Box::from_raw(data));
                DestroyWindow(window);
            }
            return std::ptr::null_mut();
        }
        window
    }

    unsafe extern "system" fn hear(
        window: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
        subclass: usize,
        data: usize,
    ) -> isize {
        unsafe {
            let desktop = data as *mut std::rc::Weak<Desktop>;
            match message {
                WM_HOTKEY => {
                    if let Some(desktop) = (*desktop).upgrade() {
                        desktop.pressed(wparam as i32);
                    }
                    return 0;
                }
                WM_NCDESTROY => {
                    RemoveWindowSubclass(window, Some(hear), subclass);
                    drop(Box::from_raw(desktop));
                }
                _ => {}
            }
            DefSubclassProc(window, message, wparam, lparam)
        }
    }

    fn snipping() -> Result<Option<u32>, u32> {
        let (key, name) = (wide(KEYBOARD), wide("PrintScreenKeyForSnippingEnabled"));
        let mut value = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut value as *mut u32).cast(),
                &mut size,
            )
        };
        match status {
            ERROR_SUCCESS if size == std::mem::size_of::<u32>() as u32 => Ok(Some(value)),
            ERROR_SUCCESS => Err(ERROR_INVALID_DATA),
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Ok(None),
            error => Err(error),
        }
    }

    fn windows_build() -> Option<u32> {
        let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let name = wide("CurrentBuildNumber");
        let mut buffer = [0u16; 32];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        let status = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let end = buffer.iter().position(|c| *c == 0)?;
        String::from_utf16(&buffer[..end]).ok()?.parse().ok()
    }

    /// Snipping Tool's setting, and the build when the setting is missing.
    fn print_screen_reading() -> (Result<Option<u32>, u32>, Option<u32>) {
        let snipping = snipping();
        let build = if snipping == Ok(None) {
            windows_build()
        } else {
            None
        };
        (snipping, build)
    }

    /// Waits on the keyboard's key for good, asking `watchers` again each
    /// time bare Print Screen flips from `print_screen`. A value set or
    /// deleted under the key ends each synchronous wait.
    fn watch_keyboard(watchers: Watchers, mut print_screen: super::PrintScreen) {
        let path = wide(KEYBOARD);
        let mut key: HKEY = std::ptr::null_mut();
        let opened = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                KEY_NOTIFY | KEY_QUERY_VALUE,
                &mut key,
            )
        };
        if opened != ERROR_SUCCESS {
            return;
        }
        while unsafe {
            RegNotifyChangeKeyValue(key, 0, REG_NOTIFY_CHANGE_LAST_SET, std::ptr::null_mut(), 0)
        } == ERROR_SUCCESS
        {
            let (snipping, build) = print_screen_reading();
            if print_screen.flipped(snipping, build) {
                let watchers = watchers.lock().unwrap_or_else(|e| e.into_inner());
                for (_, changed) in watchers.iter() {
                    changed();
                }
            }
        }
        unsafe { RegCloseKey(key) };
    }

    impl Desktop {
        /// The services for app `name`.
        pub(crate) fn install(name: &str) -> Rc<Desktop> {
            let args: Vec<String> = std::env::args().collect();
            let desktop = Rc::new(Desktop {
                name: name.to_owned(),
                hwnd: Cell::new(0),
                listener: Cell::new(0),
                chords: RefCell::new(Vec::new()),
                next: Cell::new(1),
                launch: super::login_launch(&args),
                wake: RefCell::new(None),
                watchers: Arc::default(),
                watching: Cell::new(false),
                pointer: RefCell::default(),
            });
            desktop
                .listener
                .set(listen(Rc::downgrade(&desktop)) as isize);
            exact_painted::desktop::install(desktop.clone());
            desktop
        }

        /// The window hot keys are registered to: the listener, or null for
        /// the thread.
        fn listener(&self) -> HWND {
            self.listener.get() as HWND
        }

        /// Hear thread hot keys from the loop's shared message hook, when
        /// there is no listener.
        pub(crate) fn message(&self, message: *const std::ffi::c_void) {
            let message = unsafe { &*(message as *const MSG) };
            if message.message == WM_HOTKEY && message.hwnd.is_null() {
                self.pressed(message.wParam as i32);
            }
        }

        /// The window whose taskbar button attention flashes.
        pub(crate) fn set_window(&self, hwnd: isize) {
            self.hwnd.set(hwnd);
        }

        /// What wakes the event loop once a press is heard.
        pub(crate) fn set_wake(&self, wake: impl Fn() + 'static) {
            *self.wake.borrow_mut() = Some(Box::new(wake));
        }

        fn pressed(&self, atom: i32) {
            let chords = self.chords.borrow();
            let Some(chord) = chords.iter().find(|c| c.atom == atom) else {
                return;
            };
            for r in &chord.readers {
                let shortcut = exact_painted::package::json!({ "id": r.id, "keys": chord.keys });
                let args = exact_painted::package::json!([r.id, shortcut]).to_string();
                let HotkeyEvent {
                    extension,
                    event,
                    registration,
                } = r.raises;
                match registration {
                    Some(n) => exact_painted::desktop::activate_for(n, extension, event, args),
                    None => exact_painted::desktop::activate(extension, event, args),
                }
            }
            drop(chords);
            if let Some(wake) = &*self.wake.borrow() {
                wake();
            }
        }

        fn available_chord(&self, keys: &str) -> Result<(u32, u32), Refusal> {
            let chord = super::chord(keys)?;
            if chord != (0, super::PRINT_SCREEN) {
                return Ok(chord);
            }
            let (snipping, build) = print_screen_reading();
            super::available_chord(chord, snipping, build)
        }

        /// Registers `keys` under `atom`, or says why not.
        fn register(&self, keys: &str, atom: i32, repeat: bool) -> Result<(), Refusal> {
            let (modifiers, key) = self.available_chord(keys)?;
            let modifiers = modifiers | if repeat { 0 } else { MOD_NOREPEAT };
            let ok = unsafe { RegisterHotKey(self.listener(), atom, modifiers, key) };
            if ok != 0 {
                return Ok(());
            }
            Err(match unsafe { GetLastError() } {
                ERROR_HOTKEY_ALREADY_REGISTERED => "in-use",
                _ => "reserved",
            })
        }

        fn read_string(&self, key: &str) -> Option<String> {
            let (key, name) = (wide(key), wide(&self.name));
            let mut buffer = [0u16; 2048];
            let mut size = (buffer.len() * 2) as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buffer.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            (status == 0)
                .then(|| String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1)]))
        }

        /// Register `chord` again when its readers' repeat changed. If the
        /// new registration fails, the old one is made again.
        fn follow_repeat(&self, chord: &mut Chord) -> Result<(), Refusal> {
            let repeat = chord.readers.iter().any(|r| r.repeat);
            if repeat == chord.repeats {
                return Ok(());
            }
            unsafe { UnregisterHotKey(self.listener(), chord.atom) };
            match self.register(&chord.keys, chord.atom, repeat) {
                Ok(()) => {
                    chord.repeats = repeat;
                    Ok(())
                }
                Err(reason) => {
                    let _ = self.register(&chord.keys, chord.atom, chord.repeats);
                    Err(reason)
                }
            }
        }

        /// Whether Settings › Apps › Startup turned the value off: the
        /// first byte of its `StartupApproved` record is odd.
        fn turned_off(&self) -> bool {
            let (key, name) = (wide(APPROVED), wide(&self.name));
            let mut record = [0u8; 12];
            let mut size = record.len() as u32;
            let status = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    RRF_RT_REG_BINARY,
                    std::ptr::null_mut(),
                    record.as_mut_ptr().cast(),
                    &mut size,
                )
            };
            status == 0 && size > 0 && record[0] & 1 == 1
        }
    }

    impl Services for Desktop {
        fn register_hotkey(
            &self,
            session: &str,
            id: &str,
            keys: &str,
            repeat: bool,
            raises: HotkeyEvent,
        ) -> Result<(), Refusal> {
            let reader = Reader {
                session: session.into(),
                id: id.into(),
                repeat,
                raises,
            };
            let mut chords = self.chords.borrow_mut();
            if let Some(chord) = chords.iter_mut().find(|c| c.keys == keys) {
                if let Err(reason) = self.available_chord(keys) {
                    // The system took the chord after it was registered: this
                    // reader asking again no longer holds it, and the last
                    // reader's leaving gives the registration back.
                    drop(chords);
                    self.unregister_hotkey(session, id, keys);
                    return Err(reason);
                }
                // A reader asking again takes its new repeat.
                let at = chord
                    .readers
                    .iter()
                    .position(|r| r.session == session && r.id == id);
                let was = match at {
                    Some(i) => Some(std::mem::replace(&mut chord.readers[i], reader)),
                    None => {
                        chord.readers.push(reader);
                        None
                    }
                };
                if let Err(reason) = self.follow_repeat(chord) {
                    match at.zip(was) {
                        Some((i, was)) => chord.readers[i] = was,
                        None => drop(chord.readers.pop()),
                    }
                    return Err(reason);
                }
                return Ok(());
            }
            let atom = self.next.get();
            self.register(keys, atom, repeat)?;
            self.next.set(atom + 1);
            chords.push(Chord {
                keys: keys.into(),
                atom,
                readers: vec![reader],
                repeats: repeat,
            });
            Ok(())
        }

        fn unregister_hotkey(&self, session: &str, id: &str, keys: &str) {
            let mut chords = self.chords.borrow_mut();
            for chord in chords.iter_mut().filter(|c| c.keys == keys) {
                chord
                    .readers
                    .retain(|r| !(r.session == session && r.id == id));
                if chord.readers.is_empty() {
                    unsafe { UnregisterHotKey(self.listener(), chord.atom) };
                } else {
                    // On a failure the chord keeps the registration it had,
                    // which still serves every reader left.
                    let _ = self.follow_repeat(chord);
                }
            }
            chords.retain(|c| !c.readers.is_empty());
        }

        fn check_hotkey(&self, keys: &str) -> Result<(), Refusal> {
            if self.chords.borrow().iter().any(|c| c.keys == keys) {
                self.available_chord(keys)?;
                return Ok(());
            }
            // An atom of its own, given back at once.
            let atom = 0xBFFF;
            self.register(keys, atom, false)?;
            unsafe { UnregisterHotKey(self.listener(), atom) };
            Ok(())
        }

        fn start_global_pointer(
            &self,
            session: &str,
            on_edge: Box<dyn Fn(exact_painted::desktop::PointerEdge) + Send + Sync>,
        ) -> bool {
            self.pointer.borrow_mut().start(session, on_edge)
        }

        fn stop_global_pointer(&self, session: &str) {
            self.pointer.borrow_mut().stop(session);
        }

        fn attention(&self, critical: bool, count: Option<u32>) -> Result<(), String> {
            let hwnd = self.hwnd.get() as HWND;
            if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) } == 0 {
                return Err("the window is hidden, so it has no taskbar button to flash".into());
            }
            if unsafe { GetForegroundWindow() } == hwnd {
                return Err("the window is in front".into());
            }
            let (until_front, count) = super::flash(critical, count);
            let info = FLASHWINFO {
                cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_TRAY | if until_front { FLASHW_TIMERNOFG } else { 0 },
                uCount: count,
                dwTimeout: 0,
            };
            unsafe { FlashWindowEx(&info) };
            Ok(())
        }

        fn login(&self) -> Login {
            match self.read_string(RUN) {
                None => Login {
                    state: "disabled",
                    hidden: false,
                },
                Some(value) => Login {
                    state: if self.turned_off() {
                        "requires-approval"
                    } else {
                        "enabled"
                    },
                    hidden: value.ends_with(" --login hidden"),
                },
            }
        }

        fn set_login(&self, register: Option<bool>) -> Result<Login, String> {
            let (key, name) = (wide(RUN), wide(&self.name));
            let status = match register {
                Some(hidden) => {
                    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                    let value = wide(&super::run_value(&exe.to_string_lossy(), hidden));
                    unsafe {
                        RegSetKeyValueW(
                            HKEY_CURRENT_USER,
                            key.as_ptr(),
                            name.as_ptr(),
                            REG_SZ,
                            value.as_ptr().cast(),
                            (value.len() * 2) as u32,
                        )
                    }
                }
                None => match unsafe {
                    RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr())
                } {
                    // ERROR_FILE_NOT_FOUND: there was none to remove.
                    2 => 0,
                    status => status,
                },
            };
            if status != 0 {
                return Err(format!(
                    "the Run value could not be written (error {status})"
                ));
            }
            Ok(self.login())
        }

        fn watch_reserved(&self, session: &str, changed: Box<dyn Fn() + Send>) {
            let mut watchers = self.watchers.lock().unwrap_or_else(|e| e.into_inner());
            watchers.retain(|(s, _)| s != session);
            watchers.push((session.into(), changed));
            if !self.watching.replace(true) {
                // Read before the caller registers, so a change from here on
                // is measured against what that registration saw.
                let (snipping, build) = print_screen_reading();
                let print_screen = super::PrintScreen::new(snipping, build);
                let watchers = self.watchers.clone();
                let _ = std::thread::Builder::new()
                    .name("print-screen-watch".into())
                    .spawn(move || watch_keyboard(watchers, print_screen));
            }
        }

        fn unwatch_reserved(&self, session: &str) {
            let mut watchers = self.watchers.lock().unwrap_or_else(|e| e.into_inner());
            watchers.retain(|(s, _)| s != session);
        }

        fn login_launch(&self) -> Option<bool> {
            self.launch
        }

        fn open_login_settings(&self) -> Result<(), String> {
            crate::url::open(self.hwnd.get(), "ms-settings:startupapps")
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::{Duration, Instant};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            MapVirtualKeyW, SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
            MAPVK_VK_TO_VSC, VK_CONTROL, VK_F9, VK_MENU, VK_SHIFT,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, PeekMessageW, TranslateMessage, PM_REMOVE,
        };

        /// Dispatch this thread's messages until `done` or `limit`, as a modal
        /// loop does (`IFileDialog::Show`, `TrackPopupMenuEx`, a window's move
        /// or size loop): with no event loop's message hook, so a message for
        /// no window goes nowhere. The `WM_HOTKEY`s it dispatched.
        fn modal_loop(done: impl Fn() -> bool, limit: Duration) -> u32 {
            let end = Instant::now() + limit;
            let mut hot_keys = 0;
            while !done() && Instant::now() < end {
                let mut message: MSG = unsafe { std::mem::zeroed() };
                while unsafe { PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) }
                    != 0
                {
                    hot_keys += u32::from(message.message == WM_HOTKEY);
                    unsafe {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            hot_keys
        }

        /// A desktop whose presses this counts.
        fn counted() -> (Rc<Desktop>, Rc<Cell<u32>>) {
            let desktop = Desktop::install("exact-hot-key-test");
            let heard = Rc::new(Cell::new(0));
            let count = heard.clone();
            desktop.set_wake(move || count.set(count.get() + 1));
            (desktop, heard)
        }

        fn key(vk: u16, up: bool) -> INPUT {
            let mut input: INPUT = unsafe { std::mem::zeroed() };
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki = KEYBDINPUT {
                wVk: vk,
                wScan: unsafe { MapVirtualKeyW(vk.into(), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            };
            input
        }

        /// A real press of a registered chord while the app's file dialog,
        /// edit menu or move loop runs reaches the chord's reader.
        #[test]
        #[ignore = "requires the interactive Windows desktop"]
        fn a_hot_key_pressed_during_a_modal_loop_reaches_its_reader() {
            let (desktop, heard) = counted();
            let keys = "Control+Alt+Shift+F9";
            let raises = HotkeyEvent {
                extension: "test",
                event: "press",
                registration: None,
            };
            desktop
                .register_hotkey("test", "chord", keys, false, raises)
                .expect("Control+Alt+Shift+F9 is free");
            let chord = [VK_CONTROL, VK_MENU, VK_SHIFT, VK_F9];
            let mut inputs: Vec<INPUT> = chord.iter().map(|&vk| key(vk, false)).collect();
            inputs.extend(chord.iter().rev().map(|&vk| key(vk, true)));
            let size = std::mem::size_of::<INPUT>() as i32;
            let sent = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), size) };
            assert_eq!(
                sent as usize,
                inputs.len(),
                "{}",
                std::io::Error::last_os_error()
            );
            let posted = modal_loop(|| heard.get() > 0, Duration::from_secs(2));
            let atom = desktop.chords.borrow()[0].atom;
            desktop.unregister_hotkey("test", "chord", keys);
            assert_eq!(posted, 1, "Windows posted the press once");
            assert_eq!(heard.get(), 1, "the press was lost in the modal loop");
            // Registered to the listener, the atom is free once it leaves.
            let (modifiers, key) = super::super::chord(keys).unwrap();
            let listener = desktop.listener();
            assert_ne!(unsafe { RegisterHotKey(listener, atom, modifiers, key) }, 0);
            unsafe { UnregisterHotKey(listener, atom) };
        }

        /// A `WM_HOTKEY` posted to the listener, as Windows posts a chord
        /// registered to it, reaches its reader through a modal loop's
        /// dispatch. `RegisterHotKey` needs an interactive window station
        /// (error 1459 over SSH), so the chord is recorded as
        /// `register_hotkey` records it.
        #[test]
        fn a_hot_key_is_the_listeners_and_a_modal_loop_raises_it() {
            use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;
            let (desktop, heard) = counted();
            let listener = desktop.listener();
            assert!(!listener.is_null());
            let reader = Reader {
                session: "test".into(),
                id: "chord".into(),
                repeat: false,
                raises: HotkeyEvent {
                    extension: "test",
                    event: "press",
                    registration: None,
                },
            };
            desktop.chords.borrow_mut().push(Chord {
                keys: "Control+Alt+Shift+F10".into(),
                atom: 1,
                readers: vec![reader],
                repeats: false,
            });
            // As Windows posts a registered chord's press.
            unsafe { PostMessageW(listener, WM_HOTKEY, 1, 0) };
            modal_loop(|| heard.get() > 0, Duration::from_secs(1));
            assert_eq!(heard.get(), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{available_chord, chord, flash, login_launch, run_value, PrintScreen};

    #[test]
    fn an_authors_count_is_the_flashes_even_for_a_critical_request() {
        assert_eq!(flash(false, None), (false, 3));
        assert_eq!(flash(true, None), (true, 0));
        assert_eq!(flash(false, Some(1)), (false, 1));
        assert_eq!(flash(false, Some(7)), (false, 7));
        assert_eq!(flash(true, Some(7)), (false, 7));
    }

    #[test]
    fn a_chord_is_its_modifier_bits_and_virtual_key() {
        assert_eq!(chord("Meta+Shift+2"), Ok((8 | 4, 0x32)));
        assert_eq!(chord("Control+Alt+k"), Ok((2 | 1, 0x4B)));
        for side in ["MetaRight", "AltRight"] {
            assert_eq!(chord(side), Err("unsupported"));
        }
        assert_eq!(chord("ControlRight"), Err("invalid"));
        assert_eq!(chord("F12"), Ok((0, 0x7B)));
        assert_eq!(chord("Control+ArrowUp"), Ok((2, 0x26)));
        assert_eq!(chord("Shift+Shift"), Err("not-allowed"));
        assert_eq!(chord("Hyper+K"), Err("invalid"));
        assert_eq!(chord("Control+Semicolon"), Err("invalid"));
        assert_eq!(chord("Control+;"), Ok((2, 0xBA)));
        assert_eq!(chord("Meta+,"), Ok((8, 0xBC)));
        assert_eq!(chord("Control+Alt+/"), Ok((2 | 1, 0xBF)));
        assert_eq!(chord("Control+\\"), Ok((2, 0xDC)));
        assert_eq!(chord("Control+'"), Ok((2, 0xDE)));
        assert_eq!(chord("Control+~"), Err("invalid"));
        assert_eq!(chord("PrintScreen"), Ok((0, 0x2C)));
        assert_eq!(chord("Control+PrintScreen"), Ok((2, 0x2C)));
    }

    #[test]
    fn print_screen_is_reserved_unless_snipping_is_known_free() {
        let alone = chord("PrintScreen").unwrap();
        for (build, missing_free) in [
            (Some(19045), true),
            (Some(21999), true),
            (Some(22000), false),
            (Some(26300), false),
            (None, false),
        ] {
            for (reading, free) in [
                (Ok(Some(0)), true),
                (Ok(Some(1)), false),
                (Ok(Some(2)), false),
                (Ok(Some(u32::MAX)), false),
                (Ok(None), missing_free),
                (Err(5), false),    // ERROR_ACCESS_DENIED
                (Err(1630), false), // ERROR_UNSUPPORTED_TYPE
                (Err(13), false),   // ERROR_INVALID_DATA
            ] {
                assert_eq!(
                    available_chord(alone, reading, build),
                    if free { Ok(alone) } else { Err("reserved") },
                    "reading {reading:?}, build {build:?}"
                );
                for keys in [
                    "Control+PrintScreen",
                    "Alt+PrintScreen",
                    "Shift+PrintScreen",
                    "Meta+PrintScreen",
                    "F12",
                    "Control+K",
                ] {
                    let chord = chord(keys).unwrap();
                    assert_eq!(available_chord(chord, reading, build), Ok(chord));
                }
            }
        }
    }

    /// #503: a change under the keyboard's key asks readers again only when
    /// it takes bare Print Screen or gives it back.
    #[test]
    fn readers_are_asked_again_only_when_print_screen_flips() {
        let mut print_screen = PrintScreen::new(Ok(Some(1)), None);
        for (snipping, build, flipped) in [
            (Ok(Some(1)), None, false), // another value of the key changed
            (Ok(Some(0)), None, true),  // Snipping Tool's setting turned off
            (Ok(Some(0)), None, false),
            (Ok(None), Some(19045), false), // deleted where missing is free
            (Ok(None), Some(26100), true),  // deleted where missing is reserved
            (Err(5), None, false),
            (Ok(Some(0)), None, true),
            (Err(13), None, true),
        ] {
            assert_eq!(
                print_screen.flipped(snipping, build),
                flipped,
                "{snipping:?} {build:?}"
            );
        }
    }

    #[test]
    fn the_run_value_carries_the_login_launch() {
        let value = run_value(r"C:\Apps\Excord.exe", true);
        assert_eq!(value, r#""C:\Apps\Excord.exe" --login hidden"#);
        let args: Vec<String> = value.split(' ').map(str::to_owned).collect();
        assert_eq!(login_launch(&args), Some(true));
        assert_eq!(login_launch(&["x".into(), "--login".into()]), Some(false));
        assert_eq!(login_launch(&["x".into()]), None);
    }
}
