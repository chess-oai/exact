use super::*;
use exact_kernel::{
    Dimension, MonospaceMeasurer, Op, StyleId, StyleProps, TextMeasureRequest, TextMetrics,
};
use exact_motion::{HoldEnd, Value};
use exact_runner::{DataError, Value as DataValue};
use std::{cell::Cell, rc::Rc};

struct Empty;
impl DataSource for Empty {
    fn query(&mut self, name: &str, _: &[DataValue]) -> Result<DataValue, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}
fn boot(measurer: Box<dyn TextMeasurer>) -> Host<Empty> {
    let mut h = Host::boot(&contract::compile("component App\n  view\n    box width=400 height=300\n      box testId=\"panel\" width=300 height=180 box-sizing=\"border-box\" transition=\"height -exact-spring(300,30,1), translate -exact-spring(300,30,1)\"\n        text \"words wrapping in the panel\"\n").unwrap().encode(), Empty, measurer, 400., 300.).unwrap().0;
    h.pin_lowering(false);
    h
}
fn panel(h: &Host<Empty>) -> ViewId {
    h.kernel()
        .node_by_key(h.kernel().find_by_test_id("panel")[0])
        .unwrap()
        .id
}
fn style(h: &mut Host<Empty>, patch: StyleProps) -> Option<String> {
    let id = panel(h);
    let root = h.roots()[0];
    let receipt = h
        .runner
        .kernel_mut()
        .apply(
            root,
            0,
            &[Op::SetStyle {
                id,
                patch: Box::new(patch),
            }],
        )
        .unwrap();
    h.commit(
        &[Timed {
            at_ms: h.now_ms,
            receipt,
        }],
        None,
    )
}
#[test]
fn unsupported_height_retires_only_height_and_numeric_readoption_keeps_registration() {
    for height in [
        Dimension::Auto,
        Dimension::Percent(50.),
        Dimension::Env(exact_kernel::Edge::Top, 0.),
    ] {
        let mut h = boot(Box::new(MonospaceMeasurer::default()));
        let panel = panel(&h);
        h.set_height_owner(Some(panel)).unwrap();
        let owner = h.height_owner();
        let held = h.hold_begin(panel, Property::Height, 0.).unwrap().unwrap();
        let translate = h
            .hold_begin(panel, Property::Translate, 0.)
            .unwrap()
            .unwrap();
        h.hold_update(held.token, Value::scalar(250.), 0.).unwrap();
        let mut patch = StyleProps::default().with_rows(|rows| {
            rows.height = height;
        });
        patch.mask.set(StyleId::Height);
        assert!(style(&mut h, patch).is_none());
        assert_eq!(h.height_owner(), owner);
        assert!(!h.has_hold(held.token));
        assert!(h.has_hold(translate.token));
        assert!(h.height_projection.is_none());
        assert!(h
            .hold_begin(panel, Property::Height, f64::NAN)
            .unwrap()
            .is_none());
        assert!(!h.hold_end(held.token, HoldEnd::Cancel, f64::NAN).unwrap());
        let mut patch = StyleProps::default().with_rows(|rows| {
            rows.height = Dimension::Points(100.);
        });
        patch.mask.set(StyleId::Height);
        assert!(style(&mut h, patch).is_none());
        assert_eq!(h.kernel().node(panel).unwrap().frame.height, 100.);
        let new = h.hold_begin(panel, Property::Height, 0.).unwrap().unwrap();
        assert_ne!(new.token, held.token);
        assert_eq!(new.value, Value::scalar(100.));
    }
}

#[test]
fn transition_clear_while_held_preserves_presentation_then_snaps_latest_target() {
    let mut h = boot(Box::new(MonospaceMeasurer::default()));
    let panel = panel(&h);
    h.set_height_owner(Some(panel)).unwrap();
    let held = h.hold_begin(panel, Property::Height, 0.).unwrap().unwrap();
    h.hold_update(held.token, Value::scalar(250.), 0.).unwrap();
    let mut patch = StyleProps::default().with_rows(|rows| {
        rows.height = Dimension::Points(100.);
    });
    patch.mask.set(StyleId::Height);
    patch.mask.set(StyleId::Transition);
    assert!(style(&mut h, patch).is_none());
    assert_eq!(h.kernel().node(panel).unwrap().frame.height, 250.);
    h.hold_end(held.token, HoldEnd::Cancel, 0.).unwrap();
    assert_eq!(h.kernel().node(panel).unwrap().frame.height, 100.);
    assert!(h.height_projection.is_none());
    assert!(!h.motion());
}

#[test]
fn raw_nonfinite_height_is_rejected_before_nonnegative_clamp() {
    for raw in [f64::NAN, f64::NEG_INFINITY, f64::INFINITY, f64::MAX] {
        assert!(height_px(raw).is_err(), "{raw}");
    }
    assert_eq!(height_px(-50.).unwrap(), 0.);
    assert_eq!(height_px(-f64::MAX).unwrap(), 0.);
    assert_eq!(height_px(20.).unwrap(), 20.);
}

struct Fallible(Rc<Cell<bool>>);
impl TextMeasurer for Fallible {
    fn measure(&mut self, r: &TextMeasureRequest<'_>) -> TextMetrics {
        let mut metrics = MonospaceMeasurer::default().measure(r);
        if self.0.get() {
            metrics.height = f32::NAN;
        }
        metrics
    }
}
#[test]
fn failed_layout_preserves_publication_and_recovery_reuses_current_projection() {
    let fail = Rc::new(Cell::new(false));
    let mut h = boot(Box::new(Fallible(fail.clone())));
    let panel = panel(&h);
    h.set_height_owner(Some(panel)).unwrap();
    let held = h.hold_begin(panel, Property::Height, 0.).unwrap().unwrap();
    h.hold_update(held.token, Value::scalar(250.), 0.).unwrap();
    let frame = h.kernel().node(panel).unwrap().frame;
    fail.set(true);
    let mut patch = StyleProps::default().with_rows(|rows| {
        rows.width = Dimension::Points(100.);
    });
    patch.mask.set(StyleId::Width);
    assert!(style(&mut h, patch).is_some());
    assert_eq!(h.kernel().node(panel).unwrap().frame, frame);
    assert!(h.has_hold(held.token));
    fail.set(false);
    assert!(h.resize(400., 300.).is_none());
    assert_eq!(h.kernel().node(panel).unwrap().frame.height, 250.);
    assert_eq!(h.kernel().node(panel).unwrap().frame.width, 100.);
    h.set_height_owner(None).unwrap();
    assert_eq!(h.kernel().node(panel).unwrap().frame.height, 180.);
}

#[test]
fn failed_begin_does_not_leave_a_token_the_caller_never_received() {
    let fail = Rc::new(Cell::new(false));
    let mut h = boot(Box::new(Fallible(fail.clone())));
    let panel = panel(&h);
    h.set_height_owner(Some(panel)).unwrap();
    let key = h.height_owner().unwrap();
    fail.set(true);
    let mut patch = StyleProps::default().with_rows(|rows| {
        rows.width = Dimension::Points(100.);
    });
    patch.mask.set(StyleId::Width);
    assert!(style(&mut h, patch).is_some());
    let frame = h.kernel().node(panel).unwrap().frame;
    assert!(h.hold_begin(panel, Property::Height, 0.).is_err());
    assert!(!h.engine.is_held(motion_node(key), Property::Height));
    assert_eq!(h.kernel().node(panel).unwrap().frame, frame);
    fail.set(false);
    assert!(h.resize(400., 300.).is_none());
    assert!(h.hold_begin(panel, Property::Height, 0.).unwrap().is_some());
}

#[test]
fn unchanged_held_height_does_not_layout_during_translate_frames() {
    let mut h = boot(Box::new(MonospaceMeasurer::default()));
    let panel = panel(&h);
    h.set_height_owner(Some(panel)).unwrap();
    let held = h.hold_begin(panel, Property::Height, 0.).unwrap().unwrap();
    h.hold_update(held.token, Value::scalar(250.), 0.).unwrap();
    let calls = h.layout_calls;
    let translate = h
        .hold_begin(panel, Property::Translate, 0.)
        .unwrap()
        .unwrap();
    h.hold_update(translate.token, Value::new(-80., 0.), 0.)
        .unwrap();
    h.hold_end(translate.token, HoldEnd::Cancel, 0.).unwrap();
    assert!(h.motion());
    for i in 1..30 {
        h.tick(i as f64 * 10.);
        h.hold_update(held.token, Value::scalar(250.), i as f64 * 10.)
            .unwrap();
    }
    assert_eq!(
        h.layout_calls, calls,
        "cached text/frames alone do not prove no layout"
    );
    assert!(h.resize(400., 200.).is_none());
    assert_eq!(
        h.layout_calls,
        calls + 1,
        "resize must still run projected layout"
    );
}

#[test]
fn same_live_owner_is_noop_while_hidden_or_unsupported() {
    for hidden in [false, true] {
        let mut h = boot(Box::new(MonospaceMeasurer::default()));
        let panel = panel(&h);
        h.set_height_owner(Some(panel)).unwrap();
        let owner = h.height_owner();
        let mut patch = StyleProps::default();
        if hidden {
            patch.display = exact_kernel::Display::None;
            patch.mask.set(StyleId::Display);
        } else {
            patch.height = Dimension::Auto;
            patch.mask.set(StyleId::Height);
        }
        assert!(style(&mut h, patch).is_none());
        let before = h.kernel().export(None).unwrap();
        let calls = h.layout_calls;
        h.set_height_owner(Some(panel)).unwrap();
        assert_eq!(h.height_owner(), owner);
        assert_eq!(h.layout_calls, calls);
        assert_eq!(h.now(), 0.);
        assert_eq!(h.kernel().export(None).unwrap(), before);
    }
}

fn vp_patch(row: StyleId, unit: exact_kernel::ViewportUnit, n: f32) -> StyleProps {
    use exact_kernel::style::relative::TranslateLength::{Points, Viewport};
    let axes = match unit {
        exact_kernel::ViewportUnit::Vw => [Viewport(unit, n), Points(0.)],
        _ => [Points(0.), Viewport(unit, n)],
    };
    let mut patch = StyleProps::default();
    patch.set_viewport_translate(row, axes).unwrap();
    patch
}

fn commit_style<D: DataSource>(h: &mut Host<D>, id: ViewId, patch: StyleProps) {
    let (root, epoch) = (h.roots()[0], h.kernel().epoch() + 1);
    let op = Op::SetStyle {
        id,
        patch: Box::new(patch),
    };
    let receipt = h.runner.kernel_mut().apply(root, epoch, &[op]).unwrap();
    let timed = [Timed {
        at_ms: h.now_ms,
        receipt,
    }];
    assert_eq!(h.commit(&timed, None), None);
}

#[test]
fn viewport_translate_receipt_free_resize_set_window_display_and_press_present() {
    use crate::presenter::{PainterChoice, Presenter, Window};
    use exact_kernel::ViewportUnit::Vh;
    use exact_runner::viewport::DisplayMode;
    use std::path::PathBuf;

    let src = "component App\n  view\n    column width=\"100%\" height=\"100%\"\n      box testId=\"snap\" width=40 height=40 translate=\"0 10px\"\n      box testId=\"anim\" width=40 height=40 transition=\"translate 1s linear\"\n      button \"Hold\" testId=\"btn\" width=40 height=40\n";
    let (mut p, err) = Presenter::boot_with(
        &crate::test_plan(src),
        (),
        (400., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    p.host.pin_lowering(false);
    let id_of = |p: &Presenter<()>, name| {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (snap_id, anim_id, btn_id) = (id_of(&p, "snap"), id_of(&p, "anim"), id_of(&p, "btn"));
    let btn_key = p.host.kernel().node(btn_id).unwrap().key;

    commit_style(&mut p.host, snap_id, vp_patch(StyleId::Translate, Vh, 50.));
    assert_eq!(p.host.presented(snap_id).translate, (0., 100.));
    commit_style(&mut p.host, anim_id, vp_patch(StyleId::Translate, Vh, 50.));
    let _ = p.clock(1000.);
    assert_eq!(p.host.presented(anim_id).translate, (0., 100.));
    commit_style(
        &mut p.host,
        btn_id,
        vp_patch(StyleId::PressTranslate, Vh, 10.),
    );
    p.host
        .press_feedback(btn_key, press::Edge::Down, 1000., false);
    assert_eq!(p.host.presented(btn_id).press_translate, [0., 0., 20., 0.]);
    let _ = p.frame();

    let win = Window {
        size: (400., 600.),
        ..Window::default()
    };
    assert_eq!(p.set_window(win), None);
    assert!(p.host.kernel().restated_is_empty());
    assert_eq!(p.host.presented(snap_id).translate, (0., 300.));
    assert_eq!(p.host.presented(anim_id).translate, (0., 100.));
    assert_eq!(p.host.presented(btn_id).press_translate, [0., 0., 60., 0.]);
    let _ = p.frame();
    let _ = p.clock(1500.);
    assert!((p.host.presented(anim_id).translate.1 - 200.).abs() < 1e-2);
    let _ = p.clock(2000.);
    assert_eq!(p.host.presented(anim_id).translate, (0., 300.));

    assert_eq!(
        p.set_window_display((400., 800.), 2., DisplayMode::Fullscreen, true, None),
        None
    );
    assert!(p.host.kernel().restated_is_empty());
    assert_eq!(p.host.presented(snap_id).translate, (0., 400.));
    assert_eq!(p.host.presented(anim_id).translate, (0., 300.));
    assert_eq!(p.host.presented(btn_id).press_translate, [0., 0., 80., 0.]);
    let _ = p.frame();
    let _ = p.clock(2500.);
    assert!((p.host.presented(anim_id).translate.1 - 350.).abs() < 1e-2);

    assert!(p.resize(0., 600.).is_some());
    assert!(p.host.kernel().restated_is_empty());
    assert_eq!(p.host.presented(snap_id).translate, (0., 400.));
}

fn resize_with<D: DataSource>(
    h: &mut Host<D>,
    width: f32,
    height: f32,
    commit: impl FnOnce(
        &mut Runner<D>,
    ) -> Result<Option<exact_kernel::CommitReceipt>, exact_runner::RunnerError>,
) -> Option<String> {
    let receipt = h.commit_viewport_basis(Some((width, height)), commit);
    h.fit_viewport(width, height, receipt)
}

#[test]
fn viewport_translate_basis_before_commit_mounts_at_new_size_coalesces_equal_target_and_rolls_back()
{
    use exact_kernel::ViewportUnit::{Vh, Vw};
    use exact_kernel::{NodeType, StyleValue};

    let src = "component App\n  view\n    box width=\"100%\" height=\"100%\"\n      box testId=\"panel\" width=40 height=40 transition=\"translate 1s linear\"\n";
    let mut h = Host::boot(
        &crate::test_plan(src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        400.,
        800.,
    )
    .unwrap()
    .0;
    h.pin_lowering(false);
    let (root, existing, mounted_id) = (h.roots()[0], panel(&h), 999);
    // 1. Mount a `50vh` node during a resize to 1000 px: starts at 500 px with no transition.
    let err = resize_with(&mut h, 400., 1000., |r| {
        let mut s = vp_patch(StyleId::Translate, Vh, 50.);
        s.set_dynamic(
            StyleId::Transition,
            &StyleValue::Text("translate 1s linear".into()),
        )
        .unwrap();
        let ops = [
            Op::CreateView {
                id: mounted_id,
                node_type: NodeType::View,
            },
            Op::SetStyle {
                id: mounted_id,
                patch: Box::new(s),
            },
            Op::SetChildren {
                id: root,
                children: vec![existing, mounted_id],
            },
        ];
        let epoch = r.kernel().epoch() + 1;
        Ok(Some(r.kernel_mut().apply(root, epoch, &ops).unwrap()))
    });
    assert_eq!(err, None);
    assert!(h.kernel().restated_is_empty());
    assert_eq!(h.presented(mounted_id).translate, (0., 500.));
    assert!(!h.motion(), "newly mounted 50vh node must start at 500 px");

    // 2. Switch `50vw` at width 400 to `25vw` at width 800 mid-transition: target stays 200 px.
    commit_style(&mut h, existing, vp_patch(StyleId::Translate, Vw, 50.));
    assert_eq!(h.advance(500.), None);
    assert!((h.presented(existing).translate.0 - 100.).abs() < 1e-2);
    let err = resize_with(&mut h, 800., 1000., |r| {
        let op = Op::SetStyle {
            id: existing,
            patch: Box::new(vp_patch(StyleId::Translate, Vw, 25.)),
        };
        let epoch = r.kernel().epoch() + 1;
        Ok(Some(r.kernel_mut().apply(root, epoch, &[op]).unwrap()))
    });
    assert_eq!(err, None);
    assert!(h.kernel().restated_is_empty());
    assert!((h.presented(existing).translate.0 - 100.).abs() < 1e-2);
    assert_eq!(h.advance(750.), None);
    assert!((h.presented(existing).translate.0 - 150.).abs() < 1e-2);
    assert_eq!(h.advance(1000.), None);
    assert_eq!(h.presented(existing).translate, (200., 0.));

    // 3. Refused `resize_with`, `set_window_view`, and `set_window_display` roll back basis and restates.
    let before_env = h.kernel().env();
    assert!(resize_with(&mut h, 400., 400., |_| {
        Err(exact_runner::RunnerError::InvalidViewport)
    })
    .is_some());
    assert_eq!(h.kernel().env(), before_env);
    assert!(h.kernel().restated_is_empty());
    assert_eq!(h.kernel().node(mounted_id).unwrap().style.translate.y, 500.);

    let guard_src = "shape Viewport\n  width: number\n  height: number\ncomponent App\n  resource v = exactViewport() as shape Viewport\n  derive guard = 1 / (v.height - 500)\n  view\n    box width=\"100%\" height=\"100%\"\n      box testId=\"panel\" width=40 height=40\n      text `${guard}`\n";
    let mut guarded = Host::boot(
        &crate::test_plan(guard_src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        400.,
        200.,
    )
    .unwrap()
    .0;
    let gid = panel(&guarded);
    commit_style(&mut guarded, gid, vp_patch(StyleId::Translate, Vh, 50.));
    assert!(guarded
        .set_window_view(Some((400., 500.)), None, None, None, None, None)
        .is_err());
    assert!(guarded.kernel().restated_is_empty());
    assert_eq!(guarded.kernel().env().viewport_height, 200.);
    assert_eq!(guarded.kernel().viewport_basis(), (400., 200.));
    assert_eq!(guarded.kernel().node(gid).unwrap().style.translate.y, 100.);
    assert!(guarded
        .set_window_display(
            400.,
            500.,
            2.,
            exact_runner::viewport::DisplayMode::Fullscreen,
            true,
            None,
        )
        .is_some());
    assert!(guarded.kernel().restated_is_empty());
    assert_eq!(guarded.kernel().env().viewport_height, 200.);
    assert_eq!(guarded.kernel().viewport_basis(), (400., 200.));
    assert_eq!(guarded.kernel().node(gid).unwrap().style.translate.y, 100.);
}

#[test]
fn viewport_translate_restates_lowered_android_animation_base() {
    use exact_kernel::ViewportUnit::Vh;
    let src = "keyframes slide\n  from translate=\"0 0\"\ncomponent App\n  state go = false\n  action start\n    go = true\n  view\n    box width=400 height=200\n      button \"Go\" testId=\"go\" press=start width=20 height=20\n      box testId=\"panel\" width=40 height=40 animation=(go ? \"slide 1s linear both\" : \"none\")\n";
    let mut h = Host::boot(
        &crate::test_plan(src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        400.,
        200.,
    )
    .unwrap()
    .0;
    h.pin_lowering(true);
    let id = panel(&h);
    let key = h.kernel().node(id).unwrap().key;
    commit_style(&mut h, id, vp_patch(StyleId::Translate, Vh, 50.));
    assert_eq!(h.presented(id).translate, (0., 100.));

    let go = h
        .kernel()
        .node_by_key(h.kernel().find_by_test_id("go")[0])
        .unwrap()
        .id;
    assert_eq!(h.dispatch_at(go, exact_runner::Event::Press, 0.), None);
    assert_ne!(h.lowered_mask(key), 0);
    let epoch_before = h.lowered_epoch();
    let tracks_before = h.layer_tracks(key, &h.presented(id), (40., 40.), &[]);
    assert!(tracks_before.contains(&100.0f32.to_bits()));

    assert_eq!(h.resize(400., 600.), None);
    assert!(h.kernel().restated_is_empty());
    assert!(h.lowered_epoch() > epoch_before);
    assert!(h.lowered_changed_after(key, epoch_before));
    assert_eq!(h.presented(id).translate, (0., 300.));
    let tracks_after = h.layer_tracks(key, &h.presented(id), (40., 40.), &[]);
    assert_ne!(tracks_after, tracks_before);
    assert!(tracks_after.contains(&300.0f32.to_bits()));
}

#[test]
fn viewport_translate_seeks_height_projection_with_restate() {
    use exact_kernel::{StyleValue, ViewportUnit::Vh};
    let mut h = boot(Box::new(MonospaceMeasurer::default()));
    let id = panel(&h);
    h.set_height_owner(Some(id)).unwrap();
    let mut patch = vp_patch(StyleId::Translate, Vh, 50.);
    patch.height = Dimension::Points(100.);
    patch.mask.set(StyleId::Height);
    patch
        .set_dynamic(
            StyleId::Transition,
            &StyleValue::Text("height 1s linear, translate 1s linear".into()),
        )
        .unwrap();
    commit_style(&mut h, id, patch);
    assert_eq!(h.advance(1000.), None);
    assert_eq!(h.presented(id).translate, (0., 150.));

    let mut grow = StyleProps::default().with_rows(|rows| {
        rows.height = Dimension::Points(200.);
    });
    grow.mask.set(StyleId::Height);
    commit_style(&mut h, id, grow);
    h.now_ms = 1500.;
    assert_eq!(h.resize(400., 600.), None);
    assert!(h.kernel().restated_is_empty());
    assert!((h.kernel().node(id).unwrap().frame.height - 150.).abs() < 1e-2);
    assert_eq!(h.presented(id).translate, (0., 150.));
    assert_eq!(h.advance(2000.), None);
    assert!((h.presented(id).translate.1 - 225.).abs() < 1e-2);
}

#[test]
fn viewport_translate_press_only_resize_presents_completed_fade() {
    use crate::presenter::{PainterChoice, Presenter};
    use exact_kernel::ViewportUnit::Vh;
    use std::path::PathBuf;

    let src = "component App\n  state faded = false\n  action fade\n    faded = true\n  view\n    column width=\"100%\" height=\"100%\"\n      button \"Fade\" testId=\"go\" press=fade width=40 height=40\n      box testId=\"fader\" width=40 height=40 opacity=(faded ? 0 : 1) transition=\"opacity 1s linear\"\n      button \"Hold\" testId=\"btn\" width=40 height=40\n";
    let (mut p, err) = Presenter::boot_with(
        &crate::test_plan(src),
        (),
        (400., 200.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    p.host.pin_lowering(false);
    let id_of = |p: &Presenter<()>, name| {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let (go, fader, btn) = (id_of(&p, "go"), id_of(&p, "fader"), id_of(&p, "btn"));
    commit_style(&mut p.host, btn, vp_patch(StyleId::PressTranslate, Vh, 10.));
    assert_eq!(p.host.dispatch_at(go, exact_runner::Event::Press, 0.), None);
    assert_eq!(p.after_commit(), None);
    assert_eq!(p.host.presented(fader).opacity, 1.);
    assert!(p.host.motion());

    assert_eq!(p.host.host_launch("/unmatched", 1000.), Ok(false));
    assert_eq!(p.resize(400., 600.), None);
    assert!(!p.host.motion());
    assert_eq!(
        p.host.presented(fader).opacity,
        0.,
        "completed opacity fade must not stay painted at 1 after press-only restate"
    );
}

#[test]
fn viewport_translate_refused_resize_preserves_inflight_content_region_measurement() {
    use crate::content_region::{test_hooks, test_service, ContentRegionRegistration};
    use crate::presenter::{PainterChoice, Presenter};
    use exact_runner::viewport::DisplayMode;
    use std::path::PathBuf;

    let _service = test_service();
    let src = r#"shape Viewport
  width: number
  height: number
component App
  resource v = exactViewport() as shape Viewport
  derive guard = 1 / (v.height - 600)
  view
    column width="100%" height="100%"
      text `${guard}` height=24
      view id="owner" width=400 height=200 overflow-x="hidden" overflow-y="hidden"
        scroll id="content" width=400 height=200
          view height=300
            text "Measuring paragraph" testId="measure" font-size="10vh"
        text "Preparing content" id="pending" position="absolute"
"#;

    let completion = test_hooks::Completion::new();
    let gate = test_hooks::next_text();
    let (mut p, err) = Presenter::boot_region_with_fixture_fonts(
        &crate::test_plan(src),
        (),
        (400., 200.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
        ContentRegionRegistration {
            activate: None,
            owner: "owner",
            content: "content",
            pending: "pending",
        },
    )
    .unwrap();
    assert!(err.is_none(), "{err:?}");
    let _ = p.frame();
    completion.until(&mut p, "catalog initialization watchdog", |p| {
        p.host.poll_content_region().unwrap()
    });
    gate.entered();
    let measure_id = {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id("measure")[0]).unwrap().id
    };
    let pending = p
        .host
        .kernel()
        .region_text_request()
        .cloned()
        .expect("in-flight measurement request");
    let rev_before = pending.stamp().metric_revision();
    assert_eq!(
        p.host
            .kernel()
            .node(measure_id)
            .unwrap()
            .paragraph_stamp()
            .unwrap()
            .metric_revision(),
        rev_before
    );

    // Repeating refused resizes must leave both the pending request and the
    // paragraph's metric revision intact, so one answer publishes the region.
    for _ in 0..3 {
        assert!(p.resize(400., 600.).is_some());
        assert!(p.host.kernel().region_text_request() == Some(&pending));
        assert!(p
            .host
            .set_window_view(Some((400., 600.)), None, None, None, None, None)
            .is_err());
        assert!(p.host.kernel().region_text_request() == Some(&pending));
        assert!(p
            .set_window_display((400., 600.), 1., DisplayMode::Fullscreen, true, None)
            .is_some());
        assert!(p.host.kernel().region_text_request() == Some(&pending));
    }
    assert_eq!(
        p.host
            .kernel()
            .node(measure_id)
            .unwrap()
            .paragraph_stamp()
            .unwrap()
            .metric_revision(),
        rev_before,
        "refused resizes must not advance font-size: 10vh paragraph metric revision"
    );

    drop(gate);
    let mut polls_with_work = 0usize;
    completion.until(&mut p, "content region completion watchdog", |p| {
        polls_with_work += usize::from(p.host.poll_content_region().unwrap());
        p.host.content_region().unwrap().receipt().unwrap().current
    });
    assert_eq!(
        polls_with_work, 1,
        "region must publish from the single in-flight answer without re-measuring"
    );
}

#[test]
fn viewport_translate_height_drag_panel_em_vh_matches_main_on_resize() {
    use crate::presenter::{PainterChoice, Presenter};
    use exact_kernel::ViewportUnit::Vh;
    use std::path::PathBuf;

    let src = r#"component App
  state seen = 0
  action release(h: number, v: number)
    seen = h + v
  view
    box width="100%" height="100%"
      column id="panel" testId="panel" width=300 height="1em" font-size="10vh" box-sizing="border-box" transition="height 1s linear"
        box testId="handle" heightDragFor="panel" heightrelease=release height=20 touch-action="none"
          text "drag"
      box testId="mover" width=20 height=20
        text "m"
"#;
    for with_translate in [false, true] {
        let (mut p, err) = Presenter::boot_with(
            &crate::test_plan(src),
            (),
            (400., 200.),
            1.,
            PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(err.is_none(), "{err:?}");
        let id_of = |p: &Presenter<()>, name| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let (panel_id, mover_id) = (id_of(&p, "panel"), id_of(&p, "mover"));
        assert!(p.host.page_presented().is_none());
        // Settle the heightDragFor panel at height 20 px (10vh at height 200).
        assert_eq!(p.resize(400., 200.), None);
        let _ = p.clock(1000.);
        assert_eq!(p.host.kernel().node(panel_id).unwrap().frame.height, 20.);
        assert!(!p.host.motion());
        if with_translate {
            commit_style(&mut p.host, mover_id, vp_patch(StyleId::Translate, Vh, 50.));
            assert_eq!(p.host.presented(mover_id).translate.1, 100.);
        }

        assert_eq!(p.resize(400., 600.), None);
        assert_eq!(
            p.host.kernel().node(panel_id).unwrap().frame.height,
            60.,
            "with_translate={with_translate}: height: 1em under font-size: 10vh must snap to 60 px on resize like main"
        );
        assert!(!p.host.motion());
        if with_translate {
            assert_eq!(p.host.presented(mover_id).translate.1, 300.);
        }
        p.tick(1500.);
        assert_eq!(p.host.kernel().node(panel_id).unwrap().frame.height, 60.);
    }
}

#[test]
fn align_content_end_slack_syncs_on_first_frame_before_anchors_and_timelines() {
    use exact_runner::{CollectionFeedback, Event};

    let src = r#"keyframes reveal
  from opacity=0.2
  to opacity=1

component App
  state count = 1
  state compact = false
  action append
    count = count + 1
  action shrink
    compact = true
  view
    column width=300 height=440 display="flex" flex-direction="column"
      list id="transcript" testId="transcript" appearance="none" virtualized=true align-content="end" scroll-start="end" scrollFollowEnd=true estimated-item-height=32 flex=1 min-height=0
        for i in range(count) key=i
          box height=(compact ? 40 : 100) testId=`row-${i}` animation="reveal 1s linear both" animation-timeline="view()" animation-range="entry 0% entry 100%"
      button press=append testId="append" height=20
        text "Append"
      button press=shrink testId="shrink" height=20
        text "Shrink"
"#;
    let mut h = Host::boot(
        &crate::test_plan(src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        300.,
        440.,
    )
    .unwrap()
    .0;
    let id_of = |h: &Host<Empty>, name: &str| {
        let k = h.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let slack_id = |h: &Host<Empty>, list: ViewId| -> Option<ViewId> {
        let k = h.kernel();
        k.node(list)?
            .children()
            .into_iter()
            .find(|&v| k.is_collection_slack(v))
    };
    let frame_of = |h: &Host<Empty>, name: &str| {
        let k = h.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().frame
    };
    let list = id_of(&h, "transcript");
    let append = id_of(&h, "append");
    let shrink = id_of(&h, "shrink");
    let s0 = h.collections().pop().unwrap();
    assert!(h
        .collection_feedback(CollectionFeedback {
            view: list,
            revision: s0.revision,
            scroll_sequence: 1,
            offset: 0.0,
            port_main: 400.0,
            port_cross: 300.0,
            cross: 300.0,
            padding: [0.0, 0.0],
            measurements: vec![],
            focus_view: None,
            interaction_view: None,
        })
        .unwrap());
    let initial_slack = slack_id(&h, list).expect("initial slack spacer");
    assert_eq!(h.kernel().node(initial_slack).unwrap().frame.height, 300.0);

    // 1. Underflow shrink: first frame after append shrinks slack to 200 pt, places row-1
    // flush at y=300..400, and both scroll_anchors and view() timelines observe the final frames.
    h.arm_scroll_anchors(&[(list, (0., 310.))], (300., 440.));
    assert_eq!(h.dispatch_at(append, Event::Press, 10.), None);
    assert_eq!(h.kernel().node(initial_slack).unwrap().frame.height, 200.0);
    assert_eq!(
        h.scroll_anchors.take().get(&list).copied(),
        Some(-100.0),
        "scroll_anchors must observe the final slack-adjusted shift (-100, not -32)"
    );
    let r1 = frame_of(&h, "row-1");
    assert_eq!((r1.y, r1.height), (300.0, 100.0));
    let row1_id = id_of(&h, "row-1");
    assert!(
        (h.presented(row1_id).opacity - 1.0).abs() < 0.01,
        "view() timeline must observe final slack-adjusted frame (got opacity {})",
        h.presented(row1_id).opacity
    );

    // 2. Underflow -> overflow: append 3 more tall rows (500 > 400); slack spacer is destroyed,
    // removed from host.keys, and row-0 starts at y=0.
    let initial_slack_key = h.kernel().node(initial_slack).unwrap().key;
    for at in [20., 30., 40.] {
        assert_eq!(h.dispatch_at(append, Event::Press, at), None);
    }
    assert!(slack_id(&h, list).is_none());
    assert!(!h.keys.contains_key(&initial_slack_key));
    assert_eq!(
        h.engine
            .target(motion_node(initial_slack_key), Property::Opacity),
        None,
        "destroyed slack spacer must be retired from the motion engine"
    );
    assert_eq!(frame_of(&h, "row-0").y, 0.0);

    // 3. Overflow -> underflow: shrink rows in place (5 * 40 = 200 < 400); slack spacer is
    // created, registered in host.keys, and row-4 sits flush at y=360..400.
    assert_eq!(h.dispatch_at(shrink, Event::Press, 50.), None);
    let created = slack_id(&h, list).expect("slack spacer re-created");
    let created_key = h.kernel().node(created).unwrap().key;
    assert_eq!(h.keys.get(&created_key), Some(&created));
    assert_eq!(h.kernel().node(created).unwrap().frame.height, 200.0);
    let r4 = frame_of(&h, "row-4");
    assert_eq!(r4.y + r4.height, 400.0);

    // 4. Overflow again (11 * 40 = 440 > 400): re-created slack spacer is also retired cleanly.
    for i in 0..6 {
        assert_eq!(
            h.dispatch_at(append, Event::Press, 60. + i as f64 * 10.),
            None
        );
    }
    assert!(slack_id(&h, list).is_none());
    assert_eq!(
        h.engine.target(motion_node(created_key), Property::Opacity),
        None,
        "re-created slack spacer must also be retired from the motion engine"
    );
}

#[test]
fn nested_align_content_end_list_settles_inner_spacer_before_measuring_enclosing_row() {
    use exact_runner::{CollectionFeedback, Event};

    let src = r#"component App
  state innerCount = 1
  state secondHeight = 100
  action append100
    innerCount = 2
    secondHeight = 100
  action reset
    innerCount = 1
  action append150
    innerCount = 2
    secondHeight = 150
  view
    column width=300 height=460 display="flex" flex-direction="column"
      list id="outer" testId="outer" appearance="none" virtualized=true align-content="end" scroll-start="end" scrollFollowEnd=true estimated-item-height=32 flex=1 min-height=0
        for g in range(1) key=g
          column testId=`outer-row-${g}`
            list id="inner" testId="inner" appearance="none" virtualized=true align-content="end" scroll-start="end" scrollFollowEnd=true estimated-item-height=32 min-height=200 max-height=300
              for i in range(innerCount) key=i
                box height=(i == 1 ? secondHeight : 100) testId=`inner-row-${i}`
      button press=append100 testId="append100" height=20
        text "Append 100"
      button press=reset testId="reset" height=20
        text "Reset"
      button press=append150 testId="append150" height=20
        text "Append 150"
"#;
    let mut h = Host::boot(
        &crate::test_plan(src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        300.,
        460.,
    )
    .unwrap()
    .0;
    let id_of = |h: &Host<Empty>, name: &str| {
        let k = h.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let slack_id = |h: &Host<Empty>, list: ViewId| -> Option<ViewId> {
        let k = h.kernel();
        k.node(list)?
            .children()
            .into_iter()
            .find(|&v| k.is_collection_slack(v))
    };
    let send_port = |h: &mut Host<Empty>, view: ViewId, port_main: f64, seq: u64| {
        let rev = h
            .collections()
            .into_iter()
            .find(|c| c.view == view)
            .unwrap()
            .revision;
        assert!(h
            .collection_feedback(CollectionFeedback {
                view,
                revision: rev,
                scroll_sequence: seq,
                offset: 0.0,
                port_main,
                port_cross: 300.0,
                cross: 300.0,
                padding: [0.0, 0.0],
                measurements: vec![],
                focus_view: None,
                interaction_view: None,
            })
            .unwrap());
    };
    let outer = id_of(&h, "outer");
    let inner = id_of(&h, "inner");
    let append100 = id_of(&h, "append100");
    let reset = id_of(&h, "reset");
    let append150 = id_of(&h, "append150");
    send_port(&mut h, inner, 200.0, 1);
    send_port(&mut h, outer, 400.0, 1);

    // 1. Inner slack shrinks 68 -> 0 while settled inner height stays 200 pt:
    // outer row must stay measured at 200 pt and end at 400 (not 332).
    assert_eq!(h.dispatch_at(append100, Event::Press, 10.), None);
    assert!(slack_id(&h, inner).is_none());
    let outer_snap = h
        .collections()
        .into_iter()
        .find(|c| c.view == outer)
        .unwrap();
    assert_eq!(outer_snap.rows[0].size, 200.0);
    let outer_row = h.kernel().node(outer_snap.rows[0].view).unwrap().frame;
    assert_eq!((outer_row.y, outer_row.height), (200.0, 200.0));

    // 2. Single turn where BOTH inner slack (68 -> 0) and outer slack (200 -> 150) move:
    // inner grows from 200 to 250 pt (temporarily 300 pt before inner slack settles).
    assert_eq!(h.dispatch_at(reset, Event::Press, 20.), None);
    assert!(slack_id(&h, inner).is_some());
    assert_eq!(h.dispatch_at(append150, Event::Press, 30.), None);
    assert!(slack_id(&h, inner).is_none());
    let outer_snap = h
        .collections()
        .into_iter()
        .find(|c| c.view == outer)
        .unwrap();
    assert_eq!(outer_snap.rows[0].size, 250.0);
    let outer_row = h.kernel().node(outer_snap.rows[0].view).unwrap().frame;
    assert_eq!((outer_row.y, outer_row.height), (150.0, 250.0));
}

#[test]
fn receipt_free_resize_creating_slack_spacer_preserves_viewport_translate_restate() {
    use exact_kernel::ViewportUnit::Vh;
    use exact_runner::CollectionFeedback;

    let src = r#"component App
  view
    column width=400 height=400
      list id="transcript" testId="transcript" appearance="none" virtualized=true align-content="end" scroll-start="end" scrollFollowEnd=true estimated-item-height=32 width=400 height=300
        for i in range(1) key=i
          box height="8em" font-size="10vh" testId=`row-${i}`
"#;
    let mut h = Host::boot(
        &crate::test_plan(src),
        Empty,
        Box::new(MonospaceMeasurer::default()),
        400.,
        400.,
    )
    .unwrap()
    .0;
    let list = {
        let k = h.kernel();
        k.node_by_key(k.find_by_test_id("transcript")[0])
            .unwrap()
            .id
    };
    let slack_id = |h: &Host<Empty>| {
        let k = h.kernel();
        k.node(list)?
            .children()
            .into_iter()
            .find(|&v| k.is_collection_slack(v))
    };
    let s0 = h.collections().pop().unwrap();
    assert!(h
        .collection_feedback(CollectionFeedback {
            view: list,
            revision: s0.revision,
            scroll_sequence: 1,
            offset: 0.0,
            port_main: 300.0,
            port_cross: 400.0,
            cross: 400.0,
            padding: [0.0, 0.0],
            measurements: vec![],
            focus_view: None,
            interaction_view: None,
        })
        .unwrap());
    // At 400 px tall: 10vh = 40 px, 8em = 320 px > 300 px port -> overflow, no slack spacer.
    assert!(slack_id(&h).is_none());

    commit_style(&mut h, list, vp_patch(StyleId::Translate, Vh, 50.));
    commit_style(&mut h, list, vp_patch(StyleId::PressTranslate, Vh, 10.));
    assert_eq!(h.presented(list).translate, (0., 200.));
    let gen_before = h.presented_generation;

    // Receipt-free resize at unchanged now_ms: row shrinks to 160 < 300, creating slack spacer
    // and touching `list`. Restated Translate and PressTranslate on `list` must still present.
    assert_eq!(h.resize(400., 200.), None);
    let slack = slack_id(&h).expect("slack spacer created on underflow");
    assert_eq!(h.kernel().node(slack).unwrap().frame.height, 140.0);
    assert!(h.kernel().restated_is_empty());
    assert_eq!(
        h.presented(list).translate,
        (0., 100.),
        "viewport-relative translate on list must present after slack-spacer creation"
    );
    assert!(
        h.presented_generation > gen_before,
        "viewport-relative PressTranslate on list must bump presented_generation"
    );
}
