//! When the window draws its next frame: the display's cadence, a retry,
//! and a presentation the compositor has not taken yet. Its frames in frame
//! health (LLP 1079.000 §6.4).
use exact_painted::Presenter;
use exact_runner::DataSource;
use std::time::{Duration, Instant};
use winit::event::WindowEvent;

/// Records the window's frames in frame health where the window paces them:
/// those the agent's clock asks for are no measurement, but a bounded drive
/// (`EXACT_AGENT_WINDOW_FRAMES`) runs on the display's.
pub(super) fn record<D: DataSource>(
    p: &mut Presenter<D>,
    agent: bool,
    bounded: bool,
    development: bool,
) {
    if !agent || bounded {
        p.record_display_frames(exact_painted::presenter::DisplayKind::Windows, development);
    }
}

/// The slot of a frame beginning now on DWM's composition grid: the first
/// vblank after it, by which its work is due, and the refresh period; none
/// where DWM gives no timing.
pub(super) fn slot() -> Option<(Instant, Duration)> {
    let began = Instant::now();
    let (next_ms, period_ms) = super::presents::vblank_grid(0.);
    (next_ms > 0. && period_ms > 0.).then(|| {
        let ms = |ms: f64| Duration::from_secs_f64(ms / 1000.);
        (began + ms(next_ms), ms(period_ms))
    })
}

/// Records the frame that began at `began` in its `slot` once `Present`
/// returned, and ends the run when the window wants no next frame.
pub(super) fn worked<D: DataSource>(
    p: &mut Presenter<D>,
    began: Instant,
    slot: Option<(Instant, Duration)>,
) {
    if let Some((deadline, period)) = slot {
        p.display_frame_worked(began, deadline, period, Instant::now());
    }
    if !p.dirty() && !p.wants_display_frames() && !p.needs_animation_frame() {
        p.display_frames_idle();
    }
}

pub(super) fn next_frame_deadline(
    deadline: Instant,
    started: Instant,
    period: Duration,
) -> Instant {
    if started < deadline {
        // An input-triggered redraw does not move the display's cadence.
        deadline
    } else if started < deadline + period {
        // Keep timer wake-up latency from accumulating on every frame.
        deadline + period
    } else {
        // After a stall or suspension, resume without a burst of catch-up frames.
        started + period
    }
}

pub(super) struct FrameSchedule {
    pub(super) cadence: Option<Instant>,
    pub(super) retry: Option<Instant>,
    pub(super) present: Option<Instant>,
}

pub(super) fn presentation_resumes(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::Occluded(false)
            | WindowEvent::Focused(true)
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
    )
}

impl FrameSchedule {
    pub(super) fn admit(&self, now: Instant) -> Instant {
        self.cadence
            .into_iter()
            .chain(self.present)
            .fold(now, Instant::max)
    }

    pub(super) fn defer(&self, now: Instant, pending: &mut bool) -> bool {
        *pending = self.admit(now) > now;
        *pending
    }

    pub(super) fn redraw(&self, now: Instant, requested: bool) -> Option<Instant> {
        let requested = if requested { Some(now) } else { self.retry }?;
        Some(requested.max(self.admit(now)))
    }
}

impl<D: exact_runner::DataSource + Default + 'static> super::App<D> {
    /// The run's frame statistics, on stderr: the means, the recent frames'
    /// medians and 95th percentiles, and, where frame health recorded them,
    /// the frames whose work ended past their vblank.
    pub(super) fn report_frames(&mut self) {
        let (frames, samples) = (self.frames, &self.samples);
        if frames > 0 {
            eprintln!(
                "exact-windows: {} frames; mean paint {:.2} ms; mean present {:.2} ms",
                frames,
                self.paint_ms / frames as f64,
                self.present_ms / frames as f64
            );
            let percentile = |column: fn(&(f64, f64, f64)) -> f64, fraction: f64| {
                let mut values: Vec<_> = samples.iter().map(column).collect();
                values.sort_by(f64::total_cmp);
                values[((values.len() - 1) as f64 * fraction).round() as usize]
            };
            if !samples.is_empty() {
                eprintln!("exact-windows: recent {} frames p50/p95 ms: interval {:.2}/{:.2}, paint {:.2}/{:.2}, present {:.2}/{:.2}",
                    samples.len(), percentile(|s| s.0, 0.5), percentile(|s| s.0, 0.95),
                    percentile(|s| s.1, 0.5), percentile(|s| s.1, 0.95),
                    percentile(|s| s.2, 0.5), percentile(|s| s.2, 0.95));
            }
            if let Some((late, recorded)) = self
                .presenter
                .as_mut()
                .and_then(|p| p.display_frames_late())
            {
                eprintln!("exact-windows: {late} of {recorded} frames late: their work ended past the next vblank on DWM's grid");
            }
        }
    }

    /// Tell the counters the window's display's refresh rate.
    pub(super) fn observe_monitor(&self) {
        if exact_ink::counters::enabled() {
            let hz = self
                .window
                .as_ref()
                .and_then(|w| w.current_monitor())
                .and_then(|m| m.refresh_rate_millihertz())
                .unwrap_or(60_000);
            exact_ink::counters::refresh_rate(hz);
        }
    }
}
