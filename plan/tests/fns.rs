//! Stored `fns` rows: round-trip, interning, deferred first-call emission,
//! and structural validation (items 1–6 of LLP 1005 §§1, 2, 4; expo/exact#1110).

use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::bytes::Reader;
use exact_plan::{
    Code, CodeError, DerivesId, FnsId, Opcode, Operand, Plan, PlanError, TypeKind, Value,
    MAX_FN_DEPTH, MAX_FN_ENTRIES,
};

fn num_bytes(n: f64) -> Vec<u8> {
    let mut a = Asm::new();
    a.number(n);
    a.finish()
}

fn call_bytes(id: FnsId, base: u16) -> Vec<u8> {
    let mut a = Asm::new();
    a.call_fn(id, base);
    a.finish()
}

fn call_code(b: &mut PlanBuilder, id: FnsId, base: u16) -> Code {
    let mut a = Asm::new();
    a.call_fn(id, base);
    b.code(a)
}

/// Extract every `CallFn` target id from stored bytes in order.
fn call_targets(bytes: &[u8]) -> Vec<(u32, u16)> {
    let mut out = Vec::new();
    let mut r = Reader::new(bytes);
    while !r.is_empty() {
        let op = Opcode::from_wire(r.u8().unwrap()).unwrap();
        if op == Opcode::CallFn {
            out.push((r.u32().unwrap(), r.u16().unwrap()));
        } else {
            for operand in op.operands() {
                match operand {
                    Operand::U8 | Operand::Enum(_) => {
                        r.u8().unwrap();
                    }
                    Operand::U16 => {
                        r.u16().unwrap();
                    }
                    Operand::U32 | Operand::Str | Operand::Idx(_) => {
                        r.u32().unwrap();
                    }
                    Operand::F64 => {
                        r.f64().unwrap();
                    }
                }
            }
        }
    }
    out
}

/// Verify that every byte of the code pool is covered by at least one range
/// visited by `plan.each_shared`.
fn assert_no_unnamed_pool_bytes(plan: &Plan) {
    let pool = plan.wire_code_pool();
    let mut covered = vec![false; pool.len()];
    let mut ranges = Vec::new();
    plan.each_shared(&mut |c| ranges.push(c));
    for c in ranges {
        let slice = plan.shared(c);
        let offset = slice.as_ptr() as usize - pool.as_ptr() as usize;
        for byte in &mut covered[offset..offset + slice.len()] {
            *byte = true;
        }
    }
    assert!(
        covered.iter().all(|&b| b),
        "unnamed pool bytes left after finish: {} of {} uncovered",
        covered.iter().filter(|&&b| !b).count(),
        pool.len()
    );
}

#[test]
fn fns_round_trip_accessors_structure_and_each_code_vs_each_shared() {
    let mut b = PlanBuilder::new(0xdead_beef, 0x1234);
    let num = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let hello = b.str("hello");
    let mut f0_asm = Asm::new();
    f0_asm.str(hello);
    let f0 = b.fn_row(0, true, &f0_asm.finish());
    let f1 = b.fn_row(1, true, &call_bytes(f0, 0));
    let root = call_code(&mut b, f1, 0);
    b.derive("greeting", str_ty, root);
    let seven = b.constant(&Value::Number(7.0));
    let _other = b.derive("plain", num, seven);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 2);
    assert_eq!(plan.fn_row(f0).arity, 0);
    assert!(plan.fn_row(f0).value);
    assert_eq!(plan.fn_row(f1).arity, 1);
    assert_eq!(
        call_targets(plan.shared(plan.fn_row(f1).body)),
        vec![(0, 0)]
    );

    let mut roots = Vec::new();
    plan.each_code(&mut |c| roots.push(c));
    let mut shared = Vec::new();
    plan.each_shared(&mut |c| shared.push(c));
    assert_eq!(roots.len(), 2, "each_code skips fns");
    assert_eq!(shared.len(), 4, "each_shared visits roots and fns");
    assert_eq!(&shared[..2], &roots[..]);
    assert_eq!(&shared[2..], &[plan.fn_row(f0).body, plan.fn_row(f1).body]);

    let bytes = plan.encode();
    let decoded = Plan::decode(&bytes).unwrap();
    assert_eq!(decoded, plan);
    assert_eq!(decoded.encode(), bytes);
    let static_decoded = Plan::decode_static(bytes.clone().leak()).unwrap();
    assert_eq!(static_decoded, plan);
    assert_eq!(decoded.structure(), plan.structure());
    assert_no_unnamed_pool_bytes(&plan);
}

#[test]
fn equal_bytes_with_different_arity_intern_to_two_rows_and_from_plan_rebuilds_map() {
    let body = num_bytes(100.0);
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f = b.fn_row(1, true, &body);
    let g = b.fn_row(2, true, &body);
    let f_again = b.fn_row(1, true, &body);
    assert_ne!(f, g, "different arity produces distinct rows");
    assert_eq!(f, f_again, "same (arity, value, bytes) reuses the row");
    let mut root = Asm::new();
    root.call_fn(f, 0).call_fn(g, 0).simple(Opcode::Add);
    let root = b.code(root);
    b.derive("sum", num, root);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 2);
    assert_eq!(plan.fn_row(f).arity, 1);
    assert_eq!(plan.fn_row(g).arity, 2);
    assert_eq!(
        plan.fn_row(f).body,
        plan.fn_row(g).body,
        "rows with equal bytes share one code range"
    );

    // `from_plan` rebuilds the interning maps for both bytes and rows.
    let mut resumed = PlanBuilder::from_plan(plan.clone());
    assert_eq!(resumed.fn_row(1, true, &body), f);
    assert_eq!(resumed.fn_row(2, true, &body), g);
    let h = resumed.fn_row(3, true, &body);
    assert_eq!(h, FnsId(2));
    let call_h = call_code(&mut resumed, h, 0);
    resumed.derive("third", num, call_h);
    let resumed_plan = resumed.finish().unwrap();
    assert_eq!(resumed_plan.fn_count(), 3);
    assert_eq!(resumed_plan.fn_row(h).body, resumed_plan.fn_row(f).body);
}

#[test]
fn declare_fn_emits_only_called_rows_in_lowering_order_and_omits_uncalled() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let _dead0 = b.declare_fn(0, true, |_| num_bytes(10.0));
    let live1 = b.declare_fn(1, true, |_| num_bytes(20.0));
    let _dead2 = b.declare_fn(0, true, |_| num_bytes(30.0));
    let live3 = b.declare_fn(2, true, move |b| {
        let id = b.emit_fn(live1);
        call_bytes(id, 3)
    });
    // Emit on first call: `live1` lands at row 0, `live3` at row 1.
    let live3_id = b.emit_fn(live3);
    let shared_root = call_code(&mut b, live3_id, 4);
    b.derive("first", num, shared_root);
    b.derive("second", num, shared_root);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 2);
    assert_eq!(plan.fn_row(FnsId(0)).arity, 1);
    assert_eq!(plan.shared(plan.fn_row(FnsId(0)).body), num_bytes(20.0));
    assert_eq!(plan.fn_row(FnsId(1)).arity, 2);
    assert_eq!(
        call_targets(plan.shared(plan.fn_row(FnsId(1)).body)),
        vec![(0, 3)]
    );
    assert_eq!(
        call_targets(plan.shared(plan.derives[0].body)),
        vec![(1, 4)]
    );
    assert_eq!(plan.derives[0].body, plan.derives[1].body);
    assert_no_unnamed_pool_bytes(&plan);
    assert_eq!(Plan::decode(&plan.encode()).unwrap(), plan);

    // Declaring an uncalled function leaves an empty fns table and matches
    // a plan built without the declaration byte-for-byte.
    let build_only = |with_uncalled: bool| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        if with_uncalled {
            let _dead = b.declare_fn(0, true, |_| num_bytes(99.0));
        }
        let c = b.constant(&Value::Number(1.0));
        b.derive("only", num, c);
        b.finish().unwrap()
    };
    let with_dead = build_only(true);
    let without_dead = build_only(false);
    assert_eq!(with_dead.fn_count(), 0);
    assert_eq!(with_dead, without_dead);
    assert_eq!(with_dead.encode(), without_dead.encode());
    assert_eq!(with_dead.structure(), without_dead.structure());
    assert_no_unnamed_pool_bytes(&with_dead);
    let round_tripped = Plan::decode(&with_dead.encode()).unwrap();
    assert_eq!(round_tripped, with_dead);

    // An uncalled function whose body references a theme token must never
    // touch `plan.strings` or turn a theme-only edit into a structural edit.
    let build_theme_with_dead_fn = |ink: &str, with_dead_fn: bool| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let str_ty = b.primitive(TypeKind::String);
        b.theme_entry("ink", "", ink);
        if with_dead_fn {
            let _dead = b.declare_fn(0, true, |b| {
                let dead_color = b.str("#123456ff");
                let mut dead = Asm::new();
                dead.str(dead_color);
                dead.finish()
            });
        }
        let kept = b.constant(&Value::str("#222222ff"));
        b.derive("border_color", str_ty, kept);
        b.finish().unwrap()
    };
    let same_as_dead = build_theme_with_dead_fn("#123456ff", true);
    let changed_theme = build_theme_with_dead_fn("#654321ff", true);
    let without_dead = build_theme_with_dead_fn("#654321ff", false);
    assert_eq!(same_as_dead.fn_count(), 0);
    assert_eq!(changed_theme.fn_count(), 0);
    assert!(!changed_theme.strings.iter().any(|s| s == "#123456ff"));
    assert_eq!(changed_theme, without_dead);
    assert_eq!(changed_theme.encode(), without_dead.encode());
    assert_eq!(same_as_dead.structure(), changed_theme.structure());
    assert_eq!(same_as_dead.structure(), without_dead.structure());
}

#[test]
fn item1_check_code_validates_call_fn_index_framing_and_return() {
    // Out-of-bounds CallFn when fns is empty.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let bad = call_code(&mut b, FnsId(0), 0);
    b.derive("d", num, bad);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "derives",
            row: 0,
            field: "body",
            error: CodeError::BadIndex {
                pc: 0,
                table: "fns",
                index: 0,
            },
        })
    );

    // Out-of-bounds CallFn inside an fns row.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &call_bytes(FnsId(5), 0));
    let root = call_code(&mut b, f0, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::BadIndex {
                pc: 0,
                table: "fns",
                index: 5,
            },
        })
    );

    // Truncated CallFn (missing the 2-byte base operand).
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &[Opcode::CallFn as u8, 0, 0, 0, 0]);
    let root = call_code(&mut b, f0, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::Truncated { pc: 0 },
        })
    );

    // Missing trailing Return in fns row.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &[Opcode::Unit as u8]);
    let root = call_code(&mut b, f0, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::NoReturn,
        })
    );

    // Neighbour that passes: well-framed CallFn to an existing row ending in Return.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &num_bytes(1.0));
    let root = call_code(&mut b, f0, 0);
    b.derive("d", num, root);
    assert!(b.finish().is_ok());
}

#[test]
fn item2_refuses_void_early_return_jump_past_return_and_non_callee_first_order() {
    // 2a: value == false is refused; neighbour value == true passes.
    for value in [false, true] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let f0 = b.fn_row(0, value, &num_bytes(1.0));
        let root = call_code(&mut b, f0, 0);
        b.derive("d", num, root);
        if value {
            assert!(b.finish().is_ok());
        } else {
            assert_eq!(b.finish(), Err(PlanError::FnValue { row: 0 }));
        }
    }

    // 2b: Return before the final instruction is refused; single trailing Return passes.
    let mut early = Asm::new();
    early.number(1.0).simple(Opcode::Return).number(2.0);
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &early.finish());
    let root = call_code(&mut b, f0, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::EarlyReturn { pc: 9 },
        })
    );

    // 2c: Jump targeting bytes.len() (past Return) is refused; targeting Return passes.
    // Layout: Bool (2) + JumpIfFalse (5) + Number (9) + Return (1) = 17 bytes; ret_pc = 16.
    let jump_body = |target: u32| -> Vec<u8> {
        let mut bytes = vec![Opcode::Bool as u8, 0, Opcode::JumpIfFalse as u8];
        bytes.extend_from_slice(&target.to_le_bytes());
        bytes.push(Opcode::Number as u8);
        bytes.extend_from_slice(&1.0f64.to_le_bytes());
        bytes.push(Opcode::Return as u8);
        bytes
    };
    for (target, ok) in [(16u32, true), (17u32, false)] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let f0 = b.fn_row(0, true, &jump_body(target));
        let root = call_code(&mut b, f0, 0);
        b.derive("d", num, root);
        if ok {
            let p = b.finish().unwrap();
            assert_eq!(Plan::decode(&p.encode()).unwrap(), p);
        } else {
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "fns",
                    row: 0,
                    field: "body",
                    error: CodeError::BadJump { pc: 2, target: 17 },
                })
            );
        }
    }

    // 2c (callback): Map targeting bytes.len() is refused; targeting Return passes.
    // Layout: List(0) (5) + Map(target) (5) + LoadLocal(0) (3) + Return (1) = 14 bytes; ret_pc = 13.
    let map_body = |target: u32| -> Vec<u8> {
        let mut bytes = vec![Opcode::List as u8];
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.push(Opcode::Map as u8);
        bytes.extend_from_slice(&target.to_le_bytes());
        bytes.push(Opcode::LoadLocal as u8);
        bytes.extend_from_slice(&0u16.to_le_bytes());
        bytes.push(Opcode::Return as u8);
        bytes
    };
    for (target, ok) in [(13u32, true), (14u32, false)] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let f0 = b.fn_row(0, true, &map_body(target));
        let root = call_code(&mut b, f0, 0);
        b.derive("d", num, root);
        if ok {
            assert!(b.finish().is_ok());
        } else {
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "fns",
                    row: 0,
                    field: "body",
                    error: CodeError::BadJump { pc: 5, target: 14 },
                })
            );
        }
    }

    // 2d: self-call (g == k) and forward call (g > k) are refused with BadCode
    // naming fns/row/body and the failing CallFn's byte offset; g < k passes.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut self_asm = Asm::new();
    self_asm
        .number(1.0)
        .simple(Opcode::Pop)
        .call_fn(FnsId(0), 0); // pc 10
    let self_fn = b.fn_row(0, true, &self_asm.finish());
    let root = call_code(&mut b, self_fn, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::FnOrder { pc: 10, callee: 0 },
        })
    );

    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut fwd_asm = Asm::new();
    fwd_asm.number(1.0).simple(Opcode::Pop).call_fn(FnsId(1), 0); // pc 10
    let fwd = b.fn_row(0, true, &fwd_asm.finish());
    let _later = b.fn_row(0, true, &num_bytes(1.0));
    let root = call_code(&mut b, fwd, 0);
    b.derive("d", num, root);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "fns",
            row: 0,
            field: "body",
            error: CodeError::FnOrder { pc: 10, callee: 1 },
        })
    );

    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let leaf = b.fn_row(0, true, &num_bytes(1.0));
    let caller = b.fn_row(0, true, &call_bytes(leaf, 0));
    let root = call_code(&mut b, caller, 0);
    b.derive("d", num, root);
    assert!(b.finish().is_ok());
}

#[test]
fn item3_fold_bounds_entries_depth_and_reach_with_passing_neighbours() {
    // Entries: binary DAG f0..f15 gives entries(f15) = 2^16 - 1 = 65,535.
    // f16 calling f15 once has 65,536 (passes); calling f15 + f0 has 65,537 (refused).
    assert_eq!(MAX_FN_ENTRIES, 65_536);
    for extra_leaf in [false, true] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let f0 = b.fn_row(0, true, &num_bytes(1.0));
        let mut prev = f0;
        for _ in 1..=15 {
            let mut a = Asm::new();
            a.call_fn(prev, 0).call_fn(prev, 0).simple(Opcode::Add);
            prev = b.fn_row(0, true, &a.finish());
        }
        let mut top = Asm::new();
        top.call_fn(prev, 0);
        if extra_leaf {
            top.call_fn(f0, 0).simple(Opcode::Add);
        }
        let f16 = b.fn_row(0, true, &top.finish());
        let root = call_code(&mut b, f16, 0);
        b.derive("d", num, root);
        if extra_leaf {
            // `top.call_fn(prev, 0)` occupies bytes 0..7, so the overflowing
            // `call_fn(f0, 0)` sits at pc 7.
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "fns",
                    row: 16,
                    field: "body",
                    error: CodeError::FnEntries { pc: 7 },
                })
            );
        } else {
            let p = b.finish().unwrap();
            assert_eq!(Plan::decode(&p.encode()).unwrap(), p);
        }
    }

    // Depth: chain of 33 rows (depth 33) passes; chain of 34 rows (depth 34)
    // is refused at the overflowing CallFn's nonzero byte offset (pc 10).
    assert_eq!(MAX_FN_DEPTH, 33);
    for len in [33usize, 34usize] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let mut prev = b.fn_row(0, true, &num_bytes(1.0));
        for i in 1..len {
            let mut a = Asm::new();
            if i + 1 == len {
                a.number(1.0).simple(Opcode::Pop);
            }
            a.call_fn(prev, 0);
            prev = b.fn_row(0, true, &a.finish());
        }
        let root = call_code(&mut b, prev, 0);
        b.derive("d", num, root);
        if len == 33 {
            let p = b.finish().unwrap();
            assert_eq!(Plan::decode(&p.encode()).unwrap(), p);
        } else {
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "fns",
                    row: 33,
                    field: "body",
                    error: CodeError::FnDepth { pc: 10 },
                })
            );
        }
    }

    // Reach inside an fns row (direct and transitive): base + reach <= u16::MAX.
    for (outer_base, ok) in [(u16::MAX - 6, true), (u16::MAX - 5, false)] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let mut leaf = Asm::new();
        leaf.load_local(1); // reach(f0) = 1
        let f0 = b.fn_row(2, true, &leaf.finish());
        let f1 = b.fn_row(2, true, &call_bytes(f0, 5)); // reach(f1) = 6
        let mut f2_asm = Asm::new();
        f2_asm
            .number(1.0)
            .simple(Opcode::Pop)
            .call_fn(f1, outer_base); // pc 10
        let f2 = b.fn_row(2, true, &f2_asm.finish());
        let root = call_code(&mut b, f2, 0);
        b.derive("d", num, root);
        if ok {
            let p = b.finish().unwrap();
            assert_eq!(Plan::decode(&p.encode()).unwrap(), p);
        } else {
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "fns",
                    row: 2,
                    field: "body",
                    error: CodeError::LocalOverflow { pc: 10 },
                })
            );
        }
    }
}

#[test]
fn item4_roots_check_reach_single_expanded_length_and_total_expanded_length() {
    // Root reach test: f0 reads local 1, f1 calls f0 with base 2 -> reach(f1) = 3.
    for (root_base, ok) in [(u16::MAX - 3, true), (u16::MAX - 2, false)] {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let mut leaf = Asm::new();
        leaf.load_local(1);
        let f0 = b.fn_row(2, true, &leaf.finish());
        let f1 = b.fn_row(2, true, &call_bytes(f0, 2));
        let root = call_code(&mut b, f1, root_base);
        b.derive("d", num, root);
        if ok {
            let p = b.finish().unwrap();
            assert_eq!(Plan::decode(&p.encode()).unwrap(), p);
        } else {
            assert_eq!(
                b.finish(),
                Err(PlanError::BadCode {
                    table: "derives",
                    row: 0,
                    field: "body",
                    error: CodeError::LocalOverflow { pc: 0 },
                })
            );
        }
    }

    // Root overflow in a non-derive table (bindings row 1, field expr, non-zero pc)
    // and in an action body report their owning table, row, field, and pc.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut leaf = Asm::new();
    leaf.load_local(1);
    let f0 = b.fn_row(2, true, &leaf.finish());
    let ok_call = call_code(&mut b, f0, 0);
    let mut bad_expr = Asm::new();
    bad_expr
        .number(1.0)
        .simple(Opcode::Pop)
        .call_fn(f0, u16::MAX); // pc 10
    let bad_code = b.code(bad_expr);
    let b0 = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 0,
        expr: ok_call,
        written: false,
    };
    let b1 = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 1,
        expr: bad_code,
        written: false,
    };
    b.node(0, None, None, 0, &[b0, b1], &[], None);
    let _ = num;
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 1,
            field: "expr",
            error: CodeError::LocalOverflow { pc: 10 },
        })
    );

    let mut b = PlanBuilder::new(0, 0);
    let mut leaf = Asm::new();
    leaf.load_local(1);
    let f0 = b.fn_row(2, true, &leaf.finish());
    let bad_action = call_code(&mut b, f0, u16::MAX);
    b.action("a", &[], &[], bad_action);
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "actions",
            row: 0,
            field: "body",
            error: CodeError::LocalOverflow { pc: 0 },
        })
    );

    // Build a 64 MiB expanded helper f11 (2048 leaves * 32 KiB = 67,108,864 B, entries = 4,095).
    let build_big = |calls_per_root: &[usize]| -> Result<Plan, PlanError> {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let mut leaf = vec![Opcode::Unit as u8; 32 * 1024];
        leaf.push(Opcode::Return as u8);
        let mut prev = b.fn_row(0, true, &leaf);
        for _ in 1..=11 {
            let mut a = Asm::new();
            a.call_fn(prev, 0).call_fn(prev, 0);
            prev = b.fn_row(0, true, &a.finish());
        }
        for (idx, &calls) in calls_per_root.iter().enumerate() {
            let mut a = Asm::new();
            for _ in 0..calls {
                a.call_fn(prev, 0);
            }
            let code = b.code(a);
            b.derive(&format!("d{idx}"), num, code);
        }
        b.finish()
    };

    // Single root: 63 * 64 MiB + 1 <= u32::MAX passes; the 64th call (at pc 441)
    // crosses u32::MAX and reports its owning table, row, field, and pc.
    assert!(build_big(&[63]).is_ok());
    assert_eq!(
        build_big(&[64]),
        Err(PlanError::BadCode {
            table: "derives",
            row: 0,
            field: "body",
            error: CodeError::ExpandedOverflow { pc: 441 },
        })
    );

    // Non-CallFn overflow (trailing Return): binary-decomposed helpers reach
    // 2^32 - 4096 bytes, then (4094 + tail_units) Units + 1 Return land at
    // u32::MAX (passes) or u32::MAX + 1 on the trailing Return at pc 4634.
    let build_return_boundary = |tail_units: usize| -> Result<Plan, PlanError> {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let mut big = vec![Opcode::Unit as u8; 32 * 1024];
        big.push(Opcode::Return as u8);
        let mut p32k = b.fn_row(0, true, &big);
        let mut big_pows = vec![p32k]; // 2^15 .. 2^26
        for _ in 1..=11 {
            let mut a = Asm::new();
            a.call_fn(p32k, 0).call_fn(p32k, 0);
            p32k = b.fn_row(0, true, &a.finish());
            big_pows.push(p32k);
        }
        let mut mid = vec![Opcode::Unit as u8; 4 * 1024];
        mid.push(Opcode::Return as u8);
        let p4k = b.fn_row(0, true, &mid);
        let mut a8k = Asm::new();
        a8k.call_fn(p4k, 0).call_fn(p4k, 0);
        let p8k = b.fn_row(0, true, &a8k.finish());
        let mut a16k = Asm::new();
        a16k.call_fn(p8k, 0).call_fn(p8k, 0);
        let p16k = b.fn_row(0, true, &a16k.finish());

        let mut root = Asm::new();
        for _ in 0..63 {
            root.call_fn(big_pows[11], 0);
        }
        for &p in big_pows[..11].iter().rev() {
            root.call_fn(p, 0);
        }
        root.call_fn(p16k, 0).call_fn(p8k, 0).call_fn(p4k, 0);
        for _ in 0..(4094 + tail_units) {
            root.simple(Opcode::Unit);
        }
        let code = b.code(root);
        b.derive("exact", num, code);
        b.finish()
    };
    assert!(build_return_boundary(0).is_ok());
    // 77 calls (77 * 7 = 539 B) + 4095 Units = trailing Return at pc 4634.
    assert_eq!(
        build_return_boundary(1),
        Err(PlanError::BadCode {
            table: "derives",
            row: 0,
            field: "body",
            error: CodeError::ExpandedOverflow { pc: 4634 },
        })
    );

    // Non-derive root (bindings row 1, field expr) crossing u32::MAX reports its own location,
    // and aggregate overflow across roots names the crossing binding row.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut leaf = vec![Opcode::Unit as u8; 32 * 1024];
    leaf.push(Opcode::Return as u8);
    let mut f11 = b.fn_row(0, true, &leaf);
    for _ in 1..=11 {
        let mut a = Asm::new();
        a.call_fn(f11, 0).call_fn(f11, 0);
        f11 = b.fn_row(0, true, &a.finish());
    }
    let mut a1 = Asm::new();
    a1.call_fn(f11, 0);
    let one_call = b.code(a1);
    let mut a64 = Asm::new();
    for _ in 0..64 {
        a64.call_fn(f11, 0);
    }
    let overflow_calls = b.code(a64);
    let b0 = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 0,
        expr: one_call,
        written: false,
    };
    let b1 = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 1,
        expr: overflow_calls,
        written: false,
    };
    b.node(0, None, None, 0, &[b0, b1], &[], None);
    let _ = num;
    assert_eq!(
        b.finish(),
        Err(PlanError::BadCode {
            table: "bindings",
            row: 1,
            field: "expr",
            error: CodeError::ExpandedOverflow { pc: 441 },
        })
    );

    // Sum across multiple roots: each root <= u32::MAX (32 * 64 MiB + 1 = 2 GiB + 1),
    // sum = 4 GiB + 2 > u32::MAX names the crossing root; 31 + 32 passes.
    assert!(build_big(&[31, 32]).is_ok());
    assert_eq!(
        build_big(&[32, 32]),
        Err(PlanError::FnExpandedSize {
            table: "derives",
            row: 1,
            field: "body",
        })
    );

    // Aggregate overflow crossed by a binding after a derive names the binding.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut leaf = vec![Opcode::Unit as u8; 32 * 1024];
    leaf.push(Opcode::Return as u8);
    let mut f11 = b.fn_row(0, true, &leaf);
    for _ in 1..=11 {
        let mut a = Asm::new();
        a.call_fn(f11, 0).call_fn(f11, 0);
        f11 = b.fn_row(0, true, &a.finish());
    }
    let mut half = Asm::new();
    for _ in 0..32 {
        half.call_fn(f11, 0);
    }
    let half_code = b.code(half);
    b.derive("d0", num, half_code);
    let bind = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 0,
        expr: half_code,
        written: false,
    };
    b.node(0, None, None, 0, &[bind], &[], None);
    assert_eq!(
        b.finish(),
        Err(PlanError::FnExpandedSize {
            table: "bindings",
            row: 0,
            field: "expr",
        })
    );
}

#[test]
fn item5_refuses_unreached_fns_rows_directly_and_transitively() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &num_bytes(1.0));
    let f1 = b.fn_row(0, true, &call_bytes(f0, 0));
    let caller = call_code(&mut b, f1, 0);
    let plain = b.constant(&Value::Number(2.0));
    b.derive("d", num, caller);
    b.derive("keep_plain", num, plain);
    let valid = b.finish().unwrap();
    assert_eq!(valid.fn_count(), 2);
    assert!(valid.validate().is_ok());

    // Disconnect the only root call: neither f0 nor f1 is reached from any root.
    let mut unreached = valid.clone();
    unreached.derives[0].body = plain;
    assert_eq!(unreached.validate(), Err(PlanError::FnUnreached { row: 0 }));
    assert_eq!(
        Plan::decode(&unreached.encode()),
        Err(PlanError::FnUnreached { row: 0 })
    );

    // Direct `fn_row` emission with no calling root is refused by `finish()`.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let _uncalled = b.fn_row(0, true, &num_bytes(1.0));
    let one = b.constant(&Value::Number(1.0));
    b.derive("d", num, one);
    assert_eq!(b.finish(), Err(PlanError::FnUnreached { row: 0 }));

    // Reopening a plan and detaching the only caller also refuses with FnUnreached.
    let mut resumed = PlanBuilder::from_plan(valid);
    let repl = resumed.constant(&Value::Number(3.0));
    resumed.set_derive_body(DerivesId(0), repl);
    assert_eq!(resumed.finish(), Err(PlanError::FnUnreached { row: 0 }));
}

#[test]
fn item6_validate_unsettled_refuses_derive_calling_fn_that_loads_same_or_later_unsettled_derive() {
    // Helper: build three derives (0, 1, 2) where derive `caller_idx` calls f1 -> f0 -> LoadDerive(target).
    let build =
        |caller_idx: usize, target: u32, target_unsettled: bool| -> Result<Plan, PlanError> {
            let mut b = PlanBuilder::new(0, 0);
            let num = b.primitive(TypeKind::Number);
            let mut load = Asm::new();
            load.load_derive(DerivesId(target));
            let f0 = b.fn_row(0, true, &load.finish());
            let f1 = b.fn_row(0, true, &call_bytes(f0, 0));
            let call = call_code(&mut b, f1, 0);
            let one = b.constant(&Value::Number(1.0));
            let d0 = b.derive("d0", num, if caller_idx == 0 { call } else { one });
            let d1 = b.derive("d1", num, if caller_idx == 1 { call } else { one });
            let d2 = b.derive("d2", num, if caller_idx == 2 { call } else { one });
            for (i, d) in [d0, d1, d2].into_iter().enumerate() {
                if i as u32 != target || target_unsettled {
                    b.set_derive_unsettled(d, None);
                }
            }
            b.finish()
        };

    // Unsettled derive 1 -> f1 -> f0 -> unsettled derive 1 (self cycle through fn).
    assert_eq!(
        build(1, 1, true),
        Err(PlanError::DeriveOrder {
            row: 1,
            dependency: 1,
        })
    );
    // Unsettled derive 0 -> f1 -> f0 -> unsettled derive 2 (forward unsettled load through fn).
    assert_eq!(
        build(0, 2, true),
        Err(PlanError::DeriveOrder {
            row: 0,
            dependency: 2,
        })
    );
    // Passing neighbour: unsettled derive 2 -> f1 -> f0 -> unsettled derive 1 (1 < 2).
    let ok_earlier = build(2, 1, true).unwrap();
    assert_eq!(Plan::decode(&ok_earlier.encode()).unwrap(), ok_earlier);

    // Passing neighbour: unsettled derive 0 -> f1 -> f0 -> SETTLED derive 2 (not unsettled).
    let ok_settled = build(0, 2, false).unwrap();
    assert_eq!(Plan::decode(&ok_settled.encode()).unwrap(), ok_settled);

    // Also confirm Plan::decode refuses an encoded DeriveOrder through fn.
    let mut bad = ok_earlier;
    bad.derives[0].body = bad.derives[2].body; // unsettled derive 0 now calls f1 -> f0 -> unsettled derive 1
    assert_eq!(
        Plan::decode(&bad.encode()),
        Err(PlanError::DeriveOrder {
            row: 0,
            dependency: 1,
        })
    );
}

#[test]
fn handles_stay_stable_and_fn_row_body_is_readable_before_finish() {
    // Pre-finish handles stay valid through `finish()` and `b.plan().fn_row(id)`
    // is readable immediately after `fn_row` or `emit_fn`.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &num_bytes(5.0));
    assert_eq!(b.plan().shared(b.plan().fn_row(f0).body), num_bytes(5.0));
    let attached = call_code(&mut b, f0, 0);
    let unattached = b.constant(&Value::Number(42.0));
    b.derive("d", num, attached);
    let plan = b.finish().unwrap();
    assert_eq!(plan.derives[0].body, attached);
    assert_eq!(call_targets(plan.shared(attached)), vec![(0, 0)]);
    assert_eq!(plan.code(unattached), num_bytes(42.0));

    // When a newly emitted `fns` row matches an earlier root body, both share
    // one pool range with no unnamed bytes.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.declare_fn(0, true, |_| num_bytes(20.0));
    let f1 = b.declare_fn(0, true, move |b| {
        let id0 = b.emit_fn(f0);
        call_bytes(id0, 0)
    });
    let id0 = b.emit_fn(f0);
    let r1 = call_code(&mut b, id0, 0);
    let id1 = b.emit_fn(f1);
    let r2 = call_code(&mut b, id1, 0);
    b.derive("d1", num, r1);
    b.derive("d2", num, r2);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 2);
    assert_eq!(plan.fn_row(FnsId(1)).body, plan.derives[0].body);
    assert_eq!(
        call_targets(plan.shared(plan.derives[0].body)),
        vec![(0, 0)]
    );
    assert_eq!(
        call_targets(plan.shared(plan.derives[1].body)),
        vec![(1, 0)]
    );
    assert_no_unnamed_pool_bytes(&plan);
    assert_eq!(Plan::decode(&plan.encode()).unwrap(), plan);

    // Reopen a static-decoded plan with a lent `bindings` table: declaring an
    // uncalled function leaves it byte-identical, and emitting a new called
    // function preserves existing lent bindings.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let live = b.fn_row(0, true, &num_bytes(2.0));
    let call_live = call_code(&mut b, live, 0);
    let binding = exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Prop,
        id: 0,
        expr: call_live,
        written: false,
    };
    b.node(0, None, None, 0, &[binding], &[], None);
    let wire = b.finish().unwrap().encode();
    let lent = Plan::decode_static(wire.clone().leak()).unwrap();
    assert!(lent.bindings.is_lent());

    let mut reopened = PlanBuilder::from_plan(lent.clone());
    let _uncalled = reopened.declare_fn(0, true, |_| num_bytes(99.0));
    let untouched = reopened.finish().unwrap();
    assert_eq!(untouched.encode(), wire);
    assert_eq!(untouched, lent);

    let mut extended = PlanBuilder::from_plan(lent);
    let added = extended.declare_fn(1, true, |_| num_bytes(3.0));
    let added_id = extended.emit_fn(added);
    let call_added = call_code(&mut extended, added_id, 0);
    extended.derive("added", num, call_added);
    let out = extended.finish().unwrap();
    assert_eq!(out.fn_count(), 2);
    assert_eq!(out.shared(out.fn_row(FnsId(0)).body), num_bytes(2.0));
    assert_eq!(out.shared(out.fn_row(FnsId(1)).body), num_bytes(3.0));
    assert_eq!(
        call_targets(out.shared(out.bindings.get(0).unwrap().expr)),
        vec![(0, 0)]
    );
    assert_no_unnamed_pool_bytes(&out);
    assert_eq!(Plan::decode(&out.encode()).unwrap(), out);
}

#[test]
fn from_plan_seeds_body_index_from_existing_roots() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let c12 = b.constant(&Value::Number(12.0));
    b.derive("twelve", num, c12);
    let decoded = Plan::decode(&b.finish().unwrap().encode()).unwrap();
    let root_len = decoded.wire_code_pool().len();
    assert_eq!(root_len, num_bytes(12.0).len());

    // Resuming the decoded plan and adding a fn with identical bytes must reuse
    // the existing root body instead of appending a second copy.
    let mut resumed = PlanBuilder::from_plan(decoded);
    let f0 = resumed.fn_row(0, true, &num_bytes(12.0));
    let call = call_code(&mut resumed, f0, 0);
    resumed.derive("caller", num, call);
    let plan = resumed.finish().unwrap();

    assert_eq!(plan.fn_row(f0).body, plan.derives[0].body);
    assert_eq!(
        plan.wire_code_pool().len(),
        root_len + call_bytes(f0, 0).len()
    );
    assert_no_unnamed_pool_bytes(&plan);

    // Resuming a plan that has an unattached body and declaring an uncalled
    // function leaves the plan byte-identical.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let attached = b.constant(&Value::Number(1.0));
    let _unattached = b.constant(&Value::Number(2.0));
    b.derive("attached", num, attached);
    let with_unattached = b.finish().unwrap();
    let mut resumed = PlanBuilder::from_plan(with_unattached.clone());
    let _uncalled = resumed.declare_fn(0, true, |_| num_bytes(99.0));
    let after = resumed.finish().unwrap();
    assert_eq!(after, with_unattached);
    assert_eq!(after.encode(), with_unattached.encode());
}

#[test]
fn empty_fns_allows_shared_body_across_4096_derives() {
    // 1,048,580-byte body shared by 4,096 derives (1.08 MiB wire plan, empty `fns`):
    // `origin/main` decodes it because no `CallFn` expands the shared pool bytes.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut body = Asm::new();
    for _ in 0..116_508 {
        body.number(0.0);
    }
    for _ in 0..7 {
        body.simple(Opcode::Unit);
    }
    let big = b.code(body);
    assert_eq!(big.wire_len(), 1_048_580);
    b.derive("r", num, big);
    let base = b.finish().unwrap();
    assert_eq!(base.fn_count(), 0);

    for count in [4095usize, 4096usize] {
        let mut plan = base.clone();
        plan.derives.resize(count, base.derives[0].clone());
        assert!(plan.validate_semantics().is_ok());
        assert!(plan.validate().is_ok());
        assert_eq!(Plan::decode(&plan.encode()).unwrap().derives.len(), count);
    }
}

#[test]
fn shared_body_across_different_arity_rows_validates_per_row_value_and_reachability() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let f0 = b.fn_row(0, true, &num_bytes(1.0));
    let f1 = b.fn_row(0, true, &num_bytes(2.0));
    let mut body_asm = Asm::new();
    for _ in 0..10 {
        body_asm.call_fn(f0, 0).call_fn(f1, 0).simple(Opcode::Add);
    }
    let shared_body = body_asm.finish();
    let mut ids = Vec::new();
    for arity in 0..64u16 {
        ids.push(b.fn_row(arity, true, &shared_body));
    }
    let mut root = Asm::new();
    for &id in &ids {
        root.call_fn(id, 0);
    }
    let root_code = b.code(root);
    b.derive("all", num, root_code);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 66);
    for &id in &ids {
        assert_eq!(plan.fn_row(id).body, plan.fn_row(ids[0]).body);
    }
    let decoded = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(decoded, plan);

    // Dropping the root call to one shared-body row still reports FnUnreached for that row.
    let mut partial = PlanBuilder::new(0, 0);
    let num = partial.primitive(TypeKind::Number);
    let leaf = partial.fn_row(0, true, &num_bytes(1.0));
    let a = partial.fn_row(1, true, &call_bytes(leaf, 0));
    let b_row = partial.fn_row(2, true, &call_bytes(leaf, 0));
    let call_a = call_code(&mut partial, a, 0);
    let call_b = call_code(&mut partial, b_row, 0);
    partial.derive("da", num, call_a);
    partial.derive("db", num, call_b);
    let mut unreached = partial.finish().unwrap();
    unreached.derives[0].body = unreached.derives[1].body;
    assert_eq!(unreached.validate(), Err(PlanError::FnUnreached { row: 1 }));

    // A second row sharing the same valid body with value == false is still refused.
    let mut void_b = PlanBuilder::new(0, 0);
    let num = void_b.primitive(TypeKind::Number);
    let ok_row = void_b.fn_row(1, true, &num_bytes(1.0));
    let bad_row = void_b.fn_row(2, false, &num_bytes(1.0));
    let mut root = Asm::new();
    root.call_fn(ok_row, 0).call_fn(bad_row, 0);
    let root_code = void_b.code(root);
    void_b.derive("d", num, root_code);
    assert_eq!(void_b.finish(), Err(PlanError::FnValue { row: 1 }));
}

#[test]
fn uncalled_declared_fn_on_68_overlapping_one_megabyte_suffixes_leaves_pool_byte_identical() {
    // 68 roots sharing suffixes of a 1,000,009-byte pool stay untouched and
    // byte-identical when an uncalled function is declared on a reopened plan.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut big = Asm::new();
    for _ in 0..111_112 {
        big.number(0.0);
    }
    let full = b.code(big);
    let full_len = full.wire_len() as u32;
    assert_eq!(full_len, 1_000_009);
    for i in 0..68u32 {
        b.derive(&format!("s{i}"), num, full);
    }
    let mut wire = b.finish().unwrap().encode();

    // Patch each derive's (body.offset, body.len) on the wire to suffix `i * 9..full_len`.
    // Each DerivesRow is (name: u32, ty: u32, offset: u32, len: u32, owner: u32, unsettled: u8, cached: u8).
    let mut pattern = Vec::with_capacity(18);
    pattern.extend_from_slice(&0u32.to_le_bytes()); // ty = TypesId(0)
    pattern.extend_from_slice(&0u32.to_le_bytes()); // body.offset = 0
    pattern.extend_from_slice(&full_len.to_le_bytes()); // body.len = 1_000_009
    pattern.extend_from_slice(&u32::MAX.to_le_bytes()); // owner = None
    pattern.push(0u8); // unsettled = false
    pattern.push(0u8); // cached = false
    let mut patched = 0u32;
    let mut pos = 0usize;
    while pos + pattern.len() <= wire.len() {
        if wire[pos..pos + pattern.len()] == pattern[..] {
            let skip = patched * 9;
            let len = full_len - skip;
            wire[pos + 4..pos + 8].copy_from_slice(&skip.to_le_bytes());
            wire[pos + 8..pos + 12].copy_from_slice(&len.to_le_bytes());
            patched += 1;
            pos += 22;
        } else {
            pos += 1;
        }
    }
    assert_eq!(patched, 68);

    let decoded = Plan::decode(&wire).unwrap();
    assert_eq!(decoded.wire_code_pool().len(), full_len as usize);

    let mut reopened = PlanBuilder::from_plan(decoded.clone());
    let _uncalled = reopened.declare_fn(0, true, |_| num_bytes(99.0));
    let finished = reopened.finish().unwrap();
    assert_eq!(finished.fn_count(), 0);
    assert_eq!(finished.wire_code_pool().len(), full_len as usize);
    assert_eq!(finished, decoded);
    assert_eq!(finished.encode(), wire);
    assert_eq!(finished.structure(), decoded.structure());
    assert_no_unnamed_pool_bytes(&finished);
}

#[test]
fn str_in_fns_body_sharing_theme_value_is_retained_in_structure() {
    let build_fn_str = |body_color: &str, theme_color: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let str_ty = b.primitive(TypeKind::String);
        let color_id = b.str(body_color);
        b.theme_entry("ink", "", theme_color);
        let mut fn_asm = Asm::new();
        fn_asm.str(color_id);
        let f0 = b.fn_row(0, true, &fn_asm.finish());
        let root = call_code(&mut b, f0, 0);
        b.derive("d", str_ty, root);
        b.finish().unwrap()
    };
    assert_ne!(
        build_fn_str("#111111", "#111111").structure(),
        build_fn_str("#222222", "#222222").structure(),
        "Str inside an fns body sharing a theme value must not be stripped"
    );
    assert_eq!(
        build_fn_str("hello", "#111111").structure(),
        build_fn_str("hello", "#222222").structure(),
        "theme-only edit unrelated to the fns body keeps equal structure"
    );
}

#[test]
fn structure_keeps_discarded_color_edits_live() {
    // Discarded literal constant in the code pool + design-only theme edit must
    // keep equal structure() (round-7 regression).
    let build_color = |ink: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let str_ty = b.primitive(TypeKind::String);
        b.theme_entry("ink", "", ink);
        let _discarded = b.constant(&Value::str("#123456ff"));
        let kept = b.constant(&Value::str("#222222ff"));
        b.derive("border_color", str_ty, kept);
        b.finish().unwrap()
    };
    assert_eq!(
        build_color("#123456ff").structure(),
        build_color("#654321ff").structure(),
        "changing a theme token away from a discarded pool string keeps structure equal"
    );
}

#[test]
fn reachability_propagates_shared_body_callees_once_across_16384_rows() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut leaves = Vec::with_capacity(4095);
    let leaf_bytes = num_bytes(1.0);
    for arity in 0..4095u16 {
        leaves.push(b.fn_row(arity, true, &leaf_bytes));
    }
    let mut shared_asm = Asm::new();
    for &leaf in &leaves {
        shared_asm.call_fn(leaf, 0);
    }
    let shared_bytes = shared_asm.finish();
    let mut root_asm = Asm::new();
    for arity in 0..16384u16 {
        let id = b.fn_row(arity, true, &shared_bytes);
        root_asm.call_fn(id, 0);
    }
    let root_code = b.code(root_asm);
    b.derive("all", num, root_code);
    let plan = b.finish().unwrap();
    let wire = plan.encode();
    let decoded = Plan::decode(&wire).unwrap();
    assert_eq!(decoded.fn_count(), 4095 + 16384);

    // Dropping the root call to one shared-body row still reports FnUnreached for that row
    // even when other rows sharing the exact same body are reachable.
    let mut missing_one = b_with_one_unreached_shared_row();
    assert_eq!(
        missing_one.validate(),
        Err(PlanError::FnUnreached { row: 4095 })
    );
    missing_one.derives[0].body = missing_one.derives[1].body;
    assert_eq!(
        Plan::decode(&missing_one.encode()),
        Err(PlanError::FnUnreached { row: 4095 })
    );
}

fn b_with_one_unreached_shared_row() -> Plan {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let leaf_bytes = num_bytes(1.0);
    let mut leaves = Vec::with_capacity(4095);
    for arity in 0..4095u16 {
        leaves.push(b.fn_row(arity, true, &leaf_bytes));
    }
    let mut shared_asm = Asm::new();
    for &leaf in &leaves {
        shared_asm.call_fn(leaf, 0);
    }
    let shared_bytes = shared_asm.finish();
    let r0 = b.fn_row(0, true, &shared_bytes);
    let r1 = b.fn_row(1, true, &shared_bytes);
    let c0 = call_code(&mut b, r0, 0);
    let c1 = call_code(&mut b, r1, 0);
    b.derive("d0", num, c0);
    b.derive("d1", num, c1);
    let mut p = b.finish().unwrap();
    p.derives[0].body = p.derives[1].body;
    p
}
