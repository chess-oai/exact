use super::{create_in, remove_owned, sweep_stale_in, CREATE_ATTEMPTS, SWEEP_REMOVE_LIMIT};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SCREENSHOT: &str = "Pictures/Screenshots/Screenshot.png";

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let name = ibex2::stdlib::crypto::random_uuid().unwrap();
        let hex: String = name.chars().filter(|&c| c != '-').take(12).collect();
        Self::create(std::env::temp_dir().join(format!("eh-t-{hex}")))
    }

    fn create(path: PathBuf) -> Self {
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        if self.0.join("temp").is_dir() {
            set_temp_mode(&self.0.join("temp"), 0o755);
        }
        #[cfg(windows)]
        if let Err(error) = clear_fixture_readonly(&self.0) {
            eprintln!(
                "cannot clear read-only scratch fixture {:?}: {error}",
                self.0
            );
        }
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(windows)]
fn readonly_file(home: &Path) -> PathBuf {
    home.join("Pictures/readonly.png")
}

#[cfg(unix)]
fn set_temp_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn clear_fixture_readonly(base: &Path) -> std::io::Result<()> {
    let clear = || {
        let name = fs::read_to_string(base.join("home-name"))?;
        if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
            return Ok(());
        }
        let home = base.canonicalize()?.join("temp").join(name);
        let file = readonly_file(&home);
        let mut permissions = file.metadata()?.permissions();
        permissions.set_readonly(false);
        fs::set_permissions(file, permissions)
    };
    match clear() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)]
fn volume_deletes_readonly(temp: &Path) -> bool {
    let probe = temp.join("readonly-probe");
    fs::write(&probe, b"probe").unwrap();
    let mut permissions = probe.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&probe, permissions).unwrap();
    match fs::remove_file(&probe) {
        Ok(()) => true,
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut permissions = probe.metadata().unwrap().permissions();
            permissions.set_readonly(false);
            fs::set_permissions(&probe, permissions).unwrap();
            fs::remove_file(&probe).unwrap();
            false
        }
        Err(error) => panic!("unexpected probe error for {probe:?}: {error}"),
    }
}

fn assert_not_reentered(temp: &Path, home: &Path) {
    assert!(home.is_dir());
    let stale = home.join("left-behind");
    fs::write(&stale, b"previous drive").unwrap();
    let (_, name) = home
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
        .split_once('-')
        .unwrap();
    let (pid, nonce) = name.split_once('-').unwrap();
    let nonce = u64::from_str_radix(nonce, 16).unwrap();
    let mut candidates = [nonce, nonce ^ 1].into_iter();
    let fresh = create_in(temp, pid.parse().unwrap(), || {
        Ok(candidates.next().unwrap())
    })
    .unwrap()
    .path;
    assert_ne!(fresh, home);
    assert!(fs::read_dir(&fresh).unwrap().next().is_none());
    assert_eq!(fs::read(stale).unwrap(), b"previous drive");
    fs::remove_dir_all(fresh).unwrap();
}

fn drive_core(_parent: &Path) -> crate::Core {
    let core = crate::Core::start(None, "", Box::new(|| {}));
    #[cfg(unix)]
    core.allow_processes();
    #[cfg(windows)]
    core.install_folders(|| _parent.to_owned());
    core
}

fn drive_home(_core: &crate::Core) -> PathBuf {
    #[cfg(unix)]
    {
        crate::process::home(&_core.shared.processes).unwrap()
    }
    #[cfg(windows)]
    {
        ibex2::stdlib::fs::resolve_known_folder("screenshots:/")
            .unwrap()
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned()
    }
}

fn assert_missing(path: &Path) {
    assert_eq!(
        path.symlink_metadata().unwrap_err().kind(),
        std::io::ErrorKind::NotFound,
        "{}",
        path.display()
    );
}

fn run_uncreatable_temp(case: &std::ffi::OsStr, temp: &Path, base: &Path) -> i32 {
    let _ = case;
    let core = drive_core(temp);
    assert!(core.ordered_idle());
    let app_dir = base.join("app");
    let app_roots = [
        app_dir.join("data"),
        app_dir.join("cache"),
        app_dir.join("tmp"),
    ];
    for dir in &app_roots {
        fs::create_dir_all(dir).unwrap();
    }
    let app_grants = ibex2::grant::GrantSet::parse("fs.write app:/tmp").unwrap();
    let app_dirs =
        ibex2::stdlib::app_fs::AppDirectories::new(&app_roots[0], &app_roots[1], &app_roots[2])
            .unwrap();
    ibex2::stdlib::fs::run(
        &app_grants,
        Some(&app_dirs),
        ibex2::stdlib::fs::FsOp::WriteFile,
        "app:/tmp/unrelated.txt",
        None,
        Some(b"ok"),
    )
    .unwrap();
    assert_eq!(fs::read(app_roots[2].join("unrelated.txt")).unwrap(), b"ok");
    #[cfg(unix)]
    {
        assert_eq!(
            crate::process::home(&core.shared.processes)
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::PermissionDenied
        );
        let known_err = ibex2::stdlib::fs::resolve_known_folder("screenshots:/")
            .unwrap_err()
            .to_string();
        assert!(known_err.contains("os error 13"), "{known_err}");
        let expected_home_errno = if case == "untraversable-temp" {
            "os error 13"
        } else {
            "os error 2"
        };
        let grants =
            ibex2::grant::GrantSet::parse("fs.read home:/work\nfs.write home:/work").unwrap();
        let write_err = ibex2::stdlib::fs::run(
            &grants,
            None,
            ibex2::stdlib::fs::FsOp::WriteFile,
            "home:/work/x",
            None,
            Some(b"x"),
        )
        .unwrap_err()
        .to_string();
        assert!(
            write_err.contains(expected_home_errno) && !write_err.contains("unsupported:"),
            "{write_err}"
        );
        let read_err = ibex2::stdlib::fs::run(
            &grants,
            None,
            ibex2::stdlib::fs::FsOp::ReadFile,
            "home:/work/x",
            None,
            None,
        )
        .unwrap_err()
        .to_string();
        assert!(
            read_err.contains(expected_home_errno) && !read_err.contains("unsupported:"),
            "{read_err}"
        );
        let open_err = ibex2::stdlib::fs::open_read(&grants, None, "home:/work/x")
            .unwrap_err()
            .to_string();
        assert!(
            open_err.contains(expected_home_errno) && !open_err.contains("unsupported:"),
            "{open_err}"
        );
        // execPath("path:sh") must compare fs.write grants against the candidate path
        // instead of rejecting the shell due to the scratch-home creation error.
        let (wake, woke) = std::sync::mpsc::channel();
        let proc_core = crate::Core::start(
            None,
            "process.spawn path:sh\nfs.write home:/work\nfs.write screenshots:/",
            Box::new(move || {
                let _ = wake.send(());
            }),
        );
        proc_core.allow_processes();
        let ask = serde_json::json!({ "kind": "execPath", "program": "path:sh" });
        let mut request =
            exact_runner::Request::process(ask.to_string().into_bytes(), false, 1 << 20);
        request.reach.origin = exact_runner::CallOrigin::App;
        proc_core
            .run(
                exact_runner::RequestOut {
                    completion: None,
                    class: exact_runner::RequestClass::Ordered,
                    ticket: 1,
                    target: "server".into(),
                    request,
                    forced: false,
                },
                None,
            )
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let outcome = loop {
            proc_core.begin_pump();
            if let Some((_, outcome, _)) = proc_core.drain().pop() {
                break outcome;
            }
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(!left.is_zero(), "execPath timed out");
            let _ = woke.recv_timeout(left);
        };
        let exact_runner::Outcome::Response(response) = outcome else {
            panic!("execPath failed: {outcome:?}");
        };
        let resolved: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
        assert!(
            resolved["path"]
                .as_str()
                .is_some_and(|p| p.starts_with('/')),
            "expected resolved shell path, got {resolved}"
        );
        drop(proc_core);
    }
    #[cfg(windows)]
    {
        assert!(ibex2::stdlib::fs::resolve_known_folder("screenshots:/").is_err());
    }
    drop(core);
    0
}

#[cfg(target_os = "linux")]
fn build_near_path_max_dir(base: &Path) -> PathBuf {
    const PATH_MAX_LEN: usize = 4096;
    let target_len = PATH_MAX_LEN - 11;
    let mut dir = base.to_owned();
    assert!(dir.as_os_str().len() + 2 <= target_len);
    while dir.as_os_str().len() < target_len {
        let remaining = target_len - dir.as_os_str().len();
        let seg_len = if remaining <= 201 {
            remaining - 1
        } else if remaining == 202 {
            199
        } else {
            200
        };
        dir = dir.join("d".repeat(seg_len));
        fs::create_dir(&dir).unwrap();
    }
    assert_eq!(dir.as_os_str().len(), target_len);
    dir
}

#[cfg(target_os = "linux")]
fn run_near_path_max_temp(base: &Path) -> i32 {
    use std::sync::mpsc::channel;
    let (wake, woke) = channel();
    let core = crate::Core::start(
        None,
        "process.spawn path:sh",
        Box::new(move || {
            let _ = wake.send(());
        }),
    );
    core.allow_processes();
    let call = serde_json::json!({
        "kind": "execFile",
        "program": "path:sh",
        "args": ["-c", "printf ok > ran.txt"],
        "encoding": "utf8",
    });
    let mut request = exact_runner::Request::process(call.to_string().into_bytes(), false, 1 << 20);
    request.reach.origin = exact_runner::CallOrigin::App;
    core.run(
        exact_runner::RequestOut {
            completion: None,
            class: exact_runner::RequestClass::Ordered,
            ticket: 1,
            target: "server".into(),
            request,
            forced: false,
        },
        None,
    )
    .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let outcome = loop {
        core.begin_pump();
        if let Some((_, outcome, _)) = core.drain().pop() {
            break outcome;
        }
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        assert!(!left.is_zero(), "execFile timed out");
        let _ = woke.recv_timeout(left);
    };
    let exact_runner::Outcome::Response(response) = outcome else {
        panic!("execFile failed: {outcome:?}");
    };
    let reply: serde_json::Value = serde_json::from_slice(&response.body).unwrap();
    assert_eq!(reply["code"], 0, "{reply}");
    let home = drive_home(&core);
    assert_eq!(home.parent(), Some(base.join("p").as_path()));
    assert_eq!(fs::read(home.join("ran.txt")).unwrap(), b"ok");
    let home_name = home.file_name().unwrap().to_str().unwrap();
    fs::write(base.join("home-name"), home_name).unwrap();
    0
}

fn run_drive(case: &std::ffi::OsStr, base: &Path) -> i32 {
    let temp = base.join("temp");
    if case == "uncreatable-temp" || case == "untraversable-temp" {
        return run_uncreatable_temp(case, &temp, base);
    }
    #[cfg(target_os = "linux")]
    if case == "near-path-max-temp" {
        return run_near_path_max_temp(base);
    }
    let old_name = format!("exact-agent-home-{}", std::process::id());
    let old = temp.join(&old_name);
    let previous = old.join(SCREENSHOT);
    fs::create_dir_all(previous.parent().unwrap()).unwrap();
    fs::write(previous, b"previous drive").unwrap();
    fs::write(base.join("old-name"), &old_name).unwrap();
    let core = drive_core(&temp);
    // On Unix, keep short TMPDIR symlink aliases unexpanded so fixtures under
    // a near-PATH_MAX target do not fail with ENAMETOOLONG.
    #[cfg(windows)]
    let home = drive_home(&core).canonicalize().unwrap();
    #[cfg(not(windows))]
    let home = drive_home(&core);
    if case == "supplied" {
        assert_eq!(home, base.join("supplied"));
    } else {
        assert_eq!(home.parent(), Some(temp.as_path()));
        assert_ne!(home, old);
        let home_name = home.file_name().unwrap().to_str().unwrap();
        fs::write(base.join("home-name"), home_name).unwrap();
        let file = home.join(SCREENSHOT);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        use std::io::Write;
        fs::File::create_new(&file)
            .unwrap()
            .write_all(b"current drive")
            .unwrap();
        #[cfg(windows)]
        if case == "readonly" {
            let file = readonly_file(&home);
            fs::write(&file, b"read-only fixture").unwrap();
            let mut permissions = file.metadata().unwrap().permissions();
            permissions.set_readonly(true);
            fs::set_permissions(file, permissions).unwrap();
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let held = (case == "cleanup-blocked").then(|| {
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(home.join(SCREENSHOT))
                .unwrap()
        });
        let replacement = drive_core(&temp);
        drop(core);
        assert_eq!(drive_home(&replacement).canonicalize().unwrap(), home);
        drop(replacement);
        drop(held);
        if case != "supplied" {
            assert!(ibex2::stdlib::fs::resolve_known_folder("screenshots:/").is_err());
        }
    }
    #[cfg(unix)]
    if case == "already-removed" {
        fs::remove_dir_all(&home).unwrap();
    } else if case == "cleanup-blocked" {
        set_temp_mode(&temp, 0o555);
    }
    if case == "failed" || case == "cleanup-blocked" {
        23
    } else {
        0
    }
}

#[test]
fn scratch_home_is_fresh_and_removed_at_exit() {
    const CASE: &str = "EXACT_SCRATCH_HOME_TEST";
    if let Some(case) = std::env::var_os(CASE) {
        let base = PathBuf::from(std::env::var_os("EXACT_SCRATCH_HOME_FIXTURE").unwrap());
        std::process::exit(run_drive(&case, &base));
    }

    let cases: &[(&str, i32)] = &[
        ("normal", 0),
        ("failed", 23),
        ("supplied", 0),
        #[cfg(unix)]
        ("already-removed", 0),
        ("cleanup-blocked", 23),
        ("uncreatable-temp", 0),
        #[cfg(unix)]
        ("untraversable-temp", 0),
        #[cfg(target_os = "linux")]
        ("near-path-max-temp", 0),
        #[cfg(windows)]
        ("readonly", 0),
    ];
    for &(case, expected) in cases {
        let base = TestDir::new();
        #[cfg(windows)]
        let fixture = base.0.canonicalize().unwrap();
        #[cfg(not(windows))]
        let fixture = base.0.clone();
        let temp = fixture.join("temp");
        #[cfg(target_os = "linux")]
        let mut near_max_deep = None;
        let child_temp = if case == "uncreatable-temp" || case == "untraversable-temp" {
            #[cfg(unix)]
            {
                let mode = if case == "untraversable-temp" {
                    0o000
                } else {
                    0o555
                };
                fs::create_dir(&temp).unwrap();
                set_temp_mode(&temp, mode);
                let probe = fs::create_dir(temp.join("probe"));
                match probe {
                    Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
                    Ok(()) => {
                        set_temp_mode(&temp, 0o755);
                        eprintln!(
                            "skipping {case} because this user can write a restricted directory"
                        );
                        continue;
                    }
                }
            }
            #[cfg(windows)]
            fs::write(&temp, b"not a directory").unwrap();
            temp.clone()
        } else if case == "near-path-max-temp" {
            #[cfg(target_os = "linux")]
            {
                let deep = build_near_path_max_dir(&fixture);
                let temp_link = fixture.join("p");
                std::os::unix::fs::symlink(&deep, &temp_link).unwrap();
                near_max_deep = Some(deep);
                temp_link
            }
            #[cfg(not(target_os = "linux"))]
            unreachable!("near-path-max-temp runs only on Linux")
        } else {
            fs::create_dir(&temp).unwrap();
            temp.clone()
        };
        #[cfg(unix)]
        if case == "cleanup-blocked" {
            set_temp_mode(&temp, 0o555);
            let probe = fs::create_dir(temp.join("probe"));
            set_temp_mode(&temp, 0o755);
            match probe {
                Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied),
                Ok(()) => {
                    eprintln!("skipping cleanup refusal because this user can write a read-only directory");
                    continue;
                }
            }
        }
        #[cfg(windows)]
        let expect_cleanup_error =
            case == "cleanup-blocked" || (case == "readonly" && !volume_deletes_readonly(&temp));
        #[cfg(not(windows))]
        let expect_cleanup_error = false;
        let expect_leftover = case == "cleanup-blocked" || expect_cleanup_error;
        let supplied = fixture.join("supplied");
        fs::create_dir(&supplied).unwrap();
        fs::write(supplied.join("caller.txt"), b"caller").unwrap();
        let mut drive = Command::new(std::env::current_exe().unwrap());
        drive
            .args([
                "--exact",
                "scratch_home::tests::scratch_home_is_fresh_and_removed_at_exit",
                "--nocapture",
            ])
            .env(CASE, case)
            .env("EXACT_SCRATCH_HOME_FIXTURE", &fixture)
            .env("EXACT_AGENT", "1")
            .env_remove("EXACT_AGENT_HOME")
            .env_remove("EXACT_AGENT_PROCESS")
            .env_remove("EXACT_AGENT_LOGIN_ENV")
            .env("TMPDIR", &child_temp);
        #[cfg(unix)]
        if case == "uncreatable-temp" || case == "untraversable-temp" {
            drive
                .env("EXACT_AGENT_PROCESS", "path:sh=real")
                .env("EXACT_AGENT_LOGIN_ENV", "PATH=/bin:/usr/bin");
        }
        #[cfg(target_os = "linux")]
        if case == "near-path-max-temp" {
            drive
                .env("EXACT_AGENT_PROCESS", "path:sh=real")
                .env("EXACT_AGENT_LOGIN_ENV", "PATH=/bin:/usr/bin");
        }
        if case == "supplied" {
            drive.env("EXACT_AGENT_HOME", &supplied);
        }
        let output = drive.output().unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(expected), "{case}: {stderr}");
        let mut errors = stderr
            .lines()
            .filter(|line| line.starts_with("exact: cannot remove agent scratch home "));
        if case == "uncreatable-temp" || case == "untraversable-temp" {
            assert_eq!(errors.next(), None, "{case}: {stderr}");
            #[cfg(windows)]
            assert_eq!(fs::read(&temp).unwrap(), b"not a directory");
            continue;
        }
        if case == "supplied" {
            assert_eq!(errors.next(), None, "{case}: {stderr}");
            assert_eq!(fs::read(supplied.join("caller.txt")).unwrap(), b"caller");
        } else {
            let home_name = fs::read_to_string(base.0.join("home-name")).unwrap();
            let home = child_temp.join(&home_name);
            if expect_cleanup_error {
                let prefix = format!("exact: cannot remove agent scratch home {home:?}: ");
                let error = errors.next().unwrap();
                assert!(!error.strip_prefix(&prefix).unwrap().is_empty());
            }
            assert_eq!(errors.next(), None, "{case}: {stderr}");
            #[cfg(target_os = "linux")]
            if case == "near-path-max-temp" {
                assert_missing(&home);
                assert!(fs::read_dir(near_max_deep.unwrap())
                    .unwrap()
                    .next()
                    .is_none());
                continue;
            }
            if expect_leftover {
                #[cfg(unix)]
                set_temp_mode(&temp, 0o755);
                assert_not_reentered(&temp, &home);
            } else {
                assert_missing(&home);
            }
        }
        let old_name = fs::read_to_string(base.0.join("old-name")).unwrap();
        assert_eq!(
            fs::read(temp.join(old_name).join(SCREENSHOT)).unwrap(),
            b"previous drive"
        );
    }
}

#[test]
fn scratch_home_retries_collisions_for_the_same_pid() {
    let base = TestDir::new();
    let pid = 1_234_567;
    let existing = base.0.join(format!("eh-{pid}-0000000000000"));
    fs::create_dir(&existing).unwrap();
    let screenshot = existing.join("Screenshot.png");
    fs::write(&screenshot, b"previous drive").unwrap();

    let mut first_nonces = [0, 1].into_iter();
    let first = create_in(&base.0, pid, || Ok(first_nonces.next().unwrap()))
        .unwrap()
        .path;
    assert!(fs::read_dir(&first).unwrap().next().is_none());
    fs::write(first.join("Screenshot.png"), b"first drive").unwrap();

    let mut second_nonces = [1, 2].into_iter();
    let second = create_in(&base.0, pid, || Ok(second_nonces.next().unwrap()))
        .unwrap()
        .path;
    assert_ne!(first, second);
    assert!(fs::read_dir(&second).unwrap().next().is_none());

    let mut attempts = 0;
    let (failure, uncreated) = create_in(&base.0, pid, || {
        attempts += 1;
        Ok(0)
    })
    .unwrap_err();
    assert_eq!(failure.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(uncreated, None);
    assert_eq!(attempts, CREATE_ATTEMPTS);
    assert_eq!(fs::read(screenshot).unwrap(), b"previous drive");
    assert_eq!(
        fs::read(first.join("Screenshot.png")).unwrap(),
        b"first drive"
    );

    // Missing temporary parent directories are created before the leaf home.
    let nested = base.0.join("missing/temp");
    let created = create_in(&nested, pid, || Ok(3)).unwrap().path;
    #[cfg(unix)]
    assert_eq!(created.parent(), Some(nested.as_path()));
    #[cfg(windows)]
    assert_eq!(
        created.parent(),
        Some(nested.canonicalize().unwrap().as_path())
    );
    assert_eq!(
        created.canonicalize().unwrap().parent(),
        Some(nested.canonicalize().unwrap().as_path())
    );
    assert!(created.is_dir());

    let blocked = base.0.join("not-a-dir");
    fs::write(&blocked, b"file").unwrap();
    let (_, blocked_uncreated) = create_in(&blocked, pid, || Ok(4)).unwrap_err();
    #[cfg(unix)]
    assert_eq!(
        blocked_uncreated,
        Some(blocked.join(format!("eh-{pid}-0000000000004")))
    );
    #[cfg(windows)]
    assert_eq!(blocked_uncreated, None);
}

#[cfg(windows)]
#[test]
fn scratch_home_cleanup_uses_resolved_temp_parent() {
    let base = TestDir::new();
    let target_a = base.0.join("target-a");
    let target_b = base.0.join("target-b");
    fs::create_dir(&target_a).unwrap();
    fs::create_dir(&target_b).unwrap();
    let link = base.0.join("temp-junction");
    let mklink = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(&target_a)
        .output()
        .unwrap();
    if mklink.status.success() {
        let home = super::ScratchHome::new(&link).unwrap();
        let home_path = home.path().to_owned();
        let canonical_a = target_a.canonicalize().unwrap();
        assert_eq!(home_path.parent(), Some(canonical_a.as_path()));
        let leaf = home_path.file_name().unwrap().to_owned();
        let decoy = target_b.join(&leaf).join("decoy.txt");
        fs::create_dir_all(decoy.parent().unwrap()).unwrap();
        fs::write(&decoy, b"decoy").unwrap();
        fs::remove_dir(&link).unwrap();
        let retarget = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(&target_b)
            .output()
            .unwrap();
        assert!(retarget.status.success(), "{retarget:?}");
        drop(home);
        assert_missing(&home_path);
        assert_eq!(fs::read(&decoy).unwrap(), b"decoy");
    } else {
        let home = super::ScratchHome::new(&target_a).unwrap();
        let home_path = home.path().to_owned();
        assert_eq!(
            home_path.parent(),
            Some(target_a.canonicalize().unwrap().as_path())
        );
        drop(home);
        assert_missing(&home_path);
    }
}

#[cfg(unix)]
#[test]
fn scratch_home_leaves_room_for_a_unix_socket() {
    struct TempLink(PathBuf);
    impl Drop for TempLink {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    let uuid = ibex2::stdlib::crypto::random_uuid().unwrap();
    let temp = Path::new("/tmp").canonicalize().unwrap();
    let padding = 66 - temp.as_os_str().len() - uuid.len() - 2;
    let parent = TestDir::create(temp.join(format!("{uuid}-{}", "x".repeat(padding))));
    assert_eq!(parent.0.as_os_str().len(), 66);
    let pid = 1_234_567;
    let home = create_in(&parent.0, pid, || Ok(u64::MAX)).unwrap().path;
    assert!(home.file_name().unwrap().len() <= format!("exact-agent-home-{pid}").len());
    let socket = home.join("agent.sock");
    assert!(socket.as_os_str().len() <= 103);
    let _listener = std::os::unix::net::UnixListener::bind(socket).unwrap();

    // A short symlink alias to a long real directory keeps its short prefix
    // so socket binding stays within `sun_path`.
    let deep = parent.0.join("a".repeat(60));
    fs::create_dir(&deep).unwrap();
    let alias_padding = 63 - temp.as_os_str().len() - uuid.len() - 2;
    let alias = TempLink(temp.join(format!("{uuid}-{}", "y".repeat(alias_padding))));
    assert_eq!(alias.0.as_os_str().len(), 63);
    std::os::unix::fs::symlink(&deep, &alias.0).unwrap();
    let aliased_home = create_in(&alias.0, pid, || Ok(u64::MAX)).unwrap().path;
    assert_eq!(aliased_home.parent(), Some(alias.0.as_path()));
    let aliased_canonical = aliased_home.canonicalize().unwrap();
    assert_eq!(
        aliased_canonical.parent(),
        Some(deep.canonicalize().unwrap().as_path())
    );
    let aliased_socket = aliased_home.join("agent.sock");
    assert!(aliased_socket.as_os_str().len() <= 103);
    assert!(aliased_canonical.join("agent.sock").as_os_str().len() > 108);
    let _aliased_listener = std::os::unix::net::UnixListener::bind(aliased_socket).unwrap();
    fs::remove_dir_all(&aliased_home).unwrap();
    assert_missing(&aliased_canonical);

    // On Linux, a short symlink alias to a directory near PATH_MAX creates and
    // removes the leaf through the alias without passing the expanded pathname.
    // Darwin expands symlink targets plus remaining path components inside one
    // MAXPATHLEN buffer, so the short-alias socket check above covers macOS.
    #[cfg(target_os = "linux")]
    {
        const PATH_MAX_LEN: usize = 4096;
        let near_max = build_near_path_max_dir(&parent.0);
        let near_max_alias = TempLink(temp.join(format!("{uuid}-z")));
        std::os::unix::fs::symlink(&near_max, &near_max_alias.0).unwrap();
        let near_max_home = create_in(&near_max_alias.0, pid, || Ok(u64::MAX))
            .unwrap()
            .path;
        assert_eq!(near_max_home.parent(), Some(near_max_alias.0.as_path()));
        let near_max_leaf = near_max_home.file_name().unwrap().to_owned();
        assert!(
            near_max.join(&near_max_leaf).as_os_str().len() > PATH_MAX_LEN,
            "expanded path must exceed PATH_MAX"
        );
        assert!(near_max_home.is_dir());
        let near_max_socket = near_max_home.join("agent.sock");
        assert!(near_max_socket.as_os_str().len() <= 103);
        let near_max_listener = std::os::unix::net::UnixListener::bind(&near_max_socket).unwrap();
        drop(near_max_listener);
        let nested_file = near_max_home.join("sub/file.txt");
        fs::create_dir(nested_file.parent().unwrap()).unwrap();
        fs::write(&nested_file, b"ok").unwrap();
        let outside = parent.0.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, near_max_home.join("escape")).unwrap();

        fs::remove_dir_all(&near_max_home).unwrap();
        assert!(fs::read_dir(&near_max).unwrap().next().is_none());
        assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");
    }
}

#[test]
fn scratch_home_removal_skips_renamed_and_replaced_directory() {
    let base = TestDir::new();
    let pid = 424_242;
    let created = create_in(&base.0, pid, || Ok(0xabc)).unwrap();
    assert!(created.id.is_some());

    // Without recorded identity ownership cannot be proved, so removal is skipped.
    let sentinel = created.path.join("sentinel.txt");
    fs::write(&sentinel, b"mine").unwrap();
    remove_owned(&created.path, None).unwrap();
    assert_eq!(fs::read(&sentinel).unwrap(), b"mine");

    // Rename the real home aside and create a replacement directory at its old path.
    let moved = base.0.join("moved-away");
    fs::rename(&created.path, &moved).unwrap();
    fs::create_dir(&created.path).unwrap();
    let replacement = created.path.join("keep.txt");
    fs::write(&replacement, b"replacement").unwrap();

    remove_owned(&created.path, created.id).unwrap();
    assert_eq!(fs::read(&replacement).unwrap(), b"replacement");
    assert_eq!(fs::read(moved.join("sentinel.txt")).unwrap(), b"mine");

    // Removing the genuine directory with its matching identity succeeds.
    remove_owned(&moved, created.id).unwrap();
    assert_missing(&moved);
}

#[test]
fn stale_scratch_home_sweep_removes_only_dead_homes_within_bound() {
    let base = TestDir::new();
    let current_pid = 100;
    let live_pid = 200;
    let dead_pid = 300;

    let mine = create_in(&base.0, current_pid, || Ok(1)).unwrap().path;
    let live = create_in(&base.0, live_pid, || Ok(2)).unwrap().path;
    let unrelated = base.0.join("eh-t-keep");
    fs::create_dir(&unrelated).unwrap();
    let legacy = base.0.join(format!("exact-agent-home-{dead_pid}"));
    fs::create_dir(&legacy).unwrap();
    let plain_file = base.0.join(format!("eh-{dead_pid}-00000000000ff"));
    fs::write(&plain_file, b"not a dir").unwrap();

    #[cfg(unix)]
    let (link_target, link_entry) = {
        let target = base.0.join("link-target");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("precious.txt"), b"keep").unwrap();
        let link = base.0.join(format!("eh-{dead_pid}-00000000000fe"));
        std::os::unix::fs::symlink(&target, &link).unwrap();
        (target, link)
    };

    let total_dead = SWEEP_REMOVE_LIMIT + 4;
    let mut dead_homes = Vec::new();
    for i in 0..total_dead {
        let dir = create_in(&base.0, dead_pid, || Ok(0x10 + i as u64))
            .unwrap()
            .path;
        fs::write(dir.join("stale.txt"), b"old").unwrap();
        dead_homes.push(dir);
    }

    let first_removed = sweep_stale_in(&base.0, current_pid, |pid| pid == live_pid);
    assert_eq!(first_removed, SWEEP_REMOVE_LIMIT);
    assert!(mine.is_dir());
    assert!(live.is_dir());
    assert!(unrelated.is_dir());
    assert!(legacy.is_dir());
    assert_eq!(fs::read(&plain_file).unwrap(), b"not a dir");
    #[cfg(unix)]
    {
        assert!(link_entry
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(fs::read(link_target.join("precious.txt")).unwrap(), b"keep");
    }

    let remaining_removed = sweep_stale_in(&base.0, current_pid, |pid| pid == live_pid);
    assert_eq!(remaining_removed, total_dead - SWEEP_REMOVE_LIMIT);
    for dir in &dead_homes {
        assert_missing(dir);
    }
}
