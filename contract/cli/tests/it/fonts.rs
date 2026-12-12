//! LLP 1019 D1–D3/§5: declared fonts lower to plan identity, and every
//! portable refusal happens before a host can substitute a font.

use crate::source::{boxed, NoData, Source};
use exact_kernel::{FontStyle, Kernel};
use exact_plan::Value;
use exact_runner::{DataError, DataSource, Runner};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
struct SelectedFont;
impl DataSource for SelectedFont {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        match source {
            "selectedFont" => Ok(Value::str("Menlo")),
            _ => Err(DataError::UnknownSource(source.into())),
        }
    }
}

struct AppDir(PathBuf);

impl AppDir {
    fn new(source: &str) -> AppDir {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "exact-contract-fonts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fixtures/fonts");
        for name in ["DejaVuSans.ttf", "DejaVuSans-Bold.ttf"] {
            std::fs::copy(
                fixtures.join("assets").join(name),
                dir.join("assets").join(name),
            )
            .unwrap();
        }
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../host/apple/tests/fonts/InterVariable.ttf"),
            dir.join("assets/InterVariable.ttf"),
        )
        .unwrap();
        let woff2 = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../host/woff2/fixtures");
        for name in ["DejaVuSans-Hi.woff2", "InterVariable-Hi.woff2"] {
            std::fs::copy(woff2.join(name), dir.join("assets").join(name)).unwrap();
        }
        std::fs::write(dir.join("app.contract"), source).unwrap();
        AppDir(dir)
    }

    fn compile(&self) -> Result<exact_plan::Plan, contract::CompileError> {
        contract::compile_path(&self.0.join("app.contract"))
    }
}

impl Drop for AppDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const DECLARATION: &str = "font \"Fixture Sans\"\n  400 = \"assets/DejaVuSans.ttf\"\n  700 = \"assets/DejaVuSans-Bold.ttf\"\n";

#[test]
fn declared_faces_and_stack_identity_reach_the_kernel_row() {
    let app = AppDir::new(&format!(
        "{DECLARATION}component App\n  view\n    text \"Change station\" font-family=\"Fixture Sans\" font-weight=600 font-style=\"normal\" testId=\"label\"\n"
    ));
    let plan = app.compile().unwrap();
    assert_eq!(plan.faces.len(), 2);
    assert_eq!(plan.str(plan.faces[0].source), "assets/DejaVuSans.ttf");
    assert_eq!(plan.str(plan.families[0].name), "Fixture Sans");
    assert_eq!(plan.stacks.len(), 9);

    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let node = kernel
        .node_by_key(kernel.find_by_test_id("label")[0])
        .unwrap();
    assert_eq!(node.style.font_family, 8);
    assert_eq!(node.style.font_weight, 600);
    assert_eq!(node.style.font_style, FontStyle::Normal);
}

#[test]
fn shorthand_declares_one_400_normal_face() {
    let app = AppDir::new(
        "font \"Fixture Sans\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"hello\" font-family=\"Fixture Sans\"\n",
    );
    let plan = app.compile().unwrap();
    assert_eq!(plan.faces.len(), 1);
    assert_eq!((plan.faces[0].weight, plan.faces[0].weight_max), (400, 400));
    assert_eq!(
        (plan.faces[0].stretch_min, plan.faces[0].stretch_max),
        (1000, 1000)
    );
    assert!(!plan.faces[0].italic);
}

/// LLP 1019 D2: a variable face's range is its `@font-face` descriptor,
/// read from the file's `wght` axis when the declaration leaves it unsaid.
#[test]
fn a_variable_face_declares_its_file_range_or_the_written_one() {
    let app = AppDir::new(
        "font \"Inter\" = \"assets/InterVariable.ttf\"\nfont \"Pinned\"\n  600 = \"assets/InterVariable.ttf\"\nfont \"Ranged\"\n  300 700 = \"assets/InterVariable.ttf\"\ncomponent App\n  view\n    text \"hello\" font-family=\"Inter\" font-weight=650 font-stretch=\"condensed\" testId=\"label\"\n",
    );
    let plan = app.compile().unwrap();
    let weights: Vec<_> = plan
        .faces
        .iter()
        .map(|f| (f.weight, f.weight_max))
        .collect();
    assert_eq!(weights, [(100, 900), (600, 600), (300, 700)]);
    // Inter has no `wdth` axis: each face is normal width.
    assert!(plan
        .faces
        .iter()
        .all(|f| (f.stretch_min, f.stretch_max) == (1000, 1000)));

    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let node = kernel
        .node_by_key(kernel.find_by_test_id("label")[0])
        .unwrap();
    assert_eq!(node.style.font_weight, 650);
    assert_eq!(node.style.font_stretch, 75.0);
}

/// LLP 1019 D2: one variable file declared at several weights is one face
/// over their span, so the web fetches it once; a span another face of the
/// same style overlaps, a static file, and the italics stay apart.
#[test]
fn pinned_weights_of_one_variable_file_are_one_face() {
    let app = AppDir::new(
        "font \"Inter\"\n  400 = \"assets/InterVariable.ttf\"\n  500 = \"assets/InterVariable.ttf\"\n  700 = \"assets/InterVariable.ttf\"\n  400 italic = \"assets/InterVariable.ttf\"\nfont \"Split\"\n  400 = \"assets/InterVariable.ttf\"\n  500 = \"assets/DejaVuSans.ttf\"\n  700 = \"assets/InterVariable.ttf\"\nfont \"Static\"\n  400 = \"assets/DejaVuSans.ttf\"\n  600 = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"hello\" font-family=\"Inter\"\n",
    );
    let plan = app.compile().unwrap();
    let faces: Vec<_> = plan
        .families
        .iter()
        .map(|family| {
            family
                .faces
                .iter()
                .map(|id| {
                    let f = plan.face(id);
                    (f.weight, f.weight_max, f.italic)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        faces,
        [
            vec![(400, 700, false), (400, 400, true)],
            vec![(400, 400, false), (500, 500, false), (700, 700, false)],
            vec![(400, 400, false), (600, 600, false)],
        ]
    );
}

/// LLP 1019 §13: `font-optical-sizing` is CSS's, inherited, and reaches
/// the run style a host draws with.
#[test]
fn font_optical_sizing_reaches_the_run_style() {
    let app = AppDir::new(
        "component App\n  view\n    column\n      column font-optical-sizing=\"none\"\n        text \"hello\" testId=\"label\"\n      text \"auto\" testId=\"auto\"\n",
    );
    let runner = Runner::boot(
        app.compile().unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let sizing = |id: &str| {
        let key = kernel.find_by_test_id(id)[0];
        kernel
            .node_by_key(key)
            .unwrap()
            .text_style()
            .font_optical_sizing
    };
    assert_eq!(sizing("label"), exact_kernel::FontOpticalSizing::None);
    assert_eq!(sizing("auto"), exact_kernel::FontOpticalSizing::Auto);
    refusal(
        "component App\n  view\n    text \"hello\" font-optical-sizing=\"off\"\n",
        "lower-attr-value",
    );
}

/// LLP 1019 D9: `font-variation-settings` reaches the kernel's row as CSS
/// writes it, and a value CSS refuses is refused at compile.
#[test]
fn font_variation_settings_reach_the_row_and_bad_ones_are_refused() {
    let app = AppDir::new(
        "font \"Inter\" = \"assets/InterVariable.ttf\"\ncomponent App\n  view\n    text \"hello\" font-family=\"Inter\" font-variation-settings=`\"wght\" 650, \"opsz\" 32` testId=\"label\"\n",
    );
    let plan = app.compile().unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let node = kernel
        .node_by_key(kernel.find_by_test_id("label")[0])
        .unwrap();
    let v = node.style.font_variation_settings;
    assert_eq!((v.get(b"wght"), v.get(b"opsz")), (Some(650.0), Some(32.0)));
    refusal(
        "component App\n  view\n    text \"hello\" font-variation-settings=\"wght 650\"\n",
        "lower-attr-value",
    );
}

/// CSS Fonts 4 §6.12: `font-feature-settings` reaches the kernel's row as CSS
/// writes it, and a value CSS refuses is refused at compile,
/// naming the rule it breaks.
#[test]
fn font_feature_settings_reach_the_row_and_bad_ones_are_refused() {
    let app = AppDir::new(
        "font \"Inter\" = \"assets/InterVariable.ttf\"\ncomponent App\n  view\n    text \"Il1 0123\" font-family=\"Inter\" font-feature-settings=`'cv05' 1, \"cv11\", \"tnum\" on, \"liga\" off` testId=\"label\"\n",
    );
    let plan = app.compile().unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let node = kernel
        .node_by_key(kernel.find_by_test_id("label")[0])
        .unwrap();
    let f = node.style.font_feature_settings;
    assert_eq!(
        [
            f.get(b"cv05"),
            f.get(b"cv11"),
            f.get(b"tnum"),
            f.get(b"liga")
        ],
        [Some(1), Some(1), Some(1), Some(0)]
    );
    for (value, why) in [
        ("cv05 1", "each feature is a quoted tag"),
        ("'cv5' 1", "exactly four printable ASCII characters"),
        ("'cv05' -1", "a non-negative integer, `on` or `off`"),
        ("'cv05' 1.5", "a non-negative integer, `on` or `off`"),
    ] {
        let app = AppDir::new(&format!(
            "component App\n  view\n    text \"x\" font-feature-settings=\"{value}\"\n"
        ));
        let error = app.compile().unwrap_err();
        assert_eq!(error.id, "lower-attr-value", "{error}");
        assert!(error.message.contains(why), "{value}: {error}");
    }
    let seventeen = (0..17)
        .map(|i| format!("'ss{i:02}'"))
        .collect::<Vec<_>>()
        .join(", ");
    let app = AppDir::new(&format!(
        "component App\n  view\n    text \"x\" font-feature-settings=\"{seventeen}\"\n"
    ));
    let error = app.compile().unwrap_err();
    assert!(
        error.message.contains("at most 16 distinct features"),
        "{error}"
    );
}

fn refusal(source: &str, id: &str) {
    let app = AppDir::new(source);
    let error = app.compile().unwrap_err();
    assert_eq!(error.id, id, "{error}");
}

/// LLP 1019 D5: a WOFF2 face is the font it compresses. The plan names the
/// file as written, which the web serves as it is, and a face that leaves
/// its weights unsaid takes the decoded font's range.
#[test]
fn a_woff2_face_is_the_font_it_compresses() {
    let app = AppDir::new(
        "font \"Brand\"\n  700 = \"assets/DejaVuSans-Hi.woff2\"\nfont \"Inter\" = \"assets/InterVariable-Hi.woff2\"\ncomponent App\n  view\n    box width=\"600px\" height=\"200px\"\n      text \"Hi\" font-family=\"Brand\" font-size=\"96px\" font-weight=700\n      text \"Hi\" font-family=\"Inter\" font-weight=650\n",
    );
    let plan = app.compile().unwrap();
    let faces: Vec<_> = plan
        .faces
        .iter()
        .map(|f| (plan.str(f.source), f.weight, f.weight_max))
        .collect();
    assert_eq!(
        faces,
        [
            ("assets/DejaVuSans-Hi.woff2", 700, 700),
            ("assets/InterVariable-Hi.woff2", 100, 900),
        ]
    );
}

/// A face's file that is not one font of the format its name says is
/// refused when it is built, never drawn in a fallback face: a WOFF2 file
/// that does not decode, a collection where a face is one font, bytes that
/// are no font at all, a font without a table every font needs, and a file
/// whose name says another format (LLP 1019 D5).
#[test]
fn a_face_file_that_is_not_one_font_is_refused() {
    let read =
        |path: &str| std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap();
    let woff2 = read("../../host/woff2/fixtures/DejaVuSans-Hi.woff2");
    let ttf = read("../../scripts/fixtures/fonts/assets/DejaVuSans.ttf");
    let edited = |bytes: &[u8], at: usize, with: &[u8]| {
        let mut bytes = bytes.to_vec();
        bytes[at..at + with.len()].copy_from_slice(with);
        bytes
    };
    // The font with its `cmap` table's record renamed.
    let cmap = (0..usize::from(u16::from_be_bytes([ttf[4], ttf[5]])))
        .map(|i| 12 + 16 * i)
        .find(|&record| &ttf[record..record + 4] == b"cmap")
        .unwrap();
    let collection = "it is a font collection, and a face is one font";
    let no_font = "it is not a TrueType, OpenType or WOFF2 font";
    for (name, bytes, why) in [
        ("brand.woff2", edited(&woff2, 4, b"ttcf"), collection),
        (
            "brand.woff2",
            woff2[..woff2.len() / 2].to_vec(),
            "it is not a valid WOFF2 file: its header's length is not the file's",
        ),
        (
            "brand.woff2",
            edited(&woff2, 4, b"JUNK"),
            "it is not a valid WOFF2 file: its flavor is neither TrueType's nor OpenType's",
        ),
        ("brand.woff2", b"not a font".to_vec(), no_font),
        ("brand.woff2", edited(&woff2, 0, b"wOFF"), no_font),
        ("brand.ttf", Vec::new(), no_font),
        ("brand.ttf", edited(&ttf, 0, b"ttcf"), collection),
        (
            "brand.ttf",
            ttf[..ttf.len() / 2].to_vec(),
            "it is not a valid TrueType or OpenType font: a table lies outside the file",
        ),
        (
            "brand.ttf",
            edited(&ttf, cmap, b"Xmap"),
            "it has no `cmap` table, which every font needs",
        ),
        (
            "brand.ttf",
            woff2.clone(),
            "it is a WOFF2 file, so its name must end in `.woff2`",
        ),
        (
            "brand.woff2",
            ttf.clone(),
            "it is a TrueType or OpenType font, so its name must end in `.ttf` or `.otf`",
        ),
    ] {
        let app = AppDir::new(&format!(
            "font \"Brand\" = \"assets/{name}\"\ncomponent App\n  view\n    text \"x\"\n"
        ));
        std::fs::write(app.0.join("assets").join(name), bytes).unwrap();
        let error = app.compile().unwrap_err();
        assert_eq!(error.id, "lower-font-format", "{name}: {error}");
        assert!(
            error
                .message
                .ends_with(&format!("`assets/{name}` is refused: {why}")),
            "{error}"
        );
    }
    // A directory under a font's name is no file to read.
    let app = AppDir::new(
        "font \"Brand\" = \"assets/brand.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
    );
    std::fs::create_dir(app.0.join("assets/brand.ttf")).unwrap();
    assert_eq!(app.compile().unwrap_err().id, "lower-font-unreadable");
}

#[test]
fn family_identity_and_sources_fail_closed() {
    // An empty family clears the row (borders.rs); an empty member is refused.
    refusal(
        "component App\n  view\n    text \"x\" font-family=\"serif,, sans-serif\"\n",
        "lower-font-family-list",
    );
    // An unquoted member is a sequence of CSS identifiers, as the run-time
    // check (exact_plan::is_css_family_name) and the browser read it.
    for value in [
        "Arial;",
        "1Arial",
        "Arial 2",
        "Arial!",
        "default",
        "serif Foo",
    ] {
        refusal(
            &format!("component App\n  view\n    text \"x\" font-family=\"{value}\"\n"),
            "lower-font-family-list",
        );
    }
    for value in ["Helvetica Neue", "'Arial 2'", "Foo default", "emoji Foo"] {
        contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"{value}\"\n"
        ))
        .unwrap();
    }
    refusal(
        "font \"Missing\" = \"assets/nope.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-unreadable",
    );
    refusal(
        "font \"Web Only\" = \"assets/font.woff\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-format",
    );
    refusal(
        "font \"Escape\" = \"../DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-path",
    );
    refusal(
        "font \"Root\" = \"DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-path",
    );
    refusal(
        "font \"Fixture Sans\" = \"assets/DejaVuSans.ttf\"\nfont \"fixture sans\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-duplicate",
    );
    // Unquoted, `-apple-system` is the system face, so no font takes the name.
    refusal(
        "font \"-Apple-System\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\"\n",
        "lower-font-duplicate",
    );
}

#[test]
fn a_literal_request_that_would_need_synthesis_is_refused() {
    refusal(
        "font \"Regular Only\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\" font-family=\"Regular Only\" font-weight=700\n",
        "lower-font-face",
    );
    refusal(
        &format!(
            "{DECLARATION}component App\n  view\n    text \"x\" font-family=\"Fixture Sans\" font-style=\"italic\"\n"
        ),
        "lower-font-face",
    );
    refusal(
        "font \"Italic Only\"\n  400 italic = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"x\" font-family=\"Italic Only\" font-style=\"normal\"\n",
        "lower-font-face",
    );
}

#[test]
fn conditional_literal_faces_require_real_declared_faces() {
    for style in [
        r#"font-style=(on ? "italic" : "normal")"#,
        "font-weight=(on ? 700 : 400)",
    ] {
        refusal(&format!(
            "font \"Regular Only\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  state on = false\n  view\n    text \"x\" font-family=\"Regular Only\" {style}\n"
        ), "lower-font-face");
    }
    AppDir::new(&format!(
        "{DECLARATION}component App\n  state on = false\n  view\n    text \"x\" font-family=\"Fixture Sans\" font-weight=(on ? 700 : 400)\n"
    )).compile().unwrap();
}

#[test]
fn duplicate_direct_attributes_cannot_bypass_the_face_diagnostic() {
    refusal(
        "font \"HasBold\"\n  400 = \"assets/DejaVuSans.ttf\"\n  700 = \"assets/DejaVuSans-Bold.ttf\"\nfont \"OnlyRegular\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  view\n    text \"hi\" font-family=\"HasBold\" font-family=\"OnlyRegular\" font-weight=700\n",
        "syntax-duplicate-attr",
    );
}

#[test]
fn duplicate_style_attributes_cannot_bypass_the_face_diagnostic() {
    refusal(
        "font \"HasBold\"\n  400 = \"assets/DejaVuSans.ttf\"\n  700 = \"assets/DejaVuSans-Bold.ttf\"\nfont \"OnlyRegular\" = \"assets/DejaVuSans.ttf\"\nstyle Dup\n  font-family=\"HasBold\"\n  font-family=\"OnlyRegular\"\n  font-weight=700\ncomponent A\n  view\n    text \"hi\" class=Dup font-size=13\n",
        "syntax-duplicate-attr",
    );
}

/// LLP 1053 G7: a choice between literal families compiles each arm to its
/// stack id; the face checks cover every declared arm.
#[test]
fn a_choice_of_literal_families_resolves_each_arm_to_its_stack() {
    let app = AppDir::new(&format!(
        "{DECLARATION}component App\n  state mono = true\n  state picked = some(\"x\")\n  view\n    column\n      text \"a\" font-family=(mono ? \"ui-monospace\" : \"Fixture Sans\") testId=\"ternary\"\n      text \"b\" font-family=(mono ? \"serif\" : \"system-ui\") font-weight=700 testId=\"generic\"\n      text \"c\" font-family=match picked {{ case some(p) => \"Fixture Sans\", case none => \"serif\" }} testId=\"match\"\n"
    ));
    let plan = app.compile().unwrap();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let family = |id: &str| {
        kernel
            .node_by_key(kernel.find_by_test_id(id)[0])
            .unwrap()
            .style
            .font_family
    };
    // Generic stacks are 0–7 (`ui-monospace` is 5, `serif` 4); the declared
    // family is 8.
    assert_eq!(family("ternary"), 5);
    assert_eq!(family("generic"), 4);
    assert_eq!(family("match"), 8);
}

#[test]
fn shared_font_choices_preserve_baseline_plan_bytes() {
    // Both spellings of the font choice encode these plan rows exactly (LLP
    // 1172.013 step 4). The fixture is this test's own output: recapture it
    // when the plan's format changes.
    let baseline = include_bytes!("../fixtures/shared-font-choice.plan");
    for face in ["\"serif\"", "`serif`"] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    Child()\ncomponent Child\n  state on = false\n  derive face = {face}\n  derive choice = on ? face : face\n  view\n    text \"hi\" font-family=choice\n",
        ))
        .unwrap();
        // Bytes 8..24 are the format and kernel schema digests. Neither describes
        // this program; its rows must still match the baseline.
        let encoded = plan.encode();
        assert_eq!(encoded.len(), baseline.len(), "{face}");
        assert_eq!(encoded[..8], baseline[..8], "{face}");
        assert_eq!(encoded[24..], baseline[24..], "{face}");
        assert_eq!(plan.derives.len(), 2, "{face}");
    }
}

#[test]
fn an_ascribed_generic_family_uses_its_plan_stack() {
    let app = AppDir::new(
        r#"font "Fixture Sans" = "assets/DejaVuSans.ttf"
component App
  view
    Child(face="serif")
component Child
  props
    face: enum<"Fixture Sans", "serif">
  view
    text "hi" font-family=face
"#,
    );
    let runner = Runner::boot(
        app.compile().unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    assert_eq!(kernel.node(kernel.roots()[0]).unwrap().style.font_family, 4);
    assert!(runner.runtime_font_stacks().is_empty());
}

#[test]
fn shared_and_ascribed_literal_families_use_declared_stacks() {
    let app = AppDir::new(&format!(
        "{DECLARATION}component App\n  view\n    Child(face=\"Fixture Sans\")\ncomponent Child\n  props\n    face: enum<\"Fixture Sans\", \"serif\">\n  state on = false\n  state picked = some(0)\n  derive shared = \"Fixture Sans\"\n  derive ternary = on ? shared : shared\n  derive matched = match picked {{ case some(p) => shared, case none => shared }}\n  derive checked = shared == \"Fixture Sans\" ? \"serif\" : shared\n  derive nested = on ? ternary : ternary\n  derive template = `Fixture Sans`\n  derive templated = on ? template : template\n  view\n    column\n      text \"a\" font-family=ternary testId=\"ternary\"\n      text \"b\" font-family=matched testId=\"match\"\n      text \"c\" font-family=face testId=\"ascribed\"\n      text \"d\" font-family=checked testId=\"condition\"\n      text \"e\" font-family=nested testId=\"nested\"\n      text \"f\" font-family=templated testId=\"template\"\n"
    ));
    let runner = Runner::boot(
        app.compile().unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    for (id, expected) in [
        ("ternary", 8),
        ("match", 8),
        ("ascribed", 8),
        ("condition", 4),
        ("nested", 8),
        ("template", 8),
    ] {
        let node = kernel.node_by_key(kernel.find_by_test_id(id)[0]).unwrap();
        assert_eq!(node.style.font_family, expected, "{id}");
    }
    assert!(runner.runtime_font_stacks().is_empty());
}

#[test]
fn matched_optional_font_props_resolve_in_their_declaring_scope() {
    let app = AppDir::new(&format!(
        r#"{DECLARATION}component App
  view
    column
      Parent(font=some("serif"), id="generic")
      Parent(font=none, id="fallback")
      BundledParent(font=some("Fixture Sans"), id="bundled")
      BundledShared(font=some("Fixture Sans"))
      text "tpl" testId="template" font-family=(match some(`Fixture Sans`) {{ case some(f) => f, case none => "serif" }})

component Parent
  props
    font: option<enum<"serif", "sans-serif">>
    id: string
  view
    Child(family=(match font {{ case some(f) => f, case none => "sans-serif" }}), id=id)

component Child
  props
    family: enum<"serif", "sans-serif">
    id: string
  view
    text "hi" font-family=family testId=id

component BundledParent
  props
    font: option<enum<"Fixture Sans", "serif">>
    id: string
  view
    BundledChild(family=(match font {{ case some(f) => f == "Fixture Sans" ? f : "serif", case none => "serif" }}), id=id)

component BundledChild
  props
    family: enum<"Fixture Sans", "serif">
    id: string
  view
    text "hi" font-family=family testId=id

component BundledShared
  props
    font: option<enum<"Fixture Sans", "serif">>
  state on = true
  derive x = "Fixture Sans"
  derive opt = some(x)
  derive matched = on ? (match font {{ case some(f) => f, case none => "serif" }}) : (match font {{ case some(g) => g, case none => "serif" }})
  derive shadowed = match opt {{ case some(x) => on ? x : "serif", case none => "serif" }}
  view
    column
      text "shared" testId="shared" font-family=matched
      text "shadowed" testId="shadowed" font-family=shadowed
"#
    ));
    let runner = Runner::boot(
        app.compile().unwrap(),
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let family = |id: &str| {
        kernel
            .node_by_key(kernel.find_by_test_id(id)[0])
            .unwrap()
            .style
            .font_family
    };
    assert_eq!(family("generic"), 4);
    assert_eq!(family("bundled"), 8);
    assert_eq!(family("shared"), 8);
    assert_eq!(family("shadowed"), 8);
    assert_eq!(family("template"), 8);
    // `fallback` matched `none`, so the opaque `some` arm left it a runtime string.
    assert_eq!(runner.runtime_font_stacks(), ["sans-serif"]);

    // An unreachable arm still undergoes family validation.
    refusal(
        "component App\n  view\n    text \"x\" font-family=(match some(\"serif\") { case some(f) => f, case none => \"cursive\" })\n",
        "lower-font-family-generic",
    );
}

#[test]
fn a_state_string_can_name_an_installed_family_at_runtime() {
    for source in [
        "state family = \"Arial\"",
        "resource family = selectedFont() as shape string",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  {source}\n  view\n    text \"The quick brown fox\" font-family=family testId=\"sample\"\n"
        ))
        .unwrap();
        assert!(plan.nodes.iter().any(|node| node.bindings.iter().any(|id| {
            let binding = plan.binding(id);
            binding.kind == exact_plan::BindingKind::Style
                && binding.id == exact_kernel::StyleId::FontFamily as u16
        })));
    }
}

#[test]
fn runner_interns_a_runtime_family_above_plan_stacks() {
    let plan = contract::compile(
        "component App\n  state family = \"Arial\"\n  action pick(name: string)\n    family = name\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let mut runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let family = |runner: &Runner<Source>| {
        let kernel = runner.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("sample")[0])
            .unwrap()
            .style
            .font_family
    };
    assert_eq!(family(&runner) as usize, count);
    assert_eq!(runner.runtime_font_stacks(), vec!["Arial".to_string()]);
    let changed = runner
        .act("pick", vec![Value::str("Menlo, ui-monospace")])
        .unwrap();
    assert!(changed.layout_invalidated);
    assert_eq!(family(&runner) as usize, count + 1);
    assert_eq!(
        runner.runtime_font_stacks(),
        ["Arial", "Menlo, ui-monospace"]
    );
    runner.act("pick", vec![Value::str("Arial")]).unwrap();
    assert_eq!(family(&runner) as usize, count);
}

/// An enum family is a string at run time, so it is interned as a string
/// state's is, and an option of one is admitted as an option of a string.
#[test]
fn runner_interns_an_enum_family_as_a_string_one() {
    let plan = contract::compile(
        "component App\n  state family: enum<\"Arial\", \"Menlo\"> = \"Arial\"\n  action pick(name: enum<\"Arial\", \"Menlo\">)\n    family = name\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let mut runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let family = |runner: &Runner<Source>| {
        let kernel = runner.kernel();
        kernel
            .node_by_key(kernel.find_by_test_id("sample")[0])
            .unwrap()
            .style
            .font_family
    };
    assert_eq!(family(&runner) as usize, count);
    assert_eq!(runner.runtime_font_stacks(), ["Arial"]);
    runner.act("pick", vec![Value::str("Menlo")]).unwrap();
    assert_eq!(family(&runner) as usize, count + 1);
    assert_eq!(runner.runtime_font_stacks(), ["Arial", "Menlo"]);
    contract::compile(
        "component App\n  state f: option<enum<\"serif\", \"monospace\">> = none\n  view\n    text \"x\" font-family=f\n",
    )
    .unwrap();
}

#[test]
fn invalid_runtime_family_values_leave_the_inherited_family() {
    let plan = contract::compile(
        "component App\n  state family = \"Menlo\"\n  action pick(name: string)\n    family = name\n  view\n    column font-family=\"serif\"\n      text \"child\" font-family=family testId=\"sample\"\n",
    ).unwrap();
    let mut runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let family = |runner: &Runner<Source>| {
        let kernel = runner.kernel();
        let node = kernel
            .node_by_key(kernel.find_by_test_id("sample")[0])
            .unwrap();
        node.text_style().font_family
    };
    // Each is refused by the browser, or is a CSS-wide keyword that
    // inherits: the parent's `serif` (stack 4).
    for value in [
        "inherit",
        "unset",
        "revert",
        "revert-layer",
        "serif,,monospace",
        "Arial;",
        "Arial, 1x",
        "default",
        "serif Foo",
    ] {
        runner.act("pick", vec![Value::str("Menlo")]).unwrap();
        runner.act("pick", vec![Value::str(value)]).unwrap();
        assert_eq!(family(&runner), 4, "{value}");
    }
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
    // `initial` is the row's initial value, the kernel's family 0
    // (`system-ui`), not the parent's.
    runner.act("pick", vec![Value::str("initial")]).unwrap();
    assert_eq!(family(&runner), 0);
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
}

#[test]
fn an_optional_runtime_family_uses_its_inner_string() {
    let plan = contract::compile(
        "component App\n  state family = some(\"Menlo\")\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let runner = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let sample = kernel
        .node_by_key(kernel.find_by_test_id("sample")[0])
        .unwrap();
    assert_eq!(sample.style.font_family as usize, count);
}

#[test]
fn a_data_source_family_is_interned_even_when_its_name_is_absent_from_source() {
    let plan = contract::compile(
        "component App\n  resource family = selectedFont() as shape string\n  view\n    text \"Mmmm\" font-family=family testId=\"sample\"\n",
    )
    .unwrap();
    let count = plan.stacks.len();
    let runner = Runner::boot(
        plan,
        boxed(SelectedFont),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = runner.kernel();
    let sample = kernel
        .node_by_key(kernel.find_by_test_id("sample")[0])
        .unwrap();
    assert_eq!(sample.style.font_family as usize, count);
    assert_eq!(runner.runtime_font_stacks(), ["Menlo"]);
}

#[test]
fn a_family_choice_validates_its_literal_arms() {
    refusal(
        "component App\n  state on = false\n  state family = \"serif\"\n  view\n    text \"x\" font-family=(on ? \"serif,, monospace\" : \"serif\")\n",
        "lower-font-family-list",
    );
    // An empty arm declares nothing, as an empty colour does.
    for value in [
        "family",
        "(on ? family : \"serif\")",
        "`${family}`",
        "(on ? \"\" : \"serif\")",
    ] {
        contract::compile(&format!(
            "component App\n  state on = false\n  state family = \"serif\"\n  view\n    text \"x\" font-family={value}\n"
        ))
        .unwrap();
    }
}

#[test]
fn a_constant_family_template_uses_literal_stack_validation() {
    let plan = contract::compile(
        "component App\n  view\n    text \"x\" font-family=`Arial, ui-monospace`\n",
    )
    .unwrap();
    assert!(plan.stacks.len() > 8);
    refusal(
        "component App\n  view\n    text \"x\" font-family=`serif,, monospace`\n",
        "lower-font-family-list",
    );
    refusal(
        "component App\n  view\n    text \"x\" font-family=`cursive`\n",
        "lower-font-family-generic",
    );
    refusal(
        &format!("{DECLARATION}component App\n  view\n    text \"x\" font-family=`Fixture Sans` font-style=\"italic\"\n"),
        "lower-font-face",
    );
    refusal(
        &format!("{DECLARATION}component App\n  state family = \"Arial\"\n  state on = false\n  view\n    text \"x\" font-family=(on ? `fixture sans` : family)\n"),
        "lower-font-runtime-bundled",
    );
}

#[test]
fn a_runtime_number_is_not_a_family_list() {
    refusal(
        "component App\n  state family = 42\n  view\n    text \"x\" font-family=family\n",
        "lower-attr-type",
    );
}

#[test]
fn an_enum_family_that_names_a_bundled_font_is_refused() {
    for (ty, init) in [
        ("enum<\"Arial\", \"Fixture Sans\">", "\"Arial\""),
        ("option<enum<\"Arial\", \"fixture sans, serif\">>", "none"),
    ] {
        refusal(
            &format!("{DECLARATION}component App\n  state family: {ty} = {init}\n  view\n    text \"x\" font-family=family\n"),
            "lower-font-runtime-bundled",
        );
    }
}

#[test]
fn a_runtime_string_does_not_substitute_an_installed_face_for_a_bundled_literal() {
    refusal(
        &format!("{DECLARATION}component App\n  state family = \"Arial\"\n  state on = false\n  view\n    text \"x\" font-family=(on ? \"Fixture Sans\" : family)\n"),
        "lower-font-runtime-bundled",
    );
    refusal(
        &format!("{DECLARATION}component App\n  state family = \"Arial\"\n  state on = false\n  view\n    text \"x\" font-family=(on ? \"fixture sans\" : family)\n"),
        "lower-font-runtime-bundled",
    );
}

#[test]
fn a_family_choice_keeps_the_declared_face_checks() {
    // Either arm may be used, so each declared arm must have the face.
    refusal(
        &format!("{DECLARATION}font \"Regular Only\" = \"assets/DejaVuSans.ttf\"\ncomponent App\n  state on = false\n  view\n    text \"x\" font-family=(on ? \"Fixture Sans\" : \"Regular Only\") font-weight=700\n"),
        "lower-font-face",
    );
    refusal(
        &format!("{DECLARATION}component App\n  state on = false\n  view\n    text \"x\" font-family=(on ? \"Fixture Sans\" : \"serif\") font-style=\"italic\"\n"),
        "lower-font-face",
    );
    refusal(
        &format!("{DECLARATION}component App\n  view\n    text \"x\" font-family=\"fixture sans\" font-style=\"italic\"\n"),
        "lower-font-face",
    );
    AppDir::new(&format!(
        "{DECLARATION}component App\n  state on = false\n  view\n    text \"x\" font-family=(on ? \"Fixture Sans\" : \"serif\") font-weight=700\n"
    ))
    .compile()
    .unwrap();
}

#[test]
fn unsupported_css_generics_are_diagnosed_and_quoted_names_stay_local() {
    for name in ["cursive", "fantasy", "math", "emoji", "fangsong"] {
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"{name}, sans-serif\"\n"
        ))
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("CSS generic family") && error.contains("no native mapping"),
            "{error}"
        );
        contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=\"'{name}', sans-serif\"\n"
        ))
        .unwrap();
    }
}

#[test]
fn literal_family_quotes_preserve_the_name_and_fallback() {
    for (family, name) in [
        (r#""O'Brien", serif"#, "O'Brien"),
        (r#""'Missing'", serif"#, "'Missing'"),
        (r#"'Say "hi" again', serif"#, r#"Say "hi" again"#),
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"x\" testId=\"text\" font-family={literal}\n"
        ))
        .unwrap();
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
                (exact_plan::StackMemberKind::Serif, None),
            ],
            "{family}"
        );
        let r = Runner::boot(
            plan,
            boxed(NoData),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let k = r.kernel();
        let node = k.node_by_key(k.find_by_test_id("text")[0]).unwrap();
        assert_eq!(node.style.font_family, stack, "{family}");
    }

    for family in [
        r#"'"Missing"', monospace"#,
        r#"'"Missing', monospace"#,
        r#"'Missing"', monospace"#,
        r#"'Say "hi"', serif"#,
    ] {
        let literal = serde_json::to_string(family).unwrap();
        let error = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family={literal}\n"
        ))
        .unwrap_err();
        assert_eq!(error.id, "lower-font-family-list", "{error}");
        assert!(error.message.contains("quote"), "{error}");
    }
}

/// Unquoted, `-apple-system` in any case is a member kind of its own, where
/// it was written: the web writes it and a native host draws `system-ui`.
/// Quoted, it is a family's name.
#[test]
fn apple_system_is_its_own_stack_member_kind() {
    use exact_plan::StackMemberKind::{AppleSystem, Family, SansSerif, SystemUi};
    let members = |family: &str| {
        let plan = contract::compile(&format!(
            "component App\n  view\n    text \"x\" font-family=`{family}`\n"
        ))
        .unwrap();
        let stack = exact_runner::bridge::plan_stack(&plan, family).expect(family);
        plan.stack(exact_plan::StacksId(stack.into()))
            .members
            .iter()
            .map(|id| {
                let member = plan.stack_member(id);
                let family = member
                    .family
                    .map(|f| plan.str(plan.familie(f).name).to_string());
                (member.kind, family)
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        members("-Apple-System, Arial, sans-serif"),
        [
            (AppleSystem, None),
            (Family, Some("Arial".into())),
            (SansSerif, None)
        ]
    );
    assert_eq!(members("-apple-system"), [(AppleSystem, None)]);
    assert_eq!(
        members("'-apple-system', system-ui"),
        [(Family, Some("-apple-system".into())), (SystemUi, None)]
    );
}

#[test]
fn css_quoted_commas_do_not_alias_lists_and_family_matching_ignores_case() {
    let plan = contract::compile("component App\n  view\n    column\n      text \"a\" font-family=\"'Comma, Family'\"\n      text \"b\" font-family=\"Comma, Family\"\n      text \"c\" font-family=\"Inter\"\n      text \"d\" font-family=\"inter\"\n").unwrap();
    assert_eq!(
        plan.families
            .iter()
            .filter(|f| plan.str(f.name) == "Inter")
            .count(),
        1
    );
    assert!(plan.stacks.iter().any(|s| s.members.len == 2
        && s.members
            .iter()
            .all(|id| plan.stack_member(id).kind == exact_plan::StackMemberKind::Family)));
    assert!(plan
        .families
        .iter()
        .any(|f| plan.str(f.name) == "Comma, Family"));
}

#[test]
fn font_variant_ligatures_reaches_text_and_fields_and_refuses_a_pair() {
    let source = "component App\n  state off = true\n  view\n    column\n      text \"a://b\" testId=\"text\" font-variant-ligatures=(off ? \"none\" : \"normal\")\n      input testId=\"field\" value=\"a://b\" font-variant-ligatures=\"no-contextual\"\n";
    let plan = contract::compile(source).unwrap();
    let r = Runner::boot(
        plan,
        boxed(NoData),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let k = r.kernel();
    let style = |id: &str| {
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .font_variant_ligatures
    };
    assert_eq!(
        style("text"),
        exact_kernel::FontVariantLigatures::bits("none").unwrap()
    );
    assert_eq!(
        style("field"),
        exact_kernel::FontVariantLigatures::NoContextual.keyword_bits()
    );
    let error = contract::compile(
        "component App\n  view\n    text \"1\" font-variant-ligatures=\"contextual no-contextual\"\n",
    )
    .unwrap_err();
    assert_eq!(error.id, "lower-attr-value");
    assert!(
        error.message.contains("at most one of each pair"),
        "{error}"
    );
}
