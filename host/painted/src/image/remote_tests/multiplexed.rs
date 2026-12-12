//! How many downloads run at once, by the client that carries them.
use super::*;

/// Ask for more pictures than may download at once, of a server that answers none in full; how many reached it.
fn reaching(multiplexes: bool) -> usize {
    let (stalls, arrivals, _closes) = stalls();
    let origin = serve(move |_, _| stalls.answer(100_000, 100));
    let mut downloads = Downloads::new(Policy::default());
    Arc::get_mut(&mut downloads).unwrap().multiplexes = multiplexes;
    let _loads: Vec<_> = (0..MULTIPLEXED_THREADS + 4)
        .map(|n| {
            downloads
                .load(&format!("{origin}/{n}"), false, || {})
                .unwrap()
        })
        .collect();
    let expected = if multiplexes {
        MULTIPLEXED_THREADS
    } else {
        THREADS
    };
    for _ in 0..expected {
        arrivals.recv_timeout(SETTLED).expect("a download starts");
    }
    // One more would have been asked for by now.
    let more = arrivals.recv_timeout(Duration::from_millis(500)).is_ok();
    expected + usize::from(more)
}

#[test]
fn sixteen_pictures_download_at_once_over_the_platforms_client() {
    assert_eq!(reaching(true), 16);
}

#[test]
fn six_pictures_download_at_once_over_http_1() {
    assert_eq!(reaching(false), 6);
}
