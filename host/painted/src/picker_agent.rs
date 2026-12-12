//! Unique fallback directory for [`super::roots`] when a drive sets no
//! `EXACT_AGENT_STORAGE`: created exclusively per process and removed at exit.
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const CREATE_ATTEMPTS: usize = 16;
const NONCE_MASK: u64 = (1 << 52) - 1;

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
#[allow(unsafe_code)] // GetFileInformationByHandle reads directory identity without following reparse points.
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
    // SAFETY: `file` is a valid handle and `info` points to writable `ByHandleFileInformation`.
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

struct OwnedDir {
    path: PathBuf,
    id: Option<DirId>,
}

fn leaf_name(pid: u32, nonce: u64) -> String {
    format!("exact-agent-{pid}-{:013x}", nonce & NONCE_MASK)
}

fn random_nonce() -> io::Result<u64> {
    let mut bytes = [0; 8];
    ibex2::stdlib::crypto::get_random_values(&mut bytes)
        .map_err(|error| io::Error::other(error.to_string()))?;
    Ok(u64::from_le_bytes(bytes))
}

fn create_in(
    temp: &Path,
    pid: u32,
    mut nonce: impl FnMut() -> io::Result<u64>,
) -> io::Result<OwnedDir> {
    std::fs::create_dir_all(temp)?;
    #[cfg(windows)]
    let parent = std::fs::canonicalize(temp)?;
    #[cfg(not(windows))]
    let parent = temp.to_path_buf();
    for _ in 0..CREATE_ATTEMPTS {
        let path = parent.join(leaf_name(pid, nonce()?));
        match std::fs::create_dir(&path) {
            Ok(()) => {
                let id = dir_id(&path);
                return Ok(OwnedDir { path, id });
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!("all {CREATE_ATTEMPTS} picker fallback names already exist in {parent:?}"),
    ))
}

fn remove_owned(path: &Path, expected: Option<DirId>) {
    let Some(expected) = expected else { return };
    if dir_id(path) != Some(expected) {
        return;
    }
    let _ = std::fs::remove_dir_all(path);
}

static FALLBACK: OnceLock<OwnedDir> = OnceLock::new();

fn remove_at_exit() {
    if let Some(dir) = FALLBACK.get() {
        remove_owned(&dir.path, dir.id);
    }
}

#[cfg(unix)]
fn register_exit_cleanup() {
    ibex2::process::wait_at_exit(remove_at_exit);
}

#[cfg(windows)]
#[allow(unsafe_code)] // CRT atexit removes the process's exclusive fallback directory at exit.
fn register_exit_cleanup() {
    extern "C" {
        fn atexit(func: extern "C" fn()) -> std::ffi::c_int;
    }
    extern "C" fn remove() {
        remove_at_exit();
    }
    // SAFETY: `remove` is a plain `extern "C" fn()` registered once for process exit.
    unsafe {
        atexit(remove);
    }
}

#[cfg(not(any(unix, windows)))]
fn register_exit_cleanup() {}

/// The unique fallback directory of this process that [`super::roots`] creates
/// exclusively on first use and removes at process exit.
pub(super) fn fallback_base() -> PathBuf {
    FALLBACK
        .get_or_init(|| {
            let pid = std::process::id();
            let temp = std::env::temp_dir();
            match create_in(&temp, pid, random_nonce) {
                Ok(dir) => {
                    register_exit_cleanup();
                    dir
                }
                Err(_) => {
                    let fallback = random_nonce().unwrap_or(0);
                    OwnedDir {
                        path: temp.join(leaf_name(pid, fallback)),
                        id: None,
                    }
                }
            }
        })
        .path
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn fallback_creates_unique_directory_and_retries_collisions() {
        let base = std::env::temp_dir().join(format!(
            "exact-picker-fallback-test-{}-{:x}",
            std::process::id(),
            random_nonce().unwrap()
        ));
        std::fs::create_dir(&base).unwrap();
        let pid = 98_765;
        let legacy = base.join(format!("exact-agent-{pid}"));
        std::fs::create_dir(&legacy).unwrap();
        std::fs::write(legacy.join("old.txt"), b"stale").unwrap();
        let colliding = base.join(leaf_name(pid, 7));
        std::fs::create_dir(&colliding).unwrap();
        std::fs::write(colliding.join("prior.txt"), b"prior").unwrap();

        let mut nonces = [7, 8].into_iter();
        let created = create_in(&base, pid, || Ok(nonces.next().unwrap())).unwrap();
        assert!(created.id.is_some());
        assert_ne!(created.path, legacy);
        assert_ne!(created.path, colliding);
        assert!(std::fs::read_dir(&created.path).unwrap().next().is_none());
        assert_eq!(std::fs::read(legacy.join("old.txt")).unwrap(), b"stale");
        assert_eq!(
            std::fs::read(colliding.join("prior.txt")).unwrap(),
            b"prior"
        );

        // Renaming the directory and placing another at its old path must not delete the replacement.
        let moved = base.join("moved");
        std::fs::rename(&created.path, &moved).unwrap();
        std::fs::create_dir(&created.path).unwrap();
        std::fs::write(created.path.join("keep.txt"), b"replacement").unwrap();
        remove_owned(&created.path, created.id);
        assert_eq!(
            std::fs::read(created.path.join("keep.txt")).unwrap(),
            b"replacement"
        );
        remove_owned(&moved, created.id);
        assert!(!moved.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn fallback_roots_are_unique_and_removed_at_exit() {
        const CHILD_ENV: &str = "EXACT_PICKER_FALLBACK_CHILD";
        if let Some(record) = std::env::var_os(CHILD_ENV) {
            let [data, _, _] = super::super::roots();
            let base = data.parent().unwrap();
            std::fs::create_dir_all(&data).unwrap();
            std::fs::write(data.join("picked.txt"), b"ok").unwrap();
            std::fs::write(record, base.to_string_lossy().as_bytes()).unwrap();
            std::process::exit(0);
        }

        let fixture = std::env::temp_dir().join(format!(
            "exact-picker-exit-test-{}-{:x}",
            std::process::id(),
            random_nonce().unwrap()
        ));
        let temp = fixture.join("temp");
        std::fs::create_dir_all(&temp).unwrap();
        let record = fixture.join("base.txt");
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "picker::agent_roots::tests::fallback_roots_are_unique_and_removed_at_exit",
                "--nocapture",
            ])
            .env(CHILD_ENV, &record)
            .env("TMPDIR", &temp)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .env_remove("EXACT_AGENT_STORAGE")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "child failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let created = PathBuf::from(std::fs::read_to_string(&record).unwrap());
        assert!(
            created
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("exact-agent-")),
            "unexpected fallback path: {created:?}"
        );
        assert!(!created.exists(), "fallback dir left behind: {created:?}");
        let _ = std::fs::remove_dir_all(&fixture);
    }
}
