use super::*;
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;

pub(super) fn run(body: Asm) -> Result<Outcome, Trap> {
    run_reusing(body, &mut Scratch::default())
}

fn run_reusing(body: Asm, scratch: &mut Scratch) -> Result<Outcome, Trap> {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let code = b.code(body);
    let plan = b.finish().unwrap();
    let strings = intern(&plan);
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
    eval_reusing(plan.code(code), &env, &[], scratch)
}

#[test]
fn constant_environments_refuse_runtime_reads_only_when_reached() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let ty = b.primitive(exact_plan::TypeKind::Number);
    let init = b.constant(&Value::Number(0.5));
    let slot = b.slot("amount", ty, init);
    for taken in [false, true] {
        let mut body = Asm::new();
        let end = body.label();
        body.bool(taken)
            .jump_if_false(end)
            .load_slot(slot)
            .place(end)
            .load_param(0);
        let result = eval_constant(&body.finish(), b.plan(), &[Value::Number(0.25)]).0;
        if taken {
            assert_eq!(result.unwrap_err().read.as_deref(), Some("amount"));
        } else {
            assert_eq!(result.unwrap(), Value::Number(0.25));
        }
    }
    for f in Stdlib::ALL
        .into_iter()
        .filter(|f| *f == Stdlib::PerformanceNow || *f == Stdlib::T || f.localized())
    {
        let mut body = Asm::new();
        body.call(f);
        let error = eval_constant(&body.finish(), b.plan(), &[]).0.unwrap_err();
        assert_eq!(error.read, Some(format!("{}()", f.name())));
    }
    let mut body = Asm::new();
    body.number(20.0).number(2.0).call(Stdlib::ToFixed);
    assert_eq!(
        eval_constant(&body.finish(), b.plan(), &[]).0.unwrap(),
        Value::str("20.00")
    );
    let mut body = Asm::new();
    body.call(Stdlib::PerformanceNow);
    assert_eq!(run(body).unwrap().value, Value::Number(0.0));
}

#[test]
fn reused_storage_does_not_carry_locals_stacks_or_failed_callbacks() {
    let mut scratch = Scratch::default();
    for _ in 0..100 {
        let mut local = Asm::new();
        local.number(2.0).bind_local().number(7.0);
        assert_eq!(
            run_reusing(local, &mut scratch).unwrap().value,
            Value::Number(7.0)
        );
        let mut read = Asm::new();
        read.load_local(0);
        assert!(matches!(
            run_reusing(read, &mut scratch),
            Err(Trap::BadScope { .. })
        ));
        let mut pop = Asm::new();
        pop.simple(Opcode::Pop);
        assert!(matches!(
            run_reusing(pop, &mut scratch),
            Err(Trap::StackUnderflow { .. })
        ));
        let mut callback = Asm::new();
        let end = callback.label();
        ones(&mut callback, 2)
            .each_item(Opcode::Map, end)
            .number(1.0)
            .simple(Opcode::Return)
            .place(end);
        assert!(matches!(
            run_reusing(callback, &mut scratch),
            Err(Trap::Malformed { .. })
        ));
        let mut valid = Asm::new();
        valid.number(41.0).number(1.0).simple(Opcode::Add);
        assert_eq!(
            run_reusing(valid, &mut scratch).unwrap().value,
            Value::Number(42.0)
        );
    }
}

/// `x` on the stack becomes `[x, x]`, `times` times, through a local.
fn doubled(body: &mut Asm, times: usize) -> &mut Asm {
    for _ in 0..times {
        body.bind_local()
            .load_local(0)
            .load_local(0)
            .list(2)
            .drop_local();
    }
    body
}

fn measured(f: impl FnOnce()) -> u64 {
    MEASURED.with(|m| m.set(0));
    f();
    MEASURED.with(|m| m.get())
}

/// Doubling through a local makes one instruction's value exponential in
/// instructions: 2^k leaves after k doublings, which equality, shape
/// checks and encoding then walk leaf by leaf. The VM refuses the
/// doubling that passes `MAX_VALUE_NODES`, and sizing a shared part
/// costs one lookup, not its expansion.
#[test]
fn a_doubled_list_is_refused_where_it_is_built() {
    // k doublings of a number hold 2^(k+1) - 1 values: 23 fit in 2^24.
    let mut body = Asm::new();
    body.number(1.0);
    doubled(&mut body, 23);
    let mut value = Value::Unit;
    let walked = measured(|| value = run(body).unwrap().value);
    assert!(walked < 1_000, "sizing 23 doublings walked {walked} values");
    let (mut leaves, mut v) = (1u64, &value);
    while let Value::List(items) = v {
        assert_eq!(items.len(), 2);
        leaves *= 2;
        v = &items[0];
    }
    assert_eq!(leaves, 1 << 23);

    let mut body = Asm::new();
    body.number(1.0);
    doubled(&mut body, 64);
    match run(body) {
        // The 24th doubling's `List`: `Number` is 9 bytes, a doubling
        // 13 (bind 1, load 3, load 3, list 5, drop 1).
        Err(Trap::ValueTooLarge { pc }) => assert_eq!(pc, 9 + 23 * 13 + 7),
        other => panic!("{other:?}"),
    }
}

/// A shared string counts its bytes wherever it appears: 64 copies of a
/// 1 MiB string fit `MAX_VALUE_BYTES`, 128 do not.
#[test]
fn a_shared_string_counts_its_bytes_in_every_place() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let x = b.str("x");
    let mut fits = Asm::new();
    fits.str(x);
    for _ in 0..20 {
        fits.bind_local()
            .load_local(0)
            .load_local(0)
            .op(exact_plan::Opcode::Concat, &[])
            .drop_local();
    }
    let mut refused = Asm::new();
    refused.str(x);
    for _ in 0..20 {
        refused
            .bind_local()
            .load_local(0)
            .load_local(0)
            .op(exact_plan::Opcode::Concat, &[])
            .drop_local();
    }
    doubled(&mut fits, 6);
    doubled(&mut refused, 7);
    let fits = b.code(fits);
    let refused = b.code(refused);
    let plan = b.finish().unwrap();
    let strings = intern(&plan);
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
    assert!(eval(plan.code(fits), &env, &[]).is_ok());
    assert!(matches!(
        eval(plan.code(refused), &env, &[]),
        Err(Trap::ValueTooLarge { .. })
    ));
}

/// A `some` adds a level and no value (LLP 1090 D2): 23 doublings each
/// wrapped in one fit as the bare doublings do (they would hold
/// 3 · 2^23 values counted the old way), and the 24th still traps.
#[test]
fn a_some_measures_as_its_value() {
    let wrapped = |times: usize| {
        let mut body = Asm::new();
        body.number(1.0);
        for _ in 0..times {
            doubled(&mut body, 1).simple(exact_plan::Opcode::Some);
        }
        run(body)
    };
    assert!(wrapped(23).is_ok());
    assert!(matches!(wrapped(24), Err(Trap::ValueTooLarge { .. })));
}

/// The VM nests no deeper than `Value::decode` reads: 64 `some`s around a
/// number round-trip through the canonical bytes, a 65th is refused.
#[test]
fn nesting_stops_where_decoding_does() {
    let nested = |n: usize| {
        let mut body = Asm::new();
        body.number(1.0);
        for _ in 0..n {
            body.simple(exact_plan::Opcode::Some);
        }
        run(body)
    };
    let deepest = nested(64).unwrap().value;
    assert_eq!(Value::from_bytes(&deepest.to_bytes()).unwrap(), deepest);
    assert!(matches!(nested(65), Err(Trap::ValueTooDeep { .. })));
    let mut too_deep = deepest.clone();
    too_deep = Value::some(too_deep);
    assert!(Value::from_bytes(&too_deep.to_bytes()).is_err());
}

/// Push a list of `n` ones.
fn ones(body: &mut Asm, n: u32) -> &mut Asm {
    for _ in 0..n {
        body.number(1.0);
    }
    body.list(n)
}

/// `map(outer, x => map(inner, y => 1))`, then, when `extra`, one more
/// `map` over a one-item list; its value is the nested lists' length.
fn nested(outer: u32, inner: u32, extra: bool) -> Result<Outcome, Trap> {
    let mut body = Asm::new();
    ones(&mut body, inner).bind_local();
    ones(&mut body, outer);
    let (end, end_inner) = (body.label(), body.label());
    body.each_item(exact_plan::Opcode::Map, end)
        .load_local(0)
        .each_item(exact_plan::Opcode::Map, end_inner)
        .number(1.0)
        .place(end_inner)
        .place(end);
    if extra {
        let last = body.label();
        body.simple(exact_plan::Opcode::Pop);
        ones(&mut body, 1)
            .each_item(exact_plan::Opcode::Map, last)
            .number(1.0)
            .place(last);
    }
    body.drop_local();
    run(body)
}

/// LLP 1017.003 D3: 256 outer runs of 255 inner are 65,536 runs, which
/// fit; one more run anywhere in the evaluation is `IterationLimit`.
#[test]
fn callback_runs_are_counted_across_nesting_and_capped() {
    let Value::List(outer) = nested(256, 255, false).unwrap().value else {
        panic!("a list")
    };
    assert_eq!(outer.len(), 256);
    assert!(matches!(&outer[0], Value::List(inner) if inner.len() == 255));
    assert!(matches!(
        nested(256, 255, true),
        Err(Trap::IterationLimit { .. })
    ));
    assert!(nested(255, 255, true).is_ok());
}

#[test]
fn map_and_filter_bind_the_item_and_index_and_filter_keeps_by_bool() {
    // map([1, 1, 1], (x, i) => x + i) == [1, 2, 3]
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 3)
        .each_item(exact_plan::Opcode::Map, end)
        .load_local(0)
        .load_local(1)
        .simple(exact_plan::Opcode::Add)
        .place(end);
    let expected: Vec<Value> = [1.0, 2.0, 3.0].map(Value::Number).into();
    assert_eq!(run(body).unwrap().value, Value::list(expected));
    // filter(xs, (x, i) => i > 0) drops the first; `true` keeps the list itself.
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 3)
        .each_item(exact_plan::Opcode::Filter, end)
        .load_local(1)
        .number(0.0)
        .simple(exact_plan::Opcode::Gt)
        .place(end);
    assert!(matches!(run(body).unwrap().value, Value::List(l) if l.len() == 2));
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 2).bind_local().load_local(0);
    body.each_item(exact_plan::Opcode::Filter, end)
        .bool(true)
        .place(end)
        .load_local(0)
        .op(exact_plan::Opcode::Eq, &[])
        .drop_local();
    assert_eq!(run(body).unwrap().value, Value::Bool(true));
    // A filter body that is not a bool; an empty list runs no body.
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 1)
        .each_item(exact_plan::Opcode::Filter, end)
        .number(1.0)
        .place(end);
    assert!(matches!(
        run(body),
        Err(Trap::TypeMismatch {
            op: exact_plan::Opcode::Filter,
            ..
        })
    ));
    let mut body = Asm::new();
    let end = body.label();
    body.list(0)
        .each_item(exact_plan::Opcode::Map, end)
        .simple(exact_plan::Opcode::Return)
        .place(end);
    assert_eq!(run(body).unwrap().value, Value::list(vec![]));
    // A `Return` inside a body is malformed.
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 1)
        .each_item(exact_plan::Opcode::Map, end)
        .number(1.0)
        .simple(exact_plan::Opcode::Return)
        .place(end);
    assert!(matches!(run(body), Err(Trap::Malformed { .. })));
}

/// A body runs on a stack of its own and drops only the locals it bound.
#[test]
fn a_callback_body_cannot_touch_what_its_caller_holds() {
    let mut body = Asm::new();
    let end = body.label();
    body.number(7.0);
    ones(&mut body, 1)
        .each_item(exact_plan::Opcode::Map, end)
        .simple(exact_plan::Opcode::Pop)
        .simple(exact_plan::Opcode::Pop)
        .number(1.0)
        .place(end);
    assert!(matches!(run(body), Err(Trap::StackUnderflow { .. })));
    let mut body = Asm::new();
    let end = body.label();
    ones(&mut body, 1)
        .each_item(exact_plan::Opcode::Map, end)
        .drop_local()
        .number(1.0)
        .place(end);
    assert!(matches!(run(body), Err(Trap::Malformed { .. })));
    // Its caller's operands are there again after it.
    let mut body = Asm::new();
    let end = body.label();
    body.number(7.0);
    ones(&mut body, 2)
        .each_item(exact_plan::Opcode::Map, end)
        .number(1.0)
        .place(end)
        .simple(exact_plan::Opcode::Pop);
    assert_eq!(run(body).unwrap().value, Value::Number(7.0));
}

/// Each item `join` prints is a step against the same bound.
#[test]
fn join_takes_a_step_per_item() {
    let joined = |n: u32| {
        let mut body = Asm::new();
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let sep = b.str("");
        ones(&mut body, n).str(sep).call(Stdlib::Join);
        let code = b.code(body);
        let plan = b.finish().unwrap();
        let strings = intern(&plan);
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
        eval(plan.code(code), &env, &[]).map(|o| o.value)
    };
    assert!(
        matches!(joined(MAX_LIST_STEPS), Ok(s) if s.as_str().map(str::len) == Some(MAX_LIST_STEPS as usize))
    );
    assert!(matches!(
        joined(MAX_LIST_STEPS + 1),
        Err(Trap::IterationLimit { .. })
    ));
}

#[test]
fn join_prints_items_as_to_string_does() {
    let join = |items: Vec<Value>, sep: &str| {
        stdlib::join(&[Value::list(items), Value::str(sep)], MAX_STRING)
    };
    let n = Value::Number;
    assert_eq!(
        join(vec![n(1.5), n(-0.0), n(1e21), n(0.1 + 0.2)], ","),
        Ok(Value::str("1.5,0,1e+21,0.30000000000000004"))
    );
    assert_eq!(
        join(vec![Value::str("a"), Value::Bool(false)], " · "),
        Ok(Value::str("a · false"))
    );
    assert_eq!(join(vec![], ","), Ok(Value::str("")));
    assert_eq!(
        join(vec![Value::record(vec![])], ","),
        Err(stdlib::JoinError::Type)
    );
    assert_eq!(
        stdlib::join(
            &[
                Value::list(vec![Value::str("ab"), Value::str("cd")]),
                Value::str("-")
            ],
            4
        ),
        Err(stdlib::JoinError::TooLong)
    );
}

fn bare_env<'a>(plan: &'a Plan, strings: &'a Strings) -> Env<'a> {
    Env {
        plan,
        strings,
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
    }
}

#[test]
fn call_fn_executes_arity_zero_through_multi_nested_dag_and_depth_33() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);

    // f0(): 42
    let mut a0 = Asm::new();
    a0.number(42.0);
    let f0 = b.fn_row(0, true, &a0.finish());

    // f1(a, b): a * 10 + b
    let mut a1 = Asm::new();
    a1.load_local(0)
        .number(10.0)
        .simple(Opcode::Mul)
        .load_local(1)
        .simple(Opcode::Add);
    let f1 = b.fn_row(2, true, &a1.finish());

    // f2(x, y, z): f1(x + 1, y) + f1(z, f0()) — diamond reuse + own locals + nonzero base
    let mut a2 = Asm::new();
    a2.load_local(0)
        .number(1.0)
        .simple(Opcode::Add)
        .bind_local() // rel 3
        .load_local(1)
        .bind_local() // rel 4
        .call_fn(f1, 3)
        .drop_local()
        .drop_local()
        .load_local(2)
        .bind_local() // rel 3
        .call_fn(f0, 4) // base 4, arity 0 while 4 locals live
        .bind_local() // rel 4
        .call_fn(f1, 3)
        .drop_local()
        .drop_local()
        .simple(Opcode::Add);
    let f2 = b.fn_row(3, true, &a2.finish());

    // Caller already holds two locals [100, 200], binds (2, 3, 4) at base 2,
    // calls f2(2, 3, 4) = f1(3, 3) + f1(4, 42) = 33 + 82 = 115, then reads
    // caller locals 0 and 1 back -> 100 + 200 + 115 = 415.
    let mut root = Asm::new();
    root.number(100.0)
        .bind_local()
        .number(200.0)
        .bind_local()
        .number(2.0)
        .bind_local()
        .number(3.0)
        .bind_local()
        .number(4.0)
        .bind_local()
        .call_fn(f2, 2)
        .drop_local()
        .drop_local()
        .drop_local()
        .load_local(0)
        .simple(Opcode::Add)
        .load_local(1)
        .simple(Opcode::Add)
        .drop_local()
        .drop_local();
    let dag_code = b.code(root);
    b.derive("dag", num, dag_code);

    // Exact MAX_FN_DEPTH (33) chain: f_chain_0(x) = x + 1, each layer adds 1.
    let mut leaf = Asm::new();
    leaf.load_local(0).number(1.0).simple(Opcode::Add);
    let mut prev = b.fn_row(1, true, &leaf.finish());
    for _ in 1..exact_plan::MAX_FN_DEPTH {
        let mut step = Asm::new();
        step.load_local(0)
            .number(1.0)
            .simple(Opcode::Add)
            .bind_local()
            .call_fn(prev, 1)
            .drop_local();
        prev = b.fn_row(1, true, &step.finish());
    }
    let mut depth33 = Asm::new();
    depth33
        .number(10.0)
        .bind_local()
        .call_fn(prev, 0)
        .drop_local();
    let depth33_code = b.code(depth33);
    b.derive("depth33", num, depth33_code);

    let plan = b.finish().unwrap();
    let strings = intern(&plan);
    let env = bare_env(&plan, &strings);
    assert_eq!(
        eval(plan.shared(dag_code), &env, &[]).unwrap().value,
        Value::Number(415.0)
    );
    assert_eq!(
        eval(plan.shared(depth33_code), &env, &[]).unwrap().value,
        Value::Number(43.0)
    );
    // Constant evaluator executes pure CallFn chains identically.
    assert_eq!(
        constant::eval_constant(plan.shared(depth33_code), &plan, &[])
            .0
            .unwrap(),
        Value::Number(43.0)
    );
}

#[test]
fn call_fn_preserves_callbacks_gas_unsettled_derives_traps_and_lazy_lists() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);
    let list_num = b.list(num);
    let str_ty = b.primitive(exact_plan::TypeKind::String);

    let s0 = b.constant(&Value::Number(5.0));
    let slot0 = b.slot("s0", num, s0);

    // Unsettled derive d0 = s0 * 2.
    let mut d0_asm = Asm::new();
    d0_asm.load_slot(slot0).number(2.0).simple(Opcode::Mul);
    let d0_code = b.code(d0_asm);
    let d0 = b.derive("d0", num, d0_code);
    b.set_derive_unsettled(d0, None);

    // f_add(x) = x + d0 (reads unsettled derive inside CallFn).
    let mut add_asm = Asm::new();
    add_asm.load_local(0).load_derive(d0).simple(Opcode::Add);
    let f_add = b.fn_row(1, true, &add_asm.finish());

    // f_map(xs, bonus) = xs.map((item, idx) => f_add(item) + idx + bonus).
    let mut map_asm = Asm::new();
    let map_end = map_asm.label();
    map_asm
        .load_local(0)
        .each_item(Opcode::Map, map_end)
        .load_local(2) // item
        .bind_local() // rel 4
        .call_fn(f_add, 4)
        .drop_local()
        .load_local(3) // idx
        .simple(Opcode::Add)
        .load_local(1) // bonus
        .simple(Opcode::Add)
        .place(map_end);
    let f_map = b.fn_row(2, true, &map_asm.finish());

    // f_trap(opt): Number(1); Pop; Unwrap -> traps UnwrapNone at pc 10 (callee pc).
    let mut trap_asm = Asm::new();
    trap_asm
        .number(1.0)
        .simple(Opcode::Pop)
        .load_local(0)
        .simple(Opcode::Unwrap);
    let f_trap = b.fn_row(1, true, &trap_asm.finish());

    // f_route(seg): encodeRouteSegment(seg) -> PathParameter at callee pc 3.
    let mut route_asm = Asm::new();
    route_asm
        .load_local(0)
        .call(exact_plan::Stdlib::EncodeRouteSegment);
    let f_route = b.fn_row(1, true, &route_asm.finish());

    // f_steps(n): range(n) — shares list step budget across calls.
    let mut steps_asm = Asm::new();
    steps_asm.load_local(0).call(exact_plan::Stdlib::Range);
    let f_steps = b.fn_row(1, true, &steps_asm.finish());

    // Resource r0 (used to exercise lazy::run materializing a Held::list arg).
    let r0 = b.resource("items", "src", &[], list_num, None);

    let mut run_map = Asm::new();
    run_map
        .load_resource(r0)
        .bind_local()
        .number(100.0)
        .bind_local()
        .call_fn(f_map, 0)
        .drop_local()
        .drop_local();
    let map_code = b.code(run_map);
    b.derive("mapped", list_num, map_code);

    let mut run_trap = Asm::new();
    run_trap
        .simple(Opcode::None)
        .bind_local()
        .call_fn(f_trap, 0)
        .drop_local();
    let trap_code = b.code(run_trap);
    b.derive("trapped", num, trap_code);

    let bad_seg = b.str("..");
    let mut run_route = Asm::new();
    run_route
        .str(bad_seg)
        .bind_local()
        .call_fn(f_route, 0)
        .drop_local();
    let route_code = b.code(run_route);
    b.derive("bad_route", str_ty, route_code);

    // Two range(40_000) calls through CallFn share one 65,536 list-step budget.
    let mut run_gas = Asm::new();
    run_gas
        .number(40_000.0)
        .bind_local()
        .call_fn(f_steps, 0)
        .simple(Opcode::Pop)
        .call_fn(f_steps, 0)
        .drop_local();
    let gas_code = b.code(run_gas);
    b.derive("gas", list_num, gas_code);

    let plan = b.finish().unwrap();
    let strings = intern(&plan);
    let slots = [Value::Number(5.0)];
    let lazy_list = crate::held::Held::lazy_list(crate::held::LazyList::from_vec(vec![
        Value::Number(1.0),
        Value::Number(2.0),
    ]));
    let resources = [Some(lazy_list)];
    let mut env = bare_env(&plan, &strings);
    env.slots = &slots;
    env.resources = (&resources[..]).into();

    // [1, 2] -> [(1 + 10) + 0 + 100, (2 + 10) + 1 + 100] = [111, 113]; 2 map steps + 2 unsettled calls.
    let (res, acc) = eval_accounted(plan.shared(map_code), &env, &[]);
    assert_eq!(
        res.unwrap().value,
        Value::list(vec![Value::Number(111.0), Value::Number(113.0)])
    );
    assert_eq!(acc.list_steps, 2);
    assert_eq!(acc.calls, 2);

    // Callee pc for Unwrap: Number (9) + Pop (1) + LoadLocal (3) = 13.
    assert_eq!(
        eval(plan.shared(trap_code), &env, &[]),
        Err(Trap::UnwrapNone { pc: 13 })
    );
    // Callee pc for Call(EncodeRouteSegment): LoadLocal (3) = 3.
    assert_eq!(
        eval(plan.shared(route_code), &env, &[]),
        Err(Trap::PathParameter { pc: 3 })
    );
    // Shared list-step budget traps on the second CallFn at callee pc 3 (Call Range).
    let (gas_res, gas_acc) = eval_accounted(plan.shared(gas_code), &env, &[]);
    assert_eq!(gas_res, Err(Trap::IterationLimit { pc: 3 }));
    assert_eq!(gas_acc.list_steps, 80_000);

    // Constant evaluation reports the slot read inside CallFn -> unsettled derive.
    let mut pure_slot_call = Asm::new();
    pure_slot_call
        .number(1.0)
        .bind_local()
        .call_fn(f_add, 0)
        .drop_local();
    let err = constant::eval_constant(&pure_slot_call.finish(), &plan, &[])
        .0
        .unwrap_err();
    assert_eq!(err.read.as_deref(), Some("d0"));
}

#[test]
fn call_fn_enforces_runtime_invariants_without_trusting_plan() {
    // 1. Callee cannot read caller's operand stack or leave leaked locals/stack values.
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);

    let mut pop_caller = Asm::new();
    pop_caller.simple(Opcode::Pop).number(1.0);
    let f_pop = b.fn_row(0, true, &pop_caller.finish());

    let mut leak_local = Asm::new();
    leak_local.number(9.0).bind_local().number(1.0);
    let f_leak = b.fn_row(0, true, &leak_local.finish());

    let mut drop_param = Asm::new();
    drop_param.drop_local().number(1.0);
    let f_drop = b.fn_row(1, true, &drop_param.finish());

    let mut extra_stack = Asm::new();
    extra_stack.number(1.0).number(2.0);
    let f_extra = b.fn_row(0, true, &extra_stack.finish());

    let mut c_pop = Asm::new();
    c_pop.number(99.0).call_fn(f_pop, 0).simple(Opcode::Add);
    let code_pop = b.code(c_pop);
    b.derive("pop", num, code_pop);

    let mut c_leak = Asm::new();
    c_leak.call_fn(f_leak, 0);
    let code_leak = b.code(c_leak);
    b.derive("leak", num, code_leak);

    let mut c_drop = Asm::new();
    c_drop
        .number(5.0)
        .bind_local()
        .call_fn(f_drop, 0)
        .drop_local();
    let code_drop = b.code(c_drop);
    b.derive("drop", num, code_drop);

    let mut c_extra = Asm::new();
    c_extra.call_fn(f_extra, 0);
    let code_extra = b.code(c_extra);
    b.derive("extra", num, code_extra);

    // Caller forgets to bind the required 1 local (base 0 + arity 1 > 0 locals).
    let mut c_missing = Asm::new();
    c_missing.call_fn(f_drop, 0);
    let code_missing = b.code(c_missing);
    b.derive("missing", num, code_missing);

    let plan = b.finish().unwrap();
    let strings = intern(&plan);
    let env = bare_env(&plan, &strings);

    assert_eq!(
        eval(plan.shared(code_pop), &env, &[]),
        Err(Trap::StackUnderflow { pc: 0 })
    );
    assert_eq!(
        eval(plan.shared(code_leak), &env, &[]),
        Err(Trap::Malformed { pc: 0 })
    );
    assert_eq!(
        eval(plan.shared(code_drop), &env, &[]),
        Err(Trap::Malformed { pc: 10 })
    );
    assert_eq!(
        eval(plan.shared(code_extra), &env, &[]),
        Err(Trap::Malformed { pc: 0 })
    );
    assert_eq!(
        eval(plan.shared(code_missing), &env, &[]),
        Err(Trap::Malformed { pc: 0 })
    );

    // Out-of-bounds fn index executed directly against raw bytecode traps Malformed.
    let mut bad_idx = Asm::new();
    bad_idx.call_fn(exact_plan::FnsId(99), 0);
    assert_eq!(
        eval(&bad_idx.finish(), &env, &[]),
        Err(Trap::Malformed { pc: 0 })
    );
}

#[test]
fn call_fn_preserves_lazy_list_without_materializing() {
    let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let num = b.primitive(exact_plan::TypeKind::Number);
    let bool_ty = b.primitive(exact_plan::TypeKind::Bool);
    let list_num = b.list(num);
    let opt_num = b.option(num);
    let r0 = b.resource("items", "src", &[], list_num, None);

    // f_id(xs): xs — returns lazy list unmaterialized to CallFn callers.
    let mut id_asm = Asm::new();
    id_asm.load_local(0);
    let f_id = b.fn_row(1, true, &id_asm.finish());

    // f_at(xs, idx): let ys = xs; ys.at(idx)
    let mut at_asm = Asm::new();
    at_asm
        .load_local(0)
        .bind_local()
        .load_local(2)
        .load_local(1)
        .call(exact_plan::Stdlib::At)
        .drop_local();
    let f_at = b.fn_row(2, true, &at_asm.finish());

    // f_nested(xs, idx): f_at(f_id(xs), idx)
    let mut nested_asm = Asm::new();
    nested_asm
        .load_local(0)
        .bind_local()
        .call_fn(f_id, 2)
        .drop_local()
        .bind_local()
        .load_local(1)
        .bind_local()
        .call_fn(f_at, 2)
        .drop_local()
        .drop_local();
    let f_nested = b.fn_row(2, true, &nested_asm.finish());

    // f_len(xs): xs.length
    let mut len_asm = Asm::new();
    len_asm.load_local(0).call(exact_plan::Stdlib::Length);
    let f_len = b.fn_row(1, true, &len_asm.finish());

    // f_first(xs): first(xs)
    let mut first_asm = Asm::new();
    first_asm.load_local(0).call(exact_plan::Stdlib::First);
    let f_first = b.fn_row(1, true, &first_asm.finish());

    // f_empty(xs): xs.isEmpty()
    let mut empty_asm = Asm::new();
    empty_asm.load_local(0).call(exact_plan::Stdlib::IsEmpty);
    let f_empty = b.fn_row(1, true, &empty_asm.finish());

    // f_leak_lazy(xs): pushes extra 1.0 under lazy return -> must still trap Malformed.
    let mut leak_asm = Asm::new();
    leak_asm.number(1.0).load_local(0);
    let f_leak_lazy = b.fn_row(1, true, &leak_asm.finish());

    // Caller reuses one local across two CallFn calls: f_len(xs) + unwrap(f_nested(xs, -1)).
    let mut reuse = Asm::new();
    reuse
        .load_resource(r0)
        .bind_local()
        .call_fn(f_len, 0)
        .number(-1.0)
        .bind_local()
        .call_fn(f_nested, 0)
        .simple(Opcode::Unwrap)
        .simple(Opcode::Add)
        .drop_local()
        .drop_local();
    let code_reuse = b.code(reuse);
    b.derive("reuse", num, code_reuse);

    // Caller reads first(f_id(xs)) without materializing.
    let mut ret_lazy = Asm::new();
    ret_lazy
        .load_resource(r0)
        .bind_local()
        .call_fn(f_id, 0)
        .drop_local()
        .call(exact_plan::Stdlib::First);
    let code_ret_lazy = b.code(ret_lazy);
    b.derive("ret_lazy", opt_num, code_ret_lazy);

    // Caller reads f_first(xs) and f_empty(xs).
    let mut call_first = Asm::new();
    call_first
        .load_resource(r0)
        .bind_local()
        .call_fn(f_first, 0)
        .drop_local();
    let code_first = b.code(call_first);
    b.derive("c_first", opt_num, code_first);

    let mut call_empty = Asm::new();
    call_empty
        .load_resource(r0)
        .bind_local()
        .call_fn(f_empty, 0)
        .drop_local();
    let code_empty = b.code(call_empty);
    b.derive("c_empty", bool_ty, code_empty);

    // Malformed lazy return still traps Malformed.
    let mut call_leak = Asm::new();
    call_leak
        .load_resource(r0)
        .bind_local()
        .call_fn(f_leak_lazy, 0)
        .drop_local();
    let code_leak = b.code(call_leak);
    b.derive("c_leak", list_num, code_leak);

    // Top-level return of f_id(r0) materializes into a flat Value::List.
    let mut top_id = Asm::new();
    top_id
        .load_resource(r0)
        .bind_local()
        .call_fn(f_id, 0)
        .drop_local();
    let code_top_id = b.code(top_id);
    b.derive("top_id", list_num, code_top_id);

    let plan = b.finish().unwrap();
    let strings = intern(&plan);
    let lazy_list = crate::held::Held::lazy_list(crate::held::LazyList::from_vec(vec![
        Value::Number(10.0),
        Value::Number(20.0),
        Value::Number(30.0),
    ]));
    let resources = [Some(lazy_list.clone())];
    let store_dep = [true];
    let mut env = bare_env(&plan, &strings);
    env.resources = (&resources[..]).into();
    env.store_dependent_resources = (&store_dep[..]).into();

    let out = eval(plan.shared(code_reuse), &env, &[]).unwrap();
    assert_eq!(out.value, Value::Number(33.0));
    assert!(out.store_dependent);
    assert_eq!(
        eval(plan.shared(code_ret_lazy), &env, &[]).unwrap().value,
        Value::some(Value::Number(10.0))
    );
    assert_eq!(
        eval(plan.shared(code_first), &env, &[]).unwrap().value,
        Value::some(Value::Number(10.0))
    );
    assert_eq!(
        eval(plan.shared(code_empty), &env, &[]).unwrap().value,
        Value::Bool(false)
    );
    assert!(matches!(
        eval(plan.shared(code_leak), &env, &[]),
        Err(Trap::Malformed { .. })
    ));
    assert!(
        lazy_list.decoded().is_none(),
        "CallFn forwarding and lazy queries must not materialize LazyList"
    );

    // Top-level return materializes on demand.
    assert_eq!(
        eval(plan.shared(code_top_id), &env, &[]).unwrap().value,
        Value::list(vec![
            Value::Number(10.0),
            Value::Number(20.0),
            Value::Number(30.0),
        ])
    );
    assert!(lazy_list.decoded().is_some());
}
