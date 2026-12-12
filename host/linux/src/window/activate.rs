//! Wayland window activation via `xdg_activation_v1` (LLP 1133.025, 2026-12-02).
//!
//! Winit 0.30's `Window::focus_window()` is a no-op on Wayland. Newly created
//! windows take an activation token through `WindowAttributesExtStartupNotify`;
//! already-mapped windows bind `xdg_activation_v1` over winit's foreign Wayland
//! display and issue `activate(token, wl_surface)`. Without a token, we fall
//! back to requesting user attention without claiming the compositor focused it.
//! An app the window starts, such as the browser a link opens in, takes a
//! token the window asks for, so the compositor lets it take focus.

use super::drop::Press;
use smithay_client_toolkit::reexports::{
    client::{
        backend::{Backend, ObjectId},
        globals::{registry_queue_init, GlobalList, GlobalListContents},
        protocol::{
            wl_registry::WlRegistry,
            wl_seat::{self, WlSeat},
            wl_surface::WlSurface,
        },
        Connection, Dispatch, EventQueue, Proxy, QueueHandle,
    },
    protocols::xdg::activation::v1::client::{
        xdg_activation_token_v1::{self, XdgActivationTokenV1},
        xdg_activation_v1::{self, XdgActivationV1},
    },
};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};
use winit::platform::startup_notify::WindowAttributesExtStartupNotify;
use winit::raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle,
};
use winit::window::{ActivationToken, UserAttentionType, Window, WindowAttributes};

/// What the window asks for an app's activation token with: the latest
/// press it heard, and its Wayland window's [`Activation`], held weakly so
/// that no token is asked for once the window is gone. An X11 window
/// ignores activation tokens (LLP 1015 §7), so it has none.
#[derive(Default)]
pub(super) struct Launch {
    activation: RefCell<Weak<Activation>>,
    press: Cell<Option<Press>>,
}

impl Launch {
    pub(super) fn set_activation(&self, activation: &Rc<Activation>) {
        *self.activation.borrow_mut() = Rc::downgrade(activation);
    }

    pub(super) fn pressed(&self, press: Press) {
        self.press.set(Some(press));
    }

    /// A token for the app the window starts next.
    pub(super) fn token(&self) -> Option<String> {
        let activation = self.activation.borrow().upgrade()?;
        activation.bound()?.token(self.press.get())
    }
}

/// Attach a Wayland activation token to a window being created or recreated.
pub(super) fn apply_creation_token(
    attrs: WindowAttributes,
    token: Option<String>,
) -> WindowAttributes {
    match token.filter(|t| !t.is_empty()) {
        Some(token) => attrs.with_activation_token(ActivationToken::from_raw(token)),
        None => attrs,
    }
}

/// Ask the Wayland compositor to raise an already-mapped window.
/// Uses `xdg_activation_v1.activate` when a valid token is present; otherwise
/// falls back to `request_user_attention`.
pub(super) fn activate_existing_window(
    window: &Window,
    activation: Option<&Activation>,
    token: Option<String>,
) {
    if let Some(token) = token.filter(|t| !t.is_empty()) {
        if let Some(bound) = activation.and_then(Activation::bound) {
            bound.activation.activate(token, &bound.surface);
            let _ = bound.connection.flush();
            return;
        }
    }
    window.request_user_attention(Some(UserAttentionType::Informational));
    window.focus_window();
}

/// A Wayland window's `xdg_activation_v1`, bound on its first use, which
/// raises the window and asks tokens for the apps it starts. The compositor
/// keeps a registry until the client disconnects (a registry has no
/// destructor request), so a window binds one, not one per use. The window's
/// view owns it, and `App::exiting` drops the view before the event loop
/// disconnects the display.
pub(super) struct Activation {
    window: Rc<Window>,
    /// None once binding failed: the window is not Wayland's, or the
    /// compositor has no `xdg_activation_v1`.
    bound: OnceCell<Option<Bound>>,
}

impl Activation {
    pub(super) fn new(window: Rc<Window>) -> Self {
        Self {
            window,
            bound: OnceCell::new(),
        }
    }

    fn bound(&self) -> Option<&Bound> {
        self.bound.get_or_init(|| Bound::new(&self.window)).as_ref()
    }
}

/// The objects an [`Activation`] binds on winit's connection, on a queue of
/// this module's own.
struct Bound {
    connection: Connection,
    queue: RefCell<EventQueue<ActivationDispatch>>,
    globals: GlobalList,
    activation: XdgActivationV1,
    surface: WlSurface,
}

/// The highest `wl_seat` version this host binds, as the drag listener does.
const SEAT_VERSION_MAX: u32 = 7;
/// The first `wl_seat` version with `release`.
const SEAT_RELEASE_SINCE: u32 = 5;

impl Bound {
    #[allow(unsafe_code)]
    fn new(window: &Window) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(surface) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // Winit's display outlives this connection: the Activation that
        // holds it goes with the window's view, which `App::exiting` drops
        // before the event loop ends.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let surface_id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()) }
                .ok()?;
        let connection = Connection::from_backend(backend);
        let surface = WlSurface::from_id(&connection, surface_id).ok()?;
        let (globals, queue) = registry_queue_init::<ActivationDispatch>(&connection).ok()?;
        match globals.bind::<XdgActivationV1, _, _>(&queue.handle(), 1..=1, ()) {
            Ok(activation) => Some(Self {
                connection,
                queue: RefCell::new(queue),
                globals,
                activation,
                surface,
            }),
            Err(_) => {
                release_registry(&connection, &globals);
                None
            }
        }
    }

    /// Ask the compositor for a token for the window's surface and `press`,
    /// as GTK's Wayland launch context asks for one
    /// (`gdk_wayland_app_launch_context_get_startup_notify_id`), since
    /// `xdg_activation_v1` lets a compositor refuse a token that names no
    /// recent input event. Mutter, KWin and wlroots send the token as the
    /// request is committed, so one roundtrip finds it; without one, the app
    /// starts without a token, as it does on a compositor without
    /// `xdg_activation_v1`.
    fn token(&self, press: Option<Press>) -> Option<String> {
        let mut queue = self.queue.borrow_mut();
        let mut answer = ActivationDispatch::default();
        // The registry's events since the last request, so a seat added
        // since then is in the list.
        queue.dispatch_pending(&mut answer).ok()?;
        let handle = queue.handle();
        let request = self.activation.get_activation_token(&handle, ());
        // The press's seat is bound for this request alone and released
        // after it; a seat too old to be released names no press.
        let seat = press.and_then(|press| {
            let version = self.globals.contents().with_list(|list| {
                list.iter()
                    .find(|g| g.name == press.seat && g.interface == WlSeat::interface().name)
                    .map(|g| g.version)
            })?;
            (version >= SEAT_RELEASE_SINCE).then_some(())?;
            let seat = self.globals.registry().bind::<WlSeat, _, _>(
                press.seat,
                version.min(SEAT_VERSION_MAX),
                &handle,
                (),
            );
            request.set_serial(press.serial, &seat);
            Some(seat)
        });
        request.set_surface(&self.surface);
        request.commit();
        let answered = queue.roundtrip(&mut answer);
        request.destroy();
        if let Some(seat) = seat {
            seat.release();
        }
        let _ = self.connection.flush();
        answered.ok()?;
        answer.token.filter(|token| !token.is_empty())
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        self.activation.destroy();
        release_registry(&self.connection, &self.globals);
    }
}

/// Destroy the registry's proxy, since a registry has no destructor
/// request, so the queue it was made on is destroyed with nothing attached.
fn release_registry(connection: &Connection, globals: &GlobalList) {
    let _ = connection
        .backend()
        .destroy_object(&globals.registry().id());
    let _ = connection.flush();
}

/// The token a request was given, once the compositor gives it.
#[derive(Default)]
struct ActivationDispatch {
    token: Option<String>,
}

impl Dispatch<WlRegistry, GlobalListContents> for ActivationDispatch {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationV1, ()> for ActivationDispatch {
    fn event(
        _: &mut Self,
        _: &XdgActivationV1,
        _: xdg_activation_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<XdgActivationTokenV1, ()> for ActivationDispatch {
    fn event(
        state: &mut Self,
        _: &XdgActivationTokenV1,
        event: xdg_activation_token_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_activation_token_v1::Event::Done { token } = event {
            state.token = Some(token);
        }
    }
}

/// A seat bound only to name a press's seat in a token request.
impl Dispatch<WlSeat, ()> for ActivationDispatch {
    fn event(
        _: &mut Self,
        _: &WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
