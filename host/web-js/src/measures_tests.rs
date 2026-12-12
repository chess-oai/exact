//! @ref LLP 1121 D3, D7 (stage 6 B) — length and number tokens on the JS
//! target: a varying one a property declared per tuple, one that does not
//! vary inline as its literal, every one a property in a development build,
//! and a bound row's value mapped.

fn plan(tag: &str, design: &str, view: &str) -> exact_plan::Plan {
    let dir = std::env::temp_dir().join(format!(
        "exact-web-js-measures-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), design).unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    plan
}

const DESIGN: &str = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  space.row = 12px\n    when density=compact: 0.5rem\n  radius.card = 6px\n  size.title = -exact-title1\n  line.hair = -exact-hairline\n  opacity.faded: number = 0.5\n    when density=compact: 0.25\n  weight.strong = 600\n";

#[test]
fn a_varying_length_or_number_is_a_property_declared_by_each_tuples_rule() {
    let plan = plan(
        "rules",
        DESIGN,
        "component App\n  view\n    column padding=\"space.row\" opacity=\"opacity.faded\" border-radius=\"radius.card\" border-top-width=\"line.hair\"\n      text \"a\" font-size=\"size.title\" font-weight=\"weight.strong\"\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let css = &out.css;
    assert!(css.contains("padding-top:var(--x-space-row)"), "{css}");
    assert!(css.contains("opacity:var(--x-opacity-faded)"), "{css}");
    // One that does not vary is its literal's CSS: px, a text style's rem,
    // the sheet's hairline, a weight.
    assert!(css.contains("border-top-left-radius:6px"), "{css}");
    assert!(css.contains("font-size:1.6875rem"), "{css}");
    assert!(css.contains("font-weight:600"), "{css}");
    assert!(
        css.contains("border-top-width:var(--exact-hairline, 1px)"),
        "{css}"
    );
    let regular = css
        .find(":root,[data-x-modes=\"density=regular\"]{")
        .expect(css);
    let compact = css.find("[data-x-modes=\"density=compact\"]{").expect(css);
    assert!(
        css[regular..compact].contains("--x-space-row:12px;"),
        "{css}"
    );
    assert!(
        css[regular..compact].contains("--x-opacity-faded:0.5;"),
        "{css}"
    );
    // A `rem` stays one: the browser resolves it.
    assert!(css[compact..].contains("--x-space-row:0.5rem;"), "{css}");
    assert!(css[compact..].contains("--x-opacity-faded:0.25;"), "{css}");
    assert!(!css.contains("--x-radius-card"), "{css}");
    // No sentinel is left in the page.
    assert!(!css.contains("7000.") && !css.contains("0.0001"), "{css}");
}

/// A token that does not vary is byte for byte its literal in a release.
#[test]
fn a_release_writes_a_constant_token_as_its_literal() {
    let token = plan(
        "token",
        DESIGN,
        "component App\n  view\n    column border-radius=\"radius.card\"\n      text \"a\" font-size=\"size.title\"\n",
    );
    let literal = plan(
        "literal",
        DESIGN,
        "component App\n  view\n    column border-radius=\"6px\"\n      text \"a\" font-size=\"-exact-title1\"\n",
    );
    let (a, b) = (
        crate::emit::emit(&token, false, false).unwrap(),
        crate::emit::emit(&literal, false, false).unwrap(),
    );
    assert_eq!(a.css, b.css);
    assert_eq!(a.js, b.js);
}

/// A development build makes every length and number token a property, so
/// a live edit sets it in place, and its design names each one's CSS per
/// tuple; a number a font weight names stays inline (no sentinel fraction
/// is a weight).
#[test]
fn a_development_build_makes_every_length_and_number_a_property() {
    let plan = plan(
        "dev",
        DESIGN,
        "component App\n  view\n    column border-radius=\"radius.card\" padding=\"space.row\"\n      text \"a\" font-weight=\"weight.strong\" font-size=\"size.title\"\n",
    );
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(
        dev.css
            .contains("border-top-left-radius:var(--x-radius-card)"),
        "{}",
        dev.css
    );
    assert!(
        dev.css.contains("font-size:var(--x-size-title)"),
        "{}",
        dev.css
    );
    assert!(dev.css.contains("font-weight:600"), "{}", dev.css);
    let design = {
        let _every = crate::modes::every(true);
        crate::modes::design(&plan)
    };
    let token = |name: &str| {
        design["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(
        token("radius.card")["css"],
        serde_json::json!(["6px", "6px"])
    );
    assert_eq!(
        token("space.row")["css"],
        serde_json::json!(["12px", "0.5rem"])
    );
    assert_eq!(
        token("size.title")["css"],
        serde_json::json!(["1.6875rem", "1.6875rem"])
    );
    assert!(token("weight.strong").get("prop").is_none());
}

#[test]
fn a_bound_row_maps_a_tokens_name_to_its_css() {
    let plan = plan(
        "bound",
        DESIGN,
        "component App\n  state on = false\n  view\n    column padding=(on ? \"space.row\" : \"radius.card\") opacity=(on ? \"opacity.faded\" : 1)\n      text \"a\"\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        out.js.contains("\"space.row\":\"var(--x-space-row)\"")
            && out.js.contains("\"radius.card\":\"6px\""),
        "{}",
        out.js
    );
    assert!(
        out.js
            .contains("\"opacity.faded\":\"var(--x-opacity-faded)\""),
        "{}",
        out.js
    );
    assert!(
        out.js
            .split(",\"padding-top\",\"px\",")
            .nth(1)
            .is_some_and(|b| b.split(';').next().unwrap().contains("$tl(")),
        "{}",
        out.js
    );
}

fn bound_length_maps(tag: &str, rows: &str) {
    let plan = plan(
        tag,
        DESIGN,
        &format!("component App\n  state w = \"space.row\"\n  view\n    text \"a\" {rows}\n"),
    );
    for development in [false, true] {
        let out = crate::emit::emit(&plan, false, development).unwrap();
        let map = |property: &str, id| {
            let binding = out
                .js
                .split(&format!(",\"{property}\",\"px\",()=>"))
                .nth(1)
                .unwrap_or_else(|| panic!("{}", out.js));
            let name = crate::measures::map_name(id, false, false, false);
            assert!(
                binding.split(';').next().unwrap().contains(&name),
                "{binding}"
            );
            let value = out
                .js
                .split(&format!("const {name}="))
                .nth(1)
                .and_then(|m| m.split(';').next())
                .unwrap_or_else(|| panic!("{}", out.js));
            (name, value)
        };
        let (width_name, width) = map("width", exact_kernel::StyleId::Width);
        let (spacing_name, spacing) = map("letter-spacing", exact_kernel::StyleId::LetterSpacing);
        assert!(
            width.contains("\"space.row\":\"var(--x-space-row)\""),
            "width: {width}"
        );
        assert!(
            !spacing.contains("\"space.row\":"),
            "letter-spacing: {spacing}"
        );
        assert_ne!(width_name, spacing_name);
        for value in [width, spacing] {
            let constant = if development {
                "\"radius.card\":\"var(--x-radius-card)\""
            } else {
                "\"radius.card\":\"6px\""
            };
            assert!(value.contains(constant), "{value}");
        }
    }
}

#[test]
fn width_before_letter_spacing_keeps_their_bound_length_maps_distinct() {
    bound_length_maps("width-first", "width=w letter-spacing=w");
}

#[test]
fn letter_spacing_before_width_keeps_their_bound_length_maps_distinct() {
    bound_length_maps("spacing-first", "letter-spacing=w width=w");
}

/// Review round 1: two varying numbers each get a sentinel no other is a
/// part of; an SVG stroke's length, which css.rs writes unitless, is its
/// property too; a font weight's number says it is inline, so a change
/// builds.
#[test]
fn sentinels_stay_apart_and_unitless_lengths_and_weights_are_handled() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  opacity.a: number = 0.5\n    when density=compact: 0.25\n  opacity.b: number = 0.75\n    when density=compact: 0.6\n  stroke.width = 2px\n  weight.strong = 600\n";
    let plan = plan(
        "apart",
        design,
        "component App\n  view\n    column opacity=\"opacity.a\"\n      column opacity=\"opacity.b\"\n        svg viewBox=\"0 0 24 24\" width=24 height=24\n          path d=\"M0 0L24 24\" stroke=\"#000\" stroke-width=\"stroke.width\"\n      text \"a\" font-weight=\"weight.strong\"\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let css = &out.css;
    assert!(
        css.contains("opacity:var(--x-opacity-a)") && css.contains("opacity:var(--x-opacity-b)"),
        "{css}"
    );
    assert!(!css.contains("70000") && !css.contains("0.0007"), "{css}");
    // A development build: the stroke's length is a property.
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(
        dev.css.contains("stroke-width:var(--x-stroke-width)"),
        "{}",
        dev.css
    );
    assert!(!dev.css.contains("70000"), "{}", dev.css);
    let design = {
        let _every = crate::modes::every(true);
        crate::modes::design(&plan)
    };
    let weight = design["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "weight.strong")
        .unwrap();
    assert_eq!(weight["inline"], true);
}

/// Review round 2: a bound row's map holds only the kinds the row takes;
/// an SVG attribute reads no property, so its token is inline in a
/// development build and refused when it varies.
#[test]
fn a_rows_map_takes_its_kinds_and_an_svg_attribute_writes_inline() {
    let kinds = plan(
        "kinds",
        DESIGN,
        "component App\n  state w = \"weight.strong\"\n  view\n    column width=w opacity=(w == \"x\" ? \"opacity.faded\" : 1)\n      text \"a\"\n",
    );
    let out = crate::emit::emit(&kinds, false, false).unwrap();
    let width = out.js.split(",\"width\",").nth(1).unwrap_or_default();
    let map = |name: &str| {
        out.js
            .split(&format!("const {name}="))
            .nth(1)
            .and_then(|m| m.split(';').next())
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        width.starts_with("\"px\",") && width.split(';').next().unwrap().contains("$tl("),
        "{}",
        out.js
    );
    assert!(
        !map("$tl").contains("weight.strong") && map("$tl").contains("space.row"),
        "{}",
        out.js
    );
    assert!(
        map("$tn").contains("weight.strong") && !map("$tn").contains("space.row"),
        "{}",
        out.js
    );
    let tile = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  tile = 8px\n  tile.varying = 8px\n    when density=compact: 6px\n";
    let view = |token: &str| {
        format!("component App\n  view\n    svg viewBox=\"0 0 24 24\" width=24 height=24\n      pattern id=\"p\" width=\"{token}\" height=\"{token}\"\n        path d=\"M0 0L4 4\"\n")
    };
    let constant = plan("tile", tile, &view("tile"));
    let dev = crate::emit::emit(&constant, false, true).unwrap();
    assert!(
        !dev.css.contains("var(--x-tile)") && !dev.js.contains("var(--x-tile)"),
        "{}",
        dev.js
    );
    let varying = plan("tile-varying", tile, &view("tile.varying"));
    let refused = crate::emit::emit(&varying, false, false)
        .err()
        .unwrap_or_default();
    assert!(
        refused.contains("tile.varying") && refused.contains("SVG"),
        "{refused}"
    );
}

/// Review round 3: a varying token's name computed into an SVG attribute
/// stands (no tuple's rule reaches an attribute); a bound opacity's layer
/// test reads a constant token's value, and a varying one may be below 1.
#[test]
fn an_attribute_map_holds_constants_and_opacity_reads_a_tokens_value() {
    let tile = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  tile = 8px\n  tile.varying = 8px\n    when density=compact: 6px\n  dim: number = 1\n  faded: number = 0.5\n    when density=compact: 0.25\n";
    let plan = plan(
        "attribute",
        tile,
        "component App\n  state size = \"tile.varying\"\n  state o = \"dim\"\n  view\n    column opacity=o\n      svg viewBox=\"0 0 24 24\" width=24 height=24\n        pattern id=\"p\" width=size height=size\n          path d=\"M0 0L4 4\"\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let map = |name: &str| {
        out.js
            .split(&format!("const {name}="))
            .nth(1)
            .and_then(|m| m.split(';').next())
            .unwrap_or_default()
            .to_string()
    };
    assert!(
        map("$tla").contains("\"tile\":\"8px\"") && !map("$tla").contains("tile.varying"),
        "{}",
        out.js
    );
    assert!(
        out.js.contains("{\"dim\":1,\"faded\":0}[v.trim()]??1)<1"),
        "{}",
        out.js
    );
}

/// Review round 3: a token's name only compared in a font weight's value
/// is no use of it; the build goes on.
#[test]
fn a_compared_name_is_no_inline_use() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  weight.strong: number = 600\n    when density=compact: 700\n";
    let plan = plan(
        "compared",
        design,
        "component App\n  state w = \"x\"\n  view\n    text \"a\" font-weight=(w == \"weight.strong\" ? 700 : 400)\n",
    );
    assert!(crate::emit::emit(&plan, false, false).is_ok());
}

/// LLP 1121 stage 6 D: a shadow token that varies is a property whose
/// value per tuple is the row's CSS; a bound shadow row maps its name.
#[test]
fn a_varying_shadow_is_a_property_and_a_bound_row_maps_its_name() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  shade = #00000040\n    when density=compact: #00000080\n  shadow.card: box-shadow = 0 1px 3px shade, inset 0 0 0 1px #ffffff\n  glow: text-shadow = 0 0 2px #ff0000\n";
    let plan = plan(
        "shadows",
        design,
        "component App\n  state on = false\n  view\n    column box-shadow=\"shadow.card\"\n      text \"a\" text-shadow=\"glow\"\n      text \"b\" box-shadow=(on ? \"shadow.card\" : \"none\")\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let css = &out.css;
    assert!(css.contains("box-shadow:var(--x-shadow-card)"), "{css}");
    assert!(css.contains("text-shadow:0px 0px 2px #ff0000ff"), "{css}");
    let compact = css.find("[data-x-modes=\"density=compact\"]{").expect(css);
    assert!(
        css[compact..].contains(
            "--x-shadow-card:0px 1px 3px 0px #00000080, inset 0px 0px 0px 1px #ffffffff;"
        ),
        "{css}"
    );
    assert!(!css.contains("70000"), "{css}");
    assert!(
        out.js.contains("\"shadow.card\":\"var(--x-shadow-card)\""),
        "{}",
        out.js
    );
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(dev.css.contains("text-shadow:var(--x-glow)"), "{}", dev.css);
}

/// Review round 1 (D): a bound text shadow naming a token says it read one,
/// so a mode boundary writes the channel again (`$th`).
#[test]
fn a_bound_text_shadow_token_marks_its_read() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  glow: text-shadow = 0 0 2px light-dark(#000000, #ffffff)\n";
    let plan = plan(
        "text-shadow-read",
        design,
        "component App\n  state on = false\n  view\n    text \"a\" text-shadow=(on ? \"glow\" : \"none\")\n",
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(out.js.contains("const $tti=(M=>v=>typeof v===\"string\"&&Object.hasOwn(M,v.trim())?((globalThis.exact??={}).$th=1,M[v.trim()])"), "{}", out.js);
}

/// Stage 6 C: a type or family token is written as the kernel resolves each
/// longhand (a constant one's literal in the class); a bound row naming one
/// maps it to that row's part; one that varies by an app axis is refused.
#[test]
fn a_type_token_is_its_parts_and_a_varying_one_is_refused() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.a = -exact-title1/1.2 Georgia, serif\n  type.b = 1.25rem/1.4 system-ui\n  family.mono: family = ui-monospace\n  type.vary = -exact-body/1.2\n    when density=compact: -exact-footnote/1.1\n";
    let fixed = plan(
        "type",
        design,
        "component App\n  state big = false\n  view\n    column\n      text \"a\" font=\"type.a\"\n      text \"b\" font=(big ? \"type.a\" : \"type.b\")\n      text \"m\" font-family=\"family.mono\"\n",
    );
    let out = crate::emit::emit(&fixed, false, false).unwrap();
    assert!(
        out.css.contains("font-size:1.6875rem;") && out.css.contains("line-height:1.2;"),
        "{}",
        out.css
    );
    for part in [
        "\"type.a\":\"-exact-title1\"",
        "\"type.b\":\"1.25rem\"",
        "\"type.a\":\"1.2\"",
        "\"type.b\":\"system-ui\"",
    ] {
        assert!(out.js.contains(part), "{part}\n{}", out.js);
    }
    // A family is its plan stack's CSS: a bundled font's alias.
    let dir = std::env::temp_dir().join(format!("exact-web-js-type-font-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::copy(
        concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../apps/expose/assets/Exciting-Black.ttf"
        ),
        dir.join("assets/E.ttf"),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.forma"),
        format!("{design}  family.shipped = \"Exciting\", serif\n"),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "font \"Exciting\"\n  900 = \"assets/E.ttf\"\n\ncomponent App\n  state on = false\n  view\n    text \"s\" font-weight=900 font-family=(on ? \"family.shipped\" : \"family.mono\")\n",
    )
    .unwrap();
    let shipped =
        contract::compile_path(&dir.join("app.contract")).unwrap_or_else(|e| panic!("{e:?}"));
    let out = crate::emit::emit(&shipped, false, false).unwrap();
    assert!(
        out.js.contains("\"family.shipped\":\"\\\"ExactPlanStack"),
        "{}",
        out.js
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Stage 6 C's follow-up: a type or family token that varies by an app axis
/// is a property a row it writes, declared by each tuple's rule (a size's
/// text style as its `rem`, a family as its plan stack); a bound row maps
/// its name to the property; a constant one stays its literal, as before.
#[test]
fn a_varying_type_or_family_token_is_a_property_a_row() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.a = italic 400 -exact-title1/1.2 Georgia, serif\n  type.vary = italic 600 -exact-body/1.2 Georgia, serif\n    when density=compact: italic 700 -exact-footnote/1.1 system-ui\n  family.vary: family = ui-monospace\n    when density=compact: Georgia, serif\n";
    let p = plan(
        "type-vary",
        design,
        "component App\n  state big = false\n  view\n    column\n      text \"v\" font=\"type.vary\"\n      text \"f\" font-family=\"family.vary\"\n      text \"a\" font=\"type.a\"\n      text \"b\" font=(big ? \"type.vary\" : \"type.a\")\n",
    );
    let out = crate::emit::emit(&p, false, false).unwrap_or_else(|e| panic!("{e}"));
    let css = &out.css;
    for row in [
        "font-size:var(--x-type-vary-size)",
        "font-weight:var(--x-type-vary-weight)",
        "font-style:var(--x-type-vary-style)",
        "line-height:var(--x-type-vary-leading)",
        "font-family:var(--x-type-vary-family)",
        "font-family:var(--x-family-vary)",
    ] {
        assert!(css.contains(row), "{row}\n{css}");
    }
    // A constant one is its literal.
    assert!(
        css.contains("font-size:1.6875rem;") && !css.contains("--x-type-a"),
        "{css}"
    );
    let regular = css
        .find(":root,[data-x-modes=\"density=regular\"]{")
        .expect(css);
    let compact = css.find("[data-x-modes=\"density=compact\"]{").expect(css);
    let (r, c) = (&css[regular..compact], &css[compact..]);
    for part in [
        "--x-type-vary-size:1rem;",
        "--x-type-vary-weight:600;",
        "--x-type-vary-leading:1.2;",
        "--x-type-vary-style:italic;",
    ] {
        assert!(r.contains(part), "{part}\n{css}");
    }
    for part in [
        "--x-type-vary-size:0.75rem;",
        "--x-type-vary-weight:700;",
        "--x-type-vary-leading:1.1;",
        "--x-type-vary-family:system-ui;",
    ] {
        assert!(c.contains(part), "{part}\n{css}");
    }
    assert!(
        r.contains("--x-family-vary:ui-monospace") && c.contains("--x-family-vary:Georgia"),
        "{css}"
    );
    // A bound row maps the varying token's name to its property, the
    // constant one's to its part.
    assert!(
        out.js.contains("\"type.vary\":\"var(--x-type-vary-size)\""),
        "{}",
        out.js
    );
    assert!(
        out.js.contains("\"type.a\":\"-exact-title1\""),
        "{}",
        out.js
    );
}

/// In a development build every type and family token is properties, so an
/// edit to its style, weight, size or line height is live: the design lists
/// each row's property and its CSS per tuple (`parts`), never `inline`.
#[test]
fn a_development_build_makes_every_type_token_properties() {
    let design = "forma t\n\ntheme\n  type.a = 600 18px/1.4 Georgia, serif\n";
    let p = plan(
        "type-dev",
        design,
        "component App\n  view\n    text \"a\" font=\"type.a\"\n",
    );
    let dev = crate::emit::emit(&p, false, true).unwrap();
    assert!(
        dev.css.contains("font-size:var(--x-type-a-size)")
            && dev.css.contains("font-weight:var(--x-type-a-weight)"),
        "{}",
        dev.css
    );
    let release = crate::emit::emit(&p, false, false).unwrap();
    assert!(
        release.css.contains("font-size:18px;font-weight:600;") && !release.css.contains("--x-"),
        "{}",
        release.css
    );
    let design = {
        let _every = crate::modes::every(true);
        crate::modes::design(&p)
    };
    let token = design["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "type.a")
        .unwrap()
        .clone();
    assert!(token.get("inline").is_none(), "{token}");
    let parts = token["parts"].as_array().unwrap();
    assert!(
        parts.contains(&serde_json::json!({"prop": "--x-type-a-size", "css": ["18px"]})),
        "{token}"
    );
    assert!(
        parts.contains(&serde_json::json!({"prop": "--x-type-a-leading", "css": ["1.4"]})),
        "{token}"
    );
    assert!(
        !parts.iter().any(|p| p["prop"] == "--x-type-a-style"),
        "it writes no style: {token}"
    );
}

/// Review round 1 (Astra, Grok): a node's own row over the token's stands;
/// names that write one property are made unique; a varying token named on
/// a node with children stands, while the same row on a text reads it.
#[test]
fn a_type_tokens_properties_hold_their_edges() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.a-b = 600 18px/1.4 Georgia, serif\n  type.a.b = 600 20px/1.4 Georgia, serif\n  family.vary: family = ui-monospace\n    when density=compact: Georgia, serif\n";
    let p = plan(
        "type-edges",
        design,
        "component App\n  state chosen = \"family.vary\"\n  view\n    column\n      text \"own\" font=\"type.a-b\" font-weight=400\n      text \"other\" font=\"type.a.b\"\n      text \"quoted\" font-family=\"family.vary\" font-size=12\n      text \"leaf\" font-family=chosen\n      column font-family=chosen\n        text \"inside\"\n",
    );
    let dev = crate::emit::emit(&p, false, true).unwrap_or_else(|e| panic!("{e}"));
    let css = &dev.css;
    assert!(
        css.contains("font-size:var(--x-type-a-b-size);font-weight:400;"),
        "{css}"
    );
    assert!(
        css.contains("font-size:var(--x-type-a-b-size-1)"),
        "the second is its own: {css}"
    );
    assert!(
        css.contains("--x-type-a-b-size:18px;") && css.contains("--x-type-a-b-size-1:20px;"),
        "{css}"
    );
    assert!(
        css.contains("font-family:var(--x-family-vary);font-size:12px;")
            || css.contains("font-size:12px;font-family:var(--x-family-vary);"),
        "{css}"
    );
    // The column's bound family: its map leaves the varying token standing.
    assert!(dev.js.contains("const $tly67ic="), "{}", dev.js);
    let container = dev
        .js
        .split("const $tly67ic=")
        .nth(1)
        .unwrap()
        .split(";")
        .next()
        .unwrap();
    assert!(
        container.contains("\"family.vary\":\"unset\""),
        "the row is cleared: {container}"
    );
    // The text's, the same row with no children: its own map, the property.
    let leaf = dev
        .js
        .split("const $tly67i=")
        .nth(1)
        .unwrap_or_else(|| panic!("{}", dev.js))
        .split(";")
        .next()
        .unwrap();
    assert!(
        leaf.contains("\"family.vary\":\"var(--x-family-vary)\""),
        "the text reads the property: {leaf}"
    );
}

/// theme2's condition (17:36): a bound `font` naming a type token whose size
/// is a text style writes that style's weight and leading where the token
/// writes none, in a development build as in release.
#[test]
fn a_bound_font_keeps_its_styles_weight_in_a_development_build() {
    let design = "forma t\n\ntheme\n  type.a = -exact-body Georgia, serif\n  type.b = -exact-title1 Georgia, serif\n";
    let p = plan(
        "type-bound-style",
        design,
        "component App\n  state big = false\n  view\n    text \"a\" font=(big ? \"type.b\" : \"type.a\")\n",
    );
    let dev = crate::emit::emit(&p, false, true).unwrap();
    assert!(
        dev.js.contains(
            "\"var(--x-type-a-size)\":\"-exact-body\",\"var(--x-type-b-size)\":\"-exact-title1\""
        ),
        "{}",
        dev.js
    );
    let release = crate::emit::emit(&p, false, false).unwrap();
    assert!(
        !release.js.contains("var(--x-type-a-size)"),
        "{}",
        release.js
    );
}

/// A length token inside `calc()`, `min()`, `max()` or `clamp()`: where the
/// page declares it (one that varies, and every one in a development build)
/// the row is the literal with the token's `var()`, for the browser's
/// `calc()`; where it does not, the kernel's folded value.
#[test]
fn a_token_in_a_math_function_is_its_var_where_the_page_declares_it() {
    let plan = plan(
        "math",
        DESIGN,
        "component App\n  view\n    column margin-top=\"calc(space.row * -1)\" margin-bottom=\"max(radius.card, 50%)\" margin-left=\"calc(radius.card * 2)\" padding=\"calc(space.row * 2) 4px\"\n      text \"a\"\n",
    );
    let release = crate::emit::emit(&plan, false, false).unwrap().css;
    assert!(
        release.contains("margin-top:calc((var(--x-space-row)) * -1)"),
        "{release}"
    );
    assert!(release.contains("margin-left:12px"), "{release}");
    // A shorthand's sides each.
    assert!(
        release.contains("padding-top:calc((var(--x-space-row)) * 2)"),
        "{release}"
    );
    assert!(release.contains("padding-right:4px"), "{release}");
    let dev = crate::emit::emit(&plan, false, true).unwrap().css;
    assert!(
        dev.contains("margin-bottom:max((var(--x-radius-card)), 50%)"),
        "{dev}"
    );
    assert!(
        dev.contains("margin-left:calc((var(--x-radius-card)) * 2)"),
        "{dev}"
    );
    // No sentinel is left in the page.
    assert!(
        !release.contains("7000") && !dev.contains("7000"),
        "{release}\n{dev}"
    );
}

/// @ref LLP 1123 D17 — a form the browser has no counterpart for, set through a length token, writes nothing and is
/// warned for, not refused for want of a declaration; one whose value is its initial one in a mode is warned for too
#[test]
fn a_browserless_form_set_through_a_token_is_warned_for() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  space.row = 12px\n    when density=compact: 0.5rem\n  space.none = 0px\n    when density=compact: 4px\n";
    let warned = |tag: &str, value: &str| {
        let view = format!("component App\n  view\n    column overflow-y=\"scroll\" -exact-keyboard-dismiss-padding=\"{value}\"\n");
        let out = crate::emit::emit(&plan(tag, design, &view), false, false).unwrap();
        assert!(!out.css.contains("keyboard-dismiss"), "{}", out.css);
        (out.warnings.iter())
            .filter(|w| w.contains(exact_web::css::NO_BROWSER_FORM))
            .count()
    };
    assert_eq!(warned("calc", "calc(space.row + 4px)"), 1);
    assert_eq!(warned("zero", "space.none"), 1);
    // 0 in the default mode and 4 points in the compact one, which a token that is very large resolves to 0 too
    assert_eq!(warned("max", "max(0px, calc(12px - space.row))"), 1);
}

/// #3883: type tokens with `max()` / `min()` / `clamp()` / `calc()` sizes emit
/// the CSS math expression on Web JS (static release, dev custom properties,
/// varying mode tuples, and bound `font=`) and on Web Wasm (`css_text`).
#[test]
fn a_type_token_with_math_size_emits_css_math_on_web_js_and_wasm() {
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.section: type = max(23px, 1.3529rem)/1.2174 \"Some Family\"\n    when density=compact: max(20px, 1.1765rem)/1.2 \"Some Family\"\n  type.fixed_floor: type = clamp(14px, 1rem, 24px)/max(20px, 1.25rem) system-ui\n  type.capped: type = min(-exact-subheadline, 31px)/1.2 system-ui\n";
    let p = plan(
        "type-math",
        design,
        "component App\n  state alt = false\n  view\n    column\n      text \"a\" font=\"type.section\"\n      text \"b\" font=\"type.fixed_floor\"\n      text \"c\" font=(alt ? \"type.section\" : \"type.fixed_floor\")\n      text \"d\" font=\"type.capped\"\n",
    );
    let release = crate::emit::emit(&p, false, false).unwrap();
    // Varying token declares `--x-type-section-size` per mode tuple.
    assert!(
        release
            .css
            .contains("--x-type-section-size:max(23px, 1.3529rem)"),
        "{}",
        release.css
    );
    assert!(
        release
            .css
            .contains("--x-type-section-size:max(20px, 1.1765rem)"),
        "{}",
        release.css
    );
    // Static non-varying token emits its math `font-size` and `line-height` directly.
    assert!(
        release.css.contains("font-size:clamp(14px, 1rem, 24px)"),
        "{}",
        release.css
    );
    assert!(
        release.css.contains("line-height:max(20px, 1.25rem)"),
        "{}",
        release.css
    );
    // Capped text style lowers to browser `min(0.875rem, 31px)`.
    assert!(
        release.css.contains("font-size:min(0.875rem, 31px)"),
        "{}",
        release.css
    );
    // Bound map carries the property for varying tokens and CSS math for static ones.
    assert!(
        release
            .js
            .contains("\"type.section\":\"var(--x-type-section-size)\"")
            && release
                .js
                .contains("\"type.fixed_floor\":\"clamp(14px, 1rem, 24px)\""),
        "{}",
        release.js
    );
    // Dev build promotes every type token's size to a CSS custom property.
    let dev = crate::emit::emit(&p, false, true).unwrap();
    assert!(
        dev.css
            .contains("--x-type-fixed_floor-size:clamp(14px, 1rem, 24px)")
            && dev.css.contains("--x-type-capped-size:min(0.875rem, 31px)"),
        "{}",
        dev.css
    );

    // Web Wasm (`exact_web::css::css_text`) also preserves `max(23px, 1.3529rem)` directly.
    let table = exact_kernel::style::theme::kinded([(
        "type.section",
        "max(23px, 1.3529rem)/1.2174 #0",
        false,
        exact_kernel::style::theme::Kind::Type,
        false,
    )]);
    let _scope = exact_kernel::style::theme::bind(&table);
    let mut style = exact_kernel::StyleProps::default();
    style
        .set_dynamic(
            exact_kernel::StyleId::FontSize,
            &exact_kernel::StyleValue::Text("type.section".into()),
        )
        .unwrap();
    let (wasm_css, _) = exact_web::css::css_text(&style, &[]);
    assert!(
        wasm_css.contains("font-size:max(23px, 1.3529rem)"),
        "{wasm_css}"
    );
}

#[test]
fn a_bare_button_class_mark_padding_copies_math_var_in_dev_and_release() {
    let dir = crate::TestDir::new("exact-web-js-button-mark-math");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\naxes\n  density = cozy | compact\n\ntheme\n  gutter: length = 12px\n  space.edge: length = 8px\n    when density=compact: 4px\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        r#"component App
  view
    column
      button appearance="none" padding-left="calc(gutter * 2)"
        text "Static"
      button appearance="none" padding-inline-start="calc(space.edge * 2)"
        text "Varying"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(
        dev.css
            .contains("padding-left:calc((var(--x-gutter)) * 2);")
            && dev
                .css
                .contains("--exact-padding-left:calc((var(--x-gutter)) * 2);"),
        "{}",
        dev.css
    );
    assert!(
        dev.css
            .contains("padding-inline-start:calc((var(--x-space-edge)) * 2);")
            && dev
                .css
                .contains("--exact-padding-inline-start:calc((var(--x-space-edge)) * 2);"),
        "{}",
        dev.css
    );
    assert!(
        !dev.css.contains("700000") && !dev.css.contains("1400000"),
        "sentinel leaked into dev CSS: {}",
        dev.css
    );

    let release = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        release.css.contains("padding-left:24px;")
            && release.css.contains("--exact-padding-left:24px;"),
        "{}",
        release.css
    );
    assert!(
        release
            .css
            .contains("padding-inline-start:calc((var(--x-space-edge)) * 2);")
            && release
                .css
                .contains("--exact-padding-inline-start:calc((var(--x-space-edge)) * 2);"),
        "{}",
        release.css
    );
    assert!(
        !release.css.contains("700000") && !release.css.contains("1400000"),
        "sentinel leaked into release CSS: {}",
        release.css
    );
}

/// A bound `font` naming a type token whose size is another text style in a
/// mode resolves its unwritten weight and leading from the mode the node is
/// in via per-tuple custom properties, rather than locking to tuple 0.
#[test]
fn a_bound_font_with_mode_varying_text_style_resolves_weight_and_leading_per_mode() {
    use exact_kernel::style::metrics::Column;
    use exact_kernel::style::relative::{
        text_style, text_style_leading, text_style_weight, MEDIUM,
    };
    let design = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.vary = -exact-body Georgia, serif\n    when density=compact: -exact-headline Georgia, serif\n  type.mixed = -exact-headline Georgia, serif\n    when density=compact: 16px Georgia, serif\n";
    let p = plan(
        "type-mode-style",
        design,
        "component App\n  state alt = false\n  view\n    column\n      text \"bound\" font=(alt ? \"type.mixed\" : \"type.vary\")\n      text \"static\" font=\"type.vary\"\n",
    );
    let body = text_style("-exact-body").unwrap();
    let headline = text_style("-exact-headline").unwrap();
    let (body_w, body_l) = (
        text_style_weight(body, Column::Web),
        text_style_leading(body, Column::Web, MEDIUM).css(),
    );
    let (head_w, head_l) = (
        text_style_weight(headline, Column::Web),
        text_style_leading(headline, Column::Web, MEDIUM).css(),
    );
    assert_ne!(
        body_w, head_w,
        "fixture needs distinct weights across modes"
    );
    for dev in [false, true] {
        let out = crate::emit::emit(&p, false, dev).unwrap();
        let regular_rule = out
            .css
            .split("[data-x-modes=\"density=compact\"]")
            .next()
            .unwrap();
        let compact_rule = out
            .css
            .split("[data-x-modes=\"density=compact\"]")
            .nth(1)
            .unwrap();
        assert!(
            regular_rule.contains(&format!("--x-type-vary-style-weight:{body_w};"))
                && regular_rule.contains(&format!("--x-type-vary-style-leading:{body_l};"))
                && regular_rule.contains(&format!("--x-type-mixed-style-weight:{head_w};"))
                && regular_rule.contains(&format!("--x-type-mixed-style-leading:{head_l};")),
            "dev={dev}: missing regular style fill properties: {regular_rule}"
        );
        assert!(
            compact_rule.contains(&format!("--x-type-vary-style-weight:{head_w};"))
                && compact_rule.contains(&format!("--x-type-vary-style-leading:{head_l};"))
                && compact_rule.contains("--x-type-mixed-style-weight:initial;")
                && compact_rule.contains("--x-type-mixed-style-leading:initial;"),
            "dev={dev}: missing compact style fill properties: {compact_rule}"
        );
        // Runtime style maps route both `var(--x-type-vary-size)` and `"type.vary"`
        // to the mode-resolved custom properties instead of hardcoding tuple 0's style.
        assert!(
            out.js
                .contains("\"var(--x-type-vary-size)\":\"var(--x-type-vary-style-weight)\"")
                && out
                    .js
                    .contains("\"var(--x-type-vary-size)\":\"var(--x-type-vary-style-leading)\"")
                && out
                    .js
                    .contains("\"var(--x-type-mixed-size)\":\"var(--x-type-mixed-style-weight)\""),
            "dev={dev}: runtime bound font map must use mode-resolved style fill vars: {}",
            out.js
        );
        // Static `font="type.vary"` also substitutes the mode-resolved fill vars.
        assert!(
            out.css
                .contains("font-weight:var(--x-type-vary-style-weight)")
                && out
                    .css
                    .contains("line-height:var(--x-type-vary-style-leading)"),
            "dev={dev}: static font should use mode-resolved style fill vars: {}",
            out.css
        );
    }
}
