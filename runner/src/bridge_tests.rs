use super::*;
use exact_kernel::{NodeType, PropId, PropKind, PropValue};

/// Stage 14 C2: a computed `symbol:` source naming an icon is written
/// from its row through `exact_kernel::Icon`, so an even-odd icon's
/// source keeps its `evenodd:` marker and a nonzero one is as before.
#[test]
fn a_computed_icon_source_keeps_its_fill_rule() {
    let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
    b.icon(
        "icon.ring",
        "",
        "0 0 24 24",
        "evenodd:M0 0h4v4H0Z;M1 1h2v2H1Z",
        "icons/ring.svg",
    );
    b.icon(
        "icon.dot",
        "circle",
        "0 0 24 24",
        "M0 0h1Z",
        "icons/dot.svg",
    );
    b.icon(
        "icon.odd",
        "",
        "0 0 24 24",
        "winding:M0 0h1Z",
        "icons/odd.svg",
    );
    let plan = b.finish().unwrap();
    let source = |v: &str| match icon_source(&plan, PropId::ImageSource, PropValue::Str(v.into())) {
        PropValue::Str(s) => s.to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        source("symbol:icon.ring"),
        "symbol:icon||0 0 24 24|evenodd:M0 0h4v4H0Z;M1 1h2v2H1Z|icons/ring.svg"
    );
    assert_eq!(
        source("symbol:icon.dot"),
        "symbol:icon|circle|0 0 24 24|M0 0h1Z|icons/dot.svg"
    );
    assert_eq!(
        source("symbol:sf/circle"),
        "symbol:icon|circle|0 0 24 24|M0 0h1Z|icons/dot.svg"
    );
    assert_eq!(
        source("symbol:icon.odd"),
        "symbol:icon.odd",
        "a row no reader reads is left as named"
    );
}

#[test]
fn runtime_css_family_members_keep_quoted_commas_and_order() {
    assert_eq!(
        runtime_family_members("Missing, 'A, B', ui-monospace"),
        [
            RuntimeFamilyMember {
                name: "Missing".into(),
                quoted: false
            },
            RuntimeFamilyMember {
                name: "A, B".into(),
                quoted: true
            },
            RuntimeFamilyMember {
                name: "ui-monospace".into(),
                quoted: false
            },
        ]
    );
    assert!(runtime_family_members("'unfinished, serif").is_empty());
    assert!(runtime_family_members("serif,,monospace").is_empty());
}

#[test]
fn invalid_runtime_lists_do_not_intern() {
    let mut fonts = RuntimeFonts::default();
    for value in [
        "inherit",
        "initial",
        "unset",
        "revert",
        "revert-layer",
        "serif,,monospace",
        "'unfinished",
        // Not CSS identifiers: the browser refuses the declaration.
        "Arial;",
        "1Arial",
        "Arial 2",
        "Arial!",
        "Foo/Bar",
        "-1x",
        "Arial, 1x",
        "Arial, initial",
        "default",
        "serif Foo",
        "Monospace Foo",
    ] {
        assert_eq!(fonts.intern(value, 8), None, "{value}");
    }
    assert!(fonts.names().is_empty());
    assert_eq!(fonts.intern("'inherit', Arial", 8), Some(8));
    for value in [
        "'Arial;'",
        "Helvetica Neue",
        "Helvetica\tNeue",
        "-x",
        "--x",
        "_x",
        "a-b_c9",
        "\\31 x",
        "Foo default",
        "inherit Foo",
        "Foo serif",
        "emoji Foo",
        "ui-monospace Foo",
        "Ünï",
    ] {
        assert!(fonts.intern(value, 8).is_some(), "{value}");
    }
}

#[test]
fn runtime_lists_stop_before_the_host_font_stack() {
    let mut fonts = RuntimeFonts::default();
    let last = HOST_FONT_STACK - 1;
    let compiled = usize::from(last);
    assert_eq!(fonts.intern("Arial", compiled), Some(last));
    assert_eq!(fonts.intern("Courier New", compiled), None);
    assert_eq!(fonts.intern("Arial", compiled), Some(last));
    assert_eq!(fonts.names(), ["Arial"]);
}

/// CSS-wide keywords: `initial` is the row's initial value, the
/// kernel's family 0, not the parent's; `revert` on an author style,
/// with no user-agent rule for the row, is `unset`, as `inherit` is.
#[test]
fn initial_is_the_kernel_family_and_revert_inherits() {
    let family = StyleId::FontFamily as u16;
    for keyword in ["initial", "INITIAL", " initial "] {
        let mut style = StyleProps::default();
        set_style(&mut style, family, &Value::Number(4.0), 8).unwrap();
        set_style(&mut style, family, &Value::str(keyword), 8).unwrap();
        assert!(style.mask.has(StyleId::FontFamily), "{keyword}");
        assert_eq!(style.font_family, 0, "{keyword}");
    }
    for keyword in ["inherit", "unset", "revert", "Revert-Layer"] {
        assert!(unsets(family, &Value::str(keyword)), "{keyword}");
    }
    assert!(!unsets(family, &Value::str("initial")));
}

#[test]
fn a_platform_color_is_admitted_only_as_a_plan_literal() {
    let literal = "-exact-platform-color(ios bridgeTestColor, #010203)";
    let mut plan = exact_plan::Plan::default();
    plan.strings.push(literal);
    let color = StyleId::TextColor as u16;
    let mut style = StyleProps::default();
    assert!(set_plan_style(&mut style, color, &Value::str(literal), &plan).is_ok());
    for built in [
        "-exact-platform-color(ios bridgeTestOtherColor, #010203)",
        "linear-gradient(-exact-platform-color(ios bridgeTestColor, #010203), #fff)",
    ] {
        assert!(
            matches!(
                set_plan_style(&mut style, color, &Value::str(built), &plan),
                Err(BridgeError::StyleKind { .. })
            ),
            "{built}"
        );
    }
    assert!(set_plan_style(&mut style, color, &Value::str("#fff"), &plan).is_ok());
}

#[test]
fn uncalled_declared_fn_matches_base_across_bridge_uses_and_structure() {
    const COLOR: &str = "-exact-platform-color(ios bridgeTestColor, #010203)";
    const SEGMENT: &str = "env(viewport-segment-width 0 0)";
    const DEAD_COLOR: &str = "-exact-platform-color(ios bridgeDeadOnlyColor, #0a0b0c)";
    const LIVE_COLOR: &str = "-exact-platform-color(ios bridgeKeptColor, #040506)";
    let color_id = StyleId::TextColor as u16;
    let faces_json = format!(r#"[{{"color":"{COLOR}"}}]"#);

    let declare_uncalled = |b: &mut exact_plan::builder::PlanBuilder| {
        let _u42 = b.declare_fn(0, true, |_| {
            let mut a = exact_plan::asm::Asm::new();
            a.number(42.0);
            a.finish()
        });
        let _u2 = b.declare_fn(0, true, |_| {
            let mut a = exact_plan::asm::Asm::new();
            a.number(2.0);
            a.finish()
        });
        let _u_strings = b.declare_fn(0, true, |b| {
            let c = b.str(COLOR);
            let s = b.str(SEGMENT);
            let d = b.str(DEAD_COLOR);
            let mut a = exact_plan::asm::Asm::new();
            a.str(c)
                .simple(exact_plan::Opcode::Pop)
                .str(s)
                .simple(exact_plan::Opcode::Pop)
                .str(d);
            a.finish()
        });
    };

    let assert_identical = |label: &str,
                            base: &exact_plan::Plan,
                            with_uncalled: &exact_plan::Plan,
                            expect_color: bool,
                            expect_segments: bool| {
        assert_eq!(with_uncalled, base, "{label}: Plan");
        assert_eq!(with_uncalled.encode(), base.encode(), "{label}: encode()");
        assert_eq!(
            with_uncalled.structure(),
            base.structure(),
            "{label}: structure()"
        );
        assert_eq!(
            with_uncalled.fn_count(),
            base.fn_count(),
            "{label}: fn_count"
        );
        for plan in [base, with_uncalled] {
            let mut style = StyleProps::default();
            assert_eq!(
                set_plan_style(&mut style, color_id, &Value::str(COLOR), plan).is_ok(),
                expect_color,
                "{label}: set_plan_style(COLOR)"
            );
            assert!(
                matches!(
                    set_plan_style(&mut style, color_id, &Value::str(DEAD_COLOR), plan),
                    Err(BridgeError::StyleKind { .. })
                ),
                "{label}: DEAD_COLOR must stay refused"
            );
            let mut refused = Vec::new();
            let _ = atom_face_paint(
                plan,
                PropId::AtomFaces,
                PropValue::Str(faces_json.clone().into()),
                &mut refused,
            );
            assert_eq!(
                refused.is_empty(),
                expect_color,
                "{label}: atom_face_paint(COLOR)"
            );
            assert_eq!(
                crate::uses::uses(plan).has(crate::uses::Capability::Segments),
                expect_segments,
                "{label}: uses(Segments)"
            );
        }
    };

    // 1. Plain plan + live platform color & icon (Round 9 #1): uncalled
    //    function never leaks COLOR/SEGMENT into bridge or uses().
    let build_plain = |with_uncalled: bool| -> exact_plan::Plan {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let num = b.primitive(exact_plan::TypeKind::Number);
        let str_ty = b.primitive(exact_plan::TypeKind::String);
        if with_uncalled {
            declare_uncalled(&mut b);
        }
        let kept = b.constant(&Value::str(LIVE_COLOR));
        b.derive("kept_color", str_ty, kept);
        b.icon("icon.ok", "checkmark", "0 0 24 24", "M0 0h1Z", "");
        let one = b.constant(&Value::Number(1.0));
        b.derive("one", num, one);
        b.finish().unwrap()
    };
    let plain_base = build_plain(false);
    let plain_dead = build_plain(true);
    assert_identical("plain", &plain_base, &plain_dead, false, false);
    let mut style = StyleProps::default();
    assert!(set_plan_style(&mut style, color_id, &Value::str(LIVE_COLOR), &plain_dead).is_ok());
    assert_eq!(
        icon_of(&plain_dead, &plain_dead.icons[0]).unwrap().path,
        "M0 0h1Z"
    );

    // 2. Round 11 Finding 1: COLOR & SEGMENT only in baked resource values
    //    (NOT in plan.strings), both fresh and reopened.
    let build_baked_only = |with_uncalled: bool| -> exact_plan::Plan {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let str_ty = b.primitive(exact_plan::TypeKind::String);
        if with_uncalled {
            declare_uncalled(&mut b);
        }
        let _ = b.resource("r_c", "src", &[], str_ty, Some(&Value::str(COLOR)));
        let _ = b.resource("r_s", "src", &[], str_ty, Some(&Value::str(SEGMENT)));
        b.finish().unwrap()
    };
    let baked_base = build_baked_only(false);
    let baked_fresh = build_baked_only(true);
    assert_identical("baked-only fresh", &baked_base, &baked_fresh, false, false);
    let mut baked_r = exact_plan::builder::PlanBuilder::from_plan(baked_base.clone());
    declare_uncalled(&mut baked_r);
    let baked_reopened = baked_r.finish().unwrap();
    assert_identical(
        "baked-only reopened",
        &baked_base,
        &baked_reopened,
        false,
        false,
    );

    // 3. Round 11 Finding 2: fresh builder standalone b.str(COLOR/SEGMENT),
    //    both fresh and reopened.
    let build_standalone = |with_uncalled: bool| -> exact_plan::Plan {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let _ = b.str(COLOR);
        let _ = b.str(SEGMENT);
        if with_uncalled {
            declare_uncalled(&mut b);
        }
        b.finish().unwrap()
    };
    let stand_base = build_standalone(false);
    let stand_fresh = build_standalone(true);
    assert_identical("standalone fresh", &stand_base, &stand_fresh, true, true);
    let mut stand_r = exact_plan::builder::PlanBuilder::from_plan(stand_base.clone());
    declare_uncalled(&mut stand_r);
    let stand_reopened = stand_r.finish().unwrap();
    assert_identical(
        "standalone reopened",
        &stand_base,
        &stand_reopened,
        true,
        true,
    );

    // 4. Round 10 #1: interned COLOR/SEGMENT + baked resource values, reopened.
    let mut both_b = exact_plan::builder::PlanBuilder::new(0, 0);
    let str_ty = both_b.primitive(exact_plan::TypeKind::String);
    let _ = both_b.str(COLOR);
    let _ = both_b.str(SEGMENT);
    let _ = both_b.resource("theme_color", "src", &[], str_ty, Some(&Value::str(COLOR)));
    let _ = both_b.resource("pane_width", "src", &[], str_ty, Some(&Value::str(SEGMENT)));
    let both_base = both_b.finish().unwrap();
    let mut both_r = exact_plan::builder::PlanBuilder::from_plan(both_base.clone());
    declare_uncalled(&mut both_r);
    let both_reopened = both_r.finish().unwrap();
    assert_identical(
        "interned+baked reopened",
        &both_base,
        &both_reopened,
        true,
        true,
    );

    // 5. Round 11 Finding 3: derives `a = 1`, `b = 2` with uncalled fn
    //    returning `2` declared before them keep identical code offsets.
    let build_d12 = |with_uncalled: bool| -> exact_plan::Plan {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let num = b.primitive(exact_plan::TypeKind::Number);
        if with_uncalled {
            declare_uncalled(&mut b);
        }
        let c1 = b.constant(&Value::Number(1.0));
        let c2 = b.constant(&Value::Number(2.0));
        b.derive("a", num, c1);
        b.derive("b", num, c2);
        b.finish().unwrap()
    };
    let d12_base = build_d12(false);
    let d12_dead = build_d12(true);
    assert_identical("derives 1 & 2", &d12_base, &d12_dead, false, false);
    assert_eq!(d12_dead.derives[0].body, d12_base.derives[0].body);
    assert_eq!(d12_dead.derives[1].body, d12_base.derives[1].body);
}

/// LLP 1115.002 D6: a metric's name is the compiler's. A row its author
/// wrote never reads one, whatever built the value; a row of a sheet
/// the compiler wrote holds the metric's value in this process's column
/// (the web's, until a host says its platform).
#[test]
fn a_metric_is_read_only_on_a_row_the_compiler_wrote() {
    let plan = exact_plan::Plan::default();
    let row = |written| exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: StyleId::MinHeight as u16,
        expr: Default::default(),
        written,
    };
    let name = Value::str("-exact-grouped-row-min-height");
    let mut style = StyleProps::default();
    assert!(matches!(
        set_binding_style(&mut style, &row(true), &name, &plan),
        Err(BridgeError::StyleKind { .. })
    ));
    assert!(!style.mask.has(StyleId::MinHeight));
    set_binding_style(&mut style, &row(false), &name, &plan).unwrap();
    assert_eq!(style.min_height, exact_kernel::Dimension::Points(52.0));
    assert!(!style.written.has(StyleId::MinHeight), "the platform's");
}

/// LLP 1115.000 D2: where two bindings set one row the node has the
/// winner's bit, an implied winner's too. A compiled plan has one
/// binding a row, but validation admits two.
#[test]
fn a_later_binding_for_the_same_row_brings_its_own_written_bit() {
    let plan = exact_plan::Plan::default();
    let row = |written| exact_plan::BindingsRow {
        kind: exact_plan::BindingKind::Style,
        id: StyleId::TextColor as u16,
        expr: Default::default(),
        written,
    };
    let mut style = StyleProps::default();
    set_binding_style(&mut style, &row(true), &Value::str("#ff0000"), &plan).unwrap();
    assert!(style.written.has(StyleId::TextColor));
    set_binding_style(&mut style, &row(false), &Value::str("#0000ff"), &plan).unwrap();
    assert!(style.mask.has(StyleId::TextColor), "the row is still set");
    assert!(
        !style.written.has(StyleId::TextColor),
        "the implied winner takes the written bit off"
    );
    set_binding_style(&mut style, &row(true), &Value::str("#00ff00"), &plan).unwrap();
    assert!(style.written.has(StyleId::TextColor));
}

#[test]
fn css_percentages_accept_browser_exponents() {
    exact_kernel::style::link_grid();
    let mut style = StyleProps::default();
    set_style(
        &mut style,
        StyleId::GridTemplateColumns as u16,
        &Value::str("1e2%"),
        0,
    )
    .unwrap();
    assert_eq!(style.rare.grid_template_columns.css(), "100%");
}

/// Bare-node computed `outline` rejects `solid` while preserving `none`; `:focus-visible`
/// looks admit `solid` and `:hover` looks reject it.
#[test]
fn base_outline_rejects_solid_while_focus_visible_look_admits_it() {
    let plan = exact_plan::Plan::default();
    let outline = StyleId::OutlineStyle as u16;
    let mut base = StyleProps::default();
    assert!(matches!(
        set_plan_style(&mut base, outline, &Value::str("solid"), &plan),
        Err(BridgeError::StyleKind {
            style: StyleId::OutlineStyle,
            ..
        })
    ));
    assert!(!base.mask.has(StyleId::OutlineStyle));
    set_plan_style(&mut base, outline, &Value::str("none"), &plan).unwrap();
    assert_eq!(base.outline_style, exact_kernel::OutlineStyle::None);

    let mut hover = StyleProps::default();
    assert!(matches!(
        set_look_style(
            &mut hover,
            exact_kernel::LOOK_HOVER,
            outline,
            true,
            &Value::str("solid"),
            &plan,
        ),
        Err(BridgeError::StyleKind {
            style: StyleId::OutlineStyle,
            ..
        })
    ));
    let mut focus = StyleProps::default();
    set_look_style(
        &mut focus,
        exact_kernel::LOOK_FOCUS_VISIBLE,
        outline,
        true,
        &Value::str("solid"),
        &plan,
    )
    .unwrap();
    assert_eq!(focus.outline_style, exact_kernel::OutlineStyle::Solid);
    assert!(focus.written.has(StyleId::OutlineStyle));
}

#[test]
fn option_bool_aria_props_bridge_unset_bool_and_words() {
    let mut count = 0;
    for p in PropId::ALL.into_iter().filter(|p| p.admits_option_bool()) {
        count += 1;
        assert_eq!(
            prop_value(NodeType::View, p as u16, &Value::Option(None)),
            Err(BridgeError::Unset(p)),
            "{p:?}"
        );
        for b in [false, true] {
            let want = match p.kind() {
                PropKind::Bool => PropValue::Bool(b),
                PropKind::Str => PropValue::Str(if b { "true" } else { "false" }.into()),
                _ => unreachable!(),
            };
            assert_eq!(
                prop_value(NodeType::View, p as u16, &Value::some(Value::Bool(b))),
                Ok((p, want)),
                "{p:?} {b}"
            );
        }
        for bad in [
            Value::some(Value::str("true")),
            Value::some(Value::Number(1.0)),
            Value::some(Value::Option(None)),
        ] {
            assert!(
                matches!(
                    prop_value(NodeType::View, p as u16, &bad),
                    Err(BridgeError::PropKind { prop, .. }) if prop == p
                ),
                "{p:?} {bad:?}"
            );
        }
    }
    assert_eq!(count, 15);
    for p in [
        PropId::Disabled,
        PropId::Checked,
        PropId::Inert,
        PropId::AccessibilityLabel,
        PropId::AccessibilitySort,
    ] {
        assert!(
            matches!(
                prop_value(NodeType::View, p as u16, &Value::Option(None)),
                Err(BridgeError::PropKind { prop, .. }) if prop == p
            ),
            "{p:?}"
        );
    }
}

#[test]
fn omits_empty_props_bridge_empty_string_to_unset_and_keep_values() {
    let mut count = 0;
    for p in PropId::ALL
        .into_iter()
        .filter(|p| p.omits_empty(NodeType::View))
    {
        count += 1;
        assert_eq!(
            prop_value(NodeType::View, p as u16, &Value::str("")),
            Err(BridgeError::Unset(p)),
            "{p:?}"
        );
        assert_eq!(
            prop_value(NodeType::View, p as u16, &Value::str("0")),
            Ok((p, PropValue::Str("0".into()))),
            "{p:?}"
        );
    }
    assert_eq!(count, 25);
    assert_eq!(
        prop_value(
            NodeType::View,
            PropId::AccessibilityRoleDescription as u16,
            &Value::str("   ")
        ),
        Err(BridgeError::Unset(PropId::AccessibilityRoleDescription))
    );
    assert_eq!(
        prop_value(
            NodeType::View,
            PropId::AccessibilityRoleDescription as u16,
            &Value::str("slide")
        ),
        Ok((
            PropId::AccessibilityRoleDescription,
            PropValue::Str("slide".into())
        ))
    );
    assert_eq!(
        prop_value(
            NodeType::View,
            PropId::AccessibilityChecked as u16,
            &Value::Bool(true)
        ),
        Ok((PropId::AccessibilityChecked, PropValue::Str("true".into())))
    );
    assert_eq!(
        prop_value(
            NodeType::View,
            PropId::AccessibilityChecked as u16,
            &Value::str("mixed")
        ),
        Ok((PropId::AccessibilityChecked, PropValue::Str("mixed".into())))
    );
    // Decorative `<img alt="">` stays written on images, while `aria-label=""` omits elsewhere.
    assert_eq!(
        prop_value(
            NodeType::Image,
            PropId::AccessibilityLabel as u16,
            &Value::str("")
        ),
        Ok((PropId::AccessibilityLabel, PropValue::Str("".into())))
    );
    assert_eq!(
        prop_value(
            NodeType::Pressable,
            PropId::AccessibilityLabel as u16,
            &Value::str("")
        ),
        Err(BridgeError::Unset(PropId::AccessibilityLabel))
    );
    for kept in [
        PropId::AccessibilityInvalid,
        PropId::WritingSuggestions,
        PropId::Value,
        PropId::Placeholder,
        PropId::Title,
    ] {
        assert_eq!(
            prop_value(NodeType::View, kept as u16, &Value::str("")),
            Ok((kept, PropValue::Str("".into()))),
            "{kept:?}"
        );
    }
}

/// A computed `none` is no material: the row cleared, nothing journaled
/// (euxy's capsule, glass at rest and none while a charge holds).
#[test]
fn a_computed_none_material_clears_the_row() {
    use crate::{DataError, DataSource, Event, Runner};
    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }
    let plan = contract::compile("component App\n  state on = false\n  action flip\n    on = not on\n  view\n    button press=flip testId=\"cap\" backgroundMaterial=(on ? \"none\" : \"glass\")\n      text \"x\"\n").unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let material = |r: &Runner<NoData>| {
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("cap")[0]).unwrap();
        (
            node.id,
            node.props
                .str(PropId::BackgroundMaterial)
                .map(str::to_owned),
        )
    };
    let (id, glass) = material(&r);
    assert_eq!(glass.as_deref(), Some("glass"));
    r.dispatch(id, Event::Press).unwrap();
    assert_eq!(material(&r).1, None);
    assert!(
        !r.journal().any(|l| l.contains("invalid")),
        "{:?}",
        r.journal().collect::<Vec<_>>()
    );
    r.dispatch(id, Event::Press).unwrap();
    assert_eq!(material(&r).1.as_deref(), Some("glass"));
    assert_eq!(
        prop_value(
            NodeType::View,
            PropId::BackgroundMaterial as u16,
            &Value::str("none")
        ),
        Err(BridgeError::Unset(PropId::BackgroundMaterial))
    );
}

#[test]
fn live_theme_edits_to_hash_ids_never_resolve_as_font_stacks() {
    use exact_kernel::style::theme::{self, Kind};
    use exact_kernel::StyleValue;
    use exact_plan::StackMemberKind;

    let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
    let inter = b.font_family("Inter", &[]);
    let stack = b.font_stack(&[(StackMemberKind::Family, Some(inter))]);
    b.theme_token("font.body", "", "Inter", Kind::Family as u8, &[]);
    b.theme_token(
        "type.body",
        "",
        "600 16px/24px Inter",
        Kind::Type as u8,
        &[],
    );
    let plan = b.finish().unwrap();

    // Baseline: mapped family resolves to its declared stack id.
    let _guard = theme::bind(&theme_table(&plan));
    assert_eq!(
        theme::measured(StyleId::FontFamily, &StyleValue::Text("font.body".into())),
        Some(StyleValue::Number(f64::from(stack.0)))
    );
    drop(_guard);

    // Editing a family or type token to `#0`, `#<stack>`, `#12`, or `#65535` (HOST_FONT_STACK)
    // must never resolve as a font stack id.
    for spoof in [
        "#0".to_string(),
        format!("#{}", stack.0),
        "#12".to_string(),
        format!("#{HOST_FONT_STACK}"),
    ] {
        edit_token(&plan, "font.body", &spoof, &[]);
        edit_token(
            &plan,
            "type.body",
            &format!("italic 600 16px/24px {spoof}"),
            &[],
        );
        let _guard = theme::bind(&theme_table(&plan));
        assert_eq!(
            theme::measured(StyleId::FontFamily, &StyleValue::Text("font.body".into())),
            None,
            "family token spoof {spoof}"
        );
        assert_eq!(
            theme::measured(StyleId::FontFamily, &StyleValue::Text("type.body".into())),
            None,
            "type token family spoof {spoof}"
        );
        // Other type token parts still resolve when only the family is unmapped.
        assert_eq!(
            theme::measured(StyleId::FontSize, &StyleValue::Text("type.body".into())),
            Some(StyleValue::Text("16px".into())),
            "type token size kept for {spoof}"
        );
        assert_eq!(
            theme::measured(StyleId::FontWeight, &StyleValue::Text("type.body".into())),
            Some(StyleValue::Number(600.0)),
            "type token weight kept for {spoof}"
        );
    }
    let _ = role_overrides(&plan);
}
