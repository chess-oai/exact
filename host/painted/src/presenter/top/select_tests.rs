//! A select's menu as the top layer's (`top/select.rs`): where a shell
//! presents the top layer, as Android's windows and Windows' overlays do,
//! a select opens a surface of its options, which chooses, dismisses, takes
//! the select-only combobox's keys and is a listbox to assistive technology.
use super::*;
use crate::presenter::access::{act, flag, role};
use std::path::PathBuf;

/// A select with a disabled option, wider than its menu would be, then a
/// button.
const PICK: &str = r#"component App
  state pick = "a"
  state log = ""
  action choose(v: string)
    pick = v
    log = `${log}${v} `
  view
    column
      select value=pick change=choose testId="pick" width=260
        option "Alpha" value="a"
        option "Beta" value="b" disabled=true
        option "Gamma" value="c"
      button testId="after"
        text "after"
"#;

/// The CPU painter standing in for a shell's: it paints each surface, and
/// says nothing of it.
struct Paints;
impl SurfacePainter for Paints {
    fn record(
        &mut self,
        size: (f32, f32),
        scale: f32,
        paint: &mut dyn FnMut(&mut dyn Backend),
    ) -> Vec<u32> {
        let mut raster = crate::raster::Raster::transparent();
        raster.begin(size.0, size.1, scale);
        paint(&mut raster);
        raster.finish().unwrap();
        Vec::new()
    }
}

/// The two hosts that present the top layer: Android's shell makes
/// windows, and Windows overlays the page.
const HOSTS: [&str; 2] = ["android", "windows"];

/// `source` on `host`, with its select focused.
fn boot(source: &str, host: &str, viewport: (f32, f32)) -> (Presenter<()>, ViewId) {
    let mut p = boot_presenter(&crate::test_plan(source), host, viewport);
    let id = named(&p, "pick");
    assert!(p.set_focus(Some(id), p.host.now()).is_none());
    (p, id)
}

fn boot_presenter(plan: &[u8], host: &str, viewport: (f32, f32)) -> Presenter<()> {
    let (mut p, error) =
        Presenter::boot_with(plan, (), viewport, 1., PathBuf::new(), PainterChoice::Cpu).unwrap();
    assert!(error.is_none(), "{error:?}");
    match host {
        "android" => {
            p.serve_requests();
            p.serve_windows(Box::new(Paints));
        }
        "windows" => p.serve_overlays(),
        "neutral" => assert!(p.neutral_alerts()),
        _ => panic!("unknown host {host}"),
    }
    p.frame();
    p
}

fn named(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn node_key(p: &Presenter<()>, name: &str) -> NodeKey {
    p.host.kernel().node(named(p, name)).unwrap().key
}

fn slot(p: &Presenter<()>, name: &str) -> String {
    p.host.runner().slot(name).unwrap().as_str().unwrap().into()
}

fn key(p: &mut Presenter<()>, name: &str) {
    p.key_down(name, p.host.now());
}

fn hw_key(p: &mut Presenter<()>, code: &str, name: &str) {
    p.hardware_key(code, name, true, false);
    p.hardware_key(code, name, false, false);
}

fn json(r: Result<String, String>) -> serde_json::Value {
    serde_json::from_str(&r.unwrap()).unwrap()
}

fn dispatch_press(p: &mut Presenter<()>, name: &str) {
    let id = named(p, name);
    assert!(p.host.dispatch_at(id, Event::Press, p.host.now()).is_none());
    assert!(p.after_commit().is_none());
    settle(p);
}

const HOLDER: &str = r##"component App
  state value = "a"
  state events = ""
  state toggles = ""
  action inputValue(v: string)
    events = `${events}input:${v} `
  action changeValue(v: string)
    value = v
    events = `${events}change:${v} `
  action toggled(e: ToggleEvent)
    toggles = `${toggles}${e.newState} `
  action closed
    toggles = `${toggles}close `
  action show
    SHOW("holder")
  action hide
    HIDE("holder")
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Open" press=show testId="open" width=100 height=32
      select value=value input=inputValue change=changeValue testId="outside" width=100 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
      button "Shut" press=hide testId="shut"
      HOLDER id="holder" testId="holder" width=180 padding=0 background-color="#ffffff"
        select value=value input=inputValue change=changeValue testId="pick" width=160 height=32
          option "Alpha" value="a"
          option "Beta" value="b"
"##;

fn holder_plan(modal: bool) -> Vec<u8> {
    crate::test_plan(&holder_source(modal))
}

fn holder_source(modal: bool) -> String {
    let (tag, show, hide) = if modal {
        ("dialog close=closed", "showModal", "close")
    } else {
        (
            r#"column popover="auto" toggle=toggled"#,
            "showPopover",
            "hidePopover",
        )
    };
    HOLDER
        .replace("HOLDER", tag)
        .replace("SHOW", show)
        .replace("HIDE", hide)
}

fn settle(p: &mut Presenter<()>) {
    p.run_commands(|| ());
    p.frame();
}

fn open_holder(p: &mut Presenter<()>, host: &str, modal: bool) -> NodeKey {
    let holder = node_key(p, "holder");
    if host == "android" && !modal {
        let now = p.host.now();
        assert!(p.alert_present(Some(holder), "holder", None, None, false, now));
    } else {
        p.tap(named(p, "open")).unwrap();
    }
    settle(p);
    assert_eq!(p.alert_mode(holder), Some(modal), "{host}");
    holder
}

fn click(p: &mut Presenter<()>, x: f32, y: f32) {
    let now = p.host.now();
    p.pointer_down(x, y, now).unwrap();
    p.pointer_up(x, y, now + 1.).unwrap();
}

fn painted_beta(p: &Presenter<()>) -> (f32, f32) {
    let menu = p.menu_paint().unwrap();
    (
        menu.rect.0 + menu.rect.2 / 2.,
        menu.rect.1 + crate::paint::control::MENU_PAD + 1.5 * menu.row,
    )
}

fn list_owner(p: &Presenter<()>, host: &str) -> Option<ViewId> {
    if host == "neutral" {
        p.menu
    } else {
        p.select_surface()
    }
}

fn open_list(p: &mut Presenter<()>, select: ViewId, host: &str) {
    let (x, y) = p.box_of(select).unwrap().center();
    click(p, x, y);
    settle(p);
    assert_eq!(list_owner(p, host), Some(select), "{host}: list opens");
}

fn choose_second_row(p: &mut Presenter<()>, host: &str) {
    if host == "neutral" {
        let (x, y) = painted_beta(p);
        click(p, x, y);
        return;
    }
    let open = p.top.open.as_ref().unwrap();
    let (x, y, w, h) = open.layout.targets[1].rect;
    let (x, y) = (x + w / 2., y + h / 2.);
    if host == "android" {
        let (serial, now) = (open.serial, p.host.now());
        p.surface_tool(serial, 0, (x, y), 1, now);
        p.surface_tool(serial, 1, (x, y), 1, now + 1.);
    } else {
        let [left, top, ..] = open.frame;
        click(p, left as f32 + x, top as f32 + y);
    }
}

fn select_keeps_its_holder(host: &str, modal: bool) {
    let mut p = boot_presenter(&holder_plan(modal), host, (360., 400.));
    let holder = open_holder(&mut p, host, modal);
    let select = named(&p, "pick");
    let case = format!("{host}, modal={modal}");
    let toggles = if modal { "" } else { "open " };
    for ending in ["outside press", "Escape", "Back", "BrowserBack", "choose"] {
        open_list(&mut p, select, host);
        assert_eq!(p.alert_mode(holder), Some(modal), "{case}: list open");
        assert_eq!(slot(&p, "toggles"), toggles, "{case}: list open");
        assert_eq!(slot(&p, "events"), "", "{case}: list open");
        match ending {
            "outside press" if host == "android" => {
                let serial = p.surface().unwrap().serial;
                p.surface_tool(serial, event::DISMISSED, (0., 0.), 0, p.host.now());
            }
            "outside press" => click(&mut p, 10., 340.),
            "Escape" => hw_key(&mut p, "Escape", "Escape"),
            "Back" => assert!(p.system_back(p.host.now())),
            "BrowserBack" => hw_key(&mut p, "BrowserBack", "BrowserBack"),
            "choose" => choose_second_row(&mut p, host),
            _ => unreachable!(),
        }
        settle(&mut p);
        assert!(
            p.menu.is_none() && p.surface().is_none(),
            "{case}: {ending}"
        );
        assert_eq!(p.alert_mode(holder), Some(modal), "{case}: {ending}");
        assert_eq!(slot(&p, "toggles"), toggles, "{case}: {ending}");
        assert_eq!(p.focus(), Some(select), "{case}: {ending}");
        let (val, ev) = if ending == "choose" {
            ("b", "input:b change:b ")
        } else {
            ("a", "")
        };
        assert!(
            slot(&p, "value") == val && slot(&p, "events") == ev,
            "{case}: {ending}"
        );
    }
}

/// Generated state-machine bar exercising the select-list ownership rule across
/// every transition on neutral, overlay, and windows (including all Round 1–6
/// regressions: inert modal shortcut, keyboard Space outside auto card,
/// blur+close/replace without refocusing, display:none/disabled retirement,
/// and holder/manual preservation).
fn select_ownership_model(host: &str) {
    const MODEL: &str = r##"component App
  state val = "a"
  state ev = ""
  state autoT = ""
  state manT = ""
  state dlgT = ""
  state focusLog = ""
  state hidden = false
  state off = false
  action inp(v: string)
    ev = `${ev}i:${v} `
  action ch(v: string)
    val = v
    ev = `${ev}c:${v} `
  action onAuto(e: ToggleEvent)
    autoT = `${autoT}${e.newState} `
  action onMan(e: ToggleEvent)
    manT = `${manT}${e.newState} `
  action onDlgClose
    dlgT = `${dlgT}close `
  action onFocus
    focusLog = `${focusLog}F`
  action onBlur
    focusLog = `${focusLog}B`
  action showAuto
    showPopover("auto")
  action hideAuto
    hidePopover("auto")
  action blurCloseAuto
    blur("in-auto")
    hidePopover("auto")
  action showMan
    showPopover("man")
  action showMod
    showModal("modal")
  action hideMod
    close("modal")
  action blurCloseMod
    blur("in-modal")
    close("modal")
  action blurReplaceMod
    blur("in-modal")
    showModal("next")
  action toggleHide
    hidden = !hidden
  action toggleOff
    off = !off
  view
    column width="100%" height="100%" align-items="flex-start"
      row
        button "Auto" press=showAuto testId="open-auto" width=50 height=28
        button "Man" press=showMan testId="open-man" width=50 height=28
        button "Mod" press=showMod aria-keyshortcuts="Control+M" testId="open-modal" width=50 height=28
      select id="outside" value=val input=inp change=ch testId="outside" width=120 height=28
        option "Alpha" value="a"
        option "Beta" value="b"
      button "HideAuto" press=hideAuto testId="hide-auto" width=1 height=1
      button "BlurAuto" press=blurCloseAuto testId="blur-auto" width=1 height=1
      button "HideMod" press=hideMod testId="hide-modal" width=1 height=1
      button "BlurClose" press=blurCloseMod testId="blur-close" width=1 height=1
      button "BlurReplace" press=blurReplaceMod testId="blur-replace" width=1 height=1
      button "ToggleHide" press=toggleHide testId="toggle-hide" width=1 height=1
      button "ToggleOff" press=toggleOff testId="toggle-off" width=1 height=1
      column id="auto" popover="auto" toggle=onAuto testId="auto" width=160 height=60 background-color="#ffffff"
        select id="in-auto" value=val input=inp change=ch focus=onFocus blur=onBlur testId="in-auto" width=140 height=28
          option "Alpha" value="a"
          option "Beta" value="b"
      column id="man" popover="manual" toggle=onMan testId="man" width=160 height=60 background-color="#ffffff"
        select id="in-man" value=val input=inp change=ch testId="in-man" width=140 height=28
          option "Alpha" value="a"
          option "Beta" value="b"
      dialog id="modal" close=onDlgClose testId="modal" width=180 height=90 background-color="#ffffff"
        button "Close" press=hideMod testId="close-modal" width=80 height=28
        select id="in-modal" value=val input=inp change=ch focus=onFocus blur=onBlur testId="in-modal" width=140 height=28 display=(hidden ? "none" : "block") disabled=off
          option "Alpha" value="a"
          option "Beta" value="b"
      dialog id="next" testId="next" width=160 height=60 background-color="#ffffff"
        button "Done" testId="done" width=80 height=28
"##;
    #[derive(Clone, Copy, Debug)]
    enum Op {
        OpenPop(&'static str, &'static str),
        Press(&'static str),
        ShortcutModal,
        OpenSelect(&'static str, bool),
        TabToOutsideSpace,
        Key(&'static str),
        Back,
        Choose,
    }
    use Op::*;
    let plan = crate::test_plan(MODEL);
    let run_op = |p: &mut Presenter<()>, op: Op| match op {
        OpenPop(k_name, btn) => {
            if host == "android" {
                let k = node_key(p, k_name);
                assert!(p.alert_present(Some(k), k_name, None, None, false, p.host.now()));
                settle(p);
            } else {
                dispatch_press(p, btn);
            }
        }
        Press(btn) => dispatch_press(p, btn),
        ShortcutModal => {
            p.hardware_key("ControlLeft", "Control", true, false);
            hw_key(p, "KeyM", "m");
            p.hardware_key("ControlLeft", "Control", false, false);
            settle(p);
        }
        OpenSelect(target, by_key) => {
            let id = named(p, target);
            if by_key {
                let _ = p.set_focus(Some(id), p.host.now());
                if p.focus() == Some(id) {
                    hw_key(p, "Space", " ");
                    settle(p);
                }
            } else if let Some(b) = p.box_of(id) {
                let (x, y) = b.center();
                click(p, x, y);
                settle(p);
            }
        }
        TabToOutsideSpace => {
            let outside = named(p, "outside");
            for _ in 0..8 {
                if p.focus() == Some(outside) {
                    break;
                }
                hw_key(p, "Tab", "Tab");
            }
            if p.focus() == Some(outside) {
                hw_key(p, "Space", " ");
                settle(p);
            }
        }
        Key(k) => {
            hw_key(p, k, k);
            settle(p);
        }
        Back => {
            let _ = p.system_back(p.host.now());
            settle(p);
        }
        Choose => {
            choose_second_row(p, host);
            settle(p);
        }
    };

    // 1. Page select open -> modal opens -> list retires and old Beta click does not commit.
    {
        let mut p = boot_presenter(&plan, host, (360., 400.));
        let modal_k = node_key(&p, "modal");
        let outside = named(&p, "outside");
        open_list(&mut p, outside, host);
        let old_beta = (host == "neutral").then(|| painted_beta(&p));
        let open_m = if host == "neutral" {
            ShortcutModal
        } else {
            Press("open-modal")
        };
        run_op(&mut p, open_m);
        assert!(p.alert_mode(modal_k) == Some(true) && list_owner(&p, host).is_none());
        if let Some((bx, by)) = old_beta {
            click(&mut p, bx, by);
            settle(&mut p);
            assert!(slot(&p, "val") == "a" && slot(&p, "ev").is_empty());
        }
    }
    // 2. Pointer vs keyboard (Tab+Space) outside auto card give identical closed toggle
    //    while keeping manual popover open; Space inside auto card keeps auto card open.
    for via_key in [false, true] {
        let mut p = boot_presenter(&plan, host, (360., 400.));
        let (auto_k, man_k) = (node_key(&p, "auto"), node_key(&p, "man"));
        run_op(&mut p, OpenPop("man", "open-man"));
        run_op(&mut p, OpenPop("auto", "open-auto"));
        run_op(&mut p, OpenSelect("in-auto", true));
        assert_eq!(list_owner(&p, host), Some(named(&p, "in-auto")));
        assert_eq!(p.alert_mode(auto_k), Some(false));
        run_op(&mut p, Key("Escape"));
        let op = if via_key {
            TabToOutsideSpace
        } else {
            OpenSelect("outside", false)
        };
        run_op(&mut p, op);
        assert_eq!(list_owner(&p, host), Some(named(&p, "outside")));
        assert!(p.alert_mode(auto_k).is_none() && slot(&p, "autoT") == "open closed ");
        assert!(p.alert_mode(man_k) == Some(false) && slot(&p, "manT") == "open ");
    }
    // 3. Blur then close/replace holder never emits a second focus/blur on the select.
    for (btn, is_modal, replace) in [
        ("blur-close", true, false),
        ("blur-replace", true, true),
        ("blur-auto", false, false),
    ] {
        let mut p = boot_presenter(&plan, host, (360., 400.));
        let opener = named(&p, "open-modal");
        assert!(p.set_focus(Some(opener), p.host.now()).is_none());
        let (holder_k, sel) = if is_modal {
            run_op(&mut p, Press("open-modal"));
            (node_key(&p, "modal"), named(&p, "in-modal"))
        } else {
            run_op(&mut p, OpenPop("auto", "open-auto"));
            (node_key(&p, "auto"), named(&p, "in-auto"))
        };
        open_list(&mut p, sel, host);
        assert_eq!(slot(&p, "focusLog"), "F");
        run_op(&mut p, Press(btn));
        assert!(list_owner(&p, host).is_none() && p.alert_mode(holder_k).is_none());
        assert_eq!(slot(&p, "focusLog"), "FB", "{host} {btn}");
        if replace {
            assert_eq!(p.alert_mode(node_key(&p, "next")), Some(true));
            run_op(&mut p, Back);
        }
        if is_modal {
            assert_eq!(p.focus(), Some(opener), "{host} {btn}");
        }
    }
    // 4. `display: none` retires the list without refocusing and lets Close run on first click.
    {
        let mut p = boot_presenter(&plan, host, (360., 400.));
        let modal_k = node_key(&p, "modal");
        run_op(&mut p, Press("open-modal"));
        let in_modal = named(&p, "in-modal");
        open_list(&mut p, in_modal, host);
        let stale = (host != "neutral").then(|| {
            let open = p.top.open.as_ref().unwrap();
            let (x, y, w, h) = open.layout.targets[1].rect;
            if host == "android" {
                (Some(open.serial), x + w / 2., y + h / 2.)
            } else {
                let [l, t, ..] = open.frame;
                (None, l as f32 + x + w / 2., t as f32 + y + h / 2.)
            }
        });
        run_op(&mut p, Press("toggle-hide"));
        assert!(list_owner(&p, host).is_none() && p.focus().is_none());
        if let Some((serial, x, y)) = stale {
            if let Some(serial) = serial {
                let now = p.host.now();
                p.surface_tool(serial, 0, (x, y), 1, now);
                p.surface_tool(serial, 1, (x, y), 1, now + 1.);
            } else {
                click(&mut p, x, y);
            }
            settle(&mut p);
            assert_eq!(slot(&p, "val"), "a");
        }
        let (x, y) = p.box_of(named(&p, "close-modal")).unwrap().center();
        click(&mut p, x, y);
        settle(&mut p);
        assert!(p.alert_mode(modal_k).is_none() && slot(&p, "dlgT") == "close ");
    }

    // 5. Generated multi-step matrix asserting universal ownership invariants after every step.
    let setups: &[&[Op]] = &[
        &[OpenPop("auto", "open-auto")],
        &[OpenPop("man", "open-man"), OpenPop("auto", "open-auto")],
        &[Press("open-modal")],
        &[OpenPop("man", "open-man"), Press("open-modal")],
    ];
    let opens = [
        OpenSelect("outside", false),
        OpenSelect("outside", true),
        TabToOutsideSpace,
        OpenSelect("in-auto", true),
        OpenSelect("in-modal", false),
        OpenSelect("in-modal", true),
    ];
    let follows = [
        Press("hide-auto"),
        Press("hide-modal"),
        Press("blur-close"),
        Press("blur-replace"),
        ShortcutModal,
        Press("toggle-hide"),
        Press("toggle-off"),
        Key("Escape"),
        Back,
        Key("BrowserBack"),
        Choose,
    ];
    for (si, setup) in setups.iter().enumerate() {
        for &open_op in &opens {
            for &follow in &follows {
                let mut p = boot_presenter(&plan, host, (360., 400.));
                let (auto_k, man_k, modal_k) = (
                    node_key(&p, "auto"),
                    node_key(&p, "man"),
                    node_key(&p, "modal"),
                );
                let open_step = setup.len();
                for (step, op) in setup.iter().copied().chain([open_op, follow]).enumerate() {
                    let man_before = p.alert_mode(man_k).is_some();
                    let focus_before = slot(&p, "focusLog").len();
                    let expected_open = (step == open_step).then(|| {
                        let (auto_o, modal_o) = (
                            p.alert_mode(auto_k).is_some(),
                            p.alert_mode(modal_k).is_some(),
                        );
                        match open_op {
                            OpenSelect("outside", _) | TabToOutsideSpace if modal_o => {
                                (None, auto_o, true)
                            }
                            OpenSelect("outside", _) | TabToOutsideSpace => {
                                (Some(named(&p, "outside")), false, false)
                            }
                            OpenSelect("in-auto", _) if auto_o && !modal_o => {
                                (Some(named(&p, "in-auto")), true, false)
                            }
                            OpenSelect("in-modal", _) if modal_o => {
                                (Some(named(&p, "in-modal")), auto_o, true)
                            }
                            _ => (None, auto_o, modal_o),
                        }
                    });
                    let before_follow = (step == open_step + 1).then(|| {
                        (
                            list_owner(&p, host),
                            p.alert_mode(auto_k).is_some(),
                            p.alert_mode(modal_k).is_some(),
                        )
                    });
                    if !matches!(op, Choose) || matches!(before_follow, Some((Some(_), ..))) {
                        run_op(&mut p, op);
                    }
                    let ctx = format!("{host} s{si} {open_op:?}->{follow:?} #{step}");
                    if let Some((exp_owner, exp_auto, exp_modal)) = expected_open {
                        assert_eq!(list_owner(&p, host), exp_owner, "{ctx}");
                        assert_eq!(
                            (
                                p.alert_mode(auto_k).is_some(),
                                p.alert_mode(modal_k).is_some(),
                            ),
                            (exp_auto, exp_modal),
                            "{ctx}"
                        );
                        if let Some(owner) = exp_owner {
                            assert_eq!(p.focus(), Some(owner), "{ctx}");
                        }
                    }
                    if let Some((had_owner, had_auto, had_modal)) = before_follow {
                        match op {
                            Choose => {
                                assert_eq!(
                                    (
                                        list_owner(&p, host),
                                        p.alert_mode(auto_k).is_some(),
                                        p.alert_mode(modal_k).is_some(),
                                    ),
                                    (None, had_auto, had_modal),
                                    "{ctx}"
                                );
                                let (v, e) = if had_owner.is_some() {
                                    ("b", "i:b c:b ")
                                } else {
                                    ("a", "")
                                };
                                assert_eq!(
                                    (slot(&p, "val").as_str(), slot(&p, "ev").as_str()),
                                    (v, e),
                                    "{ctx}"
                                );
                                if let Some(owner) = had_owner {
                                    assert_eq!(p.focus(), Some(owner), "{ctx}");
                                }
                            }
                            Key("Escape") | Back | Key("BrowserBack") if had_owner.is_some() => {
                                assert_eq!(
                                    (
                                        list_owner(&p, host),
                                        p.alert_mode(auto_k).is_some(),
                                        p.alert_mode(modal_k).is_some(),
                                        p.focus(),
                                    ),
                                    (None, had_auto, had_modal, had_owner),
                                    "{ctx}"
                                );
                                assert!(
                                    slot(&p, "val") == "a" && slot(&p, "ev").is_empty(),
                                    "{ctx}"
                                );
                            }
                            Press("hide-auto") => {
                                let exp = had_owner.filter(|&o| o != named(&p, "in-auto"));
                                assert_eq!(list_owner(&p, host), exp, "{ctx}");
                            }
                            Press("hide-modal" | "blur-close" | "toggle-hide" | "toggle-off") => {
                                let exp = had_owner.filter(|&o| o != named(&p, "in-modal"));
                                assert_eq!(list_owner(&p, host), exp, "{ctx}");
                            }
                            Press("blur-replace") => {
                                assert_eq!(list_owner(&p, host), None, "{ctx}")
                            }
                            ShortcutModal if host == "neutral" => {
                                let exp = had_owner.filter(|&o| o == named(&p, "in-modal"));
                                assert_eq!(list_owner(&p, host), exp, "{ctx}");
                            }
                            _ => {}
                        }
                    }
                    if let Some(owner) = p.select_list_owner() {
                        assert!(
                            p.select_list_allowed(owner) && p.alert_allows(owner),
                            "{ctx}"
                        );
                    }
                    if man_before
                        && matches!(
                            op,
                            OpenSelect(..) | TabToOutsideSpace | Key(_) | Back | Choose
                        )
                    {
                        assert_eq!(p.alert_mode(man_k), Some(false), "{ctx}");
                    }
                    if matches!(op, Press("blur-close" | "blur-replace")) {
                        assert!(!slot(&p, "focusLog")[focus_before..].contains('F'), "{ctx}");
                    }
                    if matches!(op, OpenSelect("outside", _) | TabToOutsideSpace)
                        && p.alert_mode(modal_k).is_none()
                    {
                        assert_eq!(p.alert_mode(auto_k), None, "{ctx}");
                    }
                }
            }
        }
    }
}

fn select_holder_addressed_and_shortcut_checks(host: &str) {
    // Addressed outside reveal + tap under modal closes only the list.
    let mut source = holder_source(true);
    if host == "neutral" {
        source = source.replace(
            "dialog close=closed",
            r#"dialog close=closed closedby="any""#,
        );
    }
    let mut p = boot_presenter(&crate::test_plan(&source), host, (360., 400.));
    let holder = open_holder(&mut p, host, true);
    let select = named(&p, "pick");
    open_list(&mut p, select, host);
    let outside = named(&p, "outside");
    assert_eq!(json(p.reveal(outside))["scrolled"], false, "{host}");
    assert_eq!(json(p.tap(outside))["tapped"], outside, "{host}");
    settle(&mut p);
    assert!(list_owner(&p, host).is_none() && p.alert_mode(holder) == Some(true));
    assert!(p.focus() == Some(select) && slot(&p, "events").is_empty());

    // Hardware Escape closes the list before a dialog `aria-keyshortcuts="Escape"` button.
    let esc_src = holder_source(true).replace(
        "        select value=value",
        "        button \"Close\" press=hide aria-keyshortcuts=\"Escape\" testId=\"close\" width=100 height=32\n        select value=value",
    );
    let mut p = boot_presenter(&crate::test_plan(&esc_src), host, (360., 400.));
    let holder = open_holder(&mut p, host, true);
    let select = named(&p, "pick");
    open_list(&mut p, select, host);
    hw_key(&mut p, "Escape", "Escape");
    settle(&mut p);
    assert!(list_owner(&p, host).is_none() && p.alert_mode(holder) == Some(true));
    assert_eq!(p.focus(), Some(select));
    hw_key(&mut p, "Escape", "Escape");
    settle(&mut p);
    assert!(p.alert_mode(holder).is_none() && slot(&p, "toggles") == "close ");

    // Hidden `display: none` outside target is refused without closing the list.
    let ghost_src = holder_source(true).replace(
        "      button \"Shut\" press=hide testId=\"shut\"",
        "      button \"Shut\" press=hide testId=\"shut\"\n      button \"Ghost\" press=hide testId=\"ghost\" display=\"none\" width=100 height=32",
    );
    let mut p = boot_presenter(&crate::test_plan(&ghost_src), host, (360., 400.));
    let holder = open_holder(&mut p, host, true);
    let select = named(&p, "pick");
    open_list(&mut p, select, host);
    let ghost = named(&p, "ghost");
    assert!(p.reveal(ghost).is_err());
    if host == "neutral" {
        assert!(p.tap(ghost).is_err() && p.tap_at(ghost, Some((1., 1.))).is_err());
    }
    assert!(list_owner(&p, host) == Some(select) && p.alert_mode(holder) == Some(true));
    let outside = named(&p, "outside");
    assert_eq!(json(p.reveal(outside))["scrolled"], false);
    p.tap(outside).unwrap();
    settle(&mut p);
    assert!(list_owner(&p, host).is_none() && p.alert_mode(holder) == Some(true));
}

fn select_reveal_scrolls_allowed_targets(host: &str) {
    let source = r##"component App
  state value = "a"
  action show
    showModal("holder")
  action choose(v: string)
    value = v
  view
    column width="100%" height="100%" align-items="flex-start"
      row gap=8
        button "Open" press=show testId="open" width=80 height=32
        select value=value change=choose testId="outside" width=120 height=32
          option "Alpha" value="a"
          option "Beta" value="b"
      scroll testId="page-scroller" width=240 height=120 overflow-y="auto"
        column width=220
          box width=200 height=600
          button "Below" testId="below" width=120 height=32
      scroll testId="other-scroller" width=240 height=120 overflow-y="auto"
        column width=220
          box width=200 height=600
          button "OutsideBelow" testId="outside-below" width=120 height=32
      dialog id="holder" testId="holder" width=240 height=180 padding=8 background-color="#ffffff"
        column width=220 height=160
          select value=value change=choose testId="pick" width=140 height=32
            option "Alpha" value="a"
            option "Beta" value="b"
          scroll testId="dialog-scroller" width=200 height=100 overflow-y="auto"
            column width=180
              box width=160 height=400
              button "InDialog" testId="dialog-below" width=120 height=32
"##;
    let mut p = boot_presenter(&crate::test_plan(source), host, (360., 400.));
    let (below, outside) = (named(&p, "below"), named(&p, "outside"));
    open_list(&mut p, outside, host);
    let rev = json(p.reveal(below));
    assert!(rev["scrolled"] == true && rev["from"][1].as_f64() > rev["to"][1].as_f64());
    p.tap(below).unwrap();
    settle(&mut p);
    assert!(list_owner(&p, host).is_none(), "{host}");

    let holder = open_holder(&mut p, host, true);
    let (dlg_b, out_b, pick) = (
        named(&p, "dialog-below"),
        named(&p, "outside-below"),
        named(&p, "pick"),
    );
    open_list(&mut p, pick, host);
    let before = p.box_of(out_b).unwrap().rect;
    assert!(json(p.reveal(out_b))["scrolled"] == false && p.box_of(out_b).unwrap().rect == before);
    let inside = json(p.reveal(dlg_b));
    assert!(inside["scrolled"] == true && inside["from"][1].as_f64() > inside["to"][1].as_f64());
    assert_eq!(p.alert_mode(holder), Some(true), "{host}");
}

#[test]
fn overlay_and_window_select_holder_suite() {
    for host in HOSTS {
        select_keeps_its_holder(host, true);
        select_keeps_its_holder(host, false);
        select_ownership_model(host);
        select_holder_addressed_and_shortcut_checks(host);
        select_reveal_scrolls_allowed_targets(host);
    }
}

#[test]
fn select_holder_access_tree_publishes_the_list_until_choice() {
    let plan = holder_plan(true);
    for host in HOSTS {
        let mut p = boot_presenter(&plan, host, (360., 400.));
        let holder = open_holder(&mut p, host, true);
        let select = named(&p, "pick");
        open_list(&mut p, select, host);
        let (tree, window, _) = p.access_tree();
        assert_eq!(window, p.surface().unwrap().serial, "{host}");
        let options: Vec<_> = tree.iter().filter(|n| n.role == role::OPTION).collect();
        assert_eq!(
            options.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(),
            ["Alpha", "Beta"]
        );
        assert!(p.reader_access(1., true).is_some());
        assert!(p.access_act(options[1].id, act::CLICK, 0., p.host.now()));
        settle(&mut p);
        assert_eq!(slot(&p, "events"), "input:b change:b ");
        assert_eq!(
            (p.alert_mode(holder), p.focus()),
            (Some(true), Some(select))
        );
        let (tree, window, _) = p.access_tree();
        assert_eq!(window, 0);
        assert!(tree.iter().any(|n| n.view == named(&p, "holder")));
        assert!(tree.iter().any(|n| n.view == select));
        assert!(!tree.iter().any(|n| n.role == role::OPTION));
    }
}

#[test]
fn select_holder_overlay_edge_cases() {
    // Mouse Back closes only the list inside an auto popover.
    let mut p = boot_presenter(&holder_plan(false), "windows", (360., 400.));
    let holder = open_holder(&mut p, "windows", false);
    let select = named(&p, "pick");
    open_list(&mut p, select, "windows");
    let now = p.host.now();
    p.pointer_aux(8, true, 10., 340., now);
    settle(&mut p);
    assert!(p.alert_mode(holder) == Some(false) && p.select_surface() == Some(select));
    p.pointer_aux(8, false, 10., 340., now + 1.);
    settle(&mut p);
    assert!(p.surface().is_none() && p.alert_mode(holder) == Some(false));
    assert!(p.focus() == Some(select) && slot(&p, "toggles") == "open ");
    assert_eq!(slot(&p, "events"), "");

    // `agent_back` reports the list closed, not refused.
    let mut p = boot_presenter(&holder_plan(true), "windows", (360., 400.));
    let holder = open_holder(&mut p, "windows", true);
    let select = named(&p, "pick");
    open_list(&mut p, select, "windows");
    let reply = p.agent_back(p.host.now()).unwrap();
    settle(&mut p);
    assert_eq!(
        reply,
        serde_json::json!({"back": "dialog", "delivery": "platform"})
    );
    assert!(
        p.surface().is_none() && p.alert_mode(holder) == Some(true) && p.focus() == Some(select)
    );

    // Authored `showPopover` on a `<select popover="auto">` still replaces unrelated auto popovers.
    let authored = r##"component App
  state value = "a"
  state toggles = ""
  action openA
    showPopover("card")
  action openB
    showPopover("b")
  action toggledA(e: ToggleEvent)
    toggles = `${toggles}a:${e.newState} `
  action toggledB(e: ToggleEvent)
    toggles = `${toggles}b:${e.newState} `
  action choose(v: string)
    value = v
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Open A" press=openA testId="open-a" width=100 height=32
      button "Open B" press=openB testId="open-b" width=100 height=32
      column id="card" popover="auto" toggle=toggledA testId="card" width=140 height=48 background-color="#ffffff"
        text "Card A"
      select id="b" popover="auto" toggle=toggledB value=value change=choose testId="pick-b" width=140 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
"##;
    let mut p = boot_presenter(&crate::test_plan(authored), "windows", (360., 400.));
    let card = node_key(&p, "card");
    let pick_b = named(&p, "pick-b");
    p.tap(named(&p, "open-a")).unwrap();
    settle(&mut p);
    assert!(p.alert_mode(card) == Some(false) && slot(&p, "toggles") == "a:open ");
    assert!(p
        .set_focus(Some(named(&p, "open-b")), p.host.now())
        .is_none());
    key(&mut p, "Enter");
    settle(&mut p);
    assert!(p.alert_mode(card).is_none() && p.surface().map(|s| s.node) == Some(pick_b));
    assert!(slot(&p, "toggles").contains("a:closed ") && slot(&p, "toggles").contains("b:open "));

    // Authored `showPopover` on `<select popover="manual">` stays open on `BrowserBack` and `Alt+Left`.
    let manual = r##"component App
  state value = "a"
  state toggles = ""
  action openPanel
    showPopover("panel")
  action toggled(e: ToggleEvent)
    toggles = `${toggles}${e.newState} `
  action choose(v: string)
    value = v
  view
    column width="100%" height="100%" align-items="flex-start"
      button "Open" press=openPanel testId="open-panel" width=100 height=32
      select id="panel" popover="manual" toggle=toggled value=value change=choose testId="panel" width=140 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
"##;
    let mut p = boot_presenter(&crate::test_plan(manual), "windows", (360., 400.));
    let panel = named(&p, "panel");
    p.tap(named(&p, "open-panel")).unwrap();
    settle(&mut p);
    assert!(p.surface().map(|s| s.node) == Some(panel) && slot(&p, "toggles") == "open ");
    hw_key(&mut p, "BrowserBack", "BrowserBack");
    settle(&mut p);
    assert!(
        p.surface().map(|s| s.node) == Some(panel) && slot(&p, "toggles") == "open ",
        "BrowserBack must keep authored manual select popover open"
    );
    p.hold_modifier("AltLeft", true);
    hw_key(&mut p, "ArrowLeft", "ArrowLeft");
    p.hold_modifier("AltLeft", false);
    settle(&mut p);
    assert!(
        p.surface().map(|s| s.node) == Some(panel) && slot(&p, "toggles") == "open ",
        "Alt+Left must keep authored manual select popover open"
    );
}

#[path = "select_neutral_tests.rs"]
mod neutral;

#[test]
fn neutral_select_holder_suite() {
    if !crate::presenter::control::range_tests::in_neutral_child() {
        return;
    }
    select_keeps_its_holder("neutral", false);
    select_keeps_its_holder("neutral", true);
    select_ownership_model("neutral");
    select_holder_addressed_and_shortcut_checks("neutral");
    select_reveal_scrolls_allowed_targets("neutral");
    neutral::painted_menu_edge_cases();
}

/// The open surface's focused row.
fn focused(p: &Presenter<()>) -> Option<usize> {
    p.top.open.as_ref().and_then(|open| open.focused)
}

/// Each row of the open surface: its title, whether it is enabled and
/// whether it is checked.
fn rows(p: &Presenter<()>) -> Vec<(String, bool, bool)> {
    let shown = p.surface().expect("a surface is open");
    (shown.plan.rows())
        .map(|row| (row.title.clone(), row.enabled, row.checked))
        .collect()
}

#[test]
fn a_select_opens_its_options_as_the_top_layers_menu() {
    for host in HOSTS {
        let (mut p, id) = boot(PICK, host, (300., 400.));
        p.tap(id).unwrap();
        assert_eq!(p.menu, None, "{host}: not painted over the page");
        let shown = p.surface().expect("the select's menu is a surface");
        assert_eq!((shown.kind, shown.node), (SurfaceKind::Menu, id));
        let views: Vec<ViewId> = shown.targets.iter().map(|t| t.node).collect();
        let choices = p.host.kernel().select_choices(id);
        assert_eq!(views, choices.iter().map(|c| c.view).collect::<Vec<_>>());
        let select = p.box_of(id).unwrap().rect;
        let size = p.surface().unwrap().size;
        assert_eq!(size.0, select.2, "{host}: as wide as the select");
        let open = p.top.open.as_ref().unwrap();
        assert!(
            open.frame[1] as f32 >= select.1 + select.3,
            "{host}: hung under the select, {:?} under {select:?}",
            open.frame
        );
        assert_eq!(
            rows(&p),
            [
                ("Alpha".into(), true, true),
                ("Beta".into(), false, false),
                ("Gamma".into(), true, false),
            ],
            "{host}: the chosen one checked, the disabled one disabled"
        );
        assert_eq!(p.focus(), Some(id), "{host}: the select keeps the focus");
        assert_eq!(focused(&p), None, "{host}: a press focuses no row");
        p.frame();

        assert!(p.tap(views[1]).is_err(), "{host}: a disabled option");
        assert!(p.surface().is_some());
        p.tap(views[2]).unwrap();
        assert!(p.surface().is_none(), "{host}: a choice closes it");
        assert_eq!(slot(&p, "pick"), "c", "{host}");
        assert_eq!(p.focus(), Some(id), "{host}");

        // Reopened, it checks the new choice; Escape and Back close it
        // and choose nothing.
        p.tap(id).unwrap();
        assert_eq!(rows(&p)[2], ("Gamma".into(), true, true), "{host}");
        key(&mut p, "Escape");
        assert!(p.surface().is_none(), "{host}: Escape closes it");
        p.tap(id).unwrap();
        assert!(p.back_goes(), "{host}: an open menu takes Back");
        assert!(p.system_back(p.host.now()));
        assert!(p.surface().is_none(), "{host}: Back closes it");
        assert_eq!(slot(&p, "log"), "c ", "{host}");
    }
}

#[test]
fn an_open_select_menu_takes_the_combobox_keys() {
    for host in HOSTS {
        let (mut p, id) = boot(PICK, host, (300., 400.));
        key(&mut p, "ArrowDown");
        assert!(p.surface().is_some(), "{host}: an arrow opens it");
        assert_eq!(focused(&p), Some(0), "{host}: at the chosen option");
        key(&mut p, "ArrowDown");
        assert_eq!(focused(&p), Some(2), "{host}: past the disabled one");
        assert_eq!(slot(&p, "log"), "", "{host}: an arrow chooses nothing");
        key(&mut p, "Enter");
        assert!(p.surface().is_none());
        assert_eq!(slot(&p, "pick"), "c", "{host}: Enter chooses");

        key(&mut p, " ");
        assert_eq!(focused(&p), Some(2), "{host}: at the chosen option");
        key(&mut p, "a");
        assert_eq!(focused(&p), Some(0), "{host}: a letter moves to its option");
        key(&mut p, "End");
        assert_eq!(focused(&p), Some(2), "{host}");
        key(&mut p, "Home");
        assert_eq!(focused(&p), Some(0), "{host}");
        key(&mut p, " ");
        assert_eq!(slot(&p, "pick"), "a", "{host}: Space chooses");

        // A menu a press opened starts its arrows at the chosen option.
        p.tap(id).unwrap();
        key(&mut p, "ArrowDown");
        assert_eq!(focused(&p), Some(2), "{host}");
        key(&mut p, "Tab");
        assert!(p.surface().is_none(), "{host}: Tab closes it");
        assert_eq!(p.focus(), Some(named(&p, "after")), "{host}: and moves on");
        assert_eq!(slot(&p, "log"), "c a ", "{host}");
    }
}

/// HTML-AAM's `select` popup: the surface is a listbox of the options, each
/// placed in its set, the chosen one selected, and a service chooses one
/// as a press on its row does.
#[test]
fn an_open_select_menu_is_a_listbox_to_assistive_technology() {
    for host in HOSTS {
        let (mut p, id) = boot(PICK, host, (300., 400.));
        p.tap(id).unwrap();
        let now = p.host.now();
        assert!(p.reader_access(1., true).is_some());
        let tree = p.access_told().to_vec();
        let roles: Vec<(i32, &str)> = tree.iter().map(|n| (n.role, n.name.as_str())).collect();
        assert_eq!(
            roles[1..],
            [
                (role::OPTION, "Alpha"),
                (role::OPTION, "Beta"),
                (role::OPTION, "Gamma"),
            ],
            "{host}: the page under the menu is left out"
        );
        let (list, options) = (&tree[0], &tree[1..]);
        assert_eq!((list.role, list.parent), (role::LIST_BOX, 0), "{host}");
        for (at, option) in options.iter().enumerate() {
            assert_eq!(option.parent, list.id);
            assert_eq!(option.set, (at as i32 + 1, 3));
        }
        let flags: Vec<i32> = options.iter().map(|n| n.flags).collect();
        assert_eq!(
            flags,
            [flag::CLICK | flag::SELECTED, flag::DISABLED, flag::CLICK],
            "{host}"
        );
        assert!(!p.access_act(options[1].id, act::CLICK, 0., now));
        assert!(p.surface().is_some());
        assert!(p.access_act(options[2].id, act::CLICK, 0., now));
        assert!(p.surface().is_none(), "{host}");
        assert_eq!(slot(&p, "pick"), "c", "{host}");
    }
}

/// Sixty options.
fn long() -> String {
    let mut source = String::from(
        "component App\n  state pick = \"v0\"\n  action choose(v: string)\n    pick = v\n  view\n    column\n",
    );
    source.push_str("      select value=pick change=choose testId=\"pick\"\n");
    for i in 0..60 {
        source.push_str(&format!("        option \"Option {i}\" value=\"v{i}\"\n"));
    }
    source
}

/// A menu longer than the window scrolls: it opens at its chosen row,
/// PageDown moves a page, and a service scrolls its listbox.
#[test]
fn a_long_select_menu_opens_at_its_choice_and_scrolls() {
    for host in HOSTS {
        let (mut p, id) = boot(&long(), host, (300., 400.));
        key(&mut p, "PageDown");
        assert!(p.surface().is_none(), "{host}: PageDown opens no menu");
        key(&mut p, "ArrowDown");
        key(&mut p, "PageDown");
        let page = focused(&p).unwrap();
        assert!(page > 3 && page < 20, "{host}: PageDown to {page}");
        key(&mut p, "End");
        key(&mut p, "Enter");
        assert_eq!(slot(&p, "pick"), "v59", "{host}");

        p.tap(id).unwrap();
        let shown = p.surface().unwrap();
        let (offset, _) = shown.scroll.expect("it scrolls");
        let (clip, last) = (shown.clip.unwrap(), shown.targets[59].rect);
        assert!(
            offset > 0. && last.1 >= clip.1 && last.1 + last.3 <= clip.1 + clip.3,
            "{host}: the chosen row shows, {last:?} in {clip:?}"
        );
        p.reader_access(1., true).expect("initial select access");
        let visible_rows = |p: &Presenter<()>| -> Vec<u64> {
            p.surface_json()["rows"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["visible"] == true)
                .map(|r| r["id"].as_u64().unwrap())
                .collect()
        };
        let exposed_options = |p: &Presenter<()>| -> Vec<u64> {
            p.access_told()
                .iter()
                .filter(|n| n.role == role::OPTION)
                .map(|n| n.view as u64)
                .collect()
        };
        let rev_before = p.surface_json()["revision"].as_u64().unwrap();
        let vis_before = visible_rows(&p);
        assert!(vis_before.len() < 60, "{host}: clipped rows marked false");
        assert_eq!(vis_before, exposed_options(&p), "{host}: before scroll");
        let list = p.access_told()[0].clone();
        assert_eq!(list.role, role::LIST_BOX);
        assert_ne!(list.flags & flag::BACKWARD, 0, "{host}: it scrolls back");
        assert!(p.access_act(list.id, act::BACKWARD, 0., p.host.now()));
        let (moved, _) = p.surface().unwrap().scroll.unwrap();
        assert!(moved < offset, "{host}: a service scrolls it");
        let rev_after = p.surface_json()["revision"].as_u64().unwrap();
        assert!(
            rev_after > rev_before,
            "{host}: scroll advances surface revision"
        );
        p.reader_access(1., false).expect("scroll access update");
        assert_eq!(
            visible_rows(&p),
            exposed_options(&p),
            "{host}: after scroll"
        );
    }
}

#[test]
fn rtl_select_uses_its_final_width_for_the_options_labels() {
    let source = PICK.replace("width=260", "width=300 direction=\"rtl\"");
    let (mut p, id) = boot(&source, "android", (400., 600.));
    p.tap(id).unwrap();
    let open = p.top.open.as_ref().unwrap();
    assert_eq!(open.layout.size.0, 300.);
    let labels = open.layout.texts();
    assert_eq!(labels.len(), 3);
    for (index, (_, rect)) in labels.iter().enumerate() {
        let end = 252.;
        assert!(
            (rect.0 + rect.2 - end).abs() < 1.,
            "option {index}: {rect:?}"
        );
    }
}

#[test]
fn overlay_addressed_tap_at_explicit_point_hits_open_select_row() {
    let source = r##"component App
  state value = "a"
  state events = ""
  action inputValue(v: string)
    events = `${events}input:${v} `
  action changeValue(v: string)
    value = v
    events = `${events}change:${v} `
  action hitCovered
    events = `${events}covered `
  view
    box testId="behind" position="relative" width="100%" height="100%"
      select value=value input=inputValue change=changeValue testId="pick" position="absolute" left=10 top=10 width=140 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
        option "Gamma" value="c" disabled=true
      button "Covered" press=hitCovered testId="covered" position="absolute" left=20 top=90 width=80 height=24
      button "Ghost" press=hitCovered testId="ghost" display="none" width=80 height=24
"##;
    let mut p = boot_presenter(&crate::test_plan(source), "windows", (360., 400.));
    let (behind, select, covered, ghost) = (
        named(&p, "behind"),
        named(&p, "pick"),
        named(&p, "covered"),
        named(&p, "ghost"),
    );
    open_list(&mut p, select, "windows");
    let (bleft, btop, ..) = p.box_of(behind).unwrap().rect;
    let row_center = |p: &Presenter<()>, index: usize| {
        let open = p.top.open.as_ref().unwrap();
        let (rx, ry, rw, rh) = open.layout.targets[index].rect;
        p.surface_client((rx + rw / 2., ry + rh / 2.)).unwrap()
    };

    // Out-of-bounds and boxless explicit points are refused without closing the surface.
    assert!(p.tap_at(behind, Some((-1., 0.))).is_err());
    assert!(p.tap_at(ghost, Some((1., 1.))).is_err());
    assert_eq!(list_owner(&p, "windows"), Some(select));

    // Sibling covered by the open overlay surface stays refused at a covered point.
    let (cx, cy, cw, ch) = p.box_of(covered).unwrap().rect;
    let (sl, st) = p.surface_client((0., 0.)).unwrap();
    let open = p.top.open.as_ref().unwrap();
    let [sw, sh] = [open.frame[2], open.frame[3]].map(|v| v as f32 / open.scale);
    if cx + 4. >= sl && cx + 4. < sl + sw && cy + 4. >= st && cy + 4. < st + sh {
        assert!(p.tap_at(covered, Some((4., 4.))).is_err());
        assert_eq!(list_owner(&p, "windows"), Some(select));
    }
    let _ = (cw, ch);

    // Explicit point on disabled option Gamma refuses as disabled without dismissing.
    let (gx, gy) = row_center(&p, 2);
    let err = p.tap_at(behind, Some((gx - bleft, gy - btop))).unwrap_err();
    assert!(err.contains("disabled"), "{err}");
    assert_eq!(list_owner(&p, "windows"), Some(select));

    // Explicit point centered on Beta chooses Beta instead of dismissing the list.
    let (bx, by) = row_center(&p, 1);
    let out = json(p.tap_at(behind, Some((bx - bleft, by - btop))));
    settle(&mut p);
    let beta = p.host.kernel().select_choices(select)[1].view;
    assert_eq!(out["tapped"], beta);
    assert!(list_owner(&p, "windows").is_none());
    assert_eq!(slot(&p, "value"), "b");
    assert_eq!(slot(&p, "events"), "input:b change:b ");

    // Explicit point outside the open surface dismisses the list without changing value.
    open_list(&mut p, select, "windows");
    let out = json(p.tap_at(behind, Some((320., 360.))));
    settle(&mut p);
    assert!(out["dismissed"].is_u64(), "{out}");
    assert!(list_owner(&p, "windows").is_none());
    assert_eq!(slot(&p, "value"), "b");
}

#[test]
fn windows_select_keeps_label_inset_when_bound_value_matches_no_option() {
    let source = r##"component App
  state value = "z"
  action choose(v: string)
    value = v
  view
    column width="100%" height="100%" align-items="flex-start"
      select value=value change=choose testId="pick" width=180 height=32
        option "Alpha" value="a"
        option "Beta" value="b"
"##;
    let mut p = boot_presenter(&crate::test_plan(source), "windows", (320., 400.));
    let select = named(&p, "pick");
    let label_xs = |p: &Presenter<()>| -> Vec<f32> {
        p.top
            .open
            .as_ref()
            .unwrap()
            .layout
            .texts()
            .into_iter()
            .map(|(_, (x, ..))| x)
            .collect()
    };

    p.tap(select).unwrap();
    let before = label_xs(&p);
    assert_eq!(before.len(), 2);
    for &x in &before {
        assert!(
            (x - 44.0).abs() < 1.0,
            "expected 44 DIP inset, got {before:?}"
        );
    }

    let first = p.host.kernel().select_choices(select)[0].view;
    p.tap(first).unwrap();
    assert!(p.surface().is_none());
    assert_eq!(slot(&p, "value"), "a");

    p.tap(select).unwrap();
    let after = label_xs(&p);
    assert_eq!(after.len(), 2);
    for (a, b) in before.iter().zip(&after) {
        assert!(
            (a - b).abs() < 0.01,
            "select label inset shifted from {before:?} to {after:?}"
        );
    }
}
