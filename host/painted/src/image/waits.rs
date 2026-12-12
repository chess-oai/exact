//! What the pictures owe a wait: the work still pending, the pictures a
//! window being shown waits for, and the polls that wait on the workers.

use super::*;

impl Images {
    pub(super) fn sync_loaded(&mut self) {
        if !self.loaded_dirty {
            return;
        }
        self.loaded_dirty = false;
        self.loaded = self
            .views
            .iter()
            .filter_map(|(id, view)| {
                self.bitmaps
                    .get(id)
                    .map(|b| (view.displayed_source.clone(), b.natural()))
            })
            .collect();
    }
    /// Pending work, including capacity waits; this is not an animation request.
    pub fn pending(&self) -> bool {
        self.pending_work(false)
    }
    /// Pending work a fragment's scroll waits for: none of a picture under
    /// `display: none`, which takes no space (LLP 1145 D5).
    pub(crate) fn pending_shown(&self) -> bool {
        self.pending_work(true)
    }
    fn pending_work(&self, shown_only: bool) -> bool {
        if !self.canvas_reads.is_empty() || !shown_only && self.parts_pending() {
            return true;
        }
        // Worker waits (`shown_only == false`) skip package pictures because
        // their replies arrive on the host's turn, not from workers. Fragment
        // anchoring (`shown_only == true`) holds while a shown package picture
        // awaits its first drawable result (LLP 1145 D5).
        self.views.iter().any(|(id, v)| {
            if self.package.serves(&v.source) {
                return shown_only
                    && v.displayed
                    && v.visible
                    && !v.errored
                    && self.package.awaits_first_draw(*id, &v.source);
            }
            (!shown_only || v.displayed)
                && (!self.boot_visible_only || v.visible && v.displayed)
                && !v.errored
                && !v.no_destination
                && !v.source.is_empty()
                && !is_symbol(&v.source)
                && match v
                    .source_id
                    .as_ref()
                    .and_then(|source| source.prepared_if_live())
                {
                    Some(Prepared::Ready(_)) => {
                        v.visible
                            && self.decode_enabled
                            && match v.request {
                                Some((id, _)) => match self.backend.session.status(id) {
                                    Some(
                                        RequestStatus::Queued
                                        | RequestStatus::WaitingBudget
                                        | RequestStatus::Decoding,
                                    ) => true,
                                    Some(RequestStatus::Ready) => v.accepted != Some(id),
                                    _ => false,
                                },
                                None => matches!(
                                    v.refusal,
                                    None | Some(Refusal::QueueFull | Refusal::Budget)
                                ),
                            }
                    }
                    Some(Prepared::Failed(_)) => false,
                    _ => v.visible || !exact_plan::has_http_scheme(&v.source),
                }
        })
    }
    /// How long until a picture on screen asks again for a download that
    /// failed: a turn is owed then (`turn_due_ms`, `wake_due_ms`).
    pub fn retry_due_in(&self) -> Option<Duration> {
        let now = Instant::now();
        (self.views.values())
            .filter(|v| {
                v.on_screen && v.source_id.is_some() && exact_plan::has_http_scheme(&v.source)
            })
            .filter_map(|v| v.retry_at)
            .min()
            .map(|at| at.saturating_duration_since(now))
    }

    /// Wait only for metadata/integrity; decode capacity never rejects activation.
    pub(crate) fn prepare_metadata(
        &mut self,
        kernel: &Kernel,
        live: &[ViewId],
        timeout: Duration,
    ) -> bool {
        self.decode_enabled = false;
        self.sync(kernel, live);
        let start = Instant::now();
        loop {
            let seen = self.revision();
            self.poll();
            // A URL is not an asset an update vouches for: its download
            // holds nothing back.
            if self.views.values().all(|v| {
                v.source.is_empty()
                    || is_symbol(&v.source)
                    || self.package.serves(&v.source)
                    || exact_plan::has_http_scheme(&v.source)
                    || matches!(
                        v.source_id
                            .as_ref()
                            .and_then(|source| self.backend.prepared(source.id)),
                        Some(Prepared::Ready(_) | Prepared::Failed(_))
                    )
            }) {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            self.pause_wait(
                seen,
                timeout
                    .saturating_sub(start.elapsed())
                    .min(Duration::from_millis(20)),
            );
        }
    }
    pub(crate) fn enable_decode(&mut self) {
        self.decode_enabled = true;
    }

    /// First-commit identities are known before layout supplies decode sizes.
    pub(crate) fn prepare_boot(&mut self, kernel: &Kernel, roots: &[ViewId], scale: f32) {
        self.decode_enabled = false;
        self.boot_visible_only = true;
        let live = kernel.preorder_where(roots, |ty, _| ty == NodeType::Image);
        let live: Vec<_> = live
            .into_iter()
            .filter(|id| {
                kernel
                    .node(*id)
                    .is_some_and(|n| !is_symbol(n.props.str(PropId::ImageSource).unwrap_or("")))
            })
            .collect();
        self.sync_visible(kernel, &live, scale, |_| false);
    }
    #[cfg(target_os = "macos")]
    pub(crate) fn finish_boot(&mut self) {
        self.boot_visible_only = false;
    }
    /// A picture asked for and still loading, which a window being shown
    /// waits for: a canvas's, or a visible image's that shows nothing of its
    /// source yet. Not a picture out of view, nor one that failed.
    pub(crate) fn awaited(&self) -> bool {
        !self.canvas_reads.is_empty()
            || self.views.values().any(|v| {
                v.visible
                    && !v.errored
                    && v.displayed
                    && !v.source.is_empty()
                    && v.symbol_size.is_none()
                    && v.displayed_source != v.source
                    && !self.package.serves(&v.source)
                    && !matches!(v.refusal, Some(Refusal::DecodeFailed))
                    && !matches!(
                        v.source_id
                            .as_ref()
                            .and_then(|s| self.backend.prepared(s.id)),
                        Some(Prepared::Failed(_))
                    )
            })
    }
    /// Bytes of pictures released by [`Self::release_parked`] that are still in
    /// `retiring_bytes` because a scene or renderer cache holds them until the
    /// next paint (`frame_submitted`).
    pub(super) fn returning_released_bytes(&mut self) -> u64 {
        if self.returning_bitmaps.is_empty() {
            return 0;
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut bytes = 0u64;
        self.returning_bitmaps.retain(|weak| {
            let Some(bitmap) = weak.upgrade() else {
                return false;
            };
            if seen.insert(Arc::as_ptr(&bitmap) as usize) {
                bytes = bytes.saturating_add(bitmap.retiring_bytes());
            }
            true
        });
        bytes
    }
    /// Submits a view's decode. On Windows, when the preferred DCT key for a
    /// baseline JPEG misses the cache, checks for an already-resident streamed
    /// thumbnail before queueing a fresh decode that could park on budget.
    pub(super) fn request_view_decode(
        &mut self,
        demand: &mut Demand,
        decode: &mut png_decode::DecodePlan,
    ) -> (Result<RequestId, Refusal>, bool) {
        #[cfg(windows)]
        if let Some(streamed) = decode.streamed() {
            let (asked, let_go_pref) = self.request_cached_before_parts(*demand);
            if asked != Err(Refusal::Stale) {
                return (asked, let_go_pref);
            }
            let mut streamed_demand = *demand;
            streamed_demand.key.variant = streamed.storage();
            streamed_demand.cost = streamed.cost;
            let (asked, let_go_streamed) = self.request_cached_before_parts(streamed_demand);
            if asked.is_ok() {
                *demand = streamed_demand;
                *decode = streamed;
                return (asked, let_go_pref || let_go_streamed);
            }
            let (asked, let_go_req) = self.request_before_parts(*demand);
            return (asked, let_go_pref || let_go_streamed || let_go_req);
        }
        #[cfg(not(windows))]
        let _ = decode;
        self.request_before_parts(*demand)
    }
    /// On Windows, when a parked DCT baseline-JPEG view's streamed variant has
    /// landed in the cache (e.g. decoded by another view), attach to that
    /// resident picture immediately instead of waiting or downsizing.
    #[cfg(windows)]
    pub(super) fn take_cached_streamed(
        &mut self,
        id: ViewId,
        old_request: RequestId,
        header: png_decode::Header,
        demand: Demand,
        reports: &mut Vec<Report>,
    ) -> Option<bool> {
        let streamed = png_decode::DecodePlan::of_key(header, &demand.key)
            .ok()?
            .streamed()?;
        let mut streamed_demand = demand;
        streamed_demand.key.variant = streamed.storage();
        streamed_demand.cost = streamed.cost;
        let (asked, let_go) = self.request_cached_before_parts(streamed_demand);
        let request = asked.ok()?;
        self.backend.forget(old_request);
        self.reveal.forget_staged(old_request);
        if let Some(view) = self.views.get_mut(&id) {
            view.request = Some((request, streamed.full()));
            view.requested_demand = Some(streamed_demand);
            view.refusal = None;
        }
        if let Some(lease) = self.backend.session.take_ready(request) {
            self.accept_lease(id, request, lease, reports);
        }
        Some(let_go)
    }
    /// Part (3) of the budget-wait rule (LLP 1010 §6.3) for the parked views
    /// `waiting` names, most urgent first: releases their old pictures, least
    /// urgent first, until one can run, and none if all would not let one.
    /// Whether a second pass of the poll may ask for something else.
    pub(super) fn release_parked(&mut self, waiting: &[(ViewId, png_decode::Header, u64)]) -> bool {
        let returning = self.returning_released_bytes();
        let (session, views) = (&self.backend.session, &self.views);
        let holds = |free| {
            (waiting.iter()).any(|&(id, h, peak)| peak <= free || view_fits(h, &views[&id], free))
        };
        let (stats, budget) = (session.stats(), session.budget());
        // Released pictures still held by a scene or renderer cache return
        // their retiring bytes at the next paint: credit them so another view
        // is not blanked for nothing.
        let held = (stats.pinned_bytes + stats.retiring_bytes).saturating_sub(returning);
        let free_after = |returned: u64| budget.saturating_sub(held.saturating_sub(returned));
        let picture = |id| {
            let lease = views[id].lease.as_ref()?;
            let bitmap = lease.payload::<Arc<Bitmap>>();
            Some(Arc::as_ptr(bitmap.expect("a view's lease is its picture")))
        };
        let mut by_picture = BTreeMap::<_, Vec<ViewId>>::new();
        for (id, ..) in waiting {
            if let Some(bitmap) = picture(id) {
                by_picture.entry(bitmap).or_default().push(*id);
            }
        }
        // Releasing nothing, then each picture at its least urgent view, with
        // the bytes the releases so far return (a picture's are its own, so
        // they add up). More bytes never take a hold away: bisect for one.
        let (mut steps, mut returned) = (vec![(0, Vec::new())], 0);
        for (id, ..) in waiting.iter().rev() {
            let Some(group) = picture(id).and_then(|bitmap| by_picture.remove(&bitmap)) else {
                continue;
            };
            let bytes =
                session.releasable_bytes(group.iter().filter_map(|id| views[id].lease.as_ref()));
            if bytes > 0 {
                returned += bytes;
                steps.push((returned, group));
            }
        }
        let first = steps.partition_point(|&(returned, _)| !holds(free_after(returned)));
        let Some(released) = steps.get(..=first) else {
            // Part (4) asks one over the budget again, within it.
            return waiting.iter().any(|&(.., peak)| peak > budget);
        };
        for &id in released.iter().flat_map(|(_, group)| group) {
            let view = self.views.get_mut(&id).unwrap();
            let released_bitmap = view
                .lease
                .as_ref()
                .and_then(|l| l.payload::<Arc<Bitmap>>())
                .cloned();
            (view.lease, view.size_reported) = (None, false);
            self.bitmaps.remove(&id);
            if let Some(bitmap) = released_bitmap {
                self.returning_bitmaps.push(Arc::downgrade(&bitmap));
            }
            self.posters_changed.push(id);
        }
        true
    }
    /// Poll until `done` holds or `timeout` passes, waiting on the workers
    /// between polls.
    pub(crate) fn wait_until(
        &mut self,
        timeout: Duration,
        mut done: impl FnMut(&Self) -> bool,
    ) -> Vec<Report> {
        let start = Instant::now();
        let mut seen = self.revision();
        let mut reports = self.poll();
        while !done(self) && start.elapsed() < timeout {
            let left = timeout.saturating_sub(start.elapsed());
            self.pause_wait(seen, left.min(Duration::from_millis(20)));
            seen = self.revision();
            reports.extend(self.poll());
        }
        reports
    }
    /// Wait for available work until the deadline, without spinning on capacity.
    pub fn wait(&mut self, timeout: Duration) -> Vec<Report> {
        let start = Instant::now();
        let mut seen = self.revision();
        let mut reports = self.poll();
        while self.pending() && start.elapsed() < timeout {
            self.pause_wait(
                seen,
                timeout
                    .saturating_sub(start.elapsed())
                    .min(Duration::from_millis(20)),
            );
            seen = self.revision();
            reports.extend(self.poll());
        }
        reports
    }
    /// The workers' revision: it moves at every result they publish.
    pub(super) fn revision(&self) -> u64 {
        *self.backend.revision.lock().unwrap()
    }
    /// Wait until the workers publish past `seen` (read before the poll that found nothing
    /// to do), or `duration` passes. A result published between that read and this wait
    /// has already moved the revision, so it is not waited out.
    pub(super) fn pause_wait(&self, seen: u64, duration: Duration) {
        let lock = self.backend.revision.lock().unwrap();
        drop(
            self.backend
                .changed
                .wait_timeout_while(lock, duration, |revision| *revision == seen)
                .unwrap(),
        );
    }
    /// Raster-only counters; encoded resolver caches and GPU driver memory differ.
    pub fn diagnostics(&self) -> serde_json::Value {
        let s = self.stats();
        let g = Gate::process().stats();
        let mut reasons = BTreeMap::<String, usize>::new();
        for reason in self.views.values().filter_map(|v| v.refusal) {
            *reasons.entry(format!("{reason:?}")).or_default() += 1;
        }
        let waiting = self
            .views
            .values()
            .filter(|v| {
                v.request.is_some_and(|(id, _)| {
                    self.backend.session.status(id) == Some(RequestStatus::WaitingBudget)
                })
            })
            .count();
        serde_json::json!({"residentBytes":s.resident_bytes,"reservedBytes":s.reserved_bytes,
            "pinnedBytes":s.pinned_bytes,"coldBytes":s.cold_bytes,"retiringBytes":s.retiring_bytes,
            "peakBytes":s.peak_bytes,"running":s.running,"processRunning":g.running,
            "ready":s.ready,"deliveryCells":s.delivery_cells,"pendingJobs":s.pending_jobs,
            "subscribers":s.subscribers,"coldEntries":s.cold_entries,"sourceEntries":self.backend.sources(),
            "remoteFetches":self.backend.downloads.as_ref().map_or(0, |d| d.fetches.load(std::sync::atomic::Ordering::Relaxed)),
            "remoteCacheBytes":self.backend.downloads.as_ref().map_or(0, |d| d.cached_bytes()),
            "liveDiagnostics":self.loaded.len(),"deferred":self.deferred,
            "budgetWaits":waiting,"refusalReasons":reasons,
            "refused":self.views.values().filter(|v| v.refusal.is_some()).count()})
    }
}
