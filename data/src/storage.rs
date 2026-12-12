//! Portable storage requests and canonical native `app:/` path helpers
//! (LLP 1027.001 D2).
pub use exact_runner::storage::{
    parse_app_dir, parse_app_path, validate_component, AppPath, AppPathError, AppRoot,
    StorageRoots, MAX_APP_PATH_BYTES,
};
use exact_runner::{Outcome, Request};
use serde_json::{json, Value};

#[cfg(not(target_arch = "wasm32"))]
fn app_path_io_error(err: AppPathError) -> std::io::Error {
    let kind = match err {
        AppPathError::Symlink => std::io::ErrorKind::PermissionDenied,
        AppPathError::NotADirectory => std::io::ErrorKind::NotADirectory,
        AppPathError::Io(k) => k,
        _ => std::io::ErrorKind::InvalidInput,
    };
    std::io::Error::new(kind, err)
}

/// Open an existing regular file at a strict `app:/` path beneath `roots`
/// without following symbolic links below the host-supplied root directory.
///
/// Native-only: Wasm data modules perform storage via [`request`].
#[cfg(not(target_arch = "wasm32"))]
pub fn open_read(roots: &StorageRoots, path: &str) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        let parsed = parse_app_path(path).map_err(app_path_io_error)?;
        open_read_unix(roots.root_dir(parsed.root()), parsed.components())
    }
    #[cfg(not(unix))]
    {
        let resolved = roots.resolve(path).map_err(app_path_io_error)?;
        let meta = std::fs::symlink_metadata(&resolved)?;
        if meta.file_type().is_symlink() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                AppPathError::Symlink,
            ));
        }
        if !meta.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "app:/ path is not a regular file",
            ));
        }
        std::fs::OpenOptions::new().read(true).open(&resolved)
    }
}

/// Atomically write `bytes` to a strict `app:/` file path beneath `roots`,
/// creating missing subdirectories and refusing any symbolic link below the
/// host-supplied root directory.
///
/// Native-only: Wasm data modules perform storage via [`request`].
#[cfg(not(target_arch = "wasm32"))]
pub fn write_atomic(roots: &StorageRoots, path: &str, bytes: &[u8]) -> std::io::Result<()> {
    let parsed = parse_app_path(path).map_err(app_path_io_error)?;
    #[cfg(unix)]
    {
        write_atomic_unix(roots.root_dir(parsed.root()), parsed.components(), bytes)
    }
    #[cfg(not(unix))]
    {
        use std::io::Write;
        let root_dir = roots.root_dir(parsed.root());
        std::fs::create_dir_all(root_dir)?;
        let resolved = roots.resolve(path).map_err(app_path_io_error)?;
        let parent = resolved.parent().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing parent")
        })?;
        std::fs::create_dir_all(parent)?;
        if let Ok(meta) = std::fs::symlink_metadata(&resolved) {
            if meta.file_type().is_symlink() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    AppPathError::Symlink,
                ));
            }
            if meta.is_dir() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::IsADirectory,
                    "cannot overwrite a directory",
                ));
            }
        }
        let staged = parent.join(staging_name()?);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&staged)?;
            file.write_all(bytes)?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&staged, &resolved)
        })();
        if write_result.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        write_result
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn staging_name() -> std::io::Result<String> {
    let mut rand = [0u8; 12];
    getrandom::fill(&mut rand)
        .map_err(|e| std::io::Error::other(format!("entropy unavailable: {e}")))?;
    let mut hex = String::with_capacity(14 + rand.len() * 2);
    hex.push_str(".exact-atomic-");
    for byte in rand {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    Ok(hex)
}

#[cfg(unix)]
fn c_component(part: &str) -> std::io::Result<std::ffi::CString> {
    std::ffi::CString::new(part)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in path"))
}

#[cfg(unix)]
fn open_dir_root_unix(root: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    // Allow symlinks in the host-supplied root itself (e.g. /var -> /private/var).
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(root)
}

#[cfg(unix)]
pub(crate) fn openat_unix(
    dir: &std::fs::File,
    name: &str,
    flags: i32,
    mode: u32,
) -> std::io::Result<std::fs::File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let cname = c_component(name)?;
    // SAFETY: `dir` is an open directory fd and `cname` is a NUL-terminated string.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            cname.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            mode,
        )
    };
    if fd < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        // SAFETY: `fd` was just returned as a fresh owned file descriptor by `openat`.
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }
}

#[cfg(unix)]
pub(crate) fn mkdir_open_unix(dir: &std::fs::File, name: &str) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    let cname = c_component(name)?;
    // SAFETY: `dir` is an open directory fd and `cname` is NUL-terminated.
    if unsafe { libc::mkdirat(dir.as_raw_fd(), cname.as_ptr(), 0o700) } != 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(err);
        }
    }
    openat_unix(dir, name, libc::O_RDONLY | libc::O_DIRECTORY, 0)
}

#[cfg(unix)]
pub(crate) fn fstatat_unix(dir: &std::fs::File, name: &str) -> std::io::Result<libc::stat> {
    use std::os::fd::AsRawFd;
    let cname = c_component(name)?;
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `dir` is open, `cname` is NUL-terminated, and `stat` is writable.
    if unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            cname.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: `fstatat` returned 0 and initialized `stat`.
    Ok(unsafe { stat.assume_init() })
}

#[cfg(unix)]
fn open_read_unix(root: &std::path::Path, components: &[String]) -> std::io::Result<std::fs::File> {
    let (leaf, parents) = components.split_last().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, AppPathError::EmptyPath)
    })?;
    let mut dir = open_dir_root_unix(root)?;
    for part in parents {
        dir = openat_unix(&dir, part, libc::O_RDONLY | libc::O_DIRECTORY, 0)?;
    }
    let file = openat_unix(&dir, leaf, libc::O_RDONLY, 0)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "app:/ path is not a regular file",
        ));
    }
    Ok(file)
}

#[cfg(unix)]
fn write_atomic_unix(
    root: &std::path::Path,
    components: &[String],
    bytes: &[u8],
) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let (leaf, parents) = components.split_last().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, AppPathError::EmptyPath)
    })?;
    std::fs::create_dir_all(root)?;
    let mut dir = open_dir_root_unix(root)?;
    for part in parents {
        dir = mkdir_open_unix(&dir, part)?;
    }
    let leaf_c = c_component(leaf)?;
    // Refuse replacing an existing symlink or directory at the target leaf.
    if let Ok(stat) = fstatat_unix(&dir, leaf) {
        #[allow(clippy::unnecessary_cast)]
        let kind = (stat.st_mode as libc::mode_t) & libc::S_IFMT;
        if kind == libc::S_IFLNK {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                AppPathError::Symlink,
            ));
        }
        if kind == libc::S_IFDIR {
            return Err(std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "cannot overwrite a directory",
            ));
        }
    }
    let staged = staging_name()?;
    let staged_c = c_component(&staged)?;
    let mut file = openat_unix(
        &dir,
        &staged,
        libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        0o600,
    )?;
    let write_result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        // SAFETY: `dir` is an open directory fd and both names are NUL-terminated.
        if unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                staged_c.as_ptr(),
                dir.as_raw_fd(),
                leaf_c.as_ptr(),
            )
        } != 0
        {
            return Err(std::io::Error::last_os_error());
        }
        let _ = dir.sync_all();
        Ok(())
    })();
    if write_result.is_err() {
        // SAFETY: `dir` is open and `staged_c` is NUL-terminated.
        unsafe {
            libc::unlinkat(dir.as_raw_fd(), staged_c.as_ptr(), 0);
        }
    }
    write_result
}

/// Bounded serialized request/result, including byte representation overhead.
pub const MAX_BYTES: usize = exact_runner::MAX_HOST_WORK_BYTES;
/// Encode a storage operation. Validation occurs before the host performs effects.
pub fn request(op: &str, args: Value) -> Request {
    Request::storage(serde_json::to_vec(&json!({"version":1,"op":op,"args":args})).unwrap())
}
/// Decode the dedicated outcome, preserving the host's failure diagnostic.
pub fn response(outcome: Outcome) -> Result<Value, String> {
    match outcome {
        Outcome::Storage(bytes) if bytes.len() <= MAX_BYTES => {
            let value: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            if let Some(error) = value.get("error").and_then(Value::as_str) {
                Err(error.into())
            } else {
                Ok(value)
            }
        }
        Outcome::Failed { message, .. } => Err(message),
        _ => Err("expected a bounded storage result".into()),
    }
}
/// Source scopes can only select exact grant declarations already admitted by
/// their containing app. URI/path matching itself remains the host's authority.
pub fn scope<'a>(admitted: &'a str, requested: Option<&'a str>) -> Result<&'a str, String> {
    let Some(requested) = requested else {
        return Ok(admitted);
    };
    let lines: Vec<_> = admitted
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if requested
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|line| !lines.contains(&line))
    {
        return Err("source scope exceeds the app's admitted grants".into());
    }
    Ok(requested)
}

/// Native file stores use this scope for persisted root state (LLP 1116 D5).
pub const PERSISTED_SCOPE: &str = "exact.state";

type WindowSeed = Vec<(String, Vec<u8>)>;
static FIRST_WINDOW: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, WindowSeed>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Claim the named drive's authored window state for its first boot.
pub fn take_window_seed(tree: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let fixture = FIRST_WINDOW
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(tree);
    if let Some(fixture) = fixture {
        return fixture;
    }
    let Some(id) = std::env::var("EXACT_AGENT_RESTORE_WINDOW").ok() else {
        return Vec::new();
    };
    if std::env::var_os("EXACT_AGENT").is_none()
        || std::env::var_os("EXACT_AGENT_STORAGE").is_none()
    {
        return Vec::new();
    }
    let restored = (|| -> std::io::Result<WindowSeed> {
        let path = reload_archive(tree, &id)?;
        let claimed = path.with_extension("claimed");
        match std::fs::rename(path, &claimed) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            result => result?,
        }
        let archive = std::fs::read(&claimed);
        std::fs::remove_file(claimed)?;
        let entries: std::collections::BTreeMap<String, String> =
            serde_json::from_slice(&archive?)?;
        Ok(entries
            .into_iter()
            .map(|(name, json)| {
                (
                    format!("{}{name}", exact_runner::Store::WINDOW_STATE),
                    json.into_bytes(),
                )
            })
            .collect())
    })();
    restored.unwrap_or_else(|e| {
        eprintln!("exact: could not restore the test window: {e}");
        Vec::new()
    })
}

fn reload_archive(tree: &std::path::Path, id: &str) -> std::io::Result<std::path::PathBuf> {
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(std::io::Error::other("invalid test window identifier"));
    }
    Ok(tree.join(format!("window-{id}.json")))
}

/// A test relaunches its native process. Hand its window archive to the next boot in
/// the named scratch tree, where it can exceed the platform's environment size limit.
pub fn save_test_window<D: exact_runner::DataSource>(
    runner: &exact_runner::Runner<D>,
    tree: Option<std::path::PathBuf>,
    request: &str,
) -> String {
    let save = || -> std::io::Result<()> {
        let tree = tree
            .filter(|_| {
                std::env::var_os("EXACT_AGENT").is_some()
                    && std::env::var_os("EXACT_AGENT_STORAGE").is_some()
            })
            .ok_or_else(|| std::io::Error::other("window reload needs a named test store"))?;
        let id = exact_runner::json::field_str(request, "id").unwrap_or_default();
        let path = reload_archive(&tree, &id)?;
        std::fs::create_dir_all(&tree)?;
        let file = std::fs::File::create_new(path)?;
        serde_json::to_writer(file, &runner.window_state())?;
        Ok(())
    };
    match save() {
        Ok(()) => r#"{"saved":true}"#.into(),
        Err(e) => exact_runner::json::error(&format!("reload: {e}")),
    }
}

/// Read and consume the launch seed payload from `EXACT_AGENT_STORED_FILE` (staged outside the
/// scratch tree and deleted immediately on read) or `EXACT_AGENT_STORED` (LLP 1018.000 D4).
fn read_seed_payload() -> Result<Option<String>, exact_runner::DataError> {
    let invalid = |why: &str| exact_runner::DataError::Unavailable(format!("stored: {why}"));
    if let Some(raw_path) = std::env::var_os("EXACT_AGENT_STORED_FILE") {
        if !raw_path.is_empty() {
            let text = raw_path
                .to_str()
                .ok_or_else(|| invalid("seed file path must be UTF-8"))?;
            let path = if let Some(rest) = text.strip_prefix("~/") {
                let home =
                    std::env::var_os("HOME").ok_or_else(|| invalid("seed file path needs HOME"))?;
                std::path::PathBuf::from(home).join(rest)
            } else {
                std::path::PathBuf::from(text)
            };
            let meta = std::fs::symlink_metadata(&path)
                .map_err(|_| invalid("seed file could not be inspected"))?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                let _ = std::fs::remove_file(&path);
                return Err(invalid("seed file must be a regular file"));
            }
            let content = std::fs::read_to_string(&path);
            let _ = std::fs::remove_file(&path);
            return content
                .map(Some)
                .map_err(|_| invalid("seed file could not be read"));
        }
    }
    let Some(raw) = std::env::var_os("EXACT_AGENT_STORED") else {
        return Ok(None);
    };
    let text = raw
        .to_str()
        .ok_or_else(|| invalid("expected UTF-8"))?
        .to_owned();
    Ok(Some(text))
}

/// Populate a fresh drive's preferences, plain `secret.keep` seeds, and per-window fixtures for
/// the first boot (LLP 1018.000 D2/D4). Never echoes secret values in errors.
pub fn seed_persisted<E: std::fmt::Display, S: std::fmt::Display>(
    tree: &std::path::Path,
    grants: &str,
    mut write: impl FnMut(&str, &[u8]) -> Result<(), E>,
    mut session: impl FnMut(&str, &str) -> Result<(), S>,
) -> Result<(), exact_runner::DataError> {
    let Some(raw) = read_seed_payload()? else {
        return Ok(());
    };
    let invalid = |why: String| exact_runner::DataError::Unavailable(format!("stored: {why}"));
    let entries: Vec<(String, String)> =
        serde_json::from_str(&raw).map_err(|_| invalid("invalid stored seed payload".into()))?;
    let parsed_grants = exact_runner::grants::parse(grants).ok();
    let presence_names: std::collections::BTreeSet<&str> = parsed_grants
        .as_ref()
        .map(|g| g.presence().map(|(name, _)| name).collect())
        .unwrap_or_default();
    let granted_secrets: std::collections::BTreeSet<&str> = parsed_grants
        .as_ref()
        .map(|g| g.secrets().collect())
        .unwrap_or_default();
    let mut window = Vec::new();
    for (key, json) in entries {
        if let Some((kind, name)) = key
            .strip_prefix("#oauth.")
            .map(|n| ("signed-in", n))
            .or_else(|| key.strip_prefix("#secret.").map(|n| ("secret", n)))
        {
            let valid = exact_runner::grants::parse(&format!("secret.keep {name}"))
                .is_ok_and(|set| set.secrets().eq(std::iter::once(name)));
            if !valid || std::env::var("EXACT_STORE").as_deref() != Ok("memory") {
                return Err(invalid(format!(
                    "{kind} needs a plain secret in the test store"
                )));
            }
            if presence_names.contains(name) {
                return Err(invalid(format!(
                    "secret \"{name}\" is presence-locked and cannot be seeded"
                )));
            }
            if !granted_secrets.contains(name) {
                return Err(invalid(format!(
                    "secret \"{name}\" requires a plain secret.keep grant"
                )));
            }
            session(name, &json)
                .map_err(|_| invalid(format!("secret \"{name}\" could not be stored")))?;
            continue;
        }
        let scoped = key.strip_prefix("#window.");
        let name = scoped.unwrap_or(&key);
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(invalid(format!("invalid state name {name:?}")));
        }
        if scoped.is_some() {
            window.push((
                format!("{}{name}", exact_runner::Store::WINDOW_STATE),
                json.into_bytes(),
            ));
        } else {
            write(name, json.as_bytes()).map_err(|e| invalid(format!("{name}: {e}")))?;
        }
    }
    if !window.is_empty() {
        FIRST_WINDOW
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(tree.to_owned(), window);
    }
    Ok(())
}

#[cfg(test)]
mod seed_tests {
    use super::*;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn seed_persisted_validates_plain_grants_unlinks_file_and_redacts_values() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("exact-seed-unit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tree = dir.join("tree");
        let seed_file = dir.join("seed.json");
        let secret_val = "TOP-SECRET-VALUE-XYZ";
        std::fs::write(
            &seed_file,
            serde_json::to_string(&vec![("#secret.api.token", secret_val)]).unwrap(),
        )
        .unwrap();

        let prev_home = std::env::var_os("HOME");
        let prev_store = std::env::var_os("EXACT_STORE");
        let prev_stored = std::env::var_os("EXACT_AGENT_STORED");
        let prev_file = std::env::var_os("EXACT_AGENT_STORED_FILE");

        std::env::set_var("HOME", &dir);
        std::env::set_var("EXACT_STORE", "memory");
        std::env::remove_var("EXACT_AGENT_STORED");
        std::env::set_var("EXACT_AGENT_STORED_FILE", "~/seed.json");

        let mut stored_secrets = Vec::new();
        seed_persisted(
            &tree,
            "secret.keep api.token\nsecret.keep locked user-presence",
            |_, _| Ok::<(), &str>(()),
            |k, v| {
                stored_secrets.push((k.to_owned(), v.to_owned()));
                Ok::<(), &str>(())
            },
        )
        .unwrap();
        assert_eq!(
            stored_secrets,
            vec![("api.token".to_owned(), secret_val.to_owned())]
        );
        assert!(!seed_file.exists(), "seed file must be deleted on read");

        // Presence-locked secret must be refused without echoing value.
        std::env::remove_var("EXACT_AGENT_STORED_FILE");
        std::env::set_var(
            "EXACT_AGENT_STORED",
            serde_json::to_string(&vec![("#secret.locked", secret_val)]).unwrap(),
        );
        let err = seed_persisted(
            &tree,
            "secret.keep api.token\nsecret.keep locked user-presence",
            |_, _| Ok::<(), &str>(()),
            |_, _| Ok::<(), &str>(()),
        )
        .unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("presence-locked"), "{msg}");
        assert!(!msg.contains(secret_val), "value leaked: {msg}");

        // Ungranted secret must be refused without echoing value.
        std::env::set_var(
            "EXACT_AGENT_STORED",
            serde_json::to_string(&vec![("#secret.unknown", secret_val)]).unwrap(),
        );
        let err = seed_persisted(
            &tree,
            "secret.keep api.token",
            |_, _| Ok::<(), &str>(()),
            |_, _| Ok::<(), &str>(()),
        )
        .unwrap_err();
        let msg = format!("{err:?}");
        assert!(msg.contains("plain secret.keep grant"), "{msg}");
        assert!(!msg.contains(secret_val), "value leaked: {msg}");

        // Restore env
        if let Some(v) = prev_home {
            std::env::set_var("HOME", v);
        } else {
            std::env::remove_var("HOME");
        }
        if let Some(v) = prev_store {
            std::env::set_var("EXACT_STORE", v);
        } else {
            std::env::remove_var("EXACT_STORE");
        }
        if let Some(v) = prev_stored {
            std::env::set_var("EXACT_AGENT_STORED", v);
        } else {
            std::env::remove_var("EXACT_AGENT_STORED");
        }
        if let Some(v) = prev_file {
            std::env::set_var("EXACT_AGENT_STORED_FILE", v);
        } else {
            std::env::remove_var("EXACT_AGENT_STORED_FILE");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn open_read_and_write_atomic_enforce_boundaries_and_symlink_safety() {
        use std::io::Read;
        let base = std::env::temp_dir().join(format!("exact-data-storage-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data = base.join("data");
        let cache = base.join("cache");
        let tmp = base.join("tmp");
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "top-secret").unwrap();

        let roots = StorageRoots::new(&data, &cache, &tmp);

        // Missing parents and roots are created on write_atomic and read back via open_read.
        write_atomic(&roots, "app:/data/nested/note.txt", b"hello").unwrap();
        let mut content = String::new();
        open_read(&roots, "app:/data/nested/note.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "hello");

        // Atomic overwrite replaces content cleanly without leaving staging files behind.
        write_atomic(&roots, "app:/data/nested/note.txt", b"updated").unwrap();
        content.clear();
        open_read(&roots, "app:/data/nested/note.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "updated");
        let entries: Vec<_> = std::fs::read_dir(data.join("nested"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["note.txt"]);

        // Directories, traversal, and root-level `.exact-staging` are refused.
        assert!(open_read(&roots, "app:/data/nested").is_err());
        assert!(write_atomic(&roots, "app:/data/nested", b"x").is_err());
        assert!(open_read(&roots, "app:/data/../outside/secret.txt").is_err());
        assert!(write_atomic(&roots, "app:/data/.exact-staging", b"x").is_err());
        assert!(write_atomic(&roots, "app:/data/.exact-staging/x", b"x").is_err());
        // Nested `.exact-staging` below a subdirectory is permitted.
        write_atomic(&roots, "app:/data/nested/.exact-staging", b"ok").unwrap();

        // Windows reserved names are refused on Windows and allowed on Unix.
        #[cfg(windows)]
        assert!(write_atomic(&roots, "app:/data/CON.txt", b"x").is_err());
        #[cfg(not(windows))]
        write_atomic(&roots, "app:/data/CON.txt", b"x").unwrap();

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.join("secret.txt"), data.join("link-file.txt"))
                .unwrap();
            std::os::unix::fs::symlink(&outside, data.join("link-dir")).unwrap();
            assert!(open_read(&roots, "app:/data/link-file.txt").is_err());
            assert!(write_atomic(&roots, "app:/data/link-file.txt", b"clobber").is_err());
            assert!(open_read(&roots, "app:/data/link-dir/secret.txt").is_err());
            assert!(write_atomic(&roots, "app:/data/link-dir/new.txt", b"clobber").is_err());
            assert_eq!(
                std::fs::read_to_string(outside.join("secret.txt")).unwrap(),
                "top-secret"
            );

            // Symlinks in the host-supplied root itself are permitted.
            let root_link = base.join("data-root-link");
            std::os::unix::fs::symlink(&data, &root_link).unwrap();
            let linked_roots = StorageRoots::new(&root_link, &cache, &tmp);
            let mut via_link = String::new();
            open_read(&linked_roots, "app:/data/nested/note.txt")
                .unwrap()
                .read_to_string(&mut via_link)
                .unwrap();
            assert_eq!(via_link, "updated");
        }

        let _ = std::fs::remove_dir_all(&base);
    }
}
