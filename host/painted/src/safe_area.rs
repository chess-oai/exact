//! @ref LLP 1123 D13, D14 — what the painted hosts' executors hold of the safe area, per node. A box's reach grows
//! its surface (its background, border and the clip it puts on its children) and the frame that takes its hits past
//! its laid-out border box, its layout, its children and what reads its geometry staying where they are. A scroller's
//! claim is its reach, which grows its scrollport and the frame that takes its hits while its decoration keeps its box,
//! and D14's content insets, which widen its scroll range; CSS `scrollTop` and `scrollLeft` stay the offsets the
//! presenter keeps. `Presenter::sync_reach` sets them from the kernel's `Kernel::box_reach` and
//! `Kernel::all_scroll_terms` after each layout.
use exact_kernel::{Kernel, NodeKey, ViewId};
use std::collections::HashMap;

/// A scroller's claim (D13, D14): how far its scrollport reaches past its laid-out box, its
/// content insets (each top right bottom left in points), and its D14 `pinned_depth` for focus
/// reveals. Its displacement and range follow (`ScrollClaim::displacement`, `ScrollBounds`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct ScrollClaim {
    pub(crate) reach: [f32; 4],
    pub(crate) insets: [f32; 4],
    pub(crate) pinned_depth: f32,
}

impl ScrollClaim {
    /// How far the scroller's content is moved at CSS offset `(left, top)`: the offset plus the net leading
    /// displacement `(reach - inset)`, matching the reader's `offset + claim`.
    pub(crate) fn displacement(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let ([top, _, _, left], [inset_top, _, _, inset_left]) = (self.reach, self.insets);
        (x + (left - inset_left), y + (top - inset_top))
    }

    /// The CSS offset whose displacement is `(x, y)`.
    pub(crate) fn offset(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let ([top, _, _, left], [inset_top, _, _, inset_left]) = (self.reach, self.insets);
        (x - (left - inset_left), y - (top - inset_top))
    }

    /// How much longer the range is on each axis, x then y: the insets on its two edges less the reach there.
    pub(crate) fn range_change(&self) -> (f32, f32) {
        let ([t, r, b, l], [it, ir, ib, il]) = (self.reach, self.insets);
        (il + ir - l - r, it + ib - t - b)
    }
}

/// Each reaching box's reach and each scroller's claim, by its node.
#[derive(Debug, Default)]
pub(crate) struct SafeArea {
    reach: HashMap<NodeKey, [f32; 4]>,
    scrollers: HashMap<NodeKey, ScrollClaim>,
    extension: HashMap<NodeKey, [f32; 4]>,
    /// Moves on with each change, so a still frame, which nothing else of this moves, is no longer still.
    generation: u64,
    /// The boxes the owners' allocations lie in, each with how far scrolling moved what lies in it when their updates
    /// were last sent (`Presenter::shown_scroll`), which a scroll compares to send them again (LLP 1123 D2).
    pub(crate) owner_anchors: Vec<(ViewId, (f32, f32))>,
    /// The owners' updates, reach and claims are being settled (`Presenter::refresh_owner_updates`,
    /// `Presenter::sync_reach`); a scroll's refresh asked for meanwhile, which a claim's clamp can publish, waits in
    /// `settle_again` for the settlement to end.
    pub(crate) settling: bool,
    pub(crate) settle_again: bool,
    /// Snapshot of the shell state and accepted owner updates from the last `apply_owner_updates`,
    /// so `Host::project_bars` can apply stable non-fitted sheet band changes before commit layout.
    pub(crate) owner_snapshot: Option<OwnerSnapshot>,
}

/// Per-route metadata captured alongside an accepted `OwnerUpdate` in `apply_owner_updates`.
#[derive(Debug, Clone)]
pub(crate) struct SettledRoute {
    pub(crate) update: exact_kernel::OwnerUpdate,
    pub(crate) bar_shape: Option<bool>,
    pub(crate) sheet: Option<crate::navigation::SheetModal>,
    pub(crate) band: [f32; 4],
}

pub(crate) type OwnerRooms = (Option<(f32, f32, f32)>, f32, (f32, f32));

/// Shell geometry and per-route metadata captured when `apply_owner_updates` last settled owners.
#[derive(Debug, Clone)]
pub(crate) struct OwnerSnapshot {
    pub(crate) rooms: OwnerRooms,
    pub(crate) tabs_shown: bool,
    pub(crate) window_safe: Option<[f32; 4]>,
    pub(crate) env_safe: [f32; 4],
    pub(crate) viewport: (f32, f32),
    pub(crate) routes: HashMap<NodeKey, SettledRoute>,
}

impl SafeArea {
    /// How far the box `key` reaches past its border box on each edge; 0 on each for one that does not.
    pub(crate) fn reach(&self, key: NodeKey) -> [f32; 4] {
        self.reach.get(&key).copied().unwrap_or_default()
    }

    /// Set or clear (`None`, or 0 on each edge) the box `key`'s reach; whether it changed. Each call drops the reach
    /// of every box no longer live, which a node's reach goes with.
    pub(crate) fn set_reach(
        &mut self,
        kernel: &Kernel,
        key: NodeKey,
        reach: Option<[f32; 4]>,
    ) -> bool {
        let before = self.reach.len();
        self.reach.retain(|k, _| kernel.node_by_key(*k).is_some());
        let dropped = self.reach.len() != before;
        let changed = self.set_reach_live(key, reach);
        if dropped && !changed {
            self.generation += 1;
        }
        changed
    }

    /// [`Self::set_reach`] without rescanning the map for dead keys (caller pruned dead keys once).
    pub(crate) fn set_reach_live(&mut self, key: NodeKey, reach: Option<[f32; 4]>) -> bool {
        let reach =
            reach.filter(|r| *r != [0.0; 4] && r.iter().all(|v| v.is_finite() && *v >= 0.0));
        let changed = match reach {
            Some(r) => self.reach.insert(key, r) != Some(r),
            None => self.reach.remove(&key).is_some(),
        };
        self.generation += u64::from(changed);
        changed
    }

    /// The box `key`'s reach, its claim for a claimed scroller, and its colour-only extension.
    pub(crate) fn of(&self, key: NodeKey) -> ([f32; 4], Option<ScrollClaim>, [f32; 4]) {
        let extension = self.extension.get(&key).copied().unwrap_or_default();
        (self.reach(key), self.scroll_claim(key), extension)
    }

    /// Set or clear (`None`, or 0 on each edge) how far the box `key`'s colour-only extension reaches past its border
    /// box; whether it changed. As `set_reach`, each call drops those of boxes no longer live.
    pub(crate) fn set_extension(
        &mut self,
        kernel: &Kernel,
        key: NodeKey,
        extension: Option<[f32; 4]>,
    ) -> bool {
        let before = self.extension.len();
        self.extension
            .retain(|k, _| kernel.node_by_key(*k).is_some());
        let dropped = self.extension.len() != before;
        let changed = self.set_extension_live(key, extension);
        if dropped && !changed {
            self.generation += 1;
        }
        changed
    }

    /// [`Self::set_extension`] without rescanning the map for dead keys (caller pruned dead keys once).
    pub(crate) fn set_extension_live(&mut self, key: NodeKey, extension: Option<[f32; 4]>) -> bool {
        let extension =
            extension.filter(|e| *e != [0.0; 4] && e.iter().all(|v| v.is_finite() && *v >= 0.0));
        let changed = match extension {
            Some(e) => self.extension.insert(key, e) != Some(e),
            None => self.extension.remove(&key).is_some(),
        };
        self.generation += u64::from(changed);
        changed
    }

    /// The scroller `key`'s claim, while it has one.
    pub(crate) fn scroll_claim(&self, key: NodeKey) -> Option<ScrollClaim> {
        self.scrollers.get(&key).copied()
    }

    /// Each claimed scroller and its claim.
    pub(crate) fn scroll_claims(&self) -> impl Iterator<Item = (NodeKey, ScrollClaim)> + '_ {
        self.scrollers.iter().map(|(k, c)| (*k, *c))
    }

    /// Set or release (`None`, or 0 on each edge of its reach and its insets) the scroller `key`'s claim; whether it
    /// changed. As `set_reach`, each call drops the claims of scrollers no longer live.
    pub(crate) fn set_scroll_claim(
        &mut self,
        kernel: &Kernel,
        key: NodeKey,
        claim: Option<ScrollClaim>,
    ) -> bool {
        let before = self.scrollers.len();
        self.scrollers
            .retain(|k, _| kernel.node_by_key(*k).is_some());
        let dropped = self.scrollers.len() != before;
        let changed = self.set_scroll_claim_live(key, claim);
        if dropped && !changed {
            self.generation += 1;
        }
        changed
    }

    /// [`Self::set_scroll_claim`] without rescanning the map for dead keys (caller pruned dead keys once).
    pub(crate) fn set_scroll_claim_live(
        &mut self,
        key: NodeKey,
        claim: Option<ScrollClaim>,
    ) -> bool {
        let finite = |c: &ScrollClaim| {
            c.reach.iter().chain(&c.insets).all(|v| v.is_finite())
                && c.pinned_depth.is_finite()
                && c.pinned_depth >= 0.0
        };
        let moves = |c: &ScrollClaim| {
            c.reach.iter().chain(&c.insets).any(|v| *v != 0.0) || c.pinned_depth > 0.0
        };
        let claim = claim.filter(|c| finite(c) && c.reach.iter().all(|v| *v >= 0.0) && moves(c));
        let changed = match claim {
            Some(c) => self.scrollers.insert(key, c) != Some(c),
            None => self.scrollers.remove(&key).is_some(),
        };
        self.generation += u64::from(changed);
        changed
    }

    /// Keys currently holding a non-zero box reach, colour-only extension, or scroll claim.
    pub(crate) fn reach_keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.reach.keys().copied()
    }

    pub(crate) fn extension_keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.extension.keys().copied()
    }

    pub(crate) fn scroll_keys(&self) -> impl Iterator<Item = NodeKey> + '_ {
        self.scrollers.keys().copied()
    }

    pub(crate) fn has_reach(&self) -> bool {
        !self.reach.is_empty()
    }

    pub(crate) fn has_extension(&self) -> bool {
        !self.extension.is_empty()
    }

    pub(crate) fn has_scrollers(&self) -> bool {
        !self.scrollers.is_empty()
    }

    /// Drop entries whose nodes are no longer live; whether any were dropped.
    pub(crate) fn prune_dead(&mut self, kernel: &Kernel) -> bool {
        let before = self.reach.len() + self.extension.len() + self.scrollers.len();
        self.reach.retain(|k, _| kernel.node_by_key(*k).is_some());
        self.extension
            .retain(|k, _| kernel.node_by_key(*k).is_some());
        self.scrollers
            .retain(|k, _| kernel.node_by_key(*k).is_some());
        let dropped = self.reach.len() + self.extension.len() + self.scrollers.len() != before;
        self.generation += u64::from(dropped);
        dropped
    }

    /// Drop the reach and the claims of the views `renewed`, which a commit made new (LLP 1078).
    pub(crate) fn renewed(&mut self, kernel: &Kernel, renewed: &[ViewId]) {
        for key in renewed
            .iter()
            .filter_map(|id| kernel.node(*id))
            .map(|n| n.key)
        {
            let dropped = self.reach.remove(&key).is_some()
                | self.scrollers.remove(&key).is_some()
                | self.extension.remove(&key).is_some();
            self.generation += u64::from(dropped);
        }
    }

    /// Record that a layout restyled one or more boxes in place (`LayoutReceipt::restyled`), so
    /// a still frame painted before it is no longer reused without repainting.
    pub(crate) fn note_restyled(&mut self) {
        self.generation += 1;
    }

    /// What a still frame and scroll-metrics sync key this on.
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }
}
