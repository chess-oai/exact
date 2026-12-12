//! LLP 1047.002 D2.1 — the navigation behaviours a page leaves out: each one
//! the plan cannot make what it acts on, a bound value counting as every word
//! it could take.

use crate::emit::NAVIGATION as ALL;

const ROOT_ONLY: [&str; 1] = ["NAV_ROOTS"];

/// The behaviours left out of a page whose routes say `route` and hold `body`. It declares
/// its not-found route, whose page the compiler otherwise writes with a header of its own.
fn unused(route: &str, body: &str) -> Vec<&'static str> {
    let source = format!("routes nav\n  home \"/\"\n  notfound\ncomponent App\n  state on = true\n  view\n    main navigationKey=`${{top(nav).id}}` navigationBack=\"back\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}` {route}\n{body}");
    crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
        .unwrap()
        .navigation
}

fn used(route: &str, body: &str) -> Vec<&'static str> {
    let left = unused(route, body);
    ALL.into_iter().filter(|b| !left.contains(b)).collect()
}

const TEXT: &str = "          text \"Card\"\n";
const HEADER: &str = "          header\n            text \"Card\" role=\"heading\"\n";

#[test]
fn a_route_with_nothing_navigation_draws_leaves_every_behaviour_out() {
    assert_eq!(used("", TEXT), ROOT_ONLY);
}

#[test]
fn a_presented_route_links_sheets() {
    for route in [
        "navigationPresentation=\"modal\"",
        "navigationPresentation=\"fullscreen\"",
        "navigationPresentation=(on ? \"modal\" : \"default\")",
    ] {
        assert_eq!(used(route, TEXT), ["NAV_ROOTS", "SHEETS"], "{route}");
    }
    assert_eq!(used("navigationPresentation=\"default\"", TEXT), ROOT_ONLY);
}

#[test]
fn a_tablist_and_a_list_or_split_link_theirs() {
    assert_eq!(
        used("", "          row role=\"tablist\"\n"),
        ["NAV_ROOTS", "TABS"]
    );
    assert_eq!(
        used("", "          row role=(on ? \"tablist\" : \"group\")\n"),
        ["NAV_ROOTS", "TABS"]
    );
    assert_eq!(used("", "          row role=\"group\"\n"), ROOT_ONLY);
    assert_eq!(
        used("", "          list\n            text \"Row\"\n"),
        ["NAV_ROOTS", "SPLITS"]
    );
    assert_eq!(
        used("navigationSplit=\"280\"", TEXT),
        ["NAV_ROOTS", "SPLITS"]
    );
}

/// A header is a route's (routes.js `headerOf`) where its element is the
/// route's child: under a region too, which writes none, but not under another
/// node, as a site's header in a page's column is.
#[test]
fn only_a_routes_own_header_links_the_app_bar() {
    assert_eq!(used("", HEADER), ["NAV_ROOTS", "BARS"]);
    let under = |parent: &str| {
        format!("          {parent}\n            header\n              text \"Card\" role=\"heading\"\n")
    };
    assert_eq!(used("", &under("if on")), ["NAV_ROOTS", "BARS"]);
    assert_eq!(used("", &under("column")), ROOT_ONLY);
    assert_eq!(
        used("navigationBar=\"transparent\"", HEADER),
        ["NAV_ROOTS", "BARS", "CLEAR_BARS"]
    );
    assert_eq!(
        used("navigationBar=(on ? \"transparent\" : \"auto\")", HEADER),
        ["NAV_ROOTS", "BARS", "CLEAR_BARS"]
    );
    assert_eq!(used("navigationBar=\"transparent\"", TEXT), ROOT_ONLY);
}

/// Without a navigation root nothing is projected, so a tablist or a list
/// links nothing, with or without a router.
#[test]
fn a_plan_with_no_navigation_root_leaves_every_behaviour_out() {
    for source in [
        "component App\n  view\n    column\n      row role=\"tablist\"\n      list\n        text \"Row\"\n",
        "routes nav\n  home \"/\"\n  notfound\ncomponent App\n  view\n    column\n      row role=\"tablist\"\n      list\n        text \"Row\"\n",
    ] {
        let plan = contract::compile(source).unwrap();
        assert_eq!(
            crate::emit::emit(&plan, false, false).unwrap().navigation,
            ALL,
            "{source}"
        );
    }
}

/// LLP 1123 D7: a popover route keeps its presentation on the page, literal and bound, with its
/// anchor and arrows, so the web host can present it as a popover of its own
#[test]
fn a_popover_route_keeps_its_presentation() {
    let plan = contract::compile(
        "routes nav\n  home \"/\"\n    pick \"/pick\"\ncomponent App\n  state shown = \"popover\"\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\"\n      button \"Pick\" id=\"pick\"\n      for e in stack(nav) key=e.id\n        if e.name == \"home\"\n          column navigationKey=`${e.id}`\n            text \"Home\"\n        if e.name == \"pick\"\n          column navigationKey=`${e.id}` navigationPresentation=\"popover\" navigationPopoverAnchor=\"pick\" navigationPopoverArrows=\"up left\"\n            text \"Pick\"\n          column navigationKey=\"bound\" navigationPresentation=shown navigationPopoverAnchor=\"pick\"\n            text \"Bound\"\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains("\"navigationPresentation\":\"popover\""),
        "{js}"
    );
    assert!(
        js.contains("\"data-navigationpopoveranchor\":\"pick\""),
        "{js}"
    );
    assert!(
        js.contains("\"data-navigationpopoverarrows\":\"up left\""),
        "{js}"
    );
    assert!(
        js.contains("P(v1,\"navigationPresentation\",()=>s_1())"),
        "a bound presentation is written as it is: {js}"
    );
}

/// LLP 1127 D1: recognized three-column split roots and middle routes emit
/// live stack-row markers (`$st`, `$sm`); two-column and non-split plans emit
/// neither.
#[test]
fn triple_split_emits_stack_row_markers_only_for_recognized_three_column_splits() {
    let triple = contract::compile(
        "routes nav\n  dashboard \"/\"\n    work \"/work\"\n      detail \"/work/:id\"\n    settings \"/settings\"\n  notfound\ncomponent App\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\"\n      for e in stack(nav) key=e.id\n        if e.name == \"dashboard\"\n          column navigationKey=`${e.id}` navigationSplit=\"240\"\n            text \"Dashboard\"\n        else if e.name == \"work\"\n          column navigationKey=`${e.id}` navigationSplit=\"280\"\n            text \"Work\"\n        else if e.name == \"settings\"\n          column navigationKey=`${e.id}`\n            text \"Settings\"\n        else\n          column navigationKey=`${e.id}`\n            text \"Detail\"\n",
    )
    .unwrap();
    let out = crate::emit::emit(&triple, false, false).unwrap();
    assert!(!out.navigation.contains(&"SPLITS"), "{:?}", out.navigation);
    assert!(out.js.contains(".$st="), "expected root marker: {}", out.js);
    assert!(
        out.js.contains(".$sm=[")
            && out.js.contains("\"work\"")
            && out.js.contains("\"dashboard\""),
        "expected middle marker for work/dashboard: {}",
        out.js
    );
    assert!(
        !out.js.contains(",\"settings\",\"dashboard\"]"),
        "non-asking sibling must not carry middle marker: {}",
        out.js
    );

    let double = contract::compile(
        "routes nav\n  dashboard \"/\"\n    work \"/work\"\n  notfound\ncomponent App\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\"\n      for e in stack(nav) key=e.id\n        if e.name == \"dashboard\"\n          column navigationKey=`${e.id}` navigationSplit=\"split\"\n            text \"Dashboard\"\n        else\n          column navigationKey=`${e.id}`\n            text \"Work\"\n",
    )
    .unwrap();
    let out = crate::emit::emit(&double, false, false).unwrap();
    assert!(
        !out.js.contains(".$st="),
        "double split root marker: {}",
        out.js
    );
    assert!(
        !out.js.contains(".$sm="),
        "double split middle marker: {}",
        out.js
    );
}
