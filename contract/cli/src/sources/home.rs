//! A source's identity (LLP 1121 D15) and the named package that owns its
//! assets (stage 13): where a file is alone, never the route a `use`
//! reached it by.

use super::{name_error, unnamed, Loader, UNNAMED};
use crate::{resolve::Origin, CompileError};
use contract_syntax::Span;
use std::path::{Path, PathBuf};

type Home = (String, Option<(String, PathBuf)>);

/// Entry as named, its real directory when linked out (LLP 1091 D9), and if any app import used it.
pub(super) struct Root {
    pub(super) given: PathBuf,
    pub(super) real: Option<PathBuf>,
    pub(super) used_real: bool,
}

impl Root {
    pub(super) fn new(given: &Path, root_key: &Path, app_root: &Path) -> Self {
        let real = (!root_key.starts_with(app_root))
            .then(|| root_key.parent()?.canonicalize().ok())
            .flatten()
            .filter(|dir| !dir.starts_with(app_root));
        Self {
            given: given.to_path_buf(),
            real,
            used_real: false,
        }
    }
}

impl Loader<'_> {
    /// Name loaded Contract sources once (LLP 1121 D15): component identities, asset owners, `homes`.
    pub(super) fn name_sources(&mut self, root_key: &Path) -> Result<(), Vec<CompileError>> {
        debug_assert!(self.sources.homes.is_empty());
        self.sources.homes.resize(self.units.len(), None);
        let real = self.root.real.as_deref().filter(|_| self.root.used_real);
        self.sources.entry_real_dir = real.map(Path::to_path_buf);
        let mut errors = Vec::new();
        for id in 0..self.units.len() {
            // The entry by `root_key`, saved or not; a later `exact.json` is a module declaration.
            let path = if id == 0 {
                root_key
            } else {
                &self.sources.paths[id]
            };
            if id != 0 && path.file_name().is_some_and(|f| f == "exact.json") {
                continue;
            }
            let origin = &self.sources.origins[id];
            let app_use = id != 0 && *origin == Origin::App;
            debug_assert!(!app_use || real.is_some() || path.starts_with(self.app_root));
            let dir = real.filter(|r| id != 0 && path.starts_with(r));
            let link = || linked_home(&self.root.given, origin, self.app_root).map(|h| (h, None));
            let found = named_home(path, origin, dir.unwrap_or(self.app_root))
                .or_else(|| (id == 0).then(link).flatten());
            let Some((home, owner)) = found else {
                let name = match origin {
                    Origin::Package { name, .. } => name.as_str(),
                    _ => "",
                };
                let span = Span {
                    source_id: id as u32,
                    ..Span::default()
                };
                errors.push(name_error(UNNAMED, unnamed(name), span));
                continue;
            };
            let (package, root) = owner.unzip();
            let root = root.map(|d| d.display().to_string());
            for c in &mut self.units[id].file.components {
                c.params.identity = Some(format!("{home}#{}", c.name));
                c.params.package = package.clone();
                c.params.root = root.clone();
            }
            self.sources.homes[id] = Some(home);
        }
        errors.is_empty().then_some(()).ok_or(errors)
    }
}

/// A source's file as a component's identity names it (LLP 1121 D15),
/// from where the file is alone, never the route a `use` reached it by: a
/// file in a package (the nearest directory above it, below the app's own
/// and no higher than a linked package's root, whose `package.json` has a
/// name: under `node_modules`, linked from elsewhere, or vendored) under
/// the package's name, else the file relative to the app's directory (the
/// root linked into the app's tree, where the link sits). None for a file
/// outside the app in no named package: its place from
/// the app would spell this machine's directories, so it is refused
/// ([`UNNAMED`]).
pub(super) fn home(path: &Path, origin: &Origin, app_root: &Path) -> Option<String> {
    named_home(path, origin, app_root).map(|(home, _)| home)
}

/// [`home`], and the named package it is under, by its name and directory:
/// the package that owns the file's assets (LLP 1121 stage 13 round 2,
/// Astra 1), a vendored package's own whichever route reached it; none for
/// the app's own file.
pub(super) fn named_home(path: &Path, origin: &Origin, app_root: &Path) -> Option<Home> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let app = app_root
        .canonicalize()
        .unwrap_or_else(|_| app_root.to_path_buf());
    let relative = |root: &Path| {
        path.strip_prefix(root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
    };
    let named = |root: &Path| {
        std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|m| m["name"].as_str().map(str::to_string))
    };
    // A directory above a linked package's root is none of the package's.
    let root = match origin {
        Origin::Package { root, .. } => Some(root.as_path()),
        _ => None,
    };
    for dir in path.ancestors().skip(1) {
        // The app's own directory and those above it are no package of it,
        // unless the package holds the app (a package's own test app).
        let ours = root.is_some_and(|r| dir.starts_with(r));
        if !ours && app.starts_with(dir) {
            break;
        }
        if let (Some(name), Some(rest)) = (named(dir), relative(dir)) {
            let home = format!("{name}/{rest}");
            return Some((home, Some((name, dir.to_path_buf()))));
        }
        if root == Some(dir) {
            break;
        }
    }
    if let Some(rest) = relative(&app) {
        return Some((rest, None));
    }
    match origin {
        Origin::Builtin => Some((path.to_string_lossy().into_owned(), None)),
        _ => None,
    }
}

/// [`home`] for the root file linked into the app's tree from elsewhere
/// (conform's corpus fixtures: `conformance/tabs.contract`, a link to the
/// corpus's), by `given`, the path it was named by: the app's own, named
/// where the link sits. None for a package's file, or a link outside. A
/// file a `use` reaches is its canonical path's, named from the entry's
/// real directory when it is inside it and an app's relative `use` or
/// `members` line needed that directory (`Loader::name_sources`).
pub(super) fn linked_home(given: &Path, origin: &Origin, app_root: &Path) -> Option<String> {
    if matches!(origin, Origin::Package { .. }) {
        return None;
    }
    let app = app_root.canonicalize().ok()?;
    // A bare file name's directory is the working one, as `app_root`'s is.
    let dir = given.parent().filter(|d| !d.as_os_str().is_empty());
    let dir = dir.unwrap_or(Path::new(".")).canonicalize().ok()?;
    let at = dir.join(given.file_name()?);
    at.strip_prefix(&app)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}
