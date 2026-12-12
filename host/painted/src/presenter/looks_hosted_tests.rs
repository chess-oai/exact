//! Hosted Android `EditText` and Material `field_label` tests for state-part
//! text decorations and foreground colours (LLP 1121 D8, LLP 1115.001 D8/D9).
use super::*;

/// Field metrics for the Android reader's hosted fields, without a shell.
struct HostedShell;

impl crate::fields::FieldMetrics for HostedShell {
    fn measure(&self, face: &crate::fields::FieldFace, text: &str, width: Option<f32>) -> [f32; 3] {
        let w = width.unwrap_or_else(|| text.chars().count() as f32 * face.size * 0.5);
        [w, face.size * 1.25, face.size]
    }
}

static HOSTED_SHELL: HostedShell = HostedShell;

/// Field `index`'s look slice in `Presenter::reader_fields`' statement.
fn hosted_look_words(words: &[i32], index: usize) -> &[i32] {
    let skip_str = |at: usize| -> usize { at + 1 + (words[at] as usize).div_ceil(4) };
    let mut at = 1;
    for _ in 0..index {
        at = skip_str(at + 13) + crate::presenter::hosted::LOOK_WORDS;
        for _ in 0..5 {
            at = skip_str(at);
        }
    }
    let look = skip_str(at + 13);
    &words[look..look + crate::presenter::hosted::LOOK_WORDS]
}

/// The first hosted field's `what`, ink, decoration colour and thickness words.
fn hosted_look(words: &[i32]) -> (i32, i32, i32, f32) {
    let l = hosted_look_words(words, 0);
    (l[0], l[6], l[18], f32::from_bits(l[19] as u32))
}

#[test]
fn hosted_android_field_emits_focus_text_decoration_and_clears_on_blur() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=160 padding=20 background-color="#ffffff"
      input value="Docs" width=180 height=40 testId="field"
        :focus-visible
          text-decoration = "underline #ff0000 3px"
      button "Other" testId="other"
"##;
    let mut p = boot_with(src);
    let read_look = |words: &[i32]| {
        let (what, _, color, thickness) = hosted_look(words);
        (what, color, thickness)
    };
    let initial = p.reader_fields(1.0).expect("initial hosted statement");
    let (what0, color0, thick0) = read_look(&initial);
    assert_eq!(what0 & (2048 | 4096), 0, "no decoration before focus");
    assert_eq!(color0, 0);
    assert_eq!(thick0, 0.0);

    // Tab to the hosted field: `:focus-visible` emits underline, red ARGB, and 3px thickness.
    p.key_down("Tab", 10.);
    p.frame();
    let focused = p.reader_fields(1.0).expect("focused hosted statement");
    let (what1, color1, thick1) = read_look(&focused);
    assert_ne!(what1 & 2048, 0, "underline bit must be set on focus");
    assert_eq!(what1 & 4096, 0, "strike bit must stay clear");
    assert_eq!(color1, 0xffff_0000u32 as i32, "red decoration color");
    assert!(
        (thick1 - 3.0).abs() < 1e-3,
        "expected 3px thickness, got {thick1}"
    );

    // Tab away to the button: decoration clears completely.
    p.key_down("Tab", 20.);
    p.frame();
    let blurred = p.reader_fields(1.0).expect("blurred hosted statement");
    let (what2, color2, thick2) = read_look(&blurred);
    assert_eq!(what2 & (2048 | 4096), 0, "decoration must clear on blur");
    assert_eq!(color2, 0);
    assert_eq!(thick2, 0.0);
}

/// `:focus-visible color="unset"` on a native field inherits its parent's
/// colour (an authored clear takes it through the field's start, LLP 1104
/// D4): the glyphs and the `currentcolor` underline the reader draws agree.
#[test]
fn hosted_android_field_unset_color_inks_glyphs_and_underline_alike() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=160 padding=20 background-color="#ffffff" color="#cc0000"
      input value="Docs" width=180 height=40 color="#0000cc" testId="field"
        :focus-visible
          color = "unset"
          text-decoration = "underline"
"##;
    let mut p = boot_with(src);
    let (_, ink, _, _) = hosted_look(&p.reader_fields(1.0).expect("initial hosted statement"));
    assert_eq!(ink, 0xff00_00ccu32 as i32, "the field's own colour at rest");
    p.key_down("Tab", 10.);
    p.frame();
    let (what, ink, color, _) = hosted_look(&p.reader_fields(1.0).expect("focused statement"));
    assert_ne!(what & 2048, 0, "underlined while focus shows");
    assert_eq!(
        ink, 0xffcc_0000u32 as i32,
        "glyphs take the parent's colour"
    );
    assert_ne!(
        what & (1 << 16),
        0,
        "the underline keeps currentcolor so the reader inks it with the displayed glyphs' colour"
    );
    assert_eq!(color, 0);
}

/// What a hosted field's reader is told of its line: a `currentcolor` one
/// takes the ink of what the field shows, so an empty field's line is its
/// placeholder's colour (as the painter's is), and an authored thickness
/// that comes to none draws no line, where 0 would be the font's own.
#[test]
fn hosted_android_field_currentcolor_and_zero_thickness_lines() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=200 padding=20 gap=10 background-color="#ffffff"
      input value="" placeholder="Name" width=180 height=40 testId="hint"
        ::placeholder
          color = "#ff0000"
        text-decoration = "underline"
      input value="Docs" width=180 height=40 testId="red"
        text-decoration = "underline #00ff00"
      input value="Docs" width=180 height=40 testId="zero"
        text-decoration = "underline 0px"
"##;
    let mut p = boot_with(src);
    let words = p.reader_fields(1.0).expect("hosted statement");
    let look = |field: usize| {
        let l = hosted_look_words(&words, field);
        (l[0], l[6], l[18], f32::from_bits(l[19] as u32))
    };
    const CURRENT_COLOR: i32 = 1 << 16;
    let (what, _, color, _) = look(0);
    assert_ne!(what & 2048, 0, "underlined");
    assert_ne!(what & CURRENT_COLOR, 0, "in the ink of what it shows");
    assert_eq!(color, 0);
    let (what, _, color, _) = look(1);
    assert_eq!(what & CURRENT_COLOR, 0, "a colour of its own");
    assert_eq!(color, 0xff00_ff00u32 as i32);
    let (what, _, _, thickness) = look(2);
    assert_eq!(what & (2048 | 4096), 0, "no line at 0px");
    assert_eq!(thickness, 0.0);
}

/// Hovering an empty hosted Android input with a gray placeholder, `:hover color="red"`
/// and `text-decoration="underline"` (i.e. `currentcolor`) must keep `DECORATION_CURRENT_COLOR`
/// set so the reader draws the line in the placeholder's gray while empty and the hovered red
/// when showing a value.
#[test]
fn hosted_android_field_hover_color_keeps_currentcolor_flag_for_placeholder() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=120 padding=20 background-color="#ffffff"
      input value="" placeholder="Email" width=180 height=40 testId="field"
        ::placeholder
          color = "#777777"
        :hover
          color = "#ff0000"
          text-decoration = "underline"
"##;
    let mut p = boot_with(src);
    let box_rect = rect(&mut p, "field");
    p.pointer_move(box_rect.0 + 10., box_rect.1 + 10., 0.)
        .unwrap();
    let words = p.reader_fields(1.0).expect("hosted statement");
    let (what, ink, deco_color, _) = hosted_look(&words);
    const CURRENT_COLOR: i32 = 1 << 16;
    assert_ne!(what & 2048, 0, "underlined on hover");
    assert_eq!(ink, 0xffff_0000u32 as i32, "hovered value ink is red");
    assert_ne!(
        what & CURRENT_COLOR,
        0,
        "currentcolor flag must stay set so empty field draws placeholder ink, not red"
    );
    assert_eq!(deco_color, 0);
}

/// Hovering an empty default Material input underlines its visible label
/// (`field_label`) while the hosted `EditText` skips its transparent hint; once
/// populated, the floated label stays unlined while the hosted field lines the value.
#[test]
fn material_hovered_empty_default_input_underlines_its_label() {
    if !crate::presenter::control::material_tests::material_process() {
        return;
    }
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=260 padding=16 gap=12 background-color="#ffffff"
      input value="" placeholder="Docs" width=180 testId="empty-red"
        :hover
          text-decoration = "underline #ff0000 3px"
      input value="" placeholder="Docs" width=180 testId="empty-current"
        ::placeholder
          color = "#00aa00"
        :hover
          color = "#0000ff"
          text-decoration = "underline currentcolor 3px"
      input value="Typed" placeholder="Docs" width=180 testId="populated"
        :hover
          text-decoration = "underline #ff0000 3px"
"##;
    let mut p = boot_with(src);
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
    let r_red = rect(&mut p, "empty-red");
    let r_cur = rect(&mut p, "empty-current");
    let r_pop = rect(&mut p, "populated");
    assert_eq!(count_in(&mut p, r_red, [255, 0, 0]), 0, "unlined at rest");

    p.pointer_move(r_red.0 + 10., r_red.1 + 10., 0.).unwrap();
    let red = count_in(&mut p, r_red, [255, 0, 0]);
    assert!(
        red > 20,
        "hovered empty Material label must underline red (red={red})"
    );

    p.pointer_move(r_cur.0 + 10., r_cur.1 + 10., 10.).unwrap();
    let green_hover = count_in(&mut p, r_cur, [0, 170, 0]);
    let blue_hover = count_in(&mut p, r_cur, [0, 0, 255]);
    assert_eq!(
        blue_hover, 0,
        "empty Material label currentcolor must not take hover blue"
    );
    assert!(
        green_hover > 20,
        "empty Material label currentcolor stays placeholder green"
    );

    p.pointer_move(r_pop.0 + 10., r_pop.1 + 10., 20.).unwrap();
    assert_eq!(
        count_in(&mut p, r_pop, [255, 0, 0]),
        0,
        "populated Material input's floated label stays unlined"
    );
    let words = p.reader_fields(1.0).expect("hosted statement");
    const FLOATED_LABEL: i32 = 1 << 17;
    let empty_red = hosted_look_words(&words, 0);
    assert_ne!(
        empty_red[0] & FLOATED_LABEL,
        0,
        "Material field with placeholder marks FLOATED_LABEL so EditText skips duplicate hint lines"
    );
    let pop = hosted_look_words(&words, 2);
    assert_ne!(
        pop[0] & FLOATED_LABEL,
        0,
        "populated Material field still marks FLOATED_LABEL"
    );
    assert_ne!(
        pop[0] & 2048,
        0,
        "populated EditText still gets hover underline"
    );
    assert_eq!(pop[18], 0xffff_0000u32 as i32);
}

/// Hovering a black parent with `:hover color="red"` inks a bare hosted input's
/// value red so its `currentcolor` underline is red when populated while keeping
/// `DECORATION_CURRENT_COLOR` so an empty field still uses its placeholder ink.
#[test]
fn hosted_android_bare_input_inherits_parents_hover_color_for_currentcolor_underline() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=220 padding=16 background-color="#ffffff"
      box width=260 height=180 padding=10 gap=8 color="#000000" testId="parent"
        :hover
          color = "#ff0000"
        input appearance="none" value="Docs" width=180 height=36 testId="populated"
          :hover
            text-decoration = "underline currentcolor"
        input appearance="none" value="" placeholder="Hint" width=180 height=36 testId="empty"
          ::placeholder
            color = "#777777"
          :hover
            text-decoration = "underline currentcolor"
        input value="Native" width=180 height=36 testId="native"
          :hover
            text-decoration = "underline currentcolor"
"##;
    let mut p = boot_with(src);
    const CURRENT_COLOR: i32 = 1 << 16;
    let init = p.reader_fields(1.0).expect("initial hosted statement");
    let native_ink0 = hosted_look_words(&init, 2)[6];
    assert_eq!(
        hosted_look_words(&init, 0)[6],
        0xff00_0000u32 as i32,
        "black at rest"
    );

    let r_pop = rect(&mut p, "populated");
    p.pointer_move(r_pop.0 + 10., r_pop.1 + 10., 0.).unwrap();
    let hovered = p.reader_fields(1.0).expect("hovered populated statement");
    let pop = hosted_look_words(&hovered, 0);
    assert_ne!(pop[0] & 2048, 0, "underlined on hover");
    assert_ne!(pop[0] & CURRENT_COLOR, 0, "keeps currentcolor");
    assert_eq!(pop[18], 0);
    assert_eq!(
        pop[6], 0xffff_0000u32 as i32,
        "bare input takes parent's hover red"
    );

    let r_empty = rect(&mut p, "empty");
    p.pointer_move(r_empty.0 + 10., r_empty.1 + 10., 10.)
        .unwrap();
    let empty_words = p.reader_fields(1.0).expect("hovered empty statement");
    let emp = hosted_look_words(&empty_words, 1);
    assert_eq!(
        emp[0] & (1 << 17),
        0,
        "bare input must not set FLOATED_LABEL"
    );
    assert_ne!(emp[0] & 2048, 0, "empty input underlined on hover");
    assert_ne!(
        emp[0] & CURRENT_COLOR,
        0,
        "empty input keeps currentcolor for placeholder ink"
    );
    assert_eq!(emp[18], 0);
    assert_eq!(emp[6], 0xffff_0000u32 as i32);
    assert_eq!(emp[7], 0xff77_7777u32 as i32, "placeholder ink stays gray");

    let r_nat = rect(&mut p, "native");
    p.pointer_move(r_nat.0 + 10., r_nat.1 + 10., 20.).unwrap();
    let nat_words = p.reader_fields(1.0).expect("hovered native statement");
    assert_eq!(
        hosted_look_words(&nat_words, 2)[6],
        native_ink0,
        "native field keeps FieldText"
    );
}

/// Hovering an ancestor's padding with `:hover text-decoration="underline #ff0000 3px"`
/// carries the ancestor's underline into an in-flow hosted Android field (while keeping
/// an out-of-flow field unlined and preserving any stroke the field itself adds).
#[test]
fn hosted_android_field_receives_in_flow_ancestor_hover_underline() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=220 padding=16 background-color="#ffffff"
      box width=260 height=180 padding=12 gap=8 position="relative" testId="parent"
        :hover
          text-decoration = "underline #ff0000 3px"
        input appearance="none" value="Docs" width=180 height=36 testId="inflow"
          :hover
            text-decoration = "line-through #0000ff 4px"
        input appearance="none" value="Float" position="absolute" top=80 left=12 width=180 height=36 testId="floating"
"##;
    let mut p = boot_with(src);
    let init = p.reader_fields(1.0).expect("initial hosted statement");
    assert_eq!(hosted_look_words(&init, 0)[0] & (2048 | 4096), 0);
    assert_eq!(hosted_look_words(&init, 1)[0] & (2048 | 4096), 0);

    // Hover parent's top padding (outside the child inputs).
    let r_par = rect(&mut p, "parent");
    p.pointer_move(r_par.0 + 4., r_par.1 + 4., 0.).unwrap();
    let hovered = p
        .reader_fields(1.0)
        .expect("hovering parent updates hosted field decoration");
    let inflow = hosted_look_words(&hovered, 0);
    assert_ne!(
        inflow[0] & 2048,
        0,
        "in-flow hosted input must receive parent's hover underline"
    );
    assert_eq!(inflow[18], 0xffff_0000u32 as i32, "parent red underline");
    assert_eq!(
        f32::from_bits(inflow[19] as u32),
        3.0,
        "parent 3px thickness"
    );
    let floating = hosted_look_words(&hovered, 1);
    assert_eq!(
        floating[0] & (2048 | 4096),
        0,
        "out-of-flow hosted input must stop parent's hover underline"
    );

    // Hover the in-flow input itself: parent's red 3px underline AND input's blue 4px line-through
    // are both carried with independent colours and thicknesses.
    let r_in = rect(&mut p, "inflow");
    p.pointer_move(r_in.0 + 10., r_in.1 + 10., 10.).unwrap();
    let both = p
        .reader_fields(1.0)
        .expect("hovering child input adds its own line-through");
    let combined = hosted_look_words(&both, 0);
    assert_ne!(combined[0] & 2048, 0, "keeps parent underline");
    assert_ne!(combined[0] & 4096, 0, "adds child line-through");
    assert_eq!(combined[18], 0xffff_0000u32 as i32, "underline stays red");
    assert_eq!(f32::from_bits(combined[19] as u32), 3.0);
    assert_eq!(combined[20], 0xff00_00ffu32 as i32, "line-through is blue");
    assert_eq!(f32::from_bits(combined[21] as u32), 4.0);

    // Leaving parent clears both strokes.
    p.pointer_move(2.0, 2.0, 20.).unwrap();
    let cleared = p
        .reader_fields(1.0)
        .expect("leaving parent clears propagated strokes");
    assert_eq!(hosted_look_words(&cleared, 0)[0] & (2048 | 4096), 0);
}

/// A hosted field's `text-underline-offset` crosses with its hover underline, in
/// the reader's pixels, so the reader sets the line there rather than at the
/// font's underline position (CSS Text Decoration 4 §2.5).
#[test]
fn hosted_android_field_carries_its_underline_offset() {
    const UNDERLINE_OFFSET: i32 = 1 << 22;
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 2.0);
    let src = r##"component App
  view
    column width=300 height=120 padding=16 background-color="#ffffff"
      input value="Docs" width=180 height=36 text-underline-offset="8px" testId="field"
        :hover
          text-decoration = "underline #ff0000 2px"
"##;
    let mut p = boot_with(src);
    let rest = p.reader_fields(2.0).expect("initial hosted statement");
    assert_eq!(
        hosted_look_words(&rest, 0)[0] & (2048 | UNDERLINE_OFFSET),
        0
    );
    let r = rect(&mut p, "field");
    p.pointer_move(r.0 + 10., r.1 + 10., 0.).unwrap();
    let hovered = p
        .reader_fields(2.0)
        .expect("hovering the field underlines it");
    let look = hosted_look_words(&hovered, 0);
    assert_ne!(look[0] & 2048, 0, "the hover underline");
    assert_ne!(look[0] & UNDERLINE_OFFSET, 0, "at its offset");
    assert_eq!(f32::from_bits(look[22] as u32), 16.0, "8px at a scale of 2");
}

/// An ancestor's line is in the ancestor's scheme (LLP 1034 §8): a dark box's
/// `light-dark()` underline reaches a light field as the dark colour, and the
/// field's own scheme does not change it.
#[test]
fn hosted_android_field_takes_an_ancestors_line_in_the_ancestors_scheme() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    for field_scheme in ["light", "dark"] {
        let src = format!(
            r##"component App
  view
    column width=300 height=160 padding=16 background-color="#ffffff"
      box width=260 height=120 padding=12 color-scheme="dark" testId="parent"
        :hover
          text-decoration = "underline light-dark(#ff0000, #0000ff) 5px"
        input appearance="none" value="Docs" width=180 height=36 color-scheme="{field_scheme}"
"##
        );
        let mut p = boot_with(&src);
        let r = rect(&mut p, "parent");
        p.pointer_move(r.0 + 4., r.1 + 4., 0.).unwrap();
        let hovered = p
            .reader_fields(1.0)
            .expect("hovering the box lines the field");
        let look = hosted_look_words(&hovered, 0);
        assert_ne!(
            look[0] & 2048,
            0,
            "{field_scheme} field takes the box's underline"
        );
        assert_eq!(
            look[18], 0xff00_00ffu32 as i32,
            "{field_scheme} field: the dark box's colour"
        );
    }
}

/// An ancestor's line in the accent is that box's accent: a field that
/// authors a red accent takes a blue-accent box's `AccentColor` underline in blue.
#[test]
fn hosted_android_field_takes_an_ancestors_line_in_the_ancestors_accent() {
    let _guard = crate::fields::host_here(&HOSTED_SHELL, 1.0);
    let src = r##"component App
  view
    column width=300 height=160 padding=16 background-color="#ffffff"
      box width=260 height=120 padding=12 accent-color="#0000ff" testId="parent"
        :hover
          text-decoration = "underline AccentColor 5px"
        input appearance="none" value="Docs" width=180 height=36 accent-color="#ff0000"
"##;
    let mut p = boot_with(src);
    let r = rect(&mut p, "parent");
    p.pointer_move(r.0 + 4., r.1 + 4., 0.).unwrap();
    let hovered = p
        .reader_fields(1.0)
        .expect("hovering the box lines the field");
    let look = hosted_look_words(&hovered, 0);
    assert_ne!(look[0] & 2048, 0, "the field takes the box's underline");
    assert_eq!(look[18], 0xff00_00ffu32 as i32, "in the box's blue accent");
}
