//! Loading the file a `use` or a `members` line resolved to.

use super::{contract_text, name_error, Loader, Unit};
use crate::resolve::Resolved;
use crate::CompileError;
use contract_syntax::Span;
use std::path::Path;

impl Loader<'_> {
    /// Entry point for [`super::load_partial_with`]: run the loader and, on a
    /// post-parse loader refusal, still check `data-*` words against `manifest_dir`.
    pub(super) fn run_partial(
        path: &Path,
        src: &str,
        app_root: &Path,
        manifest_dir: Option<&Path>,
        refused: &mut super::Refused,
        visit: Option<super::ViewVisitor<'_>>,
        frame: Option<&Path>,
    ) -> Result<(contract_syntax::File, super::Sources), Vec<CompileError>> {
        #[cfg(test)]
        super::LOADS.with(|loads| loads.set(loads.get() + 1));
        let root_key = path.canonicalize().unwrap_or_else(|_| {
            path.file_name()
                .map(|name| app_root.join(name))
                .unwrap_or_else(|| app_root.to_path_buf())
        });
        let mut loader = Loader::new(app_root, path, path.to_path_buf(), src, &root_key);
        loader.view_ranges = visit.is_some();
        let loaded = loader.load_all(path, src, root_key, visit, frame);
        if loaded.is_err() {
            if let Some(dir) = manifest_dir.filter(|_| !loader.refused.whole) {
                crate::native::check_undeclared_data(
                    loader.units.iter().map(|u| &u.file),
                    dir,
                    &loader.sources,
                    &mut loader.refused.data_words,
                );
            }
        }
        *refused = std::mem::take(&mut loader.refused);
        loaded.map(|file| (file, loader.sources))
    }

    /// Load the app first so a frame importing its root gets the same declarations
    /// and source identities as the app. Each entry has its own import stack.
    pub(super) fn load_entries(
        &mut self,
        root: &Path,
        src: &str,
        frame: Option<&Path>,
    ) -> Result<(), Vec<CompileError>> {
        self.load_source(root, src, 0)?;
        let Some(frame) = frame else { return Ok(()) };
        let refused = |message| {
            vec![CompileError {
                file: Some(frame.into()),
                ..name_error("contract-frame-path", message, Span::point(1, 1))
            }]
        };
        let key = frame
            .canonicalize()
            .map_err(|e| refused(format!("{}: {e}", frame.display())))?;
        let owner = if key.starts_with(self.app_root) {
            Some(self.app_root)
        } else {
            self.root
                .real
                .as_deref()
                .filter(|real| key.starts_with(real))
        };
        if key.extension().is_none_or(|ext| ext != "contract")
            || key == root
            || owner.is_none_or(|owner| {
                key.ancestors()
                    .skip(1)
                    .take_while(|dir| *dir != owner)
                    .any(|dir| {
                        dir.ends_with("node_modules")
                            || dir.join("app.json").is_file()
                            || dir.join("package.json").is_file()
                    })
            })
        {
            return Err(refused(
                "a frame must be a separate Contract file owned by the app".into(),
            ));
        }
        self.sources.consulted.push(frame.to_owned());
        self.cache.insert(root.to_owned(), 0);
        self.active.pop();
        let unit = self.load_resolved(
            Resolved {
                key,
                origin: crate::Origin::App,
                builtin: None,
            },
            "frame",
            Span::point(1, 1),
        )?;
        self.entry = unit;
        let file = &self.units[unit].file;
        if let Some(span) = file
            .theme
            .as_ref()
            .map(|t| t.span)
            .or_else(|| file.sources.first().map(|s| s.span))
        {
            return Err(vec![name_error(
                "contract-frame-declaration",
                "declare the app's theme and data sources in app.contract".into(),
                span,
            )]);
        }
        if file.components.is_empty() {
            return Err(vec![name_error(
                "analyze-no-component",
                "a frame needs a component".into(),
                Span {
                    source_id: unit as u32,
                    ..Span::point(1, 1)
                },
            )]);
        }
        Ok(())
    }

    /// The unit of the file `resolved` names, loaded and linked unless an
    /// earlier line loaded it. `described` is the line as a refusal names
    /// it, and `span` where it is written.
    pub(super) fn load_resolved(
        &mut self,
        resolved: Resolved,
        described: &str,
        span: Span,
    ) -> Result<usize, Vec<CompileError>> {
        let key = resolved.key;
        if self.active.contains(&key) {
            return Err(vec![name_error(
                "contract-use-cycle",
                format!("{described} returns to a file already being loaded"),
                span,
            )]);
        }
        if resolved.origin == crate::Origin::App && !key.starts_with(self.app_root) {
            debug_assert!(self.root.real.as_ref().is_some_and(|r| key.starts_with(r)));
            self.root.used_real = true;
        }
        if let Some(&used) = self.cache.get(&key) {
            return Ok(used);
        }
        let (used_src, used_digest): (std::sync::Arc<str>, String) = match resolved.builtin {
            Some(text) => (std::sync::Arc::from(text), digest(text)),
            None => match contract_text(&key) {
                Some(text) => {
                    let sha = digest(&text);
                    (std::sync::Arc::from(text), sha)
                }
                None => super::parse_cache::read_with_digest(&key).map_err(|e| {
                    vec![name_error(
                        "contract-use-unreadable",
                        format!("{described}: {}: {e}", key.display()),
                        span,
                    )]
                })?,
            },
        };
        let used = self.sources.paths.len();
        self.sources.paths.push(key.clone());
        self.sources.origins.push(resolved.origin.clone());
        self.sources.digests.push(used_digest);
        self.sources.texts.push(std::sync::Arc::clone(&used_src));
        self.active.push(key.clone());
        if key.file_name().is_some_and(|f| f == "exact.json") {
            // A package's module declaration (LLP 1133.001), whose
            // `use`s name its implementations' files.
            let file = crate::declaration::read(
                &key,
                &used_src,
                used as u32,
                &resolved.origin,
                &mut self.sources.consulted,
            )
            .map_err(|(id, message)| {
                vec![name_error(id, format!("{described}: {message}"), span)]
            })?;
            // One package declares a member of a name (LLP 1133.014 D10 item 1).
            let member = |m: &contract_syntax::ModuleDecl| {
                let sub: serde_json::Value =
                    serde_json::from_str(&m.substitute).unwrap_or_default();
                Some((sub["memberOf"].as_str()?.to_owned(), m.declared.clone()))
            };
            for m in &file.modules {
                let Some(ours) = member(m) else { continue };
                let twice = (self.units.iter().flat_map(|u| &u.file.modules))
                    .find(|o| o.package != m.package && member(o).as_ref() == Some(&ours));
                if let Some(other) = twice {
                    return Err(vec![name_error(
                        "module-member-twice",
                        format!(
                            "{described}: `{}` on `{}` is declared by both {} and {}; an app binds one",
                            ours.1, ours.0, other.package, m.package
                        ),
                        span,
                    )]);
                }
            }
            self.units.push(Unit {
                file,
                targets: Vec::new(),
                parts: Vec::new(),
            });
            self.link(&key, used)?;
        } else {
            self.load_source(&key, &used_src, used as u32)?;
        }
        self.active.pop();
        self.cache.insert(key, used);
        Ok(used)
    }
}

/// The SHA-256 of a source's text, hex.
pub(super) fn digest(text: &str) -> String {
    use sha2::{Digest, Sha256};
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = Sha256::digest(text.as_bytes());
    let mut out = String::with_capacity(64);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

#[cfg(test)]
impl super::Sources {
    pub(crate) fn empty() -> Self {
        Self {
            real_dir: None,
            frame_components: None,
            paths: Vec::new(),
            origins: Vec::new(),
            entry_real_dir: None,
            imports: Vec::new(),
            packages: Vec::new(),
            consulted: Vec::new(),
            digests: Vec::new(),
            homes: Vec::new(),
            texts: Vec::new(),
            motion: Vec::new(),
            var_fallbacks: Vec::new(),
            var_undeclared: Vec::new(),
        }
    }
}
