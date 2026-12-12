//! Canonical `app:/` storage paths and host-root resolution.
//!
//! An `app:/` path names a file or directory beneath one of the app's three
//! host-supplied storage roots (`app:/data`, `app:/cache`, `app:/tmp`). Every
//! path is validated with the same strict cross-platform rules so grant
//! matching and native opens agree on every operating system.

use std::fmt;
use std::path::{Component, Path, PathBuf};

/// Maximum UTF-8 byte length of an `app:/` path.
pub const MAX_APP_PATH_BYTES: usize = 4096;

/// One of the three storage roots beneath `app:/`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AppRoot {
    /// Persistent application data (`app:/data`).
    Data,
    /// Evictable cache storage (`app:/cache`).
    Cache,
    /// Temporary files (`app:/tmp`).
    Tmp,
}

impl AppRoot {
    /// Parse a root segment (`"data"`, `"cache"`, or `"tmp"`).
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "data" => Some(Self::Data),
            "cache" => Some(Self::Cache),
            "tmp" => Some(Self::Tmp),
            _ => None,
        }
    }

    /// The canonical segment name for this root.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Cache => "cache",
            Self::Tmp => "tmp",
        }
    }

    /// Zero-based index in `[data, cache, tmp]` order.
    pub const fn index(self) -> usize {
        match self {
            Self::Data => 0,
            Self::Cache => 1,
            Self::Tmp => 2,
        }
    }
}

/// Why an `app:/` path could not be parsed or resolved under [`StorageRoots`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppPathError {
    /// The path exceeds [`MAX_APP_PATH_BYTES`].
    TooLong,
    /// The path does not start with the exact `app:/` prefix.
    MissingScheme,
    /// The first segment is not `data`, `cache`, or `tmp`.
    UnknownRoot,
    /// A file path named only a root directory (`app:/data`) with no file segment.
    EmptyPath,
    /// A file path ended with `/`.
    TrailingSlash,
    /// A path segment is empty, traversal (`.` / `..`), reserved, or invalid on a supported OS.
    InvalidComponent,
    /// An existing component beneath the storage root is a symbolic link.
    Symlink,
    /// An existing intermediate component (or target directory) is not a directory.
    NotADirectory,
    /// A host filesystem inspection failed with an unexpected I/O error.
    Io(std::io::ErrorKind),
}

impl fmt::Display for AppPathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong => write!(f, "app:/ path exceeds {MAX_APP_PATH_BYTES} bytes"),
            Self::MissingScheme => f.write_str("path must start with `app:/`"),
            Self::UnknownRoot => f.write_str("app:/ root must be `data`, `cache`, or `tmp`"),
            Self::EmptyPath => f.write_str("app:/ file path must name a file below its root"),
            Self::TrailingSlash => f.write_str("app:/ file path must not end with `/`"),
            Self::InvalidComponent => f.write_str("app:/ path contains an invalid component"),
            Self::Symlink => f.write_str("app:/ path traverses or names a symbolic link"),
            Self::NotADirectory => f.write_str("app:/ path traverses a non-directory component"),
            Self::Io(kind) => write!(f, "app:/ path check failed ({kind:?})"),
        }
    }
}

impl std::error::Error for AppPathError {}

/// A validated canonical `app:/` path split into its [`AppRoot`] and relative
/// path components.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AppPath {
    root: AppRoot,
    components: Vec<String>,
}

impl AppPath {
    /// The storage root (`data`, `cache`, or `tmp`).
    pub const fn root(&self) -> AppRoot {
        self.root
    }

    /// Validated path components beneath the storage root (empty only for a
    /// root directory parsed by [`parse_app_dir`]).
    pub fn components(&self) -> &[String] {
        &self.components
    }

    /// The canonical `app:/<root>/…` spelling.
    pub fn canonical(&self) -> String {
        let mut out = String::from("app:/");
        out.push_str(self.root.name());
        for part in &self.components {
            out.push('/');
            out.push_str(part);
        }
        out
    }

    /// Lexically join this validated path onto its root in `roots` without
    /// touching the filesystem.
    pub fn join_under(&self, roots: &StorageRoots) -> PathBuf {
        let mut path = roots.root_dir(self.root).to_path_buf();
        for part in &self.components {
            path.push(part);
        }
        path
    }
}

/// Validate a single `app:/` component with this platform's storage rules.
///
/// Rejects empty segments, `.` and `..`, `/`, NUL, and any component
/// `std::path::Path` does not classify as a single `Component::Normal`. On
/// Windows, also enforces Windows path component restrictions (matching
/// `AppDirectories` in `ibex2`). `.exact-staging` is reserved only directly
/// beneath an app root, checked by [`parse_app_path`] and [`parse_app_dir`].
/// Percent signs (`%`) are treated literally and never URL-decoded.
pub fn validate_component(part: &str) -> Result<(), AppPathError> {
    validate_component_for(part, cfg!(windows))
}

fn validate_component_for(part: &str, windows: bool) -> Result<(), AppPathError> {
    if windows {
        exact_grants::WindowsPath::validate_component(part)
            .map_err(|_| AppPathError::InvalidComponent)?;
    } else if part.is_empty() || part == "." || part == ".." || part.contains(['/', '\0']) {
        return Err(AppPathError::InvalidComponent);
    }
    let mut components = Path::new(part).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(AppPathError::InvalidComponent),
    }
}

fn parse_components(tail: &str) -> Result<Vec<String>, AppPathError> {
    let mut components = Vec::new();
    for (depth, part) in tail.split('/').enumerate() {
        if depth == 0 && part.eq_ignore_ascii_case(".exact-staging") {
            return Err(AppPathError::InvalidComponent);
        }
        validate_component(part)?;
        components.push(part.to_string());
    }
    Ok(components)
}

/// Parse and validate a strict `app:/` file path (`app:/<root>/<file…>`).
///
/// Requires the exact `app:/` prefix, a known root (`data`, `cache`, or `tmp`),
/// at least one component beneath the root, no trailing `/`, and no empty
/// (`//`) or invalid segments.
pub fn parse_app_path(path: &str) -> Result<AppPath, AppPathError> {
    if path.len() > MAX_APP_PATH_BYTES {
        return Err(AppPathError::TooLong);
    }
    let rest = path
        .strip_prefix("app:/")
        .ok_or(AppPathError::MissingScheme)?;
    if path.ends_with('/') {
        return Err(AppPathError::TrailingSlash);
    }
    let (root_name, tail) = match rest.split_once('/') {
        Some(pair) => pair,
        None => {
            return if AppRoot::parse(rest).is_some() {
                Err(AppPathError::EmptyPath)
            } else {
                Err(AppPathError::UnknownRoot)
            };
        }
    };
    let root = AppRoot::parse(root_name).ok_or(AppPathError::UnknownRoot)?;
    let components = parse_components(tail)?;
    Ok(AppPath { root, components })
}

/// Parse and validate a strict `app:/` directory path (`app:/<root>` or
/// `app:/<root>/<dir…>`). A single trailing `/` is accepted.
pub fn parse_app_dir(path: &str) -> Result<AppPath, AppPathError> {
    if path.len() > MAX_APP_PATH_BYTES {
        return Err(AppPathError::TooLong);
    }
    let stripped = path.strip_suffix('/').unwrap_or(path);
    if stripped.ends_with('/') {
        return Err(AppPathError::InvalidComponent);
    }
    let rest = stripped
        .strip_prefix("app:/")
        .ok_or(AppPathError::MissingScheme)?;
    match rest.split_once('/') {
        None => {
            let root = AppRoot::parse(rest).ok_or(AppPathError::UnknownRoot)?;
            Ok(AppPath {
                root,
                components: Vec::new(),
            })
        }
        Some((root_name, tail)) => {
            let root = AppRoot::parse(root_name).ok_or(AppPathError::UnknownRoot)?;
            let components = parse_components(tail)?;
            Ok(AppPath { root, components })
        }
    }
}

/// Shared `canvas_capture` path check (LLP 1056 D9): uses [`AppRoot`] and
/// [`MAX_APP_PATH_BYTES`] while preserving `AppDirectories`' repeated-slash
/// normalization that `host/web-js/canvas-capture.js` mirrors.
pub(crate) fn is_capture_app_path(path: &str) -> bool {
    if path.len() > MAX_APP_PATH_BYTES || path.ends_with('/') {
        return false;
    }
    let Some(rest) = path.strip_prefix("app:/") else {
        return false;
    };
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let Some(root) = parts.next() else {
        return false;
    };
    if AppRoot::parse(root).is_none() {
        return false;
    }
    let mut any = false;
    for part in parts {
        any = true;
        if matches!(part, "." | "..") || part.contains('\0') {
            return false;
        }
    }
    any
}

/// Native storage roots handed to a [`crate::DataSource`] via
/// [`crate::DataSource::configure_storage`].
///
/// Construction performs zero filesystem I/O. On Wasm targets (where native
/// paths do not exist), use `exact_data::storage::request` instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageRoots {
    data: PathBuf,
    cache: PathBuf,
    tmp: PathBuf,
}

impl StorageRoots {
    /// Store the host-supplied `data`, `cache`, and `tmp` root directories
    /// without performing any filesystem I/O.
    pub fn new(
        data: impl Into<PathBuf>,
        cache: impl Into<PathBuf>,
        tmp: impl Into<PathBuf>,
    ) -> Self {
        Self {
            data: data.into(),
            cache: cache.into(),
            tmp: tmp.into(),
        }
    }

    /// The host directory corresponding to `root`.
    pub fn root_dir(&self, root: AppRoot) -> &Path {
        match root {
            AppRoot::Data => &self.data,
            AppRoot::Cache => &self.cache,
            AppRoot::Tmp => &self.tmp,
        }
    }

    /// Resolve a strict `app:/` file path to a host [`PathBuf`] beneath its
    /// storage root, refusing any existing symbolic link or non-directory
    /// intermediate beneath the root.
    ///
    /// Symlinks in the host-supplied root directory itself (such as macOS
    /// `/var` → `/private/var`) are allowed; any symlink at or below the root
    /// is refused. Because returning a [`PathBuf`] cannot eliminate TOCTOU
    /// races between resolution and a later open, prefer handle-based helpers
    /// (`exact_data::storage::open_read` / `write_atomic`) whenever an external
    /// API does not require a path.
    pub fn resolve(&self, path: &str) -> Result<PathBuf, AppPathError> {
        let parsed = parse_app_path(path)?;
        self.resolve_parsed(&parsed, false)
    }

    /// Resolve a strict `app:/` directory path (`app:/<root>` or a descendant)
    /// to a host [`PathBuf`], refusing existing symbolic links and refusing an
    /// existing non-directory at any component (including the final one).
    pub fn resolve_dir(&self, path: &str) -> Result<PathBuf, AppPathError> {
        let parsed = parse_app_dir(path)?;
        self.resolve_parsed(&parsed, true)
    }

    fn resolve_parsed(&self, parsed: &AppPath, must_be_dir: bool) -> Result<PathBuf, AppPathError> {
        let mut at = self.root_dir(parsed.root).to_path_buf();
        // Follow symlinks in the host-supplied root itself (e.g. /var -> /private/var).
        match std::fs::metadata(&at) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(AppPathError::NotADirectory),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                for part in &parsed.components {
                    at.push(part);
                }
                return Ok(at);
            }
            Err(e) => return Err(AppPathError::Io(e.kind())),
        }
        let last = parsed.components.len().saturating_sub(1);
        for (i, part) in parsed.components.iter().enumerate() {
            at.push(part);
            match std::fs::symlink_metadata(&at) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        return Err(AppPathError::Symlink);
                    }
                    let need_dir = must_be_dir || i < last;
                    if need_dir && !meta.is_dir() {
                        return Err(AppPathError::NotADirectory);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    for rest in &parsed.components[i + 1..] {
                        at.push(rest);
                    }
                    return Ok(at);
                }
                Err(e) => return Err(AppPathError::Io(e.kind())),
            }
        }
        Ok(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strict_app_path_admits_canonical_paths_and_rejects_traversal_and_os_hazards() {
        for (input, root, parts) in [
            ("app:/data/notes.json", AppRoot::Data, &["notes.json"][..]),
            (
                "app:/cache/img/thumb-1.png",
                AppRoot::Cache,
                &["img", "thumb-1.png"][..],
            ),
            ("app:/tmp/.hidden", AppRoot::Tmp, &[".hidden"][..]),
            ("app:/tmp/..png", AppRoot::Tmp, &["..png"][..]),
            ("app:/data/100%25.txt", AppRoot::Data, &["100%25.txt"][..]),
            ("app:/data/café.txt", AppRoot::Data, &["café.txt"][..]),
            // `.exact-staging` is reserved only directly beneath a root.
            (
                "app:/data/sub/.exact-staging",
                AppRoot::Data,
                &["sub", ".exact-staging"][..],
            ),
            (
                "app:/data/sub/.EXACT-STAGING/x",
                AppRoot::Data,
                &["sub", ".EXACT-STAGING", "x"][..],
            ),
        ] {
            let parsed = parse_app_path(input).unwrap_or_else(|e| panic!("{input}: {e}"));
            assert_eq!(parsed.root(), root);
            assert_eq!(parsed.components(), parts);
            assert_eq!(parsed.canonical(), input);
        }

        // Unix storage admits names Windows cannot hold (colons, trailing dots, device names).
        #[cfg(not(windows))]
        for unix_ok in [
            "app:/data/a:b.txt",
            "app:/data/a\\b.txt",
            "app:/data/trailing.",
            "app:/data/CON",
            "app:/data/NUL.json",
        ] {
            assert!(
                parse_app_path(unix_ok).is_ok(),
                "Unix should allow {unix_ok:?}"
            );
        }

        for bad in [
            "",
            "/etc/passwd",
            "doc:/1/file.txt",
            "app:data/file.txt",
            "app://data/file.txt",
            "app:/other/file.txt",
            "app:/data",
            "app:/data/",
            "app:/data/file.txt/",
            "app:/data//file.txt",
            "app:/data/./file.txt",
            "app:/data/../secret.txt",
            "app:/data/a/..",
            "app:/data/a\0b.txt",
            "app:/data/.exact-staging",
            "app:/data/.exact-staging/x",
            "app:/data/.EXACT-STAGING/x",
        ] {
            assert!(parse_app_path(bad).is_err(), "should reject {bad:?}");
        }

        for win_bad in [
            "a\\b.txt",
            "a:b.txt",
            "a\nb.txt",
            "file?.txt",
            "file*.txt",
            "trailing.",
            "trailing ",
            "CON",
            "con.txt",
            "NUL.json",
            "COM1",
            "LPT9.log",
        ] {
            assert!(
                validate_component_for(win_bad, true).is_err(),
                "Windows should reject {win_bad:?}"
            );
        }

        // Directories accept root and single trailing slash, but reject double slashes.
        let dir = parse_app_dir("app:/tmp").unwrap();
        assert_eq!(dir.root(), AppRoot::Tmp);
        assert!(dir.components().is_empty());
        assert_eq!(dir.canonical(), "app:/tmp");
        assert_eq!(
            parse_app_dir("app:/tmp/sub/").unwrap().canonical(),
            "app:/tmp/sub"
        );
        assert_eq!(
            parse_app_dir("app:/tmp/sub/.exact-staging/")
                .unwrap()
                .canonical(),
            "app:/tmp/sub/.exact-staging"
        );
        assert!(parse_app_dir("app:/").is_err());
        assert!(parse_app_dir("app:/tmp//").is_err());
        assert!(parse_app_dir("app:/tmp/../data").is_err());
        assert!(parse_app_dir("app:/data/.exact-staging").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn storage_roots_resolve_refuses_symlinks_below_root_but_allows_symlinked_root() {
        let base = std::env::temp_dir().join(format!("exact-storage-roots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let real_data = base.join("real/data");
        let link_data = base.join("link-data");
        let outside = base.join("outside");
        std::fs::create_dir_all(real_data.join("sub")).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(real_data.join("sub/ok.txt"), "ok").unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        std::os::unix::fs::symlink(&real_data, &link_data).unwrap();
        std::os::unix::fs::symlink(outside.join("secret.txt"), real_data.join("escape.txt"))
            .unwrap();
        std::os::unix::fs::symlink(&outside, real_data.join("linked-dir")).unwrap();

        // Construction does zero I/O (cache and tmp do not exist yet).
        let roots = StorageRoots::new(&link_data, base.join("cache"), base.join("tmp"));
        assert_eq!(
            roots.resolve("app:/data/sub/ok.txt").unwrap(),
            link_data.join("sub/ok.txt")
        );
        assert_eq!(
            roots.resolve("app:/tmp/new/file.bin").unwrap(),
            base.join("tmp/new/file.bin")
        );
        assert_eq!(
            roots.resolve("app:/data/escape.txt"),
            Err(AppPathError::Symlink)
        );
        assert_eq!(
            roots.resolve("app:/data/linked-dir/secret.txt"),
            Err(AppPathError::Symlink)
        );
        assert_eq!(
            roots.resolve("app:/data/sub/ok.txt/child"),
            Err(AppPathError::NotADirectory)
        );
        assert_eq!(
            roots.resolve_dir("app:/data/sub/ok.txt"),
            Err(AppPathError::NotADirectory)
        );
        assert_eq!(
            roots.resolve_dir("app:/data/sub/").unwrap(),
            link_data.join("sub")
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
