//! LLP 1102 §3.10–§3.11: CSS's own spellings reach the DOM as CSS. An unbounded
//! maximum is `none` (`max-width: auto` is no value), whether it was written
//! `none` or `auto`, and a pixel row's `14px` is its number in pixels. And
//! §3.6: `autocomplete` is HTML's attribute on a field.

use exact_runner::{DataError, DataSource, Value};
use exact_web::Host;

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, s: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(s.into()))
    }
}

#[test]
fn a_bars_large_title_size_follows_the_effective_root() {
    let plan = contract::compile(
        r#"
component App
  action fixed
    setRootFontSize(20)
  action relative
    setRootFontSize("125%")
  action reset
    setRootFontSize("medium")
  view
    column
      text "Inbox" font="-exact-large-title"
      button "Fixed" testId="fixed" press=fixed
      button "Relative" testId="relative" press=relative
      button "Reset" testId="reset" press=reset
"#,
    )
    .unwrap();
    let (mut host, first) = Host::boot(&plan.encode(), NoData, Default::default(), "/").unwrap();
    let size = |batch: &str| {
        let batch: serde_json::Value = serde_json::from_str(batch).unwrap();
        assert!(batch["error"].is_null(), "{batch}");
        let sizes: Vec<_> = batch["ops"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|op| op["op"] == "large-title")
            .map(|op| op["size"].as_f64().unwrap())
            .collect();
        assert!(sizes.len() <= 1, "{batch}");
        sizes.first().copied()
    };
    assert_eq!(size(&first), Some(33.0));
    for (root, large) in [
        (14.0, 31.0),
        (16.0, 33.0),
        (20.0, 37.0),
        (53.0, 60.0),
        (18.0, 35.0),
    ] {
        assert_eq!(size(&host.set_root_font_size(root)), Some(large));
        assert_eq!(size(&host.set_root_font_size(root)), None);
    }
    let press = |host: &mut Host<NoData>, name| {
        let kernel = host.runner().kernel();
        let key = kernel.find_by_test_id(name)[0];
        let id = kernel.node_by_key(key).unwrap().id;
        host.dispatch(id, exact_runner::Event::Press)
    };
    assert_eq!(size(&press(&mut host, "fixed")), Some(37.0));
    assert_eq!(size(&host.set_root_font_size(53.0)), None);
    assert_eq!(size(&press(&mut host, "relative")), Some(75.0));
    assert_eq!(size(&host.set_root_font_size(14.0)), Some(34.5));
    assert_eq!(size(&press(&mut host, "reset")), Some(31.0));
    assert_eq!(size(&host.set_root_font_size(f64::from(f32::MAX))), None);
}

#[test]
fn an_unbounded_maximum_is_none_and_a_px_text_is_pixels() {
    let src = "component App\n  view\n    column max-height=\"none\" max-width=\"auto\"\n      text \"a\" font-size=\"14px\" letter-spacing=\"-0.5px\"\n";
    let plan = contract::compile(src).unwrap();
    let (_, batch) = Host::boot(&plan.encode(), NoData, Default::default(), "/").unwrap();
    for expected in [
        "max-height:none",
        "max-width:none",
        "font-size:14px",
        "letter-spacing:-0.5px",
    ] {
        assert!(batch.contains(expected), "{expected} in {batch}");
    }
    assert!(
        !batch.contains("max-height:auto") && !batch.contains("max-width:auto"),
        "{batch}"
    );
}

#[test]
fn set_root_font_size_updates_both_rem_layout_and_translate_spring_target() {
    let plan = contract::compile(
        r#"
component App
  state on = false
  action flip
    on = not on
  view
    main
      view testId="track" press=flip role="switch" aria-checked=on width="2.5rem" height="1.5rem"
        view testId="thumb" width="1.125rem" height="1.125rem" translate=(on ? "calc(1rem - 4px) 0px" : "0px 0px") transition="translate -exact-spring(400, 40, 1)"
"#,
    )
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, first) = Host::boot(&plan.encode(), NoData, Default::default(), "/").unwrap();
    assert!(first.contains("width:40px"), "{first}");
    let track_id = {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id("track")[0]).unwrap().id
    };
    let toggled = host.dispatch_at(track_id, exact_runner::Event::Press, 0.0);
    let toggled_json: serde_json::Value = serde_json::from_str(&toggled).unwrap();
    let spring_end = |batch: &serde_json::Value| -> Option<f64> {
        batch["ops"]
            .as_array()?
            .iter()
            .find(|op| op["op"] == "animate" && op["property"] == "translate")?["values"]
            .as_array()?
            .last()?
            .as_array()?
            .first()?
            .as_f64()
    };
    assert_eq!(spring_end(&toggled_json), Some(12.0), "{toggled}");
    let _ = host.advance(2000.0);
    let grown = host.set_root_font_size(24.0);
    let grown_json: serde_json::Value = serde_json::from_str(&grown).unwrap();
    // Both the track's `width: 2.5rem` (40px -> 60px) and the thumb's `calc(1rem - 4px)` spring target (12px -> 20px) update.
    assert!(grown.contains("width:60px"), "{grown}");
    assert_eq!(spring_end(&grown_json), Some(20.0), "{grown}");
}

#[test]
fn resize_updates_viewport_translate_spring_target_and_rolls_back_refused_resize() {
    let spring_frames = |batch: &str| -> Option<(Vec<f64>, Vec<f64>)> {
        let json: serde_json::Value = serde_json::from_str(batch).unwrap();
        let vals = json["ops"]
            .as_array()?
            .iter()
            .find(|op| op["op"] == "animate" && op["property"] == "translate")?["values"]
            .as_array()?;
        let first = vals
            .first()?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_f64())
            .collect();
        let last = vals
            .last()?
            .as_array()?
            .iter()
            .filter_map(|v| v.as_f64())
            .collect();
        Some((first, last))
    };
    // 1. Without exactViewport(): resize still restates viewport translate and lowers the spring.
    let plan = contract::compile(
        r#"
component App
  view
    main
      view testId="card" width=40 height=40 translate="0 50vh" transition="translate -exact-spring(400, 40, 1)"
"#,
    )
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, boot) = Host::boot(
        &plan.encode(),
        NoData,
        exact_runner::Viewport::sized(400.0, 200.0),
        "/",
    )
    .unwrap();
    // CSS keeps authored `50vh` and boot adopts 100px with no boot animation.
    assert!(boot.contains("translate:0px 50vh;"), "{boot}");
    assert_eq!(spring_frames(&boot), None, "{boot}");
    assert_eq!(host.runner().kernel().viewport_basis(), (400.0, 200.0));

    // Refused resize leaves viewport_basis unchanged and starts no spring.
    let refused = host.resize(exact_runner::Viewport::sized(-10.0, 600.0), 100.0);
    assert!(refused.contains("error"), "{refused}");
    assert_eq!(host.runner().kernel().viewport_basis(), (400.0, 200.0));
    assert_eq!(spring_frames(&refused), None, "{refused}");

    // Valid resize 400x200 -> 400x600 lowers spring frames 100 -> 300 on y.
    let taller = host.resize(exact_runner::Viewport::sized(400.0, 600.0), 200.0);
    let (first, last) = spring_frames(&taller).expect("spring lowered on resize");
    assert_eq!((first[0], first[1]), (0.0, 100.0), "{taller}");
    assert_eq!((last[0], last[1]), (0.0, 300.0), "{taller}");

    // Same height (width only 400 -> 800): `50vh` target unchanged, no spurious spring.
    let _ = host.advance(2500.0);
    let wider = host.resize(exact_runner::Viewport::sized(800.0, 600.0), 2600.0);
    assert_eq!(spring_frames(&wider), None, "{wider}");

    // 2. With exactViewport(): static `0 50vh` beside a viewport-driven sibling still restates once.
    let vp_plan = contract::compile(
        r#"
shape Viewport
  height: number
component App
  resource vp = exactViewport() as shape Viewport
  view
    main
      text `${vp.height}` testId="label"
      view testId="card" width=40 height=40 translate="0 50vh" transition="translate -exact-spring(400, 40, 1)"
"#,
    )
    .unwrap();
    let (mut vp_host, _) = Host::boot(
        &vp_plan.encode(),
        NoData,
        exact_runner::Viewport::sized(400.0, 200.0),
        "/",
    )
    .unwrap();
    let grown = vp_host.resize(exact_runner::Viewport::sized(400.0, 600.0), 100.0);
    let (first, last) = spring_frames(&grown).expect("spring lowered alongside exactViewport()");
    assert_eq!((first[0], first[1]), (0.0, 100.0), "{grown}");
    assert_eq!((last[0], last[1]), (0.0, 300.0), "{grown}");
}

#[test]
fn the_document_declares_every_owner_env_property() {
    use exact_kernel::style::env::{owner_name, Edge, Region, SegmentVar, ENV_NAMES};
    use std::collections::BTreeSet;

    let sheet = include_str!("../../index.html");
    let declared: BTreeSet<_> = sheet
        .split(":root")
        .skip(1)
        .filter_map(|rule| rule.trim_start().strip_prefix('{'))
        .filter_map(|rule| rule.split_once('}'))
        .flat_map(|(rows, _)| rows.split(';'))
        .filter_map(|row| row.split_once(':'))
        .map(|(name, _)| name.trim())
        .collect();
    let insets = Edge::ALL.map(|edge| format!("{}{}", ENV_NAMES[0].0, edge.name()));
    let regions = Region::ALL
        .into_iter()
        .flat_map(|region| Edge::ALL.map(|edge| format!("{}{}", region.prefix(), edge.name())));
    let segments = SegmentVar::ALL.map(|var| format!("{}{} 0 0", ENV_NAMES[1].0, var.name()));
    let owners: Vec<_> = insets
        .into_iter()
        .chain(regions)
        .chain(segments)
        .filter_map(|name| owner_name(&name))
        .collect();
    assert!(!owners.is_empty());
    for name in owners {
        assert!(declared.contains(name.as_str()), "missing {name} on :root");
    }
}

#[test]
fn autocomplete_is_the_fields_attribute() {
    let src = "component App\n  view\n    column\n      input type=\"password\" autocomplete=\"section-a new-password\"\n      textarea autocomplete=\"off\"\n";
    let plan = contract::compile(src).unwrap();
    let (_, batch) = Host::boot(&plan.encode(), NoData, Default::default(), "/").unwrap();
    for expected in [
        "\"autocomplete\":\"section-a new-password\"",
        "\"autocomplete\":\"off\"",
    ] {
        assert!(batch.contains(expected), "{expected} in {batch}");
    }
    assert!(!batch.contains("data-autocomplete"), "{batch}");
}

#[test]
fn keyboard_inset_env_emits_verbatim_css_on_web() {
    let src = "component App\n  view\n    column padding-bottom=\"env(keyboard-inset-height, 0px)\" padding-top=\"calc(env(keyboard-inset-top) + 4px)\"\n      text \"Hi\"\n";
    let plan = contract::compile(src).unwrap();
    let (_, batch) = Host::boot(&plan.encode(), NoData, Default::default(), "/").unwrap();
    assert!(
        batch.contains("padding-bottom:env(keyboard-inset-height, 0px)"),
        "{batch}"
    );
    assert!(
        batch.contains("padding-top:calc(4px + env(keyboard-inset-top))"),
        "{batch}"
    );
}
