use super::*;

fn scroller(port: (f32, f32), max: (f32, f32), offset: (f32, f32)) -> Scroller {
    Scroller {
        id: 1,
        axes: (max.0 > 0., max.1 > 0.),
        min: (0., 0.),
        max,
        offset,
        from_right: false,
        port: [0., 0., port.0, port.1],
        node: false,
    }
}

#[test]
fn fractional_notches_honor_independent_counts_and_disabled_axes() {
    let viewport = (800., 600.);
    assert_eq!(notches((0.25, -1.), [3, 5], &[], viewport), (12., -80.));
    assert_eq!(notches((1., 1.), [0, 0], &[], viewport), (0., 0.));
    assert_eq!(notches((1., 1.), [0, 2], &[], viewport), (0., 32.));
    assert_eq!(notches((1., 1.), [2, 0], &[], viewport), (32., 0.));
}

#[test]
fn a_line_delta_is_whole_when_both_components_are_integers() {
    assert!(whole_lines(1., -2.));
    assert!(!whole_lines(1. / 12., 0.));
    assert!(!whole_lines(0., 0.25));
}

#[test]
fn page_notches_follow_the_receiving_nested_viewport_and_direction() {
    let inner = scroller((200., 64.), (0., 240.), (0., 240.));
    let outer = scroller((800., 600.), (0., 1000.), (0., 0.));
    let chain = [inner, outer];
    let page = [u32::MAX; 2];
    assert_eq!(notches((0., -1.), page, &chain, (900., 700.)), (0., -64.));
    assert_eq!(notches((0., 1.), page, &chain, (900., 700.)), (0., 600.));
    assert_eq!(notches((0., -0.25), page, &chain, (900., 700.)), (0., -16.));
    assert_eq!(
        notches((0., -1.), [3, 100], &chain, (900., 700.)),
        (0., -64.)
    );
}

#[test]
fn a_diagonal_tick_keeps_one_receivers_page_and_disabled_axes_do_not_claim_it() {
    let strip = scroller((200., 80.), (1000., 0.), (0., 0.));
    let outer = scroller((800., 600.), (0., 1000.), (0., 0.));
    let chain = [strip, outer];
    assert_eq!(
        notches((1., 1.), [u32::MAX; 2], &chain, (900., 700.)),
        (200., 80.)
    );
    assert_eq!(
        notches((1., 1.), [0, u32::MAX], &chain, (900., 700.)),
        (0., 600.)
    );
}

#[test]
fn rtl_field_page_notches_use_the_receiver_at_each_physical_edge() {
    use exact_painted::{presenter::PainterChoice, Presenter};

    let source = format!(
        r#"component App
  view
    column testId="outer" width=800 height=160 overflow-x="auto"
      box width=3200 height=100
        input testId="editor" direction="rtl" overflow-x="auto" value="{}" margin-left=1400 width=200 height=64 appearance="none" font-size=16
"#,
        "אבגדהוזחטי ".repeat(12)
    );
    let plan = contract::compile(&source).unwrap().encode();
    let (mut p, error) = Presenter::boot_with(
        &plan,
        (),
        (1000., 200.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id("editor")[0]).unwrap().id;
    let outer = k.node_by_key(k.find_by_test_id("outer")[0]).unwrap().id;
    p.scroll_to(outer, (1000., 0.));
    p.frame();
    let max = p.scrollers_at(420., 20.).chain[0].max.0;
    assert!(max > 500.);
    for (start, direction, step, field, parent) in [
        (0., 1., 800., 0., 1800.),
        (0., -1., -200., 200., 1000.),
        (max, -1., -800., max, 200.),
        (max, 1., 200., max - 200., 1000.),
    ] {
        p.scroll_to(id, (start, 0.));
        p.scroll_to(outer, (1000., 0.));
        p.frame();
        let chain = p.scrollers_at(420., 20.).chain;
        assert_eq!(chain[0].id, id);
        let delta = notches((direction, 0.), [u32::MAX; 2], &chain, p.viewport());
        assert_eq!(delta, (step, 0.), "start={start}, direction={direction}");
        p.wheel_at(420., 20., delta.0, delta.1);
        p.frame();
        assert_eq!(p.scroll_of(id), (field, 0.));
        assert_eq!(p.scroll_of(outer), (parent, 0.));
    }
}

#[test]
fn fine_ticks_on_snap_scrollers_scroll_freely_and_settle_once() {
    use exact_painted::{presenter::PainterChoice, Presenter};

    let source = r#"component App
  view
    column width=400 height=900
      scroll testId="near" width=400 height=400 scroll-snap-type="y"
        column
          for i in [0, 1, 2, 3, 4] key=i
            view width=400 height=400 flex-shrink=0 scroll-snap-align="start"
      scroll testId="pager" width=400 height=400 scroll-snap-type="y mandatory"
        column
          for i in [0, 1, 2, 3, 4] key=i
            view width=400 height=400 flex-shrink=0 scroll-snap-align="start"
"#;
    let plan = contract::compile(source).unwrap().encode();
    let (mut p, error) = Presenter::boot_with(
        &plan,
        (),
        (400., 900.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let near = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("near")[0]).unwrap().id
    };
    let pager = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("pager")[0]).unwrap().id
    };
    let mut t = p.host().now();
    let mut run = |id, y: f32, lines: f32, counts: [u32; 2], ticks: usize| -> (Vec<f32>, f32) {
        p.scroll_to(id, (0., 0.));
        p.frame();
        let mut seen = Vec::with_capacity(ticks);
        for _ in 0..ticks {
            t += 8.;
            p.advance(t);
            dispatch_lines(&mut p, (200., y), pending::Delta::lines(0., -lines, counts));
            p.frame();
            seen.push(p.scroll_of(id).1);
        }
        t += 100.;
        p.advance(t);
        p.frame();
        (seen, p.scroll_of(id).1)
    };
    // Proximity: 60 touchpad ticks (4 pt each) reach 240 and stay there.
    let (seen, rested) = run(near, 200., 1. / 12., [3, 3], 60);
    assert_eq!(seen.first().copied(), Some(4.));
    assert_eq!(seen.last().copied(), Some(240.));
    assert_eq!(rested, 240.);
    // Proximity: 6 notches at 1 line (16 pt each) reach 96 and stay there.
    let (seen, rested) = run(near, 200., 1., [1, 1], 6);
    assert_eq!(seen, [16., 32., 48., 64., 80., 96.]);
    assert_eq!(rested, 96.);
    // Proximity: 3 notches at 3 lines (48 pt each) move immediately.
    let (seen, rested) = run(near, 200., 1., [3, 3], 3);
    assert_eq!(seen, [48., 96., 144.]);
    assert_eq!(rested, 144.);
    // Mandatory: 60 touchpad ticks scroll freely to 240, then settle once to 400.
    let (seen, rested) = run(pager, 600., 1. / 12., [3, 3], 60);
    assert_eq!(seen.first().copied(), Some(4.));
    assert_eq!(seen.last().copied(), Some(240.));
    assert_eq!(rested, 400.);
    // Mandatory: a nudge of 5 touchpad ticks (20 pt) springs back to 0.
    let (seen, rested) = run(pager, 600., 1. / 12., [3, 3], 5);
    assert_eq!(seen, [4., 8., 12., 16., 20.]);
    assert_eq!(rested, 0.);
    // Mandatory: a touchpad tick as long as a notch (44 pt) is no notch.
    let (seen, rested) = run(pager, 600., 11. / 12., [3, 3], 1);
    assert_eq!(seen, [44.]);
    assert_eq!(rested, 0.);
    // Mandatory: 6 notches at 1 line scroll freely to 96, then settle once to 400.
    let (seen, rested) = run(pager, 600., 1., [1, 1], 6);
    assert_eq!(seen, [16., 32., 48., 64., 80., 96.]);
    assert_eq!(rested, 400.);
    // Mandatory: 3 notches at 3 lines advance one page per notch immediately.
    let (seen, rested) = run(pager, 600., 1., [3, 3], 3);
    assert_eq!(seen, [400., 800., 1200.]);
    assert_eq!(rested, 1200.);

    p.scroll_to(pager, (0., 0.));
    p.frame();
    let mut pending = super::pending::Pending::default();
    for at_ms in [t + 1., t + 2.] {
        pending.accept(
            &mut (),
            super::pending::Report {
                at_ms,
                position: (200., 600.),
                delta: pending::Delta::lines(0., -0.5, [3, 3]),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            true,
            |_| None,
            |_, _| panic!("compatible precision reports must share a frame"),
        );
    }
    let report = pending.take().unwrap().report;
    p.advance(report.at_ms);
    dispatch_lines(&mut p, report.position, report.delta);
    assert_eq!(p.scroll_of(pager).1, 48.);

    // A whole notch followed by a fractional tick must match uncoalesced
    // delivery: the whole notch flips one page (400) and the fine tick
    // adds 24 px, never merging the whole notch into FineLines (72 px).
    p.scroll_to(pager, (0., 0.));
    p.frame();
    let mut flushed = Vec::new();
    for (at_ms, dy) in [(t + 10., -1.), (t + 11., -0.5)] {
        pending.accept(
            &mut flushed,
            super::pending::Report {
                at_ms,
                position: (200., 600.),
                delta: pending::Delta::lines(0., dy, [3, 3]),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            true,
            |_| None,
            |flushed, delivery| {
                if let pending::Delivery::Wheel(run) = delivery {
                    flushed.push(run.report);
                }
            },
        );
    }
    if let Some(run) = pending.take() {
        flushed.push(run.report);
    }
    assert_eq!(
        flushed.len(),
        2,
        "whole and fractional lines must not merge"
    );
    for report in flushed {
        p.advance(report.at_ms);
        dispatch_lines(&mut p, report.position, report.delta);
    }
    assert_eq!(p.scroll_of(pager).1, 424.);
}

#[test]
fn precision_wheels_preserve_distance_at_each_display_scale() {
    for scale in [1., 1.25, 1.5, 2.] {
        assert_eq!(pixels((3.5 * scale, -12.25 * scale), scale), (-3.5, 12.25));
    }
}

#[test]
fn a_delayed_wheel_sets_the_same_quiet_deadline_as_an_immediate_wheel() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  state seen = -1
  action heard
    seen = performanceNow()
  view
    scroll testId="pager" width=160 height=80 scroll-snap-type="y mandatory" wheel=heard
      column
        for i in [0, 1, 2] key=i
          view width=160 height=80 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();
    for delivery_ms in [10., 40.] {
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (160., 80.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let wall = Rc::new(Cell::new(0.));
        let read = wall.clone();
        let source: exact_painted::presenter::Wall = Rc::new(move || read.get());
        p.set_live_clock(Some(source.clone()));
        p.frame();
        let pager = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("pager")[0]).unwrap().id
        };
        wall.set(delivery_ms);
        let run = pending::Run {
            report: pending::Report {
                at_ms: 10.,
                position: (40., 40.),
                delta: pending::Delta::lines(0., -0.5, [3, 3]),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            advanced: false,
        };
        deliver(&mut p, run, |p, report| {
            dispatch_lines(p, report.position, report.delta);
        });
        assert_eq!(p.timer_due_ms(), Some(110.), "delivery at {delivery_ms}");
        assert_eq!(
            p.host().runner().slot("seen"),
            Some(&exact_runner::Value::Number(delivery_ms)),
            "performanceNow() must observe the live clock at {delivery_ms}",
        );
        assert_eq!(source(), delivery_ms);

        // A second tick accepted at 95 ms (inside the 110 ms quiet window)
        // and flushed at 115 ms must not settle the quiet window first.
        wall.set(115.);
        let follow = pending::Run {
            report: pending::Report {
                at_ms: 95.,
                position: (40., 40.),
                delta: pending::Delta::lines(0., -0.5, [3, 3]),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            advanced: false,
        };
        deliver(&mut p, follow, |p, report| {
            dispatch_lines(p, report.position, report.delta);
        });
        assert_eq!(p.scroll_of(pager).1, 48.);
        assert_eq!(p.timer_due_ms(), Some(195.));
        assert_eq!(
            p.host().runner().slot("seen"),
            Some(&exact_runner::Value::Number(115.)),
        );
    }
}

#[test]
fn equal_and_opposite_reports_do_not_cancel_to_silence() {
    use exact_painted::presenter::PainterChoice;

    let plan = contract::compile(
        r#"component App
  state count = 0
  state sum = 0
  action heard(e: WheelEvent)
    count = count + 1
    sum = sum + e.deltaY
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (160., 80.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    p.frame();
    let mut pending = pending::Pending::default();
    let mut delivered = Vec::new();
    for (at_ms, dy) in [(10., 1.), (11., -1.)] {
        pending.accept(
            &mut delivered,
            pending::Report {
                at_ms,
                position: (40., 40.),
                delta: pending::Delta::Pixels(0., dy),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            true,
            |_| None,
            |delivered, d| {
                if let pending::Delivery::Wheel(run) = d {
                    delivered.push(run.report);
                }
            },
        );
    }
    if let Some(run) = pending.take() {
        delivered.push(run.report);
    }
    for r in delivered {
        let pending::Delta::Pixels(dx, dy) = r.delta else {
            unreachable!()
        };
        let (dx, dy) = pixels((dx, dy), 1.);
        p.person(r.at_ms, |p| {
            p.touchpad_at(r.position.0, r.position.1, dx, dy)
        });
    }
    assert_eq!(
        p.host().runner().slot("count"),
        Some(&exact_runner::Value::Number(2.)),
    );
    assert_eq!(
        p.host().runner().slot("sum"),
        Some(&exact_runner::Value::Number(0.)),
    );
}

#[test]
fn disabled_axis_delta_does_not_mask_vertical_cancellation() {
    use exact_painted::presenter::PainterChoice;

    let plan = contract::compile(
        r#"component App
  state count = 0
  state sum = 0
  action heard(e: WheelEvent)
    count = count + 1
    sum = sum + e.deltaY
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let counts = [0, 3];
    let sequence = [
        (10., pending::Delta::lines(0., 1., counts)),
        (11., pending::Delta::lines(1., 0., counts)),
        (12., pending::Delta::lines(0., -1., counts)),
        (13., pending::Delta::lines(1., 1., counts)),
        (14., pending::Delta::lines(1., -1., counts)),
    ];
    let run = |coalesce: bool| {
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (160., 80.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        p.frame();
        let mut pending = pending::Pending::default();
        let mut delivered = Vec::new();
        for (at_ms, delta) in sequence {
            let report = pending::Report {
                at_ms,
                position: (40., 40.),
                delta,
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            };
            if coalesce {
                pending.accept(
                    &mut delivered,
                    report,
                    true,
                    |_| None,
                    |delivered, d| {
                        if let pending::Delivery::Wheel(run) = d {
                            delivered.push(run);
                        }
                    },
                );
            } else {
                delivered.push(pending::Run {
                    report,
                    advanced: false,
                });
            }
        }
        if let Some(run) = pending.take() {
            delivered.push(run);
        }
        for run in delivered {
            deliver(&mut p, run, |p, r| {
                dispatch_lines(p, r.position, r.delta);
            });
        }
        let runner = p.host().runner();
        (
            runner.slot("count").unwrap().as_number().unwrap(),
            runner.slot("sum").unwrap().as_number().unwrap(),
        )
    };
    assert_eq!(run(false), (4., 0.));
    assert_eq!(run(true), (4., 0.));
}

#[test]
fn deferred_paint_does_not_merge_gestures_across_the_snap_quiet_window() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  view
    scroll testId="pager" width=160 height=400 scroll-snap-type="y mandatory"
      column
        for i in [0, 1, 2] key=i
          view width=160 height=400 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();
    let drive = |times: [f64; 2], flush_ms: f64, coalesce: bool| {
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (160., 400.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let wall = Rc::new(Cell::new(0.));
        let read = wall.clone();
        p.set_live_clock(Some(Rc::new(move || read.get())));
        let mut prefs = p.host().runner().viewport().preferences;
        prefs.reduced_motion = true;
        assert!(p.set_preferences(prefs).is_none());
        p.frame();
        let pager = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("pager")[0]).unwrap().id
        };
        let mut pending = pending::Pending::default();
        for at_ms in times {
            wall.set(at_ms);
            let report = pending::Report {
                at_ms,
                position: (40., 40.),
                delta: pending::Delta::lines(0., -2.5, [3, 3]),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            };
            if coalesce {
                pending.accept(
                    &mut p,
                    report,
                    true,
                    |p| deadline(p, None),
                    |p, delivery| match delivery {
                        pending::Delivery::Wheel(run) => {
                            deliver(p, run, |p, r| {
                                dispatch_lines(p, r.position, r.delta);
                            });
                        }
                        pending::Delivery::Due(at_ms) => {
                            p.with_wheel_time(at_ms, |p| assert!(p.advance(at_ms).is_none()));
                        }
                    },
                );
            } else {
                deliver(
                    &mut p,
                    pending::Run {
                        report,
                        advanced: false,
                    },
                    |p, r| dispatch_lines(p, r.position, r.delta),
                );
            }
        }
        wall.set(flush_ms);
        if let Some(run) = pending.take() {
            deliver(&mut p, run, |p, r| {
                dispatch_lines(p, r.position, r.delta);
            });
        }
        assert!(p.advance(flush_ms).is_none());
        p.frame();
        let settle_ms = times[1] + 100.;
        wall.set(settle_ms);
        assert!(p.advance(settle_ms).is_none());
        p.frame();
        p.scroll_of(pager).1
    };
    // Two -2.5 line (120 px) ticks 140 ms apart are separate gestures: both settle on page 0.
    assert_eq!(drive([10., 150.], 155., false), 0.);
    assert_eq!(drive([10., 150.], 155., true), 0.);
    // Exact 100 ms boundary also separates gestures.
    assert_eq!(drive([10., 110.], 115., false), 0.);
    assert_eq!(drive([10., 110.], 115., true), 0.);
    // Within 100 ms they remain one gesture (240 px) and settle on page 1.
    assert_eq!(drive([10., 109.], 115., false), 400.);
    assert_eq!(drive([10., 109.], 115., true), 400.);
}

#[test]
fn incompatible_flush_settles_its_overdue_snap_before_the_next_run() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  view
    scroll testId="pager" width=160 height=400 scroll-snap-type="y mandatory"
      column
        for i in [0, 1, 2, 3] key=i
          view width=160 height=400 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (160., 400.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    let wall = Rc::new(Cell::new(0.));
    let read = wall.clone();
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.frame();
    let pager = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("pager")[0]).unwrap().id
    };
    let mut pending = pending::Pending::default();
    let line_dispatches = Cell::new(0usize);
    let mut accept = |p: &mut Presenter<()>, report: pending::Report| {
        wall.set(report.at_ms);
        pending.accept(
            p,
            report,
            true,
            |p| deadline(p, None),
            |p, delivery| match delivery {
                pending::Delivery::Wheel(run) => {
                    if matches!(run.report.delta, pending::Delta::Lines { .. }) {
                        line_dispatches.set(line_dispatches.get() + 1);
                    }
                    deliver(p, run, |p, report| match report.delta {
                        pending::Delta::Pixels(x, y) => {
                            let (dx, dy) = pixels((x, y), 1.);
                            p.touchpad_at(report.position.0, report.position.1, dx, dy);
                        }
                        _ => dispatch_lines(p, report.position, report.delta),
                    });
                }
                pending::Delivery::Due(at_ms) => {
                    p.with_wheel_time(at_ms, |p| assert!(p.advance(at_ms).is_none()));
                }
            },
        );
    };
    let report = |at_ms, delta| pending::Report {
        at_ms,
        position: (40., 40.),
        delta,
        modifiers: Default::default(),
        buttons: 0,
        phase: 1,
    };
    accept(&mut p, report(10., pending::Delta::Pixels(0., -24.)));
    assert_eq!(p.scroll_of(pager).1, 0.);
    // Flushing the 10 ms pixel report creates a 110 ms snap deadline that
    // is already overdue by 150 ms; settle it immediately so 150 and 160
    // ms whole notches coalesce into one run.
    accept(&mut p, report(150., pending::Delta::lines(0., -1., [3, 3])));
    assert_eq!(line_dispatches.get(), 0);
    accept(&mut p, report(160., pending::Delta::lines(0., -1., [3, 3])));
    assert_eq!(
        line_dispatches.get(),
        0,
        "150 ms and 160 ms lines must share a run"
    );
    let run = pending.take().unwrap();
    assert_eq!(
        run.report.delta,
        pending::Delta::Lines {
            x: 0.,
            y: -2.,
            counts: [3, 3],
        }
    );
    deliver(&mut p, run, |p, report| {
        dispatch_lines(p, report.position, report.delta);
    });
    assert_eq!(p.scroll_of(pager).1, 400.);
}

#[test]
fn idle_timer_retry_and_idle_waits_do_not_break_wheel_coalescing() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  state a = 0
  state b = 0
  action first
    a = a + 1
  action second
    b = b + 1
  task one mount
    after(10, first, wait=idle, max=60000)
  task two mount
    after(10, second, wait=idle, max=60000)
  view
    text "Idle"
"#,
    )
    .unwrap()
    .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (100., 100.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    let wall = Rc::new(Cell::new(0.));
    let read = wall.clone();
    p.use_native_timers(true);
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.frame();
    // Before idle admission at 15 ms, the idle wait's nominal 10 ms must
    // not force a wheel due-turn; only the 60010 ms cap is advance-due.
    assert_eq!(deadline(&p, None), Some(60_010.));
    assert_eq!(service_deadline(&p, None, false), Some(60_010.));
    // Admitting one idle timer leaves the second held (`idle_timer_retry`),
    // which still must not make `deadline` or `service_deadline` immediate.
    wall.set(15.);
    assert!(p.advance(15.).is_none());
    assert!(p.admit_idle_timer(15.).is_none());
    assert_eq!(
        p.host().runner().slot("a"),
        Some(&exact_runner::Value::Number(1.)),
    );
    assert_eq!(
        p.host().runner().slot("b"),
        Some(&exact_runner::Value::Number(0.)),
    );
    assert_eq!(p.timer_due_ms(), Some(15.));
    assert_eq!(deadline(&p, None), Some(60_010.));
    assert_eq!(service_deadline(&p, None, false), Some(60_010.));
}

#[test]
fn seeded_presenter_differential_matches_uncoalesced_delivery() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  state count = 0
  state delta = 0
  state log = ""
  action heard(e: WheelEvent)
    count = count + 1
    delta = delta + e.deltaY
  action moved
    log = `${log} m:${delta}`
  action tick
    log = `${log} t:${delta}`
  task timer mount
    after(35, tick)
  view
    scroll testId="list" width=200 height=120 wheel=heard pointermove=moved
      box width=200 height=4000 flex-shrink=0
"#,
    )
    .unwrap()
    .encode();
    #[derive(Clone, Copy)]
    enum Op {
        Wheel(f64, pending::Delta),
        Move(f64, f32),
        Frame(f64),
    }
    let drive = |ops: &[Op], coalesce: bool| {
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (200., 120.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let wall = Rc::new(Cell::new(0.));
        let read = wall.clone();
        p.set_live_clock(Some(Rc::new(move || read.get())));
        p.frame();
        let list = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("list")[0]).unwrap().id
        };
        let mut pending = pending::Pending::default();
        let mut pointer = (40., 40.);
        let dispatch_one = |p: &mut Presenter<()>, report: pending::Report| match report.delta {
            pending::Delta::Pixels(x, y) => {
                let (dx, dy) = pixels((x, y), 1.);
                p.touchpad_at(report.position.0, report.position.1, dx, dy);
            }
            _ => dispatch_lines(p, report.position, report.delta),
        };
        for &op in ops {
            match op {
                Op::Wheel(at_ms, delta) => {
                    wall.set(at_ms);
                    let report = pending::Report {
                        at_ms,
                        position: pointer,
                        delta,
                        modifiers: Default::default(),
                        buttons: 0,
                        phase: 1,
                    };
                    if coalesce {
                        pending.accept(
                            &mut p,
                            report,
                            true,
                            |p| deadline(p, None),
                            |p, delivery| match delivery {
                                pending::Delivery::Wheel(run) => {
                                    deliver(p, run, dispatch_one);
                                }
                                pending::Delivery::Due(at_ms) => {
                                    p.with_wheel_time(at_ms, |p| {
                                        assert!(p.advance(at_ms).is_none());
                                    });
                                }
                            },
                        );
                    } else {
                        deliver(
                            &mut p,
                            pending::Run {
                                report,
                                advanced: false,
                            },
                            dispatch_one,
                        );
                    }
                }
                Op::Move(at_ms, x) => {
                    wall.set(at_ms);
                    if let Some(run) = pending.take() {
                        deliver(&mut p, run, dispatch_one);
                    }
                    pointer = (x, 40.);
                    assert!(p.advance(at_ms).is_none());
                    let now = p.host().now();
                    let _ = p.pointer_move(pointer.0, pointer.1, now);
                }
                Op::Frame(at_ms) => {
                    wall.set(at_ms);
                    if let Some(run) = pending.take() {
                        deliver(&mut p, run, dispatch_one);
                    }
                    assert!(p.advance(at_ms).is_none());
                    p.frame();
                }
            }
        }
        let runner = p.host().runner();
        let count = runner.slot("count").unwrap().as_number().unwrap();
        let delta = runner.slot("delta").unwrap().as_number().unwrap();
        let log = runner.slot("log").unwrap().as_str().unwrap().to_owned();
        (p.scroll_of(list).1, count, delta, log)
    };
    for seed in 1_u32..=12 {
        let mut state = seed;
        let mut burst = Vec::new();
        let mut separated = Vec::new();
        for step in 1..=64 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let at = f64::from(step);
            let op = match state >> 29 {
                0 => Op::Frame(at),
                1 => Op::Move(at, 40. + f32::from((state & 3) as u8)),
                2 | 3 => Op::Wheel(at, pending::Delta::Pixels(0., -8.)),
                4 => Op::Wheel(at, pending::Delta::lines(0., -0.5, [3, 3])),
                _ => Op::Wheel(at, pending::Delta::lines(0., -1., [3, 3])),
            };
            burst.push(op);
            separated.push(op);
            if matches!(op, Op::Wheel(..)) {
                separated.push(Op::Frame(at));
            }
        }
        burst.push(Op::Frame(65.));
        separated.push(Op::Frame(65.));
        // With no two wheel reports between frames, every observable matches main.
        assert_eq!(
            drive(&separated, true),
            drive(&separated, false),
            "seed {seed}"
        );
        // With bursts between frames, scroll offset, total delta, and event/timer
        // order checkpoints match main while wheel dispatches strictly drop.
        let (raw_y, raw_count, raw_delta, raw_log) = drive(&burst, false);
        let (co_y, co_count, co_delta, co_log) = drive(&burst, true);
        assert_eq!(
            (co_y, co_delta, co_log),
            (raw_y, raw_delta, raw_log),
            "seed {seed}"
        );
        assert!(
            co_count < raw_count,
            "seed {seed}: {co_count} vs {raw_count}"
        );
    }
}

#[test]
fn input_uses_the_runner_deadline_or_an_arrived_native_callback() {
    use exact_painted::presenter::PainterChoice;

    let plan = contract::compile(
        r#"component App
  state fired = false
  action tick
    fired = true
  task timer mount
    after(20, tick, tolerance=20)
  view
    text "Timer"
"#,
    )
    .unwrap()
    .encode();
    for native in [false, true] {
        let (mut p, error) = Presenter::boot_with(
            &plan,
            (),
            (100., 100.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let wall = std::rc::Rc::new(std::cell::Cell::new(0.));
        let clock = wall.clone();
        p.use_native_timers(native);
        p.set_live_clock(Some(std::rc::Rc::new(move || clock.get())));
        p.frame();
        assert_eq!(deadline(&p, None), (!native).then_some(20.));
        assert_eq!(deadline(&p, Some(20.)), Some(20.));
        wall.set(23.);
        assert!(p.advance(23.).is_none());
        assert_eq!(
            p.host().runner().slot("fired"),
            Some(&exact_runner::Value::Bool(!native)),
        );
        if native {
            let [timer] = p.host().runner().native_timers().try_into().unwrap();
            assert_eq!((timer.due_ms, timer.tolerance_ms), (20., 20));
            assert!(p
                .fire_native_timer(p.native_timer_generation(), &timer, 23.)
                .is_none());
            assert_eq!(
                p.host().runner().slot("fired"),
                Some(&exact_runner::Value::Bool(true)),
            );
        }
    }
}

#[test]
fn disabled_axis_report_does_not_extend_a_nonzero_gestures_quiet_window() {
    use exact_painted::presenter::PainterChoice;
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  view
    scroll testId="pager" width=160 height=400 scroll-snap-type="y mandatory"
      column
        for i in [0, 1, 2] key=i
          view width=160 height=400 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();
    let counts = [0, 3];
    let sequence = [(10., 0., -2.5), (90., 0.5, 0.), (150., 0., -2.5)];
    let drive = |coalesce: bool| {
        let (mut p, warning) = Presenter::boot_with(
            &plan,
            (),
            (160., 400.),
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let wall = Rc::new(Cell::new(0.));
        let read = wall.clone();
        p.set_live_clock(Some(Rc::new(move || read.get())));
        let mut prefs = p.host().runner().viewport().preferences;
        prefs.reduced_motion = true;
        assert!(p.set_preferences(prefs).is_none());
        p.frame();
        let pager = {
            let k = p.host().kernel();
            k.node_by_key(k.find_by_test_id("pager")[0]).unwrap().id
        };
        let mut pending = pending::Pending::default();
        for (at_ms, dx, dy) in sequence {
            wall.set(at_ms);
            let report = pending::Report {
                at_ms,
                position: (40., 40.),
                delta: pending::Delta::lines(dx, dy, counts),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            };
            if coalesce {
                pending.accept(
                    &mut p,
                    report,
                    true,
                    |p| deadline(p, None),
                    |p, delivery| match delivery {
                        pending::Delivery::Wheel(run) => {
                            deliver(p, run, |p, r| {
                                dispatch_lines(p, r.position, r.delta);
                            });
                        }
                        pending::Delivery::Due(at_ms) => {
                            p.with_wheel_time(at_ms, |p| assert!(p.advance(at_ms).is_none()));
                        }
                    },
                );
            } else {
                deliver(
                    &mut p,
                    pending::Run {
                        report,
                        advanced: false,
                    },
                    |p, r| dispatch_lines(p, r.position, r.delta),
                );
            }
        }
        wall.set(155.);
        if let Some(run) = pending.take() {
            deliver(&mut p, run, |p, r| {
                dispatch_lines(p, r.position, r.delta);
            });
        }
        assert!(p.advance(155.).is_none());
        p.frame();
        wall.set(250.);
        assert!(p.advance(250.).is_none());
        p.frame();
        p.scroll_of(pager).1
    };
    assert_eq!(drive(false), 0.);
    assert_eq!(drive(true), 0.);
}

#[test]
fn wheel_service_deadline_keeps_gamepad_vibration_stop_without_idle_waits() {
    use exact_painted::{pads, presenter::PainterChoice};
    use std::{cell::Cell, rc::Rc};

    // `pads` holds process-wide vibration state; isolate it so parallel
    // presenter tests cannot observe or advance this fixture's clock.
    const CHILD: &str = "EXACT_TEST_WHEEL_PAD_RUMBLE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "wheel::tests::wheel_service_deadline_keeps_gamepad_vibration_stop_without_idle_waits",
                "--test-threads=1",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        return;
    }

    struct StubOutput;
    impl pads::Output for StubOutput {
        fn rumble(&mut self, _: f32, _: f32, _: u32) -> bool {
            true
        }
        fn stop(&mut self) {}
    }
    struct Cleanup(u64, u8);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            pads::end(self.0);
            pads::disconnect(self.1);
        }
    }

    let plan = contract::compile("component App\n  view\n    text \"Pad\"\n")
        .unwrap()
        .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (100., 100.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    let wall = Rc::new(Cell::new(0.));
    let read = wall.clone();
    p.set_live_clock(Some(Rc::new(move || read.get())));
    p.frame();
    pads::tick(0.);
    let client = pads::client();
    let index = 3;
    pads::connect(
        index,
        pads::Identity {
            id: "test-pad".into(),
            ..Default::default()
        },
        Some(Box::new(StubOutput)),
    );
    let _cleanup = Cleanup(client, index);
    pads::rumble(client, index, 1., 0.5, 0., 5, Box::new(|_| {})).unwrap();
    assert_eq!(p.wake_due_ms(), Some(5.));
    assert_eq!(deadline(&p, None), None);
    assert_eq!(service_deadline(&p, None, false), Some(5.));
}

#[test]
fn queued_notches_keep_their_arrival_scroll_counts_across_setting_changes() {
    use exact_painted::presenter::PainterChoice;

    let plan = contract::compile(
        r#"component App
  state count = 0
  state delta = 0
  action heard(e: WheelEvent)
    count = count + 1
    delta = delta + e.deltaY
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (160., 80.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    p.frame();
    let mut pending = pending::Pending::default();
    let mut delivered = Vec::new();
    for (at_ms, counts) in [(10., [3, 3]), (11., [3, 1]), (12., [3, 0])] {
        pending.accept(
            &mut delivered,
            pending::Report {
                at_ms,
                position: (40., 40.),
                delta: pending::Delta::lines(0., -1., counts),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            true,
            |_| None,
            |delivered, d| {
                if let pending::Delivery::Wheel(run) = d {
                    delivered.push(run);
                }
            },
        );
    }
    if let Some(run) = pending.take() {
        delivered.push(run);
    }
    assert_eq!(delivered.len(), 3, "setting changes split queued runs");
    for run in delivered {
        deliver(&mut p, run, |p, r| {
            dispatch_lines(p, r.position, r.delta);
        });
    }
    // 3 lines (48 px) + 1 line (16 px) + 0 lines (0 px, dropped) = 64 px in 2 events.
    let runner = p.host().runner();
    assert_eq!(runner.slot("count"), Some(&exact_runner::Value::Number(2.)),);
    assert_eq!(
        runner.slot("delta"),
        Some(&exact_runner::Value::Number(64.)),
    );
}

#[test]
fn a_wheel_does_not_overtake_a_timer_made_due_during_its_pre_input_advance() {
    use std::{cell::Cell, rc::Rc};

    let plan = contract::compile(
        r#"component App
  state log = ""
  action first
    log = `${log} t1`
  action second
    log = `${log} t2`
  action heard
    log = `${log} w`
  task a mount
    after(8, first, wait=update)
  task b mount
    after(20, second, wait=update)
  view
    scroll testId="pager" width=160 height=80 scroll-snap-type="y mandatory" wheel=heard
      column
        for i in [0, 1, 2] key=i
          view width=160 height=80 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();

    #[derive(Clone, Copy)]
    enum Mode {
        Main,
        Immediate,
        Coalesced,
    }

    let run = |mode: Mode| {
        let services = exact_painted::app::Services::default().marking_acts();
        let (mut p, warning) = Presenter::boot_with_services(
            &plan,
            (),
            (160., 80.),
            1.,
            Default::default(),
            exact_painted::presenter::PainterChoice::Cpu,
            services,
        )
        .unwrap();
        assert!(warning.is_none(), "{warning:?}");
        let phase = Rc::new(Cell::new(0u8));
        let read = phase.clone();
        p.set_live_clock(Some(Rc::new(move || match read.get() {
            0 => 0.,
            1 => {
                read.set(2);
                10.
            }
            _ => 30.,
        })));
        p.frame();
        // The first timer starts at 10 ms and finishes at 30 ms on the live clock.
        phase.set(1);
        let report = pending::Report {
            at_ms: 10.,
            position: (40., 40.),
            delta: pending::Delta::lines(0., -0.5, [3, 3]),
            modifiers: Default::default(),
            buttons: 0,
            phase: 1,
        };
        match mode {
            Mode::Main => {
                assert!(p.advance(report.at_ms).is_none());
                let now = p.host().now();
                p.person(now, |p| dispatch_lines(p, report.position, report.delta));
            }
            Mode::Immediate | Mode::Coalesced => {
                let mut pending = pending::Pending::default();
                let can_draw = matches!(mode, Mode::Coalesced);
                pending.accept(
                    &mut p,
                    report,
                    can_draw,
                    |p| deadline(p, None),
                    |p, delivery| match delivery {
                        pending::Delivery::Wheel(run) => {
                            deliver(p, run, |p, r| dispatch_lines(p, r.position, r.delta));
                        }
                        pending::Delivery::Due(at_ms) => {
                            p.with_wheel_time(at_ms, |p| assert!(p.advance(at_ms).is_none()));
                        }
                    },
                );
                if let Some(run) = pending.take() {
                    deliver(&mut p, run, |p, r| dispatch_lines(p, r.position, r.delta));
                }
            }
        }
        let r = p.host().runner();
        let log = r.slot("log").unwrap().as_str().unwrap().to_owned();
        (log, p.timer_due_ms())
    };

    let (main_log, _) = run(Mode::Main);
    assert_eq!(main_log, " t1 t2 w");
    // Both immediate (coalescing disabled) and coalesced delivery match main's
    // timer/wheel order while keeping the snap quiet deadline anchored at 10 ms.
    assert_eq!(run(Mode::Immediate), (main_log.clone(), Some(110.)));
    assert_eq!(run(Mode::Coalesced), (main_log, Some(110.)));
}

#[test]
fn agent_service_deadline_excludes_virtual_presenter_timers_and_keeps_native_wakes() {
    use exact_painted::presenter::PainterChoice;
    use std::time::{Duration, Instant};

    let plan = contract::compile(
        r#"component App
  state count = 0
  state fired = 0
  action heard
    count = count + 1
    preventDefault()
  action done
    fired = fired + 1
  task delay mount
    after(500, done)
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();

    let (mut p, warning) = Presenter::boot_with(
        &plan,
        (),
        (160., 80.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(warning.is_none(), "{warning:?}");
    p.frame();
    assert_eq!(p.non_idle_wake_due_ms(), Some(500.));

    // Live mode includes the presenter's non-idle wake alongside deferred native wakes.
    assert_eq!(service_deadline(&p, None, false), Some(500.));
    assert_eq!(service_deadline(&p, Some(250.), false), Some(250.));
    // Agent mode excludes virtual presenter timers from wall-clock wakes while keeping native wakes.
    assert_eq!(service_deadline(&p, None, true), None);
    assert_eq!(service_deadline(&p, Some(250.), true), Some(250.));

    // Model `reconcile_wheel_wait`'s wall-clock due check for two wheel reports
    // separated by `AboutToWait` at 100 ms vs 2 s of real uptime (virtual time 0).
    let dispatch_pixels = |p: &mut Presenter<()>, run: pending::Run| {
        deliver(p, run, |p, r| {
            let pending::Delta::Pixels(x, y) = r.delta else {
                unreachable!();
            };
            let (dx, dy) = pixels((x, y), 1.);
            p.touchpad_at(r.position.0, r.position.1, dx, dy);
        });
    };
    let counts: Vec<f64> = [100_u64, 2_000_u64]
        .into_iter()
        .map(|uptime_ms| {
            let (mut p, warning) = Presenter::boot_with(
                &plan,
                (),
                (160., 80.),
                1.,
                Default::default(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(warning.is_none(), "{warning:?}");
            p.frame();
            let started = Instant::now() - Duration::from_millis(uptime_ms);
            let mut pending = pending::Pending::default();
            let report = pending::Report {
                at_ms: p.host().now(),
                position: (40., 40.),
                delta: pending::Delta::Pixels(0., -1.),
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            };
            let accept = |pending: &mut pending::Pending, p: &mut Presenter<()>| {
                pending.accept(
                    p,
                    report,
                    true,
                    |p| deadline(p, None),
                    |p, d| {
                        if let pending::Delivery::Wheel(run) = d {
                            dispatch_pixels(p, run);
                        }
                    },
                );
            };
            accept(&mut pending, &mut p);
            let due = service_deadline(&p, None, true)
                .map(|ms| started + Duration::from_secs_f64((ms / 1000.).max(0.)));
            if due.is_some_and(|due| due <= Instant::now()) {
                if let Some(run) = pending.take() {
                    dispatch_pixels(&mut p, run);
                }
            }
            accept(&mut pending, &mut p);
            if let Some(run) = pending.take() {
                dispatch_pixels(&mut p, run);
            }
            let runner = p.host().runner();
            assert_eq!(runner.slot("fired"), Some(&exact_runner::Value::Number(0.)));
            match runner.slot("count") {
                Some(&exact_runner::Value::Number(n)) => n,
                other => panic!("unexpected count: {other:?}"),
            }
        })
        .collect();
    assert_eq!(counts, vec![1., 1.]);
}

#[test]
fn unhandled_cached_image_load_keeps_wheel_service_deadline_idle() {
    use exact_painted::presenter::PainterChoice;
    let dir = std::env::temp_dir().join(format!("exact-win-wheel-img-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut encoded = Vec::new();
    let mut enc = png::Encoder::new(&mut encoded, 1, 1);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header()
        .unwrap()
        .write_image_data(&[10, 80, 160, 255])
        .unwrap();
    std::fs::write(dir.join("a.png"), encoded).unwrap();
    let plan = contract::compile(
        "component App\n  view\n    image \"a.png\" alt=\"\" width=16 height=16\n",
    )
    .unwrap()
    .encode();
    let (mut p, w) =
        Presenter::boot_with(&plan, (), (160., 80.), 1., dir.clone(), PainterChoice::Cpu).unwrap();
    assert!(w.is_none(), "{w:?}");
    let _ = p.frame();
    let _ = p.wait_images(std::time::Duration::from_secs(5));
    let _ = p.frame();
    assert_eq!(service_deadline(&p, None, false), None);
    let _ = std::fs::remove_dir_all(&dir);
}
