//! Keyboard-inset and focus reveal rules on painted hosts (#3514).
use super::*;

#[path = "reveal_tests/caret_and_clip.rs"]
mod caret_and_clip;
#[path = "reveal_tests/centered_field.rs"]
mod centered_field;

fn boot_at(source: &str, size: (f32, f32), scale: f32) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        size,
        scale,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn boot(source: &str) -> Presenter<()> {
    boot_at(source, (400., 800.), 1.)
}

fn node_id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn host_stub_fields(scale: f32) -> impl Drop {
    struct StubMetrics;
    impl crate::fields::FieldMetrics for StubMetrics {
        fn measure(&self, f: &crate::fields::FieldFace, t: &str, w: Option<f32>) -> [f32; 3] {
            [
                w.unwrap_or(t.chars().count() as f32 * f.size * 0.5),
                f.size * 1.25,
                f.size,
            ]
        }
    }
    static METRICS: StubMetrics = StubMetrics;
    crate::fields::host_here(&METRICS, scale)
}

fn nearest(t: Rect4, p: Rect4) -> (f32, f32) {
    (
        aligned("nearest", t.0, t.0 + t.2, p.0, p.2) - p.0,
        aligned("nearest", t.1, t.1 + t.3, p.1, p.3) - p.1,
    )
}

fn plain_window(size: (f32, f32), keyboard: f32) -> Window {
    Window {
        size,
        bars: [0.; 4],
        cutout: [0.; 4],
        keyboard: [0., 0., keyboard, 0.],
        gestures: [0.; 4],
    }
}

fn six_cell_code_source(
    in_scroll: bool,
    spacer: u32,
    extra_scroll: &str,
    extra_input: &str,
) -> String {
    let lead = if spacer > 0 {
        format!("          box height={spacer}\n")
    } else {
        String::new()
    };
    let column = format!(
        r#"        column testId="col" padding="22px 16px 24px" gap=16
{lead}          text "Enter code" testId="heading"
          row testId="cells" position="relative" gap=8 height=52
            box flex=1 min-width=0 height=52
            box flex=1 min-width=0 height=52
            box flex=1 min-width=0 height=52
            box flex=1 min-width=0 height=52
            box flex=1 min-width=0 height=52
            box flex=1 min-width=0 height=52
            input id="code" testId="code" value=code input=edit {extra_input} position="absolute" inset=0 width="100%" height="100%" opacity=0
          text "Below" testId="below"
"#
    );
    let body = if in_scroll {
        format!("      scroll testId=\"sc\" flex=1 min-height=0 {extra_scroll}\n{column}")
    } else {
        column.replace("        column", "      column")
    };
    format!(
        r#"component App
  state code = ""
  action edit(v: string)
    code = v
  action focusCode
    focus("code")
  view
    column width="100%" height="100%" viewport-fit="cover"
      button "Focus" press=focusCode testId="focus-btn" height=40
{body}"#
    )
}

#[test]
fn keyboard_inset_keeps_vertical_scroll_horizontally_still_for_code_overlay_input() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let resting = plain_window((412., 800.), 0.);
    let typing = plain_window((412., 800.), 300.);

    // Issue #3514 shape in a vertical scroll, immediate and attached-display
    // (Android's path), near the top and below the rising keyboard.
    for (attached, spacer) in [(false, 0), (true, 0), (false, 520)] {
        let mut p = boot_at(
            &six_cell_code_source(true, spacer, "", ""),
            (412., 800.),
            1.,
        );
        assert_eq!(p.set_window(resting), None);
        if attached {
            ack(&mut p);
        } else {
            p.frame();
        }
        let sc = node_id(&p, "sc");
        let col = node_id(&p, "col");
        let code = node_id(&p, "code");
        let col_before = p.rect_of(col).unwrap();
        assert_eq!(col_before.0, 0.0);

        assert_eq!(p.set_focus(Some(code), 0.), None);
        assert_eq!(p.set_window(typing), None);
        if attached {
            ack(&mut p);
            ack(&mut p);
        } else {
            p.frame();
        }
        p.type_text(code, "1234").unwrap();
        p.frame();

        assert_eq!(
            p.scroll_of(sc).0,
            0.0,
            "attached={attached}, spacer={spacer}: keyboard inset must not shift scroll sideways"
        );
        let col_after = p.rect_of(col).unwrap();
        assert_eq!(
            col_after.0, col_before.0,
            "attached={attached}, spacer={spacer}: column x moved from {} to {}",
            col_before.0, col_after.0
        );
        if spacer > 0 {
            assert!(
                p.scroll_of(sc).1 > 0.0,
                "field covered by the keyboard still scrolls vertically into view"
            );
        } else {
            assert_eq!(p.scroll_of(sc).1, 0.0);
            assert_eq!(col_after, col_before);
        }
        assert_eq!(p.field_text(code), "1234");
    }

    // Same field outside a scroll stays in place.
    let mut outside = boot_at(&six_cell_code_source(false, 0, "", ""), (412., 800.), 1.);
    assert_eq!(outside.set_window(resting), None);
    outside.frame();
    let col = node_id(&outside, "col");
    let code = node_id(&outside, "code");
    let col_before = outside.rect_of(col).unwrap();
    assert_eq!(outside.set_focus(Some(code), 0.), None);
    assert_eq!(outside.set_window(typing), None);
    outside.type_text(code, "1234").unwrap();
    outside.frame();
    assert_eq!(outside.page.0, 0.0);
    assert_eq!(outside.rect_of(col).unwrap(), col_before);
    assert_eq!(outside.field_text(code), "1234");

    // With appearance="none" or box-sizing="border-box", even explicit focus()
    // keeps horizontal scroll at 0.
    for extra in [r#"appearance="none""#, r#"box-sizing="border-box""#] {
        let mut p = boot_at(&six_cell_code_source(true, 0, "", extra), (412., 800.), 1.);
        assert_eq!(p.set_window(resting), None);
        p.frame();
        let sc = node_id(&p, "sc");
        let col = node_id(&p, "col");
        let btn = node_id(&p, "focus-btn");
        let code = node_id(&p, "code");
        let col_before = p.rect_of(col).unwrap();
        p.tap(btn).unwrap();
        p.run_commands(|| ());
        p.type_text(code, "5678").unwrap();
        p.frame();
        assert_eq!(p.scroll_of(sc), (0.0, 0.0), "{extra}");
        assert_eq!(p.rect_of(col).unwrap(), col_before, "{extra}");
    }

    // Android pixel grid at 416 dpi (scale 2.6, 1080-pixel viewport) and scales
    // 1, 2, 2.625 (420 dpi) and 3, for both painted and hosted Material fields
    // and for a bordered scroll container.
    let densities = [
        (412.0, 1.0, ""),
        (412.0, 2.0, ""),
        (1080.0 / 2.6, 2.6, ""),
        (1080.0 / 2.6, 2.6, r#"border="2px solid #cccccc""#),
        (1080.0 / 2.625, 2.625, ""),
        (1080.0 / 3.0, 3.0, ""),
        (412.0, 3.0, ""),
    ];
    for hosted in [false, true] {
        for (width, scale, extra_scroll) in densities {
            let _hosted = hosted.then(|| host_stub_fields(scale));
            let source = six_cell_code_source(true, 0, extra_scroll, "");
            let mut p = boot_at(&source, (width, 800.), scale);
            p.brush.enable_test_pixel_grid();
            let win = plain_window((width, 800.), 0.);
            assert_eq!(p.set_window(win), None);
            ack(&mut p);
            let (sc, col, code) = (node_id(&p, "sc"), node_id(&p, "col"), node_id(&p, "code"));
            assert_eq!(p.brush.field_text.contains_key(&code), !hosted);
            let col_before = p.rect_of(col).unwrap();

            assert_eq!(p.set_focus(Some(code), 0.), None);
            assert_eq!(p.set_window(plain_window((width, 800.), 300.)), None);
            ack(&mut p);
            ack(&mut p);

            assert_eq!(
                p.scroll_of(sc).0,
                0.0,
                "hosted={hosted} width={width} scale={scale} scroll={extra_scroll}"
            );
            assert_eq!(
                p.rect_of(col).unwrap().0,
                col_before.0,
                "hosted={hosted} width={width} scale={scale} scroll={extra_scroll}"
            );
        }
    }
}

#[test]
fn focus_move_still_reveals_horizontally_overflowing_input_in_wide_scroll() {
    let source = r#"component App
  action focusFar
    focus("far")
  view
    column width=300 height=200
      button "Go" press=focusFar testId="go" height=32
      scroll testId="sc" width=300 height=160
        row width=900 height=100 align-items="center"
          input id="near" testId="near" width=120 height=36 box-sizing="border-box"
          box width=520 height=36
          input id="far" testId="far" width=160 height=36 box-sizing="border-box"
"#;
    let mut p = boot(source);
    p.frame();
    let (sc, go, far) = (node_id(&p, "sc"), node_id(&p, "go"), node_id(&p, "far"));
    assert_eq!(p.scroll_of(sc), (0.0, 0.0));
    p.tap(go).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(p.focus(), Some(far));
    let off = p.scroll_of(sc);
    assert!(off.0 > 400.0 && off.0 <= 600.0, "got {off:?}");
    let rect = p.rect_of(far).unwrap();
    assert!(rect.0 >= 0.0 && rect.0 + rect.2 <= 300.0, "{rect:?}");
}

#[test]
fn nested_scrollers_relayout_and_iframes_match_main_when_rule_does_not_apply() {
    // 1. Nested scrollers (100-pt inner inside 150-pt outer, 500-pt input at
    // `left="calc(800px - 100vh)"`, keyboard reduces height 800 -> 400).
    let nested = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="outer" width=150 height=200
        box position="relative" width=600 height=200
          scroll testId="inner" width=100 height=160
            box position="relative" width=1000 height=160
              input id="wide" testId="wide" position="absolute" left="calc(800px - 100vh)" top=10 width=500 height=36 box-sizing="border-box"
"#;
    let resting = plain_window((600., 800.), 0.);
    let typing = plain_window((600., 800.), 400.);
    for (attached, hosted) in [(false, false), (true, false), (false, true), (true, true)] {
        let _hosted = hosted.then(|| host_stub_fields(1.0));
        let mut actual = boot_at(nested, (600., 800.), 1.);
        let mut baseline = boot_at(nested, (600., 800.), 1.);
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            if attached {
                ack(p);
            } else {
                p.frame();
            }
        }
        let (outer, inner, wide) = (
            node_id(&actual, "outer"),
            node_id(&actual, "inner"),
            node_id(&actual, "wide"),
        );
        assert_eq!(actual.set_focus(Some(wide), 0.), None);
        assert_eq!(actual.set_window(typing), None);
        if attached {
            ack(&mut actual);
            ack(&mut actual);
        } else {
            actual.frame();
        }

        // Main's exact path: resize without focus (no automatic reveal), focus,
        // paint, then run `scroll_into` with `nearest`.
        let (b_outer, b_inner, b_wide) = (
            node_id(&baseline, "outer"),
            node_id(&baseline, "inner"),
            node_id(&baseline, "wide"),
        );
        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_wide), 0.), None);
        if attached {
            ack(&mut baseline);
        } else {
            baseline.frame();
        }
        baseline.scroll_into(b_wide, false, false, nearest);
        if !attached {
            baseline.frame();
        }

        assert_eq!(
            actual.scroll_of(inner),
            baseline.scroll_of(b_inner),
            "attached={attached} hosted={hosted}: inner must equal main"
        );
        assert_eq!(
            actual.scroll_of(outer),
            baseline.scroll_of(b_outer),
            "attached={attached} hosted={hosted}: outer must equal main"
        );
        assert_eq!(actual.scroll_of(inner).0, 400.0);
        assert_eq!(actual.scroll_of(outer).0, 0.0);
        if !hosted {
            let caret = actual.caret_frame().unwrap();
            assert!(
                caret.0 >= 0.0 && caret.0 + caret.2 <= 100.0,
                "attached={attached}: caret escaped inner scroller: {caret:?}"
            );
        }
    }

    // 2. `50vh` scroller narrowing 400 -> 250 on keyboard rise: painted and
    // hosted fields that no longer fit horizontally match main exactly.
    let relayout = r#"component App
  state text = ""
  action edit(v: string)
    text = v
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width="50vh" height="100%"
        box position="relative" width=500 height=200
          input id="right" testId="right" value=text input=edit position="absolute" left=300 top=10 width=70 height=36 box-sizing="border-box"
          input id="mid" testId="mid" value=text input=edit position="absolute" left=200 top=60 width=170 height=36 box-sizing="border-box"
          input id="wide" testId="wide" value=text input=edit position="absolute" left=0 top=110 width=400 height=36 box-sizing="border-box"
"#;
    let narrow = plain_window((600., 800.), 300.);
    for hosted in [false, true] {
        let _hosted = hosted.then(|| host_stub_fields(1.0));
        let mut p = boot_at(relayout, (600., 800.), 1.);
        assert_eq!(p.set_window(resting), None);
        p.frame();
        let sc = node_id(&p, "sc");
        for (name, expected_x) in [("right", 120.0), ("mid", 120.0), ("wide", 0.0)] {
            let field = node_id(&p, name);
            assert_eq!(p.set_window(resting), None);
            p.scroll_to(sc, (0., 0.));
            assert_eq!(p.set_focus(Some(field), 0.), None);
            if !hosted && name == "mid" {
                p.type_text(field, "abcdefghijkl").unwrap();
            }
            p.frame();
            assert_eq!(p.set_window(narrow), None);
            p.frame();
            assert_eq!(
                p.scroll_of(sc).0,
                expected_x,
                "hosted={hosted} field={name}"
            );
        }
    }

    // 3. Non-field target (Android iframe focused before or during keyboard):
    // matches main's two-axis `nearest` alignment without emitting `scrollend`.
    for before_keyboard in [false, true] {
        for (left, width, expected_x) in [(300, 200, 100.0), (400, 400, 400.0)] {
            let source = format!(
                r#"component App
  state ends = 0
  action ended
    ends = ends + 1
  view
    main width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=400 height=200 scrollend=ended
        box position="relative" width=800 height=200
          iframe testId="frame" src="https://example.com/" position="absolute" left={left} top=10 width={width} height=120
"#
            );
            let mut p = boot(&source);
            let rest = plain_window((400., 800.), 0.);
            let kb = plain_window((400., 800.), 300.);
            assert_eq!(p.set_window(if before_keyboard { rest } else { kb }), None);
            p.frame();
            let sc = node_id(&p, "sc");
            let (frame, key) = {
                let k = p.host().kernel();
                let f = k.node_by_key(k.find_by_test_id("frame")[0]).unwrap();
                (f.id, f.key)
            };
            let session = p.brush.native_session;
            p.reader_frame_focused(frame, key, session, true);
            if before_keyboard {
                assert_eq!(p.set_window(kb), None);
            }
            p.frame();
            assert_eq!(p.scroll_of(sc).0, expected_x);
            let rect = p.box_of(frame).unwrap().rect;
            assert!(rect.0 >= 0.0 && rect.0 + rect.2 <= 400.0, "{rect:?}");
            assert_eq!(
                p.host().runner().slot("ends"),
                Some(&exact_plan::Value::Number(0.0)),
                "reader_frame_focused must not emit scrollend"
            );
        }
    }
}

#[test]
fn differential_keyboard_and_focus_reveals_stay_in_bounds_and_match_main() {
    let mut seed: u64 = 0x3514_cafe_beef_0001;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let overflows = ["visible", "auto", "scroll", "hidden", "clip"];
    let scales = [1.0, 2.0, 2.6, 3.0];
    let translations = [
        (0.0_f32, 0.0_f32),
        (0.0, 0.496),
        (0.0, 0.504),
        (0.6, 0.6),
        (0.4, 0.2),
    ];
    let resting = plain_window((600., 600.), 0.);
    let typing = plain_window((600., 600.), 220.);

    let (mut suppressed, mut outer_clipped, mut scrolled, mut rtl_carets, mut focus_div) =
        (0usize, 0usize, 0usize, 0usize, 0usize);
    for i in 0..64 {
        let nested = (i % 4) == 3;
        let rtl = (i % 5) == 1;
        let hosted = (i % 6) == 2 || matches!(i, 15 | 19 | 47);
        let sw = 160 + (next() % 260) as u32;
        let sh = 140 + (next() % 240) as u32;
        let exact_fit_column = (i % 3) == 0 || nested;
        let outer_w = if nested {
            if (i % 8) == 3 {
                sw.saturating_sub(12)
            } else {
                sw + 20
            }
        } else {
            0
        };
        let cw = if exact_fit_column {
            sw
        } else {
            80 + (next() % 520) as u32
        };
        let ch = 80 + (next() % 520) as u32;
        let pad = if exact_fit_column {
            14 + (next() % 12) as u32
        } else {
            (next() % 24) as u32
        };
        let ox = if exact_fit_column {
            "auto"
        } else {
            overflows[(next() as usize) % overflows.len()]
        };
        let oy = overflows[(next() as usize) % overflows.len()];
        let ix = (next() % cw.max(1) as u64) as u32;
        let iy = (next() % ch.max(1) as u64) as u32;
        let iw = 40 + (next() % 220) as u32;
        let ih = 28 + (next() % 60) as u32;
        let abs = exact_fit_column || (next() & 1) == 1;
        let inset_full = exact_fit_column || (abs && (next() & 1) == 1);
        let bare = !exact_fit_column && (next() & 1) == 1;
        let border_box = !exact_fit_column && (next() & 1) == 1;
        let opacity0 = !rtl && (next() & 1) == 1;
        let (stx, ftx) = if (i % 7) == 0 {
            translations[(i / 7) % translations.len()]
        } else {
            (0.0, 0.0)
        };
        let scale = if stx != 0.0 || ftx != 0.0 {
            1.0
        } else {
            scales[i % scales.len()]
        };
        let use_grid = scale > 1.0 || stx != 0.0 || ftx != 0.0 || hosted;
        let right_border = if !nested && (i % 11) == 0 { 6 } else { 0 };
        let mut attrs = String::new();
        if bare {
            attrs.push_str(r#" appearance="none""#);
        }
        if border_box {
            attrs.push_str(r#" box-sizing="border-box""#);
        }
        if opacity0 {
            attrs.push_str(" opacity=0");
        }
        if rtl {
            attrs.push_str(r#" direction="rtl" text-align="right" value="1""#);
        }
        if ftx != 0.0 {
            attrs.push_str(&format!(r#" transform="translateX({ftx}px)""#));
        }
        let sc_extra = format!(
            "{}{}",
            if stx != 0.0 {
                format!(r#" transform="translateX({stx}px)""#)
            } else {
                String::new()
            },
            if right_border > 0 {
                format!(
                    r##" box-sizing="border-box" border-width=0 border-right-width={right_border} border-style="solid" border-color="#000000""##
                )
            } else {
                String::new()
            }
        );
        let field = if inset_full {
            format!(
                r#"row position="relative" width="100%" height={ih}
            input id="f" testId="f" position="absolute" inset=0 width="100%" height="100%"{attrs}"#
            )
        } else if abs {
            format!(
                r#"input id="f" testId="f" position="absolute" left={ix} top={iy} width={iw} height={ih}{attrs}"#
            )
        } else {
            format!(r#"input id="f" testId="f" width={iw} height={ih}{attrs}"#)
        };
        let inner_scroll = format!(
            r#"      scroll testId="sc" width={sw} height={sh} overflow-x="{ox}" overflow-y="{oy}"{sc_extra}
        column position="relative" width={cw} height={ch} padding={pad} box-sizing="border-box"
          {field}"#
        );
        let body = if nested {
            let indented = inner_scroll
                .lines()
                .map(|l| format!("  {l}"))
                .collect::<Vec<_>>()
                .join("\n");
            format!("      scroll testId=\"outer\" width={outer_w} height=260\n{indented}")
        } else {
            inner_scroll
        };
        let source = format!(
            r#"component App
  action go
    focus("f")
  view
    column width=600 height=600 viewport-fit="cover"
      button "Go" press=go testId="go" height=24
{body}
"#
        );
        let _hosted = hosted.then(|| host_stub_fields(scale));
        let mut actual = boot_at(&source, (600., 600.), scale);
        let mut baseline = boot_at(&source, (600., 600.), scale);
        if use_grid {
            actual.brush.enable_test_pixel_grid();
            baseline.brush.enable_test_pixel_grid();
        }
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            p.frame();
        }
        let (sc, go, f) = (
            node_id(&actual, "sc"),
            node_id(&actual, "go"),
            node_id(&actual, "f"),
        );
        let outer = nested.then(|| node_id(&actual, "outer"));
        let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));
        let b_outer = nested.then(|| node_id(&baseline, "outer"));
        let assert_in_bounds = |p: &Presenter<()>, id: ViewId, phase: &str| {
            let limits = p.collection_scroll_limits();
            let bounds = p.scroll_bounds_of(id, &limits).unwrap();
            let off = p.scroll_of(id);
            let (min_x, max_x) = (bounds.min.0.min(0.0), bounds.max.0.max(0.0));
            let (min_y, max_y) = (bounds.min.1.min(0.0), bounds.max.1.max(0.0));
            assert!(
                off.0 >= min_x && off.0 <= max_x && off.1 >= min_y && off.1 <= max_y,
                "case {i} ({phase}): off={off:?} outside x=[{min_x},{max_x}] y=[{min_y},{max_y}]"
            );
            if matches!(bounds.axes.0, Overflow::Clip | Overflow::Visible) {
                assert_eq!(off.0, 0.0, "case {i} ({phase}): non-scrolling x moved");
            }
            if matches!(bounds.axes.1, Overflow::Clip | Overflow::Visible) {
                assert_eq!(off.1, 0.0, "case {i} ({phase}): non-scrolling y moved");
            }
        };

        assert_eq!(actual.set_focus(Some(f), 0.), None);
        actual.frame();
        assert_eq!(actual.set_window(typing), None);
        actual.frame();

        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
        baseline.frame();
        let fits = if hosted {
            let (field_px, clip_px) = reader_field_geometry(&mut baseline, b_f, scale);
            android_reader_fits(field_px, clip_px, 600.0 * scale)
        } else {
            let f_box = baseline.box_of(b_f).unwrap();
            let (cl_pt, cr_pt) = match f_box.clip {
                Some(c) => (c.0.max(0.0), (c.0 + c.2).min(600.0)),
                None => (0.0, 600.0),
            };
            let caret_fits = baseline.brush.field_text.get(&b_f).is_none_or(|field| {
                let c = field.caret_frame(baseline.field_cursor(b_f));
                c.2 <= 0.0 || (c.0 >= cl_pt - 1e-3 && c.0 + c.2 <= cr_pt + 1e-3)
            });
            let (ex, ew) = {
                let k = baseline.host().kernel();
                let node = k.node(b_f).unwrap();
                let (cx, cw) = node
                    .field_content_rect()
                    .map(|c| (node.frame.x + c.x, c.width))
                    .unwrap_or_else(|| {
                        let (cx, _, cw, _) = exact_kernel::svg::scene::content_box(k, &node);
                        (node.frame.x + cx, cw)
                    });
                if use_grid {
                    let px = |v: f32| ((f64::from(v * scale) * 64.0).round() / 64.0 + 0.5).floor();
                    let x0 = px(cx);
                    let w = match px(cx + cw) - x0 {
                        0.0 if f64::from(cw) * f64::from(scale) > 1.0 / 16.0 => 1.0,
                        d => d,
                    };
                    (
                        (x0 / f64::from(scale)) as f32 + stx + ftx,
                        (w / f64::from(scale)) as f32,
                    )
                } else {
                    (cx + stx + ftx, cw)
                }
            };
            if ew <= 0.0 || !caret_fits {
                false
            } else if use_grid {
                let (at_x, w) = (android_round(ex * scale), android_round(ew * scale));
                let (cl, cr) = match f_box.clip {
                    Some(c) => (
                        (c.0 * scale).max(0.0),
                        (c.0 * scale + c.2 * scale).min(600.0 * scale),
                    ),
                    None => (0.0, 600.0 * scale),
                };
                let (left, right) = ((at_x as f32).max(cl), ((at_x + w) as f32).min(cr));
                w > 0
                    && right > left
                    && android_round(left) == at_x
                    && android_round(right - left) == w
            } else {
                cr_pt > cl_pt && ex >= cl_pt - 1e-3 && ex + ew <= cr_pt + 1e-3
            }
        };
        baseline.scroll_into(b_f, false, false, nearest);
        baseline.frame();

        assert_in_bounds(&actual, sc, "keyboard");
        if let Some(o) = outer {
            assert_in_bounds(&actual, o, "keyboard-outer");
        }
        assert_eq!(
            actual.scroll_of(sc).1,
            baseline.scroll_of(b_sc).1,
            "case {i}: y"
        );
        assert_eq!(actual.page.1, baseline.page.1, "case {i}: page.y");
        if let (Some(o), Some(bo)) = (outer, b_outer) {
            assert_eq!(
                actual.scroll_of(o).1,
                baseline.scroll_of(bo).1,
                "case {i}: outer.y"
            );
            assert_eq!(
                actual.scroll_of(o).0,
                if fits { 0.0 } else { baseline.scroll_of(bo).0 },
                "case {i}: outer.x (fits={fits})"
            );
        }
        if baseline.scroll_of(b_sc).0 != 0.0 {
            if fits {
                suppressed += 1;
            } else {
                scrolled += 1;
                if nested && outer_w < sw {
                    outer_clipped += 1;
                }
            }
        }
        assert_eq!(
            actual.scroll_of(sc).0,
            if fits {
                0.0
            } else {
                baseline.scroll_of(b_sc).0
            },
            "case {i}: x (fits={fits})"
        );
        assert_eq!(
            actual.page.0,
            if fits { 0.0 } else { baseline.page.0 },
            "case {i}: page.x (fits={fits})"
        );
        if !hosted && baseline.caret_frame().is_some() {
            assert!(
                actual.caret_frame().is_some(),
                "case {i}: hid caret main kept visible ({:?})",
                baseline.caret_frame()
            );
            if rtl {
                rtl_carets += 1;
            }
        }

        assert_eq!(actual.set_window(resting), None);
        assert_eq!(actual.set_focus(None, 1.), None);
        actual.scroll_to(sc, (0., 0.));
        if let Some(o) = outer {
            actual.scroll_to(o, (0., 0.));
        }
        actual.frame();

        assert_eq!(baseline.set_window(resting), None);
        assert_eq!(baseline.set_focus(None, 1.), None);
        baseline.scroll_to(b_sc, (0., 0.));
        if let Some(bo) = b_outer {
            baseline.scroll_to(bo, (0., 0.));
        }
        baseline.frame();
        baseline.scroll_into(b_f, false, true, nearest);
        baseline.frame();

        actual.tap(go).unwrap();
        actual.run_commands(|| ());
        actual.frame();
        assert_in_bounds(&actual, sc, "focus");
        assert_eq!(
            actual.scroll_of(sc),
            baseline.scroll_of(b_sc),
            "case {i}: focus"
        );
        if let (Some(o), Some(bo)) = (outer, b_outer) {
            assert_eq!(
                actual.scroll_of(o),
                baseline.scroll_of(bo),
                "case {i}: focus outer"
            );
        }
        if fits && baseline.scroll_of(b_sc).0 != 0.0 {
            focus_div += 1;
        }
    }
    assert!(
        suppressed > 0 && outer_clipped > 0 && scrolled > 0 && rtl_carets > 0 && focus_div > 0,
        "coverage: suppressed={suppressed}, outer_clipped={outer_clipped}, scrolled={scrolled}, rtl_carets={rtl_carets}, focus_div={focus_div}"
    );
}

fn ack(p: &mut Presenter<()>) {
    let f = p.display_frame().unwrap();
    assert!(p.display_complete(&f));
}

fn android_round(v: f32) -> i32 {
    (f64::from(v) + 0.5).floor() as i32
}

/// Whether Android's `Fields.kt` (`told`/`position`) leaves the editor
/// horizontally unclipped inside `clip_px` and the screen width `vw_px`.
fn android_reader_fits(field_px: [f32; 4], clip_px: [f32; 4], vw_px: f32) -> bool {
    let at_x = android_round(field_px[0]);
    let w = android_round(field_px[2]).max(0);
    w > 0 && android_reader_visible_x(field_px, clip_px, vw_px) == Some((at_x, at_x + w))
}

fn android_reader_visible_x(
    field_px: [f32; 4],
    clip_px: [f32; 4],
    vw_px: f32,
) -> Option<(i32, i32)> {
    let at_x = android_round(field_px[0]);
    let w = android_round(field_px[2]).max(0);
    let (cl, cr) = if clip_px[2] >= 0.0 {
        (clip_px[0].max(0.0), (clip_px[0] + clip_px[2]).min(vw_px))
    } else {
        (0.0, vw_px)
    };
    let (left, right) = ((at_x as f32).max(cl), ((at_x + w) as f32).min(cr));
    let width = android_round(right - left);
    (right > left && width > 0).then(|| (android_round(left), android_round(left) + width))
}

fn reader_field_geometry(p: &mut Presenter<()>, id: ViewId, scale: f32) -> ([f32; 4], [f32; 4]) {
    let words = p.reader_fields(scale).expect("hosted field statement");
    reader_field_geometry_in(&words, id)
}

fn reader_field_geometry_in(words: &[i32], id: ViewId) -> ([f32; 4], [f32; 4]) {
    let px =
        |at: usize| -> [f32; 4] { std::array::from_fn(|i| f32::from_bits(words[at + i] as u32)) };
    let skip_str = |at: usize| -> usize { at + 1 + (words[at] as usize).div_ceil(4) };
    let mut at = 1;
    for _ in 0..words[0] {
        let field_id = words[at] as ViewId;
        let flags = words[at + 2];
        let rect = px(at + 4);
        let clip = px(at + 8);
        let look = skip_str(at + 13);
        let mut next = look + crate::presenter::hosted::LOOK_WORDS;
        for _ in 0..5 {
            next = skip_str(next);
        }
        if field_id == id {
            assert_ne!(flags & 1, 0, "hosted field {id} was not PLACED");
            return (rect, clip);
        }
        at = next;
    }
    panic!("hosted field {id} missing from reader_fields");
}

#[test]
fn typing_during_pending_keyboard_frame_reveals_from_submitted_frame() {
    let resting = plain_window((400., 800.), 0.);
    let typing = plain_window((400., 800.), 300.);

    for (extra, hosted) in [
        ("", false),
        (r#"box-sizing="border-box""#, false),
        ("", true),
        (r#"box-sizing="border-box""#, true),
    ] {
        let _hosted = hosted.then(|| host_stub_fields(1.0));
        let source = format!(
            r#"component App
  state text = ""
  action edit(v: string)
    text = v
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=250 height=200
        box position="relative" width=600 height=200
          input id="f" testId="f" value=text input=edit position="absolute" top=10 height=36 left=(text == "" ? 100 : 260) width=(text == "" ? 220 : 60) {extra}
"#
        );
        let mut actual = boot_at(&source, (400., 800.), 1.);
        let mut baseline = boot_at(&source, (400., 800.), 1.);
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            ack(p);
        }

        let (sc, f) = (node_id(&actual, "sc"), node_id(&actual, "f"));
        let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));

        // Submit the keyboard-resized frame while the field is at x=100, w=220,
        // then mutate the live kernel (x=260, w=60) before display ACK arrives.
        assert_eq!(actual.set_focus(Some(f), 0.), None);
        assert_eq!(actual.set_window(typing), None);
        let pending = actual.display_frame().unwrap();
        actual.type_text(f, "a").unwrap();
        assert!(actual.display_complete(&pending));

        // Main's reveal on the exact same pending-ACK sequence.
        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
        let b_pending = baseline.display_frame().unwrap();
        baseline.type_text(b_f, "a").unwrap();
        assert!(baseline.display_complete(&b_pending));
        baseline.scroll_into(b_f, false, false, nearest);

        assert!(
            baseline.scroll_of(b_sc).0 > 0.0,
            "extra={extra} hosted={hosted}: baseline must scroll to reveal submitted frame"
        );
        assert_eq!(
            actual.scroll_of(sc),
            baseline.scroll_of(b_sc),
            "extra={extra} hosted={hosted}: reveal must use submitted frame's editing box"
        );
        let next = actual.display_frame().unwrap();
        assert!(actual.display_complete(&next));
        let rect = actual.rect_of(f).unwrap();
        assert!(
            rect.0 < 250.0 && rect.0 + rect.2 > 0.0,
            "extra={extra} hosted={hosted}: editor was left offscreen at {rect:?}"
        );
    }
}

#[test]
fn android_reader_field_bounds_and_fit_test_agree_at_fractional_scale() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let scale = 2.6_f32;
    let _hosted = host_stub_fields(scale);
    let resting = plain_window((200., 800.), 0.);
    let typing = plain_window((200., 800.), 300.);

    let cases = [
        (10.2_f32, 73.7_f32),
        (10.2, 73.8),
        (10.2, 73.9),
        (10.2, 74.0),
        (10.2, 74.1),
        (10.2, 74.2),
        (10.2, 74.3),
        (0.2, 83.8),
        (0.2, 84.0),
        (0.2, 84.2),
    ];
    for (left, width) in cases {
        let source = format!(
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left={left} top=10 width={width} height=36
"#
        );
        let mut actual = boot_at(&source, (200., 800.), scale);
        let mut baseline = boot_at(&source, (200., 800.), scale);
        actual.brush.enable_test_pixel_grid();
        baseline.brush.enable_test_pixel_grid();
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            ack(p);
        }

        let (sc, f) = (node_id(&actual, "sc"), node_id(&actual, "f"));
        let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));

        // Read the geometry sent to Android's Fields.kt before keyboard reveal.
        let (field_px, clip_px) = reader_field_geometry(&mut actual, f, scale);
        assert!(
            (field_px[0] - field_px[0].round()).abs() < 1e-3
                && (field_px[2] - field_px[2].round()).abs() < 1e-3,
            "left={left} width={width}: reader field rect must land on whole device pixels: {field_px:?}"
        );
        let reader_fits = android_reader_fits(field_px, clip_px, 200.0 * scale);

        assert_eq!(actual.set_focus(Some(f), 0.), None);
        assert_eq!(actual.set_window(typing), None);
        ack(&mut actual);
        ack(&mut actual);

        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
        ack(&mut baseline);
        baseline.scroll_into(b_f, false, false, nearest);

        if (left - 10.2).abs() < 1e-3 && (width - 74.2).abs() < 1e-3 {
            let left_px = android_round(field_px[0]);
            let right_px = left_px + android_round(field_px[2]).max(0);
            let port_right_px = android_round(clip_px[0] + clip_px[2]);
            assert_eq!((left_px, right_px, port_right_px), (68, 261, 260));
            assert!(!reader_fits);
            assert!(
                (actual.scroll_of(sc).0 - (27.0_f64 / f64::from(scale)) as f32).abs() < 1e-3,
                "got {}",
                actual.scroll_of(sc).0
            );
        }
        let expected_x = if reader_fits {
            0.0
        } else {
            baseline.scroll_of(b_sc).0
        };
        assert_eq!(
            actual.scroll_of(sc).0,
            expected_x,
            "left={left} width={width}: field={field_px:?} clip={clip_px:?} reader_fits={reader_fits}"
        );
    }

    // Reporter's six-cell overlay at 416 dpi (1080 px viewport, scale 2.6):
    // reader geometry sits on exact pixels inside 0..1080 and scroll.x stays 0.
    let vw = 1080.0 / scale;
    let mut six = boot_at(&six_cell_code_source(true, 0, "", ""), (vw, 800.), scale);
    six.brush.enable_test_pixel_grid();
    assert_eq!(six.set_window(plain_window((vw, 800.), 0.)), None);
    ack(&mut six);
    let (sc, code) = (node_id(&six, "sc"), node_id(&six, "code"));
    let (field_px, clip_px) = reader_field_geometry(&mut six, code, scale);
    assert_eq!(
        (
            android_round(field_px[0]),
            android_round(field_px[0]) + android_round(field_px[2]).max(0),
            android_round(clip_px[0]),
            android_round(clip_px[0] + clip_px[2]),
        ),
        (83, 1080, 0, 1080)
    );
    assert_eq!(six.set_focus(Some(code), 0.), None);
    assert_eq!(six.set_window(plain_window((vw, 800.), 300.)), None);
    ack(&mut six);
    ack(&mut six);
    assert_eq!(six.scroll_of(sc).0, 0.0);
}

#[test]
fn translated_scroller_and_field_compare_display_pixels() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let resting = plain_window((200., 800.), 0.);
    let typing = plain_window((200., 800.), 300.);

    // Scale 1 on the pixel grid: a Material input at left=10 width=74 has
    // editing box 26..100 and border box 10..116 in scroller-local coordinates.
    // - (0.6, 0.6): port 0.6..100.6, editing 27.2..101.2 -> Fields.kt [27..101], pw=74 (fits).
    // - (0.4, 0.2): port 0.4..100.4, editing 26.6..100.6 -> Fields.kt [27..101], pw=73 (scrolls).
    // - (0.0, 0.496): port 0..100, editing 26.496..100.496 -> Fields.kt [26..100], pw=74 (fits).
    // - (0.0, 0.504): port 0..100, editing 26.504..100.504 -> Fields.kt [27..101], pw=73 (scrolls).
    for (scroll_tx, field_tx, expect_fits) in [
        (0.6_f32, 0.6_f32, true),
        (0.4, 0.2, false),
        (0.0, 0.496, true),
        (0.0, 0.504, false),
    ] {
        for hosted in [false, true] {
            let _hosted = hosted.then(|| host_stub_fields(1.0));
            let source = format!(
                r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200 transform="translateX({scroll_tx}px)"
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=74 height=36 transform="translateX({field_tx}px)"
"#
            );
            let mut actual = boot_at(&source, (200., 800.), 1.0);
            let mut baseline = boot_at(&source, (200., 800.), 1.0);
            actual.brush.enable_test_pixel_grid();
            baseline.brush.enable_test_pixel_grid();
            for p in [&mut actual, &mut baseline] {
                assert_eq!(p.set_window(resting), None);
                ack(p);
            }
            let (sc, f) = (node_id(&actual, "sc"), node_id(&actual, "f"));
            let (b_sc, b_f) = (node_id(&baseline, "sc"), node_id(&baseline, "f"));

            if hosted {
                let (field_px, clip_px) = reader_field_geometry(&mut actual, f, 1.0);
                assert_eq!(
                    android_reader_fits(field_px, clip_px, 200.0),
                    expect_fits,
                    "scroll_tx={scroll_tx} field_tx={field_tx}: field={field_px:?} clip={clip_px:?}"
                );
            }

            assert_eq!(actual.set_focus(Some(f), 0.), None);
            assert_eq!(actual.set_window(typing), None);
            ack(&mut actual);
            ack(&mut actual);

            assert_eq!(baseline.set_window(typing), None);
            assert_eq!(baseline.set_focus(Some(b_f), 0.), None);
            ack(&mut baseline);
            baseline.scroll_into(b_f, false, false, nearest);

            let expected_x = if expect_fits {
                0.0
            } else {
                baseline.scroll_of(b_sc).0
            };
            assert!(baseline.scroll_of(b_sc).0 > 0.0);
            assert_eq!(
                actual.scroll_of(sc).0,
                expected_x,
                "scroll_tx={scroll_tx} field_tx={field_tx} hosted={hosted} expect_fits={expect_fits}"
            );
        }
    }
}

#[test]
fn bare_markdown_textarea_wraps_at_layout_width_on_pixel_grid() {
    let source = r#"component App
  state travel = -1
  action read
    travel = match scrollMetrics("ed") { case some(m) => m.scrollHeight - m.clientHeight, case none => -1 }
  view
    box position="relative" width=200 height=100
      textarea id="ed" testId="ed" markup="markdown" value="mm mm mm" appearance="none" border-width=0 padding="0 0 0 0.65px" box-sizing="border-box" position="absolute" left=0.3 top=0 width=43 height=16 font-size=14 font-family="monospace" line-height="16px"
      button "Read" testId="read" press=read position="absolute" left=0 top=40 height=32
"#;
    let mut grid = boot_at(source, (200., 100.), 1.0);
    grid.brush.enable_test_pixel_grid();
    grid.frame();
    let mut plain = boot_at(source, (200., 100.), 1.0);
    plain.frame();

    let ed_grid = node_id(&grid, "ed");
    let ed_plain = node_id(&plain, "ed");
    let read_grid = node_id(&grid, "read");
    grid.tap(read_grid).unwrap();
    grid.frame();

    let metrics_travel = match grid.host().runner().slot("travel") {
        Some(exact_plan::Value::Number(n)) => *n as f32,
        other => panic!("unexpected travel slot: {other:?}"),
    };
    let painted_grid = grid.brush.field_text[&ed_grid].scroll_max.1;
    let painted_plain = plain.brush.field_text[&ed_plain].scroll_max.1;
    assert_eq!(painted_grid, 16.0, "expected 16 pt travel at layout width");
    assert_eq!(
        painted_grid, painted_plain,
        "pixel grid must not change painted textarea wrap travel (metrics={metrics_travel})"
    );
    assert_eq!(
        painted_grid, metrics_travel,
        "painted textarea travel must agree with scrollMetrics()"
    );
}

#[test]
fn nested_scrollers_preserve_inner_x_without_shifting_outer_header() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let resting = plain_window((400., 800.), 0.);
    let typing = plain_window((400., 800.), 300.);

    // 1. Inner scroll (width=300) inside outer scroll holding a header:
    // - outer width=200 clips the editing box (32..300), so keyboard reveal
    //   matches main exactly (inner=16, outer=0; header stays put).
    // - outer width=300 contains the editing box (32..300), so both stay 0.
    for (outer_w, expect_inner) in [(200_u32, 16.0_f32), (300, 0.0)] {
        let nested_outer = format!(
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="outer" width={outer_w} height=260
        column width=300
          text "Header" testId="hdr" height=40
          scroll testId="inner" width=300 height=200
            column padding="0 16px" box-sizing="border-box" width=300
              row position="relative" height=52
                input id="code" testId="code" position="absolute" inset=0 width="100%" height="100%" opacity=0
"#
        );
        for hosted in [false, true] {
            let _hosted = hosted.then(|| host_stub_fields(1.0));
            let mut actual = boot_at(&nested_outer, (400., 800.), 1.0);
            let mut baseline = boot_at(&nested_outer, (400., 800.), 1.0);
            for p in [&mut actual, &mut baseline] {
                assert_eq!(p.set_window(resting), None);
                p.frame();
            }
            let (outer, inner, hdr, code) = (
                node_id(&actual, "outer"),
                node_id(&actual, "inner"),
                node_id(&actual, "hdr"),
                node_id(&actual, "code"),
            );
            let (b_outer, b_inner, b_code) = (
                node_id(&baseline, "outer"),
                node_id(&baseline, "inner"),
                node_id(&baseline, "code"),
            );
            let hdr_before = actual.rect_of(hdr).unwrap();

            assert_eq!(actual.set_focus(Some(code), 0.), None);
            assert_eq!(actual.set_window(typing), None);
            actual.frame();

            assert_eq!(baseline.set_window(typing), None);
            assert_eq!(baseline.set_focus(Some(b_code), 0.), None);
            baseline.frame();
            baseline.scroll_into(b_code, false, false, nearest);
            baseline.frame();

            assert_eq!(baseline.scroll_of(b_inner).0, 16.0);
            assert_eq!(baseline.scroll_of(b_outer).0, 0.0);
            assert_eq!(
                actual.scroll_of(inner).0,
                expect_inner,
                "outer_w={outer_w} hosted={hosted}"
            );
            assert_eq!(
                actual.scroll_of(outer).0,
                0.0,
                "outer_w={outer_w} hosted={hosted}: outer scroll must stay at main's 0"
            );
            assert_eq!(
                actual.rect_of(hdr).unwrap().0,
                hdr_before.0,
                "outer_w={outer_w} hosted={hosted}: outer header shifted sideways"
            );
        }
    }

    // 2. Inner scroll (width=300) offset at left=10 inside outer scroll (width=300):
    // outer clips 300..310 of the editing box, so reveal matches main (16, 10).
    let shifted_inner = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="outer" width=300 height=260
        box position="relative" width=400 height=260
          scroll testId="inner" position="absolute" left=10 top=0 width=300 height=200
            column padding="0 16px" box-sizing="border-box" width=300
              row position="relative" height=52
                input id="code" testId="code" position="absolute" inset=0 width="100%" height="100%" opacity=0
"#;
    let mut actual = boot_at(shifted_inner, (400., 800.), 1.0);
    let mut baseline = boot_at(shifted_inner, (400., 800.), 1.0);
    for p in [&mut actual, &mut baseline] {
        assert_eq!(p.set_window(resting), None);
        p.frame();
    }
    let (outer, inner, code) = (
        node_id(&actual, "outer"),
        node_id(&actual, "inner"),
        node_id(&actual, "code"),
    );
    let (b_outer, b_inner, b_code) = (
        node_id(&baseline, "outer"),
        node_id(&baseline, "inner"),
        node_id(&baseline, "code"),
    );
    assert_eq!(actual.set_focus(Some(code), 0.), None);
    assert_eq!(actual.set_window(typing), None);
    actual.frame();
    assert_eq!(baseline.set_window(typing), None);
    assert_eq!(baseline.set_focus(Some(b_code), 0.), None);
    baseline.frame();
    baseline.scroll_into(b_code, false, false, nearest);
    assert_eq!(baseline.scroll_of(b_inner).0, 16.0);
    assert_eq!(baseline.scroll_of(b_outer).0, 10.0);
    assert_eq!(actual.scroll_of(inner).0, 16.0);
    assert_eq!(actual.scroll_of(outer).0, 10.0);

    // 3. Page viewport (width=200) holding a wider inner scroll (width=300):
    // viewport clips 200..300 of the editing box, so reveal matches main (16, 0).
    let narrow_page = r#"component App
  view
    column width=300 height="100%" viewport-fit="cover"
      text "Header" testId="hdr" height=40
      scroll testId="inner" width=300 height=200
        column padding="0 16px" box-sizing="border-box" width=300
          row position="relative" height=52
            input id="code" testId="code" position="absolute" inset=0 width="100%" height="100%" opacity=0
"#;
    let mut page_actual = boot_at(narrow_page, (200., 800.), 1.0);
    assert_eq!(page_actual.set_window(plain_window((200., 800.), 0.)), None);
    page_actual.frame();
    let (inner, code) = (
        node_id(&page_actual, "inner"),
        node_id(&page_actual, "code"),
    );
    assert_eq!(page_actual.set_focus(Some(code), 0.), None);
    assert_eq!(
        page_actual.set_window(plain_window((200., 800.), 300.)),
        None
    );
    page_actual.frame();
    assert_eq!(page_actual.scroll_of(inner).0, 16.0);
    assert_eq!(page_actual.page.0, 0.0);
}

#[test]
fn rtl_caret_and_android_translation_and_pending_ack_snapshot_match_main() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let mut failures = Vec::new();
    let resting = plain_window((400., 800.), 0.);
    let typing = plain_window((400., 800.), 300.);

    // 1. Round 6 finding #1: right-aligned RTL field inside a 300-pt inner
    // scroller clipped by a 292-pt outer scroller or `overflow="hidden"` box
    // keeps the caret visible by taking main's 16-pt inner scroll, whereas a
    // 300-pt outer clip leaves the entire editing box visible at scroll.x=0.
    for (outer_decl, expect_inner) in [
        (r#"scroll testId="outer" width=292 height=260"#, 16.0_f32),
        (
            r#"box testId="outer" width=292 height=260 overflow="hidden""#,
            16.0,
        ),
        (r#"scroll testId="outer" width=300 height=260"#, 0.0),
    ] {
        let rtl_src = format!(
            r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      {outer_decl}
        scroll testId="inner" width=300 height=200
          column padding="0 16px" box-sizing="border-box" width=300
            row position="relative" height=52
              input id="code" testId="code" direction="rtl" text-align="right" value="1" position="absolute" inset=0 width="100%" height="100%"
"#
        );
        let mut actual = boot_at(&rtl_src, (400., 800.), 1.0);
        let mut baseline = boot_at(&rtl_src, (400., 800.), 1.0);
        for p in [&mut actual, &mut baseline] {
            assert_eq!(p.set_window(resting), None);
            p.frame();
        }
        let (outer, inner, code) = (
            node_id(&actual, "outer"),
            node_id(&actual, "inner"),
            node_id(&actual, "code"),
        );
        let (b_outer, b_inner, b_code) = (
            node_id(&baseline, "outer"),
            node_id(&baseline, "inner"),
            node_id(&baseline, "code"),
        );
        assert_eq!(actual.set_focus(Some(code), 0.), None);
        assert_eq!(actual.set_window(typing), None);
        actual.frame();

        assert_eq!(baseline.set_window(typing), None);
        assert_eq!(baseline.set_focus(Some(b_code), 0.), None);
        baseline.frame();
        baseline.scroll_into(b_code, false, false, nearest);
        baseline.frame();

        assert!(baseline.caret_frame().is_some());
        if actual.scroll_of(inner).0 != expect_inner
            || actual.scroll_of(outer) != baseline.scroll_of(b_outer)
            || actual.caret_frame().is_none()
        {
            failures.push(format!(
                "R6 #1 RTL ({outer_decl}): actual inner={:?} outer={:?} caret={:?}, baseline inner={:?} outer={:?} caret={:?}",
                actual.scroll_of(inner),
                actual.scroll_of(outer),
                actual.caret_frame(),
                baseline.scroll_of(b_inner),
                baseline.scroll_of(b_outer),
                baseline.caret_frame()
            ));
        }
    }

    // 2. Round 6 finding #3 (border removal while keyboard frame is pending):
    // submitted picture has a 10-pt right border (port 0..90) and editor ending
    // at 92; removing the border before ACK must not suppress main's 8-pt scroll.
    let rest = plain_window((200., 800.), 0.);
    let kb = plain_window((200., 800.), 300.);
    let pending_border = r##"component App
  state bordered = true
  action dropBorder
    bordered = false
  view
    column width="100%" height="100%" viewport-fit="cover"
      button "Drop" testId="drop" press=dropBorder height=24
      scroll testId="sc" width=100 height=200 box-sizing="border-box" border-width=0 border-right-width=(bordered ? 10 : 0) border-style="solid" border-color="#000000"
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=66 height=36
"##;
    let mut a = boot_at(pending_border, (200., 800.), 1.0);
    let mut b = boot_at(pending_border, (200., 800.), 1.0);
    for p in [&mut a, &mut b] {
        assert_eq!(p.set_window(rest), None);
        ack(p);
    }
    let (sc, f, drop_btn) = (node_id(&a, "sc"), node_id(&a, "f"), node_id(&a, "drop"));
    let (b_sc, b_f, b_drop) = (node_id(&b, "sc"), node_id(&b, "f"), node_id(&b, "drop"));
    assert_eq!(a.set_focus(Some(f), 0.), None);
    assert_eq!(a.set_window(kb), None);
    let pending = a.display_frame().unwrap();
    a.tap(drop_btn).unwrap();
    assert!(a.display_complete(&pending));

    assert_eq!(b.set_window(kb), None);
    assert_eq!(b.set_focus(Some(b_f), 0.), None);
    let b_pending = b.display_frame().unwrap();
    b.tap(b_drop).unwrap();
    assert!(b.display_complete(&b_pending));
    b.scroll_into(b_f, false, false, nearest);

    assert_eq!(b.scroll_of(b_sc).0, 8.0);
    if a.scroll_of(sc).0 != b.scroll_of(b_sc).0 {
        failures.push(format!(
            "R6 #3a pending border removal: actual={} baseline={}",
            a.scroll_of(sc).0,
            b.scroll_of(b_sc).0
        ));
    }

    // 3b. Round 6 finding #3 (density change while keyboard frame is pending):
    // submitted picture was painted at scale 1 (editor 101 > port 100);
    // rescaling to 2 before ACK must still reveal like main (10.2 pts).
    let pending_density = r#"component App
  view
    column width="100%" height="100%" viewport-fit="cover"
      scroll testId="sc" width=100 height=200 transform="translateX(0.4px)"
        box position="relative" width=240 height=200
          input id="f" testId="f" position="absolute" left=10 top=10 width=74 height=36 transform="translateX(0.2px)"
"#;
    let mut a = boot_at(pending_density, (200., 800.), 1.0);
    let mut b = boot_at(pending_density, (200., 800.), 1.0);
    a.brush.enable_test_pixel_grid();
    b.brush.enable_test_pixel_grid();
    for p in [&mut a, &mut b] {
        assert_eq!(p.set_window(rest), None);
        ack(p);
    }
    let (sc, f) = (node_id(&a, "sc"), node_id(&a, "f"));
    let (b_sc, b_f) = (node_id(&b, "sc"), node_id(&b, "f"));
    assert_eq!(a.set_focus(Some(f), 0.), None);
    assert_eq!(a.set_window(kb), None);
    let pending = a.display_frame().unwrap();
    assert_eq!(a.resize_scaled(200., 800., 2.0), None);
    assert!(a.display_complete(&pending));

    assert_eq!(b.set_window(kb), None);
    assert_eq!(b.set_focus(Some(b_f), 0.), None);
    let b_pending = b.display_frame().unwrap();
    assert_eq!(b.resize_scaled(200., 800., 2.0), None);
    assert!(b.display_complete(&b_pending));
    b.scroll_into(b_f, false, false, nearest);

    assert!((b.scroll_of(b_sc).0 - 10.2).abs() < 1e-3);
    if a.scroll_of(sc).0 != b.scroll_of(b_sc).0 {
        failures.push(format!(
            "R6 #3b pending density change: actual={} baseline={}",
            a.scroll_of(sc).0,
            b.scroll_of(b_sc).0
        ));
    }

    assert!(
        failures.is_empty(),
        "Round 6 findings failed:\n{}",
        failures.join("\n")
    );
}
