//! Agent contact lifecycle: synthetic finger tracking through lift, takeover vs
//! declined gestures, pen hover, synchronous down-removal, pointer kind, painted
//! menus, desktop overlays, and scrollbars.
use super::*;
use crate::hatches::{install, Context, Element, Hatches, Input, Phase};
use crate::presenter::PointerKind;
use std::cell::RefCell;

thread_local! {
    static HATCH_LOG: RefCell<Vec<(Phase, i32, i32)>> = const { RefCell::new(Vec::new()) };
    static NAMED_HATCH_LOG: RefCell<Vec<(String, Phase, i32, i32)>> = const { RefCell::new(Vec::new()) };
}

#[derive(Default)]
struct Watch;
impl Hatches for Watch {
    fn element(&mut self, e: &Element, context: &mut Context<'_, Self>) {
        if e.is_new() && e.hatch() == "outer" {
            context.observe(e, |_, input, _| {
                if let Input::Pointer { phase, x, y, .. } = input {
                    HATCH_LOG.with(|log| {
                        log.borrow_mut()
                            .push((*phase, x.round() as i32, y.round() as i32));
                    });
                }
            });
        }
    }
}

#[derive(Default)]
struct NamedWatch;
impl Hatches for NamedWatch {
    fn element(&mut self, e: &Element, context: &mut Context<'_, Self>) {
        if e.is_new() {
            let name = e.hatch().to_owned();
            context.observe(e, move |_, input, _| {
                if let Input::Pointer { phase, x, y, .. } = input {
                    NAMED_HATCH_LOG.with(|log| {
                        log.borrow_mut().push((
                            name.clone(),
                            *phase,
                            x.round() as i32,
                            y.round() as i32,
                        ));
                    });
                }
            });
        }
    }
}

fn boot(source: &str, size: (f32, f32)) -> Presenter<()> {
    let plan = contract::compile(source).unwrap();
    let (p, error) = Presenter::boot_with_fixture_fonts(
        &plan.encode(),
        (),
        size,
        1.,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn parse(s: String) -> serde_json::Value {
    serde_json::from_str(&s).unwrap()
}

fn view(p: &Presenter<()>, name: &str) -> u32 {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

#[test]
fn a_finger_drag_off_a_button_tracks_to_lift_while_cancelling_the_page_target() {
    const SOURCE: &str = r#"component Press
  state count = 0
  state held = false
  state log = ""
  state gone = false
  state hideOnDown = false
  state hideNow = false
  task remove when hideOnDown
    after(5, hide)
  action arm
    hideOnDown = true
  action hide
    gone = true
  action add
    count = count + 1
  action down(e: PointerEvent)
    held = true
    log = `${log}d:${e.pointerType};`
  action hideDown(e: PointerEvent)
    held = true
    log = `${log}d:${e.pointerType};`
    hideNow = true
  action moved(e: PointerEvent)
    log = `${log}m:${e.pointerType};`
  action up(e: PointerEvent)
    held = false
    log = `${log}u:${e.pointerType};`
  action cancel(e: PointerEvent)
    held = false
    log = `${log}c:${e.pointerType};`
  view
    main
      column hatch="outer" testId="save-at" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
        if not gone
          button "Save" testId="save" press=add width=60 height=40
        if not hideNow
          button "Vanish" testId="vanish" press=add pointerdown=hideDown width=60 height=40
      box testId="pad" width=120 height=40 touch-action="none" pointerdown=down pointerup=up
      button "Arm" testId="arm" press=arm
      button "Off" testId="off" disabled=true width=60 height=40
"#;
    // 1) Plain button finger drag (no scroller): cancels button activation past slop while keeping
    // the held pointer path to `pointerup`, keeps replacement hold until scripted lift, reports
    // lift at endpoint, and delivers terminal Phase::Up to hatch observers.
    let mut p = boot(SOURCE, (400., 300.));
    p.set_hatches(Some(install::<Watch>(&["outer"])));
    let _ = p.frame();
    p.first_pixel();
    HATCH_LOG.with(|log| log.borrow_mut().clear());
    let save = view(&p, "save");
    let down = parse(handle(
        &mut p,
        &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":30,"y":20}}"#),
    ));
    assert_eq!(down["contact"], true, "{down}");
    assert_eq!(p.interaction_hold(), Some("pointer"));
    let moved = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":80,"dy":0,"ms":250}"#,
    ));
    assert_eq!(moved["contact"], true, "{moved}");
    assert_eq!(moved["at"], serde_json::json!([110., 20.]));
    assert_eq!(p.interaction_hold(), Some("pointer"));
    let held = parse(handle(&mut p, r#"{"op":"tap","phase":"hold","ms":50}"#));
    assert_eq!(held["contact"], true, "{held}");
    assert_eq!(p.interaction_hold(), Some("pointer"));
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(up["at"], serde_json::json!([110., 20.]));
    assert_eq!(p.interaction_hold(), None);
    let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
    let log = slots["log"].as_str().unwrap();
    assert_eq!(
        (slots["count"].as_f64(), slots["held"].as_bool()),
        (Some(0.), Some(false))
    );
    assert!(
        log.starts_with("d:touch;") && log.contains("m:touch;") && log.ends_with("u:touch;"),
        "{log}"
    );
    assert_eq!(log.matches("u:touch;").count(), 1, "{log}");
    assert!(!log.contains("c:touch;"), "{log}");
    let hatch = HATCH_LOG.with(|log| std::mem::take(&mut *log.borrow_mut()));
    assert_eq!(hatch.first().copied(), Some((Phase::Down, 30, 20)));
    assert_eq!(hatch.last().copied(), Some((Phase::Up, 110, 20)));

    // 2) Synchronous removal during pointerdown (both finger and mouse): accepted down cancels once
    // and finishes cleanly at the endpoint; a refused down returns an error with no contact held.
    for (mouse, kind) in [(false, "touch"), (true, "mouse")] {
        let mut p = boot(SOURCE, (400., 300.));
        let vanish = view(&p, "vanish");
        let flag = if mouse { r#","mouse":true"# } else { "" };
        let down = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{vanish},"x":30,"y":60{flag}}}"#),
        ));
        assert_eq!(down["contact"], true, "mouse={mouse}: {down}");
        assert_eq!(p.interaction_hold(), Some("pointer"));
        let moved = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"move","dx":80,"dy":0,"ms":100{flag}}}"#),
        ));
        assert_eq!(moved["contact"], true, "mouse={mouse}: {moved}");
        assert_eq!(moved["at"], serde_json::json!([110., 60.]));
        let up = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"up"{flag}}}"#),
        ));
        assert_eq!(up["contact"], false, "mouse={mouse}: {up}");
        assert_eq!(up["at"], serde_json::json!([110., 60.]));
        assert_eq!(p.interaction_hold(), None);
        let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
        assert_eq!(slots["count"].as_f64(), Some(0.));
        assert_eq!(slots["log"], format!("d:{kind};d:{kind};c:{kind};"));
    }
    let mut p = boot(SOURCE, (400., 300.));
    let off = view(&p, "off");
    let refused = parse(handle(
        &mut p,
        &format!(r#"{{"op":"tap","phase":"down","id":{off}}}"#),
    ));
    assert_eq!(refused["error"], "contact down did not hit eligible input");
    assert_eq!(p.interaction_hold(), None);

    // 3) Default agent drag delivers pointerType "touch"; explicit `mouse: true` delivers "mouse".
    for (mouse, expected) in [(false, "d:touch;u:touch;"), (true, "d:mouse;u:mouse;")] {
        let mut p = boot(SOURCE, (400., 300.));
        let pad = view(&p, "pad");
        let flag = if mouse { r#","mouse":true"# } else { "" };
        assert_eq!(
            parse(handle(
                &mut p,
                &format!(r#"{{"op":"tap","phase":"down","id":{pad}{flag}}}"#)
            ))["contact"],
            true
        );
        assert_eq!(
            parse(handle(
                &mut p,
                &format!(r#"{{"op":"tap","phase":"move","dx":20,"dy":0,"ms":50{flag}}}"#)
            ))["contact"],
            true
        );
        assert_eq!(
            parse(handle(
                &mut p,
                &format!(r#"{{"op":"tap","phase":"up"{flag}}}"#)
            ))["contact"],
            false
        );
        assert_eq!(
            parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
            expected
        );
        assert_eq!(p.pointer_kind(), PointerKind::Mouse);
    }

    // 4) A pressed child removed by a 5 ms task between down and move keeps its mounted ancestor's
    // drag alive through pointermove and pointerup while suppressing the removed button's press (#2778).
    let mut p = boot(SOURCE, (400., 300.));
    let (save, arm) = (view(&p, "save"), view(&p, "arm"));
    assert!(
        parse(handle(&mut p, &format!(r#"{{"op":"tap","id":{arm}}}"#)))
            .get("error")
            .is_none()
    );
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":30,"y":20}}"#)
        ))["contact"],
        true
    );
    assert!(p.clock(15.).1.is_none());
    let moved = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":50,"dy":0,"ms":16}"#,
    ));
    assert_eq!(moved["contact"], true, "{moved}");
    assert_eq!(moved["at"], serde_json::json!([80., 20.]));
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(up["at"], serde_json::json!([80., 20.]));
    assert_eq!(p.interaction_hold(), None);
    let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
    assert_eq!(
        (
            slots["count"].as_f64(),
            slots["held"].as_bool(),
            slots["log"].as_str()
        ),
        (Some(0.), Some(false), Some("d:touch;m:touch;u:touch;"))
    );
    let again = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":5,"dy":0,"ms":15}"#,
    ));
    assert_eq!(again["error"], "no contact is down");

    // 5) Replacement during an agent contact releases only the synthetic primary press; a physical
    // press without `agent_contact` keeps its hold across replacement.
    let mut p = boot(SOURCE, (400., 300.));
    let save = view(&p, "save");
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":30,"y":20}}"#)
        ))["contact"],
        true
    );
    p.replaced();
    assert_eq!(p.interaction_hold(), None);
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(p.interaction_hold(), None);
    p.pointer_down(30., 20., 1.).unwrap();
    p.replaced();
    assert_eq!(p.interaction_hold(), Some("pointer"));
    p.pointer_up(30., 20., 2.).unwrap();
    assert_eq!(p.interaction_hold(), None);
}

#[test]
fn declined_gesture_preserves_pointer_path_and_hovering_pen_receives_moves() {
    let swipe_app = |action: &str| {
        format!(
            r#"component App
  state swipes = 0
  state log = ""
  action reply
    swipes = swipes + 1
  action down(e: PointerEvent)
    log = `${{log}}d:${{e.pointerType}};`
  action moved(e: PointerEvent)
    log = `${{log}}m:${{e.pointerType}}:${{e.buttons}};`
  action up(e: PointerEvent)
    log = `${{log}}u:${{e.pointerType}};`
  action cancel(e: PointerEvent)
    log = `${{log}}c:${{e.pointerType}};`
  view
    column width=400 height=400
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="{action}" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
      box testId="pad" width=200 height=100 touch-action="auto" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
"#
        )
    };
    // Dragging left or down on `swipe-follow="right"` with no scroller takeover declines the
    // swipe while keeping pointermove and pointerup intact for both mouse and finger (LLP 1057.001 §2).
    for action in ["none", "auto", "pan-y"] {
        for (mouse, kind) in [(false, "touch"), (true, "mouse")] {
            for (dx, dy) in [(-80, 0), (0, 80)] {
                let mut p = boot(&swipe_app(action), (400., 400.));
                let row = view(&p, "row");
                let flag = if mouse { r#","mouse":true"# } else { "" };
                assert_eq!(
                    parse(handle(
                        &mut p,
                        &format!(
                            r#"{{"op":"tap","phase":"down","id":{row},"x":200,"y":50{flag}}}"#
                        )
                    ))["contact"],
                    true
                );
                assert_eq!(
                    parse(handle(
                        &mut p,
                        &format!(
                            r#"{{"op":"tap","phase":"move","dx":{dx},"dy":{dy},"ms":64{flag}}}"#
                        )
                    ))["contact"],
                    true
                );
                assert_eq!(
                    parse(handle(
                        &mut p,
                        &format!(r#"{{"op":"tap","phase":"up"{flag}}}"#)
                    ))["contact"],
                    false
                );
                let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
                let log = slots["log"].as_str().unwrap();
                assert_eq!(slots["swipes"].as_f64(), Some(0.));
                assert!(
                    !log.contains("c:"),
                    "action={action} mouse={mouse} ({dx},{dy}): {log}"
                );
                assert!(
                    log.starts_with(&format!("d:{kind};"))
                        && log.contains(&format!("m:{kind}:1;"))
                        && log.ends_with(&format!("u:{kind};")),
                    "action={action} mouse={mouse} ({dx},{dy}): {log}"
                );
            }
        }
    }

    // Hovering pen receives free `pointermove` (`buttons == 0`); a cancelled pressed pen emits no
    // trailing free moves until lifted; a touch never receives free moves.
    let mut p = boot(&swipe_app("none"), (400., 400.));
    p.set_pointer_kind(PointerKind::Pen);
    p.pointer_move(50., 140., 1.).unwrap();
    p.pointer_down(50., 140., 2.).unwrap();
    p.pointer_cancel(3.).unwrap();
    p.pointer_move(140., 140., 4.).unwrap();
    p.pointer_up(140., 140., 5.).unwrap();
    p.pointer_move(60., 140., 6.).unwrap();
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_move(70., 140., 7.).unwrap();
    let log = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(log, "m:pen:0;d:pen;c:pen;m:pen:0;");
}

#[test]
fn agent_contact_tracks_menus_and_scrollbars_without_releasing_physical_presses() {
    // 1) Open select (both painted menu and desktop overlay): a 1 px mouse drag within option 2 selects it.
    const SELECT: &str = r#"component App
  state picked = "one"
  action choose(v: string)
    picked = v
  view
    column width=300 height=300
      select testId="pick" value=picked change=choose width=160 height=32
        option "One" value="one"
        option "Two" value="two"
"#;
    for overlays in [false, true] {
        let mut p = boot(SELECT, (300., 300.));
        if overlays {
            p.serve_overlays();
        }
        p.frame();
        let pick = view(&p, "pick");
        assert!(
            parse(handle(&mut p, &format!(r#"{{"op":"tap","id":{pick}}}"#)))
                .get("error")
                .is_none()
        );
        p.frame();
        let (x, y) = if overlays {
            let (ox, oy, _, _) = p.brush.top_surface.as_ref().expect("overlay surface").rect;
            let target = p.surface().expect("overlay select menu open").targets[1].rect;
            (ox + target.0 + target.2 / 2., oy + target.1 + target.3 / 2.)
        } else {
            assert!(p.live_painted_menu().is_some());
            let (_, _, _, sh) = p.rect_of(pick).unwrap();
            (40., sh + 48.)
        };
        let down = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{pick},"x":{x},"y":{y},"mouse":true}}"#),
        ));
        assert_eq!(down["contact"], true, "overlays={overlays}: {down}");
        assert_eq!(p.interaction_hold(), Some("pointer"), "overlays={overlays}");
        let moved = parse(handle(
            &mut p,
            r#"{"op":"tap","phase":"move","dx":1,"dy":0,"ms":16,"mouse":true}"#,
        ));
        assert_eq!(moved["contact"], true, "overlays={overlays}: {moved}");
        assert_eq!(moved["at"], serde_json::json!([x + 1., y]));
        let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up","mouse":true}"#));
        assert_eq!(up["contact"], false, "overlays={overlays}: {up}");
        assert_eq!(up["at"], serde_json::json!([x + 1., y]));
        assert_eq!(
            parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["picked"],
            "two",
            "overlays={overlays}"
        );
        assert_eq!(p.interaction_hold(), None, "overlays={overlays}");
    }

    // 2) Scrollbars: physical drag resists refused agent down; agent drag holds replacement & scrolls.
    let mut p = boot(
        "component App\n  view\n    column width=240 height=200 overflow-y=\"auto\" testId=\"list\"\n      box width=240 height=1000 flex-shrink=0\n",
        (240., 200.),
    );
    p.set_scrollbars(false);
    p.frame();
    let bar = p.brush.scrollbars.bars[0];
    let (tx, ty) = (
        bar.thumb.0 + bar.thumb.2 / 2.,
        bar.thumb.1 + bar.thumb.3 / 2.,
    );
    p.pointer_down(tx, ty, 0.).unwrap();
    assert!(p.brush.scrollbars.drag.is_some());
    assert_eq!(p.interaction_hold(), Some("pointer"));
    let refused = parse(handle(&mut p, r#"{"op":"tap","phase":"down","id":999999}"#));
    assert!(refused.get("error").is_some(), "{refused}");
    assert_eq!(p.interaction_hold(), Some("pointer"));
    assert!(p.brush.scrollbars.drag.is_some());
    p.pointer_up(tx, ty, 1.).unwrap();
    assert_eq!(p.interaction_hold(), None);

    let down = parse(handle(
        &mut p,
        &format!(
            r#"{{"op":"tap","phase":"down","id":{},"x":{tx},"y":{ty},"mouse":true}}"#,
            bar.id
        ),
    ));
    assert_eq!(down["contact"], true, "{down}");
    assert_eq!(p.interaction_hold(), Some("pointer"));
    let moved = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":0,"dy":40,"ms":50,"mouse":true}"#,
    ));
    assert_eq!(moved["contact"], true, "{moved}");
    assert!(p.scroll_of(bar.id).1 > 0.);
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up","mouse":true}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(p.interaction_hold(), None);
}

#[test]
fn cancelled_pan_declined_cancel_and_unrelated_addressed_tap_preserve_terminal_events() {
    // 1) Parent `pan` handler removes the dragged child: parent receives `pointercancel` then
    // `panrelease(0, 0)` in order, and the synthetic finger still lifts cleanly at its endpoint.
    const PAN_REMOVE: &str = r#"component App
  state show = true
  state log = ""
  action down(e: PointerEvent)
    log = `${log}down;`
  action panned(dx: number, dy: number)
    log = `${log}pan;`
    show = false
  action cancel(e: PointerEvent)
    log = `${log}cancel;`
  action released(vx: number, vy: number)
    log = `${log}release(${vx},${vy});`
  action up(e: PointerEvent)
    log = `${log}up;`
  view
    column testId="parent" width=300 height=200 pan=panned panrelease=released pointerdown=down pointercancel=cancel pointerup=up touch-action="none"
      if show
        box testId="child" width=100 height=100
"#;
    let mut p = boot(PAN_REMOVE, (300., 200.));
    let child = view(&p, "child");
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{child},"x":50,"y":50}}"#)
        ))["contact"],
        true
    );
    let moved = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":80,"dy":0,"ms":64}"#,
    ));
    assert_eq!(moved["contact"], true, "{moved}");
    assert_eq!(moved["at"], serde_json::json!([130., 50.]));
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(up["at"], serde_json::json!([130., 50.]));
    assert_eq!(p.interaction_hold(), None);
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "down;pan;cancel;release(0,0);"
    );

    // 2) `tap cancel` after a declined `swipe-follow="right"` row with `touch-action="none"`
    // delivers `pointercancel` at the finger's tracked position (120, 50), with and without a
    // hover elsewhere first; so does a real touch's `pointer_cancel`.
    const DECLINED_SWIPE: &str = r#"component App
  state clicks = 0
  state log = ""
  action reply
    log = `${log}swipe;`
  action clicked
    clicks = clicks + 1
  action down(e: PointerEvent)
    log = `${log}d;`
  action up(e: PointerEvent)
    log = `${log}u(${round(e.clientX)},${round(e.clientY)});`
  action cancel(e: PointerEvent)
    log = `${log}c(${round(e.clientX)},${round(e.clientY)});`
  view
    column width=400 height=300
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="none" pointerdown=down pointerup=up pointercancel=cancel
      button "Sibling" testId="sibling" press=clicked width=200 height=50
"#;
    for hover_first in [false, true] {
        let mut p = boot(DECLINED_SWIPE, (400., 300.));
        if hover_first {
            let sibling = view(&p, "sibling");
            assert!(parse(handle(
                &mut p,
                &format!(r#"{{"op":"tap","id":{sibling},"hover":true}}"#)
            ))
            .get("error")
            .is_none());
        }
        let row = view(&p, "row");
        assert_eq!(
            parse(handle(
                &mut p,
                &format!(r#"{{"op":"tap","phase":"down","id":{row},"x":200,"y":50}}"#)
            ))["contact"],
            true
        );
        assert_eq!(
            parse(handle(
                &mut p,
                r#"{"op":"tap","phase":"move","dx":-80,"dy":0,"ms":64}"#
            ))["contact"],
            true
        );
        let cancelled = parse(handle(&mut p, r#"{"op":"tap","phase":"cancel"}"#));
        assert_eq!(
            cancelled["contact"], false,
            "hover={hover_first}: {cancelled}"
        );
        assert_eq!(cancelled["at"], serde_json::json!([120., 50.]));
        assert_eq!(p.interaction_hold(), None);
        assert_eq!(
            parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
            "d;c(120,50);",
            "hover={hover_first}"
        );
    }
    let mut p = boot(DECLINED_SWIPE, (400., 300.));
    let sibling = view(&p, "sibling");
    assert!(parse(handle(
        &mut p,
        &format!(r#"{{"op":"tap","id":{sibling},"hover":true}}"#)
    ))
    .get("error")
    .is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(200., 50., 1.).unwrap();
    p.pointer_move(120., 50., 2.).unwrap();
    p.pointer_cancel(3.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "d;c(120,50);"
    );

    // 3) An unrelated addressed tap on a sibling while a declined swipe's finger is down activates
    // the sibling without dropping `agent_contact`; the original `up` still delivers `pointerup`.
    let mut p = boot(DECLINED_SWIPE, (400., 300.));
    let (row, sibling) = (view(&p, "row"), view(&p, "sibling"));
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{row},"x":200,"y":50}}"#)
        ))["contact"],
        true
    );
    assert_eq!(
        parse(handle(
            &mut p,
            r#"{"op":"tap","phase":"move","dx":-80,"dy":0,"ms":64}"#
        ))["contact"],
        true
    );
    let tapped = parse(handle(&mut p, &format!(r#"{{"op":"tap","id":{sibling}}}"#)));
    assert!(tapped.get("error").is_none(), "{tapped}");
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(up["at"], serde_json::json!([120., 50.]));
    assert_eq!(p.interaction_hold(), None);
    let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
    assert_eq!(slots["clicks"].as_f64(), Some(1.));
    assert_eq!(slots["log"], "d;u(120,50);");
}

#[test]
fn invalidated_pan_preserves_second_android_finger() {
    // A second Android finger held on a sibling survives when the first finger's
    // parent `pan` handler removes its child; only the primary contact gets `pointercancel` +
    // `panrelease(0, 0)`.
    const MULTI_PAN: &str = r#"component App
  state show = true
  state log = ""
  action note(tag: string, e: PointerEvent)
    log = `${log}${tag};`
  action panned(dx: number, dy: number)
    log = `${log}pan;`
    show = false
  action released(vx: number, vy: number)
    log = `${log}release(${vx},${vy});`
  view
    row width=300 height=200
      column testId="parent" width=150 height=200 pan=panned panrelease=released pointerdown=note("p-d") pointercancel=note("p-c") touch-action="none"
        if show
          box testId="child" width=100 height=100
      box testId="sibling" width=150 height=200 pointerdown=note("s-d") pointermove=note("s-m") pointerup=note("s-u") pointercancel=note("s-c")
"#;
    let mut p = boot(MULTI_PAN, (300., 200.));
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(50., 50., 1.).unwrap();
    assert!(crate::presenter::pointer::finger(
        &mut p,
        1,
        0,
        200.,
        50.,
        PointerKind::Touch,
        2.
    ));
    p.pointer_move(130., 50., 3.).unwrap();
    assert!(crate::presenter::pointer::finger(
        &mut p,
        1,
        2,
        215.,
        55.,
        PointerKind::Touch,
        4.
    ));
    assert!(crate::presenter::pointer::finger(
        &mut p,
        1,
        1,
        215.,
        55.,
        PointerKind::Touch,
        5.
    ));
    p.pointer_up(130., 50., 6.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "p-d;s-d;pan;p-c;release(0,0);s-m;s-u;"
    );
}

#[test]
fn declined_auto_swipe_preserves_pointer_path_until_reader_cancels() {
    // Dragging a real Android finger left on a `swipe-follow="right"` row keeps
    // `pointermove` and `pointerup` when no scroller takes over (both `touch-action="auto"` and
    // directional `touch-action="pan-left pan-y"` where RIGHT / finger-left is claimed);
    // the reader's takeover signal (`reader_touch_device(3, ...)`) cancels.
    let swipe_app = |action: &str| {
        format!(
            r#"component App
  state swipes = 0
  state log = ""
  action reply
    swipes = swipes + 1
  action down(e: PointerEvent)
    log = `${{log}}d:${{e.pointerType}};`
  action moved(e: PointerEvent)
    log = `${{log}}m:${{e.pointerType}}:${{e.buttons}};`
  action up(e: PointerEvent)
    log = `${{log}}u:${{e.pointerType}};`
  action cancel(e: PointerEvent)
    log = `${{log}}c:${{e.pointerType}};`
  view
    column width=400 height=300
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="{action}" pointerdown=down pointermove=moved pointerup=up pointercancel=cancel
"#
        )
    };
    for (action, claims) in [
        ("auto", crate::presenter::PanSet::NONE),
        ("pan-left pan-y", crate::presenter::PanSet::RIGHT),
    ] {
        let mut p = boot(&swipe_app(action), (400., 300.));
        p.frame();
        assert_eq!(p.scrollers_at(200., 50.).claims, claims, "{action}");
        p.set_pointer_kind(PointerKind::Touch);
        p.reader_touch_device(0, (200., 50.), "touch", (1., 1.))
            .unwrap();
        p.reader_touch_device(2, (160., 50.), "touch", (2., 2.))
            .unwrap();
        p.reader_touch_device(2, (120., 50.), "touch", (3., 3.))
            .unwrap();
        p.reader_touch_device(1, (120., 50.), "touch", (4., 4.))
            .unwrap();
        let slots = parse(handle(&mut p, r#"{"op":"state"}"#))["slots"].clone();
        assert_eq!(slots["swipes"].as_f64(), Some(0.), "{action}");
        assert_eq!(
            slots["log"], "d:touch;m:touch:1;m:touch:1;u:touch;",
            "{action}"
        );
    }

    let mut p = boot(&swipe_app("pan-y"), (400., 300.));
    p.frame();
    p.set_pointer_kind(PointerKind::Touch);
    p.reader_touch_device(0, (200., 50.), "touch", (1., 1.))
        .unwrap();
    p.reader_touch_device(2, (200., 70.), "touch", (2., 2.))
        .unwrap();
    p.reader_touch_device(3, (200., 70.), "touch", (3., 3.))
        .unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "d:touch;m:touch:1;c:touch;"
    );
}

#[test]
fn synchronous_move_cancel_reports_the_new_sample_position() {
    // A synthetic move whose `pointermove` handler closes an open manual popover
    // dispatches `pointercancel` at the new sample (120), not the previous sample (200).
    const POPOVER_CANCEL: &str = r#"component App
  state open = true
  state log = ""
  action reply
    log = `${log}swipe;`
  action down(e: PointerEvent)
    log = `${log}down(${round(e.clientX)});`
  action moved(e: PointerEvent)
    log = `${log}move(${round(e.clientX)});`
    open = false
  action cancel(e: PointerEvent)
    log = `${log}cancel(${round(e.clientX)});`
  view
    column width=400 height=300
      box testId="row" width=400 height=100 swipe=reply swipe-follow="right" touch-action="none" pointerdown=down pointermove=moved pointercancel=cancel
      button "Show" testId="show" commandfor="note" command="show-popover" width=100 height=40
      if open
        column popover="manual" id="note"
          text "Note"
"#;
    let mut p = boot(POPOVER_CANCEL, (400., 300.));
    p.serve_overlays();
    p.frame();
    let show = view(&p, "show");
    let shown = parse(handle(&mut p, &format!(r#"{{"op":"tap","id":{show}}}"#)));
    assert!(shown.get("error").is_none(), "{shown}");
    p.run_commands(|| ());
    p.frame();
    let row = view(&p, "row");
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{row},"x":200,"y":50}}"#)
        ))["contact"],
        true
    );
    let moved = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":-80,"dy":0,"ms":16}"#,
    ));
    assert_eq!(moved["contact"], true, "{moved}");
    assert_eq!(moved["at"], serde_json::json!([120., 50.]));
    let up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(up["contact"], false, "{up}");
    assert_eq!(up["at"], serde_json::json!([120., 50.]));
    assert_eq!(p.interaction_hold(), None);
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "down(200);move(120);cancel(120);"
    );
}

#[test]
fn cancelled_synthetic_contact_suppresses_sibling_hatch_events() {
    // Pressing a button inside hatch A, removing it with a timer during `hold`,
    // then dragging over sibling hatch B keeps tracking the scripted endpoint
    // while delivering no `Move` or `Up` to hatch B.
    const TWO_HATCHES: &str = r#"component App
  state show = true
  state armed = false
  state count = 0
  task remove when armed
    after(10, hide)
  action arm
    armed = true
  action hide
    show = false
  action add
    count = count + 1
  view
    row width=300 height=120
      column hatch="a" testId="ha" width=150 height=120
        if show
          button "Save" testId="save" press=add width=100 height=60
      column hatch="b" testId="hb" width=150 height=120
        button "Arm" testId="arm" press=arm width=100 height=60
"#;
    for mouse in [false, true] {
        let mut p = boot(TWO_HATCHES, (300., 120.));
        p.set_hatches(Some(install::<NamedWatch>(&["a", "b"])));
        let _ = p.frame();
        p.first_pixel();
        let arm = view(&p, "arm");
        assert!(
            parse(handle(&mut p, &format!(r#"{{"op":"tap","id":{arm}}}"#)))
                .get("error")
                .is_none()
        );
        NAMED_HATCH_LOG.with(|log| log.borrow_mut().clear());
        let save = view(&p, "save");
        let flag = if mouse { r#","mouse":true"# } else { "" };
        let down = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":50,"y":30{flag}}}"#),
        ));
        assert_eq!(down["contact"], true, "mouse={mouse}: {down}");
        let held = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"hold","ms":50{flag}}}"#),
        ));
        assert_eq!(held["contact"], true, "mouse={mouse}: {held}");
        let moved = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"move","dx":160,"dy":0,"ms":64{flag}}}"#),
        ));
        assert_eq!(moved["contact"], true, "mouse={mouse}: {moved}");
        assert_eq!(moved["at"], serde_json::json!([210., 30.]));
        let up = parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"up"{flag}}}"#),
        ));
        assert_eq!(up["contact"], false, "mouse={mouse}: {up}");
        assert_eq!(up["at"], serde_json::json!([210., 30.]));
        assert_eq!(p.interaction_hold(), None, "mouse={mouse}");
        let log = NAMED_HATCH_LOG.with(|log| std::mem::take(&mut *log.borrow_mut()));
        assert_eq!(
            log,
            vec![
                ("a".to_owned(), Phase::Down, 50, 30),
                ("a".to_owned(), Phase::Cancel, 50, 30),
            ],
            "mouse={mouse}"
        );
        // After lift, a free hovering mouse move reaches hatch B again.
        p.set_pointer_kind(PointerKind::Mouse);
        p.pointer_move(210., 30., 200.).unwrap();
        let after = NAMED_HATCH_LOG.with(|log| std::mem::take(&mut *log.borrow_mut()));
        assert_eq!(
            after,
            vec![("b".to_owned(), Phase::Move, 210, 30)],
            "mouse={mouse}"
        );
    }
}

#[test]
fn physical_primary_press_retires_synthetic_contact_without_losing_new_owner() {
    // 1) Dragging a synthetic finger off Save, then grabbing a scrollbar with a
    // physical mouse press retires the synthetic contact: a later `tap up`
    // acknowledges retirement without releasing or jumping the scrollbar drag.
    const WITH_SCROLLBAR: &str = r#"component App
  state count = 0
  state other = 0
  action add
    count = count + 1
  action addOther
    other = other + 1
  view
    column width=240 height=260
      row width=240 height=50
        button "Save" testId="save" press=add width=80 height=40
        button "Other" testId="other" press=addOther width=80 height=40
      column width=240 height=200 overflow-y="auto" testId="list"
        box width=240 height=1000 flex-shrink=0
"#;
    let mut p = boot(WITH_SCROLLBAR, (240., 260.));
    p.set_scrollbars(false);
    p.frame();
    let bar = p.brush.scrollbars.bars[0];
    let (tx, ty) = (
        bar.thumb.0 + bar.thumb.2 / 2.,
        bar.thumb.1 + bar.thumb.3 / 2.,
    );
    let save = view(&p, "save");
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":40,"y":20}}"#)
        ))["contact"],
        true
    );
    assert_eq!(
        parse(handle(
            &mut p,
            r#"{"op":"tap","phase":"move","dx":80,"dy":0,"ms":64}"#
        ))["contact"],
        true
    );
    assert!(p.contact_position().is_none());
    p.pointer_down(tx, ty, 100.).unwrap();
    p.pointer_move(tx, ty + 30., 110.).unwrap();
    let mid = p.scroll_of(bar.id).1;
    assert!(mid > 0., "physical scrollbar drag moved offset: {mid}");
    assert!(p.brush.scrollbars.drag.is_some());
    let late_move = parse(handle(
        &mut p,
        r#"{"op":"tap","phase":"move","dx":10,"dy":0,"ms":16}"#,
    ));
    assert_eq!(late_move["error"], "no contact is down");
    assert_eq!(p.scroll_of(bar.id).1, mid);
    let late_up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(late_up["contact"], false, "{late_up}");
    assert!(late_up["at"].is_null(), "{late_up}");
    let late_cancel = parse(handle(&mut p, r#"{"op":"tap","phase":"cancel"}"#));
    assert_eq!(late_cancel["contact"], false, "{late_cancel}");
    assert!(late_cancel["at"].is_null(), "{late_cancel}");
    assert_eq!(p.scroll_of(bar.id).1, mid);
    assert!(p.brush.scrollbars.drag.is_some());
    assert_eq!(p.interaction_hold(), Some("pointer"));
    p.pointer_move(tx, ty + 80., 120.).unwrap();
    assert!(
        p.scroll_of(bar.id).1 > mid,
        "physical scrollbar drag continues after late synthetic up: {} vs {mid}",
        p.scroll_of(bar.id).1
    );
    p.pointer_up(tx, ty + 80., 130.).unwrap();
    assert_eq!(p.interaction_hold(), None);

    // 2) Physical primary press on a sibling button after a synthetic drag off Save
    // also ignores the later synthetic `tap up` until the physical press lifts.
    let mut p = boot(WITH_SCROLLBAR, (240., 260.));
    p.frame();
    let (save, other) = (view(&p, "save"), view(&p, "other"));
    let (ox, oy, ow, oh) = p.rect_of(other).unwrap();
    assert_eq!(
        parse(handle(
            &mut p,
            &format!(r#"{{"op":"tap","phase":"down","id":{save},"x":40,"y":20}}"#)
        ))["contact"],
        true
    );
    assert_eq!(
        parse(handle(
            &mut p,
            r#"{"op":"tap","phase":"move","dx":80,"dy":0,"ms":64}"#
        ))["contact"],
        true
    );
    p.pointer_down(ox + ow / 2., oy + oh / 2., 100.).unwrap();
    let late_up = parse(handle(&mut p, r#"{"op":"tap","phase":"up"}"#));
    assert_eq!(late_up["contact"], false, "{late_up}");
    assert!(late_up["at"].is_null(), "{late_up}");
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["other"],
        0.
    );
    assert_eq!(p.interaction_hold(), Some("pointer"));
    p.pointer_up(ox + ow / 2., oy + oh / 2., 110.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["other"],
        1.
    );
    assert_eq!(p.interaction_hold(), None);
}

#[test]
fn held_middle_mouse_button_moves_onto_pointermove_sibling_while_cancelled_stays_silent() {
    // Holding the middle mouse button over a box with no pointer handlers and
    // moving onto a sibling with `pointermove` still delivers moves, while a
    // cancelled held button stays silent until released.
    const SIBLINGS: &str = r#"component App
  state log = ""
  action down(e: PointerEvent)
    log = `${log}d;`
  action moved(e: PointerEvent)
    log = `${log}m;`
  action cancel(e: PointerEvent)
    log = `${log}c;`
  view
    row width=200 height=100
      box testId="plain" width=100 height=100
      box testId="listen" width=100 height=100 pointerdown=down pointermove=moved pointercancel=cancel
"#;
    let mut p = boot(SIBLINGS, (200., 100.));
    p.frame();
    // Middle button down on unlistening box -> move onto listening sibling delivers a move.
    p.pointer_aux(4, true, 50., 50., 1.);
    p.pointer_move(150., 50., 2.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "m;"
    );
    p.pointer_aux(4, false, 150., 50., 3.);

    // Middle button down on listening box -> Escape cancels it -> moving while
    // still held delivers no trailing move until the button releases.
    p.pointer_aux(4, true, 150., 50., 4.);
    p.pointer_abandoned(5.).unwrap();
    p.pointer_move(160., 50., 6.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "m;d;c;"
    );
    p.pointer_aux(4, false, 160., 50., 7.);
    p.pointer_move(170., 50., 8.).unwrap();
    assert_eq!(
        parse(handle(&mut p, r#"{"op":"state"}"#))["slots"]["log"],
        "m;d;c;m;"
    );
}
