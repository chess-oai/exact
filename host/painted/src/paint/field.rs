//! A text field's own paint: its container (LLP 1104 D7), then its value or
//! placeholder, its selection and its caret (`caret.rs`).
//!
//! Where the shell hosts the platform's own field (LLP 1115.001 D8:
//! Android's `EditText`; [`crate::fields`]) the text, the placeholder, the
//! caret and the selection are that field's, and nothing of them is painted
//! here: the walk paints the container and its focus ring, names the field
//! to the backend in its content box, where it stacks in tree order under
//! the clips around it, and keeps where that box is in the field's own
//! (`Painter::field_content`), which the shell's field is placed by.
use super::*;
use crate::text::decorations::FieldDecorations;
use crate::text::field::{line_left, Cursor, Geometry};
use crate::text::{Paragraph, Spec, TextEngine};
use std::borrow::Cow;

#[derive(Clone)]
pub(crate) struct Composition {
    pub(crate) key: exact_kernel::NodeKey,
    pub(crate) value: String,
    pub(crate) range: exact_runner::FieldSelection,
    pub(crate) cursor: bool,
    pub(crate) unconverted: Vec<(u32, u32)>,
}

#[derive(Clone)]
pub(crate) struct PaintedField {
    pub(crate) geometry: Rc<Geometry>,
    paragraph: Rc<Paragraph>,
    stamp: Option<exact_kernel::text::ParagraphStamp>,
    geometry_x: (f32, f32),
    pub(crate) value: String,
    spec: Spec,
    content: Rect4,
    text_clip: Rect4,
    multiline: bool,
    masked: bool,
    origin: (f32, f32),
    pub(crate) scroll: (f32, f32),
    right_caret_inset: f32,
    pub(crate) scroll_max: (f32, f32),
    pub(super) transform: Transform,
    decorations: Option<Rc<FieldDecorations>>,
    #[cfg(windows)]
    pub(crate) windows_hosted: bool,
}

/// The kernel measures an editable value with its whitespace preserved.
fn field_style(node: &NodeRef<'_>) -> StyleProps {
    let mut style = node.computed_style(StyleMask::INHERITED);
    if !style.white_space.model().preserves() {
        style.white_space = exact_kernel::WhiteSpace::PreWrap;
    }
    style
}

fn field_decorations(
    node: &NodeRef<'_>,
    value: &str,
    previous: Option<&Rc<FieldDecorations>>,
) -> Option<Rc<FieldDecorations>> {
    if value.is_empty() || node.props.str(PropId::SemanticTag) != Some("textarea") {
        return None;
    }
    FieldDecorations::cached(
        node.props.get(PropId::Decorations)?,
        node.props.get(PropId::DecorationStyles)?,
        previous,
    )
}

impl PaintedField {
    pub(crate) fn editor_size(kernel: &exact_kernel::Kernel, node: &NodeRef<'_>) -> (f32, f32) {
        node.field_content_rect()
            .map(|r| (r.width, r.height))
            .unwrap_or_else(|| {
                let (_, _, w, h) = exact_kernel::svg::scene::content_box(kernel, node);
                (w, h)
            })
    }

    fn single_line_scroll_max(
        spec: &Spec,
        paragraph: &Paragraph,
        geometry: &Geometry,
        value: &str,
        content: (f32, f32),
    ) -> ((f32, f32), f32) {
        if spec.direction == exact_kernel::Direction::Rtl {
            let left_at = |width| line_left(spec.align, spec.direction, content.0, width);
            let x = if value.is_empty() {
                left_at(spec.text_indent)
            } else {
                left_at(paragraph.width)
            };
            // RTL trailing spaces can lie left of the paragraph's origin.
            let (left, right) = geometry.horizontal_bounds();
            let inset = (x + right + 1. - content.0).max(0.);
            (
                (
                    (inset - x - left).max(0.),
                    (paragraph.height - content.1).max(0.),
                ),
                inset,
            )
        } else {
            (
                (
                    (paragraph.width + 1. - content.0).max(0.),
                    (paragraph.height - content.1).max(0.),
                ),
                0.,
            )
        }
    }

    /// The field's scroll range and whether horizontal offsets measure from the
    /// right edge (an RTL single-line input), usable before the next paint,
    /// including from a resize handler or after an uncontrolled edit.
    pub(crate) fn field_scroll_size(
        previous: Option<&Self>,
        text: &mut TextEngine,
        kernel: &exact_kernel::Kernel,
        node: &NodeRef<'_>,
        active_value: Option<&str>,
    ) -> ((f32, f32), bool) {
        let multiline = node.props.str(PropId::SemanticTag) == Some("textarea");
        let masked = !multiline && node.props.str(PropId::Type) == Some("password");
        let content = Self::editor_size(kernel, node);
        let value = active_value
            .map(Cow::Borrowed)
            .unwrap_or_else(|| exact_kernel::control::bound_field_value(node.props));
        let value = value.as_ref();
        let stamp = node.paragraph_stamp();
        let prior = previous
            .filter(|f| f.multiline == multiline)
            .map(|field| field.paragraph.as_ref());
        let prior_decorations = previous.and_then(|field| field.decorations.as_ref());
        let previous = previous.filter(|f| {
            f.multiline == multiline
                && f.masked == masked
                && f.value == value
                && f.stamp
                    .as_ref()
                    .zip(stamp.as_ref())
                    .is_some_and(|(a, b)| a.same_metrics(b))
        });
        if let Some(field) = previous.filter(|f| (f.content.2, f.content.3) == content) {
            return (field.scroll_max, field.scrolls_from_right());
        }
        if multiline {
            if let Some(field) =
                previous.filter(|f| f.content.2 == content.0 || !f.spec.white_space.model().wraps())
            {
                return (
                    field.paragraph.textarea_scroll_max(&field.value, content),
                    false,
                );
            }
            let shown = if value.is_empty() {
                node.props.str(PropId::Placeholder).unwrap_or("")
            } else {
                value
            };
            let spec;
            let spec = match previous {
                Some(field) => &field.spec,
                None => {
                    let base = text_spec(&field_style(node), shown);
                    spec = match field_decorations(node, value, prior_decorations) {
                        Some(decorations) => decorations.project(base, shown).spec,
                        None => base,
                    };
                    &spec
                }
            };
            return (
                text.edited_field(spec, Some(content.0), prior)
                    .textarea_scroll_max(value, content),
                false,
            );
        }
        if let Some(field) = previous {
            let (scroll_max, _) = Self::single_line_scroll_max(
                &field.spec,
                &field.paragraph,
                &field.geometry,
                value,
                content,
            );
            return (scroll_max, field.scrolls_from_right());
        }
        let native = node.style.appearance != exact_kernel::Appearance::None;
        let labelled = native
            && !look::neutral()
            && value.is_empty()
            && super::material::label(node).is_some();
        let masked_text;
        let shown = if labelled {
            ""
        } else if value.is_empty() {
            node.props.str(PropId::Placeholder).unwrap_or("")
        } else if masked {
            masked_text = "\u{2022}".repeat(value.chars().count());
            &masked_text
        } else {
            value
        };
        let computed = field_style(node);
        let spec = text_spec(&computed, shown);
        let from_right = spec.direction == exact_kernel::Direction::Rtl;
        let paragraph = text.edited_field(&spec, None, None);
        if !from_right {
            return (
                (
                    (paragraph.width + 1. - content.0).max(0.),
                    (paragraph.height - content.1).max(0.),
                ),
                false,
            );
        }
        let geometry = Geometry::new(&paragraph, value, masked, 0., 0., None);
        let (scroll_max, _) =
            Self::single_line_scroll_max(&spec, &paragraph, &geometry, value, content);
        (scroll_max, true)
    }

    #[cfg(windows)]
    pub(crate) fn windows_single_line_hosted(
        previous: Option<&Self>,
        text: &TextEngine,
        node: &NodeRef<'_>,
        windows_ink: bool,
    ) -> bool {
        if !exact_ink::device::d3d11::fields::enabled()
            || node.props.str(PropId::SemanticTag) == Some("textarea")
        {
            return false;
        }
        if exact_ink::device::d3d11::fields::identity(node.id) == Some(node.key.generation) {
            return true;
        }
        if let Some(field) = previous {
            return field.windows_hosted;
        }
        if !windows_ink {
            return false;
        }
        let computed = field_style(node);
        node.props.str(PropId::Markup) != Some("markdown")
            && node.props.get(PropId::Decorations).is_none()
            && exact_kernel::control::is_plain_text_input_type(node.props)
            && text.default_family(computed.font_family)
            && computed.font_weight == 400
            && computed.font_style == exact_kernel::FontStyle::Normal
            && node.props.bool(PropId::Disabled) != Some(true)
    }

    pub(crate) fn decoration_state(&self) -> Option<serde_json::Value> {
        self.decorations
            .as_ref()
            .map(|decorations| decorations.state(&self.value))
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "The paragraph supplies geometry; the other arguments initialize retained field state."
    )]
    fn new(
        paragraph: Rc<Paragraph>,
        value: &str,
        spec: Spec,
        content: Rect4,
        text_clip: Rect4,
        multiline: bool,
        masked: bool,
        transform: Transform,
        decorations: Option<Rc<FieldDecorations>>,
        previous: Option<&PaintedField>,
    ) -> Self {
        if let Some(previous) = previous.filter(|_| multiline) {
            paragraph.reuse_field_ink(&previous.paragraph);
        }
        let left = |width| line_left(spec.align, spec.direction, content.2, width);
        let empty_x = left(0.);
        let first_x = left(spec.text_indent)
            + if spec.direction == exact_kernel::Direction::Rtl {
                0.
            } else {
                spec.text_indent
            };
        let origin = (
            content.0
                + if multiline {
                    0.
                } else if value.is_empty() {
                    first_x
                } else {
                    left(paragraph.width)
                },
            content.1
                + if multiline {
                    0.
                } else {
                    (content.3 - paragraph.height) / 2.
                },
        );
        let geometry_x = if multiline {
            (empty_x, first_x)
        } else {
            (0., 0.)
        };
        let geometry = previous
            .filter(|prev| {
                Rc::ptr_eq(&prev.paragraph, &paragraph)
                    && prev.masked == masked
                    && prev.geometry_x.0.to_bits() == geometry_x.0.to_bits()
                    && prev.geometry_x.1.to_bits() == geometry_x.1.to_bits()
                    && prev.value == value
            })
            .map(|prev| prev.geometry.clone())
            .unwrap_or_else(|| {
                Rc::new(Geometry::new(
                    &paragraph,
                    value,
                    masked,
                    geometry_x.0,
                    geometry_x.1,
                    previous
                        .filter(|old| {
                            multiline && old.multiline && !old.masked && !old.value.is_empty()
                        })
                        .map(|old| (old.paragraph.as_ref(), old.geometry.as_ref())),
                ))
            });
        let (scroll_max, right_caret_inset) = if multiline {
            (
                paragraph.textarea_scroll_max(value, (content.2, content.3)),
                0.,
            )
        } else {
            Self::single_line_scroll_max(
                &spec,
                &paragraph,
                &geometry,
                value,
                (content.2, content.3),
            )
        };
        Self {
            geometry,
            stamp: previous.and_then(|field| field.stamp.clone()),
            paragraph,
            geometry_x,
            value: value.to_owned(),
            spec,
            content,
            text_clip,
            multiline,
            masked,
            origin,
            scroll: (0., 0.),
            right_caret_inset,
            scroll_max,
            transform,
            decorations,
            #[cfg(windows)]
            windows_hosted: false,
        }
    }

    pub(crate) fn for_value(&self, text: &mut TextEngine, value: &str) -> Self {
        let mut spec = self.spec.clone();
        let mut run = spec.strut.clone();
        run.text = if self.masked {
            "•".repeat(value.chars().count())
        } else {
            value.to_owned()
        };
        spec.runs = vec![run];
        if let Some(decorations) = &self.decorations {
            spec = decorations.project(spec, value).spec;
        }
        let paragraph = text.edited_field(
            &spec,
            self.multiline.then_some(self.content.2),
            self.multiline.then_some(self.paragraph.as_ref()),
        );
        let mut field = Self::new(
            paragraph,
            value,
            spec,
            self.content,
            self.text_clip,
            self.multiline,
            self.masked,
            self.transform,
            self.decorations.clone(),
            Some(self),
        );
        field.set_scroll(self.scroll);
        field
    }

    fn set_scroll(&mut self, scroll: (f32, f32)) {
        self.scroll = (
            scroll.0.clamp(0., self.scroll_max.0),
            scroll.1.clamp(0., self.scroll_max.1),
        );
    }

    pub(crate) fn scrolls_from_right(&self) -> bool {
        !self.multiline && self.spec.direction == exact_kernel::Direction::Rtl
    }

    fn scroll_translation(&self, scroll: (f32, f32)) -> (f32, f32) {
        let x = if self.scrolls_from_right() {
            scroll.0 - self.right_caret_inset
        } else {
            -scroll.0
        };
        (x, -scroll.1)
    }

    fn text_origin(&self, scroll: (f32, f32)) -> (f32, f32) {
        let translation = self.scroll_translation(scroll);
        (self.origin.0 + translation.0, self.origin.1 + translation.1)
    }

    pub(crate) fn text_placement(&self) -> (Transform, Rect4) {
        let (x, y) = self.text_origin(self.scroll);
        (
            self.transform.pre_translate(x, y),
            (
                self.text_clip.0 - x,
                self.text_clip.1 - y,
                self.text_clip.2,
                self.text_clip.3,
            ),
        )
    }

    pub(crate) fn aligned_line_y(&self, offset: u32, top: bool) -> f32 {
        let (_, y, _, height) = self.geometry.caret(Cursor {
            offset,
            upstream: false,
        });
        let y = self.origin.1 - self.content.1 + y;
        (if top { y } else { y + height - self.content.3 }).clamp(0., self.scroll_max.1)
    }

    pub(crate) fn reveal_cursor(&self, cursor: Cursor) -> (f32, f32) {
        let (x, y, width, height) = self.place(self.geometry.caret(cursor));
        let (cx, cy, cw, ch) = self.content;
        let (vx, vy, vw, vh) = self.text_clip;
        // A textarea draws into its padding. Scroll a clipped caret back into
        // the content box, leaving each axis alone while its caret is visible.
        let delta = |start, end, visible_start, visible_end, content_start, content_end| {
            if start < visible_start {
                start - content_start
            } else if end > visible_end {
                end - content_end
            } else {
                0.
            }
        };
        let dx = delta(x, x + width, vx, vx + vw, cx, cx + cw);
        let dy = delta(y, y + height, vy, vy + vh, cy, cy + ch);
        let dx = if self.scrolls_from_right() { -dx } else { dx };
        (
            (self.scroll.0 + dx).clamp(0., self.scroll_max.0),
            (self.scroll.1 + dy).clamp(0., self.scroll_max.1),
        )
    }

    pub(crate) fn hit(&self, x: f32, y: f32) -> Option<Cursor> {
        let (x, y) = self.selection_point((x, y), None)?;
        Some(self.geometry.hit(x, y))
    }

    /// An autoscroll step selects at the visible edge using the new scroll
    /// offset, even while the previous picture is still on screen.
    pub(crate) fn selection_point(
        &self,
        point: (f32, f32),
        autoscroll: Option<(f32, f32)>,
    ) -> Option<(f32, f32)> {
        let mut point = tiny_skia::Point::from_xy(point.0, point.1);
        space::inverse_affine(self.transform)?.map_point(&mut point);
        if autoscroll.is_some() {
            let (x, y, w, h) = self.content;
            point.x = point.x.clamp(x, x + w);
            point.y = point.y.clamp(y, y + h);
        }
        let origin = self.text_origin(autoscroll.unwrap_or(self.scroll));
        Some((point.x - origin.0, point.y - origin.1))
    }

    pub(super) fn caret_rect(&self, cursor: Cursor) -> Rect4 {
        super::intersect(self.place(self.geometry.caret(cursor)), self.text_clip)
    }

    pub(crate) fn caret_frame(&self, cursor: Cursor) -> Rect4 {
        super::bbox(self.transform, self.caret_rect(cursor))
    }

    /// `rangeFrame` (LLP 1114.007): the UTF-16 range `start..end` of the
    /// value last painted, each of its boxes through the transform it was
    /// painted with, then bounded as `Range.getBoundingClientRect()` bounds
    /// them: the empty ones skipped unless all are, then the first; never
    /// clipped, as the field's scroll leaves it. Masked (`password`) and
    /// Windows RichEdit-hosted single-line fields answer `None`.
    pub(crate) fn range_frame(&self, start: u32, end: u32) -> Option<Rect4> {
        if self.masked {
            return None;
        }
        #[cfg(windows)]
        if self.windows_hosted {
            return None;
        }
        let rects = self.geometry.range(start, end)?;
        let shown = |r| super::bbox(self.transform, self.place(r));
        let bound = rects
            .iter()
            .map(|r| shown(*r))
            .filter(|r| r.2 > 0. && r.3 > 0.)
            .reduce(|a, b| {
                let (x, y) = (a.0.min(b.0), a.1.min(b.1));
                let (r, d) = ((a.0 + a.2).max(b.0 + b.2), (a.1 + a.3).max(b.1 + b.3));
                (x, y, r - x, d - y)
            });
        bound.or_else(|| rects.first().map(|r| shown(*r)))
    }

    pub(super) fn place(&self, r: Rect4) -> Rect4 {
        let origin = self.text_origin(self.scroll);
        (r.0 + origin.0, r.1 + origin.1, r.2, r.3)
    }
}

impl PaintedBox {
    /// A singular transform can leave a nonempty axis-aligned bound.
    pub(crate) fn has_area(&self) -> bool {
        let area = |r: Rect4| r.2 > 0.0 && r.3 > 0.0;
        area(self.rect)
            && self
                .affine
                .is_none_or(|(ts, rect)| area(rect) && space::inverse_affine(ts).is_some())
            && self
                .projective
                .as_deref()
                .is_none_or(|&(_, rect, ..)| area(rect))
    }

    /// Drawn without a perspective (`space.rs`), a rotation or a skew, so
    /// its box, and any clip round it, is square to the screen.
    pub(crate) fn flat(&self) -> bool {
        self.projective.is_none()
            && self
                .affine
                .is_none_or(|(ts, _)| ts.kx == 0.0 && ts.ky == 0.0)
    }

    /// Drawn without a perspective, rotation, skew, or scale (pure translation).
    pub(crate) fn unscaled_flat(&self) -> bool {
        self.projective.is_none()
            && self.affine.is_none_or(|(ts, _)| {
                ts.kx == 0.0
                    && ts.ky == 0.0
                    && (ts.sx - 1.0).abs() < 1e-4
                    && (ts.sy - 1.0).abs() < 1e-4
            })
    }

    /// A viewport point in the island where the field was painted. Its
    /// affine transform is inverted by `PaintedField::hit` afterwards.
    pub(crate) fn field_point(&self, x: f32, y: f32) -> (f32, f32) {
        self.projective
            .as_deref()
            .map_or((x, y), |&(inv, ..)| crate::placement::map(&inv, x, y))
    }
}

impl Painter {
    /// `node`'s laid-out editing (content) box in document coordinates before
    /// scroll offsets or pixel-grid snapping.
    pub(super) fn field_layout_rect(
        &self,
        node: &NodeRef<'_>,
        paint: &BoxPaint,
    ) -> exact_kernel::Frame {
        let (x, y, width, height) = match node.field_content_rect() {
            Some(c) => (c.x, c.y, c.width, c.height),
            None => {
                let (w, p) = (paint.widths, paint.padding);
                (
                    w[3] + p[3],
                    w[0] + p[0],
                    paint.content_width(node.frame.width),
                    (node.frame.height - w[0] - w[2] - p[0] - p[2]).max(0.0),
                )
            }
        };
        debug_assert!(width >= 0.0 && height >= 0.0);
        exact_kernel::Frame {
            x: node.frame.x + x,
            y: node.frame.y + y,
            width,
            height,
        }
    }

    /// `node`'s editing (content) box in the same local plane as its border box,
    /// with position-independent [`grid::snapped_extent`] dimensions so hosted
    /// text-field measurement and placement share one physical width.
    pub(super) fn field_content_rect(
        &self,
        node: &NodeRef<'_>,
        paint: &BoxPaint,
        offset: PaintOffset,
    ) -> Rect4 {
        let frame = self.field_layout_rect(node, paint);
        let size_scale =
            (crate::fields::hosts(node) && self.backend.name() != "tape").then_some(self.scale);
        grid::field_rect_on_grid(frame, offset, self.grid(), size_scale)
    }

    /// Unsnapped horizontal editing and ancestor-clip bounds for `node` in
    /// viewport points, measured on the same geometry as its clipping ancestors.
    pub(super) fn field_editing_fit(
        &self,
        walk: &Walk<'_, '_>,
        node: &NodeRef<'_>,
        paint: &BoxPaint,
        offset: PaintOffset,
        ts: Transform,
    ) -> grid::EditingFitX {
        let frame = self.field_layout_rect(node, paint);
        let ts = if walk.in_drag_transform {
            walk.hit_space.map_or(ts, |(hit_ts, _)| hit_ts)
        } else {
            ts
        };
        grid::EditingFitX::from_layout(node.frame, frame, offset, ts, walk.field_clip)
    }

    /// Advance `walk.field_clip` for `node`'s horizontal overflow clip.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn child_field_clip(
        &self,
        walk: &Walk<'_, '_>,
        node: &NodeRef<'_>,
        widths: [f32; 4],
        shown: &Presented,
        ox: Overflow,
        offset: PaintOffset,
        ts: Transform,
    ) -> grid::FieldClip {
        if ox == Overflow::Visible {
            return walk.field_clip;
        }
        let ts = if walk.in_drag_transform {
            walk.hit_space.map_or(ts, |(hit_ts, _)| hit_ts)
        } else {
            ts
        };
        let raw = shown.port_reached(shown.reached(shown.surface((
            node.frame.x,
            node.frame.y,
            node.frame.width,
            node.frame.height,
        ))));
        let port = exact_kernel::Frame {
            x: raw.0 + widths[3],
            y: raw.1 + widths[0],
            width: (raw.2 - widths[3] - widths[1]).max(0.0),
            height: (raw.3 - widths[0] - widths[2]).max(0.0),
        };
        grid::clip_layout_x(walk.field_clip, port, offset, ts)
    }

    /// Paint `node`, a text field, in `rect`: `surface` is its box as
    /// presented, `content` its layout content box, `editing` its pixel-snapped
    /// editing box for hosted placement and reveal, and `outer` its border shape.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn text_input(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &NodeRef<'_>,
        rect: Rect4,
        surface: Rect4,
        content: Rect4,
        editing: Rect4,
        outer: &Shape,
        ts: Transform,
    ) {
        // A tape keeps the field's text itself: the shell's view goes with
        // its node (`tape.rs`).
        let hosted = crate::fields::hosts(node) && self.backend.name() != "tape";
        // A row does not keep a caret, nor a focus ring, which comes and
        // goes with no change of the tree: a hosted field has one too.
        self.row_refuse();
        let native = node.style.appearance != exact_kernel::Appearance::None;
        let disabled = node.props.bool(PropId::Disabled) == Some(true);
        let focused = walk.scene.focus == Some(node.id);
        // The neutral look's field is its box, painted (`neutral::field_sheet`).
        let field_shape = native.then(|| match look::neutral() {
            true => Shape {
                rect: surface,
                ..*outer
            },
            false => self.filled_field(node, surface, focused, false, ts),
        });
        let edge = field_shape.as_ref().unwrap_or(outer);
        // Material's field shows its focus by its indicator, not a ring, and
        // an `appearance: none` one by its caret alone, as Compose's
        // `BasicTextField`, unless the author wrote `:focus-visible outline`.
        let presented_node = (walk.scene.presented)(node.id);
        let ring_choice = control::focus_ring_for(
            walk.scene.kernel,
            node,
            &presented_node,
            Some(walk.scene.presented),
            self.dark,
        );
        let focus_visible = (focused && self.ringless != Some(node.id)) || presented_node.looks[1];
        let ringed = focus_visible
            && !disabled
            && match ring_choice {
                control::FocusRing::Authored(_) => true,
                control::FocusRing::None => false,
                control::FocusRing::Platform { .. } => {
                    !look::material() && (!native || look::neutral())
                }
            };
        // Typed text its bound value has not replaced (LLP 1069.001 D4).
        let composition = self.composition.clone().filter(|c| c.key == node.key);
        let value = composition
            .as_ref()
            .map(|c| c.value.as_str())
            .or_else(|| control::choice(node, walk.scene.chosen.get(&node.id)))
            .map(Cow::Borrowed)
            .unwrap_or_else(|| exact_kernel::control::bound_field_value(node.props));
        let value = value.as_ref();
        // Material's field floats its placeholder as its label (`material.rs`).
        let labelled = native
            && !look::neutral()
            && self.field_label(walk, node, surface, focused, value.is_empty(), ts);
        if hosted {
            let within = [editing.0 - rect.0, editing.1 - rect.1, editing.2, editing.3];
            self.field_content.insert(node.id, within);
            if editing.2 > 0.0 && editing.3 > 0.0 {
                let field = NativeKind::Field;
                self.backend
                    .native(node.id, field, &Shape::rect(editing), ts, "", false);
            }
            if ringed {
                self.paint_focus_ring(node, ring_choice, edge, ts);
            }
            return;
        }
        // Painted fields keep their unsnapped layout width so text wrapping
        // agrees with `scrollMetrics()`.
        let content = if let Some(c) = node.field_content_rect() {
            (rect.0 + c.x, rect.1 + c.y, c.width, c.height)
        } else {
            content
        };
        let placeholder = value.is_empty();
        // A password is masked, one bullet a character, as the web and
        // Apple's secure fields draw it.
        let masked;
        let shown = if labelled && placeholder {
            ""
        } else if placeholder {
            node.props.str(PropId::Placeholder).unwrap_or("")
        } else if node.props.str(PropId::Type) == Some("password") {
            masked = "\u{2022}".repeat(value.chars().count());
            &masked
        } else {
            value
        };
        let computed = field_style(node);
        let spec = text_spec(&computed, shown);
        let multiline = node.props.str(PropId::SemanticTag) == Some("textarea");
        let previous = self.field_text.get(&node.id).map(Rc::as_ref);
        let decorations =
            field_decorations(node, value, previous.and_then(|f| f.decorations.as_ref()));
        let (spec, inks, backgrounds, shadows, field_decos) = match &decorations {
            Some(decorations) => {
                let projected = decorations.project(spec, shown);
                (
                    projected.spec,
                    Some(projected.inks),
                    Some(projected.backgrounds),
                    Some(projected.shadows),
                    Some(projected.decorations),
                )
            }
            None => (spec, None, None, None, None),
        };
        let paragraph = self.text.borrow_mut().paragraph_replacing(
            (node.id, 0),
            &spec,
            multiline.then_some(content.2),
            previous.filter(|_| multiline).map(|f| f.paragraph.as_ref()),
        );
        walk.text.insert(node.key, paragraph.clone());
        let mut oy = content.1
            + if multiline {
                0.0
            } else {
                (content.3 - paragraph.height) / 2.0
            };
        // The field names its inks by role: the placeholder's, and the grey
        // of a disabled one (the neutral look's, LLP 1115.000 D17, and
        // Material's `onSurfaceVariant` and `onSurface` at 38 %).
        // The value's ink: a native field's own colour, moving or pressed,
        // else its start's, the design's FieldText: an inherited colour, or
        // an ancestor's press, never tints it (LLP 1115 D4, LLP 1121 D9). A
        // field of the author's own inherits as text does. The caret takes
        // it too.
        let value_ink = if native {
            super::inline::own_presented_color(walk, node, self.dark)
        } else {
            presented_color(walk, node, self.dark)
        }
        .unwrap_or_else(|| rgba(node.text_color().resolve(self.dark)));
        let mut ink = if placeholder {
            // An authored `::placeholder` colour, its alpha its own (LLP 1104 D3).
            control::authored_placeholder(node.style, self.dark)
                .unwrap_or_else(|| look::role("-exact-placeholder", self.dark))
        } else {
            value_ink
        };
        let authored_ink = if placeholder {
            node.style.mask.has(exact_kernel::StyleId::PlaceholderColor)
        } else {
            node.style.written.has(exact_kernel::StyleId::TextColor)
        };
        if native && disabled && !authored_ink {
            ink = look::role("GrayText", self.dark);
        }
        // A single line is shaped unconstrained, so `text-align` places
        // it here; a textarea's paragraph is laid out at the field's
        // width and aligns its own lines.
        let mut ox = content.0
            + if multiline {
                0.0
            } else {
                line_left(
                    computed.text_align,
                    computed.direction,
                    content.2,
                    paragraph.width,
                )
            };
        let base = RunPaint {
            color: ink,
            source: node.id,
        };
        let palette: Cow<'_, [RunPaint]> = match inks {
            Some(inks) => Cow::Owned(
                inks.iter()
                    .map(|color| RunPaint {
                        color: color.map_or(ink, |color| rgba(color.resolve(self.dark))),
                        source: node.id,
                    })
                    .collect(),
            ),
            None => Cow::Borrowed(std::slice::from_ref(&base)),
        };
        let padding = inset_sides(outer, computed.border_widths());
        let text_clip = if multiline { padding.rect } else { content };
        let mut field = PaintedField::new(
            paragraph.clone(),
            value,
            spec,
            content,
            text_clip,
            multiline,
            node.props.str(PropId::Type) == Some("password"),
            ts,
            decorations,
            previous,
        );
        field.stamp = node.paragraph_stamp();
        field.set_scroll(walk.scene.scroll.get(&node.id).copied().unwrap_or_default());
        let translation = field.scroll_translation(field.scroll);
        ox += translation.0;
        oy += translation.1;
        self.backend.push_clip(&padding, ts);
        let selection = walk.scene.selection.filter(|_| focused);

        let own_shadow = node.computed_row(StyleId::TextShadow, |s| s.text_shadow);
        let has_own_shadow = !shown.is_empty() && own_shadow.shadow().is_some();
        let has_decoration = !shown.is_empty()
            && super::text_decoration::has_propagated_decoration(
                walk.scene.kernel,
                node,
                Some(walk.scene.presented),
            );

        #[cfg(windows)]
        if exact_ink::device::d3d11::fields::enabled()
            && field.decorations.is_none()
            && !has_decoration
            && !has_own_shadow
            && node.props.str(PropId::Markup) != Some("markdown")
            && exact_kernel::control::is_plain_text_input_type(node.props)
            && self.text.borrow().default_family(computed.font_family)
            && computed.font_weight == 400
            && computed.font_style == exact_kernel::FontStyle::Normal
            && value_ink[3] == 255
            && !disabled
            && ts.is_identity()
        {
            let selection =
                selection.unwrap_or_else(|| exact_runner::FieldSelection::at_end(value));
            let native_field = exact_ink::device::d3d11::fields::Field {
                id: node.id,
                generation: node.key.generation,
                rect: [
                    content.0 * self.scale,
                    content.1 * self.scale,
                    content.2 * self.scale,
                    content.3 * self.scale,
                ],
                size: computed.font_size * self.scale,
                color: value_ink,
                selection_colors: look::contrast().map(|p| [p.highlight, p.highlighted_text]),
                value,
                placeholder: node.props.str(PropId::Placeholder).unwrap_or(""),
                selection: [selection.start, selection.end],
                focused,
                multiline,
                readonly: node.props.bool(PropId::Editable) == Some(false),
            };
            self.backend.push_clip(&Shape::rect(content), ts);
            let drawn = self.backend.windows_field(&native_field, self.scale);
            if drawn {
                if placeholder {
                    self.backend.text(
                        &mut self.text.borrow_mut(),
                        &paragraph,
                        &palette,
                        (ox, oy),
                        ts,
                    );
                }
                if focused && self.caret_opacity != 0 {
                    if let Some([x, y, w, h]) = exact_ink::device::d3d11::fields::caret(node.id) {
                        self.backend.fill(
                            &Shape::rect((
                                x / self.scale,
                                y / self.scale,
                                w / self.scale,
                                h / self.scale,
                            )),
                            self.caret_ink(value_ink),
                            ts,
                        );
                    }
                }
            }
            self.backend.pop_clip();
            if drawn {
                self.backend.pop_clip();
                if ringed {
                    self.paint_focus_ring(node, ring_choice, edge, ts);
                }
                field.windows_hosted = true;
                walk.fields.insert(node.id, Rc::new(field));
                return;
            }
        }
        if let Some(backgrounds) = backgrounds {
            let backgrounds: Vec<_> = backgrounds
                .iter()
                .enumerate()
                .map(|(index, color)| {
                    color.map(|color| {
                        color.map_or(palette[index].color, |color| rgba(color.resolve(self.dark)))
                    })
                })
                .collect();
            for (r, color) in paragraph.run_backgrounds(&backgrounds) {
                self.backend
                    .fill(&Shape::rect((ox + r.0, oy + r.1, r.2, r.3)), color, ts);
            }
        }
        // Windows reports the active conversion clause as a selection. Its
        // native editor underlines that clause without a selection background.
        let marks = selection
            .filter(|s| s.start != s.end && (!cfg!(windows) || composition.is_none()))
            .map(|s| {
                let top = padding.rect.1 - oy;
                field.selection_rects(s, top..top + padding.rect.3, self.scale)
            })
            .unwrap_or_default();
        let contrast = (!marks.is_empty()).then(look::contrast).flatten();
        if contrast.is_none() {
            for &rect in &marks {
                self.backend.fill(
                    &Shape::rect(rect),
                    super::caret::HIGHLIGHT[usize::from(self.dark)],
                    ts,
                );
            }
        }
        if !placeholder {
            let painted = material::FieldText::painted(&paragraph, (ox, oy), ts);
            self.row_field_text(node.id, material::Part::Value, painted);
        }
        let default_shadows = (shadows.is_none() && (has_decoration || has_own_shadow))
            .then(|| vec![own_shadow; palette.len()]);
        let field_shadows = shadows.as_deref().or(default_shadows.as_deref());
        if let Some(field_shadows) = field_shadows {
            let _accent = super::accent_scope(node);
            let ink = self.capture_field_ink(
                walk.scene.kernel,
                &paragraph,
                &palette,
                field_shadows,
                field_decos.as_deref().unwrap_or(&[]),
                placeholder,
                walk.reveal,
                Some(walk.scene.presented),
                walk.frame_dark,
            );
            self.paint_text_ink(
                &paragraph,
                &ink,
                (ox, oy),
                ts,
                None,
                Some((text_clip, padding.rect)),
            );
        }
        self.backend.push_clip(&Shape::rect(text_clip), ts);
        if field_shadows.is_none() {
            let mut engine = self.text.borrow_mut();
            self.backend
                .text(&mut engine, &paragraph, &palette, (ox, oy), ts);
        }
        if let Some(contrast) = contrast {
            // Replace the background and its antialiased glyphs together, including
            // where the selection cuts through a decorated or bidirectional run.
            let depth = self.push_selection_clip(&marks, ts);
            if depth > 0 {
                self.backend
                    .fill(&Shape::rect(text_clip), contrast.highlight, ts);
                let selected = vec![
                    RunPaint {
                        color: contrast.highlighted_text,
                        ..base
                    };
                    palette.len()
                ];
                self.backend.text(
                    &mut self.text.borrow_mut(),
                    &paragraph,
                    &selected,
                    (ox, oy),
                    ts,
                );
                for _ in 0..depth {
                    self.backend.pop_clip();
                }
            }
        }
        if let Some(composition) = &composition {
            let line = 1. / self.scale.max(1.);
            let mut underline = |start, end, dotted| {
                if start >= end {
                    return;
                }
                for rect in field.geometry.underlines(start, end, line) {
                    let rect = field.place(rect);
                    if dotted {
                        let visible = super::intersect(rect, text_clip);
                        let step = line * 2.;
                        let mut x = rect.0 + ((visible.0 - rect.0) / step).ceil() * step;
                        while visible.3 > 0. && x < visible.0 + visible.2 {
                            let width = line.min(visible.0 + visible.2 - x);
                            self.backend.fill(
                                &Shape::rect((x, visible.1, width, visible.3)),
                                value_ink,
                                ts,
                            );
                            x += step;
                        }
                    } else {
                        self.backend.fill(&Shape::rect(rect), value_ink, ts);
                    }
                }
            };
            let mut start = composition.range.start;
            for &(a, b) in &composition.unconverted {
                underline(start, a, false);
                underline(a, b, true);
                start = b;
            }
            underline(start, composition.range.end, false);
        }
        self.backend.pop_clip();
        if focused && composition.as_ref().is_none_or(|c| c.cursor) {
            let caret = computed
                .caret_color
                .map_or(value_ink, |c| rgba(c.resolve(self.dark)));
            let at_end = || exact_runner::FieldSelection::at_end(value);
            self.field_caret(
                &field,
                caret,
                selection.unwrap_or_else(at_end),
                walk.scene.caret_upstream,
            );
        }
        self.backend.pop_clip();
        if ringed {
            self.paint_focus_ring(node, ring_choice, edge, ts);
        }
        walk.fields.insert(node.id, Rc::new(field));
    }
}

/// A node's effective overflow per axis — the kernel's own rule: a
/// `ScrollView`/`List` scrolls on y unless its row says otherwise, and an
/// unset axis beside a non-visible one is scrollable (CSS Overflow §3). A
/// neutral top-layer box, an alert part, and a Material plain dialog read
/// their structural defaults too.
pub fn effective_overflow(node: &NodeRef<'_>) -> (Overflow, Overflow) {
    let resolved;
    let s = if (look::neutral()
        && (node.props.get(PropId::AlertPart).is_some()
            || node.props.str(PropId::SemanticTag) == Some("dialog")
            || node.props.str(PropId::Popover).is_some()))
        || (look::material()
            && node.props.str(PropId::SemanticTag) == Some("dialog")
            && node.props.str(PropId::AccessibilityRole) != Some("alertdialog")
            && node.props.str(PropId::Popover).is_none())
    {
        resolved = node.computed_style(StyleMask::EMPTY);
        &resolved
    } else {
        node.style
    };
    let field_overflow = if node.props.str(PropId::SemanticTag) == Some("textarea") {
        Overflow::Auto
    } else {
        Overflow::Hidden
    };
    let y = if s.mask.has(StyleId::OverflowY) {
        s.overflow_y
    } else if node.node_type == NodeType::TextInput {
        field_overflow
    } else if node.node_type.scrolls_by_default() {
        Overflow::Auto
    } else {
        Overflow::Visible
    };
    let x = if s.mask.has(StyleId::OverflowX) {
        s.overflow_x
    } else if node.node_type == NodeType::TextInput {
        field_overflow
    } else {
        Overflow::Visible
    };
    (x.computed(y), y.computed(x))
}

/// What a box whose outer shape is `outer` and whose border is `widths`
/// (top, right, bottom, left) clips its children to, if anything: its
/// padding box, with the padding box's radii (CSS Overflow 3 §3.2, the
/// overflow clip edge), so its border paints over them. `clip` beside
/// `visible` clips its own axis alone, without the radius (§3.1), so the
/// rectangle reaches far past the box on the visible axis.
pub(crate) fn overflow_clip(
    outer: &Shape,
    widths: [f32; 4],
    (ox, oy): (Overflow, Overflow),
) -> Option<Shape> {
    const FAR: f32 = 1.0e6;
    let visible = (ox == Overflow::Visible, oy == Overflow::Visible);
    if visible == (true, true) {
        return None;
    }
    let padding = inset_sides(outer, widths);
    let (x, y, w, h) = padding.rect;
    Some(match visible {
        (false, false) => padding,
        (true, _) => Shape::rect((x - FAR, y, w + 2.0 * FAR, h)),
        (false, true) => Shape::rect((x, y - FAR, w, h + 2.0 * FAR)),
    })
}

/// `outer` inset by (top, right, bottom, left), each radius less the two
/// sides it meets (CSS Backgrounds 3 §5.3: the padding and content edges).
pub(crate) fn inset_sides(outer: &Shape, [t, r, b, l]: [f32; 4]) -> Shape {
    let (x, y, w, h) = outer.rect;
    let less = |(a, c): (f32, f32), dx: f32, dy: f32| ((a - dx).max(0.0), (c - dy).max(0.0));
    Shape::elliptical(
        (x + l, y + t, (w - l - r).max(0.0), (h - t - b).max(0.0)),
        [
            less(outer.radii[0], l, t),
            less(outer.radii[1], r, t),
            less(outer.radii[2], r, b),
            less(outer.radii[3], l, b),
        ],
    )
    .with_corners(outer.corners)
}

#[cfg(test)]
mod shadow_tests {
    use crate::presenter::{PainterChoice, Presenter};

    #[test]
    fn undecorated_textarea_paints_its_own_text_shadow() {
        let source = r##"component App
  view
    box width=200 height=160 background-color="#ffffff"
      textarea value="H" appearance="none" width=180 height=140 font-size=32 color="#000000" background-color="#ffffff" text-shadow="0px 40px 0px #ff0000"
"##;
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (200., 160.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let pixels = p.frame();
        let red_pixels = (0..pixels.height())
            .flat_map(|y| (0..pixels.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let c = pixels.pixel(x, y).unwrap();
                c.red() > 200 && c.green() < 50 && c.blue() < 50
            })
            .count();
        assert!(
            red_pixels > 20,
            "undecorated textarea must paint its own text-shadow, found {red_pixels} red pixels"
        );
    }
}
