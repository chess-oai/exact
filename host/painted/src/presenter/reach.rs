//! @ref LLP 1123 D13 — the painted presenter's executor for a box's reach (`crate::safe_area`), which `sync_reach`
//! sets from `Kernel::box_reach` after each layout.
use super::*;

type ScrollClaimUpdate = (ViewId, Option<crate::safe_area::ScrollClaim>);

impl<D: DataSource> Presenter<D> {
    /// Each box that can reach takes the reach the kernel gives it (LLP 1123 D13, D14), each
    /// extending box takes its colour-only extension (`Kernel::extension`), and each scroller its claim, its reach and
    /// D14's content insets, as the last layout leaves them; boxes and scrollers that leave those sets lose their old
    /// reach, extension or claim. The painted host has no native adjustment (*P* is 0) and no native layout that clears
    /// a band, so a scroller's inset on each edge is its authored term (`-exact-scroll-content-inset`) and the depth
    /// occupied there: the larger of its container term, what Exact reserves there or else the band where it reaches
    /// the scroller (`Kernel::scroll_band`), and its keyboard term, with no container term on an edge whose container
    /// region it ignores. Whether anything changed.
    pub(crate) fn sync_reach(&mut self) -> bool {
        // Prune dead keys once before collecting live stale keys and updating maps in O(1) each,
        // so dead-node eviction always bumps generation and repaints consistently.
        let mut area = std::mem::take(&mut self.host.safe_area);
        let pruned = area.prune_dead(self.host.kernel());
        self.host.safe_area = area;
        let kernel = self.host.kernel();
        let reaching = kernel.reaching_boxes();
        let reaching_set = self.host.safe_area.has_reach().then(|| {
            reaching
                .iter()
                .copied()
                .collect::<exact_kernel::id::IdSet<exact_kernel::NodeKey>>()
        });
        let mut boxes: Vec<(exact_kernel::NodeKey, Option<[f32; 4]>)> = (reaching.into_iter())
            .filter_map(|key| {
                kernel.node_by_key(key)?;
                let reach = kernel
                    .box_reach(key)
                    .filter(|r| r.iter().any(|&v| v != 0.0));
                Some((key, reach))
            })
            .collect();
        if let Some(set) = &reaching_set {
            for key in self.host.safe_area.reach_keys() {
                if !set.contains(&key) {
                    boxes.push((key, None));
                }
            }
        }
        let extending = kernel.extending_boxes();
        let extending_set = self.host.safe_area.has_extension().then(|| {
            extending
                .iter()
                .copied()
                .collect::<exact_kernel::id::IdSet<exact_kernel::NodeKey>>()
        });
        let mut extensions: Vec<(exact_kernel::NodeKey, Option<[f32; 4]>)> = (extending
            .into_iter())
        .filter_map(|key| {
            let node = kernel.node_by_key(key)?;
            let ext = (kernel.can_extend(key)
                && node
                    .props
                    .str(exact_kernel::PropId::BackgroundMaterial)
                    .is_none())
            .then(|| {
                kernel
                    .extension(key)
                    .filter(|e| e.iter().any(|&v| v != 0.0))
            })
            .flatten();
            Some((key, ext))
        })
        .collect();
        if let Some(set) = &extending_set {
            for key in self.host.safe_area.extension_keys() {
                if !set.contains(&key) {
                    extensions.push((key, None));
                }
            }
        }
        let all_terms: exact_kernel::id::IdMap<
            exact_kernel::NodeKey,
            (exact_kernel::ScrollTerms, [f32; 4]),
        > = kernel
            .all_scroll_terms_with_band()
            .into_iter()
            .map(|(k, t, band)| (k, (t, band)))
            .collect();
        let scroll_nodes = kernel.scrollers();
        let scroll_set = self.host.safe_area.has_scrollers().then(|| {
            scroll_nodes
                .iter()
                .copied()
                .collect::<exact_kernel::id::IdSet<exact_kernel::NodeKey>>()
        });
        let mut scrollers: Vec<ScrollClaimUpdate> = (scroll_nodes.into_iter())
            .filter_map(|key| {
                let node = kernel.node_by_key(key)?;
                let claim = all_terms.get(&key).copied().map(|(t, band)| {
                    let rare = &node.style.rare;
                    let env = kernel.env_of(node.id);
                    let authored = [
                        rare.scroll_content_inset_top.at_basis(&env, 0.0),
                        rare.scroll_content_inset_right.at_basis(&env, 0.0),
                        rare.scroll_content_inset_bottom.at_basis(&env, 0.0),
                        rare.scroll_content_inset_left.at_basis(&env, 0.0),
                    ];
                    let insets = std::array::from_fn(|e| {
                        let container = match t.container[e] {
                            true => t.band_extra[e]
                                .map(|extra| band[e] + extra)
                                .or(t.reserved[e])
                                .or(t.carried[e])
                                .unwrap_or(band[e]),
                            false => 0.0,
                        };
                        authored[e] + container.max(t.keyboard[e])
                    });
                    crate::safe_area::ScrollClaim {
                        reach: t.reach,
                        insets,
                        pinned_depth: t.pinned_depth.unwrap_or(0.0),
                    }
                });
                Some((node.id, claim))
            })
            .collect();
        if let Some(set) = &scroll_set {
            for key in self.host.safe_area.scroll_keys() {
                if !set.contains(&key) {
                    if let Some(node) = kernel.node_by_key(key) {
                        scrollers.push((node.id, None));
                    }
                }
            }
        }
        // The whole snapshot is set before a scroll a claim's clamp publishes refreshes the owners, which then runs
        let outer = !std::mem::replace(&mut self.host.safe_area.settling, true);
        let mut changed = pruned;
        if pruned {
            self.dirty = true;
            self.host.flow_damage.repaint();
        }
        for (key, reach) in boxes {
            let moved = self.host.safe_area.set_reach_live(key, reach);
            self.repaint_reach(key, moved);
            changed |= moved;
        }
        for (key, ext) in extensions {
            let moved = self.host.safe_area.set_extension_live(key, ext);
            self.repaint_reach(key, moved);
            changed |= moved;
        }
        changed |= self.set_scroll_claims_pruned(scrollers, false);
        if outer {
            self.host.safe_area.settling = false;
            if std::mem::take(&mut self.host.safe_area.settle_again) {
                self.refresh_owner_updates();
            }
        }
        changed
    }

    /// Set or clear (`None`) how far the box `view` reaches past its laid-out border box, top right bottom left in
    /// points: its background, border and children's clip are painted, and its hits taken, over its border box outset
    /// by it, while its layout, its children and what reads its geometry keep the laid-out box. Whether it changed; a
    /// change is painted in full.
    pub fn set_box_reach(&mut self, view: ViewId, reach: Option<[f32; 4]>) -> bool {
        let Some(key) = self.host.kernel().node(view).map(|n| n.key) else {
            return false;
        };
        // Taken out of the host while the host's kernel says which boxes are live
        let mut area = std::mem::take(&mut self.host.safe_area);
        let changed = area.set_reach(self.host.kernel(), key, reach);
        self.host.safe_area = area;
        self.repaint_reach(key, changed);
        changed
    }

    /// Set or clear (`None`) how far the box `view`'s colour-only extension paints its background colour past its
    /// laid-out border box, top right bottom left in points (D13): a strip around what the box paints, which takes no
    /// hits and leaves its picture, its children and its geometry as they were. Whether it changed; a change is
    /// painted in full.
    pub fn set_box_extension(&mut self, view: ViewId, extension: Option<[f32; 4]>) -> bool {
        let Some(key) = self.host.kernel().node(view).map(|n| n.key) else {
            return false;
        };
        let mut area = std::mem::take(&mut self.host.safe_area);
        let changed = area.set_extension(self.host.kernel(), key, extension);
        self.host.safe_area = area;
        self.repaint_reach(key, changed);
        changed
    }

    /// Set or release (`None`) the scroller `view`'s claim, its reach and its content insets (D13, D14), each top right
    /// bottom left in points: its scrollport and the frame that takes its hits reach, its decoration keeps its box, its
    /// range is its content and insets past the reached scrollport, and its content is painted at the displacement
    /// `ScrollClaim::displacement` gives its CSS offset. The CSS offset stays as it was, clamped to the new range.
    /// Whether it changed; a change is painted in full.
    pub fn set_scroll_claim(&mut self, view: ViewId, claim: Option<([f32; 4], [f32; 4])>) -> bool {
        let claim = claim.map(|(reach, insets)| crate::safe_area::ScrollClaim {
            reach,
            insets,
            pinned_depth: 0.0,
        });
        self.set_scroll_claims(vec![(view, claim)])
    }

    /// [`Presenter::set_scroll_claim`] for each of `claims` together: every claim is set before any offset is
    /// clamped, moved to a follower's end or published, so each scroller's offset settles against its own new range
    /// and a pending anchor correction against every scroller's. A follower is the one at its end under its claim as
    /// it was. Whether any changed.
    pub(crate) fn set_scroll_claims(&mut self, claims: Vec<ScrollClaimUpdate>) -> bool {
        self.set_scroll_claims_pruned(claims, true)
    }

    fn set_scroll_claims_pruned(
        &mut self,
        claims: Vec<ScrollClaimUpdate>,
        prune_each: bool,
    ) -> bool {
        // A follower at its end keeps it as the claim moves its range, unless the reader is dragging or flinging it
        let claims: Vec<_> = (claims.into_iter())
            .filter_map(|(view, claim)| {
                let key = self.host.kernel().node(view)?.key;
                Some((
                    view,
                    key,
                    claim,
                    !self.scroll_held(view) && self.rests_at_end(view),
                ))
            })
            .collect();
        let mut area = std::mem::take(&mut self.host.safe_area);
        let changed: Vec<_> = (claims.into_iter())
            .filter(|(_, key, claim, _)| match prune_each {
                true => area.set_scroll_claim(self.host.kernel(), *key, *claim),
                false => area.set_scroll_claim_live(*key, *claim),
            })
            .collect();
        self.host.safe_area = area;
        if changed.is_empty() {
            return false;
        }
        // The reader follows no claimed scroller's timelines.
        self.host.relower(std::iter::empty());
        for &(_, key, _, _) in &changed {
            self.repaint_reach(key, true);
        }
        for &(view, _, _, at_end) in &changed {
            // Moved as a clamp moves it, the list's own move, so a list's pending position moves with it
            if let Some(end) = at_end.then(|| self.end_of(view)).flatten() {
                let before = self.scroll.get(&view).copied().unwrap_or_default();
                let after = (before.0, end);
                self.scroll.insert(view, after);
                self.rebase_clamped_anchor(view, before, after);
            }
        }
        self.clamp_scroll();
        // The runner's geometry follows the claim as set at once, back to the CSS offset when released, which it may
        // hold as none
        for &(view, key, _, _) in &changed {
            let claim = self.host.safe_area.scroll_claim(key);
            let at = self.scroll.get(&view).copied().unwrap_or_default();
            let (x, y) = claim.map_or(at, |c| c.displacement(at));
            self.host
                .runner_mut()
                .scrolled(Some(view), f64::from(x), f64::from(y));
        }
        // A list's port, padding and range reach the runner at once, before any input reports them
        self.sync_scroll_state();
        self.queue_collections();
        true
    }

    /// Tell the runner what list `view`'s claim covers of its reached port at its start and end on `axis`, its insets
    /// (LLP 1123 D14), before each of its reports, so `scrollIntoView` aligns a row in its clear region, as iOS tells
    /// what its bars cover (`listCovered`); none unclaimed.
    pub(super) fn tell_covered(&mut self, view: ViewId, axis: exact_runner::ListAxis) {
        let Some(key) = self.host.kernel().node(view).map(|n| n.key) else {
            return;
        };
        let i = self
            .host
            .safe_area
            .scroll_claim(key)
            .map_or([0.; 4], |c| c.insets);
        let covered = match axis {
            exact_runner::ListAxis::Vertical => [i[0], i[2]],
            exact_runner::ListAxis::Horizontal => [i[3], i[1]],
        };
        self.host
            .runner_mut()
            .set_list_covered(view, covered.map(f64::from));
    }

    /// Whether `view` follows its end (`scrollFollowEnd`) and rests there, within a point of its farthest offset down.
    fn rests_at_end(&self, view: ViewId) -> bool {
        let follows = self
            .host
            .kernel()
            .node(view)
            .is_some_and(|n| n.props.bool(exact_kernel::PropId::ScrollFollowEnd) == Some(true));
        follows
            && self
                .end_of(view)
                .is_some_and(|end| self.scroll.get(&view).map_or(0., |o| o.1) >= end - 1.)
    }

    /// The farthest `view` scrolls down, as it now stands.
    fn end_of(&self, view: ViewId) -> Option<f32> {
        self.scroller(view, &self.collection_scroll_limits())
            .map(|s| s.max.1)
    }

    /// The scroll offsets the painter places content at: each claimed scroller's displacement of its CSS offset in
    /// `kept`, and `kept`'s for every other; `None` while no scroller is claimed, when they are `kept`.
    pub(crate) fn displaced_scroll(
        &self,
        kept: &BTreeMap<ViewId, (f32, f32)>,
    ) -> Option<BTreeMap<ViewId, (f32, f32)>> {
        let kernel = self.host.kernel();
        let mut claims = self.host.safe_area.scroll_claims().peekable();
        claims.peek()?;
        let mut shown = kept.clone();
        for (id, claim) in claims.filter_map(|(key, c)| Some((kernel.node_by_key(key)?.id, c))) {
            let at = kept.get(&id).copied().unwrap_or_default();
            shown.insert(id, claim.displacement(at));
        }
        Some(shown)
    }

    /// Paint the whole frame again when the box `key`'s reach, extension or claim `changed`, since they paint outside
    /// the box. Record the kept row that holds the box again too, since its recording drew the box as it was.
    fn repaint_reach(&mut self, key: exact_kernel::NodeKey, changed: bool) {
        if changed {
            self.dirty = true;
            self.host.flow_damage.repaint();
            self.host.row_dirty.node(key);
        }
    }

    /// How far the scrolling of `id` and of each box it lies in moves what lies in `id`, as the painter places it
    /// (`shown_offset`), through a split's holder for a pane's route (`geometry_parent`); the page's own scroll left
    /// out.
    pub(crate) fn shown_scroll(&self, id: ViewId) -> (f32, f32) {
        let mut sum = (0.0, 0.0);
        let mut at = Some(id);
        while let Some(view) = at {
            let (x, y) = self.shown_offset(view);
            sum = (sum.0 + x, sum.1 + y);
            at = self.geometry_parent(view);
        }
        sum
    }

    /// The offset `view` places its content at: its claim's displacement of its CSS offset where it is claimed, else
    /// that offset.
    pub(crate) fn shown_offset(&self, view: ViewId) -> (f32, f32) {
        let offset = self.scroll_of(view);
        let claim =
            (self.host.kernel().node(view)).and_then(|n| self.host.safe_area.scroll_claim(n.key));
        claim.map_or(offset, |c| c.displacement(offset))
    }

    /// Drop the reach of the views `renewed`, which a commit made new.
    pub(super) fn renew_reach(&mut self, renewed: &[ViewId]) {
        let mut area = std::mem::take(&mut self.host.safe_area);
        area.renewed(self.host.kernel(), renewed);
        self.host.safe_area = area;
        self.sync_scroll_state();
    }
}

#[cfg(test)]
#[path = "reach_tests.rs"]
mod tests;
