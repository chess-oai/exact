//! A list value under `transition`: a path's `d` (LLP 1055.000 D15), a
//! `filter` (LLP 1003.002 D6) and a box's `clip-path` (LLP 1003.003 D5),
//! which `@keyframes` move too (D4).
//!
//! @ref CSS Transitions 1 §3 (starting, interrupting, reversing)
//!
//! None of the three is a [`Value`], so its transition runs in two parts:
//! the node's slot for the property ([`Property::D`], [`Property::Filter`],
//! [`Property::ClipPath`]) runs the curve, a progress from 0 to 1 under the
//! matching declaration, and a [`Track`] holds the values at its ends. The presented value is the one
//! between them at that progress. The slot takes part in everything a curve
//! does — the clock, `frame`, `settle_time`, removal — so a host repaints
//! the value as it would a radius.
//!
//! CSS's rules, by value: a node first seen takes its value with no
//! transition; a new value starts one from the value presented now, when
//! the two interpolate and a declaration covers the property; otherwise
//! the value changes at once and anything running stops. A change back to
//! where a running transition began reverses it with CSS's shortening.
//! Neither springs as physics: a `-exact-spring()` plays its curve from
//! rest (LLP 1062 D3).

use super::{Engine, Live, Slot};
use crate::animation::{composite, Animation};
use crate::clip::ClipValue;
use crate::filter::FilterValue;
use crate::path::PathValue;
use crate::property::{Property, Value};
use crate::transform::TransformValue;
use crate::transition::{Curve, Running};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A value the engine moves as a progress between two ends.
pub(super) trait Tracked: Clone + PartialEq + Sized {
    /// The property whose slot runs the progress.
    const PROPERTY: Property;
    fn interpolable(&self, other: &Self) -> bool;
    fn lerp(&self, to: &Self, progress: f64) -> Self;
    fn is_finite(&self) -> bool;
    fn tracks(engine: &Engine) -> &BTreeMap<u64, Track<Self>>;
    fn tracks_mut(engine: &mut Engine) -> &mut BTreeMap<u64, Track<Self>>;
    /// The value as the track keeps it.
    fn shared(self) -> Arc<Self> {
        Arc::new(self)
    }
    /// Whether a settled track keeps the value: a settled `none` is what
    /// no track means for a node the engine knew.
    fn kept(&self) -> bool {
        true
    }
    /// The underlying value when no track is kept (e.g. `ClipValue::None`).
    fn default_underlying() -> Option<Arc<Self>> {
        None
    }
    /// Sample a keyframe animation targeting [`Self::PROPERTY`], if supported.
    fn sample_animation(
        _animation: &Animation,
        _t: f64,
        _underlying: &Self,
        _dark: bool,
    ) -> Option<Self> {
        None
    }
}

/// `none`, which every node whose `transition` covers `filter` and that
/// has none keeps: one allocation, not one a node.
static NO_FILTER: std::sync::LazyLock<Arc<FilterValue>> =
    std::sync::LazyLock::new(|| Arc::new(FilterValue::default()));

/// `none`, shared across every rendered box with no `clip-path`: zero
/// per-node allocation.
static NO_CLIP: std::sync::LazyLock<Arc<ClipValue>> =
    std::sync::LazyLock::new(|| Arc::new(ClipValue::None));

/// `none`, shared across every node with no `transform` list: zero per-node
/// allocation.
static NO_TRANSFORM: std::sync::LazyLock<Arc<TransformValue>> =
    std::sync::LazyLock::new(|| Arc::new(TransformValue::default()));

impl Tracked for PathValue {
    const PROPERTY: Property = Property::D;
    fn interpolable(&self, other: &Self) -> bool {
        PathValue::interpolable(self, other)
    }
    fn lerp(&self, to: &Self, progress: f64) -> Self {
        PathValue::lerp(self, to, progress)
    }
    fn is_finite(&self) -> bool {
        PathValue::is_finite(self)
    }
    fn tracks(engine: &Engine) -> &BTreeMap<u64, Track<Self>> {
        &engine.paths
    }
    fn tracks_mut(engine: &mut Engine) -> &mut BTreeMap<u64, Track<Self>> {
        &mut engine.paths
    }
}

impl Tracked for FilterValue {
    const PROPERTY: Property = Property::Filter;
    fn interpolable(&self, other: &Self) -> bool {
        FilterValue::interpolable(self, other)
    }
    fn lerp(&self, to: &Self, progress: f64) -> Self {
        FilterValue::lerp(self, to, progress)
    }
    fn is_finite(&self) -> bool {
        FilterValue::is_finite(self)
    }
    fn tracks(engine: &Engine) -> &BTreeMap<u64, Track<Self>> {
        &engine.filters
    }
    fn tracks_mut(engine: &mut Engine) -> &mut BTreeMap<u64, Track<Self>> {
        &mut engine.filters
    }
    fn shared(self) -> Arc<Self> {
        if self.0.is_empty() {
            NO_FILTER.clone()
        } else {
            Arc::new(self)
        }
    }
    fn kept(&self) -> bool {
        !self.0.is_empty()
    }
}

impl Tracked for ClipValue {
    const PROPERTY: Property = Property::ClipPath;
    fn interpolable(&self, other: &Self) -> bool {
        ClipValue::interpolable(self, other)
    }
    fn lerp(&self, to: &Self, progress: f64) -> Self {
        ClipValue::lerp(self, to, progress)
    }
    fn is_finite(&self) -> bool {
        ClipValue::is_finite(self)
    }
    fn tracks(engine: &Engine) -> &BTreeMap<u64, Track<Self>> {
        &engine.clips
    }
    fn tracks_mut(engine: &mut Engine) -> &mut BTreeMap<u64, Track<Self>> {
        &mut engine.clips
    }
    fn shared(self) -> Arc<Self> {
        if self.is_none() {
            NO_CLIP.clone()
        } else {
            Arc::new(self)
        }
    }
    fn kept(&self) -> bool {
        !self.is_none()
    }
    fn default_underlying() -> Option<Arc<Self>> {
        Some(NO_CLIP.clone())
    }
    fn sample_animation(
        animation: &Animation,
        t: f64,
        underlying: &Self,
        _dark: bool,
    ) -> Option<Self> {
        animation.sample_clip(t, underlying)
    }
}

impl Tracked for TransformValue {
    const PROPERTY: Property = Property::Transform;
    fn interpolable(&self, other: &Self) -> bool {
        TransformValue::interpolable(self, other)
    }
    fn lerp(&self, to: &Self, progress: f64) -> Self {
        TransformValue::lerp(self, to, progress)
    }
    fn is_finite(&self) -> bool {
        TransformValue::is_finite(self)
    }
    fn tracks(engine: &Engine) -> &BTreeMap<u64, Track<Self>> {
        &engine.transforms
    }
    fn tracks_mut(engine: &mut Engine) -> &mut BTreeMap<u64, Track<Self>> {
        &mut engine.transforms
    }
    fn shared(self) -> Arc<Self> {
        if self.is_none() {
            NO_TRANSFORM.clone()
        } else {
            Arc::new(self)
        }
    }
    fn kept(&self) -> bool {
        !self.is_none()
    }
    fn default_underlying() -> Option<Arc<Self>> {
        Some(NO_TRANSFORM.clone())
    }
    fn sample_animation(
        animation: &Animation,
        t: f64,
        underlying: &Self,
        _dark: bool,
    ) -> Option<Self> {
        animation.sample_transform(t, underlying)
    }
}

/// One node's value and its transition's ends.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Track<T> {
    /// The value the row says now.
    pub(super) target: Arc<T>,
    /// The value the running transition starts from.
    pub(super) from: Arc<T>,
    /// The value it ends at: `target`, unless a change under an animation
    /// left the transition running to the row before it.
    pub(super) end: Arc<T>,
    /// The value a reversal is measured against (CSS Transitions 1 §3.1).
    reversing_adjusted_start: Arc<T>,
}

impl<T> Track<T> {
    fn settled(value: Arc<T>) -> Track<T> {
        Track {
            from: value.clone(),
            end: value.clone(),
            reversing_adjusted_start: value.clone(),
            target: value,
        }
    }
}

impl Engine {
    /// A committed path's `d`: `None` when it is not a path that moves (its
    /// `transition` covers no `d`, or the data has an error), which forgets
    /// the path and stops its transition. Otherwise CSS Transitions §3, as
    /// [`Engine::observe`] for a value.
    pub fn observe_path(&mut self, node: u64, path: Option<PathValue>) {
        (self.links.observe_path)(self, node, path)
    }

    pub(super) fn observe_path_full(&mut self, node: u64, path: Option<PathValue>) {
        self.observe_track(node, path, None)
    }

    /// A committed `filter` (LLP 1003.002 D6), `none` included: `None` for
    /// one that never interpolates (it names a `filter` element), which
    /// forgets it and stops its transition. `new`: the engine has not heard
    /// of the node before (it was created or renewed), so its first filter
    /// starts nothing; a node it knew and kept no filter for had `none`.
    /// Otherwise as [`Engine::observe_path`].
    pub fn observe_filter(&mut self, node: u64, filter: Option<FilterValue>, new: bool) {
        (self.links.observe_filter)(self, node, filter, new)
    }

    pub(super) fn observe_filter_full(
        &mut self,
        node: u64,
        filter: Option<FilterValue>,
        new: bool,
    ) {
        self.observe_track(node, filter, (!new).then(FilterValue::default))
    }

    /// A box's committed `clip-path` (LLP 1003.003 D6), `none` included:
    /// `None` for an SVG element, `url()`, or a box that stops being rendered,
    /// which forgets the clip and stops its transition. `new`: the engine has
    /// not heard of the node before (created, renewed, or booted), so its
    /// first clip starts nothing; a node it knew and kept no clip for had
    /// `none`. Otherwise as [`Engine::observe_path`].
    pub fn observe_clip(&mut self, node: u64, clip: Option<ClipValue>, new: bool) {
        (self.links.observe_clip)(self, node, clip, new)
    }

    pub(super) fn observe_clip_full(&mut self, node: u64, clip: Option<ClipValue>, new: bool) {
        self.observe_track(node, clip, (!new).then(ClipValue::default))
    }

    /// A node's committed 2D CSS `transform` (LLP 1055.000 D5), `none`
    /// included: `None` when not rendered, which forgets the transform and
    /// stops its transition. `new`: the engine has not heard of the node
    /// before (created, renewed, or booted), so its first transform starts
    /// nothing; a node it knew and kept no transform for had `none`.
    pub fn observe_transform(&mut self, node: u64, transform: Option<TransformValue>, new: bool) {
        (self.links.observe_transform)(self, node, transform, new)
    }

    pub(super) fn observe_transform_full(
        &mut self,
        node: u64,
        transform: Option<TransformValue>,
        new: bool,
    ) {
        self.observe_track(node, transform, (!new).then(TransformValue::default))
    }

    /// CSS Transitions §3 for a list value. `before`: what a node with no
    /// track had (`None`: the node is first seen, and takes its value with
    /// no transition).
    fn observe_track<T: Tracked>(&mut self, node: u64, value: Option<T>, before: Option<T>) {
        let key = (node, T::PROPERTY);
        let Some(value) = value.filter(T::is_finite) else {
            if T::tracks_mut(self).remove(&node).is_some() {
                self.running.remove(&key);
                self.pending.remove(&key);
                self.played.remove(&key);
                // A run cancelled presents the row, so a host that showed
                // its value shows the row again ([`Engine::frame`]); an
                // animation's missing ends read the value forgotten.
                if self.slots.remove(&key).is_some() || self.animations.contains_key(&node) {
                    self.dirty.insert(key);
                } else {
                    self.dirty.remove(&key);
                }
            }
            return;
        };
        let track = match (T::tracks(self).get(&node).cloned(), before) {
            (Some(track), _) => track,
            (None, Some(before)) if before != value => Track::settled(before.shared()),
            (None, _) => {
                if value.kept() {
                    T::tracks_mut(self).insert(node, Track::settled(value.shared()));
                    if self.animations.contains_key(&node) {
                        self.dirty.insert(key);
                    }
                }
                return;
            }
        };
        let running = self.slots.get(&key).and_then(Slot::running).cloned();
        let covered = !self
            .transitions
            .get(&node)
            .is_some_and(|t| t.matching(T::PROPERTY).is_none());
        if *track.target == value && (running.is_none() || *track.end == value) {
            if running.is_none() && !value.kept() {
                T::tracks_mut(self).remove(&node);
                if self.slots.remove(&key).is_some() {
                    self.dirty.insert(key);
                }
                return;
            }
            if !covered {
                self.played.remove(&key);
                self.running.remove(&key);
                self.pending.remove(&key);
                self.slots.remove(&key);
                self.dirty.insert(key);
            }
            return;
        }
        let still = super::STILL.with(std::cell::Cell::get);
        let declaration = self
            .transitions
            .get(&node)
            .and_then(|t| t.matching(T::PROPERTY))
            .filter(|t| t.starts() && !still)
            .map(|t| t.governing(T::PROPERTY));
        let value = value.shared();
        // Under an animation a change neither starts a transition nor moves
        // one running ([`Engine::animation_applies`]): a running one keeps
        // its curve and its end, and the row waits for it. If the host was
        // playing a list transition whose resting target now diverges from the
        // curve's end, reclaim it to sampling so the host does not strand or
        // replace the animated shape layer.
        let under_animation = covered && !still && self.animation_applies(node, T::PROPERTY);
        if under_animation && running.is_some() {
            let diverged = *track.end != *value;
            T::tracks_mut(self).insert(
                node,
                Track {
                    target: value,
                    ..track
                },
            );
            if diverged && self.played.contains(&key) {
                self.reclaim_transition(node, T::PROPERTY);
            }
            return;
        }
        // Any new value takes the curve back from the host
        self.played.remove(&key);
        let now = self.sample_time();
        let current = match &running {
            Some(r) => Arc::new(track.from.lerp(&track.end, r.sample(now).value.x)),
            None => track.target.clone(),
        };
        let Some(declaration) = declaration
            .filter(|_| !under_animation && current.interpolable(&value) && *current != *value)
        else {
            // Not interpolable, under an animation, or nothing covers the
            // property: at once.
            if value.kept() {
                T::tracks_mut(self).insert(node, Track::settled(value));
            } else {
                T::tracks_mut(self).remove(&node);
            }
            self.running.remove(&key);
            self.pending.remove(&key);
            if self.slots.remove(&key).is_some() || self.animations.contains_key(&node) {
                self.dirty.insert(key);
            }
            return;
        };
        let reverses = running
            .as_ref()
            .filter(|r| matches!(r.curve, Curve::Easing { .. }))
            .filter(|_| *value == *track.reversing_adjusted_start);
        let (adjusted, factor) = match reverses {
            Some(r) => (track.end.clone(), r.reversing_factor(now)),
            None => (current.clone(), 1.0),
        };
        let mut curve = Running::start(
            &declaration,
            T::PROPERTY,
            (Value::scalar(0.0), Value::scalar(1.0)),
            Value::ZERO,
            now,
            Value::scalar(0.0),
            factor,
            None,
        );
        T::tracks_mut(self).insert(
            node,
            Track {
                end: value.clone(),
                target: value,
                from: current,
                reversing_adjusted_start: adjusted,
            },
        );
        curve.pending = self.holds().then_some(now);
        if curve.pending.is_some() {
            self.pending.insert(key);
        }
        let presented = curve.sample(now).value;
        self.keep(
            key,
            Slot {
                target: Value::scalar(1.0),
                live: Some(Box::new(Live {
                    presented,
                    running: Some(curve),
                    owner: None,
                })),
            },
        );
        self.running.insert(key);
        self.dirty.insert(key);
    }

    /// The value a host draws for `node` now: a running transition wins over
    /// animations in CSS's cascade (suppressed under `picture_hold` so the
    /// settled row shows); otherwise the node's keyframe animations in
    /// composite order (not suppressed by `picture_hold`), or `None` while
    /// nothing moves (the row shows).
    fn presented_track<T: Tracked>(&self, node: u64) -> Option<T> {
        let key = (node, T::PROPERTY);
        if let Some(slot) = self.slots.get(&key) {
            if slot.running().is_some() {
                if self.picture_hold || self.played.contains(&key) {
                    return None;
                }
                let track = T::tracks(self).get(&node)?;
                return Some(track.from.lerp(&track.end, slot.presented().x));
            }
        }
        if self.lowered_for(node, T::PROPERTY) {
            return None;
        }
        let plays = self.animations.get(&node)?;
        let underlying = T::tracks(self)
            .get(&node)
            .map(|t| t.target.clone())
            .or_else(T::default_underlying)?;
        let now = self.sample_time();
        composite(plays, &*underlying, |play, under| {
            T::sample_animation(&play.animation, play.local(now), under, play.dark)
        })
    }

    /// A running `d` transition's two paths, start and target.
    pub fn path_ends(&self, node: u64) -> Option<(Arc<PathValue>, Arc<PathValue>)> {
        self.slots.get(&(node, Property::D))?.running()?;
        let track = self.paths.get(&node)?;
        Some((track.from.clone(), track.end.clone()))
    }

    /// The path a host draws for `node` now: the one between a running
    /// transition's ends, or `None` while nothing runs (the row shows).
    pub fn presented_path(&self, node: u64) -> Option<PathValue> {
        self.presented_track(node)
    }

    /// A running clip transition's two clips, start and target (LLP
    /// 1003.003 D7).
    pub fn clip_ends(&self, node: u64) -> Option<(Arc<ClipValue>, Arc<ClipValue>)> {
        self.slots.get(&(node, Property::ClipPath))?.running()?;
        let track = self.clips.get(&node)?;
        Some((track.from.clone(), track.end.clone()))
    }

    /// The clip a host draws for `node` now (LLP 1003.003): a running
    /// transition's clip, else a sampled keyframe animation's clip, or `None`
    /// while nothing moves (the row shows).
    pub fn presented_clip(&self, node: u64) -> Option<ClipValue> {
        (self.links.presented_clip)(self, node)
    }

    pub(super) fn presented_clip_full(&self, node: u64) -> Option<ClipValue> {
        self.presented_track(node)
    }

    /// The 2D `transform` list a host draws for `node` now (LLP 1055.000 D5):
    /// a running transition's value, else a sampled keyframe animation's value,
    /// or `None` while nothing moves (the row shows).
    pub fn presented_transform(&self, node: u64) -> Option<TransformValue> {
        (self.links.presented_transform)(self, node)
    }

    pub(super) fn presented_transform_full(&self, node: u64) -> Option<TransformValue> {
        self.presented_track(node)
    }

    /// The filter a host draws for `node` now (LLP 1003.002): the list
    /// between a running transition's ends, or `None` while nothing runs
    /// (the row shows).
    pub fn presented_filter(&self, node: u64) -> Option<FilterValue> {
        self.presented_track(node)
    }
}
