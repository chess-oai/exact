//! CSS `visibility` in transitions and `@keyframes` (CSS Transitions 1 §7;
//! Web Animations 1).
use crate::keyframed;
use exact_motion::property::{VISIBILITY_COLLAPSE, VISIBILITY_HIDDEN, VISIBILITY_VISIBLE};
use exact_motion::{
    AnimationError, Change, Easing, Engine, Keyframes, Property, TimingFunction, Transition,
    TransitionProperty, Transitions, Value,
};

const NODE: u64 = 1;

fn vis(x: f64) -> Change {
    Change {
        node: NODE,
        property: Property::Visibility,
        value: Value::scalar(x),
        velocity: None,
    }
}

fn trans(duration: f64, delay: f64, easing: Easing) -> Transitions {
    Transitions(vec![Transition {
        property: TransitionProperty::Property(Property::Visibility),
        duration,
        delay,
        timing: TimingFunction::Easing(easing),
    }])
}

#[test]
fn visible_to_hidden_flips_at_end_and_hidden_to_visible_flips_at_start() {
    exact_motion::link_transitions();
    let mut e = Engine::new();
    e.set_transitions(NODE, trans(0.2, 0.0, Easing::Linear))
        .unwrap();
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    e.frame();
    assert_eq!(e.presented_visibility(NODE), None);

    // visible -> hidden stays visible until the end (t = 0.2).
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    assert!(!e.quiescent());
    assert!(!e.spatial(), "visibility motion is not spatial");
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    for t in [0.001, 0.1, 0.199] {
        e.advance(t).unwrap();
        assert_eq!(
            e.presented_visibility(NODE),
            Some(VISIBILITY_VISIBLE),
            "at {t}s"
        );
    }
    e.advance(0.2).unwrap();
    assert!(e.quiescent());
    assert_eq!(e.presented_visibility(NODE), None);
    assert_eq!(
        e.value(NODE, Property::Visibility),
        Some(Value::scalar(VISIBILITY_HIDDEN))
    );

    // hidden -> visible with a 100ms delay stays hidden during delay, then
    // flips to visible as soon as active progress > 0.
    e.set_transitions(NODE, trans(0.2, 0.1, Easing::Linear))
        .unwrap();
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    for t in [0.2, 0.25, 0.299, 0.3] {
        e.advance(t).unwrap();
        assert_eq!(
            e.presented_visibility(NODE),
            Some(VISIBILITY_HIDDEN),
            "during delay at {t}s"
        );
    }
    for t in [0.301, 0.4, 0.499] {
        e.advance(t).unwrap();
        assert_eq!(
            e.presented_visibility(NODE),
            Some(VISIBILITY_VISIBLE),
            "active at {t}s"
        );
    }
    e.advance(e.settle_time().unwrap()).unwrap();
    assert!(e.quiescent());
    assert_eq!(e.presented_visibility(NODE), None);
}

#[test]
fn hidden_and_collapse_snap_without_transitioning() {
    exact_motion::link_transitions();
    let mut e = Engine::new();
    e.set_transitions(NODE, trans(0.2, 0.0, Easing::Linear))
        .unwrap();
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    e.frame();

    // CSS Transitions 1 §7: neither endpoint is `visible`, so it is not interpolable.
    e.observe(vis(VISIBILITY_COLLAPSE)).unwrap();
    assert!(e.quiescent());
    assert_eq!(e.presented_visibility(NODE), None);
    assert_eq!(
        e.value(NODE, Property::Visibility),
        Some(Value::scalar(VISIBILITY_COLLAPSE))
    );

    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    assert!(e.quiescent());
    assert_eq!(
        e.value(NODE, Property::Visibility),
        Some(Value::scalar(VISIBILITY_HIDDEN))
    );
}

#[test]
fn mid_transition_reversals_settle_cleanly() {
    exact_motion::link_transitions();
    let mut e = Engine::new();
    e.set_transitions(NODE, trans(0.2, 0.0, Easing::Linear))
        .unwrap();
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    e.frame();

    // visible -> hidden, interrupted at 100ms back to visible: cancels immediately.
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    e.advance(0.1).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    assert!(e.quiescent());
    assert_eq!(e.presented_visibility(NODE), None);

    // hidden -> visible, interrupted at 100ms back to hidden: reverses with
    // shortened duration (100ms) and stays visible until t = 0.2, then hides.
    e.set_transitions(NODE, Transitions::NONE).unwrap();
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    e.set_transitions(NODE, trans(0.2, 0.0, Easing::Linear))
        .unwrap();
    e.advance(1.0).unwrap();
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    e.advance(1.1).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    assert!(!e.quiescent());
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    let settle = e.settle_time().unwrap();
    assert!((settle - 1.2).abs() < 1e-12, "settle={settle}");
    e.advance(1.19).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    e.advance(settle).unwrap();
    assert!(e.quiescent());
    assert_eq!(e.presented_visibility(NODE), None);
    assert_eq!(
        e.value(NODE, Property::Visibility),
        Some(Value::scalar(VISIBILITY_HIDDEN))
    );
}

#[test]
fn keyframes_parse_round_trip_interpolate_and_refuse_invalid() {
    exact_motion::link_animations();

    // Round-trip CSS spelling and case-insensitive parsing.
    let parsed = Keyframes::parse(
        "from { visibility: VISIBLE; } 50% { visibility: Collapse; } to { visibility: hidden; }",
    )
    .unwrap();
    assert_eq!(
        parsed.css(),
        "0%{visibility:visible;}50%{visibility:collapse;}100%{visibility:hidden;}"
    );
    assert!(Keyframes::parse("from { visibility: bogus; }").is_err());

    // Manual invalid value is refused by Keyframes::validate.
    let mut bad = parsed.clone();
    let mut frames = (*bad.0).to_vec();
    frames[0].values[0].1 = Value::scalar(3.0);
    bad.0 = frames.into();
    assert_eq!(bad.validate(), Err(AnimationError::InvalidVisibility));

    // visible -> hidden keyframes: 0..0.99 -> visible, 1.0 -> hidden.
    let hide = keyframed("h 1s linear forwards @keyframes h { from { visibility: visible } to { visibility: hidden } }").unwrap();
    let mut e = Engine::new();
    e.set_animations(NODE, &hide).unwrap();
    for t in [0.0, 0.01, 0.5, 0.99] {
        e.advance(t).unwrap();
        assert_eq!(
            e.presented_visibility(NODE),
            Some(VISIBILITY_VISIBLE),
            "at {t}"
        );
    }
    e.advance(1.0).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_HIDDEN));

    // hidden -> visible keyframes: 0 -> hidden, 0.01..1.0 -> visible.
    let show = keyframed("s 1s linear forwards @keyframes s { from { visibility: hidden } to { visibility: visible } }").unwrap();
    let mut e = Engine::new();
    e.set_animations(NODE, &show).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_HIDDEN));
    for t in [0.01, 0.5, 1.0] {
        e.advance(t).unwrap();
        assert_eq!(
            e.presented_visibility(NODE),
            Some(VISIBILITY_VISIBLE),
            "at {t}"
        );
    }

    // hidden -> collapse keyframes: discrete 50% step (Web Animations 1).
    let hc = keyframed("hc 1s linear forwards @keyframes hc { from { visibility: hidden } to { visibility: collapse } }").unwrap();
    let mut e = Engine::new();
    e.set_animations(NODE, &hc).unwrap();
    e.advance(0.49).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_HIDDEN));
    e.advance(0.5).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_COLLAPSE));

    // Cubic-bezier overshoot: p <= 0 -> from, p >= 1 -> to, 0 < p < 1 -> visible.
    let over = keyframed("o 1s cubic-bezier(0.5, -1, 0.5, 2) forwards @keyframes o { from { visibility: hidden } to { visibility: visible } }").unwrap();
    let mut e = Engine::new();
    e.set_animations(NODE, &over).unwrap();
    e.advance(0.1).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_HIDDEN));
    e.advance(0.5).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));

    // picture_hold reveals committed target (None override) without stopping transition.
    exact_motion::link_transitions();
    let mut e = Engine::new();
    e.set_transitions(NODE, trans(0.2, 0.0, Easing::Linear))
        .unwrap();
    e.observe(vis(VISIBILITY_VISIBLE)).unwrap();
    e.observe(vis(VISIBILITY_HIDDEN)).unwrap();
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
    assert!(e.set_picture_hold(true));
    assert_eq!(e.presented_visibility(NODE), None);
    assert!(e.set_picture_hold(false));
    assert_eq!(e.presented_visibility(NODE), Some(VISIBILITY_VISIBLE));
}
