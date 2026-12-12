//! Descriptor-relative `app:/` filesystem operations on Unix.
//!
//! Every walk anchors at the app's storage root (`O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`)
//! and advances with `openat` (`O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC`), holding the
//! parent directory descriptor through create, open, rename, and unlink so a symbolic link
//! planted at any ancestor or leaf cannot redirect the operation outside the app's roots.
#![allow(unsafe_code)]

use exact_runner::storage::{parse_app_dir, parse_app_path, validate_component};
use std::ffi::{CStr, CString};
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// Open an existing regular file for reading.
pub(crate) const OPEN_READ: i32 = 0;
/// Create or truncate a regular file for writing.
pub(crate) const OPEN_WRITE_TRUNCATE: i32 = 1;
/// Create or open a regular file for appending.
pub(crate) const OPEN_WRITE_APPEND: i32 = 2;
/// Create or truncate a regular file for reading and writing.
pub(crate) const OPEN_READ_WRITE_TRUNCATE: i32 = 3;
/// Create a new regular file exclusively (`O_EXCL`) for reading and writing.
pub(crate) const OPEN_READ_WRITE_CREATE_NEW: i32 = 4;
/// Create a new regular file exclusively (`O_EXCL`) for writing.
pub(crate) const OPEN_WRITE_CREATE_NEW: i32 = 5;

/// Bounded recursion depth for recursive directory removal.
const MAX_REMOVE_DEPTH: usize = 64;
/// Bounded batch size per directory pass during recursive removal.
const REMOVE_BATCH: usize = 256;

fn c_name(name: &str) -> io::Result<CString> {
    CString::new(name).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "NUL in path"))
}

/// Open an app root directory itself with `O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC`.
///
/// Ancestors above `root` (such as `/var` -> `/private/var`) are resolved by the kernel,
/// while a symlink at `root` itself fails with `ELOOP`.
fn open_root(root: &Path, create: bool) -> io::Result<Option<File>> {
    // Strip any trailing slash or `.` so `O_NOFOLLOW` applies to `root` itself.
    let target = root.components().as_path();
    let open = || {
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(target)
    };
    match open() {
        Ok(dir) => Ok(Some(dir)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if !create {
                return Ok(None);
            }
            std::fs::create_dir_all(target)?;
            open().map(Some)
        }
        Err(e) => Err(e),
    }
}

fn openat_raw(
    dir_fd: libc::c_int,
    name: &CStr,
    flags: i32,
    mode: libc::c_uint,
) -> io::Result<File> {
    // SAFETY: `dir_fd` is an open directory descriptor owned by the caller for the
    // duration of this call, and `name` is a live NUL-terminated string.
    let fd = unsafe {
        libc::openat(
            dir_fd,
            name.as_ptr(),
            flags | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            mode,
        )
    };
    if fd < 0 {
        Err(io::Error::last_os_error())
    } else {
        // SAFETY: `fd` is a fresh owned file descriptor returned by `openat`.
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}

fn openat_dir(dir: &File, name: &str) -> io::Result<File> {
    let cname = c_name(name)?;
    openat_raw(
        dir.as_raw_fd(),
        &cname,
        libc::O_RDONLY | libc::O_DIRECTORY,
        0,
    )
}

fn mkdirat_and_open(dir: &File, name: &str) -> io::Result<File> {
    match openat_dir(dir, name) {
        Ok(child) => Ok(child),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let cname = c_name(name)?;
            // SAFETY: `dir` is an open directory fd and `cname` is NUL-terminated.
            if unsafe { libc::mkdirat(dir.as_raw_fd(), cname.as_ptr(), 0o700) } != 0 {
                let err = io::Error::last_os_error();
                if err.kind() != io::ErrorKind::AlreadyExists {
                    return Err(err);
                }
            }
            openat_dir(dir, name)
        }
        Err(e) => Err(e),
    }
}

fn fstatat_nofollow(dir_fd: libc::c_int, name: &CStr) -> io::Result<libc::stat> {
    let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `dir_fd` is an open directory fd, `name` is NUL-terminated, and
    // `info` points to writable `libc::stat` storage.
    if unsafe {
        libc::fstatat(
            dir_fd,
            name.as_ptr(),
            info.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fstatat` succeeded and initialized `info`.
    Ok(unsafe { info.assume_init() })
}

fn clear_nonblock(file: &File) -> io::Result<()> {
    // SAFETY: `file` is an open descriptor owned by this function.
    let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `file` is open and `flags & !O_NONBLOCK` preserves all other status flags.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Open a regular file named `name` directly beneath the open directory descriptor
/// `dir_fd`, never following symbolic links and never blocking on a FIFO.
pub(crate) fn open_at_fd(dir_fd: libc::c_int, name: &str, mode: i32) -> Option<File> {
    if dir_fd < 0 || validate_component(name).is_err() {
        return None;
    }
    let (flags, truncate) = match mode {
        OPEN_READ => (libc::O_RDONLY | libc::O_NONBLOCK, false),
        OPEN_WRITE_TRUNCATE => (libc::O_WRONLY | libc::O_CREAT | libc::O_NONBLOCK, true),
        OPEN_WRITE_APPEND => (
            libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_NONBLOCK,
            false,
        ),
        OPEN_READ_WRITE_TRUNCATE => (libc::O_RDWR | libc::O_CREAT | libc::O_NONBLOCK, true),
        OPEN_READ_WRITE_CREATE_NEW => (
            libc::O_RDWR | libc::O_CREAT | libc::O_EXCL | libc::O_NONBLOCK,
            false,
        ),
        OPEN_WRITE_CREATE_NEW => (
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NONBLOCK,
            false,
        ),
        _ => return None,
    };
    let cname = c_name(name).ok()?;
    let file = openat_raw(dir_fd, &cname, flags, 0o600).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    if truncate {
        file.set_len(0).ok()?;
    }
    clear_nonblock(&file).ok()?;
    Some(file)
}

/// File-type bits of `stat.st_mode` (`u32` on 32-bit bionic where `mode_t` and `S_IF*` are `u16`).
#[allow(clippy::unnecessary_cast)]
fn file_kind(st_mode: impl Into<u32>) -> libc::mode_t {
    (st_mode.into() as libc::mode_t) & libc::S_IFMT
}

/// Atomically rename `from` to `to` within the open directory descriptor `dir_fd`.
/// Refuses to overwrite an existing symbolic link, directory, or non-regular file at `to`.
pub(crate) fn rename_at_fd(dir_fd: libc::c_int, from: &str, to: &str) -> bool {
    if dir_fd < 0 || validate_component(from).is_err() || validate_component(to).is_err() {
        return false;
    }
    let (Ok(from_c), Ok(to_c)) = (c_name(from), c_name(to)) else {
        return false;
    };
    match fstatat_nofollow(dir_fd, &to_c) {
        Ok(st) if file_kind(st.st_mode) == libc::S_IFREG => {}
        Ok(_) => return false,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return false,
    }
    // SAFETY: `dir_fd` is an open directory fd and both C strings are live and NUL-terminated.
    unsafe { libc::renameat(dir_fd, from_c.as_ptr(), dir_fd, to_c.as_ptr()) == 0 }
}

/// Remove a non-directory entry (regular file or symbolic link) named `name` inside `dir_fd`,
/// never following symbolic links.
pub(crate) fn unlink_at_fd(dir_fd: libc::c_int, name: &str) -> bool {
    if dir_fd < 0 || validate_component(name).is_err() {
        return false;
    }
    let Ok(cname) = c_name(name) else {
        return false;
    };
    // SAFETY: `dir_fd` is an open directory fd and `cname` is NUL-terminated.
    unsafe { libc::unlinkat(dir_fd, cname.as_ptr(), 0) == 0 }
}

fn batch_names(dir: &File) -> io::Result<Vec<CString>> {
    let dup = openat_dir(dir, ".")?;
    let fd = dup.into_raw_fd();
    // SAFETY: `fd` is a fresh owned directory fd handed exclusively to `fdopendir`.
    let stream = unsafe { libc::fdopendir(fd) };
    if stream.is_null() {
        // SAFETY: `fdopendir` failed and did not take ownership of `fd`.
        unsafe { libc::close(fd) };
        return Err(io::Error::last_os_error());
    }
    let mut out = Vec::new();
    let mut failure = None;
    loop {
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
        // SAFETY: `stream` is an open directory stream owned by this loop.
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            #[cfg(any(target_vendor = "apple", target_os = "linux", target_os = "android"))]
            {
                let err = io::Error::last_os_error();
                if err.raw_os_error().is_some_and(|code| code != 0) {
                    failure = Some(err);
                }
            }
            break;
        }
        // SAFETY: `entry` is non-null and its `d_name` field is NUL-terminated.
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
        if name.to_bytes() != b"." && name.to_bytes() != b".." {
            out.push(name.to_owned());
            if out.len() == REMOVE_BATCH {
                break;
            }
        }
    }
    // SAFETY: `stream` is closed once after the loop exits.
    unsafe { libc::closedir(stream) };
    if let Some(err) = failure {
        return Err(err);
    }
    Ok(out)
}

fn unlink_raw(dir: &File, name: &CStr, is_dir: bool) -> io::Result<()> {
    let flags = if is_dir { libc::AT_REMOVEDIR } else { 0 };
    // SAFETY: `dir` is an open directory fd and `name` is NUL-terminated.
    if unsafe { libc::unlinkat(dir.as_raw_fd(), name.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn remove_raw(dir: &File, name: &CStr, depth: usize) -> io::Result<bool> {
    if depth > MAX_REMOVE_DEPTH {
        return Err(io::Error::from_raw_os_error(libc::ELOOP));
    }
    match openat_raw(dir.as_raw_fd(), name, libc::O_RDONLY | libc::O_DIRECTORY, 0) {
        Ok(child) => {
            loop {
                let entries = batch_names(&child)?;
                if entries.is_empty() {
                    break;
                }
                let mut removed = false;
                for entry in &entries {
                    removed |= remove_raw(&child, entry, depth + 1)?;
                }
                if !removed {
                    let next = batch_names(&child)?;
                    if next.is_empty() {
                        break;
                    }
                    if next == entries {
                        return Err(io::Error::from_raw_os_error(libc::ENOTEMPTY));
                    }
                }
            }
            drop(child);
            match unlink_raw(dir, name, true) {
                Ok(()) => Ok(true),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
                Err(e) => Err(e),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(_) => match unlink_raw(dir, name, false) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        },
    }
}

/// Open an `app:/` directory descriptor relative to its app root, refusing symbolic links
/// at the root or any descendant.
///
/// With `create`, missing root and descendant directories are created via `mkdirat`.
/// With `replace`, the final directory component (never an app root itself) is emptied
/// without following links, removed, recreated with `mkdirat`, and returned open; an
/// existing symbolic link or regular file at the target is refused.
pub(crate) fn open_dir_from(
    path: &str,
    create: bool,
    replace: bool,
    roots: [PathBuf; 3],
) -> Option<File> {
    let parsed = parse_app_dir(path).ok()?;
    let root = &roots[parsed.root().index()];
    if replace {
        let (leaf, parents) = parsed.components().split_last()?;
        let mut dir = open_root(root, true).ok()??;
        for part in parents {
            dir = mkdirat_and_open(&dir, part).ok()?;
        }
        let leaf_c = c_name(leaf).ok()?;
        match fstatat_nofollow(dir.as_raw_fd(), &leaf_c) {
            Ok(st) if file_kind(st.st_mode) == libc::S_IFDIR => {
                remove_raw(&dir, &leaf_c, 0).ok()?;
            }
            Ok(_) => return None,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        // SAFETY: `dir` is an open directory fd and `leaf_c` is NUL-terminated.
        if unsafe { libc::mkdirat(dir.as_raw_fd(), leaf_c.as_ptr(), 0o700) } != 0 {
            return None;
        }
        return openat_dir(&dir, leaf).ok();
    }
    let mut dir = open_root(root, create).ok()??;
    for part in parsed.components() {
        dir = if create {
            mkdirat_and_open(&dir, part).ok()?
        } else {
            openat_dir(&dir, part).ok()?
        };
    }
    Some(dir)
}

/// Open an `app:/` file for writing (creating missing intermediate directories via `mkdirat`
/// and `openat` with `O_NOFOLLOW | O_DIRECTORY`), returning the opened descriptor.
pub(crate) fn open_write_from(path: &str, mode: i32, roots: [PathBuf; 3]) -> Option<File> {
    let parsed = parse_app_path(path).ok()?;
    let (leaf, parents) = parsed.components().split_last()?;
    let root = &roots[parsed.root().index()];
    let mut dir = open_root(root, true).ok()??;
    for part in parents {
        dir = mkdirat_and_open(&dir, part).ok()?;
    }
    open_at_fd(dir.as_raw_fd(), leaf, mode)
}

/// Remove a file, symbolic link, or directory tree beneath an `app:/` root without
/// following any symbolic link along the way or inside the tree.
/// Returns `true` when the target is absent or removed; `false` when an ancestor is a link,
/// the path is invalid, or removal fails.
pub(crate) fn remove_tree_from(path: &str, roots: [PathBuf; 3]) -> bool {
    let Ok(parsed) = parse_app_path(path) else {
        return false;
    };
    let Some((leaf, parents)) = parsed.components().split_last() else {
        return false;
    };
    let root = &roots[parsed.root().index()];
    let mut dir = match open_root(root, false) {
        Ok(Some(dir)) => dir,
        Ok(None) => return true,
        Err(_) => return false,
    };
    for part in parents {
        match openat_dir(&dir, part) {
            Ok(next) => dir = next,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return true,
            Err(_) => return false,
        }
    }
    let Ok(leaf_c) = c_name(leaf) else {
        return false;
    };
    remove_raw(&dir, &leaf_c, 0).is_ok()
}

/// Verify that every held directory path still resolves without symlinks to the exact
/// `(dev, ino)` of its opened descriptor.
fn verify_held(held: &[(PathBuf, File)], leaf: Option<(&Path, u64, u64)>) -> bool {
    for (prefix, fd) in held {
        let (Ok(actual), Ok(pinned)) = (std::fs::symlink_metadata(prefix), fd.metadata()) else {
            return false;
        };
        if actual.file_type().is_symlink()
            || (actual.dev(), actual.ino()) != (pinned.dev(), pinned.ino())
        {
            return false;
        }
    }
    if let Some((path, dev, ino)) = leaf {
        let Ok(actual) = std::fs::symlink_metadata(path) else {
            return false;
        };
        if actual.file_type().is_symlink() || (actual.dev(), actual.ino()) != (dev, ino) {
            return false;
        }
    }
    true
}

/// Descriptor-relative `picker::place_from` on Unix: walks existing components via
/// `openat(O_NOFOLLOW | O_DIRECTORY)` and verifies every walked directory and existing
/// leaf matches its pinned `(dev, ino)` before returning the path.
pub(crate) fn place_from(path: &str, roots: [PathBuf; 3]) -> Option<PathBuf> {
    place_from_with(path, roots, |_| {})
}

fn place_from_with(
    path: &str,
    roots: [PathBuf; 3],
    mut after_step: impl FnMut(usize),
) -> Option<PathBuf> {
    let parsed = parse_app_path(path).ok()?;
    let (leaf, parents) = parsed.components().split_last()?;
    let root = &roots[parsed.root().index()];
    let mut joined = root.clone();
    for part in parsed.components() {
        joined.push(part);
    }
    let root_fd = match open_root(root, false) {
        Ok(Some(fd)) => fd,
        Ok(None) => return Some(joined),
        Err(_) => return None,
    };
    let mut held = Vec::with_capacity(parents.len() + 1);
    let mut prefix = root.clone();
    held.push((prefix.clone(), root_fd));
    after_step(0);

    let mut reached_parent = true;
    for (i, part) in parents.iter().enumerate() {
        let parent_fd = &held.last()?.1;
        match openat_dir(parent_fd, part) {
            Ok(next) => {
                prefix.push(part);
                held.push((prefix.clone(), next));
                after_step(i + 1);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                reached_parent = false;
                break;
            }
            Err(_) => return None,
        }
    }

    let mut leaf_id = None;
    if reached_parent {
        let leaf_c = c_name(leaf).ok()?;
        match fstatat_nofollow(held.last()?.1.as_raw_fd(), &leaf_c) {
            Ok(st) => {
                let kind = file_kind(st.st_mode);
                if kind != libc::S_IFREG && kind != libc::S_IFDIR {
                    return None;
                }
                #[allow(clippy::unnecessary_cast)]
                {
                    leaf_id = Some((joined.as_path(), st.st_dev as u64, st.st_ino as u64));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }

    verify_held(&held, leaf_id).then_some(joined)
}

/// Descriptor-relative identity and modification stamp for an `app:/` regular
/// file on Unix without following symbolic links or opening the leaf.
pub(crate) fn stamp_from(path: &str, roots: [PathBuf; 3]) -> Option<crate::picker::AppFileStamp> {
    let parsed = parse_app_path(path).ok()?;
    let (leaf, parents) = parsed.components().split_last()?;
    let root = &roots[parsed.root().index()];
    let mut dir = open_root(root, false).ok()??;
    for part in parents {
        dir = openat_dir(&dir, part).ok()?;
    }
    let leaf_c = c_name(leaf).ok()?;
    let info = fstatat_nofollow(dir.as_raw_fd(), &leaf_c).ok()?;
    if file_kind(info.st_mode) != libc::S_IFREG {
        return None;
    }
    Some(crate::picker::AppFileStamp::from_unix(
        info.st_dev as u64,
        info.st_ino as u64,
        info.st_size as u64,
        info.st_mtime as i64,
        info.st_mtime_nsec as i64,
        info.st_ctime as i64,
        info.st_ctime_nsec as i64,
    ))
}

/// Descriptor-relative `picker::file_from` on Unix: opens the regular file via `openat`
/// and verifies every walked directory and the final file still match their pinned
/// `(dev, ino)` without any symlink before returning the path.
pub(crate) fn file_from(path: &str, roots: [PathBuf; 3]) -> Option<PathBuf> {
    file_from_with(path, roots, |_| {})
}

fn file_from_with(
    path: &str,
    roots: [PathBuf; 3],
    mut after_step: impl FnMut(usize),
) -> Option<PathBuf> {
    let parsed = parse_app_path(path).ok()?;
    let (leaf, parents) = parsed.components().split_last()?;
    let root = &roots[parsed.root().index()];
    let mut joined = root.clone();
    for part in parsed.components() {
        joined.push(part);
    }
    let root_fd = open_root(root, false).ok()??;
    let mut held = Vec::with_capacity(parents.len() + 1);
    let mut prefix = root.clone();
    held.push((prefix.clone(), root_fd));
    after_step(0);

    for (i, part) in parents.iter().enumerate() {
        let parent_fd = &held.last()?.1;
        let next = openat_dir(parent_fd, part).ok()?;
        prefix.push(part);
        held.push((prefix.clone(), next));
        after_step(i + 1);
    }

    let leaf_c = c_name(leaf).ok()?;
    let file = openat_raw(
        held.last()?.1.as_raw_fd(),
        &leaf_c,
        libc::O_RDONLY | libc::O_NONBLOCK,
        0,
    )
    .ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    after_step(parents.len() + 1);

    verify_held(&held, Some((joined.as_path(), meta.dev(), meta.ino()))).then_some(joined)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::symlink;

    fn fresh_base(name: &str) -> PathBuf {
        let base =
            std::env::temp_dir().join(format!("exact-picker-unix-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    /// Swapping an intermediate directory for a symlink mid-walk is refused by both
    /// `place_from_with` and `file_from_with`, and swapping the leaf after `openat`
    /// is refused by `file_from_with`.
    #[test]
    fn mid_walk_symlink_swap_is_refused_by_place_and_file() {
        let base = fresh_base("mid-walk");
        let roots = [base.join("data"), base.join("cache"), base.join("tmp")];
        let outside = base.join("outside");
        std::fs::create_dir_all(roots[0].join("a/b")).unwrap();
        std::fs::create_dir_all(outside.join("b")).unwrap();
        std::fs::write(roots[0].join("a/b/note.txt"), "inside").unwrap();
        std::fs::write(outside.join("b/note.txt"), "secret").unwrap();

        // Swap `data/a` for a symlink to `outside` right after step 1 opens `data/a`.
        let placed = place_from_with("app:/data/a/b/note.txt", roots.clone(), |step| {
            if step == 1 {
                std::fs::rename(roots[0].join("a"), base.join("a-moved")).unwrap();
                symlink(&outside, roots[0].join("a")).unwrap();
            }
        });
        assert_eq!(
            placed, None,
            "place_from must refuse a directory swapped mid-walk"
        );

        // Restore `data/a` and repeat the same mid-walk swap for `file_from_with`.
        std::fs::remove_file(roots[0].join("a")).unwrap();
        std::fs::rename(base.join("a-moved"), roots[0].join("a")).unwrap();
        assert_eq!(
            file_from("app:/data/a/b/note.txt", roots.clone()),
            Some(roots[0].join("a/b/note.txt"))
        );

        let filed = file_from_with("app:/data/a/b/note.txt", roots.clone(), |step| {
            if step == 1 {
                std::fs::rename(roots[0].join("a"), base.join("a-moved")).unwrap();
                symlink(&outside, roots[0].join("a")).unwrap();
            }
        });
        assert_eq!(
            filed, None,
            "file_from must refuse a parent swapped mid-walk"
        );

        // Restore and swap the leaf itself right after `openat` opened it.
        std::fs::remove_file(roots[0].join("a")).unwrap();
        std::fs::rename(base.join("a-moved"), roots[0].join("a")).unwrap();
        let leaf_swapped = file_from_with("app:/data/a/b/note.txt", roots.clone(), |step| {
            if step == 3 {
                std::fs::remove_file(roots[0].join("a/b/note.txt")).unwrap();
                symlink(outside.join("b/note.txt"), roots[0].join("a/b/note.txt")).unwrap();
            }
        });
        assert_eq!(
            leaf_swapped, None,
            "file_from must refuse a leaf swapped after open"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// Once an `AppDirectory` descriptor is held, swapping an ancestor directory for a
    /// symlink cannot redirect subsequent `open_at_fd`, `rename_at_fd`, or `unlink_at_fd`.
    #[test]
    fn held_directory_descriptor_stays_pinned_after_ancestor_swap() {
        let base = fresh_base("pinned-dir");
        let roots = [base.join("data"), base.join("cache"), base.join("tmp")];
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "kept").unwrap();

        let dir = open_dir_from("app:/data/transcript", true, false, roots.clone()).unwrap();

        // Replace `data/transcript` with a symlink pointing outside the app roots.
        std::fs::rename(roots[0].join("transcript"), base.join("transcript-moved")).unwrap();
        symlink(&outside, roots[0].join("transcript")).unwrap();

        // Appending through the held descriptor writes into the moved original directory,
        // never into `outside`.
        {
            let mut f = open_at_fd(dir.as_raw_fd(), "00000.jsonl", OPEN_WRITE_APPEND).unwrap();
            f.write_all(b"line1\n").unwrap();
        }
        {
            let mut f = open_at_fd(dir.as_raw_fd(), "00000.jsonl", OPEN_WRITE_APPEND).unwrap();
            f.write_all(b"line2\n").unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(base.join("transcript-moved/00000.jsonl")).unwrap(),
            "line1\nline2\n"
        );
        assert!(!outside.join("00000.jsonl").exists());

        // Exclusive temp creation + rename_at_fd stays pinned to the held directory too.
        {
            let mut tmp = open_at_fd(
                dir.as_raw_fd(),
                ".recording-1.tmp",
                OPEN_READ_WRITE_CREATE_NEW,
            )
            .unwrap();
            tmp.write_all(b"audio").unwrap();
        }
        assert!(rename_at_fd(
            dir.as_raw_fd(),
            ".recording-1.tmp",
            "take.wav"
        ));
        assert_eq!(
            std::fs::read_to_string(base.join("transcript-moved/take.wav")).unwrap(),
            "audio"
        );
        assert!(!outside.join("take.wav").exists());

        // Symlink planted directly at a leaf inside the held directory is refused by open & rename.
        symlink(
            outside.join("secret.txt"),
            base.join("transcript-moved/linked.txt"),
        )
        .unwrap();
        assert!(open_at_fd(dir.as_raw_fd(), "linked.txt", OPEN_WRITE_TRUNCATE).is_none());
        assert!(open_at_fd(dir.as_raw_fd(), "linked.txt", OPEN_READ).is_none());
        {
            let mut tmp =
                open_at_fd(dir.as_raw_fd(), ".recording-2.tmp", OPEN_WRITE_CREATE_NEW).unwrap();
            tmp.write_all(b"clobber").unwrap();
        }
        assert!(!rename_at_fd(
            dir.as_raw_fd(),
            ".recording-2.tmp",
            "linked.txt"
        ));
        assert!(unlink_at_fd(dir.as_raw_fd(), ".recording-2.tmp"));
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "kept"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// `open_dir_from(..., replace = true)` and `remove_tree_from` empty directories without
    /// following nested links, refuse symlinked ancestors, and refuse replacing a regular file
    /// or an app root.
    #[test]
    fn replace_directory_and_remove_tree_never_follow_symlinks() {
        let base = fresh_base("replace-remove");
        let roots = [base.join("data"), base.join("cache"), base.join("tmp")];
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("db.sqlite"), "important").unwrap();

        // Populate a transcript directory with an old file and a symlink to `outside`.
        let tdir = roots[0].join("takes/t1");
        std::fs::create_dir_all(&tdir).unwrap();
        std::fs::write(tdir.join("00000.jsonl"), "stale").unwrap();
        symlink(&outside, tdir.join("escape")).unwrap();

        let fresh = open_dir_from("app:/data/takes/t1", true, true, roots.clone()).unwrap();
        assert!(!tdir.join("00000.jsonl").exists());
        assert!(!tdir.join("escape").exists());
        assert_eq!(
            std::fs::read_to_string(outside.join("db.sqlite")).unwrap(),
            "important"
        );
        {
            let mut f = open_at_fd(fresh.as_raw_fd(), "00000.jsonl", OPEN_WRITE_APPEND).unwrap();
            f.write_all(b"fresh\n").unwrap();
        }
        drop(fresh);

        // Replacing an app root itself, a regular file, or a symlink is refused.
        assert!(open_dir_from("app:/data", true, true, roots.clone()).is_none());
        std::fs::write(roots[0].join("regular"), "keep").unwrap();
        assert!(open_dir_from("app:/data/regular", true, true, roots.clone()).is_none());
        assert_eq!(
            std::fs::read_to_string(roots[0].join("regular")).unwrap(),
            "keep"
        );
        symlink(&outside, roots[0].join("linked-dir")).unwrap();
        assert!(open_dir_from("app:/data/linked-dir", true, true, roots.clone()).is_none());
        assert!(open_dir_from("app:/data/linked-dir/sub", true, true, roots.clone()).is_none());

        // `remove_tree_from` refuses a symlinked ancestor, removes a symlink leaf alone, and
        // empties a real directory without following links inside it.
        assert!(!remove_tree_from(
            "app:/data/linked-dir/db.sqlite",
            roots.clone()
        ));
        assert!(remove_tree_from("app:/data/linked-dir", roots.clone()));
        assert!(!roots[0].join("linked-dir").exists());
        assert_eq!(
            std::fs::read_to_string(outside.join("db.sqlite")).unwrap(),
            "important"
        );
        symlink(&outside, tdir.join("escape2")).unwrap();
        assert!(remove_tree_from("app:/data/takes", roots.clone()));
        assert!(!roots[0].join("takes").exists());
        assert_eq!(
            std::fs::read_to_string(outside.join("db.sqlite")).unwrap(),
            "important"
        );
        assert!(
            remove_tree_from("app:/tmp/absent/tree", roots.clone()),
            "an absent root or tree is already gone"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    /// `open_write_from` creates nested directories via `mkdirat` + `openat`, refuses symlinks
    /// at any component, and never blocks on a FIFO.
    #[test]
    fn open_write_refuses_symlinks_and_fifos_without_blocking() {
        let base = fresh_base("open-write");
        let roots = [base.join("data"), base.join("cache"), base.join("tmp")];
        let outside = base.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "kept").unwrap();

        // Nested write creates missing roots and parent dirs and reads back cleanly.
        {
            let mut f = open_write_from(
                "app:/tmp/camera/day/1.jpg",
                OPEN_READ_WRITE_TRUNCATE,
                roots.clone(),
            )
            .unwrap();
            f.write_all(b"jpeg").unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(roots[2].join("camera/day/1.jpg")).unwrap(),
            "jpeg"
        );
        // Root-level file write (parent is the app root itself).
        {
            let mut f = open_write_from("app:/data/state.json", OPEN_WRITE_TRUNCATE, roots.clone())
                .unwrap();
            f.write_all(b"{}").unwrap();
        }
        let mut got = String::new();
        open_dir_from("app:/data", false, false, roots.clone())
            .and_then(|d| open_at_fd(d.as_raw_fd(), "state.json", OPEN_READ))
            .unwrap()
            .read_to_string(&mut got)
            .unwrap();
        assert_eq!(got, "{}");

        // Symlinks at root, ancestor, or leaf are refused.
        symlink(&outside, roots[0].join("linked")).unwrap();
        symlink(outside.join("secret.txt"), roots[0].join("leaf-link")).unwrap();
        assert!(
            open_write_from("app:/data/linked/x.jpg", OPEN_WRITE_TRUNCATE, roots.clone()).is_none()
        );
        assert!(
            open_write_from("app:/data/leaf-link", OPEN_WRITE_TRUNCATE, roots.clone()).is_none()
        );
        let linked_root = [base.join("root-link"), roots[1].clone(), roots[2].clone()];
        symlink(&outside, &linked_root[0]).unwrap();
        assert!(open_write_from("app:/data/x.jpg", OPEN_WRITE_TRUNCATE, linked_root).is_none());
        assert_eq!(
            std::fs::read_to_string(outside.join("secret.txt")).unwrap(),
            "kept"
        );

        // A FIFO at the leaf is refused immediately without blocking.
        let fifo = roots[0].join("pipe.jsonl");
        let fifo_c = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
        assert!(place_from("app:/data/pipe.jsonl", roots.clone()).is_none());
        assert!(
            open_write_from("app:/data/pipe.jsonl", OPEN_WRITE_APPEND, roots.clone()).is_none()
        );
        assert!(
            open_write_from("app:/data/pipe.jsonl", OPEN_WRITE_TRUNCATE, roots.clone()).is_none()
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
