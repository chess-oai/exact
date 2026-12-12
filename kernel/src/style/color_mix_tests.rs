use super::{resolve, Resolved};
use crate::style::theme;
use exact_color::{Interpolation, Parsed, Wide};

fn made(text: &str) -> String {
    match resolve(text) {
        Resolved::Made(css) => css,
        other => panic!("{text}: {other:?}"),
    }
}

fn wide(text: &str) -> Wide {
    match exact_color::parse(text) {
        Some(Parsed::Wide(w) | Parsed::Legacy(_, w)) => w,
        other => panic!("{text}: {other:?}"),
    }
}

/// `exact_color::color_mix` of literal colours, as the build folds a mix.
fn folded(how: &str, colours: &[(&str, Option<f64>)]) -> Wide {
    let words: Vec<&str> = how.split(' ').collect();
    let how = Interpolation::parse(&words).unwrap().0;
    let colours: Vec<(Wide, Option<f64>)> = colours.iter().map(|&(c, p)| (wide(c), p)).collect();
    exact_color::color_mix(how, &colours).unwrap()
}

// Chromium 159's computed values (HeadlessChrome/159.0.8154.6, Linux x86_64),
// which it prints to 6 places.
const CHROMIUM: [(&str, &str); 16] = [
    (
        "color-mix(in srgb, #5a6a6f 30%, #ffffff)",
        "color(srgb 0.805882 0.824706 0.830588)",
    ),
    (
        "color-mix(in srgb, #5a6a6f 30%, #000000)",
        "color(srgb 0.105882 0.124706 0.130588)",
    ),
    ("color-mix(in srgb, red, blue)", "color(srgb 0.5 0 0.5)"),
    (
        "color-mix(in srgb, 30% #5a6a6f, #ffffff 70%)",
        "color(srgb 0.805882 0.824706 0.830588)",
    ),
    (
        "color-mix(in srgb, #5a6a6f, #ffffff 70%)",
        "color(srgb 0.805882 0.824706 0.830588)",
    ),
    (
        "color-mix(in srgb, #5a6a6f+30%, #ffffff)",
        "color(srgb 0.805882 0.824706 0.830588)",
    ),
    (
        "color-mix(in srgb, #5a6a6f 3e1%, #ffffff)",
        "color(srgb 0.805882 0.824706 0.830588)",
    ),
    (
        "color-mix(in srgb, red+.5%, blue)",
        "color(srgb 0.005 0 0.995)",
    ),
    (
        "color-mix(in srgb, rgb(255 0 0)50%, blue)",
        "color(srgb 0.5 0 0.5)",
    ),
    ("color-mix(in srgb, red 0%, blue)", "color(srgb 0 0 1)"),
    ("color-mix(in srgb, red 100%, blue)", "color(srgb 1 0 0)"),
    ("color-mix(in srgb, red, blue 0%)", "color(srgb 1 0 0)"),
    ("color-mix(in srgb, red, blue 100%)", "color(srgb 0 0 1)"),
    (
        "color-mix(in srgb, red 80%, blue 40%)",
        "color(srgb 0.666667 0 0.333333)",
    ),
    (
        "color-mix(in srgb, red 80%, blue 80%)",
        "color(srgb 0.5 0 0.5)",
    ),
    (
        "color-mix(in srgb, red 100%, blue 100%)",
        "color(srgb 0.5 0 0.5)",
    ),
];

#[test]
fn a_mix_is_the_colour_chromium_computes() {
    for (text, chromium) in CHROMIUM {
        let got = wide(&made(text));
        let want = wide(chromium);
        assert_eq!((got.space, got.alpha), (want.space, want.alpha), "{text}");
        for i in 0..3 {
            assert!((got.c[i] - want.c[i]).abs() < 5e-7, "{text}: {got:?}");
        }
    }
}

// The build's fold and a mix made at run time are one function, written the
// same way, so the same mix is the same text and the same colour.
#[test]
fn a_mix_is_written_as_the_build_writes_it() {
    assert_eq!(
        made("color-mix(in srgb, #5a6a6f 30%, #ffffff)"),
        folded("in srgb", &[("#5a6a6f", Some(30.0)), ("#ffffff", None)]).css()
    );
    for (text, how, colours) in [
        (
            "color-mix(in oklab, #5a6a6f 9%, white)",
            "in oklab",
            &[("#5a6a6f", Some(9.0)), ("white", None)][..],
        ),
        (
            "color-mix(red, blue)",
            "in oklab",
            &[("red", None), ("blue", None)],
        ),
        (
            "color-mix(in oklch longer hue, red, blue)",
            "in oklch longer hue",
            &[("red", None), ("blue", None)],
        ),
        (
            "color-mix(in hsl, hsl(120 50% 50%) 25%, rgb(10.5 20 30))",
            "in hsl",
            &[("hsl(120 50% 50%)", Some(25.0)), ("rgb(10.5 20 30)", None)],
        ),
        // A sum under 100% is an alpha multiplier; a translucent colour mixes
        // premultiplied.
        (
            "color-mix(in srgb, red 30%, blue 30%)",
            "in srgb",
            &[("red", Some(30.0)), ("blue", Some(30.0))],
        ),
        (
            "color-mix(in srgb, rgb(255 0 0 / 0.5), transparent 25%)",
            "in srgb",
            &[("rgb(255 0 0 / 0.5)", None), ("transparent", Some(25.0))],
        ),
        (
            "color-mix(in display-p3, color(display-p3 1 0 0), oklch(0.7 0.1 200), #000 10%)",
            "in display-p3",
            &[
                ("color(display-p3 1 0 0)", None),
                ("oklch(0.7 0.1 200)", None),
                ("#000", Some(10.0)),
            ],
        ),
    ] {
        assert_eq!(made(text), folded(how, colours).css(), "{text}");
    }
    // A mix of mixes, and a comment between words.
    let inner = folded("in srgb", &[("#5a6a6f", Some(50.0)), ("white", None)]);
    let outer = exact_color::color_mix(
        Interpolation::parse(&["in", "srgb"]).unwrap().0,
        &[(inner, Some(30.0)), (wide("black"), None)],
    )
    .unwrap();
    assert_eq!(
        made("color-mix(in srgb, color-mix(in srgb, #5a6a6f 50%, white) /* x */ 30%, black)"),
        outer.css()
    );
}

#[test]
fn each_mix_in_a_value_is_written_in_its_place() {
    let light = made("color-mix(in srgb, #5a6a6f 30%, #ffffff)");
    let dark = made("color-mix(in srgb, #5a6a6f 30%, #000000)");
    for (text, want) in [
        (
            "light-dark(color-mix(in srgb, #5a6a6f 30%, #ffffff), color-mix(in srgb, #5a6a6f 30%, #000000))",
            format!("light-dark({light}, {dark})"),
        ),
        (
            "linear-gradient(90deg, color-mix(in srgb, #5a6a6f 30%, #ffffff), #ffffff)",
            format!("linear-gradient(90deg, {light}, #ffffff)"),
        ),
        (
            "0 2px 4px color-mix(in srgb, #5a6a6f 30%, #ffffff)",
            format!("0 2px 4px {light}"),
        ),
        // A string, a `url()` and a `var()` are copied whole.
        (
            "url(\"#color-mix(x\") color-mix(in srgb, #5a6a6f 30%, #ffffff)",
            format!("url(\"#color-mix(x\") {light}"),
        ),
        (
            "var(--a, color-mix(in srgb, red, blue)) color-mix(in srgb, #5a6a6f 30%, #000000)",
            format!("var(--a, color-mix(in srgb, red, blue)) {dark}"),
        ),
    ] {
        assert_eq!(made(text), want, "{text}");
    }
    // A pair inside a `light-dark()` arm is that arm's side.
    let pair = "color-mix(in srgb, #5a6a6f 30%, light-dark(#ffffff, #000000))";
    assert_eq!(made(pair), format!("light-dark({light}, {dark})"));
    assert_eq!(
        made(&format!("light-dark({pair}, red)")),
        format!("light-dark({light}, red)")
    );
    assert_eq!(
        made(&format!(
            "light-dark(red, linear-gradient({pair}, rgb(1, 2, 3)))"
        )),
        format!("light-dark(red, linear-gradient({dark}, rgb(1, 2, 3)))")
    );
}

// A token of the bound theme is an operand: read as the plan carries it,
// each side of a pair mixed apart, and the read recorded so the runner sets
// the row again when the token or the tuple changes (LLP 1121 D7).
#[test]
fn a_token_is_mixed_in_each_scheme_and_its_read_recorded() {
    let table = theme::table([
        ("surface", "light-dark(#ffffffff, #1c1c1eff)", false),
        ("surface.card", "color(srgb 0.9 0.9 0.92)", false),
        ("Canvas", "#010203", true),
        ("ink", "CanvasText", false),
        (
            "brand",
            "-exact-platform-color(ios systemBlue, #0000ff)",
            false,
        ),
    ]);
    let _theme = theme::bind(&table);
    theme::take_named();
    let light = folded("in srgb", &[("#5a6a6f", Some(9.0)), ("#ffffffff", None)]);
    let dark = folded("in srgb", &[("#5a6a6f", Some(9.0)), ("#1c1c1eff", None)]);
    assert_eq!(
        made("color-mix(in srgb, #5a6a6f 9%, surface)"),
        format!("light-dark({}, {})", light.css(), dark.css())
    );
    assert_eq!(theme::take_named(), theme::name_bit("surface"));
    // A dotted name, and a role the theme overrides, are the theme's colours.
    let card = folded(
        "in srgb",
        &[("#5a6a6f", Some(9.0)), ("color(srgb 0.9 0.9 0.92)", None)],
    );
    assert_eq!(
        made("color-mix(in srgb, #5a6a6f 9%, surface.card)"),
        card.css()
    );
    assert_eq!(
        made("color-mix(in srgb, #5a6a6f, Canvas)"),
        folded("in srgb", &[("#5a6a6f", None), ("#010203", None)]).css()
    );
    // A `light-dark()` half names no token (LLP 1095 D1).
    assert_eq!(
        resolve("color-mix(in srgb, #5a6a6f, light-dark(surface, #000))"),
        Resolved::Unmade
    );
    // A token that stands for a platform colour is refused as one.
    for text in [
        "color-mix(in srgb, #5a6a6f 9%, ink)",
        "color-mix(in srgb, #5a6a6f 9%, brand)",
    ] {
        assert_eq!(resolve(text), Resolved::Platform, "{text}");
    }
    // Unbound, a token's name is no colour.
    drop(_theme);
    assert_eq!(
        resolve("color-mix(in srgb, #5a6a6f 9%, surface)"),
        Resolved::Unmade
    );
}

#[test]
fn a_platform_colour_is_refused_by_name() {
    for text in [
        "color-mix(in srgb, #5a6a6f 9%, AccentColor)",
        "color-mix(in srgb, #5a6a6f 9%, canvas)",
        "color-mix(in srgb, #5a6a6f 9%, -exact-secondary-label)",
        "color-mix(in srgb, #5a6a6f 9%, -apple-system-label)",
        "color-mix(in srgb, #5a6a6f, -exact-platform-color(ios systemBlue, #0000ff))",
        "color-mix(in srgb, #5a6a6f, light-dark(Canvas, #000))",
        // Named, it outranks another mix's other fault.
        "color-mix(in srgb, currentcolor, red) color-mix(in srgb, red, AccentColor)",
    ] {
        assert_eq!(resolve(text), Resolved::Platform, "{text}");
    }
}

#[test]
fn what_is_not_a_mix_here_is_left_unmade() {
    for text in [
        "#5a6a6f",
        "\"color-mix(in srgb, red, blue)\"",
        "url(color-mix(in srgb, red, blue))",
        "var(--a, color-mix(in srgb, red, blue))",
        "color-mix(in srgb, red, currentcolor)",
        "color-mix(in srgb, rgb(none 0 0), blue)",
        "color-mix(in srgb, red calc(30%), blue)",
        "color-mix(in srgb, red 101%, blue)",
        "color-mix(in srgb, red -1%, blue)",
        "color-mix(in srgb, red 10% 20%, blue)",
        "color-mix(in srgb, red blue)",
        "color-mix(in srgb, red, , blue)",
        "color-mix(in srgb, red, blue,)",
        "color-mix(in srgb)",
        "color-mix(in nowhere, red, blue)",
        "color-mix(in srgb longer hue, red, blue)",
        "color-mix(red, in srgb, blue)",
        "color-mix(in srgb, red, rgb(from red r g b))",
        "color-mix(in srgb, red, contrast-color(red))",
        "color-mix(in srgb, red, notacolour)",
        "color-mix(in srgb, red, light-dark(red))",
        "color-mix(in srgb, red, light-dark(red, blue, lime))",
        "color-mix(in srgb, red, light-dark(red 10%, blue))",
        "color-mix(in srgb, red, [blue])",
        // One mix is made, another is not: the value is left as it was.
        "color-mix(in srgb, red, blue) color-mix(in srgb, red, nothing)",
    ] {
        assert_eq!(resolve(text), Resolved::Unmade, "{text}");
    }
    // Nesting is bounded.
    let deep = (0..20).fold("red".to_string(), |inner, _| {
        format!("color-mix(in srgb, {inner}, blue)")
    });
    assert_eq!(resolve(&deep), Resolved::Unmade);
    let shallow = (0..8).fold("red".to_string(), |inner, _| {
        format!("color-mix(in srgb, {inner}, blue)")
    });
    assert!(matches!(resolve(&shallow), Resolved::Made(_)));
}
