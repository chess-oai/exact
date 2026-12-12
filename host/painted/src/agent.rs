//! The agent API's presenter half (LLP 1012), over stdio: the same
//! protocol as the macOS presenter's `Agent.swift`, so `scripts/agent.mjs`
//! drives this host with the carrier it already has. Under `EXACT_AGENT=1`
//! the driver owns the process: requests arrive as JSON lines on stdin,
//! replies leave as JSON lines on stdout, and the clock is the last `clock`
//! value — no timer advances the runner, the engine is seeked to it.
//! `tree`, `state`, `logs`, and `settle` go to the host; `layout`, `tap`,
//! `type`, `clock`, and `screenshot` are the presenter's.
//!
//! @ref LLP 1015 §5; LLP 1012 §3–§4

pub mod attached;
pub(crate) mod contact;
mod held;
mod prefer;
mod sensors;
#[cfg(any(target_os = "android", test))]
pub(crate) use sensors::hold_framed;
mod state;
mod stdio;

use crate::presenter::Presenter;
use exact_runner::json::{error, field_bool, field_num, field_str, num};
use exact_runner::Align;
use exact_runner::DataSource;
use std::io::Write;

pub(crate) fn native_module_unavailable(host: &str) -> String {
    format!("the {host} host loads no native modules")
}

/// The host this agent runs on, as a refusal names it: the Windows host and
/// the Android reader run this code too.
pub(crate) const HOST_NAME: &str = if cfg!(windows) {
    "Windows"
} else if cfg!(target_os = "android") {
    "Android"
} else {
    "Linux"
};

pub(crate) fn refusal(subsystem: &str, message: &str) -> serde_json::Value {
    let host = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "android") {
        "android"
    } else {
        "linux"
    };
    serde_json::json!({"error":message, "refused":{"host":host, "subsystem":subsystem, "message":message}})
}

/// The driver's `post` (LLP 1139.004 D1): `postMessage(text, surface)` as the
/// page sends it, into canvas `view`'s surface, the named one, or the page's
/// one world. A surface with no live canvas holds it, as it holds the page's.
fn post<D: DataSource>(
    p: &mut Presenter<D>,
    view: Option<u32>,
    surface: Option<String>,
    text: &str,
) -> String {
    let name = match (view, surface) {
        (Some(view), _) => match p.surfaces.surface_of(view) {
            Some(name) => name.to_owned(),
            None => return error(&format!("view {view} has no world")),
        },
        (None, Some(name)) => name,
        (None, None) => {
            let names: Vec<_> = p.surfaces.surface_names().into_iter().collect();
            match names[..] {
                [name] => name.to_owned(),
                [] => return error("post: no world is live; name its surface (post <surface> <text>) to hold the message until one is"),
                _ => return error(&format!("post: {} worlds are live ({}); name one: post <surface> <text>", names.len(), names.join(", "))),
            }
        }
    };
    match p.post_message(&name, text) {
        Ok(()) if p.surfaces.waiting(&name) => {
            serde_json::json!({"posted": name, "delivery": "posted", "held": true}).to_string()
        }
        Ok(()) => serde_json::json!({"posted": name, "delivery": "posted"}).to_string(),
        Err(refused) => error(&format!("post refused: {refused}")),
    }
}

pub(super) fn malformed(message: &str) -> String {
    serde_json::json!({ "error": message, "malformed": true }).to_string()
}

/// Serve requests until stdin closes or `quit` arrives. The first line out
/// is `{"ready":true,"boot":ms,"views":n,"error":null|"…"}`.
pub fn serve<D: DataSource + Default>(
    p: &mut Presenter<D>,
    boot_ms: f64,
    boot_error: Option<&str>,
) -> i32 {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut ready = format!(
        "{{\"ready\":true,\"boot\":{},\"views\":{},\"error\":",
        num(boot_ms),
        p.node_count()
    );
    match boot_error {
        Some(e) => exact_runner::json::quote(e, &mut ready),
        None => ready.push_str("null"),
    }
    ready.push('}');
    let _ = writeln!(out, "{ready}");
    let _ = out.flush();
    p.agent = true;
    stdio::each_request(p, |p, line| {
        if line.trim().is_empty() {
            return true;
        }
        if stdio::carrier_op(line).as_deref() == Some("quit") {
            return false;
        }
        let _ = writeln!(out, "{}", handle(p, line));
        let _ = out.flush();
        true
    });
    let _ = p.pointer_cancel(p.host().now());
    crate::teardown::finish(p, crate::teardown::AGENT_EXIT_BOUND);
    0
}

pub use stdio::{carrier_op, handle, handle_for_window, handle_for_window_at_native_scale};

/// Add the session identity after the host's operation (LLP 1029.000.002 D10).
fn tagged<D: DataSource>(p: &Presenter<D>, _line: &str, reply: String) -> String {
    exact_runner::agent::tagged(p.host().runner(), reply)
}

pub(crate) fn answer<D: DataSource>(p: &mut Presenter<D>, line: &str) -> String {
    // An agent's taps and contacts reach a canvas as a finger, as on the web
    // and iOS. Explicit mouse and desktop contextmenu use device mouse buttons
    // (LLP 1015.000); Android contextmenu is a recognized long press.
    p.agent_finger(!field_bool(line, "contextmenu") && !field_bool(line, "mouse"));
    let reply = answer_line(p, line);
    p.agent_finger(false);
    reply
}
fn answer_line<D: DataSource>(p: &mut Presenter<D>, line: &str) -> String {
    if exact_runner::agent::source_hold_refusal(line).is_some() {
        return held::faults(p, line);
    }
    let id = || field_num(line, "id").map(|n| n as u32);
    let op = field_str(line, "op");
    let q: serde_json::Value = match serde_json::from_str(line) {
        Ok(q) => q,
        // An undecodable `targets` request (`1e400`) must not read as the
        // plain `layout`, which answers every box.
        Err(_) if op.as_deref() == Some("layout") => {
            return malformed("layout: unreadable request");
        }
        Err(_) => serde_json::Value::Null,
    };
    if op.as_deref() == Some("layout") {
        if let Err(err) = crate::presenter::layout_json::parse_layout_snapshot(&q) {
            return err;
        }
    }
    if let Some(view) = id() {
        if q["entity"].is_string()
            || field_bool(line, "world")
            || (q["op"] == "state"
                && p.host()
                    .kernel()
                    .node(view)
                    .is_some_and(|n| n.node_type == exact_kernel::NodeType::Canvas))
        {
            let subsystem = if q["op"] == "screenshot" && q["form"] == "save" {
                "assets"
            } else {
                "gpu"
            };
            let reply = p.surface_request(view, q);
            return reply["error"]
                .as_str()
                .map_or_else(|| reply.to_string(), |e| refusal(subsystem, e).to_string());
        }
    }
    // `tap @t` / `type @t` answer a held device request before any view is
    // looked up (LLP 1069.007 D4).
    if let Some(reply) = p.host_mut().answer_hold(line) {
        // A picker's answer is delivered here (LLP 1069.002 D9).
        p.answer_picker(line, &reply);
        p.answer_date(line, &reply);
        p.answer_save(line, &reply);
        p.answer_document(line, &reply);
        return reply;
    }
    match op.as_deref() {
        Some("tree") => tree(p, line),
        Some("check") => p.agent_check(&q),
        Some("keyboard") => p.agent_keyboard(&q),
        // A display loop's frames where its host records them (LLP 1079.000
        // §6.4); the agent's clock presents none (LLP 1079 D4). `perf
        // <target>` is the runner's.
        Some("perf") if field_bool(line, "frames") => p
            .display_frames_answer(&q)
            .unwrap_or_else(|| r#"{"virtual":true}"#.to_string()),
        // `perf hatches` (LLP 1075.003.000.001 §3.3): the hatches' calls,
        // timed, and what their code counted; a hatched site's row in
        // `perf <target>` names its hatch's calls and time.
        Some("perf") if field_bool(line, "hatches") => p.hatch_perf().to_string(),
        Some("perf") => p.hatch_sites(p.host().agent(line)),
        Some("state") => handle_state(
            p,
            line,
            std::env::var("EXACT_AGENT_STORAGE").ok().as_deref(),
        ),
        Some("layout") => p.layout_request(line, &q, id()),
        Some("tap") => {
            // Input variants use the full JSON parser before any delivery.
            let request: serde_json::Value = match serde_json::from_str(line) {
                Ok(request) => request,
                Err(_) => return malformed("unreadable tap request"),
            };
            // A held state (LLP 1122 D8): the state, not a press.
            if let Some(state) = request.get("holdState") {
                return p.hold_tap(id(), state).to_string();
            }
            // A held contact's phase that says `mouse` (a drag's, review A1)
            // is a contact with the left button held, as `answer` set it up.
            let phased = request.get("phase").is_some();
            if field_bool(line, "contextmenu") || (field_bool(line, "mouse") && !phased) {
                return p
                    .mouse_request(id(), &request)
                    .unwrap_or_else(|e| error(&e));
            }
            if request.get("resize").is_some() {
                return resize(p, &request);
            }
            // The window's close button (`beforeunload`, studio diary R17):
            // the painted presenter closes no window, as the guide says.
            if request.get("close").is_some() {
                return error(&format!("unsupported: the {HOST_NAME} presenter closes no window (no `beforeunload`); close drives a macOS window or the browser's page"));
            }
            if ["drop", "dragenter", "dragleave"]
                .iter()
                .any(|k| request.get(*k).is_some())
            {
                return p.agent_drag(id(), &request).unwrap_or_else(|e| error(&e));
            }
            // @ref LLP 1116.006 D4 — the platform's Back, as Alt+Left or a Back key takes it.
            if request.get("back").is_some() {
                if request
                    .as_object()
                    .is_some_and(|o| o.keys().any(|k| k != "op" && k != "back"))
                {
                    return malformed("tap back takes no other input fields");
                }
                return match p.agent_back(p.host().now()) {
                    None => {
                        error("back: nothing to go back from: no dismissible surface or route can take Back")
                    }
                    Some(answer) => answer.to_string(),
                };
            }
            // An `into` is the runner's request, never a press: a bad alignment is refused before any delivery.
            if let Some(into) = request.get("into") {
                for name in ["block", "inline"] {
                    if let Some(alignment) = into.get(name) {
                        if !alignment
                            .as_str()
                            .is_some_and(|name| Align::parse(name).is_some())
                        {
                            let name = alignment
                                .as_str()
                                .map_or_else(|| alignment.to_string(), str::to_owned);
                            return malformed(&format!(
                                "no alignment {name}: start, center, end or nearest"
                            ));
                        }
                    }
                }
            }
            if let Some(reply) = p.control_tap(&request) {
                return reply.to_string();
            }
            if let Some(reply) = p.zoom_tap(&request) {
                return reply;
            }
            if phased {
                return contact::answer(p, &request);
            }
            let Some(id) = id() else {
                return malformed("tap needs an id");
            };
            // @ref LLP 1098 D9, D10 — the platform's media session action,
            // before anything that would make it a press.
            if let Some(action) = request.get("mediaSession").and_then(|a| a.as_str()) {
                let seconds = request.get("seconds").and_then(|s| s.as_f64());
                if action == "seekto" && !seconds.is_some_and(|s| s.is_finite() && s >= 0.0) {
                    return malformed("mediasession: seekto needs finite nonnegative seconds");
                }
                return crate::media_session::act(p, id, action, seconds)
                    .unwrap_or_else(|e| error(&e));
            }
            if let Some(into) = request.get("into") {
                let text = |name: &str, default: &str| {
                    into.get(name)
                        .and_then(|v| v.as_str())
                        .unwrap_or(default)
                        .to_string()
                };
                return match p.into_view(
                    id,
                    &text("key", ""),
                    &text("block", "start"),
                    &text("inline", "nearest"),
                ) {
                    Ok(reply) => reply,
                    Err(e) => error(&e),
                };
            }
            let wheel = match request.get("wheel") {
                Some(wheel) => {
                    let pair = wheel
                        .as_array()
                        .filter(|v| v.len() == 2)
                        .and_then(|v| Some((v[0].as_f64()? as f32, v[1].as_f64()? as f32)));
                    let Some(pair) = pair else {
                        return malformed("wheel needs two finite deltas");
                    };
                    Some(pair)
                }
                None => None,
            };
            // A click with modifiers held (gallery F20: `tap <id> modifiers Shift`).
            let held =
                match field_str(line, "modifiers").map(|m| exact_runner::KeyModifiers::held(&m)) {
                    Some(None) => {
                        return malformed(
                            "tap: modifiers are Shift, Control, Alt and Meta, joined by +",
                        )
                    }
                    Some(Some(held)) => held,
                    None => Default::default(),
                };
            let codes = [
                (held.shift, "ShiftLeft"),
                (held.ctrl, "ControlLeft"),
                (held.alt, "AltLeft"),
                (held.meta, "MetaLeft"),
            ];
            // Each modifier's own keydown reaches the focus first, held from
            // its own edge on, as a keyboard's (Charlie, 2026-10-07; the web's
            // `heldForClick`). Contract's `key` hears downs only.
            let named = field_str(line, "modifiers").unwrap_or_default();
            for name in named.split('+').filter(|n| !n.is_empty()) {
                if let Some((_, code)) = codes.iter().find(|(_, c)| c.starts_with(name)) {
                    p.hold_modifier(code, true);
                    let now = p.host().now();
                    p.key_down_with(name, code, false, now);
                }
            }
            for (on, code) in codes {
                if on {
                    p.hold_modifier(code, true);
                }
            }
            let at = request.get("at").map(|at| {
                at.as_array()
                    .filter(|v| v.len() == 2)
                    .and_then(|v| Some((v[0].as_f64()? as f32, v[1].as_f64()? as f32)))
                    .filter(|&(x, y)| x.is_finite() && y.is_finite())
                    .ok_or_else(|| "tap at needs two finite numbers".to_string())
            });
            let r = match wheel {
                Some((dx, dy)) if field_bool(line, "gesture") && p.tracks_scroll_end(id) => {
                    p.reader_wheel(id, dx, dy)
                }
                Some((dx, dy)) => p.wheel(id, dx, dy),
                None if field_bool(line, "hover") => {
                    at.transpose().and_then(|pt| p.hover_target(id, pt))
                }
                // `at`: a point in the target, whatever a press there reaches (LLP 1012 §1).
                None => at.transpose().and_then(|pt| match pt {
                    Some(point) => p.tap_at(id, Some(point)),
                    None => p.tap(id),
                }),
            };
            // The named modifiers come up in reverse, each without its own bit (#140).
            for name in named.split('+').filter(|n| !n.is_empty()).rev() {
                if let Some((_, code)) = codes.iter().find(|(_, c)| c.starts_with(name)) {
                    p.hold_modifier(code, false);
                    let now = p.host().now();
                    p.key_up(name, code, now);
                }
            }
            for (on, code) in codes {
                if on {
                    p.hold_modifier(code, false);
                }
            }
            r.unwrap_or_else(|e| error(&e))
        }
        Some("type") if field_str(line, "message").is_some() => post(
            p,
            id(),
            field_str(line, "surface"),
            &field_str(line, "message").unwrap_or_default(),
        ),
        Some("type") => {
            let Some(id) = id() else {
                return malformed("type needs an id");
            };
            if let Some(edit) = field_str(line, "clipboard") {
                // This host's clipboard carries text: a paste's `files` is empty.
                if line.contains(r#""files":"#) || line.contains(r#""image":"#) {
                    return error(&format!("unsupported: the {HOST_NAME} host pastes text only (a `ClipboardEvent`'s `files` is empty); paste --file and --image drive the browser's page or an Apple host"));
                }
                let text = field_str(line, "text").unwrap_or_default();
                return p.clipboard(id, &edit, &text).unwrap_or_else(|e| error(&e));
            }
            if let Some(chord) = field_str(line, "key") {
                // A chord's modifiers (`Shift+Enter`, `Meta+s`) go down before
                // its key and up after it, each its own key event, as a
                // keyboard's are (Charlie, 2026-10-07; the web's `modifierEdges`).
                let Some((key, modifiers)) = driver_chord(&chord) else {
                    return malformed(&format!("key: invalid Mod chord {chord}"));
                };
                let Some((code, logical)) = driver_key(key) else {
                    return malformed(&format!("key: unsupported key {key}"));
                };
                let phase = field_str(line, "phase");
                let up = phase.as_deref() == Some("up");
                let repeat = field_bool(line, "repeat") && !up;
                // A failed edge releases only modifiers this request pressed.
                // A modifier's keyup no longer carries its own bit (#140).
                // Only a modifier still held comes up: a failed down already let
                // its modifiers go, and a later `up` must not release them twice.
                let release = |p: &mut Presenter<D>, pressed: &[(&str, &str)]| {
                    for (held, name) in pressed.iter().rev() {
                        let m = p.modifiers();
                        let down = match *name {
                            "Shift" => m.shift,
                            "Control" => m.ctrl,
                            "Alt" => m.alt,
                            _ => m.meta,
                        };
                        if down {
                            p.hold_modifier(held, false);
                            let _ = p.type_key(id, held, name, false, false);
                        }
                    }
                };
                let mut pressed = Vec::new();
                // A held key's repeat finds its modifiers down already.
                if !up && !repeat {
                    for (held, name) in &modifiers {
                        let before = p.held;
                        p.hold_modifier(held, true);
                        let changed = p.held != before;
                        if let Err(e) = p.type_key(id, held, name, true, false) {
                            p.held = before;
                            release(p, &pressed);
                            return error(&e);
                        }
                        if changed {
                            pressed.push((*held, *name));
                        }
                    }
                }
                // A modifier's own key holds it while down, as a keyboard's does: Meta's keydown
                // says `metaKey`, its keyup no longer does (#140). A held key's later down is a repeat.
                let before = p.held;
                p.hold_modifier(code, !up);
                let r = p.type_key(id, code, logical, !up, repeat);
                if r.is_err() && !up {
                    p.held = before;
                }
                if phase.is_none() && r.is_ok() {
                    p.hold_modifier(code, false);
                    let _ = p.type_key(id, code, logical, false, false);
                }
                // A held key keeps its modifiers down until its `up`.
                if r.is_err() && !up {
                    release(p, &pressed);
                } else if phase.as_deref() != Some("down") {
                    release(p, &modifiers);
                }
                return r.unwrap_or_else(|e| error(&e));
            }
            let text = field_str(line, "text").unwrap_or_default();
            p.type_text(id, &text).unwrap_or_else(|e| error(&e))
        }
        // Before a tap or a type: a target out of view, scrolled into it.
        Some("reveal") => match id() {
            Some(id) => p.reveal(id).unwrap_or_else(|e| error(&e)),
            None => malformed("reveal needs an id"),
        },
        Some("clock") => clock(p, line),
        Some("share") => p.receive_share(&q).unwrap_or_else(|e| error(&e)),
        // A fetch fault (LLP 1103 / LLP 1158.000) is the runner's; device facts are this presenter's.
        Some("prefer") if top_level(line, "faults") => held::faults(p, line),
        // @ref LLP 1125 §4 — MIDI ports the agent names, and a message from one.
        Some("prefer" | "midi") if top_level(line, "midi") || top_level(line, "input") => {
            match p.midi_agent(line) {
                Some(Ok(reply)) => reply,
                Some(Err(e)) => error(&e),
                None => malformed("midi: prefer midi.* or tap midi \"<input>\" <hex…>"),
            }
        }
        // @ref LLP 1124 D7 — a native module's source, as the agent prefers
        // it, and a module's permission (LLP 1133.002 §6).
        Some("prefer") if top_level(line, "extension") || top_level(line, "permission") => {
            match p.extension_agent(line) {
                Some(Ok(reply)) => reply,
                Some(Err(e)) => error(&e),
                None => malformed("prefer extension or permission"),
            }
        }
        Some("prefer") => prefer::prefer(p, line),
        Some("screenshot") => match field_str(line, "path") {
            Some(path) => p.screenshot(&path).unwrap_or_else(|e| error(&e)),
            None => malformed("screenshot needs a path"),
        },
        _ => p.host().agent(line),
    }
}

/// Whether a request names `key` at its top level (not a value or a
/// nested field that happens to spell it).
fn top_level(line: &str, key: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(line).is_ok_and(|v| v.get(key).is_some())
}

pub(super) fn parse_resize(request: &serde_json::Value) -> Result<(f64, f64), String> {
    let invalid = || {
        malformed("tap resize needs exactly two integer dimensions in 64...4096, area <= 8388608, and no other input fields")
    };
    let object = request.as_object().ok_or_else(invalid)?;
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "op" | "session" | "resize"))
    {
        return Err(invalid());
    }
    let pair = request["resize"]
        .as_array()
        .filter(|p| p.len() == 2)
        .ok_or_else(invalid)?;
    let (Some(w), Some(h)) = (pair[0].as_f64(), pair[1].as_f64()) else {
        return Err(invalid());
    };
    if [w, h]
        .iter()
        .any(|v| !v.is_finite() || v.fract() != 0.0 || !(64.0..=4096.0).contains(v))
        || w * h > 8_388_608.0
    {
        return Err(invalid());
    }
    Ok((w, h))
}

/// Actual presenter resize and CPU/GPU frame construction before replying.
/// No DRM mode switch, desktop compositor or physical display is involved.
fn resize<D: DataSource>(p: &mut Presenter<D>, request: &serde_json::Value) -> String {
    let (w, h) = match parse_resize(request) {
        Ok(size) => size,
        Err(message) => return message,
    };
    if let Some(e) = p.resize(w as f32, h as f32) {
        return error(&e);
    }
    let pixels = p.frame();
    serde_json::json!({
        "resized": [w, h], "viewport": [p.viewport().0, p.viewport().1],
        "painted": [pixels.width(), pixels.height()], "delivery": "presenter",
        "native": "Presenter.resize + frame", "paint": "headless frame; presentation unobserved"
    })
    .to_string()
}

/// Linux carries an iframe's box but has no web engine (LLP 1020 D5), and
/// a native module's box but no module (LLP 1024 D1).
fn tree<D: DataSource>(p: &mut Presenter<D>, line: &str) -> String {
    tree_value(p, line).to_string()
}

pub(crate) fn tree_value<D: DataSource>(p: &mut Presenter<D>, line: &str) -> serde_json::Value {
    p.boxes();
    // @ref LLP 1080.002 D2 — a headless drive has no platform window to query.
    if field_bool(line, "ax") {
        return serde_json::json!({"ax": {"unavailable": true, "reason": "no AT-SPI tree (LLP 1015 §7)"}});
    }
    // The request as asked: the runner scopes a target and `shallow`.
    let mut tree: serde_json::Value = serde_json::from_str(&p.host().agent(line)).unwrap();
    if let Some(nodes) = tree["nodes"].as_array_mut() {
        nodes.retain(|row| {
            row["id"]
                .as_u64()
                .is_none_or(|id| !p.placement_hidden(id as u32))
        });
        for row in nodes {
            let Some(id) = row["id"].as_u64().map(|id| id as u32) else {
                continue;
            };
            row["focused"] = (p.focus() == Some(id)).into();
            if let Some(node) = p.host().kernel().node(id) {
                if node.props.str(exact_kernel::PropId::Popover).is_some()
                    || node.props.str(exact_kernel::PropId::SemanticTag) == Some("dialog")
                {
                    row["open"] = p.is_top_layer_open(id).into();
                }
            }
            // What a field shows: typed text its bound value has not
            // replaced (LLP 1069.001 D4); a password's masked (#134).
            if let Some(node) = p.host().kernel().node(id).filter(|n| {
                p.chosen.contains_key(&id) && n.node_type == exact_kernel::NodeType::TextInput
            }) {
                let text = p.field_text(id);
                row["props"]["value"] = exact_runner::agent::shown_value(node.props, &text).into();
            }
            if p.video_in_picture(id) {
                row["pictureInPicture"] = serde_json::json!({ "presentation": "system" });
            } else if row["type"] == "Video"
                || row["type"] == "WebView" && (!p.web_frames_shown() || p.web_frame_refused(id))
            {
                row["unavailable"] = true.into();
            }
            // @ref LLP 1024 D1, D5 — declared, but this host loads no module.
            if row["type"] == "NativeView" {
                row["module"] = serde_json::json!({
                    "name": row["props"]["nativeViewModuleName"],
                    "state": "unavailable",
                    "error": native_module_unavailable(HOST_NAME)
                });
            }
        }
    }
    held::name_pending(p, &mut tree);
    tree
}

/// The engine's settle time (ms) while transitions, reorder ghosts, pads, wheel snaps or wheel zooms run.
fn settle<D: DataSource>(p: &Presenter<D>) -> Option<f64> {
    field_num(&p.host().agent("{\"op\":\"settle\"}"), "settle")
        .into_iter()
        .chain(crate::pads::due())
        .chain(p.group_settles_at())
        .chain(p.scroll_end_due())
        .chain(p.wheel_snap_due().into_iter().chain(p.wheel_zoom_due()))
        .chain(p.brush.settles_at())
        .chain(p.stage_settles_at())
        .reduce(f64::max)
}

/// Move both clocks to one instant: the runner's (timers, each fired at its
/// own due time) and the motion engine's (a seek). The clock lands where
/// the runner says: a timer's refusal stops it at that timer's due time and
/// is the reply's error. `settle` is a fixed point: advance to when the last
/// transition in flight ends, and if the timers crossed on the way started more, again —
/// bounded, `settled: false` when the bound is hit (LLP 1012 §2).
fn clock<D: DataSource>(p: &mut Presenter<D>, line: &str) -> String {
    // The end of an input (LLP 1012 §2): the `then`s of the answers it
    // settled land, the clock unmoved and no timer fired (Runner::land_then).
    if field_bool(line, "land") {
        let (landed, e) = p.land_then();
        p.sync_surfaces();
        let reply = match e {
            Some(e) => {
                let mut s = String::from("{\"error\":");
                exact_runner::json::quote(&format!("clock: {e}"), &mut s);
                format!("{s},\"clock\":{}}}", num(landed))
            }
            None => format!("{{\"clock\":{}}}", num(landed)),
        };
        return held::held_named(p, reply);
    }
    if field_bool(line, "data") {
        let reply = land_data(p, SETTLE_BOUND);
        return held::held_named(p, reply);
    }
    let reply = clock_within(p, line, SETTLE_BOUND);
    retell_offset(p);
    held::held_named(p, reply)
}

/// `clock data`: the app's data lands — its deferred module activated (the
/// turn after first pixel), requests answered, and answer timers due at
/// the current clock released. A test's first step waits for it.
fn land_data<D: DataSource>(p: &mut Presenter<D>, bound: std::time::Duration) -> String {
    let deadline = std::time::Instant::now() + bound;
    let unsettled = |p: &Presenter<D>, reason: &str| {
        format!(
            "{{\"clock\":{},\"settled\":false,\"reason\":\"{reason}\"}}",
            num(p.host().now())
        )
    };
    let refused = |p: &Presenter<D>, error: &str| {
        let mut s = String::from("{\"error\":");
        exact_runner::json::quote(&format!("clock data: {error}"), &mut s);
        format!("{s},\"clock\":{}}}", num(p.host().now()))
    };
    for round in 0..=16 {
        while p.data_activating() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            if p.dirty() {
                let _ = p.frame();
            }
            p.first_pixel();
        }
        if let Some(error) = p.activation_error() {
            return refused(p, error);
        }
        if p.data_activating() {
            return unsettled(p, "data");
        }
        if !wait_for_replies_until(p, deadline, |p| p.host().runner().answer_timer_due_now()) {
            return unsettled(p, "requests");
        }
        let (landed, e, fired) = p.land_clock(round < 16);
        p.sync_surfaces();
        if let Some(e) = e {
            let mut s = String::from("{\"error\":");
            exact_runner::json::quote(&format!("clock: {e}"), &mut s);
            return format!("{s},\"clock\":{}}}", num(landed));
        }
        // A `then` that sent asks again; what it sends lands in the next round.
        if !fired && !p.pending() && !p.host().runner().answer_timer_due_now() {
            return format!("{{\"clock\":{},\"settled\":true}}", num(landed));
        }
    }
    let reason = if p.host().runner().answer_timer_due_now() {
        "answer-timers"
    } else {
        "requests"
    };
    unsettled(p, reason)
}

/// The zone's offset at the virtual date the clock now reads: a move across
/// a DST change re-answers `exactTime()` (LLP 1069.007 D2). The runner's own
/// date and zone are the drive's (`--epoch`, `--time-zone`); an unchanged
/// offset commits nothing.
fn retell_offset<D: DataSource>(p: &mut Presenter<D>) {
    let time = p.host().runner().wall_time();
    let zone = p.host().runner().place().time_zone.clone();
    if time.epoch_at_zero <= 0.0 {
        return;
    }
    let offset = crate::zone::offset_minutes_at(&zone, time.epoch_at_zero + p.host().now());
    if offset != time.utc_offset {
        if let Some(e) = p.set_time(time.epoch_at_zero, offset) {
            eprintln!("exact: {e}");
        }
    }
}

/// `clock settle`'s bound on requests in flight: a network's worth.
const SETTLE_BOUND: std::time::Duration = std::time::Duration::from_secs(20);

/// [`clock`] with its request bound as a parameter. One deadline covers the
/// whole call, not each round: a request that never answers ends `settle` at
/// the bound, not sixteen times it.
fn clock_within<D: DataSource>(
    p: &mut Presenter<D>,
    line: &str,
    bound: std::time::Duration,
) -> String {
    let deadline = std::time::Instant::now() + bound;
    let from = p.host().now();
    let settle_to_end = field_bool(line, "settle");
    let mut to = field_num(line, "to");
    if settle_to_end {
        // A request in flight is waited for first (LLP 1016): its reply
        // commits, and may start motion, before the fixed point is measured.
        wait_for_replies(p, deadline);
        // A paint starts the numeric rolls a change owes (LLP 1077 D15).
        if p.dirty() {
            let _ = p.frame();
        }
        to = Some(from.max(settle(p).unwrap_or(from)));
    }
    let Some(mut to) = to.filter(|t| t.is_finite()) else {
        return malformed("clock needs \"to\" (ms) or \"settle\": true");
    };
    if to < from {
        return error(&format!("the clock cannot go backwards ({from} → {to})"));
    }
    let (mut rounds, mut hatch_drains) = (0, 0);
    loop {
        let (landed, e) = if settle_to_end {
            clock_settle_framed(p, &mut to, deadline)
        } else {
            sensors::clock_framed(p, to, deadline)
        };
        if let Some(e) = e {
            let mut s = String::from("{\"error\":");
            exact_runner::json::quote(&format!("clock: {e}"), &mut s);
            return format!("{s},\"clock\":{}}}", num(landed));
        }
        p.sync_surfaces();
        if settle_to_end {
            // Its error is the next report's to raise; the pass is bounded.
            let _ = p.settle_collections();
            // What hatches asked of elements (LLP 1075.003.000.001 §2.5) is
            // drained here, on the thread this loop holds, a snapshot a
            // drain. A hatch whose acts keep causing acts is named after 16.
            p.hatch_moments();
            if p.hatch_in_flight() > 0 {
                hatch_drains += 1;
                if hatch_drains > 16 {
                    return format!(
                        "{{\"clock\":{},\"settled\":false,\"reason\":\"hatches\"}}",
                        num(landed)
                    );
                }
                p.hatch_turn();
                continue;
            }
        }
        let world = p.worlds(serde_json::json!({"op":"clock","settle":settle_to_end}));
        p.sync_surfaces();
        let response = |settled: Option<bool>, requests: bool| {
            let mut r = format!("{{\"clock\":{}", num(landed));
            if let Some(s) = settled {
                r.push_str(&format!(",\"settled\":{s}"));
            }
            if !world.is_empty() {
                r.push_str(&format!(",\"world\":{}", serde_json::json!(world)));
            }
            if settled == Some(false) && world.iter().any(|w| w["quiescent"] == false) {
                r.push_str(",\"reason\":\"world\"");
            } else if settled == Some(false) && requests {
                r.push_str(",\"reason\":\"requests\"");
            }
            r.push('}');
            r
        };
        if !settle_to_end {
            // A jump does not wait for what is still in flight on real time
            // (a store's, a worker's, the network's): the reply names how
            // much, as the web hosts' do (calendar F10, workout F6). A polled
            // module source's ask it made lands first (LLP 1133.009 D10
            // item 7).
            wait_for_polls(p, deadline);
            let mut r = response(None, false);
            let inflight = p.host().runner().in_flight().len();
            if inflight > 0 {
                r.pop();
                r.push_str(&format!(",\"inflight\":{inflight}}}"));
            }
            // The module's storage still queued or in flight (LLP 1097 D9),
            // beside the count of requests.
            let background = p.host().runner().background_operations();
            if background > 0 {
                r.pop();
                r.push_str(&format!(",\"background\":{background}}}"));
            }
            return r;
        }
        if p.pending() {
            to = crate::pads::due().map_or(to, |due| to.max(due));
            rounds += 1;
            if rounds >= 16 || std::time::Instant::now() >= deadline {
                return response(Some(false), true);
            }
            wait_for_replies(p, deadline);
            continue;
        }
        let next = world
            .iter()
            .filter(|w| w["quiescent"] == false)
            .filter_map(|w| w["settleAt"].as_f64())
            .fold(landed.max(settle(p).unwrap_or(landed)), f64::max);
        if next <= landed && p.scroll_end_due().is_none() && !p.host().timer_due_by(landed) {
            // A held device request never settles on its own and is never
            // waited on: the fixed point is reached, and the agent is told
            // what still waits for it (LLP 1069.007 D3).
            let held: serde_json::Value =
                serde_json::from_str(&p.host().agent("{\"op\":\"holds\"}")).unwrap_or_default();
            if held["holds"].as_array().is_some_and(|h| !h.is_empty()) {
                let mut r = response(Some(false), false);
                r.pop();
                r.push_str(&format!(
                    ",\"reason\":\"device\",\"tickets\":{}}}",
                    held["tickets"]
                ));
                return r;
            }
            return response(Some(true), false);
        }
        rounds += 1;
        if rounds >= 16 {
            return response(Some(false), false);
        }
        to = next;
    }
}

/// [`sensors::clock_framed`] during `clock settle`, stopping at each timed commit
/// before `to` so motion removed or shortened by a timer ends at that commit's
/// instant instead of seeking past it (#3242), while preserving request and frame order.
fn clock_settle_framed<D: DataSource>(
    p: &mut Presenter<D>,
    to: &mut f64,
    deadline: std::time::Instant,
) -> (f64, Option<String>) {
    for _ in 0..4096 {
        let now = p.host().now();
        let Some(due) = p
            .host()
            .runner()
            .timer_due_ms()
            .into_iter()
            .chain(p.hatch_instant(*to))
            .filter(|due| *due < *to)
            .reduce(f64::min)
        else {
            return sensors::clock_framed(p, *to, deadline);
        };
        let step = due.max(now);
        let (landed, e) = sensors::clock_framed(p, step, deadline);
        if e.is_some() || landed < step {
            return (landed, e);
        }
        if p.pending() && !wait_for_replies(p, deadline) {
            return (p.host().now(), None);
        }
        if p.dirty() {
            let _ = p.frame();
        }
        p.sync_surfaces();
        let world = p.worlds(serde_json::json!({"op":"clock","settle":true}));
        p.sync_surfaces();
        let now = p.host().now();
        *to = world
            .iter()
            .filter(|w| w["quiescent"] == false)
            .filter_map(|w| w["settleAt"].as_f64())
            .fold(now.max(settle(p).unwrap_or(now)), f64::max);
        if now >= *to && !p.host().timer_due_by(*to) {
            return (now, None);
        }
    }
    sensors::clock_framed(p, *to, deadline)
}

/// [`clock_stepped`], stopping at each hatch instant on the way (LLP
/// 1075.003.000.001 §2.4): the runner is brought there, the ticks and
/// `after`s due are called on that instant's state, and what they asked is
/// drained, before the seek goes on. So a callback sees its own instant, and
/// one seek is the same as its steps. A cap passed is the reply's error.
fn clock_hatched<D: DataSource>(
    p: &mut Presenter<D>,
    to: f64,
    deadline: std::time::Instant,
) -> (f64, Option<String>) {
    for steps in 0..=4096 {
        let motion = p
            .host()
            .motion_due_ms()
            .filter(|due| *due > p.host().now() && *due <= to);
        let Some(instant) = p
            .hatch_instant(to)
            .into_iter()
            .chain(motion)
            .reduce(f64::min)
        else {
            return clock_stepped(p, to, deadline);
        };
        if steps == 4096 {
            return (
                p.host().now(),
                Some("clock seek exceeds 4096 discrete instants".into()),
            );
        }
        let (landed, e) = clock_stepped(p, instant.max(p.host().now()), deadline);
        if e.is_some() || landed < instant {
            return (landed, e);
        }
        if let Some(limit) = p.hatch_fire() {
            return (landed, Some(limit.into()));
        }
    }
    unreachable!("the last iteration returns at the discrete-instant limit")
}

/// To `to`, and what is in flight lands before a timer fires — the runner
/// keeps one request per target (LLP 1016 D5), so a tick's send would drop
/// the reply of the one before it: the jump stops after each timer that
/// sends, and its reply is waited for. Past the deadline, or 4096 stops, the
/// rest is one advance.
fn clock_stepped<D: DataSource>(
    p: &mut Presenter<D>,
    to: f64,
    deadline: std::time::Instant,
) -> (f64, Option<String>) {
    for _ in 0..4096 {
        if !p.host().timer_due_by(to) || !wait_for_replies(p, deadline) {
            break;
        }
        let (landed, e) = p.clock_until_request(to);
        if e.is_some() {
            return (landed, e);
        }
    }
    // After 4096 stops, what is in flight still lands first. A stop at `to`
    // may leave a timer due there: only a plain advance ends.
    if p.host().timer_due_by(to) {
        wait_for_replies(p, deadline);
    }
    p.clock(to)
}

/// Pump the executor and packages until no polled module source's ask is in flight, or the
/// deadline. The reader hands requests to its UI thread and takes answers on this thread.
fn wait_for_polls<D: DataSource>(p: &mut Presenter<D>, deadline: std::time::Instant) {
    let asking = |p: &Presenter<D>| {
        p.host()
            .agent("{\"op\":\"polls\"}")
            .contains("\"asking\":true")
    };
    while asking(p) && std::time::Instant::now() < deadline {
        p.package_turn();
        std::thread::sleep(std::time::Duration::from_millis(5));
        if let Some(e) = p.pump(p.host().now()) {
            eprintln!("exact: {e}");
        }
    }
}

/// Pump the executor, with the packages' turn, until no request is in flight (a pad's effect
/// answers when the clock reaches its end, not on wall time) or the deadline, false then.
fn wait_for_replies<D: DataSource>(p: &mut Presenter<D>, deadline: std::time::Instant) -> bool {
    wait_for_replies_until(p, deadline, |_| false)
}

fn wait_for_replies_until<D: DataSource>(
    p: &mut Presenter<D>,
    deadline: std::time::Instant,
    ready: impl Fn(&Presenter<D>) -> bool,
) -> bool {
    loop {
        p.package_turn();
        let waiting = p.pending() && crate::pads::due().is_none() && !ready(p);
        if !waiting || std::time::Instant::now() >= deadline {
            return !waiting;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
        if let Some(e) = p.pump(p.host().now()) {
            eprintln!("exact: {e}");
        }
    }
}

const LETTERS: [&str; 26] = [
    "KeyA", "KeyB", "KeyC", "KeyD", "KeyE", "KeyF", "KeyG", "KeyH", "KeyI", "KeyJ", "KeyK", "KeyL",
    "KeyM", "KeyN", "KeyO", "KeyP", "KeyQ", "KeyR", "KeyS", "KeyT", "KeyU", "KeyV", "KeyW", "KeyX",
    "KeyY", "KeyZ",
];
const LOWER: [&str; 26] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p", "q", "r", "s",
    "t", "u", "v", "w", "x", "y", "z",
];
const UPPER: [&str; 26] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z",
];
const DIGITS: [&str; 10] = [
    "Digit0", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7", "Digit8",
    "Digit9",
];
const DIGIT_KEYS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
const FKEYS: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

type DriverModifier = (&'static str, &'static str);

/// Return the key and ordered (code, key) modifier edges. Painted hosts use
/// Control for Mod, just as their aria-keyshortcuts bindings do (#4075).
fn driver_chord(chord: &str) -> Option<(&str, Vec<DriverModifier>)> {
    const PREFIXES: [(&str, DriverModifier); 5] = [
        ("Mod+", ("ControlLeft", "Control")),
        ("Shift+", ("ShiftLeft", "Shift")),
        ("Control+", ("ControlLeft", "Control")),
        ("Alt+", ("AltLeft", "Alt")),
        ("Meta+", ("MetaLeft", "Meta")),
    ];
    if chord.contains("Mod") {
        let mut parts = chord.split('+');
        if parts.clone().filter(|p| *p == "Mod").count() != 1
            || parts.any(|p| matches!(p, "Control" | "Meta"))
        {
            return None;
        }
    }
    let (mut held, mut rest) = (Vec::new(), chord);
    while let Some((prefix, modifier)) = PREFIXES
        .iter()
        .find(|(prefix, _)| rest.len() > prefix.len() && rest.starts_with(prefix))
    {
        held.push(*modifier);
        rest = &rest[prefix.len()..];
    }
    Some((rest, held))
}

/// A driver's key as `(KeyboardEvent.code, KeyboardEvent.key)`, the web
/// `cdpKey` vocabulary: `p` and `KeyP` are one key, `7` and `Digit7` too,
/// and `End` stays a name. `None` refuses an unknown name instead of
/// delivering it as text (notes mac-agent-named-keys, platformer canvas-keys).
pub(crate) fn driver_key(name: &str) -> Option<(&'static str, &'static str)> {
    if let Some(rest) = name.strip_prefix('F') {
        if let Ok(n) = rest.parse::<usize>() {
            if (1..=24).contains(&n) && rest.len() == n.to_string().len() {
                return Some((FKEYS[n - 1], FKEYS[n - 1]));
            }
        }
    }
    if let Some(rest) = name.strip_prefix("Key") {
        if rest.len() == 1 {
            if let Some(index) = letter_index(rest) {
                return Some((LETTERS[index], LOWER[index]));
            }
        }
    }
    if let Some(rest) = name.strip_prefix("Digit") {
        if rest.len() == 1 {
            if let Some(index) = digit_index(rest) {
                return Some((DIGITS[index], DIGIT_KEYS[index]));
            }
        }
    }
    if name.len() == 1 {
        let ch = name.chars().next()?;
        if let Some(index) = (ch.is_ascii_alphabetic())
            .then(|| letter_index(name))
            .flatten()
        {
            let key = if ch.is_ascii_uppercase() {
                UPPER[index]
            } else {
                LOWER[index]
            };
            return Some((LETTERS[index], key));
        }
        if let Some(index) = digit_index(name) {
            return Some((DIGITS[index], DIGIT_KEYS[index]));
        }
        return match ch {
            ' ' => Some(("Space", " ")),
            '-' | '_' => Some(("Minus", if ch == '-' { "-" } else { "_" })),
            '=' | '+' => Some(("Equal", if ch == '=' { "=" } else { "+" })),
            '[' | '{' => Some(("BracketLeft", if ch == '[' { "[" } else { "{" })),
            ']' | '}' => Some(("BracketRight", if ch == ']' { "]" } else { "}" })),
            '\\' | '|' => Some(("Backslash", if ch == '\\' { "\\" } else { "|" })),
            ';' | ':' => Some(("Semicolon", if ch == ';' { ";" } else { ":" })),
            '\'' | '"' => Some(("Quote", if ch == '\'' { "'" } else { "\"" })),
            '`' | '~' => Some(("Backquote", if ch == '`' { "`" } else { "~" })),
            ',' | '<' => Some(("Comma", if ch == ',' { "," } else { "<" })),
            '.' | '>' => Some(("Period", if ch == '.' { "." } else { ">" })),
            '/' | '?' => Some(("Slash", if ch == '/' { "/" } else { "?" })),
            '!' => Some(("Digit1", "!")),
            '@' => Some(("Digit2", "@")),
            '#' => Some(("Digit3", "#")),
            '$' => Some(("Digit4", "$")),
            '%' => Some(("Digit5", "%")),
            '^' => Some(("Digit6", "^")),
            '&' => Some(("Digit7", "&")),
            '*' => Some(("Digit8", "*")),
            '(' => Some(("Digit9", "(")),
            ')' => Some(("Digit0", ")")),
            _ => None,
        };
    }
    Some(match name {
        "Space" => ("Space", " "),
        "Enter" => ("Enter", "Enter"),
        "NumpadEnter" => ("NumpadEnter", "Enter"),
        "Escape" => ("Escape", "Escape"),
        "Tab" => ("Tab", "Tab"),
        "Backspace" => ("Backspace", "Backspace"),
        "Delete" => ("Delete", "Delete"),
        "Insert" => ("Insert", "Insert"),
        "Home" => ("Home", "Home"),
        "End" => ("End", "End"),
        "PageUp" => ("PageUp", "PageUp"),
        "PageDown" => ("PageDown", "PageDown"),
        "ArrowUp" => ("ArrowUp", "ArrowUp"),
        "ArrowDown" => ("ArrowDown", "ArrowDown"),
        "ArrowLeft" => ("ArrowLeft", "ArrowLeft"),
        "ArrowRight" => ("ArrowRight", "ArrowRight"),
        "CapsLock" => ("CapsLock", "CapsLock"),
        "Shift" | "ShiftLeft" => ("ShiftLeft", "Shift"),
        "ShiftRight" => ("ShiftRight", "Shift"),
        "Control" | "ControlLeft" => ("ControlLeft", "Control"),
        "ControlRight" => ("ControlRight", "Control"),
        "Alt" | "AltLeft" => ("AltLeft", "Alt"),
        "AltRight" => ("AltRight", "Alt"),
        "Meta" | "MetaLeft" => ("MetaLeft", "Meta"),
        "MetaRight" => ("MetaRight", "Meta"),
        _ => return None,
    })
}

fn letter_index(name: &str) -> Option<usize> {
    let ch = name.chars().next()?;
    ch.is_ascii_alphabetic()
        .then(|| (ch.to_ascii_uppercase() as usize) - ('A' as usize))
}

fn digit_index(name: &str) -> Option<usize> {
    let ch = name.chars().next()?;
    ch.is_ascii_digit().then(|| (ch as usize) - ('0' as usize))
}

fn handle_state<D: DataSource>(p: &mut Presenter<D>, line: &str, store: Option<&str>) -> String {
    p.boxes();
    p.tell_replacement_pending();
    // Host-only sections report `unavailable` instead of disappearing
    // (LLP 1035.002 D2), distinguishing no keyboard from no report.
    let mut s = state::reply(p, line, p.live_time());
    if s.ends_with('}') && !s.starts_with("{\"error\"") {
        let mut tail = String::from("{");
        let sections = p.state_sections();
        tail.push_str(sections.strip_prefix(',').unwrap_or(&sections));
        let mut decorations: Vec<_> = p
            .brush
            .field_text
            .iter()
            .filter_map(|(id, field)| {
                Some(serde_json::json!({"id":id,"applied":field.decoration_state()?}))
            })
            .collect();
        decorations.sort_by_key(|value| value["id"].as_u64());
        tail.push_str(&format!(
            ",\"decorations\":{}",
            serde_json::json!(decorations)
        ));
        p.boxes();
        let presence: Vec<_> = p
            .resolved_boxes()
            .iter()
            .filter_map(|b| {
                let node = p.host().kernel().node(b.id)?;
                if node.style.rare.layout_transition.0.is_empty()
                    && node.style.rare.exit_animation.0.is_empty()
                {
                    return None;
                }
                let shown = p.host().shown(b.id);
                let (x, y, w, h) = b.surface(shown)?;
                Some(
                    serde_json::json!({"id": b.id, "x": x, "y": y, "w": w, "h": h,
                        "opacity": shown.opacity, "exiting": false}),
                )
            })
            .collect();
        tail.push_str(&format!(",\"presence\":{}", serde_json::json!(presence)));
        tail.push_str(&format!(",\"raster\":{}", p.images().diagnostics()));
        tail.push_str(&format!(
            ",\"focus\":{{\"logical\":{}}}",
            p.focus().map_or("null".into(), |id| id.to_string())
        ));
        if let Some((paint, readback)) = p.last_frame_ms() {
            tail.push_str(&format!(
                ",\"paint\":{{\"ms\":{paint},\"readbackMs\":{readback}}}"
            ));
        }
        // A `video` or `audio` (LLP 1042 §8, LLP 1042.001 D7): as its player reports it.
        let media = p.media_json();
        tail.push_str(&format!(",\"media\":{}", serde_json::json!(media)));
        // The media session's record; nothing is published (LLP 1098 D9).
        let session = crate::media_session::state(p);
        tail.push_str(&format!(",\"mediaSession\":{session}"));
        // The drive's app storage (trivia F7): none unless it names a scratch store.
        let storage = match store {
            Some(store) => serde_json::json!({"available": true, "store": store}),
            None => {
                serde_json::json!({"available": false, "code": "agent", "message": "storage is unavailable in agent mode unless the drive names a scratch store (--storage <name>)"})
            }
        };
        tail.push_str(&format!(",\"storage\":{storage}"));
        if let Some(hatches) = p.hatch_state() {
            tail.push_str(&format!(",\"hatches\":{hatches}"));
        }
        // The top layer's open surface (LLP 1115.001 D10): each row's node and its box,
        // which `tap` takes by that node, whether a shell draws it or the author laid it out.
        let surface = if p.neutral_alerts() {
            p.alert_json()
        } else if p.has_windows() {
            p.surface_json()
        } else {
            serde_json::json!({"unavailable": true})
        };
        tail.push_str(&format!(",\"surface\":{surface}"));
        // The shell's bars (LLP 1115.001 D11): each target's authored
        // node and its box in the window. No shell has bars here.
        let bars = match p.has_bars() {
            true => p.bars_json(),
            false => serde_json::json!({"unavailable": true}),
        };
        tail.push_str(&format!(",\"bars\":{bars}"));
        tail.push_str(&format!(",\"split\":{}", p.split_json()));
        let navigation = match p.host().router_op().filter(|op| !op.url.is_empty()) {
            Some(op) => serde_json::json!({"url": op.location(), "unavailable": true}),
            None => serde_json::json!({"unavailable": true}),
        };
        tail.push_str(&format!(
            ",\"keyboard\":{{\"unavailable\":true}},\"navigation\":{navigation}}}"
        ));
        let tail = state::mask(p, line, tail);
        s.pop();
        if s.len() > 1 {
            s.push(',');
        }
        s.push_str(&tail[1..]);
    }
    s
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod native_view_tests {
    use super::*;
    use crate::presenter::{PainterChoice, Presenter};

    #[test]
    fn native_view_without_factory_reports_unavailable_naming_its_host() {
        assert_eq!(
            native_module_unavailable("Linux"),
            "the Linux host loads no native modules"
        );
        assert_eq!(
            native_module_unavailable("Windows"),
            "the Windows host loads no native modules"
        );
        let plan = crate::test_plan(
            r#"component App
  view
    box width=200 height=100
      demo-widget testId="widget" width=100 height=50
"#,
        );
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (200., 100.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let tree = tree_value(&mut p, r#"{"op":"tree"}"#);
        let widget = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["props"]["testId"] == "widget")
            .expect("NativeView node in tree");
        assert_eq!(widget["type"], "NativeView");
        assert_eq!(widget["module"]["name"], "demo-widget");
        assert_eq!(widget["module"]["state"], "unavailable");
        assert_eq!(
            widget["module"]["error"],
            native_module_unavailable(HOST_NAME)
        );
    }
}
