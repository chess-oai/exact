use super::*;
use exact_runner::exact_canvas::{Context2d, DrawError, Frame};
use serde_json::{json, Value as Json};

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

struct Dot;

impl DataSource for Dot {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn canvas_surfaces(&self) -> Vec<(String, usize)> {
        vec![("dot".into(), 1)]
    }
    fn draw_2d(
        &mut self,
        _: &str,
        _: &[Value],
        ctx: &Context2d,
        _: &Frame,
    ) -> Result<bool, DrawError> {
        ctx.fill_rect(0., 0., 4., 4.);
        Ok(false)
    }
}

fn output<D: DataSource>(bridge: &Bridge<D>, len: u32) -> Json {
    serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap()
}

fn preserves_state(refuse: impl FnOnce(&mut Bridge<Dot>, u32) -> u32, error: &str) {
    let plan = contract::compile(
        r#"component App
  state shown = false
  action show
    shown = true
  task timer mount
    every(1000, show)
  view
    column
      button press=show testId="show"
        text "Show"
      box opacity=(shown ? 0.5 : 1) transition="opacity 200ms linear"
      canvas surface=dot(shown) width=40 height=40 testId="dot"
      if shown
        text "Shown"
"#,
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    bridge.canvas_defer(true);
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    let view = kernel
        .node_by_key(kernel.find_by_test_id("show")[0])
        .unwrap()
        .id;
    let len = bridge.dispatch(view, 0, 0, 10.);
    let made = output(&bridge, len);
    assert_eq!(made["timers"], true, "{made}");
    assert_eq!(made["motion"], true, "{made}");
    assert_eq!(made["canvasOwed"], true, "{made}");
    assert_eq!(made["timer_due_ms"], 1000., "{made}");
    assert!(made["ops"]
        .as_array()
        .unwrap()
        .iter()
        .any(|op| op["op"] == "create"));
    assert!(!made["ops"]
        .as_array()
        .unwrap()
        .iter()
        .any(|op| op["op"] == "canvas2d"));

    let len = refuse(&mut bridge, view);
    let refused = output(&bridge, len);
    assert!(
        refused["error"].as_str().is_some_and(|s| s.contains(error)),
        "{refused}"
    );
    assert_eq!(refused["ops"], json!([]), "{refused}");
    for field in ["timers", "timer_due_ms", "motion", "canvasOwed", "clock"] {
        assert_eq!(refused[field], made[field], "{field}: {refused}");
    }
    let len = bridge.canvas_draw();
    let drawn = output(&bridge, len);
    assert!(
        drawn["ops"]
            .as_array()
            .unwrap()
            .iter()
            .any(|op| op["op"] == "canvas2d"),
        "{drawn}"
    );
    assert_ne!(drawn["canvasOwed"], true, "{drawn}");
}

fn dispatch_refusal(kind: u32, payload: &str, error: &str) {
    preserves_state(
        |bridge, view| {
            let len = bridge.input_write(payload.as_bytes());
            bridge.dispatch(view, kind, len, 500.)
        },
        error,
    );
}

#[test]
fn invalid_press_keeps_state() {
    dispatch_refusal(0, "invalid", "invalid press modifiers");
}

/// LLP 1094.000 D16: a drag source's start (69) and end (70) reach the
/// runner's decoder, which refuses a payload it does not read.
#[test]
fn invalid_drag_source_event_keeps_state() {
    dispatch_refusal(69, "invalid", "invalid dragstart event");
    dispatch_refusal(70, "1,2\nmove", "invalid dragend event");
}

#[test]
fn invalid_picked_files_keeps_state() {
    dispatch_refusal(26, "invalid", "invalid picked files");
}

#[test]
fn invalid_checked_change_keeps_state() {
    dispatch_refusal(24, "invalid", "invalid checked state");
}

#[test]
fn invalid_checked_input_keeps_state() {
    dispatch_refusal(25, "invalid", "invalid checked state");
}

#[test]
fn invalid_host_event_keeps_state() {
    dispatch_refusal(13, "invalid", "invalid scroll");
}

#[test]
fn invalid_reorder_keeps_state() {
    dispatch_refusal(18, "invalid", "invalid reorder event");
}

/// LLP 1011 §2: a load whose natural size is no size is refused before the
/// clock moves.
#[test]
fn invalid_image_natural_size_keeps_state() {
    dispatch_refusal(8, "NaN,1", "invalid image natural size");
}

/// LLP 1011 §2: an image's `load` comes as Swift sends it, kind 8 with no
/// payload after `exact_intrinsic` reported the picture's size, and its
/// action's `ImageLoadEvent` is that size.
#[test]
fn an_image_load_hands_the_size_exact_intrinsic_reported() {
    let plan = contract::compile(
        r#"component App
  state seen = ""
  action loaded(e: ImageLoadEvent)
    seen = `${e.naturalWidth}x${e.naturalHeight}`
  view
    image "https://example.com/a.png" load=loaded testId="picture"
"#,
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    let view = (kernel.node_by_key(kernel.find_by_test_id("picture")[0]))
        .unwrap()
        .id;
    bridge.intrinsic(view, 640., 427.);
    let len = bridge.dispatch(view, 8, 0, 10.);
    assert!(output(&bridge, len)["error"].is_null());
    let seen = bridge.host.as_ref().unwrap().runner().slot("seen").cloned();
    assert_eq!(seen, Some(Value::str("640x427")));
}

#[test]
fn unknown_event_keeps_state() {
    dispatch_refusal(0x7FFF_FFFF, "", "unknown event kind");
}

#[test]
fn invalid_surface_record_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(b"\xff");
            bridge.surface_record(len)
        },
        "surface record: invalid UTF-8",
    );
}

#[test]
fn invalid_place_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(b"en-US");
            bridge.set_place(len)
        },
        "place: expected locale NUL timeZone",
    );
}

#[test]
fn invalid_mode_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(b"invalid");
            bridge.set_mode(len)
        },
        "mode: expected axis=value pins",
    );
}

#[test]
fn rejected_mode_pins_keep_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(b"missing=value");
            bridge.set_mode(len)
        },
        "mode:",
    );
}

#[test]
fn a_borrowed_runtime_marks_its_answer_busy() {
    thread_local! {
        static RUNTIMES: RefCell<Registry<Dot>> = RefCell::new(Registry::default());
    }
    let rt = RUNTIMES.with(|r| r.borrow_mut().create());
    with_runtime(
        &RUNTIMES,
        rt,
        false,
        |_, _| {
            let len = with_runtime(
                &RUNTIMES,
                rt,
                false,
                |_, _| panic!("a reentrant call must not reach the borrowed host"),
                |len| len,
            );
            REFUSAL.with(|r| {
                let r = r.borrow();
                let batch: Json = serde_json::from_slice(&r[..len as usize]).unwrap();
                assert_eq!(batch["busy"], true, "{batch}");
                assert!(batch["error"].as_str().unwrap().contains("busy:"));
            });
        },
        |_| panic!("the outer call is available"),
    );
    RUNTIMES.with(|r| assert!(r.borrow_mut().destroy(rt)));
}

#[test]
fn truncated_intrinsics_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(&[0]);
            bridge.intrinsics(len)
        },
        "intrinsics: truncated record",
    );
}

#[test]
fn truncated_covers_keeps_state() {
    let placement = |kind: u32| {
        let mut record = vec![0; 28];
        record[4..8].copy_from_slice(&kind.to_le_bytes());
        record
    };
    for record in [vec![0], placement(6), placement(13)] {
        preserves_state(
            |bridge, view| {
                if record.len() == 28 {
                    let mut complete = record.clone();
                    complete.resize(36, 0);
                    complete[..4].copy_from_slice(&view.to_le_bytes());
                    complete[24..28].copy_from_slice(&view.to_le_bytes());
                    let len = bridge.input_write(&complete);
                    let batch = bridge.covers(len);
                    assert!(output(bridge, batch)["error"].is_null());
                }
                let len = bridge.input_write(&record);
                bridge.covers(len)
            },
            "covers: truncated record",
        );
    }
}

#[test]
fn truncated_colors_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(&[0]);
            bridge.colors(len)
        },
        "colors: truncated record",
    );
}

#[test]
fn failed_fresh_boot_keeps_state() {
    preserves_state(
        |bridge, _| bridge.boot(&[], Dot, Hooks::none(), 390., 844.),
        "boot:",
    );
}

#[test]
fn malformed_view_keeps_state() {
    preserves_state(
        |bridge, _| {
            let len = bridge.input_write(&[0]);
            bridge.view(len)
        },
        "view: malformed",
    );
}

/// `exact_view`'s words: the mask, eight floats, the regions' count and
/// `regions`, then `tail` (the segments' count and rects).
fn view_words(mask: u32, regions: &[f32], tail: &[u32]) -> Vec<u8> {
    let mut words = vec![mask];
    words.extend([0.0f32; 8].map(f32::to_bits));
    words.push(regions.len() as u32);
    words.extend(regions.iter().map(|r| r.to_bits()));
    words.extend(tail);
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn a_view_lays_out_its_viewport_and_owner_blocks_once() {
    let plan = contract::compile(
        "component App\n  view\n    column width=\"100%\" height=\"100%\"\n      column testId=\"route\" width=\"100%\" height=\"100%\"\n        box width=\"50vw\" height=10\n",
    ).unwrap().encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 402., 874.);
    let host = bridge.host.as_ref().unwrap();
    let kernel = host.runner().kernel();
    let id = kernel
        .node_by_key(kernel.find_by_test_id("route")[0])
        .unwrap()
        .id;
    let before = host.layout_calls;
    let mut wire = view_words(8 | 32 | 64, &[], &[200.0f32.to_bits()]);
    wire[28..36].copy_from_slice(&[380.0f32.to_le_bytes(), 700.0f32.to_le_bytes()].concat());
    for word in [id, 4, 360.0f32.to_bits(), 600.0f32.to_bits(), 0, 0, 228] {
        wire.extend(word.to_le_bytes());
    }
    let len = bridge.input_write(&wire);
    let len = bridge.view(len);
    let batch = output(&bridge, len);
    assert!(batch["error"].is_null(), "{batch}");
    let host = bridge.host.as_ref().unwrap();
    assert_eq!(host.layout_calls - before, 1);
    let frame = host.runner().kernel().node(id).unwrap().frame;
    assert_eq!((frame.width, frame.height), (360., 600.));
    assert_eq!(host.runner().viewport().keyboard_height, 200.);
    assert_eq!(host.runner().kernel().env().viewport_width, 380.);
    // Taking the block back without a viewport change still lays out once.
    let before = host.layout_calls;
    let len = bridge.input_write(&view_words(64, &[], &[id, 5, 0, 0, 0, 0]));
    let len = bridge.view(len);
    assert!(output(&bridge, len)["error"].is_null());
    let host = bridge.host.as_ref().unwrap();
    assert_eq!(host.layout_calls - before, 1);
    assert!(host.runner().kernel().host_block(id).is_none());
    assert_eq!(host.runner().kernel().node(id).unwrap().frame.width, 380.);
}

/// `exact_view`'s 256: the window's display mode and full screen go with the
/// viewport's size in one commit, or, refused, with nothing (LLP 1039 D7).
#[test]
fn a_windows_mode_goes_with_its_size_or_not_at_all() {
    let source = "shape V\n  width: number\n  displayMode: string\n  fullscreen: bool\ncomponent App\n  state bad = 0\n  resource v = exactViewport() as shape V\n  derive spare = 1 / (1200 - v.width)\n  action resized(w: number, h: number, r: DOMRectReadOnly)\n    bad = 1 / (1300 - w)\n  view\n    column width=\"100%\" height=\"100%\" resize=resized\n      text `${v.width} ${v.displayMode} ${v.fullscreen} ${spare}`\n";
    let plan = contract::compile(source).unwrap().encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 900., 600.);
    bridge.set_preferences(1 | (1 << 4)); // reduced motion, dark
    let windowed: u32 = 1 | (1 << 4);
    let full: u32 = (2 << 11) | (1 << 28) | windowed;
    let send_word = |bridge: &mut Bridge<Dot>, mask: u32, width: f32, word: u32| {
        let mut wire = view_words(mask, &[], &[word]);
        wire[28..36].copy_from_slice(&[width.to_le_bytes(), 800.0f32.to_le_bytes()].concat());
        let len = bridge.input_write(&wire);
        let out = bridge.view(len);
        output(bridge, out)
    };
    let send =
        |bridge: &mut Bridge<Dot>, mask: u32, width: f32| send_word(bridge, mask, width, full);
    let seen = |bridge: &Bridge<Dot>| {
        let state = exact_runner::agent::state(bridge.host.as_ref().unwrap().runner());
        let state: Json = serde_json::from_str(&state).unwrap();
        let v = &state["resources"]["v"];
        (
            v["width"].clone(),
            v["displayMode"].clone(),
            v["fullscreen"].clone(),
        )
    };

    // A size alone that a reader cannot take changes nothing: it is to be sent again.
    let mut wire = view_words(8, &[], &[]);
    wire[28..36].copy_from_slice(&[1200.0f32.to_le_bytes(), 800.0f32.to_le_bytes()].concat());
    let len = bridge.input_write(&wire);
    let out = bridge.view(len);
    let alone = output(&bridge, out);
    assert_eq!(alone["refused"], true, "{alone}");

    // A reader that cannot take the width refuses the mode with it.
    let refused = send(&mut bridge, 8 | 256, 1200.);
    assert_eq!(refused["refused"], true, "{refused}");
    assert_eq!(
        seen(&bridge),
        (json!(900), json!("standalone"), json!(false))
    );
    assert!(!bridge.preferences.fullscreen);

    // Taken, both change in one commit, the other preferences kept; a reload boots with them.
    let host = bridge.host.as_ref().unwrap();
    let ratio = host.runner().viewport().device_pixel_ratio;
    let commits = exact_runner::agent::logs(host.runner(), 0)
        .matches("viewport (")
        .count();
    let taken = send(&mut bridge, 8 | 256, 1250.);
    assert!(taken["refused"].is_null(), "{taken}");
    assert_eq!(
        seen(&bridge),
        (json!(1250), json!("fullscreen"), json!(true))
    );
    let host = bridge.host.as_ref().unwrap();
    let logs = exact_runner::agent::logs(host.runner(), 0);
    assert_eq!(logs.matches("viewport (").count(), commits + 1, "{logs}");
    let held = host.runner().viewport();
    assert!(held.preferences.dark && held.preferences.reduced_motion);
    assert_eq!(
        held.device_pixel_ratio, ratio,
        "the display's scale is not the window's mode"
    );
    assert!(bridge.preferences.fullscreen);
    assert_eq!(
        bridge.preferences.display_mode,
        exact_runner::viewport::DisplayMode::Fullscreen
    );

    // A handler that fails after the commit leaves the mode taken.
    bridge.set_preferences(1 | (1 << 4));
    let after = send(&mut bridge, 8 | 256, 1300.);
    assert!(after["refused"].is_null(), "{after}");
    assert!(after["error"].is_string(), "{after}");
    assert_eq!(
        seen(&bridge),
        (json!(1300), json!("fullscreen"), json!(true))
    );

    // Alone, or with the size the viewport has, it moves no extent: both commit the mode.
    let alone = send_word(&mut bridge, 256, 0., windowed);
    assert!(alone["refused"].is_null(), "{alone}");
    assert_eq!(
        seen(&bridge),
        (json!(1300), json!("standalone"), json!(false))
    );
    let same = send(&mut bridge, 8 | 256, 1300.);
    assert!(
        same["refused"].is_null() && same["error"].is_null(),
        "{same}"
    );
    assert_eq!(
        seen(&bridge),
        (json!(1300), json!("fullscreen"), json!(true))
    );

    // Beside blocks or an aspect-fit guide, which a refusal would keep, it is malformed.
    let guided = {
        let mut wire = view_words(
            8 | 128 | 256,
            &[],
            &[0, 0, 100f32.to_bits(), 100f32.to_bits(), windowed],
        );
        wire[28..36].copy_from_slice(&[1400.0f32.to_le_bytes(), 800.0f32.to_le_bytes()].concat());
        let len = bridge.input_write(&wire);
        let out = bridge.view(len);
        output(&bridge, out)
    };
    for malformed in [guided, send(&mut bridge, 8 | 64 | 256, 1400.)] {
        assert_eq!(malformed["refused"], true, "{malformed}");
        assert!(
            malformed["error"]
                .as_str()
                .is_some_and(|e| e.contains("malformed")),
            "{malformed}"
        );
    }
}

/// A preference the running plan refuses is still the platform's: a plan
/// prepared later boots with it and commits.
#[test]
fn a_preference_the_running_plan_refuses_reaches_a_replacement() {
    let plan = |divisor: &str| {
        contract::compile(&format!("shape V\n  prefersReducedMotion: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  derive spare = 1 / ({divisor})\n  view\n    text `${{v.prefersReducedMotion}} ${{spare}}`\n"))
            .unwrap()
            .encode()
    };
    let live = plan("v.prefersReducedMotion ? 0 : 1");
    let replacement = plan("v.prefersReducedMotion ? 1 : 0");
    let mut bridge = Bridge::new();
    bridge.boot(&live, Dot, Hooks::none(), 600., 400.);
    let reduced = |bridge: &Bridge<Dot>| {
        let host = bridge.host.as_ref().unwrap();
        host.runner().viewport().preferences.reduced_motion
    };

    let out = bridge.set_preferences(1);
    let refused = output(&bridge, out);
    assert!(refused["error"].is_string(), "{refused}");
    assert!(!reduced(&bridge));

    bridge.input_write(&replacement);
    let len = bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    let prepared = output(&bridge, len);
    assert!(prepared["error"].is_null(), "{prepared}");
    let out = bridge.commit_plan();
    let committed = output(&bridge, out);
    assert!(
        committed["error"].is_null() && committed["pending"].is_null(),
        "{committed}"
    );
    assert!(reduced(&bridge));
}

/// A refused window-mode report preserves preferences already recorded for the
/// next boot, such as an agent `prefer display-mode browser` override that the
/// running plan refused.
#[test]
fn a_refused_window_mode_report_keeps_recorded_preferences_for_a_replacement() {
    let live = contract::compile(
        "shape V\n  displayMode: string\n  fullscreen: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  derive spare = 1 / (v.displayMode == \"browser\" || v.fullscreen ? 0 : 1)\n  view\n    text `${v.displayMode} ${v.fullscreen} ${spare}`\n",
    )
    .unwrap()
    .encode();
    let replacement = contract::compile(
        "shape V\n  displayMode: string\n  fullscreen: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  derive spare = 1 / (v.displayMode == \"browser\" ? 1 : 0)\n  view\n    text `${v.displayMode} ${v.fullscreen} ${spare}`\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&live, Dot, Hooks::none(), 600., 400.);

    // `prefer display-mode browser` is recorded on the bridge even when the running plan refuses it.
    let browser: u32 = 1 << 11;
    let out = bridge.set_preferences(browser);
    let refused_pref = output(&bridge, out);
    assert!(refused_pref["error"].is_string(), "{refused_pref}");
    assert_eq!(
        bridge
            .host
            .as_ref()
            .unwrap()
            .runner()
            .viewport()
            .preferences
            .display_mode,
        exact_runner::viewport::DisplayMode::Standalone
    );

    // Before the refused window report, the replacement requiring `browser` prepares cleanly.
    bridge.input_write(&replacement);
    let len = bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    assert!(output(&bridge, len)["error"].is_null());
    bridge.discard_plan();

    // A refused full-screen report must not overwrite the bridge's recorded `browser` preference.
    let full_browser: u32 = browser | (1 << 28);
    let mut wire = view_words(8 | 256, &[], &[full_browser]);
    wire[28..36].copy_from_slice(&[1200.0f32.to_le_bytes(), 800.0f32.to_le_bytes()].concat());
    let len = bridge.input_write(&wire);
    let out = bridge.view(len);
    let refused = output(&bridge, out);
    assert_eq!(refused["refused"], true, "{refused}");
    assert_eq!(
        bridge.preferences.display_mode,
        exact_runner::viewport::DisplayMode::Browser
    );
    assert!(!bridge.preferences.fullscreen);

    // Preparing and committing the exact same replacement immediately afterward still succeeds.
    bridge.input_write(&replacement);
    let len = bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    let prepared = output(&bridge, len);
    assert!(prepared["error"].is_null(), "{prepared}");
    let out = bridge.commit_plan();
    let committed = output(&bridge, out);
    assert!(
        committed["error"].is_null() && committed["pending"].is_null(),
        "{committed}"
    );
    let held = bridge
        .host
        .as_ref()
        .unwrap()
        .runner()
        .viewport()
        .preferences;
    assert_eq!(
        held.display_mode,
        exact_runner::viewport::DisplayMode::Browser
    );
    assert!(!held.fullscreen);
}

/// A replacement prepared at the live host's layout size inherits its committed
/// window span, so its first layout reads the window width (`100vw`,
/// `exactViewport().width`) while laying out inside the pane (`100%`).
#[test]
fn a_replacement_preserves_the_live_layout_size_and_window_span() {
    let source = |guard: &str| {
        contract::compile(&format!(
            "shape V\n  width: number\n  height: number\n  fullscreen: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  derive spare = 1 / ({guard})\n  view\n    column width=\"100%\" height=\"100%\" testId=\"pane\"\n      box width=\"100vw\" height=10 testId=\"span\"\n      text `${{v.width}}x${{v.height}} ${{v.fullscreen}} ${{spare}}`\n"
        ))
        .unwrap()
        .encode()
    };
    let live = source("v.fullscreen ? 0 : 1");
    let replacement = source("v.width == 1200 ? 1 : 0");
    let mut bridge = Bridge::new();
    bridge.boot(&live, Dot, Hooks::none(), 600., 400.);
    let mut screen = view_words(1, &[], &[]);
    screen[4..12].copy_from_slice(&[1200.0f32.to_le_bytes(), 400.0f32.to_le_bytes()].concat());
    let len = bridge.input_write(&screen);
    let out = bridge.view(len);
    assert!(output(&bridge, out)["error"].is_null());

    // Prepare a replacement valid only at window width 1200 while laying out in a 600-point pane.
    bridge.input_write(&replacement);
    let len = bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    let prepared = output(&bridge, len);
    assert!(prepared["error"].is_null(), "{prepared}");
    let out = bridge.commit_plan();
    let committed = output(&bridge, out);
    assert!(
        committed["error"].is_null() && committed["pending"].is_null(),
        "{committed}"
    );

    let host = bridge.host.as_ref().unwrap();
    let kernel = host.runner().kernel();
    let width_of = |test_id: &str| {
        kernel
            .node_by_key(kernel.find_by_test_id(test_id)[0])
            .unwrap()
            .frame
            .width
    };
    assert_eq!(host.runner().viewport().width, 1200.);
    assert_eq!(host.runner().viewport().height, 400.);
    assert_eq!(kernel.env().screen, Some((1200., 400.)));
    assert_eq!(width_of("pane"), 600.);
    assert_eq!(width_of("span"), 1200.);

    // A window-span change on a readerless live plan between prepare and commit invalidates the stale candidate.
    let readerless = contract::compile("component App\n  view\n    text \"live\"\n")
        .unwrap()
        .encode();
    let mut readerless_bridge = Bridge::new();
    readerless_bridge.boot(&readerless, Dot, Hooks::none(), 600., 400.);
    let len = readerless_bridge.input_write(&screen);
    let out = readerless_bridge.view(len);
    assert!(output(&readerless_bridge, out)["error"].is_null());
    readerless_bridge.input_write(&replacement);
    let len = readerless_bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    assert!(output(&readerless_bridge, len)["error"].is_null());
    let mut wider = view_words(1, &[], &[]);
    wider[4..12].copy_from_slice(&[1440.0f32.to_le_bytes(), 400.0f32.to_le_bytes()].concat());
    let len = readerless_bridge.input_write(&wider);
    let out = readerless_bridge.view(len);
    assert!(output(&readerless_bridge, out)["error"].is_null());
    let out = readerless_bridge.check_prepared();
    let checked = output(&readerless_bridge, out);
    assert_eq!(checked["pending"], true, "{checked}");
}

/// A replacement prepared at the live host's layout size inherits its committed
/// safe-area insets and title-bar area alongside the window span, and an inset
/// change between prepare and commit invalidates the stale candidate.
#[test]
fn a_replacement_preserves_committed_insets_with_window_span() {
    let live = contract::compile(
        "shape V\n  width: number\n  safeAreaTop: number\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    column width=\"100%\" padding-top=\"env(safe-area-inset-top)\"\n      box testId=\"row\" height=10\n      text `${v.width} ${v.safeAreaTop}`\n",
    )
    .unwrap()
    .encode();
    let replacement = contract::compile(
        "shape V\n  width: number\n  safeAreaTop: number\ncomponent App\n  resource v = exactViewport() as shape V\n  derive guard = v.width == 1200 ? 1 / v.safeAreaTop : 0\n  view\n    column width=\"100%\" padding-top=\"env(safe-area-inset-top)\"\n      box testId=\"row\" height=10\n      text `${v.width} ${v.safeAreaTop} ${guard}`\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&live, Dot, Hooks::none(), 600., 400.);
    let mut screen = view_words(1 | 2, &[], &[]);
    screen[4..12].copy_from_slice(&[1200.0f32.to_le_bytes(), 400.0f32.to_le_bytes()].concat());
    screen[12..16].copy_from_slice(&25.0f32.to_le_bytes());
    let len = bridge.input_write(&screen);
    let out = bridge.view(len);
    assert!(output(&bridge, out)["error"].is_null());
    let out = bridge.titlebar_area(&[78., 0., 1122., 28.]);
    assert!(output(&bridge, out)["error"].is_null());

    // Preparing a replacement whose expression requires `v.safeAreaTop > 0` at width 1200 succeeds.
    bridge.input_write(&replacement);
    let len = bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    let prepared = output(&bridge, len);
    assert!(prepared["error"].is_null(), "{prepared}");
    let out = bridge.commit_plan();
    let committed = output(&bridge, out);
    assert!(
        committed["error"].is_null() && committed["pending"].is_null(),
        "{committed}"
    );
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    assert_eq!(kernel.env().top, 25.);
    assert_eq!(
        kernel.env().titlebar_area,
        Some(exact_kernel::Rect::new(78., 0., 1122., 28.))
    );
    let row_y = kernel
        .node_by_key(kernel.find_by_test_id("row")[0])
        .unwrap()
        .frame
        .y;
    assert_eq!(row_y, 25.);

    // An inset change on a readerless live plan between prepare and commit invalidates the candidate.
    let readerless = contract::compile("component App\n  view\n    text \"live\"\n")
        .unwrap()
        .encode();
    let mut readerless_bridge = Bridge::new();
    readerless_bridge.boot(&readerless, Dot, Hooks::none(), 600., 400.);
    let len = readerless_bridge.input_write(&screen);
    let out = readerless_bridge.view(len);
    assert!(output(&readerless_bridge, out)["error"].is_null());
    readerless_bridge.input_write(&replacement);
    let len = readerless_bridge.prepare_plan(replacement.len(), Dot, Hooks::none(), 600., 400.);
    assert!(output(&readerless_bridge, len)["error"].is_null());
    let out = readerless_bridge.insets(40., 0., 0., 0.);
    assert!(output(&readerless_bridge, out)["error"].is_null());
    let out = readerless_bridge.check_prepared();
    let checked = output(&readerless_bridge, out);
    assert_eq!(checked["pending"], true, "{checked}");
}

/// A live session with no viewport reader leaves `Carried` untouched when its
/// window enters full screen: a windowed-prepared replacement must still be
/// discarded and re-prepared so it never reverses the confirmed full-screen
/// report.
#[test]
fn a_confirmed_fullscreen_change_invalidates_a_windowed_prepared_plan() {
    let live_plan = contract::compile("component App\n  view\n    text \"live\"\n")
        .unwrap()
        .encode();
    let reader_plan = contract::compile(
        "shape V\n  displayMode: string\n  fullscreen: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    text `${v.displayMode} ${v.fullscreen}` testId=\"seen\"\n",
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&live_plan, Dot, Hooks::none(), 600., 400.);

    // Prepare the reader replacement while windowed.
    bridge.input_write(&reader_plan);
    let len = bridge.prepare_plan(reader_plan.len(), Dot, Hooks::none(), 600., 400.);
    assert!(output(&bridge, len)["error"].is_null());
    assert!(bridge.prepared.is_some());

    // Enter full screen on the live plan (no viewport reader -> Carried unchanged).
    let full: u32 = (2 << 11) | (1 << 28);
    let wire = view_words(256, &[], &[full]);
    let len = bridge.input_write(&wire);
    let out = bridge.view(len);
    let entered = output(&bridge, out);
    assert!(entered["refused"].is_null(), "{entered}");
    let device_state = |bridge: &Bridge<Dot>| -> Json {
        let state = exact_runner::agent::state(bridge.host.as_ref().unwrap().runner());
        serde_json::from_str(&state).unwrap()
    };
    let live_device = &device_state(&bridge)["device"];
    assert_eq!(live_device["displayMode"], json!("fullscreen"));
    assert_eq!(live_device["fullscreen"], json!(true));

    // Checking or committing the stale windowed candidate must refuse as pending.
    let out = bridge.check_prepared();
    let checked = output(&bridge, out);
    assert_eq!(checked["pending"], true, "{checked}");
    assert!(bridge.prepared.is_none());
    assert_eq!(device_state(&bridge)["device"]["fullscreen"], json!(true));

    // Re-preparing picks up the confirmed full-screen mode and commits it on the first batch.
    bridge.input_write(&reader_plan);
    bridge.prepare_plan(reader_plan.len(), Dot, Hooks::none(), 600., 400.);
    let out = bridge.commit_plan();
    let committed = output(&bridge, out);
    assert!(
        committed["pending"].is_null() && committed["error"].is_null(),
        "{committed}"
    );
    let rendered = committed["ops"].as_array().unwrap().iter().find_map(|op| {
        let props = op.get("set").or_else(|| op.get("props"))?;
        (props["testId"] == "seen")
            .then(|| props["text"].as_str())
            .flatten()
    });
    assert_eq!(rendered, Some("fullscreen true"), "{committed}");
    let state = device_state(&bridge);
    assert_eq!(state["device"]["displayMode"], json!("fullscreen"));
    assert_eq!(state["device"]["fullscreen"], json!(true));
    assert_eq!(state["resources"]["v"]["displayMode"], json!("fullscreen"));
    assert_eq!(state["resources"]["v"]["fullscreen"], json!(true));
}

#[test]
fn a_view_refuses_truncated_or_non_owner_records_before_changing_geometry() {
    // A block without its tactic word, or with one that is no permutation
    for tail in [
        vec![1, 4],
        vec![1, 4, 0, 0, 0, 0],
        vec![1, 4, 0, 0, 0, 0, 0],
        vec![1, 6, 0, 0, 0, 0],
        vec![1, 2, 0, 0, 0, 0],
    ] {
        preserves_state(
            |bridge, _| {
                let mut bytes = view_words(8 | 64, &[], &tail);
                bytes[28..36]
                    .copy_from_slice(&[300.0f32.to_le_bytes(), 500.0f32.to_le_bytes()].concat());
                let len = bridge.input_write(&bytes);
                let len = bridge.view(len);
                assert_eq!(
                    bridge
                        .host
                        .as_ref()
                        .unwrap()
                        .runner()
                        .kernel()
                        .env()
                        .viewport_width,
                    390.
                );
                len
            },
            "view:",
        );
    }
}

/// The segments' rects (mask 16) without their count, or with a count the
/// buffer does not hold or holds more than, are refused, never read past
/// the buffer.
#[test]
fn a_view_whose_segments_are_short_keeps_state() {
    for (regions, tail) in [
        (vec![], vec![]),
        (vec![0.0; 20], vec![]),
        (vec![], vec![2]),
        (vec![], vec![1, 0, 0, 0, 0, 0, 0, 0, 0]),
        (vec![], vec![u32::MAX]),
    ] {
        preserves_state(
            |bridge, _| {
                let len = bridge.input_write(&view_words(16, &regions, &tail));
                bridge.view(len)
            },
            "view: malformed",
        );
    }
}

/// A keyboard's rects (mask 16) after the regions, with and without them,
/// reach the kernel's grid with the viewport.
#[test]
fn a_view_carries_a_keyboards_segment_rects() {
    let plan = contract::compile("component App\n  view\n    column\n")
        .unwrap()
        .encode();
    for regions in [vec![], vec![0.0f32; 20]] {
        let mut bridge = Bridge::new();
        bridge.boot(&plan, Dot, Hooks::none(), 402., 874.);
        let rects = |h: f32| [0., 0., 402., 400., 0., 440., 402., h].map(f32::to_bits);
        bridge.input_write(
            &rects(434.)
                .iter()
                .flat_map(|w| w.to_le_bytes())
                .collect::<Vec<_>>(),
        );
        bridge.segments(1, 1, 2, 2);
        let mut tail = vec![2];
        tail.extend(rects(15.));
        let mask = 16 | 8 | if regions.is_empty() { 0 } else { 4 };
        let mut words = view_words(mask, &regions, &tail);
        words[28..36].copy_from_slice(&[402.0f32.to_le_bytes(), 455.0f32.to_le_bytes()].concat());
        let len = bridge.input_write(&words);
        bridge.view(len);
        let env = bridge.host.as_ref().unwrap().runner().kernel().env();
        assert_eq!((env.cols, env.rows), (1, 2));
        assert_eq!(
            env.segments[1],
            exact_kernel::Rect::new(0., 440., 402., 15.)
        );
        assert_eq!(env.viewport_height, 455.);
        // The keyboard's overlap (mask 32) is the last word, after the rects.
        let mut tail = vec![2];
        tail.extend(rects(15.));
        tail.push(419.0f32.to_bits());
        let len = bridge.input_write(&view_words((mask & !8) | 32, &regions, &tail));
        let out = bridge.view(len);
        let batch = std::str::from_utf8(bridge.output_bytes(out as usize)).unwrap();
        assert!(!batch.contains("\"error\":\""), "{batch}");
        assert_eq!(
            bridge
                .host
                .as_ref()
                .unwrap()
                .runner()
                .viewport()
                .keyboard_height,
            419.
        );
        // Without that word, mask 32 is malformed and changes nothing.
        let len = bridge.input_write(&view_words(32, &regions, &[]));
        let out = bridge.view(len);
        let batch = std::str::from_utf8(bridge.output_bytes(out as usize)).unwrap();
        assert!(batch.contains("view: malformed"), "{batch}");
        assert_eq!(
            bridge
                .host
                .as_ref()
                .unwrap()
                .runner()
                .viewport()
                .keyboard_height,
            419.
        );
    }
}

#[test]
fn failed_plan_preparation_keeps_state() {
    preserves_state(
        |bridge, _| bridge.prepare_plan(0, Dot, Hooks::none(), 390., 844.),
        "boot:",
    );
}

#[test]
fn refused_preparation_keeps_state() {
    preserves_state(
        |bridge, _| bridge.refuse_preparation("invalid \"context\""),
        "invalid \"context\"",
    );
}

#[test]
fn missing_prepared_plan_keeps_state() {
    preserves_state(|bridge, _| bridge.commit_plan(), "no prepared plan");
}

#[test]
fn activities_link_only_when_the_presenter_declares_a_packaged_arm() {
    let plan = contract::compile(
        r#"shape Facts
  linked: bool
shape ID
  id: string
shape State
  title: string
component App
  resource facts = exactActivities() as shape Facts
  mutation sent as shape ID
  action start
    send sent = startActivity("train", State(title="Train"))
  view
    text facts.linked.toString()
"#,
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::<()>::new();
    bridge.boot(&plan, (), Hooks::none(), 390.0, 844.0);
    let host = bridge.host.as_mut().unwrap();
    assert!(format!("{:?}", host.runner_mut().act("start", vec![])).contains("not linked"));
    assert!(!host.runner_mut().take_activities_demand());
    bridge.link_activities();
    for _ in 0..2 {
        bridge.boot(&plan, (), Hooks::none(), 390.0, 844.0);
        let host = bridge.host.as_mut().unwrap();
        assert_eq!(
            host.runner_mut().resource("facts"),
            Some(&Value::record(vec![Value::Bool(true)]))
        );
        host.runner_mut().act("start", vec![]).unwrap();
        assert_eq!(host.runner_mut().take_requests().len(), 1);
        let failure = host.activities(r#"{"error":"dlopen: missing activity arm"}"#);
        assert!(
            failure.contains("dlopen: missing activity arm"),
            "{failure}"
        );
        assert!(host
            .runner()
            .journal()
            .any(|line| line.contains("dlopen: missing activity arm")));
    }
}

#[test]
fn a_same_clock_signed_zero_change_refuses_the_stale_candidate() {
    let plan = contract::compile(
        "component App\n  state value = 0\n  action negate\n    value = -value\n  view\n    button press=negate testId=\"negate\"\n      text `${value}`\n",
    ).unwrap().encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let before = bridge.host.as_ref().unwrap().carry();
    let kernel = bridge.host.as_ref().unwrap().runner().kernel();
    let button = kernel
        .node_by_key(kernel.find_by_test_id("negate")[0])
        .unwrap()
        .id;
    bridge.dispatch(button, 0, 0, before.now_ms);
    let latest = bridge.host.as_ref().unwrap().carry();
    assert_eq!(latest.now_ms, before.now_ms);
    let value = |bridge: &Bridge<Dot>| {
        bridge
            .host
            .as_ref()
            .unwrap()
            .runner()
            .slot("value")
            .unwrap()
            .as_number()
            .unwrap()
            .to_bits()
    };
    assert_eq!(value(&bridge), (-0.0f64).to_bits());
    let len = bridge.commit_plan();
    assert_eq!(output(&bridge, len)["pending"], true);
    assert_eq!(value(&bridge), (-0.0f64).to_bits());
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let len = bridge.commit_plan();
    assert_ne!(output(&bridge, len)["pending"], true);
    assert_eq!(value(&bridge), (-0.0f64).to_bits());
}

#[test]
fn mode_batches_carry_presenter_work_after_inspection() {
    let plan = contract::compile(
        r#"shape ID
  id: string
shape State
  title: string
component App
  mutation sent as shape ID
  action start
    send sent = startActivity("train", State(title="Train"))
  view
    text "Train"
"#,
    )
    .unwrap()
    .encode();
    let mut bridge = Bridge::new();
    bridge.link_activities();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    bridge
        .host
        .as_mut()
        .unwrap()
        .runner_mut()
        .act("start", vec![])
        .unwrap();

    let len = bridge.input_write(b"?");
    let len = bridge.set_mode(len);
    assert_eq!(output(&bridge, len), json!({"modes": {}}));
    let len = bridge.input_write(b"https://example.com/train");
    let len = bridge.location_of(len);
    assert_eq!(bridge.output_bytes(len as usize), b"/train");

    let len = bridge.input_write(b"");
    let len = bridge.set_mode(len);
    let reply = output(&bridge, len);
    assert_eq!(reply["modes"], json!({}));
    assert_eq!(reply["error"], Json::Null);
    let ops = reply["ops"].as_array().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0]["op"], "activity");
    assert_eq!(ops[0]["request"]["command"], "startActivity");
    assert!(bridge.request_active(ops[0]["ticket"].as_u64().unwrap()));
}

#[test]
fn live_batches_flush_presenter_and_executor_work() {
    struct Work(std::sync::mpsc::Sender<()>);
    impl DataSource for Work {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(
                exact_runner::Request::continuation::<TestWork>(1),
            ))
        }
        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            let ran = self.0.clone();
            Some(Box::new(move || {
                ran.send(()).unwrap();
                Outcome::Storage(vec![])
            }))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::record(vec![Value::str("saved")])))
        }
    }
    let plan = contract::compile(
        r#"shape ID
  id: string
shape State
  title: string
component App
  mutation sent as shape ID
  mutation saved as shape ID
  action start
    send sent = startActivity("train", State(title="Train"))
    send saved = write()
  view
    text "Train"
"#,
    )
    .unwrap();
    let tokens = exact_runner::design::tokens(&plan);
    let design = exact_runner::design::digest(&tokens);
    let snapshot = exact_runner::design::snapshot(&exact_runner::design::shape(&plan), &tokens);
    let mut batch = snapshot.clone();
    batch.base = Some(design.clone());
    let mut stale = batch.clone();
    stale.base = Some("stale".into());
    let (ran, received) = std::sync::mpsc::channel();
    let mut bridge = Bridge::new();
    bridge.link_activities();
    bridge.boot(&plan.encode(), Work(ran), Hooks::none(), 390., 844.);
    for (frame, status) in [(batch, "applied"), (snapshot, "applied"), (stale, "stale")] {
        bridge
            .host
            .as_mut()
            .unwrap()
            .runner_mut()
            .act("start", vec![])
            .unwrap();
        let len = bridge.input_write(b"{}");
        let len = bridge.design_rows(len);
        let invalid: Json = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
        assert_eq!(invalid["error"], "live: not a forma batch or snapshot");
        assert!(received.try_recv().is_err());

        let len = bridge.input_write(frame.json().as_bytes());
        let len = bridge.design_rows(len);
        let reply: Json = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
        assert_eq!(reply["live"], status);
        assert_eq!(reply["unsupported"], false);
        assert_eq!(reply["design"], design);
        let ops = reply["ops"].as_array().unwrap();
        let activity = ops.iter().find(|op| op["op"] == "activity");
        let work = received.recv_timeout(std::time::Duration::from_secs(5));
        assert!(
            activity.is_some() && work.is_ok(),
            "{reply}; executor: {work:?}"
        );
        let activity = activity.unwrap();
        assert_eq!(activity["request"]["command"], "startActivity");
        assert!(bridge.request_active(activity["ticket"].as_u64().unwrap()));

        let len = bridge.pump(0.);
        let reply: Json = serde_json::from_slice(bridge.output_bytes(len as usize)).unwrap();
        assert!(reply["ops"]
            .as_array()
            .unwrap()
            .iter()
            .all(|op| op["op"] != "activity"));
    }
}

#[test]
fn a_clock_only_change_refuses_a_candidate_that_would_rewind_time() {
    let plan = contract::compile("component App\n  state value = 0\n  view\n    text `${value}`\n")
        .unwrap()
        .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let before = bridge.host.as_ref().unwrap().carry();
    bridge.advance(before.now_ms + 1000., 0);
    let latest = bridge.host.as_ref().unwrap().carry();
    assert_eq!(before.slots, latest.slots, "only time changed");
    assert_eq!(before.store, latest.store);
    assert_eq!(before.resources, latest.resources);
    assert_eq!(latest.now_ms, before.now_ms + 1000.);
    assert_eq!(
        bridge.prepared.as_ref().unwrap().host.carry().now_ms,
        before.now_ms,
        "accepting this host would replace the live clock with its earlier value"
    );
    let len = bridge.check_prepared();
    assert_eq!(output(&bridge, len)["pending"], true);
    assert!(bridge.prepared.is_none());
    assert_eq!(bridge.host.as_ref().unwrap().carry().now_ms, latest.now_ms);
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let len = bridge.commit_plan();
    assert_ne!(output(&bridge, len)["pending"], true);
    assert_eq!(bridge.host.as_ref().unwrap().carry().now_ms, latest.now_ms);
}

#[test]
fn a_pick_after_preparation_refuses_a_candidate_that_would_reuse_its_path() {
    let plan = contract::compile("component App\n  view\n    text \"Pick\"\n")
        .unwrap()
        .encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 390., 844.);
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let path = bridge
        .host
        .as_mut()
        .unwrap()
        .runner_mut()
        .picked_path("photo.jpg");
    let len = bridge.check_prepared();
    assert_eq!(output(&bridge, len)["pending"], true);
    assert!(bridge.prepared.is_none());
    bridge.input_write(&plan);
    bridge.prepare_plan(plan.len(), Dot, Hooks::none(), 390., 844.);
    let len = bridge.commit_plan();
    assert_ne!(output(&bridge, len)["pending"], true);
    assert_ne!(
        bridge
            .host
            .as_mut()
            .unwrap()
            .runner_mut()
            .picked_path("photo.jpg"),
        path
    );
}

#[test]
fn module_validation_keeps_the_live_sequence_and_root_drop_report() {
    let plan = |second: bool| {
        contract::compile(&format!(
        "component App\n  state kept = 1\n  state retyped = {}\n{}  view\n    text `${{kept}}`\n",
        if second { "\"new\"" } else { "1" },
        if second { "" } else { "  state removed = 1\n" },
    ))
        .unwrap()
        .encode()
    };
    let mut bridge = Bridge::new();
    bridge.boot(
        &plan(false),
        StorageModule::default(),
        Hooks::none(),
        400.,
        400.,
    );
    bridge.data_ready();
    let epoch = bridge.host.as_ref().unwrap().runner().kernel().epoch();
    let bytes = plan(true);
    bridge.input_write(&bytes);
    bridge.prepare_module(
        [bytes.len(), 0, 0],
        StorageModule::default(),
        Hooks::none(),
        400.,
        400.,
    );
    assert_eq!(bridge.host.as_ref().unwrap().runner().generation(), 1);
    assert!(bridge.prepared.is_some());
    bridge.commit_plan();
    let runner = bridge.host.as_ref().unwrap().runner();
    let state: Json = serde_json::from_str(&exact_runner::agent::state(runner)).unwrap();
    assert_eq!(
        state["replacement"]["dropped"],
        json!([
            {"what": "state", "name": "retyped", "why": "type changed"},
            {"what": "state", "name": "removed", "why": "no place"},
        ])
    );
    assert_eq!(runner.generation(), 2);
    assert!(runner.kernel().epoch() > epoch);
}

#[test]
fn a_send_waiting_for_activation_holds_module_replacement() {
    #[derive(Default)]
    struct Saving {
        image_pending: bool,
        activation_fails: bool,
        ready: bool,
        saves: usize,
    }

    impl DataSource for Saving {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            assert_eq!(name, "save");
            self.saves += 1;
            Ok(Value::Bool(true))
        }

        fn ready(&self) -> bool {
            self.ready
        }

        fn preload(&self) -> Result<bool, DataError> {
            Ok(!self.image_pending)
        }

        fn activate(&mut self) -> Result<(), DataError> {
            if self.activation_fails {
                return Err(DataError::Unavailable("save module could not load".into()));
            }
            self.ready = true;
            Ok(())
        }

        fn replacement(&self, _: &[u8], _: &str, _: Vec<u8>) -> Result<Self, DataError> {
            Ok(Self::default())
        }
    }

    let plan = contract::compile(
        "component App\n  mutation saved as shape bool\n  action saveNow\n    send saved = save()\n  view\n    button \"Save\" press=saveNow testId=\"save\"\n",
    )
    .unwrap()
    .encode();
    let press_save = |bridge: &mut Bridge<Saving>| {
        let k = bridge.host.as_ref().unwrap().runner().kernel();
        let view = k.node_by_key(k.find_by_test_id("save")[0]).unwrap().id;
        bridge.dispatch(view, 0, 0, 0.);
    };
    let prepare = |bridge: &mut Bridge<Saving>, let_go| {
        bridge.input_write(&plan);
        if let_go {
            bridge.prepare_module_with_delivery(
                [plan.len(), 0, 0],
                Saving::default(),
                Hooks::none(),
                390.,
                844.,
                None,
                true,
            )
        } else {
            bridge.prepare_module(
                [plan.len(), 0, 0],
                Saving::default(),
                Hooks::none(),
                390.,
                844.,
            )
        }
    };

    let mut bridge = Bridge::new();
    bridge.boot(
        &plan,
        Saving {
            image_pending: true,
            ..Saving::default()
        },
        Hooks::none(),
        390.,
        844.,
    );
    prepare(&mut bridge, false);
    assert!(bridge.prepared.is_some());
    press_save(&mut bridge);
    let runner = bridge.host.as_ref().unwrap().runner();
    assert!(!runner.has_pending());
    assert_eq!(runner.data_ref().saves, 0);
    assert!(runner
        .journal()
        .any(|line| line.contains("send saved: waits until the data source is ready")));
    let len = bridge.commit_plan();
    assert_eq!(output(&bridge, len)["requests"], true);
    let len = bridge.data_ready();
    assert_eq!(output(&bridge, len)["pending"], true);
    let len = prepare(&mut bridge, false);
    assert_eq!(output(&bridge, len)["requests"], true);
    assert!(bridge.prepared.is_none());
    prepare(&mut bridge, true);
    assert!(bridge.prepared.is_some());

    bridge
        .host
        .as_mut()
        .unwrap()
        .runner_mut()
        .data()
        .image_pending = false;
    bridge.data_ready();
    let runner = bridge.host.as_ref().unwrap().runner();
    assert_eq!(runner.data_ref().saves, 1);
    assert_eq!(runner.slot("saved"), Some(&Value::some(Value::Bool(true))));
    prepare(&mut bridge, false);
    assert!(bridge.prepared.is_some());

    let mut bridge = Bridge::new();
    bridge.boot(
        &plan,
        Saving {
            activation_fails: true,
            ..Saving::default()
        },
        Hooks::none(),
        390.,
        844.,
    );
    press_save(&mut bridge);
    let len = bridge.data_ready();
    let failed = output(&bridge, len);
    assert!(
        failed["error"]
            .as_str()
            .is_some_and(|error| error.contains("activate data:")),
        "{failed}"
    );
    assert!(bridge.host.as_ref().unwrap().runner().holds_replacement());
    let len = prepare(&mut bridge, false);
    assert!(bridge.prepared.is_some(), "{}", output(&bridge, len));
    bridge.commit_plan();
    let runner = bridge.host.as_ref().unwrap().runner();
    assert_eq!(runner.generation(), 2);
    assert!(runner
        .journal()
        .any(|line| line.ends_with(" forgot 1 waiting send (saved)")));
}

#[test]
fn refused_insets_report_marks_batch_refused_and_restores_env() {
    let source = "shape V\n  safeAreaTop: number\n  fullscreen: bool\ncomponent App\n  resource v = exactViewport() as shape V\n  derive spare = 1 / (25 - v.safeAreaTop)\n  view\n    column width=\"100%\" height=\"100%\"\n      text `${v.safeAreaTop} ${spare}`\n";
    let plan = contract::compile(source).unwrap().encode();
    let mut bridge = Bridge::new();
    bridge.boot(&plan, Dot, Hooks::none(), 600., 400.);
    let len = bridge.insets(25., 0., 0., 0.);
    let batch = output(&bridge, len);
    assert_eq!(batch["refused"], true, "{batch}");
    let env = bridge.host.as_ref().unwrap().runner().kernel().env();
    assert_eq!((env.top, env.right, env.bottom, env.left), (0., 0., 0., 0.));
}
