//! GPU canvases that present, on Android (LLP 1009 on the Canvas host,
//! LLP 1076): the module loads with a device, a canvas is made as on Linux
//! (headless, so its binding and assets run unchanged) and is given the
//! window its reader's view makes for it (`gpu_attach`); each frame the host
//! renders and flushes every attached canvas that has something to draw
//! ([`super::retry::Rest`]). Shader text (LLP 1030 D8) is the
//! app's `shaders/*.wgsl` under the asset root.
#![allow(unsafe_code)]
use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::{
    io::{Read as _, Write as _},
    os::{fd::AsRawFd, unix::net::UnixStream},
    sync::OnceLock,
};

#[path = "sensors.rs"]
pub(crate) mod sensors;

/// The module's native library directory: `current_exe` is the zygote's.
pub(super) fn library_dir() -> Option<PathBuf> {
    std::env::var_os("EXACT_NATIVE_LIBS").map(|d| PathBuf::from(d).join("app"))
}

/// Load `abi` with a device. The shared loader registers its shader roster.
pub(super) fn load(abi: &mut Abi) -> Result<(), String> {
    agent_tier(abi);
    abi.load_device()?;
    unsafe {
        abi.symbol::<unsafe extern "C" fn(Option<extern "C" fn()>)>(b"gpu_on_acquire")(Some(
            acquired,
        ));
    }
    Ok(())
}

static ACQUIRE: OnceLock<(UnixStream, UnixStream)> = OnceLock::new();

pub(crate) fn acquire_fd() -> i32 {
    ACQUIRE
        .get_or_init(|| {
            let pair = UnixStream::pair().expect("canvas acquire wake");
            pair.0
                .set_nonblocking(true)
                .expect("nonblocking acquire reader");
            pair.1
                .set_nonblocking(true)
                .expect("nonblocking acquire writer");
            pair
        })
        .0
        .as_raw_fd()
}

extern "C" fn acquired() {
    if let Some(pair) = ACQUIRE.get() {
        let mut writer = &pair.1;
        let _ = writer.write(&[1]);
    }
}

impl<D: DataSource> Presenter<D> {
    pub(crate) fn has_window_canvases(&self) -> bool {
        !self.surfaces.windows.is_empty()
    }

    pub(crate) fn begin_display_frame(&mut self) {
        for window in self.surfaces.windows.values_mut() {
            window.awaiting_tick = false;
            window.retry.begin();
        }
    }

    pub(crate) fn render_starved(&mut self, running: bool) {
        if let Some(pair) = ACQUIRE.get() {
            let mut reader = &pair.0;
            let mut bytes = [0; 128];
            while reader.read(&mut bytes).is_ok_and(|n| n > 0) {}
        }
        if running {
            self.render_windows(true);
        }
    }
}

/// Start making the app's primary GPU module's device, on threads of
/// their own, while the host boots (LLP 1076): the canvas's first frame on
/// the host's thread loads the module (`gpu_load`, which takes the device)
/// without making one. Nothing when the app has no GPU module.
pub(crate) fn prepare(compat: &'static str) {
    // Set before the thread runs: no frame may open the module in between.
    PREPARING.store(true, Ordering::Release);
    let made = std::thread::Builder::new()
        .name("exact-gpu-open".into())
        .spawn(move || {
            let done = || PREPARING.store(false, Ordering::Release);
            let Ok(compat) = crate::compat_json(compat) else {
                return done();
            };
            if !gpu_card(&compat, "").is_object() {
                return done();
            }
            let Ok(abi) = Abi::open_as(&compat, "", false) else {
                return done();
            };
            // A module without it was built before it: it loads as it did.
            if unsafe { abi.library.get::<unsafe extern "C" fn()>(b"gpu_prepare") }.is_ok() {
                unsafe { abi.symbol::<unsafe extern "C" fn()>(b"gpu_prepare")() };
            }
            match unsafe {
                abi.library
                    .get::<unsafe extern "C" fn() -> u32>(b"gpu_prepared")
            } {
                Ok(ready) => PREPARED_FN.store(*ready as usize, Ordering::Release),
                Err(_) => done(),
            }
            // The library stays loaded (the host's own open finds it, and
            // PREPARED_FN stays callable), and nothing it made belongs to this
            // thread.
            std::mem::forget(abi);
        });
    if made.is_err() {
        PREPARING.store(false, Ordering::Release);
    }
}

/// [`prepare`] is still opening the module or making its device.
static PREPARING: AtomicBool = AtomicBool::new(false);
/// The module's `gpu_prepared`, once [`prepare`] opened it.
static PREPARED_FN: AtomicUsize = AtomicUsize::new(0);

/// Whether the device [`prepare`] makes is not ready yet: opening the module
/// now would wait for it. A host skips its canvases for the frame instead.
pub(crate) fn device_pending() -> bool {
    if !PREPARING.load(Ordering::Acquire) {
        return false;
    }
    let ready = PREPARED_FN.load(Ordering::Acquire);
    if ready == 0 {
        return true;
    }
    // SAFETY: the module's own `gpu_prepared`, from a library that is never
    // unloaded (prepare forgot its handle).
    let ready: unsafe extern "C" fn() -> u32 = unsafe { std::mem::transmute(ready) };
    if unsafe { ready() } == 1 {
        PREPARING.store(false, Ordering::Release);
        return false;
    }
    true
}

/// A window a reader gave a canvas's view: the `ANativeWindow`, its pixel
/// size, and whether the canvas has it. No window (0) is a canvas that
/// renders into buffers the reader draws itself ([`frames`]).
pub(crate) struct Window {
    window: usize,
    size: (u32, u32),
    pub(crate) attached: bool,
    awaiting_tick: bool,
    retry: super::retry::Retry,
    rest: super::retry::Rest,
}

/// A canvas's newest finished frame, for a reader on another thread: the
/// module's `[generation, slot, serial]` and a reference to the buffer.
struct BufferFrame {
    words: [u32; 3],
    buffer: usize,
}

impl Drop for BufferFrame {
    fn drop(&mut self) {
        // SAFETY: the reference `publish` acquired.
        unsafe { AHardwareBuffer_release(self.buffer as *mut _) };
    }
}

#[link(name = "android")]
extern "C" {
    fn AHardwareBuffer_acquire(buffer: *mut std::ffi::c_void);
    fn AHardwareBuffer_release(buffer: *mut std::ffi::c_void);
}

/// By canvas view: `None` once the module refused buffers (the reader gives
/// the canvas a window instead).
static FRAMES: std::sync::Mutex<BTreeMap<u32, Option<BufferFrame>>> =
    std::sync::Mutex::new(BTreeMap::new());

static PRESENTED: std::sync::Mutex<BTreeMap<u32, i32>> = std::sync::Mutex::new(BTreeMap::new());

/// A window target: -1 refused, 0 preparing, 2 complete frame submitted,
/// 1 first frame handed to the compositor, 3 explicitly empty.
pub fn window_ready(view: u32) -> i32 {
    PRESENTED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&view)
        .copied()
        .unwrap_or(0)
}

fn frames() -> std::sync::MutexGuard<'static, BTreeMap<u32, Option<BufferFrame>>> {
    FRAMES.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn bound(abi: &Abi, view: u32, id: u32) {
    if unsafe { abi.symbol::<Read>(b"gpu_presentation_flags")(id) } & 4 != 0 {
        discard_picture(view);
    }
}

fn discard_picture(view: u32) {
    let mut presented = PRESENTED.lock().unwrap_or_else(|e| e.into_inner());
    frames().remove(&view);
    presented.insert(view, 3);
}

/// What canvas `view` has to draw, from any thread: `Ok` its newest frame's
/// words and its buffer (an `AHardwareBuffer*` the caller now holds a
/// reference to when `take`, else null), `Err(false)` nothing yet,
/// `Err(true)` no buffers on this device.
pub fn buffer_frame(view: u32, take: bool) -> Result<([u32; 3], usize), bool> {
    match frames().get(&view) {
        Some(Some(f)) => {
            if take {
                // SAFETY: the map's own reference keeps it alive here.
                unsafe { AHardwareBuffer_acquire(f.buffer as *mut _) };
            }
            Ok((f.words, if take { f.buffer } else { 0 }))
        }
        Some(None) => Err(true),
        None => Err(false),
    }
}

impl Surfaces {
    /// Every canvas went with the replaced host. The windows stay the
    /// reader's, by view, until it detaches them: a new canvas at a window's
    /// view is attached to it. Until that canvas presents, the view is
    /// preparing again, so the reader covers it with its retained image and
    /// reads its status anew, and the old canvas's buffer is no frame of
    /// the new one's: its first, whose words may match, is published.
    pub(super) fn windows_replaced(&mut self) {
        let mut presented = PRESENTED.lock().unwrap_or_else(|e| e.into_inner());
        let mut frames = frames();
        for (view, w) in self.windows.iter_mut() {
            w.attached = false;
            frames.remove(view);
            presented.insert(*view, 0);
        }
    }

    /// Attach every window whose canvas exists and has not got it.
    pub(super) fn attach_windows(&mut self) {
        for (view, w) in self.windows.iter_mut() {
            let Some(c) = self.canvases.get(view).filter(|_| !w.attached) else {
                continue;
            };
            let abi = &self.abis[&c.artifact];
            if w.window == 0 {
                // A module built before buffers, or a device without them:
                // the reader hears, and gives the canvas a window.
                let made = unsafe {
                    abi.library
                        .get::<unsafe extern "C" fn(u32, u32, u32) -> u32>(b"gpu_attach_buffers")
                }
                .is_ok_and(|attach| unsafe { attach(c.id, w.size.0, w.size.1) } == 0);
                if made {
                    w.attached = true;
                } else {
                    let _ = abi.error();
                    frames().insert(*view, None);
                }
                continue;
            }
            let attach = unsafe {
                abi.symbol::<unsafe extern "C" fn(u32, *mut std::ffi::c_void, u32, u32) -> u32>(
                    b"gpu_attach",
                )
            };
            if unsafe { attach(c.id, w.window as *mut _, w.size.0, w.size.1) } == 0 {
                w.attached = true;
            } else {
                self.error = abi.error();
                PRESENTED
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(*view, -1);
            }
        }
    }

    /// Each buffered canvas's newest finished frame, where a reader on
    /// another thread finds it ([`buffer_frame`]). Whether one still has a
    /// complete frame to publish (the GPU finishes a frame after the turn
    /// that submitted it, so a canvas that asked for no further frame needs
    /// turns that only publish until it is out), and the views given a new
    /// one, whose records may now say `presented` (LLP 1009).
    fn publish_buffers(&mut self, only: Option<&BTreeSet<u32>>) -> (bool, Vec<u32>) {
        let (mut owed, mut handed) = (false, Vec::new());
        for (view, w) in &self.windows {
            if !w.attached || only.is_some_and(|views| !views.contains(view)) {
                continue;
            }
            let Some(c) = self.canvases.get(view) else {
                continue;
            };
            let abi = &self.abis[&c.artifact];
            let empty = unsafe { abi.symbol::<Read>(b"gpu_presentation_flags")(c.id) } & 4 != 0;
            if empty {
                discard_picture(*view);
                continue;
            }
            if w.window != 0 {
                if unsafe { abi.symbol::<Read>(b"gpu_seen")(c.id) } != 0 {
                    PRESENTED
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(*view, 1);
                }
                continue;
            }
            let mut words = [0u32; 3];
            let buffer = unsafe {
                abi.symbol::<unsafe extern "C" fn(u32, *mut u32) -> *mut std::ffi::c_void>(
                    b"gpu_buffer",
                )(c.id, words.as_mut_ptr())
            };
            owed |= unsafe { abi.symbol::<Read>(b"gpu_unpublished")(c.id) } != 0;
            if buffer.is_null() {
                continue;
            }
            PRESENTED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(*view, 0);
            let mut frames = frames();
            if frames
                .get(view)
                .is_some_and(|f| f.as_ref().is_some_and(|f| f.words == words))
            {
                continue;
            }
            // SAFETY: the module's ring keeps the buffer alive on this
            // thread; the map takes a reference of its own.
            unsafe { AHardwareBuffer_acquire(buffer) };
            frames.insert(
                *view,
                Some(BufferFrame {
                    words,
                    buffer: buffer as usize,
                }),
            );
            handed.push(*view);
        }
        (owed, handed)
    }

    fn detach(&mut self, view: u32) {
        frames().remove(&view);
        PRESENTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&view);
        if let (Some(w), Some(c)) = (self.windows.remove(&view), self.canvases.get(&view)) {
            if w.attached {
                let abi = &self.abis[&c.artifact];
                unsafe { abi.symbol::<unsafe extern "C" fn(u32)>(b"gpu_detach")(c.id) };
            }
        }
    }
}

impl<D: DataSource> Presenter<D> {
    /// The stream's decision uses the same fitted window and canvas instances
    /// as this paint; the reader does no geometry or module queries.
    pub(crate) fn sync_canvas_views(&mut self) {
        let frame = self.chrome().frame;
        let full = self
            .window()
            .is_some_and(|w| frame == [0.0, 0.0, w.size.0, w.size.1]);
        let canvases = self
            .surfaces
            .canvases
            .keys()
            .copied()
            .map(|id| (id, full && self.surfaces.opaque(id)))
            .collect();
        if self.brush.gpu_canvases != canvases {
            self.brush.gpu_canvases = canvases;
            self.repaint();
        }
    }

    /// A reader's window for canvas `view` (an `ANativeWindow` of `size`
    /// pixels, alive until [`Presenter::detach_window`]). Whether the view is
    /// a GPU canvas (a 2D canvas's window is never used).
    pub(crate) fn attach_window(
        &mut self,
        view: u32,
        window: usize,
        size: (u32, u32),
        live: bool,
    ) -> bool {
        self.surfaces.detach(view);
        PRESENTED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(view, 0);
        self.surfaces.windows.insert(
            view,
            Window {
                window,
                size,
                attached: false,
                awaiting_tick: live,
                retry: Default::default(),
                rest: Default::default(),
            },
        );
        self.surfaces.attach_windows();
        self.surfaces.canvases.contains_key(&view)
    }

    /// The window of `view` is going: the canvas presents nowhere until another.
    pub(crate) fn detach_window(&mut self, view: u32) {
        self.surfaces.detach(view);
    }

    /// Tick queued input and present the canvases that need a frame; whether any
    /// wants another frame.
    pub(crate) fn render_surfaces(&mut self, now: f64, vsync: bool) -> bool {
        if vsync {
            for surface in self.surfaces.drain_sensors() {
                let line = format!("sensor input {surface}: no live canvas took its samples");
                self.host_mut().log(line);
            }
        }
        let scale = self.brush.scale;
        let mut pending = self.surfaces.owes_records();
        let views: Vec<_> = self.surfaces.windows.keys().copied().collect();
        for view in views {
            let rect = self.rect_of(view);
            let window = self.surfaces.windows.get_mut(&view).unwrap();
            if vsync || rect.is_none() {
                window.retry.frame = rect.map(|(_, _, w, h)| (w, h, scale, now));
            } else if let Some((_, _, w, h)) = rect.filter(|_| window.attached) {
                // An input or UI turn can request the display callback. Only that
                // callback starts a frame, including the one a late drawable finishes.
                if let Some(c) = self.surfaces.canvases.get(&view) {
                    let abi = &self.surfaces.abis[&c.artifact];
                    pending |= window
                        .rest
                        .due(c.id, (w, h, scale), || abi.frame_pending(c.id))
                        || (window.window == 0
                            && unsafe { abi.symbol::<Read>(b"gpu_unpublished")(c.id) } != 0);
                }
            }
        }
        let wants = if vsync {
            self.render_windows(false)
        } else {
            pending
        };
        // A placement or opacity change repaints even while the page rests
        // (expo/exact#50; LLP 1133.039 D8).
        if self
            .surfaces
            .placements_moved(&self.host, &self.brush.placements)
        {
            self.repaint();
        }
        wants
    }

    fn render_windows(&mut self, retry: bool) -> bool {
        let mut wants = false;
        let mut service = false;
        let mut flush = BTreeSet::new();
        let mut submitted = BTreeMap::<String, Vec<(u32, u32)>>::new();
        let mut recorded = BTreeSet::new();
        let views: Vec<(u32, bool)> = self
            .surfaces
            .windows
            .iter()
            .filter(|(_, w)| w.attached)
            .map(|(v, w)| (*v, w.window == 0))
            .collect();
        let (vw, vh) = self.viewport();
        for (view, buffered) in views {
            let window = &self.surfaces.windows[&view];
            // Attaching a target wakes an idle owner between ticks. Its first draw needs its own display facts.
            if window.awaiting_tick {
                wants = true;
                continue;
            }
            let Some((w, h, scale, now)) = window.retry.frame else {
                continue;
            };
            if retry {
                let Some(c) = self.surfaces.canvases.get(&view) else {
                    continue;
                };
                let abi = &self.surfaces.abis[&c.artifact];
                let starved = unsafe { abi.symbol::<Read>(b"gpu_starved")(c.id) } != 0;
                let landed = unsafe { abi.symbol::<Read>(b"gpu_landed")(c.id) } != 0;
                if !window.retry.eligible(buffered, starved, landed) {
                    continue;
                }
            }
            let (x, y, _, _) = if retry {
                (0., 0., w, h)
            } else {
                let Some(rect) = self.rect_of(view) else {
                    continue;
                };
                rect
            };
            // A canvas with a window stops when its view is not drawn (the
            // compositor takes no frame, so none can be acquired). One with
            // buffers has no such word: it draws while it is in the viewport,
            // or just outside (its box is the last paint's, which a scroll
            // has moved since).
            if buffered
                && (y + h < -0.05 * vh || y > 1.05 * vh || x + w < -0.05 * vw || x > 1.05 * vw)
            {
                continue;
            }
            let Some(c) = self.surfaces.canvases.get(&view) else {
                continue;
            };
            let abi = &self.surfaces.abis[&c.artifact];
            if !self.surfaces.windows[&view]
                .rest
                .due(c.id, (w, h, scale), || {
                    service |= abi.frame_pending(c.id);
                    abi.frame_dirty(c.id, now)
                })
            {
                wants |= abi.frame_pending(c.id);
                continue;
            }
            // Under its frame-rate cap (`Surface::max_fps`), a canvas skips
            // the frames before its deadline and asks for the next.
            let due = unsafe { abi.symbol::<unsafe extern "C" fn(u32, f64) -> u32>(b"gpu_due") };
            if !retry && unsafe { due(c.id, now) } == 0 {
                wants = true;
                continue;
            }
            let render = unsafe {
                abi.symbol::<unsafe extern "C" fn(u32, f32, f32, f32, f64) -> u32>(b"gpu_render")
            };
            let result = unsafe { render(c.id, w, h, scale, now) };
            service |= result == 0;
            match result {
                1 => wants = true,
                2 => self.surfaces.error = abi.error(),
                _ => {}
            }
            let starved = unsafe { abi.symbol::<Read>(b"gpu_starved")(c.id) } != 0;
            let window = self.surfaces.windows.get_mut(&view).unwrap();
            window.retry.recorded((w, h, scale, now), starved);
            window.rest.rendered(c.id, (w, h, scale), result);
            if result == 0 {
                self.surfaces.drawn_sizes.insert(view, (w, h));
            }
            if result != 2 && !starved {
                recorded.insert(view);
            }
            if result != 2 && !buffered && !starved {
                submitted
                    .entry(c.artifact.clone())
                    .or_default()
                    .push((view, c.id));
            }
            flush.insert(c.artifact.clone());
        }
        for artifact in flush {
            let abi = &self.surfaces.abis[&artifact];
            if unsafe { abi.symbol::<unsafe extern "C" fn() -> u32>(b"gpu_flush")() } != 0 {
                self.surfaces.error = abi.error();
            } else if let Some(views) = submitted.get(&artifact) {
                let mut presented = PRESENTED.lock().unwrap_or_else(|e| e.into_inner());
                for &(view, id) in views {
                    if presented.get(&view) == Some(&0)
                        && unsafe { abi.symbol::<Read>(b"gpu_seen")(id) } != 0
                    {
                        presented.insert(view, 2);
                    }
                }
            }
        }
        let (owed, handed) = self.surfaces.publish_buffers(retry.then_some(&recorded));
        // A frame just flushed, or a buffer just handed to the reader, may be
        // its canvas's first presented one.
        self.surfaces
            .owe_records(recorded.iter().copied().chain(handed));
        if service && !retry {
            self.sync_surfaces();
            wants |= self.surfaces.windows.iter().any(|(view, window)| {
                window.attached
                    && window.retry.frame.is_some()
                    && self
                        .surfaces
                        .canvases
                        .get(view)
                        .is_some_and(|c| self.surfaces.abis[&c.artifact].frame_pending(c.id))
            });
        }
        wants || owed || self.surfaces.owes_records()
    }
}
