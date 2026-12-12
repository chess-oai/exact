use super::*;
use crate::easing::LinearStop;

fn linear(duration: f64) -> Transition {
    Transition::new(
        TransitionProperty::All,
        duration,
        TimingFunction::Easing(Easing::Linear),
    )
}

fn eased(
    declaration: &Transition,
    ends: (f64, f64),
    now_ms: f64,
    previous: Option<&TransitionProgress>,
) -> Option<TransitionProgress> {
    TransitionProgress::retarget(declaration, ends, now_ms, previous, |_, _, _| {
        unreachable!("an easing has no spring")
    })
}

#[test]
fn an_interrupted_blend_reverses_with_css_shortening() {
    let declaration = linear(0.2);
    let pressing = eased(&declaration, (0., 1.), 0., None).unwrap();
    assert_eq!(pressing.value(100.), 0.5);
    // Back halfway through: from where it is, over half the duration.
    let releasing = eased(&declaration, (1., 0.), 100., Some(&pressing)).unwrap();
    assert_eq!(releasing.value(100.), 0.5);
    assert!((releasing.end_ms() - 200.).abs() < 1e-9);
    assert!((releasing.value(150.) - 0.25).abs() < 1e-12);
    // Reversing the reversal keeps its shortening: 0.5 · 0.5 + 0.5.
    let again = eased(&declaration, (0., 1.), 150., Some(&releasing)).unwrap();
    assert!((again.end_ms() - 300.).abs() < 1e-9);
    assert!((again.value(300.) - 1.).abs() < 1e-12);
}

#[test]
fn fractional_step_deadlines_are_compared_without_rounding_to_ticks() {
    let down = linear(0.06);
    let up = Transition::new(
        TransitionProperty::All,
        0.28,
        TimingFunction::Easing(Easing::Steps {
            count: 4,
            position: crate::easing::StepPosition::JumpEnd,
        }),
    );
    for origin in [0., 1_000., 16_000., 86_400_000.] {
        let press = eased(&down, (0., 1.), origin, None).unwrap();
        let release = eased(&up, (1., 0.), origin + 40., Some(&press)).unwrap();
        let deadline = origin + 180.;
        assert!((release.value(deadline - 0.001) - 1. / 3.).abs() < 1e-12);
        assert!(
            (release.value(deadline) - 1. / 6.).abs() < 1e-12,
            "origin={origin}"
        );
        let again = eased(&down, (0., 1.), deadline, Some(&release)).unwrap();
        assert!((again.end_ms() - deadline - 50.).abs() < 1e-9);
    }

    let down = Transitions::parse("translate 100ms steps(3, jump-end)").unwrap();
    let up = linear(0.28);
    let press = eased(&down.0[0], (0., 1.), 0., None).unwrap();
    assert_eq!(press.value(33.333), 0.);
    assert!(eased(&up, (1., 0.), 33.333, Some(&press)).is_none());
    assert_eq!(press.value(33.334), 1. / 3.);
    let release = eased(&up, (1., 0.), 33.334, Some(&press)).unwrap();
    assert_eq!(release.value(33.334), 1. / 3.);
    assert!((release.end_ms() - 33.334 - 280. / 3.).abs() < 1e-9);
}

#[test]
fn base_only_step_reversal_uses_the_painted_step() {
    let declaration = Transition::new(
        TransitionProperty::All,
        0.28,
        TimingFunction::Easing(Easing::Steps {
            count: 2,
            position: crate::easing::StepPosition::JumpEnd,
        }),
    );
    let press = eased(&declaration, (0., 1.), 1000., None).unwrap();
    assert_eq!(press.value(1140.), 0.5);
    let release = eased(&declaration, (1., 0.), 1140., Some(&press)).unwrap();
    assert_eq!(release.value(1140.), 0.5);
    assert!((release.end_ms() - 1280.).abs() < 1e-9);
}

#[test]
fn a_blend_after_a_finished_one_takes_its_whole_duration() {
    // An easing whose output ends short of 1 would shorten a reversal.
    let declaration = Transition::new(
        TransitionProperty::All,
        0.2,
        TimingFunction::Easing(Easing::PiecewiseLinear(vec![
            LinearStop {
                input: 0.,
                output: 0.,
            },
            LinearStop {
                input: 1.,
                output: 0.5,
            },
        ])),
    );
    let pressing = eased(&declaration, (0., 1.), 0., None).unwrap();
    let releasing = eased(&declaration, (1., 0.), 500., Some(&pressing)).unwrap();
    assert_eq!(releasing.value(500.), 1.);
    assert!((releasing.end_ms() - 700.).abs() < 1e-9);
}

#[test]
fn a_blend_with_nothing_to_play_is_none() {
    let declaration = linear(0.2);
    assert!(eased(&declaration, (1., 1.), 0., None).is_none());
    let pressing = eased(&declaration, (0., 1.), 0., None).unwrap();
    assert!(eased(&declaration, (0., 1.), 300., Some(&pressing)).is_none());
    assert!(eased(&Transition::INITIAL, (0., 1.), 0., None).is_none());
    let spring = Transition::new(
        TransitionProperty::All,
        0.,
        TimingFunction::Spring(SpringConfig {
            stiffness: 100.,
            damping: 10.,
            mass: 1.,
        }),
    );
    let settled = TransitionProgress::retarget(&spring, (0., 1.), 0., None, |_, _, _| 0.);
    assert!(
        settled.is_none(),
        "a spring that settles at once ends by now"
    );
}

#[test]
fn an_interrupted_spring_keeps_its_velocity() {
    let spring = Transition::new(
        TransitionProperty::All,
        0.,
        TimingFunction::Spring(SpringConfig {
            stiffness: 100.,
            damping: 10.,
            mass: 1.,
        }),
    );
    let settle = |config: &SpringConfig, distance, speed| config.settle_time(distance, speed);
    let pressing =
        TransitionProgress::retarget(&spring, (0., 1.), 0., None, |config, distance, speed| {
            assert_eq!((distance, speed), (-1., 0.));
            settle(config, distance, speed)
        })
        .unwrap();
    let at = pressing.value(50.);
    let mut launched = 0.;
    let releasing = TransitionProgress::retarget(
        &spring,
        (1., 0.),
        50.,
        Some(&pressing),
        |config, distance, speed| {
            assert_eq!(distance, at);
            launched = speed;
            settle(config, distance, speed)
        },
    )
    .unwrap();
    assert!(launched > 0., "it still moves toward the press");
    assert_eq!(releasing.value(50.), at);
    assert!(releasing.value(60.) > at);
    assert!(releasing.value(releasing.end_ms()).abs() < 1e-9);
}

#[test]
fn a_press_reversal_reads_spring_progress_and_keeps_its_anchor() {
    let config = SpringConfig {
        stiffness: 300.,
        damping: 30.,
        mass: 1.,
    };
    let spring = Transition::new(TransitionProperty::All, 0., TimingFunction::Spring(config));
    let release = linear(0.28);
    let in_ease = linear(0.06);
    let settle =
        |config: &SpringConfig, distance, speed| config.settle_time(distance * 5., speed * 5.);

    let pressing = TransitionProgress::retarget(&spring, (0., 1.), 0., None, settle).unwrap();
    let at_30 = pressing.value(30.);
    assert!((at_30 - 0.100055).abs() < 1e-4, "at_30={at_30}");
    let releasing = eased(&release, (1., 0.), 30., Some(&pressing)).unwrap();
    assert!((releasing.value(30.) - at_30).abs() < 1e-12);
    let rev_ms = releasing.end_ms() - 30.;
    assert!((rev_ms - 280. * at_30).abs() < 1e-9, "{rev_ms}");

    let spring_release =
        TransitionProgress::retarget(&spring, (1., 0.), 30., Some(&pressing), settle).unwrap();
    let at_60 = spring_release.value(60.);
    assert!((at_60 * 5. - 0.987).abs() < 0.01, "at_60={at_60}");
    let re_press = eased(&in_ease, (0., 1.), 60., Some(&spring_release)).unwrap();
    assert!((re_press.end_ms() - 60. - 60. * (1. - at_60)).abs() < 1e-9);

    // Re-entering the spring halfway through the shortened release, then
    // releasing again onto the easing, still shortens by the current progress.
    let mid = 30. + rev_ms / 2.;
    let re_pressing =
        TransitionProgress::retarget(&spring, (0., 1.), mid, Some(&releasing), settle).unwrap();
    let t2 = mid + 40.;
    let at_t2 = re_pressing.value(t2);
    assert!(at_t2 > 0. && at_t2 < 1., "at_t2={at_t2}");
    let releasing_again = eased(&release, (1., 0.), t2, Some(&re_pressing)).unwrap();
    let rev2_ms = releasing_again.end_ms() - t2;
    assert!(
        (rev2_ms - 280. * at_t2).abs() < 1e-9,
        "expected {}, got {rev2_ms}",
        280. * at_t2
    );

    // Easing press-in interrupted by a spring release (Android's Compose spring),
    // then re-pressed onto an easing, preserves the reversal anchor and shortens.
    let ease_in = eased(&in_ease, (0., 1.), 0., None).unwrap();
    let spring_out =
        TransitionProgress::retarget(&spring, (1., 0.), 30., Some(&ease_in), settle).unwrap();
    let at_out = spring_out.value(70.);
    assert!(at_out > 0. && at_out < 1., "at_out={at_out}");
    let ease_back = eased(&in_ease, (0., 1.), 70., Some(&spring_out)).unwrap();
    let back_ms = ease_back.end_ms() - 70.;
    assert!(
        (back_ms - 60. * (1. - at_out)).abs() < 1e-9,
        "expected {}, got {back_ms}",
        60. * (1. - at_out)
    );

    // A settled easing followed by a spring release also shortens a re-press.
    let settled_out =
        TransitionProgress::retarget(&spring, (1., 0.), 200., Some(&ease_in), settle).unwrap();
    let at_settled = settled_out.value(240.);
    assert!(
        at_settled > 0. && at_settled < 1.,
        "at_settled={at_settled}"
    );
    let settled_back = eased(&in_ease, (0., 1.), 240., Some(&settled_out)).unwrap();
    assert!(((settled_back.end_ms() - 240.) - 60. * (1. - at_settled)).abs() < 1e-9);

    // A delayed spring interrupted during its delay lands at once (zero progress).
    let delayed = Transition {
        property: TransitionProperty::All,
        duration: 0.,
        delay: 0.1,
        timing: TimingFunction::Spring(config),
    };
    let waiting = TransitionProgress::retarget(&delayed, (0., 1.), 0., None, settle).unwrap();
    assert!(eased(&release, (1., 0.), 50., Some(&waiting)).is_none());
}

#[test]
fn a_delayed_step_switches_from_the_before_flag_at_its_start() {
    let in_ease = linear(0.06);
    // Re-pressing during a delayed step release evaluates the easing with the
    // CSS before flag while `now < start` (30 ms, not 45 ms), and without it
    // once active at `now == start` (45 ms).
    for position in [
        crate::easing::StepPosition::JumpStart,
        crate::easing::StepPosition::JumpBoth,
    ] {
        let delayed_step = Transition {
            property: TransitionProperty::All,
            duration: 0.28,
            delay: 0.1,
            timing: TimingFunction::Easing(Easing::Steps { count: 2, position }),
        };
        let press = eased(&in_ease, (0., 1.), 0., None).unwrap();
        let rel = eased(&delayed_step, (1., 0.), 30., Some(&press)).unwrap();
        assert!((rel.start_ms() - 130.).abs() < 1e-9);
        let during_delay = eased(&in_ease, (0., 1.), 60., Some(&rel)).unwrap();
        let during_ms = during_delay.end_ms() - 60.;
        assert!(
            (during_ms - 30.).abs() < 1e-9,
            "{position:?} during delay: expected 30 ms, got {during_ms}"
        );
        let at_start = eased(&in_ease, (0., 1.), rel.start_ms(), Some(&rel)).unwrap();
        let step_at_zero = match position {
            crate::easing::StepPosition::JumpStart => 0.5,
            crate::easing::StepPosition::JumpBoth => 1. / 3.,
            _ => unreachable!(),
        };
        let want_active_ms = 60. * (step_at_zero * 0.5 + 0.5);
        let at_start_ms = at_start.end_ms() - rel.start_ms();
        assert!(
            (at_start_ms - want_active_ms).abs() < 1e-9,
            "{position:?} at start: expected {want_active_ms} ms, got {at_start_ms}"
        );
    }
}

#[test]
fn huge_finite_spring_endpoints_reverse_onto_easing_without_panicking() {
    let spring = Transition::new(
        TransitionProperty::All,
        0.,
        TimingFunction::Spring(SpringConfig {
            stiffness: 300.,
            damping: 30.,
            mass: 1.,
        }),
    );
    let linear_release = linear(0.28);
    let run = Running::start(
        &spring,
        Property::Translate,
        (Value::new(-1e308, 0.), Value::new(1e308, 0.)),
        Value::ZERO,
        0.,
        Value::new(-1e308, 0.),
        1.,
        None,
    );
    let (adjusted, factor) = run.reversal(run.sample(0.03).value, Value::new(-1e308, 0.), || {
        run.easing_progress(0.03)
    });
    assert_eq!(adjusted, Value::new(1e308, 0.));
    assert_eq!(factor, 1.0);

    // Press progress scales endpoints before subtracting and
    // guards nonfinite intermediate samples instead of overflowing or panicking.
    let huge =
        TransitionProgress::retarget(&spring, (-1e308, 1e308), 0., None, |_, _, _| 1.0).unwrap();
    let reversed = TransitionProgress::retarget(
        &linear_release,
        (1e308, -1e308),
        30.,
        Some(&huge),
        |_, _, _| unreachable!(),
    )
    .unwrap();
    assert!((reversed.end_ms() - 310.).abs() < 1e-9);

    assert!((scalar_progress(-1e308, 1e308, -0.8e308) - 0.1).abs() < 1e-12);
    assert!((scalar_progress(1e-320, 2e-320, 1.5e-320) - 0.5).abs() < 1e-12);
    assert_eq!(scalar_progress(-1e308, 1e308, f64::NAN), 1.0);
    assert_eq!(scalar_progress(-1e308, 1e308, f64::INFINITY), 1.0);
    assert_eq!(scalar_progress(f64::NAN, 1.0, 0.5), 1.0);
    assert_eq!(scalar_progress(f64::INFINITY, 1.0, 0.5), 1.0);
    assert_eq!(scalar_progress(f64::INFINITY, f64::NEG_INFINITY, 0.0), 1.0);
    assert_eq!(scalar_progress(0.5, 0.5, 0.7), 1.0);
    assert_eq!(scalar_progress(0.0, 0.0, 0.0), 1.0);
    assert_eq!(scalar_progress(1e-300, 2e-300, 1e308), 1.0);

    let bouncing =
        TransitionProgress::retarget(&spring, (-1e308, 1e308), 0., None, |_, _, _| 1.0).unwrap();
    let spring_back =
        TransitionProgress::retarget(&spring, (1e308, -1e308), 30., Some(&bouncing), |_, _, _| {
            1.0
        })
        .unwrap();
    let huge_after_base = TransitionProgress::retarget(
        &linear_release,
        (-1e308, 1e308),
        60.,
        Some(&spring_back),
        |_, _, _| unreachable!(),
    )
    .unwrap();
    assert!((huge_after_base.end_ms() - 340.).abs() < 1e-9);
}

#[test]
fn delayed_easing_samples_before_phase_and_compares_deadline_at_common_precision() {
    let in_ease = linear(0.06);
    let release = linear(0.28);

    // Before-delay easing sample: `linear(0.5 0%, 1 100%)` with 100 ms delay
    // shows 0.5 during the delay, and releasing at 30 ms returns over 140 ms.
    let linear_half = Easing::PiecewiseLinear(vec![
        LinearStop {
            input: 0.,
            output: 0.5,
        },
        LinearStop {
            input: 1.,
            output: 1.,
        },
    ]);
    for duration in [0.06, 0.] {
        let delayed_in = Transition {
            property: TransitionProperty::All,
            duration,
            delay: 0.1,
            timing: TimingFunction::Easing(linear_half.clone()),
        };
        let press = eased(&delayed_in, (0., 1.), 0., None).unwrap();
        assert!((press.value(0.) - 0.5).abs() < 1e-12);
        assert!((press.value(30.) - 0.5).abs() < 1e-12);
        let rel = eased(&release, (1., 0.), 30., Some(&press)).unwrap();
        assert!((rel.value(30.) - 0.5).abs() < 1e-12);
        let rel_ms = rel.end_ms() - 30.;
        assert!(
            (rel_ms - 140.).abs() < 1e-9,
            "duration={duration}: expected 140 ms, got {rel_ms}"
        );
        assert!((rel.value(100.) - 0.25).abs() < 1e-12);
        assert!(rel.value(170.).abs() < 1e-12);
    }
    // Negative starting stop (`linear(-0.5 0%, 1 100%) 100ms`) samples -0.5
    // during the delay and reverses over 280 * |-0.5| = 140 ms.
    let delayed_neg = Transition {
        property: TransitionProperty::All,
        duration: 0.06,
        delay: 0.1,
        timing: TimingFunction::Easing(Easing::PiecewiseLinear(vec![
            LinearStop {
                input: 0.,
                output: -0.5,
            },
            LinearStop {
                input: 1.,
                output: 1.,
            },
        ])),
    };
    let press_neg = eased(&delayed_neg, (0., 1.), 0., None).unwrap();
    assert!((press_neg.value(30.) - -0.5).abs() < 1e-12);
    let rel_neg = eased(&release, (1., 0.), 30., Some(&press_neg)).unwrap();
    assert!((rel_neg.value(30.) - -0.5).abs() < 1e-12);
    assert!(((rel_neg.end_ms() - 30.) - 140.).abs() < 1e-9);
    // The release easing also fills its delay, holding 0.25 before the final 30 ms.
    let delayed_base = Transition {
        property: TransitionProperty::All,
        duration: 0.06,
        delay: 0.1,
        timing: TimingFunction::Easing(linear_half),
    };
    let base_press = eased(&delayed_base, (0., 1.), 0., None).unwrap();
    assert!((base_press.value(30.) - 0.5).abs() < 1e-12);
    let base_rel = eased(&delayed_base, (1., 0.), 30., Some(&base_press)).unwrap();
    assert!((base_rel.value(30.) - 0.25).abs() < 1e-12);
    assert!(((base_rel.start_ms() - 30.) - 100.).abs() < 1e-9);
    assert!(((base_rel.end_ms() - 30.) - 130.).abs() < 1e-9);
    let base_lin_rel = eased(&release, (1., 0.), 30., Some(&base_press)).unwrap();
    assert!((base_lin_rel.value(30.) - 0.5).abs() < 1e-12);
    assert!(((base_lin_rel.end_ms() - 30.) - 140.).abs() < 1e-9);
    // `steps(2, jump-start) 100ms` during delay stays at 0 (before flag) and skips release.
    let delayed_step_in = Transition {
        property: TransitionProperty::All,
        duration: 0.06,
        delay: 0.1,
        timing: TimingFunction::Easing(Easing::Steps {
            count: 2,
            position: crate::easing::StepPosition::JumpStart,
        }),
    };
    let step_in = eased(&delayed_step_in, (0., 1.), 0., None).unwrap();
    assert_eq!(step_in.value(30.), 0.);
    assert!(eased(&release, (1., 0.), 30., Some(&step_in)).is_none());

    // A nonzero clock origin must preserve both step boundaries.
    for t0_ms in [0., 1_000., 16_000., 1_000_000., 86_400_000., 1_000.000_5] {
        let t_up = t0_ms + 30.;
        let t_start = t0_ms + 130.;
        let t_step_2 = t0_ms + 200.;
        let t_end = t0_ms + 270.;
        for (position, v1, ms1, v2, ms2) in [
            (crate::easing::StepPosition::JumpStart, 0.25, 45., 0., 60.),
            (
                crate::easing::StepPosition::JumpBoth,
                1. / 3.,
                40.,
                1. / 6.,
                50.,
            ),
            (crate::easing::StepPosition::JumpEnd, 0.5, 30., 0.25, 45.),
        ] {
            let delayed_step = Transition {
                property: TransitionProperty::All,
                duration: 0.28,
                delay: 100. * 0.001,
                timing: TimingFunction::Easing(Easing::Steps { count: 2, position }),
            };
            let press = eased(&in_ease, (0., 1.), t0_ms, None).unwrap();
            let rel = eased(&delayed_step, (1., 0.), t_up, Some(&press)).unwrap();
            assert_eq!(rel.start_ms(), t_start);
            for (label, at, want_val, want_ms) in [
                ("before delay", t_start - 0.001, 0.5, 30.),
                ("deadline", t_start, v1, ms1),
                ("before 2nd step", t_step_2 - 0.001, v1, ms1),
                ("2nd step", t_step_2, v2, ms2),
                ("end", t_end, 0., 60.),
            ] {
                assert!(
                    (rel.value(at) - want_val).abs() < 1e-12,
                    "t0_ms={t0_ms} {position:?} {label} value: got {}, expected {want_val}",
                    rel.value(at)
                );
                let re = eased(&in_ease, (0., 1.), at, Some(&rel)).unwrap();
                assert!((re.value(at) - want_val).abs() < 1e-12);
                let got_ms = re.end_ms() - at;
                assert!(
                    (got_ms - want_ms).abs() < 1e-6,
                    "t0_ms={t0_ms} {position:?} {label} duration: got {got_ms}, expected {want_ms}"
                );
            }
        }
    }
    // Negative delay shortened at a nonzero start time hits the exact 2nd step too.
    let neg_step = Transition {
        property: TransitionProperty::All,
        duration: 0.28,
        delay: -0.1,
        timing: TimingFunction::Easing(Easing::Steps {
            count: 2,
            position: crate::easing::StepPosition::JumpStart,
        }),
    };
    let neg_press = eased(&in_ease, (0., 1.), 1000., None).unwrap();
    let neg_rel = eased(&neg_step, (1., 0.), 1030., Some(&neg_press)).unwrap();
    assert!((neg_rel.value(1049.999) - 0.25).abs() < 1e-12);
    assert!(neg_rel.value(1050.).abs() < 1e-12);
    let neg_re = eased(&in_ease, (0., 1.), 1050., Some(&neg_rel)).unwrap();
    assert!(((neg_re.end_ms() - 1050.) - 60.).abs() < 1e-9);

    // Chained reversal at 1,000 ms keeps exact step boundaries (140 ms -> 45 ms -> 175 ms).
    let step_rel_decl = Transition {
        property: TransitionProperty::All,
        duration: 0.28,
        delay: 0.1,
        timing: TimingFunction::Easing(Easing::Steps {
            count: 2,
            position: crate::easing::StepPosition::JumpStart,
        }),
    };
    let c1 = eased(&in_ease, (0., 1.), 1000., None).unwrap();
    let c2 = eased(&step_rel_decl, (1., 0.), 1030., Some(&c1)).unwrap();
    let c3 = eased(&in_ease, (0., 1.), 1130., Some(&c2)).unwrap();
    let c4 = eased(&step_rel_decl, (1., 0.), 1152.5, Some(&c3)).unwrap();
    assert!(c4.value(1340.).abs() < 1e-12);
    let c5 = eased(&in_ease, (0., 1.), 1340., Some(&c4)).unwrap();
    assert!(((c5.end_ms() - 1340.) - 60.).abs() < 1e-9);
}

#[test]
fn clock_uses_seconds_when_microseconds_cannot_represent_the_duration() {
    for (duration, halfway) in [(4e-7, 2e-7), (1e305, 5e304)] {
        let run = eased(&linear(duration), (0., 1.), 0., None).unwrap();
        assert!((run.value(halfway * 1000.) - 0.5).abs() < 1e-12);
        assert_eq!(run.value(duration * 1000.), 1.0);
    }
    let mut delayed = linear(1e302);
    delayed.delay = 1e302;
    let run = eased(&delayed, (0., 1.), 0., None).unwrap();
    assert!((run.value(1.5e305) - 0.5).abs() < 1e-12);
    assert!((run.end_ms() / 2e305 - 1.).abs() < 1e-12);
    assert_eq!(run.value(run.end_ms()), 1.);
}

#[test]
fn shortened_step_midpoint_uses_the_authored_duration_in_ticks() {
    let press = Transitions::parse("translate 100ms linear").unwrap();
    let release = Transitions::parse("translate 140ms steps(2)").unwrap();
    for origin in [0., 1_000., 16_000., 86_400_000.] {
        let down = eased(&press.0[0], (0., 1.), origin, None).unwrap();
        let up = eased(&release.0[0], (1., 0.), origin + 90., Some(&down)).unwrap();
        let at = origin + 153.;
        assert!((up.value(at - 0.001) - 0.9).abs() < 1e-12);
        assert!(
            (up.value(at) - 0.45).abs() < 1e-12,
            "value={}",
            up.value(at)
        );
        let down = eased(&press.0[0], (0., 1.), at, Some(&up)).unwrap();
        assert!((down.end_ms() - at - 55.).abs() < 1e-9);
    }
}

#[test]
fn a_step_blend_lands_when_its_scheduled_end_has_passed() {
    let press = Transitions::parse("translate 100ms steps(1)").unwrap();
    let release = Transitions::parse("translate 300ms linear").unwrap();
    let down = eased(&press.0[0], (0., 1.), 0., None).unwrap();
    let up = eased(&release.0[0], (1., 0.), 150., Some(&down)).unwrap();
    let again = eased(&press.0[0], (0., 1.), 250., Some(&up)).unwrap();
    assert!((again.end_ms() - (250. + 100. / 3.)).abs() < 1e-9);
    assert!((again.value(283.3333) - 2. / 3.).abs() < 1e-12);
    assert_eq!(again.value(again.end_ms()), 1.);
    assert_eq!(again.value(283.3334), 1.);
}

#[test]
fn a_shortened_negative_delay_keeps_the_release_on_its_step() {
    let press = Transitions::parse("translate 60ms linear").unwrap();
    let release = Transitions::parse("translate 280ms steps(4) -140ms").unwrap();
    let earlier = Transitions::parse("translate 280ms steps(4) -139.999ms").unwrap();
    for origin in [0., 1_000., 16_000., 86_400_000.] {
        let down = eased(&press.0[0], (0., 1.), origin, None).unwrap();
        let at = origin + 40.;
        let before = eased(&earlier.0[0], (1., 0.), at, Some(&down)).unwrap();
        assert!((before.value(at) - 0.5).abs() < 1e-12);
        let up = eased(&release.0[0], (1., 0.), at, Some(&down)).unwrap();
        assert!(
            (up.value(at) - 1. / 3.).abs() < 1e-12,
            "value={}",
            up.value(at)
        );
        let down = eased(&press.0[0], (0., 1.), at, Some(&up)).unwrap();
        assert!((down.end_ms() - at - 40.).abs() < 1e-9);
    }
}

#[test]
fn percentage_translate_spring_settles_against_points_when_box_size_is_known() {
    let config = SpringConfig {
        stiffness: 300.,
        damping: 20.,
        mass: 1.,
    };
    let spring = Transition::new(
        TransitionProperty::Property(Property::Translate),
        0.,
        TimingFunction::Spring(config),
    );
    let px = Running::start(
        &spring,
        Property::Translate,
        (Value::four(20., 0., 0., 0.), Value::ZERO),
        Value::ZERO,
        0.,
        Value::four(20., 0., 0., 0.),
        1.,
        Some((200., 40.)),
    );
    let pct_x = Running::start(
        &spring,
        Property::Translate,
        (Value::four(0., 0., 10., 0.), Value::ZERO),
        Value::ZERO,
        0.,
        Value::four(0., 0., 10., 0.),
        1.,
        Some((200., 40.)),
    );
    let mixed = Running::start(
        &spring,
        Property::Translate,
        (Value::four(10., 0., 5., 0.), Value::ZERO),
        Value::ZERO,
        0.,
        Value::four(10., 0., 5., 0.),
        1.,
        Some((200., 40.)),
    );
    let pct_y = Running::start(
        &spring,
        Property::Translate,
        (Value::four(0., 0., 0., 50.), Value::ZERO),
        Value::ZERO,
        0.,
        Value::four(0., 0., 0., 50.),
        1.,
        Some((200., 40.)),
    );
    let unknown = Running::start(
        &spring,
        Property::Translate,
        (Value::four(0., 0., 10., 0.), Value::ZERO),
        Value::ZERO,
        0.,
        Value::four(0., 0., 10., 0.),
        1.,
        None,
    );
    assert_eq!(pct_x.end_time(), px.end_time());
    assert_eq!(mixed.end_time(), px.end_time());
    assert_eq!(pct_y.end_time(), px.end_time());
    assert_ne!(unknown.end_time(), px.end_time());

    let mut engine = crate::Engine::new();
    engine
        .set_transitions(1, Transitions(vec![spring.clone()]))
        .unwrap();
    engine
        .set_transitions(2, Transitions(vec![spring]))
        .unwrap();
    engine.set_box_size(2, Some((200., 40.)));
    let obs = |e: &mut crate::Engine, node, value| {
        e.observe(crate::Change {
            node,
            property: Property::Translate,
            value,
            velocity: None,
        })
        .unwrap();
    };
    obs(&mut engine, 1, Value::four(20., 0., 0., 0.));
    obs(&mut engine, 2, Value::four(0., 0., 10., 0.));
    obs(&mut engine, 1, Value::ZERO);
    obs(&mut engine, 2, Value::ZERO);
    assert_eq!(
        engine.transition_ends(2, Property::Translate).unwrap().end,
        engine.transition_ends(1, Property::Translate).unwrap().end,
    );
}
