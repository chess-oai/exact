//! LLP 1055.000 D17 (stage 6b): `hover` and `cursor` on SVG elements across
//! every host, and owed SVG attribute refusals.

use crate::source::{boxed, NoData};
use exact_kernel::{Cursor, Kernel};
use exact_plan::EventKind;
use exact_runner::Runner;

fn check(msg: &str, id: &str, needle: &str) {
    assert!(msg.contains(id) && msg.contains(needle), "{needle}\n{msg}");
}

fn attr_err(src: &str, needle: &str) -> String {
    let msg = contract::compile(src).unwrap_err().to_string();
    check(&msg, "lower-svg-attr", needle);
    msg
}

#[test]
fn svg_hover_and_cursor_admission() {
    let issue = "component App\n  state hot = false\n  state picked = \"\"\n  action enter(h: bool)\n    hot = h\n  action pick(s: string)\n    picked = s\n  view\n    main\n      svg width=100 height=100 viewBox=\"0 0 100 100\"\n        path testId=\"a\" d=\"M10 10 L90 10 L90 90 Z\" fill=\"currentColor\" hover=enter\n        path testId=\"b\" d=\"M10 10 L10 90 L90 90 Z\" fill=\"currentColor\" press=pick(\"b\") cursor=\"pointer\"\n";
    let plan = contract::bake(contract::compile(issue).unwrap(), boxed(NoData)).unwrap();
    let k0 = Kernel::with_monospace();
    let r = Runner::boot(plan, boxed(NoData), k0, Default::default(), "/").unwrap();
    let k = r.kernel();
    let a = k.node_by_key(k.find_by_test_id("a")[0]).unwrap();
    let b = k.node_by_key(k.find_by_test_id("b")[0]).unwrap();
    assert!(r.handlers_of(a.id).contains(&EventKind::Hover));
    assert!(r.handlers_of(b.id).contains(&EventKind::Press));
    assert_eq!(b.style.cursor, Cursor::Pointer);

    let wrap = |body: &str| {
        format!("component A\n  state on = false\n  action go\n    on = true\n  action enter(h: bool)\n    on = h\n  view\n    svg width=40 height=40\n      {body}\n")
    };
    let ok = "g\npath d=\"M0 0 L10 10\"\npolyline points=\"0,0 10,10\"\npolygon points=\"0,0 10,0 10,10\"\ncircle cx=5 cy=5 r=4\nellipse cx=5 cy=5 rx=4 ry=2\nline x1=0 y1=0 x2=10 y2=10\nrect width=10 height=10\nuse href=\"#x\"\nforeignObject width=10 height=10\nsvg width=10 height=10\ntext \"hi\"";
    for elem in ok.lines() {
        let src = wrap(&format!("{elem} press=go hover=enter cursor=\"pointer\""));
        contract::compile(&src).unwrap_or_else(|e| panic!("{elem}: {e}"));
    }
    let def_why =
        "a definition handles no events: it renders only where it is referenced (LLP 1055.000 D17)";
    let blocked = "defs|linearGradient id=\"g\"|radialGradient id=\"g\"|linearGradient id=\"g\"\n        stop offset=\"0%\"|symbol id=\"s\"|clipPath id=\"c\"|marker id=\"m\"|mask id=\"m\"|pattern id=\"p\" width=4 height=4|filter id=\"f\"|filter id=\"f\"\n        feFlood|text\n        tspan \"hi\"";
    for base in blocked.split('|') {
        let last = base.rsplit('\n').next().unwrap();
        let tag = last.split_whitespace().next().unwrap();
        let cur = wrap(&format!("{base} cursor=\"pointer\""));
        contract::compile(&cur).unwrap_or_else(|e| panic!("{tag} cursor: {e}"));
        for (attr, expr) in [("press", "press=go"), ("hover", "hover=enter")] {
            let want = if tag == "tspan" {
                format!("`{attr}` on `tspan`: a `tspan` is a text run inside `text` and handles no events of its own (LLP 1055.000 D17). Put `{attr}` on its parent `text` or the `svg`")
            } else {
                format!("`{attr}` on `{tag}`: {def_why}")
            };
            attr_err(&wrap(&format!("{base} {expr}")), &want);
        }
    }
}

#[test]
fn svg_owed_attributes_refuse_with_stage_and_alternative() {
    let wrap = |action: &str, svg_attr: &str, rest: &str| {
        format!("style Glow\n  :hover\n    opacity = 0.5\ncomponent A\n  state s = \"\"\n  {action}\n    s = \"x\"\n  view\n    svg width=20 height=20{svg_attr}\n      path d=\"M0 0 L10 10\"{rest}\n")
    };
    let path_err = |action: &str, rest: &str, attr: &str, why: &str| {
        let want = format!("`{attr}` on `path`: {why}");
        attr_err(&wrap(action, "", rest), &want)
    };
    let a11y = "a shape is not an accessibility element yet (owed to LLP 1055.000 D17). Today, name the drawing on its `svg` and give each part a row outside it";
    let state = "a state block on an SVG element is a later stage (LLP 1055.000 D17). Today, `hover=` sets a state that `fill` or `opacity` reads";
    let other = "it does not apply to an SVG element";
    for (attr, rest, why) in [
        ("role", " role=\"button\"", a11y),
        ("aria-label", " aria-label=\"Slice\"", a11y),
        ("aria-hidden", " aria-hidden=true", a11y),
        (":hover opacity", " class=Glow", state),
        ("padding", " padding=4", other),
    ] {
        path_err("action h", rest, attr, why);
    }
    for st in [":hover", ":active", ":focus-visible"] {
        let rest = format!("\n        {st}\n          opacity = 0.5");
        path_err("action h", &rest, &format!("{st} opacity"), state);
    }
    let later = "an SVG element takes `press`, `hover`, `focus` and `blur`; its other handlers are a later stage (LLP 1055.000 D17). Today, put";
    for attr in "pointermove dblclick pointerdown focusin beforeunload scrollend".split(' ') {
        let (rest, why) = (
            format!(" {attr}=h"),
            format!("{later} `{attr}` on the `svg`"),
        );
        path_err("action h", &rest, attr, &why);
        contract::compile(&wrap("action h", &rest, "")).unwrap_or_else(|e| panic!("{attr}: {e}"));
    }
    let sw = format!("{later} `swipe` with `swipe-flick` or `swipe-follow` on the `svg`");
    path_err("action h", " swipe=h", "swipe", &sw);
    let tx_acts = "action geom(bw: number, bh: number, pw: number, ph: number)\n    s = \"x\"\n  action rel(x: number, y: number, scale: number, vx: number, vy: number, vs: number)";
    let pair = " transformgeometry=geom transformrelease=rel";
    let rev = " transformrelease=rel transformgeometry=geom";
    let tx = format!("{later} `transformgeometry` and `transformrelease` on the `svg`");
    for (attr, rest) in [
        ("transformgeometry", pair),
        ("transformrelease", rev),
        ("transformgeometry", " transformgeometry=geom"),
    ] {
        path_err(tx_acts, rest, attr, &tx);
    }
    contract::compile(&wrap(tx_acts, pair, "")).unwrap_or_else(|e| panic!("svg transform: {e}"));
    let plain = "it requires a plain text `input` or `textarea`";
    let ctl = "it belongs to `input`, `textarea` or `select`";
    let sel = "it belongs to `text`, a plain text `input` or `textarea`";
    let sel_in = "it belongs to `input` or `textarea`";
    let (a0, as_) = ("action h", "action h(v: string)");
    for (attrs, action, why) in [
        ("beforeinput", "action h(e: InputEvent)", plain),
        ("compositionstart compositionend", as_, plain),
        ("selectionchange", a0, sel),
        ("input change", as_, ctl),
        ("select", "action h(m: MarkdownSelection)", sel_in),
        ("submit", a0, "it belongs to `input`"),
        ("load play", a0, other),
    ] {
        for attr in attrs.split(' ') {
            let msg = path_err(action, &format!(" {attr}=h"), attr, why);
            assert!(!msg.contains("put `"), "{attr}: {msg}");
        }
    }
}

#[test]
fn svg_hover_and_cursor_compile_for_every_host() {
    let dir = crate::scratch::Scratch::new(format!("exact-svg-pointer-{}", std::process::id()));
    let source = dir.join("app.contract");
    let compile = |src: &str| {
        std::fs::write(&source, src).unwrap();
        contract::compile_path(&source)
    };
    let set_hosts = |h: &str| {
        let j = format!(r#"{{"app":{{"id":"dev.test.svgptr","name":"SvgPtr"}},"host":{{{h}}}}}"#);
        std::fs::write(dir.join("app.json"), j).unwrap();
    };
    let app = |svg_a: &str, body: &str| {
        format!("style Hand\n  cursor=\"pointer\"\ncomponent App\n  state hot = false\n  action enter(h: bool)\n    hot = h\n  view\n    svg width=20 height=20{svg_a}\n      {body}\n")
    };
    let p = "path d=\"M0 0 L10 10\"";
    let cases = [
        (app("", &format!("{p} hover=enter")), "hover"),
        (app("", &format!("{p} cursor=\"pointer\"")), "cursor"),
        (app("", "g class=Hand"), "cursor"),
        (app(" hover=enter cursor=\"pointer\"", p), "svg"),
    ];
    for host in "web linux windows tvos watchos android macos ios".split(' ') {
        set_hosts(&format!(r#""{host}":{{}}"#));
        for (src, attr) in &cases {
            compile(src).unwrap_or_else(|e| panic!("{host} {attr}: {e}"));
        }
    }
    set_hosts(r#""android":{},"ios":{},"macos":{},"web":{}"#);
    std::fs::create_dir_all(dir.join("android")).unwrap();
    std::fs::write(dir.join("android/Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
    for (src, attr) in &cases {
        compile(src).unwrap_or_else(|e| panic!("multi-host {attr}: {e}"));
    }
    let defs = app("", "defs hover=enter");
    let msg = compile(&defs).unwrap_err().to_string();
    check(&msg, "lower-svg-attr", "a definition handles no events");

    let views = dir.join("views");
    std::fs::create_dir_all(&views).unwrap();
    let nested = views.join("detail.contract");
    for src in [
        app("", "rect width=10 height=10 hover=enter"),
        app("", "rect width=10 height=10 cursor=\"pointer\""),
    ] {
        std::fs::write(&nested, src).unwrap();
        contract::compile_web_js(&nested, Some(&dir), None, false)
            .0
            .unwrap_or_else(|e| panic!("compile_web_js: {e:?}"));
        contract::compile_path_in_app_with_warnings(&nested, &dir, false)
            .0
            .unwrap_or_else(|e| panic!("compile_path_in_app: {e:?}"));
    }
}

#[test]
fn svg_focus_blur_tabindex_admission_and_staged_apple_gate() {
    let sample = "component App\n  state focused = \"\"\n  state dynTab = 0\n  action onFocus(id: string)\n    focused = id\n  action onBlur\n    focused = \"\"\n  view\n    main\n      svg width=100 height=100 viewBox=\"0 0 100 100\"\n        path testId=\"a\" d=\"M10 10 L90 10 L90 90 Z\" fill=\"#2563eb\" tabindex=0 focus=onFocus(\"a\") blur=onBlur\n        circle testId=\"b\" cx=50 cy=50 r=20 fill=\"#16a34a\" tabindex=dynTab\n";
    let plan = contract::bake(contract::compile(sample).unwrap(), boxed(NoData)).unwrap();
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let a = k.node_by_key(k.find_by_test_id("a")[0]).unwrap();
    let b = k.node_by_key(k.find_by_test_id("b")[0]).unwrap();
    assert!(r.handlers_of(a.id).contains(&EventKind::Focus));
    assert!(r.handlers_of(a.id).contains(&EventKind::Blur));
    assert_eq!(
        a.props
            .get(exact_kernel::PropId::TabIndex)
            .and_then(|v| v.as_int()),
        Some(0)
    );
    assert_eq!(
        b.props
            .get(exact_kernel::PropId::TabIndex)
            .and_then(|v| v.as_int()),
        Some(0)
    );

    let wrap = |body: &str| {
        format!("component A\n  state on = false\n  action go\n    on = true\n  view\n    svg width=40 height=40\n      {body}\n")
    };
    let ok = "g\npath d=\"M0 0 L10 10\"\npolyline points=\"0,0 10,10\"\npolygon points=\"0,0 10,0 10,10\"\ncircle cx=5 cy=5 r=4\nellipse cx=5 cy=5 rx=4 ry=2\nline x1=0 y1=0 x2=10 y2=10\nrect width=10 height=10\nuse href=\"#x\"\nforeignObject width=10 height=10\nsvg width=10 height=10\ntext \"hi\"";
    for elem in ok.lines() {
        let src = wrap(&format!("{elem} focus=go blur=go tabindex=0"));
        contract::compile(&src).unwrap_or_else(|e| panic!("{elem}: {e}"));
    }

    let blocked = "defs|linearGradient id=\"g\"|radialGradient id=\"g\"|linearGradient id=\"g\"\n        stop offset=\"0%\"|symbol id=\"s\"|clipPath id=\"c\"|marker id=\"m\"|mask id=\"m\"|pattern id=\"p\" width=4 height=4|filter id=\"f\"|filter id=\"f\"\n        feFlood|text\n        tspan \"hi\"";
    for base in blocked.split('|') {
        let last = base.rsplit('\n').next().unwrap();
        let tag = last.split_whitespace().next().unwrap();
        for (attr, expr, want_kind) in [
            ("focus", "focus=go", "handles no events"),
            ("blur", "blur=go", "handles no events"),
            ("tabindex", "tabindex=0", "takes no focus"),
        ] {
            let msg = attr_err(&wrap(&format!("{base} {expr}")), want_kind);
            assert!(msg.contains(&format!("`{attr}` on `{tag}`")), "{msg}");
        }
    }

    let dir = crate::scratch::Scratch::new(format!("exact-svg-focus-{}", std::process::id()));
    let source = dir.join("app.contract");
    let set_hosts = |h: &str| {
        let j = format!(r#"{{"app":{{"id":"dev.test.svgfoc","name":"SvgFoc"}},"host":{{{h}}}}}"#);
        std::fs::write(dir.join("app.json"), j).unwrap();
    };
    let app = |svg_a: &str, body: &str| {
        format!("component App\n  state on = false\n  action go\n    on = true\n  view\n    svg width=20 height=20{svg_a}\n      {body}\n")
    };
    let p = "path d=\"M0 0 L10 10\"";
    let shape_cases = [
        (app("", &format!("{p} focus=go")), "focus"),
        (app("", &format!("{p} blur=go")), "blur"),
        (app("", &format!("{p} tabindex=0")), "tabindex"),
    ];
    let root_case = app(" focus=go blur=go tabindex=0", p);
    for host in ["web", "linux", "windows", "android", "ios", "macos", "tvos"] {
        set_hosts(&format!(r#""{host}":{{}}"#));
        for (src, attr) in &shape_cases {
            std::fs::write(&source, src).unwrap();
            contract::compile_path(&source).unwrap_or_else(|e| panic!("{host} {attr}: {e}"));
        }
    }
    set_hosts(r#""watchos":{}"#);
    for (src, attr) in &shape_cases {
        std::fs::write(&source, src).unwrap();
        let msg = contract::compile_path(&source).unwrap_err().to_string();
        check(
            &msg,
            "lower-svg-focus-host",
            &format!("`{attr}` on an SVG element"),
        );
    }
    // Root `svg` focus/blur/tabindex stays admitted on watchOS.
    std::fs::write(&source, &root_case).unwrap();
    contract::compile_path(&source).unwrap_or_else(|e| panic!("watchos root svg: {e}"));
}
