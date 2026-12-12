//! Viewport-relative `translate` and `:active translate` on Apple hosts (LLP 1001 §1, LLP 1008 §1).
use super::*;
use crate::content_region::ContentRegionRegistration as Reg;
use exact_kernel::style::relative::TranslateLength::{Points as Pt, Viewport as Vp};
use exact_kernel::StyleId::{self, PressTranslate as Pr, Translate as Tr};
use exact_kernel::{Op, StyleProps, StyleValue, ViewportUnit::Vh};
use exact_runner::{Runner, Viewport as RVp};
use serde_json::{json, Value as Json};
use std::{collections::BTreeMap, rc::Rc};
type Patch<'a> = (&'a str, StyleId, f32);
type ViewOpt = (Option<[f32; 4]>, Option<(f32, f32)>);
type CellCfg<'a> = (&'a [u8], Option<&'a [u8]>, &'a [Patch<'a>]);
const TABLE_A_SNAP: &str = include_str!("viewport_translate_table_a.jsonl");
// The px twins of `50vh` and `10vh`, read from `exactViewport()` at 200 and 600 pt.
const TWIN_TR: &str = r#"(vp.height > 200 ? "0px 300px" : "0px 100px")"#;
const TWIN_PR: &str = r#"(vp.height > 200 ? "0px 60px" : "0px 20px")"#;
const PX: [(&str, &str); 2] = [(r#""0px 100px""#, r#""0px 20px""#), (TWIN_TR, TWIN_PR)];
const VP_SHAPE: &str = "shape Viewport\n  width: number\n  height: number\n";
const VP_R: &str = "  resource vp = exactViewport() as shape Viewport\n";
const OK: &str = "  derive ok = 1 / (500 - vp.width)\n";
const OK_TEXT: &str = "      text `${ok}` height=20\n";
const LEAVE: &str = "      if vp.width < 500\n        text \"bye\" testId=\"bye\" padding-top=\"env(safe-area-inset-top)\" -exact-exit-animation=\"toWhite 2s linear both\"\n";
// A transform drag a resize unbinds, its target returning from half-way at once.
const DRAG: &str = r#"      column width=200 height=200 overflow="hidden" padding=0 border-width=0
        column id="dragt" testId="dragt" width="100%" height="100%" box-sizing="border-box" padding=0 border-width=0 translate=@tr transition="translate 1s -0.5s linear" transformDragAxis="y" transformDragBounds="0px 260px"
          column testId="handle" transformDragFor=(vp.height == 200 ? "dragt" : "absent") transformrelease=rel
"#;
// Parent with filled `toWhite` + `:active translate`, child with filled `toRed` resized.
const PAR_KID: &str = "      column testId=\"par\" color=\"#ff0000\" press=light animation=\"toWhite 1s linear forwards\"\n        :active\n          translate=@pr\n        text \"K\" testId=\"kid\" width=(vp.height > 200 ? 80 : 40) animation=\"toRed 1s linear forwards\"\n";
const ARM: &str = "focus(\"field\")\n    armed = true";
const HIDE: &str = "  state armed = false\n  action hide\n    shown = false\n  task w when armed key=armed\n    change(hide)\n";
const RESIZED: &str = "  state rseen = 0\n  action resized(w: number, h: number, r: DOMRectReadOnly)\n    rseen = h\n";
const FIELD: &str =
    "      if shown\n        input id=\"field\" testId=\"field\" aria-label=\"field\" height=20\n";
const OTHER_THEME: &str = "theme\n  AccentColor = \"#ff0000\"\n  CanvasText = \"#040506\"\ncomponent App\n  view\n    text \"x\"\n";
fn compile(src: &str) -> Vec<u8> {
    contract::compile(src).unwrap().encode()
}
fn parse(s: &str) -> Json {
    serde_json::from_str(s).unwrap()
}
fn vh_style(row: StyleId, vh: f32) -> StyleProps {
    let mut s = StyleProps::default();
    s.set_viewport_translate(row, [Pt(0.), Vp(Vh, vh)]).unwrap();
    s.written.set(row);
    s
}
fn apply_vp(r: &mut Runner<NoData>, ps: &[Patch<'_>]) -> CommitReceipt {
    let (k, mut ops) = (r.kernel(), Vec::with_capacity(ps.len()));
    for &(n, row, vh) in ps {
        let id = k.node_by_key(k.find_by_test_id(n)[0]).unwrap().id;
        let patch = Box::new(vh_style(row, vh));
        ops.push(Op::SetStyle { id, patch });
    }
    let next = k.epoch() + 1;
    r.kernel_mut().apply(0, next, &ops).unwrap()
}
fn boot_vp(p: &[u8], h: f32, mode: u8, ps: &[Patch<'_>]) -> (Host<NoData>, String) {
    let (vp, b, e) = (RVp::sized(400., h as f64), PlanBytes::Copied(p), vec![]);
    let (ll, lk) = (scale::LaunchLayout::NONE, crate::link::Links::ALL);
    let reg = Reg {
        activate: None,
        owner: "o",
        content: "c",
        pending: "p",
    };
    let (f, r) = (mode == 1, (mode == 2).then_some(reg));
    let l = (mode == 2).then(Default::default);
    let m = Box::new(MonospaceMeasurer::default());
    let i = |r: &mut Runner<NoData>| {
        (!ps.is_empty()).then(|| apply_vp(r, ps));
        Ok(())
    };
    let (mut host, batch) = Host::boot_stored_after_decode_mode(
        b, NoData, m, ll, vp, None, e, None, None, None, None, "/", f, r, l, None, lk, None, None,
        i,
    )
    .unwrap();
    host.commit_boot();
    (host, batch)
}
fn view_at(h: &mut Host<NoData>, s: Option<(f32, f32)>, (ins, sz): ViewOpt, at: f64) -> String {
    let (sc, o, at) = (Some(s), Default::default(), Some(at));
    h.set_view_at(sc, ins, None, sz, None, None, None, None, &[], &[], o, at)
}
fn ops(b: &str) -> Vec<Json> {
    parse(b)["ops"].as_array().unwrap().clone()
}
fn presents(b: &str, v: u32) -> Vec<(f64, f64)> {
    let xy = |o: Json| (o["x"].as_f64().unwrap(), o["y"].as_f64().unwrap());
    let is = |o: &Json| o["id"] == v && o["property"] == "translate" && o["op"] == "present";
    ops(b).into_iter().filter(is).map(xy).collect()
}
fn style_of(b: &str, v: u32) -> Option<Json> {
    let f = |o: &Json| o["id"] == v && (o["op"] == "style" || o["op"] == "create");
    ops(b).into_iter().rev().find(f).map(|o| o["style"].clone())
}
/// A view's `style`, `props` and `animations` ops in a batch, sorted, and its mirrored style.
fn looks(h: &Host<NoData>, b: &str, n: &str) -> (Vec<String>, Json) {
    let (v, ks) = (id(h, n), ["style", "props", "animations"]);
    let f = |o: &Json| o["id"] == v && ks.iter().any(|k| o["op"] == *k);
    let mut seen = Vec::from_iter(ops(b).into_iter().filter(f).map(|o| o.to_string()));
    seen.sort();
    let mirror = h.mirror.get(&v).map(|m| m.style.as_ref()).unwrap_or("");
    (
        seen,
        if mirror.is_empty() {
            Json::Null
        } else {
            parse(mirror)
        },
    )
}
fn tr_y(h: &Host<NoData>, v: u32, tgt: bool) -> f64 {
    let k = motion_node(h.runner.kernel().node(v).unwrap().key);
    let f = if tgt { Engine::target } else { Engine::value };
    f(&h.engine, k, Property::Translate).unwrap().y
}
/// The issue's scene. `k`: 0 plain; 1 a view leaving at 500 pt, a width the runner
/// refuses; 2 no `exactViewport()`. `anim`: 1 s colour animations, 2 the parent's 10 s.
fn scene(twin: bool, k: u8, anim: u8) -> Vec<u8> {
    let s = |on: bool, a: &'static str| if on { a } else { "" };
    let (tr, pr) = PX[usize::from(twin)];
    let fill = s(anim > 0, r#" animation="toWhite 1s linear forwards""#);
    let parent = [fill, fill, r#" animation="toWhite 10s linear forwards""#][usize::from(anim)];
    let red = s(anim > 0, r#" animation="toRed 1s linear forwards""#);
    let go = s(anim > 0, r##" color="#ff0000""##);
    let (leave, okt) = (s(k == 1, LEAVE), s(k == 1, OK_TEXT));
    let (vp_r, ok) = (s(twin || k != 2, VP_R), s(k == 1, OK));
    let drag = s(anim > 0, DRAG).replace("@tr", tr);
    let par_kid = s(anim > 0, PAR_KID).replace("@pr", pr);
    let act = |i: &str| format!("\n{i}:active\n{i}  translate={pr}");
    let (a8, a10, a12) = (act("        "), act("          "), act("            "));
    let bg = r##" background-color=(lit ? "#ffffff" : "#000000") transition="background-color 1s linear""##;
    let kf = "theme\n  AccentColor = \"#112233\"\nkeyframes lift\n  from translate=\"0px 0px\"\nkeyframes toWhite\n  to color=\"#ffffff\"\nkeyframes toRed\n  to color=\"#ff0000\"\n";
    compile(&format!(
        r##"{VP_SHAPE}{kf}component App
{vp_r}{ok}  state lit = false
  action light
    lit = true
  action rel(px: number, py: number, s: number, vx: number, vy: number, vs: number)
    let x = 0
  view
    column width="100%" height="100%"
{okt}{leave}{par_kid}      column color="#ff0000"{parent}
        button "Inh" testId="inh" height=20 press=light{bg}{a10}
        button "Red" testId="red" height=20 press=light{red}{a10}
        button "Own" testId="own" height=20 press=light{fill}{a10}
      button "Go" testId="btn" height=20 press=light background-color="AccentColor"{go}{fill}{a8}
      box testId="face" width="10vh" height="10vh" background-color="#112233" press=light{fill}{a8}
        text "F"
      box testId="mover" width=40 height=40 translate="0px 0px" transition="translate 1s linear"
      box testId="fade" width=40 height=40 opacity=(lit ? 0.2 : 1) transition="opacity 1s linear"
      box testId="snap" width=40 height=40 translate={tr} animation=(lit ? "lift 1s linear both" : "none")
      svg testId="icon" width=24 height=24 viewBox="0 0 24 24" press=light{bg}{a8}
      view id="o" width="100%" height=200 overflow="hidden"
        view id="c" width="100%" height="100%"
          text "hello"
          box testId="rmover" width=40 height=40 translate={tr} transition="translate 1s linear"
          button "R" testId="rbtn" height=20 press=light{bg}{a12}
        text id="p" "Loading"
{drag}"##
    ))
}
/// Table A's plans: pending work by `p`, a `resize=` box and a width the runner refuses.
fn compile_plans(twin: bool) -> Vec<Vec<u8>> {
    let s = |on: bool, t: &'static str| if on { t } else { "" };
    let task =
        |d, b, w, x| format!("  state {d}\n  action act\n    {b}\n  task t mount\n    {w}\n{x}");
    let tasks = [
        String::new(),
        task("done = false", "done = true", "after(100, act)", ""),
        task("shown = true", ARM, "after(100, act)", HIDE),
        task("n = 0", "n = 1 / 0", "after(100, act)", ""),
        task("n = 0", "n = n + 1", "every(1, act)", ""),
    ];
    let mut plans = Vec::with_capacity(20);
    for (p, task) in tasks.iter().enumerate() {
        for (rb, rf) in [(false, false), (false, true), (true, false), (true, true)] {
            let tw = twin && !rf;
            let (sh, rs) = (s(rf || tw, VP_SHAPE), s(rf || tw, VP_R));
            let (ok, okv, rz) = (s(rf, OK), s(rf, OK_TEXT), s(rb, RESIZED));
            let (col, fld) = (s(rb, " resize=resized"), s(p == 2, FIELD));
            let (tr, pr) = PX[usize::from(tw)];
            plans.push(compile(&format!(
                r##"{sh}theme
  AccentColor = "#112233"
  CanvasText = "#010203"
component App
{rs}{ok}{task}{rz}  action noop
    let x = 0
  view
    column width="100%" height="100%"{col}
{okv}{fld}      box testId="mover" width=40 height=40 translate={tr} transition="translate 1s linear"
      button "Go" testId="btn" height=20 press=noop background-color="AccentColor"
        :active
          translate={pr}
"##
            )));
        }
    }
    plans
}
fn batch_rec(raw: &str) -> Json {
    let v = parse(raw);
    json!({"ops": v["ops"], "clock": v["clock"], "timer_due_ms": v["timer_due_ms"], "error": v["error"], "motion": v["motion"]})
}
fn run_cell((p, o, ps): CellCfg<'_>, vc: usize, t: f64) -> (Host<NoData>, [String; 4], f64) {
    let (mut h, _) = boot_vp(p, 200., 0, ps);
    let _other = o.map(|o| boot_vp(o, 200., 0, &[]));
    let s6 = Some((400., 600.));
    let b0 = match vc {
        0 => h.resize_at(400., 600., t),
        1 => view_at(&mut h, s6, (None, s6), t),
        2 => view_at(&mut h, Some((600., 600.)), (None, None), t),
        3 => view_at(&mut h, s6, (None, None), t),
        _ => h.resize_at(500., 600., t),
    };
    let s0 = tr_y(&h, id(&h, "mover"), false);
    let [b1, b2, b3] = [h.advance(t), h.advance(t), h.tick(t + 100.)];
    (h, [b0, b1, b2, b3], s0)
}
fn samples4(h: &mut Host<NoData>, s0: f64, t: f64) -> [f64; 4] {
    let m = id(h, "mover");
    let s1 = tr_y(h, m, false);
    h.tick(t + 500.);
    let s2 = tr_y(h, m, false);
    h.tick(t + 1000.);
    [s0, s1, s2, tr_y(h, m, false)]
}
fn settle_region(h: &mut Host<NoData>) -> String {
    let (mut last, mut m) = (String::from(r#"{"ops":[]}"#), MonospaceMeasurer::default());
    for _ in 0..8 {
        if let Some((r, q)) = h.pending_region_request() {
            last = h.complete_region_text(r, q.with_request(|x| m.measure(x)), Rc::new(()));
        }
    }
    last
}
#[test]
fn table_a_and_b_match_origin_main_and_twin_px() {
    let (plans, twins) = (compile_plans(false), compile_plans(true));
    let other = compile(OTHER_THEME);
    let (ps, mut size_samples) = ([("mover", Tr, 50.), ("btn", Pr, 10.)], BTreeMap::new());
    let snap: Vec<&str> = TABLE_A_SNAP.lines().collect();
    assert_eq!(snap.len(), 400);
    let slots = |h: &Host<NoData>| {
        let f = |k| Some((k, format!("{:?}", h.runner.slot(k)?)));
        let ks = ["done", "shown", "armed", "n", "rseen"];
        json!(ks.into_iter().filter_map(f).collect::<BTreeMap<_, _>>())
    };
    let pick = |v: &Json| {
        let k = |o: &&Json| matches!(o["op"].as_str(), Some("command" | "create" | "destroy"));
        let a = v["ops"].as_array().unwrap();
        let s: Vec<_> = a.iter().filter(k).cloned().collect();
        json!([v["clock"], v["timer_due_ms"], v["error"], s])
    };
    for (cell, &expected_line) in snap.iter().enumerate() {
        let (p, vc, rb) = (cell / 80, (cell / 16) % 5, (cell / 2) % 2 == 1);
        let (two, t) = (cell % 2 == 1, [50., 100., 500., 5000.][(cell / 4) % 4]);
        let idx = ((p * 2) + usize::from(rb)) * 2 + usize::from(vc == 4);
        let o = two.then_some(other.as_slice());
        let (ha, bsa, _) = run_cell((&plans[idx], o, &[]), vc, t);
        let vpa = ha.runner.viewport();
        let row = json!({
            "cell": [p, vc, t, rb, two], "batches": bsa.each_ref().map(|b| batch_rec(b)),
            "slots": slots(&ha), "runner_clock": ha.runner.now_ms(), "host_clock": ha.now_ms,
            "viewport": [ha.viewport.0, ha.viewport.1, vpa.width, vpa.height],
        });
        assert_eq!(row.to_string(), expected_line, "Table A cell {cell}");
        let (mut h, bs, s0) = run_cell((&plans[idx], o, &ps), vc, t);
        let (mover, btn, vp) = (id(&h, "mover"), id(&h, "btn"), h.runner.viewport());
        let got_vp = json!([h.viewport.0, h.viewport.1, vp.width, vp.height]);
        assert!(slots(&h) == row["slots"] && got_vp == row["viewport"]);
        // A screen that restates runs due timers before it, as a wider one does
        // (`set_view_at`): its runner sees the widening cell
        let want = if vc == 3 { parse(snap[cell - 16]) } else { row };
        assert!(want["runner_clock"] == h.runner.now_ms() && want["host_clock"] == h.now_ms);
        let eq = |(i, r): (_, &String)| pick(&batch_rec(r)) == pick(&want["batches"][i]);
        assert!(bs.iter().enumerate().all(eq), "c{cell}");
        let ok = |b: &String| !b.contains("[255,0,0,255]") && !b.contains("[4,5,6,255]");
        let ac = |s: Json| s["background_color"]["c"] == json!([17, 34, 51, 255]);
        assert!(!two || (bs.iter().all(ok) && style_of(&bs[0], btn).is_none_or(ac)));
        assert_eq!(tr_y(&h, mover, true), if vc == 4 { 100. } else { 300. });
        if vc == 4 {
            assert!(presents(&bs[0], mover).is_empty() && style_of(&bs[0], btn).is_none());
            assert!(style_of(&bs[0], mover).is_none() && h.runner.kernel().restated_is_empty());
            continue;
        }
        let samples = samples4(&mut h, s0, t);
        let key = (p, t.to_bits(), rb, two);
        (vc == 0).then(|| size_samples.insert(key, samples));
        let want = if vc > 1 {
            size_samples[&key]
        } else {
            let (mut tw, _, ts0) = run_cell((&twins[idx], None, &[]), vc, t);
            samples4(&mut tw, ts0, t)
        };
        assert_eq!(samples, want, "cell {cell}");
    }
}
#[test]
fn issue_case_boot_retarget_press_restore_and_mount() {
    let [plan, ex, novp] = [0, 1, 2].map(|k| scene(false, k, 0));
    let init = [("mover", Tr, 50.), ("btn", Pr, 10.)];
    let (mp, bp) = (&init[..1], &init[1..]);
    let (mut c, f0) = boot_vp(&novp, 200., 0, &init);
    let [cm, cf, cb] = ["mover", "fade", "btn"].map(|n| id(&c, n));
    assert!(c.pending_layout.is_empty() && c.engine.quiescent());
    assert!(presents(&f0, cm) == [(0., 100.)]);
    assert!(style_of(&f0, cb).unwrap()["press_translate"] == json!([0, 20]));
    view_at(&mut c, Some((400., 600.)), (None, None), 0.);
    c.tick(1000.);
    c.dispatch_at(cb, Event::Press, 1000.);
    c.tick(1400.);
    for ht in [800., 600.] {
        let e = c.runner.kernel().env().with_screen(Some((400., ht)));
        c.runner.kernel_mut().set_env(e).unwrap();
    }
    assert!(presents(&c.resize_at(400., 200., 1400.), cm).is_empty());
    let b = view_at(&mut c, None, (None, Some((400., 600.))), 1500.);
    let fp = |o: &Json| o["id"] == cf && o["op"] == "present";
    assert!(!ops(&b).iter().any(fp) && presents(&b, cm).is_empty());
    c.tick(1700.);
    assert!((opacity(&c) - 0.44).abs() < 1e-6);
    drop(c); // One session per thread outside a role binding.
    for resize in [false, true] {
        let (mut r, _) = boot_vp(&plan, 200., 0, bp);
        let [rm, rbtn] = ["mover", "btn"].map(|n| id(&r, n));
        r.dispatch_at(rbtn, Event::Press, 0.);
        let receipt = apply_vp(&mut r.runner, mp);
        r.commit_into(&[Timed { at_ms: 0., receipt }], None, Batch::new());
        r.tick(400.);
        assert_eq!(tr_y(&r, rm, false), 40.);
        let b = match resize {
            true => r.resize_at(400., 600., 500.),
            false => view_at(&mut r, Some((400., 600.)), (None, None), 500.),
        };
        let st = style_of(&b, rbtn).unwrap();
        assert!(presents(&b, rm) == [(0., 50.)] && st["press_translate"] == json!([0, 60]));
        r.tick(1000.);
        assert!((tr_y(&r, rm, false) - 175.).abs() < 1e-6 && (opacity(&r) - 0.2).abs() < 1e-6);
    }
    // A view leaving as the page widens shows the inset it reads through its exit.
    // At 500 pt the runner refuses: each style ends as it was, as an `env()`
    // reader's does (`geometry_refused`); nothing moves.
    let pre = [("mover", Tr, 50.), ("btn", Pr, 10.), ("bye", Pr, 10.)];
    let (s5, s52, s2) = (Some((500., 600.)), Some((520., 600.)), Some((400., 200.)));
    for (first, sc, size) in [
        (None, s52, s52),
        (s2, None, s52),
        (s2, None, s5),
        (None, s5, None),
    ] {
        let mut h = boot_vp(&ex, 200., 0, &pre).0;
        let _ = first.map(|s| view_at(&mut h, Some(s), (None, None), 0.));
        let [bye, btn, mover] = ["bye", "btn", "mover"].map(|n| id(&h, n));
        let [before, left] = [btn, bye].map(|v| parse(&h.mirror[&v].style));
        let b = view_at(&mut h, sc, (Some([24., 0., 0., 0.]), size), 500.);
        let os = ops(&b);
        if size.or(sc) == s5 {
            let k = h.runner.kernel();
            assert!(parse(&b)["error"].is_string() && k.viewport_basis() == (400., 200.));
            assert!(k.restated_is_empty() && tr_y(&h, mover, true) == 100.);
            assert!(presents(&b, mover).is_empty() && parse(&h.mirror[&btn].style) == before);
            // A cleared screen's pane is the basis before the runner refuses it: no
            // style in the batch carries the offset it would give
            let st = |v| {
                os.iter()
                    .filter(move |o| o["id"] == v && o["op"] == "style")
            };
            let held = |o: &Json| o["style"]["press_translate"] == json!([0, 20]);
            assert!(first.is_none() || st(btn).count() == 0 && st(bye).all(held));
            let kept = |v, s: &Json| style_of(&b, v).is_none_or(|x| x == *s);
            assert!(kept(btn, &before) && kept(bye, &left));
            continue;
        }
        let pad = |o: &Json| o["id"] == bye && o["style"]["padding_top"] == 24;
        let si = os.iter().position(pad);
        let ei = os.iter().position(|o| o["id"] == bye && o["op"] == "exit");
        let p60 = style_of(&b, btn).unwrap()["press_translate"] == json!([0, 60]);
        assert!(si.is_some() && si < ei && p60);
    }
    let mut sof = boot_vp(&plan, 200., 1, &init).0;
    let sb = sof.resize_at(400., 600., 0.);
    assert!(presents(&sb, id(&sof, "mover")) == [(0., 300.)] && sof.engine.quiescent());
    let mut m = boot_vp(&plan, 800., 0, bp).0;
    let (root, mut ms) = (m.runner.roots()[0], vh_style(Tr, 50.));
    let children = [m.runner.kernel().node(root).unwrap().children(), vec![99]].concat();
    let tv = StyleValue::Text("translate 1s linear".into());
    ms.set_dynamic(StyleId::Transition, &tv).unwrap();
    let (id, node_type, patch) = (99, NodeType::View, Box::new(ms));
    let (a, b) = (Op::CreateView { id, node_type }, Op::SetStyle { id, patch });
    let ops3 = [a, b, Op::SetChildren { id: root, children }];
    let next = m.runner.kernel().epoch() + 1;
    let put = |r: &mut Runner<NoData>| r.kernel_mut().apply(0, next, &ops3);
    let receipt = m.commit_viewport_basis((400., 1000.), put).unwrap();
    m.viewport = (400., 1000.);
    let mounted = m.commit_into(&[Timed { at_ms: 0., receipt }], None, Batch::new());
    assert!(presents(&mounted, 99) == [(0., 500.)] && m.engine.quiescent());
}
#[test]
fn consumers_keyframes_svg_paint_and_native_regions() {
    // Pressed views' styles and props, a keyframe's endpoint, the paint after them
    // (including a restated parent over a resized child with its own filled colour),
    // a node in a native region pending or current, and an unbound transform drag.
    let seen = [
        "rbtn", "icon", "inh", "red", "own", "btn", "face", "par", "snap", "kid",
    ];
    let mut ps: Vec<_> = seen[..8].iter().map(|&n| (n, Pr, 10.)).collect();
    ps.extend([("snap", Tr, 50.), ("rmover", Tr, 50.), ("dragt", Tr, 50.)]);
    for anim in [1, 2] {
        // `inh`'s background has settled by the last two: under the parent's moving
        // `color`, then at its end
        for (t0, t1) in [(1200., 1700.), (1100., 1200.), (100., 2500.), (100., 1e4)] {
            let w = if t1 == 2500. { 600. } else { 400. };
            let run = |p: &[u8], ps: &[Patch<'_>], screen: bool| {
                let (mut x, b0) = boot_vp(p, 200., 2, ps);
                (anim == 2).then(|| settle_region(&mut x));
                (w > 400.).then(|| hold(&mut x, &b0));
                x.tick(t0);
                x.dispatch_at(id(&x, "inh"), Event::Press, t0);
                (t1 > t0 + 1000.).then(|| x.tick(t0 + 1000.));
                // Another session lives through the view change: this one binds its roles
                let other = boot_vp(&compile(OTHER_THEME), 200., 0, &[]);
                let b = match screen {
                    true => view_at(&mut x, Some((400., 600.)), (None, None), t1),
                    false => x.resize_at(w, 600., t1),
                };
                drop(other);
                let [r, d] = ["rmover", "dragt"].map(|n| id(&x, n));
                let (now, d0) = (seen.map(|n| looks(&x, &b, n)), tr_y(&x, d, false));
                let region = settle_region(&mut x);
                let later = x.tick(t1 + 600.);
                let moved = [&b, &region, &later].map(|b| presents(b, r));
                let target = (tr_y(&x, r, true), [d0, tr_y(&x, d, false)]);
                (now, seen.map(|n| looks(&x, &later, n)), (moved, target))
            };
            // One session at a time: `present` binds no roles (`QUEUE.md`)
            let twin = run(&scene(true, 0, anim), &[], false);
            assert_eq!(twin.0[9].1["text_color"], json!([255, 0, 0, 255]));
            // A screen-only change is the twin's resize only at the pane's width
            for screen in [false, true].into_iter().filter(|s| !s || w == 400.) {
                let (now, later, r) = run(&scene(false, 0, anim), &ps, screen);
                let at = format!("anim {anim}, at {t1}, screen {screen}");
                let end = 10 - usize::from(screen);
                assert_eq!(now[..end], twin.0[..end], "{at}");
                assert_eq!(later[..end], twin.1[..end], "{at} + 600");
                let pending = anim == 1 || w > 400.;
                assert!(r == twin.2 && r.1 .0 == 300. && r.0[0].is_empty() == pending);
            }
            // The drag held at 200 pt returns toward 300 pt, half-way at once
            assert!(twin.2 .1 .1 == if w > 400. { [250., 300.] } else { [200., 300.] });
        }
    }
}
/// A transform drag on `dragt` held at 200 pt, bound as the boot batch says
/// (v3 packets, `transform_drag_tests.rs`): its geometry, then the hold.
fn hold(h: &mut Host<NoData>, boot: &str) {
    let is = |o: &Json| o["op"] == "transform-drag";
    let td = ops(boot).into_iter().find(is).unwrap();
    let key = |k: &str| td[k].as_str().unwrap().parse::<u64>().unwrap();
    let ids = ["runtime", "handleKey", "targetKey", "clipKey"].map(key);
    for (op, v) in [(10u32, [200.; 4]), (11, [0., 200., 1., 0.])] {
        let mut b: Vec<u8> = [3, op].into_iter().flat_map(u32::to_le_bytes).collect();
        b.extend(ids.into_iter().chain([1, 0, 0]).flat_map(u64::to_le_bytes));
        b.extend(v.into_iter().chain([0.; 4]).flat_map(f64::to_le_bytes));
        let reply = h.transform_motion(&b).finish();
        assert!(reply.contains("\"accepted\":true"));
    }
}
#[test]
fn restated_press_keeps_an_inherited_filled_color() {
    // `inh`, `grand` and `edge` show the colour of an ancestor's `forwards` fill,
    // settled or still moving (`sib` is never pressed); `red` and `kid` their own
    // fill, `edge` its own settled border colour (Core Animation plays a
    // `background-color` animation: `svg::BOX_LOWERED`); `par` restates over `kid`
    let plan = |parent: &str| {
        compile(&format!(
            r##"keyframes toWhite
  to color="#ffffff"
keyframes toRed
  to color="#ff0000"
keyframes toGreen
  to border-color="#00ff00"
component App
  action noop
    let x = 0
  view
    column width="100%" height="100%"
      column color="#ff0000" animation="toWhite {parent} linear forwards"
        text "S" testId="sib"
        button "Inh" testId="inh" height=20 press=noop
          :active
            translate="0px 20px"
        column
          button "Grand" testId="grand" height=20 press=noop
            :active
              translate="0px 20px"
        button "Red" testId="red" height=20 press=noop animation="toRed 1s linear forwards"
          :active
            translate="0px 20px"
        button "Edge" testId="edge" height=20 press=noop border-width=2 border-style="solid" border-color="#000000" animation="toGreen 500ms linear forwards"
          :active
            translate="0px 20px"
      column testId="par" color="#ff0000" press=noop animation="toWhite 1s linear forwards"
        :active
          translate="0px 20px"
        text "K" testId="kid" animation="toRed 1s linear forwards"
"##
        ))
    };
    let pressed = ["inh", "grand", "red", "edge", "par"];
    let ps = pressed.map(|n| (n, Pr, 10.));
    let (white, red) = (json!([255, 255, 255, 255]), json!([255, 0, 0, 255]));
    let shown = |h: &Host<NoData>, n| parse(&h.mirror[&id(h, n)].style);
    for settled in [true, false] {
        let mut h = boot_vp(&plan(if settled { "1s" } else { "10s" }), 200., 0, &ps).0;
        h.tick(1000.);
        h.tick(1200.);
        let kid = id(&h, "kid");
        // A resize, then a screen change
        for (at, screen, y) in [(1500., false, 60), (1600., true, 80)] {
            let b = match screen {
                true => view_at(&mut h, Some((400., 800.)), (None, None), at),
                false => h.resize_at(400., 600., at),
            };
            let inherited = if settled {
                white.clone()
            } else {
                shown(&h, "sib")["text_color"].clone()
            };
            assert!(
                settled || inherited != white && inherited != red,
                "{inherited}"
            );
            let want = [
                ("inh", &inherited),
                ("grand", &inherited),
                ("edge", &inherited),
                ("par", &white),
                ("red", &red),
            ];
            // `par` restated alone: `kid` keeps its own fill and is not re-sent
            assert!(style_of(&b, kid).is_none() && shown(&h, "kid")["text_color"] == red);
            for (n, c) in want {
                let st = style_of(&b, id(&h, n)).unwrap();
                assert!(
                    st["press_translate"] == json!([0, y]) && st["text_color"] == *c,
                    "{n} {st}"
                );
                assert_eq!(shown(&h, n), st, "{n}");
            }
            assert_eq!(
                shown(&h, "edge")["border_color_top"],
                json!([0, 255, 0, 255])
            );
        }
    }
}
#[test]
fn a_screen_change_runs_due_timers_before_its_sample() {
    // A fade a timer starts at 100 ms, the screen taller at 500 ms
    let plan = compile(
        r#"component App
  state faded = false
  action fade
    faded = true
  task t mount
    after(100, fade)
  view
    column width="100%" height="100%"
      box testId="fade" width=40 height=40 opacity=(faded ? 0 : 1) transition="opacity 1s linear"
      box testId="mover" width=40 height=40 translate="0px 100px" transition="translate 1s linear"
"#,
    );
    let run = |ps: &[Patch<'_>]| {
        let mut h = boot_vp(&plan, 200., 0, ps).0;
        view_at(&mut h, Some((400., 600.)), (None, None), 500.);
        h.advance(500.);
        h.tick(500.);
        let at = opacity(&h);
        h.tick(800.);
        [at, opacity(&h), tr_y(&h, id(&h, "mover"), false)]
    };
    // Without a viewport translate the fade runs from 100 ms; the restated
    // `50vh` moves from 100 pt toward 300 pt from the call's sample
    let (base, restated) = (run(&[]), run(&[("mover", Tr, 50.)]));
    assert!((base[0] - 0.6).abs() < 1e-9 && base[2] == 100., "{base:?}");
    assert_eq!(restated[..2], base[..2]);
    assert!((restated[2] - 160.).abs() < 1e-9, "{restated:?}");
}
#[test]
fn a_screen_changes_due_timer_paints_under_its_own_roles() {
    // A timer due before the screen change starts a transition on a view whose
    // paint reads `AccentColor`
    let plan = compile(
        r#"component App
  state lit = false
  action light
    lit = true
  task t mount
    after(100, light)
  view
    column width="100%" height="100%"
      text "A" testId="accent" background-color="AccentColor" color=(lit ? "AccentColor" : "CanvasText") transition="color 1s linear"
      box testId="mover" width=40 height=40 translate="0px 100px" transition="translate 1s linear"
"#,
    );
    let run = |themed: bool| {
        let mut h = boot_vp(&plan, 200., 0, &[("mover", Tr, 50.)]).0;
        let other = themed.then(|| boot_vp(&compile(OTHER_THEME), 200., 0, &[]));
        let b = view_at(&mut h, Some((400., 600.)), (None, None), 500.);
        drop(other);
        let later = h.tick(1000.);
        (
            looks(&h, &b, "accent"),
            looks(&h, &later, "accent"),
            parse(&b)["error"].clone(),
        )
    };
    let alone = run(false);
    assert!(alone.2.is_null() && alone.1 .1["text_color"] != json!([255, 0, 0, 255]));
    assert_eq!(run(true), alone);
}
#[test]
fn a_screen_change_runs_no_timer_for_a_basis_it_keeps() {
    // A taller screen at the pane's width: `50vw` keeps its 200 pt, as `200px` does
    let plan = compile(
        r#"component App
  state fired = false
  action fire
    fired = true
  task t mount
    after(100, fire)
  view
    column width="100%" height="100%"
      box testId="mover" width=40 height=40 translate="0px 200px"
"#,
    );
    for vw in [false, true] {
        let mut h = boot_vp(&plan, 200., 0, &[]).0;
        let mover = id(&h, "mover");
        if vw {
            let mut patch = Box::new(StyleProps::default());
            let half = [Pt(0.), Vp(exact_kernel::ViewportUnit::Vw, 50.)];
            patch.set_viewport_translate(Tr, half).unwrap();
            patch.written.set(Tr);
            let next = h.runner.kernel().epoch() + 1;
            let ops = [Op::SetStyle { id: mover, patch }];
            let receipt = h.runner.kernel_mut().apply(0, next, &ops).unwrap();
            h.commit_into(&[Timed { at_ms: 0., receipt }], None, Batch::new());
            assert!(h.runner.kernel().restated_is_empty());
        }
        let b = view_at(&mut h, Some((400., 600.)), (None, None), 500.);
        assert_eq!(h.runner.slot("fired"), Some(&Value::Bool(false)), "vw={vw}");
        assert_eq!(h.runner.timer_due_ms(), Some(100.), "vw={vw}");
        assert!(presents(&b, mover).is_empty() && tr_y(&h, mover, false) == 200.);
    }
}

#[test]
fn rem_translate_and_press_translate_follow_root_font_size() {
    let plan = compile(
        r#"component App
  state on = false
  action flip
    on = not on
  view
    column width="100%" height="100%"
      view press=flip testId="sw" width="2.5rem" height="1.5rem"
        :active
          translate = "calc(1rem - 4px) 0.5rem"
        view width="1.125rem" height="1.125rem" testId="thumb" translate=(on ? "calc(1rem - 4px) 0px" : "0px 0px")
      view testId="depth" width=40 height=40 translate="1rem 0px calc(2rem - 6px)"
"#,
    );
    let (mut h, boot) = boot_vp(&plan, 200., 0, &[]);
    let (sw, thumb, depth) = (id(&h, "sw"), id(&h, "thumb"), id(&h, "depth"));

    // At 16pt root: press_translate = [12, 8], depth = (16, 0), translate_z = 26.
    assert_eq!(
        style_of(&boot, sw).unwrap()["press_translate"],
        json!([12, 8])
    );
    assert_eq!(presents(&boot, depth), vec![(16., 0.)]);
    assert_eq!(style_of(&boot, depth).unwrap()["translate_z"], json!(26));

    // Tap switch -> thumb moves to calc(1rem - 4px) = 12pt.
    let tap = h.dispatch(sw, exact_runner::Event::Press);
    assert_eq!(presents(&tap, thumb), vec![(12., 0.)]);

    // Changing root font size to 24pt updates thumb (20), depth (24, z=42), and press_translate ([20, 12]).
    let scaled = h.set_root_font_size(24.);
    assert_eq!(presents(&scaled, thumb), vec![(20., 0.)]);
    assert_eq!(presents(&scaled, depth), vec![(24., 0.)]);
    assert_eq!(style_of(&scaled, depth).unwrap()["translate_z"], json!(42));
    assert_eq!(
        style_of(&scaled, sw).unwrap()["press_translate"],
        json!([20, 12])
    );
}

#[test]
fn authored_viewport_translate_and_press_follow_resize() {
    let plan = compile(
        r#"component App
  action go
    let x = 1
  view
    column width="100%" height="100%"
      view press=go testId="card" width=40 height=40 translate="1rem 50vh"
        :active
          translate = "5vw 10dvh"
"#,
    );
    let (mut h, boot) = boot_vp(&plan, 200., 0, &[]);
    let card = id(&h, "card");
    assert_eq!(presents(&boot, card), vec![(16., 100.)]);
    assert_eq!(
        style_of(&boot, card).unwrap()["press_translate"],
        json!([20, 20])
    );
    let taller = view_at(&mut h, Some((800., 600.)), (None, None), 100.);
    assert_eq!(presents(&taller, card), vec![(16., 300.)]);
    assert_eq!(
        style_of(&taller, card).unwrap()["press_translate"],
        json!([40, 60])
    );
    let scaled = h.set_root_font_size(24.);
    assert_eq!(presents(&scaled, card), vec![(24., 300.)]);
}

#[test]
fn native_content_region_restates_press_translate_in_pending_and_current() {
    let plan = compile(
        r#"component App
  action go
    let x = 1
  view
    column width="100%" height="100%"
      view id="o" width="100%" height=200 overflow="hidden"
        view id="c" width="100%" height="100%"
          text "hello"
          button "R" testId="rbtn" height=20 press=go
            :active
              translate="0px 10vh"
        text id="p" "Loading"
"#,
    );
    // Boot in native content region mode: region starts pending (unpromoted).
    let (mut h, _) = boot_vp(&plan, 200., 2, &[]);
    let rbtn = id(&h, "rbtn");
    // Restate while the native content region is still pending, then promote.
    let _ = view_at(&mut h, Some((400., 600.)), (None, None), 100.);
    let promoted = settle_region(&mut h);
    assert_eq!(
        style_of(&promoted, rbtn).unwrap()["press_translate"],
        json!([0, 60]),
        "pending region must promote with restated press_translate: {promoted}"
    );
    // Now the region is current: restate again and verify the current region updates.
    let res = view_at(&mut h, Some((400., 800.)), (None, None), 200.);
    let updated = settle_region(&mut h);
    let current_style = style_of(&updated, rbtn).or_else(|| style_of(&res, rbtn));
    assert_eq!(
        current_style.unwrap()["press_translate"],
        json!([0, 80]),
        "current region must rebuild with restated press_translate: res={res} updated={updated}"
    );
}
