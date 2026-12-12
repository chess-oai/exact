//! @ref LLP 1159.000 D4 — `style-undrawn`: for each target the app ships,
//! each style row it sets that the target's host does not draw there (the
//! schema's `hosts` column), once a row, scope and reason, naming each
//! target; `best-effort` says nothing; a value that leaves the row unset
//! is not judged.

use crate::scratch::Scratch;

fn app(name: &str, targets: &str, view: &str) -> Scratch {
    let dir = Scratch::new(format!("exact2-style-hosts-{name}-{}", std::process::id()));
    std::fs::write(
        dir.join("app.json"),
        format!("{{\"app\": {{\"id\": \"dev.test.styles\", \"name\": \"Styles\"}}, \"host\": {{{targets}}}}}"),
    )
    .unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    dir.at("app.contract")
}

/// The `style-undrawn` messages, in source order.
fn undrawn(path: &std::path::Path) -> Vec<String> {
    let (plan, warnings) = contract::compile_path_all_warned(path, false);
    plan.unwrap_or_else(|e| panic!("{e:?}"));
    warnings
        .iter()
        .filter(|w| w.id == "style-undrawn")
        .map(|w| w.message.clone())
        .collect()
}

/// Two blended shapes, one by its own row and one by a class, and a
/// filtered box.
const BLENDED: &str = "style Multiplied\n  mix-blend-mode=\"multiply\"\n\ncomponent App\n  view\n    column\n      box filter=\"blur(4px)\" width=20 height=20\n      svg width=20 height=20\n        rect width=10 height=10 mix-blend-mode=\"screen\"\n        rect width=10 height=10 class=Multiplied\n";

#[test]
fn svg_blends_draw_on_every_graphical_host() {
    assert_eq!(undrawn(&app("blend", "\"ios\": {}, \"tvos\": {}, \"macos\": {}, \"web\": {}, \"android\": {}, \"linux\": {}, \"windows\": {}", BLENDED)), Vec::<String>::new());
}

#[test]
fn best_effort_and_an_unset_value_say_nothing() {
    // A backdrop blur differs on iOS and macOS: `vocab` says so, the lint
    // does not.
    let glass = "component App\n  view\n    column\n      box backdrop-filter=\"blur(8px)\" width=20 height=20\n      svg width=20 height=20\n        rect width=10 height=10 mix-blend-mode=\"normal\"\n";
    assert_eq!(
        undrawn(&app(
            "glass",
            "\"ios\": {}, \"macos\": {}, \"linux\": {}, \"android\": {}",
            glass
        )),
        Vec::<String>::new()
    );
}

#[test]
fn it_is_information_like_forma_unreachable() {
    assert!(contract_lower::warning_rank::information("style-undrawn"));
}

#[test]
fn popover_anchor_insets_draw_on_every_graphical_host() {
    let view = "component App\n  view\n    column\n      column popover=\"auto\" left=14 right=14 top=\"anchor(bottom)\"\n      column popover=\"auto\" left=14 right=14 top=\"anchor(center)\"\n      column popover=\"auto\" left=14 right=14 bottom=\"anchor(top)\"\n      column popover=\"auto\" left=14 right=14 top=\"anchor(bottom)\" inset=10\n      box position=\"fixed\" top=20 bottom=10\n";
    let all_targets = "\"ios\": {}, \"tvos\": {}, \"macos\": {}, \"linux\": {}, \"windows\": {}, \"android\": {}, \"web\": {}";
    assert_eq!(
        undrawn(&app("anchor-all", all_targets, view)),
        Vec::<String>::new()
    );
    let prop_view = "component App\n  view\n    column\n      Card(pos=\"anchor(bottom)\")\ncomponent Card\n  props\n    pos: string\n  view\n    column id=\"card\" popover=\"auto\" left=14 right=14 top=pos position-try-fallbacks=\"flip-block\"\n";
    assert_eq!(
        undrawn(&app("anchor-prop-all", all_targets, prop_view)),
        Vec::<String>::new()
    );
    let tpl_view = "fn edge(): string = \"bottom\"\ncomponent App\n  view\n    column\n      Card(side=\"bottom\")\n      column popover=\"auto\" left=14 right=14 top=`anchor(bottom)`\n      column popover=\"auto\" left=14 right=14 top=`anchor(${edge()})`\n      column popover=\"auto\" left=14 right=14 top=`anchor(bottom)` inset=10\ncomponent Card\n  props\n    side: string\n  view\n    column id=\"card\" popover=\"auto\" left=14 right=14 top=`anchor(${side})` position-try-fallbacks=\"flip-block\"\n";
    assert_eq!(
        undrawn(&app("anchor-tpl-all", all_targets, tpl_view)),
        Vec::<String>::new()
    );
}

#[test]
fn style_undrawn_folds_constant_templates_like_lowering() {
    let svg_tpl = "component App\n  view\n    svg width=20 height=20\n      Shade(mode=\"normal\")\n      Shade(mode=\"multiply\")\ncomponent Shade\n  props\n    mode: string\n  view\n    rect width=10 height=10 mix-blend-mode=`${mode}`\n";
    assert_eq!(
        undrawn(&app(
            "blend-tpl-svg",
            "\"ios\": {}, \"macos\": {}, \"android\": {}, \"web\": {}",
            svg_tpl
        )),
        Vec::<String>::new()
    );
}

/// Every host times a press by `:active`'s `transition` (LLP 1061 D7
/// "Timing"), so a press that writes one warns on no target.
#[test]
fn active_transition_warns_on_no_target() {
    let view = r#"style Press
  transition = "translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"
  :active
    translate = "0px 5px"
    transition = "translate 60ms ease-out"

component App
  state n = 0
  action hit
    n = n + 1
  view
    column
      column class=Press press=hit
        text "One"
      column press=hit transition="translate 280ms"
        :active
          translate = "0px 2px"
          transition = ""
"#;
    let path = app(
        "active-tr",
        "\"ios\": {}, \"macos\": {}, \"tvos\": {}, \"linux\": {}, \"windows\": {}, \"android\": {}, \"web\": {}",
        view,
    );
    let (plan, warnings) = contract::compile_path_all_warned(&path, false);
    plan.unwrap_or_else(|e| panic!("{e:?}"));
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn box_transform_draws_on_every_graphical_host() {
    let view = r#"component App
  view
    column
      box transform="skewX(-3deg) scaleY(1.06)" width=100 height=40
      box scale=2 transform="translate(0px, 25px)" width=100 height=40
      box transform="skewX(10deg)" width=100 height=40
        @media (min-width: 600px)
          transform="skewX(-3deg)"
      box transform="none" width=100 height=40
      svg width=20 height=20
        rect width=10 height=10 transform="skewX(-3deg)"
"#;
    assert_eq!(
        undrawn(&app(
            "transform-drawn",
            "\"web\": {}, \"ios\": {}, \"tvos\": {}, \"macos\": {}, \"linux\": {}, \"windows\": {}, \"android\": {}",
            view
        )),
        Vec::<String>::new()
    );
}
