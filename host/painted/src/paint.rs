//! @ref LLP 1015 §2; LLP 1014 D4 — the kernel tree is the painter's display list.
//!
//! One preorder walk paints node chrome, replaced content and measured text through [`Backend`].
//! Children inherit overflow clips and scroll offsets; motion supplies `transform-origin`
//! transforms and group opacity layers. Viewport boxes and clips serve agent layout and hit-testing.
//!
//! Backends: [`crate::gpu`] (vello), [`crate::ink`] (instanced geometry),
//! and [`crate::raster`] (the CPU fallback and pixel oracle).

use crate::image::Bitmap;
use crate::text::{Paragraph, Run, RunPaint, Shared, TextEngine};
use exact_kernel::style::{BackdropFilter, BackdropOp};
use exact_kernel::{
    BorderStyle, Dimension, Display, Kernel, NodeRef, NodeType, ObjectFit, Overflow, PropId,
    StyleId, StyleMask, StyleProps, ViewId,
};
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::Arc;
use tiny_skia::{Pixmap, Point, Transform};
mod backend;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
mod presentation;
mod rotation;
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
pub(crate) use presentation::Presentation;
pub mod border;
mod scene;
mod shape;
pub use scene::Scene;
pub use shape::Shape;
pub(crate) use shape::{bezier_outline, bezier_path, svg_bezier_path};
use space::sticky;
mod box_filter;
pub(crate) mod button;
mod caret;
mod composite;
pub(crate) mod control;
pub(crate) mod damage;
pub(crate) mod dates;
mod dialog_shadow;
pub(crate) use dialog_shadow::DialogShadow;
pub mod gradient;
mod grouped;
mod overlay;
pub(crate) mod scrollbar;
pub use gradient::GradientPaint;
pub(crate) use overlay::TopSurface;
pub(crate) mod field;
mod fixed;
mod fragments;
pub(crate) use fragments::{center as tap_point, hits, painted_slop_hits, slop_hits};
pub(crate) use lift::{scheme_of, Ghost, Lift};
mod alert;
pub(crate) mod inline;
pub(crate) mod inline_frame;
pub(crate) mod inline_opacity;
mod layer;
mod leaf;
mod lift;
mod visibility;
#[cfg(test)]
pub(crate) use visibility::revealed;
mod ground;
pub(crate) use visibility::{accent_of, accent_scope, paints, paints_with, tree_accent_scope};
pub(crate) mod look;
pub use look::page_color;
pub(crate) mod material;
pub(crate) use alert::Picture as AlertPicture;
pub use material::{FieldText, FieldTexts};
pub(crate) mod native;
pub(crate) mod neutral;
pub(crate) mod numerals;
pub(crate) mod ripple;
pub(crate) use native::object_fit_of;
pub use native::NativeKind;
mod bleed;
mod order;
mod placed;
pub(crate) mod presented;
mod shared;
pub use shared::{SharedElement, SharedState};
mod prose;
mod region;
pub mod rows;
mod shadow;
pub(crate) mod space;
mod split;
pub(crate) mod stage;
mod svg;
pub(crate) mod tape;
#[cfg(test)]
pub(crate) use svg::fitted;
pub(crate) use svg::svg_focus::find_item as find_svg_item;
pub(crate) use svg::{paint_symbol, svg_text_cell_bounds, svg_text_hit};
mod motion;
pub(crate) mod symbol_effect;
mod text_clip;
pub(crate) mod text_decoration;
mod text_shadow;
mod text_stroke;
mod tint;
mod window_fade;
pub(crate) mod zoom;
#[cfg(test)]
use inline::text_palette;
use inline::{presented_color, presented_text_colors, text_backgrounds};
pub use presented::{PaintValues, Presented};
pub(crate) use region::{ActionNode, ActionSlot, RegionActions, ScrollBounds};
pub use svg::{resolve_with, Ink, SvgPaint};
use tint::image_tint;

/// A rectangle as (x, y, w, h).
pub type Rect4 = (f32, f32, f32, f32);

// Frozen numeric/style operands. Capture resolves environment and appearance
// once; geometry is evaluated at the published frame with ordinary f32 order.
struct BoxPaint {
    radii: [Dimension; 4],
    /// What a radius that is a calculation with a percentage resolves under;
    /// `None` when no radius reads the environment.
    env: Option<exact_kernel::Env>,
    /// CSS `background-clip` (LLP 1077 D6).
    clip: exact_kernel::BackgroundClip,
    corners: Option<exact_kernel::corner::CornerShape>,
    widths: [f32; 4],
    styles: [BorderStyle; 4],
    colors: [[u8; 4]; 4],
    background: [u8; 4],
    gradients: Vec<gradient::Captured>,
    padding: [f32; 4],
    shadows: Vec<shadow::ShadowPaint>,
    /// The ordered backdrop functions, or the winning material's blur.
    backdrop: BackdropFilter,
}
#[derive(Clone, Copy)]
struct BoxGeometry {
    outer: Shape,
    content: Rect4,
    // Left and top padding + border, summed as the kernel's measure closure
    // sums them: flowed text is measured and painted around the same bits.
    inset: (f32, f32),
    /// How far its background reaches into the window's bands (`bleed.rs`).
    bleed: [f32; 4],
}
impl BoxGeometry {
    /// The content box on the content edge's curve: where a picture or a
    /// canvas's bitmap is clipped, inside the border (CSS Backgrounds 3 §5.3).
    fn content_edge(&self) -> Shape {
        self.outer.within(self.content)
    }
}
impl BoxPaint {
    fn capture(node: &NodeRef<'_>, kernel: &Kernel, dark: bool) -> Self {
        let effective = node.effective_style();
        let s = &*effective;
        let widths = s.border_widths();
        // `currentcolor`, read only when a drawn side, the background or a shadow takes it.
        let current =
            std::cell::LazyCell::new(|| node.computed_row(StyleId::TextColor, |s| s.text_color));
        let fill = s.background_color.unwrap_or_else(|| *current);
        let colors = match widths.iter().any(|w| *w > 0.0) {
            true => s.border_colors(*current).map(|c| rgba(c.resolve(dark))),
            false => [[0; 4]; 4],
        };
        let (radii, env) = border::radii(node, kernel, s);
        // A background the author did not write is the contrast palette's.
        let contrast = (!s.written.has(StyleId::BackgroundColor))
            .then(look::contrast)
            .flatten();
        // Layout resolves percentage padding against the containing block's width.
        let (left, top, right, bottom) = kernel.resolved_padding(node.key).unwrap_or_default();
        // @ref LLP 1053.000 D4 — a material wins over `backdrop-filter`; a
        // name the table lacks draws ultra-thin ([`material_note`]).
        let material = node.props.str(PropId::BackgroundMaterial).map(|name| {
            exact_kernel::generated::material(name)
                .or_else(|| exact_kernel::generated::material("ultra-thin"))
                .expect("the schema declares ultra-thin")
        });
        Self {
            radii,
            env,
            corners: Some(s.rare.corner_shape).filter(|c| !c.is_round()),
            clip: s.background_clip,
            widths,
            styles: [
                s.border_style_top,
                s.border_style_right,
                s.border_style_bottom,
                s.border_style_left,
            ],
            colors,
            background: match (contrast, material) {
                (Some(palette), _)
                    if s.background_color.is_some_and(|c| c.resolve(dark).a() != 0) =>
                {
                    palette.window
                }
                // The material's tint (a glass's `-exact-glass-tint` in place of the table's) where the
                // author painted no background, as the web's rule sits under an inline one (LLP 1053.000 D4).
                (_, Some(m)) if fill.resolve(dark).a() == 0 => {
                    if m.ios.starts_with("glass") && s.written.has(StyleId::GlassTint) {
                        rgba(s.rare.glass_tint.resolve(dark))
                    } else if dark {
                        m.dark
                    } else {
                        m.light
                    }
                }
                _ => rgba(fill.resolve(dark)),
            },
            gradients: gradient::Captured::capture(s, dark),
            shadows: match s.box_shadow.shadows() {
                [] => Vec::new(),
                _ => shadow::ShadowPaint::capture(s, rgba(current.resolve(dark)), dark),
            },
            backdrop: material.map_or_else(
                || s.backdrop_filter.clone(),
                |m| BackdropFilter(vec![BackdropOp::Blur(m.blur)]),
            ),
            padding: [top, right, bottom, left],
        }
    }
}
type ProjectiveHit = ([f32; 9], Rect4, Option<Rect4>, [[f32; 3]; 2]);

/// A node's box as painted: its transformed bounding box in viewport
/// points, the clip it was painted under (viewport points, axis-aligned),
/// and its scroll offset when it is a scroll container.
#[derive(Debug, Clone)]
pub struct PaintedBox {
    /// The node.
    pub id: ViewId,
    /// The box.
    pub rect: Rect4,
    /// The first text baseline in the scroll plane of this painted box.
    pub(crate) baseline: Option<(f32, f32)>,
    /// The paragraph's layout origin in the same plane as its border box.
    pub(crate) text_origin: Option<(f32, f32)>,
    /// A text field's editing (content) box in the same local plane as its
    /// border box (`paint/field.rs`).
    pub(crate) editing: Option<Rect4>,
    /// Horizontal clip and editing bounds measured on the same geometry during
    /// paint (`paint/grid.rs`), for keyboard-inset reveals.
    pub(crate) editing_fit: Option<Box<grid::EditingFitX>>,
    /// The clip, `None` when unclipped.
    pub clip: Option<Rect4>,
    /// For a scroll container, the offset its content is painted at: a claimed scroller's claim's displacement of
    /// its CSS offset (`ScrollClaim::displacement`), else that offset.
    pub scroll: Option<(f32, f32)>,
    /// A claimed scroller's claim as this picture painted it (LLP 1123 D14).
    pub(crate) claim: Option<Box<crate::safe_area::ScrollClaim>>,
    /// Generic pointer eligibility of this painted scene, including inheritance.
    pub(crate) pointer_hit: bool,
    /// Whether the node showed: by its `visibility` or a ghost's reveal, and
    /// outside any transparent (`opacity: 0`) subtree.
    pub(crate) visible: bool,
    /// Whether this box or an ancestor painted inside a `mask-image` group.
    pub(crate) masked: bool,
    /// Resolved painted hit slop (`[top, right, bottom, left]`), `None` when zero.
    pub(crate) hit_slop: Option<Box<[f32; 4]>>,
    /// Whether the node is an `svg`, so hit tests skip overflow/SVG checks on ordinary boxes.
    pub(crate) is_svg: bool,
    /// Rounded box or control face in local space, used for scrollbar coverage.
    rounded_border: Option<Rc<exact_kernel::svg::Path>>,
    shape_clips: Vec<shape::HitClip>,
    projective: Option<Box<ProjectiveHit>>,
    pub(crate) affine: Option<(Transform, Rect4)>,
    unpress: Option<Box<Transform>>,
    hit: Option<Box<presented::HitGeometry>>,
}

mod frame;
pub(crate) mod grid;
pub(crate) mod reveal_walk;
pub use crate::canvas2d::CanvasUpdate;
pub use backend::{Backend, FrameTarget, WindowLayer, POINTER};
pub use exact_ink::Rotation;
pub use frame::Frame;
use grid::{paint_rect, PaintOffset};

/// The painter: the walk over one backend.
pub struct Painter {
    /// Module replies from a replaced kernel must not name its new allocations.
    pub(crate) native_session: u64,
    pub(crate) split: Option<crate::presenter::split::Split>,
    pub(crate) unculled_geometry: bool,
    pub(crate) window_canvas: Option<ViewId>,
    pub(crate) gpu_canvases: std::collections::BTreeMap<ViewId, bool>,
    pub(crate) media: native::Media,
    boxless_native: Option<Vec<ViewId>>,
    /// Roots whose players belong to a separate pass of the enclosing painter.
    apart_pass_roots: Vec<ViewId>,
    pub(crate) alerts: Vec<alert::Picture>,
    markers: HashMap<ViewId, HashMap<ViewId, String>>,
    /// Shared with the kernel measurer.
    pub text: Shared,
    /// Device pixels per point.
    pub scale: f32,
    /// The backend draws on a display's pixels ([`Backend::pixel_grid`]).
    pixel_grid: bool,
    grid_suspended: bool,
    /// Which appearance a `light-dark()` colour resolves to (LLP 1034 D2):
    /// what the app's `setScheme` last said, else the system's, which the
    /// device's shell or an agent tells the presenter; `light` until one does.
    pub dark: bool,
    /// How the device writes dates, where its shell told it: what a date
    /// control shows (`dates.rs`).
    pub(crate) dates: Option<dates::Dates>,
    output: rotation::Output,
    backend: Box<dyn Backend>,
    #[cfg(test)]
    pub(crate) rank_passes: usize,
    /// Retained until the kernel commits; scroll and damage paints reuse it.
    pub(crate) paint_epoch: Option<u64>,
    ranks: Rc<BTreeMap<ViewId, i64>>,
    /// This epoch's walked nodes' potentials, and passes since a full one.
    fresh_order: HashMap<ViewId, exact_kernel::paint_order::Potentials>,
    rank_increments: u32,
    pub(crate) placements: BTreeMap<ViewId, crate::placement::Placement>,
    /// The canvases whose children their surfaces composite, and their pictures.
    pub(crate) composites: composite::Composites,
    /// Canvas 2D snapshots and GPU readbacks.
    pub(crate) canvases: crate::canvas2d::CanvasPictures,
    /// Each hatched node's overlay as last published (LLP 1075.003.000.001 §2.2.1).
    pub(crate) overlays: BTreeMap<ViewId, Arc<Pixmap>>,
    pub(crate) top_surface: Option<TopSurface>,
    pub(crate) scrollbars: scrollbar::State,
    pub(crate) viewport: (f32, f32),
    /// How far the window reaches past each edge of the viewport (`bleed.rs`).
    pub(crate) bands: [f32; 4],
    cpu_ms: Option<f64>,
    /// What a reorder lifts: a row in its list, or a ghost over everything.
    pub(crate) lift: Lift,
    rows_ghost: Option<exact_kernel::NodeKey>,
    pub(crate) shared: SharedState,
    // Accepted owners retain their paragraph leases while a subsequent backend frame fails.
    accepted_text: Rc<BTreeMap<exact_kernel::NodeKey, Rc<Paragraph>>>,
    pub(crate) reader_highlights:
        BTreeMap<exact_kernel::NodeKey, inline_frame::selection::Highlight>,
    pub(crate) field_text: HashMap<ViewId, Rc<field::PaintedField>>,
    pub(crate) caret_opacity: u8,
    pub(crate) composition: Option<Rc<field::Composition>>,
    pub(crate) inline_text: HashMap<ViewId, Rc<inline_frame::PaintedInline>>,
    region_picture: Option<Rc<region::Picture>>,
    /// How many times a moving list value (a `d`, a `filter`, a clip) presented a new value: a current
    /// region's picture taken at another count, a restored one too, is taken again (LLP 1003.003 D7).
    region_motion: u64,
    region_frame: Option<region::Published>,
    damage: damage::Retained,
    /// `backgroundMaterial` names the schema lacks.
    materials: std::collections::BTreeSet<String>,
    notes: Vec<String>,
    warned: std::collections::BTreeSet<exact_kernel::NodeKey>,
    decoration_warning: bool,
    /// The root of the 3D island being painted flat (LLP 1077 D8).
    flatten: Option<ViewId>,
    /// The current focus's visibility decision, separate from the last input's modality.
    pub(crate) ringless: Option<ViewId>,
    /// The focus visual follows WinUI's input tracking, not Chrome's `:focus-visible` (LLP
    /// 1115.004 D9.2): pointer movement counts as input, and a key
    /// held with Ctrl, Alt or the Windows key counts as keyboard input.
    pub(crate) winui_focus: bool,
    /// The last input was a pointer; Windows and Android start in this mode.
    pub(crate) pointer_modality: bool,
    /// Android's touch mode (LLP 1115.001 D7.6): a finger or pen also hides the current ring.
    pub(crate) touch_mode: bool,
    /// Whose shapes a symbol role takes: the process's (`look::symbols`).
    pub(crate) symbols: exact_kernel::SymbolSet,
    /// The control under a pointer that hovers, and the one a contact holds
    /// down (`presenter/feedback.rs`), which the neutral look washes.
    pub(crate) feedback: (Option<ViewId>, Option<ViewId>),
    /// The control a held `active` presses (`presenter/held.rs`), beside a contact's.
    pub(crate) held_press: Option<ViewId>,
    /// The focus is on something that presses, which Material shows by its
    /// state layer (`ripple.rs`).
    pub(crate) focus_presses: bool,
    /// Material's ripples, each from its press's touch (`ripple.rs`).
    pub(crate) ripples: ripple::Ripples,
    /// Each symbol's `-exact-symbol-effect` (`symbol_effect.rs`).
    pub(crate) symbol_effects: symbol_effect::SymbolEffects,
    /// `startViewTransition()`'s kept drawing and fade (`window_fade.rs`).
    pub(crate) window: window_fade::WindowFade,
    /// The background the last box painted shows, its states' over its own,
    /// which its `background-clip: text` fills with (`text_clip`).
    clipped: Option<(ViewId, [u8; 4])>,
    /// Each hosted text field's content box in its own border box (x, y,
    /// width, height), as last walked (`field.rs`, LLP 1115.001 D8).
    pub(crate) field_content: HashMap<ViewId, [f32; 4]>,
    rows: rows::Rows,
    /// The `svg` painting now: its elements the reader animates.
    svg_layers: Vec<(ViewId, Presented)>,
    /// Active SVG clip bounds in the painter's coordinate space (points).
    svg_clip: Option<Rect4>,
    /// How many boxes the last walk painted: the next one's room.
    boxes_hint: usize,
    /// Numeric text rolling (LLP 1077 D15), and the clock it rolls by.
    pub(crate) numerals: numerals::Numerals,
    /// Material's fields' labels, floated or resting (`material.rs`).
    pub(crate) labels: material::Labels,
    /// The routes the presenter places itself, and their kept drawings.
    pub(crate) stage: stage::Stage,
    kept: stage::Kept,
    /// Each zoomable container's zoom as the presenter set it (`zoom.rs`).
    pub(crate) zoom: BTreeMap<ViewId, f32>,
}

struct Walk<'a, 'b> {
    scene: &'b Scene<'a>,
    /// The scheme this walk starts in and the page colour under its roots
    /// (`ground.rs`).
    frame_dark: bool,
    frame_background: [u8; 4],
    /// Offscreen boxes can cover the frame's scrollbars too.
    scrollbar_cover: bool,
    scroll_grids: Vec<(ViewId, Option<f32>)>,
    hit_space: Option<(Transform, Option<Rect4>)>,
    played: layer::PlayedWalk,
    field_clip: grid::FieldClip,
    in_drag_transform: bool,
    boxes: Vec<PaintedBox>,
    text: BTreeMap<exact_kernel::NodeKey, Rc<Paragraph>>,
    fields: HashMap<ViewId, Rc<field::PaintedField>>,
    inline: HashMap<ViewId, Rc<inline_frame::PaintedInline>>,
    skip: Option<exact_kernel::NodeKey>,
    replay: Option<&'b region::Replay<'b>>,
    /// Each node's rank among its siblings (LLP 1083.000 §2.4), twice its
    /// value, from the kernel's one definition.
    ranks: Rc<BTreeMap<ViewId, i64>>,
    /// Painting a ghost, whose root this is: the `visibility: hidden` the
    /// row inherits from its wrapper shows, one its own nodes set does not
    /// (`lift.rs`; b6 review B4).
    reveal: Option<ViewId>,
    alerts: Rc<[exact_kernel::NodeKey]>,
    dialog: Option<ViewId>,
    fixed: fixed::FixedWalk,
    native_passes: native::Passes,
    /// In a visit whose audio and module views another walk of the frame names.
    discard_players: bool,
    inherited: Option<visibility::Inherited>,
    /// One-shot cache for `scene.filters` / `scene.clips` sampled by the leaf
    /// fast-path guard before falling back to the general walk.
    sampled_filter: Option<(ViewId, Option<exact_motion::FilterValue>)>,
    sampled_clip: Option<(ViewId, Option<exact_kernel::clip::ClipPath>)>,
}

impl Walk<'_, '_> {
    fn take_sampled_filter(&mut self, id: ViewId) -> Option<Option<exact_motion::FilterValue>> {
        self.sampled_filter
            .take_if(|(cached, _)| *cached == id)
            .map(|(_, v)| v)
    }
    fn take_sampled_clip(&mut self, id: ViewId) -> Option<Option<exact_kernel::clip::ClipPath>> {
        self.sampled_clip
            .take_if(|(cached, _)| *cached == id)
            .map(|(_, v)| v)
    }
}

impl Painter {
    /// Whether `node` has a material (which blurs its backdrop); notes a name
    /// the schema lacks, once, for the host's log (LLP 1053.000 D4).
    fn material_note(&mut self, node: &NodeRef<'_>) -> bool {
        let Some(name) = node.props.str(PropId::BackgroundMaterial) else {
            return false;
        };
        if exact_kernel::generated::material(name).is_none() && self.materials.insert(name.into()) {
            self.notes.push(format!(
                "backgroundMaterial `{name}` is not a material; drawing ultra-thin"
            ));
        }
        true
    }

    /// Host warnings noted since the last call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    /// A painter over a backend.
    pub fn new(text: Shared, scale: f32, backend: Box<dyn Backend>) -> Painter {
        Painter {
            native_session: native::new_session(),
            split: None,
            unculled_geometry: false,
            window_canvas: None,
            gpu_canvases: Default::default(),
            media: Default::default(),
            boxless_native: None,
            apart_pass_roots: Vec::new(),
            markers: HashMap::new(),
            text,
            scale,
            pixel_grid: backend.pixel_grid(),
            grid_suspended: false,
            dark: false,
            dates: None,
            backend,
            output: Default::default(),
            #[cfg(test)]
            rank_passes: 0,
            alerts: Vec::new(),
            paint_epoch: None,
            fresh_order: HashMap::new(),
            rank_increments: 0,
            ranks: Rc::default(),
            accepted_text: Rc::default(),
            lift: Lift::default(),
            rows_ghost: None,
            shared: SharedState::default(),
            region_picture: None,
            region_motion: 0,
            region_frame: None,
            damage: Default::default(),
            materials: Default::default(),
            notes: Vec::new(),
            warned: Default::default(),
            decoration_warning: false,
            placements: BTreeMap::new(),
            composites: Default::default(),
            canvases: Default::default(),
            overlays: BTreeMap::new(),
            top_surface: None,
            scrollbars: Default::default(),
            viewport: (0., 0.),
            bands: [0.0; 4],
            cpu_ms: None,
            flatten: None,
            ringless: None,
            winui_focus: cfg!(windows),
            pointer_modality: cfg!(windows) || cfg!(target_os = "android"),
            touch_mode: cfg!(target_os = "android"),
            symbols: look::symbols(),
            feedback: (None, None),
            held_press: None,
            focus_presses: false,
            ripples: Default::default(),
            symbol_effects: Default::default(),
            window: Default::default(),
            clipped: None,
            field_content: HashMap::new(),
            field_text: HashMap::new(),
            reader_highlights: BTreeMap::new(),
            caret_opacity: 255,
            composition: None,
            inline_text: HashMap::new(),
            rows: Default::default(),
            boxes_hint: 0,
            svg_layers: Vec::new(),
            svg_clip: None,
            numerals: Default::default(),
            labels: Default::default(),
            stage: Default::default(),
            kept: Default::default(),
            zoom: BTreeMap::new(),
        }
    }

    /// The active backend's name.
    pub fn backend(&self) -> &'static str {
        self.backend.name()
    }

    /// Another backend from here on (the CPU's, once the GPU's failed a frame).
    pub fn replace_backend(&mut self, backend: Box<dyn Backend>) {
        self.pixel_grid = backend.pixel_grid();
        self.backend = backend;
    }

    /// The last frame's (paint, readback) milliseconds; CPU readback is zero.
    pub fn last_frame_ms(&self) -> Option<(f64, f64)> {
        self.backend
            .last_frame_ms()
            .or(self.cpu_ms.map(|ms| (ms, 0.)))
    }

    /// Accepted leaves that fell back after an incomplete bounded walk.
    pub fn flow_failures(&self) -> impl Iterator<Item = exact_kernel::NodeKey> + '_ {
        self.accepted_text
            .iter()
            .filter_map(|(key, p)| p.flow_incomplete().then_some(*key))
    }

    /// Accepted leases outside the current text catalog, deduplicated by Rc.
    /// A catalog swap followed by failed frames retains the previous accepted
    /// set until successful replacement. Diagnostic-only; not total residency.
    pub fn retiring_text_residency(&self) -> crate::text::RetiringResidency {
        self.text
            .borrow()
            .retiring_accepted(self.accepted_text.values())
    }

    /// Paint the scene into a viewport of the given size (points).
    pub fn paint(&mut self, scene: &Scene<'_>, viewport: (f32, f32)) -> Result<Frame, String> {
        self.paint_selected(scene, viewport, None, None)
    }

    /// Paint exactly the registered selected branch. An accepted publication
    /// requires its native snapshot; live candidate text is never a fallback.
    /// `offsets` are the scrollers' CSS offsets; `scene.scroll` holds each
    /// claimed one displaced by its live claim (LLP 1123 D14), and a retained
    /// picture paints at the claim it was captured with.
    pub(crate) fn paint_region(
        &mut self,
        scene: &Scene<'_>,
        offsets: &BTreeMap<ViewId, (f32, f32)>,
        viewport: (f32, f32),
        region: &crate::content_region::ContentRegionState,
        collection_limits: &BTreeMap<ViewId, f32>,
        actions: &mut RegionActions<'_>,
    ) -> Result<Frame, String> {
        region.validate_scale(self.scale)?;
        self.validate_region_presentation(scene, region)?;
        if self.backend.name() == "gpu" {
            return Err("content-region trial requires CPU painting".into());
        }
        let receipt = region
            .receipt()
            .ok_or("content region has no successful layout")?;
        match &receipt.selection {
            exact_kernel::RegionSelection::Pending(key) if *key == region.binding().pending => {
                let frame =
                    self.paint_selected(scene, viewport, Some(region.binding().content), None)?;
                self.region_picture = None;
                self.region_frame = Some(region::Published {
                    incarnation: region.incarnation().clone(),
                    selection: None,
                });
                Ok(frame)
            }
            exact_kernel::RegionSelection::Pending(_) => {
                Err("content region placeholder identity mismatch".into())
            }
            exact_kernel::RegionSelection::Accepted(publication) => {
                let picture = if receipt.current {
                    // A flat native paint/hit snapshot, never an app/layout
                    // graph. Only bounded action scalars are copied; paragraph
                    // UTF-8 and cold text lookup remain outside this path.
                    region::Picture::capture(
                        self,
                        scene,
                        offsets,
                        region,
                        publication,
                        collection_limits,
                        actions,
                    )?
                } else {
                    self.region_picture
                        .as_ref()
                        .filter(|p| p.belongs_to(region) && p.matches_scale(self.scale))
                        .cloned()
                        .ok_or("retained content has no matching native picture")?
                };
                // Validate source, project once, and preflight every prepared
                // text query before backend.begin or any shell/content emission.
                let replay = region::Replay::prepare(
                    &picture,
                    scene,
                    offsets,
                    receipt.origin,
                    region.binding().content,
                    viewport,
                    self.scale,
                    actions,
                )?;
                let frame = self.paint_selected(
                    scene,
                    viewport,
                    Some(region.binding().pending),
                    Some(&replay),
                )?;
                self.region_frame = Some(region::Published {
                    incarnation: region.incarnation().clone(),
                    selection: Some((picture.publication().clone(), receipt.origin)),
                });
                self.region_picture = Some(picture);
                Ok(frame)
            }
        }
    }

    fn paint_selected_for(
        &mut self,
        scene: &Scene<'_>,
        viewport: (f32, f32),
        skip: Option<exact_kernel::NodeKey>,
        replay: Option<&region::Replay<'_>>,
        target: FrameTarget,
    ) -> Result<Frame<Option<Arc<Pixmap>>>, String> {
        debug_assert!(
            scene.kernel.restated_is_empty(),
            "viewport translate restates must be drained before paint"
        );
        #[cfg(target_os = "macos")]
        let _trace = exact_ink::device::apple::Trace::new(c"paint walk");
        let started = std::time::Instant::now();
        self.viewport = viewport;
        let frame_background = page_color(self.dark);
        self.backend.page(frame_background);
        let partial = if let Some(previous) = self.damage.pixels.as_ref().filter(|_| {
            self.output.rotation == exact_ink::Rotation::R0
                && !self.damage.next.is_empty()
                && self.top_surface.is_none()
                && (!self.scrollbars.enabled || self.split.is_some())
        }) {
            self.backend.begin_damage(
                viewport.0,
                viewport.1,
                self.scale,
                previous,
                &self.damage.next,
            )
        } else {
            self.backend.begin(viewport.0, viewport.1, self.scale);
            false
        };
        if partial {
            self.damage.last = self.damage.next.clone();
        } else {
            self.damage.last.clear();
        }
        self.damage.next.clear();
        self.damage.unsupported = false;
        if self.paint_epoch != Some(scene.kernel.epoch()) {
            self.warned
                .retain(|key| scene.kernel.node_by_key(*key).is_some());
            self.markers.clear();
            self.refresh_ranks(scene.kernel);
            self.order_shared(scene);
            #[cfg(test)]
            {
                self.rank_passes += 1;
            }
            self.paint_epoch = Some(scene.kernel.epoch());
        }
        self.drop_unrendered_flights(scene);
        self.backend.shared_frame(&self.shared);
        let mut walk = Walk {
            scene,
            frame_dark: self.dark,
            frame_background,
            scrollbar_cover: self.scrollbars.enabled,
            scroll_grids: grid::page_scroll_grid(self.grid()),
            hit_space: None,
            played: Default::default(),
            field_clip: None,
            in_drag_transform: false,
            boxes: Vec::with_capacity(self.boxes_hint),
            text: BTreeMap::new(),
            fields: HashMap::new(),
            inline: HashMap::new(),
            skip,
            replay,
            ranks: self.ranks.clone(),
            reveal: None,
            alerts: self.alerts.iter().map(|a| a.key).collect(),
            dialog: None,
            fixed: Default::default(),
            native_passes: Default::default(),
            discard_players: false,
            inherited: None,
            sampled_filter: None,
            sampled_clip: None,
        };
        walk.fixed.push_viewport();
        let old_bars = std::mem::take(&mut self.scrollbars.bars);
        self.held_media(scene.kernel);
        self.invalidate_ghost_rows(scene.kernel);
        self.rows_begin(&walk);
        let kept = self.kept_places(&walk, None, scene.roots);
        let page = self.drawn_scroll(scene.page);
        let space = Transform::from_translate(-page.0 as f32, -page.1 as f32);
        let last = self.stage_after(scene.roots);
        for (at, root) in scene.roots.iter().enumerate() {
            self.replay_kept(&walk, &kept, at, space);
            self.node(&mut walk, *root, Transform::identity(), page, None);
            self.paint_stage(&mut walk, *root, Some(*root) == last);
        }
        self.replay_kept(&walk, &kept, scene.roots.len(), space);
        self.flush_fixed(&mut walk);
        self.paint_sheets(&mut walk);
        let top = self.top_layer_split(scene.menu.as_ref());
        self.paint_alerts(&mut walk, top, false);
        let ghost_above = top.is_some_and(|(top_serial, manual_surface)| {
            self.alerts
                .iter()
                .any(|a| a.serial > top_serial && (a.above_surface || manual_surface))
        });
        if !ghost_above {
            self.paint_ghost(&mut walk);
        }
        self.window_fade(&mut walk, page, last, target != FrameTarget::Geometry);
        if let Some(menu) = &scene.menu {
            self.menu(menu);
        }
        self.paint_top_surface(viewport);
        self.paint_alerts(&mut walk, top, true);
        if ghost_above {
            self.paint_ghost(&mut walk);
        }
        self.finish_native_passes(&mut walk);
        self.rows_end();
        if let Some((px, py)) = scene.pointer {
            self.backend.pointer(px, py);
        }
        self.boxes_hint = walk.boxes.len();
        #[cfg(target_os = "macos")]
        drop(_trace);
        let finished = self
            .output
            .finish(self.backend.as_mut(), target)
            .and_then(|pixels| {
                if target == FrameTarget::Pixels && pixels.is_none() {
                    Err("paint backend returned no pixels for capture".into())
                } else {
                    Ok(pixels)
                }
            });
        if self.backend.name() == "cpu" {
            self.cpu_ms = Some(started.elapsed().as_secs_f64() * 1000.);
        }
        // Publication is the ownership boundary. On Err the previous accepted
        // set remains intact; candidate leases simply unwind with `walk`.
        self.motion_painted(scene.kernel);
        if finished.is_ok() {
            self.accepted_text = Rc::new(walk.text);
            self.field_text = walk.fields;
            self.inline_text = walk.inline;
        } else {
            self.scrollbars.bars = old_bars;
            self.discard_rows();
            drop(walk.text);
        }
        // Pending measurements end with every paint attempt, including failure.
        self.text.borrow_mut().finish_text_frame();
        let pixmap = finished?.map(Arc::new);
        self.damage.pixels = pixmap.clone().filter(|_| {
            self.output.rotation == exact_ink::Rotation::R0
                && (self.split.is_some()
                    || self
                        .accepted_text
                        .values()
                        .any(|p| !p.fragments().is_empty()))
        });
        self.damage.dark = self.dark;
        self.damage.scrollbars = self.scrollbars.ink();
        self.damage.focus_ink = damage::field_focus_ink(scene.kernel, scene.focus);
        Ok(Frame {
            pixmap,
            boxes: walk.boxes,
        })
    }

    fn node_content(
        &mut self,
        walk: &mut Walk<'_, '_>,
        id: ViewId,
        ts: Transform,
        offset: PaintOffset,
        clip_rect: Option<Rect4>,
    ) {
        let ghosted = self.ghost_walks_wrapper(walk, id) && walk.reveal != Some(id);
        let separate = self.apart_pass_roots.contains(&id);
        if separate {
            self.note_native_pass(walk, id, false);
        }
        self.with_discarded_players(walk, ghosted || separate, |painter, walk| {
            painter.node_content_inner(walk, id, ts, offset, clip_rect);
        });
    }

    fn node_content_inner(
        &mut self,
        walk: &mut Walk<'_, '_>,
        id: ViewId,
        ts: Transform,
        offset: PaintOffset,
        clip_rect: Option<Rect4>,
    ) {
        if self.placed(walk, id, ts, offset, clip_rect) {
            self.row_refuse();
            return;
        }
        if let Some(replay) = walk.replay.filter(|r| {
            walk.scene
                .kernel
                .node(id)
                .is_some_and(|n| n.key == r.content)
        }) {
            replay.paint(self, walk, ts, offset, clip_rect);
            return;
        }
        let Some(node) = walk.scene.kernel.node(id) else {
            return;
        };
        // An SVG element is its `svg`'s content, painted there (LLP 1055 D4).
        if walk.skip == Some(node.key) || node.node_type.is_svg_element() {
            return;
        }
        if walk.draws_alert_elsewhere(&node) || node.is_inline_run() {
            return;
        }
        if self.unpainted_if_hidden(walk, &node) || self.paint_fixed_enter(walk, &node) {
            return;
        }
        // A ghost reveals the wrapper's inherited visibility (LLP 1094).
        let mut p = (walk.scene.presented)(id);
        let (visible, pointer_events, _accent, saved_inherited) = visibility::Inherited::enter(
            &mut walk.inherited,
            walk.scene.kernel,
            walk.scene.presented,
            &node,
            p.visibility,
            walk.reveal,
        );
        if self.paint_leaf_view(
            walk,
            &node,
            &p,
            visible,
            pointer_events,
            ts,
            offset,
            clip_rect,
        ) {
            walk.inherited = saved_inherited;
            return;
        }
        self.symbol_effect(&node, &mut p);
        self.owner_canvas(walk, &node, &p, ts, offset);
        self.row_node(walk, &node, &p);
        // @ref LLP 1077 D8 — turned or moved in space: painted apart, warped.
        if self.spatial(walk, &node, &p, ts, offset, clip_rect) {
            self.row_refuse();
            self.damage.unsupported = true;
            walk.inherited = saved_inherited;
            return;
        }
        let flat = self.flatten == Some(id);
        let transformed = grid::leaves_grid(&node, &p);
        let rect = self.node_rect(&node, offset, &p);
        let (x, y, w, h) = rect;
        let surface = p.surface(rect);
        // Damage ignores shadows outside the box (LLP 1043.000 §3 D7).
        self.damage.unsupported |= p.moves()
            || p.dark.is_some_and(|dark| dark != self.dark)
            || p.opacity != 1.0
            || node.node_type == NodeType::Image
            || !node.style.box_shadow.0.is_empty()
            // A backdrop reads what is under it, beyond any damage.
            || !node.style.backdrop_filter.is_none()
            || self.material_note(&node)
            || !p.colors.is_empty()
            // A reach paints past the box, where damage does not look (LLP 1123 D13, D14)
            || p.claimed();
        let (basis, origin) = p.reference_box(&node, rect);
        let prev_hit_space = walk.hit_space;
        let prev_played = walk.played.save();
        let (hit_parent, hit_clip) = prev_hit_space.unwrap_or((ts, clip_rect));
        let mut hit_p = p;
        hit_p.press_translate = [0.; 4];
        let (layer, ts, hit_ts, prev_drag, singular) = self.enter_box_layer(
            walk, id, node.key, &p, &hit_p, basis, origin, ts, hit_parent, flat,
        );
        let hit_clip = if singular {
            Some((0., 0., 0., 0.))
        } else {
            hit_clip
        };
        walk.hit_space = (hit_ts != ts || hit_clip != clip_rect || walk.played.active())
            .then_some((hit_ts, hit_clip));
        let scrolls = {
            let (ox, oy) = effective_overflow(&node);
            ox != Overflow::Visible || oy != Overflow::Visible
        };
        let hit_start = walk.boxes.len();
        walk.boxes.push(PaintedBox {
            baseline: None,
            text_origin: None,
            editing: None,
            editing_fit: None,
            rounded_border: None,
            shape_clips: Vec::new(),
            id,
            pointer_hit: !singular
                && pointer_events != exact_kernel::PointerEvents::None
                && visible,
            visible,
            masked: false,
            hit_slop: fragments::node_hit_slop(walk.scene.kernel, &node),
            is_svg: node.node_type == NodeType::Svg,
            projective: None,
            affine: Some((
                if walk.in_drag_transform { hit_ts } else { ts },
                (x, y, w, h),
            )),
            // A reaching box takes the hits in its reached frame, snapped outward as it is painted; what reads its
            // geometry keeps its laid-out box
            hit: (walk.hit_space.is_some() || p.claimed()).then(|| {
                let reached = p.port_reached(grid::outward(
                    p.reached((x, y, w, h)),
                    p.reach,
                    ts,
                    self.scale,
                ));
                Box::new(presented::HitGeometry {
                    shape_clips: Vec::new(),
                    rect: bbox(hit_ts, reached),
                    clip: hit_clip,
                    affine: Some((hit_ts, reached)),
                    projective: None,
                    played: walk.played.snapshot(reached),
                })
            }),
            unpress: (p.press != 1.).then(|| {
                let mut base = hit_p;
                base.press = 1.;
                base.press_translate = [0.; 4];
                Box::new(
                    space::inverse_affine(hit_p.transform(basis, origin))
                        .map(|inverse| inverse.pre_concat(base.transform(basis, origin)))
                        .unwrap_or_default(),
                )
            }),
            rect: bbox(
                if walk.in_drag_transform { hit_ts } else { ts },
                (x, y, w, h),
            ),
            clip: if walk.in_drag_transform {
                hit_clip
            } else {
                clip_rect
            },
            scroll: scrolls.then(|| walk.scene.scroll.get(&id).copied().unwrap_or((0.0, 0.0))),
            claim: p.scroll.map(Box::new),
        });
        let opacity = if layer.opacity() {
            1.0
        } else {
            p.opacity.clamp(0.0, 1.0)
        };
        // A transparent or singular subtree still records `frame()` geometry without drawing.
        let drawn = (opacity <= 0.0 || singular).then(|| {
            let b = layer::Unpainted::boxed(false, self.backend.supports_layers());
            self.replace_picture_backend(walk.scene.kernel, b)
        });
        if drawn.is_none() && opacity < 1.0 {
            self.backend.push_opacity(opacity);
        }
        let previous = self.dark;
        self.dark = p.dark.unwrap_or(previous);
        // @ref LLP 1077 D2 — the mask is the border box's gradient's alpha.
        let mask = gradient::Captured::mask(node.style, self.dark).map(|m| m.place(rect));
        if mask.is_some() {
            self.backend.push_mask(&Shape::rect(rect), ts);
        }
        // @ref LLP 1043.000 §3 D7 — polygon demo ink and exclusion share an outline.
        let (sx, sy, sw, sh) = surface;
        let css = match walk.take_sampled_clip(id) {
            Some(Some(moving)) => std::borrow::Cow::Owned(moving.resolved(sw, sh).into_owned()),
            Some(None) => node.style.rare.clip_path.resolved(sw, sh),
            None => shape::shown_clip(walk.scene, &node, sw, sh),
        };
        let clip_ts = ts.pre_translate(sx, sy);
        // A clip that draws no area clips the whole box (CSS Masking 1 §5); anchor probes still walk it.
        let hidden = !self.unculled_geometry && css.draws_nothing();
        let path_clip = !hidden && css.has_path() && self.backend.push_css_clip(&css, clip_ts);
        let pushed_block = walk.fixed.push_block(
            walk.scene.kernel,
            &node,
            ts,
            offset,
            clip_rect,
            walk.hit_space,
            walk.field_clip,
        );
        let bars_start = self.scrollbars.bars.len();
        if hidden {
            self.unpainted(walk, &node);
        } else {
            self.without_grid(transformed, |painter| {
                painter.box_content(walk, &node, rect, ts, offset, clip_rect, &p);
            });
        }
        if pushed_block {
            self.flush_fixed(walk);
        }
        walk.played.clip_css(
            &mut walk.boxes[hit_start..],
            &css,
            clip_ts,
            hit_ts,
            (sx, sy),
        );
        self.dark = previous;
        if path_clip {
            self.backend.pop_clip();
        }
        if let Some(mask) = &mask {
            walk.boxes[hit_start..]
                .iter_mut()
                .for_each(|b| b.masked = true);
            self.backend.pop_mask(&Shape::rect(rect), mask, ts);
        }
        self.finish_box_draw(walk, drawn, opacity, singular, hit_start, bars_start);
        self.layer_close(layer);
        walk.played.restore(prev_played);
        walk.hit_space = prev_hit_space;
        walk.in_drag_transform = prev_drag;
        walk.sampled_filter = None;
        walk.sampled_clip = None;
        walk.inherited = saved_inherited;
    }

    #[allow(clippy::too_many_arguments)]
    fn content(
        &mut self,
        walk: &mut Walk<'_, '_>,
        node: &NodeRef<'_>,
        rect: Rect4,
        ts: Transform,
        offset: PaintOffset,
        clip_rect: Option<Rect4>,
        shown: &Presented,
    ) {
        let owner = walk.boxes.len() - 1;
        let paints_self = walk.inherited.filter(|i| i.node == node.id).map_or_else(
            || {
                visibility::paints_with(
                    walk.scene.kernel,
                    walk.scene.presented,
                    node.id,
                    walk.reveal,
                )
            },
            |i| i.visible,
        );
        // States follow motion (LLP 1061 D7, LLP 1121 D8).
        let mut paint = BoxPaint::capture(node, walk.scene.kernel, self.dark)
            .field_sheet(node, self.dark)
            .presented(&shown.colors)
            .states_in(walk, node, shown, self.dark)
            .grouped(walk, node.id, self.dark);
        if let Some(color) = split::row_background(self.split.as_ref(), node, self.dark) {
            paint.background = color;
        }
        let owner_canvas = self.suppresses_owner_background(walk.scene.kernel, node);
        if self.stage.bare(node) || owner_canvas {
            paint.background = [0; 4];
        }
        self.clipped = Some((node.id, paint.background));
        let mut geometry = paint.geometry(rect);
        // @ref LLP 1063 — a layout transition's size is the surface's alone, as a reach is (LLP 1123 D13).
        let mut surface = match grid::outward(
            shown.reached(shown.surface(rect)),
            shown.reach,
            ts,
            self.scale,
        ) {
            same if same == rect => geometry,
            other => paint.geometry(other),
        };
        self.flight_geometry(node, &mut geometry);
        self.flight_geometry(node, &mut surface);
        // A text node still walks its runs so a visible inline paints.
        if paints_self {
            // A colour-only extension or D3 owner canvas stands in for the band's bleed (LLP 1123 D3, D13)
            surface.bleed = match shown.extension == [0.0; 4] && !owner_canvas {
                true => self.bleed(walk.scene.kernel, node.id, &surface.outer, ts),
                false => [0.0; 4],
            };
            self.row_box_reach(&paint.shadows, surface.outer.rect, geometry.outer.rect, ts);
            paint.paint_field(node, self.backend.as_mut(), &surface, ts);
            let kernel = walk.scene.kernel;
            self.extension_strip(
                kernel,
                node,
                shown,
                paint.background,
                surface.outer.rect,
                rect,
                ts,
            );
            self.column_rules(walk.scene.kernel, node, rect, ts);
            self.prose_marker(walk, node, rect, ts);
            let (dark, feedback) = (
                self.dark,
                (self.feedback.0, self.presses(node.id).then_some(node.id)),
            );
            let kernel = walk.scene.kernel;
            neutral::row(
                self.backend.as_mut(),
                kernel,
                node,
                &surface.outer,
                ts,
                dark,
                feedback,
            );
            let focused = walk.scene.focus == Some(node.id);
            self.pressable(walk.scene.kernel, node, &surface.outer, focused, shown, ts);
        }
        let (outer, content) = (geometry.outer, geometry.content);
        // Clipped by this box when its overflow is not visible: its children,
        // and a text's own lines (CSS Overflow 3 §3).
        let (ox, oy) = effective_overflow(node);
        // `clip` clips without being a scroll container (CSS Overflow 3 §3).
        let scrolls = !matches!(ox, Overflow::Visible | Overflow::Clip)
            || !matches!(oy, Overflow::Visible | Overflow::Clip);
        let (sx, sy) = if scrolls {
            let scroll = walk.scene.scroll.get(&node.id).copied().unwrap_or_default();
            grid::scroll_offset(scroll, self.grid())
        } else {
            (0.0, 0.0)
        };
        let child_offset = (offset.0 + sx, offset.1 + sy);
        // A claimed scroller's scrollport reaches with it; its decoration keeps its box (LLP 1123 D13)
        let port = Shape {
            rect: shown.port_reached(surface.outer.rect),
            ..surface.outer
        };
        let clip = field::overflow_clip(&port, paint.widths, (ox, oy));
        let mut cover = (surface.outer, None);
        match node.node_type {
            NodeType::Video
                if native::is_audio(node)
                    && (!paints_self || content.2 <= 0.0 || content.3 <= 0.0) =>
            {
                self.record_boxless_audio(node);
            }
            NodeType::Text => {
                let origin = grid::paint_origin((node.frame.x, node.frame.y), child_offset);
                walk.boxes[owner].text_origin = Some(origin);
                let placement = fragments::TextPlacement {
                    rect,
                    origin,
                    scroll: (sx as f32, sy as f32),
                    transform: ts,
                };
                let clips = (clip.as_ref(), clip_rect);
                let baseline = self.text_node(walk, node, &paint, &geometry, placement, clips);
                walk.boxes[owner].baseline = baseline;
            }
            NodeType::NativeView if !paints_self => self.held_module(walk.scene.kernel, node),
            // The rest is this element's own paint (its picture, field, or control).
            _ if !paints_self => {}
            // @ref LLP 1056 D7 — a 2D canvas's kept bitmap fills its content box.
            NodeType::Canvas => {
                self.row_refuse();
                let clips = [geometry.content_edge()];
                if self.window_canvas == Some(node.id) {
                    self.backend.split_window_canvas(content, &clips, ts);
                } else if let Some(c) = self.canvases.get(&node.id) {
                    if let Some(rect) = object_fit(
                        (c.pixels.width(), c.pixels.height()),
                        node.style.object_fit,
                        &node.style.object_position,
                        content,
                        &walk.scene.kernel.env_of(node.id),
                    ) {
                        self.backend
                            .canvas_frame(&c.pixels, c.update, rect, &clips, ts);
                    }
                } else {
                    self.native(walk, node, &clips[0], ts);
                }
            }
            NodeType::Image => {
                self.row_image(node.id, walk.scene.images.get(&node.id));
                if node
                    .props
                    .str(exact_kernel::PropId::ImageSource)
                    .is_some_and(crate::image::is_symbol)
                {
                    // Its `color` as presented, through a transition or a press (LLP 1081
                    // stage 2), unless the platform's sheet tinted it: a grouped row's leading
                    // symbol and its chevron, as UIKit tints a list cell's image.
                    let sheet = node.style.mask.has(StyleId::TintColor)
                        && !node.style.written.has(StyleId::TintColor);
                    let ink = if sheet {
                        image_tint(node, shown, self.dark)
                    } else {
                        presented_color(walk, node, self.dark)
                    };
                    self.symbol(
                        node,
                        geometry.content_edge(),
                        ink,
                        ts,
                        &walk.scene.kernel.env_of(node.id),
                    );
                } else {
                    let edge = geometry.content_edge();
                    self.row_slot(node.id, content, edge, ts);
                    self.backend.slot_begin(node.id);
                    self.picture(walk, node, content, edge, ts);
                    self.backend.slot_end();
                }
            }
            // Its container, then its text and caret, or the shell's own
            // field in their place (`field.rs`).
            NodeType::TextInput => {
                let editing = self.field_content_rect(node, &paint, offset);
                walk.boxes[owner].editing = Some(editing);
                walk.boxes[owner].editing_fit = Some(Box::new(
                    self.field_editing_fit(walk, node, &paint, offset, ts),
                ));
                self.text_input(
                    walk,
                    node,
                    rect,
                    surface.outer.rect,
                    content,
                    editing,
                    &outer,
                    ts,
                );
            }
            NodeType::Svg => self.svg(walk, node, paint.content_shape(&geometry), ts),
            // @ref LLP 1042.001 D5 — the poster under the picture, until
            // its source's first frame.
            NodeType::Video => {
                let edge = geometry.content_edge();
                if !self.poster_hidden(node) {
                    self.row_image(node.id, walk.scene.images.get(&node.id));
                    self.picture(walk, node, content, edge, ts);
                }
                self.native(walk, node, &edge, ts)
            }
            NodeType::WebView | NodeType::NativeView => {
                self.native(walk, node, &geometry.content_edge(), ts)
            }
            NodeType::Control if node.props.str(PropId::Type) == Some("select") => {
                let label =
                    control::select_label(walk.scene.kernel, node, walk.scene.chosen.get(&node.id));
                let label = label.as_deref().unwrap_or("");
                if let Some(c) =
                    self.paint_field_cover(walk, node, content, &paint, &surface, ts, label, true)
                {
                    cover = c;
                }
            }
            // @ref LLP 1069.001 D7 — a date control is a field showing its
            // value (`control::date_text`); `type` sets it.
            NodeType::Control
                if matches!(
                    node.props.str(PropId::Type),
                    Some("date" | "time" | "datetime-local")
                ) =>
            {
                let shown =
                    control::date_text(node, walk.scene.chosen.get(&node.id), self.dates.as_ref());
                if let Some(c) =
                    self.paint_field_cover(walk, node, content, &paint, &surface, ts, &shown, false)
                {
                    cover = c;
                }
            }
            NodeType::Control if node.props.str(PropId::Type) == Some("range") => {
                self.range_control(node, content, ts, walk.scene.chosen.get(&node.id))
            }
            NodeType::Control if node.props.str(PropId::Type) == Some("progress") => {
                if node.props.get(PropId::Value).is_some() {
                    control::progress_bar(self.backend.as_mut(), node, content, ts, self.dark)
                } else {
                    control::progress(self.backend.as_mut(), node, content, ts, self.dark)
                }
            }
            NodeType::Control if node.props.str(PropId::Type) == Some("button") => {
                let face = walk.scene.kernel.press_face(node.id).unwrap_or_default();
                let rows = walk
                    .scene
                    .kernel
                    .button_face_style(node.id)
                    .expect("button");
                cover.0 = self.button_control(node, surface.outer.rect, ts, &face, &rows, walk);
            }
            NodeType::Control
                if look::neutral() && node.props.str(PropId::Type) == Some("file") =>
            {
                self.file_control(node, content, ts);
            }
            NodeType::Control => self.mark_control(walk, node, content, ts),
            _ => {}
        }
        if walk.scrollbar_cover {
            walk.boxes[owner].rounded_border =
                Shape::cover_outline(cover.0, cover.1, surface.outer.rect);
        }
        // Children, moved by this box's scroll offset when it scrolls.
        if !walk.played.active() {
            if let Some((hit_ts, hit_clip)) = walk.hit_space.as_mut() {
                if let Some(clip) = &clip {
                    let own = bbox(*hit_ts, clip.rect);
                    *hit_clip = Some(hit_clip.map_or(own, |c| intersect(c, own)));
                }
            }
        }
        let clips = clip.is_some();
        let mut child_rect = clip_rect;
        if let Some(clip) = &clip {
            self.backend.push_clip(clip, ts);
            let own = bbox(ts, clip.rect);
            child_rect = Some(match clip_rect {
                Some(c) => intersect(c, own),
                None => own,
            });
        }
        if scrolls {
            walk.scroll_grids.push((node.id, self.grid()));
        }
        if paints_self {
            self.alert_title(walk, node, ts, child_offset);
        }
        let prev_field_clip = walk.field_clip;
        let child_field_clip =
            self.child_field_clip(walk, node, paint.widths, shown, ox, offset, ts);
        let pushed_cb = walk.fixed.enter_children(
            node,
            clips,
            ts,
            child_offset,
            child_rect,
            walk.hit_space,
            child_field_clip,
        );
        walk.field_clip = child_field_clip;
        let child_start = walk.boxes.len();
        self.children(walk, node, ts, child_offset, child_rect);
        if pushed_cb {
            self.flush_fixed(walk);
        }
        walk.field_clip = prev_field_clip;
        if clips {
            walk.fixed.pop_clip();
        }
        if scrolls {
            walk.scroll_grids.pop();
        }
        if let Some(clip) = &clip {
            walk.played.clip_overflow(
                &mut walk.boxes[child_start..],
                clip,
                ts,
                walk.hit_space.map_or(ts, |(ts, _)| ts),
            );
        }
        if clips {
            self.backend.pop_clip();
        }
        if paints_self {
            self.node_ring(walk, node, &outer, ts);
        }
        // @ref LLP 1075.003.000.001 §2.2.1 — a hatch's overlay: over the
        // node's own paint and its descendants, clipped to its border box.
        if let Some(pixels) = self.overlays.get(&node.id).cloned() {
            self.row_refuse();
            self.damage.unsupported = true;
            let clips = [Shape::rect(rect), surface.outer];
            self.backend.canvas(&pixels, rect, &clips, ts);
        }
        self.hosted_view(node, rect, ts);
        self.paint_scrollbars(walk, node, owner, (ox, oy));
    }
}

pub use prose::text_spec;
pub use space::object_fit;

pub use field::effective_overflow;

/// A scroll container's content extent in padding-box coordinates.
pub fn content_size(node: &NodeRef<'_>, kernel: &Kernel) -> (f32, f32) {
    space::content_size_for(node, kernel)
}

/// A kernel color's channels.
pub fn rgba(c: exact_kernel::Color) -> [u8; 4] {
    [c.r(), c.g(), c.b(), c.a()]
}

/// The bounding box of a rectangle under a transform.
pub fn bbox(ts: Transform, r: Rect4) -> Rect4 {
    space::bbox(ts, r)
}
pub(crate) use space::intersect;

#[cfg(test)]
mod inline_image_tests;
#[cfg(test)]
mod paragraph_tests;
