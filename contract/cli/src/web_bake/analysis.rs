//! Static plan analysis for the web JS build's partial bake (expo/exact#3608):
//! resource dependency closure, router dependence, device-specific launch
//! inputs, and transcendental ops outside `$baked`.

use super::{is_rust_source, ArgOutcome, RowAnswers};
use exact_plan::{Code, Opcode, Plan, SlotsId, Stdlib, TypeKind};
use std::collections::{BTreeMap, BTreeSet};

/// Push a resource row's `when` gate, `for … in` subject/key, and enclosing
/// region expressions onto `queue`.
fn push_resource_control_exprs(plan: &Plan, row: &exact_plan::ResourcesRow, queue: &mut Vec<Code>) {
    if let Some(gate) = row.gate.iter().next() {
        queue.push(plan.arg(gate).expr);
    }
    if let Some((subject, key)) = plan.resource_each(row) {
        queue.push(subject);
        queue.push(key);
    }
    let mut arm = row.owner;
    for _ in 0..plan.arms.len() {
        let Some(a) = arm else { break };
        let region = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
        queue.push(region.subject);
        queue.push(region.key);
        arm = region.arm.or_else(|| {
            let mut node = region.parent;
            for _ in 0..plan.nodes.len() {
                let p = node?;
                let nrow = plan.node(p);
                if nrow.arm.is_some() {
                    return nrow.arm;
                }
                node = nrow.parent;
            }
            None
        });
    }
}

/// Push a resource row's argument, `when` gate, `for … in` subject/key, and
/// enclosing region expressions onto `queue`.
fn push_resource_exprs(plan: &Plan, row: &exact_plan::ResourcesRow, queue: &mut Vec<Code>) {
    for a in row.args.iter() {
        queue.push(plan.arg(a).expr);
    }
    push_resource_control_exprs(plan, row, queue);
}

/// For each resource row in `plan`, every upstream resource row whose value can
/// flow into its arguments, `when` gate, `for … in` subject/key, or enclosing
/// region expressions (transitively through slots, derives, and placeholders).
pub(super) fn resource_arg_deps(plan: &Plan) -> Vec<Vec<usize>> {
    let n_res = plan.resources.len();
    let n_slots = plan.slots.len();
    let n_derives = plan.derives.len();
    let mut direct: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n_res];

    for (i, row) in plan.resources.iter().enumerate() {
        let mut queue: Vec<Code> = Vec::new();
        push_resource_exprs(plan, row, &mut queue);

        let mut seen_slots = vec![false; n_slots];
        let mut seen_derives = vec![false; n_derives];
        let mut seen_fns = vec![false; plan.fn_count()];
        let mut head = 0usize;
        while head < queue.len() {
            let code = queue[head];
            head += 1;
            for ins in exact_runner::vm::instructions(plan.read_code(plan.shared(code)).0)
                .map_while(Result::ok)
            {
                let idx = ins.args[0] as usize;
                match ins.op {
                    Opcode::LoadSlot if idx < n_slots && !seen_slots[idx] => {
                        seen_slots[idx] = true;
                        queue.push(plan.slots[idx].init);
                    }
                    Opcode::LoadDerive if idx < n_derives && !seen_derives[idx] => {
                        seen_derives[idx] = true;
                        queue.push(plan.derives[idx].body);
                    }
                    Opcode::CallFn if idx < seen_fns.len() && !seen_fns[idx] => {
                        seen_fns[idx] = true;
                        queue.push(plan.fn_row(exact_plan::FnsId(idx as u32)).body);
                    }
                    Opcode::LoadResource
                    | Opcode::PendingResource
                    | Opcode::CurrentResource
                    | Opcode::FailedResource
                    | Opcode::FailureResource
                        if idx < n_res =>
                    {
                        direct[i].insert(idx);
                        if let Some(ph) = plan.resources[idx].placeholder {
                            direct[i].insert(ph.0 as usize);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // Transitive closure over the resource dependency graph (bounded by n_res).
    let mut deps = direct;
    for _ in 0..n_res {
        let mut changed = false;
        for i in 0..n_res {
            let current: Vec<usize> = deps[i].iter().copied().collect();
            for u in current {
                if u == i {
                    continue;
                }
                let upstream: Vec<usize> = deps[u].iter().copied().collect();
                for v in upstream {
                    if deps[i].insert(v) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }
    deps.into_iter().map(|s| s.into_iter().collect()).collect()
}

/// Whether any declared resource in `plan` (via its arguments, `when` gate,
/// `for … in` subject/key, enclosing region expressions, or transitively via
/// slots, derives, or upstream resources) depends on the router slot.
pub(super) fn any_resource_reads_router(plan: &Plan) -> bool {
    let Some(router) = plan.router else {
        return false;
    };
    let n_slots = plan.slots.len();
    let n_derives = plan.derives.len();
    let mut queue: Vec<Code> = Vec::new();
    let mut seen_slots = vec![false; n_slots];
    let mut seen_derives = vec![false; n_derives];
    let mut seen_fns = vec![false; plan.fn_count()];

    for row in &plan.resources {
        push_resource_exprs(plan, row, &mut queue);
    }

    let mut head = 0usize;
    while head < queue.len() {
        let code = queue[head];
        head += 1;
        for ins in exact_runner::vm::instructions(plan.read_code(plan.shared(code)).0)
            .map_while(Result::ok)
        {
            let idx = ins.args[0] as usize;
            match ins.op {
                Opcode::LoadSlot if idx == router.0 as usize => return true,
                Opcode::LoadSlot if idx < n_slots && !seen_slots[idx] => {
                    seen_slots[idx] = true;
                    queue.push(plan.slots[idx].init);
                }
                Opcode::LoadDerive if idx < n_derives && !seen_derives[idx] => {
                    seen_derives[idx] = true;
                    queue.push(plan.derives[idx].body);
                }
                Opcode::CallFn if idx < seen_fns.len() && !seen_fns[idx] => {
                    seen_fns[idx] = true;
                    queue.push(plan.fn_row(exact_plan::FnsId(idx as u32)).body);
                }
                _ => {}
            }
        }
    }
    false
}

/// Whether host-fact resource `dep` can vary across launches beyond what the
/// web bake enumerates (`exactDelivery`, `exactPage().platform`, and
/// `exactTime().resolvedLocale` are covered by the web target and locale passes).
fn is_device_host_fact(plan: &Plan, dep: &exact_plan::ResourcesRow) -> bool {
    let src = plan.str(dep.source);
    if src == "exactDelivery" {
        return false;
    }
    if src == "exactPage" || src == "exactTime" {
        let allowed = if src == "exactPage" {
            "platform"
        } else {
            "resolvedLocale"
        };
        let ty = &plan.types[dep.ty.0 as usize];
        if ty.kind == TypeKind::Record
            && ty
                .fields
                .iter()
                .all(|f| plan.str(plan.fields[f.0 as usize].name) == allowed)
        {
            return false;
        }
        return true;
    }
    exact_plan::runner_owned_source(src) || exact_runner::native_geometry::is_geometry(src)
}

fn row_has_settled(by_args: &BTreeMap<usize, RowAnswers>, row: usize) -> bool {
    by_args.get(&row).is_some_and(|slot| {
        !slot.conflict
            && slot
                .entries
                .iter()
                .any(|(_, outcome)| matches!(outcome, ArgOutcome::Settled(_)))
    })
}

/// Whether any Rust-answered resource in `plan` receives a device-specific or
/// non-enumerable launch input (persisted state, `#format`, device host facts,
/// query/fragment/formatting stdlib calls, or an upstream store-reading,
/// deferred, tainted, native-module, or unsettled non-Rust resource). Because
/// all Rust calls share one stateful module session, even a 0-arg `else` row
/// can depend on what a preceding Rust call observed.
pub(super) fn any_rust_resource_has_device_input(
    plan: &Plan,
    rust_sources: Option<&[String]>,
    all_readers: &BTreeSet<usize>,
    by_args: &BTreeMap<usize, RowAnswers>,
    tainted_clock: &[bool],
    tainted_entropy: &[bool],
    deferred: &BTreeSet<usize>,
) -> bool {
    let n_slots = plan.slots.len();
    let n_derives = plan.derives.len();
    let n_res = plan.resources.len();
    let mut queue: Vec<Code> = Vec::new();
    for row in &plan.resources {
        if is_rust_source(plan, plan.str(row.source), rust_sources) {
            push_resource_exprs(plan, row, &mut queue);
        }
    }
    let mut seen_slots = vec![false; n_slots];
    let mut seen_derives = vec![false; n_derives];
    let mut seen_fns = vec![false; plan.fn_count()];
    let mut seen_res = vec![false; n_res];
    let mut head = 0usize;
    while head < queue.len() {
        let code = queue[head];
        head += 1;
        for ins in exact_runner::vm::instructions(plan.read_code(plan.shared(code)).0)
            .map_while(Result::ok)
        {
            let idx = ins.args[0] as usize;
            match ins.op {
                Opcode::LoadSlot if idx < n_slots && !seen_slots[idx] => {
                    seen_slots[idx] = true;
                    let sid = Some(SlotsId(idx as u32));
                    if plan.locale == sid || plan.router == sid {
                        continue;
                    }
                    if plan.format == sid || plan.slots[idx].is_persisted() {
                        return true;
                    }
                    queue.push(plan.slots[idx].init);
                }
                Opcode::LoadDerive if idx < n_derives && !seen_derives[idx] => {
                    seen_derives[idx] = true;
                    queue.push(plan.derives[idx].body);
                }
                Opcode::CallFn if idx < seen_fns.len() && !seen_fns[idx] => {
                    seen_fns[idx] = true;
                    queue.push(plan.fn_row(exact_plan::FnsId(idx as u32)).body);
                }
                Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::CurrentResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                    if idx < n_res && !seen_res[idx] =>
                {
                    seen_res[idx] = true;
                    let dep = &plan.resources[idx];
                    let dep_source = plan.str(dep.source);
                    let dep_unsettled = !is_rust_source(plan, dep_source, rust_sources)
                        && !exact_plan::runner_owned_source(dep_source)
                        && !exact_runner::native_geometry::is_geometry(dep_source)
                        && !row_has_settled(by_args, idx);
                    if is_device_host_fact(plan, dep)
                        || all_readers.contains(&idx)
                        || tainted_clock[idx]
                        || tainted_entropy[idx]
                        || deferred.contains(&idx)
                        || plan.module_named(dep_source).is_some()
                        || dep_unsettled
                    {
                        return true;
                    }
                    push_resource_exprs(plan, dep, &mut queue);
                    if let Some(ph) = dep.placeholder {
                        let ph_idx = ph.0 as usize;
                        if ph_idx < n_res && !seen_res[ph_idx] {
                            seen_res[ph_idx] = true;
                            if all_readers.contains(&ph_idx)
                                || tainted_clock[ph_idx]
                                || tainted_entropy[ph_idx]
                            {
                                return true;
                            }
                            push_resource_exprs(plan, &plan.resources[ph_idx], &mut queue);
                        }
                    }
                }
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(idx as u8),
                        Some(
                            Stdlib::SearchParam
                                | Stdlib::Fragment
                                | Stdlib::PerformanceNow
                                | Stdlib::FormatShortcut
                                | Stdlib::SharedFiles
                                | Stdlib::ShareId
                                | Stdlib::FormatTime
                                | Stdlib::FormatDate
                                | Stdlib::FormatNumber
                                | Stdlib::FormatDecimal
                                | Stdlib::FormatDay
                                | Stdlib::CalendarDiff
                                | Stdlib::Frame
                                | Stdlib::Measure
                                | Stdlib::RangeFrame
                                | Stdlib::ScrollMetrics
                                | Stdlib::ElementFromPoint
                                | Stdlib::ElementsFromPoint
                                | Stdlib::QuerySelectorAll
                                | Stdlib::CssValue
                        )
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}

/// Whether any Rust resource's `when` gate, `each` declaration (which does not
/// use `$baked`), or enclosing region invokes a transcendental math op whose
/// rounding can differ between Rust `libm` and the browser.
pub(super) fn any_rust_gate_or_each_uses_transcendental(
    plan: &Plan,
    rust_sources: Option<&[String]>,
) -> bool {
    let mut queue: Vec<Code> = Vec::new();
    for row in &plan.resources {
        if is_rust_source(plan, plan.str(row.source), rust_sources) {
            push_resource_control_exprs(plan, row, &mut queue);
            if row.each.len > 0 {
                for a in row.args.iter() {
                    queue.push(plan.arg(a).expr);
                }
            }
        }
    }
    let mut seen_slots = vec![false; plan.slots.len()];
    let mut seen_derives = vec![false; plan.derives.len()];
    let mut seen_fns = vec![false; plan.fn_count()];
    let mut head = 0usize;
    while head < queue.len() {
        let code = queue[head];
        head += 1;
        for ins in exact_runner::vm::instructions(plan.read_code(plan.shared(code)).0)
            .map_while(Result::ok)
        {
            let idx = ins.args[0] as usize;
            match ins.op {
                Opcode::LoadSlot if idx < seen_slots.len() && !seen_slots[idx] => {
                    seen_slots[idx] = true;
                    queue.push(plan.slots[idx].init);
                }
                Opcode::LoadDerive if idx < seen_derives.len() && !seen_derives[idx] => {
                    seen_derives[idx] = true;
                    queue.push(plan.derives[idx].body);
                }
                Opcode::CallFn if idx < seen_fns.len() && !seen_fns[idx] => {
                    seen_fns[idx] = true;
                    queue.push(plan.fn_row(exact_plan::FnsId(idx as u32)).body);
                }
                Opcode::Call
                    if matches!(
                        Stdlib::from_wire(idx as u8),
                        Some(
                            Stdlib::Sin | Stdlib::Cos | Stdlib::Cbrt | Stdlib::Atan2 | Stdlib::Exp
                        )
                    ) =>
                {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}
