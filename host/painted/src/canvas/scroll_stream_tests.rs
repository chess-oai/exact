use super::*;

#[test]
fn a_scrolls_direct_child_background_keeps_the_device_scale() {
    use crate::presenter::{PainterChoice, Presenter};

    let source = r##"component App
  view
    main width="100%" height="100%" box-sizing="border-box" display="flex" flex-direction="column" gap=16 padding=16 color="#f5f4ef"
      column testId="outside" background-color="#2a2a2a" border-radius=16 padding=16
        text "Outside scroll"
        text "Second line"
      scroll flex-shrink=0 height=120
        column testId="direct" background-color="#123456" border-radius=16 padding=16
          text "Scroll's direct child"
          text "Second line"
      scroll flex=1 min-height=0
        column gap=16
          column testId="nested" background-color="#2a2a2a" border-radius=16 padding=16
            text "Nested inside scroll"
            text "Second line"
"##;
    for scale in [1., 2.625] {
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(source),
            (),
            (411., 500.),
            scale,
            std::path::PathBuf::new(),
            PainterChoice::Canvas,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
        let mut at = 0;
        let mut matrix = [1., 0., 0., 1., 0., 0.];
        let mut found = false;
        while at < ops.len() {
            match ops[at] {
                GROUP_BEGIN => matrix = [1., 0., 0., 1., 0., 0.],
                MATRIX => matrix = std::array::from_fn(|i| f32::from_bits(ops[at + 1 + i])),
                RRECT if ops[at + 1] == 0xff123456 => {
                    assert_eq!(
                        (matrix[0], matrix[3]),
                        (scale, scale),
                        "direct child's background"
                    );
                    found = true;
                }
                _ => (),
            }
            at = end(&ops, at).expect("valid Canvas stream");
        }
        assert!(
            found,
            "the direct child's background is in its scroll group"
        );
    }
}

#[test]
fn scroll_groups_establish_their_own_matrix_and_leave_the_outer_drawing_independent() {
    for scale in [1., 2.625] {
        let mut r = Recorder::new();
        r.begin(411., 500., scale);
        let outer = Transform::from_translate(16., 102.);
        let inner = Transform::from_translate(16., 118.);
        let shape = Shape::new((0., 0., 379., 70.), [16.; 4]);
        r.push_clip(&Shape::rect((0., 0., 379., 120.)), outer);
        r.group_begin(7, (0., 0.));
        let start = r.ops.len();
        r.fill(&shape, [42, 42, 42, 255], outer);
        assert_eq!(
            r.ops[start], MATRIX,
            "scale {scale}: group's first background"
        );
        let matrix: Vec<_> = r.ops[start + 1..start + 7]
            .iter()
            .map(|v| f32::from_bits(*v))
            .collect();
        assert_eq!(matrix, [scale, 0., 0., scale, 16. * scale, 102. * scale]);
        r.fill(&shape, [20, 30, 40, 255], inner);
        r.group_end();
        let after = r.ops.len();
        r.fill(&shape, [20, 30, 40, 255], inner);
        assert_eq!(
            r.ops[after], MATRIX,
            "scale {scale}: drawing after the group"
        );
        r.pop_clip();
    }
}

#[test]
fn a_paint_says_where_it_drew_each_scroller_s_rows() {
    let decode = |groups: &[(ViewId, (f32, f32))]| -> Vec<(i32, f32, f32)> {
        super::super::scroll::encode_groups(groups)
            .unwrap_or_default()
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| {
                (
                    c[0],
                    f32::from_bits(c[1] as u32),
                    f32::from_bits(c[2] as u32),
                )
            })
            .collect()
    };
    reader_replaced();
    let mut r = Recorder::new();
    // Recording 1 paints group 7 at (0, 0) with an unsplittable op so a second recording queues it.
    r.begin(400., 600., 2.);
    r.group_begin(7, (0., 0.));
    r.group_end();
    r.ops.push(99);
    r.finish_stream().unwrap();

    // Recording 2 paints group 7 at (0, 100) and group 9 at (40.5, 0) before recording 1 is taken.
    r.begin(400., 600., 2.);
    r.group_begin(7, (0., 100.));
    r.group_end();
    r.group_begin(9, (40.5, 0.));
    r.group_end();
    r.finish_stream().unwrap();

    // The first delivered stream carries its own captured offsets (0), not the newer paint's (100).
    let first = after_turn(take_finished()).expect("queued first paint");
    assert_eq!(decode(&first.groups), vec![(7, 0., 0.)]);
    let second = next_stream().expect("second paint");
    assert_eq!(decode(&second.groups), vec![(7, 0., 100.), (9, 40.5, 0.)]);
    assert!(next_stream().is_none());

    // A paint with no groups delivers no group offsets.
    r.begin(400., 600., 2.);
    r.finish_stream().unwrap();
    let empty = take_finished().expect("empty paint");
    assert_eq!(super::super::scroll::encode_groups(&empty.groups), None);

    // A Presenter paint of a claimed scroller keeps displaced GROUPS for drawn pixels while
    // storing the exact logical offset on the finished Stream (no claim round-trip error).
    use crate::presenter::{PainterChoice, Presenter};
    let source = r##"component App
  view
    scroll testId="list" width=300 height=200
      column
        column height=120 background-color="#112233"
          text "A"
        column height=400 background-color="#223344"
          text "B"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let list_key = p.host().kernel().find_by_test_id("list")[0];
    let list = p.host().kernel().node_by_key(list_key).unwrap().id;
    assert!(p.set_scroll_claim(list, Some(([20., 0., 0., 0.], [50., 0., 0., 0.]))));
    p.frame();
    let finished = take_finished().expect("claimed paint");
    let drawn = super::super::GROUPS.with(|g| g.borrow().clone());
    assert_eq!(drawn, vec![(list, (0., -30.))]);
    assert_eq!(finished.groups, vec![(list, (0., 0.))]);
}

#[test]
fn reader_only_shift_refuses_sub_pixel_move_of_unplaced_group() {
    use std::collections::BTreeMap;
    let before = BTreeMap::from([(7u32, (0., 100.))]);
    let now = BTreeMap::from([(7u32, (0., 100.125))]);
    let groups = [(7u32, (0., 100.))];
    // At 2x both 100.0 and 100.125 map to pixel 200 (0 px shift), yet an unplaced group cannot be skipped.
    assert!(
        super::super::scroll::shift_groups(&before, &before, &now, &groups, 2., |_| false)
            .is_none()
    );
    // When the reader places the group, the sub-pixel move can stay reader-only.
    assert!(
        super::super::scroll::shift_groups(&before, &before, &now, &groups, 2., |_| true).is_some()
    );
}

#[test]
fn reader_only_shift_checks_last_delivered_offset_not_last_paint() {
    use crate::presenter::{PainterChoice, Presenter};

    let source = r##"component App
  view
    column width=200 height=200
      scroll testId="a" width=200 height=100
        box width=200 height=600 background-color="#112233"
      scroll testId="b" width=200 height=100 scrollTop=100
        box width=200 height=600 background-color="#223344"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (200., 200.),
        2.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let frame = p.display_frame().unwrap();
    assert!(p.display_complete(&frame));
    FINISHED.with(|f| f.borrow_mut().take());
    let key_id = |name: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (a, b) = (key_id("a"), key_id("b"));
    let mut painted = scroll::Painted::capture(&p).expect("painted snapshot");
    // Reader tracks only A, not B.
    p.reader_under(20., 20., 2.);
    p.reader_scrollers(&painted.groups, 2.).unwrap();
    assert!(p.reader_places_group(a, 2.));
    assert!(!p.reader_places_group(b, 2.));

    // Deliver a SHIFT moving unowned B sub-pixel from 100 to 100.125 at 2x (0 px delta).
    p.scroll_to(b, (0., 100.125)).unwrap();
    assert!(painted.shift(&mut p, None, 2., false).is_some());

    // While B stays at 100.125, a reader scroll of A can still skip (B already stands at 100.125).
    assert_eq!(p.reader_scrolled(a, (0., 10.), 0), Some((0., 10.)));
    assert!(painted.shift(&mut p, None, 2., true).is_some());

    // Returning B back to its painted offset 100 during a reader scroll of A must NOT skip,
    // because the reader last received B at 100.125.
    p.scroll_to(b, (0., 100.)).unwrap();
    assert_eq!(p.reader_scrolled(a, (0., 10.), 0), Some((0., 10.)));
    assert!(
        painted.shift(&mut p, None, 2., true).is_none(),
        "returning unowned B from shifted 100.125 to painted 100 must not skip publication"
    );
}

#[test]
fn queued_recordings_pair_painted_pixel_basis_and_scale_with_scroller_statements() {
    use crate::presenter::{PainterChoice, Presenter};
    reader_replaced();

    let source = r##"component App
  view
    scroll testId="list" width=300 height=200
      column
        column height=120 background-color="#112233"
          text "A"
        column height=600 background-color="#223344"
          text "B"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 200.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let list_key = p.host().kernel().find_by_test_id("list")[0];
    let list = p.host().kernel().node_by_key(list_key).unwrap().id;
    let f = |w: i32| f32::from_bits(w as u32);

    // Queue Paint 1 at offset 0 (1x), then scroll to 100 and queue Paint 2 at offset 100 (1x).
    p.frame();
    let first = take_finished().expect("first paint");
    keep(Some(first));
    assert!(p.scroll_by(list, 100.));
    p.frame();
    let second = take_finished().expect("second paint");
    keep(Some(second));

    // Deliver Paint 1: Native.painted() reports 0, and Native.driven() pairs at=100 with Paint 1's painted=0.
    let mut delivered = super::super::present::Delivered::default();
    let s1 = next_stream().expect("queued first");
    delivered.accept(s1.groups, s1.painted_basis, s1.visit);
    assert_eq!(delivered.groups, vec![(list, (0., 0.))]);
    assert_eq!(delivered.drawn, vec![(list, (0., 0.))]);
    assert_eq!(delivered.scale, Some(1.));
    let d1 = p
        .reader_driven(list, &delivered.drawn, delivered.scale.unwrap())
        .expect("driven 1");
    assert_eq!((f(d1[1]), f(d1[2])), (100., 0.));

    // Deliver Paint 2: painted pixel advances to 100, matching at=100.
    let s2 = next_stream().expect("queued second");
    delivered.accept(s2.groups, s2.painted_basis, s2.visit);
    assert_eq!(delivered.groups, vec![(list, (0., 100.))]);
    assert_eq!(delivered.drawn, vec![(list, (0., 100.))]);
    let d2 = p
        .reader_driven(list, &delivered.drawn, delivered.scale.unwrap())
        .expect("driven 2");
    assert_eq!((f(d2[1]), f(d2[2])), (100., 100.));
    assert!(next_stream().is_none());

    // Queue a 2x paint at offset 10, then rescale to 3x and paint at offset 100.
    assert!(p.resize_scaled(300., 200., 2.).is_none());
    p.scroll_to(list, (0., 10.)).unwrap();
    p.frame();
    keep(take_finished());
    assert!(p.resize_scaled(300., 200., 3.).is_none());
    p.scroll_to(list, (0., 100.)).unwrap();
    p.frame();
    keep(take_finished());

    // Delivering the queued 2x paint keeps its 2x basis (20 px) and 2x scale until the 3x paint is delivered.
    let s3 = next_stream().expect("queued 2x paint");
    delivered.accept(s3.groups, s3.painted_basis, s3.visit);
    assert_eq!(delivered.scale, Some(2.));
    let d3 = p
        .reader_driven(list, &delivered.drawn, delivered.scale.unwrap())
        .expect("driven 2x");
    assert_eq!((f(d3[1]), f(d3[2])), (100., 20.));

    // A SHIFT stream (painted_basis = None) updates logical groups while preserving the last delivered paint's basis.
    delivered.accept(vec![(list, (0., 10.25))], None, None);
    assert_eq!(delivered.groups, vec![(list, (0., 10.25))]);
    assert_eq!(delivered.drawn, vec![(list, (0., 10.))]);
    assert_eq!(delivered.scale, Some(2.));

    // Delivering the queued 3x paint advances the basis to 3x (300 px).
    let s4 = next_stream().expect("queued 3x paint");
    delivered.accept(s4.groups, s4.painted_basis, s4.visit);
    assert_eq!(delivered.scale, Some(3.));
    let d4 = p
        .reader_driven(list, &delivered.drawn, delivered.scale.unwrap())
        .expect("driven 3x");
    assert_eq!((f(d4[1]), f(d4[2])), (100., 300.));
}

#[test]
fn a_nested_scroller_opens_its_own_group_inside_its_outer_scroller() {
    use crate::presenter::{PainterChoice, Presenter};

    let source = r##"component App
  state count = 0
  action bump
    count = count + 1
  view
    scroll testId="outer" width=360 height=400
      column
        column testId="top" height=120 background-color="#112233"
          text "Header"
        column testId="card" padding=12 background-color="#223344"
          text "Section"
          scroll testId="inner" width=300 height=200
            column
              button testId="r0" press=bump height=80 background-color="#334455"
                text `Row 0: ${count}`
              column testId="r1" height=80 background-color="#445566"
                text "Row 1"
              column testId="r2" height=80 background-color="#556677"
                text "Row 2"
              column testId="r3" height=80 background-color="#667788"
                text "Row 3"
        column testId="bottom" height=240 background-color="#778899"
          text "Footer"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (360., 400.),
        2.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
    let by_test_id = |name: &str| {
        let k = p.host().kernel();
        k.arena()
            .iter_live()
            .map(|s| k.arena().local_id(s))
            .find(|&id| {
                k.node(id)
                    .and_then(|n| n.props.str(exact_kernel::PropId::TestId))
                    == Some(name)
            })
            .expect(name)
    };
    let outer = by_test_id("outer");
    let inner = by_test_id("inner");

    // Verify nested GROUP_BEGIN/GROUP_END in stream and inner rows drawn inside inner's group.
    let mut at = 0;
    let mut stack = Vec::new();
    let mut saw_nested = false;
    let mut inner_rows = 0;
    while at < ops.len() {
        match ops[at] {
            GROUP_BEGIN => {
                let id = ops[at + 1];
                if id == inner && stack.last() == Some(&outer) {
                    saw_nested = true;
                }
                stack.push(id);
            }
            GROUP_END => {
                stack.pop().expect("balanced GROUP_END");
            }
            ROW_DRAW if stack.last() == Some(&inner) => inner_rows += 1,
            _ => (),
        }
        at = end(&ops, at).expect("valid Canvas stream");
    }
    assert!(stack.is_empty(), "every group closed");
    assert!(saw_nested, "inner group nested inside outer group");
    assert!(
        inner_rows >= 4,
        "inner scroller draws its own retained rows: {inner_rows}"
    );

    // Both scrollers are reported as groups with outer's box range containing inner's.
    let groups = p.brush.row_groups();
    let og = groups.iter().find(|g| g.0 == outer).expect("outer group");
    let ig = groups.iter().find(|g| g.0 == inner).expect("inner group");
    assert!(
        og.1 <= ig.1 && ig.2 <= og.2,
        "outer {og:?} contains inner {ig:?}"
    );

    // Both scrollers expose `node = true` so the Android reader translates each directly.
    let under = p.scrollers_at(100., 220.);
    assert!(
        under.chain.iter().any(|s| s.id == inner && s.node),
        "inner scroller has node=true: {:?}",
        under.chain
    );
    assert!(
        under.chain.iter().any(|s| s.id == outer && s.node),
        "outer scroller has node=true: {:?}",
        under.chain
    );

    // Scrolling the inner list can move via SHIFT without repainting the outer scroller.
    let mut painted = scroll::Painted::capture(&p).expect("painted snapshot");
    assert!(p.scroll_by(inner, 40.));
    let shift = painted
        .shift(&mut p, None, 2., false)
        .expect("move-only shift");
    assert_eq!(shift[0], SHIFT);
    assert_eq!(shift[1], 2);
}

#[test]
fn offscreen_nested_scroller_records_its_background_and_rows_for_outer_shift() {
    // Inner scroller starts completely below the outer viewport (y=400 > height=240).
    // Its own background and its rows must still record inside outer's group so shifting
    // outer into view reveals them without a blank frame.
    let src = r##"component App
  state items = ["a", "b", "c", "d"]
  view
    scroll testId="outer" width=240 height=240
      column width=240 gap=0
        box width=240 height=400 background-color="#eeeeee"
        scroll testId="inner" width=240 height=160 background-color="#336699"
          column width=240 gap=4
            for x in items key=x
              box width=240 height=50 background-color="#ff0000"
                text x
"##;
    use crate::presenter::{PainterChoice, Presenter};
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(src),
        (),
        (240., 240.),
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
    let by_test_id = |name: &str| {
        let k = p.host().kernel();
        k.arena()
            .iter_live()
            .map(|s| k.arena().local_id(s))
            .find(|&id| {
                k.node(id)
                    .and_then(|n| n.props.str(exact_kernel::PropId::TestId))
                    == Some(name)
            })
            .expect(name)
    };
    let outer = by_test_id("outer");
    let inner = by_test_id("inner");

    let mut at = 0;
    let mut stack = Vec::new();
    let mut outer_fills = 0;
    let mut inner_rows = 0;
    while at < ops.len() {
        match ops[at] {
            GROUP_BEGIN => stack.push(ops[at + 1]),
            GROUP_END => {
                stack.pop().expect("balanced GROUP_END");
            }
            2 if stack.last() == Some(&outer) => outer_fills += 1,
            ROW_DRAW if stack.last() == Some(&inner) => inner_rows += 1,
            _ => (),
        }
        at = end(&ops, at).expect("valid Canvas stream");
    }
    assert!(
        outer_fills >= 1,
        "offscreen inner container background inside outer group must not be culled: {outer_fills}"
    );
    assert_eq!(
        inner_rows, 4,
        "offscreen inner scroller must still record all rows for outer SHIFT: {inner_rows}"
    );
}

/// A move-only frame shifts a group's rows along the screen's axes, so a
/// scroller whose content a `rotate` or a `transform` list turns or shears
/// opens no group: its content is drawn in the box's own space, sheared with
/// it, and each scroll paints it again.
#[test]
fn a_turned_or_sheared_scroller_opens_no_row_group() {
    use crate::presenter::{PainterChoice, Presenter};

    // The content's x picks up `c` of y: the shear, or a turn's `-sin`.
    for (around, shear) in [
        ("", None),
        (r#" transform="translate(4px, 6px)""#, None),
        (
            r#" transform="skewX(20deg)""#,
            Some(20f32.to_radians().tan()),
        ),
        (r#" rotate="30deg""#, Some(-30f32.to_radians().sin())),
    ] {
        let grouped = shear.is_none();
        let source = format!(
            r##"component App
  view
    box width=200 height=200{around}
      scroll testId="port" width=200 height=100
        box width=200 height=600 background-color="#123456"
"##
        );
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(&source),
            (),
            (200., 200.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Canvas,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        let ops = FINISHED.with(|f| f.borrow_mut().take()).unwrap();
        let kernel = p.host().kernel();
        let port = kernel
            .node_by_key(kernel.find_by_test_id("port")[0])
            .unwrap()
            .id;
        assert_eq!(
            p.brush.row_groups().iter().any(|g| g.0 == port),
            grouped,
            "{around}"
        );
        let mut at = 0;
        let mut matrix = [1f32, 0., 0., 1., 0., 0.];
        let (mut group, mut drawn) = (false, None);
        while at < ops.len() {
            match ops[at] {
                GROUP_BEGIN if ops[at + 1] == port => group = true,
                MATRIX => matrix = std::array::from_fn(|i| f32::from_bits(ops[at + 1 + i])),
                RRECT if ops[at + 1] == 0xff123456 => drawn = Some(matrix),
                _ => (),
            }
            at = end(&ops, at).expect("valid Canvas stream");
        }
        assert_eq!(group, grouped, "{around}");
        // A grouped scroller's content is a kept row, drawn by reference.
        if let Some(shear) = shear {
            let drawn = drawn.expect("the scroller's content is drawn in place");
            assert!((drawn[2] - shear).abs() < 1e-5, "{around}: {drawn:?}");
        }
    }
}

/// A carousel in a feed: a strip that scrolls only across, inside a scroller
/// that scrolls down. The strip keeps its own group, so swiping it moves its
/// rows without a paint, in either writing direction.
#[test]
fn a_sideways_strip_in_a_feed_moves_without_a_paint() {
    use crate::presenter::{PainterChoice, Presenter};

    for dir in ["ltr", "rtl"] {
        let source = format!(
            r##"component App
  view
    scroll testId="feed" width=360 height=400
      column
        column height=120 background-color="#112233"
          text "Header"
        scroll testId="strip" overflow-x="scroll" overflow-y="hidden" direction="{dir}"
          row gap=8
            for i in [0, 1, 2, 3, 4, 5, 6, 7] key=i
              column width=130 height=160 flex-shrink=0 background-color="#445566"
                text `Tile ${{i}}`
        column height=400 background-color="#778899"
          text "Footer"
"##
        );
        let (mut p, error) = Presenter::boot_with_fixture_fonts(
            &crate::test_plan(&source),
            (),
            (360., 400.),
            2.,
            std::path::PathBuf::new(),
            PainterChoice::Canvas,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.frame();
        FINISHED.with(|f| f.borrow_mut().take()).unwrap();
        let k = p.host().kernel();
        let strip = k.node_by_key(k.find_by_test_id("strip")[0]).unwrap().id;
        let mut painted = scroll::Painted::capture(&p).expect("painted snapshot");
        assert!(
            painted.groups.iter().any(|(id, _)| *id == strip),
            "{dir}: the strip is a group: {:?}",
            painted.groups
        );
        assert!(
            p.scrollers_at(100., 200.)
                .chain
                .iter()
                .any(|s| s.id == strip && s.node),
            "{dir}: the reader places the strip's group"
        );
        let toward = if dir == "rtl" { -40. } else { 40. };
        p.reader_under(200., 400., 2.);
        assert!(p.reader_scrolled(strip, (toward, 0.), 0).is_some());
        let shift = painted
            .shift(&mut p, None, 2., false)
            .unwrap_or_else(|| panic!("{dir}: a swipe of the strip moves without a paint"));
        let moved = shift[2..]
            .chunks(3)
            .find(|g| g[0] == strip)
            .map(|g| f32::from_bits(g[1]));
        assert!(
            moved.is_some_and(|dx| dx != 0.),
            "{dir}: the strip's group moves across: {moved:?}"
        );
    }
}

/// A strip below the fold stays in its feed row's kept drawing, which a move
/// of the feed shifts with it. The strip's first move, which no group holds,
/// paints; that paint gives the strip its own group, and the next swipe moves
/// only that group (`pixel_delta`: where it was painted less where it is,
/// in device pixels).
#[test]
fn a_sideways_strip_out_of_view_opens_its_group_once_it_shows() {
    use crate::presenter::{PainterChoice, PointerKind, Presenter};

    let source = r##"component App
  view
    scroll testId="feed" width=360 height=400
      column
        column height=600 background-color="#112233"
          text "Header"
        scroll testId="strip" overflow-x="scroll" overflow-y="hidden"
          row gap=8
            for i in [0, 1, 2, 3, 4, 5, 6, 7] key=i
              column width=130 height=160 flex-shrink=0 background-color="#445566"
                text `Tile ${i}`
        column height=400 background-color="#778899"
          text "Footer"
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (360., 400.),
        2.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let paint = |p: &mut Presenter<()>| {
        let frame = p.display_frame().unwrap();
        assert!(p.display_complete(&frame));
        FINISHED.with(|f| f.borrow_mut().take()).unwrap();
        scroll::Painted::capture(p).expect("painted snapshot")
    };
    let k = p.host().kernel();
    let feed = k.node_by_key(k.find_by_test_id("feed")[0]).unwrap().id;
    let strip = k.node_by_key(k.find_by_test_id("strip")[0]).unwrap().id;
    let is_group = |painted: &scroll::Painted| painted.groups.iter().any(|(id, _)| *id == strip);

    let mut painted = paint(&mut p);
    assert!(!is_group(&painted), "out of view, the strip is no group");
    assert!(p.scroll_by(feed, 400.));
    assert!(
        painted.shift(&mut p, None, 2., false).is_some(),
        "the feed moves with the strip in its row"
    );

    // The strip now spans y = 200..360 points. Touch it before the feed repaints.
    let under = p.reader_under_and_module(200., 500., 2., PointerKind::Touch);
    assert_eq!(under[3], strip as i32, "the touch starts on the strip");
    assert!(p.reader_scrolled(strip, (40., 0.), 0).is_some());
    assert!(
        painted.shift(&mut p, None, 2., false).is_none(),
        "the strip's first move paints"
    );
    let mut painted = paint(&mut p);
    assert!(is_group(&painted), "{:?}", painted.groups);

    p.reader_under(200., 500., 2.);
    assert!(p.reader_scrolled(strip, (40., 0.), 0).is_some());
    let shift = painted
        .shift(&mut p, None, 2., false)
        .expect("the second swipe moves without a paint");
    let moved = shift[2..]
        .chunks(3)
        .find(|g| g[0] == strip)
        .map(|g| (f32::from_bits(g[1]), f32::from_bits(g[2])));
    assert_eq!(moved, Some((-80., 0.)));
}

/// A carousel that is its feed's only child keeps its own group: it is no
/// wrapper whose children are the feed's rows (`wraps_rows`).
#[test]
fn a_feeds_only_child_carousel_keeps_its_own_group() {
    use crate::presenter::{PainterChoice, Presenter};

    let source = r##"component App
  view
    scroll testId="feed" width=360 height=400
      scroll testId="strip" overflow-x="scroll" overflow-y="hidden" display="flex" flex-direction="row" gap=8
        for i in [0, 1, 2, 3, 4, 5, 6, 7] key=i
          column width=130 height=160 flex-shrink=0 background-color="#445566"
            text `Tile ${i}`
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (360., 400.),
        2.,
        std::path::PathBuf::new(),
        PainterChoice::Canvas,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    FINISHED.with(|f| f.borrow_mut().take()).unwrap();
    let k = p.host().kernel();
    let strip = k.node_by_key(k.find_by_test_id("strip")[0]).unwrap().id;
    let mut painted = scroll::Painted::capture(&p).expect("painted snapshot");
    assert!(
        painted.groups.iter().any(|(id, _)| *id == strip),
        "{:?}",
        painted.groups
    );
    p.reader_under(200., 100., 2.);
    assert!(p.reader_scrolled(strip, (40., 0.), 0).is_some());
    let shift = painted
        .shift(&mut p, None, 2., false)
        .expect("a swipe moves without a paint");
    assert!(shift[2..]
        .chunks(3)
        .any(|g| g[0] == strip && f32::from_bits(g[1]) == -80.));
}
