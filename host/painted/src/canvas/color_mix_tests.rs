//! #3188: a `color-mix()` built at run time, painted by the CPU raster and
//! sent in Android's Canvas stream, light and dark.

use super::super::{
    clip::{CLIP_UNION, MASK_LAYER},
    gradient::SHADER,
    stream, Recorder, CLIP_PATH, CLIP_RRECT, FINISHED, LAYER, MATRIX, RESTORE, ROW_BEGIN, RRECT,
};
use crate::presenter::{PainterChoice, Presenter};
use std::path::PathBuf;

/// The issue's app: bound mixes in `background-color`, inside
/// `light-dark()` and in a gradient's stops, beside the same rows unmixed.
const ISSUE_3188_APP: &str = r##"component App
  state tint = "#5a6a6f"
  view
    main viewport-fit="cover" width="100%" height="100%" background-color="#ffffff"
      column padding="80px 24px" gap=12
        box height=48 testId="plain" background-color=tint
        box height=48 testId="mix" background-color=`color-mix(in srgb, ${tint} 30%, #ffffff)`
        box height=48 testId="pair" background-color=`light-dark(${tint}, #222222)`
        box height=48 testId="pair-mix" background-color=`light-dark(color-mix(in srgb, ${tint} 30%, #ffffff), color-mix(in srgb, ${tint} 30%, #000000))`
        box height=48 testId="gradient" background-image=`linear-gradient(90deg, ${tint}, #ffffff)`
        box height=48 testId="gradient-mix" background-image=`linear-gradient(90deg, color-mix(in srgb, ${tint} 30%, #ffffff), #ffffff)`
        box height=48 testId="gradient-pair" background-image=`linear-gradient(90deg, light-dark(${tint}, #222222), #ffffff)`
"##;

fn boot(source: &str) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (320.0, 640.0),
        1.0,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

type DeviceRect = (f32, f32, f32, f32);

struct RecordedFrame {
    fills: Vec<(DeviceRect, u32)>,
    shaders: Vec<(DeviceRect, Vec<(f32, u32)>)>,
}

/// Recorded solid fills and shaded gradients paired with their device bounds.
fn record_android_frame(p: &mut Presenter<()>) -> RecordedFrame {
    p.brush.replace_backend(Box::new(Recorder::new()));
    p.frame();
    let ops = FINISHED
        .with(|f| f.borrow_mut().take())
        .expect("recorded Android Canvas frame");
    let mut matrix = [1.0f32, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut stack: Vec<[f32; 6]> = Vec::new();
    let mut pending_shader: Option<Vec<(f32, u32)>> = None;
    let mut fills = Vec::new();
    let mut shaders = Vec::new();
    let mut at = 0;
    while at < ops.len() {
        match ops[at] {
            MATRIX => {
                for (i, slot) in matrix.iter_mut().enumerate() {
                    *slot = f32::from_bits(ops[at + 1 + i]);
                }
            }
            CLIP_RRECT | CLIP_PATH | CLIP_UNION | LAYER | MASK_LAYER => {
                stack.push(matrix);
            }
            RESTORE => {
                matrix = stack.pop().expect("balanced RESTORE");
            }
            SHADER => {
                let count = ops[at + 16] as usize;
                assert!(count >= 2, "a gradient has at least two stops");
                let stops = (0..count)
                    .map(|i| (f32::from_bits(ops[at + 17 + 2 * i]), ops[at + 18 + 2 * i]))
                    .collect();
                pending_shader = Some(stops);
            }
            RRECT => {
                assert_eq!(matrix[1], 0.0, "expected axis-aligned matrix");
                assert_eq!(matrix[2], 0.0, "expected axis-aligned matrix");
                let x = f32::from_bits(ops[at + 2]);
                let y = f32::from_bits(ops[at + 3]);
                let w = f32::from_bits(ops[at + 4]);
                let h = f32::from_bits(ops[at + 5]);
                let rect = (
                    matrix[0] * x + matrix[4],
                    matrix[3] * y + matrix[5],
                    matrix[0] * w,
                    matrix[3] * h,
                );
                if let Some(stops) = pending_shader.take() {
                    shaders.push((rect, stops));
                } else {
                    fills.push((rect, ops[at + 1]));
                }
            }
            _ => {}
        }
        at = match ops[at] {
            ROW_BEGIN => at + 6,
            _ => stream::end(&ops, at).expect("valid Android Canvas stream"),
        };
    }
    assert!(pending_shader.is_none(), "unconsumed SHADER op");
    RecordedFrame { fills, shaders }
}

fn same_rect(got: DeviceRect, want: exact_kernel::Frame) -> bool {
    (got.0 - want.x).abs() < 0.5
        && (got.1 - want.y).abs() < 0.5
        && (got.2 - want.width).abs() < 0.5
        && (got.3 - want.height).abs() < 0.5
}

fn close_rgb(got: (u8, u8, u8), want: (u8, u8, u8), tol: u8) -> bool {
    got.0.abs_diff(want.0) <= tol && got.1.abs_diff(want.1) <= tol && got.2.abs_diff(want.2) <= tol
}

fn near_argb(got: u32, want: (u8, u8, u8), tol: u8) -> bool {
    let [_, r, g, b] = got.to_be_bytes();
    got >> 24 == 0xFF && close_rgb((r, g, b), want, tol)
}

#[test]
fn issue_3188_seven_boxes_paint_on_painted_host_and_android_stream() {
    let mut p = boot(ISSUE_3188_APP);
    let logs: Vec<&str> = p
        .host()
        .runner()
        .journal()
        .filter(|l| !l.contains("boot:") && !l.contains("trust roots:"))
        .collect();
    assert!(logs.is_empty(), "unexpected logs: {logs:#?}");

    let box_rect = |p: &Presenter<()>, id: &str| {
        let k = p.host().kernel();
        let key = k.find_by_test_id(id)[0];
        k.laid_out_frame(key).unwrap().0
    };
    let rgb = |frame: &tiny_skia::Pixmap, x: f32, y: f32| {
        let c = frame.pixel(x as u32, y as u32).unwrap();
        (c.red(), c.green(), c.blue())
    };
    let plain = (90, 106, 111);
    let mix = (206, 210, 212);
    let white = (255, 255, 255);

    // The CPU raster, light and dark.
    for dark in [false, true] {
        p.set_system_scheme(dark);
        let frame = p.frame();
        let at = |id: &str, x: fn(f32, f32) -> f32| {
            let r = box_rect(&p, id);
            rgb(&frame, x(r.x, r.width), r.y + r.height / 2.0)
        };
        let center = |id| at(id, |x, w| x + w / 2.0);
        let pair = if dark { (34, 34, 34) } else { plain };
        let pair_mix = if dark { (27, 32, 33) } else { mix };
        assert_eq!(center("plain"), plain, "plain dark={dark}");
        assert!(close_rgb(center("mix"), mix, 1), "mix dark={dark}");
        assert_eq!(center("pair"), pair, "pair dark={dark}");
        assert!(
            close_rgb(center("pair-mix"), pair_mix, 1),
            "pair-mix dark={dark}"
        );
        for (id, left) in [
            ("gradient", plain),
            ("gradient-mix", mix),
            ("gradient-pair", pair),
        ] {
            let (l, r) = (at(id, |x, _| x + 2.0), at(id, |x, w| x + w - 2.0));
            assert!(
                close_rgb(l, left, 4),
                "{id} left dark={dark}: {l:?}, want ~{left:?}"
            );
            assert!(close_rgb(r, white, 4), "{id} right dark={dark}: {r:?}");
        }
    }

    // Android's Canvas stream, light and dark: check each recorded fill and
    // shader against its own box's bounds so omitting a box with the same
    // colour (light-mode `mix` vs `pair-mix`) fails the test.
    let argb = |(r, g, b): (u8, u8, u8)| {
        0xFF00_0000 | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    };
    for dark in [false, true] {
        p.set_system_scheme(dark);
        let RecordedFrame { fills, shaders } = record_android_frame(&mut p);
        let pair = if dark { (34, 34, 34) } else { plain };
        let pair_mix = if dark { (27, 32, 33) } else { mix };
        for (id, want, exact) in [
            ("plain", plain, true),
            ("mix", mix, false),
            ("pair", pair, true),
            ("pair-mix", pair_mix, false),
        ] {
            let want_rect = box_rect(&p, id);
            let colour = fills
                .iter()
                .find(|(rect, _)| same_rect(*rect, want_rect))
                .map(|(_, c)| *c)
                .unwrap_or_else(|| {
                    panic!("no RRECT at {id} ({want_rect:?}) dark={dark}: {fills:#x?}")
                });
            if exact {
                assert_eq!(colour, argb(want), "{id} dark={dark}");
            } else {
                assert!(
                    near_argb(colour, want, 1),
                    "{id} dark={dark}: {colour:#x}, want ~{want:?}"
                );
            }
        }
        for (id, left, exact) in [
            ("gradient", plain, true),
            ("gradient-mix", mix, false),
            ("gradient-pair", pair, true),
        ] {
            let want_rect = box_rect(&p, id);
            let stops = shaders
                .iter()
                .find(|(rect, _)| same_rect(*rect, want_rect))
                .map(|(_, s)| s)
                .unwrap_or_else(|| {
                    panic!("no SHADER at {id} ({want_rect:?}) dark={dark}: {shaders:#x?}")
                });
            let first = stops.first().unwrap().1;
            let last = stops.last().unwrap().1;
            if exact {
                assert_eq!((first, last), (argb(left), argb(white)), "{id} dark={dark}");
            } else {
                assert!(
                    near_argb(first, left, 1) && last == argb(white),
                    "{id} dark={dark}: {first:#x}..{last:#x}"
                );
            }
        }
    }
}

/// #3188's card: a cover's colour from data mixed 9% into the design's
/// `surface`, painted in each scheme by the CPU raster and in Android's
/// Canvas stream.
#[test]
fn a_token_in_a_bound_mix_paints_in_each_scheme() {
    let dir = crate::TestDir::new("exact-painted-token-mix");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  surface = light-dark(#ffffff, #1c1c1e)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  state tint = \"#5a6a6f\"\n  view\n    main width=\"100%\" height=\"100%\" background-color=\"#808080\"\n      box height=48 testId=\"card\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let bytes = contract::bake(plan, ()).unwrap().encode();
    let (mut p, error) = Presenter::boot_with(
        &bytes,
        (),
        (320.0, 640.0),
        1.0,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    assert!(
        !p.host().runner().journal().any(|l| l.contains("invalid")),
        "the mix is made"
    );
    let card = {
        let k = p.host().kernel();
        k.laid_out_frame(k.find_by_test_id("card")[0]).unwrap().0
    };
    // 9% of #5a6a6f over #ffffff, and over #1c1c1e.
    let schemes = [(false, (240, 242, 242)), (true, (34, 35, 37))];
    for (dark, want) in schemes {
        p.set_system_scheme(dark);
        let frame = p.frame();
        let c = frame
            .pixel(
                (card.x + card.width / 2.0) as u32,
                (card.y + card.height / 2.0) as u32,
            )
            .unwrap();
        let got = (c.red(), c.green(), c.blue());
        assert!(close_rgb(got, want, 1), "CPU dark={dark}: {got:?}");
    }
    for (dark, want) in schemes {
        p.set_system_scheme(dark);
        let RecordedFrame { fills, .. } = record_android_frame(&mut p);
        let (_, colour) = fills
            .iter()
            .find(|(rect, _)| same_rect(*rect, card))
            .unwrap_or_else(|| panic!("no RRECT for the card dark={dark}: {fills:#x?}"));
        assert!(
            near_argb(*colour, want, 1),
            "Android dark={dark}: {colour:#x}"
        );
    }
}

/// A mixed gradient stop is a modern colour, so a gradient without an
/// explicit `in` interpolates in Oklab: its midpoint matches Chromium's
/// `(140, 83, 162)` Oklab midpoint, explicit `in srgb` keeps `(127, 0, 128)`,
/// a single-arm `light-dark()` keeps the legacy arm in sRGB `(127, 0, 127)`
/// while mixing the other arm in Oklab `(140, 83, 162)`, and an equal mix of
/// `#000000` and `#0f0000` resolves its stop to red byte 8.
#[test]
fn mixed_gradient_stop_interpolates_in_oklab_matching_chromium() {
    let source = r##"component App
  state red = "red"
  state black = "#000000"
  state web_top = "linear-gradient(90deg, -exact-platform-color(web color-mix(in srgb, red, blue), red), blue), linear-gradient(90deg, color-mix(in srgb, white, black), white)"
  view
    main width="100%" height="100%" background-color="#ffffff"
      column padding="24px" gap=12
        box height=48 testId="oklab" background-image=`linear-gradient(90deg, color-mix(in srgb, ${red}, #fd0000), blue)`
        box height=48 testId="srgb" background-image=`linear-gradient(90deg in srgb, color-mix(in srgb, ${red}, #fd0000), blue)`
        box height=48 testId="half-dark" background-image=`linear-gradient(90deg, color-mix(in srgb, ${black}, #0f0000), white)`
        box height=48 testId="ld-light-mix" background-image=`linear-gradient(90deg, light-dark(color-mix(in srgb, ${red}, red), red), blue)`
        box height=48 testId="ld-dark-mix" background-image=`linear-gradient(90deg, light-dark(red, color-mix(in srgb, ${red}, red)), blue)`
        box height=48 testId="ld-both-mix" background-image=`linear-gradient(90deg, light-dark(color-mix(in srgb, ${red}, red), color-mix(in srgb, ${red}, red)), blue)`
        box height=48 testId="platform-top" background-image=web_top
"##;
    let mut p = boot(source);
    let logs: Vec<&str> = p
        .host()
        .runner()
        .journal()
        .filter(|l| l.contains("invalid"))
        .collect();
    assert!(logs.is_empty(), "unexpected logs: {logs:#?}");

    let box_rect = |p: &Presenter<()>, id: &str| {
        let k = p.host().kernel();
        let key = k.find_by_test_id(id)[0];
        k.laid_out_frame(key).unwrap().0
    };
    let oklab_mid = (140, 83, 162);
    let srgb_mid = (127, 0, 128);
    let legacy_mid = (127, 0, 127);
    let half_dark_left = (8, 0, 0);

    for dark in [false, true] {
        p.set_system_scheme(dark);
        let frame = p.frame();
        let px = |id: &str, fx: f32| {
            let r = box_rect(&p, id);
            let c = frame
                .pixel((r.x + r.width * fx) as u32, (r.y + r.height / 2.0) as u32)
                .unwrap();
            (c.red(), c.green(), c.blue())
        };
        for (id, want) in [
            ("oklab", oklab_mid),
            ("srgb", srgb_mid),
            ("ld-light-mix", if dark { legacy_mid } else { oklab_mid }),
            ("ld-dark-mix", if dark { oklab_mid } else { legacy_mid }),
            ("ld-both-mix", oklab_mid),
            ("platform-top", legacy_mid),
        ] {
            let got = px(id, 0.5);
            assert!(
                close_rgb(got, want, 2),
                "{id} CPU midpoint dark={dark}: got {got:?}, want ~{want:?}"
            );
        }
        let got_left = px("half-dark", 0.0);
        assert!(
            close_rgb(got_left, half_dark_left, 2),
            "half-dark CPU left dark={dark}: got {got_left:?}, want ~{half_dark_left:?}"
        );
    }

    for dark in [false, true] {
        p.set_system_scheme(dark);
        let RecordedFrame { shaders, .. } = record_android_frame(&mut p);
        let stops_of = |id: &str| {
            let want_rect = box_rect(&p, id);
            shaders
                .iter()
                .find(|(rect, _)| same_rect(*rect, want_rect))
                .map(|(_, s)| s.clone())
                .unwrap_or_else(|| panic!("no SHADER at {id} dark={dark}"))
        };
        let mid_stop = |stops: &[(f32, u32)]| {
            stops
                .iter()
                .find(|(at, _)| (*at - 0.5).abs() < 1e-3)
                .map(|(_, c)| *c)
        };
        let oklab_stops = stops_of("oklab");
        assert!(
            near_argb(
                mid_stop(&oklab_stops).expect("Oklab sampled midpoint"),
                oklab_mid,
                2
            ),
            "oklab SHADER dark={dark}: {oklab_stops:#x?}"
        );
        let srgb_stops = stops_of("srgb");
        assert!(
            near_argb(
                mid_stop(&srgb_stops).expect("explicit in srgb sampled midpoint"),
                srgb_mid,
                2
            ),
            "srgb SHADER dark={dark}: {srgb_stops:#x?}"
        );
        let half_dark_stops = stops_of("half-dark");
        assert_eq!(
            half_dark_stops.first().unwrap().1,
            0xFF08_0000,
            "half-dark SHADER first stop dark={dark}: {half_dark_stops:#x?}"
        );
        for (id, want_oklab) in [
            ("ld-light-mix", !dark),
            ("ld-dark-mix", dark),
            ("ld-both-mix", true),
        ] {
            let stops = stops_of(id);
            if want_oklab {
                assert!(
                    near_argb(
                        mid_stop(&stops).expect("Oklab sampled midpoint"),
                        oklab_mid,
                        2
                    ),
                    "{id} SHADER dark={dark}: {stops:#x?}"
                );
            } else {
                assert_eq!(
                    stops,
                    vec![(0.0, 0xFFFF_0000), (1.0, 0xFF00_00FF)],
                    "{id} SHADER dark={dark} must stay raw legacy sRGB stops"
                );
            }
        }
    }
}

/// A `color-mix()` the runner makes paints its box; one it does not logs
/// its `invalid` line, which says why for a platform colour, and leaves the
/// box unpainted on the painted host.
#[test]
fn run_time_mixes_paint_or_journal_on_painted_host() {
    let made = [
        "color-mix(#5a6a6f, #ffffff)",
        "color-mix(in oklab, #5a6a6f, #ffffff)",
        "color-mix(in srgb-linear, #5a6a6f, #ffffff)",
        "color-mix(in hsl longer hue, #5a6a6f, #ffffff)",
        "color-mix(in srgb, #5a6a6f80, #ffffff)",
        "color-mix(in srgb, #5a6a6f, transparent)",
        "color-mix(in srgb, hsl(0 100% 50%), #ffffff)",
        "color-mix(in srgb, color-mix(in srgb, #5a6a6f, #ffffff), #000000)",
        "color-mix(in srgb, #5a6a6f 9%, light-dark(#ffffff, #000000))",
        "color-mix(in srgb, #5a6a6f /* tint */ 30%, #ffffff)",
        "color-mix(in srgb, #5a6a6f, #ffffff, #000000)",
        "color-mix(in srgb, #5a6a6f 30%, #ffffff 30%)",
    ];
    let refused = [
        ("color-mix(in srgb shorter hue, #5a6a6f, #ffffff)", false),
        ("color-mix(in srgb, rgb(none 0 0), #ffffff)", false),
        ("color-mix(in srgb, #5a6a6f 9%, surface)", false),
        ("color-mix(in srgb, #5a6a6f 9%, -exact-label)", true),
        ("color-mix(in srgb, #5a6a6f 9%, AccentColor)", true),
        ("color-mix(in srgb, #5a6a6f 9%, currentcolor)", false),
        ("color-mix(in srgb, #5a6a6f calc(30%), #ffffff)", false),
        ("color-mix(in srgb, #5a6a6f 101%, #ffffff)", false),
        ("color-mix(in s\\72 gb, #5a6a6f, #ffffff)", false),
    ];
    let mut source = "component App\n  state tint = \"#5a6a6f\"\n  state white = \"#ffffff\"\n  view\n    main width=\"100%\" height=\"100%\" background-color=\"#ffffff\"\n      column\n".to_string();
    let texts = made.iter().chain(refused.iter().map(|(t, _)| t));
    for (i, text) in texts.enumerate() {
        let bound = text
            .replace('\\', "\\\\")
            .replace("#5a6a6f", "${tint}")
            .replace("#ffffff", "${white}");
        source += &format!("        box height=10 testId=\"r{i}\" background-color=`{bound}`\n");
    }
    let mut p = boot(&source);
    let k = p.host().kernel();
    let id = |i: usize| {
        k.node_by_key(k.find_by_test_id(&format!("r{i}"))[0])
            .unwrap()
            .id
    };
    let lines: Vec<String> = p
        .host()
        .runner()
        .journal()
        .filter(|l| l.contains("invalid"))
        .map(str::to_owned)
        .collect();
    let want: Vec<String> = refused
        .iter()
        .enumerate()
        .map(|(i, (text, platform))| {
            let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
            let why = match platform {
                true => format!("{}: ", exact_kernel::style::color_mix::PLATFORM_OPERAND),
                false => String::new(),
            };
            let id = id(made.len() + i);
            format!("t=0 {why}view {id}: invalid background-color value \"{escaped}\"; unset")
        })
        .collect();
    assert_eq!(lines, want);
    let frame = p.frame();
    for i in 0..made.len() + refused.len() {
        let k = p.host().kernel();
        let key = k.find_by_test_id(&format!("r{i}"))[0];
        let r = k.laid_out_frame(key).unwrap().0;
        let c = frame
            .pixel((r.x + r.width / 2.0) as u32, (r.y + r.height / 2.0) as u32)
            .unwrap();
        let white = (c.red(), c.green(), c.blue()) == (255, 255, 255);
        assert_eq!(white, i >= made.len(), "r{i}");
    }
}
