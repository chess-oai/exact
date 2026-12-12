use super::display::{next_vblank, Display, DisplayKind};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const P: Duration = Duration::from_nanos(16_666_667);

fn health(d: &mut Display, now: Instant) -> Value {
    serde_json::from_str(&d.answer(&json!({"op": "perf", "frames": true, "health": true}), now))
        .unwrap()
}

/// Frame `n` of a run on the grid through `anchor`: it begins 1 ms into its
/// slot and its work takes `work`.
fn frame(d: &mut Display, anchor: Instant, n: u32, work: Duration) {
    let began = anchor + P * n + Duration::from_millis(1);
    d.frame(began, next_vblank(anchor, began, P), P, began + work);
}

#[test]
fn the_next_vblank_follows_the_flip_grid() {
    let period = Duration::from_millis(16);
    let anchor = Instant::now();
    assert_eq!(
        next_vblank(anchor, anchor + Duration::from_millis(14), period),
        anchor + period
    );
    assert_eq!(
        next_vblank(anchor, anchor + Duration::from_millis(16), period),
        anchor + period * 2,
        "a vblank is no deadline for work that begins on it"
    );
    let late = anchor + Duration::from_secs(5);
    assert_eq!(
        next_vblank(anchor, late, period),
        late + period,
        "a stale grid gives one period from now"
    );
}

#[test]
fn a_frame_whose_work_ends_past_the_next_vblank_is_late() {
    let mut d = Display::new(DisplayKind::Linux, true);
    let anchor = Instant::now();
    for n in 0..3 {
        frame(&mut d, anchor, n, Duration::from_millis(4));
    }
    frame(&mut d, anchor, 3, P);
    let h = health(&mut d, anchor + P * 5);
    assert_eq!(h["source"], "linux-drm-flips");
    assert_eq!(h["status"], "observing", "{h}");
    assert_eq!(h["frames"]["intervals"], "3");
    assert_eq!(h["work"]["records"], "4");
    assert_eq!(h["work"]["late"], "1");
    assert_eq!(h["scheduledPeriodNs"], P.as_nanos().to_string());
    assert_eq!(h["assessments"]["cadence"]["reason"], "late-work");
}

#[test]
fn an_idle_display_ends_the_run() {
    let mut d = Display::new(DisplayKind::Windows, true);
    let anchor = Instant::now();
    frame(&mut d, anchor, 0, Duration::from_millis(2));
    frame(&mut d, anchor, 1, Duration::from_millis(2));
    d.idle();
    // A second later the next run starts: no interval spans the idle time
    frame(&mut d, anchor, 60, Duration::from_millis(2));
    let h = health(&mut d, anchor + P * 61);
    assert_eq!(h["source"], "windows-window-frames");
    assert_eq!(h["frames"]["intervals"], "1");
}
