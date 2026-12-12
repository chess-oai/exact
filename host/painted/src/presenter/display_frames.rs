//! The display loop's frames in frame health (LLP 1079.000 §6.4): a host that
//! drives its own display records each frame here, and `perf frames` reads
//! them (`frame_health/display.rs`).
use super::Presenter;
use crate::frame_health::display::Display;
pub use crate::frame_health::display::{next_vblank, DisplayKind};
use exact_runner::DataSource;
use std::time::{Duration, Instant};

impl<D: DataSource> Presenter<D> {
    /// Record this display loop's frames from now on, collecting where `collect`
    /// (a development build): `perf frames` reads them instead of answering
    /// virtual. A host records only frames its display paces, never the agent's clock.
    pub fn record_display_frames(&mut self, kind: DisplayKind, collect: bool) {
        self.display_frames = Some(Display::new(kind, collect));
    }

    /// One frame: its work from `began` to `finished`, due by `deadline`, the
    /// end of its slot of `period`.
    pub fn display_frame_worked(
        &mut self,
        began: Instant,
        deadline: Instant,
        period: Duration,
        finished: Instant,
    ) {
        if let Some(frames) = &mut self.display_frames {
            frames.frame(began, deadline, period, finished);
        }
    }

    /// The loop wants no frame: the run ends, so idle time is no frame time.
    pub fn display_frames_idle(&mut self) {
        if let Some(frames) = &mut self.display_frames {
            frames.idle();
        }
    }

    /// The late frames and all those recorded since the collector's reset, where it collects.
    pub fn display_frames_late(&mut self) -> Option<(u64, u64)> {
        self.display_frames.as_mut()?.late(Instant::now())
    }

    /// `perf frames`, where this host records its display's frames.
    pub(crate) fn display_frames_answer(&mut self, q: &serde_json::Value) -> Option<String> {
        Some(self.display_frames.as_mut()?.answer(q, Instant::now()))
    }
}
