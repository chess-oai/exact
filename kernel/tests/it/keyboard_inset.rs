//! Document virtual-keyboard insets (W3C VirtualKeyboard API §4.3; LLP 1123 Q2,
//! LLP 1008 §9): `env(keyboard-inset-top|right|bottom|left|width|height)` are
//! always defined as `0px` when dismissed, resolve to the keyboard's viewport
//! intersection when shown, travel the wire, and follow `SessionUpdate::keyboard`.

use exact_kernel::style::env::{self, ENV_NAMES};
use exact_kernel::{
    Dimension, Env, EnvRefusal, Kernel, Keyboard, KeyboardInsetVar, KeyboardPolicy, KeyboardReport,
    NodeType, Offer, Op, Rect, SessionUpdate, StyleId, StyleProps, StyleValue,
};

fn build_tree(rows: &[(StyleId, &str)]) -> Kernel {
    let mut kernel = Kernel::with_monospace();
    let mut bar = StyleProps::default();
    for &(id, text) in rows {
        bar.set_dynamic(id, &StyleValue::Text(text.into())).unwrap();
    }
    let mut child = StyleProps::default();
    child
        .set_dynamic(StyleId::Height, &StyleValue::Number(10.0))
        .unwrap();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: Box::new(bar),
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: Box::new(child),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
}

#[test]
fn each_keyboard_inset_variable_parses_serializes_and_keeps_fallbacks() {
    for var in KeyboardInsetVar::ALL {
        let name = format!("keyboard-inset-{}", var.name());
        assert_eq!(KeyboardInsetVar::from_name(&name), Some(var));
        let Ok(Some(Dimension::Compare(c))) = env::parse(&format!(" env( {name} ) ")) else {
            panic!("{name}: expected calculation");
        };
        let mut text = String::new();
        c.css(&mut text);
        assert_eq!(text, format!("env({name})"));
        let mut style = StyleProps::default();
        let with = format!("calc(env({name}, 12px) + 3px)");
        style
            .set_dynamic(
                StyleId::PaddingBottom,
                &StyleValue::Text(with.clone().into()),
            )
            .unwrap();
        let Dimension::Compare(c) = style.padding_bottom.clone() else {
            panic!("{with}: expected calculation");
        };
        let mut out = String::new();
        c.css(&mut out);
        assert_eq!(out, with);
    }
    for text in [
        "env(keyboard-inset-start)",
        "env(keyboard-inset-height 0)",
        "env(keyboard-inset)",
        "env(-exact-keyboard-inset-height)",
    ] {
        assert_eq!(env::parse(text), Err(EnvRefusal::UnknownVariable), "{text}");
    }
    assert!(ENV_NAMES
        .iter()
        .any(|(n, kind)| *n == KeyboardInsetVar::PREFIX && kind.starts_with("css ")));
}

#[test]
fn keyboard_insets_default_to_zero_and_compute_docked_and_floating_rects() {
    let mut kernel = build_tree(&[
        (StyleId::PaddingTop, "env(keyboard-inset-top)"),
        (StyleId::PaddingRight, "env(keyboard-inset-right)"),
        (StyleId::PaddingBottom, "env(keyboard-inset-bottom)"),
        (StyleId::PaddingLeft, "env(keyboard-inset-left)"),
        (StyleId::Width, "env(keyboard-inset-width)"),
        (StyleId::Height, "env(keyboard-inset-height, 16px)"),
    ]);
    // Dismissed: all 6 variables are defined as 0px (the fallback is unused natively)
    kernel
        .compute_layout(1, Offer::definite(800.0, 900.0))
        .unwrap();
    let frame = kernel.node(1).unwrap().frame;
    assert_eq!((frame.width, frame.height), (0.0, 0.0));
    let child = kernel.node(2).unwrap().frame;
    assert_eq!((child.x, child.y), (0.0, 0.0));

    // Floating keyboard `(100, 500, 320, 260)` in an `800×900` viewport:
    // top=500, left=100, right=800-420=380, bottom=900-760=140, width=320, height=260
    assert!(kernel
        .set_keyboard_inset(Rect::new(100.0, 500.0, 320.0, 260.0))
        .unwrap());
    assert!(
        !kernel
            .set_keyboard_inset(Rect::new(100.0, 500.0, 320.0, 260.0))
            .unwrap(),
        "unchanged"
    );
    kernel
        .compute_layout(1, Offer::definite(800.0, 900.0))
        .unwrap();
    let pad = kernel
        .node(1)
        .unwrap()
        .style
        .padding_left
        .resolve(&kernel.env());
    assert_eq!(pad, Dimension::Points(100.0));
    assert_eq!(
        kernel
            .node(1)
            .unwrap()
            .style
            .padding_right
            .resolve(&kernel.env()),
        Dimension::Points(380.0)
    );
    assert_eq!(
        kernel
            .node(1)
            .unwrap()
            .style
            .padding_top
            .resolve(&kernel.env()),
        Dimension::Points(500.0)
    );
    assert_eq!(
        kernel
            .node(1)
            .unwrap()
            .style
            .padding_bottom
            .resolve(&kernel.env()),
        Dimension::Points(140.0)
    );
    assert_eq!(
        kernel.node(1).unwrap().style.width.resolve(&kernel.env()),
        Dimension::Points(320.0)
    );
    assert_eq!(
        kernel.node(1).unwrap().style.height.resolve(&kernel.env()),
        Dimension::Points(260.0)
    );

    // Non-finite or negative-size rects are refused
    for bad in [
        Rect::new(f32::NAN, 0.0, 100.0, 100.0),
        Rect::new(0.0, 0.0, -1.0, 100.0),
        Rect::new(0.0, 0.0, 100.0, -5.0),
    ] {
        assert!(kernel.set_keyboard_inset(bad).is_err());
    }
}

#[test]
fn session_update_keyboard_drives_document_keyboard_insets_and_clips_to_viewport() {
    let mut kernel = build_tree(&[
        (StyleId::PaddingBottom, "env(keyboard-inset-height)"),
        (StyleId::PaddingTop, "env(keyboard-inset-top)"),
    ]);
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    assert_eq!(kernel.node(2).unwrap().frame.y, 0.0);

    // Overlays-content: full 390×844 viewport with docked 336pt keyboard at y=508
    let shown = SessionUpdate {
        keyboard: KeyboardReport::Shown(Keyboard {
            frame: [0.0, 508.0, 390.0, 336.0],
            docked: true,
        }),
        keyboard_policy: Some(KeyboardPolicy::OverlaysContent),
        ..Default::default()
    };
    assert!(kernel.update_session(shown).unwrap());
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Top), 508.0);
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Height), 336.0);
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Width), 390.0);
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Left), 0.0);
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Right), 0.0);
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Bottom), 0.0);
    assert_eq!(kernel.node(2).unwrap().frame.y, 508.0);

    // Safe-area `set_env` does not wipe the live session keyboard rect
    kernel.set_env(Env::new(59.0, 0.0, 34.0, 0.0)).unwrap();
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Height), 336.0);

    // Under `resizes-content` the layout viewport ends at y=508, so intersection is empty -> 0px
    kernel
        .compute_layout(1, Offer::definite(390.0, 508.0))
        .unwrap();
    for var in KeyboardInsetVar::ALL {
        assert_eq!(kernel.env().keyboard_inset(var), 0.0, "{var:?}");
    }
    assert_eq!(kernel.node(2).unwrap().frame.y, 0.0);

    // Dismissing clears the rect
    let dismissed = SessionUpdate {
        keyboard: KeyboardReport::Dismissed,
        keyboard_policy: Some(KeyboardPolicy::OverlaysContent),
        ..Default::default()
    };
    kernel.update_session(dismissed).unwrap();
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    assert_eq!(kernel.env().keyboard_inset(KeyboardInsetVar::Height), 0.0);
}

#[test]
fn keyboard_inset_changes_dirty_only_keyboard_inset_readers() {
    // Tree with `env(safe-area-inset-top)` and no `env(keyboard-inset-*)` reader
    let mut unrelated = build_tree(&[(StyleId::PaddingTop, "env(safe-area-inset-top)")]);
    unrelated
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    let shown = SessionUpdate {
        keyboard: KeyboardReport::Shown(Keyboard {
            frame: [0.0, 508.0, 390.0, 336.0],
            docked: true,
        }),
        ..Default::default()
    };
    assert!(
        !unrelated.update_session(shown.clone()).unwrap(),
        "no reader of env(keyboard-inset-*) should owe layout"
    );

    // Tree reading `env(keyboard-inset-height)` through a custom property owes layout
    let mut kernel = Kernel::with_monospace();
    let mut root = StyleProps::default();
    root.set_dynamic(
        StyleId::SafeAreaProperties,
        &StyleValue::Text("--kb: env(keyboard-inset-height)".into()),
    )
    .unwrap();
    let mut child = StyleProps::default();
    child
        .set_dynamic(
            StyleId::PaddingBottom,
            &StyleValue::Text("var(--kb)".into()),
        )
        .unwrap();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: Box::new(root),
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: Box::new(child),
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    assert!(kernel.update_session(shown).unwrap());
    kernel
        .compute_layout(1, Offer::definite(390.0, 844.0))
        .unwrap();
    assert_eq!(
        kernel
            .node(2)
            .unwrap()
            .style
            .padding_bottom
            .resolve(&kernel.env_of(2)),
        Dimension::Points(336.0)
    );
}

#[test]
fn keyboard_inset_lengths_travel_the_wire() {
    use exact_kernel::wire;
    let texts = [
        (
            StyleId::PaddingTop,
            "env(keyboard-inset-top)",
            "env(keyboard-inset-top)",
        ),
        (
            StyleId::PaddingRight,
            "calc(env(keyboard-inset-right) + 4px)",
            "calc(4px + env(keyboard-inset-right))",
        ),
        (
            StyleId::PaddingBottom,
            "env(keyboard-inset-height, 0px)",
            "env(keyboard-inset-height, 0px)",
        ),
        (
            StyleId::Width,
            "min(env(keyboard-inset-width), 50%)",
            "min(env(keyboard-inset-width), 50%)",
        ),
    ];
    let mut style = StyleProps::default();
    for (id, text, _) in texts {
        style
            .set_dynamic(id, &StyleValue::Text(text.into()))
            .unwrap();
    }
    let ops = vec![
        Op::CreateView {
            id: 7,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 7,
            patch: Box::new(style),
        },
        Op::AttachRoot { id: 7 },
    ];
    let mut other = Kernel::with_monospace();
    other.apply_frame(&wire::encode(0, 2, &ops)).unwrap();
    let node = other.node(7).unwrap();
    let rows = [
        node.style.padding_top.clone(),
        node.style.padding_right.clone(),
        node.style.padding_bottom.clone(),
        node.style.width.clone(),
    ];
    let mut env = Env::default().with_keyboard_inset(Rect::new(50.0, 500.0, 300.0, 280.0));
    env.viewport_width = 500.0;
    env.viewport_height = 800.0;
    for ((_, text, css), (row, want)) in texts
        .iter()
        .zip(rows.iter().zip([500.0, 154.0, 280.0, 300.0]))
    {
        let Dimension::Compare(c) = row else {
            panic!("{text}: expected calculation, got {row:?}");
        };
        let mut out = String::new();
        c.css(&mut out);
        assert_eq!(out, *css);
        let resolved = match row.resolve(&env) {
            Dimension::Points(v) => v,
            Dimension::Compare(c) => c.value(&env, Some(1000.0)).unwrap(),
            other => panic!("{text}: {other:?}"),
        };
        assert_eq!(resolved, want, "{text}");
    }
}

/// Updating `SessionUpdate::keyboard` before `update_owner` under `overlays-content`
/// must not wipe owner observation readouts, so `var(--exact-keyboard-inset-bottom)`
/// readers inside an owner still owe a layout and update immediately.
#[test]
fn session_keyboard_inset_preserves_owner_observation_invalidation() {
    use exact_kernel::{BlockAxis, HostBlock, OwnerUpdate};

    let mut kernel = Kernel::with_monospace();
    let mut root_style = StyleProps::default();
    root_style
        .set_dynamic(StyleId::Width, &StyleValue::Text("100%".into()))
        .unwrap();
    root_style
        .set_dynamic(StyleId::Height, &StyleValue::Text("100%".into()))
        .unwrap();
    let mut route_style = StyleProps::default();
    route_style
        .set_dynamic(StyleId::Width, &StyleValue::Text("100%".into()))
        .unwrap();
    route_style
        .set_dynamic(StyleId::Height, &StyleValue::Text("100%".into()))
        .unwrap();
    route_style
        .set_dynamic(StyleId::Display, &StyleValue::Text("flex".into()))
        .unwrap();
    route_style
        .set_dynamic(StyleId::FlexDirection, &StyleValue::Text("column".into()))
        .unwrap();
    route_style
        .set_dynamic(
            StyleId::JustifyContent,
            &StyleValue::Text("flex-end".into()),
        )
        .unwrap();
    let mut probe_style = StyleProps::default();
    probe_style
        .set_dynamic(
            StyleId::PaddingBottom,
            &StyleValue::Text("var(--exact-keyboard-inset-bottom, 5px)".into()),
        )
        .unwrap();
    let mut inner_style = StyleProps::default();
    inner_style
        .set_dynamic(StyleId::Height, &StyleValue::Number(20.0))
        .unwrap();
    let ops = vec![
        Op::CreateView {
            id: 1,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 1,
            patch: Box::new(root_style),
        },
        Op::CreateView {
            id: 2,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 2,
            patch: Box::new(route_style),
        },
        Op::CreateView {
            id: 3,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 3,
            patch: Box::new(probe_style),
        },
        Op::CreateView {
            id: 4,
            node_type: NodeType::View,
        },
        Op::SetStyle {
            id: 4,
            patch: Box::new(inner_style),
        },
        Op::SetChildren {
            id: 3,
            children: vec![4],
        },
        Op::SetChildren {
            id: 2,
            children: vec![3],
        },
        Op::SetChildren {
            id: 1,
            children: vec![2],
        },
        Op::AttachRoot { id: 1 },
    ];
    kernel.apply(0, 1, &ops).unwrap();
    kernel
        .set_host_block(
            2,
            Some(HostBlock {
                tactic: Default::default(),
                width: BlockAxis::Is(400.0),
                height: BlockAxis::Is(800.0),
            }),
        )
        .unwrap();
    kernel
        .update_session(SessionUpdate {
            keyboard: KeyboardReport::Dismissed,
            keyboard_policy: Some(KeyboardPolicy::OverlaysContent),
            ..Default::default()
        })
        .unwrap();
    kernel
        .update_owner(
            2,
            OwnerUpdate {
                band: Some([0.0; 4]),
                keyboard: KeyboardReport::Dismissed,
                ..Default::default()
            },
        )
        .unwrap();
    kernel
        .compute_layout(1, Offer::definite(400.0, 800.0))
        .unwrap();
    assert!((kernel.node(3).unwrap().frame.height - 20.0).abs() < 0.5);

    let shown = KeyboardReport::Shown(Keyboard {
        frame: [0.0, 540.0, 400.0, 260.0],
        docked: true,
    });
    let session_owed = kernel
        .update_session(SessionUpdate {
            keyboard: shown,
            keyboard_policy: Some(KeyboardPolicy::OverlaysContent),
            ..Default::default()
        })
        .unwrap();
    assert!(!session_owed);
    let owner_owed = kernel
        .update_owner(
            2,
            OwnerUpdate {
                band: Some([0.0; 4]),
                keyboard: shown,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        owner_owed,
        "owner keyboard update must still owe layout after session keyboard_inset update"
    );
    kernel
        .compute_layout(1, Offer::definite(400.0, 800.0))
        .unwrap();
    assert!((kernel.node(3).unwrap().frame.height - 280.0).abs() < 0.5);
}
