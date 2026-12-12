use super::*;

const MINI_PLAYER_APP: &str = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  state playing = true
  state paused = false
  state banner = false
  action pick(name: string)
    nav = select(nav, name)
  action togglePlay
    paused = !paused
  action togglePlaying
    playing = !playing
  action toggleBanner
    banner = !banner
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column" testId=`route-${t.name}`
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
                scroll flex=1 min-height=0 testId=`scroll-${t.name}`
                  button press=togglePlaying testId=`toggle-playing-${t.name}`
                    text "Toggle mini"
                  button press=toggleBanner testId=`toggle-banner-${t.name}`
                    text "Toggle banner"
      if banner
        row height=40 testId="extra-banner"
          text "Offline"
      if playing
        row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
          text "Song title" flex=1
          button press=togglePlay testId="toggle-play"
            text (paused ? "Play" : "Pause")
      row role="tablist" navigationTabAccessory=(playing ? "now-playing" : "") testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name) testId=`tab-${t.name}`
            text (t.name == "library" ? "Library" : "Search")
"#;

fn cover_of(p: &Presenter<Nothing>, name: &str) -> Option<HostCover> {
    let view = id(p, name);
    let arena = p.host().kernel().arena();
    arena.slot_of(view).and_then(|slot| arena.cover(slot))
}

#[test]
fn tab_accessory_rests_on_navigation_bar_and_takes_pointer_input() {
    let (mut p, _) = barred(MINI_PLAYER_APP);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];

    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, bar_top) && near(mini.3, 56.0),
        "mini-player should rest flush on bar_top={bar_top} with height 56, got {mini:?}"
    );
    let scroller = p.rect_of(id(&p, "scroll-library")).expect("scroller box");
    assert!(
        near(scroller.1 + scroller.3, mini.1),
        "scroller should end cleanly at mini-player top ({}), got {scroller:?}",
        mini.1
    );

    p.frame();
    let play_btn = p.rect_of(id(&p, "toggle-play")).expect("play button box");
    let (px, py) = (play_btn.0 + play_btn.2 / 2.0, play_btn.1 + play_btn.3 / 2.0);
    let t = p.host().now();
    p.pointer_down(px, py, t).unwrap();
    p.pointer_up(px, py, t + 20.).unwrap();
    p.run_commands(|| Nothing);
    assert_eq!(text(&p, "toggle-play"), "Play");
}

#[test]
fn tab_switch_and_keyboard_preserve_and_collapse_accessory_room() {
    let (mut p, _) = barred(MINI_PLAYER_APP);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];

    touch(&mut p, BOTTOM, Some("tab-search"));
    p.tick(p.host().now() + 1000.0);
    let mini_on_search = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini_on_search.1 + mini_on_search.3, bar_top),
        "mini-player stays flush on bar after tab switch (bar_top={bar_top}), got {mini_on_search:?}"
    );
    let search_scroller = p.rect_of(id(&p, "scroll-search")).expect("search scroller");
    assert!(
        near(search_scroller.1 + search_scroller.3, mini_on_search.1),
        "search scroller ends at mini-player top ({}), got {search_scroller:?}",
        mini_on_search.1
    );

    let mut kb_window = WINDOW;
    kb_window.keyboard = [0.0, 0.0, 320.0, 0.0];
    assert_eq!(p.set_window(kb_window), None);
    let mini_on_kb = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini_on_kb.1 + mini_on_kb.3, 596.0),
        "with keyboard up, mini-player rests at keyboard top (596), got {mini_on_kb:?}"
    );
    assert_eq!(p.set_window(WINDOW), None);
    let mini_restored = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini_restored.1 + mini_restored.3, bar_top),
        "after keyboard closes, mini-player returns to bar_top ({bar_top}), got {mini_restored:?}"
    );
}

#[test]
fn plain_rows_and_removal_restore_whole_cover_and_full_route_height() {
    let (mut p, _) = barred(MINI_PLAYER_APP);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];

    tap(&mut p, "toggle-playing-library").unwrap();
    tap(&mut p, "toggle-banner-library").unwrap();
    let banner = p.rect_of(id(&p, "extra-banner")).expect("banner box");
    assert!(
        near(banner.1 + banner.3, bar_top),
        "plain row above tablist should rest on bar_top={bar_top}, got {banner:?}"
    );

    tap(&mut p, "toggle-banner-library").unwrap();
    assert_eq!(
        cover_of(&p, "tabs"),
        Some(HostCover::Whole),
        "tablist reverts to Whole once no visible rows sit above it"
    );
    let block = p
        .host()
        .kernel()
        .host_block_size(id(&p, "route-library"))
        .expect("route owner block");
    assert!(
        near(block.1, WINDOW.size.1),
        "route owner block restores full viewport height ({}), got {block:?}",
        WINDOW.size.1
    );
    let scroller_after = p.rect_of(id(&p, "scroll-library")).expect("scroller box");
    assert!(
        near(scroller_after.1 + scroller_after.3, bar_top),
        "without accessory/rows, scroller ends cleanly at bar_top ({bar_top}), got {scroller_after:?}"
    );
}

#[test]
fn short_and_auto_height_roots_do_not_steal_navigation_bar_room() {
    for (root_style, expected_bottom) in [(r#"width="100%" height=640"#, 640.0), ("", 56.0)] {
        let source = format!(
            r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" display="flex" flex-direction="column" {root_style}
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${{t.name}}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${{e.id}}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${{t.name}}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#
        );
        let (mut p, _) = barred(&source);
        let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
        assert!(
            near(mini.1 + mini.3, expected_bottom),
            "root_style={root_style:?} expected bottom {expected_bottom}, got {mini:?}"
        );
        assert_eq!(cover_of(&p, "tabs"), Some(HostCover::Whole));
    }
}

#[test]
fn rotation_and_padding_growth_release_room_back_to_whole() {
    for (main_extra, tablist_extra) in [(r#"gap=12"#, ""), ("", r#"margin-top=12"#)] {
        let source = format!(
            r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" display="flex" flex-direction="column" width="100%" height=640 {main_extra}
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${{t.name}}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${{e.id}}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs" {tablist_extra}
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${{t.name}}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#
        );
        let (mut p, _) = barred(&source);
        let landscape = Window {
            size: (916.0, 680.0),
            ..WINDOW
        };
        assert_eq!(p.set_window(landscape), None);
        let land_bar_top = p.bars().1.expect("navigation bar shows").frame[1];
        let land_mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
        assert!(
            near(land_mini.1 + land_mini.3, land_bar_top),
            "in landscape, mini-player clears bar_top={land_bar_top}, got {land_mini:?}"
        );

        assert_eq!(p.set_window(WINDOW), None);
        assert_eq!(
            cover_of(&p, "tabs"),
            Some(HostCover::Whole),
            "returning to portrait releases Room back to Whole for main={main_extra:?} tablist={tablist_extra:?}"
        );
        let port_mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
        assert!(
            near(port_mini.1 + port_mini.3, 640.0),
            "short root keeps full 640 bottom after rotation, got {port_mini:?}"
        );
    }

    let pad_source = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  state deepPad = false
  action pick(name: string)
    nav = select(nav, name)
  action growPad
    deepPad = true
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%" box-sizing="border-box" gap=12 padding-bottom=(deepPad ? 120 : 24)
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
                button press=growPad testId=`grow-${t.name}`
                  text "Grow"
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(pad_source);
    tap(&mut p, "grow-library").unwrap();
    assert_eq!(cover_of(&p, "tabs"), Some(HostCover::Whole));
    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, WINDOW.size.1 - 120.0),
        "padding-bottom=120 releases Room to Whole without stealing gap, got {mini:?}"
    );
}

#[test]
fn gap_larger_than_overlap_stays_stable_across_commits() {
    for (root_style, gap) in [(r#"height="100%""#, 120), ("height=812.25", 12)] {
        let source = format!(
            r#"routes nav
  tab library "/"
  tab search "/search"

component App
  state count = 0
  action pick(name: string)
    nav = select(nav, name)
  action bump
    count = count + 1
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" display="flex" flex-direction="column" width="100%" {root_style} gap={gap}
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${{t.name}}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${{e.id}}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
                button press=bump testId=`bump-${{t.name}}`
                  text `${{count}}`
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${{t.name}}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#
        );
        let (mut p, _) = barred(&source);
        let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
        let initial_cover = cover_of(&p, "tabs");
        let initial_mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
        assert!(
            initial_mini.1 + initial_mini.3 <= bar_top + 0.01,
            "root={root_style} gap={gap} clears bar_top={bar_top}, got {initial_mini:?}"
        );
        for step in 0..4 {
            tap(&mut p, "bump-library").unwrap();
            assert_eq!(
                cover_of(&p, "tabs"),
                initial_cover,
                "cover must stay stable on commit {step} (root={root_style}, gap={gap})"
            );
            let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
            assert!(
                near(mini.1 + mini.3, initial_mini.1 + initial_mini.3),
                "mini bottom must stay stable on commit {step}, got {mini:?} vs {initial_mini:?}"
            );
        }
    }
}

#[test]
fn ancestor_transforms_clips_singular_scales_and_containing_blocks() {
    let parent_translated = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height=800 translate="0 32px"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(parent_translated);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, bar_top),
        "parent-translated accessory clears bar_top={bar_top}, got {mini:?}"
    );

    let singular = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-${t.name}`
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" height=56 scale=0 testId="mini-player"
        text "Song title"
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (p, _) = barred(singular);
    assert_eq!(cover_of(&p, "tabs"), Some(HostCover::Whole));

    let fixed_in_transformed_row = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" visibility="hidden" height=48 translate="0 0" testId="mini-player"
        box visibility="visible" position="fixed" bottom=0 width=100 height=48 testId="fixed-child"
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(fixed_in_transformed_row);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    let fixed_child = p.rect_of(id(&p, "fixed-child")).expect("fixed child box");
    assert!(
        near(fixed_child.1 + fixed_child.3, bar_top),
        "fixed descendant anchored to transformed row rests on bar_top={bar_top}, got {fixed_child:?}"
    );

    let out_of_subtree_abs_and_dialog = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%" position="relative"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-${t.name}`
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      column flex-shrink=0
        box position="absolute" bottom=0 width=100 height=48 background-color="red"
      dialog id="confirm"
        text "Confirm"
      row role="tablist" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (p, _) = barred(out_of_subtree_abs_and_dialog);
    assert_eq!(cover_of(&p, "tabs"), Some(HostCover::Whole));
}

#[test]
fn transformed_accessory_clears_navigation_bar() {
    let source = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height=800
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" display="flex" align-items="center" height=56 translate="0 32px" testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(source);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, bar_top),
        "translated accessory clears bar_top={bar_top}, got {mini:?}"
    );
}

#[test]
fn clipped_zero_width_fixed_and_metadata_siblings_keep_full_bleed_routes() {
    let cases = [
        (r#"column testId="slot" flex-shrink=0"#, WINDOW.size.1),
        (
            r#"row visibility="hidden" height=0 testId="slot""#,
            WINDOW.size.1,
        ),
        (r#"head title="Library""#, WINDOW.size.1),
        (
            r#"box -exact-safe-area-bar="bottom" height=48 testId="slot""#,
            WINDOW.size.1 - 48.0,
        ),
        (
            "row width=0 height=56 overflow=\"hidden\" testId=\"slot\"\n        box width=100 height=56 background-color=\"red\"",
            WINDOW.size.1 - 56.0,
        ),
        (
            "scroll height=0 testId=\"slot\"\n        box width=100 height=100 background-color=\"red\"",
            WINDOW.size.1,
        ),
        (
            "box height=0 clip-path=\"inset(0)\" testId=\"slot\"\n        box width=100 height=56 background-color=\"red\"",
            WINDOW.size.1,
        ),
        (
            "column testId=\"slot\" flex-shrink=0\n        box position=\"fixed\" bottom=0 width=100 height=48 background-color=\"red\"",
            WINDOW.size.1,
        ),
    ];
    for (sibling, expected_height) in cases {
        let source = format!(
            r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${{t.name}}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${{e.id}}` position="absolute" inset=0 testId=`route-${{t.name}}`
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      {sibling}
      row role="tablist" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${{t.name}}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#
        );
        let (p, _) = barred(&source);
        assert_eq!(
            cover_of(&p, "tabs"),
            Some(HostCover::Whole),
            "sibling {sibling:?} must not reserve tab-bar room"
        );
        let block = p
            .host()
            .kernel()
            .host_block_size(id(&p, "route-library"))
            .expect("route owner block");
        assert!(
            near(block.1, expected_height),
            "sibling {sibling:?} must keep route height {expected_height}, got {block:?}",
        );
    }

    let clipped_tall_child = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height=680
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 testId=`route-${t.name}`
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row visibility="hidden" height=40 overflow="hidden" testId="clipped-wrap"
        box visibility="visible" width=100 height=200 background-color="red"
      row role="tablist" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (p, _) = barred(clipped_tall_child);
    assert_eq!(cover_of(&p, "tabs"), Some(HostCover::Whole));
    let block = p
        .host()
        .kernel()
        .host_block_size(id(&p, "route-library"))
        .expect("route owner block");
    assert!(
        near(block.1, 640.0),
        "clipped tall descendant must not reserve room past ancestor clip, got {block:?}"
    );
}

#[test]
fn visible_safe_area_bar_inside_hidden_row_rests_on_navigation_bar() {
    let source = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row visibility="hidden" height=56
        box visibility="visible" -exact-safe-area-bar="bottom" width="100%" height=48 testId="inner-bar"
      row role="tablist" testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(source);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    let inner = p.rect_of(id(&p, "inner-bar")).expect("inner bar box");
    assert!(
        inner.1 + inner.3 <= bar_top + 0.5,
        "visible bar inside hidden row should clear bar_top={bar_top}, got {inner:?}"
    );
}

#[test]
fn existing_bottom_spacing_converges_flush_on_the_navigation_bar() {
    let cases = [
        (r#"gap=12"#, ""),
        ("", r#"margin-top=12"#),
        (r#"box-sizing="border-box" padding-bottom=24"#, ""),
    ];
    for (main_extra, tablist_extra) in cases {
        let source = format!(
            r#"routes nav
  tab library "/"
  tab search "/search"

component App
  action pick(name: string)
    nav = select(nav, name)
  view
    main navigationKey=`${{top(nav).id}}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%" {main_extra}
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${{t.name}}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${{e.id}}` position="absolute" inset=0
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
      row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
        text "Song title" flex=1
      row role="tablist" navigationTabAccessory="now-playing" testId="tabs" {tablist_extra}
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${{t.name}}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#
        );
        let (mut p, _) = barred(&source);
        let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
        let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
        assert!(
            near(mini.1 + mini.3, bar_top),
            "main={main_extra:?} tablist={tablist_extra:?} expected bottom {bar_top}, got {mini:?}"
        );
    }
}

#[test]
fn dynamically_mounting_an_accessory_resets_observed_max_band() {
    let source = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  state playing = false
  action pick(name: string)
    nav = select(nav, name)
  action start
    playing = true
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
                column flex=1 min-height=0
                  button press=start testId=`start-${t.name}`
                    text "Start"
                box height=40 -exact-safe-area-track="observed-max" padding-bottom="var(--exact-safe-area-inset-bottom)" testId=`tracked-${t.name}`
      if playing
        row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
          text "Song title" flex=1
      row role="tablist" navigationTabAccessory=(playing ? "now-playing" : "") testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(source);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    let before = p.rect_of(id(&p, "tracked-library")).expect("tracked box");
    assert!(
        near(before.3, 40.0),
        "tracked height before mount: {before:?}"
    );

    tap(&mut p, "start-library").unwrap();
    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, bar_top),
        "mini rests on bar: {mini:?}"
    );
    let after = p.rect_of(id(&p, "tracked-library")).expect("tracked box");
    assert!(
        near(after.3, 40.0) && near(after.1 + after.3, mini.1),
        "observed-max resets on accessory mount with no phantom bottom gap: {after:?} vs mini {mini:?}"
    );
}

#[test]
fn zero_safe_area_window_still_places_accessory_above_navigation_bar() {
    let source = r#"routes nav
  tab library "/"
  tab search "/search"

component App
  state playing = false
  action pick(name: string)
    nav = select(nav, name)
  action start
    playing = true
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" display="flex" flex-direction="column" width="100%" height="100%"
      column flex=1 min-height=0 position="relative"
        for t in nav.tabs key=t.name
          column role="tabpanel" id=`panel-${t.name}` position="absolute" inset=0
            for e in t.stack key=e.id
              column navigationKey=`${e.id}` position="absolute" inset=0 display="flex" flex-direction="column"
                header
                  text (t.name == "library" ? "Library" : "Search") role="heading" aria-level=1
                button press=start testId=`start-${t.name}`
                  text "Start"
      if playing
        row id="now-playing" display="flex" align-items="center" height=56 testId="mini-player"
          text "Song title" flex=1
      row role="tablist" navigationTabAccessory=(playing ? "now-playing" : "") testId="tabs"
        for t in nav.tabs key=t.name
          button role="tab" aria-controls=`panel-${t.name}` aria-selected=(nav.tab == t.name) press=pick(t.name)
            text (t.name == "library" ? "Library" : "Search")
"#;
    let (mut p, _) = barred(source);
    let zero_safe = Window {
        bars: [0.0; 4],
        ..WINDOW
    };
    assert_eq!(p.set_window(zero_safe), None);
    let bar_top = p.bars().1.expect("navigation bar shows").frame[1];
    tap(&mut p, "start-library").unwrap();
    let mini = p.rect_of(id(&p, "mini-player")).expect("mini-player box");
    assert!(
        near(mini.1 + mini.3, bar_top),
        "zero-safe window converges mini-player flush on bar_top ({bar_top}), got {mini:?}"
    );
}
