use super::{set_plan_style, set_style, BridgeError};
use exact_kernel::style::color_mix::{resolve, Resolved, PLATFORM_OPERAND};
use exact_kernel::{ColorValue, StyleId, StyleProps, StyleValueError, ViewId};
use exact_plan::Value;

fn made(text: &str) -> String {
    match resolve(text) {
        Resolved::Made(css) => css,
        other => panic!("{text}: {other:?}"),
    }
}

/// #3188: the issue's three values, which every native host refused, and a
/// shadow's and a paint's colour, read as the text the build would write.
#[test]
fn a_mix_built_at_run_time_is_the_colour_the_build_makes() {
    exact_kernel::style::link_all();
    let plan = exact_plan::Plan::default();
    let light = made("color-mix(in srgb, #5a6a6f 30%, #ffffff)");
    let dark = made("color-mix(in srgb, #5a6a6f 30%, #000000)");
    let colour = |text: &str| ColorValue::parse_light_dark(text).unwrap();
    let pair = colour(&format!("light-dark({light}, {dark})"));
    let set = |row: StyleId, text: &str| {
        let mut style = StyleProps::default();
        let value = Value::str(text);
        assert!(
            set_style(&mut style, row as u16, &value, 0).is_err(),
            "{text}"
        );
        set_plan_style(&mut style, row as u16, &value, &plan).unwrap();
        style
    };
    let mix = set(
        StyleId::BackgroundColor,
        "color-mix(in srgb, #5a6a6f 30%, #ffffff)",
    );
    assert_eq!(mix.background_color, Some(colour(&light)));
    let pair_mix = set(
        StyleId::BackgroundColor,
        "light-dark(color-mix(in srgb, #5a6a6f 30%, #ffffff), color-mix(in srgb, #5a6a6f 30%, #000000))",
    );
    assert_eq!(pair_mix.background_color, Some(pair));
    // A mix is a modern colour, so its gradient interpolates in Oklab, as
    // Chromium's does.
    let gradient = set(
        StyleId::BackgroundImage,
        "linear-gradient(90deg, color-mix(in srgb, #5a6a6f 30%, #ffffff), #ffffff)",
    );
    let layer = &gradient.background_image.layers()[0];
    assert_eq!(layer.stops[0].color, colour(&light));
    assert_eq!(
        layer.interpolation(false).map(|i| i.css()).as_deref(),
        Some("in oklab")
    );
    let shadow = set(
        StyleId::BoxShadow,
        "0 2px 4px color-mix(in srgb, #5a6a6f 30%, #ffffff)",
    );
    assert_eq!(shadow.box_shadow.0[0].color, Some(colour(&light)));
    let fill = set(
        StyleId::Fill,
        "url('#color-mix(x') color-mix(in srgb, #5a6a6f 30%, #000000)",
    );
    let exact_kernel::svg::Paint::Url(id, exact_kernel::svg::PaintFallback::Color(c)) = &fill.fill
    else {
        panic!("a url and a fallback colour: {:?}", fill.fill);
    };
    assert_eq!(
        (format!("url(#{id})"), *c),
        ("url(#color-mix(x)".into(), colour(&dark))
    );
}

#[test]
fn a_platform_colour_in_a_mix_is_refused_by_name() {
    exact_kernel::style::link_all();
    let plan = exact_plan::Plan::default();
    for text in [
        "color-mix(in srgb, #5a6a6f 9%, AccentColor)",
        "linear-gradient(color-mix(in srgb, #5a6a6f 9%, -exact-label), white)",
        "color-mix(in srgb, #112233, -exact-platform-color(ios systemBlue, #00f))",
    ] {
        let mut style = StyleProps::default();
        let row = StyleId::from_bit(StyleId::BackgroundColor as u32).unwrap();
        let row = if text.starts_with("linear") {
            StyleId::BackgroundImage
        } else {
            row
        };
        assert_eq!(
            set_plan_style(&mut style, row as u16, &Value::str(text), &plan),
            Err(BridgeError::Style(StyleValueError::PlatformColorMix {
                style: row
            })),
            "{text}"
        );
        assert_eq!(style, StyleProps::default(), "{text}");
    }
    // One outside a mix is data choosing a platform colour (LLP 1095 D3).
    let text = Value::str("-exact-platform-color(ios systemBlue, #00f)");
    let row = StyleId::BackgroundColor;
    let mut style = StyleProps::default();
    assert_eq!(
        set_plan_style(&mut style, row as u16, &text, &plan),
        Err(BridgeError::StyleKind {
            style: row,
            value: text.clone()
        })
    );
}

#[test]
fn a_mix_the_runner_cannot_make_is_refused_as_before() {
    exact_kernel::style::link_all();
    let plan = exact_plan::Plan::default();
    let refused = [
        "color-mix(in srgb, #5a6a6f, #ffffff 101%)",
        "color-mix(in srgb, rgb(none 0 0), #ffffff)",
        "color-mix(in srgb, #5a6a6f 9%, surface)",
        "color-mix(in srgb, #5a6a6f 9%, currentcolor)",
        "color-mix(in srgb, #5a6a6f calc(30%), #ffffff)",
        "color-mix(in srgb, rgb(from #5a6a6f r g b), #ffffff)",
        "color-mix(in nowhere, #5a6a6f, #ffffff)",
        "color-mix(in s\\72 gb, #5a6a6f, #ffffff)",
        "\"color-mix(in srgb, #5a6a6f, #ffffff)\"",
        "url(color-mix(in srgb, #5a6a6f, #ffffff))",
    ];
    for text in refused {
        let value = Value::str(text);
        let (mut base, mut ours) = (StyleProps::default(), StyleProps::default());
        let base_err =
            set_style(&mut base, StyleId::BackgroundColor as u16, &value, 0).expect_err(text);
        let ours_err = set_plan_style(&mut ours, StyleId::BackgroundColor as u16, &value, &plan)
            .expect_err(text);
        assert_eq!(ours_err, base_err, "{text}");
        assert_eq!(ours, base, "{text}");
    }
    // Bound, each is the journal's line as before; a platform colour's line
    // says why.
    let platform = [
        "color-mix(in srgb, #5a6a6f 9%, AccentColor)",
        "color-mix(in srgb, currentcolor, AccentColor)",
        "color-mix(in srgb, #5a6a6f, -exact-platform-color(ios systemBlue, #00f))",
        "color-mix(in srgb, surface 9%, -exact-platform-color(ios systemBlue, #00f))",
    ];
    // The last from data: the build refuses it written in a template.
    let blue = "-exact-platform-color(ios systemBlue, #00f)";
    let mut source = format!("component App\n  state tint = \"#5a6a6f\"\n  state white = \"#ffffff\"\n  state current = \"currentcolor\"\n  state blue = \"{blue}\"\n  view\n    column\n");
    for (i, text) in refused.iter().chain(&platform).enumerate() {
        let bound = (text.replace('\\', "\\\\"))
            .replace("#5a6a6f", "${tint}")
            .replace("#ffffff", "${white}")
            .replace("currentcolor", "${current}")
            .replace(blue, "${blue}");
        source += &format!("      box testId=\"r{i}\" background-color=`{bound}`\n");
    }
    let r = crate::Runner::boot(
        contract::compile(&source).unwrap(),
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let lines: Vec<&str> = r.journal().filter(|l| l.contains("invalid")).collect();
    let want: Vec<String> = refused
        .iter()
        .chain(&platform)
        .enumerate()
        .map(|(i, text)| {
            let id = k
                .node_by_key(k.find_by_test_id(&format!("r{i}"))[0])
                .unwrap()
                .id;
            let mut shown = String::new();
            crate::json::untyped_json(&Value::str(text), &mut shown);
            let why = match platform.contains(text) {
                true => format!("{PLATFORM_OPERAND}: "),
                false => String::new(),
            };
            format!("t=0 {why}view {id}: invalid background-color value {shown}; unset")
        })
        .collect();
    assert_eq!(lines, want);
}

/// Every value without a mix reads as `set_style` reads it.
#[test]
fn a_value_without_a_mix_reads_as_before() {
    exact_kernel::style::link_all();
    let plan = exact_plan::Plan::default();
    for (row, text) in [
        (StyleId::BackgroundColor, "#5a6a6f"),
        (StyleId::BackgroundColor, "rgb(90 106 111 / 50%)"),
        (StyleId::BackgroundColor, "light-dark(#5a6a6f, #222222)"),
        (StyleId::BackgroundColor, "oklch(0.6 0.1 210)"),
        (StyleId::BackgroundColor, "hsl(none 50% 50%)"),
        (StyleId::BackgroundColor, "not-a-colour"),
        (
            StyleId::BackgroundImage,
            "linear-gradient(90deg, light-dark(#5a6a6f, #222222), #ffffff)",
        ),
        (
            StyleId::BackgroundImage,
            "linear-gradient(rgb(none 0 0), white)",
        ),
        (StyleId::Fill, "url('#color-mix(x') #ff0000"),
        (StyleId::FontFamily, "\"color-mix(in srgb, red, blue)\""),
        (StyleId::BoxShadow, "0 2px 4px rgba(0, 0, 0, 0.2)"),
    ] {
        let value = Value::str(text);
        let (mut base, mut ours) = (StyleProps::default(), StyleProps::default());
        let base_res = set_style(&mut base, row as u16, &value, 0);
        let ours_res = set_plan_style(&mut ours, row as u16, &value, &plan);
        assert_eq!(ours_res, base_res, "{text}");
        assert_eq!(ours, base, "{text}");
    }
}

/// A design with a pair token whose dark side the `dark-style` axis picks,
/// and a token that stands for a role.
const DESIGN: &str = "forma t\n\naxes\n  dark-style = black | dim  under scheme=dark\n\ntheme\n  surface = light-dark(#ffffff, #1c1c1e)\n    when dark-style=dim: light-dark(#ffffff, #2c2c2e)\n  ink = CanvasText\n";

/// The same mix written in the source, which the build folds, and bound at
/// run time (spelt apart, so it names no token the build folded); and a mix
/// of a token that stands for a role.
const APP: &str = "component App
  state tint = \"#5A6A6F\"
  view
    column
      box testId=\"source\" background-color=\"color-mix(in srgb, #5a6a6f 9%, surface)\"
      box testId=\"bound\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`
      box testId=\"platform\" background-color=`color-mix(in srgb, ${tint} 9%, ink)`
";

fn designed(name: &str, design: &str, app: &str) -> crate::Runner<()> {
    let dir = crate::TempDir(
        std::env::temp_dir().join(format!("exact2-color-mix-{name}-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), design).unwrap();
    std::fs::write(dir.join("app.contract"), app).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    crate::Runner::boot(
        plan,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn view(r: &crate::Runner<()>, test: &str) -> ViewId {
    let k = r.kernel();
    k.node_by_key(k.find_by_test_id(test)[0]).unwrap().id
}

fn background(r: &crate::Runner<()>, test: &str) -> Option<ColorValue> {
    r.kernel()
        .node(view(r, test))
        .unwrap()
        .style
        .background_color
}

/// `color-mix(in srgb, #5a6a6f 9%, light-dark(light, dark))` of literals.
fn folded(light: &str, dark: &str) -> ColorValue {
    let text = format!("color-mix(in srgb, #5a6a6f 9%, light-dark({light}, {dark}))");
    ColorValue::parse_light_dark(&made(&text)).unwrap()
}

// #3188's second ask (the maintainers' ruling of 2026-12-05): a token is an
// operand, read for the node's scheme and mode, each side of its pair mixed
// apart, and made again when the mode or the token changes; the same mix
// the build folds in each mode is the same colour.
#[test]
fn a_token_in_a_mix_built_at_run_time_follows_its_mode_and_edits() {
    exact_kernel::style::link_all();
    let mut r = designed("token", DESIGN, APP);
    let plan = r.plan();
    let synthetic = (plan.theme.iter())
        .find(|t| plan.str(t.name) == "color-mix(in srgb, #5a6a6f 9%, surface)")
        .expect("the build folds the source's mix");
    let slices = &plan.theme_slices[synthetic.slices.start as usize..][..2];
    let build: Vec<ColorValue> = (slices.iter())
        .map(|s| ColorValue::parse_light_dark(plan.str(s.value)).unwrap())
        .collect();

    let bound = background(&r, "bound").expect("the bound mix is painted");
    assert_eq!(bound, folded("#ffffff", "#1c1c1e"));
    assert!(bound.is_scheme_aware());
    assert_eq!(bound, build[0]);
    assert_eq!(background(&r, "source"), Some(bound));

    r.set_mode("dark-style", "dim").unwrap();
    let dim = background(&r, "bound").unwrap();
    assert_eq!(dim, folded("#ffffff", "#2c2c2e"));
    assert_eq!(dim, build[1]);
    assert_eq!(background(&r, "source"), Some(dim));
    r.set_mode("dark-style", "black").unwrap();
    assert_eq!(background(&r, "bound"), Some(bound));
    assert_eq!(background(&r, "source"), Some(bound));

    r.set_token("surface", "light-dark(#eeeeee, #000000)", &[])
        .unwrap();
    assert_eq!(background(&r, "bound"), Some(folded("#eeeeee", "#000000")));

    // A token that stands for a role is refused, by name.
    let id = view(&r, "platform");
    let style = r.kernel().node(id).unwrap().style;
    assert!(!style.mask.has(StyleId::BackgroundColor));
    let line = format!("{PLATFORM_OPERAND}: view {id}: invalid background-color value");
    assert!(r.journal().any(|l| l.contains(&line)), "{line}");
}

/// A literal row naming a synthetic `color-mix()` over a mode-varying token
/// follows `setMode` across plain rows, `style` classes, `@media`, `:hover`,
/// gradients, shadows, borders, inherited boundaries, pins, and regions.
#[test]
fn a_literal_synthetic_color_mix_follows_set_mode_everywhere() {
    exact_kernel::style::link_all();
    let app = r##"style Card
  background-color = "color-mix(in srgb, #5a6a6f 9%, surface)"
  :hover
    background-color = "color-mix(in srgb, #5a6a6f 20%, surface)"

component App
  state tint = "#5A6A6F"
  state show = true
  state items = ["a"]
  state pin = false
  action toDim
    setMode("dark-style", "dim")
  action toBlack
    setMode("dark-style", "black")
  action pinDim
    pin = true
  view
    column
      box testId="plain" background-color="surface"
      box testId="source" background-color="color-mix(in srgb, #5a6a6f 9%, surface)"
      box testId="bound" background-color=`color-mix(in srgb, ${tint} 9%, surface)`
      box testId="card" class=Card
      box testId="card-over" class=Card background-color=(show ? "color-mix(in srgb, #5a6a6f 9%, surface)" : "surface")
      box testId="media" background-color="surface"
        @media (min-width: 0px)
          background-color = "color-mix(in srgb, #5a6a6f 9%, surface)"
      box testId="grad" background-image="linear-gradient(color-mix(in srgb, #5a6a6f 9%, surface), #000)"
      box testId="shadow" box-shadow="0 2px 4px color-mix(in srgb, #5a6a6f 9%, surface)"
      box testId="border" border-color="color-mix(in srgb, #5a6a6f 9%, surface)"
      column color="color-mix(in srgb, #5a6a6f 9%, surface)" testId="inh-parent"
        column color-scheme="dark" testId="inh-child"
          text "hi"
        column -exact-mode=(pin ? "dark-style=dim" : "dark-style=black") testId="inh-pin"
          box testId="under-pin" background-color="color-mix(in srgb, #5a6a6f 9%, surface)"
      if show
        box testId="in-if" background-color="color-mix(in srgb, #5a6a6f 9%, surface)"
      for x in items key=x
        box testId="in-for" background-color="color-mix(in srgb, #5a6a6f 9%, surface)"
"##;
    let dir = crate::TempDir(
        std::env::temp_dir().join(format!("exact2-cm-probe-{}", std::process::id())),
    );
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(dir.join("app.contract"), app).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let decoded = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let mut r = crate::Runner::boot(
        decoded,
        (),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let black = folded("#ffffff", "#1c1c1e");
    let dim = folded("#ffffff", "#2c2c2e");
    let hover_black = ColorValue::parse_light_dark(&made(
        "color-mix(in srgb, #5a6a6f 20%, light-dark(#ffffff, #1c1c1e))",
    ))
    .unwrap();
    let hover_dim = ColorValue::parse_light_dark(&made(
        "color-mix(in srgb, #5a6a6f 20%, light-dark(#ffffff, #2c2c2e))",
    ))
    .unwrap();
    for id in [
        "source",
        "bound",
        "card",
        "card-over",
        "media",
        "in-if",
        "in-for",
    ] {
        assert_eq!(background(&r, id), Some(black), "boot {id}");
    }
    assert_eq!(own_colour(&r, "inh-parent"), Some(black));
    assert_eq!(own_colour(&r, "inh-child"), Some(black));
    assert_eq!(background(&r, "under-pin"), Some(black));
    // Switch via action `setMode`
    r.act("toDim", vec![]).unwrap();
    for id in [
        "source",
        "bound",
        "card",
        "card-over",
        "media",
        "in-if",
        "in-for",
    ] {
        assert_eq!(background(&r, id), Some(dim), "after action toDim {id}");
    }
    assert_eq!(own_colour(&r, "inh-parent"), Some(dim), "inh-parent dim");
    assert_eq!(own_colour(&r, "inh-child"), Some(dim), "inh-child dim");
    assert_eq!(
        r.kernel()
            .node(view(&r, "grad"))
            .unwrap()
            .style
            .background_image
            .layers()[0]
            .stops[0]
            .color,
        dim,
        "grad dim"
    );
    assert_eq!(
        r.kernel()
            .node(view(&r, "shadow"))
            .unwrap()
            .style
            .box_shadow
            .0
            .as_slice()[0]
            .color,
        Some(dim),
        "shadow dim"
    );
    assert_eq!(
        r.kernel()
            .node(view(&r, "border"))
            .unwrap()
            .style
            .border_color_top,
        Some(dim),
        "border dim"
    );
    assert_eq!(
        r.kernel().node(view(&r, "card")).unwrap().looks()[0]
            .1
            .background_color,
        Some(hover_dim),
        "hover dim"
    );
    // Switch back via action
    r.act("toBlack", vec![]).unwrap();
    for id in [
        "source",
        "bound",
        "card",
        "card-over",
        "media",
        "in-if",
        "in-for",
    ] {
        assert_eq!(background(&r, id), Some(black), "after action toBlack {id}");
    }
    assert_eq!(
        r.kernel().node(view(&r, "card")).unwrap().looks()[0]
            .1
            .background_color,
        Some(hover_black),
        "hover black"
    );
    // Dynamic pin
    r.act("pinDim", vec![]).unwrap();
    assert_eq!(background(&r, "under-pin"), Some(dim), "under-pin dim");
    assert_eq!(own_colour(&r, "inh-pin"), Some(dim), "inh-pin dim");
}

/// A mix over a token that is a platform colour in one mode is refused
/// there, and made when the mode or an edit makes the token a colour.
#[test]
fn a_mix_refused_in_one_mode_is_made_in_another_and_after_an_edit() {
    exact_kernel::style::link_all();
    let design = "forma t\n\naxes\n  palette = paper | night\n\ntheme\n  surface = CanvasText\n    when palette=night: #ffffff\n";
    let app = "component App
  state tint = \"#5a6a6f\"
  view
    column
      box testId=\"card\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`
";
    let mut r = designed("refused", design, app);
    let painted = |r: &crate::Runner<()>| {
        let style = r.kernel().node(view(r, "card")).unwrap().style;
        (style.mask.has(StyleId::BackgroundColor)).then_some(style.background_color)
    };
    let white = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #ffffff)"));
    assert_eq!(painted(&r), None);
    r.set_mode("palette", "night").unwrap();
    assert_eq!(painted(&r), Some(white));
    r.set_mode("palette", "paper").unwrap();
    assert_eq!(painted(&r), None);
    r.set_mode("palette", "night").unwrap();
    assert_eq!(painted(&r), Some(white));
    r.set_mode("palette", "paper").unwrap();
    r.set_token("surface", "#000000", &[]).unwrap();
    let black = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #000000)"));
    assert_eq!(painted(&r), Some(black));
    let refusals = r.journal().filter(|l| l.contains(PLATFORM_OPERAND)).count();
    assert_eq!(refusals, 3, "at boot and at each return to paper");
}

/// An edit that makes a row refuse its token clears the row and says why,
/// as `setMode` does, whether or not a sibling already refused the token;
/// an edit back to a colour makes the mix again.
#[test]
fn an_edit_a_mix_refuses_clears_it_and_says_why() {
    exact_kernel::style::link_all();
    let design = "forma t\n\ntheme\n  surface = #ffffff\n";
    let card =
        "      box testId=\"card\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`\n";
    let sibling =
        "      box background-color=`color-mix(in srgb, ${tint}, surface, AccentColor)`\n";
    for siblings in [0, 1] {
        let app = format!(
            "component App\n  state tint = \"#5a6a6f\"\n  view\n    column\n{card}{}",
            sibling.repeat(siblings)
        );
        let mut r = designed(&format!("edit-refused-{siblings}"), design, &app);
        let painted = |r: &crate::Runner<()>| {
            let style = r.kernel().node(view(r, "card")).unwrap().style;
            (style.mask.has(StyleId::BackgroundColor)).then_some(style.background_color)
        };
        let white = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #ffffff)"));
        assert_eq!(painted(&r), Some(white), "{siblings}");
        r.set_token("surface", "CanvasText", &[]).unwrap();
        assert_eq!(painted(&r), None, "{siblings}: the mix is cleared");
        let line = format!(
            "{PLATFORM_OPERAND}: view {}: invalid background-color value",
            view(&r, "card")
        );
        let said = r.journal().filter(|l| l.contains(&line)).count();
        assert_eq!(said, 1, "{siblings}: {line}");
        r.set_token("surface", "#000000", &[]).unwrap();
        let black = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #000000)"));
        assert_eq!(painted(&r), Some(black), "{siblings}");
    }
}

/// A colour is read as the build read it by both: a token whose bytes are
/// not its value (an `hsl()` hue on a grey, an alpha between two bytes), a
/// percentage of a byte, mixes that round to a tie (in either order), and a
/// relative colour past what its syntax clamps to, written in the design
/// and bound at run time (spelt apart, so it names no token the build
/// folded).
#[test]
fn a_bound_mix_reads_each_colour_as_the_build_does() {
    exact_kernel::style::link_all();
    let design = "forma t

theme
  pale = hsl(120 0% 100%)
  veil = rgb(0 136 255 / 0.12)
  hued = color-mix(in hsl, pale, red)
  veiled = color-mix(in srgb, veil, red)
  fraction = color-mix(in srgb, rgb(0.5% 0 0), black)
  tie = color-mix(in srgb, #030000 0.2%, #fd0000)
  half = color-mix(in srgb, black 64.4%, #7d0000)
  flip = color-mix(in srgb, #7d0000 35.6%, black)
  bright = oklab(from white 1.4 0 0)
  dimmed = color-mix(in oklab, bright, black)
";
    let app = "component App
  state pale = \"pale\"
  state veil = \"veil\"
  state fraction = \"rgb(0.5% 0 0)\"
  state dark = \"#030000\"
  state black = \"black\"
  state bright = \"bright\"
  view
    column
      box testId=\"hued\" background-color=\"hued\"
      box testId=\"hued-bound\" background-color=`color-mix(in hsl, ${pale}, RED)`
      box testId=\"veiled\" background-color=\"veiled\"
      box testId=\"veiled-bound\" background-color=`color-mix(in srgb, ${veil}, RED)`
      box testId=\"fraction\" background-color=\"fraction\"
      box testId=\"fraction-bound\" background-color=`color-mix(in srgb, ${fraction}, BLACK)`
      box testId=\"tie\" background-color=\"tie\"
      box testId=\"tie-bound\" background-color=`color-mix(in srgb, ${dark} 0.2%, #FD0000)`
      box testId=\"half\" background-color=\"half\"
      box testId=\"half-bound\" background-color=`color-mix(in srgb, ${black} 64.4%, #7D0000)`
      box testId=\"flip\" background-color=\"flip\"
      box testId=\"flip-bound\" background-color=`color-mix(in srgb, #7D0000 35.6%, ${black})`
      box testId=\"dimmed\" background-color=\"dimmed\"
      box testId=\"dimmed-bound\" background-color=`color-mix(in oklab, ${bright}, BLACK)`
";
    let r = designed("legacy", design, app);
    for test in [
        "hued", "veiled", "fraction", "tie", "half", "flip", "dimmed",
    ] {
        let built = background(&r, test).expect(test);
        assert!(matches!(built, ColorValue::Wide(_)), "{test}: {built:?}");
        assert_eq!(
            background(&r, &format!("{test}-bound")),
            Some(built),
            "{test}"
        );
    }
}

/// A role's override has one value (LLP 1121 D5): a mode that gives the
/// hosts its colour written another way is that value, so a mix over it
/// written in the source is the one bound at run time in every mode.
#[test]
fn a_mix_over_a_role_is_the_one_written_in_the_source_in_every_mode() {
    exact_kernel::style::link_all();
    let design = "forma t

axes
  palette = paper | night

theme
  CanvasText = hsl(120 0% 100%)
    when palette=night: #ffffff
  Canvas = #ff0000
    when palette=night: hsl(0 100% 50%)
  hued = color-mix(in hsl, red, CanvasText)
  even = color-mix(in srgb, Canvas, blue)
";
    let app = "component App
  state red = \"red\"
  state blue = \"blue\"
  view
    column
      box testId=\"hued\" background-color=\"hued\"
      box testId=\"hued-bound\" background-color=`color-mix(in hsl, ${red}, CanvasText)`
      box testId=\"even\" background-color=\"even\"
      box testId=\"even-bound\" background-color=`color-mix(in srgb, Canvas, ${blue})`
";
    let mut r = designed("role", design, app);
    let yellow = ColorValue::parse_light_dark(&made("color-mix(in hsl, red, hsl(120 0% 100%))"));
    for palette in ["paper", "night"] {
        r.set_mode("palette", palette).unwrap();
        assert_eq!(background(&r, "hued"), yellow, "{palette}");
        for test in ["hued", "even"] {
            let built = background(&r, test).expect(test);
            assert_eq!(
                background(&r, &format!("{test}-bound")),
                Some(built),
                "{palette}: {test}"
            );
        }
    }
}

/// A gradient with a mix among its stops reads the rest as the gradient
/// over the mix the design folds does, and as one with no mix: a legacy
/// stop at its 8-bit value, so `rgb(0 255 0 / 0.001)` ends the light ramp
/// transparent in each.
#[test]
fn a_bound_gradient_with_a_mix_is_the_one_written_in_the_source() {
    exact_kernel::style::link_all();
    let design = "forma t\n\ntheme\n  mixed = color-mix(in srgb, red, blue)\n";
    let veiled = "light-dark(rgb(0 255 0 / 0.001), black)";
    let app = format!(
        "component App
  state red = \"red\"
  view
    column
      box testId=\"source\" background-image=\"linear-gradient(in srgb, mixed, {veiled})\"
      box testId=\"bound\" background-image=`linear-gradient(in srgb, color-mix(in srgb, ${{red}}, blue), {veiled})`
      box testId=\"unmixed\" background-image=\"linear-gradient(in srgb, red, {veiled})\"
"
    );
    let r = designed("gradient", design, &app);
    let image = |test| {
        let node = r.kernel().node(view(&r, test)).unwrap();
        node.style.background_image.clone()
    };
    let source = image("source");
    assert_eq!(image("bound"), source);
    for test in ["source", "unmixed"] {
        let stops = image(test).layers()[0].resolved(false);
        assert_eq!(stops.last().map(|(_, c)| c.a()), Some(0), "{test}");
    }
}

/// The node `test` names' own text colour, when it sets one.
fn own_colour(r: &crate::Runner<()>, test: &str) -> Option<ColorValue> {
    let style = &r.kernel().node(view(r, test)).unwrap().style;
    (style.mask.has(StyleId::TextColor)).then_some(style.text_color)
}

/// A bound mix whose text is a folded mix's (a synthetic token, LLP 1121
/// D3) reads that token, as the literal does: an edit moves both when it
/// carries the token's new fold, as the design server's batch does.
#[test]
fn a_bound_mix_spelt_as_a_folded_one_follows_the_edit_that_refolds_it() {
    exact_kernel::style::link_all();
    let app = "component App
  state tint = \"#5a6a6f\"
  view
    column
      box testId=\"source\" background-color=\"color-mix(in srgb, #5a6a6f 9%, surface)\"
      box testId=\"bound\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`
";
    let mut r = designed("spelt", DESIGN, app);
    assert_eq!(background(&r, "bound"), background(&r, "source"));
    let mixed = made("color-mix(in srgb, #5a6a6f 9%, #000000)");
    let synthetic = "color-mix(in srgb, #5a6a6f 9%, surface)";
    let edits: [(&str, &str, &[&str]); 2] = [("surface", "#000000", &[]), (synthetic, &mixed, &[])];
    let (_, set) = r.set_tokens(&edits).unwrap();
    assert_eq!(set, 2);
    let black = ColorValue::parse_light_dark(&mixed);
    assert_eq!(background(&r, "source"), black);
    assert_eq!(background(&r, "bound"), black);
}

/// A mode boundary's implied row its tuple refused, and a binding refused
/// at or above a boundary, are made when an edit makes the token a colour:
/// the boundary takes its own binding over the implied row, and one below
/// a binding that now takes inherits that binding's text.
#[test]
fn an_edit_makes_what_a_boundary_refused() {
    exact_kernel::style::link_all();
    let design = "forma t\n\naxes\n  palette = paper | night\n\ntheme\n  surface = #ffffff\n    when palette=night: CanvasText\n";
    let app = "component App
  state tint = \"#5a6a6f\"
  view
    column color=`color-mix(in srgb, ${tint} 9%, surface)` testId=\"outer\"
      column -exact-mode=\"palette=night\" testId=\"implied\"
        text \"a\"
      column -exact-mode=\"palette=night\" color=`color-mix(in srgb, ${tint} 9%, surface)` testId=\"bound\"
        text \"b\"
";
    let mut r = designed("implied", design, app);
    assert_eq!(own_colour(&r, "implied"), None);
    assert_eq!(own_colour(&r, "bound"), None);
    r.set_token("surface", "#ffffff", &["#ffffff", "#000000"])
        .unwrap();
    let black = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #000000)"));
    assert_eq!(own_colour(&r, "implied"), black);
    assert_eq!(own_colour(&r, "bound"), black);

    let design = "forma t\n\naxes\n  palette = paper | night\n\ntheme\n  surface = #ffffff\n    when palette=night: #222222\n  ink = CanvasText\n";
    let app = "component App
  state tint = \"#5a6a6f\"
  view
    column color=\"surface\"
      column -exact-mode=\"palette=night\" color=`color-mix(in srgb, ${tint} 9%, ink)` testId=\"pinned\"
        text \"a\"
      column color=`color-mix(in srgb, ${tint} 9%, ink)` testId=\"card\"
        column -exact-mode=\"palette=night\" testId=\"inner\"
          text \"b\"
";
    let mut r = designed("binding", design, app);
    let night = exact_kernel::Color::parse("#222222").map(ColorValue::Fixed);
    assert_eq!(own_colour(&r, "pinned"), night);
    assert_eq!(own_colour(&r, "card"), None);
    assert_eq!(own_colour(&r, "inner"), night);
    r.set_token("ink", "#333333", &[]).unwrap();
    let ink = ColorValue::parse_light_dark(&made("color-mix(in srgb, #5a6a6f 9%, #333333)"));
    for test in ["pinned", "card", "inner"] {
        assert_eq!(own_colour(&r, test), ink, "{test}");
    }
    r.set_token("surface", "#ffffff", &["#ffffff", "#444444"])
        .unwrap();
    for test in ["pinned", "inner"] {
        assert_eq!(own_colour(&r, test), ink, "{test}");
    }
}

#[test]
fn a_token_beside_a_platform_colour_from_data_still_names_the_platform_operand() {
    exact_kernel::style::link_all();
    let blue = "-exact-platform-color(ios systemBlue, #00f)";
    let app = format!(
        "component App\n  state blue = \"{blue}\"\n  view\n    column\n      box testId=\"a\" background-color=`color-mix(in srgb, surface 9%, ${{blue}})`\n"
    );
    let r = designed("platform_order", DESIGN, &app);
    let lines: Vec<&str> = r.journal().filter(|l| l.contains("invalid")).collect();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(PLATFORM_OPERAND), "{}", lines[0]);
}
