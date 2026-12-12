//! A deep window ([`CollectionFill::deep`], the Mac's): two viewports kept
//! each side, and at rest what its travel built ahead, within
//! [`far_viewports`]. 32-point rows in a 320-point port unless a test says
//! otherwise.
use super::*;

fn deep(velocity: f64) -> CollectionFill {
    CollectionFill {
        velocity,
        deep: true,
        ..Default::default()
    }
}

/// The first and last rows mounted.
fn ends(h: &Harness) -> (usize, usize) {
    let rows = h.snapshot().rows;
    (rows[0].index, rows[rows.len() - 1].index)
}

/// A deep list flung to 3,840 (rows 120 to 129 show) at 1,600 pt/s: its
/// lead built ahead. The last row it built.
fn flung() -> (Harness, usize) {
    let mut h = Harness::new(1_000, false, false);
    h.send(h.feedback(3200.0));
    h.send_filled(h.feedback(3840.0), deep(1_600.0));
    let built = ends(&h).1;
    (h, built)
}

/// A report at rest where the port already is, filled with `fill`.
fn rest(h: &mut Harness, fill: CollectionFill) {
    let mut rest = h.feedback(3840.0);
    rest.scroll_sequence += 1;
    h.send_filled(rest, fill);
}

/// A report from a host that rebinds rows (`Runner::set_row_reuse`), which
/// lets the list hold rows past its window.
fn send_reusing(h: &mut Harness, f: CollectionFeedback, fill: CollectionFill) {
    let mut u = Update::new(env(&h.plan, &h.slots), &h.sites, &mut h.ids);
    u.reuse = true;
    h.tree.update_collection(&mut u, f, fill).unwrap();
    h.batch += 1;
    h.kernel.apply(0, h.batch, &u.ops).unwrap();
}

/// A deep window keeps two viewports behind its travel and on each side at
/// rest, where a window keeps one; the side it travels toward leads as far
/// either way.
#[test]
fn a_deep_window_keeps_two_viewports_behind_its_travel_and_at_rest() {
    let rows = |deep: bool, velocity: f64| {
        let mut h = Harness::new(1_000, false, false);
        h.send(h.feedback(3200.0));
        h.send_filled(
            h.feedback(3840.0),
            CollectionFill {
                velocity,
                deep,
                ..Default::default()
            },
        );
        ends(&h)
    };
    let (first, last) = rows(false, 1_600.0);
    let (deep_first, deep_last) = rows(true, 1_600.0);
    assert!((109..=110).contains(&first), "a viewport behind: {first}");
    assert!((99..=100).contains(&deep_first), "two: {deep_first}");
    assert_eq!(deep_last, last, "the same ahead");
    // At rest, ten rows (a viewport) more each side.
    let (rest_first, rest_last) = rows(false, 0.0);
    let (deep_rest_first, deep_rest_last) = rows(true, 0.0);
    assert!(
        (10..=11).contains(&(rest_first - deep_rest_first)),
        "{deep_rest_first} {rest_first}"
    );
    assert!(
        (10..=11).contains(&(deep_rest_last - rest_last)),
        "{deep_rest_last} {rest_last}"
    );
}

/// At rest a deep window's slices keep what its travel built ahead, within
/// [`far_viewports`]: retired there, the next scroll's lead built it again
/// in its first frames. A window that is not deep retires it slice by slice.
#[test]
fn a_deep_window_at_rest_keeps_what_its_travel_built_ahead() {
    let slice = |deep: bool| CollectionFill {
        limit: Some(4),
        deep,
        ..Default::default()
    };
    let (mut h, built) = flung();
    rest(&mut h, slice(true));
    // What it keeps is its own, not a slice owed: a list pending never
    // completes a `scrollIntoView` that landed.
    assert!(
        !h.collection().pending,
        "a deep window at rest owes nothing"
    );
    for _ in 0..3 {
        rest(&mut h, slice(true));
    }
    assert_eq!(ends(&h).1, built, "the deep window keeps row {built}");
    let mut h = Harness::new(1_000, false, false);
    h.send(h.feedback(3200.0));
    let moving = CollectionFill {
        velocity: 1_600.0,
        ..Default::default()
    };
    h.send_filled(h.feedback(3840.0), moving);
    let built = ends(&h).1;
    for _ in 0..4 {
        rest(&mut h, slice(false));
    }
    let kept = ends(&h).1;
    assert!(
        kept < built,
        "a window retires past its rest reach: {kept} of {built}"
    );
}

/// A build that lands after the travel stopped leaves a retire-only report
/// at rest (the Mac's asynchronous fill): it keeps what a rest slice keeps.
#[test]
fn a_deep_window_s_retire_only_report_at_rest_keeps_what_travel_built() {
    let (mut h, built) = flung();
    rest(
        &mut h,
        CollectionFill {
            limit: Some(4),
            no_build: true,
            ..deep(0.0)
        },
    );
    assert_eq!(ends(&h).1, built);
    assert!(!h.collection().pending);
}

/// The runner's own realizations keep the window the last report asked
/// for, and what its rest slices kept past it: a data update, new
/// estimates or a request otherwise retired those rows, and the next
/// report built them again.
#[test]
fn the_runner_s_own_realizations_keep_a_deep_window() {
    let settled = || {
        let (mut h, built) = flung();
        rest(
            &mut h,
            CollectionFill {
                limit: Some(4),
                ..deep(0.0)
            },
        );
        let before = ends(&h);
        assert_eq!(before.1, built);
        (h, before)
    };
    // An append far below.
    let (mut h, before) = settled();
    h.slots[0] = values(1_001);
    h.update().unwrap();
    assert_eq!(ends(&h), before, "an append");
    // A new estimate.
    let (mut h, before) = settled();
    let mut u = Update::new(env(&h.plan, &h.slots), &h.sites, &mut h.ids);
    let Child::Node(root) = &mut h.tree.children[0] else {
        panic!()
    };
    let list = root.collection_mut().unwrap();
    list.resize(&mut u, &[], Some(&Value::Number(40.0)), None)
        .unwrap();
    assert_eq!(ends(&h), before, "a new estimate");
    // A request for a row that shows a viewport on.
    let (mut h, before) = settled();
    let mut u = Update::new(env(&h.plan, &h.slots), &h.sites, &mut h.ids);
    let Child::Node(root) = &mut h.tree.children[0] else {
        panic!()
    };
    let list = root.collection_mut().unwrap();
    list.begin_into_view(&mut u, &[], "n:130", Align::Start, false, None)
        .unwrap();
    assert_eq!(list.correction.unwrap().offset, 4160.0);
    assert_eq!(ends(&h).0, before.0, "a request");
}

/// A report the window already holds records whether it is deep: the
/// runner's next realization keeps the window it asked for.
#[test]
fn a_report_inside_the_window_records_its_depth() {
    // Twenty rows, every one in a window at the top either way.
    let mut h = Harness::new(20, false, false);
    h.send(h.feedback(0.0));
    let walks = h.tree.collection_walks;
    h.send_filled(h.feedback(0.0), deep(0.0));
    assert_eq!(h.tree.collection_walks, walks, "travel inside the window");
    h.slots[0] = values(60);
    h.update().unwrap();
    assert!(ends(&h).1 >= 29, "two viewports past what shows");
}

/// A deep window keeps what is past it only at rest: a moving list's
/// retire-only report retires its outgoing rows as any window's does.
#[test]
fn a_deep_window_s_moving_retire_only_report_retires() {
    let (mut h, _) = flung();
    let before = ends(&h).0;
    let retire = CollectionFill {
        limit: Some(4),
        no_build: true,
        ..deep(1_600.0)
    };
    h.send_filled(h.feedback(4160.0), retire);
    let after = ends(&h).0;
    assert!(
        after > before,
        "outgoing rows retire while moving: {before} then {after}"
    );
}

/// Rows of 125 points in a 100-point port, travel in a reusing list: seven
/// reports of 90 points moving, then three of 20 at rest, inside a row.
/// `each` sees every report, and how many full passes it took.
fn tall_travel(deep: bool, mut each: impl FnMut(&Harness, usize, f64, usize)) {
    let mut h = Harness::new(200, false, false);
    let port = 100.0;
    let report = |h: &Harness, top: f64| {
        let mut f = h.feedback(top);
        f.port_main = port;
        f.measurements = (h.snapshot().rows.iter())
            .map(|r| RowMeasurement {
                view: r.view,
                epoch: r.epoch,
                size: 125.0,
            })
            .collect();
        f
    };
    for _ in 0..4 {
        let f = report(&h, 0.0);
        send_reusing(
            &mut h,
            f,
            CollectionFill {
                deep,
                ..Default::default()
            },
        );
    }
    let mut top = 0.0;
    for step in 0..40 {
        let moving = step % 10 < 7;
        top += if moving { 90.0 } else { 20.0 };
        let fill = CollectionFill {
            velocity: if moving { 3_600.0 } else { 0.0 },
            limit: Some(2),
            deep,
            ..Default::default()
        };
        let f = report(&h, top);
        let walks = h.tree.collection_walks;
        send_reusing(&mut h, f, fill);
        each(&h, step, top, h.tree.collection_walks - walks);
    }
}

/// No row stays mounted past [`far_viewports`] of what shows, on the full
/// pass or the one that finds the window already mounted: with rows taller
/// than the port, a move inside a row keeps the window's rows, and the rows
/// a list held past it were kept however far behind they had fallen.
#[test]
fn a_deep_window_holds_no_row_past_its_reach_among_tall_rows() {
    tall_travel(true, |h, step, top, _| {
        let c = h.collection();
        for m in &c.mounted {
            let d = c.distance(m.position, top, top + 100.0).1;
            assert!(
                d <= 300.5,
                "step {step} at {top}: row {} is {d} pt from what shows",
                m.position
            );
        }
    });
}

/// That bound is a deep window's: a window that is not deep moves inside a
/// tall row without a full pass, wherever its held rows are.
#[test]
fn a_window_that_is_not_deep_moves_inside_a_tall_row_without_a_full_pass() {
    tall_travel(false, |_, step, top, walks| {
        if step % 10 >= 7 {
            assert_eq!(walks, 0, "step {step} at {top}");
        }
    });
}

/// A row the list keeps mounted (`keep-mounted`) stays wherever it is: far
/// behind a deep window, it leaves travel inside the window on the path
/// that finds the window already mounted.
#[test]
fn a_kept_row_far_behind_a_deep_window_leaves_travel_on_the_fast_path() {
    let mut h = Harness::new(1_000, false, false);
    let Child::Node(root) = &mut h.tree.children[0] else {
        panic!()
    };
    let list = root.collection_mut().unwrap();
    list.keep_mounted(Some(&Value::list(vec![Value::Number(0.0)])));
    // At 3,850 the window reaches rows 100 to 150, and moves of a few points
    // need no other.
    for top in [0.0, 3850.0] {
        let f = h.feedback(top);
        send_reusing(&mut h, f, deep(0.0));
    }
    assert_eq!(ends(&h).0, 0, "row 0 is kept");
    let walks = h.tree.collection_walks;
    for n in 1..10 {
        let f = h.feedback(3850.0 + f64::from(n));
        send_reusing(&mut h, f, deep(0.0));
    }
    assert_eq!(h.tree.collection_walks, walks);
    assert_eq!(ends(&h).0, 0, "row 0 is still kept");
}

/// A moving reader stays on the same visible keys when a new page reuses
/// the second half of the old one. New overscan belongs to the host's pump.
#[test]
fn a_deep_scroll_rebase_lands_visible_and_pinned_rows_before_new_overscan() {
    for (deep, reading, sliced) in [
        (true, true, true),
        (true, false, false),
        (false, true, false),
    ] {
        let mut h = Harness::new(200, false, false);
        let resting = CollectionFill {
            deep,
            ..Default::default()
        };
        h.send_filled(h.feedback(3200.0), resting);
        let pin = h
            .snapshot()
            .rows
            .into_iter()
            .find(|row| row.index == 105)
            .unwrap()
            .root;
        let mut later = h.feedback(5890.0);
        later.focus_view = Some(pin);
        h.send_filled(later, resting);

        let mut measured = h.feedback(5890.0);
        measured.focus_view = Some(pin);
        let old = h.snapshot();
        measured.measurements = old
            .rows
            .iter()
            .map(|row| RowMeasurement {
                view: row.view,
                epoch: row.epoch,
                size: 32.0,
            })
            .collect();
        let reading = CollectionFill {
            scrolling: reading,
            ..resting
        };
        h.send_filled(measured, reading);
        assert!(h.collection().live);

        h.slots[0] = Value::list((100..300).map(|i| Value::Number(f64::from(i))).collect());
        h.update().unwrap();
        let new = h.snapshot();
        let correction = new.correction.unwrap();
        assert_eq!((correction.from, correction.offset), (Some(5890.0), 2690.0));
        assert_eq!(new.pending, sliced);
        let row = |index| new.rows.iter().find(|row| row.index == index);
        assert_eq!(
            row(5).unwrap().root,
            pin,
            "the offscreen focus pin stays mounted"
        );
        for index in 84..=94 {
            let prior = old
                .rows
                .iter()
                .find(|row| row.index == index + 100)
                .unwrap();
            assert_eq!(row(index).unwrap().view, prior.view, "visible key {index}");
        }
        let retained = old.rows.iter().find(|row| row.index == 198).unwrap();
        assert_eq!(
            row(98).unwrap().view,
            retained.view,
            "mounted overscan stays"
        );
        assert_eq!(row(100).is_none(), sliced, "only absent overscan waits");
        if !sliced {
            continue;
        }

        let mut slice = h.feedback(2690.0);
        slice.focus_view = Some(pin);
        h.send_filled(
            slice,
            CollectionFill {
                limit: Some(2),
                ..reading
            },
        );
        let next = h.snapshot();
        assert!(next.pending);
        assert_eq!(
            next.rows.iter().filter(|row| row.index >= 100).count(),
            2,
            "the first budgeted host slice adds two offscreen rows",
        );
        let mut rest = h.feedback(2690.0);
        rest.focus_view = Some(pin);
        h.send_filled(rest, resting);
        let complete = h.snapshot();
        assert!(!complete.pending);
        assert!(complete.rows.iter().any(|row| row.index == 110));
    }
}

/// Unchanged surviving keyed rows keep their measured heights, epochs, and a
/// valid built window across both equal-length sliding-window shifts
/// (`rekey_full`) and length-changing prepends (`rekey_shared`). Only a
/// surviving row whose item changed or a newly entered row becomes unmeasured.
#[test]
fn keyed_shifts_preserve_measurements_for_unchanged_survivors() {
    let mut h = Harness::new(200, false, false);
    let reading = CollectionFill {
        deep: true,
        scrolling: true,
        ..Default::default()
    };
    h.send_filled(
        h.feedback(5890.0),
        CollectionFill {
            deep: true,
            ..Default::default()
        },
    );
    let before = h.snapshot();
    let mut measured = h.feedback(5890.0);
    measured.measurements = before
        .rows
        .iter()
        .map(|row| RowMeasurement {
            view: row.view,
            epoch: row.epoch,
            size: 32.0,
        })
        .collect();
    h.send_filled(measured, reading);
    assert!(h.collection().live);
    let settled = h.snapshot();
    assert!(settled.rows.iter().all(|row| row.measured));

    // Equal-length 100-row sliding-window shift (`rekey_full`).
    h.slots[0] = Value::list((100..300).map(|i| Value::Number(f64::from(i))).collect());
    h.update().unwrap();
    let shifted = h.snapshot();
    assert!(
        shifted.window.is_some(),
        "unchanged surviving measurements keep a valid built window on the rebase snapshot"
    );
    for row in &shifted.rows {
        let prior = settled
            .rows
            .iter()
            .find(|old| old.index == row.index + 100)
            .expect("surviving shifted row");
        assert_eq!(row.view, prior.view);
        assert!(
            row.measured,
            "unchanged survivor {} stays measured",
            row.index
        );
        assert_eq!(
            row.epoch, prior.epoch,
            "unchanged survivor {} keeps epoch",
            row.index
        );
        assert_eq!(row.size, 32.0);
    }

    // First offscreen fill slice mounts newly entered rows as unmeasured.
    h.send_filled(
        h.feedback(shifted.correction.unwrap().offset),
        CollectionFill {
            limit: Some(2),
            ..reading
        },
    );
    let filled = h.snapshot();
    let new_rows: Vec<_> = filled
        .rows
        .iter()
        .filter(|row| !shifted.rows.iter().any(|s| s.view == row.view))
        .collect();
    assert_eq!(new_rows.len(), 2);
    assert!(new_rows.iter().all(|row| !row.measured));

    // Measure the two newly mounted rows, then verify a length-changing prepend
    // (`rekey_shared`) keeps all unchanged survivors measured and keeps `window`.
    let mut measure_new = h.feedback(shifted.correction.unwrap().offset);
    measure_new.measurements = new_rows
        .iter()
        .map(|row| RowMeasurement {
            view: row.view,
            epoch: row.epoch,
            size: 32.0,
        })
        .collect();
    h.send_filled(
        measure_new,
        CollectionFill {
            limit: Some(0),
            ..reading
        },
    );
    let mut prepended: Vec<Value> = (80..100).map(|i| Value::Number(f64::from(i))).collect();
    prepended.extend((100..300).map(|i| Value::Number(f64::from(i))));
    h.slots[0] = Value::list(prepended);
    h.update().unwrap();
    let after_prepend = h.snapshot();
    assert!(after_prepend.window.is_some());
    for row in &shifted.rows {
        let now = after_prepend
            .rows
            .iter()
            .find(|r| r.view == row.view)
            .expect("prepended survivor");
        assert_eq!(now.index, row.index + 20);
        assert!(now.measured, "unchanged prepended survivor stays measured");
        assert_eq!(now.epoch, row.epoch);
    }
}

/// When a row body reads its index (`reads_position()`), moving surviving rows
/// to new indices invalidates their measurements so positional sizing updates.
#[test]
fn positional_body_invalidates_moved_survivors_on_keyed_shift() {
    let mut h = Harness::new(200, false, false);
    std::sync::Arc::get_mut(&mut h.sites.data)
        .unwrap()
        .deps
        .bodies
        .set_opaque(0);
    assert!(h.sites.data.deps.bodies[0].reads_position());
    let resting = CollectionFill {
        deep: true,
        ..Default::default()
    };
    h.send_filled(h.feedback(4320.0), resting);
    let before = h.snapshot();
    let mut measured = h.feedback(4320.0);
    measured.measurements = before
        .rows
        .iter()
        .map(|row| RowMeasurement {
            view: row.view,
            epoch: row.epoch,
            size: 36.0,
        })
        .collect();
    h.send_filled(measured, resting);
    let settled = h.snapshot();
    assert!(settled.rows.iter().all(|row| row.measured));

    h.slots[0] = Value::list((100..300).map(|i| Value::Number(f64::from(i))).collect());
    h.update().unwrap();
    let shifted = h.snapshot();
    for row in &shifted.rows {
        if let Some(prior) = settled.rows.iter().find(|old| old.view == row.view) {
            assert!(
                !row.measured,
                "moved survivor {} must re-measure when body reads position",
                row.index
            );
            assert!(row.epoch > prior.epoch);
        }
    }
}
