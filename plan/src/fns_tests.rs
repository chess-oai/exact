use crate::asm::Asm;
use crate::builder::{PendingFn, PlanBuilder};
use crate::{Opcode, Plan, PlanError, TypeKind, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

fn num_bytes(n: f64) -> Vec<u8> {
    let mut a = Asm::new();
    a.number(n);
    a.finish()
}

fn assert_no_unnamed_bytes(plan: &Plan) {
    let pool = plan.wire_code_pool();
    let mut covered = vec![false; pool.len()];
    plan.each_shared(&mut |c| {
        let start = c.offset as usize;
        let end = start + c.len as usize;
        for byte in &mut covered[start..end] {
            *byte = true;
        }
    });
    assert!(covered.iter().all(|&b| b), "unnamed pool bytes left");
}

#[test]
fn fold_fns_shares_one_callee_list_per_physical_code_range() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut leaf0 = Asm::new();
    leaf0.number(1.0);
    let f0 = b.fn_row(0, true, &leaf0.finish());
    let mut leaf1 = Asm::new();
    leaf1.number(2.0);
    let f1 = b.fn_row(0, true, &leaf1.finish());

    // One shared body calling f0 and f1 ten times each, reused by 256
    // different-arity rows: callee_edges must hold the two unique callees
    // once, not 256 * 20 = 5,120 entries.
    let mut body = Asm::new();
    for _ in 0..10 {
        body.call_fn(f0, 0).call_fn(f1, 0).simple(Opcode::Add);
    }
    let shared = body.finish();
    let mut root = Asm::new();
    for arity in 0..256u16 {
        let id = b.fn_row(arity, true, &shared);
        root.call_fn(id, 0);
    }
    let root_code = b.code(root);
    b.derive("all", num, root_code);
    let plan = b.finish().unwrap();

    let folded = plan.fold_fns().unwrap();
    assert_eq!(folded.summaries.len(), 258);
    assert_eq!(folded.callee_edges, vec![0, 1]);
    assert_eq!(folded.body_edges.len(), 3);
    assert_eq!(folded.row_body.len(), 258);
    let shared_body_id = folded.row_body[2];
    assert_eq!(folded.body_edges[shared_body_id as usize], 0..2);
    for &body_id in &folded.row_body[2..] {
        assert_eq!(body_id, shared_body_id);
    }

    // Propagating reachability across all 256 rows sharing one body must
    // visit its 2 callee edges once total, not 256 * 2 = 512 times.
    let mut reached = vec![false; 258];
    for r in &mut reached[2..] {
        *r = true;
    }
    assert_eq!(super::propagate_reached(&folded, &mut reached), 2);
    assert!(reached.iter().all(|&r| r));
}

#[test]
fn shared_body_across_256_arities_stores_body_bytes_once_on_build_and_reopen() {
    let mut big = vec![Opcode::Unit as u8; 16 * 1024];
    big.push(Opcode::Return as u8);

    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut root = Asm::new();
    for arity in 0..256u16 {
        let id = b.fn_row(arity, true, &big);
        root.call_fn(id, 0);
    }
    assert_eq!(
        b.body_intern_stats().0,
        1,
        "256 arities share one interned body entry"
    );

    let root_code = b.code(root);
    b.derive("all", num, root_code);
    let plan = b.finish().unwrap();
    assert_eq!(plan.fn_count(), 256);
    assert_eq!(
        plan.wire_code_pool().len(),
        big.len() + root_code.wire_len()
    );

    let mut resumed = PlanBuilder::from_plan(plan.clone());
    assert_eq!(
        resumed.body_intern_stats(),
        (0, 0, 0),
        "reopen defers existing body and fn_row indexing until fn_row is called"
    );
    let extra = resumed.fn_row(256, true, &big);
    assert_eq!(
        resumed.plan().fn_row(extra).body,
        plan.fn_row(crate::FnsId(0)).body
    );
    assert_eq!(
        resumed.body_intern_stats().0,
        2,
        "lazy index records shared fn body once plus root"
    );
    assert_eq!(resumed.fn_row(0, true, &big), crate::FnsId(0));
}

#[test]
fn reopen_defers_body_indexing_and_uncalled_fn_leaves_pool_untouched() {
    // 1. Data-only reopen (bake path) of a 1,000,010-byte code pool never
    //    walks or allocates body or fn_row interning tables.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut big = Asm::new();
    for _ in 0..100_000 {
        big.number(0.0).simple(Opcode::Pop);
    }
    big.number(1.0);
    let full = b.code(big);
    assert_eq!(full.wire_len(), 1_000_010);
    b.derive("big", num, full);
    b.resource("r", "src", &[], num, None);
    let decoded = Plan::decode(&b.finish().unwrap().encode()).unwrap();
    assert_eq!(decoded.wire_code_pool().len(), 1_000_010);

    let mut data_only = PlanBuilder::from_plan(decoded);
    assert_eq!(data_only.body_intern_stats(), (0, 0, 0));
    data_only.set_resource_initial(crate::ResourcesId(0), &Value::Number(42.0));
    data_only.set_resource_initial_args(crate::ResourcesId(0), &[]);
    assert_eq!(data_only.body_intern_stats(), (0, 0, 0));
    let baked = data_only.finish().unwrap();
    assert_eq!(baked.wire_code_pool().len(), 1_000_010);

    // 2. Reopening a plan with 68 overlapping suffixes and declaring an uncalled
    //    function neither triggers body indexing nor touches the pool.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let mut chain = Asm::new();
    for _ in 0..100 {
        chain.number(0.0);
    }
    let chain_code = b.code(chain);
    assert_eq!(chain_code.wire_len(), 901);
    for i in 0..68u32 {
        b.derive(&format!("s{i}"), num, chain_code);
    }
    let mut plan = b.finish().unwrap();
    for (i, d) in plan.derives.iter_mut().enumerate() {
        let skip = (i * 9) as u32;
        d.body = crate::Code {
            offset: skip,
            len: 901 - skip,
        };
    }
    let decoded = Plan::decode(&plan.encode()).unwrap();
    assert_eq!(decoded.wire_code_pool().len(), 901);

    let mut reopened = PlanBuilder::from_plan(decoded.clone());
    assert_eq!(reopened.body_intern_stats(), (0, 0, 0));
    let _uncalled = reopened.declare_fn(0, true, |_| num_bytes(99.0));
    assert_eq!(reopened.body_intern_stats(), (0, 0, 0));
    let finished = reopened.finish().unwrap();
    assert_eq!(finished, decoded);
    assert_eq!(finished.encode(), decoded.encode());
    assert_eq!(finished.structure(), decoded.structure());
    assert_no_unnamed_bytes(&finished);
}

#[test]
fn wire_code_pool_limit_refuses_oversized_pool_on_validate() {
    use crate::bytes::MAX_COUNT;

    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let c = b.constant(&Value::Number(1.0));
    b.derive("d", num, c);
    let mut oversized = b.finish().unwrap();
    let mut pool = vec![Opcode::Unit as u8; MAX_COUNT + 1];
    pool[0..c.wire_len()].copy_from_slice(oversized.shared(c));
    oversized.code = std::borrow::Cow::Owned(pool);
    assert_eq!(
        oversized.validate(),
        Err(PlanError::BadCount {
            table: "code",
            count: MAX_COUNT + 1,
        })
    );
    let err = PlanBuilder::from_plan(oversized).finish().unwrap_err();
    assert_eq!(
        err,
        PlanError::BadCount {
            table: "code",
            count: MAX_COUNT + 1,
        }
    );
    assert_eq!(
        err.to_string(),
        "the plan's code pool comes to 67,108,865 bytes, over the plan format's limit of 67,108,864 bytes (MAX_COUNT)"
    );
}

#[test]
fn structure_scans_128_shared_prefix_roots_linearly_in_pool_length() {
    // 128 valid root ranges sharing a 70 KiB prefix ending at distinct Returns
    // must remap strings inside the shared prefix in one linear pass over the
    // physical pool, not by rescanning the prefix once per root.
    let build_prefixes = |intern_order: [&str; 2]| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        for w in intern_order {
            b.str(w);
        }
        let alpha = b.str("alpha");
        let beta = b.str("beta");
        let num = b.primitive(TypeKind::Number);
        let mut big = Asm::new();
        big.str(alpha)
            .simple(Opcode::Pop)
            .str(beta)
            .simple(Opcode::Pop);
        for _ in 0..7_000 {
            big.number(1.0).simple(Opcode::Pop);
        }
        for _ in 0..128 {
            big.simple(Opcode::Return);
        }
        let full = b.code(big);
        for i in 0..128 {
            b.derive(&format!("r{i}"), num, full);
        }
        let mut plan = b.finish().unwrap();
        for (i, d) in plan.derives.iter_mut().enumerate() {
            d.body = crate::Code {
                offset: full.offset,
                len: full.len - i as u32,
            };
        }
        Plan::decode(&plan.encode()).unwrap()
    };
    let a = build_prefixes(["alpha", "beta"]);
    let b = build_prefixes(["beta", "alpha"]);
    assert_ne!(a.encode(), b.encode());

    let (sa, visits_a) = a.structure_with_visits();
    let (sb, visits_b) = b.structure_with_visits();
    assert_eq!(sa, a.structure());
    assert_eq!(sa, sb);
    assert_eq!(visits_a, visits_b);

    let pool_len = a.wire_code_pool().len();
    assert!(
        visits_a > 14_000 && visits_a <= pool_len,
        "expected instruction visits linear in physical pool length ({pool_len}), got {visits_a}"
    );
}

#[test]
fn structure_distinguishes_overlapping_str_inside_number_operand() {
    // A validated `Str(id); Return` living inside a `Number(f64)` operand
    // with no theme or `fns` rows must distinguish `"red"` from `"blue"` in
    // `Plan::structure()`, matching `origin/main`.
    let build = |word: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let str_ty = b.primitive(TypeKind::String);
        let id = b.str(word);
        let mut payload = [0u8; 8];
        payload[0] = Opcode::Str as u8;
        payload[1..5].copy_from_slice(&id.0.to_le_bytes());
        payload[5] = Opcode::Return as u8;
        let literal = f64::from_le_bytes(payload);
        assert!(literal.is_finite());

        let mut lit_asm = Asm::new();
        lit_asm.number(literal);
        let lit_code = b.code(lit_asm);
        b.derive("lit", num, lit_code);
        b.derive("word", str_ty, lit_code);
        let mut plan = b.finish().unwrap();
        plan.derives[1].body = crate::Code {
            offset: lit_code.offset + 1,
            len: 6,
        };
        let decoded = Plan::decode(&plan.encode()).unwrap();
        assert_eq!(decoded.shared(decoded.derives[1].body), &payload[..6]);
        decoded
    };

    let red = build("red");
    let blue = build("blue");
    assert_ne!(red.encode(), blue.encode());
    assert_ne!(
        red.structure(),
        blue.structure(),
        "changing a live string derive inside a Number operand must change structure()"
    );
}

#[test]
fn structure_keeps_overlapping_str_that_shares_a_theme_value() {
    // Regression for misaligned overlapping Code ranges when the hidden Str
    // operand also supplies a theme value: the linear pool scan skips the
    // embedded Str, so structure() must scan the misaligned Code range too.
    let build = |text: &str, paper: &str, via_fn: bool| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let num_ty = b.primitive(TypeKind::Number);
        let str_ty = b.primitive(TypeKind::String);
        let word = b.str(text);
        b.theme_entry("ink", "", text);
        b.theme_entry("paper", "", paper);
        let mut payload = [0u8; 8];
        payload[0] = Opcode::Str as u8;
        payload[1..5].copy_from_slice(&word.0.to_le_bytes());
        payload[5] = Opcode::Return as u8;
        let mut num_asm = Asm::new();
        num_asm.number(f64::from_le_bytes(payload));
        let lit_code = b.code(num_asm);
        b.derive("num", num_ty, lit_code);
        let hidden = crate::Code {
            offset: lit_code.offset + 1,
            len: 6,
        };
        if via_fn {
            let mut stub = Asm::new();
            stub.number(0.0);
            let fn_id = b.fn_row(0, true, &stub.finish());
            let mut call_asm = Asm::new();
            call_asm.call_fn(fn_id, 0);
            let call_code = b.code(call_asm);
            b.derive("word", str_ty, call_code);
            let mut plan = b.finish().unwrap();
            plan.fns[0].body = hidden;
            Plan::decode(&plan.encode()).unwrap()
        } else {
            b.derive("word", str_ty, lit_code);
            let mut plan = b.finish().unwrap();
            plan.derives[1].body = hidden;
            Plan::decode(&plan.encode()).unwrap()
        }
    };

    for via_fn in [false, true] {
        assert_ne!(
            build("red", "#ffffff", via_fn).structure(),
            build("blue", "#ffffff", via_fn).structure(),
            "hidden Str sharing a theme value must distinguish structure() (via_fn={via_fn})",
        );
        assert_eq!(
            build("red", "#ffffff", via_fn).structure(),
            build("red", "#eeeeee", via_fn).structure(),
            "unrelated theme edit still keeps equal structure() (via_fn={via_fn})",
        );
    }
}

#[test]
fn structure_falls_back_on_unresolvable_call_fn_byte() {
    // A seven-byte pool with an unused `CallFn` byte (`54`) followed by the
    // only derive's `Str(id); Return` (where `id` also supplies a theme value)
    // must fall back conservatively (`whole = false`) because `CallFn`'s index
    // cannot resolve, distinguishing `"red"` from `"blue"`.
    let build_empty_fns = |word: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let str_ty = b.primitive(TypeKind::String);
        let id = b.str(word);
        b.theme_entry("ink", "", word);
        let mut body = Asm::new();
        body.str(id);
        let bytes = body.finish();
        assert_eq!(bytes.len(), 6);
        let placeholder = b.constant(&Value::str(word));
        b.derive("word", str_ty, placeholder);
        let mut plan = b.finish().unwrap();
        let mut pool = Vec::with_capacity(7);
        pool.push(Opcode::CallFn as u8);
        pool.extend_from_slice(&bytes);
        assert_eq!(pool.len(), 7);
        plan.code = std::borrow::Cow::Owned(pool);
        plan.derives[0].body = crate::Code { offset: 1, len: 6 };
        let decoded = Plan::decode(&plan.encode()).unwrap();
        assert_eq!(decoded.fn_count(), 0);
        assert_eq!(decoded.shared(decoded.derives[0].body), bytes.as_slice());
        decoded
    };
    let red = build_empty_fns("red");
    let blue = build_empty_fns("blue");
    assert_ne!(
        red.structure(),
        blue.structure(),
        "unused CallFn byte in a plan with no fns rows must not hide a live theme-valued derive"
    );

    // Same fallback when `fns` is non-empty but the spurious `CallFn` index
    // does not resolve in `plan.fns`.
    let build_nonempty_fns_bad_index = |word: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let str_ty = b.primitive(TypeKind::String);
        let f0 = b.fn_row(0, true, &num_bytes(1.0));
        let mut call = Asm::new();
        call.call_fn(f0, 0);
        let call_code = b.code(call);
        b.derive("n", num, call_code);
        let id = b.str(word);
        b.theme_entry("ink", "", word);
        let placeholder = b.constant(&Value::str(word));
        b.derive("word", str_ty, placeholder);
        let mut plan = b.finish().unwrap();
        let mut body = Asm::new();
        body.str(id);
        let bytes = body.finish();
        let mut pool = plan.code[..call_code.offset as usize + call_code.wire_len()].to_vec();
        let start = pool.len() as u32 + 1;
        pool.push(Opcode::CallFn as u8);
        pool.extend_from_slice(&bytes);
        plan.code = std::borrow::Cow::Owned(pool);
        plan.derives[1].body = crate::Code {
            offset: start,
            len: bytes.len() as u32,
        };
        let decoded = Plan::decode(&plan.encode()).unwrap();
        assert_eq!(decoded.fn_count(), 1);
        decoded
    };
    let red_fn = build_nonempty_fns_bad_index("red");
    let blue_fn = build_nonempty_fns_bad_index("blue");
    assert_ne!(
        red_fn.structure(),
        blue_fn.structure(),
        "unresolvable CallFn index in pool scan must fall back conservatively"
    );

    // Positive neighbour: a valid plan with resolvable `CallFn` keeps `whole = true`
    // so design-only theme edits keep `structure()` equal, while edits to a string
    // pushed by a `fns` row change `structure()`.
    let build_valid_call_fn = |theme_word: &str, fn_word: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let str_ty = b.primitive(TypeKind::String);
        b.theme_entry("ink", "", theme_word);
        let s = b.str(fn_word);
        let mut fn_asm = Asm::new();
        fn_asm.str(s);
        let f0 = b.fn_row(0, true, &fn_asm.finish());
        let mut call = Asm::new();
        call.call_fn(f0, 0);
        let call_code = b.code(call);
        b.derive("word", str_ty, call_code);
        Plan::decode(&b.finish().unwrap().encode()).unwrap()
    };
    assert_eq!(
        build_valid_call_fn("#111111ff", "label").structure(),
        build_valid_call_fn("#222222ff", "label").structure(),
        "valid CallFn preserves value-only theme stability in structure()"
    );
    assert_ne!(
        build_valid_call_fn("#111111ff", "#111111ff").structure(),
        build_valid_call_fn("#222222ff", "#222222ff").structure(),
        "live theme-valued string inside a valid fns row changes structure()"
    );
}

#[test]
fn reopened_plan_appends_ordinary_root_past_overlapping_str_in_number_operand() {
    let build = |word: &str| -> Plan {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let str_ty = b.primitive(TypeKind::String);
        let id = b.str(word);
        b.theme_entry("ink", "", word);
        let mut payload = [0u8; 8];
        payload[0] = Opcode::Str as u8;
        payload[1..5].copy_from_slice(&id.0.to_le_bytes());
        payload[5] = Opcode::Return as u8;
        let literal = f64::from_le_bytes(payload);
        assert!(literal.is_finite());

        let mut lit_asm = Asm::new();
        lit_asm.number(literal);
        let lit_code = b.code(lit_asm);
        assert_eq!(lit_code, crate::Code { offset: 0, len: 10 });
        b.derive("lit", num, lit_code);
        b.derive("word", str_ty, lit_code);
        let mut plan = b.finish().unwrap();
        plan.derives[1].body = crate::Code {
            offset: lit_code.offset + 1,
            len: 6,
        };
        let decoded = Plan::decode(&plan.encode()).unwrap();

        let mut reopened = PlanBuilder::from_plan(decoded);
        let mut second_asm = Asm::new();
        second_asm.str(id);
        let second_code = reopened.code(second_asm);
        assert_eq!(
            second_code,
            crate::Code { offset: 10, len: 6 },
            "ordinary root added after reopen must append past existing pool"
        );
        let mut third_asm = Asm::new();
        third_asm.str(id);
        assert_eq!(reopened.code(third_asm), second_code);
        reopened.derive("word2", str_ty, second_code);
        reopened.finish().unwrap()
    };

    let red = build("red");
    let blue = build("blue");
    assert_ne!(
        red.structure(),
        blue.structure(),
        "ordinary string derive added after reopen must distinguish theme-valued text"
    );

    // Calling `fn_row` first on a reopened plan reuses the existing root at
    // offset 1 without leaking that offset into `bodies` for later `code()` calls.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let id = b.str("red");
    let mut payload = [0u8; 8];
    payload[0] = Opcode::Str as u8;
    payload[1..5].copy_from_slice(&id.0.to_le_bytes());
    payload[5] = Opcode::Return as u8;
    let mut lit_asm = Asm::new();
    lit_asm.number(f64::from_le_bytes(payload));
    let lit_code = b.code(lit_asm);
    b.derive("lit", num, lit_code);
    b.derive("word", str_ty, lit_code);
    let mut plan = b.finish().unwrap();
    plan.derives[1].body = crate::Code {
        offset: lit_code.offset + 1,
        len: 6,
    };
    let decoded = Plan::decode(&plan.encode()).unwrap();

    let mut reopened = PlanBuilder::from_plan(decoded);
    let f0 = reopened.fn_row(0, true, &payload[..6]);
    assert_eq!(
        reopened.plan().fn_row(f0).body,
        crate::Code { offset: 1, len: 6 },
        "fn_row keeps existing-root lookup on reopen"
    );
    let mut ordinary = Asm::new();
    ordinary.str(id);
    assert_eq!(
        reopened.code(ordinary),
        crate::Code { offset: 10, len: 6 },
        "ordinary code() after fn_row still appends past existing pool"
    );

    // Calling `code()` with bytes matching an existing `fns` row before calling
    // `fn_row()` must still deduplicate against the existing `fns` row.
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let body = num_bytes(7.0);
    let f0 = b.fn_row(1, true, &body);
    let mut call = Asm::new();
    call.call_fn(f0, 0);
    let call_code = b.code(call);
    b.derive("d", num, call_code);
    let base = Plan::decode(&b.finish().unwrap().encode()).unwrap();
    let old_pool_len = base.wire_code_pool().len() as u32;

    let mut reopened = PlanBuilder::from_plan(base.clone());
    let mut dup_root = Asm::new();
    dup_root.number(7.0);
    let new_root = reopened.code(dup_root);
    assert_eq!(new_root.offset, old_pool_len);
    assert_eq!(
        reopened.fn_row(1, true, &body),
        f0,
        "fn_row still reuses existing fns row after an ordinary root appended the same bytes"
    );
    let f1 = reopened.fn_row(2, true, &body);
    assert_eq!(f1, crate::FnsId(1));
    assert_eq!(
        reopened.plan().fn_row(f1).body,
        base.fn_row(f0).body,
        "different arity on reopen shares existing fn body"
    );
}

#[test]
fn plan_builder_preserves_auto_traits_and_catch_unwind() {
    fn assert_auto_traits<
        T: Send + Sync + Unpin + std::panic::UnwindSafe + std::panic::RefUnwindSafe,
    >() {
    }
    assert_auto_traits::<PlanBuilder>();
    assert_auto_traits::<PendingFn>();
    assert_auto_traits::<Plan>();

    let build = |with_uncalled: bool| {
        let mut b = PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let one = b.constant(&Value::Number(1.0));
        b.derive("one", num, one);
        if with_uncalled {
            let _uncalled = b.declare_fn(0, true, |_| num_bytes(99.0));
        }
        b
    };

    for with_uncalled in [false, true] {
        let b = build(with_uncalled);
        let before = std::panic::catch_unwind(|| b.plan().structure()).unwrap();
        let plan = std::panic::catch_unwind(move || b.finish())
            .unwrap()
            .unwrap();
        assert_eq!(plan.structure(), before);
        assert_eq!(plan.derives.len(), 1);
        assert_eq!(plan.fn_count(), 0);
    }

    let b = build(true);
    let plan = std::thread::spawn(move || b.finish())
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(plan.derives.len(), 1);
    assert_eq!(plan.fn_count(), 0);
}

#[test]
fn declare_fn_emits_on_first_call_in_lowering_order_and_memoizes() {
    let mut b = PlanBuilder::new(0, 0);
    let num = b.primitive(TypeKind::Number);
    let runs_a = Arc::new(AtomicUsize::new(0));
    let runs_b = Arc::new(AtomicUsize::new(0));
    let runs_dead = Arc::new(AtomicUsize::new(0));

    // Declare `second` before `first`, and an uncalled `dead`: row order must
    // follow first-call lowering order (`first` = 0, `second` = 1), not
    // declaration order, and `dead` must never run.
    let rc_b = Arc::clone(&runs_b);
    let decl_b = b.declare_fn(1, true, move |_| {
        rc_b.fetch_add(1, Ordering::Relaxed);
        num_bytes(20.0)
    });
    let rc_dead = Arc::clone(&runs_dead);
    let _decl_dead = b.declare_fn(0, true, move |b| {
        rc_dead.fetch_add(1, Ordering::Relaxed);
        let id = b.str("never_interned");
        let mut a = Asm::new();
        a.str(id);
        a.finish()
    });
    let rc_a = Arc::clone(&runs_a);
    let decl_a = b.declare_fn(2, true, move |_| {
        rc_a.fetch_add(1, Ordering::Relaxed);
        num_bytes(10.0)
    });
    // Caller calls `decl_b` transitively; calling it emits `decl_b` first.
    let decl_caller = b.declare_fn(0, true, move |b| {
        let id = b.emit_fn(decl_b);
        let mut a = Asm::new();
        a.call_fn(id, 0);
        a.finish()
    });
    // Distinct arity with identical bytes to `decl_a`, plus an exact duplicate.
    let decl_a_arity3 = b.declare_fn(3, true, |_| num_bytes(10.0));
    let decl_a_dup = b.declare_fn(2, true, |_| num_bytes(10.0));

    // Before any `emit_fn`, the plan is untouched.
    assert_eq!(b.plan().fn_count(), 0);
    assert!(b.plan().wire_code_pool().is_empty());

    let id_a1 = b.emit_fn(decl_a);
    let id_a2 = b.emit_fn(decl_a);
    let id_a_dup = b.emit_fn(decl_a_dup);
    let id_a3 = b.emit_fn(decl_a_arity3);
    let id_caller = b.emit_fn(decl_caller);

    assert_eq!(id_a1, crate::FnsId(0));
    assert_eq!(id_a2, crate::FnsId(0));
    assert_eq!(id_a_dup, crate::FnsId(0));
    assert_eq!(id_a3, crate::FnsId(1));
    // `decl_caller` emitted `decl_b` (row 2) before itself (row 3).
    assert_eq!(id_caller, crate::FnsId(3));
    assert_eq!(
        runs_a.load(Ordering::Relaxed),
        1,
        "emit_fn memoizes after first call"
    );
    assert_eq!(runs_b.load(Ordering::Relaxed), 1);
    assert_eq!(
        runs_dead.load(Ordering::Relaxed),
        0,
        "uncalled declaration never runs"
    );

    let mut root = Asm::new();
    root.call_fn(id_a1, 0)
        .simple(Opcode::Pop)
        .call_fn(id_a3, 0)
        .simple(Opcode::Pop)
        .call_fn(id_caller, 0);
    let root_code = b.code(root);
    b.derive("root", num, root_code);
    let plan = b.finish().unwrap();

    assert_eq!(plan.fn_count(), 4);
    assert_eq!(plan.fn_row(crate::FnsId(0)).arity, 2);
    assert_eq!(plan.fn_row(crate::FnsId(1)).arity, 3);
    assert_eq!(
        plan.fn_row(crate::FnsId(0)).body,
        plan.fn_row(crate::FnsId(1)).body,
        "different arities with equal bytes share pool bytes"
    );
    assert_eq!(plan.fn_row(crate::FnsId(2)).arity, 1);
    assert_eq!(
        plan.shared(plan.fn_row(crate::FnsId(2)).body),
        num_bytes(20.0)
    );
    assert_eq!(plan.fn_row(crate::FnsId(3)).arity, 0);
    assert!(!plan.strings.iter().any(|s| s == "never_interned"));
    assert_no_unnamed_bytes(&plan);
    assert_eq!(Plan::decode(&plan.encode()).unwrap(), plan);
}

#[test]
#[should_panic(expected = "cyclic PendingFn")]
fn emit_fn_panics_on_cycle() {
    let mut b = PlanBuilder::new(0, 0);
    let slot: Arc<OnceLock<PendingFn>> = Arc::new(OnceLock::new());
    let slot_inner = Arc::clone(&slot);
    let f = b.declare_fn(0, true, move |b| {
        let id = b.emit_fn(*slot_inner.get().unwrap());
        let mut a = Asm::new();
        a.call_fn(id, 0);
        a.finish()
    });
    let _ = slot.set(f);
    let _ = b.emit_fn(f);
}

#[test]
#[should_panic(expected = "out of bounds")]
fn emit_fn_panics_on_unknown_handle() {
    let mut b1 = PlanBuilder::new(0, 0);
    let f = b1.declare_fn(0, true, |_| num_bytes(1.0));
    let mut b2 = PlanBuilder::new(0, 0);
    let _ = b2.emit_fn(f);
}

/// Differential invariant bar: across every fixture shape (including every
/// finding from rounds 8–11), adding uncalled function declarations before,
/// between, or after roots leaves the finished plan byte-identical in every
/// pool, offset, encoding, and structure fingerprint.
#[test]
fn uncalled_declared_fn_leaves_every_fixture_byte_identical() {
    const COLOR: &str = "-exact-platform-color(ios bridgeTestColor, #010203)";
    const SEGMENT: &str = "env(viewport-segment-width 0 0)";
    const THEME_OLD: &str = "#123456ff";
    const THEME_NEW: &str = "#654321ff";

    fn declare_uncalled_suite(b: &mut PlanBuilder, live_callee: Option<PendingFn>) {
        // Uncalled leaf returning 42 (R10 case).
        let _u42 = b.declare_fn(0, true, |_| num_bytes(42.0));
        // Uncalled leaf returning 2 (R11 F3: collides with derive `b = 2`).
        let _u2 = b.declare_fn(0, true, |_| num_bytes(2.0));
        // Uncalled leaf interning platform color, segment width, theme color,
        // command name, and send source (R8 #1, R9 #1, R11 F1, R11 F2).
        let u_strings = b.declare_fn(0, true, |b| {
            let c = b.str(COLOR);
            let s = b.str(SEGMENT);
            let t = b.str(THEME_OLD);
            let cmd = b.str("uncalled.command");
            let mut a = Asm::new();
            a.str(c)
                .simple(Opcode::Pop)
                .str(s)
                .simple(Opcode::Pop)
                .str(t)
                .simple(Opcode::Pop)
                .command(cmd, 0)
                .simple(Opcode::Unit);
            a.finish()
        });
        // Uncalled chain calling another uncalled function (and a live one if present).
        let _u_chain = b.declare_fn(1, true, move |b| {
            let mut a = Asm::new();
            let inner = b.emit_fn(u_strings);
            a.call_fn(inner, 0);
            if let Some(live) = live_callee {
                let lid = b.emit_fn(live);
                a.simple(Opcode::Pop).call_fn(lid, 0);
            }
            a.finish()
        });
        // Uncalled invalid/void declaration never runs, so never triggers validation.
        let _u_void = b.declare_fn(0, false, |_| Vec::new());
    }

    #[derive(Clone, Copy, Debug)]
    enum Fixture {
        Empty,
        ThemeToken(&'static str),
        RichApp,
        BakedOnlyResourceLiterals,
        StandaloneInternedLiterals,
        InternedPlusBakedLiterals,
        DerivesOneAndTwo,
        LiveFnChain,
    }

    let build_fresh = |fixture: Fixture, with_uncalled: bool| -> Plan {
        let mut b = PlanBuilder::new(0x1110, 1);
        if with_uncalled {
            declare_uncalled_suite(&mut b, None);
        }
        let mut live_pending = None;
        match fixture {
            Fixture::Empty => {}
            Fixture::ThemeToken(ink) => {
                let str_ty = b.primitive(TypeKind::String);
                b.theme_entry("ink", "", ink);
                if with_uncalled {
                    declare_uncalled_suite(&mut b, None);
                }
                let kept = b.constant(&Value::str("#222222ff"));
                b.derive("border_color", str_ty, kept);
            }
            Fixture::RichApp => {
                let num = b.primitive(TypeKind::Number);
                let str_ty = b.primitive(TypeKind::String);
                let label_code = b.constant(&Value::str("live-label"));
                b.derive("label", str_ty, label_code);
                let opt_num = b.option(num);
                let init_none = b.constant(&Value::Option(None));
                let slot = b.slot("draft#deadbeef", opt_num, init_none);
                let mut_id = b.mutation("save", slot, num);
                let cmd = b.str("live.command");
                let send = b.str("live.send");
                let mut act = Asm::new();
                act.command(cmd, 0)
                    .send(mut_id, send, 0)
                    .simple(Opcode::Unit);
                let act_code = b.code(act);
                b.action("go", &[], &[], act_code);
                b.theme_token(
                    "accent",
                    "",
                    "color(--display-p3 1 0 0)",
                    0,
                    &["color(--display-p3 0 1 0)"],
                );
                b.icon("icon.ok", "checkmark", "0 0 24 24", "M0 0h1Z", "");
                let route = b.route("detail", "/item/:id", None, false, false);
                b.set_route_pages(route, "pages", &[Value::str("page-arg")]);
                let expr = b.constant(&Value::Number(7.0));
                let bind = crate::BindingsRow {
                    kind: crate::BindingKind::Prop,
                    id: 0,
                    expr,
                    written: false,
                };
                b.node(0, None, None, 0, &[bind], &[], None);
            }
            Fixture::BakedOnlyResourceLiterals => {
                let str_ty = b.primitive(TypeKind::String);
                let _ = b.resource("r_c", "src", &[], str_ty, Some(&Value::str(COLOR)));
                let _ = b.resource("r_s", "src", &[], str_ty, Some(&Value::str(SEGMENT)));
            }
            Fixture::StandaloneInternedLiterals => {
                let _ = b.str(COLOR);
                let _ = b.str(SEGMENT);
            }
            Fixture::InternedPlusBakedLiterals => {
                let str_ty = b.primitive(TypeKind::String);
                let _ = b.str(COLOR);
                let _ = b.str(SEGMENT);
                let _ = b.resource("r_c", "src", &[], str_ty, Some(&Value::str(COLOR)));
                let _ = b.resource("r_s", "src", &[], str_ty, Some(&Value::str(SEGMENT)));
            }
            Fixture::DerivesOneAndTwo => {
                let num = b.primitive(TypeKind::Number);
                let c1 = b.constant(&Value::Number(1.0));
                if with_uncalled {
                    declare_uncalled_suite(&mut b, None);
                }
                let c2 = b.constant(&Value::Number(2.0));
                b.derive("a", num, c1);
                b.derive("b", num, c2);
            }
            Fixture::LiveFnChain => {
                let num = b.primitive(TypeKind::Number);
                let leaf = b.declare_fn(1, true, |_| num_bytes(5.0));
                live_pending = Some(leaf);
                let wrap = b.declare_fn(2, true, move |b| {
                    let lid = b.emit_fn(leaf);
                    let mut a = Asm::new();
                    a.call_fn(lid, 1);
                    a.finish()
                });
                let wid = b.emit_fn(wrap);
                let mut root = Asm::new();
                root.call_fn(wid, 0);
                let root_code = b.code(root);
                b.derive("live", num, root_code);
            }
        }
        if with_uncalled {
            declare_uncalled_suite(&mut b, live_pending);
        }
        b.finish().unwrap()
    };

    let fixtures = [
        Fixture::Empty,
        Fixture::ThemeToken(THEME_OLD),
        Fixture::ThemeToken(THEME_NEW),
        Fixture::RichApp,
        Fixture::BakedOnlyResourceLiterals,
        Fixture::StandaloneInternedLiterals,
        Fixture::InternedPlusBakedLiterals,
        Fixture::DerivesOneAndTwo,
        Fixture::LiveFnChain,
    ];

    for fixture in fixtures {
        let base = build_fresh(fixture, false);
        let with_uncalled = build_fresh(fixture, true);
        assert_eq!(with_uncalled, base, "fresh {fixture:?}");
        assert_eq!(
            with_uncalled.encode(),
            base.encode(),
            "fresh encode {fixture:?}"
        );
        assert_eq!(
            with_uncalled.structure(),
            base.structure(),
            "fresh structure {fixture:?}"
        );
        assert_eq!(
            with_uncalled.wire_code_pool(),
            base.wire_code_pool(),
            "fresh pool {fixture:?}"
        );
        assert_eq!(
            with_uncalled.strings, base.strings,
            "fresh strings {fixture:?}"
        );
        assert_eq!(
            with_uncalled.fn_count(),
            base.fn_count(),
            "fresh fn_count {fixture:?}"
        );
        assert_no_unnamed_bytes(&with_uncalled);

        // Reopen both owned and static-lent decoded copies, declare uncalled
        // functions, and assert exact byte-identity with zero body indexing.
        let wire = base.encode();
        for reopened_base in [
            Plan::decode(&wire).unwrap(),
            Plan::decode_static(wire.clone().leak()).unwrap(),
        ] {
            let mut r = PlanBuilder::from_plan(reopened_base);
            declare_uncalled_suite(&mut r, None);
            assert_eq!(r.body_intern_stats(), (0, 0, 0), "reopen {fixture:?}");
            let out = r.finish().unwrap();
            assert_eq!(out, base, "reopen {fixture:?}");
            assert_eq!(out.encode(), wire, "reopen encode {fixture:?}");
            assert_eq!(
                out.structure(),
                base.structure(),
                "reopen structure {fixture:?}"
            );
        }
    }

    // Explicitly verify Round 11 Finding 3 offsets and Round 8 #1 theme-only edit.
    let d12 = build_fresh(Fixture::DerivesOneAndTwo, true);
    assert_eq!(d12.derives[0].body, crate::Code { offset: 0, len: 10 });
    assert_eq!(
        d12.derives[1].body,
        crate::Code {
            offset: 10,
            len: 10
        }
    );

    let t_old = build_fresh(Fixture::ThemeToken(THEME_OLD), true);
    let t_new = build_fresh(Fixture::ThemeToken(THEME_NEW), true);
    assert_eq!(t_old.structure(), t_new.structure());
}
