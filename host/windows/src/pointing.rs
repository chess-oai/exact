//! Windows pointing device capabilities for `exactViewport().pointer`, `.hover`,
//! `.anyPointer` and `.anyHover` (LLP 1069.000 D1).
//!
//! Combines `GetSystemMetrics(SM_DIGITIZER)`, `GetSystemMetrics(SM_MOUSEPRESENT)`
//! and `GetPointerDevices`
//! (<https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-getpointerdevices>).
use exact_runner::{Hover, Pointer, Preferences};

const NID_INTEGRATED_TOUCH: u32 = 0x0001;
const NID_EXTERNAL_TOUCH: u32 = 0x0002;
const NID_INTEGRATED_PEN: u32 = 0x0004;
const NID_EXTERNAL_PEN: u32 = 0x0008;
const NID_READY: u32 = 0x0080;

/// Maximum pointer devices read from `GetPointerDevices` in one query.
#[cfg(windows)]
const MAX_POINTER_DEVICES: usize = 256;

/// Pointing capabilities observed from Win32 metrics and pointer-device enumeration.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Capabilities {
    /// `GetSystemMetrics(SM_DIGITIZER)` bitmask (`NID_*`).
    pub digitizer: u32,
    /// `GetSystemMetrics(SM_MOUSEPRESENT) != 0`.
    pub mouse_present: bool,
    /// `GetPointerDevices` reported at least one touch screen (`POINTER_DEVICE_TYPE_TOUCH`).
    pub pointer_touch: bool,
    /// `GetPointerDevices` reported at least one precision touchpad (`POINTER_DEVICE_TYPE_TOUCH_PAD`).
    pub pointer_touchpad: bool,
    /// `GetPointerDevices` reported at least one integrated or external pen.
    pub pointer_pen: bool,
}

impl Capabilities {
    /// Derive `(pointer, hover, extra_input)` for `exact_runner::Preferences`
    /// (LLP 1069.000 D1).
    pub(crate) fn pointing_input(self) -> (Pointer, Hover, u8) {
        let ready = self.digitizer & NID_READY != 0;
        let has_touch = self.pointer_touch
            || (ready && self.digitizer & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH) != 0);
        let has_pen = self.pointer_pen
            || (ready && self.digitizer & (NID_INTEGRATED_PEN | NID_EXTERNAL_PEN) != 0);
        let has_cursor = self.mouse_present || self.pointer_touchpad;
        if has_cursor {
            return exact_painted::presenter::desktop_pointing_input(has_touch, true);
        }
        if has_touch {
            let extra = if has_pen {
                Preferences::EXTRA_FINE | Preferences::EXTRA_HOVER
            } else {
                0
            };
            return (Pointer::Coarse, Hover::None, extra);
        }
        (Pointer::Fine, Hover::Hover, 0)
    }
}

/// Launch preferences before the first settlement (`window.rs`): deterministic
/// defaults under agent drives, otherwise live Win32 screen-reader, animation,
/// and pointing capabilities.
#[cfg(windows)]
pub(crate) fn launch_preferences(agent: bool) -> Preferences {
    if agent {
        return Preferences::default();
    }
    let (pointer, hover, extra_input) = read().pointing_input();
    Preferences {
        screen_reader: crate::appearance::screen_reader(),
        reduced_motion: crate::appearance::reduced_motion(),
        pointer,
        hover,
        extra_input,
        ..Preferences::default()
    }
}

/// Query current pointing devices through public Win32 APIs.
#[cfg(windows)]
pub(crate) fn read() -> Capabilities {
    use windows_sys::Win32::UI::{
        Controls::{
            POINTER_DEVICE_INFO, POINTER_DEVICE_TYPE_EXTERNAL_PEN,
            POINTER_DEVICE_TYPE_INTEGRATED_PEN, POINTER_DEVICE_TYPE_TOUCH,
            POINTER_DEVICE_TYPE_TOUCH_PAD,
        },
        Input::Pointer::GetPointerDevices,
        WindowsAndMessaging::{GetSystemMetrics, SM_DIGITIZER, SM_MOUSEPRESENT},
    };
    let digitizer = unsafe { GetSystemMetrics(SM_DIGITIZER) } as u32;
    let mouse_present = unsafe { GetSystemMetrics(SM_MOUSEPRESENT) } != 0;
    let mut pointer_touch = false;
    let mut pointer_touchpad = false;
    let mut pointer_pen = false;
    let mut devices = Vec::<POINTER_DEVICE_INFO>::new();
    // Bounded retry in case a device arrives between the count and fill calls.
    for _ in 0..2 {
        let mut count = 0u32;
        if unsafe { GetPointerDevices(&mut count, std::ptr::null_mut()) } == 0 || count == 0 {
            break;
        }
        let len = (count as usize).min(MAX_POINTER_DEVICES);
        devices.resize(len, POINTER_DEVICE_INFO::default());
        let mut filled = len as u32;
        if unsafe { GetPointerDevices(&mut filled, devices.as_mut_ptr()) } != 0 {
            for info in &devices[..(filled as usize).min(len)] {
                match info.pointerDeviceType {
                    POINTER_DEVICE_TYPE_TOUCH => pointer_touch = true,
                    POINTER_DEVICE_TYPE_TOUCH_PAD => pointer_touchpad = true,
                    POINTER_DEVICE_TYPE_INTEGRATED_PEN | POINTER_DEVICE_TYPE_EXTERNAL_PEN => {
                        pointer_pen = true
                    }
                    _ => {}
                }
            }
            break;
        }
    }
    Capabilities {
        digitizer,
        mouse_present,
        pointer_touch,
        pointer_touchpad,
        pointer_pen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_runner::{Value, Viewport};

    fn assert_viewport(
        caps: Capabilities,
        pointer: &str,
        hover: &str,
        any_pointer: &[&str],
        any_hover: &str,
    ) {
        let (p, h, extra_input) = caps.pointing_input();
        let vp = Viewport {
            preferences: Preferences {
                pointer: p,
                hover: h,
                extra_input,
                ..Preferences::default()
            },
            ..Viewport::default()
        };
        assert_eq!(vp.field("pointer"), Some(Value::str(pointer)));
        assert_eq!(vp.field("hover"), Some(Value::str(hover)));
        assert_eq!(
            vp.field("anyPointer"),
            Some(Value::list(
                any_pointer.iter().map(|s| Value::str(s)).collect()
            ))
        );
        assert_eq!(vp.field("anyHover"), Some(Value::str(any_hover)));
    }

    #[test]
    fn windows_pointing_capabilities_classify_desktop_hybrid_and_tablet_hardware() {
        // Desktop PC with mouse only.
        assert_viewport(
            Capabilities {
                mouse_present: true,
                ..Default::default()
            },
            "fine",
            "hover",
            &["fine"],
            "hover",
        );
        // Surface / 2-in-1 with integrated touch screen and mouse/touchpad.
        assert_viewport(
            Capabilities {
                digitizer: NID_INTEGRATED_TOUCH | NID_READY,
                mouse_present: true,
                ..Default::default()
            },
            "fine",
            "hover",
            &["coarse", "fine"],
            "hover",
        );
        // External touch monitor beside a precision touchpad (even if SM_MOUSEPRESENT is 0).
        assert_viewport(
            Capabilities {
                digitizer: NID_EXTERNAL_TOUCH | NID_READY,
                pointer_touchpad: true,
                ..Default::default()
            },
            "fine",
            "hover",
            &["coarse", "fine"],
            "hover",
        );
        // GetPointerDevices touch screen with mouse present even when SM_DIGITIZER is unready.
        assert_viewport(
            Capabilities {
                mouse_present: true,
                pointer_touch: true,
                ..Default::default()
            },
            "fine",
            "hover",
            &["coarse", "fine"],
            "hover",
        );
        // Touch-only Windows tablet (no mouse, no touchpad, no pen).
        assert_viewport(
            Capabilities {
                digitizer: NID_INTEGRATED_TOUCH | NID_READY,
                ..Default::default()
            },
            "coarse",
            "none",
            &["coarse"],
            "none",
        );
        // Windows tablet with touch screen + pen digitizer, no mouse or touchpad.
        assert_viewport(
            Capabilities {
                digitizer: NID_INTEGRATED_TOUCH | NID_INTEGRATED_PEN | NID_READY,
                ..Default::default()
            },
            "coarse",
            "none",
            &["coarse", "fine"],
            "hover",
        );
        // Unready digitizer bit without GetPointerDevices does not report coarse.
        assert_viewport(
            Capabilities {
                digitizer: NID_INTEGRATED_TOUCH,
                mouse_present: true,
                ..Default::default()
            },
            "fine",
            "hover",
            &["fine"],
            "hover",
        );
        // No pointing devices reported falls back to desktop fine + hover.
        assert_viewport(Capabilities::default(), "fine", "hover", &["fine"], "hover");
    }
}
