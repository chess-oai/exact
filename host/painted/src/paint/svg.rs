//! An `svg`'s content in the paint walk (LLP 1055 D4, LLP 1055.000 D1): the
//! kernel resolves the scene, and this maps it into the content box,
//! clipping to that box when overflow is not visible. Each shape paints
//! through [`Backend::svg_path`]; group opacity is a group, as in CSS.

use super::{bbox, effective_overflow, intersect, rgba, Painter, Rect4, Shape, Walk};
use exact_kernel::svg::scene::{self, Item, Kind, ShapePaint};
use exact_kernel::svg::server::Server;
use exact_kernel::svg::{Path, Seg};
use exact_kernel::{NodeKey, NodeRef, Overflow};
use exact_motion::{Property, Value};
use i_overlay::{
    core::fill_rule::FillRule, core::overlay_rule::OverlayRule, float::single::SingleFloatOverlay,
};
use tiny_skia::Transform;
use vello::kurbo::{self, Affine, BezPath, PathEl, Stroke, StrokeOpts};

#[cfg(test)]
#[path = "filter_tests.rs"]
mod filter_tests;
#[path = "island.rs"]
mod island;
#[path = "svg_focus.rs"]
pub(crate) mod svg_focus;
#[cfg(test)]
#[path = "symbol_tests.rs"]
mod symbol_tests;

/// What a fill or a stroke paints with.
pub enum Ink<'a> {
    /// One colour, straight RGBA.
    Solid([u8; 4]),
    /// A gradient (LLP 1055.000 D7): its geometry and spread, the stops
    /// with the paint's opacity folded in, and gradient space to the
    /// path's space.
    Gradient {
        /// The resolved server.
        server: &'a Server,
        /// Offsets and straight RGBA colours.
        stops: Vec<(f32, [u8; 4])>,
        /// Gradient space to the path's space.
        transform: [f32; 6],
    },
    /// A pattern (LLP 1055.000 D7): its tile rendered to pixels, repeated;
    /// the transform maps the tile's pixels to the path's space.
    Pattern {
        /// The tile, premultiplied, at device scale.
        tile: std::sync::Arc<tiny_skia::Pixmap>,
        /// Tile pixels to the path's space.
        transform: [f32; 6],
        /// The paint's opacity.
        opacity: f32,
    },
}

/// One shape as a backend paints it: path in user units, paint resolved.
pub struct SvgPaint<'a> {
    /// The path.
    pub path: &'a Path,
    /// Fill, or none.
    pub fill: Option<Ink<'a>>,
    /// `fill-rule: evenodd`.
    pub even_odd: bool,
    /// Stroke, or none.
    pub stroke: Option<Ink<'a>>,
    /// `paint-order`: fill (0), stroke (1), markers (2).
    pub order: [u8; 3],
    /// `stroke-width`.
    pub width: f32,
    /// `stroke-linecap`: 0 butt, 1 round, 2 square.
    pub cap: u8,
    /// `stroke-linejoin`: 0 miter, 1 round, 2 bevel.
    pub join: u8,
    /// `stroke-miterlimit`.
    pub miter: f32,
    /// The dash pattern in path units, even length; empty is solid.
    pub dash: Vec<f32>,
    /// The dash offset in path units.
    pub phase: f32,
}

thread_local! {
    /// Each symbol's paths, parsed once: a role's schema `d` or an icon
    /// token's (LLP 1121 D10), by its text (a row of icons painted again
    /// parsed every one, 4% of the easy list's thread).
    static SYMBOL_PATHS: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<SymbolGeometry>>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

struct SymbolGeometry {
    paths: Vec<Path>,
    bounds: Option<Rect4>,
}

fn parsed_symbol(d: &str) -> std::rc::Rc<SymbolGeometry> {
    SYMBOL_PATHS.with(|cache| {
        if let Some(glyph) = cache.borrow().get(d) {
            return glyph.clone();
        }
        let paths: Vec<_> = d.split(';').map(exact_kernel::svg::parse_d).collect();
        let bounds = paths.iter().filter_map(Path::bounds).reduce(island::union);
        let glyph = std::rc::Rc::new(SymbolGeometry { paths, bounds });
        let mut cache = cache.borrow_mut();
        // Bounded: a computed source's paths come and go.
        if cache.len() >= 1024 {
            cache.clear();
        }
        cache.insert(d.to_string(), glyph.clone());
        glyph
    })
}

#[cfg(test)]
pub(crate) fn fitted(view_box: &str, rect: Rect4) -> Transform {
    fitted_in(view_box, rect, false)
}

/// The transform that draws a viewBox's units in `rect`, its aspect kept
/// and centred (SVG's `xMidYMid meet`), reflected horizontally inside the
/// viewBox when `mirror` is true.
fn fitted_in(view_box: &str, (x, y, w, h): Rect4, mirror: bool) -> Transform {
    let [bx, by, bw, bh] = self::view_box(view_box);
    let scale = (w / bw).min(h / bh);
    let fit = Transform::from_translate(x + (w - bw * scale) / 2.0, y + (h - bh * scale) / 2.0)
        .pre_scale(scale, scale)
        .pre_translate(-bx, -by);
    if mirror {
        fit.pre_translate(2.0 * bx + bw, 0.0).pre_scale(-1.0, 1.0)
    } else {
        fit
    }
}

/// Paint a symbol role (or icon token / `sf/` Apple name) into `backend` inside
/// `rect` in `set`'s shape at `weight`, mirroring horizontally when the
/// resolved glyph declares `mirror` and `direction` is RTL.
pub(crate) fn paint_symbol(
    backend: &mut dyn super::Backend,
    role: &str,
    rect: Rect4,
    colour: [u8; 4],
    set: exact_kernel::SymbolSet,
    weight: u16,
    direction: exact_kernel::Direction,
) {
    let Some(symbol) = exact_kernel::symbol_path_in(role, set) else {
        return;
    };
    let glyph = parsed_symbol(symbol.d);
    let weight = f32::from(weight).clamp(100.0, 900.0);
    let mirror = symbol.mirror && direction == exact_kernel::Direction::Rtl;
    let fit = fitted_in(symbol.view_box, rect, mirror);
    let bw = self::view_box(symbol.view_box)[2];
    let stroke = (1.1 + (weight - 100.0) / 400.0) * bw / 24.0;
    let group = glyph.paths.len() > 1 && colour[3] < 255;
    let colour = if group {
        backend.push_opacity(f32::from(colour[3]) / 255.0);
        [colour[0], colour[1], colour[2], 255]
    } else {
        colour
    };
    for path in &glyph.paths {
        let paint = SvgPaint {
            path,
            fill: symbol.filled.then_some(Ink::Solid(colour)),
            even_odd: symbol.even_odd,
            stroke: (!symbol.filled).then_some(Ink::Solid(colour)),
            order: [0, 1, 2],
            width: stroke,
            cap: 1,
            join: 1,
            miter: 4.0,
            dash: Vec::new(),
            phase: 0.0,
        };
        backend.svg_path(&paint, fit);
    }
    if group {
        backend.pop_opacity();
    }
}

/// A viewBox's `min-x min-y width height`; a role's 24-unit box when it
/// does not read.
pub(crate) fn view_box(text: &str) -> [f32; 4] {
    exact_kernel::object::view_box(text)
}

type Contour = Vec<[f64; 2]>;

fn contours(path: &BezPath, tolerance: f64) -> Vec<Contour> {
    let mut contours = Vec::<Contour>::new();
    kurbo::flatten(path, tolerance, |op| match op {
        PathEl::MoveTo(p) => contours.push(vec![[p.x, p.y]]),
        PathEl::LineTo(p) => {
            if let Some(contour) = contours.last_mut() {
                contour.push([p.x, p.y]);
            }
        }
        _ => {}
    });
    contours.retain(|c| c.len() >= 3);
    contours
}

fn glyph_clip(edge: Shape, visible: Rect4, tolerance: f64) -> Vec<Contour> {
    let (x, y, w, h) = visible;
    let (x, y, r, b) = (
        f64::from(x),
        f64::from(y),
        f64::from(x + w),
        f64::from(y + h),
    );
    let rect = [[x, y], [r, y], [r, b], [x, b]];
    if !edge.rounded() {
        return vec![rect.to_vec()];
    }
    let rounded = contours(&super::bezier_outline(&edge), tolerance);
    if visible == edge.rect {
        return rounded;
    }
    rounded
        .overlay(&rect.as_slice(), OverlayRule::Intersect, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect()
}

/// Intersect the geometry before painting so a fractional edge gets one coverage value.
fn clipped_glyph(
    path: &Path,
    fit: Transform,
    stroke: Option<f32>,
    rule: FillRule,
    clip: &[Contour],
    tolerance: f64,
) -> Path {
    let affine = Affine::new([fit.sx, fit.ky, fit.kx, fit.sy, fit.tx, fit.ty].map(f64::from));
    let mut path = affine * super::svg_bezier_path(path);
    if !path.is_finite() {
        return Path::default();
    }
    let size = path.control_box().size();
    // Subdivision below the precision of the glyph's coordinates adds no detail.
    let tolerance = tolerance.max(size.width.max(size.height) * f64::from(f32::EPSILON));
    if let Some(width) = stroke {
        let scale = fit.sx.hypot(fit.ky);
        path = kurbo::stroke(
            &path,
            &Stroke::new(f64::from(width * scale)),
            &StrokeOpts::default(),
            tolerance,
        );
    }
    let mut result = Vec::new();
    for ring in contours(&path, tolerance)
        .overlay(&clip, OverlayRule::Intersect, rule)
        .into_iter()
        .flatten()
    {
        let Some(([x, y], points)) = ring.split_first() else {
            continue;
        };
        result.push(Seg::Move(*x as f32, *y as f32));
        result.extend(points.iter().map(|&[x, y]| Seg::Line(x as f32, y as f32)));
        result.push(Seg::Close);
    }
    Path(result)
}

impl Painter {
    /// A portable symbol role (LLP 1035.004 D1) as the web draws it: the
    /// role's path in its look's font-relative box (LLP 1011 §3; the bar's
    /// symbol size on a lone bar item's face), placed by
    /// `object-fit`, stroked `1.1 + (weight − 100) / 400` units with round
    /// caps and joins (a `-fill` role filled even-odd), in `ink` (its
    /// presented `color`, or a list sheet's tint) or else its computed `color`
    /// (LLP 1081 stage 2).
    /// An icon token draws its path under its viewBox, filled (LLP 1121
    /// D10); an `sf/` name that is no role's Apple name stays an empty box (LLP 1035.004.000 D4).
    pub(super) fn symbol(
        &mut self,
        node: &NodeRef<'_>,
        edge: Shape,
        ink: Option<[u8; 4]>,
        ts: Transform,
        env: &exact_kernel::Env,
    ) {
        let Some(role) = node
            .props
            .str(exact_kernel::PropId::ImageSource)
            .and_then(|s| s.strip_prefix("symbol:"))
        else {
            return;
        };
        let style = node.style;
        let Some(path) = exact_kernel::symbol_path_in(role, self.symbols) else {
            return;
        };
        let Some(rect) = exact_kernel::object::placed(
            super::look::symbol_natural(node),
            style.object_fit,
            &style.object_position,
            edge.rect,
            env,
        ) else {
            return;
        };
        let colour = ink.unwrap_or_else(|| rgba(node.text_color().resolve(self.dark)));
        let mut mask = exact_kernel::StyleMask::of(exact_kernel::StyleId::FontWeight);
        mask.set(exact_kernel::StyleId::Direction);
        let face = node.computed_style(mask);
        self.draw_glyph(path, &face, rect, colour, ts, Some(edge));
    }

    /// A semantic button's symbol shares the portable image painter.
    pub(super) fn symbol_face(
        &mut self,
        role: &str,
        style: &exact_kernel::StyleProps,
        rect: Rect4,
        colour: [u8; 4],
        ts: Transform,
    ) {
        // A role (in this platform's shape), an icon token's form, or `sf/` a
        // role's Apple name (LLP 1121 D10, LLP 1115.001 D14).
        let Some(path) = exact_kernel::symbol_path_in(role, self.symbols) else {
            return;
        };
        self.glyph_face(path, style, rect, colour, ts);
    }

    /// A symbol's paths in `rect` under its viewBox (a role's 24 units), each
    /// stroked as a symbol role is at `style`'s weight, or filled.
    pub(super) fn glyph_face(
        &mut self,
        symbol: exact_kernel::SymbolPath<'_>,
        style: &exact_kernel::StyleProps,
        rect: Rect4,
        colour: [u8; 4],
        ts: Transform,
    ) {
        self.draw_glyph(symbol, style, rect, colour, ts, None);
    }

    fn draw_glyph(
        &mut self,
        symbol: exact_kernel::SymbolPath<'_>,
        style: &exact_kernel::StyleProps,
        rect: Rect4,
        colour: [u8; 4],
        ts: Transform,
        edge: Option<Shape>,
    ) {
        let glyph = parsed_symbol(symbol.d);
        let weight = f32::from(style.font_weight).clamp(100.0, 900.0);
        let mirror = symbol.mirror && style.direction == exact_kernel::Direction::Rtl;
        let fit = fitted_in(symbol.view_box, rect, mirror);
        let bw = self::view_box(symbol.view_box)[2];
        // The stroke is in the role's 24 units whatever the box.
        let stroke = (1.1 + (weight - 100.0) / 400.0) * bw / 24.0;
        let clip = if let Some((edge, (x, y, w, h))) = edge.zip(glyph.bounds) {
            let outset = if symbol.filled { 0. } else { stroke / 2. };
            let ink = bbox(
                fit,
                (x - outset, y - outset, w + 2. * outset, h + 2. * outset),
            );
            let visible = intersect(rect, edge.rect);
            let (_, _, width, height) = intersect(ink, visible);
            if width <= 0. || height <= 0. {
                return;
            }
            (edge.rounded() || intersect(ink, visible) != ink).then(|| {
                let device_scale = ts.sx.hypot(ts.ky).max(ts.kx.hypot(ts.sy)) * self.scale;
                let tolerance = 1. / (32. * f64::from(device_scale.max(1.)));
                (glyph_clip(edge, visible, tolerance), tolerance)
            })
        } else {
            None
        };
        // Each of an icon's paths filled on its own, as its SVG draws them,
        // a translucent tint once over all of them, as the web's mask is.
        let group = glyph.paths.len() > 1 && colour[3] < 255;
        let colour = if group {
            self.backend.push_opacity(f32::from(colour[3]) / 255.0);
            [colour[0], colour[1], colour[2], 255]
        } else {
            colour
        };
        let rule = if symbol.even_odd {
            FillRule::EvenOdd
        } else {
            FillRule::NonZero
        };
        let stroke_ink = (!symbol.filled).then_some(stroke);
        let placed = ts.pre_concat(fit);
        for path in &glyph.paths {
            let clipped;
            let (path, transform, filled, even_odd) = if let Some((clip, tolerance)) = &clip {
                clipped = clipped_glyph(path, fit, stroke_ink, rule, clip, *tolerance);
                (&clipped, ts, true, false)
            } else {
                (path, placed, symbol.filled, symbol.even_odd)
            };
            let paint = SvgPaint {
                path,
                fill: filled.then_some(Ink::Solid(colour)),
                even_odd,
                stroke: (!filled).then_some(Ink::Solid(colour)),
                order: [0, 1, 2],
                width: stroke,
                cap: 1,
                join: 1,
                miter: 4.0,
                dash: Vec::new(),
                phase: 0.0,
            };
            self.backend.svg_path(&paint, transform);
        }
        if group {
            self.backend.pop_opacity();
        }
    }

    /// SVG text fills (LLP 1055.000 D11); strokes and gradients on text are owed.
    fn svg_text(&mut self, item: &exact_kernel::svg::scene::TextItem, ts: Transform) {
        self.svg_text_runs(item, |painter, paragraph, run, at| {
            // A gradient on text is owed, not its fallback colour.
            if let Some(fill) = run.fill.as_ref().filter(|f| f.server.is_none()) {
                let mut c = rgba(fill.color.resolve(painter.dark));
                c[3] = (c[3] as f32 * fill.opacity).round() as u8;
                let palette = [crate::text::RunPaint {
                    color: c,
                    source: run.id,
                }];
                painter
                    .backend
                    .text(&mut painter.text.borrow_mut(), paragraph, &palette, at, ts);
            }
        });
    }

    pub(super) fn svg_text_bounds(
        &mut self,
        item: &exact_kernel::svg::scene::TextItem,
    ) -> Option<super::Rect4> {
        let mut area = None;
        let mut complete = true;
        self.svg_text_runs(item, |painter, paragraph, run, at| {
            if run.fill.as_ref().is_none_or(|f| f.server.is_some()) {
                return;
            }
            if let Some((x, y, w, h)) = paragraph.paint_bounds(painter.scale) {
                if w > 0. && h > 0. {
                    let rect = (x + at.0, y + at.1, w, h);
                    area = Some(area.map_or(rect, |a| island::union(a, rect)));
                }
            } else {
                complete = false;
            }
        });
        complete.then(|| area.unwrap_or_default())
    }

    /// Shaping, anchoring and baseline placement shared by paint, island bounds, and hit testing.
    fn svg_text_runs(
        &mut self,
        item: &exact_kernel::svg::scene::TextItem,
        mut visit: impl FnMut(
            &mut Self,
            &crate::text::Paragraph,
            &exact_kernel::svg::scene::TextRun,
            (f32, f32),
        ),
    ) {
        let text = self.text.clone();
        svg_text_runs_with(&text, item, |p, r, at| visit(self, p, r, at));
    }
}

/// Shaping, anchoring and baseline placement for an SVG `<text>` element.
fn svg_text_runs_with(
    text: &crate::text::Shared,
    item: &exact_kernel::svg::scene::TextItem,
    mut visit: impl FnMut(&crate::text::Paragraph, &exact_kernel::svg::scene::TextRun, (f32, f32)),
) {
    use exact_kernel::{DominantBaseline, TextAnchor, WhiteSpace};
    let mut pen = (0.0f32, 0.0f32);
    for chunk in &item.chunks {
        let shaped: Vec<_> = chunk
            .runs
            .iter()
            .map(|r| {
                let s = exact_kernel::StyleProps::default().with_rows(|rows| {
                    rows.font_size = r.style.font_size;
                    rows.font_weight = r.style.font_weight;
                    rows.font_style = r.style.font_style;
                    rows.font_family = r.style.font_family;
                    rows.letter_spacing = r.style.letter_spacing;
                    rows.white_space = WhiteSpace::PreWrap;
                });
                let spec = super::text_spec(&s, &r.text);
                (text.borrow_mut().paragraph(&spec, None), r)
            })
            .collect();
        let width: f32 = shaped.iter().map(|(p, r)| p.width + r.dx).sum();
        let anchor = match chunk.anchor {
            TextAnchor::Start => 0.0,
            TextAnchor::Middle => width / 2.0,
            TextAnchor::End => width,
        };
        let mut x = chunk.x.unwrap_or(pen.0) - anchor;
        let mut y = chunk.y.unwrap_or(pen.1);
        // Chrome's baselines from the first run's font: integer ascent
        // and descent, x-height about half an em (LLP 1055.000 D11).
        let (ascent, descent, size) = shaped.first().map_or((0.0, 0.0, 0.0), |(p, r)| {
            let (a, d) = p.strut_font();
            (a.round(), d.round(), r.style.font_size)
        });
        let shift = match chunk.baseline {
            DominantBaseline::Middle => 0.53 * size / 2.0,
            DominantBaseline::Central => (ascent - descent) / 2.0,
            DominantBaseline::Hanging => 0.8 * ascent,
            DominantBaseline::Ideographic => -descent,
            DominantBaseline::Mathematical => ascent / 2.0,
            _ => 0.0,
        };
        for (p, r) in &shaped {
            x += r.dx;
            y += r.dy;
            visit(p, r, (x, y + shift - p.first_baseline));
            x += p.width;
        }
        pen = (x, y);
    }
}

/// Hit-test an SVG `<text>` item against its runs' character cells in `item`'s
/// local user space, returning the topmost matching run's computed `cursor`.
pub(crate) fn svg_text_hit(
    text: &crate::text::Shared,
    item: &exact_kernel::svg::scene::TextItem,
    local: (f32, f32),
) -> Option<exact_kernel::Cursor> {
    let mut hit = None;
    svg_text_runs_with(text, item, |paragraph, run, at| {
        if run.text.is_empty() || !run.takes_hit() || paragraph.width <= 0.0 {
            return;
        }
        let (ascent, descent) = paragraph.strut_font();
        let baseline = at.1 + paragraph.first_baseline;
        let top = baseline - ascent;
        let bottom = baseline + descent;
        if local.0 >= at.0
            && local.0 <= at.0 + paragraph.width
            && local.1 >= top
            && local.1 <= bottom
        {
            hit = Some(run.cursor);
        }
    });
    hit
}

/// Tight bounding box of an SVG `<text>` item's shaped character cells in local user space.
pub(crate) fn svg_text_cell_bounds(
    text: &crate::text::Shared,
    item: &exact_kernel::svg::scene::TextItem,
) -> Option<Rect4> {
    let mut bounds: Option<Rect4> = None;
    svg_text_runs_with(text, item, |paragraph, run, at| {
        if run.text.is_empty() || paragraph.width <= 0.0 {
            return;
        }
        let (ascent, descent) = paragraph.strut_font();
        let baseline = at.1 + paragraph.first_baseline;
        let top = baseline - ascent;
        let height = (ascent + descent).max(0.0);
        let cell = (at.0, top, paragraph.width, height);
        bounds = Some(bounds.map_or(cell, |b| island::union(b, cell)));
    });
    bounds
}

/// A fill's or stroke's ink: its colour, or its gradient's stops with the
/// paint's opacity folded in and the gradient mapped into the path's space.
fn ink(p: Option<&ShapePaint>, dark: bool, to_path: [f32; 6]) -> Option<Ink<'_>> {
    let p = p?;
    let fold = |c: exact_kernel::ColorValue, o: f32| {
        let mut c = rgba(c.resolve(dark));
        c[3] = (c[3] as f32 * o).round() as u8;
        c
    };
    Some(match &p.server {
        None => Ink::Solid(fold(p.color, p.opacity)),
        Some(server) => Ink::Gradient {
            server,
            stops: server
                .stops
                .iter()
                .map(|s| (s.offset, fold(s.color, s.opacity * p.opacity)))
                .collect(),
            transform: exact_kernel::svg::transform::mul(to_path, server.transform),
        },
    })
}

pub(super) fn affine(t: [f32; 6]) -> Transform {
    Transform::from_row(t[0], t[1], t[2], t[3], t[4], t[5])
}

impl Painter {
    pub(super) fn svg_note(&mut self, node: &NodeRef<'_>, scene: &scene::Scene) {
        let note = scene
            .over
            .map(|limit| format!("{limit}; drawing nothing"))
            .or_else(|| scene.refused.map(str::to_string));
        if let Some(note) = note {
            if self.warned.insert(node.key) {
                self.notes.push(format!("svg #{}: {note}", node.id));
            }
        }
    }

    pub(super) fn svg(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &NodeRef<'_>,
        content: Shape,
        ts: Transform,
    ) {
        let scene = resolve_svg(walk.scene, node, content.rect, self.dark);
        self.svg_note(node, &scene);
        let (ox, oy) = effective_overflow(node);
        let clips = ox != Overflow::Visible || oy != Overflow::Visible;
        // The elements the reader animates (`crate::host::lower`).
        self.svg_layers.clear();
        let mut stack: Vec<&Item> = scene.items.iter().collect();
        while let Some(item) = stack.pop() {
            let p = (walk.scene.presented)(item.id);
            if p.lowered != 0 {
                self.svg_layers.push((item.id, p));
            }
            if let Kind::Group(children) | Kind::Viewport { children, .. } = &item.kind {
                stack.extend(children);
            }
        }
        let focus = self.svg_focus_target(walk);
        self.paint_svg(&scene, clips, content, ts, focus);
        self.svg_layers.clear();
    }

    /// An SVG image's picture (LLP 1011.001 D3): `scene`, resolved at a
    /// content box of `css` points, painted by a painter of its own at
    /// `scale` device pixels per point into a transparent pixmap of
    /// `css × scale` pixels, as an island is, so the picture and the same
    /// content inlined never differ on this host. Its colours take their
    /// `dark` forms.
    pub(crate) fn svg_picture(
        text: crate::text::Shared,
        scene: &exact_kernel::svg::Scene,
        css: (f32, f32),
        scale: f32,
        dark: bool,
    ) -> Result<tiny_skia::Pixmap, String> {
        let mut painter = Painter::new(text, scale, Box::new(crate::raster::Raster::transparent()));
        painter.dark = dark;
        painter.viewport = css;
        painter.backend.begin(css.0, css.1, scale);
        let rect: Rect4 = (0.0, 0.0, css.0, css.1);
        painter.paint_svg(
            scene,
            scene.clip,
            Shape::rect(rect),
            Transform::identity(),
            None,
        );
        painter.backend.finish()
    }

    /// A symbol (`symbol:`'s role or icon token) alone, filling a square of
    /// `side` points in `colour`, at `scale` device pixels per point, into a
    /// transparent pixmap: a status item's image (LLP 1133.025 D4).
    pub(crate) fn symbol_picture(
        text: crate::text::Shared,
        role: &str,
        style: &exact_kernel::StyleProps,
        side: f32,
        scale: f32,
        colour: [u8; 4],
    ) -> Result<tiny_skia::Pixmap, String> {
        let mut painter = Painter::new(text, scale, Box::new(crate::raster::Raster::transparent()));
        painter.viewport = (side, side);
        painter.backend.begin(side, side, scale);
        let rect: Rect4 = (0.0, 0.0, side, side);
        painter.symbol_face(role, style, rect, colour, Transform::identity());
        painter.backend.finish()
    }

    /// A resolved `svg` scene mapped into `content` and clipped to its
    /// inner corner curves when `clips`. A retained region replays a scene
    /// it resolved at capture.
    pub(super) fn paint_svg(
        &mut self,
        scene: &exact_kernel::svg::Scene,
        clips: bool,
        content: Shape,
        ts: Transform,
        focus: Option<(exact_kernel::ViewId, [u8; 4])>,
    ) {
        if scene.view.is_none() {
            return;
        }
        // An unclipped SVG's shapes can paint past its box into the port.
        let mut unclipped_bounds = None;
        if !clips && self.rows.recording() {
            let origin = ts.pre_translate(content.rect.0, content.rect.1);
            let space = origin.pre_concat(affine(scene.view.unwrap()));
            let computed = island::blend_bounds(self, &scene.items, space, origin);
            match computed {
                Some(area)
                    if area.2 > 0.0
                        && area.3 > 0.0
                        && [area.0, area.1, area.2, area.3]
                            .iter()
                            .all(|v| v.is_finite()) =>
                {
                    self.row_reach(area);
                }
                Some(_) => {}
                None => self.row_refuse(),
            }
            unclipped_bounds = Some(computed);
        }
        // Android's stream places pictures without a blend operator. Keep
        // the backdrop and every blended element in one CPU-rendered SVG.
        fn blends(item: &Item) -> bool {
            item.blend != 0
                || match &item.kind {
                    Kind::Group(c) | Kind::Viewport { children: c, .. } => c.iter().any(blends),
                    Kind::Shape(shape) => shape.markers.iter().any(blends),
                    _ => false,
                }
        }
        if !self.backend.supports_blend() && scene.items.iter().any(blends) {
            let origin = ts.pre_translate(content.rect.0, content.rect.1);
            let space = origin.pre_concat(affine(scene.view.unwrap()));
            let area = if clips {
                Some(island::bounds(ts, content.rect))
            } else {
                unclipped_bounds
                    .unwrap_or_else(|| island::blend_bounds(self, &scene.items, space, origin))
            };
            // Snap outward without clipping to the window: retained row pictures
            // also hold content that a later scroll can reveal.
            let rect = area.map(|(x, y, w, h)| {
                let s = self.scale;
                let left = (x * s).floor() / s;
                let top = (y * s).floor() / s;
                (
                    left,
                    top,
                    ((x + w) * s).ceil() / s - left,
                    ((y + h) * s).ceil() / s - top,
                )
            });
            if let Some((rect, pixels)) = rect.and_then(|rect| {
                // Bound the area before Raster allocates either the scene or
                // its blended source. Keep recording-space bounds for scroll.
                let w = (rect.2 * self.scale).ceil();
                let h = (rect.3 * self.scale).ceil();
                if ![rect.0, rect.1, w, h].iter().all(|v| v.is_finite())
                    || w <= 0.
                    || h <= 0.
                    || w * h > 16_777_216.
                {
                    return None;
                }
                self.island(rect, |p, shift| {
                    p.paint_svg(scene, clips, content, shift.pre_concat(ts), focus);
                })
                .map(|pixels| (rect, pixels))
            }) {
                self.backend
                    .surface_image(std::sync::Arc::new(pixels), rect);
                return;
            }
        }
        let prev_clip = self.svg_clip;
        if clips {
            self.backend.push_clip(&content, ts);
            let box_bounds = island::bounds(ts, content.rect);
            self.svg_clip = Some(prev_clip.map_or(box_bounds, |c| intersect(c, box_bounds)));
        }
        let origin = ts.pre_translate(content.rect.0, content.rect.1);
        let space = origin.pre_concat(affine(
            scene.view.unwrap_or(exact_kernel::svg::transform::IDENTITY),
        ));
        for item in &scene.items {
            self.svg_item(item, space, origin);
        }
        if let Some(target) = focus {
            self.paint_svg_focus(scene, target, origin);
        }
        self.svg_clip = prev_clip;
        if clips {
            self.backend.pop_clip();
        }
    }
}

/// The scene of the `svg` `node` whose content box is `content`, with the
/// motion engine's presented values (LLP 1055.000 D1).
pub(super) fn resolve_svg(
    walk: &super::Scene<'_>,
    node: &NodeRef<'_>,
    content: Rect4,
    dark: bool,
) -> exact_kernel::svg::Scene {
    resolve_with(
        walk.kernel,
        node,
        content,
        walk.presented,
        walk.paths,
        walk.filters,
        dark,
    )
}

/// [`resolve_svg`] with the host's presented values and paths by view.
pub fn resolve_with(
    kernel: &exact_kernel::Kernel,
    node: &NodeRef<'_>,
    content: Rect4,
    presented: &dyn Fn(exact_kernel::ViewId) -> super::Presented,
    paths: &dyn Fn(exact_kernel::ViewId) -> Option<exact_motion::PathValue>,
    filters: &dyn Fn(exact_kernel::ViewId) -> Option<exact_motion::FilterValue>,
    dark: bool,
) -> exact_kernel::svg::Scene {
    /// The host's values by node, as the scene asks for them.
    struct ByNode<'a, V> {
        kernel: &'a exact_kernel::Kernel,
        presented: &'a dyn Fn(exact_kernel::ViewId) -> super::Presented,
        value: V,
        paths: &'a dyn Fn(exact_kernel::ViewId) -> Option<exact_motion::PathValue>,
        filters: &'a dyn Fn(exact_kernel::ViewId) -> Option<exact_motion::FilterValue>,
    }
    impl<V: Fn(NodeKey, Property) -> Option<Value>> scene::Present for ByNode<'_, V> {
        fn value(&self, key: NodeKey, p: Property) -> Option<Value> {
            (self.value)(key, p)
        }
        fn path(&self, key: NodeKey) -> Option<exact_motion::PathValue> {
            (self.paths)(self.kernel.node_by_key(key)?.id)
        }
        fn filter(&self, key: NodeKey) -> Option<exact_motion::FilterValue> {
            (self.filters)(self.kernel.node_by_key(key)?.id)
        }
        fn transform(&self, key: NodeKey) -> Option<[f32; 6]> {
            (self.presented)(self.kernel.node_by_key(key)?.id).svg_transform
        }
    }
    {
        let value = |key: NodeKey, p: Property| -> Option<Value> {
            let id = kernel.node_by_key(key)?.id;
            let v = presented(id);
            Some(match p {
                Property::Opacity => Value::scalar(v.opacity as f64),
                Property::Translate => Value {
                    x: v.translate.0 as f64,
                    y: v.translate.1 as f64,
                    z: v.translate_percent.0 as f64,
                    w: v.translate_percent.1 as f64,
                    oklab: false,
                },
                Property::Scale => {
                    Value::new((v.scale.0 * v.press) as f64, (v.scale.1 * v.press) as f64)
                }
                Property::Rotate => Value::scalar(v.rotate as f64),
                Property::R => Value::scalar(v.svg[0]? as f64),
                Property::StrokeDashoffset => Value::scalar(v.svg[1]? as f64),
                Property::Cx => Value::scalar(v.svg[2]? as f64),
                Property::Cy => Value::scalar(v.svg[3]? as f64),
                Property::X => Value::scalar(v.svg[4]? as f64),
                Property::Y => Value::scalar(v.svg[5]? as f64),
                Property::Rx => Value::scalar(v.svg[6]? as f64),
                Property::Ry => Value::scalar(v.svg[7]? as f64),
                p if Property::PAINT.contains(&p) => v.colors.value(p)?,
                Property::Visibility => exact_kernel::motion::visibility_value(v.visibility?),
                _ => return None,
            })
        };
        scene::resolve(
            kernel,
            node,
            content,
            &ByNode {
                kernel,
                presented,
                value,
                paths,
                filters,
            },
            dark,
        )
    }
}

impl Painter {
    /// A shape's fill and/or stroke (`parts`), in its own space `own`.
    fn svg_shape(
        &mut self,
        item: &Item,
        shape: &exact_kernel::svg::Shape,
        own: Transform,
        origin: Transform,
        parts: (bool, bool),
    ) {
        let dark = self.dark;
        // Drawn in the content box's space, the stroke unscaled
        // (LLP 1055.000 D5): a gradient maps through the same ctm.
        let to_path = if shape.non_scaling {
            item.ctm
        } else {
            exact_kernel::svg::transform::IDENTITY
        };
        let mapped;
        let (path, space) = if shape.non_scaling {
            mapped = shape.path.transformed(item.ctm);
            (&mapped, origin)
        } else {
            (&shape.path, own)
        };
        let fill = shape.fill.as_ref().filter(|_| parts.0);
        let stroke = shape.stroke.as_ref().filter(|_| parts.1);
        let paint = SvgPaint {
            path,
            fill: match fill {
                Some(p) if p.pattern.is_some() => self.pattern_ink(p, space, to_path),
                p => ink(p, dark, to_path),
            },
            even_odd: shape.fill_rule == exact_kernel::FillRule::Evenodd,
            stroke: match stroke {
                Some(p) if p.pattern.is_some() => self.pattern_ink(p, space, to_path),
                p => ink(p, dark, to_path),
            },
            order: shape.order,
            width: shape.width,
            cap: shape.cap as u8,
            join: shape.join as u8,
            miter: shape.miter,
            dash: shape.dash.clone(),
            phase: shape.dash_offset,
        };
        self.backend.svg_path(&paint, space);
    }

    /// One item in its parent's space `ts`; `origin` is the content box's
    /// space, where a non-scaling stroke is drawn.
    pub(super) fn svg_item(&mut self, item: &Item, ts: Transform, origin: Transform) {
        let own = match &item.transform {
            Some(t) => ts.pre_concat(affine(t.affine())),
            None => ts,
        };
        let (layer, own) = match self.svg_layers.is_empty() {
            true => (super::layer::Opened { lowered: 0 }, own),
            false => self.svg_layer(item, ts, own),
        };
        let opacity = if layer.opacity() { 1.0 } else { item.opacity };
        if opacity <= 0.0 {
            self.layer_close(layer);
            return;
        }
        if item.blend != 0 {
            // The reader does not play a blended element (`crate::host::lower`):
            // a layer opened for one anyway closes, and the island draws the
            // element at its values.
            self.layer_close(layer);
            let mut plain = item.clone();
            plain.blend = 0;
            if !self.backend.supports_blend() {
                static SAID: std::sync::Once = std::sync::Once::new();
                SAID.call_once(|| eprintln!("exact style-undrawn: mix-blend-mode could not composite its SVG picture; the SVG draws unblended"));
                self.svg_item(&plain, ts, origin);
                return;
            }
            // @ref LLP 1055.000 D19 — a blended element is drawn alone into
            // an island, then blended onto what is below it. An island covers
            // what its element can show, in the painter's space: its paint
            // bounds (the active clip when they are unknown), cut to the SVG
            // clip and, outside a recording, to the viewport. A kept row or
            // drawing holds the whole element. The backend places the island
            // by the transform it records with.
            let area = island::blend_bounds(self, std::slice::from_ref(item), ts, origin)
                .or_else(|| self.active_svg_clip());
            if let Some(area) = area {
                let Some(island) = self.blended_island(area) else {
                    return;
                };
                if let Some(pixels) = island.paint(self, |p, map| {
                    p.svg_item(&plain, map.pre_concat(ts), map.pre_concat(origin));
                }) {
                    self.backend.island_image(
                        std::sync::Arc::new(pixels),
                        island.rect,
                        Transform::identity(),
                        item.blend,
                    );
                    return;
                }
            }
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| {
                eprintln!("exact style-undrawn: mix-blend-mode on SVG #{} could not make its picture; the element draws unblended", item.id);
            });
            self.svg_item(&plain, ts, origin);
            return;
        }
        let isolate = item.isolate && opacity >= 1.0;
        if isolate {
            self.backend.push_opacity(1.0);
        }
        if opacity < 1.0 {
            self.backend.push_opacity(opacity);
        }
        let prev_clip = self.svg_clip;
        let clips = item.clip.as_ref().map_or(0, |c| {
            let cb = island::clip_bounds(c, own);
            self.svg_clip = Some(prev_clip.map_or(cb, |p| intersect(p, cb)));
            self.backend.push_svg_clip(c, own)
        });
        match &item.mask {
            // @ref LLP 1055.000 D10 — a mask is an island by D19's rule, within
            // the scene's budget for one.
            Some(mask) => self.svg_masked(item, mask, own, origin),
            None => self.svg_effects(item, own, origin),
        }
        self.svg_clip = prev_clip;
        for _ in 0..clips {
            self.backend.pop_clip();
        }
        if opacity < 1.0 {
            self.backend.pop_opacity();
        }
        if isolate {
            self.backend.pop_opacity();
        }
        self.layer_close(layer);
    }

    /// What an item draws, in its own space `own`.
    pub(super) fn svg_kind(&mut self, item: &Item, own: Transform, origin: Transform) {
        match &item.kind {
            Kind::Group(children) => {
                for child in children {
                    self.svg_item(child, own, origin);
                }
            }
            Kind::Viewport {
                rect,
                view,
                clip,
                children,
            } => {
                if let Some(view) = view {
                    let prev_clip = self.svg_clip;
                    if *clip {
                        self.backend.push_clip(&Shape::rect(*rect), own);
                        let vb = island::bounds(own, *rect);
                        self.svg_clip = Some(prev_clip.map_or(vb, |p| intersect(p, vb)));
                    }
                    let inner = own.pre_concat(affine(*view));
                    for child in children {
                        self.svg_item(child, inner, origin);
                    }
                    self.svg_clip = prev_clip;
                    if *clip {
                        self.backend.pop_clip();
                    }
                }
            }
            Kind::Text(text) => self.svg_text(text, own),
            Kind::Shape(shape) => {
                // @ref LLP 1055.000 D9 — markers paint where `paint-order`
                // puts them: before, between, or after the fill and stroke.
                let at = shape.order.iter().position(|&o| o == 2).unwrap_or(2);
                let markers = |this: &mut Self| {
                    for m in &shape.markers {
                        this.svg_item(m, own, origin);
                    }
                };
                match at {
                    0 => {
                        markers(self);
                        self.svg_shape(item, shape, own, origin, (true, true));
                    }
                    1 => {
                        let fill_first = shape.order[0] == 0;
                        self.svg_shape(item, shape, own, origin, (fill_first, !fill_first));
                        markers(self);
                        self.svg_shape(item, shape, own, origin, (!fill_first, fill_first));
                    }
                    _ => {
                        self.svg_shape(item, shape, own, origin, (true, true));
                        markers(self);
                    }
                }
            }
        }
    }
}
