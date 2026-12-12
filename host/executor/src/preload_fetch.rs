//! The preload set's exchanges and idle expiry (LLP 1162.000 D1, D5).
use super::*;
use ibex2::stdlib::fetch_async::{FetchEvents, HeaderCaps};

struct Events {
    generation: usize,
    send: mpsc::Sender<Message>,
    index: usize,
    clock: Arc<dyn Fn() -> Instant + Send + Sync>,
    answered_at: Arc<Mutex<Option<Answered>>>,
    observed: Option<(String, Observer)>,
    visited: Mutex<Vec<String>>,
}
impl FetchEvents for Events {
    fn outcome(&self, result: Result<Collected, HostError>) {
        let at = (self.clock)();
        *self.answered_at.lock().unwrap() = Some(Answered {
            at,
            visited: std::mem::take(&mut *self.visited.lock().unwrap()),
        });
        if result.is_ok() {
            if let Some((name, observer)) = &self.observed {
                notify_observer(observer, name, Observation::Complete);
            }
        }
        let _ = self
            .send
            .send(Message::Reply(self.index, self.generation, result, at));
    }
    fn next_hop(&self, url: &str, start: Box<dyn FnOnce() + Send>) {
        self.visited.lock().unwrap().push(url.into());
        let _ = self.send.send(Message::Hop(start));
    }
}

fn finish(
    cache: &mut cache::Cache,
    index: usize,
    generation: usize,
    result: Result<Collected, HostError>,
    completed: Instant,
) {
    let held = &cache.preloads[index];
    if held.generation != generation {
        return;
    }
    let ReplyState::Pending { due, .. } = &held.reply else {
        return;
    };
    if completed >= *due {
        drop_held(cache, index, Event::Cancelled);
        return;
    }
    let reply = match result {
        Ok(reply) => reply,
        Err(e) => {
            let event = match e {
                HostError::Denied { .. } | HostError::DeniedRedirect { .. } => Event::RefusedGrant,
                _ => Event::Failed,
            };
            drop_held(cache, index, event);
            return;
        }
    };
    let visited = std::mem::take(
        &mut held
            .answered_at
            .as_ref()
            .expect("pending exchange")
            .lock()
            .unwrap()
            .as_mut()
            .expect("completed exchange")
            .visited,
    );
    let started = held.started;
    let request = held.request.as_ref().expect("pending request");
    let mut response = Response {
        status: reply.status,
        headers: reply.headers.entries().to_vec(),
        body: reply.body,
    };
    if response.headers.iter().any(|(name, _)| {
        name.eq_ignore_ascii_case("set-cookie") || name.eq_ignore_ascii_case("set-cookie2")
    }) {
        drop_held(cache, index, Event::Refused);
        return;
    }
    let bytes = response_bytes(&response)
        + visited.capacity() * std::mem::size_of::<String>()
        + visited.iter().map(String::capacity).sum::<usize>()
        + std::mem::size_of::<Held>()
        + held.name.capacity()
        + held.origin.capacity()
        + held.secrets.capacity() * std::mem::size_of::<String>()
        + held.secrets.iter().map(String::capacity).sum::<usize>()
        + held.key.method.capacity()
        + held.key.url.capacity()
        + cache::header_bytes(&held.key.headers)
        + request.method.capacity()
        + request.url.capacity()
        + request.body.capacity()
        + request.grants.as_ref().map_or(0, String::capacity)
        + request.preload.as_ref().map_or(0, |name| name.len())
        + request.protocols.capacity() * std::mem::size_of::<String>()
        + request
            .protocols
            .iter()
            .map(String::capacity)
            .sum::<usize>()
        + cache::header_bytes(&request.headers)
        + std::mem::size_of::<Mutex<Option<Answered>>>()
        + 2 * std::mem::size_of::<usize>();
    let request = request.clone();
    if bytes > cache::MAX_ENTRY || !cache.room(bytes) {
        drop_held(cache, index, Event::Oversized);
        return;
    }
    let used = cache.touch();
    cache.preloads[index].reply = ReplyState::Ready(Ready {
        response: response.clone(),
        visited,
        completed,
        bytes,
        used,
    });
    cache.charge(bytes);
    cache::store_preload(
        cache,
        index,
        &request,
        &mut response,
        started,
        reply.redirected,
    );
}

fn worker_pool(
    destination: &Arc<Location>,
) -> std::io::Result<ibex2::stdlib::fetch_async::BoundedWorkerPool> {
    #[cfg(test)]
    if destination.fail_pool.swap(false, Ordering::Relaxed) {
        return Err(std::io::Error::other("injected preload pool failure"));
    }
    let guards: Vec<_> = (0..MAX_PRELOADS)
        .map(|_| ThreadGuard::new(destination))
        .collect();
    ibex2::stdlib::fetch_async::BoundedWorkerPool::with_worker_guards(guards, MAX_PRELOADS)
}

pub(super) fn run(
    destination: &Arc<Location>,
    send: &mpsc::Sender<Message>,
    receive: mpsc::Receiver<Message>,
    lane: &Lane,
) {
    let mut launch_workers = None;
    let mut prefetch_workers = None;
    let _closed = CloseGuard(destination.clone());
    loop {
        let mut release_launch = false;
        let delay = update(destination, |cache| {
            expire(cache);
            release_launch = matches!(cache.preload_wait, NameWait::Idle | NameWait::Ended)
                && !cache
                    .preloads
                    .iter()
                    .any(|p| !p.prefetch && matches!(p.reply, ReplyState::Pending { .. }));
            let now = (cache.clock)();
            cache
                .preloads
                .iter()
                .filter_map(|p| match &p.reply {
                    ReplyState::Pending { due, .. } => Some(*due),
                    ReplyState::Ready(r) => Some(r.completed + HOLD),
                    ReplyState::Gone => None,
                })
                .chain(pending_due(cache))
                .min()
                .map(|at| at.saturating_duration_since(now))
        });
        if release_launch {
            launch_workers = None;
        }
        let Some(delay) = delay else {
            return;
        };
        let message = match delay {
            Some(delay) => receive.recv_timeout(delay),
            None => receive
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(Message::Start(indices, grants)) => {
                let prefetch = update(destination, |cache| {
                    indices
                        .first()
                        .is_some_and(|(i, _)| cache.preloads[*i].prefetch)
                })
                .unwrap_or(false);
                let pool = if prefetch {
                    if prefetch_workers.is_none() {
                        match worker_pool(destination) {
                            Ok(pool) => prefetch_workers = Some(Arc::new(pool)),
                            Err(_) => {
                                update(destination, |cache| {
                                    for (i, generation) in indices {
                                        if cache.preloads[i].generation == generation {
                                            drop_held(cache, i, Event::Cancelled);
                                        }
                                    }
                                });
                                continue;
                            }
                        }
                    }
                    prefetch_workers.as_ref().unwrap().clone()
                } else {
                    // One pool of every worker a launch may use: a request queued on a smaller pool waits behind a
                    // slow one while another pool's worker is idle
                    if launch_workers.is_none() {
                        match worker_pool(destination) {
                            Ok(pool) => launch_workers = Some(Arc::new(pool)),
                            Err(_) => return,
                        }
                    }
                    launch_workers.as_ref().unwrap().clone()
                };
                start_indices(destination, send, lane, &grants, &pool, indices)
            }
            Ok(Message::Reply(i, generation, result, at)) => {
                update(destination, |c| finish(c, i, generation, result, at));
            }
            Ok(Message::Hop(start)) => start(),
            Ok(Message::Barrier(ready)) => {
                let _ = ready.send(());
            }
            Ok(Message::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(Message::Tick) | Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

struct CloseGuard(Arc<Location>);
impl Drop for CloseGuard {
    fn drop(&mut self) {
        #[cfg(test)]
        if let Some((reached, resume)) = self.0.before_close.lock().unwrap().take() {
            let _ = reached.send(());
            let _ = resume.recv_timeout(Duration::from_secs(10));
        }
        update(&self.0, close);
    }
}

fn start_indices(
    destination: &Arc<Location>,
    send: &mpsc::Sender<Message>,
    lane: &Lane,
    launch_grants: &str,
    workers: &Arc<ibex2::stdlib::fetch_async::BoundedWorkerPool>,
    indices: Vec<(usize, usize)>,
) {
    for (i, generation) in indices {
        let start = update(destination, |cache| {
            expire(cache);
            let held = &cache.preloads[i];
            if held.generation != generation {
                return None;
            }
            let ReplyState::Pending { abort, .. } = &held.reply else {
                return None;
            };
            let request = held.request.as_ref().expect("pending request");
            if !valid_request(request) {
                drop_held(cache, i, Event::Refused);
                return None;
            }
            if cache::granted(launch_grants, request).is_err() {
                drop_held(cache, i, Event::RefusedGrant);
                return None;
            }
            let start = (
                request.clone(),
                abort.clone(),
                launch_grants.to_owned(),
                cache.clock.clone(),
                held.answered_at.as_ref().expect("pending exchange").clone(),
                held.observer.clone().map(|o| (held.name.clone(), o)),
                held.fixture.clone(),
            );
            if !held.prefetch {
                cache.record_preload_fact(held.fact(Event::Sent));
            }
            Some(start)
        })
        .flatten();
        let Some((request, abort, grants, clock, answered_at, observed, fixture)) = start else {
            continue;
        };
        let fixture = fixture.map(|work| super::super::outcome::fixture_fetch(&grants, work));
        let grants = exact_data::storage::scope(&grants, request.grants.as_deref())
            .and_then(|s| ibex2::grant::GrantSet::parse(&exact_runner::io_grants(s)))
            .expect("checked grants");
        let fetch = match fixture {
            Some(fetch) => fetch.with_grants(grants),
            None => lane.endow(grants).fetch,
        };
        let fetch = reach::gate_fetch(fetch, &request, None);
        let transport = Arc::new(fetch.blocking_adapter(workers.clone()));
        let visited = Mutex::new(vec![request.url.clone()]);
        let timeout = request.timeout_ms;
        let invalidates = cache::unsafe_method(&request.method);
        let mut req = fetch_request(request, false);
        req.collected = true;
        if invalidates {
            let destination = destination.clone();
            req.received = Some(ibex2::stdlib::fetch::Received(Arc::new(
                move |method, url, status, headers| {
                    if cache::unsafe_method(method) {
                        update(&destination, |cache| {
                            cache::invalidate_preload_head(cache, url, status, headers.entries())
                        });
                    }
                },
            )));
        }
        req.max_body = Some(cache::MAX_ENTRY);
        req.timeout = timeout.map(|ms| Duration::from_millis(u64::from(ms) + 1_000));
        // A preload is asked for by nobody yet: Low Data Mode refuses it (LLP 1162 D7; LLP 1162.000 D1).
        req.speculative = true;
        if let Some((name, observer)) = &observed {
            notify_observer(observer, name, Observation::Handed);
        }
        fetch.start_async(
            transport.clone(),
            req,
            None,
            abort.signal(),
            HeaderCaps {
                bytes: MAX_HEADERS,
                entries: 1024,
            },
            Arc::new(Events {
                send: send.clone(),
                index: i,
                generation,
                clock,
                answered_at,
                observed,
                visited,
            }),
        );
    }
}
