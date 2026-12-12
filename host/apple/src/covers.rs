//! What a native container covers of a box (LLP 1075.003 §3.5): the iOS
//! navigation and tab containers report their bars over a route, and the
//! header a bar replaces; one layout for all of a turn's reports. And the
//! containing block a native container gives a subtree it shows in a view
//! of its own (LLP 1115.002 D8.2): a split's pane, a sheet, and where it
//! shows that subtree's root when it does not lift it to the top layer (a
//! stack's route, LLP 1123 D2), which only the runner's geometry reads.
//! And the margins UIKit's own list gives a grouped list's cards and cells,
//! and which split placeholders a pane shows (LLP 1116.006 D2). And the
//! size a person dragged a box's `resize` grip to (`Runner::resize_box`).
//! And how a split shows each column's route against its stack's top (LLP
//! 1127 D8), which the runner's liveness reads.

use super::Host;
use exact_kernel::style::targets::NativeTarget;
use exact_kernel::{
    BlockMeasure, BlockShown, GroupedMargins, HostBlock, HostCover, KernelError, LayoutError,
    ViewId,
};
use exact_runner::DataSource;

/// Border-box placement, block and flip state for a block-`anchor()` popover
/// (`Host::place_anchor_popover`, LLP 1021 D2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnchorPlacement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub block: HostBlock,
    pub flipped: bool,
}

/// A host's restyle of a box under the claims' layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Restyle {
    /// Show (`true`) or hide a split's own placeholder
    /// (`Runner::show_split_placeholder`).
    Placeholder(bool),
    /// The border box's width and height a person dragged its `resize`
    /// grip to; `None` keeps an axis (`Runner::resize_box`).
    Size([Option<f32>; 2]),
    /// The track of a native table header. Clearing it restores automatic sizing.
    TableColumn(Option<f32>),
}

/// What a call reports of content owners and native targets beside its
/// blocks (LLP 1123 D2, D9).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OwnerReports {
    /// Content owners' updates, each by its root's view.
    pub updates: Vec<(ViewId, exact_kernel::OwnerUpdate)>,
    /// Targets native code registered by name, `None` disposing of one
    /// (D9, "Registration").
    pub registrations: Vec<(String, Option<NativeTarget>)>,
    /// Given blocks a navigation bar shows as its items, or no longer does
    /// (LLP 1141.004 D3, `Kernel::set_bar_item`).
    pub bar_items: Vec<(ViewId, bool)>,
    /// The left and right widths of navigation chrome beside a route (LLP 1123 D9).
    pub side_bars: Vec<(ViewId, [f32; 2])>,
    /// The session's updates (LLP 1123 D2), of which a call carries at most one.
    pub sessions: Vec<exact_kernel::SessionUpdate>,
    /// Fitted owners whose last transaction ended unsettled (`true`) or settled (`false`) (D7).
    pub fit_unsettled: Vec<(ViewId, bool)>,
    /// Finished fitted transactions whose carried inputs the publication adopts (`true`) or
    /// discards (`false`) (D7).
    pub fit_adopts: Vec<(ViewId, bool)>,
}

impl<D: DataSource> Host<D> {
    /// Several boxes' covers (`None` clears one) under one layout. A refusal
    /// for one view (it is gone) leaves the others set and is the batch's
    /// error.
    pub fn set_covers(&mut self, covers: &[(ViewId, Option<HostCover>)]) -> String {
        self.set_claims(
            covers,
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            OwnerReports::default(),
        )
    }

    /// What UIKit covers of list `view`'s port at its start and end
    /// (`Runner::set_list_covered`). Nothing is laid out or sent.
    pub fn set_list_covered(&mut self, view: ViewId, covered: [f64; 2]) {
        self.runner.set_list_covered(view, covered);
    }

    /// The kernel's layout stamp folded to one number (`Kernel::layout_stamp`):
    /// a measure kept while it stands is the one the kernel would answer.
    pub fn layout_stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.runner.kernel().layout_stamp().hash(&mut h);
        h.finish()
    }

    /// What `view`'s subtree would measure in `block` (`Kernel::measure_block`):
    /// no layout of the page, no batch; `None` when refused.
    pub fn measure_block(&mut self, view: ViewId, block: HostBlock) -> Option<BlockMeasure> {
        self.runner.count_kernel_layout();
        self.runner.kernel_mut().measure_block(view, block).ok()
    }

    /// Place a block-`anchor()` popover card (`anchor::place` +
    /// `Kernel::viewport_origin_measured`, LLP 1021 D2) against `source` in
    /// `viewport` without mutating the kernel's committed block state.
    pub fn place_anchor_popover(
        &mut self,
        view: ViewId,
        source: Option<(f32, f32, f32, f32)>,
        viewport: (f32, f32),
        flipped: bool,
    ) -> Option<AnchorPlacement> {
        let (style, env) = {
            let k = self.runner.kernel();
            if !k.is_top_layer(view) {
                return None;
            }
            let node = k.node(view)?;
            (node.style.clone(), k.env_of(view))
        };
        if !exact_kernel::position_try::anchor::card_form(&style, &env) {
            return None;
        }
        let mut measured: Vec<(HostBlock, BlockMeasure)> = Vec::with_capacity(2);
        let placed = exact_kernel::position_try::anchor::place(
            &style,
            &env,
            source,
            viewport,
            flipped,
            |block| {
                let measure = self
                    .runner
                    .kernel()
                    .laid_block_measure(view, block)
                    .or_else(|| self.measure_block(view, block))
                    .ok_or(())?;
                measured.push((block, measure));
                Ok::<_, ()>(measure)
            },
        )
        .ok()??;
        let m = measured
            .iter()
            .rev()
            .find(|(b, _)| *b == placed.block)
            .map(|(_, m)| *m)?;
        let (x, _) = self
            .runner
            .kernel()
            .viewport_origin_measured(view, viewport, m.border, m.margin)?;
        Some(AnchorPlacement {
            x,
            y: placed.y,
            width: m.border.0,
            height: m.border.1,
            block: placed.block,
            flipped: placed.flipped,
        })
    }

    /// One candidate step of a multi-sample fitted transaction (`Kernel::step_owner_fit`, LLP 1123 D7).
    pub fn step_owner_fit(
        &mut self,
        view: ViewId,
        x: f32,
        most: f32,
        shown_fitted: bool,
        reset: bool,
        candidate: exact_kernel::FitCandidate,
    ) -> Option<exact_kernel::FitStep> {
        if reset {
            self.fit_states.remove(&view);
            self.fit_carries.remove(&view);
        }
        let mut state = self.fit_states.remove(&view).unwrap_or_default();
        let limits = exact_kernel::FitLimits {
            seed: x,
            most,
            pixel: 1.0,
            invariant: false,
        };
        let step = self.runner.kernel_mut().step_owner_fit(
            view,
            x,
            limits,
            shown_fitted,
            candidate,
            &mut state,
        );
        match step {
            Ok(step) => {
                if !step.fast_hit {
                    self.runner.count_kernel_layout();
                }
                if step.done {
                    if !step.carry.is_empty() {
                        self.fit_carries.insert(view, step.carry.clone());
                    } else {
                        self.fit_carries.remove(&view);
                    }
                } else {
                    self.fit_states.insert(view, state);
                    self.fit_carries.remove(&view);
                }
                Some(step)
            }
            Err(err) => {
                if matches!(
                    err,
                    exact_kernel::KernelError::Layout(exact_kernel::LayoutError::UnknownView(_))
                ) {
                    self.fit_states.remove(&view);
                    self.fit_carries.remove(&view);
                } else if !reset {
                    self.fit_states.insert(view, state);
                }
                None
            }
        }
    }

    pub(super) fn prune_fit_maps(&mut self) {
        let kernel = self.runner.kernel();
        self.fit_states.retain(|id, _| kernel.node(*id).is_some());
        self.fit_carries.retain(|id, _| kernel.node(*id).is_some());
    }

    /// Several subtrees' containing blocks (`None` takes one back) under one
    /// layout: each root's frame comes back in its block's space, with the
    /// block's used size.
    pub fn set_blocks(&mut self, blocks: &[(ViewId, Option<HostBlock>)]) -> String {
        self.set_claims(
            &[],
            blocks,
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            OwnerReports::default(),
        )
    }

    /// Covers, containing blocks and the blocks' placements under one
    /// layout, and the canvases' work after it: a canvas in a box given
    /// back is laid out and drawn in this batch. And content owners' updates (LLP
    /// 1123 D2), each applied after its block, and registered targets (D9):
    /// every one is checked before the call changes anything, and one the
    /// kernel refuses, or two for one owner or one name, refuses the call; an
    /// update whose block the kernel refuses is not applied, and one whose
    /// view is gone is not applied and is the batch's error
    /// (`Host::blocks_into`).
    #[allow(clippy::too_many_arguments)]
    pub fn set_claims(
        &mut self,
        covers: &[(ViewId, Option<HostCover>)],
        blocks: &[(ViewId, Option<HostBlock>)],
        placements: &[(ViewId, Option<exact_runner::BlockPlacement>)],
        margins: &[(ViewId, Option<GroupedMargins>)],
        list_margins: &[(ViewId, Option<[f32; 2]>)],
        restyles: &[(ViewId, Restyle)],
        shown: &[(ViewId, BlockShown)],
        in_place: &[(ViewId, bool)],
        owners: OwnerReports,
    ) -> String {
        if let Some(why) = self.refused_report(&owners) {
            return self.refuse_call(why);
        }
        self.presence.unauthored = true;
        let mut released = false;
        let mut error = None;
        // Which stacks show the route above their root in place, read by the next commit; a stack said off lays out
        // its route that waits (`Kernel::set_stack_in_place`). A stack gone since is passed over.
        for &(root, on) in in_place {
            if self.runner.kernel().view_was_removed(root) {
                continue;
            }
            released |= self
                .runner
                .kernel_mut()
                .set_stack_in_place(root, on)
                .unwrap_or(false);
        }
        let live_covers: Vec<_> = covers
            .iter()
            .copied()
            .filter(|&(view, _)| !self.runner.kernel().view_was_removed(view))
            .collect();
        let live_margins: Vec<_> = margins
            .iter()
            .copied()
            .filter(|&(view, _)| !self.runner.kernel().view_was_removed(view))
            .collect();
        let live_list_margins: Vec<_> = list_margins
            .iter()
            .copied()
            .filter(|&(view, _)| !self.runner.kernel().view_was_removed(view))
            .collect();
        // A claim inside a subtree that waits for its block (a route shown in place: its header lifted into the bar)
        // moves nothing until the block lays the subtree out
        let waits = |host: &Self, view: ViewId| host.runner.kernel().inside_pending(view);
        let moving = live_covers.iter().any(|&(view, _)| !waits(self, view));
        let mut needs_layout =
            released || moving || !(live_margins.is_empty() && live_list_margins.is_empty());
        if needs_layout {
            self.height_targets_dirty = true;
        }
        let mut batch = crate::batch::Batch::new();
        // A placeholder's or a resized box's style changes as a commit does,
        // so the presenter hears its rows; it is laid out with the claims
        // below, once.
        let mut receipts = Vec::new();
        for &(view, restyle) in restyles {
            if self.runner.kernel().view_was_removed(view) {
                continue;
            }
            let restyled = match restyle {
                Restyle::Placeholder(shown) => self.runner.show_split_placeholder(view, shown),
                Restyle::Size([width, height]) => self.runner.resize_box(view, width, height),
                Restyle::TableColumn(width) => {
                    match self.runner.kernel_mut().set_table_column_width(view, width) {
                        Ok(changed) => {
                            needs_layout |= changed;
                            self.height_targets_dirty |= changed;
                        }
                        Err(e) => {
                            error.get_or_insert(format!("table column: {e:?}"));
                        }
                    }
                    continue;
                }
            };
            match restyled {
                Ok(Some(receipt)) => receipts.push(exact_runner::Timed {
                    at_ms: self.now_ms,
                    receipt,
                }),
                Ok(None) => {}
                Err(e) => drop(error.get_or_insert(format!("restyle: {e:?}"))),
            }
        }
        for (view, cover) in self.top_layer_claims(&live_covers) {
            if let Err(e) = self.runner.kernel_mut().set_host_cover(view, cover) {
                error.get_or_insert(format!("cover: {e:?}"));
            }
        }
        let (blocked, owed) = self.blocks_into(blocks, placements, owners);
        // Liveness alone, once the blocks stand: the runner reads it, layout does not
        for &(view, how) in shown {
            if self.runner.kernel().view_was_removed(view) {
                continue;
            }
            self.runner.kernel_mut().set_host_block_shown(view, how);
        }
        error = error.or(blocked);
        // A report that changed what a layout measures brings the geometry facts current in the
        // same pass, though no style owes the layout, while a geometry resource reads them
        // (LLP 1123 D6)
        needs_layout |= owed || self.runner.facts_owe_layout();
        for &(view, list) in &live_margins {
            if let Err(e) = self.runner.kernel_mut().set_grouped_margins(view, list) {
                error.get_or_insert(format!("grouped margins: {e:?}"));
            }
        }
        // @ref LLP 1138 — a cells list's rows, the platform's cell margin.
        for &(view, list) in &live_list_margins {
            if let Err(e) = self.runner.kernel_mut().set_list_margins(view, list) {
                error.get_or_insert(format!("list margins: {e:?}"));
            }
        }
        if !receipts.is_empty() {
            return self.commit_into(&receipts, error, batch);
        }
        if needs_layout {
            if let Err(e) = self.layout(&mut batch) {
                error.get_or_insert(e);
            }
            if let Some(canvas) = self.turn.canvas {
                (canvas.turn)(self, &mut batch);
            }
        } else if let Err(e) = self.inert_layout(&mut batch, false) {
            error.get_or_insert(e);
        }
        self.finish(batch, error)
    }
    /// Set `blocks` and `placements`, then the registered targets and the
    /// content owners' updates (LLP 1123 D2, D9), before the caller's single
    /// layout, so a keyboard is held against the bounds its block gives; an
    /// update whose view's block the kernel refuses is not applied. A layout
    /// a report owes is a host's fact, as a block's is: a box it moves takes
    /// its place without a transition. Returns the first refusal, and
    /// whether a report owes a layout.
    pub(super) fn blocks_into(
        &mut self,
        blocks: &[(ViewId, Option<HostBlock>)],
        placements: &[(ViewId, Option<exact_runner::BlockPlacement>)],
        owners: OwnerReports,
    ) -> (Option<String>, bool) {
        let mut error = None;
        let mut owed = false;
        let mut refused = Vec::new();
        for &(view, block) in blocks {
            if self.runner.kernel().view_was_removed(view) {
                continue;
            }
            owed = true;
            let captured = self.native_captured_id(view);
            if block.is_none() {
                self.fit_states.remove(&view);
                self.fit_carries.remove(&view);
                let _ = self.runner.set_bar_item(view, false);
                let _ = self.runner.kernel_mut().set_fit_unsettled(view, false);
            }
            match self.runner.kernel_mut().set_host_block(view, block) {
                // Its frame is in another space now: sent whatever it is.
                Ok(()) => self.queue_layout(view),
                Err(e) => {
                    refused.push(view);
                    error.get_or_insert(format!("block: {e:?}"));
                }
            }
            if captured != self.native_captured_id(view) {
                self.native_moved();
            }
        }
        let live_placements: Vec<_> = placements
            .iter()
            .copied()
            .filter(|&(view, _)| !self.runner.kernel().view_was_removed(view))
            .collect();
        self.runner.place_blocks(&live_placements);
        for (view, sides) in owners.side_bars {
            if self.runner.kernel().view_was_removed(view) || refused.contains(&view) {
                continue;
            }
            match self.runner.kernel_mut().set_route_bar_insets(view, sides) {
                Ok(changed) => owed |= changed,
                Err(e) => drop(error.get_or_insert(format!("route bar: {e:?}"))),
            }
        }
        for (view, item) in owners.bar_items {
            if self.runner.kernel().view_was_removed(view) || refused.contains(&view) {
                continue;
            }
            match self.runner.set_bar_item(view, item) {
                Ok(changed) => owed |= changed,
                Err(e) => drop(error.get_or_insert(format!("bar item: {e:?}"))),
            }
        }
        for (name, target) in owners.registrations {
            match self
                .runner
                .kernel_mut()
                .set_registered_target(&name, target)
            {
                Ok(o) => owed |= o,
                Err(e) => drop(error.get_or_insert(format!("registered target: {e:?}"))),
            }
        }
        for (view, update) in owners.updates {
            if self.runner.kernel().view_was_removed(view) || refused.contains(&view) {
                continue;
            }
            match self.runner.kernel_mut().update_owner(view, update) {
                Ok(o) => owed |= o,
                Err(e) => drop(error.get_or_insert(format!("owner update: {e:?}"))),
            }
        }
        for update in owners.sessions {
            match self.runner.kernel_mut().update_session(update) {
                Ok(o) => owed |= o,
                Err(e) => drop(error.get_or_insert(format!("session update: {e:?}"))),
            }
        }
        for (view, unsettled) in owners.fit_unsettled {
            if self.runner.kernel().view_was_removed(view) || refused.contains(&view) {
                continue;
            }
            if let Err(e) = self.runner.kernel_mut().set_fit_unsettled(view, unsettled) {
                if !matches!(e, KernelError::Layout(LayoutError::UnknownView(_))) {
                    error.get_or_insert(format!("fit unsettled: {e:?}"));
                }
            }
        }
        // Adopt carried trial inputs after `update_owner` so band invalidation does not clear them (D7).
        for (view, adopt) in owners.fit_adopts {
            if self.runner.kernel().view_was_removed(view) || refused.contains(&view) {
                continue;
            }
            self.fit_states.remove(&view);
            if adopt {
                if let Some(carry) = self.fit_carries.remove(&view) {
                    owed |= self.runner.kernel_mut().adopt_fit(carry);
                }
            } else {
                self.fit_carries.remove(&view);
            }
        }
        if owed {
            self.presence.unauthored = true;
            self.height_targets_dirty = true;
        }
        (error, owed)
    }

    /// The batch of a call refused before it changed anything, which says so: the host sends what the call carried
    /// again (LLP 1123 D2).
    pub(super) fn refuse_call(&mut self, why: String) -> String {
        let mut batch = crate::batch::Batch::new();
        batch.refused = true;
        self.finish(batch, Some(why))
    }

    /// Why a call carrying `owners` is refused before it changes anything,
    /// if it is: an update or a registration the kernel refuses
    /// (`Kernel::check_owner_update`, `Kernel::check_registered_target`), or
    /// two for one owner or one name, since the first changes what the
    /// second is checked against. An update for a view that is gone is
    /// passed over here, as a block for one is: it has no owner to leave half
    /// updated, and `blocks_into` reports it beside what the call applies.
    pub(super) fn refused_report(&self, owners: &OwnerReports) -> Option<String> {
        let kernel = self.runner.kernel();
        let updates = &owners.updates;
        let update = updates.iter().enumerate().find_map(|(i, (view, update))| {
            if kernel.view_was_removed(*view) {
                return None;
            }
            if updates[..i].iter().any(|(v, _)| v == view) {
                return Some(format!(
                    "owner update: two for view {view} in one call; send one per owner"
                ));
            }
            match kernel.check_owner_update(*view, update) {
                Ok(()) | Err(KernelError::Layout(LayoutError::UnknownView(_))) => None,
                Err(e) => Some(format!(
                    "owner update: {e:?}; nothing in the call was applied"
                )),
            }
        });
        let session = match owners.sessions.as_slice() {
            [] => None,
            [update] => (kernel.check_session_update(update).err())
                .map(|e| format!("session update: {e:?}; nothing in the call was applied")),
            _ => Some("session update: two in one call; send one".to_string()),
        };
        let registered = &owners.registrations;
        let update = update.or(session);
        update.or_else(|| {
            registered
                .iter()
                .enumerate()
                .find_map(|(i, (name, target))| {
                    if registered[..i].iter().any(|(n, _)| n == name) {
                        return Some(format!(
                            "registered target: two for `{name}` in one call; send one per name"
                        ));
                    }
                    let refused = kernel
                        .check_registered_target(name, target.as_ref())
                        .err()?;
                    Some(format!(
                        "registered target: {refused:?}; nothing in the call was applied"
                    ))
                })
        })
    }
}
