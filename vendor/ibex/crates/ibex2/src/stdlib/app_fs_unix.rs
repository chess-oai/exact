//! Host-selected app directories, anchored by directory descriptors.
//! @ref LLP 0059.000#311-fs--delegating-capability-bearing-author-required — app paths
use crate::stdlib::fs::{FsOp, FsResult, Stat};
use crate::{
    boundary::HostError,
    grant::{GrantSet, Operation},
};
use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Write},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
    sync::Arc,
};

/// The host supplies existing absolute directories; symbolic link roots are
/// refused. Handles pin the selected directories even if their names are
/// subsequently moved or replaced.
#[derive(Clone, Debug)]
pub struct AppDirectories {
    roots: Arc<[Option<File>; 3]>,
    paths: Arc<[std::path::PathBuf; 3]>,
}
fn error(e: impl std::fmt::Display) -> HostError {
    HostError::Failed(format!("filesystem: {e}"))
}
fn name(s: &str) -> io::Result<CString> {
    CString::new(s).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))
}
fn open_at(dir: &File, path: &str, flags: i32) -> io::Result<File> {
    open_at_mode(dir, path, flags, 0o600)
}
fn open_at_mode(dir: &File, path: &str, flags: i32, mode: u32) -> io::Result<File> {
    let path = name(path)?;
    open_at_raw(dir, &path, flags, mode)
}
fn open_at_raw(dir: &File, path: &CStr, flags: i32, mode: u32) -> io::Result<File> {
    // SAFETY: the descriptor and terminated pathname are live throughout openat.
    let fd = unsafe {
        libc::openat(
            dir.as_raw_fd(),
            path.as_ptr(),
            flags | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            mode,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
fn directory(dir: &File, path: &str) -> io::Result<File> {
    open_at(dir, path, libc::O_RDONLY | libc::O_DIRECTORY)
}
/// The directory `path` names, its links followed.
pub(crate) fn open_directory(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    (std::fs::OpenOptions::new().read(true))
        .custom_flags(libc::O_DIRECTORY | libc::O_CLOEXEC)
        .open(path)
}
/// The directory `name` in `dir`, refusing a link.
pub(crate) fn directory_at(dir: &File, name: &std::ffi::OsStr) -> io::Result<File> {
    use std::os::unix::ffi::OsStrExt;
    let name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
    directory_raw(dir, &name)
}
/// What the link `name` in `dir` points to.
pub(crate) fn link_at(dir: &File, name: &std::ffi::OsStr) -> io::Result<std::ffi::OsString> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let name = CString::new(name.as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))?;
    let mut buf = vec![0u8; libc::PATH_MAX as usize + 1];
    // SAFETY: the descriptor, the terminated name and the buffer are live
    // throughout readlinkat, which writes at most `buf.len()` bytes.
    let n = unsafe {
        libc::readlinkat(
            dir.as_raw_fd(),
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
        )
    };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    buf.truncate(n as usize);
    Ok(std::ffi::OsString::from_vec(buf))
}
fn directory_raw(dir: &File, path: &CStr) -> io::Result<File> {
    open_at_raw(dir, path, libc::O_RDONLY | libc::O_DIRECTORY, 0o600)
}
fn mkdir(dir: &File, path: &str) -> io::Result<()> {
    mkdir_mode(dir, path, 0o700)
}
fn mkdir_mode(dir: &File, path: &str, mode: libc::mode_t) -> io::Result<()> {
    let path = name(path)?;
    if unsafe { libc::mkdirat(dir.as_raw_fd(), path.as_ptr(), mode) } == 0 {
        Ok(())
    } else {
        let e = io::Error::last_os_error();
        if e.kind() == io::ErrorKind::AlreadyExists {
            Ok(())
        } else {
            Err(e)
        }
    }
}
fn unlink(dir: &File, path: &str, is_dir: bool) -> io::Result<()> {
    let path = name(path)?;
    unlink_raw(dir, &path, is_dir)
}
fn unlink_raw(dir: &File, path: &CStr, is_dir: bool) -> io::Result<()> {
    if unsafe {
        libc::unlinkat(
            dir.as_raw_fd(),
            path.as_ptr(),
            if is_dir { libc::AT_REMOVEDIR } else { 0 },
        )
    } == 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
fn rename(from: &File, source: &str, to: &File, target: &str) -> io::Result<()> {
    let source = name(source)?;
    let target = name(target)?;
    if unsafe {
        libc::renameat(
            from.as_raw_fd(),
            source.as_ptr(),
            to.as_raw_fd(),
            target.as_ptr(),
        )
    } == 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
fn each_name(
    dir: &File,
    limit: usize,
    mut visit: impl FnMut(&CStr) -> io::Result<()>,
) -> io::Result<()> {
    let duplicate = directory(dir, ".")?;
    use std::os::fd::IntoRawFd;
    let fd = duplicate.into_raw_fd();
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() {
        unsafe { libc::close(fd) };
        return Err(io::Error::last_os_error());
    }
    let mut count = 0;
    let mut failure = None;
    loop {
        // POSIX distinguishes EOF from failure using errno. A stale errno from
        // a successful visit must not hide or invent an enumeration error.
        #[cfg(target_vendor = "apple")]
        unsafe {
            *libc::__error() = 0;
        }
        #[cfg(target_os = "linux")]
        unsafe {
            *libc::__errno_location() = 0;
        }
        #[cfg(target_os = "android")]
        unsafe {
            *libc::__errno() = 0;
        }
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
            {
                let error = io::Error::last_os_error();
                if error.raw_os_error().is_some_and(|code| code != 0) {
                    failure = Some(error);
                }
            }
            break;
        }
        let s = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if s.to_bytes() != b"." && s.to_bytes() != b".." {
            if let Err(error) = visit(s) {
                failure = Some(error);
                break;
            }
            count += 1;
            if count == limit {
                break;
            }
        }
    }
    unsafe { libc::closedir(stream) };
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(())
}
fn names(dir: &File) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut used = 0;
    each_name(dir, usize::MAX, |s| {
        crate::stdlib::fs::push_name(&mut out, &mut used, s.to_string_lossy().into_owned())
    })?;
    out.sort();
    Ok(out)
}
fn batch_names(dir: &File) -> io::Result<Vec<CString>> {
    let mut out = Vec::new();
    each_name(dir, 256, |s| {
        out.push(s.to_owned());
        Ok(())
    })?;
    Ok(out)
}
fn require_progress(dir: &File, entries: &[CString], removed: bool) -> io::Result<bool> {
    if removed {
        return Ok(false);
    }
    let next = batch_names(dir)?;
    if next.is_empty() {
        Ok(true)
    } else if next == entries {
        Err(io::Error::from_raw_os_error(libc::ENOTEMPTY))
    } else {
        Ok(false)
    }
}
fn remove(dir: &File, path: &str) -> io::Result<()> {
    remove_raw(dir, &name(path)?).map(|_| ())
}
fn remove_raw(dir: &File, path: &CStr) -> io::Result<bool> {
    match directory_raw(dir, path) {
        Ok(child) => {
            loop {
                let entries = batch_names(&child)?;
                if entries.is_empty() {
                    break;
                }
                let mut removed = false;
                for entry in &entries {
                    removed |= remove_raw(&child, entry)?;
                }
                if require_progress(&child, &entries, removed)? {
                    break;
                }
            }
            unlink_raw(dir, path, true).map(|_| true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => unlink_raw(dir, path, false).map(|_| true),
    }
}
#[path = "app_fs_create.rs"]
mod create;
pub(crate) use create::create_below;
use create::{atomic, atomic_in};
#[path = "app_fs_staging.rs"]
pub(super) mod staging;

/// A folder where `what` needs a file: EISDIR, the code a write to one gets
/// from the kernel and the web's store gives every such operation.
fn is_directory(what: &str) -> HostError {
    error(format!(
        "{what} needs a regular file: {}",
        io::Error::from_raw_os_error(libc::EISDIR)
    ))
}

/// Copy `source`'s bytes over the regular file `leaf` in `parent`, made if absent.
fn copy(mut source: File, parent: &File, leaf: &str) -> Result<FsResult, HostError> {
    use std::os::unix::fs::MetadataExt;
    let a = source.metadata().map_err(error)?;
    // Before the target is opened, which would make it: a folder copies nothing.
    if a.is_dir() {
        return Err(is_directory("copy"));
    }
    let mut target = open_at(
        parent,
        leaf,
        libc::O_WRONLY | libc::O_CREAT | libc::O_NONBLOCK,
    )
    .map_err(error)?;
    let b = target.metadata().map_err(error)?;
    if !a.is_file() || !b.is_file() || (a.dev(), a.ino()) == (b.dev(), b.ino()) {
        return Err(error("copy requires distinct regular files"));
    }
    target.set_len(0).map_err(error)?;
    io::copy(&mut source, &mut target).map_err(error)?;
    Ok(FsResult::Done)
}

/// Lexical validation of an `app:/` path without touching the filesystem.
pub fn parse_app_path(path: &str) -> Result<(usize, Vec<&str>), HostError> {
    let tail = path
        .strip_prefix("app:/")
        .ok_or_else(|| error("cannot mix app and native paths"))?;
    let mut components = tail.split('/').filter(|c| !c.is_empty());
    let index = match components.next() {
        Some("data") => 0,
        Some("cache") => 1,
        Some("tmp") => 2,
        _ => return Err(error("unknown app directory")),
    };
    let parts: Vec<_> = components.collect();
    if parts
        .iter()
        .any(|s| *s == ".." || *s == "." || s.contains('\0'))
    {
        return Err(error("app path contains traversal or NUL"));
    }
    if parts.first().is_some_and(|part| staging::reserved(part)) {
        return Err(error("app path names the host's staging directory"));
    }
    Ok((index, parts))
}

impl AppDirectories {
    pub fn new(
        data: impl AsRef<Path>,
        cache: impl AsRef<Path>,
        tmp: impl AsRef<Path>,
    ) -> Result<Self, HostError> {
        Self::open_roots([data.as_ref(), cache.as_ref(), tmp.as_ref()], false)
    }
    /// Pin the roots already published by the app without creating any. A
    /// missing root stays absent for this snapshot, and reads fail as missing
    /// files so the data module can apply its first-launch behavior (LLP 1126 D8).
    pub fn snapshot(
        data: impl AsRef<Path>,
        cache: impl AsRef<Path>,
        tmp: impl AsRef<Path>,
    ) -> Result<Self, HostError> {
        Self::open_roots([data.as_ref(), cache.as_ref(), tmp.as_ref()], true)
    }
    fn open_roots(paths: [&Path; 3], missing_ok: bool) -> Result<Self, HostError> {
        let mut roots = [None, None, None];
        let mut physical = paths.map(Path::to_owned);
        for (i, path) in paths.iter().enumerate() {
            if !path.is_absolute() {
                return Err(error("app directory must be absolute"));
            }
            use std::os::unix::fs::OpenOptionsExt;
            // A trailing slash or `.` must not make O_NOFOLLOW follow the root.
            let file = match std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(path.components().as_path())
            {
                Ok(file) => file,
                Err(e) if missing_ok && e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(error(e)),
            };
            physical[i] = std::fs::canonicalize(path).map_err(error)?;
            roots[i] = Some(file);
        }
        Ok(Self {
            roots: Arc::new(roots),
            paths: Arc::new(physical),
        })
    }
    /// Each of its directories' device and inode.
    pub(crate) fn identities(&self) -> Vec<(u64, u64)> {
        use std::os::unix::fs::MetadataExt;
        (self.roots.iter().flatten())
            .filter_map(|root| root.metadata().ok())
            .map(|meta| (meta.dev(), meta.ino()))
            .collect()
    }
    fn root(&self, index: usize) -> Result<File, HostError> {
        self.roots[index]
            .as_ref()
            .ok_or_else(|| error(io::Error::from_raw_os_error(libc::ENOENT)))?
            .try_clone()
            .map_err(error)
    }
    fn parse<'a>(&self, path: &'a str) -> Result<(usize, Vec<&'a str>), HostError> {
        parse_app_path(path)
    }
    pub(crate) fn open_parent(&self, path: &str) -> Result<(File, String), HostError> {
        let (index, parts) = self.parse(path)?;
        let (leaf, parents) = parts
            .split_last()
            .ok_or_else(|| error("operation needs a path below the app root"))?;
        let mut dir = self.root(index)?;
        for part in parents {
            dir = directory(&dir, part).map_err(error)?;
        }
        Ok((dir, (*leaf).to_owned()))
    }
    /// SQLite's native VFS needs a physical filename. The host must keep this
    /// directory ancestry stable while a database is open. FS operations do not
    /// have this restriction: they use the retained descriptors directly.
    pub(crate) fn sqlite_path(&self, path: &str) -> Result<std::path::PathBuf, HostError> {
        use std::os::unix::fs::MetadataExt;
        let (index, parts) = self.parse(path)?;
        let (parent, leaf) = self.open_parent(path)?;
        let physical = self.paths[index].join(parts.join("/"));
        let actual = std::fs::metadata(physical.parent().unwrap()).map_err(error)?;
        let pinned = parent.metadata().map_err(error)?;
        if (actual.dev(), actual.ino()) != (pinned.dev(), pinned.ino()) {
            return Err(error("app directory was replaced"));
        }
        // Examined, never opened (Exact local patch 25): closing any descriptor
        // of a file drops every POSIX lock the process holds on it, another
        // SQLite library's included.
        match document_metadata(&parent, Some(&leaf)) {
            Ok(info) if file_kind(info.st_mode) != libc::S_IFREG => {
                return Err(error("database is not a regular file"))
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(error(e)),
        }
        Ok(physical)
    }
    fn open(&self, path: &str) -> Result<File, HostError> {
        let (index, parts) = self.parse(path)?;
        if parts.is_empty() {
            return self.root(index);
        }
        let (parent, leaf) = self.open_parent(path)?;
        open_at(&parent, &leaf, libc::O_RDONLY | libc::O_NONBLOCK).map_err(error)
    }
    pub(crate) fn prepare_atomic(
        &self,
        grants: &GrantSet,
        path: &str,
    ) -> Result<AtomicTarget, HostError> {
        let (index, _) = self.parse(path)?;
        crate::boundary::admit(grants, &Operation::FsWrite { path: path.into() })?;
        let (parent, leaf) = self.open_parent(path)?;
        let staging = self.staging_or(index, &parent)?;
        Ok(AtomicTarget {
            parent,
            leaf,
            staging,
        })
    }
    /// Open a granted regular file relative to the retained app roots.
    /// Trusted Rust callers own subsequent read scheduling and byte bounds.
    pub fn open_file(&self, grants: &GrantSet, path: &str) -> Result<File, HostError> {
        self.parse(path)?;
        crate::boundary::admit(grants, &Operation::FsRead { path: path.into() })?;
        let file = self.open(path)?;
        if !file.metadata().map_err(error)?.is_file() {
            return Err(error("read needs a regular file"));
        }
        Ok(file)
    }
    /// A granted regular file's path alone (`O_PATH`), relative to the
    /// retained app roots. Closing it drops none of this process's POSIX
    /// locks on the file, as closing a readable descriptor would (fcntl(2)),
    /// so another process can reopen it through `/proc/self/fd` and read it
    /// while this process's SQLite keeps its locks.
    #[cfg(target_os = "linux")]
    pub fn open_path(&self, grants: &GrantSet, path: &str) -> Result<File, HostError> {
        self.parse(path)?;
        crate::boundary::admit(grants, &Operation::FsRead { path: path.into() })?;
        let (parent, leaf) = self.open_parent(path)?;
        let file = open_at(&parent, &leaf, libc::O_PATH).map_err(error)?;
        if !file.metadata().map_err(error)?.is_file() {
            return Err(error("read needs a regular file"));
        }
        Ok(file)
    }
    /// Read at most `cap` bytes, refusing a larger file, observing cancellation between chunks.
    pub fn read_capped(
        &self,
        grants: &GrantSet,
        path: &str,
        cap: u64,
    ) -> Result<Vec<u8>, HostError> {
        self.read_bounded(grants, path, cap, &|| false)
    }
    pub fn read_bounded(
        &self,
        grants: &GrantSet,
        path: &str,
        cap: u64,
        canceled: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>, HostError> {
        crate::stdlib::fs::read_bounded_file(self.open_file(grants, path)?, cap, canceled)
            .map_err(error)
    }
    /// `copyFile` into the app file `destination` from a file `source` opens
    /// outside the app's directories, a chosen document's: `destination` is
    /// admitted under `fs.write` before `source` runs, and `source`'s guard
    /// lives until the copy is done.
    pub(crate) fn copy_in<G>(
        &self,
        grants: &GrantSet,
        destination: &str,
        source: impl FnOnce() -> Result<(File, G), HostError>,
    ) -> Result<FsResult, HostError> {
        self.parse(destination)?;
        crate::boundary::admit(
            grants,
            &Operation::FsWrite {
                path: destination.into(),
            },
        )?;
        let (parent, leaf) = self.open_parent(destination)?;
        let (file, _guard) = source()?;
        copy(file, &parent, &leaf)
    }
    pub(crate) fn run(
        &self,
        grants: &GrantSet,
        op: FsOp,
        path: &str,
        destination: Option<&str>,
        data: Option<&[u8]>,
    ) -> Result<FsResult, HostError> {
        self.parse(path)?;
        let check = |write: bool, p: &str| {
            crate::boundary::admit(
                grants,
                &if write {
                    Operation::FsWrite { path: p.into() }
                } else {
                    Operation::FsRead { path: p.into() }
                },
            )
        };
        let (read, write) = op.required();
        if read {
            check(false, path)?;
        }
        if op.takes_second_path() {
            let to = destination.ok_or_else(|| error("operation needs destination"))?;
            self.parse(to)?;
            check(true, to)?;
            if op == FsOp::Rename {
                check(true, path)?;
            }
        } else if write {
            check(true, path)?;
        }
        if op == FsOp::ReadRange {
            crate::stdlib::fs::parse_read_range(data.unwrap_or(&[])).map_err(error)?;
        }
        if op == FsOp::Realpath {
            self.open(path)?;
            let (i, parts) = self.parse(path)?;
            let root = ["data", "cache", "tmp"][i];
            return Ok(FsResult::Text(if parts.is_empty() {
                format!("app:/{root}")
            } else {
                format!("app:/{root}/{}", parts.join("/"))
            }));
        }
        let below = |p: &str| -> Result<Below, HostError> {
            let (index, parts) = self.parse(p)?;
            Ok(Below {
                root: self.root(index)?,
                parts: parts.into_iter().map(str::to_owned).collect(),
                name: "app",
            })
        };
        let destination = match destination {
            Some(to) => Some(below(to)?),
            None => None,
        };
        let (index, parts) = self.parse(path)?;
        if op == FsOp::ReadDir && parts.is_empty() {
            return Ok(FsResult::Names(
                staging::listed(&self.root(index)?).map_err(error)?,
            ));
        }
        if op == FsOp::AtomicWriteFile {
            let (parent, leaf) = below(path)?.parent()?;
            let staging = self.staging_or(index, &parent)?;
            atomic_in(&staging, &parent, &leaf, data.unwrap_or(&[])).map_err(error)?;
            return Ok(FsResult::Done);
        }
        run_below(op, below(path)?, destination, data.unwrap_or(&[]))
    }
}

/// A path below a retained directory: an `app:/` path's root, or a `home:`
/// or `bundle:` one's (exact2 LLP 1133.007 D6), or a well-known folder
/// (LLP 1173 D4). Each
/// component is opened `O_NOFOLLOW` from the root, so a link anywhere below
/// it, planted or not, is refused rather than followed.
pub(crate) struct Below {
    pub(crate) root: File,
    pub(crate) parts: Vec<String>,
    /// The root's role in errors.
    pub(crate) name: &'static str,
}

impl Below {
    /// Its parent directory, open, and its last component.
    fn parent(&self) -> Result<(File, String), HostError> {
        let (leaf, parents) = self.parts.split_last().ok_or_else(|| {
            error(format!(
                "operation needs a path below the {} root",
                self.name
            ))
        })?;
        let mut dir = self.root.try_clone().map_err(error)?;
        for part in parents {
            dir = directory(&dir, part).map_err(error)?;
        }
        Ok((dir, leaf.clone()))
    }
    /// It, open for reading: the root itself when it names no component.
    pub(crate) fn open(&self) -> Result<File, HostError> {
        if self.parts.is_empty() {
            return self.root.try_clone().map_err(error);
        }
        let (parent, leaf) = self.parent()?;
        open_at(&parent, &leaf, libc::O_RDONLY | libc::O_NONBLOCK).map_err(error)
    }
    /// Check existence without reading the leaf or following a link to it.
    pub(crate) fn exists(&self) -> Result<(), HostError> {
        if self.parts.is_empty() {
            document_metadata(&self.root, None).map_err(error)?;
        } else {
            let (parent, leaf) = self.parent()?;
            document_metadata(&parent, Some(&leaf)).map_err(error)?;
        }
        Ok(())
    }
}

/// Run `op`, admitted above, on `path` (and `destination`) below their roots.
pub(crate) fn run_below(
    op: FsOp,
    path: Below,
    destination: Option<Below>,
    data: &[u8],
) -> Result<FsResult, HostError> {
    match op {
        FsOp::ReadFile => {
            let file = path.open()?;
            let meta = file.metadata().map_err(error)?;
            if meta.is_dir() {
                return Err(is_directory("read"));
            }
            if !meta.is_file() {
                return Err(error("read needs a regular file"));
            }
            Ok(FsResult::Bytes(
                crate::stdlib::fs::read_result(file).map_err(error)?,
            ))
        }
        FsOp::ReadRange => {
            let spec = crate::stdlib::fs::parse_read_range(data).map_err(error)?;
            let file = path.open()?;
            let meta = file.metadata().map_err(error)?;
            if meta.is_dir() {
                return Err(is_directory("read"));
            }
            if !meta.is_file() {
                return Err(error("read needs a regular file"));
            }
            Ok(FsResult::Bytes(
                crate::stdlib::fs::read_range_parsed(file, spec).map_err(error)?,
            ))
        }
        FsOp::ReadDir => Ok(FsResult::Names(names(&path.open()?).map_err(error)?)),
        FsOp::Stat => {
            let m = path.open()?.metadata().map_err(error)?;
            Ok(FsResult::Stat(Stat {
                is_symlink: false,
                ..crate::stdlib::fs::stat_of(&m)
            }))
        }
        FsOp::Mkdir => {
            let mut dir = path.root.try_clone().map_err(error)?;
            for part in &path.parts {
                mkdir(&dir, part).map_err(error)?;
                dir = directory(&dir, part).map_err(error)?;
            }
            Ok(FsResult::Done)
        }
        FsOp::Digest => {
            let file = path.open()?;
            let algorithm = String::from_utf8_lossy(data).trim().to_string();
            crate::stdlib::fs_more::digest(file, &algorithm)
                .map(FsResult::Text)
                .map_err(error)
        }
        FsOp::Lstat | FsOp::Readlink | FsOp::Access | FsOp::Chmod | FsOp::Symlink | FsOp::Flock => {
            let (parent, leaf) = path.parent()?;
            at_parent(op, &parent, &leaf, data)
        }
        FsOp::CopyFile => {
            let to = destination.ok_or_else(|| error("operation needs destination"))?;
            let (parent, leaf) = to.parent()?;
            copy(path.open()?, &parent, &leaf)
        }
        FsOp::Realpath | FsOp::Unlock => Err(error("not an operation on a path below a root")),
        _ => {
            let (parent, leaf) = path.parent()?;
            match op {
                FsOp::WriteFile | FsOp::AppendFile => {
                    let flags = libc::O_WRONLY
                        | libc::O_CREAT
                        | libc::O_NONBLOCK
                        | if op == FsOp::AppendFile {
                            libc::O_APPEND
                        } else {
                            0
                        };
                    let mut file = open_at(&parent, &leaf, flags).map_err(error)?;
                    if !file.metadata().map_err(error)?.is_file() {
                        return Err(error("write needs a regular file"));
                    }
                    if op == FsOp::WriteFile {
                        file.set_len(0).map_err(error)?;
                    }
                    file.write_all(data).map_err(error)?;
                }
                FsOp::AtomicWriteFile => atomic(&parent, &leaf, data).map_err(error)?,
                FsOp::Remove => remove(&parent, &leaf).map_err(error)?,
                FsOp::Rename => {
                    let to = destination.ok_or_else(|| error("operation needs destination"))?;
                    let (to, target) = to.parent()?;
                    rename(&parent, &leaf, &to, &target).map_err(error)?;
                }
                _ => unreachable!(),
            }
            Ok(FsResult::Done)
        }
    }
}
/// LLP 1133.007 D6a's operations on an app path's leaf, through its retained
/// parent directory, as every other app operation goes.
fn at_parent(op: FsOp, parent: &File, leaf: &str, data: &[u8]) -> Result<FsResult, HostError> {
    use std::os::fd::AsRawFd;
    let c = CString::new(leaf).map_err(|_| error("a NUL in a path"))?;
    let fd = parent.as_raw_fd();
    let argument = || String::from_utf8_lossy(data).trim().to_string();
    let last = |r: libc::c_int| {
        if r == 0 {
            Ok(())
        } else {
            Err(error(io::Error::last_os_error()))
        }
    };
    // SAFETY: `fd` is a directory this call holds; `c` is NUL-terminated.
    unsafe {
        match op {
            FsOp::Lstat => {
                let mut st: libc::stat = std::mem::zeroed();
                last(libc::fstatat(
                    fd,
                    c.as_ptr(),
                    &mut st,
                    libc::AT_SYMLINK_NOFOLLOW,
                ))?;
                let kind = file_kind(st.st_mode);
                Ok(FsResult::Stat(Stat {
                    size: u64::try_from(st.st_size).unwrap_or(0),
                    is_file: kind == libc::S_IFREG,
                    is_directory: kind == libc::S_IFDIR,
                    modified_ms: crate::stdlib::fs::modified_ms_from_unix(
                        i64::try_from(st.st_mtime).unwrap_or(0),
                        i64::try_from(st.st_mtime_nsec).unwrap_or(0),
                    ),
                    mode: mode_bits(st.st_mode),
                    is_symlink: kind == libc::S_IFLNK,
                }))
            }
            FsOp::Readlink => {
                let mut buf = vec![0u8; 4096];
                let n = libc::readlinkat(fd, c.as_ptr(), buf.as_mut_ptr().cast(), buf.len());
                if n < 0 {
                    return Err(error(io::Error::last_os_error()));
                }
                buf.truncate(n as usize);
                Ok(FsResult::Text(String::from_utf8_lossy(&buf).into_owned()))
            }
            FsOp::Access => {
                let mode = argument()
                    .parse::<i32>()
                    .map_err(|_| error("access needs a mode"))?;
                // A link's target is not this path's to answer for.
                let mut st: libc::stat = std::mem::zeroed();
                last(libc::fstatat(
                    fd,
                    c.as_ptr(),
                    &mut st,
                    libc::AT_SYMLINK_NOFOLLOW,
                ))?;
                if file_kind(st.st_mode) == libc::S_IFLNK {
                    return Err(error(io::Error::from_raw_os_error(libc::ELOOP)));
                }
                // `AT_SYMLINK_NOFOLLOW`: a link swapped in after the fstatat is
                // checked as itself, never what it names. Bionic refuses the flag
                // (`crate::AT_EACCESS`), so there the fstatat alone keeps a link out.
                #[cfg(not(target_os = "android"))]
                let flags = libc::AT_EACCESS | libc::AT_SYMLINK_NOFOLLOW;
                #[cfg(target_os = "android")]
                let flags = 0;
                last(libc::faccessat(fd, c.as_ptr(), mode, flags)).map(|()| FsResult::Done)
            }
            FsOp::Chmod => {
                let mode = argument()
                    .parse::<u32>()
                    .map_err(|_| error("chmod needs a mode"))?;
                // The leaf, opened `O_NOFOLLOW`, never what a link names.
                let file =
                    open_at(parent, leaf, libc::O_RDONLY | libc::O_NONBLOCK).map_err(error)?;
                last(libc::fchmod(
                    file.as_raw_fd(),
                    (mode & 0o7777) as libc::mode_t,
                ))
                .map(|()| FsResult::Done)
            }
            FsOp::Symlink => {
                let target =
                    CString::new(argument()).map_err(|_| error("a NUL in a link target"))?;
                last(libc::symlinkat(target.as_ptr(), fd, c.as_ptr())).map(|()| FsResult::Done)
            }
            FsOp::Flock => {
                let file = open_at_mode(parent, leaf, libc::O_RDWR | libc::O_CREAT, 0o644)
                    .map_err(error)?;
                let timeout = argument().parse::<u64>().unwrap_or(0).min(600_000);
                crate::stdlib::fs_more::lock(file, std::time::Duration::from_millis(timeout))
                    .map(|handle| FsResult::Text(handle.to_string()))
                    .map_err(error)
            }
            _ => Err(error("not an operation on a leaf")),
        }
    }
}

/// Native recursive removal shares the bounded raw-name iterator used by app roots.
pub(crate) fn remove_native(path: &Path) -> Result<FsResult, HostError> {
    let parent_path = path
        .parent()
        .ok_or_else(|| error("cannot remove filesystem root"))?;
    let leaf = path
        .file_name()
        .ok_or_else(|| error("remove needs a filename"))?;
    use std::os::unix::ffi::OsStrExt;
    let leaf = CString::new(leaf.as_bytes()).map_err(error)?;
    let parent = match File::open(parent_path) {
        Ok(parent) => parent,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(FsResult::Done),
        Err(e) => return Err(error(e)),
    };
    remove_raw(&parent, &leaf).map_err(error)?;
    Ok(FsResult::Done)
}

pub(crate) fn atomic_native(path: &Path, data: &[u8]) -> Result<FsResult, HostError> {
    let parent = path
        .parent()
        .ok_or_else(|| error("atomic write needs a parent"))?;
    let leaf = path
        .file_name()
        .and_then(|p| p.to_str())
        .ok_or_else(|| error("atomic write needs a filename"))?;
    atomic(&File::open(parent).map_err(error)?, leaf, data).map_err(error)?;
    Ok(FsResult::Done)
}

/// Chosen document paths resolve beneath the directory retained at selection.
/// Every component is opened relative to an owned descriptor with NOFOLLOW;
/// neither a replaced root name nor a descendant symlink redirects an op.
fn document_metadata(parent: &File, leaf: Option<&str>) -> io::Result<libc::stat> {
    let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
    let result = match leaf {
        Some(leaf) => {
            let leaf = name(leaf)?;
            // SAFETY: the parent, terminated leaf and output remain live;
            // the OS inspects this entry without following a symlink.
            unsafe {
                libc::fstatat(
                    parent.as_raw_fd(),
                    leaf.as_ptr(),
                    info.as_mut_ptr(),
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            }
        }
        None => unsafe { libc::fstat(parent.as_raw_fd(), info.as_mut_ptr()) },
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful OS call initialized info.
    let info = unsafe { info.assume_init() };
    if file_kind(info.st_mode) == libc::S_IFLNK {
        return Err(io::Error::from_raw_os_error(libc::ELOOP));
    }
    Ok(info)
}

fn document_parts(path: &str) -> io::Result<Vec<&str>> {
    let parts: Vec<_> = if path.is_empty() {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == ".." || p.contains(['\\', '\0']))
    {
        return Err(io::Error::other("invalid document path"));
    }
    Ok(parts)
}
/// The directory holding the last of `parts`, and that last name.
fn document_parent<'a>(root: &File, parts: &[&'a str]) -> io::Result<(File, Option<&'a str>)> {
    let (leaf, ancestors) = parts
        .split_last()
        .map_or((None, &[][..]), |(leaf, parents)| (Some(*leaf), parents));
    let mut parent = root.try_clone()?;
    for part in ancestors {
        parent = directory(&parent, part)?;
    }
    Ok((parent, leaf))
}
fn regular(file: &File) -> io::Result<()> {
    let meta = file.metadata()?;
    if meta.is_dir() {
        return Err(io::Error::from_raw_os_error(libc::EISDIR));
    }
    if !meta.is_file() {
        return Err(io::Error::other("document must be a regular file"));
    }
    Ok(())
}
/// A chosen document's regular file at `path` beneath `root`, opened for
/// reading as `readFile` opens it.
pub(crate) fn document_file(root: &File, path: &str) -> io::Result<File> {
    let parts = document_parts(path)?;
    let (parent, leaf) = document_parent(root, &parts)?;
    let file = match leaf {
        Some(leaf) => open_at(&parent, leaf, libc::O_RDONLY | libc::O_NONBLOCK)?,
        None => parent,
    };
    regular(&file)?;
    Ok(file)
}

pub(crate) fn document(
    root: &File,
    path: &str,
    op: FsOp,
    data: Option<&[u8]>,
) -> io::Result<FsResult> {
    if op == FsOp::ReadFile {
        let file = document_file(root, path)?;
        return Ok(FsResult::Bytes(crate::stdlib::fs::read_result(file)?));
    }
    if op == FsOp::ReadRange {
        let spec = crate::stdlib::fs::parse_read_range(data.unwrap_or(&[]))?;
        let file = document_file(root, path)?;
        return Ok(FsResult::Bytes(crate::stdlib::fs::read_range_parsed(
            file, spec,
        )?));
    }
    let parts = document_parts(path)?;
    if op == FsOp::Mkdir {
        let mut parent = root.try_clone()?;
        for part in parts {
            mkdir_mode(&parent, part, 0o777)?;
            parent = directory(&parent, part)?;
        }
        return Ok(FsResult::Done);
    }
    let (parent, leaf) = document_parent(root, &parts)?;
    let parent = &parent;
    match op {
        FsOp::ReadDir => {
            let dir = match leaf {
                Some(leaf) => directory(parent, leaf)?,
                None => parent.try_clone()?,
            };
            Ok(FsResult::Names(names(&dir)?))
        }
        FsOp::Stat => {
            let meta = document_metadata(parent, leaf)?;
            Ok(FsResult::Stat(Stat {
                mode: mode_bits(meta.st_mode),
                is_symlink: false,
                size: u64::try_from(meta.st_size).unwrap_or(0),
                is_file: file_kind(meta.st_mode) == libc::S_IFREG,
                is_directory: file_kind(meta.st_mode) == libc::S_IFDIR,
                modified_ms: crate::stdlib::fs::modified_ms_from_unix(
                    i64::try_from(meta.st_mtime).unwrap_or(0),
                    i64::try_from(meta.st_mtime_nsec).unwrap_or(0),
                ),
            }))
        }
        FsOp::WriteFile | FsOp::AppendFile => {
            let leaf = leaf.ok_or_else(|| io::Error::from_raw_os_error(libc::EISDIR))?;
            let flags = libc::O_WRONLY
                | libc::O_CREAT
                | libc::O_NONBLOCK
                | if op == FsOp::AppendFile {
                    libc::O_APPEND
                } else {
                    0
                };
            let mut file = open_at_mode(parent, leaf, flags, 0o666)?;
            regular(&file)?;
            if op == FsOp::WriteFile {
                file.set_len(0)?;
            }
            file.write_all(data.unwrap_or(&[]))?;
            Ok(FsResult::Done)
        }
        FsOp::AtomicWriteFile => {
            let leaf = leaf.ok_or_else(|| io::Error::from_raw_os_error(libc::EISDIR))?;
            match document_metadata(parent, Some(leaf)) {
                Ok(meta) if file_kind(meta.st_mode) == libc::S_IFREG => {}
                Ok(_) => return Err(io::Error::other("document must be a regular file")),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            atomic(parent, leaf, data.unwrap_or(&[]))?;
            Ok(FsResult::Done)
        }
        FsOp::Remove => {
            let leaf =
                leaf.ok_or_else(|| io::Error::other("cannot remove the chosen directory"))?;
            let meta = document_metadata(parent, Some(leaf))?;
            unlink(parent, leaf, file_kind(meta.st_mode) == libc::S_IFDIR)?; // empty directories only
            Ok(FsResult::Done)
        }
        _ => Err(io::Error::other("operation is not available on a document")),
    }
}

/// Admit a database in its logical namespace before selecting a native filename.
/// The host owns the selected ancestry for the lifetime of the connection.
pub fn resolve_sqlite(
    grants: &GrantSet,
    directories: Option<&AppDirectories>,
    path: &str,
) -> Result<std::path::PathBuf, HostError> {
    if path.starts_with("app:") {
        crate::boundary::admit(grants, &Operation::SqliteOpen { path: path.into() })?;
        directories
            .ok_or_else(|| error("app directories are not configured"))?
            .sqlite_path(path)
    } else {
        let path = crate::stdlib::fs::normalize(path)?;
        crate::boundary::admit(
            grants,
            &Operation::SqliteOpen {
                path: path.to_string_lossy().into_owned(),
            },
        )?;
        let real = crate::stdlib::fs::realize(&path);
        crate::boundary::admit(
            &grants.realized_fs(),
            &Operation::SqliteOpen {
                path: real.to_string_lossy().into_owned(),
            },
        )?;
        Ok(real)
    }
}

#[path = "app_fs_publish.rs"]
mod publication;

/// An app file written in pieces in this launch's staging directory and put
/// in its place whole (Exact local patches 19 and 54): the staging file is
/// removed unless [`Staged::publish`] renames it over the target.
pub struct Staged {
    parent: File,
    leaf: String,
    staging: File,
    /// The staging file's name; empty once published.
    temp: String,
    file: Option<File>,
}
impl AppDirectories {
    /// Admit `fs.write` on `path` and create its staging file,
    /// `.exact-<32 hex>.partial`, in this launch's staging directory. A missing
    /// parent, or a target that is not a regular file, is refused first.
    pub fn stage(&self, grants: &GrantSet, path: &str) -> Result<Staged, HostError> {
        let (index, _) = self.parse(path)?;
        crate::boundary::admit(grants, &Operation::FsWrite { path: path.into() })?;
        let (parent, leaf) = self.open_parent(path)?;
        match open_at(&parent, &leaf, libc::O_RDONLY | libc::O_NONBLOCK) {
            Ok(file) if !file.metadata().map_err(error)?.is_file() => {
                return Err(error("write needs a regular file"))
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(error(e)),
            _ => {}
        }
        let mut bytes = [0; 16];
        getrandom::getrandom(&mut bytes).map_err(error)?;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let temp = format!(".exact-{hex}.partial");
        let staging = self.staging_or(index, &parent)?;
        let file = open_at(
            &staging,
            &temp,
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL,
        )
        .map_err(error)?;
        Ok(Staged {
            parent,
            leaf,
            staging,
            temp,
            file: Some(file),
        })
    }
}
impl Staged {
    pub fn write_all(&mut self, bytes: &[u8]) -> Result<(), HostError> {
        match self.file.as_mut() {
            Some(file) => file.write_all(bytes).map_err(error),
            None => Err(error("staged file already published")),
        }
    }
    /// Sync the staging file and rename it over the target.
    pub fn publish(self) -> Result<(), HostError> {
        self.publish_if(|| Ok(()))
    }
    /// Sync, then admit the rename. A refusal removes the staging file.
    pub fn publish_if(
        mut self,
        admit: impl FnOnce() -> Result<(), HostError>,
    ) -> Result<(), HostError> {
        let file = self
            .file
            .take()
            .ok_or_else(|| error("staged file already published"))?;
        file.sync_all().map_err(error)?;
        admit()?;
        drop(file);
        rename(&self.staging, &self.temp, &self.parent, &self.leaf).map_err(error)?;
        self.temp.clear();
        Ok(())
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        drop(self.file.take());
        if !self.temp.is_empty() {
            let _ = unlink(&self.staging, &self.temp, false);
        }
    }
}

pub(crate) struct AtomicTarget {
    parent: File,
    leaf: String,
    staging: File,
}
impl AtomicTarget {
    pub(crate) fn write(self, data: &[u8]) -> Result<(), HostError> {
        atomic_in(&self.staging, &self.parent, &self.leaf, data).map_err(error)
    }
    /// The same file with `.extension` appended, in the directory already pinned.
    pub(crate) fn extended(self, extension: &str) -> Self {
        AtomicTarget {
            leaf: format!("{}.{extension}", self.leaf),
            ..self
        }
    }
}

#[cfg(test)]
#[path = "app_fs_unix_tests.rs"]
mod tests;

/// File-type bits of `stat.st_mode` (`u32` on 32-bit bionic where `mode_t` and `S_IF*` are `u16`).
#[allow(clippy::unnecessary_cast)]
fn file_kind(mode: impl Into<u32>) -> libc::mode_t {
    (mode.into() as libc::mode_t) & libc::S_IFMT
}

/// A `stat`'s permission bits: `st_mode` is `u16` on Apple platforms and
/// `u32` on Linux and Android.
fn mode_bits(mode: impl Into<u32>) -> u32 {
    mode.into() & 0o7777
}
