//! Pictures of a package's `img` scheme (LLP 1133.019 D2, D11 item 1): a
//! source such as `photos:<id>` is never a file. Each image node that shows
//! one is asked of the package's implementation at its box's device pixels
//! and fit, through admission ([`Images::package_asks`] is the outbox the
//! presenter admits and sends); the answer is a decoded picture, charged to
//! the session's raster budget like any decode, or a failure, which empties
//! the box. An implementation may announce a picture changed (it is asked
//! again) or revoke it (every box showing it is emptied, and no later reply
//! to it draws).
use super::{Bitmap, Images, Report};
use exact_kernel::{ObjectFit, ViewId};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Globally monotonic package-picture tickets so an older generation's shell
/// reply can never collide with a replacement store's ticket (LLP 1145 D5).
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

/// One picture to ask for: the presenter admits it, then sends it.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    /// What [`Images::package_answer`] names the answer by.
    pub ticket: u64,
    /// The `img` source, such as `photos:<id>`.
    pub source: String,
    /// The box's device pixels.
    pub width: u32,
    /// The box's device pixels.
    pub height: u32,
    /// `object-fit`'s word: what the implementation draws the picture for.
    pub fit: &'static str,
}

/// Why a package picture ask did not return pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageError {
    /// Permanent implementation failure (`NotFoundError`, decode failure, JSON error).
    Failed(String),
    /// Admission denied (or no shell serves pictures): clears the box, retries
    /// after a later commit, and delivers `error` at most once for this assignment.
    Refused(String),
    /// Retryable shell cancellation with no answer: retries after a later commit
    /// without clearing shown pixels or delivering `error` (LLP 1145 D5).
    Cancelled,
}

/// A decoded package picture with its natural dimensions (layout units)
/// carried apart from the answer's pixel dimensions.
pub struct PackagePicture {
    /// Decoded premultiplied RGBA pixels.
    pub pixels: tiny_skia::Pixmap,
    /// Upright natural dimensions in layout units, when known apart from `pixels`.
    pub natural: Option<(u32, u32)>,
}

impl From<tiny_skia::Pixmap> for PackagePicture {
    fn from(pixels: tiny_skia::Pixmap) -> Self {
        Self {
            pixels,
            natural: None,
        }
    }
}

/// Where a view's package picture is.
#[derive(Debug, Default)]
struct Wanted {
    source: String,
    /// The device pixels asked for last.
    asked: (u32, u32),
    /// The device pixels the picture shown was asked at.
    showing: (u32, u32),
    /// Natural size carried apart from zoomed/downsampled answer pixels.
    natural: Option<(u32, u32)>,
    /// Resting zoom factor the in-flight ask was sized at.
    ask_zoom: f32,
    /// The ask in flight, whose answer alone is taken.
    ticket: Option<u64>,
    /// A picture is shown.
    shown: bool,
    /// The implementation failed or revoked it: not asked again until the
    /// source changes or is announced.
    failed: bool,
    /// Explicit revocation already applied to this assignment: repeated
    /// revocations are idempotent (LLP 1133.019 D2).
    revoked: bool,
    /// Admission refused it: asked again after the next commit, by which
    /// the app may have been granted it or the implementation bound.
    refused: bool,
    /// The shell cancelled the ask with no answer: asked again after the next
    /// commit without releasing fragment anchoring or emitting `error`.
    cancelled: bool,
    /// Whether the last sync saw this view displayed and visible.
    visible: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Pictures {
    /// The schemes packages serve (`photos`), as the plan declares them.
    schemes: Vec<String>,
    views: BTreeMap<ViewId, Wanted>,
    asks: Vec<Ask>,
    /// Tickets retired since the presenter last drained them, so queued or
    /// waiting shell requests are suppressed or released (LLP 1145 D5).
    retired: Vec<u64>,
    /// The kernel epoch of the last sync: a commit since lets refusals and
    /// cancellations be asked again.
    epoch: Option<u64>,
}

fn fit_word(fit: ObjectFit) -> &'static str {
    match fit {
        ObjectFit::Contain => "contain",
        ObjectFit::Cover => "cover",
        ObjectFit::Fill => "fill",
        ObjectFit::None => "none",
        ObjectFit::ScaleDown => "scale-down",
    }
}

/// Cap a package picture ask to the ordinary decode side cap and session budget,
/// keeping its aspect ratio so a high resting zoom never asks past the raster cap.
fn cap_ask(desired: (f32, f32), max_side: u32, max_bytes: u64) -> (u32, u32) {
    let side = max_side.max(1);
    let mut w = f64::from(desired.0).max(1.0);
    let mut h = f64::from(desired.1).max(1.0);
    let long = w.max(h);
    if long > f64::from(side) {
        let s = f64::from(side) / long;
        w *= s;
        h *= s;
    }
    let max_pixels = (max_bytes / 4).max(1) as f64;
    let mut pw = (w.ceil() as u32).clamp(1, side);
    let mut ph = (h.ceil() as u32).clamp(1, side);
    let area = f64::from(pw) * f64::from(ph);
    if area > max_pixels {
        let s = (max_pixels / area).sqrt();
        pw = ((f64::from(pw) * s).floor() as u32).clamp(1, side);
        ph = ((f64::from(ph) * s).floor() as u32).clamp(1, side);
    }
    (pw, ph)
}

impl Pictures {
    /// Whether `source` is of a package's scheme.
    pub(crate) fn serves(&self, source: &str) -> bool {
        source
            .split_once(':')
            .is_some_and(|(scheme, _)| self.schemes.iter().any(|s| s == scheme))
    }

    /// A sync at kernel `epoch` began.
    pub(super) fn begin(&mut self, epoch: u64) {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            for w in self.views.values_mut() {
                w.refused = false;
                w.cancelled = false;
            }
        }
    }

    /// View `id` shows `source` in a box of `desired` device pixels at resting
    /// `zoom` and `fit`: asked for when it shows and has no picture, or a
    /// picture much smaller than the capped target now is.
    pub(super) fn want(
        &mut self,
        id: ViewId,
        source: &str,
        desired: (f32, f32),
        zoom: f32,
        fit: ObjectFit,
        visible: bool,
        budget: u64,
    ) {
        let w = self.views.entry(id).or_default();
        let changed = w.source != source;
        if changed {
            if let Some(old) = w.ticket.take() {
                self.asks.retain(|a| a.ticket != old);
                self.retired.push(old);
            }
            *w = Wanted {
                source: source.to_owned(),
                ..Wanted::default()
            };
        }
        w.visible = visible;
        if !visible {
            if let Some(old) = w.ticket.take() {
                self.asks.retain(|a| a.ticket != old);
                self.retired.push(old);
                w.asked = w.showing;
            }
            return;
        }
        let pixels = cap_ask(desired, super::sizing::MAX_ORDINARY_SIDE, budget);
        let grown = w.shown && (pixels.0 > w.asked.0 * 3 / 2 || pixels.1 > w.asked.1 * 3 / 2);
        if w.ticket.is_none() && !w.failed && !w.refused && !w.cancelled && (!w.shown || grown) {
            let ticket = NEXT_TICKET.fetch_add(1, Ordering::Relaxed);
            w.ticket = Some(ticket);
            w.asked = pixels;
            w.ask_zoom = if zoom.is_finite() && zoom > 0.0 {
                zoom
            } else {
                1.0
            };
            self.asks.push(Ask {
                ticket,
                source: source.to_owned(),
                width: pixels.0,
                height: pixels.1,
                fit: fit_word(fit),
            });
        }
    }

    pub(super) fn forget(&mut self, id: ViewId) {
        if let Some(w) = self.views.remove(&id) {
            if let Some(old) = w.ticket {
                self.asks.retain(|a| a.ticket != old);
                self.retired.push(old);
            }
        }
    }

    /// Whether shown view `id` awaits its first drawable package picture
    /// (for fragment anchoring, LLP 1145 D5).
    pub(super) fn awaits_first_draw(&self, id: ViewId, source: &str) -> bool {
        self.views
            .get(&id)
            .is_some_and(|w| w.source == source && w.visible && !w.shown && !w.failed && !w.refused)
    }

    /// No view and nothing asked, the schemes kept: a reset generation's.
    pub(super) fn reset(self) -> Self {
        Self {
            schemes: self.schemes,
            ..Self::default()
        }
    }

    /// A replacement generation serves the schemes this one did.
    pub(super) fn inherit(&mut self, from: &Pictures) {
        self.schemes = from.schemes.clone();
    }
}

impl Images {
    /// The schemes packages serve here, from the plan's interfaces.
    pub fn set_package_schemes(&mut self, schemes: Vec<String>) {
        self.package.schemes = schemes;
    }

    /// The pictures to ask for since the last call.
    pub fn package_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.package.asks)
    }

    /// Package ask tickets retired by hide, replacement, removal, or revocation
    /// since the presenter last drained them (LLP 1145 D5).
    pub(crate) fn take_retired_package_tickets(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.package.retired)
    }

    /// Ask `ticket`'s answer: the picture, RGBA premultiplied, or why not.
    pub fn package_answer(
        &mut self,
        ticket: u64,
        answer: Result<tiny_skia::Pixmap, PackageError>,
    ) -> Vec<Report> {
        self.package_answer_sized(ticket, answer.map(PackagePicture::from))
    }

    /// Ask `ticket`'s answer with optional natural dimensions carried apart from
    /// the returned raster pixels.
    pub fn package_answer_sized(
        &mut self,
        ticket: u64,
        answer: Result<PackagePicture, PackageError>,
    ) -> Vec<Report> {
        let Some((&id, w)) =
            (self.package.views.iter_mut()).find(|(_, w)| w.ticket == Some(ticket))
        else {
            return Vec::new();
        };
        w.ticket = None;
        if self.views.get(&id).is_some_and(|v| v.source != w.source) {
            return Vec::new();
        }
        let can_show = w.visible && self.views.get(&id).is_none_or(|v| v.displayed && v.visible);
        match answer {
            Ok(PackagePicture {
                pixels,
                natural: given_natural,
            }) => {
                if !can_show {
                    w.asked = w.showing;
                    return Vec::new();
                }
                let pixel_size = (pixels.width(), pixels.height());
                let bytes = u64::from(pixel_size.0) * u64::from(pixel_size.1) * 4;
                let charge = match self
                    .backend
                    .session
                    .reserve_allocation(bytes)
                    .and_then(|reservation| reservation.commit(bytes))
                {
                    Ok(charge) => charge,
                    Err(refusal) if !super::passing(refusal) => {
                        w.refused = false;
                        w.cancelled = false;
                        w.failed = true;
                        w.shown = false;
                        self.loaded_dirty |= self.bitmaps.remove(&id).is_some();
                        let budget = (refusal == exact_raster::Refusal::TooLarge)
                            .then(|| (bytes, self.backend.session.budget()));
                        if let Some(view) = self.views.get_mut(&id) {
                            view.kernel_sized = false;
                            view.size_reported = false;
                            view.displayed_source.clear();
                            self.journal.settle(
                                &mut self.load_events,
                                id,
                                view,
                                refusal,
                                budget,
                                None,
                            );
                        } else {
                            let reason = super::journal::refusal_reason(refusal, budget);
                            self.journal.note(&w.source, &reason);
                        }
                        self.sync_loaded();
                        return vec![(id, None)];
                    }
                    // No room in the budget now: asked again at a later sync, at the
                    // size shown being the one satisfied, so a growth is asked again too.
                    Err(_) => {
                        w.asked = w.showing;
                        return Vec::new();
                    }
                };
                let natural = if let Some((nw, nh)) = given_natural.filter(|&(w, h)| w > 0 && h > 0)
                {
                    (nw, nh)
                } else if w.ask_zoom > 1.0 {
                    w.natural.unwrap_or((
                        (pixel_size.0 as f32 / w.ask_zoom).round().max(1.0) as u32,
                        (pixel_size.1 as f32 / w.ask_zoom).round().max(1.0) as u32,
                    ))
                } else {
                    pixel_size
                };
                w.natural = Some(natural);
                w.shown = true;
                w.showing = w.asked;
                self.bitmaps
                    .insert(id, Arc::new(Bitmap::decoded(pixels, natural, charge)));
                self.loaded_dirty = true;
                if let Some(view) = self.views.get_mut(&id) {
                    view.kernel_sized = true;
                    view.size_reported = true;
                    view.displayed_source = view.source.clone();
                    self.load_events.extend(view.settle(id, None));
                }
                self.sync_loaded();
                vec![(id, Some((natural.0 as f32, natural.1 as f32)))]
            }
            Err(PackageError::Cancelled) => {
                w.cancelled = true;
                w.asked = w.showing;
                Vec::new()
            }
            Err(PackageError::Failed(why)) => {
                w.refused = false;
                w.cancelled = false;
                w.failed = true;
                w.shown = false;
                self.loaded_dirty |= self.bitmaps.remove(&id).is_some();
                if let Some(view) = self.views.get_mut(&id) {
                    view.kernel_sized = false;
                    view.size_reported = false;
                    view.displayed_source.clear();
                    self.load_events.extend(view.settle(id, Some(why)));
                }
                self.sync_loaded();
                vec![(id, None)]
            }
            Err(PackageError::Refused(why)) => {
                w.refused = true;
                w.cancelled = false;
                w.failed = false;
                w.shown = false;
                self.loaded_dirty |= self.bitmaps.remove(&id).is_some();
                if let Some(view) = self.views.get_mut(&id) {
                    view.kernel_sized = false;
                    view.size_reported = false;
                    view.displayed_source.clear();
                    if !std::mem::replace(&mut view.settled, true) {
                        self.load_events.push(super::LoadEvent {
                            id,
                            key: view.key.view,
                            source: view.source.clone(),
                            assignment: view.assignment,
                            error: Some(why),
                        });
                    }
                }
                self.sync_loaded();
                vec![(id, None)]
            }
        }
    }

    /// The implementation announced `source` changed (asked again) or
    /// revoked it (every box showing it emptied; a reply in flight dropped).
    pub fn package_changed(&mut self, source: &str, revoked: bool) -> Vec<Report> {
        let mut reports = Vec::new();
        let mut retired = Vec::new();
        let mut revoked_ids = std::collections::HashSet::new();
        for (id, w) in &mut self.package.views {
            if w.source != source {
                continue;
            }
            if revoked {
                revoked_ids.insert(*id);
                if w.revoked {
                    continue;
                }
                w.revoked = true;
                w.failed = true;
                w.refused = false;
                w.cancelled = false;
                if let Some(old) = w.ticket.take() {
                    retired.push(old);
                }
                w.shown = false;
                let had_bitmap = self.bitmaps.remove(id).is_some();
                self.loaded_dirty |= had_bitmap;
                if let Some(view) = self.views.get_mut(id) {
                    let was_displayed = view.displayed_source == source && had_bitmap;
                    let had_size = view.kernel_sized || view.size_reported || was_displayed;
                    let emit = !view.settled || was_displayed;
                    view.kernel_sized = false;
                    view.size_reported = false;
                    view.displayed_source.clear();
                    (view.settled, view.errored) = (true, true);
                    if emit {
                        self.load_events.push(super::LoadEvent {
                            id: *id,
                            key: view.key.view,
                            source: view.source.clone(),
                            assignment: view.assignment,
                            error: Some("revoked".into()),
                        });
                    }
                    if had_size || emit {
                        reports.push((*id, None));
                    }
                } else {
                    reports.push((*id, None));
                }
            } else {
                if let Some(old) = w.ticket.take() {
                    retired.push(old);
                }
                w.revoked = false;
                w.failed = false;
                w.cancelled = false;
                // Asked again at the next sync; the old picture shows meanwhile.
                w.shown = false;
            }
        }
        // Revocation also clears any view still displaying `source` while a
        // replacement is loading, keeping the replacement's request intact.
        if revoked {
            for (&id, view) in &mut self.views {
                if revoked_ids.contains(&id) || view.displayed_source != source {
                    continue;
                }
                self.loaded_dirty |= self.bitmaps.remove(&id).is_some();
                view.lease = None;
                view.displayed_source.clear();
                if view.kernel_sized && !view.size_reported {
                    view.kernel_sized = false;
                    reports.push((id, None));
                }
            }
        }
        // The next sync runs, though nothing committed.
        if !retired.is_empty() {
            self.package.asks.retain(|a| !retired.contains(&a.ticket));
            self.package.retired.extend(retired);
        }
        self.settled = None;
        self.sync_loaded();
        reports
    }
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod tests;
