//! Where a script's import lands in the captured app, the layout every build
//! bundles from: the app at its root and each `typescript.sources` directory
//! under its name (`js/bake/src/lib.rs` `mounts`), with the `tsconfig.json`
//! paths the bake accepts (`js/bake/src/typescript.mjs` `configure`). A
//! manifest or config the bake refuses maps nothing here; the bake reports it.

use crate::resolve::lexical;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// How a script named an import, used to pick `import` vs `require` in
/// `package.json` `imports` conditions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ImportKind {
    Import,
    Require,
}

/// What a script specifier resolved to inside the captured app, or a package
/// name produced by `package.json` `imports`.
pub(super) enum ResolvedImport {
    File(PathBuf),
    Package(String),
}

/// The captured layout of one app. A captured path starts with the app's
/// root, and a mounted file's is under its mount's name, so its relative
/// imports resolve as they do in the bake's stage.
pub(super) struct ScriptPaths {
    app: PathBuf,
    mounts: BTreeMap<String, PathBuf>,
    aliases: Aliases,
}

impl ScriptPaths {
    pub(super) fn new(app: PathBuf) -> Self {
        let mounts = read_mounts(&app).unwrap_or_default();
        let mut paths = Self {
            app,
            mounts,
            aliases: Aliases::default(),
        };
        paths.aliases = paths.read_aliases().unwrap_or_default();
        paths
    }

    /// The file on disk a captured path names: under a mount's name, the
    /// mount's directory. None outside the app or under a directory the
    /// capture leaves out.
    pub(super) fn source(&self, path: &Path) -> Option<PathBuf> {
        let relative = path.strip_prefix(&self.app).ok()?;
        if relative.components().any(|part| {
            matches!(
                part.as_os_str().to_str(),
                Some("node_modules" | "target" | "dist")
            )
        }) || relative.parent().is_some_and(|parent| {
            parent
                .components()
                .any(|part| part.as_os_str().as_encoded_bytes().starts_with(b"."))
        }) {
            return None;
        }
        let mut parts = relative.components();
        if let Some(dir) = parts
            .next()
            .and_then(|part| self.mounts.get(part.as_os_str().to_str()?))
        {
            Some(dir.join(parts.as_path()))
        } else {
            Some(path.to_path_buf())
        }
    }

    /// The captured path of a file on disk, [`Self::source`]'s inverse.
    fn captured(&self, source: &Path) -> Option<PathBuf> {
        if let Some((name, relative)) = self.mounts.iter().find_map(|(name, dir)| {
            source
                .strip_prefix(dir)
                .ok()
                .map(|relative| (name, relative))
        }) {
            return Some(self.app.join(name).join(relative));
        }
        source.starts_with(&self.app).then(|| source.to_path_buf())
    }

    /// The file a relative import in `file` names.
    pub(super) fn relative(&self, file: &Path, spec: &str) -> Option<PathBuf> {
        self.ts_file(&lexical(&file.parent()?.join(spec)))
    }

    /// The file or package a `#...` `package.json` `imports` entry resolves
    /// `spec` to from `file`'s nearest enclosing `package.json`.
    pub(super) fn package_import(
        &self,
        file: &Path,
        spec: &str,
        kind: ImportKind,
    ) -> Option<ResolvedImport> {
        if !spec.starts_with('#') {
            return None;
        }
        let mut dir = file.parent()?;
        while dir.starts_with(&self.app) {
            let manifest = dir.join("package.json");
            if let Some(source) = self
                .source(&manifest)
                .filter(|s| crate::observed_is_file(s))
            {
                let json: Value =
                    serde_json::from_str(&crate::observed_read_to_string(&source).ok()?).ok()?;
                let imports = json.get("imports")?.as_object()?;
                let (value, wildcard) = imports.get(spec).map(|v| (v, None)).or_else(|| {
                    imports
                        .iter()
                        .filter_map(|(key, value)| {
                            if key.matches('*').count() != 1 {
                                return None;
                            }
                            let (prefix, suffix) = key.split_once('*')?;
                            if spec.len() < prefix.len() + suffix.len() {
                                return None;
                            }
                            let matched = spec.strip_prefix(prefix)?.strip_suffix(suffix)?;
                            Some(((prefix.len(), key.len()), value, matched))
                        })
                        .max_by_key(|(rank, _, _)| *rank)
                        .map(|(_, value, matched)| (value, Some(matched)))
                })?;
                return self.resolve_import_target(dir, value, wildcard, kind, 0);
            }
            dir = dir.parent()?;
        }
        None
    }

    fn resolve_import_target(
        &self,
        dir: &Path,
        value: &Value,
        wildcard: Option<&str>,
        kind: ImportKind,
        depth: usize,
    ) -> Option<ResolvedImport> {
        if depth >= 8 {
            return None;
        }
        match value {
            Value::String(raw) => {
                let target = match wildcard {
                    Some(matched) => raw.replacen('*', matched, 1),
                    None => raw.clone(),
                };
                if target.starts_with('.') {
                    self.ts_file(&lexical(&dir.join(target)))
                        .map(ResolvedImport::File)
                } else if !target.is_empty()
                    && !target.starts_with("exact:")
                    && !target.starts_with("node:")
                {
                    Some(ResolvedImport::Package(target))
                } else {
                    None
                }
            }
            Value::Array(items) => items
                .iter()
                .find_map(|item| self.resolve_import_target(dir, item, wildcard, kind, depth + 1)),
            Value::Object(map) => {
                let kind_cond = match kind {
                    ImportKind::Import => "import",
                    ImportKind::Require => "require",
                };
                for cond in ["browser", kind_cond, "default"] {
                    if let Some(sub) = map.get(cond) {
                        if let Some(hit) =
                            self.resolve_import_target(dir, sub, wildcard, kind, depth + 1)
                        {
                            return Some(hit);
                        }
                    }
                }
                None
            }
            _ => None,
        }
    }

    /// The file `tsconfig.json` maps a specifier that is not relative to. The
    /// key that spells the specifier is used, or else the wildcard key with
    /// the longest prefix and, on a tie, the longer key. Its candidates are
    /// tried in order, then `<baseUrl>/<specifier>`, and the first that names
    /// a file wins
    /// (<https://www.typescriptlang.org/docs/handbook/modules/reference.html#paths>).
    pub(super) fn mapped(&self, spec: &str) -> Option<PathBuf> {
        let paths = &self.aliases.paths;
        let mapping = paths.get(spec).map(|paths| (paths, None)).or_else(|| {
            paths
                .iter()
                .filter_map(|(key, paths)| {
                    let (prefix, suffix) = key.split_once('*')?;
                    let wildcard = spec.strip_prefix(prefix)?.strip_suffix(suffix)?;
                    Some(((prefix.len(), key.len()), paths, wildcard))
                })
                .max_by_key(|(rank, _, _)| *rank)
                .map(|(_, paths, wildcard)| (paths, Some(wildcard)))
        });
        if let Some((paths, wildcard)) = mapping {
            for path in paths {
                let base = match wildcard {
                    Some(wildcard) => self
                        .app
                        .join(path.to_string_lossy().replacen('*', wildcard, 1)),
                    None => self.app.join(path),
                };
                let file = self.ts_file(&lexical(&base));
                if file.is_some() {
                    return file;
                }
            }
        }
        self.ts_file(&lexical(&self.aliases.base.as_ref()?.join(spec)))
    }

    /// The file an import of `base` names: as written, with a TypeScript or
    /// JavaScript extension, an emitted `.js`/`.jsx`/`.mjs`/`.cjs` extension
    /// alias, a directory's `package.json` `browser`/`module`/`main` entry, or
    /// a directory's index, applying an enclosing `package.json` `browser` map.
    fn ts_file(&self, base: &Path) -> Option<PathBuf> {
        self.ts_file_inner(base, 0)
    }

    fn ts_file_inner(&self, base: &Path, depth: usize) -> Option<PathBuf> {
        if depth >= 6 {
            return None;
        }
        let text = base.to_string_lossy();
        let mut candidates: Vec<PathBuf> = [
            "", ".ts", ".tsx", ".mts", ".cts", ".js", ".jsx", ".mjs", ".cjs",
        ]
        .iter()
        .map(|e| PathBuf::from(format!("{text}{e}")))
        .collect();
        for (from, to) in [
            (".js", &[".ts", ".tsx"][..]),
            (".jsx", &[".tsx"][..]),
            (".mjs", &[".mts"][..]),
            (".cjs", &[".cts"][..]),
        ] {
            if let Some(stem) = text.strip_suffix(from) {
                candidates.extend(to.iter().map(|ext| PathBuf::from(format!("{stem}{ext}"))));
            }
        }
        if let Some(hit) = candidates.into_iter().find(|path| {
            self.source(path)
                .is_some_and(|s| crate::observed_is_file(&s))
        }) {
            return self.browser_alias(hit, depth);
        }
        // Directory `package.json` `mainFields` (`browser`, `module`, `main`),
        // matching `moduleResolution` in `js/bake/src/__exact_env.mjs`.
        let manifest = base.join("package.json");
        if let Some(source) = self
            .source(&manifest)
            .filter(|s| crate::observed_is_file(s))
        {
            if let Ok(text) = crate::observed_read_to_string(&source) {
                if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
                    for field in ["browser", "module", "main"] {
                        if let Some(entry) = map.get(field).and_then(Value::as_str) {
                            let target = lexical(&base.join(entry));
                            if target != base {
                                if let Some(hit) = self.ts_file_inner(&target, depth + 1) {
                                    return Some(hit);
                                }
                            }
                        }
                    }
                }
            }
        }
        for index in [
            "index.ts",
            "index.tsx",
            "index.mts",
            "index.cts",
            "index.js",
            "index.jsx",
            "index.mjs",
            "index.cjs",
        ] {
            let candidate = base.join(index);
            if self
                .source(&candidate)
                .is_some_and(|s| crate::observed_is_file(&s))
            {
                return self.browser_alias(candidate, depth);
            }
        }
        None
    }

    /// Apply a nearest enclosing `package.json` `"browser": { "./a": "./b" }`
    /// file alias, or drop the file when mapped to `false`.
    fn browser_alias(&self, hit: PathBuf, depth: usize) -> Option<PathBuf> {
        let mut dir = hit.parent()?;
        while dir.starts_with(&self.app) {
            let manifest = dir.join("package.json");
            if let Some(source) = self
                .source(&manifest)
                .filter(|s| crate::observed_is_file(s))
            {
                if let Ok(text) = crate::observed_read_to_string(&source) {
                    if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&text) {
                        if let Some(Value::Object(browser)) = map.get("browser") {
                            if let Ok(rel) = hit.strip_prefix(dir) {
                                let key = format!("./{}", rel.to_string_lossy().replace('\\', "/"));
                                match browser.get(&key) {
                                    Some(Value::Bool(false)) => return None,
                                    Some(Value::String(replacement)) => {
                                        let target = lexical(&dir.join(replacement));
                                        if target != hit {
                                            return self.ts_file_inner(&target, depth + 1);
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
                break;
            }
            dir = dir.parent()?;
        }
        Some(hit)
    }

    /// The app's `tsconfig.json` as [`Aliases`].
    fn read_aliases(&self) -> Option<Aliases> {
        let config = self.read_config(&self.app.join("tsconfig.json"), &mut BTreeSet::new())?;
        let mut paths = BTreeMap::new();
        if let Some((dir, declared)) = config.paths {
            let base = config.base.as_deref().unwrap_or(&dir);
            for (key, values) in declared {
                if key.matches('*').count() > 1 {
                    return None;
                }
                let values = values.as_array().filter(|values| !values.is_empty())?;
                let mut candidates = Vec::new();
                for value in values {
                    let value = value.as_str()?;
                    if Path::new(value).has_root() || value.matches('*').count() > 1 {
                        return None;
                    }
                    let captured = self.captured(&lexical(&base.join(value)))?;
                    candidates.push(captured.strip_prefix(&self.app).ok()?.to_path_buf());
                }
                if let Some(base) = &config.base {
                    self.captured(&lexical(&base.join(&key)))?;
                }
                paths.insert(key, candidates);
            }
        }
        let base = config.base.as_deref().and_then(|base| self.captured(base));
        Some(Aliases { base, paths })
    }

    /// The options of the config at the captured `path` and of what it
    /// `extends`: a later parent's win over an earlier one's, and its own
    /// over both.
    fn read_config(&self, path: &Path, chain: &mut BTreeSet<PathBuf>) -> Option<CompilerOptions> {
        if !chain.insert(path.to_path_buf()) {
            return None;
        }
        let source = self.source(path)?;
        let json = parse_jsonc(&crate::observed_read_to_string(&source).ok()?)?;
        let json = json.as_object()?;
        let dir = self.source(path.parent()?)?;
        let mut options = CompilerOptions::default();
        let parents = match json.get("extends") {
            None => &[],
            Some(Value::Array(parents)) => parents.as_slice(),
            Some(parent) => std::slice::from_ref(parent),
        };
        for parent in parents {
            let parent = parent.as_str().filter(|path| path.starts_with('.'))?;
            let mut target = self.captured(&lexical(&dir.join(parent)))?;
            let exists = self.source(&target).is_some_and(|source| {
                crate::observe_file(&source);
                source.exists()
            });
            if !exists && !target.as_os_str().as_encoded_bytes().ends_with(b".json") {
                target.as_mut_os_string().push(".json");
            }
            let parent = self.read_config(&target, chain)?;
            options.base = parent.base.or(options.base);
            options.paths = parent.paths.or(options.paths);
        }
        if let Some(own) = json.get("compilerOptions").filter(|value| !value.is_null()) {
            let own = own.as_object()?;
            if let Some(base) = own.get("baseUrl") {
                let base = lexical(&dir.join(base.as_str()?));
                self.captured(&base)?;
                options.base = Some(base);
            }
            if let Some(paths) = own.get("paths") {
                options.paths = Some((dir, paths.as_object()?.clone()));
            }
        }
        chain.remove(path);
        Some(options)
    }
}

/// A config's `baseUrl`, on disk, and its `paths` with the directory of the
/// config that sets them.
#[derive(Default)]
struct CompilerOptions {
    base: Option<PathBuf>,
    paths: Option<(PathBuf, Map<String, Value>)>,
}

/// The captured `baseUrl`, and each `paths` key's candidates relative to the
/// app's root, a `*` still in them.
#[derive(Default)]
struct Aliases {
    base: Option<PathBuf>,
    paths: BTreeMap<String, Vec<PathBuf>>,
}

/// `app.json`'s `typescript.sources`, each mount's name and directory, when
/// the bake accepts all of them (`mounts` in `js/bake/src/lib.rs`).
fn read_mounts(app: &Path) -> Option<BTreeMap<String, PathBuf>> {
    // The names that function reserves.
    const RESERVED: &[&str] = &[
        "assets",
        "deck",
        "gpu",
        "fonts",
        "node_modules",
        "target",
        "dist",
        "web",
        "apple",
        "linux",
    ];
    let manifest = app.join("app.json");
    crate::observe_file(&manifest);
    let json: Value = serde_json::from_slice(&std::fs::read(&manifest).ok()?).ok()?;
    let mut mounts: BTreeMap<String, PathBuf> = BTreeMap::new();
    for (name, path) in json.pointer("/typescript/sources")?.as_object()? {
        let valid_name = name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
        if !valid_name || RESERVED.contains(&name.as_str()) {
            return None;
        }
        let path = path
            .as_str()
            .map(Path::new)
            .filter(|path| !path.is_absolute())?;
        let dir = app.join(path).canonicalize().ok()?;
        if !dir.is_dir() || dir.starts_with(app) || app.starts_with(&dir) {
            return None;
        }
        if mounts
            .values()
            .any(|other| dir.starts_with(other) || other.starts_with(&dir))
        {
            return None;
        }
        mounts.insert(name.clone(), dir);
    }
    Some(mounts)
}

/// JSON with `//` and `/* */` comments and trailing commas, as a
/// `tsconfig.json` is written.
fn parse_jsonc(text: &str) -> Option<Value> {
    let mut bytes = text
        .strip_prefix('\u{feff}')
        .unwrap_or(text)
        .bytes()
        .peekable();
    let mut json = Vec::with_capacity(text.len());
    let mut previous = None;
    let mut trailing_comma = None;
    while let Some(byte) = bytes.next() {
        match byte {
            b'/' => {
                match bytes.next()? {
                    b'/' => {
                        for next in bytes.by_ref() {
                            if matches!(next, b'\n' | b'\r') {
                                break;
                            }
                        }
                    }
                    b'*' => loop {
                        if bytes.next()? == b'*' && bytes.next_if_eq(&b'/').is_some() {
                            break;
                        }
                    },
                    _ => return None,
                }
                json.push(b' ');
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {
                json.push(byte);
                continue;
            }
            b']' | b'}' => {
                if let Some(index) = trailing_comma {
                    json[index] = b' ';
                }
            }
            _ => {}
        }
        trailing_comma =
            (byte == b',' && !matches!(previous, Some(b'[' | b'{'))).then_some(json.len());
        previous = Some(byte);
        json.push(byte);
        if byte == b'"' {
            loop {
                let next = bytes.next()?;
                json.push(next);
                match next {
                    b'"' => break,
                    b'\\' => json.push(bytes.next()?),
                    _ => {}
                }
            }
        }
    }
    serde_json::from_slice(&json).ok()
}
