use crate::source::{boxed, Source};
use exact_kernel::Kernel;
use exact_plan::{Opcode, Value};
use exact_runner::vm::instructions;
use exact_runner::{DataError, DataSource, Event, Runner};
use std::path::Path;

struct Empty;
impl DataSource for Empty {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

fn plan(name: &str) -> exact_plan::Plan {
    contract::compile_path(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../corpus/derive-form")
            .join(name),
    )
    .unwrap()
}

#[test]
fn component_form_stays_within_ten_percent_of_its_root_twin_and_edits_identically() {
    let child = plan("components.contract");
    let root = plan("root.contract");
    assert!(child.derives.iter().any(|d| d.unsettled));
    let child_code_bytes = child.wire_code_pool().len();
    let root_code_bytes = root.wire_code_pool().len();
    assert!(
        child_code_bytes * 100 <= root_code_bytes * 110,
        "child {child_code_bytes} / root {root_code_bytes} code bytes"
    );
    assert!(
        child.encode().len() * 100 <= root.encode().len() * 110,
        "encoded child {} / root {}",
        child.encode().len(),
        root.encode().len()
    );
    let boot = |p| {
        Runner::boot(
            p,
            boxed(Empty),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap()
    };
    let (mut a, mut b) = (boot(child), boot(root));
    assert_eq!(
        a.kernel().export(None).unwrap(),
        b.kernel().export(None).unwrap()
    );
    let mut seed = 0x63d5_u64;
    for step in 0..100 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        let (id, event) = match step % 5 {
            0 => (
                "field".to_string(),
                Event::Input(format!("label {step}").into()),
            ),
            1 => ("field".to_string(), Event::Input("x".into())),
            2 => ("toggle".to_string(), Event::Press),
            3 => ("rekey".to_string(), Event::Press),
            _ => (
                format!("edit{}", seed % 19),
                Event::Input(format!("draft {step}").into()),
            ),
        };
        let view = |r: &Runner<Source>| {
            r.kernel()
                .node_by_key(r.kernel().find_by_test_id(&id)[0])
                .unwrap()
                .id
        };
        let before = a.kernel().export(None).unwrap();
        let ar = a.dispatch(view(&a), event.clone()).unwrap();
        let br = b.dispatch(view(&b), event).unwrap();
        assert_eq!(format!("{ar:?}"), format!("{br:?}"));
        assert_eq!(
            a.kernel().export(None).unwrap(),
            b.kernel().export(None).unwrap()
        );
        if step == 0 {
            assert_ne!(before, a.kernel().export(None).unwrap());
            assert!(exact_runner::agent::tree(&a).contains("label 0"));
        }
        if step == 1 {
            assert!(!exact_runner::agent::tree(&a).contains("label 0"));
        }
        assert!(a.journal().all(|line| !line.contains("trapped")));
        assert!(b.journal().all(|line| !line.contains("trapped")));
    }
}

#[test]
fn derives_in_stateless_arms_keep_their_owner_through_deeper_frames() {
    let plan = plan("stateless.contract");
    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let view = runner
        .kernel()
        .node_by_key(runner.kernel().find_by_test_id("change")[0])
        .unwrap()
        .id;
    runner.dispatch(view, Event::Press).unwrap();
    assert!(!runner.is_poisoned());
    assert!(runner.journal().all(|line| !line.contains("trapped")));
    let tree = exact_runner::agent::tree(&runner);
    assert!(tree.contains("second!") && tree.contains("c!"), "{tree}");
}

/// A literal that lowered to a load of a child's arm-owned derive (`derive s = size`, `Box(size=40)`) was
/// cached by its text, so an equal literal outside the arm (`height=40`) read that row and trapped.
#[test]
fn an_equal_literal_outside_an_arm_is_not_its_shared_derive() {
    let src = "component App\n  state on = false\n  action flip\n    on = not on\n  view\n    column\n      if on\n        Box(size=40)\n      view height=40 press=flip testId=\"flip\"\ncomponent Box\n  props\n    size: number\n  derive s = size\n  view\n    view width=s height=s\n";
    let mut runner = Runner::boot(
        contract::compile(src).unwrap(),
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    tap(&mut runner, "flip");
    assert!(!runner.is_poisoned());
    assert!(runner.journal().all(|line| !line.contains("trapped")));
}

#[test]
fn sharing_dependencies_does_not_depend_on_declaration_order() {
    let source = |derives: &str| {
        format!("component App\n  state items = [\"one\", \"two\"]\n  view\n    Child(items=items)\ncomponent Child\n  props\n    items: string[]\n{derives}  view\n    text `${{a}} ${{b}} ${{expensive.length}}`\n")
    };
    let declarations = [
        "  derive expensive = items.filter(x => x.length > 2)\n",
        "  derive a = expensive.length\n",
        "  derive b = expensive.join(\",\")\n",
    ];
    let forward = contract::compile(&source(&declarations.concat())).unwrap();
    let reverse = contract::compile(&source(
        &[declarations[1], declarations[2], declarations[0]].concat(),
    ))
    .unwrap();
    assert_eq!(
        forward.wire_code_pool().len(),
        reverse.wire_code_pool().len()
    );
    assert_eq!(forward.encode().len(), reverse.encode().len());
}

#[test]
fn equivalent_sibling_derives_render_without_spending_call_depth() {
    let plan = plan("siblings.contract");
    assert_eq!(plan.derives.iter().filter(|row| row.unsettled).count(), 1);
    let runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for i in 0..65 {
        let id = format!("alias{i}");
        let key = runner.kernel().find_by_test_id(&id)[0];
        assert_eq!(
            runner
                .kernel()
                .node_by_key(key)
                .unwrap()
                .props
                .str(exact_kernel::PropId::Text),
            Some("1"),
            "{id}"
        );
    }
    assert!(runner.journal().all(|line| !line.contains("trapped")));
}

#[test]
fn transitive_derives_share_without_a_direct_view_read() {
    let source = |direct: bool| {
        let derives = (0..40)
            .map(|i| format!("  derive a{i} = expensive.length + {i}\n"))
            .collect::<String>();
        let labels = (0..40)
            .map(|i| format!("      text `${{a{i}}}`\n"))
            .collect::<String>();
        let direct = if direct {
            "      text `${expensive.length}`\n"
        } else {
            ""
        };
        format!("component App\n  state items = [\"one\", \"two\"]\n  view\n    Child(items=items)\ncomponent Child\n  props\n    items: string[]\n  derive expensive = items.filter(x => x.length > 2)\n{derives}  view\n    column\n{labels}{direct}")
    };
    let indirect = contract::compile(&source(false)).unwrap();
    let direct = contract::compile(&source(true)).unwrap();
    let rows = indirect
        .derives
        .iter()
        .enumerate()
        .filter(|(_, row)| row.unsettled)
        .map(|(id, row)| {
            let body = instructions(indirect.code(row.body))
                .map(Result::unwrap)
                .collect::<Vec<_>>();
            (id, body)
        })
        .collect::<Vec<_>>();
    let filters = rows
        .iter()
        .filter(|(_, body)| body.iter().any(|ins| ins.op == Opcode::Filter))
        .collect::<Vec<_>>();
    assert_eq!(filters.len(), 1);
    let filter_id = filters[0].0;
    let readers = rows.iter().filter(|(id, _)| *id != filter_id);
    assert_eq!(readers.clone().count(), 40);
    for (_, body) in readers {
        let loads = body
            .iter()
            .filter(|ins| ins.op == Opcode::LoadDerive)
            .map(|ins| ins.args[0] as usize)
            .collect::<Vec<_>>();
        assert_eq!(loads, [filter_id]);
    }
    assert_eq!(
        instructions(indirect.wire_code_pool())
            .map(Result::unwrap)
            .filter(|ins| ins.op == Opcode::Filter)
            .count(),
        1
    );
    assert!(
        indirect.encode().len() <= direct.encode().len(),
        "indirect {} / direct {}",
        indirect.encode().len(),
        direct.encode().len()
    );
}

#[test]
fn equivalent_aliases_keep_their_style_on_the_runner() {
    let runner = Runner::boot(
        plan("aliases.contract"),
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for i in 0..65 {
        let key = runner.kernel().find_by_test_id(&format!("alias{i}"))[0];
        let node = runner.kernel().node_by_key(key).unwrap();
        assert_eq!(node.style.opacity, 0.25);
    }
    assert!(runner.journal().all(|line| !line.contains("trapped")));
}

#[test]
fn distinct_derive_dependencies_preserve_valid_call_depth() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus/derive-form/depth.contract"),
    )
    .unwrap();
    for all_reads in [false, true] {
        let source = if all_reads {
            source.replace(
                "    text `${d64}` testId=\"last\"",
                &format!(
                    "    column\n{}",
                    (0..65)
                        .map(|i| format!("      text `${{d{i}}}` testId=\"d{i}\"\n"))
                        .collect::<String>()
                ),
            )
        } else {
            source.clone()
        };
        let plan = contract::compile(&source).unwrap();
        let mut depths = vec![0; plan.derives.len()];
        for (i, row) in plan.derives.iter().enumerate() {
            if row.unsettled {
                depths[i] = 1 + exact_runner::vm::instructions(plan.code(row.body))
                    .map(Result::unwrap)
                    .filter(|ins| ins.op == exact_plan::Opcode::LoadDerive)
                    .map(|ins| depths[ins.args[0] as usize])
                    .max()
                    .unwrap_or(0);
            }
        }
        assert_eq!(depths.into_iter().max(), Some(48));
        let runner = Runner::boot(
            plan,
            boxed(Empty),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let id = if all_reads { "d64" } else { "last" };
        let key = runner.kernel().find_by_test_id(id)[0];
        assert_eq!(
            runner
                .kernel()
                .node_by_key(key)
                .unwrap()
                .props
                .str(exact_kernel::PropId::Text),
            Some("65")
        );
        assert!(runner.journal().all(|line| !line.contains("trapped")));
    }
}

#[test]
fn executable_call_limit_names_the_load_instruction() {
    let plan = plan("call-limit.contract");
    let pc = plan
        .derives
        .iter()
        .filter(|r| r.unsettled)
        .flat_map(|r| exact_runner::vm::instructions(plan.code(r.body)).map(Result::unwrap))
        .find(|i| i.op == exact_plan::Opcode::LoadDerive)
        .unwrap()
        .pc;
    assert!(pc > 0);
    let runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let journal = runner
        .journal()
        .filter(|line| line.contains(" trapped "))
        .map(|line| line.split_once(' ').unwrap().1.to_owned())
        .collect::<Vec<_>>();
    assert_eq!(journal, [format!("view 1 (site 0): text trapped Trap(CallLimit {{ pc: {pc} }}): past the 65,536 derive calls one evaluation may take; unset")]);
    eprintln!("call-limit LoadDerive pc: {pc}");
}

fn tap(runner: &mut Runner<Source>, id: &str) {
    let key = runner.kernel().find_by_test_id(id)[0];
    let view = runner.kernel().node_by_key(key).unwrap().id;
    runner.dispatch(view, Event::Press).unwrap();
}

fn text_of(runner: &Runner<Source>, id: &str) -> String {
    let key = runner.kernel().find_by_test_id(id)[0];
    runner
        .kernel()
        .node_by_key(key)
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap_or("")
        .to_owned()
}

#[test]
fn child_derive_evaluates_once_across_repeated_action_and_view_reads() {
    // Exact issue #2783 item 1 repro, extended with a root mutator to verify invalidation.
    let source = r#"component Repro
  state n = 25000
  action shrink
    n = 30
  view
    column
      button "Shrink" testId="shrink" press=shrink
      Counter(n=n)

component Counter
  props
    n: number
  state out = 0
  derive total = range(n).filter(i => i % 3 == 0).length
  action once
    out = total
  action thrice
    out = total + total + total
  view
    column
      button "Read once" testId="once" press=once
      button "Read three times" testId="thrice" press=thrice
      text `${out}` testId="out"
"#;
    let plan = contract::compile(source).unwrap();
    let total_row = plan
        .derives
        .iter()
        .position(|d| d.cached && plan.str(d.name).starts_with("total#"))
        .expect("child derive `total` is emitted as a cached derive row");
    assert!(plan.derives[total_row].unsettled);
    assert!(plan.derives[total_row].owner.is_none());
    // Both `once` and `thrice` load the cached derive instead of inlining `range(n).filter(...)`.
    for action in ["once#", "thrice#"] {
        let a = plan
            .actions
            .iter()
            .find(|a| plan.str(a.name).starts_with(action))
            .unwrap();
        let ops: Vec<_> = instructions(plan.code(a.body))
            .map(Result::unwrap)
            .collect();
        assert!(
            ops.iter()
                .any(|i| i.op == Opcode::LoadDerive && i.args[0] as usize == total_row),
            "{action} should load cached total"
        );
        assert!(
            !ops.iter().any(|i| i.op == Opcode::Filter),
            "{action} must not inline filter"
        );
    }

    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // Lazy: view does not read `total`, so boot performs zero child-derive evaluations.
    assert_eq!(runner.child_derives_evaluated(), 0);
    assert_eq!(text_of(&runner, "out"), "0");

    tap(&mut runner, "once");
    assert_eq!(text_of(&runner, "out"), "8334");
    assert_eq!(runner.child_derives_evaluated(), 1);

    // Three reads of `total` in `thrice` hit the cache with zero list steps and no re-evaluation.
    tap(&mut runner, "thrice");
    assert_eq!(text_of(&runner, "out"), "25002");
    assert_eq!(runner.child_derives_evaluated(), 1);
    assert!(runner.journal().all(|line| !line.contains("refused")));

    // Changing `n` invalidates `total`, which recomputes once on the next read.
    tap(&mut runner, "shrink");
    tap(&mut runner, "once");
    assert_eq!(text_of(&runner, "out"), "10");
    assert_eq!(runner.child_derives_evaluated(), 2);
    tap(&mut runner, "thrice");
    assert_eq!(text_of(&runner, "out"), "30");
    assert_eq!(runner.child_derives_evaluated(), 2);
}

#[test]
fn cached_child_derive_inside_map_does_not_hit_call_limit() {
    let source = r#"component App
  state xs = range(65536)
  state n = 1
  view
    Child(xs=xs, n=n)
component Child
  props
    xs: number[]
    n: number
  derive next = n + 1
  derive values = xs.map(x => 1 + next)
  view
    text `${values.length}` testId="last"
"#;
    let plan = contract::compile(source).unwrap();
    let runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&runner, "last"), "65536");
    assert!(runner.journal().all(|line| !line.contains("trapped")));
    assert_eq!(runner.child_derives_evaluated(), 2);
}

#[test]
fn multiple_instances_chained_derives_state_and_provide_cache_independently() {
    let source = r#"component App
  state base = 10
  state mult = 2
  provide
    mult
  action bumpBase
    base = 20
  action bumpMult
    mult = 3
  view
    column
      button "Base" testId="base" press=bumpBase
      button "Mult" testId="mult" press=bumpMult
      Box(id="a", seed=base)
      Box(id="b", seed=base + 5)

component Box
  props
    id: string
    seed: number
  inject
    mult: number
  state local = 1
  derive scaled = seed * mult
  derive total = scaled + local
  action inc
    local = local + 1
  action snap
    local = scaled + scaled
  view
    column
      text `${scaled}:${total}` testId=`out-${id}`
      button "Inc" testId=`inc-${id}` press=inc
      button "Snap" testId=`snap-${id}` press=snap
"#;
    let plan = contract::compile(source).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&runner, "out-a"), "20:21");
    assert_eq!(text_of(&runner, "out-b"), "30:31");
    // 2 instances x 2 derives = 4 evaluations at boot.
    assert_eq!(runner.child_derives_evaluated(), 4);

    // Mutating instance `a`'s local state only invalidates `a`'s `total` (not `a`'s `scaled` or `b`).
    tap(&mut runner, "inc-a");
    assert_eq!(text_of(&runner, "out-a"), "20:22");
    assert_eq!(text_of(&runner, "out-b"), "30:31");
    assert_eq!(runner.child_derives_evaluated(), 5);

    // Reading `scaled` twice in `snap-a` hits `a`'s cache, then recomputes only `a`'s `total`.
    tap(&mut runner, "snap-a");
    assert_eq!(text_of(&runner, "out-a"), "20:60");
    assert_eq!(runner.child_derives_evaluated(), 6);

    // Changing provided `mult` invalidates both instances.
    tap(&mut runner, "mult");
    assert_eq!(text_of(&runner, "out-a"), "30:70");
    assert_eq!(text_of(&runner, "out-b"), "45:46");
    assert_eq!(runner.child_derives_evaluated(), 10);

    // Changing `base` updates both instances independently.
    tap(&mut runner, "base");
    assert_eq!(text_of(&runner, "out-a"), "60:100");
    assert_eq!(text_of(&runner, "out-b"), "75:76");
}

#[test]
fn conditional_arm_child_derive_is_lazy_while_unmounted_and_cached_when_shown() {
    let source = r#"component App
  state show = false
  state n = -1
  action openGood
    n = 25000
    show = true
  action hide
    show = false
    n = -1
  view
    column
      button "Open" testId="open" press=openGood
      button "Hide" testId="hide" press=hide
      if show
        Counter(n=n)

component Counter
  props
    n: number
  state out = 0
  derive total = range(n).filter(i => i % 3 == 0).length
  action thrice
    out = total + total + total
  view
    column
      text `${total} ${total} ${total}` testId="view-total"
      text `${out}` testId="out"
      button "Thrice" testId="thrice" press=thrice
"#;
    let plan = contract::compile(source).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // Unmounted branch must not evaluate `range(-1)` or trap.
    assert_eq!(runner.child_derives_evaluated(), 0);
    assert!(runner.journal().all(|line| !line.contains("trapped")));

    tap(&mut runner, "open");
    assert_eq!(text_of(&runner, "view-total"), "8334 8334 8334");
    assert_eq!(runner.child_derives_evaluated(), 1);

    // Action shares the arm instance's cached value (0 extra evaluations, 0 IterationLimit trap).
    tap(&mut runner, "thrice");
    assert_eq!(text_of(&runner, "out"), "25002");
    assert_eq!(runner.child_derives_evaluated(), 1);
    assert!(runner.journal().all(|line| !line.contains("refused")));

    // Hiding destroys the arm instance; re-opening recreates and evaluates once.
    tap(&mut runner, "hide");
    assert!(runner.journal().all(|line| !line.contains("trapped")));
    tap(&mut runner, "open");
    assert_eq!(text_of(&runner, "out"), "0");
    assert_eq!(text_of(&runner, "view-total"), "8334 8334 8334");
    assert_eq!(runner.child_derives_evaluated(), 2);
}

#[test]
fn for_loop_child_derives_cache_per_row_across_views_and_actions() {
    let source = r#"shape Entry
  id: string
  n: number

component App
  state rows = [Entry(id="r1", n=25000), Entry(id="r2", n=24000)]
  action changeSecond
    rows = rows.map(r => r.id == "r2" ? Entry(id="r2", n=30) : r)
  view
    column
      button "ChangeSecond" testId="change-second" press=changeSecond
      for row in rows key=row.id
        RowCounter(id=row.id, n=row.n)

component RowCounter
  props
    id: string
    n: number
  state out = 0
  derive total = range(n).filter(i => i % 3 == 0).length
  action once
    out = total
  action thrice
    out = total + total + total
  view
    column
      text `${total} ${total} ${total}` testId=`view-${id}`
      text `${out}` testId=`out-${id}`
      button "Once" testId=`once-${id}` press=once
      button "Thrice" testId=`thrice-${id}` press=thrice
"#;
    let plan = contract::compile(source).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&runner, "view-r1"), "8334 8334 8334");
    assert_eq!(text_of(&runner, "view-r2"), "8000 8000 8000");
    assert_eq!(runner.child_derives_evaluated(), 2);

    tap(&mut runner, "once-r1");
    tap(&mut runner, "thrice-r1");
    tap(&mut runner, "thrice-r2");
    assert_eq!(text_of(&runner, "out-r1"), "25002");
    assert_eq!(text_of(&runner, "out-r2"), "24000");
    // Row state writes do not invalidate `total` (which reads only `row.n`).
    assert_eq!(runner.child_derives_evaluated(), 2);
    assert!(runner.journal().all(|line| !line.contains("refused")));

    // Updating only row 2 re-evaluates only row 2's derive.
    tap(&mut runner, "change-second");
    assert_eq!(text_of(&runner, "view-r1"), "8334 8334 8334");
    assert_eq!(text_of(&runner, "view-r2"), "10 10 10");
    assert_eq!(runner.child_derives_evaluated(), 3);
    tap(&mut runner, "thrice-r2");
    assert_eq!(text_of(&runner, "out-r2"), "30");
    assert_eq!(runner.child_derives_evaluated(), 3);
}

#[test]
fn cached_child_derive_trap_recovers_even_when_input_returns_to_pre_trap_value() {
    let source = r#"component App
  state n = 5
  action breakIt
    n = -1
  action restore
    n = 5
  view
    column
      button "Break" testId="break" press=breakIt
      button "Restore" testId="restore" press=restore
      Child(n=n)

component Child
  props
    n: number
  derive count = range(n).length
  view
    text `${count}` testId="count"
"#;
    let plan = contract::compile(source).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(Empty),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(text_of(&runner, "count"), "5");

    tap(&mut runner, "break");
    assert_eq!(text_of(&runner, "count"), "");

    tap(&mut runner, "restore");
    assert_eq!(text_of(&runner, "count"), "5");
}
