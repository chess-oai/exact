//! CSS Transforms 1 §10 / Transforms 2 §8 interpolation, transitions, and
//! `@keyframes` for 2D `transform` function lists (LLP 1055.000 D5).

use exact_motion::{
    animation::{Keyframe, ListValue},
    AnimationError, Easing, Engine, Keyframes, Property, TimingFunction, TransformFn,
    TransformValue, Transition, TransitionProperty, Transitions, MAX_TRANSFORM_FUNCTIONS,
};

const NODE: u64 = 7;

fn parse(css: &str) -> TransformValue {
    TransformValue::parse(css).unwrap_or_else(|| panic!("expected valid transform: {css}"))
}

fn assert_matrix(actual: [f64; 6], expected: [f64; 6], tol: f64, label: &str) {
    for (i, (a, e)) in actual.iter().zip(expected.iter()).enumerate() {
        assert!(
            (a - e).abs() <= tol,
            "{label}: element {i}: actual={a} expected={e} (actual={actual:?}, expected={expected:?})"
        );
    }
}

#[test]
fn matched_primitives_interpolate_arguments_linearly() {
    // Matched skewX interpolates angle linearly (tan(20deg) = 0.363970, NOT matrix average 0.376839).
    let a = parse("skewX(10deg)");
    let b = parse("skewX(30deg)");
    assert!(a.interpolable(&b));
    let mid = a.lerp(&b, 0.5);
    assert_eq!(mid, TransformValue(vec![TransformFn::SkewX(20.0)]));
    assert_matrix(
        mid.matrix_f64(),
        [1.0, 0.0, 0.36397023, 1.0, 0.0, 0.0],
        1e-6,
        "skewX mid",
    );

    // skew(ax) and skew(ax, ay) share primitive `skew` and interpolate angles linearly.
    let s1 = parse("skew(10deg)");
    let s2 = parse("skew(30deg, 20deg)");
    assert_eq!(
        s1.lerp(&s2, 0.5),
        TransformValue(vec![TransformFn::Skew(20.0, 10.0)])
    );
    assert_matrix(
        s1.lerp(&s2, 0.5).matrix_f64(),
        [1.0, 0.17632698, 0.36397023, 1.0, 0.0, 0.0],
        1e-6,
        "skew 1 vs 2 args",
    );

    // translateX / translateY share primitive `translate`; scaleX / scaleY share `scale`.
    assert_eq!(
        parse("translateX(10px)").lerp(&parse("translateY(20px)"), 0.5),
        TransformValue(vec![TransformFn::Translate(5.0, 10.0)])
    );
    assert_eq!(
        parse("scaleX(2)").lerp(&parse("scaleY(3)"), 0.5),
        TransformValue(vec![TransformFn::Scale(1.5, 2.0)])
    );

    // Matched rotate does not wrap mod 360.
    let r = parse("rotate(0deg)").lerp(&parse("rotate(450deg)"), 0.5);
    assert_eq!(r, TransformValue(vec![TransformFn::Rotate(225.0)]));
    assert_matrix(
        r.matrix_f64(),
        [-0.70710678, -0.70710678, 0.70710678, -0.70710678, 0.0, 0.0],
        1e-6,
        "rotate 0..450",
    );

    // Matched scale(0) -> scale(2) interpolates smoothly without invoking decomposition.
    let z = parse("scale(0)");
    let two = parse("scale(2)");
    assert!(z.interpolable(&two));
    assert_eq!(
        z.lerp(&two, 0.5),
        TransformValue(vec![TransformFn::Scale(1.0, 1.0)])
    );
}

#[test]
fn none_and_prefix_padding_match_chromium() {
    // Exact #3322 awning example: `none` -> `skewX(-3deg) scaleY(1.06)`.
    let none = parse("none");
    let awning = parse("skewX(-3deg) scaleY(1.06)");
    assert!(none.interpolable(&awning));
    for (p, exp) in [
        (0.0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
        (0.25, [1.0, 0.0, -0.0132871, 1.015, 0.0, 0.0]),
        (0.5, [1.0, 0.0, -0.0269715, 1.03, 0.0, 0.0]),
        (0.75, [1.0, 0.0, -0.0410582, 1.045, 0.0, 0.0]),
        (1.0, [1.0, 0.0, -0.0555522, 1.06, 0.0, 0.0]),
    ] {
        assert_matrix(
            none.lerp(&awning, p).matrix_f64(),
            exp,
            1e-5,
            &format!("awning p={p}"),
        );
    }

    // `none` -> `scale(0)` pads with `scale(1, 1)` and interpolates smoothly.
    let z = parse("scale(0)");
    assert!(none.interpolable(&z));
    assert_matrix(
        none.lerp(&z, 0.5).matrix_f64(),
        [0.5, 0.0, 0.0, 0.5, 0.0, 0.0],
        1e-9,
        "none->scale(0)",
    );

    // Shorter prefix pads with identity of trailing primitives.
    let a = parse("skewX(10deg) translateX(20px)");
    let b = parse("skewX(30deg)");
    assert_eq!(
        a.lerp(&b, 0.5),
        TransformValue(vec![
            TransformFn::SkewX(20.0),
            TransformFn::Translate(10.0, 0.0)
        ])
    );

    // Partial prefix + mismatched suffix: matched prefix stays linear, suffix decomposes.
    let p1 = parse("skewX(10deg) rotate(30deg)");
    let p2 = parse("skewX(30deg) scale(2)");
    assert_matrix(
        p1.lerp(&p2, 0.5).matrix_f64(),
        [1.59019, 0.388229, 0.139124, 1.44889, 0.0, 0.0],
        1e-5,
        "partial prefix + suffix",
    );
}

#[test]
fn mismatched_and_matrix_decomposition_matches_chromium_oracle() {
    // Every expected matrix below was sampled directly from Chromium `getComputedStyle(el).transform` at t=500ms.
    let cases: &[(&str, &str, &str, [f64; 6])] = &[
        (
            "skewX vs skew(30deg, 0deg) mismatch",
            "skewX(10deg)",
            "skew(30deg, 0deg)",
            [1.0, 0.0, 0.376839, 1.0, 0.0, 0.0],
        ),
        (
            "skewX vs skewY",
            "skewX(10deg)",
            "skewY(20deg)",
            [1.01641, 0.17922, 0.0896102, 1.00061, 0.0, 0.0],
        ),
        (
            "rotate(30deg) vs skewX(15deg)",
            "rotate(30deg)",
            "skewX(15deg)",
            [0.965926, 0.258819, -0.12941, 1.0006, 0.0, 0.0],
        ),
        (
            "rotate(30deg) scale(2) vs skewX(15deg)",
            "rotate(30deg) scale(2)",
            "skewX(15deg)",
            [1.44889, 0.388229, -0.194114, 1.5009, 0.0, 0.0],
        ),
        (
            "none vs matrix(1,1,0,1,10,20)",
            "none",
            "matrix(1, 1, 0, 1, 10, 20)",
            [1.11522, 0.46194, 0.0676495, 0.951901, 5.0, 10.0],
        ),
        (
            "reflection matrix(-1,0,0,1) vs rotate(45deg)",
            "matrix(-1, 0, 0, 1, 0, 0)",
            "rotate(45deg)",
            [0.0, 0.0, -0.382683, 0.92388, 0.0, 0.0],
        ),
        (
            "reflection scale(-2,1) vs rotate(90deg)",
            "scale(-2, 1)",
            "rotate(90deg)",
            [-0.353553, -0.353553, -0.707107, 0.707107, 0.0, 0.0],
        ),
        (
            "double negation matrix(-1,0,0,-1) vs skewX(20deg)",
            "matrix(-1, 0, 0, -1, 0, 0)",
            "skewX(20deg)",
            [0.0, 1.0, -1.0, 0.181985, 0.0, 0.0],
        ),
        (
            "a < d negative determinant check",
            "matrix(0.5, 1, 1, 1, 0, 0)",
            "rotate(30deg)",
            [-0.0429633, 0.0404618, -0.294057, 1.27093, 0.0, 0.0],
        ),
        (
            "opposite reflections",
            "matrix(-1, 0, 0, 1, 0, 0)",
            "matrix(1, 0, 0, -1, 0, 0)",
            [0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        ),
        (
            "general matrix pair",
            "matrix(1, 1, 0, 1, 10, 20)",
            "matrix(2, -1, 1, 3, 30, 40)",
            [1.80157, 0.292355, 0.504367, 2.02575, 20.0, 30.0],
        ),
    ];
    for &(label, a, b, expected) in cases {
        let (va, vb) = (parse(a), parse(b));
        assert!(va.interpolable(&vb), "{label}");
        assert_matrix(va.lerp(&vb, 0.5).matrix_f64(), expected, 1e-5, label);
    }
}

#[test]
fn singular_mismatched_suffix_falls_back_to_discrete() {
    for (a, b) in [
        ("scale(0)", "rotate(45deg)"),
        ("none", "matrix(0, 0, 0, 0, 0, 0)"),
        ("skewX(10deg) scale(0)", "skewX(30deg) rotate(45deg)"),
    ] {
        let (va, vb) = (parse(a), parse(b));
        assert!(!va.interpolable(&vb), "{a} vs {b} must be discrete");
    }

    // In `@keyframes`, discrete switches at 50%.
    let mut e = Engine::new();
    let anims = super::keyframed(
        "flip 1s linear both @keyframes flip{from{transform:scale(0)}to{transform:rotate(45deg)}}",
    )
    .unwrap();
    e.set_animations(NODE, &anims).unwrap();
    e.frame();
    e.advance(0.49).unwrap();
    assert_eq!(e.presented_transform(NODE), Some(parse("scale(0)")));
    e.advance(0.50).unwrap();
    assert_eq!(e.presented_transform(NODE), Some(parse("rotate(45deg)")));

    // In `transition`, non-interpolable jumps immediately without starting a run.
    let mut t = Engine::new();
    t.set_transitions(
        NODE,
        Transitions(vec![Transition::new(
            TransitionProperty::Property(Property::Transform),
            1.0,
            TimingFunction::Easing(Easing::Linear),
        )]),
    )
    .unwrap();
    t.observe_transform(NODE, Some(parse("scale(0)")), true);
    t.observe_transform(NODE, Some(parse("rotate(45deg)")), false);
    assert!(!t.is_active(NODE, Property::Transform));
    assert_eq!(t.presented_transform(NODE), None);
}

#[test]
fn transition_interruption_and_reversal_shorten_duration() {
    let mut e = Engine::new();
    e.set_transitions(
        NODE,
        Transitions(vec![Transition::new(
            TransitionProperty::Property(Property::Transform),
            1.0,
            TimingFunction::Easing(Easing::Linear),
        )]),
    )
    .unwrap();
    let start = parse("none");
    let end = parse("skewX(-3deg) scaleY(1.06)");
    e.observe_transform(NODE, Some(start.clone()), true);
    e.observe_transform(NODE, Some(end), false);
    assert!(e.is_active(NODE, Property::Transform));
    assert!(e.frame().iter().any(|p| p.property == Property::Transform));

    e.advance(0.5).unwrap();
    let mid = e.presented_transform(NODE).expect("mid transition");
    assert_eq!(
        mid,
        TransformValue(vec![
            TransformFn::SkewX(-1.5),
            TransformFn::Scale(1.0, 1.03)
        ])
    );

    // Reversing to `none` at t=0.5 shortens duration to 0.5s (settles at t=1.0).
    e.observe_transform(NODE, Some(start), false);
    assert_eq!(e.settle_time(), Some(1.0));
    e.advance(0.75).unwrap();
    let rev = e.presented_transform(NODE).expect("reversing");
    assert_eq!(rev.0.len(), 2);
    assert_eq!(rev.0[0], TransformFn::SkewX(-0.75));
    match rev.0[1] {
        TransformFn::Scale(sx, sy) => {
            assert!((sx - 1.0).abs() < 1e-12);
            assert!((sy - 1.015).abs() < 1e-12);
        }
        other => panic!("expected Scale, got {other:?}"),
    }
    e.advance(1.0).unwrap();
    assert!(!e.is_active(NODE, Property::Transform));
    assert_eq!(e.presented_transform(NODE), None);
}

#[test]
fn keyframes_awning_and_implicit_endpoints_and_transition_precedence() {
    let mut e = Engine::new();
    let anims = super::keyframed(
        "sway 1s linear both @keyframes sway{0%{transform:none}50%{transform:skewX(-3deg) scaleY(1.06)}100%{transform:none}}",
    )
    .unwrap();
    e.set_animations(NODE, &anims).unwrap();
    assert!(e.frame().iter().any(|p| p.property == Property::Transform));

    e.advance(0.25).unwrap();
    assert_eq!(
        e.presented_transform(NODE),
        Some(TransformValue(vec![
            TransformFn::SkewX(-1.5),
            TransformFn::Scale(1.0, 1.03),
        ]))
    );
    e.advance(0.5).unwrap();
    assert_eq!(
        e.presented_transform(NODE),
        Some(parse("skewX(-3deg) scaleY(1.06)"))
    );
    e.advance(0.75).unwrap();
    assert_eq!(
        e.presented_transform(NODE),
        Some(TransformValue(vec![
            TransformFn::SkewX(-1.5),
            TransformFn::Scale(1.0, 1.03),
        ]))
    );
    e.advance(1.0).unwrap();
    assert_eq!(e.presented_transform(NODE), Some(parse("none")));

    // Implicit 0% and 100% read the node's committed transform row.
    let mut e2 = Engine::new();
    e2.observe_transform(NODE, Some(parse("skewX(10deg)")), true);
    let partial =
        super::keyframed("dip 1s linear @keyframes dip{50%{transform:skewX(30deg)}}").unwrap();
    e2.set_animations(NODE, &partial).unwrap();
    e2.advance(0.25).unwrap();
    assert_eq!(e2.presented_transform(NODE), Some(parse("skewX(20deg)")));

    // Step animation sleeps to its next boundary rather than spinning every frame.
    let mut e3 = Engine::new();
    let stepped = super::keyframed(
        "tick 1s steps(4, end) @keyframes tick{from{transform:skewX(0deg)}to{transform:skewX(20deg)}}",
    )
    .unwrap();
    e3.set_animations(NODE, &stepped).unwrap();
    e3.frame();
    assert_eq!(e3.next_change(), Some(0.25));
}

#[test]
fn parser_and_validation_enforce_2d_box_grammar_and_function_cap() {
    for bad in [
        "",
        "translateZ(10px)",
        "rotateX(30deg)",
        "perspective(400px)",
        "matrix3d(1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1)",
        "translate(50%, 0px)",
        "translateX(10%)",
        "translate(10)",
        "rotate(45)",
        "rotate(45deg 10 20)",
        "skewX(10deg), scaleY(1.2)",
        "skewX (10deg)",
    ] {
        assert_eq!(TransformValue::parse(bad), None, "must refuse `{bad}`");
    }

    let too_many = Keyframes(
        vec![Keyframe {
            offset: 0.0,
            easing: None,
            values: Vec::new(),
            dark: Vec::new(),
            lists: vec![ListValue::Transform(TransformValue(vec![
                TransformFn::SkewX(
                    1.0
                );
                MAX_TRANSFORM_FUNCTIONS
                    + 1
            ]))],
        }]
        .into(),
    );
    assert_eq!(
        too_many.validate(),
        Err(AnimationError::TooManyTransformFunctions)
    );
}
