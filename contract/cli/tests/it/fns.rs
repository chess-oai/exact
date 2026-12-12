//! LLP 1017 P5: `fn` in Contract, expanded inline, proven on the runner.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, PropValue};
use exact_plan::Value;
use exact_runner::Runner;
use std::path::Path;

fn corpus(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn a_fn_is_a_pure_expression_over_its_parameters_expanded_where_called() {
    let plan = contract::compile(&corpus("fn.contract")).unwrap();
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.derive("price"), Some(&Value::str("$12")));
    assert_eq!(r.derive("label"), Some(&Value::str("yes")));
    r.act("flip", vec![]).unwrap();
    assert_eq!(r.derive("label"), Some(&Value::str("no")));
    r.act("bump", vec![]).unwrap();
    assert_eq!(r.slot("cents"), Some(&Value::Number(5000.0)));
    assert_eq!(r.derive("price"), Some(&Value::str("$50")));
    let k = r.kernel();
    let key = k.find_by_test_id("quad")[0];
    let text = k
        .node_by_key(key)
        .unwrap()
        .props
        .iter()
        .find_map(|(id, v)| match v {
            PropValue::Str(s) if id.name() == "text" => Some(s.to_string()),
            _ => None,
        });
    assert_eq!(text.as_deref(), Some("12"));
}

#[test]
fn a_fn_sees_only_its_parameters_and_is_typed_like_a_roster_call() {
    let src = "fn f(n: number): number = n + cents\ncomponent A\n  state cents = 1\n  view\n    text `${f(1)}`\n";
    let e = contract::compile(src).unwrap_err();
    assert_eq!(e.id, "type-unknown-name", "{e}");
    let src = "fn f(n: number): number = n\ncomponent A\n  view\n    text `${f(\"a\")}`\n";
    let e = contract::compile(src).unwrap_err();
    assert_eq!(e.id, "type-argument", "{e}");
    let src = "fn f(n: number): number = n\ncomponent A\n  view\n    text `${f(1, 2)}`\n";
    let e = contract::compile(src).unwrap_err();
    assert_eq!(e.id, "type-arity", "{e}");
}

#[test]
fn scoped_actions_and_action_props_keep_their_names_when_the_roster_grows() {
    // @ref LLP 1038 D3 — `open` already names actions in the shipped readers.
    let plan = contract::compile(
        r#"component App
  state selected = ""
  action open(value: string)
    selected = value
  view
    column
      button "Direct" testId="direct" press=open("direct")
      Row(open=open)
component Row
  props
    open: action
  view
    button "Prop" testId="prop" press=open("prop")
"#,
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for id in ["direct", "prop"] {
        let key = r.kernel().find_by_test_id(id)[0];
        let view = r.kernel().node_by_key(key).unwrap().id;
        r.dispatch(view, exact_runner::Event::Press).unwrap();
        assert_eq!(r.slot("selected"), Some(&Value::str(id)));
    }
}

/// An action is in its own component's scope only (LLP 1089 D1): a child's
/// call of a standard function keeps that meaning in the expanded root,
/// whose own action of the name would otherwise capture it, in a derive, an
/// action's body and the view alike.
#[test]
fn a_childs_call_is_never_the_roots_action_of_that_name() {
    let child = r#"component Child
  state m = 0
  derive r = round(2.5)
  action go
    m = round(m + 1.5)
  view
    text `${r}` testId="r"
    button press=go testId="go"
      text `${m} ${round(0.4)}` testId="m"
"#;
    let root = r#"component App
  state n = 0
  action round(by: number)
    n = n + by
  view
    column
      button press=round(1) testId="inc"
        text `${n}`
      Child()
"#;
    let plan = contract::compile(&format!("{root}{child}")).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let text = |r: &Runner<Source>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let node = r.kernel().node_by_key(key).unwrap();
        node.props.iter().find_map(|(id, v)| match v {
            PropValue::Str(s) if id.name() == "text" => Some(s.to_string()),
            _ => None,
        })
    };
    assert_eq!(text(&r, "r").as_deref(), Some("3"));
    for id in ["go", "go", "inc"] {
        let key = r.kernel().find_by_test_id(id)[0];
        let view = r.kernel().node_by_key(key).unwrap().id;
        r.dispatch(view, exact_runner::Event::Press).unwrap();
    }
    // round(0 + 1.5) is 2, then round(2 + 1.5) is 4.
    assert_eq!(text(&r, "m").as_deref(), Some("4 0"));
    assert_eq!(r.slot("n"), Some(&Value::Number(1.0)));
    // The root's own call still names its action.
    let own = root.replace("Child()", "text `${round(2.5)}`");
    let e = contract::compile(&format!("{own}{child}")).unwrap_err();
    assert_eq!(e.id, "type-template-part", "{e}");
}

/// A call that fails to type against an action or `fn` named like a
/// standard function says the name is the app's (the euxy port's action
/// `sortBy(key)` beside a `derive` calling the standard `sortBy`).
#[test]
fn a_refused_call_of_a_name_that_shadows_a_standard_function_says_so() {
    let shadowed = |src: &str, id: &str, line: u32, kind: &str| {
        let e = contract::compile(src).unwrap_err();
        assert_eq!(e.id, id, "{e}");
        let note = format!(
            "`sortBy` here is your {kind} at line {line}, which shadows the standard function `sortBy`"
        );
        assert!(e.message.contains(&note), "{e}");
    };
    let rows = "shape Row\n  n: number\n";
    let action = format!(
        "{rows}component App\n  state rows = [Row(n=1)]\n  state key = \"\"\n  derive sorted = sortBy(rows, r => r.n, \"desc\")\n  action sortBy(k: string)\n    key = k\n  view\n    text `${{sorted.length}}`\n"
    );
    shadowed(&action, "type-arity", 7, "action");
    let action = action.replace("sortBy(rows, r => r.n, \"desc\")", "sortBy(1)");
    shadowed(&action, "type-argument", 7, "action");
    let fun = format!(
        "{rows}fn sortBy(k: string): string = k\ncomponent App\n  state rows = [Row(n=1)]\n  view\n    text `${{sortBy(rows, r => r.n).length}}`\n"
    );
    shadowed(&fun, "type-arity", 3, "`fn`");
    // Another component's string prop of the name is no part of it.
    let other = "component Row\n  props\n    sortBy: string\n  view\n    text sortBy\n";
    shadowed(&format!("{fun}{other}"), "type-arity", 3, "`fn`");
    // A child's action, lifted into the root as `sortBy#1`, is found under its own name.
    let lifted = "component App\n  view\n    Used()\ncomponent Used\n  state n = 0\n  action sortBy(k: number)\n    n = k\n  view\n    Child(sortBy=sortBy)\ncomponent Child\n  props\n    sortBy: action\n  view\n    button \"x\" press=sortBy(\"wrong\")\n";
    shadowed(lifted, "type-argument", 6, "action");
    // With a second component declaring the name, which one it is goes unsaid.
    let twice = format!("{lifted}component AAA\n  state m = 0\n  action sortBy(k: number)\n    m = k\n  view\n    text \"a\"\n");
    let e = contract::compile(&twice).unwrap_err();
    assert_eq!(e.id, "type-argument", "{e}");
    assert!(!e.message.contains("here is your"), "{e}");
    // A name that shadows nothing says nothing more.
    let e = contract::compile(&action.replace("sortBy", "pick")).unwrap_err();
    assert!(!e.message.contains("shadows"), "{e}");
}

/// LLP 1088 D4 reads an initializer's call targets as `infer` resolves
/// them: a roster call or a file `fn` that shares a state's name is not
/// that state, and a state named like the roster call it starts from
/// compiles (Astra's batch 2 review). An action called there is still
/// refused.
#[test]
fn an_initializer_calls_the_roster_and_fns_not_states_of_that_name() {
    for src in [
        "component App\n  state length = \"abc\".length\n  view\n    text `${length}`\n",
        "fn twice(n: number): number = n * 2\ncomponent App\n  state twice = twice(2)\n  view\n    text `${twice}`\n",
        "fn twice(n: number): number = n * 2\ncomponent App\n  state n = twice(2)\n  state twice = 1\n  view\n    text `${n} ${twice}`\n",
    ] {
        if let Err(e) = contract::compile(src) {
            panic!("{src}\n{} {}", e.id, e.message);
        }
    }
    let e = contract::compile(
        "component App\n  state n = go()\n  action go\n    n = 1\n  view\n    text `${n}`\n",
    )
    .unwrap_err();
    assert_eq!(e.id, "type-initializer-scope", "{}", e.message);
}

/// An app's `fn` named like a standard function shadows the app's own
/// calls only. The calls the compiler writes for it stay the roster's:
/// `path()`'s segment encoding and a number parameter's text, the text
/// of a bound number on a range, a `progress` or an ARIA range value,
/// and the symbol-vs-raster tint guard on a dynamic `image`.
#[test]
fn a_fn_named_like_a_standard_function_never_takes_the_compilers_own_calls() {
    let plan = contract::compile(
        r##"routes nav
  home "/"
  item "/item/:id/:n"

fn encodeRouteSegment(s: string): string = "[" + s + "]"
fn toString(n: number): string = "N"
fn startsWith(s: string, p: string): string = s + ":" + p

component App
  state id = "a b"
  state v = 3
  state m = 10
  state pic = "symbol:heart"
  action toRaster
    pic = "https://example.com/a.png"
  view
    column
      text path("item", id, v) testId="path"
      text encodeRouteSegment(id) testId="own"
      text toString(v) testId="own-number"
      text startsWith("a", "b") testId="own-starts"
      progress value=v max=m testId="progress"
      text "x" role="slider" aria-valuenow=v testId="slider"
      button "Raster" press=toRaster testId="to-raster"
      image pic testId="pic" color="#0000ff" -exact-tint-color="#ff0000" alt="Pic"
"##,
    )
    .unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let prop = |r: &Runner<Source>, id: &str, name: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let node = r.kernel().node_by_key(key).unwrap();
        node.props.iter().find_map(|(p, v)| match v {
            PropValue::Str(s) if p.name() == name => Some(s.to_string()),
            _ => None,
        })
    };
    let tint = |r: &Runner<Source>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        r.kernel().node_by_key(key).unwrap().style.tint_color
    };
    assert_eq!(prop(&r, "path", "text").as_deref(), Some("/item/a%20b/3"));
    // The app's own calls are still its own.
    assert_eq!(prop(&r, "own", "text").as_deref(), Some("[a b]"));
    assert_eq!(prop(&r, "own-number", "text").as_deref(), Some("N"));
    assert_eq!(prop(&r, "own-starts", "text").as_deref(), Some("a:b"));
    assert_eq!(prop(&r, "progress", "value").as_deref(), Some("3"));
    assert_eq!(prop(&r, "progress", "max").as_deref(), Some("10"));
    assert_eq!(
        prop(&r, "slider", "accessibilityValueNow").as_deref(),
        Some("3")
    );
    // Symbol branch answers the tint with `currentcolor` (None); raster branch keeps `#ff0000`.
    let red: exact_kernel::ColorValue = exact_kernel::Color::parse_hex("#ff0000").unwrap().into();
    assert_eq!(tint(&r, "pic"), None);
    let btn = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("to-raster")[0])
        .unwrap()
        .id;
    r.dispatch(btn, exact_runner::Event::Press).unwrap();
    assert_eq!(tint(&r, "pic"), Some(red));
}

#[test]
fn fn_dag_expansion_is_bounded_and_refused_promptly() {
    let mut distinct = String::from("fn f0(x: number): number = x\n");
    let mut conditional = String::from("fn f0(x: number): number = x\n");
    for i in 1..=20 {
        let p = i - 1;
        distinct.push_str(&format!(
            "fn f{i}(x: number): number = f{p}(x) + f{p}(x + 1) + f{p}(x + 2)\n"
        ));
        conditional.push_str(&format!(
            "fn f{i}(x: number): number = (x > 0 ? f{p}(x) : 0) + (x > 0 ? f{p}(x) : 0) + (x > 0 ? f{p}(x) : 0)\n"
        ));
    }
    let tail = "component App\n  view\n    text `${f20(0)}`\n";
    for src in [format!("{distinct}{tail}"), format!("{conditional}{tail}")] {
        let started = std::time::Instant::now();
        let e = contract::compile(&src).unwrap_err();
        assert_eq!(e.id, "lower-fn-size", "{e}");
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }
}

#[test]
fn eight_deep_fn_chain_from_issue_1110_compiles_shares_bodies_and_runs() {
    let src = r#"fn f0(x: number): number = x * 2 + 1
fn f1(x: number): number = f0(x) + f0(x + 1) + f0(x + 2)
fn f2(x: number): number = f1(x) + f1(x + 1) + f1(x + 2)
fn f3(x: number): number = f2(x) + f2(x + 1) + f2(x + 2)
fn f4(x: number): number = f3(x) + f3(x + 1) + f3(x + 2)
fn f5(x: number): number = f4(x) + f4(x + 1) + f4(x + 2)
fn f6(x: number): number = f5(x) + f5(x + 1) + f5(x + 2)
fn f7(x: number): number = f6(x) + f6(x + 1) + f6(x + 2)
fn f8(x: number): number = f7(x) + f7(x + 1) + f7(x + 2)
component Repro
  state n = 1
  action bump
    n = n + 1
  view
    text `${f8(n)}` testId="out"
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(plan.fn_count(), 9, "each f0..f8 stored once in plan.fns");
    let wire = plan.encode();
    let decoded = exact_plan::Plan::decode(&wire).unwrap();
    assert_eq!(decoded, plan);
    let mut r = Runner::boot(
        decoded,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let text = |r: &Runner<Source>| {
        let key = r.kernel().find_by_test_id("out")[0];
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .iter()
            .find_map(|(id, v)| match v {
                PropValue::Str(s) if id.name() == "text" => Some(s.to_string()),
                _ => None,
            })
    };
    // f_k(x) = 3^k * (2x + 2k + 1): f8(1) = 6561 * 19 = 124659, f8(2) = 6561 * 21 = 137781.
    assert_eq!(text(&r).as_deref(), Some("124659"));
    r.act("bump", vec![]).unwrap();
    assert_eq!(text(&r).as_deref(), Some("137781"));
}

#[test]
fn fn_depth_boundary_uncalled_omission_and_shared_bytecode_size() {
    // Depth 33 (f0..f32) passes and runs; depth 34 (f0..f33) is refused with lower-fn-depth.
    let build_chain = |top: usize| {
        let mut s = String::from("fn f0(x: number): number = x + 1\n");
        for i in 1..=top {
            let p = i - 1;
            s.push_str(&format!("fn f{i}(x: number): number = f{p}(x) + 1\n"));
        }
        s.push_str(&format!(
            "component App\n  state n = 1\n  derive out = f{top}(n)\n  view\n    text `${{out}}`\n"
        ));
        s
    };
    let plan33 = contract::compile(&build_chain(32)).unwrap();
    assert_eq!(plan33.fn_count(), 33);
    let r = Runner::boot(
        plan33,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(r.derive("out"), Some(&Value::Number(34.0)));

    let err34 = contract::compile(&build_chain(33)).unwrap_err();
    assert_eq!(err34.id, "lower-fn-depth", "{err34}");

    // An uncalled fn emits no row and leaves encoded bytes identical.
    let plain = "component App\n  view\n    text \"ok\"\n";
    let with_dead =
        "fn unused(x: number): number = x * 42 + 7\ncomponent App\n  view\n    text \"ok\"\n";
    let p_plain = contract::compile(plain).unwrap();
    let p_dead = contract::compile(with_dead).unwrap();
    assert_eq!(p_dead.fn_count(), 0);
    assert_eq!(p_dead.encode(), p_plain.encode());

    // Calling a 20-op fn at 1 vs 8 distinct call sites stores the body once.
    let multi = |calls: usize| {
        let mut s = String::from(
            "fn work(a: number, b: number): number = ((a + b) * 3 - (a - b) * 2 + (a * b) + floor((a + 1) / (b + 2)) + max(a, b) + min(a, b) + ((a > b) ? (a * 5 + 7) : (b * 4 + 9)))\ncomponent App\n  state n = 3\n  view\n    column\n",
        );
        for i in 0..calls {
            s.push_str(&format!("      text `${{work(n + {i}, n + {})}}`\n", i + 1));
        }
        s
    };
    let p1 = contract::compile(&multi(1)).unwrap();
    let p8 = contract::compile(&multi(8)).unwrap();
    assert_eq!(p1.fn_count(), 1);
    assert_eq!(p8.fn_count(), 1);
    let body_len = p1.shared(p1.fn_row(exact_plan::FnsId(0)).body).len();
    assert!(body_len > 150, "body_len={body_len}");
    let extra_per_call = (p8.wire_code_pool().len() - p1.wire_code_pool().len()) / 7;
    assert!(
        extra_per_call < body_len / 2,
        "expected CallFn per site (~50 B), got {extra_per_call} B vs body {body_len} B"
    );
}

#[test]
fn type_probe_sites_and_capability_scan_work_with_shared_fns() {
    let src = r#"fn optSel(flag: bool): option<bool> = flag ? some(true) : none
fn money(v: number): string = formatNumber(v, "currency", "USD")
component App
  state on = true
  state amount = 12.5
  view
    column
      row role="listbox" aria-label="Items"
        button "Row" role="option" aria-selected=optSel(on) aria-checked=optSel(on)
      text money(amount)
"#;
    let plan = contract::compile(src).unwrap();
    assert_eq!(plan.fn_count(), 2);
    let uses = exact_runner::uses::uses(&plan);
    assert!(
        uses.has(exact_runner::uses::Capability::Format),
        "code_uses must see formatNumber inside plan.fns"
    );
    let decoded = exact_plan::Plan::decode(&plan.encode()).unwrap();
    assert_eq!(decoded, plan);
}

#[test]
fn child_derive_calling_fn_keeps_call_fn_beside_checked_state_part_and_other_probes() {
    let text_of = |r: &Runner<Source>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .iter()
            .find_map(|(p, v)| match v {
                PropValue::Str(s) if p.name() == "text" => Some(s.to_string()),
                _ => None,
            })
    };
    let prop_of = |r: &Runner<Source>, id: &str, name: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .iter()
            .find_map(|(p, v)| match v {
                PropValue::Str(s) if p.name() == name => Some(s.to_string()),
                _ => None,
            })
    };
    let derive_has_call_fn = |plan: &exact_plan::Plan, prefix: &str| {
        let mut matched = 0usize;
        for row in &plan.derives {
            let name = plan.str(row.name);
            if name == prefix || name.starts_with(&format!("{prefix}#")) {
                matched += 1;
                let has_call = exact_runner::vm::instructions(plan.shared(row.body))
                    .map(|ins| ins.unwrap().op)
                    .any(|op| op == exact_plan::Opcode::CallFn);
                assert!(
                    has_call,
                    "derive `{name}` must emit Opcode::CallFn, not leave arguments on stack"
                );
            }
        }
        assert!(matched > 0, "expected at least one `{prefix}` derive row");
    };

    // Exact issue #4056 repro: same-type last argument in child component beside `:checked`.
    let same_type = r##"routes nav
  home "/"

fn joined(a: string[], b: string[]): string[] = a.concat(b)

style Check
  width=24 height=24 background-color="#eeeeee"
  :checked
    background-color="#222222"

component CheckedCallfn
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      column padding=16 gap=12
        Checked()
        Plain()

component Checked
  state items: string[] = ["a", "b", "c"]
  state more: string[] = ["x"]
  derive rows = joined(items, more)
  view
    row gap=8
      button role="checkbox" aria-checked=(rows.length > 0) class=Check testId="checked-box"
      text rows.join(",") testId="checked-rows"

component Plain
  state items: string[] = ["a", "b", "c"]
  state more: string[] = ["x"]
  derive rows = joined(items, more)
  view
    row gap=8
      button role="checkbox" aria-checked=(rows.length > 0) width=24 height=24 background-color="#eeeeee" testId="plain-box"
      text rows.join(",") testId="plain-rows"
"##;
    let plan = contract::compile(same_type).unwrap();
    assert_eq!(plan.fn_count(), 1);
    derive_has_call_fn(&plan, "rows");
    let baked = contract::bake(plan, boxed(NoData)).unwrap();
    let r = Runner::boot(
        baked,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "plain-rows").as_deref(), Some("a,b,c,x"));
    assert_eq!(text_of(&r, "checked-rows").as_deref(), Some("a,b,c,x"));
    let checked_bg = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("checked-box")[0])
        .unwrap()
        .style
        .background_color;
    assert_eq!(
        checked_bg,
        Some(exact_kernel::Color::parse_hex("#222222").unwrap().into())
    );

    // Mismatched last-argument type (`bool` vs `string[]`), transitive derive,
    // 1-arg and 3-arg fns, plus `aria-selected` and `aria-pressed` under `:checked`.
    let mismatched_and_transitive = r##"fn ordered(xs: string[], desc: bool): string[] = desc ? sortBy(xs, x => x, "desc") : sortBy(xs, x => x)
fn tail(xs: string[]): string[] = xs.slice(1)
fn join3(a: string[], b: string[], c: string[]): string[] = a.concat(b).concat(c)

style Check
  width=24 height=24 background-color="#eeeeee"
  :checked
    background-color="#222222"

component App
  view
    column
      CheckedGrid()

component CheckedGrid
  state items: string[] = ["b", "c", "a"]
  state mid: string[] = ["x"]
  state end: string[] = ["y"]
  state desc = false
  derive rows = ordered(items, desc)
  derive any = rows.length > 0
  derive rest = tail(items)
  derive triple = join3(items, mid, end)
  action flip
    desc = !desc
  view
    column
      button role="checkbox" aria-checked=any class=Check press=flip testId="toggle"
      text rows.join(",") testId="ordered-rows"
      button role="option" aria-selected=(rest.length > 0) class=Check testId="sel-box"
      text rest.join(",") testId="tail-rows"
      button aria-pressed=(triple.length > 0) class=Check testId="press-box"
      text triple.join(",") testId="triple-rows"
"##;
    let plan = contract::compile(mismatched_and_transitive).unwrap();
    assert_eq!(plan.fn_count(), 3);
    derive_has_call_fn(&plan, "rows");
    derive_has_call_fn(&plan, "rest");
    derive_has_call_fn(&plan, "triple");
    let baked = contract::bake(plan, boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        baked,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&r, "ordered-rows").as_deref(), Some("a,b,c"));
    assert_eq!(text_of(&r, "tail-rows").as_deref(), Some("c,a"));
    assert_eq!(text_of(&r, "triple-rows").as_deref(), Some("b,c,a,x,y"));
    let toggle = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("toggle")[0])
        .unwrap()
        .id;
    r.dispatch(toggle, exact_runner::Event::Press).unwrap();
    assert_eq!(text_of(&r, "ordered-rows").as_deref(), Some("c,b,a"));

    // Sibling probe sites in child components: grouped action `aria-selected` and `media` `metadata=`.
    let sibling_probes = r##"fn optSel(flag: bool): option<bool> = flag ? some(true) : none
fn makeMeta(t: string, a: string): MediaMetadata = MediaMetadata(title=t, artist=a, album="", artwork="")

component App
  view
    column
      GroupedChild()
      MediaChild()

component GroupedChild
  state on = true
  derive sel = optSel(on)
  action toggle
    on = !on
  view
    list appearance="auto" flex=1
      section
        button press=toggle aria-selected=sel testId="grouped-btn"
          text "Row"

component MediaChild
  state title = "Episode 1"
  state artist = "Host"
  derive meta = makeMeta(title, artist)
  view
    audio "assets/ep.mp3" metadata=meta testId="player"
"##;
    let plan = contract::compile(sibling_probes).unwrap();
    assert_eq!(plan.fn_count(), 2);
    derive_has_call_fn(&plan, "sel");
    derive_has_call_fn(&plan, "meta");
    let baked = contract::bake(plan, boxed(NoData)).unwrap();
    let mut r = Runner::boot(
        baked,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let selected_prop = |r: &Runner<Source>| {
        let key = r.kernel().find_by_test_id("grouped-btn")[0];
        r.kernel()
            .node_by_key(key)
            .unwrap()
            .props
            .iter()
            .find_map(|(p, v)| (p.name() == "accessibilitySelected").then_some(v.clone()))
    };
    assert_eq!(selected_prop(&r), Some(PropValue::Bool(true)));
    let grouped_btn = r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("grouped-btn")[0])
        .unwrap()
        .id;
    r.dispatch(grouped_btn, exact_runner::Event::Press).unwrap();
    assert_eq!(selected_prop(&r), None);
    assert_eq!(
        prop_of(&r, "player", "mediaTitle").as_deref(),
        Some("Episode 1")
    );
    assert_eq!(
        prop_of(&r, "player", "mediaArtist").as_deref(),
        Some("Host")
    );
}
