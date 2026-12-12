//! Device-free canvas ownership over the same dynamic module ABI as Apple.
//! One library per GPU artifact (LLP 1009 D6): the primary, and each declared
//! module, opened the first time a canvas of one of its surfaces appears.
//! @ref LLP 1046.001 D7; LLP 1015 §7
#![allow(unsafe_code)]
use crate::{Host, Presenter};
use base64::Engine;
use exact_runner::{
    DataSource, Event, FailureKind, Outcome, RequestOut, SurfaceOutcome, SurfaceRequest,
    MAX_HOST_WORK_BYTES,
};
use libloading::Library;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[cfg(target_os = "android")]
#[path = "surfaces/android.rs"]
mod android;
#[cfg(any(target_os = "android", all(test, unix)))]
mod android_init;
#[cfg(target_os = "android")]
pub(crate) use android_init::{attach as attach_application, bind as bind_application};
#[cfg(any(target_os = "android", test))]
mod fingers;
mod performance;
#[cfg(any(target_os = "android", test))]
mod retry;
#[cfg(target_os = "android")]
pub(crate) use android::acquire_fd;
#[cfg(target_os = "android")]
pub use android::{buffer_frame, window_ready};
#[cfg(target_os = "android")]
pub(crate) use android::{device_pending as gpu_device_pending, prepare as prepare_gpu, sensors};
#[cfg(target_os = "macos")]
pub(crate) mod apple;
mod assets;
mod capture;
#[path = "surface_controls.rs"]
pub(crate) mod controls;
mod period;
mod pixels;
mod placed;
mod shaders;
mod size;
mod storage;
mod wake;
#[cfg(windows)]
pub(crate) mod window;

const LIMIT: usize = 256 * 1024 * 1024;
type Read = unsafe extern "C" fn(u32) -> u32;
type Text = unsafe extern "C" fn(u32, *const u8, usize) -> u32;

struct Abi {
    // gpu_unload joins workers and drops thread-local state before dlclose; no symbol outlives the library.
    library: Library,
    #[cfg(target_os = "android")]
    host_frame: Option<unsafe extern "C" fn(f64, f64, f64, u32)>,
    /// The address its pages are registered for release by
    /// (`android::release_module_pages_too`), unregistered before it closes.
    #[cfg(target_os = "android")]
    pages: Option<usize>,
    output_error: std::cell::RefCell<Option<String>>,
    rendered: bool,
    device_loaded: bool,
    wake_registered: bool,
    reduced_motion: std::cell::Cell<Option<bool>>,
    #[cfg(any(target_os = "android", all(test, unix)))]
    initialized: bool,
    shaders: shaders::Pack,
    /// Each symbol's address, looked up once: an animated canvas calls a
    /// handful every frame, and `dlsym` walks the library's hash table.
    symbols: std::cell::RefCell<std::collections::HashMap<&'static [u8], usize>>,
}
const NO_IDENTITY: &str = "GPU module has no baked identity";

/// Whether a module is not there at all: no baked identity, or no file where
/// it would be. Any other failure (the directory unknown, the file unreadable)
/// is a module that is there and refuses.
fn absent(file: Result<PathBuf, String>) -> bool {
    match file {
        Err(e) => e == NO_IDENTITY,
        Ok(path) => path.try_exists().is_ok_and(|exists| !exists),
    }
}

impl Abi {
    fn open(compat: &Value, artifact: &str) -> Result<Self, String> {
        Self::open_as(compat, artifact, true)
    }
    fn open_as(compat: &Value, artifact: &str, load: bool) -> Result<Self, String> {
        Self::open_path_as(&Self::file(compat, artifact)?, compat, artifact, load)
    }
    /// Where `artifact`'s module is: `Err(NO_IDENTITY)` when it has none baked.
    fn file(compat: &Value, artifact: &str) -> Result<PathBuf, String> {
        #[cfg(not(target_os = "android"))]
        let binary = std::env::current_exe().map_err(|e| e.to_string())?;
        #[cfg(target_os = "android")]
        let binary = android::library_dir().ok_or("EXACT_NATIVE_LIBS is not set")?;
        let name = gpu_card(compat, artifact)["name"]
            .as_str()
            .ok_or(NO_IDENTITY)?;
        // A declared module sits beside the binary; only the primary has a
        // development override.
        Ok(if artifact.is_empty() {
            module_path(
                &binary.with_file_name(name),
                compat,
                std::env::var_os("EXACT_GPU_MODULE").map(PathBuf::from),
            )
        } else {
            binary.with_file_name(name)
        })
    }
    #[cfg(test)]
    fn open_path(path: &std::path::Path, compat: &Value, artifact: &str) -> Result<Self, String> {
        Self::open_path_as(path, compat, artifact, true)
    }
    /// The module verified and opened; `load`: its device made on Android.
    fn open_path_as(
        path: &std::path::Path,
        compat: &Value,
        artifact: &str,
        load: bool,
    ) -> Result<Self, String> {
        verify_module(path, compat, artifact)?;
        // SAFETY: the app's own module, with the ABI checked before any call.
        let library = unsafe { Library::new(path) }.map_err(|e| e.to_string())?;
        let mut abi = Self {
            #[cfg(target_os = "android")]
            host_frame: unsafe { library.get(b"gpu_host_frame") }
                .ok()
                .map(|symbol| *symbol),
            #[cfg(target_os = "android")]
            pages: None,
            library,
            output_error: Default::default(),
            shaders: Default::default(),
            rendered: std::env::var("EXACT_GPU_RENDER").as_deref() == Ok("1"),
            device_loaded: false,
            wake_registered: false,
            reduced_motion: std::cell::Cell::new(None),
            #[cfg(any(target_os = "android", all(test, unix)))]
            initialized: false,
            symbols: Default::default(),
        };
        unsafe {
            for name in [
                "gpu_load_headless",
                "gpu_recover",
                "gpu_reduced_motion",
                "gpu_child_view",
                "gpu_children_count",
                "gpu_children_mode",
                "gpu_placement",
                "gpu_unload",
                "gpu_create_painted",
                "gpu_storage",
                "gpu_bind_at",
                "gpu_agent",
                "gpu_input",
                "gpu_frame_dirty",
                "gpu_frame_pending",
                "gpu_wants_input",
                "gpu_presentation_flags",
                "gpu_published",
                "gpu_performance_reporting",
                "gpu_performance",
                "gpu_assets",
                "gpu_asset",
                "gpu_messages",
                "gpu_carry",
                "gpu_restore",
                "gpu_destroy",
                "gpu_error",
                "gpu_out_ptr",
            ] {
                abi.library
                    .get::<*const ()>(name.as_bytes())
                    .map_err(|e| format!("GPU ABI {name}: {e}"))?;
            }
            // Before any other call into the module (LLP 1009 D11).
            #[cfg(any(target_os = "android", all(test, unix)))]
            {
                android_init::run(&abi, path)?;
                abi.initialized = true;
            }
            if artifact.is_empty()
                && compat["inputs"]["gpuModules"]
                    .as_object()
                    .is_some_and(|m| !m.is_empty())
            {
                let roster = abi
                    .library
                    .get::<unsafe extern "C" fn() -> u32>(b"gpu_surfaces")
                    .map_err(|e| format!("GPU ABI gpu_surfaces: {e}"))?;
                let bytes = abi
                    .bytes(roster())
                    .ok_or("GPU surface roster is unreadable")?;
                let names: Vec<String> =
                    serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                for name in names {
                    let owner = artifact_of(compat, &name);
                    if !owner.is_empty() {
                        let message = format!("GPU surface {name} is registered by the primary and owned by module {owner}");
                        if !production(compat) {
                            return Err(message);
                        }
                        eprintln!("{message}");
                    }
                }
            }
            // Its pages go with the app's own once boot is done, while it is loaded.
            #[cfg(target_os = "android")]
            if let Ok(at) = abi.library.get::<*const ()>(b"gpu_load_headless") {
                crate::android::release_module_pages_too(*at as *const std::ffi::c_void);
                abi.pages = Some(*at as usize);
            }
            // Before either path: a headless world's look frames make a device too.
            agent_tier(&abi);
            if abi.rendered {
                #[cfg(windows)]
                for name in ["gpu_window_frame", "gpu_window_detach"] {
                    abi.library
                        .get::<*const ()>(name.as_bytes())
                        .map_err(|e| format!("GPU ABI {name}: {e}"))?;
                }
                for name in ["gpu_load", "gpu_readback", "gpu_seekable", "gpu_lifecycle"] {
                    abi.library
                        .get::<*const ()>(name.as_bytes())
                        .map_err(|e| format!("GPU ABI {name}: {e}"))?;
                }
                abi.load_device()?;
                abi.symbol::<unsafe extern "C" fn(bool)>(b"gpu_seekable")(
                    std::env::var("EXACT_AGENT").as_deref() == Ok("1"),
                );
            } else {
                // On Android the reader's windows take the device (`android::load`).
                #[cfg(not(target_os = "android"))]
                abi.symbol::<unsafe extern "C" fn()>(b"gpu_load_headless")();
            }
        }
        #[cfg(target_os = "android")]
        if load {
            android::load(&mut abi)?;
        }
        if load {
            if let Ok(register) = unsafe {
                abi.library
                    .get::<unsafe extern "C" fn(Option<extern "C" fn()>)>(b"gpu_on_wake")
            } {
                unsafe { register(Some(wake::surface_woken)) };
                abi.wake_registered = true;
            }
        }
        Ok(abi)
    }

    fn reduced_motion(&self, reduce: bool) -> bool {
        if self.reduced_motion.replace(Some(reduce)) == Some(reduce) {
            return false;
        }
        // SAFETY: checked at load; gpu/src/native.rs declares this signature.
        unsafe { self.symbol::<unsafe extern "C" fn(bool)>(b"gpu_reduced_motion")(reduce) };
        true
    }
    fn load_device(&mut self) -> Result<(), String> {
        if unsafe { self.symbol::<unsafe extern "C" fn() -> u32>(b"gpu_load")() } != 0 {
            return Err(self.error().unwrap_or("GPU initialization failed".into()));
        }
        self.device_loaded = true;
        Ok(())
    }
    // SAFETY: all callers supply the signature declared by gpu/src/native.rs.
    unsafe fn symbol<T: Copy>(&self, name: &'static [u8]) -> T {
        const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<usize>()) };
        let cached = self.symbols.borrow().get(name).copied();
        let address = cached.unwrap_or_else(|| {
            let address =
                *unsafe { self.library.get::<usize>(name) }.expect("validated module ABI");
            self.symbols.borrow_mut().insert(name, address);
            address
        });
        // SAFETY: a function pointer of the library, which outlives `self`'s
        // calls; `T` is pointer-sized (checked above) and the caller's
        // declared signature for it.
        unsafe { std::mem::transmute_copy::<usize, T>(&address) }
    }
    fn frame_pending(&self, id: u32) -> bool {
        unsafe { self.symbol::<Read>(b"gpu_frame_pending")(id) != 0 }
    }
    fn frame_dirty(&self, id: u32, now: f64) -> bool {
        unsafe {
            self.symbol::<unsafe extern "C" fn(u32, f64) -> u32>(b"gpu_frame_dirty")(id, now) != 0
        }
    }
    fn lifecycle(&self, id: u32, code: u32) {
        // Android loads its device in `android::load`, without `rendered`; its
        // canvases' game audio pauses and resumes on this call.
        if self.rendered || self.device_loaded {
            // SAFETY: a device module exports gpu_lifecycle; id belongs to this module.
            unsafe { self.symbol::<unsafe extern "C" fn(u32, u32)>(b"gpu_lifecycle")(id, code) };
        }
    }
    fn bytes(&self, len: u32) -> Option<Vec<u8>> {
        if len == u32::MAX {
            return None;
        }
        if len as usize > LIMIT {
            *self.output_error.borrow_mut() = Some("surface output exceeds 256 MiB limit".into());
            return None;
        }
        if len == 0 {
            return Some(Vec::new());
        }
        // SAFETY: the ABI buffer is readable until the next call, copied now.
        Some(unsafe {
            let ptr = self.symbol::<unsafe extern "C" fn() -> *const u8>(b"gpu_out_ptr")();
            if ptr.is_null() {
                *self.output_error.borrow_mut() = Some("surface output has a null pointer".into());
                return None;
            }
            std::slice::from_raw_parts(ptr, len as usize).to_vec()
        })
    }
    fn read(&self, name: &'static [u8], id: u32) -> Option<Vec<u8>> {
        self.read_bounded(name, id, LIMIT)
    }
    fn read_bounded(&self, name: &'static [u8], id: u32, limit: usize) -> Option<Vec<u8>> {
        let length = unsafe { self.symbol::<Read>(name)(id) };
        if name == b"gpu_carry" && length == u32::MAX - 1 {
            return None;
        }
        if length as usize > limit && length < u32::MAX - 1 {
            *self.output_error.borrow_mut() = Some(format!(
                "surface output exceeds {} MiB limit",
                limit / (1024 * 1024)
            ));
            return None;
        }
        self.bytes(length)
    }
    fn text(&self, name: &'static [u8], id: u32, text: &str) -> u32 {
        unsafe { self.symbol::<Text>(name)(id, text.as_ptr(), text.len()) }
    }
    fn error(&self) -> Option<String> {
        if let Some(error) = self.output_error.borrow_mut().take() {
            return Some(error);
        }
        let n = unsafe { self.symbol::<unsafe extern "C" fn() -> u32>(b"gpu_error")() };
        if n == 0 {
            return None;
        }
        match self.bytes(n) {
            Some(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
            None => Some(
                self.output_error
                    .borrow_mut()
                    .take()
                    .unwrap_or("invalid surface error output".into()),
            ),
        }
    }
    fn agent(&self, id: u32, q: &Value) -> Value {
        let n = self.text(b"gpu_agent", id, &q.to_string());
        let bytes = self.bytes(n);

        if let Some(error) = self.error() {
            return json!({"error":error});
        }
        bytes
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null)
    }
    fn destroy(&self, id: u32) {
        unsafe { self.symbol::<unsafe extern "C" fn(u32)>(b"gpu_destroy")(id) }
    }
}
impl Drop for Abi {
    fn drop(&mut self) {
        // Unregistered before the library closes, after this body: the page release reads a
        // library's headers under the lock this takes.
        #[cfg(target_os = "android")]
        if let Some(at) = self.pages {
            crate::android::release_module_pages_no_more(at as *const std::ffi::c_void);
        }
        // A refused Android initialization permits no teardown export (LLP 1009 D11).
        #[cfg(any(target_os = "android", all(test, unix)))]
        if !self.initialized {
            return;
        }
        if self.wake_registered {
            if let Ok(register) = unsafe {
                self.library
                    .get::<unsafe extern "C" fn(Option<extern "C" fn()>)>(b"gpu_on_wake")
            } {
                unsafe { register(None) };
            }
        }
        // A missing symbol can occur during validation of an older artifact.
        if let Ok(unload) = unsafe { self.library.get::<unsafe extern "C" fn()>(b"gpu_unload") } {
            unsafe { unload() };
        }
    }
}
fn module_path(
    default: &std::path::Path,
    compat: &Value,
    override_path: Option<PathBuf>,
) -> PathBuf {
    // A development build's own development module (LLP 1024 D5): never a
    // production one's, whatever its card says.
    if compat["embedded"]["gpu"]["trust"] == "development" && !production(compat) {
        if let Some(path) = override_path {
            return path;
        }
    }
    default.to_path_buf()
}
/// Whether `compat` is a production build's (`exact_runner::delivery::production`).
fn production(compat: &Value) -> bool {
    exact_runner::delivery::production(&compat.to_string())
}
/// The baked identity of `artifact`: "" the primary's, else a declared
/// module's (LLP 1009 D6), one signed digest each.
fn gpu_card<'a>(compat: &'a Value, artifact: &str) -> &'a Value {
    if artifact.is_empty() {
        &compat["embedded"]["gpu"]
    } else {
        &compat["embedded"]["gpuModules"][artifact]
    }
}
/// The artifact that owns surface `name`: the declared module that lists it, else "".
fn artifact_of(compat: &Value, name: &str) -> String {
    let owns = |(_, names): &(&String, &Value)| {
        names
            .as_array()
            .is_some_and(|n| n.iter().any(|n| n == name))
    };
    compat["inputs"]["gpuModules"]
        .as_object()
        .and_then(|modules| modules.iter().find(owns))
        .map(|(module, _)| module.clone())
        .unwrap_or_default()
}
mod digest;
use digest::verify_module;

#[derive(Clone)]
pub(crate) struct ControlBinding {
    pub(crate) view: Option<u32>,
    surface: u32,
    generation: u32,
    name: String,
    offset: (f32, f32),
}
struct Canvas {
    id: u32,
    name: String,
    /// The artifact that created it (LLP 1009 D6): "" the primary.
    artifact: String,
    owner: bool,
    performance: bool,
    since: u64,
    held: BTreeSet<String>,
    restored_controls: Option<Vec<Value>>,
    restore_error: Option<String>,
    restore_input: bool,
    restore_bytes: Option<std::sync::Arc<[u8]>>,
    restore_logged: bool,
    /// The picture of its children last given to it (`gpu_texture`), which dies with it.
    uploaded: Option<std::sync::Arc<tiny_skia::Pixmap>>,
}
impl Canvas {
    fn finish_restore(&mut self, error: Option<String>, state: Option<&Value>) -> Option<String> {
        if !self.restore_input {
            return None;
        }
        if let Some(error) = error {
            let error = format!(
                "restore refused: {}",
                error.strip_prefix("restore refused: ").unwrap_or(&error)
            );
            self.restore_error = Some(error.clone());
            self.restore_input = false;
            return Some(error);
        }
        if let Some(state) = state.filter(|s| s["world"]["restored"] == true) {
            self.held = state["world"]["input"]["forwarded"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            self.restored_controls = Some(
                state["world"]["input"]["controlContacts"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default(),
            );
            self.restore_input = false;
            self.restore_bytes = None;
        }
        None
    }
}
#[derive(Default)]
pub(crate) struct Surfaces {
    #[cfg(target_os = "macos")]
    pub(crate) apple_layer: Option<exact_ink::device::apple::Layer>,
    #[cfg(target_os = "macos")]
    pub(crate) apple_boot: Option<apple::Boot>,
    #[cfg(windows)]
    window_layers: Option<window::Layers>,
    #[cfg(windows)]
    window_artifact: Option<String>,
    #[cfg(windows)]
    window_owner: Option<exact_ink::device::d3d11::Window>,
    #[cfg(windows)]
    pub(crate) direct_window: Option<window::DirectWindow>,
    #[cfg(windows)]
    pub(crate) startup_device: Option<window::Startup>,
    /// A hidden window's hardware device, reopened by its next show.
    #[cfg(windows)]
    pub(crate) hidden_device: Option<exact_ink::device::d3d11::Hidden>,
    #[cfg(windows)]
    pub(crate) preparing_device: Option<Result<exact_ink::device::d3d11::Startup, String>>,
    /// Each opened artifact by name, "" the primary; each is tried once.
    abis: BTreeMap<String, Abi>,
    attempted: BTreeSet<String>,
    /// Updates the next sync binds before the runner's (`Presenter::hold_published_bindings`).
    queued: Vec<exact_runner::SurfaceUpdate>,
    canvases: BTreeMap<u32, Canvas>,
    defer_readback: bool,
    drawn_sizes: BTreeMap<u32, (f32, f32)>,
    rested_pixels: BTreeMap<u32, (u32, f32, f32, f32)>,
    performance_due: Option<std::time::Instant>,
    edits_admitted: bool,
    restore: Option<Result<std::sync::Arc<[u8]>, String>>,
    restore_read: bool,
    pub(crate) error: Option<String>,
    work: Vec<RequestOut>,
    /// Canvas captures, served once this turn's 2D lists are applied.
    pub(crate) captures: Vec<RequestOut>,
    outcomes: Vec<(u64, Outcome)>,
    /// Records taken after a frame presented, for the next sync (`owe_records`).
    owed: Vec<(String, String)>,
    /// The canvas pointer's last event (canvas, viewport point), for its motion.
    pointer: Option<(u32, f32, f32)>,
    /// The device's motion for the next canvas pointer event, when it has one.
    motion: Option<(f32, f32)>,
    /// The secondary, middle, back and forward buttons held (`PointerEvent.buttons` bits).
    pub(crate) aux: u32,
    /// The canvas their first press went to: it hears their release wherever
    /// the pointer is, as the web's pointer capture.
    aux_canvas: Option<u32>,
    /// The agent is driving: its taps and contacts are a finger's.
    finger: bool,
    // postMessage events waiting for a live canvas of their surface name.
    posts: BTreeMap<String, Vec<Value>>,
    // Independent lifecycle causes; also applied before a newly mounted surface
    // can bind or render, including replacement while the window is suspended.
    pub(crate) hidden: bool,
    interrupted: bool,
    /// Windows readers gave canvases, by view (Android).
    #[cfg(target_os = "android")]
    windows: BTreeMap<u32, android::Window>,
    #[cfg(any(target_os = "android", test))]
    fingers: fingers::Fingers,
    pub(crate) haptics: crate::surface_haptics::Haptics,
}
/// Posts held per surface name until a canvas of that name is live; past it a
/// post is dropped and logged. The same bound and rule on every host.
/// Web: glue.js POST_BOUND (gpu-glue.js reads it); Apple: Canvases.postBound.
pub(crate) const POST_BOUND: usize = 64;
impl Surfaces {
    pub(crate) fn reduced_motion(&self, reduce: bool) -> bool {
        let mut changed = false;
        for abi in self.abis.values() {
            changed |= abi.reduced_motion(reduce);
        }
        changed
    }

    fn lifecycle(&mut self, hidden: bool, interrupted: bool) {
        for canvas in self.canvases.values() {
            let abi = &self.abis[&canvas.artifact];
            if self.hidden != hidden {
                abi.lifecycle(canvas.id, u32::from(!hidden));
            }
            if self.interrupted != interrupted {
                abi.lifecycle(canvas.id, if interrupted { 2 } else { 3 });
            }
        }
        self.hidden = hidden;
        self.interrupted = interrupted;
    }
    fn initial_lifecycle(&self, abi: &Abi, id: u32) {
        if self.hidden {
            abi.lifecycle(id, 0);
        }
        if self.interrupted {
            abi.lifecycle(id, 2);
        }
    }

    pub(crate) fn enqueue(&mut self, request: RequestOut, admitted: &str) {
        if let Some(SurfaceRequest::Canvas { .. }) = request.request.surface.as_deref() {
            return self.captures.push(request);
        }
        let oversized = matches!(
            request.request.surface.as_deref(),
            Some(SurfaceRequest::Restore { bytes, .. }) if bytes.len() > MAX_HOST_WORK_BYTES
        );
        if let Some(message) = oversized
            .then(|| "surface restore exceeds 16 MiB".to_string())
            .or_else(|| request.request.check_surface_grant(admitted).err())
        {
            self.outcomes.push((
                request.ticket,
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message,
                },
            ));
        } else {
            self.work.push(request);
        }
    }

    pub(crate) fn take_outcomes(&mut self) -> Vec<(u64, Outcome)> {
        std::mem::take(&mut self.outcomes)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn has_pending_requests(&self) -> bool {
        !self.captures.is_empty() || !self.work.is_empty() || !self.outcomes.is_empty()
    }

    fn sync<D: DataSource>(
        &mut self,
        host: &mut Host<D>,
        compat: &str,
        assets: &crate::image::Assets,
    ) -> bool {
        self.reduced_motion(host.runner().viewport().preferences.reduced_motion);
        for c in self.canvases.values_mut() {
            let enabled = c.owner && host.runner().wants_canvas_performance(&c.name);
            if enabled != c.performance {
                c.performance = enabled;
                self.abis[&c.artifact].set_performance(c.id, enabled);
            }
        }
        if self.canvases.values().any(|c| c.performance) {
            self.performance_due
                .get_or_insert_with(std::time::Instant::now);
        } else {
            self.performance_due = None;
        }
        let mut changed = self.forward_owed(host);
        let dead: Vec<_> = self
            .canvases
            .keys()
            .copied()
            .filter(|id| host.kernel().node(*id).is_none())
            .collect();
        for view in dead {
            changed |= self.retire(view, host);
            #[cfg(target_os = "android")]
            self.windows.remove(&view);
        }
        let updates = self.take_updates(host);
        if updates.is_empty() && self.canvases.is_empty() && !self.work.is_empty() {
            self.outcomes.extend(self.work.drain(..).map(|request| {
                (
                    request.ticket,
                    Outcome::Failed {
                        kind: FailureKind::Refused,
                        message: "surface request has no live surface".into(),
                    },
                )
            }));
            return changed;
        }
        let compat: Value = if updates.is_empty() {
            Value::Null
        } else {
            crate::compat_json(compat).unwrap_or(Value::Null)
        };
        for artifact in updates.iter().map(|u| artifact_of(&compat, &u.name)) {
            if !self.attempted.insert(artifact.clone()) {
                continue;
            }
            // A module that is not there (no baked identity, no file) is
            // logged and its canvases stay Contract-painted (a99d55103); one
            // that is there and refuses (its ABI, its device, a shader pack,
            // LLP 1015.004) is the reply's error.
            let present = !absent(Abi::file(&compat, &artifact));
            let opened = Abi::open(&compat, &artifact).and_then(|mut abi| {
                let pack = abi.prepare_shaders(&compat, assets)?;
                abi.commit_shaders(pack)?;
                Ok(abi)
            });
            match opened {
                Ok(abi) => {
                    // Headless, a module recovers to "no device"; on Android it loaded one.
                    #[cfg(not(target_os = "android"))]
                    {
                        let length = unsafe {
                            abi.symbol::<unsafe extern "C" fn() -> u32>(b"gpu_recover")()
                        };
                        let report = abi
                            .bytes(length)
                            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
                        if !abi.rendered
                            && report.as_ref().is_none_or(|r| r["status"] != "no device")
                        {
                            self.error = Some("headless recovery did not report no device".into());
                            continue;
                        }
                    }
                    period::give(&abi);
                    abi.reduced_motion(host.runner().viewport().preferences.reduced_motion);
                    self.abis.insert(artifact, abi);
                }
                Err(e) => {
                    host.log(format!("surface module unavailable: {e}"));
                    if present {
                        self.error = Some(e);
                    }
                }
            }
        }
        if self.abis.is_empty() {
            if !self.attempted.is_empty() {
                self.outcomes.extend(self.work.drain(..).map(|request| {
                    (
                        request.ticket,
                        Outcome::Failed {
                            kind: FailureKind::Unsupported,
                            message: "surface module unavailable".into(),
                        },
                    )
                }));
            }
            return changed;
        };
        for update in updates {
            let artifact = artifact_of(&compat, &update.name);
            if self
                .canvases
                .get(&update.view)
                .is_some_and(|c| c.name != update.name)
            {
                changed |= self.retire(update.view, host);
            }
            let Some(abi) = self.abis.get(&artifact) else {
                continue;
            };
            if !self.canvases.contains_key(&update.view) {
                let id = unsafe {
                    abi.symbol::<unsafe extern "C" fn(*const u8, usize) -> u32>(
                        b"gpu_create_painted",
                    )(update.name.as_ptr(), update.name.len())
                };
                if id == 0 {
                    self.error = abi.error();
                    continue;
                }
                let roots = host.app_roots().unwrap_or_else(crate::picker::roots);
                if !abi.storage(id, &roots) {
                    host.log(format!(
                        "surface {}: storage: {}",
                        update.name,
                        abi.error().unwrap_or_else(|| "paths unavailable".into())
                    ));
                }
                self.initial_lifecycle(abi, id);
                let owner = !self.canvases.values().any(|c| c.name == update.name);
                let performance = owner && host.runner().wants_canvas_performance(&update.name);
                if performance {
                    abi.set_performance(id, true);
                    self.performance_due
                        .get_or_insert_with(std::time::Instant::now);
                }
                if !owner {
                    host.log(format!(
                        "surface {}: duplicate canvas cannot publish",
                        update.name
                    ));
                }
                self.canvases.insert(
                    update.view,
                    Canvas {
                        id,
                        name: update.name.clone(),
                        artifact,
                        owner,
                        performance,
                        since: 0,
                        held: BTreeSet::new(),
                        restored_controls: None,
                        restore_error: None,
                        restore_input: false,
                        restore_bytes: None,
                        restore_logged: false,
                        uploaded: None,
                    },
                );
            }
            let c = self.canvases.get_mut(&update.view).unwrap();
            let values = update.arguments_json();
            size::give(abi, host, update.view, c.id, &update.name);
            let code = unsafe {
                abi.symbol::<unsafe extern "C" fn(u32, *const u8, usize, f64) -> u32>(
                    b"gpu_bind_at",
                )(c.id, values.as_ptr(), values.len(), host.now())
            };
            if code != 0 {
                self.error = abi.error();
                continue;
            }
            #[cfg(target_os = "android")]
            android::bound(abi, update.view, c.id);
            if !self.restore_read {
                self.restore_read = true;
                self.restore = std::env::var_os("EXACT_WORLD").map(|path| {
                    std::fs::metadata(&path)
                        .map_err(|e| e.to_string())
                        .and_then(|m| {
                            if m.len() > LIMIT as u64 {
                                Err("world carrier exceeds 256 MiB limit".into())
                            } else {
                                std::fs::read(path)
                                    .map(Into::into)
                                    .map_err(|e| e.to_string())
                            }
                        })
                });
            }
            if self.restore.is_some()
                && abi.agent(c.id, &json!({"op":"state"}))["world"].is_object()
            {
                let result = self.restore.take().unwrap().and_then(|bytes| {
                    let ok = unsafe {
                        abi.symbol::<unsafe extern "C" fn(u32, *const u8, usize, u32) -> bool>(
                            b"gpu_restore",
                        )(c.id, bytes.as_ptr(), bytes.len(), 0)
                    };
                    c.restore_bytes = Some(bytes);
                    if ok {
                        c.restore_input = true;
                        Ok(())
                    } else {
                        Err(abi.error().unwrap_or("surface refused save".into()))
                    }
                });
                if let Err(e) = result {
                    let e = format!(
                        "restore refused: {}",
                        e.strip_prefix("restore refused: ").unwrap_or(&e)
                    );
                    c.restore_error = Some(e.clone());
                    self.error = Some(e);
                }
            }
        }
        changed |= self.service_canvases(host, assets);
        let mut completed = Vec::new();
        for request in std::mem::take(&mut self.work) {
            let ticket = request.ticket;
            if !host
                .runner()
                .pending()
                .iter()
                .any(|(_, held)| *held == ticket)
            {
                continue;
            }
            let Some(surface) = request.request.surface else {
                continue;
            };
            let (name, restore) = match *surface {
                SurfaceRequest::Capture { name } => (name, None),
                SurfaceRequest::Restore { name, bytes } => (name, Some(bytes)),
                SurfaceRequest::Canvas { .. } => unreachable!("enqueue keeps captures apart"),
            };
            let matches: Vec<_> = self
                .canvases
                .iter()
                .filter(|(view, canvas)| {
                    canvas.name == name && host.kernel().node(**view).is_some()
                })
                .map(|(view, canvas)| (*view, canvas.id, canvas.artifact.clone()))
                .collect();
            if matches.len() != 1 {
                completed.push((
                    ticket,
                    Outcome::Failed {
                        kind: FailureKind::Refused,
                        message: format!(
                            "surface {name}: expected one live surface, found {}",
                            matches.len()
                        ),
                    },
                ));
                continue;
            }
            let (view, id, ref artifact) = matches[0];
            let abi = &self.abis[artifact];
            if let Some(bytes) = restore {
                let ok = unsafe {
                    abi.symbol::<unsafe extern "C" fn(u32, *const u8, usize, u32) -> bool>(
                        b"gpu_restore",
                    )(id, bytes.as_ptr(), bytes.len(), 0)
                };
                if !ok {
                    completed.push((
                        ticket,
                        Outcome::Failed {
                            kind: FailureKind::Refused,
                            message: abi
                                .error()
                                .unwrap_or_else(|| format!("surface {name}: restore refused")),
                        },
                    ));
                    continue;
                }
                let c = self.canvases.get_mut(&view).unwrap();
                if let Some(bytes) = abi.read(b"gpu_published", id).filter(|_| c.owner) {
                    let record = String::from_utf8_lossy(&bytes);
                    self.error = self
                        .error
                        .take()
                        .or(host.surface_record(&name, Some(&record)));
                    changed = true;
                }
                if let Some(bytes) = abi.read(b"gpu_messages", id) {
                    if let Ok(messages) = serde_json::from_slice::<Vec<String>>(&bytes) {
                        for message in messages.into_iter().filter(|m| {
                            m != "exact:audio" && !m.starts_with(crate::surface_haptics::PREFIX)
                        }) {
                            self.error = self.error.take().or(host.dispatch_at(
                                view,
                                Event::Message(message),
                                host.now(),
                            ));
                            changed = true;
                        }
                    }
                }
                completed.push((ticket, Outcome::Surface(SurfaceOutcome::Restored)));
            } else if let Some(bytes) = abi.read_bounded(b"gpu_carry", id, MAX_HOST_WORK_BYTES) {
                completed.push((ticket, Outcome::Surface(SurfaceOutcome::Captured(bytes))));
            } else {
                completed.push((
                    ticket,
                    Outcome::Failed {
                        kind: FailureKind::Unsupported,
                        message: abi
                            .error()
                            .unwrap_or_else(|| format!("surface {name}: carries no state")),
                    },
                ));
            }
        }
        self.outcomes.extend(completed);
        #[cfg(target_os = "android")]
        self.attach_windows();
        for abi in self.abis.values() {
            if let Some(error) = abi.error() {
                self.error = Some(error);
            }
        }
        changed
    }

    /// `postMessage(text, name)`: one message event for the live canvas of that
    /// surface name with the lowest view id, held until one is live. False when
    /// POST_BOUND posts already wait for the name (the post is dropped).
    pub(crate) fn post(&mut self, name: &str, event: Value) -> bool {
        let queue = self.posts.entry(name.into()).or_default();
        if queue.len() >= POST_BOUND {
            return false;
        }
        queue.push(event);
        self.deliver_posts();
        true
    }
    /// The surface name of canvas `view`.
    pub(crate) fn surface_of(&self, view: u32) -> Option<&str> {
        self.canvases.get(&view).map(|c| c.name.as_str())
    }
    /// The surface names of the canvases on the page.
    pub(crate) fn surface_names(&self) -> BTreeSet<&str> {
        self.canvases.values().map(|c| c.name.as_str()).collect()
    }
    /// Whether posts to `name` still wait for a canvas of it.
    pub(crate) fn waiting(&self, name: &str) -> bool {
        self.posts.contains_key(name)
    }
    /// Deliver held posts whose surface has a live canvas now, in order.
    pub(crate) fn deliver_posts(&mut self) {
        let names: Vec<String> = self.posts.keys().cloned().collect();
        for name in names {
            let view = self
                .canvases
                .iter()
                .filter(|(_, c)| c.name == name)
                .map(|(view, _)| *view)
                .min();
            if let Some(view) = view {
                for event in self.posts.remove(&name).unwrap_or_default() {
                    // A refusal (an oversized message) is the surface's error.
                    self.input(view, event);
                }
            }
        }
    }
    #[cfg(target_os = "android")]
    pub(crate) fn opaque(&self, view: u32) -> bool {
        self.canvases.get(&view).is_some_and(|c| unsafe {
            self.abis[&c.artifact].symbol::<Read>(b"gpu_presentation_flags")(c.id) == 3
        })
    }
    pub(crate) fn wants_input(&self, view: u32) -> bool {
        self.canvases.get(&view).is_some_and(|c| unsafe {
            self.abis[&c.artifact].symbol::<Read>(b"gpu_wants_input")(c.id) != 0
        })
    }
    fn input(&mut self, view: u32, event: Value) -> bool {
        if let Some(c) = self.canvases.get_mut(&view) {
            let code = event["code"].as_str().unwrap_or_default();
            if event["t"] == "key" && event["down"] == false && !c.held.contains(code) {
                return true;
            }
            let abi = &self.abis[&c.artifact];
            if abi.text(b"gpu_input", c.id, &event.to_string()) != 0 {
                self.error = abi.error();
                return false;
            }
            if event["t"] == "key" {
                if event["down"] == true {
                    c.held.insert(code.into());
                } else {
                    c.held.remove(code);
                }
            } else if event["t"] == "blur" {
                c.held.clear();
            }
            return true;
        }
        false
    }
}
impl<D: DataSource> Presenter<D> {
    /// `prefer gpu-tier`: the modules take the tier and remake their renderers.
    pub fn retier_surfaces(&mut self, code: u8, each: &[(String, u8)]) {
        self.surfaces.retier(code, each);
        self.dirty = true;
    }
    /// Presentation visibility and interruption, independent of saved simulation.
    pub fn surface_lifecycle(&mut self, hidden: bool, interrupted: bool) {
        self.surfaces.lifecycle(hidden, interrupted);
    }

    /// Settle mounted GPU surfaces after first pixel and forward their public state.
    pub fn sync_surfaces(&mut self) {
        self.sync_surfaces_with_canvas_tick(false);
    }

    pub(crate) fn sync_surfaces_with_canvas_tick(&mut self, canvas_frame: bool) {
        // The module's GPU tier is the page's (LLP 1139.003 D2).
        self.sync_tier();
        // A publication/message may change the canvas arguments or ask for another capture.
        // Drain to a fixed point; refuse an app feedback loop rather than hang the carrier.
        for turn in 0..16 {
            self.draw_and_capture_canvases(canvas_frame && turn == 0);
            let changed = self
                .surfaces
                .sync(&mut self.host, &self.compat, &self.assets);
            self.surfaces.deliver_posts();
            self.cancel_removed_controls();
            let outcomes = self.surfaces.take_outcomes();
            if !outcomes.is_empty() {
                let now = self.host.now();
                let completions = outcomes.into_iter().map(|(t, o)| (t, o, None)).collect();
                if let Some(error) = self.fulfill_outcomes(completions, now) {
                    self.surfaces.error = Some(error);
                }
                continue;
            }
            if !changed {
                // A module this turn opened has its tier: the page takes it before the sync ends.
                if self.surfaces.error.is_none() && self.sync_tier() {
                    continue;
                }
                return;
            }
            if let Some(e) = self.after_commit() {
                self.surfaces.error = Some(e);
            }
        }
        self.surfaces.error = Some("surface publication did not settle".into());
    }
    pub(crate) fn surface_input(&mut self, id: u32, event: Value) -> bool {
        self.input_surface(id)
            .is_some_and(|view| self.surfaces.input(view, event))
    }
    /// Wheel targets the painted canvas itself, not its focused/captured input
    /// owner or a child HUD element. A refused ABI delivery is still consumed.
    pub(crate) fn surface_wheel(
        &mut self,
        hit: Option<u32>,
        x: f32,
        y: f32,
        dx: f32,
        dy: f32,
        at: f64,
    ) -> bool {
        if self.surfaces.canvases.is_empty() {
            return false;
        }
        let Some(view) = hit.filter(|view| self.surfaces.wants_input(*view)) else {
            return false;
        };
        let Some((ox, oy, _, _)) = self.rect_of(view) else {
            return false;
        };
        let wheel = self.held_keys(json!({"t":"wheel","dx":dx,"dy":dy,"x":x-ox,"y":y-oy,"at":at}));
        if !self.surfaces.input(view, wheel) {
            self.surfaces
                .error
                .get_or_insert_with(|| "GPU surface refused wheel input".into());
        }
        true
    }
    pub(crate) fn surface_pointer(&mut self, id: u32, x: f32, y: f32, at: f64) -> Option<u32> {
        let view = self.input_surface(id)?;
        self.rect_of(view)?;
        for (phase, buttons) in [("down", 1), ("up", 0)] {
            self.canvas_pointer(view, phase, buttons, x, y, at);
        }
        Some(view)
    }
    /// One mouse pointer event to canvas `view`, at a viewport point, with
    /// the primary button's state. A held secondary or middle button joins
    /// it, and a primary down or up under one is a move, as the web's
    /// chorded buttons are.
    pub(crate) fn canvas_pointer(
        &mut self,
        view: u32,
        phase: &str,
        buttons: u32,
        x: f32,
        y: f32,
        at: f64,
    ) -> bool {
        let aux = self.surfaces.aux;
        let phase = if aux != 0 && matches!(phase, "down" | "up") {
            "move"
        } else {
            phase
        };
        self.send_canvas_pointer(view, phase, buttons | aux, x, y, at)
    }
    fn send_canvas_pointer(
        &mut self,
        view: u32,
        phase: &str,
        buttons: u32,
        x: f32,
        y: f32,
        at: f64,
    ) -> bool {
        let Some((ox, oy, _, _)) = self.rect_of(view) else {
            return false;
        };
        // Without the device's own, a move's motion is its position's change;
        // a down or up at a new point (the agent's, VNC's) is no motion, as the
        // web's pointerdown carries none.
        let (dx, dy) = match (self.surfaces.motion.take(), self.surfaces.pointer) {
            (Some(motion), _) => motion,
            (None, Some((last, lx, ly))) if last == view && phase == "move" => (x - lx, y - ly),
            _ => (0., 0.),
        };
        self.surfaces.pointer = Some((view, x, y));
        // The agent's hover is a mouse with nothing held, as everywhere; a
        // pen is a pen, above the screen or on it, as on the web.
        let hover = phase == "move" && buttons & 1 == 0;
        let kind = match self.pointer_kind() {
            _ if self.surfaces.finger && !hover => "touch",
            crate::presenter::PointerKind::Pen => "pen",
            _ if self.direct() && !hover => "touch",
            _ => "mouse",
        };
        let pointer = self.held_keys(json!({"t":"pointer","id":1,"phase":phase,"kind":kind,"buttons":buttons,"x":x-ox,"y":y-oy,"dx":dx,"dy":dy,"at":at}));
        self.surfaces.input(view, pointer)
    }
    /// `event` with the modifiers held, by the web's names.
    pub(crate) fn held_keys(&self, mut event: Value) -> Value {
        let held = self.modifiers();
        for (name, on) in [
            ("shiftKey", held.shift),
            ("ctrlKey", held.ctrl),
            ("altKey", held.alt),
            ("metaKey", held.meta),
        ] {
            event[name] = on.into();
        }
        event
    }
    /// The device's motion for the next canvas pointer event (evdev's
    /// relative axes), so mouse look continues past the screen's edge.
    pub fn raw_motion(&mut self, dx: f32, dy: f32) {
        self.surfaces.motion = Some((dx, dy));
    }
    pub(crate) fn agent_finger(&mut self, on: bool) {
        self.surfaces.finger = on;
    }
    pub(crate) fn contact_is_direct(&self) -> bool {
        self.direct() || self.surfaces.finger
    }
    pub(crate) fn has_raw_motion(&self) -> bool {
        self.surfaces.motion.is_some()
    }
    pub(crate) fn clear_raw_motion(&mut self) {
        self.surfaces.motion = None;
    }
    /// The secondary, middle, back or forward button at a viewport point: the canvas
    /// holding the contact, else the one under the pointer, sees it as the
    /// web does — the first button held is a down, the last released an up.
    /// True when it released a button the presenter still held: not for a
    /// press it never took, or one Escape or a lost pointer let go.
    pub fn pointer_aux(&mut self, bit: u32, down: bool, x: f32, y: f32, at: f64) -> bool {
        self.clear_cancelled_buttons(bit);
        if down {
            self.pressed |= bit;
            self.touched();
        } else {
            self.pressed &= !bit;
        }
        if bit == 8 && self.surfaces.aux & bit == 0 && self.select_mouse_back(down, at) {
            return !down;
        }
        if bit != 8 && self.surfaces.aux & bit == 0 && self.painted_menu_aux(bit, down, x, y) {
            return false;
        }
        let before = self.surfaces.aux;
        self.surfaces.aux = if down { before | bit } else { before & !bit };
        let after = self.surfaces.aux;
        if before == after {
            return false;
        }
        let held = self.contact_canvas();
        let captured = self.surfaces.aux_canvas.filter(|_| before != 0);
        let target = held.or(captured).or_else(|| self.hover_canvas(x, y));
        self.surfaces.aux_canvas = target.filter(|_| after != 0);
        let prevented = match target {
            // No canvas: the node under it holds the pointer for this button
            // too, as in a browser, `buttons` 2, 4, 8 or 16 (review b5-b 1).
            None => self.aux_pointer(before, after, x, y, at),
            Some(view) => {
                let primary = u32::from(held.is_some());
                let phase = match (before | primary, after | primary) {
                    (0, _) => "down",
                    (_, 0) => "up",
                    _ => "move",
                };
                self.send_canvas_pointer(view, phase, after | primary, x, y, at);
                false
            }
        };
        // A back or forward button's release steps history unless its
        // `pointerup` was prevented, as Chrome's does (LLP 1115.000 D5.5).
        let released = before & !after;
        if !prevented && released & 8 != 0 {
            self.system_back(at);
        }
        if !prevented && released & 16 != 0 {
            self.system_forward(at);
        }
        !down
    }
    /// A cancelled pointer (Escape, a lost device, a dropped report) holds no
    /// button: the canvas that heard the secondary or middle press hears a
    /// `cancel` unless `except` (the contact's canvas, cancelled by its caller).
    pub(crate) fn cancel_aux(&mut self, except: Option<u32>, at: f64) {
        let captured = self.surfaces.aux_canvas.take();
        self.surfaces.aux = 0;
        self.clear_painted_menu_aux();
        if let Some(view) = captured.filter(|v| Some(*v) != except) {
            let (x, y) = self.surfaces.pointer.map_or((0., 0.), |(_, x, y)| (x, y));
            self.send_canvas_pointer(view, "cancel", 0, x, y, at);
        }
    }
    /// The contact's canvas hears its `cancel` with no button held.
    pub(crate) fn cancel_canvas(&mut self, view: u32, x: f32, y: f32, at: f64) {
        self.send_canvas_pointer(view, "cancel", 0, x, y, at);
    }
    pub(crate) fn surface_request(&mut self, view: u32, mut q: Value) -> Value {
        let rect = self.rect_of(view);
        let Some(c) = self.surfaces.canvases.get_mut(&view) else {
            return json!({"unavailable":true,"device":false});
        };
        let abi = &self.surfaces.abis[&c.artifact];
        q["now"] = self.host.now().into();
        if let Some((x, y, w, h)) = rect.filter(|r| r.2 > 0. && r.3 > 0.) {
            q["width"] = w.into();
            q["height"] = h.into();
            if let Some(v) = q["x"].as_f64() {
                q["x"] = (v - f64::from(x)).into();
            }
            if let Some(v) = q["y"].as_f64() {
                q["y"] = (v - f64::from(y)).into();
            }
        }
        if q["op"] == "screenshot" && q["form"] != "look" {
            if q["form"] != "save" {
                return json!({"unavailable":true,"device":false,"reason":"canvas pixels require a device"});
            }
            let state = abi.agent(c.id, &json!({"op":"state","now":self.host.now()}));
            return match abi.read(b"gpu_carry", c.id) {
                Some(bytes) => {
                    json!({"bytes":bytes.len(),"data":base64::engine::general_purpose::STANDARD.encode(&bytes),"tick":state["world"]["tick"],"hash":state["world"]["hash"]})
                }
                None => {
                    json!({"error":abi.error().unwrap_or_else(|| "surface carries no state".into())})
                }
            };
        }
        if q["op"] == "logs" {
            q["since"] = if q["all"] == true { 0 } else { c.since }.into();
        }
        let mut r = abi.agent(c.id, &q);
        if q["op"] == "state" && r["entities"].is_array() {
            self.surfaces.edits_admitted |= r["developmentEdits"] == true;
            r["sessionDevelopmentEdits"] = self.surfaces.edits_admitted.into();
        }
        if q["op"] == "logs" {
            r["dropped"] = r["from"]
                .as_u64()
                .unwrap_or(0)
                .saturating_sub(q["since"].as_u64().unwrap_or(0))
                .into();
            c.since = r["next"].as_u64().unwrap_or(c.since);
            if !c.restore_logged {
                if let Some(e) = c.restore_error.as_ref() {
                    if let Some(lines) = r.get_mut("lines").and_then(Value::as_array_mut) {
                        lines.push(e.clone().into());
                        c.restore_logged = true;
                    }
                }
            }
        }
        if let Some(world) = r.get_mut("world").and_then(Value::as_object_mut) {
            self.surfaces.edits_admitted |=
                world.get("developmentEdits") == Some(&Value::Bool(true));
            world.insert(
                "sessionDevelopmentEdits".into(),
                self.surfaces.edits_admitted.into(),
            );
            world.insert("canvas".into(), view.into());
            world.insert("device".into(), false.into());
            if let Some(e) = &c.restore_error {
                world.insert("restoreError".into(), e.clone().into());
            }
        }
        if let Some(visible) = r
            .pointer_mut("/entity/visible")
            .and_then(Value::as_object_mut)
        {
            visible.insert("occluded".into(), json!({"unavailable":true}));
        }
        if let Some((x, y, _, _)) = rect {
            if let Some(b) = r
                .pointer_mut("/entity/screen")
                .and_then(Value::as_object_mut)
            {
                for (key, offset) in [("x", x), ("y", y)] {
                    if let Some(v) = b.get(key).and_then(Value::as_f64) {
                        b.insert(key.into(), (v + f64::from(offset)).into());
                    }
                }
            }
        }
        r
    }
    pub(crate) fn worlds(&mut self, q: Value) -> Vec<Value> {
        let views: Vec<_> = self.surfaces.canvases.keys().copied().collect();
        views
            .into_iter()
            .filter_map(|view| {
                let mut r = self.surface_request(view, q.clone());
                if r.is_null() {
                    return None;
                }
                if r["world"].is_object() {
                    r = r["world"].take();
                }
                self.surfaces.edits_admitted |= r["developmentEdits"] == true;
                r["sessionDevelopmentEdits"] = self.surfaces.edits_admitted.into();
                r["canvas"] = view.into();
                Some(r)
            })
            .collect()
    }
    pub(crate) fn merge_surfaces(&mut self, line: &str, reply: String) -> String {
        if self.surfaces.canvases.is_empty() && !self.surfaces.edits_admitted {
            return reply;
        }
        let q: Value = serde_json::from_str(line).unwrap_or(Value::Null);
        if !matches!(
            q["op"].as_str(),
            Some("tree" | "state" | "logs" | "screenshot")
        ) {
            return reply;
        }
        if q["entity"].is_string()
            || q["world"] == true
            || (q["op"] == "state" && q["id"].is_number())
        {
            return reply;
        }
        let mut r: Value = serde_json::from_str(&reply).unwrap_or(Value::Null);
        if r.get("error").is_some() {
            return reply;
        }
        match q["op"].as_str() {
            Some("tree") => {
                if let Some(nodes) = r["nodes"].as_array_mut() {
                    for row in nodes {
                        if let Some(view) = row["id"]
                            .as_u64()
                            .filter(|v| self.surfaces.canvases.contains_key(&(*v as u32)))
                        {
                            let w = self
                                .surface_request(view as u32, json!({"op":"tree","summary":true}));
                            if w["world"].is_object() {
                                row["world"] = w["world"].clone();
                            }
                        }
                    }
                }
            }
            Some("state") => {
                r["world"] = self
                    .worlds(json!({"op":"state","trace_export":q["trace_export"]}))
                    .into();
                r["sessionDevelopmentEdits"] = self.surfaces.edits_admitted.into();
            }
            Some("logs") => r["world"] = self.worlds(json!({"op":"logs","all":q["all"]})).into(),
            Some("screenshot")
                if self.surfaces.canvases.values().any(|canvas| {
                    self.surfaces
                        .abis
                        .get(&canvas.artifact)
                        .is_some_and(|abi| !abi.rendered)
                }) =>
            {
                r["note"] = "Contract painted; canvas rectangles are flat (no device)".into()
            }
            _ => {}
        }
        r.to_string()
    }
}

#[cfg(test)]
#[path = "surface_controls_tests.rs"]
mod control_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{compile_fixture, hide_placement_child, module_digest, placement_fixture};

mod retire;
pub(crate) mod tier;
use tier::agent_tier;
