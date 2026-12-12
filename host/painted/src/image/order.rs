//! Viewport-order ranking for image inspection, download, and decode (LLP 1145 D1).
use exact_kernel::ViewId;
use exact_raster::Priority;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Band 0: on-screen (`0` for screen-filling, `1..=RANK_ON_SCREEN_MAX` by distance to center).
pub(crate) const RANK_FILLS_SCREEN: u32 = 0;
pub(crate) const RANK_ON_SCREEN_MAX: u32 = 0x3FFF_FFFF;
/// Band 1: off-screen ahead of travel (or nearest off-screen at rest).
pub(crate) const RANK_AHEAD_BASE: u32 = 0x4000_0000;
/// Band 2: off-screen behind travel.
pub(crate) const RANK_BEHIND_BASE: u32 = 0x8000_0000;
/// Band 3: unplaced, hidden, or unknown geometry.
pub(crate) const RANK_UNPLACED: u32 = u32::MAX;

/// How long a scroll's travel direction remains active after its last offset change.
const TRAVEL_TTL: Duration = Duration::from_millis(250);

/// What of an image's box shows for optional part decoding (`image::parts`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Shown {
    /// No part is decoded (hidden, transformed, zoomed scroller, or drawn off-box).
    #[default]
    None,
    /// Painted boxes are from before a layout commit or resize: keep a held
    /// part until the paint walk checks coverage.
    Stale,
    /// Fractions `[left, top, right, bottom]` of the box inside its clips and
    /// the viewport ([`shown_part`]).
    Box([f32; 4]),
}

/// An image view's visibility, viewport-order rank and zoom for one sync pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Placement {
    /// Asked for: in the active window (on-screen, first load, or `EXACT_PICTURES_AT_MOUNT`).
    pub visible: bool,
    /// Intersects the viewport after ancestor clips.
    pub on_screen: bool,
    /// Viewport-order rank (smaller = closer / more urgent).
    pub rank: u32,
    /// The product of the zooms the zoomable scrollers above it last rested
    /// at: its box is decoded at the device scale times this.
    pub zoom: f32,
    /// What of its box shows, for optional part decoding ([`Shown`]).
    pub shown: Shown,
}

impl Placement {
    pub(crate) const fn from_visibility(visible: bool, on_screen: bool) -> Self {
        let on_screen = visible && on_screen;
        let rank = if on_screen {
            1
        } else if visible {
            RANK_AHEAD_BASE
        } else {
            RANK_UNPLACED
        };
        Self {
            visible,
            on_screen,
            rank,
            zoom: 1.,
            shown: Shown::None,
        }
    }
}

/// Pack `(priority, rank)` into a `u64` whose integer order matches `(priority, rank)`.
pub(crate) const fn pack(priority: Priority, rank: u32) -> u64 {
    let band: u64 = match priority {
        Priority::Visible => 0,
        Priority::Overscan => 1,
    };
    (band << 32) | (rank as u64)
}

pub(crate) const PACKED_UNPLACED: u64 = pack(Priority::Overscan, RANK_UNPLACED);

pub(crate) const fn band(rank: u32) -> u8 {
    if rank == RANK_FILLS_SCREEN {
        0
    } else if rank <= RANK_ON_SCREEN_MAX {
        1
    } else if rank < RANK_BEHIND_BASE {
        2
    } else if rank < RANK_UNPLACED {
        3
    } else {
        4
    }
}

/// Whether a placed, off-screen picture is close enough to prefetch on either
/// scroll axis. A rank's distance is in points, measured past the clipped port.
pub(crate) fn near_port(rank: u32, viewport: (f32, f32)) -> bool {
    let distance = match band(rank) {
        2 => rank - RANK_AHEAD_BASE,
        3 => rank - RANK_BEHIND_BASE,
        _ => return false,
    };
    distance as f32 <= 0.5 * viewport.0.min(viewport.1)
}

/// Whether a queued demand's rank shifted enough to warrant updating the raster gate.
pub(crate) const fn rank_changed(old: u32, new: u32) -> bool {
    band(old) != band(new) || old.abs_diff(new) >= 16
}

/// Compute `(on_screen, rank)` for an image box `(x, y, w, h)` in viewport
/// coordinates, clipped by optional ancestor clip `clip`, against `viewport`
/// `(vw, vh)`, with scroll `travel` `(tx, ty)` (positive = viewport moving
/// toward larger x/y, i.e., increasing scrollLeft/scrollTop).
pub(crate) fn score_rect(
    rect: (f32, f32, f32, f32),
    clip: Option<(f32, f32, f32, f32)>,
    viewport: (f32, f32),
    travel: (f32, f32),
) -> (bool, u32) {
    // An auto-sized first load has no natural dimensions yet; treat an empty side as 1 pt.
    let (x, y, w, h) = (rect.0, rect.1, rect.2.max(1.), rect.3.max(1.));
    let (px, py, pr, pb) = match clip {
        Some((cx, cy, cw, ch)) => (
            cx.max(0.),
            cy.max(0.),
            (cx + cw).min(viewport.0),
            (cy + ch).min(viewport.1),
        ),
        None => (0., 0., viewport.0, viewport.1),
    };
    let port_non_empty = pr > px && pb > py;
    if port_non_empty {
        let ix0 = x.max(px);
        let iy0 = y.max(py);
        let ix1 = (x + w).min(pr);
        let iy1 = (y + h).min(pb);
        if ix1 > ix0 && iy1 > iy0 {
            if viewport.0 > 0. && w >= viewport.0 * 0.9 && h >= viewport.1 * 0.5 {
                return (true, RANK_FILLS_SCREEN);
            }
            let cx = (ix0 + ix1) * 0.5;
            let cy = (iy0 + iy1) * 0.5;
            let dist = (cx - viewport.0 * 0.5).hypot(cy - viewport.1 * 0.5).round();
            let clamped = dist.clamp(0., (RANK_ON_SCREEN_MAX - 1) as f32) as u32;
            return (true, 1 + clamped);
        }
    }
    let (rx0, ry0, rx1, ry1) = if port_non_empty {
        (px, py, pr, pb)
    } else {
        (0., 0., viewport.0, viewport.1)
    };
    let dx = (x - rx1).max(rx0 - (x + w)).max(0.);
    let dy = (y - ry1).max(ry0 - (y + h)).max(0.);
    let dist = dx.hypot(dy).round();
    let dir_x = if x >= rx1 {
        (x - rx1).max(1.)
    } else if x + w <= rx0 {
        (x + w - rx0).min(-1.)
    } else {
        0.
    };
    let dir_y = if y >= ry1 {
        (y - ry1).max(1.)
    } else if y + h <= ry0 {
        (y + h - ry0).min(-1.)
    } else {
        0.
    };
    let dot = dir_x * travel.0 + dir_y * travel.1;
    if dot < 0. {
        let clamped = dist.clamp(0., (RANK_UNPLACED - 1 - RANK_BEHIND_BASE) as f32) as u32;
        (false, RANK_BEHIND_BASE + clamped)
    } else {
        let clamped = dist.clamp(0., (RANK_BEHIND_BASE - 1 - RANK_AHEAD_BASE) as f32) as u32;
        (false, RANK_AHEAD_BASE + clamped)
    }
}

/// Fractions `[left, top, right, bottom]` of `rect` shown inside `clip` and the
/// viewport; `None` when none shows, empty, zoomed, or transformed. A fully
/// visible border box (`[0., 0., 1., 1.]`) is returned so `parts::shown` can
/// still pass it through `object-fit` and `object-position`.
pub(crate) fn shown_part(
    (x, y, w, h): (f32, f32, f32, f32),
    clip: Option<(f32, f32, f32, f32)>,
    (vw, vh): (f32, f32),
    (lw, lh): (f32, f32),
    zoom: f32,
) -> Option<[f32; 4]> {
    let near = |a: f32, b: f32| (a - b).abs() <= 1_f32.min(b * 0.01);
    if zoom != 1. || !(w > 0. && h > 0. && near(w, lw) && near(h, lh)) {
        return None;
    }
    let (cx, cy, cw, ch) = clip.unwrap_or((0., 0., vw, vh));
    let f = |at: f32, from: f32, len: f32| {
        if at >= from + len {
            1.
        } else {
            ((at - from) / len).clamp(0., 1.)
        }
    };
    let p = [
        f(cx.max(0.), x, w),
        f(cy.max(0.), y, h),
        f((cx + cw).min(vw), x, w),
        f((cy + ch).min(vh), y, h),
    ];
    (p[2] > p[0] && p[3] > p[1]).then_some(p)
}

/// Per-scroller scroll travel direction derived from offset deltas and moved row groups.
#[derive(Default)]
pub(crate) struct ScrollTracker {
    offsets: BTreeMap<ViewId, (f32, f32)>,
    travel: BTreeMap<ViewId, ((f32, f32), Instant)>,
}

impl ScrollTracker {
    pub(crate) fn update(
        &mut self,
        scroll: &BTreeMap<ViewId, (f32, f32)>,
        moved: &BTreeMap<ViewId, (f32, f32)>,
    ) {
        let now = Instant::now();
        self.travel
            .retain(|_, (_, at)| now.saturating_duration_since(*at) <= TRAVEL_TTL);
        self.offsets.retain(|id, _| scroll.contains_key(id));
        for (&id, &(sx, sy)) in scroll {
            let (px, py) = self.offsets.get(&id).copied().unwrap_or((0., 0.));
            let delta = (sx - px, sy - py);
            if delta.0 != 0. || delta.1 != 0. {
                self.travel.insert(id, (delta, now));
            }
            self.offsets.insert(id, (sx, sy));
        }
        // `moved` shifts painted rows on screen (`x += d.0; y += d.1`), which is
        // opposite the viewport's travel direction.
        for (&id, &(dx, dy)) in moved {
            if dx != 0. || dy != 0. {
                self.travel.insert(id, ((-dx, -dy), now));
            }
        }
    }

    pub(crate) fn has_non_page(&self) -> bool {
        self.travel.keys().any(|&id| id != 0)
    }

    pub(crate) fn get(&self, id: ViewId) -> Option<(f32, f32)> {
        self.travel.get(&id).map(|(v, _)| *v)
    }

    pub(crate) fn clear(&mut self) {
        self.offsets.clear();
        self.travel.clear();
    }
}
