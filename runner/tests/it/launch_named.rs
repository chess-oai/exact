//! @ref LLP 1038 D5 — `routes <slot> launch=(…)`: a launch that no link,
//! page or window named opens where the app's stored states say, before any
//! initializer or resource argument reads the router.
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::time::{launching_with, Launch};
use exact_runner::{DataError, DataSource, Runner};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Asked(Rc<RefCell<Vec<String>>>);
impl DataSource for Asked {
    fn query(&mut self, _: &str, args: &[Value]) -> Result<Value, DataError> {
        let id = args.first().and_then(Value::as_str).unwrap_or_default();
        self.0.borrow_mut().push(id.to_owned());
        Ok(Value::record(vec![Value::str(&format!("thread {id}"))]))
    }
}

const SOURCE: &str = r#"routes nav launch=(open and selected != "" ? path("thread", selected) : "")
  inbox "/"
    thread "/conversations/:id"
shape Thread
  title: string
component App
  state selected = "" persist
  state open = false persist
  state shownAtBoot = top(nav).url
  resource thread = thread(top(nav).params.id) as shape Thread
  view
    text thread.title
"#;

fn boot(source: &str, stored: &[(&str, &str)], launch: Launch, at: &str) -> (Runner<Asked>, Asked) {
    let asked = Asked::default();
    let plan = contract::compile(source).unwrap();
    let snapshot = stored
        .iter()
        .map(|(k, v)| (format!("exact.state.{k}"), v.as_bytes().to_vec()))
        .collect();
    let runner = launching_with(launch, || {
        Runner::boot_stored(
            plan,
            asked.clone(),
            Kernel::with_monospace(),
            snapshot,
            Default::default(),
            at,
        )
        .unwrap()
    });
    (runner, asked)
}

fn start() -> Launch {
    Launch {
        start: true,
        ..Launch::NONE
    }
}

fn top(r: &Runner<Asked>) -> String {
    exact_route::top(&r.carry().router.unwrap().1)
        .unwrap()
        .url
        .clone()
}

const OPEN: &[(&str, &str)] = &[("selected", "\"alex\""), ("open", "true")];

#[test]
fn a_launch_nothing_named_opens_where_the_stored_states_say_before_anything_reads_the_router() {
    let (r, asked) = boot(SOURCE, OPEN, start(), "/");
    assert_eq!(top(&r), "/conversations/alex");
    assert!(r.launch_named());
    assert_eq!(
        r.slot("shownAtBoot"),
        Some(&Value::str("/conversations/alex"))
    );
    assert_eq!(
        *asked.0.borrow(),
        ["alex"],
        "the resource is asked once, at the place"
    );
    // Unstored states read as their initializers do, and name no place.
    let (r, _) = boot(SOURCE, &[], start(), "/");
    assert_eq!(top(&r), "/");
    assert!(!r.launch_named());
    let (r, _) = boot(SOURCE, &[("selected", "\"alex\"")], start(), "/");
    assert_eq!(top(&r), "/");
}

#[test]
fn a_link_a_page_a_window_or_a_rooted_launch_is_not_replaced() {
    // A link, or a page: the host gave the location.
    for launch in [
        Launch {
            external_launch: true,
            ..Launch::NONE
        },
        Launch::NONE,
    ] {
        let (r, _) = boot(SOURCE, OPEN, launch, "/");
        assert_eq!(top(&r), "/");
        assert!(!r.launch_named());
    }
    // A window other than the first, and a window opened at a route.
    for launch in [
        Launch {
            window_name: Some("second".into()),
            ..start()
        },
        Launch {
            rooted: true,
            ..start()
        },
    ] {
        let (r, _) = boot(SOURCE, OPEN, launch, "/");
        assert_eq!(top(&r), "/");
    }
    // A reload's carried router wins.
    let (first, _) = boot(SOURCE, &[], start(), "/");
    let carried = first.carry();
    let plan = contract::compile(SOURCE).unwrap();
    let r = launching_with(start(), || {
        Runner::boot_carrying(
            plan,
            Asked::default(),
            Kernel::with_monospace(),
            &carried,
            Default::default(),
            "/",
        )
        .unwrap()
    });
    assert_eq!(top(&r), "/");
}

#[test]
fn a_place_no_route_opens_or_a_failure_leaves_the_start_and_says_so() {
    let named = |location: &str| {
        SOURCE.replacen(
            r#"launch=(open and selected != "" ? path("thread", selected) : "")"#,
            &format!("launch=({location})"),
            1,
        )
    };
    for (location, journaled) in [
        (r#""""#, false),
        (r#""/nowhere""#, true),
        (r#""/conversations/a\nb""#, true),
        (r#"path("thread", open ? "" : selected)"#, true),
    ] {
        let (r, _) = boot(&named(location), OPEN, start(), "/");
        assert_eq!(top(&r), "/", "{location}");
        assert!(!r.launch_named());
        assert_eq!(
            r.journal().any(|l| l.contains("`launch=`")),
            journaled,
            "{location}: {:?}",
            r.journal().collect::<Vec<_>>()
        );
    }
    // A table with `notfound` opens no "Page not found" in its place.
    let source = named(r#""/nowhere""#).replacen(
        "    thread \"/conversations/:id\"\n",
        "    thread \"/conversations/:id\"\n  notfound\n",
        1,
    );
    let (r, _) = boot(&source, OPEN, start(), "/");
    assert_eq!(top(&r), "/");
}

#[test]
fn launch_reads_only_states_that_start_without_the_router() {
    let refused = |launch: &str, extra: &str| {
        let source = SOURCE
            .replacen(
                r#"launch=(open and selected != "" ? path("thread", selected) : "")"#,
                &format!("launch=({launch})"),
                1,
            )
            .replacen("  view\n", &format!("{extra}  view\n"), 1);
        contract::compile(&source).unwrap_err().id
    };
    assert_eq!(refused("top(nav).url", ""), "type-initializer-scope");
    assert_eq!(refused("shownAtBoot", ""), "type-initializer-scope");
    assert_eq!(
        refused("named", "  derive named = selected\n"),
        "type-initializer-scope"
    );
    assert_eq!(refused("thread", ""), "type-initializer-scope");
    assert_eq!(refused("open", ""), "type-route-launch");
    assert!(contract::compile(SOURCE).is_ok());
}
