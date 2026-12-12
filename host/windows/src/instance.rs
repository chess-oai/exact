//! One instance per app (LLP 1133.025 D6): a later launch hands its command
//! line to the running one and ends, as a Mac app is one process. Starting
//! the app from Start, its taskbar button, a shortcut or a jump-list task
//! then shows the window it already has, hidden or not, and a location on
//! that command line opens there.
//!
//! The running instance holds a mutex named for the app in the session's
//! namespace (`Local\`), and a message-only window of the same name. A later
//! launch that finds the mutex taken finds the window, lets its process take
//! the foreground ([AllowSetForegroundWindow](https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-allowsetforegroundwindow):
//! the launch the person just made has the right to give), sends its
//! arguments by `WM_COPYDATA`, and ends. While the mutex is held, no launch
//! runs a second session on the app's storage: one the running app does not
//! answer in time ends with a message, and one that finds the mutex gone
//! (the first has just ended) becomes the instance.
//! ([Using Mutex Objects](https://learn.microsoft.com/windows/win32/sync/using-mutex-objects),
//! [WM_COPYDATA](https://learn.microsoft.com/windows/win32/dataxchg/wm-copydata)).

/// The name both objects take for the app: its id (`app.json`'s `id`, which
/// the build records in `compat.json`), else its display name. A backslash
/// is the namespace's separator, so none is kept.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn key(compat: &str, name: &str) -> String {
    let id = exact_painted::compat_json(compat)
        .ok()
        .and_then(|c| c["inputs"]["app"].as_str().map(str::to_owned))
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| name.to_owned());
    format!("Exact.{}", id.replace('\\', "_"))
}

/// A launch's arguments as one message: UTF-16, each ended by a NUL.
#[cfg_attr(not(windows), allow(dead_code))]
fn encode(args: &[String]) -> Vec<u16> {
    args.iter()
        .flat_map(|a| a.encode_utf16().chain(Some(0)))
        .collect()
}

/// The inverse of [`encode`].
#[cfg_attr(not(windows), allow(dead_code))]
fn decode(data: &[u16]) -> Vec<String> {
    let data = data.strip_suffix(&[0]).unwrap_or(data);
    if data.is_empty() {
        return Vec::new();
    }
    data.split(|c| *c == 0)
        .map(String::from_utf16_lossy)
        .collect()
}

/// Where a launch stands, tried once.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Attempt {
    /// No instance holds the mutex: this launch took it.
    Free,
    /// The running instance took this launch's arguments.
    Answered,
    /// An instance holds the mutex and has not answered.
    Taken,
}

/// What a launch is, once settled.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Settled {
    /// The app's one instance.
    First,
    /// The running instance has this launch's arguments.
    Handed,
    /// An instance holds the mutex and did not answer by the deadline: this
    /// launch ends rather than run a second session beside it.
    Busy,
}

/// How long a launch waits between tries.
#[cfg_attr(not(windows), allow(dead_code))]
const PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

/// Try until the launch is the instance, has been handed over, or `patience`
/// has passed with the mutex still held. `elapsed` is the monotonic time since
/// the first try; each try is given the time left, which bounds how long it
/// may block, and `pause` waits the time it is given between tries.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn settle(
    mut attempt: impl FnMut(std::time::Duration) -> Attempt,
    patience: std::time::Duration,
    mut elapsed: impl FnMut() -> std::time::Duration,
    mut pause: impl FnMut(std::time::Duration),
) -> Settled {
    loop {
        match attempt(patience.saturating_sub(elapsed())) {
            Attempt::Free => return Settled::First,
            Attempt::Answered => return Settled::Handed,
            Attempt::Taken => {}
        }
        let left = patience.saturating_sub(elapsed());
        if left.is_zero() {
            return Settled::Busy;
        }
        pause(left.min(PAUSE));
    }
}

/// A command-line document or the launch's first location, in argument order.
#[derive(Debug, PartialEq)]
pub(crate) enum Activation {
    Document(String),
    Location(String),
}

fn local_file(path: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let Some(Component::Prefix(prefix)) = path.components().next() else {
            return false;
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) {
            return false;
        }
    }
    path.is_absolute() && path.is_file()
}

/// A relative file belongs to the process that was launched, whose working
/// directory may differ from the running window's. Rooted app routes and
/// URLs retain their spelling.
#[cfg(windows)]
pub(crate) fn arguments() -> Vec<String> {
    let mut args: Vec<_> = std::env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    for arg in args.iter_mut().skip(1) {
        let path = std::path::Path::new(arg);
        if arg.starts_with(['-', '/']) || path.has_root() {
            continue;
        }
        let Ok(absolute) = std::path::absolute(path) else {
            continue;
        };
        if local_file(&absolute) {
            *arg = absolute.to_string_lossy().into_owned();
        }
    }
    args
}

/// What the running app does with a later launch.
#[derive(Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Handed {
    /// The login item's launch, while the app already runs: nothing new.
    Nothing,
    /// A plain launch: the window shown and brought forward, as the Dock's
    /// reopen does on the Mac.
    Show,
    /// The window takes each document and the first route or link.
    Open(Vec<Activation>),
}

/// What a later launch with `args` (its own path first) asks of the app.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn handed(args: &[String]) -> Handed {
    let args = args.get(1..).unwrap_or_default();
    if crate::desktop::login_launch(args).is_some() {
        return Handed::Nothing;
    }
    let mut opened_location = false;
    let mut activations = Vec::new();
    for arg in args.iter().filter(|arg| !arg.starts_with('-')) {
        if local_file(std::path::Path::new(arg)) {
            activations.push(Activation::Document(arg.clone()));
        } else if !opened_location {
            activations.push(Activation::Location(arg.clone()));
            opened_location = true;
        }
    }
    if activations.is_empty() {
        Handed::Show
    } else {
        Handed::Open(activations)
    }
}

#[cfg(windows)]
pub(crate) use imp::{claim, Claim, Instance};

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::{cell::RefCell, rc::Rc, time::Duration};
    use windows_sys::Win32::{
        Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND},
        System::{DataExchange::COPYDATASTRUCT, Threading::CreateMutexW},
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                AllowSetForegroundWindow, CreateWindowExW, DestroyWindow, FindWindowExW,
                GetWindowThreadProcessId, SendMessageTimeoutW, HWND_MESSAGE, SMTO_ABORTIFHUNG,
                WM_COPYDATA, WM_NCDESTROY,
            },
        },
    };

    /// Marks a launch's arguments among `WM_COPYDATA`s: "EXAR".
    const ARGUMENTS: usize = 0x4558_4152;
    /// How long a later launch waits for the first to answer: while the
    /// first is still starting, its window may not exist yet.
    const PATIENCE: Duration = Duration::from_secs(5);

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }

    /// What this launch is.
    pub(crate) enum Claim {
        /// The app's one instance.
        First(Instance),
        /// The running instance has this launch's arguments: end.
        Handed,
        /// The running instance did not answer: end, saying so.
        Busy,
        /// The objects could not be made, so no instance can hold them:
        /// this launch runs on its own.
        Alone,
    }

    #[derive(Default)]
    struct State {
        handed: RefCell<Vec<Vec<String>>>,
        wake: RefCell<Option<Box<dyn Fn()>>>,
    }

    /// The running instance's mutex and window, held for the process's life.
    pub(crate) struct Instance {
        mutex: HANDLE,
        window: HWND,
        state: Rc<State>,
    }

    impl Instance {
        /// What wakes the event loop once a later launch is heard.
        pub(crate) fn set_wake(&self, wake: impl Fn() + 'static) {
            *self.state.wake.borrow_mut() = Some(Box::new(wake));
        }

        /// The later launches' arguments heard since the last call.
        pub(crate) fn take(&self) -> Vec<Vec<String>> {
            std::mem::take(&mut *self.state.handed.borrow_mut())
        }
    }

    impl Drop for Instance {
        fn drop(&mut self) {
            unsafe {
                DestroyWindow(self.window);
                CloseHandle(self.mutex);
            }
        }
    }

    /// Settle whether this launch, with `args`, is the app's instance under `key`.
    pub(crate) fn claim(key: &str, args: &[String]) -> Claim {
        let name = wide(key);
        let mutex_name = wide(&format!("Local\\{key}"));
        let message = super::encode(args);
        let mut mutex = std::ptr::null_mut();
        let mut failed = false;
        let started = std::time::Instant::now();
        let settled = super::settle(
            |left| {
                let held = unsafe { CreateMutexW(std::ptr::null(), 0, mutex_name.as_ptr()) };
                if held.is_null() {
                    failed = true;
                    return super::Attempt::Free;
                }
                if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
                    mutex = held;
                    return super::Attempt::Free;
                }
                unsafe { CloseHandle(held) };
                match hand_over(&name, &message, left) {
                    true => super::Attempt::Answered,
                    false => super::Attempt::Taken,
                }
            },
            PATIENCE,
            || started.elapsed(),
            std::thread::sleep,
        );
        match settled {
            _ if failed => {
                let error = std::io::Error::last_os_error();
                eprintln!("exact-windows: one instance: {error}");
                Claim::Alone
            }
            super::Settled::Handed => Claim::Handed,
            super::Settled::Busy => Claim::Busy,
            super::Settled::First => listen(mutex, &name),
        }
    }

    /// The first instance's message-only window, which later launches find.
    fn listen(mutex: HANDLE, name: &[u16]) -> Claim {
        let class = wide("Static");
        let window = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                name.as_ptr(),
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
        let state = Rc::new(State::default());
        let data = Rc::into_raw(state.clone());
        // The window holds this reference until WM_NCDESTROY; it is used only
        // on this thread, whose event loop dispatches the window's messages.
        if window.is_null()
            || unsafe { SetWindowSubclass(window, Some(receive), 0, data as usize) } == 0
        {
            let error = std::io::Error::last_os_error();
            unsafe {
                drop(Rc::from_raw(data));
                if !window.is_null() {
                    DestroyWindow(window);
                }
            }
            // The mutex stays held, never closed: a later launch waits for
            // this one, which runs without hearing it, and ends rather than
            // start a second session.
            let _ = mutex;
            eprintln!("exact-windows: one instance: {error}");
            return Claim::Alone;
        }
        Claim::First(Instance {
            mutex,
            window,
            state,
        })
    }

    /// Hand `message` to the running instance's window, if it is there and
    /// answers within `patience` (a millisecond at least).
    fn hand_over(name: &[u16], message: &[u16], patience: Duration) -> bool {
        let class = wide("Static");
        let data = COPYDATASTRUCT {
            dwData: ARGUMENTS,
            cbData: (message.len() * 2) as u32,
            lpData: message.as_ptr() as *mut _,
        };
        let window = unsafe {
            FindWindowExW(
                HWND_MESSAGE,
                std::ptr::null_mut(),
                class.as_ptr(),
                name.as_ptr(),
            )
        };
        if window.is_null() {
            return false;
        }
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut process);
            AllowSetForegroundWindow(process);
        }
        let mut answer = 0;
        let sent = unsafe {
            SendMessageTimeoutW(
                window,
                WM_COPYDATA,
                0,
                &data as *const COPYDATASTRUCT as isize,
                SMTO_ABORTIFHUNG,
                patience.as_millis().clamp(1, u32::MAX as u128) as u32,
                &mut answer,
            )
        };
        sent != 0 && answer == 1
    }

    unsafe extern "system" fn receive(
        window: HWND,
        message: u32,
        wparam: usize,
        lparam: isize,
        subclass: usize,
        data: usize,
    ) -> isize {
        unsafe {
            let state = &*(data as *const State);
            match message {
                WM_COPYDATA => {
                    let copied = &*(lparam as *const COPYDATASTRUCT);
                    if copied.dwData != ARGUMENTS || copied.lpData.is_null() {
                        return 0;
                    }
                    let words = std::slice::from_raw_parts(
                        copied.lpData as *const u16,
                        copied.cbData as usize / 2,
                    );
                    state.handed.borrow_mut().push(super::decode(words));
                    if let Some(wake) = &*state.wake.borrow() {
                        wake();
                    }
                    return 1;
                }
                WM_NCDESTROY => {
                    RemoveWindowSubclass(window, Some(receive), subclass);
                    drop(Rc::from_raw(data as *const State));
                }
                _ => {}
            }
            DefSubclassProc(window, message, wparam, lparam)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Duration};

    /// A launch that finds the mutex held never becomes a second session:
    /// it is handed over, or ends once its patience runs out; one that finds
    /// it gone (the first has just ended) becomes the instance.
    #[test]
    fn a_launch_that_finds_the_app_running_never_runs_beside_it() {
        let patience = Duration::from_secs(5);
        let clock = Cell::new(Duration::ZERO);
        let (elapsed, pause) = (|| clock.get(), |d: Duration| clock.set(clock.get() + d));
        let mut tries = 0;
        let never = |_: Duration| {
            tries += 1;
            Attempt::Taken
        };
        assert_eq!(settle(never, patience, elapsed, pause), Settled::Busy);
        assert_eq!(tries, 101, "it tried for its whole patience");
        assert_eq!(clock.get(), patience);
        clock.set(Duration::ZERO);
        let mut answers = [Attempt::Taken, Attempt::Taken, Attempt::Answered].into_iter();
        let answered = |_: Duration| answers.next().unwrap();
        assert_eq!(settle(answered, patience, elapsed, pause), Settled::Handed);
        let mut ends = [Attempt::Taken, Attempt::Free].into_iter();
        let ended = |_: Duration| ends.next().unwrap();
        assert_eq!(settle(ended, patience, elapsed, pause), Settled::First);
        assert_eq!(
            settle(|_: Duration| Attempt::Free, patience, elapsed, pause),
            Settled::First
        );
    }

    /// A try that blocks spends the launch's patience: it is given only the
    /// time left, and the launch ends once none is.
    #[test]
    fn a_slow_try_spends_the_patience_it_was_given() {
        let patience = Duration::from_secs(5);
        let clock = Cell::new(Duration::ZERO);
        let (elapsed, pause) = (|| clock.get(), |d: Duration| clock.set(clock.get() + d));
        let mut given = Vec::new();
        let unanswered = |left: Duration| {
            given.push(left);
            clock.set(clock.get() + left);
            Attempt::Taken
        };
        assert_eq!(settle(unanswered, patience, elapsed, pause), Settled::Busy);
        assert_eq!(given, [patience]);
        assert_eq!(clock.get(), patience);
        clock.set(Duration::ZERO);
        let mut given = Vec::new();
        let slow = |left: Duration| {
            given.push(left);
            clock.set(clock.get() + left.min(Duration::from_secs(2)));
            Attempt::Taken
        };
        assert_eq!(settle(slow, patience, elapsed, pause), Settled::Busy);
        assert_eq!(
            given,
            [5000, 2950, 900].map(Duration::from_millis),
            "each try is given what is left after the tries and pauses before it"
        );
        assert_eq!(clock.get(), patience);
    }

    #[test]
    fn the_key_is_the_apps_id_else_its_name() {
        let compat = r#"{"id":"0f","inputs":{"app":"com.exact.shelf"}}"#;
        assert_eq!(key(compat, "Shelf"), "Exact.com.exact.shelf");
        assert_eq!(key(r#"{"inputs":{"app":""}}"#, "Shelf"), "Exact.Shelf");
        assert_eq!(key("not json", r"A\B"), "Exact.A_B");
    }

    #[test]
    fn a_launch_round_trips_through_its_message() {
        for args in [
            vec![],
            vec![r"C:\Apps\Shelf.exe".to_owned()],
            vec![
                r"C:\Apps\Shelf.exe".to_owned(),
                "/add".into(),
                "café 🪟".into(),
            ],
            vec!["x".to_owned(), String::new(), "y".into()],
        ] {
            assert_eq!(decode(&encode(&args)), args);
        }
    }

    #[test]
    fn a_launch_opens_every_file_in_order_and_only_the_first_location() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let a = root.join("Cargo.toml").to_str().unwrap().to_owned();
        let b = root.join("src/instance.rs").to_str().unwrap().to_owned();
        let args = ["app", &a, "--flag", "/add", &b, "/other", &a].map(str::to_owned);
        assert_eq!(
            handed(&args),
            Handed::Open(vec![
                Activation::Document(a.clone()),
                Activation::Location("/add".into()),
                Activation::Document(b),
                Activation::Document(a),
            ])
        );
    }

    #[test]
    fn a_later_launch_shows_the_window_opens_its_location_or_does_nothing_at_login() {
        let args = |rest: &[&str]| {
            std::iter::once(r"C:\Apps\Shelf.exe")
                .chain(rest.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(handed(&args(&[])), Handed::Show);
        assert_eq!(
            handed(&args(&["/add"])),
            Handed::Open(vec![Activation::Location("/add".into())])
        );
        assert_eq!(
            handed(&args(&["shelf://book/7"])),
            Handed::Open(vec![Activation::Location("shelf://book/7".into())])
        );
        assert_eq!(handed(&args(&["--login"])), Handed::Nothing);
        assert_eq!(handed(&args(&["--login", "hidden"])), Handed::Nothing);
        assert_eq!(handed(&[]), Handed::Show);
    }
}
