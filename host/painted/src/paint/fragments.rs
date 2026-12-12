//! @ref LLP 1093 D7, D8, D12 — this host's part in multi-column layout. The
//! kernel publishes every box in a flow at its column's place and, for a box
//! that straddles columns, its union frame and fragments. A paragraph is laid
//! out once, at its unfragmented width, and painted in each fragment at the
//! fragment's offset, clipped to it, so the lines it shows are the ones the
//! kernel cut there. Column rules are rectangles centred in the gaps. A hit
//! or a tap sees fragments, never a union's gap.

use super::*;

/// Where a `Text` node paints: its box, its text's origin, its own scroll offset,
/// and the transform it is drawn under.
pub(super) struct TextPlacement {
    pub rect: Rect4,
    pub origin: (f32, f32),
    pub scroll: (f32, f32),
    pub transform: Transform,
}

impl Painter {
    /// A `Text` node: its runs' backgrounds, decorations and glyphs, once,
    /// or once in each of its fragments, inside `own`, its overflow clip, in
    /// its coordinates; `ancestors`: the clip its ancestors put on it, in the
    /// walk's. Its own focus outline is outside that clip.
    pub(super) fn text_node(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &NodeRef<'_>,
        box_paint: &BoxPaint,
        geometry: &BoxGeometry,
        TextPlacement {
            rect,
            origin,
            scroll,
            transform: ts,
        }: TextPlacement,
        (own, ancestors): (Option<&Shape>, Option<Rect4>),
    ) -> Option<(f32, f32)> {
        // Two texts on one baseline keep it when their boxes snap.
        let mut content = geometry.content;
        content.0 = origin.0 + geometry.inset.0;
        content.1 = origin.1 + geometry.inset.1;
        let s = node.style;
        let kernel = walk.scene.kernel;
        let frags = kernel.fragments(node.key).unwrap_or(&[]);
        // The width its lines broke at: a fragmented box's own, not its
        // union's; a multi-column `text`'s column width. Layout's, where the
        // box drawn on whole pixels is a fraction of one narrower or wider.
        let laid = box_paint.content_width(node.frame.width);
        if let Some(item) = kernel.text_item_box(node) {
            content.0 += item.x;
        }
        let width = kernel
            .text_item_box(node)
            .map(|item| item.width)
            .unwrap_or_else(|| match frags.first() {
                Some(g) if kernel.columns(node.key).is_some() => g.width,
                Some(g) => g.width - (node.frame.width - laid),
                None => laid,
            });
        // The kernel measures a Text subtree as one paragraph. Inline
        // descendants deliberately have zero frames, not paint boxes.
        let build = || {
            let computed = node.computed_style(StyleMask::INHERITED);
            let mut spec = text_spec(&computed, "");
            // A fitted paragraph's line box is at its runs' scale (LLP 1116.001 D1.4).
            let strut = exact_kernel::TextStyle::from_style(&computed).scaled(node.fit_scale());
            spec.strut = Run::from_style("", strut);
            spec.shown(
                &node.text_runs(),
                exact_kernel::text::Markup::from_prop(node.props.str(PropId::Markup)),
            )
        };
        let has_inline_text = node.props.str(PropId::Text).is_none()
            && node.children().iter().any(|&c| {
                kernel
                    .node(c)
                    .is_some_and(|n| n.node_type == NodeType::Text && n.is_shown_run())
            });
        let paragraph = if let Some(stamp) = node.paragraph_stamp() {
            // @ref LLP 1043.000 §3 D7 — ordinary text takes the same
            // retained identity path; flow only adds exclusion geometry.
            let shapes: Vec<_> = node
                .flow_shapes()
                .iter()
                .map(|s| s.translate(-geometry.inset.0, -geometry.inset.1))
                .collect();
            let mut text = self.text.borrow_mut();
            text.flow_identified(
                &stamp,
                width,
                &shapes,
                self.accepted_text.get(&node.key),
                &build,
            )
            .or_else(|| {
                has_inline_text
                    .then(|| text.empty_paragraph_identified(&stamp, Some(width), &build))
            })
        } else {
            let spec = build();
            (!spec.is_empty() || has_inline_text)
                .then(|| self.text.borrow_mut().paragraph(&spec, Some(width)))
        };
        let paragraph = paragraph?;
        let mut palette = Vec::new();
        super::inline::text_palette_presented(
            kernel,
            Some(walk.scene.presented),
            node,
            self.dark,
            walk.reveal,
            &mut palette,
        );
        presented_text_colors(walk, node, &paragraph, &mut palette, self.dark);
        let shown_before = self.accepted_text.get(&node.key);
        let roll = (self.numerals)
            .roll(node.key, s.content_transition, shown_before, &paragraph)
            .filter(|_| frags.is_empty());
        if roll.is_some() {
            // Drawn anew each frame it rolls, never kept in a row.
            self.row_refuse();
        }
        walk.text.insert(node.key, paragraph.clone());
        // The canvas recorder leases the same paragraph the paint drew.
        self.row_text(node.key, &paragraph);
        // CSS `text-overflow: ellipsis` in a clipping box: an over-wide line
        // ends in "…" (LLP 1053 G5; paint only).
        let (ox, oy) = effective_overflow(node);
        let shown = (s.text_overflow == exact_kernel::TextOverflow::Ellipsis
            && ox != Overflow::Visible)
            .then(|| paragraph.ellipsized(width))
            .flatten()
            .unwrap_or_else(|| paragraph.clone());
        // An ellipsized line changes in place.
        let roll = roll.filter(|_| Rc::ptr_eq(&shown, &paragraph));
        let backgrounds = if node.props.str(PropId::Text).is_some() {
            Vec::new()
        } else {
            text_backgrounds(
                kernel,
                Some(walk.scene.presented),
                node,
                self.dark,
                walk.reveal,
            )
        };
        let groups = inline_opacity::Groups::capture(kernel, node.id, &palette, |id| {
            (walk.scene.presented)(id).opacity
        });
        // The keyboard's focus where it is in this paragraph, and each node
        // here a `:focus-visible` hold shows, each once: a focus or a hold
        // elsewhere hides neither.
        let presented = walk.scene.presented;
        let focused = walk.scene.focus.filter(|id| self.ringless != Some(*id));
        let mut targets: Vec<ViewId> = Vec::new();
        let mut consider = |id: ViewId| {
            if !targets.contains(&id) && (focused == Some(id) || presented(id).looks[1]) {
                targets.push(id);
            }
        };
        consider(node.id);
        for run in &palette {
            // Up from the run to the paragraph: bounded by the tree's depth.
            let below = |id: Option<ViewId>| id.filter(|id| *id != node.id);
            let mut at = below(Some(run.source));
            while let Some(id) = at {
                consider(id);
                at = below(kernel.node(id).and_then(|n| n.parent));
            }
        }
        let rings: Vec<_> = (targets.into_iter())
            .filter_map(|id| {
                let ringed = kernel.node(id).filter(|n| {
                    n.node_type == NodeType::Text
                        && (n.is_inline_run() || n.props.str(PropId::Href).is_some())
                        && n.props.bool(PropId::Disabled) != Some(true)
                })?;
                let choice = control::focus_ring_for(
                    kernel,
                    &ringed,
                    &presented(id),
                    Some(presented),
                    self.dark,
                );
                match choice {
                    control::FocusRing::Authored(_) => Some((id, choice)),
                    control::FocusRing::Platform { .. } if !look::material() => Some((id, choice)),
                    _ => None,
                }
            })
            .collect();
        // The paragraph's own outline, painted after its own clip goes.
        let mut own_rings = Vec::new();
        let can_overflow = frags.is_empty() && (ox == Overflow::Visible || oy == Overflow::Visible);
        let mut baseline = None;
        let mut at = |painter: &mut Self, shown: &Paragraph, origin: (f32, f32)| {
            if can_overflow {
                painter.row_text_reach(shown, origin, geometry.content, ts);
            }
            if let Some((roll, _)) = &roll {
                // The outgoing number rolls out past the new one's lines.
                let (x, y, w, h) = roll.bounds();
                painter.row_reach(super::bbox(ts, (x + origin.0, y + origin.1, w, h)));
            }
            if baseline.is_none() {
                baseline = shown.baseline_at(origin);
            }
            groups.visit(&mut |paint| match paint {
                inline_opacity::Paint::Begin(index, opacity) => {
                    if opacity < 1. {
                        painter.backend.push_opacity(opacity);
                    }
                    // No run has one: nothing to paint, and the environment costs a walk.
                    if backgrounds.iter().all(Option::is_none) {
                        return;
                    }
                    // A background belongs to its declaring box's group,
                    // including the parts under a more transparent child.
                    let backgrounds: Vec<_> = backgrounds
                        .iter()
                        .map(|b| {
                            let b = b.as_ref()?;
                            let mut layers = std::iter::once(b)
                                .chain(b.outer.iter())
                                .filter(|b| groups.owner(kernel, b.id) == index);
                            let mut b = layers.next()?.clone();
                            b.outer = layers.cloned().collect();
                            Some(b)
                        })
                        .collect();
                    for paint in shown.inline_backgrounds(&backgrounds, &kernel.env_of(node.id)) {
                        // Vertical padding paints past the line box.
                        let (x, y, w, h) = paint.shape().rect;
                        painter.row_reach(super::bbox(ts, (x + origin.0, y + origin.1, w, h)));
                        inline::paint_inline(&mut *painter.backend, &paint, origin, ts);
                    }
                }
                inline_opacity::Paint::Text(range) => painter.text_paint(
                    node,
                    kernel,
                    shown,
                    &palette,
                    origin,
                    rect,
                    ts,
                    walk.reveal,
                    roll.as_ref(),
                    range,
                    Some(walk.scene.presented),
                    walk.frame_dark,
                ),
                inline_opacity::Paint::End(index, opacity) => {
                    for &(ringed, choice) in &rings {
                        let Some(ringed_node) = kernel.node(ringed) else {
                            continue;
                        };
                        if groups.owner(kernel, ringed) != index {
                            continue;
                        }
                        for mut shape in inline::focus_fragments(kernel, shown, &palette, ringed) {
                            shape.rect.0 += origin.0;
                            shape.rect.1 += origin.1;
                            match ringed == node.id {
                                true => own_rings.push((shape, choice)),
                                false => painter.paint_focus_ring(&ringed_node, choice, &shape, ts),
                            }
                        }
                    }
                    if opacity < 1. {
                        painter.backend.pop_opacity();
                    }
                }
            });
        };
        if let Some(clip) = own {
            self.backend.push_clip(clip, ts);
        }
        if frags.is_empty() {
            // The kernel places the anonymous text item.
            at(
                self,
                &shown,
                (content.0, content.1 + kernel.text_line_offset(node)),
            );
        }
        for g in frags {
            if g.lines.0 == g.lines.1 {
                continue;
            }
            let shown = shown.line_fragment(g.lines.0 as usize..g.lines.1 as usize);
            let column = Shape::rect((
                rect.0 - scroll.0 + g.x,
                rect.1 - scroll.1 + g.y,
                g.width,
                g.height,
            ));
            // A column past the box's own is drawn outside it, as far as
            // the clips around its lines let it. The box's own is cut before
            // it is transformed: it reaches a million points on a visible
            // axis, which a rotation would turn onto both.
            let kept = own.map_or(column.rect, |o| super::intersect(column.rect, o.rect));
            let drawn = super::bbox(ts, kept);
            let drawn = ancestors.map_or(drawn, |c| super::intersect(drawn, c));
            if kept.2 > 0. && kept.3 > 0. && drawn.2 > 0. && drawn.3 > 0. {
                self.row_reach(drawn);
            }
            self.backend.push_clip(&column, ts);
            at(self, &shown, (content.0 + g.dx, content.1 + g.dy));
            self.backend.pop_clip();
        }
        if let Some(inline) = inline_frame::Captured::new(
            kernel,
            Some(walk.scene.presented),
            node,
            &paragraph,
            &palette,
        ) {
            let local_origin = (
                geometry.inset.0 + kernel.text_item_box(node).map_or(0., |item| item.x),
                geometry.inset.1
                    + if frags.is_empty() {
                        kernel.text_line_offset(node)
                    } else {
                        0.
                    },
            );
            let inline = inline.place(
                origin,
                (rect.0 - scroll.0, rect.1 - scroll.1, rect.2, rect.3),
                local_origin,
                frags,
                own.map(inline_frame::OverflowClip::from_shape),
                ts,
            );
            self.highlight_reader(&inline);
            self.row_inline(node.id, &inline);
            walk.inline.insert(node.id, inline);
        }
        if own.is_some() {
            self.backend.pop_clip();
        }
        // An outline is outside the border box, where the box's own
        // `overflow` clips nothing (CSS UI 4 §3.4, CSS Overflow 3 §3).
        for (shape, choice) in own_rings {
            self.paint_focus_ring(node, choice, &shape, ts);
        }
        baseline
    }

    /// A multi-column container's `column-rule`: centred in each gap between
    /// two columns that both hold a box, as tall as the columns, under the
    /// columns' contents (D7). A rule wider than its gap moves no column.
    pub(super) fn column_rules(
        &mut self,
        kernel: &Kernel,
        node: &NodeRef<'_>,
        rect: Rect4,
        ts: Transform,
    ) {
        let s = node.style;
        let width = s.column_rule_width;
        if s.column_rule_style != exact_kernel::ColumnRuleStyle::Solid || width <= 0.0 {
            return;
        }
        let Some(columns) = kernel.columns(node.key) else {
            return;
        };
        let current = node
            .computed_style(StyleMask::of(StyleId::TextColor))
            .text_color;
        let color = rgba(s.column_rule_color.unwrap_or(current).resolve(self.dark));
        for pair in columns.columns.windows(2) {
            let [a, b] = [pair[0], pair[1]];
            if !(a.holds && b.holds) {
                continue;
            }
            // The gap's middle, whichever side the next column is on.
            let (left, right) = if b.x >= a.x {
                (a.x + a.width, b.x)
            } else {
                (b.x + b.width, a.x)
            };
            let x = rect.0 + (left + right) / 2.0 - width / 2.0;
            let shape = Shape::rect((x, rect.1 + a.y, width, a.height.max(b.height)));
            // A rule wider than its gap paints past the box.
            self.row_reach(super::bbox(ts, shape.rect));
            self.backend.fill(&shape, color, ts);
        }
    }
}

/// Whether a point (viewport points) inside a painted box hits it: a box
/// with fragments only inside one, never in its union's gap (D8).
pub(crate) fn hits(kernel: &Kernel, b: &PaintedBox, x: f32, y: f32) -> bool {
    let b = b.for_hit();
    let Some(frags) = kernel
        .node(b.id)
        .and_then(|node| kernel.fragments(node.key))
    else {
        return true;
    };
    fragment_point(&b, x, y).is_some_and(|(x, y)| frags.iter().any(|g| g.contains(x, y)))
}

/// A point (viewport points) in the space `b`'s fragments are laid out in. A
/// text's fragments are its columns, which its own scroll moves with its lines.
fn fragment_point(b: &PaintedBox, x: f32, y: f32) -> Option<(f32, f32)> {
    let Some((tx, ty)) = b.text_origin else {
        return b.local_point(x, y);
    };
    let inverse = crate::placement::inverse(b.scroll_mapping()?)?;
    let (x, y) = crate::placement::map(&inverse, x, y);
    Some((x - tx, y - ty))
}

/// Resolve `node`'s painted hit slop once at paint time, `None` when zero.
pub(super) fn node_hit_slop(kernel: &Kernel, node: &NodeRef<'_>) -> Option<Box<[f32; 4]>> {
    if !node.style.may_have_hit_slop() {
        return None;
    }
    let slop = node.style.hit_slop(&kernel.env_of(node.id));
    (slop[0] + slop[1] + slop[2] + slop[3] > 0.0).then(|| Box::new(slop))
}

/// Whether a point outside a painted box is in its hit slop
/// (`StyleProps::hit_slop`, Charlie, 2026-11-10): the box's own rectangle
/// grown in its own space, under the clips it was painted with. A box placed
/// by a perspective takes none.
pub(crate) fn slop_hits(kernel: &Kernel, b: &PaintedBox, x: f32, y: f32) -> bool {
    slopped(kernel, b).is_some_and(|b| b.contains(x, y))
}

/// Whether a point is in `b`'s acknowledged-frame painted hit slop without
/// reading the live kernel.
pub(crate) fn painted_slop_hits(b: &PaintedBox, x: f32, y: f32) -> bool {
    let Some(&slop) = b.hit_slop.as_deref() else {
        return false;
    };
    slopped_by(b, slop).is_some_and(|b| b.contains(x, y))
}

/// Where `b`'s hit slop takes hits, before its clips; none without slop.
pub(crate) fn slop_bounds(kernel: &Kernel, b: &PaintedBox) -> Option<Rect4> {
    slopped(kernel, b).map(|b| b.rect)
}

/// Union `drawn` with every box and inline hit-slop reach in a kept row.
pub(super) fn row_slop_bounds(
    kernel: &Kernel,
    boxes: &[PaintedBox],
    inline: &[(ViewId, Rc<inline_frame::PaintedInline>)],
    mut drawn: Rect4,
) -> Rect4 {
    for b in boxes {
        if let Some(r) = slop_bounds(kernel, b) {
            drawn = rows::union(Some(drawn), r);
        }
    }
    for (_, p) in inline {
        if let Some(r) = p.slop_viewport_bounds(kernel) {
            drawn = rows::union(Some(drawn), r);
        }
    }
    drawn
}

/// `b` grown by its hit slop, for a hit test.
fn slopped(kernel: &Kernel, b: &PaintedBox) -> Option<PaintedBox> {
    let node = kernel.node(b.id)?;
    if !node.style.may_have_hit_slop() {
        return None;
    }
    let slop = node.style.hit_slop(&kernel.env_of(node.id));
    slopped_by(b, slop)
}

fn slopped_by(b: &PaintedBox, [t, r, bottom, l]: [f32; 4]) -> Option<PaintedBox> {
    if t + r + bottom + l <= 0.0 {
        return None;
    }
    let mut b = b.for_hit();
    if b.projective.is_some() {
        return None;
    }
    let grow = |q: Rect4| (q.0 - l, q.1 - t, q.2 + l + r, q.3 + t + bottom);
    match b.affine {
        Some((ts, local)) => {
            b.affine = Some((ts, grow(local)));
            b.rect = bbox(ts, grow(local));
        }
        None => b.rect = grow(b.rect),
    }
    Some(b)
}

/// Where the agent's `tap` aims on a box with fragments: a fragment's
/// centre, not the union's, which may be a gap (D12). On a text it is the
/// centre of the first column's part its own scroll leaves inside its box.
pub(crate) fn center(kernel: &Kernel, b: &PaintedBox) -> Option<(f32, f32)> {
    let b = b.for_hit();
    let frags = kernel.fragments(kernel.node(b.id)?.key)?;
    let mapping = b.scroll_mapping()?;
    let (px, py) = match b.text_origin {
        Some((tx, ty)) => {
            let shown = b.scroll_rect();
            let columns = frags
                .iter()
                .map(|g| (tx + g.x, ty + g.y, g.width, g.height));
            let first = columns.clone().next()?;
            let (x, y, w, h) = columns
                .map(|column| super::intersect(column, shown))
                .find(|r| r.2 > 0.0 && r.3 > 0.0)
                .unwrap_or(first);
            (x + w / 2.0, y + h / 2.0)
        }
        None => {
            let g = frags.first()?;
            let rect = b.scroll_rect();
            (rect.0 + g.x + g.width / 2.0, rect.1 + g.y + g.height / 2.0)
        }
    };
    let (cx, cy) = crate::placement::map(&mapping, px, py);
    (cx.is_finite() && cy.is_finite()).then_some((cx, cy))
}
