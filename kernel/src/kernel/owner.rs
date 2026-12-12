//! The environment a box's lengths resolve against (`NodeArena::env_of`,
//! @ref LLP 1123 D9), and the runtime custom properties and captures it
//! resolves (D5).
//!
//! Neither changes layout by itself: a length that reads one is resolved per
//! node where its engine style is derived. An owner's own clearance of its
//! chrome is D3's content root (`block.rs`).

use super::area::Holder;
use super::Kernel;
use crate::arena::NodeArena;
use crate::generated::{StyleId, StyleMask, StyleProps};
use crate::id::ViewId;
use crate::layout::LayoutMirror;
use crate::style::calc::{self, simplify, Node};
use crate::style::env::HeldSegments;
use crate::style::safe_area_properties::{Resolved, SafeAreaProperties};
use crate::style::{Dimension, Env, RowValue};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Style rows whose `RowValue` can carry a `Dimension` or `ObjectPosition`
/// (`calc::in_row` and `calc::reads_plain_container`).
pub(crate) fn calc_rows() -> StyleMask {
    static MASK: std::sync::LazyLock<StyleMask> = std::sync::LazyLock::new(|| {
        let default = StyleProps::default();
        let mut mask = StyleMask::EMPTY;
        for id in StyleId::ALL {
            if matches!(
                default.get(id),
                RowValue::Dimension(_) | RowValue::ObjectPosition(_)
            ) {
                mask.set(id);
            }
        }
        mask
    });
    *MASK
}

/// Whether a style's lengths read what only the node's own environment
/// has: an author's custom property, an observation, a container unit or an
/// owner segment (LLP 1123 D5, D9, D16).
pub(crate) fn reads_node(style: &StyleProps) -> bool {
    for id in style.mask.intersect(calc_rows()).iter() {
        let row = style.get(id);
        if calc::reads_plain_container(&row)
            || calc::in_row(row).any(|c| {
                c.reads_custom() || c.reads_observed() || c.reads_container() || c.reads_segment()
            })
        {
            return true;
        }
    }
    false
}

/// The width and height of the query containers from `slot` outward (LLP
/// 1123 D16): on each axis the content root of the nearest owner whose host
/// fixes that axis, `slot` itself included, the allocation less what the host
/// clears; else the small viewport's, which a native window has as its only
/// viewport. An owner's authored root is laid out in its content root and
/// reads it (D3), but for its reservations, which size the content root and
/// read the containers outside it ([`env_for_reservations`]).
pub(crate) fn container_at(arena: &NodeArena, slot: u32) -> (f32, f32) {
    let env = arena.env();
    let (mut width, mut height) = (None, None);
    let mut at = Some(slot);
    while let Some(s) = at.filter(|_| width.is_none() || height.is_none()) {
        if let Some([w, h]) = super::block::container_lengths(arena, s) {
            (width, height) = (width.or(w), height.or(h));
        }
        at = arena.parent(s);
    }
    let (w, h) = env
        .screen
        .unwrap_or((env.viewport_width, env.viewport_height));
    (width.unwrap_or(w), height.unwrap_or(h))
}

/// The owner segments `slot` reads (LLP 1123 D16): where it reads one, its
/// owner's report inside an owner, none in a top-layer box its host places,
/// where the kernel is not told (as its band is unavailable, `area.rs`), and
/// the document's elsewhere; none for a box that reads none, so an inset
/// override, which the reader index leaves out, reads none either.
pub(crate) fn segments_held(arena: &NodeArena, slot: u32) -> HeldSegments {
    if !arena.readers.segments.contains(slot) {
        return HeldSegments::Holder(None);
    }
    match super::area::holder(arena, slot) {
        Holder::Owner(owner) => {
            HeldSegments::Holder(arena.observations.segments.get(&owner).cloned())
        }
        Holder::TopLayer(s) if arena.blocks.given(s).is_some() => HeldSegments::Holder(None),
        Holder::TopLayer(_) | Holder::Session => HeldSegments::Document,
    }
}

/// Whether `slot` lays out right to left, which an observation's `start` and
/// `end` resolve against (LLP 1123 D9).
pub(crate) fn rtl(arena: &NodeArena, slot: u32) -> bool {
    let style = arena.computed_source(slot, StyleId::Direction);
    style.direction == crate::Direction::Rtl
}

/// Whether some node reads an owner segment whose value can differ from
/// place to place: some owner reported segments, or the document has them,
/// which a box outside every owner reads. A box's holder then decides what
/// it reads, so a holder change or a move derives it again.
pub(crate) fn segments_differ(arena: &NodeArena) -> bool {
    !arena.readers.segments.is_empty()
        && (!arena.observations.segments.is_empty() || !arena.env().segments.is_empty())
}

/// The rows of `style` whose lengths read an author's custom property, an
/// observation, a container unit or an owner segment (LLP 1123 D5, D9, D16).
fn node_rows(style: &StyleProps) -> StyleMask {
    let mut rows = StyleMask::EMPTY;
    for id in style.mask.intersect(calc_rows()).iter() {
        let row = style.get(id);
        if calc::reads_plain_container(&row)
            || calc::in_row(row).any(|c| {
                c.reads_custom() || c.reads_observed() || c.reads_container() || c.reads_segment()
            })
        {
            rows.set(id);
        }
    }
    rows
}

/// Derive `slot`'s lengths again after their local insets or custom
/// properties changed, through what a change of the rows that read them
/// does (`txn::style_changed`): a paragraph is measured again where one is
/// a text row, an inline image's or an inline edge, whatever the value. An
/// engine style that comes out the same lays the box out no more
/// (`TaffyMirror::write_style`); `dirty` lays it out regardless, as an inset
/// change does.
pub(crate) fn rederive(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    dirty: bool,
    touched: &mut Vec<crate::id::NodeKey>,
    receipt: &mut crate::CommitReceipt,
) {
    let rows = node_rows(&arena.effective_style(slot));
    if rows.is_empty() {
        return;
    }
    crate::txn::style_changed(arena, layout, slot, rows, touched, receipt);
    touched.push(arena.key(slot));
    crate::txn::propagate_inherited(arena, layout, slot, rows, touched, receipt);
    // Measure the box again where a margin reads what moved (D8): its own readings are the
    // ones its margins reach, and a preserving box below it is measured at every layout
    if super::margins::ROWS.iter().any(|&id| rows.has(id)) {
        arena.observations.remeasure(slot);
    }
    if let Some(node) = arena.taffy(slot).filter(|_| dirty) {
        layout.mark_dirty(node);
    }
}

/// What a change of `slot`'s rows `changed` can reach, taken before it:
/// its declarations, where it changes them (LLP 1123 D5), and whether the
/// change changes the box's own direction.
pub(crate) struct Before {
    declared: Option<SafeAreaProperties>,
    /// Whether the change changes the box's own direction.
    direction: bool,
}

pub(crate) fn before_style(arena: &NodeArena, slot: u32, changed: StyleMask) -> Before {
    Before {
        declared: changed
            .has(StyleId::SafeAreaProperties)
            .then(|| own_declarations(arena, slot)),
        direction: changed.has(StyleId::Direction),
    }
}

/// Derive again, and touch, what a change of `slot`'s rows moved
/// ([`before_style`]): the readers of each changed declaration, and what its
/// own direction moves ([`direction_changed`]).
pub(crate) fn after_style(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    before: Before,
    touched: &mut Vec<crate::id::NodeKey>,
    receipt: &mut crate::CommitReceipt,
) {
    if let Some(old) = before.declared {
        declarations_changed(arena, layout, slot, &old, touched, receipt);
    }
    if before.direction {
        direction_changed(arena, layout, slot, touched, receipt);
    }
}

/// Derive again, and touch, what a change of `slot`'s direction, its own or
/// inherited, moves where a declaration of it reads an observation's `start`
/// or `end` (LLP 1123 D9): the lengths below that read the capture, whatever
/// their own direction. Its own lengths are restyled with the direction, and
/// a reader keeps both side inputs measured, so neither is measured again.
pub(crate) fn direction_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    touched: &mut Vec<crate::id::NodeKey>,
    receipt: &mut crate::CommitReceipt,
) {
    if !arena.readers.logical.contains(slot) {
        return;
    }
    for s in super::readers::Readers::captured_logical(arena, slot) {
        rederive(arena, layout, s, false, touched, receipt);
    }
}

/// `slot`'s custom properties changed from `old` (LLP 1123 D5): each reader
/// of a name whose value changed is derived again, in `slot`'s subtree,
/// below the nodes that declare that name again, and through the
/// declarations that read it.
pub(crate) fn declarations_changed(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    old: &SafeAreaProperties,
    touched: &mut Vec<crate::id::NodeKey>,
    receipt: &mut crate::CommitReceipt,
) {
    let new = own_declarations(arena, slot);
    let mut changed: Vec<Arc<str>> = Vec::new();
    for (name, _) in old.iter().chain(new.iter()) {
        if old.get(name) != new.get(name) && !changed.iter().any(|n| &**n == name) {
            changed.push(name.into());
        }
    }
    if changed.is_empty() {
        return;
    }
    for s in super::readers::of_declarations(arena, slot, changed) {
        rederive(arena, layout, s, false, touched, receipt);
    }
}

/// The names whose values change at a node that declares `own`, when those
/// in `above` changed: the changed ones it does not declare again, and each
/// it declares that reads a changed one. `at_root`: `own` is what changed,
/// so `above` names its own too.
pub(crate) fn reaching(
    own: &SafeAreaProperties,
    above: &[Arc<str>],
    at_root: bool,
) -> Vec<Arc<str>> {
    let mut out: Vec<Arc<str>> = match at_root {
        true => above.to_vec(),
        false => above
            .iter()
            .filter(|n| own.get(n).is_none())
            .cloned()
            .collect(),
    };
    // What each declaration reads, collected once
    let reads: Vec<(&str, Vec<Arc<str>>)> = own
        .iter()
        .map(|(name, value)| {
            let mut names = Vec::new();
            if let Some(t) = calc::tree_of(value) {
                t.names(&mut names);
            }
            (name, names)
        })
        .collect();
    loop {
        let mut added = false;
        for (name, names) in &reads {
            if out.iter().any(|n| &**n == *name) {
                continue;
            }
            // A name it declares is its own; any other, its parent's
            let moved = names.iter().any(|m| match own.get(m) {
                Some(_) => out.contains(m),
                None => above.contains(m),
            });
            if moved {
                out.push((*name).into());
                added = true;
            }
        }
        if !added {
            return out;
        }
    }
}

/// The custom properties `slot` declares itself.
pub(crate) fn own_declarations(arena: &NodeArena, slot: u32) -> SafeAreaProperties {
    declarations(arena.style(slot))
}

/// The custom properties `style` declares.
pub(crate) fn declarations(style: &StyleProps) -> SafeAreaProperties {
    match style.get(StyleId::SafeAreaProperties) {
        RowValue::SafeAreaProperties(own) if style.mask.has(StyleId::SafeAreaProperties) => {
            own.clone()
        }
        _ => SafeAreaProperties::default(),
    }
}

/// The environment `slot`'s lengths, `style`, resolve against: the
/// arena's, unless they read a local inset ([`env_at`]).
pub(crate) fn env_for<'a>(arena: &'a NodeArena, slot: u32, style: &StyleProps) -> Cow<'a, Env> {
    match reads_node(style) || style.mask.has(StyleId::ObjectPosition) {
        true => env_at(arena, slot),
        false => Cow::Borrowed(arena.env()),
    }
}

/// The environment `slot`'s lengths resolve against: the arena's, with the
/// local insets `slot` inherits ([`local_at`]), the custom properties its
/// lengths read ([`properties_at`]), its observations, and its query
/// containers where it reads them ([`container_at`]).
pub(crate) fn env_at(arena: &NodeArena, slot: u32) -> Cow<'_, Env> {
    env_with_containers(arena, slot, Some(slot))
}

/// The environment `slot`'s reservation lengths, `style`, resolve against:
/// [`env_for`]'s, but with the containers outside `slot`, since an owner's
/// root's reservations size its own content root (LLP 1123 D3, D16).
pub(crate) fn env_for_reservations<'a>(
    arena: &'a NodeArena,
    slot: u32,
    style: &StyleProps,
) -> Cow<'a, Env> {
    match reads_node(style) {
        true => env_with_containers(arena, slot, arena.parent(slot)),
        false => Cow::Borrowed(arena.env()),
    }
}

/// [`env_at`] with the containers from `from` outward, or the small
/// viewport's where it is `None`.
fn env_with_containers(arena: &NodeArena, slot: u32, from: Option<u32>) -> Cow<'_, Env> {
    let mut env = arena.env().clone();
    env.font_size = arena.computed_source(slot, StyleId::FontSize).font_size;
    env.properties = Some(properties_at(arena, slot, &arena.effective_style(slot)));
    env.observed = Some(arena.observations.input(slot));
    env.targets = arena.observations.targets.scope(arena, slot);
    env.segments_held = Some(segments_held(arena, slot));
    env.rtl = arena.readers.logical.contains(slot) && rtl(arena, slot);
    if arena.readers.container.contains(slot) {
        env.container = Some(match from {
            Some(from) => container_at(arena, from),
            None => env
                .screen
                .unwrap_or((env.viewport_width, env.viewport_height)),
        });
    }
    Cow::Owned(env)
}

/// The values of the custom properties `style`'s lengths read at `slot`
/// (LLP 1123 D5), each resolved where it is declared.
pub(crate) fn properties_at(arena: &NodeArena, slot: u32, style: &StyleProps) -> Resolved {
    let names = read_names(style);
    if names.is_empty() {
        return Resolved::default();
    }
    // Every declaration first, so a walk past the bound invalidates every
    // value, whatever order the rows read them in
    let mut resolver = Resolver::new(arena);
    let keys: Vec<_> = names.iter().map(|n| resolver.reach(slot, n)).collect();
    if resolver.exhausted {
        return Resolved::default();
    }
    let values = names
        .into_iter()
        .zip(keys)
        .filter_map(|(name, key)| {
            let (value, raw) = resolver.captured(&key?);
            (value.is_some() || raw).then_some((name, value, raw))
        })
        .collect();
    Resolved(values)
}

/// The custom properties `style`'s lengths read, fallbacks included.
fn read_names(style: &StyleProps) -> Vec<Arc<str>> {
    let mut names = Vec::new();
    read_names_into(style, &mut names);
    names
}

/// [`read_names`], into `out`.
pub(crate) fn read_names_into(style: &StyleProps, out: &mut Vec<Arc<str>>) {
    for id in style.mask.iter() {
        for c in calc::in_row(style.get(id)) {
            c.properties(out);
        }
    }
}

/// The most declarations one node's lengths reach: past it every value is
/// invalid, as CSS Variables 1 §3.3 has an over-long expansion.
const MAX_DECLARATIONS: usize = 1024;

/// A declaration: the node that declares a name, and the name.
pub(crate) type Key = (u32, Arc<str>);

/// Whether the values a node's lengths take depend on any of `changed`,
/// declarations whose values moved: read where each read is taken, past
/// the fallback of a property the node has, and each declaration resolved
/// where it is declared (LLP 1123 D5), its answer kept for the next node.
pub(crate) struct Depends<'a> {
    arena: &'a NodeArena,
    changed: Vec<Key>,
    /// Whether the change can make a declaration valid or invalid, as an
    /// observation that becomes unavailable can (D5, D9), where an inset
    /// cannot.
    validity: bool,
    known: std::collections::HashMap<Key, bool>,
}

impl<'a> Depends<'a> {
    pub(crate) fn new(arena: &'a NodeArena, mut changed: Vec<Key>, validity: bool) -> Self {
        changed.sort_unstable();
        Depends {
            arena,
            changed,
            validity,
            known: Default::default(),
        }
    }

    /// Whether a length of `slot` takes a value that depends on a changed
    /// declaration.
    pub(crate) fn reader(&mut self, slot: u32) -> bool {
        let style = self.arena.style(slot);
        style.mask.iter().any(|id| {
            // A text reads what its `env()` calls leave, as its row reads it
            calc::in_row(style.get(id)).any(|c| {
                c.tree(|t| self.takes(slot, t)).unwrap_or_else(|| {
                    match c.substituted(self.arena.env()) {
                        Some(Dimension::Compare(s)) => {
                            s.tree(|t| self.takes(slot, t)).unwrap_or(false)
                        }
                        _ => false,
                    }
                })
            })
        })
    }

    /// Whether `node`, read at `at`, takes a value that depends on one.
    fn takes(&mut self, at: u32, node: &Node) -> bool {
        let Node::Var(v) = node else {
            return node.children().any(|c| self.takes(at, c));
        };
        let fallback = |this: &mut Self| v.fallback.as_deref().is_some_and(|f| this.takes(at, f));
        match declaring(self.arena, at, &v.name) {
            Some(slot) => {
                let key = (slot, v.name.clone());
                self.declaration(&key) || !defined_at(self.arena, at, &v.name) && fallback(self)
            }
            None => fallback(self),
        }
    }

    /// Whether the declaration `key`'s value depends on a changed one.
    fn declaration(&mut self, key: &Key) -> bool {
        if let Some(&known) = self.known.get(key) {
            return known;
        }
        // A cycle reads as moving nothing while its walk is open
        self.known.insert(key.clone(), false);
        let reads = match self.changed.binary_search(key) {
            Ok(_) => true,
            Err(_) => {
                let own = own_declarations(self.arena, key.0);
                let tree = own.get(&key.1).and_then(calc::tree_of);
                tree.is_some_and(|t| self.takes(key.0, &t))
            }
        };
        // An invalid declaration moves nothing, its reader taking a fallback,
        // where the change cannot make it valid or invalid; an observation
        // that becomes unavailable makes a capture invalid
        let depends = reads && (self.validity || defined_at(self.arena, key.0, &key.1));
        self.known.insert(key.clone(), depends);
        depends
    }
}

/// The node that declares `name` nearest at or above `from`.
fn declaring(arena: &NodeArena, from: u32, name: &str) -> Option<u32> {
    let mut at = Some(from);
    while let Some(slot) = at {
        if own_declarations(arena, slot).get(name).is_some() {
            return Some(slot);
        }
        at = arena.parent(slot);
    }
    None
}

/// Whether the custom property `name` has a value at `slot`, read where it
/// is declared: a valid declaration at or above `slot`.
pub(crate) fn defined_at(arena: &NodeArena, slot: u32, name: &str) -> bool {
    let mut resolver = Resolver::new(arena);
    let name: Arc<str> = name.into();
    match resolver.reach(slot, &name) {
        Some(key) => resolver.value(&key).is_some(),
        None => false,
    }
}

/// Resolves custom properties where they are declared (CSS Variables 1
/// §2.3). It first finds every declaration a reader depends on, fallbacks
/// included, and the cycles among them (§2.3, by Tarjan's algorithm), whose
/// every member is invalid; then it substitutes the rest, each `var()` in a
/// declaration reading the declaring node's own values, and a capture its
/// local inset, its own observation or a native target's insets as its
/// holder reports them (LLP 1123 D5, D9).
struct Resolver<'a> {
    arena: &'a NodeArena,
    found: BTreeMap<Key, Declared>,
    /// Tarjan's stack of declarations whose component is open.
    stack: Vec<Key>,
    /// Whether the walk passed [`MAX_DECLARATIONS`].
    exhausted: bool,
}

struct Declared {
    /// Its value's tree; `None` where it holds none.
    tree: Option<Node>,
    /// Tarjan's visit index and low link.
    index: usize,
    low: usize,
    open: bool,
    cyclic: bool,
}

impl<'a> Resolver<'a> {
    fn new(arena: &'a NodeArena) -> Self {
        Resolver {
            arena,
            found: BTreeMap::new(),
            stack: Vec::new(),
            exhausted: false,
        }
    }

    /// `name`'s declaration as `from` has it, the nearest at or above it,
    /// visited with all it depends on; `None` where nothing declares it.
    fn reach(&mut self, from: u32, name: &Arc<str>) -> Option<Key> {
        let (slot, declared) = self.declaring(from, name)?;
        let key = (slot, name.clone());
        if !self.found.contains_key(&key) {
            self.visit(key.clone(), &declared);
        }
        Some(key)
    }

    fn declaring(&self, from: u32, name: &str) -> Option<(u32, Dimension)> {
        let mut at = Some(from);
        while let Some(slot) = at {
            if let RowValue::SafeAreaProperties(own) =
                self.arena.style(slot).get(StyleId::SafeAreaProperties)
            {
                if let Some(d) = own.get(name) {
                    return Some((slot, d.clone()));
                }
            }
            at = self.arena.parent(slot);
        }
        None
    }

    fn visit(&mut self, key: Key, declared: &Dimension) {
        let index = self.found.len();
        if index >= MAX_DECLARATIONS {
            self.exhausted = true;
        }
        let tree = calc::tree_of(declared);
        let mut names = Vec::new();
        if let Some(t) = &tree {
            t.names(&mut names);
        }
        self.found.insert(
            key.clone(),
            Declared {
                tree,
                index,
                low: index,
                open: true,
                cyclic: false,
            },
        );
        self.stack.push(key.clone());
        let mut low = index;
        let mut looped = false;
        for name in names {
            if self.exhausted {
                break;
            }
            let Some((slot, d)) = self.declaring(key.0, &name) else {
                continue;
            };
            let dep = (slot, name);
            looped |= dep == key;
            match self.found.get(&dep) {
                None => {
                    self.visit(dep.clone(), &d);
                    low = low.min(self.found[&dep].low);
                }
                Some(seen) if seen.open => low = low.min(seen.index),
                Some(_) => {}
            }
        }
        self.found.get_mut(&key).expect("visited").low = low;
        if low == index {
            let at = self
                .stack
                .iter()
                .rposition(|k| *k == key)
                .expect("on the stack");
            let component = self.stack.split_off(at);
            let cyclic = component.len() > 1 || looped;
            for k in component {
                let d = self.found.get_mut(&k).expect("visited");
                d.open = false;
                d.cyclic = cyclic;
            }
        }
    }

    /// A visited declaration's value, substituted where it is declared;
    /// `None` where it is invalid: in a cycle, reading an undefined
    /// environment value, or too long.
    fn value(&mut self, key: &Key) -> Option<Node> {
        self.captured(key).0
    }

    /// Whether `key`'s declaration tree reads a raw observation directly, in a fallback, or
    /// through any referenced custom property, even when the declaration is cyclic or its
    /// fallback is unused (LLP 1123 D5, "Provenance").
    fn reads_raw_key(&mut self, key: &Key, visiting: &mut Vec<Key>) -> bool {
        if visiting.contains(key) {
            return false;
        }
        if let Some((_, true)) = self.arena.readers.value(key) {
            return true;
        }
        let Some(tree) = self.found.get(key).and_then(|d| d.tree.clone()) else {
            return false;
        };
        let raw_leaf = |n: &Node| matches!(n, Node::Observe(o) if o.family.raw(&o.target));
        if tree.any(&raw_leaf) {
            return true;
        }
        visiting.push(key.clone());
        let mut names = Vec::new();
        tree.names(&mut names);
        let found = names.into_iter().any(|name| {
            self.reach(key.0, &name)
                .is_some_and(|dep| self.reads_raw_key(&dep, visiting))
        });
        visiting.pop();
        found
    }

    /// [`Self::value`], and whether it read a raw observation, itself or
    /// through a declaration it read (LLP 1123 D5, "Provenance"), which a
    /// reservation may not take.
    fn captured(&mut self, key: &Key) -> (Option<Node>, bool) {
        if self.exhausted {
            return (None, false);
        }
        if let Some(kept) = self.arena.readers.value(key) {
            return kept;
        }
        let Some(d) = self.found.get(key) else {
            return (None, false);
        };
        let tree = d.tree.clone().filter(|_| !d.cyclic);
        let mut raw = self.reads_raw_key(key, &mut Vec::new());
        let value = tree
            .and_then(|tree| {
                // A capture holds its declaring box's own observation, as the
                // solve gives it, and a native target's insets as its box's
                // owner reports them (LLP 1123 D5, D9)
                let input = self.arena.observations.input(key.0);
                let scope = self.arena.observations.targets.scope(self.arena, key.0);
                // Its `start` and `end` resolve against the declaring box's direction
                let reversed = self.arena.readers.logical.contains(key.0) && rtl(self.arena, key.0);
                let observed = |leaf: &calc::Observe| match &leaf.target {
                    crate::style::targets::Target::Box => input[leaf.component(reversed)],
                    target => {
                        let edge = leaf.side.edge(reversed) as usize;
                        (scope.as_ref()?.insets(target)).map(|i| i[edge])
                    }
                };
                // And an owner segment as its box's holder has it (D16)
                let held = segments_held(self.arena, key.0);
                let env = self.arena.env();
                let leaves = calc::Leaves {
                    observed: &observed,
                    // A declaration holds no container unit (`SafeAreaProperties::value`)
                    container: &|_| None,
                    segment: &|leaf| env.segment_held(Some(&held), leaf),
                };
                calc::substitute(&tree, &leaves, &mut |name| {
                    let dep = self.reach(key.0, name)?;
                    let (value, read) = self.captured(&dep);
                    raw |= read;
                    value
                })
            })
            .map(simplify::simplify)
            .filter(|v| !calc::undefined_in(v, self.arena.env()) && calc::within_expansion(v));
        self.arena.readers.keep(key.clone(), value.clone(), raw);
        (value, raw)
    }
}

impl NodeArena {
    /// The environment a box's lengths resolve against (LLP 1123 D9): the
    /// document's, with the box's own observations, custom properties, query
    /// containers and owner segments where its style reads them. Every reader
    /// of a box's style rows takes this, never [`NodeArena::env`].
    pub fn env_of(&self, slot: u32) -> Cow<'_, Env> {
        env_for(self, slot, &self.effective_style(slot))
    }
}

/// A box moved to another parent, created ones included, may be in another
/// owner, and below other declarations, now: what in its subtree reads a
/// custom property, a native target, a container unit or an owner segment is
/// derived again. Whether anything was.
pub(crate) fn moved(
    arena: &mut NodeArena,
    layout: &mut dyn LayoutMirror,
    slot: u32,
    touched: &mut Vec<crate::id::NodeKey>,
    receipt: &mut crate::CommitReceipt,
) -> bool {
    let readers = &arena.readers;
    // With nothing declared, a property reader takes its fallback anywhere
    let properties = !readers.properties.is_empty() && readers.declares();
    // With no owner's or session's targets, a raw reader reads none anywhere
    let targets = !readers.targets.is_empty() && arena.observations.targets.placed_any();
    // With no owner's block, a container unit reads the small viewport anywhere
    let container = !readers.container.is_empty() && arena.blocks.any_given();
    let segments = segments_differ(arena);
    if !properties && !targets && !container && !segments {
        return false;
    }
    let mut any = false;
    for s in arena.subtree(slot) {
        let reads = properties && arena.readers.properties.contains(s)
            || targets && arena.readers.targets.contains_key(&s)
            || container && arena.readers.container.contains(s)
            || segments && arena.readers.segments.contains(s);
        if reads {
            rederive(arena, layout, s, false, touched, receipt);
            // The transaction resolves the queued relative rows after its operations
            if container && arena.readers.container.contains(s) {
                queue_contained(arena, s);
            }
            any = true;
        }
    }
    any
}

/// Queue `slot`'s relative rows to be resolved again where one is in a container unit, whose
/// query containers may have moved (LLP 1123 D16); whether it was queued.
pub(crate) fn queue_contained(arena: &mut NodeArena, slot: u32) -> bool {
    let contained = (arena.style(slot).relative.iter_specs()).any(|(_, spec)| spec.is_container())
        || arena.looks(slot).iter().any(|(_, p)| {
            !p.relative.is_empty() && p.relative.iter_specs().any(|(_, spec)| spec.is_container())
        });
    if contained {
        arena.relative.invalidate(slot);
    }
    contained
}

impl Kernel {
    /// The environment `view`'s lengths resolve against: the page's, with
    /// its own observations and custom properties (LLP 1123 D5, D9). A host
    /// that resolves a row itself reads this one.
    pub fn env_of(&self, view: ViewId) -> Env {
        match self.arena.slot_of(view) {
            Some(slot) => env_at(&self.arena, slot).into_owned(),
            // A node gone (a leaving view's last style) has no observations
            None => Env {
                observed: Some([None; calc::COMPONENTS]),
                properties: Some(Default::default()),
                segments_held: Some(HeldSegments::Document),
                ..self.env()
            },
        }
    }

    /// Derive again in place the lengths of `readers`, whose readings moved, and keep each for
    /// the next layout's receipt to name ([`LayoutReceipt::restyled`]): no commit names them,
    /// and one whose frame stays is in none of a layout's other lists.
    pub(super) fn restyle_readers(&mut self, readers: &[u32]) {
        if readers.is_empty() {
            return;
        }
        let mut unmirrored = crate::layout::Unmirrored;
        let layout = self.layout.as_deref_mut().unwrap_or(&mut unmirrored);
        let mut touched = Vec::new();
        let mut receipt = crate::CommitReceipt::default();
        for &slot in readers {
            rederive(
                &mut self.arena,
                layout,
                slot,
                true,
                &mut touched,
                &mut receipt,
            );
        }
        if touched.is_empty() {
            return;
        }
        self.restyled.extend(touched);
        if let Some(r) = &mut self.region {
            r.invalidate();
        }
        // A replayed row checks its styles, not what they now resolve to
        if let Some(tree) = self.layout.as_deref_mut().and_then(|l| l.tree()) {
            tree.forget_memo();
        }
    }

    /// The live boxes under `root` restyled in place since the last receipt, each once in key
    /// order, for the receipt of `root`'s layout; keys under other roots stay pending and dead
    /// keys are dropped.
    pub(super) fn take_restyled(&mut self, root: u32) -> Vec<crate::NodeKey> {
        if self.restyled.is_empty() {
            return Vec::new();
        }
        let mut taken = Vec::new();
        let arena = &self.arena;
        self.restyled.retain(|key| match arena.resolve(*key) {
            Some(slot) if super::observe::within(arena, slot, root) => {
                taken.push(*key);
                false
            }
            Some(_) => true,
            None => false,
        });
        taken.sort_unstable();
        taken
    }
}

#[cfg(test)]
#[path = "owner_tests.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "property_tests.rs"]
mod property_tests;
