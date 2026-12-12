//! Deterministic turns of the real worker loop, without process-pool competitors.
use super::*;
use exact_raster::{Demand, Priority, RasterKey, ViewKey};
use std::sync::atomic::{AtomicUsize, Ordering};

type Events = Arc<Mutex<Vec<&'static str>>>;

fn workers() -> Workers {
    Workers {
        gate: Gate::new(),
        backends: Mutex::new(Vec::new()),
        cursor: Mutex::new(0),
    }
}
fn pixels() -> Arc<[u8]> {
    let mut pixmap = tiny_skia::Pixmap::new(3, 3).unwrap();
    pixmap.fill(tiny_skia::Color::WHITE);
    pixmap.encode_png().unwrap().into()
}
struct Known {
    backend: Arc<Backend>,
    _assets: Arc<Assets>,
    _sources: Vec<Arc<SourceOwner>>,
    demands: Vec<Demand>,
}
impl Known {
    fn new(workers: &Workers, events: &Events, decoded: &Arc<AtomicUsize>) -> Self {
        let backend = Backend::for_workers(workers);
        let generation = backend.generation();
        let bytes = pixels();
        let assets = Arc::new(Assets::selected(
            Default::default(),
            Arc::new(move |_| Ok(Some(bytes.clone()))),
        ));
        let mut sources = Vec::new();
        let mut demands = Vec::new();
        for id in 1..=2 {
            let source = backend
                .source(generation, &id.to_string(), &assets, false)
                .unwrap();
            assert!(backend.prepare());
            let Prepared::Ready(header) = backend.prepared(source.id).unwrap() else {
                panic!("fixture header")
            };
            let plan = png_decode::DecodePlan::new(header, (3, 3)).unwrap();
            demands.push(Demand {
                key: RasterKey {
                    source: source.id,
                    generation,
                    pixels: plan.pixels,
                    variant: 1,
                    crop: exact_raster::Crop::default(),
                },
                view: ViewKey {
                    view: id,
                    generation,
                },
                metadata: header.metadata,
                cost: plan.cost,
                priority: Priority::Visible,
                rank: 0,
            });
            sources.push(source);
        }
        let events = events.clone();
        let decoded = decoded.clone();
        *backend.hook.lock().unwrap() = Some(Arc::new(move |_, _| {
            decoded.fetch_add(1, Ordering::SeqCst);
            events.lock().unwrap().push("decode");
        }));
        Self {
            backend,
            _assets: assets,
            _sources: sources,
            demands,
        }
    }
    fn enqueue(&self) {
        for demand in &self.demands {
            self.backend.request(*demand, false).unwrap();
        }
    }
}
fn metadata(workers: &Workers, events: &Events, name: &'static str) -> (Arc<Backend>, Arc<Assets>) {
    let backend = Backend::for_workers(workers);
    let events = events.clone();
    let bytes = pixels();
    let assets = Arc::new(Assets::selected(
        Default::default(),
        Arc::new(move |_| {
            events.lock().unwrap().push(name);
            Ok(Some(bytes.clone()))
        }),
    ));
    (backend, assets)
}

#[test]
fn metadata_arriving_after_the_scan_is_not_lost_before_an_unbounded_wait() {
    let workers = workers();
    let events = Events::default();
    let (backend, assets) = metadata(&workers, &events, "metadata");
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let mut source = None;
            let mut turn = true;
            workers.turn(&mut turn, || {
                source = Some(
                    backend
                        .source(backend.generation(), "new", &assets, false)
                        .unwrap(),
                );
            });
            workers.turn(&mut turn, || {
                panic!("the announced header must be prepared")
            });
            done_tx.send(()).unwrap();
            drop(source);
        });
        let completed = done_rx.recv_timeout(Duration::from_secs(3));
        // Release a missed wake before joining, so a regression cannot strand
        // the scoped thread. The timeout only bounds a hang, not performance.
        backend.session.wake();
        worker.join().unwrap();
        completed.unwrap();
    });
    assert_eq!(*events.lock().unwrap(), ["metadata"]);
}

#[test]
fn waited_decode_must_give_the_next_turn_to_metadata() {
    let workers = workers();
    let events = Events::default();
    let known = Known::new(&workers, &events, &Arc::new(AtomicUsize::new(0)));
    let (b, assets) = metadata(&workers, &events, "metadata");
    let mut queued = None;
    let mut turn = true;
    workers.turn(&mut turn, || {
        // Work arrives after this worker's empty metadata scan, before wait_decode.
        queued = Some(b.source(b.generation(), "new", &assets, false).unwrap());
        known.enqueue();
    });
    assert_eq!(*events.lock().unwrap(), ["decode"]);
    workers.turn(&mut turn, || panic!("ready work must not wait"));
    assert_eq!(*events.lock().unwrap(), ["decode", "metadata"]);
    drop(queued);
}

#[test]
fn competing_metadata_turns_still_leave_known_decode_progress() {
    let workers = workers();
    let events = Events::default();
    let known = Known::new(&workers, &events, &Arc::new(AtomicUsize::new(0)));
    let (b, ba) = metadata(&workers, &events, "metadata-b");
    let (c, ca) = metadata(&workers, &events, "metadata-c");
    let _b = b.source(b.generation(), "new", &ba, false).unwrap();
    let _c = c.source(c.generation(), "new", &ca, false).unwrap();
    known.enqueue();
    let mut turn = false;
    for _ in 0..4 {
        workers.turn(&mut turn, || panic!("ready work must not wait"));
    }
    let events = events.lock().unwrap();
    assert_eq!(events[0], "decode");
    assert_eq!(events[2], "decode");
    assert!(events[1].starts_with("metadata-") && events[3].starts_with("metadata-"));
    assert_ne!(events[1], events[3]);
}

#[test]
fn metadata_already_claimed_does_not_block_other_workers_decode_progress() {
    let workers = workers();
    let events = Events::default();
    let decoded = Arc::new(AtomicUsize::new(0));
    let known: Vec<_> = (0..4)
        .map(|_| Known::new(&workers, &events, &decoded))
        .collect();
    let b = Backend::for_workers(&workers);
    let (claimed_tx, claimed_rx) = std::sync::mpsc::sync_channel(1);
    let (release_tx, release_rx) = std::sync::mpsc::sync_channel(1);
    let release_rx = Mutex::new(release_rx);
    let observed = Arc::new(AtomicUsize::new(usize::MAX));
    let late = observed.clone();
    let count = decoded.clone();
    let bytes = pixels();
    let assets = Arc::new(Assets::selected(
        Default::default(),
        Arc::new(move |_| {
            claimed_tx.send(()).unwrap();
            release_rx
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| e.to_string())?;
            late.store(count.load(Ordering::SeqCst), Ordering::SeqCst);
            Ok(Some(bytes.clone()))
        }),
    ));
    let source = b.source(b.generation(), "new", &assets, false).unwrap();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| workers.turn(&mut true, || panic!("metadata available")));
        claimed_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(b.prepared(source.id), Some(Prepared::Reading)));
        for a in &known {
            a.enqueue();
        }
        let mut turn = false;
        for _ in 0..8 {
            workers.turn(&mut turn, || {});
        }
        let count = decoded.load(Ordering::SeqCst);
        // Release before assertions so the scoped worker cannot be stranded.
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        assert_eq!(count, 8);
        assert_eq!(
            observed.load(Ordering::SeqCst),
            8,
            "a late callback sample can exceed four after prompt metadata admission"
        );
    });
}

#[test]
fn all_live_source_cap_refuses_atomically_and_dead_indices_are_reclaimed() {
    let backend = Backend::new();
    let assets = Arc::new(Assets::embedded(Default::default()));
    let generation = backend.generation();
    let cap = SUBSCRIPTIONS + COLD_ENTRIES + 2;
    let mut owners = Vec::new();
    for n in 0..cap {
        let owner = backend
            .source(generation, &n.to_string(), &assets, false)
            .unwrap();
        *owner.prepared.lock().unwrap() = Prepared::Failed(Refusal::DecodeFailed);
        owners.push(owner);
    }
    let next = backend.state.lock().unwrap().next_source;
    assert!(matches!(
        backend.source(generation, "overflow", &assets, false),
        Err(Refusal::QueueFull)
    ));
    assert_eq!(backend.sources(), cap);
    assert_eq!(backend.state.lock().unwrap().next_source, next);
    drop(owners.pop());
    // A metadata scan can briefly own the dropped source. Let it finish.
    let start = std::time::Instant::now();
    while backend.sources() == cap {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "hang, not a budget"
        );
        std::thread::yield_now();
    }
    let replacement = backend
        .source(generation, "replacement", &assets, false)
        .unwrap();
    assert_eq!(replacement.id, next);
    assert_eq!(backend.sources(), cap);
}

#[test]
fn app_file_overwrite_removal_and_recreation_invalidate_cached_source() {
    // `set_roots` moves the process's `app:/` directories.
    if !crate::own_process() {
        return;
    }
    let base = std::env::temp_dir().join(format!("exact-painted-app-stamp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let data = base.join("data");
    let cache = base.join("cache");
    let tmp = base.join("tmp");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    crate::picker::set_roots(data, cache.clone(), tmp);

    // No worker reads this backend's sources: one that has failed failed at its ask.
    let workers = Workers::isolated(Gate::with_limits(1, exact_raster::DELIVERY_CELLS));
    let backend = Backend::for_workers_local(&workers);
    let assets = Arc::new(Assets::embedded(Default::default()));
    let generation = backend.generation();
    let path = "app:/cache/avatar.png";
    let disk = cache.join("avatar.png");
    let staging = cache.join("avatar.png.next");

    // A missing file fails at its ask and wakes its readers, who share the
    // failure until the file appears.
    let revision = *backend.revision.lock().unwrap();
    let missing = backend.source(generation, path, &assets, false).unwrap();
    assert!(matches!(
        backend.prepared(missing.id),
        Some(Prepared::Failed(Refusal::DecodeFailed))
    ));
    assert_eq!(*backend.revision.lock().unwrap(), revision + 1);
    let shared = backend.source(generation, path, &assets, false).unwrap();
    assert_eq!(shared.id, missing.id);
    std::fs::write(&disk, b"aaaa").unwrap();
    let first = backend.source(generation, path, &assets, false).unwrap();
    assert_ne!(first.id, missing.id);

    // Unchanged file reuses the cached source id.
    let same = backend.source(generation, path, &assets, false).unwrap();
    assert_eq!(same.id, first.id);

    // Same-size atomic replace (new inode) invalidates even within the same clock tick.
    std::fs::write(&staging, b"bbbb").unwrap();
    std::fs::rename(&staging, &disk).unwrap();
    let replaced = backend.source(generation, path, &assets, false).unwrap();
    assert_ne!(replaced.id, first.id);

    // Removal invalidates so deleted files never serve stale cached pixels.
    std::fs::remove_file(&disk).unwrap();
    let removed = backend.source(generation, path, &assets, false).unwrap();
    assert_ne!(removed.id, replaced.id);
    let gone = backend.source(generation, path, &assets, false).unwrap();
    assert_eq!(gone.id, removed.id);

    drop((missing, shared, first, same, replaced, removed, gone));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn published_capture_and_cold_app_decode_evict_on_inplace_rewrite_and_rest() {
    if !crate::own_process() {
        return;
    }
    let base =
        std::env::temp_dir().join(format!("exact-painted-app-publish-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let data = base.join("data");
    let cache = base.join("cache");
    let tmp = base.join("tmp");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&cache).unwrap();
    std::fs::create_dir_all(&tmp).unwrap();
    crate::picker::set_roots(data, cache.clone(), tmp);

    let png = |color: tiny_skia::Color| {
        let mut pixmap = tiny_skia::Pixmap::new(4, 4).unwrap();
        pixmap.fill(color);
        let encoded = pixmap.encode_png().unwrap();
        (encoded, pixmap)
    };
    let (red_bytes, red_pixels) = png(tiny_skia::Color::from_rgba8(240, 20, 60, 255));
    let (blue_bytes, blue_pixels) = png(tiny_skia::Color::from_rgba8(60, 20, 240, 255));
    assert_eq!(red_bytes.len(), blue_bytes.len());

    let workers = Workers::isolated(Gate::with_limits(1, exact_raster::DELIVERY_CELLS));
    let backend = Backend::for_workers_local(&workers);
    let assets = Arc::new(Assets::embedded(Default::default()));
    let generation = backend.generation();
    let publisher = super::super::Publisher::new(&backend, generation);

    // 1. A same-length in-place rewrite that restores mtime invalidates both
    //    a cold `app:/` decode and a capture's published pixels (and forgets the
    //    stale published pixels immediately).
    let path = "app:/cache/capture.png";
    let disk = cache.join("capture.png");
    std::fs::write(&disk, &red_bytes).unwrap();
    let original_mtime = std::fs::metadata(&disk).unwrap().modified().unwrap();

    let source = backend.source(generation, path, &assets, false).unwrap();
    assert!(backend.prepare());
    let Prepared::Ready(header) = backend.prepared(source.id).unwrap() else {
        panic!("expected ready header");
    };
    let plan = png_decode::DecodePlan::new(header, (4, 4)).unwrap();
    let req = backend
        .request(
            Demand {
                key: RasterKey {
                    source: source.id,
                    generation,
                    pixels: plan.pixels,
                    crop: plan.crop,
                    variant: exact_raster::variant::SRGB8,
                },
                view: ViewKey {
                    view: 1,
                    generation,
                },
                metadata: header.metadata,
                cost: plan.cost,
                priority: Priority::Visible,
                rank: 0,
            },
            false,
        )
        .unwrap();
    let mut turn = false;
    workers.turn(&mut turn, || {});
    let lease = backend.session.take_ready(req).expect("decoded app:/ file");
    backend.cancel(req);
    drop(lease);
    drop(source);
    assert!(
        backend.session.stats().resident_bytes > 0,
        "decode stays cold while file is unchanged"
    );

    publisher.offer(
        path,
        super::super::PublishedImage::new(&red_bytes, red_pixels.clone()).unwrap(),
    );
    assert!(backend.published(generation, path).is_some());

    // Rewrite in place with identical byte length and restored modification time.
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(&disk)
        .unwrap();
    file.write_all(&blue_bytes).unwrap();
    file.set_modified(original_mtime).unwrap();
    drop(file);

    assert!(
        backend.published(generation, path).is_none(),
        "same-length rewrite with restored mtime invalidates published capture"
    );
    let next = backend.source(generation, path, &assets, false).unwrap();
    assert_eq!(
        backend.session.stats().resident_bytes,
        0,
        "stale cold decode and published pixels are dropped immediately"
    );
    drop(next);

    // 2. `forget_source` preserves a fresh publication whose file still matches
    //    (`publish_image` notifies `picture_changed` immediately after `offer`),
    //    and drops it once the file changes or vanishes; rest trim drops it too.
    let path2 = "app:/cache/untaken.png";
    let disk2 = cache.join("untaken.png");
    std::fs::write(&disk2, &blue_bytes).unwrap();
    publisher.offer(
        path2,
        super::super::PublishedImage::new(&blue_bytes, blue_pixels.clone()).unwrap(),
    );
    assert!(backend.session.stats().resident_bytes > 0);
    backend.forget_source(generation, path2);
    assert!(
        backend.published(generation, path2).is_some(),
        "forget_source keeps a freshly offered publication matching the file on disk"
    );
    std::fs::remove_file(&disk2).unwrap();
    backend.forget_source(generation, path2);
    assert_eq!(
        backend.session.stats().resident_bytes,
        0,
        "forget_source drops stale untaken published capture pixels"
    );

    std::fs::write(&disk2, &blue_bytes).unwrap();
    publisher.offer(
        path2,
        super::super::PublishedImage::new(&blue_bytes, blue_pixels.clone()).unwrap(),
    );
    assert!(backend.session.stats().resident_bytes > 0);
    std::fs::remove_file(&disk2).unwrap();
    backend.trim_app_files(generation, false);
    assert_eq!(
        backend.session.stats().resident_bytes,
        0,
        "trim_app_files drops untaken published pixels once file is removed"
    );

    // 3. Even when the file still exists, a hidden/memory rest drops untaken
    //    published captures, while a non-hidden trim keeps unchanged ones.
    std::fs::write(&disk2, &blue_bytes).unwrap();
    publisher.offer(
        path2,
        super::super::PublishedImage::new(&blue_bytes, blue_pixels).unwrap(),
    );
    backend.trim_app_files(generation, false);
    assert!(backend.published(generation, path2).is_some());
    backend.trim_app_files(generation, true);
    assert_eq!(backend.session.stats().resident_bytes, 0);
    assert!(backend.published(generation, path2).is_none());

    drop(publisher);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn published_capture_filter_enforces_ordinary_2048_side_cap() {
    let px = |width, height| exact_raster::PixelSize { width, height };
    // A 2800^2 published capture is within 2.5x of 2048^2 by area, yet must not serve
    // a 2048-capped ordinary view (canvas and explicit >2048 demands still adopt it).
    assert!(!published_fits(px(2800, 2800), px(2048, 2048), false));
    assert!(!published_fits(px(2800, 2800), px(1800, 1800), false));
    assert!(published_fits(px(2800, 2800), px(2048, 2048), true));
    assert!(published_fits(px(2800, 2800), px(2800, 2800), false));
    assert!(published_fits(px(2048, 2048), px(1500, 1500), false));
    assert!(!published_fits(px(2048, 2048), px(1024, 1024), false));
}
