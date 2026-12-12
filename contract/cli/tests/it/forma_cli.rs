//! `contract forma check | eval | ir` (LLP 1121 D2): an app's design on its
//! own, found where the compiler finds it.

use crate::scratch::Scratch;
use std::process::Command;

const DESIGN: &str = "forma t\n\naxes\n  dark-style = black | dim  under scheme=dark\n\ntheme\n  surface.card = light-dark(#ffffff, #000000)\n    when dark-style=dim: light-dark(#ffffff, #15202b)\n  brand = #c8102e\n";

fn app(tag: &str, design: &str) -> Scratch {
    let dir = Scratch::new(format!("contract-forma-cli-{tag}-{}", std::process::id()));
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    text \"a\" background-color=\"surface.card\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("app.forma"), design).unwrap();
    dir
}

fn contract(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn former_design_names_are_refused_with_the_fix() {
    for args in [vec!["tamber"], vec!["tamber", "--help"]] {
        let (ok, _, error) = contract(&args);
        assert!(!ok && error.contains("use `contract forma`"), "{error}");
    }
    let dir = app("former-name", DESIGN);
    let at = dir.to_str().unwrap();
    let source = dir.join("app.contract");
    let source = source.to_str().unwrap();
    let old = dir.join("app.tamber");
    std::fs::rename(dir.join("app.forma"), &old).unwrap();
    for args in [
        vec!["build", source],
        vec!["forma", "check", at],
        vec!["forma", "gen", "ts", at],
        vec!["forma", "serve", "--stdio", at],
    ] {
        let (ok, _, error) = contract(&args);
        assert!(
            !ok && error.contains("rename app.tamber to app.forma"),
            "{args:?}: {error}"
        );
    }
    let (ok, _, error) = contract(&["forma", "check", old.to_str().unwrap()]);
    assert!(
        !ok && error.contains("rename ") && error.contains("app.forma"),
        "{error}"
    );
    std::fs::rename(&old, dir.join("app.forma")).unwrap();
    std::fs::write(dir.join("app.json"), r#"{"tamber":"app.forma"}"#).unwrap();
    let (ok, _, error) = contract(&["build", source]);
    assert!(
        !ok && error.contains("rename app.json's tamber key to forma"),
        "{error}"
    );
    std::fs::remove_file(dir.join("app.json")).unwrap();
    assert!(contract(&["forma", "check", at]).0);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn usage_lists_every_binding_language() {
    for (args, success) in [
        (vec!["forma"], false),
        (vec!["forma", "--help"], true),
        (vec!["forma", "gen"], false),
    ] {
        let (ok, out, error) = contract(&args);
        let said = out + &error;
        assert_eq!(ok, success, "{args:?}: {said}");
        assert!(
            said.contains("gen ts|rust|swift|kotlin <app dir | app.contract | file.forma>"),
            "{args:?}: {said}"
        );
    }
}

#[test]
fn family_stack_check_and_css_import_report_the_refused_value() {
    let dir = app(
        "family-stack",
        "forma t\n\ntheme\n  family.text = \"Comic Sans MS\", cursive\n",
    );
    let at = dir.to_str().unwrap();
    let (ok, _, error) = contract(&["forma", "check", at]);
    assert!(!ok && error.contains("app.forma:4:17:"), "{error}");
    assert!(error.contains("cursive"), "{error}");

    let original = "forma t\n";
    std::fs::write(dir.join("app.forma"), original).unwrap();
    let css = dir.join("tokens.css");
    std::fs::write(
        &css,
        ":root { --hand: \"Comic Sans MS\", cursive; --empty: ''; --ink: #111111; }",
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["forma", "import", "css", css.to_str().unwrap(), "--app", at])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stdout}{stderr}");
    assert!(
        stdout.is_empty(),
        "expected empty stdout on refusal: {stdout}"
    );
    assert!(
        stderr.contains("--hand")
            && stderr.contains("--empty")
            && stderr.contains("nothing written"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read(dir.join("app.forma")).unwrap(),
        original.as_bytes()
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn css_import_refuses_transactionally_and_writes_valid_imports() {
    let shadcn_css = ":root { --background: #ffffff; --foreground: #111111; }\n\
                      .dark { --background: #000000; --foreground: #eeeeee; }\n";

    // Absent app.forma: refuses `.dark`, points to `forma import shadcn`, creates no file.
    let absent = Scratch::new(format!("contract-forma-css-absent-{}", std::process::id()));
    let css_absent = absent.join("tokens.css");
    std::fs::write(&css_absent, shadcn_css).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args([
            "forma",
            "import",
            "css",
            css_absent.to_str().unwrap(),
            "--app",
            absent.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
    assert!(
        stdout.is_empty(),
        "expected empty stdout on refusal: {stdout}"
    );
    assert!(
        stderr.contains("refused --background:")
            && stderr.contains("refused --foreground:")
            && stderr.contains("nothing written")
            && stderr.contains("forma import shadcn"),
        "{stderr}"
    );
    assert!(
        !stderr.contains("scheme=fixed") && !stderr.contains("no dark value in the stylesheet"),
        "{stderr}"
    );
    assert!(!absent.join("app.forma").exists());
    std::fs::remove_dir_all(&absent).unwrap();

    // Existing app.forma: byte-for-byte unchanged on refusal, updated on a valid import.
    let existing_bytes = b"forma shop\n\ntheme\n  brand = #c8102e  scheme=fixed\n";
    let dir = app("css-txn", std::str::from_utf8(existing_bytes).unwrap());
    let at = dir.to_str().unwrap();
    let css = dir.join("tokens.css");
    std::fs::write(&css, shadcn_css).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["forma", "import", "css", css.to_str().unwrap(), "--app", at])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{stdout}{stderr}");
    assert!(
        stdout.is_empty(),
        "expected empty stdout on refusal: {stdout}"
    );
    assert!(
        stderr.contains("refused --background:")
            && stderr.contains("nothing written")
            && stderr.contains("forma import shadcn"),
        "{stderr}"
    );
    assert_eq!(
        std::fs::read(dir.join("app.forma")).unwrap(),
        existing_bytes
    );

    std::fs::write(
        &css,
        ":root { --surface: #ffffff; }\n@media (prefers-color-scheme: dark) { :root { --surface: #111111; } }\n",
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["forma", "import", "css", css.to_str().unwrap(), "--app", at])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let written = std::fs::read_to_string(dir.join("app.forma")).unwrap();
    assert!(
        written.contains("brand = #c8102e  scheme=fixed")
            && written.contains("surface = light-dark(#ffffff, #111111)"),
        "{written}"
    );
    exact_forma::check(&written, &contract_lower::forma_vocab()).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn check_eval_and_ir_read_the_apps_design() {
    let dir = app("ok", DESIGN);
    let at = dir.to_str().unwrap();
    let (ok, out, _) = contract(&["forma", "check", at]);
    assert!(
        ok && out.contains("2 tokens, 1 axis (2 tuples): checked"),
        "{out}"
    );
    let (ok, out, _) = contract(&["forma", "eval", &format!("{at}/app.contract")]);
    assert!(ok, "{out}");
    assert_eq!(
        out,
        "surface.card = light-dark(#ffffffff, #000000ff)\nbrand = #c8102eff\n"
    );
    // The flag after the path or before it.
    for args in [
        ["forma", "eval", at, "--mode", "dark-style=dim"],
        ["forma", "eval", "--mode", "dark-style=dim", at],
    ] {
        let (ok, out, _) = contract(&args);
        assert!(
            ok && out.starts_with("surface.card = light-dark(#ffffffff, #15202bff)\n"),
            "{out}"
        );
    }
    let (ok, out, _) = contract(&["forma", "ir", &format!("{at}/app.forma")]);
    assert!(
        ok && out.contains("\"format\": 1") && out.contains("\"tuples\": 2"),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmt_writes_the_layout_and_check_writes_nothing() {
    let dir = app("fmt", "forma t\ntheme\n    ink=#000000\n");
    let at = dir.to_str().unwrap();
    let file = dir.join("app.forma");
    let (ok, _, err) = contract(&["forma", "fmt", "--check", at]);
    assert!(!ok && err.contains("not in forma fmt's layout"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "forma t\ntheme\n    ink=#000000\n"
    );
    let (ok, out, _) = contract(&["forma", "fmt", at]);
    assert!(ok && out.contains("formatted"), "{out}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "forma t\n\ntheme\n  ink = #000000\n"
    );
    let (ok, _, _) = contract(&["forma", "fmt", at, "--check"]);
    assert!(ok);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refusal_names_its_line_and_a_mode_is_axis_equals_value() {
    let dir = app("bad", "forma t\n\ntheme\n  a = #zzz\n");
    let (ok, _, err) = contract(&["forma", "check", dir.to_str().unwrap()]);
    assert!(!ok && err.contains("app.forma:4:7: forma-kind:"), "{err}");
    // What the compiler refuses of a design beyond the crate's check.
    let words = app("words", "forma t\n\ntheme\n  top = #000000\n");
    let (ok, _, err) = contract(&["forma", "check", words.to_str().unwrap()]);
    assert!(
        !ok && err.contains("app.forma:4:3: lower-theme-name:"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&words);
    let good = app("mode", DESIGN);
    let at = good.to_str().unwrap();
    for modes in [
        "dark-style:dim",
        "dark-style=grey",
        "dark-style=dim,dark-style=black",
    ] {
        let (ok, _, err) = contract(&["forma", "eval", at, "--mode", modes]);
        assert!(!ok && err.contains("contract forma eval"), "{modes}: {err}");
    }
    let (ok, _, err) = contract(&["forma", "check", std::env::temp_dir().to_str().unwrap()]);
    assert!(!ok && err.contains("has no design"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&good);
}

/// An importer's whole transaction, every offer accepted, compiles: the
/// Forma checker does not see what lowering refuses, such as a role
/// override that varies by an app axis (`forma-role-axis`).
#[test]
fn a_shadcn_import_with_every_offer_accepted_compiles() {
    use exact_forma::import::shadcn;
    let vocab = contract_lower::forma_vocab();
    let read = |file: &str| {
        std::fs::read_to_string(format!(
            "{}/../../forma/tests/import/{file}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    let empty = "forma app\n";
    // Each fixture over an empty design, then a design whose own axis keeps
    // a `when` on the token.
    for (file, before, css) in [
        ("shadcn-neutral.css", empty, read("shadcn-neutral.css")),
        ("shadcn-blue.css", empty, read("shadcn-blue.css")),
        ("shadcn-neutral-themes.css", empty, read("shadcn-neutral-themes.css")),
        (
            "kept-when",
            "forma app\n\naxes\n  density = default | compact\n\ntheme\n  shadcn.primary = #111111\n    when density=compact: #222222\n",
            ":root { --primary: #333333; --background: #ffffff; }".to_string(),
        ),
    ] {
        let import = shadcn::import(&css, "shadcn", &exact_forma::parse(before).unwrap(), &vocab).unwrap();
        let mut ops = import.ops.clone();
        ops.extend(import.offers.iter().flat_map(|o| o.ops.clone()));
        let design = exact_forma::apply_all(before, &ops, &vocab).unwrap().text;
        let dir = app(&file.replace('.', "-"), &design);
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  view\n    text \"a\" color=\"shadcn.primary\" background-color=\"shadcn.background\"\n",
        )
        .unwrap();
        if let Err(e) = contract::compile_path(&dir.join("app.contract")) {
            panic!("{file}: {e:?}\n{design}");
        }
    }
}

/// A role the design already binds to a token the import makes vary is
/// named in an offer, with no operations; accepted as it is, the build
/// refuses it with the rule the note quotes.
#[test]
fn a_design_role_a_shadcn_import_makes_vary_is_named_and_refused() {
    use exact_forma::import::shadcn;
    let vocab = contract_lower::forma_vocab();
    let before = "forma app\n\ntheme\n  shadcn.primary = #ff0000\n  AccentColor = shadcn.primary\n";
    let css = ":root { --primary: #ff0000; } .theme-blue { --primary: #0000ff; }";
    let import =
        shadcn::import(css, "shadcn", &exact_forma::parse(before).unwrap(), &vocab).unwrap();
    let named = import.offers.iter().find(|o| {
        o.note
            .as_deref()
            .is_some_and(|n| n.starts_with("the design's `AccentColor`"))
    });
    assert!(
        named.is_some_and(|o| o.ops.is_empty()),
        "{:?}",
        import.offers
    );
    let design = exact_forma::apply_all(before, &import.ops, &vocab)
        .unwrap()
        .text;
    let dir = app("bound-role", &design);
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    text \"a\" color=\"shadcn.primary\"\n",
    )
    .unwrap();
    let e = contract::compile_path(&dir.join("app.contract")).unwrap_err();
    assert_eq!(e.id, "forma-role-axis", "{e:?}");
}

/// Astryx's whole transaction, both offers accepted, compiles.
#[test]
fn an_astryx_import_with_every_offer_accepted_compiles() {
    use exact_forma::import::astryx;
    let vocab = contract_lower::forma_vocab();
    let json = std::fs::read_to_string(format!(
        "{}/../../forma/tests/import/astryx-neutral.json",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let empty = "forma app\n";
    let import =
        astryx::import(&json, "astryx", &exact_forma::parse(empty).unwrap(), &vocab).unwrap();
    let mut ops = import.ops.clone();
    ops.extend(import.offers.iter().flat_map(|o| o.ops.clone()));
    let design = exact_forma::apply_all(empty, &ops, &vocab).unwrap().text;
    assert!(design.contains("AccentColor = astryx.accent"), "{design}");
    let dir = app("astryx", &design);
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    text \"a\" color=\"astryx.accent\"\n",
    )
    .unwrap();
    if let Err(e) = contract::compile_path(&dir.join("app.contract")) {
        panic!("{e:?}\n{design}");
    }
}

/// An icon naming another reads in an app with no params, as the build
/// reads it: `check`, `eval` and `export` refused it (`forma-kind`) where
/// only the params fold resolved it (an export leaves icons out).
#[test]
fn an_icon_alias_reads_without_params() {
    let design =
        format!("{DESIGN}\nicons\n  icon.house = icon(sf \"house\")\n  icon.home = icon.house\n");
    let dir = app("alias", &design);
    let at = dir.to_str().unwrap();
    for verb in [
        &["forma", "check", at][..],
        &["forma", "eval", at],
        &["forma", "export", "dtcg", at],
    ] {
        let (ok, _, err) = contract(verb);
        assert!(ok, "{verb:?}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Accepting shadcn Neutral into an app with a prominent button compiles with
/// no `forma-contrast` error (Neutral's `--primary` is declined as `AccentColor`),
/// and rebinding an existing `background = white  scheme=fixed` role holds cleanly.
#[test]
fn shadcn_neutral_with_prominent_button_and_fixed_background_compiles() {
    use exact_forma::import::shadcn;
    let vocab = contract_lower::forma_vocab();
    let css = std::fs::read_to_string(format!(
        "{}/../../forma/tests/import/shadcn-neutral.css",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let before = "forma app\n\ntheme\n  background = white  scheme=fixed\n";
    let import =
        shadcn::import(&css, "shadcn", &exact_forma::parse(before).unwrap(), &vocab).unwrap();
    let mut ops = import.ops.clone();
    ops.extend(import.offers.iter().flat_map(|o| o.ops.clone()));
    let design = exact_forma::apply_all(before, &ops, &vocab).unwrap().text;
    assert!(!design.contains("scheme=fixed"), "{design}");
    assert!(!design.contains("AccentColor = "), "{design}");
    let dir = app("shadcn-neutral-button", &design);
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  action save\n  view\n    button \"Save\" buttonStyle=\"filled\" press=save\n",
    )
    .unwrap();
    if let Err(e) = contract::compile_path(&dir.join("app.contract")) {
        panic!("shadcn-neutral prominent button: {e:?}\n{design}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
