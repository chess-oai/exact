//! Fast scalar/string expression evaluator and pre-compiled per-binding
//! bytecode (`FastProg`) over compact 16-byte instructions (`FastOp`).
//!
//! Pure value evaluations (`eval_value_reusing`, where no writes or effects are
//! permitted) run this tight jump-table loop with unboxed number/bool slots,
//! an inline byte buffer for template-string assembly, and reusable value
//! scratch tracked by bitmasks. Any unsupported opcode, deep stack, non-scalar
//! operation, or potential trap returns `None` so the caller falls back to the
//! full interpreter with identical semantics and exact trap program counters.

use super::{Constants, Env, Scratch, MAX_STRING};
use crate::stdlib;
use exact_plan::{Opcode, Stdlib, Value};

/// Format a finite number with at most one decimal digit directly into `out`,
/// matching ECMA-262. Returns `Some(written_len)` on hit.
#[inline(always)]
fn write_number_fast(n: f64, out: &mut [u8]) -> Option<usize> {
    if !n.is_finite() {
        return None;
    }
    let scaled = (n * 10.0).round();
    if scaled.abs() >= 1e10 || (scaled / 10.0) != n {
        return None;
    }
    let mut buf = [0u8; 24];
    let mut at = buf.len();
    let v = scaled as i64;
    let neg = v < 0;
    let abs = v.unsigned_abs();
    let mut int = abs / 10;
    let frac = (abs % 10) as u8;
    if frac != 0 {
        at -= 1;
        buf[at] = b'0' + frac;
        at -= 1;
        buf[at] = b'.';
    }
    loop {
        at -= 1;
        buf[at] = b'0' + (int % 10) as u8;
        int /= 10;
        if int == 0 {
            break;
        }
    }
    if neg {
        at -= 1;
        buf[at] = b'-';
    }
    let len = buf.len() - at;
    if len > out.len() {
        return None;
    }
    out[..len].copy_from_slice(&buf[at..]);
    Some(len)
}

/// Stack-buffer formatting for finite numbers with at most one decimal digit.
#[inline]
pub(super) fn format_number_fast(n: f64) -> Value {
    let mut buf = [0u8; 24];
    if let Some(len) = write_number_fast(n, &mut buf) {
        if let Ok(s) = std::str::from_utf8(&buf[..len]) {
            return Value::str(s);
        }
    }
    stdlib::assembled(|s| stdlib::push_number(n, s))
}

const TAG_NUM: u8 = 0;
const TAG_BOOL: u8 = 1;
const TAG_VAL: u8 = 2;
const TAG_SBUF: u8 = 3;

const STACK_CAP: usize = 32;
const LOCALS_CAP: usize = 32;
const SBUF_CAP: usize = exact_plan::InlineStr::CAP;
const FN_DEPTH_CAP: usize = exact_plan::MAX_FN_DEPTH as usize;

#[derive(Clone, Copy)]
struct FastFrame {
    idx: usize,
    end_idx: usize,
    base: usize,
    end_byte: usize,
    local_base: usize,
    sp_base: usize,
    lp: usize,
    cur_fn: u32,
}

impl FastFrame {
    const EMPTY: Self = Self {
        idx: 0,
        end_idx: 0,
        base: 0,
        end_byte: 0,
        local_base: 0,
        sp_base: 0,
        lp: 0,
        cur_fn: u32::MAX,
    };
}

/// Reusable slot scratch for `fast::eval`, avoiding per-call stack zero-init
/// (~446 bytes) and drop loops over value slots on hot scalar evals.
pub(super) struct FastScratch {
    st_val: [Option<Value>; STACK_CAP],
    lc_val: [Option<Value>; LOCALS_CAP],
    st_tag: [u8; STACK_CAP],
    st_num: [f64; STACK_CAP],
    lc_tag: [u8; LOCALS_CAP],
    lc_num: [f64; LOCALS_CAP],
    frames: [FastFrame; FN_DEPTH_CAP],
    sbuf: [u8; SBUF_CAP],
}

impl Default for FastScratch {
    fn default() -> Self {
        Self {
            st_val: [const { None }; STACK_CAP],
            lc_val: [const { None }; LOCALS_CAP],
            st_tag: [0u8; STACK_CAP],
            st_num: [0.0f64; STACK_CAP],
            lc_tag: [0u8; LOCALS_CAP],
            lc_num: [0.0f64; LOCALS_CAP],
            frames: [FastFrame::EMPTY; FN_DEPTH_CAP],
            sbuf: [0u8; SBUF_CAP],
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum FastTag {
    Unsupported = 0,
    Number,
    Bool,
    Str,
    None,
    Unit,
    LoadSlot,
    LoadDerive,
    LoadItem,
    LoadIndex,
    LoadBound,
    LoadLocal,
    BindLocal,
    DropLocal,
    Pop,
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Neg,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    Not,
    Concat,
    Jump,
    JumpIfFalse,
    Return,
    CallFn,
    Floor,
    Ceil,
    Round,
    Max,
    Min,
    ToString,
    // Fused peephole instructions (used by `FastProg`)
    AddNum,
    SubNum,
    MulNum,
    DivNum,
    RemNum,
    LeNum,
    LtNum,
    GeNum,
    GtNum,
    AddLocal,
    SubLocal,
    MulLocal,
    DivLocal,
    RemLocal,
    ConcatNum,
    ConcatStr,
}

/// Compact 16-byte pre-decoded instruction stored in `Constants` and `FastProg`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub(super) struct FastOp {
    pub(super) tag: FastTag,
    pub(super) _pad: u8,
    pub(super) arg1: u16,
    pub(super) arg: u32,
    pub(super) num: f64,
}

impl FastOp {
    pub(super) fn from_instruction(ins: &super::Instruction, plan: &exact_plan::Plan) -> Self {
        let tag = match ins.op {
            Opcode::Number => FastTag::Number,
            Opcode::Bool => FastTag::Bool,
            Opcode::Str => FastTag::Str,
            Opcode::None => FastTag::None,
            Opcode::Unit => FastTag::Unit,
            Opcode::LoadSlot => {
                if plan
                    .slots
                    .get(ins.args[0] as usize)
                    .is_some_and(|row| row.owner.is_none())
                {
                    FastTag::LoadSlot
                } else {
                    FastTag::Unsupported
                }
            }
            Opcode::LoadDerive => {
                if plan.unsettled_body(ins.args[0] as u32).is_none() {
                    FastTag::LoadDerive
                } else {
                    FastTag::Unsupported
                }
            }
            Opcode::LoadItem => FastTag::LoadItem,
            Opcode::LoadIndex => FastTag::LoadIndex,
            Opcode::LoadBound => FastTag::LoadBound,
            Opcode::LoadLocal => FastTag::LoadLocal,
            Opcode::BindLocal => FastTag::BindLocal,
            Opcode::DropLocal => FastTag::DropLocal,
            Opcode::Pop => FastTag::Pop,
            Opcode::Add => FastTag::Add,
            Opcode::Sub => FastTag::Sub,
            Opcode::Mul => FastTag::Mul,
            Opcode::Div => FastTag::Div,
            Opcode::Rem => FastTag::Rem,
            Opcode::Neg => FastTag::Neg,
            Opcode::Lt => FastTag::Lt,
            Opcode::Le => FastTag::Le,
            Opcode::Gt => FastTag::Gt,
            Opcode::Ge => FastTag::Ge,
            Opcode::Eq => FastTag::Eq,
            Opcode::Ne => FastTag::Ne,
            Opcode::Not => FastTag::Not,
            Opcode::Concat => FastTag::Concat,
            Opcode::Jump => FastTag::Jump,
            Opcode::JumpIfFalse => FastTag::JumpIfFalse,
            Opcode::Return => FastTag::Return,
            Opcode::CallFn => FastTag::CallFn,
            Opcode::Call => match Stdlib::from_wire(ins.args[0] as u8) {
                Some(Stdlib::Floor) => FastTag::Floor,
                Some(Stdlib::Ceil) => FastTag::Ceil,
                Some(Stdlib::Round) => FastTag::Round,
                Some(Stdlib::Max) => FastTag::Max,
                Some(Stdlib::Min) => FastTag::Min,
                Some(Stdlib::ToString) => FastTag::ToString,
                _ => FastTag::Unsupported,
            },
            _ => FastTag::Unsupported,
        };
        Self {
            tag,
            _pad: 0,
            arg1: if ins.op == Opcode::CallFn {
                ins.args[1] as u16
            } else {
                0
            },
            arg: ins.args[0] as u32,
            num: ins.number,
        }
    }
}

/// The most `FastOp`s a plan's compiled programs hold together (256 KiB at
/// 16 bytes each).
pub(crate) const MAX_FAST_OPS: usize = 16_384;

#[derive(Clone, Copy, Debug)]
pub(super) struct FastFnSpan {
    pub(super) start: u32,
    pub(super) end: u32,
    pub(super) arity: u16,
}

/// Pre-compiled, peephole-fused fast bytecode for a single binding expression,
/// with jump targets resolved to direct instruction indices.
#[derive(Debug)]
pub(crate) struct FastProg {
    ops: Box<[FastOp]>,
    fns: Box<[FastFnSpan]>,
    root_end: usize,
}

impl FastProg {
    pub(super) fn from_parts(ops: Vec<FastOp>, fns: Vec<FastFnSpan>, root_end: usize) -> Self {
        Self {
            ops: ops.into_boxed_slice(),
            fns: fns.into_boxed_slice(),
            root_end,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.ops.len()
    }

    #[inline]
    pub(crate) fn eval(&self, env: &Env<'_>, scratch: &mut Scratch) -> Option<Value> {
        if scratch.machine.pos != 0 {
            return None;
        }
        run_ops(
            &self.ops,
            0,
            self.root_end,
            None,
            Some(&self.fns),
            0,
            0,
            env,
            &mut scratch.fast,
        )
    }
}

#[inline(always)]
fn clear_vals(vals: &mut [Option<Value>], mut mask: u32) {
    while mask != 0 {
        let i = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        vals[i] = None;
    }
}

/// Evaluate `code` via `Constants`'s compact instruction array when it fits
/// entirely in the fast scalar/string subset. Returns `None` to fall back to
/// the general interpreter.
#[inline]
pub(super) fn eval(code: &[u8], env: &Env<'_>, scratch: &mut FastScratch) -> Option<Value> {
    let (pool, base) = Constants::for_code(env, code)?;
    let end_byte = base + code.len();
    let at = pool.at();
    let ops = pool.fast();
    let idx = at.get(base)?.checked_sub(1)? as usize;
    let end_idx = at.get(end_byte)?.checked_sub(1)? as usize;
    if idx >= end_idx || end_idx > ops.len() {
        return None;
    }
    run_ops(
        ops,
        idx,
        end_idx,
        Some(at),
        None,
        base,
        end_byte,
        env,
        scratch,
    )
}

#[allow(clippy::too_many_arguments)]
#[inline(always)]
fn run_ops(
    ops: &[FastOp],
    mut idx: usize,
    mut end_idx: usize,
    jump_map: Option<&[u16]>,
    fn_spans: Option<&[FastFnSpan]>,
    mut base: usize,
    mut end_byte: usize,
    env: &Env<'_>,
    scratch: &mut FastScratch,
) -> Option<Value> {
    let st_tag = &mut scratch.st_tag;
    let st_num = &mut scratch.st_num;
    let mut sp: usize = 0;
    let mut sp_base: usize = 0;
    let mut st_mask: u32 = 0;

    let lc_tag = &mut scratch.lc_tag;
    let lc_num = &mut scratch.lc_num;
    let mut lp: usize = 0;
    let mut local_base: usize = 0;
    let mut lc_mask: u32 = 0;

    let frames = &mut scratch.frames;
    let mut fp: usize = 0;
    let mut cur_fn: u32 = u32::MAX;

    let sbuf = &mut scratch.sbuf;
    let mut slen: usize = 0;
    let mut sbuf_active = false;

    let st_val = &mut scratch.st_val;
    let lc_val = &mut scratch.lc_val;

    let result: Option<Value> = 'run: loop {
        if idx >= end_idx {
            break None;
        }
        let ins = ops[idx];
        idx += 1;
        match ins.tag {
            FastTag::Number => {
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_NUM;
                st_num[sp] = ins.num;
                sp += 1;
            }
            FastTag::AddNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] += ins.num;
            }
            FastTag::SubNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] -= ins.num;
            }
            FastTag::MulNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] *= ins.num;
            }
            FastTag::DivNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] /= ins.num;
            }
            FastTag::RemNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] %= ins.num;
            }
            FastTag::LeNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] <= ins.num { 1.0 } else { 0.0 };
            }
            FastTag::LtNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] < ins.num { 1.0 } else { 0.0 };
            }
            FastTag::GeNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] >= ins.num { 1.0 } else { 0.0 };
            }
            FastTag::GtNum => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] > ins.num { 1.0 } else { 0.0 };
            }
            FastTag::AddLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if sp <= sp_base || i >= lp || st_tag[sp - 1] != TAG_NUM || lc_tag[i] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] += lc_num[i];
            }
            FastTag::SubLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if sp <= sp_base || i >= lp || st_tag[sp - 1] != TAG_NUM || lc_tag[i] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] -= lc_num[i];
            }
            FastTag::MulLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if sp <= sp_base || i >= lp || st_tag[sp - 1] != TAG_NUM || lc_tag[i] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] *= lc_num[i];
            }
            FastTag::DivLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if sp <= sp_base || i >= lp || st_tag[sp - 1] != TAG_NUM || lc_tag[i] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] /= lc_num[i];
            }
            FastTag::RemLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if sp <= sp_base || i >= lp || st_tag[sp - 1] != TAG_NUM || lc_tag[i] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] %= lc_num[i];
            }
            FastTag::Add => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] += st_num[sp];
            }
            FastTag::Sub => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] -= st_num[sp];
            }
            FastTag::Mul => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] *= st_num[sp];
            }
            FastTag::Div => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] /= st_num[sp];
            }
            FastTag::Rem => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] %= st_num[sp];
            }
            FastTag::LoadLocal => {
                let i = local_base.saturating_add(ins.arg as usize);
                if i >= lp || sp >= STACK_CAP {
                    break None;
                }
                let tag = lc_tag[i];
                st_tag[sp] = tag;
                if tag == TAG_VAL {
                    st_val[sp] = lc_val[i].clone();
                    st_mask |= 1u32 << sp;
                } else {
                    st_num[sp] = lc_num[i];
                }
                sp += 1;
            }
            FastTag::BindLocal => {
                if sp <= sp_base || lp >= LOCALS_CAP {
                    break None;
                }
                sp -= 1;
                let tag = st_tag[sp];
                if tag == TAG_SBUF {
                    let Ok(s) = std::str::from_utf8(&sbuf[..slen]) else {
                        break None;
                    };
                    sbuf_active = false;
                    lc_tag[lp] = TAG_VAL;
                    lc_val[lp] = Some(Value::str(s));
                    lc_mask |= 1u32 << lp;
                } else if tag == TAG_VAL {
                    lc_tag[lp] = TAG_VAL;
                    lc_val[lp] = st_val[sp].take();
                    st_mask &= !(1u32 << sp);
                    lc_mask |= 1u32 << lp;
                } else {
                    lc_tag[lp] = tag;
                    lc_num[lp] = st_num[sp];
                }
                lp += 1;
            }
            FastTag::DropLocal => {
                let min_lp = if fp > 0 { frames[fp - 1].lp } else { 0 };
                if lp <= min_lp {
                    break None;
                }
                lp -= 1;
                if lc_tag[lp] == TAG_VAL {
                    lc_val[lp] = None;
                    lc_mask &= !(1u32 << lp);
                }
            }
            FastTag::LoadSlot => {
                let Some(v) = env.slots.get(ins.arg as usize) else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                match v {
                    Value::Number(n) => {
                        st_tag[sp] = TAG_NUM;
                        st_num[sp] = *n;
                    }
                    Value::Bool(b) => {
                        st_tag[sp] = TAG_BOOL;
                        st_num[sp] = if *b { 1.0 } else { 0.0 };
                    }
                    _ => {
                        st_tag[sp] = TAG_VAL;
                        st_val[sp] = Some(v.clone());
                        st_mask |= 1u32 << sp;
                    }
                }
                sp += 1;
            }
            FastTag::LoadDerive => {
                let Some(Some(v)) = env.derives.get(ins.arg as usize) else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                match v {
                    Value::Number(n) => {
                        st_tag[sp] = TAG_NUM;
                        st_num[sp] = *n;
                    }
                    Value::Bool(b) => {
                        st_tag[sp] = TAG_BOOL;
                        st_num[sp] = if *b { 1.0 } else { 0.0 };
                    }
                    _ => {
                        st_tag[sp] = TAG_VAL;
                        st_val[sp] = Some(v.clone());
                        st_mask |= 1u32 << sp;
                    }
                }
                sp += 1;
            }
            FastTag::LoadItem => {
                let depth = ins.arg as usize;
                let Some(frame) = env
                    .frames
                    .len()
                    .checked_sub(depth + 1)
                    .and_then(|k| env.frames.get(k))
                else {
                    break None;
                };
                let Some(v) = frame.item.as_ref() else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                match v {
                    Value::Number(n) => {
                        st_tag[sp] = TAG_NUM;
                        st_num[sp] = *n;
                    }
                    Value::Bool(b) => {
                        st_tag[sp] = TAG_BOOL;
                        st_num[sp] = if *b { 1.0 } else { 0.0 };
                    }
                    _ => {
                        st_tag[sp] = TAG_VAL;
                        st_val[sp] = Some(v.clone());
                        st_mask |= 1u32 << sp;
                    }
                }
                sp += 1;
            }
            FastTag::LoadIndex => {
                let depth = ins.arg as usize;
                let Some(frame) = env
                    .frames
                    .len()
                    .checked_sub(depth + 1)
                    .and_then(|k| env.frames.get(k))
                else {
                    break None;
                };
                let Some(index) = frame.index else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_NUM;
                st_num[sp] = index as f64;
                sp += 1;
            }
            FastTag::LoadBound => {
                let depth = ins.arg as usize;
                let Some(frame) = env
                    .frames
                    .len()
                    .checked_sub(depth + 1)
                    .and_then(|k| env.frames.get(k))
                else {
                    break None;
                };
                let Some(v) = frame.bound.as_ref() else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                match v {
                    Value::Number(n) => {
                        st_tag[sp] = TAG_NUM;
                        st_num[sp] = *n;
                    }
                    Value::Bool(b) => {
                        st_tag[sp] = TAG_BOOL;
                        st_num[sp] = if *b { 1.0 } else { 0.0 };
                    }
                    _ => {
                        st_tag[sp] = TAG_VAL;
                        st_val[sp] = Some(v.clone());
                        st_mask |= 1u32 << sp;
                    }
                }
                sp += 1;
            }
            FastTag::Str => {
                let Some(v) = env.strings.get(env.plan, ins.arg as usize) else {
                    break None;
                };
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_VAL;
                st_val[sp] = Some(v.clone());
                st_mask |= 1u32 << sp;
                sp += 1;
            }
            FastTag::Floor => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] = st_num[sp - 1].floor();
            }
            FastTag::Ceil => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] = st_num[sp - 1].ceil();
            }
            FastTag::Round => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] = stdlib::js_round(st_num[sp - 1]);
            }
            FastTag::Max => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] = stdlib::js_max(st_num[sp - 1], st_num[sp]);
            }
            FastTag::Min => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_num[sp - 1] = stdlib::js_min(st_num[sp - 1], st_num[sp]);
            }
            FastTag::ToString => {
                if sp <= sp_base {
                    break None;
                }
                match st_tag[sp - 1] {
                    TAG_NUM => {
                        if !sbuf_active {
                            if let Some(w) = write_number_fast(st_num[sp - 1], sbuf) {
                                slen = w;
                                sbuf_active = true;
                                st_tag[sp - 1] = TAG_SBUF;
                                continue;
                            }
                        }
                        st_tag[sp - 1] = TAG_VAL;
                        st_val[sp - 1] = Some(format_number_fast(st_num[sp - 1]));
                        st_mask |= 1u32 << (sp - 1);
                    }
                    TAG_BOOL => {
                        let s = if st_num[sp - 1] != 0.0 {
                            "true"
                        } else {
                            "false"
                        };
                        st_tag[sp - 1] = TAG_VAL;
                        st_val[sp - 1] = Some(Value::str(s));
                        st_mask |= 1u32 << (sp - 1);
                    }
                    TAG_SBUF => {}
                    _ => {
                        let Some(v) = st_val[sp - 1].as_ref() else {
                            break None;
                        };
                        if !v.is_str() {
                            break None;
                        }
                    }
                }
            }
            FastTag::ConcatStr => {
                if sp <= sp_base {
                    break None;
                }
                let Some(sb) = env
                    .strings
                    .get(env.plan, ins.arg as usize)
                    .and_then(Value::as_str)
                else {
                    break None;
                };
                match st_tag[sp - 1] {
                    TAG_SBUF => {
                        let new_len = slen + sb.len();
                        if new_len <= SBUF_CAP {
                            sbuf[slen..new_len].copy_from_slice(sb.as_bytes());
                            slen = new_len;
                        } else {
                            let Ok(sa) = std::str::from_utf8(&sbuf[..slen]) else {
                                break None;
                            };
                            if new_len > MAX_STRING {
                                break None;
                            }
                            let out = stdlib::assembled(|s| {
                                s.push_str(sa);
                                s.push_str(sb);
                            });
                            sbuf_active = false;
                            st_tag[sp - 1] = TAG_VAL;
                            st_val[sp - 1] = Some(out);
                            st_mask |= 1u32 << (sp - 1);
                        }
                    }
                    TAG_VAL => {
                        let Some(sa) = st_val[sp - 1].as_ref().and_then(Value::as_str) else {
                            break None;
                        };
                        let len = sa.len() + sb.len();
                        if len > MAX_STRING {
                            break None;
                        }
                        if !sbuf_active && len <= SBUF_CAP {
                            sbuf[..sa.len()].copy_from_slice(sa.as_bytes());
                            sbuf[sa.len()..len].copy_from_slice(sb.as_bytes());
                            slen = len;
                            sbuf_active = true;
                            st_val[sp - 1] = None;
                            st_mask &= !(1u32 << (sp - 1));
                            st_tag[sp - 1] = TAG_SBUF;
                        } else {
                            let out = stdlib::assembled(|s| {
                                s.push_str(sa);
                                s.push_str(sb);
                            });
                            st_val[sp - 1] = Some(out);
                        }
                    }
                    _ => break None,
                }
            }
            FastTag::ConcatNum => {
                if sp < sp_base + 2 {
                    break None;
                }
                sp -= 1;
                if st_tag[sp] != TAG_NUM {
                    break None;
                }
                match st_tag[sp - 1] {
                    TAG_SBUF => {
                        if let Some(w) = write_number_fast(st_num[sp], &mut sbuf[slen..]) {
                            slen += w;
                            continue;
                        }
                        let Ok(sa) = std::str::from_utf8(&sbuf[..slen]) else {
                            break None;
                        };
                        let b = format_number_fast(st_num[sp]);
                        let Some(sb) = b.as_str() else {
                            break None;
                        };
                        if sa.len() + sb.len() > MAX_STRING {
                            break None;
                        }
                        let out = stdlib::assembled(|s| {
                            s.push_str(sa);
                            s.push_str(sb);
                        });
                        sbuf_active = false;
                        st_tag[sp - 1] = TAG_VAL;
                        st_val[sp - 1] = Some(out);
                        st_mask |= 1u32 << (sp - 1);
                    }
                    TAG_VAL => {
                        let Some(sa) = st_val[sp - 1].as_ref().and_then(Value::as_str) else {
                            break None;
                        };
                        if !sbuf_active && sa.len() < SBUF_CAP {
                            if let Some(w) = write_number_fast(st_num[sp], &mut sbuf[sa.len()..]) {
                                sbuf[..sa.len()].copy_from_slice(sa.as_bytes());
                                slen = sa.len() + w;
                                sbuf_active = true;
                                st_val[sp - 1] = None;
                                st_mask &= !(1u32 << (sp - 1));
                                st_tag[sp - 1] = TAG_SBUF;
                                continue;
                            }
                        }
                        let b = format_number_fast(st_num[sp]);
                        let Some(sb) = b.as_str() else {
                            break None;
                        };
                        if sa.len() + sb.len() > MAX_STRING {
                            break None;
                        }
                        let out = stdlib::assembled(|s| {
                            s.push_str(sa);
                            s.push_str(sb);
                        });
                        st_val[sp - 1] = Some(out);
                    }
                    _ => break None,
                }
            }
            FastTag::Concat => {
                if sp < sp_base + 2 {
                    break None;
                }
                sp -= 1;
                let b_val = if st_tag[sp] == TAG_VAL {
                    st_mask &= !(1u32 << sp);
                    let Some(v) = st_val[sp].take() else {
                        break None;
                    };
                    v
                } else if st_tag[sp] == TAG_SBUF {
                    let Ok(s) = std::str::from_utf8(&sbuf[..slen]) else {
                        break None;
                    };
                    sbuf_active = false;
                    Value::str(s)
                } else {
                    break None;
                };
                let Some(sb) = b_val.as_str() else {
                    break None;
                };
                if st_tag[sp - 1] == TAG_SBUF {
                    let new_len = slen + sb.len();
                    if new_len <= SBUF_CAP {
                        sbuf[slen..new_len].copy_from_slice(sb.as_bytes());
                        slen = new_len;
                    } else {
                        if new_len > MAX_STRING {
                            break None;
                        }
                        let Ok(sa) = std::str::from_utf8(&sbuf[..slen]) else {
                            break None;
                        };
                        let out = stdlib::assembled(|s| {
                            s.push_str(sa);
                            s.push_str(sb);
                        });
                        sbuf_active = false;
                        st_tag[sp - 1] = TAG_VAL;
                        st_val[sp - 1] = Some(out);
                        st_mask |= 1u32 << (sp - 1);
                    }
                } else if st_tag[sp - 1] == TAG_VAL {
                    let Some(sa) = st_val[sp - 1].as_ref().and_then(Value::as_str) else {
                        break None;
                    };
                    let len = sa.len() + sb.len();
                    if len > MAX_STRING {
                        break None;
                    }
                    let out = if len <= SBUF_CAP {
                        let mut buf = [0u8; SBUF_CAP];
                        buf[..sa.len()].copy_from_slice(sa.as_bytes());
                        buf[sa.len()..len].copy_from_slice(sb.as_bytes());
                        let Ok(s) = std::str::from_utf8(&buf[..len]) else {
                            break None;
                        };
                        Value::str(s)
                    } else {
                        stdlib::assembled(|s| {
                            s.push_str(sa);
                            s.push_str(sb);
                        })
                    };
                    st_val[sp - 1] = Some(out);
                } else {
                    break None;
                }
            }
            FastTag::Le => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] <= st_num[sp] {
                    1.0
                } else {
                    0.0
                };
            }
            FastTag::Lt => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] < st_num[sp] {
                    1.0
                } else {
                    0.0
                };
            }
            FastTag::Ge => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] >= st_num[sp] {
                    1.0
                } else {
                    0.0
                };
            }
            FastTag::Gt => {
                if sp < sp_base + 2 || st_tag[sp - 1] != TAG_NUM || st_tag[sp - 2] != TAG_NUM {
                    break None;
                }
                sp -= 1;
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if st_num[sp - 1] > st_num[sp] {
                    1.0
                } else {
                    0.0
                };
            }
            FastTag::Jump => {
                if let Some(at) = jump_map {
                    let Some(target) = base
                        .checked_add(ins.arg as usize)
                        .filter(|&t| t <= end_byte)
                    else {
                        break None;
                    };
                    let Some(next) = at.get(target).and_then(|v| v.checked_sub(1)) else {
                        break None;
                    };
                    idx = next as usize;
                } else {
                    idx = ins.arg as usize;
                }
            }
            FastTag::JumpIfFalse => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_BOOL {
                    break None;
                }
                sp -= 1;
                if st_num[sp] == 0.0 {
                    if let Some(at) = jump_map {
                        let Some(target) = base
                            .checked_add(ins.arg as usize)
                            .filter(|&t| t <= end_byte)
                        else {
                            break None;
                        };
                        let Some(next) = at.get(target).and_then(|v| v.checked_sub(1)) else {
                            break None;
                        };
                        idx = next as usize;
                    } else {
                        idx = ins.arg as usize;
                    }
                }
            }
            FastTag::Eq | FastTag::Ne => {
                if sp < sp_base + 2
                    || st_tag[sp - 1] != st_tag[sp - 2]
                    || st_tag[sp - 1] == TAG_SBUF
                {
                    break None;
                }
                sp -= 1;
                let eq = match st_tag[sp] {
                    TAG_NUM => st_num[sp - 1] == st_num[sp],
                    TAG_BOOL => (st_num[sp - 1] != 0.0) == (st_num[sp] != 0.0),
                    _ => {
                        let Some(b) = st_val[sp].take() else {
                            break None;
                        };
                        st_mask &= !(1u32 << sp);
                        let Some(a) = st_val[sp - 1].as_ref() else {
                            break None;
                        };
                        if !a.is_str() || !b.is_str() {
                            break None;
                        }
                        let res = a == &b;
                        st_val[sp - 1] = None;
                        st_mask &= !(1u32 << (sp - 1));
                        res
                    }
                };
                let res = if ins.tag == FastTag::Eq { eq } else { !eq };
                st_tag[sp - 1] = TAG_BOOL;
                st_num[sp - 1] = if res { 1.0 } else { 0.0 };
            }
            FastTag::Bool => {
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_BOOL;
                st_num[sp] = if ins.arg != 0 { 1.0 } else { 0.0 };
                sp += 1;
            }
            FastTag::Not => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_BOOL {
                    break None;
                }
                st_num[sp - 1] = if st_num[sp - 1] == 0.0 { 1.0 } else { 0.0 };
            }
            FastTag::Neg => {
                if sp <= sp_base || st_tag[sp - 1] != TAG_NUM {
                    break None;
                }
                st_num[sp - 1] = -st_num[sp - 1];
            }
            FastTag::None => {
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_VAL;
                st_val[sp] = Some(Value::NONE);
                st_mask |= 1u32 << sp;
                sp += 1;
            }
            FastTag::Unit => {
                if sp >= STACK_CAP {
                    break None;
                }
                st_tag[sp] = TAG_VAL;
                st_val[sp] = Some(Value::Unit);
                st_mask |= 1u32 << sp;
                sp += 1;
            }
            FastTag::Pop => {
                if sp <= sp_base {
                    break None;
                }
                sp -= 1;
                if st_tag[sp] == TAG_VAL {
                    st_val[sp] = None;
                    st_mask &= !(1u32 << sp);
                } else if st_tag[sp] == TAG_SBUF {
                    sbuf_active = false;
                }
            }
            FastTag::CallFn => {
                if fp >= FN_DEPTH_CAP {
                    break None;
                }
                if sbuf_active {
                    let Ok(s) = std::str::from_utf8(&sbuf[..slen]) else {
                        break None;
                    };
                    let Some(slot) = st_tag[..sp].iter().position(|&t| t == TAG_SBUF) else {
                        break None;
                    };
                    st_tag[slot] = TAG_VAL;
                    st_val[slot] = Some(Value::str(s));
                    st_mask |= 1u32 << slot;
                    sbuf_active = false;
                }
                let (c_idx, c_end, c_base, c_end_byte, arity, next_fn) =
                    if let Some(spans) = fn_spans {
                        let Some(&span) = spans.get(ins.arg as usize) else {
                            break None;
                        };
                        (
                            span.start as usize,
                            span.end as usize,
                            0,
                            0,
                            span.arity as usize,
                            u32::MAX,
                        )
                    } else if let Some(at) = jump_map {
                        let fn_idx = ins.arg;
                        if fn_idx >= cur_fn || fn_idx as usize >= env.plan.fn_count() {
                            break None;
                        }
                        let row = env.plan.fn_row(exact_plan::FnsId(fn_idx));
                        if !row.value {
                            break None;
                        }
                        let code = env.plan.shared(row.body);
                        let Some((_, c_base)) = Constants::for_code(env, code) else {
                            break None;
                        };
                        let c_end_byte = c_base + code.len();
                        let Some(c_idx) = at.get(c_base).and_then(|v| v.checked_sub(1)) else {
                            break None;
                        };
                        let Some(c_end) = at.get(c_end_byte).and_then(|v| v.checked_sub(1)) else {
                            break None;
                        };
                        if c_idx >= c_end || c_end as usize > ops.len() {
                            break None;
                        }
                        (
                            c_idx as usize,
                            c_end as usize,
                            c_base,
                            c_end_byte,
                            row.arity as usize,
                            fn_idx,
                        )
                    } else {
                        break None;
                    };
                let Some(new_local_base) = local_base.checked_add(ins.arg1 as usize) else {
                    break None;
                };
                if new_local_base.checked_add(arity) != Some(lp) {
                    break None;
                }
                frames[fp] = FastFrame {
                    idx,
                    end_idx,
                    base,
                    end_byte,
                    local_base,
                    sp_base,
                    lp,
                    cur_fn,
                };
                fp += 1;
                idx = c_idx;
                end_idx = c_end;
                base = c_base;
                end_byte = c_end_byte;
                local_base = new_local_base;
                sp_base = sp;
                cur_fn = next_fn;
            }
            FastTag::Return => {
                if fp > 0 {
                    fp -= 1;
                    let f = frames[fp];
                    if lp != f.lp {
                        break None;
                    }
                    if sp == sp_base {
                        if sp >= STACK_CAP {
                            break None;
                        }
                        st_tag[sp] = TAG_VAL;
                        st_val[sp] = Some(Value::Unit);
                        st_mask |= 1u32 << sp;
                        sp += 1;
                    } else if sp != sp_base + 1 {
                        break None;
                    }
                    idx = f.idx;
                    end_idx = f.end_idx;
                    base = f.base;
                    end_byte = f.end_byte;
                    local_base = f.local_base;
                    sp_base = f.sp_base;
                    cur_fn = f.cur_fn;
                    continue;
                }
                break Some(if sp == 0 {
                    Value::Unit
                } else {
                    sp -= 1;
                    match st_tag[sp] {
                        TAG_NUM => Value::Number(st_num[sp]),
                        TAG_BOOL => Value::Bool(st_num[sp] != 0.0),
                        TAG_SBUF => {
                            let Ok(s) = std::str::from_utf8(&sbuf[..slen]) else {
                                break 'run None;
                            };
                            Value::str(s)
                        }
                        _ => {
                            st_mask &= !(1u32 << sp);
                            match st_val[sp].take() {
                                Some(v) => v,
                                None => break 'run None,
                            }
                        }
                    }
                });
            }
            FastTag::Unsupported => break None,
        }
    };

    if st_mask != 0 {
        clear_vals(st_val, st_mask);
    }
    if lc_mask != 0 {
        clear_vals(lc_val, lc_mask);
    }
    result
}
