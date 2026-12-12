//! Deferred host reports for removed views skip removed ids while keeping live work (#3110).
use crate::host::{frame_of, view, NoData};
use exact_apple::{
    content_region::{ContentRegionRegistration, NativeProjectionLimits},
    host::{OwnerReports, Restyle},
    Host,
};
use exact_kernel::{BlockAxis, HostBlock, HostCover, MonospaceMeasurer, OwnerUpdate, TextMeasurer};
use exact_runner::{DataError, DataSource, Event, Value};
use std::{any::Any, rc::Rc};

fn block_of(w: f32, h: f32) -> HostBlock {
    HostBlock {
        tactic: Default::default(),
        width: BlockAxis::Is(w),
        height: BlockAxis::Is(h),
    }
}

struct Data;
impl DataSource for Data {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
}

fn registration() -> ContentRegionRegistration {
    ContentRegionRegistration {
        activate: None,
        owner: "owner",
        content: "content",
        pending: "pending",
    }
}

fn settle_region(host: &mut Host<Data>) {
    for _ in 0..32 {
        let Some((id, request)) = host.pending_region_request() else {
            break;
        };
        let metrics = request.with_request(|r| MonospaceMeasurer::default().measure(r));
        let batch = host.complete_region_text(id, metrics, Rc::new(()) as Rc<dyn Any>);
        assert!(batch.contains("\"error\":null"), "{batch}");
    }
}

#[test]
fn deferred_cover_for_removed_native_region_image_lays_out_replacement_without_error() {
    let plan = contract::compile(
        r#"component App
  state showing = true
  action unmount
    showing = false
  view
    column width="100%" height="100%"
      button press=unmount testId="unmount" width=60 height=20
      view testId="live" width=100 height=40
      if showing
        view id="owner" width=300 height=200 overflow-x="hidden" overflow-y="hidden"
          view id="content" width="100%" height="100%"
            text "Body"
            image "fixture.png" testId="image" width=24 height=24
          text "Preparing" id="pending"
      if !showing
        view testId="replacement" width=50 height=20
"#,
    )
    .unwrap()
    .encode();
    let (mut host, _) = Host::boot_native_region(
        &plan,
        Data,
        Box::new(MonospaceMeasurer::default()),
        600.,
        800.,
        registration(),
        NativeProjectionLimits::default(),
        exact_runner::time::Launch::NONE,
    )
    .unwrap();
    settle_region(&mut host);
    let removed = view(&host, "image");
    let live = view(&host, "live");
    let unmount = host.dispatch_at(view(&host, "unmount"), Event::Press, 1.);
    assert!(unmount.contains("\"error\":null"), "{unmount}");
    assert!(unmount.contains("\"op\":\"native-region\""), "{unmount}");
    let replacement = view(&host, "replacement");
    let (_, _, rw, rh) = frame_of(&unmount, replacement);
    assert_eq!((rw, rh), (50., 20.), "replacement row laid out: {unmount}");

    let cover_batch = host.set_covers(&[
        (removed, Some(HostCover::Bar)),
        (live, Some(HostCover::Whole)),
    ]);
    assert!(cover_batch.contains("\"error\":null"), "{cover_batch}");
    assert!(
        !cover_batch.contains("native registered owner/content removed"),
        "{cover_batch}"
    );
    let unknown = host.set_covers(&[(0, Some(HostCover::Bar))]);
    assert!(unknown.contains("UnknownView(0)"), "{unknown}");
}

#[test]
fn deferred_intrinsics_for_image_removed_with_paint_region_owner_do_not_repeat_no_registered_region(
) {
    let plan = contract::compile(
        r#"component App
  state showing = true
  action unmount
    showing = false
  view
    column width="100%" height="100%"
      button press=unmount testId="unmount" width=60 height=20
      image "fixture.png" testId="live-img" align-self="start"
      if showing
        image "fixture.png" testId="removed-img" align-self="start"
        view id="owner" width=300 height=200 overflow-x="hidden" overflow-y="hidden"
          view id="content" width="100%" height="100%"
            text "Content"
          text "Preparing" id="pending"
"#,
    )
    .unwrap()
    .encode();
    let (mut host, _) = Host::boot_region(
        &plan,
        Data,
        Box::new(MonospaceMeasurer::default()),
        600.,
        800.,
        registration(),
        exact_runner::time::Launch::NONE,
    )
    .unwrap();
    let removed = view(&host, "removed-img");
    let live_img = view(&host, "live-img");
    let unmount = host.dispatch_at(view(&host, "unmount"), Event::Press, 1.);
    assert!(unmount.contains("\"error\":null"), "{unmount}");
    assert!(!unmount.contains("no registered region"), "{unmount}");

    let batched = host.set_intrinsics(&[(removed, Some((19., 23.))), (live_img, Some((31., 37.)))]);
    assert!(batched.contains("\"error\":null"), "{batched}");
    assert!(!batched.contains("no registered region"), "{batched}");
    let (_, _, lw, lh) = frame_of(&batched, live_img);
    assert_eq!((lw, lh), (31., 37.), "{batched}");

    let single = host.set_intrinsic(removed, Some((19., 23.)));
    assert!(single.contains("\"error\":null"), "{single}");
    let unknown = host.set_intrinsic(0, Some((19., 23.)));
    assert!(unknown.contains("UnknownView(0)"), "{unknown}");
}

#[test]
fn deferred_claims_skip_removed_views_while_applying_live_work() {
    let plan = contract::compile(
        r#"component App
  state showing = true
  action remove
    showing = false
  view
    column width="100%" height="100%"
      button press=remove testId="remove" width=60 height=20
      view testId="live" width="100%" height=40
      if showing
        view testId="gone" width=80 height=20
"#,
    )
    .unwrap()
    .encode();
    let (mut host, _) = Host::boot(
        &plan,
        NoData,
        Box::new(MonospaceMeasurer::default()),
        400.,
        600.,
    )
    .unwrap();
    let gone = view(&host, "gone");
    let live = view(&host, "live");
    let removed = host.dispatch_at(view(&host, "remove"), Event::Press, 1.);
    assert!(removed.contains("\"error\":null"), "{removed}");
    assert!(host.runner().kernel().view_was_removed(gone));

    let block = block_of(180., 220.);
    let owners = OwnerReports {
        side_bars: vec![(gone, [10., 0.])],
        bar_items: vec![(gone, true)],
        updates: vec![(gone, OwnerUpdate::default())],
        fit_unsettled: vec![(gone, true)],
        fit_adopts: vec![(gone, false)],
        ..Default::default()
    };
    let batch = host.set_claims(
        &[(gone, Some(HostCover::Bar))],
        &[(gone, Some(block)), (live, Some(block))],
        &[],
        &[(gone, None)],
        &[(gone, None)],
        &[(gone, Restyle::Size([Some(50.), None]))],
        &[],
        &[(gone, true)],
        owners,
    );
    assert!(batch.contains("\"error\":null"), "{batch}");
    let (_, _, lw, _) = frame_of(&batch, live);
    assert_eq!(lw, 180., "live block still applies: {batch}");

    let unknown = host.set_blocks(&[(0, Some(block))]);
    assert!(unknown.contains("UnknownView(0)"), "{unknown}");
}

#[test]
fn deferred_exact_view_with_only_removed_block_runs_owed_layout_like_an_empty_call() {
    let plan = contract::compile(
        r#"component App
  state showing = true
  action remove
    showing = false
  view
    column
      button press=remove testId="remove" width=60 height=20
      if showing
        image "fixture.png" testId="image"
      view id="owner" width=300 height=200 overflow-x="hidden" overflow-y="hidden"
        view id="content" width="100%" height="100%"
          text "Content"
        if showing
          text "Preparing" id="pending"
"#,
    )
    .unwrap()
    .encode();
    let run = |include_removed| {
        let (mut host, _) = Host::boot_region(
            &plan,
            Data,
            Box::new(MonospaceMeasurer::default()),
            600.,
            800.,
            registration(),
            exact_runner::time::Launch::NONE,
        )
        .unwrap();
        let removed = view(&host, "image");
        let failed = host.dispatch_at(view(&host, "remove"), Event::Press, 0.);
        assert!(failed.contains("two direct branches"), "{failed}");
        let blocks = [(removed, Some(block_of(100., 100.)))];
        host.set_view(
            None,
            None,
            None,
            None,
            None,
            None,
            if include_removed { &blocks } else { &[] },
            &[],
        )
    };
    let empty = run(false);
    assert!(
        empty.contains("two direct branches"),
        "owed layout runs on empty view call: {empty}"
    );
    let with_removed = run(true);
    assert!(
        with_removed.contains("two direct branches"),
        "a removed block does not skip owed layout: {with_removed}"
    );
    assert_eq!(with_removed, empty);
}
