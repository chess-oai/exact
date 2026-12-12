//! When a picture reaches the screen (LLP 1003.001 D9): what it carried
//! starts there. A directly presenting swap chain says so in its frame
//! statistics once their `PresentCount` reaches the picture's
//! (`IDXGISwapChainMedia::GetFrameStatisticsMedia`, timed by `SyncQPCTime`).
//! When presents stop, DXGI can stall `PresentCount` for over a second even
//! though the picture showed on time (expo/exact#2441), so the wait is bounded
//! to two refreshes (clamped to 8–25 ms) past the first vblank after `Present`
//! returned on DWM's composition grid (`DwmGetCompositionTimingInfo`); past
//! that bound, where statistics are unavailable, and for the CPU window's GDI
//! blit, the picture reports that first vblank. A refused `Present` presented
//! nothing, and its picture reports nothing; the deadline then releases what
//! it carried.
use super::*;
use exact_ink::device::d3d11::PresentStatistics;
use exact_painted::presenter::Carried;

/// The picture presented and not yet heard on screen.
#[derive(Clone, Copy)]
struct Waiting {
    carried: Carried,
    count: u32,
    /// First vblank after `Present` returned on DWM's composition grid.
    expected_ms: f64,
    /// When we stop waiting on stalled DXGI statistics and report `expected_ms`.
    deadline_ms: f64,
    /// Next scheduled DXGI statistics poll, preserved while a wheel awaits paint.
    next_poll: Instant,
}

#[derive(Default)]
pub(super) struct Presents {
    waiting: Option<Waiting>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PollDecision {
    Wait(f64),
    Report(f64),
}

impl Presents {
    /// Next scheduled DXGI statistics poll for a waiting presentation.
    pub(super) fn next_poll(&self) -> Option<Instant> {
        self.waiting.map(|w| w.next_poll)
    }

    #[cfg(test)]
    pub(super) fn wait_for_test(
        &mut self,
        carried: Carried,
        count: u32,
        expected_ms: f64,
        deadline_ms: f64,
        next_poll: Instant,
    ) {
        self.waiting = Some(Waiting {
            carried,
            count,
            expected_ms,
            deadline_ms,
            next_poll,
        });
    }

    /// The picture just painted was handed to the display: directly
    /// (`direct`, through the swap chain) or as the CPU window's blit.
    /// `started` is the host clock's origin.
    pub(super) fn drew<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        direct: bool,
        started: Instant,
    ) {
        let now_ms = ms(started);
        let stats = direct.then(|| p.present_statistics()).flatten();
        if let Some(prev) = self.waiting.take() {
            if let Some(stats) = stats {
                if shown(stats.displayed, prev.count) {
                    report(p, prev.carried, now_ms - stats.ago_ms.max(0.));
                }
            }
        }
        if !p.present_wanted() {
            return;
        }
        let carried = p.picture_carried();
        let (expected_ms, period_ms) = vblank_grid(now_ms);
        match stats {
            Some(stats) if shown(stats.displayed, stats.last) => {
                report(p, carried, now_ms - stats.ago_ms.max(0.));
            }
            Some(stats) => {
                let deadline_ms = wait_deadline_ms(expected_ms, period_ms);
                let next_poll =
                    Instant::now() + Duration::from_secs_f64(poll_delay_s(now_ms, deadline_ms));
                self.waiting = Some(Waiting {
                    carried,
                    count: stats.last,
                    expected_ms,
                    deadline_ms,
                    next_poll,
                });
            }
            None => report(p, carried, expected_ms),
        }
    }

    /// The waiting picture's present, if the swap chain has shown it or the
    /// DXGI statistics wait bound has elapsed; statistics that have gone away
    /// fall back to the first vblank recorded at `Present`. Returns when the
    /// loop is to wake to poll again while it waits.
    pub(super) fn poll<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        started: Instant,
    ) -> Option<Instant> {
        self.waiting?;
        let stats = p.present_statistics();
        let (wake, reported) = self.poll_at(stats, started, Instant::now());
        if let Some((carried, at_ms)) = reported {
            report(p, carried, at_ms);
        }
        wake
    }

    fn poll_at(
        &mut self,
        stats: Option<PresentStatistics>,
        started: Instant,
        now: Instant,
    ) -> (Option<Instant>, Option<(Carried, f64)>) {
        let Some(waiting) = self.waiting else {
            return (None, None);
        };
        let now_ms = ms_at(started, now);
        match poll_decision(
            waiting.count,
            waiting.expected_ms,
            waiting.deadline_ms,
            stats,
            now_ms,
        ) {
            PollDecision::Wait(delay_s) => {
                let wake = now + Duration::from_secs_f64(delay_s);
                if let Some(slot) = &mut self.waiting {
                    slot.next_poll = wake;
                }
                (Some(wake), None)
            }
            PollDecision::Report(at_ms) => {
                self.waiting = None;
                (None, Some((waiting.carried, at_ms)))
            }
        }
    }
}

/// How long past `expected_ms` to wait for DXGI's `PresentCount` to advance
/// before falling back to `expected_ms` (#2441): two refreshes, clamped to
/// 8–25 ms (~2 refreshes at 280/120 Hz, 1.5 refreshes at 60 Hz).
fn wait_deadline_ms(expected_ms: f64, period_ms: f64) -> f64 {
    expected_ms + (2.0 * period_ms).clamp(8.0, 25.0)
}

fn poll_delay_s(now_ms: f64, deadline_ms: f64) -> f64 {
    ((deadline_ms - now_ms) / 1000.).clamp(0.0005, 0.004)
}

fn poll_decision(
    count: u32,
    expected_ms: f64,
    deadline_ms: f64,
    stats: Option<PresentStatistics>,
    now_ms: f64,
) -> PollDecision {
    match stats {
        Some(stats) if shown(stats.displayed, count) => {
            PollDecision::Report(now_ms - stats.ago_ms.max(0.))
        }
        Some(_) if now_ms < deadline_ms => PollDecision::Wait(poll_delay_s(now_ms, deadline_ms)),
        Some(_) | None => PollDecision::Report(expected_ms),
    }
}

/// The host's clock at `now`, in ms since `started`.
fn ms_at(started: Instant, now: Instant) -> f64 {
    now.saturating_duration_since(started).as_secs_f64() * 1000.
}

/// The host's clock now, in ms since `started`.
fn ms(started: Instant) -> f64 {
    ms_at(started, Instant::now())
}

/// The sooner of two wakes.
pub(super) fn sooner(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    a.into_iter().chain(b).min()
}

/// Whether the swap chain's displayed count has reached `count`, across the
/// counter's wrap.
fn shown(displayed: u32, count: u32) -> bool {
    displayed.wrapping_sub(count) < u32::MAX / 2
}

fn report<D: DataSource>(p: &mut Presenter<D>, carried: Carried, at_ms: f64) {
    if let Some(e) = p.picture_presented(carried, at_ms) {
        eprintln!("exact-windows: {e}");
    }
}

/// The first vblank from `now_ms` and the refresh period on DWM's composition
/// grid, in ms on the host's clock (`Instant` reads `QueryPerformanceCounter`,
/// as DWM's times are); `(now_ms, 1000 / 60)` where DWM gives no timing.
#[allow(unsafe_code)]
pub(super) fn vblank_grid(now_ms: f64) -> (f64, f64) {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows_sys::Win32::System::Performance::{
        QueryPerformanceCounter, QueryPerformanceFrequency,
    };
    let mut info = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..unsafe { std::mem::zeroed() }
    };
    let (mut now, mut frequency) = (0i64, 0i64);
    // SAFETY: out pointers valid for each call; a null HWND asks for the
    // desktop's composition timing.
    let ok = unsafe {
        DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) >= 0
            && QueryPerformanceCounter(&mut now) != 0
            && QueryPerformanceFrequency(&mut frequency) != 0
    };
    if !ok || frequency <= 0 || info.qpcRefreshPeriod == 0 {
        return (now_ms, 1000. / 60.);
    }
    let qpc_ms = 1000. / frequency as f64;
    let vblank = now_ms - (now as f64 - info.qpcVBlank as f64) * qpc_ms;
    let period = info.qpcRefreshPeriod as f64 * qpc_ms;
    let expected = vblank + ((now_ms - vblank) / period).ceil().max(0.) * period;
    (expected, period)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(displayed: u32, last: u32, ago_ms: f64) -> PresentStatistics {
        PresentStatistics {
            last,
            displayed,
            ago_ms,
        }
    }

    #[test]
    fn a_displayed_count_reaches_a_present_across_the_wrap() {
        assert!(shown(5, 5));
        assert!(shown(6, 5));
        assert!(!shown(4, 5));
        assert!(shown(1, u32::MAX));
    }

    #[test]
    fn wait_deadline_bounds_high_and_low_refresh_rates() {
        // 280 Hz (3.57 ms period) -> clamped to 8 ms past expected vblank.
        assert!((wait_deadline_ms(100.0, 1000. / 280.) - 108.0).abs() < 1e-9);
        // 120 Hz (8.33 ms period) -> 2 refreshes = 16.67 ms.
        assert!((wait_deadline_ms(100.0, 1000. / 120.) - (100.0 + 2000. / 120.)).abs() < 1e-9);
        // 60 Hz (16.67 ms period) -> clamped to 25 ms past expected vblank.
        assert!((wait_deadline_ms(100.0, 1000. / 60.) - 125.0).abs() < 1e-9);
    }

    #[test]
    fn poll_uses_dxgi_time_before_deadline_and_falls_back_when_stalled() {
        let expected = 3870.3;
        let deadline = wait_deadline_ms(expected, 1000. / 280.); // 3878.3
                                                                 // Before deadline with stalled PresentCount: keep polling (<= 4 ms).
        assert_eq!(
            poll_decision(49, expected, deadline, Some(stats(48, 49, 2.0)), 3872.0),
            PollDecision::Wait(0.004)
        );
        // Approaching deadline: wake right at the deadline instead of overshooting.
        assert!(matches!(
            poll_decision(49, expected, deadline, Some(stats(48, 49, 6.0)), 3876.3),
            PollDecision::Wait(d) if (d - 0.002).abs() < 1e-9
        ));
        // DXGI reports PresentCount=49 before deadline: use exact SyncQPCTime.
        assert!(matches!(
            poll_decision(49, expected, deadline, Some(stats(49, 49, 1.5)), 3871.8),
            PollDecision::Report(at) if (at - 3870.3).abs() < 1e-9
        ));
        // Stalled past deadline (presents stopped): fall back to expected vblank
        // rather than waiting 1.36 s for DXGI to flush (#2441).
        assert_eq!(
            poll_decision(49, expected, deadline, Some(stats(48, 49, 9.0)), 3878.3),
            PollDecision::Report(expected)
        );
        // Disjoint/missing statistics fall back to expected vblank immediately.
        assert_eq!(
            poll_decision(49, expected, deadline, None, 3872.0),
            PollDecision::Report(expected)
        );
    }

    #[test]
    fn next_poll_preserves_the_absolute_poll_wake_and_clears_on_report() {
        let plan = contract::compile("component App\n  view\n    text \"Present\"\n")
            .unwrap()
            .encode();
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (100., 100.),
            1.,
            Default::default(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let carried = p.picture_carried();
        let started = Instant::now();
        let mut presents = Presents::default();
        assert_eq!(presents.next_poll(), None);

        let initial_wake = started + Duration::from_millis(2);
        presents.wait_for_test(carried, 49, 16.0, 32.0, initial_wake);
        assert_eq!(presents.next_poll(), Some(initial_wake));

        let at = started + Duration::from_millis(2);
        let (wake, reported) = presents.poll_at(Some(stats(48, 49, 1.0)), started, at);
        let expected_wake = at + Duration::from_millis(4);
        assert_eq!(wake, Some(expected_wake));
        assert_eq!(reported, None);
        assert_eq!(presents.next_poll(), Some(expected_wake));
        assert_eq!(presents.next_poll(), Some(expected_wake));

        let confirmed_at = started + Duration::from_millis(6);
        let (wake, reported) = presents.poll_at(Some(stats(49, 49, 1.5)), started, confirmed_at);
        assert_eq!(wake, None);
        assert!(matches!(reported, Some((c, t)) if c == carried && (t - 4.5).abs() < 1e-9));
        assert_eq!(presents.next_poll(), None);
    }
}
