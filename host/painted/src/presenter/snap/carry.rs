//! Keeping a resting scroller's saved snap areas across a layout that left them
//! where they were, so that the frame needs no probe paint to read them again.
use super::*;
use exact_kernel::{Kernel, NodeKey, NodeRef, PositionType};

/// The kernel's layout that a scroller's areas along one axis come from. While
/// it stands, a commit elsewhere (a row mounted beside the scroller, a list
/// that grew around it) leaves the areas as they were.
#[derive(PartialEq)]
pub(super) struct AreaLayout {
    node: NodeKey,
    /// The scroller's size, range, borders and `scroll-padding`.
    port: Vec<f32>,
    areas: Vec<Area>,
}

#[derive(PartialEq)]
struct Area {
    key: NodeKey,
    align: SnapAlign,
    stop: bool,
    margin: [f32; 2],
    size: (f32, f32),
    origin: Origin,
    /// The area, then each box around it inside the scroller.
    chain: Vec<(NodeKey, Display, PositionType)>,
}

/// An area's place in its scroller. Both frames are absolute, so it differs by
/// rounding when the two move together; nothing else here may differ at all.
struct Origin(f32, f32);

impl PartialEq for Origin {
    fn eq(&self, other: &Self) -> bool {
        near(self.0, other.0) && near(self.1, other.1)
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.02
}

/// Whether paint can put a box inside a scroller elsewhere than its frame less
/// the scroll, beyond what it is presented with.
fn leaves_flow(kernel: &Kernel, n: &NodeRef<'_>) -> bool {
    n.style.display == Display::None
        || matches!(
            n.layout_position(),
            PositionType::Sticky | PositionType::Fixed
        )
        || kernel.is_top_layer(n.id)
}

impl<D: DataSource> Presenter<D> {
    /// Whether `n` is drawn off its frame: by its transform, an animation, a
    /// press, or `translate-z`, which its parent's `perspective` scales.
    /// `perspective` itself moves no box that stays in its plane.
    fn off_frame(&self, n: &NodeRef<'_>) -> bool {
        self.host.presented(n.id).moves() || n.style.translate_z != 0.
    }

    /// [`AreaLayout`] of `id` along one axis in the kernel's current layout;
    /// `None` where what is painted depends on more than that layout (a
    /// transform, a sticky box's scroll, a list's unmounted rows), or nothing is
    /// painted.
    fn area_layout(&self, id: ViewId, vertical: bool) -> Option<AreaLayout> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let axes = node.style.scroll_snap_type.axes();
        let limits = self.collection_scroll_limits();
        if !(if vertical { axes.1 } else { axes.0 })
            || self.host.content_region().is_some()
            || limits.contains_key(&id)
            || self.host.presented(id).scroll.is_some()
            || (self.host.runner().collection_data())
                .iter()
                .any(|&(view, _, _)| view == id)
        {
            return None;
        }
        let mut up = kernel.node(id);
        while let Some(n) = up {
            if n.style.display == Display::None
                || self.off_frame(&n)
                || self.brush.zoom_bounds(kernel, &n).is_some()
            {
                return None;
            }
            up = n.parent.and_then(|p| kernel.node(p));
        }
        let max = (self.brush)
            .scroll_bounds(
                kernel,
                None,
                &node,
                None,
                &|id| self.host.presented(id),
                self.host.transformed_presented(),
            )
            .max;
        let (f, borders, r) = (node.frame, node.style.border_widths(), &node.style.rare);
        let scrollport = if vertical {
            f.height - borders[0] - borders[2]
        } else {
            f.width - borders[1] - borders[3]
        };
        let pads = if vertical {
            [&r.scroll_padding_top, &r.scroll_padding_bottom]
        } else {
            [&r.scroll_padding_left, &r.scroll_padding_right]
        };
        let env = kernel.env_of(id);
        let mut port = vec![f.width, f.height, max.0, max.1];
        port.extend(borders);
        port.extend(pads.map(|d| d.at_basis(&env, scrollport.max(0.0))));
        let mut areas = Vec::new();
        for (c, align, stop, margin) in area_nodes(kernel, &node, vertical) {
            let area = kernel.node(c)?;
            let mut chain = Vec::new();
            let mut up = Some(c);
            while let Some(at) = up.filter(|&at| at != id) {
                let n = kernel.node(at)?;
                if self.off_frame(&n) || leaves_flow(kernel, &n) {
                    return None;
                }
                chain.push((n.key, n.style.display, n.layout_position()));
                up = n.parent;
            }
            let a = area.frame;
            areas.push(Area {
                key: area.key,
                align,
                stop,
                margin,
                size: (a.width, a.height),
                origin: Origin(a.x - f.x, a.y - f.y),
                chain,
            });
        }
        Some(AreaLayout {
            node: node.key,
            port,
            areas,
        })
    }

    /// [`Presenter::area_layout`] where the last paint put the scroller and
    /// its areas as that layout says (an inline area may differ).
    pub(super) fn painted_area_layout(&self, id: ViewId, vertical: bool) -> Option<AreaLayout> {
        let layout = self.area_layout(id, vertical)?;
        let kernel = self.host.kernel();
        let painted = |id| self.boxes.iter().find(|b| b.id == id);
        let port = painted(id)?;
        let frame = kernel.node(id)?.frame;
        let at = port.scroll.unwrap_or_else(|| self.scroll_of(id));
        let sized = near(port.rect.2, frame.width) && near(port.rect.3, frame.height);
        let placed = layout.areas.iter().all(|area| {
            kernel.node_by_key(area.key).is_some_and(|n| {
                painted(n.id).is_some_and(|b| {
                    near(b.rect.0 - port.rect.0 + at.0, n.frame.x - frame.x)
                        && near(b.rect.1 - port.rect.1 + at.1, n.frame.y - frame.y)
                        && near(b.rect.2, n.frame.width)
                        && near(b.rect.3, n.frame.height)
                })
            })
        });
        (sized && placed).then_some(layout)
    }

    /// Carry the saved areas of each scroller at rest on one of them to the
    /// current layout, where that layout has them as they were: reading them
    /// again takes a paint of the whole tree ([`Presenter::snap_probe_needed`]).
    pub(crate) fn carry_snap_layouts(&mut self) {
        let stamp = self.host.kernel().layout_stamp();
        if !self
            .snap_layout
            .axes
            .values()
            .any(|axis| axis.stamp != stamp && axis.absent != Some(stamp) && axis.layout.is_some())
        {
            return;
        }
        // What a probe does before it paints: scroll anchors, timelines and the
        // stage can each move a scroller or an area in this frame.
        self.settle_before_paint();
        self.sync_stage();
        let stamp = self.host.kernel().layout_stamp();
        let carried: Vec<_> = (self.snap_layout.axes.iter())
            .filter(|(_, axis)| axis.stamp != stamp && axis.absent != Some(stamp))
            .filter(|(&(id, vertical), axis)| {
                let at = self.scroll_of(id);
                !self.snap_busy(id)
                    && axis.rested(if vertical { at.1 } else { at.0 }).is_some()
                    && axis.layout.is_some()
                    && axis.layout == self.area_layout(id, vertical)
            })
            .map(|(&key, _)| key)
            .collect();
        for key in carried {
            if let Some(axis) = self.snap_layout.axes.get_mut(&key) {
                axis.stamp = stamp;
            }
        }
    }
}
