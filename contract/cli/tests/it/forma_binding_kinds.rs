//! The binding core's other kinds (LLP 1121 D12, stage 6 G): a length, a
//! number and a type token by name, each resolved for a place under the
//! window's mode and a pin, a type token as the font a host draws (its text
//! style's weight where it writes none, Bold Text's step on a system
//! family).

use crate::scratch::Scratch;
use crate::source::{boxed, NoData, Source};
use exact_kernel::Kernel;
use exact_plan::Plan;
use exact_runner::forma::{Length, Number, Token, Type};
use exact_runner::{Place, Runner};

const DESIGN: &str = "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  space.row = 12px\n    when density=compact: 8px\n  space.rem = 1.5rem\n  opacity.faded: number = 0.5\n    when density=compact: 0.25\n  type.body = -exact-body/1.35 \"Inter\"\n    when density=compact: -exact-footnote/1.2 \"Inter\"\n  type.sys = 600 -exact-body system-ui\n  type.em = 20px/2em system-ui\n";
const VIEW: &str = "component App\n  view\n    column padding=\"space.row\" opacity=\"opacity.faded\" margin=\"space.rem\"\n      text \"a\" testId=\"outer\" font=\"type.body\"\n      text \"s\" font=\"type.sys\"\n      text \"e\" font=\"type.em\"\n      column testId=\"card\" -exact-mode=\"density=compact\" padding=\"space.row\"\n        text \"b\" testId=\"inner\" font=\"type.body\"\n";

fn plan() -> Plan {
    let dir = Scratch::new(format!("exact2-binding-kinds-{}", std::process::id()));
    std::fs::write(dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(dir.join("app.contract"), VIEW).unwrap();
    let plan =
        contract::compile_path(&dir.join("app.contract")).unwrap_or_else(|e| panic!("{e:?}"));
    let _ = std::fs::remove_dir_all(&dir);
    plan
}

fn node(r: &Runner<Source>, id: &str) -> Place {
    let k = r.kernel();
    Place::Node(k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id)
}

const ROW: Token<Length> = Token::new("space.row");
const REM: Token<Length> = Token::new("space.rem");
const FADED: Token<Number> = Token::new("opacity.faded");
const BODY: Token<Type> = Token::new("type.body");
const SYS: Token<Type> = Token::new("type.sys");

#[test]
fn each_kind_resolves_for_its_place() {
    let mut r = Runner::boot(
        contract::bake(plan(), boxed(NoData)).unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let (outer, inner) = (node(&r, "outer"), node(&r, "inner"));
    let mut t = r.forma();
    assert_eq!(t.get(ROW, outer), Some(12.0));
    assert_eq!(t.get(ROW, inner), Some(8.0), "the pin's tuple");
    assert_eq!(
        t.get(REM, Place::Root),
        Some(24.0),
        "1.5rem at the root's 16"
    );
    assert_eq!(t.get(FADED, outer), Some(0.5));
    assert_eq!(t.get(FADED, inner), Some(0.25));
    let body = t.get(BODY, outer).unwrap();
    assert_eq!(body.weight, 400, "the body style's own weight, unsaid");
    assert!(
        (body.line_height.unwrap() - body.size * 1.35).abs() < 1e-6,
        "{body:?}"
    );
    assert!(body.family.is_some());
    let dense = t.get(BODY, inner).unwrap();
    assert!(dense.size < body.size, "footnote under the pin: {dense:?}");
    assert!((dense.line_height.unwrap() - dense.size * 1.2).abs() < 1e-6);
    assert_eq!(t.get(Token::<Length>::new("no.such"), Place::Root), None);
    // A leading in `em` is the token's own size's.
    let em = t.get(Token::<Type>::new("type.em"), Place::Root).unwrap();
    assert_eq!(em.line_height, Some(40.0), "{em:?}");
    // The window's mode moves the root's tuple.
    r.set_mode("density", "compact").unwrap();
    assert_eq!(r.forma().get(ROW, Place::Root), Some(8.0));
    // Bold Text steps a system family's weight, not a named one's.
    r.set_bold_text(true).unwrap();
    let mut t = r.forma();
    assert_eq!(t.get(SYS, Place::Root).unwrap().weight, 800);
    assert_eq!(
        t.get(BODY, outer).unwrap().weight,
        400,
        "Inter is the app's"
    );
}

#[test]
fn math_type_tokens_resolve_via_forma_font_binding_across_root_font_sizes() {
    let dir = Scratch::new(format!("exact2-binding-math-type-{}", std::process::id()));
    let design = "forma t\n\ntheme\n  type.section: type = max(23px, 1.3529rem)/1.2174 \"Some Family\"\n  type.capped: type = min(-exact-subheadline, 24px)/1.2 system-ui\n";
    let view = "component App\n  view\n    column\n      text \"a\" font=\"type.section\"\n      text \"b\" font=\"type.capped\"\n";
    std::fs::write(dir.join("app.forma"), design).unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let mut r = Runner::boot(
        contract::bake(plan, boxed(NoData)).unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let section = Token::<Type>::new("type.section");
    let capped = Token::<Type>::new("type.capped");

    let at16 = r.forma().get(section, Place::Root).unwrap();
    assert_eq!(at16.size, 23.0);
    assert!((at16.line_height.unwrap() - 23.0 * 1.2174).abs() < 1e-4);

    r.set_root_font_size(17.0).unwrap();
    let at17 = r.forma().get(section, Place::Root).unwrap();
    assert_eq!(at17.size, 23.0);

    r.set_root_font_size(20.0).unwrap();
    let at20 = r.forma().get(section, Place::Root).unwrap();
    assert!((at20.size - 1.3529 * 20.0).abs() < 1e-3, "{at20:?}");
    assert!((at20.line_height.unwrap() - at20.size * 1.2174).abs() < 1e-3);

    r.set_root_font_size(28.0).unwrap();
    let cap28 = r.forma().get(capped, Place::Root).unwrap();
    assert_eq!(cap28.size, 24.0, "{cap28:?}");
}
