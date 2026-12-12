//! The host services LLP 1133.025's desktop modules use (D11 item 2): the
//! process's one hot-key handler, the taskbar button and the launch. Each
//! platform object is one per process, so the host keeps it and a package
//! reaches it through its [`Context`](crate::package::Context), keyed by the
//! calling session.
//!
//! A host that has these installs its [`Services`] before the loop starts
//! (the Windows host, `host/windows/src/desktop.rs`); this Linux host binds
//! none (LLP 1133.025 D14), so [`services`] is `None` and the packages
//! answer `NotSupportedError`.
//!
//! A hot key's press is an activation the host raises (D11 item 3): the
//! host's callback calls [`activate`], and the presenter's next turn raises
//! the registration's event with a person's origin on the runner, which a
//! package's own `emit` never gets.
//!
//! The displays and the pointer (LLP 1178 D6) are a service of their own,
//! [`Displays`], which a host installs with [`install_displays`]: the
//! Linux host binds it ([`FullScreen`]) though it binds none of the rest,
//! and the Windows host installs its monitors' (`host/windows/src/displays.rs`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Cursor preferences exported by GTK desktops through the settings portal.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CursorSettings {
    /// Whether a focused insertion caret blinks.
    pub blink: bool,
    /// Length of the full blink cycle.
    pub cycle: std::time::Duration,
    /// Time since the last interaction before the caret stays visible.
    pub timeout: std::time::Duration,
}

#[cfg(target_os = "linux")]
impl Default for CursorSettings {
    fn default() -> Self {
        Self {
            blink: true,
            cycle: std::time::Duration::from_millis(1200),
            timeout: std::time::Duration::from_secs(10),
        }
    }
}

/// Preferences a Wayland window follows for its lifetime.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct WindowSettings {
    /// System dark or light preference. An unset preference uses the host default.
    pub dark: Option<bool>,
    /// Desktop insertion caret preferences.
    pub cursor: CursorSettings,
    /// The desktop's animations are off (GNOME's `enable-animations`).
    pub reduced_motion: bool,
}

/// Keeps the settings subscription alive until the window closes.
#[cfg(target_os = "linux")]
pub struct SettingsWatch<T> {
    /// The initial preferences available before first paint.
    pub initial: T,
    pub(crate) socket: std::os::unix::net::UnixStream,
}

#[cfg(target_os = "linux")]
impl<T> Drop for SettingsWatch<T> {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}

/// A subscription to the XDG colour scheme.
#[cfg(target_os = "linux")]
pub type Appearance = SettingsWatch<Option<bool>>;

/// The bound on each wait a window makes at startup for the settings portal: its connection's, then its first
/// reading's.
#[cfg(target_os = "linux")]
const SETTINGS_STARTUP: std::time::Duration = std::time::Duration::from_millis(30);

/// Report the initial dark or light preference and subsequent portal changes.
/// A value of `None` restores the host default.
#[cfg(target_os = "linux")]
pub fn watch_appearance(changed: impl Fn(Option<bool>) + Send + 'static) -> Option<Appearance> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
    crate::portal::watch_settings(&address, SETTINGS_STARTUP, |s| s.dark, changed)
}

/// Report the colour scheme and cursor preferences together on the window's subscription.
#[cfg(target_os = "linux")]
pub fn watch_window_settings(
    changed: impl Fn(WindowSettings) + Send + 'static,
) -> Option<SettingsWatch<WindowSettings>> {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok()?;
    crate::portal::watch_settings(&address, SETTINGS_STARTUP, |s| s, changed)
}

/// Why a chord is not registered, in `@exact/global-shortcuts`' words.
pub type Refusal = &'static str;

/// The login item as the platform keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Login {
    /// `enabled`, `disabled`, `requires-approval` or `unknown`.
    pub state: &'static str,
    /// Whether the registration asked for a launch with no window.
    pub hidden: bool,
}

/// What a hot key's press raises.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotkeyEvent {
    /// The package whose event it is.
    pub extension: &'static str,
    /// Its event's name.
    pub event: &'static str,
    /// The registration whose read installed the chord, where that read
    /// named one (LLP 1133.002 D14): the press runs under its cause.
    pub registration: Option<u64>,
}

/// An outside pointer button edge observed for `globalPointer` (LLP 1133.025 D3a),
/// in LLP 1178 D2 screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEdge {
    /// `true` for press (`globalpointerdown`), `false` for release (`globalpointerup`).
    pub down: bool,
    /// Horizontal position in LLP 1178 D2 CSS screen coordinates.
    pub screen_x: f64,
    /// Vertical position in LLP 1178 D2 CSS screen coordinates.
    pub screen_y: f64,
    /// UI Events `MouseEvent.button` (`0` primary, `1` auxiliary/middle, `2` secondary, `3`/`4` X1/X2).
    pub button: i32,
    /// Whether Alt / Option was held during the edge.
    pub alt_key: bool,
    /// Whether Control was held during the edge.
    pub ctrl_key: bool,
    /// Whether Meta / Command / Windows key was held during the edge.
    pub meta_key: bool,
    /// Whether Shift was held during the edge.
    pub shift_key: bool,
    /// Monotonic timestamp in milliseconds.
    pub time_stamp: f64,
}

/// What a desktop host keeps for every session of the process. Called on
/// the loop's thread.
pub trait Services {
    /// Register `keys` (an `aria-keyshortcuts` chord) for `session`'s `id`;
    /// a press raises `raises` with `[id, {id, keys}]`. With `repeat`, a
    /// held chord raises a press per keyboard repeat.
    fn register_hotkey(
        &self,
        session: &str,
        id: &str,
        keys: &str,
        repeat: bool,
        raises: HotkeyEvent,
    ) -> Result<(), Refusal>;
    /// `session` no longer reads `keys` for `id`.
    fn unregister_hotkey(&self, session: &str, id: &str, keys: &str);
    /// Whether `keys` could be registered now, keeping nothing.
    fn check_hotkey(&self, keys: &str) -> Result<(), Refusal>;
    /// Start listen-only observation of outside pointer button presses and
    /// releases for `session` (`globalPointer`, LLP 1133.025 D3a). Returns
    /// `true` if the OS observer is active; `on_edge` may be called from a
    /// background thread. Replacing `session`'s observer keeps one active hook.
    fn start_global_pointer(
        &self,
        session: &str,
        on_edge: Box<dyn Fn(PointerEdge) + Send + Sync>,
    ) -> bool {
        let _ = (session, on_edge);
        false
    }
    /// Stop outside pointer button observation for `session`.
    fn stop_global_pointer(&self, session: &str) {
        let _ = session;
    }
    /// Ask for the person's attention on the app's taskbar button or tile:
    /// `count` flashes when the author names a number, which takes the
    /// place of a critical request's flashing; `Err` says why nothing was
    /// asked.
    fn attention(&self, critical: bool, count: Option<u32>) -> Result<(), String>;
    /// The login item's registration as it stands.
    fn login(&self) -> Login;
    /// Register the login item (`Some(hidden)`) or remove it (`None`).
    fn set_login(&self, register: Option<bool>) -> Result<Login, String>;
    /// Open the system's settings for the login item.
    fn open_login_settings(&self) -> Result<(), String>;
    /// This launch was the login item's: `Some(hidden)`, read before the
    /// session booted.
    fn login_launch(&self) -> Option<bool>;
    /// Call `changed`, from any thread, when the system takes or gives back
    /// a chord it can reserve (Windows: bare Print Screen, as Snipping
    /// Tool's setting changes), until `session` is unwatched.
    fn watch_reserved(&self, session: &str, changed: Box<dyn Fn() + Send>) {
        let _ = (session, changed);
    }
    /// Stop calling `session`'s [`Services::watch_reserved`] callback.
    fn unwatch_reserved(&self, session: &str) {
        let _ = session;
    }
}

/// One display (LLP 1178 D1), by the Window Management API's fields: its
/// rectangle and work area in CSS pixels of the space whose origin is the
/// primary display's top left, y downward.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// `left`, `top`, `width`, `height`.
    pub rect: [f64; 4],
    /// `availLeft`, `availTop`, `availWidth`, `availHeight`: the display
    /// less the system's bars.
    pub avail: [f64; 4],
    /// `devicePixelRatio`.
    pub scale: f64,
    /// `isPrimary`.
    pub primary: bool,
    /// `isInternal`: built into the device (a laptop's panel).
    pub internal: bool,
    /// `label`, the name the system gives the display.
    pub label: String,
    /// Where the display lies in the session's viewport, in its CSS pixels
    /// (`x`, `y`, `width`, `height`; D2's `clientRect`), measured through
    /// the window's physical origin and scale; `None` with no window.
    pub client: Option<[f64; 4]>,
}

impl Screen {
    /// The package answer, with viewport geometry only on a send.
    pub fn json(&self, client: bool) -> serde_json::Value {
        use serde_json::{json, Value};
        let [left, top, width, height] = self.rect;
        let [avail_left, avail_top, avail_width, avail_height] = self.avail;
        let mut out = json!({
            "left": left, "top": top, "width": width, "height": height,
            "availLeft": avail_left, "availTop": avail_top,
            "availWidth": avail_width, "availHeight": avail_height,
            "devicePixelRatio": self.scale, "isPrimary": self.primary,
            "isInternal": self.internal, "label": self.label,
        });
        if client {
            out["clientRect"] = self.client.map(|[x, y, width, height]| {
                json!({"x": x, "y": y, "width": width, "height": height})
            }).unwrap_or(Value::Null);
        }
        out
    }
}

/// The displays, in the specification's order (by `left`, then `top`), and
/// the index of `currentScreen`: the one holding most of the session's
/// window, else the primary.
#[derive(Clone, Debug, PartialEq)]
pub struct Screens {
    /// Every display.
    pub screens: Vec<Screen>,
    /// `currentScreen`'s index in `screens`.
    pub current: usize,
}

/// Where the pointer is (LLP 1178 D2), with the displays as they were read
/// for it, so its `screen` and that screen's `clientRect` agree.
#[derive(Clone, Debug, PartialEq)]
pub struct Pointer {
    /// `screenX`, `screenY`, in [`Screen::rect`]'s space.
    pub at: [f64; 2],
    /// `clientX`, `clientY`, in the viewport's CSS pixels; `None` with no
    /// window.
    pub client: Option<[f64; 2]>,
    /// The displays, and the index of the one holding the pointer.
    pub screens: Screens,
    /// The index in `screens.screens` of the display holding the pointer.
    pub on: usize,
}

/// The session window's outer frame in [`Screen::rect`]'s CSS-pixel space
/// (`screenX`, `screenY`, `outerWidth`, `outerHeight`, LLP 1178 D1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowBounds {
    /// Outer frame left edge in display-list CSS pixels.
    pub screen_x: f64,
    /// Outer frame top edge in display-list CSS pixels.
    pub screen_y: f64,
    /// Outer frame width in display-list CSS pixels, title bar and borders included.
    pub outer_width: f64,
    /// Outer frame height in display-list CSS pixels, title bar and borders included.
    pub outer_height: f64,
}

/// Why [`Displays::window_bounds`] could not return the session window's outer frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBoundsError {
    /// The host supports window bounds, but no session window exists now.
    InvalidState(&'static str),
    /// The host or display server (for example Wayland) cannot report global window bounds.
    NotSupported(&'static str),
}

/// What a host knows of the displays and the pointer (LLP 1178 D6), which
/// `@exact/window-management` reads. Called on the loop's thread.
pub trait Displays {
    /// The displays now.
    fn screens(&self) -> Screens;
    /// The pointer now, or `None` where the host has none to report.
    fn pointer(&self) -> Option<Pointer>;
    /// The session window's outer frame in [`Screen::rect`]'s CSS-pixel space.
    fn window_bounds(&self) -> Result<WindowBounds, WindowBoundsError> {
        Err(WindowBoundsError::NotSupported(
            "this host cannot read window bounds",
        ))
    }
    /// Call `changed`, from any thread, when the displays or
    /// `currentScreen` change, until `session` is unwatched.
    fn watch_displays(&self, session: &str, changed: Box<dyn Fn() + Send>);
    /// Stop calling `session`'s [`Displays::watch_displays`] callback.
    fn unwatch_displays(&self, session: &str);
}

/// The one display of a host whose session fills it, as the Linux host's
/// KMS connector and its headless buffer do: the display is the viewport at
/// the presenter's scale, its work area all of it, and the pointer the one
/// the presenter draws. The presenter tells it of each change ([`surface`]).
pub struct FullScreen {
    /// The display's name: the connector's (`eDP-1`), or empty headless.
    pub label: String,
    /// Whether the connector is a built-in panel (eDP, LVDS, DSI).
    pub internal: bool,
}

/// The presenter's viewport, scale and pointer, as last told.
#[derive(Clone, Copy, Default, PartialEq)]
struct Surface {
    viewport: (f32, f32),
    scale: f32,
    pointer: Option<(f32, f32)>,
}

impl FullScreen {
    /// A display with no connector: the headless buffer's.
    pub fn headless() -> FullScreen {
        FullScreen {
            label: String::new(),
            internal: false,
        }
    }

    fn screens_of(&self, s: Surface) -> Screens {
        let (w, h) = (f64::from(s.viewport.0), f64::from(s.viewport.1));
        let rect = [0., 0., w, h];
        Screens {
            screens: vec![Screen {
                rect,
                avail: rect,
                scale: f64::from(s.scale),
                primary: true,
                internal: self.internal,
                label: self.label.clone(),
                client: Some(rect),
            }],
            current: 0,
        }
    }
}

impl Displays for FullScreen {
    fn screens(&self) -> Screens {
        self.screens_of(SURFACE.with(Cell::get))
    }

    fn pointer(&self) -> Option<Pointer> {
        let s = SURFACE.with(Cell::get);
        let (x, y) = s.pointer?;
        let at = [f64::from(x), f64::from(y)];
        Some(Pointer {
            at,
            client: Some(at),
            screens: self.screens_of(s),
            on: 0,
        })
    }

    fn window_bounds(&self) -> Result<WindowBounds, WindowBoundsError> {
        let s = SURFACE.with(Cell::get);
        if !s.viewport.0.is_finite()
            || !s.viewport.1.is_finite()
            || s.viewport.0 <= 0.0
            || s.viewport.1 <= 0.0
        {
            return Err(WindowBoundsError::InvalidState(
                "getWindowBounds needs a session window",
            ));
        }
        let origin = if is_headless_displays() {
            HEADLESS_ORIGIN.with(Cell::get)
        } else {
            [0.0, 0.0]
        };
        Ok(WindowBounds {
            screen_x: origin[0],
            screen_y: origin[1],
            outer_width: f64::from(s.viewport.0),
            outer_height: f64::from(s.viewport.1),
        })
    }

    fn watch_displays(&self, session: &str, changed: Box<dyn Fn() + Send>) {
        WATCHERS.with(|w| w.borrow_mut().push((session.to_owned(), changed)));
    }

    fn unwatch_displays(&self, session: &str) {
        WATCHERS.with(|w| w.borrow_mut().retain(|(s, _)| s != session));
    }
}

/// The presenter's viewport, scale and pointer now: [`FullScreen`]'s
/// display. A change of the viewport or the scale is a change of that
/// display, and its watchers are called.
pub(crate) fn surface(viewport: (f32, f32), scale: f32, pointer: Option<(f32, f32)>) {
    let now = Surface {
        viewport,
        scale,
        pointer,
    };
    let was = SURFACE.with(|s| s.replace(now));
    if (was.viewport, was.scale) != (now.viewport, now.scale) && was != Surface::default() {
        WATCHERS.with(|w| w.borrow().iter().for_each(|(_, changed)| changed()));
    }
}

/// The host's display service, from now on, for every session on this thread.
pub fn install_displays(displays: Rc<dyn Displays>) {
    HEADLESS_DISPLAYS.with(|h| h.set(false));
    HEADLESS_ORIGIN.with(|o| o.set([0.0, 0.0]));
    DISPLAYS.with(|d| *d.borrow_mut() = Some(displays));
}

/// Install the painted headless buffer as this thread's one display
/// (LLP 1178 D6), so both `@exact/window-management` and `@exact/screen-capture`
/// read and capture the same buffer.
pub fn install_headless_displays() {
    HEADLESS_ORIGIN.with(|o| o.set([0.0, 0.0]));
    DISPLAYS.with(|d| *d.borrow_mut() = Some(Rc::new(FullScreen::headless())));
    HEADLESS_DISPLAYS.with(|h| h.set(true));
}

/// Whether this thread's display service is the painted headless buffer.
pub fn is_headless_displays() -> bool {
    HEADLESS_DISPLAYS.with(Cell::get)
}

/// Update the virtual outer-frame origin for headless runs after `setBounds`.
pub(crate) fn set_headless_origin(origin: [f64; 2]) {
    HEADLESS_ORIGIN.with(|o| o.set(origin));
}

/// Remove any installed display service and scoped headless capture on this thread.
pub fn clear_displays() {
    HEADLESS_DISPLAYS.with(|h| h.set(false));
    HEADLESS_ORIGIN.with(|o| o.set([0.0, 0.0]));
    DISPLAYS.with(|d| *d.borrow_mut() = None);
    HEADLESS_CAPTURE.with(|c| *c.borrow_mut() = HeadlessCapture::Inactive);
}

/// Opaque top-down RGBA8 pixels cropped immediately from a painted headless frame.
pub struct HeadlessCrop {
    /// Physical crop origin `[x, y]` inside the painted headless frame.
    pub origin: [u32; 2],
    /// Cropped width in physical pixels.
    pub width: u32,
    /// Cropped height in physical pixels.
    pub height: u32,
    /// Tightly cropped opaque RGBA8 bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// Outcome prepared by the presenter for a headless named-screen `captureScreens` call.
pub enum HeadlessCapture {
    /// Not a headless display capture; use the host's physical desktop path.
    Inactive,
    /// The headless display service owns this `screen` call, and validation,
    /// matching, or pixel limits failed before painting.
    NoFrame,
    /// Painting the headless frame failed (`!last_frame_succeeded()`).
    PaintFailed,
    /// Pending capture queue budget is full; skip painting and fail QuotaExceededError.
    QueueFull,
    /// Tightly cropped opaque RGBA8 pixels of the requested region.
    Ready(HeadlessCrop),
}

/// Crop `[x, y, cw, ch]` out of `pixmap` as opaque top-down RGBA8.
pub(crate) fn crop_pixmap_rgba(
    pixmap: &tiny_skia::Pixmap,
    [x, y, cw, ch]: [u32; 4],
) -> HeadlessCrop {
    let (fw, fh) = (pixmap.width() as usize, pixmap.height() as usize);
    let (x, y, cw_u, ch_u) = (x as usize, y as usize, cw as usize, ch as usize);
    assert!(cw_u > 0 && ch_u > 0 && x + cw_u <= fw && y + ch_u <= fh);
    let src = pixmap.data();
    let mut rgba = vec![0u8; cw_u * ch_u * 4];
    for row in 0..ch_u {
        let s = ((y + row) * fw + x) * 4;
        let d = row * cw_u * 4;
        let dst = &mut rgba[d..d + cw_u * 4];
        dst.copy_from_slice(&src[s..s + cw_u * 4]);
        for pixel in dst.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
    }
    HeadlessCrop {
        origin: [x as u32, y as u32],
        width: cw,
        height: ch,
        rgba,
    }
}

/// Scopes a prepared headless capture outcome for the duration of one package dispatch.
pub(crate) struct HeadlessFrame(bool, HeadlessCapture);

impl HeadlessFrame {
    pub(crate) fn none() -> Self {
        Self(false, HeadlessCapture::Inactive)
    }

    pub(crate) fn set(capture: HeadlessCapture) -> Self {
        let prev =
            HEADLESS_CAPTURE.with(|slot| std::mem::replace(&mut *slot.borrow_mut(), capture));
        Self(true, prev)
    }
}

impl Drop for HeadlessFrame {
    fn drop(&mut self) {
        if self.0 {
            let prev = std::mem::replace(&mut self.1, HeadlessCapture::Inactive);
            HEADLESS_CAPTURE.with(|slot| *slot.borrow_mut() = prev);
        }
    }
}

/// Take the prepared headless capture outcome for the active `captureScreens` call.
pub fn take_headless_capture() -> HeadlessCapture {
    HEADLESS_CAPTURE.with(|slot| {
        let mut slot = slot.borrow_mut();
        match *slot {
            HeadlessCapture::Inactive => HeadlessCapture::Inactive,
            _ => std::mem::replace(&mut *slot, HeadlessCapture::NoFrame),
        }
    })
}

/// The host's display service, or `None` where the host keeps none.
pub fn displays() -> Option<Rc<dyn Displays>> {
    DISPLAYS.with(|d| d.borrow().clone())
}

/// A press the host heard, waiting for the presenter's turn.
struct Activation {
    registration: Option<u64>,
    extension: &'static str,
    event: &'static str,
    args: String,
}

/// A watcher of the displays: its session, and what to call.
type Watcher = (String, Box<dyn Fn() + Send>);

const ACTIVATIONS_MAX: usize = 256;

thread_local! {
    static SERVICES: RefCell<Option<Rc<dyn Services>>> = const { RefCell::new(None) };
    static DISPLAYS: RefCell<Option<Rc<dyn Displays>>> = const { RefCell::new(None) };
    static HEADLESS_DISPLAYS: Cell<bool> = const { Cell::new(false) };
    static HEADLESS_ORIGIN: Cell<[f64; 2]> = const { Cell::new([0.0, 0.0]) };
    static HEADLESS_CAPTURE: RefCell<HeadlessCapture> = const { RefCell::new(HeadlessCapture::Inactive) };
    static SURFACE: Cell<Surface> = const { Cell::new(Surface { viewport: (0., 0.), scale: 0., pointer: None }) };
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
    static ACTIVATIONS: RefCell<std::collections::VecDeque<Activation>> = const { RefCell::new(std::collections::VecDeque::new()) };
}

/// The host's services, from now on, for every session on this thread.
pub fn install(services: Rc<dyn Services>) {
    SERVICES.with(|s| *s.borrow_mut() = Some(services));
}

/// The host's services, or `None` where the host keeps none.
pub fn services() -> Option<Rc<dyn Services>> {
    SERVICES.with(|s| s.borrow().clone())
}

/// The host's platform callback heard a person's act for `extension`'s
/// `event`: raised on the next turn with a person's origin. `args` is a
/// JSON array. The host wakes its loop after.
pub fn activate(extension: &'static str, event: &'static str, args: String) {
    enqueue_activation(Activation {
        registration: None,
        extension,
        event,
        args,
    });
}

/// Queue a platform callback with the registration captured when it was installed.
pub fn activate_for(registration: u64, extension: &'static str, event: &'static str, args: String) {
    assert!((1..(1 << 53)).contains(&registration));
    enqueue_activation(Activation {
        registration: Some(registration),
        extension,
        event,
        args,
    });
}

fn enqueue_activation(activation: Activation) {
    ACTIVATIONS.with(|queued| {
        let mut queued = queued.borrow_mut();
        if queued.len() == ACTIVATIONS_MAX {
            queued.pop_front();
        }
        queued.push_back(activation);
    });
}

/// Discard callbacks from a registration the adapter closed.
pub(crate) fn purge_activation(registration: u64) {
    ACTIVATIONS.with(|queued| {
        queued
            .borrow_mut()
            .retain(|a| a.registration != Some(registration))
    });
}

/// The activations heard since the last turn, raised on `runner`, each
/// under the registration that installed its callback where it names one.
pub(crate) fn raise<D: exact_runner::DataSource>(runner: &mut exact_runner::Runner<D>) {
    let heard = ACTIVATIONS.with(|a| std::mem::take(&mut *a.borrow_mut()));
    for a in heard {
        let origin = exact_runner::CallOrigin::App;
        let raised = match a.registration {
            Some(n) => runner.raise_registered_event(n, a.extension, a.event, &a.args, origin),
            None => runner.raise_module_event(a.extension, a.event, &a.args, origin),
        };
        if let Err(e) = raised {
            runner.log(e);
        }
    }
}

#[cfg(test)]
#[path = "desktop_tests.rs"]
mod tests;
