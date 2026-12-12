//! `visiblerangechange` through the full Painted `Presenter` (Linux/Windows/Android):
//! real layout, `measure_laid_out_rows`, wheel scrolling, resize, and data changes.
use super::*;

const SOURCE: &str = r#"component App
  state start = -1
  state end = -1
  state calls = 0
  state count = 200
  state tall = false
  action shown(s: number, e: number)
    start = s
    end = e
    calls = calls + 1
  action setCount(n: number)
    count = n
  action growRows
    tall = true
  view
    column width="100%" height="100%"
      row height=30
        button "clear" press=setCount(0) testId="clear"
        button "two" press=setCount(2) testId="two"
        button "ten" press=setCount(10) testId="ten"
        button "grow" press=growRows testId="grow"
      list id="grid" testId="grid" virtualized=true flex=1 min-height=0 estimated-item-height=100 visiblerangechange=shown
        for r in range(count) key=r
          box height=(tall ? 200 : 100)
            text `${r}`
"#;

fn boot(source: &str, size: (f32, f32)) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        size,
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(error, None);
    settle(&mut p);
    p
}

fn settle(p: &mut Presenter<()>) {
    for _ in 0..8 {
        p.frame();
        if !p.dirty() && !p.collection.pending() {
            break;
        }
    }
}

fn num(p: &Presenter<()>, name: &str) -> f64 {
    p.host
        .runner()
        .slot(name)
        .unwrap_or_else(|| panic!("missing slot {name}"))
        .as_number()
        .unwrap()
}

fn named(p: &Presenter<()>, name: &str) -> ViewId {
    let kernel = p.host.kernel();
    kernel
        .node_by_key(kernel.find_by_test_id(name)[0])
        .unwrap()
        .id
}

fn press(p: &mut Presenter<()>, name: &str) {
    let id = named(p, name);
    assert_eq!(p.host.dispatch_at(id, Event::Press, p.host.now()), None);
    assert_eq!(p.after_commit(), None);
    settle(p);
}

#[test]
fn painted_presenter_fires_once_stays_silent_inside_row_and_updates_on_scroll_resize_measure_and_data(
) {
    // Viewport 400x430 -> header 30 + list port 400 (= 4 rows of 100 px).
    let mut p = boot(SOURCE, (400., 430.));
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (0., 4., 1.)
    );

    // Wheel inside row 0: +10 enters row 4 -> (0, 5), then 5 sub-row steps stay silent.
    let list = named(&p, "grid");
    p.wheel(list, 0., 10.).unwrap();
    settle(&mut p);
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (0., 5., 2.)
    );

    for _ in 0..5 {
        p.wheel(list, 0., 10.).unwrap();
        settle(&mut p);
    }
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (0., 5., 2.),
        "sub-row scroll inside (0, 100) fires nothing"
    );

    // Cross row 0's end (currently at 60 -> +40 reaches 100): (1, 5).
    p.wheel(list, 0., 40.).unwrap();
    settle(&mut p);
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (1., 5., 3.)
    );

    // Resize viewport: list port shrinks 400 -> 200 -> (1, 3).
    assert_eq!(p.resize(400., 230.), None);
    settle(&mut p);
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (1., 3., 4.)
    );

    // Row height grows 100 -> 200: only 1 row fits in 200 px port -> (1, 2).
    press(&mut p, "grow");
    assert_eq!((num(&p, "start"), num(&p, "end")), (1., 2.));

    // Data changes: shrink to 2 rows, then clear to empty (0, 0).
    press(&mut p, "clear");
    assert_eq!((num(&p, "start"), num(&p, "end")), (0., 0.));

    // Data grows back to 10 rows (still tall=200 in 200 px port -> (0, 1)).
    press(&mut p, "ten");
    assert_eq!((num(&p, "start"), num(&p, "end")), (0., 1.));
}

#[test]
fn painted_presenter_empty_list_fires_zero_zero_once() {
    let empty_src = SOURCE.replace("state count = 200", "state count = 0");
    let mut p = boot(&empty_src, (400., 430.));
    assert_eq!(
        (num(&p, "start"), num(&p, "end"), num(&p, "calls")),
        (0., 0., 1.)
    );
    settle(&mut p);
    assert_eq!(num(&p, "calls"), 1.);
}
