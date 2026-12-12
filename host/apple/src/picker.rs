//! Where the picker's files land on Apple (LLP 1069.002 D4, D7): the app's
//! `app:/data`, `app:/cache` and `app:/tmp` as storage configures them, or,
//! for a scripted drive with no scratch store, a directory of this
//! process's own. The Swift host copies into the file a `pickedPath` reply
//! names and resolves an `image`/`video` `app:/` source against the roots,
//! which it learns at boot (`appRoots`).

use exact_runner::DataError;
use ibex2::stdlib::app_fs::AppDirectories;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, Once};

static ROOTS: Mutex<BTreeMap<String, [PathBuf; 3]>> = Mutex::new(BTreeMap::new());
static FALLBACK_CLEANUP: Once = Once::new();

/// The app's `app:/data`, `app:/cache` and `app:/tmp` (LLP 1027.001): under
/// the user's Library, or a scripted drive's scratch tree (`--storage`),
/// apart from the app's real files, with that tree when an authored test
/// starts it empty (`EXACT_AGENT_STORAGE_FRESH`). `None`: an app with no id,
/// or a drive with no scratch store, which has no storage.
#[allow(clippy::type_complexity)]
pub(crate) fn app_dirs(app_id: &str) -> Result<Option<([PathBuf; 3], Option<PathBuf>)>, DataError> {
    app_dirs_in(app_id, crate::store::group_root(app_id))
}

#[allow(clippy::type_complexity)]
fn app_dirs_in(
    app_id: &str,
    group: Option<PathBuf>,
) -> Result<Option<([PathBuf; 3], Option<PathBuf>)>, DataError> {
    // Scripted drives must not read or write the developer's app files;
    // one that names a scratch tree gets storage there instead.
    let scratch = match std::env::var_os("EXACT_AGENT") {
        Some(_) => match agent_scratch()? {
            Some(name) => Some(name),
            None => return Ok(None),
        },
        None => None,
    };
    if app_id.is_empty() {
        return Ok(None);
    }
    let id = crate::install_id(app_id);
    if matches!(id.as_str(), "." | "..")
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b))
    {
        return Err(DataError::Unavailable("unsafe app storage identity".into()));
    }
    let home = group
        .map(|p| p.into_os_string())
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(|| DataError::Unavailable("app storage needs an absolute HOME".into()))?;
    let mut data = home
        .join("Library/Application Support/exact")
        .join(&id)
        .join("data");
    let mut cache = home.join("Library/Caches/exact").join(&id);
    let mut fresh = None;
    if let Some(name) = scratch {
        cache = cache.join("agent").join(name);
        if std::env::var_os("EXACT_AGENT_STORAGE_FRESH").is_some() {
            fresh = Some(cache.clone());
        }
        data = cache.join("data");
    }
    // Sibling roots keep app:/cache grants from implicitly reaching tmp.
    // The user's cache base avoids a predictable shared /tmp directory.
    Ok(Some((
        [data, cache.join("cache"), cache.join("temporary")],
        fresh,
    )))
}

/// The scratch directory a named agent drive keeps `secret.keep` in
/// (`<scratch>/secrets` and `<scratch>/kv`), beside `app:/data`. `None` when
/// this drive names no scratch store, or the app has no id: secrets stay in
/// memory and nothing is written. Not the Keychain, and not `EXACT_STORE=real`.
pub(crate) fn agent_secret_root(app_id: &str) -> Option<PathBuf> {
    if std::env::var_os("EXACT_AGENT").is_none() || app_id.is_empty() {
        return None;
    }
    // `roots[0]` is `<scratch>/data`. Secrets live in the scratch tree, so
    // a fresh drive's emptying of that tree ([`empty_fresh_tree`]) takes them too.
    let (roots, _) = app_dirs(app_id).ok().flatten()?;
    roots[0].parent().map(|path| path.to_path_buf())
}

/// A named drive's private storage survives changes to the app's widget configuration.
pub(crate) fn agent_private_root(app_id: &str) -> Result<Option<PathBuf>, DataError> {
    if std::env::var_os("EXACT_AGENT").is_none() {
        return Ok(None);
    }
    Ok(app_dirs_in(app_id, None)?
        .and_then(|(roots, _)| roots[0].parent().map(std::path::Path::to_path_buf)))
}

/// The scratch trees a fresh drive has emptied in this process.
static EMPTIED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Empty a fresh drive's scratch tree (`EXACT_AGENT_STORAGE_FRESH`) once a
/// process: at the first boot that reads its store, before the snapshot and
/// before any commit can write a secret or a kept answer into it. The
/// post-pixel activation and any later boot here leave it as it is; emptying
/// it again there removed what a commit in between had written while memory
/// still held it, so a relaunch read nothing back.
pub(crate) fn empty_fresh_tree(app_id: &str, grants: &str) -> Result<(), DataError> {
    let Some((_, Some(tree))) = app_dirs(app_id)? else {
        return Ok(());
    };
    let mut emptied = EMPTIED.lock().unwrap_or_else(|e| e.into_inner());
    if emptied.contains(&tree) {
        return Ok(());
    }
    let private = agent_private_root(app_id)?;
    unlinked(&tree)?;
    if let Some(private) = private.as_ref().filter(|private| **private != tree) {
        unlinked(private)?;
        remove_scratch_tree(private)?;
    }
    remove_scratch_tree(&tree)?;
    let kv = ibex2::kv::FileStore::new(tree.join("kv"));
    exact_data::storage::seed_persisted(
        &tree,
        grants,
        |name, value| {
            ibex2::kv::KvStore::set(&kv, exact_data::storage::PERSISTED_SCOPE, name, value)
        },
        |name, value| {
            ibex2::secrets::SecretStore::set(
                &ibex2::secrets::FileStore::new(tree.join("secrets")),
                name,
                value,
            )
        },
    )?;
    emptied.push(tree);
    Ok(())
}

fn remove_scratch_tree(tree: &std::path::Path) -> Result<(), DataError> {
    match std::fs::remove_dir_all(tree) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(DataError::Unavailable(format!(
            "EXACT_AGENT_STORAGE_FRESH: could not empty {}: {e}",
            tree.display()
        ))),
        _ => Ok(()),
    }
}

pub(crate) fn seed_first_window(app_id: &str, snapshot: &mut Vec<(String, Vec<u8>)>) {
    if let Some(tree) = agent_secret_root(app_id) {
        snapshot.extend(exact_data::storage::take_window_seed(&tree));
    }
}

/// Refuses to empty a scratch tree (`<cache base>/exact/<app id>/agent/<name>`)
/// when it, or a directory below the machine's own `exact` directory, is a
/// symbolic link: emptying it through one would delete whatever the link points
/// at, such as the app's real files. The machine's own `exact` directory may
/// itself link to another disk.
fn unlinked(tree: &std::path::Path) -> Result<(), DataError> {
    match first_link(tree, 3) {
        Ok(None) => Ok(()),
        Ok(Some(at)) => Err(DataError::Unavailable(format!(
            "EXACT_AGENT_STORAGE_FRESH: {} is a symbolic link, so the scratch store under it is not emptied: remove the link, or name another store",
            at.display()
        ))),
        Err((at, e)) => Err(DataError::Unavailable(format!(
            "EXACT_AGENT_STORAGE_FRESH: could not inspect {}: {e}",
            at.display()
        ))),
    }
}

/// The first symbolic link among `path` and the directories strictly below its
/// ancestor `depth` levels up (`exact`), resolving that ancestor first so a
/// machine whose own `exact` cache directory links to another disk still works.
/// `None` when there is none or a part does not exist yet; an error names the
/// part that could not be inspected.
fn first_link(
    path: &std::path::Path,
    depth: usize,
) -> Result<Option<PathBuf>, (PathBuf, std::io::Error)> {
    let Some(base) = path
        .ancestors()
        .nth(depth)
        .or_else(|| path.ancestors().last())
    else {
        return Ok(None);
    };
    match std::fs::symlink_metadata(base) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err((base.to_path_buf(), e)),
        Ok(_) => {}
    }
    let mut at = std::fs::canonicalize(base).map_err(|e| (base.to_path_buf(), e))?;
    let Ok(rest) = path.strip_prefix(base) else {
        return Ok(None);
    };
    for part in rest.components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => return Ok(Some(at)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err((at, e)),
            Ok(_) => {}
        }
    }
    Ok(None)
}

/// A scripted drive's scratch storage (`EXACT_AGENT_STORAGE=<name>`): a tree
/// of its own under the cache base, so a drive can exercise storage without
/// touching the app's real files. Absent, a drive has no storage.
fn agent_scratch() -> Result<Option<String>, DataError> {
    let Some(name) = std::env::var_os("EXACT_AGENT_STORAGE") else {
        return Ok(None);
    };
    match name.to_str() {
        Some(name)
            if !matches!(name, "" | "." | "..")
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)) =>
        {
            Ok(Some(name.to_owned()))
        }
        _ => Err(DataError::Unavailable(
            "EXACT_AGENT_STORAGE: one name of letters, digits, '.', '-' or '_'".into(),
        )),
    }
}

/// The app's directories at boot, before storage is configured after first
/// pixel: an `image "app:/data/…"` resolves from the first frame, whether or
/// not anything was picked in this process (D7; recipes F18). Nothing is
/// emptied until storage is configured ([`set_roots`]).
pub fn know_roots(app_id: &str) {
    if let Ok(Some((roots, _))) = app_dirs(app_id) {
        ROOTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(app_id.to_owned(), roots);
    }
}

/// Record `app_id`'s directories, as storage is configured, and empty
/// `app:/tmp/picked/` and `app:/tmp/shared/` ([`empty_landings`]). Their
/// handles are pinned here for a share's reads ([`pin`]). Each root that
/// exists gets this launch's staging directory, and loses those of launches
/// that ended with a download or an atomic write unfinished (ibex2's
/// `claim_staging`).
pub fn set_roots_for(app_id: &str, data: PathBuf, cache: PathBuf, temporary: PathBuf) {
    empty_landings(&temporary);
    ibex2::stdlib::app_fs::claim_staging(&[&data, &cache, &temporary]);
    let roots = [data, cache, temporary];
    pin(&roots);
    ROOTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(app_id.to_owned(), roots);
}

/// Record the default (anonymous) directories ([`set_roots_for`]).
pub fn set_roots(data: PathBuf, cache: PathBuf, temporary: PathBuf) {
    set_roots_for("", data, cache, temporary);
}

/// The `app:/tmp` roots whose `picked` and `shared` this process has emptied.
static LANDINGS_EMPTIED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Empty `temporary`'s `picked` and `shared` once a process: the last
/// launch's picks and received shares are gone (D4; LLP 1133.024 D3). Each
/// session's runtime activates its storage, and so does a plan restarted
/// with its state carried; a later activation of the same roots leaves them,
/// since another session (LLP 1031) or the carried state may name the files.
fn empty_landings(temporary: &std::path::Path) {
    let mut emptied = LANDINGS_EMPTIED.lock().unwrap_or_else(|e| e.into_inner());
    if emptied.iter().any(|t| t == temporary) {
        return;
    }
    emptied.push(temporary.to_path_buf());
    // `temporary` is `<cache base>/exact/<app id>/temporary`, or a drive's
    // `<cache base>/exact/<app id>/agent/<name>/temporary` ([`app_dirs`]).
    // Resolve the machine's own `exact` directory first; inspect below it.
    let depth = if std::env::var_os("EXACT_AGENT").is_some() {
        4
    } else {
        2
    };
    empty_landings_below(temporary, depth);
}

/// Empty `temporary`'s `picked` and `shared` unless `temporary`, or a
/// directory between it and its ancestor `depth` levels up, is a symbolic
/// link: `remove_dir_all` follows a link above the path it is given, so
/// emptying through one deletes the `picked` and `shared` it points at.
fn empty_landings_below(temporary: &std::path::Path, depth: usize) {
    let refused = match first_link(temporary, depth) {
        Ok(None) => {
            let _ = std::fs::remove_dir_all(temporary.join("picked"));
            let _ = std::fs::remove_dir_all(temporary.join("shared"));
            return;
        }
        Ok(Some(at)) => format!("{} is a symbolic link", at.display()),
        Err((at, e)) => format!("could not inspect {}: {e}", at.display()),
    };
    eprintln!("exact: app:/tmp/picked and app:/tmp/shared are not emptied: {refused}");
}

pub(super) fn roots_for(app_id: &str) -> [PathBuf; 3] {
    let mut held = ROOTS.lock().unwrap_or_else(|e| e.into_inner());
    held.entry(app_id.to_owned())
        .or_insert_with(|| {
            let root = std::env::temp_dir().join(format!("exact-agent-{}", std::process::id()));
            // The process's own directory goes at its exit. `ibex2::process` is
            // Unix's: on Windows this crate is compiled (a default member), never run.
            #[cfg(unix)]
            FALLBACK_CLEANUP.call_once(|| {
                ibex2::process::wait_at_exit(|| {
                    let dir =
                        std::env::temp_dir().join(format!("exact-agent-{}", std::process::id()));
                    let _ = std::fs::remove_dir_all(dir);
                });
            });
            let base = if app_id.is_empty() {
                root
            } else {
                let mut hex = String::with_capacity(app_id.len() * 2);
                for b in app_id.as_bytes() {
                    use std::fmt::Write as _;
                    let _ = write!(&mut hex, "{b:02x}");
                }
                root.join(hex)
            };
            [
                base.join("data"),
                base.join("cache"),
                base.join("temporary"),
            ]
        })
        .clone()
}

/// A `pickedPath` reply (`{"path":"app:/tmp/picked/…"}`) with the file it
/// names and `app_id`'s three roots, for the Swift host.
pub fn with_files_for(app_id: &str, reply: String) -> String {
    let [_, _, temporary] = roots_for(app_id);
    let Some(rest) = reply
        .find("app:/tmp/picked/")
        .map(|i| &reply[i + "app:/tmp/".len()..])
        .and_then(|r| r.split('"').next())
    else {
        return reply;
    };
    let file = temporary.join(rest);
    let mut s = reply.trim_end_matches('}').to_owned();
    s.push_str(",\"file\":");
    exact_runner::json::quote(&file.to_string_lossy(), &mut s);
    s.push(',');
    s.push_str(&roots_reply_for(app_id)[1..]);
    s
}

/// [`with_files_for`] for the anonymous fallback roots.
pub fn with_files(reply: String) -> String {
    with_files_for("", reply)
}

/// `{"roots":{"data":…,"cache":…,"tmp":…}}` for `app_id`, for the Swift host
/// (`appRoots`, and beside each picked name).
pub fn roots_reply_for(app_id: &str) -> String {
    let mut s = String::from("{\"roots\":{");
    for (i, (name, root)) in ["data", "cache", "tmp"]
        .iter()
        .zip(roots_for(app_id))
        .enumerate()
    {
        s.push_str(if i == 0 { "\"" } else { ",\"" });
        s.push_str(name);
        s.push_str("\":");
        exact_runner::json::quote(&root.to_string_lossy(), &mut s);
    }
    s.push_str("}}");
    s
}

/// [`roots_reply_for`] for the anonymous fallback roots.
pub fn roots_reply() -> String {
    roots_reply_for("")
}

/// The app-file roots and their policy, from the same directory decision.
pub(crate) fn app_roots_reply<D: exact_runner::DataSource>(data: &D) -> String {
    let app_id = data.app_id();
    let agent = std::env::var_os("EXACT_AGENT").is_some();
    let reply = match app_dirs(app_id) {
        Ok(Some(_)) => serde_json::json!({"available": true, "store": if agent {
            std::env::var("EXACT_AGENT_STORAGE").unwrap_or_default()
        } else { "real".into() }}),
        Ok(None) => {
            serde_json::json!({"available": false, "code": if agent { "agent" } else { "unavailable" },
            "message": "app files need an app identity and, in a drive, a scratch store (--storage <name>)"})
        }
        Err(error) => {
            serde_json::json!({"available": false, "code": "storage", "message": format!("{error:?}")})
        }
    };
    format!("{{\"storage\":{},{}", reply, &roots_reply_for(app_id)[1..])
}

/// The agent's `shareFile` ([`share_copy`], the I/O link's `copy`), through
/// the asking session's own app's roots. An archive without I/O copies
/// nothing and refuses as grants that name no `fs.read` refuse.
pub fn share_file<D: exact_runner::DataSource>(
    request: &str,
    data: &D,
    copy: Option<crate::link::ShareCopy>,
) -> String {
    let Some(copy) = copy else {
        let path = exact_runner::json::field_str(request, "path").unwrap_or_default();
        return exact_runner::json::error(&format!("{path}: denied: fs.read"));
    };
    let roots = app_dirs(data.app_id())
        .ok()
        .flatten()
        .map(|(roots, _)| roots);
    copy(request, data.grants(), roots.as_ref())
}

/// Each app's directories as its storage opened them, by their paths, pinned
/// by their handles from then on (LLP 1125 D12): a share reads through its
/// own session's and never reopens a root by name, so a root or an ancestor
/// of it renamed or replaced later (a link to another tree) changes nothing
/// a share reads, and another session's storage (LLP 1031: two sessions in
/// one process, perhaps two apps) is not this one's. An app's entry is set
/// when its storage is configured ([`set_roots`]), as storage reopens its own.
static PINNED: Mutex<BTreeMap<[PathBuf; 3], Result<AppDirectories, String>>> =
    Mutex::new(BTreeMap::new());

/// Pin `roots`' handles for a share's reads ([`PINNED`]).
fn pin(roots: &[PathBuf; 3]) {
    let opened = open_pinned(roots);
    PINNED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(roots.clone(), opened);
}

/// The largest app file a share copies (LLP 1125 D12): the copy runs on the
/// thread that asked, the main one, so a larger file is refused by name
/// rather than holding the interface while it copies.
pub const SHARE_COPY_MAX: u64 = 64 << 20;

/// The roots' handles, opened as the request executor opens them
/// (`executor_body::open`): made if missing, a root that is itself a link
/// refused.
fn open_pinned(roots: &[PathBuf; 3]) -> Result<AppDirectories, String> {
    if roots
        .iter()
        .any(|r| std::fs::symlink_metadata(r).is_ok_and(|m| m.is_symlink()))
    {
        return Err("an app root is a symbolic link".into());
    }
    for root in roots {
        std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    }
    AppDirectories::new(&roots[0], &roots[1], &roots[2]).map_err(|e| e.to_string())
}

/// `{"file":to}`: a copy at `to` of the app file `path` (LLP 1125 D12), read
/// as `readFile` reads it: admitted by the app's `fs.read` grants and opened
/// relative to the pinned roots' handles without following a symbolic link
/// at any component, so a link in the app's tree cannot put a file outside
/// the grant on the share sheet. Only a regular file of at most
/// [`SHARE_COPY_MAX`] bytes is copied; `to` must not exist. An error for
/// anything else. `request` is `{"op":"shareFile","path":…,"to":…}`;
/// `roots` the asking session's app's, `None` where it has no storage.
///
/// `{"op":"shareOpen","path":…}` opens the file as the copy would and
/// answers `{"fd":…}`, a descriptor the caller then owns: a drag opens a file
/// when a destination asks for it and copies from the descriptor off the
/// main thread (LLP 1094.000 D3), so it has no size bound.
pub fn share_copy(request: &str, grants: &str, roots: Option<&[PathBuf; 3]>) -> String {
    let field = |k| exact_runner::json::field_str(request, k).unwrap_or_default();
    let (path, to) = (field("path"), field("to"));
    let pinned = roots.and_then(|r| {
        PINNED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(r)
            .cloned()
    });
    let directories = match pinned {
        Some(Ok(directories)) => directories,
        Some(Err(e)) => {
            return exact_runner::json::error(&format!(
                "{path}: the app's files would not open: {e}"
            ))
        }
        None => return exact_runner::json::error(&format!("{path}: this host has no app files")),
    };
    if field("op") == "shareOpen" {
        return match open_confined(&directories, &path, grants) {
            #[cfg(unix)]
            Ok(file) => format!("{{\"fd\":{}}}", std::os::fd::IntoRawFd::into_raw_fd(file)),
            // A descriptor is Unix's: on Windows this crate is compiled, never run
            #[cfg(not(unix))]
            Ok(_) => exact_runner::json::error(&format!(
                "{path}: only a Unix host hands a drag a file descriptor"
            )),
            Err(e) => exact_runner::json::error(&format!("{path}: {e}")),
        };
    }
    match copy_confined(
        &directories,
        &path,
        std::path::Path::new(&to),
        grants,
        SHARE_COPY_MAX,
    ) {
        Ok(()) => {
            let mut s = String::from("{\"file\":");
            exact_runner::json::quote(&to, &mut s);
            s.push('}');
            s
        }
        Err(e) => exact_runner::json::error(&format!("{path}: {e}")),
    }
}

/// The app file `path`, opened under `grants` relative to the pinned roots'
/// handles without following a symbolic link at any component.
fn open_confined(
    directories: &AppDirectories,
    path: &str,
    grants: &str,
) -> Result<std::fs::File, String> {
    let grants = ibex2::grant::GrantSet::parse(&exact_runner::io_grants(grants))
        .map_err(|e| format!("the app's grants did not parse: {e}"))?;
    directories
        .open_file(&grants, path)
        .map_err(|e| e.to_string())
}

fn copy_confined(
    directories: &AppDirectories,
    path: &str,
    to: &std::path::Path,
    grants: &str,
    max: u64,
) -> Result<(), String> {
    use std::io::Read;
    let from = open_confined(directories, path, grants)?;
    let too_large = || format!("larger than the {} MB a share copies", max >> 20);
    if from.metadata().map_err(|e| e.to_string())?.len() > max {
        return Err(too_large());
    }
    let mut copy = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| e.to_string())?;
    // A file that grows while it is copied stops one byte past the bound.
    let copied = std::io::copy(&mut from.take(max + 1), &mut copy).map_err(|e| e.to_string());
    let failed = match copied {
        Ok(n) if n > max => Some(too_large()),
        Ok(_) => None,
        Err(e) => Some(e),
    };
    if let Some(e) = failed {
        drop(copy);
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reset refuses a scratch tree reached through a symbolic link above it
    /// (an `agent` directory linked to the app's real data, say), leaving
    /// what the link points at as it was; an ordinary tree is let through.
    #[cfg(unix)]
    #[test]
    fn a_reset_refuses_a_scratch_tree_reached_through_a_link() {
        let base = crate::TempDir(
            std::env::temp_dir().join(format!("exact-apple-unlinked-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&base);
        let real = base.join("real-data");
        std::fs::create_dir_all(real.join("s1")).unwrap();
        std::fs::write(real.join("s1").join("library.json"), "kept").unwrap();
        std::fs::create_dir_all(base.join("cache/exact/app.id")).unwrap();
        std::os::unix::fs::symlink(&real, base.join("cache/exact/app.id/agent")).unwrap();
        let tree = base.join("cache/exact/app.id/agent/s1");
        let refused = unlinked(&tree).unwrap_err();
        assert!(
            format!("{refused:?}").contains("is a symbolic link"),
            "{refused:?}"
        );
        assert_eq!(
            std::fs::read_to_string(real.join("s1").join("library.json")).unwrap(),
            "kept"
        );
        std::fs::remove_file(base.join("cache/exact/app.id/agent")).unwrap();
        std::fs::create_dir_all(&tree).unwrap();
        assert!(unlinked(&tree).is_ok());
        assert!(unlinked(&base.join("cache/exact/app.id/agent/absent")).is_ok());
        // A symlinked machine-level `exact` cache directory (for example onto
        // another disk) is resolved first, while links below it stay refused.
        let disk = base.join("other-disk/exact");
        std::fs::create_dir_all(disk.join("app.id/agent/s1")).unwrap();
        let linked_exact = base.join("linked-cache/exact");
        std::fs::create_dir_all(linked_exact.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&disk, &linked_exact).unwrap();
        let linked_tree = linked_exact.join("app.id/agent/s1");
        assert!(unlinked(&linked_tree).is_ok());
        std::fs::remove_dir_all(disk.join("app.id/agent")).unwrap();
        std::os::unix::fs::symlink(&real, disk.join("app.id/agent")).unwrap();
        let below = unlinked(&linked_tree).unwrap_err();
        assert!(
            format!("{below:?}").contains("is a symbolic link"),
            "{below:?}"
        );
        std::fs::remove_dir_all(disk.join("app.id")).unwrap();
        std::os::unix::fs::symlink(&real, disk.join("app.id")).unwrap();
        let app_link = unlinked(&linked_tree).unwrap_err();
        assert!(
            format!("{app_link:?}").contains("is a symbolic link"),
            "{app_link:?}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
    /// `app:/tmp` reached through a symbolic link, at it or above it, is
    /// not emptied, and what the link points at keeps its `picked` and
    /// `shared`; an ordinary `app:/tmp` is emptied.
    #[cfg(unix)]
    #[test]
    fn landings_are_not_emptied_through_a_link() {
        let base = crate::TempDir(
            std::env::temp_dir().join(format!("exact-apple-landings-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&base);
        let app = base.join("cache/exact/app.id");
        let temporary = app.join("temporary");
        let fill = |dir: &std::path::Path| {
            let files = [dir.join("picked/deep/f"), dir.join("shared/1/g")];
            for file in &files {
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, "kept").unwrap();
            }
            files
        };
        // `temporary` itself a link.
        let target = fill(&base.join("target"));
        std::fs::create_dir_all(&app).unwrap();
        symlink(base.join("target"), &temporary).unwrap();
        empty_landings_below(&temporary, 2);
        assert!(target.iter().all(|f| f.exists()), "through app:/tmp");
        // A directory above it a link.
        std::fs::remove_file(&temporary).unwrap();
        std::fs::remove_dir(&app).unwrap();
        let above = fill(&base.join("elsewhere/temporary"));
        symlink(base.join("elsewhere"), &app).unwrap();
        empty_landings_below(&temporary, 2);
        assert!(
            above.iter().all(|f| f.exists()),
            "through the app's directory"
        );
        // No link.
        std::fs::remove_file(&app).unwrap();
        let own = fill(&temporary);
        empty_landings_below(&temporary, 2);
        assert!(own.iter().all(|f| !f.exists()), "an ordinary app:/tmp");
        // Machine-level `exact` directory linked to another disk: still emptied.
        let disk_exact = base.join("disk/exact");
        let linked_exact = base.join("linked/exact");
        std::fs::create_dir_all(linked_exact.parent().unwrap()).unwrap();
        std::fs::create_dir_all(disk_exact.join("app.id/temporary")).unwrap();
        symlink(&disk_exact, &linked_exact).unwrap();
        let via_disk = fill(&linked_exact.join("app.id/temporary"));
        empty_landings_below(&linked_exact.join("app.id/temporary"), 2);
        assert!(
            via_disk.iter().all(|f| !f.exists()),
            "through a symlinked exact cache directory"
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    /// A fresh tree: `data`, `cache`, `tmp`, an outside file, and the copy's place.
    fn tree(name: &str) -> (crate::TempDir, [PathBuf; 3]) {
        let base =
            std::env::temp_dir().join(format!("exact-share-copy-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let roots = [base.join("data"), base.join("cache"), base.join("tmp")];
        for r in &roots {
            std::fs::create_dir_all(r).unwrap();
        }
        std::fs::create_dir_all(roots[0].join("backups")).unwrap();
        std::fs::write(roots[0].join("backups/notes.json"), b"{}").unwrap();
        std::fs::create_dir_all(base.join("outside/backups")).unwrap();
        std::fs::write(base.join("outside/secret"), b"secret").unwrap();
        std::fs::write(base.join("outside/backups/notes.json"), b"other").unwrap();
        (crate::TempDir(base), roots)
    }

    const GRANTS: &str = "fs.read app:/data\n";

    #[cfg(unix)]
    #[test]
    fn a_share_copies_only_a_granted_regular_file_and_follows_no_link() {
        let (base, roots) = tree("links");
        let dirs = open_pinned(&roots).unwrap();
        let to = |n: &str| base.join(n);
        let copy = |path: &str, n: &str| copy_confined(&dirs, path, &to(n), GRANTS, 1 << 20);
        assert_eq!(copy("app:/data/backups/notes.json", "a"), Ok(()));
        assert_eq!(std::fs::read(to("a")).unwrap(), b"{}");
        // A leaf link to a file outside the grant.
        symlink(base.join("outside/secret"), roots[0].join("backups/leaf")).unwrap();
        assert!(copy("app:/data/backups/leaf", "b").is_err());
        // An ancestor link to a folder outside it.
        symlink(base.join("outside"), roots[0].join("folder")).unwrap();
        assert!(copy("app:/data/folder/secret", "c").is_err());
        // A folder, a file no grant covers, and a copy that would overwrite.
        assert!(copy("app:/data/backups", "d").is_err());
        std::fs::write(roots[1].join("x"), b"x").unwrap();
        assert!(copy("app:/cache/x", "e").is_err());
        assert!(copy("app:/data/backups/notes.json", "a").is_err());
        // The file the path named replaced by a link: still refused, since the
        // leaf is opened without following it at the moment of the read.
        std::fs::rename(roots[0].join("backups/notes.json"), base.join("kept")).unwrap();
        symlink(
            base.join("outside/secret"),
            roots[0].join("backups/notes.json"),
        )
        .unwrap();
        assert!(copy("app:/data/backups/notes.json", "f").is_err());
        for n in ["b", "c", "d", "e", "f"] {
            assert!(!to(n).exists(), "{n} was written");
        }
        // Grants that do not parse admit nothing, whatever else they say.
        let broken = "fs.read app:/data\nfs.write relative";
        std::fs::write(roots[0].join("backups/plain.json"), b"{}").unwrap();
        assert!(copy_confined(
            &dirs,
            "app:/data/backups/plain.json",
            &to("g"),
            broken,
            1 << 20
        )
        .is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The roots are the handles storage pinned: a data root swapped later
    /// for a link to another tree (or any directory) changes nothing a share
    /// reads, and a root that is a link when pinned is refused.
    #[cfg(unix)]
    #[test]
    fn a_root_swapped_after_pinning_is_not_followed() {
        let (base, roots) = tree("swap");
        let dirs = open_pinned(&roots).unwrap();
        std::fs::rename(&roots[0], base.join("moved")).unwrap();
        symlink(base.join("outside"), &roots[0]).unwrap();
        assert_eq!(
            copy_confined(
                &dirs,
                "app:/data/backups/notes.json",
                &base.join("a"),
                GRANTS,
                1 << 20
            ),
            Ok(())
        );
        assert_eq!(
            std::fs::read(base.join("a")).unwrap(),
            b"{}",
            "the pinned tree's file"
        );
        assert!(open_pinned(&roots).is_err(), "a root that is a link");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Two sessions' apps pinned in one process (LLP 1031): each share reads
    /// its own app's tree, and roots never pinned have no files.
    #[test]
    fn each_session_shares_through_its_own_pinned_roots() {
        let (a, roots_a) = tree("session-a");
        let (b, roots_b) = tree("session-b");
        std::fs::write(roots_b[0].join("backups/notes.json"), b"b's").unwrap();
        pin(&roots_a);
        pin(&roots_b);
        let ask = |to: &PathBuf| {
            format!(
                r#"{{"op":"shareFile","path":"app:/data/backups/notes.json","to":"{}"}}"#,
                to.display()
            )
        };
        assert!(share_copy(&ask(&a.join("a")), GRANTS, Some(&roots_a)).contains("\"file\""));
        assert!(share_copy(&ask(&b.join("b")), GRANTS, Some(&roots_b)).contains("\"file\""));
        assert_eq!(std::fs::read(a.join("a")).unwrap(), b"{}");
        assert_eq!(std::fs::read(b.join("b")).unwrap(), b"b's");
        let unpinned = [a.join("x"), a.join("y"), a.join("z")];
        assert!(share_copy(&ask(&a.join("c")), GRANTS, Some(&unpinned)).contains("no app files"));
        assert!(share_copy(&ask(&a.join("d")), GRANTS, None).contains("no app files"));
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
    }

    /// A drag's open answers a descriptor the caller owns, of the file the
    /// pinned roots hold, under the grants, through no link; whatever is
    /// refused answers an error and no descriptor. A file over the copy's
    /// bound opens: the drag reads it off the main thread.
    #[cfg(unix)]
    #[test]
    fn a_drag_opens_a_granted_file_through_its_own_pinned_roots() {
        use std::io::Read;
        use std::os::fd::FromRawFd;
        let (base, roots) = tree("open");
        pin(&roots);
        let open = |path: &str| {
            share_copy(
                &format!(r#"{{"op":"shareOpen","path":"{path}"}}"#),
                GRANTS,
                Some(&roots),
            )
        };
        let read = |reply: &str| {
            let fd = exact_runner::json::field_num(reply, "fd").map(|n| n as i32);
            let fd = fd.unwrap_or_else(|| panic!("no descriptor: {reply}"));
            let mut text = String::new();
            // SAFETY: the reply's descriptor is newly opened and this test's alone.
            #[allow(unsafe_code)]
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            { file }.read_to_string(&mut text).unwrap();
            text
        };
        // The data root swapped for a link after pinning: the pinned tree's file.
        std::fs::rename(&roots[0], base.join("moved")).unwrap();
        symlink(base.join("outside"), &roots[0]).unwrap();
        assert_eq!(read(&open("app:/data/backups/notes.json")), "{}");
        std::fs::write(
            base.join("moved/big"),
            vec![b'7'; (SHARE_COPY_MAX + 1) as usize],
        )
        .unwrap();
        assert_eq!(
            read(&open("app:/data/big")).len() as u64,
            SHARE_COPY_MAX + 1
        );
        symlink(base.join("outside/secret"), base.join("moved/backups/leaf")).unwrap();
        std::fs::write(base.join("cache/x"), b"x").unwrap();
        for refused in [
            "app:/data/backups/leaf",
            "app:/data/backups",
            "app:/cache/x",
            "app:/data/missing",
        ] {
            let reply = open(refused);
            assert!(
                reply.contains("\"error\"") && !reply.contains("\"fd\""),
                "{refused}: {reply}"
            );
        }
        let unpinned = [base.join("x"), base.join("y"), base.join("z")];
        assert!(share_copy(
            r#"{"op":"shareOpen","path":"app:/data/backups/notes.json"}"#,
            GRANTS,
            Some(&unpinned)
        )
        .contains("no app files"));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A file larger than the bound is refused by name and nothing is left.
    #[test]
    fn a_file_past_the_bound_is_refused() {
        let (base, roots) = tree("bound");
        let dirs = open_pinned(&roots).unwrap();
        std::fs::write(roots[0].join("big"), vec![7u8; (1 << 20) + 1]).unwrap();
        let e =
            copy_confined(&dirs, "app:/data/big", &base.join("a"), GRANTS, 1 << 20).unwrap_err();
        assert_eq!(e, "larger than the 1 MB a share copies");
        assert!(!base.join("a").exists());
        std::fs::write(roots[0].join("big"), vec![7u8; 1 << 20]).unwrap();
        assert_eq!(
            copy_confined(&dirs, "app:/data/big", &base.join("a"), GRANTS, 1 << 20),
            Ok(())
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn two_apps_in_one_process_keep_independent_roots() {
        struct AppSource(&'static str);
        impl exact_runner::DataSource for AppSource {
            fn app_id(&self) -> &str {
                self.0
            }
            fn query(
                &mut self,
                source: &str,
                _: &[exact_plan::Value],
            ) -> Result<exact_plan::Value, DataError> {
                Err(DataError::UnknownSource(source.into()))
            }
        }
        let (a_base, roots_a) = tree("two-apps-a");
        let (b_base, roots_b) = tree("two-apps-b");
        let app_a = "com.exact.roots-a";
        let app_b = "com.exact.roots-b";
        set_roots_for(
            app_a,
            roots_a[0].clone(),
            roots_a[1].clone(),
            roots_a[2].clone(),
        );
        set_roots_for(
            app_b,
            roots_b[0].clone(),
            roots_b[1].clone(),
            roots_b[2].clone(),
        );

        assert_eq!(roots_for(app_a), roots_a);
        assert_eq!(roots_for(app_b), roots_b);

        let reply_a: serde_json::Value =
            serde_json::from_str(&app_roots_reply(&AppSource(app_a))).unwrap();
        let reply_b: serde_json::Value =
            serde_json::from_str(&app_roots_reply(&AppSource(app_b))).unwrap();
        assert_eq!(
            reply_a["roots"]["data"],
            roots_a[0].to_string_lossy().as_ref()
        );
        assert_eq!(
            reply_b["roots"]["data"],
            roots_b[0].to_string_lossy().as_ref()
        );

        let picked_a: serde_json::Value = serde_json::from_str(&with_files_for(
            app_a,
            r#"{"path":"app:/tmp/picked/1.txt"}"#.into(),
        ))
        .unwrap();
        let picked_b: serde_json::Value = serde_json::from_str(&with_files_for(
            app_b,
            r#"{"path":"app:/tmp/picked/1.txt"}"#.into(),
        ))
        .unwrap();
        assert_eq!(
            picked_a["file"],
            roots_a[2].join("picked/1.txt").to_string_lossy().as_ref()
        );
        assert_eq!(
            picked_b["file"],
            roots_b[2].join("picked/1.txt").to_string_lossy().as_ref()
        );
        assert_eq!(
            picked_a["roots"]["tmp"],
            roots_a[2].to_string_lossy().as_ref()
        );
        assert_eq!(
            picked_b["roots"]["tmp"],
            roots_b[2].to_string_lossy().as_ref()
        );

        let _ = std::fs::remove_dir_all(&a_base);
        let _ = std::fs::remove_dir_all(&b_base);
    }
}
