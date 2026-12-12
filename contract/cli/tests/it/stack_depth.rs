//! A 2 MiB debug-thread depth regression and a manual pass-by-pass probe.

fn nested_view_source(sites: usize) -> String {
    let mut source = String::from("component App\n  view\n");
    for level in 0..sites {
        source.push_str(&" ".repeat(4 + level * 2));
        source.push_str("column\n");
    }
    source
}

fn nested_branch_source(branches: usize, kind: &str, wrapped: bool) -> String {
    let mut source = String::from("component App\n  view\n");
    if wrapped {
        source.push_str("    column\n");
    }
    let base = if wrapped { 6 } else { 4 };
    for level in 0..branches {
        let indent = " ".repeat(base + level * if kind == "match" { 4 } else { 2 });
        if kind == "match" {
            source.push_str(&format!("{indent}match some(1)\n{indent}  case some(x)\n"));
        } else {
            source.push_str(&format!("{indent}if true\n"));
        }
    }
    source.push_str(&" ".repeat(base + branches * if kind == "match" { 4 } else { 2 }));
    source.push_str("text \"leaf\"\n");
    if kind == "match" {
        for level in (0..branches).rev() {
            let indent = " ".repeat(base + level * 4);
            source.push_str(&format!(
                "{indent}  case none\n{indent}    text \"other\"\n"
            ));
        }
    }
    source
}

fn nested_button_source(buttons: usize) -> String {
    let mut source = String::from("component App\n  view\n");
    for level in 0..buttons {
        source.push_str(&" ".repeat(4 + level * 2));
        source.push_str("button \"ok\"\n");
    }
    source
}

fn deep_component_source() -> String {
    let mut source = nested_view_source(254);
    source.push_str(&" ".repeat(4 + 254 * 2));
    source.push_str("Child()\ncomponent Child\n  view\n");
    for level in 0..255 {
        source.push_str(&" ".repeat(4 + level * 2));
        source.push_str("column\n");
    }
    source.push_str(&" ".repeat(4 + 255 * 2));
    source.push_str("text \"leaf\"\n");
    source
}

fn deep_slot_fill_source() -> String {
    let mut source = nested_view_source(254);
    source.push_str(&" ".repeat(4 + 254 * 2));
    source.push_str("Child()\ncomponent Child\n  view\n    Frame()\n");
    for level in 0..254 {
        source.push_str(&" ".repeat(6 + level * 2));
        source.push_str("column\n");
    }
    source.push_str(&" ".repeat(6 + 254 * 2));
    source.push_str("text \"leaf\"\n");
    source.push_str("component Frame\n  slot\n  view\n    column\n      children\n");
    source
}

fn deep_forwarded_slot_fill_source() -> String {
    deep_slot_fill_source().replace(
        "component Frame\n  slot\n  view\n    column\n      children\n",
        "component Frame\n  slot\n  view\n    Pass()\n      children\ncomponent Pass\n  slot\n  view\n    children\n",
    )
}

fn component_chain_source(components: usize, sites_each: usize) -> String {
    let mut source = String::new();
    for component in 0..components {
        let name = if component == 0 {
            "App".to_owned()
        } else {
            format!("C{component}")
        };
        source.push_str(&format!("component {name}\n  view\n"));
        for level in 0..sites_each {
            source.push_str(&" ".repeat(4 + level * 2));
            source.push_str("column\n");
        }
        source.push_str(&" ".repeat(4 + sites_each * 2));
        if component + 1 == components {
            source.push_str("text \"leaf\"\n");
        } else {
            source.push_str(&format!("C{}()\n", component + 1));
        }
    }
    source
}

fn assert_small_stack(cases: Vec<(String, Option<&'static str>)>) -> std::time::Duration {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(move || {
            let started = crate::ThreadCpu::start();
            for (source, refused) in cases {
                match (contract::compile(&source), refused) {
                    (Ok(_), None) => {}
                    (Err(error), Some(id)) => assert_eq!(error.id, id, "{error}"),
                    (result, expected) => {
                        panic!("expected {expected:?}, got {:?}", result.map(|_| ()))
                    }
                }
            }
            started.elapsed()
        })
        .unwrap()
        .join()
        .unwrap()
}

#[test]
fn deep_columns_fit_a_small_stack() {
    assert_small_stack(vec![
        (nested_view_source(256), None),
        (nested_view_source(257), Some("syntax-view-depth")),
    ]);
}

/// The lexer finds a template's end before the parser counts its depth, so
/// its scan must not take a native frame for each level of nesting.
#[test]
fn deep_templates_fit_a_small_stack() {
    let nested = |levels: usize| {
        let mut e = "\"x\"".to_owned();
        for _ in 0..levels {
            e = format!("`${{{e}}}`");
        }
        format!("component App\n  view\n    text {e}\n")
    };
    // Escaped backticks and `${`, and braces in a string, close nothing.
    let escapes = "component App\n  state n = 1\n  view\n    text `a \\` \\${ ${`b ${\"}{\" + `${n}`} \\${`} c`\n";
    assert_small_stack(vec![
        (nested(8), None),
        (escapes.to_owned(), None),
        (nested(64), Some("syntax-expression-depth")),
        (nested(100_000), Some("syntax-expression-depth")),
    ]);
}

#[test]
fn deep_matches_fit_a_small_stack() {
    assert_small_stack(vec![
        (nested_branch_source(254, "match", true), None),
        (
            nested_branch_source(255, "match", true),
            Some("syntax-view-depth"),
        ),
    ]);
}

#[test]
fn deep_whens_fit_a_small_stack() {
    assert_small_stack(vec![
        (nested_branch_source(254, "when", true), None),
        (
            nested_branch_source(255, "when", true),
            Some("syntax-view-depth"),
        ),
    ]);
}

#[test]
fn implicit_button_text_uses_a_site() {
    assert_small_stack(vec![
        (nested_button_source(255), None),
        (nested_button_source(256), Some("syntax-view-depth")),
    ]);
}

#[test]
fn component_uses_fit_a_small_stack() {
    assert_small_stack(vec![
        (component_chain_source(8, 15), None),
        (deep_component_source(), Some("syntax-inline-depth")),
        (deep_slot_fill_source(), Some("syntax-inline-depth")),
        (
            deep_forwarded_slot_fill_source(),
            Some("syntax-inline-depth"),
        ),
        (component_chain_source(17, 15), None),
        (component_chain_source(40, 60), Some("syntax-inline-depth")),
    ]);
}

#[test]
fn discarded_slot_fill_does_not_consume_expanded_site_depth() {
    let mut source = String::from(
        "component App\n  view\n    column\n      column\n        Child()\ncomponent Child\n  view\n    Discard()\n",
    );
    for level in 0..255 {
        source.push_str(&" ".repeat(6 + level * 2));
        source.push_str("column\n");
    }
    source.push_str("component Discard\n  slot\n  view\n    text \"ok\"\n");
    assert_small_stack(vec![(source, None)]);
}

#[test]
fn discarded_slot_fill_under_deep_callers_fits_a_small_stack() {
    let mut source = nested_view_source(255);
    source.push_str(&" ".repeat(4 + 255 * 2));
    source.push_str("P1()\n");
    for component in 1..=29 {
        source.push_str(&format!(
            "component P{component}\n  view\n    {}()\n",
            if component == 29 {
                "Host".to_owned()
            } else {
                format!("P{}", component + 1)
            }
        ));
    }
    source.push_str("component Host\n  view\n    Discard()\n");
    for level in 0..255 {
        source.push_str(&" ".repeat(6 + level * 2));
        source.push_str("column\n");
    }
    source.push_str("component Discard\n  slot\n  view\n    text \"ok\"\n");
    assert_small_stack(vec![(source, None)]);
}

#[test]
fn children_under_a_slotless_component_are_refused_before_they_are_copied() {
    let mut source = nested_view_source(255);
    source.push_str(&" ".repeat(4 + 255 * 2));
    source.push_str("P1()\n");
    for component in 1..=29 {
        source.push_str(&format!(
            "component P{component}\n  view\n    {}()\n",
            if component == 29 {
                "Host".to_owned()
            } else {
                format!("P{}", component + 1)
            }
        ));
    }
    source.push_str("component Host\n  view\n    Plain()\n");
    for level in 0..255 {
        source.push_str(&" ".repeat(6 + level * 2));
        source.push_str("column\n");
    }
    source.push_str("component Plain\n  view\n    text \"ok\"\n");
    assert_small_stack(vec![(source, Some("syntax-no-slot"))]);
}

#[test]
fn recursive_empty_slot_fills_are_bounded() {
    let mut source = String::from(
        "component App\n  view\n    Recursive()\ncomponent Recursive\n  slot\n  view\n",
    );
    for level in 0..128 {
        source.push_str(&" ".repeat(4 + level * 2));
        source.push_str("column\n");
    }
    let indent = " ".repeat(4 + 128 * 2);
    source.push_str(&format!("{indent}Recursive()\n{indent}Recursive()\n"));
    let took = assert_small_stack(vec![(source, Some("syntax-inline-depth"))]);
    assert!(
        took < std::time::Duration::from_secs(5),
        "empty recursive fills took {took:?}"
    );
}

// Run in a separate test process for each pass/depth: a stack overflow aborts
// the process, so a caller can binary-search the last successful depth.
#[test]
#[ignore = "manual stack-depth probe"]
fn probe_view_pass_on_a_small_stack() {
    let Ok(pass) = std::env::var("EXACT_STACK_PASS") else {
        return;
    };
    let sites: usize = std::env::var("EXACT_STACK_DEPTH").unwrap().parse().unwrap();
    let stack_kib: usize =
        std::env::var("EXACT_STACK_KIB").map_or(2048, |value| value.parse().unwrap());
    let source = match std::env::var("EXACT_STACK_KIND").as_deref() {
        Ok("match") => nested_branch_source(sites, "match", true),
        Ok("when") => nested_branch_source(sites, "when", true),
        Ok("slot") => deep_slot_fill_source(),
        _ => nested_view_source(sites),
    };
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let small = |f: &mut (dyn FnMut() + Send)| {
                std::thread::scope(|scope| {
                    std::thread::Builder::new()
                        .stack_size(stack_kib << 10)
                        .spawn_scoped(scope, f)
                        .unwrap()
                        .join()
                        .unwrap();
                });
            };
            if pass == "parse" {
                small(&mut || {
                    contract_syntax::parse(&source).unwrap();
                });
                return;
            }
            let file = contract_syntax::parse(&source).unwrap();
            if pass == "inline" {
                small(&mut || {
                    contract_syntax::inline(&file).unwrap();
                });
                return;
            }
            if pass == "types" {
                small(&mut || {
                    contract_types::check_all(&file, false, contract_lower::tags::style, None)
                        .unwrap();
                });
                return;
            }
            let checked =
                contract_types::check_all(&file, false, contract_lower::tags::style, None).unwrap();
            if pass == "analyze" {
                small(&mut || {
                    contract_analyze::check_all(&checked).unwrap();
                });
                return;
            }
            let analysis = contract_analyze::check_all(&checked).unwrap();
            if pass == "lower" {
                small(&mut || {
                    contract_lower::lower_all(
                        &checked,
                        &analysis,
                        contract_lower::Roots::default(),
                        false,
                        contract_lower::Profile::Web,
                        None,
                    )
                    .unwrap();
                });
                return;
            }
            if pass == "plan" {
                let plan = contract_lower::lower_all(
                    &checked,
                    &analysis,
                    contract_lower::Roots::default(),
                    false,
                    contract_lower::Profile::Web,
                    None,
                )
                .unwrap()
                .0;
                small(&mut || {
                    exact_plan::builder::PlanBuilder::from_plan(plan.clone())
                        .finish()
                        .unwrap();
                });
                return;
            }
            panic!("unknown stack pass {pass}");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// A component that uses itself, directly or through another, is refused at
/// the use, before expansion: two such uses doubled the expansion for 32
/// levels (gigabytes, never finishing). A component nested in its own slot's
/// fill is not recursion and compiles.
#[test]
fn a_component_that_uses_itself_is_refused_at_once() {
    let started = crate::ThreadCpu::start();
    let twice = "component App\n  view\n    Tree(n=1)\n\ncomponent Tree\n  props\n    n: number\n  view\n    column\n      text `${n}`\n      Tree(n=n + 1)\n      Tree(n=n + 2)\n";
    let e = contract::compile(twice).expect_err("recursion is refused");
    assert_eq!(e.id, "syntax-inline-depth");
    assert!(e.message.contains("`Tree` uses itself"), "{}", e.message);
    let mutual = "component App\n  view\n    A()\n\ncomponent A\n  view\n    column\n      B()\n      B()\n\ncomponent B\n  view\n    column\n      A()\n      A()\n";
    let e = contract::compile(mutual).expect_err("a cycle is refused");
    assert!(
        e.message.contains("`A` uses itself (through `B`)"),
        "{}",
        e.message
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let nested = "component App\n  view\n    Card()\n      Card()\n        text \"inner\"\n\ncomponent Card\n  slot\n  view\n    column\n      children\n";
    contract::compile(nested).expect("a component in its own fill is not recursion");
}

#[test]
fn child_derive_dags_and_long_derive_chains_fit_a_small_stack() {
    let mut conditional = String::from(
        "component App\n  view\n    Child(flag=true)\ncomponent Child\n  props\n    flag: bool\n  derive d0 = flag ? 1 : 0\n",
    );
    for i in 1..=25 {
        let p = i - 1;
        conditional.push_str(&format!(
            "  derive d{i} = (flag ? d{p} : 0) + (flag ? d{p} : 0)\n"
        ));
    }
    conditional.push_str("  view\n    text `${d25}`\n");

    let linear_child = |n: usize, reverse: bool| {
        let mut lines: Vec<String> = (0..n)
            .map(|i| {
                if i == 0 {
                    "  derive d0 = 1\n".to_owned()
                } else {
                    format!("  derive d{i} = d{} + 1\n", i - 1)
                }
            })
            .collect();
        if reverse {
            lines.reverse();
        }
        format!(
            "component App\n  view\n    Child()\ncomponent Child\n{}  view\n    text `${{d{}}}`\n",
            lines.concat(),
            n - 1
        )
    };
    let linear_root = |n: usize, reverse: bool| {
        let mut lines: Vec<String> = (0..n)
            .map(|i| {
                if i == 0 {
                    "  derive d0 = 1\n".to_owned()
                } else {
                    format!("  derive d{i} = d{} + 1\n", i - 1)
                }
            })
            .collect();
        if reverse {
            lines.reverse();
        }
        format!(
            "component App\n{}  view\n    text `${{d{}}}`\n",
            lines.concat(),
            n - 1
        )
    };
    let took = assert_small_stack(vec![
        (conditional, Some("syntax-derive-size")),
        (linear_child(3_000, false), Some("syntax-derive-depth")),
        (linear_child(3_000, true), Some("syntax-derive-depth")),
        (linear_root(3_000, false), None),
        (linear_root(3_000, true), None),
    ]);
    assert!(
        took < std::time::Duration::from_secs(10),
        "derive chains took {took:?}"
    );
}

#[test]
fn deep_types_statements_and_test_json_fit_a_small_stack() {
    let deep_lists = format!(
        "shape S\n  x: string{}\ncomponent App\n  view\n    text \"x\"\n",
        "[]".repeat(20_000)
    );
    let deep_options = format!(
        "shape S\n  x: {}string{}\ncomponent App\n  view\n    text \"x\"\n",
        "option<".repeat(3_000),
        ">".repeat(3_000)
    );
    let deep_retired_lists = format!(
        "shape S\n  x: {}string{}\ncomponent App\n  view\n    text \"x\"\n",
        "list<".repeat(3_000),
        ">".repeat(3_000)
    );
    let combined_type = format!(
        "shape S\n  x: option<string{}>{}\ncomponent App\n  view\n    text \"x\"\n",
        "[]".repeat(65),
        "[]".repeat(65)
    );
    let else_if_chain = |branches: usize| {
        let mut s = String::from(
            "component App\n  state n = 0\n  action run\n    if n == 0\n      n = 1\n",
        );
        for i in 1..branches {
            s.push_str(&format!("    else if n == {i}\n      n = {}\n", i + 1));
        }
        s.push_str("  view\n    text `${n}`\n");
        s
    };
    let nested_ifs = |depth: usize| {
        let mut s = String::from("component App\n  state n = 0\n  action run\n");
        for level in 0..depth {
            s.push_str(&" ".repeat(4 + level * 2));
            s.push_str("if n >= 0\n");
        }
        s.push_str(&" ".repeat(4 + depth * 2));
        s.push_str("n = 1\n  view\n    text `${n}`\n");
        s
    };
    let nested_matches = |depth: usize| {
        let mut s = String::from("component App\n  state n = 0\n  action run\n");
        for level in 0..depth {
            let indent = " ".repeat(4 + level * 4);
            s.push_str(&format!("{indent}match some(1)\n{indent}  case some(v)\n"));
        }
        s.push_str(&" ".repeat(4 + depth * 4));
        s.push_str("n = 1\n");
        for level in (0..depth).rev() {
            let indent = " ".repeat(4 + level * 4);
            s.push_str(&format!("{indent}  case none\n{indent}    n = 0\n"));
        }
        s.push_str("  view\n    text `${n}`\n");
        s
    };
    // A value `match` is an `else if` chain once parsed, with no statement
    // depth: the refusal of a long chain recommends it.
    let value_match = |arms: usize| {
        let mut s = String::from("component App\n  state n = 0\n  action run\n    match n\n");
        for i in 0..arms {
            s.push_str(&format!("      case {i}\n        n = {}\n", i + 1));
        }
        s.push_str("  view\n    text `${n}`\n");
        s
    };
    let max_type_lists = format!(
        "shape S\n  x: string{}\ncomponent App\n  view\n    text \"x\"\n",
        "[]".repeat(128)
    );
    let over_type_lists = format!(
        "shape S\n  x: string{}\ncomponent App\n  view\n    text \"x\"\n",
        "[]".repeat(129)
    );
    assert_small_stack(vec![
        (max_type_lists, Some("type-too-deep")),
        (over_type_lists, Some("syntax-type-depth")),
        (deep_lists, Some("syntax-type-depth")),
        (deep_options, Some("syntax-type-depth")),
        (deep_retired_lists, Some("syntax-type-depth")),
        (combined_type, Some("syntax-type-depth")),
        (else_if_chain(63), None),
        (else_if_chain(64), Some("syntax-statement-depth")),
        (else_if_chain(3_000), Some("syntax-statement-depth")),
        (nested_ifs(63), None),
        (nested_ifs(64), Some("syntax-statement-depth")),
        (nested_ifs(3_000), Some("syntax-statement-depth")),
        (nested_matches(63), None),
        (nested_matches(64), Some("syntax-statement-depth")),
        (nested_matches(3_000), Some("syntax-statement-depth")),
        (value_match(256), None),
    ]);
    // The refusal of a chain says that `else if` nests, and what does not.
    let message = |src: String| contract::compile(&src).expect_err("refused").message;
    assert_eq!(
        message(else_if_chain(64)),
        "statements nest more than 64 levels deep, 63 of them `else if`s: each `else if` is an `if` inside the `else` before it. To choose by one value, write a value `match` (`match key`, then a `case \"a\"` arm for each), whose arms do not nest"
    );
    assert_eq!(
        message(nested_ifs(64)),
        "statements nest more than 64 levels deep"
    );
    // One `else if`, at the bottom of 62 nested `if`s.
    let mut one = nested_ifs(62).replace("  view\n    text `${n}`\n", "");
    one = one.trim_end_matches("n = 1\n").to_string();
    let indent = " ".repeat(4 + 62 * 2);
    one += &format!("if n == 0\n{indent}  n = 1\n{indent}else if n == 1\n{indent}  n = 2\n  view\n    text `${{n}}`\n");
    assert_eq!(
        message(one),
        "statements nest more than 64 levels deep, one of them an `else if`: each `else if` is an `if` inside the `else` before it. To choose by one value, write a value `match` (`match key`, then a `case \"a\"` arm for each), whose arms do not nest"
    );

    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let max_json = format!(
                "test \"max\"\n  answer source s with {}{}\n",
                "[".repeat(128),
                "]".repeat(128)
            );
            contract_syntax::parse(&max_json).unwrap();
            let over_json = format!(
                "test \"over\"\n  answer source s with {}{}\n",
                "[".repeat(129),
                "]".repeat(129)
            );
            assert_eq!(
                contract_syntax::parse(&over_json).unwrap_err().id,
                "syntax-json-depth"
            );
            let nested_json = format!("{}{}", "[".repeat(3_000), "]".repeat(3_000));
            for step in [
                format!("answer source s with {nested_json}"),
                format!("request POST \"/x\" {nested_json}"),
            ] {
                let src = format!("test \"deep\"\n  {step}\n");
                let err = contract_syntax::parse(&src).unwrap_err();
                assert_eq!(err.id, "syntax-json-depth", "{err}");
            }
            let ok =
                "test \"nested\"\n  answer source s with [[1, 2], {\"a\": [true, null, -3]}]\n";
            let file = contract_syntax::parse(ok).unwrap();
            let contract_syntax::Step::AnswerSource { value, .. } = &file.tests[0].steps[0] else {
                panic!("expected AnswerSource");
            };
            assert_eq!(value, "[[1,2],{\"a\":[true,null,-3]}]");
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Describing an action that grows too large walks its whole call graph,
/// which a chain makes as long as the file, without a frame for each call.
#[test]
fn a_long_chain_of_oversized_calls_fits_a_small_stack() {
    let mut src = String::from("component App\n  state n = 0\n  action pad\n");
    src += &"    n = 1\n".repeat(1024);
    for i in 0..3_000 {
        src += &format!("  action a{i}\n    pad()\n    a{}()\n", i + 1);
    }
    src += "  action a3000\n    n = 1\n  view\n    text \"ok\"\n";
    assert_small_stack(vec![(src, Some("syntax-call-size"))]);
}

/// Large value `match` statements compile linearly on a 2 MiB stack and
/// execute accurately (#4077).
#[test]
fn a_large_value_match_compiles_linearly_on_a_small_stack_and_runs() {
    let make = |arms: usize| {
        let mut s = String::from(
            "component App\n  state k: string = \"\"\n  state n: number = 0\n  action pick(x: string)\n    match x\n",
        );
        for i in 1..=arms {
            s.push_str(&format!("      case \"k{i}\"\n        n = {i}\n"));
        }
        s.push_str(
            "      else\n        n = 0\n  view\n    column\n      button \"go\" press=pick(k)\n",
        );
        s
    };

    let plan = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let src_4k = make(4_096);
            let (res_4k, warns_4k) = contract::compile_warned(&src_4k);
            assert!(warns_4k.is_empty(), "unexpected warnings: {warns_4k:?}");
            let plan_4k = res_4k.expect("4,096-arm value match compiles");

            let t0 = std::time::Instant::now();
            let src_8k = make(8_192);
            let (res_8k, warns_8k) = contract::compile_warned(&src_8k);
            assert!(warns_8k.is_empty(), "unexpected warnings: {warns_8k:?}");
            let _plan_8k = res_8k.expect("8,192-arm value match compiles");
            // Generous bound for unoptimized debug builds while catching superlinear regressions.
            assert!(
                t0.elapsed() < std::time::Duration::from_secs(10),
                "8,192-arm value match took {:?}",
                t0.elapsed()
            );
            plan_4k
        })
        .unwrap()
        .join()
        .unwrap();

    let mut runner = exact_runner::Runner::boot(
        plan,
        crate::source::boxed(crate::source::NoData),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for (key, expected) in [
        ("k1", 1.0),
        ("k2048", 2048.0),
        ("k4096", 4096.0),
        ("other", 0.0),
    ] {
        runner
            .act("pick", vec![exact_plan::Value::str(key)])
            .unwrap();
        assert_eq!(
            runner.slot("n"),
            Some(&exact_plan::Value::Number(expected)),
            "case {key}"
        );
    }
}
