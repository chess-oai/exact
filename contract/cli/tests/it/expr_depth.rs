//! Lowering expression recursion depth bounds on a 2 MiB debug thread.

fn on_small_stack<F, R>(f: F) -> R
where
    F: FnOnce() -> R + Send + 'static,
    R: Send + 'static,
{
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(f)
        .expect("spawn 2 MiB thread")
        .join()
        .expect("2 MiB thread completed without stack overflow")
}

/// Deep inlined child-derive chains (`QUEUE.md`: 65+ derives on a 2 MiB debug
/// stack) and max-depth parsed expressions compile without overflowing, while
/// expressions that exceed lowering's declared depth limit return
/// `lower-expr-depth`.
#[test]
fn expression_lowering_depth_is_bounded_on_a_small_stack() {
    let child_derive_chain = |n: usize| {
        let mut s = String::from(
            "component App\n  state seed = 1\n  view\n    Child(seed=seed)\n\ncomponent Child\n  props\n    seed: number\n  derive d0 = seed\n",
        );
        for i in 1..n {
            s.push_str(&format!("  derive d{i} = d{} + 1\n", i - 1));
        }
        s.push_str(&format!("  view\n    text `${{d{}}}`\n", n - 1));
        s
    };

    // Each fn wraps the next call in 8 unary negations (within syntax's per-expression
    // nesting bound of 64) and chains 20 fns (within MAX_FN_DEPTH = 32), producing
    // lowering recursion > 128 levels.
    let nested_fn_exprs = |fns: usize, wraps: usize| {
        let mut s = String::new();
        for i in 0..fns {
            let body = if i + 1 == fns {
                "x".to_owned()
            } else {
                format!("f{}(x)", i + 1)
            };
            let wrapped = format!("{}{body}{}", "(-(".repeat(wraps), "))".repeat(wraps));
            s.push_str(&format!("fn f{i}(x: number): number = {wrapped}\n"));
        }
        s.push_str("component App\n  state n = 1\n  view\n    text `${f0(n)}`\n");
        s
    };

    // Component prop substitution stacking 8 levels of 20 unary negations (each within
    // syntax's per-expression nesting bound of 64) produces a genuinely nested expression
    // > 128 levels deep.
    let deep_substituted_props = |levels: usize, wraps: usize| {
        let mut s = String::from("component App\n  state n = 1\n  view\n    C0(x=n)\n\n");
        let expr = format!("{}x{}", "-(".repeat(wraps), ")".repeat(wraps));
        for i in 0..levels {
            if i + 1 == levels {
                s.push_str(&format!(
                    "component C{i}\n  props\n    x: number\n  view\n    text `${{{expr}}}`\n"
                ));
            } else {
                s.push_str(&format!(
                    "component C{i}\n  props\n    x: number\n  view\n    C{}(x={expr})\n\n",
                    i + 1
                ));
            }
        }
        s
    };

    // 98 chained additions inside a template sits right at syntax's MAX_TREE_DEPTH = 100.
    let mut wide_add = String::from("component App\n  state n = 1\n  view\n    text `${n");
    for _ in 0..98 {
        wide_add.push_str(" + 1");
    }
    wide_add.push_str("}`\n");

    let d65 = child_derive_chain(65);
    let d95 = child_derive_chain(95);
    let fn_ok = nested_fn_exprs(10, 4);
    let fn_over = nested_fn_exprs(20, 8);
    let prop_over = deep_substituted_props(8, 20);
    let prop_huge = deep_substituted_props(10, 20);

    on_small_stack(move || {
        contract::compile(&d65).expect("65 inlined child derives fit on a 2 MiB debug stack");
        contract::compile(&d95).expect("95 inlined child derives fit on a 2 MiB debug stack");
        contract::compile(&wide_add).expect("100-deep expression compiles on a 2 MiB debug stack");
        contract::compile(&fn_ok).expect("moderately nested fn expressions compile");

        let err = contract::compile(&fn_over).expect_err("deep nested fn expressions refused");
        assert_eq!(err.id, "lower-expr-depth", "{err}");

        let err = contract::compile(&prop_over).expect_err("deep prop-substituted expr refused");
        assert_eq!(err.id, "lower-expr-depth", "{err}");

        let err = contract::compile(&prop_huge).expect_err("huge prop-substituted expr refused");
        assert_eq!(err.id, "type-expr-depth", "{err}");
    });
}
