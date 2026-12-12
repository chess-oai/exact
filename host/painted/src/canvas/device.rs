//! The device, from the reader (LLP 1115.001 D3): its settings in one call,
//! its window and the system's raw insets in another, each before the host
//! boots and again, whole, on every change. What the reader said last is
//! kept for the process, so a host that boots after the calls is laid out
//! in that window with those settings before its first frame is recorded,
//! and nothing is ever painted without them.
//!
//! The reader pads nothing itself (D3.3). The presenter decides where the
//! page is in the window ([`crate::presenter::Presenter::fit_window`]), and
//! the reader asks for that, with the colour behind the page and the
//! scheme its bar icons follow ([`CanvasHost::chrome`]).

#[cfg(target_os = "android")]
use super::CanvasHost;
use crate::presenter::Chrome;
#[cfg(target_os = "android")]
use crate::presenter::{Device, Window};
#[cfg(target_os = "android")]
use exact_runner::DataSource;

/// A window as the reader tells it: its size in pixels, the pixels a point,
/// and four insets in pixels (top, right, bottom, left) each for the system
/// bars, the display cutout, the software keyboard and the system's gestures.
#[cfg(target_os = "android")]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Told {
    /// Width and height, pixels.
    pub size: (u32, u32),
    /// Pixels a point: the display's density.
    pub scale: f32,
    /// Four insets each for bars, cutout, keyboard and gestures, then the
    /// folding feature's state, separating axis and bounds (LLP 1078 D11).
    pub geometry: [i32; 20],
}

#[cfg(target_os = "android")]
impl Told {
    /// The window in points.
    fn window(&self) -> Window {
        let side = |at: usize| -> [f32; 4] {
            std::array::from_fn(|i| self.geometry[at * 4 + i].max(0) as f32 / self.scale)
        };
        Window {
            size: (
                self.size.0 as f32 / self.scale,
                self.size.1 as f32 / self.scale,
            ),
            bars: side(0),
            cutout: side(1),
            keyboard: side(2),
            gestures: side(3),
        }
    }

    /// The viewport a page that does not ask for the window's edges is laid
    /// out in, points: what a host boots at, since most pages do not ask
    /// (one that does is laid out again once, when its root is known).
    pub(super) fn inside(&self) -> (f32, f32) {
        let w = self.window();
        let safe: [f32; 4] = std::array::from_fn(|i| w.bars[i].max(w.cutout[i]));
        (
            (w.size.0 - safe[1] - safe[3]).max(1.0),
            (w.size.1 - safe[0] - safe[2]).max(1.0),
        )
    }
}

/// The device settings and secondary-pointer reading the reader last told,
/// kept together so boot and adoption never observe a torn pair.
#[cfg(target_os = "android")]
struct Configured {
    device: Option<Device>,
    fine_pointer: u8,
}

#[cfg(target_os = "android")]
static CONFIGURED: std::sync::Mutex<Configured> = std::sync::Mutex::new(Configured {
    device: None,
    fine_pointer: 0,
});
#[cfg(target_os = "android")]
static WINDOW: std::sync::Mutex<Option<Told>> = std::sync::Mutex::new(None);

/// Keep `device` and `fine_pointer` together for the host that boots or adopts
/// next (the reader's `configure`, from any thread; a running host is told on
/// its own by [`CanvasHost::configure`]).
#[cfg(target_os = "android")]
pub fn configure(device: &Device, fine_pointer: u8) {
    let mut state = CONFIGURED.lock().unwrap_or_else(|e| e.into_inner());
    state.device = Some(device.clone());
    state.fine_pointer = fine_pointer;
}

/// Keep the latest secondary pointer capability bits for the host that boots or
/// adopts next (`Native.finePointer`, from any thread).
#[cfg(target_os = "android")]
pub fn set_fine_pointer(extra: u8) {
    CONFIGURED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .fine_pointer = extra;
}

/// What the reader last said of the device and secondary pointer, atomically.
#[cfg(target_os = "android")]
pub(super) fn configured() -> (Option<Device>, u8) {
    let state = CONFIGURED.lock().unwrap_or_else(|e| e.into_inner());
    (state.device.clone(), state.fine_pointer)
}

/// Keep the window for the host that boots next (the reader's `window`,
/// from any thread; a running host is told on its own, by
/// [`CanvasHost::set_window`]).
#[cfg(target_os = "android")]
pub fn window(told: Told) {
    *WINDOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(told);
}

/// The window the reader last told, when it is `size` pixels at `scale`: a
/// reader that boots or adopts a host names the window it then has.
#[cfg(target_os = "android")]
pub(super) fn windowed(size: (u32, u32), scale: f32) -> Option<Told> {
    (*WINDOW.lock().unwrap_or_else(|e| e.into_inner()))
        .filter(|told| told.size == size && told.scale == scale)
}

/// What a host keeps of its reader's window.
#[cfg(target_os = "android")]
#[derive(Default)]
pub(super) struct Shell {
    /// Whether the reader tells its window: the presenter then places the
    /// page in it, and the view's own size is never told.
    told: bool,
    /// The chrome the reader was last given.
    chrome: Option<[i32; 6]>,
}

#[cfg(target_os = "android")]
impl<D: DataSource + Default> CanvasHost<D> {
    /// The device's settings and secondary-pointer reading changed, or are told
    /// for the first time: the presenter applies both in one preferences update
    /// ([`crate::presenter::Presenter::set_device_with_pointer`]). Discards an
    /// undelivered primed first frame when the device changed or a reader
    /// committed so the first draw paints with the current facts. Returns
    /// whether the report committed without refusal.
    #[cfg(target_os = "android")]
    pub fn configure(&mut self, device: &Device, fine_pointer: u8) -> bool {
        let (changed, error) = self.primed.configure(
            &mut self.p,
            &mut self.tracks,
            &mut self.presents,
            device,
            fine_pointer,
            || {
                self.painted = None;
                self.moved = 0;
                self.painted_once = false;
            },
        );
        let accepted = error.is_none();
        if let Some(e) = error {
            eprintln!("exact: device: {e}");
        }
        if changed {
            self.force = true;
        }
        accepted
    }

    /// Secondary pointer capability bits (`EXTRA_FINE`, `EXTRA_HOVER`; LLP
    /// 1069.000 D1); whether a reader committed
    /// ([`crate::presenter::Presenter::set_fine_pointer`]). Discards an
    /// undelivered primed first frame if a reader committed.
    pub fn set_fine_pointer(&mut self, extra: u8) -> bool {
        let (committed, error) = self.primed.set_fine_pointer(
            &mut self.p,
            &mut self.tracks,
            &mut self.presents,
            extra,
            || {
                self.painted = None;
                self.moved = 0;
                self.painted_once = false;
                self.force = true;
            },
        );
        if let Some(e) = error {
            eprintln!("exact: pointer: {e}");
        }
        committed
    }

    /// The window is `told`: its size, the display's density or an inset
    /// changed (a rotation, a resize, the keyboard, a bar shown or hidden).
    /// A new density is a new number of points for the same pixels, and
    /// every kept row is recorded again at it. The presenter lays the page
    /// out where the insets and its root put it.
    pub fn set_window(&mut self, told: Told) {
        if !(told.scale.is_finite() && told.scale > 0.0) || told.size.0 == 0 || told.size.1 == 0 {
            return;
        }
        self.shell.told = true;
        let scale_changed = told.scale != self.scale;
        let [.., state, axis, start, end] = told.geometry;
        let now = self.now();
        if let Some(e) = self.p.person_window(
            now,
            scale_changed.then_some(told.scale),
            (state, axis, [start, end].map(|px| px as f32 / told.scale)),
            told.window(),
        ) {
            eprintln!("exact: window: {e}");
        }
        self.fitted();
    }

    /// The software keyboard's bottom inset in pixels as its inset animation shows it, or a negative depth once it ends
    /// (LLP 1123 D7).
    pub fn set_keyboard_progress(&mut self, depth: i32) {
        self.p
            .set_keyboard_progress((depth >= 0).then(|| depth as f32 / self.scale));
    }

    /// LLP 1039 D11: IME animation / controlled drag started, or a late callback installed.
    pub fn keyboard_motion(
        &mut self,
        window_token: u64,
        generation: u64,
        late_install_unknown: bool,
    ) {
        self.p
            .android_keyboard_motion(window_token, generation, late_install_unknown);
    }

    /// LLP 1039 D11: dedicated resting IME inset sample queued FIFO behind `set_window`.
    pub fn keyboard_resting(
        &mut self,
        window_token: u64,
        generation: u64,
        ime_bottom_px: i32,
        seed_silent: bool,
    ) {
        if !(self.scale.is_finite() && self.scale > 0.0) {
            return;
        }
        let pts = ime_bottom_px.max(0) as f32 / self.scale;
        if self
            .p
            .android_keyboard_resting(window_token, generation, pts, seed_silent)
        {
            self.fitted();
            self.force = true;
        }
    }

    /// LLP 1039 D11: snapshot for Android `AgentDrive` `await keyboard` waiters.
    pub fn keyboard_wait_status(&self) -> [i32; 5] {
        self.p.keyboard_wait_status()
    }

    /// Before a paint: a commit may have changed what the root says of the
    /// window (`viewport-fit`, `interactive-widget`), or unblocked a refused window.
    pub(super) fn fit(&mut self) {
        if !self.shell.told {
            return;
        }
        let now = self.now();
        if let Some(e) = self.p.fit_window_at(Some(now)).1 {
            eprintln!("exact: window: {e}");
        }
        self.fitted();
    }

    /// The presenter placed the page: this host's scale and viewport are its.
    fn fitted(&mut self) {
        if self.p.brush.scale != self.scale {
            self.scale = self.p.brush.scale;
            self.force = true;
            crate::fields::rescale(self.scale);
        }
        let [_, _, w, h] = self.p.chrome().frame;
        if (w, h) != self.viewport {
            self.viewport = (w, h);
            self.force = true;
        }
    }

    /// The reader was made again: it has been given no chrome.
    pub(super) fn forget_chrome(&mut self) {
        self.shell.chrome = None;
    }

    /// What the reader draws around the page, when that is not what it was
    /// last given: where the page is in the window (x, y, width, height, in
    /// pixels), the colour behind it and in the edges it keeps out of
    /// (ARGB), and three bits. Bit 0 requests light navigation icons.
    /// Bit 1 requests light status bar icons. Bit 2 hides the
    /// system bars (LLP 1105 D7). `None` while nothing changed.
    pub fn chrome(&mut self) -> Option<[i32; 6]> {
        let mut now = pack_chrome(self.p.chrome(), self.scale);
        now[5] |= (self.p.development_status() & 0x7) << 3;
        now[5] |= i32::from(self.p.wants_keyboard_resting()) << 6;
        if self.shell.chrome == Some(now) {
            return None;
        }
        self.shell.chrome = Some(now);
        Some(now)
    }
}

/// The JNI array keeps six words; the bars have independent appearance bits
/// and a bit of their own for hiding.
fn pack_chrome(c: Chrome, scale: f32) -> [i32; 6] {
    let px = |v: f32| (v * scale).round() as i32;
    let [r, g, b, a] = c.background;
    [
        px(c.frame[0]),
        px(c.frame[1]),
        px(c.frame[2]),
        px(c.frame[3]),
        i32::from_be_bytes([a, r, g, b]),
        i32::from(c.navigation_light_icons)
            | (i32::from(c.status_light_icons) << 1)
            | (i32::from(c.bars_hidden) << 2),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_keeps_geometry_and_argb_and_packs_independent_bar_bits() {
        for (navigation_light_icons, status_light_icons, bars_hidden, flags) in [
            (false, false, false, 0),
            (true, false, false, 1),
            (false, true, false, 2),
            (true, true, false, 3),
            (false, false, true, 4),
            (true, true, true, 7),
        ] {
            let chrome = Chrome {
                frame: [1.25, 2.5, 100., 200.],
                background: [0x12, 0x34, 0x56, 0xff],
                dark: !navigation_light_icons,
                navigation_light_icons,
                status_light_icons,
                bars_hidden,
            };
            assert_eq!(
                pack_chrome(chrome, 2.),
                [3, 5, 200, 400, 0xff123456u32 as i32, flags]
            );
        }
    }
}
