//! Action registrations share compiled bodies and argument checks across component uses.
use super::{code, templates::Templates, type_code_numeric, Em, Scope};
use exact_kernel::NodeType;
use exact_plan::{EventKind, NodesRow};
use std::fmt::Write as _;

impl Em<'_> {
    pub(super) fn declare_actions(&mut self, body: &mut String) -> Result<(), String> {
        let plan = self.plan;
        let mut templates = Templates::default();
        let mut actions = Vec::with_capacity(plan.actions.len());
        for (i, r) in plan.actions.iter().enumerate() {
            // An action that touches row slots takes the row in force first.
            let rows = code::touches_rows(plan, plan.code(r.body));
            let scope = Scope {
                rows: rows.then(|| "$r".to_string()),
                action: true,
                capture: true,
                ..Scope::default()
            };
            // A release build's `namedActions` labels a trap of the action's own body (`action_names`).
            let labelled = if self.site_attrs {
                code::evaluation(&scope, format!("action {:?}", plan.str(r.name)), false)
            } else {
                scope.clone()
            };
            let metered = self.uses.metered;
            let mut f = code::function(
                plan,
                plan.code(r.body),
                &labelled,
                r.params.len as usize,
                &mut self.uses,
            )
            .map_err(|e| format!("action {}: {e}", plan.str(r.name)))?;
            if !self.site_attrs && self.uses.metered != metered {
                self.labelled_actions.insert(i);
            }
            if rows {
                self.row_actions.insert(i);
                f = f.replacen('(', "($r,", 1).replace("($r,)", "($r)");
            }
            // Reading a captured prop through an action has the same limits as
            // reading it in place. Only authored arguments have a string budget
            // and require finite numbers (LLP 1090 D6).
            let (types, names): (Vec<_>, Vec<_>) = r
                .params
                .iter()
                .map(|p| {
                    let param = plan.param(p);
                    let name = param.declared_name(plan);
                    let hidden = name.starts_with('@');
                    let code = type_code_numeric(plan, param.ty, hidden);
                    let label = if !hidden && code == "s" {
                        scope.operand(serde_json::to_string(name).unwrap())
                    } else {
                        "0".into()
                    };
                    (scope.operand(serde_json::to_string(&code).unwrap()), label)
                })
                .unzip();
            let expr = if types.is_empty() {
                format!("act({f})")
            } else {
                let tail = if names.iter().any(|n| n != "0") {
                    format!(",{},[{}]", rows as u8, names.join(","))
                } else if rows {
                    ",1".into()
                } else {
                    String::new()
                };
                format!("act({f},[{}]{tail})", types.join(","))
            };
            let expr = templates.expression(expr);
            actions.push(format!("const a_{i}={expr};"));
        }
        // One entry an action: the writer escapes U+0001 in a string, so it parts only these (as regions.rs).
        const SEP: &str = "\u{0001}";
        let (factories, actions) = templates.render(actions.join(SEP), false, "$action");
        body.push_str(&factories);
        if self.site_attrs {
            body.push_str(&actions.replace(SEP, ""));
        } else {
            // A release build keeps only the actions something names (`drop_unused_actions`).
            self.action_units = if plan.actions.is_empty() {
                Vec::new()
            } else {
                actions.split(SEP).map(str::to_owned).collect()
            };
            debug_assert_eq!(self.action_units.len(), plan.actions.len());
            body.push_str(UNITS);
        }
        Ok(())
    }

    /// A release build's `body` without the actions nothing in it names, nor any they alone name: a component use
    /// declares every action of its component, and most uses wire few (8,057 ButtonCore uses, each with a
    /// `startRipple` and a `release` most never call: 5,946 of the app's 24,027). The table keeps each dropped row
    /// as `!`, so the rest keep their rows. Only a kept action that can trap asks for `$E` and commit-trap reports.
    pub(super) fn drop_unused_actions(&mut self, body: &mut String) {
        let Some(at) = body.find(UNITS) else {
            return;
        };
        let mut live = vec![false; self.action_units.len()];
        let mut todo: Vec<usize> = named(body, live.len());
        while let Some(i) = todo.pop() {
            if !std::mem::replace(&mut live[i], true) {
                let unit = &self.action_units[i];
                todo.extend(named(&unit[unit.find('=').unwrap()..], live.len()));
            }
        }
        let kept: String = (self.action_units.iter().zip(&live))
            .filter(|(_, live)| **live)
            .map(|(unit, _)| unit.as_str())
            .collect();
        body.replace_range(at..at + UNITS.len(), &kept);
        self.labelled_actions.retain(|i| live[*i]);
        if !self.labelled_actions.is_empty() {
            self.uses.commit_trap = true;
            self.uses.budget("$E");
        }
        self.live_actions = Some(live);
    }

    pub(super) fn action_names(&mut self) -> String {
        let live = self.live_actions.as_deref();
        if self.plan.actions.is_empty() || live.is_some_and(|live| !live.contains(&true)) {
            return String::new();
        }
        if !self.uses.commit_trap {
            self.uses.rt("act");
            return String::new();
        }
        // A release build's table marks the actions whose body can trap (`*`), which `namedActions` labels, a
        // component's (`#`) by its row (`press#417`, `plan.actions[417]`) in place of its owner's SHA-256: one
        // label string a use cost the app 108 KB of brotli.
        let names = self.table();
        let factory = self.uses.rt("namedActions");
        let label = if self.labelled_actions.is_empty() {
            ""
        } else {
            ",$E"
        };
        format!(
            "const act={factory}({}{label});",
            serde_json::to_string(&names).unwrap()
        )
    }

    /// `namedActions`' table: each action's name, or `!` for one `drop_unused_actions` dropped.
    fn table(&self) -> String {
        let release = !self.site_attrs;
        (self.plan.actions.iter().enumerate())
            .map(|(i, r)| {
                if self.live_actions.as_ref().is_some_and(|live| !live[i]) {
                    return "!".into();
                }
                let full = self.plan.str(r.name);
                let (name, owner) = full.split_once('#').unwrap_or((full, ""));
                debug_assert!(!name.contains([' ', '#', '*', '!', '^']));
                let owned = if release && !owner.is_empty() {
                    "#"
                } else {
                    ""
                };
                let labelled = if self.labelled_actions.contains(&i) {
                    "*"
                } else {
                    ""
                };
                format!("{name}{owned}{labelled}")
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn node_handlers(
        &mut self,
        i: u32,
        row: &NodesRow,
        node_type: NodeType,
        e: &str,
        virtualized: bool,
        filtered: &[EventKind],
        control: &str,
        scope: &Scope,
    ) -> Result<[String; 3], String> {
        let plan = self.plan;
        let mut edges = ["0".to_string(), "0".to_string(), "0".to_string()];
        for h in row.handlers.iter() {
            let h = plan.handler(h);
            if let Some((name, types)) = crate::events::declared(plan, h) {
                let (on, ve) = (self.uses.rt("on"), self.uses.rt("viewEvent"));
                let message = self.uses.rt("onMessage");
                let name = serde_json::to_string(&name).unwrap_or_default();
                let types = types.join(",");
                let a = h.action.0;
                let _ = write!(
                    self.out,
                    "{on}({e},\"message\",{ve}({name},[{types}],a_{a}),{message});"
                );
                continue;
            }
            if matches!(h.event, EventKind::Pinch | EventKind::Pinchrelease) {
                continue;
            }
            let mut args = Vec::new();
            for (k, a) in h.args.iter().enumerate() {
                let f = code::expression(
                    plan,
                    plan.code(plan.arg(a).expr),
                    &self.site_evaluation(
                        scope,
                        i,
                        format!("{} argument {}", h.event.name(), k + 1),
                        false,
                    ),
                    &mut self.uses,
                )?;
                args.push(f);
            }
            match h.event {
                EventKind::Navigate
                | EventKind::Press
                | EventKind::Change
                | EventKind::Input
                | EventKind::Hover
                | EventKind::Focus
                | EventKind::Blur
                | EventKind::Focusin
                | EventKind::Focusout
                | EventKind::Key
                | EventKind::Keycapture
                | EventKind::Keyup
                | EventKind::Submit
                | EventKind::Load
                | EventKind::Message
                | EventKind::Contextmenu
                | EventKind::Dblclick
                | EventKind::Pointerdown
                | EventKind::Pointercancel
                | EventKind::Pointerup
                | EventKind::Pointermove
                | EventKind::Copy
                | EventKind::Cut
                | EventKind::Paste
                | EventKind::Selectionchange
                | EventKind::Beforeinput
                | EventKind::Compositionstart
                | EventKind::Compositionend
                | EventKind::Beforeunload
                // @ref LLP 1125 D8 — midi.js's listeners, through `onMIDI`.
                | EventKind::Midimessage
                | EventKind::Wheel
                | EventKind::Drop
                | EventKind::Dragenter
                | EventKind::Dragover // @ref LLP 1094.000 D18: documents-glue.js's hover.
                | EventKind::Dragleave
                | EventKind::Dragstart // @ref LLP 1094.000 D16: drag-out.js tells the node.
                | EventKind::Dragend
                | EventKind::Atompress // LLP 1045.000 D7: the Markdown editor's and reader's.
                | EventKind::Play
                | EventKind::Playing
                | EventKind::Pause
                | EventKind::Ended
                | EventKind::Error
                | EventKind::Timeupdate
                | EventKind::Durationchange
                | EventKind::Loadedmetadata
                | EventKind::Canplay
                | EventKind::Waiting
                | EventKind::Seeking
                | EventKind::Seeked
                | EventKind::Ratechange
                | EventKind::Volumechange
                | EventKind::Fullscreenchange // @ref LLP 1042: through `media.js`, a bool payload
                // @ref LLP 1042 §9 — an image's, which picture-in-picture.js dispatches on it.
                | EventKind::Enterpictureinpicture
                | EventKind::Leavepictureinpicture
                | EventKind::Pictureinpictureerror
                // @ref LLP 1098 D6 — the media session's, through `media.js`.
                | EventKind::Seekbackward
                | EventKind::Seekforward
                | EventKind::Seekto
                | EventKind::Previoustrack
                | EventKind::Nexttrack
                | EventKind::Stop
                | EventKind::Scroll
                | EventKind::Refresh
                | EventKind::Pan
                | EventKind::Toggle
                | EventKind::Cancel
                | EventKind::Close
                | EventKind::Scrollend
                | EventKind::Scrolldragstart
                | EventKind::Scrolldragend
                | EventKind::Resize
                | EventKind::Intersect
                | EventKind::Currententrychange
                | EventKind::Navigatesuccess
                | EventKind::Navigateerror
                | EventKind::Newwindow // @ref LLP 1020.002 D5, D7: nothing fires them,
                | EventKind::Download // the browser opening its own and downloading,
                | EventKind::Capture // and the runtime refusing a capture (`onFrameCapture`)
                | EventKind::Userpromptopened // @ref LLP 1020.002 D9: the browser's own dialogs
                | EventKind::Historyswipe // @ref LLP 1115.000 D5.5: the browser shows its own arrow
                | EventKind::Swipe
                | EventKind::Select
                | EventKind::Keyboardgeometrychange => {} // @ref LLP 1057.001 §8.1 (swipe), LLP 1039 D11
                // The motion piece's: the swipe's holds, a pan's velocity.
                EventKind::Swiperight
                | EventKind::Swipeleft
                | EventKind::Panrelease
                | EventKind::Heightrelease
                | EventKind::Transformgeometry
                | EventKind::Transformrelease => self.motion = true,
                e if Self::list_event_slot(e).is_some() => {
                    if !virtualized {
                        return Err(Self::list_event_refusal(e));
                    }
                }
                EventKind::Reorderdrop if !virtualized => {
                    self.list = true;
                    self.motion = true;
                    self.out.push_str("$loadLists();");
                }
                EventKind::Reorderdrop | EventKind::Reordertargetchange if virtualized => {
                    self.motion = true
                }
                k => {
                    return Err(format!(
                        "node {i}: the `{}` event is not in the JS target",
                        k.name()
                    ))
                }
            }
            let on = self.uses.rt("on");
            if self.row_actions.contains(&(h.action.0 as usize)) {
                args.insert(0, scope.rows.clone().unwrap_or_else(|| "{}".into()));
            }
            // Evaluated in the action's commit (`.t`) so a trap refuses it (LLP 1090 D1).
            let action = scope.operand(format!("a_{}", h.action.0));
            let handler = if args.is_empty() {
                action
            } else {
                format!("{action}.t(()=>[{}])", args.join(","))
            };
            // The motion and input pieces' events (rt.js), only where used.
            if let Some(piece) = crate::events::piece(h.event) {
                let f = self.uses.rt(piece);
                let _ = write!(self.out, "{f}({e},{handler});");
                continue;
            }
            if h.event == EventKind::Navigate && node_type != NodeType::WebView {
                let nav = self.uses.rt("navigateTo");
                let _ = write!(self.out, "{nav}({handler});");
                continue;
            }
            // A list's edges and visible range are the runner's, from its window (list.js).
            if let Some(slot) = Self::list_event_slot(h.event) {
                edges[slot] = handler;
                continue;
            }
            // The event family's binder (rt.js), imported only where a plan binds it.
            let bind = crate::events::binder_for(plan, h).map(|b| format!(",{}", self.uses.rt(b)));
            let handler = if filtered.contains(&h.event) && plan.action(h.action).writes.len != 0 {
                format!("{}({e},{handler}{control})", self.uses.rt("filterInput"))
            } else {
                handler
            };
            let (bind, name) = (bind.unwrap_or_default(), h.event.name());
            let prefix = plan
                .event_record_prefix(h)
                .map_or(String::new(), |len| format!(",{len}"));
            let _ = write!(self.out, "{on}({e},\"{name}\",{handler}{bind}{prefix});");
        }
        Ok(edges)
    }
}
/// Where a release build's action declarations go once `drop_unused_actions` knows which are named.
const UNITS: &str = "\0actions\0";

/// The actions `js` names: each `a_<i>` not inside a longer name.
fn named(js: &str, count: usize) -> Vec<usize> {
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let b = js.as_bytes();
    (js.match_indices("a_"))
        .filter(|&(i, _)| i == 0 || !ident(b[i - 1]))
        .filter_map(|(i, _)| {
            let digits = b[i + 2..].iter().take_while(|c| c.is_ascii_digit()).count();
            let end = i + 2 + digits;
            (digits > 0 && b.get(end).is_none_or(|&c| !ident(c)))
                .then(|| js[i + 2..end].parse::<usize>().ok())
                .flatten()
                .filter(|&n| n < count)
        })
        .collect()
}
