//! The Android host: this crate's presenter and painter on a render thread
//! of an Android app, presenting into a `Surface` (a `SurfaceView`'s window)
//! through the GPU painter's swapchain path (`gpu/present.rs`). The thread
//! is an `ALooper` thread: `AChoreographer` paces paint to the display's
//! vsync, the presenter's executor and image wakes are looper fds, and the
//! app's Kotlin side reaches it through [`Handle`] (an eventfd-woken queue).
//!
//! Same loop as the DRM display (`display.rs`): paint when something changed
//! and the display can take a frame, timers then frame tasks once per
//! frame, input as it arrives. The app crate owns JNI and hands this module
//! an `ANativeWindow` it has acquired.
//!
//! @ref LLP 1076 §3.4 (reuse Exact's Rust painter on Android)

#![allow(unsafe_code)]

use exact_runner::DataSource;
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

/// The APK's baked bytes, mapped by Android's linker.
///
/// # Safety
/// The library must be the data image built for this APK and export only
/// blobs in the layout described below.
#[doc(hidden)]
pub unsafe fn baked(library: &'static str, symbol: &CStr) -> &'static [u8] {
    static IMAGE: std::sync::OnceLock<libloading::Library> = std::sync::OnceLock::new();
    let image = IMAGE.get_or_init(|| {
        // SAFETY: The APK build links this read-only image without code or constructors.
        let image =
            unsafe { libloading::Library::new(library) }.expect("the APK carries its bake image");
        // SAFETY: The requested symbol names data inside the image, which stays loaded.
        let at = unsafe { image.get::<*const c_void>(symbol.to_bytes_with_nul()) }
            .expect("the baked image carries the requested blob");
        release_module_pages_too(*at);
        image
    });
    // SAFETY: The packaging link exports each blob as a 16-byte header (length and padding)
    // followed by that many bytes. IMAGE keeps the entire mapping live.
    unsafe {
        let blob = *image
            .get::<*const u64>(symbol.to_bytes_with_nul())
            .expect("the baked image carries the requested blob");
        std::slice::from_raw_parts(blob.add(2).cast(), *blob as usize)
    }
}

/// The app id from the signed image's compatibility receipt.
#[doc(hidden)]
pub fn baked_app(compat: &[u8]) -> &'static str {
    #[derive(serde::Deserialize)]
    struct Receipt {
        inputs: Inputs,
    }
    #[derive(serde::Deserialize)]
    struct Inputs {
        app: String,
    }
    static APP: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    APP.get_or_init(|| {
        serde_json::from_slice::<Receipt>(compat)
            .expect("invalid baked compatibility receipt")
            .inputs
            .app
    })
}

/// The TypeScript grants from the APK's module receipt.
#[doc(hidden)]
pub fn baked_grants(receipt: &'static [u8]) -> &'static str {
    &baked_module(receipt).grants
}

/// The TypeScript Canvas 2D roster from the APK's module receipt.
#[doc(hidden)]
pub fn baked_canvas_surfaces(receipt: &'static [u8]) -> &'static [(&'static str, usize)] {
    static SURFACES: std::sync::OnceLock<Vec<(&'static str, usize)>> = std::sync::OnceLock::new();
    SURFACES.get_or_init(|| {
        baked_module(receipt)
            .surfaces
            .iter()
            .map(|(name, arity)| (name.as_str(), *arity))
            .collect()
    })
}

#[derive(serde::Deserialize)]
struct BakedModule {
    grants: String,
    surfaces: std::collections::BTreeMap<String, usize>,
}

fn baked_module(receipt: &[u8]) -> &'static BakedModule {
    static MODULE: std::sync::OnceLock<BakedModule> = std::sync::OnceLock::new();
    MODULE.get_or_init(|| serde_json::from_slice(receipt).expect("invalid baked module receipt"))
}

/// Read a blob from the APK's data image.
#[doc(hidden)]
#[macro_export]
macro_rules! android_baked {
    ($symbol:expr) => {{
        const SYMBOL: &::std::ffi::CStr =
            match ::std::ffi::CStr::from_bytes_with_nul(concat!($symbol, "\0").as_bytes()) {
                Ok(symbol) => symbol,
                Err(_) => panic!("invalid baked symbol"),
            };
        // SAFETY: The APK build uses the same name at compile time and when it
        // packages the read-only bake image with its blob symbols.
        unsafe { $crate::android::baked(env!("EXACT_ANDROID_BAKE_LIBRARY"), SYMBOL) }
    }};
}

#[link(name = "android")]
extern "C" {
    fn ANativeWindow_release(window: *mut c_void);
    fn ALooper_prepare(opts: c_int) -> *mut c_void;
    fn ALooper_pollOnce(
        timeout: c_int,
        fd: *mut c_int,
        events: *mut c_int,
        data: *mut *mut c_void,
    ) -> c_int;
    fn ALooper_addFd(
        looper: *mut c_void,
        fd: c_int,
        ident: c_int,
        events: c_int,
        callback: *const c_void,
        data: *mut c_void,
    ) -> c_int;
    fn AChoreographer_getInstance() -> *mut c_void;
    fn AChoreographer_postFrameCallback64(
        choreographer: *mut c_void,
        callback: extern "C" fn(i64, *mut c_void),
        data: *mut c_void,
    );
    fn ATrace_isEnabled() -> bool;
    fn ATrace_beginSection(name: *const c_char);
    fn ATrace_endSection();
    fn AAssetManager_fromJava(env: *mut c_void, asset_manager: *mut c_void) -> *mut c_void;
    fn AAssetManager_open(mgr: *mut c_void, filename: *const c_char, mode: c_int) -> *mut c_void;
    fn AAsset_getLength64(asset: *mut c_void) -> i64;
    fn AAsset_read(asset: *mut c_void, buf: *mut c_void, count: usize) -> c_int;
    fn AAsset_close(asset: *mut c_void);
}

struct ApkAssets {
    // Keep a global ref so GC never collects the Java AssetManager backing `manager`.
    _global: jni_sys::jobject,
    manager: *mut c_void,
}
// SAFETY: A JNI global reference and its native `AAssetManager*` are valid
// across threads; each `AAsset*` opened from it is owned by one call.
unsafe impl Send for ApkAssets {}
unsafe impl Sync for ApkAssets {}

static APK_ASSETS: std::sync::OnceLock<ApkAssets> = std::sync::OnceLock::new();

/// Keep a global reference to the APK's `AssetManager` and its native
/// `AAssetManager*` so entry-zero assets read directly from the APK without
/// eagerly copying `assets/app/` to disk at launch.
///
/// # Safety
/// `env` and `manager` must belong to the calling JNI entry and thread.
pub unsafe fn bind_assets(env: *mut jni_sys::JNIEnv, manager: jni_sys::jobject) {
    if APK_ASSETS.get().is_some() || manager.is_null() {
        return;
    }
    if (**env).ExceptionCheck.is_some_and(|check| check(env) != 0) {
        return;
    }
    let Some(new_global) = (**env).NewGlobalRef else {
        return;
    };
    let global = new_global(env, manager);
    if global.is_null() {
        return;
    }
    let native = AAssetManager_fromJava(env.cast(), global.cast());
    if native.is_null() {
        if let Some(delete) = (**env).DeleteGlobalRef {
            delete(env, global);
        }
        return;
    }
    if let Err(unused) = APK_ASSETS.set(ApkAssets {
        _global: global,
        manager: native,
    }) {
        if let Some(delete) = (**env).DeleteGlobalRef {
            delete(env, unused._global);
        }
    }
}

/// Whether the APK's `AssetManager` has been bound via JNI.
pub(crate) fn assets_bound() -> bool {
    APK_ASSETS.get().is_some()
}

/// Whether `app/<name>` exists in the bound APK `AssetManager`.
pub(crate) fn has_asset(name: &str) -> bool {
    let Some(apk) = APK_ASSETS.get() else {
        return false;
    };
    let Ok(path) = CString::new(format!("app/{name}")) else {
        return false;
    };
    // SAFETY: `apk.manager` lives for the process; `path` is NUL-terminated.
    // `AASSET_MODE_UNKNOWN` = 0.
    let asset = unsafe { AAssetManager_open(apk.manager, path.as_ptr(), 0) };
    if asset.is_null() {
        return false;
    }
    // SAFETY: closes the `AAsset*` opened above.
    unsafe { AAsset_close(asset) };
    true
}

/// Read `app/<name>` from the bound APK `AssetManager`, bounded to `limit`
/// bytes. Returns `Ok(None)` when no manager is bound or the asset is absent.
pub(crate) fn read_asset(
    name: &str,
    limit: usize,
    over_limit: &str,
) -> Result<Option<Arc<[u8]>>, String> {
    let Some(apk) = APK_ASSETS.get() else {
        return Ok(None);
    };
    let path = CString::new(format!("app/{name}")).map_err(|_| "invalid asset name".to_string())?;
    // SAFETY: `apk.manager` lives for the process; `path` is NUL-terminated.
    // `AASSET_MODE_STREAMING` = 2.
    let asset = unsafe { AAssetManager_open(apk.manager, path.as_ptr(), 2) };
    if asset.is_null() {
        return Ok(None);
    }
    struct Guard(*mut c_void);
    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY: closes the `AAsset*` opened above exactly once.
            unsafe { AAsset_close(self.0) };
        }
    }
    let _guard = Guard(asset);
    // SAFETY: `asset` stays open until `_guard` drops.
    let len = unsafe { AAsset_getLength64(asset) };
    if len < 0 {
        return Err("could not determine APK asset size".into());
    }
    let len = usize::try_from(len).map_err(|_| over_limit.to_string())?;
    if len > limit {
        return Err(over_limit.into());
    }
    let mut bytes = Vec::with_capacity(len.min(1024 * 1024));
    let mut buf = [0u8; 32 * 1024];
    loop {
        let want = limit
            .saturating_sub(bytes.len())
            .saturating_add(1)
            .min(buf.len());
        // SAFETY: `asset` is open and `buf` has at least `want` writable bytes.
        let n = unsafe { AAsset_read(asset, buf.as_mut_ptr().cast(), want) };
        if n < 0 {
            return Err("could not read APK asset".into());
        }
        if n == 0 {
            break;
        }
        let n = n as usize;
        if bytes.len().checked_add(n).is_none_or(|total| total > limit) {
            return Err(over_limit.into());
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(Some(Arc::from(bytes)))
}

#[link(name = "log")]
extern "C" {
    fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
}

/// One line to logcat under `exact`.
pub fn log(text: &str) {
    log_as(c"exact", 4, text);
}

/// One line to logcat under `tag` at `priority`, an `android_LogPriority`
/// (3 debug, 4 info, 5 warn, 6 error).
fn log_as(tag: &CStr, priority: c_int, text: &str) {
    if let Ok(text) = CString::new(text.replace('\0', " ")) {
        // SAFETY: both strings are NUL-terminated and live across the call.
        unsafe { __android_log_write(priority, tag.as_ptr(), text.as_ptr()) };
    }
}

/// One line of the app's `console` to logcat at its method's priority, in
/// every build (LLP 1027.009 D1, D3), tagged with the app's package name,
/// which the reader sets as `EXACT_PACKAGE` before this library loads
/// (`adb logcat -s com.example.app`). The presenter's sink calls it for each
/// runner it shows.
pub fn console(method: exact_runner::Console, text: &str) {
    use exact_runner::Console;
    static TAG: std::sync::LazyLock<CString> = std::sync::LazyLock::new(|| {
        std::env::var("EXACT_PACKAGE")
            .ok()
            .and_then(|name| CString::new(name).ok())
            .unwrap_or_else(|| c"exact-app".to_owned())
    });
    let priority = match method {
        Console::Debug => 3,
        Console::Log | Console::Info => 4,
        Console::Warn => 5,
        Console::Error => 6,
    };
    log_as(&TAG, priority, text);
}

/// Send this process's stdout and stderr to logcat, line by line: the host
/// reports through `eprintln!`, which Android otherwise discards.
pub fn redirect_stdio() {
    let mut fds = [0 as c_int; 2];
    // SAFETY: a fresh pipe; its write end replaces fds 1 and 2.
    unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        libc::dup2(fds[1], 1);
        libc::dup2(fds[1], 2);
    }
    let read = fds[0];
    std::thread::Builder::new()
        .name("exact-log".into())
        .spawn(move || {
            use std::io::BufRead;
            use std::os::fd::FromRawFd;
            // SAFETY: the read end is ours alone from here on.
            let file = unsafe { std::fs::File::from_raw_fd(read) };
            for line in std::io::BufReader::new(file).lines().map_while(Result::ok) {
                log(&line);
            }
        })
        .ok();
}

/// Let go of the read-only pages of the library holding `at` (its code,
/// constants and the bytes it carries, such as the plan): each is dropped from this process's
/// page tables and comes back, from the page cache, the next time it is
/// touched. What boot alone touched (decoding the plan, the app's baked
/// data, one-time setup) then stops counting toward the process. The
/// writable segments (relocated data, `.data`, `.bss`) are left alone.
/// Returns the bytes let go of.
fn release_pages_of(at: *const c_void) -> usize {
    #[cfg(target_pointer_width = "32")]
    type Phdr = libc::Elf32_Phdr;
    #[cfg(target_pointer_width = "64")]
    type Phdr = libc::Elf64_Phdr;
    #[cfg(target_pointer_width = "32")]
    const ELF_CLASS: u8 = 1;
    #[cfg(target_pointer_width = "64")]
    const ELF_CLASS: u8 = 2;

    /// The loader's view of an ELF file header (ELF32 or ELF64), up to the program headers.
    #[repr(C)]
    struct Header {
        ident: [u8; 16],
        _kind: u16,
        _machine: u16,
        _version: u32,
        _entry: usize,
        phoff: usize,
        _shoff: usize,
        _flags: u32,
        _ehsize: u16,
        phentsize: u16,
        phnum: u16,
    }
    /// A program header's loadable type and writable flag (ELF's `PT_LOAD`, `PF_W`).
    const PT_LOAD: u32 = 1;
    const PF_W: u32 = 2;
    // Only this library's own headers are read (`dl_iterate_phdr` would touch
    // the first page of every library in the process, ~11 MB of mappings).
    // SAFETY: `Dl_info` is plain pointers, for which zero is a valid value.
    let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
    // SAFETY: `dladdr` fills `info` for an address inside a loaded object
    // (`at` is in one: this library, or a module it opened and keeps).
    if unsafe { libc::dladdr(at, &mut info) } == 0 || info.dli_fbase.is_null() {
        return 0;
    }
    let base = info.dli_fbase as usize;
    // SAFETY: `dli_fbase` is where the loader mapped this library's first
    // segment, which starts with its ELF header; the program headers it
    // names are in that segment (the loader read them from there).
    let headers = unsafe {
        let header = &*(base as *const Header);
        if header.ident[..4] != *b"\x7fELF"
            || header.ident[4] != ELF_CLASS
            || header.phentsize as usize != std::mem::size_of::<Phdr>()
        {
            return 0;
        }
        std::slice::from_raw_parts((base + header.phoff) as *const Phdr, header.phnum as usize)
            .to_vec()
    };
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
    let mut released = 0;
    for h in headers {
        if h.p_type != PT_LOAD || h.p_flags & PF_W != 0 {
            continue;
        }
        let start = (base + h.p_vaddr as usize).next_multiple_of(page);
        let end = (base + h.p_vaddr as usize + h.p_filesz as usize) / page * page;
        // SAFETY: a read-only, file-backed private mapping of this library:
        // dropping its pages loses nothing (they read back from the file
        // unchanged) and no Rust reference observes it.
        if end > start
            && unsafe { libc::madvise(start as *mut c_void, end - start, libc::MADV_DONTNEED) } == 0
        {
            released += end - start;
        }
    }
    released
}

/// The app's loaded libraries (the GPU modules, LLP 1009, and the development
/// bake), each by an address inside it, once for each time it was opened.
/// Their read-only pages go too.
static MODULES: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// `at`'s library is the app's: [`release_library_pages`] lets go of its
/// pages too, until [`release_module_pages_no_more`].
pub fn release_module_pages_too(at: *const c_void) {
    MODULES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(at as usize);
}

/// `at`'s library, registered by [`release_module_pages_too`], is about to
/// close: [`release_library_pages`], which holds the same lock while it reads
/// each library's headers, reads it no more.
pub fn release_module_pages_no_more(at: *const c_void) {
    let mut modules = MODULES.lock().unwrap_or_else(|e| e.into_inner());
    let k = modules.iter().position(|&m| m == at as usize);
    modules.swap_remove(k.expect("a library registered before it closes"));
}

/// [`release_pages_of`] this library and the modules registered with
/// [`release_module_pages_too`]; the bytes let go of.
pub fn release_library_pages() -> usize {
    let mut released = release_pages_of(release_library_pages as *const c_void);
    for at in MODULES.lock().unwrap_or_else(|e| e.into_inner()).iter() {
        released += release_pages_of(*at as *const c_void);
    }
    released
}

#[cfg(test)]
#[test]
#[ignore = "set EXACT_ANDROID_TEST_BAKE to a staged development bake image on the device"]
fn the_bake_image_registers_its_pages_once() {
    let library = std::env::var("EXACT_ANDROID_TEST_BAKE").unwrap().leak();
    let registered = MODULES.lock().unwrap().len();
    // SAFETY: The test receives a data image staged by the APK packager.
    let plan = unsafe { baked(library, c"exact_app_plan") };
    let compat = unsafe { baked(library, c"exact_compat_json") };
    let modules = MODULES.lock().unwrap();
    assert_eq!(modules.len(), registered + 1);
    assert!(release_pages_of(modules[registered] as *const c_void) > 0);
    assert!(!plan.is_empty());
    assert_eq!(compat.first(), Some(&b'{'));
}

/// [`release_library_pages`] once, `after` this call, on a thread of its
/// own: boot's one-time work (the plan's decode, the app's baked data, setup)
/// is over by then, and what the app goes on to use comes back as it runs.
/// Later calls do nothing.
pub fn release_library_pages_after(after: std::time::Duration) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("exact-release".into())
            .stack_size(64 * 1024)
            .spawn(move || {
                std::thread::sleep(after);
                trace(c"exact release pages", release_library_pages);
            });
    });
}

/// What the app's Kotlin side asks of the render thread.
pub enum Command {
    /// Scroll whatever is under the viewport's center by this many pixels
    /// (the benchmark driver's per-frame step).
    Scroll(f32),
    /// The embedding app sends the action (0 down, 1 up, 2 move, 3 cancel),
    /// position in pixels and `MotionEvent` time in uptime nanoseconds. It
    /// enqueues each historical move before the current sample.
    Touch(i32, f32, f32, i64),
    /// Paint again (the app attached a surface the painter presents to).
    Repaint,
    /// The surface is going away: stop painting and drop the painter.
    Stop,
}

/// The app's end of a running host.
pub struct Handle {
    tx: Sender<Command>,
    wake: c_int,
    /// Set once the first frame has been presented.
    pub first_frame: Arc<AtomicBool>,
    /// Frames presented so far.
    pub frames: Arc<AtomicU64>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Handle {
    /// Queue a command and wake the render thread.
    pub fn send(&self, command: Command) {
        if self.tx.send(command).is_ok() {
            let one: u64 = 1;
            // SAFETY: an eventfd write of one 8-byte counter increment.
            unsafe { libc::write(self.wake, (&one as *const u64).cast(), 8) };
        }
    }

    /// Stop the render thread and wait for it.
    pub fn stop(mut self) {
        self.send(Command::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // SAFETY: the render thread is gone; the eventfd is ours to close.
        unsafe { libc::close(self.wake) };
    }
}

/// The surface and how to boot on it.
pub struct Launch {
    /// The plan the binary carries.
    pub plan: &'static [u8],
    /// Its compatibility record.
    pub compat: &'static str,
    /// An `ANativeWindow` whose reference passes to the host (released when
    /// the render thread ends), or null: the app boots before its surface
    /// exists and its painter attaches one later (then sends
    /// [`Command::Repaint`]).
    pub window: *mut c_void,
    /// The window's size, pixels.
    pub size: (u32, u32),
    /// Device pixels per point (CSS px = dp).
    pub scale: f32,
    /// The window's safe-area insets (top, right, bottom, left), pixels:
    /// a surface under the status bar reports it so `env()` reserves it.
    pub insets: [f32; 4],
    /// The bake-selected accent folder (`None` when the binary does not link `fold_accents`).
    pub fold_accents: Option<exact_runner::AccentFold>,
}

struct Window(*mut c_void);
// SAFETY: an ANativeWindow reference may be used and released from any thread.
unsafe impl Send for Window {}

/// Boot `D`'s app on its own render thread over the window. The environment
/// (`EXACT_ASSETS`, `EXACT_CACHE`, `EXACT_FONTS`, …) is read as on Linux, so
/// set it before calling.
pub fn start<D: DataSource + Default + 'static>(launch: Launch) -> Handle {
    let (tx, rx) = channel();
    // SAFETY: a fresh non-blocking eventfd.
    let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
    let first_frame = Arc::new(AtomicBool::new(false));
    let frames = Arc::new(AtomicU64::new(0));
    let (ff, fr) = (first_frame.clone(), frames.clone());
    let window = Window(launch.window);
    let (plan, compat, size, scale) = (launch.plan, launch.compat, launch.size, launch.scale);
    let (insets, fold_accents) = (launch.insets, launch.fold_accents);
    let thread = std::thread::Builder::new()
        .name("exact-render".into())
        .stack_size(crate::OWNER_STACK_BYTES)
        .spawn(move || {
            let window = window;
            // A display thread (Android's THREAD_PRIORITY_DISPLAY and below):
            // the first the system allows, before the boot it runs.
            for nice in [-10, -8, -4] {
                // SAFETY: PRIO_PROCESS of this thread.
                if unsafe {
                    libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, nice)
                } == 0
                {
                    break;
                }
            }
            run::<D>(
                plan,
                compat,
                window.0,
                size,
                scale,
                insets,
                fold_accents,
                rx,
                wake,
                ff,
                fr,
            );
            // SAFETY: the painter (and its surface) dropped inside `run`.
            if !window.0.is_null() {
                unsafe { ANativeWindow_release(window.0) };
            }
        })
        .expect("render thread");
    Handle {
        tx,
        wake,
        first_frame,
        frames,
        thread: Some(thread),
    }
}

/// Whether a vsync arrived since the last paint (written by the
/// choreographer's callback on this same thread).
struct Vsync {
    requested: Cell<bool>,
    arrived: Cell<bool>,
    /// The latest vsync's time (`CLOCK_MONOTONIC` ns).
    at: Cell<i64>,
}

extern "C" fn on_vsync(frame_time_nanos: i64, data: *mut c_void) {
    // SAFETY: `data` is the loop's `Vsync`, alive for the loop's duration,
    // and the callback runs on the loop's own thread inside `pollOnce`.
    let v = unsafe { &*data.cast::<Vsync>() };
    v.requested.set(false);
    v.arrived.set(true);
    v.at.set(frame_time_nanos);
}

/// A `CLOCK_MONOTONIC` instant in ns on the loop's clock, `now_ms` being that
/// clock now (`Instant` reads `CLOCK_MONOTONIC`).
fn monotonic_ms(at_ns: i64, now_ms: f64) -> f64 {
    let mut t = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `t` is a valid out pointer for the call's duration.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    let now_ns = t.tv_sec as f64 * 1e9 + t.tv_nsec as f64;
    now_ms - (now_ns - at_ns as f64) / 1e6
}

/// Run the calling thread at background priority (nice 10, Android's
/// `THREAD_PRIORITY_BACKGROUND`), as an image loader's decoders run: below
/// the main thread and RenderThread, whose frames come first. A thread a
/// reader's own exact2 thread spawns would otherwise inherit its priority.
pub fn background_priority() {
    // SAFETY: setpriority on this thread's own id; no memory is passed.
    unsafe {
        libc::setpriority(libc::PRIO_PROCESS, libc::gettid() as libc::id_t, 10);
    }
}

/// Run the calling thread only on the cores outside the slowest cluster
/// (those whose top clock is above the lowest top clock). A thread that does
/// a frame's work in bursts and sleeps between them looks idle to the
/// scheduler, which wakes it on a little core: a tap's commit there took two
/// to three times as long. Whether the mask was set.
pub fn fast_cores() -> bool {
    let fast = fast_set();
    if fast.is_empty() {
        return false;
    }
    // SAFETY: a zeroed cpu_set_t is the empty set; CPU_SET writes within it
    // (every index is below CPU_SETSIZE); the call reads it for its duration.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        for &cpu in fast {
            libc::CPU_SET(cpu, &mut set);
        }
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
}

/// The cores outside the slowest cluster, read once (a thread widens its
/// mask to them again after every tap it was colocated for,
/// `crate::android_hint::colocate`).
pub fn fast_set() -> &'static [usize] {
    static FAST: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    FAST.get_or_init(|| {
        let mut tops: Vec<(usize, u64)> = Vec::new();
        for cpu in 0..libc::CPU_SETSIZE {
            let dir = format!("/sys/devices/system/cpu/cpu{cpu}");
            if !std::path::Path::new(&dir).exists() {
                break;
            }
            let top = std::fs::read_to_string(format!("{dir}/cpufreq/cpuinfo_max_freq"));
            if let Some(top) = top.ok().and_then(|t| t.trim().parse().ok()) {
                tops.push((cpu, top));
            }
        }
        let slowest = tops.iter().map(|t| t.1).min().unwrap_or(0);
        tops.iter().filter(|t| t.1 > slowest).map(|t| t.0).collect()
    })
}

/// Open an atrace section on this thread (close it with [`section_end`]).
pub fn section_begin(name: &core::ffi::CStr) {
    // SAFETY: a NUL-terminated name.
    unsafe { ATrace_beginSection(name.as_ptr()) };
}

/// Close the innermost atrace section this thread opened.
pub fn section_end() {
    // SAFETY: pairs with `section_begin` on this thread.
    unsafe { ATrace_endSection() };
}

/// Run `f` inside an atrace section (Perfetto shows it on this thread).
pub fn trace<T>(name: &core::ffi::CStr, f: impl FnOnce() -> T) -> T {
    // SAFETY: `ATrace_isEnabled` is thread-safe; begin and end pair on this thread.
    let enabled = unsafe { ATrace_isEnabled() };
    if enabled {
        // SAFETY: a NUL-terminated name.
        unsafe { ATrace_beginSection(name.as_ptr()) };
    }
    let r = f();
    if enabled {
        // SAFETY: closes the section begun above.
        unsafe { ATrace_endSection() };
    }
    r
}

#[allow(clippy::too_many_arguments)]
fn run<D: DataSource + Default>(
    plan: &'static [u8],
    compat: &'static str,
    window: *mut c_void,
    (pw, ph): (u32, u32),
    scale: f32,
    insets: [f32; 4],
    fold_accents: Option<exact_runner::AccentFold>,
    rx: Receiver<Command>,
    wake: c_int,
    first_frame: Arc<AtomicBool>,
    frames: Arc<AtomicU64>,
) {
    let started = Instant::now();
    let wall = || started.elapsed().as_secs_f64() * 1000.0;
    // SAFETY: prepares this thread's looper (allowing callbacks) and adds
    // fds the loop owns or the presenter keeps open while it lives.
    let looper = unsafe { ALooper_prepare(1) }; // ALOOPER_PREPARE_ALLOW_NON_CALLBACKS
    let choreographer = unsafe { AChoreographer_getInstance() };
    unsafe { ALooper_addFd(looper, wake, 1, 1, std::ptr::null(), std::ptr::null_mut()) };
    crate::gpu::set_window(window, pw, ph);
    let viewport = (pw as f32 / scale, ph as f32 / scale);
    std::env::set_var("EXACT_SCALE", scale.to_string());
    let services = crate::app::Services {
        fold_accents,
        ..Default::default()
    };
    let mut config = crate::app::Config::from_env_static(plan, compat, services);
    config.scale = scale;
    config.clock_started = Some(started);
    // The page is presented at its first picture's present (LLP 1069.000 D2).
    exact_runner::page::set_awaits_present(true);
    let booted = trace(c"exact boot", || {
        crate::app::boot_presenter::<D>(&mut config, viewport)
    });
    crate::gpu::set_window(std::ptr::null_mut(), 0, 0);
    let (mut p, error) = match booted {
        Ok(v) => v,
        Err(e) => {
            log(&format!("exact: boot: {e}"));
            return;
        }
    };
    if let Some(e) = error {
        log(&format!("exact: {e}"));
    }
    // The device's clock owns time (the timers RFC, D1), and a commit's
    // motion starts at the vsync that shows it (LLP 1003.001 D9).
    p.presents_pictures(true);
    p.set_live_clock(Some(crate::presenter::wall_since(started)));
    if insets.iter().any(|i| *i != 0.0) {
        if let Some(e) = p.set_safe_area(insets.map(|i| i / scale)) {
            log(&format!("exact: {e}"));
        }
    }
    log(&format!(
        "exact: {pw}x{ph} px, scale {scale}, viewport {:.1}x{:.1}, painter {} {:?}, boot {:.1} ms (fonts {:.1} ms)",
        viewport.0,
        viewport.1,
        p.painter.name,
        p.painter.adapter,
        wall(),
        p.fonts_ms
    ));
    // SAFETY: fds the presenter owns for its whole life.
    unsafe {
        ALooper_addFd(
            looper,
            p.executor_fd(),
            2,
            1,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        ALooper_addFd(
            looper,
            p.image_fd(),
            3,
            1,
            std::ptr::null(),
            std::ptr::null_mut(),
        );
    }
    // Shared with the callback through a pointer, so every field is a Cell.
    let vsync = Box::new(Vsync {
        requested: Cell::new(false),
        arrived: Cell::new(true),
        at: Cell::new(0),
    });
    // The picture queued to the swap chain, which the next vsync shows.
    let mut queued: Option<crate::presenter::Carried> = None;
    let vsync_ptr: *const Vsync = &*vsync;
    let center = (viewport.0 / 2.0, viewport.1 / 2.0);
    // `EXACT_DEFER_COLLECTIONS=0` runs a list's turn before its frame.
    p.set_deferred_collections(std::env::var("EXACT_DEFER_COLLECTIONS").as_deref() != Ok("0"));
    let mut last_tick = 0.0f64;
    let mut first_pixel = false;
    let frame_ms = 1000.0 / 120.0;
    let mut images_woke = true;
    let mut input = crate::presenter::InputClock::default();
    loop {
        let mut drain = [0u8; 8];
        // SAFETY: a non-blocking read of the eventfd's counter.
        unsafe { libc::read(wake, drain.as_mut_ptr().cast(), 8) };
        if let Some(e) = trace(c"exact pump", || p.pump(wall())) {
            log(&format!("exact: {e}"));
        }
        trace(c"exact poll update", || p.poll_update());
        trace(c"exact commands", || p.run_commands(D::default));
        // Input after the presenter's own work (as the DRM loop orders it),
        // so a scroll step's dirt reaches this vsync's frame.
        let mut stop = false;
        while let Ok(c) = rx.try_recv() {
            let now = wall();
            let r = match c {
                Command::Scroll(dy) => {
                    trace(c"exact scroll", || {
                        p.wheel_at(center.0, center.1, 0.0, dy / scale)
                    });
                    Ok(())
                }
                Command::Touch(action, x, y, at_ns) => {
                    let (x, y) = (x / scale, y / scale);
                    // Queued touches drain together: each keeps its own time.
                    let at = input.android(action == 0, at_ns, now);
                    match action {
                        0 => p.pointer_down_at(x, y, now, at).map(|_| ()),
                        1 => p.pointer_up_at(x, y, now, at).map(|_| ()),
                        2 => p.pointer_move_at(x, y, now, at).map(|_| ()),
                        // This shell routes nothing: its cancel is the system's.
                        _ => {
                            p.pointer_released();
                            p.pointer_cancel(now)
                        }
                    }
                }
                Command::Repaint => {
                    p.repaint();
                    Ok(())
                }
                Command::Stop => {
                    stop = true;
                    Ok(())
                }
            };
            if let Err(e) = r {
                log(&format!("exact: {e}"));
            }
        }
        if stop {
            break;
        }
        // Each turn, a second at most apart (the poll's timeout below), so
        // the first turn after a resume or a clock change retells the date.
        if let Some(e) = p.follow_local_offset() {
            log(&format!("exact: {e}"));
        }
        // The vsync after a picture was queued is its present (LLP 1003.001 D9).
        if vsync.arrived.get() {
            if let Some(carried) = queued.take() {
                let at = monotonic_ms(vsync.at.get(), wall());
                if let Some(e) = p.picture_presented(carried, at) {
                    log(&format!("exact: {e}"));
                }
            }
        }
        let now = wall();
        // A timer due when a frame is about to paint (a list's live tick in
        // a fling) runs once that frame is out, as a scrolled list's
        // collection turn does: it shows a frame later instead of making
        // this one late.
        let (advance_after, error) = trace(c"exact advance", || {
            p.android_clock(now, vsync.arrived.get(), &mut last_tick, frame_ms)
        });
        if let Some(e) = error {
            log(&format!("exact: {e}"));
        }
        if vsync.arrived.get() && trace(c"exact needs frame", || p.needs_animation_frame()) {
            trace(c"exact tick", || p.tick(now));
        }
        // Decodes that finished since: only when the image fd woke the loop
        // (a frame's picture sync polls them too); every iteration polled
        // every picture's state twice a frame.
        // (Or a load to send, or a failed download to ask again for, due.)
        if images_woke || p.image_turn_due_in_ms().is_some_and(|ms| ms <= 0.0) {
            trace(c"exact poll images", || p.poll_images());
        }
        let mut painted = false;
        if p.dirty() && vsync.arrived.get() {
            vsync.arrived.set(false);
            painted = true;
            let frame = trace(c"exact frame", || p.display_frame());
            if let Some(frame) = frame {
                trace(c"exact complete", || p.display_complete(&frame));
                queued = Some(frame.carried());
                frames.fetch_add(1, Ordering::Relaxed);
                if !first_pixel {
                    first_pixel = true;
                    first_frame.store(true, Ordering::Release);
                    log(&format!("exact: first frame at {:.1} ms", wall()));
                }
            }
        }
        // Rows the scroll this frame showed will need, mounted after it
        // (once this iteration's frame is out, or nothing waits to paint).
        // The next vsync is asked for first: work after a frame must not
        // make a request that misses the vsync the frame is waiting on.
        if painted || !p.dirty() {
            if painted && !vsync.requested.get() {
                vsync.requested.set(true);
                // SAFETY: as below — this thread's callback, `vsync` outlives it.
                unsafe {
                    AChoreographer_postFrameCallback64(
                        choreographer,
                        on_vsync,
                        vsync_ptr as *mut c_void,
                    )
                };
            }
            if trace(c"exact deferred collections", || {
                p.run_deferred_collections()
            }) {
                painted = true;
            }
        }
        if advance_after {
            if let Some(e) = trace(c"exact advance", || p.advance(wall())) {
                log(&format!("exact: {e}"));
            }
        }
        // A picture that landed in this turn's syncs (the cache's, at once)
        // sends its load now: its decode woke nothing.
        trace(c"exact image loads", || p.deliver_image_loads());
        if p.module_pending() {
            p.first_pixel();
        }
        // After a paint the next vsync is asked for whether or not anything
        // is dirty yet (as Choreographer keeps ticking through an
        // animation): input that lands just after it still makes it.
        let wants = painted || p.dirty() || p.needs_animation_frame() || p.host().wants_frames();
        if wants && !vsync.requested.get() {
            vsync.requested.set(true);
            // SAFETY: the callback runs on this thread inside pollOnce;
            // `vsync` outlives every callback posted (the loop drains before
            // returning, and the box lives to the end of `run`).
            unsafe {
                AChoreographer_postFrameCallback64(
                    choreographer,
                    on_vsync,
                    vsync_ptr as *mut c_void,
                )
            };
        }
        let timeout = match p.wake_due_ms() {
            Some(due) => ((due - wall()).max(0.0).ceil() as c_int).min(1000),
            None => 1000,
        };
        let timeout =
            (p.image_turn_due_in_ms()).map_or(timeout, |ms| timeout.min(ms.ceil() as c_int));
        let timeout = if wants && vsync.arrived.get() {
            0
        } else {
            timeout
        };
        // SAFETY: polls this thread's looper; fds were added above.
        let ident = unsafe {
            ALooper_pollOnce(
                timeout,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        images_woke = ident == 3;
    }
    // Let a posted vsync callback run before `vsync` is dropped.
    if vsync.requested.get() {
        for _ in 0..4 {
            // SAFETY: as above.
            unsafe {
                ALooper_pollOnce(
                    20,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if !vsync.requested.get() {
                break;
            }
        }
    }
    drop(p);
}
