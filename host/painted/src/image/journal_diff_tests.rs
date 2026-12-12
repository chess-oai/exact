use super::*;
use crate::image::png_decode;
use crate::image::{Assets, Bitmap, Images, SESSION_BYTES};
use crate::paint::reveal_walk::{RevealWalk, VisiblePicture};
use exact_kernel::{
    Dimension, Display, Kernel, NodeType, ObjectFit, Op, PropId, StyleId, StyleProps,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv1a_update(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_update(FNV_OFFSET, bytes)
}

fn pixel_tag(bm: &Bitmap) -> &'static str {
    let (pixels, _) = bm.pixmap().data().as_chunks::<4>();
    if pixels.iter().all(|px| *px == [30, 180, 90, 255]) {
        "small"
    } else if pixels.iter().all(|px| *px == [20, 140, 210, 255]) {
        "wide_png"
    } else if pixels.iter().all(|px| {
        px[0].abs_diff(180) <= 12
            && px[1].abs_diff(90) <= 12
            && px[2].abs_diff(40) <= 12
            && px[3] == 255
    }) {
        "big_jpg"
    } else {
        "other"
    }
}

/// Choose small/mid/full session budgets from the platform's own decode costs
/// for `big` so `128x96` and `400x300` fit `mid`, `800x600` and `1536x1152`
/// are refused under `mid`, and all sizes fit `full`.
fn scenario_budgets(big: &[u8]) -> (u64, u64, u64) {
    let header = png_decode::inspect(&mut std::io::Cursor::new(big), big.len() as u64)
        .expect("inspect big fixture");
    let plan_for = |box_size| {
        let drawn = crate::image::drawn_size(header, box_size, ObjectFit::Contain, 1.0);
        crate::image::plan(header, drawn, SESSION_BYTES)
            .expect("plan fixture box")
            .peak_bytes()
    };
    let thumb = plan_for((128., 96.));
    let box400 = plan_for((400., 300.));
    let box800 = plan_for((800., 600.));
    let large = plan_for((1536., 1152.));
    let small = SESSION_BYTES;
    let mid = (box400 + box800) / 2;
    let full = (large + 16 * 1024 * 1024).max(1920 * 1080 * 4 * 8);
    assert!(
        small < thumb
            && thumb < box400
            && box400 < mid
            && mid < box800
            && box800 < large
            && large < full,
        "budgets must straddle thumbnail/400 and 800/enlarged costs: small={small} thumb={thumb} box400={box400} mid={mid} box800={box800} large={large} full={full}"
    );
    (small, mid, full)
}

fn assets_with_big(big: Arc<[u8]>) -> Assets {
    let small = cached_small_png();
    let corrupt: Arc<[u8]> = Arc::from(&b"not-an-image"[..]);
    Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| match name {
            "big.jpg" => Ok(Some(big.clone())),
            "small.png" => Ok(Some(small.clone())),
            "corrupt.png" => Ok(Some(corrupt.clone())),
            _ => Ok(None),
        }),
    )
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Assign(ViewId, &'static str),
    ResizeBox(ViewId, f32, f32),
    SetBudget(u64),
    SetDisplay(ViewId, bool),
    SetVisible(ViewId, bool),
    /// Paints a frame with nothing changed.
    Frame,
    Renew(ViewId, &'static str),
}

type BitmapPair = [Option<(u32, u32, &'static str)>; 2];

struct StepOutcome {
    /// Bitmap, pixel, natural-size report, `loaded`, cache, and queued-event state
    /// sampled at the presenter's actual paint point — immediately after
    /// `prepare_reveal_before_paint` and before `frame_submitted`, `sync_visible`,
    /// `wait`, and `poll`.
    paint_sig: String,
    paint_bitmaps: BitmapPair,
    /// Settled state sampled after post-paint `sync_visible`, `wait(SETTLED)`,
    /// and `poll`.
    frame_sig: String,
    bitmaps: BitmapPair,
    events: Vec<LoadEvent>,
    journal: Vec<String>,
}

struct Machine {
    kernel: Kernel,
    images: Images,
    epoch: u64,
    visible: BTreeMap<ViewId, bool>,
    displayed: BTreeMap<ViewId, bool>,
    sizes: BTreeMap<ViewId, (f32, f32)>,
}

impl Machine {
    fn new(big: Arc<[u8]>, budget: u64, with_journal: bool) -> Self {
        let mut kernel = Kernel::with_monospace();
        kernel
            .apply(
                0,
                1,
                &[
                    Op::CreateView {
                        id: 1,
                        node_type: NodeType::View,
                    },
                    Op::CreateView {
                        id: 2,
                        node_type: NodeType::Image,
                    },
                    Op::CreateView {
                        id: 3,
                        node_type: NodeType::Image,
                    },
                    Op::SetChildren {
                        id: 1,
                        children: vec![2, 3],
                    },
                    Op::AttachRoot { id: 1 },
                ],
            )
            .unwrap();
        let mut images = Images::local(assets_with_big(big));
        if with_journal {
            images.enable_journal();
        }
        images.backend.session.set_budget(budget);
        images.frame_submitted();
        let mut m = Self {
            kernel,
            images,
            epoch: 1,
            visible: BTreeMap::from([(2, true), (3, false)]),
            displayed: BTreeMap::from([(2, true), (3, false)]),
            sizes: BTreeMap::from([(2, (128., 96.)), (3, (128., 96.))]),
        };
        m.apply_style(2);
        m.apply_style(3);
        m.layout();
        m
    }

    fn apply_style(&mut self, id: ViewId) {
        let (w, h) = self.sizes[&id];
        let mut patch = StyleProps::default();
        patch.mask.set(StyleId::Width);
        patch.mask.set(StyleId::Height);
        patch.mask.set(StyleId::Display);
        patch.mask.set(StyleId::ObjectFit);
        patch.width = Dimension::Points(w);
        patch.height = Dimension::Points(h);
        patch.display = if self.displayed[&id] {
            Display::Block
        } else {
            Display::None
        };
        patch.object_fit = ObjectFit::Contain;
        self.epoch += 1;
        self.kernel
            .apply(
                0,
                self.epoch,
                &[Op::SetStyle {
                    id,
                    patch: Box::new(patch),
                }],
            )
            .unwrap();
    }

    fn set_source(&mut self, id: ViewId, src: &str) {
        self.epoch += 1;
        self.kernel
            .apply(
                0,
                self.epoch,
                &[Op::SetProp {
                    id,
                    prop: PropId::ImageSource,
                    value: src.into(),
                }],
            )
            .unwrap();
    }

    fn layout(&mut self) {
        self.kernel
            .compute_layout(1, exact_kernel::Offer::definite(2000., 2000.))
            .unwrap();
    }

    fn snapshot(
        &self,
        reports: &[(ViewId, Option<(f32, f32)>)],
        events: &[LoadEvent],
    ) -> (String, BitmapPair) {
        let mut bitmaps = Vec::new();
        let mut bitmap_meta = [None, None];
        for (slot, id) in [2u32, 3u32].into_iter().enumerate() {
            if let Some(bm) = self.images.bitmaps.get(&id) {
                let tag = pixel_tag(bm);
                let px = fnv1a_64(bm.pixmap().data());
                bitmap_meta[slot] = Some((bm.width(), bm.height(), tag));
                bitmaps.push(format!(
                    "{id}:{}x{}@{:?}/crop={:?}/tag={tag}/px={px:#016x}",
                    bm.width(),
                    bm.height(),
                    bm.natural(),
                    bm.crop(),
                ));
            } else {
                bitmaps.push(format!("{id}:none"));
            }
        }
        let stats = self.images.stats();
        let mut sorted_events = events.to_vec();
        sorted_events.sort_by_key(|e| (e.id, e.assignment));
        let evs: Vec<_> = sorted_events
            .iter()
            .map(|e| {
                format!(
                    "{}@a{}:{}",
                    e.id,
                    e.assignment,
                    if e.error.is_some() { "err" } else { "load" }
                )
            })
            .collect();
        let mut sorted_reports = reports.to_vec();
        sorted_reports.sort_by_key(|(id, _)| *id);
        let reps: Vec<_> = sorted_reports
            .iter()
            .map(|(id, sz)| format!("{id}:{sz:?}"))
            .collect();
        let sig = format!(
            "bm=[{}] rep=[{}] loaded={:?} cache=(res={} pin={} cold={} ce={} sub={} pend={}) ev=[{}]",
            bitmaps.join(","),
            reps.join(","),
            self.images.loaded,
            stats.resident_bytes,
            stats.pinned_bytes,
            stats.cold_bytes,
            stats.cold_entries,
            stats.subscribers,
            stats.pending_jobs,
            evs.join(","),
        );
        (sig, bitmap_meta)
    }

    fn run_step(&mut self, step: Step) -> StepOutcome {
        let mut reports = Vec::new();
        match step {
            Step::Assign(id, src) => {
                self.set_source(id, src);
                self.layout();
            }
            Step::ResizeBox(id, w, h) => {
                self.sizes.insert(id, (w, h));
                self.apply_style(id);
                self.layout();
            }
            Step::SetBudget(budget) => {
                self.images.backend.session.set_budget(budget);
            }
            Step::SetDisplay(id, disp) => {
                self.displayed.insert(id, disp);
                self.apply_style(id);
                self.layout();
            }
            Step::SetVisible(id, vis) => {
                self.visible.insert(id, vis);
            }
            Step::Frame => {}
            Step::Renew(id, src) => {
                self.set_source(id, src);
                self.layout();
                reports.extend(self.images.renew(&self.kernel, &[id]));
            }
        }
        // Mirror `Presenter::paint_frame` (`content_region/presenter.rs`):
        // prepare ready pixels before paint, sample bitmaps and cache at the
        // actual paint point, submit the frame, then sync and settle separately.
        let mut pictures = Vec::new();
        for (&id, &vis) in &self.visible {
            if self.displayed[&id] && vis {
                let (w, h) = self.sizes[&id];
                pictures.push(VisiblePicture {
                    id,
                    rect: (0., 0., w, h),
                    clip: None,
                    on_screen: true,
                    rank: id,
                    zoom: 1.0,
                    on_pixel_grid: true,
                });
            }
        }
        let walk = RevealWalk { pictures };
        let rev_reports = self
            .images
            .prepare_reveal_before_paint(&self.kernel, &walk, 1.0);
        let (paint_sig, paint_bitmaps) = self.snapshot(&rev_reports, &self.images.load_events);
        self.images.frame_submitted();
        reports.extend(rev_reports);

        let vis = self.visible.clone();
        reports.extend(
            self.images
                .sync_visible(&self.kernel, &[2, 3], 1.0, move |id| {
                    vis.get(&id).copied().unwrap_or(false)
                }),
        );
        reports.extend(self.images.wait(SETTLED));
        // Consume any Prepared::Failed / RequestStatus::Failed that landed between poll() and pending().
        reports.extend(self.images.poll());
        let events = std::mem::take(&mut self.images.load_events);
        let journal = self.images.take_journal();
        let (frame_sig, bitmaps) = self.snapshot(&reports, &events);
        StepOutcome {
            paint_sig,
            paint_bitmaps,
            frame_sig,
            bitmaps,
            events,
            journal,
        }
    }
}

fn fixed_and_generated_scenarios(
    big: &[u8],
    generated_count: usize,
) -> Vec<(&'static str, u64, Vec<Step>)> {
    let (b_small, b_mid, b_full) = scenario_budgets(big);

    let mut scenarios = vec![
        (
            "seed_r12_two_images_after_growth",
            b_small,
            vec![
                Step::ResizeBox(2, 800., 600.),
                Step::Assign(2, "big.jpg"),
                Step::SetBudget(b_full),
                Step::SetDisplay(3, true),
                Step::SetVisible(3, true),
                Step::ResizeBox(3, 800., 600.),
                Step::Assign(3, "big.jpg"),
                Step::Frame,
            ],
        ),
        (
            "seed_r13_refused_resize_restores_thumbnail_and_mirror",
            b_mid,
            vec![
                Step::ResizeBox(2, 128., 96.),
                Step::Assign(2, "big.jpg"),
                Step::SetBudget(b_small),
                Step::ResizeBox(2, 1536., 1152.),
                Step::SetVisible(2, false),
                Step::SetBudget(b_mid),
                Step::ResizeBox(2, 128., 96.),
                Step::SetVisible(2, true),
                Step::Frame,
                Step::SetDisplay(3, true),
                Step::SetVisible(3, true),
                Step::SetBudget(b_small),
                Step::ResizeBox(3, 1536., 1152.),
                Step::Assign(3, "big.jpg"),
                Step::SetBudget(b_mid),
                Step::ResizeBox(3, 128., 96.),
                Step::Frame,
            ],
        ),
        (
            "seed_r14_shrink_refusal_then_budget_recovers",
            b_mid,
            vec![
                Step::ResizeBox(2, 128., 96.),
                Step::Assign(2, "big.jpg"),
                Step::SetBudget(b_small),
                Step::SetVisible(2, false),
                Step::SetVisible(2, true),
                Step::SetBudget(b_mid),
                Step::Frame,
                Step::SetBudget(b_small),
                Step::Assign(2, "small.png"),
                Step::Assign(2, "big.jpg"),
                Step::ResizeBox(2, 512., 384.),
                Step::ResizeBox(2, 128., 96.),
            ],
        ),
        (
            "seed_r15_hidden_metadata_load_then_refuse_then_recover",
            b_small,
            vec![
                Step::SetDisplay(2, false),
                Step::ResizeBox(2, 400., 300.),
                Step::Assign(2, "big.jpg"),
                Step::SetDisplay(2, true),
                Step::Frame,
                Step::SetDisplay(2, false),
                Step::SetBudget(b_full),
                Step::SetDisplay(3, true),
                Step::SetVisible(3, true),
                Step::ResizeBox(3, 400., 300.),
                Step::Assign(3, "big.jpg"),
                Step::SetDisplay(2, true),
                Step::Frame,
            ],
        ),
        (
            "seed_r16_switch_source_refused_then_hide_and_recover",
            b_mid,
            vec![
                Step::ResizeBox(2, 128., 96.),
                Step::Assign(2, "big.jpg"),
                Step::SetBudget(b_small),
                Step::Assign(2, "small.png"),
                Step::Assign(2, "big.jpg"),
                Step::SetDisplay(2, false),
                Step::SetBudget(b_mid),
                Step::SetDisplay(2, true),
                Step::Frame,
            ],
        ),
    ];

    let sources = ["big.jpg", "small.png", "missing.png", "corrupt.png", ""];
    let boxes = [(128., 96.), (400., 300.), (800., 600.), (1536., 1152.)];
    let budgets = [b_small, b_mid, b_full];
    let names = [
        "gen_00", "gen_01", "gen_02", "gen_03", "gen_04", "gen_05", "gen_06", "gen_07", "gen_08",
        "gen_09", "gen_10", "gen_11", "gen_12", "gen_13", "gen_14", "gen_15", "gen_16", "gen_17",
        "gen_18", "gen_19", "gen_20", "gen_21", "gen_22", "gen_23",
    ];
    for (seed_idx, name) in names.into_iter().take(generated_count).enumerate() {
        let mut x: u64 =
            0x9E37_79B9_7F4A_7C15u64 ^ (seed_idx as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mut next = || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        let init_budget = budgets[(next() as usize) % budgets.len()];
        let mut steps = Vec::with_capacity(30);
        for _ in 0..30 {
            let v = if next() % 3 == 0 { 3 } else { 2 };
            let step = match next() % 7 {
                0 => Step::Assign(v, sources[(next() as usize) % sources.len()]),
                1 => {
                    let (w, h) = boxes[(next() as usize) % boxes.len()];
                    Step::ResizeBox(v, w, h)
                }
                2 => Step::SetBudget(budgets[(next() as usize) % budgets.len()]),
                3 => Step::SetDisplay(v, next() % 2 == 0),
                4 => Step::SetVisible(v, next() % 2 == 0),
                5 => Step::Frame,
                _ => Step::Renew(v, sources[(next() as usize) % sources.len()]),
            };
            steps.push(step);
        }
        scenarios.push((name, init_budget, steps));
    }
    scenarios
}

fn run_scenario_suite(
    suite: &str,
    big: Arc<[u8]>,
    generated_count: usize,
    expected_tag: &'static str,
    expected_dims: ((u32, u32), (u32, u32), (u32, u32)),
) {
    let scenarios = fixed_and_generated_scenarios(&big, generated_count);
    let (thumb_dims, mid_dims, big_dims) = expected_dims;

    std::thread::scope(|scope| {
        let handles: Vec<_> = scenarios
            .into_iter()
            .map(|(name, budget, steps)| {
                let big = big.clone();
                scope.spawn(move || {
                    let mut journaled = Machine::new(big.clone(), budget, true);
                    let mut quiet = Machine::new(big, budget, false);
                    let mut incarnations: BTreeMap<ViewId, u64> = BTreeMap::new();
                    let mut seen_errors: BTreeMap<(ViewId, u64, u64), usize> = BTreeMap::new();
                    let mut seen_journal: BTreeMap<(ViewId, u64, u64), usize> = BTreeMap::new();
                    let mut total_journal = Vec::new();
                    let mut outcomes = Vec::with_capacity(steps.len());

                    for (i, step) in steps.iter().copied().enumerate() {
                        let mut before_logged = journaled.images.journal.logged.clone();
                        if let Step::Renew(id, src) = step {
                            if journaled.images.views.get(&id).is_some_and(|v| {
                                v.symbol_size.is_none()
                                    && (!journaled.images.bitmaps.contains_key(&id)
                                        || v.source != src)
                            }) {
                                *incarnations.entry(id).or_default() += 1;
                                before_logged.remove(&id);
                            }
                        }
                        let a = journaled.run_step(step);
                        let b = quiet.run_step(step);
                        assert_eq!(
                            a.paint_sig, b.paint_sig,
                            "{suite}/{name} step {i} ({step:?}): journaling must not alter paint-point frames or cache"
                        );
                        assert_eq!(
                            a.frame_sig, b.frame_sig,
                            "{suite}/{name} step {i} ({step:?}): journaling must not alter settled frames or cache"
                        );
                        assert_eq!(
                            a.events, b.events,
                            "{suite}/{name} step {i} ({step:?}): journaling must not alter events"
                        );
                        assert!(
                            b.journal.is_empty(),
                            "disabled journal must emit no lines"
                        );

                        for ev in &a.events {
                            if let Some(msg) = &ev.error {
                                let inc = incarnations.get(&ev.id).copied().unwrap_or(0);
                                let count =
                                    seen_errors.entry((ev.id, inc, ev.assignment)).or_default();
                                *count += 1;
                                assert_eq!(
                                    *count, 1,
                                    "{suite}/{name} step {i}: duplicate error for view {} inc {inc} assignment {}",
                                    ev.id, ev.assignment
                                );
                                if msg.starts_with("too large") {
                                    let (needs, cap) = parse_budget_reason(msg).unwrap_or_else(
                                        || {
                                            panic!(
                                                "{suite}/{name} step {i}: missing budget figures in {msg:?}"
                                            )
                                        },
                                    );
                                    assert!(needs > cap, "{msg:?}");
                                }
                            }
                        }
                        let mut newly_logged = 0usize;
                        for (&id, &identity) in &journaled.images.journal.logged {
                            if before_logged.get(&id) != Some(&identity) {
                                newly_logged += 1;
                                let inc = incarnations.get(&id).copied().unwrap_or(0);
                                let count =
                                    seen_journal.entry((id, inc, identity.1)).or_default();
                                *count += 1;
                                assert_eq!(
                                    *count, 1,
                                    "{suite}/{name} step {i}: duplicate journal entry for view {id} inc {inc} assignment {}",
                                    identity.1
                                );
                            }
                        }
                        assert_eq!(
                            a.journal.len(),
                            newly_logged,
                            "{suite}/{name} step {i}: journal line count must match newly refused assignments"
                        );
                        for line in &a.journal {
                            assert_valid_journal_line(line);
                        }
                        total_journal.extend(a.journal.iter().cloned());
                        outcomes.push(a);
                    }

                    // Fixed-seed pixel-identity and dimension checks for rounds 12–16,
                    // asserting both the actual paint point (immediately after
                    // `prepare_reveal_before_paint`, catching any one-frame-late blank
                    // picture) and the settled state.
                    let thumb = Some((thumb_dims.0, thumb_dims.1, expected_tag));
                    let mid = Some((mid_dims.0, mid_dims.1, expected_tag));
                    let full = Some((big_dims.0, big_dims.1, expected_tag));
                    match name {
                        "seed_r12_two_images_after_growth" => {
                            assert!(outcomes[1].events.iter().any(|e| e.id == 2
                                && e.error.as_deref().and_then(parse_budget_reason).is_some()));
                            assert_eq!(total_journal.len(), 1);
                            assert_eq!(outcomes[6].bitmaps[0], None);
                            assert_eq!(
                                outcomes[7].paint_bitmaps,
                                [full, full],
                                "{suite} R12: main restores cached bitmap at paint time on reveal"
                            );
                            assert_eq!(
                                outcomes[7].bitmaps,
                                [full, full],
                                "{suite} R12: main keeps cached bitmap after reveal settles"
                            );
                        }
                        "seed_r13_refused_resize_restores_thumbnail_and_mirror" => {
                            assert_eq!(
                                outcomes[3].paint_bitmaps[0], thumb,
                                "{suite} R13: refused resize keeps thumbnail pixels at paint time"
                            );
                            assert_eq!(
                                outcomes[3].bitmaps[0], thumb,
                                "{suite} R13: refused resize keeps thumbnail pixels when settled"
                            );
                            assert_eq!(outcomes[6].bitmaps[0], None);
                            assert_eq!(
                                outcomes[7].paint_bitmaps[0], thumb,
                                "{suite} R13: reveal restores cached thumbnail at paint time (no blank frame)"
                            );
                            assert_eq!(
                                outcomes[7].bitmaps[0], thumb,
                                "{suite} R13: reveal keeps cached thumbnail when settled"
                            );
                            assert_eq!(outcomes[8].paint_bitmaps[0], thumb);
                            assert!(outcomes[13].events.iter().any(|e| e.id == 3
                                && e.error.as_deref().and_then(parse_budget_reason).is_some()));
                            assert_eq!(outcomes[13].bitmaps[1], None);
                            assert_eq!(
                                outcomes[15].paint_bitmaps[1], thumb,
                                "{suite} R13 mirror: shrinking back restores cached thumbnail at paint time"
                            );
                            assert_eq!(outcomes[15].bitmaps[1], thumb);
                        }
                        "seed_r14_shrink_refusal_then_budget_recovers" => {
                            assert_eq!(outcomes[4].bitmaps[0], None);
                            assert_eq!(
                                outcomes[5].paint_bitmaps[0], thumb,
                                "{suite} R14: budget recovery restores thumbnail at paint time (no blank frame)"
                            );
                            assert_eq!(
                                outcomes[5].bitmaps[0], thumb,
                                "{suite} R14: budget recovery keeps thumbnail when settled"
                            );
                            assert_eq!(outcomes[6].paint_bitmaps[0], thumb);
                            let late_lines: usize = outcomes[9..=11]
                                .iter()
                                .map(|o| o.journal.len())
                                .sum();
                            assert_eq!(
                                late_lines, 1,
                                "{suite} R14: one journal line across refused resizes"
                            );
                        }
                        "seed_r15_hidden_metadata_load_then_refuse_then_recover" => {
                            assert!(
                                outcomes[2].events.iter().any(|e| e.id == 2 && e.error.is_none()),
                                "{suite} R15: hidden metadata load fires load="
                            );
                            assert!(
                                outcomes[3].events.is_empty() && outcomes[3].journal.len() == 1,
                                "{suite} R15: reveal refusal after metadata load journals once with no error="
                            );
                            assert_eq!(outcomes[10].bitmaps[0], None);
                            assert_eq!(
                                outcomes[11].paint_bitmaps,
                                [mid, mid],
                                "{suite} R15: reveal restores cached pixels at paint time once budget grows"
                            );
                            assert_eq!(
                                outcomes[11].bitmaps,
                                [mid, mid],
                                "{suite} R15: reveal keeps cached pixels when settled"
                            );
                            assert_eq!(outcomes[12].paint_bitmaps, [mid, mid]);
                        }
                        "seed_r16_switch_source_refused_then_hide_and_recover" => {
                            assert_eq!(
                                outcomes[3].bitmaps[0],
                                Some((32, 24, "small")),
                                "{suite} R16: switched small.png draws small pixels"
                            );
                            assert_eq!(
                                outcomes[4].journal.len(),
                                1,
                                "{suite} R16: refused switch journals once"
                            );
                            assert_eq!(outcomes[6].bitmaps[0], None);
                            assert_eq!(
                                outcomes[7].paint_bitmaps[0], thumb,
                                "{suite} R16: reveal restores big thumbnail at paint time, not blank or small.png"
                            );
                            assert_eq!(
                                outcomes[7].bitmaps[0], thumb,
                                "{suite} R16: reveal keeps big thumbnail when settled"
                            );
                            assert_eq!(outcomes[8].paint_bitmaps[0], thumb);
                        }
                        _ => {}
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("scenario thread");
        }
    });
}

/// Generated sequences and the fixed seeds from rounds 12–16 produce identical
/// paint-point and settled bitmap, pixel, cache, and event output with
/// journaling enabled vs disabled, and emit at most one `error=` and one
/// redacted journal line per refused assignment.
#[test]
fn refusal_reporting_matches_main_frames_and_cache() {
    // Isolate from the shared process worker pool so heavy 12 MP decodes do not
    // contend with wall-clock-settled tests running in the same test binary.
    if !crate::own_process() {
        return;
    }
    std::env::set_var("EXACT_PICTURES_AT_MOUNT", "0");
    std::env::set_var("EXACT_PICTURE_PARTS", "1");
    std::env::set_var("EXACT_IMAGE_VIEWPORTS", "8");

    // Pre-build fixtures once before fanning out across threads.
    let wide_png = cached_wide_oversized_png();
    let _ = cached_small_png();

    run_scenario_suite(
        "portable_png",
        wide_png,
        8,
        "wide_png",
        ((128, 1), (512, 1), (896, 1)),
    );

    #[cfg(not(any(windows, target_os = "android")))]
    {
        let big_jpeg = cached_big_jpeg();
        run_scenario_suite(
            "jpeg_12mp",
            big_jpeg,
            24,
            "big_jpg",
            ((128, 96), (512, 384), (896, 672)),
        );
    }
}
