use super::fast::{eval, format_number_fast, FastProg, FastScratch};
use super::{eval_machine, Constants, Env, Scratch, Strings};
use exact_plan::{asm::Asm, builder::PlanBuilder, ArmsId, Opcode, Stdlib, Value};
use std::sync::Arc;

fn assert_same_value(actual: &Value, expected: &Value, label: &str) {
    match (actual, expected) {
        (Value::Number(a), Value::Number(b)) if a.is_nan() && b.is_nan() => {}
        (Value::Number(a), Value::Number(b)) => {
            assert_eq!(a.to_bits(), b.to_bits(), "{label}: {a:?} vs {b:?}");
        }
        _ => assert_eq!(actual, expected, "{label}"),
    }
}

fn run_both(
    build: impl FnOnce(&mut PlanBuilder) -> Asm,
    slots: &[Value],
    expect_fast_hit: bool,
    label: &str,
) {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(exact_plan::TypeKind::Number);
    for (idx, v) in slots.iter().enumerate() {
        let init = b.constant(v);
        b.slot(&format!("s{idx}"), ty, init);
    }
    let body = build(&mut b);
    let code_ref = b.code(body);
    if b.plan().fn_count() > 0 {
        b.derive("body", ty, code_ref);
    }
    let plan = b.finish().unwrap();
    let constants = Arc::new(Constants::new(&plan));
    let strings = Strings::with_constants(&plan, constants);
    let code = plan.code(code_ref);
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots,
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let mut scratch = Scratch::default();
    let expected = eval_machine(code, &env, &[], &mut scratch);

    let mut fast_scratch = FastScratch::default();
    let fast_val = eval(code, &env, &mut fast_scratch);
    if expect_fast_hit {
        assert!(fast_val.is_some(), "{label}: expected fast::eval to hit");
    }
    if let Some(fast_val) = fast_val {
        let exp_val = expected
            .as_ref()
            .unwrap_or_else(|e| panic!("{label}: fast returned {fast_val:?} but vm trapped {e:?}"))
            .value
            .clone();
        assert_same_value(&fast_val, &exp_val, label);
    }

    let prog = FastProg::compile(code, &plan, usize::MAX);
    if expect_fast_hit {
        assert!(
            prog.is_some(),
            "{label}: expected FastProg::compile to succeed"
        );
    }
    if let Some(prog) = prog {
        let mut prog_scratch = Scratch::default();
        let prog_val = prog.eval(&env, &mut prog_scratch);
        if expect_fast_hit {
            assert!(
                prog_val.is_some(),
                "{label}: expected FastProg::eval to hit"
            );
        }
        if let Some(prog_val) = prog_val {
            let exp_val = expected
                .as_ref()
                .unwrap_or_else(|e| {
                    panic!("{label}: FastProg returned {prog_val:?} but vm trapped {e:?}")
                })
                .value
                .clone();
            assert_same_value(&prog_val, &exp_val, label);
        }
    }
}

#[test]
fn format_number_fast_matches_stdlib_to_string_for_edge_values() {
    let plan = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1)
        .finish()
        .unwrap();
    let cases = [
        0.0,
        -0.0,
        1.0,
        -1.0,
        42.0,
        -42.0,
        100000.0,
        -100000.0,
        12.5,
        -0.125,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
        i32::MAX as f64,
        i32::MIN as f64,
        1e20,
        1e21,
        1e-7,
    ];
    let strings = Strings::new(&plan);
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &[],
        derives: &[],
        resources: (&[][..]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[][..]).into(),
        current_resources: (&[][..]).into(),
        failed_resources: (&[][..]).into(),
        failed_why: (&[][..]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[][..]).into(),
        child_derives: None,
    };
    for n in cases {
        let expected =
            crate::stdlib::call(Stdlib::ToString, &[Value::Number(n)], &env).expect("ToString");
        assert_eq!(format_number_fast(n), expected, "n={n:?}");
    }
}

#[test]
fn fast_eval_and_fast_prog_match_general_vm_on_arithmetic_branches_and_strings() {
    run_both(
        |_| {
            let mut a = Asm::new();
            a.number(10.0)
                .number(3.5)
                .op(Opcode::Add, &[])
                .number(2.0)
                .op(Opcode::Mul, &[])
                .number(4.0)
                .op(Opcode::Sub, &[])
                .op(Opcode::Return, &[]);
            a
        },
        &[],
        true,
        "add_mul_sub",
    );

    run_both(
        |_| {
            let mut b = Asm::new();
            b.number(f64::NAN)
                .number(f64::NAN)
                .op(Opcode::Eq, &[])
                .op(Opcode::Return, &[]);
            b
        },
        &[],
        true,
        "nan_eq",
    );

    run_both(
        |pb| {
            let px = pb.str("px");
            let mut c = Asm::new();
            c.number(-0.0)
                .call(Stdlib::ToString)
                .str(px)
                .op(Opcode::Concat, &[])
                .op(Opcode::Return, &[]);
            c
        },
        &[],
        true,
        "neg_zero_to_string_concat",
    );

    run_both(
        |_| {
            let mut d = Asm::new();
            d.load_slot(exact_plan::SlotsId(0))
                .number(1.75)
                .op(Opcode::Add, &[])
                .call(Stdlib::Floor)
                .call(Stdlib::ToString)
                .op(Opcode::Return, &[]);
            d
        },
        &[Value::Number(41.5)],
        true,
        "slot_add_floor_tostring",
    );

    run_both(
        |_| {
            let mut e = Asm::new();
            e.load_slot(exact_plan::SlotsId(0))
                .load_slot(exact_plan::SlotsId(1))
                .call(Stdlib::Min)
                .op(Opcode::Return, &[]);
            e
        },
        &[Value::Number(0.0), Value::Number(-0.0)],
        true,
        "min_neg_zero",
    );

    run_both(
        |_| {
            let mut f = Asm::new();
            f.bool(true)
                .number(1.0)
                .op(Opcode::Add, &[])
                .op(Opcode::Return, &[]);
            f
        },
        &[],
        false,
        "type_mismatch_falls_back_to_trap",
    );
}

#[test]
fn owned_slot_bails_out_of_fast_path() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(exact_plan::TypeKind::Number);
    let init = b.constant(&Value::Number(7.0));
    let slot = b.slot("owned", ty, init);
    let mut asm = Asm::new();
    asm.load_slot(slot).op(Opcode::Return, &[]);
    let code_ref = b.code(asm);
    let mut plan = b.finish().unwrap();
    // Mark the slot as region-owned.
    plan.slots[slot.0 as usize].owner = Some(ArmsId(0));
    let code = plan.code(code_ref);
    assert!(
        FastProg::compile(code, &plan, usize::MAX).is_none(),
        "owned LoadSlot must not compile into FastProg"
    );
    let constants = Arc::new(Constants::new(&plan));
    let strings = Strings::with_constants(&plan, constants);
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &[Value::Unit],
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let mut fast_scratch = FastScratch::default();
    assert!(
        eval(code, &env, &mut fast_scratch).is_none(),
        "owned LoadSlot must fall back to general VM instead of reading global Unit"
    );
}

#[test]
fn fast_prog_handles_concat_num_with_string_prefix_and_jump_remapping() {
    // `"step " + ToString(step)`: prefix is a regular string (TAG_VAL), not TAG_SBUF.
    run_both(
        |pb| {
            let prefix = pb.str("step ");
            let mut a = Asm::new();
            a.str(prefix)
                .load_slot(exact_plan::SlotsId(0))
                .call(Stdlib::ToString)
                .op(Opcode::Concat, &[])
                .op(Opcode::Return, &[]);
            a
        },
        &[Value::Number(12.5)],
        true,
        "concat_num_regular_string_prefix",
    );

    // `x + (flag ? 2 : 3)`: jump lands on `Add` right after fusible `Number(3.0)`.
    for (flag, expected_label) in [
        (true, "jump_remap_true_branch"),
        (false, "jump_remap_false_branch"),
    ] {
        run_both(
            |_| {
                let mut a = Asm::new();
                let else_lbl = a.label();
                let join_lbl = a.label();
                a.load_slot(exact_plan::SlotsId(0))
                    .load_slot(exact_plan::SlotsId(1))
                    .jump_if_false(else_lbl)
                    .number(2.0)
                    .jump(join_lbl)
                    .place(else_lbl)
                    .number(3.0)
                    .place(join_lbl)
                    .op(Opcode::Add, &[])
                    .op(Opcode::Return, &[]);
                a
            },
            &[Value::Number(10.0), Value::Bool(flag)],
            true,
            expected_label,
        );
        // `(x * 2) + (flag ? 2 : 3)`: `x * 2` fuses into one instruction, so
        // every later index moves and both jumps must be remapped.
        run_both(
            |_| {
                let mut a = Asm::new();
                let else_lbl = a.label();
                let join_lbl = a.label();
                a.load_slot(exact_plan::SlotsId(0))
                    .number(2.0)
                    .op(Opcode::Mul, &[])
                    .load_slot(exact_plan::SlotsId(1))
                    .jump_if_false(else_lbl)
                    .number(2.0)
                    .jump(join_lbl)
                    .place(else_lbl)
                    .number(3.0)
                    .place(join_lbl)
                    .op(Opcode::Add, &[])
                    .op(Opcode::Return, &[]);
                a
            },
            &[Value::Number(10.0), Value::Bool(flag)],
            true,
            expected_label,
        );
    }
}

#[test]
fn eval_value_reusing_preserves_exact_trap_pc_on_fast_fallback() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let mut asm = Asm::new();
    asm.bool(true)
        .number(1.0)
        .op(Opcode::Add, &[])
        .op(Opcode::Return, &[]);
    let code_ref = b.code(asm);
    let plan = b.finish().unwrap();
    let constants = Arc::new(Constants::new(&plan));
    let strings = Strings::with_constants(&plan, constants);
    let code = plan.code(code_ref);
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &[],
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let mut s1 = Scratch::default();
    let expected = eval_machine(code, &env, &[], &mut s1).unwrap_err();
    let mut s2 = Scratch::default();
    let actual = super::eval_value_reusing(code, &env, &mut s2).unwrap_err();
    assert_eq!(actual, expected);
    assert!(matches!(actual, super::Trap::TypeMismatch { .. }));
}

#[test]
fn site_index_deduplicates_shared_fast_progs_and_caps_total_ops() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(exact_plan::TypeKind::Number);
    let init = b.constant(&Value::Number(1.0));
    let slot = b.slot("x", ty, init);
    let mut asm = Asm::new();
    asm.load_slot(slot)
        .number(2.0)
        .op(Opcode::Add, &[])
        .op(Opcode::Return, &[]);
    let shared_code = b.code(asm);
    let rows: Vec<exact_plan::BindingsRow> = (0..20)
        .map(|_| exact_plan::BindingsRow {
            kind: exact_plan::BindingKind::Style,
            id: exact_kernel::StyleId::Opacity as u16,
            expr: shared_code,
            written: true,
        })
        .collect();
    b.node(
        exact_kernel::NodeType::View as u8,
        None,
        None,
        0,
        &rows,
        &[],
        None,
    );
    let plan = b.finish().unwrap();
    let index = crate::instance::SiteIndex::new(&plan);
    assert_eq!(
        index.data.fast_progs.len(),
        1,
        "20 bindings sharing one Code range must compile one FastProg"
    );
    assert_eq!(index.data.binding_fast_prog, vec![0; 20]);

    // Distinct bindings past MAX_FAST_OPS are left uncompiled (u32::MAX).
    let mut b2 = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty2 = b2.primitive(exact_plan::TypeKind::Number);
    let init2 = b2.constant(&Value::Number(1.0));
    let slot2 = b2.slot("x", ty2, init2);
    let mut rows2 = Vec::with_capacity(200);
    for k in 0..200 {
        let mut a = Asm::new();
        a.load_slot(slot2);
        for j in 0..100 {
            a.number((k * 100 + j) as f64).op(Opcode::Add, &[]);
        }
        a.op(Opcode::Return, &[]);
        let c = b2.code(a);
        rows2.push(exact_plan::BindingsRow {
            kind: exact_plan::BindingKind::Style,
            id: exact_kernel::StyleId::Opacity as u16,
            expr: c,
            written: true,
        });
    }
    b2.node(
        exact_kernel::NodeType::View as u8,
        None,
        None,
        0,
        &rows2,
        &[],
        None,
    );
    let plan2 = b2.finish().unwrap();
    let index2 = crate::instance::SiteIndex::new(&plan2);
    let compiled_ops: usize = index2.data.fast_progs.iter().map(FastProg::len).sum();
    assert!(compiled_ops <= super::MAX_FAST_OPS);
    assert!(
        index2.data.binding_fast_prog.contains(&u32::MAX),
        "bindings past MAX_FAST_OPS must stay uncompiled"
    );
}

#[test]
fn a_compiled_binding_that_declines_delivers_the_general_vm_trap() {
    // `x + 1` with `x = true`: the compiled program declines the `Add`, and
    // the binding's answer is the general VM's trap at that instruction.
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(exact_plan::TypeKind::Number);
    let init = b.constant(&Value::Number(0.0));
    let slot = b.slot("x", ty, init);
    let mut asm = Asm::new();
    asm.load_slot(slot)
        .number(1.0)
        .op(Opcode::Add, &[])
        .op(Opcode::Return, &[]);
    let code_ref = b.code(asm);
    let plan = b.finish().unwrap();
    let constants = Arc::new(Constants::new(&plan));
    let strings = Strings::with_constants(&plan, constants);
    let code = plan.code(code_ref);
    let slots = [Value::Bool(true)];
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &slots,
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let prog = FastProg::compile(code, &plan, usize::MAX).expect("compiles");
    let expected = eval_machine(code, &env, &[], &mut Scratch::default()).unwrap_err();
    assert!(matches!(
        expected,
        super::Trap::TypeMismatch {
            op: Opcode::Add,
            ..
        }
    ));
    let actual = super::eval_compiled(&prog, code, &env, &mut Scratch::default()).unwrap_err();
    assert_eq!(actual, expected);
}

#[test]
fn compilation_stops_at_its_instruction_limit() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let mut asm = Asm::new();
    asm.number(1.0)
        .number(2.0)
        .op(Opcode::Add, &[])
        .op(Opcode::Return, &[]);
    let code_ref = b.code(asm);
    let plan = b.finish().unwrap();
    let code = plan.code(code_ref);
    // Five instructions: the builder ends the code with a `Return` of its own.
    assert!(FastProg::compile(code, &plan, 4).is_none());
    assert!(FastProg::compile(code, &plan, 5).is_some());
}

#[test]
fn fast_eval_and_fast_prog_match_general_vm_on_call_fn() {
    // 1. Multi-arity, nonzero base, conditional jump, peephole AddLocal, and sbuf on caller stack.
    run_both(
        |b| {
            let prefix = b.str("=");
            // f0(a, b): if a > b { a + b } else { a * b }
            let mut a0 = Asm::new();
            let else_lbl = a0.label();
            let end_lbl = a0.label();
            a0.load_local(0)
                .load_local(1)
                .simple(Opcode::Gt)
                .jump_if_false(else_lbl)
                .load_local(0)
                .load_local(1)
                .simple(Opcode::Add)
                .jump(end_lbl)
                .place(else_lbl)
                .load_local(0)
                .load_local(1)
                .simple(Opcode::Mul)
                .place(end_lbl);
            let f0 = b.fn_row(2, true, &a0.finish());

            // f1(x): f0(x, 3) + f0(2, x)
            let mut a1 = Asm::new();
            a1.load_local(0)
                .bind_local()
                .number(3.0)
                .bind_local()
                .call_fn(f0, 1)
                .drop_local()
                .drop_local()
                .number(2.0)
                .bind_local()
                .load_local(0)
                .bind_local()
                .call_fn(f0, 1)
                .drop_local()
                .drop_local()
                .simple(Opcode::Add);
            let f1 = b.fn_row(1, true, &a1.finish());

            // Caller keeps an active sbuf (`toString(7)`), a caller local, then calls f1(5)
            // -> "7=" + toString(f0(5,3) + f0(2,5)) = "7=" + toString(8 + 10) = "7=18".
            let mut root = Asm::new();
            root.number(7.0)
                .call(Stdlib::ToString)
                .str(prefix)
                .simple(Opcode::Concat)
                .number(99.0)
                .bind_local() // caller local 0
                .load_slot(exact_plan::SlotsId(0))
                .bind_local() // arg at base 1
                .call_fn(f1, 1)
                .drop_local()
                .drop_local()
                .call(Stdlib::ToString)
                .simple(Opcode::Concat);
            root
        },
        &[Value::Number(5.0)],
        true,
        "call_fn_branches_sbuf_and_fusion",
    );

    // 2. Depth 33 zero-arg chain runs fully on both fast::eval and FastProg.
    run_both(
        |b| {
            let mut leaf = Asm::new();
            leaf.number(1.0);
            let mut prev = b.fn_row(0, true, &leaf.finish());
            for _ in 1..exact_plan::MAX_FN_DEPTH {
                let mut a = Asm::new();
                a.call_fn(prev, 0).number(1.0).simple(Opcode::Add);
                prev = b.fn_row(0, true, &a.finish());
            }
            let mut root = Asm::new();
            root.call_fn(prev, 0);
            root
        },
        &[],
        true,
        "call_fn_depth_33_zero_arity",
    );

    // 3. Repeated calls share one compiled subroutine in FastProg (no per-call body blowup).
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);
    let mut heavy = Asm::new();
    heavy.load_local(0);
    for _ in 0..20 {
        heavy.number(1.0).simple(Opcode::Add);
    }
    let f0 = b.fn_row(1, true, &heavy.finish());
    let mut caller = Asm::new();
    caller.number(0.0);
    for _ in 0..10 {
        caller
            .number(1.0)
            .bind_local()
            .call_fn(f0, 0)
            .drop_local()
            .simple(Opcode::Add);
    }
    let code = b.code(caller);
    b.derive("shared", num, code);
    let plan = b.finish().unwrap();
    let prog = FastProg::compile(plan.shared(code), &plan, super::fast::MAX_FAST_OPS)
        .expect("compiles with shared fns");
    // 10 calls * ~5 ops + 1 shared body (~22 ops) << 10 * 22 = 220 ops.
    assert!(
        prog.len() < 100,
        "expected shared subroutine, got {} ops",
        prog.len()
    );
    let strings = Strings::with_constants(&plan, Arc::new(Constants::new(&plan)));
    let env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &[],
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    assert_eq!(
        super::eval_compiled(&prog, plan.shared(code), &env, &mut Scratch::default()).unwrap(),
        Value::Number(210.0)
    );

    // 4. Trap inside a callee falls back from FastProg to general VM with exact callee pc.
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);
    let s0 = b.constant(&Value::Number(1.0));
    let slot = b.slot("s", num, s0);
    let mut bad = Asm::new();
    bad.load_slot(slot).number(1.0).simple(Opcode::Add);
    let f_bad = b.fn_row(0, true, &bad.finish());
    let mut call_bad = Asm::new();
    call_bad.call_fn(f_bad, 0);
    let bad_code = b.code(call_bad);
    b.derive("bad", num, bad_code);
    let plan = b.finish().unwrap();
    let strings = Strings::with_constants(&plan, Arc::new(Constants::new(&plan)));
    let bad_slots = [Value::Bool(true)];
    let bad_env = Env {
        plan: &plan,
        strings: &strings,
        router: None,
        traversal: None,
        lists: None,
        format: None,
        #[cfg(not(target_arch = "wasm32"))]
        fold_accents: None,
        geometry: None,
        slots: &bad_slots,
        derives: &[],
        resources: (&[]).into(),
        params: &[],
        frames: &[],
        now_ms: 0.0,
        pending_resources: (&[]).into(),
        current_resources: (&[]).into(),
        failed_resources: (&[]).into(),
        failed_why: (&[]).into(),
        pending_mutations: &[],
        failed_mutations: &[],
        store_dependent_derives: &[],
        store_dependent_resources: (&[]).into(),
        child_derives: None,
    };
    let prog = FastProg::compile(plan.shared(bad_code), &plan, super::fast::MAX_FAST_OPS)
        .expect("compiles before runtime type mismatch");
    let expected = eval_machine(
        plan.shared(bad_code),
        &bad_env,
        &[],
        &mut Scratch::default(),
    )
    .unwrap_err();
    assert_eq!(
        expected,
        super::Trap::TypeMismatch {
            pc: 14,
            op: Opcode::Add
        }
    );
    assert_eq!(
        super::eval_compiled(
            &prog,
            plan.shared(bad_code),
            &bad_env,
            &mut Scratch::default()
        )
        .unwrap_err(),
        expected
    );
}
