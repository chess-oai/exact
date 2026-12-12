//! @ref LLP 1038 §3 (a traversal's `go`), D7 — a Back or Forward of the
//! web's session history reaches the runner with its entry's stamp
//! (`Event::Traversal`, `Runner::host_go`), which only the input's own action
//! takes.
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_route::{Traversal, Traversed};
use exact_runner::{DataError, DataSource, Event, InputCommit, LaunchedEntry, Runner};

#[derive(Default)]
struct Data;
impl DataSource for Data {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Unit)
    }
}

const APP: &str = r#"routes nav
  home "/"
    a "/a"
    b "/b"
    c "/c"

component App
  state armed = false
  task soon when armed
    after(1000, jump)
  action arm
    armed = true
  action jump
    armed = false
    nav = go(nav, "/a")
  action follow(url: string)
    nav = go(nav, url)
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = go(nav, "/a")
  action cover(url: string)
    nav = push(replace(nav, url), "/b")
  action coverDeep(url: string)
    nav = push(push(replace(nav, url), "/b"), "/a")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="navigation"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          button "Back" id="back" press=back testId=`back-${e.id}`
          button "arm" press=arm testId=`arm-${e.id}`
"#;

/// `/ → /a → /b → /a → /c`, each by `push`
fn boot() -> Runner<Data> {
    let plan = contract::compile(APP).unwrap();
    let mut r = Runner::boot(
        plan,
        Data,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for url in ["/a", "/b", "/a", "/c"] {
        r.act("open", vec![Value::str(url)]).unwrap();
    }
    r.take_router_change();
    r
}

fn ids(r: &Runner<Data>) -> Vec<u64> {
    let router = r.carry().router.unwrap().1;
    exact_route::stack(&router).iter().map(|e| e.id).collect()
}

fn view(r: &Runner<Data>, id: &str) -> exact_kernel::ViewId {
    let key = r.kernel().find_first_by_test_id(id).unwrap();
    r.kernel().node_by_key(key).unwrap().id
}

/// The first `/a`'s entry, delivered from `/c`'s
fn to_first(delivery: u64) -> Traversal {
    Traversal {
        delivery,
        source: 4,
        visit: Some(1),
        tab: "home".into(),
        location: "/a".into(),
        beneath: vec![(0, Some("/".into()))],
    }
}

fn traverse(r: &mut Runner<Data>, view: exact_kernel::ViewId, event: Event, t: Traversal) {
    let event = Event::Traversal(Box::new((event, t)));
    let a = r.dispatch_at_with_receipt(view, event, 0.0, |c| {
        assert!(matches!(c, InputCommit::Committed { .. }), "{c:?}");
    });
    assert!(a.error.is_none(), "{:?}", a.error);
}

#[test]
fn a_back_returns_to_the_entrys_visit_through_navigate_a_press_or_the_runners_own_go() {
    // Unstamped, `go(nav, "/a")` returns to the nearest `/a`
    let mut r = boot();
    assert_eq!(ids(&r), [0, 1, 2, 3, 4]);
    let nav = view(&r, "navigation");
    r.dispatch_at(nav, Event::Navigate("/a".into()), 0.0);
    assert_eq!(ids(&r), [0, 1, 2, 3]);
    assert_eq!(r.take_router_change().unwrap().traversed, None);
    // An entry this document did not write names no visit: the `go` is an
    // ordinary one, and its change is still that delivery's
    let mut r = boot();
    let unowned = Traversal {
        visit: None,
        ..to_first(3)
    };
    let nav = view(&r, "navigation");
    traverse(&mut r, nav, Event::Navigate("/a".into()), unowned);
    assert_eq!(ids(&r), [0, 1, 2, 3]);
    let change = r.take_router_change().unwrap();
    assert_eq!((change.delivery, change.traversed), (Some(3), None));
    // The root's `navigate` with the first `/a`'s stamp, and the authored
    // Back control pressed with it, return to that visit
    for target in ["navigation", "back-4"] {
        let mut r = boot();
        let event = match target {
            "navigation" => Event::Navigate("/a".into()),
            _ => Event::Press,
        };
        let target_view = view(&r, target);
        traverse(&mut r, target_view, event, to_first(9));
        assert_eq!(ids(&r), [0, 1], "{target}");
        let change = r.take_router_change().unwrap();
        let receipt = Traversed {
            delivery: 9,
            top: 1,
            rebound: vec![],
        };
        assert_eq!(
            (change.top, change.traversed, change.delivery),
            (1, Some(receipt), Some(9)),
            "{target}"
        );
    }
    // The runner's own `go` (no `navigate` heard it): Forward to `/b`'s
    // entry makes the visit Back dropped again above the first `/a`
    let mut r = boot();
    assert!(r.host_go("/a", Some(&to_first(1))).unwrap().is_some());
    let forward = Traversal {
        delivery: 2,
        source: 1,
        visit: Some(2),
        tab: "home".into(),
        location: "/b".into(),
        beneath: vec![(0, Some("/".into())), (1, Some("/a".into()))],
    };
    r.take_router_change();
    assert!(r.host_go("/b", Some(&forward)).unwrap().is_some());
    assert_eq!(ids(&r), [0, 1, 5]);
    let receipt = Traversed {
        delivery: 2,
        top: 5,
        rebound: vec![(2, 5)],
    };
    assert_eq!(r.take_router_change().unwrap().traversed, Some(receipt));
    // A traversal to the visit shown changes no value, and still commits,
    // for its receipt
    let here = Traversal {
        delivery: 3,
        source: 5,
        visit: Some(5),
        ..forward
    };
    assert!(r.host_go("/b", Some(&here)).unwrap().is_some());
    assert_eq!(r.take_router_change().unwrap().traversed.unwrap().top, 5);
}

/// Work that falls due before the input runs without its stamp, and so
/// does any later input: an input that no action heard leaves none behind.
/// The input's own change says so, apart from the change before it.
#[test]
fn only_the_inputs_own_action_takes_the_traversal() {
    let mut r = boot();
    let arm = view(&r, "arm-4");
    assert!(r.dispatch_at(arm, Event::Press, 0.0).error.is_none());
    r.take_router_change();
    // The timer is overdue when the Back arrives: its `go(nav, "/a")` runs
    // first and returns to the nearest `/a`; the handler's `go` then finds
    // another top than the stamp's source, and is an ordinary one
    let nav = view(&r, "navigation");
    let event = Event::Traversal(Box::new((Event::Navigate("/b".into()), to_first(1))));
    let a = r.dispatch_at_with_receipt(nav, event, 1500.0, |_| {});
    assert!(a.error.is_none(), "{:?}", a.error);
    assert_eq!(ids(&r), [0, 1, 2]);
    let changes: Vec<_> = std::iter::from_fn(|| r.take_router_change())
        .map(|c| (c.top, c.delivery, c.traversed.is_some()))
        .collect();
    assert_eq!(changes, [(3, None, false), (2, Some(1), false)]);
    // A stamped input whose view hears no `navigate` leaves no stamp for the
    // next input's action
    let mut r = boot();
    let row = view(&r, "arm-4");
    let event = Event::Traversal(Box::new((Event::Navigate("/a".into()), to_first(1))));
    r.dispatch_at_with_receipt(row, event, 0.0, |_| {});
    let nav = view(&r, "navigation");
    r.dispatch_at(nav, Event::Navigate("/a".into()), 0.0);
    assert_eq!(ids(&r), [0, 1, 2, 3]);
}

/// A push over a `replace` of the visit shown names that visit at its whole location, its fragment included, however
/// deep it now stands, so the web's history moves the visit's entry there before it pushes (LLP 1038 D7), and a path
/// change while covered asks for a first-display scroll when back reveals it, once (LLP 1153 D5, D5.1).
#[test]
fn a_push_over_a_replace_names_the_shown_visits_whole_location() {
    let mut r = boot();
    // `/c` takes a fragment; the visit pushed over it takes another path and a fragment; then that one's replace has two
    // pushes over it
    for (action, location, shown) in [
        ("cover", "/c#top", 4),
        ("cover", "/a#x", 5),
        ("coverDeep", "/c", 6),
    ] {
        r.act(action, vec![Value::str(location)]).unwrap();
        let change = r.take_router_change().unwrap();
        assert_eq!(change.previous, Some((shown, location.to_owned())));
    }
    // Pop back through 8 -> 7 -> 6 (path-replaced while covered -> first-display scroll) -> 5 (path+fragment replaced
    // while covered -> first-display fragment scroll), then push and pop back to 5 again (no second scroll).
    assert!(r.host_back(8).unwrap().is_some());
    assert!(!r.take_router_change().unwrap().scroll);
    assert!(r.host_back(7).unwrap().is_some());
    let first_c = r.take_router_change().unwrap();
    assert_eq!(
        (first_c.top, first_c.url.as_str(), first_c.scroll),
        (6, "/c", true)
    );
    assert!(r.host_back(6).unwrap().is_some());
    let first_a = r.take_router_change().unwrap();
    assert_eq!(
        (
            first_a.top,
            first_a.url.as_str(),
            first_a.fragment.as_str(),
            first_a.scroll
        ),
        (5, "/a", "x", true)
    );
    r.act("open", vec![Value::str("/b")]).unwrap();
    r.take_router_change();
    assert!(r.host_back(9).unwrap().is_some());
    let second_a = r.take_router_change().unwrap();
    assert_eq!((second_a.top, second_a.scroll), (5, false));
}

/// On the web, `go` outside a traversal follows without popping to a visit beneath, decided from
/// `BootPlatform::host` before first settlement with no side effect from `set_module_target`, while
/// owned and unowned traversals and `back(nav)` keep their return rules (LLP 1038 §3, LLP 1115.000 D4.3).
#[test]
fn on_the_web_go_follows_unless_answering_a_traversal_and_decides_at_boot() {
    let plan = contract::compile(
        r#"routes nav
  tab home "/"
    t "/t/:id"
      details "/t/:id/details"
  tab search "/search"

component App
  state probe = depth(go(nav, "/"))
  action follow(url: string)
    nav = go(nav, url)
  action pop
    nav = back(nav)
  action pick(tab: string)
    nav = select(nav, tab)
  view
    text `${probe}`
"#,
    )
    .unwrap();
    let boot_on = |platform: exact_runner::page::Platform, loc: &str| {
        platform.boot(|| {
            Runner::boot(
                plan.clone(),
                Data,
                Kernel::with_monospace(),
                Default::default(),
                loc,
            )
            .unwrap()
        })
    };
    let urls = |r: &Runner<Data>| -> Vec<String> {
        let Some(Value::Record(router)) = r.slot("nav") else {
            panic!("missing nav");
        };
        let tab_name = router[0].as_str().unwrap();
        let Value::List(tabs) = &router[1] else {
            panic!("tabs");
        };
        tabs.iter()
            .find_map(|t| {
                let Value::Record(t) = t else { return None };
                if t[0].as_str()? != tab_name {
                    return None;
                }
                let Value::List(stack) = &t[1] else {
                    return None;
                };
                Some(
                    stack
                        .iter()
                        .map(|e| match e {
                            Value::Record(f) => f[2].as_str().unwrap().to_owned(),
                            _ => panic!("entry"),
                        })
                        .collect(),
                )
            })
            .unwrap()
    };
    let tab_of = |r: &Runner<Data>| -> String {
        let Some(Value::Record(router)) = r.slot("nav") else {
            panic!("missing nav");
        };
        router[0].as_str().unwrap().to_owned()
    };

    // Boot-time expression evaluates `go` under web policy BEFORE first settlement.
    let mut r = boot_on(exact_runner::page::Platform::Web, "/t/1/details");
    assert_eq!(r.slot("probe"), Some(&Value::Number(4.0)));
    // A link or action `go` to a visit beneath adds a fresh visit instead of popping.
    r.act("follow", vec![Value::str("/")]).unwrap();
    assert!(r.host_go("/t/1", None).unwrap().is_some());
    assert_eq!(urls(&r), ["/", "/t/1", "/t/1/details", "/", "/t/1"]);
    // The top's own location adds nothing, and another tab's top is selected.
    r.take_router_change();
    r.act("follow", vec![Value::str("/t/1")]).unwrap();
    assert!(r.take_router_change().is_none());
    r.act("follow", vec![Value::str("/search")]).unwrap();
    assert_eq!((tab_of(&r).as_str(), urls(&r).len()), ("search", 1));
    r.act("pick", vec![Value::str("home")]).unwrap();
    // Changing module target never overrides the boot-time web routing policy.
    r.set_module_target("macos");
    r.act("follow", vec![Value::str("/t/1/details")]).unwrap();
    assert_eq!(
        urls(&r),
        ["/", "/t/1", "/t/1/details", "/", "/t/1", "/t/1/details"]
    );
    // An owned traversal restores its stamped visit by id.
    let before = ids(&r);
    let stamp = Traversal {
        delivery: 1,
        source: *before.last().unwrap(),
        visit: Some(before[2]),
        tab: "home".into(),
        location: "/t/1/details".into(),
        beneath: vec![
            (before[0], Some("/".into())),
            (before[1], Some("/t/1".into())),
        ],
    };
    assert!(r.host_go("/t/1/details", Some(&stamp)).unwrap().is_some());
    assert_eq!(ids(&r), before[..3]);
    // Redirecting an owned traversal to another URL (even one beneath) follows instead of popping.
    let redirect = Traversal {
        delivery: 2,
        source: before[2],
        visit: Some(before[1]),
        tab: "home".into(),
        location: "/t/1".into(),
        beneath: vec![(before[0], Some("/".into()))],
    };
    assert!(r.host_go("/", Some(&redirect)).unwrap().is_some());
    assert_eq!(urls(&r), ["/", "/t/1", "/t/1/details", "/"]);
    // An unowned reload traversal (no visit id) to its matching URL still pops by URL.
    let top_now = *ids(&r).last().unwrap();
    let unowned = Traversal {
        delivery: 3,
        source: top_now,
        visit: None,
        tab: String::new(),
        location: "/t/1".into(),
        beneath: Vec::new(),
    };
    assert!(r.host_go("/t/1", Some(&unowned)).unwrap().is_some());
    assert_eq!(urls(&r), ["/", "/t/1"]);
    // `back(nav)` still pops on the web.
    r.act("pop", vec![]).unwrap();
    assert_eq!(urls(&r), ["/"]);

    // Native hosts keep `go`'s URL pop at boot and afterward, unaffected by `set_module_target("web")`.
    let mut native = boot_on(exact_runner::page::Platform::Macos, "/t/1/details");
    assert_eq!(native.slot("probe"), Some(&Value::Number(1.0)));
    native.set_module_target("web");
    native.act("follow", vec![Value::str("/t/1")]).unwrap();
    assert_eq!(urls(&native), ["/", "/t/1"]);
}

#[test]
fn navigate_calling_open_answers_back_and_forward_traversals_and_rebinds_dropped_visits() {
    const OPEN_NAV: &str = r#"routes nav
  sections "/"
    demo "/demo/:section"
      safe "/demo/:section/:scenario"

component App
  state redirectTo = ""
  action setRedirect(url: string)
    redirectTo = url
  action follow(url: string)
    nav = redirectTo != "" ? open(nav, redirectTo) : open(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="navigation"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          text e.url
"#;
    let plan = contract::compile(OPEN_NAV).unwrap();
    let mut r = exact_runner::page::Platform::Web.boot(|| {
        Runner::boot(
            plan,
            Data,
            Kernel::with_monospace(),
            Default::default(),
            "/demo/safe-areas/toolbar",
        )
        .unwrap()
    });
    assert_eq!(ids(&r), [0, 1, 2]);
    let nav = view(&r, "navigation");
    // Sidebar link click (non-traversal) replaces /demo/safe-areas/toolbar with /demo/typography.
    r.dispatch_at(nav, Event::Navigate("/demo/typography".into()), 0.0);
    assert_eq!(ids(&r), [0, 3]);
    assert_eq!(r.take_router_change().unwrap().traversed, None);

    // Browser Back to the dropped /demo/safe-areas/toolbar entry rebinds [1, 2] -> [4, 5].
    let back = Traversal {
        delivery: 10,
        source: 3,
        visit: Some(2),
        tab: "sections".into(),
        location: "/demo/safe-areas/toolbar".into(),
        beneath: vec![(0, Some("/".into())), (1, Some("/demo/safe-areas".into()))],
    };
    traverse(
        &mut r,
        nav,
        Event::Navigate("/demo/safe-areas/toolbar".into()),
        back,
    );
    assert_eq!(ids(&r), [0, 4, 5]);
    let change = r.take_router_change().unwrap();
    assert_eq!(change.delivery, Some(10));
    assert_eq!(
        change.traversed,
        Some(Traversed {
            delivery: 10,
            top: 5,
            rebound: vec![(1, 4), (2, 5)],
        })
    );

    // Browser Forward back to the dropped /demo/typography entry rebinds [3] -> [6].
    let forward = Traversal {
        delivery: 11,
        source: 5,
        visit: Some(3),
        tab: "sections".into(),
        location: "/demo/typography".into(),
        beneath: vec![(0, Some("/".into()))],
    };
    traverse(
        &mut r,
        nav,
        Event::Navigate("/demo/typography".into()),
        forward,
    );
    assert_eq!(ids(&r), [0, 6]);
    let change = r.take_router_change().unwrap();
    assert_eq!(change.delivery, Some(11));
    assert_eq!(
        change.traversed,
        Some(Traversed {
            delivery: 11,
            top: 6,
            rebound: vec![(3, 6)],
        })
    );

    // Redirecting to a different URL during a traversal still uses ordinary `open` with no receipt.
    r.act("setRedirect", vec![Value::str("/demo/hdr")]).unwrap();
    let redirected = Traversal {
        delivery: 12,
        source: 6,
        visit: Some(5),
        tab: "sections".into(),
        location: "/demo/safe-areas/toolbar".into(),
        beneath: vec![(0, Some("/".into())), (4, Some("/demo/safe-areas".into()))],
    };
    traverse(
        &mut r,
        nav,
        Event::Navigate("/demo/safe-areas/toolbar".into()),
        redirected,
    );
    let change = r.take_router_change().unwrap();
    assert_eq!(change.url, "/demo/hdr");
    assert_eq!(change.traversed, None);
}

#[test]
fn launch_emits_ordered_entry_visit_map_with_fragments_tabs_holes_and_duplicates() {
    let tabbed = r#"routes nav
  tab home "/"
    a "/a"
    b "/b"
  tab more "/more"
    x "/more/x"

component Tabs
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="navigation"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
"#;
    let plan = contract::compile(tabbed).unwrap();
    let launch_str = "/\n/a\n/a#notes\n/more\n/more/x\n/a\n/b";
    let mut r = Runner::boot(
        plan,
        Data,
        Kernel::with_monospace(),
        Default::default(),
        launch_str,
    )
    .unwrap();
    let boot = r.take_router_change().unwrap();
    assert_eq!(boot.url, "/b");
    assert_eq!(boot.tab, "home");
    assert_eq!(
        boot.launched,
        vec![
            Some(LaunchedEntry {
                id: 0,
                url: "/".into(),
                tab: "home".into(),
                beneath: vec![],
                under: vec![],
            }),
            Some(LaunchedEntry {
                id: 2,
                url: "/a".into(),
                tab: "home".into(),
                beneath: vec![0],
                under: vec!["/".into()],
            }),
            Some(LaunchedEntry {
                id: 2,
                url: "/a#notes".into(),
                tab: "home".into(),
                beneath: vec![0],
                under: vec!["/".into()],
            }),
            Some(LaunchedEntry {
                id: 1,
                url: "/more".into(),
                tab: "more".into(),
                beneath: vec![],
                under: vec![],
            }),
            Some(LaunchedEntry {
                id: 3,
                url: "/more/x".into(),
                tab: "more".into(),
                beneath: vec![1],
                under: vec!["/more".into()],
            }),
            Some(LaunchedEntry {
                id: 2,
                url: "/a".into(),
                tab: "home".into(),
                beneath: vec![0],
                under: vec!["/".into()],
            }),
        ]
    );
    // Jumping back to the `/a` entry (shared with `/a#notes`) clears `#notes` and emits no `launched`.
    let a = boot.launched[1].as_ref().unwrap();
    let back = Traversal {
        delivery: 1,
        source: boot.top,
        visit: Some(a.id),
        tab: a.tab.clone(),
        location: a.url.clone(),
        beneath: a
            .beneath
            .iter()
            .zip(&a.under)
            .map(|(id, u)| (*id, Some(u.clone())))
            .collect(),
    };
    let nav = view(&r, "navigation");
    traverse(&mut r, nav, Event::Navigate("/a".into()), back);
    let after = r.take_router_change().unwrap();
    assert_eq!(
        (after.top, after.url.as_str(), after.fragment.as_str()),
        (2, "/a", "")
    );
    assert!(after.launched.is_empty());

    // Without a navigation root (no synthesized notfound), unmatched entries leave `None` holes in place.
    let no_notfound = r#"routes nav
  home "/"
    a "/a"
    b "/b"

component Plain
  view
    text top(nav).url
"#;
    let mut holes = Runner::boot(
        contract::compile(no_notfound).unwrap(),
        Data,
        Kernel::with_monospace(),
        Default::default(),
        "/\n/missing\n/a\n/a#notes\n/b",
    )
    .unwrap();
    assert_eq!(
        holes.take_router_change().unwrap().launched,
        vec![
            Some(LaunchedEntry {
                id: 0,
                url: "/".into(),
                tab: "home".into(),
                beneath: vec![],
                under: vec![],
            }),
            None,
            Some(LaunchedEntry {
                id: 1,
                url: "/a".into(),
                tab: "home".into(),
                beneath: vec![0],
                under: vec!["/".into()],
            }),
            Some(LaunchedEntry {
                id: 1,
                url: "/a#notes".into(),
                tab: "home".into(),
                beneath: vec![0],
                under: vec!["/".into()],
            }),
        ]
    );

    // Duplicate visits on one tab get distinct visit ids in launch order.
    let single = contract::compile(APP).unwrap();
    let mut dup = Runner::boot(
        single,
        Data,
        Kernel::with_monospace(),
        Default::default(),
        "/\n/a\n/a#notes\n/b\n/a\n/c",
    )
    .unwrap();
    let dup_boot = dup.take_router_change().unwrap();
    let pairs: Vec<(u64, &str)> = dup_boot
        .launched
        .iter()
        .map(|e| {
            let e = e.as_ref().unwrap();
            (e.id, e.url.as_str())
        })
        .collect();
    assert_eq!(
        pairs,
        vec![(0, "/"), (1, "/a"), (1, "/a#notes"), (2, "/b"), (3, "/a"),]
    );
    assert_eq!(
        dup_boot.launched[4].as_ref().unwrap().beneath,
        vec![0, 1, 2]
    );
}
