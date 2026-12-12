//! The agent's `reveal` (ledger F7, shop F11): before a tap or a type, a node
//! whose middle is out of view is scrolled to the middle of its nearest
//! scroll containers, then of the page — the web's `scrollIntoView` (block
//! centre), as the web host's `navigation.js` asks of the browser. Offsets
//! move as a wheel's do (`wheel_at`), clamped to each container's travel.
//! An app's `scrollIntoView("element-id", block=, inline=)` (minesweeper F3)
//! walks the same containers, aligning by CSSOM View's rules.
use super::*;
use crate::paint::space::mul3;
use crate::placement::inverse;

pub(super) enum Cause {
    InsetAdjustment,
    FieldNavigation,
    /// A focus command, Tab or a remote arrow moved focus (LLP 1115.001.003 D4).
    FocusMove,
}

mod pending;
pub(crate) use pending::PendingScrollReveal;
use pending::{ScrollAlign, ScrollApply};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Geometry {
    Presented,
    /// An internal preflight walk; never used to route input to an unshown node.
    Current,
}

impl<D: DataSource> Presenter<D> {
    /// `{"revealed":id,"scrolled":…}`, with the observed middle before and after the request.
    pub fn reveal(&mut self, id: ViewId) -> Result<String, String> {
        let select_open = self.live_select_list_owner();
        if let Some(select) = select_open.filter(|&s| self.menu == Some(s)) {
            if let Some(at) = self
                .host
                .kernel()
                .select_choices(select)
                .iter()
                .position(|c| c.view == id)
            {
                return self.reveal_painted_menu_option(at, id);
            }
        }
        // The page under an open box is not scrolled: a tap there dismisses
        // a light-dismiss box or an open select list where it lands, and is
        // refused under any other.
        if !self.alert_allows(id) {
            if select_open.is_some() {
                if !self.surface_row(id) && !self.bar_node(id) {
                    if self.host.route_visibility(id).1
                        || self.placement_hidden(id)
                        || self.host.css_hidden(id, &self.alert_roots())
                    {
                        return Err(format!("view {id} is hidden or inert"));
                    }
                    self.box_of(id)
                        .ok_or_else(|| format!("no view {id} on screen"))?;
                }
                return Ok(format!("{{\"revealed\":{id},\"scrolled\":false}}"));
            }
            return if self.alert_light_dismiss() {
                Ok(format!("{{\"revealed\":{id},\"scrolled\":false}}"))
            } else {
                Err(format!("view {id} is inert under the open surface"))
            };
        }
        // A row of the top layer's open surface is no box of the page's:
        // it is in view in its window (LLP 1115.001 D10). Nor is what a
        // shell's bar stands for (D11): it is in view in the bar.
        if self.surface_row(id) || self.bar_node(id) {
            return Ok(format!("{{\"revealed\":{id},\"scrolled\":false}}"));
        }
        let middle = |b: &PaintedBox| (b.rect.0 + b.rect.2 / 2.0, b.rect.1 + b.rect.3 / 2.0);
        let inside =
            |(x, y): (f32, f32), r: Rect4| x >= r.0 && y >= r.1 && x < r.0 + r.2 && y < r.1 + r.3;
        let b = self
            .box_of(id)
            .ok_or_else(|| format!("no view {id} on screen"))?;
        let from = middle(&b);
        let (vw, vh) = self.display.viewport().unwrap_or(self.viewport);
        // Offsets can move before an attached display acknowledges their new boxes.
        let scrolled = if inside(from, (0.0, 0.0, vw, vh)) && b.clip.is_none_or(|c| inside(from, c))
        {
            // In view, but perhaps under a sticky box of its own scroller: scrolled clear of it, as a person would.
            if !self.clear_of_sticky(id, from) {
                return Ok(format!("{{\"revealed\":{id},\"scrolled\":false}}"));
            }
            true
        } else {
            let moved = self.scroll_into(id, false, true, delta);
            let at = self.box_of(id).map_or(from, |b| middle(&b));
            self.clear_of_sticky(id, at) || moved
        };
        let to = self.box_of(id).map_or(from, |b| middle(&b));
        Ok(format!(
            "{{\"revealed\":{id},\"scrolled\":{},\"from\":[{},{}],\"to\":[{},{}]}}",
            to != from || scrolled,
            num(r2(from.0)),
            num(r2(from.1)),
            num(r2(to.0)),
            num(r2(to.1))
        ))
    }

    /// Scroll `id` by `dy` points, clamped to its travel; whether it moved (the Canvas host's bench driver's, and a
    /// tap's clear of a sticky box).
    pub(crate) fn scroll_by(&mut self, id: ViewId, dy: f32) -> bool {
        self.restore_scroll_anchors();
        let Some((min, max)) = self.travel_down(id) else {
            return false;
        };
        let off = self.scroll.get(&id).copied().unwrap_or((0.0, 0.0));
        let ny = (off.1 + dy).clamp(min, max);
        let moved = self.anchor_input(id, off, dy, (off.0, ny));
        if ny == off.1 && moved.is_none_or(|dy| dy == 0.) {
            return false;
        }
        self.scroll.insert(id, (off.0, ny));
        self.publish_scroll_offset(id);
        self.scroll_end_input(id, off, Completion::Instant);
        self.dirty = true;
        self.collection_scroll_input(id, off);
        self.scroll_timelines();
        if let Some(error) = self.refresh_transform_geometry() {
            self.host.log(error);
        }
        true
    }

    /// The least and greatest offset down `id` scrolls to, in points, as [`Self::scroll_by`] clamps it; `None` for a
    /// node that is gone.
    pub(crate) fn travel_down(&self, id: ViewId) -> Option<(f32, f32)> {
        let kernel = self.host.kernel();
        let node = kernel.node(id)?;
        let bounds = self.display.bounds(kernel, id).unwrap_or_else(|| {
            let limits = self.collection_scroll_limits();
            self.brush.scroll_bounds(
                kernel,
                self.host.content_region(),
                &node,
                limits.get(&id).copied(),
                &|id| self.host.presented(id),
                self.host.transformed_presented(),
            )
        });
        if !programmatic_scrolls(bounds.axes.1) {
            return Some((0.0, 0.0));
        }
        Some((bounds.min.1.min(0.0), bounds.max.1.max(0.0)))
    }

    /// A target whose middle (`at`) a sticky box of its own scroller covers, as the tap's own hit test finds it (the
    /// design tool's edit dock; theme2's 14:49 ruling): that scroller (or the page) scrolled so the middle lands in the
    /// band of its port the box leaves. Never a box that holds the target, nor one of another scroller or the top
    /// layer, which no scroll takes away: the tap still refuses there. Whether it scrolled.
    fn clear_of_sticky(&mut self, id: ViewId, at: (f32, f32)) -> bool {
        // (An open surface of the top layer, a popover or an alert, is over the page: no scroll clears it.)
        if self.surface_open() || self.alert_inert() {
            return false;
        }
        let Some((cover, scroller)) = self.sticky_at(id, at) else {
            return false;
        };
        let (_, vh) = self.display.viewport().unwrap_or(self.viewport);
        // The port, what of it the window shows (the page's own, for the root).
        let is_root = self
            .host
            .kernel()
            .node(scroller)
            .is_some_and(|n| n.parent.is_none());
        let port = if is_root { None } else { self.box_of(scroller) }.map_or((0.0, vh), |b| {
            (b.rect.1.max(0.0), (b.rect.1 + b.rect.3).min(vh))
        });
        let (mut top, mut bottom) = port;
        let mid = (top + bottom) / 2.0;
        // Less each cover: the band above one whose middle is in the port's lower half, below one in its upper; its
        // middle hit-tested again, a second box there (a header across from a dock) narrows it too.
        let mut next = Some(cover);
        for _ in 0..4 {
            let Some(c) = next.and_then(|c| self.box_of(c)) else {
                break;
            };
            if c.rect.1 + c.rect.3 / 2.0 > mid {
                bottom = bottom.min(c.rect.1);
            } else {
                top = top.max(c.rect.1 + c.rect.3);
            }
            if bottom <= top {
                return false;
            }
            next = self
                .sticky_at(id, (at.0, (top + bottom) / 2.0))
                .filter(|&(_, s)| s == scroller)
                .map(|(c, _)| c);
        }
        let dy = at.1 - (top + bottom) / 2.0;
        // (A root that scrolls itself moves by its own offset; one that doesn't, by the page's.)
        self.scroll_by(scroller, dy) || (is_root && self.scroll_page_by(dy))
    }

    /// The page scrolled by `dy` points, within its travel, as `scroll_into`'s page step: whether it moved.
    fn scroll_page_by(&mut self, dy: f32) -> bool {
        let (vw, vh) = self.display.viewport().unwrap_or(self.viewport);
        let doc = self.document();
        let max = ((doc.0 - vw).max(0.0), (doc.1 - vh).max(0.0));
        let next = (self.page.0, (self.page.1 + dy).clamp(0.0, max.1));
        let moved = self.anchor_input(PAGE, self.page, dy, next);
        if next == self.page && moved.is_none_or(|dy| dy == 0.) {
            return false;
        }
        self.page = next;
        self.dirty = true;
        if let Some(error) = self.refresh_transform_geometry() {
            self.host.log(error);
        }
        true
    }

    /// The sticky or fixed box a hit at `at` lands in, and its scroller, holding
    /// `id`; none for a hit on `id` itself, a box holding it, or one of the top layer.
    fn sticky_at(&mut self, id: ViewId, at: (f32, f32)) -> Option<(ViewId, ViewId)> {
        let hit = self.hit(at.0, at.1)?;
        if hit == id || self.is_inside(hit, id) {
            return None;
        }
        let kernel = self.host.kernel();
        let mut cover = Some(hit);
        let scroller = loop {
            let node = kernel.node(cover?)?;
            if node.layout_position() == exact_kernel::PositionType::Sticky {
                break kernel.sticky_constraint(node.key)?.scroller;
            }
            if node.layout_position() == exact_kernel::PositionType::Fixed
                && node.props.str(PropId::Popover).is_none()
            {
                let cb = match node.fixed_containing_block()? {
                    exact_kernel::FixedContainingBlock::Viewport => None,
                    exact_kernel::FixedContainingBlock::Block(b)
                    | exact_kernel::FixedContainingBlock::Ancestor(b) => Some(b),
                };
                if cb.is_some_and(|b| !self.is_inside(id, b)) {
                    return None;
                }
                let mut cur = kernel.node(id)?.parent;
                let mut found = None;
                let mut root = None;
                while let Some(a) = cur {
                    if cb == Some(a) {
                        break;
                    }
                    let an = kernel.node(a)?;
                    if an.parent.is_none() {
                        root = Some(a);
                    }
                    let (ox, oy) = effective_overflow(&an);
                    if programmatic_scrolls(ox) || programmatic_scrolls(oy) {
                        found = Some(a);
                        break;
                    }
                    cur = an.parent;
                }
                break found.or(root)?;
            }
            cover = node.parent;
        };
        let cover = cover?;
        (!self.is_inside(id, cover) && self.is_inside(id, scroller)).then_some((cover, scroller))
    }

    /// An app's `scrollIntoView("element-id", block=, inline=, behavior=)`:
    /// the node with that HTML `id`, aligned in each scroll container above
    /// it, then the page, gliding there unless it lands at once (`glide.rs`).
    pub(super) fn scroll_element_into_view(&mut self, args: &[exact_plan::Value]) {
        // The author's scroll wins over a fragment's, held or still armed.
        self.fragment_anchor = None;
        self.fragment_armed = None;
        let text = |i: usize| args.get(i).and_then(exact_plan::Value::as_str);
        let name = text(0).unwrap_or_default();
        let kernel = self.host.kernel();
        let Some((id, key)) = kernel
            .find_by_id(name)
            .first()
            .and_then(|key| kernel.node_by_key(*key))
            .map(|n| (n.id, n.key))
        else {
            self.host.log(format!(
                "scrollIntoView \"{name}\" refused: no live node with that id"
            ));
            return;
        };
        let block = ScrollAlign::parse(text(1), ScrollAlign::Start);
        let inline = ScrollAlign::parse(text(2), ScrollAlign::Nearest);
        let glide = self.reveal_glides(text(3));
        if self.display.attached()
            && (!self.pending_scroll_reveals.is_empty()
                || self.reveal_box(id, Geometry::Presented).is_none())
        {
            let awaits_frame = !self.pending_scroll_reveals.is_empty()
                || self.dirty
                || self.display.blocked()
                || !self
                    .display
                    .boxes_current(self.host.kernel().epoch(), self.viewport);
            if awaits_frame && self.reveal_live_paintable(id) {
                self.queue_scroll_reveal(PendingScrollReveal {
                    key,
                    block,
                    inline,
                    glide,
                    act: self.host.in_act(),
                });
                if !self.display.blocked() {
                    self.dirty = true;
                }
            }
            return;
        }
        let apply = if glide {
            ScrollApply::Glide
        } else {
            ScrollApply::Immediate
        };
        self.apply_scroll_into_view(id, block, inline, apply, Geometry::Presented);
    }

    /// The runner's `scrollToFragment(visit, fragment, activation)`, once a
    /// route's data has arrived (LLP 1153 D5): the node with that HTML `id`
    /// in the visit's own route (a route beneath may hold the same id) at
    /// the start of each scroll container above it, as `scrollIntoView` with
    /// `block="start"`, then the starting point of the next Tab, and held
    /// there while the pictures load (`hold_fragment`); `top`, or no such
    /// node, the route's scrollers at their tops and the route's start in
    /// view. A scroll by the person since the router change that made the
    /// activation arrived cancels it.
    pub(super) fn scroll_to_fragment(&mut self, args: &[exact_plan::Value]) {
        let visit = args.first().and_then(exact_plan::Value::as_number);
        let fragment = args
            .get(1)
            .and_then(exact_plan::Value::as_str)
            .unwrap_or_default();
        let activation = args.get(2).and_then(exact_plan::Value::as_number);
        // The activation this command makes, armed when its router change
        // arrived; taken once. One armed before and not now was taken or
        // superseded: it leaves the current hold and scroll alone.
        let armed = self
            .fragment_armed
            .filter(|(a, _)| Some(*a as f64) == activation);
        if armed.is_none() && activation.is_some_and(|a| a > 0. && a <= self.fragment_seen as f64) {
            return;
        }
        self.fragment_anchor = None;
        if armed.is_some() {
            self.fragment_armed = None;
        }
        if armed.is_some_and(|(_, scrolls)| scrolls != self.person_scrolls) {
            self.host.log(format!(
                "fragment #{fragment}: the person scrolled first; the route stays where it is"
            ));
            return;
        }
        let key = visit.map(|v| format!("{v}")).unwrap_or_default();
        let kernel = self.host.kernel();
        let Some(route) = kernel
            .preorder_where(&self.host.roots(), |_, props| {
                props.str(PropId::NavigationKey) == Some(key.as_str())
                    && props.str(PropId::NavigationBack).is_none()
            })
            .first()
            .copied()
        else {
            self.host.log(format!(
                "fragment #{fragment}: no route of visit {key} is on the screen"
            ));
            return;
        };
        let id = exact_route::fragment_id(fragment);
        let target = [Some(fragment), id.as_deref()]
            .into_iter()
            .flatten()
            .filter(|name| !name.is_empty())
            .find_map(|name| {
                (kernel.find_by_id(name).into_iter())
                    .filter_map(|key| kernel.node_by_key(key).map(|n| n.id))
                    .find(|n| self.is_inside(*n, route))
            });
        if let Some(target) = target {
            self.scroll_into(target, true, true, at_start);
            self.fragment_anchor = self
                .images
                .pending_shown()
                .then_some((target, self.person_scrolls));
            // HTML moves the sequential focus navigation starting point to
            // the target; a focus elsewhere would take the next Tab instead.
            self.blur();
            self.focus_start = Some(target);
            return;
        }
        if !fragment.is_empty() && !id.is_some_and(|id| id.eq_ignore_ascii_case("top")) {
            self.host.log(format!("fragment #{fragment}: no element in the route of visit {key} has that id; the route goes to its top"));
        }
        if fragment.is_empty() {
            return self.open_arrived(route);
        }
        let scrolled: Vec<_> = (self.scroll.iter())
            .filter(|(id, off)| {
                **off != (0.0, 0.0) && (**id == route || self.is_inside(**id, route))
            })
            .map(|(id, off)| (*id, *off))
            .collect();
        for (id, off) in scrolled {
            self.scroll.insert(id, (0.0, 0.0));
            self.publish_scroll_offset(id);
            self.scroll_end_input(id, off, Completion::Instant);
            self.collection_scroll_input(id, off);
            self.dirty = true;
        }
        // The scrollers that present the route, the page's among them.
        self.scroll_into(route, true, true, at_start);
    }

    /// @ref LLP 1153 D5.1 — no fragment: each scroller in the route starts
    /// over, at the offsets its `scrollTop` and `scrollLeft` give, the end of
    /// a list that opens there, else its start; one under
    /// `scroll-restoration="manual"` stays where it is.
    fn open_arrived(&mut self, route: ViewId) {
        let limits = self.collection_scroll_limits();
        let collections: BTreeMap<ViewId, exact_runner::ListAxis> = self
            .host
            .runner()
            .collections()
            .into_iter()
            .map(|c| (c.view, c.axis))
            .collect();
        let kernel = self.host.kernel();
        let scrolls = programmatic_scrolls;
        let opening: Vec<_> = (kernel.preorder_where(&[route], |_, props| {
            props.str(PropId::ScrollRestoration) != Some("manual")
        }))
        .into_iter()
        .filter_map(|id| {
            let node = kernel.node(id)?;
            let (x, y) = effective_overflow(&node);
            if !scrolls(x) && !scrolls(y) {
                return None;
            }
            let bounds = self.display.bounds(kernel, id).unwrap_or_else(|| {
                self.brush.scroll_bounds(
                    kernel,
                    self.host.content_region(),
                    &node,
                    limits.get(&id).copied(),
                    &|id| self.host.presented(id),
                    self.host.transformed_presented(),
                )
            });
            let (min_x, min_y, rx, ry) = (bounds.min.0, bounds.min.1, bounds.max.0, bounds.max.1);
            let authored = |p| {
                (node.props.get(p))
                    .and_then(exact_kernel::PropValue::as_float)
                    .filter(|n| n.is_finite())
                    .unwrap_or(0.) as f32
            };
            let at = if node.props.str(PropId::ScrollStart) == Some("end") {
                let axis = collections.get(&id).copied();
                let horizontal = axis.map_or_else(
                    || {
                        if node.style.display == exact_kernel::Display::Flex {
                            matches!(
                                node.style.flex_direction,
                                exact_kernel::FlexDirection::Row
                                    | exact_kernel::FlexDirection::RowReverse
                            )
                        } else {
                            scrolls(x) && (!scrolls(y) || (rx > min_x && ry <= min_y))
                        }
                    },
                    |axis| axis == exact_runner::ListAxis::Horizontal,
                );
                let [rev_x, rev_y] = node.content_reversed();
                let cur = self.scroll_of(id);
                if horizontal {
                    let end = if axis.is_none() && rev_x { min_x } else { rx };
                    (if scrolls(x) { end } else { cur.0 }, cur.1)
                } else {
                    let end = if axis.is_none() && rev_y { min_y } else { ry };
                    (cur.0, if scrolls(y) { end } else { cur.1 })
                }
            } else {
                (
                    if scrolls(x) {
                        authored(PropId::ScrollLeft).clamp(min_x, rx)
                    } else {
                        0.0
                    },
                    if scrolls(y) {
                        authored(PropId::ScrollTop).clamp(min_y, ry)
                    } else {
                        0.0
                    },
                )
            };
            Some((id, at))
        })
        .collect();
        for (id, at) in opening {
            let before = self.scroll_of(id);
            if before == at {
                continue;
            }
            self.scroll.insert(id, at);
            self.publish_scroll_offset(id);
            self.scroll_end_input(id, before, Completion::Instant);
            self.collection_scroll_input(id, before);
            self.dirty = true;
        }
        self.scroll_into(route, true, true, at_start);
    }

    /// While the route's pictures load, the fragment's target stays at the
    /// start of its scrollers, as a browser holds its fragment in view while
    /// its document loads, until the person scrolls; whether it moved.
    pub(crate) fn hold_fragment(&mut self) -> bool {
        let Some((target, scrolls)) = self.fragment_anchor else {
            return false;
        };
        if scrolls != self.person_scrolls || self.host.kernel().node(target).is_none() {
            self.fragment_anchor = None;
            return false;
        }
        let (page, scroll) = (self.page, self.scroll.clone());
        self.scroll_into(target, true, true, at_start);
        if !self.images.pending_shown() {
            self.fragment_anchor = None;
        }
        self.page != page || self.scroll != scroll
    }

    /// An app's `scrollBy(x, y)` on the document viewport (`Window.scrollBy`) or
    /// `scrollBy("element-id", x, y)` on a scroll container (`Element.scrollBy`):
    /// moves by the CSS pixels given, clamped to its travel; zero travel or an
    /// element that does not scroll moves zero.
    pub(super) fn scroll_element_by(&mut self, args: &[exact_plan::Value]) {
        self.restore_scroll_anchors();
        self.fragment_anchor = None;
        let document = args.len() == 2;
        let by = |i: usize| {
            args.get(i)
                .and_then(exact_plan::Value::as_number)
                .filter(|n| !document || n.is_finite())
                .unwrap_or(0.0) as f32
        };
        if document {
            self.stop_glide(PAGE);
            let (dx, dy) = (by(0), by(1));
            if dx == 0.0 && dy == 0.0 {
                return;
            }
            let (vw, vh) = self.display.viewport().unwrap_or(self.viewport);
            let doc = self.document();
            let shown_max = ((doc.0 - vw).max(0.0), (doc.1 - vh).max(0.0));
            let live_doc = self.live_document();
            let live_max = (
                (live_doc.0 - self.viewport.0).max(0.0),
                (live_doc.1 - self.viewport.1).max(0.0),
            );
            let pending_app = self
                .pending_model_scroll(PAGE)
                .filter(collection::ModelScroll::is_app);
            let base = pending_app.map_or(self.page, |p| (p.left.unwrap_or(self.page.0), p.top));
            let shown_next = (
                (self.page.0 + dx).clamp(0.0, shown_max.0),
                (self.page.1 + dy).clamp(0.0, shown_max.1),
            );
            let live_next = (
                (base.0 + dx).clamp(0.0, live_max.0),
                (base.1 + dy).clamp(0.0, live_max.1),
            );
            if self.display.attached()
                && (pending_app.is_some()
                    || (self.anchor_input_position(PAGE, self.page.1).is_none()
                        && live_next != shown_next))
            {
                if live_next != base {
                    self.stage_scroll_by(
                        PAGE,
                        exact_kernel::NodeKey {
                            index: u32::MAX,
                            generation: 0,
                        },
                        self.page,
                        live_next,
                    );
                }
                return;
            }
            let moved = self.anchor_input(PAGE, self.page, dy, shown_next);
            if shown_next != self.page || moved.is_some_and(|dy| dy != 0.) {
                self.set_scroll_offset(PAGE, self.page, shown_next, Completion::Instant);
            }
            return;
        }
        let name = args
            .first()
            .and_then(exact_plan::Value::as_str)
            .unwrap_or_default();
        let collection_limits = self.collection_scroll_limits();
        let kernel = self.host.kernel();
        let Some(node) = kernel
            .find_by_id(name)
            .first()
            .and_then(|key| kernel.node_by_key(*key))
        else {
            self.host.log(format!(
                "scrollBy \"{name}\" refused: no live node with that id"
            ));
            return;
        };
        let (id, key) = (node.id, node.key);
        let live_bounds = self.brush.scroll_bounds(
            kernel,
            self.host.content_region(),
            &node,
            collection_limits.get(&id).copied(),
            &|id| self.host.presented(id),
            self.host.transformed_presented(),
        );
        let shown_bounds = self.display.bounds(kernel, id).unwrap_or(live_bounds);
        let scrolls = programmatic_scrolls;
        let dx = if self
            .brush
            .field_text
            .get(&id)
            .is_some_and(|field| field.scrolls_from_right())
        {
            -by(1)
        } else {
            by(1)
        };
        let dy = by(2);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let off = self.scroll.get(&id).copied().unwrap_or((0.0, 0.0));
        let (sox, soy) = shown_bounds.axes;
        let shown_next = (
            if scrolls(sox) {
                (off.0 + dx).clamp(shown_bounds.min.0, shown_bounds.max.0)
            } else {
                off.0
            },
            if scrolls(soy) {
                (off.1 + dy).clamp(shown_bounds.min.1, shown_bounds.max.1)
            } else {
                off.1
            },
        );
        let pending_app = self
            .pending_model_scroll(id)
            .filter(collection::ModelScroll::is_app);
        let base = pending_app.map_or(off, |p| (p.left.unwrap_or(off.0), p.top));
        let (lox, loy) = live_bounds.axes;
        let live_next = (
            if scrolls(lox) {
                (base.0 + dx).clamp(live_bounds.min.0, live_bounds.max.0)
            } else {
                base.0
            },
            if scrolls(loy) {
                (base.1 + dy).clamp(live_bounds.min.1, live_bounds.max.1)
            } else {
                base.1
            },
        );
        if self.display.attached()
            && (pending_app.is_some()
                || (self.anchor_input_position(id, off.1).is_none() && live_next != shown_next))
        {
            if live_next != base {
                self.stop_glide(id);
                self.stage_scroll_by(id, key, off, live_next);
            }
            return;
        }
        let moved = self.anchor_input(id, off, if scrolls(soy) { dy } else { 0. }, shown_next);
        if shown_next != off || moved.is_some_and(|dy| dy != 0.) {
            self.stop_glide(id);
            self.set_scroll_offset(id, off, shown_next, Completion::Instant);
        }
    }

    /// Move each scroll container above `id`, then the page, only as far as it
    /// must to show the field: `scrollIntoView` with `nearest` on both axes,
    /// keeping horizontal offsets unchanged on a keyboard inset adjustment when
    /// the acknowledged picture is current and the field's editing box — and,
    /// when painted, its caret — already fits horizontally inside the viewport
    /// and every ancestor clip, with no shape clips or `mask-image`.
    pub(super) fn keep_in_view(&mut self, id: ViewId, cause: Cause) {
        let keep_x = matches!(cause, Cause::InsetAdjustment) && self.editing_visible_x(id);
        self.scroll_into_with(
            id,
            false,
            matches!(cause, Cause::FieldNavigation | Cause::FocusMove),
            ScrollApply::Immediate,
            true,
            Geometry::Presented,
            |t, p| {
                (
                    if keep_x {
                        0.0
                    } else {
                        aligned("nearest", t.0, t.0 + t.2, p.0, p.2) - p.0
                    },
                    aligned("nearest", t.1, t.1 + t.3, p.1, p.3) - p.1,
                )
            },
        );
    }

    /// Each scroll container above `id`, innermost first, then the page,
    /// moves by what `by(target, port)` asks in its scroll coordinates, clamped
    /// to its travel. Returns whether any offset moved.
    fn scroll_into(
        &mut self,
        id: ViewId,
        spacing: bool,
        completion: bool,
        by: impl Fn(Rect4, Rect4) -> (f32, f32),
    ) -> bool {
        self.scroll_into_with(
            id,
            spacing,
            completion,
            ScrollApply::Immediate,
            false,
            Geometry::Presented,
            by,
        )
    }

    /// [`Self::scroll_into`], applying immediately, staging into pending model
    /// scroll for the next submitted picture, or gliding from where each port was.
    #[allow(clippy::too_many_arguments)]
    fn scroll_into_with(
        &mut self,
        id: ViewId,
        spacing: bool,
        completion: bool,
        apply: ScrollApply,
        clear_pinned: bool,
        geometry: Geometry,
        by: impl Fn(Rect4, Rect4) -> (f32, f32),
    ) -> bool {
        self.restore_scroll_anchors();
        let staged = apply == ScrollApply::Stage;
        let mut glides = Vec::new();
        if self.reveal_box(id, geometry).is_none() {
            return false;
        }
        let mut scrolled = false;
        let (vw, vh) = if geometry == Geometry::Current {
            self.viewport
        } else {
            self.display.viewport().unwrap_or(self.viewport)
        };
        // The scroll containers above it, innermost first, with their axes and travel.
        let mut scrollers = Vec::new();
        let collection_limits = self.collection_scroll_limits();
        let kernel = self.host.kernel();
        let margin = kernel
            .node(id)
            .map(|n| {
                let r = &n.style.rare;
                [
                    r.scroll_margin_top.clone(),
                    r.scroll_margin_right.clone(),
                    r.scroll_margin_bottom.clone(),
                    r.scroll_margin_left.clone(),
                ]
                .map(|d| d.at_basis(&kernel.env_of(n.id), 0.0))
            })
            .unwrap_or([0.0; 4]);
        // Follow fixed containing blocks so viewport-fixed targets do not scroll
        // ancestor scrollers or the document viewport (matching Chromium).
        let next_containing =
            |n: ViewId, node: &exact_kernel::NodeRef<'_>| match node.fixed_containing_block() {
                Some(exact_kernel::FixedContainingBlock::Viewport) => (None, false),
                Some(
                    exact_kernel::FixedContainingBlock::Ancestor(cb)
                    | exact_kernel::FixedContainingBlock::Block(cb),
                ) => (Some(cb), true),
                None => (self.reveal_parent(n, geometry), true),
            };
        let mut moves_with_page = true;
        let mut at = match kernel.node(id) {
            Some(node) => {
                let (next, page_moves) = next_containing(id, &node);
                moves_with_page = page_moves;
                next
            }
            None => None,
        };
        while let Some(a) = at {
            let Some(node) = kernel.node(a) else { break };
            let bounds = (geometry == Geometry::Presented)
                .then(|| self.display.bounds(kernel, a))
                .flatten()
                .unwrap_or_else(|| {
                    self.brush.scroll_bounds(
                        kernel,
                        self.host.content_region(),
                        &node,
                        collection_limits.get(&a).copied(),
                        &|id| self.host.presented(id),
                        self.host.transformed_presented(),
                    )
                });
            // CSS Overflow 3 / CSSOM View: programmatic scroll moves `hidden`
            // axes too, while `visible` and `clip` never scroll.
            let scrolls = programmatic_scrolls;
            let (ox, oy) = bounds.axes;
            if scrolls(ox) || scrolls(oy) {
                let r = &node.style.rare;
                let padding = [
                    r.scroll_padding_top.clone(),
                    r.scroll_padding_right.clone(),
                    r.scroll_padding_bottom.clone(),
                    r.scroll_padding_left.clone(),
                ];
                scrollers.push((
                    a,
                    scrolls(ox),
                    scrolls(oy),
                    bounds.min,
                    bounds.max,
                    padding,
                    node.style.border_widths(),
                ));
            }
            if self.is_alert_root(a) {
                break;
            }
            let (next, page_moves) = next_containing(a, &node);
            if !page_moves {
                moves_with_page = false;
                break;
            }
            at = next;
        }
        for (a, sx, sy, min, max, padding, borders) in scrollers {
            let (Some((target_map, target)), Some((port_map, port))) = (
                self.reveal_geometry(id, geometry, staged),
                self.reveal_geometry(a, geometry, staged),
            ) else {
                continue;
            };
            let Some(to_port) = inverse(port_map) else {
                continue;
            };
            let Some(target) = target.scroll_bounds(&mul3(&to_port, &target_map)) else {
                continue;
            };
            let port = inset(self.brush.split_port(a, port.scroll_rect()), borders);
            // A claimed scroller aligns what it reveals in its clear region, its reached port less its insets (D14). This
            // geometry places content at the CSS offset, which under the claim lies `insets - reach` below where it is
            // painted, so the region begins at the port's laid-out start and is as long as the clear region.
            let port = match self.host.presented(a).scroll {
                Some(c) => {
                    let bottom_inset = if clear_pinned {
                        c.insets[2].max(c.pinned_depth)
                    } else {
                        c.insets[2]
                    };
                    let t = c.insets[0] - c.reach[0];
                    let r = c.insets[1] - c.reach[1];
                    let b = bottom_inset - c.reach[2];
                    let l = c.insets[3] - c.reach[3];
                    inset(port, [0.0, l + r, t + b, 0.0])
                }
                None => port,
            };
            let basis = [port.3, port.2, port.3, port.2];
            let padding = std::array::from_fn(|i| {
                padding[i]
                    .at_basis(&self.host.kernel().env_of(a), basis[i])
                    .max(0.0)
            });
            let off = if staged {
                self.effective_scroll_of(a)
            } else {
                self.scroll.get(&a).copied().unwrap_or((0.0, 0.0))
            };
            let (area, port) = if spacing {
                (inset(target, margin.map(|n| -n)), inset(port, padding))
            } else {
                (target, port)
            };
            let (dx, dy) = by(area, port);
            let next = (
                if sx {
                    (off.0 + dx).clamp(min.0, max.0)
                } else {
                    off.0
                },
                if sy {
                    (off.1 + dy).clamp(min.1, max.1)
                } else {
                    off.1
                },
            );
            // A new request, or a jump, replaces a glide under way.
            self.stop_glide(a);
            match apply {
                ScrollApply::Glide => {
                    if next != off {
                        scrolled = true;
                        self.scroll.insert(a, next);
                        glides.push((a, off, next));
                    }
                }
                ScrollApply::Stage => {
                    if next != off {
                        if let Some(key) = self.host.kernel().node(a).map(|n| n.key) {
                            scrolled = true;
                            self.stage_scroll_by(a, key, self.scroll_of(a), next);
                        }
                    }
                }
                ScrollApply::Immediate => {
                    let moved = self.anchor_input(a, off, if sy { dy } else { 0. }, next);
                    if next != off || moved.is_some_and(|dy| dy != 0.) {
                        scrolled = true;
                        self.scroll.insert(a, next);
                        self.publish_scroll_offset(a);
                        if completion {
                            self.scroll_end_input(a, off, Completion::Instant);
                        }
                        self.dirty = true;
                        self.collection_scroll_input(a, off);
                    }
                }
            }
        }
        // The page under an open box or for a viewport-fixed target does not move;
        // the scrollers above still glide (below).
        let page = (!self.alert_inert() && moves_with_page)
            .then(|| self.reveal_rect(id, geometry, staged))
            .flatten();
        if let Some(target) = page {
            let doc = if geometry == Geometry::Current {
                self.live_document()
            } else {
                self.document()
            };
            let max = ((doc.0 - vw).max(0.0), (doc.1 - vh).max(0.0));
            let target = if spacing {
                inset(target, margin.map(|n| -n))
            } else {
                target
            };
            let (dx, dy) = by(target, (0.0, 0.0, vw, vh));
            let page_off = if staged { self.model_page() } else { self.page };
            let next = (
                (page_off.0 + dx).clamp(0.0, max.0),
                (page_off.1 + dy).clamp(0.0, max.1),
            );
            self.stop_glide(PAGE);
            match apply {
                ScrollApply::Glide => {
                    if next != page_off {
                        self.retire_for_wheel(PAGE);
                        scrolled = true;
                        glides.push((PAGE, page_off, next));
                    }
                }
                ScrollApply::Stage => {
                    if next != page_off {
                        scrolled = true;
                        self.stage_scroll_by(
                            PAGE,
                            exact_kernel::NodeKey {
                                index: u32::MAX,
                                generation: 0,
                            },
                            self.page,
                            next,
                        );
                    }
                }
                ScrollApply::Immediate => {
                    let moved = self.anchor_input(PAGE, self.page, dy, next);
                    if next != self.page || moved.is_some_and(|dy| dy != 0.) {
                        self.retire_for_wheel(PAGE);
                        scrolled = true;
                        self.page = next;
                        self.dirty = true;
                    }
                }
            }
        }
        // Each container's port back where it was, to glide from there.
        for (a, from, to) in glides {
            if a != PAGE {
                self.scroll.insert(a, from);
            }
            self.begin_glide(a, from, to);
        }
        if let Some(error) = self.refresh_transform_geometry() {
            self.host.log(error);
        }
        scrolled
    }

    /// Geometry for a new scroll intent, projected through offsets already queued
    /// by earlier input. Hit testing keeps the acknowledged picture.
    fn reveal_rect(&mut self, id: ViewId, geometry: Geometry, staged: bool) -> Option<Rect4> {
        let (mapping, b) = self.reveal_geometry(id, geometry, staged)?;
        b.scroll_bounds(&mapping)
    }

    /// Whether `id` is a flat painted text field with no shape clips or
    /// `mask-image` whose editing box — and, for a painted field, its caret —
    /// already fits horizontally inside the viewport and every ancestor clip on
    /// a current presented picture, with no pending commit, motion, resize,
    /// density change, horizontal scroll shift, or horizontal safe-area claim.
    /// Non-field targets (`editing: None`) return `false`.
    pub(super) fn editing_visible_x(&mut self, id: ViewId) -> bool {
        self.restore_scroll_anchors();
        if !self.display.is_current(
            self.host.kernel().epoch(),
            self.host.kernel().layouts(),
            self.host.presented_generation,
            self.viewport,
            self.brush.scale,
            self.brush.grid().is_some(),
        ) {
            return false;
        }
        let Some(b) = self.reveal_box(id, Geometry::Presented) else {
            return false;
        };
        let Some(editing) = b.editing else {
            return false;
        };
        let Some(fit) = b.editing_fit.as_deref().copied() else {
            return false;
        };
        if editing.2 <= 0.0
            || !b.flat()
            || b.has_shape_clips()
            || b.masked
            || self.page.0 != self.boxes_page.0
        {
            return false;
        }
        let mut at = self.reveal_parent(id, Geometry::Presented);
        while let Some(a) = at {
            if let Some(scroller) = self.reveal_box(a, Geometry::Presented) {
                if !scroller.flat() {
                    return false;
                }
                if scroller
                    .scroll
                    .is_some_and(|before| before.0 != self.scroll_of(a).0)
                {
                    return false;
                }
                if scroller.claim.as_deref().is_some_and(|c| {
                    c.insets[1] != 0.0
                        || c.insets[3] != 0.0
                        || c.reach[1] != 0.0
                        || c.reach[3] != 0.0
                }) {
                    return false;
                }
            }
            if self.is_alert_root(a) {
                break;
            }
            at = self.reveal_parent(a, Geometry::Presented);
        }
        let Some(map) = b.scroll_mapping() else {
            return false;
        };
        let Some(e) = b.scroll_bounds_of(&map, editing) else {
            return false;
        };
        let (vw, _) = self.display.viewport().unwrap_or(self.viewport);
        if !e.0.is_finite() || !e.2.is_finite() || e.2 <= 0.0 || !vw.is_finite() || vw <= 0.0 {
            return false;
        }
        let (clip_l_pt, clip_r_pt) = match b.clip {
            Some(c) => (c.0.max(0.0), (c.0 + c.2).min(vw)),
            None => (0.0, vw),
        };
        if clip_r_pt <= clip_l_pt {
            return false;
        }
        const EPS: f32 = 1e-3;
        if let Some(field) = self.brush.field_text.get(&id) {
            if self.scroll_of(id).0.clamp(0.0, field.scroll_max.0) != field.scroll.0
                || self.field_text_ref(id) != field.value
            {
                return false;
            }
            let cursor = if self.ime_owns(id) {
                crate::text::field::Cursor {
                    offset: self.field_selection(id).start,
                    upstream: false,
                }
            } else {
                self.field_cursor(id)
            };
            let caret = field.caret_frame(cursor);
            if !caret.0.is_finite() || !caret.2.is_finite() {
                return false;
            }
            if caret.2 > 0.0
                && (caret.0 < clip_l_pt - EPS
                    || caret.0 + caret.2 > clip_r_pt + EPS
                    || self.caret_occluded_by_sibling(id, caret))
            {
                return false;
            }
        }
        #[cfg(windows)]
        if let Some([x, y, w, h]) = exact_ink::device::d3d11::fields::caret(id) {
            let s = self.brush.scale;
            if s.is_finite() && s > 0.0 && w > 0.0 {
                let caret = (x / s, y / s, w / s, h / s);
                if !caret.0.is_finite()
                    || !caret.2.is_finite()
                    || caret.0 < clip_l_pt - EPS
                    || caret.0 + caret.2 > clip_r_pt + EPS
                    || self.caret_occluded_by_sibling(id, caret)
                {
                    return false;
                }
            }
        }
        // Compare unsnapped layout editing bounds against unsnapped ancestor clips
        // while preserving Android's placed EditText and visual box checks.
        let (cl, cr) = match fit.clip {
            Some((l, r)) => (l.max(0.0), r.min(f64::from(vw))),
            None => (0.0, f64::from(vw)),
        };
        let eps = f64::from(EPS);
        let interval_fits = |(l, r): (f64, f64)| {
            l.is_finite()
                && r.is_finite()
                && cl.is_finite()
                && cr.is_finite()
                && cr > cl
                && r > l
                && l >= cl - eps
                && r <= cr + eps
        };
        let layout_fits = interval_fits(fit.editing);
        let reader_fit = |hx: f32, hw: f32, scale: f32| -> (bool, bool) {
            debug_assert!(scale.is_finite() && scale > 0.0);
            // Match Android `Fields.kt` (`told`/`position`) and `Player.kt`
            // op 28 placement rounding (`Math.round`, half toward +∞).
            let round_px = |v: f32| (f64::from(v) + 0.5).floor() as i64;
            let at_x = round_px(hx * scale);
            let w = round_px(hw * scale);
            if w <= 0 {
                return (false, false);
            }
            let (clip_l, clip_r) = match b.clip {
                Some(c) => (
                    (c.0 * scale).max(0.0),
                    (c.0 * scale + c.2 * scale).min(vw * scale),
                ),
                None => (0.0, vw * scale),
            };
            let left = (at_x as f32).max(clip_l);
            let right = ((at_x + w) as f32).min(clip_r);
            let visible = right > left && round_px(right - left) > 0;
            let unclipped = visible && round_px(left) == at_x && round_px(right - left) == w;
            (unclipped, visible)
        };
        let e_fits_pt = e.0 >= clip_l_pt - EPS && e.0 + e.2 <= clip_r_pt + EPS;
        if self.hosts_field(id) {
            let scale = self.brush.scale;
            let (hx, hw) = if b.on_pixel_grid() {
                (e.0, e.2)
            } else {
                let r = b.scroll_rect();
                (b.rect.0 + (editing.0 - r.0), editing.2)
            };
            if !hx.is_finite() || !hw.is_finite() || hw <= 0.0 || !scale.is_finite() || scale <= 0.0
            {
                return false;
            }
            let (placed_fits, visible_px) = reader_fit(hx, hw, scale);
            let hosted_fits = placed_fits || (interval_fits(fit.hosted) && visible_px);
            if b.on_pixel_grid() {
                hosted_fits
            } else {
                hosted_fits && (e_fits_pt || layout_fits)
            }
        } else if let Some(scale) = self.brush.grid().filter(|_| b.on_pixel_grid()) {
            let (placed_fits, visible_px) = reader_fit(e.0, e.2, scale);
            placed_fits || (layout_fits && visible_px)
        } else {
            e_fits_pt || layout_fits
        }
    }

    /// Whether any later-painted opaque box outside `id`'s subtree overlaps `caret` in the
    /// acknowledged picture, so a keyboard-inset reveal should fall back to `nearest`.
    fn caret_occluded_by_sibling(&self, id: ViewId, caret: Rect4) -> bool {
        let Some(pos) = self.boxes.iter().rposition(|b| b.id == id) else {
            return false;
        };
        let kernel = self.host.kernel();
        let (cx0, cy0, cx1, cy1) = (caret.0, caret.1, caret.0 + caret.2, caret.1 + caret.3);
        for later in &self.boxes[pos + 1..] {
            if !later.visible || later.id == id || self.is_inside(later.id, id) {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (
                later.rect.0,
                later.rect.1,
                later.rect.0 + later.rect.2,
                later.rect.1 + later.rect.3,
            );
            if let Some(c) = later.clip {
                x0 = x0.max(c.0);
                y0 = y0.max(c.1);
                x1 = x1.min(c.0 + c.2);
                y1 = y1.min(c.1 + c.3);
            }
            if x1 <= cx0 || x0 >= cx1 || y1 <= cy0 || y0 >= cy1 {
                continue;
            }
            let Some(node) = kernel.node(later.id) else {
                continue;
            };
            if node.style.opacity < 1.0 {
                continue;
            }
            let opaque_fill = node.style.background_color.is_some_and(|c| {
                let _accent = crate::paint::accent_scope(&node);
                crate::paint::rgba(c.resolve(self.dark_at(later.id)))[3] == 255
            });
            let replaced = matches!(
                node.node_type,
                NodeType::Image
                    | NodeType::Canvas
                    | NodeType::WebView
                    | NodeType::Video
                    | NodeType::NativeView
            );
            if opaque_fill || replaced {
                return true;
            }
        }
        false
    }

    pub(super) fn reveal_box(&mut self, id: ViewId, geometry: Geometry) -> Option<PaintedBox> {
        match geometry {
            Geometry::Presented => self.box_of(id),
            Geometry::Current => self
                .boxes
                .iter()
                .find(|b| b.id == id)
                .cloned()
                .or_else(|| self.inline_box(id))
                .or_else(|| self.svg_box_in(id, true)),
        }
    }

    fn reveal_parent(&self, id: ViewId, geometry: Geometry) -> Option<ViewId> {
        match geometry {
            Geometry::Presented => self.scroll_parent(id),
            Geometry::Current => self.geometry_parent(id),
        }
    }

    fn reveal_geometry(
        &mut self,
        id: ViewId,
        geometry: Geometry,
        staged: bool,
    ) -> Option<([f32; 9], PaintedBox)> {
        let b = self.reveal_box(id, geometry)?;
        let mut mapping = b.scroll_mapping()?;
        let page = self.boxes_page;
        let page_after = if staged { self.model_page() } else { self.page };
        let mut page_shift = (page.0 - page_after.0, page.1 - page_after.1);
        let mut at = self.reveal_parent(id, geometry);
        while let Some(a) = at {
            at = self.reveal_parent(a, geometry);
            let Some(scroller) = self.reveal_box(a, geometry) else {
                continue;
            };
            if let Some(before) = scroller.scroll {
                let after = if staged {
                    self.effective_scroll_of(a)
                } else {
                    self.scroll_of(a)
                };
                if before != after {
                    mapping = self.reveal_shift(
                        id,
                        a,
                        mapping,
                        scroller.scroll_mapping()?,
                        (before, after),
                        geometry,
                    )?;
                }
            } else if at.is_none() && page != page_after {
                mapping =
                    self.reveal_shift(id, a, mapping, IDENTITY, (page, page_after), geometry)?;
                page_shift = (0., 0.);
            }
        }
        mapping = shifted(mapping, IDENTITY, page_shift)?;
        Some((mapping, b))
    }

    fn reveal_shift(
        &mut self,
        id: ViewId,
        scroller: ViewId,
        mut mapping: [f32; 9],
        space: [f32; 9],
        (before, after): ((f32, f32), (f32, f32)),
        geometry: Geometry,
    ) -> Option<[f32; 9]> {
        let mut at = Some(id);
        while let Some(id) = at.filter(|id| *id != scroller) {
            let kernel = self.host.kernel();
            let constraint = kernel
                .node(id)
                .and_then(|n| kernel.sticky_constraint(n.key));
            at = self.reveal_parent(id, geometry);
            if let Some(c) = constraint.filter(|c| c.scroller == scroller) {
                let old = c.offset(before);
                let new = c.offset(after);
                // Sticky placement precedes the box's own transform in the painter.
                let parent = at
                    .and_then(|parent| self.reveal_box(parent, geometry))
                    .map_or(Some(IDENTITY), |b| b.scroll_mapping())?;
                mapping = shifted(mapping, parent, (new.0 - old.0, new.1 - old.1))?;
            }
        }
        shifted(mapping, space, (before.0 - after.0, before.1 - after.1))
    }
}

const IDENTITY: [f32; 9] = [1., 0., 0., 0., 1., 0., 0., 0., 1.];

/// Move in the scroller's plane, then return to the viewport, retaining perspective.
fn shifted(mapping: [f32; 9], space: [f32; 9], (x, y): (f32, f32)) -> Option<[f32; 9]> {
    if x == 0. && y == 0. {
        return Some(mapping);
    }
    let translation = [1., 0., x, 0., 1., y, 0., 0., 1.];
    Some(mul3(
        &space,
        &mul3(&translation, &mul3(&inverse(space)?, &mapping)),
    ))
}

/// How far a port's offset moves to show `target`'s middle, as the web's
/// `scrollIntoView({block: "center", inline: "nearest"})`: down, to its
/// middle; across, only as far as its box takes. Zero on an axis whose
/// middle is in the port already.
fn delta(target: Rect4, port: Rect4) -> (f32, f32) {
    let (mx, my) = (target.0 + target.2 / 2.0, target.1 + target.3 / 2.0);
    let dx = if mx < port.0 {
        target.0 - port.0
    } else if mx >= port.0 + port.2 {
        target.0 + target.2 - (port.0 + port.2)
    } else {
        0.0
    };
    let dy = if my < port.1 || my >= port.1 + port.3 {
        my - (port.1 + port.3 / 2.0)
    } else {
        0.0
    };
    (dx, dy)
}

/// Where a port starting at `p0`, `size` long, goes on one axis to align the
/// target `t0..t1` by CSS's `start`, `center`, `end` or `nearest` (CSSOM
/// View, "scroll an element into view"), before clamping.
fn aligned(align: &str, t0: f32, t1: f32, p0: f32, size: f32) -> f32 {
    let (p1, length) = (p0 + size, t1 - t0);
    match align {
        "start" => t0,
        "end" => t1 - size,
        "center" => (t0 + t1) / 2.0 - size / 2.0,
        // Nothing when it shows whole or covers the port; else the edge it
        // is past, or the far one when it is larger than the port.
        _ if (t0 >= p0 && t1 <= p1) || (t0 < p0 && t1 > p1) => p0,
        _ if (t0 < p0 && length <= size) || (t1 > p1 && length > size) => t0,
        _ => t1 - size,
    }
}

fn inset(rect: Rect4, [top, right, bottom, left]: [f32; 4]) -> Rect4 {
    (
        rect.0 + left,
        rect.1 + top,
        (rect.2 - left - right).max(0.0),
        (rect.3 - top - bottom).max(0.0),
    )
}

/// `scrollIntoView`'s `block="start"`, `inline="nearest"`: the offsets that
/// put the target `t` at the start of the port `p`.
fn at_start(t: Rect4, p: Rect4) -> (f32, f32) {
    (
        aligned("nearest", t.0, t.0 + t.2, p.0, p.2) - p.0,
        aligned("start", t.1, t.1 + t.3, p.1, p.3) - p.1,
    )
}

/// CSS Overflow 3 §3 / CSSOM View: programmatic scrolling (`scrollBy`,
/// `scrollIntoView`, `focus`, fragment navigation) moves `hidden` axes as well
/// as `scroll` and `auto`; `visible` and `clip` never scroll.
fn programmatic_scrolls(o: Overflow) -> bool {
    matches!(o, Overflow::Scroll | Overflow::Auto | Overflow::Hidden)
}

#[cfg(test)]
#[path = "fragment_tests.rs"]
mod fragment_tests;

#[cfg(test)]
#[path = "reveal_overflow_tests.rs"]
mod overflow_tests;

#[cfg(test)]
#[path = "reveal_tests.rs"]
mod reveal_tests;
