use super::*;
use crate::wire::Op;
use crate::PropValue;

#[test]
fn bound_field_value_follows_the_field_type() {
    let raw = " a\nb\r\nc\rd ";
    let stripped = " abcd ";
    for (tag, kind, value, expected) in [
        ("input", None, raw, stripped),
        ("input", Some("text"), raw, stripped),
        ("input", Some("search"), raw, stripped),
        ("input", Some("tel"), raw, stripped),
        ("input", Some("url"), raw, "abcd"),
        ("input", Some("email"), raw, "abcd"),
        ("input", Some("url"), "\t\u{c} a b \u{c}\t", "a b"),
        ("input", Some("email"), "\t\u{c} a b \u{c}\t", "a b"),
        ("input", Some("url"), "a b", "a b"),
        ("input", Some("email"), "a b", "a b"),
        ("input", Some("password"), raw, stripped),
        ("input", Some("number"), raw, raw),
        ("input", None, stripped, stripped),
        ("input", None, "\r\n", ""),
        ("textarea", None, "a\r\nb\rc", "a\nb\nc"),
    ] {
        let mut props = PropList::default();
        props.set(PropId::SemanticTag, tag.into());
        props.set(PropId::Value, value.into());
        if let Some(kind) = kind {
            props.set(PropId::Type, kind.into());
        }
        let shown = bound_field_value(&props);
        assert_eq!(shown, expected, "{tag} {kind:?}");
        assert_eq!(
            matches!(shown, std::borrow::Cow::Borrowed(_)),
            value == expected,
            "{tag} {kind:?} {value:?}"
        );
    }
    assert!(matches!(
        bound_field_value(&PropList::default()),
        std::borrow::Cow::Borrowed("")
    ));
}

#[test]
fn html_floating_point_number_validation_matches_spec() {
    for good in [
        "0", "-0", "42", "-3.14", ".5", "-.5", "1e5", "1E+5", "1.5e-2",
    ] {
        assert!(is_valid_floating_point_number(good), "{good:?}");
    }
    for bad in [
        "", "+1", "1.", ".", "-", " 1", "1 ", "1e", "1e+", "abc", "NaN", "Infinity", "1e500",
    ] {
        assert!(!is_valid_floating_point_number(bad), "{bad:?}");
    }
}

#[test]
fn invalid_input_type_falls_back_to_text_per_html() {
    let raw = "a\nb\r\nc";
    for kind in [
        None,
        Some("text"),
        Some("TEXT"),
        Some("unknown"),
        Some("datetime"),
        Some(""),
    ] {
        let mut props = PropList::default();
        props.set(PropId::SemanticTag, "input".into());
        props.set(PropId::Value, raw.into());
        props.set(PropId::Maxlength, PropValue::Int(4));
        if let Some(kind) = kind {
            props.set(PropId::Type, kind.into());
        }
        assert_eq!(resolved_input_type(&props), "text", "{kind:?}");
        assert!(is_text_input_type(&props), "{kind:?}");
        assert!(has_text_selection_api(&props), "{kind:?}");
        assert!(is_plain_text_input_type(&props), "{kind:?}");
        assert_eq!(bound_field_value(&props), "abc", "{kind:?}");
        assert_eq!(text_maxlength(&props), Some(4), "{kind:?}");
        assert_eq!(limit_text(&props, "abcdef"), "abcd", "{kind:?}");
    }

    // `email` is a text input (strips line breaks, honours maxlength) without selection API.
    let mut email = PropList::default();
    email.set(PropId::Type, "email".into());
    email.set(PropId::Value, raw.into());
    email.set(PropId::Maxlength, PropValue::Int(5));
    assert!(is_text_input_type(&email));
    assert!(is_plain_text_input_type(&email));
    assert!(!has_text_selection_api(&email));
    assert_eq!(bound_field_value(&email), "abc");
    assert_eq!(text_maxlength(&email), Some(5));

    // `password` has maxlength, line-break stripping, and selection API, but is not plain text.
    let mut password = PropList::default();
    password.set(PropId::Type, "password".into());
    password.set(PropId::Value, raw.into());
    password.set(PropId::Maxlength, PropValue::Int(5));
    assert!(is_text_input_type(&password));
    assert!(has_text_selection_api(&password));
    assert!(!is_plain_text_input_type(&password));
    assert_eq!(bound_field_value(&password), "abc");
    assert_eq!(text_maxlength(&password), Some(5));

    // Non-text HTML input types keep their value verbatim and ignore maxlength/selection API.
    for kind in [
        "number",
        "color",
        "date",
        "time",
        "datetime-local",
        "hidden",
        "range",
        "checkbox",
        "radio",
        "file",
        "month",
        "week",
    ] {
        let mut props = PropList::default();
        props.set(PropId::Type, kind.into());
        props.set(PropId::Value, raw.into());
        props.set(PropId::Maxlength, PropValue::Int(2));
        assert_eq!(resolved_input_type(&props), kind, "{kind}");
        assert!(!is_text_input_type(&props), "{kind}");
        assert!(!has_text_selection_api(&props), "{kind}");
        assert!(!is_plain_text_input_type(&props), "{kind}");
        assert_eq!(bound_field_value(&props), raw, "{kind}");
        assert_eq!(text_maxlength(&props), None, "{kind}");
        assert_eq!(limit_text(&props, "abcdef"), "abcdef", "{kind}");
    }

    // `bound_value` preserves raw values for non-TextInput controls like `<select>` while
    // treating `<input type="select">` (an invalid input type) as text.
    let mut select = PropList::default();
    select.set(PropId::Type, "select".into());
    select.set(PropId::Value, raw.into());
    assert_eq!(bound_value(NodeType::Control, &select), raw);
    assert_eq!(bound_value(NodeType::TextInput, &select), "abc");
}

fn select() -> Kernel {
    let mut k = Kernel::with_monospace();
    let mut ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::Control,
        },
        Op::SetProp {
            id: 2,
            prop: PropId::Type,
            value: PropValue::Str("select".into()),
        },
    ];
    for (id, value, text) in [(3, Some("s"), "  System\n default "), (4, None, "Dark")] {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::Text,
        });
        ops.push(Op::SetProp {
            id,
            prop: PropId::SemanticTag,
            value: PropValue::Str("option".into()),
        });
        ops.push(Op::SetProp {
            id,
            prop: PropId::Text,
            value: PropValue::Str(text.into()),
        });
        if let Some(v) = value {
            ops.push(Op::SetProp {
                id,
                prop: PropId::Value,
                value: PropValue::Str(v.into()),
            });
        }
    }
    ops.push(Op::SetProp {
        id: 4,
        prop: PropId::Disabled,
        value: PropValue::Bool(true),
    });
    ops.push(Op::SetChildren {
        id: 2,
        children: vec![3, 4],
    });
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2],
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    k
}

#[test]
fn date_values_are_htmls_formats() {
    use ControlKind::*;
    for (kind, ok) in [
        (Date, "2026-09-27"),
        (Date, "2024-02-29"),
        (Date, ""),
        (Time, "14:30"),
        (Time, "14:30:15"),
        (Time, "14:30:15.5"),
        (DateTimeLocal, "2026-09-27T14:30"),
        (DateTimeLocal, "2026-09-27 14:30"),
        (DateTimeLocal, "2026-09-27T14:30:45.500"),
    ] {
        assert!(kind.valid_value(ok), "{kind:?} {ok}");
    }
    for (kind, bad) in [
        (Date, "2026-13-01"),
        (Date, "2025-02-29"),
        (Date, "26-09-27"),
        (Date, "0000-01-01"),
        (Time, "24:00"),
        (Time, "9:30"),
        (Time, "14:30:15."),
        (DateTimeLocal, "2026-09-27  14:30"),
        (DateTimeLocal, "2026-09-27"),
    ] {
        assert!(!kind.valid_value(bad), "{kind:?} {bad}");
    }
}

#[test]
fn date_numbers_are_milliseconds_without_a_time_zone() {
    use ControlKind::*;
    for (kind, text, number) in [
        (Date, "0001-01-01", -62_135_596_800_000),
        (Date, "1969-12-31", -86_400_000),
        (Date, "1970-01-01", 0),
        (Date, "10000-01-01", 253_402_300_800_000),
        (Date, "010000-01-01", 253_402_300_800_000),
        (Time, "09:00", 32_400_000),
        (Time, "09:00:00", 32_400_000),
        (Time, "09:00:00.1", 32_400_100),
        (Time, "09:00:00.10", 32_400_100),
        (Time, "09:00:00.100", 32_400_100),
        (Time, "23:59:59.999", 86_399_999),
        (DateTimeLocal, "1969-12-31T23:59:59.999", -1),
        (DateTimeLocal, "1970-01-01T00:00:00.001", 1),
    ] {
        assert_eq!(kind.date_value(text), Some(number), "{kind:?} {text}");
    }
    for (year, days) in [(1900, 1), (2000, 2), (2024, 2), (2100, 1), (u32::MAX, 1)] {
        let before = Date.date_value(&format!("{year}-02-28")).unwrap();
        let after = Date.date_value(&format!("{year}-03-01")).unwrap();
        assert_eq!(after - before, days * 86_400_000, "{year}");
    }
    for kind in [Date, Time, DateTimeLocal, Range] {
        assert_eq!(kind.date_value(""), None);
        assert_eq!(kind.date_value("invalid"), None);
    }
}

#[test]
fn a_range_clamps_and_snaps_as_html_does() {
    let mut props = PropList::default();
    let r = Range::of(&props);
    assert_eq!((r.min, r.max, r.step), (0.0, 100.0, Some(1.0)));
    assert_eq!(r.shown(&props), 50.0);
    assert_eq!(r.keyboard_steps(), (1.0, 10.0));
    assert_eq!(r.sanitize(40.5), 41.0);
    assert_eq!(r.sanitize(140.0), 100.0);
    props.set(PropId::Min, PropValue::Str("0.85".into()));
    props.set(PropId::Max, PropValue::Str("1.25".into()));
    props.set(PropId::Step, PropValue::Str("0.01".into()));
    let r = Range::of(&props);
    assert_eq!(r.sanitize(1.123), 1.12);
    assert_eq!(r.sanitize(0.1), 0.85);
    props.set(PropId::Step, PropValue::Str("any".into()));
    assert_eq!(Range::of(&props).sanitize(1.123), 1.123);
    let range = Range {
        min: 0.,
        max: 20.,
        step: None,
    };
    assert_eq!(range.keyboard_steps(), (0.2, 2.0));
    props.set(PropId::Step, PropValue::Str("0.3".into()));
    props.set(PropId::Min, PropValue::Str("0".into()));
    props.set(PropId::Max, PropValue::Str("1".into()));
    assert_eq!(
        Range::of(&props).sanitize(1.0),
        0.9,
        "a step past max steps back"
    );
}

#[test]
fn a_progress_holds_its_value_to_htmls_bounds() {
    let mut props = PropList::default();
    props.set(PropId::Type, PropValue::Str("progress".into()));
    assert_eq!(
        ControlKind::of(NodeType::Control, &props),
        Some(ControlKind::Progress),
        "no value: the activity indicator"
    );
    props.set(PropId::Value, PropValue::Str("0.25".into()));
    assert_eq!(
        ControlKind::of(NodeType::Control, &props),
        Some(ControlKind::ProgressBar)
    );
    let p = Progress::of(&props);
    assert_eq!((p.value, p.max, p.fraction()), (0.25, 1.0, 0.25));
    props.set(PropId::Max, PropValue::Str("8".into()));
    props.set(PropId::Value, PropValue::Str("3".into()));
    assert_eq!(Progress::of(&props).fraction(), 0.375);
    props.set(PropId::Value, PropValue::Str("9".into()));
    assert_eq!(Progress::of(&props).value, 8.0, "above max: max");
    props.set(PropId::Value, PropValue::Str("-1".into()));
    assert_eq!(Progress::of(&props).value, 0.0, "below 0: 0");
    props.set(PropId::Value, PropValue::Str("lots".into()));
    assert_eq!(Progress::of(&props).value, 0.0, "unreadable: 0");
    props.set(PropId::Max, PropValue::Str("0".into()));
    props.set(PropId::Value, PropValue::Str("0.5".into()));
    assert_eq!(Progress::of(&props).max, 1.0, "a max of 0 or less: 1");
}

#[test]
fn a_selects_options_are_its_children_by_htmls_rules() {
    let k = select();
    let choices = k.select_choices(2);
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0].value, "s");
    assert_eq!(choices[0].label, "System default");
    assert_eq!(choices[1].value, "Dark", "no value: the label");
    assert!(choices[1].disabled);
    assert_eq!(k.select_chosen(2).map(|c| c.value), Some("s".into()));
    assert!(k.select_choices(1).is_empty());
    assert_eq!(
        ControlKind::of(NodeType::Control, k.node(2).unwrap().props),
        Some(ControlKind::Select)
    );
}

#[test]
fn option_labels_collapse_only_html_whitespace() {
    let mut k = select();
    let label = "\u{a0}b\u{a0}c\u{b}\u{2003}";
    k.apply(
        0,
        2,
        &[
            Op::SetProp {
                id: 4,
                prop: PropId::Text,
                value: PropValue::Str(format!("\t\n {label}\r\u{c}").into()),
            },
            Op::SetProp {
                id: 2,
                prop: PropId::Value,
                value: PropValue::Str(label.into()),
            },
        ],
    )
    .unwrap();
    let choices = k.select_choices(2);
    assert_eq!(choices[1].label, label);
    assert_eq!(choices[1].value, label);
    assert_eq!(k.select_chosen(2).map(|c| c.view), Some(4));
}

#[test]
fn option_values_ignore_text_transform() {
    let mut k = select();
    let mut style = crate::StyleProps::default();
    style
        .set_dynamic(
            StyleId::TextTransform,
            &crate::StyleValue::Text("uppercase".into()),
        )
        .unwrap();
    k.apply(
        0,
        2,
        &[
            Op::SetStyle {
                id: 1,
                patch: Box::new(style),
            },
            Op::SetProp {
                id: 2,
                prop: PropId::Value,
                value: "Dark".into(),
            },
        ],
    )
    .unwrap();
    let choices = k.select_choices(2);
    assert_eq!(choices[0].value, "s");
    assert_eq!(choices[1].label, "DARK");
    assert_eq!(choices[1].value, "Dark");
    assert_eq!(k.select_chosen(2).map(|c| c.view), Some(4));
}

#[test]
fn option_values_include_own_text_and_descendants() {
    let mut k = select();
    k.apply(
        0,
        2,
        &[
            Op::CreateView {
                id: 5,
                node_type: NodeType::Text,
            },
            Op::SetProp {
                id: 5,
                prop: PropId::Text,
                value: "er".into(),
            },
            Op::SetChildren {
                id: 4,
                children: vec![5],
            },
            Op::SetProp {
                id: 2,
                prop: PropId::Value,
                value: "Darker".into(),
            },
        ],
    )
    .unwrap();
    let choices = k.select_choices(2);
    assert_eq!(choices[1].value, "Darker");
    assert_eq!(choices[1].label, "Darker", "the label reads the same text");
    assert_eq!(k.select_chosen(2).map(|c| c.view), Some(4));
}

#[test]
fn a_radios_group_is_its_name_in_tree_order() {
    let mut k = Kernel::with_monospace();
    let mut ops = vec![Op::CreateView {
        id: 1,
        node_type: NodeType::View,
    }];
    for (id, name, disabled) in [
        (2, "a", false),
        (3, "b", false),
        (4, "a", true),
        (5, "a", false),
        (6, "", false),
    ] {
        ops.push(Op::CreateView {
            id,
            node_type: NodeType::Control,
        });
        ops.push(Op::SetProp {
            id,
            prop: PropId::Type,
            value: PropValue::Str("radio".into()),
        });
        ops.push(Op::SetProp {
            id,
            prop: PropId::Name,
            value: PropValue::Str(name.into()),
        });
        if disabled {
            ops.push(Op::SetProp {
                id,
                prop: PropId::Disabled,
                value: PropValue::Bool(true),
            });
        }
    }
    ops.push(Op::SetChildren {
        id: 1,
        children: vec![2, 3, 4, 5, 6],
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    assert_eq!(k.radio_group(2), vec![2, 4, 5]);
    assert_eq!(k.radio_group(3), vec![3]);
    assert_eq!(k.radio_group(6), vec![6], "no name: a group of its own");
    assert!(k.radio_group(1).is_empty());
    // The arrows skip a disabled radio and wrap.
    assert_eq!(k.radio_step(2, true), Some(5));
    assert_eq!(k.radio_step(5, true), Some(2));
    assert_eq!(k.radio_step(2, false), Some(5));
    assert_eq!(k.radio_step(3, true), None);
    assert_eq!(k.radio_value(2), "on");
}

#[test]
fn an_arrow_at_a_menu_button_opens_its_menu_at_an_end() {
    let mut k = Kernel::with_monospace();
    // 2 to 8 are buttons, 9 a menu whose row 10 names it too, 11 a popover
    // that is no menu, 13 a tablist whose button 14 names the menu, 15 an
    // `aria-disabled` column whose buttons 16 and 17 (`aria-disabled="false"`)
    // name it, and 18 a button with an `href`, which the web makes a link.
    let views = [9, 11, 13, 15];
    let mut ops: Vec<Op> = (1..=18)
        .map(|id| Op::CreateView {
            id,
            node_type: if id == 1 || views.contains(&id) {
                NodeType::View
            } else {
                NodeType::Pressable
            },
        })
        .collect();
    for (id, prop, value) in [
        (2, PropId::Popovertarget, "m"),
        (3, PropId::Commandfor, "m"),
        (3, PropId::Command, "show-popover"),
        (4, PropId::Commandfor, "m"),
        (4, PropId::Command, "Toggle-Popover"),
        (5, PropId::Commandfor, "m"),
        (5, PropId::Command, "hide-popover"),
        (6, PropId::Popovertarget, "m"),
        (6, PropId::Popovertargetaction, "hide"),
        (7, PropId::Popovertarget, "plain"),
        (8, PropId::Popovertarget, "m"),
        (8, PropId::Popovertargetaction, "show"),
        (9, PropId::Id, "m"),
        (9, PropId::Popover, "auto"),
        (9, PropId::AccessibilityRole, "menu"),
        (10, PropId::Popovertarget, "m"),
        (11, PropId::Id, "plain"),
        (11, PropId::Popover, "auto"),
        (13, PropId::AccessibilityRole, "tablist"),
        (14, PropId::Popovertarget, "m"),
        (16, PropId::Popovertarget, "m"),
        (17, PropId::Popovertarget, "m"),
        (18, PropId::Popovertarget, "m"),
        (18, PropId::Href, "/somewhere"),
    ] {
        let value = PropValue::Str(value.into());
        ops.push(Op::SetProp { id, prop, value });
    }
    for (id, on) in [(15, true), (17, false)] {
        let (prop, value) = (PropId::AccessibilityDisabled, PropValue::Bool(on));
        ops.push(Op::SetProp { id, prop, value });
    }
    for (id, children) in [
        (9, vec![10]),
        (11, vec![12]),
        (13, vec![14]),
        (15, vec![16, 17]),
    ] {
        ops.push(Op::SetChildren { id, children });
    }
    ops.push(Op::SetChildren {
        id: 1,
        children: (2..=9).chain([11, 13, 15, 18]).collect(),
    });
    ops.push(Op::AttachRoot { id: 1 });
    k.apply(0, 1, &ops).unwrap();
    let menu = k.node(9).unwrap().key;
    for button in [2, 3, 4, 8, 17] {
        assert_eq!(k.role_menu_button(button, "ArrowDown"), Some((menu, false)));
        assert_eq!(k.role_menu_button(button, "ArrowUp"), Some((menu, true)));
    }
    for key in ["Enter", " ", "ArrowLeft", "ArrowRight", "Home", "End"] {
        assert_eq!(k.role_menu_button(2, key), None, "{key}");
    }
    for button in [5, 6] {
        assert_eq!(k.role_menu_button(button, "ArrowDown"), None, "it hides");
    }
    assert_eq!(k.role_menu_button(7, "ArrowDown"), None, "no menu");
    for button in [10, 14] {
        assert_eq!(k.role_menu_button(button, "ArrowDown"), None, "in a group");
    }
    assert_eq!(
        k.role_menu_button(16, "ArrowDown"),
        None,
        "aria-disabled above"
    );
    assert_eq!(k.role_menu_button(18, "ArrowDown"), None, "a link");
    assert!(k.role_menu_disabled(16) && !k.role_menu_disabled(17));
    assert!(
        !k.role_menu_disabled(10) && !k.role_menu_disabled(99),
        "none set"
    );
    let mut batch = 1;
    let mut set = |k: &mut Kernel, id, prop, on| {
        batch += 1;
        let value = PropValue::Bool(on);
        k.apply(0, batch, &[Op::SetProp { id, prop, value }])
            .unwrap();
    };
    for prop in [PropId::AccessibilityDisabled, PropId::Disabled] {
        set(&mut k, 2, prop, true);
        assert_eq!(k.role_menu_button(2, "ArrowDown"), None, "{prop:?} button");
        set(&mut k, 2, prop, false);
    }
    // `disabled` is the surface's to read on a row; `aria-disabled` is this.
    set(&mut k, 10, PropId::Disabled, true);
    assert!(!k.role_menu_disabled(10));
    set(&mut k, 9, PropId::AccessibilityDisabled, true);
    assert!(k.role_menu_disabled(10), "from the menu");
}
