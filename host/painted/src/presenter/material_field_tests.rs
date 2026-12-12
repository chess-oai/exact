use super::*;

fn boot_at(source: &str, size: (f32, f32), scale: f32) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        size,
        scale,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.frame();
    p
}

fn has_ink_in(
    frame: &Pixmap,
    scale: f32,
    surface: [u8; 4],
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> bool {
    let px0 = ((x0 * scale).ceil().max(0.0) as u32).min(frame.width());
    let px1 = ((x1 * scale).floor().max(0.0) as u32).min(frame.width());
    let py0 = ((y0 * scale).ceil().max(0.0) as u32).min(frame.height());
    let py1 = ((y1 * scale).floor().max(0.0) as u32).min(frame.height());
    for py in py0..py1 {
        for px in px0..px1 {
            let c = frame.pixel(px, py).unwrap().demultiply();
            let got = [c.red(), c.green(), c.blue(), c.alpha()];
            if got != surface {
                return true;
            }
        }
    }
    false
}

#[test]
fn materials_textarea_placeholder_wraps_from_top_inset_while_input_stays_single_line() {
    if !material_process() {
        return;
    }
    let source = r##"component App
  view
    column padding=16 gap=12 width="100%" box-sizing="border-box"
      textarea rows=4 width="100%" box-sizing="border-box" placeholder="Write a long message describing the issue clearly so the placeholder wraps across multiple lines inside the field" testId="notes"
      textarea rows=4 width="100%" box-sizing="border-box" placeholder="Short" testId="short-notes"
      input width="100%" box-sizing="border-box" placeholder="Write a long message describing the issue clearly so the placeholder stays single-line" testId="single"
      input width="100%" box-sizing="border-box" placeholder="Short" testId="short-single"
"##;
    let scale = 2.0;
    let mut p = boot_at(source, (360., 900.), scale);
    let notes = id(&p, "notes");
    let short_notes = id(&p, "short-notes");
    let single = id(&p, "single");
    let short_single = id(&p, "short-single");

    for text_scale in [1.0, 2.0] {
        assert_eq!(p.set_text_scale(text_scale), None);
        let frame = p.frame();

        let notes_rect = p.rect_of(notes).unwrap();
        let inner_w = (notes_rect.2 - 32.0).max(0.0);
        let notes_label = p.field_texts(notes).unwrap().label.unwrap();
        let short_notes_label = p.field_texts(short_notes).unwrap().label.unwrap();

        assert!(
            notes_label.rect.2 <= inner_w + 0.5,
            "scale {text_scale}: textarea placeholder width {} exceeded inner width {inner_w}",
            notes_label.rect.2
        );
        assert!(
            notes_label.rect.3 > short_notes_label.rect.3 * 1.5,
            "scale {text_scale}: textarea placeholder did not wrap: {} vs single line {}",
            notes_label.rect.3,
            short_notes_label.rect.3
        );
        assert!(
            (notes_label.rect.0 - (notes_rect.0 + 16.0)).abs() < 0.5,
            "scale {text_scale}: textarea placeholder x {:?} expected {}",
            notes_label.rect,
            notes_rect.0 + 16.0
        );
        assert!(
            (notes_label.rect.1 - (notes_rect.1 + 16.0)).abs() < 0.5,
            "scale {text_scale}: textarea placeholder y {:?} expected top inset {}",
            notes_label.rect,
            notes_rect.1 + 16.0
        );

        let bg = frame
            .pixel(
                ((notes_rect.0 + 4.0) * scale) as u32,
                ((notes_rect.1 + 4.0) * scale) as u32,
            )
            .unwrap()
            .demultiply();
        let surface = [bg.red(), bg.green(), bg.blue(), bg.alpha()];
        let band_bottom =
            (notes_label.rect.1 + notes_label.rect.3).min(notes_rect.1 + notes_rect.3 - 4.0);
        assert!(
            !has_ink_in(
                &frame,
                scale,
                surface,
                notes_rect.0 + 2.0,
                notes_label.rect.1,
                notes_rect.0 + 14.0,
                band_bottom,
            ),
            "scale {text_scale}: placeholder ink leaked into left padding"
        );
        assert!(
            !has_ink_in(
                &frame,
                scale,
                surface,
                notes_rect.0 + notes_rect.2 - 14.0,
                notes_label.rect.1,
                notes_rect.0 + notes_rect.2 - 2.0,
                band_bottom,
            ),
            "scale {text_scale}: placeholder ink leaked into right padding"
        );
        let line1_end = notes_label.rect.1 + short_notes_label.rect.3;
        assert!(
            has_ink_in(
                &frame,
                scale,
                surface,
                notes_rect.0 + 16.0,
                notes_label.rect.1,
                notes_rect.0 + notes_rect.2 - 16.0,
                line1_end,
            ),
            "scale {text_scale}: missing placeholder ink on first line"
        );
        assert!(
            has_ink_in(
                &frame,
                scale,
                surface,
                notes_rect.0 + 16.0,
                line1_end,
                notes_rect.0 + notes_rect.2 - 16.0,
                band_bottom,
            ),
            "scale {text_scale}: missing placeholder ink on wrapped second line"
        );

        // Single-line input keeps its unconstrained, vertically centred resting label.
        let single_rect = p.rect_of(single).unwrap();
        let single_inner_w = (single_rect.2 - 32.0).max(0.0);
        let single_label = p.field_texts(single).unwrap().label.unwrap();
        let short_single_label = p.field_texts(short_single).unwrap().label.unwrap();
        assert!(
            (single_label.rect.3 - short_single_label.rect.3).abs() < 0.5,
            "scale {text_scale}: single-line input placeholder should stay one line: {:?} vs {:?}",
            single_label.rect,
            short_single_label.rect
        );
        assert!(
            single_label.rect.2 > single_inner_w,
            "scale {text_scale}: single-line input placeholder should remain unconstrained: {} <= {single_inner_w}",
            single_label.rect.2
        );
        let expected_y = single_rect.1 + (single_rect.3 - single_label.rect.3) / 2.0;
        assert!(
            (single_label.rect.1 - expected_y).abs() < 0.5,
            "scale {text_scale}: single-line input placeholder y {} != centred {expected_y}",
            single_label.rect.1
        );
    }

    // Focusing floats the textarea label to a single line in the top band; blurring restores wrapping.
    assert_eq!(p.set_text_scale(1.0), None);
    p.frame();
    let notes_rect = p.rect_of(notes).unwrap();
    let short_h = p.field_texts(short_notes).unwrap().label.unwrap().rect.3;
    assert!(p.set_focus(Some(notes), 100.0).is_none());
    p.tick(100.0);
    p.frame();
    p.tick(300.0);
    p.frame();
    let floated = p.field_texts(notes).unwrap().label.unwrap();
    assert!(
        floated.rect.3 < short_h,
        "floated textarea label should shrink to one line: {:?} vs {short_h}",
        floated.rect
    );
    assert!(
        floated.rect.1 < notes_rect.1 + 16.0,
        "floated textarea label should sit above resting inset: {:?} vs {}",
        floated.rect,
        notes_rect.1 + 16.0
    );

    assert!(p.set_focus(None, 400.0).is_none());
    p.tick(400.0);
    p.frame();
    p.tick(600.0);
    p.frame();
    let rested = p.field_texts(notes).unwrap().label.unwrap();
    assert!(
        rested.rect.3 > short_h * 1.5,
        "blurred textarea label should wrap again: {:?} vs {short_h}",
        rested.rect
    );
    assert!((rested.rect.1 - (notes_rect.1 + 16.0)).abs() < 0.5);
}

#[test]
fn materials_rtl_textarea_placeholder_wraps_and_aligns_to_right_inset() {
    if !material_process() {
        return;
    }
    let source = r##"component App
  view
    column padding=16 gap=12 width="100%" box-sizing="border-box"
      textarea rows=4 width="100%" box-sizing="border-box" direction="rtl" placeholder="Short" testId="rtl-short"
      textarea rows=4 width="100%" box-sizing="border-box" direction="rtl" placeholder="Write a long message describing the issue clearly so the RTL placeholder wraps inside the field" testId="rtl-long"
"##;
    let scale = 2.0;
    let mut p = boot_at(source, (360., 600.), scale);
    let frame = p.frame();

    let short_id = id(&p, "rtl-short");
    let short_rect = p.rect_of(short_id).unwrap();
    let short_label = p.field_texts(short_id).unwrap().label.unwrap();
    let bg = frame
        .pixel(
            ((short_rect.0 + 4.0) * scale) as u32,
            ((short_rect.1 + 4.0) * scale) as u32,
        )
        .unwrap()
        .demultiply();
    let surface = [bg.red(), bg.green(), bg.blue(), bg.alpha()];
    let mid_x = short_rect.0 + short_rect.2 / 2.0;
    assert!(
        !has_ink_in(
            &frame,
            scale,
            surface,
            short_rect.0 + 16.0,
            short_label.rect.1,
            mid_x,
            short_label.rect.1 + short_label.rect.3,
        ),
        "short RTL textarea placeholder should align to the right edge, not the left"
    );
    assert!(
        has_ink_in(
            &frame,
            scale,
            surface,
            mid_x,
            short_label.rect.1,
            short_rect.0 + short_rect.2 - 16.0,
            short_label.rect.1 + short_label.rect.3,
        ),
        "short RTL textarea placeholder ink missing near right inset"
    );

    let long_id = id(&p, "rtl-long");
    let long_rect = p.rect_of(long_id).unwrap();
    let long_inner_w = (long_rect.2 - 32.0).max(0.0);
    let long_label = p.field_texts(long_id).unwrap().label.unwrap();
    assert!(
        long_label.rect.2 <= long_inner_w + 0.5,
        "RTL textarea placeholder width {} exceeded inner width {long_inner_w}",
        long_label.rect.2
    );
    assert!(
        long_label.rect.3 > short_label.rect.3 * 1.5,
        "RTL textarea placeholder did not wrap: {} vs {}",
        long_label.rect.3,
        short_label.rect.3
    );
    assert!((long_label.rect.1 - (long_rect.1 + 16.0)).abs() < 0.5);
}
