use super::*;
use exact_painted::presenter::PainterChoice;

fn boot_snappers() -> (Presenter<()>, u32, u32, u32) {
    let source = r#"component App
  view
    column width=400 height=900
      scroll testId="near" width=400 height=300 scroll-snap-type="y"
        column
          for i in [0, 1, 2, 3, 4] key=i
            view width=400 height=300 flex-shrink=0 scroll-snap-align="start"
      scroll testId="pager" width=400 height=300 scroll-snap-type="y mandatory"
        column
          for i in [0, 1, 2, 3, 4] key=i
            view width=400 height=300 flex-shrink=0 scroll-snap-align="start"
      scroll testId="always" width=400 height=300 scroll-snap-type="y mandatory"
        column
          for i in [0, 1, 2, 3, 4] key=i
            view width=400 height=300 flex-shrink=0 scroll-snap-align="start" scroll-snap-stop=(i == 1 ? "always" : "normal")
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
    let id = |name: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (near, pager, always) = (id("near"), id("pager"), id("always"));
    (p, near, pager, always)
}

#[test]
fn raw_mouse_wheel_classifies_high_resolution_fractions_as_lines() {
    let (mut p, near, pager, _) = boot_snappers();
    let mut pending = pending::Pending::default();
    let counts = [3, 3];
    let mut t = p.host().now();

    // High-resolution mouse wheel: two 0.25-line (12 pt) ticks matched by
    // RIM_TYPEMOUSE raw events classify as Lines (not touchpad), coalesce,
    // and settle in their travel direction (advancing mandatory 0 -> 300).
    for (id, y, expected) in [(pager, 450., 300.), (near, 150., 24.)] {
        p.scroll_to(id, (0., 0.));
        p.frame();
        for _ in 0..2 {
            t += 8.;
            pending.record_raw_mouse_wheel(0., -0.25, t);
            let delta = pending.classify_lines(0., -0.25, counts, t);
            assert!(
                matches!(delta, pending::Delta::Lines { .. }),
                "raw-backed fractional wheel must stay Lines: {delta:?}"
            );
            pending.accept(
                &mut p,
                pending::Report {
                    at_ms: t,
                    position: (200., y),
                    delta,
                    modifiers: Default::default(),
                    buttons: 0,
                    phase: 1,
                },
                true,
                |p| deadline(p, None),
                |_, _| panic!("high-res wheel ticks in one frame must coalesce"),
            );
        }
        let run = pending.take().unwrap();
        assert_eq!(
            run.report.delta,
            pending::Delta::Lines {
                x: 0.,
                y: -0.5,
                counts,
            }
        );
        deliver(&mut p, run, |p, r| dispatch_lines(p, r.position, r.delta));
        assert_eq!(p.scroll_of(id).1, 24.);
        t += 100.;
        p.advance(t);
        p.frame();
        assert_eq!(p.scroll_of(id).1, expected);
    }
}

#[test]
fn mid_gesture_whole_notch_touchpad_tick_stays_touchpad_and_coalesces() {
    let (mut p, near, pager, _) = boot_snappers();
    let mut pending = pending::Pending::default();
    let counts = [3, 3];
    let mut t = p.host().now();

    // Precision touchpad swipe whose middle frame happens to land on exact
    // -1.0 line (-120 WM_MOUSEWHEEL) with no raw mouse event:
    // 5/12 (20 pt) + 1.0 (48 pt) + 5/12 (20 pt) = 88 pt (< 150 midpoint).
    // Must stay FineLines, coalesce cleanly, and spring back to 0 on mandatory
    // instead of jumping to 300 on the -1.0 frame.
    p.scroll_to(pager, (0., 0.));
    p.frame();
    for dy in [-5. / 12., -1., -5. / 12.] {
        t += 8.;
        let delta = pending.classify_lines(0., dy, counts, t);
        assert!(
            matches!(delta, pending::Delta::FineLines { .. }),
            "mid-swipe touchpad tick {dy} must stay FineLines: {delta:?}"
        );
        pending.accept(
            &mut p,
            pending::Report {
                at_ms: t,
                position: (200., 450.),
                delta,
                modifiers: Default::default(),
                buttons: 0,
                phase: 1,
            },
            true,
            |p| deadline(p, None),
            |_, _| panic!("compatible touchpad ticks must coalesce across -1.0 frame"),
        );
    }
    let run = pending.take().unwrap();
    deliver(&mut p, run, |p, r| dispatch_lines(p, r.position, r.delta));
    assert!((p.scroll_of(pager).1 - 88.).abs() < 0.01);
    t += 100.;
    p.advance(t);
    p.frame();
    assert_eq!(p.scroll_of(pager).1, 0.);

    // Same pattern past proximity's 1/3 threshold (100 pt):
    // 1.5/12 (6 pt) + 1.0 (48 pt) + 1.0 (48 pt) + 1.0 (48 pt) = 150 pt on a
    // 300-tall proximity scroller stays free at 150 instead of springing to 0.
    p.scroll_to(near, (0., 0.));
    p.frame();
    for dy in [-0.125, -1., -1., -1.] {
        t += 8.;
        let delta = pending.classify_lines(0., dy, counts, t);
        assert!(matches!(delta, pending::Delta::FineLines { .. }));
        p.advance(t);
        dispatch_lines(&mut p, (200., 150.), delta);
    }
    assert_eq!(p.scroll_of(near).1, 150.);
    t += 100.;
    p.advance(t);
    p.frame();
    assert_eq!(p.scroll_of(near).1, 150.);

    // A physical mouse wheel arriving right after a touchpad run (< 100 ms)
    // is identified by its raw mouse event and jumps one page immediately.
    p.scroll_to(pager, (0., 0.));
    p.frame();
    t += 8.;
    pending.record_raw_mouse_wheel(0., -1., t);
    let delta = pending.classify_lines(0., -1., counts, t);
    assert!(matches!(delta, pending::Delta::Lines { .. }));
    p.advance(t);
    dispatch_lines(&mut p, (200., 450.), delta);
    assert_eq!(p.scroll_of(pager).1, 300.);
}

#[test]
fn raw_source_buffer_bounds_eviction_and_snap_stop_always() {
    let mut pending = pending::Pending::default();
    let counts = [3, 3];
    // Non-finite and zero raw events are ignored; overflow keeps newest 16.
    pending.record_raw_mouse_wheel(f32::NAN, -0.25, 10.);
    pending.record_raw_mouse_wheel(0., 0., 10.);
    for i in 1..=20 {
        pending.record_raw_mouse_wheel(0., -(i as f32) / 16., 10. + i as f64);
    }
    // Entry 1 (-1/16) was evicted; entry 20 (-20/16) matches.
    assert!(matches!(
        pending.classify_lines(0., -1. / 16., counts, 31.),
        pending::Delta::FineLines { .. }
    ));
    assert!(matches!(
        pending.classify_lines(0., -20. / 16., counts, 31.),
        pending::Delta::Lines { .. }
    ));
    // Stale raw entry (> 100 ms old) no longer matches.
    pending.record_raw_mouse_wheel(0., -0.25, 50.);
    assert!(matches!(
        pending.classify_lines(0., -0.25, counts, 150.),
        pending::Delta::FineLines { .. }
    ));

    // scroll-snap-stop="always" holds a large mouse notch at page 1 (300),
    // and touchpad runs still settle smoothly without skipping pages on short swipes.
    let (mut p, _, _, always) = boot_snappers();
    let mut t = p.host().now();
    t += 10.;
    p.advance(t);
    // 10-line mouse notch (480 pt -> past midpoint to page 2 at 600) stops at page 1 (always).
    dispatch_lines(
        &mut p,
        (200., 750.),
        pending::Delta::lines(0., -10., counts),
    );
    p.frame();
    assert_eq!(p.scroll_of(always).1, 300.);

    // Short touchpad swipe from 0 (180 pt, 45 x 4 pt ticks) lands on page 1 (300).
    p.scroll_to(always, (0., 0.));
    p.frame();
    for _ in 0..45 {
        t += 8.;
        p.advance(t);
        dispatch_lines(
            &mut p,
            (200., 750.),
            pending::Delta::lines(0., -1. / 12., counts),
        );
    }
    assert_eq!(p.scroll_of(always).1, 180.);
    t += 100.;
    p.advance(t);
    p.frame();
    assert_eq!(p.scroll_of(always).1, 300.);
}

#[cfg(windows)]
#[test]
fn windows_preferences_and_dispatch_classify_touchpad_vs_high_res_mouse_wheel() {
    let counts = preferences();
    let step = (counts[1] as f32 * LINE).min(300.);
    if counts[1] == 0 || step >= 120. {
        return;
    }
    let (mut p, near, pager, _) = boot_snappers();
    let mut pending = pending::Pending::default();
    let mut t = p.host().now();

    // Precision touchpad fractional + mid-swipe exact -1.0 line via dispatch():
    // 0.25 + 1.0 + 0.25 = 1.5 notches (< 150 midpoint) -> springs back to 0 on mandatory.
    for dy in [-0.25, -1., -0.25] {
        t += 8.;
        let delta = pending.classify_lines(0., dy, counts, t);
        p.advance(t);
        dispatch(&mut p, (200., 450.), delta, 1.);
    }
    assert!((p.scroll_of(pager).1 - 1.5 * step).abs() < 0.05);
    t += 100.;
    p.advance(t);
    assert_eq!(p.scroll_of(pager).1, 0.);

    // Proximity scroller moves freely past 1/3 port (100 pt) on fine ticks.
    let ticks = (150. / (step / 12.)).round() as usize;
    for _ in 0..ticks {
        t += 8.;
        let delta = pending.classify_lines(0., -1. / 12., counts, t);
        p.advance(t);
        dispatch(&mut p, (200., 150.), delta, 1.);
    }
    t += 100.;
    p.advance(t);
    assert!((p.scroll_of(near).1 - ticks as f32 * (step / 12.)).abs() < 0.5);

    // High-resolution mouse wheel (RIM_TYPEMOUSE raw event) via dispatch() advances mandatory.
    t += 8.;
    pending.record_raw_mouse_wheel(0., -0.25, t);
    let delta = pending.classify_lines(0., -0.25, counts, t);
    p.advance(t);
    dispatch(&mut p, (200., 450.), delta, 1.);
    t += 100.;
    p.advance(t);
    assert_eq!(p.scroll_of(pager).1, 300.);
}
