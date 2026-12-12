//! Identify the declared route and parameter for a `Trap::PathParameter`
//! without adding bytes to the plan format.
//!
//! Lowering (`contract/lower/src/routes.rs`) expands `path("route", args…)` to a
//! left-associative `Concat` chain of literal segments (`Str("/")`, `Str(seg)`)
//! and `Call(Stdlib::EncodeRouteSegment)` calls in `route.pattern` order. Walking
//! the body's operand stack recovers that chain and matches it against
//! `plan.routes`.

use crate::machine::{Instruction, Trap};
use exact_plan::{Opcode, Plan, Stdlib};
use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    static LAST: RefCell<Option<(usize, String, String)>> = const { RefCell::new(None) };
}

/// Detail suffix appended to a `Trap::PathParameter` error when the trapping
/// `encodeRouteSegment` belongs to a declared `path(route, …)` call.
pub fn path_parameter_detail(route: &str, param: &str) -> String {
    format!(": route {route:?} parameter {param:?} cannot be empty, `.` or `..`")
}

/// Record (or clear) the route and parameter for the `PathParameter` trap just
/// raised at `pc`. Overwriting on `None` ensures a bare `encodeRouteSegment`
/// never inherits an earlier trap's detail.
pub(crate) fn record(pc: usize, param: Option<(&str, &str)>) {
    LAST.with(|cell| {
        *cell.borrow_mut() = param.map(|(route, p)| (pc, route.to_owned(), p.to_owned()));
    });
}

/// Take the formatted detail for `trap` when it matches the trap just recorded.
pub(crate) fn take_detail(trap: &Trap) -> String {
    let Trap::PathParameter { pc } = trap else {
        return String::new();
    };
    LAST.with(|cell| match cell.borrow_mut().take() {
        Some((saved, route, param)) if saved == *pc => path_parameter_detail(&route, &param),
        _ => String::new(),
    })
}

/// Recover `(route_name, param_name)` for an `EncodeRouteSegment` call at
/// `target_pc` inside `code`, or `None` for a bare `encodeRouteSegment` call
/// or an ambiguous match.
pub fn path_parameter<'a>(
    plan: &'a Plan,
    code: &[u8],
    target_pc: usize,
) -> Option<(&'a str, &'a str)> {
    if plan.routes.is_empty() {
        return None;
    }
    let ins: Vec<Instruction> = crate::vm::instructions(code)
        .collect::<Result<_, _>>()
        .ok()?;
    path_parameter_ins(plan, &ins, target_pc)
}

/// Like [`path_parameter`], over already-decoded instructions.
pub fn path_parameter_ins<'a>(
    plan: &'a Plan,
    ins: &[Instruction],
    target_pc: usize,
) -> Option<(&'a str, &'a str)> {
    if plan.routes.is_empty() {
        return None;
    }
    let slice = enclosing_callback(ins, target_pc);
    let is_encode = slice.iter().any(|x| {
        x.pc == target_pc
            && x.op == Opcode::Call
            && Stdlib::from_wire(x.args[0] as u8) == Some(Stdlib::EncodeRouteSegment)
    });
    if !is_encode {
        return None;
    }
    walk(plan, slice, target_pc)
}

/// Narrow to the innermost inline `Map`/`Filter` callback body containing
/// `target_pc`, since each callback runs with its own fresh operand stack.
fn enclosing_callback(ins: &[Instruction], target_pc: usize) -> &[Instruction] {
    let mut slice = ins;
    'narrow: loop {
        let mut i = 0;
        while i < slice.len() {
            if matches!(slice[i].op, Opcode::Map | Opcode::Filter) {
                let end_pc = slice[i].args[0] as usize;
                let start = i + 1;
                let mut end = start;
                while end < slice.len() && slice[end].pc < end_pc {
                    end += 1;
                }
                if start < end && target_pc >= slice[start].pc && target_pc < end_pc {
                    slice = &slice[start..end];
                    continue 'narrow;
                }
                i = end;
            } else {
                i += 1;
            }
        }
        return slice;
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Leaf<'a> {
    Str(&'a str),
    Encode(usize),
}

#[derive(Clone, PartialEq, Eq)]
enum AbsVal<'a> {
    Spine(Vec<Leaf<'a>>),
    Other,
}

fn merge_stacks<'a>(dst: &mut [AbsVal<'a>], src: &[AbsVal<'a>]) {
    if dst.len() == src.len() {
        for (a, b) in dst.iter_mut().zip(src) {
            if a != b {
                *a = AbsVal::Other;
            }
        }
    } else {
        dst.fill(AbsVal::Other);
    }
}

fn record_jump<'a>(
    incoming: &mut BTreeMap<usize, Vec<AbsVal<'a>>>,
    target: usize,
    stack: &[AbsVal<'a>],
) {
    match incoming.get_mut(&target) {
        Some(prev) => merge_stacks(prev, stack),
        None => {
            incoming.insert(target, stack.to_vec());
        }
    }
}

fn pop_n<T>(stack: &mut Vec<T>, n: usize) -> bool {
    if stack.len() < n {
        return false;
    }
    stack.truncate(stack.len() - n);
    true
}

fn walk<'a>(plan: &'a Plan, slice: &[Instruction], target_pc: usize) -> Option<(&'a str, &'a str)> {
    let mut incoming: BTreeMap<usize, Vec<AbsVal<'a>>> = BTreeMap::new();
    let mut stack: Option<Vec<AbsVal<'a>>> = Some(Vec::new());
    let mut best: Option<(usize, &'a str, &'a str)> = None;
    let mut ambiguous = false;
    let mut i = 0;

    while i < slice.len() {
        let x = &slice[i];
        if let Some(saved) = incoming.remove(&x.pc) {
            match &mut stack {
                Some(cur) => merge_stacks(cur, &saved),
                None => stack = Some(saved),
            }
        }

        // Skip any inner Map/Filter body (enclosing_callback already ruled it out).
        if matches!(x.op, Opcode::Map | Opcode::Filter) {
            let end_pc = x.args[0] as usize;
            if let Some(s) = &mut stack {
                if !pop_n(s, 1) {
                    break;
                }
                s.push(AbsVal::Other);
            }
            i += 1;
            while i < slice.len() && slice[i].pc < end_pc {
                i += 1;
            }
            continue;
        }

        let Some(s) = &mut stack else {
            i += 1;
            continue;
        };

        let a0 = x.args[0];
        match x.op {
            Opcode::Str => match plan.strings.get(a0 as usize) {
                Some(text) => s.push(AbsVal::Spine(vec![Leaf::Str(text)])),
                None => s.push(AbsVal::Other),
            },
            Opcode::Number
            | Opcode::Bool
            | Opcode::None
            | Opcode::Unit
            | Opcode::LoadSlot
            | Opcode::LoadDerive
            | Opcode::LoadResource
            | Opcode::LoadParam
            | Opcode::LoadIndex
            | Opcode::LoadItem
            | Opcode::LoadBound
            | Opcode::LoadLocal
            | Opcode::PendingResource
            | Opcode::FailedResource
            | Opcode::CurrentResource
            | Opcode::FailureResource
            | Opcode::FailedMutation
            | Opcode::FailureMutation
            | Opcode::PendingMutation => s.push(AbsVal::Other),

            Opcode::Some | Opcode::Field | Opcode::Neg | Opcode::Not | Opcode::Unwrap => {
                if !pop_n(s, 1) {
                    break;
                }
                s.push(AbsVal::Other);
            }

            Opcode::Add
            | Opcode::Sub
            | Opcode::Mul
            | Opcode::Div
            | Opcode::Rem
            | Opcode::Lt
            | Opcode::Le
            | Opcode::Gt
            | Opcode::Ge
            | Opcode::Eq
            | Opcode::Ne => {
                if !pop_n(s, 2) {
                    break;
                }
                s.push(AbsVal::Other);
            }

            Opcode::Record => {
                let Some(ty) = plan.types.get(a0 as usize) else {
                    break;
                };
                if !pop_n(s, ty.fields.len as usize) {
                    break;
                }
                s.push(AbsVal::Other);
            }
            Opcode::List => {
                if !pop_n(s, a0 as usize) {
                    break;
                }
                s.push(AbsVal::Other);
            }
            Opcode::NativeProps => {
                if !pop_n(s, a0 as usize * 2) {
                    break;
                }
                s.push(AbsVal::Other);
            }

            Opcode::Concat => {
                let (Some(rhs), Some(lhs)) = (s.pop(), s.pop()) else {
                    break;
                };
                match (lhs, rhs) {
                    (AbsVal::Spine(mut l), AbsVal::Spine(r)) => {
                        l.extend(r);
                        if l.contains(&Leaf::Encode(target_pc)) {
                            match_routes(plan, &l, target_pc, &mut best, &mut ambiguous);
                        }
                        s.push(AbsVal::Spine(l));
                    }
                    _ => s.push(AbsVal::Other),
                }
            }

            Opcode::Call => {
                let Some(f) = Stdlib::from_wire(a0 as u8) else {
                    break;
                };
                if !pop_n(s, f.arity()) {
                    break;
                }
                if f == Stdlib::EncodeRouteSegment {
                    s.push(AbsVal::Spine(vec![Leaf::Encode(x.pc)]));
                } else {
                    s.push(AbsVal::Other);
                }
            }

            Opcode::Jump => {
                record_jump(&mut incoming, a0 as usize, s);
                stack = None;
            }
            Opcode::JumpIfFalse => {
                if !pop_n(s, 1) {
                    break;
                }
                record_jump(&mut incoming, a0 as usize, s);
            }
            Opcode::JumpIfNone => {
                if s.is_empty() {
                    break;
                }
                record_jump(&mut incoming, a0 as usize, s);
            }

            Opcode::StoreSlot | Opcode::Pop | Opcode::BindLocal => {
                if !pop_n(s, 1) {
                    break;
                }
            }
            Opcode::Command => {
                if !pop_n(s, x.args[1] as usize) {
                    break;
                }
            }
            Opcode::Send => {
                if !pop_n(s, x.args[2] as usize) {
                    break;
                }
            }
            Opcode::Refresh | Opcode::DropLocal => {}
            Opcode::Return | Opcode::CallFn => {
                stack = None;
            }
            Opcode::Map | Opcode::Filter => unreachable!("handled above"),
        }
        i += 1;
    }

    (!ambiguous)
        .then_some(best)
        .flatten()
        .map(|(_, r, p)| (r, p))
}

fn match_routes<'a>(
    plan: &'a Plan,
    spine: &[Leaf<'a>],
    target_pc: usize,
    best: &mut Option<(usize, &'a str, &'a str)>,
    ambiguous: &mut bool,
) {
    for route in &plan.routes {
        let Some(param) = match_pattern(plan.str(route.pattern), spine, target_pc) else {
            continue;
        };
        let name = plan.str(route.name);
        match *best {
            None => {
                *best = Some((spine.len(), name, param));
                *ambiguous = false;
            }
            Some((len, _, _)) if spine.len() > len => {
                *best = Some((spine.len(), name, param));
                *ambiguous = false;
            }
            Some((len, prev_name, prev_param))
                if spine.len() == len && (prev_name, prev_param) != (name, param) =>
            {
                *ambiguous = true;
            }
            _ => {}
        }
    }
}

fn match_pattern<'a>(pattern: &'a str, spine: &[Leaf<'a>], target_pc: usize) -> Option<&'a str> {
    let mut idx = 0;
    let mut found = None;
    for (seg_i, seg) in pattern.split('/').enumerate() {
        if seg_i > 0 {
            if spine.get(idx) != Some(&Leaf::Str("/")) {
                return None;
            }
            idx += 1;
        }
        if let Some(param) = seg.strip_prefix(':') {
            let &Leaf::Encode(pc) = spine.get(idx)? else {
                return None;
            };
            idx += 1;
            if pc == target_pc {
                found = Some(param);
            }
        } else if !seg.is_empty() {
            if spine.get(idx) != Some(&Leaf::Str(seg)) {
                return None;
            }
            idx += 1;
        }
    }
    (idx == spine.len()).then_some(found).flatten()
}

#[cfg(test)]
#[path = "path_param_tests.rs"]
mod tests;
