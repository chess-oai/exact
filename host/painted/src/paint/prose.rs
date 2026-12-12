//! An outside marker belongs to its item for clipping, opacity and transforms.

use super::*;

/// The marker `item`'s list gives it. `markers` caches each list's labels
/// for the kernel's current epoch.
pub(super) fn marker<'a>(
    markers: &'a mut HashMap<ViewId, HashMap<ViewId, String>>,
    kernel: &Kernel,
    item: &NodeRef<'_>,
) -> Option<&'a str> {
    if item.props.str(PropId::SemanticTag) != Some("li") {
        return None;
    }
    let list = kernel.node(item.parent?)?;
    let markers = markers.entry(list.id).or_insert_with(|| {
        list.list_markers()
            .into_iter()
            .flatten()
            .filter_map(|(item, text)| text.map(|t| (item.id, t)))
            .collect()
    });
    markers.get(&item.id).map(String::as_str)
}

impl Painter {
    pub(super) fn prose_marker(
        &mut self,
        walk: &Walk<'_, '_>,
        item: &NodeRef<'_>,
        rect: Rect4,
        ts: Transform,
    ) {
        let Some(label) = marker(&mut self.markers, walk.scene.kernel, item) else {
            return;
        };
        let style = item.computed_style(StyleMask::INHERITED);
        let p = self
            .text
            .borrow_mut()
            .paragraph(&text_spec(&style, label), None);
        let gap = style.font_size * 0.25;
        let x = if style.direction == exact_kernel::Direction::Rtl {
            rect.0 + rect.2 + gap
        } else {
            rect.0 - p.width - gap
        };
        let y = item
            .child_nodes()
            .find(|c| c.style.display != Display::None && !c.layout_position().is_out_of_flow())
            .map_or(rect.1, |child| {
                rect.1 + self.drawn(&child).y - self.drawn(item).y
            });
        let color = presented_color(walk, item, self.dark)
            .unwrap_or_else(|| rgba(item.text_color().resolve(self.dark)));
        // An outside marker is drawn beside the item's box, and its lines
        // where its indent puts them.
        let (lx, ly, lw, lh) = super::text_shadow::line_bounds(&p);
        self.row_reach(super::bbox(ts, (x + lx, y + ly, lw, lh)));
        self.backend.text(
            &mut self.text.borrow_mut(),
            &p,
            &[RunPaint {
                source: item.id,
                color,
            }],
            (x, y),
            ts,
        );
    }
}

/// Paragraph style and CSS white-space handling for a text node. A caller that
/// replaces its runs must repeat [`crate::text::Spec::collapse_white_space`].
pub fn text_spec(s: &exact_kernel::StyleProps, text: &str) -> crate::text::Spec {
    crate::text::Spec {
        strut: crate::text::Run::from_style("", exact_kernel::TextStyle::from_style(s)),
        runs: vec![crate::text::Run::from_style(
            text,
            exact_kernel::TextStyle::from_style(s),
        )],
        align: s.text_align.physical(s.direction),
        line_clamp: s.line_clamp,
        overflow_wrap: s.overflow_wrap,
        white_space: s.white_space,
        text_wrap_style: s.text_wrap_style,
        direction: s.direction,
        text_indent: s.text_indent,
        text_box_trim: s.text_box_trim,
        text_box_edge: s.text_box_edge,
    }
    .collapse_white_space()
}
