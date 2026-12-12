//! Canvas handles use the file's natural pixels for source rectangles and patterns.
use super::*;
use RequestStatus::WaitingBudget;

pub(super) struct Read {
    source: Option<Arc<SourceOwner>>,
    pub(super) request: Option<(RequestId, u64)>,
    /// This read's own view in the cache, so what a worker asked for it is
    /// never another read's.
    view: u64,
    /// Cleared as the read goes, for a worker that asks for it (`Want`).
    alive: Arc<std::sync::atomic::AtomicBool>,
    /// Retired as the read goes, with whatever a worker asked under it.
    backend: std::sync::Weak<Backend>,
    canvas_generation: u64,
}

impl Default for Read {
    fn default() -> Self {
        static VIEWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            source: None,
            request: None,
            view: VIEWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            alive: Arc::new(true.into()),
            backend: std::sync::Weak::new(),
            canvas_generation: 0,
        }
    }
}

impl Drop for Read {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
        if let Some(backend) = self.backend.upgrade() {
            backend.session.retire_view(ViewKey {
                view: self.view,
                generation: self.canvas_generation,
            });
        }
    }
}

/// A canvas's ask for `source`: the whole picture, halved until its decode
/// fits `available`.
fn demand(
    header: png_decode::Header,
    view: ViewKey,
    source: u64,
    generation: u64,
    available: u64,
) -> Result<Demand, Refusal> {
    let natural = header.metadata.natural;
    let decode =
        sizing::fit(header, (natural.width, natural.height), available).ok_or(Refusal::TooLarge)?;
    Ok(Demand {
        view,
        key: RasterKey {
            source,
            generation,
            pixels: decode.pixels,
            #[cfg(windows)]
            variant: decode.storage(),
            #[cfg(not(windows))]
            variant: exact_raster::variant::SRGB8,
            crop: if header.is_svg() {
                svg_picture::scale_crop(1.0)
            } else {
                decode.crop
            },
        },
        metadata: header.metadata,
        cost: decode.cost,
        priority: Priority::Visible,
        rank: 1,
    })
}

impl Images {
    pub(crate) fn ask_canvas(&mut self, name: String) {
        if name.len() > source_limit(&name) {
            self.canvas_answers
                .push((name, Err("image source exceeds its length limit".into())));
        } else {
            self.canvas_reads.entry(name).or_default();
        }
    }

    pub(crate) fn cancel_canvas(&mut self, name: &str) {
        if let Some(request) = self.canvas_reads.remove(name).and_then(|r| r.request) {
            self.backend.cancel(request.0);
        }
        self.canvas_answers.retain(|(src, _)| src != name);
    }

    pub(crate) fn retain_canvas_reads(&mut self, mut named: impl FnMut(&str) -> bool) {
        self.canvas_reads.retain(|source, read| {
            if named(source) {
                return true;
            }
            if let Some(request) = read.request {
                self.backend.cancel(request.0);
            }
            false
        });
        self.start_canvas_reads();
    }

    pub(crate) fn start_canvas_reads(&mut self) {
        // A part's bytes, subscription and queue place are a canvas read's
        // first. A read waiting for bytes asks the same while parts are held
        // or asked, which then let go, and while a drawn part's bytes return
        // with the next frame (`RevealState::parts_returning`). One refused
        // a subscription or a queue place asks again once they let go.
        let parts = self.has_parts();
        let returning = self.returning_released_bytes();
        let (hold, mut refused) = (parts || self.reveal.parts_returning, None);
        self.canvas_reads.retain(|name, read| {
            if let Some((req, _)) = read.request {
                if let Some(lease) = self.reveal.take_staged(req) {
                    self.backend.cancel(req);
                    self.canvas_answers.push((name.clone(), Ok(lease)));
                    return false;
                }
            }
            let result = read.poll(
                &self.backend,
                &self.assets,
                (self.generation, self.canvas_generation),
                name,
                hold,
                returning,
            );
            match result {
                Ok(None) => true,
                Err(e @ (Refusal::SubscriberLimit | Refusal::QueueFull)) if parts => {
                    // A held part holds a subscription, never a queue place.
                    let held = e == Refusal::SubscriberLimit;
                    refused = Some(held || refused == Some(true));
                    true
                }
                Err(e) if passing(e) => true,
                finished => {
                    if let Some(request) = read.request {
                        self.backend.cancel(request.0);
                    }
                    let answer = finished
                        .map(|lease| lease.expect("completed canvas image"))
                        .map_err(|e| format!("{name}: {}", refusal_text(e)));
                    self.canvas_answers.push((name.clone(), answer));
                    false
                }
            }
        });
        // Parts let go for a read that waits for bytes; one that begins to
        // wait after this look asks the same while they remain.
        let s = &self.backend.session;
        let waits = |r: &Read| {
            r.request
                .is_some_and(|(q, _)| s.status(q) == Some(WaitingBudget))
        };
        if parts && self.canvas_reads.values().any(waits) {
            self.let_go_parts(true);
        }
        if refused.is_some_and(|held| self.let_go_parts(held)) {
            self.start_canvas_reads();
        }
    }
}

impl Read {
    /// `hold`: parts hold bytes a waiting read is first to, or they return
    /// with the next frame, so it asks the same until then.
    fn poll(
        &mut self,
        backend: &Arc<Backend>,
        assets: &Arc<Assets>,
        (generation, canvas_generation): (u64, u64),
        name: &str,
        hold: bool,
        returning: u64,
    ) -> Result<Option<RasterLease>, Refusal> {
        self.backend = Arc::downgrade(backend);
        self.canvas_generation = canvas_generation;
        let view = ViewKey {
            view: self.view,
            generation: canvas_generation,
        };
        // A capture's own pixels, still its file's: taken as asked, with no
        // header to read.
        if self.request.is_none() {
            if let Some(published) = backend.published(generation, name) {
                let demand = Demand {
                    view,
                    priority: Priority::Visible,
                    rank: 1,
                    ..published
                };
                match backend.session.request_cached(demand) {
                    Ok(request) => {
                        self.request = Some((request, published.cost.peak()?));
                        return Ok(backend.session.take_ready(request));
                    }
                    Err(Refusal::SubscriberLimit) => return Err(Refusal::SubscriberLimit),
                    Err(_) => {}
                }
            }
        }
        if self.source.is_none() {
            let source = backend.source(generation, name, assets, false)?;
            source
                .canvas
                .store(true, std::sync::atomic::Ordering::Relaxed);
            self.source = Some(source);
        }
        let source = self.source.as_ref().unwrap().id;
        let mut available = match self.request {
            Some((request, _)) => match backend.session.status(request) {
                Some(RequestStatus::Ready) => return Ok(backend.session.take_ready(request)),
                Some(RequestStatus::Failed(e)) => {
                    backend.cancel(request);
                    self.request = None;
                    return Err(e);
                }
                Some(WaitingBudget) if hold => return Ok(None),
                Some(WaitingBudget) => backend.session.budget(),
                Some(_) => return Ok(None),
                None => {
                    backend.forget(request);
                    self.request = None;
                    backend.session.budget()
                }
            },
            None => backend.session.budget(),
        };
        let mut prepared = backend.prepared(source);
        if matches!(prepared, Some(Prepared::Queued | Prepared::Reading)) {
            let want = Want {
                alive: self.alive.clone(),
                demand: Box::new(move |backend, header| {
                    let budget = backend.session.budget();
                    demand(header, view, source, generation, budget).map(|d| (d, true))
                }),
            };
            if backend.want(self.source.as_ref().unwrap(), want) {
                return Ok(None);
            }
            // Read since: ask now.
            prepared = backend.prepared(source);
        }
        let header = match prepared {
            Some(Prepared::Ready(header)) => header,
            Some(Prepared::Failed(e)) => return Err(e),
            Some(Prepared::Queued | Prepared::Reading) => return Ok(None),
            None => {
                self.source = None;
                return Ok(None);
            }
        };
        if let Some((_, peak)) = self.request {
            let n = header.metadata.natural;
            let fits = |l| sizing::fit(header, (n.width, n.height), l).is_some();
            match sizing::parked(&backend.session, returning, peak, fits) {
                Parked::Hold | Parked::Wait(None) => return Ok(None),
                Parked::Replace(l) | Parked::Wait(Some(l)) => available = l,
            }
        }
        let demand = demand(header, view, source, generation, available)?;
        if let Some((request, _)) = self.request {
            backend.cancel(request);
            self.request = None;
        }
        let request = backend.request(demand, true)?;
        self.request = Some((request, demand.cost.peak()?));
        Ok(backend.session.take_ready(request))
    }
}
