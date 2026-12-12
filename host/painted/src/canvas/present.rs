//! The reader's presents (LLP 1003.001 D9). A picture painted while a
//! present is wanted (something is held, a press waits for a picture to show
//! it, or the page awaits its first present) gets a token the reader keeps
//! with its stream. The frame commit callback reports the token with the
//! vsync the frame reaches. The picture's present starts what it carried.
use crate::presenter::Carried;
use std::collections::VecDeque;

/// Pictures painted and not yet reported presented, oldest first.
#[derive(Default)]
pub(crate) struct Pictures {
    next: u64,
    painted: Option<(Carried, bool)>,
    wants_repeat: bool,
    waiting: VecDeque<(u64, Carried, bool)>,
}

/// The reader drops reports it cannot make (a frame never drawn); past this
/// many, the oldest waiting picture is forgotten, and the deadline releases
/// what only it carried.
const WAITING: usize = 16;

impl Pictures {
    /// Startup observes each delivered picture. Only a newly ready picture or
    /// a present the previous submission cannot satisfy needs duplicate pixels.
    pub(crate) fn painted(
        &mut self,
        carried: Carried,
        present_wanted: bool,
        held_latest: Option<f64>,
        launching: bool,
        ready: bool,
    ) {
        self.painted = (present_wanted || launching).then_some((carried, ready));
        let previous = self.waiting.back();
        self.wants_repeat = (present_wanted
            && previous.is_none_or(|(_, old, _)| !old.covers(carried, held_latest)))
            || (ready && previous.is_some_and(|(_, _, was_ready)| !was_ready));
    }

    /// Drop an unacknowledged painted picture when its primed stream is discarded.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn discard_painted(&mut self) {
        self.painted = None;
        self.wants_repeat = false;
    }

    /// `ops` unless they repeat what the reader shows; with `kept` even then: the reader is to read them on a new basis,
    /// or as a new visit's.
    fn stream<'a>(
        &mut self,
        dedup: &'a mut StreamDedup,
        ops: Vec<u32>,
        groups: &[(exact_kernel::ViewId, (f32, f32))],
        kept: bool,
    ) -> Option<&'a mut [u32]> {
        let keep = kept || (self.painted.is_some() && self.wants_repeat);
        let stream = dedup.emit(ops, groups, keep);
        if stream.is_none() {
            self.painted = None;
        }
        stream
    }

    /// Allocate a token only for a stream the reader receives. A discarded
    /// repeat cannot evict an outstanding acknowledgement or hold startup open.
    pub(crate) fn take(&mut self, launch: &mut crate::launch_marks::LaunchMarks) -> u64 {
        let Some((carried, ready)) = self.painted.take() else {
            return 0;
        };
        if !launch.done() {
            launch.recorded();
        }
        self.next += 1;
        if self.waiting.len() == WAITING {
            self.waiting.pop_front();
        }
        self.waiting.push_back((self.next, carried, ready));
        self.next
    }

    /// The picture `token` was presented: what it carried. It and every
    /// older picture are forgotten, the later present covering them.
    pub(crate) fn presented(
        &mut self,
        token: u64,
        at: f64,
        launch: &mut crate::launch_marks::LaunchMarks,
    ) -> Option<Carried> {
        let at_index = self.waiting.iter().position(|(t, _, _)| *t == token)?;
        let (_, carried, ready) = self.waiting[at_index];
        self.waiting.drain(..=at_index);
        if !launch.done() {
            launch.presented(at, ready, !self.waiting.is_empty());
        }
        launch.record_done();
        Some(carried)
    }
}

/// The first frame painted on the async boot thread before `adopt` hands the
/// host to the main thread (`jni_start.rs`). When a pointer or device update
/// changes state before the reader consumes it, the queued frame is discarded
/// and the recording backend is reset so the next frame paints a self-contained
/// first stream with the updated facts and every face, picture and row definition.
#[derive(Default)]
pub(crate) struct Primed(Option<super::stream::Stream>);

impl Primed {
    pub(crate) fn set(&mut self, frame: Option<super::stream::Stream>) {
        self.0 = frame;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn clear(&mut self) {
        self.0 = None;
    }

    pub(crate) fn is_queued(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn take(&mut self) -> Option<super::stream::Stream> {
        self.0.take()
    }

    /// Apply a pointer reading and, if a reader committed while a primed first
    /// frame is still queued, discard it and reset the recording backend so
    /// the next frame emits fresh definitions for the new facts.
    pub(crate) fn set_fine_pointer<D: exact_runner::DataSource>(
        &mut self,
        p: &mut crate::presenter::Presenter<D>,
        tracks: &mut super::tracks::Tracks,
        presents: &mut Pictures,
        extra: u8,
        on_discard: impl FnOnce(),
    ) -> (bool, Option<String>) {
        let (committed, error) = p.set_fine_pointer(extra);
        if committed && self.0.take().is_some() {
            reset_primed_recording(p, tracks, presents);
            on_discard();
        }
        (committed, error)
    }

    /// Apply a device and pointer snapshot in one preferences update and, if
    /// the device changed or a reader committed while a primed first frame is
    /// still queued, discard it and reset the recording backend so the next
    /// frame emits fresh definitions for the new facts.
    pub(crate) fn configure<D: exact_runner::DataSource>(
        &mut self,
        p: &mut crate::presenter::Presenter<D>,
        tracks: &mut super::tracks::Tracks,
        presents: &mut Pictures,
        device: &crate::presenter::Device,
        fine_pointer: u8,
        on_discard: impl FnOnce(),
    ) -> (bool, Option<String>) {
        let (changed, error) = p.set_device_with_pointer(device, fine_pointer);
        if changed && self.0.take().is_some() {
            reset_primed_recording(p, tracks, presents);
            on_discard();
        }
        (changed, error)
    }
}

fn reset_primed_recording<D: exact_runner::DataSource>(
    p: &mut crate::presenter::Presenter<D>,
    tracks: &mut super::tracks::Tracks,
    presents: &mut Pictures,
) {
    p.reset_drawing(Box::new(super::Recorder::new()));
    super::stream::reader_replaced();
    super::layer::ALIVE.with(|a| a.borrow_mut().clear());
    *tracks = Default::default();
    presents.discard_painted();
}

/// Deduplicates Android JNI op streams against what the reader already shows.
/// Move-only (`SHIFT`, op 22) frames and `Native_moved` clear both `last` and
/// `drawn` so the next full paint always delivers and resets translated groups.
#[derive(Default)]
pub struct StreamDedup {
    last: Option<Vec<u32>>,
    moved: Vec<u32>,
    drawn: Option<Vec<u32>>,
    /// Logical scroll offsets `(id, (x, y))` paired with `last`, compared bit-exact so a sub-pixel
    /// scroll whose pixels did not move still delivers its updated logical offset.
    last_groups: Vec<(exact_kernel::ViewId, (f32, f32))>,
    /// True when `last` itself is the pure drawing (contains no defining ops),
    /// so `drawn` need not duplicate `last`'s bytes on animated frames.
    last_pure: bool,
}

fn same_groups(
    a: &[(exact_kernel::ViewId, (f32, f32))],
    b: &[(exact_kernel::ViewId, (f32, f32))],
) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((id1, p1), (id2, p2))| {
            id1 == id2 && p1.0.to_bits() == p2.0.to_bits() && p1.1.to_bits() == p2.1.to_bits()
        })
}

impl StreamDedup {
    /// An empty deduplicator: the next paint is delivered.
    pub const fn new() -> Self {
        Self {
            last: None,
            moved: Vec::new(),
            drawn: None,
            last_groups: Vec::new(),
            last_pure: false,
        }
    }

    /// Forgets everything delivered, so the next paint is delivered whole.
    pub fn clear(&mut self) {
        self.last = None;
        self.moved.clear();
        self.drawn = None;
        self.last_groups.clear();
        self.last_pure = false;
    }

    /// Called after a move-only frame, so the next full paint is delivered.
    pub fn reset_moved(&mut self) {
        self.last = None;
        self.drawn = None;
        self.last_groups.clear();
        self.last_pure = false;
    }

    /// The ops to deliver for this frame, or `None` when the reader already shows them.
    /// `keep`: the frame's picture carries a present that is wanted (a held motion
    /// starts at it), so it goes to the reader even when it draws what the reader
    /// shows: its token comes with the stream, and a dropped stream drops it. A
    /// spring a release starts from where the drag left its node paints that same
    /// picture first, and waited for a present that never came.
    pub fn emit(
        &mut self,
        ops: Vec<u32>,
        groups: &[(exact_kernel::ViewId, (f32, f32))],
        keep: bool,
    ) -> Option<&mut [u32]> {
        if ops.first() == Some(&22) {
            self.reset_moved();
            self.moved = ops;
            return Some(&mut self.moved);
        }
        let same_g = same_groups(&self.last_groups, groups);
        // The same stream draws the same pixels at the same logical group offsets: no new frame for Android.
        if !keep && same_g && self.last.as_ref() == Some(&ops) {
            return None;
        }
        // Fast path: scan op headers without allocating a duplicate stream.
        // If `ops` defines nothing and is known, compare against the previous
        // drawing (which is `self.last` when `last_pure`, else `self.drawn`).
        if let Some(has_defs) = stream_has_defs(&ops) {
            if !has_defs {
                let same = if self.last_pure {
                    false // already checked `self.last == ops` above
                } else {
                    self.drawn.as_deref() == Some(ops.as_slice())
                };
                if same && same_g && !keep {
                    return None;
                }
                self.drawn = None;
                self.last_pure = true;
                self.last_groups.clear();
                self.last_groups.extend_from_slice(groups);
                return Some(self.last.insert(ops));
            }
        }
        // Defining or unknown stream: always deliver, and cache its pure
        // drawing (when valid) so a subsequent pure drawing with identical
        // pixels is deduplicated without re-scanning.
        self.drawn = super::drawing(&ops).map(|(n, _)| n);
        self.last_pure = false;
        self.last_groups.clear();
        self.last_groups.extend_from_slice(groups);
        Some(self.last.insert(ops))
    }
}

/// Zero-allocation scan for whether `b` contains any defining op (`None` if malformed).
fn stream_has_defs(b: &[u32]) -> Option<bool> {
    let mut i = 0;
    while i < b.len() {
        let j = super::stream::end(b, i).filter(|j| *j <= b.len())?;
        if super::stream::defines(b[i]) {
            return Some(true);
        }
        i = j;
    }
    Some(false)
}

/// A `CLOCK_MONOTONIC` instant in ns (`System.nanoTime`, Choreographer's
/// vsyncs) on the loop's clock, `now_ms` being that clock now: the loop's
/// `Instant` reads `CLOCK_MONOTONIC` too.
#[cfg(any(target_os = "android", test))]
pub(super) fn monotonic_ms(at_ns: i64, now_ns: i64, now_ms: f64) -> f64 {
    now_ms - (now_ns - at_ns) as f64 / 1e6
}

/// Runners this thread boots from now on await their page's first present:
/// the reader's, outside a driver's launch, where each frame is presented at
/// its commit (LLP 1069.000 D2).
#[cfg(target_os = "android")]
pub(crate) fn await_present() {
    exact_runner::page::set_awaits_present(std::env::var("EXACT_AGENT").as_deref() != Ok("1"));
}

/// Scroll group offsets and painted pixel basis paired with the last stream
/// delivered to the reader (`Native.painted()`, `Native.scrollers()`, `Native.driven()`).
#[cfg(any(target_os = "android", test))]
#[derive(Default)]
pub(super) struct Delivered {
    /// Each scroll group's logical `(x, y)` offset in points for the last delivered stream.
    pub(super) groups: super::stream::GroupOffsets,
    /// Each scroll group's displaced paint `(x, y)` offset in points for the last delivered paint.
    pub(super) drawn: super::stream::GroupOffsets,
    /// The scale the last delivered paint was recorded at, which a `SHIFT` after it is in too, as a new scale paints
    /// before any `SHIFT` ([`super::CanvasHost::shift`]); `None` before the first since boot or adoption.
    pub(super) scale: Option<f32>,
    /// The visit the last delivered stream shows ([`super::stream::Stream::visit`]).
    pub(super) visit: Option<std::sync::Arc<str>>,
}

#[cfg(any(target_os = "android", test))]
impl Delivered {
    /// Record a delivered stream's logical group offsets, its visit and, for paint recordings, its painted pixel basis
    /// and scale.
    pub(super) fn accept(
        &mut self,
        groups: super::stream::GroupOffsets,
        painted_basis: Option<super::stream::PaintedBasis>,
        visit: Option<std::sync::Arc<str>>,
    ) {
        self.groups = groups;
        if visit.is_some() {
            self.visit = visit;
        }
        if let Some((drawn, scale)) = painted_basis {
            debug_assert!(scale.is_finite() && scale > 0.0);
            self.drawn = drawn;
            self.scale = Some(scale);
        }
    }
}

/// What the reader is handed of `stream`, which [`Delivered`] then pairs with it: its ops, unless they repeat what
/// the reader shows at the same logical group offsets and, for a paint, on the same basis (its groups' pixels and
/// scale), which the reader reads every later move and statement on.
#[cfg(any(target_os = "android", test))]
pub(super) fn deliver<'a>(
    pictures: &mut Pictures,
    delivered: &mut Delivered,
    dedup: &'a mut StreamDedup,
    stream: super::stream::Stream,
) -> Option<&'a mut [u32]> {
    let super::stream::Stream {
        ops,
        groups,
        painted_basis,
        visit,
    } = stream;
    let rebased = painted_basis
        .as_ref()
        .is_some_and(|(drawn, scale)| delivered.scale != Some(*scale) || delivered.drawn != *drawn);
    // A navigation that draws what the reader shows is still handed over: the reader learns the visit of each frame it
    // draws from the stream that brings it (LLP 1133.004 §9 P5).
    let revisited = visit.is_some() && visit != delivered.visit;
    let out = pictures.stream(dedup, ops, &groups, rebased || revisited)?;
    delivered.accept(groups, painted_basis, visit);
    Some(out)
}

#[cfg(target_os = "android")]
impl<D: exact_runner::DataSource + Default> super::CanvasHost<D> {
    /// Queue the first frame painted on the async boot thread (`jni_start.rs`).
    pub fn set_primed(&mut self, frame: Option<super::stream::Stream>) {
        self.primed.set(frame);
    }

    /// Take the queued primed first frame, if still valid (`Native_frame`).
    pub fn take_primed(&mut self) -> Option<super::stream::Stream> {
        self.primed.take()
    }

    /// The stream to hand to the reader with its picture token.
    pub fn reader_stream<'a>(
        &mut self,
        dedup: &'a mut StreamDedup,
        stream: super::stream::Stream,
    ) -> Option<&'a mut [u32]> {
        deliver(&mut self.presents, &mut self.delivered, dedup, stream)
    }

    /// The token of the picture the last turn painted, for the reader to
    /// report when its frame is presented; 0 when no present is wanted.
    pub fn picture(&mut self) -> u64 {
        self.presents.take(&mut self.launch)
    }

    /// The picture `token` was presented at `at_ns` (`System.nanoTime`):
    /// whether a frame is now wanted.
    pub fn picture_presented(&mut self, token: u64, at_ns: i64) -> bool {
        let startup_at =
            crate::launch_marks::boottime() - (super::reader::monotonic_ns() - at_ns) as f64 / 1e9;
        let Some(carried) = self.presents.presented(token, startup_at, &mut self.launch) else {
            return false;
        };
        let at = monotonic_ms(at_ns, super::reader::monotonic_ns(), self.now());
        if let Some(e) = self.p.picture_presented(carried, at) {
            eprintln!("exact: {e}");
        }
        if !self.launch.done() {
            let outstanding = crate::launch_marks::items(&self.p.host().runner().outstanding());
            self.launch.settle_presented(&outstanding);
            self.launch.record_done();
        }
        self.animating(false)
    }
}

#[cfg(test)]
mod tests {
    use super::Pictures;
    use crate::presenter::Presenter;

    #[test]
    fn the_vsync_and_callback_keep_their_distance_on_the_canvas_clock() {
        let now_ns = 4_500_013_500_000;
        let now_ms = 157.0;
        assert_eq!(
            super::monotonic_ms(4_500_000_000_000, now_ns, now_ms),
            143.5
        );
        assert_eq!(
            super::monotonic_ms(4_500_012_000_000, now_ns, now_ms),
            155.5
        );
    }

    #[test]
    fn a_report_takes_its_picture_and_every_older_one() {
        let (mut p, _) = Presenter::boot_with(
            &crate::test_plan("component App\n  view\n    column\n"),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        let mut pictures = Pictures::default();
        let mut launch = crate::launch_marks::LaunchMarks::new();
        pictures.painted(p.picture_carried(), false, None, false, false);
        assert_eq!(pictures.take(&mut launch), 0, "no present wanted");
        let carried = p.picture_carried();
        pictures.painted(carried, true, None, false, false);
        pictures.discard_painted();
        assert_eq!(
            pictures.take(&mut launch),
            0,
            "discarded primed picture yields no token"
        );
        pictures.painted(carried, true, None, false, false);
        let first = pictures.take(&mut launch);
        assert_eq!(pictures.take(&mut launch), 0, "taken once");
        pictures.painted(carried, true, None, false, false);
        let second = pictures.take(&mut launch);
        assert!(second > first);
        assert_eq!(
            pictures.presented(second, crate::launch_marks::boottime(), &mut launch),
            Some(carried)
        );
        assert_eq!(
            pictures.presented(first, crate::launch_marks::boottime(), &mut launch),
            None,
            "covered by the later present"
        );
    }

    #[test]
    fn a_task_on_page_presented_is_outstanding_once_the_presentation_is_heard() {
        let source = "shape Page\n  presented: bool\n\ncomponent App\n  resource page = exactPage() as shape Page\n  state splash = \"on\"\n  action fade\n    splash = \"off\"\n  task show when page.presented and splash == \"on\"\n    after(900, fade)\n  view\n    column\n";
        let previous = exact_runner::page::set_awaits_present(true);
        let (mut p, _) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        exact_runner::page::set_awaits_present(previous);
        let items =
            |p: &Presenter<()>| crate::launch_marks::items(&p.host().runner().outstanding());
        assert!(!p.host().runner().presented().value());
        assert!(!items(&p).contains(&"oneShots:fade".to_string()));
        let carried = p.picture_carried();
        assert_eq!(p.picture_presented(carried, 0.), None);
        assert!(
            items(&p).contains(&"oneShots:fade".to_string()),
            "{:?}",
            items(&p)
        );
    }

    #[test]
    fn startup_is_published_once_when_ready_pictures_overlap() {
        use crate::launch_marks::{boottime, LaunchMarks};
        use std::{sync::mpsc, time::Duration};
        const BARRIER: &str = "test.startup.overlap.barrier";
        let (mut p, _) = Presenter::boot_with(
            &crate::test_plan("component App\n  view\n    column\n"),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        let (sent, received) = mpsc::channel();
        crate::journal::subscribe(move |event| {
            if event.kind == "startup" || event.kind == BARRIER {
                let _ = sent.send(event.clone());
            }
        });
        let mut launch = LaunchMarks::new();
        launch.launch_end();
        launch.activated();
        let mut pictures = Pictures::default();
        pictures.painted(p.picture_carried(), false, None, true, true);
        let token = pictures.take(&mut launch);
        launch.turn(&[]);
        assert!(!launch.done());
        pictures.painted(p.picture_carried(), false, None, true, true);
        let newer = pictures.take(&mut launch);
        launch.turn(&[]);
        assert!(!launch.done());
        pictures.presented(token, boottime(), &mut launch);
        launch.settle_presented(&[]);
        launch.record_done();
        assert!(launch.done());
        assert_eq!(launch.timeout_ms(), None, "the reader can now go idle");
        let report = launch.report();
        assert_eq!(report["tti"], "settled");
        assert_eq!(
            report["metrics"]["timeToInteractive"],
            report["metrics"]["timeToFirstRender"]
        );
        let mut count = 0;
        let mut delivered_count = || {
            // Another thread may be draining; the barrier follows every prior event.
            crate::journal::record(BARRIER, Default::default());
            loop {
                let event = received.recv_timeout(Duration::from_secs(10)).unwrap();
                if event.kind == BARRIER {
                    return count;
                }
                if event.fields == report {
                    count += 1;
                }
            }
        };
        assert_eq!(delivered_count(), 1);
        pictures.presented(newer, boottime(), &mut launch);
        launch.settle_presented(&[]);
        launch.record_done();
        assert_eq!(launch.report(), report);
        assert_eq!(delivered_count(), 1);
    }

    #[test]
    fn an_older_picture_cannot_settle_a_newer_loaded_frame() {
        use crate::launch_marks::{boottime, LaunchMarks};
        let (mut p, _) = Presenter::boot_with(
            &crate::test_plan("component App\n  view\n    column\n"),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        let mut launch = LaunchMarks::new();
        launch.launch_end();
        launch.activated();
        let mut pictures = Pictures::default();
        pictures.painted(p.picture_carried(), false, None, true, false);
        let placeholder = pictures.take(&mut launch);
        launch.turn(&["requests:forecast".into()]);
        pictures.painted(p.picture_carried(), false, None, true, true);
        let loaded = pictures.take(&mut launch);
        launch.turn(&[]);
        let first_at = boottime();
        pictures.presented(placeholder, first_at, &mut launch);
        assert!(
            !launch.done(),
            "the placeholder's acknowledgement is still pending content"
        );
        launch.turn(&[]);
        assert!(
            !launch.done(),
            "the loaded frame has not reached the screen"
        );
        let at = boottime();
        pictures.presented(loaded, at, &mut launch);
        launch.settle_presented(&[]);
        let report = launch.report();
        assert_eq!(report["tti"], "settled");
        let tti = report["metrics"]["timeToInteractive"].as_f64().unwrap();
        let ttr = report["metrics"]["timeToFirstRender"].as_f64().unwrap();
        assert!((tti - ttr - (at - first_at)).abs() < 1e-9);
    }

    #[test]
    fn identical_startup_paints_wait_for_the_submitted_frame() {
        let (mut p, _) = Presenter::boot_with(
            &crate::test_plan("component App\n  view\n    column\n"),
            (),
            (100., 100.),
            1.,
            Default::default(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        let carried = p.picture_carried();
        let mut pictures = Pictures::default();
        let mut launch = crate::launch_marks::LaunchMarks::new();
        let mut streams = super::StreamDedup::new();
        let pixels = vec![1, 0, 0, 0, 0, 0, 0, 0, 0xff00_0000];
        let mut submit = |pictures: &mut Pictures, launch: &mut _, wanted, held, ready| {
            pictures.painted(carried, wanted, held, true, ready);
            let delivered = pictures
                .stream(&mut streams, pixels.clone(), &[], false)
                .is_some();
            let token = pictures.take(launch);
            assert_eq!(delivered, token != 0);
            token
        };
        launch.activated();
        let first = submit(&mut pictures, &mut launch, true, None, false);
        assert_ne!(first, 0);
        for _ in 0..2 * super::WAITING {
            assert_eq!(submit(&mut pictures, &mut launch, true, None, false), 0);
        }
        assert_eq!(pictures.presented(first, 1., &mut launch), Some(carried));
        assert_eq!(submit(&mut pictures, &mut launch, false, None, false), 0);
        // A spring released at the last drag position still needs a present.
        let spring = submit(&mut pictures, &mut launch, true, Some(0.), false);
        assert_ne!(spring, 0);
        let ready = submit(&mut pictures, &mut launch, true, Some(0.), true);
        assert!(ready > spring);
        assert_eq!(submit(&mut pictures, &mut launch, true, Some(0.), true), 0);
        assert_eq!(pictures.presented(ready, 2., &mut launch), Some(carried));
        launch.settle_presented(&[]);
        assert!(launch.done());
    }

    #[test]
    fn move_frames_and_native_moved_clear_last_so_same_full_stream_reemits() {
        // Minimal valid full stream: one solid rect (op 1, 9 words).
        let full = vec![
            1,
            0,
            0,
            100f32.to_bits(),
            100f32.to_bits(),
            0,
            0,
            0,
            0xff00_0000,
        ];
        // A SHIFT move-only stream (op 22).
        let shift = vec![22, 1, 0, (-100f32).to_bits()];

        let mut dedup = super::StreamDedup::new();
        assert!(
            dedup.emit(vec![], &[], false).is_some(),
            "first empty picture"
        );
        assert!(dedup.emit(vec![], &[], false).is_none(), "empty repeat");
        assert_eq!(
            dedup.emit(full.clone(), &[], false).as_deref(),
            Some(full.as_slice())
        );
        assert_eq!(
            dedup.emit(full.clone(), &[], false),
            None,
            "identical full frame is deduped"
        );

        // After a SHIFT frame, returning to the same full stream must emit.
        assert_eq!(
            dedup.emit(shift.clone(), &[], false).as_deref(),
            Some(shift.as_slice())
        );
        assert_eq!(
            dedup.emit(full.clone(), &[], false).as_deref(),
            Some(full.as_slice()),
            "full paint after SHIFT must not be suppressed by stale LAST"
        );
        assert_eq!(dedup.emit(full.clone(), &[], false), None);

        // After Native_moved, returning to the same full stream must emit.
        dedup.reset_moved();
        assert_eq!(
            dedup.emit(full.clone(), &[], false).as_deref(),
            Some(full.as_slice()),
            "full paint after Native_moved must not be suppressed by stale LAST"
        );

        // Adoption clears all cached streams.
        dedup.clear();
        assert_eq!(
            dedup.emit(full.clone(), &[], false).as_deref(),
            Some(full.as_slice())
        );
    }

    #[test]
    fn stream_dedup_handles_pure_defining_and_keep_transitions() {
        // Pure drawing stream: one RRECT op (14 words).
        let draw = vec![
            crate::canvas::RRECT,
            0,
            0,
            50f32.to_bits(),
            50f32.to_bits(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0xff11_2233,
        ];
        // Defining op (ROW_FREE: 2 words) followed by the same drawing.
        let mut with_def = vec![crate::canvas::ROW_FREE, 7];
        with_def.extend_from_slice(&draw);

        let mut dedup = super::StreamDedup::new();
        // Pure -> same pure is deduplicated.
        assert_eq!(
            dedup.emit(draw.clone(), &[], false).as_deref(),
            Some(draw.as_slice())
        );
        assert_eq!(dedup.emit(draw.clone(), &[], false), None);

        // keep = true always delivers even when identical.
        assert_eq!(
            dedup.emit(draw.clone(), &[], true).as_deref(),
            Some(draw.as_slice())
        );
        assert_eq!(dedup.emit(draw.clone(), &[], false), None);

        // Defining + drawing always delivers, then the same pure drawing is deduplicated.
        assert_eq!(
            dedup.emit(with_def.clone(), &[], false).as_deref(),
            Some(with_def.as_slice())
        );
        assert_eq!(
            dedup.emit(draw.clone(), &[], false),
            None,
            "pure drawing matching prior defining stream's drawn ops is suppressed"
        );
        // keep = true after a defining stream delivers and transitions to last_pure.
        assert_eq!(
            dedup.emit(draw.clone(), &[], true).as_deref(),
            Some(draw.as_slice())
        );
        assert_eq!(dedup.emit(draw.clone(), &[], false), None);
        // Sub-pixel logical group offset change is never suppressed even with identical drawing ops.
        assert_eq!(
            dedup
                .emit(draw.clone(), &[(1, (0., 100.))], false)
                .as_deref(),
            Some(draw.as_slice())
        );
        assert_eq!(dedup.emit(draw.clone(), &[(1, (0., 100.))], false), None);
        assert_eq!(
            dedup
                .emit(draw.clone(), &[(1, (0., 100.125))], false)
                .as_deref(),
            Some(draw.as_slice())
        );
    }

    #[test]
    fn a_paint_on_another_basis_is_delivered_though_it_repeats_the_reader_s_ops() {
        use super::super::stream::Stream;
        let draw = vec![
            1,
            0,
            0,
            100f32.to_bits(),
            100f32.to_bits(),
            0,
            0,
            0,
            0xff00_0000,
        ];
        let groups = vec![(1, (0., 50.))];
        let paint = |drawn: f32, scale: f32| Stream {
            ops: draw.clone(),
            groups: groups.clone(),
            painted_basis: Some((vec![(1, (0., drawn))], scale)),
            visit: None,
        };
        let mut pictures = super::Pictures::default();
        let mut delivered = super::Delivered::default();
        let mut dedup = super::StreamDedup::new();
        let mut deliver =
            |stream| super::deliver(&mut pictures, &mut delivered, &mut dedup, stream).is_some();
        assert!(deliver(paint(50., 2.)));
        assert!(!deliver(paint(50., 2.)), "a repeat");
        assert!(deliver(paint(50., 3.)), "the same ops at another scale");
        assert!(
            deliver(paint(20., 3.)),
            "the same ops with the groups drawn elsewhere"
        );
        assert!(!deliver(paint(20., 3.)), "a repeat");
        assert_eq!(delivered.scale, Some(3.));
        assert_eq!(delivered.drawn, vec![(1, (0., 20.))]);
    }

    /// A navigation whose frame draws what the reader shows is handed over
    /// all the same, with its visit, which a push in front is compared with
    /// once the reader draws it; a repeat at the same visit is not (LLP
    /// 1133.004 §9 P5).
    #[test]
    fn a_navigation_that_draws_what_the_reader_shows_is_delivered_with_its_visit() {
        let source = "routes nav\n  home \"/\"\n  chat \"/conversations/:id\"\ncomponent App\n  action follow(url: string)\n    nav = go(nav, url)\n  view\n    main navigationKey=\"chat\" navigationBack=\"back\" navigate=follow\n      text \"Conversation\"\n";
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 300.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.agent = false;
        p.reset_drawing(Box::new(crate::canvas::Recorder::new()));
        let mut pictures = Pictures::default();
        let mut delivered = super::Delivered::default();
        let mut dedup = super::StreamDedup::new();
        let mut paint = |p: &mut Presenter<()>| {
            let frame = p.display_frame().expect("frame");
            p.display_complete(&frame);
            let stream = crate::canvas::stream::take_finished().expect("canvas op stream");
            let (ops, visit) = (stream.ops.clone(), stream.visit.clone());
            let handed =
                super::deliver(&mut pictures, &mut delivered, &mut dedup, stream).is_some();
            (ops, visit.as_deref().map(str::to_owned), handed)
        };
        let c1 = Some("/conversations/c1".to_owned());
        assert_eq!(p.open_location("/conversations/c1", 0.), None);
        let (_, visit, handed) = paint(&mut p);
        assert_eq!((visit, handed), (c1.clone(), true));
        p.repaint();
        let (shown, visit, handed) = paint(&mut p);
        assert_eq!((visit, handed), (c1, false), "a repeat");

        assert_eq!(p.open_location("/conversations/c2", 10.), None);
        let (ops, visit, handed) = paint(&mut p);
        assert_eq!(ops, shown, "c2 draws what c1 drew");
        assert_eq!(
            (visit, handed),
            (Some("/conversations/c2".to_owned()), true)
        );
        assert_eq!(delivered.visit.as_deref(), Some("/conversations/c2"));
    }

    #[test]
    fn primed_first_frame_is_discarded_and_rebuilt_with_definitions_on_pointer_or_device_change() {
        let source = r#"shape Media
  pointer: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  view
    text `${media.pointer} ${media.anyPointer.includes("fine")} ${media.anyHover}` testId="facts"
"#;
        let phone = crate::presenter::Device {
            night: false,
            font_scale: 1.0,
            orientation: None,
            screen_reader: exact_runner::ScreenReader::Unknown,
            locale: "en-US".into(),
            rtl: false,
            hour24: false,
            reduced_motion: false,
            bold_text: false,
            high_contrast: false,
            touch: true,
            tv: false,
            touch_slop: 8.0,
            dates: String::new(),
            format_locale: String::new(),
        };
        let tv = crate::presenter::Device {
            tv: true,
            touch: false,
            ..phone.clone()
        };
        let facts = |p: &Presenter<()>| {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("facts")[0])
                .unwrap()
                .props
                .str(exact_kernel::PropId::Text)
                .unwrap_or_default()
                .to_owned()
        };
        let paint = |p: &mut Presenter<()>| -> super::super::stream::Stream {
            let frame = p.display_frame().expect("frame");
            p.display_complete(&frame);
            crate::canvas::stream::take_finished().expect("canvas op stream")
        };

        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (400., 500.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.agent = false;
        p.reset_drawing(Box::new(crate::canvas::Recorder::new()));
        assert!(p.set_device(&phone).is_none());
        assert_eq!(facts(&p), "coarse false none");

        let mut primed = super::Primed::default();
        let mut tracks = crate::canvas::tracks::Tracks::default();
        let mut pictures = Pictures::default();
        let mut launch = crate::launch_marks::LaunchMarks::new();
        let mut dedup = super::StreamDedup::new();
        let mut discards = 0u32;

        // Prime frame #1 before adoption (phone, no mouse): defines its font face.
        let stale = paint(&mut p);
        assert!(crate::canvas::drawing(&stale.ops).expect("valid stream").1);
        pictures.painted(p.picture_carried(), true, None, false, false);
        primed.set(Some(stale.clone()));
        assert!(primed.is_queued());

        let mouse = exact_runner::Preferences::EXTRA_FINE | exact_runner::Preferences::EXTRA_HOVER;
        // Unchanged pointer and device readings preserve the queued primed frame.
        assert_eq!(
            primed.set_fine_pointer(&mut p, &mut tracks, &mut pictures, 0, || discards += 1),
            (false, None)
        );
        assert_eq!(
            primed.configure(&mut p, &mut tracks, &mut pictures, &phone, 0, || {
                discards += 1
            }),
            (false, None)
        );
        assert_eq!(discards, 0);
        assert!(primed.is_queued());

        // Mouse attaches while primed frame is queued: production Primed discards it and resets drawing.
        assert_eq!(
            primed.set_fine_pointer(&mut p, &mut tracks, &mut pictures, mouse, || discards += 1),
            (true, None)
        );
        assert_eq!(discards, 1);
        assert!(!primed.is_queued(), "stale primed frame must be discarded");
        assert_eq!(
            pictures.take(&mut launch),
            0,
            "discarded primed frame yields no present token"
        );
        assert_eq!(facts(&p), "coarse true hover");

        // Next frame paints fresh ops (not the stale primed stream) and re-emits its own definitions.
        let replacement = primed.take().unwrap_or_else(|| paint(&mut p));
        assert_ne!(replacement.ops, stale.ops);
        assert!(
            crate::canvas::drawing(&replacement.ops)
                .expect("valid stream")
                .1,
            "replacement first frame must emit its own font/row definitions"
        );
        assert!(dedup
            .emit(replacement.ops.clone(), &replacement.groups, false)
            .is_some());

        // Subsequent frame after delivery reuses already-defined faces (incremental stream).
        assert_eq!(
            primed.set_fine_pointer(&mut p, &mut tracks, &mut pictures, 0, || discards += 1),
            (true, None)
        );
        assert_eq!(discards, 1, "no queued primed frame to discard");
        let incremental = primed.take().unwrap_or_else(|| paint(&mut p));
        assert!(
            !crate::canvas::drawing(&incremental.ops)
                .expect("valid stream")
                .1,
            "incremental frame reuses font definitions from the delivered first frame"
        );

        // Device change to TV with a mouse while a primed frame is queued discards it in one
        // atomic preferences update (never committing hover) and re-emits definitions.
        assert_eq!(
            primed.set_fine_pointer(&mut p, &mut tracks, &mut pictures, 0, || discards += 1),
            (false, None)
        );
        p.reset_drawing(Box::new(crate::canvas::Recorder::new()));
        let phone_primed = paint(&mut p);
        pictures.painted(p.picture_carried(), true, None, false, false);
        primed.set(Some(phone_primed.clone()));
        assert_eq!(
            primed.configure(&mut p, &mut tracks, &mut pictures, &tv, mouse, || {
                discards += 1
            }),
            (true, None)
        );
        assert_eq!(discards, 2);
        assert!(!primed.is_queued());
        assert_eq!(pictures.take(&mut launch), 0);
        assert_eq!(facts(&p), "none false none");
        let tv_frame = primed.take().unwrap_or_else(|| paint(&mut p));
        assert_ne!(tv_frame.ops, phone_primed.ops);
        assert!(
            crate::canvas::drawing(&tv_frame.ops)
                .expect("valid stream")
                .1,
            "TV replacement frame must emit its own definitions"
        );

        // A plan reading neither anyPointer nor anyHover keeps its primed frame when a mouse attaches.
        let (mut plain, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan("component App\n  view\n    text \"plain\"\n"),
            (),
            (400., 500.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        plain.agent = false;
        plain.reset_drawing(Box::new(crate::canvas::Recorder::new()));
        assert!(plain.set_device(&phone).is_none());
        let plain_primed = paint(&mut plain);
        let mut plain_slot = super::Primed::default();
        plain_slot.set(Some(plain_primed.clone()));
        let mut plain_discards = 0u32;
        assert_eq!(
            plain_slot.set_fine_pointer(&mut plain, &mut tracks, &mut pictures, mouse, || {
                plain_discards += 1
            }),
            (false, None)
        );
        assert_eq!(plain_discards, 0);
        assert_eq!(plain_slot.take(), Some(plain_primed));
    }
}
