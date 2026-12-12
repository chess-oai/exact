//! What the device's shell tells the presenter about the device and about
//! itself (LLP 1115.001 D3, D15): the Canvas host's reader on Android, and
//! an agent standing in for it.
use super::*;

/// The device's settings, whole (LLP 1115.001 D3.1): the shell tells them
/// once before the first frame and again, all of them, whenever one changes.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// Night mode: the system's scheme is dark.
    pub night: bool,
    /// The person's font scale: 1 unless they asked for larger or smaller text.
    pub font_scale: f32,
    /// Android's touch-exploration reading, a proxy for a screen reader (LLP 1039 D10).
    pub screen_reader: exact_runner::ScreenReader,
    /// Orientation of the display hosting the reader.
    pub orientation: Option<exact_runner::ScreenOrientation>,
    /// The first of the device's locales, a BCP 47 tag (`en-GB`).
    pub locale: String,
    /// That locale is laid out right to left.
    pub rtl: bool,
    /// The person's clock is the 24-hour one.
    pub hour24: bool,
    /// "Remove animations" is on.
    pub reduced_motion: bool,
    /// Bold text is on.
    pub bold_text: bool,
    /// High contrast is on.
    pub high_contrast: bool,
    /// The screen is touched with a finger, which cannot hover.
    pub touch: bool,
    /// The device is a television, driven by a remote's D-pad (LLP
    /// 1115.001.003 D2): no pointer at all.
    pub tv: bool,
    /// How far a finger moves before its contact is a drag and no longer a
    /// tap, in points (Android's scaled touch slop); 0 where the shell
    /// knows none, which keeps the shared one.
    pub touch_slop: f32,
    /// How the device writes a date and a time, in lines
    /// (`paint::dates::Dates::from_lines`); empty where the shell tells none.
    pub dates: String,
    /// The regional format (`time::Place::format_locale`): the locale with
    /// the hour cycle the person forces; empty, the locale, where none is.
    pub format_locale: String,
}

/// The root font size at a font scale of 1: CSS's `medium`.
const ROOT_FONT_SIZE: f64 = 16.0;

/// Physical device-owned preference fields whose last [`Presenter::set_device`]
/// commit was refused, kept per field so a later [`Presenter::set_fine_pointer`]
/// retry restores them before applying any pins still held at retry time.
#[cfg(any(target_os = "android", test))]
#[derive(Default)]
struct PendingDevice {
    orientation: Option<Option<exact_runner::ScreenOrientation>>,
    dark: Option<bool>,
    reduced_motion: Option<bool>,
    contrast: Option<exact_runner::Contrast>,
    bold_text: Option<bool>,
    screen_reader: Option<exact_runner::ScreenReader>,
    accessibility_text_size: Option<bool>,
    primary: Option<(exact_runner::Pointer, exact_runner::Hover)>,
}

#[cfg(any(target_os = "android", test))]
impl PendingDevice {
    fn diff(
        effective: exact_runner::Preferences,
        physical: exact_runner::Preferences,
        pin: Option<&crate::build_channel::Pin>,
    ) -> Self {
        Self {
            orientation: (physical.orientation != effective.orientation)
                .then_some(physical.orientation),
            dark: (physical.dark != effective.dark || pin.is_some_and(|p| p.dark.is_some()))
                .then_some(physical.dark),
            reduced_motion: (physical.reduced_motion != effective.reduced_motion)
                .then_some(physical.reduced_motion),
            contrast: (physical.contrast != effective.contrast
                || pin.is_some_and(|p| p.contrast.is_some()))
            .then_some(physical.contrast),
            bold_text: (physical.bold_text != effective.bold_text).then_some(physical.bold_text),
            screen_reader: (physical.screen_reader != effective.screen_reader)
                .then_some(physical.screen_reader),
            accessibility_text_size: (physical.accessibility_text_size
                != effective.accessibility_text_size)
                .then_some(physical.accessibility_text_size),
            primary: ((physical.pointer, physical.hover) != (effective.pointer, effective.hover))
                .then_some((physical.pointer, physical.hover)),
        }
    }

    fn is_empty(&self) -> bool {
        self.orientation.is_none()
            && self.dark.is_none()
            && self.reduced_motion.is_none()
            && self.contrast.is_none()
            && self.bold_text.is_none()
            && self.screen_reader.is_none()
            && self.accessibility_text_size.is_none()
            && self.primary.is_none()
    }

    fn apply_to(&self, preferences: &mut exact_runner::Preferences) {
        if let Some(v) = self.orientation {
            preferences.orientation = v;
        }
        if let Some(v) = self.dark {
            preferences.dark = v;
        }
        if let Some(v) = self.reduced_motion {
            preferences.reduced_motion = v;
        }
        if let Some(v) = self.contrast {
            preferences.contrast = v;
        }
        if let Some(v) = self.bold_text {
            preferences.bold_text = v;
        }
        if let Some(v) = self.screen_reader {
            preferences.screen_reader = v;
        }
        if let Some(v) = self.accessibility_text_size {
            preferences.accessibility_text_size = v;
        }
        if let Some((pointer, hover)) = self.primary {
            preferences.pointer = pointer;
            preferences.hover = hover;
        }
    }
}

/// Secondary pointing capability bits the Android shell reports (`EXTRA_FINE`
/// for a stylus, `EXTRA_FINE | EXTRA_HOVER` for a mouse, touchpad or trackball).
#[cfg(any(target_os = "android", test))]
const ANDROID_EXTRA_INPUT: u8 =
    exact_runner::Preferences::EXTRA_FINE | exact_runner::Preferences::EXTRA_HOVER;

/// Android secondary-pointer state kept beside [`Presenter::device`]: which
/// secondary fine/hover capabilities are connected (`EXTRA_FINE`, `EXTRA_HOVER`)
/// and any refused [`Presenter::set_device`] preference fields waiting to land
/// on a later pointer update.
#[cfg(any(target_os = "android", test))]
#[derive(Default)]
pub(super) struct FinePointer {
    extra: u8,
    pending: PendingDevice,
}

impl Device {
    pub(crate) fn accessibility_text_size(&self) -> bool {
        self.font_scale.is_finite() && self.font_scale >= 1.3
    }

    pub(crate) fn primary_input(&self) -> (exact_runner::Pointer, exact_runner::Hover) {
        match (self.tv, self.touch) {
            (true, _) => (exact_runner::Pointer::None, exact_runner::Hover::None),
            (false, true) => (exact_runner::Pointer::Coarse, exact_runner::Hover::None),
            (false, false) => (exact_runner::Pointer::Fine, exact_runner::Hover::Hover),
        }
    }

    /// Apply every device-owned preference field so launch (`canvas/boot.rs`)
    /// and live [`Presenter::set_device`] updates share one rule.
    fn apply_preferences(&self, preferences: &mut exact_runner::Preferences, agent: bool) {
        preferences.orientation = self.orientation;
        preferences.dark = self.night;
        preferences.reduced_motion = self.reduced_motion;
        preferences.contrast = match self.high_contrast {
            true => exact_runner::Contrast::More,
            false => exact_runner::Contrast::NoPreference,
        };
        preferences.bold_text = self.bold_text;
        if !agent {
            preferences.screen_reader = self.screen_reader;
        }
        preferences.accessibility_text_size = self.accessibility_text_size();
        (preferences.pointer, preferences.hover) = self.primary_input();
    }

    /// Launch preferences before the runner's first settlement (`canvas/boot.rs`):
    /// the whole device snapshot plus any connected secondary pointer capability
    /// bits (`EXTRA_FINE`, `EXTRA_HOVER`; LLP 1039 D10, LLP 1069.000 D1).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn launch_preferences(
        &self,
        fine_pointer: u8,
        agent: bool,
    ) -> exact_runner::Preferences {
        let mut preferences = exact_runner::Preferences::default();
        self.apply_preferences(&mut preferences, agent);
        apply_fine_pointer_to(&mut preferences, fine_pointer, agent);
        preferences
    }
}

#[cfg(any(target_os = "android", test))]
fn apply_fine_pointer_to(preferences: &mut exact_runner::Preferences, extra: u8, agent: bool) {
    if agent || exact_runner::agent::carried() {
        return;
    }
    let bits = if preferences.pointer == exact_runner::Pointer::None {
        0
    } else {
        extra & ANDROID_EXTRA_INPUT
    };
    preferences.extra_input = (preferences.extra_input & !ANDROID_EXTRA_INPUT) | bits;
    debug_assert!(
        preferences.pointer != exact_runner::Pointer::None
            || preferences.extra_input & ANDROID_EXTRA_INPUT == 0
    );
}

impl<D: DataSource> Presenter<D> {
    /// The shell's text-size preference, independent of display DPI. Authored
    /// absolute fonts keep their sizes; default fields and rem lengths scale.
    pub fn set_text_scale(&mut self, scale: f32) -> Option<String> {
        if !scale.is_finite() || scale <= 0.0 || self.text_scale == scale {
            return None;
        }
        self.text_scale = scale;
        let root = self
            .host
            .set_root_font_size(ROOT_FONT_SIZE * f64::from(scale));
        let field = self.host.set_control_text_scale(scale).err();
        let bars = self.fit_bars();
        let applied = self.after_commit();
        root.or(field).or(bars).or(applied)
    }

    pub(crate) fn text_scale(&self) -> f32 {
        self.text_scale
    }

    /// Update the presenter's text scale when the agent sets `root-font-size`
    /// on a host whose bars, buttons or hosted fields follow Android's font
    /// scale (LLP 1115.001 D8, D9, D11).
    pub(crate) fn set_agent_text_scale(&mut self, scale: f32) -> Option<String> {
        if !scale.is_finite() || scale <= 0.0 || self.text_scale == scale {
            return None;
        }
        self.text_scale = scale;
        let control = if crate::fields::hosting().is_some() {
            self.scale_field_font(scale)
        } else if crate::paint::look::material() {
            match self.host.set_control_text_scale(scale) {
                Ok(true) => self.after_commit(),
                Ok(false) => None,
                Err(e) => Some(e),
            }
        } else {
            None
        };
        let bars = self.fit_bars();
        self.dirty = true;
        control.or(bars)
    }

    /// The device's settings, as its shell read them (LLP 1115.001 D3.1,
    /// D3.2). What has a door here goes through it, each one a commit only
    /// when its value changed:
    ///
    /// - night mode is the system's scheme (`setScheme("system")` and
    ///   `prefers-color-scheme` follow it);
    /// - the font scale is the root font size, 16 times it;
    /// - the locale is the viewer's place, which chooses the app's string
    ///   table and its dates, except under the agent, whose drive names the
    ///   place;
    /// - "remove animations" is `prefers-reduced-motion`, high contrast is
    ///   `prefers-contrast: more`;
    /// - a television is `pointer: none` and `hover: none`; a touch screen
    ///   is `pointer: coarse` and `hover: none`, and its touch slop is how
    ///   far a contact moves before it is a drag;
    /// - how the device writes dates is how a date control shows its value;
    /// - bold text (Android's font weight adjustment) is Bold Text, which
    ///   weights the system font (LLP 1115.000 D12.3).
    ///
    /// The layout direction and the 12 or 24-hour clock are kept
    /// ([`Presenter::device`]) and change nothing yet: the runner has no
    /// door for them.
    pub fn set_device(&mut self, device: &Device) -> Option<String> {
        if self.device.as_ref() == Some(device) && self.pending_device.is_none() {
            return None;
        }
        let was_reduced = self.host.runner().viewport().preferences.reduced_motion;
        let mut physical = self.host.runner().viewport().preferences;
        device.apply_preferences(&mut physical, self.agent);
        let preferences = self.device_preferences_from(physical);
        let scheme = Some(self.scheme.0.unwrap_or(preferences.dark));
        let mut error =
            self.host
                .set_preferences_with_scheme(preferences, scheme, self.live_time());
        let effective = self.host.runner().viewport().preferences;
        if self.scheme.1 != effective.dark {
            self.set_system_scheme(effective.dark);
        }
        debug_assert_eq!(self.scheme.1, effective.dark);
        let reduced_changed = effective.reduced_motion != was_reduced;
        if error.is_none() || reduced_changed {
            self.dirty |= self.surfaces.reduced_motion(effective.reduced_motion);
            self.dirty |= reduced_changed;
        }
        if error.is_none() {
            error = self.after_commit();
        }
        #[cfg(any(target_os = "android", test))]
        {
            self.fine_pointer.pending = if effective == preferences {
                PendingDevice::default()
            } else {
                PendingDevice::diff(effective, physical, self.active_pin())
            };
        }
        if error.is_none() {
            error = self.finish_device_settings(device);
        }
        if error.is_none() {
            self.device = Some(device.clone());
            self.pending_device = None;
        } else {
            self.pending_device = Some(device.clone());
        }
        error
    }

    fn finish_device_settings(&mut self, device: &Device) -> Option<String> {
        let prev_text_scale = self.text_scale;
        let mut error = None;
        if device.font_scale.is_finite() && device.font_scale > 0.0 {
            self.text_scale = device.font_scale;
            let font_err = if self
                .active_pin()
                .is_none_or(|pin| pin.root_font_size.is_none())
            {
                let px = ROOT_FONT_SIZE * f64::from(device.font_scale);
                self.set_root_font_size(px)
            } else {
                None
            };
            if font_err.is_some() {
                self.text_scale = prev_text_scale;
                error = font_err;
            } else {
                // A field the shell hosts starts at the scaled size too (D8).
                error = error.or(self.scale_field_font(device.font_scale));
                error = error.or(self.fit_bars());
            }
        }
        // The device's locale and its regional format (the locale with the
        // hour cycle the person forces; empty, the locale, where none is):
        // `formatLocale` answers this place's, not the process's launch one.
        let place = exact_runner::time::Place {
            locale: device.locale.clone(),
            format_locale: device.format_locale.clone(),
            ..self.host.runner().place().clone()
        };
        // A tag the runner refuses (an empty one) leaves the place as it was,
        // and so does a drive: its place (`EXACT_AGENT_LOCALE`) is the app's
        // whatever the phone's language, as on every other host.
        if !self.agent && !device.locale.is_empty() && place != *self.host.runner().place() {
            error = error.or(self.set_place(&place));
        }
        // A date control shows its value as the device writes it (D9); under
        // a drive, as HTML writes it, since the phone writes in its own
        // language rather than the drive's.
        let dates = match self.agent {
            true => None,
            false => crate::paint::dates::Dates::from_lines(&device.dates),
        };
        if self.brush.dates != dates {
            self.brush.dates = dates;
            self.dirty = true;
            error = error.or(self.after_commit());
        }
        if error.is_none() {
            self.slop =
                match device.touch && device.touch_slop.is_finite() && device.touch_slop > 0.0 {
                    true => f64::from(device.touch_slop),
                    false => exact_motion::gesture::SLOP,
                };
        }
        error
    }

    /// Retry a previously refused [`Self::set_device`] report after the window
    /// changed, re-fitting the window if television overscan margins moved.
    pub(super) fn retry_pending_device(&mut self) -> Option<String> {
        let pending = self.pending_device.clone()?;
        let was_tv = self.device.as_ref().is_some_and(|d| d.tv);
        let error = self.set_device(&pending);
        if error.is_none()
            && was_tv != self.device.as_ref().is_some_and(|d| d.tv)
            && self.window.window.is_some()
        {
            return self.fit_window();
        }
        error
    }

    /// What the device's shell last said ([`Presenter::set_device`]); `None`
    /// on a host whose shell reads no setting.
    pub fn device(&self) -> Option<&Device> {
        self.device.as_ref()
    }

    fn apply_active_pin(&self, preferences: &mut exact_runner::Preferences) {
        if let Some(pin) = self.active_pin() {
            if let Some(dark) = pin.dark {
                preferences.dark = dark;
            }
            if let Some(contrast) = pin.contrast {
                preferences.contrast = contrast;
            }
        }
        debug_assert!(self
            .active_pin()
            .and_then(|pin| pin.dark)
            .is_none_or(|dark| preferences.dark == dark));
        debug_assert!(self
            .active_pin()
            .and_then(|pin| pin.contrast)
            .is_none_or(|contrast| preferences.contrast == contrast));
    }

    fn device_preferences_from(
        &self,
        mut preferences: exact_runner::Preferences,
    ) -> exact_runner::Preferences {
        self.apply_active_pin(&mut preferences);
        #[cfg(any(target_os = "android", test))]
        self.apply_fine_pointer(&mut preferences);
        preferences
    }

    #[cfg(any(target_os = "android", test))]
    fn apply_fine_pointer(&self, preferences: &mut exact_runner::Preferences) {
        apply_fine_pointer_to(preferences, self.fine_pointer.extra, self.agent);
    }

    fn active_pin(&self) -> Option<&crate::build_channel::Pin> {
        self.dev
            .as_ref()
            .and_then(|dev| dev.link.as_ref())
            .and_then(|link| link.held.as_ref())
            .map(|(_, pin)| pin)
    }

    /// Update the device snapshot and secondary fine-pointer reading in one
    /// `set_preferences` commit (boot, restart, adoption) so transitions such as
    /// phone -> TV with a mouse never commit an intermediate `anyHover="hover"`.
    /// Returns whether the device changed or a reader of `exactViewport()`
    /// committed, plus any error.
    #[cfg(any(target_os = "android", test))]
    pub fn set_device_with_pointer(
        &mut self,
        device: &Device,
        fine_pointer: u8,
    ) -> (bool, Option<String>) {
        if self.device.as_ref() == Some(device) && self.pending_device.is_none() {
            return self.set_fine_pointer(fine_pointer);
        }
        if !self.agent && !exact_runner::agent::carried() {
            self.fine_pointer.extra = fine_pointer & ANDROID_EXTRA_INPUT;
        }
        let epoch = self.host.kernel().epoch();
        let error = self.set_device(device);
        (
            error.is_none() || self.host.kernel().epoch() != epoch,
            error,
        )
    }

    /// Secondary pointer capability bits (`EXTRA_FINE`, `EXTRA_HOVER`; LLP
    /// 1069.000 D1) beside the primary: a stylus adds fine pointing without
    /// hover, while a mouse, touchpad or trackball adds both. A television
    /// (`pointer: none`) suppresses it; under a drive, which reads nothing from
    /// the machine (LLP 1069.007 D2), it changes nothing. Applies to the
    /// runner's effective preferences and merges only refused
    /// [`Self::set_device`] fields while retaining any active build-channel
    /// pin, so a setting refused beside a mouse lands when the mouse leaves
    /// without wiping active pins. Answers whether a reader of
    /// `exactViewport()` committed (or reduced motion or the system scheme
    /// moved), even when an error follows the commit, and the error. Only a
    /// commit runs the commit's work, so a plan that reads neither `anyPointer`
    /// nor `anyHover` sees nothing happen when a secondary pointer comes or
    /// goes.
    #[cfg(any(target_os = "android", test))]
    pub fn set_fine_pointer(&mut self, extra: u8) -> (bool, Option<String>) {
        if self.agent || exact_runner::agent::carried() {
            return (false, None);
        }
        self.fine_pointer.extra = extra & ANDROID_EXTRA_INPUT;
        let mut p = self.host.runner().viewport().preferences;
        let had_pending = !self.fine_pointer.pending.is_empty();
        if had_pending {
            self.fine_pointer.pending.apply_to(&mut p);
            self.apply_active_pin(&mut p);
        }
        self.apply_fine_pointer(&mut p);
        let was_reduced = self.host.runner().viewport().preferences.reduced_motion;
        let epoch = self.host.kernel().epoch();
        let scheme = had_pending.then(|| self.scheme.0.unwrap_or(p.dark));
        let mut error = self
            .host
            .set_preferences_with_scheme(p, scheme, self.live_time());
        let effective = self.host.runner().viewport().preferences;
        let committed = self.host.kernel().epoch() != epoch;
        debug_assert!(!committed || effective == p);
        let scheme_changed = had_pending && self.scheme.1 != effective.dark;
        if scheme_changed {
            self.set_system_scheme(effective.dark);
        }
        debug_assert!(!had_pending || self.scheme.1 == effective.dark);
        if had_pending && effective == p {
            self.fine_pointer.pending = PendingDevice::default();
            if let Some(pending) = self.pending_device.take() {
                let was_tv = self.device.as_ref().is_some_and(|d| d.tv);
                let finish_err = self.finish_device_settings(&pending);
                if finish_err.is_none() {
                    self.device = Some(pending);
                    if was_tv != self.device.as_ref().is_some_and(|d| d.tv)
                        && self.window.window.is_some()
                    {
                        error = error.or(self.fit_window());
                    }
                } else {
                    self.pending_device = Some(pending);
                    error = error.or(finish_err);
                }
            }
        }
        let reduced_changed = effective.reduced_motion != was_reduced;
        if reduced_changed {
            self.surfaces.reduced_motion(effective.reduced_motion);
            self.dirty = true;
        }
        let moved = committed || reduced_changed || scheme_changed;
        let after = moved.then(|| self.after_commit()).flatten();
        (moved, error.or(after))
    }

    /// Drop the backend's kept drawing so the next paint emits every face,
    /// picture, row and shared definition anew.
    pub(crate) fn reset_drawing(&mut self, backend: Box<dyn Backend>) {
        self.brush.replace_backend(backend);
        self.brush.forget_rows();
        // Nor a source for a flight under way, nor any named definition.
        self.host.reader_lost_flights();
        self.brush.shared.recorded.clear();
        self.dirty = true;
    }

    /// The backend's reader was made again (LLP 1115.001 D15.1: Android made
    /// the activity again while this host ran): it holds none of the rows,
    /// faces or pictures the last one was sent. `backend` records for it
    /// from nothing, and the next frame paints everything again; the app,
    /// its state and its scroll offsets are as they were.
    pub fn reader_replaced(&mut self, backend: Box<dyn Backend>) {
        self.reset_drawing(backend);
        // Nor of what it was told of the scrollers: the new one asks again.
        self.reader = Default::default();
        // Shell state is told anew (D5), as are the hosted text fields (D8).
        self.requests_reset();
        self.hosted_reset();
        // Nor of the top layer's open surface, whose window it makes anew,
        // nor of its bars.
        self.surface_reset();
        self.bars_reset();
    }
}

/// One open device's pointing class, as [`touch_only`] reads it (the evdev reader's, `input.rs`).
#[derive(Debug, Clone, Copy, Default)]
pub struct Pointing {
    /// Relative axes: a mouse, a trackball.
    pub relative: bool,
    /// Absolute X and Y: a touch screen, a touchpad, a tablet, a KVM's mouse.
    pub absolute: bool,
    /// BTN_TOUCH: a finger or stylus contact.
    pub touch: bool,
    /// BTN_LEFT: a button that clicks, which a touchpad and a KVM's mouse have.
    pub left: bool,
}

/// Whether a touch screen is the only thing that points, CSS's primary
/// `pointer: coarse` and `hover: none`: an absolute device that reports
/// touch and no left button, beside no mouse or touchpad.
pub fn touch_only(devices: &[Pointing]) -> bool {
    pointing_input(devices).0 == exact_runner::Pointer::Coarse
}

/// Primary pointer, primary hover, and extra `any-pointer`/`any-hover` bits
/// for a desktop host's observed pointing devices (LLP 1069.000 D1):
///
/// - Touch screen alone: `coarse`, `none`, no extra bits (`["coarse"]`, `"none"`).
/// - Cursor (mouse or touchpad) plus touch screen: `fine`, `hover`,
///   `EXTRA_COARSE` (`["coarse", "fine"]`, `"hover"`).
/// - Cursor alone or no pointing device observed: `fine`, `hover`, no extra
///   bits (`["fine"]`, `"hover"`).
pub fn desktop_pointing_input(
    has_touch: bool,
    has_cursor: bool,
) -> (exact_runner::Pointer, exact_runner::Hover, u8) {
    match (has_touch, has_cursor) {
        (true, false) => (exact_runner::Pointer::Coarse, exact_runner::Hover::None, 0),
        (true, true) => (
            exact_runner::Pointer::Fine,
            exact_runner::Hover::Hover,
            exact_runner::Preferences::EXTRA_COARSE,
        ),
        (false, _) => (exact_runner::Pointer::Fine, exact_runner::Hover::Hover, 0),
    }
}

/// Classify evdev [`Pointing`] devices into `(pointer, hover, extra_input)`
/// using [`desktop_pointing_input`] (LLP 1069.000 D1).
pub fn pointing_input(devices: &[Pointing]) -> (exact_runner::Pointer, exact_runner::Hover, u8) {
    let screen = |d: &Pointing| d.absolute && d.touch && !d.left;
    let cursor = |d: &Pointing| d.relative || (d.absolute && d.left);
    desktop_pointing_input(devices.iter().any(screen), devices.iter().any(cursor))
}

#[cfg(test)]
#[path = "device_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "device_pointer_tests.rs"]
mod pointer_tests;

#[cfg(test)]
#[path = "device_retry_tests.rs"]
mod retry_tests;
