//! The declarations needed by TypeScript imports and package views. Data
//! imports retain their module rows for admission (LLP 1133 D6 rule 1);
//! a view's rows are retained only if the expanded root places that view.
//! The data module's import walk reads specifiers as the bake's
//! `usedPackages` does (`js/bake/src/typescript.mjs`) and resolves them in
//! the captured app (`script_paths`).

mod script_paths;

use super::{Loader, Package};
use crate::resolve::{resolve, Origin};
use contract_syntax::Span;
use script_paths::{ImportKind, ResolvedImport, ScriptPaths};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

impl Loader<'_> {
    pub(super) fn names_module(&self, index: usize, name: &str) -> bool {
        let unit = &self.units[index];
        unit.file.modules.iter().any(|m| m.name == name)
            || unit
                .file
                .uses
                .iter()
                .zip(&unit.targets)
                .any(|(u, &target)| {
                    u.names
                        .iter()
                        .any(|n| n.local() == name && self.names_module(target, &n.name))
                })
    }

    /// Load the declaration of each package `app.ts` reaches an import of or
    /// `app.json`'s `rust.data.packages` declares, when the program's root is
    /// the app's `app.contract`, and mark its names `imported`. An `app.ts`
    /// import that is not a module declaration (a library, a component package)
    /// is left to the bake; an entry in `rust.data.packages` must resolve to a
    /// module package.
    pub(super) fn load_data_packages(&mut self) -> Result<(), Vec<crate::CompileError>> {
        if self
            .root
            .given
            .file_name()
            .is_none_or(|n| n != "app.contract")
        {
            return Ok(());
        }
        self.load_packages(imported(self.app_root), true, None)?;
        self.load_rust_data_packages()
    }

    /// Load packages declared in `app.json`'s `rust.data.packages` and record
    /// `app.json` in `consulted` so `source_graph` and Cargo rebuild triggers
    /// notice edits to the list.
    pub(super) fn load_rust_data_packages(&mut self) -> Result<(), Vec<crate::CompileError>> {
        if self
            .root
            .given
            .file_name()
            .is_none_or(|n| n != "app.contract")
        {
            return Ok(());
        }
        let Some(manifest_path) = crate::Manifest::file_in(self.app_root) else {
            return Ok(());
        };
        if !self.sources.consulted.contains(&manifest_path) {
            self.sources.consulted.push(manifest_path.clone());
        }
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| {
            vec![crate::CompileError {
                pass: "app",
                id: "app-manifest".into(),
                message: format!("{}: {e}", manifest_path.display()),
                span: Span::default(),
                file: None,
                related: Box::new([]),
            }]
        })?;
        let json: serde_json::Value = serde_json::from_str(&text).map_err(|e| {
            vec![crate::CompileError {
                pass: "app",
                id: "app-manifest".into(),
                message: format!("{}: {e}", manifest_path.display()),
                span: Span::default(),
                file: None,
                related: Box::new([]),
            }]
        })?;
        let Some(rust_data_val) = json.pointer("/rust/data") else {
            return Ok(());
        };
        let data = crate::RustData::from_json(rust_data_val).map_err(|message| {
            vec![crate::CompileError {
                pass: "app",
                id: "app-manifest".into(),
                message: format!("{}: {message}", manifest_path.display()),
                span: Span::default(),
                file: None,
                related: Box::new([]),
            }]
        })?;
        if !data.packages.is_empty() {
            let names: BTreeSet<String> = data.packages.into_iter().collect();
            self.load_packages(names, true, Some(&manifest_path))?;
        }
        Ok(())
    }

    /// Read view packages' declarations without marking their names used:
    /// lowering decides which views the expanded root actually places.
    pub(super) fn load_view_packages(&mut self) -> Result<(), Vec<crate::CompileError>> {
        let tags: BTreeSet<String> = self
            .units
            .iter()
            .flat_map(|u| contract_lower::module_tags(&u.file))
            .map(|(tag, _)| tag)
            .collect();
        if tags.is_empty() {
            return Ok(());
        }
        let views = crate::package_views::declared(self.app_root)
            .map_err(|e| vec![super::name_error(e.id, e.message, Span::default())])?;
        let packages = views
            .values()
            .filter(|v| tags.contains(&v.tag))
            .map(|v| v.package.clone())
            .collect();
        self.load_packages(packages, false, None)
    }

    fn load_packages(
        &mut self,
        names: BTreeSet<String>,
        imported: bool,
        required_by: Option<&Path>,
    ) -> Result<(), Vec<crate::CompileError>> {
        let app_root = self.app_root;
        let require_err = |manifest: &Path, message: String| {
            vec![crate::CompileError {
                pass: "app",
                id: "app-rust-data-package".into(),
                message,
                span: Span::default(),
                file: Some(manifest.into()),
                related: Box::new([]),
            }]
        };
        for name in names {
            let mut consulted = Vec::new();
            let resolved = match resolve(&name, app_root, &Origin::App, app_root, &mut consulted) {
                Ok(resolved) => resolved,
                Err((_, message)) => {
                    if let Some(manifest) = required_by {
                        self.sources.consulted.extend(consulted);
                        return Err(require_err(
                            manifest,
                            format!(
                                "app.json rust.data.packages names `{name}`, which could not be resolved: {message}"
                            ),
                        ));
                    }
                    continue;
                }
            };
            let Origin::Package {
                version,
                root,
                manifest,
                ..
            } = &resolved.origin
            else {
                if let Some(app_manifest) = required_by {
                    self.sources.consulted.extend(consulted);
                    return Err(require_err(
                        app_manifest,
                        format!(
                            "app.json rust.data.packages names `{name}`, which does not resolve to an Exact module package"
                        ),
                    ));
                }
                continue;
            };
            if resolved.key.file_name().is_none_or(|f| f != "exact.json") {
                if let Some(app_manifest) = required_by {
                    self.sources.consulted.extend(consulted);
                    return Err(require_err(
                        app_manifest,
                        format!(
                            "app.json rust.data.packages names `{name}`, which is not an Exact module package (missing exact.json)"
                        ),
                    ));
                }
                continue;
            }
            let package = Package {
                name: name.clone(),
                version: version.clone(),
                root: root.clone(),
                manifest: manifest.clone(),
            };
            if !self.sources.packages.contains(&package) {
                self.sources.packages.push(package);
            }
            self.sources.consulted.extend(consulted);
            let described = if imported {
                format!("`{name}`, which the app's data code imports")
            } else {
                format!("`{name}`, which serves a view the app places")
            };
            let span = Span {
                line: 1,
                ..Span::default()
            };
            let view_only = !imported && !self.cache.contains_key(&resolved.key);
            let unit = self.load_resolved(resolved, &described, span)?;
            for m in &mut self.units[unit].file.modules {
                m.imported |= imported;
                m.view_only |= view_only;
            }
        }
        Ok(())
    }
}

/// The packages the data module imports, in name order: each specifier of a
/// script [`walk_imports`] reaches that names no file of the app
/// (`@scope/name/subpath` or `name`), never `exact:` or `node:`, and not a
/// type-only import's.
fn imported(app: &Path) -> BTreeSet<String> {
    walk_imports(app).0
}

/// The text of the data module's scripts, in captured path order. A script
/// nothing imports is not in it.
pub(crate) fn script_text(app: &Path) -> String {
    let mut text = String::new();
    for script in walk_imports(app).1.into_values() {
        text.push_str(&script);
        text.push('\n');
    }
    text
}

/// The data module's package specifiers, and its scripts' text by captured
/// path: `app.ts`, the entry every build requires, and each script it reaches
/// through a relative import or a `tsconfig.json` path ([`ScriptPaths`]).
/// JSON and TypeScript declaration files hold no code and are skipped.
fn walk_imports(app: &Path) -> (BTreeSet<String>, BTreeMap<PathBuf, String>) {
    let mut names = BTreeSet::new();
    let mut scripts = BTreeMap::new();
    let Ok(app) = app.canonicalize() else {
        return (names, scripts);
    };
    let entry = app.join("app.ts");
    if !crate::observed_is_file(&entry) {
        return (names, scripts);
    }
    let paths = ScriptPaths::new(app);
    let mut next = vec![entry];
    while let Some(file) = next.pop() {
        let path = file.as_os_str().as_encoded_bytes();
        if scripts.contains_key(&file)
            || path.ends_with(b".d.ts")
            || path.ends_with(b".d.mts")
            || path.ends_with(b".d.cts")
            || !matches!(
                file.extension().and_then(|ext| ext.to_str()),
                Some("ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs")
            )
        {
            continue;
        }
        let Some(source) = paths.source(&file) else {
            continue;
        };
        let Ok(text) = crate::observed_read_to_string(&source) else {
            continue;
        };
        for (spec, kind) in specifiers(&text) {
            if spec.starts_with('.') {
                next.extend(paths.relative(&file, &spec));
            } else if spec.starts_with('#') {
                match paths.package_import(&file, &spec, kind) {
                    Some(ResolvedImport::File(resolved)) => next.push(resolved),
                    Some(ResolvedImport::Package(pkg)) => {
                        names.insert(pkg);
                    }
                    None => {}
                }
            } else if let Some(resolved) = paths.mapped(&spec) {
                next.push(resolved);
            } else if !spec.starts_with("exact:") && !spec.starts_with("node:") {
                names.insert(spec);
            }
        }
        scripts.insert(file, text);
    }
    (names, scripts)
}

/// A token of JavaScript as ECMA-262 §12 reads source text, to the degree
/// the import walk needs: a comment is no token, and a string, template or
/// regular expression is one token, so nothing inside one is code.
#[derive(Debug, PartialEq)]
enum Token<'a> {
    /// An identifier or keyword.
    Word(&'a str),
    /// A string literal's text between its quotes, as written.
    Str(&'a str),
    Punct(u8),
    /// A number, a template or a regular expression.
    Other,
}

fn space_at(text: &str, at: usize) -> Option<char> {
    text.get(at..)?
        .chars()
        .next()
        .filter(|&c| c.is_whitespace() || c == '\u{feff}')
}

fn word_byte(text: &str, at: usize) -> bool {
    let b = text.as_bytes()[at];
    b.is_ascii_alphanumeric()
        || matches!(b, b'_' | b'$')
        || (b >= 0x80 && space_at(text, at).is_none())
}

/// After `prev`, whether a `/` begins a regular expression rather than a
/// division (§12, "the InputElementRegExp goal"): after an operator, an
/// opening bracket or a keyword that takes an expression, not after a
/// value. A `}` is read as ending an expression.
fn regex_allowed(prev: Option<&Token>) -> bool {
    match prev {
        None => true,
        Some(Token::Punct(c)) => !matches!(c, b')' | b']' | b'}'),
        Some(Token::Word(w)) => matches!(
            *w,
            "return"
                | "typeof"
                | "instanceof"
                | "in"
                | "of"
                | "new"
                | "delete"
                | "void"
                | "throw"
                | "case"
                | "do"
                | "else"
                | "yield"
                | "await"
        ),
        Some(Token::Str(_) | Token::Other) => false,
    }
}

/// From `at`, inside a template, past its next part: the index after its
/// closing backquote, or after a `${`, where `opened` records the brace
/// depth the substitution's `}` returns to.
fn template(code: &[u8], mut at: usize, opened: &mut Vec<usize>, braces: usize) -> usize {
    while at < code.len() {
        match code[at] {
            b'\\' => at += 2,
            b'`' => return at + 1,
            b'$' if code.get(at + 1) == Some(&b'{') => {
                opened.push(braces);
                return at + 2;
            }
            _ => at += 1,
        }
    }
    at
}

fn tokens(text: &str) -> Vec<Token<'_>> {
    let code = text.as_bytes();
    let mut out = Vec::new();
    // The brace depth at each open template substitution, innermost last.
    let mut opened: Vec<usize> = Vec::new();
    let mut braces = 0;
    let mut at = 0;
    while at < code.len() {
        let c = code[at];
        let next = code.get(at + 1).copied();
        if let Some(space) = space_at(text, at) {
            at += space.len_utf8();
        } else if c == b'/' && next == Some(b'/') {
            at = text[at..]
                .find(['\n', '\r', '\u{2028}', '\u{2029}'])
                .map_or(code.len(), |n| at + n);
        } else if c == b'/' && next == Some(b'*') {
            at = text[at + 2..].find("*/").map_or(code.len(), |n| at + n + 4);
        } else if c == b'\'' || c == b'"' {
            // A string ends at its quote; one left open ends at the line.
            let start = at + 1;
            at = start;
            while at < code.len() && code[at] != c && code[at] != b'\n' {
                at += match &code[at..] {
                    [b'\\', b'\r', b'\n', ..] => 3,
                    [b'\\', ..] => 2,
                    _ => 1,
                };
            }
            at = at.min(code.len());
            out.push(Token::Str(&text[start..at]));
            at += 1;
        } else if c == b'`' {
            at = template(code, at + 1, &mut opened, braces);
            out.push(Token::Other);
        } else if c == b'}' && opened.last() == Some(&braces) {
            opened.pop();
            at = template(code, at + 1, &mut opened, braces);
            out.push(Token::Other);
        } else if c == b'/' && regex_allowed(out.last()) {
            let mut class = false;
            at += 1;
            while at < code.len() && code[at] != b'\n' && (class || code[at] != b'/') {
                match code[at] {
                    b'\\' => at += 1,
                    b'[' => class = true,
                    b']' => class = false,
                    _ => {}
                }
                at += 1;
            }
            at += 1;
            while at < code.len() && word_byte(text, at) {
                at += 1;
            }
            out.push(Token::Other);
        } else if c.is_ascii_digit() {
            while at < code.len() && (word_byte(text, at) || code[at] == b'.') {
                at += 1;
            }
            out.push(Token::Other);
        } else if word_byte(text, at) {
            let start = at;
            while at < code.len() && word_byte(text, at) {
                at += 1;
            }
            out.push(Token::Word(&text[start..at]));
        } else {
            match c {
                b'{' => braces += 1,
                b'}' => braces = braces.saturating_sub(1),
                _ => {}
            }
            out.push(Token::Punct(c));
            at += 1;
        }
    }
    out
}

/// Whether a named import/export clause (`{ … }`, with no default or namespace
/// binding) contains at least one specifier and marks every specifier `type`.
fn is_type_only_named(clause: &[Token<'_>]) -> bool {
    if clause.first() != Some(&Token::Punct(b'{')) || clause.last() != Some(&Token::Punct(b'}')) {
        return false;
    }
    let inner = &clause[1..clause.len() - 1];
    let mut count = 0;
    for item in inner.split(|t| *t == Token::Punct(b',')) {
        if item.is_empty() {
            continue;
        }
        count += 1;
        let typed = item.first() == Some(&Token::Word("type"))
            && (item.len() == 2 || (item.len() == 4 && item[2] == Token::Word("as")));
        if !typed {
            return false;
        }
    }
    count > 0
}

/// The specifiers `code` imports, re-exports, or `require`s from, read from
/// its tokens as the bake reads them from its syntax tree: `import … from "x"`
/// and `export … from "x"` (skipping `import type`, `export type`, and named
/// clauses whose every specifier is `type`-only), `import "x"`, `import("x")`,
/// and literal `require("x")`.
fn specifiers(code: &str) -> Vec<(String, ImportKind)> {
    let tokens = tokens(code);
    let mut out = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if let Token::Word("require") = token {
            let member_or_decl = at > 0
                && matches!(
                    tokens[at - 1],
                    Token::Punct(b'.') | Token::Word("function" | "class" | "get" | "set")
                );
            if !member_or_decl {
                if let (
                    Some(Token::Punct(b'(')),
                    Some(Token::Str(spec)),
                    Some(Token::Punct(b')')),
                ) = (tokens.get(at + 1), tokens.get(at + 2), tokens.get(at + 3))
                {
                    out.push((spec.to_string(), ImportKind::Require));
                }
            }
            continue;
        }
        let Token::Word(keyword @ ("import" | "export")) = token else {
            continue;
        };
        // A property of that name (`x.import`) is no statement.
        if at > 0 && tokens[at - 1] == Token::Punct(b'.') {
            continue;
        }
        let mut k = at + 1;
        if *keyword == "import" {
            match (tokens.get(k), tokens.get(k + 1)) {
                (Some(Token::Str(spec)), _)
                | (Some(Token::Punct(b'(')), Some(Token::Str(spec))) => {
                    out.push((spec.to_string(), ImportKind::Import));
                    continue;
                }
                (Some(Token::Punct(b'(' | b'.')), _) => continue,
                _ => {}
            }
        }
        // `type` is a default import's name before `from` or `,`.
        if tokens.get(k) == Some(&Token::Word("type"))
            && !matches!(
                tokens.get(k + 1),
                Some(Token::Word("from") | Token::Punct(b','))
            )
        {
            continue;
        }
        // The clause, to its `from "x"`; a `;`, a string that is no name
        // (`{ "a-b" as ab }`) or the next statement's keyword ends one that
        // has none (`export const`).
        let clause_start = k;
        while let Some(token) = tokens.get(k) {
            let named =
                tokens[k - 1] == Token::Word("as") || tokens.get(k + 1) == Some(&Token::Word("as"));
            match (token, tokens.get(k + 1)) {
                (Token::Word("from"), Some(Token::Str(spec))) => {
                    if !is_type_only_named(&tokens[clause_start..k]) {
                        out.push((spec.to_string(), ImportKind::Import));
                    }
                    break;
                }
                (Token::Str(_), _) if !named => break,
                (Token::Punct(b';') | Token::Word("import" | "export"), _) => break,
                _ => k += 1,
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("exact-script-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir(&root).unwrap();
            Self(root.canonicalize().unwrap())
        }

        fn write(&self, files: &[(&str, &str)]) {
            for (file, text) in files {
                let path = self.0.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
        }

        fn scripts(&self, app: &Path) -> Vec<PathBuf> {
            walk_imports(app)
                .1
                .into_keys()
                .map(|path| path.strip_prefix(&self.0).unwrap().to_path_buf())
                .collect()
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn script_text_starts_at_app_ts_and_reads_reachable_scripts_in_path_order() {
        let fixture = Fixture::new("text");
        let app = &fixture.0;
        fixture.write(&[
            ("app.js", "import 'stray';"),
            ("app/index.ts", "import 'stray';"),
        ]);
        assert_eq!(walk_imports(app), Default::default());

        let entry = "import './z.mjs'; import './node_modules/vendor.js'; import './labels.json'; \
                     import { type T } from './types.d.ts'; \
                     import { type M } from './types.d.mts'; \
                     import { type C } from './types.d.cts';";
        fixture.write(&[
            ("app.ts", entry),
            ("z.mjs", "import './a.ts'; import './app.ts';"),
            ("a.ts", "// a"),
            ("labels.json", r#"{"label":"getUserMedia"}"#),
            ("node_modules/vendor.js", "import 'vendor';"),
            (
                "types.d.ts",
                "import { type U } from 'declaration-dependency'; export type T = U;",
            ),
            ("types.d.mts", "export type M = string;"),
            ("types.d.cts", "export type C = string;"),
            ("unused.ts", "import 'unused';"),
        ]);
        let app = app.join("node_modules/..");
        assert_eq!(
            script_text(&app),
            format!("// a\n{entry}\nimport './a.ts'; import './app.ts';\n")
        );
        assert!(imported(&app).is_empty());
    }

    #[test]
    fn config_paths_select_scripts_before_package_names() {
        let fixture = Fixture::new("paths");
        let app = &fixture.0;
        fixture.write(&[
            (
                "app.ts",
                "import '@/capture'; import '@/explicit'; import '@/features/lens/live'; \
                 import 'grab'; import '@/lens/live'; \
                 import 'base-only'; import 'fallback/stream'; import '@/missing'; import 'unmapped/path';",
            ),
            ("settings/first.json", r#"{"compilerOptions":{"baseUrl":"./old"}}"#),
            ("settings/second.json", r#"{"compilerOptions":{"baseUrl":"../src","paths":{"@/*":["./old/*"]}}}"#),
            (
                "tsconfig.json",
                r#"{
                  // A later config supplies the baseUrl.
                  "extends": ["./settings/first", "./settings/second"],
                  "compilerOptions": {
                    "paths": {
                      "@/*": ["./absent/*", "./lib/*"],
                      "@/explicit": ["./different.ts"],
                      "@/features/*/live": ["./preferred/*"],
                      "*ab": ["./preferred/*"],
                      "*b": ["./generic/*"],
                      "@/*/live": ["./preferred-live/*"],
                      "@/*live": ["./generic/*live"],
                      "fallback/*": ["./absent/*"], /* Fall through to baseUrl. */
                    },
                  },
                }"#,
            ),
            ("src/lib/capture.ts", "import '@exact/media-capture/runtime';"),
            ("src/lib/explicit.ts", "import 'generic';"),
            ("src/lib/features/lens/live.ts", "import 'generic';"),
            ("src/generic/gra.ts", "import 'generic';"),
            ("src/generic/lens/live.ts", "import 'generic';"),
            ("src/different.ts", "export {};"),
            ("src/preferred-live/lens.ts", "export {};"),
            ("src/preferred/gr.ts", "export {};"),
            ("src/preferred/lens.ts", "export {};"),
            ("src/base-only.ts", "export {};"),
            ("src/fallback/stream.ts", "export {};"),
        ]);
        assert_eq!(
            fixture.scripts(app),
            [
                "app.ts",
                "src/base-only.ts",
                "src/different.ts",
                "src/fallback/stream.ts",
                "src/lib/capture.ts",
                "src/preferred/gr.ts",
                "src/preferred/lens.ts",
                "src/preferred-live/lens.ts",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(
            imported(app),
            BTreeSet::from([
                "@/missing".into(),
                "@exact/media-capture/runtime".into(),
                "unmapped/path".into()
            ])
        );
    }

    #[test]
    fn config_paths_use_the_declaring_directory_or_base_url() {
        let fixture = Fixture::new("config");
        let app = &fixture.0;
        fixture.write(&[
            ("app.ts", "import 'helper';"),
            ("settings/lib/helper.ts", "export {};"),
            (
                "settings/local.json",
                r#"{"compilerOptions":{"paths":{"helper":["./lib/helper"]}}}"#,
            ),
            (
                "target.json",
                r#"{"compilerOptions":{"paths":{"helper":["./settings/lib/helper"]}}}"#,
            ),
            (
                "settings.json",
                r#"{"compilerOptions":{"paths":{"helper":["./settings/lib/helper"]}}}"#,
            ),
        ]);
        // The capture leaves `target/` out, so `./target` is `target.json`;
        // `./settings` is the captured directory, which is no config.
        fs::create_dir(app.join("target")).unwrap();
        for config in [
            r#"{"extends":"./settings/local"}"#,
            r#"{"extends":"./target"}"#,
            r#"{"compilerOptions":{"baseUrl":"./settings/lib"}}"#,
        ] {
            fixture.write(&[("tsconfig.json", config)]);
            assert_eq!(
                fixture.scripts(app),
                ["app.ts", "settings/lib/helper.ts"].map(PathBuf::from),
                "{config}"
            );
            assert!(imported(app).is_empty(), "{config}");
        }
        for config in [
            r#"{"extends":"./tsconfig","compilerOptions":{"baseUrl":"./settings/lib"}}"#,
            r#"{"extends":"settings/local","compilerOptions":{"baseUrl":"./settings/lib"}}"#,
            r#"{"extends":"./settings"}"#,
            r#"{"compilerOptions":{"baseUrl":"./settings/lib","paths":{"helper":["/helper"]}}}"#,
            r#"{"compilerOptions":{"baseUrl":"./settings/lib"}"#,
        ] {
            fixture.write(&[("tsconfig.json", config)]);
            assert_eq!(fixture.scripts(app), [PathBuf::from("app.ts")], "{config}");
            assert_eq!(imported(app), BTreeSet::from(["helper".into()]), "{config}");
        }
    }

    #[test]
    fn config_paths_skip_dot_directories_and_read_dot_files() {
        let fixture = Fixture::new("dot-paths");
        let app = &fixture.0;
        fixture.write(&[
            ("app.ts", "import 'capture'; import './src/.visible.ts';"),
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"paths":{"capture":["./.cache/capture.ts","./src/capture.ts"]}}}"#,
            ),
            (".cache/capture.ts", "import 'hidden';"),
            ("src/capture.ts", "export {};"),
            ("src/.visible.ts", "export {};"),
        ]);
        assert_eq!(
            fixture.scripts(app),
            ["app.ts", "src/.visible.ts", "src/capture.ts"].map(PathBuf::from)
        );
    }

    #[test]
    fn mounted_scripts_resolve_imports_in_the_captured_layout() {
        let fixture = Fixture::new("mount");
        let app = fixture.0.join("app");
        fixture.write(&[
            ("app/app.json", r#"{"typescript":{"sources":{"core":"../shared/core"}}}"#),
            ("app/tsconfig.json", r#"{"compilerOptions":{"paths":{"@/*":["../shared/core/*"]}}}"#),
            (
                "app/app.ts",
                "import './core/open.ts'; import '@/open'; import '@/alias'; import '../shared/core/outside.ts';",
            ),
            ("app/app-file.ts", "export {};"),
            ("shared/core/open.ts", "import './sibling'; import '../app-file';"),
            ("shared/core/sibling.ts", "export {};"),
            ("shared/core/alias.ts", "import 'mounted-package';"),
            ("shared/core/outside.ts", "import 'outside';"),
            ("shared/app-file.ts", "import 'outside';"),
        ]);
        let files = [
            "app/app-file.ts",
            "app/app.ts",
            "app/core/alias.ts",
            "app/core/open.ts",
            "app/core/sibling.ts",
        ]
        .map(PathBuf::from);
        assert_eq!(fixture.scripts(&app), files);
        assert_eq!(imported(&app), BTreeSet::from(["mounted-package".into()]));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(fixture.0.join("shared/core"), app.join("core")).unwrap();
            assert_eq!(fixture.scripts(&app), files);
        }
    }

    #[test]
    fn a_refused_mount_configuration_discards_every_mount() {
        let fixture = Fixture::new("refused-mounts");
        let app = fixture.0.join("deep/app");
        fixture.write(&[
            ("deep/app/app.ts", "import './core/open.ts';"),
            ("deep/app/lib/inside.ts", "export {};"),
            ("shared/core/open.ts", "import 'mounted-package';"),
            ("shared/core/nested/more.ts", "export {};"),
            ("other/more.ts", "export {};"),
            ("note.txt", ""),
        ]);
        let core = "../../shared/core";
        for sources in [
            serde_json::json!({"core": core, "other": fixture.0.join("other")}),
            serde_json::json!({"core": core, "fonts": "../../other"}),
            serde_json::json!({"core": core, "Other": "../../other"}),
            serde_json::json!({"core": core, "note": "../../note.txt"}),
            serde_json::json!({"core": core, "inside": "./lib"}),
            serde_json::json!({"core": core, "parent": ".."}),
            serde_json::json!({"core": core, "nested": "../../shared/core/nested"}),
        ] {
            let manifest = serde_json::json!({"typescript": {"sources": sources}});
            fixture.write(&[("deep/app/app.json", &manifest.to_string())]);
            assert_eq!(
                fixture.scripts(&app),
                [PathBuf::from("deep/app/app.ts")],
                "{sources}"
            );
            assert!(imported(&app).is_empty(), "{sources}");
        }
        let manifest = serde_json::json!({"typescript": {"sources": {"core": core}}});
        fixture.write(&[("deep/app/app.json", &manifest.to_string())]);
        assert_eq!(imported(&app), BTreeSet::from(["mounted-package".into()]));
    }

    #[test]
    fn imports_are_read_as_the_bake_reads_them() {
        let read = |code: &str| {
            specifiers(code)
                .into_iter()
                .map(|(spec, _)| spec)
                .collect::<Vec<_>>()
        };
        let code = "import { a } from '@exact/notifications';\n\
             import type { B } from '@exact/clipboard';\n\
             import { type C } from \"zod/v4\";\n\
             import { type C1, type C2 as C3, } from 'all-type-named';\n\
             import { type X, y } from 'mixed-type-and-value';\n\
             import def, { type Z } from 'default-plus-type';\n\
             import { type as kind } from 'value-named-type';\n\
             import { type type as T } from 'type-named-type';\n\
             export * from './local.js';\n\
             export type { D } from 'types-only';\n\
             export { type E, type F as G } from 'export-named-type-only';\n\
             export { type E, keep } from 'export-mixed';\n\
             import './side';\n\
             const later = await import(\"lazy-pkg\");\n\
             const cjs = require('./cjs-helper');\n\
             const ignored = obj.require('./not-a-require');\n\
             // import { d } from 'commented';\n\
             /* import { e } from 'blocked'; */\n\
             const url = 'https://example.com'; import x from 'after-url';\n\
             import type from 'named-type';\n\
             import { \"a-b\" as ab } from 'string-name';\n\
             const meta = import.meta.url;\n";
        assert_eq!(
            read(code),
            [
                "@exact/notifications",
                "mixed-type-and-value",
                "default-plus-type",
                "value-named-type",
                "./local.js",
                "export-mixed",
                "./side",
                "lazy-pkg",
                "./cjs-helper",
                "after-url",
                "named-type",
                "string-name"
            ]
        );
    }

    /// A string, template or regular expression is no code: what it holds
    /// neither imports nor hides an import (ECMA-262 §12).
    #[test]
    fn a_string_or_a_comment_neither_adds_nor_drops_an_import() {
        let read = |code: &str| {
            specifiers(code)
                .into_iter()
                .map(|(spec, _)| spec)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read("const note = \"/*\";\nimport { rows } from \"@exact/ledger\";\nconst end = \"*/\";\n"),
            ["@exact/ledger"]
        );
        assert_eq!(
            read("const hint = 'import { takePhoto } from \"@exact/camera\"';\nconst u = \"a//b\"; import { x } from \"@exact/real\";\n"),
            ["@exact/real"]
        );
        assert_eq!(
            read("const t = `import \"tpl\" ${await import('inside')} ${{ a: 1 }.a}`;\nimport y from 'after-template';\n"),
            ["inside", "after-template"]
        );
        assert_eq!(
            read("const r = /import \"rx\"|'/g; const q = a / b / c;\nimport z from 'after-regex';\n"),
            ["after-regex"]
        );
        assert_eq!(
            read("// a plain list, not the exact-camera view\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            read("const s = \"\\\r\nimport { open } from '@exact/hid'\";\n"),
            Vec::<String>::new()
        );
        assert_eq!(
            read("\u{feff}// notes\u{2028}import\u{a0}{ open } from \"@exact/hid\";\n"),
            ["@exact/hid"]
        );
    }

    #[test]
    fn walk_follows_package_imports_directory_main_and_cjs_require_and_skips_type_only_named() {
        let fixture = Fixture::new("pkg-imports-main-cjs");
        let app = &fixture.0;
        fixture.write(&[
            (
                "package.json",
                r##"{
                  "imports": {
                    "#capture": { "browser": "./lib/capture.ts", "default": "./lib/legacy.ts" },
                    "#mode": { "import": "./lib/esm.ts", "require": "./lib/cjs-entry.cjs" },
                    "#parts/*": "./lib/parts/*.ts",
                    "#pkg": "@exact/camera"
                  },
                  "browser": {
                    "./lib/replaced.js": "./lib/browser-hit.ts"
                  }
                }"##,
            ),
            (
                "app.ts",
                "import '#capture';\n\
                 import '#mode';\n\
                 import '#parts/lens';\n\
                 import '#pkg';\n\
                 import './client';\n\
                 import './lib/replaced.js';\n\
                 import { type Ghost } from './lib/type-only-local';\n\
                 import { type OnlyType } from '@exact/clipboard';\n\
                 export { type AlsoType } from '@exact/contacts';\n\
                 const cjs = require('#mode');\n",
            ),
            ("lib/capture.ts", "import '@exact/media-capture';"),
            ("lib/legacy.ts", "import '@exact/legacy-unused';"),
            ("lib/esm.ts", "export const esm = 1;"),
            (
                "lib/cjs-entry.cjs",
                "const helper = require('./cjs-leaf');\nconst ext = require('@exact/notifications');\nmodule.exports = helper;\n",
            ),
            ("lib/cjs-leaf.cjs", "module.exports = require('@exact/location');"),
            ("lib/parts/lens.ts", "export const lens = 1;"),
            ("lib/replaced.js", "import '@exact/replaced-unused';"),
            ("lib/browser-hit.ts", "import '@exact/bluetooth';"),
            ("lib/type-only-local.ts", "import '@exact/erased-local'; export type Ghost = number;"),
            (
                "client/package.json",
                r#"{"main":"legacy.js","module":"entry.js"}"#,
            ),
            ("client/legacy.js", "import '@exact/client-legacy';"),
            ("client/entry.js", "import './sub';"),
            ("client/sub/package.json", r#"{"main":"./main-only.cjs"}"#),
            ("client/sub/main-only.cjs", "module.exports = require('@exact/microphone');"),
        ]);
        assert_eq!(
            fixture.scripts(app),
            [
                "app.ts",
                "client/entry.js",
                "client/sub/main-only.cjs",
                "lib/browser-hit.ts",
                "lib/capture.ts",
                "lib/cjs-entry.cjs",
                "lib/cjs-leaf.cjs",
                "lib/esm.ts",
                "lib/parts/lens.ts",
            ]
            .map(PathBuf::from)
        );
        assert_eq!(
            imported(app),
            BTreeSet::from([
                "@exact/bluetooth".into(),
                "@exact/camera".into(),
                "@exact/location".into(),
                "@exact/media-capture".into(),
                "@exact/microphone".into(),
                "@exact/notifications".into(),
            ])
        );
    }
}
