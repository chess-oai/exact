//! @ref LLP 1123 D2, D17 — each route owner's update on the painted hosts, from the shell's own geometry. Activation
//! (stage 5) sends it in place of the routes' covers and local insets; until then only its tests call it.
//!
//! The shell owns every quantity. A route's band is the room its bars take of it and the window's unsafe sides
//! (`bars.rs`); a sheet's route's band is the sheet's drag handle, the system's bar under its foot and the window's
//! sides past its span; with no bars, the band is the window's insets, which are 0 on a desktop shell. The painted host
//! makes no native views and writes to none, and it has no native margins, layout regions, bar layout regions or chrome.
//! So an update carries no contributions, its native targets are unavailable, and those fields are absent. The
//! keyboard is the window's, which only Android's reader tells: its software keyboard's inset, docked at the window's
//! bottom, in each owner's space, or dismissed; a desktop shell, which tells no window, has no software keyboard and
//! leaves it unreported. An owner's segments are the document's, which a fold gives Android's window, clipped to the
//! owner and in its space, as D16 commonly has them: none where it lies on one segment.
use super::Presenter;
use crate::navigation::{sheet_of, Presented};
use exact_kernel::style::env::SegmentGrid;
use exact_kernel::{
    BlockAxis, BlockSpace, HostBlock, HostCover, Keyboard, KeyboardReport, OwnerUpdate, PropId,
    Rect, ViewId, WindowMap,
};
use exact_runner::DataSource;
use std::hash::{DefaultHasher, Hash, Hasher};

impl<D: DataSource> Presenter<D> {
    /// The update of each route in the first navigation root's stacks as of the last commit, and of each block the
    /// active split holds (its list's, its panes' and its placeholder's) wherever its navigator is, as the shell lays
    /// them out: its band, its map into the window (a translation to where it lies), and its configuration's identity.
    /// A route that has left its stack has no update.
    pub fn owner_updates(&self) -> Vec<(ViewId, OwnerUpdate)> {
        let kernel = self.host.kernel();
        let roots = self.host.roots();
        let found = kernel.preorder_where(&roots, |_, props| {
            props.str(PropId::NavigationBack).is_some()
        });
        let Some(root) = found.first().copied() else {
            return Vec::new();
        };
        let split = self.host.navigation.split.active.as_ref();
        let (_, stacks) = crate::navigation::stacks(kernel, root);
        let mut updates = Vec::new();
        for stack in &stacks {
            let kinds: Vec<Presented> = (stack.iter())
                .map(|r| {
                    kernel
                        .node(*r)
                        .map_or(Presented::Pushed, |n| Presented::of(&n))
                })
                .collect();
            for (index, route) in stack.iter().enumerate() {
                let sheet = sheet_of(&kinds, index);
                let shown = sheet
                    .and_then(|at| kernel.node(stack[at]))
                    .and_then(|m| Some((m.key, self.sheet_origin(m.key)?)));
                // A route in a sheet the stage has not placed yet waits for its place, which its update carries. A shell
                // with no bars presents no sheet: the author's box is laid out in its page as no owner, and a route
                // pushed inside it is an owner where that box lies
                let shown = match (sheet, self.stage_presents()) {
                    (Some(at), false) if at == index => continue,
                    (Some(at), false) => (kernel.node(stack[at]))
                        .and_then(|m| Some((m.key, self.sheet_block_origin(m.key)?))),
                    _ => shown,
                };
                if sheet.is_some() && shown.is_none() {
                    continue;
                }
                if let Some(update) = self.route_update(*route, split, shown) {
                    updates.push((*route, update));
                }
            }
        }
        // Each block the split holds is an owner, the placeholder's included, wherever its navigator is (LLP 1123 D2)
        for id in split
            .iter()
            .flat_map(|s| std::iter::once(s.root).chain(s.blocks()))
        {
            if !updates.iter().any(|(v, _)| *v == id) {
                updates.extend(self.route_update(id, split, None).map(|u| (id, u)));
            }
        }
        updates
    }

    /// What `route`'s update in the sheet `modal` is made of besides its allocation and where it is drawn, taken at
    /// once so a fit's candidates can each be given one while the kernel weighs them (LLP 1123 D7, D16).
    pub(super) fn sheet_sample(&self, route: ViewId, modal: exact_kernel::NodeKey) -> SheetSample {
        let kernel = self.host.kernel();
        let env = kernel.arena().env().clone();
        let bars = self.host.bars();
        let inset = (bars.sheet_top_insets.get(&modal).copied()).unwrap_or(0.0);
        let mut band =
            (bars.bands.get(&route).copied()).unwrap_or([env.top, env.right, env.bottom, env.left]);
        band[0] -= inset;
        let bar_route = bars.routes.iter().find(|r| r.route == route);
        let (barred, subtitled) = (
            bar_route.is_some(),
            bar_route.is_some_and(|r| r.subtitle.is_some()),
        );
        let full_size =
            (kernel.node_by_key(modal)).is_some_and(|m| super::stage::sheet_full_size(&m));
        SheetSample {
            band,
            full_size,
            status: self.window_status_bar(),
            page_top: self.page_window_top(),
            page: self.page_origin(),
            viewport: self.viewport.1,
            // A sheet's keyboard is the final keyboard the stage placed it against (LLP 1123 D16),
            // never mid-dismissal progress over a sheet already resting at its no-keyboard stop.
            keyboard: (self.window()).map(|w| (w.size, w.keyboard[2])),
            configuration: self.configuration(barred, subtitled, Placed::Sheet),
            env,
        }
    }

    /// The update of `route`, a route of `split` or in the sheet `shown` gives (its modal and the sheet's origin), or
    /// else in the page: its allocation is its column, the sheet's block or its parent's box, where the shell shows it,
    /// and its owner space starts at that allocation's origin, the route lying in it where the band clears.
    pub(super) fn route_update(
        &self,
        route: ViewId,
        split: Option<&super::split::Split>,
        shown: Option<(exact_kernel::NodeKey, (f32, f32))>,
    ) -> Option<OwnerUpdate> {
        let kernel = self.host.kernel();
        let node = kernel.node(route)?;
        let env = kernel.arena().env();
        let bars = self.host.bars();
        let column = split.and_then(|s| s.column(route));
        // The allocation where the window shows it: in the page, less what the boxes it lies in scroll (`shown_scroll`)
        // A sheet's route: its allocation the block the stage gave it, as it gave it, before a layout says its used
        // size, and its foot on the page's; drawn where the sheet is now (LLP 1123 D16)
        if let Some((modal, at)) = shown {
            let given = kernel.host_block(route);
            let fixed = |axis: Option<BlockAxis>, laid: f32| match axis {
                Some(BlockAxis::Is(length) | BlockAxis::AtMost(length)) => length,
                _ => laid,
            };
            let used =
                (kernel.host_block_size(route)).unwrap_or((node.frame.width, node.frame.height));
            let (w, mut h) = (
                fixed(given.map(|b| b.width), used.0),
                fixed(given.map(|b| b.height), used.1),
            );
            // A presented sheet's allocation is the stage's, its block at most a maximum at its fitted stop (D2)
            if let Some(allocated) = self.sheet_allocation(modal) {
                h = allocated;
            }
            let sample = self.sheet_sample(route, modal);
            let scale = self.sheet_scale(modal);
            // A presented sheet's foot is the page's; a shell with no bars places the author's box where it lies
            let y = match self.stage_presents() {
                true => sample.viewport - h,
                false => at.1,
            };
            return Some(sample.update((at.0, y, w, h), at, scale));
        }
        let (x, y, w, h) = match (shown, column) {
            (Some(_), _) => unreachable!("a sheet's route is sampled above"),
            // A column moves with its split's holder, as the split places its panes (`place_split`)
            (None, Some(c)) => {
                let holder = split.map_or((0.0, 0.0), |s| self.shown_scroll(s.within));
                (
                    c.0 - self.page.0 - holder.0,
                    c.1 - self.page.1 - holder.1,
                    c.2,
                    c.3,
                )
            }
            (None, None) => {
                let parent = (node.parent).and_then(|p| kernel.node(p));
                let scrolled = parent
                    .as_ref()
                    .map_or((0.0, 0.0), |p| self.shown_scroll(p.id));
                let (px, py, pw, ph) = page_area(kernel, self.viewport, route).unwrap_or((
                    node.frame.x,
                    node.frame.y,
                    node.frame.width,
                    node.frame.height,
                ));
                (
                    px - self.page.0 - scrolled.0,
                    py - self.page.1 - scrolled.1,
                    pw,
                    ph,
                )
            }
        };
        let page = self.page_origin();
        let (ox, oy) = (page.0 + x, page.1 + y);
        let safe = bars
            .window_safe
            .unwrap_or([env.top, env.right, env.bottom, env.left]);
        // Each non-sheet block (a page route's parent or a split's column) takes the window's unsafe strips
        // and its own projected bars' rooms only as far as its allocation, where the window shows it, reaches into them
        let window = self.window().map_or(self.viewport, |w| w.size);
        let chrome = bars.chrome.get(&route).copied().unwrap_or_default();
        let top = if chrome[0] > 0.0 {
            safe[0].max(page.1 + chrome[0])
        } else {
            safe[0]
        };
        let bottom = if chrome[2] > 0.0 {
            safe[2].max(window.1 - (page.1 + self.viewport.1 - chrome[2]))
        } else {
            safe[2]
        };
        // An inset's strip runs from the window's edge to the inset's inner edge; where it meets the allocation,
        // which lies `distance` in from that edge (less than 0 where a scroll moved it past), it reaches the inset
        // less that distance into it, within the allocation; an empty strip meets nothing
        let strip = |inset: f32, distance: f32, extent: f32| match inset > 0.0
            && distance < inset
            && distance + extent > 0.0
        {
            true => (inset - distance).clamp(0.0, extent),
            false => 0.0,
        };
        // A strip reaches an allocation that lies across the window on the other axis
        let across = (ox < window.0 && ox + w > 0.0, oy < window.1 && oy + h > 0.0);
        let band = [
            if across.0 { strip(top, oy, h) } else { 0.0 },
            if across.1 {
                strip(safe[1], window.0 - ox - w, w)
            } else {
                0.0
            },
            if across.0 {
                strip(bottom, window.1 - oy - h, h)
            } else {
                0.0
            },
            if across.1 { strip(safe[3], ox, w) } else { 0.0 },
        ];
        let bar_route = bars.routes.iter().find(|r| r.route == route);
        let barred = bar_route.is_some();
        let subtitled = bar_route.is_some_and(|r| r.subtitle.is_some());
        let placed = match (shown, column) {
            (Some(_), _) => Placed::Sheet,
            (None, Some(c)) => Placed::Column(c),
            (None, None) => Placed::Page,
        };
        Some(OwnerUpdate {
            band: Some(band),
            keyboard: self.owner_keyboard((ox, oy)),
            segments: owner_segments(env, (x, y, w, h)),
            window_map: Some(WindowMap([1.0, 0.0, 0.0, 1.0, ox, oy])),
            configuration: Some(self.configuration(barred, subtitled, placed)),
            bounds: Some((w, h)),
            ..Default::default()
        })
    }

    /// Each route of the first navigation root's stacks that the shell shows
    /// in the page, neither in a sheet nor in a split's column, which give it theirs, takes a block of its parent's
    /// size, the page's area it fills, as a route a UIKit stack holds is laid out in its controller's view; so every
    /// route is an owner, and the kernel takes each one's update, whose band its content root clears (D2, D3). Whether a
    /// block or an update changed, which a layout follows here; each box's reach and each scroller's claim follow the
    /// layout (`sync_reach`).
    pub(crate) fn sync_owners(&mut self) -> bool {
        self.window.owner_syncs = self.window.owner_syncs.wrapping_add(1);
        let split = self.host.navigation.split.active.clone();
        let preplaced = preplace_page_routes(self, split.as_ref());
        let changed = self.stage_owners();
        if changed {
            if let Err(e) = self.host.layout_unauthored() {
                self.host.log(e);
            }
            self.stage_laid_out();
            self.dirty = true;
        } else if preplaced {
            self.stage_laid_out();
        }
        self.sync_reach();
        preplaced || changed
    }

    /// Runs `sync_owners` when no intervening `sync_owners` pass ran since `synced`, then returns
    /// `result` (preserving any error without leaving owners with stale window or keyboard state).
    pub(super) fn sync_owners_after(
        &mut self,
        synced: u64,
        result: Option<String>,
    ) -> Option<String> {
        if self.window.owner_syncs == synced {
            self.sync_owners();
        }
        result
    }

    /// The bars' rooms as each owner's configuration reads them (`configuration`).
    pub(super) fn owner_rooms(&self) -> (Option<(f32, f32, f32)>, f32) {
        let bars = self.host.bars();
        (bars.room, bars.subtitled_above)
    }

    /// After `set_bar_rooms` stored rooms without laying out (`Ok(false)`): sync owners when the
    /// rooms their configurations read changed from `before`.
    pub(super) fn sync_owners_if_rooms_moved(
        &mut self,
        before: (Option<(f32, f32, f32)>, f32),
    ) -> Option<String> {
        if self.owner_rooms() != before {
            self.sync_owners();
        }
        None
    }

    /// Each route's block and update as the shell shows the routes now (`sync_owners`), given
    /// without a layout, so a pass that lays out after staging them, a split's included, lays each route out in its
    /// allocation. Whether a layout is owed.
    pub(crate) fn stage_owners(&mut self) -> bool {
        let routes = page_routes(
            self.host.kernel(),
            &self.host.roots(),
            self.host.navigation.split.active.as_ref(),
        );
        let blocks: Vec<(ViewId, HostBlock)> = routes
            .into_iter()
            .filter_map(|id| self.page_block(id).map(|block| (id, block)))
            .collect();
        let page = self.page_origin();
        let band = self.host.kernel().session_band();
        let margins = std::array::from_fn(|i| {
            if band[i] > 0.0 {
                0.0
            } else {
                self.brush.bands[i]
            }
        });
        let session = exact_kernel::SessionUpdate {
            band,
            keyboard: self.owner_keyboard(page),
            keyboard_policy: self.window_keyboard_policy(),
            window_map: Some(WindowMap([1.0, 0.0, 0.0, 1.0, page.0, page.1])),
            configuration: Some(self.configuration(false, false, Placed::Page)),
            margins,
            ..Default::default()
        };
        let kernel = self.host.runner_mut().kernel_mut();
        let mut changed = kernel.update_session(session).unwrap_or(false);
        // The painted hosts draw one canvas: a route's block shows where the route lies in it
        for (id, block) in blocks {
            if kernel.host_block(id) != Some(block) {
                changed |= kernel.set_host_block(id, Some(block)).is_ok();
            }
            changed |= kernel
                .set_block_space(id, BlockSpace::Document)
                .unwrap_or(false);
        }
        let updates = self.owner_updates();
        changed | self.apply_owner_updates(updates)
    }

    /// `updates` applied; whether a layout is owed, as one is while a geometry resource waits to read a report's change
    /// against a layout after it (`Runner::facts_owe_layout`). The boxes their allocations lie in, a route's parent
    /// or its split's holder, are kept with how far scrolling moved them (`SafeArea::owner_anchors`).
    fn apply_owner_updates(&mut self, updates: Vec<(ViewId, OwnerUpdate)>) -> bool {
        let kernel = self.host.kernel();
        let split = self.host.navigation.split.active.as_ref();
        let anchor = |route: ViewId| match split.filter(|s| s.column(route).is_some()) {
            Some(s) => Some(s.within),
            None => kernel.node(route)?.parent,
        };
        // The box the split last offered lies in is watched too, so a scroll there decides the split again
        let offered = self.host.navigation.split.offered;
        let mut anchors: Vec<ViewId> = (updates.iter().filter_map(|(route, _)| anchor(*route)))
            .chain(offered)
            .collect();
        anchors.sort_unstable();
        anchors.dedup();
        self.host.safe_area.owner_anchors = (anchors.into_iter())
            .map(|a| (a, self.anchor_scroll(a)))
            .collect();
        let (rooms, tabs_shown, window_safe, env_safe, viewport) = {
            let bars = self.host.bars();
            let env = self.host.kernel().arena().env();
            (
                (bars.room, bars.subtitled_above, bars.sheet_above),
                bars.tabs.is_some(),
                bars.window_safe,
                [env.top, env.right, env.bottom, env.left],
                self.host.viewport(),
            )
        };
        let mut route_meta = Vec::with_capacity(updates.len());
        {
            let bars = self.host.bars();
            let kernel = self.host.kernel();
            for (id, _) in &updates {
                let key = kernel.node(*id).map(|n| n.key);
                let bar_shape = bars
                    .routes
                    .iter()
                    .find(|r| r.route == *id)
                    .map(|r| r.subtitle.is_some());
                let sheet = bars.sheet_modals.get(id).copied();
                let band = bars.bands.get(id).copied();
                route_meta.push((key, bar_shape, sheet, band));
            }
        }
        let kernel = self.host.runner_mut().kernel_mut();
        let mut owed = false;
        let mut routes = std::collections::HashMap::with_capacity(updates.len());
        for ((id, update), (key, bar_shape, sheet, band)) in updates.into_iter().zip(route_meta) {
            if let Ok(changed) = kernel.update_owner(id, update.clone()) {
                owed |= changed;
                if let (Some(key), Some(band)) = (key, band) {
                    routes.insert(
                        key,
                        crate::safe_area::SettledRoute {
                            update,
                            bar_shape,
                            sheet,
                            band,
                        },
                    );
                }
            }
        }
        self.host.safe_area.owner_snapshot = Some(crate::safe_area::OwnerSnapshot {
            rooms,
            tabs_shown,
            window_safe,
            env_safe,
            viewport,
            routes,
        });
        owed || self.host.runner().facts_owe_layout()
    }

    /// After a scroll: the split decided again and each owner's update sent again where the
    /// scroll moved a box an allocation lies in (`SafeArea::owner_anchors`), as it moves what the shell shows there; a
    /// layout where one is owed, with the reach and claims it moves. Whether one was.
    pub(crate) fn refresh_owner_updates(&mut self) -> bool {
        // A refresh asked for while the owners settle runs when the settlement ends, so no older snapshot of the
        // claims writes after a newer one
        if self.host.safe_area.settling {
            self.host.safe_area.settle_again = true;
            return false;
        }
        self.host.safe_area.settling = true;
        let mut owed = false;
        loop {
            self.host.safe_area.settle_again = false;
            owed |= self.refresh_owners_once();
            if !self.host.safe_area.settle_again {
                break;
            }
        }
        self.host.safe_area.settling = false;
        owed
    }

    /// `refresh_owner_updates` once: nothing where no anchor moved.
    fn refresh_owners_once(&mut self) -> bool {
        let moved = |p: &Self| {
            (p.host.safe_area.owner_anchors.iter()).any(|(a, at)| p.anchor_scroll(*a) != *at)
        };
        if !moved(self) {
            return false;
        }
        // A scroll decides the split again, as what its list was weighed with, its column's band, can move either way;
        // one it changes leaves the routes the blocks and updates the owners' pass gives them, as a commit does
        let (before, stamp) = (
            self.host.navigation.split.active.clone(),
            self.host.kernel().layout_stamp(),
        );
        self.sync_split();
        if self.host.navigation.split.active != before {
            return self.sync_owners();
        }
        let updates = self.owner_updates();
        let owed = self.apply_owner_updates(updates);
        if owed {
            if let Err(e) = self.host.layout_unauthored() {
                self.host.log(e);
            }
            self.stage_laid_out();
            self.dirty = true;
        }
        // A layout here, the split's or the updates', moved what the boxes reach and the scrollers claim
        if self.host.kernel().layout_stamp() != stamp {
            self.sync_reach();
        }
        owed
    }

    /// How far scrolling moves what lies in `anchor` in the window, the page's own scroll included (`shown_scroll`).
    fn anchor_scroll(&self, anchor: ViewId) -> (f32, f32) {
        let shown = self.shown_scroll(anchor);
        (shown.0 + self.page.0, shown.1 + self.page.1)
    }

    /// The block of `route` in the page: its parent's size, the page's area it fills.
    pub(super) fn page_block(&self, route: ViewId) -> Option<HostBlock> {
        let (_, _, w, h) = page_area(self.host.kernel(), self.viewport, route)?;
        Some(HostBlock {
            tactic: Default::default(),
            width: BlockAxis::Is(w),
            height: BlockAxis::Is(h),
        })
    }

    /// The window's software keyboard in the space of an owner at `origin` in the window: shown while the window's
    /// bottom inset for it has depth, docked across the window's width at its bottom, as Android docks it; dismissed
    /// while it has none; unreported where no shell told a window (D7).
    fn owner_keyboard(&self, (ox, oy): (f32, f32)) -> KeyboardReport {
        let Some(window) = self.window() else {
            return KeyboardReport::Unreported;
        };
        // As its inset animation shows it while one runs, else as the window's inset says
        let depth = self.window.keyboard_progress.unwrap_or(window.keyboard[2]);
        let (width, height) = window.size;
        match depth > 0.0 {
            true => KeyboardReport::Shown(Keyboard {
                frame: [-ox, height - depth - oy, width, depth],
                docked: true,
            }),
            false => KeyboardReport::Dismissed,
        }
    }

    /// The identity of a route's configuration, which an `observed-max` reader keeps its largest band for (D9): the
    /// window's size, where the page lies in it and the page's size, the room the route's own bars take (including
    /// any subtitle top growth), whether the route has a top bar and the navigation bar shows, and where the shell lays it
    /// out: the page, a sheet or a split's column.
    fn configuration(&self, barred: bool, subtitled: bool, placed: Placed) -> u64 {
        let mut h = DefaultHasher::new();
        let window = self.window().map_or((0.0, 0.0), |w| w.size);
        let bars = self.host.bars();
        let (plain_above, below, foot) = bars.room.unwrap_or_default();
        let above = if subtitled {
            bars.subtitled_above
        } else {
            plain_above
        };
        let page = self.page_origin();
        for v in [
            window.0,
            window.1,
            page.0,
            page.1,
            self.viewport.0,
            self.viewport.1,
            above,
            below,
            foot,
        ] {
            v.to_bits().hash(&mut h);
        }
        let tablist_room = bars
            .tabs
            .as_ref()
            .and_then(|tabs| bars.covers.get(&tabs.tablist))
            .and_then(|cover| match cover {
                HostCover::Room(room) => Some(room.to_bits()),
                _ => None,
            });
        (barred, bars.tabs.is_some(), tablist_room).hash(&mut h);
        // Where the shell lays it out: a move into or out of a pane or a sheet starts a fresh measurement
        match placed {
            Placed::Page => 0u8.hash(&mut h),
            Placed::Sheet => 1u8.hash(&mut h),
            Placed::Column((x, y, w, ht)) => {
                2u8.hash(&mut h);
                [x, y, w, ht].iter().for_each(|v| v.to_bits().hash(&mut h));
            }
        }
        h.finish()
    }
}

/// Where the shell lays a route out, which its configuration's identity holds.
#[derive(Clone, Copy)]
enum Placed {
    Page,
    Sheet,
    Column(crate::paint::Rect4),
}

/// The document's segments in `env`, in the viewport's points, clipped to an owner that lies at `(x, y)` in the page and
/// is `w` by `h`, each in the owner's space: the columns and rows it lies across, or `None` where that is one segment
/// (D16, LLP 1078).
/// What a route's update in a sheet is made of besides its allocation and where it is drawn (`sheet_sample`).
pub(super) struct SheetSample {
    /// The route's band, less the status bar's overlap of a full-size sheet, which follows its allocation's top.
    band: [f32; 4],
    full_size: bool,
    /// The window's status bar and where the page's top lies in the window, which that overlap reads.
    status: f32,
    page_top: f32,
    /// The page's origin in the window, and its height, at whose foot a sheet's allocation rests.
    page: (f32, f32),
    pub(super) viewport: f32,
    /// The window's size and the keyboard's depth in it, where a shell told a window.
    keyboard: Option<((f32, f32), f32)>,
    configuration: u64,
    env: exact_kernel::Env,
}

impl SheetSample {
    /// Fingerprint of every sample field that a sheet route's owner update reads (`place_sheets`).
    pub(super) fn key(&self) -> u64 {
        let mut h = DefaultHasher::new();
        for b in self.band {
            b.to_bits().hash(&mut h);
        }
        self.full_size.hash(&mut h);
        self.status.to_bits().hash(&mut h);
        self.page_top.to_bits().hash(&mut h);
        self.page.0.to_bits().hash(&mut h);
        self.page.1.to_bits().hash(&mut h);
        self.viewport.to_bits().hash(&mut h);
        self.keyboard
            .map(|((w, ht), d)| (w.to_bits(), ht.to_bits(), d.to_bits()))
            .hash(&mut h);
        self.configuration.hash(&mut h);
        self.env.cols.hash(&mut h);
        self.env.rows.hash(&mut h);
        for r in &self.env.segments {
            (
                r.x.to_bits(),
                r.y.to_bits(),
                r.width.to_bits(),
                r.height.to_bits(),
            )
                .hash(&mut h);
        }
        h.finish()
    }

    /// Whether a candidate's clearance is the same whatever its height: only a full-size sheet's top follows it.
    pub(super) fn invariant(&self) -> bool {
        !self.full_size
    }

    /// The band of an allocation whose top lies `top` down the page.
    fn band_at(&self, top: f32) -> [f32; 4] {
        let overlap = match self.full_size {
            true => (self.status - (self.page_top + top)).clamp(0.0, self.status),
            false => 0.0,
        };
        let mut band = self.band;
        band[0] += overlap;
        band
    }

    /// The update of the route in the allocation `(x, y, w, h)` of the page, drawn at `drawn` with `scale`:
    /// its band, keyboard and segments the allocation's, its window map where it is drawn (LLP 1123 D16).
    pub(super) fn update(
        &self,
        (x, y, w, h): (f32, f32, f32, f32),
        drawn: (f32, f32),
        scale: f32,
    ) -> OwnerUpdate {
        let (px, py) = self.page;
        let keyboard = match self.keyboard {
            None => KeyboardReport::Unreported,
            Some(((width, height), depth)) if depth > 0.0 => KeyboardReport::Shown(Keyboard {
                frame: [-(px + x), height - depth - (py + y), width, depth],
                docked: true,
            }),
            Some(_) => KeyboardReport::Dismissed,
        };
        // Match `stage_sheets`'s predictive-Back scale about `(w / 2, viewport - drawn.1)`
        let tx = px + drawn.0 + (1.0 - scale) * (w / 2.0);
        let ty = py + drawn.1 + (1.0 - scale) * (self.viewport - drawn.1);
        OwnerUpdate {
            band: Some(self.band_at(y)),
            keyboard,
            segments: owner_segments(&self.env, (x, y, w, h)),
            window_map: Some(WindowMap([scale, 0.0, 0.0, scale, tx, ty])),
            configuration: Some(self.configuration),
            bounds: Some((w, h)),
            ..Default::default()
        }
    }

    /// A fit's candidate `value` tall plus the `room` shown below it (the foot's inset, or a keyboard's lift where
    /// the page overlays the keys), within `most`, at the page's foot, `x` across and `width` wide, the detent leaving
    /// out the foot's inset, `below`, and `basis` the no-keyboard maximum height in the sheet's current clearance
    /// (LLP 1123 D7): its block at most `basis`, as a fitted stop's is, and its band in its
    /// update, else in its cover.
    pub(super) fn candidate(
        &self,
        route: ViewId,
        value: f32,
        (x, width): (f32, f32),
        (below, room): (f32, f32),
        most: f32,
        basis: f32,
    ) -> exact_kernel::FitCandidate {
        let height = (value + room).clamp(1.0, most + room);
        let y = self.viewport - height;
        // At most the sheet's no-keyboard maximum, as D2 and D7 give a fitted sheet's block, so the content takes its
        // own height and a percentage reads the no-keyboard maximum content-root height while a container unit for
        // height reads no candidate
        let block = HostBlock {
            tactic: Default::default(),
            width: BlockAxis::Is(width),
            height: BlockAxis::AtMost(basis),
        };
        // The stage holds the sheet above the keys, so they take nothing of its value (LLP 1123 D7)
        let update = OwnerUpdate {
            keyboard: match self.keyboard {
                Some(_) => KeyboardReport::Dismissed,
                None => KeyboardReport::Unreported,
            },
            ..self.update((x, y, width, height), (x, y), 1.0)
        };
        let _ = route;
        exact_kernel::FitCandidate {
            block,
            update,
            covers: Vec::new(),
            below,
        }
    }
}

fn owner_segments(
    env: &exact_kernel::Env,
    (x, y, w, h): (f32, f32, f32, f32),
) -> Option<SegmentGrid> {
    let (cols, rows) = (usize::from(env.cols), usize::from(env.rows));
    if env.segments.len() != cols * rows || cols * rows < 2 {
        return None;
    }
    let clip = |s: &Rect| {
        let (x0, y0) = (s.x.max(x), s.y.max(y));
        let (x1, y1) = ((s.x + s.width).min(x + w), (s.y + s.height).min(y + h));
        (x1 > x0 && y1 > y0).then_some(Rect {
            x: x0 - x,
            y: y0 - y,
            width: x1 - x0,
            height: y1 - y0,
        })
    };
    let at = |c: usize, r: usize| clip(&env.segments[r * cols + c]);
    let hit_cols: Vec<usize> = (0..cols)
        .filter(|&c| (0..rows).any(|r| at(c, r).is_some()))
        .collect();
    let hit_rows: Vec<usize> = (0..rows)
        .filter(|&r| (0..cols).any(|c| at(c, r).is_some()))
        .collect();
    if hit_cols.len() * hit_rows.len() < 2 {
        return None;
    }
    let rects = hit_rows
        .iter()
        .flat_map(|&r| hit_cols.iter().map(move |&c| (c, r)));
    let rects: Option<Vec<Rect>> = rects.map(|(c, r)| at(c, r)).collect();
    Some(SegmentGrid {
        cols: hit_cols.len() as u8,
        rows: hit_rows.len() as u8,
        rects: rects?,
    })
}

/// Whether `slot` is hidden from layout by `NodeFlags::HIDDEN`, `display: none`, or a replacing host
/// cover on itself or an ancestor (`Whole`/`Bar`, or `Room` strictly above it).
fn parent_hidden(kernel: &exact_kernel::Kernel, slot: u32) -> bool {
    let arena = kernel.arena();
    if arena.flags(slot).has(exact_kernel::NodeFlags::HIDDEN) {
        return true;
    }
    let mut at = Some(slot);
    while let Some(s) = at {
        let above = s != slot;
        match arena.cover(s) {
            Some(exact_kernel::HostCover::Whole | exact_kernel::HostCover::Bar) => return true,
            Some(exact_kernel::HostCover::Room(_)) if above => return true,
            _ => {}
        }
        if arena.style(s).display == exact_kernel::Display::None {
            return true;
        }
        at = arena.parent(s);
    }
    false
}

/// Whether `id`'s `vertical` (height) or horizontal (width) axis is content-sized (indefinite), so
/// taking an in-flow route out of it collapses it and it cannot supply an ancestor fallback size.
fn axis_indefinite(kernel: &exact_kernel::Kernel, id: ViewId, vertical: bool) -> bool {
    let Some(node) = kernel.node(id) else {
        return false;
    };
    if let Some(block) = kernel.host_block(id) {
        let axis = if vertical { block.height } else { block.width };
        return !matches!(
            axis,
            BlockAxis::Is(_) | BlockAxis::Fill(_) | BlockAxis::Stretch(_)
        );
    }
    let s = node.style;
    let pos = node.layout_position();
    let cb = || -> Option<ViewId> {
        match pos {
            exact_kernel::PositionType::Fixed => match node.fixed_containing_block() {
                Some(
                    exact_kernel::FixedContainingBlock::Ancestor(p)
                    | exact_kernel::FixedContainingBlock::Block(p),
                ) => Some(p),
                _ => None,
            },
            exact_kernel::PositionType::Absolute => {
                let mut root = None;
                for p in std::iter::successors(node.parent, |&p| kernel.node(p)?.parent) {
                    root = Some(p);
                    if kernel.host_block(p).is_some()
                        || kernel.node(p).is_some_and(|n| {
                            n.layout_position() != exact_kernel::PositionType::Static
                        })
                    {
                        return Some(p);
                    }
                }
                root
            }
            _ => node.parent,
        }
    };
    let dim = if vertical { &s.height } else { &s.width };
    match dim {
        exact_kernel::Dimension::Auto => {
            if pos.is_out_of_flow() {
                let (a, b) = if vertical {
                    (&s.top, &s.bottom)
                } else {
                    (&s.left, &s.right)
                };
                if *a != exact_kernel::Dimension::Auto && *b != exact_kernel::Dimension::Auto {
                    return cb().is_some_and(|p| axis_indefinite(kernel, p, vertical));
                }
                return true;
            }
            if let Some(pid) = node.parent {
                if let Some(parent) = kernel.node(pid) {
                    let ps = parent.style;
                    if ps.display == exact_kernel::Display::Flex {
                        let col = matches!(
                            ps.flex_direction,
                            exact_kernel::FlexDirection::Column
                                | exact_kernel::FlexDirection::ColumnReverse
                        );
                        if col == vertical && s.flex_grow > 0.0 {
                            return axis_indefinite(kernel, pid, vertical);
                        }
                        let stretched_cross = col != vertical
                            && matches!(
                                s.align_self,
                                exact_kernel::AlignSelf::Stretch | exact_kernel::AlignSelf::Auto
                            )
                            && (s.align_self == exact_kernel::AlignSelf::Stretch
                                || matches!(
                                    ps.align_items,
                                    exact_kernel::AlignItems::Normal
                                        | exact_kernel::AlignItems::Stretch
                                ));
                        if stretched_cross {
                            return axis_indefinite(kernel, pid, vertical);
                        }
                    }
                    if !vertical && ps.display == exact_kernel::Display::Block {
                        return axis_indefinite(kernel, pid, false);
                    }
                }
            } else if !vertical {
                // Document root fills viewport width even when width is auto
                return false;
            }
            true
        }
        exact_kernel::Dimension::Keyword(_) => true,
        exact_kernel::Dimension::Percent(_) => {
            cb().is_some_and(|p| axis_indefinite(kernel, p, vertical))
        }
        exact_kernel::Dimension::Calc(pct, _) if *pct != 0.0 => {
            cb().is_some_and(|p| axis_indefinite(kernel, p, vertical))
        }
        exact_kernel::Dimension::Compare(_) if dim.has_percent() => {
            cb().is_some_and(|p| axis_indefinite(kernel, p, vertical))
        }
        _ => false,
    }
}

/// Where `route`'s allocation lies in the page (before scrolling): its parent's border box, with any
/// indefinite axis whose content collapsed to zero once the route took a block restored from the
/// remaining extent inside the nearest definite ancestor (else the viewport).
fn page_area(
    kernel: &exact_kernel::Kernel,
    viewport: (f32, f32),
    route: ViewId,
) -> Option<(f32, f32, f32, f32)> {
    let parent = kernel.node(route)?.parent.and_then(|p| kernel.node(p))?;
    let mut w = parent.frame.width;
    let mut h = parent.frame.height;
    if !parent_hidden(kernel, parent.key.index) {
        let (pl, pt, pr, pb) = kernel.layout_padding(parent.key).unwrap_or_default();
        let (bl, bt, br, bb) = kernel.resolved_border(parent.key).unwrap_or_default();
        let content_w = w - (pl + pr + bl + br);
        let content_h = h - (pt + pb + bt + bb);
        let max_zero = |d: &exact_kernel::Dimension| matches!(d, exact_kernel::Dimension::Points(v) if *v <= 0.0);
        let restore = |vertical: bool, fallback: f32| -> f32 {
            let origin = if vertical {
                parent.frame.y
            } else {
                parent.frame.x
            };
            let mut at = parent.parent;
            while let Some(id) = at {
                let Some(anc) = kernel.node(id) else { break };
                if !axis_indefinite(kernel, id, vertical) {
                    let (anc_origin, anc_size) = if vertical {
                        (anc.frame.y, anc.frame.height)
                    } else {
                        (anc.frame.x, anc.frame.width)
                    };
                    let anc_end = anc_origin + anc_size;
                    let (ox, oy) = crate::paint::effective_overflow(&anc);
                    let scrolls = matches!(
                        if vertical { oy } else { ox },
                        exact_kernel::Overflow::Scroll | exact_kernel::Overflow::Auto
                    );
                    let rem = if scrolls && origin >= anc_end {
                        anc_size
                    } else {
                        anc_end - origin
                    };
                    if rem > 0.0 {
                        return rem;
                    }
                }
                at = anc.parent;
            }
            (fallback - origin).max(0.0)
        };
        if content_w <= 0.5
            && !max_zero(&parent.style.max_width)
            && axis_indefinite(kernel, parent.id, false)
        {
            w = restore(false, viewport.0);
        }
        if content_h <= 0.5
            && !max_zero(&parent.style.max_height)
            && axis_indefinite(kernel, parent.id, true)
        {
            h = restore(true, viewport.1);
        }
    }
    Some((parent.frame.x, parent.frame.y, w, h))
}

/// Pre-place newly-mounted visible in-flow page routes whose removal from flow can collapse an
/// indefinite parent or shift visible in-flow siblings, and settle document flow before any
/// half-staged sheet/split blocks are written or any owner updates are sent (preventing transient
/// pre-collapse bands from latching into `observed-max` and avoiding redundant layouts for routes
/// inside definite single-child parents).
pub(super) fn preplace_page_routes<D: exact_runner::DataSource>(
    p: &mut Presenter<D>,
    split: Option<&super::split::Split>,
) -> bool {
    let routes = page_routes(p.host.kernel(), &p.host.roots(), split);
    let newly_in_flow: Vec<(ViewId, HostBlock)> = {
        let kernel = p.host.kernel();
        routes
            .into_iter()
            .filter(|&id| {
                if kernel.host_block(id).is_some() {
                    return false;
                }
                let Some(node) = kernel.node(id) else {
                    return false;
                };
                if node.layout_position().is_out_of_flow() || parent_hidden(kernel, node.key.index)
                {
                    return false;
                }
                let Some(pid) = node.parent else {
                    return false;
                };
                if axis_indefinite(kernel, pid, false) || axis_indefinite(kernel, pid, true) {
                    return true;
                }
                kernel.node(pid).is_some_and(|parent| {
                    parent.children().into_iter().any(|cid| {
                        cid != id
                            && kernel.host_block(cid).is_none()
                            && kernel.node(cid).is_some_and(|c| {
                                !c.layout_position().is_out_of_flow()
                                    && !parent_hidden(kernel, c.key.index)
                            })
                    })
                })
            })
            .filter_map(|id| p.page_block(id).map(|block| (id, block)))
            .collect()
    };
    if newly_in_flow.is_empty() {
        return false;
    }
    let mut changed = false;
    let kernel = p.host.runner_mut().kernel_mut();
    for (id, block) in newly_in_flow {
        changed |= kernel.set_host_block(id, Some(block)).is_ok();
        changed |= kernel
            .set_block_space(id, BlockSpace::Document)
            .unwrap_or(false);
    }
    if changed {
        if let Err(e) = p.host.layout_unauthored() {
            p.host.log(e);
        }
        p.dirty = true;
    }
    changed
}

fn page_routes(
    kernel: &exact_kernel::Kernel,
    roots: &[ViewId],
    split: Option<&super::split::Split>,
) -> Vec<ViewId> {
    let mut routes = Vec::new();
    if let Some(root) = (kernel.preorder_where(roots, |_, props| {
        props.str(PropId::NavigationBack).is_some()
    }))
    .first()
    .copied()
    {
        for stack in &crate::navigation::stacks(kernel, root).1 {
            let kinds: Vec<Presented> = (stack.iter())
                .map(|r| {
                    kernel
                        .node(*r)
                        .map_or(Presented::Pushed, |n| Presented::of(&n))
                })
                .collect();
            for (index, route) in stack.iter().enumerate() {
                if sheet_of(&kinds, index).is_some()
                    || split.is_some_and(|s| s.column(*route).is_some())
                {
                    continue;
                }
                routes.push(*route);
            }
        }
    }
    routes
}

#[cfg(test)]
#[path = "owners_edge_tests.rs"]
mod edge_tests;
#[cfg(test)]
#[path = "owners_tests.rs"]
mod tests;
