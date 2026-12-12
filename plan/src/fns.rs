//! Stored `fns` rows: accessors, code indexing, deferred function declarations,
//! and structural validation (LLP 1005 §§1, 2, 4; expo/exact#1110).

use crate::builder::{BodyHasher, PlanBuilder};
use crate::bytes::{Reader, MAX_COUNT};
use crate::{Code, CodeError, FnsId, Opcode, Operand, Plan, PlanError};
use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::Range;
use std::panic::{RefUnwindSafe, UnwindSafe};

/// Maximum `fns` rows entered by one execution of a row (matches the runner's
/// 65,536 single-evaluation call and list-step ceiling, LLP 1005 §4 / LLP 1090).
pub const MAX_FN_ENTRIES: u64 = 65_536;

/// Maximum `fns` call nesting depth (depths 0..=32 of `MAX_FN_DEPTH`, so 33 rows deep).
pub const MAX_FN_DEPTH: u64 = 33;

/// Maximum nesting depth while emitting pending function declarations.
/// Leaves headroom past [`MAX_FN_DEPTH`] so validation tests can construct
/// chains deeper than 33 without risking stack overflow.
const MAX_PENDING_EMIT_DEPTH: usize = 64;

/// Opaque handle to a function declared on a [`PlanBuilder`] and held outside
/// the plan until its first call is lowered via [`PlanBuilder::emit_fn`].
///
/// Declaring a function touches nothing in the plan: no `fns` row, no code-pool
/// bytes, and no string-pool entry. An uncalled function leaves no trace when
/// [`PlanBuilder::finish`] runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PendingFn(u32);

type PendingFnBody =
    Box<dyn FnOnce(&mut PlanBuilder) -> Vec<u8> + Send + Sync + UnwindSafe + RefUnwindSafe>;

enum PendingFnState {
    Deferred {
        arity: u16,
        value: bool,
        build: PendingFnBody,
    },
    Emitting,
    Emitted(FnsId),
}

impl std::fmt::Debug for PendingFnState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Deferred { arity, value, .. } => f
                .debug_struct("Deferred")
                .field("arity", arity)
                .field("value", value)
                .finish_non_exhaustive(),
            Self::Emitting => f.write_str("Emitting"),
            Self::Emitted(id) => f.debug_tuple("Emitted").field(id).finish(),
        }
    }
}

/// Functions declared on a [`PlanBuilder`] outside the plan until first call.
#[derive(Debug, Default)]
pub(crate) struct PendingFns {
    entries: Vec<PendingFnState>,
    emit_depth: usize,
}

impl PlanBuilder {
    /// Declare a function outside the plan without emitting a row or interning
    /// any code or strings until its first call is lowered via
    /// [`emit_fn`](Self::emit_fn).
    ///
    /// An uncalled declaration is dropped by [`finish`](Self::finish) and leaves
    /// no trace in `plan.fns`, `plan.code`, `plan.strings`, or any code offset.
    pub fn declare_fn(
        &mut self,
        arity: u16,
        value: bool,
        build: impl FnOnce(&mut PlanBuilder) -> Vec<u8>
            + Send
            + Sync
            + UnwindSafe
            + RefUnwindSafe
            + 'static,
    ) -> PendingFn {
        let id = u32::try_from(self.pending_fns.entries.len()).expect("pending fn count fits u32");
        self.pending_fns.entries.push(PendingFnState::Deferred {
            arity,
            value,
            build: Box::new(build),
        });
        PendingFn(id)
    }

    /// Emit a declared function on its first call, returning its [`FnsId`].
    ///
    /// On the first call, runs the declaration's builder closure (which emits
    /// any callees first so `fns` rows appear in callee-first, first-call
    /// lowering order), interns its bytecode and row via [`fn_row`](Self::fn_row),
    /// and caches the resulting id for later calls.
    pub fn emit_fn(&mut self, id: PendingFn) -> FnsId {
        let idx = id.0 as usize;
        assert!(
            idx < self.pending_fns.entries.len(),
            "PendingFn({}) out of bounds ({} declared)",
            id.0,
            self.pending_fns.entries.len()
        );
        if let PendingFnState::Emitted(fn_id) = self.pending_fns.entries[idx] {
            return fn_id;
        }
        assert!(
            self.pending_fns.emit_depth < MAX_PENDING_EMIT_DEPTH,
            "PendingFn emission depth exceeded {MAX_PENDING_EMIT_DEPTH}"
        );
        let state = std::mem::replace(&mut self.pending_fns.entries[idx], PendingFnState::Emitting);
        let PendingFnState::Deferred {
            arity,
            value,
            build,
        } = state
        else {
            panic!("cyclic PendingFn({}) during emission", id.0);
        };
        self.pending_fns.emit_depth += 1;
        let bytes = build(self);
        self.pending_fns.emit_depth -= 1;
        let fn_id = self.fn_row(arity, value, &bytes);
        self.pending_fns.entries[idx] = PendingFnState::Emitted(fn_id);
        fn_id
    }
}

#[derive(Debug)]
enum BodyBucket {
    One(Code),
    Many(Vec<Code>),
}

/// Content-addressed index of code ranges backed by a bytecode pool.
///
/// Stores only [`Code`] handles (no duplicate byte buffers); callers pass the
/// backing pool slice when probing.
#[derive(Debug, Default)]
pub(crate) struct CodeIndex {
    buckets: HashMap<u64, BodyBucket, BuildHasherDefault<BodyHasher>>,
    count: usize,
}

impl CodeIndex {
    pub(crate) fn with_capacity(cap: usize) -> Self {
        Self {
            buckets: HashMap::with_capacity_and_hasher(cap, Default::default()),
            count: 0,
        }
    }

    #[inline]
    pub(crate) fn hash_bytes(bytes: &[u8]) -> u64 {
        let mut h = BodyHasher::default();
        h.write(bytes);
        h.finish()
    }

    pub(crate) fn find_with_hash(&self, pool: &[u8], hash: u64, bytes: &[u8]) -> Option<Code> {
        let bucket = self.buckets.get(&hash)?;
        let matches = |c: Code| -> bool {
            let start = c.offset as usize;
            let len = c.len as usize;
            len == bytes.len() && pool.get(start..start + len) == Some(bytes)
        };
        match bucket {
            BodyBucket::One(c) => matches(*c).then_some(*c),
            BodyBucket::Many(cs) => cs.iter().copied().find(|&c| matches(c)),
        }
    }

    pub(crate) fn insert_with_hash(&mut self, hash: u64, code: Code) {
        self.count += 1;
        match self.buckets.entry(hash) {
            Entry::Vacant(v) => {
                v.insert(BodyBucket::One(code));
            }
            Entry::Occupied(mut o) => match o.get_mut() {
                BodyBucket::One(first) => {
                    let first = *first;
                    *o.get_mut() = BodyBucket::Many(vec![first, code]);
                }
                BodyBucket::Many(list) => list.push(code),
            },
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.count
    }

    #[cfg(test)]
    pub(crate) fn bucket_capacity(&self) -> usize {
        self.buckets.capacity()
    }
}

/// Folded structural summary of one `fns` row over its transitive callees.
#[derive(Clone, Copy)]
struct RowSummary {
    /// Expanded byte length without the trailing `Return`.
    xlen: u64,
    /// Total rows entered by one execution of this row, including itself.
    entries: u64,
    /// Maximum call chain depth rooted at this row, including itself.
    depth: u64,
    /// Highest local index or composed call base reached inside this row.
    reach: u64,
}

/// Result of folding all `fns` rows in topological row order.
struct FoldedFns {
    summaries: Vec<RowSummary>,
    /// Deduplicated callee lists stored once per distinct physical `Code` range.
    callee_edges: Vec<u32>,
    /// Slice of `callee_edges` for each distinct physical body id.
    body_edges: Vec<Range<usize>>,
    /// Distinct physical body id for each `fns` row.
    row_body: Vec<u32>,
}

impl Plan {
    /// The stored bytes of one code range (before any expansion).
    ///
    /// For executors, the encoder, the validator, the expander, and the Lean export.
    #[inline]
    pub fn shared(&self, c: Code) -> &[u8] {
        &self.code[c.offset as usize..(c.offset + c.len) as usize]
    }

    /// Number of `fns` rows in the plan.
    #[inline]
    pub fn fn_count(&self) -> usize {
        self.fns.len()
    }

    /// Call `f` with every code range in the plan, including `fns` bodies.
    pub fn each_shared(&self, f: &mut dyn FnMut(Code)) {
        self.each_code(f);
        for row in &self.fns {
            f(row.body);
        }
    }

    /// Structural validation of `fns` rows and every root's calls over stored
    /// bytes only (LLP 1005 §2):
    /// - `code.len() <= MAX_COUNT`, returning immediately when `fns` is empty;
    /// - every `fns` row has `value == true`, its only `Return` last, no jump
    ///   past that `Return`, and every `CallFn g` with `g < k`;
    /// - folded in row order in checked `u64`: `xlen`, `entries <= 4,096`,
    ///   `depth <= 33`, and `base + reach(g) <= u16::MAX`;
    /// - every root passes the same `reach` test, and each root's expanded
    ///   length and the sum over all root ranges fit `u32`;
    /// - every `fns` row is reached from some root through callees.
    pub(crate) fn validate_fns(&self) -> Result<(), PlanError> {
        if self.code.len() > MAX_COUNT {
            return Err(PlanError::BadCount {
                table: "code",
                count: self.code.len(),
            });
        }
        if self.fns.is_empty() {
            return Ok(());
        }

        let folded = self.fold_fns()?;
        let n = self.fns.len();
        let mut reached = vec![false; n];
        let mut seen_roots: HashMap<Code, u64> = HashMap::new();
        let mut total_expanded: u64 = 0;
        let mut root_err: Option<PlanError> = None;

        self.each_root_code(&mut |table, row, field, c| {
            if root_err.is_some() {
                return;
            }
            let root_xlen = if let Some(&cached) = seen_roots.get(&c) {
                cached
            } else {
                match self.check_root_calls(table, row, field, c, &folded.summaries, &mut reached) {
                    Ok(len) => {
                        seen_roots.insert(c, len);
                        len
                    }
                    Err(e) => {
                        root_err = Some(e);
                        return;
                    }
                }
            };
            match total_expanded
                .checked_add(root_xlen)
                .filter(|&sum| sum <= u64::from(u32::MAX))
            {
                Some(sum) => total_expanded = sum,
                None => {
                    root_err = Some(PlanError::FnExpandedSize { table, row, field });
                }
            }
        });
        if let Some(err) = root_err {
            return Err(err);
        }

        let _ = propagate_reached(&folded, &mut reached);
        if let Some(k) = reached.iter().position(|&r| !r) {
            return Err(PlanError::FnUnreached { row: k as u32 });
        }
        Ok(())
    }

    fn fold_fns(&self) -> Result<FoldedFns, PlanError> {
        let n = self.fns.len();
        let mut summaries = Vec::with_capacity(n);
        let mut callee_edges: Vec<u32> = Vec::new();
        let mut body_edges: Vec<Range<usize>> = Vec::new();
        let mut row_body: Vec<u32> = Vec::with_capacity(n);
        // Physical `Code` handles shared by different-arity rows share one
        // summary and one body id; every callee `g < k0 < k` was already
        // validated when `k0` first folded this `Code`.
        let mut by_code: HashMap<Code, (RowSummary, u32)> = HashMap::new();

        for (k, row) in self.fns.iter().enumerate() {
            if !row.value {
                return Err(PlanError::FnValue { row: k as u32 });
            }
            if let Some(&(summary, body_id)) = by_code.get(&row.body) {
                summaries.push(summary);
                row_body.push(body_id);
                continue;
            }
            let bytes = self.shared(row.body);
            if bytes.is_empty() || *bytes.last().unwrap() != Opcode::Return as u8 {
                return Err(CodeError::NoReturn.at("fns", k as u32, "body"));
            }
            let ret_pc = bytes.len() - 1;
            let mut r = Reader::new(bytes);
            let mut xlen: u64 = 0;
            let mut entries: u64 = 1;
            let mut max_callee_depth: u64 = 0;
            let mut reach: u64 = 0;
            let edge_start = callee_edges.len();

            while !r.is_empty() {
                let pc = r.position();
                let op = Opcode::from_wire(r.u8()?).ok_or(
                    CodeError::UnknownOpcode {
                        pc,
                        byte: bytes[pc],
                    }
                    .at("fns", k as u32, "body"),
                )?;
                if op == Opcode::Return {
                    if !r.is_empty() {
                        return Err(CodeError::EarlyReturn { pc }.at("fns", k as u32, "body"));
                    }
                    break;
                }
                match op {
                    Opcode::CallFn => {
                        let g = r.u32()?;
                        let base = r.u16()?;
                        if g as usize >= k {
                            return Err(
                                CodeError::FnOrder { pc, callee: g }.at("fns", k as u32, "body")
                            );
                        }
                        let callee: &RowSummary = &summaries[g as usize];
                        if callee.depth >= MAX_FN_DEPTH {
                            return Err(CodeError::FnDepth { pc }.at("fns", k as u32, "body"));
                        }
                        entries = entries
                            .checked_add(callee.entries)
                            .filter(|&e| e <= MAX_FN_ENTRIES)
                            .ok_or(CodeError::FnEntries { pc }.at("fns", k as u32, "body"))?;
                        max_callee_depth = max_callee_depth.max(callee.depth);
                        let composed = u64::from(base)
                            .checked_add(callee.reach)
                            .filter(|&i| i <= u64::from(u16::MAX))
                            .ok_or(CodeError::LocalOverflow { pc }.at("fns", k as u32, "body"))?;
                        reach = reach.max(composed);
                        xlen = xlen.checked_add(callee.xlen).ok_or(
                            CodeError::ExpandedOverflow { pc }.at("fns", k as u32, "body"),
                        )?;
                        callee_edges.push(g);
                    }
                    Opcode::LoadLocal => {
                        let idx = r.u16()?;
                        reach = reach.max(u64::from(idx));
                        xlen = xlen.checked_add((r.position() - pc) as u64).ok_or(
                            CodeError::ExpandedOverflow { pc }.at("fns", k as u32, "body"),
                        )?;
                    }
                    Opcode::Jump
                    | Opcode::JumpIfFalse
                    | Opcode::JumpIfNone
                    | Opcode::Map
                    | Opcode::Filter => {
                        let target = r.u32()?;
                        if target as usize > ret_pc {
                            return Err(
                                CodeError::BadJump { pc, target }.at("fns", k as u32, "body")
                            );
                        }
                        xlen = xlen.checked_add((r.position() - pc) as u64).ok_or(
                            CodeError::ExpandedOverflow { pc }.at("fns", k as u32, "body"),
                        )?;
                    }
                    _ => {
                        skip_operands(&mut r, op)?;
                        xlen = xlen.checked_add((r.position() - pc) as u64).ok_or(
                            CodeError::ExpandedOverflow { pc }.at("fns", k as u32, "body"),
                        )?;
                    }
                }
            }
            let depth = max_callee_depth + 1;
            debug_assert!(depth <= MAX_FN_DEPTH);
            let unique = dedup_u32_tail(&mut callee_edges[edge_start..]);
            callee_edges.truncate(edge_start + unique);
            let body_id = u32::try_from(body_edges.len()).expect("fn body count fits u32");
            body_edges.push(edge_start..callee_edges.len());
            let summary = RowSummary {
                xlen,
                entries,
                depth,
                reach,
            };
            by_code.insert(row.body, (summary, body_id));
            summaries.push(summary);
            row_body.push(body_id);
        }

        Ok(FoldedFns {
            summaries,
            callee_edges,
            body_edges,
            row_body,
        })
    }

    fn check_root_calls(
        &self,
        table: &'static str,
        row: u32,
        field: &'static str,
        c: Code,
        summaries: &[RowSummary],
        reached: &mut [bool],
    ) -> Result<u64, PlanError> {
        let bytes = self.shared(c);
        let mut r = Reader::new(bytes);
        let mut xlen: u64 = 0;
        while !r.is_empty() {
            let pc = r.position();
            let op = Opcode::from_wire(r.u8()?).ok_or(
                CodeError::UnknownOpcode {
                    pc,
                    byte: bytes[pc],
                }
                .at(table, row, field),
            )?;
            if op == Opcode::CallFn {
                let g = r.u32()?;
                let base = r.u16()?;
                let Some(callee) = summaries.get(g as usize) else {
                    return Err(CodeError::BadIndex {
                        pc,
                        table: "fns",
                        index: g,
                    }
                    .at(table, row, field));
                };
                reached[g as usize] = true;
                if u64::from(base)
                    .checked_add(callee.reach)
                    .is_none_or(|i| i > u64::from(u16::MAX))
                {
                    return Err(CodeError::LocalOverflow { pc }.at(table, row, field));
                }
                xlen = xlen
                    .checked_add(callee.xlen)
                    .filter(|&l| l <= u64::from(u32::MAX))
                    .ok_or(CodeError::ExpandedOverflow { pc }.at(table, row, field))?;
            } else {
                skip_operands(&mut r, op)?;
                xlen = xlen
                    .checked_add((r.position() - pc) as u64)
                    .filter(|&l| l <= u64::from(u32::MAX))
                    .ok_or(CodeError::ExpandedOverflow { pc }.at(table, row, field))?;
            }
        }
        Ok(xlen)
    }
}

/// Visit callers before callees so each row's reachability is known when it
/// is visited. Each distinct stored body propagates reachability once.
fn propagate_reached(folded: &FoldedFns, reached: &mut [bool]) -> usize {
    debug_assert_eq!(folded.row_body.len(), reached.len());
    let mut propagated = vec![false; folded.body_edges.len()];
    let mut edge_visits = 0usize;
    for k in (0..reached.len()).rev() {
        if reached[k] {
            let body_id = folded.row_body[k] as usize;
            if !propagated[body_id] {
                propagated[body_id] = true;
                for &g in &folded.callee_edges[folded.body_edges[body_id].clone()] {
                    debug_assert!((g as usize) < k);
                    reached[g as usize] = true;
                    edge_visits += 1;
                }
            }
        }
    }
    edge_visits
}

fn dedup_u32_tail(slice: &mut [u32]) -> usize {
    if slice.len() <= 1 {
        return slice.len();
    }
    slice.sort_unstable();
    let mut write = 1;
    for read in 1..slice.len() {
        if slice[read] != slice[write - 1] {
            slice[write] = slice[read];
            write += 1;
        }
    }
    write
}

fn skip_operands(r: &mut Reader<'_>, op: Opcode) -> Result<(), PlanError> {
    for operand in op.operands() {
        match operand {
            Operand::U8 | Operand::Enum(_) => {
                r.u8()?;
            }
            Operand::U16 => {
                r.u16()?;
            }
            Operand::U32 | Operand::Str | Operand::Idx(_) => {
                r.u32()?;
            }
            Operand::F64 => {
                r.f64()?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "fns_tests.rs"]
mod tests;
