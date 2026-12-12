//! Paint motion on the Linux host (LLP 1062): the engine samples colours and
//! the shadow like any property; the painter paints a presented value over
//! its row while the two differ. An animating `color` also reaches the views
//! and inline runs that inherit it, as a browser's inheriting element shows
//! it, and each `currentcolor` border side among them. An SVG element's
//! inherited `fill` and `stroke` reach its descendants through the scene's
//! resolver (LLP 1055.000 D15).

use super::Host;
use exact_kernel::motion::{layout_presented, motion_node, node_key};
use exact_kernel::{CommitReceipt, StyleId, ViewId};
use exact_motion::{Presentation, Property, Value};
use exact_runner::DataSource;

/// The SVG geometry rows, in `Presented::svg`'s order.
const SVG: [Property; 8] = [
    Property::R,
    Property::StrokeDashoffset,
    Property::Cx,
    Property::Cy,
    Property::X,
    Property::Y,
    Property::Rx,
    Property::Ry,
];

impl<D: DataSource> Host<D> {
    /// A path's `d` while a transition moves it (LLP 1055.000 D15); `None`
    /// paints the attribute.
    pub fn presented_path(&self, id: ViewId) -> Option<exact_motion::PathValue> {
        let key = self.runner.kernel().node(id)?.key;
        self.engine.presented_path(motion_node(key))
    }

    /// A `filter` while a transition moves it (LLP 1003.002 D8); `None`
    /// paints the row.
    pub fn presented_filter(&self, id: ViewId) -> Option<exact_motion::FilterValue> {
        let key = self.runner.kernel().node(id)?.key;
        self.engine.presented_filter(motion_node(key))
    }

    /// A box's `clip-path` while a transition or `@keyframes` move it (LLP
    /// 1003.003 D4, D7); `None` paints the row.
    pub fn presented_clip(&self, id: ViewId) -> Option<exact_kernel::clip::ClipPath> {
        let key = self.runner.kernel().node(id)?.key;
        let clip = self.engine.presented_clip(motion_node(key))?;
        exact_kernel::clip::ClipPath::from_motion(&clip)
    }

    /// A node's `transform` while a transition or `@keyframes` move it
    /// (LLP 1055.000 D5); `None` paints the row.
    pub fn presented_transform(&self, id: ViewId) -> Option<exact_motion::TransformValue> {
        let key = self.runner.kernel().node(id)?.key;
        self.engine.presented_transform(motion_node(key))
    }

    /// A box's presented CSS `transform` matrix: the motion engine's while a
    /// transition or `@keyframes` move it, else the committed style row.
    pub(crate) fn presented_box_transform(
        &self,
        node: &exact_kernel::NodeRef<'_>,
    ) -> Option<exact_kernel::svg::transform::BoxTransform> {
        if node.node_type.is_svg_element() {
            return None;
        }
        if let Some(t) = self.engine.presented_transform(motion_node(node.key)) {
            if t.is_none() {
                return None;
            }
            return Some(exact_kernel::svg::transform::BoxTransform {
                matrix: t.matrix_f64(),
                singular: t.is_singular(),
            });
        }
        crate::paint::Presented::box_transform(node.node_type, node.style)
    }

    /// An SVG element's presented 2D `transform` matrix while a transition or
    /// `@keyframes` move it (`[0.0; 6]` when singular); `None` paints the row.
    pub(crate) fn presented_svg_transform(
        &self,
        node: &exact_kernel::NodeRef<'_>,
    ) -> Option<[f32; 6]> {
        if !node.node_type.is_svg_element() {
            return None;
        }
        self.engine
            .presented_transform(motion_node(node.key))
            .map(|t| {
                if t.is_singular() {
                    [0.0; 6]
                } else {
                    t.matrix_f32()
                }
            })
    }

    /// Adopt a commit's paint, after its `motion_sync` set the rows.
    pub(super) fn sync_paint(&mut self, receipt: &CommitReceipt) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let retired = self
            .paint
            .sync(self.runner.kernel(), receipt, &mut self.engine);
        self.retire_paint(retired);
    }

    /// Adopt the whole tree's paint at boot.
    pub(super) fn boot_paint(&mut self) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        self.paint.adopt(
            self.runner.kernel(),
            self.keys.keys().copied(),
            &mut self.engine,
        );
    }

    /// Forget the presented SVG geometry a commit retired (a row now a
    /// percentage): the shape paints its row again.
    pub(super) fn retire_svg_geometry(&mut self, retired: &[(u64, Property)]) {
        for &(node, property) in retired {
            let Some(i) = SVG.iter().position(|p| *p == property) else {
                continue;
            };
            let key = node_key(node);
            let Some(view) = self.keys.get(&key).copied() else {
                continue;
            };
            if let Some(entry) = self.presented.get_mut(&view) {
                if entry.svg[i].take().is_some() {
                    self.row_dirty.node(key);
                    self.invalidate_svg_hit();
                }
            }
        }
    }

    fn retire_paint(&mut self, retired: Vec<(u64, Property)>) {
        for (node, property) in retired {
            let views = self.inheritors_of(node, property);
            let own = self.keys.get(&node_key(node)).copied();
            for view in own.into_iter().chain(views) {
                match property {
                    Property::Color => self.paint_color(view, None),
                    p => self.paint_over(view, p, None),
                };
            }
        }
    }

    /// Report the session's appearance: first quietly, then transitioning
    /// `light-dark()` targets under their rows (LLP 1062 D4).
    pub fn set_scheme(&mut self, dark: bool) {
        if let Some(first) = self.begin_scheme(dark) {
            self.finish_scheme(first);
        }
    }

    fn begin_scheme(&mut self, dark: bool) -> Option<bool> {
        self.paint.set_scheme_target(&mut self.engine, dark)
    }

    fn finish_scheme(&mut self, first: bool) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let now = (self.now_ms / 1000.0).max(self.engine.now());
        let retired = self
            .paint
            .resync_scheme(self.runner.kernel(), &mut self.engine, now, first);
        self.flow_damage.repaint();
        self.retire_paint(retired);
        self.invalidate_svg_hit();
        self.present();
    }

    /// The display preferences (LLP 1061 D5), updating the session appearance
    /// to `scheme` after the runner accepts them and before the commit starts
    /// animations or adopts paint targets. When `at_ms` carries a live-clock
    /// timestamp, a committed change or appearance switch advances the host
    /// clock before motion starts so transitions begin at the report's time
    /// rather than an idle earlier frame's.
    pub(crate) fn set_preferences_with_scheme(
        &mut self,
        preferences: exact_runner::Preferences,
        scheme: Option<bool>,
        at_ms: Option<f64>,
    ) -> Option<String> {
        let was = self.runner.viewport().preferences.reduced_motion;
        let answer = self.runner.set_preferences(preferences);
        let first = match (&answer, scheme) {
            (Ok(_), Some(dark)) => self.begin_scheme(dark),
            _ => None,
        };
        if let Some(at_ms) = at_ms.filter(|t| t.is_finite()) {
            if matches!(answer, Ok(Some(_))) || first.is_some() {
                self.now_ms = at_ms.max(self.now_ms);
            }
        }
        debug_assert!(self.now_ms.is_finite() && self.now_ms >= 0.0);
        let error = self.told(answer, "preferences");
        if let Some(first) = first {
            self.finish_scheme(first);
        }
        self.flights_restyled(error.is_none() && was != preferences.reduced_motion);
        error
    }

    /// The platform's colours resolve differently (the device's shell
    /// reported its palette, LLP 1115.001 D4): every paint owner re-targets
    /// under its appearance, as the Apple host's does (LLP 1095 D6).
    /// `first`: the first report, a correction in place without motion.
    pub(crate) fn colors_changed(&mut self, first: bool) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        if let Some(retired) = self.paint.colors_changed(
            self.runner.kernel(),
            &mut self.engine,
            self.now_ms / 1000.0,
            first,
        ) {
            self.retire_paint(retired);
            self.invalidate_svg_hit();
            self.present();
        }
        self.flow_damage.repaint();
    }

    /// Report a view's own appearance, following the same first-report
    /// correction and later transitions as the session's.
    pub fn set_view_scheme(&mut self, view: ViewId, dark: bool) {
        let _roles = self.runner.bind_roles(); // Its own (LLP 1121 stage 5).
        let Some(key) = self.runner.kernel().node(view).map(|n| n.key) else {
            return;
        };
        if let Some(retired) = self.paint.set_view_scheme(
            self.runner.kernel(),
            &mut self.engine,
            key,
            dark,
            self.now_ms / 1000.0,
        ) {
            self.flow_damage.repaint();
            self.retire_paint(retired);
            self.invalidate_svg_hit();
            self.present();
        }
    }

    /// One paint presentation, over its row while it differs from the target.
    pub(super) fn present_paint(&mut self, p: Presentation) -> bool {
        let settled = self.engine.target(p.node, p.property) == Some(p.value);
        let value = (!settled).then_some(p.value);
        let mut views: Vec<ViewId> = self
            .keys
            .get(&node_key(p.node))
            .copied()
            .into_iter()
            .collect();
        let mut changed = false;
        if p.property != Property::Color {
            views.extend(self.inheritors_of(p.node, p.property));
            for view in views {
                // A settled `currentcolor` side paints the presented `color`.
                let follows = value.is_none()
                    && self.runner.kernel().node(view).is_some_and(|n| {
                        self.runner
                            .kernel()
                            .current_color_sides(n.key)
                            .contains(&p.property)
                    });
                let value = match follows {
                    true => self.presented(view).colors.value(Property::Color),
                    false => value,
                };
                changed |= self.paint_over(view, p.property, value);
            }
            return changed;
        }
        views.extend(self.inheritors_of(p.node, Property::Color));
        for view in views {
            changed |= self.paint_color(view, value);
        }
        changed
    }

    /// `color` on `view`, and on its `currentcolor` border sides; a side
    /// that has its own colour and no motion of its own shows its row.
    fn paint_color(&mut self, view: ViewId, value: Option<Value>) -> bool {
        let mut changed = self.paint_over(view, Property::Color, value);
        let kernel = self.runner.kernel();
        let Some(key) = kernel.node(view).map(|n| n.key) else {
            return changed;
        };
        let current = kernel.current_color_sides(key);
        for side in [
            Property::BorderTopColor,
            Property::BorderRightColor,
            Property::BorderBottomColor,
            Property::BorderLeftColor,
        ] {
            // A side moving under its own row shows its own value.
            if self.engine.is_active(motion_node(key), side) {
                continue;
            }
            if current.contains(&side) {
                changed |= self.paint_over(view, side, value);
            } else if !self.paint.owns(motion_node(key), side) {
                changed |= self.paint_over(view, side, None);
            }
        }
        changed
    }

    fn paint_over(&mut self, view: ViewId, property: Property, value: Option<Value>) -> bool {
        if self.kept_presented(view).colors.value(property) == value {
            return false;
        }
        if let Some(n) = self.runner.kernel().node(view) {
            self.row_dirty.node(n.key);
        }
        let base = self.unpresented(view);
        let entry = self.presented.entry(view).or_insert(base);
        entry.colors.set(property, value);
        self.invalidate_svg_hit();
        true
    }

    /// The views below `node` whose `color` is `node`'s: no own row on the
    /// way, no platform start that stops it (a field's), and no paint
    /// motion of their own.
    fn inheritors_of(&self, node: u64, property: Property) -> Vec<ViewId> {
        let row = match property {
            Property::Color => StyleId::TextColor,
            _ => return Vec::new(),
        };
        let kernel = self.runner.kernel();
        let Some(source) = kernel.node_by_key(node_key(node)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut stack = source.children();
        while let Some(id) = stack.pop() {
            let Some(child) = kernel.node(id) else {
                continue;
            };
            if child.style.mask.has(row)
                || child.starts(row)
                || self.paint.owns(motion_node(child.key), property)
            {
                continue;
            }
            out.push(id);
            stack.extend(child.children());
        }
        out
    }
    /// The scrollers scroll and view timelines read now stand at these
    /// offsets (`(node, x, y)`, LLP 1057.003 D5): their consumers, presented
    /// now; whether anything changed.
    pub(crate) fn scroll_timelines(&mut self, offsets: &[(u64, f64, f64)]) -> bool {
        for &(node, x, y) in offsets {
            self.engine.set_scroll_offset(node, x, y);
        }
        self.present()
    }

    pub(super) fn seek_for_restate(&mut self) {
        let at = (self.now_ms / 1000.0).max(self.engine.now());
        if at > self.engine.now() {
            let seek = self.engine.advance(at);
            debug_assert!(seek.is_ok(), "the clock never runs backwards here");
            self.restated_motion = true;
        }
    }

    /// Drain viewport-relative `Translate` and `PressTranslate` rows restated outside a commit.
    pub(super) fn restate_translation(&mut self) {
        let restated = self.runner.kernel_mut().take_restated();
        if restated.is_empty() {
            return;
        }
        let sync = self.runner.kernel().motion_sync_restated(&restated);
        if !sync.changes.is_empty() {
            self.seek_for_restate();
            let first_frame = self.before_first_present();
            let applied = sync.apply_restated(&mut self.engine, first_frame);
            debug_assert!(applied.is_ok(), "kernel rows are always valid engine input");
            if self.lowering {
                for change in &sync.changes {
                    if self.lowered.contains_key(&change.node) {
                        self.lowered_epoch += 1;
                        self.lowered_changed.insert(change.node, self.lowered_epoch);
                    }
                }
            }
            self.restated_motion = true;
        }
        let mut press_restated = false;
        for (key, rows) in restated {
            self.row_dirty.node(key);
            press_restated |= rows.has(StyleId::PressTranslate);
        }
        if press_restated {
            self.presented_generation = self.presented_generation.wrapping_add(1);
        }
    }

    /// Every presentation value the engine changed, kept by node.
    pub(super) fn present(&mut self) -> bool {
        debug_assert!(
            self.runner.kernel().restated_is_empty(),
            "viewport translate restates must be drained before present"
        );
        self.restated_motion = false;
        // Holds and commits both reconcile reader tracks before publishing.
        let epoch = self.lowered_epoch;
        // A transition or engine-sampled ancestor animation that kept held
        // nodes from a reader layer has ended: before the frame, so that it
        // presents the nodes that move.
        if (self.awaited.iter()).any(|&(node, p)| !self.awaited_active(node, p)) {
            self.relower(std::iter::empty());
        }
        if self.play_transitions() {
            self.relower(std::iter::empty());
        }
        let mut presented_changed = false;
        for p in self.engine.frame() {
            if self.present_flight(&p) {
                presented_changed = true;
                continue;
            }
            let key = node_key(p.node);
            let Some(view) = self.keys.get(&key).copied() else {
                continue;
            };
            if p.property == Property::Visibility {
                let next = self.engine.presented_visibility(p.node).map(|x| {
                    exact_kernel::motion::visibility_from_value(exact_motion::Value::scalar(x))
                });
                let was = self.presented.get(&view).and_then(|e| e.visibility);
                if next != was {
                    if let Some(vis) = next {
                        let base = self.unpresented(view);
                        self.presented.entry(view).or_insert(base).visibility = Some(vis);
                    } else if let Some(entry) = self.presented.get_mut(&view) {
                        entry.visibility = None;
                    }
                    self.row_dirty.inherited(key);
                    self.flow_damage.repaint();
                    self.visibility_generation = self.visibility_generation.wrapping_add(1);
                    presented_changed = true;
                }
                continue;
            }
            if p.property == Property::Height || self.presents_nothing(view, &p) {
                continue;
            }
            // A path's `d`, a `filter`, a box's `clip-path`, and a `transform`
            // are read from the engine where they are painted.
            if p.property.is_list() {
                presented_changed = true;
                self.row_dirty.moving(key);
                if p.property == Property::Transform {
                    let has_tf = self.engine.presented_transform(p.node).is_some();
                    let entry_tf = self.presented.get(&view).is_some_and(|entry| {
                        entry.scale != (1., 1.)
                            || entry.translate != (0., 0.)
                            || entry.translate_percent != (0., 0.)
                            || entry.rotate != 0.
                    });
                    if has_tf || entry_tf {
                        self.transformed_presented.insert(view);
                    } else {
                        self.transformed_presented.remove(&view);
                    }
                }
                continue;
            }
            if Property::PAINT.contains(&p.property) {
                presented_changed |= self.present_paint(p);
                continue;
            }
            self.row_dirty.node(key);
            let base = self.unpresented(view);
            let entry = self.presented.entry(view).or_insert(base);
            if let Some(i) = svg_slot(p.property) {
                // A shape's first sample is its committed geometry, which the
                // paint without one already shows; a repeat changes nothing.
                let value = p.value.x as f32;
                let changed = entry.svg[i] != Some(value);
                presented_changed |= entry.svg[i].is_some_and(|was| was != value);
                entry.svg[i] = Some(value);
                if changed {
                    self.invalidate_svg_hit();
                }
                continue;
            }
            presented_changed = true;
            match p.property {
                Property::Translate => {
                    entry.translate = (p.value.x as f32, p.value.y as f32);
                    entry.translate_percent = (p.value.z as f32, p.value.w as f32);
                }
                Property::Layout => {
                    entry.layout = layout_presented(&self.engine, p.node, p.value).map(|v| v as f32)
                }
                Property::Scale => {
                    entry.scale = (p.value.x as f32, p.value.y as f32);
                }
                Property::Rotate => {
                    entry.rotate = p.value.x as f32;
                    entry.rotate_axis = exact_kernel::style::space::RotateAxis(
                        exact_motion::rotation::axis(p.value).map(|v| v as f32),
                    );
                }
                Property::Opacity => entry.opacity = p.value.x as f32,
                _ => unreachable!("height is projected through layout; paint and SVG are above"),
            }
            if matches!(
                p.property,
                Property::Translate | Property::Scale | Property::Rotate
            ) {
                let has_tf = self.engine.presented_transform(p.node).is_some();
                if entry.scale == (1., 1.)
                    && entry.translate == (0., 0.)
                    && entry.translate_percent == (0., 0.)
                    && entry.rotate == 0.
                    && !has_tf
                {
                    self.transformed_presented.remove(&view);
                } else {
                    self.transformed_presented.insert(view);
                }
            }
        }
        let landed = self.land_flights();
        if presented_changed || landed {
            self.presented_generation = self.presented_generation.wrapping_add(1);
        }
        presented_changed || landed || self.lowered_epoch != epoch
    }

    /// A step sampler can restate its value on unrelated timer turns. Such a
    /// sample changes neither the kept row nor the next painted frame.
    fn presents_nothing(&self, view: ViewId, p: &exact_motion::Presentation) -> bool {
        let s = self.kept_presented(view);
        let v = p.value;
        match p.property {
            Property::Translate => {
                s.translate == (v.x as f32, v.y as f32)
                    && s.translate_percent == (v.z as f32, v.w as f32)
            }
            Property::Scale => s.scale == (v.x as f32, v.y as f32),
            Property::Rotate => {
                s.rotate == v.x as f32
                    && s.rotate_axis.0 == exact_motion::rotation::axis(v).map(|v| v as f32)
            }
            Property::Opacity => s.opacity == v.x as f32,
            Property::Layout => {
                s.layout == layout_presented(&self.engine, p.node, v).map(|v| v as f32)
            }
            p => svg_slot(p).is_some_and(|i| s.svg[i] == Some(v.x as f32)),
        }
    }
}

/// An SVG geometry property's index in `Presented::svg`.
fn svg_slot(p: Property) -> Option<usize> {
    // @ref LLP 1055.000 D15 — geometry, in `Presented::svg`'s order.
    Some(match p {
        Property::R => 0,
        Property::StrokeDashoffset => 1,
        Property::Cx => 2,
        Property::Cy => 3,
        Property::X => 4,
        Property::Y => 5,
        Property::Rx => 6,
        Property::Ry => 7,
        _ => return None,
    })
}
