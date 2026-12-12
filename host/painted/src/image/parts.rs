//! A sharper decode of the part of a picture that shows (#3221).
//!
//! A picture's ordinary decode is at most 2,048 px on its long side
//! (`sizing::plan`): what bounds a grid's memory. A photo laid out larger
//! than that inside a box that clips it (a viewer's zoom) would be drawn
//! from that decode stretched. While only part of it shows, that part is
//! decoded as well, at the size it is drawn up to the picture's own pixels,
//! within the painter's texture side and the bytes no picture holds, with a
//! margin for a pan. It is a crop (`exact_raster::Crop`), which a painter
//! draws where the whole picture's pixels of it would be (`Bitmap::placed`).
//!
//! The part is optional. The ordinary decode stays as it was asked and held,
//! and before each paint the picture is drawn from the part only where the
//! part holds all that shows of it in that frame (`Images::show_parts`); a
//! frame that moves without a paint never holds a part (`has_held_part`). A
//! part never waits for bytes: it is asked for only when a worker would take
//! it at once (`step_parts`), and sends no `load` or `error`. A part another
//! picture holds that serves this one is shared. Parts let go when an
//! ordinary picture or a canvas read waits for bytes, and before either, or
//! a picture a reveal draws, is refused a subscription. Parts asked for and
//! not yet taken, which hold queue places, let go before an ordinary picture
//! or a canvas read is refused one. One waiting for the bytes of a part that
//! was drawn waits for the next frame, which returns them, rather than
//! asking smaller (`RevealState::parts_returning`).
use super::workers::Prepared;
use super::{crop, png_decode, sizing, Bitmap, Images, View};
use exact_kernel::{ImageRendering, Kernel, NodeRef, Overflow, ViewId};
use exact_raster::RequestStatus::{self as Status, Decoding, Queued};
use exact_raster::{Demand, PixelSize, Priority, RasterKey, RasterLease, Refusal, RequestId};
use exact_raster::{ViewKey, SUBSCRIPTIONS};
use png_decode::{DecodePlan, Header};
use std::sync::Arc;

/// What of a view's picture shows, for optional part decoding.
#[derive(Clone, Copy, Default)]
pub(super) enum SharpShown {
    /// Whole picture shows, or no part may be decoded for this view.
    #[default]
    None,
    /// Painted boxes are from before a layout commit or resize: keep a held
    /// part until the paint walk checks coverage.
    Stale,
    /// Part of a picture of that natural size shows ([`shown`]).
    Part(PixelSize, crop::Spans),
}

/// A view's part: what of its box shows, the part it holds and the one it
/// asked for.
#[derive(Default)]
pub(super) struct Sharp {
    /// What of its picture shows, when not all of it does ([`shown`]).
    pub(super) shown: SharpShown,
    /// The part decoding.
    asked: Option<Asked>,
    /// The part taken, drawn where it covers what shows.
    held: Option<RasterLease>,
    /// Whether the painter may hold the held part: a frame drew it, and no
    /// frame submitted since left it out. Let go, its bytes return only
    /// once the next frame is submitted.
    drawn: bool,
    /// The source assignment a part was refused for good under: it asks for
    /// none again until the next.
    refused: Option<u64>,
}

/// A part asked for: its request, the key it names and the bytes its decode
/// reserves at its peak.
#[derive(Clone, Copy)]
struct Asked {
    request: RequestId,
    key: RasterKey,
    peak_bytes: u64,
}

/// A ready resident part candidate found by [`Images::find_ready_part`].
enum ReadyPart {
    /// Already pinned in another view's `sharp.held`: cloning takes zero
    /// subscriptions and zero extra pinned bytes.
    Held(RasterLease),
    /// A pinned ready entry in the session, a part or an ordinary picture's
    /// decode: sharing it takes no subscription and no bytes.
    Pinned(RasterKey),
    /// A cold ready optional entry in the session cache.
    Cold {
        plan: DecodePlan,
        resident_bytes: u64,
    },
}

/// Steps from the widest part to the narrowest: a quarter, an eighth or none
/// of what shows each side, for a pan.
const MARGINS: [f64; 3] = [0.25, 0.125, 0.];

fn long(p: PixelSize) -> u32 {
    p.width.max(p.height)
}

/// The long side of the decode `key`'s pixels are cut from.
fn cut(key: &RasterKey) -> u32 {
    let c = key.crop;
    long(if c.whole() { key.pixels } else { c.full })
}

/// Whether a part cut at `cut` serves a picture drawn at `side`: no more
/// than 1.25 times as sharp is wanted, and no less than half (the ordinary
/// decode's resize band, `sizing::resize_changes_decode`).
fn in_band(side: u32, cut: u32) -> bool {
    u64::from(side) * 4 <= u64::from(cut) * 5 && u64::from(side) * 2 >= u64::from(cut)
}

/// Refusals that end optional part decoding for the current source assignment.
/// Transient pressure, subscription limits, and budget-dependent size refusals
/// (`TooLarge` after a window shrink) leave the assignment eligible later.
fn permanent_part_refusal(e: Refusal) -> bool {
    !super::passing(e) && !matches!(e, Refusal::SubscriberLimit | Refusal::TooLarge)
}

/// Whether a decode at long side `side` is worth its own beside the ordinary
/// decode, cut at `ordinary`: past the band the ordinary decode is cut
/// again at, or the picture's own pixels (`natural` on its long side),
/// sharper than any ordinary decode of it.
fn sharper(side: u32, ordinary: u32, natural: u32) -> bool {
    side > ordinary && (side >= natural || !in_band(side, ordinary))
}

/// Whether `key`'s pixels hold all that `spans` show.
fn covers(spans: crop::Spans, key: &RasterKey) -> bool {
    let c = key.crop;
    c.whole()
        || crop::shown_in(spans, c.full, 0.).is_some_and(|(x, y, (w, h))| {
            x >= c.x
                && y >= c.y
                && x + w <= c.x + key.pixels.width
                && y + h <= c.y + key.pixels.height
        })
}

/// What of `node`'s picture, of `natural` size, shows where the fractions
/// `shown` of its box show, placed as the painter places it (`Painter::picture`):
/// by its `object-fit` and `object-position` in its content box, clipped to
/// that box; `None` when none or all of the picture shows.
fn shown_spans(
    kernel: &Kernel,
    node: &NodeRef<'_>,
    natural: (u32, u32),
    shown: [f32; 4],
) -> Option<crop::Spans> {
    let size = (node.frame.width, node.frame.height);
    let (left, top, right, bottom) = kernel.resolved_padding(node.key).unwrap_or_default();
    let [bt, br, bb, bl] = node.effective_style().border_widths();
    let (x, y) = (left + bl, top + bt);
    let content = (x, y, size.0 - x - right - br, size.1 - y - bottom - bb);
    let (env, fit) = (kernel.env_of(node.id), crate::paint::object_fit_of(node));
    let drawn = crate::paint::object_fit(natural, fit, &node.style.object_position, content, &env)?;
    crop::shown_span(size, content, drawn, shown).filter(|&s| s != [[0., 1.], [0., 1.]])
}

/// Whether a scroller that may move its rows without a paint is above `node`
/// (`Painter::holds_nested_group`): one that does not zoom.
fn in_rows(kernel: &Kernel, node: &NodeRef<'_>) -> bool {
    let scrolls = |o| matches!(o, Overflow::Scroll | Overflow::Auto);
    let mut above = node.parent;
    while let Some(n) = above.and_then(|id| kernel.node(id)) {
        let (x, y) = crate::paint::effective_overflow(&n);
        if (scrolls(x) || scrolls(y)) && crate::paint::zoom::range(&n).is_none() {
            return true;
        }
        above = n.parent;
    }
    false
}

/// What of view `v`'s picture shows where `shown` says what of its box shows
/// (`order::Placement::shown`), once its header names its natural size.
pub(super) fn shown(
    kernel: &Kernel,
    node: &NodeRef<'_>,
    v: &View,
    shown: super::order::Shown,
) -> SharpShown {
    if !v.displayed {
        return SharpShown::None;
    }
    match shown {
        super::order::Shown::None => SharpShown::None,
        super::order::Shown::Stale => SharpShown::Stale,
        super::order::Shown::Box(shown) => {
            let header = v.cached_header.map(|(_, h)| h).or_else(|| {
                match v.source_id.as_ref().and_then(|s| s.prepared_if_live()) {
                    Some(Prepared::Ready(h)) => Some(h),
                    _ => None,
                }
            });
            let Some(h) = header else {
                return SharpShown::None;
            };
            let n = h.metadata.natural;
            match shown_spans(kernel, node, (n.width, n.height), shown) {
                // In a list's rows it is drawn from its ordinary decode where
                // one that fits serves it, though a smaller one is all there
                // are bytes for: a scroller over a part opens no row group
                // (`Painter::group_can_move`), so the list would move only
                // as fast as it paints.
                Some(_)
                    if drawn_long(h, v) <= sizing::MAX_ORDINARY_SIDE && in_rows(kernel, node) =>
                {
                    SharpShown::None
                }
                Some(spans) => SharpShown::Part(n, spans),
                None => SharpShown::None,
            }
        }
    }
}

/// The long side `v`'s picture is drawn at, up to its own pixels.
fn drawn_long(h: Header, v: &View) -> u32 {
    let n = h.metadata.natural;
    let drawn = sizing::drawn_size(h, v.desired, v.object_fit, v.scale);
    let long = f64::from(n.width.max(n.height));
    // The long side at which an axis of `axis` pixels is drawn `at` long.
    let at = |at: f64, axis: u32| at * long / f64::from(axis);
    let drawn = at(f64::from(drawn.0), n.width).max(at(f64::from(drawn.1), n.height));
    drawn.min(long).ceil().max(1.) as u32
}

/// What of `v`'s picture shows and the long side it is drawn at, up to its
/// own pixels and to what keeps what shows within `max_side` a side; `None`
/// for a picture whose spans do not match its natural size or drawn no larger
/// than its ordinary decode, `ordinary` pixels on its long side.
fn wanted(h: Header, v: &View, ordinary: u32, max_side: u32) -> Option<(crop::Spans, u32)> {
    let SharpShown::Part(natural, spans) = v.sharp.shown else {
        return None;
    };
    let n = h.metadata.natural;
    // Spans found for another picture are not this one's.
    if natural != n {
        return None;
    }
    let drawn = drawn_long(h, v);
    // Cut at the size it is drawn, what shows and the pixels sampling reads
    // past it (where the picture has them) may fit within `max_side` as they
    // are. Otherwise the largest size that fits is estimated, and `fitted`
    // checks it.
    let (width, height) = sizing::at_side(n, drawn);
    let whole = PixelSize { width, height };
    let size = crop::shown_in(spans, whole, 0.).map_or((width, height), |p| p.2);
    let side = if size.0 <= max_side && size.1 <= max_side {
        drawn
    } else {
        let long = f64::from(long(n));
        let at = |at: f64, axis: u32| at * long / f64::from(axis);
        // What shows spans `share` of an axis of `axis` pixels: at a long
        // side of `long * room / (axis * share)` it is `room` pixels, beside
        // the two sampling pixels each side and one of rounding.
        let room = f64::from(max_side.saturating_sub(5));
        let within = |[a, b]: [f64; 2], axis: u32| at(room, axis) / (b - a);
        let fits = within(spans[0], n.width).min(within(spans[1], n.height));
        f64::from(drawn).min(fits.max(1.)) as u32
    };
    (side > ordinary).then_some((spans, side))
}

/// The decode of what `spans` show cut from the picture at the largest long
/// side up to `side`, [`sharper`] than the ordinary decode cut at
/// `ordinary`, that keeps it within `max_side` a side and its peak within
/// `available`, with the widest of [`MARGINS`] that fits.
fn fitted(
    h: Header,
    (spans, side): (crop::Spans, u32),
    ordinary: u32,
    max_side: u32,
    available: u64,
) -> Option<DecodePlan> {
    let natural = h.metadata.natural;
    let mut side = side;
    // Each step is 7/8 of the last, past every subsample a platform decoder
    // snaps to (`DecodePlan::new`), down to the first size no sharper than
    // the ordinary decode. Six steps more than halve a side, so the last
    // of these sees 0, which is never sharper.
    for _ in 0..=u32::BITS * 6 {
        if !sharper(side, ordinary, long(natural)) {
            return None;
        }
        let whole = DecodePlan::new(h, sizing::at_side(natural, side)).ok()?;
        let whole = whole.for_budget(available);
        let part = MARGINS.into_iter().find_map(|margin| {
            let part = match crop::shown_in(spans, whole.pixels, margin) {
                Some((x, y, pixels)) => whole.part(x, y, pixels).ok()?,
                None => whole,
            };
            let p = part.pixels;
            (p.width <= max_side && p.height <= max_side && part.peak_bytes() <= available)
                .then_some(part)
        });
        if part.is_some() {
            return part;
        }
        side = (u64::from(side) * 7 / 8) as u32;
    }
    unreachable!("a search for a part ends at a size no sharper than the ordinary decode")
}

impl Images {
    pub(crate) fn set_max_part_side(&mut self, side: u32) {
        // Android's reader draws a picture as one hardware bitmap, which a
        // GPU with a 4,096-pixel texture side (OpenGL ES 3.0's least) can hold.
        #[cfg(target_os = "android")]
        let side = side.min(4096);
        self.max_part_side = side;
    }

    /// Whether any view holds a decoded part: a frame then paints rather than
    /// moving what the last frame painted (`Presenter::still`), so a newly
    /// taken or off-margin part is evaluated by `show_parts`.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn has_held_part(&self) -> bool {
        (self.views.values()).any(|v| v.sharp.held.is_some())
    }

    /// Whether a part is currently drawn in place of an ordinary decode.
    #[cfg(test)]
    pub(crate) fn shows_part(&self) -> bool {
        (self.views.iter()).any(|(id, v)| self.drawn_part(*id, v).is_some())
    }

    /// The nodes above a picture drawn from its part: a row group of theirs
    /// is not moved without a paint (`Painter::group_can_move`).
    pub(crate) fn part_ancestors(&self, kernel: &Kernel) -> Vec<ViewId> {
        let shown = (self.views.iter()).filter(|(id, v)| self.drawn_part(**id, v).is_some());
        // Bounded by the tree's depth for each.
        (shown.flat_map(|(id, _)| {
            std::iter::successors(kernel.node(*id), |n| kernel.node(n.parent?))
        }))
        .map(|n| n.id)
        .collect()
    }

    fn drawn_part<'a>(&'a self, id: ViewId, v: &'a View) -> Option<&'a Arc<Bitmap>> {
        let part = v.sharp.held.as_ref()?.payload::<Arc<Bitmap>>()?;
        self.bitmaps.get(&id).filter(|b| Arc::ptr_eq(b, part))
    }

    /// Before a paint, the picture in `walk` each part is of: drawn from
    /// the part where the part holds all that shows of it in this frame,
    /// and from its ordinary decode otherwise. `off_grid`: whether a node's
    /// picture is drawn off the box the walk found for it (a filter, a
    /// transform the reader plays, a zoom, a content region or a shared
    /// element above it).
    pub(crate) fn show_parts(
        &mut self,
        kernel: &Kernel,
        walk: &crate::paint::reveal_walk::RevealWalk,
        viewport: (f32, f32),
        off_grid: impl Fn(ViewId) -> bool,
    ) {
        if !self.has_parts() {
            return;
        }
        let ids: Vec<_> = self
            .views
            .iter()
            .filter(|(_, v)| v.sharp.held.is_some() || v.sharp.asked.is_some())
            .map(|(&id, _)| id)
            .collect();
        let max_side = self.max_part_side;
        for id in ids {
            let Some(v) = self.views.get(&id) else {
                continue;
            };
            let (Some(drawn), Some(whole)) = (self.bitmaps.get(&id), v.lease.as_ref()) else {
                continue;
            };
            let Some(ordinary) = whole.payload::<Arc<Bitmap>>() else {
                continue;
            };
            let held_bm = v
                .sharp
                .held
                .as_ref()
                .and_then(|l| l.payload::<Arc<Bitmap>>());
            // What else a view draws (a package's picture) is not its decode's.
            if !(Arc::ptr_eq(drawn, ordinary) || held_bm.is_some_and(|b| Arc::ptr_eq(drawn, b))) {
                continue;
            }
            let off = off_grid(id);
            let whole_key = whole.key();
            let header = match v
                .source_id
                .as_ref()
                .and_then(|s| self.backend.prepared(s.id))
            {
                Some(Prepared::Ready(h)) => Some(h),
                _ => None,
            };
            let live_match = |key: &RasterKey, natural: (u32, u32)| -> bool {
                !off && key.source == whole_key.source
                    && cut(key) > cut(&whole_key)
                    && long(key.pixels) <= max_side
                    && (walk.pictures.iter()).any(|pic| {
                        if !(pic.id == id && pic.on_screen && pic.on_pixel_grid) {
                            return false;
                        }
                        let Some(node) = kernel.node(id) else {
                            return false;
                        };
                        let size = (node.frame.width, node.frame.height);
                        let Some(shown) =
                            super::order::shown_part(pic.rect, pic.clip, viewport, size, pic.zoom)
                        else {
                            return false;
                        };
                        if key.crop.whole() {
                            return true;
                        }
                        shown_spans(kernel, &node, natural, shown)
                            .is_some_and(|spans| covers(spans, key))
                    })
            };
            // A ready incoming decode deferred while placement was stale can
            // swap in here once the live paint walk proves it covers this frame.
            if !self.reveal.in_screenshot {
                if let (Some(asked), Some(h)) = (v.sharp.asked, header) {
                    let n = h.metadata.natural;
                    let side = drawn_long(h, v);
                    let asked_covers = side > cut(&whole_key)
                        && u64::from(side) * 2 >= u64::from(cut(&asked.key))
                        && live_match(&asked.key, (n.width, n.height));
                    let held_key = v.sharp.held.as_ref().map(RasterLease::key);
                    let held_covers = held_key
                        .as_ref()
                        .is_some_and(|k| live_match(k, (n.width, n.height)));
                    let exact = side >= long(n);
                    let serves_side =
                        |k: &RasterKey| in_band(side, cut(k)) && !(exact && cut(k) < side);
                    let upgrades = !held_covers
                        || held_key
                            .as_ref()
                            .is_some_and(|hk| serves_side(&asked.key) && !serves_side(hk));
                    if asked_covers && upgrades {
                        let req = asked.request;
                        let lease = (self.reveal.take_staged(req))
                            .or_else(|| self.backend.session.take_ready(req));
                        if let Some(lease) = lease {
                            self.backend.cancel(req);
                            let v = self.views.get_mut(&id).unwrap();
                            v.sharp.asked = None;
                            if v.sharp.held.take().is_some() && std::mem::take(&mut v.sharp.drawn) {
                                self.reveal.parts_returning = true;
                            }
                            v.sharp.held = Some(lease);
                        }
                    }
                }
            }
            let Some(v) = self.views.get_mut(&id) else {
                continue;
            };
            let Some(part) = v.sharp.held.as_ref() else {
                continue;
            };
            let (Some(drawn), Some(whole)) = (self.bitmaps.get(&id), v.lease.as_ref()) else {
                continue;
            };
            let (key, bitmap) = (part.key(), part.payload::<Arc<Bitmap>>());
            let (Some(bitmap), Some(ordinary)) = (bitmap, whole.payload::<Arc<Bitmap>>()) else {
                continue;
            };
            let shows = live_match(&key, bitmap.natural());
            let chosen = if shows { bitmap } else { ordinary };
            v.sharp.drawn |= shows;
            if !Arc::ptr_eq(drawn, chosen) {
                self.bitmaps.insert(id, chosen.clone());
            }
        }
    }

    /// Once a frame is submitted: which parts it drew. One it did not draw
    /// is drawn by no frame the painter still holds.
    pub(super) fn parts_submitted(&mut self) {
        for (id, v) in &mut self.views {
            let part = (v.sharp.held.as_ref()).and_then(|l| l.payload::<Arc<Bitmap>>());
            let drawn =
                (self.bitmaps.get(id)).is_some_and(|b| part.is_some_and(|p| Arc::ptr_eq(b, p)));
            v.sharp.drawn &= drawn;
        }
    }

    /// Asks for an ordinary picture: a subscription or queue place a part
    /// holds is the picture's first. Whether parts let go for it.
    pub(super) fn request_before_parts(
        &mut self,
        demand: Demand,
    ) -> (Result<RequestId, Refusal>, bool) {
        let asked = self.backend.request(demand, false);
        let let_go = match asked {
            Err(Refusal::SubscriberLimit) => self.let_go_parts(true),
            Err(Refusal::QueueFull) => self.let_go_parts(false),
            _ => false,
        };
        if let_go {
            return (self.backend.request(demand, false), true);
        }
        (asked, false)
    }

    /// Subscribes to a cached entry, letting go of parts first if they hold
    /// the last subscription slot. Whether parts let go for it.
    pub(super) fn request_cached_before_parts(
        &mut self,
        demand: Demand,
    ) -> (Result<RequestId, Refusal>, bool) {
        let asked = self.backend.session.request_cached(demand);
        if asked == Err(Refusal::SubscriberLimit) && self.let_go_parts(true) {
            return (self.backend.session.request_cached(demand), true);
        }
        (asked, false)
    }

    /// Lets go of view `id`'s part, drawing its ordinary decode in its place.
    /// Whether it had one.
    pub(crate) fn let_go_part(&mut self, id: ViewId) -> bool {
        let asked = self.views.get_mut(&id).and_then(|v| v.sharp.asked.take());
        self.cancel_part(asked);
        self.let_go_held(id) || asked.is_some()
    }

    /// Clears view `id`'s part eligibility and releases any queued or held
    /// part (for example, a video whose first frame covered its poster).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn hide_part(&mut self, id: ViewId) {
        if let Some(v) = self.views.get_mut(&id) {
            v.sharp.shown = SharpShown::None;
        }
        self.let_go_part(id);
    }

    /// Whether any view's part placement was marked stale while painted boxes
    /// waited for display acknowledgement.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(crate) fn has_stale_parts(&self) -> bool {
        (self.views.values()).any(|v| matches!(v.sharp.shown, SharpShown::Stale))
    }

    /// Lets go of the part view `id` holds, keeping the one it asked for.
    fn let_go_held(&mut self, id: ViewId) -> bool {
        let Some(v) = self.views.get_mut(&id) else {
            return false;
        };
        let Some(held) = v.sharp.held.take() else {
            return false;
        };
        let part = held.payload::<Arc<Bitmap>>();
        if (self.bitmaps.get(&id)).is_some_and(|b| part.is_some_and(|p| Arc::ptr_eq(b, p))) {
            match v.lease.as_ref().and_then(|l| l.payload::<Arc<Bitmap>>()) {
                Some(ordinary) => self.bitmaps.insert(id, ordinary.clone()),
                None => {
                    self.loaded_dirty = true;
                    self.bitmaps.remove(&id)
                }
            };
        }
        // What a frame drew returns with the next, which this paints.
        if std::mem::take(&mut v.sharp.drawn) {
            self.reveal.parts_returning = true;
            self.posters_changed.push(id);
        }
        true
    }

    fn cancel_part(&mut self, asked: Option<Asked>) {
        if let Some(asked) = asked {
            self.reveal.forget_staged(asked.request);
            self.backend.cancel(asked.request);
        }
    }

    /// Lets go of every part, or, unless `held`, of every part asked for and
    /// not yet taken: what holds a queue place. Whether there were any.
    pub(super) fn let_go_parts(&mut self, held: bool) -> bool {
        #[cfg(test)]
        {
            self.reveal.part_reclaim_scans += 1;
        }
        let ids: Vec<_> = (self.views.iter())
            .filter(|(_, v)| v.sharp.asked.is_some() || (held && v.sharp.held.is_some()))
            .map(|(&id, _)| id)
            .collect();
        if ids.is_empty() {
            return false;
        }
        for id in ids {
            let asked = self.views.get_mut(&id).and_then(|v| v.sharp.asked.take());
            self.cancel_part(asked);
            if held {
                self.let_go_held(id);
            }
        }
        self.backend.notify();
        true
    }

    /// Whether a view holds or asked for a part.
    pub(crate) fn has_parts(&self) -> bool {
        (self.views.values()).any(|v| v.sharp.asked.is_some() || v.sharp.held.is_some())
    }

    #[cfg(test)]
    pub(crate) fn session(&self) -> &exact_raster::RasterSession {
        &self.backend.session
    }

    /// A part asked for and not yet taken: work a settle waits for.
    pub(super) fn parts_pending(&self) -> bool {
        let s = &self.backend.session;
        (self.views.values()).any(|v| {
            v.sharp.asked.is_some_and(|a| match s.status(a.request) {
                Some(Queued | Decoding) => true,
                // A ready part waiting for paint to check stale boxes is already
                // decoded: `wait_images` does not block waiting for a frame.
                Some(Status::Ready) => {
                    !(matches!(v.sharp.shown, SharpShown::Stale) && v.sharp.held.is_some())
                }
                _ => false,
            })
        })
    }

    /// The bytes view `id`'s part, waiting for a worker, reserves once one
    /// takes it.
    fn queued_part(&self, id: ViewId) -> u64 {
        let asked = self.views.get(&id).and_then(|v| v.sharp.asked);
        let s = &self.backend.session;
        (asked.filter(|a| s.status(a.request) == Some(Queued))).map_or(0, |a| a.peak_bytes)
    }

    /// Whether an ordinary picture or a canvas waits for bytes (`Some(true)`)
    /// or was refused a queue place (`Some(false)`), which parts may hold.
    fn pressed(&self) -> Option<bool> {
        let s = &self.backend.session;
        let waits = |r: RequestId| s.status(r) == Some(Status::WaitingBudget);
        let views = (self.views.values()).filter(|v| v.visible && v.displayed && !v.errored);
        let mut canvases = self.canvas_reads.values().filter_map(|r| r.request);
        let (mut bytes, mut queue) = (canvases.any(|(r, _)| waits(r)), false);
        for v in views {
            bytes |= v.request.is_some_and(|(r, _)| waits(r));
            queue |= v.refusal == Some(Refusal::QueueFull);
        }
        (bytes || queue).then_some(bytes)
    }

    /// After a poll's ordinary work: each view's part taken, asked for or let
    /// go. Whether a part let go because an ordinary picture or a canvas
    /// waits, whose bytes return at the next paint.
    pub(super) fn step_parts(&mut self) -> bool {
        let screen = self.screen;
        let mut candidates: Vec<(u64, ViewId)> = Vec::new();
        for (&id, v) in &self.views {
            let needs_step = v.sharp.asked.is_some()
                || v.sharp.held.is_some()
                || match v.sharp.shown {
                    SharpShown::None | SharpShown::Stale => false,
                    SharpShown::Part(_, _) => {
                        self.decode_enabled
                            && v.on_screen
                            && !v.errored
                            && v.sharp.refused != Some(v.assignment)
                            && v.rendering == ImageRendering::Auto
                            && v.scale > 0.
                            && v.lease.as_ref().is_some_and(|l| {
                                let k = l.key();
                                v.source_id.as_ref().is_some_and(|s| {
                                    k.source == s.id
                                        && v.cached_header
                                            .filter(|(cid, _)| *cid == s.id)
                                            .map(|(_, h)| h)
                                            .or_else(|| match s.prepared_if_live() {
                                                Some(Prepared::Ready(h)) => Some(h),
                                                _ => None,
                                            })
                                            .is_some_and(|h| {
                                                !h.is_svg()
                                                    && !h.animated
                                                    && drawn_long(h, v) > cut(&k)
                                            })
                                })
                            })
                    }
                };
            if needs_step {
                let urgent = v.on_screen
                    && screen.0 > 0.
                    && v.box_pixels.0 >= screen.0 * 0.9
                    && v.box_pixels.1 >= screen.1 * 0.5;
                let ord = if v.visible && v.displayed && !v.no_destination {
                    v.packed_order(urgent)
                } else {
                    super::order::PACKED_UNPLACED
                };
                candidates.push((ord, id));
            }
        }
        if candidates.is_empty() {
            return false;
        }
        candidates.sort_unstable();
        let pressed = self.pressed();
        if let Some(bytes) = pressed {
            let let_go = self.let_go_parts(bytes);
            if bytes {
                return let_go;
            }
        }
        // Track unclamped bytes already committed to decodes in flight and
        // queued parts so cancelling or replacing one view's queued part never
        // fabricates headroom past `reserved_bytes` or `parts_returning`.
        let s = &self.backend.session;
        let queued: u64 = candidates.iter().map(|&(_, id)| self.queued_part(id)).sum();
        let mut used = s.stats().reserved_bytes.saturating_add(queued);
        let blocked = pressed.is_some();
        let asked = |i: &Self, id| (i.views.get(&id)?.sharp.asked).map(|a| a.request);
        for (_, id) in candidates {
            // Its part waiting for a worker is its own to keep or replace.
            let (own, before) = (self.queued_part(id), asked(self, id));
            used = used.saturating_sub(own);
            let spent = match self.step_part(id, used, blocked) {
                Some(bytes) => bytes,
                None if asked(self, id) == before => own,
                None => 0,
            };
            used = used.saturating_add(spent);
        }
        false
    }

    /// A ready resident decode (another view's part, or one the session
    /// shares, `RasterSession::shareable`) that satisfies `accept`, whose
    /// resident bytes fit the session's current budget, and — when cold —
    /// is permitted by `can_pin_cold` and fits within `potential - used`.
    /// Picks the sharpest match, preferring held over pinned over cold on tie.
    #[allow(clippy::too_many_arguments)]
    fn find_ready_part(
        &self,
        id: ViewId,
        source: u64,
        h: Header,
        accept: &dyn Fn(&RasterKey) -> bool,
        used: u64,
        can_pin_cold: bool,
        potential: u64,
    ) -> Option<ReadyPart> {
        enum Candidate<'a> {
            Held(&'a RasterLease),
            Pinned(RasterKey),
            Cold {
                plan: DecodePlan,
                resident_bytes: u64,
            },
        }
        let budget = self.backend.session.budget();
        let cold_room = potential.saturating_sub(used);
        let mut best: Option<(u32, u8, Candidate<'_>)> = None;
        let mut consider = |rank: (u32, u8), cand| {
            if best.as_ref().is_none_or(|b| rank > (b.0, b.1)) {
                best = Some((rank.0, rank.1, cand));
            }
        };
        for (&other, o) in &self.views {
            if other == id {
                continue;
            }
            let Some(lease) = o.sharp.held.as_ref() else {
                continue;
            };
            let k = lease.key();
            if k.source == source
                && k.generation == self.generation
                && lease.resident_bytes() <= budget
                && accept(&k)
            {
                consider((cut(&k), 2), Candidate::Held(lease));
            }
        }
        for (k, resident_bytes, pinned) in
            self.backend
                .session
                .shareable(source, self.generation, accept)
        {
            if resident_bytes > budget {
                continue;
            }
            if pinned {
                consider((cut(&k), 1), Candidate::Pinned(k));
            } else if can_pin_cold && resident_bytes <= cold_room {
                if let Ok(plan) = DecodePlan::of_key(h, &k) {
                    consider(
                        (cut(&k), 0),
                        Candidate::Cold {
                            plan,
                            resident_bytes,
                        },
                    );
                }
            }
        }
        best.map(|(_, _, cand)| match cand {
            Candidate::Held(lease) => ReadyPart::Held(lease.clone()),
            Candidate::Pinned(key) => ReadyPart::Pinned(key),
            Candidate::Cold {
                plan,
                resident_bytes,
            } => ReadyPart::Cold {
                plan,
                resident_bytes,
            },
        })
    }

    /// Attempts to attach to a ready candidate from [`Self::find_ready_part`]
    /// without queuing a decode or clearing its `optional` status. Sharing an
    /// already-pinned crop clones its lease directly (zero subscriptions, zero
    /// extra pinned bytes). Returns `Some(spent)` when handled (taken with
    /// `Some(0)`, or deferred while a dropped drawn part returns with `None`),
    /// or `None` if the entry was evicted or transiently refused before
    /// dropping `held`.
    fn take_ready_part(
        &mut self,
        id: ViewId,
        h: Header,
        ready: ReadyPart,
        used: u64,
        mut unheld: u64,
        held_shared: bool,
    ) -> Option<Option<u64>> {
        let lease = match ready {
            ReadyPart::Held(lease) => lease,
            ReadyPart::Pinned(key) => self.backend.session.pin_ready(key)?,
            ReadyPart::Cold {
                plan,
                resident_bytes,
            } => {
                let room =
                    |s: &exact_raster::RasterSession| s.stats().subscriptions < SUBSCRIPTIONS;
                let has_asked = self.views.get(&id).is_some_and(|v| v.sharp.asked.is_some());
                let mut dropped_held = false;
                if (!has_asked && !room(&self.backend.session))
                    || resident_bytes > unheld.saturating_sub(used)
                {
                    if held_shared || !self.let_go_held(id) || self.reveal.parts_returning {
                        return Some(None);
                    }
                    dropped_held = true;
                    unheld = self.backend.session.unheld_bytes();
                    if (!has_asked && !room(&self.backend.session))
                        || resident_bytes > unheld.saturating_sub(used)
                    {
                        return Some(None);
                    }
                }
                let asked = self.views.get_mut(&id)?.sharp.asked.take();
                self.cancel_part(asked);
                return match self.ask_part_inner(id, h, plan, true) {
                    Ok(spent) => Some(Some(spent)),
                    Err(_) if dropped_held => Some(None),
                    Err(_) => None,
                };
            }
        };
        let asked = self.views.get_mut(&id)?.sharp.asked.take();
        self.cancel_part(asked);
        self.let_go_held(id);
        let v = self.views.get_mut(&id).expect("a view takes its part");
        v.sharp.held = Some(lease);
        self.posters_changed.push(id);
        Some(Some(0))
    }

    /// Retires an incoming ask that no longer covers current placement without
    /// disturbing `v.sharp.held`. A completed decode stays in the cold cache.
    fn drop_unusable_asked(&mut self, id: ViewId) {
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        let Some(Asked { request, .. }) = v.sharp.asked.take() else {
            return;
        };
        let lease = self.reveal.take_staged(request);
        if lease.is_none() {
            if let Some(Status::Failed(e)) = self.backend.session.status(request) {
                if permanent_part_refusal(e) {
                    v.sharp.refused = Some(v.assignment);
                }
            }
        }
        drop(lease);
        self.backend.cancel(request);
    }

    /// Takes, keeps, asks for or lets go of view `id`'s part. `used`: bytes
    /// already committed to decodes in flight and other views' queued parts;
    /// `blocked`: an ordinary picture has no queue place. Returns the bytes a
    /// newly queued part commits (0 if taken immediately, `None` if nothing
    /// new was asked).
    fn step_part(&mut self, id: ViewId, used: u64, blocked: bool) -> Option<u64> {
        let v = self.views.get(&id)?;
        let source = v.source_id.as_ref().map(|source| source.id);
        // A part of the source the view showed before goes with it, and does
        // not refuse parts of this one by failing.
        let stale = |key: RasterKey| Some(key.source) != source;
        if v.sharp.asked.is_some_and(|a| stale(a.key))
            || v.sharp.held.as_ref().is_some_and(|l| stale(l.key()))
        {
            self.let_go_part(id);
        }
        let v = &self.views[&id];
        let ordinary =
            (v.lease.as_ref().map(RasterLease::key)).filter(|k| Some(k.source) == source);
        let header = v
            .cached_header
            .filter(|(cid, _)| Some(*cid) == source)
            .map(|(_, h)| h)
            .or_else(|| {
                match v
                    .source_id
                    .as_ref()
                    .and_then(|source| source.prepared_if_live())
                {
                    Some(Prepared::Ready(header)) => Some(header),
                    _ => None,
                }
            });
        // (`on_screen` is of a displayed view.)
        let refused = v.sharp.refused == Some(v.assignment);
        let shows = self.decode_enabled
            && (v.on_screen || (v.displayed && matches!(v.sharp.shown, SharpShown::Stale)))
            && !v.errored
            && !refused;
        let max_side = self.max_part_side;
        let Some((h, ordinary)) = shows
            .then_some((header, ordinary))
            .and_then(|(h, k)| Some((h?, cut(&k?))))
        else {
            self.let_go_part(id);
            return None;
        };
        let still = v.rendering == ImageRendering::Auto && !h.is_svg() && !h.animated;
        let n = h.metadata.natural;
        if !(*sizing::PARTS && still && v.scale > 0. && n.width > 0 && n.height > 0) {
            self.let_go_part(id);
            return None;
        }
        // Boxes are from before a layout commit, scroll, or resize: keep a held
        // part that still fits the new size until the paint walk or frame
        // acknowledgement checks coverage, and defer swapping over a held lease.
        if matches!(v.sharp.shown, SharpShown::Stale) {
            let side = drawn_long(h, v);
            if side <= ordinary {
                self.let_go_part(id);
            } else {
                if v.sharp.held.as_ref().is_some_and(|l| {
                    let k = l.key();
                    cut(&k) <= ordinary
                        || u64::from(side) * 2 < u64::from(cut(&k))
                        || long(k.pixels) > max_side
                }) {
                    self.let_go_held(id);
                }
                if self.views[&id].sharp.asked.is_some_and(|a| {
                    cut(&a.key) <= ordinary
                        || u64::from(side) * 2 < u64::from(cut(&a.key))
                        || long(a.key.pixels) > max_side
                }) {
                    self.drop_unusable_asked(id);
                }
                if self.views[&id].sharp.held.is_none() {
                    self.take_part(id);
                }
            }
            return None;
        }
        let Some(want) = wanted(h, v, ordinary, max_side) else {
            self.let_go_part(id);
            return None;
        };
        let exact_want = want.1 >= long(n);
        let usable_key = |key: &RasterKey| {
            covers(want.0, key)
                && long(key.pixels) <= max_side
                && cut(key) > ordinary
                && u64::from(want.1) * 2 >= u64::from(cut(key))
        };
        let serves_at_side = |key: &RasterKey, side: u32, exact: bool| {
            usable_key(key)
                && u64::from(side) * 4 <= u64::from(cut(key)) * 5
                && !(exact && cut(key) < side)
        };
        let serves_want_exact = |key: &RasterKey| serves_at_side(key, want.1, exact_want);
        if v.sharp
            .held
            .as_ref()
            .is_some_and(|l| serves_want_exact(&l.key()))
        {
            let asked = self.views.get_mut(&id)?.sharp.asked.take();
            self.cancel_part(asked);
            return None;
        }
        // Check an incoming decode against live placement before replacing a
        // held lease: a late pan decode outside what shows must not evict a
        // held crop that still covers the screen.
        if let Some(a) = v.sharp.asked {
            let held_usable = v
                .sharp
                .held
                .as_ref()
                .map(RasterLease::key)
                .filter(usable_key);
            if usable_key(&a.key) && held_usable.is_none_or(|hk| cut(&a.key) >= cut(&hk)) {
                self.take_part(id);
            } else {
                self.drop_unusable_asked(id);
            }
        }
        let v = &self.views[&id];
        if v.sharp.refused == Some(v.assignment) {
            self.let_go_part(id);
            return None;
        }
        let held = v.sharp.held.as_ref();
        let held_key = held.map(RasterLease::key);
        if held_key.as_ref().is_some_and(serves_want_exact) {
            let asked = self.views.get_mut(&id)?.sharp.asked.take();
            self.cancel_part(asked);
            return None;
        }
        let usable = held_key.as_ref().is_some_and(usable_key);
        if !usable {
            self.let_go_held(id);
        }
        // Never match a dropped lease against `serves_want` or `serves_target`.
        let held_key = usable.then_some(held_key).flatten();
        let held_shared = self.views[&id]
            .sharp
            .held
            .as_ref()
            .is_some_and(RasterLease::is_shared);
        let held_bytes = if held_key.is_none() || held_shared {
            0
        } else {
            self.views[&id]
                .sharp
                .held
                .as_ref()
                .map_or(0, RasterLease::resident_bytes)
        };
        debug_assert!(usable || (held_key.is_none() && !held_shared && held_bytes == 0));
        let (mut unheld, potential) = self.backend.session.unheld_bytes_releasing(held_bytes);
        debug_assert!(unheld <= potential);
        let cold_eligible = |i: &Self| {
            !blocked
                && !i.reveal.parts_returning
                && (i.backend.session.stats().subscriptions < SUBSCRIPTIONS
                    || i.views[&id].sharp.asked.is_some()
                    || (held_key.is_some() && !held_shared))
        };
        // Check resident decodes (pinned ones and cold optional ones) at the
        // wanted resolution before budgeting a new decode.
        if let Some(source) = source {
            if let Some(ready) = self.find_ready_part(
                id,
                source,
                h,
                &serves_want_exact,
                used,
                cold_eligible(self),
                potential,
            ) {
                if let Some(spent) = self.take_ready_part(id, h, ready, used, unheld, held_shared) {
                    return spent;
                }
            }
        }
        let plan = fitted(h, want, ordinary, max_side, potential);
        let target = plan.as_ref().map_or(want.1, |p| long(p.full()));
        let exact = plan.as_ref().is_some_and(|p| long(p.full()) >= long(n));
        let serves_want = |key: &RasterKey| serves_at_side(key, want.1, exact);
        // `usable_key` enforces the `2 * want.1 >= cut(key)` ceiling against
        // the drawn size `want.1` rather than the budget-shrunk `target`, so a
        // sharp held crop is never dropped for a coarser decode.
        let serves_target = |key: &RasterKey| serves_at_side(key, target, exact);
        if held_key.as_ref().is_some_and(serves_want) {
            let asked = self.views.get_mut(&id)?.sharp.asked.take();
            self.cancel_part(asked);
            return None;
        }
        if let Some(source) = source.filter(|_| exact_want && !exact) {
            if let Some(ready) = self.find_ready_part(
                id,
                source,
                h,
                &serves_want,
                used,
                cold_eligible(self),
                potential,
            ) {
                if let Some(spent) = self.take_ready_part(id, h, ready, used, unheld, held_shared) {
                    return spent;
                }
            }
        }
        let (held_serves, asked) = (
            held_key.as_ref().is_some_and(serves_target),
            self.views[&id].sharp.asked,
        );
        if held_serves || asked.is_some_and(|a| serves_want(&a.key) || serves_target(&a.key)) {
            if held_serves {
                let asked = self.views.get_mut(&id)?.sharp.asked.take();
                self.cancel_part(asked);
            }
            return None;
        }
        // What it asked for serves no more: its bytes go to the next.
        let asked = self.views.get_mut(&id)?.sharp.asked.take();
        self.cancel_part(asked);
        if let Some(source) = source {
            if let Some(ready) = self.find_ready_part(
                id,
                source,
                h,
                &serves_target,
                used,
                cold_eligible(self),
                potential,
            ) {
                if let Some(spent) = self.take_ready_part(id, h, ready, used, unheld, held_shared) {
                    return spent;
                }
            }
        }
        let plan = plan?;
        if blocked || self.reveal.parts_returning {
            return None;
        }
        if plan.peak_bytes() > potential.saturating_sub(used) {
            // Decodes in flight hold what it needs: asked now, it would wait
            // for bytes. Each decode's end polls again.
            return None;
        }
        let room = |s: &exact_raster::RasterSession| s.stats().subscriptions < SUBSCRIPTIONS;
        if !room(&self.backend.session) || plan.peak_bytes() > unheld.saturating_sub(used) {
            // A held part's bytes return at once, or, drawn, with the next
            // frame, which polls again. Releasing a shared lease frees neither
            // bytes nor a subscription.
            if held_shared || !self.let_go_held(id) || self.reveal.parts_returning {
                return None;
            }
            unheld = self.backend.session.unheld_bytes();
            if !room(&self.backend.session) || plan.peak_bytes() > unheld.saturating_sub(used) {
                return None;
            }
        }
        self.ask_part(id, h, plan)
    }

    /// Takes view `id`'s part once it is decoded, or ends the ask where it
    /// waits for bytes or fails.
    fn take_part(&mut self, id: ViewId) {
        let Some(v) = self.views.get_mut(&id) else {
            return;
        };
        let Some(Asked { request, .. }) = v.sharp.asked else {
            return;
        };
        let s = &self.backend.session;
        let mut lease = (self.reveal.take_staged(request)).or_else(|| s.take_ready(request));
        let status = lease.is_none().then(|| s.status(request)).flatten();
        if lease.is_none() && status == Some(Status::Ready) {
            lease = s.take_ready(request);
        }
        if lease.is_none() && matches!(status, Some(Queued | Decoding)) {
            return;
        }
        // A part never waits for bytes; one that cannot be decoded ends
        // parts for this assignment.
        if let Some(Status::Failed(e)) = status.filter(|_| lease.is_none()) {
            if permanent_part_refusal(e) {
                v.sharp.refused = Some(v.assignment);
            }
        }
        self.backend.cancel(request);
        v.sharp.asked = None;
        if let Some(lease) = lease {
            // The part it replaces goes from the picture first.
            self.let_go_held(id);
            let v = self.views.get_mut(&id).expect("a view takes its part");
            v.sharp.held = Some(lease);
            self.posters_changed.push(id);
        }
    }

    /// Asks for `plan` as view `id`'s part. One decoded already (cached, or
    /// another view's) is taken at once (returning `Some(0)` because
    /// `unheld_bytes` already reflects its pinned bytes); one queued for a
    /// worker returns its peak bytes.
    fn ask_part(&mut self, id: ViewId, h: Header, plan: DecodePlan) -> Option<u64> {
        self.ask_part_inner(id, h, plan, false).ok()
    }

    fn ask_part_inner(
        &mut self,
        id: ViewId,
        h: Header,
        plan: DecodePlan,
        cached_only: bool,
    ) -> Result<u64, Refusal> {
        let v = self.views.get_mut(&id).expect("a view asks for its part");
        let source = v.source_id.as_ref().expect("a part of a source").id;
        let demand = Demand {
            view: ViewKey {
                view: v.key.view,
                generation: self.part_generation,
            },
            key: RasterKey {
                source,
                generation: self.generation,
                pixels: plan.pixels,
                variant: plan.storage(),
                crop: plan.crop,
            },
            metadata: h.metadata,
            cost: plan.cost,
            // After every picture on screen, before those off it.
            priority: Priority::Visible,
            rank: super::order::RANK_ON_SCREEN_MAX,
        };
        assert!(
            v.sharp.asked.is_none(),
            "a view asks for one part at a time"
        );
        let asked = if cached_only {
            self.backend.request_cached_part(demand)
        } else {
            self.backend.request_part(demand)
        };
        match asked {
            Ok(request) => {
                let peak_bytes = plan.peak_bytes();
                v.sharp.asked = Some(Asked {
                    request,
                    key: demand.key,
                    peak_bytes,
                });
                self.take_part(id);
                Ok(if self.views[&id].sharp.asked.is_some() {
                    peak_bytes
                } else {
                    0
                })
            }
            Err(e) => {
                if permanent_part_refusal(e) {
                    v.sharp.refused = Some(v.assignment);
                }
                Err(e)
            }
        }
    }
}

#[cfg(test)]
#[path = "parts_tests.rs"]
mod tests;
