use super::*;
use crate::scratch::Scratch;

fn text_of(r: &Runner<Source>, id: &str) -> String {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    k.node_by_key(key)
        .unwrap()
        .props
        .str(exact_kernel::PropId::Text)
        .unwrap()
        .to_owned()
}

fn press_id(r: &mut Runner<Source>, id: &str) {
    let key = r.kernel().find_by_test_id(id)[0];
    let node_id = r.kernel().node_by_key(key).unwrap().id;
    r.dispatch(node_id, exact_runner::Event::Press).unwrap();
}

fn boot_plan(plan: exact_plan::Plan) -> Runner<Source> {
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn boot_src(src: &str) -> Runner<Source> {
    boot_plan(contract::compile(src).unwrap())
}

/// The whole plan as text, each string, code body and place written out where
/// it is referenced, with the hash after `#` in a member's name masked. A
/// `children` step directly outside a use of `splice` is left out of a place.
fn normalized(plan: &exact_plan::Plan, splice: Option<&str>) -> String {
    use exact_plan::{bytes::Reader, Operand as O, PlaceKind, PlaceStepsId, StrId};
    let mask = |s: &str| match s.split_once('#') {
        Some((base, hash)) if hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()) => {
            format!("{base}#<hash>")
        }
        _ => s.to_owned(),
    };
    let place = |mut at: Option<PlaceStepsId>| {
        let mut steps = Vec::new();
        let mut inside_splice = false;
        while let Some(s) = at.map(|id| &plan.place_steps[id.0 as usize]) {
            if !(inside_splice && s.kind == PlaceKind::Children) {
                let name = mask(plan.str(s.name));
                steps.push(format!("{:?}:{name}:{}:{}", s.kind, s.ordinal, s.shared_id));
            }
            inside_splice = s.kind == PlaceKind::Component && Some(plan.str(s.name)) == splice;
            at = s.outer;
        }
        steps.reverse();
        steps.join("/")
    };
    let disasm = |mut r: Reader<'_>| {
        let mut out = String::new();
        while !r.is_empty() {
            let op = exact_plan::Opcode::from_wire(r.u8().unwrap()).unwrap();
            out.push_str(&format!("{op:?}"));
            for operand in op.operands() {
                let value = match operand {
                    O::U8 | O::Enum(_) => r.u8().unwrap().to_string(),
                    O::U16 => r.u16().unwrap().to_string(),
                    O::U32 | O::Idx(_) => r.u32().unwrap().to_string(),
                    O::F64 => r.f64().unwrap().to_string(),
                    O::Str => format!("{:?}", mask(plan.str(StrId(r.u32().unwrap())))),
                };
                out.push_str(&format!(" {value}"));
            }
            out.push_str("; ");
        }
        out
    };
    let mut shown = plan.clone();
    shown.strings = Default::default();
    shown.place_steps = Vec::new();
    let text = format!("{shown:?}");
    let (head, rest) = text.split_once(", code: [").unwrap();
    let (code, tail) = rest.split_once(']').unwrap();
    let code: Vec<u8> = code.split(", ").filter_map(|b| b.parse().ok()).collect();
    let text = format!("{head}{tail}");
    let (mut out, mut rest) = (String::new(), text.as_str());
    let tokens = ["StrId(", "PlaceStepsId(", "Code { offset: "];
    let next = |rest: &str| {
        tokens
            .iter()
            .filter_map(|t| Some((rest.find(t)?, *t)))
            .min()
    };
    while let Some((at, token)) = next(rest) {
        out.push_str(&rest[..at]);
        rest = &rest[at + token.len()..];
        let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap();
        let n: u32 = rest[..end].parse().unwrap();
        rest = &rest[end..];
        match token {
            "StrId(" => out.push_str(&format!("{:?}", mask(plan.str(StrId(n))))),
            "PlaceStepsId(" => out.push_str(&place(Some(PlaceStepsId(n)))),
            _ => {
                let (len, after) = rest[", len: ".len()..].split_once(" }").unwrap();
                let body = &code[n as usize..][..len.parse().unwrap()];
                out.push_str(&format!("[{}]", disasm(Reader::new(body))));
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// `fill` names the component used directly in the slot form's fill when its group renders it.
/// The one difference is then a `children` place step directly outside each use of `fill`.
fn assert_twin_pair(label: &str, slot_src: &str, provide_src: &str, fill: Option<&str>) {
    match (contract::compile(slot_src), contract::compile(provide_src)) {
        (Ok(a), Ok(b)) => {
            let twin = normalized(&b, None);
            if fill.is_some() {
                assert_ne!(normalized(&a, None), twin, "{label}");
            }
            assert_eq!(normalized(&a, fill), twin, "{label}");
        }
        (Err(a), Err(b)) => {
            assert!(fill.is_none(), "{label}: neither side renders a fill");
            assert_eq!((a.id, a.message), (b.id, b.message), "{label}");
        }
        (Ok(_), Err(b)) => panic!("{label}: slot built, provide failed with {b}"),
        (Err(a), Ok(_)) => panic!("{label}: slot failed with {a}, provide built"),
    }
}

#[test]
fn a_slot_exposure_gives_sibling_groups_independent_selections() {
    let mut r = boot("slot-expose.contract");
    assert_eq!(text_of(&r, "selected-fmt"), "bold");
    assert_eq!(text_of(&r, "selected-align"), "left");
    press_id(&mut r, "fmt-italic");
    assert_eq!(text_of(&r, "selected-fmt"), "italic");
    assert_eq!(text_of(&r, "selected-align"), "left");
    press_id(&mut r, "align-right");
    assert_eq!(text_of(&r, "selected-fmt"), "italic");
    assert_eq!(text_of(&r, "selected-align"), "right");
}

#[test]
fn a_nested_same_component_slot_reads_the_nearer_value_and_siblings_read_outer() {
    let src = "component App\n  view\n    column\n      Group(initial=\"outer-a\", id=\"outer\")\n        Item(value=\"outer-a\", tag=\"before\")\n        Group(initial=\"inner-a\", id=\"inner\")\n          Item(value=\"inner-a\", tag=\"inside\")\n        Item(value=\"outer-b\", tag=\"after\")\n\ncomponent Group\n  props\n    initial: string\n    id: string\n  state groupValue = initial\n  action groupSelect(v: string)\n    groupValue = v\n  slot\n    groupValue\n    groupSelect\n  view\n    column testId=`group-${id}`\n      children\n\ncomponent Item\n  props\n    value: string\n    tag: string\n  inject\n    groupValue: string\n    groupSelect: action\n  view\n    button press=groupSelect(value) testId=`pick-${tag}`\n      text groupValue testId=`read-${tag}`\n";
    let mut r = boot_src(src);
    assert_eq!(text_of(&r, "read-before"), "outer-a");
    assert_eq!(text_of(&r, "read-inside"), "inner-a");
    assert_eq!(text_of(&r, "read-after"), "outer-a");
    press_id(&mut r, "pick-after");
    assert_eq!(text_of(&r, "read-before"), "outer-b");
    assert_eq!(text_of(&r, "read-inside"), "inner-a");
    assert_eq!(text_of(&r, "read-after"), "outer-b");
}

#[test]
fn a_slot_exposure_refuses_shadowing_enclosing_provide_or_other_slot() {
    let assert_taken = |src: &str, line: u32, lists: &str, expected_related: &[(u32, &str)]| {
        let error = contract::compile(src).unwrap_err();
        assert_eq!(error.id, "syntax-slot-name-taken", "{error}");
        assert_eq!(error.span.line, line, "{error}");
        assert!(error.message.starts_with(lists), "{error}");
        assert!(
            !error.message.chars().any(|c| c.is_ascii_digit()),
            "{error}"
        );
        let got_related: Vec<(u32, &str)> = error
            .related
            .iter()
            .map(|r| (r.span.line, r.note.as_str()))
            .collect();
        assert_eq!(got_related, expected_related, "{error}");
    };
    // `provide` above the use is refused even when the fill is empty, once for every name,
    // naming each colliding `slot` line and supplier as related locations.
    assert_taken(
        "component App\n  provide\n    a = \"app\"\n    b = \"app\"\n  view\n    Group()\n\ncomponent Group\n  slot\n    a = \"own\"\n    b = \"own\"\n    c = \"own\"\n  view\n    column\n      children\n",
        6,
        "`Group`'s `slot` lists `a`, `b`, and a `provide` section",
        &[
            (10, "`Group`'s `slot` lists `a` here"),
            (3, "`App`'s `provide` supplies `a` here"),
            (11, "`Group`'s `slot` lists `b` here"),
            (4, "`App`'s `provide` supplies `b` here"),
        ],
    );
    // Another component's exposure of the same name is refused, naming both `slot` lines.
    assert_taken(
        "component App\n  view\n    Outer()\n      Inner()\n        text \"x\"\n\ncomponent Outer\n  slot\n    shared = \"outer\"\n  view\n    column\n      children\n\ncomponent Inner\n  slot\n    shared = \"inner\"\n  view\n    column\n      children\n",
        4,
        "`Inner`'s `slot` lists `shared`, and",
        &[
            (16, "`Inner`'s `slot` lists `shared` here"),
            (9, "`Outer`'s `slot` supplies `shared` here"),
        ],
    );

    // Across files, each related location resolves to its own file path.
    let dir = Scratch::new(format!("exact-slot-taken-files-{}", std::process::id()));
    let ui_path = dir.join("ui.contract");
    let app_path = dir.join("app.contract");
    std::fs::write(
        &ui_path,
        "component Group\n  slot\n    shared = \"own\"\n  view\n    children\n",
    )
    .unwrap();
    std::fs::write(
        &app_path,
        "use Group from \"./ui.contract\"\n\ncomponent App\n  provide\n    shared = \"app\"\n  view\n    Group()\n",
    )
    .unwrap();
    let cross = contract::compile_path(&app_path).unwrap_err();
    assert_eq!(cross.id, "syntax-slot-name-taken", "{cross}");
    assert_eq!(cross.span.line, 7, "{cross}");
    assert_eq!(cross.related.len(), 2, "{cross}");
    assert_eq!(cross.related[0].span.line, 3, "{cross}");
    assert_eq!(
        cross.related[0]
            .file
            .as_deref()
            .and_then(|p| p.canonicalize().ok()),
        ui_path.canonicalize().ok(),
        "{cross}"
    );
    assert_eq!(cross.related[1].span.line, 5, "{cross}");
    assert_eq!(
        cross.related[1]
            .file
            .as_deref()
            .and_then(|p| p.canonicalize().ok()),
        app_path.canonicalize().ok(),
        "{cross}"
    );

    // A component used in the fill may still `provide` the name over its own view.
    let override_in_fill = "component App\n  view\n    Group()\n      Read(tag=\"slot\")\n      LocalProvide()\n\ncomponent Group\n  slot\n    shared = \"from-slot\"\n  view\n    column\n      children\n\ncomponent LocalProvide\n  provide\n    shared = \"from-provide\"\n  view\n    Read(tag=\"local\")\n\ncomponent Read\n  props\n    tag: string\n  inject\n    shared: string\n  view\n    text shared testId=`read-${tag}`\n";
    let r = boot_src(override_in_fill);
    assert_eq!(text_of(&r, "read-slot"), "from-slot");
    assert_eq!(text_of(&r, "read-local"), "from-provide");

    // A forwarded fill (`Shell`/`Pass`) gains nothing from `Pass`'s slot exposures.
    let forwarded = "component App\n  view\n    Shell()\n      Read()\n\ncomponent Shell\n  slot\n  view\n    Pass()\n      children\n\ncomponent Pass\n  slot\n    shared = \"from-pass\"\n  view\n    children\n\ncomponent Read\n  inject\n    shared: string\n  view\n    text shared\n";
    assert_eq!(
        contract::compile(forwarded).unwrap_err().id,
        "syntax-missing-provide"
    );

    // The same name under `provide` and `slot` gives the view one value and the fill the other.
    let both_sections = "component App\n  view\n    Group()\n      Read(tag=\"fill\")\n\ncomponent Group\n  provide\n    shared = \"from-provide\"\n  slot\n    shared = \"from-slot\"\n  view\n    column\n      Read(tag=\"view\")\n      children\n\ncomponent Read\n  props\n    tag: string\n  inject\n    shared: string\n  view\n    text shared testId=`read-${tag}`\n";
    let r = boot_src(both_sections);
    assert_eq!(text_of(&r, "read-view"), "from-provide");
    assert_eq!(text_of(&r, "read-fill"), "from-slot");

    // A collision or missing provide in an unmounted component or a discarded fill builds.
    let unreachable = "component App\n  provide\n    shared = \"root\"\n  view\n    Discard()\n      Group()\n      Read()\n\ncomponent Discard\n  slot\n  view\n    text \"ok\"\n\ncomponent Unmounted\n  provide\n    shared = \"unmounted\"\n  view\n    column\n      Group()\n      Read()\n\ncomponent Group\n  slot\n    shared = \"group\"\n  view\n    children\n\ncomponent Read\n  inject\n    missing: string\n  view\n    text missing\n";
    contract::compile(unreachable).unwrap();
}

#[test]
fn a_slot_exposed_action_checks_arity() {
    let bad_controlled = "component App\n  state current = \"bold\"\n  action setFormat(v: string, extra: number)\n    current = v\n  view\n    ToggleGroup(value=current, onChange=setFormat)\n      ToggleItem(value=\"bold\")\n\ncomponent ToggleGroup\n  props\n    value: string\n    onChange: action\n  slot\n    groupValue = value\n    groupSelect = onChange\n  view\n    row\n      children\n\ncomponent ToggleItem\n  props\n    value: string\n  inject\n    groupValue: string\n    groupSelect: action\n  view\n    button (groupValue == value ? \"On\" : \"Off\") press=groupSelect(value)\n";
    assert_eq!(
        contract::compile(bad_controlled).unwrap_err().id,
        "analyze-action-arity"
    );

    let good = bad_controlled.replace("v: string, extra: number", "v: string");
    let r = boot_src(&good);
    assert_eq!(r.slot("current"), Some(&Value::str("bold")));

    // A component that never renders `children` never mounts its fill, so arity
    // skips its fill's injects and props while still checking its own view and siblings.
    let bare = "component App\n  action wrong\n    focus(\"a\")\n  provide\n    pick = wrong\n  view\n    Discard()\n      Item()\n      Btn(cb=wrong)\n\ncomponent Discard\n  slot\n  view\n    text \"ok\"\n\ncomponent Item\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick(1)\n\ncomponent Btn\n  props\n    cb: action\n  view\n    button \"Go\" press=cb(1)\n";
    contract::compile(bare).unwrap();
    let forwarded = format!(
        "{}\ncomponent Pass\n  slot\n  view\n    Discard()\n      children\n",
        bare.replace("    Discard()\n", "    Pass()\n")
    );
    contract::compile(&forwarded).unwrap();
    let own = bare.replace(
        "component Discard\n  slot\n  view\n    text \"ok\"",
        "component Discard\n  inject\n    pick: action\n  slot\n  view\n    button \"Own\" press=pick(1)",
    );
    let err = contract::compile(&own).unwrap_err();
    assert_eq!(err.id, "analyze-action-arity", "{err}");
    assert!(err.message.contains("Discard.pick"), "{err}");
    let sibling = bare.replace(
        "    Discard()\n      Item()\n      Btn(cb=wrong)",
        "    column\n      Discard()\n        Item()\n      Item()",
    );
    assert_eq!(
        contract::compile(&sibling).unwrap_err().id,
        "analyze-action-arity"
    );
}

/// A program's twin writes the fill in the group's view where `children` stands and lists the
/// same lines under `provide`. Each pair compiles to one plan, up to the hash in a member's name
/// and the fill's `children` place step, or fails with one id and message.
#[test]
fn slot_exposures_match_their_provide_twins_and_keep_baseline_diagnostics() {
    let issue_slot = "component App\n  view\n    ToggleGroup(label=\"Formatting\")\n      ToggleItem(value=\"bold\", label=\"Bold\")\n      ToggleItem(value=\"italic\", label=\"Italic\")\n\ncomponent ToggleGroup\n  props\n    label: string\n  state current = \"bold\"\n  action select(v: string)\n    current = v\n  slot\n    groupValue = current\n    groupSelect = select\n  view\n    row role=\"group\" aria-label=label gap=4 background-color=\"-exact-secondary-background\" padding=4 border-radius=8\n      children\n\ncomponent ToggleItem\n  props\n    value: string\n    label: string\n  inject\n    groupValue: string\n    groupSelect: action\n  derive on = groupValue == value\n  view\n    button label aria-pressed=on\n      background-color=(on ? \"-exact-label\" : \"transparent\")\n      color=(on ? \"-exact-background\" : \"-exact-secondary-label\")\n      press=groupSelect(value)\n";
    let issue_provide = issue_slot
        .replace(
            "    ToggleGroup(label=\"Formatting\")\n      ToggleItem(value=\"bold\", label=\"Bold\")\n      ToggleItem(value=\"italic\", label=\"Italic\")",
            "    ToggleGroup(label=\"Formatting\")",
        )
        .replace("  slot\n", "  provide\n")
        .replace(
            "      children",
            "      ToggleItem(value=\"bold\", label=\"Bold\")\n      ToggleItem(value=\"italic\", label=\"Italic\")",
        );

    fn mount_or_unused(mounted: bool, use_site: &str) -> (&str, String) {
        if mounted {
            (use_site, String::new())
        } else {
            (
                "    text \"ok\"",
                format!("\ncomponent Unused\n  view\n{use_site}\n"),
            )
        }
    }

    // A part hands an injected action, or a derive aliasing it, to a button that calls it with one argument.
    let alias_part = |mounted: bool, arg: &str| {
        let make = |provide: bool| {
            let (u, s, b) = if provide {
                ("    Group()", "provide", "    Part()")
            } else {
                ("    Group()\n      Part()", "slot", "    children")
            };
            let (app, extra) = mount_or_unused(mounted, u);
            format!("component App\n  view\n{app}\n{extra}\ncomponent Group\n  action zero\n    focus(\"a\")\n  {s}\n    pick = zero\n  view\n{b}\n\ncomponent Part\n  inject\n    pick: action\n  derive alias = pick\n  view\n    Btn(cb={arg})\n\ncomponent Btn\n  props\n    cb: action\n  view\n    button \"Go\" press=cb(1)\n")
        };
        (make(false), make(true))
    };

    // A number handed to a string inject.
    let wrong_type = |mounted: bool, renders: bool| {
        let make = |provide: bool| {
            let body = if !renders {
                "    text \"ignored\""
            } else if provide {
                "    Item()"
            } else {
                "    children"
            };
            let (u, s) = if provide {
                ("    Group()", "provide")
            } else {
                ("    Group()\n      Item()", "slot")
            };
            let (app, extra) = mount_or_unused(mounted, u);
            format!("component App\n  view\n{app}\n{extra}\ncomponent Group\n  {s}\n    shared = 42\n  view\n{body}\n\ncomponent Item\n  inject\n    shared: string\n  view\n    text shared\n")
        };
        (make(false), make(true))
    };

    // An action prop, or a derive aliasing it, forwarded through a wrapper to the group.
    let forwarded = |arg: &str| {
        let make = |provide: bool| {
            let (g, s, b) = if provide {
                ("    Group(onChange=w)", "provide", "    OneItem()")
            } else {
                (
                    "    Group(onChange=w)\n      OneItem()",
                    "slot",
                    "    children",
                )
            };
            format!("component App\n  view\n    text \"ok\"\n\ncomponent Unused\n  props\n    cb: action\n  derive alias = cb\n  view\n    column\n      button \"Zero\" press=cb\n      Wrap(w={arg})\n\ncomponent Wrap\n  props\n    w: action\n  view\n{g}\n\ncomponent Group\n  props\n    onChange: action\n  {s}\n    pick = onChange\n  view\n{b}\n\ncomponent OneItem\n  inject\n    pick: action\n  view\n    button \"One\" press=pick(1, 2)\n")
        };
        (make(false), make(true))
    };

    let dup_slot = "component App\n  view\n    Group()\n\ncomponent Group\n  slot\n    a = \"x\"\n    a = \"y\"\n  view\n    children\n";
    let dup_provide = dup_slot
        .replace("  slot\n", "  provide\n")
        .replace("    children\n", "    text \"ok\"\n");

    // A group that never renders its fill hands it nothing, even when an unmounted
    // wrapper provides a wrong-arity action of the same name and `children` is forwarded to a discard.
    let unrendered = "component App\n  view\n    Group()\n      Item()\n\ncomponent Group\n  action zero\n    focus(\"a\")\n  slot\n    pick = zero\n  view\n    text \"ok\"\n\ncomponent Item\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick(1)\n";
    let unrendered_twin = unrendered
        .replace("    Group()\n      Item()", "    Group()")
        .replace("  slot\n", "  provide\n");
    let forwarded_discard = "component App\n  view\n    Group()\n      Item()\n\ncomponent Wrapper\n  action wrong\n    focus(\"a\")\n  provide\n    pick = wrong\n  view\n    Group()\n      Item()\n\ncomponent Group\n  action one(x: number)\n    focus(\"a\")\n  slot\n    pick = one\n  view\n    Discard()\n      children\n\ncomponent Discard\n  slot\n  view\n    text \"ok\"\n\ncomponent Item\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick(1)\n";
    let forwarded_discard_twin = forwarded_discard
        .replace("    Group()\n      Item()", "    Group()")
        .replace("  slot\n    pick", "  provide\n    pick")
        .replace("      children", "      Item()");

    // Parts read the group's derive from one body, directly in the fill and in a nested one.
    let derive = "component App\n  view\n    Group()\n      Item()\n      Item()\n\ncomponent Group\n  state current = \"a\"\n  derive label = `[${current}]`\n  slot\n    shared = label\n  view\n    column\n      text label\n      children\n\ncomponent Item\n  inject\n    shared: string\n  view\n    text shared\n\ncomponent Box\n  slot\n  view\n    column\n      children\n";
    let derive_twin = derive
        .replace("    Group()\n      Item()\n      Item()", "    Group()")
        .replace("  slot\n    shared", "  provide\n    shared")
        .replace(
            "      children\n\ncomponent Item",
            "      Item()\n      Item()\n\ncomponent Item",
        );
    let boxed = |src: &str| {
        src.replace(
            "      Item()\n      Item()",
            "      Box()\n        Item()\n        Item()",
        )
    };

    let pairs = [
        ("issue app", (issue_slot.into(), issue_provide.clone())),
        ("unrendered fill", (unrendered.into(), unrendered_twin)),
        (
            "forwarded discarded fill",
            (forwarded_discard.into(), forwarded_discard_twin),
        ),
        ("shared derive", (derive.into(), derive_twin.clone())),
        (
            "shared derive, nested fill",
            (boxed(derive), boxed(&derive_twin)),
        ),
        ("alias in the part, unmounted", alias_part(false, "alias")),
        ("alias in the part, mounted", alias_part(true, "alias")),
        ("inject in the part, unmounted", alias_part(false, "pick")),
        ("inject in the part, mounted", alias_part(true, "pick")),
        ("wrong type, mounted", wrong_type(true, true)),
        ("wrong type, unmounted", wrong_type(false, true)),
        ("wrong type, no `children`", wrong_type(true, false)),
        ("forwarded alias", forwarded("alias")),
        ("forwarded prop", forwarded("cb")),
        ("duplicate name", (dup_slot.into(), dup_provide)),
    ];
    // The component used directly in each fill a group renders; the other pairs render none.
    let fills = [
        ("issue app", "ToggleItem"),
        ("shared derive", "Item"),
        ("shared derive, nested fill", "Box"),
    ];
    for (label, (slot_src, provide_src)) in &pairs {
        let fill = fills.iter().find(|(l, _)| l == label).map(|&(_, f)| f);
        assert_twin_pair(label, slot_src, provide_src, fill);
    }

    // The one difference from the twin: an action listed under `slot` declares its parameter types.
    let untyped_slot = issue_slot.replace("action select(v: string)", "action select(v)");
    let untyped_provide = issue_provide.replace("action select(v: string)", "action select(v)");
    contract::compile(&untyped_provide).unwrap();
    let err = contract::compile(&untyped_slot).unwrap_err();
    assert_eq!(err.id, "type-cannot-infer", "{err}");
    assert_eq!(err.span.line, 11, "{err}");
    // A handler in the group's own view types it, as it types any action.
    let typed_in_view = untyped_slot.replace(
        "      children",
        "      button \"Clear\" press=select(\"\")\n      children",
    );
    contract::compile(&typed_in_view).unwrap();

    // A part no provider reaches gets `syntax-missing-provide`'s usual text, naming no group.
    let other_suppliers = "component App\n  view\n    Other()\n      Wrap()\n\ncomponent Other\n  slot\n    shared = \"other\"\n  view\n    children\n\ncomponent Wrap\n  provide\n    shared = \"wrap\"\n  view\n    Item()\n\ncomponent Group\n  action go\n    focus(\"a\")\n  slot\n    shared = \"group\"\n    pick = go\n  view\n    children\n\ncomponent Item\n  inject\n    shared: string\n    pick: action\n  view\n    button shared press=pick\n";
    let err = contract::compile(other_suppliers).unwrap_err();
    assert_eq!(err.id, "syntax-missing-provide", "{err}");
    assert_eq!(
        err.message,
        "`Item` injects `pick`, and no component above this use provides it: in this component or one that uses it, write a `provide` section with `pick = …` indented under it"
    );

    let in_group_view = "component App\n  view\n    Group()\n\ncomponent Group\n  slot\n    shared = \"slot\"\n  view\n    column\n      Read()\n      children\n\ncomponent Read\n  inject\n    shared: string\n  view\n    text shared\n";
    let err = contract::compile(in_group_view).unwrap_err();
    assert_eq!(err.id, "syntax-missing-provide", "{err}");
    assert_eq!(
        err.message,
        "`Read` injects `shared`, and no component above this use provides it: in this component or one that uses it, write a `provide` section with `shared = …` indented under it"
    );

    let dir = Scratch::new(format!("exact-slot-part-{}", std::process::id()));
    let ui = "component ToggleGroup\n  state current = \"bold\"\n  action select(v: string)\n    current = v\n  slot\n    groupValue = current\n    groupSelect = select\n  view\n    row\n      children\n\ncomponent ToggleItem\n  props\n    value: string\n  inject\n    groupValue: string\n    groupSelect: action\n  view\n    button groupValue press=groupSelect(value)\n";
    let app = "use ToggleItem from \"./ui.contract\"\n\ncomponent App\n  view\n    ToggleItem(value=\"bold\")\n\ncomponent ToggleGroup\n  view\n    text \"local\"\n";
    std::fs::write(dir.join("ui.contract"), ui).unwrap();
    let app_path = dir.join("app.contract");
    std::fs::write(&app_path, app).unwrap();
    let err = contract::compile_path(&app_path).unwrap_err();
    assert_eq!(err.id, "syntax-missing-provide", "{err}");
    assert_eq!(
        err.message,
        "`ToggleItem` injects `groupValue`, `groupSelect`, and no component above this use provides them: in this component or one that uses it, write a `provide` section with `groupValue = …`, `groupSelect = …` indented under it"
    );
}

#[test]
fn a_slot_exposure_preserves_outer_view_binders_under_same_named_fill_binders() {
    let src = r#"component App
  view
    column
      for row in ["outer"] key=row
        Group(value=row)
          for row in [2] key=`${row}`
            column
              Item(tag="for")
              text `${row}` testId="inner-for"
      for _, row in ["a"] key=`${row}`
        NumGroup(value=row)
          for row in ["inner-str"] key=row
            column
              NumItem(tag="idx")
              text row testId="inner-idx"
      match some("outer-opt")
        case some(row)
          Group(value=row)
            match some(7)
              case some(row)
                column
                  Item(tag="match")
                  text `${row}` testId="inner-match"
              case none
                text "none"
        case none
          text "none"
component Group
  props
    value: string
  slot
    reading = value
  view
    column
      children
component NumGroup
  props
    value: number
  slot
    numReading = value
  view
    column
      children
component Item
  props
    tag: string
  inject
    reading: string
  view
    text reading testId=`outer-${tag}`
component NumItem
  props
    tag: string
  inject
    numReading: number
  view
    text `${numReading + 1}` testId=`outer-${tag}`
"#;
    let r = boot_src(src);
    assert_eq!(text_of(&r, "outer-for"), "outer");
    assert_eq!(text_of(&r, "inner-for"), "2");
    assert_eq!(text_of(&r, "outer-idx"), "1");
    assert_eq!(text_of(&r, "inner-idx"), "inner-str");
    assert_eq!(text_of(&r, "outer-match"), "outer-opt");
    assert_eq!(text_of(&r, "inner-match"), "7");
}

#[test]
fn ordinary_prop_and_provide_action_derives_without_slot_stay_baseline() {
    let prop_case = "component App\n  view\n    text \"ok\"\n\ncomponent Unused\n  action zero\n    focus(\"a\")\n  derive callback = zero\n  view\n    OneItem(pick=callback)\n\ncomponent OneItem\n  props\n    pick: action\n  view\n    button \"One\" press=pick(1)\n";
    contract::compile(prop_case).unwrap();

    let provide_case = "component App\n  view\n    text \"ok\"\n\ncomponent Unused\n  action zero\n    focus(\"a\")\n  derive callback = zero\n  provide\n    pick = callback\n  view\n    OneItem()\n\ncomponent OneItem\n  inject\n    pick: action\n  view\n    button \"One\" press=pick(1)\n";
    contract::compile(provide_case).unwrap();
}

#[test]
fn slot_exposure_readers_handle_imported_derives_fns_types_lean_and_fmt() {
    let dir = Scratch::new(format!("exact-slot-readers-{}", std::process::id()));
    let ui_ok = "fn wrap(s: string): string = `[${s}]`\nfn bang(s: string): string = `${s}!`\n\ncomponent Group\n  state raw = \"hi\"\n  derive onlyExposed = wrap(raw)\n  slot\n    label = bang(onlyExposed)\n  view\n    column\n      children\n";
    let app = "use Group from \"./ui.contract\"\n\ncomponent App\n  view\n    Group()\n      Read()\n\ncomponent Read\n  inject\n    label: string\n  view\n    text label testId=\"out\"\n";
    let ui_path = dir.join("ui.contract");
    let app_path = dir.join("app.contract");
    std::fs::write(&ui_path, ui_ok).unwrap();
    std::fs::write(&app_path, app).unwrap();
    let r = boot_plan(contract::compile_path(&app_path).unwrap());
    assert_eq!(text_of(&r, "out"), "[hi]!");

    // Type error in an imported exposure matches `provide` form.
    let app_empty = "use Group from \"./ui.contract\"\n\ncomponent App\n  view\n    Group()\n";
    let ui_bad_slot = "component Group\n  slot\n    bad = 1 + \"x\"\n  view\n    text \"ok\"\n";
    let ui_bad_provide = ui_bad_slot.replace("  slot\n", "  provide\n");
    std::fs::write(&app_path, app_empty).unwrap();
    std::fs::write(&ui_path, ui_bad_slot).unwrap();
    let slot_err = contract::compile_path(&app_path).unwrap_err();
    std::fs::write(&ui_path, ui_bad_provide).unwrap();
    let prov_err = contract::compile_path(&app_path).unwrap_err();
    assert_eq!(slot_err.id, "type-operand", "{slot_err}");
    assert_eq!(
        (slot_err.id, slot_err.message),
        (prov_err.id, prov_err.message)
    );

    // Root `slot` expression errors are checked too.
    let root_bad = "component App\n  slot\n    bad = 1 + \"x\"\n  view\n    text \"ok\"\n";
    assert_eq!(contract::compile(root_bad).unwrap_err().id, "type-operand");

    // `contract fmt` is idempotent on the corpus file; both `contract lean` and
    // `contract lean --components` emit the corpus file with its slot exposures.
    let corpus_src = corpus("slot-expose.contract");
    assert_eq!(
        contract_syntax::fmt::format(&corpus_src).unwrap(),
        corpus_src
    );
    contract::lean::lean(&corpus_src, "SlotExpose").unwrap();
    let components = contract::lean::lean_components(&corpus_src, "SlotExpose").unwrap();
    assert!(components.contains("exposes := ["), "{components}");
    assert!(
        components.contains("name := \"groupValue\""),
        "{components}"
    );
    assert!(
        components.contains("name := \"groupSelect\""),
        "{components}"
    );
    assert!(
        components.contains("name := \"groupPrefix\""),
        "{components}"
    );
    assert!(components.contains("span := .some {"), "{components}");
}

#[test]
fn action_hints_resolve_through_slot_exposures() {
    // A prop a `slot` line passes on: the caller's action, and the use
    // where the typo is written as the related location.
    let via_prop = "component App\n  state current = \"bold\"\n  action select(v: string)\n    current = v\n  view\n    ToggleGroup(onChange=selcet)\n      ToggleItem(value=\"bold\")\n\ncomponent ToggleGroup\n  props\n    onChange: action\n  slot\n    groupSelect = onChange\n  view\n    row\n      children\n\ncomponent ToggleItem\n  props\n    value: string\n  inject\n    groupSelect: action\n  view\n    button \"Bold\" press=groupSelect(value)\n";
    let err = contract::compile(via_prop).unwrap_err();
    assert_eq!(err.id, "type-unknown-function", "{err}");
    assert!(err.message.ends_with("; did you mean `select`?"), "{err}");
    assert_eq!(err.related.len(), 1, "{err}");
    assert_eq!(err.related[0].span.line, 6, "{err}");
    assert!(err.related[0].note.contains("selcet"), "{err}");
    contract::compile(&via_prop.replace("selcet", "select")).unwrap();

    // `Leaf` in `Inner`'s fill, in `Outer`'s fill: only `Outer` lists `pick`.
    let nested = "component App\n  state count = 0\n  action save\n    count = count + 1\n  view\n    Outer(cb=svae)\n      Inner()\n        Leaf()\n\ncomponent Outer\n  props\n    cb: action\n  slot\n    pick = cb\n  view\n    column\n      children\n\ncomponent Inner\n  slot\n    other = \"x\"\n  view\n    column\n      children\n\ncomponent Leaf\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick()\n";
    let err = contract::compile(nested).unwrap_err();
    assert_eq!(err.id, "type-unknown-function", "{err}");
    assert!(err.message.ends_with("; did you mean `save`?"), "{err}");
    assert_eq!(err.related.len(), 1, "{err}");
    assert_eq!(err.related[0].span.line, 6, "{err}");
    contract::compile(&nested.replace("svae", "save")).unwrap();

    // A `slot` line passing on an inject its writer provides: the related
    // location is the `provide` line.
    let via_provide = "component App\n  state count = 0\n  action save\n    count = count + 1\n  provide\n    commit = svae\n  view\n    Group()\n      Leaf()\n\ncomponent Group\n  inject\n    commit: action\n  slot\n    pick = commit\n  view\n    column\n      children\n\ncomponent Leaf\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick()\n";
    let err = contract::compile(via_provide).unwrap_err();
    assert_eq!(err.id, "type-unknown-function", "{err}");
    assert!(err.message.ends_with("; did you mean `save`?"), "{err}");
    assert_eq!(err.related.len(), 1, "{err}");
    assert_eq!(err.related[0].span.line, 6, "{err}");
    contract::compile(&via_provide.replace("svae", "save")).unwrap();

    // A `provide` in the fill is nearer than the group's `slot` line.
    let local_provide = "component App\n  state count = 0\n  action save\n    count = count + 1\n  action local\n    count = 1\n  view\n    Group(cb=save)\n      LocalProvide(cb=lcoal)\n\ncomponent Group\n  props\n    cb: action\n  slot\n    pick = cb\n  view\n    column\n      children\n\ncomponent LocalProvide\n  props\n    cb: action\n  provide\n    pick = cb\n  view\n    Leaf()\n\ncomponent Leaf\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick\n";
    let err = contract::compile(local_provide).unwrap_err();
    assert_eq!(err.id, "type-unknown-name", "{err}");
    assert!(err.message.ends_with("; did you mean `local`?"), "{err}");
    assert_eq!(err.related.len(), 1, "{err}");
    assert_eq!(err.related[0].span.line, 9, "{err}");
    contract::compile(&local_provide.replace("lcoal", "local")).unwrap();

    // A misspelt call on a `slot` line is refused where it is written, as
    // one on a `provide` line is, with no action offered in its place: the
    // action it names may take other arguments than the call passes.
    let parts =
        "component Leaf\n  inject\n    pick: action\n  view\n    button \"Go\" press=pick\n";
    let actions = "  state m = \"\"\n  action select(a: string, b: string, c: string)\n    m = a\n";
    let group = format!("component App\n  view\n    Group()\n      Leaf()\n\ncomponent Group\n{actions}  slot\n    pick = selcet(\"a\")\n  view\n    column\n      children\n\n{parts}");
    let provider = format!("component App\n{actions}  provide\n    pick = selcet(\"a\")\n  view\n    Leaf()\n\n{parts}");
    for source in [group, provider] {
        let err = contract::compile(&source).unwrap_err();
        assert_eq!(err.id, "type-unknown-function", "{err}");
        assert!(!err.message.contains("did you mean"), "{err}");
    }
}

#[test]
fn a_bare_read_or_call_of_a_slot_name_in_a_fill_hints_inject() {
    let group = "component Group\n  state current = \"bold\"\n  action select(v: string)\n    current = v\n  action groupSelect(v: string)\n    current = v\n  slot\n    groupValue = current\n    pick = select\n    groupSelect\n  view\n    column\n      children\n\ncomponent Box\n  slot\n  view\n    column\n      children\n";

    // Bare value read directly in the fill and inside a nested fill.
    for body in [
        "      text groupValue\n",
        "      Box()\n        text groupValue\n",
    ] {
        let src = format!("component App\n  view\n    Group()\n{body}\n{group}");
        let err = contract::compile(&src).unwrap_err();
        assert_eq!(err.id, "type-unknown-name", "{err}");
        assert!(
            err.message
                .contains("`Group`'s `slot` hands `groupValue` only to an `inject`"),
            "{err}"
        );
    }

    // Bare action call for a renamed slot binding and for a shorthand matching an action name.
    let renamed = format!(
        "component App\n  view\n    Group()\n      button \"Go\" press=pick(\"bold\")\n\n{group}"
    );
    let err = contract::compile(&renamed).unwrap_err();
    assert_eq!(err.id, "type-unknown-function", "{err}");
    assert!(
        err.message
            .contains("`Group`'s `slot` hands `pick` only to an `inject`"),
        "{err}"
    );

    let shorthand = format!(
        "component App\n  view\n    Group()\n      button \"Go\" press=groupSelect(\"bold\")\n\n{group}"
    );
    let err = contract::compile(&shorthand).unwrap_err();
    assert_eq!(err.id, "type-handler-action", "{err}");
    assert!(
        err.message
            .contains("`Group`'s `slot` hands `groupSelect` only to an `inject`"),
        "{err}"
    );

    // Outside the fill (sibling or the group's own prop), no slot-exposure hint is added.
    let sibling = format!(
        "component App\n  view\n    column\n      Group()\n        text \"ok\"\n      text groupValue\n\n{group}"
    );
    let err = contract::compile(&sibling).unwrap_err();
    assert_eq!(err.id, "type-unknown-name", "{err}");
    assert!(!err.message.contains("hands `groupValue`"), "{err}");

    let prop_arg = format!(
        "component App\n  view\n    Group(label=groupValue)\n      text \"ok\"\n\n{}",
        group.replace(
            "component Group\n",
            "component Group\n  props\n    label: string\n"
        )
    );
    let err = contract::compile(&prop_arg).unwrap_err();
    assert_eq!(err.id, "type-unknown-name", "{err}");
    assert!(!err.message.contains("hands `groupValue`"), "{err}");
}

#[test]
fn a_use_reached_under_different_providers_merges_missing_and_taken_names() {
    let missing_src = |order: (&str, &str)| {
        format!(
            "component App\n  view\n    column\n      {}()\n      {}()\n\ncomponent ProvideA\n  provide\n    a = \"a\"\n  view\n    Wrapper()\n\ncomponent ProvideB\n  provide\n    b = \"b\"\n  view\n    Wrapper()\n\ncomponent Wrapper\n  view\n    Part()\n\ncomponent Part\n  inject\n    a: string\n    b: string\n  view\n    text `${{a}}-${{b}}`\n",
            order.0, order.1
        )
    };
    for order in [("ProvideA", "ProvideB"), ("ProvideB", "ProvideA")] {
        let err = contract::compile(&missing_src(order)).unwrap_err();
        assert_eq!(err.id, "syntax-missing-provide", "{err}");
        assert_eq!(
            err.message,
            "`Part` injects `a`, `b`, and no component above this use provides them: in this component or one that uses it, write a `provide` section with `a = …`, `b = …` indented under it"
        );
    }

    let taken_src = |order: (&str, &str)| {
        format!(
            "component App\n  view\n    column\n      {}()\n      {}()\n\ncomponent ProvideA\n  provide\n    a = \"a\"\n  view\n    Wrapper()\n\ncomponent ProvideB\n  provide\n    b = \"b\"\n  view\n    Wrapper()\n\ncomponent Wrapper\n  view\n    Group()\n      text \"ok\"\n\ncomponent Group\n  slot\n    a = \"own-a\"\n    b = \"own-b\"\n  view\n    column\n      children\n",
            order.0, order.1
        )
    };
    for order in [("ProvideA", "ProvideB"), ("ProvideB", "ProvideA")] {
        let err = contract::compile(&taken_src(order)).unwrap_err();
        assert_eq!(err.id, "syntax-slot-name-taken", "{err}");
        assert_eq!(
            err.message,
            "`Group`'s `slot` lists `a`, `b`, and a `provide` section or another component's `slot` already supplies them at this use: a slot never overrides a name its caller supplies, so rename them in one of the two"
        );
        let related: Vec<(u32, &str)> = err
            .related
            .iter()
            .map(|r| (r.span.line, r.note.as_str()))
            .collect();
        assert_eq!(
            related,
            vec![
                (26, "`Group`'s `slot` lists `a` here"),
                (9, "`ProvideA`'s `provide` supplies `a` here"),
                (27, "`Group`'s `slot` lists `b` here"),
                (15, "`ProvideB`'s `provide` supplies `b` here"),
            ],
            "{err}"
        );
    }
}

#[test]
fn slot_arity_orders_groups_own_view_ahead_of_its_fill() {
    // `Group` renders a mismatched `LocalItem` before `children` and an `AfterItem` after it,
    // while `App` supplies a mismatched `FillItem` (even declared ahead of `LocalItem`).
    let slot_local_first = "component App\n  view\n    Group()\n      FillItem()\n\ncomponent FillItem\n  inject\n    pick: action\n  view\n    button \"Fill\" press=pick(1)\n\ncomponent Group\n  action zero\n    focus(\"a\")\n  provide\n    pick = zero\n  slot\n    pick = zero\n  view\n    column\n      LocalItem()\n      children\n      AfterItem()\n\ncomponent LocalItem\n  inject\n    pick: action\n  view\n    button \"Local\" press=pick(1)\n\ncomponent AfterItem\n  inject\n    pick: action\n  view\n    button \"After\" press=pick(1)\n";
    let provide_local_first = slot_local_first
        .replace("    Group()\n      FillItem()", "    Group()")
        .replace("  slot\n    pick = zero\n", "")
        .replace("      children", "      FillItem()");
    let err = contract::compile(slot_local_first).unwrap_err();
    assert_eq!(err.id, "analyze-action-arity", "{err}");
    assert!(err.message.contains("LocalItem.pick"), "{err}");
    assert_twin_pair(
        "arity local before fill",
        slot_local_first,
        &provide_local_first,
        None,
    );

    // When `LocalItem` is valid, the fill's mismatch still precedes `AfterItem` after `children`.
    let slot_fill_before_after = slot_local_first.replace(
        "button \"Local\" press=pick(1)",
        "button \"Local\" press=pick",
    );
    let provide_fill_before_after = provide_local_first.replace(
        "button \"Local\" press=pick(1)",
        "button \"Local\" press=pick",
    );
    let err = contract::compile(&slot_fill_before_after).unwrap_err();
    assert_eq!(err.id, "analyze-action-arity", "{err}");
    assert!(err.message.contains("FillItem.pick"), "{err}");
    assert_twin_pair(
        "arity fill before after",
        &slot_fill_before_after,
        &provide_fill_before_after,
        None,
    );
}
