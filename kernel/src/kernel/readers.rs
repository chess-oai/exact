//! The reader index (@ref LLP 1123 D9 "Cost", D5 "Captures"): which nodes
//! read what only their own environment has, so a change of an owner's
//! insets or segments, an inset override, a declaration or a content root
//! derives again the boxes whose inputs it moves, found from these sets
//! rather than from a walk of every node it might reach.
//!
//! The sets follow each node's own style. A platform default never reads a
//! local inset, a custom property or a container unit (`arena/defaults.rs`
//! builds each from the schema's metrics), so a node's effective style reads
//! one exactly where its own does.
//!
//! The index also keeps each declaration's substituted value, which every
//! reader of it shares, since a value is resolved where it is declared and
//! not where it is read (D5). They are all dropped at any change a value
//! can depend on: a declaration or an inset override, a move while any node
//! declares, an owner's insets while a capture reads them, a capture's
//! observation when the solve moves it or a content region withholds it,
//! a capture's native target or owner segment when a report changes it or
//! its box takes another holder, a capture's box's direction where it reads
//! a `start` or `end`, and the document's environment. A slot a
//! declaring node leaves keeps its values until the next node there
//! declares, which drops them.

use super::owner;
use crate::arena::NodeArena;
use crate::generated::{StyleId, StyleProps};
use crate::id::IdHasher;
use crate::sorted::SlotSet;
use crate::style::calc::{self, Node};
use crate::style::targets::Target;
use crate::style::Dimension;
use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::BuildHasherDefault;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub(crate) struct Readers {
    /// Nodes with a length that reads an author's custom property.
    pub(crate) properties: SlotSet,
    /// Nodes with a length that reads an observation, of its safe area, the
    /// keyboard or a layout region.
    pub(crate) observers: SlotSet,
    /// The components each observer reads, as
    /// [`calc::Comparison::observed_components`] gives them.
    pub(crate) observed: crate::id::IdMap<u32, crate::style::calc::Components>,
    /// Nodes with a length or a declaration that reads a native target's
    /// raw insets, and the targets each reads, each with the edges it reads
    /// as bits (LLP 1123 D9, "The native chain").
    pub(crate) targets: crate::id::IdMap<u32, Vec<(Target, u8)>>,
    /// Nodes with a length or a declaration that reads an owner segment (LLP
    /// 1123 D16), which a report of its holder's segments moves.
    pub(crate) segments: SlotSet,
    /// Nodes with a length or a declaration that reads an observation's
    /// `start` or `end` (LLP 1123 D9), which resolve against the node's
    /// direction: only their environments carry it.
    pub(crate) logical: SlotSet,
    /// Nodes with a length that reads a container unit (LLP 1123 D16), which
    /// a content root they read moves (`block::clear_block`).
    pub(crate) container: SlotSet,
    /// Nodes that declare a custom property.
    declaring: SlotSet,
    /// Nodes that declare one whose value reads the node's own observation
    /// (LLP 1123 D5): captures that the readers' solve measures, as it
    /// measures a length that reads one.
    observing: SlotSet,
    /// Each declaration's value, by its node and name, as
    /// [`owner::properties_at`] substitutes it, `None` where it is invalid, and
    /// whether it read a raw observation.
    values: RefCell<HashMap<owner::Key, (Option<Node>, bool)>>,
}

impl Readers {
    /// Record what `slot`'s own style, now `style` and before `old`, reads
    /// and declares, together with its state looks' container-unit reads.
    pub(crate) fn update(
        &mut self,
        slot: u32,
        old: &StyleProps,
        style: &StyleProps,
        looks: &[(u8, StyleProps)],
    ) {
        let differs = |id| {
            old.mask.has(id) != style.mask.has(id)
                || style.mask.has(id) && old.get(id) != style.get(id)
        };
        if differs(StyleId::SafeAreaProperties) {
            self.invalidate();
        }
        let (mut properties, mut container, mut observes) = (false, false, 0);
        let (mut targets, mut segments, mut logical) = (Vec::new(), false, false);
        for id in style.mask.intersect(owner::calc_rows()).iter() {
            let row = style.get(id);
            container |= calc::reads_plain_container(&row);
            for c in calc::in_row(row) {
                properties |= c.reads_custom();
                container |= c.reads_container();
                observes |= c.observed_components();
                targets.extend(c.targets_read());
                segments |= c.reads_segment();
                logical |= c.reads_logical();
            }
        }
        // A relative row's container unit reads the box's query containers too (LLP 1123 D16)
        if !style.relative.is_empty() {
            container |= style
                .relative
                .iter_specs()
                .any(|(_, spec)| spec.is_container());
        }
        container |= looks_read_container(looks);
        let (declaring, capture_components) = if style.mask.has(StyleId::SafeAreaProperties) {
            let own = owner::declarations(style);
            // A capture of a native target's insets reads them where it is declared
            targets.extend(own.iter().flat_map(|(_, value)| capture_targets(value)));
            segments |= own.iter().any(|(_, value)| reads_segment(value));
            logical |= own.iter().any(|(_, value)| reads_logical(value));
            let capture_components = own
                .iter()
                .fold(0, |c, (_, value)| c | observed_components(value));
            let declaring = own.iter().next().is_some();
            (declaring, capture_components)
        } else {
            (false, 0)
        };
        observes |= capture_components;
        put(&mut self.segments, slot, segments);
        put(&mut self.logical, slot, logical);
        put(&mut self.properties, slot, properties);
        put(&mut self.container, slot, container);
        put(&mut self.observers, slot, observes != 0);
        match observes {
            0 => {
                if !self.observed.is_empty() {
                    self.observed.remove(&slot);
                }
            }
            components => {
                self.observed.insert(slot, components);
            }
        };
        match targets.is_empty() {
            true => {
                if !self.targets.is_empty() {
                    self.targets.remove(&slot);
                }
            }
            false => {
                self.targets.insert(slot, merged(targets));
            }
        };
        put(&mut self.declaring, slot, declaring);
        put(&mut self.observing, slot, capture_components != 0);
    }

    /// Update `slot`'s container-reader membership after its state looks change.
    pub(crate) fn update_looks(
        &mut self,
        slot: u32,
        style: &StyleProps,
        looks: &[(u8, StyleProps)],
    ) {
        let container = style_reads_container(style) || looks_read_container(looks);
        put(&mut self.container, slot, container);
    }

    pub(crate) fn forget(&mut self, slot: u32) {
        for set in [
            &mut self.properties,
            &mut self.container,
            &mut self.observers,
            &mut self.declaring,
            &mut self.observing,
            &mut self.segments,
            &mut self.logical,
        ] {
            set.remove(slot);
        }
        if !self.observed.is_empty() {
            self.observed.remove(&slot);
        }
        if !self.targets.is_empty() {
            self.targets.remove(&slot);
        }
    }

    pub(crate) fn clear(&mut self) {
        *self = Readers::default();
    }

    /// Whether any node declares a custom property.
    pub(crate) fn declares(&self) -> bool {
        !self.declaring.is_empty()
    }

    /// A move: which declaration a name reads at a node can change.
    pub(crate) fn moved(&mut self) {
        if !self.declaring.is_empty() {
            self.invalidate();
        }
    }

    /// The nodes to derive again after the solve, or a content region, gave
    /// the readers `moved` new inputs: below each of `moved` that captures an
    /// observation, each node whose lengths take a value that depends on a
    /// declaration of the capture that reads one ([`owner::Depends`]). Drops
    /// every kept value when any of `moved` is such a capture.
    pub(crate) fn captured(arena: &mut NodeArena, moved: &[u32]) -> Vec<u32> {
        let readers = &arena.readers;
        let captures: Vec<u32> = (moved.iter().copied())
            .filter(|&s| readers.observing.contains(s))
            .collect();
        dependents(arena, captures, |value| observed_components(value) != 0)
    }

    /// The nodes to derive again after a report or a holder change moved what
    /// the readers `readers` read of native targets or owner segments (LLP
    /// 1123 D9, D16): below each of them whose declarations capture one, each
    /// node whose lengths take a value that depends on such a declaration, as
    /// [`Self::captured`] gives an observation's.
    pub(crate) fn captured_targets(arena: &mut NodeArena, readers: &[u32]) -> Vec<u32> {
        let reads = |value: &Dimension| !capture_targets(value).is_empty() || reads_segment(value);
        let captures: Vec<u32> = (readers.iter().copied())
            .filter(|&s| {
                owner::own_declarations(arena, s)
                    .iter()
                    .any(|(_, v)| reads(v))
            })
            .collect();
        dependents(arena, captures, reads)
    }

    /// The nodes to derive again after `slot`'s direction changed: below it,
    /// each node whose lengths take a value that depends on one of its
    /// declarations that reads a `start` or `end` (LLP 1123 D9).
    pub(crate) fn captured_logical(arena: &mut NodeArena, slot: u32) -> Vec<u32> {
        let own = owner::own_declarations(arena, slot);
        let reads = own.iter().any(|(_, value)| reads_logical(value));
        dependents(
            arena,
            reads.then_some(slot).into_iter().collect(),
            reads_logical,
        )
    }

    /// Drop every kept value.
    pub(crate) fn invalidate(&mut self) {
        self.values.get_mut().clear();
    }

    /// The kept value of a declaration and whether it read a raw observation;
    /// `None` where none is kept.
    pub(crate) fn value(&self, key: &owner::Key) -> Option<(Option<Node>, bool)> {
        self.values.borrow().get(key).cloned()
    }

    pub(crate) fn keep(&self, key: owner::Key, value: Option<Node>, raw: bool) {
        self.values.borrow_mut().insert(key, (value, raw));
    }
}

/// Below each of `captures`, each node whose lengths take a value that depends
/// on one of its declarations whose value `reads` ([`owner::Depends`]); every
/// kept value is dropped when there is a capture.
fn dependents(
    arena: &mut NodeArena,
    captures: Vec<u32>,
    reads: impl Fn(&Dimension) -> bool,
) -> Vec<u32> {
    if captures.is_empty() {
        return Vec::new();
    }
    arena.readers.invalidate();
    let arena = &*arena;
    let mut out = Vec::new();
    for capture in captures {
        let own = owner::own_declarations(arena, capture);
        let changed: Vec<owner::Key> = (own.iter())
            .filter(|(_, value)| reads(value))
            .map(|(name, _)| (capture, name.into()))
            .collect();
        let mut depends = owner::Depends::new(arena, changed, true);
        let readers = below(arena, capture, &arena.readers.properties);
        out.extend(readers.into_iter().filter(|&s| depends.reader(s)));
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn put(set: &mut SlotSet, slot: u32, member: bool) {
    match member {
        true => set.insert(slot),
        false => set.remove(slot),
    };
}

/// Whether a declaration's value reads an owner segment.
fn reads_segment(value: &Dimension) -> bool {
    matches!(value, Dimension::Compare(c) if c.reads_segment())
}

/// Whether a declaration's value reads an observation's `start` or `end`.
fn reads_logical(value: &Dimension) -> bool {
    matches!(value, Dimension::Compare(c) if c.reads_logical())
}

/// The native targets a declaration's value reads.
fn capture_targets(value: &Dimension) -> Vec<(crate::style::targets::Target, u8)> {
    match value {
        Dimension::Compare(c) => c.targets_read(),
        _ => Vec::new(),
    }
}

/// The components of its node's own observations a declared value reads
/// (LLP 1123 D5): a capture of them.
fn observed_components(value: &Dimension) -> crate::style::calc::Components {
    match value {
        Dimension::Compare(c) => c.observed_components(),
        _ => 0,
    }
}

/// `read`, each target once, its edges merged.
fn merged(mut read: Vec<(Target, u8)>) -> Vec<(Target, u8)> {
    read.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut out: Vec<(Target, u8)> = Vec::with_capacity(read.len());
    for (target, edges) in read {
        match out.last_mut() {
            Some((last, merged)) if *last == target => *merged |= edges,
            _ => out.push((target, edges)),
        }
    }
    out
}

/// The nodes in `top`'s subtree whose lengths read a container unit, which a
/// change to `top`'s content root moves.
pub(crate) fn container_readers(arena: &NodeArena, top: u32) -> Vec<u32> {
    match arena.readers.container.is_empty() {
        true => Vec::new(),
        false => below(arena, top, &arena.readers.container),
    }
}

/// The members of `set` in `top`'s subtree: walking down, past no more than
/// two nodes for each member, else checking each member's ancestors.
fn below(arena: &NodeArena, top: u32, set: &SlotSet) -> Vec<u32> {
    let budget = 2 * set.len() + 1;
    match walk_down(arena, top, budget, |_| true) {
        Some(nodes) => nodes.into_iter().filter(|&s| set.contains(s)).collect(),
        None => (set.iter())
            .filter(|&s| in_subtree(arena, top, s))
            .collect(),
    }
}

/// The nodes of `top`'s subtree, `top` first, that `enter` lets the walk
/// into; `None` past `budget` nodes.
pub(crate) fn walk_down(
    arena: &NodeArena,
    top: u32,
    mut budget: usize,
    enter: impl Fn(u32) -> bool,
) -> Option<Vec<u32>> {
    budget = budget.checked_sub(1)?;
    let (mut out, mut stack) = (Vec::new(), vec![top]);
    while let Some(s) = stack.pop() {
        out.push(s);
        for &c in arena.children(s) {
            if arena.parent(c) != Some(s) {
                continue;
            }
            budget = budget.checked_sub(1)?;
            if enter(c) {
                stack.push(c);
            }
        }
    }
    Some(out)
}

/// Whether `slot` is in `top`'s subtree.
fn in_subtree(arena: &NodeArena, top: u32, slot: u32) -> bool {
    let mut at = Some(slot);
    while let Some(s) = at {
        if s == top {
            return true;
        }
        at = arena.parent(s);
    }
    false
}

/// The property readers in `slot`'s subtree whose values change when the
/// names `changed` change there: each that reads a changed name. A nearer
/// declaration stops a name unless its value reads another changed name.
///
/// A walk down from `slot` finds them where the change stays near it: in a
/// small subtree, or one whose nodes declare the names again. It stops past
/// two nodes for each property reader, about what walking up from each
/// costs, and then the walk up from each finds them, at a cost of their
/// number times their depth however far the change reaches.
pub(crate) fn of_declarations(arena: &NodeArena, slot: u32, changed: Vec<Arc<str>>) -> Vec<u32> {
    declared_at(arena, slot, &changed).find(arena)
}

/// The changes below `slot` when the names `changed` change there.
fn declared_at(arena: &NodeArena, slot: u32, changed: &[Arc<str>]) -> Changes {
    let own = owner::own_declarations(arena, slot);
    Changes::new(slot, owner::reaching(&own, changed, true))
}

/// The names whose values change at each node of `top`'s subtree: those
/// that change at `top`, carried down through the declaring nodes below
/// it. Walking up from a reader, each declaring node's names are kept for
/// the readers below it.
struct Changes {
    top: u32,
    /// The names that change at `top`.
    at_top: Rc<[Arc<str>]>,
    memo: HashMap<u32, Rc<[Arc<str>]>, BuildHasherDefault<IdHasher>>,
    /// One empty list of names, which every node no change reaches shares.
    no_names: Rc<[Arc<str>]>,
    /// The declaring nodes between a reader and `top`, nearest first.
    path: Vec<u32>,
    /// The names a reader reads.
    read: Vec<Arc<str>>,
}

impl Changes {
    fn new(top: u32, at_top: Vec<Arc<str>>) -> Self {
        Changes {
            top,
            at_top: at_top.into(),
            memo: HashMap::default(),
            no_names: Rc::from([]),
            path: Vec::new(),
            read: Vec::new(),
        }
    }

    /// The readers of a changed name below `top`. A walk down finds them
    /// where the change stays near `top`; it stops past two nodes for each
    /// property reader, about what walking up from each costs, and then the
    /// walk up from each finds them, at a cost of their number times their
    /// depth however far the change reaches.
    fn find(&mut self, arena: &NodeArena) -> Vec<u32> {
        let budget = 2 * arena.readers.properties.len() + 1;
        self.down(arena, budget).unwrap_or_else(|| self.up(arena))
    }

    /// The readers of a changed name below `top`, walking down; `None` past
    /// `budget` nodes, each child counted before its declarations are read.
    fn down(&mut self, arena: &NodeArena, mut budget: usize) -> Option<Vec<u32>> {
        let readers = &arena.readers;
        budget = budget.checked_sub(1)?;
        let mut out = Vec::new();
        let mut stack = vec![(self.top, self.at_top.clone())];
        while let Some((s, names)) = stack.pop() {
            if readers.properties.contains(s) && self.reads(arena, s, &names) {
                out.push(s);
            }
            for &c in arena.children(s) {
                if arena.parent(c) != Some(s) {
                    continue;
                }
                budget = budget.checked_sub(1)?;
                let names = match readers.declaring.contains(c) {
                    true => self.shared(owner::reaching(
                        &owner::own_declarations(arena, c),
                        &names,
                        false,
                    )),
                    false => names.clone(),
                };
                if !names.is_empty() {
                    stack.push((c, names));
                }
            }
        }
        Some(out)
    }

    /// The readers of a changed name below `top`, walking up from each
    /// property reader.
    fn up(&mut self, arena: &NodeArena) -> Vec<u32> {
        (arena.readers.properties.iter())
            .filter(|&s| self.read_at(arena, s))
            .collect()
    }

    /// Whether a length of `slot` reads a name whose value changes there.
    fn read_at(&mut self, arena: &NodeArena, slot: u32) -> bool {
        let Some(changed) = self.at(arena, slot).filter(|c| !c.is_empty()) else {
            return false;
        };
        self.reads(arena, slot, &changed)
    }

    fn shared(&self, names: Vec<Arc<str>>) -> Rc<[Arc<str>]> {
        match names.is_empty() {
            true => self.no_names.clone(),
            false => names.into(),
        }
    }

    /// Whether a length of `slot` reads one of `names`.
    fn reads(&mut self, arena: &NodeArena, slot: u32, names: &[Arc<str>]) -> bool {
        self.read.clear();
        owner::read_names_into(arena.style(slot), &mut self.read);
        self.read.iter().any(|n| names.contains(n))
    }

    /// The names that change at `slot`; `None` where it is not in `top`'s
    /// subtree.
    fn at(&mut self, arena: &NodeArena, slot: u32) -> Option<Rc<[Arc<str>]>> {
        self.path.clear();
        let mut at = Some(slot);
        let mut names = loop {
            let s = at?;
            if s == self.top {
                break self.at_top.clone();
            }
            // Only a declaring node changes the names, so only one is kept
            if arena.readers.declaring.contains(s) {
                if let Some(known) = self.memo.get(&s) {
                    break known.clone();
                }
                self.path.push(s);
            }
            at = arena.parent(s);
        };
        for i in (0..self.path.len()).rev() {
            let s = self.path[i];
            let own = owner::own_declarations(arena, s);
            names = self.shared(owner::reaching(&own, &names, false));
            self.memo.insert(s, names.clone());
        }
        Some(names)
    }
}

fn style_reads_container(style: &StyleProps) -> bool {
    for id in style.mask.intersect(owner::calc_rows()).iter() {
        let row = style.get(id);
        if calc::reads_plain_container(&row) || calc::in_row(row).any(|c| c.reads_container()) {
            return true;
        }
    }
    !style.relative.is_empty()
        && style
            .relative
            .iter_specs()
            .any(|(_, spec)| spec.is_container())
}

fn looks_read_container(looks: &[(u8, StyleProps)]) -> bool {
    looks.iter().any(|(_, p)| {
        !p.relative.is_empty() && p.relative.iter_specs().any(|(_, spec)| spec.is_container())
    })
}

#[cfg(test)]
#[path = "readers_tests.rs"]
mod tests;
