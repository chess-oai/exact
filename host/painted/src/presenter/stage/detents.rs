//! Sheet detent parsing, content-height ceiling resolution (LLP 1075.003 §9.11, §9.13) and the blocks each sheet lays
//! its routes out in.

use super::*;
use crate::paint::look::over;
use exact_kernel::{FitLimits, PropId};

/// The room a sheet's drag handle takes at its top, points: Material's
/// handle, 4 tall with 22 above and below.
pub const SHEET_HANDLE: f32 = 48.0;
pub(crate) fn sheet_handle(route: &exact_kernel::NodeRef<'_>) -> f32 {
    if route.props.str(PropId::NavigationGrabber) == Some("hidden") {
        0.0
    } else {
        SHEET_HANDLE
    }
}
/// Whether a `navigationPresentation="modal"` route opts into running its
/// sheet surface behind the status bar to `y = 0` (LLP 1115.001 D10).
/// Popover routes adapted to a sheet never opt in here: their
/// `navigationFullSizeContent` belongs to macOS `NSPopover.hasFullSizeContent`.
pub(crate) fn sheet_full_size(route: &exact_kernel::NodeRef<'_>) -> bool {
    route.props.presentation() == Some(exact_kernel::props::Presentation::Sheet)
        && route.props.str(PropId::NavigationFullSizeContent) == Some("true")
}

/// Effective detent specification for a sheet route: `navigationSizing="fitted"` resolves to
/// `"fit-content"` (refusing explicit `navigationDetent` stops, LLP 1123 D7).
pub(crate) fn sheet_detent<'a>(route: &'a exact_kernel::NodeRef<'_>) -> Option<&'a str> {
    if route.props.str(PropId::NavigationSizing) == Some("fitted") {
        Some("fit-content")
    } else {
        route.props.str(PropId::NavigationDetent)
    }
}
/// The laid-out height of a sheet's `HostBlock`: its current visible height
/// (`viewport_h - top`), clamped to `[shortest, tallest]` so pinned footers
/// and scroll bounds fit at lower detents (matching iOS `UISheetPresentationController`;
/// LLP 1115.001 D10, expo/exact#2359) without relayout while sliding below
/// the shortest detent during entrance or dismissal.
pub(super) fn sheet_layout_height(viewport_h: f32, top: f32, heights: &[f32]) -> f32 {
    let shortest = heights[0];
    let tallest = heights[heights.len() - 1];
    (viewport_h - top).clamp(shortest, tallest)
}

/// Material 3's default top corner radius for modal bottom sheets.
pub(super) const SHEET_CORNER: f32 = 28.0;

/// Corner radii `[tl, tr, br, bl]` for a Material 3 modal bottom sheet:
/// `[default_corner, default_corner, 0, 0]` (`28` normally, `0` when a
/// full-width `navigationFullSizeContent="true"` sheet rests flush at `y = 0`),
/// or the modal route's authored top corner `border-radius` when written
/// (matching iOS `ModalIOS.cornerRadius`).
pub(super) fn sheet_corners(
    kernel: &exact_kernel::Kernel,
    modal: Option<exact_kernel::NodeRef<'_>>,
    width: f32,
    height: f32,
    default_corner: f32,
) -> [f32; 4] {
    let Some(node) = modal else {
        return [default_corner, default_corner, 0.0, 0.0];
    };
    let wrote_tl = node
        .style
        .written
        .has(exact_kernel::StyleId::BorderRadiusTopLeft);
    let wrote_tr = node
        .style
        .written
        .has(exact_kernel::StyleId::BorderRadiusTopRight);
    if !wrote_tl && !wrote_tr {
        return [default_corner, default_corner, 0.0, 0.0];
    }
    let env = kernel.env_of(node.id);
    let resolved = crate::paint::border::resolve_radii(
        [
            node.style.border_radius_top_left.clone(),
            node.style.border_radius_top_right.clone(),
            exact_kernel::Dimension::Points(0.0),
            exact_kernel::Dimension::Points(0.0),
        ]
        .map(|d| d.resolve(&env)),
        &env,
        width,
        height,
    );
    [
        if wrote_tl {
            resolved[0].0
        } else {
            default_corner
        },
        if wrote_tr {
            resolved[1].0
        } else {
            default_corner
        },
        0.0,
        0.0,
    ]
}

/// Material 3's widest sheet.
const SHEET_MAX_WIDTH: f32 = 640.0;
/// A centered Material sheet's left margin and width in the page.
pub(crate) fn sheet_span(page_width: f32) -> (f32, f32) {
    let width = page_width.min(SHEET_MAX_WIDTH);
    ((page_width - width) / 2.0, width)
}

/// What a sheet's fit read (`Presenter::fit_inputs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FitInputs(u64);

/// A sheet's fitted value as its last fit left it: the value it publishes, the uncapped value whose stops a terminal
/// `fit-content` keeps (LLP 1123 D7), and the inputs it was resolved under.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Fitted {
    pub(super) inputs: FitInputs,
    pub(super) value: f32,
    pub(super) natural: f32,
}

/// Whether `detent` names `fit-content`.
pub(super) fn fits(detent: Option<&str>) -> bool {
    detent.is_some_and(|d| d.split_whitespace().any(|w| w == "fit-content"))
}

/// Resolve `detent` into ascending `(alias_words, height)` stops plus any
/// preceding stop words omitted because a terminal `fit-content` ceiling lay at
/// or below them. `natural_tallest` / `natural_foot` / `natural_fit` exclude
/// keyboard shrinkage and IME lift so opening the keyboard on a short sheet
/// never introduces a spurious stop; `tallest` / `foot` / `display_fit` produce
/// the rendered heights. Stops that tie within 0.5 dp share one entry keeping
/// every collapsed word so initial/resting-stop lookup stays exact.
pub(super) fn resolve_stops(
    detent: Option<&str>,
    tallest: f32,
    foot: f32,
    natural_tallest: f32,
    natural_foot: f32,
    natural_fit: f32,
    display_fit: f32,
) -> (Vec<(Vec<String>, f32)>, Vec<String>) {
    #[derive(Clone, Copy, PartialEq)]
    enum Kind {
        Points,
        Share,
        Content,
        Large,
    }
    let mut kept: Vec<(&str, Kind, f32)> = Vec::new();
    for word in detent.unwrap_or("large").split_whitespace() {
        let parsed = match word {
            "large" => Some((Kind::Large, 100.0)),
            "medium" => Some((Kind::Share, 50.0)),
            "fit-content" => Some((Kind::Content, 0.0)),
            d => match d.strip_suffix('%') {
                Some(p) => p
                    .parse::<f32>()
                    .ok()
                    .filter(|p| p.is_finite() && *p > 0.0 && *p <= 100.0)
                    .map(|p| {
                        if p >= 100.0 {
                            (Kind::Large, 100.0)
                        } else {
                            (Kind::Share, p)
                        }
                    }),
                None => d
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .map(|v| (Kind::Points, v)),
            },
        };
        let Some((kind, raw)) = parsed else {
            continue;
        };
        let ok = match kept.last() {
            None => true,
            Some((_, last_kind, last_raw)) => match (*last_kind, kind) {
                (Kind::Large, _) => false,
                (Kind::Content, Kind::Large) => kept.len() == 1,
                (Kind::Content, _) => false,
                (_, Kind::Large | Kind::Content) => true,
                (a, b) => a == b && raw > *last_raw,
            },
        };
        if ok {
            kept.push((word, kind, raw));
        }
    }
    let cap = tallest.max(1.0);
    let nat_cap = natural_tallest.max(1.0);
    let nat_fit = natural_fit.clamp(1.0, nat_cap);
    let disp_fit = display_fit.clamp(1.0, cap);
    let resolve_in = |kind: Kind, raw: f32, max_h: f32, pad: f32, fit: f32| -> f32 {
        match kind {
            Kind::Large => max_h,
            Kind::Share => (max_h * raw / 100.0 + pad).clamp(1.0, max_h),
            Kind::Points => (raw + pad).clamp(1.0, max_h),
            Kind::Content => fit,
        }
    };
    let push_stop = |out: &mut Vec<(Vec<String>, f32)>, word: &str, h: f32| {
        if let Some(prev) = out.last_mut() {
            if (h - prev.1).abs() < 0.5 {
                prev.0.push(word.to_string());
                return;
            }
        }
        out.push((vec![word.to_string()], h));
    };
    let terminal_fit = kept.len() > 1 && kept.last().is_some_and(|(_, k, _)| *k == Kind::Content);
    let mut out: Vec<(Vec<String>, f32)> = Vec::new();
    let mut dropped: Vec<String> = Vec::new();
    if terminal_fit {
        for &(word, kind, raw) in &kept[..kept.len() - 1] {
            let nat_h = resolve_in(kind, raw, nat_cap, natural_foot, nat_fit);
            if nat_h < nat_fit - 0.5 {
                let disp_h = resolve_in(kind, raw, cap, foot, disp_fit);
                push_stop(&mut out, word, disp_h);
            } else {
                dropped.push(word.to_string());
            }
        }
        push_stop(&mut out, "fit-content", disp_fit);
    } else {
        for &(word, kind, raw) in &kept {
            let h = resolve_in(kind, raw, cap, foot, disp_fit);
            push_stop(&mut out, word, h);
        }
    }
    if out.is_empty() {
        out.push((vec!["large".to_string()], cap));
    }
    (out, dropped)
}

/// Unobscured natural and displayed `fit-content` heights for a sheet.
pub(super) struct FitBounds {
    pub(super) natural_tallest: f32,
    pub(super) natural_foot: f32,
    pub(super) natural_fit: Option<f32>,
    pub(super) display_fit: Option<f32>,
}

/// Compute natural (unobscured) and displayed `fit-content` bounds, excluding
/// both `resizes-content` shrinkage and `overlays-content` IME lift when
/// comparing preceding stops against a terminal `fit-content` ceiling
/// (LLP 1075.003 §9.11).
#[allow(clippy::too_many_arguments)]
pub(super) fn fit_bounds(
    h: f32,
    tallest: f32,
    ceiling: f32,
    foot: f32,
    lift: f32,
    keyboard_height: f32,
    window_bottom: Option<(f32, f32)>,
    measured: Option<(f32, f32)>,
) -> FitBounds {
    let unobscured_h = h + (keyboard_height - lift).max(0.0);
    let natural_tallest = (unobscured_h - ceiling).max(1.0);
    let natural_foot = match window_bottom {
        Some((frame_top, bottom)) => (frame_top + unobscured_h - bottom)
            .max(0.0)
            .min(unobscured_h),
        None => foot,
    };
    FitBounds {
        natural_tallest,
        natural_foot,
        natural_fit: measured
            .map(|(_, natural)| (natural + natural_foot).clamp(1.0, natural_tallest)),
        display_fit: measured.map(|(value, _)| (value + foot.max(lift)).clamp(1.0, tallest)),
    }
}

/// What `place_sheets` checks to know whether sheet owner updates need re-staging:
/// keyed on what the update reads (route, modal, span, height, drawn top, `SheetSample`
/// fingerprint and keyboard policy), not unrelated layout passes (`passes.1`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct StagedSheet {
    route: ViewId,
    modal: NodeKey,
    span: (u32, u32),
    height: u32,
    top: u32,
    scale: u32,
    sample: u64,
    policy: Option<exact_kernel::KeyboardPolicy>,
}

/// Resolved sheet stops plus word tables and `fit-content` index for `sync_stage`.
pub(super) struct SheetStops {
    pub(super) heights: Vec<f32>,
    pub(super) words: Vec<Vec<String>>,
    pub(super) dropped: Vec<String>,
    pub(super) fit_idx: Option<usize>,
    pub(super) fit_pair: Option<(f32, f32)>,
}

/// Resolve a sheet's stops and `fit-content` bookkeeping for one layout pass.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_sheet_stops(
    presents: bool,
    detent: Option<&str>,
    h: f32,
    tallest: f32,
    status: f32,
    foot: f32,
    lift: f32,
    keyboard_height: f32,
    window_bottom: Option<(f32, f32)>,
    measured: Option<(f32, f32)>,
) -> SheetStops {
    let bounds = fit_bounds(
        h,
        tallest,
        status,
        foot,
        lift,
        keyboard_height,
        window_bottom,
        measured,
    );
    let (stops, dropped) = if presents {
        resolve_stops(
            detent,
            tallest,
            foot,
            bounds.natural_tallest,
            bounds.natural_foot,
            bounds.natural_fit.unwrap_or(bounds.natural_tallest),
            bounds.display_fit.unwrap_or(tallest),
        )
    } else {
        (vec![(vec!["large".to_string()], h)], Vec::new())
    };
    let words: Vec<Vec<String>> = stops.iter().map(|(w, _)| w.clone()).collect();
    let heights: Vec<f32> = stops.iter().map(|(_, v)| *v).collect();
    let fit_idx = words
        .iter()
        .position(|ws| ws.iter().any(|w| w == "fit-content"));
    SheetStops {
        heights,
        words,
        dropped,
        fit_idx,
        fit_pair: bounds.natural_fit.zip(bounds.display_fit),
    }
}

/// Choose the initial resting detent index for a newly presented sheet.
pub(super) fn initial_rest(
    initial: Option<&str>,
    words: &[Vec<String>],
    dropped: &[String],
    fit_idx: Option<usize>,
    keyboard: bool,
) -> usize {
    let at = match initial.filter(|s| !s.is_empty()) {
        Some(word) => words
            .iter()
            .position(|ws| ws.iter().any(|w| w == word))
            .or_else(|| {
                dropped
                    .iter()
                    .any(|w| w == word)
                    .then_some(fit_idx)
                    .flatten()
            })
            .unwrap_or(0),
        None => 0,
    };
    match keyboard && fit_idx != Some(at) {
        true => words.len() - 1,
        false => at,
    }
}

/// Reconcile an existing sheet's active detent index when its stops, keyboard
/// state, or measured `fit-content` height changes.
pub(super) fn reconcile_index(
    current_at: usize,
    prev_words: Option<&Vec<String>>,
    words: &[Vec<String>],
    dropped: &[String],
    fit_idx: Option<usize>,
    keyboard: bool,
) -> usize {
    let was_fit = prev_words.is_some_and(|ws| ws.iter().any(|w| w == "fit-content"));
    if keyboard && !was_fit {
        words.len() - 1
    } else if was_fit {
        fit_idx.unwrap_or_else(|| current_at.min(words.len() - 1))
    } else if let Some(pws) = prev_words {
        words
            .iter()
            .position(|ws| ws.iter().any(|w| pws.iter().any(|p| p == w)))
            .or_else(|| {
                pws.iter()
                    .any(|p| dropped.iter().any(|d| d == p))
                    .then_some(fit_idx)
                    .flatten()
            })
            .unwrap_or_else(|| current_at.min(words.len() - 1))
    } else {
        current_at.min(words.len() - 1)
    }
}

impl<D: DataSource> Presenter<D> {
    /// The page's height, the status bar's room at its top and the
    /// system's bar's at its foot, points.
    pub(super) fn sheet_room(&self) -> (f32, f32, f32) {
        let h = self.viewport.1;
        match self.window() {
            Some(window) => {
                let frame = self.chrome().frame;
                let status = (window.bars[0].max(window.cutout[0]) - frame[1]).max(0.0);
                let bottom = window.size.1 - window.bars[2].max(window.cutout[2]);
                let foot = (frame[1] + frame[3] - bottom).max(0.0);
                (h, status.min(h), foot.min(h))
            }
            None => (h, 0.0, 0.0),
        }
    }

    /// A sheet's left edge and width.
    pub(super) fn sheet_span(&self) -> (f32, f32) {
        sheet_span(self.viewport.0)
    }

    /// Where the stage shows the sheet `modal` opened, its left edge and top
    /// in the page, points, while it shows one.
    pub(in crate::presenter) fn sheet_origin(&self, modal: NodeKey) -> Option<(f32, f32)> {
        let sheet = self.stage.sheets.iter().find(|s| s.modal == modal)?;
        Some((self.sheet_span().0, self.sheet_top_now(sheet)))
    }

    /// Where a route in the sheet `modal` has its block's origin in the page: the sheet's where the stage presents
    /// sheets, else the box the sheet's own route was laid out in, which a route pushed inside it takes.
    pub(in crate::presenter) fn sheet_block_origin(&self, modal: NodeKey) -> Option<(f32, f32)> {
        match self.stage_presents() {
            true => self.sheet_origin(modal),
            false => (self.host.kernel().node_by_key(modal))
                .map(|n| (n.frame.x - self.page.0, n.frame.y - self.page.1)),
        }
    }

    /// The window's top system-bar / cutout / overscan band in points.
    pub(in crate::presenter) fn window_status_bar(&self) -> f32 {
        self.window().map_or(0.0, |w| {
            w.bars[0].max(w.cutout[0]).max(self.tv_margin(w.size)[0])
        })
    }

    /// Top of the page frame inside the window, points (`0` under `viewport-fit="cover"`).
    pub(in crate::presenter) fn page_window_top(&self) -> f32 {
        self.page_origin().1
    }

    /// Status-bar overlap for a sheet positioned at page coordinate `top`.
    pub(super) fn sheet_top_overlap(&self, full_size: bool, top: f32) -> f32 {
        if !full_size {
            return 0.0;
        }
        let status = self.window_status_bar();
        let sheet_window_top = self.page_window_top() + top;
        (status - sheet_window_top).clamp(0.0, status)
    }

    /// Whether a full-size sheet is full-width and flush with the window top (`y = 0`).
    pub(super) fn sheet_flush_top(&self, full_size: bool, top: f32, width: f32) -> bool {
        full_size && width >= self.viewport.0 - 0.5 && self.page_window_top() + top <= 0.5
    }

    /// Recompute each sheet's status-bar overlap and resting corner radii, and
    /// push changed sheet top insets into `Host::set_sheet_top_insets` so
    /// `HostCover::Edges` and `OwnerUpdate.band` stay exact.
    pub(super) fn sync_sheet_top_insets(&mut self) {
        let (_, width) = self.sheet_span();
        let h = self.viewport.1;
        let mut insets = BTreeMap::new();
        let updates: Vec<(usize, f32, [f32; 4])> = self
            .stage
            .sheets
            .iter()
            .enumerate()
            .map(|(idx, sheet)| {
                let top = self.sheet_top_now(sheet);
                let layout_top = h - self.sheet_allocation_height(sheet);
                let overlap = self.sheet_top_overlap(sheet.full_size, layout_top);
                if overlap > 0.0 {
                    insets.insert(sheet.modal, overlap);
                }
                let default_corner = if self.sheet_flush_top(sheet.full_size, top, width) {
                    0.0
                } else {
                    SHEET_CORNER
                };
                let tallest = sheet.heights[sheet.heights.len() - 1];
                let corners = sheet_corners(
                    self.host.kernel(),
                    self.host.kernel().node_by_key(sheet.modal),
                    width,
                    tallest,
                    default_corner,
                );
                (idx, overlap, corners)
            })
            .collect();
        for (idx, overlap, corners) in updates {
            self.stage.sheets[idx].top_inset = overlap;
            self.stage.sheets[idx].corners = corners;
        }
        // The layout it owes is the stage's, with the sheets' blocks (`place_sheets`)
        if self.host.set_sheet_top_insets(insets) {
            self.stage.owed = true;
            self.dirty = true;
        }
    }

    /// The frontmost full-size modal sheet currently covering the status bar,
    /// returning `(modal_route, shown_route)` (LLP 1115.001 D10).
    pub(in crate::presenter) fn covering_full_size_sheet(&self) -> Option<(ViewId, ViewId)> {
        if !self.stage_presents() {
            return None;
        }
        let sheet = self.front_sheets().last()?;
        if !sheet.full_size {
            return None;
        }
        let sheet_window_top = self.page_window_top() + self.sheet_top_now(sheet);
        let threshold = self.window_status_bar().max(1.0) - 0.5;
        if sheet_window_top >= threshold {
            return None;
        }
        let kernel = self.host.kernel();
        let modal = kernel.node_by_key(sheet.modal)?.id;
        let shown = kernel.node_by_key(sheet.shown)?.id;
        Some((modal, shown))
    }

    /// Resolved opaque surface colour of a sheet showing `shown` inside `modal`
    /// (falling back to `SurfaceContainerLow` in the sheet's scheme).
    pub(in crate::presenter) fn sheet_surface_color(
        &self,
        modal: ViewId,
        shown: ViewId,
    ) -> [u8; 4] {
        let kernel = self.host.kernel();
        let dark = self
            .scheme_of(shown)
            .or_else(|| self.scheme_of(modal))
            .unwrap_or_else(|| self.dark());
        let base = super::super::top::look::Role::SurfaceContainerLow.color(dark);
        let paint_of = |id: ViewId| -> Option<[u8; 4]> {
            let node = kernel.node(id)?;
            if !(node
                .style
                .written
                .has(exact_kernel::StyleId::BackgroundColor)
                && node.style.mask.has(exact_kernel::StyleId::BackgroundColor))
            {
                return None;
            }
            let _accent = crate::paint::tree_accent_scope(kernel, &node);
            let node_dark = self.scheme_of(id).unwrap_or(dark);
            Some(crate::paint::rgba(
                node.style
                    .background_color
                    .unwrap_or_else(|| node.text_color())
                    .resolve(node_dark),
            ))
        };
        let modal_wrote_bg = kernel
            .node(modal)
            .is_some_and(|n| n.style.written.has(exact_kernel::StyleId::BackgroundColor));
        let scrimmed = over(
            [0, 0, 0, (super::SCRIM * 255.0).round() as u8],
            self.window_background(),
        );
        // Matches `stage.rs`: when the modal wrote a background, the sheet
        // container ground is transparent so only the currently shown route
        // draws over the 32% scrimmed window (never the hidden opener modal).
        let container_ground = if modal_wrote_bg { scrimmed } else { base };
        match paint_of(shown) {
            Some(paint) if paint[3] == 255 => paint,
            Some(paint) => over(paint, container_ground),
            None => container_ground,
        }
    }

    /// Opaque backdrop colour behind a sheet route's projected top app bar.
    pub(in crate::presenter) fn sheet_backdrop(&self, route: ViewId) -> [u8; 4] {
        let kernel = self.host.kernel();
        let modal = self
            .stage
            .sheets
            .iter()
            .find_map(|s| {
                let shown = kernel.node_by_key(s.shown)?.id;
                let modal = kernel.node_by_key(s.modal)?.id;
                (shown == route || modal == route || self.is_inside(route, modal)).then_some(modal)
            })
            .unwrap_or(route);
        self.sheet_surface_color(modal, route)
    }

    /// Derive status-bar icon polarity (`true` = light icons) from a covering
    /// full-size sheet's rendered surface when no explicit `status-bar-style`
    /// overrides it (LLP 1115.001 D10).
    pub(in crate::presenter) fn sheet_surface_light_icons(
        &self,
        modal: ViewId,
        shown: ViewId,
    ) -> bool {
        crate::paint::look::ink_on(self.sheet_surface_color(modal, shown))[0] == 255
    }

    /// The window's bottom bounds and the no-keyboard maximum height in the sheet's current clearance, used as a
    /// fitted stop's `AtMost` percentage basis in measure and live layout alike (LLP 1123 D7).
    pub(super) fn sheet_fit_basis(
        &self,
        h: f32,
        tallest: f32,
        ceiling: f32,
        foot: f32,
        lift: f32,
    ) -> (Option<(f32, f32)>, f32) {
        let window_bottom = self.window().map(|w| {
            (
                self.chrome().frame[1],
                w.size.1 - w.bars[2].max(w.cutout[2]),
            )
        });
        let b = fit_bounds(
            h,
            tallest,
            ceiling,
            foot,
            lift,
            self.window.keyboard,
            window_bottom,
            None,
        );
        let basis = ((b.natural_tallest - b.natural_foot) + foot).max(tallest);
        (window_bottom, basis)
    }

    /// The value a sheet's `fit-content` stop asks of its route, `route` in the sheet `modal`, a detent value: the
    /// kernel's fit (LLP 1123 D7, `Kernel::solve_owner_fit`) of candidates at the page's foot, `width` wide and within
    /// `tallest` with the `room` shown below each (the foot's inset, or a keyboard's lift), the detent leaving out the
    /// foot's inset, `below`, from the last accepted value (`kept`) or else the tallest stop's.
    /// The value is uncapped, as a terminal `fit-content` weighs its preceding stops by it (LLP 1075.003 §9.11); the
    /// stops cap it. An unsettled end lists the route in `exactSafeAreaUnsettled()` until a fit settles; a fit the
    /// kernel refuses gives none, so the last accepted value stands under its own inputs and the next pass tries again.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fit_sheet(
        &mut self,
        route: ViewId,
        modal: NodeKey,
        width: f32,
        tallest: f32,
        basis: f32,
        (below, room): (f32, f32),
        kept: Option<Fitted>,
    ) -> Option<(f32, f32, Option<exact_kernel::FitCarry>)> {
        let sample = self.sheet_sample(route, modal);
        let x = self.sheet_span().0;
        let most = (tallest - room).max(0.0);
        let limits = FitLimits {
            seed: kept.map_or(most, |k| k.value.min(most)),
            most,
            // Whole points, as LLP 1075.003 §9.11 rounds a fitted detent
            pixel: 1.0,
            invariant: sample.invariant(),
        };
        let kernel = self.host.runner_mut().kernel_mut();
        let candidate = &mut |value| {
            Some(sample.candidate(route, value, (x, width), (below, room), most, basis))
        };
        let fit = kernel.solve_owner_fit(route, limits, candidate);
        // A fit the kernel refuses ran no transaction: the last value stands, under its own inputs, until one runs
        let fit = match fit {
            Ok(fit) => fit,
            Err(e) => {
                self.host.log(format!("sheet: a fit was refused: {e:?}"));
                return None;
            }
        };
        let kernel = self.host.runner_mut().kernel_mut();
        if let Err(e) = kernel.set_fit_unsettled(route, !fit.settled) {
            self.host.log(format!("sheet: {e:?}"));
        }
        Some((fit.value, fit.natural, Some(fit.carry)))
    }

    /// What a sheet's fit reads (LLP 1123 D7, "What starts one"): its route's content, as the last layout something
    /// other than the stage caused stands for it (a commit, an image's size, a font, motion), the kernel's incarnation,
    /// the route and its sheet, the sheet's place across the page, its width, tallest stop, the foot's inset and the
    /// room shown below, the route's band less a full-size sheet's status-bar overlap, which follows the sheet's own
    /// top, the window's size, environment, keyboard and status bar, the page, the display scale and the owner
    /// layout. A layout the stage causes, a drag and the presentation's motion change none of them.
    pub(super) fn fit_inputs(
        &self,
        route: ViewId,
        modal: NodeKey,
        width: f32,
        tallest: f32,
        basis: f32,
        (below, room): (f32, f32),
    ) -> FitInputs {
        use std::hash::{Hash, Hasher};
        let kernel = self.host.kernel();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        let (incarnation, _, _) = kernel.layout_stamp();
        (incarnation, self.stage.passes.1, route, modal).hash(&mut hasher);
        let bars = self.host.bars();
        let env = kernel.arena().env();
        let mut band =
            (bars.bands.get(&route).copied()).unwrap_or([env.top, env.right, env.bottom, env.left]);
        band[0] -= bars.sheet_top_insets.get(&modal).copied().unwrap_or(0.0);
        let full_size = (kernel.node_by_key(modal)).is_some_and(|m| sheet_full_size(&m));
        let window = self
            .window()
            .map_or([0.0; 3], |w| [w.size.0, w.size.1, w.keyboard[2]]);
        let page = self.page_origin();
        let numbers = [
            self.sheet_span().0,
            width,
            tallest,
            basis,
            below,
            room,
            self.brush.scale,
            page.0,
            page.1,
        ];
        (numbers
            .iter()
            .chain(&window)
            .chain(&band)
            .chain(&[self.viewport.0, self.viewport.1]))
        .chain(&[
            env.top,
            env.right,
            env.bottom,
            env.left,
            self.window_status_bar(),
        ])
        .for_each(|v| v.to_bits().hash(&mut hasher));
        (full_size, env.cols, env.rows).hash(&mut hasher);
        for r in &env.segments {
            [r.x, r.y, r.width, r.height]
                .map(f32::to_bits)
                .hash(&mut hasher);
        }
        FitInputs(hasher.finish())
    }

    /// The height of the allocation of the sheet `modal` presents, where the stage presents sheets.
    pub(in crate::presenter) fn sheet_allocation(&self, modal: NodeKey) -> Option<f32> {
        let sheet = (self.stage.sheets.iter()).find(|s| s.modal == modal)?;
        self.stage_presents()
            .then(|| self.sheet_published_height(sheet))
    }

    /// The height of `sheet`'s published allocation: exact when resting on its stop (so a fractional platform maximum
    /// matches the candidate the fit laid out, LLP 1123 D7), rounded to whole points while a drag or glide moves
    /// between stops.
    pub(super) fn sheet_published_height(&self, sheet: &Sheet) -> f32 {
        let h = self.sheet_allocation_height(sheet);
        let stop = sheet.heights[sheet.at];
        if (h - stop).abs() < 1e-3 {
            stop
        } else {
            h.round()
        }
    }

    /// Note the layout pass the stage's own layout made, which a fit does not read as a change of its content.
    pub(in crate::presenter) fn stage_laid_out(&mut self) {
        self.stage.passes.0 = self.host.kernel().layout_stamp().2;
    }

    /// The height of a sheet's allocation, the block its routes are laid out in (LLP 1123 D16): while it enters, the
    /// stop it lands at, so the entrance moves only its drawing; else what shows of it within its stops, which a
    /// detent's drag or glide moves step by step.
    pub(super) fn sheet_allocation_height(&self, sheet: &Sheet) -> f32 {
        let now = self.host.now();
        let dragged = matches!(&self.stage.gesture, Some(touch::Gesture::Drag { modal, moving, .. }) if *modal == sheet.modal && *moving);
        let entering = sheet.entrance == Some(sheet.top) && sheet.top.moving(now);
        match entering && !dragged {
            true => sheet.heights[sheet.at],
            false => sheet_layout_height(
                self.viewport.1,
                self.sheet_top_at(sheet, now),
                &sheet.heights,
            ),
        }
    }

    /// The routes in each sheet laid out in its block: the sheet's width
    /// and visible detent height (on a shell with no bars, the box its own
    /// route was laid out in); the rest given back theirs.
    pub(super) fn place_sheets(&mut self, stack: &[ViewId], kinds: &[Presented]) {
        let split = self.host.navigation.split.active.clone();
        let preplaced = super::super::owners::preplace_page_routes(self, split.as_ref());
        let kernel = self.host.kernel();
        let (span_x, width) = self.sheet_span();
        let mut blocks: Vec<(ViewId, HostBlock)> = Vec::new();
        let mut sheet_routes: Vec<(ViewId, NodeKey)> = Vec::new();
        // The sheets placed at their fitted stop, whose last fit's readers' inputs the kernel takes (LLP 1123 D7)
        let mut adopting: Vec<NodeKey> = Vec::new();
        for (index, route) in stack.iter().enumerate() {
            let Some(sheet_at) = sheet_of(kinds, index) else {
                continue;
            };
            let block = if self.stage_presents() {
                let Some(sheet) = (self.stage.sheets.iter()).find(|s| {
                    kernel
                        .node(stack[sheet_at])
                        .is_some_and(|n| n.key == s.modal)
                }) else {
                    continue;
                };
                let h = self.sheet_published_height(sheet);
                // The sheet's own route at its fitted stop (entering it included) takes a block at most its no-keyboard maximum so
                // its content takes its own height and height container units look further out; a route pushed inside
                // it, another stop and a drag take the allocation's height (LLP 1123 D2, D7, D16)
                let dragged = matches!(&self.stage.gesture, Some(touch::Gesture::Drag { modal, moving, .. }) if *modal == sheet.modal && *moving)
                    || sheet.reader_dragging;
                let fitted = index == sheet_at
                    && !dragged
                    && (sheet.words.get(sheet.at))
                        .is_some_and(|w| w.iter().any(|w| w == "fit-content"))
                    && (h - sheet.heights[sheet.at]).abs() < 0.25;
                if fitted && sheet.carry.is_some() {
                    adopting.push(sheet.modal);
                }
                sheet_routes.push((*route, sheet.modal));
                HostBlock {
                    tactic: Default::default(),
                    width: BlockAxis::Is(width),
                    height: match fitted {
                        true => BlockAxis::AtMost(sheet.basis.max(h)),
                        false => BlockAxis::Is(h),
                    },
                }
            } else {
                // A route pushed inside a sheet takes the box its sheet was
                // laid out in; the sheet's own keeps the author's.
                if index == sheet_at {
                    continue;
                }
                let Some(frame) = kernel.node(stack[sheet_at]).map(|n| n.frame) else {
                    continue;
                };
                HostBlock {
                    tactic: Default::default(),
                    width: BlockAxis::Is(frame.width),
                    height: BlockAxis::Is(frame.height),
                }
            };
            blocks.push((*route, block));
        }
        let mut changed = std::mem::take(&mut self.stage.owed);
        let before = std::mem::take(&mut self.stage.blocks);
        for id in before {
            if !blocks.iter().any(|(b, _)| *b == id) && self.host.kernel().host_block(id).is_some()
            {
                changed |= (self.host.runner_mut().kernel_mut())
                    .set_host_block(id, None)
                    .is_ok();
            }
        }
        for (id, block) in &blocks {
            if self.host.kernel().host_block(*id) != Some(*block) {
                match (self.host.runner_mut().kernel_mut()).set_host_block(*id, Some(*block)) {
                    Ok(()) => changed = true,
                    Err(e) => self.host.log(format!("sheet: {e:?}")),
                }
            }
            // A sheet places its blocks itself, whatever space a route had before it became a sheet's
            let kernel = self.host.runner_mut().kernel_mut();
            changed |= kernel
                .set_block_space(*id, BlockSpace::Own)
                .unwrap_or(false);
        }
        self.stage.blocks = blocks.into_iter().map(|(id, _)| id).collect();
        // Each sheet's update with its block, before the layout that lays its routes out there, a drag's step with no
        // commit included, whenever any sheet route's block, drawn top, update sample or keyboard policy moved since
        // its updates were last staged (LLP 1123 D2, D16); a shell with no bars presents no sheet
        let now = self.host.now();
        let policy = self.window_keyboard_policy();
        let span = (span_x.to_bits(), width.to_bits());
        let staged: Vec<StagedSheet> = (sheet_routes.into_iter())
            .filter_map(|(route, modal)| {
                let s = self.stage.sheets.iter().find(|s| s.modal == modal)?;
                Some(StagedSheet {
                    route,
                    modal,
                    span,
                    height: self.sheet_allocation_height(s).to_bits(),
                    top: self.sheet_top_at(s, now).to_bits(),
                    scale: self.sheet_scale(modal).to_bits(),
                    sample: self.sheet_sample(route, modal).key(),
                    policy,
                })
            })
            .collect();
        if staged != self.stage.staged || changed {
            changed |= self.stage_owners();
            self.stage.staged = staged;
        }
        // Take every sheet's carry on the pass that produced it so a refit away from the fitted stop never leaks its
        // carry to a later return, and adopt only for sheets resting at their fitted stop after owner updates so band
        // invalidation does not clear adopted measurements (LLP 1123 D7)
        let carries: Vec<(NodeKey, exact_kernel::FitCarry)> = (self.stage.sheets.iter_mut())
            .filter_map(|s| s.carry.take().map(|c| (s.modal, c)))
            .collect();
        for (modal, carry) in carries {
            if adopting.contains(&modal) {
                changed |= self.host.runner_mut().kernel_mut().adopt_fit(carry);
            }
        }
        if changed {
            #[cfg(test)]
            if !adopting.is_empty() {
                self.stage.adopted_measured = self.host.kernel().measured_takers();
            }
            if let Err(e) = self.host.layout_unauthored() {
                self.host.log(e);
            }
            #[cfg(test)]
            if !adopting.is_empty() {
                self.stage.adopted_rounds = self.host.kernel().observation_rounds();
            }
            self.stage_laid_out();
            self.sync_reach();
            self.dirty = true;
        } else if preplaced {
            self.stage_laid_out();
        }
    }
}
