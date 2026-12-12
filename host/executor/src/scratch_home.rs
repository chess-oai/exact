//! A drive's temporary home when it supplies no `--home` (LLP 1133.007 §7).
use std::io;
#[cfg(windows)]
use std::io::Write;
use std::path::{Path, PathBuf};

const CREATE_ATTEMPTS: usize = 16;
const NONCE_MASK: u64 = (1 << 52) - 1;
const SWEEP_SCAN_LIMIT: usize = 256;
const SWEEP_REMOVE_LIMIT: usize = 16;

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirId {
    dev: u64,
    ino: u64,
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirId {
    volume: u32,
    index: u64,
}

#[cfg(not(any(unix, windows)))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirId;

#[cfg(unix)]
fn dir_id(path: &Path) -> Option<DirId> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).ok()?;
    meta.file_type().is_dir().then(|| DirId {
        dev: meta.dev(),
        ino: meta.ino(),
    })
}

#[cfg(windows)]
#[allow(unsafe_code)] // GetFileInformationByHandle reads directory volume+index without following reparse points.
fn dir_id(path: &Path) -> Option<DirId> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;

    const FILE_SHARE_READ: u32 = 0x0000_0001;
    const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    const FILE_SHARE_DELETE: u32 = 0x0000_0004;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;

    #[repr(C)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct ByHandleFileInformation {
        attributes: u32,
        creation_time: FileTime,
        last_access_time: FileTime,
        last_write_time: FileTime,
        volume_serial_number: u32,
        file_size_high: u32,
        file_size_low: u32,
        number_of_links: u32,
        file_index_high: u32,
        file_index_low: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            file: *mut std::ffi::c_void,
            info: *mut ByHandleFileInformation,
        ) -> i32;
    }

    let file = std::fs::OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let mut info = std::mem::MaybeUninit::<ByHandleFileInformation>::zeroed();
    // SAFETY: `file` is a valid open handle and `info` points to writable `ByHandleFileInformation`.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return None;
    }
    // SAFETY: `GetFileInformationByHandle` returned non-zero, initializing `info`.
    let info = unsafe { info.assume_init() };
    if (info.attributes & FILE_ATTRIBUTE_DIRECTORY) == 0
        || (info.attributes & FILE_ATTRIBUTE_REPARSE_POINT) != 0
    {
        return None;
    }
    let index = ((info.file_index_high as u64) << 32) | (info.file_index_low as u64);
    if info.volume_serial_number == 0 && index == 0 {
        return None;
    }
    Some(DirId {
        volume: info.volume_serial_number,
        index,
    })
}

#[cfg(not(any(unix, windows)))]
fn dir_id(_path: &Path) -> Option<DirId> {
    None
}

fn leaf_name(pid: u32, nonce: u64) -> String {
    let nonce = nonce & NONCE_MASK;
    // Keep the basename no longer than `exact-agent-home-<pid>` so a
    // Unix socket bound under the home keeps the same `sun_path` budget.
    let leaf = format!("eh-{pid}-{nonce:013x}");
    debug_assert_eq!(
        leaf.len(),
        "exact-agent-home-".len() + pid.to_string().len()
    );
    leaf
}

fn parse_leaf_pid(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("eh-")?;
    let (pid_str, nonce) = rest.split_once('-')?;
    if pid_str.is_empty()
        || (pid_str.len() > 1 && pid_str.starts_with('0'))
        || nonce.len() != 13
        || !nonce
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    {
        return None;
    }
    pid_str.parse::<u32>().ok().filter(|&pid| pid > 0)
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    const ESRCH: i32 = 3;
    let Ok(pid) = i32::try_from(pid) else {
        return true;
    };
    if pid <= 1 {
        return true;
    }
    match ibex2::process::signal_process_if(pid, 0, |_| true) {
        Ok(sent) => sent,
        Err(error) => error.raw_os_error() != Some(ESRCH),
    }
}

#[cfg(windows)]
#[allow(unsafe_code)] // OpenProcess/GetExitCodeProcess query whether a stale home's PID still lives.
fn process_alive(pid: u32) -> bool {
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_INVALID_PARAMETER: u32 = 87;
    const STILL_ACTIVE: u32 = 259;

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        fn GetLastError() -> u32;
    }

    if pid == 0 {
        return true;
    }
    // SAFETY: Standard Win32 read-only process status query; handle is closed before returning.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return GetLastError() != ERROR_INVALID_PARAMETER;
        }
        let mut code = STILL_ACTIVE;
        let ok = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        ok == 0 || code == STILL_ACTIVE
    }
}

#[cfg(not(any(unix, windows)))]
fn process_alive(_pid: u32) -> bool {
    true
}

/// Remove `path` only when its current directory identity still matches `expected`.
/// If `expected` is `None` or the entry was renamed and replaced, skip removal.
fn remove_owned(path: &Path, expected: Option<DirId>) -> io::Result<()> {
    match path.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Ok(()),
        Ok(_) => {}
    }
    let Some(expected) = expected else {
        return Ok(());
    };
    if dir_id(path) != Some(expected) {
        return Ok(());
    }
    match std::fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// Best-effort bounded cleanup of leftover `eh-<pid>-<nonce>` homes whose owning process exited.
fn sweep_stale_in(parent: &Path, current_pid: u32, is_alive: impl Fn(u32) -> bool) -> usize {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.take(SWEEP_SCAN_LIMIT) {
        if removed >= SWEEP_REMOVE_LIMIT {
            break;
        }
        let Ok(entry) = entry else { continue };
        let name = entry.file_name();
        let Some(pid) = name.to_str().and_then(parse_leaf_pid) else {
            continue;
        };
        if pid == current_pid || is_alive(pid) {
            continue;
        }
        let path = entry.path();
        let Some(id) = dir_id(&path) else { continue };
        if remove_owned(&path, Some(id)).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[derive(Debug)]
struct CreatedHome {
    path: PathBuf,
    id: Option<DirId>,
}

fn create_in(
    temp: &Path,
    pid: u32,
    mut nonce: impl FnMut() -> io::Result<u64>,
) -> Result<CreatedHome, (io::Error, Option<PathBuf>)> {
    if let Err(error) = std::fs::create_dir_all(temp) {
        let uncreated = cfg!(unix)
            .then(|| nonce().ok().map(|n| temp.join(leaf_name(pid, n))))
            .flatten()
            .filter(|path| path.symlink_metadata().is_err());
        return Err((error, uncreated));
    }
    // On Windows, resolve junctions in the temporary directory once before
    // exclusive creation so cleanup removes only what this drive created. On
    // Unix, keep `temp` unexpanded so short symlink aliases stay within
    // `sun_path` and `PATH_MAX`.
    #[cfg(windows)]
    let parent = std::fs::canonicalize(temp).map_err(|error| (error, None))?;
    #[cfg(not(windows))]
    let parent = temp.to_path_buf();
    for _ in 0..CREATE_ATTEMPTS {
        let nonce = nonce().map_err(|error| (error, None))?;
        let path = parent.join(leaf_name(pid, nonce));
        match std::fs::create_dir(&path) {
            Ok(()) => {
                let id = dir_id(&path);
                return Ok(CreatedHome { path, id });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                let uncreated = (cfg!(unix) && path.symlink_metadata().is_err()).then_some(path);
                return Err((error, uncreated));
            }
        }
    }
    Err((
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("all {CREATE_ATTEMPTS} candidate names already exist in {parent:?}"),
        ),
        None,
    ))
}

fn random_nonce() -> io::Result<u64> {
    let mut bytes = [0; 8];
    ibex2::stdlib::crypto::get_random_values(&mut bytes)
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(u64::from_le_bytes(bytes))
}

#[cfg(unix)]
fn home_cell() -> &'static Result<CreatedHome, (io::Error, Option<PathBuf>)> {
    static HOME: std::sync::OnceLock<Result<CreatedHome, (io::Error, Option<PathBuf>)>> =
        std::sync::OnceLock::new();

    fn remove_at_exit() {
        if let Some(Ok(home)) = HOME.get() {
            // Silent best effort at exit: writing to a closed stderr pipe on
            // macOS Swift hosts raises SIGPIPE under SIG_DFL.
            let _ = remove_owned(&home.path, home.id);
        }
    }

    HOME.get_or_init(|| {
        let pid = std::process::id();
        let home = create_in(&std::env::temp_dir(), pid, random_nonce)?;
        if let Some(parent) = home.path.parent() {
            sweep_stale_in(parent, pid, process_alive);
        }
        ibex2::process::wait_at_exit(remove_at_exit);
        Ok(home)
    })
}

#[cfg(unix)]
pub(super) fn get() -> io::Result<PathBuf> {
    match home_cell() {
        Ok(home) => Ok(home.path.clone()),
        Err((error, _)) => Err(ibex2::stdlib::fs::copy_io_error(error)),
    }
}

#[cfg(unix)]
pub(super) fn roots_home() -> (Option<PathBuf>, Option<io::Error>) {
    match home_cell() {
        Ok(home) => (Some(home.path.clone()), None),
        Err((error, uncreated)) => (
            uncreated.clone(),
            Some(ibex2::stdlib::fs::copy_io_error(error)),
        ),
    }
}

#[cfg(windows)]
pub(super) struct ScratchHome {
    path: PathBuf,
    id: Option<DirId>,
}

#[cfg(windows)]
impl ScratchHome {
    pub(super) fn new(temp: &Path) -> io::Result<Self> {
        let pid = std::process::id();
        let created = create_in(temp, pid, random_nonce).map_err(|(error, _)| error)?;
        if let Some(parent) = created.path.parent() {
            sweep_stale_in(parent, pid, process_alive);
        }
        Ok(Self {
            path: created.path,
            id: created.id,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(windows)]
impl Drop for ScratchHome {
    fn drop(&mut self) {
        // `std::fs::remove_dir_all` walks by handle without following links
        // and deletes read-only files where the volume supports POSIX delete.
        // https://doc.rust-lang.org/std/fs/fn.remove_dir_all.html#platform-specific-behavior
        if let Err(error) = remove_owned(&self.path, self.id) {
            let _ = writeln!(
                io::stderr(),
                "exact: cannot remove agent scratch home {:?}: {error}",
                self.path
            );
        }
    }
}

#[cfg(test)]
#[path = "scratch_home_tests.rs"]
mod tests;
