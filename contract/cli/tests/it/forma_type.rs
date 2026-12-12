//! @ref LLP 1121 D3, D6 (stage 6 C) — type and family tokens: `font` names
//! a type token and writes only the longhands it names, so a text style's
//! own weight applies where it writes none; `font-family` names a family
//! token; a token that varies by an app axis is the text's own, refused on
//! a node whose children would inherit it; Bold Text weights a system
//! family under a type token and leaves a named one alone.

use crate::scratch::Scratch;
use crate::source::{boxed, NoData, Source};
use exact_kernel::{Kernel, LineHeight, RowValue, StyleId};
use exact_plan::Plan;
use exact_runner::Runner;

fn app(name: &str, view: &str) -> Scratch {
    let dir = Scratch::new(format!("exact2-type-{name}-{}", std::process::id()));
    std::fs::write(dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    dir.at("app.contract")
}

fn booted(plan: Plan) -> Runner<Source> {
    let plan = contract::bake(plan, boxed(NoData)).unwrap();
    Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

fn node<'a>(r: &'a Runner<Source>, id: &str) -> exact_kernel::NodeRef<'a> {
    let key = r.kernel().find_by_test_id(id)[0];
    r.kernel().node_by_key(key).unwrap()
}

const DESIGN: &str = "forma t\n\naxes\n  density = regular | roomy\n\ntheme\n  family.mono = ui-monospace, monospace\n  type.body = -exact-body/1.35 \"InterVariable\"\n  type.code = 14px ui-monospace\n  type.title = 700 -exact-title1 Georgia, serif\n  type.system = 1.25rem/1.4 system-ui, sans-serif\n  type.dense = -exact-footnote/1.2\n    when density=roomy: -exact-body/1.5\n  type.mixed: type = -exact-footnote\n    when density=roomy: -exact-body/1.5\n  face = \"InterVariable\", system-ui\n  family.quoted: family = \"monospace\"\n  family.apple: family = -apple-system\n  family.vary: family = Georgia\n    when density=roomy: serif\n  type.upper = -EXACT-BODY/1.4\n  ink2 = #111111\n  type.emphasis = italic 700 1rem\n  heading = 700 1rem Georgia\n  type.plain: type = 1rem\n";

const VIEW: &str = "component App\n  view\n    column\n      text \"Body\" testId=\"body\" font=\"type.body\"\n      text \"Title\" testId=\"title\" font=\"type.title\"\n      text \"System\" testId=\"system\" font=\"type.system\"\n      text \"Mono\" testId=\"mono\" font-family=\"family.mono\"\n      text \"Dense\" testId=\"dense\" font=\"type.dense\"\n      column -exact-mode=\"density=roomy\"\n        text \"Roomy\" testId=\"roomy\" font=\"type.dense\"\n";

#[test]
fn an_unused_family_stack_refusal_names_its_design_file_and_line() {
    let entry = app(
        "refused-stack",
        "component App\n  view\n    text \"x\" color=\"ink\"\n",
    );
    let design = entry.with_extension("forma");
    for (token, reason) in [
        ("family.text = \"Comic Sans MS\", cursive", "cursive"),
        ("type.body = 16px/1.4 \"Comic Sans MS\", cursive", "cursive"),
        (r#"family.text = '"Missing"', monospace"#, "quote"),
        (r#"type.body = 16px/1.4 '"Missing"', monospace"#, "quote"),
    ] {
        std::fs::write(
            &design,
            format!("forma t\n\ntheme\n  ink = light-dark(#111111, #eeeeee)\n  {token}\n"),
        )
        .unwrap();
        let error = contract::compile_path(&entry).unwrap_err();
        assert_eq!(error.file.as_deref(), Some(design.as_path()), "{error:?}");
        assert_eq!(error.span.line, 5, "{error:?}");
        assert!(
            error.span.col > 0 && error.message.contains(reason),
            "{error:?}"
        );
    }
    std::fs::remove_dir_all(entry.parent().unwrap()).unwrap();
}

#[cfg(unix)]
#[test]
fn a_transaction_refuses_an_invalid_unused_family_stack_without_writing() {
    use super::forma_rows_check::transaction;
    use super::forma_serve::Serve;
    use serde_json::json;

    let entry = app(
        "transaction-stack",
        "component App\n  view\n    text \"x\"\n",
    );
    let dir = entry.parent().unwrap();
    let path = entry.with_extension("forma");
    let design = "forma t\n\ntheme\n  family.text = \"Inter\", system-ui\n  type.body = 16px/1.4 system-ui\n";
    std::fs::write(&path, design).unwrap();
    let mut server = Serve::start(dir, &[]);
    for (name, value, line) in [
        ("family.text", "\"Comic Sans MS\", cursive", 4),
        ("type.body", "16px/1.4 \"Comic Sans MS\", cursive", 5),
    ] {
        let refused = transaction(
            &mut server,
            dir,
            json!({"op": "set-token", "name": name, "value": value}),
        );
        let diagnostic = &refused["error"]["diagnostics"][0];
        assert_eq!(diagnostic["line"], line, "{refused}");
        assert!(
            diagnostic["message"].as_str().unwrap().contains("cursive"),
            "{refused}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), design);
    }
    drop(server);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_type_token_writes_only_its_longhands() {
    let plan = contract::compile_path(&app("rows", VIEW)).unwrap_or_else(|e| panic!("{e:?}"));
    let kinds: Vec<(String, u8)> = plan
        .theme
        .iter()
        .map(|t| (plan.str(t.name).to_string(), t.kind))
        .collect();
    assert!(kinds.contains(&("type.body".into(), 5)), "{kinds:?}");
    assert!(kinds.contains(&("family.mono".into(), 6)), "{kinds:?}");
    let mut r = booted(plan);
    let body = node(&r, "body");
    // The size, the leading and the family, written; the weight and the
    // style unsaid: the text style's weight applies (D12.2).
    assert!(body.style.mask.has(StyleId::FontSize));
    assert!(body.style.mask.has(StyleId::LineHeight));
    assert!(body.style.mask.has(StyleId::FontFamily));
    assert!(!body.style.mask.has(StyleId::FontWeight));
    assert!(!body.style.mask.has(StyleId::FontStyle));
    assert!(body.style.written.has(StyleId::LineHeight), "written rows");
    assert_eq!(
        body.computed(StyleId::LineHeight),
        RowValue::LineHeight(LineHeight::Number(f64::from(1.35f32)))
    );
    assert_ne!(
        body.style.font_family, 0,
        "the plan's stack for InterVariable"
    );
    let source = exact_runner::agent::node(&r, body.id);
    assert!(
        source.contains(&format!(
            "\"font_weight\":{{\"value\":400,\"source\":\"style\",\"from\":{}}}",
            body.id
        )),
        "{source}"
    );
    let title = node(&r, "title");
    assert_eq!(title.style.font_weight, 700);
    assert!(title.style.mask.has(StyleId::FontWeight));
    let mono = node(&r, "mono").style.font_family;
    assert!(
        mono != 0 && mono != body.style.font_family,
        "a family token's own stack"
    );
    // A token that varies: each text reads its own tuple's.
    assert_eq!(
        node(&r, "dense").text_style().line_height,
        LineHeight::Number(f64::from(1.2f32))
    );
    assert_eq!(
        node(&r, "roomy").text_style().line_height,
        LineHeight::Number(1.5)
    );
    // Bold Text: a system family under a type token steps, an authored
    // weight included; a named family is left alone (D12.3).
    let weight = |r: &Runner<Source>, id: &str| node(r, id).text_style().font_weight;
    let (system, title) = (weight(&r, "system"), weight(&r, "title"));
    r.set_bold_text(true).unwrap();
    assert_eq!(weight(&r, "system"), exact_kernel::bolder(system));
    assert_eq!(weight(&r, "title"), title, "Georgia is the app's");
    // A value-only edit (the same longhands, the same family) is live: the
    // rows that name the token read it again.
    let (receipt, set) = r
        .set_token("type.body", "-exact-headline/1.5 \"InterVariable\"", &[])
        .unwrap();
    assert_eq!(set, 3, "size, leading and family of the one text");
    assert!(receipt.layout_invalidated);
    let body = node(&r, "body");
    assert_eq!(body.text_style().line_height, LineHeight::Number(1.5));
}

/// A family token resolves to the stack the compiler declared for it, by
/// its members as the compiler reads them: an undotted name too (never an
/// installed family named for the token), a quoted generic as a family,
/// `-apple-system` as its own member kind. A name computed at run time that
/// varies is refused on a node whose children would inherit it.
#[test]
fn a_family_token_is_the_stack_the_compiler_declared() {
    let view = "component App\n  state chosen = \"family.vary\"\n  state choice = \"face\"\n  action flip\n    choice = \"Georgia\"\n  view\n    column\n      button testId=\"flip\" press=flip\n        text \"Flip\"\n      text \"Switch\" testId=\"switch\" color=\"ink2\" font-family=choice\n      text \"Face\" testId=\"face\" font-family=\"face\"\n      text \"Quoted\" testId=\"quoted\" font-family=\"family.quoted\"\n      text \"Apple\" testId=\"apple\" font-family=\"family.apple\"\n      text \"Upper\" testId=\"upper\" font=\"type.upper\"\n      column testId=\"container\" font-family=chosen\n        text \"Inner\"\n      column testId=\"choice\" font-family=chosen\n        if true\n          text \"In a choice\"\n";
    let plan = contract::compile_path(&app("stacks", view)).unwrap_or_else(|e| panic!("{e:?}"));
    let stacks = plan.stacks.len() as u16;
    let mut r = booted(plan);
    let face = node(&r, "face").style.font_family;
    assert!(
        face >= 8 && face < stacks,
        "the plan's stack, not a runtime one: {face} of {stacks}"
    );
    let quoted = node(&r, "quoted").style.font_family;
    assert!(
        quoted >= 8 && quoted < stacks,
        "a quoted generic is a family: {quoted}"
    );
    let apple = node(&r, "apple").style.font_family;
    assert!(
        apple >= 8 && apple < stacks && apple != quoted,
        "`-apple-system` is its own stack: {apple}"
    );
    assert!(
        node(&r, "upper").style.mask.has(StyleId::FontSize),
        "a text style in capitals"
    );
    assert!(
        !node(&r, "container").style.mask.has(StyleId::FontFamily),
        "a varying token computed onto a container is refused"
    );
    assert!(
        !node(&r, "choice").style.mask.has(StyleId::FontFamily),
        "and onto one whose child is a choice's"
    );
    // A row that named a token and now names a runtime family forgets the
    // token: an edit to it (or to a token whose refresh bit it shares) sets
    // nothing back.
    assert_eq!(node(&r, "switch").style.font_family, face);
    let flip = node(&r, "flip").id;
    r.dispatch(flip, exact_runner::Event::Press).unwrap();
    let georgia = node(&r, "switch").style.font_family;
    assert!(georgia >= stacks, "a runtime family: {georgia}");
    r.set_token("face", "\"InterVariable\", system-ui", &[])
        .unwrap();
    assert_eq!(node(&r, "switch").style.font_family, georgia);
}

#[test]
fn quoted_family_tokens_resolve_with_their_fallback() {
    let entry = app(
        "quoted-fallback",
        "component App\n  view\n    column\n      text \"x\" testId=\"family\" font-family=\"family.text\"\n      text \"y\" testId=\"type\" font=\"type.body\"\n",
    );
    for (family, name) in [
        ("\"Missing\", monospace", "Missing"),
        ("'Missing', monospace", "Missing"),
        ("\"monospace\", monospace", "monospace"),
        ("'monospace', monospace", "monospace"),
        ("\"A, B\", monospace", "A, B"),
        ("\"O'Brien\", monospace", "O'Brien"),
        (r#""'Missing'", monospace"#, "'Missing'"),
        (r#"'Say "hi" again', monospace"#, r#"Say "hi" again"#),
    ] {
        std::fs::write(
            entry.with_extension("forma"),
            format!(
                "forma t\n\ntheme\n  family.text = {family}\n  type.body = 16px/1.4 {family}\n"
            ),
        )
        .unwrap();
        let plan = contract::compile_path(&entry).unwrap();
        let stack = exact_runner::bridge::plan_stack(&plan, family).unwrap();
        let members: Vec<_> = plan
            .stack(exact_plan::StacksId(stack.into()))
            .members
            .iter()
            .map(|id| {
                let member = plan.stack_member(id);
                (
                    member.kind,
                    member.family.map(|f| plan.str(plan.familie(f).name)),
                )
            })
            .collect();
        assert_eq!(
            members,
            [
                (exact_plan::StackMemberKind::Family, Some(name)),
                (exact_plan::StackMemberKind::Monospace, None),
            ],
            "{family}"
        );
        let r = booted(plan);
        for id in ["family", "type"] {
            assert!(node(&r, id).style.mask.has(StyleId::FontFamily));
            assert_eq!(node(&r, id).style.font_family, stack, "{family}");
        }
    }
    std::fs::remove_dir_all(entry.parent().unwrap()).unwrap();
}

#[test]
fn a_type_token_is_refused_where_its_rows_would_not_hold() {
    let refused = |name: &str, view: &str| contract::compile_path(&app(name, view)).unwrap_err();
    let e = refused(
        "inherited",
        "component App\n  view\n    column font=\"type.dense\"\n      text \"a\"\n",
    );
    assert_eq!(e.id, "forma-inherited-axis", "{e:?}");
    assert!(e.message.contains("write it on the text"), "{}", e.message);
    let e = refused(
        "font-size",
        "component App\n  view\n    text \"a\" font-size=\"type.body\"\n",
    );
    assert_eq!(e.id, "forma-kind", "{e:?}");
    assert!(e.message.contains("`font`"), "{}", e.message);
    let e = refused(
        "longhands",
        "component App\n  view\n    text \"a\" font=\"type.mixed\"\n",
    );
    assert_eq!(e.id, "forma-type-longhands", "{e:?}");
    let e = refused(
        "family-as-type",
        "component App\n  view\n    text \"a\" font=\"family.mono\"\n",
    );
    assert!(
        e.id == "forma-kind" || e.id == "lower-css-shorthand",
        "{e:?}"
    );
    let e = refused(
        "option-type",
        "component App\n  view\n    text \"Test\" font=some(\"type.code\")\n",
    );
    assert_eq!(e.id, "lower-css-shorthand", "{e:?}");
}

/// #3883: type tokens accept `max()`, `min()`, `clamp()`, and `calc()` over
/// `px` and `rem` (and `min(<text style>, <px>)`), holding a pixel floor at
/// 16 px and iOS 17 pt while still scaling with Dynamic Type, and passing
/// component slot anatomy checks.
#[test]
fn type_token_math_sizes_lower_scale_and_pass_slot_anatomy() {
    let dir = Scratch::new(format!("exact2-type-math-{}", std::process::id()));
    let design = "forma t\n\ntheme\n  type.section: type = max(23px, 1.3529rem)/1.2174 \"Some Family\"\n  type.inferred = 600 clamp(14px, 1rem, 24px)/max(20px, 1.25rem) system-ui\n  type.capped: type = min(-exact-subheadline, 24px)/1.2 system-ui\n";
    let view = "component App\n  view\n    column\n      text \"Section\" testId=\"section\" font=\"type.section\"\n      text \"Inferred\" testId=\"inferred\" font=\"type.inferred\"\n      text \"Capped\" testId=\"capped\" font=\"type.capped\"\n";
    std::fs::write(dir.join("app.forma"), design).unwrap();
    let entry = dir.join("app.contract");
    std::fs::write(&entry, view).unwrap();

    // `contract forma check` reports zero errors and zero `forma-type-fixed` warnings.
    let vocab = contract_lower::forma_vocab();
    let folding = exact_forma::check(design, &vocab).unwrap();
    assert!(
        folding.warnings.is_empty(),
        "scaling math type tokens must not emit warnings: {:?}",
        folding.warnings
    );
    let cli = std::process::Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["forma", "check", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        cli.status.success(),
        "contract forma check failed: stdout={} stderr={}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr)
    );
    assert!(
        String::from_utf8_lossy(&cli.stderr).is_empty(),
        "unexpected warnings: {}",
        String::from_utf8_lossy(&cli.stderr)
    );

    let plan = contract::compile_path(&entry).unwrap_or_else(|e| panic!("{e:?}"));
    let mut r = booted(plan);
    assert_eq!(node(&r, "section").style.font_size, 23.0);
    assert_eq!(
        node(&r, "section").style.line_height,
        exact_kernel::LineHeight::Number(f64::from(1.2174_f32))
    );
    assert_eq!(node(&r, "inferred").style.font_size, 16.0);
    assert_eq!(node(&r, "inferred").style.font_weight, 600);

    // iOS 17pt default keeps 23pt floor on section while inferred scales to 17pt.
    r.set_root_font_size(17.0).unwrap();
    assert_eq!(node(&r, "section").style.font_size, 23.0);
    assert_eq!(node(&r, "inferred").style.font_size, 17.0);

    // Dynamic Type 20pt grows section past its 23pt floor.
    r.set_root_font_size(20.0).unwrap();
    assert!((node(&r, "section").style.font_size - (1.3529_f64 * 20.0) as f32).abs() < 1e-4);
    assert_eq!(node(&r, "inferred").style.font_size, 20.0);

    // Accessibility 28pt caps both inferred and capped at 24pt.
    r.set_root_font_size(28.0).unwrap();
    assert_eq!(node(&r, "inferred").style.font_size, 24.0);
    assert_eq!(node(&r, "capped").style.font_size, 24.0);
    let _ = std::fs::remove_dir_all(&dir);
}
