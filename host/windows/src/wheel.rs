//! Mouse notches use Windows preferences; precision deltas already name pixels.
use exact_painted::presenter::Scroller;
use exact_painted::Presenter;
use exact_runner::DataSource;

mod pending;
#[cfg(windows)]
pub(super) use pending::*;

// WinUI ScrollPresenter's line-sized change, in logical pixels.
// https://github.com/microsoft/microsoft-ui-xaml/blob/main/controls/dev/ScrollPresenter/ScrollPresenter.cpp
pub(super) const LINE: f32 = 16.;

pub(super) fn deliver<D: DataSource>(
    p: &mut Presenter<D>,
    run: pending::Run,
    dispatch: impl FnOnce(&mut Presenter<D>, pending::Report),
) {
    let report = run.report;
    // Anchor snap and zoom quiet windows at report arrival while the runner's
    // live clock keeps advancing through authored handlers.
    p.with_wheel_time(report.at_ms, |p| {
        if !run.advanced {
            if let Some(error) = p.advance(report.at_ms) {
                eprintln!("exact-windows: {error}");
            }
        }
        // Match `window_event`: settle work due by where the advance left the
        // clock, including a live callback that finished past `report.at_ms`.
        let now = p.host().now();
        p.person(now, |p| dispatch(p, report));
    });
}

pub(super) fn deadline<D: DataSource>(
    p: &Presenter<D>,
    deferred_native: Option<f64>,
) -> Option<f64> {
    // Input advances to the nominal runner deadline. LLP 1147 D11 gives
    // independent native timers to their callbacks, including early arrivals.
    p.host()
        .runner()
        .timer_due_ms()
        .into_iter()
        .chain(p.advance_due_ms())
        .chain(deferred_native)
        .reduce(f64::min)
}

pub(super) fn service_deadline<D: DataSource>(
    p: &Presenter<D>,
    deferred_native: Option<f64>,
    agent: bool,
) -> Option<f64> {
    // Non-idle service wakes include gamepad rumble stops, delayed motion,
    // image turns and canvas performance timers alongside runner deadlines.
    // Agent drives advance virtual time explicitly rather than on wall time.
    (!agent)
        .then(|| p.non_idle_wake_due_ms())
        .flatten()
        .into_iter()
        .chain(deferred_native)
        .reduce(f64::min)
}

#[cfg(windows)]
pub(super) fn dispatch<D: DataSource>(
    presenter: &mut Presenter<D>,
    at: (f32, f32),
    delta: Delta,
    scale: f64,
) {
    match delta {
        Delta::Pixels(x, y) => {
            let (dx, dy) = pixels((x, y), scale);
            presenter.touchpad_at(at.0, at.1, dx, dy);
        }
        Delta::Lines { .. } | Delta::FineLines { .. } => dispatch_lines(presenter, at, delta),
    }
}

fn dispatch_lines<D: DataSource>(
    presenter: &mut Presenter<D>,
    at: (f32, f32),
    delta: pending::Delta,
) {
    let (x, y, counts, fine) = match delta {
        pending::Delta::Lines { x, y, counts } => (x, y, counts, false),
        pending::Delta::FineLines { x, y, counts } => (x, y, counts, true),
        pending::Delta::Pixels(..) => unreachable!("line delta required"),
    };
    presenter.wheel_sized_at(at.0, at.1, fine, |chain, viewport| {
        notches((-x, -y), counts, chain, viewport)
    });
}

// winit gives `WM_MOUSEWHEEL`'s distance in notches (dividing by `WHEEL_DELTA`).
// When the window is focused, `Pending::classify_lines` pairs physical mouse
// wheels (notched and high-resolution) with winit's `RIM_TYPEMOUSE` raw-input
// wheel events, keeps whole-notch frames inside an active precision-touchpad
// run as `FineLines`, and falls back to `whole_lines` otherwise (e.g. unfocused
// hover-scroll or synthetic `WM_MOUSEWHEEL`).
// https://learn.microsoft.com/windows/win32/inputdev/wm-mousewheel
fn whole_lines(x: f32, y: f32) -> bool {
    x.fract() == 0. && y.fract() == 0.
}

fn pixels((x, y): (f64, f64), scale: f64) -> (f32, f32) {
    ((-x / scale) as f32, (-y / scale) as f32)
}

#[allow(unsafe_code)]
#[cfg(windows)]
pub(super) fn preferences() -> [u32; 2] {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES,
    };
    [SPI_GETWHEELSCROLLCHARS, SPI_GETWHEELSCROLLLINES].map(|setting| {
        let mut count = 3u32;
        // Read at the wheel event so a settings change also takes effect while
        // this window stays focused. These queries never modify the preference.
        unsafe {
            SystemParametersInfoW(setting, 0, (&mut count as *mut u32).cast(), 0);
        }
        count
    })
}

fn notches(
    delta: (f32, f32),
    counts: [u32; 2],
    chain: &[Scroller],
    viewport: (f32, f32),
) -> (f32, f32) {
    let delta = (
        if counts[0] == 0 { 0. } else { delta.0 },
        if counts[1] == 0 { 0. } else { delta.1 },
    );
    let takes = |enabled: bool, by: f32, offset: f32, max: f32| {
        enabled && ((by < 0. && offset > 0.) || (by > 0. && offset < max))
    };
    // The same innermost scroller takes the whole tick, including diagonal
    // input. At an edge, page-sized deltas use the next receiver's viewport.
    let port = chain
        .iter()
        .find(|s| {
            let dx = if s.from_right { -delta.0 } else { delta.0 };
            takes(s.axes.0, dx, s.offset.0, s.max.0)
                || takes(s.axes.1, delta.1, s.offset.1, s.max.1)
        })
        .map_or(viewport, |s| (s.port[2], s.port[3]));
    let step = |count: u32, page: f32| {
        // UINT_MAX is WHEEL_PAGESCROLL. Excessive line counts also mean one
        // page per notch; preserve fractions from high-resolution wheels.
        (count as f32 * LINE).min(page.max(0.))
    };
    (
        delta.0 * step(counts[0], port.0),
        delta.1 * step(counts[1], port.1),
    )
}

#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;
