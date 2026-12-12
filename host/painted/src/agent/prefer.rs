//! The agent's `prefer` operation (LLP 1012 §3; LLP 1061 D5; LLP 1069.000 D6; LLP 1078 D7; LLP 1121 D13).
use super::malformed;
use crate::{presenter::Presenter, surfaces::tier::AGENT_TIER};
use exact_runner::{json::error, DataSource};
use std::{ptr::fn_addr_eq, sync::atomic::Ordering::Relaxed};

const STEPS: usize = 9;
/// The step that pins the modes, after every fact (LLP 1121 D13).
const MODES: usize = STEPS - 1;
type Fold = (exact_runner::Posture, u32, u32, Vec<exact_kernel::Rect>);

struct PreferState {
    fold: Option<Fold>,
    preferences: exact_runner::Preferences,
    /// The drive's GPU tier, and each loaded module's own where a rollback puts them back.
    retier: Option<(u8, Vec<(String, u8)>)>,
    page: exact_runner::Page,
    frame_partitions: Option<fn() -> Option<bool>>,
    presented: Option<Option<bool>>,
    root_font_size: Option<f64>,
    text_scale: Option<f32>,
    display_scale: Option<f32>,
    system_scheme: Option<bool>,
    modes: Vec<(String, String)>,
}

/// `prefer` (LLP 1061 D5; LLP 1069.000 D6): the device facts by their web
/// names, grouped as LLP 1069.007 D2 groups them — `media`, the display
/// preferences `exactViewport()` answers (the scheme is also the system
/// appearance `setScheme("system")` follows); `page`, what `exactPage()`
/// answers and the root font size; `fold` (LLP 1078 D7), the posture and
/// the segment grid this host, having no fold, makes by splitting its
/// viewport evenly with the gap centred on each divider. A fact not named
/// stays as it is; a refused command puts back every fact and substitute it
/// changed ([`rollback`]).
pub(super) fn prefer<D: DataSource>(p: &mut Presenter<D>, line: &str) -> String {
    let request: serde_json::Value = serde_json::from_str(line).unwrap_or_default();
    let empty = serde_json::Map::new();
    let group = |name: &str| request.get(name).and_then(|m| m.as_object());
    let (media, page_facts, fold) = (group("media"), group("page"), group("fold"));
    let mode = group("mode");
    if media.is_none() && page_facts.is_none() && fold.is_none() && mode.is_none() {
        return malformed(
            "prefer needs media, page, fold or mode: {\"prefers-reduced-motion\": \"reduce\", …}",
        );
    }
    // @ref LLP 1121 D13 — the mode group: checked before any fact is set,
    // set after every other one in one commit; the scheme stays the system's.
    let pins: Vec<(&str, &str)> = mode
        .into_iter()
        .flatten()
        .map(|(axis, value)| (axis.as_str(), value.as_str().unwrap_or_default()))
        .collect();
    if let Err(e) = mode.map_or(Ok(()), |_| p.host().runner().check_modes(&pins)) {
        return error(&format!("prefer mode: {e:?}"));
    }
    let next_fold = match fold.map(|f| parse_fold(p, f)).transpose() {
        Ok(fold) => fold,
        Err(e) => return e,
    };
    let (media, page_facts) = (media.unwrap_or(&empty), page_facts.unwrap_or(&empty));
    let mut preferences = p.host().runner().viewport().preferences;
    let mut page = p.host().runner().page();
    let mut root_font_size = None;
    let mut display_scale = None;
    let mut retier = None;
    let mut presented = None;
    let mut dark = p.scheme.1;
    let mut pointer_set = false;
    let mut hover_set = false;
    let mut any_pointer: Option<u8> = None;
    let mut any_hover: Option<bool> = None;
    for (name, value) in media {
        match (name.as_str(), value.as_str().unwrap_or_default()) {
            ("prefers-reduced-motion", v @ ("reduce" | "no-preference")) => {
                preferences.reduced_motion = v == "reduce"
            }
            ("prefers-reduced-transparency", v @ ("reduce" | "no-preference")) => {
                preferences.reduced_transparency = v == "reduce"
            }
            ("prefers-contrast", v @ ("more" | "less" | "custom" | "no-preference")) => {
                preferences.contrast = match v {
                    "more" => exact_runner::Contrast::More,
                    "less" => exact_runner::Contrast::Less,
                    "custom" => exact_runner::Contrast::Custom,
                    _ => exact_runner::Contrast::NoPreference,
                }
            }
            ("prefers-color-scheme", v @ ("light" | "dark")) => dark = v == "dark",
            // @ref LLP 1132 D10 — the primary input, as a touch screen or a mouse sets them.
            ("pointer", v @ ("fine" | "coarse" | "none")) => {
                pointer_set = true;
                preferences.pointer = match v {
                    "coarse" => exact_runner::Pointer::Coarse,
                    "none" => exact_runner::Pointer::None,
                    _ => exact_runner::Pointer::Fine,
                }
            }
            ("hover", v @ ("hover" | "none")) => {
                hover_set = true;
                preferences.hover = match v {
                    "none" => exact_runner::Hover::None,
                    _ => exact_runner::Hover::Hover,
                }
            }
            // @ref LLP 1069.000 D6 — every pointer accuracy and hover capability present.
            ("any-pointer", v) if parse_any_pointer(v).is_some() => {
                any_pointer = parse_any_pointer(v);
            }
            ("any-hover", v @ ("hover" | "none")) => any_hover = Some(v == "hover"),
            // @ref LLP 1100 D10 — this host draws sRGB and SDR only.
            ("color-gamut", "srgb") | ("dynamic-range", "standard") => {}
            ("color-gamut" | "dynamic-range", v) => {
                return error(&format!(
                    "prefer: {name}: {v}: this host draws sRGB and standard dynamic range only"
                ))
            }
            _ => {
                let message = format!("prefer: {name}: {value} is not a preference this host sets");
                // A real preference this host does not set stays a delivery refusal.
                return if name == "display-mode" {
                    error(&message)
                } else {
                    malformed(&message)
                };
            }
        }
    }
    if let Err(message) = apply_any_input(
        &mut preferences,
        pointer_set,
        hover_set,
        any_pointer,
        any_hover,
    ) {
        return error(&message);
    }
    for (name, value) in page_facts {
        let text = value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string());
        match (name.as_str(), text.as_str()) {
            ("screen-reader", v @ ("on" | "off" | "unknown")) => {
                preferences.screen_reader = match v {
                    "on" => exact_runner::ScreenReader::On,
                    "off" => exact_runner::ScreenReader::Off,
                    _ => exact_runner::ScreenReader::Unknown,
                };
            }
            ("visibility-state", v @ ("visible" | "hidden")) => page.hidden = v == "hidden",
            ("online", v @ ("true" | "false")) => page.on_line = v == "true",
            ("can-share", v @ ("true" | "false")) => page.can_share = v == "true",
            ("can-share-files", v @ ("true" | "false")) => page.can_share_files = v == "true",
            ("can-share-pictures", v @ ("true" | "false")) => page.can_share_pictures = v == "true",
            ("can-open-files", v @ ("true" | "false")) => page.can_open_files = v == "true",
            // @ref LLP 1020.002 D1 — false here, where no iframe loads.
            ("iframe-partition", v @ ("true" | "false")) => page.iframe_partition = v == "true",
            ("frozen", v @ ("true" | "false")) => page.frozen = v == "true",
            ("has-focus", v @ ("true" | "false")) => page.has_focus = v == "true",
            // @ref LLP 1069.000 D6 — held at the value named; no animation moves.
            ("presented", v @ ("true" | "false")) => presented = Some(v == "true"),
            // @ref LLP 1139.003 D2 — the fact, and the modules' tier: their
            // renderers are made again at the new rung.
            ("gpu-tier", v @ ("high" | "mid" | "low")) => {
                page.gpu_tier = exact_runner::page::GPU_TIERS
                    .iter()
                    .position(|t| *t == v)
                    .unwrap_or(0) as u8;
                retier = Some(page.gpu_tier);
            }
            ("root-font-size", v) if v.parse::<f64>().is_ok_and(|n| n.is_finite() && n > 0.0) => {
                root_font_size = v.parse::<f64>().ok()
            }
            // @ref LLP 1115.000 D10.3 — the pixels a point this host draws at.
            ("display-scale", v) if v.parse::<f32>().is_ok_and(|n| n.is_finite() && n > 0.0) => {
                display_scale = v.parse::<f32>().ok()
            }
            _ => {
                let message = format!("prefer: {name}: {value} is not a page fact this host sets");
                // A real page fact this host does not set stays a delivery refusal.
                return if ["keyboard-navigation", "bold-text", "ask-siri"].contains(&name.as_str())
                {
                    error(&message)
                } else {
                    malformed(&message)
                };
            }
        }
    }
    // The runner's own check, which reads the app's percentage: its refusal changes nothing.
    let fits = |px: f64| p.host().runner().root_font_size_fits(px);
    if let Some(px) = root_font_size.filter(|&px| !fits(px)) {
        return error(&p.set_root_font_size(px).expect("a size that does not fit"));
    }
    // An error a sync earlier in this turn left refuses the command before it changes anything,
    // as it would refuse any other, unless it is the page refusing the primary module's tier and
    // the command names the tier that ends it. That one goes to the journal, and this command's
    // own sync decides its reply.
    if let Some(e) = p.surfaces.error.take() {
        let shown = p.host().runner().page().gpu_tier;
        let tier_refused = p.surfaces.tier().is_some_and(|t| t != shown);
        if retier.is_none() || !tier_refused {
            return super::refusal("gpu", &e).to_string();
        }
        p.host_mut().log(format!("gpu: {e}"));
    }
    preferences.dark = dark;
    if let Some(px) = root_font_size.filter(|_| p.device().is_some()) {
        preferences.accessibility_text_size = (px / 16.0) >= 1.3;
    }
    let text_scale = root_font_size
        .filter(|_| {
            crate::paint::look::material()
                || p.has_bars()
                || crate::fields::hosting().is_some()
                || p.device().is_some()
        })
        .map(|px| (px / 16.0) as f32);
    let next = PreferState {
        fold: next_fold,
        preferences,
        retier: retier.map(|c| (c, Vec::new())),
        page,
        frame_partitions: p
            .frame_partitions
            .filter(|_| !page_facts.contains_key("iframe-partition")),
        presented: presented.map(Some),
        root_font_size,
        text_scale,
        display_scale,
        system_scheme: media.contains_key("prefers-color-scheme").then_some(dark),
        modes: pins.iter().map(|&(a, v)| (a.into(), v.into())).collect(),
    };
    let mut before = read_state(p, &next);
    let surfaces = p.surfaces.prefer_snapshot();
    p.hold_published_bindings();
    let mut measured = Vec::with_capacity(STEPS + 1);
    if let Err(e) = apply(p, &next, &mut measured, &mut before.modes) {
        return error(&unwound(e, rollback(p, &before, measured, None)));
    }
    let (preferences, page) = (
        p.host().runner().viewport().preferences,
        p.host().runner().page(),
    );
    let keyword = |on: bool| if on { "reduce" } else { "no-preference" };
    let fold = p.host().runner().viewport().fold;
    let (any_pointer_reply, any_hover_reply) = any_input_keywords(preferences);
    let reply = serde_json::json!({"media": {
        "prefers-reduced-motion": keyword(preferences.reduced_motion),
        "prefers-reduced-transparency": keyword(preferences.reduced_transparency),
        "prefers-contrast": preferences.contrast.keyword(),
        "prefers-color-scheme": if p.scheme.1 { "dark" } else { "light" },
        "color-gamut": "srgb",
        "dynamic-range": "standard",
        "pointer": preferences.pointer.keyword(),
        "hover": preferences.hover.keyword(),
        "any-pointer": any_pointer_reply,
        "any-hover": any_hover_reply,
    }, "page": {
        "visibility-state": page.visibility_state(),
        "online": page.on_line,
        "can-share": page.can_share,
        "can-share-files": page.can_share_files,
        "can-share-pictures": page.can_share_pictures,
        "can-open-files": page.can_open_files,
        "iframe-partition": page.iframe_partition,
        "has-focus": page.has_focus,
        "frozen": page.frozen,
        "presented": p.host().runner().presented().value(),
        "root-font-size": p.host().runner().root_font_size(),
        "screen-reader": preferences.screen_reader.keyword(),
        "display-scale": p.host().runner().display_scale(),
        "gpu-tier": page.gpu_tier(),
    }, "fold": {
        "device-posture": fold.posture.keyword(),
        "horizontal-viewport-segments": fold.cols,
        "vertical-viewport-segments": fold.rows,
        "viewport-segments": p.host().kernel().env().segments.iter().map(|r| [r.x, r.y, r.width, r.height]).collect::<Vec<_>>(),
    }, "mode": p.host().runner().modes().into_iter().map(|(a, v)| (a, v.into())).collect::<serde_json::Map<String, serde_json::Value>>()})
    .to_string();
    // The surface sync follows the steps as one more: the page takes the tier of a module it opens.
    measured.push(p.host().runner().measured());
    let synced_from = p.host().runner().page();
    p.sync_surfaces();
    if let Some(e) = p.surfaces.error.take() {
        let back = rollback(p, &before, measured, Some(synced_from));
        let back = back.and(p.restore_surfaces(&surfaces).map_or(Ok(()), Err));
        return super::refusal("gpu", &unwound(e, back)).to_string();
    }
    reply
}

/// A refusal's message, saying so when what the command changed could not all be put back.
fn unwound(e: String, back: Result<(), String>) -> String {
    match back {
        Ok(()) => e,
        Err(r) => format!("{e}; what prefer changed was not all put back: {r}"),
    }
}

/// Put `b` back from the last step applied down to the first: `measured` holds what layout made
/// of the facts before each. `synced`, when the surface sync followed every step, is the page as
/// the steps left it, whose GPU tier goes back first. Each step's commit reads the geometry
/// that stood with the facts it restores, and nothing observes layout until every fact is back.
/// Then the geometry facts' delivery is as it was, so the layout that returns delivers none,
/// while an observer that reported a step's layout reports the return, as the web's do when its
/// emulation is undone. Of the surface bindings the command made, each live canvas binds only
/// its last.
fn rollback<D: DataSource>(
    p: &mut Presenter<D>,
    b: &PreferState,
    measured: Vec<exact_runner::Measured>,
    synced: Option<exact_runner::Page>,
) -> Result<(), String> {
    assert!(!measured.is_empty() && measured.len() <= STEPS + 1);
    assert_eq!(
        synced.is_some(),
        measured.len() > STEPS,
        "the sync follows every step"
    );
    let refused = p.unobserved(|p| {
        let mut refused = None;
        for (step, m) in measured.iter().enumerate().rev() {
            p.host_mut().runner_mut().hold_measured(Some(m));
            let back = match synced {
                Some(page) if step == STEPS => p.set_page(page),
                _ => set(p, b, step, true),
            };
            refused = refused.or(back);
        }
        refused
    });
    let first = measured
        .into_iter()
        .next()
        .expect("measured before the first step");
    if refused.is_some() {
        p.host_mut().runner_mut().hold_measured(None);
    } else {
        p.host_mut().runner_mut().restore_measured(first);
    }
    p.keep_last_bindings();
    let refused = refused.or(p.after_commit());
    if refused.is_none() && cfg!(debug_assertions) {
        let a = read_state(p, b);
        assert!(a.fold == b.fold && a.preferences == b.preferences && a.page == b.page);
        assert!(
            a.presented == b.presented
                && match (&a.retier, &b.retier) {
                    // A module the refused command opened is unloaded after (`restore_surfaces`).
                    (Some((agent, now)), Some((was, each))) =>
                        agent == was && each.iter().all(|m| now.contains(m)),
                    (now, was) => now.is_none() && was.is_none(),
                }
        );
        assert!(a.system_scheme == b.system_scheme && a.display_scale == b.display_scale);
        assert!(b.display_scale.is_none_or(|s| p.brush.scale == s));
        assert!(a.root_font_size.map(|x| x as f32) == b.root_font_size.map(|x| x as f32));
        assert!(a.text_scale == b.text_scale);
        assert!(match (a.frame_partitions, b.frame_partitions) {
            (Some(x), Some(y)) => fn_addr_eq(x, y),
            (x, y) => x.is_none() && y.is_none(),
        });
    }
    refused.map_or(Ok(()), Err)
}

fn read_state<D: DataSource>(p: &Presenter<D>, s: &PreferState) -> PreferState {
    let (r, f) = (p.host().runner(), p.host().runner().viewport().fold);
    let segs = &p.host().kernel().env().segments;
    PreferState {
        fold: s
            .fold
            .as_ref()
            .map(|_| (f.posture, f.cols, f.rows, segs.clone())),
        preferences: r.viewport().preferences,
        retier: (s.retier.as_ref()).map(|_| (AGENT_TIER.load(Relaxed) as u8, p.surfaces.tiers())),
        page: r.page(),
        frame_partitions: p.frame_partitions,
        presented: s.presented.map(|_| r.presented().preferred),
        root_font_size: s.root_font_size.map(|_| r.host_root_font_size()),
        text_scale: s.text_scale.map(|_| p.text_scale()),
        display_scale: s.display_scale.map(|_| r.display_scale() as f32),
        system_scheme: s.system_scheme.map(|_| p.scheme.1),
        modes: Vec::new(),
    }
}

/// Apply `s` in main's setter order, taking before each step what layout made of the facts,
/// which a rollback puts that step back against: the last taken is the refused step's. The
/// named mode axes are read just before their step, so a rollback leaves alone any other an
/// earlier step's action set.
fn apply<D: DataSource>(
    p: &mut Presenter<D>,
    s: &PreferState,
    measured: &mut Vec<exact_runner::Measured>,
    before_modes: &mut Vec<(String, String)>,
) -> Result<(), String> {
    for step in 0..STEPS {
        measured.push(p.host().runner().measured());
        if step == MODES {
            let named = |(axis, _): &(String, String)| s.modes.iter().any(|(n, _)| n == axis);
            *before_modes = p
                .host()
                .runner()
                .modes()
                .into_iter()
                .filter(named)
                .collect();
        }
        if let Some(e) = set(p, s, step, false) {
            return Err(e);
        }
    }
    Ok(())
}

/// Step `step` of `s`, one of main's setters; `back` when it puts a fact back.
fn set<D: DataSource>(
    p: &mut Presenter<D>,
    s: &PreferState,
    step: usize,
    back: bool,
) -> Option<String> {
    let (w, h) = p.viewport();
    match step {
        0 => (s.fold.as_ref()).and_then(|f| p.set_segments(f.0, f.1, f.2, f.3.clone())),
        1 => p.set_preferences(s.preferences),
        2 => s.retier.as_ref().and_then(|(code, each)| {
            p.retier_surfaces(*code, each);
            None
        }),
        3 => {
            let refused = p.prefer_page(s.page, s.frame_partitions.is_none());
            if back {
                p.frame_partitions = s.frame_partitions;
            }
            refused
        }
        4 => s.presented.and_then(|v| p.prefer_presented(v)),
        5 => {
            if let Some(px) = s.root_font_size {
                if let Some(e) = p.set_root_font_size(px) {
                    return Some(e);
                }
            }
            s.text_scale.and_then(|scale| p.set_agent_text_scale(scale))
        }
        6 => s.display_scale.and_then(|d| p.resize_scaled(w, h, d)),
        7 => s.system_scheme.and_then(|d| {
            p.set_system_scheme(d);
            None
        }),
        MODES if !s.modes.is_empty() => {
            let pins: Vec<_> = s.modes.iter().map(|(a, v)| (&**a, &**v)).collect();
            p.set_modes(&pins).map(|e| format!("prefer mode: {e}"))
        }
        _ => None,
    }
}

/// The `fold` group: `posture` (`folded` | `continuous`), `cols` and `rows`
/// (each at least 1), `gap` (points, 0 by default); the rects are the even
/// split of the viewport. Each refusal names its fact (LLP 1078 D10).
fn parse_fold<D: DataSource>(
    p: &Presenter<D>,
    fold: &serde_json::Map<String, serde_json::Value>,
) -> Result<Fold, String> {
    let current = p.host().runner().viewport().fold;
    let (mut posture, mut cols, mut rows, mut gap) =
        (current.posture, current.cols, current.rows, 0.0);
    for (name, value) in fold {
        let count = || value.as_u64().and_then(|n| u32::try_from(n).ok());
        match name.as_str() {
            "posture" => match value.as_str().and_then(exact_runner::Posture::from_keyword) {
                Some(p) => posture = p,
                None => {
                    return Err(malformed(&format!(
                        "prefer: posture: {value} is folded or continuous"
                    )))
                }
            },
            "cols" => match count() {
                Some(n) => cols = n,
                None => {
                    return Err(malformed(&format!(
                        "prefer: segments: {value} columns is not a count"
                    )))
                }
            },
            "rows" => match count() {
                Some(n) => rows = n,
                None => {
                    return Err(malformed(&format!(
                        "prefer: segments: {value} rows is not a count"
                    )))
                }
            },
            "gap" => match value.as_f64() {
                Some(g) => gap = g,
                None => {
                    return Err(malformed(&format!(
                        "prefer: segments: gap {value} is not a length"
                    )))
                }
            },
            _ => {
                return Err(malformed(&format!(
                    "prefer: {name} is not a fold fact this host sets"
                )))
            }
        }
    }
    let (wf, hf) = (f64::from(p.viewport().0), f64::from(p.viewport().1));
    let rects = exact_runner::viewport::even_segments(wf, hf, cols, rows, gap)
        .map_err(|e| error(&format!("prefer: {e}")))?
        .into_iter()
        .map(|[x, y, w, h]| exact_kernel::Rect::new(x as f32, y as f32, w as f32, h as f32))
        .collect();
    // `set_segments` refuses it too; refused here, nothing is applied that a rollback would
    // have to put back through it.
    if p.has_hinge() {
        return Err(error("the device decides (it has a fold)"));
    }
    Ok((posture, cols, rows, rects))
}

fn parse_any_pointer(value: &str) -> Option<u8> {
    let mut words = value.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some("none"), None, None) => Some(0),
        (Some("coarse"), None, None) => Some(exact_runner::Preferences::EXTRA_COARSE),
        (Some("fine"), None, None) => Some(exact_runner::Preferences::EXTRA_FINE),
        (Some("coarse"), Some("fine"), None) | (Some("fine"), Some("coarse"), None) => {
            Some(exact_runner::Preferences::EXTRA_COARSE | exact_runner::Preferences::EXTRA_FINE)
        }
        _ => None,
    }
}

fn any_pointer_keyword(mask: u8) -> &'static str {
    match mask & (exact_runner::Preferences::EXTRA_COARSE | exact_runner::Preferences::EXTRA_FINE) {
        0 => "none",
        1 => "coarse",
        2 => "fine",
        _ => "coarse fine",
    }
}

fn apply_any_input(
    preferences: &mut exact_runner::Preferences,
    pointer_set: bool,
    hover_set: bool,
    any_pointer: Option<u8>,
    any_hover: Option<bool>,
) -> Result<(), String> {
    use exact_runner::{Hover, Pointer, Preferences};
    let ptr_mask = Preferences::EXTRA_COARSE | Preferences::EXTRA_FINE;
    let primary_ptr = match preferences.pointer {
        Pointer::Coarse => Preferences::EXTRA_COARSE,
        Pointer::Fine => Preferences::EXTRA_FINE,
        Pointer::None => 0,
    };
    if let Some(ap) = any_pointer {
        if ap & primary_ptr != primary_ptr {
            return Err(format!(
                "prefer: any-pointer {}: must include the primary pointer ({})",
                any_pointer_keyword(ap),
                preferences.pointer.keyword()
            ));
        }
        preferences.extra_input = (preferences.extra_input & !ptr_mask) | (ap & !primary_ptr);
    } else if pointer_set {
        preferences.extra_input &= !ptr_mask;
    }
    if let Some(ah) = any_hover {
        if !ah && preferences.hover == Hover::Hover {
            return Err(
                "prefer: any-hover none: cannot be none while the primary input hovers".into(),
            );
        }
        preferences.extra_input = (preferences.extra_input & !Preferences::EXTRA_HOVER)
            | if ah && preferences.hover == Hover::None {
                Preferences::EXTRA_HOVER
            } else {
                0
            };
    } else if hover_set {
        preferences.extra_input &= !Preferences::EXTRA_HOVER;
    }
    Ok(())
}

fn any_input_keywords(preferences: exact_runner::Preferences) -> (&'static str, &'static str) {
    use exact_runner::{Hover, Pointer, Preferences};
    let primary_ptr = match preferences.pointer {
        Pointer::Coarse => Preferences::EXTRA_COARSE,
        Pointer::Fine => Preferences::EXTRA_FINE,
        Pointer::None => 0,
    };
    let primary_hov = if preferences.hover == Hover::Hover {
        Preferences::EXTRA_HOVER
    } else {
        0
    };
    let mask = (preferences.extra_input & 7) | primary_ptr | primary_hov;
    let hover = if mask & Preferences::EXTRA_HOVER != 0 {
        "hover"
    } else {
        "none"
    };
    (any_pointer_keyword(mask), hover)
}
