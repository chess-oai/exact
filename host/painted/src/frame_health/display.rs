//! A desktop display loop's frames (LLP 1079.000 §6.4): one source, read by
//! `perf frames` (`presenter/display_frames.rs` carries it).
//!
//! - **`linux-drm-flips`**: the Linux display loop's frames. A frame is a
//!   picture the loop prepared and submitted. Its slot is the display's
//!   refresh grid anchored on the last page flip's kernel timestamp: it starts
//!   at the vblank at or before the work began and its work is due by the
//!   next one, the vblank its flip can take. The work runs from when the loop
//!   began the picture until its submission returned.
//! - **`windows-window-frames`**: the Windows window's frames, on DWM's
//!   composition grid (`DwmGetCompositionTimingInfo`): due by the first
//!   vblank after the frame began, its work running until `Present` returned.
//!
//! Neither observes presentation: a picture submitted in time can still be
//! shown late. The run ends when the loop wants no frame, so idle time is no
//! frame time.

use super::{Health, Kind, METRICS, REPORT};
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

static LINUX: Kind = Kind {
    source: "linux-drm-flips",
    evidence: "flip-grid-submission-proxies",
    report_evidence: "flip-grid-submission-timing-proxies",
    cadence_evidence: "flip-grid-proxies",
    unobserved: &[
        "presentation",
        "GPU execution",
        "CPU-versus-descheduled time",
        "app input latency",
    ],
    coverage,
};

static WINDOWS: Kind = Kind {
    source: "windows-window-frames",
    evidence: "dwm-grid-present-proxies",
    report_evidence: "dwm-grid-present-timing-proxies",
    cadence_evidence: "dwm-grid-proxies",
    unobserved: &[
        "presentation",
        "DWM composition",
        "GPU execution",
        "CPU-versus-descheduled time",
        "app input latency",
    ],
    coverage,
};

fn coverage(live_agent: &str) -> Value {
    json!({"presentation": "unobserved", "GPU": "unobserved", "inputLatency": "unobserved",
        "liveAgent": live_agent})
}

/// Which display loop records.
#[derive(Clone, Copy)]
pub enum DisplayKind {
    /// Linux's display loop: DRM page flips.
    Linux,
    /// The Windows window's frames.
    Windows,
}

/// The display loop's source, and what its readouts keep beside it.
pub(crate) struct Display {
    health: Health,
    /// No agent report before this, monotonic nanoseconds (one per 15 s).
    next_report: u64,
    identity: Value,
}

impl Display {
    pub fn new(kind: DisplayKind, collect: bool) -> Display {
        let (kind, host) = match kind {
            DisplayKind::Linux => (&LINUX, "linux"),
            DisplayKind::Windows => (&WINDOWS, "windows"),
        };
        Display {
            health: Health::new(kind, collect),
            next_report: 0,
            identity: json!({"host": host}),
        }
    }

    /// One frame: its work from `began` to `finished`, in the slot of
    /// `period` that ends at `deadline`.
    pub fn frame(
        &mut self,
        began: Instant,
        deadline: Instant,
        period: Duration,
        finished: Instant,
    ) {
        let period_ns = period.as_nanos() as u64;
        if period_ns == 0 {
            return;
        }
        let due = nanoseconds(deadline);
        self.health.frame(
            nanoseconds(began),
            due.saturating_sub(period_ns),
            due,
            period_ns,
            nanoseconds(finished),
            0,
            0,
        );
    }

    /// The loop wants no frame: the run ends.
    pub fn idle(&mut self) {
        self.health.stop();
    }

    /// The late frames and all those recorded since the collector's reset, where it collects.
    pub fn late(&mut self, now: Instant) -> Option<(u64, u64)> {
        let h = self
            .health
            .metrics(None, nanoseconds(now), "platform-clock");
        let count = |field: &str| h["work"][field].as_str()?.parse().ok();
        Some((count("late")?, count("records")?))
    }

    /// A `perf` request with `frames` (`{"op":"perf","frames":true,…}`), at `now`.
    pub fn answer(&mut self, q: &Value, now: Instant) -> String {
        let now = nanoseconds(now);
        let reply = if q["track"].is_string() {
            json!({"format": "exact.frame-health.track/1", "available": false, "track": false,
                "reason": "A desktop display keeps no scroll track; perf frames health reads its frames."})
        } else if let Some(source) = q["source"].as_str().filter(|s| *s != "app") {
            json!({"format": METRICS, "available": false, "error": "unknown-source",
                "reason": format!("No frame source {source}: this display has one, app.")})
        } else if let Some(action) = q["capture"].as_str() {
            let duration = q["durationMs"].as_f64().unwrap_or(60_000.0);
            self.health.capture(action, duration, now)
        } else if q["report"] == true {
            if now < self.next_report {
                let wait = (self.next_report - now).div_ceil(1_000_000);
                json!({"format": REPORT, "available": false, "error": "report-rate-limit", "retryAfterMs": wait})
            } else {
                self.next_report = now + 15_000_000_000;
                return self.health.report(now, self.identity.clone(), Vec::new());
            }
        } else if q["late"].is_number() || q["live"].is_number() {
            json!({"format": METRICS, "error": "use-bounded-frame-reader",
                "reason": "Use perf frames report for hitches, or perf frames health with a cursor for a window."})
        } else {
            let cursor = q.get("cursor").filter(|c| !c.is_null());
            self.health.metrics(cursor, now, "platform-clock")
        };
        reply.to_string()
    }
}

/// The first vblank strictly after `now` on the grid of `period` through
/// `anchor` (a vblank: the last flip's). After an idle gap of more than 120
/// periods the grid is stale, and the next vblank is taken as `now + period`.
pub fn next_vblank(anchor: Instant, now: Instant, period: Duration) -> Instant {
    if now < anchor {
        return anchor;
    }
    let nanos = period.as_nanos();
    if nanos == 0 {
        return now;
    }
    let steps = now.duration_since(anchor).as_nanos() / nanos + 1;
    if steps > 120 {
        return now + period;
    }
    anchor
        .checked_add(Duration::from_nanos((steps * nanos) as u64))
        .unwrap_or(now + period)
}

/// `at` in the collector's monotonic nanoseconds, counted from the first
/// reading in this process (never 0, which the collector reads as none).
fn nanoseconds(at: Instant) -> u64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    let base = *BASE.get_or_init(|| at.checked_sub(Duration::from_secs(1)).unwrap_or(at));
    at.saturating_duration_since(base).as_nanos() as u64
}
