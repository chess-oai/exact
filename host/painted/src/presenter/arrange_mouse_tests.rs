use super::*;
use exact_runner::{DataError, Value as AppValue};

struct Board(Vec<(String, String, String)>);
impl DataSource for Board {
    fn query(&mut self, name: &str, args: &[AppValue]) -> Result<AppValue, DataError> {
        if name == "columns" {
            return Ok(AppValue::list(vec![
                AppValue::str("todo"),
                AppValue::str("doing"),
                AppValue::str("done"),
            ]));
        }
        if name == "move" {
            let item = args[0].as_str().unwrap().to_owned();
            let col = args[1].as_str().unwrap().to_owned();
            let before = args[2].as_str().map(str::to_owned);
            let title = self
                .0
                .iter()
                .find(|(id, _, _)| id == &item)
                .map(|(_, _, t)| t.clone())
                .unwrap_or_default();
            self.0.retain(|(id, _, _)| id != &item);
            let at = before
                .as_deref()
                .and_then(|b| self.0.iter().position(|(id, c, _)| id == b && c == &col))
                .unwrap_or(self.0.len());
            self.0.insert(at, (item, col, title));
        }
        Ok(AppValue::list(
            self.0
                .iter()
                .map(|(id, col, title)| {
                    AppValue::record(vec![
                        AppValue::str(id),
                        AppValue::str(col),
                        AppValue::str(title),
                    ])
                })
                .collect(),
        ))
    }
}

fn board_source(row_extra: &str, card_extra: &str) -> String {
    format!(
        r#"shape Task
  id: string
  col: string
  title: string
component App
  state opened = ""
  state dropped = ""
  resource columns = columns() as shape string[]
  resource initial = tasks() as shape Task[]
  mutation changed as shape Task[]
  derive tasks = match changed {{ case some(v) => v, case none => initial }}
  action open(id: string)
    opened = id
  action dropTask(col: string, item: string, before: option<string>)
    let at = match before {{ case some(b) => b, case none => "end" }}
    dropped = `${{item}}>${{col}}@${{at}}`
    send changed = move(item, col, before)
  view
    row width=720 height=400 gap=12 {row_extra}
      for col in columns key=col
        list id=`board-list-${{col}}` testId=`list-${{col}}` width=220 height=360 reorderGroup="board" reorderdrop=dropTask(col) virtualized=true
          for tk in tasks.filter(k => k.col == col) key=tk.id
            column padding-bottom=6
              column testId=`card-${{tk.id}}` reorderFor=`board-list-${{col}}` press=open(tk.id) padding=10 gap=2 {card_extra}
                view testId=`card-inner-${{tk.id}}` display="flex" min-height=32
                  column flex=1 min-width=0
                    row gap=4 align-items="baseline"
                      text tk.title testId=`title-${{tk.id}}` font-weight=600 flex=1 min-width=0 line-clamp=1
"#
    )
}

fn boot_board(source: &str) -> Presenter<Board> {
    let cards = vec![
        ("t1".into(), "todo".into(), "Ship the release".into()),
        ("t2".into(), "doing".into(), "Fix board drag".into()),
        ("t3".into(), "done".into(), "Write docs".into()),
    ];
    let (mut p, e) = Presenter::boot_with(
        &crate::test_plan(source),
        Board(cards),
        (720., 400.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(e.is_none(), "{e:?}");
    for _ in 0..6 {
        p.frame();
    }
    p
}

fn id_of<D: DataSource>(p: &Presenter<D>, name: &str) -> ViewId {
    let k = p.host.kernel().find_by_test_id(name)[0];
    p.host.kernel().node_by_key(k).unwrap().id
}

fn rect_center<D: DataSource>(p: &mut Presenter<D>, name: &str) -> (f32, f32) {
    let id = id_of(p, name);
    let r = p.rect_of(id).unwrap();
    (r.0 + r.2 / 2., r.1 + r.3 / 2.)
}

/// Issue #4105: a mouse drag starting on a card's title text (a descendant of
/// `reorderFor`) in the 3rd+ virtualized list must prioritize that list's
/// collection feedback at lift time instead of starving behind earlier lists'
/// `PASSES = 2` budget.
#[test]
fn grouped_reorder_card_lifts_and_drops_by_title_or_padding_past_pass_limit() {
    for (label, row_extra, card_extra, on_title, frame_gap) in [
        ("title default", "", "", true, true),
        (
            "title user-select=none",
            "",
            r#"user-select="none""#,
            true,
            true,
        ),
        (
            "title ancestor user-select=text",
            r#"user-select="text""#,
            "",
            true,
            true,
        ),
        ("padding delayed", "", "", false, true),
        ("padding same-frame", "", "", false, false),
    ] {
        let mut p = boot_board(&board_source(row_extra, card_extra));
        p.set_pointer_kind(PointerKind::Mouse);
        let (x, y) = if on_title {
            rect_center(&mut p, "title-t3")
        } else {
            let cr = p.rect_of(id_of(&p, "card-t3")).unwrap();
            (cr.0 + 3., cr.1 + 3.)
        };
        let (dx, dy) = rect_center(&mut p, "list-todo");
        p.pointer_move(x, y, 5.).unwrap();
        p.frame();
        p.person(10., |p| p.pointer_down_with_clicks(x, y, 10., 1))
            .unwrap();
        if frame_gap {
            p.frame();
            p.person(26., |p| p.pointer_move(x - 2., y, 26.)).unwrap();
            p.frame();
        }
        p.person(50., |p| p.pointer_move(x - 30., y, 50.)).unwrap();
        assert!(
            p.group.is_some() && p.brush.lift.ghost.is_some(),
            "{label}: dragging must lift the card"
        );
        p.person(90., |p| p.pointer_move(dx, dy, 90.)).unwrap();
        p.person(120., |p| p.pointer_up(dx, dy, 120.)).unwrap();
        assert!(!p.group_live(), "{label}: release must end active drag");
        let (_, err) = p.clock(2000.);
        assert!(err.is_none(), "{label}: {err:?}");
        p.frame();
        assert!(p.group.is_none(), "{label}: landing must settle");
        assert_eq!(
            p.host.runner().slot("dropped"),
            Some(&AppValue::str("t3>todo@end")),
            "{label}: card must drop into target column"
        );
        assert_eq!(
            p.host.runner().slot("opened"),
            Some(&AppValue::str("")),
            "{label}: drag must not trigger card press"
        );
    }
}

#[test]
fn clicking_grouped_reorder_card_title_still_fires_press() {
    let mut p = boot_board(&board_source("", ""));
    p.set_pointer_kind(PointerKind::Mouse);
    let (x, y) = rect_center(&mut p, "title-t3");
    p.pointer_move(x, y, 5.).unwrap();
    p.frame();
    p.person(10., |p| p.pointer_down_with_clicks(x, y, 10., 1))
        .unwrap();
    p.frame();
    p.person(30., |p| p.pointer_up(x, y, 30.)).unwrap();
    assert!(p.group.is_none());
    assert_eq!(
        p.host.runner().slot("opened"),
        Some(&AppValue::str("t3")),
        "plain click on title text must still fire press"
    );
    assert_eq!(p.host.runner().slot("dropped"), Some(&AppValue::str("")));
}

#[test]
fn keyboard_space_lifts_grouped_card_in_third_virtualized_column() {
    let source = board_source("", "").replace(" press=open(tk.id)", "");
    let mut p = boot_board(&source);
    let card = id_of(&p, "card-t3");
    p.set_focus(Some(card), 10.);
    p.hardware_key("Space", " ", true, false);
    assert!(
        p.group.is_some(),
        "Space on a focused card in the 3rd virtualized list must lift"
    );
}

#[test]
fn non_grouped_arrange_lifts_from_child_text_in_third_virtualized_list() {
    let source = r#"component App
  state dropped = ""
  state items = ["a", "b", "c"]
  action dropItem(item: string, before: option<string>)
    let at = match before { case some(b) => b, case none => "end" }
    dropped = `${item}@${at}`
  view
    row width=660 height=300 gap=10
      list id="l1" width=200 height=280 virtualized=true
        for x in items key=x
          text x height=40
      list id="l2" width=200 height=280 virtualized=true
        for x in items key=x
          text x height=40
      list id="l3" testId="l3" width=200 height=280 reorderdrop=dropItem virtualized=true
        for x in items key=x
          row testId=`row-${x}` reorderFor="l3" height=40 padding=8
            text x testId=`label-${x}`
"#;
    let (mut p, e) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (660., 300.),
        1.,
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/caltrain")),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(e.is_none(), "{e:?}");
    for _ in 0..6 {
        p.frame();
    }
    p.set_pointer_kind(PointerKind::Mouse);
    let (x, y) = rect_center(&mut p, "label-a");
    let (_, by) = rect_center(&mut p, "row-c");
    p.pointer_move(x, y, 5.).unwrap();
    p.frame();
    p.person(10., |p| p.pointer_down_with_clicks(x, y, 10., 1))
        .unwrap();
    p.frame();
    p.person(40., |p| p.pointer_move(x, by + 10., 40.)).unwrap();
    assert!(
        p.arrange.is_some(),
        "dragging from child text in 3rd virtualized list must start arrange"
    );
    p.person(80., |p| p.pointer_up(x, by + 10., 80.)).unwrap();
    assert_eq!(
        p.host.runner().slot("dropped"),
        Some(&AppValue::str("a@end"))
    );
}
