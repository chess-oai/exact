//! @ref LLP 1139 D1, D3, D6, D8 (stage 12 C3) — what a library component
//! writes: its spacing, corners and colours are knobs, never literals
//! (`lower-library-literal`); a control's role is the native control's,
//! with what its platform needs (`lower-library-control`); nothing in a
//! library package reads the host (`lower-library-platform`); a style one
//! component alone applies reads its params (D3); and a library's names are
//! its API (`forma-package-unknown`, `forma-param-short-library`).

use contract::CompileError;
use std::path::{Path, PathBuf};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-librules-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, source).unwrap();
        path
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const DESIGN: &str = "forma lib\n\ntheme\n  lib.pad = 4px\n  lib.ink = #111111\n";

/// The errors of an app whose `app` view uses the library package
/// `@acme/lib`, its entry `index`, its app design `design`.
fn build(name: &str, index: &str, app: &str, design: &str) -> Vec<CompileError> {
    build_as(name, "@acme/lib", "@acme/lib", DESIGN, index, app, design)
}

/// [`build`], the package installed as `installed` under its own name
/// `package`, its design `lib_design`.
fn build_as(
    name: &str,
    installed: &str,
    package: &str,
    lib_design: &str,
    index: &str,
    app: &str,
    design: &str,
) -> Vec<CompileError> {
    let dir = Dir::new(name);
    let at = format!("app/node_modules/{installed}");
    let ns = package.rsplit('/').next().unwrap();
    dir.write(
        &format!("{at}/package.json"),
        &format!(r#"{{"name":"{package}","version":"1.0.0","private":true,"exports":{{".":"./index.contract"}}}}"#),
    );
    dir.write(&format!("{at}/index.contract"), index);
    dir.write(&format!("{at}/{ns}.forma"), lib_design);
    dir.write("app/app.forma", design);
    let path = dir.write("app/app.contract", app);
    let src = std::fs::read_to_string(&path).unwrap();
    match contract::compile_path_source_all(Path::new(&path), &src, false) {
        Ok(_) => Vec::new(),
        Err(all) => all,
    }
}

const APP: &str = "use Card from \"@acme/lib\"\n\ncomponent App\n  view\n    Card()\n";
const PLAIN: &str = "forma app\n";

fn ids<'e>(all: &'e [CompileError], id: &str) -> Vec<&'e CompileError> {
    all.iter().filter(|e| e.id == id).collect()
}

#[test]
fn a_librarys_knobs_are_never_literals() {
    let id = "lower-library-literal";
    let card =
        |rows: &str| format!("component Card\n  view\n    column {rows}\n      text \"a\"\n");
    // Tokens, a role, a base name and zero: knobs.
    let all = build(
        "knobs",
        &card("padding=\"lib.pad\" margin-top=\"space.md\" margin-left=\"auto\" color=\"lib.ink\" background-color=\"transparent\" border-color=\"currentcolor\" border-radius=\"0px\""),
        APP,
        PLAIN,
    );
    assert!(ids(&all, id).is_empty(), "{all:?}");
    for (name, rows) in [
        ("padding", "padding=\"12px\""),
        ("gap", "gap=\"8px\""),
        ("radius", "border-radius=\"6px\""),
        ("colour", "color=\"#ff0000\""),
        ("background", "background-color=\"#ffffff\""),
    ] {
        let all = build(&format!("lit-{name}"), &card(rows), APP, PLAIN);
        assert!(!ids(&all, id).is_empty(), "{name}: {all:?}");
    }
    // A shorthand is judged per longhand, as lowering splits it: `border`'s
    // width and style are no knobs. A named length, and a colour mix over
    // knobs, are knobs.
    let all = build(
        "split",
        &card("padding=\"0 lib.pad\" gap=\"0 lib.pad\" border-radius=\"lib.pad 0\" border=\"1px solid lib.ink\" margin-top=\"-exact-hairline\" background-color=\"color-mix(in srgb, lib.ink 40%, transparent)\""),
        APP,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
    // A grouped calc over a base name, and a nested numeric one, as a
    // param's default.
    for (name, default) in [
        ("calc-group", "calc(space.md * (1 + 2))"),
        ("calc-nested", "calc(space.md * calc(1 + 2))"),
    ] {
        let all = build(
            name,
            &format!("component Card\n  params\n    pad: length = \"{default}\"\n  view\n    column padding=\"param.pad\"\n      text \"a\"\n"),
            APP,
            PLAIN,
        );
        assert!(all.is_empty(), "{name}: {all:?}");
    }
    for (name, rows, said) in [
        ("percent", "padding=\"calc(50%)\"", "calc(50%)"),
        ("percent-beside", "padding=\"calc(100% - lib.pad)\"", "100%"),
        ("side", "padding=\"0 12px\"", "12px"),
        ("border", "border=\"1px solid #ff0000\"", "#ff0000"),
        (
            "mix",
            "background-color=\"color-mix(in srgb, lib.ink 40%, white)\"",
            "color-mix",
        ),
        ("negative", "margin-top=-12", "-12"),
    ] {
        let all = build(&format!("lit-{name}"), &card(rows), APP, PLAIN);
        assert!(
            ids(&all, id).iter().any(|e| e.message.contains(said)),
            "{name}: {all:?}"
        );
    }
    // A class's row, and a param's default.
    let all = build(
        "lit-class",
        &(card("class=Loud") + "\nstyle Loud\n  background-color = \"#ff0000\"\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("style Loud")),
        "{all:?}"
    );
    // Every kind's default: a duration's too, a token's name passing.
    let all = build(
        "lit-duration",
        "component Card\n  params\n    fade: duration = \"200ms\"\n  view\n    column transition-duration=\"param.fade\"\n      text \"a\"\n",
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("param `fade`")),
        "{all:?}"
    );
    let all = build(
        "lit-param",
        "component Card\n  params\n    pad: length = \"10px\"\n  view\n    column padding=\"param.pad\"\n      text \"a\"\n",
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("param `pad`")),
        "{all:?}"
    );
}

#[test]
fn a_controls_role_is_the_native_controls() {
    let id = "lower-library-control";
    let card = |body: &str| {
        format!("component Card\n  state on = false\n  state v = \"\"\n  view\n    column\n{body}")
    };
    for (name, body, said) in [
        (
            "role",
            "      view role=\"switch\"\n",
            "drawn as `role=\"switch\"`",
        ),
        (
            "checked",
            "      input type=\"checkbox\" aria-label=\"On\"\n",
            "`checked`",
        ),
        (
            "label",
            "      input type=\"checkbox\" checked=on\n",
            "`aria-label` or `aria-labelledby`",
        ),
        (
            "range",
            "      input type=\"range\" value=v aria-label=\"R\"\n",
            "`min`",
        ),
        ("textarea", "      textarea aria-label=\"T\"\n", "`value`"),
        ("progress", "      progress\n", "`aria-label`"),
        // An empty name is left out, and a blank one names nothing
        (
            "empty-label",
            "      input type=\"checkbox\" checked=on aria-label=\"\"\n",
            "`aria-label` or `aria-labelledby`",
        ),
        (
            "blank-choice-label",
            "      input type=\"checkbox\" checked=on aria-label=(on ? \"\" : \" \")\n",
            "`aria-label` or `aria-labelledby`",
        ),
        (
            "empty-labelledby",
            "      textarea value=v aria-labelledby=`${\"\"}`\n",
            "`aria-label`, `aria-labelledby` or `placeholder`",
        ),
        (
            "match-some-empty-label",
            "      input type=\"checkbox\" checked=on aria-label=(match some(\"\") { case some(x) => x, case none => \"\" })\n",
            "`aria-label` or `aria-labelledby`",
        ),
        (
            "match-some-blank-template",
            "      input type=\"checkbox\" checked=on aria-label=(match some(\" \") { case some(x) => `${x}`, case none => \"\" })\n",
            "`aria-label` or `aria-labelledby`",
        ),
    ] {
        let all = build(&format!("ctl-{name}"), &card(body), APP, PLAIN);
        assert!(
            ids(&all, id).iter().any(|e| e.message.contains(said)),
            "{name}: {all:?}"
        );
    }
    // `aria-labelledby` names a checkbox (Contract has no `label`);
    // `type` is any case; a file input needs nothing of the table. The
    // whole build passes.
    let all = build(
        "ctl-ok",
        &card("      text \"On\" id=\"on-label\"\n      input type=\"CHECKBOX\" checked=on aria-labelledby=\"on-label\"\n      input type=\"checkbox\" checked=on aria-label=v\n      input type=\"checkbox\" checked=on aria-label=(on ? \"On\" : \"\")\n      input type=\"checkbox\" checked=on aria-label=(match some(\"On\") { case some(x) => x, case none => \"\" })\n      input type=\"file\" aria-label=\"Upload\"\n"),
        APP,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
    // Each type a choice may be is held to its row.
    let all = build(
        "ctl-type-choice",
        &card("      input type=(on ? \"checkbox\" : \"text\") checked=on aria-label=\"x\"\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id).iter().any(|e| e.message.contains("`value`")),
        "{all:?}"
    );
    let all = build(
        "ctl-type-both",
        &card("      input type=(on ? \"checkbox\" : \"radio\") checked=on aria-label=\"x\"\n"),
        APP,
        PLAIN,
    );
    assert!(ids(&all, id).is_empty(), "{all:?}");
    // A role a template writes, or a choice may take, is checked as one
    // written.
    let all = build(
        "ctl-template",
        &card("      view role=`checkbox`\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id).iter().any(|e| e.message.contains("drawn as")),
        "{all:?}"
    );
    let all = build(
        "ctl-choice",
        &card("      view role=(on ? \"checkbox\" : \"radio\")\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id).iter().any(|e| e.message.contains("drawn as")),
        "{all:?}"
    );
    // A determinate progress shows `value` of `max`.
    let all = build(
        "ctl-max",
        &card("      progress value=0.5 aria-label=\"P\"\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id).iter().any(|e| e.message.contains("`max`")),
        "{all:?}"
    );
    // A button with a control's role is judged where lowering decides how
    // it draws: native, it passes; a bare box, it is refused.
    let all = build(
        "ctl-button",
        &card("      button \"A\" role=\"radio\"\n"),
        APP,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
    let all = build(
        "ctl-bare",
        &card("      button \"A\" role=\"radio\" background-color=\"lib.ink\"\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id).iter().any(|e| e.message.contains("bare box")),
        "{all:?}"
    );
}

#[test]
fn a_library_package_never_reads_the_host() {
    let id = "lower-library-platform";
    let all = build(
        "host",
        "shape Delivery\n  stream: string\n\ncomponent Card\n  resource delivery = exactDelivery() as shape Delivery\n  view\n    text delivery.stream\n",
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("exactDelivery")),
        "{all:?}"
    );
    let all = build(
        "display",
        "shape Viewport\n  displayMode: string\n  pointer: string\n\ncomponent Card\n  resource vp = exactViewport() as shape Viewport\n  view\n    text vp.displayMode\n",
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // Read through an alias, or in an action.
    let viewport = "shape Viewport\n  displayMode: string\n  pointer: string\n\ncomponent Card\n  resource vp = exactViewport() as shape Viewport\n";
    for (name, body) in [
        ("alias", "  derive v = vp\n  derive m = v.displayMode\n  view\n    text m\n"),
        ("action", "  state m = \"\"\n  action read\n    m = vp.displayMode\n  view\n    button \"r\" press=read\n"),
    ] {
        let all = build(&format!("display-{name}"), &format!("{viewport}{body}"), APP, PLAIN);
        assert!(
            ids(&all, id)
                .iter()
                .any(|e| e.message.contains("displayMode")),
            "{name}: {all:?}"
        );
    }
    // A `fn` the viewport is passed to, and a `provide` a child injects.
    for (name, src) in [
        ("fn", format!("{viewport}  view\n    text mode(vp)\n\nfn mode(v: Viewport): string = v.displayMode\n")),
        ("inject", format!("{viewport}  provide\n    view = vp\n  view\n    Mode()\n\ncomponent Mode\n  inject\n    view: Viewport\n  view\n    text view.displayMode\n")),
    ] {
        let all = build(&format!("display-{name}"), &src, APP, PLAIN);
        assert!(
            ids(&all, id)
                .iter()
                .any(|e| e.message.contains("displayMode")),
            "{name}: {all:?}"
        );
    }
    // A `provide` line is judged as written: an inject of another shape
    // that only an unused helper's line reaches.
    let helper = "shape Host\n  displayMode: string\n\nshape Preview\n  displayMode: string\n\ncomponent Card\n  view\n    text \"card\"\n\ncomponent Helper\n  resource h = exactViewport() as shape Host\n  provide\n    view = h\n  view\n    Reader()\n\ncomponent Reader\n  inject\n    view: Preview\n  view\n    text view.displayMode\n";
    let all = build("display-helper", helper, APP, PLAIN);
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // Through a `fn` that passes it on or returns it, and an action's
    // parameter.
    for (name, src) in [
        ("relay", format!("{viewport}  view\n    text relay(vp)\n\nfn mode(v: Viewport): string = v.displayMode\n\nfn relay(v: Viewport): string = mode(v)\n")),
        ("same", format!("{viewport}  view\n    text same(vp).displayMode\n\nfn same(v: Viewport): Viewport = v\n")),
        ("param", format!("{viewport}  state m = \"\"\n  action show(v: Viewport)\n    m = v.displayMode\n  view\n    button \"r\" press=show(vp)\n")),
    ] {
        let all = build(&format!("display-{name}"), &src, APP, PLAIN);
        assert!(
            ids(&all, id)
                .iter()
                .any(|e| e.message.contains("displayMode")),
            "{name}: {all:?}"
        );
    }
    // A `match`'s binding of it.
    let all = build(
        "display-match",
        &format!("{viewport}  view\n    text (match some(vp) {{ case some(x) => x.displayMode, case none => \"\" }})\n"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // A `let` is its own scope's: `v` the viewport in one action is not
    // `v` in another. A nearer provider of another value hides the root's.
    let scoped = format!("shape Item\n  displayMode: string\n\n{viewport}  props\n    item: Item\n  state m = \"\"\n  action a\n    let v = vp\n    m = v.pointer\n  action b\n    let v = item\n    m = v.displayMode\n  view\n    button \"a\" press=a\n    button \"b\" press=b\n");
    let app = "use Card, Item from \"@acme/lib\"\n\ncomponent App\n  view\n    Card(item=Item(displayMode=\"x\"))\n";
    let all = build("display-scoped", &scoped, app, PLAIN);
    assert!(ids(&all, id).is_empty(), "{all:?}");
    let nearer = format!("{viewport}  provide\n    view = vp\n  view\n    Middle(alt=Viewport(displayMode=\"a\", pointer=\"b\"))\n\ncomponent Middle\n  props\n    alt: Viewport\n  provide\n    view = alt\n  view\n    Mode()\n\ncomponent Mode\n  inject\n    view: Viewport\n  view\n    text view.displayMode\n");
    let all = build("display-nearer", &nearer, APP, PLAIN);
    assert!(ids(&all, id).is_empty(), "{all:?}");
    // Without the nearer one, the root's reaches it.
    let far = nearer.replace("  provide\n    view = alt\n", "");
    let all = build("display-far", &far, APP, PLAIN);
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // A slot's fill keeps its writer's providers: a slot providing another
    // value doesn't hide the writer's viewport.
    let fill = format!("{viewport}  provide\n    view = vp\n  view\n    Frame(alt=Viewport(displayMode=\"a\", pointer=\"b\"))\n      Mode()\n\ncomponent Frame\n  slot\n  props\n    alt: Viewport\n  provide\n    view = alt\n  view\n    children\n\ncomponent Mode\n  inject\n    view: Viewport\n  view\n    text view.displayMode\n");
    let all = build("display-fill", &fill, APP, PLAIN);
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // A relay of any depth.
    // Each `fn` passes it to the one before: a summary a pass deeper each
    // time, past any fixed count of passes.
    let mut fns = String::from("fn r0(v: Viewport): string = v.displayMode\n");
    for i in 1..20 {
        fns += &format!("\nfn r{i}(v: Viewport): string = r{}(v)\n", i - 1);
    }
    let all = build(
        "display-deep",
        &format!("{viewport}  view\n    text r19(vp)\n\n{fns}"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, id)
            .iter()
            .any(|e| e.message.contains("displayMode")),
        "{all:?}"
    );
    // The scoped `let`s, with `b` reading the viewport's: refused.
    let all = build(
        "display-scoped-bad",
        &scoped.replace("let v = item", "let v = vp"),
        app,
        PLAIN,
    );
    assert!(!ids(&all, id).is_empty(), "{all:?}");
    // A prop's `displayMode` is the app's data.
    let all = build(
        "display-prop",
        "shape Item\n  displayMode: string\n\ncomponent Card\n  props\n    item: Item\n  view\n    text item.displayMode\n",
        "use Card, Item from \"@acme/lib\"\n\ncomponent App\n  view\n    Card(item=Item(displayMode=\"compact\"))\n",
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
    // A capability is no platform.
    let all = build(
        "pointer",
        "shape Viewport\n  pointer: string\n\ncomponent Card\n  resource vp = exactViewport() as shape Viewport\n  view\n    text vp.pointer\n",
        APP,
        PLAIN,
    );
    assert!(ids(&all, id).is_empty(), "{all:?}");
}

#[test]
fn a_style_one_component_alone_applies_reads_its_params() {
    let card = "component Card\n  props\n    tone: enum<\"plain\", \"quiet\">\n  params\n    fill: color = \"lib.ink\"  control=\"color\"\n    quiet: color = \"-exact-secondary-background\"  control=\"color\"\n  view\n    column class=(tone == \"quiet\" ? Quiet : Plain)\n      text \"a\"\n\nstyle Plain\n  background-color = \"param.fill\"\n\nstyle Quiet\n  background-color = \"param.quiet\"\n";
    let app = "use Card from \"@acme/lib\"\n\ncomponent App\n  view\n    Card(tone=\"plain\")\n";
    let all = build("owned", card, app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    // A second component applying it: no one's params.
    let shared =
        card.to_string() + "\ncomponent Other\n  view\n    column class=Plain\n      text \"b\"\n";
    let all = build("shared", &shared, app, PLAIN);
    assert!(!ids(&all, "forma-param-scope").is_empty(), "{all:?}");
    // A param its component doesn't declare.
    let unknown = card.replace("param.quiet", "param.dim");
    let all = build("unknown", &unknown, app, PLAIN);
    assert!(!ids(&all, "forma-param-unknown").is_empty(), "{all:?}");
}

#[test]
fn a_librarys_names_are_its_api() {
    let card = "component Card\n  params\n    pad: length = \"lib.pad\"\n  view\n    column padding=\"param.pad\"\n      text \"a\"\n";
    // The app setting a name the package defines: its override.
    let all = build(
        "override",
        card,
        APP,
        "forma app\n\ntheme\n  lib.pad = 8px\n",
    );
    assert!(all.is_empty(), "{all:?}");
    // One it doesn't define.
    let all = build(
        "unknown-token",
        card,
        APP,
        "forma app\n\ntheme\n  lib.gap = 8px\n",
    );
    assert!(!ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // A param line under the package with no such param.
    let all = build(
        "unknown-param",
        card,
        APP,
        "forma app\n\nparams\n  @acme/lib/index.contract#Card.gap = 8px\n",
    );
    assert!(!ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // A library param by its short name.
    let all = build(
        "short",
        card,
        APP,
        "forma app\n\nparams\n  Card.pad = 8px\n",
    );
    assert!(
        ids(&all, "forma-param-short-library")
            .iter()
            .any(|e| e.message.contains("@acme/lib/index.contract#Card.pad")),
        "{all:?}"
    );
    // A short name naming no param of a library component: an error, never
    // the warning a rename would fall back to.
    let all = build(
        "short-gone",
        card,
        APP,
        "forma app\n\nparams\n  Card.gap = 8px\n",
    );
    assert!(
        !ids(&all, "forma-param-short-library").is_empty(),
        "{all:?}"
    );
    assert!(ids(&all, "forma-param-unknown").is_empty(), "{all:?}");
    // A family name in quotes and an SVG fragment name no token; a
    // template no value fills is read as a string is.
    let ok = card.replace(
        "padding=\"param.pad\"",
        "padding=\"param.pad\" font-family=\"'lib.custom', system-ui\"",
    );
    let all = build("row-quoted", &ok, APP, PLAIN);
    assert!(ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    let all = build(
        "row-template",
        &card.replace(
            "padding=\"param.pad\"",
            "padding=\"param.pad\" margin-top=`lib.gone`",
        ),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, "forma-package-unknown")
            .iter()
            .any(|e| e.message.contains("lib.gone")),
        "{all:?}"
    );
    // A choice's condition is no row value, and a name a hole completes
    // (`lib.${tone}`) is the hole's.
    let all = build(
        "row-cond",
        &card.replace("  view\n", "  state tone = \"ink\"\n  view\n").replace("padding=\"param.pad\"", "padding=\"param.pad\" margin-top=(tone == \"lib.primary\" ? \"space.md\" : \"space.sm\") color=`lib.${tone}`"),
        APP,
        PLAIN,
    );
    assert!(ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // A choice inside a concatenation is spelled out.
    let all = build(
        "row-concat",
        &card
            .replace("  view\n", "  state on = false\n  view\n")
            .replace(
                "padding=\"param.pad\"",
                "padding=\"param.pad\" color=(\"\" + (on ? \"lib.gone\" : \"lib.ink\"))",
            ),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, "forma-package-unknown")
            .iter()
            .any(|e| e.message.contains("lib.gone")),
        "{all:?}"
    );
    // Fragments a `+` glues are no names of their own.
    let all = build(
        "row-glued",
        &card
            .replace("  view\n", "  state on = false\n  view\n")
            .replace(
            "padding=\"param.pad\"",
            "padding=\"param.pad\" color=((on ? \"lib.\" : \"\") + (on ? \"ink\" : \"lib.ink\"))",
        ),
        APP,
        PLAIN,
    );
    assert!(ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // An empty side passes on its neighbour's glue; a quote opened in one
    // side closes in another.
    let all = build(
        "row-empty-quote",
        &card.replace("  view\n", "  state on = false\n  view\n").replace("padding=\"param.pad\"", "padding=\"param.pad\" color=((\"lib.in\" + \"\") + \"k\") font-family=(\"'\" + (on ? \"lib.custom\" : \"lib.other\") + \"', system-ui\") -exact-tint-color=((on ? \"'\" : \"\") + (on ? \"Family'\" : \"'lib.custom'\"))"),
        APP,
        PLAIN,
    );
    assert!(ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // A template's text around its holes is read too.
    let all = build(
        "row-hole",
        &card.replace("  view\n", "  state share = 40\n  view\n").replace("padding=\"param.pad\"", "padding=\"param.pad\" background-color=`color-mix(in srgb, lib.gone ${share}%, transparent)`"),
        APP,
        PLAIN,
    );
    assert!(
        ids(&all, "forma-package-unknown")
            .iter()
            .any(|e| e.message.contains("lib.gone")),
        "{all:?}"
    );
    // A Contract row naming a name the package doesn't define.
    let row = card.replace(
        "padding=\"param.pad\"",
        "padding=\"param.pad\" margin-top=\"lib.gap\"",
    );
    let all = build("unknown-row", &row, APP, PLAIN);
    assert!(
        ids(&all, "forma-package-unknown")
            .iter()
            .any(|e| e.message.contains("lib.gap")),
        "{all:?}"
    );
    // Its icons are names it defines too (LLP 1121 stage 13): the app's
    // icon overriding one builds, one under its namespace it lacks is
    // refused.
    let icons = format!("{DESIGN}\nicons\n  lib.star = icon(sf \"star\")\n");
    let drawn = card.replace("      text \"a\"\n", "      image \"symbol:lib.star\"\n");
    for (name, app_icons, refused) in [
        ("icon-override", "lib.star", false),
        ("icon-unknown", "lib.gone", true),
    ] {
        let design = format!("forma app\n\nicons\n  {app_icons} = icon(sf \"heart\")\n");
        let all = build_as(name, "@acme/lib", "@acme/lib", &icons, &drawn, APP, &design);
        let unknown = ids(&all, "forma-package-unknown");
        assert_eq!(!unknown.is_empty(), refused, "{name}: {all:?}");
        assert!(
            unknown.iter().all(|e| e.message.contains("lib.gone")),
            "{all:?}"
        );
    }
}

#[test]
fn a_package_is_its_own_name_and_base_names_are_no_packages() {
    // Installed under another name: the checks read the package's own.
    let alias = "use Card from \"books\"\n\ncomponent App\n  view\n    Card()\n";
    let card = "component Card\n  view\n    column padding=\"12px\"\n      text \"a\"\n";
    let all = build_as(
        "alias",
        "books",
        "@acme/lib",
        DESIGN,
        card,
        alias,
        "forma app\n\ntheme\n  lib.gap = 8px\n",
    );
    assert!(!ids(&all, "lower-library-literal").is_empty(), "{all:?}");
    assert!(!ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
    // A package named `space`: `space.md` stays the app's base override.
    let space = "use Card from \"@acme/space\"\n\ncomponent App\n  view\n    Card()\n";
    let card = "component Card\n  view\n    column padding=\"space.pad\"\n      text \"a\"\n";
    let all = build_as(
        "space",
        "@acme/space",
        "@acme/space",
        "forma space\n\ntheme\n  space.pad = 4px\n",
        card,
        space,
        "forma app\n\ntheme\n  space.md = 20px\n",
    );
    assert!(ids(&all, "forma-package-unknown").is_empty(), "{all:?}");
}

/// A library view's buttons stand in for platform controls (LLP 1139 D9's
/// condition (b), theme2 2026-10-22 04:40): each is named, and one whose
/// look reads a state (`selected`, `pressed`, …) says it aloud, through an
/// `aria-*` state or a label that reads it; a presentational bool (a size,
/// an ink) needs nothing.
#[test]
fn a_library_button_is_named_and_says_the_state_its_look_shows() {
    let id = "lower-library-control";
    let card = |body: &str| {
        format!("component Card\n  props\n    selected: bool\n    small: bool\n    go: action\n  derive lit = selected\n  derive spoken = (selected ? \"Selected\" : \"Select\")\n  derive fade = (selected ? 1 : 0.5)\n  derive fade2 = (lit ? 1 : 0.5)\n  view\n    column\n{body}")
    };
    let app = "use Card from \"@acme/lib\"\n\ncomponent App\n  action go\n  view\n    Card(selected=true, small=false, go=go)\n";
    for (name, body, said) in [
        (
            "unnamed",
            "      button press=go\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "unnamed-role",
            "      row role=\"button\" press=go\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "unsaid",
            "      button press=go aria-label=\"Home\" opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n",
            "doesn't say aloud: its look reads `selected`",
        ),
        (
            "empty-label",
            "      button press=go aria-label=\"\"\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "empty-labelledby",
            "      button press=go aria-labelledby=\"\"\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "blank-choice-label",
            "      button press=go aria-label=(selected ? \"\" : \" \")\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "empty-labelledby-unsaid",
            "      button press=go aria-labelledby=`${\"\"}` opacity=(selected ? 1 : 0.5)\n        text \"Home\"\n",
            "doesn't say aloud",
        ),
        (
            "match-some-empty-button-label",
            "      button press=go aria-label=(match some(\"\") { case some(x) => x, case none => \"\" })\n        box width=4 height=4\n",
            "without a name",
        ),
        (
            "match-some-empty-labelledby-unsaid",
            "      button press=go aria-labelledby=(match some(\"\") { case some(x) => x, case none => \"\" }) opacity=(selected ? 1 : 0.5)\n        text \"Home\"\n",
            "doesn't say aloud",
        ),
        (
            "hidden-text",
            "      button press=go\n        text \"Go\" aria-hidden=true\n",
            "without a name",
        ),
        (
            "hidden-text-some-true",
            "      button press=go\n        text \"Go\" aria-hidden=some(true)\n",
            "without a name",
        ),
        (
            "one-arm",
            "      button press=go\n        if small\n          text \"Go\"\n",
            "without a name",
        ),
        (
            "derived-look",
            "      button press=go aria-label=\"Home\" opacity=(lit ? 1 : 0.5)\n        box width=4 height=4\n",
            "its look reads `selected`",
        ),
        (
            "derived-fade",
            "      button press=go aria-label=\"Home\" opacity=fade\n        box width=4 height=4\n",
            "its look reads `selected`",
        ),
        (
            "derive-under-binding",
            "      for selected in [\"a\"] key = selected\n        button press=go aria-label=\"Row\" opacity=(lit ? 1 : 0.5)\n          box width=4 height=4\n",
            "its look reads `selected`",
        ),
        (
            "text-one-arm",
            "      button press=go opacity=(selected ? 1 : 0.5)\n        if small\n          text (selected ? \"On\" : \"Off\")\n        else\n          text \"Home\"\n",
            "doesn't say aloud",
        ),
        (
            "label-wins",
            "      button press=go aria-label=\"Home\" opacity=(selected ? 1 : 0.5)\n        text (selected ? \"On\" : \"Off\")\n",
            "doesn't say aloud",
        ),
        (
            "hidden-text-says",
            "      button press=go opacity=(selected ? 1 : 0.5)\n        text \"Home\"\n        text (selected ? \"On\" : \"Off\") aria-hidden=true\n",
            "doesn't say aloud",
        ),
        (
            "hidden-text-says-some-true",
            "      button press=go opacity=(selected ? 1 : 0.5)\n        text \"Home\"\n        text (selected ? \"On\" : \"Off\") aria-hidden=some(true)\n",
            "doesn't say aloud",
        ),
        (
            "labelledby-wins",
            "      text \"Home\" id=\"home-name\"\n      button press=go aria-labelledby=\"home-name\" aria-label=(selected ? \"On\" : \"Off\") opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n",
            "doesn't say aloud",
        ),
        (
            "derive-met-twice",
            "      button press=go aria-label=\"Home\" opacity=([lit].length * fade2)\n        box width=4 height=4\n",
            "its look reads `selected`",
        ),
        (
            "label-own-binding",
            "      for selected in [\"row\"] key = selected\n        text selected id=\"bound-name\"\n        button press=go aria-labelledby=\"bound-name\" opacity=fade\n          box width=4 height=4\n",
            "doesn't say aloud",
        ),
        (
            "unsaid-inside",
            "      button press=go aria-label=\"Home\"\n        box width=4 height=4 opacity=(selected ? 1 : 0.5)\n",
            "doesn't say aloud",
        ),
    ] {
        let all = build(&format!("btn-{name}"), &card(body), app, PLAIN);
        assert!(
            ids(&all, id).iter().any(|e| e.message.contains(said)),
            "{name}: {all:?}"
        );
    }
    // Said by aria-selected, by a label that reads it, a text names a
    // button, and a presentational bool needs nothing: the build passes.
    let all = build(
        "btn-ok",
        &card("      button press=go aria-label=\"Home\" aria-selected=selected opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      button press=go aria-label=(selected ? \"Undo\" : \"Do\") opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      button press=go\n        text \"Go\"\n      button press=go aria-label=\"Back\" opacity=(small ? 0.5 : 1)\n        box width=4 height=4\n      button press=go aria-label=spoken opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      button press=go aria-label=\"\" opacity=(selected ? 1 : 0.5)\n        text (selected ? \"On\" : \"Off\")\n      text (selected ? \"Mine\" : \"Theirs\") id=\"state-name\"\n      button press=go aria-labelledby=\"state-name\" opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      button press=go aria-labelledby=\"\" aria-label=spoken opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      for selected in [\"row\"] key = selected\n        button press=go aria-labelledby=\"state-name\" opacity=fade\n          box width=4 height=4\n      if small\n        text (selected ? \"A\" : \"B\") id=\"twice\"\n      else\n        text \"C\" id=\"twice\"\n      button press=go aria-labelledby=\"twice\" opacity=(selected ? 1 : 0.5)\n        box width=4 height=4\n      for selected in [\"a\"] key = selected\n        button press=go aria-label=\"Row\" opacity=(selected == \"a\" ? 1 : 0.5)\n          box width=4 height=4\n"),
        app,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
    // Named by its caller's content (the slot) or a used component's text,
    // a state said by its own text, and an id that reads a state (no look):
    // the build passes (reload1's review).
    let all = build(
        "btn-ok-more",
        "component Label\n  props\n    text: string\n  view\n    text text\n\ncomponent Card\n  props\n    selected: bool\n    go: action\n  slot\n  view\n    column\n      button press=go\n        children\n      button press=go\n        Label(text=\"Go\")\n      button press=go opacity=(selected ? 1 : 0.5)\n        text (selected ? \"Unfollow\" : \"Follow\")\n      button press=go aria-label=\"Home\" id=(selected ? \"on\" : \"off\")\n        box width=4 height=4\n",
        "use Card from \"@acme/lib\"\n\ncomponent App\n  action go\n  view\n    Card(selected=true, go=go)\n      text \"x\"\n",
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
}

/// The errors of app `app` over `@acme/lib`, its `package.json` `exports`
/// `exports` and its files `files`.
fn build_files(name: &str, exports: &str, files: &[(&str, &str)], app: &str) -> Vec<CompileError> {
    build_packages(name, &[("lib", exports, files)], app)
}

/// A package `@acme/<package>`, its `package.json` `exports` and its files.
type Package<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

/// The errors of app `app` over packages `packages`.
fn build_packages(name: &str, packages: &[Package], app: &str) -> Vec<CompileError> {
    let dir = Dir::new(name);
    for (package, exports, files) in packages {
        let at = format!("app/node_modules/@acme/{package}");
        dir.write(
            &format!("{at}/package.json"),
            &format!(r#"{{"name":"@acme/{package}","version":"1.0.0","private":true,"exports":{exports}}}"#),
        );
        let design = DESIGN.replace("lib", package);
        dir.write(&format!("{at}/{package}.forma"), &design);
        for (file, source) in *files {
            dir.write(&format!("{at}/{file}"), source);
        }
    }
    dir.write("app/app.forma", PLAIN);
    let path = dir.write("app/app.contract", app);
    let src = std::fs::read_to_string(&path).unwrap();
    match contract::compile_path_source_all(&path, &src, false) {
        Ok(_) => Vec::new(),
        Err(all) => all,
    }
}

#[test]
fn a_library_groups_slot_hands_its_selection_to_the_parts_its_caller_writes() {
    use crate::source::{boxed, NoData};
    use exact_kernel::{Kernel, PropId};
    use exact_runner::{Event, Runner};

    let dir = Dir::new("slot-toggle");
    let at = "app/node_modules/@acme/lib";
    dir.write(
        &format!("{at}/package.json"),
        r#"{"name":"@acme/lib","version":"1.0.0","private":true,"exports":{".":"./index.contract"}}"#,
    );
    dir.write(&format!("{at}/lib.forma"), DESIGN);
    dir.write(
        &format!("{at}/index.contract"),
        "component ToggleGroup\n  props\n    label: string\n    initial: string\n  state current = initial\n  action select(v: string)\n    current = v\n  slot\n    groupValue = current\n    groupSelect = select\n  view\n    row role=\"group\" aria-label=label gap=\"lib.pad\"\n      children\n\ncomponent ToggleItem\n  props\n    value: string\n    label: string\n    tag: string\n  inject\n    groupValue: string\n    groupSelect: action\n  derive on = groupValue == value\n  view\n    button label testId=tag aria-pressed=on press=groupSelect(value)\n",
    );
    dir.write("app/app.forma", PLAIN);
    let app = dir.write(
        "app/app.contract",
        "use ToggleGroup, ToggleItem from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      ToggleGroup(label=\"Formatting\", initial=\"bold\")\n        ToggleItem(value=\"bold\", label=\"Bold\", tag=\"bold\")\n        ToggleItem(value=\"italic\", label=\"Italic\", tag=\"italic\")\n      ToggleGroup(label=\"Alignment\", initial=\"left\")\n        ToggleItem(value=\"left\", label=\"Left\", tag=\"left\")\n        ToggleItem(value=\"right\", label=\"Right\", tag=\"right\")\n",
    );
    let plan = contract::compile_path(&app).unwrap();
    let mut r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let pressed = |r: &Runner<_>| {
        ["bold", "italic", "left", "right"].map(|id| {
            let k = r.kernel();
            let node = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
            node.props.str(PropId::AccessibilityPressed) == Some("true")
        })
    };
    let press = |r: &mut Runner<_>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let node = r.kernel().node_by_key(key).unwrap().id;
        r.dispatch(node, Event::Press).unwrap();
    };
    assert_eq!(pressed(&r), [true, false, true, false]);
    // A press selects in its own group only.
    press(&mut r, "italic");
    assert_eq!(pressed(&r), [false, true, true, false]);
    press(&mut r, "right");
    assert_eq!(pressed(&r), [false, true, false, true]);

    // A helper the package doesn't export lists one too, and a capability
    // of the viewport is no platform.
    let all = build_files(
        "slot-helper",
        r#"{".":"./index.contract"}"#,
        &[
            ("index.contract", "use Inner from \"./parts.contract\"\n\ncomponent Card\n  view\n    Inner()\n      Read()\n\ncomponent Read\n  inject\n    innerValue: string\n  view\n    text innerValue\n"),
            ("parts.contract", "component Inner\n  state current = \"a\"\n  slot\n    innerValue = current\n  view\n    column\n      children\n"),
        ],
        APP,
    );
    assert!(all.is_empty(), "{all:?}");
    let all = build(
        "slot-pointer",
        "shape Viewport\n  pointer: string\n\ncomponent Group\n  resource vp = exactViewport() as shape Viewport\n  slot\n    view = vp\n  view\n    column\n      children\n\ncomponent Part\n  inject\n    view: Viewport\n  view\n    text view.pointer\n",
        "use Group, Part from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Part()\n",
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");
}

#[test]
fn a_library_slot_hands_on_no_host() {
    let refused = |all: &[CompileError]| {
        ids(all, "lower-library-platform")
            .iter()
            .any(|e| e.message.contains("displayMode"))
    };
    let shape = "shape Viewport\n  displayMode: string\n  pointer: string\n\n";
    let group = "component Group\n  resource vp = exactViewport() as shape Viewport\n  slot\n    view = vp\n  view\n    column\n      children\n";
    let mode = "component Mode\n  inject\n    view: Viewport\n  view\n    text view.displayMode\n";
    let app =
        "use Group, Mode from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Mode()\n";
    // Read on the line; the viewport listed, through a derive, or bound to
    // an action the line names; passed on by a second group's slot; passed
    // by a part to an action a line names, as is, curried, through a derive,
    // through a second group's slot, or forwarded by a `provide`; bound on
    // a slot line to an action a `provide` line hands the group; and passed
    // to an action only `provide` lines hand, in a package with no `slot`
    // line.
    let show = |params: &str, value: &str, line: &str| {
        format!("{shape}component Group\n  resource vp = exactViewport() as shape Viewport\n  state m = \"\"\n  action show({params})\n    m = v.displayMode\n  slot\n    data = vp\n    {line} = {value}\n  view\n    column\n      children\n\n")
    };
    let caller = "component Mode\n  inject\n    data: Viewport\n    pick: action\n  view\n    button \"Show\" press=pick(data)\n";
    let relay = "component Inner\n  inject\n    outer: action\n  slot\n    pick = outer\n  view\n    column\n      children\n\n";
    let relayed = "use Group, Inner, Mode from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Inner()\n        Mode()\n";
    let forward = "component Wrapper\n  inject\n    pick: action\n  provide\n    run = pick\n  view\n    Mode()\n\n";
    let forwarded = "use Group, Wrapper from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Wrapper()\n";
    let bound = "component Card\n  state m = \"\"\n  action show(v: Viewport)\n    m = v.displayMode\n  provide\n    run = show\n  view\n    Inner()\n      Press()\n\ncomponent Inner\n  resource vp = exactViewport() as shape Viewport\n  inject\n    run: action\n  slot\n    pick = run(vp)\n  view\n    column\n      children\n\ncomponent Press\n  inject\n    pick: action\n  view\n    button \"Do\" press=pick\n";
    let provided = "component Card\n  state m = \"\"\n  action record(v: Viewport)\n    m = v.displayMode\n  provide\n    outer = record\n  view\n    Part()\n\ncomponent Part\n  resource vp = exactViewport() as shape Viewport\n  inject\n    outer: action\n  view\n    button \"Do\" press=outer(vp)\n";
    let card = "use Card from \"@acme/lib\"\n\ncomponent App\n  view\n    Card()\n";
    for (name, index, app) in [
        ("slot-read", format!("{shape}component Group\n  resource vp = exactViewport() as shape Viewport\n  slot\n    view = vp.displayMode\n  view\n    column\n      children\n\ncomponent Mode\n  inject\n    view: string\n  view\n    text view\n"), app),
        ("slot-whole", format!("{shape}{group}\n{mode}"), app),
        ("slot-derive", format!("{shape}{}\n{mode}", group.replace("  slot\n    view = vp\n", "  derive alias = vp\n  slot\n    view = alias\n")), app),
        ("slot-action", format!("{shape}component Group\n  resource vp = exactViewport() as shape Viewport\n  state m = \"\"\n  action show(v: Viewport)\n    m = v.displayMode\n  slot\n    view = show(vp)\n  view\n    column\n      children\n\ncomponent Mode\n  inject\n    view: action\n  view\n    button \"Show\" press=view\n"), app),
        ("slot-second", format!("{shape}{}\ncomponent Inner\n  inject\n    outer: Viewport\n  slot\n    view = outer\n  view\n    column\n      children\n\n{mode}", group.replace("view = vp", "outer = vp")), relayed),
        ("slot-call", format!("{}{caller}", show("v: Viewport", "show", "pick")), app),
        ("slot-curried", format!("{}{caller}", show("label: string, v: Viewport", "show(\"mode\")", "pick")), app),
        ("slot-call-second", format!("{}{relay}{caller}", show("v: Viewport", "show", "outer")), relayed),
        ("slot-call-derive", format!("{}{caller}", show("v: Viewport", "callback", "pick").replace("  slot\n", "  derive callback = show\n  slot\n")), app),
        ("slot-call-forwarded", format!("{}{forward}{}", show("v: Viewport", "show", "pick"), caller.replace("pick", "run")), forwarded),
        ("slot-call-bound", format!("{shape}{bound}"), card),
        ("provide-call", format!("{shape}{provided}"), card),
    ] {
        let all = build(name, &index, app, PLAIN);
        assert!(refused(&all), "{name}: {all:?}");
    }
    // Said beside a type refusal, as a read through a `provide` line is.
    let beside = mode.replace(
        "    text view.displayMode\n",
        "    text view.displayMode\n    text notKnown\n",
    );
    let all = build(
        "slot-beside-type-error",
        &format!("{shape}{group}\n{beside}"),
        app,
        PLAIN,
    );
    assert!(refused(&all), "{all:?}");
    assert_eq!(ids(&all, "type-unknown-name").len(), 1, "{all:?}");

    // A part its package doesn't export (a `use` in the entry would): under
    // a component its caller writes in the fill, in a fill the package writes
    // itself, and one an `exports` subpath reaches, which the app writes.
    let entry = r#"{".":"./index.contract"}"#;
    let parts = format!("{shape}component Wrapper\n  view\n    Mode()\n\n{mode}");
    let index = format!("use Wrapper, Viewport from \"./parts.contract\"\n\n{group}");
    let files = [
        ("index.contract", index.as_str()),
        ("parts.contract", parts.as_str()),
    ];
    let wrapped = "use Group, Wrapper from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Wrapper()\n";
    assert!(refused(&build_files(
        "slot-wrapped",
        entry,
        &files,
        wrapped
    )));
    let parts =
        format!("{shape}{group}\ncomponent Card\n  view\n    Group()\n      Mode()\n\n{mode}");
    let files = [
        ("index.contract", "use Card from \"./parts.contract\"\n"),
        ("parts.contract", parts.as_str()),
    ];
    assert!(refused(&build_files("slot-own-fill", entry, &files, APP)));
    let index = format!("use Viewport from \"./mode.contract\"\n\n{group}");
    let mode_only = format!("{shape}{mode}");
    let files = [
        ("index.contract", index.as_str()),
        ("mode.contract", mode_only.as_str()),
    ];
    let subpath = "use Group from \"@acme/lib\"\nuse Mode from \"@acme/lib/mode.contract\"\n\ncomponent App\n  view\n    Group()\n      Mode()\n";
    let both = r#"{".":"./index.contract","./mode.contract":"./mode.contract"}"#;
    assert!(refused(&build_files("slot-subpath", both, &files, subpath)));

    // A nearer `provide` in the fill hides the slot's line from the part it
    // wraps; an exported part the app may write in the fill itself.
    let middle = format!("{shape}component Middle\n  props\n    alt: Viewport\n  provide\n    view = alt\n  view\n    Mode()\n\n{mode}");
    let nearer = "use Group, Middle, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Middle(alt=Viewport(displayMode=\"a\", pointer=\"b\"))\n";
    let index = format!("use Middle, Viewport from \"./parts.contract\"\n\n{group}");
    let files = [
        ("index.contract", index.as_str()),
        ("parts.contract", middle.as_str()),
    ];
    let all = build_files("slot-nearer", entry, &files, nearer);
    assert!(all.is_empty(), "{all:?}");
    let index = index.replace("use Middle,", "use Middle, Mode,");
    let files = [
        ("index.contract", index.as_str()),
        ("parts.contract", middle.as_str()),
    ];
    let all = build_files("slot-nearer-exported", entry, &files, nearer);
    assert!(refused(&all), "{all:?}");
    // The slot's lines reach its fill, never the group's own view.
    let own_view = group.replace(
        "  view\n    column\n      children\n",
        "  props\n    alt: Viewport\n  provide\n    view = alt\n  view\n    column\n      Mode()\n      children\n",
    );
    let parts = format!("{shape}{own_view}\n{mode}");
    let files = [
        (
            "index.contract",
            "use Group, Viewport from \"./parts.contract\"\n",
        ),
        ("parts.contract", parts.as_str()),
    ];
    let app = "use Group, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    Group(alt=Viewport(displayMode=\"a\", pointer=\"b\"))\n      text \"fill\"\n";
    let all = build_files("slot-own-view", entry, &files, app);
    assert!(all.is_empty(), "{all:?}");

    // An inject of another shape never holds the viewport, though another
    // group's `slot` lists its name: that group would be `type-provide`.
    let preview = format!("{shape}shape Preview\n  displayMode: string\n\n{group}\ncomponent PreviewGroup\n  props\n    p: Preview\n  slot\n    view = p\n  view\n    column\n      children\n\ncomponent PreviewItem\n  inject\n    view: Preview\n  view\n    text view.displayMode\n");
    let app = "use Group, PreviewGroup, PreviewItem, Preview from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      PreviewGroup(p=Preview(displayMode=\"a\"))\n        PreviewItem()\n      Group()\n        text \"fill\"\n";
    let all = build("slot-other-shape", &preview, app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    // Nor beside a type refusal, where only the inject's written shape is
    // asked.
    let beside = preview.replace(
        "    text view.displayMode\n",
        "    text view.displayMode\n    text notKnown\n",
    );
    let all = build("slot-other-shape-beside", &beside, app, PLAIN);
    assert!(!refused(&all), "{all:?}");
    assert_eq!(ids(&all, "type-unknown-name").len(), 1, "{all:?}");
    // A part the app writes takes a line only from a group the app writes,
    // and only into an inject of the shape the line holds.
    let parts = format!("{shape}component Card\n  view\n    Inner()\n      text \"inner\"\n\ncomponent Inner\n  resource vp = exactViewport() as shape Viewport\n  slot\n    view = vp\n  view\n    column\n      children\n\n{mode}");
    let files = [
        (
            "index.contract",
            "use Card, Mode, Viewport from \"./parts.contract\"\n",
        ),
        ("parts.contract", parts.as_str()),
    ];
    let side = "\n\ncomponent Side\n  provide\n    view = Viewport(displayMode=\"a\", pointer=\"b\")\n  view\n    Mode()\n";
    let app = format!("use Card, Mode, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      Card()\n      Side(){side}");
    let all = build_files("slot-private-group", entry, &files, &app);
    assert!(all.is_empty(), "{all:?}");
    let shapes = "shape Window\n  displayMode: string\n\nshape Viewport\n  displayMode: string\n\n";
    let index = format!("{shapes}component Group\n  resource w = exactViewport() as shape Window\n  slot\n    view = w\n  view\n    column\n      children\n\n{mode}\ncomponent Other\n  resource vp = exactViewport() as shape Viewport\n  view\n    text \"other\"\n");
    let app = format!("use Group, Mode, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      Group()\n        text \"fill\"\n      Side(){}", side.replace(", pointer=\"b\"", ""));
    let all = build("slot-shape-elsewhere", &index, &app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    // Nor does the viewport reach a part through a line of another type
    // (`option<Viewport>`), a group that never renders its fill or a fill
    // inside one, or an action's parameter of another shape; and lines that
    // curry into each other's injects end the walk.
    let reader =
        "component Reader\n  inject\n    view: Viewport\n  view\n    text view.displayMode\n";
    let index = format!(
        "{shape}{}\n{reader}",
        group.replace("view = vp", "view = some(vp)")
    );
    let app = format!("use Group, Reader, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      Group()\n        text \"fill\"\n      Side(){}", side.replace("Mode()", "Reader()"));
    let all = build("slot-option", &index, &app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    let empty = group.replace("    column\n      children\n", "    text \"empty\"\n");
    let parts =
        format!("{shape}component Card\n  view\n    Group()\n      Reader()\n\n{empty}\n{reader}");
    let files = [
        ("index.contract", "use Card from \"./parts.contract\"\n"),
        ("parts.contract", parts.as_str()),
    ];
    let all = build_files("slot-discarded", entry, &files, APP);
    assert!(all.is_empty(), "{all:?}");
    let drop = "component Drop\n  slot\n  view\n    text \"empty\"\n";
    let parts = format!("{shape}component Card\n  view\n    Group()\n      Drop()\n        Reader()\n\n{group}\n{drop}\n{reader}");
    let files = [
        ("index.contract", "use Card from \"./parts.contract\"\n"),
        ("parts.contract", parts.as_str()),
    ];
    let all = build_files("slot-dead-fill", entry, &files, APP);
    assert!(all.is_empty(), "{all:?}");
    let picker = |name: &str, ty: &str, field: &str| {
        format!("component {name}\n  state s = \"\"\n  action show(v: {ty})\n    s = v.{field}\n  slot\n    pick = show\n  view\n    column\n      children\n\n")
    };
    let caller = "component Mode\n  resource data = exactViewport() as shape Viewport\n  inject\n    pick: action\n  view\n    button \"Show\" press=pick(data)\n";
    let index = format!(
        "{shape}shape Preview\n  displayMode: string\n\n{}{}{caller}",
        picker("HostGroup", "Viewport", "pointer"),
        picker("PreviewGroup", "Preview", "displayMode")
    );
    let app = "use HostGroup, PreviewGroup, Mode from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      HostGroup()\n        Mode()\n      PreviewGroup()\n        text \"preview\"\n";
    let all = build("slot-call-other-shape", &index, app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    // Nor are a read and a call a part writes in a fill its component never
    // renders, nor a read written there in a package with no `slot` line.
    let call = caller.replace("    button", "    Drop()\n      button");
    let parts = format!("{shape}component Card\n  view\n    column\n      Group()\n        Reader()\n      Picker()\n        Mode()\n\n{group}\n{}{drop}\n{}\n{call}", picker("Picker", "Viewport", "displayMode"), reader.replace("    text", "    Drop()\n      text"));
    let files = [
        ("index.contract", "use Card from \"./parts.contract\"\n"),
        ("parts.contract", parts.as_str()),
    ];
    let all = build_files("slot-dead-part", entry, &files, APP);
    assert!(all.is_empty(), "{all:?}");
    let no_slot = format!("{shape}component Card\n  resource vp = exactViewport() as shape Viewport\n  view\n    Drop()\n      text vp.displayMode\n\n{drop}");
    let files = [
        ("index.contract", "use Card from \"./parts.contract\"\n"),
        ("parts.contract", no_slot.as_str()),
    ];
    let all = build_files("dead-fill-no-slot", entry, &files, APP);
    assert!(all.is_empty(), "{all:?}");
    let curry = |name: &str, other: &str, label: &str| {
        format!("component {name}\n  inject\n    {other}: action\n  slot\n    {} = {other}(\"{label}\")\n  view\n    column\n      children\n\n", name.to_lowercase())
    };
    let index = format!(
        "{shape}{}{}{}",
        curry("First", "second", "one"),
        curry("Second", "first", "two"),
        caller.replace("pick", "first")
    );
    let mount = |name: &str, line: &str, fill: &str| {
        format!("\n\ncomponent Mount{name}\n  state s = \"\"\n  action handle(label: string, v: Viewport)\n    s = label\n  provide\n    {line} = handle\n  view\n    {name}()\n      {fill}\n")
    };
    let app = format!("use First, Second, Mode, Viewport from \"@acme/lib\"\n\ncomponent App\n  view\n    column\n      MountFirst()\n      MountSecond(){}{}", mount("First", "second", "Mode()"), mount("Second", "first", "text \"fill\""));
    let all = build("slot-curry-cycle", &index, &app, PLAIN);
    assert!(all.is_empty(), "{all:?}");

    // One package's slot never reaches another package's part.
    let (one, two) = (format!("{shape}{group}"), format!("{shape}{mode}"));
    let one = [("index.contract", one.as_str())];
    let two = [("index.contract", two.as_str())];
    let app = "use Group from \"@acme/one\"\nuse Mode, Viewport from \"@acme/two\"\n\ncomponent App\n  view\n    column\n      Group()\n        text \"fill\"\n      Side()\n\ncomponent Side\n  provide\n    view = Viewport(displayMode=\"a\", pointer=\"b\")\n  view\n    Mode()\n";
    let all = build_packages(
        "slot-two-packages",
        &[("one", entry, &one), ("two", entry, &two)],
        app,
    );
    assert!(all.is_empty(), "{all:?}");
    // A package's line reaches its own part through another package's
    // component, a `slot` line as a `provide` line does.
    let reader = format!(
        "{shape}{}",
        mode.replace("view:", "datum:").replace("view.", "datum.")
    );
    let wrapper = "use Mode from \"@acme/one/mode\"\n\ncomponent Wrapper\n  view\n    Mode()\n";
    let head =
        "use Viewport from \"./mode.contract\"\nuse Wrapper from \"@acme/two\"\n\ncomponent Card\n";
    let through = |name: &str, card: &str| {
        let one = [
            ("index.contract", "use Card from \"./card.contract\"\n"),
            ("card.contract", card),
            ("mode.contract", reader.as_str()),
        ];
        let two = [("index.contract", wrapper)];
        let exports = r#"{".":"./index.contract","./mode":"./mode.contract"}"#;
        let packages = [("one", exports, &one[..]), ("two", entry, &two[..])];
        build_packages(name, &packages, &APP.replace("lib", "one"))
    };
    let slot = format!(
        "{head}  view\n    Group()\n      Wrapper()\n\n{}",
        group.replace("view = vp", "datum = vp")
    );
    let provide = format!("{head}  resource vp = exactViewport() as shape Viewport\n  provide\n    datum = vp\n  view\n    Wrapper()\n");
    assert!(refused(&through("slot-through-package", &slot)));
    let all = through("provide-through-package", &provide);
    assert!(refused(&all), "{all:?}");
}

#[test]
fn a_part_says_aloud_a_state_it_injects() {
    let unsaid = |all: &[CompileError]| {
        ids(all, "lower-library-control")
            .iter()
            .any(|e| e.message.contains("its look reads `expanded`"))
    };
    let trigger = |says: &str| {
        format!("component Trigger\n  inject\n    expanded: bool\n  view\n    button \"More\"{says} opacity=(expanded ? 1 : 0.5)\n")
    };
    let group = "component Group\n  state open = false\n  slot\n    expanded = open\n  view\n    column\n      children\n\n";
    let app = "use Group, Trigger from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Trigger()\n";
    let all = build(
        "slot-state-unsaid",
        &format!("{group}{}", trigger("")),
        app,
        PLAIN,
    );
    assert!(unsaid(&all), "{all:?}");
    let said = format!("{group}{}", trigger(" aria-expanded=expanded"));
    let all = build("slot-state-said", &said, app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
    // Handed on by a wrapper's `provide`, or by a `provide` alone.
    let wrapper = "component Group\n  state open = false\n  slot\n    pressed = open\n  view\n    column\n      children\n\ncomponent Wrapper\n  inject\n    pressed: bool\n  provide\n    expanded = pressed\n  view\n    Trigger()\n\n";
    let app = "use Group, Wrapper from \"@acme/lib\"\n\ncomponent App\n  view\n    Group()\n      Wrapper()\n";
    let all = build(
        "slot-state-forwarded",
        &format!("{wrapper}{}", trigger("")),
        app,
        PLAIN,
    );
    assert!(unsaid(&all), "{all:?}");
    let card = "component Card\n  state open = false\n  provide\n    expanded = open\n  view\n    Trigger()\n\n";
    let app = "use Card from \"@acme/lib\"\n\ncomponent App\n  view\n    Card()\n";
    let all = build(
        "provide-state",
        &format!("{card}{}", trigger("")),
        app,
        PLAIN,
    );
    assert!(unsaid(&all), "{all:?}");
}

#[test]
fn a_library_button_says_aloud_a_state_named_by_a_derive() {
    let unsaid = |all: &[CompileError], name: &str| {
        ids(all, "lower-library-control")
            .iter()
            .any(|e| e.message.contains(&format!("its look reads `{name}`")))
    };
    let group = "component ToggleGroup\n  props\n    label: string\n  state current = \"bold\"\n  action select(v: string)\n    current = v\n  slot\n    groupValue = current\n    groupSelect = select\n  view\n    row role=\"group\" aria-label=label\n      children\n\n";
    let item = |says: &str| {
        format!(
            "component ToggleItem\n  props\n    value: string\n    label: string\n  inject\n    groupValue: string\n    groupSelect: action\n  derive on = groupValue == value\n  view\n    button label{says} background-color=(on ? \"-exact-label\" : \"transparent\") press=groupSelect(value)\n"
        )
    };
    let app = "use ToggleGroup, ToggleItem from \"@acme/lib\"\n\ncomponent App\n  view\n    ToggleGroup(label=\"Fmt\")\n      ToggleItem(value=\"bold\", label=\"Bold\")\n";
    let all = build(
        "derive-state-unsaid",
        &format!("{group}{}", item("")),
        app,
        PLAIN,
    );
    assert!(unsaid(&all, "on"), "{all:?}");
    let all = build(
        "derive-state-said",
        &format!("{group}{}", item(" aria-pressed=on")),
        app,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");

    // Same when `groupValue` arrives as a prop instead of an inject.
    let prop_item = |says: &str| {
        format!(
            "component ToggleProp\n  props\n    groupValue: string\n    value: string\n    label: string\n    go: action\n  derive on = groupValue == value\n  view\n    button label{says} background-color=(on ? \"-exact-label\" : \"transparent\") press=go\n"
        )
    };
    let prop_app = "use ToggleProp from \"@acme/lib\"\n\ncomponent App\n  action go\n  view\n    ToggleProp(groupValue=\"bold\", value=\"bold\", label=\"Bold\", go=go)\n";
    let all = build("derive-state-prop-unsaid", &prop_item(""), prop_app, PLAIN);
    assert!(unsaid(&all, "on"), "{all:?}");
    let all = build(
        "derive-state-prop-said",
        &prop_item(" aria-pressed=on"),
        prop_app,
        PLAIN,
    );
    assert!(all.is_empty(), "{all:?}");

    // A non-bool derive named `on` is presentation, and a bool derive that merely
    // aliases a bool state prop does not reject a button that already says that prop.
    let safe = "component Safe\n  props\n    selected: bool\n    mode: string\n    go: action\n  derive on = selected\n  derive active = mode\n  view\n    column\n      button \"One\" aria-pressed=selected opacity=(on ? 1 : 0.5) press=go\n      button \"Two\" opacity=(active == \"x\" ? 1 : 0.5) press=go\n";
    let safe_app = "use Safe from \"@acme/lib\"\n\ncomponent App\n  action go\n  view\n    Safe(selected=true, mode=\"x\", go=go)\n";
    let all = build("derive-state-nonbool-and-alias", safe, safe_app, PLAIN);
    assert!(all.is_empty(), "{all:?}");
}

#[test]
fn a_library_slot_or_provide_through_a_designless_package_is_refused() {
    let refused = |all: &[CompileError]| {
        ids(all, "lower-library-platform")
            .iter()
            .any(|e| e.message.contains("displayMode"))
    };
    let shape = "shape Viewport\n  displayMode: string\n  pointer: string\n\n";
    let reader = format!(
        "{shape}component Mode\n  inject\n    datum: Viewport\n  view\n    text datum.displayMode\n"
    );
    let wrapper = "use Mode from \"@acme/one/mode\"\n\ncomponent Wrapper\n  view\n    Mode()\n";
    let head =
        "use Viewport from \"./mode.contract\"\nuse Wrapper from \"@acme/two\"\n\ncomponent Card\n";
    let slot_card = format!(
        "{head}  view\n    Group()\n      Wrapper()\n\ncomponent Group\n  resource vp = exactViewport() as shape Viewport\n  slot\n    datum = vp\n  view\n    column\n      children\n"
    );
    let provide_card = format!(
        "{head}  resource vp = exactViewport() as shape Viewport\n  provide\n    datum = vp\n  view\n    Wrapper()\n"
    );
    let run = |name: &str, card: &str, two_index: &str| {
        let dir = Dir::new(name);
        let one = "app/node_modules/@acme/one";
        dir.write(
            &format!("{one}/package.json"),
            r#"{"name":"@acme/one","version":"1.0.0","private":true,"exports":{".":"./index.contract","./mode":"./mode.contract"}}"#,
        );
        dir.write(&format!("{one}/one.forma"), &DESIGN.replace("lib", "one"));
        dir.write(
            &format!("{one}/index.contract"),
            "use Card from \"./card.contract\"\n",
        );
        dir.write(&format!("{one}/card.contract"), card);
        dir.write(&format!("{one}/mode.contract"), &reader);
        // `@acme/two` intentionally ships no `.forma` design file.
        let two = "app/node_modules/@acme/two";
        dir.write(
            &format!("{two}/package.json"),
            r#"{"name":"@acme/two","version":"1.0.0","private":true,"exports":{".":"./index.contract"}}"#,
        );
        dir.write(&format!("{two}/index.contract"), two_index);
        dir.write("app/app.forma", PLAIN);
        let path = dir.write("app/app.contract", &APP.replace("lib", "one"));
        let src = std::fs::read_to_string(&path).unwrap();
        match contract::compile_path_source_all(&path, &src, false) {
            Ok(_) => Vec::new(),
            Err(all) => all,
        }
    };
    let all = run("designless-slot", &slot_card, wrapper);
    assert!(refused(&all), "{all:?}");
    let all = run("designless-provide", &provide_card, wrapper);
    assert!(refused(&all), "{all:?}");

    // A shadowing `provide` inside the designless wrapper stops `@acme/one`'s viewport.
    let shadowed_wrapper = "use Mode, Viewport from \"@acme/one/mode\"\n\ncomponent Wrapper\n  provide\n    datum = Viewport(displayMode=\"a\", pointer=\"b\")\n  view\n    Mode()\n";
    let all = run("designless-shadowed", &provide_card, shadowed_wrapper);
    assert!(all.is_empty(), "{all:?}");
}
