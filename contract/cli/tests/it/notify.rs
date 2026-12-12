//! `@exact/notifications` (LLP 1133.004 stage 1), the real package linked
//! into the app's `node_modules` as a `file:` dependency installs it: its
//! sends are statements, its click an event on the root, and under the agent
//! its declared substitute lists posts, keeps the app's badge and holds the
//! permission ticket; without the `device.notifications` grant a post is
//! refused before any module sees it.

use crate::source::{boxed, Source};
use exact_runner::{agent, Runner, Value};
use std::path::PathBuf;

struct App(PathBuf);
impl App {
    fn new(name: &str) -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("exact-notify-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("node_modules/@exact")).unwrap();
        let packages = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packages");
        for pkg in ["notifications", "serial"] {
            std::os::unix::fs::symlink(
                packages.join(pkg).canonicalize().unwrap(),
                path.join("node_modules/@exact").join(pkg),
            )
            .unwrap();
        }
        Self(path.canonicalize().unwrap())
    }
    fn compile(&self, body: &str) -> Result<exact_plan::Plan, Vec<contract::CompileError>> {
        let path = self.0.join("app.contract");
        std::fs::write(&path, format!("{HEAD}{body}")).unwrap();
        contract::compile_path_all(&path, false).map(|(plan, _)| plan)
    }
}
impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const HEAD: &str = "use showNotification, closeNotification, setAppBadge, clearAppBadge, notificationStatus, requestNotificationPermission, notificationclick, notificationshow, NotificationStatus, NotificationEvent from \"@exact/notifications\"\n";

const APP: &str = r#"component App
  state opened = ""
  state arrived = ""
  action shown(tag: string, e: NotificationEvent)
    arrived = `${tag} ${e.title}`
    send asked = requestNotificationPermission()
  resource status = notificationStatus() as shape NotificationStatus
  mutation asked as shape NotificationStatus
  action clicked(tag: string, e: NotificationEvent)
    match e.data
      case some(d)
        opened = `${tag} ${d}`
      case none
        opened = tag
  action post
    showNotification(title="Build finished", body="t3", tag="thread-3", silent=true, data="/thread/3")
  action again
    showNotification(title="Build finished again", tag="thread-3", data="/thread/3")
  action later
    showNotification(title="Stretch", tag="stretch", showTrigger=1800000000000)
  action timed(tag: string, title: string, at: number)
    showNotification(title=title, tag=tag, showTrigger=at)
  action route
    showNotification(title="Inbox", tag="inbox", navigate="/inbox")
  action close
    closeNotification(tag="thread-3")
  action count
    setAppBadge(contents=3)
  action flag
    setAppBadge()
  action zero
    setAppBadge(contents=0)
  action badgeOf(n: number)
    setAppBadge(contents=n)
  action clear
    clearAppBadge()
  action ask
    send asked = requestNotificationPermission()
  view
    column notificationclick=clicked notificationshow=shown
      text status.state
      text opened
"#;

struct Grants(&'static str);
impl exact_runner::DataSource for Grants {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }
    fn grants(&self) -> &str {
        self.0
    }
}

const GRANTED: &str = "device.notifications purpose.notifications\n";

fn boot(grants: &'static str) -> (App, Runner<Source>) {
    boot_app(grants, APP)
}

fn boot_app(grants: &'static str, body: &str) -> (App, Runner<Source>) {
    let app = App::new("runner");
    let plan = app.compile(body).unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = Runner::boot(
        plan,
        boxed(Grants(grants)),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // The package has no implementation on Linux or Windows; the status is
    // asked again for the target.
    r.set_module_target("macos");
    let at = r.now_ms();
    r.advance(at).unwrap();
    r.apply_announced();
    (app, r)
}

fn state(r: &Runner<Source>) -> serde_json::Value {
    serde_json::from_str(&agent::handle(r, r#"{"op":"state"}"#)).unwrap()
}

fn logs(r: &Runner<Source>) -> String {
    agent::handle(r, r#"{"op":"logs"}"#)
}

fn tap(r: &mut Runner<Source>, ticket: u64, choice: Option<&str>) -> String {
    let choice = choice
        .map(|c| format!(r#","choice":"{c}""#))
        .unwrap_or_default();
    agent::answer(r, &format!(r#"{{"op":"tap","ticket":{ticket}{choice}}}"#))
        .unwrap()
        .0
}

fn permission(r: &Runner<Source>) -> u64 {
    (r.device_holds().iter())
        .find(|h| h.capability == "permission")
        .unwrap_or_else(|| panic!("no permission ticket: {}", logs(r)))
        .ticket
}

#[test]
fn the_package_compiles_its_sends_as_statements_and_its_click_as_a_root_event() {
    let app = App::new("compile");
    let plan = app.compile(APP).unwrap_or_else(|e| panic!("{e:?}"));
    let events: Vec<String> = (plan.module_events.iter())
        .map(|e| {
            format!(
                "{}.{} {}",
                plan.str(e.extension),
                plan.str(e.declared),
                e.hold
            )
        })
        .collect();
    assert_eq!(
        events,
        [
            "notifications.notificationclick 16",
            "notifications.notificationshow 16"
        ]
    );
    let refused = |body: &str| -> Vec<String> {
        let app = App::new("refused");
        match app.compile(body) {
            Ok(_) => panic!("compiled:\n{body}"),
            Err(all) => all
                .into_iter()
                .map(|e| format!("{} {}", e.id, e.message))
                .collect(),
        }
    };
    let go = |call: &str| {
        format!("component App\n  action go\n    {call}\n  view\n    button press=go\n      text \"go\"\n")
    };
    for (call, want) in [
        (
            "closeNotification(\"stretch\")",
            "contract-module-positional",
        ),
        ("showNotification(body=\"Five minutes\")", "needs `title=…`"),
        (
            "showNotification(title=\"Stretch\", showTrigger=\"7:30\")",
            "type-",
        ),
        (
            "showNotification(title=\"Stretch\", apple.interruptionLevel=\"loud\")",
            "contract-module-argument",
        ),
        (
            r#"showNotification(title="Fern", android.group=3)"#,
            "android.group",
        ),
        (
            r#"showNotification(title="Fern", android.group="")"#,
            "android.group",
        ),
        (
            r#"showNotification(title="Trip", android.groupSummary=false)"#,
            "android.groupSummary requires android.group",
        ),
        (
            r#"showNotification(title="Trip", android.group="trip", android.groupSummary="yes")"#,
            "android.groupSummary",
        ),
        (
            r#"showNotification(title="Trip", android.groupAlertBehavior="children")"#,
            "no word `groupAlertBehavior`",
        ),
    ] {
        let all = refused(&go(call));
        assert!(all.iter().any(|e| e.contains(want)), "{call}: {all:?}");
    }
}

#[test]
fn android_groups_follow_the_tag_and_only_delivered_children_close_with_the_summary() {
    let app = r#"component App
  action post(tag: string, group: string, summary: bool, at: number)
    showNotification(title=tag, tag=tag, android.group=group, android.groupSummary=summary, showTrigger=at)
  action close(tag: string)
    closeNotification(tag=tag)
  action quiet
    showNotification(title="Quiet", tag="quiet", silent=true)
  view
    text "Field trip"
"#;
    let (_app, mut r) = boot_app(GRANTED, app);
    r.set_module_target("android");
    r.set_time(0.0, 0.0).unwrap();
    r.extension_agent(r#"{"op":"prefer","permission":{"notifications":"granted"}}"#)
        .unwrap()
        .1
        .unwrap();
    let post = |r: &mut Runner<Source>, tag, group, summary, at| {
        r.act(
            "post",
            vec![
                Value::str(tag),
                Value::str(group),
                Value::Bool(summary),
                Value::Number(at),
            ],
        )
        .unwrap();
    };
    post(&mut r, "fern", "", false, 0.0);
    assert!(logs(&r).contains("android.group must be a non-empty string"));
    assert_eq!(state(&r)["notifications"], serde_json::json!([]));
    r.act("quiet", vec![]).unwrap();
    post(&mut r, "fern", "field-trip", false, 0.0);
    post(&mut r, "fern", "field-trip", false, 0.0);
    post(&mut r, "summary", "field-trip", true, 0.0);
    post(&mut r, "moss", "field-trip", false, 1000.0);
    let items = |r: &Runner<Source>| state(r)["notifications"].as_array().unwrap().clone();
    let before = items(&r);
    assert_eq!(before.len(), 4);
    assert_eq!(before[0]["android"]["group"], "silent");
    assert_eq!(before[1]["android"]["groupSummary"], false);
    assert_eq!(before[2]["android"]["groupSummary"], true);
    assert_eq!(before[3]["delivered"], false);
    post(&mut r, "summary", "next-trip", true, 500.0);
    assert_eq!(
        items(&r).len(),
        5,
        "the alarm leaves the posted summary active"
    );
    r.act("close", vec![Value::str("summary")]).unwrap();
    r.advance(1000.0).unwrap();
    let after = items(&r);
    assert_eq!(after.len(), 2);
    assert_eq!(after[1]["tag"], "moss");
    assert_eq!(after[1]["android"]["group"], "field-trip");
    assert_eq!(after[1]["delivered"], true);
    post(&mut r, "summary", "field-trip", true, 0.0);
    post(&mut r, "summary", "next-trip", true, 2000.0);
    r.advance(2000.0).unwrap();
    let moved = items(&r);
    assert_eq!(
        moved.len(),
        2,
        "moving the summary dismisses its old children"
    );
    assert_eq!(moved[1]["android"]["group"], "next-trip");
    post(&mut r, "leaf", "next-trip", false, 0.0);
    let summary = moved[1]["ref"].as_u64().unwrap();
    assert!(tap(&mut r, summary, None).contains("notificationclick"));
    assert_eq!(
        items(&r).len(),
        1,
        "tapping the summary also dismisses its posted child"
    );
    for (words, name) in [
        (serde_json::json!({"group": null}), "android.group"),
        (
            serde_json::json!({"group": "trip", "groupSummary": 1}),
            "android.groupSummary",
        ),
        (
            serde_json::json!({"groupAlertBehavior": 2}),
            "android.groupAlertBehavior",
        ),
    ] {
        let body = serde_json::json!({ "extension": "notifications", "send": "showNotification",
            "args": { "title": "Trip", "android": words } });
        let request = exact_runner::Request::native(body.to_string().into_bytes());
        let exact_runner::Dispatch::Run(exact_runner::Work::Now(work)) = r.native_work(&request)
        else {
            panic!("invalid words must be refused immediately");
        };
        let exact_runner::Outcome::Response(response) = work() else {
            panic!("expected a refusal")
        };
        let refusal: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(refusal["error"], "TypeError");
        assert!(
            refusal["message"].as_str().unwrap().contains(name),
            "{refusal}"
        );
    }
    r.set_module_target("ios");
    post(&mut r, "ordinary", "", false, 0.0);
    assert_eq!(items(&r).last().unwrap()["tag"], "ordinary");
}

/// §7 under the agent: the post waits on the permission ticket, then is
/// listed with what it wrote; a tag replaces; `closeNotification` takes it
/// away; the badge is a number, a flag or none; `tap @ref` raises
/// `notificationclick` with the tag and `data`, or opens `navigate`; a post
/// for later is not delivered until the clock passes it.
#[test]
fn the_substitute_lists_posts_holds_the_badge_and_taps_a_click() {
    let (_app, mut r) = boot(GRANTED);
    assert_eq!(state(&r)["notifications"], serde_json::json!([]));
    r.act("post", Vec::new()).unwrap();
    let ticket = permission(&r);
    assert!(tap(&mut r, ticket, Some("allow")).contains("allow"));
    let listed = state(&r)["notifications"].clone();
    assert_eq!(listed[0]["title"], "Build finished", "{listed}");
    assert_eq!(
        (listed[0]["silent"].clone(), listed[0]["data"].clone()),
        (serde_json::json!(true), serde_json::json!("/thread/3"))
    );
    assert_eq!(listed[0]["delivered"], true);
    r.act("again", Vec::new()).unwrap();
    let again = state(&r)["notifications"].clone();
    assert_eq!(
        again.as_array().map(Vec::len),
        Some(1),
        "a tag replaces: {again}"
    );
    assert_eq!(again[0]["title"], "Build finished again");
    r.act("close", Vec::new()).unwrap();
    assert_eq!(state(&r)["notifications"], serde_json::json!([]));
    for (action, badge) in [
        ("count", serde_json::json!(3)),
        ("flag", serde_json::json!("flag")),
        ("zero", serde_json::Value::Null),
        ("count", serde_json::json!(3)),
        ("clear", serde_json::Value::Null),
    ] {
        r.act(action, Vec::new()).unwrap();
        assert_eq!(state(&r)["badge"], badge, "{action}");
    }
    r.act("post", Vec::new()).unwrap();
    let reference = state(&r)["notifications"][0]["ref"].as_u64().unwrap();
    assert!(tap(&mut r, reference, None).contains("notificationclick"));
    r.apply_announced();
    assert!(
        format!("{:?}", r.slot("opened")).contains("thread-3 /thread/3"),
        "{}",
        logs(&r)
    );
    r.act("route", Vec::new()).unwrap();
    let inbox = state(&r)["notifications"][0]["ref"].as_u64().unwrap();
    assert!(tap(&mut r, inbox, None).contains(r#""navigate":"/inbox""#));
    r.act("later", Vec::new()).unwrap();
    let later = state(&r)["notifications"][0].clone();
    assert_eq!(later["delivered"], false, "{later}");
    assert!(tap(&mut r, later["ref"].as_u64().unwrap(), None).contains("not delivered yet"));
    r.act("ask", Vec::new()).unwrap();
    assert!(
        format!("{:?}", r.slot("asked")).contains("granted"),
        "{}",
        logs(&r)
    );
}

#[test]
fn a_presentation_obeys_event_order_and_the_clock_stops_on_an_earlier_request() {
    let app = APP.replace(
        "    match e.data",
        "    showNotification(title=tag, tag=tag)\n    match e.data",
    );
    let (_app, mut r) = boot_app(GRANTED, &app);
    r.set_time(1_799_999_995_000.0, 0.0).unwrap();
    let prefer = |r: &mut Runner<Source>, permission| {
        r.extension_agent(&format!(
            r#"{{"op":"prefer","permission":{{"notifications":"{permission}"}}}}"#
        ))
        .unwrap()
        .1
        .unwrap();
    };
    let click = |r: &mut Runner<Source>, tag| {
        let args = serde_json::json!([tag, {"tag":tag,"title":tag,"data":null,"body":null}]);
        r.raise_module_event(
            "notifications",
            "notificationclick",
            &args.to_string(),
            exact_runner::CallOrigin::App,
        )
        .unwrap();
    };
    prefer(&mut r, "granted");
    click(&mut r, "first");
    r.apply_announced();
    click(&mut r, "second");
    r.apply_announced();
    let journal = logs(&r);
    let handlers: Vec<_> = journal
        .split("heard by ")
        .skip(1)
        .map(|line| line.split('"').next().unwrap())
        .collect();
    assert_eq!(handlers, ["clicked", "shown", "clicked"]);
    r.apply_announced();
    r.act("later", vec![]).unwrap();
    prefer(&mut r, "prompt");
    click(&mut r, "third");
    let jump = r.advance_until_request(5000.0);
    assert!(jump.stopped_on_request);
    assert_eq!(jump.now_ms, 0.0);
    assert_eq!(state(&r)["slots"]["arrived"], "second second");
    r.advance(5000.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "stretch Stretch");
}

#[test]
fn replacing_or_closing_a_pending_reminder_withdraws_its_show() {
    let (_app, mut r) = boot(GRANTED);
    r.set_time(0.0, 0.0).unwrap();
    r.extension_agent(r#"{"op":"prefer","permission":{"notifications":"granted"}}"#)
        .unwrap()
        .1
        .unwrap();
    for (tag, title, at) in [
        ("thread-3", "Closed", 5000.0),
        ("lab", "Old", 5000.0),
        ("lab", "New", 6000.0),
    ] {
        r.act(
            "timed",
            vec![Value::str(tag), Value::str(title), Value::Number(at)],
        )
        .unwrap();
    }
    r.act("close", vec![]).unwrap();
    r.advance(5000.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "");
    r.advance(6000.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "lab New");
}

#[test]
fn the_clock_presents_a_visible_reminder_once_with_device_authority() {
    let (_app, mut r) = boot(GRANTED);
    r.set_time(1_799_999_995_000.0, 0.0).unwrap();
    r.act("later", vec![]).unwrap();
    let ticket = permission(&r);
    tap(&mut r, ticket, Some("allow"));
    r.extension_agent(r#"{"op":"prefer","permission":{"notifications":"prompt"}}"#)
        .unwrap()
        .1
        .unwrap();
    r.advance(4999.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "");
    r.advance(5000.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "stretch Stretch");
    r.advance(6000.0).unwrap();
    let journal = logs(&r);
    assert_eq!(
        journal.matches("notificationshow: heard by shown").count(),
        1,
        "{journal}"
    );
    assert!(
        journal.contains("person-required (device origin)"),
        "{journal}"
    );
    assert!(r.device_holds().is_empty());
}

/// The grant rule moved into the package's admission: without
/// `device.notifications` a post is refused before any module sees it, and
/// the badge, which needs no grant, is set.
#[test]
fn without_the_grant_a_post_is_refused_and_the_badge_is_not() {
    let (_app, mut r) = boot("");
    r.act("post", Vec::new()).unwrap();
    assert!(r.device_holds().is_empty());
    assert!(
        logs(&r).contains(
            "notifications.showNotification: refused, grant-missing (device.notifications)"
        ),
        "{}",
        logs(&r)
    );
    r.act("count", Vec::new()).unwrap();
    assert_eq!(state(&r)["badge"], 3);
}

/// D1's `[EnforceRange] unsigned long long`: a negative count refuses
/// `TypeError` (the declaration's `checks`) and leaves the badge.
#[test]
fn a_negative_badge_count_is_refused() {
    let (_app, mut r) = boot(GRANTED);
    r.act("count", Vec::new()).unwrap();
    r.act("badgeOf", vec![Value::Number(-1.0)]).unwrap();
    assert_eq!(state(&r)["badge"], 3, "a refusal leaves the badge");
    assert!(
        logs(&r).contains("setAppBadge: refused: TypeError"),
        "{}",
        logs(&r)
    );
}

/// §8, D5: on a target the package does not implement (Linux, the terminal,
/// Android, Windows, tvOS) its answerless sends do nothing, are noted once in
/// the journal without a refusal, and the status reads unavailable.
#[test]
fn a_target_with_no_implementation_notes_absence_and_reads_unavailable() {
    let (_app, mut r) = boot(GRANTED);
    r.set_module_target("linux");
    // The status is asked again for the new target.
    let at = r.now_ms();
    r.advance(at).unwrap();
    r.apply_announced();
    r.act("post", Vec::new()).unwrap();
    r.act("post", Vec::new()).unwrap();
    r.act("count", Vec::new()).unwrap();
    r.act("count", Vec::new()).unwrap();
    assert!(r.device_holds().is_empty());
    let s = state(&r);
    assert_eq!(
        (s["notifications"].clone(), s["badge"].clone()),
        (serde_json::json!([]), serde_json::Value::Null)
    );
    assert_eq!(s["resources"]["status"]["available"], false, "{s}");
    let journal = logs(&r);
    for line in [
        "showNotification: not supported on linux, where each call does nothing",
        "setAppBadge: not supported on linux, where each call does nothing",
    ] {
        assert_eq!(journal.matches(line).count(), 1, "{line} in {journal}");
    }
    assert!(!journal.contains("refused"), "{journal}");
}

/// A package only data code calls (issue 20261030): `app.ts` reaches a file
/// that imports `@exact/notifications`, and no Contract file names it. The
/// package is in the plan as a `use` would put it, so under the agent its
/// permission is preferred and data code's post is listed. Without the
/// import it is not in the plan.
#[test]
fn a_package_only_data_code_imports_is_in_the_plan() {
    let app = App::new("data");
    let contract = app.0.join("app.contract");
    std::fs::write(&contract, "component App\n  view\n    text \"t3\"\n").unwrap();
    std::fs::create_dir_all(app.0.join("src/shell")).unwrap();
    std::fs::write(
        app.0.join("app.ts"),
        "import type { Answer } from './app.contract.d.ts';\nimport { notify } from './src/shell/shell-notify.js';\n",
    )
    .unwrap();
    let compile = || {
        contract::compile_path_all(&contract, false)
            .unwrap_or_else(|e| panic!("{e:?}"))
            .0
    };
    let extensions = |plan: &exact_plan::Plan| {
        let mut all: Vec<String> = (plan.modules.iter())
            .map(|m| plan.str(m.extension).to_owned())
            .collect();
        all.dedup();
        all
    };
    assert!(
        extensions(&compile()).is_empty(),
        "no file imports the package yet"
    );
    std::fs::write(
        app.0.join("src/shell/shell-notify.ts"),
        "// import { never } from '@exact/clipboard';\nimport { showNotification } from '@exact/notifications';\nexport const notify = () => showNotification({ title: 'Thread 3 is done' });\n",
    )
    .unwrap();
    assert_eq!(extensions(&compile()), ["notifications"]);
    let graph = contract::source_graph(&contract);
    assert!(graph.errors.is_empty(), "{:?}", graph.errors);
    assert_eq!(graph.packages.len(), 1);
    let package = &graph.packages[0];
    assert_eq!(package.name, "@exact/notifications");
    assert!(graph.consulted.contains(&package.manifest));
    let declaration = package.root.join("exact.json");
    assert!(graph.sources.iter().any(|s| s.path == declaration));
    let mut r = Runner::boot(
        compile(),
        boxed(Grants(GRANTED)),
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.set_module_target("macos");
    let granted = r#"{"op":"prefer","permission":{"notifications":"granted"}}"#;
    r.extension_agent(granted).unwrap().1.unwrap();
    let body = r#"{"extension":"notifications","send":"showNotification","args":{"title":"Thread 3 is done"}}"#;
    let request = exact_runner::Request::native(body.as_bytes().to_vec());
    let exact_runner::Dispatch::Run(work) = r.native_work(&request) else {
        panic!("a module call is work: {}", logs(&r));
    };
    let outcome = match work {
        exact_runner::Work::HttpResponse(_) => panic!("HTTP fixtures require the HTTP executor"),
        exact_runner::Work::Now(work) => work(),
        exact_runner::Work::Later(work) => {
            let (tx, rx) = std::sync::mpsc::channel();
            work(exact_runner::Reply::new(move |o| tx.send(o).unwrap()));
            rx.recv().unwrap()
        }
    };
    assert!(
        matches!(outcome, exact_runner::Outcome::Response(_)),
        "{outcome:?}: {}",
        logs(&r)
    );
    r.apply_announced();
    let listed = state(&r)["notifications"].clone();
    assert_eq!(
        listed[0]["title"],
        "Thread 3 is done",
        "{listed}: {}",
        logs(&r)
    );
}

#[test]
fn a_reminder_cannot_be_tapped_at_a_request_boundary_before_its_show() {
    let app = APP.replace(
        "  view\n",
        "  task first mount\n    after(5000, ask)\n  view\n",
    );
    let (_app, mut r) = boot_app(GRANTED, &app);
    r.set_time(1_799_999_995_000.0, 0.0).unwrap();
    r.extension_agent(r#"{"op":"prefer","permission":{"notifications":"granted"}}"#)
        .unwrap()
        .1
        .unwrap();
    r.act("later", vec![]).unwrap();
    r.extension_agent(r#"{"op":"prefer","permission":{"notifications":"prompt"}}"#)
        .unwrap()
        .1
        .unwrap();
    let jump = r.advance_until_request(5000.0);
    assert!(jump.stopped_on_request);
    let entry = &state(&r)["notifications"][0];
    assert_eq!(entry["delivered"], false);
    assert!(tap(&mut r, entry["ref"].as_u64().unwrap(), None).contains("not delivered yet"));
    r.advance(5000.0).unwrap();
    assert_eq!(state(&r)["slots"]["arrived"], "stretch Stretch");
    assert_eq!(state(&r)["notifications"][0]["delivered"], true);
}

const SHADOWED: &[(&str, &str)] = &[
    ("child.contract", "use clearAppBadge from \"@exact/notifications\"\ncomponent Child\n  action clear\n    clearAppBadge()\n  view\n    text \"c\"\n"),
    ("app.contract", "use Child from \"./child.contract\"\nshape Ok\n  ok: bool\ncomponent App\n  mutation done as shape Ok\n  action go\n    send done = clearAppBadge()\n  view\n    column\n      button \"go\" press=go\n      Child()\n"),
];
const NONE: [&str; 0] = [];

fn check_sent(path: &std::path::Path, plan: &exact_plan::Plan, steps: &[&str]) -> Vec<String> {
    assert!(!steps.is_empty());
    let body = steps.join("\n  expect sent ");
    let file = contract_syntax::parse(&format!("test \"sent\"\n  expect sent {body}\n")).unwrap();
    match contract::check_test_substitutes(path, &file, Some(plan)) {
        Ok(()) => Vec::new(),
        Err(refused) => refused.into_iter().map(|e| e.message).collect(),
    }
}

fn sent_refusals(files: &[(&str, &str)], steps: &[&str]) -> Vec<String> {
    let app = App::new("sent");
    for (rel, body) in files {
        std::fs::write(app.0.join(rel), body).unwrap();
    }
    let path = app.0.join("app.contract");
    let plan = contract::compile_path(&path).unwrap_or_else(|e| panic!("{e:?}"));
    check_sent(&path, &plan, steps)
}

#[test]
fn expect_sent_refuses_module_sends_that_answer_nothing() {
    let badge = "use setAppBadge, clearAppBadge from \"@exact/notifications\"\nuse serialStatus, SerialStatus from \"@exact/serial\"\ncomponent App\n  resource serial = serialStatus() as shape SerialStatus\n  action badge\n    setAppBadge(contents=3)\n    clearAppBadge()\n  view\n    text serial.state\n";
    let steps = [
        "setAppBadge.0.contents == 3",
        "clearAppBadge times >= 1",
        "\"setAppBadge\" times == 0",
        "write times == 0",
    ];
    let mut refused = sent_refusals(&[("app.contract", badge)], &steps);
    let renamed = sent_refusals(SHADOWED, &["clearAppBadge__exact times == 0"]);
    refused.extend(renamed);
    let names = "setAppBadge clearAppBadge setAppBadge write clearAppBadge__exact";
    let why = "action-statement and data-code calls leave no `state.sent` entry";
    assert_eq!(refused.len(), 5, "{refused:#?}");
    for (msg, name) in refused.iter().zip(names.split(' ')) {
        let head = format!("`expect sent {name}`: `{name}` answers nothing: {why}");
        assert!(msg.contains(&head), "{msg}");
        assert!(msg.contains("`expect state`"), "{msg}");
    }
}

#[test]
fn an_app_source_spelled_like_another_files_command() {
    assert_eq!(sent_refusals(SHADOWED, &["clearAppBadge times == 1"]), NONE);
}

#[test]
fn sibling_use_order() {
    let a = "use requestNotificationPermission, NotificationStatus from \"@exact/notifications\"\ncomponent A\n  mutation asked as shape NotificationStatus\n  action ask\n    send asked = requestNotificationPermission()\n  view\n    button \"a\" press=ask\n";
    let b = "use setAppBadge as requestNotificationPermission from \"@exact/notifications\"\ncomponent B\n  action badge\n    requestNotificationPermission(contents=3)\n  view\n    button \"b\" press=badge\n";
    let step = "requestNotificationPermission times == 1";
    for uses in [
        "use A from \"./a.contract\"\nuse B from \"./b.contract\"\n",
        "use B from \"./b.contract\"\nuse A from \"./a.contract\"\n",
    ] {
        let root = format!("{uses}component App\n  view\n    column\n      A()\n      B()\n");
        let files = [
            ("a.contract", a),
            ("b.contract", b),
            ("app.contract", &root),
        ];
        assert_eq!(sent_refusals(&files, &[step]), NONE);
    }
}

#[test]
fn an_alias_spelled_like_a_linked_send() {
    for action in ["", "  action badge\n    requestPort(contents=3)\n"] {
        let src = format!("use setAppBadge as requestPort from \"@exact/notifications\"\nuse serialStatus, SerialStatus from \"@exact/serial\"\ncomponent App\n  resource serial = serialStatus() as shape SerialStatus\n{action}  view\n    text serial.state\n");
        let app = [("app.contract", src.as_str())];
        assert_eq!(sent_refusals(&app, &["requestPort times == 0"]), NONE);
    }
}

#[test]
fn a_childs_alias_of_the_roots_source() {
    let child = "use setAppBadge as loadItems from \"@exact/notifications\"\ncomponent Child\n  action badge\n    loadItems(contents=3)\n  view\n    button \"b\" press=badge\n";
    let root = "use Child from \"./child.contract\"\nshape Ok\n  ok: bool\ncomponent App\n  mutation result as shape Ok\n  action go\n    send result = loadItems()\n  view\n    column\n      button \"go\" press=go\n      Child()\n";
    let files = [("child.contract", child), ("app.contract", root)];
    assert_eq!(sent_refusals(&files, &["loadItems times == 0"]), NONE);
}

#[test]
fn a_plan_with_no_entry_on_disk() {
    const SRC: &str = "use setAppBadge from \"@exact/notifications\"\nshape Item\n  id: string\ncomponent App\n  resource items = loadItems() as shape Item[]\n  action badge\n    setAppBadge(contents=3)\n  view\n    text \"ok\"\n";
    let app = App::new("no-disk");
    let path = app.0.join("app.contract");
    let plan = contract::compile_path_source(&path, SRC).unwrap();
    assert!(!path.exists());
    assert_eq!(check_sent(&path, &plan, &["loadItems times == 0"]), NONE);
}

#[test]
fn a_quoted_dotted_name() {
    let src = "use close as closePort, serialStatus, SerialStatus from \"@exact/serial\"\ncomponent App\n  resource serial = serialStatus() as shape SerialStatus\n  view\n    text serial.state\n";
    let refused = sent_refusals(&[("app.contract", src)], &["\"closePort.0\" times == 0"]);
    let prefix = "`expect sent closePort.0`: unknown source `closePort.0`; declared sources: ";
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert!(refused[0].starts_with(prefix), "{}", refused[0]);
}

#[test]
fn expect_sent_suggestions_and_source_faults_exclude_commands_and_data_only_modules() {
    let src = "use setAppBadge, clearAppBadge from \"@exact/notifications\"\nuse serialStatus, SerialStatus from \"@exact/serial\"\ncomponent App\n  resource serial = serialStatus() as shape SerialStatus\n  action badge\n    setAppBadge(contents=3)\n    clearAppBadge()\n  view\n    text serial.state\n";
    let app = App::new("sent-faults");
    let path = app.0.join("app.contract");
    std::fs::write(&path, src).unwrap();
    let plan = contract::compile_path(&path).unwrap_or_else(|e| panic!("{e:?}"));

    // Unknown-source diagnostics and missing-`.0` hints must not suggest
    // answerless module commands (`setAppBadge`, `clearAppBadge`, `close`, `write`, …).
    let sent_errs = check_sent(
        &path,
        &plan,
        &["setAppBadge.contents == 3", "nope times == 0"],
    );
    assert_eq!(sent_errs.len(), 2, "{sent_errs:#?}");
    assert!(
        !sent_errs[0].contains("setAppBadge.0.contents"),
        "{}",
        sent_errs[0]
    );
    for msg in &sent_errs {
        for effect in [
            "setAppBadge",
            "clearAppBadge",
            "close",
            "forget",
            "setSignals",
            "write",
        ] {
            let after_declared = msg.split("declared sources:").nth(1).unwrap_or("");
            assert!(
                !after_declared.contains(effect),
                "unexpected effect `{effect}` in: {msg}"
            );
        }
        assert!(msg.contains("serialStatus"), "{msg}");
    }

    // `fail source` / `pass source` / `hold source` refuse answerless module
    // commands and data-only module names (`serialInput`), and omit them from
    // unknown-source suggestions.
    let faults = contract_syntax::parse(
        "test \"faults\"\n  fail source setAppBadge\n  pass source clearAppBadge\n  fail source serialInput\n  hold source write\n  fail source missingSource\n",
    )
    .unwrap();
    let errs: Vec<String> = contract::check_test_substitutes(&path, &faults, Some(&plan))
        .unwrap_err()
        .into_iter()
        .map(|e| e.message)
        .collect();
    assert_eq!(errs.len(), 5, "{errs:#?}");
    assert!(errs[0].contains("answerless module command"), "{}", errs[0]);
    assert!(errs[1].contains("answerless module command"), "{}", errs[1]);
    assert!(errs[2].contains("data-only module name"), "{}", errs[2]);
    assert!(errs[3].contains("answerless module command"), "{}", errs[3]);
    let after = errs[4].split("declared sources:").nth(1).unwrap_or("");
    for excluded in [
        "setAppBadge",
        "clearAppBadge",
        "serialInput",
        "write",
        "close",
    ] {
        assert!(
            !after.contains(excluded),
            "unexpected `{excluded}` in: {}",
            errs[4]
        );
    }
    assert!(after.contains("serialStatus"), "{}", errs[4]);

    // An app's own source shadowing a child's module command keeps working.
    let shadowed_app = App::new("shadowed-fault");
    for (rel, body) in SHADOWED {
        std::fs::write(shadowed_app.0.join(rel), body).unwrap();
    }
    let shadowed_path = shadowed_app.0.join("app.contract");
    let shadowed_plan = contract::compile_path(&shadowed_path).unwrap();
    let ok = contract_syntax::parse("test \"ok\"\n  fail source clearAppBadge\n").unwrap();
    contract::check_test_substitutes(&shadowed_path, &ok, Some(&shadowed_plan)).unwrap();
}
