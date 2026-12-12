//! Pre-compilation and peephole fusion for [`FastProg`], including shared
//! `Plan.fns` subroutines compiled once per referenced row.

use super::decode;
use super::fast::{FastFnSpan, FastOp, FastProg, FastTag};
use exact_plan::bytes::Reader;
use std::collections::BTreeMap;

fn compile_body(code: &[u8], plan: &exact_plan::Plan, limit: usize) -> Option<Vec<FastOp>> {
    if code.is_empty() {
        return None;
    }
    let mut raw: Vec<FastOp> = Vec::new();
    let mut offsets: Vec<usize> = Vec::new();
    let mut cursor = Reader::new(code);
    while !cursor.is_empty() {
        if raw.len() >= limit {
            return None;
        }
        let pos = cursor.position();
        let ins = decode(&mut cursor).ok()?;
        let op = FastOp::from_instruction(&ins, plan);
        if op.tag == FastTag::Unsupported {
            return None;
        }
        offsets.push(pos);
        raw.push(op);
    }
    if raw.is_empty() {
        return None;
    }
    let n = raw.len();
    let mut is_target = vec![false; n + 1];
    for op in &mut raw {
        if matches!(op.tag, FastTag::Jump | FastTag::JumpIfFalse) {
            let target_byte = op.arg as usize;
            let idx = if target_byte == code.len() {
                n
            } else {
                offsets.binary_search(&target_byte).ok()?
            };
            op.arg = idx as u32;
            is_target[idx] = true;
        }
    }
    let mut fused: Vec<FastOp> = Vec::with_capacity(n);
    let mut map = vec![0usize; n + 1];
    let mut i = 0;
    while i < n {
        map[i] = fused.len();
        if i + 1 < n && !is_target[i + 1] {
            let a = raw[i];
            let b = raw[i + 1];
            if a.tag == FastTag::Number {
                let fused_tag = match b.tag {
                    FastTag::Add => Some(FastTag::AddNum),
                    FastTag::Sub => Some(FastTag::SubNum),
                    FastTag::Mul => Some(FastTag::MulNum),
                    FastTag::Div => Some(FastTag::DivNum),
                    FastTag::Rem => Some(FastTag::RemNum),
                    FastTag::Le => Some(FastTag::LeNum),
                    FastTag::Lt => Some(FastTag::LtNum),
                    FastTag::Ge => Some(FastTag::GeNum),
                    FastTag::Gt => Some(FastTag::GtNum),
                    _ => None,
                };
                if let Some(tag) = fused_tag {
                    fused.push(FastOp {
                        tag,
                        _pad: 0,
                        arg1: 0,
                        arg: 0,
                        num: a.num,
                    });
                    map[i + 1] = fused.len();
                    i += 2;
                    continue;
                }
            } else if a.tag == FastTag::LoadLocal {
                let fused_tag = match b.tag {
                    FastTag::Add => Some(FastTag::AddLocal),
                    FastTag::Sub => Some(FastTag::SubLocal),
                    FastTag::Mul => Some(FastTag::MulLocal),
                    FastTag::Div => Some(FastTag::DivLocal),
                    FastTag::Rem => Some(FastTag::RemLocal),
                    _ => None,
                };
                if let Some(tag) = fused_tag {
                    fused.push(FastOp {
                        tag,
                        _pad: 0,
                        arg1: 0,
                        arg: a.arg,
                        num: 0.0,
                    });
                    map[i + 1] = fused.len();
                    i += 2;
                    continue;
                }
            } else if a.tag == FastTag::ToString && b.tag == FastTag::Concat {
                fused.push(FastOp {
                    tag: FastTag::ConcatNum,
                    _pad: 0,
                    arg1: 0,
                    arg: 0,
                    num: 0.0,
                });
                map[i + 1] = fused.len();
                i += 2;
                continue;
            } else if a.tag == FastTag::Str && b.tag == FastTag::Concat {
                fused.push(FastOp {
                    tag: FastTag::ConcatStr,
                    _pad: 0,
                    arg1: 0,
                    arg: a.arg,
                    num: 0.0,
                });
                map[i + 1] = fused.len();
                i += 2;
                continue;
            }
        }
        fused.push(raw[i]);
        i += 1;
    }
    map[n] = fused.len();
    for op in &mut fused {
        if matches!(op.tag, FastTag::Jump | FastTag::JumpIfFalse) {
            op.arg = map[op.arg as usize] as u32;
        }
    }
    Some(fused)
}

impl FastProg {
    /// `None` when the code uses what the fast loop does not support, or has
    /// more than `limit` instructions, which it stops decoding at.
    pub(crate) fn compile(code: &[u8], plan: &exact_plan::Plan, limit: usize) -> Option<Self> {
        let mut ops = compile_body(code, plan, limit)?;
        let root_end = ops.len();
        if !ops.iter().any(|op| op.tag == FastTag::CallFn) {
            return Some(Self::from_parts(ops, Vec::new(), root_end));
        }
        let mut fns: Vec<FastFnSpan> = Vec::new();
        let mut by_id: BTreeMap<u32, u32> = BTreeMap::new();
        let mut queue: Vec<(usize, usize, Option<u32>)> = vec![(0, root_end, None)];
        let mut q = 0;
        while q < queue.len() {
            let (start, end, caller_id) = queue[q];
            q += 1;
            for pos in start..end {
                if ops[pos].tag != FastTag::CallFn {
                    continue;
                }
                let fn_idx = ops[pos].arg;
                if fn_idx as usize >= plan.fn_count() || caller_id.is_some_and(|lim| fn_idx >= lim)
                {
                    return None;
                }
                let span_idx = if let Some(&existing) = by_id.get(&fn_idx) {
                    existing
                } else {
                    let row = plan.fn_row(exact_plan::FnsId(fn_idx));
                    if !row.value {
                        return None;
                    }
                    let rem = limit.checked_sub(ops.len())?;
                    let mut body = compile_body(plan.shared(row.body), plan, rem)?;
                    let fn_start = ops.len();
                    for op in &mut body {
                        if matches!(op.tag, FastTag::Jump | FastTag::JumpIfFalse) {
                            op.arg = (fn_start + op.arg as usize) as u32;
                        }
                    }
                    let fn_end = fn_start + body.len();
                    ops.extend_from_slice(&body);
                    let id = fns.len() as u32;
                    fns.push(FastFnSpan {
                        start: fn_start as u32,
                        end: fn_end as u32,
                        arity: row.arity,
                    });
                    by_id.insert(fn_idx, id);
                    queue.push((fn_start, fn_end, Some(fn_idx)));
                    id
                };
                ops[pos].arg = span_idx;
            }
        }
        Some(Self::from_parts(ops, fns, root_end))
    }
}
