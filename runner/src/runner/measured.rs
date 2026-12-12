//! What layout made of the host's facts between two commits: each geometry row's state and the
//! geometry delivery's. A host that sets several facts in turn, one commit each, takes this
//! before each. When a later one is refused it puts the facts back in reverse, holding before
//! each the one taken before that fact was set, so the commit that restores a fact settles each
//! geometry row as it stood with that fact, a row asleep then and a list member or a child's
//! instance the return brings back included, rather than as the layout a later fact made left
//! it. Putting back a fact that no reader reads still commits, to settle a row its layout moved.
//! Once every fact is back it restores the first one taken, so the layout that returns delivers
//! no geometry. The resize and intersection observers are not rewound: they report the return
//! as the change it is from what they last reported (Resize Observer §3.4.1).
use super::geometry_facts::{Facts, RowFacts};
use super::owned::Want;
use super::{DataSource, ResourceState, Runner};
use crate::compare::equivalent_all;
use crate::held::Held;
use crate::native_geometry as facts;
use std::collections::{BTreeSet, HashMap};

/// Which row a geometry state is for, whatever index the row has when it is put back: the plan's
/// resource, and a list member's key or a child instance's path.
#[derive(Clone, PartialEq, Eq, Hash)]
struct RowId {
    site: usize,
    instance: Option<String>,
}

/// One geometry row as layout left it: its state, the delivery's record of it, and for a child's
/// instance the gate and arguments its last render recorded, which its settlement asks by.
#[derive(Clone)]
struct HeldRow {
    state: ResourceState,
    facts: RowFacts,
    want: Option<Want>,
}

/// [`Runner::measured`].
pub struct Measured {
    rows: HashMap<RowId, HeldRow>,
    facts: Facts,
}

/// [`Runner::hold_measured`]: the rows, and the geometry lists latched then, that the next
/// commit settles from.
#[derive(Clone)]
pub(super) struct Hold {
    rows: HashMap<RowId, HeldRow>,
    lists: BTreeSet<usize>,
    /// The commit being made took it: a row its settlement makes takes its held state.
    taken: bool,
}

impl<D: DataSource> Runner<D> {
    /// What layout made of the facts as they stand. Taken between commits, outside a hold.
    pub fn measured(&self) -> Measured {
        assert!(self.geometry.hold.is_none(), "measured during a hold");
        let rows = (0..self.resources.len())
            .filter(|&i| self.live_geometry_row(i))
            .filter_map(|i| {
                let state = self.resources[i].state.clone()?;
                let facts = self.geometry.row(i);
                let want = self.owned_row(i).map(|o| o.want.clone());
                Some((self.row_id(i), HeldRow { state, facts, want }))
            })
            .collect();
        Measured {
            rows,
            facts: self.geometry.clone(),
        }
    }

    /// The next commit settles each geometry row `m` holds from its state there, and reads its
    /// freshness and the lists' as they stood then, not as a later layout left them. A row whose
    /// arguments moved since is asked again, as any is. While a held row shows another state, a
    /// fact the host sets commits even when no reader reads it. `None` ends the hold, as the
    /// commit that takes it, the next hold and [`Runner::restore_measured`] do.
    pub fn hold_measured(&mut self, m: Option<&Measured>) {
        self.geometry.hold = m.map(|m| Hold {
            rows: m.rows.clone(),
            lists: m.facts.latched().clone(),
            taken: false,
        });
    }

    /// Install the held states as a commit begins, after its checkpoint, so a refusal puts back
    /// the states they replace. A child's instance takes back the gate and arguments it had then
    /// too: its render records them only after settlement, which would otherwise ask the
    /// arguments the later fact's render left against the later layout.
    pub(super) fn install_held(&mut self) {
        let Some(hold) = self.geometry.hold.as_mut() else {
            return;
        };
        assert!(!hold.taken, "a hold is taken by one commit");
        hold.taken = true;
        let lists = hold.lists.clone();
        self.geometry.hold_lists(lists);
        for i in 0..self.resources.len() {
            if self.live_geometry_row(i) {
                if let Some(row) = self.held_row(i) {
                    if let (Some(o), Some(want)) = (self.resources[i].owned.as_mut(), row.want) {
                        o.want = want;
                    }
                    self.resources[i].state = Some(row.state);
                    self.mark_member_dirty(i);
                    self.geometry.hold_row(i, &row.facts);
                }
            }
        }
    }

    /// Row `i`'s held state, for a row the commit that took the hold makes: a list member or a
    /// child's instance that a fact's return brings back settles from it, as one that stayed
    /// does.
    pub(super) fn held_state(&mut self, i: usize) -> Option<ResourceState> {
        self.geometry.hold.as_ref().filter(|h| h.taken)?;
        let row = self.held_row(i)?;
        self.geometry.hold_row(i, &row.facts);
        Some(row.state)
    }

    /// The commit that took the hold has ended, standing or not.
    pub(super) fn end_taken_hold(&mut self) {
        self.geometry.hold.take_if(|h| h.taken);
    }

    /// Whether a hold no commit has taken has a live row that shows another state than it holds:
    /// a fact put back that asks no reader again still commits, to settle it
    /// (`Runner::recommit`), as a fold that moves a box no reader of `exactViewport()` reads.
    pub(super) fn hold_moves_geometry(&self) -> bool {
        let Some(hold) = self.geometry.hold.as_ref().filter(|h| !h.taken) else {
            return false;
        };
        (0..self.resources.len())
            .filter(|&i| self.live_geometry_row(i))
            .any(|i| (hold.rows.get(&self.row_id(i))).is_some_and(|row| !self.shows(i, &row.state)))
    }

    /// End any hold and put `m`'s delivery state back, once every fact is as it was when `m` was
    /// taken, for each row as it shows `m`'s: a layout equal to `m`'s delivers no geometry, and
    /// one that differs delivers what differs. A row that shows another state, because an
    /// action moved its arguments or a commit was refused, keeps its own, so the next layout
    /// corrects it.
    pub fn restore_measured(&mut self, m: Measured) {
        self.geometry.hold = None;
        let rows = (0..self.resources.len())
            .filter(|&i| self.live_geometry_row(i))
            .filter_map(|i| Some((i, m.rows.get(&self.row_id(i))?)))
            .filter(|&(i, row)| self.shows(i, &row.state))
            .map(|(i, row)| (i, row.facts.clone()))
            .collect();
        self.geometry.put_back(m.facts, rows);
    }

    /// Whether row `i` holds a geometry fact's answer: not a list, which asks nothing itself, nor
    /// a row its instance or element left.
    fn live_geometry_row(&self, i: usize) -> bool {
        !self.is_family(i)
            && !self.settles_to_nothing(i)
            && !self.member(i).is_some_and(|m| m.gone)
            && facts::is_geometry(self.plan.str(self.resource_row(i).source))
    }

    fn row_id(&self, i: usize) -> RowId {
        let instance = match (self.member(i), self.owned_row(i)) {
            (Some(m), _) => Some(m.key.clone()),
            (None, Some(o)) => Some(o.path.clone()),
            (None, None) => None,
        };
        RowId {
            site: self.resource_site(i),
            instance,
        }
    }

    fn held_row(&self, i: usize) -> Option<HeldRow> {
        let hold = self.geometry.hold.as_ref()?;
        hold.rows.get(&self.row_id(i)).cloned()
    }

    /// Whether row `i` shows `state`: the answer it was given, kept or installed, not one
    /// asked again since.
    fn shows(&self, i: usize, state: &ResourceState) -> bool {
        self.resources[i].state.as_ref().is_some_and(|now| {
            Held::same(&now.value, &state.value)
                && equivalent_all(&now.args, &state.args)
                && (now.asleep, now.slept, now.placeholder)
                    == (state.asleep, state.slept, state.placeholder)
        })
    }
}
