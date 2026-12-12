//! Edge-case tests for the painted host's content owners (`owners.rs` and `bars.rs`).
use super::super::bars::tests::{barred, tap, text, Nothing};
use super::super::*;
use exact_kernel::HostCover;

fn id_of<D: exact_runner::DataSource>(p: &Presenter<D>, test_id: &str) -> ViewId {
    let kernel = p.host().kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(test_id)[0])
        .unwrap()
        .id
}

fn update_of<D: exact_runner::DataSource>(
    p: &Presenter<D>,
    test_id: &str,
) -> exact_kernel::OwnerUpdate {
    let view = id_of(p, test_id);
    p.owner_updates()
        .into_iter()
        .find(|(v, _)| *v == view)
        .unwrap_or_else(|| panic!("no update for {test_id}"))
        .1
}

fn boot_owner(source: &str, size: (f32, f32), window: Option<Window>) -> Presenter<Nothing> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        Nothing,
        size,
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    if let Some(w) = window {
        assert_eq!(p.set_window(w), None);
    }
    let _ = p.after_commit();
    p
}

const PHONE: Window = Window {
    size: (412., 916.),
    bars: [52., 0., 24., 0.],
    cutout: [0.; 4],
    keyboard: [0.; 4],
    gestures: [0.; 4],
};

/// An auto-height parent offset below a banner restores only the remaining height inside its
/// ancestor/viewport rather than the full height, keeping its block inside the window and its
/// bottom safe-area band uninflated.
#[test]
fn offset_auto_height_parent_clamps_to_remaining_extent_without_inflating_band() {
    for main_height in [r#"height="100%""#, ""] {
        let source = format!(
            r#"component App
  view
    main navigationKey="home" navigationBack="back" viewport-fit="cover" width="100%" {main_height}
      box height=60
      box role="tabpanel" id="panel-home"
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#
        );
        let p = boot_owner(&source, (412., 916.), Some(PHONE));
        let route = id_of(&p, "route");
        let block = p
            .host()
            .kernel()
            .owner_block(route)
            .expect("route has owner block");
        assert_eq!(
            (block.x, block.y, block.width, block.height),
            (0., 60., 412., 856.),
            "main_height={main_height:?}: block stays within window"
        );
        assert_eq!(
            update_of(&p, "route").band,
            Some([0., 0., 24., 0.]),
            "main_height={main_height:?}: bottom band is 24 dp, not inflated to 84 dp"
        );
    }
}

/// Auto-height parents with padding, percentage-height wrappers inside auto-height ancestors, and
/// flex-grow panels inside auto-height mains restore cleanly; explicit `max-height: 0` and
/// `HostCover::Whole` ancestors do not restore to viewport size.
#[test]
fn collapsed_parent_edge_cases_padding_percent_hidden_and_max_height_zero() {
    // 1. Auto-height `main` with padding collapses to 32 dp padding, not 0 — must still restore.
    let padded = r#"component App
  view
    main navigationKey="home" navigationBack="back" padding=16
      column navigationKey="home" testId="route"
        box height=40
"#;
    let p = boot_owner(padded, (412., 840.), None);
    let b = p.host().kernel().owner_block(id_of(&p, "route")).unwrap();
    assert_eq!((b.width, b.height), (412., 840.));

    // 2. `height="100%"` tabpanel inside auto-height `main` resolves as auto — must still restore.
    let percent = r#"component App
  view
    main navigationKey="home" navigationBack="back"
      box role="tabpanel" id="panel-home" height="100%"
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#;
    let p = boot_owner(percent, (412., 840.), None);
    let b = p.host().kernel().owner_block(id_of(&p, "route")).unwrap();
    assert_eq!((b.width, b.height), (412., 840.));

    // 3. `flex=1` tabpanel inside auto-height `main` with a 40 dp tablist must not take `main`'s 40 dp.
    let flex_auto = r#"component App
  view
    main navigationKey="home" navigationBack="back" display="flex" flex-direction="column"
      box role="tabpanel" id="panel-home" flex=1
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=40
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#;
    let p = boot_owner(flex_auto, (412., 840.), None);
    let b = p.host().kernel().owner_block(id_of(&p, "route")).unwrap();
    assert_eq!((b.width, b.height), (412., 840.));

    // 4. Explicit `max-height=0` must stay 0 rather than restoring to the viewport.
    let capped = r#"component App
  view
    main navigationKey="home" navigationBack="back" max-height=0
      column navigationKey="home" testId="route"
        box height=40
"#;
    let p = boot_owner(capped, (412., 840.), None);
    assert_eq!(p.host().kernel().owner_block(id_of(&p, "route")), None);

    // 5. Parent under `HostCover::Whole` must stay hidden/zero instead of taking the viewport.
    let covered = r#"component App
  view
    main navigationKey="home" navigationBack="back" width="100%" height="100%"
      box role="tabpanel" id="panel-home" testId="holder"
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(covered),
        Nothing,
        (412., 840.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let holder = id_of(&p, "holder");
    p.host
        .runner_mut()
        .kernel_mut()
        .set_host_cover(holder, Some(HostCover::Whole))
        .unwrap();
    let _ = p.after_commit();
    assert_eq!(p.host().kernel().owner_block(id_of(&p, "route")), None);
}

/// Placing newly-blocked in-flow routes before sending owner updates prevents transient pre-collapse
/// bands from poisoning `-exact-safe-area-track="observed-max"`, both on initial boot and on a later
/// navigation commit, and settles shifted sibling geometry before the pass returns.
#[test]
fn in_flow_tall_route_does_not_poison_observed_max_and_settles_siblings() {
    let tall = r#"component App
  view
    main navigationKey="home" navigationBack="back" viewport-fit="cover" width="100%"
      column navigationKey="home" testId="route" -exact-safe-area-ignore="container bottom" height=1200
        box testId="probe" position="absolute" top=860 left=0 right=0 -exact-safe-area-track="observed-max" height="calc(20px + var(--exact-safe-area-inset-bottom))"
"#;
    let mut p = boot_owner(tall, (412., 916.), Some(PHONE));
    let route = id_of(&p, "route");
    let block = p.host().kernel().owner_block(route).unwrap();
    assert_eq!((block.width, block.height), (412., 916.));
    assert_eq!(update_of(&p, "route").band, Some([52., 0., 24., 0.]));
    let probe = p.rect_of(id_of(&p, "probe")).unwrap();
    assert!(
        (probe.3 - 44.0).abs() < 0.5,
        "observed-max must observe 24 dp bottom band (44 dp height), not pre-collapse 308 dp: {probe:?}"
    );

    // Dynamic push of a new in-flow tall route onto an auto-height panel also avoids transient
    // pre-collapse poisoning and settles the following tablist origin on the same commit.
    let dynamic = r#"routes nav
  home "/"
  tall "/tall"

component App
  action openTall
    nav = push(nav, "/tall")
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%"
      box role="tabpanel" id="panel-nav"
        for e in stack(nav) key=e.id
          if e.name == "home"
            column navigationKey=`${e.id}` height=200
              button press=openTall testId="open-tall" height=40
                text "Open"
          else
            column navigationKey=`${e.id}` testId="tall-route" -exact-safe-area-ignore="container bottom" height=1200
              box testId="tall-probe" position="absolute" top=860 left=0 right=0 -exact-safe-area-track="observed-max" height="calc(20px + var(--exact-safe-area-inset-bottom))"
      row role="tablist" appearance="none" testId="below" height=40
        button role="tab" aria-controls="panel-nav" aria-selected="true"
          text "Nav"
"#;
    let mut p = boot_owner(dynamic, (412., 916.), Some(PHONE));
    assert_eq!(p.rect_of(id_of(&p, "below")).unwrap().1, 0.0);
    tap(&mut p, "open-tall").unwrap();
    let tall_id = id_of(&p, "tall-route");
    let block = p.host().kernel().owner_block(tall_id).unwrap();
    assert_eq!((block.width, block.height), (412., 916.));
    assert_eq!(update_of(&p, "tall-route").band, Some([52., 0., 24., 0.]));
    let probe = p.rect_of(id_of(&p, "tall-probe")).unwrap();
    assert!(
        (probe.3 - 44.0).abs() < 0.5,
        "pushed tall route must not poison observed-max: {probe:?}"
    );
    assert_eq!(p.rect_of(id_of(&p, "below")).unwrap().1, 0.0);
}

/// Projected Material bars clip to an offset route allocation rather than adding their full height
/// past a banner above the route.
#[test]
fn projected_bars_clip_to_offset_route_allocation() {
    let source = r#"routes nav
  home "/"
component App
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" display="flex" flex-direction="column" width="100%" height="100%"
      box height=60
      box role="tabpanel" id="panel-nav" flex=1 position="relative"
        for e in stack(nav) key=e.id
          column navigationKey=`${e.id}` testId="route" position="absolute" inset=0
            header
              text "Title" role="heading" aria-level=1
            box testId="body" height=20
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-nav" aria-selected="true"
          text "Home"
"#;
    let (mut p, _) = barred(source);
    p.host.project_bars();
    let _ = p.after_commit();
    let expected_top = 52. + crate::presenter::bars::look::top_height();
    assert_eq!(
        update_of(&p, "route").band,
        Some([expected_top - 60., 0., 24., 0.]),
        "top bar band clips to the overlap past the 60 dp banner"
    );
    assert_eq!(
        p.rect_of(id_of(&p, "body")).unwrap().1,
        expected_top,
        "route body starts flush below the top bar"
    );
}

/// Toggling a tablist between platform `appearance="auto"` and custom
/// `appearance="none"`, resizing the window height, and toggling `viewport-fit="cover"` update the
/// non-owner cover and route band cleanly without feeding a zero pre-layout frame into `vertical(0, 0)`.
#[test]
fn custom_tablist_dynamic_appearance_and_viewport_fit_toggles() {
    let source = r#"routes home
  index "/"

component App
  state custom = false
  state cover = false
  action toggleCustom
    custom = !custom
  action toggleCover
    cover = !cover
  action back
    home = back(home)
  view
    main navigationKey=`${top(home).id}` navigationBack="back" viewport-fit=(cover ? "cover" : "auto") display="flex" flex-direction="column" width="100%" height="100%"
      box role="tabpanel" id="panel-home" flex=1 position="relative"
        for e in stack(home) key=e.id
          column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0 display="flex" flex-direction="column" box-sizing="border-box" testId="route"
            column flex=1
              button press=toggleCustom testId="toggle-custom" height=40
                text "Custom"
              button press=toggleCover testId="toggle-cover" height=40
                text "Cover"
            box height=20 testId="foot"
      row role="tablist" appearance=(custom ? "none" : "auto") testId="tabs" height=40
        button role="tab" aria-controls="panel-home" aria-selected="true" testId="tab-item" height=40
          text "Home"
"#;
    let (mut p, _) = barred(source);
    p.host.project_bars();
    let _ = p.after_commit();

    let tabs_id = id_of(&p, "tabs");
    let cover_of = |p: &Presenter<Nothing>| {
        let slot = p.host().kernel().node(tabs_id).unwrap().key.index;
        p.host().kernel().arena().cover(slot)
    };
    assert_eq!(cover_of(&p), Some(HostCover::Whole));

    // Toggle platform tablist -> custom tablist (`appearance="none"`).
    tap(&mut p, "toggle-custom").unwrap();
    assert_eq!(
        cover_of(&p),
        Some(HostCover::Edges([0., 0., 24., 0.])),
        "post-layout refresh computes bottom 24 dp cover rather than pre-layout top 52 dp"
    );
    let tabs = p.rect_of(tabs_id).unwrap();
    let foot = p.rect_of(id_of(&p, "foot")).unwrap();
    assert_eq!(tabs.3, 64.);
    assert_eq!(update_of(&p, "route").band, Some([52., 0., 0., 0.]));
    assert_eq!(foot.1 + foot.3, tabs.1);

    // Growing the window moves the tablist down; post-layout refresh keeps its 24 dp bottom cover.
    assert_eq!(
        p.set_window(Window {
            size: (412., 1024.),
            ..PHONE
        }),
        None
    );
    assert_eq!(cover_of(&p), Some(HostCover::Edges([0., 0., 24., 0.])));
    let tabs = p.rect_of(tabs_id).unwrap();
    let foot = p.rect_of(id_of(&p, "foot")).unwrap();
    assert_eq!((tabs.1, tabs.3), (960., 64.));
    assert_eq!(update_of(&p, "route").band, Some([52., 0., 0., 0.]));
    assert_eq!(foot.1 + foot.3, tabs.1);

    // Toggle `viewport-fit="cover"` (`whole_auto` off): custom tablist cover drops, route still clips.
    tap(&mut p, "toggle-cover").unwrap();
    assert_eq!(p.fit_window(), None);
    assert_eq!(cover_of(&p), None);
    let tabs = p.rect_of(tabs_id).unwrap();
    let foot = p.rect_of(id_of(&p, "foot")).unwrap();
    assert_eq!(tabs.3, 40.);
    assert_eq!(update_of(&p, "route").band, Some([52., 0., 0., 0.]));
    assert_eq!(foot.1 + foot.3, tabs.1);

    // Toggle back to auto + platform tablist: `HostCover::Whole` returns.
    tap(&mut p, "toggle-cover").unwrap();
    assert_eq!(p.fit_window(), None);
    tap(&mut p, "toggle-custom").unwrap();
    assert_eq!(cover_of(&p), Some(HostCover::Whole));
}

/// Out-of-flow (`position="absolute"`) parents without opposing insets and intrinsic-keyword
/// parents (`fit-content`) are indefinite on their shrink-to-fit axes and restore cleanly rather
/// than crushing the route's block to zero.
#[test]
fn absolute_and_keyword_auto_parents_restore_both_axes() {
    for main_layout in ["", r#"display="flex" flex-direction="row""#] {
        let source = format!(
            r#"component App
  view
    main navigationKey="home" navigationBack="back" width="100%" height="100%" {main_layout}
      box role="tabpanel" id="panel-home" position="absolute" top=0 left=0
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#
        );
        let p = boot_owner(&source, (412., 840.), None);
        let b = p
            .host()
            .kernel()
            .owner_block(id_of(&p, "route"))
            .expect("out-of-flow auto parent restores both axes");
        assert_eq!(
            (b.x, b.y, b.width, b.height),
            (0., 0., 412., 840.),
            "main_layout={main_layout:?}"
        );
    }

    let keyword = r#"component App
  view
    main navigationKey="home" navigationBack="back" width="fit-content" height="fit-content"
      column navigationKey="home" testId="route"
        box width=120 height=40
"#;
    let p = boot_owner(keyword, (412., 840.), None);
    let b = p
        .host()
        .kernel()
        .owner_block(id_of(&p, "route"))
        .expect("fit-content parent restores both axes");
    assert_eq!((b.width, b.height), (412., 840.));
}

/// Refreshing an authored custom tablist's cover on a commit keeps `presence.unauthored == false`,
/// so authored `-exact-layout-transition` animations started by that commit run instead of snapping.
#[test]
fn custom_tablist_toggle_preserves_authored_layout_transition() {
    let source = r#"routes home
  index "/"

component App
  state custom = false
  action toggleCustom
    custom = !custom
  action back
    home = back(home)
  view
    main navigationKey=`${top(home).id}` navigationBack="back" viewport-fit="auto" display="flex" flex-direction="column" width="100%" height="100%"
      box role="tabpanel" id="panel-home" flex=1 position="relative"
        for e in stack(home) key=e.id
          column navigationKey=`${e.id}` navigationBar="none" position="absolute" inset=0 display="flex" flex-direction="column" box-sizing="border-box" testId="route"
            button press=toggleCustom testId="toggle-custom" height=40
              text "Custom"
            box width=100 height=(custom ? 120 : 40) -exact-layout-transition="1s linear" testId="moving"
      row role="tablist" appearance=(custom ? "none" : "auto") testId="tabs" height=40
        button role="tab" aria-controls="panel-home" aria-selected="true" height=40
          text "Home"
"#;
    let (mut p, _) = barred(source);
    p.host.project_bars();
    let _ = p.after_commit();
    assert!(!p.host.motion());

    tap(&mut p, "toggle-custom").unwrap();
    let tabs_id = id_of(&p, "tabs");
    let slot = p.host().kernel().node(tabs_id).unwrap().key.index;
    assert_eq!(
        p.host().kernel().arena().cover(slot),
        Some(HostCover::Edges([0., 0., 24., 0.]))
    );
    assert!(
        p.host.motion(),
        "authored layout transition must remain active rather than snapping via layout_unauthored"
    );
}

/// A newly-mounted in-flow route inside a definite single-child parent does not trigger
/// pre-placement, so `sync_owners` lays it out once instead of twice.
#[test]
fn definite_single_route_parent_does_not_double_layout_in_sync_owners() {
    let source = r#"component App
  view
    main navigationKey="home" navigationBack="back" width="100%" height="100%"
      column navigationKey="home" testId="route"
        box height=40
"#;
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        Nothing,
        (412., 840.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    let route = id_of(&p, "route");
    // Reset its block as if newly mounted so we measure `sync_owners` laying it out once.
    p.host
        .runner_mut()
        .kernel_mut()
        .set_host_block(route, None)
        .unwrap();
    p.host.layout().unwrap();
    let before = p.host.layout_calls;
    assert!(p.sync_owners());
    assert_eq!(
        p.host.layout_calls - before,
        1,
        "definite single-route parent should lay out once in sync_owners"
    );
    let b = p.host().kernel().owner_block(route).unwrap();
    assert_eq!((b.width, b.height), (412., 840.));
}

/// `position="absolute" inset=0` inside an all-static auto-height `main` and
/// `position="fixed" inset=0` inside a transformed auto-height `main` both resolve against `main`
/// in `exact_kernel`, so `axis_indefinite` classifies them as indefinite and restores their height.
#[test]
fn absolute_inset_static_parent_and_fixed_inset_transformed_parent_restore() {
    let abs_static = r#"component App
  view
    main navigationKey="home" navigationBack="back" width="100%"
      box role="tabpanel" id="panel-home" position="absolute" inset=0
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#;
    let p = boot_owner(abs_static, (412., 840.), None);
    let b = p
        .host()
        .kernel()
        .owner_block(id_of(&p, "route"))
        .expect("absolute inset=0 under static auto-height main restores height");
    assert_eq!((b.width, b.height), (412., 840.));

    let fixed_cb = r#"component App
  view
    main navigationKey="home" navigationBack="back" width="100%" translate="0px 0px"
      box role="tabpanel" id="panel-home" position="fixed" inset=0
        column navigationKey="home" testId="route"
          box height=40
      row role="tablist" appearance="none" height=0
        button role="tab" aria-controls="panel-home" aria-selected="true"
          text "Home"
"#;
    let p = boot_owner(fixed_cb, (412., 840.), None);
    let b = p
        .host()
        .kernel()
        .owner_block(id_of(&p, "route"))
        .expect("fixed inset=0 under fixed-CB auto-height main restores height");
    assert_eq!((b.width, b.height), (412., 840.));
}

/// A commit that simultaneously grows an open `fit-content` sheet's content and mounts a new
/// in-flow page route under an auto-height parent must still advance `stage.passes` so the open
/// fitted sheet refits instead of staying stuck at its pre-commit height.
#[test]
fn open_fitted_sheet_refits_when_commit_also_mounts_in_flow_page_route() {
    let source = r#"routes nav
  home "/"
  fitted "/fitted"

component App
  state tall = false
  action openFitted
    nav = push(nav, "/fitted")
  action growBoth
    tall = true
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" viewport-fit="cover" width="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          if !tall
            column navigationKey=`${e.id}` height=60
              button press=openFitted testId="open" height=40
                text "Open"
          else
            column navigationKey=`${e.id}` height=80
              box height=40
        if e.name == "fitted"
          column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="fit-content" testId="route-fitted" position="absolute" inset=0
            button press=growBoth testId="grow" height=40 flex-shrink=0
              text "Grow"
            column testId="fitted-body" flex-shrink=0 height=(tall ? 400 : 200)
"#;
    let (mut p, _) = barred(source);
    p.host.project_bars();
    let _ = p.after_commit();
    p.frame();

    tap(&mut p, "open").unwrap();
    let rest = p.stage_settles_at().unwrap() - p.host().now();
    let at = p.host().now() + rest;
    p.tick(at);
    p.frame();
    let (_, (_, short, _, _)) = p.top_sheet().expect("fitted sheet is open");

    tap(&mut p, "grow").unwrap();
    p.frame();
    let at = p.host().now() + 1000.0;
    p.tick(at);
    p.frame();
    let (_, (_, tall_top, _, _)) = p.top_sheet().expect("fitted sheet remains open");
    assert!(
        ((short - tall_top) - 200.0).abs() < 1.0,
        "fitted sheet must grow by 200 dp even when commit also mounts an in-flow page route: short={short}, tall_top={tall_top}"
    );
    let fitted_h = p
        .host()
        .kernel()
        .node(id_of(&p, "route-fitted"))
        .unwrap()
        .frame
        .height;
    assert!(
        (fitted_h - 440.0).abs() < 1.0,
        "fitted sheet route height should be 440 dp, got {fitted_h}"
    );
}

#[test]
fn session_update_publishes_window_map_keyboard_and_fitted_margins_and_desktop_resize_updates_owners(
) {
    // Outside-owner session facts receive page-origin `window_map`, fitted `margins`, and keyboard
    let fitted = r#"shape Rect
  x: number
  y: number
  width: number
  height: number
shape G
  available: bool
  frame: option<Rect>
component App
  resource g = exactGeometry("probe", "window") as shape G
  derive gx = match g.frame { case some(f) => f.x, case none => -1 }
  derive gy = match g.frame { case some(f) => f.y, case none => -1 }
  view
    column width="100%" height="100%" interactive-widget="overlays-content"
      box id="probe" testId="probe" width="100%" height="100%" -exact-safe-area-reach="top bottom"
"#;
    let mut p = boot_owner(fitted, (412., 916.), Some(PHONE));
    let _ = p.frame();
    // Fitted page starts below status bar (52 dp) and publishes fitted session margins via reach
    let probe_key = p.host().kernel().node(id_of(&p, "probe")).unwrap().key;
    assert_eq!(
        p.host().kernel().box_reach(probe_key),
        Some([52.0, 0.0, 24.0, 0.0])
    );
    assert_eq!(
        p.host().runner().derive("gx"),
        Some(&exact_plan::Value::Number(0.0))
    );
    assert_eq!(
        p.host().runner().derive("gy"),
        Some(&exact_plan::Value::Number(52.0))
    );
    assert_eq!(
        p.set_window(Window {
            keyboard: [0.0, 0.0, 300.0, 0.0],
            ..PHONE
        }),
        None
    );
    let _ = p.frame();
    let kb = p
        .host()
        .kernel()
        .keyboard_facts(id_of(&p, "probe"))
        .unwrap();
    assert!(kb.docked && kb.occupancy[3] > 200.0, "{kb:?}");

    // Desktop live resize (no Android `Window`) updates route owner bounds, window map, and layout
    let desktop = r#"routes nav
  home "/"
component App
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` testId="route" position="absolute" inset=0
          box testId="fill" width="100%" height="100%"
"#;
    let mut d = boot_owner(desktop, (640., 480.), None);
    let _ = d.frame();
    let before = update_of(&d, "route");
    assert_eq!(before.bounds, Some((640., 480.)));
    assert_eq!(
        before.window_map,
        Some(exact_kernel::WindowMap([1., 0., 0., 1., 0., 0.]))
    );
    assert_eq!(d.resize(900., 620.), None);
    let _ = d.frame();
    let after = update_of(&d, "route");
    assert_eq!(after.bounds, Some((900., 620.)));
    assert_eq!(d.rect_of(id_of(&d, "fill")), Some((0., 0., 900., 620.)));
}

#[test]
fn reveal_witness_tracks_layouts_sibling_occlusion_and_pinned_bar_clearance() {
    // 1. Safe-area layout bump at unchanged epoch/viewport/scale invalidates display-frame witness
    // 2. Opaque later-painted sibling over the caret causes `editing_visible_x` to return false
    let witness_src = r##"component App
  state covered = false
  action cover
    covered = true
  view
    column width="100%" height="100%" viewport-fit="cover"
      button press=cover testId="cover-btn" height=20
        text "Cover"
      scroll testId="sc" width=240 height=200
        box position="relative" width=500 height=200
          input id="f" testId="f" value="abcdef" position="absolute" left=10 top=10 width=140 height=36
          if covered
            box testId="cover" position="absolute" left=0 top=0 width=200 height=60 background-color="#222222"
"##;
    let mut p = boot_owner(witness_src, (412., 916.), Some(PHONE));
    p.presents_pictures(true);
    let field = id_of(&p, "f");
    let _ = p.set_focus(Some(field), 0.0);
    let f = p.display_frame().unwrap();
    assert!(p.display_complete(&f));
    let l0 = p.host().kernel().layouts();
    assert!(p.display.is_current(
        p.host().kernel().epoch(),
        l0,
        p.host.presented_generation,
        p.viewport,
        p.brush.scale,
        p.brush.grid().is_some(),
    ));
    assert!(!p.display.is_current(
        p.host().kernel().epoch(),
        l0 + 1,
        p.host.presented_generation,
        p.viewport,
        p.brush.scale,
        p.brush.grid().is_some(),
    ));
    assert!(
        p.editing_visible_x(field),
        "uncovered caret on current picture is visible"
    );
    let receipt = p.host.runner_mut().act("cover", vec![]).unwrap();
    let at_ms = p.host.now();
    assert_eq!(
        p.host
            .commit(&[exact_runner::Timed { at_ms, receipt }], None),
        None
    );
    assert_eq!(p.after_commit(), None);
    let _ = id_of(&p, "cover");
    let _ = p.set_focus(Some(field), 10.0);
    let f = p.display_frame().unwrap();
    assert!(p.display_complete(&f));
    assert!(
        !p.editing_visible_x(field),
        "opaque later-painted sibling covering caret must force nearest reveal"
    );

    // 3. `keep_in_view` clears bottom pinned scrollport bar depth
    let pinned_src = r##"component App
  view
    box position="relative" width=300 height=200
      scroll testId="sc" width=300 height=200
        column width=300
          box height=150
          input id="low" testId="low" value="hi" width=200 height=36
          box height=200
      box position="absolute" left=0 right=0 bottom=0 height=60 background-color="#333333"
"##;
    let mut q = boot_owner(pinned_src, (300., 200.), None);
    let sc = id_of(&q, "sc");
    let low = id_of(&q, "low");
    let _ = q.frame();
    q.keep_in_view(low, crate::presenter::reveal::Cause::FocusMove);
    // Input bottom at y=186 lies inside the 200px port, but under the 60px bottom bar (clear bottom = 140)
    assert!(
        q.scroll_of(sc).1 >= 45.0,
        "keep_in_view must clear bottom pinned bar: scroll={:?}",
        q.scroll_of(sc)
    );
}

#[test]
fn navigation_sizing_fitted_runs_fitted_sheet_transaction() {
    let source = r##"component App
  state open = true
  action close
    open = false
  view
    main navigationKey=(open ? "sheet" : "home") navigationBack="close" width="100%" height="100%" viewport-fit="cover"
      column navigationKey="home" width="100%" height="100%"
        text "Home"
      column navigationKey="sheet" navigationPresentation="modal" navigationSizing="fitted" navigationGrabber="hidden" testId="sheet"
        box height=180 background-color="#eeeeee"
"##;
    let mut p = crate::presenter::stage::tests::phone_source(source);
    let rest = p.stage_settles_at().unwrap_or(0.0);
    p.tick(rest);
    let _ = p.frame();
    let (_, (_, top, _, height)) = p.top_sheet().expect("fitted sheet is staged");
    // Sheet height is content (180) + bottom foot (24), well short of the full screen (916 - 52)
    assert!(
        (height - 204.0).abs() < 2.0 && top > 650.0,
        "expected fitted sheet height ~204, got top={top} height={height}"
    );
}

/// A route that reaches under its top bar (`-exact-safe-area-ignore="container top"`) leaves its scroller there, inset by
/// the bar's room, so its picture places the content at the claim's displacement of the CSS offset (LLP 1123 D14).
/// Turning the phone wraps the cards two to a row, and scroll anchoring corrects the offset. The picture that paints the
/// correction acknowledges it, so the presenter's offset is the one shown: the reveal of a button below the fold scrolls
/// down to it, and the tap lands on it (#3817).
#[test]
fn a_claimed_scrollers_anchored_offset_is_acknowledged_after_a_turn() {
    let source = r#"routes nav
  home "/"
component App
  state said = "nothing"
  action release
    said = "released"
  action back
    nav = back(nav)
  view
    main viewport-fit="cover" navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` -exact-safe-area-ignore="container top" position="absolute" inset=0
          header
            text "Window" role="heading" aria-level=1
          scroll testId="port" flex=1 min-height=0
            column padding=22 padding-top="calc(22px + var(--exact-safe-area-inset-top))"
              row flex-wrap="wrap" gap=18
                column flex="1 1 340px" height=500
                column flex="1 1 340px" height=500
                column flex="1 1 340px" height=500
                button press=release testId="unlock" flex="1 1 340px" height=48
                  text "Remove the request"
      text said testId="said"
"#;
    let (mut p, _) = barred(source);
    let present = |p: &mut Presenter<Nothing>| {
        let frame = p.display_frame().expect("a picture");
        assert!(p.display_complete(&frame));
    };
    present(&mut p);
    let (port, unlock) = (id_of(&p, "port"), id_of(&p, "unlock"));
    // The painted offset (the claim's displacement) and the CSS offset of the last picture.
    let shown = |p: &mut Presenter<Nothing>| {
        let b = p.box_of(port).expect("the scroller is painted");
        let claim = *b.claim.expect("the scroller is claimed");
        assert!(
            claim.insets[0] > claim.reach[0],
            "inset past its reach: {claim:?}"
        );
        (b.scroll.unwrap().1, claim.offset(b.scroll.unwrap()).1)
    };
    assert_eq!(p.scroll_to(port, (0., 734.)), Some((0., 734.)));
    present(&mut p);
    assert_eq!(shown(&mut p).1, 734.);
    let turned = Window {
        size: (916., 412.),
        bars: [24., 0., 24., 0.],
        ..PHONE
    };
    assert_eq!(p.set_window(turned), None);
    present(&mut p);
    let (painted, offset) = shown(&mut p);
    assert!(offset < 734., "anchoring corrected the offset: {offset}");
    assert_eq!(
        p.scroll_of(port).1,
        offset,
        "the picture painted at {painted} acknowledges it"
    );
    let below = p.rect_of(unlock).unwrap();
    assert!(below.1 >= p.viewport.1, "below the fold: {below:?}");
    p.reveal(unlock).unwrap();
    present(&mut p);
    assert!(
        p.scroll_of(port).1 > offset,
        "the reveal scrolls down to it"
    );
    tap(&mut p, "unlock").unwrap();
    assert_eq!(text(&p, "said"), "released");
}
