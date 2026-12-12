//! Shared `Plan.fns` helper emission for the JS target (LLP 1005 §1, §4; expo/exact#1110).
//!
//! Each `fns` row that does not touch caller-local scope (frames, action params,
//! arm-owned rows, or action writes) is translated once into a `const $fn_<k>`
//! arrow function inside the app module, so repeated calls emit only a call site
//! with zero body duplication and plans without `fns` emit zero extra bytes.

use crate::code::{paren_object, Body, Scope, Translator, Uses};
use exact_plan::{FnsId, Opcode, Plan, Stdlib};
use exact_runner::vm::{instructions, Instruction};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// The roster entries that build a string past `MAX_STRING`'s reach, and
/// `sortBy`'s list: budget.js checks their result at the call's pc.
pub(crate) fn checked(f: Stdlib) -> bool {
    matches!(
        f,
        Stdlib::Join
            | Stdlib::SortBy
            | Stdlib::T
            | Stdlib::EncodeURIComponent
            | Stdlib::EncodeRouteSegment
            | Stdlib::EscapeHtml
            | Stdlib::ReplaceAll
            | Stdlib::ToLowerCase
            | Stdlib::ToUpperCase
            | Stdlib::FoldAccents
    )
}

/// The roster entries that take list steps on the caller's budget: `join`,
/// and the list builders (LLP 1088 §9.1), which take its `$s` and leave
/// their own steps in budget.js's `ST`.
pub(crate) fn stepped(f: u64) -> bool {
    [
        Stdlib::Join,
        Stdlib::Concat,
        Stdlib::Slice,
        Stdlib::Includes,
        Stdlib::IndexOf,
        Stdlib::Split,
        Stdlib::Sum,
        Stdlib::Range,
        Stdlib::Flat,
    ]
    .iter()
    .any(|&g| f == g as u64)
}

/// Whether `ins` takes list steps, so its function counts them (D1).
pub(crate) fn metered(ins: &[Instruction]) -> bool {
    ins.iter().any(|i| {
        matches!(i.op, Opcode::Map | Opcode::Filter) || i.op == Opcode::Call && stepped(i.args[0])
    })
}

/// Whether `code` reads or writes a row slot, owned resource, owned mutation,
/// or arm-owned child derive.
pub fn touches_rows(plan: &Plan, code: &[u8]) -> bool {
    exact_runner::vm::transitive_instructions(plan, code)
        .flatten()
        .any(|i| {
            matches!(i.op, Opcode::LoadSlot | Opcode::StoreSlot)
                && plan.slots[i.args[0] as usize].owner.is_some()
                || i.op == Opcode::LoadDerive && plan.derives[i.args[0] as usize].owner.is_some()
                || reads_resource(i.op) && plan.resources[i.args[0] as usize].owner.is_some()
                || reads_mutation(i.op) && plan.mutations[i.args[0] as usize].owner.is_some()
        })
}

/// Whether `op` sends to or reads mutation `args[0]`.
fn reads_mutation(op: Opcode) -> bool {
    matches!(
        op,
        Opcode::Send | Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation
    )
}

/// Whether `op` reads or refreshes resource `args[0]`.
fn reads_resource(op: Opcode) -> bool {
    matches!(
        op,
        Opcode::LoadResource
            | Opcode::Refresh
            | Opcode::PendingResource
            | Opcode::CurrentResource
            | Opcode::FailedResource
            | Opcode::FailureResource
    )
}

/// One translated shared `fns` row cached in [`Uses::fns`].
#[derive(Clone, Default)]
pub struct FnDef {
    pub js: String,
    pub needs_budget: bool,
    pub can_trap: bool,
    pub max_depth: usize,
}

/// Static maximum call-chain depth rooted at `fn_idx`, rejecting out-of-range
/// targets and non-decreasing callee indices (`g >= k`). Reuses `cached` for
/// rows already translated.
fn fn_max_depth(
    plan: &Plan,
    fn_idx: usize,
    cached: &BTreeMap<usize, FnDef>,
) -> Result<usize, String> {
    fn visit(
        plan: &Plan,
        k: usize,
        cached: &BTreeMap<usize, FnDef>,
        memo: &mut BTreeMap<usize, usize>,
    ) -> Result<usize, String> {
        if let Some(def) = cached.get(&k) {
            return Ok(def.max_depth);
        }
        if let Some(&d) = memo.get(&k) {
            return Ok(d);
        }
        if k >= plan.fn_count() {
            return Err(format!("CallFn target {k} out of range"));
        }
        let row = plan.fn_row(FnsId(k as u32));
        let mut child_depth = 0usize;
        for ins in instructions(plan.shared(row.body)) {
            let ins = ins.map_err(|t| format!("malformed fn {k} code: {t:?}"))?;
            if ins.op == Opcode::CallFn {
                let g = ins.args[0] as usize;
                if g >= k {
                    return Err(format!("CallFn target {g} out of order in fn {k}"));
                }
                child_depth = child_depth.max(visit(plan, g, cached, memo)?);
            }
        }
        let depth = 1 + child_depth;
        memo.insert(k, depth);
        Ok(depth)
    }
    visit(plan, fn_idx, cached, &mut BTreeMap::new())
}

/// Whether `fns` row `fn_idx` or any transitive callee takes list steps or reads
/// an unsettled derive, requiring the caller's shared `$budget`.
pub(crate) fn fn_needs_budget(plan: &Plan, fn_idx: usize) -> bool {
    let mut stack = vec![fn_idx];
    let mut seen = BTreeSet::new();
    while let Some(k) = stack.pop() {
        if k >= plan.fn_count() || !seen.insert(k) {
            continue;
        }
        let row = plan.fn_row(FnsId(k as u32));
        for ins in instructions(plan.shared(row.body)).flatten() {
            match ins.op {
                Opcode::Map | Opcode::Filter => return true,
                Opcode::Call if stepped(ins.args[0]) => return true,
                Opcode::LoadDerive if plan.unsettled_body(ins.args[0] as u32).is_some() => {
                    return true;
                }
                Opcode::CallFn => stack.push(ins.args[0] as usize),
                _ => {}
            }
        }
    }
    false
}

/// Whether `ins` calls any `fns` row that needs the caller's `$budget`.
pub(crate) fn calls_budgeted_fn(plan: &Plan, ins: &[Instruction]) -> bool {
    ins.iter()
        .any(|i| i.op == Opcode::CallFn && fn_needs_budget(plan, i.args[0] as usize))
}

/// Whether `fns` row `fn_idx` or any transitive callee reads or writes bindings
/// that live only in a dynamic caller scope (region frames, action params,
/// arm-owned rows, or action effects).
pub(crate) fn fn_uses_caller_scope(plan: &Plan, fn_idx: usize) -> bool {
    let mut stack = vec![fn_idx];
    let mut seen = BTreeSet::new();
    while let Some(k) = stack.pop() {
        if k >= plan.fn_count() || !seen.insert(k) {
            continue;
        }
        let row = plan.fn_row(FnsId(k as u32));
        for ins in instructions(plan.shared(row.body)).flatten() {
            let idx = ins.args[0] as usize;
            match ins.op {
                Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::LoadBound
                | Opcode::LoadParam
                | Opcode::StoreSlot
                | Opcode::Command
                | Opcode::Refresh
                | Opcode::Send => return true,
                Opcode::LoadSlot if plan.slots.get(idx).is_some_and(|s| s.owner.is_some()) => {
                    return true;
                }
                Opcode::LoadDerive if plan.derives.get(idx).is_some_and(|d| d.owner.is_some()) => {
                    return true;
                }
                Opcode::LoadResource
                | Opcode::PendingResource
                | Opcode::CurrentResource
                | Opcode::FailedResource
                | Opcode::FailureResource
                    if plan.resources.get(idx).is_some_and(|r| r.owner.is_some()) =>
                {
                    return true;
                }
                Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation
                    if plan.mutations.get(idx).is_some_and(|m| m.owner.is_some()) =>
                {
                    return true;
                }
                Opcode::CallFn => stack.push(idx),
                _ => {}
            }
        }
    }
    false
}

/// Translate `fns` row `fn_idx` once into `uses.fns` and return
/// `(needs_budget, can_trap)`.
pub(crate) fn ensure_fn(
    plan: &Plan,
    fn_idx: usize,
    max_depth: usize,
    uses: &mut Uses,
) -> Result<(bool, bool), String> {
    if let Some(def) = uses.fns.get(&fn_idx) {
        return Ok((def.needs_budget, def.can_trap));
    }
    if fn_idx >= plan.fn_count() {
        return Err(format!("CallFn target {fn_idx} out of range"));
    }
    let row = plan.fn_row(FnsId(fn_idx as u32));
    if !row.value {
        return Err(format!("CallFn target {fn_idx} does not return a value"));
    }
    let bytes = plan.shared(row.body);
    let ins: Vec<Instruction> = instructions(bytes)
        .collect::<Result<_, _>>()
        .map_err(|t| format!("malformed fn {fn_idx} code: {t:?}"))?;
    let needs_budget = fn_needs_budget(plan, fn_idx);
    let before = uses.metered;
    let root_scope = Scope::default();
    let mut t = Translator::new_fn(
        needs_budget,
        plan,
        &root_scope,
        uses,
        bytes.len(),
        row.arity,
        Some(fn_idx),
        1,
    );
    let body = t.range(&ins, 0, ins.len())?;
    let mut ps: Vec<String> = (0..row.arity).map(|i| format!("l{i}")).collect();
    if needs_budget {
        ps.push("$budget".into());
    }
    let head = format!("({})", ps.join(","));
    let js = format_fn_body(&head, &t, body);
    let can_trap = uses.metered > before || needs_budget;
    uses.fns.insert(
        fn_idx,
        FnDef {
            js,
            needs_budget,
            can_trap,
            max_depth,
        },
    );
    Ok((needs_budget, can_trap))
}

/// Translate a synthetic caller-scoped `fns` row inline as an immediately
/// invoked arrow so it sees the caller's lexical frames, row slots, and params.
pub(crate) fn translate_scoped_call(
    plan: &Plan,
    fn_idx: usize,
    args: &[String],
    shared: bool,
    scope: &Scope,
    uses: &mut Uses,
    fn_depth: usize,
) -> Result<String, String> {
    let row = plan.fn_row(FnsId(fn_idx as u32));
    let bytes = plan.shared(row.body);
    let ins: Vec<Instruction> = instructions(bytes)
        .collect::<Result<_, _>>()
        .map_err(|t| format!("malformed fn {fn_idx} code: {t:?}"))?;
    let mut t = Translator::new_fn(
        shared,
        plan,
        scope,
        uses,
        bytes.len(),
        row.arity,
        Some(fn_idx),
        fn_depth + 1,
    );
    let body = t.range(&ins, 0, ins.len())?;
    let ps: Vec<String> = (0..row.arity).map(|i| format!("l{i}")).collect();
    let head = format!("({})", ps.join(","));
    let f = format_fn_body(&head, &t, body);
    Ok(format!("({f})({})", args.join(",")))
}

fn format_fn_body(head: &str, t: &Translator<'_>, body: Body) -> String {
    match body {
        Body::Expr(e) if t.out_is_empty() => format!("{head}=>{}", paren_object(&e)),
        Body::Expr(e) => format!("{head}=>{{{}{}return {e};}}", t.decls(), t.out()),
        Body::Stmts => format!("{head}=>{{{}{}}}", t.decls(), t.out()),
    }
}

/// Translate one `Opcode::CallFn` into its JS call expression.
#[allow(clippy::too_many_arguments)]
pub(crate) fn translate_call(
    plan: &Plan,
    fn_idx: usize,
    base: u16,
    pc: usize,
    locals: u16,
    shared: bool,
    scope: &Scope,
    uses: &mut Uses,
    fn_limit: Option<usize>,
    fn_depth: usize,
) -> Result<String, String> {
    if fn_idx >= plan.fn_count() || fn_limit.is_some_and(|lim| fn_idx >= lim) {
        return Err(format!("CallFn target {fn_idx} invalid at pc {pc}"));
    }
    let max_depth = fn_max_depth(plan, fn_idx, &uses.fns)?;
    if fn_depth + max_depth > exact_plan::MAX_FN_DEPTH as usize {
        return Err(format!("CallFn depth exceeded at pc {pc}"));
    }
    let row = plan.fn_row(FnsId(fn_idx as u32));
    if !row.value {
        return Err(format!("CallFn target {fn_idx} does not return a value"));
    }
    let Some(end) = base.checked_add(row.arity).filter(|&e| e <= locals) else {
        return Err(format!("CallFn locals out of range at pc {pc}"));
    };
    let mut args: Vec<String> = (base..end).map(|k| format!("l{k}")).collect();
    if fn_uses_caller_scope(plan, fn_idx) {
        return translate_scoped_call(plan, fn_idx, &args, shared, scope, uses, fn_depth);
    }
    let (needs_budget, can_trap) = ensure_fn(plan, fn_idx, max_depth, uses)?;
    if can_trap {
        uses.metered += 1;
    }
    if needs_budget {
        args.push("$budget".into());
    }
    let callee = scope.operand(format!("$fn_{fn_idx}"));
    Ok(format!("{callee}({})", args.join(",")))
}

/// Emit `const $fn_<k>=...;` declarations in callee-first order.
/// Returns an empty string when no `fns` row was used.
pub(crate) fn declarations(uses: &Uses) -> String {
    if uses.fns.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for (k, def) in &uses.fns {
        let _ = write!(out, "const $fn_{k}={};\n", def.js);
    }
    out
}
