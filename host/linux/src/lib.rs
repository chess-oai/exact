//! The Linux host.
//!
//! @ref LLP 1015 (Linux host v1)
//!
//! The painted host (`exact-painted`) lays the kernel tree out and paints
//! it; this crate shows it in a Wayland or X11 window, through DRM/KMS with
//! evdev input, or into a buffer with no display at all, which is how
//! the host is tested: the agent API (LLP 1012) over stdio, a screenshot, a
//! smoke run — on a fleet Linux box with no GPU, or on macOS in the
//! seconds-loop.
//!
//! - `window` — Wayland or X11 presentation over softbuffer.
//! - [`display`] — KMS dumb buffers and the loop that presents into them.
//! - [`input`] — evdev: keyboards, pointers, touch and gamepads.
//! - [`vnc`] — the screen over RFB, with a client's pointer and keys as input.
//! - [`run`] and its kin — the entry: the environment, headless or display.

#![deny(unsafe_code)]
#![deny(missing_docs)]

#[cfg(all(
    feature = "attach",
    any(target_os = "linux", all(test, unix, not(target_os = "android")))
))]
mod attach;
#[cfg(target_os = "linux")]
pub mod display;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "display/flip.rs"]
mod display_flip;
#[cfg(target_os = "linux")]
mod drag_copy;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/drop_received.rs"]
mod drop_received;
#[cfg(any(target_os = "linux", all(test, unix, not(target_os = "android"))))]
#[path = "display/event_loop.rs"]
mod event_loop;
#[cfg(target_os = "linux")]
pub mod input;
#[cfg(all(test, not(target_os = "linux")))]
#[path = "input/event.rs"]
mod input;
mod rotation;
#[cfg(target_os = "linux")]
pub mod vnc;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "vnc/auth.rs"]
mod vnc_auth;
#[cfg(target_os = "linux")]
mod window;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/bounds.rs"]
mod window_bounds;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/fullscreen.rs"]
mod window_fullscreen;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/pointing.rs"]
mod window_pointing;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/spec.rs"]
mod window_spec;
#[cfg(all(test, unix, not(any(target_os = "linux", target_os = "android"))))]
#[path = "window/tray_wire.rs"]
mod window_tray_wire;

use exact_painted::app::{print_baked_receipt, row_reuse_from_env, Config};
use exact_painted::content_region::ContentRegionRegistration;
use exact_runner::DataSource;
use std::time::Instant;

/// Run a Contract app without application data, sharing its compiled host,
/// with the services its bake selected.
pub fn run_empty(baked: &[u8], compat: &str, services: Services) -> i32 {
    run::<()>(baked, compat, services)
}

/// Run the app: the process's exit code. `compat` is the binary's
/// `compat.json` (LLP 1030 D3a), which the `delivery` resource answers from,
/// and `services` carries the capabilities its bake selected.
pub fn run<D: DataSource + Default>(baked: &[u8], compat: &str, services: Services) -> i32 {
    run_composed::<D>(baked, compat, Composed::default(), services)
}

pub use exact_painted::{app::Services, Composed};

/// [`run`] with the app's hatches (LLP 1075.003.000.001 §5): `H` is the one
/// type its `modules/linux` names, and `words` the hatch words `app.json`
/// gives this platform. The host constructs `H` after the first frame is
/// presented, or after it is painted offscreen for a hidden `keepRunning`
/// desktop window (LLP 1133.025 D6).
pub fn run_with_hatches<D: DataSource + Default, H: exact_painted::Hatches>(
    baked: &[u8],
    compat: &str,
    words: &'static [&'static str],
    services: Services,
) -> i32 {
    let hatches = Some(exact_painted::hatches::install::<H>(words));
    run_composed::<D>(
        baked,
        compat,
        Composed {
            hatches,
            ..Default::default()
        },
        services,
    )
}

/// [`run`] with what the app's build composed: its hatches, if it has
/// any, its packages' Linux implementations (`exact_painted::package`), and
/// the services its bake selected.
pub fn run_composed<D: DataSource + Default>(
    baked: &[u8],
    compat: &str,
    composed: Composed,
    services: Services,
) -> i32 {
    run_composed_with::<D>(baked, compat, None, composed, services)
}

/// Launch an explicitly registered consumer using the ordinary environment,
/// receipt and store preflight, with the services its bake selected.
pub fn run_with_content_region<D: DataSource + Default>(
    baked: &[u8],
    compat: &str,
    region: ContentRegionRegistration,
    services: Services,
) -> i32 {
    run_composed_with::<D>(baked, compat, Some(region), Composed::default(), services)
}

fn run_composed_with<D: DataSource + Default>(
    baked: &[u8],
    compat: &str,
    region: Option<ContentRegionRegistration>,
    composed: Composed,
    services: Services,
) -> i32 {
    #[cfg(target_os = "linux")]
    if let Some(code) = drag_copy_helper() {
        return code;
    }
    if print_baked_receipt(compat) {
        return 0;
    }
    if let Err(why) = exact_runner::delivery::refuse_analysis(compat) {
        eprintln!("exact: {why}");
        return 1;
    }
    if exact_runner::Delivery::default().with_compat(compat).store != '0' {
        eprintln!(
            "exact: the baked store level requires the delivery adapter; regenerate the app entry"
        );
        return 1;
    }
    let started = Instant::now();
    let mut config = Config::from_bake::<true>(baked, compat, services);
    config.read_linux_launch();
    config.content_region = region;
    config.hatches = composed.hatches;
    config.packages = composed.packages;
    run_config::<D>(&mut config, started)
}

/// Copy a dragged `app:/` file, when this executable was started as the
/// drag's copy helper (LLP 1094.000 D13): the exit code. Each entry asks
/// first, before it reads its configuration or opens its updates.
#[cfg(target_os = "linux")]
pub fn drag_copy_helper() -> Option<i32> {
    drag_copy::helper()
}

/// Run a configured app, optionally composed with a delivery adapter.
pub fn run_config<D: DataSource + Default>(config: &mut Config, started: Instant) -> i32 {
    if let Err(why) = exact_runner::delivery::refuse_analysis(&config.compat) {
        eprintln!("exact: {why}");
        return 1;
    }
    row_reuse_from_env(false);
    exact_painted::app::show_neutral_look();
    #[cfg(target_os = "linux")]
    if !config.headless() {
        if let Some(backend) =
            window_backend(config.vnc.is_none(), std::env::var_os("EXACT_DRM"), |key| {
                std::env::var_os(key)
            })
        {
            return window::run::<D>(config, started, backend);
        }
    }
    let rotation = match rotation::requested() {
        Ok(value) => value,
        Err(error) => {
            eprintln!("exact: {error}");
            return 1;
        }
    };
    if config.headless() {
        config.output_rotation = rotation.unwrap_or_default();
        config
            .preferences
            .get_or_insert_with(Default::default)
            .orientation = Some(exact_runner::ScreenOrientation::rotated(
            config.size.1 >= config.size.0,
            (config.output_rotation.degrees() / 90) as u8,
        ));
        let [w, h] = config.output_rotation.size([config.size.0, config.size.1]);
        config.size = (w, h);
        // @ref LLP 1178 D6 — the one display is the headless buffer.
        exact_painted::desktop::install_headless_displays();
        return exact_painted::app::run_headless::<D>(config, started, None);
    }
    #[cfg(target_os = "linux")]
    {
        display::run::<D>(config, started)
    }
    #[cfg(not(target_os = "linux"))]
    {
        1
    }
}

#[cfg(any(target_os = "linux", test))]
mod desktop_window {
    use exact_runner::{desktop, uses, viewport_reads, DataSource, Runner};

    /// Which desktop window system the Linux host opens (LLP 1015 §7).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum WindowBackend {
        Wayland,
        X11,
    }

    impl WindowBackend {
        pub(crate) const fn name(self) -> &'static str {
            match self {
                Self::Wayland => "Wayland",
                Self::X11 => "X11",
            }
        }
    }

    /// One-time refusal messages for Wayland-only features on X11 (LLP 1015 §7).
    pub(crate) const X11_REFUSE: [&str; 4] = [
        "exact: window: drops and drag out need a Wayland compositor; this X11 window takes no drops or drags",
        "exact: window: xdg_activation_v1 tokens need a Wayland compositor; this X11 window ignores activation tokens and uses winit focus",
        "exact: window: output rotation angle needs a Wayland compositor; this X11 window reports monitor aspect with zero turns",
        "exact: window: the XEmbed tray is refused on X11; status items use StatusNotifierItem over the session bus where the desktop runs a watcher",
    ];

    /// Tracks emitted X11 refusals so each prints at most once per process (LLP 1015 §7).
    #[derive(Default)]
    pub(crate) struct X11Refused {
        generation: Option<u64>,
        emitted: u8,
    }

    impl X11Refused {
        const DROPS: u8 = 1 << 0;
        const ACTIVATION: u8 = 1 << 1;
        const ROTATION: u8 = 1 << 2;
        const XEMBED: u8 = 1 << 3;

        /// Return newly applicable X11 refusals for `runner`'s plan, activation, or status items.
        pub(crate) fn check<D: DataSource>(
            &mut self,
            runner: &Runner<D>,
            activation_token: bool,
            synced_status: bool,
        ) -> Vec<&'static str> {
            let mut mask = if activation_token {
                Self::ACTIVATION
            } else {
                0
            };
            if synced_status {
                mask |= Self::ACTIVATION | Self::XEMBED;
            }
            if self.generation != Some(runner.generation()) {
                self.generation = Some(runner.generation());
                let plan = runner.plan();
                if uses::uses(plan).has(uses::Capability::DragIn) || uses::can_drag_out(plan) {
                    mask |= Self::DROPS;
                }
                let reads = viewport_reads::Reads::of_code(plan);
                if reads.reads("orientationAngle") || reads.reads("orientationType") {
                    mask |= Self::ROTATION;
                }
                if !desktop::buttons(runner, "status").is_empty() {
                    mask |= Self::ACTIVATION | Self::XEMBED;
                }
            }
            self.take(mask)
        }

        pub(crate) fn activation(&mut self) -> Option<&'static str> {
            self.take(Self::ACTIVATION).into_iter().next()
        }

        fn take(&mut self, mask: u8) -> Vec<&'static str> {
            let fresh = mask & !self.emitted;
            self.emitted |= fresh;
            X11_REFUSE
                .into_iter()
                .enumerate()
                .filter_map(|(i, line)| (fresh & (1 << i) != 0).then_some(line))
                .collect()
        }
    }

    /// Replace embedded NULs before passing a title to winit's X11 backend,
    /// whose `CString::new` aborts on `\0`.
    pub(crate) fn x11_title(backend: WindowBackend, title: &str) -> std::borrow::Cow<'_, str> {
        if backend == WindowBackend::X11 && title.contains('\0') {
            std::borrow::Cow::Owned(title.replace('\0', "\u{FFFD}"))
        } else {
            std::borrow::Cow::Borrowed(title)
        }
    }

    /// Parse context-switch counts from Linux `/proc/self/task/<tid>/status` raw bytes
    /// so a non-UTF-8 truncated `Name:` (15-byte `TASK_COMM_LEN`) never discards the counters.
    pub(crate) fn parse_ctxt_switches(status: &[u8]) -> Option<u64> {
        let mut total = 0u64;
        let mut found = false;
        for line in status.split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if let Some(rest) = line
                .strip_prefix(b"voluntary_ctxt_switches:")
                .or_else(|| line.strip_prefix(b"nonvoluntary_ctxt_switches:"))
            {
                let value = std::str::from_utf8(rest.trim_ascii())
                    .ok()?
                    .parse::<u64>()
                    .ok()?;
                total = total.saturating_add(value);
                found = true;
            }
        }
        found.then_some(total)
    }

    /// Validate X11 window logical sizes against the display's scale factors before calling
    /// winit's `create_window`, whose X11 path unwraps `u16::try_from` on physical dimensions.
    /// An unconstrained `min_size` axis is `0.0` (from `WindowSpec::min_size`).
    pub(crate) fn validate_x11_window_size(
        size: (f32, f32),
        min_size: Option<(f32, f32)>,
        scales: &[f64],
    ) -> Result<(), String> {
        if !size.0.is_finite() || !size.1.is_finite() || size.0 <= 0.0 || size.1 <= 0.0 {
            return Err(format!(
                "X11 window size {}x{} must be finite and positive (1..={} physical pixels)",
                size.0,
                size.1,
                u16::MAX
            ));
        }
        if let Some((mw, mh)) = min_size {
            if !mw.is_finite() || !mh.is_finite() || mw < 0.0 || mh < 0.0 {
                return Err(format!(
                    "X11 minimum window size {mw}x{mh} must be finite and non-negative (0..={} physical pixels)",
                    u16::MAX
                ));
            }
        }
        let default_scale = [1.0f64];
        let scales = if scales.is_empty() {
            &default_scale[..]
        } else {
            scales
        };
        let to_phys = |v: f32, scale: f64, allow_zero: bool| -> Option<u32> {
            if allow_zero && v == 0.0 {
                return Some(0);
            }
            let scaled = (f64::from(v) * scale).round();
            let lo = if allow_zero { 0.0 } else { 1.0 };
            if !scaled.is_finite() || scaled < lo || scaled > f64::from(u16::MAX) {
                None
            } else {
                Some(scaled as u32)
            }
        };
        for &raw_scale in scales {
            let scale = if raw_scale.is_finite() && raw_scale > 0.0 {
                raw_scale
            } else {
                1.0
            };
            let Some((mut pw, mut ph)) =
                to_phys(size.0, scale, false).zip(to_phys(size.1, scale, false))
            else {
                return Err(format!(
                    "X11 window size {}x{} at scale {scale} exceeds X11's 1..={} physical pixel limit",
                    size.0,
                    size.1,
                    u16::MAX
                ));
            };
            if let Some((mw, mh)) = min_size {
                let Some((pmw, pmh)) = to_phys(mw, scale, true).zip(to_phys(mh, scale, true))
                else {
                    return Err(format!(
                        "X11 minimum window size {mw}x{mh} at scale {scale} exceeds X11's 0..={} physical pixel limit",
                        u16::MAX
                    ));
                };
                pw = pw.max(pmw);
                ph = ph.max(pmh);
            }
            debug_assert!((1..=u32::from(u16::MAX)).contains(&pw));
            debug_assert!((1..=u32::from(u16::MAX)).contains(&ph));
        }
        Ok(())
    }

    /// Silence-based startup timer for X11 startup through first presentation (LLP 1015 §7).
    pub(crate) struct X11InitWatchdog {
        last_tick: std::time::Instant,
        last_progress: std::time::Instant,
        armed_elapsed: std::time::Duration,
        last_counter: Option<u64>,
        silence: std::time::Duration,
        max_total: std::time::Duration,
    }

    impl X11InitWatchdog {
        pub(crate) fn new(
            now: std::time::Instant,
            initial: Option<u64>,
            silence: std::time::Duration,
            max_total: std::time::Duration,
        ) -> Self {
            debug_assert!(!silence.is_zero() && max_total >= silence);
            Self {
                last_tick: now,
                last_progress: now,
                armed_elapsed: std::time::Duration::ZERO,
                last_counter: initial,
                silence,
                max_total,
            }
        }

        /// Advance with a new progress sample while `armed` marks a blocking X11 phase.
        /// Paused intervals (local non-X11 setup) reset the silence timer and spare `max_total`.
        /// Unavailable samples (`None`) do not count as server silence and stay bounded by `max_total`.
        pub(crate) fn timed_out(
            &mut self,
            now: std::time::Instant,
            sample: Option<u64>,
            armed: bool,
        ) -> bool {
            let dt = now.saturating_duration_since(self.last_tick);
            self.last_tick = now;
            if !armed {
                self.last_progress = now;
                self.last_counter = sample;
                return false;
            }
            self.armed_elapsed = self.armed_elapsed.saturating_add(dt);
            if self.armed_elapsed >= self.max_total {
                return true;
            }
            let Some(count) = sample else {
                return false;
            };
            if self.last_counter != Some(count) {
                self.last_counter = Some(count);
                self.last_progress = now;
            }
            now.saturating_duration_since(self.last_progress) >= self.silence
        }
    }

    /// Map a winit X11 initialization panic payload to a user-facing reason.
    pub(crate) fn x11_init_panic_reason(payload: &str) -> &str {
        const REASONS: [(&str, &str); 5] = [
            ("XRandR", "X server lacks required RANDR extension"),
            ("XInput", "X server lacks required XInput2 extension"),
            ("XKB", "X server lacks required XKB extension"),
            ("libxkbcommon-x11", "missing libxkbcommon-x11.so.0"),
            ("libxkbcommon", "missing libxkbcommon.so.0"),
        ];
        REASONS
            .iter()
            .find_map(|&(pat, msg)| payload.contains(pat).then_some(msg))
            .unwrap_or(payload)
    }

    fn x11_display_error(display: Option<&str>, error: &dyn std::fmt::Display) -> String {
        format!(
            "DISPLAY={} could not open X11 ({error}); unset DISPLAY or set EXACT_DRM=<card> to use the console",
            display.unwrap_or("")
        )
    }

    /// Format an X11 `softbuffer::Context`/`Surface` failure without the `exact: window:` prefix
    /// (added by `window::run`), naming the 24-bit root visual requirement when softbuffer rejects
    /// a 16- or 30-bit root visual (LLP 1015 §7).
    pub(crate) fn x11_surface_error(
        display: Option<&str>,
        error: &dyn std::fmt::Display,
    ) -> String {
        let text = error.to_string();
        if text.contains("does not use softbuffer's pixel format") {
            x11_display_error(
                display,
                &format!(
                    "X11 root visual is unsupported by softbuffer 0.4.8 (requires a 24-bit or 32-bit TrueColor root visual; {text})"
                ),
            )
        } else {
            x11_display_error(display, &text)
        }
    }

    /// Format an event-loop failure; on X11, name `DISPLAY` and both ways out (LLP 1015 §7).
    pub(crate) fn event_loop_error(
        backend: WindowBackend,
        display: Option<&str>,
        error: &dyn std::fmt::Display,
    ) -> String {
        match backend {
            WindowBackend::Wayland => format!("exact: window: {error}"),
            WindowBackend::X11 => format!("exact: window: {}", x11_display_error(display, error)),
        }
    }

    /// Select Wayland (`WAYLAND_DISPLAY`/`WAYLAND_SOCKET`), else X11 (`DISPLAY`),
    /// after VNC and `EXACT_DRM`; `XDG_SESSION_TYPE` is not read (LLP 1015 §7).
    pub(crate) fn window_backend(
        no_vnc: bool,
        drm: Option<std::ffi::OsString>,
        var: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Option<WindowBackend> {
        if !no_vnc || drm.is_some_and(|card| !card.is_empty()) {
            return None;
        }
        let has = |key: &str| var(key).is_some_and(|value| !value.is_empty());
        if has("WAYLAND_DISPLAY") || has("WAYLAND_SOCKET") {
            Some(WindowBackend::Wayland)
        } else if has("DISPLAY") {
            Some(WindowBackend::X11)
        } else {
            None
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) use desktop_window::{
    event_loop_error, parse_ctxt_switches, validate_x11_window_size, window_backend,
    x11_init_panic_reason, x11_surface_error, x11_title, WindowBackend, X11InitWatchdog,
    X11Refused,
};

#[cfg(test)]
mod tests {
    use super::desktop_window::{
        event_loop_error, parse_ctxt_switches, validate_x11_window_size, window_backend,
        x11_init_panic_reason, x11_surface_error, x11_title, WindowBackend, X11InitWatchdog,
        X11Refused, X11_REFUSE,
    };
    use exact_runner::{DataError, DataSource, Runner, Value};

    const X11_REFUSE_DROPS: &str = X11_REFUSE[0];
    const X11_REFUSE_ACTIVATION: &str = X11_REFUSE[1];
    const X11_REFUSE_ROTATION: &str = X11_REFUSE[2];
    const X11_REFUSE_XEMBED: &str = X11_REFUSE[3];

    #[test]
    fn an_analysis_core_entry_refuses_before_constructing_app_data() {
        struct MustNotBoot;
        impl Default for MustNotBoot {
            fn default() -> Self {
                panic!("analysis must never construct the app")
            }
        }
        impl DataSource for MustNotBoot {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
        }
        let compat = r#"{"inputs":{"store":{"L":"0"}},"embedded":{"analysis":true,"seq":null}}"#;
        assert_eq!(
            super::run::<MustNotBoot>(b"EXPL", compat, super::Services::default()),
            1
        );
    }

    #[test]
    fn a_core_only_entry_refuses_an_update_capable_compatibility_record() {
        assert_eq!(
            super::run::<()>(
                b"not read",
                r#"{"inputs":{"store":{"L":"A"}}}"#,
                super::Services::default()
            ),
            1
        );
    }

    #[test]
    fn a_desktop_window_selects_wayland_then_x11_and_ignores_xdg_session_type() {
        use std::collections::HashMap;
        use std::ffi::OsString;

        let select = |no_vnc: bool, drm: Option<&str>, vars: &[(&str, &str)]| {
            let vars: HashMap<&str, OsString> = vars
                .iter()
                .map(|(key, value)| (*key, OsString::from(value)))
                .collect();
            window_backend(no_vnc, drm.map(OsString::from), |key| {
                vars.get(key).cloned()
            })
        };

        assert_eq!(
            select(true, None, &[("WAYLAND_DISPLAY", "wayland-0")]),
            Some(WindowBackend::Wayland)
        );
        assert_eq!(
            select(true, None, &[("WAYLAND_SOCKET", "3")]),
            Some(WindowBackend::Wayland)
        );
        // Wayland wins when XWayland also sets DISPLAY.
        assert_eq!(
            select(
                true,
                None,
                &[("WAYLAND_DISPLAY", "wayland-0"), ("DISPLAY", ":0")]
            ),
            Some(WindowBackend::Wayland)
        );
        assert_eq!(
            select(true, None, &[("WAYLAND_SOCKET", "3"), ("DISPLAY", ":0")]),
            Some(WindowBackend::Wayland)
        );
        assert_eq!(
            select(true, None, &[("WAYLAND_DISPLAY", ""), ("DISPLAY", ":0")]),
            Some(WindowBackend::X11)
        );
        assert_eq!(
            select(true, None, &[("DISPLAY", ":0")]),
            Some(WindowBackend::X11)
        );
        assert_eq!(select(true, None, &[]), None);
        assert_eq!(select(true, None, &[("DISPLAY", "")]), None);
        assert_eq!(select(true, None, &[("WAYLAND_DISPLAY", "")]), None);
        assert_eq!(select(true, None, &[("WAYLAND_SOCKET", "")]), None);
        assert_eq!(select(true, None, &[("XDG_SESSION_TYPE", "x11")]), None);
        assert_eq!(select(true, None, &[("XDG_SESSION_TYPE", "wayland")]), None);
        assert_eq!(select(false, None, &[("DISPLAY", ":0")]), None);
        assert_eq!(
            select(true, Some("/dev/dri/card0"), &[("DISPLAY", ":0")]),
            None
        );
        assert_eq!(
            select(true, Some(""), &[("DISPLAY", ":0")]),
            Some(WindowBackend::X11)
        );
        assert_eq!(WindowBackend::Wayland.name(), "Wayland");
        assert_eq!(WindowBackend::X11.name(), "X11");
    }

    #[test]
    fn a_stale_display_names_the_variable_and_both_ways_out() {
        let x11 = event_loop_error(WindowBackend::X11, Some(":99"), &"connection refused");
        assert!(x11.contains("DISPLAY=:99"), "{x11}");
        assert!(x11.contains("connection refused"), "{x11}");
        assert!(x11.contains("unset DISPLAY"), "{x11}");
        assert!(x11.contains("EXACT_DRM=<card>"), "{x11}");

        let wayland = event_loop_error(WindowBackend::Wayland, None, &"compositor gone");
        assert_eq!(wayland, "exact: window: compositor gone");
    }

    #[test]
    fn x11_refuses_wayland_only_features_once_when_the_app_can_use_them() {
        let boot = |source: &str| {
            let plan = contract::compile(source).expect("compile fixture");
            Runner::boot(
                plan,
                (),
                exact_kernel::Kernel::new(Box::new(exact_kernel::MonospaceMeasurer::default())),
                exact_runner::Viewport::sized(80.0, 60.0),
                "/",
            )
            .expect("boot")
        };

        let plain = boot("component App\n  view\n    text \"hi\"\n");
        let mut refused = X11Refused::default();
        assert!(refused.check(&plain, false, false).is_empty());
        assert_eq!(
            refused.check(&plain, true, false),
            vec![X11_REFUSE_ACTIVATION]
        );
        assert_eq!(refused.activation(), None);

        // Explicitly disabled drag sources and springload must not emit a refusal.
        let drag_disabled =
            boot("component App\n  view\n    column draggable=false\n      text \"x\"\n");
        assert!(X11Refused::default()
            .check(&drag_disabled, false, false)
            .is_empty());
        let drag_disabled_with_data = boot(
            "component App\n  view\n    column draggable=false dataTransfer=DataTransfer(text=\"x\")\n      text \"x\"\n",
        );
        assert!(X11Refused::default()
            .check(&drag_disabled_with_data, false, false)
            .is_empty());
        let spring_disabled = boot(
            "component App\n  view\n    link href=\"/a\" springload=false\n      text \"a\"\n",
        );
        assert!(X11Refused::default()
            .check(&spring_disabled, false, false)
            .is_empty());

        let drop_app = boot(
            "component App\n  action took(e: DragEvent)\n    noop = e.text\n  state noop = \"\"\n  view\n    column drop=took\n      text \"drop\"\n",
        );
        let mut refused = X11Refused::default();
        assert_eq!(
            refused.check(&drop_app, false, false),
            vec![X11_REFUSE_DROPS]
        );
        assert!(refused.check(&drop_app, false, false).is_empty());

        let drag_out = boot(
            "component App\n  view\n    column draggable=true dataTransfer=DataTransfer(text=\"x\")\n      text \"drag\"\n",
        );
        assert_eq!(
            X11Refused::default().check(&drag_out, false, false),
            vec![X11_REFUSE_DROPS]
        );

        let drag_dynamic = boot(
            "component App\n  state on = false\n  view\n    column draggable=on dataTransfer=DataTransfer(text=\"x\")\n      text \"drag\"\n",
        );
        assert_eq!(
            X11Refused::default().check(&drag_dynamic, false, false),
            vec![X11_REFUSE_DROPS]
        );

        let angle = boot(
            "shape Vp\n  orientationAngle: number\ncomponent App\n  resource vp = exactViewport() as shape Vp else empty()\n  view\n    text `${vp.orientationAngle}`\n",
        );
        let mut refused = X11Refused::default();
        assert_eq!(
            refused.check(&angle, false, false),
            vec![X11_REFUSE_ROTATION]
        );
        assert!(refused.check(&angle, false, false).is_empty());

        let orientation_type = boot(
            "shape Vp\n  orientationType: string\ncomponent App\n  resource vp = exactViewport() as shape Vp else empty()\n  view\n    text vp.orientationType\n",
        );
        assert_eq!(
            X11Refused::default().check(&orientation_type, false, false),
            vec![X11_REFUSE_ROTATION]
        );

        let status_app = boot(
            "component App\n  action ping\n    count = count + 1\n  state count = 0\n  view\n    button -exact-menu=\"status\" press=ping\n      text \"Status\"\n",
        );
        let mut refused = X11Refused::default();
        assert_eq!(
            refused.check(&status_app, false, false),
            vec![X11_REFUSE_ACTIVATION, X11_REFUSE_XEMBED]
        );
        assert!(refused.check(&status_app, false, false).is_empty());
        assert!(refused.check(&status_app, false, true).is_empty());
    }

    #[test]
    fn x11_refusals_fire_on_visible_plan_reload_and_dynamic_status_items() {
        let compile = |source: &str| contract::compile(source).expect("compile fixture").encode();
        let plain = compile("component App\n  view\n    text \"hi\"\n");
        let with_drop = compile(
            "component App\n  action took(e: DragEvent)\n    noop = e.text\n  state noop = \"\"\n  view\n    column drop=took\n      text \"drop\"\n",
        );
        let with_status = compile(
            "component App\n  action ping\n    count = count + 1\n  state count = 0\n  view\n    button -exact-menu=\"status\" press=ping\n      text \"Status\"\n",
        );
        let (mut presenter, warning) = exact_painted::Presenter::boot_with(
            &plain,
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .expect("boot presenter");
        assert!(warning.is_none(), "unexpected warning: {warning:?}");

        let mut refused = X11Refused::default();
        assert!(refused
            .check(presenter.host().runner(), false, false)
            .is_empty());
        assert!(refused
            .check(presenter.host().runner(), false, false)
            .is_empty());

        let gen0 = presenter.host().runner().generation();
        presenter.reload(&with_drop, ()).expect("reload drop plan");
        assert_ne!(presenter.host().runner().generation(), gen0);
        assert_eq!(
            refused.check(presenter.host().runner(), false, false),
            vec![X11_REFUSE_DROPS]
        );
        assert!(refused
            .check(presenter.host().runner(), false, false)
            .is_empty());

        let gen1 = presenter.host().runner().generation();
        presenter
            .reload(&with_status, ())
            .expect("reload status plan");
        assert_ne!(presenter.host().runner().generation(), gen1);
        assert_eq!(
            refused.check(presenter.host().runner(), false, false),
            vec![X11_REFUSE_ACTIVATION, X11_REFUSE_XEMBED]
        );
        assert!(refused
            .check(presenter.host().runner(), false, true)
            .is_empty());

        // Dynamic status item mounted without a plan reload still emits once.
        let mut later = X11Refused::default();
        let (plain_presenter, _) = exact_painted::Presenter::boot_with(
            &plain,
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .expect("boot plain presenter");
        assert!(later
            .check(plain_presenter.host().runner(), false, false)
            .is_empty());
        assert_eq!(
            later.check(plain_presenter.host().runner(), false, true),
            vec![X11_REFUSE_ACTIVATION, X11_REFUSE_XEMBED]
        );
        assert!(later
            .check(plain_presenter.host().runner(), false, true)
            .is_empty());
    }

    #[test]
    fn x11_init_panic_names_missing_extension_or_library_and_both_ways_out() {
        for (payload, expected) in [
            (
                "failed to request XRandR version: UnsupportedExtension",
                "RANDR",
            ),
            ("X server missing XInput extension", "XInput2"),
            (
                "called `Result::unwrap()` on an `Err` value: XKBNotFound",
                "XKB",
            ),
            (
                "Library libxkbcommon-x11.so could not be loaded.",
                "libxkbcommon-x11.so.0",
            ),
            (
                "Library libxkbcommon.so could not be loaded.",
                "libxkbcommon.so.0",
            ),
            (
                "unexpected x11 setup failure",
                "unexpected x11 setup failure",
            ),
        ] {
            let msg = event_loop_error(
                WindowBackend::X11,
                Some(":95"),
                &x11_init_panic_reason(payload),
            );
            assert!(msg.contains("DISPLAY=:95"), "{msg}");
            assert!(msg.contains(expected), "{msg}");
            assert!(msg.contains("unset DISPLAY"), "{msg}");
            assert!(msg.contains("EXACT_DRM=<card>"), "{msg}");
        }
    }

    #[test]
    fn x11_title_replaces_embedded_nuls_only_on_x11() {
        assert_eq!(x11_title(WindowBackend::X11, "Lights"), "Lights");
        assert_eq!(
            x11_title(WindowBackend::X11, "a\0b\0"),
            "a\u{FFFD}b\u{FFFD}"
        );
        assert_eq!(x11_title(WindowBackend::Wayland, "a\0b"), "a\0b");
    }

    #[test]
    fn x11_surface_error_names_visual_limit_display_and_both_ways_out() {
        let unsupported = x11_surface_error(
            Some(":98"),
            &"Platform error: Some(\"Visual 0x21 does not use softbuffer's pixel format and is unsupported\"): None",
        );
        assert!(unsupported.contains("DISPLAY=:98"), "{unsupported}");
        assert!(
            unsupported.contains("24-bit or 32-bit TrueColor"),
            "{unsupported}"
        );
        assert!(unsupported.contains("Visual 0x21"), "{unsupported}");
        assert!(unsupported.contains("unset DISPLAY"), "{unsupported}");
        assert!(unsupported.contains("EXACT_DRM=<card>"), "{unsupported}");
        assert!(!unsupported.starts_with("exact: window:"), "{unsupported}");

        let other = x11_surface_error(Some(":98"), &"connection closed");
        assert!(other.contains("DISPLAY=:98"), "{other}");
        assert!(other.contains("connection closed"), "{other}");
        assert!(other.contains("unset DISPLAY"), "{other}");
    }

    #[test]
    fn x11_window_size_validates_u16_physical_bounds_and_single_axis_minimums() {
        assert!(validate_x11_window_size((420.0, 860.0), None, &[]).is_ok());
        assert!(validate_x11_window_size((65535.0, 65535.0), Some((1.0, 1.0)), &[1.0]).is_ok());
        // WindowSpec::min_size uses 0.0 for an unconstrained axis (minWidth-only or minHeight-only).
        assert!(validate_x11_window_size((420.0, 860.0), Some((360.0, 0.0)), &[1.0]).is_ok());
        assert!(validate_x11_window_size((420.0, 860.0), Some((0.0, 420.0)), &[1.0]).is_ok());
        assert!(validate_x11_window_size((420.0, 860.0), Some((0.0, 0.0)), &[1.0, 2.0]).is_ok());

        let wide = validate_x11_window_size((65536.0, 100.0), None, &[1.0]).unwrap_err();
        assert!(wide.contains("65536"), "{wide}");
        assert!(wide.contains("65535"), "{wide}");

        let tall = validate_x11_window_size((100.0, 65536.0), None, &[]).unwrap_err();
        assert!(tall.contains("65536"), "{tall}");

        let hidpi = validate_x11_window_size((40000.0, 100.0), None, &[1.0, 2.0]).unwrap_err();
        assert!(hidpi.contains("40000"), "{hidpi}");
        assert!(hidpi.contains("scale 2"), "{hidpi}");

        let min_overflow =
            validate_x11_window_size((420.0, 860.0), Some((70000.0, 0.0)), &[1.0]).unwrap_err();
        assert!(min_overflow.contains("70000"), "{min_overflow}");

        let min_height_overflow =
            validate_x11_window_size((420.0, 860.0), Some((0.0, 40000.0)), &[2.0]).unwrap_err();
        assert!(
            min_height_overflow.contains("40000"),
            "{min_height_overflow}"
        );

        assert!(validate_x11_window_size((420.0, 860.0), Some((-1.0, 0.0)), &[1.0]).is_err());
        assert!(validate_x11_window_size((420.0, 860.0), Some((0.0, f32::NAN)), &[1.0]).is_err());
        assert!(validate_x11_window_size((0.0, 100.0), None, &[1.0]).is_err());
        assert!(validate_x11_window_size((f32::NAN, 100.0), None, &[1.0]).is_err());
        assert!(validate_x11_window_size((f32::INFINITY, 100.0), None, &[1.0]).is_err());
    }

    #[test]
    fn x11_init_watchdog_times_out_on_silence_not_total_progress() {
        use std::time::{Duration, Instant};

        assert_eq!(
            parse_ctxt_switches(
                b"Name:\tlights\nvoluntary_ctxt_switches:\t12\nnonvoluntary_ctxt_switches:\t3\n"
            ),
            Some(15)
        );
        // Truncated 15-byte Linux task name splitting a UTF-8 sequence (14 ASCII + 0xC3) must still parse.
        assert_eq!(
            parse_ctxt_switches(
                b"Name:\t12345678901234\xc3\nvoluntary_ctxt_switches:\t12\nnonvoluntary_ctxt_switches:\t3\n"
            ),
            Some(15)
        );
        assert_eq!(parse_ctxt_switches(b"Name:\tlights\n"), None);

        let start = Instant::now();
        let silence = Duration::from_secs(5);
        let max_total = Duration::from_secs(60);

        // Answering server making progress past 5 s total never times out before max_total.
        let mut slow = X11InitWatchdog::new(start, Some(10), silence, max_total);
        for step in 1..=30u64 {
            let now = start + Duration::from_millis(step * 250);
            assert!(!slow.timed_out(now, Some(10 + step), true), "step {step}");
        }
        // Once it goes silent, it times out after 5 s of silence.
        let last_reply = start + Duration::from_millis(30 * 250);
        assert!(!slow.timed_out(last_reply + Duration::from_millis(4900), Some(40), true));
        assert!(slow.timed_out(last_reply + silence, Some(40), true));

        // Paused non-X11 intervals reset silence and do not spend max_total; re-arming enforces silence.
        let mut paused = X11InitWatchdog::new(start, Some(5), silence, max_total);
        assert!(!paused.timed_out(start + Duration::from_secs(3), Some(5), true));
        assert!(!paused.timed_out(start + Duration::from_secs(12), Some(5), false));
        assert!(!paused.timed_out(start + Duration::from_secs(16), Some(5), true));
        assert!(paused.timed_out(start + Duration::from_secs(17), Some(5), true));

        // Silent server with flat counter times out at 5 s.
        let mut silent = X11InitWatchdog::new(start, Some(7), silence, max_total);
        assert!(!silent.timed_out(start + Duration::from_secs(4), Some(7), true));
        assert!(silent.timed_out(start + silence, Some(7), true));

        // Hard ceiling bounds even a constantly progressing server.
        let mut capped = X11InitWatchdog::new(start, Some(0), silence, max_total);
        assert!(capped.timed_out(start + max_total, Some(999), true));

        // Unavailable /proc samples are not treated as silence; max_total still bounds startup.
        let mut no_proc = X11InitWatchdog::new(start, None, silence, max_total);
        assert!(!no_proc.timed_out(start + silence, None, true));
        assert!(!no_proc.timed_out(start + Duration::from_secs(30), None, true));
        assert!(no_proc.timed_out(start + max_total, None, true));

        // First valid sample after unavailable samples starts silence tracking cleanly.
        let mut recovered = X11InitWatchdog::new(start, None, silence, max_total);
        assert!(!recovered.timed_out(start + Duration::from_secs(10), Some(5), true));
        assert!(!recovered.timed_out(start + Duration::from_secs(14), Some(5), true));
        assert!(recovered.timed_out(start + Duration::from_secs(15), Some(5), true));
    }

    #[test]
    fn run_entry_points_link_fold_accents_from_services() {
        if let Ok(mode) = std::env::var("EXACT_TEST_FOLD_BAKED") {
            let plan = contract::compile("component App\n  view\n    text foldAccents(\"Café\")\n")
                .expect("compile foldAccents fixture")
                .encode();
            let compat = r#"{"inputs":{"platform":"linux","store":{"L":"0"},"linked":["format","fold_accents"]}}"#;
            let (entry, linked) = mode.split_once(':').expect("entry:linked");
            let linked = linked == "linked";
            let services = if linked {
                super::Services::default().with_fold_accents()
            } else {
                super::Services::default()
            };
            let code = match entry {
                "empty" => super::run_empty(&plan, compat, services),
                "composed" => {
                    super::run_composed::<()>(&plan, compat, Default::default(), services)
                }
                _ => panic!("unknown mode {mode}"),
            };
            assert_eq!(code, if linked { 0 } else { 1 });
            return;
        }
        let exe = std::env::current_exe().expect("test executable");
        let spawn = |mode: &str| {
            use std::io::Write;
            use std::process::{Command, Stdio};
            let mut child = Command::new(&exe)
                .args([
                    "--exact",
                    "tests::run_entry_points_link_fold_accents_from_services",
                    "--nocapture",
                ])
                .env("EXACT_TEST_FOLD_BAKED", mode)
                .env("EXACT_AGENT", "1")
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .env_remove("WAYLAND_SOCKET")
                .env_remove("EXACT_VNC")
                .env_remove("EXACT_DRM")
                .env_remove("EXACT_PLAN")
                .env_remove("EXACT_DEV_PLAN")
                .env_remove("EXACT_SMOKE")
                .env_remove("EXACT_SHOT")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("spawn fold test subprocess");
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"{\"op\":\"tree\"}\n")
                .unwrap();
            child
                .wait_with_output()
                .expect("wait for fold test subprocess")
        };

        for entry in ["empty", "composed"] {
            let linked = spawn(&format!("{entry}:linked"));
            let linked_out = String::from_utf8_lossy(&linked.stdout);
            let linked_err = String::from_utf8_lossy(&linked.stderr);
            assert!(
                linked.status.success(),
                "{entry}: stdout={linked_out}\nstderr={linked_err}"
            );
            assert!(
                linked_out.contains("\"Cafe\""),
                "{entry}: stdout={linked_out}"
            );

            let unlinked = spawn(&format!("{entry}:unlinked"));
            let unlinked_out = String::from_utf8_lossy(&unlinked.stdout);
            let unlinked_err = String::from_utf8_lossy(&unlinked.stderr);
            assert!(
                unlinked.status.success(),
                "{entry}: stdout={unlinked_out}\nstderr={unlinked_err}"
            );
            assert!(
                unlinked_err.contains("fold_accents"),
                "{entry}: stderr={unlinked_err}"
            );
        }
    }
}

#[cfg(test)]
mod executor_tests;
