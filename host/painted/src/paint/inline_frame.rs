//! Inline geometry retained with the paragraph's accepted picture.
use super::*;
use std::cell::OnceCell;
use std::ops::Range;

pub(crate) mod selection;

/// A paragraph's own overflow clip edge in scroll coordinates (CSS Overflow 3 §3.2),
/// retaining the rounded padding-box outline when any corner is rounded.
#[derive(Clone)]
pub(crate) struct OverflowClip {
    pub(crate) rect: Rect4,
    outline: Option<Rc<exact_kernel::svg::Path>>,
}

impl OverflowClip {
    pub(crate) fn from_shape(shape: &Shape) -> Self {
        Self {
            rect: shape.rect,
            outline: shape.rounded_outline(),
        }
    }

    pub(crate) fn contains(&self, x: f32, y: f32) -> bool {
        let r = self.rect;
        x >= r.0
            && x < r.0 + r.2
            && y >= r.1
            && y < r.1 + r.3
            && self
                .outline
                .as_deref()
                .is_none_or(|path| path.contains((x, y), false))
    }
}

type RunReachKey = ([u32; 4], exact_kernel::BoxDecorationBreak);

#[derive(Clone, Copy)]
struct SlopBounds {
    scroll: Rect4,
    viewport: Rect4,
}

fn dimension_reads_env(d: &Dimension) -> bool {
    matches!(
        d,
        Dimension::Env(..)
            | Dimension::Segment(..)
            | Dimension::Viewport(..)
            | Dimension::Compare(..)
    )
}

#[derive(Clone)]
enum CapturedSlop {
    Fixed([f32; 4]),
    Env {
        resolved: [f32; 4],
        sides: Box<[Dimension; 4]>,
    },
}

impl CapturedSlop {
    fn capture(kernel: &Kernel, node: &NodeRef<'_>) -> (Self, bool) {
        if node.node_type != NodeType::Text
            || !node.style.may_have_hit_slop()
            || node.style.overflow_x != Overflow::Visible
            || node.style.overflow_y != Overflow::Visible
        {
            return (Self::Fixed([0.0; 4]), false);
        }
        let resolved = node.style.hit_slop(&kernel.env_of(node.id));
        debug_assert!(resolved.iter().all(|v| v.is_finite() && *v >= 0.0));
        let r = &node.style.rare;
        let raw = [
            &r.hit_slop_top,
            &r.hit_slop_right,
            &r.hit_slop_bottom,
            &r.hit_slop_left,
        ];
        if raw.iter().any(|d| dimension_reads_env(d)) {
            let sides = Box::new([
                r.hit_slop_top.clone(),
                r.hit_slop_right.clone(),
                r.hit_slop_bottom.clone(),
                r.hit_slop_left.clone(),
            ]);
            (Self::Env { resolved, sides }, true)
        } else {
            (Self::Fixed(resolved), false)
        }
    }

    fn resolved(&self) -> [f32; 4] {
        match self {
            Self::Fixed(s) | Self::Env { resolved: s, .. } => *s,
        }
    }

    fn eval_acknowledged(&self, kernel: &Kernel, view: ViewId) -> [f32; 4] {
        match self {
            Self::Fixed(s) => *s,
            Self::Env { sides, .. } => {
                let env = kernel.env_of(view);
                let s = sides.each_ref().map(|d| d.at_basis(&env, 0.0).max(0.0));
                debug_assert!(s.iter().all(|v| v.is_finite() && *v >= 0.0));
                s
            }
        }
    }
}

/// Which style source inline `-exact-hit-slop` reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlopRead {
    /// Resolved slop captured at paint time (O(1) cached bounds).
    Captured,
    /// Acknowledged style re-evaluated for captured `env()` lengths after safe-area changes,
    /// without reading unacknowledged live `node.style`.
    CapturedEnv,
    /// Live `node.style.hit_slop`, reserved for post-`pointerdown` mouse release.
    Live,
}

struct HitRun {
    view: ViewId,
    key: exact_kernel::NodeKey,
    slop: CapturedSlop,
    rects: Vec<(usize, Rect4)>,
}

impl CapturedSlop {
    /// The slop of run `view` (captured with `key`) as `read` reads it.
    fn read(
        &self,
        kernel: &Kernel,
        view: ViewId,
        key: exact_kernel::NodeKey,
        read: SlopRead,
    ) -> [f32; 4] {
        match read {
            SlopRead::Captured => self.resolved(),
            SlopRead::CapturedEnv => self.eval_acknowledged(kernel, view),
            SlopRead::Live => {
                let Some(node) = kernel.node(view) else {
                    return [0.0; 4];
                };
                if node.key != key
                    || node.node_type != NodeType::Text
                    || !node.style.may_have_hit_slop()
                {
                    return [0.0; 4];
                }
                let s = node.style.hit_slop(&kernel.env_of(view));
                debug_assert!(s.iter().all(|v| v.is_finite() && *v >= 0.0));
                s
            }
        }
    }
}

impl HitRun {
    fn current_slop(&self, kernel: &Kernel, read: SlopRead) -> [f32; 4] {
        self.slop.read(kernel, self.view, self.key, read)
    }
}

fn rect_contains(r: Rect4, x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// Clip `rect` to `frag_clip`, preserving in-clip zero-width insertion rectangles
/// (`rect.2 == 0.0`) until after `-exact-hit-slop` growth while discarding boxes
/// clipped completely outside `frag_clip`.
fn clipped_for_slop(rect: Rect4, frag_clip: Option<Rect4>) -> Option<Rect4> {
    if rect.2 < 0.0 || rect.3 <= 0.0 {
        return None;
    }
    let Some(clip) = frag_clip else {
        return Some(rect);
    };
    if clip.2 <= 0.0 || clip.3 <= 0.0 {
        return None;
    }
    let y0 = rect.1.max(clip.1);
    let y1 = (rect.1 + rect.3).min(clip.1 + clip.3);
    if y1 <= y0 {
        return None;
    }
    if rect.2 == 0.0 {
        return (rect.0 >= clip.0 && rect.0 <= clip.0 + clip.2).then_some((
            rect.0,
            y0,
            0.0,
            y1 - y0,
        ));
    }
    let x0 = rect.0.max(clip.0);
    let x1 = (rect.0 + rect.2).min(clip.0 + clip.2);
    (x1 > x0).then_some((x0, y0, x1 - x0, y1 - y0))
}

fn env_safe_area(kernel: &Kernel) -> [u32; 4] {
    let env = kernel.env();
    [env.top, env.right, env.bottom, env.left].map(f32::to_bits)
}

fn slop_bounds_for(
    base: Rect4,
    [st, sr, sb, sl]: [f32; 4],
    overflow_clip: Option<&OverflowClip>,
) -> Option<Rect4> {
    let r = (base.0 - sl, base.1 - st, base.2 + sl + sr, base.3 + st + sb);
    let r = match overflow_clip {
        Some(clip) => super::intersect(r, clip.rect),
        None => r,
    };
    (r.2 > 0.0 && r.3 > 0.0).then_some(r)
}

fn compute_base_bounds(
    paragraph: &Paragraph,
    box_origin: (f32, f32),
    placements: &[LinePlacement],
    fragment_clips: Option<&[Rect4]>,
    (max_above, max_below, max_sides): (f32, f32, f32),
) -> Option<Rect4> {
    let mut base: Option<Rect4> = None;
    for (i, line) in paragraph.layout_runs().enumerate() {
        let Some((frag_idx, &(_, rel))) = placements
            .iter()
            .enumerate()
            .find(|(_, (lines, _))| lines.contains(&i))
        else {
            continue;
        };
        let (mut x0, mut x1) = if line.glyphs.is_empty() {
            (0.0f32, line.line_w.max(0.0))
        } else {
            (f32::INFINITY, f32::NEG_INFINITY)
        };
        for g in line.glyphs {
            x0 = x0.min(g.x.min(g.x + g.w));
            x1 = x1.max(g.x.max(g.x + g.w));
        }
        for room in line.rooms {
            x0 = x0.min(room.x.min(room.x + room.w));
            x1 = x1.max(room.x.max(room.x + room.w));
        }
        if !x0.is_finite() {
            x0 = 0.0;
            x1 = line.line_w.max(0.0);
        }
        let left = box_origin.0 + rel.0 + x0 - max_sides;
        let right = box_origin.0 + rel.0 + x1 + max_sides;
        let top = box_origin.1 + rel.1 + (line.line_y - max_above).min(line.line_top);
        let bottom =
            box_origin.1 + rel.1 + (line.line_y + max_below).max(line.line_top + line.line_height);
        let mut rect = (left, top, (right - left).max(0.0), (bottom - top).max(0.0));
        if let Some(clips) = fragment_clips {
            let clip = clips[frag_idx];
            if clip.2 <= 0.0 || clip.3 <= 0.0 {
                continue;
            }
            // Keep closed horizontal endpoints so a line touching a column clip edge
            // still bounds zero-width insertion rects accepted by `clipped_for_slop`.
            let x0 = rect.0.max(clip.0);
            let x1 = (rect.0 + rect.2).min(clip.0 + clip.2);
            let y0 = rect.1.max(clip.1);
            let y1 = (rect.1 + rect.3).min(clip.1 + clip.3);
            if x1 < x0 || y1 <= y0 {
                continue;
            }
            rect = (x0, y0, x1 - x0, y1 - y0);
        }
        base = Some(super::rows::union(base, rect));
    }
    base
}

#[derive(Clone, Copy, PartialEq)]
struct BoxBits {
    owner: exact_kernel::NodeKey,
    fit_scale: u32,
    size: [u32; 2],
    content: [u32; 4],
    line_offset: u32,
    item_box: Option<[u32; 4]>,
    has_columns: bool,
}

impl BoxBits {
    fn of(kernel: &Kernel, owner: &NodeRef<'_>) -> Self {
        let c = exact_kernel::svg::scene::content_box(kernel, owner);
        Self {
            owner: owner.key,
            fit_scale: owner.fit_scale().to_bits(),
            size: [owner.frame.width, owner.frame.height].map(f32::to_bits),
            content: [c.0, c.1, c.2, c.3].map(f32::to_bits),
            line_offset: kernel.text_line_offset(owner).to_bits(),
            item_box: kernel
                .text_item_box(owner)
                .map(|b| [b.x, b.y, b.width, b.height].map(f32::to_bits)),
            has_columns: kernel.columns(owner.key).is_some(),
        }
    }
}

fn frag_bits(g: &exact_kernel::fragment::Fragment) -> ([u32; 6], (u32, u32)) {
    (
        [g.x, g.y, g.width, g.height, g.dx, g.dy].map(f32::to_bits),
        g.lines,
    )
}

fn run_reach_key(node: &NodeRef<'_>) -> RunReachKey {
    let sides = node.inline_background_reach();
    let (above, below) = node.inline_background_block_reach();
    (
        [sides.start, sides.end, above, below].map(f32::to_bits),
        node.style.rare.box_decoration_break,
    )
}

struct InlineRun {
    key: exact_kernel::NodeKey,
    parent: Option<ViewId>,
    order: usize,
    runs: Range<usize>,
    metrics: (f32, f32),
    reach: crate::text::BoxReach,
    reach_key: RunReachKey,
    is_text: bool,
    painted_eligible: bool,
    slop: CapturedSlop,
}

pub(super) struct Captured {
    owner_id: ViewId,
    layout: BoxBits,
    stamp: Option<exact_kernel::text::ParagraphStamp>,
    fragments: Vec<([u32; 6], (u32, u32))>,
    flow_shapes: Vec<exact_kernel::FlowShape>,
    paragraph: Rc<Paragraph>,
    run_sources: Vec<ViewId>,
    runs: HashMap<ViewId, InlineRun>,
    safe_area: [u32; 4],
    may_have_slop: bool,
    has_env_slop: bool,
    has_slop: bool,
    needs_rect_exact: bool,
    slop_pad: ([f32; 4], f32, f32, f32),
    hit_runs: OnceCell<Vec<HitRun>>,
    selection: Option<selection::Source>,
}

impl Captured {
    pub(super) fn views(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.runs.keys().copied()
    }

    pub(super) fn new(
        kernel: &Kernel,
        presented: Option<&dyn Fn(ViewId) -> super::Presented>,
        owner: &NodeRef<'_>,
        paragraph: &Rc<Paragraph>,
        palette: &[RunPaint],
    ) -> Option<Rc<Self>> {
        let mut runs = HashMap::<ViewId, InlineRun>::new();
        let run_sources: Vec<ViewId> = palette.iter().map(|p| p.source).collect();
        let mut may_have_slop = false;
        let mut has_env_slop = false;
        let mut has_slop = false;
        let mut needs_rect_exact = false;
        let mut max_slop = [0.0f32; 4];
        let (mut max_above, mut max_below, mut max_sides) = (0.0f32, 0.0f32, 0.0f32);
        let mut capture_node = |node: &NodeRef<'_>, order: usize, range: Range<usize>| {
            let style = node.computed_style(StyleMask::INHERITED);
            let style = exact_kernel::TextStyle::from_style(&style).scaled(owner.fit_scale());
            let (above, below) = node.inline_background_block_reach();
            let metrics = paragraph.inline_metrics(style);
            let sides = node.inline_background_reach();
            let is_text = node.node_type == NodeType::Text;
            let painted_paints =
                is_text && super::visibility::paints_opt(kernel, presented, node.id, None);
            let painted_eligible = painted_paints
                && node.computed_row(StyleId::PointerEvents, |s| s.pointer_events)
                    != exact_kernel::PointerEvents::None;
            if is_text {
                max_above = max_above.max(metrics.0 + above);
                max_below = max_below.max(metrics.1 + below);
                max_sides = max_sides.max(sides.start.max(sides.end));
                if sides.start > 0.0
                    || sides.end > 0.0
                    || above > 0.0
                    || below > 0.0
                    || metrics.0 > style.font_size * 1.05
                    || metrics.1 > style.font_size * 0.35
                {
                    needs_rect_exact = true;
                }
            }
            let (slop, is_env_slop) = CapturedSlop::capture(kernel, node);
            let resolved_slop = slop.resolved();
            if is_env_slop {
                has_env_slop = true;
                may_have_slop = true;
            }
            if resolved_slop[0] + resolved_slop[1] + resolved_slop[2] + resolved_slop[3] > 0.0 {
                may_have_slop = true;
                has_slop = true;
                for (m, s) in max_slop.iter_mut().zip(resolved_slop) {
                    *m = m.max(s);
                }
            }
            InlineRun {
                key: node.key,
                parent: node.parent.filter(|&p| p != owner.id),
                order,
                runs: range,
                metrics,
                reach: crate::text::BoxReach {
                    sides,
                    above,
                    below,
                    clone_reaches: Vec::new(),
                },
                reach_key: run_reach_key(node),
                is_text,
                painted_eligible,
                slop,
            }
        };
        // Walk the owner's shown inline subtree in document preorder so bare
        // `text id="empty"` nodes (no text literal, zero canonical runs) are
        // captured at their exact canonical boundary alongside palette runs.
        if owner.props.str(PropId::Text).is_none() {
            #[allow(clippy::too_many_arguments)]
            fn walk_inline(
                kernel: &Kernel,
                parent: &NodeRef<'_>,
                cursor: &mut usize,
                order: &mut usize,
                runs: &mut HashMap<ViewId, InlineRun>,
                capture: &mut impl FnMut(&NodeRef<'_>, usize, Range<usize>) -> InlineRun,
            ) {
                for child_id in parent.children() {
                    let Some(child) = kernel.node(child_id) else {
                        continue;
                    };
                    if child.node_type == NodeType::Text && child.is_shown_run() {
                        let my_order = *order;
                        *order += 1;
                        let first = *cursor;
                        if child.props.str(PropId::Text).is_some() {
                            *cursor += 1;
                        } else {
                            walk_inline(kernel, &child, cursor, order, runs, capture);
                        }
                        runs.insert(child.id, capture(&child, my_order, first..*cursor));
                    } else if child.inline_box().is_some() {
                        let my_order = *order;
                        *order += 1;
                        let first = *cursor;
                        *cursor += 1;
                        runs.insert(child.id, capture(&child, my_order, first..*cursor));
                    }
                }
            }
            let (mut cursor, mut order) = (0usize, 0usize);
            walk_inline(
                kernel,
                owner,
                &mut cursor,
                &mut order,
                &mut runs,
                &mut capture_node,
            );
            debug_assert_eq!(cursor, palette.len());
        }
        // Populate per-run clone reaches and ancestor font-size checks from the
        // canonical palette. Ancestors keep their own font, even when every leaf is larger.
        for (i, paint) in palette.iter().enumerate() {
            let mut at = paint.source;
            let mut leaf_font_size = None;
            while at != owner.id {
                let Some(node) = kernel.node(at) else { break };
                let (cr, jr) = node.inline_clone_reach_at(paint.source);
                if !cr.is_empty() || !jr.is_empty() {
                    needs_rect_exact = true;
                }
                if leaf_font_size.is_none() {
                    let style = node.computed_style(StyleMask::INHERITED);
                    leaf_font_size = Some(style.font_size * owner.fit_scale());
                }
                if let Some(entry) = runs.get_mut(&at) {
                    if at != paint.source {
                        if let Some(fs) = leaf_font_size {
                            if entry.metrics.0 + entry.reach.above > fs * 1.05
                                || entry.metrics.1 + entry.reach.below > fs * 0.35
                            {
                                needs_rect_exact = true;
                            }
                        }
                    }
                    if !cr.is_empty() || !jr.is_empty() {
                        entry.reach.clone_reaches.push((i, cr, jr));
                    }
                }
                let Some(parent) = node.parent else { break };
                at = parent;
            }
        }
        let max_neg_edge = paragraph
            .runs()
            .iter()
            .fold(0.0f32, |m, r| m.min(r.edges.start).min(r.edges.end))
            .min(0.0)
            .abs();
        max_sides += max_neg_edge;
        if !needs_rect_exact {
            needs_rect_exact = paragraph.layout_runs().any(|l| !l.rooms.is_empty());
        }
        let selection =
            selection::Source::capture(kernel, owner, paragraph, palette, runs.keys().copied());
        let keep = !runs.is_empty() || selection.is_some();
        keep.then(|| {
            Rc::new(Self {
                owner_id: owner.id,
                layout: BoxBits::of(kernel, owner),
                stamp: owner.paragraph_stamp(),
                fragments: kernel
                    .fragments(owner.key)
                    .unwrap_or(&[])
                    .iter()
                    .map(frag_bits)
                    .collect(),
                flow_shapes: owner.flow_shapes().to_vec(),
                paragraph: paragraph.clone(),
                run_sources,
                runs,
                safe_area: env_safe_area(kernel),
                may_have_slop,
                has_env_slop,
                has_slop,
                needs_rect_exact,
                slop_pad: (max_slop, max_above, max_below, max_sides),
                hit_runs: OnceCell::new(),
                selection,
            })
        })
    }

    /// The paragraph's text runs in tree order (preorder), with their per-line border boxes.
    fn hit_runs(&self) -> &[HitRun] {
        self.hit_runs.get_or_init(|| {
            let mut entries: Vec<(ViewId, &InlineRun)> = self
                .runs
                .iter()
                .filter(|(_, run)| run.is_text)
                .map(|(&view, run)| (view, run))
                .collect();
            entries.sort_by_key(|&(_, run)| run.order);
            let rects = self.paragraph.inline_rects_batch(
                entries
                    .iter()
                    .map(|(_, run)| (run.runs.clone(), run.metrics, &run.reach)),
            );
            entries
                .into_iter()
                .zip(rects)
                .map(|((view, run), rects)| HitRun {
                    view,
                    key: run.key,
                    slop: run.slop.clone(),
                    rects,
                })
                .collect()
        })
    }

    pub(super) fn place(
        self: &Rc<Self>,
        box_origin: (f32, f32),
        box_rect: Rect4,
        local_origin: (f32, f32),
        fragments: &[exact_kernel::fragment::Fragment],
        overflow_clip: Option<OverflowClip>,
        transform: Transform,
    ) -> Rc<PaintedInline> {
        let (placements, fragment_clips) = if fragments.is_empty() {
            (vec![(0..usize::MAX, local_origin)], None)
        } else {
            let mut places = Vec::with_capacity(fragments.len());
            let mut clips = Vec::with_capacity(fragments.len());
            for g in fragments {
                places.push((
                    g.lines.0 as usize..g.lines.1 as usize,
                    (local_origin.0 + g.dx, local_origin.1 + g.dy),
                ));
                clips.push((box_rect.0 + g.x, box_rect.1 + g.y, g.width, g.height));
            }
            (places, Some(clips.into()))
        };
        let (max_slop, max_above, max_below, max_sides) = self.slop_pad;
        let base_bounds = if self.may_have_slop {
            compute_base_bounds(
                &self.paragraph,
                box_origin,
                &placements,
                fragment_clips.as_deref(),
                (max_above, max_below, max_sides),
            )
        } else {
            None
        };
        let slop_bounds = if self.has_slop {
            base_bounds
                .and_then(|base| slop_bounds_for(base, max_slop, overflow_clip.as_ref()))
                .map(|scroll| SlopBounds {
                    scroll,
                    viewport: super::bbox(transform, scroll),
                })
        } else {
            None
        };
        Rc::new(PaintedInline {
            captured: self.clone(),
            box_origin,
            placements: placements.into(),
            fragment_clips,
            overflow_clip,
            base_bounds,
            slop_bounds,
            transform,
        })
    }
}

type LinePlacement = (Range<usize>, (f32, f32));

#[derive(Clone)]
pub(crate) struct PaintedInline {
    captured: Rc<Captured>,
    /// Paragraph border-box origin in scroll coordinates (`b.text_origin`).
    box_origin: (f32, f32),
    /// Line fragment origins relative to the paragraph's border box.
    placements: Rc<[LinePlacement]>,
    /// Multi-column fragment clip rectangles in scroll coordinates, parallel to `placements`.
    fragment_clips: Option<Rc<[Rect4]>>,
    /// Paragraph's own overflow clip edge in scroll coordinates (CSS Overflow 3 §3.2).
    overflow_clip: Option<OverflowClip>,
    /// Unslopped scroll bounds for paragraphs whose runs may declare `-exact-hit-slop`.
    base_bounds: Option<Rect4>,
    /// Cached outer hit bounds of all slopped inline runs (scroll and viewport coordinates).
    slop_bounds: Option<SlopBounds>,
    transform: Transform,
}

impl std::fmt::Debug for PaintedInline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PaintedInline")
    }
}

impl PaintedInline {
    pub(crate) fn owner(&self) -> exact_kernel::NodeKey {
        self.captured.layout.owner
    }

    pub(crate) fn run_key(&self, view: ViewId) -> Option<exact_kernel::NodeKey> {
        self.captured.runs.get(&view).map(|run| run.key)
    }

    pub(crate) fn may_have_slop(&self) -> bool {
        self.captured.may_have_slop
    }

    pub(crate) fn has_slop(&self) -> bool {
        self.slop_bounds.is_some()
    }

    pub(crate) fn safe_area_changed(&self, kernel: &Kernel) -> bool {
        self.captured.has_env_slop && env_safe_area(kernel) != self.captured.safe_area
    }

    pub(crate) fn slop_read(&self, kernel: &Kernel, live: bool, retained: bool) -> SlopRead {
        if live && !retained {
            SlopRead::Live
        } else if !retained && self.safe_area_changed(kernel) {
            SlopRead::CapturedEnv
        } else {
            SlopRead::Captured
        }
    }

    pub(crate) fn parent_of(&self, view: ViewId) -> Option<ViewId> {
        self.captured.runs.get(&view).and_then(|r| r.parent)
    }

    pub(crate) fn slop_viewport_bounds(&self, kernel: &Kernel) -> Option<Rect4> {
        if self.safe_area_changed(kernel) {
            return self
                .dynamic_slop_scroll_bounds(kernel, SlopRead::CapturedEnv)
                .map(|scroll| super::bbox(self.transform, scroll));
        }
        self.slop_bounds.map(|s| s.viewport)
    }

    pub(crate) fn overflow_allows(&self, sx: f32, sy: f32) -> bool {
        self.overflow_clip
            .as_ref()
            .is_none_or(|clip| clip.contains(sx, sy))
    }

    /// Whether `view` and its captured inline ancestor chain remain mounted with the
    /// same keys, parents, and non-`display: none` styles below this paragraph.
    pub(crate) fn node_intact(&self, kernel: &Kernel, view: ViewId) -> bool {
        let mut at = view;
        let limit = self.captured.runs.len();
        for _ in 0..limit {
            let Some(run) = self.captured.runs.get(&at) else {
                return false;
            };
            let Some(node) = kernel.node(at) else {
                return false;
            };
            let expected_parent = run.parent.unwrap_or(self.captured.owner_id);
            if node.key != run.key
                || node.node_type != NodeType::Text
                || node.style.display == exact_kernel::Display::None
                || node.parent != Some(expected_parent)
            {
                return false;
            }
            match run.parent {
                Some(parent) => at = parent,
                None => {
                    return kernel
                        .node(self.captured.owner_id)
                        .is_some_and(|o| o.key == self.captured.layout.owner);
                }
            }
        }
        false
    }

    fn dynamic_max_slop(&self, kernel: &Kernel, read: SlopRead) -> Option<[f32; 4]> {
        debug_assert_ne!(read, SlopRead::Captured);
        let mut max_slop = [0.0f32; 4];
        let mut any = false;
        for (&view, run) in &self.captured.runs {
            if !run.is_text {
                continue;
            }
            let s = match read {
                SlopRead::Captured => unreachable!(),
                SlopRead::CapturedEnv => run.slop.eval_acknowledged(kernel, view),
                SlopRead::Live => {
                    let Some(node) = kernel.node(view) else {
                        continue;
                    };
                    // Most runs have no slop: skip them before walking their chain.
                    if !node.style.may_have_hit_slop() || !self.node_intact(kernel, view) {
                        continue;
                    }
                    let s = node.style.hit_slop(&kernel.env_of(view));
                    debug_assert!(s.iter().all(|v| v.is_finite() && *v >= 0.0));
                    s
                }
            };
            if s[0] + s[1] + s[2] + s[3] > 0.0 {
                any = true;
                for (m, v) in max_slop.iter_mut().zip(s) {
                    *m = m.max(v);
                }
            }
        }
        any.then_some(max_slop)
    }

    fn dynamic_slop_scroll_bounds(&self, kernel: &Kernel, read: SlopRead) -> Option<Rect4> {
        let max_slop = self.dynamic_max_slop(kernel, read)?;
        let base = self.base_bounds.or_else(|| {
            let (_, max_above, max_below, max_sides) = self.captured.slop_pad;
            compute_base_bounds(
                &self.captured.paragraph,
                self.box_origin,
                &self.placements,
                self.fragment_clips.as_deref(),
                (max_above, max_below, max_sides),
            )
        })?;
        slop_bounds_for(base, max_slop, self.overflow_clip.as_ref())
    }

    /// O(1) outer bound check rejecting points outside every slopped inline run in this paragraph,
    /// or resolving acknowledged `env()` / live mouse-release bounds according to `read`.
    pub(crate) fn slop_may_hit_for(
        &self,
        kernel: &Kernel,
        b: &PaintedBox,
        x: f32,
        y: f32,
        read: SlopRead,
    ) -> bool {
        if b.projected() {
            return false;
        }
        let scroll = match read {
            SlopRead::Captured => {
                let Some(bounds) = self.slop_bounds else {
                    return false;
                };
                if b.hit.is_none() && b.affine.is_some_and(|(ts, _)| ts == self.transform) {
                    return rect_contains(bounds.viewport, x, y);
                }
                bounds.scroll
            }
            SlopRead::CapturedEnv | SlopRead::Live => {
                let Some(scroll) = self.dynamic_slop_scroll_bounds(kernel, read) else {
                    return false;
                };
                scroll
            }
        };
        let Some(inv) = b
            .for_hit()
            .scroll_mapping()
            .and_then(crate::placement::inverse)
        else {
            return false;
        };
        let (sx, sy) = crate::placement::map(&inv, x, y);
        rect_contains(scroll, sx, sy)
    }

    /// `view` and its captured inline ancestors below the paragraph, innermost first.
    pub(crate) fn chain(&self, view: ViewId) -> impl Iterator<Item = ViewId> + '_ {
        let bound = self.captured.runs.len() + 1;
        std::iter::successors(Some(view), |&at| self.parent_of(at)).take(bound)
    }

    /// Whether `child` is a strict inline descendant of `ancestor` within this paragraph.
    pub(crate) fn is_strict_descendant(&self, child: ViewId, ancestor: ViewId) -> bool {
        let mut at = self.captured.runs.get(&child).and_then(|r| r.parent);
        let limit = self.captured.runs.len();
        for _ in 0..limit {
            let Some(parent) = at else {
                return false;
            };
            if parent == ancestor {
                return true;
            }
            at = self.captured.runs.get(&parent).and_then(|r| r.parent);
        }
        false
    }

    pub(crate) fn is_painted_eligible(&self, view: ViewId) -> bool {
        self.captured
            .runs
            .get(&view)
            .is_some_and(|run| run.painted_eligible)
    }

    pub(crate) fn is_eligible(
        &self,
        kernel: &Kernel,
        view: ViewId,
        live: bool,
        paints: &mut impl FnMut(ViewId) -> bool,
    ) -> bool {
        let Some(run) = self.captured.runs.get(&view) else {
            return false;
        };
        if !self.node_intact(kernel, view) {
            return false;
        }
        if !live {
            return run.painted_eligible;
        }
        kernel.node(view).is_some_and(|n| {
            n.computed_row(StyleId::PointerEvents, |s| s.pointer_events)
                != exact_kernel::PointerEvents::None
                && paints(view)
        })
    }

    fn line_placement(&self, line: usize) -> Option<((f32, f32), Option<Rect4>)> {
        let (index, &(_, rel)) = match self.placements.as_ref() {
            [only] if only.0.contains(&line) => (0, only),
            many => many
                .iter()
                .enumerate()
                .find(|(_, (lines, _))| lines.contains(&line))?,
        };
        let clip = self.fragment_clips.as_deref().map(|clips| clips[index]);
        Some((rel, clip))
    }

    fn place_rect(&self, line: usize, r: Rect4) -> Option<(Rect4, Option<Rect4>)> {
        let (rel, clip) = self.line_placement(line)?;
        Some((
            (
                r.0 + self.box_origin.0 + rel.0,
                r.1 + self.box_origin.1 + rel.1,
                r.2,
                r.3,
            ),
            clip,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn glyph_hits_subtree(
        &self,
        kernel: &Kernel,
        target: ViewId,
        target_eligible: bool,
        live: bool,
        sx: f32,
        sy: f32,
        mut allowed: impl FnMut(ViewId) -> bool,
    ) -> bool {
        let limit = self.captured.runs.len();
        for (i, (line, &baseline)) in self
            .captured
            .paragraph
            .layout_runs()
            .zip(self.captured.paragraph.baselines())
            .enumerate()
        {
            let Some((rel, frag_clip)) = self.line_placement(i) else {
                continue;
            };
            if frag_clip.is_some_and(|c| !rect_contains(c, sx, sy)) {
                continue;
            }
            let ox = self.box_origin.0 + rel.0;
            let oy = self.box_origin.1 + rel.1;
            for g in line.glyphs {
                if g.w <= 0.0 {
                    continue;
                }
                let gx = ox + g.x;
                let gy0 = oy + baseline - g.font_size * 1.05;
                let gy1 = oy + baseline + g.font_size * 0.35;
                if !(gx..gx + g.w).contains(&sx) || !(gy0..gy1).contains(&sy) {
                    continue;
                }
                let Some(&source) = self.captured.run_sources.get(g.run(line.run_base)) else {
                    continue;
                };
                if !self.node_intact(kernel, source) || !allowed(source) {
                    continue;
                }
                if source == target {
                    if target_eligible {
                        return true;
                    }
                    continue;
                }
                if !self.is_strict_descendant(source, target) {
                    continue;
                }
                if target_eligible {
                    return true;
                }
                let mut at = Some(source);
                for _ in 0..limit {
                    let Some(view) = at else { break };
                    if view == target {
                        break;
                    }
                    if allowed(view) && self.is_eligible(kernel, view, live, &mut |_| true) {
                        return true;
                    }
                    at = self.parent_of(view);
                }
            }
        }
        false
    }

    /// The run a point reaches: of the eligible run under it and the
    /// eligible runs whose hit slop covers it, the one in front. Runs stack
    /// as the web stacks them, where slop makes a run positioned (LLP 1061
    /// D8, LLP 1001): a run with slop, and what is inside it, lies in front
    /// of the runs without; among either, the later in tree order is in
    /// front, so a run is in front of its ancestors. `slop` is `None` where
    /// no slop reaches (a projected paragraph), and `outside` the
    /// paragraph's box only slop does. Eligibility, geometry and slop are
    /// the acknowledged picture's unless `live`; the caller validates the
    /// winner.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_at(
        &self,
        kernel: &Kernel,
        sx: f32,
        sy: f32,
        live: bool,
        slop: Option<SlopRead>,
        outside: bool,
        mut allowed: impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        let slopped = slop.and_then(|read| {
            let run = self.slop_run_at(kernel, sx, sy, live, read, &mut allowed)?;
            Some((run, read))
        });
        if outside && slopped.is_none() {
            return None;
        }
        let under = self.under_run_at(kernel, sx, sy, live, &mut allowed);
        match (under, slopped) {
            (Some(under), Some((run, read)))
                if !(self.slopped(kernel, under, read) && self.later(under, run)) =>
            {
                Some(run)
            }
            (under, slopped) => under.or(slopped.map(|(run, _)| run)),
        }
    }

    /// Whether run `view` or a run around it below the paragraph has slop.
    fn slopped(&self, kernel: &Kernel, view: ViewId, read: SlopRead) -> bool {
        self.chain(view).any(|at| {
            self.captured.runs.get(&at).is_some_and(|run| {
                let [t, r, b, l] = run.slop.read(kernel, at, run.key, read);
                t + r + b + l > 0.0
            })
        })
    }

    /// Whether run `a` comes after run `b` in tree order (document preorder).
    fn later(&self, a: ViewId, b: ViewId) -> bool {
        let runs = &self.captured.runs;
        runs.get(&a)
            .zip(runs.get(&b))
            .is_some_and(|(ra, rb)| ra.order > rb.order)
    }

    fn eligible(
        &self,
        kernel: &Kernel,
        view: ViewId,
        live: bool,
        allowed: &mut impl FnMut(ViewId) -> bool,
    ) -> bool {
        if live {
            allowed(view) && self.is_eligible(kernel, view, true, &mut |_| true)
        } else {
            self.is_painted_eligible(view)
        }
    }

    /// The eligible run under `(sx, sy)`: the nearest eligible run holding
    /// the first glyph in layout order whose band covers it, else the front
    /// eligible run whose per-line border box does.
    fn under_run_at(
        &self,
        kernel: &Kernel,
        sx: f32,
        sy: f32,
        live: bool,
        allowed: &mut impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        for (i, (line, &baseline)) in self
            .captured
            .paragraph
            .layout_runs()
            .zip(self.captured.paragraph.baselines())
            .enumerate()
        {
            let Some((rel, frag_clip)) = self.line_placement(i) else {
                continue;
            };
            if frag_clip.is_some_and(|c| !rect_contains(c, sx, sy)) {
                continue;
            }
            let ox = self.box_origin.0 + rel.0;
            let oy = self.box_origin.1 + rel.1;
            for g in line.glyphs {
                if g.w <= 0.0 {
                    continue;
                }
                let gx = ox + g.x;
                let gy0 = oy + baseline - g.font_size * 1.05;
                let gy1 = oy + baseline + g.font_size * 0.35;
                if !(gx..gx + g.w).contains(&sx) || !(gy0..gy1).contains(&sy) {
                    continue;
                }
                let Some(&source) = self.captured.run_sources.get(g.run(line.run_base)) else {
                    continue;
                };
                if live && (!self.node_intact(kernel, source) || !allowed(source)) {
                    continue;
                }
                if let Some(view) = self
                    .chain(source)
                    .find(|&view| self.eligible(kernel, view, live, allowed))
                {
                    return Some(view);
                }
            }
        }
        if !self.captured.needs_rect_exact {
            return None;
        }
        self.captured
            .hit_runs()
            .iter()
            .rev()
            .find(|run| {
                run.rects.iter().any(|&(line, r)| {
                    self.place_rect(line, r)
                        .and_then(|(rect, frag_clip)| clipped_for_slop(rect, frag_clip))
                        .is_some_and(|visible| rect_contains(visible, sx, sy))
                }) && self.eligible(kernel, run.view, live, allowed)
            })
            .map(|run| run.view)
    }

    /// The front eligible run whose per-line border box, clipped to its
    /// column and grown by its hit slop, covers `(sx, sy)`.
    pub(crate) fn slop_run_at(
        &self,
        kernel: &Kernel,
        sx: f32,
        sy: f32,
        live: bool,
        slop_read: SlopRead,
        allowed: &mut impl FnMut(ViewId) -> bool,
    ) -> Option<ViewId> {
        // A paragraph none of whose runs has slop builds no rectangles.
        let any = match slop_read {
            SlopRead::Captured => self.has_slop(),
            SlopRead::CapturedEnv | SlopRead::Live => {
                self.dynamic_max_slop(kernel, slop_read).is_some()
            }
        };
        if !any {
            return None;
        }
        let covers = |run: &HitRun| {
            let [t, r, b, l] = run.current_slop(kernel, slop_read);
            t + r + b + l > 0.0
                && run.rects.iter().any(|&(line, rect)| {
                    let Some(visible) = self
                        .place_rect(line, rect)
                        .and_then(|(rect, frag_clip)| clipped_for_slop(rect, frag_clip))
                    else {
                        return false;
                    };
                    let grown = (
                        visible.0 - l,
                        visible.1 - t,
                        visible.2 + l + r,
                        visible.3 + t + b,
                    );
                    if slop_read == SlopRead::Captured {
                        debug_assert!(self.slop_bounds.is_some_and(|bounds| {
                            let c = self
                                .overflow_clip
                                .as_ref()
                                .map_or(grown, |o| super::intersect(grown, o.rect));
                            c.2 <= 0.0
                                || c.3 <= 0.0
                                || (c.0 >= bounds.scroll.0 - 0.5
                                    && c.1 >= bounds.scroll.1 - 0.5
                                    && c.0 + c.2 <= bounds.scroll.0 + bounds.scroll.2 + 0.5
                                    && c.1 + c.3 <= bounds.scroll.1 + bounds.scroll.3 + 0.5)
                        }));
                    }
                    grown.2 > 0.0 && grown.3 > 0.0 && rect_contains(grown, sx, sy)
                })
        };
        self.captured
            .hit_runs()
            .iter()
            .rev()
            .find(|run| covers(run) && self.eligible(kernel, run.view, live, allowed))
            .map(|run| run.view)
    }

    /// Whether `(sx, sy)` remains inside `target`'s glyph band, column-clipped per-line
    /// inline border boxes (including eligible descendants), or own / descendant hit slop
    /// when `allow_slop`, for press feedback tracking and release.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn contains_feedback(
        &self,
        kernel: &Kernel,
        target: ViewId,
        sx: f32,
        sy: f32,
        allow_slop: bool,
        live: bool,
        slop_read: SlopRead,
        mut allowed: impl FnMut(ViewId) -> bool,
    ) -> bool {
        if !self.node_intact(kernel, target) {
            return false;
        }
        let target_eligible = self.is_eligible(kernel, target, live, &mut |v| allowed(v));
        if self.glyph_hits_subtree(kernel, target, target_eligible, live, sx, sy, &mut allowed) {
            return true;
        }
        for run in self.captured.hit_runs() {
            let is_self = run.view == target;
            if !is_self && !self.is_strict_descendant(run.view, target) {
                continue;
            }
            if is_self && !target_eligible {
                continue;
            }
            if !is_self
                && !(allowed(run.view) && self.is_eligible(kernel, run.view, live, &mut |_| true))
            {
                continue;
            }
            let [t, sr, bt, l] = if allow_slop {
                run.current_slop(kernel, slop_read)
            } else {
                [0.0; 4]
            };
            let has_slop = t + sr + bt + l > 0.0;
            let hit = run.rects.iter().any(|&(line, r)| {
                self.place_rect(line, r)
                    .and_then(|(rect, frag_clip)| clipped_for_slop(rect, frag_clip))
                    .is_some_and(|visible| {
                        if rect_contains(visible, sx, sy) {
                            return true;
                        }
                        if has_slop {
                            let grown = (
                                visible.0 - l,
                                visible.1 - t,
                                visible.2 + l + sr,
                                visible.3 + t + bt,
                            );
                            grown.2 > 0.0 && grown.3 > 0.0 && rect_contains(grown, sx, sy)
                        } else {
                            false
                        }
                    })
            });
            if hit {
                return true;
            }
        }
        false
    }

    #[cfg(test)]
    pub(crate) fn hit_runs_built(&self) -> bool {
        self.captured.hit_runs.get().is_some()
    }

    /// Whether `owner`'s text metrics, border-box size, content placement,
    /// multi-column fragments, flow exclusions, and `view`'s inline box reach
    /// match the layout these fragments were captured from.
    pub(crate) fn matches_layout(
        &self,
        kernel: &Kernel,
        owner: &NodeRef<'_>,
        view: ViewId,
    ) -> bool {
        let c = &self.captured;
        let frags = kernel.fragments(owner.key).unwrap_or(&[]);
        c.layout == BoxBits::of(kernel, owner)
            && frags.len() == c.fragments.len()
            && frags
                .iter()
                .zip(&c.fragments)
                .all(|(a, b)| frag_bits(a) == *b)
            && owner.flow_shapes() == c.flow_shapes.as_slice()
            && c.runs
                .get(&view)
                .zip(kernel.node(view))
                .is_some_and(|(run, node)| run.reach_key == run_reach_key(&node))
            && c.stamp
                .as_ref()
                .zip(owner.paragraph_stamp().as_ref())
                .is_some_and(|(a, b)| a.same_metrics(b))
    }

    pub(crate) fn views(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.captured.runs.keys().copied()
    }

    pub(super) fn translated(&self, dx: f32, dy: f32) -> Rc<Self> {
        Rc::new(Self {
            transform: self.transform.post_translate(dx, dy),
            slop_bounds: self.slop_bounds.map(|s| SlopBounds {
                scroll: s.scroll,
                viewport: (
                    s.viewport.0 + dx,
                    s.viewport.1 + dy,
                    s.viewport.2,
                    s.viewport.3,
                ),
            }),
            ..self.clone()
        })
    }

    /// `view`'s box in the paragraph's scroll coordinates, before its affine
    /// or projective mapping: the union of its non-empty line fragments, or
    /// with none its last fragment, as Chromium unites an inline's fragments
    /// for its anchor box (a run of preserved line breaks is its last line's).
    pub(crate) fn local_frame(&self, view: ViewId) -> Option<Rect4> {
        let mut last = None;
        let mut bound: Option<Rect4> = None;
        for (r, _) in self.local_fragments(view) {
            last = Some(r);
            if r.2 <= 0. || r.3 <= 0. {
                continue;
            }
            bound = Some(match bound {
                None => r,
                Some(a) => {
                    let (x, y) = (a.0.min(r.0), a.1.min(r.1));
                    (
                        x,
                        y,
                        (a.0 + a.2).max(r.0 + r.2) - x,
                        (a.1 + a.3).max(r.1 + r.3) - y,
                    )
                }
            });
        }
        bound.or(last)
    }

    pub(crate) fn local_baseline(&self, view: ViewId) -> Option<(f32, f32)> {
        let run = self.captured.runs.get(&view)?;
        let p = &self.captured.paragraph;
        let (line, rect) = p
            .inline_rects(run.runs.clone(), run.metrics, &run.reach)
            .into_iter()
            .find(|(_, rect)| rect.2 > 0.)?;
        let (_, rel) = self
            .placements
            .iter()
            .find(|(lines, _)| lines.contains(&line))?;
        Some((
            self.box_origin.0 + rel.0 + rect.0,
            self.box_origin.1 + rel.1 + p.baselines()[line],
        ))
    }

    /// Each placed line fragment of `view` in the paragraph's border-box coordinates,
    /// kept paragraph-relative without adding `box_origin` so large scroll positions
    /// never lose `f32` precision before mapping in `f64`.
    pub(crate) fn border_box_fragments(&self, view: ViewId) -> Vec<[f64; 4]> {
        let Some(run) = self.captured.runs.get(&view) else {
            return Vec::new();
        };
        let p = &self.captured.paragraph;
        p.inline_rects(run.runs.clone(), run.metrics, &run.reach)
            .into_iter()
            .filter_map(|(line, rect)| {
                let (_, rel) = self
                    .placements
                    .iter()
                    .find(|(lines, _)| lines.contains(&line))?;
                Some([
                    f64::from(rect.0) + f64::from(rel.0),
                    f64::from(rect.1) + f64::from(rel.1),
                    f64::from(rect.2),
                    f64::from(rect.3),
                ])
            })
            .collect()
    }

    /// Each placed line fragment of `view` in the paragraph's scroll coordinates,
    /// paired with its placed line baseline.
    pub(crate) fn local_fragments(&self, view: ViewId) -> Vec<(Rect4, f32)> {
        let Some(run) = self.captured.runs.get(&view) else {
            return Vec::new();
        };
        let p = &self.captured.paragraph;
        let baselines = p.baselines();
        p.inline_rects(run.runs.clone(), run.metrics, &run.reach)
            .into_iter()
            .filter_map(|(line, rect)| {
                let (_, rel) = self
                    .placements
                    .iter()
                    .find(|(lines, _)| lines.contains(&line))?;
                let (left, top) = (self.box_origin.0 + rel.0, self.box_origin.1 + rel.1);
                Some((
                    (rect.0 + left, rect.1 + top, rect.2, rect.3),
                    top + baselines[line],
                ))
            })
            .collect()
    }
}
