//! `font-weight` and `font-stretch` transitions (LLP 1019 §13 D10): the
//! runner plays them, writing each frame's value as a commit, with CSS's
//! before-change value and reversal.
use exact_kernel::{ControlFont, ControlTextStyles, Env, FontStyle, Kernel, StyleId};
use exact_plan::Value;
use exact_runner::{agent, DataError, DataSource, Runner};

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        panic!("unexpected {name}")
    }
}

fn boot(transition: &str) -> Runner<NoData> {
    let source = format!(
        r#"
component Main
  state bold = false
  action toggle
    bold = !bold
  view
    column
      text "Library" testId="title" font-weight=(bold ? 700 : 300) font-stretch=(bold ? "125%" : "75%") transition="{transition}"
"#
    );
    let plan = contract::compile(&source).unwrap();
    Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn title(r: &Runner<NoData>) -> u32 {
    let found = agent::handle(r, r#"{"op":"tree","target":"title","shallow":true}"#);
    found
        .split("{\"id\":")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

/// The title's weight and stretch, as the kernel holds them.
fn axes(r: &Runner<NoData>) -> (u16, f32) {
    let node = r.kernel().node(title(r)).unwrap();
    let style = r.kernel().arena().style(node.key.index);
    (style.font_weight, style.font_stretch)
}

#[test]
fn a_weight_change_moves_through_the_frames_and_lands_on_its_target() {
    let mut r = boot("font-weight 400ms linear, font-stretch 400ms linear");
    assert_eq!(axes(&r), (300, 75.0));
    r.act("toggle", vec![]).unwrap();
    // The commit shows the value presented now, the before-change one.
    assert_eq!(axes(&r), (300, 75.0));
    assert!(r.wants_frames());
    assert_eq!(r.text_axes_settle_ms(), Some(400.0));
    r.advance(100.0).unwrap();
    assert_eq!(axes(&r), (400, 87.5));
    r.advance(200.0).unwrap();
    assert_eq!(axes(&r), (500, 100.0));
    r.advance(400.0).unwrap();
    assert_eq!(axes(&r), (700, 125.0));
    assert!(!r.wants_frames());
    assert_eq!(r.text_axes_settle_ms(), None);
}

#[test]
fn a_reversal_halfway_returns_in_half_the_time() {
    let mut r = boot("font-weight 400ms linear");
    r.act("toggle", vec![]).unwrap();
    r.advance(200.0).unwrap();
    assert_eq!(axes(&r).0, 500);
    // Stretch has no transition: it lands at once both ways.
    assert_eq!(axes(&r).1, 125.0);
    r.act("toggle", vec![]).unwrap();
    assert_eq!(axes(&r), (500, 75.0));
    // CSS Transitions §3.2: the reversing shortening factor is one half.
    assert_eq!(r.text_axes_settle_ms(), Some(400.0));
    r.advance(300.0).unwrap();
    assert_eq!(axes(&r).0, 400);
    r.advance(400.0).unwrap();
    assert_eq!(axes(&r).0, 300);
}

#[test]
fn a_spring_plays_as_its_curve_and_settles() {
    let mut r = boot("font-weight -exact-spring(240, 26, 1)");
    r.act("toggle", vec![]).unwrap();
    let end = r.text_axes_settle_ms().unwrap();
    assert!(end > 100.0 && end < 2000.0, "{end}");
    r.advance(end / 4.0).unwrap();
    let mid = axes(&r).0;
    assert!(mid > 300 && mid < 700, "{mid}");
    r.advance(end).unwrap();
    assert_eq!(axes(&r).0, 700);
}

#[test]
fn without_a_transition_a_weight_lands_at_once() {
    let mut r = boot("opacity 400ms");
    r.act("toggle", vec![]).unwrap();
    assert_eq!(axes(&r), (700, 125.0));
    assert!(!r.wants_frames());
}

#[test]
fn a_transition_row_that_stops_covering_a_font_row_cancels_its_transition() {
    let source = r#"
component Main
  state bold = false
  state animate = true
  action toggle
    bold = !bold
  action stop
    animate = false
  view
    column
      text "Library" testId="title" font-weight=(bold ? 700 : 300) font-stretch=(bold ? "125%" : "75%") font-variation-settings=(bold ? "'GRAD' 100" : "'GRAD' 0") transition=(animate ? "all 400ms linear" : "font-stretch 400ms linear")
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let grad = |r: &Runner<NoData>| {
        let node = r.kernel().node(title(r)).unwrap();
        let style = r.kernel().arena().style(node.key.index);
        style.font_variation_settings.css()
    };
    r.act("toggle", vec![]).unwrap();
    r.advance(100.0).unwrap();
    assert_eq!(axes(&r), (400, 87.5));
    assert_eq!(grad(&r), r#""GRAD" 25"#);
    // CSS Transitions 1 §3: a running transition that no
    // `transition-property` matches any more is cancelled, and the row
    // takes its after-change value.
    r.act("stop", vec![]).unwrap();
    assert_eq!(axes(&r), (700, 87.5));
    assert_eq!(grad(&r), r#""GRAD" 100"#);
    r.advance(400.0).unwrap();
    assert_eq!(axes(&r), (700, 125.0));
    assert_eq!(grad(&r), r#""GRAD" 100"#);
    assert!(!r.wants_frames());
}

/// A native control's start stops a font row the control only inherits
/// (LLP 1104 D4), and a written `inherit` takes the ancestor's through. The
/// runner's writes keep that declaration while the row moves, so it turns
/// back with its parent's and rests on its parent's value.
#[test]
fn a_written_inherit_outlasts_its_rows_transition() {
    let source = r#"
component Main
  state bold = false
  action toggle
    bold = !bold
  view
    column font-weight=(bold ? 700 : 300) font-stretch=(bold ? "125%" : "75%")
      input testId="plain" value="Library"
      input testId="inherits" value="Library" font-weight="inherit" font-stretch="inherit" transition="font-weight 400ms linear, font-stretch 400ms linear"
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let font = || ControlFont {
        family: "Platform".into(),
        family_id: 7,
        size: 17.0,
        weight: 500,
        style: FontStyle::Normal,
    };
    let fonts = ControlTextStyles {
        field: font(),
        textarea: font(),
        button: font(),
    };
    let env = Env {
        control_text_styles: Some(fonts),
        ..Env::default()
    };
    r.kernel_mut().set_env(env).unwrap();
    let shown = |r: &Runner<NoData>, id: &str| {
        let key = r.kernel().find_by_test_id(id)[0];
        let node = r.kernel().node_by_key(key).unwrap();
        (
            node.computed_row(StyleId::FontWeight, |s| s.font_weight),
            node.computed_row(StyleId::FontStretch, |s| s.font_stretch),
        )
    };
    assert_eq!(shown(&r, "plain"), (500, 100.0), "the control's start");
    assert_eq!(shown(&r, "inherits"), (300, 75.0));
    r.act("toggle", vec![]).unwrap();
    r.advance(100.0).unwrap();
    assert_eq!(shown(&r, "inherits"), (400, 87.5));
    // The parent turns back a quarter of the way, and the row with it.
    r.act("toggle", vec![]).unwrap();
    r.advance(150.0).unwrap();
    assert_eq!(shown(&r, "inherits"), (350, 81.25));
    r.advance(200.0).unwrap();
    assert_eq!(shown(&r, "inherits"), (300, 75.0));
    r.act("toggle", vec![]).unwrap();
    r.advance(700.0).unwrap();
    assert_eq!(shown(&r, "inherits"), (700, 125.0));
    let key = r.kernel().find_by_test_id("inherits")[0];
    let style = r.kernel().node_by_key(key).unwrap().style;
    for row in [StyleId::FontWeight, StyleId::FontStretch] {
        assert!(style.written.has(row) && !style.mask.has(row), "{row:?}");
    }
    assert!(!r.wants_frames());
}

/// A bar or control start stops inherited font rows (`font-weight`,
/// `font-stretch`, `font-variation-settings`): an ancestor's change leaves
/// stopped nodes on the kernel's value with Bold Text both on and off, and
/// claiming or releasing a bar item ends any in-flight move at once.
#[test]
fn starts_hold_kernel_font_values_and_bar_claim_or_release_ends_moves_at_once() {
    use exact_kernel::{BlockAxis, HostBlock, HostCover};

    let bar_font = ControlFont {
        family: "Platform".into(),
        family_id: 7,
        size: 17.0,
        weight: 500,
        style: FontStyle::Normal,
    };
    let control_styles = ControlTextStyles {
        field: bar_font.clone(),
        textarea: bar_font.clone(),
        button: bar_font.clone(),
    };
    let make_env = || Env {
        control_text_styles: Some(control_styles.clone()),
        bar_item_font: Some(bar_font.clone()),
        ..Env::default()
    };
    let id_of = |r: &Runner<NoData>, name: &str| {
        let key = r.kernel().find_by_test_id(name)[0];
        r.kernel().node_by_key(key).unwrap().id
    };
    let read_axes = |r: &Runner<NoData>, name: &str| {
        let node = r.kernel().node(id_of(r, name)).unwrap();
        (
            node.computed_row(StyleId::FontWeight, |s| s.font_weight),
            node.computed_row(StyleId::FontStretch, |s| s.font_stretch),
            node.computed_row(StyleId::FontVariationSettings, |s| {
                s.font_variation_settings.css()
            }),
        )
    };
    let block = HostBlock {
        tactic: Default::default(),
        width: BlockAxis::AtMost(300.0),
        height: BlockAxis::AtMost(44.0),
    };

    // 1. Hosted bar readout, its child text, and a native field stay on the
    //    kernel's values through an ancestor's change, with Bold Text off and on.
    for bold_text in [false, true] {
        let source = r#"
component Main
  state heavy = true
  action toggle
    heavy = !heavy
  view
    column font-weight=(heavy ? 700 : 300) font-stretch=(heavy ? "125%" : "75%") font-variation-settings=(heavy ? "'GRAD' 100" : "'GRAD' 0")
      header testId="head"
        row testId="readout" transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
          text "Status" testId="child" transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
      input testId="field" value="Name" transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
"#;
        let mut r = Runner::boot(
            contract::compile(source).unwrap(),
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.kernel_mut().set_env(make_env()).unwrap();
        let head = id_of(&r, "head");
        let readout = id_of(&r, "readout");
        r.kernel_mut()
            .set_host_cover(head, Some(HostCover::Bar))
            .unwrap();
        r.kernel_mut().set_host_block(readout, Some(block)).unwrap();
        assert!(r.set_bar_item(readout, true).unwrap());
        if bold_text {
            r.set_bold_text(true).unwrap();
        }
        let baseline: Vec<_> = ["readout", "child", "field"]
            .into_iter()
            .map(|name| {
                let node = r.kernel().node(id_of(&r, name)).unwrap();
                (name, read_axes(&r, name), node.text_style().font_weight)
            })
            .collect();
        for &(name, ref expected, _) in &baseline {
            assert_eq!(
                expected,
                &(500, 100.0, "normal".into()),
                "bold_text={bold_text} {name}"
            );
        }

        r.act("toggle", vec![]).unwrap();
        assert!(
            !r.wants_frames(),
            "bold_text={bold_text}: stopped rows must not start transitions"
        );
        for t in [0.0, 100.0, 200.0, 300.0, 400.0] {
            if t > 0.0 {
                r.advance(t).unwrap();
            }
            for &(name, ref expected, expected_drawn) in &baseline {
                let node = r.kernel().node(id_of(&r, name)).unwrap();
                assert_eq!(
                    read_axes(&r, name),
                    *expected,
                    "bold_text={bold_text} t={t} {name}"
                );
                assert_eq!(
                    node.text_style().font_weight,
                    expected_drawn,
                    "bold_text={bold_text} t={t} {name} drawn weight"
                );
                for row in [
                    StyleId::FontWeight,
                    StyleId::FontStretch,
                    StyleId::FontVariationSettings,
                ] {
                    assert!(
                        !node.style.mask.has(row),
                        "bold_text={bold_text} t={t} {name} must keep no runner write on {row:?}"
                    );
                }
            }
        }
    }

    // 2. Claiming a readout 100 ms into a 400 ms inherited move ends the move
    //    at once on the readout and its descendant; written `inherit` and own
    //    authored font rows keep moving.
    {
        let source = r#"
component Main
  state heavy = false
  action toggle
    heavy = !heavy
  view
    column font-weight=(heavy ? 700 : 300) font-stretch=(heavy ? "125%" : "75%") font-variation-settings=(heavy ? "'GRAD' 100" : "'GRAD' 0")
      header testId="head"
        row testId="readout" transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
          text "Inner" testId="inner" transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
        text "Inherit" testId="explicit" font-weight="inherit" transition="font-weight 400ms linear"
        text "Own" testId="own" font-weight=(heavy ? 700 : 300) transition="font-weight 400ms linear"
"#;
        let mut r = Runner::boot(
            contract::compile(source).unwrap(),
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.kernel_mut().set_env(make_env()).unwrap();
        let head = id_of(&r, "head");
        let readout = id_of(&r, "readout");
        let explicit = id_of(&r, "explicit");
        let own = id_of(&r, "own");
        r.kernel_mut()
            .set_host_cover(head, Some(HostCover::Bar))
            .unwrap();
        for view in [readout, explicit, own] {
            r.kernel_mut().set_host_block(view, Some(block)).unwrap();
        }
        r.act("toggle", vec![]).unwrap();
        r.advance(100.0).unwrap();
        assert_eq!(read_axes(&r, "readout"), (400, 87.5, r#""GRAD" 25"#.into()));
        assert_eq!(read_axes(&r, "inner"), (400, 87.5, r#""GRAD" 25"#.into()));

        // Claim at 100 ms: readout & inner immediately take the bar's type.
        assert!(r.set_bar_item(readout, true).unwrap());
        assert!(r.set_bar_item(explicit, true).unwrap());
        assert!(r.set_bar_item(own, true).unwrap());
        assert_eq!(read_axes(&r, "readout"), (500, 100.0, "normal".into()));
        assert_eq!(read_axes(&r, "inner"), (500, 100.0, "normal".into()));
        r.advance(300.0).unwrap();
        assert_eq!(read_axes(&r, "readout"), (500, 100.0, "normal".into()));
        assert_eq!(read_axes(&r, "inner"), (500, 100.0, "normal".into()));
        // Explicit `inherit` and own authored rows are unaffected by the bar start.
        assert_eq!(read_axes(&r, "explicit").0, 600);
        assert_eq!(read_axes(&r, "own").0, 600);
        r.advance(400.0).unwrap();
        assert_eq!(read_axes(&r, "readout"), (500, 100.0, "normal".into()));
        assert_eq!(read_axes(&r, "explicit").0, 700);
        assert_eq!(read_axes(&r, "own").0, 700);
        assert!(!r.wants_frames());
    }

    // 3. Releasing a claimed readout 100 ms into an inherited move toward its
    //    bar start ends the move at once, showing the parent's values.
    {
        let source = r#"
style Custom
  font-weight=700
  font-stretch="125%"
  font-variation-settings="'GRAD' 100"
style Plain
  opacity=1
component Main
  state custom = true
  action clear
    custom = false
  view
    column font-weight=300 font-stretch="75%" font-variation-settings="'GRAD' 0"
      header testId="head"
        text "Status" testId="readout" class=(custom ? Custom : Plain) transition="font-weight 400ms linear, font-stretch 400ms linear, font-variation-settings 400ms linear"
"#;
        let mut r = Runner::boot(
            contract::compile(source).unwrap(),
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        r.kernel_mut().set_env(make_env()).unwrap();
        let head = id_of(&r, "head");
        let readout = id_of(&r, "readout");
        r.kernel_mut()
            .set_host_cover(head, Some(HostCover::Bar))
            .unwrap();
        r.kernel_mut().set_host_block(readout, Some(block)).unwrap();
        assert!(r.set_bar_item(readout, true).unwrap());
        assert_eq!(
            read_axes(&r, "readout"),
            (700, 125.0, r#""GRAD" 100"#.into())
        );

        // Clearing own rows while hosted starts moving toward the bar's start (500, 100%).
        r.act("clear", vec![]).unwrap();
        r.advance(100.0).unwrap();
        assert_eq!(read_axes(&r, "readout").0, 650);
        assert!((read_axes(&r, "readout").1 - 118.75).abs() < 0.01);
        assert!(r.wants_frames());

        // Release at 100 ms: ends the move immediately and shows the parent's values.
        assert!(r.set_bar_item(readout, false).unwrap());
        assert_eq!(read_axes(&r, "readout"), (300, 75.0, r#""GRAD" 0"#.into()));
        assert!(!r.wants_frames());
        assert_eq!(r.text_axes_settle_ms(), None);
        r.advance(300.0).unwrap();
        assert_eq!(read_axes(&r, "readout"), (300, 75.0, r#""GRAD" 0"#.into()));
    }
}
