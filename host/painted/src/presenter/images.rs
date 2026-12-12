//! Visibility comes from the native painter's nested scroll/clip geometry.
use super::*;

#[derive(PartialEq, Eq)]
enum PicturePrefetch {
    Visible,
    Nearby,
    Mounted,
}

// Android's reader can bring a row on screen before the presenter sees the scroll.
// Keep nearby pictures ready without letting distant mounted rows and nested strips
// pin the decode budget needed by the pictures on screen.
static PREFETCH: std::sync::LazyLock<PicturePrefetch> =
    std::sync::LazyLock::new(
        || match std::env::var("EXACT_PICTURES_AT_MOUNT").as_deref() {
            Ok("0") => PicturePrefetch::Visible,
            Ok(_) => PicturePrefetch::Mounted,
            Err(_) if cfg!(target_os = "android") => PicturePrefetch::Nearby,
            Err(_) => PicturePrefetch::Visible,
        },
    );

impl<D: DataSource> Presenter<D> {
    pub(crate) fn sync_canvases(&mut self, frame: bool) -> bool {
        self.host.sync_canvases(
            self.brush.scale as f64,
            frame,
            &self.assets,
            &mut self.images,
        )
    }

    /// Restore the ordinary image policy after the painted carrier retires boot.
    #[cfg(target_os = "macos")]
    pub fn finish_boot_images(&mut self) {
        if !self.images.boot_visible_only {
            return;
        }
        self.images.finish_boot();
        // An ordinary first sync asks mounted first loads before boxes exist.
        // Painted boot defers that pass until its visible frame has displayed.
        if let Some(error) = self.sync_images_policy(&BTreeMap::new(), true) {
            self.host.log(error);
        }
    }

    /// The images, for a test to set up.
    #[cfg(test)]
    pub(crate) fn images_mut(&mut self) -> &mut Images {
        &mut self.images
    }

    /// A landed picture needs the next display tick, without waiting for a
    /// window-system redraw. Painting consumes this demand.
    pub fn pictures_need_paint(&self) -> bool {
        self.image_paint_pending
    }

    /// Loads that arrived since the last call: their sizes reach the kernel.
    /// Whether anything changed.
    pub fn poll_images(&mut self) -> bool {
        self.images.paint_with(self.brush.text.clone());
        self.images.set_max_part_side(self.brush.max_image_side());
        let reports = self.images.poll();
        // A picture's time to ask again for a failed download has come: the
        // next paint's sync asks (`Images::sync_visible`).
        if self.images.retry_due_in().is_some_and(|d| d.is_zero()) {
            self.dirty = true;
        }
        self.apply_image_results(reports)
    }

    pub(super) fn drain_image_journal(&mut self) {
        for line in self.images.take_journal() {
            self.host.log(line);
        }
    }

    /// A source's first picture sends its `load`, and a failure for good its
    /// `error` with the reason, to an image that hears it
    /// (LLP 1011 §4) and is still that node showing that source, assigned
    /// that time, as it is sent: since it landed, input, a timer or an
    /// earlier load's action may have changed any of them. It is sent with
    /// nothing run before its handler (`Host::dispatch_now`), so the handler
    /// sees what was checked; what the clock owes runs after, at the loop's
    /// next advance. A source changed and changed back between two of the
    /// presenter's image syncs (commits of one advance) was never shown
    /// changed, and counts as unchanged. Loads are taken one at a time, so a
    /// source an earlier load's action changes drops the rest's
    /// (`Images::sync_shown`), and at most as many as were waiting: a handler
    /// that keeps changing sources can't hold the loop. Whether any was sent.
    pub(crate) fn deliver_image_loads(&mut self) -> bool {
        self.drain_image_journal();
        let mut loads = false;
        for _ in 0..self.images.load_events.len() {
            if self.images.load_events.is_empty() {
                break;
            }
            let event = self.images.load_events.remove(0);
            let same = self.host.kernel().node(event.id).is_some_and(|n| {
                n.node_type == NodeType::Image
                    && (u64::from(n.key.index) | (u64::from(n.key.generation) << 32)) == event.key
                    && n.props.str(PropId::ImageSource) == Some(event.source.as_str())
            }) && self.images.assignment(event.id) == Some(event.assignment);
            // Its `load`, or its `error` with the reason (as Apple sends it).
            let (kind, sent) = match event.error {
                None => (EventKind::Load, Event::Load(None)),
                Some(message) => (EventKind::Error, Event::Media(EventKind::Error, message)),
            };
            if !same || !(self.host.runner().handlers_of(event.id)).contains(&kind) {
                continue;
            }
            let sent = self.host.dispatch_now(event.id, sent);
            let after = self.after_commit();
            if let Some(error) = sent.or(after) {
                self.host.log(error);
            }
            loads = true;
        }
        loads
    }

    fn has_image_load_handler(&self, event: &crate::image::LoadEvent) -> bool {
        let kind = if event.error.is_none() {
            EventKind::Load
        } else {
            EventKind::Error
        };
        self.host.runner().handlers_of(event.id).contains(&kind)
    }

    fn prune_unhandled_load_events(&mut self) {
        if self.images.load_events.is_empty() {
            return;
        }
        let runner = self.host.runner();
        self.images.load_events.retain(|e| {
            let kind = if e.error.is_none() {
                EventKind::Load
            } else {
                EventKind::Error
            };
            runner.handlers_of(e.id).contains(&kind)
        });
    }

    /// Milliseconds until the pictures owe a turn: at once while a handled
    /// `load`/`error` waits to be sent (a picture from the cache lands in a
    /// paint's sync, with no decode to wake the loop), else when a picture on
    /// screen asks again for a failed download.
    pub(crate) fn image_turn_due_in_ms(&self) -> Option<f64> {
        if self
            .images
            .load_events
            .iter()
            .any(|e| self.has_image_load_handler(e))
        {
            return Some(0.0);
        }
        self.images.retry_due_in().map(|d| d.as_secs_f64() * 1000.0)
    }

    /// Before a window's first present after a show: draw its canvases, then
    /// wait, at most `bound`, while a picture they or a visible image asked
    /// for is loading (`Images::awaited`), so the window shows with its
    /// pictures (LLP 1178 D3). A missing or failing file settles at once;
    /// one still loading at the bound lands in a later frame.
    pub fn settle_pictures(&mut self, bound: Duration) -> bool {
        let start = std::time::Instant::now();
        self.images.paint_with(self.brush.text.clone());
        self.draw_and_capture_canvases(false);
        let mut changed = false;
        loop {
            let left = bound.saturating_sub(start.elapsed());
            let reports = self.images.wait_until(left, |images| !images.awaited());
            changed |= self.apply_image_results(reports);
            let awaited = self.host.runner().canvas_images_pending() || self.images.awaited();
            if !awaited || start.elapsed() >= bound {
                return changed;
            }
        }
    }

    /// Wait for every load in flight (bounded).
    pub fn wait_images(&mut self, timeout: Duration) -> bool {
        self.images.paint_with(self.brush.text.clone());
        self.draw_and_capture_canvases(false);
        let start = std::time::Instant::now();
        let mut changed = false;
        loop {
            let reports = self.images.wait(timeout.saturating_sub(start.elapsed()));
            changed |= self.apply_image_results(reports);
            if !self.host.runner().canvas_images_pending() || start.elapsed() >= timeout {
                return changed;
            }
        }
    }

    fn apply_image_results(&mut self, reports: Vec<crate::image::Report>) -> bool {
        let canvases = !self.images.canvas_answers.is_empty();
        if canvases {
            self.draw_and_capture_canvases(false);
            self.image_paint_pending = true;
        }
        self.apply_reports(reports) || canvases
    }

    pub(super) fn apply_reports(&mut self, reports: Vec<crate::image::Report>) -> bool {
        self.drain_image_journal();
        // A poster's picture is no natural size, but it paints (LLP 1042.001 D5).
        let posters = !self.images.posters_changed.is_empty();
        if posters {
            self.picture_dirty = true;
            self.image_paint_pending = true;
        }
        let any = !reports.is_empty();
        if any {
            let (err, layout_changed) = self.host.set_intrinsics_changed(reports);
            if let Some(e) = err {
                eprintln!("exact: {e}");
            }
            self.image_paint_pending = true;
            if layout_changed {
                self.dirty = true;
                self.clamp_scroll();
                self.queue_collections();
                if let Some(error) = self.refresh_transform_geometry() {
                    self.host.log(error);
                }
            } else {
                self.picture_dirty = true;
            }
        }
        // After the sizes.
        let loads = self.deliver_image_loads();
        any || loads || posters
    }

    /// Before a non-geometry frame paints, the pictures it shows take the
    /// results ready for them, found by a read-only geometry walk (LLP 1145 D6).
    pub(crate) fn reveal_before_frame_paint(
        &mut self,
        override_scroll: Option<&BTreeMap<ViewId, (f32, f32)>>,
        page: (f32, f32),
        shows: &[ViewId],
        roots: &[ViewId],
    ) -> Vec<crate::image::Report> {
        let epoch = self.host.kernel().epoch();
        if !self.dirty
            && !self.images.has_parts()
            && self.images.order.as_ref().is_some_and(|(e, _)| *e == epoch)
        {
            self.brush.set_part_ancestors(Default::default());
            let reports = self.images.accept_ready_without_walk(self.brush.scale);
            self.prune_unhandled_load_events();
            return reports;
        }
        let walk = {
            let host = &self.host;
            let memo = std::cell::RefCell::new(crate::navigation::HiddenMemo::default());
            let hidden = |id: ViewId| host.route_hidden_memo(id, shows, &mut memo.borrow_mut());
            let presented = |id: ViewId| host.presented(id);
            let clips = |id: ViewId| host.presented_clip(id);
            let scroll = override_scroll.unwrap_or(&self.scroll);
            let scene = crate::paint::reveal_walk::RevealScene {
                kernel: host.kernel(),
                hidden: &hidden,
                roots,
                presented: &presented,
                clips: &clips,
                scroll,
                page,
                viewport: self.viewport,
            };
            crate::paint::reveal_walk::walk(&self.brush, &scene)
        };
        let reports =
            self.images
                .prepare_reveal_before_paint(self.host.kernel(), &walk, self.brush.scale);
        (self.images).show_parts(self.host.kernel(), &walk, self.viewport, |id| {
            drawn_off_box(&self.host, &self.zooms, &self.brush, id)
        });
        let ancestors = self.images.part_ancestors(self.host.kernel());
        self.brush.set_part_ancestors(ancestors);
        self.prune_unhandled_load_events();
        reports
    }

    pub(super) fn sync_images(&mut self) -> Option<String> {
        self.sync_images_moved(&BTreeMap::new())
    }

    /// Which pictures show, when the last paint was moved since (`moved`: by
    /// scroller, how far its rows moved, in points): those rows' boxes are
    /// taken where they are now, inside their scroller's box.
    pub(crate) fn sync_images_moved(
        &mut self,
        moved: &BTreeMap<ViewId, (f32, f32)>,
    ) -> Option<String> {
        self.sync_images_policy(moved, false)
    }

    fn sync_images_policy(
        &mut self,
        moved: &BTreeMap<ViewId, (f32, f32)>,
        initial_mounts: bool,
    ) -> Option<String> {
        self.drain_image_journal();
        let epoch = self.host.kernel().epoch();
        // A tree whose only images are symbols (a list's icons) has nothing
        // that loads by whether it shows: once synced at this epoch, a move
        // or a paint finds the same. Walking them all at every pass and
        // paint was 8% of a fling's thread on a list of icon rows.
        if self.images.settled == Some(epoch) {
            return None;
        }
        self.prime_zooms();
        if self.images.order.as_ref().is_none_or(|(e, _)| *e != epoch) {
            let kernel = self.host.kernel();
            let order = if kernel.has_type(NodeType::Image) || kernel.has_type(NodeType::Video) {
                kernel.preorder_where(&self.host.roots(), |t, props| {
                    t == NodeType::Image
                        || t == NodeType::Video && props.str(PropId::Poster).is_some()
                })
            } else {
                Vec::new()
            };
            self.images.order = Some((epoch, order));
        }
        // Both go back below; nothing in between replaces them.
        let (order_epoch, live) = self.images.order.take().unwrap_or_default();
        // The pictures' and the row groups' own boxes (each one's first), not
        // every painted box: found once for this paint's boxes and this
        // order, and only when a box is asked for (a picture's, or a moved
        // group's: a list of icon rows asks for none, at every commit).
        let index = std::cell::OnceCell::new();
        if let Some((serial, epoch, kept)) = self.images.box_index.take() {
            if serial == self.boxes_serial && epoch == order_epoch {
                let _ = index.set(kept);
            }
        }
        // A route the stage still draws (one a push covers, while it slides
        // out) keeps its pictures, as the painter draws it (`stage_shows`).
        let shows = self.stage_shows();
        let host = &self.host;
        let memo = std::cell::RefCell::new(crate::navigation::HiddenMemo::default());
        let hidden = |id: ViewId| host.route_hidden_memo(id, &shows, &mut memo.borrow_mut());
        let boxes = |id: &ViewId| {
            let index = index.get_or_init(|| {
                let mut index = std::collections::HashMap::new();
                let mut wanted: std::collections::HashSet<ViewId> = live.iter().copied().collect();
                wanted.extend(self.brush.row_groups().iter().map(|(g, _, _)| *g));
                for (i, b) in self.boxes.iter().enumerate() {
                    if wanted.contains(&b.id) {
                        index.entry(b.id).or_insert(i);
                    }
                }
                index
            });
            index.get(id).map(|&i| (i, &self.boxes[i]))
        };
        type Shift = (usize, usize, (f32, f32), Option<crate::paint::Rect4>);
        let shifts: Vec<Shift> = self
            .brush
            .row_groups()
            .iter()
            .filter_map(|(g, a, b)| {
                let d = moved.get(g)?;
                Some((*a, *b, *d, boxes(g).map(|(_, s)| s.rect)))
            })
            .collect();
        self.images.scroll_tracker.update(&self.scroll, moved);
        let tracker = std::mem::take(&mut self.images.scroll_tracker);
        let page_travel = tracker.get(PAGE).unwrap_or((0., 0.));
        let non_page_travel = tracker.has_non_page();
        let row_groups = self.brush.row_groups();
        let travel_for = |id: ViewId, box_index: usize| -> (f32, f32) {
            for (g, a, b) in row_groups.iter().rev() {
                if (*a..*b).contains(&box_index) {
                    if let Some(v) = tracker.get(*g) {
                        return v;
                    }
                }
            }
            if non_page_travel {
                let mut cur = host.kernel().node(id).and_then(|n| n.parent);
                while let Some(parent) = cur {
                    if let Some(v) = tracker.get(parent) {
                        return v;
                    }
                    cur = host.kernel().node(parent).and_then(|n| n.parent);
                }
            }
            page_travel
        };
        let viewport = self.viewport;
        self.images.screen = (viewport.0 * self.brush.scale, viewport.1 * self.brush.scale);
        self.images.paint_with(self.brush.text.clone());
        self.images.set_max_part_side(self.brush.max_image_side());
        // Where its painted box is in the viewport: None for a picture with no
        // painted box (not painted yet, or under `display: none`).
        let boot_visible_only = self.images.boot_visible_only;
        let status_sizes = self.images.status_sizes.clone();
        let bar_sizes = self.images.bar_sizes.clone();
        let has_picture_zoom = self.zooms.has_picture_zoom();
        let boxes_stale = if self.display.attached() && !self.display.submitting() {
            !self.display.boxes_current(epoch, viewport)
        } else {
            self.brush.paint_epoch != Some(epoch) || self.brush.viewport != viewport
        };
        let placed = |id: ViewId, was_visible: bool| -> crate::image::order::Placement {
            use crate::image::order::{near_port, score_rect, Placement, Shown, RANK_UNPLACED};
            if status_sizes.get(&id).is_some_and(|&s| s > 0)
                || bar_sizes.get(&id).is_some_and(|&(s, _)| s > 0)
            {
                return Placement {
                    visible: *PREFETCH != PicturePrefetch::Nearby || initial_mounts || boxes_stale,
                    on_screen: true,
                    rank: 1,
                    zoom: 1.,
                    shown: Shown::None,
                };
            }
            let zoom = if has_picture_zoom {
                self.zooms
                    .picture_zoom(host.kernel(), &self.brush.alerts, id)
            } else {
                1.
            };
            if hidden(id) {
                return Placement {
                    visible: false,
                    on_screen: false,
                    rank: RANK_UNPLACED,
                    zoom,
                    shown: Shown::None,
                };
            }
            let Some((i, b)) = boxes(&id) else {
                if boot_visible_only {
                    return host.kernel().node(id).map_or(
                        Placement {
                            visible: false,
                            on_screen: false,
                            rank: RANK_UNPLACED,
                            zoom,
                            shown: Shown::None,
                        },
                        |n| {
                            let f = n.frame;
                            let (on_screen, rank) = score_rect(
                                (f.x, f.y, f.width, f.height),
                                None,
                                viewport,
                                page_travel,
                            );
                            Placement {
                                visible: on_screen,
                                on_screen,
                                rank,
                                zoom,
                                shown: Shown::None,
                            }
                        },
                    );
                }
                let shown = if boxes_stale
                    && zoom == 1.
                    && !drawn_off_box(host, &self.zooms, &self.brush, id)
                {
                    Shown::Stale
                } else {
                    Shown::None
                };
                return Placement {
                    visible: true,
                    on_screen: false,
                    rank: RANK_UNPLACED,
                    zoom,
                    shown,
                };
            };
            let (mut x, mut y, w, h) = b.rect;
            let mut clip = b.clip;
            let mut moved_any = false;
            for (_, _, d, port) in shifts
                .iter()
                .rev()
                .filter(|(a, e, _, _)| (*a..*e).contains(&i))
            {
                x += d.0;
                y += d.1;
                if moved_any {
                    clip = clip.map(|(cx, cy, cw, ch)| (cx + d.0, cy + d.1, cw, ch));
                }
                clip = match (moved_any.then_some(clip).flatten(), *port) {
                    (Some(c), Some(p)) => Some(crate::paint::intersect(c, p)),
                    (c, p) => p.or(c),
                };
                moved_any = true;
            }
            let travel = travel_for(id, i);
            let (on_screen, rank) = score_rect((x, y, w, h), clip, viewport, travel);
            // What of it shows, which a part of it is decoded for
            // (`image::parts`): of a box drawn where it was painted, and drawn
            // at all (not under `visibility: hidden` or `opacity: 0`). When
            // the painted boxes are from before a commit or resize, keep any
            // held part until the paint walk checks coverage.
            let shown = if zoom != 1. {
                Shown::None
            } else if boxes_stale {
                if drawn_off_box(host, &self.zooms, &self.brush, id) {
                    Shown::None
                } else {
                    Shown::Stale
                }
            } else if !b.visible || !b.on_pixel_grid() {
                Shown::None
            } else {
                host.kernel()
                    .node(id)
                    .and_then(|n| {
                        crate::image::order::shown_part(
                            (x, y, w, h),
                            clip,
                            viewport,
                            (n.frame.width, n.frame.height),
                            zoom,
                        )
                    })
                    .filter(|_| !drawn_off_box(host, &self.zooms, &self.brush, id))
                    .map_or(Shown::None, Shown::Box)
            };
            let visible = initial_mounts
                || on_screen
                || *PREFETCH == PicturePrefetch::Mounted
                || boxes_stale && was_visible
                || *PREFETCH == PicturePrefetch::Nearby && near_port(rank, viewport);
            Placement {
                visible,
                on_screen,
                rank,
                zoom,
                shown,
            }
        };
        let reports = (self.images).sync_placed(host.kernel(), &live, self.brush.scale, &placed);
        self.drain_image_journal();
        self.images.scroll_tracker = tracker;
        self.images.box_index = index
            .into_inner()
            .map(|index| (self.boxes_serial, order_epoch, index));
        self.images.order = Some((order_epoch, live));
        let mut reports = reports;
        reports.extend(self.pictures_out());
        self.prune_unhandled_load_events();
        let posters = !self.images.posters_changed.is_empty();
        self.images.settled = self.images.settled_at(epoch, reports.is_empty());
        if reports.is_empty() {
            if posters {
                self.picture_dirty = true;
                self.image_paint_pending = true;
            }
            return None;
        }
        let (err, moved) = self.host.set_intrinsics_changed(reports);
        self.image_paint_pending = true;
        if moved {
            self.dirty = true;
        } else {
            self.picture_dirty = true;
        }
        err
    }

    /// After a deferred display frame is acknowledged, refresh placement if any
    /// part view was marked stale while its boxes were pending and schedule
    /// paint if a deferred crop was promoted or a drawn part released.
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(super) fn recheck_stale_parts(&mut self) {
        if !self.images.has_stale_parts() {
            return;
        }
        let epoch = self.host.kernel().epoch();
        if !self.display.boxes_current(epoch, self.viewport) {
            return;
        }
        if let Some(error) = self.sync_images() {
            self.host.log(error);
        }
    }
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;

/// Whether a node's picture is drawn off the box the walk found for it (or not
/// drawn at all): a filter above it reads past that box, a transform the reader
/// plays (`host::lower`) or a zoom moves it, a content region's picture keeps
/// it to replay where its scroll moves (`paint::region`), an active drag ghost
/// paints it outside its list clip (`paint::lift`), a shared element's drawing
/// flies apart from its clips (`paint::shared`), or a playing video hides its
/// poster (`Painter::poster_hidden`).
fn drawn_off_box<D: DataSource>(
    host: &crate::host::Host<D>,
    zooms: &super::zoom::Zooms,
    brush: &crate::paint::Painter,
    id: ViewId,
) -> bool {
    let moved = crate::host::lower::LOWER_TRANSFORM | crate::host::lower::LOWER_DRAG_TRANSFORM;
    let region = host.content_region().map(|r| r.binding().content);
    let ghost = brush.lift.ghost.map(|g| g.wrapper);
    let k = host.kernel();
    if k.node(id).is_some_and(|n| brush.poster_hidden(&n)) {
        return true;
    }
    // Bounded by the tree's depth.
    std::iter::successors(k.node(id), |n| k.node(n.parent?)).any(|n| {
        !n.style.filter.is_none()
            || host.presented_filter(n.id).is_some()
            || host.layer_mask(n.key) & moved != 0
            || zooms.zoomable(n.id, n.key)
            || Some(n.key) == region
            || Some(n.key) == ghost
            || (n.props.str(PropId::SharedElement)).is_some_and(|name| !name.is_empty())
    })
}
