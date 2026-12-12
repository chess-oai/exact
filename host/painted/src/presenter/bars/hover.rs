//! Pointer hover and cursor resolution for projected Material 3 top and bottom
//! bar panes (`expo/exact#3625`).
use super::*;

impl<D: DataSource> Presenter<D> {
    /// Resolve the authored node under (`x`, `y`) points of bar `which` and the bar's container root.
    #[cfg(any(target_os = "android", test))]
    fn bar_hit_at(
        &self,
        which: i32,
        (x, y): (f32, f32),
    ) -> Option<(Option<usize>, Option<ViewId>, Option<ViewId>)> {
        let layout = match which {
            TOP => &self.bars.top.as_ref()?.layout,
            BOTTOM => &self.bars.bottom.as_ref()?.layout,
            _ => return None,
        };
        let (w, h) = layout.size;
        if x < 0.0 || y < 0.0 || x >= w || y >= h {
            return None;
        }
        let raw = layout.target_at(x, y);
        let enabled = raw.filter(|i| layout.targets[*i].enabled);
        let root = self.bar_nodes()[usize::from(which == BOTTOM)];
        let node = raw.and_then(|i| match layout.targets[i].what {
            What::Item(id) | What::Tab(id) => Some(id),
            What::Up => self
                .bars
                .top
                .as_ref()
                .and_then(|s| self.bar_back_controls(s.plan.route, false).next()),
        });
        Some((enabled, node.or(root), root))
    }

    /// A mouse or pen above the screen hovering bar `which`, at (`x`, `y`) points
    /// from the bar's top left, or leaving it (`None`).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn bar_hover(
        &mut self,
        which: i32,
        kind: PointerKind,
        at: Option<(f32, f32)>,
        now_ms: f64,
    ) -> Result<(), String> {
        debug_assert_ne!(kind, PointerKind::Touch, "a finger hovers nothing");
        self.advance_overdue(now_ms);
        let held = self.held_down() || self.pressed & (32 | 64) != 0;
        if !held {
            self.pointer_kind = kind;
            self.pointers.pen_above = kind == PointerKind::Pen && at.is_some();
        }
        let Some((x, y)) = at else {
            self.clear_bar_hover(which);
            self.hover_point = None;
            let error = self.hover_node_within(None, None, now_ms);
            self.refresh_feedback();
            return error.map_or(Ok(()), Err);
        };
        if held {
            return Ok(());
        }
        if self.sheet_open() || self.stage_draws_bars() {
            self.clear_bar_hover(which);
            self.hover_point = None;
            let error = self.hover_node_within(None, None, now_ms);
            self.refresh_feedback();
            return error.map_or(Ok(()), Err);
        }
        self.sync_bars();
        let hit = self.bar_hit_at(which, (x, y));
        let next = hit.and_then(|(enabled, _, _)| enabled.map(|i| (which, i)));
        if self.bars.hovered != next {
            self.bars.hovered = next;
            self.bars.revision += 1;
            self.executor.notify();
        }
        self.hover_point = None;
        let (node, root) = hit.map_or((None, None), |(_, node, root)| (node, root));
        let error = self.hover_node_within(node, root, now_ms);
        self.refresh_feedback();
        error.map_or(Ok(()), Err)
    }

    /// Clear the visual hover state on bar `which`.
    pub(crate) fn clear_bar_hover(&mut self, which: i32) {
        if self.bars.hovered.is_some_and(|(bar, _)| bar == which) {
            self.bars.hovered = None;
            self.bars.revision += 1;
            self.executor.notify();
        }
    }

    /// CSS `cursor` at (`x`, `y`) points inside bar `which`, or `Auto` if hidden or outside.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn bar_cursor(&self, which: i32, (x, y): (f32, f32)) -> exact_kernel::Cursor {
        if self.sheet_open() || self.stage_draws_bars() {
            return exact_kernel::Cursor::Auto;
        }
        let Some((_, Some(node), _)) = self.bar_hit_at(which, (x, y)) else {
            return exact_kernel::Cursor::Auto;
        };
        self.host
            .kernel()
            .node(node)
            .map_or(exact_kernel::Cursor::Auto, |n| {
                n.computed_style(exact_kernel::StyleMask::INHERITED).cursor
            })
    }
}
