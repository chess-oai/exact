//! A token edit with the wide colour table full (LLP 1121 stage 4). One
//! test, in its own process: the table is the process's, and parallel tests
//! would share it.

use exact_kernel::style::wide::Keep;
use exact_kernel::{ColorValue, Kernel, StyleId};
use exact_runner::Runner;

/// A distinct display-p3 colour for each `i` below 10,000.
fn p3(i: usize) -> String {
    format!(
        "color(display-p3 {} {} 0.25)",
        (i % 100) as f64 / 100.0,
        (i / 100) as f64 / 100.0
    )
}

fn background(r: &Runner<()>, test: &str) -> Option<ColorValue> {
    let k = r.kernel();
    let view = k.node_by_key(k.find_by_test_id(test)[0]).unwrap().id;
    let style = k.node(view).unwrap().style;
    let set = style.mask.has(StyleId::BackgroundColor);
    style.background_color.filter(|_| set)
}

/// A colour the full table refuses leaves each row that read the token as
/// it was, a literal row and a mix bound at run time alike, rather than
/// clearing it: the table's journal line says why, and an edit the table
/// can hold sets them.
#[test]
fn an_edit_a_full_wide_table_refuses_leaves_its_rows_as_they_were() {
    exact_kernel::style::link_all();
    let dir = std::env::temp_dir().join(format!("exact2-wide-live-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  surface = #ffffff\n",
    )
    .unwrap();
    let app = "component App
  state tint = \"#5a6a6f\"
  view
    column
      box testId=\"literal\" background-color=\"surface\"
      box testId=\"mix\" background-color=`color-mix(in srgb, ${tint} 9%, surface)`
";
    std::fs::write(dir.join("app.contract"), app).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract"));
    let _ = std::fs::remove_dir_all(&dir);
    let mut r = Runner::boot(
        plan.unwrap(),
        (),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let before = [background(&r, "literal"), background(&r, "mix")];
    assert!(before.iter().all(Option::is_some), "{before:?}");

    let mut held = Vec::new();
    let refused = (0..10_000)
        .map(p3)
        .find(|css| match ColorValue::parse_light_dark(css) {
            Some(colour @ ColorValue::Wide(_)) => {
                held.push(Keep::of(|m| m.color(colour)));
                false
            }
            _ => true,
        })
        .expect("the table fills");
    let refusals = exact_kernel::style::wide::refusals();
    r.set_token("surface", &refused, &[]).unwrap();
    assert!(exact_kernel::style::wide::refusals() > refusals);
    assert_eq!([background(&r, "literal"), background(&r, "mix")], before);
    let cleared = r.journal().any(|l| l.contains("invalid background-color"));
    assert!(!cleared, "no row is cleared");

    held.clear();
    r.set_token("surface", &refused, &[]).unwrap();
    let literal = background(&r, "literal");
    assert_eq!(literal, ColorValue::parse_light_dark(&refused));
    assert!(background(&r, "mix").is_some_and(|mix| Some(mix) != before[1]));
}
