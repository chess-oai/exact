//! The font rows that move glyphs (LLP 1019 §13 D10): `font-weight`,
//! `font-stretch` and `font-variation-settings` change advances, so no
//! compositor can play them. A `transition` or `@keyframes` that moves one
//! plays in a motion engine of the runner's own; each frame writes the
//! presented value as a presentation-only commit, and layout follows it as
//! it follows any commit. The web links none of this: the browser plays the
//! CSS the rows emit.
//!
//! A change is CSS Transitions §3's. The before-change value is the
//! computed one presented before the commit; the after-change value leaves
//! transitions out (a moving row's target); and a node whose own
//! `transition` covers a row it inherits starts one when an ancestor's
//! value changes. While such a node's row moves the runner writes it, and
//! at rest it clears the write, so the node inherits again.
//!
//! `font-variation-settings` moves axis by axis: the engine keys each axis
//! as a node of its own, its tag above the view's id. Two values that name
//! the same axes interpolate each; two that name different ones change at
//! once, CSS's discrete step for a transition (CSS Fonts 4 §7.2).
use super::*;
use exact_kernel::style::FontVariations;
use exact_kernel::{Op, StyleId, StyleMask, StyleProps};
use exact_motion::{Change, Engine, Property, Transitions, Value};
use std::collections::{BTreeMap, BTreeSet};

mod present;

/// How a runner makes its font-axis engine, when linked.
pub type TextAxesLink = Option<fn() -> Engine>;

/// One font row the runner moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Row {
    Weight,
    Stretch,
    Axes,
}

const ROWS: [Row; 3] = [Row::Weight, Row::Stretch, Row::Axes];

impl Row {
    fn id(self) -> StyleId {
        match self {
            Row::Weight => StyleId::FontWeight,
            Row::Stretch => StyleId::FontStretch,
            Row::Axes => StyleId::FontVariationSettings,
        }
    }

    fn property(self) -> Property {
        match self {
            Row::Weight => Property::FontWeight,
            Row::Stretch => Property::FontStretch,
            Row::Axes => Property::FontVariationSettings,
        }
    }

    fn of(property: Property) -> Option<Row> {
        ROWS.into_iter().find(|r| r.property() == property)
    }
}

/// A row's value.
#[derive(Debug, Clone, PartialEq)]
enum Shown {
    Number(f64),
    Axes(FontVariations),
}

fn read(style: &StyleProps, row: Row) -> Shown {
    match row {
        Row::Weight => Shown::Number(f64::from(style.font_weight)),
        Row::Stretch => Shown::Number(f64::from(style.font_stretch)),
        Row::Axes => Shown::Axes(style.font_variation_settings),
    }
}

fn write(patch: &mut StyleProps, row: Row, value: &Shown) {
    match (row, value) {
        // A weight is a whole number on the wire: the steps are 1 of 1000.
        (Row::Weight, Shown::Number(n)) => patch.font_weight = n.round().clamp(1.0, 1000.0) as u16,
        (Row::Stretch, Shown::Number(n)) => patch.font_stretch = *n as f32,
        (Row::Axes, Shown::Axes(axes)) => patch.font_variation_settings = *axes,
        _ => return,
    }
    patch.mask.set(row.id());
}

/// The engine's key for a view's own rows.
fn key(view: ViewId) -> u64 {
    u64::from(view)
}

/// The engine's key for one variation axis of a view.
fn axis_key(view: ViewId, tag: u32) -> u64 {
    (u64::from(tag) << 32) | u64::from(view)
}

/// The axes as engine values.
fn axis_values(axes: &FontVariations) -> impl Iterator<Item = (u32, Value)> + '_ {
    axes.axes()
        .iter()
        .map(|(tag, v)| (*tag, Value::axis(*tag, f64::from(*v))))
}

fn sorted_tags(axes: &FontVariations) -> Vec<u32> {
    let mut tags: Vec<u32> = axes.axes().iter().map(|(t, _)| *t).collect();
    tags.sort_unstable();
    tags
}

/// A row the runner presents: where it moves to, and whether the node only
/// inherits it (then the runner's write is cleared at rest).
#[derive(Debug)]
struct Moving {
    target: Shown,
    inherited: bool,
}

/// The font-axis engine, made at the first change a transition or an
/// animation moves, and what the runner presents through it.
#[derive(Default)]
pub(super) struct Axes {
    engine: Option<Box<Engine>>,
    moving: BTreeMap<(ViewId, Row), Moving>,
    /// Nodes whose own `transition` or `animation` row names a font row.
    watched: BTreeSet<ViewId>,
    /// Per node, the axes its `font-variation-settings` keyframes name.
    keyframed: BTreeMap<ViewId, Vec<u32>>,
}

impl Axes {
    /// Whether a font axis is moving.
    pub(super) fn running(&self) -> bool {
        self.engine.as_ref().is_some_and(|e| !e.quiescent())
    }

    /// When the last one ends, milliseconds.
    pub(super) fn settle_ms(&self) -> Option<f64> {
        self.engine.as_ref()?.settle_time().map(|s| s * 1000.0)
    }
}

/// What a commit's ops change, read before they apply.
struct AxesBefore {
    /// Each row that may move, and the value presented before the commit.
    rows: Vec<(ViewId, Row, Shown)>,
    /// The rows the ops set on the node itself.
    own: BTreeSet<(ViewId, Row)>,
    /// Views whose transition declaration changes, even without a font edit.
    declarations: BTreeSet<ViewId>,
    /// The views the ops destroy, subtrees included.
    destroyed: Vec<ViewId>,
}

impl AxesBefore {
    /// One commit applied in phases (`scrollIntoView`'s), prepared phase by
    /// phase: `later`, read before its phase, joins what the earlier phases
    /// read. A row keeps the value presented before the first phase that
    /// changes it, and a node an earlier phase created (`created`) had none,
    /// as `prepare_text_axes_linked` skips a node the commit creates.
    fn join(first: Option<Self>, later: Option<Self>, created: &BTreeSet<ViewId>) -> Option<Self> {
        let Some(later) = later else { return first };
        let mut first = first.unwrap_or(AxesBefore {
            rows: Vec::new(),
            own: BTreeSet::new(),
            declarations: BTreeSet::new(),
            destroyed: Vec::new(),
        });
        let seen: BTreeSet<_> = first.rows.iter().map(|(v, r, _)| (*v, *r)).collect();
        first.rows.extend(
            (later.rows.into_iter())
                .filter(|(v, r, _)| !created.contains(v) && !seen.contains(&(*v, *r))),
        );
        first.own.extend(later.own);
        first.declarations.extend(later.declarations);
        first.destroyed.extend(later.destroyed);
        Some(first)
    }
}

impl<D: DataSource> Runner<D> {
    /// Before `ops` apply: font edits with their presented values, inherited
    /// changes on watched nodes, and transition declarations. Nothing changes
    /// here, so a refused commit has nothing to undo.
    fn prepare_text_axes_linked(&self, ops: &[Op]) -> Option<AxesBefore> {
        self.links.text_axes?;
        let mut changed: BTreeSet<(ViewId, Row)> = BTreeSet::new();
        let mut own = BTreeSet::new();
        let mut declarations = BTreeSet::new();
        let mut destroyed = Vec::new();
        for op in ops {
            let (id, mask, sets) = match op {
                Op::SetStyle { id, patch } => (*id, patch.mask, true),
                Op::ClearStyle { id, mask, .. } => (*id, *mask, false),
                Op::DestroyView { id } => {
                    if let Some(node) = self.kernel.node(*id) {
                        let arena = self.kernel.arena();
                        let slots = arena.subtree(node.key.index);
                        let kept = self.kept_by_portals();
                        destroyed.extend(
                            (slots.into_iter().map(|s| arena.local_id(s)))
                                .filter(|v| !kept.contains(v)),
                        );
                    }
                    continue;
                }
                _ => continue,
            };
            if self.kernel.node(id).is_none() {
                continue;
            }
            if mask.has(StyleId::Transition)
                && ROWS
                    .iter()
                    .any(|row| self.text_axes.moving.contains_key(&(id, *row)))
            {
                declarations.insert(id);
            }
            for row in ROWS.into_iter().filter(|r| mask.has(r.id())) {
                changed.insert((id, row));
                if sets {
                    own.insert((id, row));
                }
            }
        }
        if changed.is_empty() && declarations.is_empty() && destroyed.is_empty() {
            return None;
        }
        // A moving node still inherits target changes after its declaration
        // becomes unset, even though it can no longer start a transition.
        let mut rows: BTreeSet<(ViewId, Row)> = changed.clone();
        let watched = self
            .text_axes
            .watched
            .iter()
            .copied()
            .chain(self.text_axes.moving.keys().map(|(view, _)| *view));
        for view in watched {
            let Some(node) = self.kernel.node(view) else {
                continue;
            };
            for row in ROWS {
                let inherits = !node.style.mask.has(row.id())
                    || self
                        .text_axes
                        .moving
                        .get(&(view, row))
                        .is_some_and(|m| m.inherited);
                if !inherits || node.starts(row.id()) {
                    continue;
                }
                let mut cur = node.parent;
                while let Some(at) = cur {
                    let Some(anc) = self.kernel.node(at) else {
                        break;
                    };
                    if changed.contains(&(at, row)) {
                        rows.insert((view, row));
                        break;
                    }
                    let anc_owns = anc.style.mask.has(row.id())
                        && !self
                            .text_axes
                            .moving
                            .get(&(at, row))
                            .is_some_and(|m| m.inherited);
                    if anc_owns || anc.starts(row.id()) {
                        break;
                    }
                    cur = anc.parent;
                }
            }
        }
        let rows = rows
            .into_iter()
            .filter_map(|(view, row)| {
                let node = self.kernel.node(view)?;
                Some((view, row, node.computed_row(row.id(), |s| read(s, row))))
            })
            .collect();
        Some(AxesBefore {
            rows,
            own,
            declarations,
            destroyed,
        })
    }

    /// After a commit applied: start, retarget or drop what its changes
    /// move, and write the values presented now as one more commit, which
    /// `receipt` takes in.
    fn settle_text_axes_linked(
        &mut self,
        before: Option<AxesBefore>,
        receipt: &CommitReceipt,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let Some(make) = self.links.text_axes else {
            return Ok(None);
        };
        let mut dirty: BTreeSet<(ViewId, Row)> = BTreeSet::new();
        let before = before.unwrap_or(AxesBefore {
            rows: Vec::new(),
            own: BTreeSet::new(),
            declarations: BTreeSet::new(),
            destroyed: Vec::new(),
        });
        for view in &before.destroyed {
            self.forget_text_axes(*view);
        }
        // Who watches: a node's own `transition` and `animation` rows.
        let arena = self.kernel.arena();
        let mut animated = Vec::new();
        for node_key in exact_kernel::motion::receipt_nodes(receipt) {
            let view = arena.local_id(node_key.index);
            let Some(node) = self.kernel.node(view).filter(|n| n.key == node_key) else {
                continue;
            };
            let covers = (node.style.transition.0.iter())
                .any(|t| ROWS.iter().any(|r| t.property.covers(r.property())));
            let animates = !node.style.animation.0.is_empty()
                && (node.style.animation.properties().into_iter()).any(|p| Row::of(p).is_some());
            if covers || animates {
                self.text_axes.watched.insert(view);
            } else {
                self.text_axes.watched.remove(&view);
            }
            let had = self.text_axes.keyframed.contains_key(&view)
                || (self.text_axes.engine.as_ref())
                    .is_some_and(|e| !e.animation_plays(key(view)).is_empty());
            if animates || had {
                animated.push(view);
            }
        }
        // Parents first: a child's after-change value is its parent's.
        let mut rows = before.rows;
        rows.sort_by_cached_key(|(view, row, _)| (self.depth(*view), *view, *row));
        let now = self.now_ms / 1000.0;
        for (view, row, shown) in rows {
            if self.kernel.node(view).is_none() {
                continue;
            }
            let inherits = !before.own.contains(&(view, row)) && {
                let node = self.kernel.node(view).expect("live");
                let ours = self
                    .text_axes
                    .moving
                    .get(&(view, row))
                    .is_some_and(|m| m.inherited);
                !node.style.mask.has(row.id()) || ours
            };
            let target = if inherits {
                self.target_of(view, row, true)
            } else {
                self.kernel
                    .node(view)
                    .map(|n| read(n.style, row))
                    .expect("live")
            };
            let transitions =
                exact_kernel::motion::transitions(self.kernel.node(view).expect("live").style);
            let engine = self
                .text_axes
                .engine
                .get_or_insert_with(|| Box::new(make()));
            let at = now.max(engine.now());
            let _ = engine.advance(at);
            if moves(engine, view, row, &shown, &target, transitions) {
                self.text_axes.moving.insert(
                    (view, row),
                    Moving {
                        target,
                        inherited: inherits,
                    },
                );
                dirty.insert((view, row));
            }
        }
        for view in before.declarations {
            let Some(node) = self.kernel.node(view) else {
                continue;
            };
            let transitions = exact_kernel::motion::transitions(node.style);
            let axes = &mut *self.text_axes;
            let Some(engine) = axes.engine.as_mut() else {
                continue;
            };
            let _ = engine.advance(now.max(engine.now()));
            for row in ROWS {
                if dirty.contains(&(view, row)) {
                    continue;
                }
                let Some(moving) = axes.moving.get(&(view, row)) else {
                    continue;
                };
                // The kernel holds presentation; a declaration edit observes
                // the saved target so coverage alone decides cancellation.
                let target = &moving.target;
                if moves(engine, view, row, target, target, transitions.clone()) {
                    dirty.insert((view, row));
                }
            }
        }
        for view in animated {
            self.animate_text_axes(view, make, &mut dirty);
        }
        let ops = self.present_text_axes(dirty);
        if ops.is_empty() {
            return Ok(None);
        }
        self.batch += 1;
        Ok(Some(self.kernel.apply(0, self.batch, &ops)?))
    }

    /// How many ancestors a view has.
    fn depth(&self, view: ViewId) -> usize {
        let mut depth = 0;
        let mut cur = self.kernel.node(view).and_then(|n| n.parent);
        while let Some(at) = cur {
            depth += 1;
            cur = self.kernel.node(at).and_then(|n| n.parent);
        }
        depth
    }

    /// A row's after-change value: the nearest own value up the tree, a
    /// moving row's target in place of what the runner presents, else the
    /// initial value. `skip_self` starts at the parent, for a node that
    /// inherits the row.
    fn target_of(&self, view: ViewId, row: Row, skip_self: bool) -> Shown {
        let mut cur = self.kernel.node(view);
        let mut own = !skip_self;
        while let Some(node) = cur {
            if own {
                if let Some(moving) = self.text_axes.moving.get(&(node.id, row)) {
                    return moving.target.clone();
                }
                if node.style.mask.has(row.id()) {
                    return read(node.style, row);
                }
            }
            // A platform control's or bar item's start stops inheritance (LLP 1104 D4, LLP 1141.004 D3).
            if let Some(started) = node.start_row(row.id(), |s| read(s, row)) {
                return started;
            }
            own = true;
            cur = node.parent.and_then(|p| self.kernel.node(p));
        }
        read(&StyleProps::default(), row)
    }

    /// Claim or release `view` as a navigation bar item (LLP 1141.004 D3),
    /// ending any in-flight inherited font-row move its bar start stops or
    /// releases at once.
    pub fn set_bar_item(&mut self, view: ViewId, item: bool) -> Result<bool, RunnerError> {
        (self.seams.text_axes).set_bar_item(self, view, item)
    }

    fn set_bar_item_linked(&mut self, view: ViewId, item: bool) -> Result<bool, RunnerError> {
        if self.links.text_axes.is_none() || self.text_axes.moving.is_empty() {
            return Ok(self.kernel.set_bar_item(view, item)?);
        }
        let before = self
            .kernel
            .node(view)
            .map(|n| ROWS.map(|r| n.start_row(r.id(), |s| read(s, r))));
        let changed = self.kernel.set_bar_item(view, item)?;
        if !changed {
            return Ok(false);
        }
        let after = self
            .kernel
            .node(view)
            .map(|n| ROWS.map(|r| n.start_row(r.id(), |s| read(s, r))));
        let (Some(before), Some(after)) = (before, after) else {
            return Ok(true);
        };
        let moved: [bool; 3] = std::array::from_fn(|i| before[i] != after[i]);
        if !moved.iter().any(|&m| m) {
            return Ok(true);
        }
        let Some(bar) = self.kernel.node(view) else {
            return Ok(true);
        };
        let affected: Vec<(ViewId, Row)> = self
            .text_axes
            .moving
            .iter()
            .filter_map(|(&(id, row), moving)| {
                let row_idx = ROWS.iter().position(|r| *r == row)?;
                if !moving.inherited || !moved[row_idx] {
                    return None;
                }
                if id != view {
                    let bar_owns = bar.style.mask.has(row.id())
                        && !self
                            .text_axes
                            .moving
                            .get(&(view, row))
                            .is_some_and(|m| m.inherited);
                    if bar_owns {
                        return None;
                    }
                }
                let mut cur = Some(id);
                while let Some(at) = cur {
                    if at == view {
                        return Some((id, row));
                    }
                    let node = self.kernel.node(at)?;
                    if at != id {
                        let owns = node.style.mask.has(row.id())
                            && !self
                                .text_axes
                                .moving
                                .get(&(at, row))
                                .is_some_and(|m| m.inherited);
                        if owns {
                            return None;
                        }
                    }
                    if node.starts(row.id()) {
                        return None;
                    }
                    cur = node.parent;
                }
                None
            })
            .collect();
        let mut ops = Vec::new();
        for (id, row) in affected {
            let keyframed = self.text_axes.engine.as_ref().is_some_and(|engine| {
                let p = row.property();
                match row {
                    Row::Axes => self.text_axes.keyframed.get(&id).is_some_and(|tags| {
                        tags.iter()
                            .any(|t| !engine.animation_plays(axis_key(id, *t)).is_empty())
                    }),
                    _ => engine
                        .animation_plays(key(id))
                        .iter()
                        .any(|play| play.animation.keyframes.properties().contains(&p)),
                }
            });
            if keyframed {
                continue;
            }
            let Some(moving) = self.text_axes.moving.remove(&(id, row)) else {
                continue;
            };
            self.rest_text_axis(id, row, &moving.target);
            if let Some(node) = self.kernel.node(id) {
                if node.style.mask.has(row.id()) {
                    ops.push(Op::ClearStyle {
                        id,
                        mask: mask_of(row),
                        written: node.style.written.has(row.id()),
                    });
                }
            }
        }
        if !ops.is_empty() {
            self.batch += 1;
            self.kernel.apply(0, self.batch, &ops)?;
        }
        Ok(true)
    }

    /// Forget a destroyed view's rows and axes.
    fn forget_text_axes(&mut self, view: ViewId) {
        let axes = &mut self.text_axes;
        axes.watched.remove(&view);
        let mut tags = axes.keyframed.remove(&view).unwrap_or_default();
        for row in ROWS {
            if let Some(Moving {
                target: Shown::Axes(list),
                ..
            }) = axes.moving.remove(&(view, row))
            {
                tags.extend(list.axes().iter().map(|(t, _)| *t));
            }
        }
        if let Some(engine) = axes.engine.as_mut() {
            engine.remove(key(view));
            for tag in tags {
                engine.remove(axis_key(view, tag));
            }
        }
    }
}

/// The linked font-axis seam: this module's code, reached only through it.
pub(crate) struct LinkedTextAxes;

/// Font-axis code reaches the runner's state as `self.text_axes`. It is
/// [`Axes`] wherever that code runs: the boot makes the state with the seam
/// it chose for the runner, and this code is reached only through that seam.
impl std::ops::Deref for super::seams::TextAxesState {
    type Target = Axes;
    fn deref(&self) -> &Axes {
        self.0
            .downcast_ref()
            .expect("the linked seam made this state")
    }
}

impl std::ops::DerefMut for super::seams::TextAxesState {
    fn deref_mut(&mut self) -> &mut Axes {
        self.0
            .downcast_mut()
            .expect("the linked seam made this state")
    }
}

/// What [`super::seams::TextAxes::prepare`] read, as this seam made it.
fn before(b: Option<Box<dyn std::any::Any>>) -> Option<AxesBefore> {
    b.map(|b| *b.downcast().expect("the linked seam made this value"))
}

impl<D: DataSource> super::seams::TextAxes<D> for LinkedTextAxes {
    fn state(&self) -> Box<dyn std::any::Any> {
        Box::new(Axes::default())
    }

    fn running(&self, r: &Runner<D>) -> bool {
        r.text_axes.running()
    }

    fn settle_ms(&self, r: &Runner<D>) -> Option<f64> {
        r.text_axes.settle_ms()
    }

    fn prepare(&self, r: &Runner<D>, ops: &[Op]) -> Option<Box<dyn std::any::Any>> {
        let b = r.prepare_text_axes_linked(ops)?;
        Some(Box::new(b))
    }

    fn join(
        &self,
        first: Option<Box<dyn std::any::Any>>,
        later: Option<Box<dyn std::any::Any>>,
        created: &BTreeSet<ViewId>,
    ) -> Option<Box<dyn std::any::Any>> {
        let joined = AxesBefore::join(before(first), before(later), created)?;
        Some(Box::new(joined))
    }

    fn settle(
        &self,
        r: &mut Runner<D>,
        b: Option<Box<dyn std::any::Any>>,
        receipt: &CommitReceipt,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        r.settle_text_axes_linked(before(b), receipt)
    }

    fn tick(&self, r: &mut Runner<D>) -> Result<Option<CommitReceipt>, RunnerError> {
        r.tick_text_axes_linked()
    }

    fn set_bar_item(
        &self,
        r: &mut Runner<D>,
        view: ViewId,
        item: bool,
    ) -> Result<bool, RunnerError> {
        r.set_bar_item_linked(view, item)
    }
}

/// Feed one row's change to the engine: whether the runner now presents
/// it. A row the engine has not seen and no transition can start costs
/// nothing, so a frame task that sets a weight each frame stays cheap.
fn moves(
    engine: &mut Engine,
    view: ViewId,
    row: Row,
    before: &Shown,
    after: &Shown,
    transitions: Transitions,
) -> bool {
    let property = row.property();
    let starts = transitions
        .matching(property)
        .is_some_and(|t| t.governing(property).starts());
    let change = |node, value| Change {
        node,
        property,
        value,
        velocity: None,
    };
    match (before, after) {
        (Shown::Number(was), Shown::Number(now)) => {
            let node = key(view);
            let seen = engine.value(node, property).is_some();
            if (!starts || was == now) && !seen {
                return false;
            }
            if !seen {
                let _ = engine.observe(change(node, Value::scalar(*was)));
            }
            let _ = engine.set_transitions(node, transitions);
            let _ = engine.observe(change(node, Value::scalar(*now)));
            true
        }
        (Shown::Axes(was), Shown::Axes(now)) => {
            let seen: Vec<u32> = (was.axes().iter().chain(now.axes()))
                .map(|(t, _)| *t)
                .filter(|t| engine.value(axis_key(view, *t), property).is_some())
                .collect();
            if (!starts || was == now) && seen.is_empty() {
                return false;
            }
            // Different axes are a discrete step: no transition runs.
            let same = sorted_tags(was) == sorted_tags(now);
            for (tag, value) in axis_values(now) {
                let node = axis_key(view, tag);
                if same && !seen.contains(&tag) {
                    let at = was.get(&tag.to_be_bytes()).map_or(value.x, f64::from);
                    let _ = engine.observe(change(node, Value::axis(tag, at)));
                }
                let row = if same {
                    transitions.clone()
                } else {
                    Transitions::default()
                };
                let _ = engine.set_transitions(node, row);
                let _ = engine.observe(change(node, value));
            }
            for (tag, _) in was.axes() {
                if now.get(&tag.to_be_bytes()).is_none()
                    && engine.animation_plays(axis_key(view, *tag)).is_empty()
                {
                    engine.remove(axis_key(view, *tag));
                }
            }
            true
        }
        _ => false,
    }
}

/// The rows a font row's clear restores.
fn mask_of(row: Row) -> StyleMask {
    let mut mask = StyleMask::EMPTY;
    mask.set(row.id());
    mask
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoData;
    impl DataSource for NoData {
        fn query(
            &mut self,
            name: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, DataError> {
            panic!("unexpected {name}")
        }
    }

    #[test]
    fn restated_font_targets_keep_curves_under_covering_zero_duration_rows() {
        for declaration in [
            None,
            Some("all 0s"),
            Some("font-weight 0s, font-stretch 0s, font-variation-settings 0s"),
        ] {
            let plan = contract::compile(r#"component App
  view
    text "Library" testId="title" font-weight=300 font-stretch="75%" font-variation-settings="'wght' 300" transition="all 400ms linear"
"#).unwrap();
            let mut r = Runner::boot(
                plan,
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let id = r
                .kernel
                .node_by_key(r.kernel.find_by_test_id("title")[0])
                .unwrap()
                .id;
            let mut target = StyleProps::default();
            write(&mut target, Row::Weight, &Shown::Number(700.));
            write(&mut target, Row::Stretch, &Shown::Number(125.));
            write(
                &mut target,
                Row::Axes,
                &Shown::Axes(FontVariations::from_axes(&[(
                    u32::from_be_bytes(*b"wght"),
                    700.,
                )])),
            );
            let restate = Op::SetStyle {
                id,
                patch: Box::new(target),
            };
            r.apply(vec![restate.clone()]).unwrap();
            r.advance(100.).unwrap();
            let mut patch = StyleProps::default();
            let op = if let Some(declaration) = declaration {
                patch
                    .set_dynamic(
                        StyleId::Transition,
                        &exact_kernel::StyleValue::Text(declaration.into()),
                    )
                    .unwrap();
                Op::SetStyle {
                    id,
                    patch: Box::new(patch),
                }
            } else {
                let mut mask = StyleMask::EMPTY;
                mask.set(StyleId::Transition);
                Op::ClearStyle {
                    id,
                    mask,
                    written: false,
                }
            };
            let shown =
                |r: &Runner<NoData>| ROWS.map(|row| read(r.kernel.node(id).unwrap().style, row));
            let before = shown(&r);
            r.apply(vec![op]).unwrap();
            assert_eq!(shown(&r), before, "{declaration:?}: declaration");
            r.apply(vec![restate]).unwrap();
            assert_eq!(shown(&r), before, "{declaration:?}: restatement");
            assert_eq!(r.text_axes_settle_ms(), Some(400.));
            r.advance(400.).unwrap();
            assert!(!r.wants_frames());
        }
    }
}
