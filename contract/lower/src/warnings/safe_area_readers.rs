//! LLP 1123 D9 lowering warnings for boxes that read incoming safe-area
//! observations (`var(--exact-safe-area-inset-*)`, layout regions, keyboard):
//!
//! - `lower-value-moves-reader` (D9, "Final readouts and layout inputs"):
//!   static shapes where reading a box's own incoming observation moves the
//!   box itself and can oscillate in layout — a read in the same box's
//!   `margin` or `inset` (`top`/`right`/`bottom`/`left`) on that side, in a
//!   box centred or end-aligned on that axis, or in a box an ancestor sizes
//!   to on that axis.
//! - `lower-safe-area-observed-max` (D9, "Moving edges"): a live top
//!   incoming safe-area/region read inside a vertical scroller's content
//!   under a route whose navigation bar has a collapsing large title
//!   (`aria-level=1`), suggesting `-exact-safe-area-track="observed-max"`.
//! - `lower-web-unavailable-read` (D17, [`web`]): a read with no fallback of a
//!   name the web leaves unavailable, in an app that ships the web.
//!
//! Only what is certain is named: raw targets (`--exact-window-*`,
//! `--exact-owner-*`, `--exact-native-*`, `--exact-system-minimum-*`,
//! `--exact-bar-inset-*`), `display="none"` subtrees, computed classes, and
//! uncertain alignment or sizing are given the benefit of the doubt.
//! `lower-value-moves-reader` is skipped for reads reachable only on the web,
//! which runs no safe-area solver (LLP 1123 D17).

#[path = "safe_area_layout.rs"]
mod layout;
#[path = "safe_area_vars.rs"]
mod vars;
#[path = "web_unavailable.rs"]
mod web;

use self::layout::{
    alignment_on_axis, bar_edge, child_layout, effective_position, is_vertical_scroller,
    route_info, side_to_edge, word_lower, Axis, BarEdge, BoxInfo, ParentBox, Pos, RouteInfo,
};
use self::vars::{
    expr_var_calls, parse_vars, parse_vars_at, split_four_calls, split_two_calls, VarCall, VarReach,
};
use super::width::{last, rows};
use super::{computed, header_bar, literal};
use crate::platform_reach::{has_solving_host, PlatformGuards, ALL_PLATFORMS};
use crate::tags::{self, AttrTarget};
use crate::LowerError;
use contract_checking::{Checking, Site, Visit};
use contract_syntax::media::{base_attr, media_of, WidthQuery};
use contract_syntax::state::state_of;
use contract_syntax::{Attr, Expr, File, Span, StyleDecl};
use exact_kernel::style::calc::Family;
use exact_kernel::style::env::{Edge, Side};
use exact_kernel::style::safe_area_properties::is_author_name;
use exact_kernel::style::targets::Target;
use exact_kernel::StyleCodec;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// A custom property declared on the current element.
struct OwnDecl {
    calls: Vec<VarCall>,
    /// True when the declaration value is a literal/resolvable expression (so
    /// a non-cyclic declaration makes downstream `var()` fallbacks dead).
    statically_present: bool,
}

/// What a lexical custom-property declaration (`--name`) captures in scope.
#[derive(Clone)]
struct Capture {
    /// `Some(name)` when reading this property reads a live top safe-area or
    /// layout-region observation declared at `--name` without `observed-max`.
    live_top_source: Option<String>,
    /// True when `--name` is unconditionally declared and non-cyclic in this
    /// scope, so fallbacks in `var(--name, ...)` are dead.
    statically_valid: bool,
}

/// Origin of a live top safe-area read for `lower-safe-area-observed-max`.
#[derive(Clone)]
enum LiveTop {
    /// Read directly on this node or through a live capture declared on this node.
    SelfNode,
    /// Read through a live capture declared on an ancestor (`--name`).
    Ancestor(String),
}

/// Ancestor state carried top-down across `view.walk_with`.
#[derive(Clone)]
struct State<'a> {
    in_nav_root: bool,
    /// Root content sites following a projected large-title header on this route.
    large_title_sites: Rc<BTreeSet<Site>>,
    /// Whether this subtree lies in content following a projected large-title header.
    in_large_title_content: bool,
    in_scroller_content: bool,
    parent_is_scroller: bool,
    route_headers: Rc<BTreeSet<Site>>,
    /// Inherited CSS `direction`: `Some(false)` = ltr, `Some(true)` = rtl.
    rtl: Option<bool>,
    parent: ParentBox,
    /// Nearest ancestor that certainly sizes to its in-flow descendants on X/Y.
    sizes_x: Option<&'a str>,
    sizes_y: Option<&'a str>,
    captures: BTreeMap<String, Capture>,
    reach: VarReach<'a>,
}

impl<'a> State<'a> {
    fn root(reach: VarReach<'a>) -> Self {
        Self {
            in_nav_root: false,
            large_title_sites: Rc::new(BTreeSet::new()),
            in_large_title_content: false,
            in_scroller_content: false,
            parent_is_scroller: false,
            route_headers: Rc::new(BTreeSet::new()),
            rtl: Some(false),
            parent: ParentBox::Viewport,
            sizes_x: None,
            sizes_y: None,
            captures: BTreeMap::new(),
            reach,
        }
    }
}

/// Emit `lower-value-moves-reader` and `lower-safe-area-observed-max` over `checking`.
pub(super) fn check(checking: &Checking<'_>, file: &File, targets: u16, out: &mut Vec<LowerError>) {
    let guards = PlatformGuards::from_authored(checking, &file.components);
    let reach = VarReach {
        reach: targets,
        guards: &guards,
    };
    web::check(&checking.expanded(), &file.styles, reach, out);
    let root = State::root(reach);
    let (mut seen_moves, mut seen_max) = (BTreeSet::new(), BTreeSet::new());
    for _ in checking
        .expanded()
        .structure()
        .walk_regions_with(root, |node, state| {
            step(
                node,
                state,
                &file.styles,
                &mut seen_moves,
                &mut seen_max,
                out,
            )
        })
    {}
}

fn step<'a>(
    node: Visit<'a>,
    state: &State<'a>,
    styles: &'a [StyleDecl],
    seen_moves: &mut BTreeSet<(u32, u32, u32, u32)>,
    seen_max: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) -> [Option<State<'a>>; 2] {
    let in_lt = state.in_large_title_content || state.large_title_sites.contains(&node.site());
    let Some((tag, _, attrs)) = node.element() else {
        let (yes, no) = node
            .condition()
            .map_or((ALL_PLATFORMS, ALL_PLATFORMS), |_| {
                state.reach.guards.guard_for(node.span())
            });
        let reset = node.component_use().is_some() || node.is_slot();
        return [yes, no].map(|mask| {
            let mut next = state.clone();
            next.in_large_title_content = in_lt;
            next.reach = state.reach.narrow(mask);
            if reset {
                next.parent = ParentBox::Unknown;
                next.sizes_x = None;
                next.sizes_y = None;
                next.parent_is_scroller = false;
            }
            Some(next)
        });
    };
    if state.route_headers.contains(&node.site()) || tag == "svg" {
        return [None, None];
    }

    let top_layer = tag == "dialog"
        || attrs
            .iter()
            .rev()
            .find(|a| a.name == "popover")
            .is_some_and(|a| !matches!(a.value, Expr::None(_)));
    let inline_keyed = attrs.iter().any(|a| a.name == "navigationKey");
    let inline_route =
        state.in_nav_root && inline_keyed && !attrs.iter().any(|a| a.name == "navigationBack");
    let active_large_title = !top_layer
        && !inline_route
        && (state.in_large_title_content || state.large_title_sites.contains(&node.site()));

    // Conditional/unknown class: give the benefit of the doubt on this node
    // and clear captures / direction / layout state that the class could alter.
    let Some(all) = rows(attrs, styles) else {
        if attrs
            .iter()
            .rev()
            .find(|a| a.name == "display")
            .is_some_and(
                |a| matches!(&a.value, Expr::Str(v, _) if v.trim().eq_ignore_ascii_case("none")),
            )
        {
            return [None, None];
        }
        let inline_pos = attrs
            .iter()
            .rev()
            .find(|a| a.name == "position")
            .and_then(|a| match &a.value {
                Expr::Str(v, _) => Some(v.trim().to_ascii_lowercase()),
                _ => None,
            });
        let fixed = inline_pos.as_deref() == Some("fixed");
        let abs_or_fixed = matches!(inline_pos.as_deref(), Some("absolute" | "fixed"));
        let inline_bar = attrs
            .iter()
            .rev()
            .find(|a| a.name == "-exact-safe-area-bar")
            .is_some_and(|a| match &a.value {
                Expr::Str(v, _) => !matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "none" | "initial" | "unset"
                ),
                _ => false,
            });
        let scroller_bar =
            state.parent_is_scroller && inline_bar && !abs_or_fixed && !top_layer && !inline_route;
        return [
            Some(State {
                in_nav_root: state.in_nav_root || inline_keyed,
                large_title_sites: if top_layer || inline_route {
                    Rc::new(BTreeSet::new())
                } else {
                    state.large_title_sites.clone()
                },
                in_large_title_content: if top_layer || inline_route {
                    false
                } else {
                    active_large_title
                },
                in_scroller_content: if fixed || scroller_bar || top_layer || inline_route {
                    false
                } else {
                    state.in_scroller_content
                },
                parent_is_scroller: false,
                route_headers: if top_layer || inline_route {
                    Rc::new(BTreeSet::new())
                } else {
                    state.route_headers.clone()
                },
                rtl: None,
                parent: ParentBox::Unknown,
                sizes_x: None,
                sizes_y: None,
                captures: BTreeMap::new(),
                reach: state.reach,
            }),
            None,
        ];
    };

    // Split `all` into base rows and cascade-ordered `@media` / `:state` overlays
    // (each `@media` query includes all subsuming wider queries in cascade order).
    let (base_rows, overlays) = build_overlays(&all);
    let base_hidden = word_lower(&base_rows, "display").as_str() == Some(Some("none"));

    let keyed = last(&base_rows, "navigationKey").is_some();
    let is_route = state.in_nav_root && keyed && last(&base_rows, "navigationBack").is_none();
    let r_info = route_info(is_route, attrs);
    let active_large_title = !top_layer
        && !is_route
        && (state.in_large_title_content || state.large_title_sites.contains(&node.site()));

    // Owner boundaries (`is_route`, `top_layer`) separate the route's collapsing
    // bar from outer owners / `main`'s session band for `observed-max`, while
    // keeping `statically_valid` information for dead-fallback elimination.
    let effective_ancestors: BTreeMap<String, Capture> = if is_route || top_layer {
        state
            .captures
            .iter()
            .map(|(k, c)| {
                (
                    k.clone(),
                    Capture {
                        live_top_source: None,
                        statically_valid: c.statically_valid,
                    },
                )
            })
            .collect()
    } else {
        state.captures.clone()
    };

    let eval_parent = if is_route {
        ParentBox::Viewport
    } else {
        state.parent
    };

    // Evaluate base view unless hidden by base `display="none"`.
    let base = (!base_hidden).then(|| {
        let view = eval_view(
            tag,
            &base_rows,
            top_layer,
            r_info,
            eval_parent,
            state,
            &effective_ancestors,
        );
        emit_warnings(
            tag,
            node.span(),
            r_info,
            active_large_title,
            state,
            &view,
            seen_moves,
            seen_max,
            out,
        );
        view
    });

    // Evaluate each `@media` / `:state` overlay (skipping any whose display is `none`).
    let mut media_live_decls: BTreeMap<String, String> = BTreeMap::new();
    let mut any_overlay_shown = false;
    let mut any_overlay_scrolls_y = false;
    for overlay_owned in &overlays {
        let merged: Vec<&Attr> = overlay_owned.iter().collect();
        if word_lower(&merged, "display").as_str() == Some(Some("none")) {
            continue;
        }
        any_overlay_shown = true;
        if is_vertical_scroller(tag, &merged) {
            any_overlay_scrolls_y = true;
        }
        let view = eval_view(
            tag,
            &merged,
            top_layer,
            r_info,
            eval_parent,
            state,
            &effective_ancestors,
        );
        emit_warnings(
            tag,
            node.span(),
            r_info,
            active_large_title,
            state,
            &view,
            seen_moves,
            seen_max,
            out,
        );
        // Any live-top custom property declared or turned live inside an overlay
        // still carries a live top source into descendants (without overwriting
        // an existing base capture with a constant).
        for name in view.own_decls.keys() {
            if let Some(origin) = capture_live_top(
                name,
                &view.own_decls,
                &effective_ancestors,
                view.track,
                &mut BTreeSet::new(),
            ) {
                let src = match origin {
                    LiveTop::SelfNode => name.clone(),
                    LiveTop::Ancestor(a) => a,
                };
                media_live_decls.entry(name.clone()).or_insert(src);
            }
        }
    }

    if base_hidden && !any_overlay_shown {
        return [None, None];
    }

    // Build child capture scope from base declarations + live overlay additions.
    let mut child_captures = effective_ancestors.clone();
    if let Some(base) = &base {
        for name in base.own_decls.keys() {
            let live_top_source = capture_live_top(
                name,
                &base.own_decls,
                &effective_ancestors,
                base.track,
                &mut BTreeSet::new(),
            )
            .map(|origin| match origin {
                LiveTop::SelfNode => name.clone(),
                LiveTop::Ancestor(a) => a,
            });
            let statically_valid =
                is_decl_statically_valid(name, &base.own_decls, &effective_ancestors);
            child_captures.insert(
                name.clone(),
                Capture {
                    live_top_source,
                    statically_valid,
                },
            );
        }
    }
    for (name, src) in media_live_decls {
        child_captures
            .entry(name)
            .and_modify(|c| {
                if c.live_top_source.is_none() {
                    c.live_top_source = Some(src.clone());
                }
            })
            .or_insert(Capture {
                live_top_source: Some(src),
                statically_valid: false,
            });
    }

    let (large_title_sites, in_large_title_content, route_headers) = if top_layer {
        (Rc::new(BTreeSet::new()), false, Rc::new(BTreeSet::new()))
    } else if is_route {
        let no_bar = literal(attrs, "navigationBar") == Some("none");
        let is_popover = literal(attrs, "navigationPresentation") == Some("popover");
        if no_bar
            || computed(attrs, "navigationBar")
            || is_popover
            || computed(attrs, "navigationPresentation")
        {
            (Rc::new(BTreeSet::new()), false, Rc::new(BTreeSet::new()))
        } else {
            let headers = header_bar::route_headers(node.regions()[0], styles);
            (
                Rc::new(header_bar::large_title_content(&headers)),
                false,
                Rc::new(header_bar::projected_headers(&headers)),
            )
        }
    } else {
        (
            state.large_title_sites.clone(),
            active_large_title,
            state.route_headers.clone(),
        )
    };

    if let Some(base) = &base {
        let scrolls_y = is_vertical_scroller(tag, &base_rows);
        let child_in_scroller = if base.is_scroller_bar
            || base.box_info.position == Pos::Fixed
            || top_layer
            || is_route
        {
            false
        } else {
            base.in_content || scrolls_y || any_overlay_scrolls_y
        };
        let (child_parent, child_sizes_x, child_sizes_y) = child_layout(
            tag,
            &base_rows,
            &base.box_info,
            eval_parent,
            scrolls_y,
            r_info,
        );
        [
            Some(State {
                in_nav_root: state.in_nav_root || keyed,
                large_title_sites,
                in_large_title_content,
                in_scroller_content: child_in_scroller,
                parent_is_scroller: scrolls_y || any_overlay_scrolls_y,
                route_headers,
                rtl: base.rtl,
                parent: child_parent,
                sizes_x: child_sizes_x,
                sizes_y: child_sizes_y,
                captures: child_captures,
                reach: state.reach,
            }),
            None,
        ]
    } else {
        // Hidden at base, shown only under `@media` / `:state`: keep descendants
        // checked conservatively with unknown parent layout.
        [
            Some(State {
                in_nav_root: state.in_nav_root || keyed,
                large_title_sites,
                in_large_title_content,
                in_scroller_content: if top_layer || is_route {
                    false
                } else {
                    state.in_scroller_content || any_overlay_scrolls_y
                },
                parent_is_scroller: any_overlay_scrolls_y,
                route_headers,
                rtl: None,
                parent: ParentBox::Unknown,
                sizes_x: None,
                sizes_y: None,
                captures: child_captures,
                reach: state.reach,
            }),
            None,
        ]
    }
}

struct Evaluated<'a> {
    rtl: Option<bool>,
    track: Option<bool>,
    is_scroller_bar: bool,
    in_content: bool,
    own_decls: BTreeMap<String, OwnDecl>,
    reads: NodeReads<'a>,
    box_info: BoxInfo,
}

fn eval_view<'a>(
    tag: &'a str,
    rows: &[&'a Attr],
    top_layer: bool,
    r_info: RouteInfo,
    eval_parent: ParentBox,
    state: &State<'a>,
    ancestors: &BTreeMap<String, Capture>,
) -> Evaluated<'a> {
    let rtl = match word_lower(rows, "direction").as_str() {
        Some(Some("rtl")) => Some(true),
        Some(Some("ltr")) => Some(false),
        Some(None) => state.rtl,
        _ => None,
    };
    let position = effective_position(top_layer, rows);
    let out_of_flow =
        top_layer || r_info.is_route || matches!(position, Pos::Absolute | Pos::Fixed);
    let bar = bar_edge(rows);
    let is_bar = !out_of_flow && bar != BarEdge::None;
    let is_scroller_bar = state.parent_is_scroller && is_bar;
    let in_content = state.in_scroller_content
        && !is_scroller_bar
        && position != Pos::Fixed
        && !top_layer
        && !r_info.is_route;

    let track = track_policy(rows);
    let own_decls = own_custom_decls(rows, state.reach);
    let reads = collect_reads(rows, &own_decls, ancestors, track, state.reach);
    let box_info = BoxInfo::new(
        tag,
        rows,
        position,
        top_layer,
        r_info,
        is_bar,
        bar,
        eval_parent,
        &own_decls,
        ancestors,
        rtl,
    );
    Evaluated {
        rtl,
        track,
        is_scroller_bar,
        in_content,
        own_decls,
        reads,
        box_info,
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_warnings(
    tag: &str,
    span: Span,
    r_info: RouteInfo,
    active_large_title: bool,
    state: &State<'_>,
    view: &Evaluated<'_>,
    seen_moves: &mut BTreeSet<(u32, u32, u32, u32)>,
    seen_max: &mut BTreeSet<(u32, u32, u32, u32)>,
    out: &mut Vec<LowerError>,
) {
    if let Some(warning) = check_moves_reader(
        tag,
        span,
        view.rtl,
        r_info,
        &view.box_info,
        state,
        &view.reads,
    ) {
        if seen_moves.insert(span_key(span)) {
            out.push(warning);
        }
    }
    if active_large_title && view.in_content {
        if let Some(warning) = check_observed_max(tag, span, &view.reads) {
            if seen_max.insert(span_key(span)) {
                out.push(warning);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum OverlayKey<'a> {
    Media(&'a str),
    State(&'a str),
}

fn query_subsumes(wider: WidthQuery, narrower: WidthQuery) -> bool {
    let min_ok = match (wider.min, narrower.min) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(w), Some(n)) => n.px > w.px || (n.px == w.px && (w.inclusive || !n.inclusive)),
    };
    let max_ok = match (wider.max, narrower.max) {
        (None, _) => true,
        (Some(_), None) => false,
        (Some(w), Some(n)) => n.px < w.px || (n.px == w.px && (w.inclusive || !n.inclusive)),
    };
    min_ok && max_ok
}

/// Split `all` into base rows plus one cascade-ordered merged row list per
/// distinct `@media` query (including all subsuming wider `@media` queries)
/// and per `:state` block.
fn build_overlays<'a>(all: &[&'a Attr]) -> (Vec<&'a Attr>, Vec<Vec<Attr>>) {
    let mut base = Vec::new();
    let mut keys = Vec::new();
    let mut seen = BTreeSet::new();
    for &attr in all {
        if base_attr(&attr.name) == attr.name {
            base.push(attr);
        } else if let Some((q, _)) = media_of(&attr.name) {
            let key = OverlayKey::Media(q);
            if seen.insert(key) {
                keys.push(key);
            }
        } else if let Some((s, _)) = state_of(&attr.name) {
            let key = OverlayKey::State(s);
            if seen.insert(key) {
                keys.push(key);
            }
        }
    }
    let overlays = keys
        .into_iter()
        .map(|key| {
            let target_q = match key {
                OverlayKey::Media(q) => WidthQuery::parse_canonical(q),
                OverlayKey::State(_) => None,
            };
            // Exact overlays matching `@media` and `:state` rows on top of all
            // static base rows (class base + inline base) in cascade order.
            let mut merged: Vec<Attr> = Vec::with_capacity(all.len());
            merged.extend(base.iter().map(|a| (*a).clone()));
            for &attr in all {
                match key {
                    OverlayKey::Media(q_str) => {
                        if let Some((q, prop)) = media_of(&attr.name) {
                            let applies = q == q_str
                                || matches!(
                                    (WidthQuery::parse_canonical(q), target_q),
                                    (Some(w), Some(n)) if query_subsumes(w, n)
                                );
                            if applies {
                                let mut plain = attr.clone();
                                plain.name = prop.to_owned();
                                merged.push(plain);
                            }
                        }
                    }
                    OverlayKey::State(s_str) => {
                        if let Some((s, prop)) = state_of(&attr.name) {
                            if s == s_str {
                                let mut plain = attr.clone();
                                plain.name = prop.to_owned();
                                merged.push(plain);
                            }
                        }
                    }
                }
            }
            merged
        })
        .collect();
    (base, overlays)
}

fn span_key(span: Span) -> (u32, u32, u32, u32) {
    (span.source_id, span.line, span.col, span.end_col)
}

fn track_policy(rows: &[&Attr]) -> Option<bool> {
    match word_lower(rows, "-exact-safe-area-track").as_str() {
        Some(Some("observed-max")) => Some(true),
        Some(None | Some("live" | "initial" | "unset")) => Some(false),
        _ => None,
    }
}

fn own_custom_decls(rows: &[&Attr], ctx: VarReach<'_>) -> BTreeMap<String, OwnDecl> {
    let mut out = BTreeMap::new();
    for attr in rows {
        if !is_author_name(&attr.name) {
            continue;
        }
        let mut calls = Vec::new();
        expr_var_calls(&attr.value, ctx, &mut calls);
        let statically_present = matches!(&attr.value, Expr::Str(..) | Expr::Number(..));
        out.insert(
            attr.name.clone(),
            OwnDecl {
                calls,
                statically_present,
            },
        );
    }
    out
}

/// Whether `start` participates in a CSS custom-property cycle among `own_decls`
/// (CSS Custom Properties Level 1 §3: any cyclic property is guaranteed-invalid,
/// even if its `var()` call specifies a fallback).
fn in_own_cycle(start: &str, own_decls: &BTreeMap<String, OwnDecl>) -> bool {
    fn reaches(
        cur: &str,
        target: &str,
        own_decls: &BTreeMap<String, OwnDecl>,
        seen: &mut BTreeSet<String>,
    ) -> bool {
        let Some(decl) = own_decls.get(cur) else {
            return false;
        };
        calls_reach(&decl.calls, target, own_decls, seen)
    }
    fn calls_reach(
        calls: &[VarCall],
        target: &str,
        own_decls: &BTreeMap<String, OwnDecl>,
        seen: &mut BTreeSet<String>,
    ) -> bool {
        for c in calls {
            if c.name == target {
                return true;
            }
            if own_decls.contains_key(&c.name)
                && seen.insert(c.name.clone())
                && reaches(&c.name, target, own_decls, seen)
            {
                return true;
            }
            if let Some(fb) = &c.fallback {
                if calls_reach(&parse_vars(fb), target, own_decls, seen) {
                    return true;
                }
            }
        }
        false
    }
    reaches(start, start, own_decls, &mut BTreeSet::new())
}

fn is_decl_statically_valid(
    name: &str,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
) -> bool {
    fn check(
        name: &str,
        own_decls: &BTreeMap<String, OwnDecl>,
        ancestors: &BTreeMap<String, Capture>,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        if in_own_cycle(name, own_decls) || !visiting.insert(name.to_owned()) {
            return false;
        }
        let valid = match own_decls.get(name) {
            Some(decl) if decl.statically_present => {
                calls_statically_valid(&decl.calls, own_decls, ancestors, visiting)
            }
            _ => false,
        };
        visiting.remove(name);
        valid
    }
    fn calls_statically_valid(
        calls: &[VarCall],
        own_decls: &BTreeMap<String, OwnDecl>,
        ancestors: &BTreeMap<String, Capture>,
        visiting: &mut BTreeSet<String>,
    ) -> bool {
        calls.iter().all(|c| {
            let primary_valid = if let Some((target, _, _)) = Family::observed(&c.name) {
                // Only `Target::Box` observations are guaranteed defined by the
                // kernel; native/owner/window targets may be unavailable (D9).
                target == Target::Box
            } else if own_decls.contains_key(&c.name) {
                check(&c.name, own_decls, ancestors, visiting)
            } else {
                ancestors
                    .get(&c.name)
                    .is_some_and(|cap| cap.statically_valid)
            };
            primary_valid
                || c.fallback.as_deref().is_some_and(|fb| {
                    calls_statically_valid(&parse_vars(fb), own_decls, ancestors, visiting)
                })
        })
    }
    check(name, own_decls, ancestors, &mut BTreeSet::new())
}

/// Incoming `(Family, Side, reach)` reads on THIS node from `calls`, resolving
/// own captures transitively and skipping dead fallbacks of statically valid
/// declarations.
fn resolve_own_incoming(
    calls: &[VarCall],
    parent_reach: u16,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    visited: &mut BTreeSet<String>,
    out: &mut Vec<(Family, Side, u16)>,
) {
    for call in calls {
        let reach = parent_reach & call.reach;
        if reach == 0 {
            continue;
        }
        let check_fallback = if let Some((target, family, side)) = Family::observed(&call.name) {
            if !family.raw(&target) {
                out.push((family, side, reach));
            }
            // Only `Target::Box` observations are guaranteed defined by the
            // kernel; unavailable native/owner/window targets evaluate fallbacks.
            target != Target::Box
        } else if let Some(decl) = own_decls.get(&call.name) {
            if visited.insert(call.name.clone()) {
                resolve_own_incoming(&decl.calls, reach, own_decls, ancestors, visited, out);
                visited.remove(&call.name);
            }
            !is_decl_statically_valid(&call.name, own_decls, ancestors)
        } else {
            !ancestors
                .get(&call.name)
                .is_some_and(|c| c.statically_valid)
        };
        if check_fallback {
            if let Some(fb) = &call.fallback {
                let fb_calls = parse_vars_at(fb, reach);
                resolve_own_incoming(&fb_calls, reach, own_decls, ancestors, visited, out);
            }
        }
    }
}

fn has_own_incoming_var(
    calls: &[VarCall],
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
) -> bool {
    let mut found = Vec::new();
    resolve_own_incoming(
        calls,
        ALL_PLATFORMS,
        own_decls,
        ancestors,
        &mut BTreeSet::new(),
        &mut found,
    );
    !found.is_empty()
}

fn capture_live_top(
    name: &str,
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    track: Option<bool>,
    visited: &mut BTreeSet<String>,
) -> Option<LiveTop> {
    if !visited.insert(name.to_owned()) {
        return None;
    }
    let decl = own_decls.get(name)?;
    let res = calls_live_top(&decl.calls, own_decls, ancestors, track, visited);
    visited.remove(name);
    res
}

fn calls_live_top(
    calls: &[VarCall],
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    track: Option<bool>,
    visited: &mut BTreeSet<String>,
) -> Option<LiveTop> {
    let mut ancestor_hit: Option<LiveTop> = None;
    for call in calls {
        if let Some((target, _, _)) = Family::observed(&call.name) {
            if is_trackable_top_observation(&call.name) && track == Some(false) {
                return Some(LiveTop::SelfNode);
            }
            if target != Target::Box {
                if let Some(fb) = &call.fallback {
                    let fb_calls = parse_vars(fb);
                    if let Some(hit) =
                        calls_live_top(&fb_calls, own_decls, ancestors, track, visited)
                    {
                        if matches!(hit, LiveTop::SelfNode) {
                            return Some(hit);
                        }
                        ancestor_hit.get_or_insert(hit);
                    }
                }
            }
            continue;
        }
        let check_fallback = if own_decls.contains_key(&call.name) {
            if let Some(hit) = capture_live_top(&call.name, own_decls, ancestors, track, visited) {
                if matches!(hit, LiveTop::SelfNode) {
                    return Some(hit);
                }
                ancestor_hit.get_or_insert(hit);
            }
            !is_decl_statically_valid(&call.name, own_decls, ancestors)
        } else if let Some(cap) = ancestors.get(&call.name) {
            if let Some(src) = &cap.live_top_source {
                ancestor_hit.get_or_insert(LiveTop::Ancestor(src.clone()));
            }
            !cap.statically_valid
        } else {
            true
        };
        if check_fallback {
            if let Some(fb) = &call.fallback {
                let fb_calls = parse_vars(fb);
                if let Some(hit) = calls_live_top(&fb_calls, own_decls, ancestors, track, visited) {
                    if matches!(hit, LiveTop::SelfNode) {
                        return Some(hit);
                    }
                    ancestor_hit.get_or_insert(hit);
                }
            }
        }
    }
    ancestor_hit
}

fn is_trackable_top_observation(name: &str) -> bool {
    let Some((target, family, side)) = Family::observed(name) else {
        return false;
    };
    !family.raw(&target)
        && !matches!(family, Family::Keyboard | Family::KeyboardUndocked)
        && side == Side::Top
}

struct RowRead<'a> {
    prop: &'a str,
    kind: PropKind,
    side: Side,
}

#[derive(Clone, Copy)]
enum PropKind {
    /// A margin or inset on a side, a logical one included.
    Margin(Side),
    Inset(Side),
    Size(Axis),
    PaddingLike(Axis),
    Gap(Axis),
}

struct NodeReads<'a> {
    own_incoming: Vec<RowRead<'a>>,
    live_top: Option<LiveTop>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SlotGroup {
    Margin,
    Inset,
    Padding,
    AdditionalSafeArea,
    SafeAreaPadding,
    Border,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum SlotKey {
    Side(SlotGroup, u8),
    Named(&'static str),
}

enum SlotSpec {
    One(SlotKey, PropKind),
    FourSide(SlotGroup, fn(Edge) -> PropKind),
    FourAxis(SlotGroup, fn(Axis) -> PropKind),
    /// `padding-inline`, `margin-inline` or `inset-inline`: start and end in
    /// the left and right slots that hold them (LLP 1001 §1).
    Inline(SlotGroup, fn(Side) -> PropKind),
    AllBorders,
    Flex,
    Gap,
}

fn prop_spec(prop: &str) -> Option<SlotSpec> {
    use Edge::*;
    use SlotGroup::*;
    use SlotSpec::*;
    let side = |g, e: Edge, k| One(SlotKey::Side(g, e as u8), k);
    Some(match prop {
        "margin" => FourSide(Margin, |e| PropKind::Margin(e.into())),
        "margin-top" => side(Margin, Top, PropKind::Margin(Side::Top)),
        "margin-right" => side(Margin, Right, PropKind::Margin(Side::Right)),
        "margin-bottom" => side(Margin, Bottom, PropKind::Margin(Side::Bottom)),
        "margin-left" => side(Margin, Left, PropKind::Margin(Side::Left)),
        "margin-inline" => Inline(Margin, PropKind::Margin),
        "margin-inline-start" => side(Margin, Left, PropKind::Margin(Side::Start)),
        "margin-inline-end" => side(Margin, Right, PropKind::Margin(Side::End)),
        "inset" => FourSide(Inset, |e| PropKind::Inset(e.into())),
        "top" => side(Inset, Top, PropKind::Inset(Side::Top)),
        "right" => side(Inset, Right, PropKind::Inset(Side::Right)),
        "bottom" => side(Inset, Bottom, PropKind::Inset(Side::Bottom)),
        "left" => side(Inset, Left, PropKind::Inset(Side::Left)),
        "inset-inline" => Inline(Inset, PropKind::Inset),
        "inset-inline-start" => side(Inset, Left, PropKind::Inset(Side::Start)),
        "inset-inline-end" => side(Inset, Right, PropKind::Inset(Side::End)),
        "padding" => FourAxis(Padding, PropKind::PaddingLike),
        "padding-top" => side(Padding, Top, PropKind::PaddingLike(Axis::Y)),
        "padding-bottom" => side(Padding, Bottom, PropKind::PaddingLike(Axis::Y)),
        "padding-left" => side(Padding, Left, PropKind::PaddingLike(Axis::X)),
        "padding-right" => side(Padding, Right, PropKind::PaddingLike(Axis::X)),
        "padding-inline" => Inline(Padding, |_| PropKind::PaddingLike(Axis::X)),
        "padding-inline-start" => side(Padding, Left, PropKind::PaddingLike(Axis::X)),
        "padding-inline-end" => side(Padding, Right, PropKind::PaddingLike(Axis::X)),
        "-exact-additional-safe-area" => FourAxis(AdditionalSafeArea, PropKind::PaddingLike),
        "-exact-safe-area-padding" => FourAxis(SafeAreaPadding, PropKind::PaddingLike),
        "border-width" => FourAxis(Border, PropKind::PaddingLike),
        "border" => AllBorders,
        "border-top" | "border-top-width" => side(Border, Top, PropKind::PaddingLike(Axis::Y)),
        "border-bottom" | "border-bottom-width" => {
            side(Border, Bottom, PropKind::PaddingLike(Axis::Y))
        }
        "border-left" | "border-left-width" => side(Border, Left, PropKind::PaddingLike(Axis::X)),
        "border-right" | "border-right-width" => {
            side(Border, Right, PropKind::PaddingLike(Axis::X))
        }
        "width" => One(SlotKey::Named("width"), PropKind::Size(Axis::X)),
        "min-width" => One(SlotKey::Named("min-width"), PropKind::Size(Axis::X)),
        "max-width" => One(SlotKey::Named("max-width"), PropKind::Size(Axis::X)),
        "height" => One(SlotKey::Named("height"), PropKind::Size(Axis::Y)),
        "min-height" => One(SlotKey::Named("min-height"), PropKind::Size(Axis::Y)),
        "max-height" => One(SlotKey::Named("max-height"), PropKind::Size(Axis::Y)),
        "flex-basis" => One(SlotKey::Named("flex-basis"), PropKind::Size(Axis::Y)),
        "flex" => Flex,
        "gap" => Gap,
        "row-gap" => One(SlotKey::Named("row-gap"), PropKind::Gap(Axis::Y)),
        "column-gap" => One(SlotKey::Named("column-gap"), PropKind::Gap(Axis::X)),
        _ => return None,
    })
}

fn collect_reads<'a>(
    rows: &[&'a Attr],
    own_decls: &BTreeMap<String, OwnDecl>,
    ancestors: &BTreeMap<String, Capture>,
    track: Option<bool>,
    ctx: VarReach<'_>,
) -> NodeReads<'a> {
    let mut layout_slots: BTreeMap<SlotKey, (&'a str, PropKind, Vec<VarCall>)> = BTreeMap::new();
    // Deduplicate all length-style rows by their lowered StyleId(s) so later
    // base overrides (e.g. `padding-top=0` or `padding=16`) supersede earlier ones.
    let mut length_by_id: BTreeMap<u16, Vec<VarCall>> = BTreeMap::new();
    // Beside a logical margin, `margin` gives the left and right one value
    // (`logical_sides`), so its slots there hold the start and end, as the
    // logical sides' do.
    let has_logical = |pair| {
        rows.iter()
            .any(|a| crate::logical_sides::pair(&a.name) == Some(pair))
    };
    let logical_margin = has_logical(exact_kernel::style::sides::Pair::Margin);
    let logical_inset = has_logical(exact_kernel::style::sides::Pair::Inset);

    for &attr in rows {
        let prop = attr.name.as_str();
        if is_author_name(prop) {
            continue;
        }
        record_length_row(attr, prop, ctx, &mut length_by_id);
        let Some(spec) = prop_spec(prop) else {
            continue;
        };
        match spec {
            SlotSpec::One(key, kind) => {
                let mut calls = Vec::new();
                expr_var_calls(&attr.value, ctx, &mut calls);
                layout_slots.insert(key, (prop, kind, calls));
            }
            SlotSpec::FourSide(group, make_kind) => {
                for (edge, calls) in Edge::ALL
                    .into_iter()
                    .zip(split_four_calls(&attr.value, ctx))
                {
                    let kind = match (make_kind(edge), edge) {
                        (PropKind::Margin(_), Edge::Left) if logical_margin => {
                            PropKind::Margin(Side::Start)
                        }
                        (PropKind::Margin(_), Edge::Right) if logical_margin => {
                            PropKind::Margin(Side::End)
                        }
                        (PropKind::Inset(_), Edge::Left) if logical_inset => {
                            PropKind::Inset(Side::Start)
                        }
                        (PropKind::Inset(_), Edge::Right) if logical_inset => {
                            PropKind::Inset(Side::End)
                        }
                        (kind, _) => kind,
                    };
                    layout_slots.insert(SlotKey::Side(group, edge as u8), (prop, kind, calls));
                }
            }
            SlotSpec::FourAxis(group, make_kind) => {
                for (edge, calls) in Edge::ALL
                    .into_iter()
                    .zip(split_four_calls(&attr.value, ctx))
                {
                    layout_slots.insert(
                        SlotKey::Side(group, edge as u8),
                        (prop, make_kind(Axis::of_edge(edge)), calls),
                    );
                }
            }
            SlotSpec::Inline(group, make_kind) => {
                let ends = [(Edge::Left, Side::Start), (Edge::Right, Side::End)];
                for ((edge, side), calls) in ends.into_iter().zip(split_two_calls(&attr.value, ctx))
                {
                    let key = SlotKey::Side(group, edge as u8);
                    layout_slots.insert(key, (prop, make_kind(side), calls));
                }
            }
            SlotSpec::AllBorders => {
                let mut calls = Vec::new();
                expr_var_calls(&attr.value, ctx, &mut calls);
                for edge in Edge::ALL {
                    layout_slots.insert(
                        SlotKey::Side(SlotGroup::Border, edge as u8),
                        (
                            prop,
                            PropKind::PaddingLike(Axis::of_edge(edge)),
                            calls.clone(),
                        ),
                    );
                }
            }
            SlotSpec::Flex => {
                let calls = if let Some((_, _, basis)) = crate::values::flex_longhands(&attr.value)
                {
                    parse_vars_at(&basis, ctx.reach)
                } else {
                    let mut c = Vec::new();
                    expr_var_calls(&attr.value, ctx, &mut c);
                    c
                };
                layout_slots.insert(
                    SlotKey::Named("flex-basis"),
                    (prop, PropKind::Size(Axis::Y), calls),
                );
            }
            SlotSpec::Gap => {
                let [row_calls, col_calls] = split_two_calls(&attr.value, ctx);
                layout_slots.insert(
                    SlotKey::Named("row-gap"),
                    (prop, PropKind::Gap(Axis::Y), row_calls),
                );
                layout_slots.insert(
                    SlotKey::Named("column-gap"),
                    (prop, PropKind::Gap(Axis::X), col_calls),
                );
            }
        }
    }

    let mut own_incoming = Vec::new();
    if has_solving_host(ctx.reach) {
        for (prop, kind, calls) in layout_slots.into_values() {
            let mut found = Vec::new();
            resolve_own_incoming(
                &calls,
                ctx.reach,
                own_decls,
                ancestors,
                &mut BTreeSet::new(),
                &mut found,
            );
            for (_, side, read_reach) in found {
                if has_solving_host(read_reach) {
                    own_incoming.push(RowRead { prop, kind, side });
                }
            }
        }
    }

    let mut live_top: Option<LiveTop> = None;
    for calls in length_by_id.values() {
        if let Some(hit) = calls_live_top(calls, own_decls, ancestors, track, &mut BTreeSet::new())
        {
            if matches!(hit, LiveTop::SelfNode) {
                live_top = Some(hit);
                break;
            }
            live_top.get_or_insert(hit);
        }
    }

    NodeReads {
        own_incoming,
        live_top,
    }
}

/// Record effective length-row `VarCall`s keyed by each lowered `StyleId`, so
/// later shorthand or longhand rows override earlier ones accurately.
fn record_length_row(
    attr: &Attr,
    prop: &str,
    ctx: VarReach<'_>,
    out: &mut BTreeMap<u16, Vec<VarCall>>,
) {
    match tags::attr_valued(prop, &attr.value) {
        Some(AttrTarget::Styles(ids)) => {
            let dim_ids: Vec<u16> = ids
                .iter()
                .filter(|id| {
                    matches!(
                        id.codec(),
                        StyleCodec::Dimension | StyleCodec::ObjectPosition
                    )
                })
                .map(|id| *id as u16)
                .collect();
            if dim_ids.is_empty() {
                return;
            }
            if dim_ids.len() == 4 {
                for (id, calls) in dim_ids.into_iter().zip(split_four_calls(&attr.value, ctx)) {
                    out.insert(id, calls);
                }
            } else if dim_ids.len() == 2
                && matches!(
                    prop,
                    "gap" | "padding-inline" | "margin-inline" | "inset-inline"
                )
            {
                for (id, calls) in dim_ids.into_iter().zip(split_two_calls(&attr.value, ctx)) {
                    out.insert(id, calls);
                }
            } else {
                let mut calls = Vec::new();
                expr_var_calls(&attr.value, ctx, &mut calls);
                for id in dim_ids {
                    out.insert(id, calls.clone());
                }
            }
        }
        Some(AttrTarget::Flex) => {
            let calls = if let Some((_, _, basis)) = crate::values::flex_longhands(&attr.value) {
                parse_vars_at(&basis, ctx.reach)
            } else {
                let mut c = Vec::new();
                expr_var_calls(&attr.value, ctx, &mut c);
                c
            };
            out.insert(exact_kernel::StyleId::FlexBasis as u16, calls);
        }
        Some(AttrTarget::Shorthand) => {
            let dim_ids: Vec<u16> = crate::shorthands::rows(prop)
                .iter()
                .filter(|id| {
                    matches!(
                        id.codec(),
                        StyleCodec::Dimension | StyleCodec::ObjectPosition
                    )
                })
                .map(|id| *id as u16)
                .collect();
            if !dim_ids.is_empty() {
                let mut calls = Vec::new();
                expr_var_calls(&attr.value, ctx, &mut calls);
                for id in dim_ids {
                    out.insert(id, calls.clone());
                }
            }
        }
        _ => {}
    }
}

const SOLVED_HOSTS_CLAUSE: &str = "on native hosts whose layout Exact solves (not in a browser, which resolves the read by CSS inheritance)";

fn check_moves_reader(
    tag: &str,
    span: Span,
    rtl: Option<bool>,
    r_info: RouteInfo,
    info: &BoxInfo,
    state: &State<'_>,
    reads: &NodeReads<'_>,
) -> Option<LowerError> {
    if reads.own_incoming.is_empty() {
        return None;
    }

    let eval_parent = if r_info.is_route {
        ParentBox::Viewport
    } else {
        state.parent
    };
    let flex_main_axis = match eval_parent {
        ParentBox::Flex { horizontal, .. } if !info.out_of_flow && !info.is_bar => {
            Some(if horizontal { Axis::X } else { Axis::Y })
        }
        _ => None,
    };

    let warn = |message: String| {
        Some(LowerError {
            id: "lower-value-moves-reader",
            message,
            span,
        })
    };

    // Shape 1: same box's margin or layout-moving inset on that side.
    for read in &reads.own_incoming {
        let read_edge = side_to_edge(read.side, rtl);
        let side = read.side.name();
        match read.kind {
            // A logical margin is on the read's side where both are the
            // same side, or where the direction places both on one edge.
            PropKind::Margin(margin)
                if margin == read.side
                    || read_edge.is_some() && side_to_edge(margin, rtl) == read_edge =>
            {
                return warn(format!(
                    "`{}` on this `{tag}` reads its own `{side}` observation, which moves that same edge and can oscillate {SOLVED_HOSTS_CLAUSE}: use `padding` instead of `margin`, capture the observation on a fixed ancestor (`--inset=\"…\"`), or read a raw target such as `var(--exact-owner-safe-area-inset-{side})` (LLP 1123 D9)",
                    read.prop
                ));
            }
            PropKind::Inset(inset)
                if info.position.inset_moves_layout()
                    && (inset == read.side
                        || read_edge.is_some() && side_to_edge(inset, rtl) == read_edge) =>
            {
                return warn(format!(
                    "`{}` on this `{tag}` reads its own `{side}` observation, which moves that same edge and can oscillate {SOLVED_HOSTS_CLAUSE}: pad an outer container instead of insetting this box, capture the observation on a fixed ancestor (`--inset=\"…\"`), or read a raw target such as `var(--exact-owner-safe-area-inset-{side})` (LLP 1123 D9)",
                    read.prop
                ));
            }
            _ => {}
        }
    }

    // Shape 2 & Shape 3: layout property changing this box's size on the read's axis.
    for read in &reads.own_incoming {
        let axis = Axis::of_side(read.side);
        let prop_axis = match read.kind {
            PropKind::Margin(side) => Axis::of_side(side),
            PropKind::Inset(_) => continue,
            PropKind::Size(_) if matches!(read.prop, "flex" | "flex-basis") => {
                let Some(main) = flex_main_axis else { continue };
                main
            }
            PropKind::Size(a) => a,
            PropKind::PaddingLike(a) => {
                if !info.padding_changes_size(a, eval_parent) {
                    continue;
                }
                a
            }
            PropKind::Gap(a) => {
                if !info.is_auto_size(a, eval_parent) {
                    continue;
                }
                a
            }
        };
        if prop_axis != axis {
            continue;
        }

        let side = read.side.name();
        let axis_word = axis.word();
        // Raw observations in `-exact-additional-safe-area` / `-exact-safe-area-padding`
        // evaluate to `0` (LLP 1123 D5 / `reservation.rs`), so never suggest them there.
        let is_reservation = matches!(
            read.prop,
            "-exact-additional-safe-area" | "-exact-safe-area-padding"
        );
        if let Some(how) = alignment_on_axis(info, eval_parent, axis, read.side, rtl, state.rtl) {
            let repair = match (matches!(read.kind, PropKind::PaddingLike(_)), is_reservation) {
                (true, true) => {
                    "capture the observation on a fixed ancestor (`--inset=\"…\"`), or give the box a fixed `border-box` size on that axis".to_owned()
                }
                (true, false) => format!(
                    "capture the observation on a fixed ancestor (`--inset=\"…\"`), give the box a fixed `border-box` size on that axis, or read a raw target such as `var(--exact-owner-safe-area-inset-{side})`"
                ),
                (false, true) => {
                    "capture the observation on a fixed ancestor (`--inset=\"…\"`)".to_owned()
                }
                (false, false) => format!(
                    "capture the observation on a fixed ancestor (`--inset=\"…\"`), or read a raw target such as `var(--exact-owner-safe-area-inset-{side})`"
                ),
            };
            return warn(format!(
                "`{}` on this `{tag}` reads its own `{side}` observation while the box is {how} {axis_word}, so changing its layout moves the box itself and can oscillate {SOLVED_HOSTS_CLAUSE}: {repair} (LLP 1123 D9)",
                read.prop
            ));
        }
        // A fitted sheet's own root (or preferred-width route root) sizes its host allocation.
        if (r_info.fitted_y && axis == Axis::Y)
            || (r_info.width_follows_preferred && axis == Axis::X)
        {
            let (kind_desc, fixed_tip) = if axis == Axis::Y {
                (
                    "this fitted sheet sizes to its content vertically",
                    "give the sheet a fixed detent",
                )
            } else {
                (
                    "this route sizes to its preferred content width horizontally",
                    "give the route a definite width",
                )
            };
            let repair = if is_reservation {
                format!(
                    "{fixed_tip}, or capture the observation on a fixed ancestor (`--inset=\"…\"`)"
                )
            } else {
                format!("{fixed_tip}, capture the observation on a fixed ancestor (`--inset=\"…\"`), or read a raw target such as `var(--exact-owner-safe-area-inset-{side})`")
            };
            return warn(format!(
                "`{}` on this `{tag}` reads its own `{side}` observation while {kind_desc}, so changing its size resizes the route and can oscillate {SOLVED_HOSTS_CLAUSE}: {repair} (LLP 1123 D9)",
                read.prop
            ));
        }
        if !info.out_of_flow {
            let ancestor = match axis {
                Axis::X => state.sizes_x,
                Axis::Y => state.sizes_y,
            };
            if let Some(anc_tag) = ancestor {
                let repair = if is_reservation {
                    format!("give `{anc_tag}` a definite size on that axis, or capture the observation on a fixed ancestor (`--inset=\"…\"`)")
                } else {
                    format!("give `{anc_tag}` a definite size on that axis, capture the observation on a fixed ancestor (`--inset=\"…\"`), or read a raw target such as `var(--exact-owner-safe-area-inset-{side})`")
                };
                return warn(format!(
                    "`{}` on this `{tag}` reads its own `{side}` observation while its ancestor `{anc_tag}` sizes to it {axis_word}, so changing its size resizes `{anc_tag}` and can oscillate {SOLVED_HOSTS_CLAUSE}: {repair} (LLP 1123 D9)",
                    read.prop
                ));
            }
        }
    }

    None
}

fn check_observed_max(tag: &str, span: Span, reads: &NodeReads<'_>) -> Option<LowerError> {
    let origin = reads.live_top.as_ref()?;
    let message = match origin {
        LiveTop::SelfNode => format!(
            "this `{tag}` inside a scroller reads the top safe area live under a route's large title: as the title collapses on scroll, the top inset shrinks and the box's layout shifts with it. Write `-exact-safe-area-track=\"observed-max\"` on this `{tag}` to hold the route's largest top inset for the current configuration while keeping geometry readouts live (LLP 1123 D9)"
        ),
        LiveTop::Ancestor(name) => format!(
            "this `{tag}` inside a scroller reads the top safe area live through `{name}` under a route's large title: as the title collapses on scroll, the top inset shrinks and the box's layout shifts with it. Write `-exact-safe-area-track=\"observed-max\"` on the element declaring `{name}` to hold the route's largest top inset for the current configuration while keeping geometry readouts live (LLP 1123 D9)"
        ),
    };
    Some(LowerError {
        id: "lower-safe-area-observed-max",
        message,
        span,
    })
}
