//! Substitution is capture-free: over generated expressions whose binders
//! and free names share a small pool, substituting then evaluating agrees
//! with evaluating each replacement first and binding its value.

use super::subst::substituted;
use crate::ast::{BinOp, Expr};
use crate::Span;
use std::collections::{BTreeMap, BTreeSet};

const NAMES: [&str; 4] = ["a", "b", "o", "p"];

#[test]
fn child_call_scan_includes_task_constants() {
    let file = crate::parse(
        r#"component App
  view
    Child()
component Child
  state count = 0
  action tick
    count = count + 1
  task ticker when enabled()
    every(interval(), tick, tolerance=tolerance())
  view
    text label()
"#,
    )
    .unwrap();
    let mut calls = Vec::new();
    let free = super::free_calls(&file, |name, _, span| calls.push((name.to_owned(), span)));
    let seen: Vec<_> = calls
        .iter()
        .map(|(name, span)| (name.as_str(), free.contains(span)))
        .collect();
    assert_eq!(
        seen,
        [
            ("enabled", true),
            ("label", true),
            ("interval", false),
            ("tolerance", false),
        ]
    );
}

/// The names of Editor's state in rendering order, including both arms of a branch.
fn editor_names(view: &str) -> Vec<String> {
    let source = format!("component App\n  view\n    main\n{view}\ncomponent Editor\n  state draft = \"\"\n  view\n    text draft\ncomponent Twice\n  slot\n  view\n    column\n      children\n      children\n");
    super::expand(&crate::parse(&source).unwrap())
        .unwrap()
        .root
        .states
        .into_iter()
        .map(|state| state.name)
        .collect()
}

#[test]
fn component_members_follow_their_source_siblings_and_named_parents() {
    let plain = "      column\n        Editor()\n      column\n        Editor()";
    let base = editor_names(plain);
    assert_ne!(base[0], base[1]);
    let branch = "      if false\n        column\n          Editor()\n      row\n        text \"label\"\n      column\n        Editor()";
    assert_eq!(editor_names(branch), base);
    let named = plain.replacen("column", "column id=\"compose\"", 1);
    let names = editor_names(&named);
    assert_ne!(names[0], base[0]);
    assert_eq!(names[1], base[1]);
    let reordered =
        "      column id=\"other\"\n        Editor()\n      row id=\"compose\"\n        Editor()";
    assert_eq!(editor_names(reordered)[1], names[0]);
    let duplicate = branch.replace("column", "column id=\"compose\"");
    assert_eq!(editor_names(&duplicate), base);
}

#[test]
fn each_fill_and_each_repetition_gives_its_editor_a_distinct_name() {
    let uses = "      Twice()\n        Editor()\n      for i in [1] key=i\n        Editor()\n      for i in [1] key=i\n        Editor()";
    let names = editor_names(uses);
    assert_eq!(names.len(), 4);
    assert_eq!(
        names
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    assert_eq!(editor_names(&format!("      Editor()\n{uses}"))[1..], names);
}

#[test]
fn a_repeated_computed_prop_is_evaluated_once_per_binding() {
    let file = crate::parse(
        r#"component App
  state n = 3
  view
    Counted(values=range(n))
component Counted
  props
    values: number[]
  view
    text `${values.length}/${values.length > 0}`
"#,
    )
    .unwrap();

    let view = super::inline(&file).unwrap();
    let evaluations: usize = crate::Node::walk(&view)
        .flat_map(crate::Node::exprs)
        .map(|e| call_count(e, "range"))
        .sum();
    assert_eq!(evaluations, 1, "the two reads share their computed value");
}

fn range_calls(src: &str) -> usize {
    let view = super::inline(&crate::parse(src).unwrap()).unwrap();
    crate::Node::walk(&view)
        .flat_map(crate::Node::exprs)
        .map(|e| call_count(e, "range"))
        .sum()
}

#[test]
fn a_forwarded_argument_shares_its_repeated_prop_reads() {
    let calls = range_calls(
        r#"component App
  state n = 3
  view
    Box(values=range(n))
component Box
  props
    values: number[]
  view
    Counted(count=values.length + values.length)
component Counted
  props
    count: number
  view
    text `${count}/${count}`
"#,
    );
    assert_eq!(calls, 1, "the argument and its reads share one evaluation");
}

#[test]
fn an_inject_read_twice_in_one_binding_is_evaluated_once() {
    let calls = range_calls(
        r#"component App
  state n = 3
  provide
    values = range(n)
  view
    Counted()
component Counted
  inject
    values: number[]
  view
    text `${values.length}/${values.length}`
"#,
    );
    assert_eq!(calls, 1);
}

fn call_count(e: &Expr, wanted: &str) -> usize {
    usize::from(matches!(e, Expr::Call(name, _, _) if name == wanted))
        + e.operands().map(|e| call_count(e, wanted)).sum::<usize>()
}

#[test]
fn prop_sharing_follows_a_deep_clock_dependency_without_recursing() {
    let mut source = String::from("fn stamp(): number = performanceNow()\ncomponent App\n");
    for i in 0..2048 {
        source.push_str(&format!("  derive time{i} = 1 + time{}\n", i + 1));
    }
    source.push_str(
        r#"  derive time2048 = stamp()
  view
    Cell(value=time0 + 1)
component Cell
  props
    value: number
  view
    text `${value}/${value}`
"#,
    );
    let file = crate::parse(&source).unwrap();
    let view = super::inline(&file).unwrap();
    let reads = crate::Node::walk(&view)
        .flat_map(crate::Node::exprs)
        .flat_map(Expr::walk)
        .filter(|e| matches!(e, Expr::Ident(name, _) if name == "time0"))
        .count();
    assert_eq!(reads, 2);
}

#[test]
fn prop_sharing_keeps_handlers_and_clock_readers_inline() {
    let file = crate::parse(
        r#"fn stamp(): number = performanceNow()
component App
  state n = 3
  derive time = performanceNow()
  action save(value: number)
    n = value
  view
    Cell(value=n * 2, direct=performanceNow() + 0, indirect=stamp() + 0, derived=time + 0, go=save)
component Cell
  props
    value: number
    direct: number
    indirect: number
    derived: number
    go: action
  derive twice = value + value
  view
    column
      text `${twice}`
      text `${direct}/${direct}/${indirect}/${indirect}/${derived}/${derived}`
      button press=go(value + value)
        text "save"
"#,
    )
    .unwrap();
    let view = super::inline(&file).unwrap();
    let expressions: Vec<_> = crate::Node::walk(&view)
        .flat_map(crate::Node::exprs)
        .collect();
    assert_eq!(
        expressions
            .iter()
            .map(|e| call_count(e, "performanceNow"))
            .sum::<usize>(),
        2
    );
    assert_eq!(
        expressions
            .iter()
            .map(|e| call_count(e, "stamp"))
            .sum::<usize>(),
        2
    );
    let handler = crate::Node::walk(&view)
        .find_map(|node| match node {
            crate::Node::Element { tag, attrs, .. } if tag == "button" => {
                attrs.iter().find(|a| a.name == "press").map(|a| &a.value)
            }
            _ => None,
        })
        .unwrap();
    let Expr::Call(_, args, _) = handler else {
        panic!("handler: {handler:?}")
    };
    assert!(matches!(&args[0], Expr::Binary(BinOp::Add, a, b, _)
        if matches!(**a, Expr::Binary(BinOp::Mul, ..)) && matches!(**b, Expr::Binary(BinOp::Mul, ..))));
    assert!(expressions
        .iter()
        .any(|e| e.walk().any(|e| matches!(e, Expr::Let { .. }))));
    let clock = expressions
        .iter()
        .find(|e| call_count(e, "performanceNow") > 0)
        .unwrap();
    assert!(!clock.walk().any(|e| matches!(e, Expr::Let { .. })));
}

#[test]
fn expansion_refuses_a_file_without_a_component() {
    for src in [
        "",
        "shape Data\n  n: number\nfn one(): number = 1\n",
        "always \"a is one\"\n  expect state a == 1\n",
    ] {
        let file = crate::parse(src).unwrap();
        let expected = crate::SyntaxError {
            id: "analyze-no-component",
            message: "a file needs a component".into(),
            span: Span::point(1, 1),
            related: Vec::new(),
        };
        assert_eq!(super::expand(&file).unwrap_err(), expected);
        assert_eq!(super::expand_mapped(&file).unwrap_err(), expected);
        assert_eq!(super::inline(&file).unwrap_err(), expected);
        for errors in [
            super::expand_all(&file, false).1,
            super::expand_all(&file, true).1,
            super::expand_checked(&file, false, &Default::default()).1,
            super::expand_checked(&file, true, &Default::default()).1,
            super::expand_typed(&file).1,
        ] {
            assert_eq!(errors, vec![expected.clone()]);
        }
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn name(&mut self) -> String {
        NAMES[self.below(NAMES.len() as u64) as usize].to_owned()
    }
}

fn expr(rng: &mut Rng, depth: u32) -> Expr {
    let s = Span::default();
    let pick = if depth == 0 {
        rng.below(3)
    } else {
        rng.below(8)
    };
    match pick {
        0 => Expr::Number(rng.below(4) as f64, s),
        1 | 2 => Expr::Ident(rng.name(), s),
        3 => Expr::Some(Box::new(expr(rng, depth - 1)), s),
        4 => Expr::None(s),
        5 => Expr::Binary(
            BinOp::Add,
            expr(rng, depth - 1).into(),
            expr(rng, depth - 1).into(),
            s,
        ),
        6 => Expr::Ternary(
            Box::new(Expr::Binary(
                BinOp::Eq,
                expr(rng, depth - 1).into(),
                expr(rng, depth - 1).into(),
                s,
            )),
            Box::new(expr(rng, depth - 1)),
            Box::new(expr(rng, depth - 1)),
            s,
        ),
        _ => Expr::Match {
            subject: Box::new(expr(rng, depth - 1)),
            var: rng.name(),
            some: Box::new(expr(rng, depth - 1)),
            none: Box::new(expr(rng, depth - 1)),
            span: s,
        },
    }
}

#[derive(Debug, Clone, PartialEq)]
enum V {
    Num(f64),
    Opt(Option<Box<V>>),
    /// A type error or an unbound name: poisons whatever reads it.
    Wrong,
}

fn eval(e: &Expr, env: &BTreeMap<String, V>) -> V {
    match e {
        Expr::Number(n, _) => V::Num(*n),
        Expr::Ident(n, _) => env.get(n).cloned().unwrap_or(V::Wrong),
        Expr::Some(x, _) => match eval(x, env) {
            V::Wrong => V::Wrong,
            v => V::Opt(Some(Box::new(v))),
        },
        Expr::None(_) => V::Opt(None),
        Expr::Binary(BinOp::Add, a, b, _) => match (eval(a, env), eval(b, env)) {
            (V::Num(a), V::Num(b)) => V::Num(a + b),
            _ => V::Wrong,
        },
        Expr::Ternary(c, a, b, _) => {
            let Expr::Binary(BinOp::Eq, l, r, _) = &**c else {
                unreachable!()
            };
            match (eval(l, env), eval(r, env)) {
                (V::Wrong, _) | (_, V::Wrong) => V::Wrong,
                (l, r) if l == r => eval(a, env),
                _ => eval(b, env),
            }
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => match eval(subject, env) {
            V::Opt(Some(v)) => {
                let mut inner = env.clone();
                inner.insert(var.clone(), *v);
                eval(some, &inner)
            }
            V::Opt(None) => eval(none, env),
            _ => V::Wrong,
        },
        other => unreachable!("not generated: {other:?}"),
    }
}

fn value(rng: &mut Rng) -> V {
    match rng.below(3) {
        0 => V::Num(rng.below(4) as f64),
        1 => V::Opt(None),
        _ => V::Opt(Some(Box::new(V::Num(rng.below(4) as f64)))),
    }
}

#[test]
fn substitution_never_captures_a_replacements_free_name() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut renamed = 0;
    for _ in 0..20_000 {
        let e = expr(&mut rng, 4);
        let mut subst = BTreeMap::new();
        for name in NAMES {
            if rng.below(2) == 0 {
                subst.insert(name.to_owned(), expr(&mut rng, 2));
            }
        }
        let env: BTreeMap<String, V> = NAMES
            .iter()
            .map(|n| (n.to_string(), value(&mut rng)))
            .collect();
        let mut bound = env.clone();
        for (name, replacement) in &subst {
            bound.insert(name.clone(), eval(replacement, &env));
        }
        let result = substituted(&e, &subst, &Default::default());
        renamed += format!("{result:?}").contains('@') as u32;
        assert_eq!(
            eval(&result, &env),
            eval(&e, &bound),
            "\n{e:?}\nunder {subst:?}\nbecame {result:?}"
        );
    }
    // The generator does produce captures for the renaming to avoid.
    assert!(renamed > 1_000, "{renamed} renamed binders");
}

/// A derive DAG in source form: each derive reads props, earlier derives,
/// branches, `and`, `match`, and `fail()` (which traps where evaluated).
fn derive_source(rng: &mut Rng, derives: usize) -> String {
    fn expr(rng: &mut Rng, depth: u32, earlier: usize) -> String {
        let pick = if depth == 0 {
            rng.below(4)
        } else {
            rng.below(10)
        };
        let sub = |rng: &mut Rng| expr(rng, depth.saturating_sub(1), earlier);
        match pick {
            0 => rng.below(3).to_string(),
            1 => "p".into(),
            2 if earlier > 0 => format!("d{}", rng.below(earlier as u64)),
            2 | 3 => "fail()".into(),
            4 | 5 => format!("({} + {})", sub(rng), sub(rng)),
            6 => format!(
                "({} == {} ? {} : {})",
                sub(rng),
                sub(rng),
                sub(rng),
                sub(rng)
            ),
            7 => format!("({} == {} and {} == 0)", sub(rng), sub(rng), sub(rng)),
            8 => format!(
                "match o {{ case some(v) => (v + {}), case none => {} }}",
                sub(rng),
                sub(rng)
            ),
            _ => format!(
                "(d{} + d{})",
                rng.below(earlier.max(1) as u64),
                rng.below(earlier.max(1) as u64)
            )
            .replace("d0", if earlier == 0 { "p" } else { "d0" }),
        }
    }
    let mut src = String::from("component C\n  props\n    p: number\n    o: option<number>\n");
    for i in 0..derives {
        src.push_str(&format!("  derive d{i} = {}\n", expr(rng, 3, i)));
    }
    let reads: Vec<String> = (0..derives).map(|i| format!("${{d{i}}}")).collect();
    src + &format!("  view\n    text `{}`\n", reads.join(" "))
}

/// Evaluate with a trap for `fail()` and for any operand a trap produced,
/// reading a derive by evaluating its authored body where it is read (the
/// meaning resolution must keep), or by what a `let` bound.
fn run(e: &Expr, env: &BTreeMap<String, V>, bodies: &BTreeMap<String, Expr>) -> Result<V, ()> {
    let num = |v: V| match v {
        V::Num(n) => Ok(n),
        _ => Err(()),
    };
    Ok(match e {
        Expr::Number(n, _) => V::Num(*n),
        Expr::Some(x, _) => V::Opt(Some(Box::new(run(x, env, bodies)?))),
        Expr::None(_) => V::Opt(None),
        Expr::Ident(n, _) => match env.get(n) {
            Some(v) => v.clone(),
            None => run(bodies.get(n).ok_or(())?, env, bodies)?,
        },
        Expr::Call(..) => return Err(()),
        Expr::Binary(BinOp::Add, a, b, _) => {
            V::Num(num(run(a, env, bodies)?)? + num(run(b, env, bodies)?)?)
        }
        Expr::Binary(BinOp::Eq, a, b, _) => {
            V::Num((run(a, env, bodies)? == run(b, env, bodies)?) as u8 as f64)
        }
        Expr::Binary(BinOp::And, a, b, _) => match run(a, env, bodies)? {
            V::Num(n) if n != 0.0 => run(b, env, bodies)?,
            other => other,
        },
        Expr::Ternary(c, a, b, _) => match run(c, env, bodies)? {
            V::Num(n) if n != 0.0 => run(a, env, bodies)?,
            _ => run(b, env, bodies)?,
        },
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => match run(subject, env, bodies)? {
            V::Opt(Some(v)) => {
                let mut inner = env.clone();
                inner.insert(var.clone(), *v);
                run(some, &inner, bodies)?
            }
            _ => run(none, env, bodies)?,
        },
        Expr::Let {
            name, value, body, ..
        } => {
            let mut inner = env.clone();
            inner.insert(name.clone(), run(value, env, bodies)?);
            run(body, &inner, bodies)?
        }
        other => unreachable!("not generated: {other:?}"),
    })
}

#[test]
fn shared_prop_reads_preserve_substitution_under_branches_and_binders() {
    let mut rng = Rng(0x6a09_e667_f3bc_c909);
    let names = NAMES.iter().map(|n| n.to_string()).collect();
    let empty = BTreeMap::new();
    let records = Default::default();
    let mut shared = 0;
    for _ in 0..3_000 {
        let e = expr(&mut rng, 4);
        let replacements = NAMES
            .iter()
            .map(|n| {
                let value = if rng.below(4) == 0 {
                    Expr::Call("fail".into(), Vec::new(), Span::default())
                } else {
                    expr(&mut rng, 2)
                };
                (n.to_string(), value)
            })
            .collect();
        let bound = super::derives::share_props(&e, &names);
        shared += bound
            .walk()
            .filter(|e| matches!(e, Expr::Let { .. }))
            .count();
        let expected = substituted(&e, &replacements, &records);
        let actual = substituted(&bound, &replacements, &records);
        let env = NAMES
            .iter()
            .map(|n| (n.to_string(), value(&mut rng)))
            .collect();
        assert_eq!(
            run(&actual, &env, &empty),
            run(&expected, &env, &empty),
            "{e:?} under {replacements:?} became {actual:?}"
        );
    }
    assert!(shared > 100, "{shared} repeated prop reads were bound");
}

#[test]
fn derive_alias_chains_stop_at_values_and_non_derive_names() {
    let env = BTreeMap::from([("p".to_owned(), V::Num(7.0))]);
    for (terminal, expected) in [("p", 7.0), ("7", 7.0), ("p + p", 14.0)] {
        let mut src = String::from("component C\n  props\n    p: number\n");
        for i in 0..256 {
            src.push_str(&format!("  derive d{i} = d{}\n", i + 1));
        }
        src.push_str(&format!(
            "  derive d256 = {terminal}\n  view\n    text d0\n"
        ));
        let file = crate::parse(&src).unwrap();
        let resolved = super::resolved_derives(&file.components[0]).unwrap();
        assert_eq!(resolved.len(), 257);
        for (_, body) in resolved {
            assert_eq!(run(&body, &env, &BTreeMap::new()), Ok(V::Num(expected)));
        }
    }
}

#[test]
fn prop_sharing_keeps_the_prop_as_its_value() {
    let span = Span::default();
    let prop = Expr::Ident("p".into(), span);
    let names = BTreeSet::from(["p".to_owned()]);
    assert_eq!(super::derives::share_props(&prop, &names), prop);
    let sum = Expr::Binary(BinOp::Add, prop.clone().into(), prop.clone().into(), span);
    let shared = super::derives::share_props(&sum, &names);
    let Expr::Let {
        name, value, body, ..
    } = shared
    else {
        panic!("{shared:?}");
    };
    assert_eq!(*value, prop);
    let bound = Expr::Ident(name, span);
    assert_eq!(
        *body,
        Expr::Binary(BinOp::Add, bound.clone().into(), bound.into(), span)
    );
}

#[test]
fn sparse_prop_reads_bind_only_repeated_names_in_lexical_order() {
    let span = Span::default();
    let names = (0..512).map(|i| format!("p{i}")).collect();
    let reads = [511, 7, 20, 511, 20].map(|i| Expr::Ident(format!("p{i}"), span));
    let list = Expr::List(reads.into(), span);
    let shared = super::derives::share_props(&list, &names);
    let mut expr = &shared;
    for expected in ["p20", "p511"] {
        let Expr::Let {
            name, value, body, ..
        } = expr
        else {
            panic!("{shared:?}");
        };
        assert_eq!(name, expected);
        assert_eq!(**value, Expr::Ident(expected.into(), span));
        expr = body;
    }
    assert_eq!(expr, &list);
}

#[test]
fn a_shared_derive_is_evaluated_exactly_where_its_readers_evaluated_it() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let (mut shared, mut traps) = (0, 0);
    for _ in 0..3_000 {
        let derives = 1 + rng.below(5) as usize;
        let src = derive_source(&mut rng, derives);
        let file = crate::parse(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let c = &file.components[0];
        let resolved = super::resolved_derives(c).unwrap();
        let authored: BTreeMap<String, Expr> = c
            .derives
            .iter()
            .map(|d| (d.name.clone(), d.expr.clone()))
            .collect();
        for p in [0.0, 1.0, 2.0] {
            for o in [V::Opt(None), V::Opt(Some(Box::new(V::Num(1.0))))] {
                let env = BTreeMap::from([("p".to_owned(), V::Num(p)), ("o".to_owned(), o)]);
                for (derive, expr) in &resolved {
                    let lazily = run(&derive.expr, &env, &authored);
                    // Every derive a resolved form reads is bound by a `let`.
                    let now = run(expr, &env, &BTreeMap::new());
                    assert_eq!(
                        now, lazily,
                        "\n{src}\n`{}` resolved to {expr:?}",
                        derive.name
                    );
                    traps += lazily.is_err() as u32;
                }
            }
        }
        shared += resolved
            .iter()
            .filter(|(_, e)| format!("{e:?}").contains("Let {"))
            .count() as u32;
    }
    // The generator does share values, and does skip traps.
    assert!(
        shared > 500 && traps > 500,
        "{shared} shared, {traps} traps"
    );
}

/// A statement `let` (LLP 1035.005.000 D2) binds for the rest of its block:
/// a replacement that mentions its name renames it apart there, and the
/// statements before it and after its block keep the outer name.
#[test]
fn a_statement_let_is_renamed_apart_from_a_replacement_for_the_rest_of_its_block() {
    use super::subst::{subst_stmts, Subst};
    use crate::ast::Stmt;
    let s = Span::default();
    let id = |n: &str| Expr::Ident(n.into(), s);
    let assign = |target: &str, expr: Expr| Stmt::Assign {
        target: target.into(),
        expr,
        span: s,
    };
    let add = |a: Expr, b: Expr| Expr::Binary(BinOp::Add, a.into(), b.into(), s);
    // `x = b; if c { let a = 1; x = a + b }; x = a`, with `b` replaced by the
    // parent's `a`.
    let body = vec![
        assign("x", id("b")),
        Stmt::If {
            cond: id("c"),
            then: vec![
                Stmt::Let {
                    name: "a".into(),
                    expr: Expr::Number(1.0, s),
                    span: s,
                },
                assign("x", add(id("a"), id("b"))),
            ],
            otherwise: Vec::new(),
            span: s,
        },
        assign("x", id("a")),
    ];
    let map = BTreeMap::from([("b".to_owned(), id("a"))]);
    let out = subst_stmts(
        &body,
        &mut Subst::new(&map, &Default::default()),
        &BTreeMap::new(),
    );
    let Stmt::If { then, .. } = &out[1] else {
        panic!("{out:?}")
    };
    assert_eq!(
        then,
        &vec![
            Stmt::Let {
                name: "a@1".into(),
                expr: Expr::Number(1.0, s),
                span: s,
            },
            assign("x", add(id("a@1"), id("a"))),
        ]
    );
    assert_eq!(out[0], assign("x", id("a")));
    assert_eq!(out[2], assign("x", id("a")));
}

/// A tab panel's contents are one arm (LLP 1075.003 §9.14) in typed
/// expansion as in ordinary: a role passed as a typed prop reaches the
/// element ascribed, and is still the literal `"tabpanel"`. The view's
/// first node is a navigation root without `navigationBack` (LLP 1116 D6);
/// a keyed element inside it is not.
#[test]
fn a_tab_panel_is_one_arm_in_both_expansions() {
    use crate::ast::Node;

    let src = "routes nav
  tab a \"/\"
  tab b \"/b\"

component App
  view
    main navigationKey=`${top(nav).id}` navigationBack=\"back\"
      for t in nav.tabs key=t.name
        Panel(kind=\"tabpanel\", name=t.name)

component Panel
  props
    kind: string
    name: string
  view
    column role=kind id=`panel-${name}`
      Editor()

component Editor
  state draft = \"\"
  view
    text draft
";
    let unnamed = src.replace(" navigationBack=\"back\"", "");
    let templated = src.replace("column role=kind", "column role=`tab${\"panel\"}`");
    let prop_template = src
        .replace("Panel(kind=\"tabpanel\"", "Panel(kind=\"panel\"")
        .replace("column role=kind", "column role=`tab${kind}`");
    let later = unnamed.replacen(
        "    main navigationKey=`${top(nav).id}`\n      for t in nav.tabs key=t.name\n        Panel",
        "    column\n      main navigationKey=`${top(nav).id}`\n        for t in nav.tabs key=t.name\n          Panel",
        1,
    );
    assert_ne!(later, unnamed);
    for (source, panel_arms) in [
        (src, 1),
        (&unnamed, 1),
        (&templated, 1),
        (&prop_template, 1),
        (&later, 0),
    ] {
        let file = crate::parse(source).unwrap();
        let plain = super::expand(&file).unwrap();
        let (typed, errors) = super::expand_typed(&file);
        assert!(errors.is_empty(), "{errors:?}");
        for expanded in [&plain, &typed] {
            assert_eq!(expanded.lazy_panels.len(), panel_arms, "{source}");
            assert_eq!(
                Node::walk(&expanded.root.view)
                    .filter(|n| matches!(
                        n,
                        Node::When {
                            cond: Expr::Bool(true, _),
                            ..
                        }
                    ))
                    .count(),
                panel_arms,
                "{source}"
            );
        }
        assert_eq!(plain.owners, typed.owners);
        if let Some(&tag) = plain.lazy_panels.first() {
            assert_eq!(
                plain.owners.last(),
                Some(&super::Owner::Arm { tag, arm: 0 })
            );
        }
    }
}

#[test]
fn a_renamed_expression_let_preserves_call_heads_and_renames_value_references() {
    let span = Span::default();
    let id = |name: &str| Expr::Ident(name.into(), span);
    let call = |name: &str, args| Expr::Call(name.into(), args, span);
    let expr = Expr::Let {
        name: "pick".into(),
        value: Box::new(Expr::Number(7.0, span)),
        body: Box::new(call("pick", vec![id("pick"), id("extra")])),
        span,
    };
    let map = BTreeMap::from([
        ("pick".into(), call("choose", vec![Expr::Number(3.0, span)])),
        ("extra".into(), id("pick")),
    ]);
    let records = Default::default();
    let got = substituted(&expr, &map, &records);
    let Expr::Let { name, body, .. } = got else {
        panic!("{got:?}")
    };
    assert_ne!(name, "pick");
    assert_eq!(*body, call("pick", vec![id(&name), id("pick")]));
    assert_eq!(
        substituted(&call("pick", vec![id("extra")]), &map, &records),
        call("choose", vec![Expr::Number(3.0, span), id("pick")])
    );
}

#[test]
fn gated_device_fact_is_lifted_per_instance_and_hoisted_refreshes_rewrite() {
    let gated = crate::parse(
        "shape VP\n  width: number\ncomponent App\n  state flag = true\n  view\n    Child(active=flag)\ncomponent Child\n  props\n    active: bool\n  resource vp = exactViewport() when active as shape VP\n  view\n    text `${vp.width}`\n",
    )
    .unwrap();
    let expanded = super::expand(&gated).unwrap();
    assert!(!expanded.root.resources.iter().any(|r| r.name == "vp@Child"));
    assert_eq!(expanded.root.resources.len(), 1);
    assert_eq!(expanded.resource_owners, vec![super::Owner::Instance]);
    assert!(matches!(
        expanded.root.resources[0].gate.as_ref(),
        Some(Expr::Ident(name, _)) if name == "flag"
    ));

    let refreshed = crate::parse(
        "shape VP\n  width: number\ncomponent App\n  view\n    Child()\ncomponent Child\n  resource vp = exactViewport() as shape VP\n  mutation save as shape number refreshes vp\n  view\n    text `${vp.width}`\n",
    )
    .unwrap();
    let expanded = super::expand(&refreshed).unwrap();
    assert!(expanded.root.resources.iter().any(|r| r.name == "vp@Child"));
    assert_eq!(expanded.root.mutations.len(), 1);
    assert_eq!(expanded.root.mutations[0].refreshes[0].0, "vp@Child");
}

#[test]
fn child_task_gate_and_key_resolve_derives_read_nowhere_else() {
    let parsed = crate::parse(
        "component App\n  view\n    Child(open=true)\ncomponent Child\n  props\n    open: bool\n  state ticks = 0\n  derive under = ticks < 3\n  derive armed = open and under\n  derive tag = `${ticks}`\n  action tick\n    ticks = ticks + 1\n  task pulse when armed key=tag\n    after(1, tick)\n  view\n    text `${ticks}`\n",
    )
    .unwrap();
    let names: BTreeSet<&str> = super::resolved_derives(&parsed.components[1])
        .unwrap()
        .into_iter()
        .map(|(b, _)| b.name.as_str())
        .collect();
    assert_eq!(names, BTreeSet::from(["under", "armed", "tag"]));
    let expanded = super::expand(&parsed).unwrap();
    assert_eq!(expanded.root.tasks.len(), 1);
    assert!(expanded.root.tasks[0].gate.is_some());
    assert!(expanded.root.tasks[0].key.is_some());
}

#[test]
fn child_task_computed_delay_resolves_derives_and_substitutes_props() {
    let parsed = crate::parse(
        "component App\n  state delay = 250\n  view\n    Child(open=true, base=delay)\ncomponent Child\n  props\n    open: bool\n    base: number\n  state ticks = 0\n  derive waitMs = base + 50\n  action tick\n    ticks = ticks + 1\n  task pulse when open\n    after(waitMs, tick)\n  view\n    text `${ticks}`\n",
    )
    .unwrap();
    let names: BTreeSet<&str> = super::resolved_derives(&parsed.components[1])
        .unwrap()
        .into_iter()
        .map(|(b, _)| b.name.as_str())
        .collect();
    assert_eq!(names, BTreeSet::from(["waitMs"]));
    let expanded = super::expand(&parsed).unwrap();
    assert_eq!(expanded.root.tasks.len(), 1);
    assert!(
        matches!(expanded.root.tasks[0].timer.0, crate::Expr::Binary(..)),
        "expected substituted binary delay, got {:?}",
        expanded.root.tasks[0].timer.0
    );
}

/// Every lifted action takes only the captures it reads, so a component's
/// handlers do not carry its whole prop list at each use (expo/exact#3935).
#[test]
fn lifted_actions_take_only_the_captures_they_read() {
    let parsed = crate::parse(
        "component App\n  state n = 0\n  view\n    Child(x=n, y=n + 1)\n    Child(x=n * 2, y=n)\ncomponent Child\n  props\n    x: number\n    y: number\n  state seen = 0\n  action noop\n  action go\n    noop()\n    seen = y\n  view\n    button \"go\" press=go\n",
    )
    .unwrap();
    let expanded = super::expand(&parsed).unwrap();
    let actions = |prefix: &str| -> Vec<_> {
        (expanded.root.actions.iter())
            .filter(|a| a.name.starts_with(prefix))
            .collect()
    };
    let (noops, gos) = (actions("noop#"), actions("go#"));
    assert_eq!((noops.len(), gos.len()), (2, 2));
    for (noop, go) in noops.iter().zip(&gos) {
        assert!(noop.params.is_empty(), "{:?}", noop.params);
        assert_eq!(go.params.len(), 1, "only `y` is read: {:?}", go.params);
        let crate::Stmt::Call { action, args, .. } = &go.body[0] else {
            panic!("expected call to noop, got {:?}", go.body);
        };
        assert_eq!(action, &noop.name);
        assert!(args.is_empty());
    }
}

#[test]
fn forwarded_fills_restore_each_callers_providers() {
    let file = crate::parse(
        r#"component App
  provide
    label = "app"
  view
    Frame()
      Label()
component Frame
  provide
    label = "frame"
  slot
  view
    Twice()
      Label()
      children
      Label()
component Twice
  provide
    label = "twice"
  slot
  view
    column
      children
      Label()
      children
component Label
  inject
    label: string
  view
    text label
"#,
    )
    .unwrap();
    let view = super::inline(&file).unwrap();
    let labels: Vec<_> = crate::Node::walk(&view)
        .flat_map(crate::Node::exprs)
        .filter_map(|e| match e {
            Expr::Str(s, _) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        labels,
        ["frame", "app", "frame", "twice", "frame", "app", "frame"]
    );
}

#[test]
fn slot_name_taken_attaches_both_lines_and_merges_without_duplicates() {
    // Two colliding names against `provide`, plus a fill rendered at two
    // `children` nodes (must not duplicate related entries).
    let src = "\
component App
  provide
    a = \"app\"
    b = \"app\"
  view
    Twice()
      Group()

component Twice
  slot
  view
    column
      children
      children

component Group
  slot
    a = \"own\"
    b = \"own\"
    c = \"own\"
  view
    children
";
    let file = crate::parse(src).unwrap();
    let (_, errors) = super::expand_all(&file, false);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let err = &errors[0];
    assert_eq!(err.id, "syntax-slot-name-taken");
    assert_eq!(err.span.line, 7);
    let pairs: Vec<(u32, &str)> = err
        .related
        .iter()
        .map(|r| (r.span.line, r.note.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (18, "`Group`'s `slot` lists `a` here"),
            (3, "`App`'s `provide` supplies `a` here"),
            (19, "`Group`'s `slot` lists `b` here"),
            (4, "`App`'s `provide` supplies `b` here"),
        ]
    );
    let rendered = err.to_string();
    assert!(
        rendered.contains("18:5: `Group`'s `slot` lists `a` here"),
        "{rendered}"
    );
    assert!(
        rendered.contains("3:5: `App`'s `provide` supplies `a` here"),
        "{rendered}"
    );

    // A wrapper reached under two different suppliers merges both names and
    // keeps every colliding `slot` line and supplier.
    let merged_src = "\
component App
  view
    column
      SupplyA()
      SupplyB()

component SupplyA
  provide
    a = \"from-a\"
  view
    Wrap()

component SupplyB
  slot
    b = \"from-b\"
  view
    children

component Wrap
  view
    Group()

component Group
  slot
    a = \"own\"
    b = \"own\"
  view
    children
";
    let merged_src = merged_src.replace("SupplyB()", "SupplyB()\n        Wrap()");
    let file = crate::parse(&merged_src).unwrap();
    let (_, errors) = super::expand_all(&file, false);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let err = &errors[0];
    assert_eq!(err.id, "syntax-slot-name-taken");
    assert!(err.message.contains("lists `a`, `b`"), "{err}");
    let pairs: Vec<(u32, &str)> = err
        .related
        .iter()
        .map(|r| (r.span.line, r.note.as_str()))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (26, "`Group`'s `slot` lists `a` here"),
            (10, "`SupplyA`'s `provide` supplies `a` here"),
            (27, "`Group`'s `slot` lists `b` here"),
            (16, "`SupplyB`'s `slot` supplies `b` here"),
        ]
    );
}

#[test]
fn lifted_actions_share_component_names_but_not_local_bindings() {
    let parsed = crate::parse(
        "component App
  view
    Panel(value=3)

component Panel
  props
    value: number
  state seen = 0
  action first
    let temp = 1
    seen = temp
  action local(value: number)
    seen = value
  action read
    seen = value
  action relay(value: number)
    read()
  view
    button \"Relay\" press=relay(4)
",
    )
    .unwrap();
    let expanded = super::expand(&parsed).unwrap();
    // A parameter hides the prop only in its own body. The action
    // that relay calls still captures the prop.
    let counts: Vec<_> = expanded.action_captures.iter().map(Vec::len).collect();
    assert_eq!(counts, [0, 0, 1, 1]);
}
