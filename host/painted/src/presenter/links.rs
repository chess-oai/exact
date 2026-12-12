//! A followed link (LLP 1038 §7; LLP 1045 D4): a press on a Markdown
//! reader's link run, an inline run's `href` or a `link href` follows it,
//! as the web's same-document link and Apple's `ExactSession.follow` do. A
//! path naming one of the app's routes is a location for the navigation
//! root's `navigate`; an `http`, `https`, `mailto` or `tel` target leaves
//! the app: the host's shell (LLP 1115.001 D5) or its URL opener opens it,
//! and a host with neither, which has no browser, logs it instead.
use super::*;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) type FileViewer =
    Box<dyn Fn(&str, &str, Option<&[std::path::PathBuf; 3]>, &str) -> Result<(), String>>;

/// A link that takes a press.
pub(crate) struct PressLink {
    pub(crate) owner: ViewId,
    /// An inert or disabled link takes the press with no destination.
    pub(crate) href: Option<String>,
}

#[derive(Clone, Copy)]
pub(super) struct InlineHitMode {
    pub(super) fallback_owner: bool,
    pub(super) window_drag: bool,
    pub(super) live: bool,
    pub(super) retained: bool,
    pub(super) outer: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineHit {
    Miss,
    Hit(ViewId),
    /// The acknowledged picture picked an inline run that failed live validation.
    Cancelled,
}

pub(super) type InlineBoxes = HashMap<ViewId, Rc<crate::paint::inline_frame::PaintedInline>>;

impl<D: DataSource> Presenter<D> {
    /// Use the desktop carrier's native file previewer for `showFile(path, title=)` (LLP 1069.012).
    pub fn set_file_viewer(
        &mut self,
        open: impl Fn(&str, &str, Option<&[std::path::PathBuf; 3]>, &str) -> Result<(), String>
            + 'static,
    ) {
        self.file_viewer = Some(Box::new(open));
    }

    /// The link under the point in a painted paragraph, else the nearest
    /// `href` at or above the hit. A link's own handler takes precedence.
    pub(crate) fn link_at(&self, hit: ViewId, point: Option<(f32, f32)>) -> Option<PressLink> {
        let kernel = self.host.kernel();
        let node = kernel.node(hit)?;
        if let Some(run) = point
            .filter(|_| node.node_type == NodeType::Text)
            .and_then(|(x, y)| self.run_link_target(hit, x, y, PaintHit::Published))
        {
            return run;
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            let node = kernel.node(id)?;
            if self.brush.region_blocks_action(id) {
                if let Some((_, action)) = self
                    .host
                    .content_region()
                    .and_then(|region| self.brush.retained_action_node(region, id))
                {
                    if let Some(href) = &action.href {
                        return matches!(action.press, crate::paint::ActionSlot::Absent)
                            .then(|| self.press_link(id, hit, href));
                    }
                }
            } else if let Some(href) = node.props.link() {
                return self
                    .unhandled_href(id, href)
                    .map(|href| self.press_link(id, hit, href));
            }
            at = node.parent;
        }
        None
    }

    /// The link a press follows when its `target` was chosen before the
    /// release at `point`: for a mouse click, the node its down and up share;
    /// for a finger, the node it first touched. A click activates its target
    /// and the target's ancestors, so the link is at or above `target`, and a
    /// link run under `point` inside `target` is ignored. A Markdown run has
    /// no node of its own, so its link counts as `target`'s.
    pub(crate) fn target_link(&self, target: ViewId, point: (f32, f32)) -> Option<PressLink> {
        self.link_at(target, Some(point))
            .filter(|link| link.owner == target || self.is_inside(target, link.owner))
            .or_else(|| self.link_at(target, None))
    }

    /// A link activated directly by a key, bar item or accessibility action.
    pub(super) fn link_on(&self, id: ViewId) -> Option<PressLink> {
        let node = self.host.kernel().node(id)?;
        let href = self.unhandled_href(id, node.props.link()?)?;
        Some(self.press_link(id, id, href))
    }

    fn unhandled_href<'a>(&self, id: ViewId, href: &'a str) -> Option<&'a str> {
        (!self
            .host
            .runner()
            .handlers_of(id)
            .contains(&EventKind::Press))
        .then_some(href)
    }

    pub(super) fn press_link(&self, owner: ViewId, hit: ViewId, href: &str) -> PressLink {
        let kernel = self.host.kernel();
        let disabled = std::iter::successors(kernel.node(hit), |node| {
            node.parent.and_then(|parent| kernel.node(parent))
        })
        .any(|node| node.props.bool(PropId::Disabled) == Some(true));
        let enabled = !disabled && !self.host.authored_visibility(hit).1;
        PressLink {
            owner,
            href: enabled.then(|| href.to_owned()),
        }
    }

    /// Whether the press reaches `target` before the link on its listener path.
    pub(crate) fn link_listener(
        &self,
        hit: ViewId,
        target: ViewId,
        link: Option<&PressLink>,
    ) -> bool {
        let Some(link) = link else {
            return true;
        };
        let kernel = self.host.kernel();
        // A link run inside the hit paragraph takes the press at the paragraph.
        if kernel
            .node(link.owner)
            .is_some_and(|node| node.node_type == NodeType::Text)
            && self.is_inside(link.owner, hit)
        {
            return false;
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            if id == link.owner {
                return false;
            }
            if id == target {
                return true;
            }
            at = kernel
                .node(id)
                .and_then(|node| self.kernel_listener_parent(&node));
        }
        true
    }

    /// The nearest `press` handler and the link to follow. A link with no
    /// `press` of its own stops the press from reaching handlers above it on
    /// the listener path.
    pub(crate) fn press_targets(
        &self,
        hit: ViewId,
        point: Option<(f32, f32)>,
    ) -> (Option<ViewId>, Option<PressLink>) {
        self.press_targets_for(hit, self.link_at(hit, point))
    }

    /// `press_targets` for a press on `hit` that follows `link`.
    pub(crate) fn press_targets_for(
        &self,
        hit: ViewId,
        link: Option<PressLink>,
    ) -> (Option<ViewId>, Option<PressLink>) {
        let target = self
            .handler_target(hit, EventKind::Press)
            .filter(|&target| self.link_listener(hit, target, link.as_ref()));
        (target, link)
    }

    pub(crate) fn follow_press_link(
        &mut self,
        from: ViewId,
        link: PressLink,
        now_ms: f64,
    ) -> Option<ViewId> {
        self.follow(link.owner, &link.href?, now_ms);
        Some(from)
    }

    /// The glyph under a point in `id`'s painted paragraph, and its run's
    /// link: a Markdown run's own target, or an inline run's `href` (its
    /// leaf or an inline ancestor below the paragraph).
    pub(super) fn run_link(&self, id: ViewId, x: f32, y: f32) -> Option<String> {
        self.run_link_with(id, x, y, PaintHit::Published)
    }

    pub(super) fn run_link_with(
        &self,
        id: ViewId,
        x: f32,
        y: f32,
        mode: PaintHit,
    ) -> Option<String> {
        self.run_link_target(id, x, y, mode).flatten()?.href
    }

    fn run_link_target(
        &self,
        id: ViewId,
        x: f32,
        y: f32,
        mode: PaintHit,
    ) -> Option<Option<PressLink>> {
        let _roles = self.host.runner().bind_roles();
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if node.props.str(PropId::Markup) == Some("markdown") {
            let run = self.markdown_run_at(id, x, y)?;
            let href = &self.paragraph(id)?.runs().get(run)?.href;
            return (!href.is_empty()).then(|| Some(self.press_link(id, id, href)));
        }
        let inline = self.brush.inline_text.get(&id)?;
        let b = self.boxes.iter().find(|b| b.id == id)?.for_hit();
        if !b.clips_allow(x, y) {
            return None;
        }
        let inv = crate::placement::inverse(b.scroll_mapping()?)?;
        let (sx, sy) = crate::placement::map(&inv, x, y);
        if !inline.overflow_allows(sx, sy) {
            return None;
        }
        let retained = self.brush.region_blocks_action(id);
        let live = mode == PaintHit::Current && !retained;
        let slop = (!b.projected()).then(|| inline.slop_read(kernel, live, retained));
        let allowed = |view| self.display.allows(kernel, view) && (!live || self.host.paints(view));
        let hit = inline.run_at(kernel, sx, sy, live, slop, false, allowed)?;
        let valid = live || (inline.node_intact(kernel, hit) && allowed(hit));
        let mut at = Some(hit);
        let mut saw_press = false;
        if retained {
            let region = self.host.content_region()?;
            let mut blocked = false;
            while let Some(leaf_id) = at {
                debug_assert_ne!(leaf_id, id);
                if let Some((_, action)) = self.brush.retained_action_node(region, leaf_id) {
                    blocked |= action.blocked;
                    let has_press = !matches!(action.press, crate::paint::ActionSlot::Absent);
                    if let Some(href) = &action.href {
                        let link = (!has_press).then(|| {
                            let live_matches = !blocked
                                && valid
                                && kernel.node(leaf_id).is_some_and(|n| {
                                    n.props.link() == Some(href.as_ref())
                                        && !self
                                            .host
                                            .runner()
                                            .handlers_of(leaf_id)
                                            .contains(&EventKind::Press)
                                });
                            if live_matches {
                                self.press_link(leaf_id, hit, href)
                            } else {
                                PressLink {
                                    owner: leaf_id,
                                    href: None,
                                }
                            }
                        });
                        return Some(link);
                    }
                    saw_press |= has_press;
                }
                at = inline.parent_of(leaf_id);
            }
            return saw_press.then_some(None);
        }
        if !valid {
            return Some(None);
        }
        while let Some(leaf_id) = at {
            debug_assert_ne!(leaf_id, id);
            let leaf = kernel.node(leaf_id)?;
            if allowed(leaf_id) {
                let has_press = self
                    .host
                    .runner()
                    .handlers_of(leaf_id)
                    .contains(&EventKind::Press);
                if let Some(href) = leaf.props.link() {
                    let link = (!has_press).then(|| self.press_link(leaf_id, hit, href));
                    return Some(link);
                }
                saw_press |= has_press;
            }
            at = inline.parent_of(leaf_id);
        }
        saw_press.then_some(None)
    }

    /// Markdown link run index under `(x, y)` in paragraph `id`.
    fn markdown_run_at(&self, id: ViewId, x: f32, y: f32) -> Option<usize> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let paragraph = self.paragraph(id)?;
        let b = self.boxes.iter().find(|b| b.id == id)?.for_hit();
        let content = exact_kernel::svg::scene::content_box(kernel, &node);
        let (sx, sy) =
            crate::placement::map(&crate::placement::inverse(b.scroll_mapping()?)?, x, y);
        let (tx, ty) = b.text_origin?;
        let (mut px, mut py) = (sx - tx, sy - ty);
        let lines = if let Some(fragments) = kernel.fragments(node.key) {
            // Columns move with the text's own scroll, as its origin does.
            let fragment = fragments.iter().find(|g| g.contains(px, py))?;
            px -= fragment.dx;
            py -= fragment.dy;
            fragment.lines.0 as usize..fragment.lines.1 as usize
        } else {
            py -= kernel.text_line_offset(&node);
            0..usize::MAX
        };
        let (px, py) = (
            px - content.0 - kernel.text_item_box(&node).map_or(0.0, |i| i.x),
            py - content.1,
        );
        paragraph
            .layout_runs()
            .zip(paragraph.baselines())
            .enumerate()
            .filter(|(i, _)| lines.contains(i))
            .flat_map(|(_, (l, b))| l.glyphs.iter().map(move |g| (g, *b, l.run_base)))
            .find(|(g, b, _)| {
                (g.x..g.x + g.w).contains(&px)
                    && (*b - g.font_size * 1.05..*b + g.font_size * 0.35).contains(&py)
            })
            .map(|(g, _, base)| g.run(base))
    }

    /// Whether `node` stays the hit when a press reaches an action above it,
    /// so dispatch sees it on the way: disabled, `retain-focus` or hidden by
    /// its author.
    fn keeps_hit(&self, node: &exact_kernel::NodeRef<'_>) -> bool {
        node.props.bool(PropId::Disabled) == Some(true)
            || node.props.bool(PropId::RetainFocus) == Some(true)
            || self.host.authored_visibility(node.id).1
    }

    fn resolve_inline_target(
        &self,
        paragraph_id: ViewId,
        hit: ViewId,
        mode: InlineHitMode,
        inline: &crate::paint::inline_frame::PaintedInline,
    ) -> Option<ViewId> {
        let kernel = self.host.kernel();
        if mode.retained {
            let region = self.host.content_region()?;
            let mut at = Some(hit);
            while let Some(leaf_id) = at {
                debug_assert_ne!(leaf_id, paragraph_id);
                if self
                    .brush
                    .retained_action_node(region, leaf_id)
                    .is_some_and(|(_, action)| {
                        !matches!(action.press, crate::paint::ActionSlot::Absent)
                            || action.href.is_some()
                    })
                {
                    // Retained dispatch validates the entire ancestor chain from `hit`
                    // up to the action owner, so always preserve the hit child.
                    return Some(hit);
                }
                at = inline.parent_of(leaf_id);
            }
            return None;
        }
        debug_assert!(
            mode.live || (inline.node_intact(kernel, hit) && self.display.allows(kernel, hit)),
            "the caller validates the run first"
        );
        let mut at = Some(hit);
        let mut child_restricts = false;
        while let Some(leaf_id) = at {
            debug_assert_ne!(leaf_id, paragraph_id);
            let leaf = kernel.node(leaf_id)?;
            if self.display.allows(kernel, leaf_id)
                && (leaf.props.link().is_some()
                    || leaf.props.str(PropId::ContextPopover).is_some()
                    || leaf.props.str(PropId::Popovertarget).is_some()
                    || exact_kernel::Invocation::of(kernel, &leaf).is_some()
                    || mode.window_drag && leaf.style.mask.has(exact_kernel::StyleId::AppRegion)
                    || self.host.runner().handlers_of(leaf_id).iter().any(|kind| {
                        matches!(
                            kind,
                            EventKind::Press
                                | EventKind::Contextmenu
                                | EventKind::Hover
                                | EventKind::Dblclick
                                | EventKind::Pointerdown
                                | EventKind::Pointerup
                        )
                    }))
            {
                return Some(
                    if child_restricts
                        || !inline
                            .is_eligible(kernel, leaf_id, mode.live, &mut |v| self.host.paints(v))
                    {
                        hit
                    } else {
                        leaf_id
                    },
                );
            }
            child_restricts |= self.keeps_hit(&leaf);
            at = inline.parent_of(leaf_id);
        }
        None
    }

    pub(super) fn inline_hit_for(
        &self,
        b: &PaintedBox,
        x: f32,
        y: f32,
        mode: InlineHitMode,
    ) -> InlineHit {
        if b.text_origin.is_none() {
            return InlineHit::Miss;
        }
        let _roles = self.host.runner().bind_roles();
        let kernel = self.host.kernel();
        let id = b.id;
        let Some(node) = kernel.node(id) else {
            return InlineHit::Miss;
        };
        if node.node_type != NodeType::Text || node.props.str(PropId::Text).is_some() {
            return InlineHit::Miss;
        }
        let Some(inline) = self.brush.inline_text.get(&id) else {
            return InlineHit::Miss;
        };
        let Some(inv) = b
            .for_hit()
            .scroll_mapping()
            .and_then(crate::placement::inverse)
        else {
            return InlineHit::Miss;
        };
        let (sx, sy) = crate::placement::map(&inv, x, y);
        if !inline.overflow_allows(sx, sy) {
            return InlineHit::Miss;
        }
        let slop = (!b.projected()).then(|| inline.slop_read(kernel, mode.live, mode.retained));
        let allowed =
            |view| self.display.allows(kernel, view) && (!mode.live || self.host.paints(view));
        let Some(run) = inline.run_at(kernel, sx, sy, mode.live, slop, mode.outer, allowed) else {
            return InlineHit::Miss;
        };
        // The winner comes from the acknowledged picture: one since removed
        // or hidden cancels the hit rather than passing it to a neighbour.
        if !(mode.live || (inline.node_intact(kernel, run) && allowed(run))) {
            return InlineHit::Cancelled;
        }
        if let Some(target) = self.resolve_inline_target(id, run, mode, inline) {
            return InlineHit::Hit(target);
        }
        // A run with no action of its own passes its press to the paragraph.
        // It stays the hit when a node on its way keeps the hit, and in a
        // retained picture, whose route validates the chain from the run.
        let keeps_hit = inline
            .chain(run)
            .any(|view| kernel.node(view).is_none_or(|node| self.keeps_hit(&node)));
        InlineHit::Hit(if mode.fallback_owner && !mode.retained && !keeps_hit {
            id
        } else {
            run
        })
    }

    pub(super) fn paragraph_inline_slop_contains(&self, b: &PaintedBox, x: f32, y: f32) -> bool {
        if b.projected() || b.text_origin.is_none() || !b.clips_allow(x, y) {
            return false;
        }
        let Some(inline) = self.brush.inline_text.get(&b.id) else {
            return false;
        };
        let kernel = self.host.kernel();
        let retained = self.brush.region_blocks_action(b.id);
        let slop_read = inline.slop_read(kernel, false, retained);
        if !inline.slop_may_hit_for(kernel, b, x, y, slop_read) {
            return false;
        }
        let Some(inv) = b.scroll_mapping().and_then(crate::placement::inverse) else {
            return false;
        };
        let (sx, sy) = crate::placement::map(&inv, x, y);
        let mut allowed = |view| self.display.allows(kernel, view);
        inline.overflow_allows(sx, sy)
            && inline
                .slop_run_at(kernel, sx, sy, false, slop_read, &mut allowed)
                .is_some_and(|view| inline.node_intact(kernel, view) && allowed(view))
    }

    pub(super) fn inline_feedback_contains(&self, id: ViewId, x: f32, y: f32) -> bool {
        let kernel = self.host.kernel();
        if !self.display.allows(kernel, id) {
            return false;
        }
        let Some(parent) = self.inline_block(id) else {
            return false;
        };
        let Some(b) = self
            .boxes
            .iter()
            .find(|b| b.id == parent)
            .map(PaintedBox::for_hit)
        else {
            return false;
        };
        if !b.clips_allow(x, y) {
            return false;
        }
        let Some(inline) = self.brush.inline_text.get(&parent) else {
            return false;
        };
        let Some(inv) = b.scroll_mapping().and_then(crate::placement::inverse) else {
            return false;
        };
        let (sx, sy) = crate::placement::map(&inv, x, y);
        let retained = self.brush.region_blocks_action(parent);
        let slop_read = inline.slop_read(kernel, false, retained);
        inline.overflow_allows(sx, sy)
            && inline.contains_feedback(
                kernel,
                id,
                sx,
                sy,
                !b.projected(),
                false,
                slop_read,
                |view| self.display.allows(kernel, view),
            )
    }

    /// The paragraph whose paint box the inline node `id` shares.
    pub(super) fn inline_block(&self, id: ViewId) -> Option<ViewId> {
        self.inline_block_in(id, &self.boxes)
    }

    fn inline_block_in(&self, id: ViewId, boxes: &[PaintedBox]) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let mut parent = kernel.node(id)?.parent?;
        loop {
            let node = kernel.node(parent)?;
            if node.node_type != NodeType::Text {
                return None;
            }
            if boxes.iter().any(|b| b.id == parent) {
                return Some(parent);
            }
            parent = node.parent?;
        }
    }

    /// Inline nodes keep the paragraph's captured ownership and placement,
    /// including wrapping, fragmentation and its scroll mapping.
    pub(super) fn inline_box(&self, id: ViewId) -> Option<PaintedBox> {
        self.inline_box_in(id, &self.boxes, &self.brush.inline_text)
    }

    pub(super) fn inline_box_in(
        &self,
        id: ViewId,
        boxes: &[PaintedBox],
        inline: &InlineBoxes,
    ) -> Option<PaintedBox> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        if node.node_type != NodeType::Text || !self.host.paints(id) {
            return None;
        }
        let parent = self.inline_block_in(id, boxes)?;
        let mut painted = boxes.iter().find(|b| b.id == parent)?.clone();
        let paragraph = inline.get(&parent)?;
        painted.id = id;
        painted.with_scroll_rect(paragraph.local_frame(id)?)
    }

    pub(super) fn has_box_in(
        &self,
        id: ViewId,
        boxes: &[PaintedBox],
        inline: &InlineBoxes,
    ) -> bool {
        let positive = |b: &PaintedBox| b.rect.2 > 0.0 && b.rect.3 > 0.0;
        boxes.iter().find(|b| b.id == id).is_some_and(positive)
            || self
                .inline_box_in(id, boxes, inline)
                .as_ref()
                .is_some_and(positive)
    }

    /// Add focusable inline descendants in `inside` whose paragraphs shape to a
    /// positive rectangle before the dialog's first frame is painted or acknowledged.
    pub(super) fn extend_inline_boxes(
        &self,
        inside: &[ViewId],
        boxed: &mut std::collections::BTreeSet<ViewId>,
    ) {
        let kernel = self.host.kernel();
        let has_inline = inside.iter().any(|&cand| {
            !boxed.contains(&cand)
                && !self.alert_message(cand)
                && kernel
                    .node(cand)
                    .is_some_and(|n| n.node_type == NodeType::Text && n.is_inline_run())
                && self.focusable(cand)
                && self.focus_refusal(cand).is_none()
        });
        if !has_inline {
            return;
        }
        let (boxes, inline) = self.geometry_probe(&self.stage_shows(), false);
        for &cand in inside {
            if !boxed.contains(&cand)
                && !self.alert_message(cand)
                && self
                    .inline_box_in(cand, &boxes, &inline)
                    .is_some_and(|b| b.rect.2 > 0.0 && b.rect.3 > 0.0)
            {
                boxed.insert(cand);
            }
        }
    }

    /// Each non-empty wrapped line fragment of inline node `id`, paired with a
    /// glyph-aligned viewport aim point inside `PaintedInline::under_run_at`'s glyph band.
    pub(super) fn inline_fragment_boxes(&self, id: ViewId) -> Vec<(PaintedBox, (f32, f32))> {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return Vec::new();
        };
        if node.node_type != NodeType::Text || !self.host.paints(id) {
            return Vec::new();
        }
        let Some(parent) = self.inline_block(id) else {
            return Vec::new();
        };
        let Some(parent_box) = self.boxes.iter().find(|b| b.id == parent) else {
            return Vec::new();
        };
        let Some(paragraph) = self.brush.inline_text.get(&parent) else {
            return Vec::new();
        };
        let font_size = node.computed_row(exact_kernel::StyleId::FontSize, |s| s.font_size);
        let mapping = parent_box.scroll_mapping();
        paragraph
            .local_fragments(id)
            .into_iter()
            .filter(|(rect, _)| rect.2 > 0. && rect.3 > 0.)
            .filter_map(|(local, baseline)| {
                let mut painted = parent_box.clone();
                painted.id = id;
                let frag = painted.with_scroll_rect(local)?;
                let aim = mapping
                    .map(|m| {
                        crate::placement::map(
                            &m,
                            local.0 + local.2 * 0.5,
                            baseline - font_size * 0.35,
                        )
                    })
                    .unwrap_or_else(|| frag.center());
                Some((frag, aim))
            })
            .collect()
    }

    /// Follow `href` from `from`: a path naming a declared route navigates
    /// the navigation root above `from`; anything else the reader keeps
    /// leaves the app, where the host's shell can open it.
    pub(crate) fn follow(&mut self, from: ViewId, href: &str, now_ms: f64) {
        // A link to a fragment (`href="#moves"`) is the visit shown, at that
        // fragment (LLP 1153 D5).
        let shown = (href.trim().starts_with('#'))
            .then(|| {
                self.host
                    .router_op()
                    .map(|op| format!("{}{}", op.url, href.trim()))
            })
            .flatten();
        let Some(target) = shown
            .as_deref()
            .or_else(|| crate::text::markup::target(href))
        else {
            self.host.log(format!(
                "link {href:?}: only an app path, http, https, mailto and tel are followed"
            ));
            return;
        };
        if target.starts_with('/') && self.host.runner().route_matches(target) {
            let kernel = self.host.kernel();
            let mut at = Some(from);
            while let Some(id) = at {
                let Some(node) = kernel.node(id) else { break };
                if node.props.str(PropId::NavigationBack).is_some()
                    && self
                        .host
                        .runner()
                        .handlers_of(id)
                        .contains(&EventKind::Navigate)
                {
                    let location = target.to_string();
                    // The work a followed link starts is not the person's (LLP 1123 D6)
                    let error = self.not_the_persons(|p| {
                        (p.host)
                            .dispatch_at(id, Event::Navigate(location), now_ms)
                            .or(p.after_commit())
                    });
                    if let Some(error) = error {
                        self.host.log(error);
                    }
                    return;
                }
                at = node.parent;
            }
            self.host.log(format!(
                "link {target}: no navigation root takes `navigate` here"
            ));
            return;
        }
        // The shell's browser, mail app or dialer.
        if self.leave(target) {
            return;
        }
        // Neither a shell nor a URL opener: no browser, mail app or dialer.
        self.host.log(format!(
            "openURL {target}: this host has no browser to open it in"
        ));
    }

    /// A URL arriving from outside while the app runs (LLP 1133.023 D15
    /// item 3: Android's `onNewIntent`, a shortcut): its location, as a
    /// link's, goes to the navigation root's `navigate` when the root routes
    /// it, at its scheme's registered `protocol_handlers` template when there
    /// is one (`app::incoming_location`). The refusal, else `None`.
    pub fn open_location(&mut self, href: &str, now_ms: f64) -> Option<String> {
        self.advance_overdue(now_ms);
        let Some(location) = crate::app::incoming_location_at(href, &self.host.incoming_links)
        else {
            return Some(format!("open {href}: URL is outside this app"));
        };
        let location = match self.host.runner_mut().resolve_external(&location) {
            Ok(target) => target,
            Err(reason) => return Some(format!("open {location}: {reason}")),
        };
        if !self.host.runner().route_accepts(&location) {
            return Some(format!("open {location}: no route matches it"));
        }
        let Some(root) = self.incoming_root() else {
            return Some(format!(
                "open {location}: no navigation root takes `navigate`"
            ));
        };
        // The work a followed link starts is not the person's (LLP 1123 D6)
        self.not_the_persons(|p| {
            (p.host)
                .dispatch_at(root, Event::Navigate(location), now_ms)
                .or(p.after_commit())
        })
    }

    /// The navigation root, when it takes `navigate`: where a location from
    /// outside goes.
    fn incoming_root(&self) -> Option<ViewId> {
        self.navigation_root().filter(|root| {
            self.host
                .runner()
                .handlers_of(*root)
                .contains(&EventKind::Navigate)
        })
    }

    /// The location `href` opens, arriving from outside as the Android
    /// reader opens it, when it opens one as it is: a push that arrives while
    /// the app is in front is not presented over a frame of that visit (LLP
    /// 1133.004 §9 P5). The reader gives a declared sign-in callback endpoint
    /// to sign-in (`auth::receive_callback`), and anything else to
    /// [`Self::open_location`]: the route table must admit it unchanged
    /// (`Runner::admitted_external`), a route or `notfound` take it, and a
    /// navigation root take `navigate`. Runs no app code; journals nothing.
    pub fn incoming_visit(&self, href: &str) -> Option<String> {
        let runner = self.host.runner();
        if exact_runner::auth::is_callback(runner, href) || self.incoming_root().is_none() {
            return None;
        }
        let location = crate::app::incoming_location_at(href, &self.host.incoming_links)?;
        runner
            .admitted_external(&location)
            .filter(|target| runner.route_accepts(target))
    }

    /// The launch URL of the first window to show a host that booted with
    /// nothing showing it (LLP 1133.017 D7: Android's boot for a wake), read
    /// as `EXACT_LAUNCH_URL` is at a boot. The refusal, else `None`.
    pub fn launch_location(&mut self, href: &str, now_ms: f64) -> Option<String> {
        let Some(location) = crate::app::incoming_location_at(href, &self.host.incoming_links)
        else {
            return Some(format!("launch {href}: URL is outside this app"));
        };
        self.launch_at(&location, now_ms)
    }

    /// The router as a boot at `location` makes it ([`Runner::host_launch`]).
    pub(crate) fn launch_at(&mut self, location: &str, now_ms: f64) -> Option<String> {
        match self.host.host_launch(location, now_ms) {
            Ok(true) => self.after_commit(),
            Ok(false) => Some(format!("launch {location}: no route matches it")),
            Err(error) => Some(error),
        }
    }
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;

#[cfg(test)]
mod owner_follow_tests {
    use super::*;

    #[test]
    fn inner_press_handler_removing_its_node_still_follows_enclosing_route_link() {
        let source = r#"routes nav
  home "/"
    next "/next"

component App
  state showInner = true
  action follow(loc: string)
    nav = go(nav, loc)
  action hideInner
    showInner = false
  view
    main navigationKey="home" navigate=follow width=320 height=240
      text top(nav).url testId="url"
      link href="/next" testId="wrap" width=200 height=60
        if showInner
          box testId="inner" press=hideInner width=200 height=60
            text "Go"
        else
          text "Gone"
"#;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (320., 240.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let k = p.host.kernel();
        let inner = k.node_by_key(k.find_by_test_id("inner")[0]).unwrap().id;
        let (x, y, w, h) = p.rect_of(inner).unwrap();
        let (cx, cy) = (x + w * 0.5, y + h * 0.5);
        assert!(p.pointer_down(cx, cy, 1.).is_ok());
        assert!(p.pointer_up(cx, cy, 2.).is_ok());
        assert_eq!(
            p.host.runner().slot("showInner"),
            Some(&exact_plan::Value::Bool(false))
        );
        let url = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("url")[0])
            .unwrap()
            .props
            .str(PropId::Text);
        assert_eq!(url, Some("/next"));
        let logs: Vec<&str> = p.host.runner().journal().collect();
        assert!(
            !logs.iter().any(|line| line.contains("no navigation root")),
            "expected no stranded-link log: {logs:?}"
        );
    }
}
