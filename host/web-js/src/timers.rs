//! A plan's timers on the JS target: each root task, in plan order, as
//! `every` or `frames` from mount — or, for a task with a gate or a key
//! (LLP 1092 D7–D10), as `gated`, its gate and key compiled to functions
//! the commit's gate step calls (schedule.js). Each carries the task's name
//! for the agent's `state.tasks`. Then each `sequence` (LLP 1125 D2), its
//! gate, key and `play` arguments compiled to functions transport.js's
//! gate step calls. The `exactMIDI` and `exactTransport` readers are
//! installed before the plan's resources, which ask them at boot.

use super::Em;
use crate::code::{self, Scope};
use std::fmt::Write as _;

pub(super) fn timers(em: &mut Em<'_>, body: &mut String) -> Result<(), String> {
    if em.plan.timers.iter().any(|t| t.wait != 0) {
        let install = em.uses.rt("timerWaits");
        let _ = write!(body, "{install}();");
    }
    for (i, t) in em.plan.timers.iter().enumerate() {
        if t.owner.is_none() {
            body.push_str(&task(em.plan, i, &Scope::default(), &mut em.uses)?);
        }
    }
    Ok(())
}

/// A task created with its owner's scope. Its action reads captured props at firing time.
pub(super) fn task(
    plan: &exact_plan::Plan,
    i: usize,
    scope: &Scope,
    uses: &mut code::Uses,
) -> Result<String, String> {
    let t = &plan.timers[i];
    debug_assert!(!t.computed_delay || (t.gated || t.keyed));
    let name = serde_json::to_string(plan.str(t.name)).unwrap();
    let mut args = Vec::new();
    if code::touches_rows(plan, plan.code(plan.actions[t.action.0 as usize].body)) {
        args.push(scope.rows.clone().unwrap_or_else(|| "{}".into()));
    }
    for (k, a) in t.args.iter().enumerate() {
        args.push(code::expression(
            plan,
            plan.code(plan.arg(a).expr),
            &code::evaluation(scope, format!("task {name} argument {}", k + 1), false),
            uses,
        )?);
    }
    let action = if args.is_empty() {
        format!("a_{}", t.action.0)
    } else {
        format!("a_{}.t(()=>[{}])", t.action.0, args.join(","))
    };
    if t.gated || t.keyed || plan.timers.iter().any(|t| t.owner.is_some()) {
        let gate = if t.gated {
            code::expression(
                plan,
                plan.code(t.gate),
                &code::evaluation(scope, format!("task {name} gate"), false),
                uses,
            )?
        } else {
            "true".into()
        };
        let key = if t.keyed {
            format!(
                "()=>{}",
                code::expression(
                    plan,
                    plan.code(t.key),
                    &code::evaluation(scope, format!("task {name} key"), false),
                    uses
                )?
            )
        } else {
            "0".into()
        };
        let gated = uses.rt("gated");
        let path = if t.owner.is_some() {
            scope.path.as_deref().unwrap_or("\"\"")
        } else {
            "null"
        };
        let delay = if t.computed_delay {
            format!(
                ",()=>{}",
                code::expression(
                    plan,
                    plan.code(t.delay),
                    &code::evaluation(scope, format!("task {name} delay"), false),
                    uses,
                )?
            )
        } else {
            String::new()
        };
        return Ok(format!(
            "{gated}({},{action},{},{},()=>{gate},{key},{name},{},{},{},{},{i},{path}{delay});",
            t.interval_ms,
            t.once as u8,
            t.frame as u8,
            t.wait,
            t.max_ms,
            t.tolerance_ms,
            t.change as u8
        ));
    }
    if t.frame {
        let frames = uses.rt("frames");
        return Ok(format!("{frames}({action},{name},{i});"));
    }
    let every = uses.rt("every");
    Ok(format!(
        "{every}({},{action},{},{name},{},{},{},{i});",
        t.interval_ms, t.once as u8, t.wait, t.max_ms, t.tolerance_ms
    ))
}

/// The `exactMIDI` readers, each its fields and a port list's port fields,
/// and whether the plan uses MIDI, for midi.js (LLP 1125 D6); whether the
/// module imports it.
pub(super) fn midi(em: &mut Em<'_>, body: &mut String) -> Result<bool, String> {
    use exact_runner::midi::{FIELDS, PORT_FIELDS, SENT_FIELDS, SOURCE};
    let plan = em.plan;
    if !exact_runner::uses::keeps_midi(plan) {
        return Ok(false);
    }
    let name = |s: &str| serde_json::to_string(s).unwrap();
    let mut readers = Vec::new();
    for r in plan
        .resources
        .iter()
        .filter(|r| plan.str(r.source) == SOURCE)
    {
        let resource = plan.str(r.name);
        let t = &plan.types[r.ty.0 as usize];
        if t.kind != exact_plan::TypeKind::Record {
            return Err(format!("resource {resource}: `{SOURCE}` answers a record"));
        }
        let (mut fields, mut ports) = (Vec::new(), Vec::new());
        for f in t.fields.iter() {
            let field = &plan.fields[f.0 as usize];
            let fname = plan.str(field.name);
            if !FIELDS.contains(&fname) {
                return Err(format!("resource {resource}: `{SOURCE}` has no `{fname}`"));
            }
            fields.push(name(fname));
            let list = &plan.types[field.ty.0 as usize];
            if let Some(item) = list.elem.map(|e| &plan.types[e.0 as usize]) {
                let keys: Vec<String> = item
                    .fields
                    .iter()
                    .map(|p| plan.str(plan.fields[p.0 as usize].name))
                    .filter(|p| match fname {
                        "sent" => SENT_FIELDS.contains(p),
                        _ => PORT_FIELDS.contains(p),
                    })
                    .map(name)
                    .collect();
                ports.push(format!("{}:[{}]", name(fname), keys.join(",")));
            }
        }
        readers.push(format!(
            "{}:[[{}],{{{}}}]",
            name(resource),
            fields.join(","),
            ports.join(",")
        ));
    }
    let uses = exact_runner::uses::uses_midi(plan);
    let _ = write!(body, "$midi({{{}}},{});", readers.join(","), uses as u8);
    Ok(true)
}

/// The `exactTransport` readers, for transport.js; whether the module
/// imports it (a plan that reads the transport or declares a sequence).
pub(super) fn transport(em: &mut Em<'_>, body: &mut String) -> Result<bool, String> {
    use exact_runner::transport::{FIELDS, SOURCE};
    let plan = em.plan;
    let mut readers = Vec::new();
    for r in plan
        .resources
        .iter()
        .filter(|r| plan.str(r.source) == SOURCE)
    {
        let resource = plan.str(r.name);
        let t = &plan.types[r.ty.0 as usize];
        if t.kind != exact_plan::TypeKind::Record {
            return Err(format!("resource {resource}: `{SOURCE}` answers a record"));
        }
        let mut names = Vec::new();
        for f in t.fields.iter() {
            let field = plan.str(plan.fields[f.0 as usize].name);
            if !FIELDS.contains(&field) {
                return Err(format!("resource {resource}: `{SOURCE}` has no `{field}`"));
            }
            names.push(serde_json::to_string(field).unwrap());
        }
        readers.push(format!(
            "{}:[{}]",
            serde_json::to_string(resource).unwrap(),
            names.join(",")
        ));
    }
    if plan.sequences.is_empty() && readers.is_empty() {
        return Ok(false);
    }
    let _ = write!(body, "$transport({{{}}});", readers.join(","));
    Ok(true)
}

/// Every sequence, for transport.js, armed after mount as the runner's boot arms them.
pub(super) fn sequences(em: &mut Em<'_>, body: &mut String) -> Result<(), String> {
    let plan = em.plan;
    let top = Scope::default();
    // One call for them all: transport.js reads every gate before it arms any.
    let mut entries = Vec::new();
    for q in plan.sequences.iter() {
        let name = serde_json::to_string(plan.str(q.name)).unwrap();
        let mut f = |c, role: &str| {
            code::expression(
                plan,
                plan.code(c),
                &code::evaluation(&top, format!("sequence {name} {role}"), false),
                &mut em.uses,
            )
            .map_err(|e| format!("sequence {name}: {e}"))
        };
        let gate = f(q.gate, "gate")?;
        let key = if q.keyed {
            format!("()=>{}", f(q.key, "key")?)
        } else {
            "0".into()
        };
        let args = [q.tracks, q.bpm, q.from, q.count_in, q.clock, q.clock_out]
            .into_iter()
            .enumerate()
            .map(|(k, c)| f(c, &format!("argument {}", k + 1)))
            .collect::<Result<Vec<_>, _>>()?;
        let ended = q.ended.map_or("null".into(), |a| format!("a_{}", a.0));
        entries.push(format!(
            "[()=>{gate},{key},()=>[{}],{ended},{name}]",
            args.join(",")
        ));
    }
    if !entries.is_empty() {
        let _ = write!(body, "$sequence([{}]);", entries.join(","));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn computed_after_delay_emits_delay_thunk_for_root_and_child_tasks() {
        let sse = contract::compile(
            "shape LiveEvents\n  reconnectDelayMs: number\n  reconnectAttempt: number\ncomponent App\n  state liveEvents = LiveEvents(reconnectDelayMs=250, reconnectAttempt=1)\n  action reconnectLiveEvents\n    liveEvents = LiveEvents(liveEvents, reconnectAttempt=liveEvents.reconnectAttempt + 1)\n  task sseRetry when liveEvents.reconnectDelayMs > 0 key=liveEvents.reconnectAttempt\n    after(liveEvents.reconnectDelayMs, reconnectLiveEvents)\n  view\n    text `${liveEvents.reconnectAttempt}`\n",
        )
        .unwrap();
        let emitted = crate::emit::emit(&sse, false, false).expect("C1 SSE retry emits");
        assert!(
            emitted.js.contains(r#""sseRetry",0,0,0,0,0,null,()=>"#),
            "expected delay thunk on gated(): {}",
            emitted.js
        );

        let metered = contract::compile(
            "component App\n  state on = false\n  state n = 10\n  action tick\n    on = false\n  task retry when on\n    after(range(n).length, tick)\n  view\n    text `${n}`\n",
        )
        .unwrap();
        let emitted = crate::emit::emit(&metered, false, false).expect("metered delay emits");
        assert!(
            emitted.names.contains("export const commitTraps=true;"),
            "metered delay must enable commit-trap reporting: {}",
            emitted.names
        );

        // Child prop, inject, and derive computed delays emit delay thunks even when
        // they substitute to a numeric literal (`500`).
        for (label, source) in [
            (
                "child dynamic prop",
                "component App\n  state show = true\n  state delay = 250\n  view\n    column\n      if show\n        Retry(delay=delay)\ncomponent Retry\n  props\n    delay: number\n  state n = 0\n  action tick\n    n = n + 1\n  task childRetry when true\n    after(delay, tick)\n  view\n    text `${n}`\n",
            ),
            (
                "prop literal",
                "component App\n  view\n    Retry(delay=500)\ncomponent Retry\n  props\n    delay: number\n  state n = 0\n  action tick\n    n = n + 1\n  task childRetry when true\n    after(delay, tick)\n  view\n    text `${n}`\n",
            ),
            (
                "inject literal",
                "component App\n  provide\n    delay = 500\n  view\n    Retry()\ncomponent Retry\n  inject\n    delay: number\n  state n = 0\n  action tick\n    n = n + 1\n  task childRetry when true\n    after(delay, tick)\n  view\n    text `${n}`\n",
            ),
            (
                "child derive literal",
                "component App\n  view\n    Retry()\ncomponent Retry\n  derive delay = 500\n  state n = 0\n  action tick\n    n = n + 1\n  task childRetry when true\n    after(delay, tick)\n  view\n    text `${n}`\n",
            ),
        ] {
            let plan = contract::compile(source).expect(label);
            let out = crate::emit::emit(&plan, false, false).expect(label);
            assert!(
                out.js.contains(",()=>"),
                "{label}: expected delay thunk in emitted JS: {}",
                out.js
            );
        }
    }

    #[test]
    fn metered_timer_argument_wraps_in_evaluation_label() {
        let metered = contract::compile(
            "component App\n  view\n    Clock(value=range(100000).length)\ncomponent Clock\n  props\n    value: number\n  state seen = 0\n  action tick\n    seen = value\n  task beat mount\n    every(100, tick)\n  view\n    text `${seen}`\n",
        )
        .unwrap();
        let out = crate::emit::emit(&metered, false, false).unwrap();
        let task_name = serde_json::to_string(metered.str(metered.timers[0].name)).unwrap();
        let expected = format!(
            "$E($e,{},0)",
            serde_json::to_string(&format!("task {task_name} argument 1")).unwrap()
        );
        assert!(
            out.js.contains(&expected),
            "expected {expected} on metered timer arg: {}",
            out.js
        );
        assert!(
            out.names.contains("export const commitTraps=true;"),
            "{}",
            out.names
        );

        let unmetered = contract::compile(
            "component App\n  view\n    Clock(value=42)\ncomponent Clock\n  props\n    value: number\n  state seen = 0\n  action tick\n    seen = value\n  task beat mount\n    every(100, tick)\n  view\n    text `${seen}`\n",
        )
        .unwrap();
        let out = crate::emit::emit(&unmetered, false, false).unwrap();
        assert!(
            !out.js.contains("$E("),
            "unmetered timer arg should not emit $E: {}",
            out.js
        );
        assert!(
            out.names.contains("export const commitTraps=false;"),
            "{}",
            out.names
        );
    }
}
