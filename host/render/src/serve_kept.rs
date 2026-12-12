//! Cached pages and background revalidation (LLP 1048.000 D10, D11).
use super::*;

pub(super) enum Render<'a> {
    Request(Option<&'a mut TcpStream>),
    // Each insertion creates its own compression slot. A weak reference
    // identifies that insertion even if a replacement has identical HTML.
    Refresh(std::sync::Weak<OnceLock<encode::Best>>),
}

/// How long a shared cache may keep a stale page it was sent: about as long
/// as its refresh takes, so the next request after that gets the new page.
const STALE_SHARE: Duration = Duration::from_secs(5);

/// A kept page sent past its lifetime: a shared cache may keep it for
/// [`STALE_SHARE`] at most, and never past its window (`left`). It carries
/// no `Age`, which would be past that `s-maxage`: a cache that read the
/// stored lifetime and ignored `Age` would keep it for a whole lifetime more.
pub(super) fn stale(mut response: Response, left: Duration) -> Response {
    let share = left.min(STALE_SHARE).as_secs();
    response
        .headers
        .retain(|(name, _)| *name != "Cache-Control");
    response.header(
        "Cache-Control",
        format!("public, max-age=0, s-maxage={share}"),
    )
}

/// Takes a kept page off `Shared::refreshing` when its refresh ends, a
/// panicking one too, as `shared_cache::Refresh` does for a refetch.
struct Refreshing {
    shared: Arc<Shared>,
    key: (String, String),
}

impl Drop for Refreshing {
    fn drop(&mut self) {
        self.shared.refreshing.lock().unwrap().remove(&self.key);
    }
}

/// Replace a kept page past its lifetime with a render on a thread of its
/// own, as the HTTP cache refetches a stale reply (`shared_cache::refresh`):
/// one per page at a time, at most `renders` at once (a page asked while
/// they run is sent stale and asks again). A render that fails or is not
/// kept leaves the old page, which ends with its window.
pub(super) fn refresh<D: DataSource + 'static>(
    request: &Request,
    policy: Option<RenderPolicy>,
    notfound: bool,
    page: &CachedPage,
    shared: &Arc<Shared>,
    data: fn() -> D,
) {
    let key = (request.target.clone(), page.class.clone());
    let old = Arc::downgrade(&page.best);
    {
        // Under the lock a drain reads: a refresh it doesn't see never starts.
        let mut refreshing = shared.refreshing.lock().unwrap();
        if shared.stop.load(Ordering::SeqCst)
            || refreshing.contains(&key)
            || refreshing.len() >= shared.serve.renders.max(1)
        {
            return;
        }
        refreshing.insert(key.clone());
    }
    let guard = Refreshing {
        shared: shared.clone(),
        key,
    };
    let request = Request {
        method: "GET".into(),
        target: request.target.clone(),
        if_none_match: None,
        revalidate: true,
        no_store: false,
        accepts: Accepts::default(),
        cdn: false,
        dictionary: None,
        navigate: false,
        keep: false,
        hints: request.hints,
        faults: None,
    };
    // A thread that cannot start drops the guard with its closure.
    let _ = std::thread::Builder::new()
        .name("render-page-refresh".into())
        .spawn(move || {
            let shared = guard.shared.clone();
            crate::executor::set_http_cache(shared.http_cache.clone());
            render_kept(
                &request,
                policy,
                notfound,
                None,
                &shared,
                data,
                Render::Refresh(old),
            );
            crate::shutdown_render_thread();
            drop(guard);
        });
}

/// A miss on a kept route: render, keep the page, and send it as the other
/// kept pages go.
pub(super) fn render_kept<D: DataSource + 'static>(
    request: &Request,
    policy: Option<RenderPolicy>,
    notfound: bool,
    wanted: Option<&str>,
    shared: &Arc<Shared>,
    data: fn() -> D,
    render: Render<'_>,
) -> Response {
    // Render without holding the cache lock. A concurrent miss may render too;
    // it never delays an unrelated route or holds a module realm in the cache.
    let unconditional = Request {
        method: request.method.clone(),
        target: request.target.clone(),
        if_none_match: None,
        revalidate: true,
        no_store: false,
        accepts: request.accepts,
        cdn: request.cdn,
        dictionary: None,
        navigate: request.navigate && request.if_none_match.is_none(),
        keep: request.keep,
        hints: request.hints,
        faults: request.faults.clone(),
    };
    let (early, previous) = match render {
        Render::Request(early) => (early, None),
        Render::Refresh(old) => (None, Some(old)),
    };
    let mut response = document(&unconditional, policy, notfound, shared, data, early);
    // Keep no page sent `no-store`, such as one whose render drew randomness
    let unkept = response
        .headers
        .iter()
        .any(|(name, value)| *name == "Cache-Control" && value == "no-store");
    if response.status != 200 || response.body.len() > MAX_CACHE_BYTES || unkept {
        if response.status == 200 && identity(&response, request) {
            response.status = 304;
        }
        return response;
    }
    let hash = {
        use sha2::{Digest, Sha256};
        exact_data::envelope::base64(&Sha256::digest(&response.body))
    };
    let dictionary = {
        let mut pages = shared.pages.lock().unwrap();
        let class = shared.reads.class(&request.hints, shared.serve.viewport);
        // A forced revalidation or a miss after expiry can finish first.
        // Replace only the entry that started this background render.
        if let Some(old) = previous {
            if !pages
                .iter()
                .any(|page| old.ptr_eq(&Arc::downgrade(&page.best)))
            {
                return response;
            }
        }
        pages.retain(|page| page.target != request.target || page.class != class);
        while pages.len() >= MAX_CACHED_PAGES || over(&pages, response.body.len()) {
            pages.pop_front();
        }
        // This response goes out compressed as it is sent; later hits get the
        // best, made here once, off every request's path.
        let best = Arc::new(OnceLock::new());
        shared.best.make(&best, response.body.clone());
        let dictionary = wanted.and_then(|wanted| {
            (wanted == hash).then(|| response.body.clone()).or_else(|| {
                pages
                    .iter()
                    .find(|kept| kept.hash == wanted)
                    .map(|kept| kept.response.body.clone())
            })
        });
        pages.push_back(CachedPage {
            target: request.target.clone(),
            class,
            created: Instant::now(),
            response: Response {
                streamed: false,
                ..response.clone()
            },
            best,
            hash: hash.clone(),
            pairs: HashMap::new(),
        });
        dictionary
    };
    if response.streamed {
        return response;
    }
    match dictionary {
        Some(dictionary) => pair(response, &hash, &dictionary, request, shared),
        None => plain(response, None, request),
    }
}

#[test]
fn a_final_fraction_of_a_second_gives_a_shared_cache_no_fresh_seconds() {
    let page = Response::text(200, "old").header("Cache-Control", "public, s-maxage=60");
    let response = stale(page, Duration::from_millis(999));
    let policies: Vec<_> = response
        .headers
        .iter()
        .filter(|(k, _)| *k == "Cache-Control")
        .map(|(_, v)| v.as_str())
        .collect();
    assert_eq!(policies, ["public, max-age=0, s-maxage=0"]);
}
