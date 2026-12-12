//! Ready pixels before a frame paints (LLP 1145 D6): the pictures a frame
//! shows take the results the core holds ready for them, freeing their
//! delivery cells, before the frame is painted.
use super::{
    drawn_pixels, file_icon, is_symbol, picture_source, plain_box, plan_view, source_limit, Bitmap,
    Images, Prepared, Report, View,
};
use crate::paint::reveal_walk::{RevealWalk, VisiblePicture};
use exact_kernel::{Kernel, NodeType, PropId, ViewId};
use exact_raster::{
    Demand, Priority, RasterKey, RasterLease, RequestId, RequestStatus, ViewKey, DELIVERY_CELLS,
};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

/// The results taken from the core for pictures outside the pass that took
/// them, and the facts other passes read about the frame.
#[derive(Default)]
pub(crate) struct RevealState {
    /// True during `Presenter::screenshot`, whose frame is never submitted.
    pub(crate) in_screenshot: bool,
    /// A part was let go while drawn: the painter's last frame holds its
    /// pixels, whose bytes return when the next frame is submitted.
    pub(crate) parts_returning: bool,
    staged_ready: BTreeMap<RequestId, RasterLease>,
    /// Counts `let_go_parts` scans so tests verify reclamation runs at most once per poll.
    #[cfg(test)]
    pub(crate) part_reclaim_scans: usize,
}

impl RevealState {
    pub(crate) fn take_staged(&mut self, id: RequestId) -> Option<RasterLease> {
        self.staged_ready.remove(&id)
    }

    pub(crate) fn forget_staged(&mut self, id: RequestId) {
        self.staged_ready.remove(&id);
    }

    pub(crate) fn reset(&mut self) {
        self.staged_ready.clear();
    }
}

impl Images {
    pub(crate) fn frame_submitted(&mut self) {
        self.reveal.parts_returning = false;
        self.parts_submitted();
        self.returning_bitmaps.clear();
    }

    /// Fast pre-paint pixel acceptance when geometry and DOM did not change
    /// since the last sync and no sharp parts are active.
    pub(crate) fn accept_ready_without_walk(&mut self, scale: f32) -> Vec<Report> {
        self.scale = scale;
        if self.reveal.staged_ready.is_empty() && !self.backend.session.has_ready_deliveries() {
            return Vec::new();
        }
        let accepting: HashSet<ViewId> = self
            .views
            .iter()
            .filter_map(|(&id, v)| v.on_screen.then_some(id))
            .collect();
        let mut reports = Vec::new();
        let mut landed = 0usize;
        let mut parts_released = false;
        self.drain_ready_deliveries(&accepting, &mut reports, &mut landed);
        for id in accepting {
            self.accept_ready_for_view(id, &mut parts_released, &mut reports, &mut landed);
        }
        if landed > 0 {
            self.sync_loaded();
        }
        self.natural(reports)
    }

    /// Before a non-geometry frame paints: the pictures the read-only geometry
    /// walk finds on screen take the results ready for them.
    ///
    /// Returns natural-size reports, which the caller applies after the frame
    /// paints (or via `sync_images`) so this pass never changes kernel layout
    /// mid-frame; `load` events are queued in `self.load_events` for delivery
    /// after the frame returns.
    pub(crate) fn prepare_reveal_before_paint(
        &mut self,
        kernel: &Kernel,
        walk: &RevealWalk,
        scale: f32,
    ) -> Vec<Report> {
        let mut reports = Vec::new();
        self.scale = scale;
        // Live View entries for the walk's pictures, so newly shown nodes
        // (before the post-paint `sync_images`) can take ready pixels.
        let mut accepting = HashSet::new();
        for pic in &walk.pictures {
            if pic.on_screen {
                accepting.insert(pic.id);
            }
            self.sync_walked_picture(kernel, pic, scale);
        }
        // Drain the delivery cells first, freeing `DELIVERY_CELLS`, and put
        // ready pixels on the views on screen.
        let mut landed = 0usize;
        let mut parts_released = false;
        self.drain_ready_deliveries(&accepting, &mut reports, &mut landed);
        for pic in &walk.pictures {
            if pic.on_screen {
                self.accept_ready_for_view(pic.id, &mut parts_released, &mut reports, &mut landed);
            }
        }
        self.natural(reports)
    }

    fn has_current_pixels(&self, id: ViewId) -> bool {
        self.bitmaps.contains_key(&id)
            && self
                .views
                .get(&id)
                .is_some_and(|v| !v.source.is_empty() && v.displayed_source == v.source)
    }

    fn sync_walked_picture(&mut self, kernel: &Kernel, pic: &VisiblePicture, scale: f32) {
        let Some(node) = kernel.node(pic.id) else {
            return;
        };
        let Some(source) = picture_source(&node) else {
            return;
        };
        if is_symbol(source) {
            return;
        }
        let packed = u64::from(node.key.index) | (u64::from(node.key.generation) << 32);
        let key = ViewKey {
            view: packed,
            generation: self.generation,
        };
        if node.node_type == NodeType::Video {
            self.posters.insert(pic.id);
        } else {
            self.posters.remove(&pic.id);
        }
        if self.views.get(&pic.id).is_some_and(|view| view.key != key) {
            self.remove(pic.id);
        }
        let fit = crate::paint::object_fit_of(&node);
        let view = self
            .views
            .entry(pic.id)
            .or_insert_with(|| View::new(key, fit, scale));
        let (left, top, right, bottom) = kernel.resolved_padding(node.key).unwrap_or_default();
        let border = node.style.border_widths();
        view.box_pixels = (
            (node.frame.width - left - right - border[1] - border[3]).max(0.) * scale,
            (node.frame.height - top - bottom - border[0] - border[2]).max(0.) * scale,
        );
        if file_icon(source).is_some() {
            if let Some(size) = crate::paint::button::image_size(kernel, &node) {
                view.box_pixels = (size * scale, size * scale);
            }
        }
        let shared = node
            .props
            .str(PropId::SharedElement)
            .is_some_and(|name| !name.is_empty());
        view.fit = (!shared && plain_box(node.style)).then_some(fit);
        view.object_fit = fit;
        view.rendering =
            node.computed_row(exact_kernel::StyleId::ImageRendering, |s| s.image_rendering);
        if let Some(side) = self.status_sizes.get(&pic.id) {
            view.box_pixels = (*side as f32, *side as f32);
            view.fit = Some(exact_kernel::ObjectFit::Contain);
            view.object_fit = exact_kernel::ObjectFit::Contain;
        }
        if let Some((side, bar_fit)) = self.bar_sizes.get(&pic.id) {
            view.box_pixels = (*side as f32, *side as f32);
            view.fit = (!shared
                && node.style.object_position == exact_kernel::object::Position::default())
            .then_some(*bar_fit);
            view.object_fit = *bar_fit;
        }
        view.displayed = true;
        if pic.on_screen {
            view.no_destination = false;
        }
        view.scale = scale * pic.zoom;
        view.desired = (view.box_pixels.0 * pic.zoom, view.box_pixels.1 * pic.zoom);
        view.visible = pic.on_screen;
        view.on_screen = pic.on_screen;
        view.rank = pic.rank;
        if source.len() <= source_limit(source) && view.source != source {
            if let Some((request, _)) = view.request.take() {
                self.backend.cancel(request);
            }
            view.requested_demand = None;
            view.source = source.to_owned();
            view.source_id = None;
            view.cached_header = None;
            view.refusal = None;
            (view.retries, view.retry_at) = (0, None);
            (view.settled, view.errored) = (false, false);
            (view.size_reported, view.no_destination, view.cleared) = (false, false, false);
            view.assignment += 1;
            self.load_events.retain(|e| e.id != pic.id);
            if source.is_empty() {
                view.lease = None;
                view.kernel_sized = false;
                self.loaded_dirty |= self.bitmaps.remove(&pic.id).is_some();
            }
        }
    }

    fn drain_ready_deliveries(
        &mut self,
        accepting: &HashSet<ViewId>,
        reports: &mut Vec<Report>,
        landed: &mut usize,
    ) {
        let mut staged_first = false;
        for _ in 0..DELIVERY_CELLS {
            let Some((request, _, lease)) = self.backend.session.take_next_delivery() else {
                break;
            };
            let owner = self.views.iter().find_map(|(&id, v)| {
                (v.request.is_some_and(|(r, _)| r == request) && v.accepted != Some(request))
                    .then_some(id)
            });
            if let Some(view_id) = owner.filter(|id| accepting.contains(id)) {
                if self.accept_lease(view_id, request, lease, reports) {
                    *landed += 1;
                }
            } else {
                let was_empty = self.reveal.staged_ready.is_empty();
                self.reveal.staged_ready.insert(request, lease);
                if was_empty {
                    staged_first = true;
                }
            }
        }
        if staged_first {
            self.backend.notify();
        }
    }

    pub(super) fn accept_ready_for_view(
        &mut self,
        id: ViewId,
        parts_released: &mut bool,
        reports: &mut Vec<Report>,
        landed: &mut usize,
    ) {
        if self.has_current_pixels(id) {
            return;
        }
        let Some(view) = self.views.get(&id) else {
            return;
        };
        if view.source.is_empty() || view.symbol_size.is_some() || self.package.serves(&view.source)
        {
            return;
        }
        if let Some((req, _)) = view.request {
            if view.accepted == Some(req) {
                return;
            }
            if let Some(lease) = self.reveal.take_staged(req) {
                if self.accept_lease(id, req, lease, reports) {
                    *landed += 1;
                }
                return;
            }
            if matches!(self.backend.session.status(req), Some(RequestStatus::Ready)) {
                if let Some(lease) = self.backend.session.take_ready(req) {
                    if self.accept_lease(id, req, lease, reports) {
                        *landed += 1;
                    }
                }
            }
            return;
        }
        // Check published or cached ready pixels directly without starting a new decode.
        if !self.decode_enabled {
            return;
        }
        if let Some(published) = self
            .backend
            .published(self.generation, &view.source)
            .filter(|p| {
                let natural = p.key.pixels;
                let drawn = drawn_pixels(natural, view.desired, view.object_fit, view.scale);
                let area = u64::from(natural.width) * u64::from(natural.height);
                area as f64 <= f64::from(drawn.0 * drawn.1) * 2.5
            })
        {
            let demand = Demand {
                view: view.key,
                priority: Priority::Visible,
                rank: view.rank,
                ..published
            };
            let scale = view.scale;
            let (asked, let_go) = self.request_cached_before_parts(demand);
            *parts_released |= let_go;
            let device_scale = self.scale;
            if let Ok(req) = asked {
                if let Some(v) = self.views.get_mut(&id) {
                    v.record_request(
                        req,
                        demand,
                        published.key.pixels,
                        scale,
                        device_scale,
                        false,
                        0,
                        false,
                    );
                }
                if let Some(lease) = self.backend.session.take_ready(req) {
                    if self.accept_lease(id, req, lease, reports) {
                        *landed += 1;
                    }
                }
                return;
            }
        }
        // If header is already ready, check for an exact cached entry in the core.
        let Some(view) = self.views.get(&id) else {
            return;
        };
        let Some(source_id) = view.source_id.as_ref().map(|s| s.id) else {
            return;
        };
        let Some(Prepared::Ready(header)) = self.backend.prepared(source_id) else {
            return;
        };
        let budget = self.backend.session.budget();
        let Ok(decode) = plan_view(header, view, view.scale, budget) else {
            return;
        };
        let budget_limited =
            super::sizing::is_budget_limited(header, view, view.scale, decode.full());
        let demand = Demand {
            view: view.key,
            key: RasterKey {
                source: source_id,
                generation: self.generation,
                pixels: decode.pixels,
                variant: decode.storage(),
                crop: decode.crop,
            },
            metadata: header.metadata,
            cost: decode.cost,
            priority: Priority::Visible,
            rank: view.rank,
        };
        let scale = view.scale;
        let device_scale = self.scale;
        let (asked, let_go, demand, decode) = {
            let (asked, let_go) = self.request_cached_before_parts(demand);
            #[cfg(windows)]
            let (asked, let_go, demand, decode) = if asked == Err(exact_raster::Refusal::Stale) {
                if let Some(streamed) = decode.streamed() {
                    let mut streamed_demand = demand;
                    streamed_demand.key.variant = streamed.storage();
                    streamed_demand.cost = streamed.cost;
                    let (streamed_asked, let_go_streamed) =
                        self.request_cached_before_parts(streamed_demand);
                    if streamed_asked.is_ok() {
                        (
                            streamed_asked,
                            let_go || let_go_streamed,
                            streamed_demand,
                            streamed,
                        )
                    } else {
                        (asked, let_go || let_go_streamed, demand, decode)
                    }
                } else {
                    (asked, let_go, demand, decode)
                }
            } else {
                (asked, let_go, demand, decode)
            };
            (asked, let_go, demand, decode)
        };
        *parts_released |= let_go;
        if let Ok(req) = asked {
            if let Some(v) = self.views.get_mut(&id) {
                v.record_request(
                    req,
                    demand,
                    decode.full(),
                    scale,
                    device_scale,
                    !decode.crop.whole(),
                    budget,
                    budget_limited,
                );
            }
            if let Some(lease) = self.backend.session.take_ready(req) {
                if self.accept_lease(id, req, lease, reports) {
                    *landed += 1;
                }
            }
        }
    }

    pub(super) fn accept_lease(
        &mut self,
        id: ViewId,
        request: RequestId,
        lease: RasterLease,
        reports: &mut Vec<Report>,
    ) -> bool {
        let Some(bitmap) = lease.payload::<Arc<Bitmap>>() else {
            return false;
        };
        let Some(view) = self.views.get_mut(&id) else {
            return false;
        };
        self.bitmaps.insert(id, bitmap.clone());
        self.loaded_dirty = true;
        let natural = bitmap.natural();
        if !std::mem::replace(&mut view.size_reported, true) {
            view.kernel_sized = true;
            reports.push((id, Some((natural.0 as f32, natural.1 as f32))));
        }
        view.lease = Some(lease);
        view.accepted = Some(request);
        view.accepted_epoch = self.backend.session.clear_epoch();
        view.displayed_source = view.source.clone();
        self.load_events.extend(view.settle(id, None));
        true
    }
}
