//! `Kernel::measure_block`: the size a block root would take in another block, laid out in a copy.

use super::*;
use crate::{HostCover, OwnerUpdate};

type OwnerMeasureUpdate<'a> = (OwnerUpdate, &'a [(ViewId, Option<HostCover>)]);

impl Kernel {
    /// The used size `view`'s subtree would have in `block`, had its host
    /// given that block instead of the one it holds: what `host_block_size`
    /// would read after `set_host_block` and a layout, with the margins that
    /// layout resolved (a percentage is of the content root). A host weighing
    /// several blocks for one box (a popover's position-area options, each
    /// its own region) measures each, then gives the one it chose.
    ///
    /// The subtree is laid out as its block's root is, by the same path
    /// (`layout::compute`: the engine, flow and fragment settling, fitting,
    /// publication, then the solve of the observations read under it), in a
    /// copy of the arena and engine tree that is dropped after: no block,
    /// frame, observation or engine record the kernel holds changes,
    /// and the next layout does what it would have done. Only the text
    /// measurer, whose answers are a pure function of their inputs, may
    /// remember what it was asked. `view` must hold a block (its host's, or
    /// a top-layer box's viewport); zero where that layout would hide it,
    /// as `host_block_size` reads then.
    pub fn measure_block(
        &mut self,
        view: ViewId,
        block: HostBlock,
    ) -> Result<BlockMeasure, KernelError> {
        self.measure_in(view, block, None)
    }

    /// [`Kernel::measure_block`] for the owner `view` would root in `block`, with what its host
    /// would change with that block (LLP 1123 D9, "Moving edges"): `update`, the owner update it
    /// would send, which the copy takes whole as [`Kernel::update_owner`] takes it, and `covers`,
    /// the covers it would set or clear ([`Kernel::set_host_cover`]). A host deciding whether to
    /// show an owner in an allocation weighs it so, and then gives the block, the covers and the
    /// update together: until then the owner keeps every field, its largest band and its readers'
    /// inputs, and the geometry facts never read the copy (D6). `view` may hold no block yet, as a
    /// route the host has not made an owner. Refuses what [`Kernel::check_owner_update`] refuses.
    pub fn measure_owner(
        &mut self,
        view: ViewId,
        block: HostBlock,
        update: OwnerUpdate,
        covers: &[(ViewId, Option<HostCover>)],
    ) -> Result<BlockMeasure, KernelError> {
        self.check_owner_update(view, &update)?;
        self.measure_in(view, block, Some((update, covers)))
    }

    /// A fitted owner's value (LLP 1123 D7): the detent value `view`'s content needs, found by laying candidates out
    /// in one private copy of the arena and engine tree, as [`Kernel::measure_owner`] lays one out. `candidate` gives
    /// each candidate value's allocation as its host would give it: its block, owner update, covers, and the room the
    /// platform keeps below the detent. The value a candidate measures is the content root's clearance at its top and
    /// bottom, the root's margins there and the content's intrinsic height at the content root's width
    /// ([`Kernel::fit_content_height`]), less that room, rounded to `limits.pixel`. The candidates and the readers'
    /// rounds inside each share D9's rounds and take its step; the fit ends where a candidate measures itself with
    /// every reader under `view` settled, where the next candidate repeats one laid out, or where the rounds run out.
    /// Nothing the kernel holds changes: the readers' inputs of the last candidate laid out come back as the result's
    /// carry, which [`Kernel::adopt_fit`] takes when its host publishes that candidate. `view` may wait for its block
    /// (`set_pending`). Refuses as `measure_owner` does, and where `candidate` gives none.
    pub fn solve_owner_fit(
        &mut self,
        view: ViewId,
        limits: FitLimits,
        candidate: &mut dyn FnMut(f32) -> Option<FitCandidate>,
    ) -> Result<FitResult, KernelError> {
        let slot = (self.arena.slot_of(view)).ok_or(LayoutError::UnknownView(view))?;
        let finite = [limits.seed, limits.most, limits.pixel]
            .iter()
            .all(|v| v.is_finite());
        if !finite || limits.most < 0.0 || limits.pixel <= 0.0 {
            return Err(LayoutError::InvalidOffer.into());
        }
        let refused =
            || -> KernelError { LayoutError::HostBlock("the host gave no candidate").into() };
        let snap = |v: f32| snap_fit(v, limits.most, limits.pixel);
        let first = candidate(snap(limits.seed)).ok_or_else(refused)?;
        self.check_host_block(slot, first.block)?;
        self.check_owner_update(view, &first.update)?;
        let (result, (inputs, takings, slots)) =
            self.in_trial(view, None, |k, slot, node, placing| {
                let committed = k.arena.observations.max_bands.get(&slot).copied();
                let (mut x, mut next, mut placing) = (snap(limits.seed), Some(first), placing);
                let (mut spent, mut tried, mut last, mut arranged) = (0, Vec::new(), None, None);
                let mut result = FitResult::default();
                while let Some(c) = next.take() {
                    let lengths = [c.block.width.length(), c.block.height.length(), c.below];
                    if !lengths.iter().all(|l| l.is_finite() && *l >= 0.0) {
                        return Err(LayoutError::InvalidOffer.into());
                    }
                    // Each candidate folds its band into the largest band the owner committed, not an earlier candidate's
                    match committed {
                        Some(band) => drop(k.arena.observations.max_bands.insert(slot, band)),
                        None => drop(k.arena.observations.max_bands.remove(&slot)),
                    }
                    k.check_owner_update(view, &c.update)?;
                    k.give(view, slot, c.block, c.update.clone(), &c.covers, placing)?;
                    placing = false;
                    // The candidate's layout is a round of its own, its readers' solve going on after it
                    k.arena.observations.starts.insert(slot, spent + 1);
                    let measure = k.measure_trial(slot, node, c.block)?;
                    spent += 1 + k.arena.observations.rounds;
                    let key = k.arena.key(slot);
                    let content = k.fit_content_height(key).ok_or_else(refused)?;
                    let clear = k.arena.blocks.cleared(slot);
                    let need =
                        clear[0] + measure.margin[0] + content + measure.margin[2] + clear[2];
                    // The value rounded up, so the content is held whole; unrounded, it decides a terminal `fit-content`'s
                    // stops
                    let natural = (need - c.below).max(0.0);
                    let m = snap(natural);
                    let settled = (m - x).abs() < 1e-3 * limits.pixel
                        && !k.arena.observations.unsettled_under(&k.arena, slot);
                    tried.push(x);
                    result = FitResult {
                        value: x,
                        natural,
                        settled,
                        rounds: spent,
                        carry: FitCarry::default(),
                    };
                    // What nothing reads, under a clearance its height does not move, measures its value at once
                    if !settled && limits.invariant && !k.reads_under(slot) {
                        result.value = m;
                        result.settled = true;
                        break;
                    }
                    if settled || spent >= crate::kernel::observe::MAX_ROUNDS {
                        break;
                    }
                    let grid = c.update.segments.as_ref().map(|g| (g.cols, g.rows));
                    let stepped = next_fit_candidate(
                        x,
                        m,
                        grid,
                        limits.most,
                        limits.pixel,
                        spent,
                        &mut last,
                        &mut arranged,
                    );
                    if tried
                        .iter()
                        .any(|t| (t - stepped).abs() < 1e-3 * limits.pixel)
                    {
                        break;
                    }
                    x = stepped;
                    next = Some(candidate(x).ok_or_else(refused)?);
                }
                // Unsettled, the value is the last candidate laid out, and it decides the stops as well: the content it
                // measured belongs to no candidate shown
                if !result.settled {
                    result.natural = result.value;
                }
                Ok((result, solved_carry(k, slot)))
            })?;
        let carry = self.finish_carry(slot, result.rounds, inputs, takings, slots);
        Ok(FitResult { carry, ..result })
    }

    /// One candidate step of a multi-sample fitted transaction (iOS, LLP 1123 D7): evaluates `candidate`
    /// at detent value `x` in D9's private copy, advancing `state` across UIKit's samples while sharing
    /// `solve_owner_fit`'s rounding, step rule, `MAX_ROUNDS` cap, and `FitCarry` extraction.
    ///
    /// - When `!shown_fitted` (the fitted stop is not currently shown), one measurement decides the value.
    /// - When `shown_fitted` and nothing under `view` reads its owner, the first step caches a fast match
    ///   so UIKit's next sample at the same width, clearance, covers, and layout stamp accepts without a
    ///   second trial layout; if UIKit's next sample changed width or clearance, it runs a fresh trial.
    pub fn step_owner_fit(
        &mut self,
        view: ViewId,
        x: f32,
        limits: FitLimits,
        shown_fitted: bool,
        candidate: FitCandidate,
        state: &mut FitState,
    ) -> Result<FitStep, KernelError> {
        let slot = (self.arena.slot_of(view)).ok_or(LayoutError::UnknownView(view))?;
        let finite = [x, limits.most, limits.pixel].iter().all(|v| v.is_finite());
        let lengths = [
            candidate.block.width.length(),
            candidate.block.height.length(),
            candidate.below,
        ];
        if !finite
            || x < 0.0
            || limits.most < 0.0
            || limits.pixel <= 0.0
            || !lengths.iter().all(|l| l.is_finite() && *l >= 0.0)
        {
            return Err(LayoutError::InvalidOffer.into());
        }
        self.check_host_block(slot, candidate.block)?;
        self.check_owner_update(view, &candidate.update)?;
        let x = snap_fit(x, limits.most, limits.pixel);
        let root = self.arena.local_id(slot);
        let incoming_band = candidate
            .update
            .band
            .map(|raw| crate::kernel::provenance::incoming(raw, &candidate.update.contributions));
        let root_effect = (candidate.update.contributions.iter())
            .find(|c| {
                c.node == root
                    && c.operation == crate::kernel::provenance::Operation::AdditionalInsets
            })
            .map(|c| c.effect);
        // Single-measurement shortcut (D7, "The candidates"): where nothing under the route reads its
        // owner and UIKit's next sample at the measured value kept the same width, limits, clearance,
        // keyboard policy, covers, and layout stamp, accept without a second trial.
        let keyboard_policy = self.arena.observations.keyboards.policy;
        if shown_fitted {
            if let Some(fast) = state.fast.as_ref() {
                if (x - fast.value).abs() < 1e-3 * limits.pixel
                    && (fast.most - limits.most).abs() < 1e-3
                    && (fast.pixel - limits.pixel).abs() < 1e-6
                    && fast.block == candidate.block
                    && fast.incoming_band == incoming_band
                    && fast.root_effect == root_effect
                    && fast.keyboard == candidate.update.keyboard
                    && fast.bounds == candidate.update.bounds
                    && fast.paired == candidate.update.paired
                    && fast.keyboard_policy == keyboard_policy
                    && (fast.below - candidate.below).abs() < 1e-3
                    && fast.covers == candidate.covers
                    && fast.stamp == self.layout_stamp()
                    && !self.reads_under(slot)
                {
                    let fast = state.fast.take().unwrap();
                    state.carry = Some(fast.carry.clone());
                    return Ok(FitStep {
                        done: true,
                        value: fast.value,
                        natural: fast.natural,
                        settled: fast.settled,
                        rounds: fast.rounds,
                        carry: fast.carry,
                        fast_hit: true,
                    });
                }
            }
        }
        state.fast = None;
        let refused =
            || -> KernelError { LayoutError::HostBlock("the host gave no candidate").into() };
        let spent_before = state.spent;
        let prev_carry = state.carry.clone();
        let grid = candidate.update.segments.as_ref().map(|g| (g.cols, g.rows));
        let fast_block = candidate.block;
        let fast_keyboard = candidate.update.keyboard;
        let fast_bounds = candidate.update.bounds;
        let fast_paired = candidate.update.paired;
        let fast_below = candidate.below;
        let fast_covers = candidate.covers.clone();
        let ((natural, m, spent, unsettled_under, reads), (inputs, takings, slots)) = self
            .in_trial(view, None, |k, slot, node, placing| {
                if let Some(carry) = prev_carry.as_ref() {
                    k.seed_fit(slot, carry);
                }
                k.give(
                    view,
                    slot,
                    candidate.block,
                    candidate.update,
                    &candidate.covers,
                    placing,
                )?;
                k.arena.observations.starts.insert(slot, spent_before + 1);
                let measure = k.measure_trial(slot, node, candidate.block)?;
                let spent = spent_before + 1 + k.arena.observations.rounds;
                let key = k.arena.key(slot);
                let content = k.fit_content_height(key).ok_or_else(refused)?;
                let clear = k.arena.blocks.cleared(slot);
                let need = clear[0] + measure.margin[0] + content + measure.margin[2] + clear[2];
                let natural = (need - candidate.below).max(0.0);
                let m = snap_fit(natural, limits.most, limits.pixel);
                let unsettled_under = k.arena.observations.unsettled_under(&k.arena, slot);
                let reads = k.reads_under(slot);
                Ok((
                    (natural, m, spent, unsettled_under, reads),
                    solved_carry(k, slot),
                ))
            })?;
        let carry = self.finish_carry(slot, spent, inputs, takings, slots);
        state.carry = Some(carry.clone());
        if !shown_fitted {
            let settled = !unsettled_under;
            return Ok(FitStep {
                done: true,
                value: m,
                natural: if settled { natural } else { m },
                settled,
                rounds: spent,
                carry,
                fast_hit: false,
            });
        }
        state.spent = spent;
        state.tried.push(x);
        let settled = (m - x).abs() < 1e-3 * limits.pixel && !unsettled_under;
        if settled {
            return Ok(FitStep {
                done: true,
                value: x,
                natural,
                settled: true,
                rounds: spent,
                carry,
                fast_hit: false,
            });
        }
        if spent >= crate::kernel::observe::MAX_ROUNDS {
            return Ok(FitStep {
                done: true,
                value: x,
                natural: x,
                settled: false,
                rounds: spent,
                carry,
                fast_hit: false,
            });
        }
        let stepped = next_fit_candidate(
            x,
            m,
            grid,
            limits.most,
            limits.pixel,
            spent,
            &mut state.last,
            &mut state.arranged,
        );
        if state
            .tried
            .iter()
            .any(|t| (t - stepped).abs() < 1e-3 * limits.pixel)
        {
            return Ok(FitStep {
                done: true,
                value: x,
                natural: x,
                settled: false,
                rounds: spent,
                carry,
                fast_hit: false,
            });
        }
        if !reads && !unsettled_under && (stepped - m).abs() < 1e-3 * limits.pixel {
            state.fast = Some(FitFast {
                most: limits.most,
                pixel: limits.pixel,
                block: fast_block,
                incoming_band,
                root_effect,
                keyboard: fast_keyboard,
                bounds: fast_bounds,
                paired: fast_paired,
                keyboard_policy,
                below: fast_below,
                covers: fast_covers,
                stamp: self.layout_stamp(),
                value: m,
                natural,
                settled: true,
                rounds: spent,
                carry: carry.clone(),
            });
        }
        Ok(FitStep {
            done: false,
            value: stepped,
            natural,
            settled: false,
            rounds: spent,
            carry,
            fast_hit: false,
        })
    }

    fn finish_carry(
        &self,
        slot: u32,
        rounds: usize,
        inputs: Vec<(u32, crate::kernel::observe::Observed)>,
        takings: Vec<(u32, crate::kernel::ignore::Holding)>,
        slots: Vec<(u32, [f32; 4])>,
    ) -> FitCarry {
        let key = |s: u32| self.arena.key(s);
        FitCarry {
            key: Some(key(slot)),
            inputs: inputs.into_iter().map(|(s, i)| (key(s), i)).collect(),
            takings: takings.into_iter().map(|(s, t)| (key(s), t)).collect(),
            slots: slots.into_iter().map(|(s, o)| (key(s), o)).collect(),
            rounds,
        }
    }

    /// Say that `view`, a fitted owner, ended its host's last fitted transaction unsettled, or settled it (LLP 1123 D7,
    /// "The start and the end"): `exactSafeAreaUnsettled()` lists it until a transaction settles it or it goes.
    pub fn set_fit_unsettled(&mut self, view: ViewId, unsettled: bool) -> Result<(), KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        let changed = match unsettled {
            true => self.arena.blocks.fit_unsettled.insert(slot),
            false => self.arena.blocks.fit_unsettled.remove(slot),
        };
        // `exactSafeAreaUnsettled()` is a fact logic reads, delivered again as it changes (D6)
        if changed {
            self.reports.changed(false);
        }
        Ok(())
    }

    /// Seed a trial copy with the previous candidate's solved observation inputs, takings, and bar
    /// slots without inserting into `starts` or `takings.adopted`, matching `solve_owner_fit`'s
    /// single-trial continuity across candidates (LLP 1123 D7).
    fn seed_fit(&mut self, slot: u32, carry: &FitCarry) {
        if carry.is_empty() {
            return;
        }
        let arena = &self.arena;
        let inputs: Vec<_> = (carry.inputs.iter())
            .filter_map(|(key, i)| Some((arena.resolve(*key)?, *i)))
            .collect();
        let takings: Vec<_> = (carry.takings.iter())
            .filter_map(|(key, t)| Some((arena.resolve(*key)?, t.clone())))
            .collect();
        let slots: Vec<_> = (carry.slots.iter())
            .filter_map(|(key, o)| Some((arena.resolve(*key)?, *o)))
            .collect();
        if inputs.is_empty() && takings.is_empty() && slots.is_empty() {
            return;
        }
        let readers: Vec<u32> = inputs.iter().map(|(s, _)| *s).collect();
        let boxes: Vec<u32> = (takings.iter().map(|(s, _)| *s))
            .chain(slots.iter().map(|(p, _)| *p))
            .collect();
        let observations = &mut self.arena.observations;
        observations.carry(inputs);
        observations.takings.restore(takings);
        observations.bars.observed.extend(slots);
        // Each step starts from a fresh copy of the committed arena; invalidate carried readers
        // and the owner's band/takings so returning to the committed band still checks them
        // against this candidate's actual sample (already-settled ones spend 0 extra rounds).
        observations.invalidate_band(Some(slot));
        observations.forget_readouts(&readers);
        let captured = crate::kernel::readers::Readers::captured(&mut self.arena, &readers);
        self.restyle_readers(&readers);
        self.restyle_readers(&captured);
        self.restyle_measured(&boxes);
    }

    /// The readers' inputs a fit's last candidate laid out with taken as the kernel's, as its host publishes that
    /// candidate, so the publication's layout goes on from them and from the round the fit ended at (LLP 1123 D7, "The
    /// start and the end"). Readers that have gone since are left out. Call right before the publication's layout: any
    /// adopted takings and start rounds are cleared when that layout ends. Returns whether a layout is owed.
    pub fn adopt_fit(&mut self, carry: FitCarry) -> bool {
        if carry.is_empty() {
            return false;
        }
        let arena = &self.arena;
        let inputs: Vec<_> = (carry.inputs.into_iter())
            .filter_map(|(key, i)| Some((arena.resolve(key)?, i)))
            .collect();
        let takings: Vec<_> = (carry.takings.into_iter())
            .filter_map(|(key, t)| Some((arena.resolve(key)?, t)))
            .collect();
        let slots: Vec<_> = (carry.slots.into_iter())
            .filter_map(|(key, o)| Some((arena.resolve(key)?, o)))
            .collect();
        if inputs.is_empty() && takings.is_empty() && slots.is_empty() {
            return false;
        }
        if let Some(slot) = carry.key.and_then(|key| self.arena.resolve(key)) {
            self.arena.observations.starts.insert(slot, carry.rounds);
        }
        let readers: Vec<u32> = inputs.iter().map(|(s, _)| *s).collect();
        let boxes: Vec<u32> = (takings.iter().map(|(s, _)| *s))
            .chain(slots.iter().map(|(p, _)| *p))
            .collect();
        let observations = &mut self.arena.observations;
        observations.carry(inputs);
        observations.takings.adopt(takings);
        observations.bars.observed.extend(slots);
        let captured = crate::kernel::readers::Readers::captured(&mut self.arena, &readers);
        self.restyle_readers(&readers);
        self.restyle_readers(&captured);
        self.restyle_measured(&boxes);
        true
    }

    /// [`Kernel::measure_block`], with a candidate owner update and covers applied in the copy.
    fn measure_in(
        &mut self,
        view: ViewId,
        block: HostBlock,
        candidate: Option<OwnerMeasureUpdate<'_>>,
    ) -> Result<BlockMeasure, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        if !block.width.valid() || !block.height.valid() {
            return Err(LayoutError::InvalidOffer.into());
        }
        // A candidate's block is refused where its host's would be, before the copy, which holds no content region
        if candidate.is_some() {
            self.check_host_block(slot, block)?;
        }
        let direct = candidate.is_none().then_some(block);
        self.in_trial(view, direct, |k, slot, node, placing| {
            match candidate {
                Some((update, covers)) => k.give(view, slot, block, update, covers, placing)?,
                None if placing => k.placed(slot),
                None => {}
            }
            k.measure_trial(slot, node, block)
        })
    }

    /// The candidate `block`, `update` and `covers` given to the copy's `view` (root `slot`) as its host gives them,
    /// with what giving the block derives below a box the trial starts `placing` (`placed`).
    fn give(
        &mut self,
        view: ViewId,
        slot: u32,
        block: HostBlock,
        update: OwnerUpdate,
        covers: &[(ViewId, Option<HostCover>)],
        placing: bool,
    ) -> Result<(), KernelError> {
        self.set_host_block(view, Some(block))?;
        if placing {
            self.placed(slot);
        }
        (covers.iter()).try_for_each(|(id, cover)| self.set_host_cover(*id, *cover))?;
        self.apply_owner_update(view, update).map(|_| ())
    }

    /// What giving a block derives below the box `slot` a trial starts placing: the readers of native targets and
    /// owner segments where it becomes an owner, else those of owner segments alone.
    fn placed(&mut self, slot: u32) {
        match owns(&self.arena, slot) {
            true => self.targets_moved(slot),
            false => self.segments_moved(slot),
        }
    }

    /// `f` run on copies of the arena and engine tree in place of the kernel's own, which are dropped after, once
    /// the checks a trial makes pass. `direct` is a block the copy's root holds before `f` runs (`measure_block`'s);
    /// otherwise `f` gives the copy what its host would. `f` takes the root's slot and engine node, and whether the
    /// copy starts placing it.
    fn in_trial<R>(
        &mut self,
        view: ViewId,
        direct: Option<HostBlock>,
        f: impl FnOnce(&mut Kernel, u32, taffy::NodeId, bool) -> Result<R, KernelError>,
    ) -> Result<R, KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        // An owner is weighed from no block too: its first is the copy's
        if direct.is_some() && !self.arena.blocks.holds(slot) {
            return Err(
                LayoutError::HostBlock("only a block's root is measured in a block").into(),
            );
        }
        let tree = self.layout.as_deref().and_then(LayoutMirror::tree_ref);
        let (Some(node), Some(tree)) = (self.arena.taffy(slot), tree) else {
            return Err(LayoutError::HostBlock("not laid out yet").into());
        };
        // What only the kernel's next layout prepares, before it lays out,
        // is not a trial's to do: a block to imply or restyle (one whose
        // band moved its content root), a reader to measure (one whose band
        // changed), a symbol to size; nor is a change under the root since
        // the last layout (a text edit), which a measurer holding what that
        // layout showed would take as the text it shows. Until that layout
        // the host places by the last one.
        let (wants, moved) = self.implied_changes();
        let clear = clearance(&self.arena, slot);
        let restyle = (self.arena.blocks.held(slot)).is_some_and(|b| b.cleared != clear)
            || Blocks::slots_moved(&self.arena, slot);
        if restyle
            || !self.readers_measured(slot)
            || !wants.is_empty()
            || !moved.is_empty()
            || self.symbols_pending()
            || tree.is_dirty(node)
        {
            return Err(LayoutError::HostBlock("a layout is due first").into());
        }
        let placing = self.arena.blocks.given(slot).is_none();
        let (mut arena, mut trial) = (self.arena.trial_copy(), tree.clone());
        if let Some(block) = direct {
            arena.blocks.set(slot, Some(block));
            trial.restyle(&arena, slot, node);
            trial.mark_dirty(node);
        }
        // Lay the copies out in place of the kernel's own, so that the
        // readers under the root solve as a layout solves them (LLP 1123
        // D9), and with no content region, whose accepted content a
        // reader's restyle would invalidate
        let kept = (
            std::mem::replace(&mut self.arena, arena),
            self.layout.replace(Box::new(trial)),
            self.region.take(),
            std::mem::take(&mut self.restyled),
        );
        let out = f(self, slot, node, placing);
        let trial = std::mem::replace(&mut self.arena, kept.0);
        (self.layout, self.region, self.restyled) = (kept.1, kept.2, kept.3);
        // A measurer may hold what the trial measured under the text
        // revisions it gave, so no later revision may give one again
        self.arena.spend_text_revisions(&trial);
        out
    }

    /// `measure_block`'s trial, on the copies in place of the kernel's own:
    /// the root `slot` laid out in `block` as a layout lays out each block,
    /// with its readers solved.
    fn measure_trial(
        &mut self,
        slot: u32,
        node: taffy::NodeId,
        block: HostBlock,
    ) -> Result<BlockMeasure, KernelError> {
        let key = self.arena.key(slot);
        // Each pass clears what the root's reservations then say, which can
        // read the observations the solve moves
        let relayout = &mut |k: &mut Kernel| -> Result<LayoutReceipt, KernelError> {
            let i = (k.arena.blocks.list.iter()).position(|b| b.slot == slot);
            let i = i.expect("the measured root holds its block");
            let held = &k.arena.blocks.list[i];
            let (offset, from_size) = match is_owner(&k.arena, held) {
                true => own_placement(&k.arena, held),
                false => ([0.0; 4], [false; 4]),
            };
            let clear = cleared_at(&k.arena, held, offset);
            let (_, offer) = k.clear_block(i, offset, from_size, clear);
            let tree = engine(&mut k.layout);
            let mut receipt =
                layout::compute(&mut k.arena, tree, k.measurer.as_mut(), slot, offer)?;
            // Measure the readers again where the block's used size moved
            // while its root's frame is unchanged
            if !receipt.updated.contains(&key) {
                receipt.updated.push(key);
            }
            Ok(receipt)
        };
        let mut receipt = relayout(self)?;
        self.solve_observations(slot, relayout, &[], &mut receipt)?;
        if self.arena.flags(slot).has(NodeFlags::HIDDEN) {
            return Ok(BlockMeasure::default());
        }
        let l = engine(&mut self.layout).layout(node);
        let clear = self.arena.blocks.held(slot).map_or([0.0; 4], |b| b.cleared);
        Ok(BlockMeasure {
            used: used_in(
                crate::kernel::keyboard::above_keys(&self.arena, slot, block),
                clear,
                &l,
            ),
            origin: (clear[3] + l.location.x, clear[0] + l.location.y),
            border: (l.size.width, l.size.height),
            margin: [l.margin.top, l.margin.right, l.margin.bottom, l.margin.left],
        })
    }

    /// Swap in a private copy of the arena and layout tree so a host probe can
    /// re-lay out candidate host blocks and paint against them without mutating
    /// committed state. Pair with [`Kernel::exit_trial`].
    pub fn enter_trial(&mut self) -> Result<TrialState, KernelError> {
        let Some(tree) = self.layout.as_deref().and_then(LayoutMirror::tree_ref) else {
            return Err(LayoutError::HostBlock("not laid out yet").into());
        };
        let (arena, trial) = (self.arena.trial_copy(), tree.clone());
        Ok(TrialState {
            arena: std::mem::replace(&mut self.arena, arena),
            layout: self.layout.replace(Box::new(trial)),
            region: self.region.take(),
        })
    }

    /// Apply `block` to `view` inside an active trial ([`Kernel::enter_trial`])
    /// and lay out `view`'s subtree in its effective block so children reflect
    /// the new containing block before the probe reads their frames.
    pub fn apply_trial_block(
        &mut self,
        view: ViewId,
        block: Option<HostBlock>,
    ) -> Result<(), KernelError> {
        let slot = self
            .arena
            .slot_of(view)
            .ok_or(LayoutError::UnknownView(view))?;
        if !self.arena.blocks.holds(slot) {
            return Err(
                LayoutError::HostBlock("only a block's root is measured in a block").into(),
            );
        }
        if let Some(b) = block {
            self.check_host_block(slot, b)?;
        }
        let Some(node) = self.arena.taffy(slot) else {
            return Err(LayoutError::HostBlock("not laid out yet").into());
        };
        let before = self.arena.blocks.get(slot);
        self.arena.blocks.set(slot, block);
        self.block_changed(slot, before);
        if let Some(effective) = self.arena.blocks.get(slot) {
            self.measure_trial(slot, node, effective)?;
        }
        Ok(())
    }

    /// Restore the kernel state saved by [`Kernel::enter_trial`] and advance
    /// text revisions spent by the trial.
    pub fn exit_trial(&mut self, saved: TrialState) {
        let trial = std::mem::replace(&mut self.arena, saved.arena);
        self.layout = saved.layout;
        self.region = saved.region;
        self.arena.spend_text_revisions(&trial);
    }

    /// Committed border box and resolved margins for `view` when it is already
    /// cleanly laid out in `block`, avoiding a trial layout copy.
    pub fn laid_block_measure(&self, view: ViewId, block: HostBlock) -> Option<BlockMeasure> {
        let slot = self.arena.slot_of(view)?;
        if self.arena.flags(slot).has(NodeFlags::HIDDEN) {
            return None;
        }
        let held = self.arena.blocks.held(slot)?;
        if held.block != block {
            return None;
        }
        let node = self.arena.taffy(slot)?;
        let tree = self.layout.as_deref().and_then(LayoutMirror::tree_ref)?;
        if tree.is_dirty(node) {
            return None;
        }
        let l = tree.layout(node);
        let clear = held.cleared;
        Some(BlockMeasure {
            used: used_in(
                crate::kernel::keyboard::above_keys(&self.arena, slot, block),
                clear,
                &l,
            ),
            origin: (clear[3] + l.location.x, clear[0] + l.location.y),
            border: (l.size.width, l.size.height),
            margin: [l.margin.top, l.margin.right, l.margin.bottom, l.margin.left],
        })
    }
}

/// Saved kernel state held while a host probe runs against a trial layout copy
/// ([`Kernel::enter_trial`], [`Kernel::exit_trial`]).
pub struct TrialState {
    arena: crate::arena::NodeArena,
    layout: Option<Box<dyn LayoutMirror>>,
    region: Option<crate::region::RegionState>,
}

/// One candidate of a fitted owner's value, as its host would give its allocation (LLP 1123 D7, "The candidates").
#[derive(Debug, Clone)]
pub struct FitCandidate {
    /// The allocation's block.
    pub block: HostBlock,
    /// The owner update the host would send for it.
    pub update: OwnerUpdate,
    /// The covers it would set or clear.
    pub covers: Vec<(ViewId, Option<HostCover>)>,
    /// The room the platform keeps below the detent, which the value leaves out.
    pub below: f32,
}

/// Where a fitted owner's value starts and the range it keeps to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitLimits {
    /// The first candidate: the native maximum for a new presentation, else the last accepted value.
    pub seed: f32,
    /// The platform's maximum, which caps every candidate.
    pub most: f32,
    /// The unit values round up to, in points: a whole point, as LLP 1075.003 §9.11 rounds a fitted detent.
    pub pixel: f32,
    /// Whether the candidates' clearance is the same whatever their height, so a content that reads nothing of its
    /// owner measures its value from the first candidate.
    pub invariant: bool,
}

/// The readers' inputs a fit's last candidate laid out with, and the rounds it spent, which [`Kernel::adopt_fit`] takes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FitCarry {
    key: Option<crate::NodeKey>,
    inputs: Vec<(crate::NodeKey, crate::kernel::observe::Observed)>,
    takings: Vec<(crate::NodeKey, crate::kernel::ignore::Holding)>,
    slots: Vec<(crate::NodeKey, [f32; 4])>,
    rounds: usize,
}

impl FitCarry {
    /// Whether the fit carried nothing to adopt (no reader inputs, takings or bar slots); a carry's owner key and
    /// round count alone adopt nothing.
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.takings.is_empty() && self.slots.is_empty()
    }
}

/// What [`Kernel::solve_owner_fit`] answers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FitResult {
    /// The last candidate laid out, which the host publishes.
    pub value: f32,
    /// The value it measured, uncapped, which decides the stops a terminal `fit-content` drops.
    pub natural: f32,
    /// Whether it measured itself equal to the candidate with every reader under the owner settled.
    pub settled: bool,
    /// The rounds of D9's twenty-four the fit spent.
    pub rounds: usize,
    /// The readers' inputs of the candidate laid out last.
    pub carry: FitCarry,
}

#[derive(Debug, Clone, PartialEq)]
struct FitFast {
    most: f32,
    pixel: f32,
    block: HostBlock,
    incoming_band: Option<[f32; 4]>,
    root_effect: Option<[f32; 4]>,
    keyboard: crate::KeyboardReport,
    bounds: Option<(f32, f32)>,
    paired: Option<crate::PairedSearch>,
    keyboard_policy: Option<crate::KeyboardPolicy>,
    below: f32,
    covers: Vec<(ViewId, Option<HostCover>)>,
    stamp: (u64, u64, u64),
    value: f32,
    natural: f32,
    settled: bool,
    rounds: usize,
    carry: FitCarry,
}

/// Progress across UIKit samples of a multi-sample fitted transaction ([`Kernel::step_owner_fit`]).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FitState {
    spent: usize,
    tried: Vec<f32>,
    last: Option<(f32, f32)>,
    arranged: Option<Option<(u8, u8)>>,
    fast: Option<FitFast>,
    carry: Option<FitCarry>,
}

/// What one candidate step of [`Kernel::step_owner_fit`] answers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FitStep {
    /// Whether the transaction ended (`true`) or wants the host's next sample at `value` (`false`).
    pub done: bool,
    /// Accepted value when `done`, else next candidate value to sample.
    pub value: f32,
    /// Unrounded natural value (for terminal `fit-content` stop membership).
    pub natural: f32,
    /// Whether the fit settled (`true`) or ended unsettled (`false`).
    pub settled: bool,
    /// Rounds of D9's twenty-four spent so far.
    pub rounds: usize,
    /// Readers' inputs of the last candidate laid out.
    pub carry: FitCarry,
    /// Whether the single-measurement fast path accepted without running a second trial layout.
    pub fast_hit: bool,
}

type SolvedCarry = (
    Vec<(u32, crate::kernel::observe::Observed)>,
    Vec<(u32, crate::kernel::ignore::Holding)>,
    Vec<(u32, [f32; 4])>,
);

fn solved_carry(k: &Kernel, slot: u32) -> SolvedCarry {
    let observations = &k.arena.observations;
    (
        observations.inputs_under(&k.arena, slot),
        observations.takings.under(&k.arena, slot),
        (observations.bars.observed.iter())
            .filter(|(p, _)| crate::kernel::observe::within(&k.arena, **p, slot))
            .map(|(p, o)| (*p, *o))
            .collect::<Vec<_>>(),
    )
}

/// Up to the next unit, past what floating point leaves over a whole one, clamped to `[0, most]`.
fn snap_fit(v: f32, most: f32, pixel: f32) -> f32 {
    ((v / pixel - 1e-3).ceil() * pixel).clamp(0.0, most)
}

#[allow(clippy::too_many_arguments)]
fn next_fit_candidate(
    x: f32,
    m: f32,
    grid: Option<(u8, u8)>,
    most: f32,
    pixel: f32,
    spent: usize,
    last: &mut Option<(f32, f32)>,
    arranged: &mut Option<Option<(u8, u8)>>,
) -> f32 {
    // The step's history starts again where the segments' arrangement changed
    if arranged.is_some_and(|a| a != grid) {
        *last = None;
    }
    *arranged = Some(grid);
    // A first sample, or the first since the arrangement changed, substitutes, whatever the round
    let substitutes = last.is_none();
    let stepped = match *last {
        Some(_) => crate::kernel::observe::step(x, m, *last, most, pixel / 2.0, spent),
        None => m,
    };
    *last = Some((x, m - x));
    // The value measured where it substitutes or lies within a unit, and a step already at the
    // maximum, a maximum between whole points among them; otherwise the nearest unit, a tie going
    // the way the value measured lies, so a half step down a single unit is not rounded back up to
    // the candidate it left
    let units = stepped / pixel;
    let toward = match (units - units.floor() - 0.5).abs() < 1e-3 {
        true if m > x => units.ceil(),
        true => units.floor(),
        false => units.round(),
    };
    if substitutes || (m - x).abs() < pixel {
        m
    } else if stepped >= most {
        most
    } else {
        (toward * pixel).clamp(0.0, most)
    }
}

/// What `Kernel::measure_block` answers: the used size, the border box, and
/// the margins, top, right, bottom and left, as the layout resolved them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlockMeasure {
    /// The used size, as `host_block_size` reads it.
    pub used: (f32, f32),
    /// Where the border box lies in the block, from the block's top left corner.
    pub origin: (f32, f32),
    /// The border box's width and height.
    pub border: (f32, f32),
    /// The margins, top, right, bottom and left.
    pub margin: [f32; 4],
}
