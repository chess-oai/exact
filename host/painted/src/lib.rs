//! The painted host: what Linux, Windows and Android's reader share.
//!
//! @ref LLP 1015 (Linux host v1, where it began)
//! @ref LLP 1001 §5–6 (layout is a host call; text measurement is injected)
//! @ref LLP 1002 D2, §4 (every host but the web runs `exact-motion`)
//!
//! The host that paints. The runner and kernel run natively; after every
//! commit the host lays the tree out with the kernel's own layout (Taffy,
//! measuring text with Parley), seeks the motion engine to the app's clock,
//! and the painter draws the kernel tree itself — vello on the GPU,
//! tiny-skia on the CPU where there is none — **the kernel is the display
//! list**: no batch, no mirror, no view tree of the platform's. Which of a
//! platform's views it takes where it has some is decided per platform
//! (LLP 1115.004 for Windows, LLP 1115.001 for Android). The pixels go to a
//! platform's host (`exact-linux`'s display, `exact-windows`' window, the
//! Android reader in `canvas`), or into a buffer with no display at all,
//! which is how the host is tested: the agent API (LLP 1012) over stdio, a
//! screenshot, a smoke run — on a fleet Linux box with no GPU, or on macOS
//! in the seconds-loop. Pure Rust end to end; no system library is linked.
//!
//! - [`text`] — Parley: one paragraph cache answers measure and paint.
//! - [`paint`] — the painter: one walk of the tree, every box recorded,
//!   emitted to a backend.
//! - [`gpu`] — the vello backend, the main one: wgpu, a texture, a readback.
//! - [`raster`] — the tiny-skia backend: the fallback with no adapter, the
//!   pixel oracle.
//! - [`host`] — the runner wrapped: commits → layout → motion.
//! - [`image`] — sources under the asset root, PNG decoded off-thread.
//! - [`presenter`] — scroll, focus, hit-testing, the host-side operations.
//! - [`hatches`] — access hatches: an app's own code at its nodes' boxes,
//!   their overlays and the input that lands there (LLP 1075.003.000.001).
//! - [`agent`] — the agent API on stdio (`Agent.swift`'s twin).
//! - [`executor`] — `ibex2::host` on a worker thread for a request that
//!   leaves the process (LLP 1016 D2), its wake a socketpair the loop polls.
//! - [`delivery`] — the optional app-supplied delivery adapter boundary
//!   (LLP 1030 D4); no updater is linked by the host.
//! - [`journal`] — the event journal launch parts subscribe to: startup,
//!   custom events, errors.
//! - [`launch_marks`] — startup timestamps for the display path.
//! - [`app`] — the environment read once, the boot and the headless run.

#![deny(unsafe_code)]
#![deny(missing_docs)]

pub mod agent;
#[cfg(target_os = "android")]
pub mod android;
#[cfg(target_os = "android")]
pub mod android_hint;
pub mod app;
mod build_channel;
#[cfg(any(target_os = "android", test))]
pub mod canvas;
mod canvas2d;
#[cfg(windows)]
pub mod com;
pub mod content_region;
pub mod delivery;
pub mod desktop;
pub mod drag_formats;
pub mod screen_capture;
// The packages' own Rust names this crate so; `desktop_tests.rs` compiles it here.
#[cfg(test)]
extern crate self as exact_painted;
mod doc_watch;
pub mod executor;
pub mod fetch;
pub mod fields;
mod file;
mod forma;
// Android's reader and the desktop display loops record frames; each leaves the other's readers unused
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
mod frame_health;
pub mod frames;
pub mod gamepad;
pub mod gpu;
pub mod hatches;
pub mod host;
pub mod image;
pub mod ink;
pub mod journal;
mod kept;
pub mod keys;
pub mod launch_marks;
mod media_session;
pub mod navigation;
pub mod package;
pub mod pads;
pub mod paint;
pub mod picker;
mod placement;
// The Linux desktop portal; Windows uses its window's common item dialogs.
#[cfg_attr(any(not(unix), target_os = "android"), allow(dead_code))]
mod portal;
/// The document portal's file transfer, across a Flatpak sandbox's edge.
#[cfg(target_os = "linux")]
pub use portal::transfer as file_transfer;
pub mod presence_secrets;
pub mod presenter;
pub mod raster;
mod safe_area;
mod scroll_anchor;
mod snap_changes;
pub mod snapshot;
mod sound;
mod surface_haptics;
mod surfaces;
pub mod teardown;
pub mod text;
#[cfg(any(target_os = "android", all(test, unix)))]
pub mod transfer;
#[cfg(any(target_os = "android", test))]
#[path = "canvas/travel.rs"]
mod travel;
mod wake;
#[cfg(target_os = "linux")]
pub mod web_engine;
pub mod window_title;
mod zone;

#[cfg(test)]
mod box_transform_tests;
#[cfg(test)]
mod install_id_tests;

#[cfg(test)]
thread_local! {
    static TEST_PACKAGE_INSTALL_ID: std::cell::RefCell<Option<Option<String>>> =
        const { std::cell::RefCell::new(None) };
}

/// The installed Android package identity read from `EXACT_PACKAGE`, which the
/// Android reader sets from `Context.packageName` before booting Rust
/// (LLP 1211.001 D1). Returns `None` on non-Android targets so Linux, macOS,
/// and Windows hosts fall back to the baked `app.id`.
pub fn package_install_id() -> Option<String> {
    #[cfg(test)]
    if let Some(overridden) = TEST_PACKAGE_INSTALL_ID.with(|cell| cell.borrow().clone()) {
        return overridden;
    }
    #[cfg(target_os = "android")]
    {
        std::env::var("EXACT_PACKAGE")
            .ok()
            .filter(|s| !s.is_empty())
    }
    #[cfg(not(target_os = "android"))]
    {
        None
    }
}

/// The host storage, keystore, and breadcrumb identity for a session whose
/// baked product identity is `app_id`: empty stays empty, otherwise Android's
/// [`package_install_id`] overrides `app_id`.
pub(crate) fn install_id(app_id: &str) -> String {
    if app_id.is_empty() {
        return String::new();
    }
    package_install_id().unwrap_or_else(|| app_id.to_owned())
}

/// Parse `compat.json` as a literal [`serde_json::Value`] without interpreting
/// `$serde_json::private::RawValue` as serde_json's raw-value sentinel (#3024).
pub fn compat_json(compat: &str) -> Result<serde_json::Value, serde_json::Error> {
    use serde::de::{self, DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
    use serde_json::{Map, Number, Value};

    #[derive(Clone, Copy)]
    struct Literal(usize);

    impl<'de> DeserializeSeed<'de> for Literal {
        type Value = Value;
        fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
            deserializer.deserialize_any(self)
        }
    }

    impl<'de> Visitor<'de> for Literal {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("any JSON value")
        }
        fn visit_bool<E: de::Error>(self, value: bool) -> Result<Value, E> {
            Ok(Value::Bool(value))
        }
        fn visit_i64<E: de::Error>(self, value: i64) -> Result<Value, E> {
            Ok(Value::Number(value.into()))
        }
        fn visit_u64<E: de::Error>(self, value: u64) -> Result<Value, E> {
            Ok(Value::Number(value.into()))
        }
        fn visit_f64<E: de::Error>(self, value: f64) -> Result<Value, E> {
            Ok(Number::from_f64(value).map_or(Value::Null, Value::Number))
        }
        fn visit_str<E: de::Error>(self, value: &str) -> Result<Value, E> {
            Ok(Value::String(value.to_owned()))
        }
        fn visit_unit<E: de::Error>(self) -> Result<Value, E> {
            Ok(Value::Null)
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Value, A::Error> {
            let mut items = Vec::new();
            for _ in 0..=self.0 {
                let Some(item) = seq.next_element_seed(self)? else {
                    return Ok(Value::Array(items));
                };
                items.push(item);
            }
            Err(de::Error::custom(
                "a container has more members than its document has bytes",
            ))
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Value, A::Error> {
            let mut object = Map::new();
            for _ in 0..=self.0 {
                let Some(name) = map.next_key::<String>()? else {
                    return Ok(Value::Object(object));
                };
                if object.contains_key(&name) {
                    return Err(de::Error::custom(format_args!(
                        "the member name {name:?} repeats"
                    )));
                }
                object.insert(name, map.next_value_seed(self)?);
            }
            Err(de::Error::custom(
                "a container has more members than its document has bytes",
            ))
        }
    }

    let bytes = compat.as_bytes();
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let value = Literal(bytes.len()).deserialize(&mut deserializer)?;
    deserializer.end()?;
    Ok(value)
}

#[cfg(test)]
pub(crate) fn with_package_install_id<R>(id: Option<&str>, f: impl FnOnce() -> R) -> R {
    struct Reset(Option<Option<String>>);
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_PACKAGE_INSTALL_ID.with(|cell| *cell.borrow_mut() = self.0.take());
        }
    }
    let previous = TEST_PACKAGE_INSTALL_ID.with(|cell| cell.replace(Some(id.map(str::to_owned))));
    let _reset = Reset(previous);
    f()
}

/// Install the window event-loop wake for native work, images and text results.
/// Removing it at shutdown releases the event loop without stopping shared workers.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn set_event_waker(waker: Option<std::sync::Arc<dyn Fn() + Send + Sync>>) {
    wake::install(waker);
}

pub use app::Composed;
/// A dropped file a Flatpak sandbox's host checked off the interface's
/// thread, its folder held (LLP 1094.001 D8).
#[cfg(target_os = "linux")]
pub use exact_data::documents::Checked;
pub use exact_runner::{fold_accents_bounded, AccentFold, OWNER_STACK_BYTES};
pub use hatches::Hatches;
pub use host::{Host, HostError};
pub use presenter::{Dropped, Presenter};

/// Run `f` inside an atrace section on Android (Perfetto shows it on this
/// thread); elsewhere just `f`.
#[inline]
pub(crate) fn traced<T>(_name: &'static core::ffi::CStr, f: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "android")]
    return android::trace(_name, f);
    #[cfg(target_os = "macos")]
    let _trace = exact_ink::device::apple::Trace::new(_name);
    #[cfg(not(target_os = "android"))]
    f()
}

pub(crate) const PLATFORM: exact_runner::page::Platform = if cfg!(target_os = "android") {
    exact_runner::page::Platform::Android
} else if cfg!(target_os = "windows") {
    exact_runner::page::Platform::Windows
} else {
    // The headless Linux host can also run on macOS.
    exact_runner::page::Platform::Linux
};

/// The painted host's runner links for `plan`, refusing a plan that calls
/// `foldAccents` when this presenter did not link `fold_accents`.
pub(crate) fn runner_links(
    plan: &exact_plan::Plan,
    fold_accents: Option<exact_runner::AccentFold>,
) -> Result<exact_runner::RunnerLinks, HostError> {
    if fold_accents.is_none() && exact_runner::uses(plan).has(exact_runner::Capability::FoldAccents)
    {
        return Err(HostError::Unlinked("fold_accents".into()));
    }
    Ok(exact_runner::RunnerLinks {
        fold_accents,
        ..exact_runner::RunnerLinks::NATIVE
    })
}

/// A Contract source compiled and encoded once per test binary: the tests boot fresh presenters
/// from a few constant sources many times, and a compile depends on nothing but its source.
#[cfg(test)]
pub(crate) fn test_plan(source: &str) -> Vec<u8> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static PLANS: OnceLock<Mutex<HashMap<String, Vec<u8>>>> = OnceLock::new();
    let plans = PLANS.get_or_init(Default::default);
    if let Some(plan) = plans.lock().unwrap_or_else(|e| e.into_inner()).get(source) {
        return plan.clone();
    }
    // Compiled outside the lock, so one test's compile never waits on another's. Shelf's at its own
    // path, where its app.json is read.
    let plan = if source == include_str!("../../../apps/shelf/app.contract") {
        let shelf = concat!(env!("CARGO_MANIFEST_DIR"), "/../../apps/shelf/app.contract");
        contract::compile_path_source(std::path::Path::new(shelf), source)
            .unwrap()
            .encode()
    } else {
        test_compile(source)
    };
    plans
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(source.to_owned(), plan.clone());
    plan
}

/// A source with no path can't resolve a `use`, so one that uses this checkout's
/// packages (Shelf's `use … from "@exact/…"`) is compiled as an app of its own: a
/// temporary directory holding just the source and a `package.json` depending on each
/// package it names, each linked under `node_modules/@exact` as an install places it.
#[cfg(test)]
fn test_compile(source: &str) -> Vec<u8> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let packages: Vec<&str> = source
        .lines()
        .filter(|l| l.starts_with("use "))
        .filter_map(|l| l.split("from \"@exact/").nth(1)?.split('"').next())
        .collect();
    if packages.is_empty() {
        return contract::compile(source).unwrap().encode();
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("exact-painted-plan-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let scope = dir.join("node_modules/@exact");
    std::fs::create_dir_all(&scope).unwrap();
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages");
    let dependencies: Vec<String> = packages
        .iter()
        .map(|n| format!("\"@exact/{n}\": \"*\""))
        .collect();
    let manifest = format!("{{\"dependencies\": {{{}}}}}", dependencies.join(", "));
    std::fs::write(dir.join("package.json"), manifest).unwrap();
    for name in packages {
        let to = checkout.join(name).canonicalize().unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, scope.join(name)).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(to, scope.join(name)).unwrap();
    }
    let path = dir.join("app.contract");
    std::fs::write(&path, source).unwrap();
    let plan = contract::compile_path(&path);
    let _ = std::fs::remove_dir_all(&dir);
    plan.unwrap().encode()
}

/// What a test that needs a GPU device opened: the device, a backend on it or a presenter
/// booted with one. `None` on a machine with no adapter, where the test skips what needs
/// the device; under `EXACT_REQUIRED=1`, which the hourly lane sets, that fails with the
/// adapter's error instead. Any other failure to open fails everywhere.
#[cfg(test)]
pub(crate) fn test_device<T, E: std::fmt::Display>(opened: Result<T, E>) -> Option<T> {
    let error = match opened {
        Ok(device) => return Some(device),
        Err(error) => error.to_string(),
    };
    // A presenter's refusal is its painter's, wrapped: `Painter("no GPU: no adapter: …")`.
    let reason = error.strip_prefix("Painter(\"").unwrap_or(&error);
    let reason = reason.strip_prefix("no GPU: ").unwrap_or(reason);
    let skipped =
        reason.starts_with("no adapter: ") && std::env::var("EXACT_REQUIRED").as_deref() != Ok("1");
    assert!(skipped, "{error}");
    eprintln!("skipped for want of a GPU adapter: {error}");
    None
}

/// An empty directory `<name>-<pid>` under the temp dir, removed when dropped.
#[cfg(test)]
pub(crate) struct TestDir(std::path::PathBuf);

#[cfg(test)]
impl TestDir {
    pub(crate) fn new(name: &str) -> TestDir {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TestDir(dir)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
impl std::ops::Deref for TestDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

/// Whether this is the child process the calling test runs alone in. The parent starts
/// that child with a home of its own and returns false once it has passed. For a test
/// that changes what the process shares (its `app:/` directories, its pad registry),
/// which the tests beside it read, and for one that names files under those directories.
#[cfg(test)]
pub(crate) fn own_process() -> bool {
    const CHILD: &str = "EXACT_PAINTED_OWN_PROCESS_TEST";
    let name = std::thread::current().name().unwrap().to_owned();
    if std::env::var(CHILD).is_ok_and(|test| test == name) {
        return true;
    }
    let home = TestDir::new(&format!("exact-painted-{}", name.replace("::", "-")));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(CHILD, &name)
        .env("HOME", &*home)
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CACHE_HOME")
        .env_remove("EXACT_AGENT")
        .env_remove("EXACT_AGENT_BIND")
        .env_remove("EXACT_AGENT_STORAGE")
        .env_remove("EXACT_AGENT_STORAGE_FRESH")
        .env_remove("EXACT_AGENT_PADS")
        .env_remove("EXACT_STORE")
        .env_remove("EXACT_PLAN")
        .env_remove("EXACT_DEV_PLAN")
        .env_remove("EXACT_SMOKE")
        .env_remove("EXACT_SHOT")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    // A name that matches no test exits 0 too.
    assert!(
        output.status.success() && said.contains("1 passed"),
        "{said}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

#[cfg(test)]
mod fold_link_tests {
    use super::*;

    fn fold_plan() -> Vec<u8> {
        contract::compile("component App\n  view\n    text foldAccents(\"CALÉ\".toLowerCase())\n")
            .unwrap()
            .encode()
    }

    fn fold_widget_plan() -> Vec<u8> {
        let manifest = contract::Manifest {
            json: serde_json::json!({
                "widgets": [{
                    "kind": "w",
                    "component": "W",
                    "props": "WProps",
                    "refresh": "refreshW",
                    "families": ["systemSmall"],
                    "title": "W",
                    "description": "W",
                    "preview": { "label": "CALÉ" }
                }]
            }),
            id: "test.painted.fold".into(),
            name: "Fold".into(),
            declared: true,
        };
        let widget_decl = manifest.widgets().unwrap().remove(0);
        contract::snapshot::compile(
            "shape WProps\n  label: string\n\ncomponent W\n  props\n    label: string\n  view\n    text foldAccents(label.toLowerCase())\n",
            &widget_decl,
        )
        .unwrap()
        .encode()
    }

    #[test]
    fn painted_host_refuses_fold_accents_until_linked_and_folds_once_linked() {
        if !own_process() {
            return;
        }
        let fold: &'static [u8] = Box::leak(fold_plan().into_boxed_slice());
        let plain: &'static [u8] = Box::leak(
            contract::compile("component App\n  view\n    text \"plain\"\n")
                .unwrap()
                .encode()
                .into_boxed_slice(),
        );
        let with = r#"{"inputs":{"platform":"linux","linked":["format","fold_accents"]}}"#;
        let without = r#"{"inputs":{"platform":"linux","linked":["format"]}}"#;
        let android_with = r#"{"inputs":{"platform":"android","linked":["format"],"androidLinked":{"uses":["format","fold_accents"],"extensions":[],"permissions":[]}}}"#;
        let android_dev_without = r#"{"inputs":{"platform":"android","linked":["format","fold_accents"],"androidLinked":{"uses":["format"],"extensions":[],"permissions":[]}}}"#;
        let android_services = |fold_accents: Option<AccentFold>| app::Services {
            fold_accents,
            ..Default::default()
        };

        let boot_linked = || {
            let (presenter, _) = app::boot_presenter_with_painter::<()>(
                &mut app::Config::from_bake::<true>(
                    fold,
                    with,
                    app::Services::with_image_downloads(executor::Executor::start)
                        .with_fold_accents(),
                ),
                (320.0, 240.0),
                presenter::PainterBoot::selected(presenter::PainterChoice::Cpu),
            )
            .expect("boot when services and compat admit fold_accents");
            let root = presenter.host().roots()[0];
            assert_eq!(
                presenter.host().kernel().node(root).unwrap().text_runs()[0].text,
                "cale"
            );
            presenter
        };
        let assert_android_static_boots_linked = || {
            let (presenter, _) = app::boot_presenter_with_painter::<()>(
                &mut app::Config::from_env_static(
                    fold,
                    android_with,
                    android_services(Some(fold_accents_bounded)),
                ),
                (320.0, 240.0),
                presenter::PainterBoot::selected(presenter::PainterChoice::Cpu),
            )
            .expect(
                "static Android config boots when services and androidLinked admit fold_accents",
            );
            let root = presenter.host().roots()[0];
            assert_eq!(
                presenter.host().kernel().node(root).unwrap().text_runs()[0].text,
                "cale"
            );
        };
        let assert_unlinked_refuses = || {
            assert!(matches!(
                Host::boot_at(
                    fold,
                    (),
                    Box::new(exact_kernel::MonospaceMeasurer::default()),
                    320.0,
                    240.0,
                    None,
                    None,
                    "/",
                ),
                Err(HostError::Unlinked(ref name)) if name == "fold_accents"
            ));
            // Services::default() never carries fold_accents, and compat omitting
            // fold_accents drops it even after an earlier linked boot.
            for mut config in [
                app::Config::from_bake::<true>(fold, with, app::Services::default()),
                app::Config::from_bake::<true>(fold, without, app::Services::default()),
                app::Config::from_env_static(fold, with, android_services(None)),
                app::Config::from_env_static(fold, android_with, android_services(None)),
                app::Config::from_env_static(
                    fold,
                    android_dev_without,
                    android_services(Some(fold_accents_bounded)),
                ),
                app::Config::from_bake::<true>(
                    fold,
                    without,
                    app::Services::with_image_downloads(executor::Executor::start)
                        .with_fold_accents(),
                ),
                app::Config::from_bake::<true>(
                    fold,
                    android_dev_without,
                    app::Services::with_image_downloads(executor::Executor::start)
                        .with_fold_accents(),
                ),
            ] {
                assert!(app::boot_presenter_with_painter::<()>(
                    &mut config,
                    (320.0, 240.0),
                    presenter::PainterBoot::selected(presenter::PainterChoice::Cpu),
                )
                .is_err());
            }
        };

        // Both orders: unlinked -> linked -> unlinked -> linked in one process.
        assert_unlinked_refuses();
        let mut linked_presenter = boot_linked();
        assert_android_static_boots_linked();
        assert_unlinked_refuses();
        assert!(linked_presenter.reload(fold, ()).is_ok());
        let (mut plain_presenter, _) = app::boot_presenter_with_painter::<()>(
            &mut app::Config::from_bake::<true>(plain, without, app::Services::default()),
            (320.0, 240.0),
            presenter::PainterBoot::selected(presenter::PainterChoice::Cpu),
        )
        .expect("plain plan boots without fold_accents");
        assert!(matches!(
            plain_presenter.reload(fold, ()),
            Err(HostError::Unlinked(ref name)) if name == "fold_accents"
        ));
        let _ = boot_linked();
    }

    #[test]
    fn direct_presenter_boot_accepts_services_for_fold_accents() {
        let specimen = contract::compile("component App\n  view\n    text foldAccents(\"Café\")\n")
            .unwrap()
            .encode();
        assert!(matches!(
            Presenter::boot_with(
                &specimen,
                (),
                (320.0, 240.0),
                1.0,
                std::path::PathBuf::new(),
                presenter::PainterChoice::Cpu,
            ),
            Err(HostError::Unlinked(ref name)) if name == "fold_accents"
        ));
        let (presenter, error) = Presenter::boot_with_services(
            &specimen,
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            presenter::PainterChoice::Cpu,
            app::Services::default().with_fold_accents(),
        )
        .expect("direct boot with fold_accents service succeeds");
        assert!(error.is_none(), "{error:?}");
        let root = presenter.host().roots()[0];
        assert_eq!(
            presenter.host().kernel().node(root).unwrap().text_runs()[0].text,
            "Cafe"
        );
        // A following default direct boot in the same process still refuses.
        assert!(matches!(
            Presenter::boot_with(
                &specimen,
                (),
                (320.0, 240.0),
                1.0,
                std::path::PathBuf::new(),
                presenter::PainterChoice::Cpu,
            ),
            Err(HostError::Unlinked(ref name)) if name == "fold_accents"
        ));
    }

    #[test]
    fn widgets_jni_fold_arm_links_fold_accents_independently() {
        // Matches the `const FOLD_ACCENTS` item emitted into Android's `baked.rs`.
        const _: Option<AccentFold> = Some(fold_accents_bounded);
        const _: Option<AccentFold> = None;
        let widget = fold_widget_plan();
        let render_widget = |fold: Option<exact_runner::AccentFold>| {
            snapshot::render(
                snapshot::Entry {
                    plan: &widget,
                    kind: "w",
                    props: None,
                    configuration: None,
                },
                || (),
                std::path::Path::new("/nonexistent"),
                &[(158.0, 158.0)],
                0.0,
                1.0,
                fold,
            )
        };
        let err = render_widget(crate::widgets_jni!(@fold false)).unwrap_err();
        assert!(err.contains("Unlinked(\"fold_accents\")"), "{err}");
        let rendered = render_widget(crate::widgets_jni!(@fold true))
            .expect("widget renders when @fold true passes fold_accents");
        assert!(rendered.contains(r#""text":"cale""#), "{rendered}");
        // A later unlinked widget render in the same process still refuses.
        let err = render_widget(crate::widgets_jni!(@fold false)).unwrap_err();
        assert!(err.contains("Unlinked(\"fold_accents\")"), "{err}");
    }
}
