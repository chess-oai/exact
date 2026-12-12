//! The colour a control is painted on, for choosing the ink that reads on a
//! translucent accent ([`look::ink_over`]).
use super::{look, scheme_of, split, stage::Stage, tree_accent_scope, ViewId, Walk};
use crate::presenter::split::Split;

impl super::Painter {
    /// [`read`], for an ink chosen over it. A row cannot keep that ink: a
    /// background above the row changes without a commit in it.
    pub(super) fn ink_ground(&mut self, walk: &Walk<'_, '_>, id: ViewId) -> [u8; 4] {
        self.row_refuse();
        read(walk, id, &self.stage, self.split.as_ref())
    }
}

/// The colour under what `id` draws in its box: the background colours it
/// and its logical parents paint, nearest on top, down to the first opaque
/// one, else to the page. The parents are read from the tree, as `bleed.rs`
/// reads them, with what the stage fills under a route: a sheet's container
/// or a split's pane. A gradient, a picture, a material's backdrop, a
/// sheet's scrim and a group's opacity are not read.
pub(super) fn read(
    walk: &Walk<'_, '_>,
    id: ViewId,
    stage: &Stage,
    split: Option<&Split>,
) -> [u8; 4] {
    let kernel = walk.scene.kernel;
    // A box paints in the nearest scheme presented at or above it, else the
    // walk's.
    let scheme = |id| scheme_of(kernel, walk.scene.presented, id).unwrap_or(walk.frame_dark);
    let mut dark = scheme(id);
    let mut layers = Vec::new();
    let mut at = kernel.node(id);
    let base = 'ground: loop {
        let Some(node) = at else {
            break walk.frame_background;
        };
        let shown = (walk.scene.presented)(node.id);
        let above = match shown.dark {
            Some(_) => node.parent.map_or(walk.frame_dark, scheme),
            None => dark,
        };
        let background = if !stage.bare(&node)
            && node.style.background_clip != exact_kernel::BackgroundClip::Text
            && super::visibility::paints_with(kernel, walk.scene.presented, node.id, walk.reveal)
        {
            let _accent = tree_accent_scope(kernel, &node);
            split::row_background(split, &node, dark)
                .unwrap_or_else(|| shown.background(&node, kernel, dark))
        } else {
            [0; 4]
        };
        let pane = || {
            split
                .filter(|s| s.block(node.id))
                .map(|_| look::page_color(above))
        };
        let under = stage.sheet_ground(node.id).or_else(pane).unwrap_or([0; 4]);
        for fill in [background, under] {
            match fill[3] {
                255 => break 'ground fill,
                0 => {}
                _ => layers.push(fill),
            }
        }
        dark = above;
        at = node.parent.and_then(|parent| kernel.node(parent));
    };
    layers
        .into_iter()
        .rev()
        .fold(base, |base, fill| look::over(fill, base))
}
