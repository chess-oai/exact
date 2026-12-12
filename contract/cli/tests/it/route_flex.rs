//! `lower-route-flex`: a `navigationKey` route that relies on `flex` or
//! `flex-grow` without `position="absolute"` (or `"fixed"`) or a definite
//! `height` expands to its content height on native hosts (which lay each
//! route out in its own block containing block) while still scrolling on the
//! web.

use crate::warnings::warned;

const ID: &str = "lower-route-flex";

fn route_flex_warnings(src: &str) -> Vec<(u32, String)> {
    let (result, warnings) = contract::compile_warned(src);
    if let Err(e) = result {
        panic!("a warning never fails a build: {e}\n{src}");
    }
    assert_eq!(
        warned(src).iter().filter(|(id, _)| id == ID).count(),
        warnings.iter().filter(|w| w.id == ID).count()
    );
    warnings
        .into_iter()
        .filter(|w| w.id == ID)
        .map(|w| (w.span.line, w.message))
        .collect()
}

fn app(route_attrs: &str) -> String {
    format!(
        "component App\n  state active = true\n  view\n    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"\n      column navigationKey=\"home\" {route_attrs} display=\"flex\" flex-direction=\"column\"\n        scroll flex=1 min-height=0 width=\"100%\"\n          box height=2000\n"
    )
}

#[test]
fn repro_and_flex_forms_warn_with_repair() {
    // Exact repro from #3863.
    let repro = "\
component App
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      column navigationKey=\"home\" position=\"relative\" flex=1 min-height=0 width=\"100%\" display=\"flex\" flex-direction=\"column\"
        scroll flex=1 min-height=0 width=\"100%\"
          box height=2000 background-color=\"#eee\"
";
    let got = route_flex_warnings(repro);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 4);
    assert!(
        got[0].1.contains("`flex` on this `column` route")
            && got[0].1.contains("position=\"absolute\" inset=0")
            && got[0].1.contains("height=\"100%\""),
        "{}",
        got[0].1
    );

    for (attrs, prop) in [
        ("flex=1 min-height=0", "`flex`"),
        (
            "position=\"relative\" flex=\"1 1 0%\" min-height=0",
            "`flex`",
        ),
        ("flex=\"1 0 auto\"", "`flex`"),
        ("position=\"sticky\" flex=\"auto\"", "`flex`"),
        ("flex-grow=1 min-height=0", "`flex-grow`"),
        ("height=\"auto\" flex-grow=2", "`flex-grow`"),
        ("flex=(active ? 1 : 0)", "`flex`"),
        ("flex=(active ? \"1 1 0%\" : \"none\")", "`flex`"),
        ("flex-grow=(active ? 1 : 0)", "`flex-grow`"),
        ("flex=0 flex-grow=1", "`flex-grow`"),
    ] {
        let got = route_flex_warnings(&app(attrs));
        assert_eq!(got.len(), 1, "{attrs}: {got:?}");
        assert_eq!(got[0].0, 5, "{attrs}: {got:?}");
        assert!(got[0].1.contains(prop), "{attrs}: {}", got[0].1);
    }
}

#[test]
fn class_and_inlined_component_and_tabbed_routes_warn_once_at_route_line() {
    let via_class = "\
style FlexRoute
  position=\"relative\"
  flex=1
  min-height=0

component App
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      column navigationKey=\"home\" class=FlexRoute
        scroll flex=1 min-height=0
          box height=2000
";
    let got = route_flex_warnings(via_class);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 9);

    let via_component = "\
routes nav
  home \"/\"
  other \"/other\"

component App
  view
    main navigationKey=`${top(nav).id}` width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      for e in stack(nav) key=e.id
        if e.name == \"home\"
          Screen(routeKey=`${e.id}`)
        else
          Screen(routeKey=`${e.id}`)

component Screen
  props
    routeKey: string
  view
    column navigationKey=routeKey position=\"relative\" flex=1 min-height=0
      scroll flex=1 min-height=0
        box height=2000
";
    let got = route_flex_warnings(via_component);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 18);

    let tabbed = "\
routes nav
  tab home \"/\"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      row role=\"tablist\"
        button role=\"tab\" aria-controls=\"panel-home\" aria-selected=true press=pick(\"home\")
          text \"Home\"
      for t in nav.tabs key=t.name
        column role=\"tabpanel\" id=`panel-${t.name}` flex=1 min-height=0
          for e in t.stack key=e.id
            column navigationKey=`${e.id}` flex=1 min-height=0
              scroll flex=1 min-height=0
                box height=2000
";
    let got = route_flex_warnings(tabbed);
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].0, 15);
}

#[test]
fn bounded_positioned_non_growing_or_root_elements_are_silent() {
    for attrs in [
        "position=\"absolute\" inset=0",
        "position=\"absolute\" inset=0 flex=1 min-height=0",
        "position=\"absolute\" flex=1",
        "position=\"fixed\" inset=0 flex=1",
        "position=\"relative\" height=\"100%\" flex=1 min-height=0",
        "position=\"relative\" height=400 flex=1",
        "position=\"relative\" height=\"100dvh\" flex=1",
        "position=\"relative\" height=\"calc(100% - 44px)\" flex=1",
        "position=\"relative\" flex=0",
        "position=\"relative\" flex=\"none\"",
        "position=\"relative\" flex=\"initial\"",
        "position=\"relative\" flex=\"0 1 auto\"",
        "position=\"relative\" flex-grow=0",
        "position=\"relative\" flex=1 flex-grow=0",
        "position=\"relative\" min-height=0",
        "position=(active ? \"absolute\" : \"relative\") flex=1",
        "height=(active ? \"100%\" : \"auto\") flex=1",
    ] {
        let got = route_flex_warnings(&app(attrs));
        assert!(got.is_empty(), "{attrs}: {got:?}");
    }

    let hidden = "\
component App
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      column navigationKey=\"home\" display=\"none\" flex=1
        text \"hidden\"
";
    assert!(route_flex_warnings(hidden).is_empty());

    // Outer navigation root using flex=1 is not a route.
    let outer_root = "\
component App
  view
    column width=\"100%\" height=\"100%\"
      main navigationKey=\"home\" flex=1 min-height=0 display=\"flex\" flex-direction=\"column\"
        column navigationKey=\"home\" position=\"absolute\" inset=0
          scroll flex=1 min-height=0
            box height=2000
";
    assert!(route_flex_warnings(outer_root).is_empty());

    // Static class supplying position="absolute" or height="100%", or overriding
    // a class's flex=1 to 0 or "none", is silent.
    let class_fixes = "\
style FullRoute
  position=\"absolute\"
  inset=0

style FlexOne
  flex=1

component App
  state mode = 0
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      if mode == 0
        column navigationKey=\"home\" class=FullRoute flex=1
          text \"a\"
      else
        if mode == 1
          column navigationKey=\"home\" class=FlexOne flex-grow=0
            text \"b\"
        else
          column navigationKey=\"home\" class=FlexOne flex=\"none\"
            text \"c\"
";
    assert!(route_flex_warnings(class_fixes).is_empty());

    // Exact acceptance comment on the line above the route suppresses it.
    let accepted = "\
component App
  view
    main navigationKey=\"home\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"
      // exact-accept lower-route-flex
      column navigationKey=\"home\" position=\"relative\" flex=1 min-height=0
        scroll flex=1 min-height=0
          box height=2000
";
    assert!(route_flex_warnings(accepted).is_empty());
}
