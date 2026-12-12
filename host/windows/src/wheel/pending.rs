use exact_runner::KeyModifiers;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Delta {
    Lines { x: f32, y: f32, counts: [u32; 2] },
    FineLines { x: f32, y: f32, counts: [u32; 2] },
    Pixels(f64, f64),
}

#[cfg(test)]
impl Delta {
    pub fn lines(x: f32, y: f32, counts: [u32; 2]) -> Self {
        if super::whole_lines(x, y) {
            Self::Lines { x, y, counts }
        } else {
            Self::FineLines { x, y, counts }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Report {
    pub at_ms: f64,
    pub position: (f32, f32),
    pub delta: Delta,
    pub modifiers: KeyModifiers,
    pub buttons: u32,
    // Winit supplies a phase, with no synthetic or momentum phase.
    pub phase: u8,
}

pub(crate) enum Delivery {
    Wheel(Run),
    Due(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Run {
    pub report: Report,
    // A due turn already ran the ordinary pre-input advance at this time.
    pub advanced: bool,
}

const RAW_WHEEL_CAP: usize = 16;

#[derive(Clone, Copy)]
struct RawMouseWheel {
    x: f32,
    y: f32,
    at_ms: f64,
}

/// Distinguishes Windows mouse wheels (standard and high-resolution) from
/// precision touchpads using winit's `RIM_TYPEMOUSE` raw-input wheel events
/// alongside fractional-tick continuity inside an active touchpad gesture.
#[derive(Default)]
struct Source {
    raw: std::collections::VecDeque<RawMouseWheel>,
    last_touchpad_ms: Option<f64>,
}

impl Source {
    fn evict(&mut self, at_ms: f64) {
        let quiet = exact_painted::presenter::snap::WHEEL_SNAP_QUIET_MS;
        self.raw.retain(|entry| {
            at_ms.is_finite() && at_ms >= entry.at_ms && at_ms < entry.at_ms + quiet
        });
    }

    fn record_raw_mouse_wheel(&mut self, x: f32, y: f32, at_ms: f64) {
        if !x.is_finite() || !y.is_finite() || !at_ms.is_finite() || (x == 0. && y == 0.) {
            return;
        }
        self.evict(at_ms);
        while self.raw.len() >= RAW_WHEEL_CAP {
            self.raw.pop_front();
        }
        self.raw.push_back(RawMouseWheel { x, y, at_ms });
    }

    fn record_touchpad_at(&mut self, at_ms: f64) {
        if at_ms.is_finite() {
            self.last_touchpad_ms = Some(at_ms);
        }
    }

    fn classify_lines(&mut self, x: f32, y: f32, counts: [u32; 2], at_ms: f64) -> Delta {
        self.evict(at_ms);
        if let Some(index) = self
            .raw
            .iter()
            .position(|r| (r.x - x).abs() <= 1e-4 && (r.y - y).abs() <= 1e-4)
        {
            self.raw.remove(index);
            self.last_touchpad_ms = None;
            return Delta::Lines { x, y, counts };
        }
        let quiet = exact_painted::presenter::snap::WHEEL_SNAP_QUIET_MS;
        let in_touchpad_run = at_ms.is_finite()
            && self
                .last_touchpad_ms
                .is_some_and(|t| at_ms >= t && at_ms < t + quiet);
        if !super::whole_lines(x, y) || in_touchpad_run {
            self.record_touchpad_at(at_ms);
            Delta::FineLines { x, y, counts }
        } else {
            Delta::Lines { x, y, counts }
        }
    }
}

#[derive(Default)]
pub(crate) struct Pending {
    run: Option<Run>,
    source: Source,
}

impl Pending {
    pub fn waiting(&self) -> bool {
        self.run.is_some()
    }

    pub fn take(&mut self) -> Option<Run> {
        self.run.take()
    }

    #[cfg(any(windows, test))]
    pub fn record_raw_mouse_wheel(&mut self, x: f32, y: f32, at_ms: f64) {
        self.source.record_raw_mouse_wheel(x, y, at_ms);
    }

    #[cfg(windows)]
    pub fn record_touchpad_at(&mut self, at_ms: f64) {
        self.source.record_touchpad_at(at_ms);
    }

    #[cfg(any(windows, test))]
    pub fn classify_lines(&mut self, x: f32, y: f32, counts: [u32; 2], at_ms: f64) -> Delta {
        self.source.classify_lines(x, y, counts, at_ms)
    }

    pub fn accept<C>(
        &mut self,
        ctx: &mut C,
        mut report: Report,
        can_draw: bool,
        mut next_due: impl FnMut(&C) -> Option<f64>,
        mut deliver: impl FnMut(&mut C, Delivery),
    ) {
        let mut due = next_due(ctx).is_some_and(|due| due <= report.at_ms);
        if let Some(previous) = self.take() {
            debug_assert!(previous.report.at_ms <= report.at_ms);
            if let Some(delta) = (!due).then(|| previous.report.sum(report)).flatten() {
                report.delta = delta;
            } else {
                deliver(ctx, Delivery::Wheel(previous));
                // Delivering an earlier run can arm a deadline (such as a snap
                // or zoom quiet window) that is already due by `report.at_ms`.
                due |= next_due(ctx).is_some_and(|due| due <= report.at_ms);
            }
        }
        if due {
            deliver(ctx, Delivery::Due(report.at_ms));
        }
        let run = Run {
            report,
            advanced: due,
        };
        if can_draw {
            self.run = Some(run);
        } else {
            deliver(ctx, Delivery::Wheel(run));
        }
    }
}

impl Report {
    // Chromium's WebMouseWheelEvent keeps the newest report's position and time.
    // https://chromium.googlesource.com/chromium/src/+/main/third_party/blink/common/input/web_mouse_wheel_event.cc#34
    fn sum(self, next: Self) -> Option<Delta> {
        if (self.modifiers, self.buttons, self.phase) != (next.modifiers, next.buttons, next.phase)
        {
            return None;
        }
        // Flush before accepting a report past the presenter's wheel quiet
        // window so deferred paint cannot merge two separate gestures.
        if !self.at_ms.is_finite()
            || !next.at_ms.is_finite()
            || next.at_ms >= self.at_ms + exact_painted::presenter::snap::WHEEL_SNAP_QUIET_MS
        {
            return None;
        }
        // Match delta units, precision (`Lines` vs `FineLines`), and arrival
        // scroll counts, as Chromium's `CanCoalesce` matches `delta_units` and
        // `has_precise_scrolling_deltas`. An effective zero after a nonzero run
        // must not advance its position or quiet-window timestamp, and opposite
        // reports must not cancel to silence.
        let combine_f32 = |a: (f32, f32), b: (f32, f32), counts: [u32; 2]| -> Option<(f32, f32)> {
            let s = (a.0 + b.0, a.1 + b.1);
            if !s.0.is_finite() || !s.1.is_finite() {
                return None;
            }
            let active =
                |(x, y): (f32, f32)| (counts[0] != 0 && x != 0.) || (counts[1] != 0 && y != 0.);
            (!active(a) || (active(b) && active(s))).then_some(s)
        };
        let combine_f64 = |a: (f64, f64), b: (f64, f64)| -> Option<(f64, f64)> {
            let s = (a.0 + b.0, a.1 + b.1);
            if !s.0.is_finite() || !s.1.is_finite() {
                return None;
            }
            let active = |(x, y): (f64, f64)| x != 0. || y != 0.;
            (!active(a) || (active(b) && active(s))).then_some(s)
        };
        match (self.delta, next.delta) {
            (
                Delta::Lines { x, y, counts },
                Delta::Lines {
                    x: dx,
                    y: dy,
                    counts: next_counts,
                },
            ) if counts == next_counts => {
                combine_f32((x, y), (dx, dy), counts).map(|(x, y)| Delta::Lines { x, y, counts })
            }
            (
                Delta::FineLines { x, y, counts },
                Delta::FineLines {
                    x: dx,
                    y: dy,
                    counts: next_counts,
                },
            ) if counts == next_counts => combine_f32((x, y), (dx, dy), counts)
                .map(|(x, y)| Delta::FineLines { x, y, counts }),
            (Delta::Pixels(x, y), Delta::Pixels(dx, dy)) => {
                combine_f64((x, y), (dx, dy)).map(|(sx, sy)| Delta::Pixels(sx, sy))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
