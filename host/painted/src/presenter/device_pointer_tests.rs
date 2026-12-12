//! Android secondary fine-pointer and hover reporting (LLP 1069.000 D1):
//! launch preferences, live updates, refusals, build-channel pins and TV mode.
use super::tests::{boot, facts, phone, width, READS};
use super::*;

const NONE: u8 = 0;
const MOUSE: u8 = exact_runner::Preferences::EXTRA_FINE | exact_runner::Preferences::EXTRA_HOVER;

#[test]
fn fine_pointer_reports_drive_any_input_without_host_caching() {
    let source = r#"shape Media
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
component App
  state block: bool = false
  resource media = exactViewport() as shape Media
  derive guard = 1 / (block ? (media.anyPointer.includes("fine") ? 0 : 1) : 1)
  action setBlock
    block = true
  action clearBlock
    block = false
  view
    text `${media.pointer}|${media.hover}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(facts(&p), "coarse|none|true|false|none|1");

    let expected_media = |any: &[&str], any_hover: &str| {
        exact_runner::Value::record(vec![
            exact_runner::Value::str("coarse"),
            exact_runner::Value::str("none"),
            exact_runner::Value::list(any.iter().map(|s| exact_runner::Value::str(s)).collect()),
            exact_runner::Value::str(any_hover),
        ])
    };
    assert_eq!(
        p.host().runner().resource("media"),
        Some(&expected_media(&["coarse"], "none"))
    );

    // Present, absent, present commit once each; repeating a report commits once.
    let mut epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|true|hover|1");
    assert_eq!(
        p.host().runner().resource("media"),
        Some(&expected_media(&["coarse", "fine"], "hover"))
    );

    epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch, "same report commits once");

    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|false|none|1");
    assert_eq!(
        p.host().runner().resource("media"),
        Some(&expected_media(&["coarse"], "none"))
    );

    epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|true|hover|1");

    // A changed device between two reports keeps the secondary-input answer.
    let night = Device {
        night: true,
        font_scale: 1.3,
        ..phone()
    };
    assert!(p.set_device(&night).is_none());
    assert_eq!(facts(&p), "coarse|none|true|true|hover|1");
    assert_eq!(
        p.host().runner().resource("media"),
        Some(&expected_media(&["coarse", "fine"], "hover"))
    );

    // A report whose commit the plan refuses is not remembered on the host:
    // sending the same report again after the refusal clears commits once.
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert_eq!(facts(&p), "coarse|none|true|false|none|1");
    p.host.runner_mut().act("setBlock", vec![]).unwrap();
    epoch = p.host().kernel().epoch();
    let (committed, error) = p.set_fine_pointer(MOUSE);
    assert!(!committed && error.is_some(), "{error:?}");
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(facts(&p), "coarse|none|true|false|none|1");

    p.host.runner_mut().act("clearBlock", vec![]).unwrap();
    epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(p.host().kernel().epoch(), epoch + 1);
    assert_eq!(facts(&p), "coarse|none|true|true|hover|1");

    // Under the agent, neither a detach nor an attach report changes anything.
    p.agent = true;
    epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(NONE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(facts(&p), "coarse|none|true|true|hover|1");
    p.agent = false;
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    p.agent = true;
    epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(facts(&p), "coarse|none|true|false|none|1");

    // A plan that reads neither anyPointer nor anyHover never commits on a report.
    let mut plain = boot(READS);
    plain.agent = false;
    assert!(plain.set_device(&phone()).is_none());
    let plain_epoch = plain.host().kernel().epoch();
    assert_eq!(plain.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(plain.set_fine_pointer(NONE), (false, None));
    assert_eq!(plain.host().kernel().epoch(), plain_epoch);
    assert_eq!(facts(&plain), "light false no-preference coarse none");
}

#[test]
fn fine_pointer_reports_are_ignored_under_live_agent() {
    const CHILD: &str = "EXACT_LIVE_FINE_POINTER_TEST";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "presenter::device::pointer_tests::fine_pointer_reports_are_ignored_under_live_agent",
            ])
            .env(CHILD, "1")
            .env("EXACT_AGENT", "live")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        return;
    }
    let source = r#"shape Media
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  view
    text `${media.pointer}|${media.hover}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}` testId="facts"
"#;
    let mut p = boot(source);
    assert!(
        !p.agent,
        "EXACT_AGENT=live leaves Presenter::agent false at boot"
    );
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(facts(&p), "coarse|none|true|false|none");
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(facts(&p), "coarse|none|true|false|none");
}

#[test]
fn a_setting_refused_beside_a_mouse_lands_when_the_mouse_goes_at_once() {
    let source = r#"shape Media
  prefersReducedMotion: bool
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.prefersReducedMotion && media.anyPointer.includes("fine") ? 0 : 1)
  view
    text `${media.prefersReducedMotion}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(facts(&p), "false|true|hover|1");

    // While stopped, the mouse went and "remove animations" came on.
    let reduced = Device {
        reduced_motion: true,
        ..phone()
    };
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert!(p.set_device(&reduced).is_none());
    assert_eq!(p.set_fine_pointer(NONE), (false, None));
    assert_eq!(facts(&p), "true|false|none|1");

    // While stopped, a mouse came and "remove animations" went off.
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(facts(&p), "false|true|hover|1");

    // While running with a mouse connected, "remove animations" is refused;
    // unplugging the mouse applies the pending device setting in one commit.
    assert!(p.set_device(&reduced).is_some());
    assert_eq!(facts(&p), "false|true|hover|1");
    p.dirty = false;
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert!(p.dirty());
    assert!(p.host().runner().viewport().preferences.reduced_motion);
    assert_eq!(facts(&p), "true|false|none|1");

    // Symmetrically, plugging a mouse while "remove animations" is on is
    // refused, and turning "remove animations" off applies the mouse in one commit.
    let (committed, error) = p.set_fine_pointer(MOUSE);
    assert!(!committed && error.is_some(), "{error:?}");
    assert_eq!(facts(&p), "true|false|none|1");
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(facts(&p), "false|true|hover|1");
}

#[test]
fn retrying_a_refused_device_change_retains_active_build_channel_pins() {
    use serde_json::json;
    let source = r#"shape Media
  prefersColorScheme: string
  prefersContrast: string
  prefersReducedMotion: bool
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.prefersReducedMotion && media.anyPointer.includes("fine") ? 0 : 1)
  view
    text `${media.prefersColorScheme}|${media.prefersContrast}|${media.prefersReducedMotion}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(facts(&p), "light|no-preference|false|true|hover|1");

    // Plan refuses reduced motion while a mouse is attached.
    let reduced = Device {
        reduced_motion: true,
        ..phone()
    };
    assert!(p.set_device(&reduced).is_some());
    assert_eq!(facts(&p), "light|no-preference|false|true|hover|1");

    // Pin contrast to "more" and scheme to "dark" while the device change is pending.
    p.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin".into()));
    p.dev.as_mut().unwrap().link.as_mut().unwrap().frames = vec![json!({
        "kind": "pin",
        "revision": 1,
        "pin": {"contrast": "more", "scheme": "dark"}
    })];
    p.serve_build_channel();
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|false|true|hover|1");

    // Unplugging the mouse lands the refused reduced-motion update without wiping the active pins.
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|false|none|1");

    // A pin active before the refusal also survives a refused device update (including high_contrast)
    // in both runner and painter when unplugging the mouse retries it.
    let mut p2 = boot(source);
    p2.agent = false;
    assert!(p2.set_device(&phone()).is_none());
    assert_eq!(p2.set_fine_pointer(MOUSE), (true, None));
    p2.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin2".into()));
    p2.dev.as_mut().unwrap().link.as_mut().unwrap().frames = vec![json!({
        "kind": "pin",
        "revision": 1,
        "pin": {"contrast": "more", "scheme": "dark"}
    })];
    p2.serve_build_channel();
    assert!(p2.dark());
    assert_eq!(facts(&p2), "dark|more|false|true|hover|1");
    assert!(p2.set_device(&reduced).is_some());
    assert!(p2.dark());
    assert_eq!(facts(&p2), "dark|more|false|true|hover|1");
    assert_eq!(p2.set_fine_pointer(NONE), (true, None));
    assert!(p2.dark());
    assert_eq!(facts(&p2), "dark|more|true|false|none|1");

    // Without a pin, a refused night+reduced-motion change keeps the painter light until the
    // mouse leaves, then switches both runner and painter to dark together.
    let mut p3 = boot(source);
    p3.agent = false;
    assert!(p3.set_device(&phone()).is_none());
    assert_eq!(p3.set_fine_pointer(MOUSE), (true, None));
    assert!(!p3.dark());
    let dark_reduced = Device {
        night: true,
        reduced_motion: true,
        ..phone()
    };
    assert!(p3.set_device(&dark_reduced).is_some());
    assert!(!p3.dark());
    assert_eq!(facts(&p3), "light|no-preference|false|true|hover|1");
    assert_eq!(p3.set_fine_pointer(NONE), (true, None));
    assert!(p3.dark());
    assert_eq!(facts(&p3), "dark|no-preference|true|false|none|1");
}

#[test]
fn set_device_with_pointer_transitions_phone_to_tv_with_mouse_without_transient_hover() {
    let source = r#"shape Media
  pointer: string
  anyPointer: string[]
  anyHover: string
component App
  state sawHover: bool = false
  resource media = exactViewport() as shape Media
  action noteHover
    sawHover = true
  task watchHover when media.anyHover == "hover"
    after(1, noteHover)
  view
    text `${media.pointer}|${media.anyPointer.includes("fine")}|${media.anyHover}|${sawHover}` testId="facts"
"#;
    let tv = Device {
        tv: true,
        touch: false,
        ..phone()
    };

    // Two separate updates (old sequence) transiently commit anyHover="hover" and arm/fire the task.
    let mut split = boot(source);
    split.agent = false;
    assert!(split.set_device(&phone()).is_none());
    assert_eq!(facts(&split), "coarse|false|none|false");
    assert_eq!(split.set_fine_pointer(MOUSE), (true, None));
    assert!(
        crate::launch_marks::items(&split.host().runner().outstanding())
            .contains(&"oneShots:noteHover".to_string()),
        "split sequence arms the hover task between calls"
    );
    assert_eq!(split.clock(5.0).1, None);
    assert!(split.set_device(&tv).is_none());
    assert_eq!(facts(&split), "none|false|none|true");

    // Atomic set_device_with_pointer moves phone (no mouse) -> TV (with mouse) in one commit
    // so anyHover stays "none" and the hover task is never armed or fired.
    let mut atomic = boot(source);
    atomic.agent = false;
    assert_eq!(atomic.set_device_with_pointer(&phone(), NONE), (true, None));
    assert_eq!(facts(&atomic), "coarse|false|none|false");
    let epoch = atomic.host().kernel().epoch();
    assert_eq!(atomic.set_device_with_pointer(&tv, MOUSE), (true, None));
    assert_eq!(atomic.host().kernel().epoch(), epoch + 1);
    assert!(
        !crate::launch_marks::items(&atomic.host().runner().outstanding())
            .contains(&"oneShots:noteHover".to_string()),
        "atomic update never arms the hover task"
    );
    assert_eq!(atomic.clock(10.0).1, None);
    assert_eq!(facts(&atomic), "none|false|none|false");

    // A plan that forbids anyHover="hover" altogether also boots on a touch phone and transitions
    // atomically to TV + mouse without ever committing hover.
    let guarded = r#"shape Media
  pointer: string
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.anyHover == "hover" ? 0 : 1)
  view
    text `${media.pointer}|${media.anyHover}|${guard}` testId="facts"
"#;
    let mut config = crate::app::Config::from_env(&crate::test_plan(guarded), "{}");
    config.preferences = Some(phone().launch_preferences(NONE, false));
    let (mut no_hover, error) = crate::app::boot_presenter_with_painter::<()>(
        &mut config,
        (400., 500.),
        PainterBoot::cpu(),
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    no_hover.agent = false;
    assert_eq!(
        no_hover.set_device_with_pointer(&phone(), NONE),
        (true, None)
    );
    assert_eq!(no_hover.set_device_with_pointer(&tv, MOUSE), (true, None));
    assert_eq!(facts(&no_hover), "none|none|1");

    // Unchanged device with unchanged pointer commits nothing.
    let tv_epoch = atomic.host().kernel().epoch();
    assert_eq!(atomic.set_device_with_pointer(&tv, MOUSE), (false, None));
    assert_eq!(atomic.host().kernel().epoch(), tv_epoch);

    // Booted in TV mode with a mouse suppressed (fine_pointer=false), a pointer-only update
    // cannot expose the mouse while primary stays none; refreshing device+pointer together
    // transitions directly to phone + mouse in one commit (headless TV -> phone wake).
    let mut tv_to_phone = boot(source);
    tv_to_phone.agent = false;
    assert_eq!(tv_to_phone.set_device_with_pointer(&tv, NONE), (true, None));
    assert_eq!(facts(&tv_to_phone), "none|false|none|false");
    let tv_only_epoch = tv_to_phone.host().kernel().epoch();
    assert_eq!(tv_to_phone.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(tv_to_phone.host().kernel().epoch(), tv_only_epoch);
    assert_eq!(facts(&tv_to_phone), "none|false|none|false");
    assert_eq!(
        tv_to_phone.set_device_with_pointer(&phone(), MOUSE),
        (true, None)
    );
    assert_eq!(tv_to_phone.host().kernel().epoch(), tv_only_epoch + 1);
    assert_eq!(facts(&tv_to_phone), "coarse|true|hover|false");
}

#[test]
fn a_committed_report_is_reported_when_the_commits_work_fails() {
    // The box widens while a mouse is connected, and its resize handler fails
    // at the new width: the report committed, so the reader paints it.
    let source = r#"shape Media
  anyPointer: string[]
component App
  state armed: bool = false
  state n: number = 0
  resource media = exactViewport() as shape Media
  action arm
    armed = true
  action sized(width: number, height: number)
    n = 1 / (armed && width == 200 ? 0 : 1)
  view
    box width=(media.anyPointer.includes("fine") ? 200 : 100) height=10 resize=sized testId="b"
"#;
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(width(&p, "b"), 100.);
    p.host.runner_mut().act("arm", vec![]).unwrap();
    let (committed, error) = p.set_fine_pointer(MOUSE);
    assert!(committed, "{error:?}");
    assert!(error.is_some(), "the resize handler fails at the new width");
    assert_eq!(width(&p, "b"), 200.);
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
}

#[test]
fn a_fine_pointer_report_no_reader_takes_does_no_commit_work() {
    // The box's resize handler grows it, so a resize is always pending: a
    // report that ran the commit's work would deliver one.
    let source = r#"component App
  state w: number = 10
  action grow(width: number, height: number)
    w = w + 1
  view
    box width=w height=10 resize=grow testId="b"
"#;
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    let epoch = p.host().kernel().epoch();
    let w = p.host().runner().slot("w").cloned();
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(p.set_fine_pointer(NONE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(p.host().runner().slot("w").cloned(), w);
}

#[test]
fn a_change_to_or_from_a_television_never_pairs_its_primary_with_a_mouse() {
    let source = r#"shape Media
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
component App
  state refuse: string = ""
  resource media = exactViewport() as shape Media
  derive coarseAlone = media.pointer == "coarse" && !media.anyPointer.includes("fine")
  derive noneWithFine = media.pointer == "none" && media.anyPointer.includes("fine")
  derive guard = 1 / ((refuse == "coarse" && coarseAlone) || (refuse == "none" && noneWithFine) ? 0 : 1)
  action refuseCoarseAlone
    refuse = "coarse"
  action refuseNoneWithFine
    refuse = "none"
  view
    text `${media.pointer}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let tv = Device {
        tv: true,
        touch: false,
        ..phone()
    };
    let mouse_on_a_tv = |p: &Presenter<()>| facts(p) == "none|false|true|hover|1";
    for refusal in [None, Some("refuseCoarseAlone"), Some("refuseNoneWithFine")] {
        let mut p = boot(source);
        p.agent = false;
        assert!(p.set_device(&phone()).is_none());
        assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
        assert_eq!(facts(&p), "coarse|true|true|hover|1");
        if let Some(action) = refusal {
            p.host.runner_mut().act(action, vec![]).unwrap();
        }
        // To a television, with the mouse still connected: one commit clears
        // the secondary input with the primary, never pairing `none` with a mouse.
        assert!(p.set_device(&tv).is_none(), "{refusal:?}");
        assert!(!mouse_on_a_tv(&p), "{refusal:?}");
        assert_eq!(facts(&p), "none|false|false|none|1", "{refusal:?}");
        // Mouse attach/detach reports while on a television commit nothing.
        let tv_epoch = p.host().kernel().epoch();
        assert_eq!(p.set_fine_pointer(NONE), (false, None));
        assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
        assert_eq!(p.host().kernel().epoch(), tv_epoch);
        assert_eq!(facts(&p), "none|false|false|none|1", "{refusal:?}");
        // Back to the phone with the mouse still connected: one commit restores
        // both, never visiting `coarse` alone or pairing `none` with a mouse.
        assert!(p.set_device(&phone()).is_none(), "{refusal:?}");
        assert_eq!(facts(&p), "coarse|true|true|hover|1", "{refusal:?}");
    }

    // Boot order (`canvas/boot.rs`): a mouse present before boot is seeded
    // ahead of `set_device`, so both land in one commit on phone and TV alike.
    for (device, refusal, expected) in [
        (phone(), "refuseCoarseAlone", "coarse|true|true|hover|1"),
        (tv.clone(), "refuseNoneWithFine", "none|false|false|none|1"),
    ] {
        let mut p = boot(source);
        p.agent = false;
        p.host.runner_mut().act(refusal, vec![]).unwrap();
        let epoch = p.host().kernel().epoch();
        assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
        assert_eq!(p.host().kernel().epoch(), epoch);
        assert!(p.set_device(&device).is_none(), "{refusal}");
        assert_eq!(p.host().kernel().epoch(), epoch + 1, "{refusal}");
        assert_eq!(facts(&p), expected, "{refusal}");
    }

    // Without a device report, a `pointer: none` preference still suppresses
    // secondary input so `none` is never paired with a mouse.
    let mut bare = boot(source);
    bare.agent = false;
    assert!(bare
        .set_preferences(exact_runner::Preferences {
            pointer: exact_runner::Pointer::None,
            hover: exact_runner::Hover::None,
            ..bare.host().runner().viewport().preferences
        })
        .is_none());
    assert_eq!(facts(&bare), "none|false|false|none|1");
    let epoch = bare.host().kernel().epoch();
    assert_eq!(bare.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(bare.host().kernel().epoch(), epoch);
    assert_eq!(facts(&bare), "none|false|false|none|1");
}

#[test]
fn a_build_channel_pin_survives_fine_pointer_reports() {
    use serde_json::json;
    let source = r#"shape Media
  prefersColorScheme: string
  prefersContrast: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  view
    text `${media.prefersColorScheme}|${media.prefersContrast}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}` testId="facts"
"#;
    let apply_pin = |p: &mut Presenter<()>| {
        p.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin".into()));
        let link = p.dev.as_mut().unwrap().link.as_mut().unwrap();
        link.frames = vec![json!({
            "kind": "pin",
            "revision": 1,
            "pin": {"scheme": "dark", "contrast": "more"}
        })];
        p.serve_build_channel();
    };

    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(facts(&p), "light|no-preference|true|false|none");
    apply_pin(&mut p);
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|false|none");

    // Unchanged pointer callback (e.g. onStart or unrelated device) commits nothing and keeps the pin.
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(NONE), (false, None));
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|false|none");

    // Attaching and detaching a mouse updates only anyPointer/anyHover while keeping the pin.
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|true|hover");
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|false|none");

    // A plan reading neither anyPointer nor anyHover commits nothing on pointer callbacks under a pin.
    let mut plain = boot(READS);
    plain.agent = false;
    assert!(plain.set_device(&phone()).is_none());
    apply_pin(&mut plain);
    assert!(plain.dark());
    assert_eq!(facts(&plain), "dark false more coarse none");
    let plain_epoch = plain.host().kernel().epoch();
    for present in [NONE, MOUSE, NONE] {
        assert_eq!(plain.set_fine_pointer(present), (false, None));
        assert_eq!(plain.host().kernel().epoch(), plain_epoch);
        assert!(plain.dark());
        assert_eq!(facts(&plain), "dark false more coarse none");
    }
}

#[test]
fn a_build_channel_pin_survives_full_device_reports() {
    use serde_json::json;
    let source = r#"shape Media
  prefersColorScheme: string
  prefersContrast: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  view
    text `${media.prefersColorScheme}|${media.prefersContrast}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}` testId="facts"
"#;
    let send_pin = |p: &mut Presenter<()>, pin: serde_json::Value| {
        if p.dev.is_none() {
            p.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin".into()));
        }
        let link = p.dev.as_mut().unwrap().link.as_mut().unwrap();
        link.frames = vec![json!({"kind": "pin", "revision": 1, "pin": pin})];
        p.serve_build_channel();
    };
    let tv = Device {
        tv: true,
        touch: false,
        ..phone()
    };

    // Headless TV session with dark, high-contrast, and root-font-size pins held:
    // switching to light phone mode with a mouse attached keeps all pinned values in runner and painter.
    let mut p = boot(source);
    p.agent = false;
    assert_eq!(p.set_device_with_pointer(&tv, NONE), (true, None));
    assert!(!p.dark());
    assert_eq!(facts(&p), "light|no-preference|false|false|none");
    send_pin(
        &mut p,
        json!({"scheme": "dark", "contrast": "more", "rootFontSize": 20}),
    );
    assert!(p.dark());
    assert_eq!(p.host().runner().root_font_size(), 20.0);
    assert_eq!(facts(&p), "dark|more|false|false|none");

    assert_eq!(p.set_device_with_pointer(&phone(), MOUSE), (true, None));
    assert!(
        p.dark(),
        "painter keeps pinned dark scheme across full device report"
    );
    assert_eq!(p.host().runner().root_font_size(), 20.0);
    assert_eq!(facts(&p), "dark|more|true|true|hover");

    // A partial pin preserves only pinned axes while letting unpinned device settings update.
    send_pin(&mut p, json!({"scheme": "dark"}));
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|no-preference|true|true|hover");
    let light_high_contrast = Device {
        high_contrast: true,
        ..phone()
    };
    assert_eq!(
        p.set_device_with_pointer(&light_high_contrast, MOUSE),
        (true, None)
    );
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|more|true|true|hover");

    // Dropping the pin hands scheme and contrast back to subsequent device reports.
    send_pin(&mut p, serde_json::Value::Null);
    assert!(!p.dark());
    assert_eq!(facts(&p), "light|no-preference|true|true|hover");
    assert_eq!(p.set_device_with_pointer(&phone(), NONE), (true, None));
    assert!(!p.dark());
    assert_eq!(facts(&p), "light|no-preference|true|false|none");
}

#[test]
fn android_launch_preferences_supply_primary_and_secondary_input_at_first_settlement() {
    let phone_mouse_plan = r#"shape Media
  pointer: string
  hover: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.pointer == "coarse" && media.anyPointer.includes("coarse") && media.anyPointer.includes("fine") && media.anyHover == "hover" ? 1 : 0)
  view
    text `${media.pointer}|${media.anyPointer.includes("coarse")}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let boot_with_prefs = |source: &str, prefs: Option<exact_runner::Preferences>| {
        let mut config = crate::app::Config::from_env(&crate::test_plan(source), "{}");
        config.preferences = prefs;
        crate::app::boot_presenter_with_painter::<()>(&mut config, (400., 500.), PainterBoot::cpu())
    };

    // Without primary/secondary input in launch preferences, the guard fails on first settlement.
    let old_default = Some(exact_runner::Preferences {
        orientation: phone().orientation,
        screen_reader: phone().screen_reader,
        accessibility_text_size: phone().accessibility_text_size(),
        ..Default::default()
    });
    assert!(
        boot_with_prefs(phone_mouse_plan, old_default).is_err(),
        "default launch preferences leave pointer=fine before set_device"
    );

    // With Device::launch_preferences, phone + mouse succeeds on first settlement and needs no
    // follow-up preference commit when set_fine_pointer and set_device sync the same readings.
    let (mut p, error) = boot_with_prefs(
        phone_mouse_plan,
        Some(phone().launch_preferences(MOUSE, false)),
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.agent = false;
    assert_eq!(facts(&p), "coarse|true|true|hover|1");
    let epoch = p.host().kernel().epoch();
    assert_eq!(p.set_fine_pointer(MOUSE), (false, None));
    assert!(p.set_device(&phone()).is_none());
    assert_eq!(p.host().kernel().epoch(), epoch);
    assert_eq!(facts(&p), "coarse|true|true|hover|1");

    // A touch phone with Remove Animations, night mode, high contrast and bold text boots with the
    // complete device snapshot on its first settlement (never pointer="coarse" with reduced_motion=false).
    let reduced_phone_plan = r#"shape Media
  pointer: string
  prefersReducedMotion: bool
  prefersColorScheme: string
  prefersContrast: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.pointer == "coarse" && !media.prefersReducedMotion ? 0 : 1)
  view
    text `${media.pointer}|${media.prefersReducedMotion}|${media.prefersColorScheme}|${media.prefersContrast}|${guard}` testId="facts"
"#;
    let configured_phone = Device {
        reduced_motion: true,
        night: true,
        high_contrast: true,
        bold_text: true,
        ..phone()
    };
    let launch_prefs = configured_phone.launch_preferences(NONE, false);
    assert!(launch_prefs.reduced_motion);
    assert!(launch_prefs.dark);
    assert_eq!(launch_prefs.contrast, exact_runner::Contrast::More);
    assert!(launch_prefs.bold_text);
    let (mut p_reduced, error) = boot_with_prefs(reduced_phone_plan, Some(launch_prefs)).unwrap();
    assert!(error.is_none(), "{error:?}");
    p_reduced.agent = false;
    assert!(p_reduced.dark());
    assert_eq!(facts(&p_reduced), "coarse|true|dark|more|1");
    let epoch = p_reduced.host().kernel().epoch();
    assert_eq!(
        p_reduced.set_device_with_pointer(&configured_phone, NONE),
        (true, None)
    );
    assert_eq!(p_reduced.host().kernel().epoch(), epoch);

    // A television with a mouse attached never exposes fine/hover at first settlement.
    let tv_plan = r#"shape Media
  pointer: string
  anyPointer: string[]
  anyHover: string
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.pointer == "none" && !media.anyPointer.includes("fine") && media.anyHover == "none" ? 1 : 0)
  view
    text `${media.pointer}|${media.anyPointer.includes("fine")}|${media.anyHover}|${guard}` testId="facts"
"#;
    let tv = Device {
        tv: true,
        touch: false,
        ..phone()
    };
    let (p_tv, error) =
        boot_with_prefs(tv_plan, Some(tv.launch_preferences(MOUSE, false))).unwrap();
    assert!(error.is_none(), "{error:?}");
    assert_eq!(facts(&p_tv), "none|false|none|1");

    // Phone without mouse and agent launches both suppress secondary input at first settlement.
    let phone_no_mouse = phone().launch_preferences(NONE, false);
    assert_eq!(
        (
            phone_no_mouse.pointer,
            phone_no_mouse.hover,
            phone_no_mouse.extra_input
        ),
        (exact_runner::Pointer::Coarse, exact_runner::Hover::None, 0)
    );
    let agent_with_mouse = phone().launch_preferences(MOUSE, true);
    assert_eq!(
        (
            agent_with_mouse.pointer,
            agent_with_mouse.hover,
            agent_with_mouse.extra_input,
            agent_with_mouse.screen_reader
        ),
        (
            exact_runner::Pointer::Coarse,
            exact_runner::Hover::None,
            0,
            exact_runner::ScreenReader::Unknown
        )
    );
}

#[test]
fn switching_to_dark_mode_starts_newly_mounted_animations_in_dark_appearance() {
    let source = r##"keyframes flash
  from background-color="light-dark(#ff0000, #0000ff)"
  to background-color="light-dark(#ff0000, #0000ff)"
shape Media
  prefersColorScheme: string
  anyPointer: string[]
component App
  state blockDarkMouse: bool = false
  resource media = exactViewport() as shape Media
  derive guard = 1 / (blockDarkMouse && media.prefersColorScheme == "dark" && media.anyPointer.includes("fine") ? 0 : 1)
  action armBlock
    blockDarkMouse = true
  view
    column width=200 height=200
      box width=40 height=40 animation="flash 1s linear infinite" testId="existing_anim"
      box width=40 height=40 background-color="light-dark(#ff0000, #0000ff)" transition="background-color 200ms linear" testId="existing_trans"
      if media.prefersColorScheme == "dark"
        box width=40 height=40 animation="flash 1s linear infinite" testId="anim"
      text `${media.prefersColorScheme}|${media.anyPointer.includes("fine")}|${guard}` testId="facts"
"##;
    let rgb = |p: &mut Presenter<()>, test_id: &str| {
        let px = p.frame();
        let key = p.host().kernel().find_by_test_id(test_id)[0];
        let id = p.host().kernel().node_by_key(key).unwrap().id;
        let rect = p.rect_of(id).expect("painted");
        let c = px
            .pixel((rect.0 + 20.0) as u32, (rect.1 + 20.0) as u32)
            .unwrap();
        [c.red(), c.green(), c.blue()]
    };
    let dark = Device {
        night: true,
        ..phone()
    };

    // Direct light -> dark switch: newly mounted dark-only animation paints blue (dark),
    // already-playing keyframes keep their starting red (LLP 1062 D9), and existing
    // `light-dark()` transitions still start from light and finish dark.
    let mut p = boot(source);
    p.agent = false;
    assert!(p.set_device(&phone()).is_none());
    p.frame();
    assert_eq!(rgb(&mut p, "existing_anim"), [255, 0, 0]);
    assert_eq!(rgb(&mut p, "existing_trans"), [255, 0, 0]);
    assert!(p.set_device(&dark).is_none());
    assert!(p.dark());
    assert_eq!(facts(&p), "dark|false|1");
    assert_eq!(
        rgb(&mut p, "anim"),
        [0, 0, 255],
        "newly mounted dark-mode keyframes must start in dark appearance"
    );
    assert_eq!(
        rgb(&mut p, "existing_anim"),
        [255, 0, 0],
        "already-playing keyframes keep their starting appearance across a live switch"
    );
    assert_eq!(
        rgb(&mut p, "existing_trans"),
        [255, 0, 0],
        "existing light-dark transition starts from its prior light colour"
    );
    assert_eq!(p.clock(250.0).1, None);
    assert_eq!(
        rgb(&mut p, "existing_trans"),
        [0, 0, 255],
        "existing light-dark transition settles to dark"
    );

    // Refused dark switch retried on mouse detach: newly mounted animation also starts in dark.
    let mut retry = boot(source);
    retry.agent = false;
    assert_eq!(retry.set_device_with_pointer(&phone(), MOUSE), (true, None));
    retry.frame();
    retry.host.runner_mut().act("armBlock", vec![]).unwrap();
    assert!(retry.set_device(&dark).is_some());
    assert!(!retry.dark());
    assert_eq!(facts(&retry), "light|true|1");
    assert_eq!(retry.set_fine_pointer(NONE), (true, None));
    assert!(retry.dark());
    assert_eq!(facts(&retry), "dark|false|1");
    assert_eq!(
        rgb(&mut retry, "anim"),
        [0, 0, 255],
        "dark-mode keyframes mounted on preference retry must start in dark appearance"
    );
}

#[test]
fn cold_launch_on_dark_phone_with_saved_light_scheme_paints_startup_keyframes_light() {
    use exact_runner::{DataError, DataSource};
    use std::sync::atomic::{AtomicUsize, Ordering};

    static SEQ: AtomicUsize = AtomicUsize::new(0);
    std::thread_local! {
        static APP_ID: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    }
    struct SavedScheme(String);
    impl Default for SavedScheme {
        fn default() -> Self {
            Self(APP_ID.with(|id| id.borrow().clone()))
        }
    }
    impl DataSource for SavedScheme {
        fn app_id(&self) -> &str {
            &self.0
        }
        fn query(
            &mut self,
            name: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
    }
    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let source = r##"keyframes flash
  from background-color="light-dark(#ff0000, #0000ff)"
  to background-color="light-dark(#ff0000, #0000ff)"
component App
  action pickLight
    setScheme("light")
  view
    box width=40 height=40 animation="flash 1s linear infinite" testId="startup"
"##;

    let boot_saved = |device_night: bool, saved_json: &[u8]| {
        let id = format!(
            "test.exact.saved-scheme-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let root = crate::picker::store_root(&id)
            .unwrap()
            .expect("test store root");
        let _cleanup = Cleanup(root.clone());
        let kv = ibex2::kv::FileStore::new(root.join("kv"));
        ibex2::kv::KvStore::set(
            &kv,
            exact_data::storage::PERSISTED_SCOPE,
            "#scheme",
            saved_json,
        )
        .unwrap();
        APP_ID.with(|slot| *slot.borrow_mut() = id);
        let dev = Device {
            night: device_night,
            ..phone()
        };
        let mut config = crate::app::Config::from_env(&crate::test_plan(source), "{}");
        config.preferences = Some(dev.launch_preferences(NONE, false));
        let (mut p, error) = crate::app::boot_presenter_with_painter::<SavedScheme>(
            &mut config,
            (200., 200.),
            PainterBoot::cpu(),
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let px = p.frame();
        let key = p.host().kernel().find_by_test_id("startup")[0];
        let node_id = p.host().kernel().node_by_key(key).unwrap().id;
        let rect = p.rect_of(node_id).expect("painted");
        let c = px
            .pixel((rect.0 + 20.0) as u32, (rect.1 + 20.0) as u32)
            .unwrap();
        (p.dark(), p.scheme, [c.red(), c.green(), c.blue()])
    };

    // Dark phone with saved setScheme("light"): presenter and startup keyframes are both light (red).
    let (dark, scheme, rgb) = boot_saved(true, br#""light""#);
    assert!(!dark, "presenter restored light scheme");
    assert_eq!(scheme, (Some(false), true));
    assert_eq!(
        rgb,
        [255, 0, 0],
        "startup keyframes on dark phone with saved light scheme must paint red, not blue"
    );

    // Light phone with saved setScheme("dark"): presenter and startup keyframes are both dark (blue).
    let (dark, scheme, rgb) = boot_saved(false, br#""dark""#);
    assert!(dark, "presenter restored dark scheme");
    assert_eq!(scheme, (Some(true), false));
    assert_eq!(
        rgb,
        [0, 0, 255],
        "startup keyframes on light phone with saved dark scheme must paint blue, not red"
    );
}

#[test]
fn released_build_channel_pin_is_not_restored_by_pointer_retry() {
    use serde_json::json;
    let source = r#"shape Media
  prefersContrast: string
  orientationType: string
  anyPointer: string[]
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.prefersContrast == "more" && media.anyPointer.includes("fine") ? 0 : 1)
  view
    text `${media.prefersContrast}|${media.orientationType}|${media.anyPointer.includes("fine")}|${guard}` testId="facts"
"#;
    let send_pin = |p: &mut Presenter<()>, rev: u64, pin: serde_json::Value| {
        if p.dev.is_none() {
            p.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin".into()));
        }
        let link = p.dev.as_mut().unwrap().link.as_mut().unwrap();
        link.frames = vec![json!({"kind": "pin", "revision": rev, "pin": pin})];
        p.serve_build_channel();
    };
    let portrait = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 0)),
        ..phone()
    };
    let landscape = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 1)),
        ..portrait.clone()
    };

    let mut p = boot(source);
    p.agent = false;
    assert_eq!(p.set_device_with_pointer(&portrait, MOUSE), (true, None));
    assert_eq!(facts(&p), "no-preference|portrait-primary|true|1");

    // Request a high-contrast pin (refused while mouse attached), rotate (refused), clear pin, unplug mouse.
    send_pin(&mut p, 1, json!({"contrast": "more"}));
    assert_eq!(facts(&p), "no-preference|portrait-primary|true|1");
    assert!(p.set_device(&landscape).is_some());
    assert_eq!(facts(&p), "no-preference|portrait-primary|true|1");
    send_pin(&mut p, 2, serde_json::Value::Null);
    assert_eq!(facts(&p), "no-preference|portrait-primary|true|1");

    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert_eq!(
        facts(&p),
        "no-preference|landscape-primary|false|1",
        "unplugging mouse must retry physical landscape orientation without restoring released contrast pin"
    );

    // If the contrast pin is still held when the mouse unplugs, the held pin applies at retry time.
    let mut held = boot(source);
    held.agent = false;
    assert_eq!(held.set_device_with_pointer(&portrait, MOUSE), (true, None));
    send_pin(&mut held, 1, json!({"contrast": "more"}));
    assert!(held.set_device(&landscape).is_some());
    assert_eq!(held.set_fine_pointer(NONE), (true, None));
    assert_eq!(
        facts(&held),
        "more|landscape-primary|false|1",
        "a pin still held at retry time applies beside the retried physical orientation"
    );
}

#[test]
fn pointer_retry_applies_pin_requested_after_refused_device_change() {
    use serde_json::json;
    let source = r#"shape Media
  prefersColorScheme: string
  prefersContrast: string
  orientationType: string
  anyPointer: string[]
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / ((media.orientationType == "landscape-primary" || media.prefersContrast == "more" || media.prefersColorScheme == "dark") && media.anyPointer.includes("fine") ? 0 : 1)
  view
    text `${media.prefersColorScheme}|${media.prefersContrast}|${media.orientationType}|${media.anyPointer.includes("fine")}|${guard}` testId="facts"
"#;
    let send_pin = |p: &mut Presenter<()>, rev: u64, pin: serde_json::Value| {
        if p.dev.is_none() {
            p.set_development(Some("http://127.0.0.1:9/".into()), Some("plan-pin".into()));
        }
        let link = p.dev.as_mut().unwrap().link.as_mut().unwrap();
        link.frames = vec![json!({"kind": "pin", "revision": rev, "pin": pin})];
        p.serve_build_channel();
    };
    let portrait = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 0)),
        ..phone()
    };
    let landscape = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 1)),
        ..portrait.clone()
    };

    // Rotate first (refused while mouse attached), request "more" contrast pin second (refused),
    // then unplug mouse so both landscape orientation and the held contrast pin succeed.
    let mut p = boot(source);
    p.agent = false;
    assert_eq!(p.set_device_with_pointer(&portrait, MOUSE), (true, None));
    assert_eq!(facts(&p), "light|no-preference|portrait-primary|true|1");
    assert!(p.set_device(&landscape).is_some());
    assert_eq!(facts(&p), "light|no-preference|portrait-primary|true|1");
    send_pin(&mut p, 1, json!({"contrast": "more"}));
    assert_eq!(facts(&p), "light|no-preference|portrait-primary|true|1");
    assert_eq!(p.set_fine_pointer(NONE), (true, None));
    assert_eq!(
        facts(&p),
        "light|more|landscape-primary|false|1",
        "pointer retry must apply a held contrast pin requested after the refused rotation"
    );

    // Same sequence with both scheme and contrast pins requested after the refused rotation.
    let mut both = boot(source);
    both.agent = false;
    assert_eq!(both.set_device_with_pointer(&portrait, MOUSE), (true, None));
    assert!(both.set_device(&landscape).is_some());
    send_pin(&mut both, 1, json!({"scheme": "dark", "contrast": "more"}));
    assert_eq!(both.set_fine_pointer(NONE), (true, None));
    assert!(both.dark());
    assert_eq!(
        facts(&both),
        "dark|more|landscape-primary|false|1",
        "pointer retry must apply all currently held preference pins"
    );

    // Without pending device fields, an unrelated always-refused pin must not block pointer changes.
    let always_refuse_contrast = r#"shape Media
  prefersContrast: string
  anyPointer: string[]
component App
  resource media = exactViewport() as shape Media
  derive guard = 1 / (media.prefersContrast == "more" ? 0 : 1)
  view
    text `${media.prefersContrast}|${media.anyPointer.includes("fine")}|${guard}` testId="facts"
"#;
    let mut clean = boot(always_refuse_contrast);
    clean.agent = false;
    assert_eq!(clean.set_device_with_pointer(&portrait, NONE), (true, None));
    send_pin(&mut clean, 1, json!({"contrast": "more"}));
    assert_eq!(facts(&clean), "no-preference|false|1");
    assert_eq!(clean.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(facts(&clean), "no-preference|true|1");
}

#[test]
fn live_pointer_and_device_reports_start_transitions_at_live_clock_time() {
    use std::cell::Cell;
    use std::rc::Rc;

    let source = r##"shape Media
  anyHover: string
  orientationType: string
component App
  resource media = exactViewport() as shape Media
  view
    column width=200 height=200
      box width=40 height=40 opacity=(media.anyHover == "hover" ? 1 : 0) transition="opacity 200ms linear" testId="hover_box"
      box width=40 height=40 background-color="light-dark(#ff0000, #0000ff)" transition="background-color 200ms linear" testId="scheme_box"
      text `${media.anyHover}|${media.orientationType}` testId="facts"
"##;
    let opacity_of = |p: &Presenter<()>, test_id: &str| {
        let k = p.host().kernel();
        let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
        p.host().presented(id).opacity
    };
    let rgb_of = |p: &mut Presenter<()>, test_id: &str| {
        let px = p.frame();
        let key = p.host().kernel().find_by_test_id(test_id)[0];
        let id = p.host().kernel().node_by_key(key).unwrap().id;
        let rect = p.rect_of(id).expect("painted");
        let c = px
            .pixel((rect.0 + 20.0) as u32, (rect.1 + 20.0) as u32)
            .unwrap();
        [c.red(), c.green(), c.blue()]
    };
    let portrait = Device {
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 0)),
        ..phone()
    };
    let landscape_dark = Device {
        night: true,
        orientation: Some(exact_runner::ScreenOrientation::rotated(true, 1)),
        ..portrait.clone()
    };

    // 1. Standalone mouse attach after an idle gap (1,000 ms -> 9,000 ms).
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    let mut p = boot(source);
    p.agent = false;
    p.set_live_clock(Some(Rc::new(move || read.get())));
    assert_eq!(p.set_device_with_pointer(&portrait, NONE), (true, None));
    p.frame();
    wall.set(1000.0);
    p.tick(1000.0);
    p.frame();
    assert_eq!(p.host().now(), 1000.0);
    assert_eq!(opacity_of(&p, "hover_box"), 0.0);

    wall.set(9000.0);
    assert_eq!(p.set_fine_pointer(MOUSE), (true, None));
    assert_eq!(p.host().now(), 9000.0);
    p.tick(9000.0);
    assert!(
        opacity_of(&p, "hover_box").abs() < 1e-3,
        "first sample at 9,000 ms must start at 0, not skip the 200 ms transition: {}",
        opacity_of(&p, "hover_box")
    );
    p.tick(9100.0);
    assert!(
        (opacity_of(&p, "hover_box") - 0.5).abs() < 0.02,
        "midpoint at 9,100 ms should be ~0.5: {}",
        opacity_of(&p, "hover_box")
    );
    p.tick(9200.0);
    assert!(
        (opacity_of(&p, "hover_box") - 1.0).abs() < 1e-3,
        "settled at 9,200 ms: {}",
        opacity_of(&p, "hover_box")
    );

    // 2. Combined device-and-pointer report after an idle gap (1,000 ms -> 9,000 ms):
    // both the anyHover opacity transition and the light-dark() colour transition begin at 9,000 ms.
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    let mut combined = boot(source);
    combined.agent = false;
    combined.set_live_clock(Some(Rc::new(move || read.get())));
    assert_eq!(
        combined.set_device_with_pointer(&portrait, NONE),
        (true, None)
    );
    combined.frame();
    wall.set(1000.0);
    combined.tick(1000.0);
    assert_eq!(rgb_of(&mut combined, "scheme_box"), [255, 0, 0]);
    assert_eq!(opacity_of(&combined, "hover_box"), 0.0);

    wall.set(9000.0);
    assert_eq!(
        combined.set_device_with_pointer(&landscape_dark, MOUSE),
        (true, None)
    );
    assert_eq!(combined.host().now(), 9000.0);
    combined.tick(9000.0);
    assert!(
        opacity_of(&combined, "hover_box").abs() < 1e-3,
        "combined report must start opacity transition at 9,000 ms: {}",
        opacity_of(&combined, "hover_box")
    );
    assert_eq!(
        rgb_of(&mut combined, "scheme_box"),
        [255, 0, 0],
        "combined report must start light-dark colour transition at 9,000 ms"
    );
    combined.tick(9100.0);
    assert!(
        (opacity_of(&combined, "hover_box") - 0.5).abs() < 0.02,
        "combined midpoint at 9,100 ms: {}",
        opacity_of(&combined, "hover_box")
    );
    let mid_rgb = rgb_of(&mut combined, "scheme_box");
    assert!(
        mid_rgb != [255, 0, 0] && mid_rgb != [0, 0, 255],
        "scheme colour at 9,100 ms must be mid-transition: {mid_rgb:?}"
    );
    combined.tick(9200.0);
    assert!((opacity_of(&combined, "hover_box") - 1.0).abs() < 1e-3);
    assert_eq!(rgb_of(&mut combined, "scheme_box"), [0, 0, 255]);

    // 3. Display host with frame-presented motion (Android CanvasHost): holding starts at 9,000 ms
    // so a frame at 9,016 ms does not treat the hold as overdue and skip the transition.
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    let mut presented = boot(source);
    presented.agent = false;
    presented.presents_pictures(true);
    presented.set_live_clock(Some(Rc::new(move || read.get())));
    assert_eq!(
        presented.set_device_with_pointer(&portrait, NONE),
        (true, None)
    );
    let first = presented.picture_carried();
    presented.frame();
    assert_eq!(presented.picture_presented(first, 0.0), None);
    wall.set(1000.0);
    assert_eq!(presented.reader_clock(1000.0, true, true), None);
    presented.frame();

    wall.set(9000.0);
    assert_eq!(presented.set_fine_pointer(MOUSE), (true, None));
    wall.set(9016.0);
    assert_eq!(presented.reader_clock(9016.0, true, true), None);
    assert!(
        opacity_of(&presented, "hover_box").abs() < 1e-3,
        "held transition must not be released as overdue at 9,016 ms: {}",
        opacity_of(&presented, "hover_box")
    );
    let carried = presented.picture_carried();
    presented.frame();
    assert_eq!(presented.picture_presented(carried, 9020.0), None);
    wall.set(9120.0);
    assert_eq!(presented.reader_clock(9120.0, true, true), None);
    assert!(
        (opacity_of(&presented, "hover_box") - 0.5).abs() < 0.02,
        "presented transition midpoint at 9,120 ms: {}",
        opacity_of(&presented, "hover_box")
    );

    // 4. An app reading neither anyPointer nor anyHover leaves host time untouched on mouse attach.
    let wall = Rc::new(Cell::new(0.0));
    let read = wall.clone();
    let mut plain = boot("component App\n  view\n    text \"plain\" testId=\"facts\"\n");
    plain.agent = false;
    plain.set_live_clock(Some(Rc::new(move || read.get())));
    assert_eq!(plain.set_device_with_pointer(&portrait, NONE), (true, None));
    plain.frame();
    wall.set(1000.0);
    plain.tick(1000.0);
    wall.set(9000.0);
    assert_eq!(plain.set_fine_pointer(MOUSE), (false, None));
    assert_eq!(plain.host().now(), 1000.0);
}
