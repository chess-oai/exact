//! Origin cache revalidation (LLP 1048.000 D11).
use super::*;
use std::time::Instant;

static STALE_READS: AtomicUsize = AtomicUsize::new(0);
static FLAKY_READS: AtomicUsize = AtomicUsize::new(0);
static DRAIN_READS: AtomicUsize = AtomicUsize::new(0);
static RACE_READS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn answer(id: &str) -> Result<Answer, DataError> {
    match id {
        "race-probe" => {
            let n = RACE_READS.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 2 {
                std::thread::sleep(Duration::from_millis(800));
            }
            Ok(Answer::Now(post(&format!("Race {n}"))))
        }
        // Slow enough that requests made while it refreshes find it running.
        "stale-probe" => {
            std::thread::sleep(Duration::from_millis(1500));
            Ok(Answer::Now(post(&format!(
                "Stale {}",
                STALE_READS.fetch_add(1, Ordering::SeqCst) + 1
            ))))
        }
        "drain-probe" => {
            std::thread::sleep(Duration::from_millis(1500));
            Ok(Answer::Now(post(&format!(
                "Drain {}",
                DRAIN_READS.fetch_add(1, Ordering::SeqCst) + 1
            ))))
        }
        "flaky-probe" if FLAKY_READS.fetch_add(1, Ordering::SeqCst) > 0 => {
            Err(DataError::Unavailable("flaky".into()))
        }
        id => Ok(Answer::Now(post(&format!("Post {id}")))),
    }
}

/// A server whose kept pages live `lifetime` (and as long again stale).
fn stale_server(name: &str, lifetime: Duration) -> Served {
    super::super::warm_transport();
    let dist = dist(name);
    let mut served = run(Serve {
        dist: dist.to_path_buf(),
        port: 0,
        name: "Blog".into(),
        origin: Some("https://blog.test".into()),
        deadline: Duration::from_secs(10),
        renders: 2,
        queue: 8,
        viewport: Default::default(),
        lifetime,
        generations: None,
    });
    served.dist = Some(dist);
    served
}

/// A kept page past its lifetime is sent at once within its
/// `stale-while-revalidate` window while one render replaces it, marked so a
/// shared cache keeps it seconds, not another lifetime; a failed refresh keeps
/// the old page until the window ends. The probe's render takes 1.5 s, so the
/// requests made during its refresh find it running however slow the host.
#[test]
fn a_stale_kept_page_is_sent_at_once_while_one_render_replaces_it() {
    let lifetime = Duration::from_secs(4);
    let served = stale_server("stale", lifetime);
    let addr = served.addr;
    assert!(get(addr, "/post/stale-probe").2.contains("Stale 1"));
    // From the page's answer, so a slow first render can't eat into the window.
    let made = Instant::now();
    let fresh = get(addr, "/post/stale-probe").1;
    assert!(header(&fresh, "cache-control")
        .unwrap()
        .contains("s-maxage=4"));
    std::thread::sleep(lifetime + Duration::from_millis(300));
    for _ in 0..3 {
        let asked = Instant::now();
        let (status, headers, body) = get(addr, "/post/stale-probe");
        assert_eq!(status, 200);
        assert!(body.contains("Stale 1"), "{body}");
        assert!(
            asked.elapsed() < Duration::from_secs(1),
            "a stale page waited for its render"
        );
        // A shared cache keeps it seconds, and never past the window.
        let left = (lifetime * 2).saturating_sub(made.elapsed()).as_secs() + 1;
        let share = header(&headers, "cache-control")
            .and_then(|c| c.strip_prefix("public, max-age=0, s-maxage="))
            .and_then(|s| s.parse::<u64>().ok())
            .expect("a stale page's s-maxage");
        assert!(
            (1..=5.min(left)).contains(&share),
            "s-maxage={share}, {left}s of window left"
        );
        assert_eq!(header(&headers, "age"), None);
    }
    while !get(addr, "/post/stale-probe").2.contains("Stale 2") {
        assert!(
            made.elapsed() < lifetime * 2,
            "not replaced within its window"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // One refresh for every stale request.
    assert_eq!(STALE_READS.load(Ordering::SeqCst), 2);

    assert!(get(addr, "/post/flaky-probe")
        .2
        .contains("Post flaky-probe"));
    let made = Instant::now();
    std::thread::sleep(lifetime + Duration::from_millis(300));
    assert!(get(addr, "/post/flaky-probe")
        .2
        .contains("Post flaky-probe"));
    std::thread::sleep(Duration::from_millis(500));
    // Its refresh failed: the old page stays for the rest of the window...
    let (status, _, body) = get(addr, "/post/flaky-probe");
    assert_eq!(status, 200);
    assert!(body.contains("Post flaky-probe"), "{body}");
    assert!(FLAKY_READS.load(Ordering::SeqCst) >= 2);
    // ...and not after it.
    std::thread::sleep(
        (made + lifetime * 2 + Duration::from_millis(300))
            .saturating_duration_since(Instant::now()),
    );
    assert!(!get(addr, "/post/flaky-probe")
        .2
        .contains("Post flaky-probe"));
}

/// A drain waits for a page's refresh, as it waits for the renders it took.
#[test]
fn a_drain_waits_for_a_stale_page_s_refresh() {
    let lifetime = Duration::from_secs(1);
    let served = stale_server("stale-drain", lifetime);
    let addr = served.addr;
    assert!(get(addr, "/post/drain-probe").2.contains("Drain 1"));
    std::thread::sleep(lifetime + Duration::from_millis(300));
    assert!(get(addr, "/post/drain-probe").2.contains("Drain 1"));
    drop(served);
    assert_eq!(
        DRAIN_READS.load(Ordering::SeqCst),
        2,
        "the server stopped before its refresh ended"
    );
}

#[test]
fn a_slow_refresh_cannot_replace_a_newer_forced_render() {
    let lifetime = Duration::from_secs(2);
    let served = stale_server("stale-race", lifetime);
    let addr = served.addr;
    let path = "/post/race-probe";
    assert!(get(addr, path).2.contains("Race 1"));
    std::thread::sleep(lifetime + Duration::from_millis(100));
    assert!(get(addr, path).2.contains("Race 1"));
    let start = Instant::now();
    while RACE_READS.load(Ordering::SeqCst) < 2 {
        assert!(start.elapsed() < lifetime, "no refresh started");
        std::thread::sleep(Duration::from_millis(5));
    }
    let forced = fetch(
        addr,
        "GET /post/race-probe HTTP/1.1\r\nCache-Control: no-cache\r\n\r\n",
    );
    assert!(forced.2.contains("Race 3"));
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(get(addr, path).2, forced.2);
}
