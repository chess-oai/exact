//! @ref LLP 1055.000 D5 — `transition` and `@keyframes` animate 2D CSS
//! `transform` function lists on boxes (and on `animation-timeline` and native
//! buttons), keeping a box's `transform` on `StyleId::Transform` rather than
//! rewriting it to `translate`/`rotate`/`scale` rows while keeping
//! `::view-transition-*` route pictures refused.

use exact_kernel::{Kernel, StyleId};
use exact_runner::Runner;

const AWNING: &str = "\
keyframes awning
  from transform=\"skewX(-3deg) scaleY(1.06)\"
  to transform=\"none\"
";

#[test]
fn box_transform_transitions_and_keyframes_keep_transform_row() {
    let plan = contract::compile(&format!(
        "{AWNING}
component App
  state open = true
  view
    column
      box testId=\"tr\" transform=(open ? \"translate(20px)\" : \"none\") transition=\"transform 300ms ease-out\"
      box testId=\"kf\" transform=\"translate(12px)\" animation=\"awning 600ms ease-out\"
      box testId=\"norm\" animation=\"norm 500ms linear\"
keyframes norm
  from transform=\"translate(1in, 0) rotate(0.25turn) scale(106%) skew(10deg)\"
  to transform=\"NONE\"
"
    ))
    .expect("transform transitions and keyframes lower cleanly");
    let runner = Runner::boot(
        plan.clone(),
        (),
        Kernel::with_monospace(),
        exact_runner::Viewport::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let tr_key = kernel.find_by_test_id("tr")[0];
    let tr = kernel.node_by_key(tr_key).unwrap();
    assert!(
        tr.style.mask.has(StyleId::Transform) && !tr.style.transform.0.is_empty(),
        "transition: transform keeps transform on StyleId::Transform"
    );
    assert!(
        !tr.style.mask.has(StyleId::Translate),
        "transition: transform must not rewrite transform to StyleId::Translate"
    );
    let kf_key = kernel.find_by_test_id("kf")[0];
    let kf = kernel.node_by_key(kf_key).unwrap();
    assert!(
        kf.style.mask.has(StyleId::Transform) && !kf.style.transform.0.is_empty(),
        "keyframes animating transform keep transform on StyleId::Transform"
    );
    assert!(
        !kf.style.mask.has(StyleId::Translate),
        "keyframes animating transform must not rewrite transform to StyleId::Translate"
    );
    let norm_css = plan
        .keyframes
        .iter()
        .find(|k| plan.str(k.name) == "norm")
        .map(|k| plan.str(k.css))
        .expect("norm keyframes emitted");
    assert!(
        norm_css.contains("translate(96px, 0px)")
            && norm_css.contains("rotate(90deg)")
            && norm_css.contains("scale(1.06, 1.06)")
            && norm_css.contains("skew(10deg, 0deg)"),
        "normalized CSS preserves skew primitive and units: {norm_css}"
    );
}

#[test]
fn transform_keyframes_refuse_3d_percentages_svg_syntax_and_cap() {
    let over_cap = (0..33).map(|_| "scale(1)").collect::<Vec<_>>().join(" ");
    for bad in [
        "rotateX(10deg)",
        "perspective(500px)",
        "translate(50%, 0)",
        "rotate(45 10 10)",
        "translate(10px), scale(2)",
        "",
        over_cap.as_str(),
    ] {
        let src = format!(
            "keyframes bad\n  from transform=\"{bad}\"\n  to transform=\"none\"\ncomponent App\n  view\n    box animation=\"bad 1s\"\n"
        );
        let e = contract::compile(&src).expect_err(bad);
        assert_eq!(e.id, "lower-keyframes", "{bad}: {e}");
    }
}

#[test]
fn transform_keyframes_work_on_timelines_and_native_buttons_but_not_view_transitions() {
    // Scroll timeline + native button accept `transform` keyframes and transitions.
    contract::compile(&format!(
        "{AWNING}
component App
  state open = false
  view
    scroll width=200 height=200
      box height=600
        box width=80 height=80 animation=\"awning 1s linear\" animation-timeline=\"scroll()\"
        button \"Go\" appearance=\"auto\" transform=(open ? \"skewX(-3deg)\" : \"none\") transition=\"transform 200ms\" animation=\"awning 500ms\"
"
    ))
    .expect("scroll timeline and native button accept transform motion");

    // `::view-transition-*` route pictures still refuse `transform`.
    let route = format!(
        "{AWNING}routes nav\n  home \"/\"\ncomponent App\n  view\n    main navigationKey=`${{top(nav).id}}` navigationBack=\"back\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${{e.id}}`\n          ::view-transition-new\n            animation=\"awning 300ms ease-out\"\n"
    );
    let e = contract::compile(&route).expect_err("view-transition must refuse transform");
    assert_eq!(e.id, "lower-route-part", "{e}");
    assert!(e.message.contains("animates `transform`"), "{e}");
}
