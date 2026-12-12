use super::*;
use std::cell::Cell;

thread_local! {
    pub(super) static DECODES: Cell<usize> = const { Cell::new(0) };
}

#[test]
fn unrelated_commits_do_not_decode_the_router_at_any_stack_depth() {
    let table = Table {
        routes: [
            ("home", "/", None, true),
            ("thread", "/t/:thread", Some(0), false),
        ]
        .into_iter()
        .map(|(name, pattern, parent, tab)| exact_route::Route {
            name: name.into(),
            pattern: pattern.into(),
            parent,
            tab,
            notfound: false,
            ..Default::default()
        })
        .collect(),
        ..Default::default()
    };
    let mut decodes = Vec::new();
    for depth in [1, 4, 16] {
        let mut runner = Runner::boot(
            test_fixture::plan(&table),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for visit in 1..=depth {
            runner
                .act("push", vec![Value::str(&format!("/t/{visit}"))])
                .unwrap();
        }
        runner.take_router_change();
        runner.act("back", vec![]).unwrap();
        let value = runner.slot("nav").unwrap().clone();
        assert_eq!(runner.derive("depth"), Some(&Value::Number(depth as f64)));
        let before = DECODES.get();
        for edit in 0..100 {
            runner
                .act("encode", vec![Value::str(&format!("edit {edit}"))])
                .unwrap();
        }
        decodes.push(DECODES.get() - before);
        assert_eq!(runner.slot("encoded"), Some(&Value::str("edit%2099")));
        assert!(crate::compare::same(runner.slot("nav").unwrap(), &value));
        assert_eq!(runner.location_ahead(), Some(format!("/t/{depth}")));
        let pending = runner.take_router_change().unwrap();
        assert_eq!(pending.visits.len(), depth);
        assert_eq!(pending.removed.len(), 1);
        runner
            .act("encode", vec![Value::str("after drain")])
            .unwrap();
        assert!(runner.take_router_change().is_none());
    }
    assert_eq!(
        decodes,
        [0, 0, 0],
        "100 unrelated commits at depths 1, 4 and 16"
    );
}

#[test]
fn reads_of_another_router_leave_the_committed_one_decoded() {
    let table = Table {
        routes: [
            ("home", "/", None, true),
            ("thread", "/t/:thread", Some(0), false),
        ]
        .into_iter()
        .map(|(name, pattern, parent, tab)| exact_route::Route {
            name: name.into(),
            pattern: pattern.into(),
            parent,
            tab,
            ..Default::default()
        })
        .collect(),
        ..Default::default()
    };
    let runner = Runner::boot(
        test_fixture::plan(&table),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/t/1",
    )
    .unwrap();
    let nav = runner.slot("nav").unwrap().clone();
    let router = runner.router.as_ref().unwrap();
    let call = |f, args: &[Value]| router.call(&runner.plan, f, args, None).unwrap();
    let other = call(Stdlib::Push, &[nav.clone(), Value::str("/t/2")]);
    let shown = call(Stdlib::Top, &[nav.clone()]);
    call(Stdlib::Top, &[other.clone()]);
    let before = DECODES.get();
    for _ in 0..100 {
        call(Stdlib::Top, &[other.clone()]);
        assert_eq!(router.read(&nav).unwrap().tabs[0].stack.len(), 2);
        assert_eq!(call(Stdlib::Top, &[nav.clone()]), shown);
    }
    assert_eq!(DECODES.get() - before, 0);
}

#[test]
fn tab_back_target_is_cached_with_zero_decodes_at_scale() {
    let mut routes = vec![
        exact_route::Route {
            name: "today".into(),
            pattern: "/".into(),
            parent: None,
            tab: true,
            ..Default::default()
        },
        exact_route::Route {
            name: "history".into(),
            pattern: "/history".into(),
            parent: None,
            tab: true,
            ..Default::default()
        },
    ];
    for i in 0..97 {
        routes.push(exact_route::Route {
            name: format!("item_{i}"),
            pattern: format!("/item/{i}"),
            parent: Some(0),
            tab: false,
            ..Default::default()
        });
    }
    let table = Table {
        routes,
        ..Default::default()
    };
    let mut runner = Runner::boot(
        test_fixture::plan(&table),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(runner.tab_back_target(), None, "first tab root");
    for i in 0..64 {
        runner
            .act("push", vec![Value::str(&format!("/item/{i}"))])
            .unwrap();
    }
    assert_eq!(runner.tab_back_target(), None, "first tab pushed route");
    runner.act("select", vec![Value::str("history")]).unwrap();
    let target = runner.tab_back_target().expect("later tab root").clone();
    assert_eq!(target.tab, "today");
    assert_eq!(target.location, "/item/63");
    let before = DECODES.get();
    for edit in 0..100 {
        runner
            .act("encode", vec![Value::str(&format!("label {edit}"))])
            .unwrap();
        assert_eq!(runner.tab_back_target(), Some(&target));
        assert_eq!(runner.location_beneath(target.from), None);
    }
    assert_eq!(
        DECODES.get() - before,
        0,
        "label updates and Back target reads must perform zero router decodes"
    );
    // Pushed route on the later tab: tab_back_target is None (a pop runs instead).
    runner.act("push", vec![Value::str("/item/0")]).unwrap();
    assert_eq!(runner.tab_back_target(), None);

    // Untabbed table: tab_back_target is always None.
    let untabbed = Table {
        routes: vec![
            exact_route::Route {
                name: "home".into(),
                pattern: "/".into(),
                ..Default::default()
            },
            exact_route::Route {
                name: "detail".into(),
                pattern: "/detail".into(),
                parent: Some(0),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let mut runner = Runner::boot(
        test_fixture::plan(&untabbed),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(runner.tab_back_target(), None);
    runner.act("push", vec![Value::str("/detail")]).unwrap();
    assert_eq!(runner.tab_back_target(), None);
}

#[test]
fn host_tab_back_handles_rooted_launch_and_webview_root() {
    let table = Table {
        routes: vec![
            exact_route::Route {
                name: "today".into(),
                pattern: "/".into(),
                tab: true,
                ..Default::default()
            },
            exact_route::Route {
                name: "history".into(),
                pattern: "/history".into(),
                tab: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let plan = |webview: bool, with_navigate: bool| {
        let mut b = test_fixture::builder(&table);
        let root_node = if webview {
            exact_kernel::NodeType::WebView as u8
        } else {
            exact_kernel::NodeType::View as u8
        };
        let go = b
            .plan()
            .actions
            .iter()
            .position(|a| b.plan().str(a.name) == "go")
            .map(|i| exact_plan::ActionsId(i as u32))
            .expect("test fixture defines go action");
        let handlers = if with_navigate {
            vec![(EventKind::Navigate, go, &[][..])]
        } else {
            vec![]
        };
        b.node(
            root_node,
            Some(exact_plan::NodesId(0)),
            None,
            0,
            &[],
            &handlers,
            None,
        );
        b.finish().unwrap()
    };
    // Rooted launch at "/history": `today` is not yet in `nav.tabs`.
    // Both with `navigate=go` and without `navigate`, host_tab_back seats and selects `today`.
    for (webview, with_navigate) in [(false, true), (false, false), (true, true)] {
        let built = plan(webview, with_navigate);
        let mut runner = crate::time::launching_with(
            crate::time::Launch {
                rooted: true,
                ..Default::default()
            },
            || {
                Runner::boot(
                    built,
                    (),
                    exact_kernel::Kernel::with_monospace(),
                    Default::default(),
                    "/history",
                )
                .unwrap()
            },
        );
        let target = runner.tab_back_target().expect("rooted history").clone();
        assert_eq!(target.tab, "today");
        assert_eq!(target.location, "/");
        let root_view = runner.kernel().node(runner.roots()[0]).unwrap().children()[0];
        let advanced = runner.host_navigation_at(
            crate::runner::NativeNavigation::BackToFirstTab {
                root: root_view,
                from: target.from,
            },
            10.,
        );
        assert!(
            advanced.error.is_none(),
            "webview={webview} with_navigate={with_navigate}: {:?}",
            advanced.error
        );
        assert_eq!(
            runner.selected_tab().as_deref(),
            Some("today"),
            "webview={webview} with_navigate={with_navigate}"
        );
        assert_eq!(runner.tab_back_target(), None);
        // Must have selected `today` (depth 1 on today), not pushed "/" onto history.
        assert_eq!(runner.derive("depth"), Some(&Value::Number(1.0)));
    }
}

/// An external entry keeps its location only where the route table admits it
/// unchanged, and each router change says so of its visit (LLP 1133.004 §9
/// P5): a `notfound` visit included, which a navigation root's `navigate`
/// opens again.
#[test]
fn an_external_entry_keeps_its_location_only_when_admitted_unchanged() {
    use exact_route::{ExternalPolicy, Route};
    let route = |name: &str, pattern: &str, external, external_fallback| Route {
        name: name.into(),
        pattern: pattern.into(),
        external,
        external_fallback,
        ..Default::default()
    };
    let table = Table {
        routes: vec![
            route("home", "/", ExternalPolicy::Link, None),
            route("chat", "/conversations/:id", ExternalPolicy::Link, None),
            route("secret", "/secret", ExternalPolicy::None, None),
            route("transfer", "/transfer", ExternalPolicy::None, Some(0)),
            Route {
                notfound: true,
                ..route("notfound", "", ExternalPolicy::Link, None)
            },
        ],
        external: ExternalPolicy::None,
        external_fallback: Some(0),
    };
    let mut runner = Runner::boot(
        test_fixture::plan(&table),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/conversations/c1?tab=1#msg-1",
    )
    .unwrap();
    // Each change a host presents says whether an external entry keeps its visit's location.
    let published = |runner: &mut Runner<()>| runner.take_router_change().unwrap().external;
    assert!(published(&mut runner));

    // The canonical path and query, without the fragment; `_exact_share` is stripped as the tap strips it.
    let c1 = Some("/conversations/c1?tab=1".to_owned());
    assert_eq!(
        runner.admitted_external("/conversations/c1?tab=1#msg-9"),
        c1
    );
    assert_eq!(
        runner.admitted_external("/conversations/x/../c1?tab=1&_exact_share=forged"),
        c1
    );
    assert_eq!(
        runner.admitted_external("conversations/c2"),
        Some("/conversations/c2".to_owned())
    );

    // A route that refuses external entry, or redirects it to a fallback, keeps none.
    assert_eq!(runner.admitted_external("/secret"), None);
    assert_eq!(runner.admitted_external("/transfer"), None);
    runner.act("push", vec![Value::str("/secret")]).unwrap();
    assert!(!published(&mut runner));
    runner.act("push", vec![Value::str("/transfer")]).unwrap();
    assert!(!published(&mut runner));
    runner.act("push", vec![Value::str("/")]).unwrap();
    assert!(published(&mut runner));

    // `notfound` admits the entry: whether its tap reaches the visit is where the host sends it.
    assert_eq!(
        runner.admitted_external("/bogus"),
        Some("/bogus".to_owned())
    );
    runner.act("push", vec![Value::str("/bogus")]).unwrap();
    assert!(published(&mut runner));

    assert!(
        !runner.journal().any(|line| line.contains("external entry")),
        "{:?}",
        runner.journal().collect::<Vec<_>>()
    );
}

#[test]
fn refused_commit_drops_queued_router_refusals_while_idle_commit_logs_them() {
    use exact_plan::{asm::Asm, Opcode, Stdlib, TypeKind};
    let table = Table {
        routes: [
            ("home", "/", None, true),
            ("detail", "/detail", Some(0), false),
        ]
        .into_iter()
        .map(|(name, pattern, parent, tab)| exact_route::Route {
            name: name.into(),
            pattern: pattern.into(),
            parent,
            tab,
            notfound: false,
            ..Default::default()
        })
        .collect(),
        ..Default::default()
    };
    let mut b = test_fixture::builder(&table);
    let string = b.primitive(TypeKind::String);
    let nav = exact_plan::SlotsId(1);
    let mut a = Asm::new();
    // Queue a router refusal, then trap so the commit is refused after queueing it.
    a.load_slot(nav)
        .load_param(0)
        .call(Stdlib::Push)
        .store_slot(nav)
        .load_param(0)
        .load_param(0)
        .op(Opcode::Add, &[])
        .op(Opcode::Unit, &[]);
    let code = b.code(a);
    b.action("refuse_then_fail", &[("location", string)], &[nav], code);
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let err = runner
        .act("refuse_then_fail", vec![Value::str("/absent")])
        .unwrap_err();
    assert!(
        matches!(
            err,
            RunnerError::Evaluation { ref error, .. }
                if matches!(error.as_ref(), RunnerError::Trap(_))
        ),
        "expected Trap refusal, got {err:?}"
    );
    let refused_count = |r: &Runner<()>| {
        r.journal()
            .filter(|l| l.contains("router push refused"))
            .count()
    };
    assert_eq!(refused_count(&runner), 0, "refused commit logs no refusal");

    // A later standing commit must not inherit the refused commit's queued router refusal.
    runner.act("push", vec![Value::str("/detail")]).unwrap();
    assert_eq!(
        refused_count(&runner),
        0,
        "stale router refusal leaked into later standing commit"
    );

    // An idle standing commit that refuses a route still logs its own refusal.
    runner.act("push", vec![Value::str("/absent")]).unwrap();
    assert_eq!(
        refused_count(&runner),
        1,
        "idle standing commit still logs its own router refusal"
    );
}

#[test]
fn path_parameter_trap_logs_path_refusal_while_dropping_speculative_push_refusal() {
    use exact_plan::{asm::Asm, Opcode, Stdlib, TypeKind};
    let table = Table {
        routes: [
            ("home", "/", None, true),
            ("detail", "/detail", Some(0), false),
        ]
        .into_iter()
        .map(|(name, pattern, parent, tab)| exact_route::Route {
            name: name.into(),
            pattern: pattern.into(),
            parent,
            tab,
            notfound: false,
            ..Default::default()
        })
        .collect(),
        ..Default::default()
    };
    let mut b = test_fixture::builder(&table);
    let string = b.primitive(TypeKind::String);
    let nav = exact_plan::SlotsId(1);
    let mut a = Asm::new();
    // Queue a speculative `router push refused`, then fail with `EncodeRouteSegment("")`.
    a.load_slot(nav)
        .load_param(0)
        .call(Stdlib::Push)
        .store_slot(nav)
        .load_param(1)
        .call(Stdlib::EncodeRouteSegment)
        .op(Opcode::Pop, &[])
        .op(Opcode::Unit, &[]);
    let code = b.code(a);
    b.action(
        "push_then_bad_path",
        &[("location", string), ("segment", string)],
        &[nav],
        code,
    );
    let mut runner = Runner::boot(
        b.finish().unwrap(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let err = runner
        .act(
            "push_then_bad_path",
            vec![Value::str("/absent"), Value::str("")],
        )
        .unwrap_err();
    assert!(
        err.is_path_parameter(),
        "expected PathParameter, got {err:?}"
    );
    let push_refusals = runner
        .journal()
        .filter(|l| l.contains("router push refused"))
        .count();
    let path_refusals = runner
        .journal()
        .filter(|l| l.contains("router path refused: a path parameter cannot be empty"))
        .count();
    assert_eq!(push_refusals, 0, "speculative push refusal must be dropped");
    assert_eq!(path_refusals, 1, "causing path refusal must be journaled");

    // Next standing commit inherits no stale refusal.
    runner.act("push", vec![Value::str("/detail")]).unwrap();
    assert_eq!(
        runner
            .journal()
            .filter(|l| l.contains("router push refused"))
            .count(),
        0
    );
    assert_eq!(
        runner
            .journal()
            .filter(|l| l.contains("router path refused"))
            .count(),
        1
    );
}

#[test]
fn system_back_pops_duplicate_url_on_one_stack_while_go_stays_pure() {
    use exact_plan::{asm::Asm, Opcode, Stdlib, TypeKind};
    let table = Table {
        routes: vec![
            exact_route::Route {
                name: "home".into(),
                pattern: "/".into(),
                ..Default::default()
            },
            exact_route::Route {
                name: "detail".into(),
                pattern: "/detail".into(),
                parent: Some(0),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let build = |mode: &str| {
        let mut b = test_fixture::builder(&table);
        let string = b.primitive(TypeKind::String);
        let nav = exact_plan::SlotsId(1);
        let handler_action = match mode {
            "go" => Some(
                b.plan()
                    .actions
                    .iter()
                    .position(|a| b.plan().str(a.name) == "go")
                    .map(|i| exact_plan::ActionsId(i as u32))
                    .unwrap(),
            ),
            "decline" => {
                let mut a = Asm::new();
                // Evaluate go(nav, url) inside the action, then decline by writing nav = nav.
                a.load_slot(nav)
                    .load_param(0)
                    .call(Stdlib::Go)
                    .op(Opcode::Pop, &[])
                    .load_slot(nav)
                    .store_slot(nav)
                    .op(Opcode::Unit, &[]);
                let code = b.code(a);
                Some(b.action("decline", &[("url", string)], &[nav], code))
            }
            "none" => None,
            _ => unreachable!(),
        };
        let handlers = handler_action
            .map(|act| vec![(EventKind::Navigate, act, &[][..])])
            .unwrap_or_default();
        b.node(
            exact_kernel::NodeType::View as u8,
            Some(exact_plan::NodesId(0)),
            None,
            0,
            &[],
            &handlers,
            None,
        );
        b.finish().unwrap()
    };

    let boot_dup = |mode: &str| {
        let mut runner = Runner::boot(
            build(mode),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let root_view = runner.kernel().node(runner.roots()[0]).unwrap().children()[0];
        let root_id = runner.carry_router().unwrap().1.tabs[0].stack[0].id;
        runner.act("push", vec![Value::str("/detail")]).unwrap();
        runner.act("replace", vec![Value::str("/")]).unwrap();
        let stack = runner.carry_router().unwrap().1.tabs[0].stack.clone();
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].id, root_id);
        assert_eq!(stack[0].url, "/");
        assert_eq!(stack[1].url, "/");
        assert_ne!(stack[1].id, root_id);
        (runner, root_view, root_id, stack[1].id)
    };

    // 1. Ordinary `go(nav, "/")` keeps LLP 1038's pure top-idempotence law (depth stays 2).
    let (mut runner, root_view, root_id, dup_id) = boot_dup("go");
    runner.act("go", vec![Value::str("/")]).unwrap();
    assert_eq!(runner.derive("depth"), Some(&Value::Number(2.0)));
    assert_eq!(runner.location_beneath(dup_id).as_deref(), Some("/"));

    // 2. System Back with `navigate=go` pops to the earlier "/" visit (depth 1, Back disabled).
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::Back {
            root: root_view,
            from: Some(dup_id),
            to: None,
            acted: false,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.derive("depth"), Some(&Value::Number(1.0)));
    assert_eq!(
        runner.carry_router().unwrap().1.tabs[0].stack[0].id,
        root_id
    );
    assert_eq!(runner.location_beneath(root_id), None);

    // 3. Routeless System Back (`from: None`) also pops the duplicate top "/".
    let (mut runner, root_view, root_id, _) = boot_dup("go");
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::Back {
            root: root_view,
            from: None,
            to: None,
            acted: false,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.derive("depth"), Some(&Value::Number(1.0)));
    assert_eq!(
        runner.carry_router().unwrap().1.tabs[0].stack[0].id,
        root_id
    );

    // 4. History jump across [/, /detail, /] from top "/" to root "/" pops to depth 1.
    let (mut runner, root_view, root_id, _) = boot_dup("go");
    runner.act("push", vec![Value::str("/detail")]).unwrap();
    runner.act("replace", vec![Value::str("/")]).unwrap();
    let top_id = runner.carry_router().unwrap().1.tabs[0]
        .stack
        .last()
        .unwrap()
        .id;
    assert_eq!(runner.derive("depth"), Some(&Value::Number(3.0)));
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::Back {
            root: root_view,
            from: Some(top_id),
            to: Some(root_id),
            acted: false,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.derive("depth"), Some(&Value::Number(1.0)));
    assert_eq!(
        runner.carry_router().unwrap().1.tabs[0].stack[0].id,
        root_id
    );

    // 5. A declining `navigate` handler (`nav = nav`) keeps both "/" visits.
    let (mut runner, root_view, _, dup_id) = boot_dup("decline");
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::Back {
            root: root_view,
            from: Some(dup_id),
            to: None,
            acted: false,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.derive("depth"), Some(&Value::Number(2.0)));

    // 6. A root without `navigate` pops directly to depth 1.
    let (mut runner, root_view, root_id, dup_id) = boot_dup("none");
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::Back {
            root: root_view,
            from: Some(dup_id),
            to: None,
            acted: false,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.derive("depth"), Some(&Value::Number(1.0)));
    assert_eq!(
        runner.carry_router().unwrap().1.tabs[0].stack[0].id,
        root_id
    );
}

#[test]
fn tab_back_override_matches_derived_and_inline_go_but_keeps_declines_and_select() {
    use exact_plan::{asm::Asm, Opcode, Stdlib, TypeKind};
    let table = Table {
        routes: vec![
            exact_route::Route {
                name: "today".into(),
                pattern: "/".into(),
                tab: true,
                ..Default::default()
            },
            exact_route::Route {
                name: "history".into(),
                pattern: "/history".into(),
                tab: true,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let build = |mode: &str, derive_loc: &str| {
        let mut b = test_fixture::builder(&table);
        let string = b.primitive(TypeKind::String);
        let nav = exact_plan::SlotsId(1);
        let nav_ty = b.plan().slot(nav).ty;
        let loc_str = b.str(derive_loc);
        let hist_str = b.str("history");
        let mut d_asm = Asm::new();
        d_asm.load_slot(nav).str(loc_str).call(Stdlib::Go);
        let d_code = b.code(d_asm);
        let stay_derive = b.derive("stay", nav_ty, d_code);
        let handler_action = match mode {
            "inline" => {
                let mut a = Asm::new();
                a.load_slot(nav)
                    .str(loc_str)
                    .call(Stdlib::Go)
                    .store_slot(nav)
                    .op(Opcode::Unit, &[]);
                let code = b.code(a);
                b.action("follow", &[("url", string)], &[nav], code)
            }
            "derive" => {
                let mut a = Asm::new();
                a.load_derive(stay_derive)
                    .store_slot(nav)
                    .op(Opcode::Unit, &[]);
                let code = b.code(a);
                b.action("follow", &[("url", string)], &[nav], code)
            }
            "decline" => {
                let mut a = Asm::new();
                a.load_slot(nav).store_slot(nav).op(Opcode::Unit, &[]);
                let code = b.code(a);
                b.action("follow", &[("url", string)], &[nav], code)
            }
            "select" => {
                let mut a = Asm::new();
                a.load_slot(nav)
                    .str(hist_str)
                    .call(Stdlib::Select)
                    .store_slot(nav)
                    .op(Opcode::Unit, &[]);
                let code = b.code(a);
                b.action("follow", &[("url", string)], &[nav], code)
            }
            _ => unreachable!(),
        };
        b.node(
            exact_kernel::NodeType::View as u8,
            Some(exact_plan::NodesId(0)),
            None,
            0,
            &[],
            &[(EventKind::Navigate, handler_action, &[][..])],
            None,
        );
        b.finish().unwrap()
    };

    // Shared URL: push "/history" onto `today`, then select `history`.
    for (mode, want_tab) in [
        ("inline", "today"),
        ("derive", "today"),
        ("decline", "history"),
        ("select", "history"),
    ] {
        let mut runner = Runner::boot(
            build(mode, "/history"),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        runner.act("push", vec![Value::str("/history")]).unwrap();
        runner.act("select", vec![Value::str("history")]).unwrap();
        // Force `stay` derive evaluation BEFORE Back runs so its value is cached.
        assert!(runner.derive("stay").is_some(), "{mode}");
        let target = runner.tab_back_target().expect("history root").clone();
        assert_eq!(target.location, "/history");
        let root_view = runner.kernel().node(runner.roots()[0]).unwrap().children()[0];
        let adv = runner.host_navigation_at(
            crate::runner::NativeNavigation::BackToFirstTab {
                root: root_view,
                from: target.from,
            },
            10.,
        );
        assert!(adv.error.is_none(), "{mode}: {:?}", adv.error);
        assert_eq!(
            runner.selected_tab().as_deref(),
            Some(want_tab),
            "mode={mode}"
        );
    }

    // Rooted launch at "/history" with a boot-cached `derive stay = go(nav, "/")`.
    let built = build("derive", "/");
    let mut runner = crate::time::launching_with(
        crate::time::Launch {
            rooted: true,
            ..Default::default()
        },
        || {
            Runner::boot(
                built,
                (),
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/history",
            )
            .unwrap()
        },
    );
    assert!(runner.derive("stay").is_some());
    let target = runner.tab_back_target().expect("rooted history").clone();
    assert_eq!(target.location, "/");
    let root_view = runner.kernel().node(runner.roots()[0]).unwrap().children()[0];
    let adv = runner.host_navigation_at(
        crate::runner::NativeNavigation::BackToFirstTab {
            root: root_view,
            from: target.from,
        },
        10.,
    );
    assert!(adv.error.is_none(), "{:?}", adv.error);
    assert_eq!(runner.selected_tab().as_deref(), Some("today"));
}
