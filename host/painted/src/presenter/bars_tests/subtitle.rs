use super::*;
use crate::canvas::{stream, Recorder, CLIP_RRECT, GLYPHS};
use crate::presenter::access::role;
use crate::presenter::bars::look::{top_content_height, Item, Layout};
use crate::presenter::top::look::Role;

const DETAIL_APP: &str = r##"routes nav
  tab home "/"
    detail "/detail"
    sheet "/sheet"
component App
  state sub = "Android 16 · Pixel 7"
  state heading = "Build Details With A Very Long Route Title That Must Truncate"
  action open(url: string)
    nav = push(nav, url)
  action back
    nav = back(nav)
  action clearSub
    sub = ""
  action blankSub
    sub = "   "
  action altSub
    sub = "Android 15 · Pixel 8"
  action restoreSub
    sub = "Android 16 · Pixel 7"
  action share
    sub = sub
  action more
    sub = sub
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for t in nav.tabs key = t.name
        for e in t.stack key = e.id
          if e.name == "home"
            column navigationKey=`${e.id}` testId="route-home" position="absolute" inset=0 display="flex" flex-direction="column"
              header testId="home-header"
                text "Home" role="heading" aria-level=1 testId="home-title"
              column testId="home-body" flex=1
                button press=open("/detail") testId="open-detail" height=40
                  text "Open detail"
          if e.name == "detail"
            column navigationKey=`${e.id}` testId="route-detail" position="absolute" inset=0 display="flex" flex-direction="column"
              header testId="detail-header"
                button id="back" press=back testId="back"
                  image "symbol:back"
                text heading role="heading" testId="detail-title"
                if sub != ""
                  text sub testId="detail-subtitle"
                button press=share aria-label="Share" testId="share"
                  image "symbol:share"
                button press=more aria-label="More" testId="more"
                  image "symbol:more"
              column testId="detail-body" flex=1 background-color="#ffffff"
                button press=clearSub testId="clear-sub" height=40
                  text "Clear"
                button press=blankSub testId="blank-sub" height=40
                  text "Blank"
                button press=altSub testId="alt-sub" height=40
                  text "Alt"
                button press=restoreSub testId="restore-sub" height=40
                  text "Restore"
                button press=open("/sheet") testId="open-sheet" height=40
                  text "Open sheet"
          if e.name == "sheet"
            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet"
"##;

fn device_at(font_scale: f32) -> Device {
    Device {
        night: false,
        font_scale,
        orientation: None,
        screen_reader: exact_runner::ScreenReader::Unknown,
        locale: "en-US".into(),
        rtl: false,
        hour24: false,
        reduced_motion: false,
        bold_text: false,
        high_contrast: false,
        touch: true,
        tv: false,
        touch_slop: 8.0,
        dates: String::new(),
        format_locale: String::new(),
    }
}

fn owner_config(p: &mut Presenter<Nothing>, route: ViewId) -> u64 {
    p.owner_updates()
        .into_iter()
        .find(|(r, _)| *r == route)
        .unwrap()
        .1
        .configuration
        .unwrap()
}

#[test]
fn detail_route_with_subtitle_back_two_actions_and_long_title_truncates_and_aligns() {
    let (mut p, _) = barred(DETAIL_APP);
    // Home stays single-line at 64 dp.
    let home_json = p.bars_json();
    assert_eq!(home_json["top"]["title"], "Home");
    assert!(home_json["top"]["subtitle"].is_null());
    assert!(home_json["top"]["subtitleNode"].is_null());
    assert_eq!(home_json["top"]["frame"]["h"], 52.0 + 64.0);

    tap(&mut p, "open-detail").unwrap();
    let detail = id(&p, "route-detail");
    let title_id = id(&p, "detail-title");
    let sub_id = id(&p, "detail-subtitle");
    let json = p.bars_json();
    assert_eq!(
        json["top"]["title"],
        "Build Details With A Very Long Route Title That Must Truncate"
    );
    assert_eq!(json["top"]["subtitle"], "Android 16 · Pixel 7");
    assert_eq!(json["top"]["subtitleNode"], sub_id);
    assert_eq!(json["top"]["up"], true);
    assert_eq!(json["top"]["targets"].as_array().unwrap().len(), 3);
    assert_eq!(json["top"]["frame"]["h"], 52.0 + 64.0);
    assert_eq!(p.bar_plans().0.unwrap().trailing.len(), 2);

    let share_id = id(&p, "share");
    let (bar, _) = p.bars();
    let bar = bar.unwrap();
    let title_rect = bar.texts.iter().find(|(n, _)| *n == title_id).unwrap().1;
    let sub_rect = bar.texts.iter().find(|(n, _)| *n == sub_id).unwrap().1;
    let up = bar
        .targets
        .iter()
        .find(|t| t.what == What::Up)
        .unwrap()
        .rect;
    let first_trailing = bar
        .targets
        .iter()
        .find(|t| t.what == What::Item(share_id))
        .unwrap()
        .rect;

    // Title and subtitle share the exact start edge after Up (56 dp), truncate before Share,
    // stack with 0 dp gap and center together vertically in the 64 dp bar under status bar 52.
    assert!(
        (title_rect.0 - sub_rect.0).abs() < 0.05,
        "{title_rect:?} vs {sub_rect:?}"
    );
    assert!(
        title_rect.0 >= up.0 + up.2 + 3.9,
        "clears Up: {title_rect:?} vs {up:?}"
    );
    assert!(
        title_rect.0 + title_rect.2 <= first_trailing.0 - 3.9,
        "title truncates before trailing action: {title_rect:?} vs {first_trailing:?}"
    );
    assert!(
        sub_rect.0 + sub_rect.2 <= first_trailing.0 - 3.9,
        "subtitle fits before trailing action: {sub_rect:?} vs {first_trailing:?}"
    );
    assert!(sub_rect.1 >= title_rect.1 + title_rect.3 - 0.5);
    assert!(sub_rect.1 < title_rect.1 + title_rect.3 + 4.0);
    let pair_mid = (title_rect.1 + (sub_rect.1 + sub_rect.3)) / 2.0;
    assert!(
        (pair_mid - (52.0 + 32.0)).abs() < 3.0,
        "pair_mid={pair_mid}"
    );

    // At 1x scale, replacing or toggling the subtitle keeps the 64 dp bar height and owner config stable.
    let config_1x = owner_config(&mut p, detail);
    tap(&mut p, "alt-sub").unwrap();
    assert_eq!(p.bars_json()["top"]["subtitle"], "Android 15 · Pixel 8");
    assert_eq!(owner_config(&mut p, detail), config_1x);

    // Clearing the conditional subtitle restores single-line layout (title re-centers vertically).
    tap(&mut p, "clear-sub").unwrap();
    assert!(p.bars_json()["top"]["subtitle"].is_null());
    assert!(p.bars_json()["top"]["subtitleNode"].is_null());
    assert_eq!(owner_config(&mut p, detail), config_1x);
    let single_rect = p
        .bars()
        .0
        .unwrap()
        .texts
        .iter()
        .find(|(n, _)| *n == title_id)
        .unwrap()
        .1;
    assert!(
        single_rect.1 > title_rect.1,
        "single-line title sits lower (centered alone) than two-line title: single={single_rect:?} two={title_rect:?}"
    );

    // Whitespace-only conditional subtitle also stays single-line.
    tap(&mut p, "blank-sub").unwrap();
    assert!(p.bars_json()["top"]["subtitle"].is_null());
    assert_eq!(p.bars().0.unwrap().texts.len(), 1);
}

#[test]
fn subtitle_accessibility_emits_text_after_heading_and_respects_aria_inert_and_inline_names() {
    let (mut p, _) = barred(DETAIL_APP);
    tap(&mut p, "open-detail").unwrap();
    let sub_id = id(&p, "detail-subtitle");
    let (bar, _) = p.bars();
    let bar = bar.unwrap();
    let frame = bar.frame;
    let sub_rect = bar.texts.iter().find(|(n, _)| *n == sub_id).unwrap().1;

    let (nodes, _, pane_title) = p.access_tree();
    assert_eq!(
        pane_title.1, "Build Details With A Very Long Route Title That Must Truncate",
        "pane title stays the heading alone"
    );
    let bar_roles: Vec<(i32, &str)> = nodes
        .iter()
        .take(5)
        .map(|n| (n.role, n.name.as_str()))
        .collect();
    assert_eq!(
        bar_roles,
        vec![
            (role::UP, ""),
            (
                role::HEADING,
                "Build Details With A Very Long Route Title That Must Truncate"
            ),
            (role::TEXT, "Android 16 · Pixel 7"),
            (role::BUTTON, "Share"),
            (role::BUTTON, "More"),
        ]
    );
    let sub_ax = &nodes[2];
    assert!(
        (sub_ax.rect[0] - (frame[0] + sub_rect.0)).abs() < 0.1
            && (sub_ax.rect[1] - (frame[1] + sub_rect.1)).abs() < 0.1
            && (sub_ax.rect[2] - sub_rect.2).abs() < 0.1
            && (sub_ax.rect[3] - sub_rect.3).abs() < 0.1,
        "ax={:?} bar_sub={sub_rect:?} frame={frame:?}",
        sub_ax.rect
    );

    // `aria-hidden=true` on the subtitle itself or on a subtitle-only wrapper omits the TalkBack node.
    for variant in [
        DETAIL_APP.replace(
            r#"text sub testId="detail-subtitle""#,
            r#"text sub aria-hidden=true testId="detail-subtitle""#,
        ),
        DETAIL_APP.replace(
            "                  text sub testId=\"detail-subtitle\"",
            "                  box aria-hidden=true\n                    text sub testId=\"detail-subtitle\"",
        ),
    ] {
        let (mut p2, _) = barred(&variant);
        tap(&mut p2, "open-detail").unwrap();
        assert_eq!(p2.bars_json()["top"]["subtitle"], "Android 16 · Pixel 7");
        let (nodes2, _, _) = p2.access_tree();
        assert!(
            !nodes2
                .iter()
                .any(|n| n.role == role::TEXT && n.name == "Android 16 · Pixel 7"),
            "aria-hidden subtitle or subtitle-only wrapper must not emit a TalkBack node"
        );
    }

    // `aria-hidden=true` on a shared ancestor wrapping BOTH heading and subtitle stays consistent with heading.
    let shared_hidden_src = DETAIL_APP.replace(
        "                text heading role=\"heading\" testId=\"detail-title\"\n                if sub != \"\"\n                  text sub testId=\"detail-subtitle\"",
        "                column aria-hidden=true\n                  text heading role=\"heading\" testId=\"detail-title\"\n                  if sub != \"\"\n                    text sub testId=\"detail-subtitle\"",
    );
    let (mut p_shared, _) = barred(&shared_hidden_src);
    tap(&mut p_shared, "open-detail").unwrap();
    let (nodes_shared, _, _) = p_shared.access_tree();
    assert!(
        nodes_shared
            .iter()
            .any(|n| n.role == role::TEXT && n.name == "Android 16 · Pixel 7"),
        "shared ancestor with heading does not inconsistently hide only the subtitle"
    );

    // `inert=true` on the subtitle or its wrapper omits the TalkBack node.
    for variant in [
        DETAIL_APP.replace(
            r#"text sub testId="detail-subtitle""#,
            r#"text sub inert=true testId="detail-subtitle""#,
        ),
        DETAIL_APP.replace(
            "                  text sub testId=\"detail-subtitle\"",
            "                  box inert=true\n                    text sub testId=\"detail-subtitle\"",
        ),
    ] {
        let (mut p_inert, _) = barred(&variant);
        tap(&mut p_inert, "open-detail").unwrap();
        let (nodes_inert, _, _) = p_inert.access_tree();
        assert!(
            !nodes_inert
                .iter()
                .any(|n| n.role == role::TEXT && n.name == "Android 16 · Pixel 7"),
            "inert subtitle or inert wrapper must not emit a TalkBack node"
        );
    }

    // Inline child accessibility semantics (`aria-hidden` and `aria-label`) are honored via `access_name`.
    let inline_src = DETAIL_APP.replace(
        "                  text sub testId=\"detail-subtitle\"",
        "                  text testId=\"detail-subtitle\"\n                    text \"• \" aria-hidden=true\n                    text \"1w\" aria-label=\"1 week\"\n                    text \" muted\"",
    );
    let (mut p_inline, _) = barred(&inline_src);
    tap(&mut p_inline, "open-detail").unwrap();
    assert_eq!(p_inline.bars_json()["top"]["subtitle"], "• 1w muted");
    let (nodes_inline, _, _) = p_inline.access_tree();
    assert!(
        nodes_inline
            .iter()
            .any(|n| n.role == role::TEXT && n.name == "1 week muted"),
        "inline aria-hidden/aria-label must shape spoken name: {:?}",
        nodes_inline
            .iter()
            .take(5)
            .map(|n| (n.role, &n.name))
            .collect::<Vec<_>>()
    );

    // If inline `aria-hidden=true` suppresses all spoken text, omit the node rather than falling back.
    let all_hidden_inline_src = DETAIL_APP.replace(
        "                  text sub testId=\"detail-subtitle\"",
        "                  text testId=\"detail-subtitle\"\n                    text \"Decorative\" aria-hidden=true",
    );
    let (mut p_empty_ax, _) = barred(&all_hidden_inline_src);
    tap(&mut p_empty_ax, "open-detail").unwrap();
    assert_eq!(p_empty_ax.bars_json()["top"]["subtitle"], "Decorative");
    let (nodes_empty, _, _) = p_empty_ax.access_tree();
    assert!(
        !nodes_empty.iter().any(|n| n.role == role::TEXT),
        "subtitle whose inline children are all aria-hidden must emit no TalkBack node"
    );
}

#[test]
fn subtitle_extraction_respects_title_group_visibility_and_exclusions() {
    let check = |header_body: &str| -> Option<String> {
        let src = format!(
            r#"routes nav
  tab home "/"
component App
  state n = 0
  action tapTitle
    n = n + 1
  view
    main navigationKey=`${{top(nav).id}}` width="100%" height="100%"
      column navigationKey=`${{top(nav).id}}`
        header
{header_body}
        text "Body"
"#
        );
        let (mut p, _) = barred(&src);
        p.bars_json()["top"]["subtitle"]
            .as_str()
            .map(ToOwned::to_owned)
    };

    // Title-group wrapper around heading + subtitle works; later text outside wrapper is ignored.
    assert_eq!(
        check(
            r#"          column
            text "Title" role="heading"
            text "Inside wrapper"
          text "Outside wrapper""#
        ),
        Some("Inside wrapper".into())
    );
    // Pressable title group (`shape.tap`) scopes to its own children.
    assert_eq!(
        check(
            r#"          button press=tapTitle
            text "Alice" role="heading"
            text "Last seen 2m ago"
          text "Unrelated""#
        ),
        Some("Last seen 2m ago".into())
    );
    // Title-only pressable group does not steal a sibling outside the tap group.
    assert_eq!(
        check(
            r#"          button press=tapTitle
            text "Alice" role="heading"
          text "Outside tap group""#
        ),
        None
    );
    // Filled pill box after heading is skipped; real subtitle after it is picked.
    assert_eq!(
        check(
            r##"          text "Title" role="heading"
          row background-color="#eeeeee"
            text "BETA"
          text "Real subtitle""##
        ),
        Some("Real subtitle".into())
    );
    // Nested filled badge containing a symbol inside a wrapper column does NOT suppress sibling plain text.
    assert_eq!(
        check(
            r##"          text "Title" role="heading"
          column
            row background-color="#eeeeee"
              image "symbol:star"
            text "Android 16""##
        ),
        Some("Android 16".into())
    );
    // Non-symbol image or visibility:hidden symbol beside text is not a glyph line: text still projects.
    assert_eq!(
        check(
            r#"          text "Title" role="heading"
          row
            image "photo.png"
            text "Beside photo""#
        ),
        Some("Beside photo".into())
    );
    assert_eq!(
        check(
            r#"          text "Title" role="heading"
          row
            image "symbol:star" visibility="hidden"
            text "Visible beside hidden symbol""#
        ),
        Some("Visible beside hidden symbol".into())
    );
    // True glyph-line box (visible `symbol:` image + visible text) is skipped rather than stealing its first word.
    assert_eq!(
        check(
            r#"          text "Title" role="heading"
          row
            image "symbol:star"
            text "Muted""#
        ),
        None
    );
    // Subtitle inside a non-View container (`scroll`) is still reached.
    assert_eq!(
        check(
            r#"          text "Title" role="heading"
          scroll height=24
            text "In scroll""#
        ),
        Some("In scroll".into())
    );
    // Readout (`role="status"`), unplaced inert button, display:none and visibility:hidden are skipped.
    assert_eq!(
        check(
            r#"          text "Title" role="heading"
          row role="status"
            text "Syncing"
          button
            text "Inert"
          text "Gone" display="none"
          text "Hidden" visibility="hidden"
          box visibility="hidden"
            text "Visible override" visibility="visible""#
        ),
        Some("Visible override".into())
    );
    // Blank heading produces no subtitle.
    assert_eq!(
        check(
            r#"          text "   " role="heading"
          text "Orphan subtitle""#
        ),
        None
    );
}

#[test]
fn subtitle_font_scale_grows_live_across_thresholds_and_behind_sheet() {
    let (mut p, _) = barred(DETAIL_APP);
    let home = id(&p, "route-home");
    tap(&mut p, "open-detail").unwrap();
    let detail = id(&p, "route-detail");

    // Baseline 1x: both Home and Detail are 64 dp below the 52 dp status bar.
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 64.0);
    assert_eq!(p.rect_of(id(&p, "detail-body")).unwrap().1, 52.0 + 64.0);
    let config_1x = owner_config(&mut p, detail);

    // Threshold just above 64/44 (~1.455): 1.5x grows Detail to 66 dp while Home stays 64 dp.
    assert_eq!(top_content_height(1.5, false), 64.0);
    assert_eq!(top_content_height(1.5, true), 66.0);
    assert_eq!(p.set_device(&device_at(1.5)), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 66.0);
    assert_eq!(p.rect_of(id(&p, "detail-body")).unwrap().1, 52.0 + 66.0);
    assert_eq!(p.host().kernel().owner_band(home).unwrap()[0], 52.0 + 64.0);
    assert_eq!(
        p.host().kernel().owner_band(detail).unwrap()[0],
        52.0 + 66.0
    );
    let config_15 = owner_config(&mut p, detail);
    assert_ne!(config_15, config_1x);

    // Live set_text_scale to 2.0x on active subtitled route: Detail grows to 88 dp, Home stays 64 dp.
    assert_eq!(p.set_text_scale(2.0), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 88.0);
    assert_eq!(p.rect_of(id(&p, "detail-body")).unwrap().1, 52.0 + 88.0);
    assert_eq!(p.host().kernel().owner_band(home).unwrap()[0], 52.0 + 64.0);
    assert_eq!(
        p.host().kernel().owner_band(detail).unwrap()[0],
        52.0 + 88.0
    );
    let config_2x = owner_config(&mut p, detail);
    assert_ne!(config_2x, config_15);

    // Above 64/28 (~2.286): 2.5x grows plain Home to 70 dp and subtitled Detail to 110 dp.
    assert_eq!(top_content_height(2.5, false), 70.0);
    assert_eq!(top_content_height(2.5, true), 110.0);
    assert_eq!(p.set_device(&device_at(2.5)), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 110.0);
    assert_eq!(p.host().kernel().owner_band(home).unwrap()[0], 52.0 + 70.0);
    assert_eq!(
        p.host().kernel().owner_band(detail).unwrap()[0],
        52.0 + 110.0
    );

    // Shrinking back to 1.0x via set_text_scale restores 64 dp live.
    assert_eq!(p.set_text_scale(1.0), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 64.0);
    assert_eq!(p.rect_of(id(&p, "detail-body")).unwrap().1, 52.0 + 64.0);
    assert_eq!(owner_config(&mut p, detail), config_1x);

    // Live font_scale change while a partial modal sheet is open updates Detail's underlying bar & inset.
    tap(&mut p, "open-sheet").unwrap();
    let open_ms = p.host().now() + 1000.0;
    p.tick(open_ms);
    assert_eq!(p.set_text_scale(2.0), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 88.0);
    assert_eq!(
        p.host().kernel().owner_band(detail).unwrap()[0],
        52.0 + 88.0
    );
    assert_eq!(p.set_device(&device_at(1.0)), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 64.0);
    assert_eq!(
        p.host().kernel().owner_band(detail).unwrap()[0],
        52.0 + 64.0
    );

    // Back to Detail at 2.0x: clearing the conditional subtitle shrinks Detail back to 64 dp in the same commit.
    let now = p.host().now();
    assert!(p.system_back(now));
    let close_ms = p.host().now() + 1000.0;
    p.tick(close_ms);
    assert_eq!(p.set_text_scale(2.0), None);
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 88.0);
    let config_sub_2x = owner_config(&mut p, detail);
    tap(&mut p, "clear-sub").unwrap();
    assert_eq!(p.bars().0.unwrap().frame[3], 52.0 + 64.0);
    assert_eq!(p.rect_of(id(&p, "detail-body")).unwrap().1, 52.0 + 64.0);
    assert_ne!(owner_config(&mut p, detail), config_sub_2x);
}

#[test]
fn subtitle_uses_authored_bar_ink_and_appears_under_partial_modal_sheet() {
    // 1. Default bar paints subtitle in OnSurfaceVariant; authored dark background
    // keeps muted light secondary ink (distinct from pure white title), while an
    // explicit `color` on `header` applies to the subtitle.
    let (mut p_default, _) = barred(DETAIL_APP);
    tap(&mut p_default, "open-detail").unwrap();
    let sub_id = id(&p_default, "detail-subtitle");
    let _ = p_default.bars();
    let default_sub_color = text_ink_in(&p_default.bars.top.as_ref().unwrap().layout, sub_id);
    assert_eq!(default_sub_color, Role::OnSurfaceVariant.color(false));

    let dark_bar_src = DETAIL_APP.replace(
        r#"header testId="detail-header""#,
        r##"header background-color="#173529" testId="detail-header""##,
    );
    let (mut p_dark, _) = barred(&dark_bar_src);
    tap(&mut p_dark, "open-detail").unwrap();
    let dark_title_id = id(&p_dark, "detail-title");
    let dark_sub_id = id(&p_dark, "detail-subtitle");
    let _ = p_dark.bars();
    let dark_layout = &p_dark.bars.top.as_ref().unwrap().layout;
    let dark_title_color = text_ink_in(dark_layout, dark_title_id);
    let dark_sub_color = text_ink_in(dark_layout, dark_sub_id);
    assert_eq!(dark_title_color, [255, 255, 255, 255]);
    {
        let _roles = p_dark.host().runner().bind_roles();
        assert_eq!(dark_sub_color, Role::OnSurfaceVariant.color(true));
    }
    assert_ne!(dark_sub_color, dark_title_color);
    drop(p_dark);

    let explicit_ink_src = DETAIL_APP.replace(
        r#"header testId="detail-header""#,
        r##"header background-color="#173529" color="#ffffff" testId="detail-header""##,
    );
    let (mut p_explicit, _) = barred(&explicit_ink_src);
    tap(&mut p_explicit, "open-detail").unwrap();
    let explicit_sub_id = id(&p_explicit, "detail-subtitle");
    let _ = p_explicit.bars();
    let explicit_sub_color = text_ink_in(
        &p_explicit.bars.top.as_ref().unwrap().layout,
        explicit_sub_id,
    );
    assert_eq!(explicit_sub_color, [255, 255, 255, 255]);
    drop(p_explicit);

    // 2. Behind a partially expanded modal sheet, compare two DIFFERENT nonempty subtitles so title
    // position, bar height and column geometry stay identical and pixel diffs prove subtitle ink alone.
    tap(&mut p_default, "open-sheet").unwrap();
    let open_ms = p_default.host().now() + 1000.0;
    p_default.tick(open_ms);
    let frame_a = p_default.frame();
    let title_id = id(&p_default, "detail-title");
    let bar_a = p_default.bars().0.unwrap();
    let title_a = bar_a.texts.iter().find(|(n, _)| *n == title_id).unwrap().1;
    let sub_rect = bar_a.texts.iter().find(|(n, _)| *n == sub_id).unwrap().1;

    let alt_sub_src = DETAIL_APP.replace(
        r#"state sub = "Android 16 · Pixel 7""#,
        r#"state sub = "Android 15 · Pixel 8""#,
    );
    let (mut p_alt, _) = barred(&alt_sub_src);
    tap(&mut p_alt, "open-detail").unwrap();
    tap(&mut p_alt, "open-sheet").unwrap();
    let open_ms = p_alt.host().now() + 1000.0;
    p_alt.tick(open_ms);
    let frame_b = p_alt.frame();
    let alt_title_id = id(&p_alt, "detail-title");
    let bar_b = p_alt.bars().0.unwrap();
    let title_b = bar_b
        .texts
        .iter()
        .find(|(n, _)| *n == alt_title_id)
        .unwrap()
        .1;
    assert_eq!(
        title_a, title_b,
        "title geometry must stay identical across subtitle swap"
    );

    let x0 = (sub_rect.0 as u32).max(1);
    let x1 = ((sub_rect.0 + sub_rect.2).ceil() as u32).min(411);
    let y0 = sub_rect.1.max(0.0) as u32;
    let y1 = (sub_rect.1 + sub_rect.3).ceil().min(52.0 + 64.0) as u32;
    let mut diffs = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if frame_a.pixel(x, y) != frame_b.pixel(x, y) {
                diffs += 1;
            }
        }
    }
    assert!(
        diffs > 10,
        "swapping nonempty subtitle text behind a partial sheet must repaint subtitle ink (diffs={diffs})"
    );
}

#[test]
fn subtitle_aligns_and_clips_to_allocated_column_in_ltr_and_rtl() {
    let mut engine = crate::text::TextEngine::from_font_files(
        &[std::path::Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/fixtures/fonts/assets"
        ))],
        "DejaVu Sans",
    );
    let device_inks = Default::default();
    let inputs = super::look::Inputs {
        device_inks: &device_inks,
        colors: super::look::BarColors::default(),
        dark: false,
        font_scale: 1.0,
        width: 300.0,
        edge: 0.0,
        sides: (0.0, 0.0),
    };
    let trailing = vec![Button {
        node: 4,
        title: "Star".into(),
        direction: exact_kernel::Direction::Ltr,
        symbol: Some("star".into()),
        symbol_direction: exact_kernel::Direction::Ltr,
        badge: None,
        item_badge: None,
        enabled: true,
        destructive: false,
        tint: None,
    }];

    // LTR: a wide title shifts left from 16 dp toward 8 dp; the short subtitle shifts with it.
    let ltr = Top {
        route: 1,
        heading: Some(2),
        direction: exact_kernel::Direction::Ltr,
        title: "A wide title nearly filling the bar".into(),
        title_direction: exact_kernel::Direction::Ltr,
        title_color: None,
        subtitle_node: Some(3),
        subtitle: "Short".into(),
        subtitle_direction: exact_kernel::Direction::Ltr,
        subtitle_color: None,
        up: false,
        leading: vec![],
        trailing: trailing.clone(),
        scrolled: false,
    };
    let layout_ltr = Layout::top(&mut engine, &ltr, &inputs);
    let texts_ltr = layout_ltr.texts();
    let t_rect = texts_ltr.iter().find(|(n, _)| *n == 2).unwrap().1;
    let s_rect = texts_ltr.iter().find(|(n, _)| *n == 3).unwrap().1;
    assert!(
        (t_rect.0 - s_rect.0).abs() < 0.05,
        "LTR squeezed start edges must match: title={t_rect:?} sub={s_rect:?}"
    );

    // RTL header with mixed LTR subtitle: physical right edges align at width - x.
    let rtl = Top {
        direction: exact_kernel::Direction::Rtl,
        title: "عنوان طويل يملأ شريط التطبيق تقريباً".into(),
        title_direction: exact_kernel::Direction::Rtl,
        subtitle: "Android 16".into(),
        subtitle_direction: exact_kernel::Direction::Ltr,
        trailing: trailing.clone(),
        ..ltr.clone()
    };
    let layout_rtl = Layout::top(&mut engine, &rtl, &inputs);
    let texts_rtl = layout_rtl.texts();
    let rt_rect = texts_rtl.iter().find(|(n, _)| *n == 2).unwrap().1;
    let rs_rect = texts_rtl.iter().find(|(n, _)| *n == 3).unwrap().1;
    assert!(
        ((rt_rect.0 + rt_rect.2) - (rs_rect.0 + rs_rect.2)).abs() < 0.1,
        "RTL start (physical right) edges must match: title={rt_rect:?} sub={rs_rect:?}"
    );

    // Narrow bar where allocated room (10 dp) is smaller than even the ellipsis advance:
    // both LTR and RTL clip painted glyphs and accessibility bounds strictly clear of trailing actions.
    let two_trailing = vec![
        trailing[0].clone(),
        Button {
            node: 5,
            ..trailing[0].clone()
        },
    ];
    let narrow_inputs = super::look::Inputs {
        width: 170.0,
        ..inputs
    };
    for dir in [exact_kernel::Direction::Ltr, exact_kernel::Direction::Rtl] {
        let narrow = Top {
            direction: dir,
            up: true,
            trailing: two_trailing.clone(),
            ..ltr.clone()
        };
        let layout = Layout::top(&mut engine, &narrow, &narrow_inputs);
        let first_trailing = layout
            .targets
            .iter()
            .find(|t| t.what == What::Item(4))
            .unwrap()
            .rect;
        for (node, rect) in layout.texts() {
            assert!(
                rect.2 <= 10.05,
                "narrow {dir:?} text {node} width must clip to 10 dp room: {rect:?}"
            );
            if dir == exact_kernel::Direction::Ltr {
                assert!(
                    rect.0 + rect.2 <= first_trailing.0 - 3.9,
                    "narrow LTR text {node} must not cross into trailing action: {rect:?} vs {first_trailing:?}"
                );
            } else {
                assert!(
                    rect.0 >= first_trailing.0 + first_trailing.2 + 3.9,
                    "narrow RTL text {node} must not cross into trailing action: {rect:?} vs {first_trailing:?}"
                );
            }
        }
        let ops = Recorder::record_surface(1.0, |r| layout.paint(r, &mut engine, None));
        let mut clips = 0usize;
        let mut glyphs = 0usize;
        let mut i = 0;
        while i < ops.len() {
            if ops[i] == CLIP_RRECT {
                clips += 1;
            } else if ops[i] == GLYPHS {
                glyphs += 1;
            }
            i = stream::end(&ops, i).expect("well-formed op");
        }
        assert_eq!(glyphs, 2, "both title and subtitle emit glyphs");
        assert!(
            clips >= 2,
            "title and subtitle each paint inside a column clip"
        );
    }

    // Presenter-driven LTR header with an RTL subtitle preserves direction and projects cleanly.
    let rtl_sub_src = DETAIL_APP
        .replace(
            r#"state sub = "Android 16 · Pixel 7""#,
            r#"state sub = "تفاصيل البناء""#,
        )
        .replace(
            r#"text sub testId="detail-subtitle""#,
            r#"text sub direction="rtl" testId="detail-subtitle""#,
        );
    let (mut p_rtl, _) = barred(&rtl_sub_src);
    tap(&mut p_rtl, "open-detail").unwrap();
    assert_eq!(p_rtl.bars_json()["top"]["subtitle"], "تفاصيل البناء");
    assert_eq!(
        p_rtl.bar_plans().0.unwrap().subtitle_direction,
        exact_kernel::Direction::Rtl
    );
}

fn text_ink_in(layout: &Layout, node: ViewId) -> [u8; 4] {
    layout
        .items
        .iter()
        .find_map(|item| match item {
            Item::Text(_, _, color, id, _) if *id == node => Some(*color),
            _ => None,
        })
        .expect("bar text item")
}

#[test]
fn subtitle_keeps_secondary_ink_on_authored_backgrounds_with_wcag_fallback() {
    use crate::paint::look::contrast_ratio;
    use exact_kernel::{style::roles, Color, ColorValue};

    // 1. Light and dark page surfaces without explicit header `color` keep muted
    // secondary subtitle ink (distinct from title ink) and pass 4.5:1 contrast.
    let surface_src = DETAIL_APP.replace(
        r#"header testId="detail-header""#,
        r##"header background-color="light-dark(#f9f9fb, #18191b)" testId="detail-header""##,
    );
    let (mut p, _) = barred(&surface_src);
    tap(&mut p, "open-detail").unwrap();
    let title_id = id(&p, "detail-title");
    let sub_id = id(&p, "detail-subtitle");

    // Without a reported Material palette, light falls through to Material's
    // opaque #49454f baseline (8.89:1) rather than collapsing to pure black.
    let _ = p.bars();
    let light_layout = &p.bars.top.as_ref().unwrap().layout;
    assert_eq!(text_ink_in(light_layout, title_id), [0, 0, 0, 255]);
    let light_sub = text_ink_in(light_layout, sub_id);
    assert_eq!(light_sub, [0x49, 0x45, 0x4f, 255]);
    assert!(contrast_ratio(light_sub, [0xf9, 0xf9, 0xfb, 255]) >= 4.5);

    p.set_system_scheme(true);
    let _ = p.bars();
    let dark_layout = &p.bars.top.as_ref().unwrap().layout;
    assert_eq!(text_ink_in(dark_layout, title_id), [255, 255, 255, 255]);
    let dark_sub = text_ink_in(dark_layout, sub_id);
    {
        let _roles = p.host().runner().bind_roles();
        assert_eq!(dark_sub, Role::OnSurfaceVariant.color(true));
    }
    assert!(contrast_ratio(dark_sub, [0x18, 0x19, 0x1b, 255]) >= 4.5);

    // A live session `-exact-secondary-label` role update repaints the subtitle,
    // and an unreadable session override falls back to plain ink rather than baseline.
    let rev_before = p.bars.revision;
    p.host.runner().roles().set(&[(
        roles::role("-exact-secondary-label").unwrap(),
        ColorValue::LightDark(Color(0x525866ff), Color(0xb8becaff)),
    )]);
    let _ = p.bars();
    assert!(p.bars.revision > rev_before);
    assert_eq!(
        text_ink_in(&p.bars.top.as_ref().unwrap().layout, sub_id),
        [0xb8, 0xbe, 0xca, 255]
    );
    p.set_system_scheme(false);
    let _ = p.bars();
    assert_eq!(
        text_ink_in(&p.bars.top.as_ref().unwrap().layout, sub_id),
        [0x52, 0x58, 0x66, 255]
    );
    p.host.runner().roles().set(&[(
        roles::role("-exact-secondary-label").unwrap(),
        ColorValue::Fixed(Color(0x767676ff)),
    )]);
    let _ = p.bars();
    assert_eq!(
        text_ink_in(&p.bars.top.as_ref().unwrap().layout, sub_id),
        [0, 0, 0, 255],
        "low-contrast session override must fall back to plain ink, not Material baseline"
    );
    drop(p);

    // 2. Cross-scheme light bar in dark mode uses light secondary ink, while
    // midtone and saturated fills where OnSurfaceVariant fails 4.5:1 fall back to plain ink.
    for (fill, ground, dark, want_title, want_sub) in [
        (
            "#faf4e8",
            [0xfa, 0xf4, 0xe8, 255],
            true,
            [0, 0, 0, 255],
            [0x49, 0x45, 0x4f, 255],
        ),
        (
            "#777777",
            [0x77, 0x77, 0x77, 255],
            false,
            [0, 0, 0, 255],
            [0, 0, 0, 255],
        ),
        (
            "#b3261e",
            [0xb3, 0x26, 0x1e, 255],
            false,
            [255, 255, 255, 255],
            [255, 255, 255, 255],
        ),
    ] {
        let src = DETAIL_APP.replace(
            r#"header testId="detail-header""#,
            &format!(r#"header background-color="{fill}" testId="detail-header""#),
        );
        let (mut p, _) = barred(&src);
        p.set_system_scheme(dark);
        tap(&mut p, "open-detail").unwrap();
        let title_id = id(&p, "detail-title");
        let sub_id = id(&p, "detail-subtitle");
        let _ = p.bars();
        let layout = &p.bars.top.as_ref().unwrap().layout;
        assert_eq!(text_ink_in(layout, title_id), want_title, "title on {fill}");
        assert_eq!(text_ink_in(layout, sub_id), want_sub, "subtitle on {fill}");
        assert!(
            contrast_ratio(want_sub, ground) >= 4.5,
            "subtitle contrast on {fill}"
        );
    }
}

#[test]
fn subtitle_polarity_guard_and_tab_hold_across_secondary_role_update() {
    use exact_kernel::{style::roles, Color, ColorValue};

    // 1. Polarity guard near L* = 49 (#757575): white reads at 4.61:1 while title
    // ink is black (4.56:1), so a light secondary-label role must not invert polarity.
    let mid_src = DETAIL_APP.replace(
        r#"header testId="detail-header""#,
        r##"header background-color="#757575" testId="detail-header""##,
    );
    let (mut p_mid, _) = barred(&mid_src);
    p_mid.host.runner().roles().set(&[(
        roles::role("-exact-secondary-label").unwrap(),
        ColorValue::Fixed(Color(0xffffffff)),
    )]);
    tap(&mut p_mid, "open-detail").unwrap();
    let mid_title = id(&p_mid, "detail-title");
    let mid_sub = id(&p_mid, "detail-subtitle");
    let _ = p_mid.bars();
    let mid_layout = &p_mid.bars.top.as_ref().unwrap().layout;
    assert_eq!(text_ink_in(mid_layout, mid_title), [0, 0, 0, 255]);
    assert_eq!(text_ink_in(mid_layout, mid_sub), [0, 0, 0, 255]);
    drop(p_mid);

    // 2. Updating `-exact-secondary-label` while holding a bottom tab preserves the tap.
    let (mut p_tab, _) = barred(APP);
    let tab = id(&p_tab, "tab-other");
    let rect = p_tab
        .bars()
        .1
        .unwrap()
        .targets
        .iter()
        .find(|t| t.what == What::Tab(tab))
        .unwrap()
        .rect;
    let (x, y) = (rect.0 + rect.2 / 2.0, rect.1 + rect.3 / 2.0);
    p_tab.bar_tool(BOTTOM, 0, (x, y), 1, 0.0);
    p_tab.host.runner().roles().set(&[(
        roles::role("-exact-secondary-label").unwrap(),
        ColorValue::Fixed(Color(0x525866ff)),
    )]);
    p_tab.reader_bars(1.0);
    p_tab.bar_tool(BOTTOM, 1, (x, y), 1, 1.0);
    assert_eq!(top(&mut p_tab).title, "Other");
}

#[test]
fn subtitle_and_heading_honor_authored_colors_over_bar_and_ignore_inherited_color() {
    // Authored `color` on subtitle and heading wins over unstyled, authored-background,
    // and explicit-header-color bars, and leaves the Up arrow in the bar's own ink.
    for (header_attrs, expected_up) in [
        ("", None),
        (r##"background-color="#f9f9fb""##, Some([0, 0, 0, 255])),
        (
            r##"background-color="#ede4cf" color="#483923""##,
            Some([0x48, 0x39, 0x23, 255]),
        ),
    ] {
        let authored_src = DETAIL_APP
            .replace(
                r#"header testId="detail-header""#,
                &format!(r#"header {header_attrs} testId="detail-header""#),
            )
            .replace(
                r#"text heading role="heading" testId="detail-title""#,
                r##"text heading role="heading" color="#245c46" testId="detail-title""##,
            )
            .replace(
                r#"text sub testId="detail-subtitle""#,
                r##"text sub color="light-dark(#5b616e, #9ca3af)" testId="detail-subtitle""##,
            );
        let (mut p, _) = barred(&authored_src);
        tap(&mut p, "open-detail").unwrap();
        let title_id = id(&p, "detail-title");
        let sub_id = id(&p, "detail-subtitle");
        let _ = p.bars();
        let layout = &p.bars.top.as_ref().unwrap().layout;
        assert_eq!(text_ink_in(layout, title_id), [0x24, 0x5c, 0x46, 255]);
        assert_eq!(text_ink_in(layout, sub_id), [0x5b, 0x61, 0x6e, 255]);
        let up_ink = layout
            .items
            .iter()
            .find_map(|item| match item {
                Item::Symbol(role, _, color, _) if role == "back" => Some(*color),
                _ => None,
            })
            .expect("back arrow");
        let want_up = expected_up.unwrap_or_else(|| {
            let _roles = p.host().runner().bind_roles();
            Role::OnSurface.color(false)
        });
        assert_eq!(up_ink, want_up);
        p.set_system_scheme(true);
        let _ = p.bars();
        assert_eq!(
            text_ink_in(&p.bars.top.as_ref().unwrap().layout, sub_id),
            [0x9c, 0xa3, 0xaf, 255]
        );
    }

    // Inherited `color` from an ancestor outside the bar does not override Material roles.
    let inherited_src = DETAIL_APP.replace(
        "main navigationKey=",
        r##"main color="#123456" navigationKey="##,
    );
    let (mut p_inh, _) = barred(&inherited_src);
    tap(&mut p_inh, "open-detail").unwrap();
    let inh_title = id(&p_inh, "detail-title");
    let inh_sub = id(&p_inh, "detail-subtitle");
    let _ = p_inh.bars();
    let inh_layout = &p_inh.bars.top.as_ref().unwrap().layout;
    assert_eq!(
        text_ink_in(inh_layout, inh_title),
        Role::OnSurface.color(false)
    );
    assert_eq!(
        text_ink_in(inh_layout, inh_sub),
        Role::OnSurfaceVariant.color(false)
    );
}

#[test]
fn subtitle_clears_nested_accent_and_live_role_or_view_scheme_updates() {
    use exact_kernel::{style::roles, Color, ColorValue};

    // 1. Dynamic CSS clear (`""`) restores secondary subtitle ink instead of leaking
    // inherited page black.
    let dynamic_src = DETAIL_APP
        .replace(
            r#"state heading = "Build Details With A Very Long Route Title That Must Truncate""#,
            "state heading = \"Build Details\"\n  state customSub = true",
        )
        .replace(
            "  action share\n    sub = sub",
            "  action share\n    customSub = false",
        )
        .replace(
            r#"header testId="detail-header""#,
            r##"header background-color="#173529" testId="detail-header""##,
        )
        .replace(
            r#"text sub testId="detail-subtitle""#,
            r##"text sub color=(customSub ? "#9b1c1c" : "") testId="detail-subtitle""##,
        );
    let (mut p_dyn, _) = barred(&dynamic_src);
    tap(&mut p_dyn, "open-detail").unwrap();
    let dyn_sub = id(&p_dyn, "detail-subtitle");
    let _ = p_dyn.bars();
    assert_eq!(
        text_ink_in(&p_dyn.bars.top.as_ref().unwrap().layout, dyn_sub),
        [0x9b, 0x1c, 0x1c, 255]
    );
    let rev = p_dyn.bars.revision;
    let share = id(&p_dyn, "share");
    p_dyn.bar_tap(share, true).unwrap().unwrap();
    let _ = p_dyn.bars();
    assert!(p_dyn.bars.revision > rev);
    {
        let _roles = p_dyn.host().runner().bind_roles();
        assert_eq!(
            text_ink_in(&p_dyn.bars.top.as_ref().unwrap().layout, dyn_sub),
            Role::OnSurfaceVariant.color(true),
            "cleared subtitle color must restore secondary bar ink, not inherited black"
        );
    }
    drop(p_dyn);

    // 2. Nested `accent-color="AccentColor"` inherits the route's authored accent.
    let accent_src = DETAIL_APP
        .replace(
            "main navigationKey=",
            r##"main accent-color="#245c46" navigationKey="##,
        )
        .replace(
            r#"text sub testId="detail-subtitle""#,
            r#"text sub accent-color="AccentColor" color="AccentColor" testId="detail-subtitle""#,
        );
    let (mut p_acc, _) = barred(&accent_src);
    tap(&mut p_acc, "open-detail").unwrap();
    let acc_sub = id(&p_acc, "detail-subtitle");
    let _ = p_acc.bars();
    assert_eq!(
        text_ink_in(&p_acc.bars.top.as_ref().unwrap().layout, acc_sub),
        [0x24, 0x5c, 0x46, 255]
    );
    drop(p_acc);

    // 3. Non-`Seen` role edits and per-node `set_view_scheme` both repaint projected text.
    let role_and_view_src = DETAIL_APP
        .replace(
            r#"text heading role="heading" testId="detail-title""#,
            r##"text heading role="heading" color="-exact-tertiary-label" testId="detail-title""##,
        )
        .replace(
            r#"text sub testId="detail-subtitle""#,
            r##"text sub color="light-dark(#112233, #ddeeff)" testId="detail-subtitle""##,
        );
    let (mut p_rv, _) = barred(&role_and_view_src);
    tap(&mut p_rv, "open-detail").unwrap();
    let rv_title = id(&p_rv, "detail-title");
    let rv_sub = id(&p_rv, "detail-subtitle");
    let _ = p_rv.bars();
    assert_eq!(
        text_ink_in(&p_rv.bars.top.as_ref().unwrap().layout, rv_sub),
        [0x11, 0x22, 0x33, 255]
    );
    p_rv.host.runner().roles().set(&[(
        roles::role("-exact-tertiary-label").unwrap(),
        ColorValue::Fixed(Color(0x445566ff)),
    )]);
    let _ = p_rv.bars();
    assert_eq!(
        text_ink_in(&p_rv.bars.top.as_ref().unwrap().layout, rv_title),
        [0x44, 0x55, 0x66, 255]
    );
    p_rv.set_view_scheme(rv_sub, true);
    let _ = p_rv.bars();
    assert_eq!(
        text_ink_in(&p_rv.bars.top.as_ref().unwrap().layout, rv_sub),
        [0xdd, 0xee, 0xff, 255]
    );
}

#[test]
fn sheet_top_bar_subtitle_respects_sheet_backdrop_scheme_and_authored_color() {
    use crate::paint::look::contrast_ratio;

    // 1. Sheet bar with authored `light-dark(...)` background updates across scheme flips
    // even when the underlying page header pins `color-scheme="light"`.
    let sheet_src = DETAIL_APP
        .replace(
            r#"header testId="detail-header""#,
            r#"header color-scheme="light" testId="detail-header""#,
        )
        .replace(
            r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
            r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              header background-color="light-dark(#f9f9fb, #18191b)" testId="sheet-header"
                text "Sheet Title" role="heading" testId="sheet-title"
                text "Sheet Subtitle" testId="sheet-subtitle"
              text "Account sheet""##,
        );
    let (mut p_sheet, _) = barred(&sheet_src);
    tap(&mut p_sheet, "open-detail").unwrap();
    tap(&mut p_sheet, "open-sheet").unwrap();
    let open_ms = p_sheet.host().now() + 1000.0;
    p_sheet.tick(open_ms);
    let _ = p_sheet.bars();
    let sheet_title = id(&p_sheet, "sheet-title");
    let sheet_sub = id(&p_sheet, "sheet-subtitle");
    let (_, sheet_shown) = p_sheet.bars.sheet_top.as_ref().expect("sheet top bar");
    assert_eq!(
        text_ink_in(&sheet_shown.layout, sheet_title),
        [0, 0, 0, 255]
    );
    assert_eq!(
        text_ink_in(&sheet_shown.layout, sheet_sub),
        [0x49, 0x45, 0x4f, 255]
    );
    p_sheet.set_system_scheme(true);
    let _ = p_sheet.bars();
    let (_, sheet_dark) = p_sheet.bars.sheet_top.as_ref().expect("dark sheet top bar");
    assert_eq!(
        text_ink_in(&sheet_dark.layout, sheet_title),
        [255, 255, 255, 255]
    );
    {
        let _roles = p_sheet.host().runner().bind_roles();
        assert_eq!(
            text_ink_in(&sheet_dark.layout, sheet_sub),
            Role::OnSurfaceVariant.color(true)
        );
    }
    drop(p_sheet);

    // 2. Explicit subtitle `color` on a modal sheet header wins over the header's background.
    let sheet_authored_sub = DETAIL_APP.replace(
        r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
        r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              header background-color="#f9f9fb" testId="sheet-header"
                text "Sheet Title" role="heading" testId="sheet-title"
                text "Sheet Subtitle" color="#245c46" testId="sheet-subtitle"
              text "Account sheet""##,
    );
    let (mut p_sheet_sub, _) = barred(&sheet_authored_sub);
    tap(&mut p_sheet_sub, "open-detail").unwrap();
    tap(&mut p_sheet_sub, "open-sheet").unwrap();
    let open_ms = p_sheet_sub.host().now() + 1000.0;
    p_sheet_sub.tick(open_ms);
    let _ = p_sheet_sub.bars();
    let sheet_sub_id = id(&p_sheet_sub, "sheet-subtitle");
    let (_, sheet_sub_shown) = p_sheet_sub.bars.sheet_top.as_ref().expect("sheet top bar");
    assert_eq!(
        text_ink_in(&sheet_sub_shown.layout, sheet_sub_id),
        [0x24, 0x5c, 0x46, 255]
    );
    drop(p_sheet_sub);

    // 3. Transparent header over an opaque #888888 sheet on a white window measures
    // contrast against #888888 (falling back to black at 5.92:1, not #49454f at 2.64:1).
    let sheet_transparent_src = DETAIL_APP
        .replace(
            "main navigationKey=",
            r##"main background-color="#ffffff" navigationKey="##,
        )
        .replace(
            r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
            r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" background-color="#888888" testId="route-sheet"
              header background-color="transparent" testId="sheet-header"
                text "Sheet Title" role="heading" testId="sheet-title"
                text "Sheet Subtitle" testId="sheet-subtitle"
              text "Account sheet""##,
        );
    let (mut p_tr, _) = barred(&sheet_transparent_src);
    tap(&mut p_tr, "open-detail").unwrap();
    tap(&mut p_tr, "open-sheet").unwrap();
    let open_ms = p_tr.host().now() + 1000.0;
    p_tr.tick(open_ms);
    let _ = p_tr.bars();
    let tr_sub = id(&p_tr, "sheet-subtitle");
    let (_, tr_shown) = p_tr.bars.sheet_top.as_ref().expect("sheet top bar");
    let tr_sub_ink = text_ink_in(&tr_shown.layout, tr_sub);
    assert_eq!(tr_sub_ink, [0, 0, 0, 255]);
    assert!(contrast_ratio(tr_sub_ink, [0x88, 0x88, 0x88, 255]) >= 4.5);
}

#[test]
fn sheet_scrim_pushed_route_scheme_flip_and_same_rgba_role_override() {
    use exact_kernel::{style::roles, Color, ColorValue};

    // 1. Transparent modal + transparent header on a white window composites the 32% scrim (#adadad),
    // where #49454f fails 4.5:1 (4.16:1) and falls back to black.
    let scrim_src = DETAIL_APP
        .replace(
            "main navigationKey=",
            r##"main background-color="#ffffff" navigationKey="##,
        )
        .replace(
            r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
            r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" background-color="transparent" testId="route-sheet"
              header background-color="transparent" testId="sheet-header"
                text "Sheet Title" role="heading" testId="sheet-title"
                text "Sheet Subtitle" testId="sheet-subtitle"
              text "Account sheet""##,
        );
    let (mut p_scrim, _) = barred(&scrim_src);
    tap(&mut p_scrim, "open-detail").unwrap();
    tap(&mut p_scrim, "open-sheet").unwrap();
    let t = p_scrim.host().now() + 1000.0;
    p_scrim.tick(t);
    let _ = p_scrim.bars();
    let scrim_sub = id(&p_scrim, "sheet-subtitle");
    let (_, scrim_shown) = p_scrim.bars.sheet_top.as_ref().expect("scrim sheet bar");
    assert_eq!(text_ink_in(&scrim_shown.layout, scrim_sub), [0, 0, 0, 255]);
    drop(p_scrim);

    // 2. A route pushed inside a black modal without its own background does not inherit the hidden
    // modal opener's black fill (stage.rs draws only the shown route over the scrimmed white page).
    let pushed_src = DETAIL_APP
        .replace(
            "    sheet \"/sheet\"\n",
            "    sheet \"/sheet\"\n    sheetInner \"/sheet/inner\"\n",
        )
        .replace(
            "main navigationKey=",
            r##"main background-color="#ffffff" navigationKey="##,
        )
        .replace(
            r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
            r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" background-color="#000000" testId="route-sheet"
              button press=open("/sheet/inner") testId="push-inner" height=40
                text "Push inner"
          if e.name == "sheetInner"
            column navigationKey=`${e.id}` testId="route-sheet-inner"
              header background-color="transparent" testId="inner-header"
                text "Inner Title" role="heading" testId="inner-title"
                text "Inner Subtitle" testId="inner-subtitle"
              text "Inner body""##,
        );
    let (mut p_push, _) = barred(&pushed_src);
    tap(&mut p_push, "open-detail").unwrap();
    tap(&mut p_push, "open-sheet").unwrap();
    let t = p_push.host().now() + 1000.0;
    p_push.tick(t);
    tap(&mut p_push, "push-inner").unwrap();
    let t = p_push.host().now() + 1000.0;
    p_push.tick(t);
    let _ = p_push.bars();
    let inner_title = id(&p_push, "inner-title");
    let inner_sub = id(&p_push, "inner-subtitle");
    let (_, inner_shown) = p_push.bars.sheet_top.as_ref().expect("inner sheet bar");
    assert_eq!(
        text_ink_in(&inner_shown.layout, inner_title),
        [0, 0, 0, 255]
    );
    assert_eq!(text_ink_in(&inner_shown.layout, inner_sub), [0, 0, 0, 255]);
    drop(p_push);

    // 3. A sheet header pinned to `color-scheme="light"` over a `light-dark(#ffffff, #000000)` modal
    // repaints its subtitle when a system scheme flip turns the modal black.
    let pinned_src = DETAIL_APP.replace(
        r#"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" testId="route-sheet"
              text "Account sheet""#,
        r##"            column navigationKey=`${e.id}` navigationPresentation="modal" navigationDetent="medium" background-color="light-dark(#ffffff, #000000)" testId="route-sheet"
              header color-scheme="light" background-color="transparent" testId="sheet-header"
                text "Pinned Title" role="heading" testId="sheet-title"
                text "Pinned Subtitle" testId="sheet-subtitle"
              text "Account sheet""##,
    );
    let (mut p_pin, _) = barred(&pinned_src);
    tap(&mut p_pin, "open-detail").unwrap();
    tap(&mut p_pin, "open-sheet").unwrap();
    let t = p_pin.host().now() + 1000.0;
    p_pin.tick(t);
    let _ = p_pin.bars();
    let pin_sub = id(&p_pin, "sheet-subtitle");
    assert_eq!(
        text_ink_in(&p_pin.bars.sheet_top.as_ref().unwrap().1.layout, pin_sub),
        [0x49, 0x45, 0x4f, 255]
    );
    p_pin.set_system_scheme(true);
    let _ = p_pin.bars();
    {
        let _roles = p_pin.host().runner().bind_roles();
        assert_eq!(
            text_ink_in(&p_pin.bars.sheet_top.as_ref().unwrap().1.layout, pin_sub),
            Role::OnSurfaceVariant.color(true),
            "pinned light header must still repaint when modal backdrop flips dark"
        );
    }
    drop(p_pin);

    // 4. Installing an explicit `-exact-secondary-label` override with the same RGBA as the Apple
    // fallback repaints the main top bar from Material #49454f to black (`ink_on`).
    let same_rgba_src = DETAIL_APP.replace(
        r#"header testId="detail-header""#,
        r##"header background-color="#f9f9fb" testId="detail-header""##,
    );
    let (mut p_same, _) = barred(&same_rgba_src);
    tap(&mut p_same, "open-detail").unwrap();
    let same_sub = id(&p_same, "detail-subtitle");
    let _ = p_same.bars();
    assert_eq!(
        text_ink_in(&p_same.bars.top.as_ref().unwrap().layout, same_sub),
        [0x49, 0x45, 0x4f, 255]
    );
    let [r, g, b, a] = {
        let _roles = p_same.host().runner().bind_roles();
        Role::OnSurfaceVariant.color(false)
    };
    let packed = u32::from_be_bytes([r, g, b, a]);
    p_same.host.runner().roles().set(&[(
        roles::role("-exact-secondary-label").unwrap(),
        ColorValue::Fixed(Color(packed)),
    )]);
    let _ = p_same.bars();
    assert_eq!(
        text_ink_in(&p_same.bars.top.as_ref().unwrap().layout, same_sub),
        [0, 0, 0, 255],
        "explicit override matching fallback RGBA must repaint top bar off Material baseline"
    );
}
