use super::*;

#[test]
fn focus_visible_outline_and_offset_paint_authored_ring_pixels() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=400 height=400 padding=24 gap=24 background-color="#ffffff"
      box press=go tabindex=0 width=140 height=40 background-color="#eeeeee" outline="none" testId="outset"
        :focus-visible
          outline = "4px solid #cc0000"
          outline-offset = "6px"
      box press=go tabindex=0 width=140 height=40 background-color="#eeeeee" testId="inset"
        :focus-visible
          outline = "4px solid #008844"
          outline-offset = "-6px"
      box press=go tabindex=0 width=140 height=40 background-color="#eeeeee" testId="suppressed"
        :focus-visible
          outline = "none"
      box press=go tabindex=0 width=140 height=40 background-color="#eeeeee" testId="platform"
        :focus-visible
          background-color = "#ddddff"
"##;
    let mut p = boot_with(src);
    let id = |p: &Presenter<()>, tid: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id
    };

    // Outset authored ring overrides base `outline="none"`: gap at +3px stays white,
    // stroke at +8px (6px offset + middle of 4px width) paints red.
    let outset = id(&p, "outset");
    let b = rect(&mut p, "outset");
    assert_eq!(pixel(&mut p, b.0 + 70., b.1 - 8.), [255, 255, 255]);
    p.key_down("Tab", 0.);
    assert_eq!(p.focus(), Some(outset));
    p.frame();
    assert_eq!(pixel(&mut p, b.0 + 70., b.1 - 3.), [255, 255, 255], "gap");
    assert!(
        near(pixel(&mut p, b.0 + 70., b.1 - 8.), [204, 0, 0]),
        "authored red ring: {:?}",
        pixel(&mut p, b.0 + 70., b.1 - 8.)
    );

    // Negative `outline-offset` paints inside the border box: -6px offset + 4px width
    // places the stroke at [2px..6px] inside the top edge; outside stays white.
    let inset = id(&p, "inset");
    let ib = rect(&mut p, "inset");
    p.key_down("Tab", 10.);
    assert_eq!(p.focus(), Some(inset));
    p.frame();
    assert_eq!(
        pixel(&mut p, b.0 + 70., b.1 - 8.),
        [255, 255, 255],
        "previous ring cleared"
    );
    assert_eq!(
        pixel(&mut p, ib.0 + 70., ib.1 - 3.),
        [255, 255, 255],
        "nothing outside"
    );
    assert!(
        near(pixel(&mut p, ib.0 + 70., ib.1 + 4.), [0, 136, 68]),
        "authored green inset ring: {:?}",
        pixel(&mut p, ib.0 + 70., ib.1 + 4.)
    );

    // `:focus-visible outline="none"` suppresses the platform ring on the border edge.
    let suppressed = id(&p, "suppressed");
    let sb = rect(&mut p, "suppressed");
    p.key_down("Tab", 20.);
    assert_eq!(p.focus(), Some(suppressed));
    p.frame();
    assert_eq!(
        pixel(&mut p, sb.0 + 70., sb.1 + 1.),
        [238, 238, 238],
        "ring suppressed"
    );

    // Unset `:focus-visible outline` keeps the platform ring on the outer border edge.
    let platform = id(&p, "platform");
    let pb = rect(&mut p, "platform");
    p.key_down("Tab", 30.);
    assert_eq!(p.focus(), Some(platform));
    p.frame();
    let edge = pixel(&mut p, pb.0 + 70., pb.1 + 1.);
    let fill = pixel(&mut p, pb.0 + 70., pb.1 + 20.);
    assert_eq!(fill, [221, 221, 255]);
    assert_ne!(edge, fill, "platform focus ring still draws on outer edge");
}

#[test]
fn hover_text_decoration_paints_and_clears_on_pressable_and_link() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=400 height=400 padding=20 gap=20 background-color="#ffffff"
      box press=go width=200 height=44 background-color="#ffffff" text-decoration="none" testId="pill"
        :hover
          text-decoration = "underline #cc0000 3px"
        text "Hover pill" font-size=20 color="#000000" testId="pill-text"
      link href="/docs" width=200 height=44 background-color="#ffffff" text-decoration="none" testId="doc"
        :hover
          text-decoration = "underline #008844 3px"
        text "Docs link" font-size=20 color="#000000" testId="doc-text"
"##;
    let mut p = boot_with(src);
    let count_color = |p: &mut Presenter<()>, b: (f32, f32, f32, f32), want: [u8; 3]| -> usize {
        let frame = p.frame();
        let (x0, y0) = (b.0.max(0.0) as u32, b.1.max(0.0) as u32);
        let (x1, y1) = ((b.0 + b.2).min(400.0) as u32, (b.1 + b.3).min(400.0) as u32);
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if near([c.red(), c.green(), c.blue()], want) {
                    n += 1;
                }
            }
        }
        n
    };

    for (box_id, want) in [("pill", [204, 0, 0]), ("doc", [0, 136, 68])] {
        let b = rect(&mut p, box_id);
        assert_eq!(count_color(&mut p, b, want), 0, "{box_id} unhovered");
        p.pointer_move(b.0 + 30., b.1 + 15., 0.).unwrap();
        let hovered = count_color(&mut p, b, want);
        assert!(
            hovered > 50,
            "{box_id} should paint colored underline on hover, got {hovered} pixels"
        );
        p.pointer_move(390., 390., 10.).unwrap();
        assert_eq!(
            count_color(&mut p, b, want),
            0,
            "{box_id} underline cleared after pointer leaves"
        );
    }
}

#[test]
fn hover_text_decoration_paints_on_ordinary_input() {
    let src = r##"component App
  state v = "Hello"
  action edit(s)
    v = s
  view
    column width=400 height=200 padding=20 background-color="#ffffff"
      input value=v input=edit appearance="none" width=240 height=48 padding=6 font-size=24 color="#000000" background-color="#ffffff" testId="field"
        :hover
          text-decoration = "underline #ff0000 4px"
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "field");
    let red_pixels = |p: &mut Presenter<()>| -> usize {
        let frame = p.frame();
        let (x0, y0) = (b.0.max(0.0) as u32, b.1.max(0.0) as u32);
        let (x1, y1) = ((b.0 + b.2).min(400.0) as u32, (b.1 + b.3).min(200.0) as u32);
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if near([c.red(), c.green(), c.blue()], [255, 0, 0]) {
                    n += 1;
                }
            }
        }
        n
    };
    assert_eq!(red_pixels(&mut p), 0, "unhovered input has no red pixels");
    p.pointer_move(b.0 + 40., b.1 + 24., 0.).unwrap();
    let hovered = red_pixels(&mut p);
    assert!(
        hovered > 50,
        "hovered input must paint red underline, got {hovered} pixels"
    );
    p.pointer_move(390., 190., 10.).unwrap();
    assert_eq!(red_pixels(&mut p), 0, "underline cleared after hover leave");
}

#[test]
fn active_color_tints_ancestor_currentcolor_hover_underline() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=400 height=200 padding=20 background-color="#ffffff"
      box press=go width=240 height=60 background-color="#ffffff" color="#000000" testId="btn"
        :hover
          text-decoration = "underline 4px"
        :active
          color = "#00cc00"
        text "Press me" font-size=28
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "btn");
    let scan_band = |p: &mut Presenter<()>| -> (usize, usize) {
        let frame = p.frame();
        let (x0, y0) = (b.0.max(0.0) as u32, b.1.max(0.0) as u32);
        let (x1, y1) = ((b.0 + b.2).min(400.0) as u32, (b.1 + b.3).min(200.0) as u32);
        let (mut dark, mut green) = (0, 0);
        for y in y0..y1 {
            for x in x0..x1 {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if c.red() < 20 && c.green() < 20 && c.blue() < 20 {
                    dark += 1;
                }
                if c.green() > 160 && c.red() < 40 && c.blue() < 40 {
                    green += 1;
                }
            }
        }
        (dark, green)
    };
    let (at_x, at_y) = (b.0 + 180., b.1 + 20.);
    p.pointer_move(at_x, at_y, 0.).unwrap();
    let (hover_dark, hover_green) = scan_band(&mut p);
    assert!(
        hover_dark > 100 && hover_green == 0,
        "hovered: dark={hover_dark} green={hover_green}"
    );

    assert!(p.pointer_down(at_x, at_y, 0.).unwrap());
    p.clock(200.);
    let (press_dark, press_green) = scan_band(&mut p);
    assert_eq!(
        press_dark, 0,
        "during press, neither glyphs nor ancestor currentcolor underline should remain black (dark={press_dark}, green={press_green})"
    );
    assert!(
        press_green >= hover_dark,
        "green glyphs + green underline should cover at least the dark hover pixels (hover_dark={hover_dark}, press_green={press_green})"
    );
}

#[test]
fn focus_visible_unset_color_clears_hover_color_for_outline_underline_and_shadow() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=400 height=300 padding=40 background-color="#ffffff" color="#008800"
      box press=go width=220 height=56 background-color="#ffffff" color="#000000" testId="row"
        :hover
          color = "#cc0000"
          text-decoration = "underline 4px"
          box-shadow = "0px 18px 0px 4px currentcolor"
        :focus-visible
          color = "unset"
          outline = "4px solid currentcolor"
          outline-offset = "4px"
        text "Row item" font-size=24
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "row");
    let count = |p: &mut Presenter<()>, region: (f32, f32, f32, f32), want: [u8; 3]| -> usize {
        let frame = p.frame();
        let (x0, y0) = (region.0.max(0.0) as u32, region.1.max(0.0) as u32);
        let (x1, y1) = (
            (region.0 + region.2).min(400.0) as u32,
            (region.1 + region.3).min(300.0) as u32,
        );
        let mut n = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if near([c.red(), c.green(), c.blue()], want) {
                    n += 1;
                }
            }
        }
        n
    };
    let inside = b;
    let outline_top = (b.0, b.1 - 8., b.2, 4.);
    let shadow_below = (b.0, b.1 + b.3 + 12., b.2, 12.);
    let red = [204, 0, 0];
    let green = [0, 136, 0];

    // Hover alone: red underline and red shadow.
    p.pointer_move(b.0 + 180., b.1 + 20., 0.).unwrap();
    assert!(count(&mut p, inside, red) > 50, "hovered red underline");
    assert!(count(&mut p, shadow_below, red) > 100, "hovered red shadow");

    // Focus with keyboard while still hovered: `:focus-visible color="unset"` resets
    // `currentcolor` to parent's `#008800` for outline, underline, and shadow.
    p.key_down("Tab", 10.);
    p.frame();
    assert_eq!(
        count(&mut p, outline_top, red),
        0,
        "outline must not stay red"
    );
    assert!(
        count(&mut p, outline_top, green) > 100,
        "outline must resolve unset color to inherited green"
    );
    assert_eq!(count(&mut p, inside, red), 0, "underline must not stay red");
    assert!(
        count(&mut p, inside, green) > 50,
        "underline must resolve unset color to inherited green"
    );
    assert_eq!(
        count(&mut p, shadow_below, red),
        0,
        "shadow must not stay red"
    );
    assert!(
        count(&mut p, shadow_below, green) > 100,
        "shadow must resolve unset color to inherited green"
    );
}

#[test]
fn negative_outline_offset_collapsing_one_axis_keeps_visible_stroke() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=200 height=120 padding=40 background-color="#ffffff"
      box press=go width=80 height=20 background-color="#ffffff" testId="btn"
        :focus-visible
          outline = "2px solid #ff0000"
          outline-offset = "-20px"
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "btn");
    p.key_down("Tab", 10.);
    let frame = p.frame();
    // 80x20 box with 2px outline at -20px offset: X outer = 80 - 36 = 44 (x+18..x+62),
    // Y outer clamps to 2 * width = 4 (y+8..y+12).
    let mut red_pixels = 0;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0u32, u32::MAX, 0u32);
    for y in (b.1 as u32)..((b.1 + b.3) as u32) {
        for x in (b.0 as u32)..((b.0 + b.2) as u32) {
            let c = frame.pixel(x, y).unwrap().demultiply();
            if near([c.red(), c.green(), c.blue()], [255, 0, 0]) {
                red_pixels += 1;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert_eq!(
        red_pixels,
        44 * 4,
        "expected 44x4 red mark inside 80x20 box"
    );
    assert_eq!((max_x - min_x + 1, max_y - min_y + 1), (44, 4));
}

#[test]
fn hover_text_decoration_paints_on_empty_placeholder_field() {
    let src = r##"component App
  view
    column width=300 height=120 padding=20 background-color="#ffffff"
      input appearance="none" placeholder="Hello" width=200 height=44 font-size=20 testId="field"
        ::placeholder
          color = "#666666"
        :hover
          text-decoration = "underline #ff0000 3px"
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "field");
    let scan = |p: &mut Presenter<()>| -> (usize, usize) {
        let frame = p.frame();
        let (mut red, mut gray) = (0, 0);
        for y in (b.1 as u32)..((b.1 + b.3) as u32) {
            for x in (b.0 as u32)..((b.0 + b.2) as u32) {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if c.red() > 200 && c.green() < 60 && c.blue() < 60 {
                    red += 1;
                } else if c.red() < 200 && (i16::from(c.red()) - i16::from(c.blue())).abs() < 20 {
                    gray += 1;
                }
            }
        }
        (red, gray)
    };
    let (red_before, gray_before) = scan(&mut p);
    assert_eq!(red_before, 0, "no red underline before hover");
    assert!(gray_before > 20, "placeholder glyphs visible before hover");

    p.pointer_move(b.0 + b.2 * 0.5, b.1 + b.3 * 0.5, 0.)
        .unwrap();
    let (red_hover, gray_hover) = scan(&mut p);
    assert!(
        red_hover > 50,
        "hover underline must paint on visible placeholder (red={red_hover})"
    );
    assert!(
        gray_hover > 20,
        "placeholder foreground color must stay preserved (gray={gray_hover})"
    );
}

#[test]
fn hover_currentcolor_decoration_on_empty_placeholder_uses_placeholder_ink() {
    let src = r##"component App
  view
    column width=300 height=200 padding=20 gap=16 background-color="#ffffff" testId="wrap"
      :hover
        color = "#ff0000"
      input appearance="none" placeholder="Email" width=200 height=44 font-size=20 testId="own"
        ::placeholder
          color = "#777777"
        :hover
          color = "#ff0000"
          text-decoration = "underline currentcolor 4px"
      input appearance="none" placeholder="Email" width=200 height=44 font-size=20 text-decoration="underline 4px" testId="inherited"
        ::placeholder
          color = "#777777"
"##;
    let mut p = boot_with(src);
    let scan = |p: &mut Presenter<()>, b: (f32, f32, f32, f32)| -> (usize, usize) {
        let frame = p.frame();
        let (mut red, mut gray) = (0, 0);
        for y in (b.1 as u32)..((b.1 + b.3) as u32) {
            for x in (b.0 as u32)..((b.0 + b.2) as u32) {
                let c = frame.pixel(x, y).unwrap().demultiply();
                if c.red() > 200 && c.green() < 60 && c.blue() < 60 {
                    red += 1;
                } else if c.red() < 200 && (i16::from(c.red()) - i16::from(c.blue())).abs() < 20 {
                    gray += 1;
                }
            }
        }
        (red, gray)
    };
    let own = rect(&mut p, "own");
    let (red_before, gray_before) = scan(&mut p, own);
    assert_eq!(red_before, 0);
    assert!(gray_before > 20);

    p.pointer_move(own.0 + own.2 * 0.5, own.1 + own.3 * 0.5, 0.)
        .unwrap();
    let (red_own, gray_own) = scan(&mut p, own);
    assert_eq!(
        red_own, 0,
        "own hover color must not paint currentcolor placeholder underline red (red={red_own})"
    );
    assert!(
        gray_own > gray_before + 40,
        "hover currentcolor underline must draw in gray placeholder ink (before={gray_before}, after={gray_own})"
    );

    let inherited = rect(&mut p, "inherited");
    p.pointer_move(
        inherited.0 + inherited.2 * 0.5,
        inherited.1 + inherited.3 * 0.5,
        0.,
    )
    .unwrap();
    let (red_inh, gray_inh) = scan(&mut p, inherited);
    assert_eq!(
        red_inh, 0,
        "ancestor hover color must not paint currentcolor placeholder underline red (red={red_inh})"
    );
    assert!(
        gray_inh > gray_before + 40,
        "inherited hover currentcolor underline must draw in gray placeholder ink (gray={gray_inh})"
    );
}

#[test]
fn currentcolor_outline_follows_inherited_color_transition() {
    // Also exercises `:focus-visible color="unset"` over a transitioning parent
    // (where `inheritors_of` stops at the child's own committed `color`).
    let src = r##"component App
  state blue = false
  action flip
    blue = true
  view
    column width=300 height=200 padding=40 background-color="#ffffff" color=(blue ? "#0000ff" : "#ff0000") transition="color 1s linear"
      box press=flip width=120 height=40 background-color="#ffffff" color="#008800" testId="child"
        :focus-visible
          color = "unset"
          outline = "4px solid currentcolor"
          outline-offset = "4px"
        text "Go" font-size=20
"##;
    let mut p = boot_with(src);
    let b = rect(&mut p, "child");
    // Focus child via Tab, then trigger parent color transition red -> blue.
    p.key_down("Tab", 0.);
    p.frame();
    let click_x = b.0 + b.2 * 0.5;
    let click_y = b.1 + b.3 * 0.5;
    p.press_at(click_x, click_y, 0.);
    // Re-establish keyboard focus ring if pointer press made it ringless.
    p.key_down("Tab", 1.);
    p.frame();
    // Advance halfway through the 1000ms linear transition.
    p.clock(500.);
    let frame = p.frame();
    // Sample the top stroke of the outward 4px outline at y = b.1 - 6.
    let sample_y = (b.1 - 6.0) as u32;
    let sample_x = (b.0 + b.2 * 0.5) as u32;
    let c = frame.pixel(sample_x, sample_y).unwrap().demultiply();
    assert!(
        c.red() > 60 && c.blue() > 60 && c.green() < 40,
        "outline should track intermediate inherited transition color (purple), got {:?}",
        [c.red(), c.green(), c.blue(), c.alpha()]
    );
}

#[test]
fn held_focus_visible_draws_authored_outline_on_text_link() {
    let src = r##"component App
  view
    column width=300 height=120 padding=30 background-color="#ffffff"
      text "Docs" href="/docs" font-size=20 testId="doclink"
        :focus-visible
          outline = "3px solid #cc0000"
          outline-offset = "4px"
"##;
    let mut p = boot_with(src);
    let id = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("doclink")[0]).unwrap().id
    };
    let b = rect(&mut p, "doclink");
    assert!(p
        .hold(id, Some(crate::host::press::HoldState::FocusVisible), None)
        .is_ok());
    let frame = p.frame();
    let mut red = 0;
    let x0 = (b.0 - 10.0).max(0.0) as u32;
    let y0 = (b.1 - 10.0).max(0.0) as u32;
    let x1 = (b.0 + b.2 + 10.0).min(300.0) as u32;
    let y1 = (b.1 + b.3 + 10.0).min(120.0) as u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let c = frame.pixel(x, y).unwrap().demultiply();
            if near([c.red(), c.green(), c.blue()], [204, 0, 0]) {
                red += 1;
            }
        }
    }
    assert!(
        red > 80,
        "held :focus-visible outline on text link should paint red ring (red={red})"
    );
}

/// The red pixels of `p`'s frame.
fn red_pixels(p: &mut Presenter<()>, want: [u8; 3]) -> usize {
    let frame = p.frame();
    (frame.pixels().iter())
        .filter(|c| {
            let c = c.demultiply();
            near([c.red(), c.green(), c.blue()], want)
        })
        .count()
}

/// Hold `:focus-visible` on the node `test_id` names.
fn hold_focus_visible(p: &mut Presenter<()>, test_id: &str) {
    let id = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
    };
    assert!(p
        .hold(id, Some(crate::host::press::HoldState::FocusVisible), None)
        .is_ok());
}

/// A link's outline is outside its border box, so its own `overflow` does
/// not clip it (CSS UI 4 §3.4, CSS Overflow 3 §3); an ancestor's still does.
#[test]
fn a_text_links_own_overflow_leaves_its_focus_outline_whole() {
    let link = |extra: &str, around: &str| {
        format!(
            r##"component App
  view
    column width=320 height=200 padding=30 background-color="#ffffff"
      box {around}
        text "Docs" href="/docs" font-size=20 testId="link" {extra}
          :focus-visible
            outline = "3px solid #cc0000"
            outline-offset = "4px"
"##
        )
    };
    let red = [204, 0, 0];
    let drawn = |extra: &str, around: &str| {
        let mut p = boot_with(&link(extra, around));
        hold_focus_visible(&mut p, "link");
        red_pixels(&mut p, red)
    };
    let whole = drawn("", "");
    assert!(whole > 200, "the ring paints (red={whole})");
    assert_eq!(drawn(r#"overflow="hidden""#, ""), whole);
    let clipped = drawn("", r#"overflow="hidden""#);
    assert!(
        clipped < whole / 2,
        "an ancestor's clip still cuts it ({clipped} of {whole})"
    );
}

/// A held `:focus-visible` on a link draws its outline whatever else holds
/// the keyboard's focus.
#[test]
fn a_held_focus_visible_link_rings_while_another_node_has_focus() {
    let src = r##"component App
  view
    column width=320 height=200 padding=30 background-color="#ffffff"
      input value="" testId="other"
      text "Docs" href="/docs" font-size=20 testId="link"
        :focus-visible
          outline = "3px solid #cc0000"
          outline-offset = "4px"
"##;
    let mut p = boot_with(src);
    hold_focus_visible(&mut p, "link");
    let alone = red_pixels(&mut p, [204, 0, 0]);
    assert!(alone > 200, "the held ring paints (red={alone})");
    p.key_down("Tab", 10.);
    let other = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("other")[0]).unwrap().id
    };
    assert_eq!(p.focus(), Some(other));
    assert_eq!(red_pixels(&mut p, [204, 0, 0]), alone);
}

/// A child that inherits `color` takes its parent's active `:hover` colour
/// as its `currentcolor`, as it does when its own look clears `color`.
#[test]
fn a_focus_outlines_currentcolor_follows_a_parents_hover_colour() {
    let src = r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=220 padding=30 background-color="#ffffff" color="#000000"
      box width=240 height=140 padding=40 testId="parent"
        :hover
          color = "#ff0000"
        box press=go width=120 height=40 background-color="#ffffff" testId="child"
          :focus-visible
            outline = "3px solid currentcolor"
            outline-offset = "4px"
"##;
    let mut p = boot_with(src);
    let parent = rect(&mut p, "parent");
    let child = rect(&mut p, "child");
    p.pointer_move(parent.0 + 10., parent.1 + 10., 0.).unwrap();
    p.key_down("Tab", 10.);
    p.frame();
    let ring = pixel(&mut p, child.0 + child.2 / 2., child.1 - 5.5);
    assert!(
        near(ring, [255, 0, 0]),
        "the ring is the hover's red, got {ring:?}"
    );
}

/// A `link` element is a box: the keyboard's focus rings it as any focus
/// target, a `:focus-visible outline-offset` moving the ring (a text link
/// rings its fragments instead).
#[test]
fn a_link_elements_focus_ring_wraps_its_box_at_its_offset() {
    let src = r##"component App
  view
    column width=320 height=240 padding=40 gap=40 background-color="#ffffff"
      link href="/a" width=120 height=40 background-color="#ffffff" testId="plain"
        text "Plain" font-size=20
      link href="/b" width=120 height=40 background-color="#ffffff" testId="offset"
        :focus-visible
          outline-offset = "8px"
        text "Offset" font-size=20
"##;
    let mut p = boot_with(src);
    let (plain, offset) = (rect(&mut p, "plain"), rect(&mut p, "offset"));
    let white = [255, 255, 255];
    assert_eq!(pixel(&mut p, plain.0 + 60., plain.1 + 1.), white);
    p.key_down("Tab", 0.);
    p.frame();
    let edge = pixel(&mut p, plain.0 + 60., plain.1 + 1.);
    assert_ne!(edge, white, "the platform ring on the link's edge");
    p.key_down("Tab", 10.);
    p.frame();
    assert_eq!(
        pixel(&mut p, plain.0 + 60., plain.1 + 1.),
        white,
        "it moved on"
    );
    // 8 points out, 2 wide: the gap inside it stays clear.
    assert_eq!(pixel(&mut p, offset.0 + 60., offset.1 - 4.), white, "gap");
    let ring = pixel(&mut p, offset.0 + 60., offset.1 - 9.);
    assert_ne!(ring, white, "the ring at its offset");
}

/// A text's `currentcolor` line takes the colour a parent's `:hover` look
/// gives the text, as its focus outline does, though the painter's glyphs
/// keep the base colour (LLP 1121 D8: Linux's looks paint the box alone).
#[test]
fn a_texts_currentcolor_line_takes_its_parents_hover_colour() {
    let src = r##"component App
  view
    column width=300 height=220 padding=30 background-color="#ffffff" color="#000000"
      box width=240 height=140 padding=40 testId="parent"
        :hover
          color = "#ff0000"
        text "Docs" font-size=20 testId="child"
          :hover
            text-decoration = "underline currentcolor 4px"
"##;
    let mut p = boot_with(src);
    let child = rect(&mut p, "child");
    p.pointer_move(child.0 + 5., child.1 + 5., 0.).unwrap();
    let red = red_pixels(&mut p, [255, 0, 0]);
    assert!(red > 100, "the hover's red line (red={red})");
}

/// Pressing a parent with `:active color="red"` paints a held `:focus-visible`
/// child's `outline="2px solid currentcolor"` red even when the child clears
/// `color="unset"` in `:focus-visible` (both with and without an own base color).
#[test]
fn held_focus_visible_child_with_color_unset_uses_parents_active_press_color() {
    for (label, child_color) in [("inherited-base", ""), ("own-base", " color=\"#0000ff\"")] {
        let src = format!(
            r##"component App
  state n = 0
  action go
    n = n + 1
  view
    column width=300 height=220 padding=30 background-color="#ffffff" color="#000000"
      box press=go width=240 height=140 padding=40 color="#000000" testId="parent"
        :active
          color = "#ff0000"
        box press=go width=120 height=40 background-color="#ffffff"{child_color} testId="child"
          :focus-visible
            color = "unset"
            outline = "3px solid currentcolor"
            outline-offset = "4px"
"##
        );
        let mut p = boot_with(&src);
        let parent = rect(&mut p, "parent");
        let child = rect(&mut p, "child");
        hold_focus_visible(&mut p, "child");
        // Press the parent (outside the child so the parent owns the active press).
        p.pointer_down(parent.0 + 5., parent.1 + 5., 0.).unwrap();
        p.tick(1000.);
        p.frame();
        let ring = pixel(&mut p, child.0 + child.2 / 2., child.1 - 5.5);
        assert!(
            near(ring, [255, 0, 0]),
            "{label}: child outline with color=\"unset\" must take parent's pressed red, got {ring:?}"
        );
    }
}

/// CSS Text Decoration 3 §2.1: a block-level `input` receives its in-flow
/// ancestor's `text-decoration` consistently before and during `:hover`
/// (matching Chromium and `field_shadow_tests.rs`), while an out-of-flow
/// `input` stops propagation from ancestors above it.
#[test]
fn parent_underline_propagation_on_plain_inputs_matches_before_and_during_hover() {
    let src = r##"component App
  view
    column width=300 height=220 padding=20 background-color="#ffffff"
      box width=240 height=160 padding=16 position="relative" text-decoration="underline #ff0000 4px" testId="parent"
        input appearance="none" value="Docs" width=180 height=40 font-size=20 color="#000000" testId="inflow"
          :hover
            text-decoration = "line-through #0000ff 4px"
        input appearance="none" value="Docs" position="absolute" top=80 left=16 width=180 height=40 font-size=20 color="#000000" testId="floating"
          :hover
            text-decoration = "line-through #0000ff 4px"
"##;
    let mut p = boot_with(src);
    let r_in = rect(&mut p, "inflow");
    let r_abs = rect(&mut p, "floating");
    let count_in = |p: &mut Presenter<()>, r: (f32, f32, f32, f32), want: [u8; 3]| {
        let shot = p.frame();
        let (x0, y0) = (r.0.max(0.) as u32, r.1.max(0.) as u32);
        let (x1, y1) = (
            ((r.0 + r.2) as u32).min(shot.width()),
            ((r.1 + r.3) as u32).min(shot.height()),
        );
        let mut n = 0;
        for py in y0..y1 {
            for px in x0..x1 {
                let c = shot.pixel(px, py).unwrap().demultiply();
                if near([c.red(), c.green(), c.blue()], want) {
                    n += 1;
                }
            }
        }
        n
    };
    let red_before = count_in(&mut p, r_in, [255, 0, 0]);
    assert!(
        red_before > 40,
        "in-flow block input receives parent's red underline before hover (red={red_before})"
    );
    assert_eq!(count_in(&mut p, r_in, [0, 0, 255]), 0);
    assert_eq!(
        count_in(&mut p, r_abs, [255, 0, 0]),
        0,
        "out-of-flow input stops parent's red underline before hover"
    );

    p.pointer_move(r_in.0 + 10., r_in.1 + 10., 0.).unwrap();
    let red_hover = count_in(&mut p, r_in, [255, 0, 0]);
    let blue_hover = count_in(&mut p, r_in, [0, 0, 255]);
    assert_eq!(
        red_hover, red_before,
        "hovering in-flow input keeps parent's underline identical"
    );
    assert!(
        blue_hover > 40,
        "hovered in-flow input adds its own blue line-through (blue={blue_hover})"
    );

    p.pointer_move(r_abs.0 + 10., r_abs.1 + 10., 10.).unwrap();
    assert_eq!(
        count_in(&mut p, r_abs, [255, 0, 0]),
        0,
        "hovered out-of-flow input still stops parent's red underline"
    );
    assert!(
        count_in(&mut p, r_abs, [0, 0, 255]) > 40,
        "hovered out-of-flow input draws its own blue line-through"
    );
}

/// An ancestor's line is in the ancestor's scheme (LLP 1034 §8), through a field
/// and a paragraph of another scheme alike: a dark box's `light-dark()` underline
/// is the dark colour whatever the text's own scheme.
#[test]
fn an_ancestors_line_is_drawn_in_the_ancestors_scheme() {
    for inner in ["light", "dark"] {
        let src = format!(
            r##"component App
  view
    column width=300 height=220 padding=20 background-color="#ffffff"
      box width=260 height=180 padding=16 gap=12 color-scheme="dark" testId="parent"
        :hover
          text-decoration = "underline light-dark(#ff0000, #0000ff) 5px"
        input appearance="none" value="Docs" width=180 height=40 font-size=20 color="#000000" color-scheme="{inner}" testId="field"
        text "Docs" font-size=20 color="#000000" color-scheme="{inner}" testId="para"
"##
        );
        let mut p = boot_with(&src);
        let parent = rect(&mut p, "parent");
        let rects = [
            ("field", rect(&mut p, "field")),
            ("para", rect(&mut p, "para")),
        ];
        p.pointer_move(parent.0 + 4., parent.1 + 4., 0.).unwrap();
        let shot = p.frame();
        for (id, r) in rects {
            let count = |want: [u8; 3]| {
                let mut n = 0;
                for py in r.1.max(0.) as u32..((r.1 + r.3) as u32).min(shot.height()) {
                    for px in r.0.max(0.) as u32..((r.0 + r.2) as u32).min(shot.width()) {
                        let c = shot.pixel(px, py).unwrap().demultiply();
                        n += usize::from(near([c.red(), c.green(), c.blue()], want));
                    }
                }
                n
            };
            assert!(
                count([0, 0, 255]) > 40,
                "{inner} {id}: the dark box's blue line"
            );
            assert_eq!(
                count([255, 0, 0]),
                0,
                "{inner} {id}: never the light colour"
            );
        }
    }
}

/// An ancestor's line in the accent is that box's accent: a blue-accent box's
/// `AccentColor` underline stays blue through a field and a paragraph that
/// author a red accent of their own.
#[test]
fn an_ancestors_line_in_the_accent_is_the_ancestors_accent() {
    let src = r##"component App
  view
    column width=300 height=220 padding=20 background-color="#ffffff"
      box width=260 height=180 padding=16 gap=12 accent-color="#0000ff" testId="parent"
        :hover
          text-decoration = "underline AccentColor 5px"
        input appearance="none" value="Docs" width=180 height=40 font-size=20 color="#000000" accent-color="#ff0000" testId="field"
        text "Docs" font-size=20 color="#000000" accent-color="#ff0000" testId="para"
"##;
    let mut p = boot_with(src);
    let parent = rect(&mut p, "parent");
    let rects = [
        ("field", rect(&mut p, "field")),
        ("para", rect(&mut p, "para")),
    ];
    p.pointer_move(parent.0 + 4., parent.1 + 4., 0.).unwrap();
    let shot = p.frame();
    for (id, r) in rects {
        let count = |want: [u8; 3]| {
            let mut n = 0;
            for py in r.1.max(0.) as u32..((r.1 + r.3) as u32).min(shot.height()) {
                for px in r.0.max(0.) as u32..((r.0 + r.2) as u32).min(shot.width()) {
                    let c = shot.pixel(px, py).unwrap().demultiply();
                    n += usize::from(near([c.red(), c.green(), c.blue()], want));
                }
            }
            n
        };
        assert!(count([0, 0, 255]) > 40, "{id}: the box's blue accent");
        assert_eq!(count([255, 0, 0]), 0, "{id}: never its own red accent");
    }
}
