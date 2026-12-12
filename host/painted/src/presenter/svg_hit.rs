//! Hits inside an `svg` (LLP 1055.000 D17): the element under a point, by
//! the kernel's resolved scene and `pointer-events`.
use super::*;
use std::rc::Rc;

/// Bound on distinct `svg` hit scenes retained within a single presentation epoch.
const MAX_CACHED_SVG_SCENES: usize = 64;

/// Presentation epoch over which a cached `svg` hit scene stays valid.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SvgHitEpoch {
    hosts: u64,
    layout_stamp: (u64, u64, u64),
    presented_generation: u64,
    svg_hit_generation: u64,
    lowered_epoch: u64,
    dark: bool,
    lowered_at_bits: Option<u64>,
    press_now_bits: Option<u64>,
}

/// Bounded per-presentation-epoch cache of resolved `svg` scenes for hit
/// testing, hover, cursor, focus, and accessibility queries.
#[derive(Default)]
pub(super) struct HitSceneCache {
    epoch: Option<SvgHitEpoch>,
    scenes: Vec<(ViewId, [u32; 4], Rc<exact_kernel::svg::Scene>)>,
    #[cfg(test)]
    pub(super) resolves: usize,
}

impl HitSceneCache {
    pub(super) fn clear(&mut self) {
        self.epoch = None;
        self.scenes.clear();
    }

    fn get(
        &mut self,
        epoch: SvgHitEpoch,
        key: (ViewId, [u32; 4]),
    ) -> Option<Rc<exact_kernel::svg::Scene>> {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.scenes.clear();
            return None;
        }
        let pos = self
            .scenes
            .iter()
            .position(|(id, rect, _)| *id == key.0 && *rect == key.1)?;
        let last = self.scenes.len() - 1;
        if pos != last {
            let entry = self.scenes.remove(pos);
            self.scenes.push(entry);
        }
        Some(Rc::clone(&self.scenes[last].2))
    }

    fn insert(
        &mut self,
        epoch: SvgHitEpoch,
        key: (ViewId, [u32; 4]),
        scene: Rc<exact_kernel::svg::Scene>,
    ) {
        if self.epoch != Some(epoch) {
            self.epoch = Some(epoch);
            self.scenes.clear();
        } else if let Some(pos) = self
            .scenes
            .iter()
            .position(|(id, rect, _)| *id == key.0 && *rect == key.1)
        {
            self.scenes.remove(pos);
        } else if self.scenes.len() >= MAX_CACHED_SVG_SCENES {
            self.scenes.remove(0);
        }
        self.scenes.push((key.0, key.1, scene));
        debug_assert!(self.scenes.len() <= MAX_CACHED_SVG_SCENES);
    }
}

/// Whether an `svg` does not clip painted geometry to its content box (`paint_svg`).
pub(super) fn svg_overflows(node: &exact_kernel::NodeRef<'_>) -> bool {
    node.node_type == NodeType::Svg
        && matches!(
            crate::paint::effective_overflow(node),
            (
                exact_kernel::Overflow::Visible,
                exact_kernel::Overflow::Visible
            )
        )
}

#[cfg(test)]
thread_local! {
    pub(super) static HIT_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl<D: DataSource> Presenter<D> {
    pub(super) fn hit_cursor(&mut self, x: f32, y: f32, mode: PaintHit) -> Option<Hit> {
        #[cfg(test)]
        HIT_COUNT.with(|c| c.set(c.get() + 1));
        // Under an open surface of the top layer the page is inert; open hints stay live.
        let shape_open = self.shape_surface_open();
        let blocked = shape_open && (self.modal_surface_open() || !self.has_hint_popover());
        if !self.display.contains(x, y) || blocked {
            return None;
        }
        self.boxes();
        self.box_hit_with_region(&self.boxes, x, y, mode, false)
            .filter(|&(id, _)| !shape_open || self.hint_holds(id))
    }

    /// Whether `node` is an element drawn inside the `svg` `drawing`: the
    /// agent's tap on an `svg` presses the element at its centre, as a
    /// finger there would.
    pub(super) fn drawn_in(&self, node: ViewId, drawing: ViewId) -> bool {
        let kernel = self.host.kernel();
        if kernel
            .node(drawing)
            .is_none_or(|n| n.node_type != NodeType::Svg)
        {
            return false;
        }
        let ancestor = drawing;
        let mut cur = kernel.node(node).and_then(|n| n.parent);
        while let Some(p) = cur {
            if p == ancestor {
                return true;
            }
            cur = kernel.node(p).and_then(|n| n.parent);
        }
        false
    }

    /// Hit-test a slice of the latest paint in front-to-back order, resolving
    /// SVG shapes (including visible overflow past an `svg` box) and inline
    /// text runs (including inline `-exact-hit-slop` reaching past a
    /// paragraph's own box under its clips).
    pub(super) fn painted_hit_with_region(
        &self,
        boxes: &[PaintedBox],
        x: f32,
        y: f32,
        mode: PaintHit,
        window_drag: bool,
    ) -> Option<ViewId> {
        self.box_hit_with_region(boxes, x, y, mode, window_drag)
            .map(|(id, _)| id)
    }

    pub(super) fn box_hit_with_region(
        &self,
        boxes: &[PaintedBox],
        x: f32,
        y: f32,
        mode: PaintHit,
        window_drag: bool,
    ) -> Option<Hit> {
        let kernel = self.host.kernel();
        let cover = mode == PaintHit::ScrollbarCover;
        let check_alerts = !cover && mode != PaintHit::PublishedAll && self.alert_inert();
        let check_flights = !cover && self.host.has_flights();
        let has_inline_text = !self.brush.inline_text.is_empty();
        let mut hit_at_s = None;
        for b in boxes.iter().rev() {
            if (check_alerts && !self.alert_holds(b.id))
                || (check_flights && self.host.flying(b.id))
            {
                continue;
            }
            let live_node = !cover || self.display.allows(kernel, b.id);
            let sampled;
            let b = if live_node && b.has_played_hit() {
                let at_s = *hit_at_s.get_or_insert_with(|| self.svg_hit_time_s());
                let Some(resolved) = b.resolve_played_hit(|id| self.host.hit_presented(id, at_s))
                else {
                    continue;
                };
                sampled = resolved;
                &sampled
            } else {
                b
            };
            let own = (b.contains(x, y)
                && (!live_node || crate::paint::hits(kernel, b, x, y))
                && (!cover || b.for_hit().inside_rounded_border(x, y)))
                || if cover {
                    crate::paint::painted_slop_hits(b, x, y)
                } else {
                    (b.hit_slop.is_some() || mode == PaintHit::Current)
                        && crate::paint::slop_hits(kernel, b, x, y)
                };
            let mut retained_live = None;
            let inline_outer = live_node
                && !own
                && has_inline_text
                && !b.projected()
                && b.text_origin.is_some()
                && b.clips_allow(x, y)
                && self.brush.inline_text.get(&b.id).is_some_and(|inline| {
                    let retained = self.brush.region_blocks_action(b.id);
                    let live = mode == PaintHit::Current && !retained;
                    retained_live = Some((retained, live));
                    let slop_read = inline.slop_read(kernel, live, retained);
                    inline.slop_may_hit_for(kernel, b, x, y, slop_read)
                });
            let svg_overflow = live_node
                && b.is_svg
                && !own
                && !inline_outer
                && b.within_clips(x, y)
                && kernel.node(b.id).is_some_and(|n| svg_overflows(&n));
            // Both walk to the root, so they run only for boxes under the point.
            if (!own && !inline_outer && !svg_overflow)
                || (!cover
                    && (self.host.route_visibility(b.id).1 || !self.display.allows(kernel, b.id)))
            {
                continue;
            }
            if cover && !live_node {
                if own && b.pointer_hit {
                    return Some((b.id, None));
                }
                continue;
            }
            let (retained, live) = retained_live.unwrap_or_else(|| {
                let retained = self.brush.region_blocks_action(b.id);
                (retained, mode == PaintHit::Current && !retained)
            });
            let current = live.then(|| {
                let node = kernel.node(b.id)?;
                let mut hit = b.for_hit();
                hit.pointer_hit = node
                    .computed_row(exact_kernel::StyleId::PointerEvents, |s| s.pointer_events)
                    != exact_kernel::PointerEvents::None
                    && self.host.paints(b.id);
                Some(hit)
            });
            let b = match current {
                Some(Some(ref hit)) => hit,
                Some(None) => continue,
                None => b,
            };
            if inline_outer {
                match self.inline_hit_for(
                    b,
                    x,
                    y,
                    links::InlineHitMode {
                        fallback_owner: b.pointer_hit,
                        window_drag,
                        live,
                        retained,
                        outer: true,
                    },
                ) {
                    links::InlineHit::Hit(hit) => return Some((hit, None)),
                    links::InlineHit::Cancelled => return None,
                    links::InlineHit::Miss => continue,
                }
            }
            if let Some((id, cursor)) = self.svg_hit(b, x, y, own) {
                if !own {
                    return Some((id, cursor));
                }
                return match self.inline_hit_for(
                    b,
                    x,
                    y,
                    links::InlineHitMode {
                        fallback_owner: true,
                        window_drag,
                        live,
                        retained,
                        outer: false,
                    },
                ) {
                    links::InlineHit::Hit(hit) => Some((hit, cursor)),
                    links::InlineHit::Cancelled => None,
                    links::InlineHit::Miss => Some((id, cursor)),
                };
            }
            if !own {
                continue;
            }
            match self.inline_hit_for(
                b,
                x,
                y,
                links::InlineHitMode {
                    fallback_owner: false,
                    window_drag,
                    live,
                    retained,
                    outer: false,
                },
            ) {
                links::InlineHit::Hit(hit) => return Some((hit, None)),
                links::InlineHit::Cancelled => return None,
                links::InlineHit::Miss => continue,
            }
        }
        None
    }

    /// What a point hits on `b`: inside an `svg`, the element and computed
    /// `cursor` under it by `pointer-events` (including visible overflow past
    /// the root box); falling back to the root box itself only when `in_box`.
    pub(super) fn svg_hit(
        &self,
        b: &crate::paint::PaintedBox,
        x: f32,
        y: f32,
        in_box: bool,
    ) -> Option<Hit> {
        let box_hit = || (in_box && b.pointer_hit).then_some((b.id, None));
        if !b.is_svg {
            return box_hit();
        }
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(b.id).filter(|n| n.node_type == NodeType::Svg) else {
            return box_hit();
        };
        let overflows = svg_overflows(&node);
        debug_assert!(in_box || overflows);
        let (lx, ly) = b.local_point(x, y)?;
        let content = exact_kernel::svg::scene::content_box(kernel, &node);
        if !overflows
            && (lx < content.0
                || lx >= content.0 + content.2
                || ly < content.1
                || ly >= content.1 + content.3)
        {
            return box_hit();
        }
        self.hit_scene(&node, content)
            .hit_cursor_with(
                (lx - content.0, ly - content.1),
                &mut |text, local| crate::paint::svg_text_hit(&self.text, text, local),
                &mut |text| crate::paint::svg_text_cell_bounds(&self.text, text),
            )
            .map(|(id, c)| (id, Some(c)))
            // A root-none can still contain an explicitly auto child. The
            // resolved scene also owns use-instance styles; do not refilter a
            // shape's hit using the referenced node's uninstanced style.
            .or_else(box_hit)
    }

    /// The scene an `svg` is hit against: its presented values, with
    /// reader-lowered geometry sampled now, cached for the presentation epoch.
    pub(super) fn hit_scene(
        &self,
        node: &exact_kernel::NodeRef<'_>,
        content: Rect4,
    ) -> Rc<exact_kernel::svg::Scene> {
        let lowers = self.host.lowers_svg_geometry();
        let at_s = if lowers { self.svg_hit_time_s() } else { 0.0 };
        let epoch = SvgHitEpoch {
            hosts: self.hosts,
            layout_stamp: self.host.kernel().layout_stamp(),
            presented_generation: self.host.presented_generation,
            svg_hit_generation: self.host.svg_hit_generation,
            lowered_epoch: self.host.lowered_epoch(),
            dark: self.dark(),
            lowered_at_bits: lowers.then(|| at_s.to_bits()),
            press_now_bits: self.host.has_presses().then(|| self.host.now().to_bits()),
        };
        let key = (
            node.id,
            [
                content.0.to_bits(),
                content.1.to_bits(),
                content.2.to_bits(),
                content.3.to_bits(),
            ],
        );
        if let Some(cached) = self.svg_hit_cache.borrow_mut().get(epoch, key) {
            return cached;
        }
        let scene = Rc::new(crate::paint::resolve_with(
            self.host.kernel(),
            node,
            content,
            &|id| self.host.svg_hit_presented(id, at_s),
            &|id| self.host.presented_path(id),
            // Filters take no part in hits (LLP 1055.000 D14).
            &|_| None,
            self.dark(),
        ));
        let mut cache = self.svg_hit_cache.borrow_mut();
        #[cfg(test)]
        {
            cache.resolves += 1;
        }
        cache.insert(epoch, key, Rc::clone(&scene));
        scene
    }

    /// Current time in seconds for sampling reader-lowered hit geometry.
    pub(super) fn svg_hit_time_s(&self) -> f64 {
        let mut at_s = self.host.engine().sample_time();
        if let Some(ms) = self.live_time() {
            at_s = at_s.max(ms / 1000.0);
        }
        if let Some(s) = self.live_clock.hit_time_s() {
            at_s = at_s.max(s);
        }
        at_s
    }

    /// Next host-clock instant (ms) when a reader-lowered SVG geometry animation
    /// or transition can change what the resting pointer hits.
    pub(crate) fn lowered_svg_hover_due_ms(&self) -> Option<f64> {
        let (x, y) = self.hover_point?;
        if self.held_down() || self.direct() || !self.host.lowers_svg_geometry() {
            return None;
        }
        let watched = self.lowered_svg_watched(x, y);
        if watched.is_empty() {
            return None;
        }
        let now = self.live_time().unwrap_or_else(|| self.host.now());
        self.host
            .lowered_svg_hit_due_ms(now, self.lowered_svg_hover_at, |key| watched.contains(&key))
    }

    /// The SVG elements whose geometry can change what the pointer at
    /// `(x, y)` hits: each one an `svg` reaching the point renders, directly
    /// or as a `use` instance, that takes hits itself, holds an element that
    /// does, or sits in a `pointer-events: bounding-box` container. An `svg`
    /// counts only while its hover can matter, as on Apple: it or an
    /// ancestor answers `hover` or has a `:hover` look, an element in it
    /// answers `hover`, or something is hovered now.
    fn lowered_svg_watched(&self, x: f32, y: f32) -> Vec<exact_kernel::NodeKey> {
        let kernel = self.host.kernel();
        let runner = self.host.runner();
        let answers_hover = |id: ViewId| runner.handlers_of(id).contains(&EventKind::Hover);
        let hovering = !self.hovered.is_empty() || !self.host.looks_shown.hover.is_empty();
        let mut watched = Vec::new();
        for b in &self.boxes {
            let Some(node) = kernel.node(b.id).filter(|n| n.node_type == NodeType::Svg) else {
                continue;
            };
            if !(b.contains(x, y) || svg_overflows(&node) && b.within_clips(x, y))
                || self.host.route_visibility(b.id).1
                || !self.display.allows(kernel, b.id)
            {
                continue;
            }
            let mut matters = hovering;
            let mut up = Some(node);
            while let Some(n) = up.filter(|_| !matters) {
                matters = answers_hover(n.id)
                    || n.looks()
                        .iter()
                        .any(|(s, _)| *s == exact_kernel::LOOK_HOVER);
                up = n.parent.and_then(|p| kernel.node(p));
            }
            let content = exact_kernel::svg::scene::content_box(kernel, &node);
            let scene = self.hit_scene(&node, content);
            let mut keys = Vec::new();
            watch_items(
                &scene.items,
                None,
                false,
                &answers_hover,
                &mut matters,
                &mut keys,
            );
            if matters {
                watched.extend(keys);
            }
        }
        watched
    }
}

/// Pushes the keys of `items` (and their descendants) whose geometry can move
/// a hit: an element that takes hits or holds one, or anything in a
/// `pointer-events: bounding-box` container (`in_bounding_box`), whose box
/// every descendant sizes. Sets `hover` when a hit in `items` reaches a
/// `hover` handler (an instance's hits are its `use`'s). Returns whether any
/// of `items` takes hits.
fn watch_items(
    items: &[exact_kernel::svg::scene::Item],
    owner: Option<ViewId>,
    in_bounding_box: bool,
    answers_hover: &impl Fn(ViewId) -> bool,
    hover: &mut bool,
    keys: &mut Vec<exact_kernel::NodeKey>,
) -> bool {
    use exact_kernel::svg::scene::Kind;
    let mut any = false;
    for item in items {
        let owner = if item.instance {
            owner.or(Some(item.id))
        } else {
            owner
        };
        *hover = *hover || answers_hover(owner.unwrap_or(item.id));
        let boxed = item.bounding_box_cursor.is_some();
        let hits = match &item.kind {
            Kind::Group(children) | Kind::Viewport { children, .. } => watch_items(
                children,
                owner,
                in_bounding_box || boxed,
                answers_hover,
                hover,
                keys,
            ),
            Kind::Shape(shape) => shape
                .hit_paints()
                .is_none_or(|(fill, stroke)| fill || stroke && shape.width > 0.0),
            Kind::Text(text) => text
                .chunks
                .iter()
                .flat_map(|c| &c.runs)
                .any(|r| r.takes_hit()),
        } || boxed;
        if hits || in_bounding_box {
            keys.push(item.key);
        }
        any |= hits;
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot(source: &str) -> Presenter<()> {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (400., 400.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        p
    }

    fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
    }

    #[test]
    fn transformed_svg_hits_shapes_at_their_painted_positions() {
        // 100x100 svg at (100, 100) scaled 2x around its center (150, 150) paints at [50..250, 50..250]:
        // left rect covers [50..150], right rect covers [150..250].
        let mut p = boot(
            r##"component App
  view
    box position="relative" width=400 height=400 testId="bg"
      svg position="absolute" left=100 top=100 width=100 height=100 scale=2 viewBox="0 0 100 100" pointer-events="none" testId="svg"
        rect x=0 y=0 width=50 height=100 fill="#f00" pointer-events="auto" testId="left"
        rect x=50 y=0 width=50 height=100 fill="#00f" pointer-events="auto" testId="right"
"##,
        );
        let (left, right) = (id(&p, "left"), id(&p, "right"));
        assert_eq!(p.hit(125., 100.), Some(left));
        assert_eq!(p.hit(200., 100.), Some(right));

        // 90deg clockwise rotation around (150, 150): left half [0..50] moves to top [100..150],
        // right half [50..100] moves to bottom [150..200].
        let mut p = boot(
            r##"component App
  view
    box position="relative" width=400 height=400
      svg position="absolute" left=100 top=100 width=100 height=100 rotate=90 viewBox="0 0 100 100"
        rect x=0 y=0 width=50 height=100 fill="#f00" testId="left"
        rect x=50 y=0 width=50 height=100 fill="#00f" testId="right"
"##,
        );
        assert_eq!(p.hit(150., 125.), Some(id(&p, "left")));
        assert_eq!(p.hit(150., 175.), Some(id(&p, "right")));

        // Padding inset under scale=2 plus transformed ancestor and pointer-events:none fallback.
        // Inner 100x100 svg with padding=10 has 80x80 content box at local [10..90].
        // Under scale=2 on the ancestor centered at (150, 150), local [10..90] maps to [70..230]:
        // left rect covers [70..150], right rect covers [150..230], and [50..70] is padding (falls through to bg).
        let mut p = boot(
            r##"component App
  view
    box position="relative" width=400 height=400 testId="bg"
      box position="absolute" left=100 top=100 width=100 height=100 scale=2 pointer-events="none"
        svg width=100 height=100 padding=10 viewBox="0 0 80 80" pointer-events="none"
          rect x=0 y=0 width=40 height=80 fill="#f00" pointer-events="auto" testId="left"
          rect x=40 y=0 width=40 height=80 fill="#00f" pointer-events="auto" testId="right"
"##,
        );
        assert_eq!(p.hit(60., 150.), Some(id(&p, "bg")));
        assert_eq!(p.hit(100., 150.), Some(id(&p, "left")));
        assert_eq!(p.hit(200., 150.), Some(id(&p, "right")));

        // Projective 3D transform (rotate="y 45deg" under perspective): left stays left of center, right stays right.
        let mut p = boot(
            r##"component App
  view
    box position="relative" width=400 height=400 perspective=400
      svg position="absolute" left=100 top=100 width=100 height=100 rotate="y 45deg" viewBox="0 0 100 100"
        rect x=0 y=0 width=50 height=100 fill="#f00" testId="left"
        rect x=50 y=0 width=50 height=100 fill="#00f" testId="right"
"##,
        );
        assert_eq!(p.hit(130., 150.), Some(id(&p, "left")));
        assert_eq!(p.hit(170., 150.), Some(id(&p, "right")));
    }

    #[test]
    fn svg_shape_hover_cursor_pointer_events_and_touch() {
        use exact_kernel::Cursor;
        use exact_runner::Value;

        let mut p = boot(
            r##"component App
  state log = ""
  state picked = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  action pick(s: string)
    picked = s
  view
    main width=400 height=400
      svg width=260 height=100 viewBox="0 0 260 100" hover=note("s") cursor="crosshair"
        defs cursor="wait"
          path id="plain" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#6366f1" hover=note("plain")
          path id="piece" d="M0 0 L40 0 L40 40 L0 40 Z" fill="#ec4899" hover=note("piece") cursor="grab"
        g hover=note("g")
          path d="M10 10 L90 10 L90 90 Z" fill="#2563eb" hover=note("a")
          path d="M10 10 L10 90 L90 90 Z" fill="#16a34a" press=pick("b") hover=note("b") cursor="pointer"
        rect x=50 y=10 width=40 height=40 fill="#f59e0b" pointer-events="none" hover=note("cover") cursor="grab"
        use href="#plain" x=110 y=10 hover=note("u") cursor="pointer"
        use href="#piece" x=160 y=10 hover=note("p") cursor="pointer"
        use href="#src" x=210 y=10 hover=note("v") cursor="pointer"
      svg id="src" width=40 height=40 viewBox="0 0 40 40" cursor="grab"
        rect width=40 height=40 fill="#0ea5e9" hover=note("src")
"##,
        );
        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };
        let mut want = String::new();
        for (x, y, t, delta, cursor) in [
            (70., 30., 10., "s+ g+ a+", Cursor::Crosshair),
            (72., 32., 20., "", Cursor::Crosshair),
            (30., 70., 30., "a- b+", Cursor::Pointer),
            (5., 5., 40., "b- g-", Cursor::Crosshair),
            (130., 30., 45., "u+", Cursor::Pointer),
            (180., 30., 47., "u- p+", Cursor::Grab),
            (230., 30., 49., "p- v+", Cursor::Grab),
            (300., 200., 50., "v- s-", Cursor::Auto),
        ] {
            if !delta.is_empty() {
                if !want.is_empty() {
                    want.push(' ');
                }
                want.push_str(delta);
            }
            p.pointer_move(x, y, t).unwrap();
            assert_eq!(slot(&p, "log"), want);
            assert_eq!(p.cursor_at(x, y), cursor);
        }
        p.set_pointer_kind(PointerKind::Touch);
        p.pointer_down(30., 70., 60.).unwrap();
        p.pointer_up(30., 70., 70.).unwrap();
        assert_eq!(slot(&p, "picked"), "b");
        assert_eq!(slot(&p, "log"), want);
    }

    #[test]
    fn svg_text_hit_hover_press_cursor_and_pointer_events() {
        use exact_kernel::Cursor;
        use exact_runner::Value;

        let mut p = boot(
            r##"component App
  state log = ""
  state picked = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  action pick(s: string)
    picked = s
  view
    main width=400 height=400
      svg width=260 height=140 viewBox="0 0 260 140" hover=note("s") cursor="crosshair"
        defs
          text id="lbl" x=0 y=20 font-size=20 fill="#111" cursor="grab" "USE"
        rect x=0 y=0 width=260 height=140 fill="#e2e8f0" hover=note("slice") cursor="default"
        text x=20 y=32 font-size=24 fill="#111" hover=note("t") press=pick("txt") cursor="pointer"
          tspan "AAA"
          tspan cursor="help" "BBB"
        text x=20 y=72 font-size=24 fill="#111" pointer-events="none" hover=note("pass") cursor="pointer" "PASS"
        text x=20 y=104 font-size=24 fill="#111" visibility="hidden" hover=note("hid") cursor="pointer" "HID"
        text x=130 y=104 font-size=24 fill="#111" visibility="hidden" pointer-events="all" hover=note("all") cursor="wait" "ALL"
        use href="#lbl" x=150 y=20 hover=note("u") cursor="pointer"
"##,
        );
        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };

        // Visible text sits over `slice`: pointing at the first tspan hits `t` (not `slice`) with cursor `pointer`.
        p.pointer_move(28., 24., 10.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+");
        assert_eq!(p.cursor_at(28., 24.), Cursor::Pointer);

        // Press on the text fires `pick("txt")`.
        p.pointer_down(28., 24., 12.).unwrap();
        p.pointer_up(28., 24., 14.).unwrap();
        assert_eq!(slot(&p, "picked"), "txt");

        // Second tspan keeps `t` hovered while switching cursor to `help`.
        p.pointer_move(80., 24., 20.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+");
        assert_eq!(p.cursor_at(80., 24.), Cursor::Help);

        // `pointer-events="none"` on text falls through to `slice` behind it.
        p.pointer_move(30., 64., 30.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+ t- slice+");
        assert_eq!(p.cursor_at(30., 64.), Cursor::Default);

        // `visibility="hidden"` with default `pointer-events` falls through to `slice`.
        p.pointer_move(30., 96., 40.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+ t- slice+");

        // `visibility="hidden"` with `pointer-events="all"` still hits the text element.
        p.pointer_move(140., 96., 50.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+ t- slice+ slice- all+");
        assert_eq!(p.cursor_at(140., 96.), Cursor::Wait);

        // `<use>` referencing `<text>` hovers as `<use>` and preserves the referenced text's cursor (`grab`).
        p.pointer_move(162., 32., 60.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ t+ t- slice+ slice- all+ all- u+");
        assert_eq!(p.cursor_at(162., 32.), Cursor::Grab);
    }

    #[test]
    fn overflow_visible_svg_hits_in_paint_order_through_clips_and_agent() {
        use exact_kernel::Cursor;
        use exact_runner::Value;

        let mut p = boot(
            r##"component App
  state log = ""
  state picked = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  action pick(s: string)
    picked = s
  view
    main position="relative" width=400 height=400 testId="bg"
      box position="absolute" left=0 top=0 width=130 height=120 overflow="hidden" testId="clipper"
        svg position="absolute" left=0 top=0 width=100 height=100 overflow="visible" viewBox="0 0 100 100" testId="vis" hover=note("vis") cursor="crosshair"
          rect x=80 y=10 width=60 height=80 fill="#2563eb" testId="r" hover=note("r") press=pick("r") cursor="pointer"
        box position="absolute" left=118 top=0 width=20 height=100 testId="front" hover=note("f")
      svg position="absolute" left=0 top=150 width=100 height=100 overflow="hidden" viewBox="0 0 100 100" testId="clip" hover=note("clip")
        rect x=80 y=10 width=60 height=80 fill="#16a34a" testId="cr" hover=note("cr")
"##,
        );
        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };
        let (bg, clipper, vis, r, front, clip) = (
            id(&p, "bg"),
            id(&p, "clipper"),
            id(&p, "vis"),
            id(&p, "r"),
            id(&p, "front"),
            id(&p, "clip"),
        );

        // Inside SVG box, on rect.
        assert_eq!(p.hit(90., 50.), Some(r));
        // Outside SVG box (x=110 > 100), inside ancestor clip (x<130), before later sibling `front` (x<118).
        assert_eq!(p.hit(110., 50.), Some(r));
        p.pointer_move(110., 50., 10.).unwrap();
        assert_eq!(slot(&p, "log"), "vis+ r+");
        assert_eq!(p.cursor_at(110., 50.), Cursor::Pointer);

        // Later sibling `front` wins in paint order over overflowing rect.
        assert_eq!(p.hit(122., 50.), Some(front));
        p.pointer_move(122., 50., 20.).unwrap();
        assert_eq!(slot(&p, "log"), "vis+ r+ r- vis- f+");

        // Ancestor `overflow="hidden"` clipper cuts overflowing geometry at x>=130.
        assert_eq!(p.hit(135., 50.), Some(bg));
        // Outside root box and outside rect (y=95 > 90) does not hit `vis` itself.
        assert_eq!(p.hit(110., 95.), Some(clipper));
        // Clipped `overflow="hidden"` SVG rejects out-of-box geometry.
        assert_eq!(p.hit(110., 200.), Some(bg));

        // Agent `hover_target` and `tap_at` admit visible SVG overflow and refuse misses/clips.
        assert!(p.hover_target(vis, Some((110., 50.))).is_ok());
        assert_eq!(slot(&p, "log"), "vis+ r+ r- vis- f+ f- vis+ r+");
        assert!(p.tap_at(vis, Some((110., 50.))).is_ok());
        assert_eq!(slot(&p, "picked"), "r");
        assert!(p.hover_target(vis, Some((110., 95.))).is_err());
        assert!(p.hover_target(vis, Some((135., 50.))).is_err());
        assert!(p.hover_target(clip, Some((110., 50.))).is_err());
    }

    #[test]
    fn overflow_visible_svg_covers_lower_sibling_scrollbar() {
        use exact_runner::Value;

        let mut p = boot(
            r##"component App
  state log = ""
  state picked = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  action pick(s: string)
    picked = s
  view
    main position="relative" width=400 height=300
      scroll position="absolute" left=20 top=20 width=200 height=180 testId="scroller"
        box width=200 height=600 background-color="#f1f5f9"
      svg position="absolute" left=100 top=40 width=100 height=100 overflow="visible" viewBox="0 0 100 100" testId="chart"
        path d="M80 10 L130 10 L130 60 L80 60 Z" fill="#2563eb" testId="slice" hover=note("slice") press=pick("slice")
"##,
        );
        p.set_scrollbars(false);
        p.frame();
        let scroller = id(&p, "scroller");
        let bar = p
            .brush
            .scrollbars
            .bars
            .iter()
            .copied()
            .find(|b| b.id == scroller && b.vertical)
            .expect("vertical scrollbar");
        let tx = bar.thumb.0 + bar.thumb.2 * 0.5;
        // Slice paints x=[180..230], y=[50..100], overlapping the scrollbar thumb horizontally.
        assert!((180. ..=230.).contains(&tx), "thumb x={tx} overlaps slice");
        let covered_y = 60.;
        assert!(
            (bar.thumb.1..=bar.thumb.1 + bar.thumb.3).contains(&covered_y),
            "thumb y={:?} reaches covered_y={covered_y}",
            bar.thumb
        );

        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };

        // Hover and press on the overflowing slice over the thumb must hit the slice, never grab the scrollbar.
        p.pointer_move(tx, covered_y, 10.).unwrap();
        assert_eq!(slot(&p, "log"), "slice+");
        assert!(
            !p.brush
                .scrollbars
                .hovered
                .iter()
                .any(|&(key, vertical, track)| key == bar.key && vertical && track),
            "covered scrollbar track must not report hovered under overflowing slice"
        );
        p.pointer_down(tx, covered_y, 20.).unwrap();
        assert!(
            p.brush.scrollbars.drag.is_none(),
            "pressing overflowing slice must not start scrollbar drag"
        );
        p.pointer_up(tx, covered_y, 30.).unwrap();
        assert_eq!(slot(&p, "picked"), "slice");
        assert_eq!(p.scroll_of(scroller).1, 0.);

        // The uncovered upper part of the thumb remains draggable.
        let exposed_y = (bar.thumb.1 + 4.).min(45.);
        p.pointer_down(tx, exposed_y, 40.).unwrap();
        p.pointer_move(tx, exposed_y + 40., 50.).unwrap();
        p.pointer_up(tx, exposed_y + 40., 60.).unwrap();
        assert!(
            p.scroll_of(scroller).1 > 0.,
            "exposed portion of the scrollbar thumb must still drag"
        );
    }

    #[test]
    fn group_bounding_box_hits_gaps_and_returns_group_id_and_cursor() {
        use exact_kernel::Cursor;
        use exact_runner::Value;

        let mut p = boot(
            r##"component App
  state log = ""
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  view
    main width=300 height=200
      svg width=300 height=200 viewBox="0 0 300 200" testId="svg" hover=note("s") cursor="crosshair"
        defs
          g id="pair" pointer-events="bounding-box" cursor="help"
            rect x=0 y=0 width=20 height=20 fill="#2563eb"
            rect x=40 y=0 width=20 height=20 fill="#16a34a"
        g testId="grp" pointer-events="bounding-box" hover=note("g") cursor="pointer"
          rect x=10 y=70 width=20 height=30 fill="#2563eb" testId="r1" hover=note("r1") cursor="grab"
          rect x=70 y=70 width=20 height=30 fill="#16a34a" testId="r2" pointer-events="none" hover=note("r2") cursor="wait"
        use href="#pair" x=150 y=70 testId="u" hover=note("u")
"##,
        );
        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };
        let (svg, grp, r1, u) = (id(&p, "svg"), id(&p, "grp"), id(&p, "r1"), id(&p, "u"));

        // Gap between the two rectangles hits `grp` with its own cursor.
        assert_eq!(p.hit(50., 85.), Some(grp));
        p.pointer_move(50., 85., 10.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ g+");
        assert_eq!(p.cursor_at(50., 85.), Cursor::Pointer);

        // Child `r1` takes precedence over `grp` and keeps its own cursor.
        assert_eq!(p.hit(20., 85.), Some(r1));
        p.pointer_move(20., 85., 20.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ g+ r1+");
        assert_eq!(p.cursor_at(20., 85.), Cursor::Grab);

        // Child `r2` has `pointer-events="none"` so it falls back to `grp`'s bounding box.
        assert_eq!(p.hit(80., 85.), Some(grp));
        p.pointer_move(80., 85., 30.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ g+ r1+ r1-");
        assert_eq!(p.cursor_at(80., 85.), Cursor::Pointer);

        // Outside the group's bounding box hits only the outer SVG.
        assert_eq!(p.hit(50., 40.), Some(svg));
        p.pointer_move(50., 40., 40.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ g+ r1+ r1- g-");
        assert_eq!(p.cursor_at(50., 40.), Cursor::Crosshair);

        // `<use>` referencing a `bounding-box` group hits as `<use>` in its gap and keeps the group's cursor.
        assert_eq!(p.hit(180., 80.), Some(u));
        p.pointer_move(180., 80., 50.).unwrap();
        assert_eq!(slot(&p, "log"), "s+ g+ r1+ r1- g- u+");
        assert_eq!(p.cursor_at(180., 80.), Cursor::Help);
    }

    #[test]
    fn lowered_svg_animation_hits_at_sampled_position_and_follows_resting_pointer() {
        use exact_runner::Value;

        let mut p = boot(
            r##"keyframes slide
  from translate="0px 0px"
  to translate="100px 0px"

keyframes spin
  from rotate=0
  to rotate=360

component App
  state active = false
  state delayed = false
  state moved = false
  state log = ""
  action go
    active = true
  action go_delay
    delayed = true
  action shift
    moved = true
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
  view
    main position="relative" width=300 height=200
      svg position="absolute" left=0 top=0 width=200 height=40 viewBox="0 0 200 40" overflow="hidden" testId="svg" hover=note("s")
        rect x=0 y=0 width=20 height=20 fill="#2563eb" testId="slice" hover=note("slice") animation-name=(active ? "slide" : "none") animation-duration="1s" animation-timing-function="linear" animation-fill-mode="forwards"
        rect x=0 y=20 width=20 height=20 fill="#16a34a" testId="del" hover=note("del") animation-name=(delayed ? "slide" : "none") animation-delay="1s" animation-duration="1s" animation-timing-function="linear" animation-fill-mode="forwards"
      svg position="absolute" left=0 top=60 width=200 height=40 viewBox="0 0 200 40" overflow="hidden" testId="tsvg"
        rect x=0 y=0 width=20 height=20 fill="#f59e0b" testId="tslice" translate=(moved ? "100px 0px" : "0px 0px") transition="translate 1s linear"
      svg position="absolute" left=220 top=0 width=40 height=40 viewBox="0 0 40 40" overflow="hidden" testId="spinner"
        rect x=10 y=10 width=20 height=20 fill="#94a3b8" animation-name="spin" animation-duration="1s" animation-iteration-count="infinite"
      button position="absolute" left=0 top=120 width=40 height=20 testId="go" press=go
        text "Go"
      button position="absolute" left=50 top=120 width=40 height=20 testId="go_delay" press=go_delay
        text "Del"
      button position="absolute" left=100 top=120 width=40 height=20 testId="shift" press=shift
        text "Shift"
"##,
        );
        let slot = |p: &Presenter<()>, k| {
            p.host
                .runner()
                .slot(k)
                .and_then(Value::as_str)
                .unwrap()
                .to_owned()
        };
        let key_of = |p: &Presenter<()>, tid| p.host.kernel().find_by_test_id(tid)[0];
        let (svg, slice, tsvg, tslice) = (
            id(&p, "svg"),
            id(&p, "slice"),
            id(&p, "tsvg"),
            id(&p, "tslice"),
        );
        p.host_mut().lowering = true;
        p.host_mut()
            .engine
            .set_lowered_properties(&crate::host::lower::LOWERED);

        // Start lowered `@keyframes` slide on `slice` at t=0.
        let go_btn = id(&p, "go");
        assert!(p
            .host
            .dispatch_at(go_btn, exact_runner::Event::Press, 0.)
            .is_none());
        p.frame();
        assert_eq!(
            p.host.lowered_mask(key_of(&p, "slice")),
            crate::host::lower::LOWER_TRANSFORM
        );

        // Rest mouse at (60, 10): hits outer svg at t=0, and demands frames while active.
        p.pointer_move(60., 10., 0.).unwrap();
        assert_eq!(slot(&p, "log"), "s+");
        assert_eq!(p.hit(10., 10.), Some(slice));
        assert_eq!(p.hit(60., 10.), Some(svg));
        assert!(p.needs_animation_frame());

        // At 500 ms the 20x20 rect has translated +50pt to [50..70]: hits at (60, 10), misses (10, 10),
        // and resting pointer automatically enters `slice`.
        p.tick(500.);
        assert_eq!(p.hit(60., 10.), Some(slice));
        assert_eq!(p.hit(10., 10.), Some(svg));
        assert_eq!(slot(&p, "log"), "s+ slice+");
        assert!(p.needs_animation_frame());

        // Past completion (1016 ms) the rect rests at [100..120]: resting pointer leaves `slice` and stops ticking.
        p.tick(1016.);
        assert_eq!(p.hit(110., 10.), Some(slice));
        assert_eq!(p.hit(60., 10.), Some(svg));
        assert_eq!(slot(&p, "log"), "s+ slice+ slice-");
        assert!(!p.needs_animation_frame());

        // Delayed lowered animation: sleeps on `wake_due_ms` during delay instead of spinning frames.
        let del_btn = id(&p, "go_delay");
        assert!(p
            .host
            .dispatch_at(del_btn, exact_runner::Event::Press, 1016.)
            .is_none());
        p.frame();
        assert_eq!(
            p.host.lowered_mask(key_of(&p, "del")),
            crate::host::lower::LOWER_TRANSFORM
        );
        p.pointer_move(60., 30., 1016.).unwrap();
        assert!(!p.needs_animation_frame());
        assert_eq!(p.wake_due_ms(), Some(2016.));
        assert!(p.advance(2016.).is_none());
        assert!(p.needs_animation_frame());
        p.tick(2516.);
        assert_eq!(slot(&p, "log"), "s+ slice+ slice- del+");
        p.tick(3032.);
        assert_eq!(slot(&p, "log"), "s+ slice+ slice- del+ del-");
        assert!(!p.needs_animation_frame());

        // Lowered SVG transition (`self.played`) hits at interpolated position rather than snapped target.
        let shift_btn = id(&p, "shift");
        assert!(p
            .host
            .dispatch_at(shift_btn, exact_runner::Event::Press, 3032.)
            .is_none());
        p.frame();
        assert_eq!(
            p.host.lowered_mask(key_of(&p, "tslice")),
            crate::host::lower::LOWER_TRANSFORM
        );
        assert_eq!(p.host.presented(tslice).translate, (100., 0.));
        p.tick(3532.);
        assert_eq!(p.hit(60., 70.), Some(tslice));
        assert_eq!(p.hit(110., 70.), Some(tsvg));

        // Resting pointer outside clipped infinite spinner SVG does not keep frames ticking.
        p.pointer_move(10., 180., 3532.).unwrap();
        assert!(!p.needs_animation_frame());
    }

    /// Lowers the reader's properties, as Android's Canvas host does, then
    /// presses `go` at 0 ms to start the app's animations.
    fn lowered_from(p: &mut Presenter<()>) {
        p.host_mut().lowering = true;
        p.host_mut()
            .engine
            .set_lowered_properties(&crate::host::lower::LOWERED);
        let go = id(p, "go");
        assert!(p
            .host
            .dispatch_at(go, exact_runner::Event::Press, 0.)
            .is_none());
        p.frame();
    }

    fn log(p: &Presenter<()>) -> String {
        p.host
            .runner()
            .slot("log")
            .and_then(exact_runner::Value::as_str)
            .unwrap()
            .to_owned()
    }

    const NOTE: &str = r#"  state go = false
  state log = ""
  action start
    go = true
  action note(tag: string, over: bool)
    log = log == "" ? `${tag}${over ? "+" : "-"}` : `${log} ${tag}${over ? "+" : "-"}`
"#;

    #[test]
    fn lowered_svg_step_edges_recheck_a_resting_pointer() {
        let mut p = boot(&format!(
            r##"keyframes slide
  from translate="0px 0px"
  to translate="100px 0px"

component App
{NOTE}  view
    main position="relative" width=300 height=300
      svg position="absolute" left=0 top=0 width=200 height=40 viewBox="0 0 200 40" overflow="hidden"
        rect x=0 y=0 width=20 height=20 fill="#2563eb" testId="once" hover=note("once") animation-name=(go ? "slide" : "none") animation-duration="1s" animation-timing-function="steps(2, end)" animation-fill-mode="forwards"
        rect x=0 y=20 width=20 height=20 fill="#16a34a" testId="loop" hover=note("loop") animation-name=(go ? "slide" : "none") animation-duration="1s" animation-timing-function="steps(2, end)" animation-iteration-count="infinite"
      button position="absolute" left=0 top=200 width=40 height=20 testId="go" press=start
        text "Go"
"##
        ));
        lowered_from(&mut p);
        for tid in ["once", "loop"] {
            let key = p.host.kernel().find_by_test_id(tid)[0];
            assert_eq!(
                p.host.lowered_mask(key),
                crate::host::lower::LOWER_TRANSFORM,
                "{tid} is lowered"
            );
        }

        // A step jumps the 20px rect onto the resting pointer at 500 ms: the
        // wake lands on that edge and enters it, though the next edge is 1 s.
        p.pointer_move(60., 10., 0.).unwrap();
        assert!(!p.needs_animation_frame());
        assert_eq!(p.wake_due_ms(), Some(500.));
        assert!(p.advance(500.).is_none());
        assert!(p.needs_animation_frame());
        p.tick(500.);
        assert_eq!(log(&p), "once+");
        assert_eq!(p.wake_due_ms(), Some(1000.));
        assert!(p.advance(1000.).is_none());
        p.tick(1000.);
        assert_eq!(log(&p), "once+ once-");

        // An infinite stepped animation rechecks at every step.
        p.pointer_move(60., 30., 1000.).unwrap();
        for (t, want) in [
            (1500., "once+ once- loop+"),
            (2000., "once+ once- loop+ loop-"),
            (2500., "once+ once- loop+ loop- loop+"),
        ] {
            assert_eq!(p.wake_due_ms(), Some(t));
            assert!(p.advance(t).is_none());
            p.tick(t);
            assert_eq!(log(&p), want);
        }
    }

    #[test]
    fn lowered_svg_watch_follows_a_use_instance_where_it_is_drawn() {
        let mut p = boot(&format!(
            r##"keyframes slide
  from translate="0px 0px"
  to translate="100px 0px"

component App
{NOTE}  view
    main position="relative" width=300 height=300
      svg position="absolute" left=290 top=290 width=1 height=1 overflow="hidden"
        defs
          rect id="mover" x=0 y=0 width=20 height=20 fill="#f59e0b" testId="mover" animation-name=(go ? "slide" : "none") animation-duration="1s" animation-timing-function="linear" animation-fill-mode="forwards"
      svg position="absolute" left=0 top=0 width=200 height=40 viewBox="0 0 200 40" overflow="hidden"
        use href="#mover" hover=note("use")
      button position="absolute" left=0 top=200 width=40 height=20 testId="go" press=start
        text "Go"
"##
        ));
        lowered_from(&mut p);
        let key = p.host.kernel().find_by_test_id("mover")[0];
        assert_eq!(
            p.host.lowered_mask(key),
            crate::host::lower::LOWER_TRANSFORM
        );
        // The definition sits in a clipped 1x1 `svg`; it moves where its
        // `use` draws it.
        p.pointer_move(60., 10., 0.).unwrap();
        assert!(p.needs_animation_frame());
        p.tick(500.);
        assert_eq!(log(&p), "use+");
        p.tick(1016.);
        assert_eq!(log(&p), "use+ use-");
        assert!(!p.needs_animation_frame());
    }

    #[test]
    fn lowered_svg_watch_skips_what_cannot_change_a_hit() {
        let mut p = boot(&format!(
            r##"keyframes spin
  from rotate=0
  to rotate=360

component App
{NOTE}  view
    main position="relative" width=300 height=300
      svg position="absolute" left=0 top=100 width=24 height=24 viewBox="0 0 24 24" overflow="visible" pointer-events="none"
        rect x=2 y=2 width=20 height=20 fill="#94a3b8" testId="deco" animation-name=(go ? "spin" : "none") animation-duration="1s" animation-iteration-count="infinite"
      svg position="absolute" left=100 top=100 width=24 height=24 viewBox="0 0 24 24"
        rect x=2 y=2 width=20 height=20 fill="#94a3b8" testId="busy" animation-name=(go ? "spin" : "none") animation-duration="1s" animation-iteration-count="infinite"
      svg position="absolute" left=200 top=100 width=24 height=24 viewBox="0 0 24 24" hover=note("watched")
        rect x=2 y=2 width=20 height=20 fill="#94a3b8" testId="watched" animation-name=(go ? "spin" : "none") animation-duration="1s" animation-iteration-count="infinite"
      button position="absolute" left=0 top=200 width=40 height=20 testId="go" press=start
        text "Go"
"##
        ));
        lowered_from(&mut p);
        for tid in ["deco", "busy", "watched"] {
            let key = p.host.kernel().find_by_test_id(tid)[0];
            assert_ne!(p.host.lowered_mask(key), 0, "{tid} is lowered");
        }
        // A spinner that cannot take a hit wakes nothing, over its box or
        // where its visible overflow reaches.
        p.pointer_move(12., 112., 0.).unwrap();
        assert!(!p.needs_animation_frame());
        p.pointer_move(60., 60., 0.).unwrap();
        assert!(!p.needs_animation_frame());
        // Nor does one that takes hits where no hover can change.
        p.pointer_move(112., 112., 0.).unwrap();
        assert!(!p.needs_animation_frame());
        // One whose `svg` answers hover is followed.
        p.pointer_move(212., 112., 0.).unwrap();
        assert_eq!(log(&p), "watched+");
        assert!(p.needs_animation_frame());
    }

    #[test]
    fn svg_text_bounding_box_hits_between_its_runs() {
        use exact_kernel::Cursor;

        let mut p = boot(&format!(
            r##"component App
{NOTE}  view
    main width=300 height=100
      svg width=300 height=100 viewBox="0 0 300 100" testId="svg" hover=note("s") cursor="crosshair"
        text x=10 y=40 font-size=20 fill="#111" pointer-events="bounding-box" testId="t" hover=note("t") cursor="pointer"
          tspan "AB"
          tspan x=110 cursor="help" "CD"
        text x=10 y=80 font-size=20 fill="#111" testId="plain" hover=note("plain")
          tspan "AB"
          tspan x=110 "CD"
"##
        ));
        let (svg, t) = (id(&p, "svg"), id(&p, "t"));
        // On a run, the run's own cursor; between the runs, the text's box.
        assert_eq!(p.hit(118., 35.), Some(t));
        assert_eq!(p.cursor_at(118., 35.), Cursor::Help);
        assert_eq!(p.hit(55., 35.), Some(t));
        assert_eq!(p.cursor_at(55., 35.), Cursor::Pointer);
        p.pointer_move(55., 35., 10.).unwrap();
        assert_eq!(log(&p), "s+ t+");
        // Without `bounding-box` the gap is the `svg`'s.
        assert_eq!(p.hit(55., 75.), Some(svg));
        assert_eq!(p.cursor_at(55., 75.), Cursor::Crosshair);
    }

    #[test]
    fn hit_scene_cache_reuses_within_epoch_and_invalidates_on_changes() {
        use exact_kernel::Cursor;

        let mut p = boot(
            r##"keyframes slide
  from translate="0px 0px"
  to translate="100px 0px"

component App
  state moved = false
  state animating = false
  action move_rect
    moved = true
  action start_anim
    animating = true
  view
    main position="relative" width=300 height=200
      svg position="absolute" left=0 top=0 width=200 height=80 viewBox="0 0 200 80" cursor="crosshair" testId="svg"
        rect x=(moved ? 120 : 10) y=10 width=40 height=40 fill="#2563eb" cursor="pointer" testId="a"
        rect x=70 y=10 width=40 height=40 fill="#16a34a" cursor="grab" testId="b" animation-name=(animating ? "slide" : "none") animation-duration="1s" animation-timing-function="linear" animation-fill-mode="forwards"
      button position="absolute" left=0 top=100 width=40 height=20 testId="move" press=move_rect
        text "Move"
      button position="absolute" left=50 top=100 width=40 height=20 testId="anim" press=start_anim
        text "Anim"
"##,
        );
        let (svg, a, b) = (id(&p, "svg"), id(&p, "a"), id(&p, "b"));
        let resolves = |p: &Presenter<()>| p.svg_hit_cache.borrow().resolves;

        // First move over `a` calls hover_at + pointer_moved_over; cursor_at and subsequent moves
        // in the same presentation epoch reuse the single resolved scene.
        p.svg_hit_cache.borrow_mut().resolves = 0;
        p.pointer_move(25., 25., 10.).unwrap();
        assert_eq!(p.cursor_at(25., 25.), Cursor::Pointer);
        assert_eq!(p.hit(25., 25.), Some(a));
        p.pointer_move(85., 25., 20.).unwrap();
        assert_eq!(p.cursor_at(85., 25.), Cursor::Grab);
        assert_eq!(p.hit(85., 25.), Some(b));
        p.pointer_move(140., 25., 30.).unwrap();
        assert_eq!(p.cursor_at(140., 25.), Cursor::Crosshair);
        assert_eq!(p.hit(140., 25.), Some(svg));
        assert_eq!(
            resolves(&p),
            1,
            "repeated pointer moves, hits and cursor queries in one epoch must resolve the SVG scene once"
        );

        // A state commit moving `a` to x=120 invalidates the cache immediately.
        let move_btn = id(&p, "move");
        assert!(p
            .host
            .dispatch_at(move_btn, exact_runner::Event::Press, 40.)
            .is_none());
        p.frame();
        assert_eq!(p.hit(25., 25.), Some(svg));
        assert_eq!(p.hit(140., 25.), Some(a));
        assert_eq!(p.cursor_at(140., 25.), Cursor::Pointer);
        assert_eq!(
            resolves(&p),
            2,
            "commit must re-resolve once and reuse across subsequent hits and cursor queries"
        );

        // A scheme flip invalidates the cache.
        p.set_system_scheme(true);
        assert_eq!(p.hit(140., 25.), Some(a));
        assert_eq!(
            resolves(&p),
            3,
            "dark-mode toggle must invalidate cached scene"
        );

        // An active lowered SVG animation caches across queries at the same sample time and
        // re-resolves when the sample time advances.
        p.host_mut().lowering = true;
        p.host_mut()
            .engine
            .set_lowered_properties(&crate::host::lower::LOWERED);
        let anim_btn = id(&p, "anim");
        assert!(p
            .host
            .dispatch_at(anim_btn, exact_runner::Event::Press, 100.)
            .is_none());
        p.frame();
        let before_tick = resolves(&p);
        p.tick(600.);
        assert_eq!(p.hit(135., 25.), Some(b));
        assert_eq!(p.cursor_at(135., 25.), Cursor::Grab);
        assert_eq!(p.hit(85., 25.), Some(svg));
        assert_eq!(
            resolves(&p),
            before_tick + 1,
            "hits and cursor queries at the same lowered sample time must share one scene"
        );
        p.tick(1100.);
        assert_eq!(p.hit(185., 25.), Some(b));
        assert_eq!(
            resolves(&p),
            before_tick + 2,
            "advancing lowered animation time must re-resolve"
        );
    }
}
