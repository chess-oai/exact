//! @ref LLP 1123, the amendment of 2026-11-29 ("the insets model"), rule 4: every selection is an
//! output of the solve. The scroller each owner registers on each edge is the native binding's, else
//! `navigationScroll`'s, else the first visible candidate in tree order whose edge meets the owner's
//! band there, its contact tested apart from a positive outset; where no scroller meets the bottom
//! band, the bottom edge falls back to the owner's first visible vertical scroller (preferring one
//! with vertical scroll range) so UIKit's `UITabBarController` observes it for
//! `tabBarMinimizeBehavior` when sibling views precede the scroller. A host's native binding is its
//! own, so it wins over what this gives.

use super::block::{owns, replaced_over};
use super::{area, Kernel};
use crate::arena::NodeArena;
use crate::generated::PropId;
use crate::id::ViewId;

/// The edges a registration names, which UIKit's bars observe a scroller on: top, then bottom.
const EDGES: [usize; 2] = [0, 2];

impl Kernel {
    /// Each content owner's registered scroller on its top and bottom edges, by the owner's root.
    /// Where the root's `navigationScroll` names an element, that element on both edges if it
    /// scrolls, and none if it does not. Otherwise, on each edge, the first vertical scroller in tree
    /// order in the owner, not in an owner of its own, laid out with an area and not under a box its
    /// host replaced, whose laid-out edge there lies in the owner's band or at its inner side, within
    /// half a device pixel, whether or not it reaches into the band. Where no candidate meets the
    /// bottom band, the bottom edge takes the first visible vertical scroller in the owner with
    /// vertical scroll range, else the first visible vertical scroller, so UIKit observes it via
    /// `setContentScrollView(_:for: .bottom)` without collapsing a top navigation bar's large title.
    /// None on an edge with no such scroller, and while the owner's band is unavailable.
    pub fn edge_scrollers(&self) -> Vec<(ViewId, [Option<ViewId>; 2])> {
        let arena = &self.arena;
        arena
            .blocks
            .roots()
            .filter(|&s| owns(arena, s))
            .map(|owner| (arena.local_id(owner), self.registered(owner)))
            .collect()
    }

    fn registered(&self, owner: u32) -> [Option<ViewId>; 2] {
        let arena = &self.arena;
        let named = (arena.props(owner).str(PropId::NavigationScroll)).filter(|n| !n.is_empty());
        if let Some(name) = named {
            let found = in_owner(arena, owner)
                .find(|&s| arena.props(s).str(PropId::Id) == Some(name))
                .filter(|&s| {
                    area::scroll_view(arena, s)
                        && !replaced_over(arena, s)
                        && self
                            .laid_out_frame(arena.key(s))
                            .is_some_and(|(f, _)| f.width > 0.0 && f.height > 0.0)
                })
                .map(|s| arena.local_id(s));
            return [found; 2];
        }
        let tolerance = area::tolerance(arena);
        let mut found = [None; 2];
        // Bottom fallback when no scroller meets the bottom band: [overflowing vertically, any].
        let mut fallback = [None; 2];
        for slot in in_owner(arena, owner).filter(|&s| area::scroll_axes(arena, s).1) {
            let shown = (self.laid_out_frame(arena.key(slot)))
                .is_some_and(|(f, _)| f.width > 0.0 && f.height > 0.0);
            let space = area::band_at(self, slot);
            let Some(band) = space.band.filter(|_| shown && !replaced_over(arena, slot)) else {
                continue;
            };
            let id = arena.local_id(slot);
            let edges = space.placed_edges(arena, slot);
            for (i, &e) in EDGES.iter().enumerate() {
                if found[i].is_none() && edges[e] <= band[e] + tolerance {
                    found[i] = Some(id);
                }
            }
            if found[1].is_none() {
                if fallback[1].is_none() {
                    fallback[1] = Some(id);
                }
                if fallback[0].is_none()
                    && arena.observations.scroll_max(self, slot, false) > f64::from(tolerance)
                {
                    fallback[0] = Some(id);
                }
            }
            if found.iter().all(Option::is_some) {
                break;
            }
        }
        if found[1].is_none() {
            found[1] = fallback[0].or(fallback[1]);
        }
        found
    }
}

/// The boxes in `owner`'s subtree in tree order, `owner` first, leaving out each nested owner and
/// top-layer box with its subtree.
fn in_owner(arena: &NodeArena, owner: u32) -> impl Iterator<Item = u32> + '_ {
    let mut stack = vec![owner];
    std::iter::from_fn(move || {
        let slot = stack.pop()?;
        let children = arena.children(slot);
        stack.extend(
            children
                .iter()
                .rev()
                .filter(|&&c| area::holds(arena, c).is_none()),
        );
        Some(slot)
    })
}
