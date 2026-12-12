//! What the emitted program writes for ARIA roles and states: the native control a role is,
//! the input piece a composite role loads, and the attributes a state is.

/// LLP 1075.003 §9.9 (expo/exact#391): a tab that names its panel and holds
/// a badge is the platform's tab, which the neutral look draws as a tab with
/// its badge; it was a bare button, drawn as a plain one.
#[test]
fn a_tab_with_a_badge_is_a_native_tab() {
    let plan = contract::compile(
        "component App\n  state n = 1\n  view\n    column\n      row role=\"tablist\"\n        button role=\"tab\" aria-controls=\"panel\" aria-selected=true\n          image \"symbol:bookmark\"\n          text \"Saved\"\n          if n > 0\n            row background-color=\"-exact-system-red\"\n              text `${n}`\n      column role=\"tabpanel\" id=\"panel\"\n        text \"Panel\"\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let tab = js
        .split("const e")
        .find(|made| made.contains("\"role\":\"tab\""))
        .expect("a tab");
    assert!(
        tab.contains("\"data-button-style\":\"bordered\""),
        "a native tab: {tab}"
    );
}

/// LLP 1116.004 D5.2: a radio group of radios is native buttons whose shell
/// look is the segmented control, and its page loads the input piece, which
/// gives it the arrow keys and one Tab stop, even when its radios are bare.
#[test]
fn a_radio_group_is_native_radios_and_loads_the_input_piece() {
    let group = |attrs: &str| {
        let plan = contract::compile(&format!(
            "component App\n  state v = 1\n  action pick(n: number)\n    v = n\n  view\n    row role=\"radiogroup\" aria-label=\"Size\"\n      button role=\"radio\" aria-checked=(v == 1) press=pick(1) {attrs}\n        text \"S\"\n      button role=\"radio\" aria-checked=(v == 2) press=pick(2) {attrs}\n        text \"M\"\n"
        ))
        .unwrap();
        crate::emit::emit(&plan, false, false).unwrap().js
    };
    let js = group("");
    let radio = js
        .split("const e")
        .find(|made| made.contains("\"role\":\"radio\""))
        .expect("a radio");
    assert!(radio.contains("\"button\""), "{radio}");
    assert!(
        radio.contains("\"data-button-style\":\"bordered\""),
        "a native radio: {radio}"
    );
    assert!(js.contains("pressFeedback()"), "{js}");
    let bare = group("appearance=\"none\"");
    assert!(!bare.contains("data-button-style"), "{bare}");
    assert!(
        bare.contains("pressFeedback()"),
        "the group alone loads it: {bare}"
    );
}

/// LLP 1115.000 D4.5: a page with a `tablist` or a `menu` loads the input
/// piece, which gives each its arrow keys, even when nothing in it declares a
/// press look; a page with neither does not.
#[test]
fn a_tablist_and_a_menu_load_the_input_piece() {
    let page = |role: &str| {
        let plan = contract::compile(&format!(
            "component App\n  state v = 1\n  action pick(n: number)\n    v = n\n  view\n    row{role}\n      button appearance=\"none\" press=pick(1)\n        text \"One\"\n      button appearance=\"none\" press=pick(2)\n        text \"Two\"\n"
        ))
        .unwrap();
        crate::emit::emit(&plan, false, false).unwrap().js
    };
    for role in ["tablist", "menu"] {
        let js = page(&format!(" role=\"{role}\""));
        assert!(js.contains("pressFeedback()"), "{role}: {js}");
    }
    let plain = page("");
    assert!(!plain.contains("pressFeedback()"), "{plain}");
}

/// LLP 1172.011 E1: generic element construction carries no input loader;
/// the plan links it for state looks and literal or bound shortcuts.
#[test]
fn looks_and_shortcuts_link_the_input_piece() {
    for view in [
        "column aria-keyshortcuts=\"Control+K\"\n      text \"Page\"",
        "column aria-keyshortcuts=chord\n      text \"Page\"",
        "column\n      :hover\n        opacity = 0.5\n      text \"Page\"",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  state chord = \"Control+K\"\n  view\n    {view}\n"
        ))
        .unwrap();
        let js = crate::emit::emit(&plan, false, false).unwrap().js;
        assert!(js.contains("pressFeedback()"), "{view}: {js}");
    }
    let plan = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(!js.contains("pressFeedback"), "{js}");
}

#[test]
fn aria_disabled_is_an_attribute_for_static_and_bound_values() {
    let plan = contract::compile(
        "component App\n  state unavailable = false\n  view\n    column\n      button \"Update\" aria-disabled=\"true\"\n      button \"Other\" aria-disabled=unavailable\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(js.contains("\"aria-disabled\":\"true\""), "{js}");
    assert!(
        js.matches("\"aria-disabled\"").count() >= 2,
        "the bound value uses the same DOM attribute: {js}"
    );
}

/// LLP 1166.001: a field's `aria-activedescendant`, literal or bound, is the DOM attribute.
#[test]
fn an_active_descendant_uses_the_live_hosts_attribute_static_and_bound() {
    let plan = contract::compile(
        "component App\n  state active = \"option-a\"\n  view\n    column\n      input aria-activedescendant=\"option-b\"\n      input aria-activedescendant=active\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains("\"aria-activedescendant\":\"option-b\""),
        "{js}"
    );
    assert!(js.matches("\"aria-activedescendant\"").count() >= 2, "{js}");
}

/// LLP 1047.003 D1: where data sets a node's props or styles, the compiled
/// module writes its tag and attributes from its literal rows (a sample's tag
/// where a prop decides it) and the Rust renderer from the data's, so the
/// module lists what data can give (`boundTokens`) and the build keeps their
/// rules: a heading's tags for its bound level or role, an `a` or a `button`
/// for a pressable's bound `href`, and the attributes `props_of` derives for
/// the node's type (a switch's `data-exact-switch`). Literal rows decide at
/// compile time, and the module lists nothing.
#[test]
fn a_module_lists_what_data_can_give_its_elements() {
    exact_web::link(exact_web_capabilities::ALL);
    let tokens = |node: &str| {
        let plan = contract::compile(&format!(
            "component App\n  state big = false\n  state url = \"/a\"\n  view\n    column\n      {node}\n"
        ))
        .unwrap();
        let js = crate::emit::emit(&plan, false, false).unwrap().js;
        let list = js
            .split("export const boundTokens=")
            .nth(1)
            .map(|rest| &rest[..rest.find(';').unwrap()]);
        list.map(|l| serde_json::from_str::<Vec<String>>(l).unwrap())
            .unwrap_or_default()
    };
    let has = |node: &str, want: &[&str]| {
        let got = tokens(node);
        for token in want {
            assert!(got.iter().any(|t| t == token), "{node}: {token} in {got:?}");
        }
        got
    };
    has(
        "text role=\"heading\" aria-level=(big ? 1 : 5) \"T\"",
        &["t:h1", "t:h5", "t:h6", "t:div"],
    );
    has("text role=(big ? \"heading\" : \"note\") \"T\"", &["t:h2"]);
    let link = has("button \"Go\" href=url", &["t:a", "t:button"]);
    assert!(!link.iter().any(|t| t == "a:data-exact-switch"), "{link:?}");
    has(
        "link href=url target=\"hud\" windowKind=\"panel\"\n        text \"Open\"",
        &["t:a", "t:button", "a:tabindex"],
    );
    has(
        "input type=\"checkbox\" role=(big ? \"switch\" : \"checkbox\")",
        &["a:data-exact-switch", "a:switch"],
    );
    for literal in [
        "text role=\"heading\" aria-level=1 \"T\"",
        "button \"Go\" href=\"/a\"",
    ] {
        assert_eq!(tokens(literal), Vec::<String>::new(), "{literal}");
    }
}

/// Issue #2780: literal empty string ARIA and field hints are
/// omitted from templates, bound ones pass `,1` to `P`, bool ARIA and
/// `aria-invalid` (which omit or clear through `option<bool>` `none`),
/// `writingsuggestions` and decorative image `alt` do not,
/// and Rust's JS-target document omits them too.
#[test]
fn empty_aria_and_field_hints_omit_in_js_output_and_rust_document() {
    use exact_web::document::{project_for_js_with, project_tree, NodeTables, Writing};
    let plan = contract::compile(
        r#"component App
  state s = ""
  state open = false
  view
    column
      column role="listbox" aria-label="Fruits" aria-activedescendant=s
        text "Apple" id="apple" role="option" aria-selected=false
      link href="/" aria-current=s
        text "Home"
      button "Save" aria-keyshortcuts=s
      text "Slider" role="slider" aria-label="Volume" aria-valuenow=s
      text "Leaf" role="treeitem" aria-expanded=open
      input value="" aria-label="Phone" spellcheck=s autocapitalize=s autocorrect=s enterkeyhint=s inputmode=s
      input value="" aria-label="Literal" spellcheck="" autocapitalize="" autocorrect="" enterkeyhint="" inputmode="" aria-activedescendant="" aria-current="" aria-keyshortcuts="" aria-live="" aria-valuenow="" aria-controls="" aria-labelledby="" aria-orientation=""
      button "EmptyLabel" aria-label=""
      column writingsuggestions=false
        input value="" aria-label=s aria-labelledby=s aria-controls=s aria-orientation=s aria-invalid=s writingsuggestions=s testId="kept"
      image "assets/dot.png" width=1 height=1 alt=s
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let attrs = [
        "aria-activedescendant",
        "aria-controls",
        "aria-labelledby",
        "aria-label",
        "aria-orientation",
        "aria-current",
        "aria-keyshortcuts",
        "aria-valuenow",
        "spellcheck",
        "autocapitalize",
        "autocorrect",
        "enterkeyhint",
        "inputmode",
    ];
    let has_flag = |attr: &str| {
        let after = out
            .js
            .split_once(&format!(",\"{attr}\",()=>"))
            .expect(attr)
            .1;
        after[..after.find(");").unwrap()].ends_with(",1")
    };
    for attr in attrs {
        assert!(!out.js.contains(&format!("\"{attr}\":\"\"")), "{attr}");
        assert!(has_flag(attr), "{attr} missing omitEmpty flag");
    }
    let omitted_lit = out.js.split_once("Po(").expect("literal omitted call").1;
    let omitted_lit = &omitted_lit[..omitted_lit.find(");").unwrap()];
    for attr in attrs
        .into_iter()
        .filter(|a| *a != "aria-label")
        .chain(["aria-live"])
    {
        assert!(
            omitted_lit.contains(&format!("\"{attr}\"")),
            "{attr} missing from literal Po call: {omitted_lit}"
        );
    }
    assert!(
        out.js.contains("Po(") && out.js.contains("[\"aria-label\"]"),
        "literal aria-label=\"\" on non-image missing Po call: {}",
        out.js
    );
    for kept in ["aria-expanded", "aria-invalid", "writingsuggestions", "alt"] {
        assert!(!has_flag(kept), "{kept} must not omit empty");
    }
    exact_web::link(exact_web_capabilities::ALL);
    let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
    let (mut host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let root = project_for_js_with(host.runner(), host.location(), Some(&tables))
        .unwrap()
        .root;
    let tree = host.runner_mut().document_tree().unwrap();
    let (free, _) = project_tree(
        &tree,
        host.runner(),
        Writing {
            tables: Some(&tables),
            ..Writing::at(host.location())
        },
    )
    .unwrap();
    for html in [&root, &free.root] {
        for attr in attrs.into_iter().filter(|a| *a != "aria-label") {
            assert!(!html.contains(attr), "{attr}: {html}");
        }
        let kept_tag = html
            .split('<')
            .find(|s| s.contains("data-testid=\"kept\""))
            .expect(html);
        for kept in ["aria-invalid", "writingsuggestions"] {
            assert!(kept_tag.contains(kept), "{kept}: {kept_tag}");
        }
        for omitted in [
            "aria-controls",
            "aria-labelledby",
            "aria-label",
            "aria-orientation",
        ] {
            assert!(!kept_tag.contains(omitted), "{omitted}: {kept_tag}");
        }
        assert!(html.contains("aria-expanded=\"false\"") && html.contains(" alt"));
    }
}

/// Issue #2780 (part 2): `option<bool>` ARIA props omit on `none` in both the
/// emitted JS program and Rust's JS-target document, and write `"true"`/`"false"`
/// on `some(true)`/`some(false)` without stringifying `none`.
#[test]
fn optional_bool_aria_omits_none_and_writes_some_in_js_and_document() {
    use exact_web::document::{project_for_js_with, project_tree, NodeTables, Writing};
    let plan = contract::compile(
        r#"component App
  state opt: option<bool> = none
  view
    column
      text "Leaf" role="treeitem" aria-expanded=opt aria-invalid=opt aria-pressed=opt aria-current=opt aria-haspopup=opt testId="dyn"
      text "LitNone" role="treeitem" aria-expanded=none aria-invalid=none testId="lit-none"
      text "LitTrue" role="treeitem" aria-expanded=some(true) aria-invalid=some(true) testId="lit-true"
      text "LitFalse" role="treeitem" aria-expanded=some(false) aria-invalid=some(false) testId="lit-false"
      input type="checkbox" checked=false aria-checked=none testId="cb-none"
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        out.js.contains(",\"aria-expanded\",()=>s_0())"),
        "{}",
        out.js
    );
    assert!(
        out.js.contains(",\"aria-invalid\",()=>s_0())"),
        "{}",
        out.js
    );
    assert!(
        out.js.contains(",\"aria-pressed\",()=>s_0(),1)"),
        "{}",
        out.js
    );
    assert!(
        out.js.contains(",\"aria-expanded\",()=>null)"),
        "{}",
        out.js
    );
    assert!(out.js.contains(",\"aria-invalid\",()=>null)"), "{}", out.js);
    assert!(
        out.js.contains("!0") && out.js.contains("!1"),
        "some(true)/some(false) should lower to JS bools: {}",
        out.js
    );
    assert!(
        !out.js.contains("String(s_0())"),
        "option<bool> must not be stringified before P: {}",
        out.js
    );

    exact_web::link(exact_web_capabilities::ALL);
    let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
    let (mut host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let root = project_for_js_with(host.runner(), host.location(), Some(&tables))
        .unwrap()
        .root;
    let tree = host.runner_mut().document_tree().unwrap();
    let (free, _) = project_tree(
        &tree,
        host.runner(),
        Writing {
            tables: Some(&tables),
            ..Writing::at(host.location())
        },
    )
    .unwrap();
    let tag_of = |html: &str, id: &str| {
        html.split('<')
            .find(|s| s.contains(&format!("data-testid=\"{id}\"")))
            .expect(html)
            .to_owned()
    };
    for html in [&root, &free.root] {
        let dyn_tag = tag_of(html, "dyn");
        for attr in [
            "aria-expanded",
            "aria-invalid",
            "aria-pressed",
            "aria-current",
            "aria-haspopup",
        ] {
            assert!(!dyn_tag.contains(attr), "{attr}: {dyn_tag}");
        }
        let lit_none = tag_of(html, "lit-none");
        assert!(!lit_none.contains("aria-expanded") && !lit_none.contains("aria-invalid"));
        let lit_true = tag_of(html, "lit-true");
        assert!(
            lit_true.contains("aria-expanded=\"true\"")
                && lit_true.contains("aria-invalid=\"true\""),
            "{lit_true}"
        );
        let lit_false = tag_of(html, "lit-false");
        assert!(
            lit_false.contains("aria-expanded=\"false\"")
                && lit_false.contains("aria-invalid=\"false\""),
            "{lit_false}"
        );
        let cb_none = tag_of(html, "cb-none");
        assert!(cb_none.contains("aria-checked=\"false\""), "{cb_none}");
    }
}

/// Issue #2780: `status_sites` must not pair an empty `aria-controls` with an
/// empty `id`, so an unlinked panel's `head status=...` still emits a
/// `statusSubject` guard.
#[test]
fn empty_aria_controls_does_not_suppress_status_subject() {
    let plan = contract::compile(
        r#"fn empty(): string = ""

source page() as shape string
  url "https://example.invalid/page"

component App
  resource page = page() as shape string
  view
    column navigationBack="nav" navigationKey="a"
      row role="tablist"
        button "Empty" role="tab" aria-controls=empty()
        button "Real" role="tab" aria-controls="panel-a"
      column role="tabpanel" id=empty()
        column navigationKey="other"
          if !pending(page)
            head status=404
      column role="tabpanel" id="panel-a"
        column navigationKey="a"
          text "A"
"#,
    )
    .unwrap();
    let has_empty_literal = |prop: exact_kernel::PropId| {
        plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Prop
                && b.id == prop as u16
                && crate::style::literal(&plan, plan.code(b.expr))
                    .and_then(|v| v.as_str().map(str::is_empty))
                    == Some(true)
        })
    };
    assert!(
        has_empty_literal(exact_kernel::PropId::AccessibilityControls)
            && has_empty_literal(exact_kernel::PropId::Id),
        "test must fold empty() to a literal empty string in the plan"
    );
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        out.js.contains("statusSubject("),
        "empty aria-controls must not pair with empty id to suppress statusSubject:\n{}",
        out.js
    );
}

#[test]
fn constant_computed_out_of_range_set_numbers_emit_runtime_guards() {
    let plan = contract::compile(
        r#"fn zero(): number = 0
fn bad(): number = -2

component App
  view
    column role="listbox" aria-label="Fruits"
      text "Apple" role="option" aria-posinset=zero() aria-setsize=100
      text "Pear" role="option" aria-posinset=2 aria-setsize=bad()
      Child()

component Child
  state place = 0
  view
    text "Plum" role="option" aria-posinset=place aria-setsize=50
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(!out.js.contains("\"aria-posinset\":\"0\""), "{}", out.js);
    assert!(!out.js.contains("\"aria-setsize\":\"-2\""), "{}", out.js);
    assert!(out.js.contains("\"aria-setsize\":\"100\""), "{}", out.js);
    assert!(out.js.contains("\"aria-posinset\":\"2\""), "{}", out.js);
    assert!(out.js.contains("\"aria-setsize\":\"50\""), "{}", out.js);
    assert!(
        out.js.contains("P(v0,\"aria-posinset\"")
            && out.js.contains("P(v0,\"aria-setsize\"")
            && out.js.contains("invalid aria-posinset value")
            && out.js.contains("invalid aria-setsize value"),
        "{}",
        out.js
    );
    // A metered expression validates its set number inside `tg(...)` so a trap unsets once
    // without also passing the trap handler's `null` through the range guard.
    let metered = contract::compile(
        "component App\n  state n = 5\n  view\n    text \"Apple\" role=\"option\" aria-posinset=range(n).length\n",
    )
    .unwrap();
    let metered_js = crate::emit::emit(&metered, false, false).unwrap().js;
    assert!(
        metered_js.contains("P(e0,\"aria-posinset\",tg("),
        "{metered_js}"
    );
    assert!(
        metered_js.contains("invalid aria-posinset value"),
        "{metered_js}"
    );
}

#[test]
fn omitted_set_numbers_emit_po_only_in_plans_that_use_them() {
    let plain = contract::compile("component App\n  view\n    text \"Hi\"\n").unwrap();
    let plain_js = crate::emit::emit(&plain, false, false).unwrap().js;
    assert!(!plain_js.contains("Po("), "{plain_js}");

    let branched = contract::compile(
        r#"component App
  state mode = "a" persist
  view
    column role="listbox"
      if mode == "a"
        text "Apple" role="option" aria-posinset=5 aria-setsize=100
      else
        text "Apple" role="option" aria-setsize=-1
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&branched, false, false).unwrap().js;
    assert!(js.contains("Po(v0,[\"aria-posinset\"])"), "{js}");
    let served_arm = js
        .split_once("\"aria-posinset\":\"5\"")
        .expect("served arm")
        .1;
    let served_end = served_arm.find("},").unwrap_or(served_arm.len());
    assert!(!served_arm[..served_end].contains("Po("), "{js}");
}

#[test]
fn row_numbers_emit_guards_and_adoption_clears_them_where_omitted() {
    let plan = contract::compile(
        r#"fn bad(): number = -1

component App
  state mode = "a" persist
  state index = 40
  view
    column
      if mode == "a"
        table aria-rowcount=100
          tr aria-rowindex=index
            td
              text "A"
      else
        table
          tr
            td
              text "A"
      column role="grid" aria-rowcount=bad()
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(js.contains("\"aria-rowcount\":\"100\""), "{js}");
    assert!(!js.contains("\"aria-rowcount\":\"-1\""), "{js}");
    assert!(
        js.contains("invalid aria-rowcount value") && js.contains("invalid aria-rowindex value"),
        "{js}"
    );
    // A node clears the numbers it omits: the plain arm's both, the
    // numbered `tr` the count it never binds.
    assert!(
        js.contains(",[\"aria-rowcount\",\"aria-rowindex\"])")
            && js.contains(",[\"aria-rowcount\"])"),
        "{js}"
    );
}

#[test]
fn aria_mixed_multiselectable_readonly_and_roledescription_emit_cleanly() {
    let plan = contract::compile(
        r#"component App
  state desc = "slide"
  state mode = "mixed"
  view
    column
      button "Select all" role="checkbox" aria-checked="mixed"
      button "Dyn" role="checkbox" aria-checked=mode
      column role="listbox" aria-multiselectable=true aria-readonly=true
        text "Apple" role="option" aria-selected=true
      section aria-label="Intro" aria-roledescription="slide"
      section aria-label="Dyn" aria-roledescription=desc
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    for needle in [
        "\"aria-checked\":\"mixed\"",
        "\"aria-multiselectable\":\"true\"",
        "\"aria-readonly\":\"true\"",
        "\"aria-roledescription\":\"slide\"",
        "v.trim()===\"\"?null:v",
    ] {
        assert!(js.contains(needle), "{needle}: {js}");
    }
}

#[test]
fn link_href_and_role_admission_matches_design_matrix() {
    // expo/exact#2782: unauthored empty/missing links emit no `role="link"`; authored
    // `role="link"` survives refused literals (with a build warning naming `href`) and
    // host-projected modal/grip roles; unusual literals match bound URL admission.
    let plan = contract::compile(
        r#"component App
  state url = "/docs"
  state rows = ["a"]
  action moved(item: string, before: option<string>)
    rows = rows
  view
    column
      link testId="bare"
        text "Bare"
      link href="" testId="empty"
        text "Empty"
      link href="ftp://example.com/" role="link" testId="refused-authored"
        text "FTP"
      link href="http://[a]/invalid" testId="bad-v6"
        text "BadV6"
      link href="http:?section=home" role="link" testId="scheme-dep"
        text "Query"
      link href=url role="link" navigationKey="m1" navigationPresentation="modal" testId="modal-link"
        text "Modal"
      list id="rows" virtualized=true estimated-item-height=40 height=200 reorderdrop=moved
        for item in rows key=item
          row height=40
            link href=url role="link" reorderFor="rows" testId="grip-link"
              text "Grip"
"#,
    )
    .unwrap();
    let emitted = crate::emit::emit(&plan, false, false).unwrap();
    let js = &emitted.js;
    let node_frag = |tid: &str| {
        let before = js
            .split(&format!("\"data-testid\":\"{tid}\""))
            .next()
            .unwrap_or_else(|| panic!("missing {tid}: {js}"));
        let start = before.rfind("h(").unwrap();
        let after = &js[start..];
        let end = after.find(");").unwrap_or(after.len());
        &after[..end]
    };
    // Unauthored `link` and `link href=""` carry no `role="link"`.
    assert!(!node_frag("bare").contains("\"role\":\"link\""), "{js}");
    assert!(!node_frag("empty").contains("\"role\":\"link\""), "{js}");
    // Refused literal `href` with authored `role="link"` keeps `role="link"`, drops `href`, and warns.
    let refused_frag = node_frag("refused-authored");
    assert!(
        refused_frag.contains("\"role\":\"link\"") && !refused_frag.contains("\"href\":"),
        "{refused_frag}\nfull:\n{js}"
    );
    assert!(
        emitted
            .warnings
            .iter()
            .any(|w| w.contains("href") && w.contains("ftp://example.com/")),
        "{:?}",
        emitted.warnings
    );
    // Invalid IPv6 literal drops `href`, `target`, and `rel` and warns.
    let bad_v6 = node_frag("bad-v6");
    assert!(
        !bad_v6.contains("\"href\":")
            && !bad_v6.contains("\"target\":")
            && !bad_v6.contains("\"rel\":"),
        "{bad_v6}"
    );
    assert!(
        emitted
            .warnings
            .iter()
            .any(|w| w.contains("href") && w.contains("http://[a]/invalid")),
        "{:?}",
        emitted.warnings
    );
    // Scheme-dependent literal defers to runtime `href` validation with no static `target`/`rel`.
    let scheme_dep = node_frag("scheme-dep");
    assert!(
        !scheme_dep.contains("\"href\":")
            && !scheme_dep.contains("\"target\":")
            && !scheme_dep.contains("\"rel\":"),
        "{scheme_dep}"
    );
    assert!(
        js.contains("\"href\",()=>\"http:?section=home\",\"link\""),
        "{js}"
    );
    // Modal route root and reorder grip with authored `role="link"` keep static `role="link"`.
    for tid in ["modal-link", "grip-link"] {
        let frag = node_frag(tid);
        assert!(frag.contains("\"role\":\"link\""), "{tid}: {frag}\n{js}");
    }
}

#[test]
fn bound_panel_href_preserves_authored_and_default_tabindex() {
    let plan = contract::compile(
        r#"component App
  state url = "/first"
  state ti = -1
  view
    column
      link id="authored" href=url target="hud" windowKind="panel" tabindex=-1 testId="authored"
        text "Authored"
      link id="default" href=url target="hud" windowKind="panel" testId="default"
        text "Default"
      link id="bound" href=url target="hud" windowKind="panel" tabindex=ti testId="bound"
        text "Bound"
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let node_frag = |tid: &str| -> &str {
        let marker = format!("\"data-testid\":\"{tid}\"");
        let pos = js
            .find(&marker)
            .unwrap_or_else(|| panic!("no {tid}:\n{js}"));
        let start = js[..pos].rfind("h(").unwrap_or(0);
        let end = js[pos..].find(");").map_or(js.len(), |n| pos + n);
        &js[start..end]
    };
    assert!(
        node_frag("authored").contains("\"tabindex\":\"-1\""),
        "{}",
        node_frag("authored")
    );
    assert!(
        node_frag("default").contains("\"tabindex\":\"0\""),
        "{}",
        node_frag("default")
    );
    assert!(
        !node_frag("bound").contains("\"tabindex\":"),
        "{}",
        node_frag("bound")
    );
    // PanelHref never emits a `P(e, "tabindex", ...)` binding from `url`;
    // only the explicitly bound `tabindex=ti` emits one, with `"0"` fallback.
    let tabindex_bindings: Vec<&str> = js
        .match_indices(",\"tabindex\",")
        .map(|(at, _)| &js[at.saturating_sub(8)..(at + 40).min(js.len())])
        .collect();
    assert_eq!(tabindex_bindings.len(), 1, "{tabindex_bindings:?}\n{js}");
    assert!(
        tabindex_bindings[0].contains("s_1"),
        "{tabindex_bindings:?}\n{js}"
    );
    assert!(
        tabindex_bindings[0].contains(",\"0\")"),
        "{tabindex_bindings:?}\n{js}"
    );
}
