//! LLP 1133.023 D7a (#710): hidden-page `focus()` refusals on bound global
//! shortcut registrations — bound data code with no Contract `globalShortcut`
//! resource, a background-registered chord refreshed or shared by a person's
//! action, a chord replaced by a background control at the same read site, and
//! a released and reused chord rejecting its earlier registration number.

use super::*;

const DATA_ONLY: &str = r#"use globalshortcut from "@exact/global-shortcuts"

component App
  state enabled = false
  state presses = 0
  resource data = dataSnap() when enabled as shape bool
  tool arm writes "Arm." = enable
  action enable
    enabled = true
  action onShortcut(id: string)
    presses = presses + 1
    focus()
  view
    column globalshortcut=onShortcut
      text "Data"
"#;

const SHARED_HIDDEN: &str = r#"use globalShortcut, globalshortcut, GlobalShortcut from "@exact/global-shortcuts"

component App
  state bg = false
  state person = false
  state rev = 0
  state presses = 0
  resource bgSnap = globalShortcut(id="snap", keys="Control+Alt+K") when bg as shape GlobalShortcut
  resource personSnap = globalShortcut(id="snap", keys="Control+Alt+K") when person as shape GlobalShortcut
  tool arm writes "Arm." = armBg
  action armBg
    bg = true
  action shareAndRefresh
    person = true
    rev = rev + 1
    refresh bgSnap
  action onShortcut(id: string)
    presses = presses + 1
    focus()
  view
    column globalshortcut=onShortcut
      text `${rev}`
"#;

const REUSED_SITE: &str = r#"use globalShortcut, globalshortcut, GlobalShortcut from "@exact/global-shortcuts"

component App
  state active = false
  state id = "first"
  state keys = "Control+Alt+1"
  state presses = 0
  resource snap = globalShortcut(id=id, keys=keys) when active as shape GlobalShortcut
  tool armSecond writes "Arm second." = armBgSecond
  action armPersonFirst
    id = "first"
    keys = "Control+Alt+1"
    active = true
  action release
    active = false
  action armBgSecond
    id = "second"
    keys = "Control+Alt+2"
    active = true
  action onShortcut(pressed: string)
    presses = presses + 1
    focus()
  view
    column globalshortcut=onShortcut
      text `${presses}`
"#;

struct DataOnlySource;

impl exact_runner::DataSource for DataOnlySource {
    fn query(
        &mut self,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(source.into()))
    }

    fn answer(
        &mut self,
        _: &mut exact_runner::Store,
        source: &str,
        _: &[exact_runner::Value],
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        if source != "dataSnap" {
            return Err(exact_runner::DataError::UnknownSource(source.into()));
        }
        let body = json!({
            "extension": "global-shortcuts",
            "source": "globalShortcut",
            "args": {"id": "snap", "keys": "Control+Alt+K"}
        });
        Ok(exact_runner::Answer::Later(exact_runner::Request::native(
            body.to_string().into_bytes(),
        )))
    }

    fn parse(
        &mut self,
        _: &mut exact_runner::Store,
        _: &str,
        _: &[exact_runner::Value],
        _: exact_runner::Outcome,
    ) -> Result<exact_runner::Answer, exact_runner::DataError> {
        Ok(exact_runner::Answer::Now(exact_runner::Value::Bool(true)))
    }

    fn grants(&self) -> &str {
        "device.global-shortcuts"
    }
}

fn fixture(name: &str, contract: &str, control: &str, data_package: bool) -> App {
    let app = App::new(name);
    std::fs::write(app.0.join("app.contract"), contract).unwrap();
    let mut manifest = json!({
        "app": {"id": format!("com.exact.hidden.{name}"), "name": "Hidden"},
        "controls": [{"kind": control, "title": "Control", "symbol": "plus", "tool": control}],
    });
    if data_package {
        manifest["rust"] = json!({"data": {"crate": "hidden-data", "type": "hidden_data::Data", "packages": ["@exact/global-shortcuts"]}});
    }
    std::fs::write(app.0.join("app.json"), manifest.to_string()).unwrap();
    app
}

fn pump(r: &mut Runner<Source>) -> Vec<Json> {
    let mut reads = Vec::new();
    for _ in 0..8 {
        settle(r);
        let out = r.take_requests();
        if out.is_empty() {
            return reads;
        }
        for out in out {
            let _ = r.native_work(&out.request);
            let body: Json = serde_json::from_slice(&out.request.body).unwrap();
            if body["source"].is_string() {
                reads.push(body.clone());
            }
            let args = &body["args"];
            let answer = json!({
                "id": args["id"],
                "keys": args["keys"],
                "registered": true,
                "reason": null
            });
            let response = exact_runner::Response {
                status: 200,
                headers: Vec::new(),
                body: answer.to_string().into_bytes(),
            };
            r.fulfill(out.ticket, exact_runner::Outcome::Response(response))
                .unwrap();
        }
    }
    panic!("requests kept coming: {}", logs(r));
}

fn hide(r: &mut Runner<Source>) {
    r.set_page(exact_runner::Page {
        hidden: true,
        ..r.page()
    })
    .unwrap();
}

fn press_bg_control(r: &mut Runner<Source>, kind: &str) {
    let digest = state(r)["controls"][0]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    r.press_control(
        kind,
        &digest,
        exact_runner::CallHow {
            foreground: false,
            ..Default::default()
        },
    )
    .unwrap();
    pump(r);
}

fn hidden_focus_refusals(r: &Runner<Source>, reason: &str) -> usize {
    logs(r)
        .matches(&format!("focus: refused: hidden page ({reason})"))
        .count()
}

fn presses(r: &Runner<Source>) -> f64 {
    match r.slot("presses") {
        Some(exact_runner::Value::Number(n)) => *n,
        other => panic!("presses: {other:?}"),
    }
}

/// Bound data code registers a shortcut with no Contract `globalShortcut`
/// resource; both unnumbered and numbered presses on a hidden page refuse
/// `focus()`.
#[test]
fn bound_data_code_shortcut_without_contract_resource_refuses_hidden_focus() {
    let app = fixture("data-only", DATA_ONLY, "arm", true);
    let mut r = boot_source(&app, "macos", boxed(DataOnlySource));
    r.bind_extensions(&["global-shortcuts"], &[]);
    hide(&mut r);
    press_bg_control(&mut r, "arm");
    let _ = r.take_commands();

    let payload = r#"["snap", {"id": "snap", "keys": "Control+Alt+K"}]"#;
    r.raise_module_event(
        "global-shortcuts",
        "globalshortcut",
        payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 1., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        1,
        "{}",
        logs(&r)
    );

    r.raise_registered_event(
        1,
        "global-shortcuts",
        "globalshortcut",
        payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 2., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        2,
        "{}",
        logs(&r)
    );
}

/// A bound shortcut registered from a background control, then refreshed and
/// shared by a person's action, still refuses hidden `focus()` for both
/// unnumbered and numbered presses.
#[test]
fn bound_background_shortcut_refreshed_and_shared_by_person_refuses_hidden_focus() {
    let app = fixture("shared-hidden", SHARED_HIDDEN, "arm", false);
    let mut r = boot(&app, "macos");
    r.bind_extensions(&["global-shortcuts"], &[]);
    hide(&mut r);
    press_bg_control(&mut r, "arm");

    r.set_page(exact_runner::Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();
    act(&mut r, "shareAndRefresh");
    let reads = pump(&mut r);
    let reg = reads
        .last()
        .and_then(|b| b["registration"].as_u64())
        .expect("shared registration number");
    hide(&mut r);
    let _ = r.take_commands();

    let payload = r#"["snap", {"id": "snap", "keys": "Control+Alt+K"}]"#;
    r.raise_module_event(
        "global-shortcuts",
        "globalshortcut",
        payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 1., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        1,
        "{}",
        logs(&r)
    );

    r.raise_registered_event(
        reg,
        "global-shortcuts",
        "globalshortcut",
        payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 2., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        2,
        "{}",
        logs(&r)
    );
}

/// Installing a chord from a person's action, releasing it, and installing a
/// second chord from a background control at the same read site refuses hidden
/// `focus()` on native presses of the second chord; releasing and reusing a
/// chord also drops presses carrying the earlier registration number.
#[test]
fn replaced_chord_at_same_read_site_refuses_hidden_focus_and_drops_stale_number() {
    let app = fixture("reused-site", REUSED_SITE, "armSecond", false);
    let mut r = boot(&app, "macos");
    r.bind_extensions(&["global-shortcuts"], &[]);

    act(&mut r, "armPersonFirst");
    let first_reg = pump(&mut r)
        .last()
        .and_then(|b| b["registration"].as_u64())
        .expect("first registration");

    act(&mut r, "release");
    pump(&mut r);

    hide(&mut r);
    press_bg_control(&mut r, "armSecond");
    let second_reg = first_reg + 1;
    let _ = r.take_commands();

    let second_payload = r#"["second", {"id": "second", "keys": "Control+Alt+2"}]"#;
    r.raise_module_event(
        "global-shortcuts",
        "globalshortcut",
        second_payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 1., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        1,
        "{}",
        logs(&r)
    );

    r.raise_registered_event(
        second_reg,
        "global-shortcuts",
        "globalshortcut",
        second_payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 2., "{}", logs(&r));
    assert!(r.take_commands().is_empty(), "{}", logs(&r));
    assert_eq!(
        hidden_focus_refusals(&r, "background action"),
        2,
        "{}",
        logs(&r)
    );

    // Reusing the first chord issues a fresh registration number; the old number is dropped.
    act(&mut r, "release");
    pump(&mut r);
    r.set_page(exact_runner::Page {
        hidden: false,
        ..r.page()
    })
    .unwrap();
    act(&mut r, "armPersonFirst");
    let reused_reg = pump(&mut r)
        .last()
        .and_then(|b| b["registration"].as_u64())
        .expect("reused registration");
    assert_ne!(reused_reg, first_reg);
    hide(&mut r);
    let _ = r.take_commands();

    let first_payload = r#"["first", {"id": "first", "keys": "Control+Alt+1"}]"#;
    r.raise_registered_event(
        first_reg,
        "global-shortcuts",
        "globalshortcut",
        first_payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 2., "stale registration press must be dropped");
    assert!(
        logs(&r).contains(&format!("dropped, registration {first_reg} is not open")),
        "{}",
        logs(&r)
    );

    r.raise_registered_event(
        reused_reg,
        "global-shortcuts",
        "globalshortcut",
        first_payload,
        CallOrigin::Device,
    )
    .unwrap();
    pump(&mut r);
    assert_eq!(presses(&r), 3., "{}", logs(&r));
    assert_eq!(
        r.take_commands()
            .into_iter()
            .map(|c| c.name)
            .collect::<Vec<_>>(),
        vec!["focus".to_owned()],
        "a person-registered chord still raises the window"
    );
}
