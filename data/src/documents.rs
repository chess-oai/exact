//! Documents the person chose (LLP 1069.010 D1): a `doc:/<n>/<name>` path
//! names a file or folder a host minted when the person picked it, opened
//! it from the system, or typed it into the app's `open-file` field. The
//! real location stays here, behind `<n>`; an app holds only the name and
//! reaches the bytes through `storage.fs` under `fs.read doc:/` or
//! `fs.write doc:/` (the `File System Access API`'s `FileSystemHandle`, the
//! web's name for the same thing).
//!
//! A `doc:` path exists only once a host has minted it, so a grant over
//! `doc:/` admits what the person chose and never a location the app
//! names. `..`, `.` and empty segments are refused, as `PathPrefix`
//! refuses them. Each minting host owns its entries and forgets them when
//! its session ends ([`forget`]), except those its app keeps ([`kept`]).

pub mod kept;

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The namespace every minted path starts with.
pub const PREFIX: &str = "doc:/";

struct Entry {
    real: PathBuf,
    name: String,
    owner: u64,
    /// The app that keeps this entry across launches ([`kept`]): any of its
    /// sessions resolves it, and it outlives the session that minted it.
    keeper: Option<Arc<str>>,
    directory: Arc<File>,
    leaf: Option<String>,
}

impl Entry {
    fn reaches(&self, owner: u64, apps: &BTreeMap<u64, Arc<str>>) -> bool {
        self.owner == owner
            || self
                .keeper
                .as_ref()
                .is_some_and(|keeper| apps.get(&owner) == Some(keeper))
    }
}

struct Table {
    /// Every live entry by its `<n>`.
    entries: BTreeMap<u64, Entry>,
    /// The last `<n>` given. A number is never given twice in a process, and
    /// a keeping app's never one an earlier launch gave ([`kept`]).
    last: u64,
    /// The app each session that keeps documents belongs to.
    apps: BTreeMap<u64, Arc<str>>,
}

static TABLE: Mutex<Table> = Mutex::new(Table {
    entries: BTreeMap::new(),
    last: 0,
    apps: BTreeMap::new(),
});

fn table() -> std::sync::MutexGuard<'static, Table> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The selected folder (or a selected file's parent), opened and retained,
/// so replacing its pathname cannot redirect later document work; `None`
/// when it is not a directory.
fn retain(root: &Path, selected_folder: bool) -> Option<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(target_vendor = "apple")]
    if !selected_folder {
        use std::os::unix::fs::OpenOptionsExt;
        // A security-scoped file grants access to that file, not permission
        // to enumerate its parent. Retain the parent only for relative lookup.
        options.custom_flags(libc::O_SEARCH);
    }
    #[cfg(not(target_vendor = "apple"))]
    let _ = selected_folder;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0200_0000); // FILE_FLAG_BACKUP_SEMANTICS
    }
    let directory = options.open(root).ok()?;
    directory.metadata().ok()?.is_dir().then_some(directory)
}

/// Mint (or find) the handle for `real`, a file or folder the person chose,
/// on behalf of `owner` (a session): `doc:/<n>/<name>`. `None` for a path
/// with no final name (`/`).
pub fn mint(real: &Path, owner: u64) -> Option<String> {
    mint_as(real, owner, true)
}

/// A document grant held for the lifetime of a host's temporary file.
pub struct Temporary {
    number: u64,
    path: String,
}

impl Temporary {
    /// Mint a handle for a newly created temporary file. The caller owns the file.
    pub fn new(real: &Path, owner: u64) -> Option<Self> {
        let path = mint_as(real, owner, false)?;
        let number = number(&path)?;
        Some(Self { number, path })
    }

    /// The document path the app can read.
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        table().entries.remove(&self.number);
    }
}

/// A path a host checked as spelled, free of links, with its folder (for a
/// file, its parent) held open and its leaf's size read through that folder
/// on the worker thread: what [`mint_checked`] enters without reading the
/// file system again (a Flatpak sandbox's drop, LLP 1094.001 D8).
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub struct Checked {
    real: PathBuf,
    folder: bool,
    directory: File,
    size: Size,
}

#[cfg(target_os = "linux")]
impl Checked {
    /// `real` checked, for a thread that may wait on the file system: none
    /// when it now resolves elsewhere, when the folder opened for it is not
    /// the one at that path (`/proc/self/fd`), as a link put in place
    /// meanwhile would make it, or when its leaf, seen through that folder,
    /// is a link or non-regular entry whose size cannot be read.
    pub fn of(real: &Path) -> Option<Checked> {
        use std::os::fd::AsRawFd;
        if std::fs::canonicalize(real).ok()? != real {
            return None;
        }
        let name = real.file_name()?.to_str()?;
        if name.is_empty() || name == "." || name == ".." {
            return None;
        }
        let folder = std::fs::symlink_metadata(real).ok()?.is_dir();
        let opened = if folder { real } else { real.parent()? };
        let directory = retain(opened, folder)?;
        let held = PathBuf::from(format!("/proc/self/fd/{}", directory.as_raw_fd()));
        if std::fs::read_link(&held).ok()? != opened {
            return None;
        }
        let size = if folder {
            FOLDER
        } else {
            size_at(&directory, name, true).ok()?
        };
        Some(Checked {
            real: real.to_path_buf(),
            folder,
            directory,
            size,
        })
    }

    /// Byte size and folder flag read on the worker thread when `real` was checked.
    pub fn size(&self) -> Size {
        self.size
    }
}

/// The handle for a [`Checked`] path, as [`mint`] gives one for a path.
#[cfg(target_os = "linux")]
pub fn mint_checked(checked: Checked, owner: u64) -> Option<String> {
    enter(
        &checked.real,
        checked.folder,
        checked.directory,
        owner,
        true,
    )
}

/// [`mint`] for a file or folder a drop or a paste hands over, with its
/// size read through the folder held for it before any entry is made. The
/// path is resolved as [`mint`] resolves a picker's choice, so a link the
/// person dropped stands for its target. A path that is gone, or whose leaf
/// seen through that folder is neither a file nor a folder (a socket, or a
/// link put in place since it was resolved), is refused and leaves nothing
/// in the table.
pub fn mint_sized(real: &Path, owner: u64) -> std::io::Result<(String, Size)> {
    let (real, folder, directory, size) = held_sized(real)?;
    let doc = enter(&real, folder, directory, owner, true)
        .ok_or_else(|| std::io::Error::other("no handle could be given"))?;
    Ok((doc, size))
}

/// The size [`mint_sized`] reads for `real`, entering nothing: what a host
/// checks before it keeps a dropped document (LLP 1069.010.000 D3).
pub fn handed_size(real: &Path) -> std::io::Result<Size> {
    held_sized(real).map(|(.., size)| size)
}

/// `real` resolved, whether it is a folder, the folder held for it and its
/// size read through that folder ([`mint_sized`]).
fn held_sized(real: &Path) -> std::io::Result<(PathBuf, bool, File, Size)> {
    use std::io::{Error, ErrorKind};
    let real = std::fs::canonicalize(real)?;
    let folder = std::fs::metadata(&real)?.is_dir();
    let name = real
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(ErrorKind::InvalidInput)?;
    let opened = if folder {
        real.as_path()
    } else {
        real.parent().ok_or(ErrorKind::InvalidInput)?
    };
    let directory =
        retain(opened, folder).ok_or_else(|| Error::other("its folder could not be held"))?;
    let size = if folder {
        FOLDER
    } else {
        size_at(&directory, name, true).map_err(|e| match e.kind() {
            ErrorKind::InvalidInput => Error::new(e.kind(), "it is not a file or folder"),
            _ => e,
        })?
    };
    Ok((real, folder, directory, size))
}

/// [`mint`], reusing an entry for the same path when `reuse` says so; a
/// kept entry another object now stands at gives way to a new number.
pub(crate) fn mint_as(real: &Path, owner: u64, reuse: bool) -> Option<String> {
    // One file is one handle however it was spelt (`/tmp` is `/private/tmp`
    // on a Mac); a file that does not exist yet (a save) keeps its spelling.
    let canonical = std::fs::canonicalize(real).ok();
    let real = canonical.as_deref().unwrap_or(real);
    // Open before deduplication: a pathname may now name a replacement folder.
    let folder = std::fs::metadata(real).is_ok_and(|m| m.is_dir());
    let directory = retain(if folder { real } else { real.parent()? }, folder)?;
    enter(real, folder, directory, owner, reuse)
}

/// The handle for `real`, its folder or, for a file, its parent held open
/// as `directory`: an entry for the same path and folder when `reuse` says
/// so, else a new one.
fn enter(real: &Path, folder: bool, directory: File, owner: u64, reuse: bool) -> Option<String> {
    // The relative leaf must name the selected entry exactly. Lossy conversion
    // could instead read or overwrite a different file containing U+FFFD.
    let name = real.file_name()?.to_str()?.to_owned();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let selected = same_file::Handle::from_file(directory.try_clone().ok()?).ok()?;
    let leaf = (!folder).then(|| name.clone());
    let mut t = table();
    let found = t.entries.iter().find_map(|(n, e)| {
        (reuse
            && e.reaches(owner, &t.apps)
            && e.real == real
            && e.leaf == leaf
            && e.directory
                .try_clone()
                .ok()
                .and_then(|file| same_file::Handle::from_file(file).ok())
                .is_some_and(|previous| previous == selected))
        .then_some((*n, e.name.clone()))
    });
    let (n, name) = match found {
        // A kept entry renamed since it was chosen keeps the name it was chosen by.
        Some(found) => found,
        None => {
            t.last += 1;
            let n = t.last;
            t.entries.insert(
                n,
                Entry {
                    real: real.to_path_buf(),
                    name: name.clone(),
                    owner,
                    keeper: None,
                    directory: Arc::new(directory),
                    leaf,
                },
            );
            // A keeping app's counter outlives the launch (D4): a number
            // it could not write down is not given.
            if let Some(app) = t.apps.get(&owner).cloned() {
                drop(t);
                if !kept::given(&app, n) {
                    table().entries.remove(&n);
                    return None;
                }
            }
            (n, name)
        }
    };
    Some(format!("{PREFIX}{n}/{name}"))
}

/// What a host's own routes deliver for a real path (Finder, Open With,
/// the command line, ⌘O, Open Recent, a path typed into the `open-file`
/// field): a folder is its own handle; a file is delivered beneath a handle
/// to its folder, so a reader can list what is beside it, or as its own
/// handle when it sits directly under a filesystem root with no final name.
/// `None` for a path that is not absolute or does not exist.
pub fn open_route(path: &str, owner: u64) -> Option<String> {
    let real = Path::new(path);
    if !real.is_absolute() {
        return None;
    }
    // Every explicit opening chooses the target, as the picker does. Resolve
    // a selected file's link before presenting it beneath its parent handle.
    let real = std::fs::canonicalize(real).ok()?;
    if std::fs::metadata(&real).ok()?.is_dir() {
        return mint(&real, owner);
    }
    open_file(&real, owner)
}

fn open_file(real: &Path, owner: u64) -> Option<String> {
    let name = real.file_name()?.to_str()?.to_owned();
    let parent = real.parent()?;
    if parent.file_name().is_none() {
        // A file directly under `/` (or a drive root) has a parent with no final
        // name to mint; mint the file itself so only it is readable.
        return mint(real, owner);
    }
    mint(parent, owner).map(|folder| format!("{folder}/{name}"))
}

/// Forget every handle `owner` minted that its app does not keep: its
/// session ended.
pub fn forget(owner: u64) {
    let mut t = table();
    t.entries
        .retain(|_, e| e.owner != owner || e.keeper.is_some());
    t.apps.remove(&owner);
}

/// `owner` is a session of `app`, which keeps documents ([`kept`]): it
/// resolves the app's kept entries, and every `<n>` minted from now on is
/// above `last`, the highest an earlier launch of the app gave.
pub(crate) fn join(owner: u64, app: &Arc<str>, last: u64) {
    let mut t = table();
    t.apps.insert(owner, app.clone());
    t.last = t.last.max(last);
}

/// Restore a kept entry at its own `<n>` (D4), or move it to where it is now,
/// for `owner`, a session of `app`: `real` is where the object is, `name`
/// the name it had when chosen, `identity` the object recorded. Whether
/// `<n>` resolves to it: the identity is read through the folder retained,
/// so one swapped in at the path in between is refused.
pub(crate) fn adopt(
    n: u64,
    real: &Path,
    name: &str,
    identity: kept::Identity,
    folder: bool,
    owner: u64,
    app: &Arc<str>,
) -> bool {
    let leaf = if folder {
        None
    } else {
        match real.file_name().and_then(|n| n.to_str()) {
            Some(leaf) => Some(leaf.to_owned()),
            None => return false,
        }
    };
    let Some(root) = (if folder { Some(real) } else { real.parent() }) else {
        return false;
    };
    let Some(directory) = retain(root, folder) else {
        return false;
    };
    let found = match &leaf {
        None => kept::Identity::of_file(&directory) == Some((identity, true)),
        Some(leaf) => kept::Identity::at(&directory, leaf) == Some((identity, false)),
    };
    if !found {
        return false;
    }
    let mut t = table();
    // Chosen again where it is now: the entry follows it.
    if t.entries
        .get(&n)
        .is_some_and(|e| e.keeper.as_ref() != Some(app))
    {
        return false;
    }
    t.last = t.last.max(n);
    t.entries.insert(
        n,
        Entry {
            real: real.to_path_buf(),
            name: name.to_owned(),
            owner,
            keeper: Some(app.clone()),
            directory: Arc::new(directory),
            leaf,
        },
    );
    true
}

/// The retained folder a `doc:` path's operation goes through, and the
/// name beneath it, for `owner`; `None` for `doc:/<n>` or the chosen folder
/// itself.
pub(crate) fn target(path: &str, owner: u64) -> Option<(Arc<File>, String)> {
    match resolve(path, owner).ok()? {
        Resolved::Real {
            directory, path, ..
        } if !path.is_empty() => Some((directory, path)),
        _ => None,
    }
}

/// The app `owner` keeps documents for, if it keeps any.
pub(crate) fn app_of(owner: u64) -> Option<Arc<str>> {
    table().apps.get(&owner).cloned()
}

/// What a relaunch leaves of `app`: nothing in this process.
#[cfg(all(test, unix))]
pub(crate) fn relaunch(app: &str) {
    kept::drop_store(app);
    let mut t = table();
    let Table { entries, apps, .. } = &mut *t;
    entries.retain(|_, e| {
        e.keeper.as_deref() != Some(app) && apps.get(&e.owner).map(|a| &**a) != Some(app)
    });
    apps.retain(|_, a| &**a != app);
}

/// Keep entry `n` for `app`: it outlives the session that minted it.
pub(crate) fn keep(n: u64, app: &Arc<str>) {
    if let Some(e) = table().entries.get_mut(&n) {
        e.keeper = Some(app.clone());
    }
}

/// Entry `n`'s real location, its name, and whether it is a folder.
pub(crate) fn entry(n: u64) -> Option<(PathBuf, String, bool)> {
    let t = table();
    let e = t.entries.get(&n)?;
    Some((e.real.clone(), e.name.clone(), e.leaf.is_none()))
}

/// The `<n>` of a `doc:/<n>/…` path.
pub(crate) fn number(path: &str) -> Option<u64> {
    path.strip_prefix(PREFIX)?.split('/').next()?.parse().ok()
}

/// Whether `path` is in the `doc:` namespace.
pub fn is_document(path: &str) -> bool {
    path.starts_with(PREFIX)
}

/// Where a `doc:` path leads.
#[derive(Debug, Clone)]
pub enum Resolved {
    /// `doc:/<n>`: the handle's own directory, holding only its entry.
    Root(String),
    /// An owned directory and a relative name beneath it (empty for the
    /// selected folder itself). A selected file exposes only its own leaf.
    Real {
        directory: Arc<File>,
        path: String,
        /// A selected file is one leaf in its retained parent, not a subtree:
        /// the name it was chosen by, which a kept file keeps when it is
        /// renamed (`path` is its leaf now).
        selected_file: Option<String>,
    },
}

/// Resolve a `doc:` path to its retained directory and relative name, refusing a handle
/// not owned by `owner` (or forgotten), a name that is not the handle's, and any
/// `.`, `..` or empty segment.
pub fn resolve(path: &str, owner: u64) -> std::io::Result<Resolved> {
    resolve_inner(path, owner, false)
}

fn resolve_inner(path: &str, owner: u64, exact_backslash: bool) -> std::io::Result<Resolved> {
    use std::io::{Error, ErrorKind};
    let rest = path
        .strip_prefix(PREFIX)
        .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "not a document path"))?;
    let rest = rest.strip_suffix('/').unwrap_or(rest);
    let mut parts = rest.split('/');
    let n: u64 = parts
        .next()
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "no such document"))?;
    let segments: Vec<&str> = parts.collect();
    let bad: &[char] = if exact_backslash && segments.len() == 1 {
        &['\0']
    } else {
        &['\\', '\0']
    };
    if segments
        .iter()
        .any(|s| s.is_empty() || *s == "." || *s == ".." || s.contains(bad))
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "a document path has no `.`, `..`, backslash, NUL or empty segment",
        ));
    }
    let t = table();
    let entry = t
        .entries
        .get(&n)
        .filter(|entry| entry.reaches(owner, &t.apps))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::NotFound,
                "no such document (it was never opened, or its window closed)",
            )
        })?;
    let Some((first, beneath)) = segments.split_first() else {
        return Ok(Resolved::Root(entry.name.clone()));
    };
    if *first != entry.name {
        return Err(Error::new(ErrorKind::NotFound, "no such document"));
    }
    if entry.leaf.is_some() && !beneath.is_empty() {
        return Err(Error::new(
            ErrorKind::NotADirectory,
            "a document file is not a directory",
        ));
    }
    Ok(Resolved::Real {
        directory: entry.directory.clone(),
        path: entry.leaf.clone().unwrap_or_else(|| beneath.join("/")),
        selected_file: entry.leaf.is_some().then(|| entry.name.clone()),
    })
}

/// Byte length (`0` for a folder) and folder flag of a `doc:` handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub bytes: u64,
    pub folder: bool,
}

const FOLDER: Size = Size {
    bytes: 0,
    folder: true,
};

/// Byte size and folder flag of `path` for `owner`, read through the handle's
/// retained directory without following links or opening file contents.
pub fn size(path: &str, owner: u64) -> std::io::Result<Size> {
    let Resolved::Real {
        directory,
        path,
        selected_file,
    } = resolve_inner(path, owner, cfg!(unix))?
    else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    if path.is_empty() {
        debug_assert!(selected_file.is_none());
        if !directory.metadata()?.is_dir() {
            return Err(std::io::ErrorKind::NotADirectory.into());
        }
        return Ok(FOLDER);
    }
    debug_assert!(selected_file.is_none() || !path.contains('/'));
    #[cfg(not(any(unix, windows)))]
    return Err(std::io::ErrorKind::Unsupported.into());
    #[cfg(any(unix, windows))]
    {
        let (parents, leaf) = path.rsplit_once('/').unwrap_or(("", &path));
        let mut dir: Option<File> = None;
        for part in parents.split('/').filter(|p| !p.is_empty()) {
            dir = Some(open_traverse_dir(dir.as_ref().unwrap_or(&directory), part)?);
        }
        size_at(
            dir.as_ref().unwrap_or(&directory),
            leaf,
            selected_file.is_some(),
        )
    }
}

#[cfg(unix)]
fn open_traverse_dir(parent: &File, part: &str) -> std::io::Result<File> {
    // Search-only descriptors traverse `0o111` intermediate directories with O_DIRECTORY/O_NOFOLLOW.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const TRAVERSE: i32 = libc::O_PATH;
    #[cfg(target_vendor = "apple")]
    const TRAVERSE: i32 = libc::O_SEARCH;
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    const TRAVERSE: i32 = libc::O_RDONLY;
    crate::storage::openat_unix(parent, part, TRAVERSE | libc::O_DIRECTORY, 0)
}

#[cfg(unix)]
fn size_of_stat(stat: &libc::stat, selected_file: bool) -> std::io::Result<Size> {
    use std::io::ErrorKind;
    // `st_mode` is `u32` on 32-bit bionic while `mode_t` and `S_IF*` are `u16`.
    #[allow(clippy::unnecessary_cast)]
    let kind = (stat.st_mode as libc::mode_t) & libc::S_IFMT;
    match kind {
        libc::S_IFLNK => Err(ErrorKind::PermissionDenied.into()),
        libc::S_IFREG => Ok(Size {
            bytes: u64::try_from(stat.st_size).map_err(|_| ErrorKind::InvalidData)?,
            folder: false,
        }),
        libc::S_IFDIR if !selected_file => Ok(FOLDER),
        libc::S_IFDIR => Err(ErrorKind::IsADirectory.into()),
        _ => Err(ErrorKind::InvalidInput.into()),
    }
}

#[cfg(unix)]
fn size_at(dir: &File, leaf: &str, selected_file: bool) -> std::io::Result<Size> {
    debug_assert!(!leaf.is_empty() && leaf != "." && leaf != "..");
    let stat = crate::storage::fstatat_unix(dir, leaf)?;
    size_of_stat(&stat, selected_file)
}

#[cfg(windows)]
mod win {
    use super::{File, Size, FOLDER};
    use std::io::{self, ErrorKind};
    use std::os::windows::io::{AsRawHandle, FromRawHandle};
    use windows_sys::Wdk::{Foundation::*, Storage::FileSystem::*};
    use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*, System::IO::*};

    fn open_rel(parent: &File, part: &str, dir: bool) -> io::Result<(File, std::fs::Metadata)> {
        if part.is_empty() || part.contains(':') {
            return Err(ErrorKind::InvalidInput.into());
        }
        let mut utf16: Vec<u16> = part.encode_utf16().collect();
        let len =
            u16::try_from(utf16.len().saturating_mul(2)).map_err(|_| ErrorKind::InvalidInput)?;
        let name = UNICODE_STRING {
            Length: len,
            MaximumLength: len,
            Buffer: utf16.as_mut_ptr(),
        };
        let attrs = OBJECT_ATTRIBUTES {
            Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
            RootDirectory: parent.as_raw_handle(),
            ObjectName: &name,
            Attributes: OBJ_CASE_INSENSITIVE,
            ..Default::default()
        };
        let (mut handle, mut status) = (std::ptr::null_mut(), IO_STATUS_BLOCK::default());
        let access = FILE_READ_ATTRIBUTES | SYNCHRONIZE | if dir { FILE_TRAVERSE } else { 0 };
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let opts = FILE_OPEN_REPARSE_POINT
            | FILE_SYNCHRONOUS_IO_NONALERT
            | if dir { FILE_DIRECTORY_FILE } else { 0 };
        // SAFETY: `parent`, `attrs`, `name`, and `utf16` live through the call.
        let nt = unsafe { NtOpenFile(&mut handle, access, &attrs, &mut status, share, opts) };
        if nt < 0 {
            // SAFETY: `RtlNtStatusToDosError` accepts any NTSTATUS value.
            return Err(io::Error::from_raw_os_error(
                unsafe { RtlNtStatusToDosError(nt) } as i32,
            ));
        }
        // SAFETY: a successful `NtOpenFile` transfers ownership of `handle`.
        let file = unsafe { File::from_raw_handle(handle) };
        let meta = file.metadata()?;
        // `File::metadata` checks `FileAttributeTagInfo` for name-surrogate tags (symlinks,
        // junctions), keeping cloud placeholders and WOF files readable without hydrating them.
        if meta.file_type().is_symlink() {
            return Err(ErrorKind::PermissionDenied.into());
        }
        Ok((file, meta))
    }

    pub(super) fn open_traverse_dir(parent: &File, part: &str) -> io::Result<File> {
        open_rel(parent, part, true).map(|(f, _)| f)
    }

    pub(super) fn size_at(dir: &File, leaf: &str, selected_file: bool) -> io::Result<Size> {
        let (_, meta) = open_rel(dir, leaf, false)?;
        match (meta.is_dir(), meta.is_file()) {
            (true, _) if selected_file => Err(ErrorKind::IsADirectory.into()),
            (true, _) => Ok(FOLDER),
            (_, true) => Ok(Size {
                bytes: meta.len(),
                folder: false,
            }),
            _ => Err(ErrorKind::InvalidInput.into()),
        }
    }
}
#[cfg(windows)]
use win::{open_traverse_dir, size_at};

#[cfg(not(any(unix, windows)))]
fn size_at(_: &File, _: &str, _: bool) -> std::io::Result<Size> {
    Err(std::io::ErrorKind::Unsupported.into())
}

/// The folder a picker opens at for `path` (LLP 1173 D2, `startIn`): a
/// chosen folder, or one beneath it, itself; a chosen file's, or a file
/// beneath a chosen folder's, parent. `None` for a path `owner` does not
/// hold, or a folder that is no longer there.
pub fn folder(path: &str, owner: u64) -> Option<PathBuf> {
    resolve(path, owner).ok()?;
    let (real, _, chosen_folder) = entry(number(path)?)?;
    let beneath = path.trim_end_matches('/').splitn(4, '/').nth(3);
    let at = match beneath {
        Some(beneath) if chosen_folder => real.join(beneath),
        _ => real,
    };
    if at.is_dir() {
        return Some(at);
    }
    at.parent().filter(|p| p.is_dir()).map(Path::to_path_buf)
}

/// The topic an answer watches for a document (LLP 1069.010.000 D1): the
/// runner asks it again when the host announces this topic.
pub fn watch_topic(path: &str, recursive: bool) -> String {
    format!("{}{path}", if recursive { WATCH_RECURSIVE } else { WATCH })
}

const WATCH: &str = "doc-watch:";
const WATCH_RECURSIVE: &str = "doc-watch-recursive:";

/// A document watch, as a host listens for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    /// The topic to announce.
    pub topic: String,
    /// The watched `doc:` path, as the answer named it.
    pub path: String,
    /// The watched file or folder on disk, as minted.
    pub real: PathBuf,
    /// The folder a host's watcher listens to: the folder itself, or a
    /// file's folder.
    pub folder: PathBuf,
    /// The whole subtree, not only a folder's own entries.
    pub recursive: bool,
}

/// The real location of a watch topic `owner` may read, or `None` for
/// another topic, a forgotten handle or a `doc:/<n>` root.
pub fn watched(topic: &str, owner: u64) -> Option<Watched> {
    let (path, recursive) = match topic.strip_prefix(WATCH_RECURSIVE) {
        Some(path) => (path, true),
        None => (topic.strip_prefix(WATCH)?, false),
    };
    let Resolved::Real {
        path: relative,
        selected_file,
        ..
    } = resolve(path, owner).ok()?
    else {
        return None;
    };
    let n: u64 = path[PREFIX.len()..].split('/').next()?.parse().ok()?;
    let base = table().entries.get(&n)?.real.clone();
    let real = if selected_file.is_some() || relative.is_empty() {
        base
    } else {
        base.join(&relative)
    };
    let folder = if real.is_dir() {
        real.clone()
    } else {
        real.parent()?.to_path_buf()
    };
    Some(Watched {
        topic: topic.to_owned(),
        path: path.to_owned(),
        real,
        folder,
        recursive,
    })
}

/// Whether a change at `changed` on disk is in a watch's scope: the file
/// itself; a folder's own entries; or, recursive, anything beneath it.
pub fn covers(watch: &Watched, changed: &Path) -> bool {
    changed == watch.real
        || if watch.recursive {
            changed.starts_with(&watch.real)
        } else {
            watch.real.is_dir() && changed.parent() == Some(watch.real.as_path())
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_vendor = "apple")]
    fn a_selected_file_does_not_require_listing_its_parent() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::io::AsRawFd;
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-file-scope-{}", std::process::id())),
        );
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("selected.md"), "selected").unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o111)).unwrap();
        let doc = mint(&root.join("selected.md"), 7203);
        let listed = std::fs::read_dir(&root);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            listed.is_err(),
            "the parent must not be readable in this test"
        );
        let doc = doc.expect("the selected file needs only parent lookup access");
        let Resolved::Real {
            directory, path, ..
        } = resolve(&doc, 7203).unwrap()
        else {
            panic!()
        };
        assert_eq!(path, "selected.md");
        let fd = unsafe {
            libc::openat(
                directory.as_raw_fd(),
                c"selected.md".as_ptr(),
                libc::O_RDONLY,
            )
        };
        assert!(
            fd >= 0,
            "the retained directory must permit opening the selected file"
        );
        unsafe { libc::close(fd) };
        assert_eq!(
            size(&doc, 7203).unwrap(),
            Size {
                bytes: 8,
                folder: false,
            }
        );
        assert!(resolve(&format!("{doc}/other.md"), 7203).is_err());
        forget(7203);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_sized_mint_enters_only_what_it_could_size() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-sized-{}", std::process::id())),
        );
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.md"), "abc").unwrap();
        let socket = root.join("socket");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let refused = mint_sized(&socket, 7208).unwrap_err();
        assert_eq!(refused.kind(), std::io::ErrorKind::InvalidInput);
        assert_eq!(refused.to_string(), "it is not a file or folder");
        assert_eq!(
            handed_size(&socket).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );
        assert!(mint_sized(&root.join("gone.md"), 7208).is_err());
        assert!(
            table().entries.values().all(|e| e.owner != 7208),
            "a refused path holds no folder"
        );
        let (doc, size) = mint_sized(&root.join("a.md"), 7208).unwrap();
        assert!(doc.ends_with("/a.md"));
        assert_eq!(
            size,
            Size {
                bytes: 3,
                folder: false,
            }
        );
        assert_eq!(super::size(&doc, 7208).unwrap(), size);
        assert_eq!(handed_size(&root.join("a.md")).unwrap(), size);
        // A dropped link stands for its target, as `mint` resolves a picker's choice.
        std::os::unix::fs::symlink(root.join("a.md"), root.join("alias.md")).unwrap();
        let (aliased, aliased_size) = mint_sized(&root.join("alias.md"), 7208).unwrap();
        assert_eq!((aliased.as_str(), aliased_size), (doc.as_str(), size));
        let (folder, size) = mint_sized(&root, 7208).unwrap();
        assert_eq!(size, FOLDER);
        assert_eq!(super::size(&folder, 7208).unwrap(), FOLDER);
        forget(7208);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_checked_path_is_minted_from_the_folder_its_check_held() {
        use std::os::unix::fs::symlink;
        use std::os::unix::io::AsRawFd;
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-checked-{}", std::process::id())),
        );
        std::fs::create_dir_all(root.join("shared")).unwrap();
        std::fs::write(root.join("shared/a.md"), "a").unwrap();
        std::fs::write(root.join("secret.md"), "secret").unwrap();
        let shared = std::fs::canonicalize(root.join("shared")).unwrap();
        symlink(&shared, root.join("link")).unwrap();
        use std::os::unix::net::UnixListener;
        let checked_file = Checked::of(&shared.join("a.md")).unwrap();
        assert_eq!(
            checked_file.size(),
            Size {
                bytes: 1,
                folder: false,
            }
        );
        assert!(mint_checked(checked_file, 7205).is_some());
        let checked_folder = Checked::of(&shared).expect("a folder");
        assert_eq!(
            checked_folder.size(),
            Size {
                bytes: 0,
                folder: true,
            }
        );
        let through = std::fs::canonicalize(&root).unwrap().join("link/a.md");
        assert!(Checked::of(&through).is_none(), "a path through a link");
        symlink(root.join("secret.md"), shared.join("b.md")).unwrap();
        assert!(
            Checked::of(&shared.join("b.md")).is_none(),
            "a leaf that is a link"
        );
        let sock = shared.join("sock");
        let _listener = UnixListener::bind(&sock).unwrap();
        assert!(
            Checked::of(&sock).is_none(),
            "a non-regular entry is rejected on the worker before minting"
        );
        // The folder moves, and another takes its path, between the check and the mint
        let checked = Checked::of(&shared.join("a.md")).unwrap();
        std::fs::rename(&shared, root.join("moved")).unwrap();
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join("a.md"), "replacement").unwrap();
        assert_eq!(
            checked.size(),
            Size {
                bytes: 1,
                folder: false,
            },
            "worker-checked size stays on the original file without re-statting"
        );
        let doc = mint_checked(checked, 7205).unwrap();
        let Resolved::Real {
            directory, path, ..
        } = resolve(&doc, 7205).unwrap()
        else {
            panic!("a checked file resolves to its folder")
        };
        let read =
            std::fs::read_to_string(format!("/proc/self/fd/{}/{path}", directory.as_raw_fd()));
        assert_eq!(
            read.unwrap(),
            "a",
            "the folder the check held, not the one now at its path"
        );
        forget(7205);
    }

    #[test]
    fn a_picker_starts_in_a_handles_folder() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-start-{}", std::process::id())),
        );
        std::fs::create_dir_all(root.join("notes/deep")).unwrap();
        std::fs::write(root.join("notes/a.md"), "a").unwrap();
        let real = std::fs::canonicalize(root.join("notes")).unwrap();
        let notes = mint(&root.join("notes"), 7204).unwrap();
        let file = mint(&root.join("notes/a.md"), 7204).unwrap();
        assert_eq!(folder(&notes, 7204), Some(real.clone()));
        assert_eq!(
            folder(&format!("{notes}/deep"), 7204),
            Some(real.join("deep"))
        );
        assert_eq!(folder(&format!("{notes}/a.md"), 7204), Some(real.clone()));
        assert_eq!(folder(&file, 7204), Some(real.clone()));
        assert_eq!(folder(&notes, 7205), None, "another session's handle");
        assert_eq!(folder(&format!("{notes}/../x"), 7204), None);
        assert_eq!(folder("doc:/999999/notes", 7204), None);
        forget(7204);
        assert_eq!(folder(&notes, 7204), None, "a forgotten handle");
    }

    #[test]
    fn a_watch_covers_its_file_its_folders_entries_or_its_subtree() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-watch-{}", std::process::id())),
        );
        std::fs::create_dir_all(root.join("notes/deep")).unwrap();
        std::fs::write(root.join("notes/a.md"), "a").unwrap();
        let folder = mint(&root.join("notes"), 7201).unwrap();
        let file = open_route(root.join("notes/a.md").to_str().unwrap(), 7201).unwrap();
        let real = std::fs::canonicalize(root.join("notes")).unwrap();
        let w = watched(&watch_topic(&folder, false), 7201).unwrap();
        assert_eq!(
            (w.real.clone(), w.folder.clone()),
            (real.clone(), real.clone())
        );
        assert!(covers(&w, &real.join("b.md")));
        assert!(
            !covers(&w, &real.join("deep/c.md")),
            "a folder's watch is its own entries"
        );
        let r = watched(&watch_topic(&folder, true), 7201).unwrap();
        assert!(covers(&r, &real.join("deep/c.md")));
        let f = watched(&watch_topic(&file, false), 7201).unwrap();
        assert_eq!(f.folder, real);
        assert!(covers(&f, &real.join("a.md")) && !covers(&f, &real.join("b.md")));
        assert!(
            watched(&watch_topic(&folder, false), 7202).is_none(),
            "another session's"
        );
        assert!(watched("meter", 7201).is_none());
        forget(7201);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_document_handle_belongs_to_its_minting_session() {
        let folder = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-owner-{}", std::process::id())),
        );
        std::fs::create_dir_all(&folder).unwrap();
        let doc = mint(&folder, 7101).unwrap();
        assert!(matches!(resolve(&doc, 7101), Ok(Resolved::Real { .. })));
        assert!(resolve(&doc, 7102)
            .unwrap_err()
            .to_string()
            .contains("no such document"));
        let root = format!("doc:/{}", doc[PREFIX.len()..].split('/').next().unwrap());
        assert!(matches!(resolve(&root, 7101), Ok(Resolved::Root(_))));
        assert!(resolve(&root, 7102).is_err());
        forget(7102);
        assert!(resolve(&doc, 7101).is_ok());
        forget(7101);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_minted_path_resolves_beneath_its_handle_and_nowhere_else() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-test-{}", std::process::id())),
        );
        let folder = root.join("notes");
        std::fs::create_dir_all(&folder).unwrap();
        let doc = mint(&folder, 7001).unwrap();
        assert!(doc.starts_with("doc:/") && doc.ends_with("/notes"), "{doc}");
        assert_eq!(mint(&folder, 7001).unwrap(), doc, "minting again reuses it");
        let Resolved::Real {
            directory, path, ..
        } = resolve(&format!("{doc}/a/b.md"), 7001).unwrap()
        else {
            panic!()
        };
        assert!(directory.metadata().unwrap().is_dir());
        assert_eq!(path, "a/b.md");
        let n = doc.trim_start_matches(PREFIX).split('/').next().unwrap();
        assert!(
            matches!(resolve(&format!("doc:/{n}"), 7001).unwrap(), Resolved::Root(name) if name == "notes")
        );
        assert!(resolve(&format!("{doc}/../x"), 7001).is_err());
        assert!(resolve(&format!("doc:/{n}/other/x"), 7001).is_err());
        assert!(resolve("doc:/0/x", 7001).is_err());
        assert!(resolve("app:/data/x", 7001).is_err());
        forget(7001);
        assert!(
            resolve(&doc, 7001).is_err(),
            "a forgotten handle reads nothing"
        );
        assert!(mint(Path::new("/"), 7001).is_none());
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn an_open_route_selects_a_file_symlinks_target() {
        use std::os::unix::fs::symlink;
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-route-{}", std::process::id())),
        );
        std::fs::create_dir_all(root.join("chosen")).unwrap();
        std::fs::create_dir_all(root.join("outside")).unwrap();
        let target = root.join("outside/note.md");
        std::fs::write(&target, "selected").unwrap();
        let link = root.join("chosen/link.md");
        symlink(&target, &link).unwrap();
        let doc = open_route(link.to_str().unwrap(), 7002).unwrap();
        assert!(doc.ends_with("/outside/note.md"), "{doc}");
        let Resolved::Real {
            directory, path, ..
        } = resolve(&doc, 7002).unwrap()
        else {
            panic!()
        };
        assert_eq!(path, "note.md");
        assert!(directory.metadata().unwrap().is_dir());
        assert!(open_route(root.join("missing.md").to_str().unwrap(), 7002).is_none());
        forget(7002);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn selecting_a_replacement_folder_mints_its_own_handle() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-repick-{}", std::process::id())),
        );
        let chosen = root.join("chosen");
        let moved = root.join("moved");
        std::fs::create_dir_all(&chosen).unwrap();
        let old = mint(&chosen, 7003).unwrap();
        std::fs::rename(&chosen, &moved).unwrap();
        std::fs::create_dir(&chosen).unwrap();
        let new = mint(&chosen, 7003).unwrap();
        assert_ne!(old, new);
        assert_eq!(mint(&chosen, 7003).unwrap(), new);
        let Resolved::Real {
            directory: old_dir, ..
        } = resolve(&old, 7003).unwrap()
        else {
            panic!()
        };
        let Resolved::Real {
            directory: new_dir, ..
        } = resolve(&new, 7003).unwrap()
        else {
            panic!()
        };
        assert_ne!(
            same_file::Handle::from_file(old_dir.try_clone().unwrap()).unwrap(),
            same_file::Handle::from_file(new_dir.try_clone().unwrap()).unwrap()
        );
        forget(7003);
        drop((old_dir, new_dir));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_selected_name_that_is_not_utf8_never_addresses_its_lossy_spelling() {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-name-{}", std::process::id())),
        );
        std::fs::create_dir_all(&root).unwrap();
        let invalid = root.join(OsString::from_vec(b"note-\xff.md".to_vec()));
        let other = root.join("note-\u{fffd}.md");
        // Apple's filesystem rejects these names itself. Still test a save
        // selection there; Unix filesystems that admit the name test opening it.
        #[cfg(not(target_vendor = "apple"))]
        std::fs::write(&invalid, "selected").unwrap();
        std::fs::write(&other, "different").unwrap();
        assert!(mint(&invalid, 7004).is_none());
        assert!(open_route(invalid.to_string_lossy().as_ref(), 7004).is_some());
        // The valid spelling explicitly chooses the different file; the raw
        // selected filename above must not silently alias it.
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "different");
        forget(7004);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn size_reads_files_and_folders_through_the_retained_directory_and_refuses_links_and_others() {
        let root = crate::TempDir(
            std::env::temp_dir().join(format!("exact-docs-size-{}", std::process::id())),
        );
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("picked");
        let nested = root.join("photos");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(nested.join("sub")).unwrap();
        let empty = dir.join("empty.txt");
        let note = dir.join("note, a.txt");
        let outside_dir = root.join("outside-dir");
        std::fs::create_dir_all(&outside_dir).unwrap();
        let outside = root.join("outside.txt");
        std::fs::write(&empty, b"").unwrap();
        std::fs::write(&note, b"hello, world!").unwrap();
        std::fs::write(nested.join("sub/item.bin"), b"12345").unwrap();
        std::fs::write(outside_dir.join("secret.txt"), b"secret").unwrap();
        std::fs::write(&outside, b"0123456789abcdef").unwrap();

        let owner = 7206;
        let other = 7207;
        let empty_doc = mint(&empty, owner).unwrap();
        let note_doc = mint(&note, owner).unwrap();
        let folder_doc = mint(&nested, owner).unwrap();

        assert_eq!(
            size(&empty_doc, owner).unwrap(),
            Size {
                bytes: 0,
                folder: false,
            }
        );
        assert_eq!(
            size(&note_doc, owner).unwrap(),
            Size {
                bytes: 13,
                folder: false,
            }
        );
        assert_eq!(
            size(&folder_doc, owner).unwrap(),
            Size {
                bytes: 0,
                folder: true,
            }
        );
        assert_eq!(
            size(&format!("{folder_doc}/sub"), owner).unwrap(),
            Size {
                bytes: 0,
                folder: true,
            }
        );
        assert_eq!(
            size(&format!("{folder_doc}/sub/item.bin"), owner).unwrap(),
            Size {
                bytes: 5,
                folder: false,
            }
        );

        // Another owner and synthetic root handles are refused.
        assert_eq!(
            size(&note_doc, other).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            size(&folder_doc, other).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        let n = number(&note_doc).unwrap();
        assert_eq!(
            size(&format!("{PREFIX}{n}"), owner).unwrap_err().kind(),
            std::io::ErrorKind::InvalidInput
        );

        // Replacing the parent directory at its pathname still reads through the retained directory.
        let moved = root.join("moved");
        std::fs::rename(&dir, &moved).unwrap();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("note, a.txt"), b"replacement-longer-bytes").unwrap();
        assert_eq!(
            size(&note_doc, owner).unwrap(),
            Size {
                bytes: 13,
                folder: false,
            }
        );

        // A leaf or parent replaced by a link after minting is refused without following it;
        // exact minted Unix handles with literal backslashes and search-only intermediate
        // directories remain readable.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let special = moved.join("tab\tline\nbreak.txt");
            std::fs::write(&special, b"abc").unwrap();
            let special_doc = mint(&special, owner).unwrap();
            assert_eq!(
                size(&special_doc, owner).unwrap(),
                Size {
                    bytes: 3,
                    folder: false,
                }
            );
            let backslash = moved.join(r"a\b.txt");
            let backslash_dir = moved.join(r"dir\b");
            std::fs::write(&backslash, b"xyz").unwrap();
            std::fs::create_dir(&backslash_dir).unwrap();
            let backslash_doc = mint(&backslash, owner).unwrap();
            let backslash_dir_doc = mint(&backslash_dir, owner).unwrap();
            assert_eq!(
                size(&backslash_doc, owner).unwrap(),
                Size {
                    bytes: 3,
                    folder: false,
                }
            );
            assert_eq!(
                size(&backslash_doc, other).unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
            assert_eq!(
                size(&backslash_dir_doc, owner).unwrap(),
                Size {
                    bytes: 0,
                    folder: true,
                }
            );
            // Descendant validation still rejects backslashes and traversal beneath a file.
            assert_eq!(
                size(&format!(r"{folder_doc}/a\b.txt"), owner)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::InvalidInput
            );
            assert!(size(&format!("{backslash_doc}/child"), owner).is_err());

            // A search-only (`0o111`) intermediate directory traverses without read permission
            // while still refusing symlinks beneath it.
            let search_only = nested.join("x");
            std::fs::create_dir(&search_only).unwrap();
            std::fs::write(search_only.join("n.txt"), b"123").unwrap();
            std::os::unix::fs::symlink(&outside_dir, search_only.join("escape")).unwrap();
            std::fs::set_permissions(&search_only, std::fs::Permissions::from_mode(0o111)).unwrap();
            let read_dir_res = std::fs::read_dir(&search_only);
            let under_x = size(&format!("{folder_doc}/x/n.txt"), owner);
            let x_folder = size(&format!("{folder_doc}/x"), owner);
            let x_escape = size(&format!("{folder_doc}/x/escape/secret.txt"), owner);
            std::fs::set_permissions(&search_only, std::fs::Permissions::from_mode(0o700)).unwrap();
            // Root or a process with CAP_DAC_OVERRIDE/CAP_DAC_READ_SEARCH can bypass `0o111`.
            // SAFETY: geteuid has no preconditions.
            let bypasses_mode = unsafe { libc::geteuid() } == 0
                || (cfg!(target_os = "linux")
                    && std::fs::read_to_string("/proc/self/status")
                        .ok()
                        .and_then(|s| {
                            s.lines()
                                .find_map(|l| l.strip_prefix("CapEff:\t"))
                                .and_then(|hex| u64::from_str_radix(hex.trim(), 16).ok())
                        })
                        .is_some_and(|caps| caps & ((1 << 1) | (1 << 2)) != 0));
            if !bypasses_mode {
                assert!(read_dir_res.is_err(), "x must be search-only");
            }
            assert_eq!(
                under_x.unwrap(),
                Size {
                    bytes: 3,
                    folder: false,
                }
            );
            assert_eq!(
                x_folder.unwrap(),
                Size {
                    bytes: 0,
                    folder: true,
                }
            );
            assert!(
                x_escape.is_err(),
                "search-only traversal must not follow links"
            );

            std::fs::remove_file(moved.join("note, a.txt")).unwrap();
            std::os::unix::fs::symlink(&outside, moved.join("note, a.txt")).unwrap();
            assert_eq!(
                size(&note_doc, owner).unwrap_err().kind(),
                std::io::ErrorKind::PermissionDenied
            );
            std::os::unix::fs::symlink(&outside_dir, nested.join("escape")).unwrap();
            assert!(size(&format!("{folder_doc}/escape/secret.txt"), owner).is_err());
        }

        #[cfg(windows)]
        {
            fn junction(target: &Path, link: &Path) {
                // Paths travel through environment values, never parsed PowerShell source.
                let output = std::process::Command::new("powershell.exe")
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "New-Item -ItemType Junction -Path $env:EXACT_TEST_JUNCTION_LINK -Value $env:EXACT_TEST_JUNCTION_TARGET -ErrorAction Stop | Out-Null",
                    ])
                    .env("EXACT_TEST_JUNCTION_TARGET", target)
                    .env("EXACT_TEST_JUNCTION_LINK", link)
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }

            // Replacing an intermediate directory or a selected file with a junction
            // must be refused without following the reparse point.
            let sub = nested.join("sub");
            std::fs::remove_dir_all(&sub).unwrap();
            junction(&outside_dir, &sub);
            assert_eq!(
                size(&format!("{folder_doc}/sub"), owner)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::PermissionDenied
            );
            assert_eq!(
                size(&format!("{folder_doc}/sub/secret.txt"), owner)
                    .unwrap_err()
                    .kind(),
                std::io::ErrorKind::PermissionDenied
            );

            let note_moved = moved.join("note, a.txt");
            std::fs::remove_file(&note_moved).unwrap();
            junction(&outside_dir, &note_moved);
            assert_eq!(
                size(&note_doc, owner).unwrap_err().kind(),
                std::io::ErrorKind::PermissionDenied
            );
        }

        // A selected file replaced by a directory after minting is refused.
        std::fs::remove_file(moved.join("empty.txt")).unwrap();
        std::fs::create_dir(moved.join("empty.txt")).unwrap();
        assert_eq!(
            size(&empty_doc, owner).unwrap_err().kind(),
            std::io::ErrorKind::IsADirectory
        );

        forget(owner);
        assert_eq!(
            size(&folder_doc, owner).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_directly_under_root_mints_itself_without_exposing_root() {
        let owner = 99_991;
        assert_eq!(open_route("/", owner), None);

        let root_file = open_file(Path::new("/exact-root-note.md"), owner)
            .expect("a file directly under `/` mints a single-file handle");
        assert!(root_file.starts_with(PREFIX), "{root_file}");
        assert!(root_file.ends_with("/exact-root-note.md"), "{root_file}");

        let handle_prefix = root_file.rsplit_once('/').unwrap().0;
        let Resolved::Real {
            path,
            selected_file,
            ..
        } = resolve(&root_file, owner).expect("selected root file resolves")
        else {
            panic!("expected Resolved::Real for root file");
        };
        assert_eq!(path, "exact-root-note.md");
        assert_eq!(selected_file.as_deref(), Some("exact-root-note.md"));
        assert!(
            resolve(&format!("{handle_prefix}/etc"), owner).is_err(),
            "siblings under `/` must not be reachable through a root-file handle"
        );

        if Path::new("/.file").is_file() {
            let live = open_route("/.file", owner).expect("open_route mints /.file");
            assert!(
                live.starts_with(PREFIX) && live.ends_with("/.file"),
                "{live}"
            );
        }

        forget(owner);
    }
}
