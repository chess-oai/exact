//! Anchor geometry lookup, measurement fast-path, and read-only attached-display
//! probing for block-`anchor()` and enclosing `position-area` popovers (LLP 1021 D2).
use super::*;

impl<D: DataSource> Presenter<D> {
    pub(super) fn enclosing_alert(&self, id: ViewId) -> Option<usize> {
        let k = self.host.kernel();
        std::iter::successors(k.node(id), |n| n.parent.and_then(|p| k.node(p)))
            .find_map(|n| self.alerts.iter().position(|o| o.key == n.key))
    }

    /// Anchor bounds of `id` in `(boxes, inline)`: a painted box directly, or
    /// an inline run's fragments united in its paragraph's space and then
    /// transformed (including `visibility: hidden` runs, as Chromium does).
    pub(super) fn anchor_rect_in(
        &self,
        boxes: &[PaintedBox],
        inline: &std::collections::HashMap<
            ViewId,
            std::rc::Rc<crate::paint::inline_frame::PaintedInline>,
        >,
        id: ViewId,
    ) -> Option<Rect4> {
        if let Some(b) = boxes.iter().find(|b| b.id == id) {
            return Some(b.rect);
        }
        let k = self.host.kernel();
        let node = k.node(id)?;
        if !node.is_inline_run() {
            return None;
        }
        let mut parent = node.parent?;
        let parent_box = loop {
            let pnode = k.node(parent)?;
            if pnode.node_type != NodeType::Text {
                return None;
            }
            if let Some(b) = boxes.iter().find(|b| b.id == parent) {
                break b;
            }
            parent = pnode.parent?;
        };
        let paragraph = inline.get(&parent)?;
        if paragraph.owner() != k.node(parent)?.key || paragraph.run_key(id) != k.arena().key_of(id)
        {
            return None;
        }
        let local = paragraph.local_frame(id)?;
        parent_box.scroll_bounds_of(&parent_box.scroll_mapping()?, local)
    }

    fn has_culled_geometry_ancestor(&self, id: ViewId) -> bool {
        let k = self.host.kernel();
        std::iter::successors(k.node(id), |n| n.parent.and_then(|p| k.node(p))).any(|n| {
            n.style.rare.clip_path.has_path()
                || self.host.presented_clip(n.id).is_some()
                || n.style.backface_visibility == exact_kernel::BackfaceVisibility::Hidden
        })
    }

    /// Projected navigation or sheet-header bar box for `id` in page coordinates.
    pub(super) fn bar_anchor_rect(&mut self, id: ViewId) -> Option<Rect4> {
        let (x, y, w, h) = self.bar_box(id)?;
        let page = self.page_origin();
        Some((x - page.0, y - page.1, w, h))
    }

    /// Resolve `id`'s anchor bounds from the live painted boxes, falling back
    /// to projected bar targets or an unculled geometry probe when an ancestor
    /// `clip-path` or `backface-visibility: hidden` culled it (CSS Anchor
    /// Positioning still reads the box's transformed border box).
    pub(super) fn anchor_rect_live(&mut self, id: ViewId) -> Option<Rect4> {
        self.anchor_rect_in(&self.boxes, &self.brush.inline_text, id)
            .or_else(|| self.bar_anchor_rect(id))
            .or_else(|| {
                if !self.has_culled_geometry_ancestor(id) {
                    return None;
                }
                let (boxes, inline) = self.probe_scene(None, None, true);
                self.anchor_rect_in(&boxes, &inline, id)
            })
    }

    pub(super) fn measure_anchor_card(
        &mut self,
        id: ViewId,
        block: HostBlock,
    ) -> Result<exact_kernel::BlockMeasure, String> {
        let k = self.host.kernel();
        if k.host_block(id) == Some(block) {
            if let Some(node) = k.node(id) {
                let border = (node.frame.width, node.frame.height);
                return Ok(exact_kernel::BlockMeasure {
                    border,
                    used: border,
                    ..Default::default()
                });
            }
        }
        self.host
            .runner_mut()
            .kernel_mut()
            .measure_block(id, block)
            .map_err(|e| format!("popover anchor measurement: {e:?}"))
    }

    /// Read-only post-handler anchor lookup on an attached display. When
    /// `source` sits inside open anchored or `position-area` popovers whose own
    /// sources moved in the same action, resolve their current blocks and
    /// offsets in a private trial layout and copy of `brush.alerts` without
    /// mutating acknowledged state.
    pub(super) fn probe_anchor_source(&mut self, source: ViewId) -> Option<Rect4> {
        let Some(enc) = self.enclosing_alert(source) else {
            if let Some(rect) = self.bar_anchor_rect(source) {
                return Some(rect);
            }
            let (boxes, inline) = self.probe_scene(None, None, true);
            return self.anchor_rect_in(&boxes, &inline, source);
        };
        let mut chain = Vec::new();
        let mut cur = Some(enc);
        while let Some(i) = cur {
            let open = &self.alerts[i];
            if open.modal || self.alert_point(open).is_some() || self.alert_inset_origin(open) {
                break;
            }
            chain.push(i);
            // Strictly decreasing top-layer index bounds the walk to `self.alerts.len()`.
            cur = self
                .invoker_id(open)
                .and_then(|inv| self.enclosing_alert(inv))
                .filter(|&v| v < i);
        }
        if chain.is_empty() {
            if let Some(rect) = self.bar_anchor_rect(source) {
                return Some(rect);
            }
            let (boxes, inline) = self.probe_scene(None, None, true);
            return self.anchor_rect_in(&boxes, &inline, source);
        }
        let _ = self.host.layout();
        let mut alerts = self.brush.alerts.clone();
        let mut trial: Option<exact_kernel::TrialState> = None;
        for i in chain.into_iter().rev() {
            let (boxes, inline) = self.probe_scene(None, Some(&alerts), true);
            let (open_key, anchor_flip, open_anchor, mut history) = {
                let open = &self.alerts[i];
                (
                    open.key,
                    open.anchor_flip,
                    open.anchor,
                    open.placement.clone(),
                )
            };
            let invoker = self.invoker_id(&self.alerts[i]);
            let Some((node_id, f, style, env, has_block)) =
                self.host.kernel().node_by_key(open_key).map(|node| {
                    let style = if anchor_flip.is_some() {
                        node.style.clone()
                    } else {
                        node.placed_style(exact_kernel::StyleMask::INHERITED)
                    };
                    let env = self.host.kernel().env_of(node.id);
                    let has_block = self.host.kernel().host_block(node.id).is_some();
                    (node.id, node.frame, style, env, has_block)
                })
            else {
                continue;
            };
            let blocked = invoker
                .and_then(|inv| self.enclosing_alert(inv))
                .is_some_and(|v| v >= i);
            let (origin, want_block) = if let Some(flipped) = anchor_flip {
                let src = (!blocked).then_some(invoker).flatten().and_then(|inv| {
                    self.anchor_rect_in(&boxes, &inline, inv)
                        .or_else(|| self.bar_anchor_rect(inv))
                });
                let Ok(Some(placed)) =
                    anchor::place(&style, &env, src, self.viewport, flipped, |block| {
                        self.measure_anchor_card(node_id, block)
                    })
                else {
                    continue;
                };
                ((0., placed.y), Some(Some(placed.block)))
            } else {
                let Some(anch) = (!blocked)
                    .then_some(invoker)
                    .flatten()
                    .and_then(|inv| {
                        self.anchor_rect_in(&boxes, &inline, inv)
                            .or_else(|| self.bar_anchor_rect(inv))
                    })
                    .or(open_anchor)
                else {
                    continue;
                };
                let dir = self.host.kernel().document_direction();
                if !has_block {
                    (
                        top::area::origin(
                            &style,
                            &env,
                            dir,
                            anch,
                            (f.width, f.height),
                            self.viewport,
                            &mut history,
                        ),
                        None,
                    )
                } else {
                    let scroll = invoker.map_or((0., 0.), |inv| self.alert_anchor_scroll(inv));
                    let Ok(placement) = top::area::place(
                        &style,
                        &env,
                        dir,
                        anch,
                        self.viewport,
                        scroll,
                        &mut history,
                        |block| {
                            self.host
                                .runner_mut()
                                .kernel_mut()
                                .measure_block(node_id, block)
                        },
                    ) else {
                        continue;
                    };
                    (placement.origin, Some(placement.block))
                }
            };
            if let Some(want) = want_block {
                let k = self.host.kernel();
                if k.host_block(node_id) != want
                    && (want.is_some() || !k.host_block_implied(node_id))
                {
                    if trial.is_none() {
                        trial = self.host.runner_mut().kernel_mut().enter_trial().ok();
                    }
                    if trial.is_some() {
                        let _ = self
                            .host
                            .runner_mut()
                            .kernel_mut()
                            .apply_trial_block(node_id, want);
                    }
                }
            }
            let Some(f) = self.host.kernel().node(node_id).map(|n| n.frame) else {
                continue;
            };
            let origin = if anchor_flip.is_some() {
                let x = self
                    .host
                    .kernel()
                    .viewport_origin(node_id, self.viewport)
                    .map_or(0., |p| p.0);
                (x, origin.1)
            } else {
                origin
            };
            if let Some(existing) = alerts.iter_mut().find(|p| p.key == open_key) {
                existing.offset = (f.x - origin.0, f.y - origin.1);
            }
        }
        let (boxes, inline) = self.probe_scene(None, Some(&alerts), true);
        let rect = self
            .anchor_rect_in(&boxes, &inline, source)
            .or_else(|| self.bar_anchor_rect(source));
        if let Some(saved) = trial {
            self.host.runner_mut().kernel_mut().exit_trial(saved);
        }
        rect
    }
}
