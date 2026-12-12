//! Forward abstract value-flow over plan expression bytecode.
//!
//! Used by `uses` predicates (`str_can_be`, `control_size_can_be_set`) to tell
//! whether any reachable non-trapping result of a compiled expression can match
//! a target value, even when the compiler kept the expression in bytecode so a
//! potentially trapping subexpression (such as `range(n)`) still evaluates at
//! runtime.
//!
//! Every valid expression body is a forward-only DAG. Any backward jump,
//! malformed instruction, stack/local shape mismatch, derive cycle, or bound
//! overflow bails out conservatively to `true` (may match).

use exact_plan::{Opcode, Plan, Stdlib};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

const MAX_INSTRUCTIONS: usize = 8192;
const MAX_STACK: usize = 256;
const MAX_LOCALS: usize = 256;
const MAX_DERIVE_DEPTH: usize = crate::vm::MAX_CALL_DEPTH as usize;
const MAX_DERIVE_VISITS: usize = 256;
const MAX_CONCAT_BYTES: usize = 64;

/// Whether a `-exact-control-size` string clears rather than sets a control size,
/// matching `StyleValue::text_unsets` for `StyleId::ControlSize` without reading
/// process-global host metric columns.
fn is_control_size_clear(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.is_empty() || trimmed.eq_ignore_ascii_case("unset")
}

/// Whether a `-exact-control-size` expression can evaluate to a result that
/// sets a control size (anything other than `none` or a clearing string such as
/// `"unset"` or `""`).
pub(super) fn control_size_can_be_set(plan: &Plan, code: &[u8]) -> bool {
    code_can_match(plan, code, false, &|v| !is_control_size_clear(v))
}

/// Whether a string expression can evaluate to a value `used` accepts:
/// follows branches, locals, options, concatenations, and derives, returning
/// `true` for `none`, any non-literal producer, backward jump, or malformed
/// bytecode.
pub(crate) fn str_can_be(plan: &Plan, code: &[u8], used: impl Fn(&str) -> bool) -> bool {
    code_can_match(plan, code, true, &used)
}

fn code_can_match(
    plan: &Plan,
    code: &[u8],
    none_matches: bool,
    used: &dyn Fn(&str) -> bool,
) -> bool {
    let body = plan.read_code(code).0;
    match body {
        [op, a, b, c, d, ret] if *op == Opcode::Str as u8 && *ret == Opcode::Return as u8 => {
            let id = u32::from_le_bytes([*a, *b, *c, *d]);
            return plan.strings.get(id as usize).is_none_or(used);
        }
        [op, ret] if *op == Opcode::None as u8 && *ret == Opcode::Return as u8 => {
            return none_matches;
        }
        _ => {}
    }
    let mut ctx = Analyzer {
        plan,
        used,
        cache: BTreeMap::new(),
        visiting: BTreeSet::new(),
        depth: 0,
        visits: 0,
    };
    match ctx.eval_body(body) {
        None => false,
        Some(AbsVal::None | AbsVal::SafeStrOrNone) => none_matches,
        Some(AbsVal::Str(s)) => used(&s),
        Some(AbsVal::SafeStr) => false,
        Some(_) => true,
    }
}

#[derive(Clone, PartialEq, Eq)]
enum AbsVal<'a> {
    /// Guaranteed `Value::Option(None)`.
    None,
    /// Exact boolean constant.
    Bool(bool),
    /// Exact string constant.
    Str(Cow<'a, str>),
    /// Non-matching string (never `None`, never satisfies `used`).
    SafeStr,
    /// Either `None` or a non-matching string.
    SafeStrOrNone,
    /// `Some(s)` for an exact string constant `s`.
    SomeStr(Cow<'a, str>),
    /// `Some(s)` where `s` is a non-matching string.
    SomeSafeStr,
    /// Guaranteed `Some(_)` with unknown payload.
    SomeAny,
    /// Either `None` or `Some(s)` where `s` is a non-matching string.
    OptSafeStr,
    /// Any value (top).
    Any,
}

impl<'a> AbsVal<'a> {
    fn is_safe_str(&self, used: &dyn Fn(&str) -> bool) -> bool {
        match self {
            AbsVal::Str(s) => !used(s),
            AbsVal::SafeStr => true,
            _ => false,
        }
    }

    fn is_safe_str_or_none(&self, used: &dyn Fn(&str) -> bool) -> bool {
        match self {
            AbsVal::None | AbsVal::SafeStr | AbsVal::SafeStrOrNone => true,
            AbsVal::Str(s) => !used(s),
            _ => false,
        }
    }

    fn is_some_safe_str(&self, used: &dyn Fn(&str) -> bool) -> bool {
        match self {
            AbsVal::SomeStr(s) => !used(s),
            AbsVal::SomeSafeStr => true,
            _ => false,
        }
    }

    fn is_some(&self) -> bool {
        matches!(
            self,
            AbsVal::SomeStr(_) | AbsVal::SomeSafeStr | AbsVal::SomeAny
        )
    }

    fn is_opt_safe_str(&self, used: &dyn Fn(&str) -> bool) -> bool {
        matches!(self, AbsVal::None | AbsVal::OptSafeStr) || self.is_some_safe_str(used)
    }

    fn join(self, other: Self, used: &dyn Fn(&str) -> bool) -> Self {
        if self == other {
            return self;
        }
        if self.is_safe_str(used) && other.is_safe_str(used) {
            return AbsVal::SafeStr;
        }
        if self.is_safe_str_or_none(used) && other.is_safe_str_or_none(used) {
            return AbsVal::SafeStrOrNone;
        }
        if self.is_some_safe_str(used) && other.is_some_safe_str(used) {
            return AbsVal::SomeSafeStr;
        }
        if self.is_some() && other.is_some() {
            return AbsVal::SomeAny;
        }
        if self.is_opt_safe_str(used) && other.is_opt_safe_str(used) {
            return AbsVal::OptSafeStr;
        }
        AbsVal::Any
    }
}

#[derive(Clone, Default)]
struct State<'a> {
    stack: Vec<AbsVal<'a>>,
    locals: Vec<AbsVal<'a>>,
}

struct Analyzer<'a, 'u> {
    plan: &'a Plan,
    used: &'u dyn Fn(&str) -> bool,
    cache: BTreeMap<usize, Option<AbsVal<'a>>>,
    visiting: BTreeSet<usize>,
    depth: usize,
    visits: usize,
}

impl<'a> Analyzer<'a, '_> {
    /// Returns `None` if every reachable path traps before `Return`, or
    /// `Some(v)` summarizing all reachable returned values.
    fn eval_body(&mut self, body: &'a [u8]) -> Option<AbsVal<'a>> {
        self.eval_body_with_locals(body, Vec::new())
    }

    fn eval_body_with_locals(
        &mut self,
        body: &'a [u8],
        locals: Vec<AbsVal<'a>>,
    ) -> Option<AbsVal<'a>> {
        let mut instructions = Vec::new();
        for item in crate::vm::instructions(body) {
            let Ok(inst) = item else {
                return Some(AbsVal::Any);
            };
            if instructions.len() >= MAX_INSTRUCTIONS {
                return Some(AbsVal::Any);
            }
            instructions.push(inst);
        }
        if instructions.is_empty() {
            return Some(AbsVal::Any);
        }

        let mut states: Vec<Option<State<'a>>> = vec![None; instructions.len()];
        states[0] = Some(State {
            stack: Vec::new(),
            locals,
        });
        let mut returned: Option<AbsVal<'a>> = None;

        for idx in 0..instructions.len() {
            let Some(mut st) = states[idx].take() else {
                continue;
            };
            let ins = instructions[idx];
            let a0 = ins.args[0];

            match ins.op {
                Opcode::Jump => {
                    let Some(target) = forward_target(&instructions, ins.pc, a0) else {
                        return Some(AbsVal::Any);
                    };
                    if merge_state(&mut states[target], st, self.used).is_err() {
                        return Some(AbsVal::Any);
                    }
                    continue;
                }
                Opcode::JumpIfFalse => {
                    let Some(target) = forward_target(&instructions, ins.pc, a0) else {
                        return Some(AbsVal::Any);
                    };
                    let Some(cond) = st.stack.pop() else {
                        return Some(AbsVal::Any);
                    };
                    let ok = match cond {
                        AbsVal::Bool(true) => merge_next(&mut states, idx, st, self.used),
                        AbsVal::Bool(false) => {
                            merge_state(&mut states[target], st, self.used).is_ok()
                        }
                        AbsVal::Any => {
                            merge_state(&mut states[target], st.clone(), self.used).is_ok()
                                && merge_next(&mut states, idx, st, self.used)
                        }
                        // Non-boolean traps with TypeMismatch.
                        _ => true,
                    };
                    if !ok {
                        return Some(AbsVal::Any);
                    }
                    continue;
                }
                Opcode::JumpIfNone => {
                    let Some(target) = forward_target(&instructions, ins.pc, a0) else {
                        return Some(AbsVal::Any);
                    };
                    let Some(top) = st.stack.last().cloned() else {
                        return Some(AbsVal::Any);
                    };
                    match top {
                        AbsVal::None | AbsVal::SafeStrOrNone => {
                            *st.stack.last_mut().unwrap() = AbsVal::None;
                            if merge_state(&mut states[target], st, self.used).is_err() {
                                return Some(AbsVal::Any);
                            }
                        }
                        AbsVal::SomeStr(_) | AbsVal::SomeSafeStr | AbsVal::SomeAny => {
                            if !merge_next(&mut states, idx, st, self.used) {
                                return Some(AbsVal::Any);
                            }
                        }
                        AbsVal::OptSafeStr => {
                            let mut none_st = st.clone();
                            *none_st.stack.last_mut().unwrap() = AbsVal::None;
                            *st.stack.last_mut().unwrap() = AbsVal::SomeSafeStr;
                            if merge_state(&mut states[target], none_st, self.used).is_err()
                                || !merge_next(&mut states, idx, st, self.used)
                            {
                                return Some(AbsVal::Any);
                            }
                        }
                        AbsVal::Any => {
                            let mut none_st = st.clone();
                            *none_st.stack.last_mut().unwrap() = AbsVal::None;
                            *st.stack.last_mut().unwrap() = AbsVal::SomeAny;
                            if merge_state(&mut states[target], none_st, self.used).is_err()
                                || !merge_next(&mut states, idx, st, self.used)
                            {
                                return Some(AbsVal::Any);
                            }
                        }
                        // Non-option traps with TypeMismatch.
                        AbsVal::Bool(_) | AbsVal::Str(_) | AbsVal::SafeStr => {}
                    }
                    continue;
                }
                Opcode::Map | Opcode::Filter => {
                    let Some(end) = forward_target(&instructions, ins.pc, a0) else {
                        return Some(AbsVal::Any);
                    };
                    if st.stack.pop().is_none() || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                    if merge_state(&mut states[end], st, self.used).is_err() {
                        return Some(AbsVal::Any);
                    }
                    continue;
                }
                Opcode::Return => {
                    let value = st.stack.pop().unwrap_or(AbsVal::Any);
                    returned = Some(match returned {
                        Some(prev) => prev.join(value, self.used),
                        None => value,
                    });
                    continue;
                }
                Opcode::CallFn => {
                    let fn_idx = a0 as usize;
                    let base = ins.args[1] as usize;
                    let value = if fn_idx >= self.plan.fn_count()
                        || self.depth >= MAX_DERIVE_DEPTH
                        || self.visits >= MAX_DERIVE_VISITS
                    {
                        Some(AbsVal::Any)
                    } else {
                        let row = self.plan.fn_row(exact_plan::FnsId(fn_idx as u32));
                        let arity = row.arity as usize;
                        match base
                            .checked_add(arity)
                            .filter(|&end| end <= st.locals.len())
                        {
                            Some(end) => {
                                let args = st.locals[base..end].to_vec();
                                self.depth += 1;
                                self.visits += 1;
                                let out =
                                    self.eval_body_with_locals(self.plan.shared(row.body), args);
                                self.depth -= 1;
                                out
                            }
                            None => return Some(AbsVal::Any),
                        }
                    };
                    let Some(value) = value else {
                        continue;
                    };
                    if !push_val(&mut st.stack, value) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::LoadDerive => {
                    let Some(value) = self.eval_derive(a0 as usize) else {
                        continue;
                    };
                    if !push_val(&mut st.stack, value) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Bool => {
                    if !push_val(&mut st.stack, AbsVal::Bool(a0 != 0)) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::None => {
                    if !push_val(&mut st.stack, AbsVal::None) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Str => {
                    let Some(text) = self.plan.strings.get(a0 as usize) else {
                        return Some(AbsVal::Any);
                    };
                    if !push_val(&mut st.stack, AbsVal::Str(Cow::Borrowed(text))) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Number
                | Opcode::Unit
                | Opcode::LoadSlot
                | Opcode::LoadResource
                | Opcode::LoadParam
                | Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::LoadBound
                | Opcode::PendingResource
                | Opcode::PendingMutation
                | Opcode::FailedResource
                | Opcode::FailedMutation
                | Opcode::CurrentResource
                | Opcode::FailureResource
                | Opcode::FailureMutation => {
                    if !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Some => {
                    let Some(v) = st.stack.pop() else {
                        return Some(AbsVal::Any);
                    };
                    let wrapped = match v {
                        AbsVal::Str(s) => AbsVal::SomeStr(s),
                        AbsVal::SafeStr => AbsVal::SomeSafeStr,
                        _ => AbsVal::SomeAny,
                    };
                    if !push_val(&mut st.stack, wrapped) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Unwrap => {
                    let Some(v) = st.stack.pop() else {
                        return Some(AbsVal::Any);
                    };
                    let unwrapped = match v {
                        AbsVal::SomeStr(s) => AbsVal::Str(s),
                        AbsVal::SomeSafeStr | AbsVal::OptSafeStr => AbsVal::SafeStr,
                        AbsVal::SomeAny | AbsVal::Any => AbsVal::Any,
                        // `None` traps with UnwrapNone; non-options trap with TypeMismatch.
                        AbsVal::None
                        | AbsVal::Bool(_)
                        | AbsVal::Str(_)
                        | AbsVal::SafeStr
                        | AbsVal::SafeStrOrNone => continue,
                    };
                    if !push_val(&mut st.stack, unwrapped) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Not => {
                    let Some(v) = st.stack.pop() else {
                        return Some(AbsVal::Any);
                    };
                    let inverted = match v {
                        AbsVal::Bool(b) => AbsVal::Bool(!b),
                        AbsVal::Any => AbsVal::Any,
                        _ => continue,
                    };
                    if !push_val(&mut st.stack, inverted) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Neg | Opcode::Field => {
                    if st.stack.pop().is_none() || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Concat => {
                    let (Some(b), Some(a)) = (st.stack.pop(), st.stack.pop()) else {
                        return Some(AbsVal::Any);
                    };
                    let joined = match (a, b) {
                        (AbsVal::Str(x), AbsVal::Str(y))
                            if x.len().saturating_add(y.len()) <= MAX_CONCAT_BYTES =>
                        {
                            let mut out = String::with_capacity(x.len() + y.len());
                            out.push_str(&x);
                            out.push_str(&y);
                            AbsVal::Str(Cow::Owned(out))
                        }
                        _ => AbsVal::Any,
                    };
                    if !push_val(&mut st.stack, joined) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Eq | Opcode::Ne => {
                    let (Some(b), Some(a)) = (st.stack.pop(), st.stack.pop()) else {
                        return Some(AbsVal::Any);
                    };
                    let eq = ins.op == Opcode::Eq;
                    let result = match (a, b) {
                        (AbsVal::Bool(x), AbsVal::Bool(y)) => AbsVal::Bool((x == y) == eq),
                        (AbsVal::Str(x), AbsVal::Str(y)) => AbsVal::Bool((x == y) == eq),
                        (AbsVal::None, AbsVal::None) => AbsVal::Bool(eq),
                        (AbsVal::None, other) | (other, AbsVal::None) if other.is_some() => {
                            AbsVal::Bool(!eq)
                        }
                        _ => AbsVal::Any,
                    };
                    if !push_val(&mut st.stack, result) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Rem
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge => {
                    if !pop_n(&mut st.stack, 2) || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::List => {
                    if !pop_n(&mut st.stack, a0 as usize) || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Record => {
                    let Some(ty) = self.plan.types.get(a0 as usize) else {
                        return Some(AbsVal::Any);
                    };
                    if !pop_n(&mut st.stack, ty.fields.len as usize)
                        || !push_val(&mut st.stack, AbsVal::Any)
                    {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::NativeProps => {
                    let Some(count) = (a0 as usize).checked_mul(2) else {
                        return Some(AbsVal::Any);
                    };
                    if !pop_n(&mut st.stack, count) || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Call => {
                    let Some(f) = u8::try_from(a0).ok().and_then(Stdlib::from_wire) else {
                        return Some(AbsVal::Any);
                    };
                    if !pop_n(&mut st.stack, f.arity()) || !push_val(&mut st.stack, AbsVal::Any) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Pop | Opcode::StoreSlot => {
                    if st.stack.pop().is_none() {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Command => {
                    if !pop_n(&mut st.stack, ins.args[1] as usize) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Send => {
                    if !pop_n(&mut st.stack, ins.args[2] as usize) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::Refresh => {}
                Opcode::BindLocal => {
                    let Some(v) = st.stack.pop() else {
                        return Some(AbsVal::Any);
                    };
                    if st.locals.len() >= MAX_LOCALS {
                        return Some(AbsVal::Any);
                    }
                    st.locals.push(v);
                }
                Opcode::LoadLocal => {
                    let Some(v) = st.locals.get(a0 as usize).cloned() else {
                        return Some(AbsVal::Any);
                    };
                    if !push_val(&mut st.stack, v) {
                        return Some(AbsVal::Any);
                    }
                }
                Opcode::DropLocal => {
                    if st.locals.pop().is_none() {
                        return Some(AbsVal::Any);
                    }
                }
            }

            if !merge_next(&mut states, idx, st, self.used) {
                return Some(AbsVal::Any);
            }
        }

        returned
    }

    fn eval_derive(&mut self, index: usize) -> Option<AbsVal<'a>> {
        if let Some(cached) = self.cache.get(&index) {
            return cached.clone();
        }
        let Some(row) = self.plan.derives.get(index) else {
            return Some(AbsVal::Any);
        };
        if self.depth >= MAX_DERIVE_DEPTH
            || self.visits >= MAX_DERIVE_VISITS
            || !self.visiting.insert(index)
        {
            return Some(AbsVal::Any);
        }
        self.depth += 1;
        self.visits += 1;
        let result = self.eval_body(self.plan.code(row.body));
        self.depth -= 1;
        self.visiting.remove(&index);
        self.cache.insert(index, result.clone());
        result
    }
}

fn forward_target(
    instructions: &[crate::vm::Instruction],
    pc: usize,
    raw_target: u64,
) -> Option<usize> {
    let target = usize::try_from(raw_target).ok()?;
    if target <= pc {
        return None;
    }
    instructions.binary_search_by_key(&target, |i| i.pc).ok()
}

fn push_val<'a>(stack: &mut Vec<AbsVal<'a>>, value: AbsVal<'a>) -> bool {
    if stack.len() >= MAX_STACK {
        return false;
    }
    stack.push(value);
    true
}

fn pop_n<T>(stack: &mut Vec<T>, count: usize) -> bool {
    if stack.len() < count {
        return false;
    }
    stack.truncate(stack.len() - count);
    true
}

fn merge_next<'a>(
    states: &mut [Option<State<'a>>],
    idx: usize,
    next: State<'a>,
    used: &dyn Fn(&str) -> bool,
) -> bool {
    let Some(slot) = states.get_mut(idx + 1) else {
        return false;
    };
    merge_state(slot, next, used).is_ok()
}

fn merge_state<'a>(
    slot: &mut Option<State<'a>>,
    incoming: State<'a>,
    used: &dyn Fn(&str) -> bool,
) -> Result<(), ()> {
    match slot {
        None => {
            *slot = Some(incoming);
            Ok(())
        }
        Some(existing) => {
            if existing.stack.len() != incoming.stack.len()
                || existing.locals.len() != incoming.locals.len()
            {
                return Err(());
            }
            for (dst, src) in existing.stack.iter_mut().zip(incoming.stack) {
                let prev = std::mem::replace(dst, AbsVal::Any);
                *dst = prev.join(src, used);
            }
            for (dst, src) in existing.locals.iter_mut().zip(incoming.locals) {
                let prev = std::mem::replace(dst, AbsVal::Any);
                *dst = prev.join(src, used);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{control_size_can_be_set, str_can_be};
    use crate::uses::{
        color_input_uses_control_size, field_uses_control_size, file_input_uses_control_size,
    };
    use exact_plan::asm::Asm;
    use exact_plan::builder::PlanBuilder;
    use exact_plan::Opcode;

    fn compile(src: &str) -> exact_plan::Plan {
        contract::compile(src).unwrap_or_else(|e| panic!("{src}: {e:?}"))
    }

    #[test]
    fn trapping_clear_only_control_size_bindings_stay_unflagged() {
        // Direct trapping clears on select, color, and file (both individually and shared
        // in one component where lowering hoists the repeated expression into a derive).
        let shared = compile(
            "\
component A
  state n = 1
  view
    column
      select -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
        option \"One\"
      input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
      input type=\"file\" id=\"f\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")
",
        );
        assert!(!field_uses_control_size(&shared));
        assert!(!color_input_uses_control_size(&shared));
        assert!(!file_input_uses_control_size(&shared));

        for src in [
            "component A\n  state n = 1\n  view\n    select -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")\n      option \"One\"\n",
            "component A\n  state n = 1\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"\")\n",
            "component A\n  state n = 1\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=(range(n).length > 0 ? \"unset\" : \"unset\")\n",
            // Conditional class with `none` arm and trapping condition.
            "style Clear\n  -exact-control-size = \"unset\"\ncomponent A\n  state n = 1\n  view\n    input type=\"file\" id=\"f\" class=(range(n).length > 0 ? Clear : none)\n",
            // Trapping clear via authored derive, component prop `let`, `match`, `fn`, concat, dead branch, and `map`.
            "component A\n  state n = 1\n  derive c = range(n).length > 0 ? \"unset\" : \"\"\n  view\n    select -exact-control-size=c\n      option \"One\"\n",
            "component A\n  state n = 1\n  view\n    C(sz=\"unset\", n=n)\ncomponent C\n  props\n    sz: string\n    n: number\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? sz : sz)\n",
            "component A\n  state n = 1\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(match range(n).length { case 0 => \"unset\", else => \"\" })\n",
            "component A\n  state n = 1\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=(match (range(n).length > 0 ? some(\"unset\") : none) { case some(x) => x, case none => \"unset\" })\n",
            "fn clear(s: string, n: number): string = range(n).length > 0 ? s : \"unset\"\ncomponent A\n  state n = 1\n  view\n    select -exact-control-size=clear(\"unset\", n)\n      option \"One\"\n",
            "component A\n  state n = 1\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? (\"un\" + \"set\") : \"unset\")\n",
            "component A\n  state n = 1\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=(false ? \"small\" : (range(n).length > 0 ? \"unset\" : \"unset\"))\n",
            "component A\n  state n = 1\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).map((x) => x).length > 0 ? \"unset\" : \"unset\")\n",
        ] {
            let plan = compile(src);
            assert!(!field_uses_control_size(&plan), "field: {src}");
            assert!(!color_input_uses_control_size(&plan), "color: {src}");
            assert!(!file_input_uses_control_size(&plan), "file: {src}");
        }
    }

    #[test]
    fn trapping_expression_that_may_set_a_size_still_flags() {
        let select_set = compile(
            "component A\n  state n = 1\n  view\n    select -exact-control-size=(range(n).length > 0 ? \"small\" : \"unset\")\n      option \"One\"\n",
        );
        assert!(field_uses_control_size(&select_set));

        let color_set = compile(
            "component A\n  state n = 1\n  view\n    input type=\"color\" value=\"#000000\" -exact-control-size=(range(n).length > 0 ? \"small\" : \"unset\")\n",
        );
        assert!(field_uses_control_size(&color_set));
        assert!(color_input_uses_control_size(&color_set));

        let file_set = compile(
            "component A\n  state n = 1\n  view\n    input type=\"file\" id=\"f\" -exact-control-size=(match (range(n).length > 0 ? some(\"large\") : none) { case some(x) => x, case none => \"unset\" })\n",
        );
        assert!(field_uses_control_size(&file_set));
        assert!(file_input_uses_control_size(&file_set));

        let dynamic_state = compile(
            "component A\n  state n = 1\n  state sz = \"unset\"\n  view\n    select -exact-control-size=(range(n).length > 0 ? sz : \"unset\")\n      option \"One\"\n",
        );
        assert!(field_uses_control_size(&dynamic_state));
    }

    #[test]
    fn conditional_jump_to_return_and_backward_jump_stay_conservative() {
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let small = b.str("small");
        let unset = b.str("unset");
        let slot_ty = b.primitive(exact_plan::TypeKind::Bool);
        let mut init = Asm::new();
        init.bool(false);
        let init = b.code(init);
        let flag = b.slot("flag", slot_ty, init);

        // Conditional jump directly to Return carrying an earlier `"small"` on stack.
        let mut jump_to_ret = Asm::new();
        let ret = jump_to_ret.label();
        jump_to_ret
            .str(small)
            .load_slot(flag)
            .jump_if_false(ret)
            .simple(Opcode::Pop)
            .str(unset)
            .place(ret);
        let jump_to_ret_code = b.code(jump_to_ret);

        // Self-looping backward jump must bail conservatively to `true`.
        let mut back_jump = Asm::new();
        let top = back_jump.label();
        back_jump.place(top).jump(top);
        let back_jump_code = b.code(back_jump);

        // Self-referential derive cycle must bail conservatively to `true`.
        let str_ty = b.primitive(exact_plan::TypeKind::String);
        let mut cyc = Asm::new();
        cyc.load_derive(exact_plan::DerivesId(0));
        let cyc_code = b.code(cyc);
        let cyc_derive = b.derive("cycle", str_ty, cyc_code);
        let mut read_cyc = Asm::new();
        read_cyc.load_derive(cyc_derive);
        let read_cyc_code = b.code(read_cyc);

        b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let plan = b.finish().unwrap();

        assert!(control_size_can_be_set(&plan, plan.code(jump_to_ret_code)));
        assert!(str_can_be(&plan, plan.code(jump_to_ret_code), |s| s == "small"));
        assert!(control_size_can_be_set(&plan, plan.code(back_jump_code)));
        assert!(str_can_be(&plan, plan.code(back_jump_code), |_| false));
        assert!(control_size_can_be_set(&plan, plan.code(read_cyc_code)));
        assert!(str_can_be(&plan, plan.code(read_cyc_code), |_| false));
    }
}
