//! Centered-parent, bordered, translated, nested, fixed-position, cancelling-scale,
//! and one-pixel hosted-editor bar tests for keyboard-inset reveals (#3514).
use super::*;

fn centered_overlay(
    scale: f32,
    parent_width: u32,
    right_border: u32,
    overflow: f32,
    extra_scroll: &str,
) {
    let parent = format!(r#"width={parent_width} flex=1 min-height=0 align-self="center""#);
    let scroller = format!(
        r#"box-sizing="border-box" border-right-width={right_border} border-right-style="solid" {extra_scroll}"#
    );
    check_overlay(scale, &parent, &scroller, overflow);
}

fn check_overlay(scale: f32, parent: &str, scroller: &str, overflow: f32) {
    let size = (1080.0 / scale, 2400.0 / scale);
    let source = six_cell_code_source(true, 0, scroller, "")
        .replace(r#"state code = """#, r#"state code = "1234""#)
        .replace(
            "padding=\"22px 16px 24px\"",
            &format!("padding=\"22px {}px 24px 16px\"", 16.0 - overflow),
        );
    let (page, scroll) = source.split_once("      scroll").unwrap();
    let source = format!(
        "{page}      column {parent}\n        scroll{}\n",
        scroll.trim_end().replace('\n', "\n  ")
    );

    for hosted in [true, false] {
        let _hosted = hosted.then(|| host_stub_fields(scale));
        let mut p = boot_at(&source, size, scale);
        p.brush.enable_test_pixel_grid();
        assert_eq!(p.set_window(plain_window(size, 0.)), None);
        ack(&mut p);
        let (sc, col, code) = (node_id(&p, "sc"), node_id(&p, "col"), node_id(&p, "code"));
        let context = format!(
            "scale={scale}, parent={parent}, scroller={scroller}, overflow={overflow}, hosted={hosted}"
        );
        let kernel = p.host.kernel();
        let port = kernel
            .laid_out_scrollport(kernel.node(sc).unwrap().key)
            .unwrap();
        let field = kernel.node(code).unwrap();
        let editing = field.field_content_rect().unwrap();
        assert!(
            (field.frame.x + editing.x + editing.width - (port.x + port.width) - overflow).abs()
                < 1e-3,
            "{context}"
        );
        assert_eq!(p.brush.field_text.contains_key(&code), !hosted, "{context}");
        let col_x = p.rect_of(col).unwrap().0;
        assert_eq!(p.set_focus(Some(code), 0.), None);
        let before = hosted.then(|| reader_field_geometry(&mut p, code, scale));
        assert_eq!(p.set_window(plain_window(size, 300.)), None);
        ack(&mut p);
        ack(&mut p);

        if overflow > 0.0 {
            let x = p.scroll_of(sc).0;
            assert!((x - overflow).abs() < 1e-3, "{context}: scroll.x={x}");
        } else {
            assert_eq!(p.scroll_of(sc).0, 0.0, "{context}");
            assert_eq!(p.rect_of(col).unwrap().0, col_x, "{context}");
            if let Some(before) = before {
                let after = p
                    .reader_fields(scale)
                    .map_or(before, |words| reader_field_geometry_in(&words, code));
                let edges = |(rect, clip)| {
                    let (left, right) = android_reader_visible_x(rect, clip, 1080.0).unwrap();
                    assert!(
                        left >= android_round(clip[0]) && right <= android_round(clip[0] + clip[2]),
                        "{context}: editor={left}..{right}, clip={clip:?}"
                    );
                    (left, right)
                };
                assert_eq!(edges(before), edges(after), "{context}");
            } else {
                let field = &p.brush.field_text[&code];
                let caret = field.caret_frame(p.field_cursor(code));
                let clip = p.box_of(code).unwrap().clip.unwrap();
                assert!(
                    caret.2 > 0.0 && caret.0 >= clip.0 && caret.0 + caret.2 <= clip.0 + clip.2,
                    "{context}: caret={caret:?}, clip={clip:?}"
                );
            }
        }
    }
}

#[test]
fn keyboard_inset_keeps_centered_308_point_field_in_place() {
    if crate::presenter::control::material_tests::material_process() {
        centered_overlay(2.625, 308, 0, 0.0, "");
    }
}

#[test]
fn keyboard_inset_keeps_centered_fields_in_place_at_pixel_rounding_boundaries() {
    if crate::presenter::control::material_tests::material_process() {
        for scale in [1.0, 1.5, 2.0, 2.75, 3.0] {
            for width in 300..=316 {
                centered_overlay(scale, width, 0, 0.0, "");
            }
        }
    }
}

#[test]
fn keyboard_inset_reveals_centered_field_that_overflows_by_sixteen_points() {
    if crate::presenter::control::material_tests::material_process() {
        centered_overlay(2.625, 308, 0, 16.0, "");
    }
}

#[test]
fn keyboard_inset_keeps_centered_field_flush_with_inner_border_in_place() {
    if crate::presenter::control::material_tests::material_process() {
        centered_overlay(2.625, 308, 1, 0.0, "");
    }
}

#[test]
fn keyboard_inset_keeps_centered_field_flush_with_translated_clip_in_place() {
    if crate::presenter::control::material_tests::material_process() {
        centered_overlay(2.75, 308, 0, 0.0, r#"transform="translateX(2px)""#);
    }
}

#[test]
fn keyboard_inset_keeps_field_flush_with_inner_clip_in_place() {
    if crate::presenter::control::material_tests::material_process() {
        check_overlay(
            2.625,
            r#"position="absolute" left=43.75 top=40 width=320 height=800 overflow="hidden""#,
            r#"position="relative" left=-5 width=300 box-sizing="border-box" border-right-width=1 border-right-style="solid""#,
            0.0,
        );
    }
}

#[test]
fn keyboard_inset_keeps_translated_scroller_in_place_under_scrolled_outer_container() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let scale = 2.75_f32;
    let size = (1080.0 / scale, 2400.0 / scale);
    let source = r#"component App
  state code = "1234"
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="outer" width="100%" height=600 overflow-x="auto"
        box position="relative" width=600 height=600
          scroll testId="sc" position="absolute" left=32 top=0 width=308 height=400 transform="translateX(2px)"
            column testId="col" padding="22px 16px 24px" gap=16
              row position="relative" height=52
                input id="code" testId="code" value=code position="absolute" inset=0 width="100%" height="100%" opacity=0
"#;
    for outer_scroll_x in [1.0_f32, 15.0_f32] {
        for hosted in [true, false] {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let mut p = boot_at(source, size, scale);
            p.brush.enable_test_pixel_grid();
            assert_eq!(p.set_window(plain_window(size, 0.)), None);
            ack(&mut p);
            let (outer, sc, code) = (node_id(&p, "outer"), node_id(&p, "sc"), node_id(&p, "code"));
            p.scroll_to(outer, (outer_scroll_x, 0.0));
            ack(&mut p);
            assert_eq!(p.set_focus(Some(code), 0.), None);
            assert_eq!(p.set_window(plain_window(size, 300.)), None);
            ack(&mut p);
            ack(&mut p);
            assert_eq!(
                p.scroll_of(sc).0,
                0.0,
                "outer_scroll_x={outer_scroll_x} hosted={hosted}"
            );
            assert_eq!(
                p.scroll_of(outer).0,
                outer_scroll_x,
                "outer_scroll_x={outer_scroll_x} hosted={hosted}"
            );
        }
    }
}

#[test]
fn keyboard_inset_keeps_fixed_field_escaping_ancestor_scroller_in_place() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    // A `position: fixed` field inside a scroller escapes the scroller's clip
    // (LLP 1083.001 D4), so the scroller must stay put when the fixed field is
    // visible in the viewport.
    for (sc_w, content_w, scroll_x, left, width, scale) in [
        (200_u32, 600_u32, 100.0_f32, 220_u32, 100_u32, 2.625_f32),
        (100, 400, 0.0, 120, 40, 2.625),
        (200, 600, 100.0, 220, 100, 1.0),
    ] {
        let size = (412.0, 800.0);
        let source = format!(
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width={sc_w} height=400
        box width={content_w} height=100
          input id="f" testId="f" position="fixed" left={left} top=10 width={width} height=36
"#
        );
        for hosted in [true, false] {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let mut p = boot_at(&source, size, scale);
            p.brush.enable_test_pixel_grid();
            assert_eq!(p.set_window(plain_window(size, 0.)), None);
            ack(&mut p);
            let (sc, field) = (node_id(&p, "sc"), node_id(&p, "f"));
            if scroll_x != 0.0 {
                p.scroll_to(sc, (scroll_x, 0.0));
                ack(&mut p);
            }
            assert!(
                p.box_of(field).unwrap().clip.is_none(),
                "fixed field must escape scroller clip"
            );
            assert_eq!(p.set_focus(Some(field), 0.), None);
            assert_eq!(p.set_window(plain_window(size, 300.)), None);
            ack(&mut p);
            ack(&mut p);
            assert_eq!(
                p.scroll_of(sc).0,
                scroll_x,
                "sc_w={sc_w} scroll_x={scroll_x} left={left} scale={scale} hosted={hosted}"
            );
        }
    }
}

#[test]
fn keyboard_inset_keeps_cancelling_scales_on_ancestors_in_place() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    // `scale(2)` around `scale(0.5)` about `0 0` cancel on non-clipping
    // ancestors; the field occupies 36..100 inside 0..100.
    let source = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(2)"
        box transform-origin="0 0" transform="scale(0.5)"
          scroll testId="sc" width=100 height=200
            box position="relative" width=240 height=200
              input id="f" testId="f" position="absolute" left=20 top=10 width=64 height=36
"#;
    for scale in [1.0_f32, 2.625_f32] {
        for hosted in [true, false] {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let size = (412.0, 800.0);
            let mut p = boot_at(source, size, scale);
            p.brush.enable_test_pixel_grid();
            assert_eq!(p.set_window(plain_window(size, 0.)), None);
            ack(&mut p);
            let (sc, field) = (node_id(&p, "sc"), node_id(&p, "f"));
            assert_eq!(p.set_focus(Some(field), 0.), None);
            assert_eq!(p.set_window(plain_window(size, 300.)), None);
            ack(&mut p);
            ack(&mut p);
            assert_eq!(p.scroll_of(sc).0, 0.0, "scale={scale} hosted={hosted}");
        }
    }
}

#[test]
fn keyboard_inset_keeps_a_one_pixel_hosted_editor_in_place() {
    check_one_pixel_editor(83, Some((99, 100)), 0.0);
}

#[test]
fn keyboard_inset_reveals_a_one_pixel_hosted_editor_outside_the_clip() {
    check_one_pixel_editor(84, None, 16.0);
}

#[test]
fn keyboard_inset_reveals_a_one_pixel_hosted_editor_clipped_to_zero_at_fractional_scale() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    // At 2.625x, clip origin 13.5 and width 180.99998 leave 0.49998 visible
    // pixels for a 1-px editor at pixel 194, which Android's Fields.kt rounds
    // to 0; the keyboard inset must reveal it.
    let scale = 2.625_f32;
    let _hosted = host_stub_fields(scale);
    let size = (200., 800.);
    let source = r#"component App
  view
    box position="relative" width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" position="absolute" left=1 top=0 width=69 height=200 transform="translateX(4px)"
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=52.7 top=10 width=0.1 height=36
"#;
    let mut p = boot_at(source, size, scale);
    p.brush.enable_test_pixel_grid();
    assert_eq!(p.set_window(plain_window(size, 0.)), None);
    ack(&mut p);
    let (sc, field) = (node_id(&p, "sc"), node_id(&p, "f"));
    let before = reader_field_geometry(&mut p, field, scale);
    assert_eq!(android_round(before.0[0]), 194);
    assert_eq!(android_round(before.0[2]), 1);
    assert_eq!(before.1[0], 13.5);
    assert!((before.1[0] + before.1[2] - 194.5).abs() < 1e-4);
    assert_eq!(
        android_reader_visible_x(before.0, before.1, size.0 * scale),
        None
    );

    assert_eq!(p.set_focus(Some(field), 0.), None);
    assert_eq!(p.set_window(plain_window(size, 300.)), None);
    ack(&mut p);
    ack(&mut p);
    assert!(p.scroll_of(sc).0 > 0.0, "hidden 1-px editor must reveal");
    let after = p
        .reader_fields(scale)
        .map_or(before, |words| reader_field_geometry_in(&words, field));
    assert!(
        android_reader_visible_x(after.0, after.1, size.0 * scale).is_some(),
        "editor must have visible pixels after reveal: after={after:?}"
    );
}

fn check_one_pixel_editor(left: u32, visible: Option<(i32, i32)>, scroll_x: f32) {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let _hosted = host_stub_fields(1.0);
    let size = (200., 800.);
    let source = format!(
        r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left={left} top=10 width=0.25 height=36
"#
    );
    let mut p = boot_at(&source, size, 1.0);
    p.brush.enable_test_pixel_grid();
    assert_eq!(p.set_window(plain_window(size, 0.)), None);
    ack(&mut p);
    let (sc, field) = (node_id(&p, "sc"), node_id(&p, "f"));
    let before = reader_field_geometry(&mut p, field, 1.0);
    assert_eq!(
        android_reader_visible_x(before.0, before.1, size.0),
        visible
    );

    assert_eq!(p.set_focus(Some(field), 0.), None);
    assert_eq!(p.set_window(plain_window(size, 300.)), None);
    ack(&mut p);
    ack(&mut p);
    assert_eq!(p.scroll_of(sc).0, scroll_x);
    let (rect, clip) = p
        .reader_fields(1.0)
        .map_or(before, |words| reader_field_geometry_in(&words, field));
    assert!(android_reader_visible_x(rect, clip, size.0).is_some());
}

#[test]
fn keyboard_inset_respects_fixed_containing_block_clip() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    // A `position: fixed` field inside a CSS fixed containing block
    // (`transform="translateX(0px)" overflow="hidden"`) escapes an inner
    // scroller's clip (LLP 1083.001 D4) while remaining clipped by its CB.
    let scale = 2.625_f32;
    let size = (412.0, 800.0);
    for (left, expect_fits) in [(120_u32, true), (180, false)] {
        let source = format!(
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box width=200 height=400 overflow="hidden" transform="translateX(0px)"
        scroll testId="sc" width=100 height=400
          box width=400 height=100
            input id="f" testId="f" position="fixed" left={left} top=10 width=40 height=36
"#
        );
        for hosted in [true, false] {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let mut p = boot_at(&source, size, scale);
            p.brush.enable_test_pixel_grid();
            assert_eq!(p.set_window(plain_window(size, 0.)), None);
            ack(&mut p);
            let field = node_id(&p, "f");
            let b = p.box_of(field).unwrap();
            let got = b.editing_fit.as_deref().copied().expect("editing_fit");
            assert_eq!(
                got,
                crate::paint::grid::EditingFitX {
                    editing: (f64::from(left) + 16.0, f64::from(left) + 56.0),
                    hosted: (f64::from(left) + 16.0, f64::from(left) + 56.0),
                    clip: Some((0.0, 200.0)),
                },
                "left={left} hosted={hosted}"
            );
            assert_eq!(p.editing_visible_x(field), expect_fits);
        }
    }
}

#[test]
fn painter_editing_fit_matches_painted_geometry_across_cases() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    use crate::paint::grid::EditingFitX;

    let centered_x = f64::from((1080.0_f32 / 2.625 - 308.0) / 2.0);
    let outer_scroll_dx = 3.0_f64 / 2.75;
    type Case<'a> = (
        &'a str,
        f32,
        (f32, f32),
        Option<(&'a str, f32)>,
        &'a str,
        EditingFitX,
    );
    let cases: &[Case<'_>] = &[
        (
            "centered 308 at 2.625x",
            2.625,
            (1080.0 / 2.625, 2400.0 / 2.625),
            None,
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      column width=308 flex=1 min-height=0 align-self="center"
        scroll testId="sc" flex=1 min-height=0
          column padding="22px 16px 24px"
            row position="relative" height=52
              input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%"
"#,
            EditingFitX {
                editing: (centered_x + 32.0, centered_x + 308.0),
                hosted: (centered_x + 32.0, centered_x + 308.0),
                clip: Some((centered_x, centered_x + 308.0)),
            },
        ),
        (
            "centered 308 with 1dp right border at 2.625x",
            2.625,
            (1080.0 / 2.625, 2400.0 / 2.625),
            None,
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      column width=308 flex=1 min-height=0 align-self="center"
        scroll testId="sc" flex=1 min-height=0 box-sizing="border-box" border-right-width=1 border-right-style="solid"
          column padding="22px 16px 24px"
            row position="relative" height=52
              input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%"
"#,
            EditingFitX {
                editing: (centered_x + 32.0, centered_x + 307.0),
                hosted: (centered_x + 32.0, centered_x + 307.0),
                clip: Some((centered_x, centered_x + 307.0)),
            },
        ),
        (
            "outer-scrolled translated 308 at 2.75x",
            2.75,
            (1080.0 / 2.75, 2400.0 / 2.75),
            Some(("outer", 1.0)),
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="outer" width="100%" height=600 overflow-x="auto"
        box position="relative" width=600 height=600
          scroll testId="sc" position="absolute" left=32 top=0 width=308 height=400 transform="translateX(2px)"
            column padding="22px 16px 24px"
              row position="relative" height=52
                input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%"
"#,
            EditingFitX {
                editing: (66.0 - outer_scroll_dx, 342.0 - outer_scroll_dx),
                hosted: (66.0 - outer_scroll_dx, 342.0 - outer_scroll_dx),
                clip: Some((34.0 - outer_scroll_dx, 342.0 - outer_scroll_dx)),
            },
        ),
        (
            "fixed field escaping horizontally scrolled scroller at 2.625x",
            2.625,
            (412.0, 800.0),
            Some(("sc", 100.0)),
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=200 height=400
        box width=600 height=100
          input id="f" testId="f" position="fixed" left=220 top=10 width=100 height=36
"#,
            EditingFitX {
                editing: (236.0, 336.0),
                hosted: (236.0, 336.0),
                clip: None,
            },
        ),
        (
            "cancelling scales at 2.625x",
            2.625,
            (412.0, 800.0),
            None,
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(2)"
        box transform-origin="0 0" transform="scale(0.5)"
          scroll testId="sc" width=100 height=200
            box position="relative" width=240 height=200
              input id="f" testId="f" position="absolute" left=20 top=10 width=64 height=36
"#,
            EditingFitX {
                editing: (36.0, 100.0),
                hosted: (36.0, 100.0),
                clip: Some((0.0, 100.0)),
            },
        ),
        (
            "scaled ancestor 0.98x at 2.625x",
            2.625,
            (412.0, 800.0),
            None,
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(0.98)"
        scroll testId="sc" width=100 height=200
          box position="relative" width=240 height=200
            input id="f" testId="f" position="absolute" left=20 top=10 width=64 height=36
"#,
            EditingFitX {
                editing: (35.28, 98.0),
                hosted: (35.6, 99.6),
                clip: Some((0.0, 98.0)),
            },
        ),
        (
            "scaled input scaleX(0.9) at 2.625x",
            2.625,
            (412.0, 800.0),
            None,
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=96 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=23.1 top=10 width=65 height=36 transform-origin="0 0" transform="scaleX(0.9)"
"#,
            EditingFitX {
                editing: (37.5, 96.0),
                hosted: (39.1, 104.1),
                clip: Some((0.0, 96.0)),
            },
        ),
        (
            "one-pixel hosted editor at 2.625x pixel 194",
            2.625,
            (200.0, 800.0),
            None,
            r#"component App
  view
    box position="relative" width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" position="absolute" left=1 top=0 width=69 height=200 transform="translateX(4px)"
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=52.7 top=10 width=0.1 height=36
"#,
            EditingFitX {
                editing: (73.7, 73.8),
                hosted: (73.7, 73.8),
                clip: Some((5.0, 74.0)),
            },
        ),
    ];

    for &(label, scale, size, scroll, source, expected) in cases {
        for choice in [PainterChoice::Cpu, PainterChoice::Canvas] {
            for hosted in [true, false] {
                let _hosted = hosted.then(|| host_stub_fields(scale));
                let mut p = boot_choice(source, size, scale, choice);
                if choice == PainterChoice::Cpu {
                    p.brush.enable_test_pixel_grid();
                }
                assert_eq!(p.set_window(plain_window(size, 0.)), None);
                ack(&mut p);
                if let Some((sc_name, x)) = scroll {
                    let sc = node_id(&p, sc_name);
                    p.scroll_to(sc, (x, 0.0));
                    ack(&mut p);
                }
                let f = node_id(&p, "f");
                let b = p.box_of(f).unwrap();
                let got = b.editing_fit.as_deref().copied().expect("editing_fit");
                assert!(
                    (got.editing.0 - expected.editing.0).abs() < 1e-3
                        && (got.editing.1 - expected.editing.1).abs() < 1e-3,
                    "{label} choice={choice:?} hosted={hosted}: editing {:?} != {:?}",
                    got.editing,
                    expected.editing
                );
                assert!(
                    (got.hosted.0 - expected.hosted.0).abs() < 1e-3
                        && (got.hosted.1 - expected.hosted.1).abs() < 1e-3,
                    "{label} choice={choice:?} hosted={hosted}: hosted {:?} != {:?}",
                    got.hosted,
                    expected.hosted
                );
                assert_eq!(
                    got.clip.is_some(),
                    expected.clip.is_some(),
                    "{label} choice={choice:?} hosted={hosted}"
                );
                if let (Some(gc), Some(ec)) = (got.clip, expected.clip) {
                    assert!(
                        (gc.0 - ec.0).abs() < 1e-3 && (gc.1 - ec.1).abs() < 1e-3,
                        "{label} choice={choice:?} hosted={hosted}: clip {gc:?} != {ec:?}"
                    );
                }
                assert_eq!(
                    b.clip.is_some(),
                    got.clip.is_some(),
                    "{label} choice={choice:?} hosted={hosted}: clip presence must match painter"
                );
            }
        }
    }
}

struct RowStub {
    row_local: bool,
    row: u32,
}

impl crate::paint::Backend for RowStub {
    crate::paints_nothing!();
    fn name(&self) -> &'static str {
        "row-stub"
    }
    fn begin(&mut self, _: f32, _: f32, _: f32) {}
    fn fill(&mut self, _: &crate::paint::Shape, _: [u8; 4], _: tiny_skia::Transform) {}
    fn fill_gradient(
        &mut self,
        _: &crate::paint::Shape,
        _: &crate::paint::GradientPaint,
        _: tiny_skia::Transform,
    ) {
    }
    fn fill_border(&mut self, _: &crate::paint::border::BorderFill, _: tiny_skia::Transform) {}
    fn image(
        &mut self,
        _: &std::sync::Arc<crate::image::Bitmap>,
        _: Rect4,
        _: &[crate::paint::Shape],
        _: tiny_skia::Transform,
        _: Option<[u8; 4]>,
        _: exact_kernel::ImageRendering,
    ) {
    }
    fn text(
        &mut self,
        _: &mut crate::text::TextEngine,
        _: &crate::text::Paragraph,
        _: &[crate::text::RunPaint],
        _: (f32, f32),
        _: tiny_skia::Transform,
    ) {
    }
    fn push_clip(&mut self, _: &crate::paint::Shape, _: tiny_skia::Transform) {}
    fn pop_clip(&mut self) {}
    fn push_opacity(&mut self, _: f32) {}
    fn pop_opacity(&mut self) {}
    fn pointer(&mut self, _: f32, _: f32) {}
    fn finish(&mut self) -> Result<tiny_skia::Pixmap, String> {
        tiny_skia::Pixmap::new(8, 8).ok_or_else(|| "no pixmap".into())
    }
    fn rows(&self) -> bool {
        true
    }
    fn row_local(&self) -> bool {
        self.row_local
    }
    fn row_begin(&mut self, id: u32, _: (f32, f32), _: Option<u32>) {
        self.row = id;
    }
    fn row_end(&mut self, _: Rect4) -> u32 {
        self.row
    }
}

fn boot_choice(source: &str, size: (f32, f32), scale: f32, choice: PainterChoice) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        size,
        scale,
        PathBuf::new(),
        choice,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

#[test]
fn keyboard_inset_row_backends_fractional_transforms_and_hosted_pixels() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let mut failures = Vec::new();
    let run_on = |source: &str,
                  size: (f32, f32),
                  scale: f32,
                  choice: PainterChoice,
                  row_stub: Option<bool>,
                  hosted: bool,
                  initial_scroll: Option<f32>| {
        let _hosted = hosted.then(|| host_stub_fields(scale));
        let mut actual = boot_choice(source, size, scale, choice);
        let mut baseline = boot_choice(source, size, scale, choice);
        if let Some(row_local) = row_stub {
            actual
                .brush
                .replace_backend(Box::new(RowStub { row_local, row: 0 }));
            baseline
                .brush
                .replace_backend(Box::new(RowStub { row_local, row: 0 }));
        } else if choice == PainterChoice::Cpu {
            actual.brush.enable_test_pixel_grid();
            baseline.brush.enable_test_pixel_grid();
        }
        let resting = plain_window(size, 0.);
        let typing = plain_window(size, 300.);
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            ack(p);
        }
        let (sc, f) = (node_id(&actual, "sc"), node_id(&actual, "f"));
        let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));
        if let Some(sx) = initial_scroll {
            actual.scroll_to(sc, (sx, 0.0));
            baseline.scroll_to(b_sc, (sx, 0.0));
            ack(&mut actual);
            ack(&mut baseline);
        }
        assert_eq!(actual.set_focus(Some(f), 0.), None);
        assert_eq!(actual.set_window(typing), None);
        ack(&mut actual);
        ack(&mut actual);

        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
        ack(&mut baseline);
        baseline.scroll_into(b_f, false, false, nearest);
        (actual.scroll_of(sc).0, baseline.scroll_of(b_sc).0)
    };

    // Row recording on Canvas with an off-grid input outside the scrollport
    // must keep the enclosing clip and scroll it into view.
    for hosted in [true, false] {
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200
        box width=240 height=20
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=120 top=10 width=40 height=36 transform="scaleY(1.1)"
"#;
        let (ax, bx) = run_on(
            src,
            (412., 800.),
            1.0,
            PainterChoice::Canvas,
            None,
            hosted,
            None,
        );
        if (ax - bx).abs() > 1e-2 || (bx - 92.0).abs() > 1e-2 {
            failures.push(format!(
                "Canvas row scaleY hosted={hosted}: actual={ax} baseline={bx}"
            ));
        }
    }

    // Multi-row Canvas scrollers under scale(0.98) and cancelling scales keep
    // their outer clip and reveal overflowing inputs.
    for (label, wrapper) in [
        ("scale(0.98)", r#"box transform-origin="0 0" transform="scale(0.98)""#),
        (
            "cancelling scales",
            "box transform-origin=\"0 0\" transform=\"scale(2)\"\n        box transform-origin=\"0 0\" transform=\"scale(0.5)\"",
        ),
    ] {
        let indent = if wrapper.contains('\n') { "          " } else { "        " };
        let src = format!(
            "component App\n  view\n    column width=\"100%\" height=\"100%\" viewport-fit=\"cover\"\n      {wrapper}\n{indent}scroll testId=\"sc\" width=100 height=200\n{indent}  box width=240 height=20\n{indent}  box position=\"relative\" width=240 height=200\n{indent}    input id=\"f\" testId=\"f\" position=\"absolute\" left=120 top=10 width=64 height=36\n"
        );
        for hosted in [true, false] {
            let (ax, bx) =
                run_on(&src, (412., 800.), 2.625, PainterChoice::Canvas, None, hosted, None);
            if (ax - bx).abs() > 1e-2 || bx < 50.0 {
                failures.push(format!(
                    "Canvas multi-row {label} hosted={hosted}: actual={ax} baseline={bx}"
                ));
            }
        }
    }

    // Non-pixel-grid row backends (viewport-space rows like Ink and row-local
    // rows like Gpu) retain enclosing clips and translate row-local coordinates.
    let row_overflow = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200
        box width=240 height=20
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=140 height=36
"#;
    for row_local in [false, true] {
        let (ax, bx) = run_on(
            row_overflow,
            (412., 800.),
            1.0,
            PainterChoice::Cpu,
            Some(row_local),
            false,
            None,
        );
        if (ax - bx).abs() > 1e-2 || (bx - 10.0).abs() > 1e-2 {
            failures.push(format!(
                "RowStub(local={row_local}) overflow: actual={ax} baseline={bx}"
            ));
        }
    }

    // Scrolled local row: border box 190..382 overflows 180..380 so nearest
    // would scroll to 182, while editing box 206..366 already fits at 26..186.
    let scrolled_local = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=200 height=200
        box width=420 height=20
        box position="relative" width=420 height=200
          input id="f" testId="f" position="absolute" left=190 top=10 width=160 height=36 transform="scaleY(1.05)"
"#;
    for (label, choice, row_stub, hosted) in [
        ("Canvas", PainterChoice::Canvas, None, true),
        ("RowStub local", PainterChoice::Cpu, Some(true), false),
        ("RowStub viewport", PainterChoice::Cpu, Some(false), false),
    ] {
        let (ax, bx) = run_on(
            scrolled_local,
            (200., 800.),
            1.0,
            choice,
            row_stub,
            hosted,
            Some(180.0),
        );
        if (ax - 180.0).abs() > 1e-2 || bx <= 180.5 {
            failures.push(format!(
                "{label} scrolled local row: actual={ax} baseline={bx}"
            ));
        }
    }

    // Centered 308-dp multi-row scroller on Canvas at 2.625x stays put.
    {
        let size = (1080.0 / 2.625, 2400.0 / 2.625);
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      column width=308 flex=1 min-height=0 align-self="center"
        scroll testId="sc" flex=1 min-height=0
          box height=20
          column padding="22px 16px 24px"
            row position="relative" height=52
              input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%" opacity=0
"#;
        for hosted in [true, false] {
            let (ax, bx) = run_on(src, size, 2.625, PainterChoice::Canvas, None, hosted, None);
            if ax != 0.0 || bx <= 0.0 {
                failures.push(format!(
                    "Canvas centered multi-row hosted={hosted}: actual={ax} baseline={bx}"
                ));
            }
        }
    }

    // Flush translated editor: projecting layout edges into viewport coordinates
    // before comparing avoids double rounding at 1x and fractional densities.
    {
        let src_1x = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100.25 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10.25 top=10 width=73.375 height=36 transform="translateX(0.625px)"
"#;
        let src_frac = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      column width=308 flex=1 min-height=0 align-self="center"
        scroll testId="sc" flex=1 min-height=0
          box position="relative" width=360 height=200
            input id="f" testId="f" position="absolute" left=15.375 top=10 width=276 height=36 transform="translateX(0.625px)"
"#;
        for (label, src, size, scale) in [
            ("1x", src_1x, (412., 800.), 1.0),
            ("2.625x", src_frac, (1080.0 / 2.625, 2400.0 / 2.625), 2.625),
        ] {
            for hosted in [true, false] {
                let (ax, bx) = run_on(src, size, scale, PainterChoice::Canvas, None, hosted, None);
                if ax != 0.0 || bx <= 0.0 {
                    failures.push(format!(
                        "Flush translateX {label} hosted={hosted}: actual={ax} baseline={bx}"
                    ));
                }
            }
        }
    }

    // Descendant leaving the pixel grid (`scaleY(1.1)`) inside an on-grid
    // 100.25-dp scroller compares against the scroller's unsnapped layout clip.
    {
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100.25 height=200
        box position="sticky" top=0 width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=74.25 height=36 transform="scaleY(1.1)"
"#;
        for hosted in [true, false] {
            let (ax, bx) = run_on(
                src,
                (412., 800.),
                1.0,
                PainterChoice::Canvas,
                None,
                hosted,
                None,
            );
            if ax != 0.0 || bx <= 0.0 {
                failures.push(format!(
                    "Sticky scaleY 100.25 hosted={hosted}: actual={ax} baseline={bx}"
                ));
            }
        }
    }

    // A 1-px hosted editor placed outside its clip under cancelling scales or
    // scale(0.98) has zero visible pixels on Android and must scroll into view.
    for (label, src) in [
        (
            "cancelling scales 1px hosted",
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(2)"
        box transform-origin="0 0" transform="scale(0.5)"
          scroll testId="sc" width=100 height=200
            box position="relative" width=240 height=200
              input id="f" testId="f" position="absolute" left=83.8 top=10 width=0.1 height=36
"#,
        ),
        (
            "scale(0.98) 1px hosted",
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(0.98)"
        scroll testId="sc" width=100 height=200
          box position="relative" width=240 height=200
            input id="f" testId="f" position="absolute" left=83.8 top=10 width=0.1 height=36
"#,
        ),
        (
            "scale(2) overflowing hosted",
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      box transform-origin="0 0" transform="scale(2)"
        scroll testId="sc" width=100 height=200
          box position="relative" width=240 height=200
            input id="f" testId="f" position="absolute" left=10 top=10 width=140 height=36
"#,
        ),
    ] {
        let (ax, bx) = run_on(
            src,
            (412., 800.),
            1.0,
            PainterChoice::Canvas,
            None,
            true,
            None,
        );
        if (ax - bx).abs() > 1e-2 || bx < 10.0 {
            failures.push(format!("{label}: actual={ax} baseline={bx}"));
        }
    }

    // At 2.6x, left=10.2 width=74 places the Android editor at pixels 68..260
    // inside 0..260; the fully visible placement keeps scroll.x at 0.
    {
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10.2 top=10 width=74 height=36
"#;
        let (ax, bx) = run_on(
            src,
            (200., 800.),
            2.6,
            PainterChoice::Canvas,
            None,
            true,
            None,
        );
        if ax != 0.0 || bx <= 0.0 {
            failures.push(format!(
                "2.6x fully visible placement: actual={ax} baseline={bx}"
            ));
        }
    }

    assert!(
        failures.is_empty(),
        "Keyboard-inset regressions:\n{}",
        failures.join("\n")
    );
}

#[test]
fn keyboard_inset_off_grid_hosted_and_placed_fits() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let mut failures = Vec::new();
    let run_case =
        |source: &str, size: (f32, f32), scale: f32, choice: PainterChoice, hosted: bool| {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let mut actual = boot_choice(source, size, scale, choice);
            let mut baseline = boot_choice(source, size, scale, choice);
            if choice == PainterChoice::Cpu {
                actual.brush.enable_test_pixel_grid();
                baseline.brush.enable_test_pixel_grid();
            }
            let resting = plain_window(size, 0.);
            let typing = plain_window(size, 300.);
            for p in [&mut actual, &mut baseline] {
                assert_eq!(p.set_window(resting), None);
                ack(p);
            }
            let (sc, f) = (node_id(&actual, "sc"), node_id(&actual, "f"));
            let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));
            let before = hosted.then(|| reader_field_geometry(&mut actual, f, scale));

            assert_eq!(actual.set_focus(Some(f), 0.), None);
            assert_eq!(actual.set_window(typing), None);
            ack(&mut actual);
            ack(&mut actual);
            let after = before.map(|b| {
                actual
                    .reader_fields(scale)
                    .map_or(b, |words| reader_field_geometry_in(&words, f))
            });

            assert_eq!(baseline.set_window(typing), None);
            assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
            ack(&mut baseline);
            baseline.scroll_into(b_f, false, false, nearest);
            (
                actual.scroll_of(sc).0,
                baseline.scroll_of(b_sc).0,
                before,
                after,
            )
        };

    // Under `scaleX(0.9)` at `transform-origin: 0 0`, the CSS-transformed box
    // fits 0..96 while Android places the unscaled hosted EditText at pixels
    // 103..274 inside 0..252. Hosted reveals must scroll to expose it; painted
    // editors actually draw at 37.5..96 and stay put.
    {
        let scale = 2.625_f32;
        let size = (412.0, 800.0);
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=96 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=23.1 top=10 width=65 height=36 transform-origin="0 0" transform="scaleX(0.9)"
"#;
        for choice in [PainterChoice::Cpu, PainterChoice::Canvas] {
            let (ax, bx, before, after) = run_case(src, size, scale, choice, true);
            let (rect, clip) = before.unwrap();
            let (l, r) = (
                android_round(rect[0]),
                android_round(rect[0]) + android_round(rect[2]),
            );
            let clip_r = android_round(clip[0] + clip[2]);
            let after_fits = after
                .map(|(ar, ac)| android_reader_fits(ar, ac, size.0 * scale))
                .unwrap_or(false);
            if (l, r, clip_r) != (103, 274, 252)
                || (ax - bx).abs() > 1e-2
                || (bx - 14.4).abs() > 0.1
                || !after_fits
            {
                failures.push(format!(
                    "scaleX(0.9) hosted {choice:?}: before={l}..{r} clip_r={clip_r} actual={ax} baseline={bx} after_fits={after_fits}"
                ));
            }
            let (ax_p, bx_p, ..) = run_case(src, size, scale, choice, false);
            if ax_p != 0.0 || bx_p <= 0.0 {
                failures.push(format!(
                    "scaleX(0.9) painted {choice:?}: actual={ax_p} baseline={bx_p}"
                ));
            }
        }

        // Same clipped-EditText shape when width is an exact pixel multiple
        // (`64 * 2.625 = 168`) and when the unscaled EditText fits (`left=15`).
        for (label, left, width, expect_scroll) in [
            ("scaleX(0.9) exact-width clipped", "24", "64", true),
            ("scaleX(0.9) unscaled fits", "15", "65", false),
        ] {
            let src = format!(
                r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=96 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left={left} top=10 width={width} height=36 transform-origin="0 0" transform="scaleX(0.9)"
"#
            );
            let (ax, bx, ..) = run_case(&src, size, scale, PainterChoice::Canvas, true);
            let want = if expect_scroll { bx } else { 0.0 };
            if (ax - want).abs() > 1e-2 || bx <= 0.0 {
                failures.push(format!("{label}: actual={ax} baseline={bx} want={want}"));
            }
        }
    }

    // Under `scaleY(1.1)` at 2.625x, left=14 width=74.05 places the hosted
    // editor at pixels 79..273 flush with the 104-dp (273-px) clip; hosted
    // stays at 0 while painted (unsnapped 104.05 > 104) still scrolls.
    {
        let scale = 2.625_f32;
        let size = (412.0, 800.0);
        let src = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=104 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=14 top=10 width=74.05 height=36 transform="scaleY(1.1)"
"#;
        for choice in [PainterChoice::Cpu, PainterChoice::Canvas] {
            let (ax, bx, before, _) = run_case(src, size, scale, choice, true);
            let (rect, clip) = before.unwrap();
            let (l, r) = (
                android_round(rect[0]),
                android_round(rect[0]) + android_round(rect[2]),
            );
            let clip_r = android_round(clip[0] + clip[2]);
            if (l, r, clip_r) != (79, 273, 273)
                || !android_reader_fits(rect, clip, size.0 * scale)
                || ax != 0.0
                || bx <= 0.0
            {
                failures.push(format!(
                    "scaleY(1.1) hosted {choice:?}: before={l}..{r} clip_r={clip_r} actual={ax} baseline={bx}"
                ));
            }
            let (ax_p, bx_p, ..) = run_case(src, size, scale, choice, false);
            if (ax_p - bx_p).abs() > 1e-2 || bx_p <= 0.0 {
                failures.push(format!(
                    "scaleY(1.1) painted {choice:?}: actual={ax_p} baseline={bx_p}"
                ));
            }
        }
    }

    // Flush centered 308-dp scroller with `scaleY(1.1)` stays in place despite
    // the 1-px pixel-grid overshoot, and an off-grid editor fitting inside an
    // upward-snapped clip (`100.75 -> 101`) stays in place too.
    {
        let scale = 2.625_f32;
        let size = (1080.0 / scale, 2400.0 / scale);
        let centered_sy = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      column width=308 flex=1 min-height=0 align-self="center"
        scroll testId="sc" flex=1 min-height=0
          column padding="22px 16px 24px"
            row position="relative" height=52
              input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%" transform="scaleY(1.1)"
"#;
        for hosted in [true, false] {
            let (ax, bx, ..) = run_case(centered_sy, size, scale, PainterChoice::Canvas, hosted);
            if ax != 0.0 || bx <= 0.0 {
                failures.push(format!(
                    "centered scaleY(1.1) hosted={hosted}: actual={ax} baseline={bx}"
                ));
            }
        }

        let snapped_up = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100.75 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=74.9 height=36 transform="scaleY(1.1)"
"#;
        for hosted in [true, false] {
            let (ax, bx, ..) = run_case(
                snapped_up,
                (412.0, 800.0),
                1.0,
                PainterChoice::Canvas,
                hosted,
            );
            if ax != 0.0 || bx <= 0.0 {
                failures.push(format!(
                    "snapped-up 100.75 scaleY(1.1) hosted={hosted}: actual={ax} baseline={bx}"
                ));
            }
        }
    }

    assert!(
        failures.is_empty(),
        "Off-grid hosted/placed regressions:\n{}",
        failures.join("\n")
    );
}
