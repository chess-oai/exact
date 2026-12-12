//! A claimed scroller in retained content: replay paints the CSS offset displaced by the claim its picture was captured
//! with (LLP 1123 D14).
use super::*;

/// Its content inset puts the top of the content 40 points down, so a picture paints CSS offset `y` at `y - 40`.
/// Replay clamps the CSS offset to the picture's range before displacing it, and publishes the CSS offset it clamped:
/// an immediate frame leaves the presenter's offset where it was, and the app's return to the top, a position the
/// displayed picture must acknowledge, paints the content below the inset and is acknowledged.
#[test]
fn a_claimed_scroller_in_retained_content_keeps_its_offset_and_returns_to_the_top() {
    let _service = crate::content_region::test_service();
    let mut p = region_from(
        r#"component App
  state top = 100
  action reset
    top = 0
  view
    column width=400 height=500
      button press=reset testId="reset" height=32
        text "Reset"
      view id="owner" width=400 height=200 overflow-x="hidden" overflow-y="hidden"
        scroll id="content" testId="port" width=400 height=200 scrollTop=top -exact-scroll-content-inset="40 0 0 0"
          view height=600
        text "Preparing" id="pending" position="absolute"
"#,
    );
    p.frame();
    ready(&mut p);
    p.frame();
    let port = id(&p, "port");
    let painted = |p: &mut Presenter<()>| p.box_of(port).unwrap().scroll.unwrap().1;
    assert_eq!(p.scroll_to(port, (0., 100.)), Some((0., 100.)));
    for _ in 0..2 {
        p.frame();
        assert!(p.last_frame_succeeded);
        assert_eq!(p.scroll_of(port).1, 100., "a frame keeps the CSS offset");
        assert_eq!(painted(&mut p), 60.);
    }
    let present = |p: &mut Presenter<()>| {
        let frame = p.display_frame().expect("a picture");
        assert!(p.last_frame_succeeded);
        assert!(p.display_complete(&frame));
    };
    present(&mut p);
    assert!(p
        .host
        .dispatch_at(id(&p, "reset"), Event::Press, 1.)
        .is_none());
    assert!(p.after_commit().is_none());
    assert_eq!(p.scroll_of(port).1, 100., "the top waits for its picture");
    present(&mut p);
    assert_eq!(
        painted(&mut p),
        -40.,
        "the top of the content is below its inset"
    );
    assert_eq!(p.scroll_of(port).1, 0., "the picture acknowledges the top");
}

/// A replacement that gives the scroller a 40-point inset on each side changes its claim at once, while the shown
/// picture, laid out without the inset, is replayed until the replacement is laid out. Replay paints that picture at its
/// own claim: its content stays where it was, scrolls as it did, and acknowledges the app's `scrollTop` it paints.
#[test]
fn a_pending_replacement_leaves_the_shown_picture_at_its_own_claim() {
    let _service = crate::content_region::test_service();
    let mut p = region_from(
        r#"component App
  state title = "old picture"
  state inset = 0
  state top = 0
  action replace
    title = "new picture"
    inset = 40
  action jump
    top = 150
  view
    column width=400 height=500
      button press=replace testId="replace" height=32
        text "Replace"
      view id="owner" width=400 height=200 overflow-x="hidden" overflow-y="hidden"
        scroll id="content" testId="port" width=400 height=200 scrollTop=top -exact-scroll-content-inset=inset
          view height=600
            box testId="marker" height=20
            text title
        text "Preparing" id="pending" position="absolute"
      button press=jump testId="jump" height=32
        text "Jump"
"#,
    );
    p.frame();
    ready(&mut p);
    p.frame();
    let (port, marker) = (id(&p, "port"), id(&p, "marker"));
    let top = |p: &mut Presenter<()>| p.box_of(marker).unwrap().rect.1;
    let present = |p: &mut Presenter<()>| {
        let frame = p.display_frame().expect("a picture");
        assert!(p.display_complete(&frame));
    };
    present(&mut p);
    assert_eq!(top(&mut p), 32.);
    let gate = crate::content_region::test_hooks::next_text();
    let press = |p: &mut Presenter<()>, name: &str| {
        assert!(p.host.dispatch_at(id(p, name), Event::Press, 1.).is_none());
        assert!(p.after_commit().is_none());
    };
    press(&mut p, "replace");
    gate.entered();
    p.frame();
    assert!(p.last_frame_succeeded);
    assert_eq!(top(&mut p), 32., "the shown picture keeps its claim");
    assert_eq!(p.scroll_to(port, (0., 100.)), Some((0., 100.)));
    p.frame();
    assert_eq!(top(&mut p), -68.);
    assert_eq!(p.scroll_of(port).1, 100., "a frame keeps the CSS offset");
    press(&mut p, "jump");
    assert_eq!(
        p.scroll_of(port).1,
        100.,
        "the app's offset waits for its picture"
    );
    present(&mut p);
    assert_eq!(top(&mut p), -118.);
    assert_eq!(
        p.scroll_of(port).1,
        150.,
        "the shown picture acknowledges it"
    );
    drop(gate);
    ready(&mut p);
    p.frame();
    assert_eq!(top(&mut p), -78., "the new picture paints at its own claim");
}
