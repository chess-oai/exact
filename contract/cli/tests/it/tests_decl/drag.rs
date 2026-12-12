use contract_syntax::{DuringOp, Expr, LayoutOperand, StateComparison, StateOperand, Step};

#[test]
fn a_test_drags_through_waypoints_as_the_driver_does() {
    // #1333: a hold, then legs with their own travel, holds and reads, and
    // the keys held, written as `agent`'s `tap … drag` takes them.
    let src = "test \"hold then drag\"\n  tap \"stage\" drag 100 0 from 50 50 press 500 modifiers \"Shift\" over 200 during \"state\" then 0 80 over 150 hold 100 during \"clock +50\" then -10 0\n";
    let tests = contract::tests(src).unwrap();
    let Step::Drag {
        press,
        modifiers,
        during,
        path,
        ..
    } = &tests[0].steps[0]
    else {
        panic!("{:?}", tests[0].steps[0])
    };
    assert_eq!(
        (*press, modifiers.as_str(), during.as_slice()),
        (
            Some(500.0),
            "Shift",
            [DuringOp::Read("state".to_string())].as_slice()
        )
    );
    assert_eq!(path.len(), 2);
    assert_eq!(
        (path[0].dx, path[0].dy, path[0].over, path[0].hold),
        (0.0, 80.0, Some(150.0), Some(100.0))
    );
    assert_eq!(path[0].during, [DuringOp::Read("clock +50".to_string())]);
    assert_eq!(
        (path[1].dx, path[1].over, path[1].hold),
        (-10.0, None, None)
    );
    let json = contract::tests_json(&tests);
    assert!(
        json.contains("\"press\":500,\"over\":200,\"during\":[\"state\"],\"modifiers\":\"Shift\",\"path\":[{\"dx\":0,\"dy\":80,\"over\":150,\"hold\":100,\"during\":[\"clock +50\"]},{\"dx\":-10,\"dy\":0}]"),
        "{json}"
    );
    // As the driver reads it, a leg's reads may come before its hold.
    contract::tests("test \"t\"\n  tap \"a\" drag 1 0 during \"state\" hold 10\n").unwrap();
    // A leg takes its own travel, hold and reads; the press, start, button and keys are the drag's.
    for (line, says) in [
        (
            "drag 1 0 then 0 1 press 100".to_string(),
            "`press` is the drag's",
        ),
        (
            "drag 1 0 then 0 1 from 1 1".to_string(),
            "`from` is the drag's",
        ),
        (
            "drag 1 0 then 0 1 over 10 over 20".to_string(),
            "given twice in one leg",
        ),
        (
            "drag to \"b\" then 0 1".to_string(),
            "`drag to` takes no `then`",
        ),
        (format!("drag 1 0{}", " then 1 0".repeat(8)), "at most 7"),
    ] {
        let e = contract::tests(&format!("test \"t\"\n  tap \"a\" {line}\n")).unwrap_err();
        assert!(e.message.contains(says), "{line}: {}", e.message);
    }
}

#[test]
fn drag_during_admits_single_reply_expectations_and_refuses_others_by_name() {
    let src = concat!(
        "test \"drag checkpoints\"\n",
        "  tap \"area\" drag 0 -40 mouse hold 300 during \"expect state moves >= 1\" \"expect tree has \\\"ghost\\\"\" \"expect text \\\"status\\\" == \\\"dragging\\\"\" \"expect layout \\\"row\\\" top >= layout \\\"row-at\\\" top + 2\" then 0 -40 over 150 during \"state\" \"expect state y == state target\" \"expect tree missing \\\"hint\\\"\" then 0 0 hold 200 during \"expect layout \\\"row\\\" top == layout \\\"row-at\\\" top within 0.5\"\n",
        "  tap \"knob\" drag to \"slot\" mouse during \"expect state moves >= 1\"\n",
        "  tap \"hold\" drag 0 0 hold 300 during \"state\"\n",
        "  tap \"row\" drag 0 0 press 300 hold 300 during \"expect layout \\\"row\\\" top >= layout \\\"row-at\\\" top + 2\"\n",
    );
    let tests = contract::tests(src).unwrap();
    let Step::Drag { during, path, .. } = &tests[0].steps[0] else {
        panic!("{:?}", tests[0].steps[0]);
    };
    assert!(matches!(
        &during[0],
        DuringOp::Expect(s) if matches!(
            s.as_ref(),
            Step::ExpectState { name, comparison: StateComparison::AtLeast, value: StateOperand::Literal(Expr::Number(n, _)), span }
                if name == "moves" && *n == 1.0 && span.line == 2
        )
    ));
    assert!(matches!(
        &during[1],
        DuringOp::Expect(s) if matches!(s.as_ref(), Step::ExpectTree { target, present: true, span } if target == "ghost" && span.line == 2)
    ));
    assert!(matches!(
        &during[2],
        DuringOp::Expect(s) if matches!(s.as_ref(), Step::ExpectText { target, value, span } if target == "status" && value == "dragging" && span.line == 2)
    ));
    assert!(matches!(
        &during[3],
        DuringOp::Expect(s) if matches!(
            s.as_ref(),
            Step::ExpectLayout { target, dimension, comparison: StateComparison::AtLeast, value: LayoutOperand::BoxMeasure { target: rhs_target, dimension: rhs_dim, offset: Some(2.0) }, tolerance: None, span }
                if target == "row" && dimension == "top" && rhs_target == "row-at" && rhs_dim == "top" && span.line == 2
        )
    ));
    assert!(matches!(&path[0].during[0], DuringOp::Read(op) if op == "state"));
    assert!(matches!(
        &path[0].during[1],
        DuringOp::Expect(s) if matches!(s.as_ref(), Step::ExpectState { name, comparison: StateComparison::Equal, value: StateOperand::State(other), .. } if name == "y" && other == "target")
    ));
    assert!(matches!(
        &path[1].during[0],
        DuringOp::Expect(s) if matches!(s.as_ref(), Step::ExpectLayout { target, tolerance: Some(0.5), .. } if target == "row")
    ));
    let json: serde_json::Value = serde_json::from_str(&contract::tests_json(&tests)).unwrap();
    assert_eq!(json[0]["steps"][0]["during"][0]["op"], "expect-state");
    assert_eq!(json[0]["steps"][0]["during"][1]["op"], "expect-tree");
    assert_eq!(json[0]["steps"][0]["during"][2]["op"], "expect-text");
    assert_eq!(json[0]["steps"][0]["during"][3]["op"], "expect-layout");
    assert_eq!(json[0]["steps"][0]["during"][3]["value"]["offset"], 2);
    assert_eq!(json[0]["steps"][0]["path"][0]["during"][0], "state");
    assert_eq!(
        json[0]["steps"][0]["path"][0]["during"][1]["state"],
        "target"
    );
    assert_eq!(
        json[0]["steps"][0]["path"][0]["during"][2]["present"],
        false
    );
    assert_eq!(
        json[0]["steps"][0]["path"][1]["during"][0]["op"],
        "expect-layout"
    );
    assert_eq!(
        json[0]["steps"][0]["path"][1]["during"][0]["tolerance"],
        0.5
    );
    assert_eq!(json[0]["steps"][3]["during"][0]["op"], "expect-layout");

    for (op, expected) in [
        ("expect layout \\\"a\\\" baseline >= 10", "baseline"),
        (
            "expect layout \\\"a\\\" baseline == layout \\\"b\\\" baseline",
            "baseline",
        ),
        (
            "expect layout \\\"a\\\" top >= layout \\\"b\\\" baseline",
            "baseline",
        ),
        ("expect name \\\"a\\\" == \\\"Play\\\"", "expect name"),
        (
            "expect sample \\\"a\\\" at 1 1 == \\\"#ff0000\\\"",
            "expect sample",
        ),
        (
            "expect screenshot \\\"a\\\" matches \\\"ref.png\\\"",
            "expect screenshot",
        ),
        ("expect disabled \\\"a\\\"", "expect disabled"),
        ("expect enabled \\\"a\\\"", "expect enabled"),
        ("expect open \\\"a\\\"", "expect open"),
        ("expect closed \\\"a\\\"", "expect closed"),
        ("expect focused \\\"a\\\"", "expect focused"),
        ("expect refusal \\\"save\\\"", "expect refusal"),
        ("expect sent save times == 1", "expect sent"),
        ("expect fetch \\\"/items\\\" times == 1", "expect fetch"),
        ("expect sound has \\\"a.wav\\\"", "expect sound"),
        (
            "expect mediasession owner == \\\"v\\\"",
            "expect mediasession",
        ),
        ("expect wakelock held", "expect wakelock"),
        ("expect drag \\\"a\\\" none", "expect drag"),
        ("expect perf query a == 1", "expect perf"),
        ("expect no failures", "expect no failures"),
        ("expect midi has \\\"out\\\" 90", "expect midi"),
    ] {
        let e = contract::tests(&format!(
            "test \"t\"\n  tap \"a\" drag 0 -40 during \"{op}\"\n"
        ))
        .unwrap_err();
        assert_eq!(e.id, "syntax-expected-step", "{op}: {e}");
        assert!(e.message.contains(expected), "{op}: {}", e.message);
    }

    for (drag, says) in [
        ("drag 0 0 during \"expect state moves >= 1\"", "stationary"),
        (
            "drag 0 0 hold 0 during \"expect state moves >= 1\"",
            "stationary",
        ),
        (
            "drag 0 -40 then 0 0 during \"expect state moves >= 1\"",
            "leg 2",
        ),
        (
            "drag 0 -40 then 0 0 hold 0 during \"expect layout \\\"a\\\" top >= 10\"",
            "leg 2",
        ),
        (
            "drag 0 -40 during \"expect state a == 1\\nexpect state b == 2\"",
            "single line",
        ),
        ("drag 0 -40 during \"expect\\nstate a == 1\"", "single line"),
    ] {
        let e = contract::tests(&format!("test \"t\"\n  tap \"a\" {drag}\n")).unwrap_err();
        assert!(e.message.contains(says), "{drag}: {}", e.message);
    }

    // Plain reads stay uncapped; checkpoint expectations are capped at 32 per leg.
    assert!(contract::tests(&format!(
        "test \"t\"\n  tap \"a\" drag 0 -40 during{} \"expect state moves >= 1\"\n",
        " \"state\"".repeat(33)
    ))
    .is_ok());
    let e = contract::tests(&format!(
        "test \"t\"\n  tap \"a\" drag 0 -40 during{}\n",
        " \"expect state moves >= 1\"".repeat(33)
    ))
    .unwrap_err();
    assert!(e.message.contains("at most 32"), "{}", e.message);

    // State-path operands inside `during` type-check against the app's declarations.
    let dir = std::env::temp_dir().join(format!("exact-drag-expect-types-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(
        &app,
        "component App\n  state moves = 0\n  state label = \"ok\"\n  view\n    text label\n",
    )
    .unwrap();
    let mut ok = contract::tests(
        "test \"ok\"\n  tap \"a\" drag 0 -40 during \"expect state moves >= state moves\"\n",
    )
    .unwrap();
    assert!(contract::resolve_test_states_path(&app, &mut ok).is_ok());
    let mut bad = contract::tests(
        "test \"bad\"\n  tap \"a\" drag 0 -40 during \"expect state moves == state label\"\n",
    )
    .unwrap();
    let errs = contract::resolve_test_states_path(&app, &mut bad).unwrap_err();
    assert!(
        errs[0].message.contains("cannot compare"),
        "{}",
        errs[0].message
    );
    let _ = std::fs::remove_dir_all(&dir);
}
