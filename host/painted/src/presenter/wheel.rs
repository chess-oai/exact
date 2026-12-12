use super::*;

#[derive(Default)]
struct WheelProbe {
    hit: Option<Option<ViewId>>,
    collection_limits: Option<BTreeMap<ViewId, f32>>,
    cached_bounds: Vec<(ViewId, crate::paint::ScrollBounds)>,
}

impl<D: DataSource> Presenter<D> {
    pub(crate) fn desktop_scroll_focus(&self, id: ViewId) -> bool {
        cfg!(windows)
            && self.host.kernel().node(id).is_some_and(|n| {
                let (x, y) = effective_overflow(&n);
                !matches!(n.node_type, NodeType::TextInput | NodeType::Control)
                    && (matches!(x, Overflow::Auto | Overflow::Scroll)
                        || matches!(y, Overflow::Auto | Overflow::Scroll))
            })
            && self
                .scroller(id, &self.collection_scroll_limits())
                .is_some_and(|s| s.axes.0 || s.axes.1)
    }

    /// Windows ScrollView keys leave focus in the region being scrolled.
    /// https://learn.microsoft.com/windows/apps/design/input/keyboard-interactions
    pub(super) fn desktop_scroll_key(&mut self, name: &str) -> bool {
        let held = self.modifiers();
        if !cfg!(windows)
            || held.alt
            || held.meta
            || held.shift
            || held.ctrl && !matches!(name, "Home" | "End")
            || !matches!(
                name,
                "PageUp"
                    | "PageDown"
                    | "Home"
                    | "End"
                    | "ArrowUp"
                    | "ArrowDown"
                    | "ArrowLeft"
                    | "ArrowRight"
            )
        {
            return false;
        }
        if self.focus.is_some_and(|id| {
            self.input_surface(id).is_some()
                || self.host.kernel().node(id).is_none_or(|n| {
                    n.node_type == NodeType::TextInput
                        || n.node_type == NodeType::Control
                            && exact_kernel::ControlKind::of(n.node_type, n.props)
                                != Some(exact_kernel::ControlKind::Button)
                        || matches!(
                            n.props.str(PropId::AccessibilityRole),
                            Some(
                                "textbox"
                                    | "searchbox"
                                    | "combobox"
                                    | "slider"
                                    | "spinbutton"
                                    | "listbox"
                            )
                        )
                })
        }) {
            return false;
        }
        self.restore_scroll_anchors();
        let limits = self.collection_scroll_limits();
        let mut at = self.focus;
        loop {
            let id = at.unwrap_or(PAGE);
            if let Some(s) = self.scroller(id, &limits) {
                let horizontal = matches!(name, "ArrowLeft" | "ArrowRight")
                    || matches!(name, "Home" | "End") && !s.axes.1 && !held.ctrl;
                let active = if horizontal { s.axes.0 } else { s.axes.1 };
                if active {
                    let port = if id == PAGE {
                        s.port
                    } else if let Some(b) = self.box_of(id) {
                        [b.rect.0, b.rect.1, b.rect.2, b.rect.3]
                    } else {
                        return false;
                    };
                    let mut to = s.offset;
                    let (value, max, page) = if horizontal {
                        (&mut to.0, s.max.0, port[2])
                    } else {
                        (&mut to.1, s.max.1, port[3])
                    };
                    *value = match name {
                        "Home" => 0.,
                        "End" => max,
                        "PageUp" => *value - page,
                        "PageDown" => *value + page,
                        "ArrowUp" | "ArrowLeft" => *value - 16.,
                        _ => *value + 16.,
                    };
                    self.scroll_to(id, to);
                    return true;
                }
            }
            if id == PAGE || self.alert_inert() && self.alert_root() == Some(id) {
                return false;
            }
            at = self.scroll_parent(id);
        }
    }

    /// A wheel at a point (the web's sign: a positive `dy` scrolls down): a
    /// mouse wheel's tick, or one whose device the host does not know.
    /// A phase-less tick is its own gesture and is not split (LLP 1070 G2,
    /// Chrome's measured tick): the innermost scroll container under the point
    /// that can take ANY of its components takes those it can, clamped, and
    /// the rest is dropped. One that can take none chains to the next scroller
    /// up, then the page, unless its `overscroll-behavior` is `contain` or
    /// `none` on an axis the tick moves along: it keeps (drops) the tick.
    pub fn wheel_at(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        self.wheel_tick_at_with_hit(x, y, dx, dy, false, WheelProbe::default());
    }

    /// [`Presenter::wheel_at`] for a tick the host knows is a touchpad's
    /// (precise deltas). On a snapping scroller it is never a notch, however
    /// long, and its run rests at the position nearest where it stopped
    /// (`Presenter::settle_wheel_snaps`).
    pub fn touchpad_at(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        self.wheel_tick_at_with_hit(x, y, dx, dy, true, WheelProbe::default());
    }

    /// Like [`Presenter::wheel_at`] / [`Presenter::touchpad_at`], sizing pixel
    /// deltas from the scroller chain under `(x, y)` in the same hit pass so
    /// hosts that translate line notches do not hit-test or walk scrollers twice.
    pub fn wheel_sized_at(
        &mut self,
        x: f32,
        y: f32,
        touchpad: bool,
        size: impl FnOnce(&[Scroller], (f32, f32)) -> (f32, f32),
    ) {
        if !x.is_finite() || !y.is_finite() || !self.display.contains(x, y) {
            return;
        }
        let hit = self.hit(x, y);
        let (chain, probe) = self.wheel_scrollers_from(hit, x, y);
        let (dx, dy) = size(&chain, self.viewport);
        self.wheel_tick_at_with_hit(x, y, dx, dy, touchpad, probe);
    }

    /// Scroller chain for line-wheel delta sizing without touch-claim walks or
    /// `PaintedBox` clones, keeping the hit, scroll bounds, and collection
    /// limits for the wheel walk that follows.
    fn wheel_scrollers_from(
        &self,
        hit: Option<ViewId>,
        x: f32,
        y: f32,
    ) -> (Vec<Scroller>, WheelProbe) {
        let Some(hit) = hit else {
            return (
                Vec::new(),
                WheelProbe {
                    hit: Some(None),
                    ..Default::default()
                },
            );
        };
        let kernel = self.host.kernel();
        let mut collection_limits = None;
        let mut chain = Vec::new();
        let mut cached_bounds = Vec::new();
        let mut open = (true, true);
        let mut at = Some(hit);
        let scrolls = |o: Overflow| matches!(o, Overflow::Scroll | Overflow::Auto);
        while let Some(id) = at {
            let Some(node) = kernel.node(id) else { break };
            let contained =
                |b: exact_kernel::OverscrollBehavior| b != exact_kernel::OverscrollBehavior::Auto;
            let cut = (
                contained(node.style.overscroll_behavior_x),
                contained(node.style.overscroll_behavior_y),
            );
            let zooms = crate::paint::zoom::range(&node).is_some();
            let parent = self.scroll_parent(id).or_else(|| {
                node.node_type
                    .is_svg_element()
                    .then_some(node.parent)
                    .flatten()
            });
            let bounds = self.display.bounds(kernel, id).unwrap_or_else(|| {
                let limits =
                    collection_limits.get_or_insert_with(|| self.collection_scroll_limits());
                self.brush.scroll_bounds(
                    kernel,
                    self.host.content_region(),
                    &node,
                    limits.get(&id).copied(),
                    &|id| self.host.presented(id),
                    self.host.transformed_presented(),
                )
            });
            cached_bounds.push((id, bounds));
            let (ox, oy) = bounds.axes;
            if scrolls(ox) || scrolls(oy) {
                let min = (bounds.min.0.min(0.0), bounds.min.1.min(0.0));
                let max = (bounds.max.0.max(0.0), bounds.max.1.max(0.0));
                let mut s = Scroller {
                    id,
                    axes: (
                        scrolls(ox) && (min.0 < 0.0 || max.0 > 0.0) && open.0,
                        scrolls(oy) && (min.1 < 0.0 || max.1 > 0.0) && open.1,
                    ),
                    min,
                    max,
                    offset: self.scroll.get(&id).copied().unwrap_or((0.0, 0.0)),
                    from_right: self
                        .brush
                        .field_text
                        .get(&id)
                        .is_some_and(|field| field.scrolls_from_right()),
                    port: [0.0; 4],
                    node: false,
                };
                open = (open.0 && !cut.0, open.1 && !cut.1);
                if s.axes.0 || s.axes.1 || zooms {
                    if let Some(b) = self
                        .boxes
                        .iter()
                        .find(|b| b.id == id && self.display.allows(kernel, id))
                    {
                        s.port = if b.has_played_hit() {
                            scrollers::painted_port(&self.resolved_box(b))
                        } else {
                            scrollers::painted_port(b)
                        };
                    } else if let Some(b) = self
                        .inline_box(id)
                        .filter(|_| self.display.allows(kernel, id))
                    {
                        s.port = scrollers::painted_port(&b);
                    }
                    chain.push(s);
                }
            }
            at = parent;
        }
        let mut page = self.page_scroller();
        page.axes = (page.axes.0 && open.0, page.axes.1 && open.1);
        if page.axes.0 || page.axes.1 {
            chain.push(page);
        }
        if self.alert_inert() || (!self.alerts.is_empty() && self.in_popover(hit)) {
            if self.alert_inert() || self.stage_claims(x, y).is_some() {
                chain.retain(|s| s.id != PAGE && self.alert_holds(s.id));
            }
        } else {
            match self.stage_claims(x, y) {
                Some(false) => chain.clear(),
                Some(true) => {
                    let route = self.top_sheet().map(|(id, _)| id);
                    chain
                        .retain(|s| s.id != PAGE && route.is_some_and(|r| self.is_inside(s.id, r)));
                }
                None => {}
            }
        }
        (
            chain,
            WheelProbe {
                hit: Some(Some(hit)),
                collection_limits,
                cached_bounds,
            },
        )
    }

    fn wheel_tick_at_with_hit(
        &mut self,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        touchpad: bool,
        probe: WheelProbe,
    ) {
        let WheelProbe {
            hit: initial_hit,
            mut collection_limits,
            mut cached_bounds,
        } = probe;
        if ![x, y, dx, dy].iter().all(|v| v.is_finite())
            || (dx == 0.0 && dy == 0.0)
            || !self.display.contains(x, y)
        {
            return;
        }
        if self.menu_wheel(x, y, dy) || self.overlay_wheel(x, y, dy) {
            return;
        }
        let mut hit = initial_hit.unwrap_or_else(|| self.hit(x, y));
        if self.alert_inert() && hit.is_none() {
            return;
        }
        self.person_scrolls += 1;
        if self.restore_scroll_anchors() {
            collection_limits = None;
            cached_bounds.clear();
            hit = self.hit(x, y);
        }
        // A canvas that wants input takes the wheel, and the nodes' own
        // `wheel` is still heard (review b5-b 2), as the web's element hears it.
        let canvas = self.surface_wheel(hit, x, y, dx, dy, self.pointer_now());
        let (prevented, dispatched) = self.wheel_event(hit, x, y, dx, dy);
        if prevented || canvas {
            return;
        }
        // `ctrl`+wheel is a pinch that is not a touch (LLP 1057.001.000 §3).
        if self.modifiers().ctrl && self.wheel_zoom(x, y, dy) {
            return;
        }
        // A scrollbar drag bypasses contact recognition.
        if self.brush.scrollbars.drag.take().is_some() {
            self.dirty = true;
        }
        if let Some(owner) = self.brush.scrollbars.pressed.take() {
            self.pointers.cancelled |= self.pressed & owner.press_bit();
        }
        // A wheel takes over a recognized UI gesture, leaving pending presses
        // and game pointer capture intact (LLP 1015.002, 1057.001 §6).
        let mut cancelled = false;
        if self.contact_canvas().is_none() && self.contact_has_gesture() {
            cancelled = true;
            if let Err(error) = self.pointer_cancel(self.pointer_now()) {
                self.host.log(error);
            }
        }
        let mut at = if dispatched || cancelled {
            collection_limits = None;
            cached_bounds.clear();
            self.hit(x, y)
        } else {
            hit
        };
        while let Some(id) = at {
            let kernel = self.host.kernel();
            let Some(node) = kernel.node(id) else { break };
            let bounds = cached_bounds
                .iter()
                .find_map(|&(cached_id, b)| (cached_id == id).then_some(b))
                .or_else(|| self.display.bounds(kernel, id))
                .unwrap_or_else(|| {
                    let limits =
                        collection_limits.get_or_insert_with(|| self.collection_scroll_limits());
                    self.brush.scroll_bounds(
                        kernel,
                        self.host.content_region(),
                        &node,
                        limits.get(&id).copied(),
                        &|id| self.host.presented(id),
                        self.host.transformed_presented(),
                    )
                });
            let (ox, oy) = bounds.axes;
            let scrolls = matches!(ox, Overflow::Scroll | Overflow::Auto)
                || matches!(oy, Overflow::Scroll | Overflow::Auto);
            let contained =
                |b: exact_kernel::OverscrollBehavior| b != exact_kernel::OverscrollBehavior::Auto;
            let stops = scrolls
                && ((dx != 0.0 && contained(node.style.overscroll_behavior_x))
                    || (dy != 0.0 && contained(node.style.overscroll_behavior_y)));
            // An SVG element has no display box: its ancestors scroll it.
            let parent = self.scroll_parent(id).or_else(|| {
                node.node_type
                    .is_svg_element()
                    .then_some(node.parent)
                    .flatten()
            });
            if self.scroll_container_by(id, bounds, dx, dy, touchpad) {
                self.last_wheel = Some(id);
                return;
            }
            // At every requested edge, containment or the modal ends the chain.
            if stops || self.alert_inert() && self.alert_root() == Some(id) {
                return;
            }
            at = parent;
        }
        if self.alert_inert() {
            return;
        }
        let doc = self.document();
        let viewport = self.display.viewport().unwrap_or(self.viewport);
        let max = ((doc.0 - viewport.0).max(0.0), (doc.1 - viewport.1).max(0.0));
        let next = (
            (self.page.0 + dx).clamp(0.0, max.0),
            (self.page.1 + dy).clamp(0.0, max.1),
        );
        let moved = self.anchor_input(PAGE, self.page, dy, next);
        if next != self.page || moved.is_some_and(|dy| dy != 0.) {
            self.retire_for_wheel(PAGE);
            self.page = next;
            self.dirty = true;
            if let Some(error) = self.refresh_transform_geometry() {
                self.host.log(error);
            }
        }
    }

    /// Apply one input to a container. False means neither axis can move.
    pub(super) fn scroll_container_by(
        &mut self,
        id: ViewId,
        bounds: crate::paint::ScrollBounds,
        dx: f32,
        dy: f32,
        touchpad: bool,
    ) -> bool {
        let dx = if self
            .brush
            .field_text
            .get(&id)
            .is_some_and(|field| field.scrolls_from_right())
        {
            -dx
        } else {
            dx
        };
        let (ox, oy) = bounds.axes;
        let (min, max) = (bounds.min, bounds.max);
        let off = self.scroll.get(&id).copied().unwrap_or((0.0, 0.0));
        let takes = |axis: Overflow, d: f32, off: f32, min: f32, max: f32| {
            matches!(axis, Overflow::Scroll | Overflow::Auto)
                && d != 0.0
                && max > min
                && ((d > 0.0 && off < max) || (d < 0.0 && off > min))
        };
        let take_x = takes(ox, dx, off.0, min.0, max.0);
        let (input_y, input_max) = self
            .anchor_input_position(id, off.1)
            .unwrap_or((off.1, max.1));
        let take_y = takes(oy, dy, input_y, min.1, input_max);
        if !take_x && !take_y {
            return false;
        }
        let nx = if take_x {
            (off.0 + dx).clamp(min.0, max.0)
        } else {
            off.0
        };
        let ny = if take_y {
            (off.1 + dy).clamp(min.1, max.1)
        } else {
            off.1
        };
        let ((nx, ny), wheel_pending) = if self
            .host
            .kernel()
            .node(id)
            .is_some_and(|n| n.style.scroll_snap_type != exact_kernel::ScrollSnapType::None)
        {
            self.wheel_snapped(
                id,
                off,
                (nx, ny),
                (if take_x { dx } else { 0.0 }, if take_y { dy } else { 0.0 }),
                touchpad,
            )
        } else {
            ((nx, ny), false)
        };
        // A wheel is a new input: the list's own pending position is retired now (`ack.rs`).
        self.retire_for_wheel(id);
        let moved = self.anchor_input(id, off, if take_y { dy } else { 0. }, (nx, ny));
        self.scroll.insert(id, (nx, ny));
        self.publish_scroll_offset(id);
        // A perpendicular tick along an axis a running glide does not animate
        // shifts that idle axis instead of cancelling the glide mid-snap.
        let keep_glide =
            !wheel_pending && self.glides.shift_idle_axis(id, take_x, take_y, (nx, ny));
        if (nx, ny) != off || moved.is_some_and(|dy| dy != 0.) {
            let completion = if wheel_pending {
                Completion::Wheel
            } else if keep_glide {
                Completion::Glide
            } else {
                Completion::Instant
            };
            if keep_glide {
                self.snap_requested(id, off, (nx, ny));
            }
            self.scroll_end_input(id, off, completion);
        }
        // Stop any running settle glide after transferring completion ownership so
        // `scroll_end_moved` does not emit a premature end for the replaced glide.
        if !keep_glide {
            self.stop_glide(id);
        }
        self.dirty = true;
        self.collection_scrolled_or_deferred(id, off);
        self.scroll_timelines();
        if let Some(error) = self.refresh_transform_geometry() {
            self.host.log(error);
        }
        true
    }
}

#[cfg(all(test, windows))]
mod keyboard_tests {
    use super::*;

    fn boot(source: &str) -> Presenter<()> {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (280., 260.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        p
    }

    fn id(p: &Presenter<()>, name: &str) -> ViewId {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    }

    fn key(p: &mut Presenter<()>, name: &str) {
        let now = p.host.now();
        p.key_down(name, now + 1.);
        p.key_up(name, name, now + 2.);
        p.frame();
    }

    fn click(p: &mut Presenter<()>, x: f32, y: f32) {
        let now = p.host.now();
        p.pointer_down(x, y, now + 1.).unwrap();
        p.pointer_up(x, y, now + 2.).unwrap();
    }

    #[test]
    fn windows_scroller_takes_tab_click_and_navigation_keys_without_editing() {
        let mut p = boot(
            r#"component App
  view
    column width=280 height=260
      button "Before" testId="before" height=32
      column width=240 height=160 flex-shrink=0 overflow="auto" testId="list"
        box width=800 height=1000 flex-shrink=0
          text "Transcript"
      input value="draft" testId="editor" height=32
"#,
        );
        let list = id(&p, "list");
        key(&mut p, "Tab");
        assert_eq!(p.focus, Some(id(&p, "before")));
        key(&mut p, "Tab");
        assert_eq!(p.focus, Some(list));
        for (name, y) in [
            ("PageDown", 160.),
            ("PageDown", 320.),
            ("ArrowUp", 304.),
            ("Home", 0.),
            ("End", 840.),
            ("ArrowDown", 840.),
            ("PageUp", 680.),
        ] {
            key(&mut p, name);
            assert_eq!(p.scroll_of(list).1, y, "{name}");
            assert_eq!(p.focus, Some(list));
        }
        key(&mut p, "ArrowRight");
        assert_eq!(p.scroll_of(list).0, 16.);
        p.hold_modifier("ControlLeft", true);
        key(&mut p, "Home");
        p.hold_modifier("ControlLeft", false);
        assert_eq!(p.scroll_of(list), (16., 0.));
        key(&mut p, "ArrowLeft");
        key(&mut p, "Tab");
        let editor = id(&p, "editor");
        assert_eq!(p.focus, Some(editor));
        for name in ["Home", "End", "PageDown", "ArrowDown"] {
            key(&mut p, name);
            assert_eq!(p.scroll_of(list), (0., 0.));
            assert_eq!(p.field_text(editor), "draft");
        }
        click(&mut p, 50., 80.);
        assert_eq!(p.focus, Some(list));
        key(&mut p, "PageDown");
        assert_eq!(p.scroll_of(list).1, 160.);
    }

    #[test]
    fn windows_scroll_keys_stay_in_the_focused_region_at_its_edge() {
        let mut p = boot(
            r#"component App
  view
    column width=240 height=200 overflow-y="auto" testId="outer"
      column width=200 height=100 flex-shrink=0 overflow-y="auto" testId="inner"
        box height=500 flex-shrink=0
          text "Inner"
      box height=1000 flex-shrink=0
"#,
        );
        let inner = id(&p, "inner");
        let outer = id(&p, "outer");
        click(&mut p, 30., 30.);
        assert_eq!(p.focus, Some(inner));
        key(&mut p, "End");
        assert_eq!(p.scroll_of(inner).1, 400.);
        key(&mut p, "PageDown");
        assert_eq!(p.scroll_of(inner).1, 400.);
        assert_eq!(p.scroll_of(outer).1, 0.);
        p.set_focus(Some(outer), p.host.now() + 1.);
        key(&mut p, "PageDown");
        assert_eq!(p.scroll_of(outer).1, 200.);
    }

    #[test]
    fn windows_virtualized_transcript_takes_focus_and_pages_through_its_model_extent() {
        let rows = (0..100)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        let source = format!(
            r#"component App
  state rows = [{rows}]
  view
    list virtualized=true scroll-start="end" estimated-item-height=40 width=240 height=200 testId="list"
      for n in rows key=n
        text `Message ${{n}}` height=40
"#
        );
        let mut p = boot(&source);
        for _ in 0..16 {
            p.pump(p.host.now());
            if !p.dirty() && !p.collection.pending() {
                break;
            }
            p.frame();
        }
        let list = id(&p, "list");
        let bottom = p.scroll_of(list).1;
        assert!(bottom > 3000.);
        assert!(p.host.collections()[0].rows.len() < 100);
        click(&mut p, 150., 100.);
        assert_eq!(p.focus, Some(list));
        key(&mut p, "PageUp");
        assert_eq!(p.scroll_of(list).1, bottom - 200.);
        key(&mut p, "Home");
        assert_eq!(p.scroll_of(list).1, 0.);
        key(&mut p, "End");
        assert_eq!(p.scroll_of(list).1, bottom);
        assert_eq!(p.focus, Some(list));
    }

    #[test]
    fn windows_scroll_keys_respect_prevention_modifiers_and_negative_tabindex() {
        let mut p = boot(
            r#"component App
  action handled(k: string)
    if k == "PageDown"
      preventDefault()
  view
    column width=240 height=200 overflow-y="auto" tabindex=-1 key=handled testId="list"
      box height=1000 flex-shrink=0
        text "Transcript"
"#,
        );
        let list = id(&p, "list");
        key(&mut p, "Tab");
        assert_eq!(p.focus, None);
        click(&mut p, 30., 30.);
        assert_eq!(p.focus, Some(list));
        key(&mut p, "PageDown");
        assert_eq!(p.scroll_of(list).1, 0.);
        for modifier in ["ShiftLeft", "AltLeft", "MetaLeft"] {
            p.hold_modifier(modifier, true);
            key(&mut p, "End");
            p.hold_modifier(modifier, false);
            assert_eq!(p.scroll_of(list).1, 0.);
        }
        key(&mut p, "End");
        assert_eq!(p.scroll_of(list).1, 800.);
    }
}

#[cfg(test)]
mod hit_sharing_tests {
    use super::*;

    fn boot(source: &str, size: (f32, f32)) -> Presenter<()> {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            size,
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        p
    }

    fn id(p: &Presenter<()>, name: &str) -> ViewId {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    }

    fn count_hits<R>(f: impl FnOnce() -> R) -> (R, usize) {
        svg_hit::HIT_COUNT.with(|c| c.set(0));
        let out = f();
        let hits = svg_hit::HIT_COUNT.with(|c| c.get());
        (out, hits)
    }

    #[test]
    fn wheel_at_touchpad_at_and_wheel_sized_at_hit_test_once_without_wheel_handlers() {
        let mut p = boot(
            r#"component App
  view
    column width=240 height=200 overflow-y="auto" testId="outer"
      column width=200 height=80 flex-shrink=0 overflow-y="auto" testId="inner"
        box height=400 flex-shrink=0
          text "Inner"
      box height=900 flex-shrink=0
"#,
            (240., 200.),
        );
        let inner = id(&p, "inner");
        let outer = id(&p, "outer");

        let (_, hits) = count_hits(|| p.wheel_at(50., 40., 0., 48.));
        assert_eq!(hits, 1, "wheel_at must run a single hit test");
        assert_eq!(p.scroll_of(inner).1, 48.);

        p.frame();
        let (_, hits) = count_hits(|| p.touchpad_at(50., 40., 0., 32.));
        assert_eq!(hits, 1, "touchpad_at must run a single hit test");
        assert_eq!(p.scroll_of(inner).1, 80.);

        // Page-sized notch via wheel_sized_at sizes from the receiving scroller's port in one hit.
        p.frame();
        let mut ports = Vec::new();
        let (_, hits) = count_hits(|| {
            p.wheel_sized_at(50., 40., false, |chain, _| {
                ports = chain.iter().map(|s| (s.id, s.port[3])).collect();
                (0., chain[0].port[3])
            });
        });
        assert_eq!(hits, 1, "wheel_sized_at must run a single hit test");
        assert_eq!(ports, vec![(inner, 80.), (outer, 200.)]);
        assert_eq!(p.scroll_of(inner).1, 160.);

        // At inner's bottom edge, wheel_sized_at chains to outer and sees its port in the same chain.
        p.scroll_to(inner, (0., 320.)).unwrap();
        p.frame();
        let (_, hits) = count_hits(|| {
            p.wheel_sized_at(50., 40., false, |chain, vp| {
                let page = chain
                    .iter()
                    .find(|s| s.axes.1 && s.offset.1 < s.max.1)
                    .map_or(vp.1, |s| s.port[3]);
                (0., page)
            });
        });
        assert_eq!(hits, 1);
        assert_eq!(p.scroll_of(inner).1, 320.);
        assert_eq!(p.scroll_of(outer).1, 200.);
    }

    #[test]
    fn wheel_rehits_after_an_unprevented_wheel_handler_and_skips_scroll_when_prevented() {
        let mut p = boot(
            r#"component App
  state block = false
  state hide_inner = false
  action on_wheel
    if block
      preventDefault()
    else
      hide_inner = true
  view
    column width=240 height=200 overflow-y="auto" testId="outer"
      if !hide_inner
        column width=200 height=80 flex-shrink=0 overflow-y="auto" wheel=on_wheel testId="inner"
          box height=400 flex-shrink=0
            text "Inner"
      box height=900 flex-shrink=0
"#,
            (240., 200.),
        );
        let outer = id(&p, "outer");
        // Unprevented handler hides `inner`: presenter must re-hit and scroll `outer`.
        let (_, hits) = count_hits(|| {
            p.wheel_sized_at(50., 40., false, |_, _| (0., 60.));
        });
        assert_eq!(
            hits, 2,
            "unprevented wheel handler must re-hit before scrolling"
        );
        assert_eq!(p.scroll_of(outer).1, 60.);

        // Prevented handler consumes the wheel with a single hit test and zero scroll.
        let mut prevented = boot(
            r#"component App
  action on_wheel
    preventDefault()
  view
    column width=240 height=200 overflow-y="auto" wheel=on_wheel testId="outer"
      box height=900 flex-shrink=0
"#,
            (240., 200.),
        );
        let outer = id(&prevented, "outer");
        let (_, hits) = count_hits(|| {
            prevented.wheel_sized_at(50., 40., false, |_, _| (0., 60.));
        });
        assert_eq!(
            hits, 1,
            "prevented wheel handler must stop after its single hit"
        );
        assert_eq!(prevented.scroll_of(outer).1, 0.);
    }

    #[test]
    fn wheel_sized_at_matches_scrollers_at_overscroll_containment_and_rtl_input() {
        let mut p = boot(
            r#"component App
  view
    column width=240 height=200 overflow-y="auto" testId="outer"
      column width=200 height=80 flex-shrink=0 overflow-y="auto" overscroll-behavior-y="contain" testId="inner"
        box height=400 flex-shrink=0
          text "Inner"
      box height=900 flex-shrink=0
"#,
            (240., 200.),
        );
        let inner = id(&p, "inner");
        let outer = id(&p, "outer");
        let expected_chain = p.scrollers_at(50., 40.).chain;
        let mut sized_chain = Vec::new();
        p.wheel_sized_at(50., 40., false, |chain, _| {
            sized_chain = chain.to_vec();
            (0., 40.)
        });
        assert_eq!(sized_chain.len(), expected_chain.len());
        for (a, b) in sized_chain.iter().zip(&expected_chain) {
            assert_eq!(
                (a.id, a.axes, a.min, a.max, a.offset, a.from_right, a.port),
                (b.id, b.axes, b.min, b.max, b.offset, b.from_right, b.port)
            );
        }
        assert_eq!(p.scroll_of(inner).1, 40.);
        assert_eq!(p.scroll_of(outer).1, 0.);
    }
}
