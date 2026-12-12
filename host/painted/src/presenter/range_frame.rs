//! Inline `frame`, textarea `rangeFrame`, and painted-host `scrollMetrics`
//! (@ref LLP 1051.000 D1).
//! Scroll reads use the acknowledged range. Resize actions read their triggering layout.
use super::*;
use crate::paint::{
    effective_overflow, field::PaintedField, inline_frame::PaintedInline, Presented, ScrollBounds,
};
use exact_kernel::{Kernel, NodeKey, NodeRef, NodeType, Overflow, PropId};
use exact_runner::geometry::{GeometryAnswer, InlineAnswer, InlineGeometry};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

/// Sparse presenter state needed to resolve `scrollMetrics(view)` on demand
/// without scanning all named nodes on scroll.
#[derive(Debug)]
struct ScrollState {
    viewport_width: f32,
    presented_gen: u64,
    safe_area_gen: u64,
    collections_epoch: Option<u64>,
    composition: Option<(NodeKey, String)>,
    hosted_composing: BTreeSet<ViewId>,
    hosted_generations: HashMap<ViewId, u32>,
    chosen: BTreeMap<ViewId, (String, String)>,
    zoom: BTreeMap<ViewId, f32>,
    collections: HashMap<ViewId, (NodeKey, exact_runner::ListAxis, f64, Option<ViewId>)>,
    scroll_claims: HashMap<NodeKey, crate::safe_area::ScrollClaim>,
    presented: BTreeMap<ViewId, Presented>,
    presented_transforms: BTreeMap<ViewId, Option<exact_kernel::svg::transform::BoxTransform>>,
    transformed_presented: BTreeSet<ViewId>,
    region: Option<RegionScroll>,
    display_attached: bool,
    witness: Option<Rc<super::display_frame::Witness>>,
    #[cfg(windows)]
    windows_ink: bool,
}

#[derive(Debug)]
struct RegionScroll {
    content: NodeKey,
    skipped: NodeKey,
    bounds: Option<Rc<BTreeMap<NodeKey, ScrollBounds>>>,
}

#[derive(Debug)]
struct PublishedField {
    key: NodeKey,
    field: Rc<PaintedField>,
    projected: bool,
}

impl Default for ScrollState {
    fn default() -> Self {
        Self {
            viewport_width: 0.,
            presented_gen: u64::MAX,
            safe_area_gen: u64::MAX,
            collections_epoch: None,
            composition: None,
            hosted_composing: BTreeSet::new(),
            hosted_generations: HashMap::new(),
            chosen: BTreeMap::new(),
            zoom: BTreeMap::new(),
            collections: HashMap::new(),
            scroll_claims: HashMap::new(),
            presented: BTreeMap::new(),
            presented_transforms: BTreeMap::new(),
            transformed_presented: BTreeSet::new(),
            region: None,
            display_attached: false,
            witness: None,
            #[cfg(windows)]
            windows_ink: false,
        }
    }
}

/// The current runner reads only its acknowledged picture. `session` counts
/// runners, which can reuse view ids; `shown` identifies the picture's runner.
#[derive(Debug, Default)]
pub(crate) struct Painted {
    text: RefCell<std::rc::Weak<RefCell<TextEngine>>>,
    fields: RefCell<HashMap<ViewId, PublishedField>>,
    hosted: RefCell<HashMap<ViewId, (NodeKey, bool)>>,
    inline: RefCell<HashMap<ViewId, Rc<PaintedInline>>>,
    scroll: RefCell<ScrollState>,
    live_scroll_layout: Cell<bool>,
    session: Cell<u64>,
    pub(crate) shown: Cell<u64>,
}

impl Painted {
    fn published_field_with_key(&self, view: ViewId) -> Option<(NodeKey, Rc<PaintedField>, bool)> {
        self.fields
            .borrow()
            .get(&view)
            .map(|published| (published.key, published.field.clone(), published.projected))
    }

    pub(super) fn published_field(&self, view: ViewId) -> Option<(Rc<PaintedField>, bool)> {
        self.fields
            .borrow()
            .get(&view)
            .map(|published| (published.field.clone(), published.projected))
    }

    /// The runner painting now.
    pub(crate) fn session(&self) -> u64 {
        self.session.get()
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(super) fn capture_hosted_textarea(
        &self,
        kernel: &Kernel,
        node: &NodeRef<'_>,
    ) -> Option<ScrollBounds> {
        if node.props.str(PropId::SemanticTag) != Some("textarea") {
            return None;
        }
        let state = self.scroll.borrow();
        let text = self.text.borrow().upgrade()?;
        hosted_textarea_bounds(kernel, node, &text, active_field_value(&state, node))
    }

    fn field_metrics(
        &self,
        kernel: &Kernel,
        node: &NodeRef<'_>,
        state: &ScrollState,
        offset: (f64, f64),
    ) -> Option<[f64; 6]> {
        let fields = self.fields.borrow();
        let previous = fields
            .get(&node.id)
            .filter(|published| published.key == node.key)
            .map(|published| published.field.as_ref());
        if state.display_attached && !self.live_scroll_layout.get() {
            let witness = state.witness.as_ref()?;
            if let Some(bounds) = witness.hosted_textarea_bounds(kernel, node.id) {
                return Some(bounds.metrics(offset));
            }
            let field = previous?;
            #[cfg(windows)]
            if field.windows_hosted {
                return None;
            }
            let bounds = witness.scroll_bounds(kernel, node.id)?;
            return Some(field_metrics(bounds, offset, field.scrolls_from_right()));
        }

        let active = active_field_value(state, node);
        let text = self.text.borrow().upgrade()?;
        if crate::fields::hosts(node) {
            // Android's EditText does not supply single-line scroll offsets yet.
            if node.props.str(PropId::SemanticTag) != Some("textarea") {
                return None;
            }
            return Some(hosted_textarea_bounds(kernel, node, &text, active)?.metrics(offset));
        }
        #[cfg(windows)]
        if PaintedField::windows_single_line_hosted(
            previous,
            &text.borrow(),
            node,
            state.windows_ink,
        ) {
            return None;
        }
        let (max, from_right) =
            PaintedField::field_scroll_size(previous, &mut text.borrow_mut(), kernel, node, active);
        Some(field_metrics(
            ScrollBounds::field(kernel, node, max),
            offset,
            from_right,
        ))
    }
}

fn active_field_value<'a>(state: &'a ScrollState, node: &NodeRef<'_>) -> Option<&'a str> {
    state
        .composition
        .as_ref()
        .filter(|(key, _)| *key == node.key)
        .map(|(_, value)| value.as_str())
        .or_else(|| crate::paint::control::choice(node, state.chosen.get(&node.id)))
}

fn field_metrics(mut bounds: ScrollBounds, (x, y): (f64, f64), from_right: bool) -> [f64; 6] {
    if from_right {
        bounds.min.0 = -std::mem::take(&mut bounds.max.0);
    }
    bounds.metrics((if from_right { -x } else { x }, y))
}

fn hosted_textarea_bounds(
    kernel: &Kernel,
    node: &NodeRef<'_>,
    text: &RefCell<TextEngine>,
    active: Option<&str>,
) -> Option<ScrollBounds> {
    debug_assert_eq!(node.props.str(PropId::SemanticTag), Some("textarea"));
    let shell = crate::fields::hosting()?;
    let (width, height) = PaintedField::editor_size(kernel, node);
    let style = node.text_style();
    let face = crate::fields::face(&mut text.borrow_mut(), &style, true, shell.scale);
    let value = active
        .map(std::borrow::Cow::Borrowed)
        .unwrap_or_else(|| exact_kernel::control::bound_field_value(node.props));
    let shown = if value.is_empty() {
        node.props.str(PropId::Placeholder).unwrap_or("")
    } else {
        value.as_ref()
    };
    let [w, h, _] = shell
        .metrics
        .measure(&face, shown, Some(width * shell.scale));
    Some(ScrollBounds::field(
        kernel,
        node,
        (w / shell.scale - width, h / shell.scale - height),
    ))
}

impl std::fmt::Debug for PaintedField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PaintedField")
    }
}

/// Whether `node` establishes a CSS scrollport on painted hosts (CSS Overflow 3 §3).
/// Excludes replaced elements, SVG, inline boxes, non-scrolling controls (including
/// pop-up `select`), `hr`, `option`, and boxes laid out in a table formatting context.
pub(super) fn is_scrollport(kernel: &Kernel, node: &NodeRef<'_>) -> bool {
    if node.is_inline_run() {
        return false;
    }
    match node.node_type {
        NodeType::TextInput => true,
        NodeType::View
        | NodeType::ScrollView
        | NodeType::List
        | NodeType::Text
        | NodeType::Pressable => {
            let scrolls =
                |axis| matches!(axis, Overflow::Auto | Overflow::Scroll | Overflow::Hidden);
            let (x, y) = effective_overflow(node);
            (scrolls(x) || scrolls(y))
                && !matches!(node.props.str(PropId::SemanticTag), Some("hr" | "option"))
                && !kernel.is_table_box(node.id)
        }
        NodeType::Image
        | NodeType::Video
        | NodeType::Canvas
        | NodeType::WebView
        | NodeType::NativeView
        | NodeType::Control
        | NodeType::Head
        | NodeType::Svg => false,
        other => {
            debug_assert!(other.is_svg_element(), "unclassified node type: {other:?}");
            false
        }
    }
}

fn in_subtree(kernel: &Kernel, view: ViewId, ancestor: NodeKey) -> bool {
    let mut at = kernel.node(view);
    while let Some(node) = at {
        if node.key == ancestor {
            return true;
        }
        at = node.parent.and_then(|id| kernel.node(id));
    }
    false
}

impl InlineGeometry for Painted {
    fn scroll_metrics(
        &self,
        kernel: &Kernel,
        view: ViewId,
        (x, y): (f64, f64),
    ) -> Option<[f64; 6]> {
        let node = kernel.node(view)?;
        let state = self.scroll.borrow();
        if !crate::paint::paints_with(
            kernel,
            &|id| {
                state
                    .presented
                    .get(&id)
                    .copied()
                    .unwrap_or(Presented::IDENTITY)
            },
            view,
            None,
        ) {
            return None;
        }
        if state
            .region
            .as_ref()
            .is_some_and(|region| in_subtree(kernel, view, region.skipped))
        {
            return None;
        }
        let acknowledged = state.display_attached && !self.live_scroll_layout.get();
        if !acknowledged && !is_scrollport(kernel, &node) {
            return None;
        }
        if node.node_type == NodeType::TextInput {
            return self.field_metrics(kernel, &node, &state, (x, y));
        }

        let claim = state.scroll_claims.get(&node.key).copied();
        // `Scrolled` holds the displaced offset for `frame()`; `scrollMetrics` reports CSS offset.
        let offset = claim.map_or((x, y), |c| {
            (
                x - f64::from(c.reach[3]) + f64::from(c.insets[3]),
                y - f64::from(c.reach[0]) + f64::from(c.insets[0]),
            )
        });
        if acknowledged {
            return state
                .witness
                .as_ref()?
                .metrics_bounds(kernel, view)
                .map(|bounds| bounds.metrics(offset));
        }
        if let Some(region) = &state.region {
            if in_subtree(kernel, view, region.content) {
                let bounds = region.bounds.as_ref()?.get(&node.key)?;
                return Some(bounds.metrics(offset));
            }
        }
        Some(resolve_scroll_bounds(kernel, &node, &state, claim).metrics(offset))
    }

    fn answer(&self, kernel: &Kernel, owner: NodeKey, view: ViewId) -> InlineAnswer {
        let inline = self.inline.borrow();
        let Some(paragraph) = inline.get(&view) else {
            return InlineAnswer::Unavailable;
        };
        if paragraph.owner() != owner || kernel.arena().key_of(view) != paragraph.run_key(view) {
            return InlineAnswer::Unavailable;
        }
        let Some(node) = kernel.node_by_key(owner) else {
            return InlineAnswer::Unavailable;
        };
        let rects = paragraph.border_box_fragments(view);
        if rects.is_empty() {
            return InlineAnswer::Unavailable;
        }
        InlineAnswer::Paragraph {
            rects,
            provisional: !paragraph.matches_layout(kernel, &node, view),
        }
    }

    fn range_frame(&self, view: ViewId, start: u32, end: u32) -> GeometryAnswer {
        let state = self.scroll.borrow();
        if let Some((key, field, projected)) = self.published_field_with_key(view) {
            if projected
                || state
                    .composition
                    .as_ref()
                    .is_some_and(|(composing_key, _)| *composing_key == key)
            {
                return GeometryAnswer::UNAVAILABLE;
            }
            let Some((x, y, width, height)) = field.range_frame(start, end) else {
                return GeometryAnswer::UNAVAILABLE;
            };
            return GeometryAnswer {
                x: f64::from(x),
                y: f64::from(y),
                width: f64::from(width),
                height: f64::from(height),
                provisional: false,
                unavailable: false,
            };
        }
        let Some(shell) = crate::fields::hosting() else {
            return GeometryAnswer::UNAVAILABLE;
        };
        if shell.scale <= 0.0 || !shell.scale.is_finite() || state.hosted_composing.contains(&view)
        {
            return GeometryAnswer::UNAVAILABLE;
        }
        let Some((_, untransformed)) = self.hosted.borrow().get(&view).copied() else {
            return GeometryAnswer::UNAVAILABLE;
        };
        if !untransformed {
            return GeometryAnswer::UNAVAILABLE;
        }
        let Some(&generation) = state.hosted_generations.get(&view) else {
            return GeometryAnswer::UNAVAILABLE;
        };
        drop(state);
        let Some([x, y, width, height]) = shell.metrics.range_frame(view, generation, start, end)
        else {
            return GeometryAnswer::UNAVAILABLE;
        };
        let scale = f64::from(shell.scale);
        GeometryAnswer {
            x: f64::from(x) / scale,
            y: f64::from(y) / scale,
            width: f64::from(width) / scale,
            height: f64::from(height) / scale,
            provisional: false,
            unavailable: false,
        }
    }
}

fn resolve_scroll_bounds(
    kernel: &Kernel,
    node: &NodeRef<'_>,
    state: &ScrollState,
    claim: Option<crate::safe_area::ScrollClaim>,
) -> ScrollBounds {
    if let Some(mut bounds) = crate::paint::zoom::bounds(kernel, node, &state.zoom) {
        if let Some(c) = claim {
            let (dx, dy) = c.range_change();
            bounds.max = ((bounds.max.0 + dx).max(0.), (bounds.max.1 + dy).max(0.));
        }
        return bounds;
    }
    let collection_max = state
        .collections
        .get(&node.id)
        .filter(|&&(key, _, _, _)| key == node.key)
        .and_then(|&(_, axis, total_extent, first_row)| {
            collection::logical_max(
                kernel,
                node,
                axis,
                total_extent,
                first_row,
                f64::from(state.viewport_width),
                claim,
            )
        });
    let presented = |id: ViewId| -> Presented {
        let Some(n) = kernel.node(id) else {
            return Presented::IDENTITY;
        };
        let mut shown = match state.presented.get(&id).copied() {
            Some(cached) => cached,
            None => Presented::from_node(&n),
        };
        shown.transform = if n.node_type.is_svg_element() {
            None
        } else if let Some(&override_tf) = state.presented_transforms.get(&id) {
            override_tf
        } else {
            Presented::box_transform(n.node_type, n.style)
        };
        shown.scroll = state.scroll_claims.get(&n.key).copied();
        shown
    };
    ScrollBounds::capture_with(
        node,
        kernel,
        collection_max,
        &presented,
        &state.transformed_presented,
    )
}

#[cfg(test)]
thread_local! { static PUBLICATION_BOX_VISITS: Cell<usize> = const { Cell::new(0) }; }

impl<D: DataSource> Presenter<D> {
    /// A new runner starts without the previous session’s published frames.
    pub(crate) fn read_ranges(&mut self) {
        let ranges = &self.ranges;
        ranges.session.set(ranges.session.get() + 1);
        ranges.fields.borrow_mut().clear();
        ranges.hosted.borrow_mut().clear();
        ranges.inline.borrow_mut().clear();
        *ranges.scroll.borrow_mut() = ScrollState::default();
        *ranges.text.borrow_mut() = Rc::downgrade(&self.text);
        self.sync_scroll_state();
        self.host
            .runner_mut()
            .set_inline_geometry(Some(ranges.clone()));
    }

    /// Synchronize only active field drafts (IME composition + uncontrolled edits)
    /// into the geometry reader before dispatching field events.
    pub(crate) fn sync_field_drafts(&self) {
        let mut state = self.ranges.scroll.borrow_mut();
        self.sync_field_drafts_into(&mut state);
    }

    fn sync_field_drafts_into(&self, state: &mut ScrollState) {
        match (self.ime_paint(), &mut state.composition) {
            (Some(c), Some((key, value))) if *key == c.key && *value == c.value => {}
            (Some(c), slot) => *slot = Some((c.key, c.value.clone())),
            (None, slot) if slot.is_some() => *slot = None,
            (None, _) => {}
        }
        if state.chosen != self.chosen {
            state.chosen.clone_from(&self.chosen);
        }
        state.hosted_composing.clear();
        state.hosted_composing.extend(self.hosted.composing_ids());
        state.hosted_generations.clear();
        state
            .hosted_generations
            .extend(self.hosted.known_generations());
    }

    /// Synchronize mounted virtualized list extents after collection refinement.
    pub(crate) fn sync_collections(&self) {
        let mut state = self.ranges.scroll.borrow_mut();
        self.sync_collections_into(&mut state);
    }

    fn sync_collections_into(&self, state: &mut ScrollState) {
        let kernel = self.host.kernel();
        state.collections_epoch = Some(kernel.epoch());
        state.collections.clear();
        for snapshot in self.host.collections_shallow() {
            if let Some(node) = kernel.node(snapshot.view) {
                state.collections.insert(
                    snapshot.view,
                    (
                        node.key,
                        snapshot.axis,
                        snapshot.total_extent,
                        snapshot.rows.first().map(|r| r.view),
                    ),
                );
            }
        }
    }

    /// Keep the geometry reader's sparse state in step with presenter motion,
    /// safe-area claims, zoom, field drafts, content regions and list extents.
    pub(crate) fn sync_scroll_state(&self) {
        let mut state = self.ranges.scroll.borrow_mut();
        state.viewport_width = self.viewport.0;
        #[cfg(windows)]
        {
            state.windows_ink = self.brush.backend() == "ink";
        }
        let presented_gen = self.host.presented_generation;
        if state.presented_gen != presented_gen {
            state.presented_gen = presented_gen;
            state.presented.clone_from(self.host.presented_map());
            state
                .transformed_presented
                .clone_from(self.host.transformed_presented());
            state.presented_transforms.clear();
            let kernel = self.host.kernel();
            for &id in self.host.transformed_presented() {
                if let Some(n) = kernel.node(id) {
                    if !n.node_type.is_svg_element()
                        && self
                            .host
                            .engine()
                            .presented_transform(exact_kernel::motion::motion_node(n.key))
                            .is_some()
                    {
                        state
                            .presented_transforms
                            .insert(id, self.host.presented_box_transform(&n));
                    }
                }
            }
        }
        let safe_area_gen = self.host.safe_area.generation();
        if state.safe_area_gen != safe_area_gen {
            state.safe_area_gen = safe_area_gen;
            state.scroll_claims.clear();
            state
                .scroll_claims
                .extend(self.host.safe_area.scroll_claims());
        }
        if state.zoom != self.brush.zoom {
            state.zoom.clone_from(&self.brush.zoom);
        }
        self.sync_field_drafts_into(&mut state);
        if state.collections_epoch != Some(self.host.kernel().epoch()) {
            self.sync_collections_into(&mut state);
        }
        state.display_attached = self.display.attached();
        state.witness = self.display.witness().cloned();
        state.region = self.host.content_region().map(|region| {
            let binding = region.binding();
            let bounds = self.brush.region_scroll_map(region).cloned();
            RegionScroll {
                content: binding.content,
                skipped: if bounds.is_some() {
                    binding.pending
                } else {
                    binding.content
                },
                bounds,
            }
        });
    }

    pub(super) fn use_live_scroll_layout(&self, use_live: bool) {
        assert_ne!(self.ranges.live_scroll_layout.replace(use_live), use_live);
    }

    /// The text beside the boxes now shown, when they are this
    /// runner's: a hosted field (the shell's own) is never painted here.
    pub(crate) fn publish_ranges(&self) {
        self.sync_scroll_state();
        let mut fields = self.ranges.fields.borrow_mut();
        fields.clear();
        let mut hosted = self.ranges.hosted.borrow_mut();
        hosted.clear();
        let mut inline = self.ranges.inline.borrow_mut();
        inline.clear();
        if self.ranges.shown.get() != self.ranges.session.get() {
            return;
        }
        // Text with no box beside it is not read: a failed paint can drop
        // the boxes, leaving its placement unknown. Retained content-region
        // replay omits a text's hit box while replacement text is pending, so
        // inline runs read directly from `inline_text` (cleared on scale mismatch).
        if self.brush.inline_text.is_empty()
            && self.brush.field_text.is_empty()
            && self.brush.field_content.is_empty()
        {
            return;
        }
        for paragraph in self.brush.inline_text.values() {
            inline.extend(paragraph.views().map(|view| (view, paragraph.clone())));
        }
        if !self.brush.field_text.is_empty() || !self.brush.field_content.is_empty() {
            for b in &self.boxes {
                #[cfg(test)]
                PUBLICATION_BOX_VISITS.set(PUBLICATION_BOX_VISITS.get() + 1);
                if let Some(field) = self.brush.field_text.get(&b.id) {
                    if let Some(key) = self.host.kernel().arena().key_of(b.id) {
                        fields.entry(b.id).or_insert_with(|| PublishedField {
                            key,
                            field: field.clone(),
                            projected: b.projected(),
                        });
                    }
                } else if self.brush.field_content.contains_key(&b.id) {
                    if let Some(key) = self.host.kernel().arena().key_of(b.id) {
                        hosted.entry(b.id).or_insert((key, b.unscaled_flat()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "range_frame_tests.rs"]
mod range_frame_tests;

#[cfg(test)]
#[path = "inline_frame_tests.rs"]
mod inline_frame_tests;

#[cfg(test)]
#[path = "inline_frame_diff_tests.rs"]
mod inline_frame_diff_tests;

#[cfg(test)]
#[path = "scroll_metrics_tests.rs"]
mod scroll_metrics_tests;
