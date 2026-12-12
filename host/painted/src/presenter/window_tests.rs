//! The window a shell shows the page in (LLP 1115.001 D3.3, D3.6): what the
//! presenter makes of the raw insets, and the colour behind the page.
use super::*;

fn boot(source: &str) -> Presenter<()> {
    let (p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

#[test]
fn recycling_a_frame_preserves_other_readers_and_reuses_released_storage() {
    let mut p = boot(
        r##"component App
  state changed = false
  action change
    changed = true
  view
    box width="100%" height="100%" background-color=(changed ? "#204060" : "#a02040") press=change testId="change"
"##,
    );
    let first = p.frame();
    let address = first.data().as_ptr();
    let old_pixels = first.data().to_vec();
    p.recycle_frame(first.clone());
    let key = p.host.kernel().find_by_test_id("change")[0];
    p.tap(p.host.kernel().node_by_key(key).unwrap().id).unwrap();
    let second = p.frame();
    assert_ne!(second.data().as_ptr(), address);
    assert!(first.data() == old_pixels);
    assert!(second
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| *pixel == [32, 64, 96, 255]));
    p.recycle_frame(first);
    let reused = p.frame();
    assert_eq!(reused.data().as_ptr(), address);
    assert!(reused.data() == second.data());
}

/// A phone's window: a status bar under a cutout, a gesture bar below.
fn phone() -> Window {
    Window {
        size: (400., 800.),
        bars: [24., 0., 16., 0.],
        cutout: [30., 0., 0., 0.],
        keyboard: [0.; 4],
        gestures: [30., 12., 16., 12.],
    }
}

fn frame_of(p: &Presenter<()>, name: &str) -> (f32, f32, f32, f32) {
    let kernel = p.host().kernel();
    let f = kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .frame;
    (f.x, f.y, f.width, f.height)
}

fn env(p: &mut Presenter<()>) -> serde_json::Value {
    let layout: serde_json::Value = serde_json::from_str(&p.layout_json(None, false)).unwrap();
    layout["env"].clone()
}

/// A page that fills its viewport and pads by the safe area.
fn page(root: &str) -> String {
    format!(
        "component App\n  view\n    main testId=\"root\" width=\"100%\" height=\"100%\" {root} padding-top=\"env(safe-area-inset-top)\" padding-bottom=\"env(safe-area-inset-bottom)\" box-sizing=\"border-box\"\n      box testId=\"fill\" width=\"100%\" height=\"100%\"\n"
    )
}

#[test]
fn a_page_that_does_not_ask_for_the_edges_is_laid_out_inside_them() {
    let mut p = boot(&page(""));
    assert!(p.set_window(phone()).is_none());
    // The bars and the cutout, whichever reaches further: 30 above, 16 below.
    assert_eq!(p.chrome().frame, [0., 30., 400., 754.]);
    assert_eq!(frame_of(&p, "root"), (0., 0., 400., 754.));
    // () is applied twice: the page's own `env()` padding is zero here.
    assert_eq!(frame_of(&p, "fill"), (0., 0., 400., 754.));
    let env = env(&mut p);
    assert_eq!(env["safe-area-inset-top"], 0);
    assert_eq!(env["safe-area-inset-bottom"], 0);
    assert_eq!(env["keyboard-inset-height"], 0);
}

#[test]
fn a_page_that_covers_the_window_is_told_the_insets() {
    let mut p = boot(&page("viewport-fit=\"cover\""));
    assert!(p.set_window(phone()).is_none());
    assert_eq!(p.chrome().frame, [0., 0., 400., 800.]);
    assert_eq!(frame_of(&p, "root"), (0., 0., 400., 800.));
    assert_eq!(frame_of(&p, "fill"), (0., 30., 400., 754.));
    let env = env(&mut p);
    assert_eq!(env["safe-area-inset-top"], 30);
    assert_eq!(env["safe-area-inset-bottom"], 16);
    // A rotation: the bars move, and the page is laid out again.
    let turned = Window {
        size: (800., 400.),
        bars: [24., 0., 0., 0.],
        cutout: [0., 0., 0., 30.],
        ..phone()
    };
    assert!(p.set_window(turned).is_none());
    assert_eq!(frame_of(&p, "fill"), (0., 24., 800., 376.));
}

#[test]
fn a_box_at_an_edge_paints_its_background_into_the_band_beyond_it() {
    use crate::paint::Shape;
    use tiny_skia::Transform;
    let mut p = boot(
        "component App\n  view\n    main testId=\"root\" width=\"100%\" height=\"100%\" display=\"flex\" flex-direction=\"column\"\n      box testId=\"bar\" height=56\n      scroll testId=\"port\" flex=1 min-height=0\n        box testId=\"row\" height=56\n      box testId=\"tabs\" height=56 border-radius=12\n",
    );
    assert!(p.set_window(phone()).is_none());
    p.frame();
    // The page is 400 × 754 from y 30: 30 above it, 16 below.
    assert_eq!(p.brush.bands, [30., 0., 16., 0.]);
    let id = |p: &Presenter<()>, name| {
        let kernel = p.host().kernel();
        kernel
            .node_by_key(kernel.find_by_test_id(name)[0])
            .unwrap()
            .id
    };
    let bleed = |p: &mut Presenter<()>, name, rect, radius, ts| {
        let id = id(p, name);
        let kernel = p.host.kernel();
        p.brush
            .bleed(kernel, id, &Shape::new(rect, [radius; 4]), ts)
    };
    let one = Transform::identity();
    let top = (0., 0., 400., 56.);
    *p.brush.damage_unsupported() = false;
    assert_eq!(bleed(&mut p, "bar", (0., 1., 400., 56.), 0., one), [0.; 4]);
    assert_eq!(bleed(&mut p, "row", top, 0., one), [0.; 4]);
    assert!(!*p.brush.damage_unsupported());
    assert_eq!(
        bleed(&mut p, "root", (0., 0., 400., 754.), 0., one),
        [30., 0., 16., 0.]
    );
    assert!(*p.brush.damage_unsupported());
    assert_eq!(bleed(&mut p, "bar", top, 0., one), [30., 0., 0., 0.]);
    // Placed there by a translation it reaches too; not below the edge, not
    // rounded there and not turned.
    assert_eq!(
        bleed(
            &mut p,
            "bar",
            (0., -20., 400., 56.),
            0.,
            Transform::from_translate(0., 20.)
        ),
        [30., 0., 0., 0.]
    );
    assert_eq!(bleed(&mut p, "bar", (0., 1., 400., 56.), 0., one), [0.; 4]);
    // Moved 10 past the bottom edge, it reaches the rest of the band.
    assert_eq!(
        bleed(&mut p, "tabs", (0., 708., 400., 56.), 0., one),
        [0., 0., 6., 0.]
    );
    assert_eq!(
        bleed(&mut p, "tabs", (0., 698., 400., 56.), 12., one),
        [0.; 4]
    );
    assert_eq!(
        bleed(&mut p, "bar", top, 0., Transform::from_scale(1.1, 1.)),
        [0.; 4]
    );
    // A scroller's row, recorded apart at its own origin, is under a scroller.
    assert_eq!(bleed(&mut p, "row", top, 0., one), [0.; 4]);
    // A keyboard's edge has no band, and a page that covers the window has none.
    let typing = Window {
        keyboard: [0., 0., 300., 0.],
        ..phone()
    };
    assert!(p.set_window(typing).is_none());
    assert_eq!(p.brush.bands, [30., 0., 0., 0.]);
    let mut p = boot(&page("viewport-fit=\"cover\""));
    assert!(p.set_window(phone()).is_none());
    assert_eq!(p.brush.bands, [0.; 4]);
}

#[test]
fn the_keyboard_ends_the_viewport_at_its_top() {
    for (root, without, with) in [
        // Inside the bars: 754 tall from 30; the keyboard covers 284 of it.
        ("", [0., 30., 400., 754.], [0., 30., 400., 470.]),
        // Covering the window: the keyboard covers 300 of 800.
        (
            "viewport-fit=\"cover\"",
            [0., 0., 400., 800.],
            [0., 0., 400., 500.],
        ),
    ] {
        let mut p = boot(&page(root));
        assert!(p.set_window(phone()).is_none());
        assert_eq!(p.chrome().frame, without, "{root}");
        let typing = Window {
            keyboard: [0., 0., 300., 0.],
            ..phone()
        };
        assert!(p.set_window(typing).is_none());
        assert_eq!(p.chrome().frame, with, "{root}");
        let overlap = without[1] + without[3] - 500.;
        let env = env(&mut p);
        assert_eq!(env["keyboard-inset-height"], overlap, "{root}");
        // The keyboard's edge has no inset of its own.
        assert_eq!(env["safe-area-inset-bottom"], 0, "{root}");
        assert_eq!(frame_of(&p, "root").3, with[3], "{root}");
        // It goes: the page has its window back.
        assert!(p.set_window(phone()).is_none());
        assert_eq!(p.chrome().frame, without, "{root}");
        assert_eq!(self::env(&mut p)["keyboard-inset-height"], 0, "{root}");
    }
}

#[test]
fn a_page_the_keyboard_overlays_is_not_laid_out_again() {
    let mut p = boot(&page(
        "viewport-fit=\"cover\" interactive-widget=\"overlays-content\"",
    ));
    let typing = Window {
        keyboard: [0., 0., 300., 0.],
        ..phone()
    };
    assert!(p.set_window(typing).is_none());
    assert_eq!(p.chrome().frame, [0., 0., 400., 800.]);
    let env = env(&mut p);
    assert_eq!(env["keyboard-inset-height"], 300);
    assert_eq!(env["safe-area-inset-bottom"], 16);
}

#[test]
fn the_field_being_edited_stays_above_the_keyboard() {
    let rows: String = (0..20)
        .map(|i| format!("        box height=60 width=200 testId=\"r{i}\"\n"))
        .collect();
    let mut p = boot(&format!(
        "component App\n  view\n    main testId=\"root\" width=\"100%\" height=\"100%\" viewport-fit=\"cover\" display=\"flex\" flex-direction=\"column\"\n      scroll testId=\"port\" flex=1 width=\"100%\"\n        column\n{rows}        input testId=\"note\" width=200 height=40\n"
    ));
    assert!(p.set_window(phone()).is_none());
    let id = |p: &Presenter<()>, name: &str| {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let note = id(&p, "note");
    // Scrolled so the field shows at the bottom of the window, and focused.
    p.wheel_at(100., 400., 0., 10_000.);
    assert!(p.set_focus(Some(note), 0.).is_none());
    let before = p.box_of(note).unwrap().rect;
    assert!(
        before.1 + before.3 <= 800.0 && before.1 > 500.0,
        "{before:?}"
    );
    let typing = Window {
        keyboard: [0., 0., 300., 0.],
        ..phone()
    };
    assert!(p.set_window(typing).is_none());
    assert_eq!(p.viewport, (400., 500.));
    let after = p.box_of(note).unwrap().rect;
    assert!(
        after.1 >= 0.0 && after.1 + after.3 <= 500.0,
        "the field is in what the keyboard leaves: {after:?}"
    );
}

#[test]
fn a_frame_whose_page_has_the_keyboard_stays_above_it() {
    let rows: String = (0..20)
        .map(|i| format!("        box height=60 width=200 testId=\"r{i}\"\n"))
        .collect();
    for (session_matches, kept) in [(false, false), (true, true)] {
        let mut p = boot(&format!(
            "component App\n  view\n    main testId=\"root\" width=\"100%\" height=\"100%\" viewport-fit=\"cover\" display=\"flex\" flex-direction=\"column\"\n      scroll testId=\"port\" flex=1 width=\"100%\"\n        column\n{rows}        iframe testId=\"frame\" src=\"https://example.com/\" width=200 height=120\n"
        ));
        assert!(p.set_window(phone()).is_none());
        let (id, key) = {
            let k = p.host().kernel();
            let node = k.node_by_key(k.find_by_test_id("frame")[0]).unwrap();
            (node.id, node.key)
        };
        p.wheel_at(100., 400., 0., 10_000.);
        let before = p.box_of(id).unwrap().rect;
        assert!(before.1 + before.3 > 500.0, "{before:?}");
        // A field in the frame's page took the platform's focus; exact2's own focus is nowhere.
        let session = p.brush.native_session ^ u64::from(!session_matches);
        p.reader_frame_focused(id, key, session, true);
        let typing = Window {
            keyboard: [0., 0., 300., 0.],
            ..phone()
        };
        assert!(p.set_window(typing).is_none());
        let after = p.box_of(id).unwrap().rect;
        assert_eq!(
            after.1 >= 0.0 && after.1 + after.3 <= 500.0,
            kept,
            "session_matches={session_matches}: {after:?}"
        );
    }
}

/// On a phone a picture is shown (frames are submitted and acknowledged),
/// and the boxes a reveal goes by are the last picture's, painted before
/// the keyboard rose: the field is kept in view once the page has been
/// painted in the viewport the keyboard left (seen on a Pixel, where the
/// field had stayed under the keyboard).
#[test]
fn under_a_shown_picture_the_field_rises_with_the_paint_after_the_keyboard() {
    let rows: String = (0..20)
        .map(|i| format!("        box height=60 width=200 testId=\"r{i}\"\n"))
        .collect();
    let mut p = boot(&format!(
        "component App\n  view\n    main testId=\"root\" width=\"100%\" height=\"100%\" viewport-fit=\"cover\" display=\"flex\" flex-direction=\"column\"\n      scroll testId=\"port\" flex=1 width=\"100%\"\n        column\n{rows}        input testId=\"note\" width=200 height=40\n"
    ));
    assert!(p.set_window(phone()).is_none());
    let shown = |p: &mut Presenter<()>| {
        let frame = p.display_frame().expect("a frame");
        assert!(p.display_complete(&frame));
    };
    let note = {
        let k = p.host().kernel();
        k.node_by_key(k.find_by_test_id("note")[0]).unwrap().id
    };
    shown(&mut p);
    p.wheel_at(100., 400., 0., 10_000.);
    assert!(p.set_focus(Some(note), 0.).is_none());
    shown(&mut p);
    let typing = Window {
        keyboard: [0., 0., 300., 0.],
        ..phone()
    };
    assert!(p.set_window(typing).is_none());
    assert_eq!(p.viewport, (400., 500.));
    // The picture in the new viewport, whose boxes show the field under
    // the keyboard; then the one the reveal asked for.
    shown(&mut p);
    assert!(p.dirty(), "the reveal scrolled the list");
    shown(&mut p);
    let after = p.box_of(note).unwrap().rect;
    assert!(
        after.1 >= 0.0 && after.1 + after.3 <= 500.0,
        "the field is in what the keyboard leaves: {after:?}"
    );
}

#[test]
fn the_colour_behind_the_page_is_the_roots_or_the_platforms_surface() {
    // The author's opaque root background reaches the edges, in any scheme.
    let mut p = boot(&page("background-color=\"#102030\""));
    assert_eq!(p.chrome().background, [0x10, 0x20, 0x30, 0xff]);
    assert!(!p.chrome().dark);
    // Unsaid, it is the platform's surface for the scheme: never white at night.
    let mut q = boot(&page(""));
    assert_eq!(q.chrome().background, [255; 4]);
    q.set_system_scheme(true);
    // The platform's, read under no session's roles (two live here).
    let platform = {
        let _none = exact_kernel::style::roles::bind(&Default::default());
        crate::paint::page_color(true)
    };
    assert_eq!(q.chrome().background, platform);
    assert_ne!(q.chrome().background, [255; 4]);
    assert!(q.chrome().dark);
    // The app's own scheme decides what the bars' icons are drawn over.
    p.set_system_scheme(true);
    p.app_scheme(Some(false));
    assert!(!p.chrome().dark);
}

#[test]
fn an_unset_background_is_painted_in_the_schemes_surface() {
    let mut p =
        boot("component App\n  view\n    column width=100 height=100\n      text \"hello\"\n");
    let corner = |p: &mut Presenter<()>| {
        let c = p.frame().pixel(399, 799).unwrap().demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    };
    assert_eq!(corner(&mut p), [255; 4], "a light system's page is white");
    p.set_system_scheme(true);
    assert_eq!(corner(&mut p), crate::paint::page_color(true));
    assert_ne!(corner(&mut p), [255; 4], "and a dark one's is not");
    p.set_system_scheme(false);
    assert_eq!(corner(&mut p), [255; 4]);
}

#[test]
fn a_window_that_is_no_window_is_refused() {
    let mut p = boot(&page(""));
    let none = Window {
        size: (0., 800.),
        ..phone()
    };
    assert!(p.set_window(none).is_some());
    assert!(p.window().is_none());
    assert_eq!(p.chrome().frame, [0., 0., 400., 800.]);
}

const SWIPE_ROW: &str = r#"component App
  state count = 0
  action reply
    count = count + 1
  view
    column width=400 height=500
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="pan-y" transition="translate -exact-spring(300, 30, 1)"
        text "swipe me"
      text `${count}` testId="count"
"#;

/// A swipe of 100 points to the right along the row, from `x`: how many
/// times its `swiperight` has fired after it.
fn swiped(p: &mut Presenter<()>, x: f32, at: f64) -> String {
    let _ = p.pointer_down(x, 40., at).unwrap();
    for step in 1..=10 {
        let _ = p.pointer_move(x + 10. * step as f32, 40., at + step as f64 * 10.);
    }
    let _ = p.pointer_up(x + 100., 40., at + 110.);
    let k = p.host().kernel();
    let count = k.node_by_key(k.find_by_test_id("count")[0]).unwrap();
    count
        .props
        .str(PropId::Text)
        .unwrap_or_default()
        .to_string()
}

#[test]
fn an_authored_swipe_yields_the_edges_the_systems_gesture_starts_from() {
    // No shell told a window (desktop Linux): no system gesture, no edge.
    let mut p = boot(SWIPE_ROW);
    assert_eq!(swiped(&mut p, 5., 0.), "1");
    // A phone with gesture navigation: 12 points each side are Back's.
    let mut p = boot(SWIPE_ROW);
    assert!(p.set_window(phone()).is_none());
    assert!(p.in_gesture_edge(11.) && !p.in_gesture_edge(12.));
    assert!(p.in_gesture_edge(388.) && !p.in_gesture_edge(387.));
    assert_eq!(swiped(&mut p, 5., 0.), "0", "the system's edge: no swipe");
    assert_eq!(swiped(&mut p, 20., 1000.), "1", "past it: the row's");
    // A phone with a button for Back has no such edge: the row swipes
    // from the very side, where a fixed width would have refused it.
    let mut p = boot(SWIPE_ROW);
    let buttons = Window {
        gestures: [30., 0., 48., 0.],
        ..phone()
    };
    assert!(p.set_window(buttons).is_none());
    assert_eq!(swiped(&mut p, 5., 0.), "1");
}

/// A TV's window: no bars, no cutout, at 1080 points tall (LLP 1115.001.003 D6).
fn tv_window() -> Window {
    Window {
        size: (1920., 1080.),
        ..Window::default()
    }
}

fn device(tv: bool) -> Device {
    Device {
        night: false,
        font_scale: 1.0,
        orientation: None,
        screen_reader: exact_runner::ScreenReader::Unknown,
        locale: "en-US".into(),
        rtl: false,
        hour24: false,
        reduced_motion: false,
        bold_text: false,
        high_contrast: false,
        touch: !tv,
        tv,
        touch_slop: 8.0,
        dates: String::new(),
        format_locale: String::new(),
    }
}

#[test]
fn a_tv_keeps_the_page_five_percent_in_from_each_edge() {
    let mut p = boot(&page("viewport-fit=\"cover\""));
    assert!(p.set_device(&device(true)).is_none());
    assert!(p.set_window(tv_window()).is_none());
    let env = env(&mut p);
    assert_eq!(env["safe-area-inset-top"], 54);
    assert_eq!(env["safe-area-inset-right"], 96);
    assert_eq!(env["safe-area-inset-bottom"], 54);
    assert_eq!(env["safe-area-inset-left"], 96);
    // A page that does not ask for the edges is laid out inside the margin.
    let mut p = boot(&page(""));
    assert!(p.set_device(&device(true)).is_none());
    assert!(p.set_window(tv_window()).is_none());
    assert_eq!(p.chrome().frame, [96., 54., 1728., 972.]);
}

#[test]
fn a_phone_with_no_bars_has_no_margin() {
    let mut p = boot(&page("viewport-fit=\"cover\""));
    assert!(p.set_device(&device(false)).is_none());
    assert!(p.set_window(tv_window()).is_none());
    let env = env(&mut p);
    assert_eq!(env["safe-area-inset-top"], 0);
    assert_eq!(env["safe-area-inset-left"], 0);
}

#[test]
fn status_bar_style_reaches_chrome_independently_of_the_scheme() {
    let mut p = boot(&page("status-bar-style=\"light-content\""));
    let layout: serde_json::Value = serde_json::from_str(&p.layout_json(None, false)).unwrap();
    assert_eq!(layout["statusBar"]["style"], "light-content");
    assert!(p.chrome().status_light_icons);
    assert!(!p.chrome().dark);
}

/// `exactViewport()` as the app last read it, and how many commits asked
/// its readers again since journal line `since`.
fn viewport(p: &Presenter<()>, since: usize) -> (serde_json::Value, usize) {
    let runner = p.host().runner();
    let state: serde_json::Value =
        serde_json::from_str(&exact_runner::agent::state(runner)).unwrap();
    let logs = exact_runner::agent::logs(runner, since);
    (
        state["resources"]["v"].clone(),
        logs.matches("asked again)").count(),
    )
}

fn journal_end(p: &Presenter<()>) -> usize {
    let logs: serde_json::Value =
        serde_json::from_str(&exact_runner::agent::logs(p.host().runner(), 0)).unwrap();
    logs["next"].as_u64().unwrap() as usize
}

/// LLP 1039 D9: the keyboard's overlap and the viewport it shrinks reach
/// the app in one commit, so a branch on `height + keyboardHeight`, which
/// the keys leave as it was, never flips while they rise or fall, and the
/// field it holds is never made again.
#[test]
fn the_keyboard_and_the_viewport_it_shrinks_are_one_commit() {
    let mut p = boot(
        "shape V\n  height: number\n  keyboardHeight: number\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    main width=\"100%\" height=\"100%\"\n      if v.height + v.keyboardHeight == 754\n        input aria-label=\"Name\" testId=\"name\"\n",
    );
    assert!(p.set_window(phone()).is_none());
    let field = |p: &Presenter<()>| p.host().kernel().find_by_test_id("name");
    let before = field(&p);
    assert_eq!(before.len(), 1);
    let typing = Window {
        keyboard: [0., 0., 300., 0.],
        ..phone()
    };
    let since = journal_end(&p);
    assert!(p.set_window(typing).is_none());
    let (v, commits) = viewport(&p, since);
    assert_eq!(v, serde_json::json!({"height": 470, "keyboardHeight": 284}));
    assert_eq!(commits, 1);
    assert_eq!(field(&p), before, "the field was never made again");
    let since = journal_end(&p);
    assert!(p.set_window(phone()).is_none());
    let (v, commits) = viewport(&p, since);
    assert_eq!(v, serde_json::json!({"height": 754, "keyboardHeight": 0}));
    assert_eq!(commits, 1);
    assert_eq!(field(&p), before);
}

/// LLP 1039 D9: a rotation's size and insets reach the app in one commit,
/// so a branch both decide, which holds before and after, is never torn
/// down between them.
#[test]
fn a_rotation_is_one_commit() {
    let mut p = boot(
        "shape V\n  width: number\n  safeAreaLeft: number\ncomponent App\n  resource v = exactViewport() as shape V\n  view\n    main viewport-fit=\"cover\" width=\"100%\" height=\"100%\"\n      if (v.width > 600) == (v.safeAreaLeft > 0)\n        input aria-label=\"Name\" testId=\"name\"\n",
    );
    assert!(p.set_window(phone()).is_none());
    let field = |p: &Presenter<()>| p.host().kernel().find_by_test_id("name");
    let before = field(&p);
    assert_eq!(before.len(), 1);
    let turned = Window {
        size: (800., 400.),
        bars: [24., 0., 0., 0.],
        cutout: [0., 0., 0., 30.],
        ..phone()
    };
    let since = journal_end(&p);
    assert!(p.set_window(turned).is_none());
    let (v, commits) = viewport(&p, since);
    assert_eq!(v, serde_json::json!({"width": 800, "safeAreaLeft": 30}));
    assert_eq!(commits, 1);
    assert_eq!(field(&p), before, "the field was never made again");
}

#[test]
fn a_window_publishes_full_screen_and_the_client_extent_together() {
    use exact_runner::viewport::DisplayMode;

    let mut p = boot(
        r#"shape V
  width: number
  height: number
  displayMode: string
  fullscreen: bool
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape V
  view
    main
      if (v.width >= 960) == (v.displayMode == "fullscreen") && v.fullscreen == (v.displayMode == "fullscreen")
        input aria-label="Name" testId="name"
      box width="env(titlebar-area-width, 40px)" height="env(titlebar-area-height, 40px)" testId="titlebar"
"#,
    );
    let area = exact_kernel::Rect::new(0., 0., 150., 32.);
    let hidden_overlay = exact_kernel::Rect::default();
    let windowed = (
        DisplayMode::WindowControlsOverlay,
        "window-controls-overlay",
        false,
        (800., 600.),
        1.,
        Some(area),
        (150., 32.),
    );
    for (mode, css_mode, fullscreen, size, scale, area, expected_bar) in [
        windowed,
        (
            DisplayMode::Fullscreen,
            "fullscreen",
            true,
            (960., 540.),
            1.,
            Some(hidden_overlay),
            (0., 0.),
        ),
        windowed,
        (
            DisplayMode::Fullscreen,
            "fullscreen",
            true,
            (1280., 720.),
            1.5,
            Some(hidden_overlay),
            (0., 0.),
        ),
        (
            DisplayMode::Fullscreen,
            "fullscreen",
            true,
            (1920., 1080.),
            1.,
            None,
            (40., 40.),
        ),
        windowed,
    ] {
        let field = p.host().kernel().find_by_test_id("name");
        assert_eq!(field.len(), 1);
        let since = journal_end(&p);
        assert_eq!(
            p.set_window_display(size, scale, mode, fullscreen, area),
            None
        );
        assert_eq!(p.viewport(), size);
        let frame = p.frame();
        assert_eq!(
            (frame.width(), frame.height()),
            ((size.0 * scale) as u32, (size.1 * scale) as u32)
        );
        let (v, commits) = viewport(&p, since);
        let dpr = if scale.fract() == 0. {
            serde_json::json!(scale as u32)
        } else {
            serde_json::json!(scale)
        };
        assert_eq!(
            v,
            serde_json::json!({
                "width": size.0 as u32, "height": size.1 as u32,
                "displayMode": css_mode, "fullscreen": fullscreen, "devicePixelRatio": dpr
            })
        );
        assert_eq!(commits, 1);
        assert_eq!(p.host().kernel().find_by_test_id("name"), field);
        let bar = frame_of(&p, "titlebar");
        assert_eq!((bar.2, bar.3), expected_bar);
    }
    // A refused viewport rolls back the title-bar area, display scale, display mode, and fullscreen bit.
    assert!(p
        .set_window_display((0., 600.), 2., DisplayMode::Fullscreen, true, None)
        .is_some());
    assert_eq!(p.host().kernel().env().titlebar_area, Some(area));
    assert_eq!(p.host().runner().display_scale(), 1.0);
    assert_eq!(
        p.host().runner().viewport().preferences.display_mode,
        DisplayMode::WindowControlsOverlay
    );
    assert!(!p.host().runner().viewport().preferences.fullscreen);
}

#[test]
fn a_scale_and_size_change_commits_the_new_pair_together() {
    use exact_runner::viewport::DisplayMode;

    let mut p = boot(
        r#"shape V
  width: number
  height: number
  displayMode: string
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape V
  derive dpr = match v.devicePixelRatio { case some(n) => n, case none => 0 }
  view
    main
      if v.width * dpr == 1920
        input aria-label="Name" testId="name"
"#,
    );
    let hidden = Some(exact_kernel::Rect::default());
    assert_eq!(
        p.set_window_display((1920., 1080.), 1., DisplayMode::Fullscreen, true, hidden),
        None
    );
    let field = p.host().kernel().find_by_test_id("name");
    assert_eq!(field.len(), 1);
    let since = journal_end(&p);
    assert_eq!(
        p.set_window_display((1280., 720.), 1.5, DisplayMode::Fullscreen, true, hidden),
        None
    );
    let (v, commits) = viewport(&p, since);
    assert_eq!(
        v,
        serde_json::json!({
            "width": 1280, "height": 720,
            "displayMode": "fullscreen", "devicePixelRatio": 1.5
        })
    );
    assert_eq!(commits, 1);
    assert_eq!(
        p.host().kernel().find_by_test_id("name"),
        field,
        "reader never observed 1920 x 1.5"
    );
}

#[test]
fn a_title_bar_area_change_dirties_a_frame_without_viewport_readers() {
    use exact_runner::viewport::DisplayMode;

    let mut p = boot(
        r#"component App
  view
    main
      box width="env(titlebar-area-width, 0px)" height=1 testId="titlebar"
"#,
    );
    let area = exact_kernel::Rect::new(0., 0., 150., 32.);
    assert_eq!(
        p.set_window_display(
            (400., 800.),
            1.,
            DisplayMode::WindowControlsOverlay,
            false,
            Some(area)
        ),
        None
    );
    let _ = p.frame();
    assert!(!p.dirty());
    let wider = exact_kernel::Rect::new(0., 0., 220., 32.);
    assert_eq!(
        p.set_window_display(
            (400., 800.),
            1.,
            DisplayMode::WindowControlsOverlay,
            false,
            Some(wider)
        ),
        None
    );
    assert!(p.dirty());
    assert_eq!(frame_of(&p, "titlebar").2, 220.);
}

#[test]
fn a_windowed_drive_keeps_the_native_pixel_extent() {
    let mut p = boot(&page(""));
    for scale in [serde_json::json!("2"), serde_json::json!(2)] {
        let request = serde_json::json!({"op":"prefer","page":{"display-scale":scale}});
        let reply =
            crate::agent::handle_for_window_at_native_scale(&mut p, &request.to_string(), 1.);
        assert!(reply.contains("prefer: display-scale"), "{reply}");
    }
    let resize = crate::agent::handle_for_window_at_native_scale(
        &mut p,
        r#"{"op":"tap","resize":[640,480]}"#,
        1.,
    );
    let parsed: serde_json::Value = serde_json::from_str(&resize).unwrap();
    assert!(
        parsed["error"]
            .as_str()
            .is_some_and(|e| e.contains("resize")),
        "{resize}"
    );
    assert_eq!(parsed["refused"]["subsystem"], "display", "{resize}");
    assert_eq!(p.viewport(), (400., 800.));
    let bad = crate::agent::handle_for_window_at_native_scale(
        &mut p,
        r#"{"op":"tap","resize":[0,480]}"#,
        1.,
    );
    let bad_parsed: serde_json::Value = serde_json::from_str(&bad).unwrap();
    assert_eq!(bad_parsed["malformed"], true, "{bad}");
    assert_eq!(p.viewport(), (400., 800.));
    let frame = p.frame();
    assert_eq!((frame.width(), frame.height()), (400, 800));
    let reply = crate::agent::handle_for_window_at_native_scale(
        &mut p,
        r#"{"op":"prefer","page":{"display-scale":"1"}}"#,
        1.,
    );
    assert!(!reply.contains("error"), "{reply}");
}

/// LLP 1123 D6: a geometry fact follows each layout the window makes, answered after it and
/// laid out before the window's update returns.
#[test]
fn a_geometry_fact_follows_the_window() {
    let mut p = boot(
        "shape Rect\n  x: number\n  y: number\n  width: number\n  height: number\nshape G\n  frame: option<Rect>\ncomponent App\n  resource g = exactGeometry(\"hero\") as shape G\n  derive width = match g.frame { case some(f) => f.width, case none => 0 }\n  view\n    main width=\"100%\" height=\"100%\"\n      column id=\"hero\" width=\"50%\" height=40\n      column testId=\"half\" width=width height=10\n",
    );
    assert!(p.set_window(phone()).is_none());
    assert_eq!(frame_of(&p, "half").2, 200.0);
    let wide = Window {
        size: (800., 400.),
        ..phone()
    };
    assert!(p.set_window(wide).is_none());
    assert_eq!(frame_of(&p, "half").2, 400.0);
}

#[test]
fn a_folding_feature_reports_its_state_and_splits_only_the_window_it_divides() {
    use serde_json::json;
    let mut p = boot(
        r#"shape Segment
  x: number
  y: number
  width: number
  height: number
shape V
  segments: Segment[]
  devicePosture: string
  horizontalViewportSegments: number
  verticalViewportSegments: number
  height: number
component App
  resource v = exactViewport() as shape V
  view
    main width="100%" height="100%" position="relative" interactive-widget="resizes-visual"
      box position="absolute" testId="pane" left="env(viewport-segment-left 1 0, 0px)" width="env(viewport-segment-width 1 0, 100%)" height=20
"#,
    );
    let window = phone(); // The page starts 30 points down and is 754 points tall.
    let columns = json!([[0, 0, 175, 754], [185, 0, 215, 754]]);
    let rows = json!([[0, 0, 400, 350], [0, 370, 400, 384]]);
    for (state, axis, band, posture, cols, nr, rects) in [
        (2, 1, [175., 185.], "folded", 2, 1, columns.clone()),
        (
            2,
            1,
            [195., 205.],
            "folded",
            2,
            1,
            json!([[0, 0, 195, 754], [205, 0, 195, 754]]),
        ),
        (1, 1, [175., 185.], "continuous", 2, 1, columns),
        (1, 0, [175., 185.], "continuous", 1, 1, json!([])),
        (2, 2, [380., 400.], "folded", 1, 2, rows),
        (
            2,
            1,
            [201., 201.],
            "folded",
            2,
            1,
            json!([[0, 0, 201, 754], [201, 0, 199, 754]]),
        ),
        (
            2,
            2,
            [20., 40.],
            "folded",
            1,
            2,
            json!([[0, 0, 400, 0], [0, 10, 400, 744]]),
        ),
        (
            2,
            2,
            [10., 20.],
            "folded",
            1,
            2,
            json!([[0, 0, 400, 0], [0, 0, 400, 754]]),
        ),
        (0, 0, [0.; 2], "continuous", 1, 1, json!([])),
    ] {
        p.folding_feature(state, axis, band);
        assert_eq!(p.set_window(window), None);
        let (mut resource, _) = viewport(&p, 0);
        let records = resource
            .as_object_mut()
            .unwrap()
            .remove("segments")
            .unwrap();
        let boxes: Vec<_> = records
            .as_array()
            .unwrap()
            .iter()
            .map(|r| json!([r["x"], r["y"], r["width"], r["height"]]))
            .collect();
        assert_eq!(
            json!(boxes),
            if cols * nr == 1 {
                json!([[0, 0, 400, 754]])
            } else {
                rects.clone()
            }
        );
        assert_eq!(
            resource,
            json!({"devicePosture":posture,
            "horizontalViewportSegments":cols, "verticalViewportSegments":nr, "height":754})
        );
        assert_eq!(env(&mut p)["viewport-segments"], rects);
        if cols == 2 {
            let (x, _, w, _) = frame_of(&p, "pane");
            assert_eq!(
                json!([x as i32, w as i32]),
                json!([rects[1][0], rects[1][2]])
            );
        }
    }

    let before = p.host.kernel().env();
    let invalid = exact_runner::Fold {
        cols: 0,
        ..exact_runner::Fold::FLAT
    };
    assert!(p
        .host
        .set_window_view(
            None,
            Some([11.; 4]),
            None,
            None,
            None,
            Some((invalid, vec![]))
        )
        .is_err());
    assert_eq!(p.host.kernel().env(), before);

    p.folding_feature(2, 2, [380., 400.]);
    let since = journal_end(&p);
    assert_eq!(
        p.set_window(Window {
            keyboard: [0., 0., 500., 0.],
            ..window
        }),
        None
    );
    assert_eq!(viewport(&p, since).1, 1);
    assert_eq!(
        env(&mut p)["viewport-segments"],
        json!([[0, 0, 400, 350], [0, 370, 400, 0]])
    );

    let mut content = boot(&page(r#"interactive-widget="resizes-content""#));
    content.folding_feature(2, 2, [380., 400.]);
    assert_eq!(
        content.set_window(Window {
            keyboard: [0., 0., 500., 0.],
            ..window
        }),
        None
    );
    assert_eq!(
        env(&mut content)["viewport-segments"],
        json!([[0, 0, 400, 270], [0, 370, 400, 0]])
    );
}

fn fnv1a_bytes(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn fnv1a_frame(frame: &Pixmap) -> u64 {
    let hash = fnv1a_bytes(0xcbf29ce484222325, &frame.width().to_le_bytes());
    let hash = fnv1a_bytes(hash, &frame.height().to_le_bytes());
    fnv1a_bytes(hash, frame.data())
}

fn differential_trace() -> (Vec<String>, Vec<String>, (u32, u32, u64)) {
    let src = r##"shape Viewport
  width: number
  height: number
  keyboardHeight: number
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape Viewport
  state overlay = false
  state ticks = 0
  state taps = 0
  derive guard = 1 / (v.height - 500)
  action toggle_overlay
    overlay = not overlay
    taps = taps + 1
  action tick_once
    ticks = ticks + 1
  task schedule mount
    after(100, tick_once)
  view
    column width="100%" height="100%" background-color="#ffffff" viewport-fit="cover" interactive-widget=(overlay ? "overlays-content" : "resizes-content")
      button "Toggle" testId="btn" appearance="none" background-color="#e0e0e0" color="#111111" font-family="DejaVu Sans" font-size=16 press=toggle_overlay width=80 height=40
      box testId="card" width=40 height=40 background-color="#204060" opacity=(v.height > 600 ? 0.25 : 1) transition="opacity 1s linear"
      text `${ticks}:${taps}:${guard}` color="#111111" font-family="DejaVu Sans" font-size=16
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(src),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.host.pin_lowering(false);
    let boot_journal: Vec<String> = p.host.runner().journal().map(str::to_owned).collect();
    assert!(
        boot_journal.len() >= 2
            && boot_journal[0] == "t=0 boot: 5 nodes, epoch 1"
            && boot_journal[1] == "t=0 display scale (1 asked again) → epoch 1 (+0 −0 ~0)",
        "unexpected boot journal prefix: {boot_journal:?}"
    );
    let boot_journal_len = boot_journal.len();
    let find = |p: &Presenter<()>, id: &str| {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
    };
    let mut out = Vec::new();
    let mut seen_journal = 0usize;
    let mut record = |label: &str, p: &mut Presenter<()>, err: Option<String>| {
        let card = find(p, "card");
        let root = p.host.roots()[0];
        let rf = p.host.kernel().node(root).unwrap().frame;
        let cf = p.chrome().frame;
        let journal: Vec<String> = p
            .host
            .runner()
            .journal()
            .skip(boot_journal_len)
            .map(str::to_owned)
            .collect();
        let added = journal[seen_journal..].join(" ;; ");
        seen_journal = journal.len();
        out.push(format!(
            "{label}|vp={:?}|sc={}|now={}|rnow={}|op={:.4}|rf=({:.1},{:.1},{:.1},{:.1})|cf=({:.1},{:.1},{:.1},{:.1})|j={}|added=[{added}]|err={:?}",
            p.viewport(),
            p.brush.scale,
            p.host.now(),
            p.host.runner().now_ms(),
            p.host.presented(card).opacity,
            rf.x,
            rf.y,
            rf.width,
            rf.height,
            cf[0],
            cf[1],
            cf[2],
            cf[3],
            journal.len(),
            err,
        ));
    };
    record("boot", &mut p, None);
    let e = p.set_window(phone());
    record("set_window_phone", &mut p, e);
    let mut typing = phone();
    typing.keyboard = [0., 0., 200., 0.];
    let e = p.set_window(typing);
    record("set_window_kbd", &mut p, e);
    let (_, e) = p.clock(120.);
    record("clock_120", &mut p, e);
    let btn = find(&p, "btn");
    p.tap(btn).unwrap();
    record("tap_overlay", &mut p, None);
    let e = p.set_window(typing);
    record("set_window_kbd_overlay", &mut p, e);
    let e = p.set_window(Window {
        size: (0., 600.),
        ..phone()
    });
    record("set_window_zero", &mut p, e);
    let e = p.resize(400., 500.);
    record("resize_refused_derive", &mut p, e);
    let e = p.resize_scaled(480., 720., 2.);
    record("resize_scaled_ok", &mut p, e);
    let (_, e) = p.clock(620.);
    record("clock_620", &mut p, e);
    let e = p.person_resized(800., (480., 720.), 0.);
    record("person_resized_bad_scale", &mut p, e);
    let e = p.person_resized(800., (420., 550.), 1.5);
    record("person_resized_ok", &mut p, e);
    let e = p.set_window_display(
        (640., 700.),
        1.25,
        exact_runner::viewport::DisplayMode::Fullscreen,
        true,
        None,
    );
    record("set_window_display_ok", &mut p, e);
    let e = p.person_window_display(
        1100.,
        (640., 580.),
        1.25,
        exact_runner::viewport::DisplayMode::Browser,
        false,
        None,
    );
    record("person_window_display_ok", &mut p, e);
    let frame = p.frame();
    record("frame", &mut p, None);
    let digest = (frame.width(), frame.height(), fnv1a_frame(&frame));
    let journal: Vec<String> = p
        .host
        .runner()
        .journal()
        .skip(boot_journal_len)
        .map(str::to_owned)
        .collect();
    (out, journal, digest)
}

fn differential_generated(marked: bool) -> (u64, u64, (u32, u32, u64)) {
    let src = r##"shape Viewport
  width: number
  height: number
  keyboardHeight: number
  devicePixelRatio: option<number>
component App
  resource v = exactViewport() as shape Viewport
  state overlay = false
  state ticks = 0
  state taps = 0
  derive guard = 1 / (v.height - 500)
  action toggle_overlay
    overlay = not overlay
    taps = taps + 1
  action tick_once
    ticks = ticks + 1
  task schedule mount
    after(100, tick_once)
  task schedule_late mount
    after(450, tick_once)
  view
    column width="100%" height="100%" background-color="#ffffff" viewport-fit="cover" interactive-widget=(overlay ? "overlays-content" : "resizes-content")
      button "Toggle" testId="btn" appearance="none" background-color="#e0e0e0" color="#111111" font-family="DejaVu Sans" font-size=16 press=toggle_overlay width=80 height=40
      box testId="card" width=40 height=40 background-color="#204060" opacity=(v.height > 600 ? 0.25 : 1) transition="opacity 1s linear"
      box testId="timed" width=40 height=40 background-color="#604020" opacity=(ticks > 0 ? 0.2 : 1) transition="opacity 1s linear"
      text `${ticks}:${taps}:${guard}` color="#111111" font-family="DejaVu Sans" font-size=16
"##;
    let (mut p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(src),
        (),
        (400., 800.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.host.pin_lowering(false);
    if marked {
        p.host.mark_inputs();
    }
    let boot_journal_len = p.host.runner().journal().count();
    let find = |p: &Presenter<()>, id: &str| {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
    };
    let mut rng: u64 = if marked {
        0x9e37_79b9_7f4a_7c15
    } else {
        0xd1b5_4a32_d192_ed03
    };
    let mut next = || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    let widths = [320., 400., 480., 640., 0.];
    let heights = [420., 500., 580., 720., 840.];
    let scales = [1., 1.25, 1.5, 2., 0.];
    let modes = [
        exact_runner::viewport::DisplayMode::Browser,
        exact_runner::viewport::DisplayMode::Fullscreen,
    ];
    let mut t_ms = 0.0_f64;
    let mut step_hash: u64 = 0xcbf29ce484222325;
    for step in 0..40 {
        let op = next() % 7;
        let w = widths[(next() as usize) % widths.len()];
        let h = heights[(next() as usize) % heights.len()];
        let sc = scales[(next() as usize) % scales.len()];
        let mode = modes[(next() as usize) % modes.len()];
        let err = match op {
            0 => p.resize(w, h),
            1 => p.resize_scaled(w, h, sc),
            2 => {
                let kbd = if next() % 2 == 0 { 180. } else { 0. };
                let mut win = phone();
                win.size = (w, h);
                win.keyboard = [0., 0., kbd, 0.];
                p.set_window(win)
            }
            3 => {
                t_ms += ((next() % 180) + 20) as f64;
                p.clock(t_ms).1
            }
            4 => {
                let btn = find(&p, "btn");
                p.tap(btn).err()
            }
            5 => {
                t_ms += ((next() % 250) + 50) as f64;
                p.person_resized(t_ms, (w, h), sc)
            }
            _ => {
                t_ms += ((next() % 250) + 50) as f64;
                p.person_window_display(
                    t_ms,
                    (w, h),
                    sc,
                    mode,
                    mode == exact_runner::viewport::DisplayMode::Fullscreen,
                    None,
                )
            }
        };
        t_ms = t_ms.max(p.host.now());
        let card = find(&p, "card");
        let timed = find(&p, "timed");
        let root = p.host.roots()[0];
        let rf = p.host.kernel().node(root).unwrap().frame;
        let line = format!(
            "{step}|vp={:?}|sc={}|now={}|rnow={}|op={:.4}|top={:.4}|rf=({:.1},{:.1},{:.1},{:.1})|err={:?}",
            p.viewport(),
            p.brush.scale,
            p.host.now(),
            p.host.runner().now_ms(),
            p.host.presented(card).opacity,
            p.host.presented(timed).opacity,
            rf.x,
            rf.y,
            rf.width,
            rf.height,
            err,
        );
        step_hash = fnv1a_bytes(step_hash, line.as_bytes());
    }
    let mut journal_hash: u64 = 0xcbf29ce484222325;
    for entry in p.host.runner().journal().skip(boot_journal_len) {
        journal_hash = fnv1a_bytes(journal_hash, entry.as_bytes());
        journal_hash = fnv1a_bytes(journal_hash, b"\n");
    }
    let frame = p.frame();
    let digest = (frame.width(), frame.height(), fnv1a_frame(&frame));
    (step_hash, journal_hash, digest)
}

#[test]
fn differential_no_viewport_translate_matches_main() {
    // Exact ordered step trace, post-boot journal entries (from a captured boot
    // baseline so OS trust-store lines cannot skew the check), rendered CPU
    // frame digest, and 40-step generated unmarked & marked sequences covering
    // atomic scaled resizes and report-timestamp geometry commits.
    let expected_steps = [
        r#"boot|vp=(400.0, 800.0)|sc=1|now=0|rnow=0|op=0.2500|rf=(0.0,0.0,400.0,800.0)|cf=(0.0,0.0,400.0,800.0)|j=0|added=[]|err=None"#,
        r#"set_window_phone|vp=(400.0, 800.0)|sc=1|now=0|rnow=0|op=0.2500|rf=(0.0,0.0,400.0,800.0)|cf=(0.0,0.0,400.0,800.0)|j=1|added=[t=0 viewport (1 asked again) → epoch 1 (+0 −0 ~0)]|err=None"#,
        r#"set_window_kbd|vp=(400.0, 600.0)|sc=1|now=0|rnow=0|op=0.2500|rf=(0.0,0.0,400.0,600.0)|cf=(0.0,0.0,400.0,600.0)|j=2|added=[t=0 viewport (1 asked again) → epoch 2 (+0 −0 ~2)]|err=None"#,
        r#"clock_120|vp=(400.0, 600.0)|sc=1|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,400.0,600.0)|cf=(0.0,0.0,400.0,600.0)|j=4|added=[t=100 timer row=0 kind=0 nominal_ms=100.000 cutoff_ms=100.000 commit_ms=100.000 ;; t=120 advance → 1 timer fired, epoch 3]|err=None"#,
        r#"tap_overlay|vp=(400.0, 600.0)|sc=1|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,400.0,600.0)|cf=(0.0,0.0,400.0,600.0)|j=5|added=[t=120 press view 2 (toggle_overlay) → epoch 4 (+0 −0 ~2)]|err=None"#,
        r#"set_window_kbd_overlay|vp=(400.0, 800.0)|sc=1|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,400.0,800.0)|cf=(0.0,0.0,400.0,800.0)|j=6|added=[t=120 viewport (1 asked again) → epoch 5 (+0 −0 ~2)]|err=None"#,
        r#"set_window_zero|vp=(400.0, 800.0)|sc=1|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,400.0,800.0)|cf=(0.0,0.0,400.0,800.0)|j=6|added=[]|err=Some("window refused: Window { size: (0.0, 600.0), bars: [24.0, 0.0, 16.0, 0.0], cutout: [30.0, 0.0, 0.0, 0.0], keyboard: [0.0, 0.0, 0.0, 0.0], gestures: [30.0, 12.0, 16.0, 12.0] }")"#,
        r#"resize_refused_derive|vp=(400.0, 800.0)|sc=1|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,400.0,800.0)|cf=(0.0,0.0,400.0,800.0)|j=7|added=[t=120 viewport (1 asked again) refused: NonFiniteValue { name: "guard" }]|err=Some("viewport: NonFiniteValue { name: \"guard\" }")"#,
        r#"resize_scaled_ok|vp=(480.0, 720.0)|sc=2|now=120|rnow=120|op=0.3400|rf=(0.0,0.0,480.0,720.0)|cf=(0.0,0.0,400.0,800.0)|j=8|added=[t=120 viewport (1 asked again) → epoch 6 (+0 −0 ~1)]|err=None"#,
        r#"clock_620|vp=(480.0, 720.0)|sc=2|now=620|rnow=620|op=0.2500|rf=(0.0,0.0,480.0,720.0)|cf=(0.0,0.0,400.0,800.0)|j=8|added=[]|err=None"#,
        r#"person_resized_bad_scale|vp=(480.0, 720.0)|sc=2|now=620|rnow=620|op=0.2500|rf=(0.0,0.0,480.0,720.0)|cf=(0.0,0.0,400.0,800.0)|j=8|added=[]|err=Some("display scale must be finite and positive")"#,
        r#"person_resized_ok|vp=(420.0, 550.0)|sc=1.5|now=800|rnow=620|op=0.2500|rf=(0.0,0.0,420.0,550.0)|cf=(0.0,0.0,400.0,800.0)|j=9|added=[t=620 viewport (1 asked again) → epoch 7 (+0 −0 ~2)]|err=None"#,
        r#"set_window_display_ok|vp=(640.0, 700.0)|sc=1.25|now=800|rnow=620|op=0.2500|rf=(0.0,0.0,640.0,700.0)|cf=(0.0,0.0,400.0,800.0)|j=10|added=[t=620 viewport (1 asked again) → epoch 8 (+0 −0 ~2)]|err=None"#,
        r#"person_window_display_ok|vp=(640.0, 580.0)|sc=1.25|now=1100|rnow=620|op=0.2500|rf=(0.0,0.0,640.0,580.0)|cf=(0.0,0.0,400.0,800.0)|j=11|added=[t=620 viewport (1 asked again) → epoch 9 (+0 −0 ~2)]|err=None"#,
        r#"frame|vp=(640.0, 580.0)|sc=1.25|now=1100|rnow=620|op=0.2500|rf=(0.0,0.0,640.0,580.0)|cf=(0.0,0.0,400.0,800.0)|j=11|added=[]|err=None"#,
    ];
    let expected_journal = [
        "t=0 viewport (1 asked again) → epoch 1 (+0 −0 ~0)",
        "t=0 viewport (1 asked again) → epoch 2 (+0 −0 ~2)",
        "t=100 timer row=0 kind=0 nominal_ms=100.000 cutoff_ms=100.000 commit_ms=100.000",
        "t=120 advance → 1 timer fired, epoch 3",
        "t=120 press view 2 (toggle_overlay) → epoch 4 (+0 −0 ~2)",
        "t=120 viewport (1 asked again) → epoch 5 (+0 −0 ~2)",
        "t=120 viewport (1 asked again) refused: NonFiniteValue { name: \"guard\" }",
        "t=120 viewport (1 asked again) → epoch 6 (+0 −0 ~1)",
        "t=620 viewport (1 asked again) → epoch 7 (+0 −0 ~2)",
        "t=620 viewport (1 asked again) → epoch 8 (+0 −0 ~2)",
        "t=620 viewport (1 asked again) → epoch 9 (+0 −0 ~2)",
    ];
    let (actual_steps, actual_journal, actual_digest) = differential_trace();
    assert_eq!(actual_steps, expected_steps);
    assert_eq!(actual_journal, expected_journal);
    assert_eq!(actual_digest, (800, 725, 9390716140746203398));
    assert_eq!(
        differential_generated(false),
        (
            17710237607266111906,
            6687145310994425060,
            (600, 630, 15104291650546358757)
        )
    );
    assert_eq!(
        differential_generated(true),
        (
            544060375962880500,
            16216629077321952544,
            (600, 725, 8626268952082616198)
        )
    );
}

#[test]
fn full_height_modal_dialog_follows_keyboard_policy_without_double_shrink() {
    struct NoopPainter;
    impl top::SurfacePainter for NoopPainter {
        fn record(
            &mut self,
            _size: (f32, f32),
            _scale: f32,
            _paint: &mut dyn FnMut(&mut dyn crate::paint::Backend),
        ) -> Vec<u32> {
            Vec::new()
        }
    }
    for (policy, expected_h) in [("resizes-content", 500.0), ("overlays-content", 800.0)] {
        let source = format!(
            r#"component App
  action open
    showModal("sheet")
  view
    main viewport-fit="cover" interactive-widget="{policy}" width="100%" height="100%"
      button press=open testId="open" height=40
        text "Open"
      dialog id="sheet" testId="sheet" margin=0 width="100%" height="100%" max-width="100%" max-height="100%" box-sizing="border-box" background-color="transparent" border-width=0
        text "Sheet"
"#
        );
        let mut p = boot(&source);
        p.serve_windows(Box::new(NoopPainter));
        assert!(p.set_window(phone()).is_none());
        let open = p
            .host
            .kernel()
            .node_by_key(p.host.kernel().find_by_test_id("open")[0])
            .unwrap()
            .id;
        p.tap(open).unwrap();
        p.run_commands(|| ());
        p.frame();
        let sheet_height = |p: &Presenter<()>| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id("sheet")[0])
                .unwrap()
                .frame
                .height
        };
        assert_eq!(sheet_height(&p), 800.0, "{policy}: before keyboard");
        let typing = Window {
            keyboard: [0., 0., 300., 0.],
            ..phone()
        };
        assert!(p.set_window(typing).is_none());
        assert_eq!(
            sheet_height(&p),
            expected_h,
            "{policy}: modal dialog matches keyboard policy without double-shrink"
        );
        assert!(p.set_window(phone()).is_none());
        assert_eq!(sheet_height(&p), 800.0, "{policy}: restored after keyboard");
    }
}
