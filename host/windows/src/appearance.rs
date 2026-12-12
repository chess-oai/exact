//! Read contrast colors and observe changes, including sent window messages.
//! The same subclass wakes the loop to reread locale and zone settings,
//! and the date when the clock changes or the machine resumes.
#![allow(unsafe_code)]
use exact_painted::presenter::ContrastPalette;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows::{Foundation::TypedEventHandler, UI::ViewManagement::UISettings};
use windows_sys::Win32::{
    Foundation::HWND,
    Graphics::Gdi::{
        GetSysColor, COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT,
        COLOR_HIGHLIGHTTEXT, COLOR_HOTLIGHT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    },
    UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            PostMessageW, SystemParametersInfoW, DBT_DEVNODES_CHANGED, PBT_APMRESUMEAUTOMATIC,
            SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SPI_GETSCREENREADER, WM_DEVICECHANGE,
            WM_NCDESTROY, WM_NULL, WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_SYSCOLORCHANGE,
            WM_THEMECHANGED, WM_TIMECHANGE,
        },
    },
};
use winit::event_loop::EventLoopProxy;

pub(super) fn screen_reader() -> exact_runner::ScreenReader {
    let mut running = 0i32;
    let read = unsafe {
        SystemParametersInfoW(SPI_GETSCREENREADER, 0, (&mut running as *mut i32).cast(), 0)
    };
    match (read != 0, running != 0) {
        (true, true) => exact_runner::ScreenReader::On,
        (true, false) => exact_runner::ScreenReader::Off,
        (false, _) => exact_runner::ScreenReader::Unknown,
    }
}

/// Whether the person turned Windows' animation effects off, as browsers
/// answer `prefers-reduced-motion`
/// (<https://learn.microsoft.com/windows/win32/api/winuser/nf-winuser-systemparametersinfow>,
/// `SPI_GETCLIENTAREAANIMATION`).
pub(super) fn reduced_motion() -> bool {
    let mut animates = 1i32;
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut animates as *mut i32).cast(),
            0,
        )
    };
    read != 0 && animates == 0
}

pub(super) fn contrast() -> Option<ContrastPalette> {
    let mut settings = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // Both APIs read the current user's settings without changing them.
    if unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            settings.cbSize,
            (&mut settings as *mut HIGHCONTRASTW).cast(),
            0,
        )
    } == 0
        || settings.dwFlags & HCF_HIGHCONTRASTON == 0
    {
        return None;
    }
    let color = |index| {
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        [r, g, b, 255]
    };
    Some(ContrastPalette {
        window: color(COLOR_WINDOW),
        text: color(COLOR_WINDOWTEXT),
        link: color(COLOR_HOTLIGHT),
        disabled: color(COLOR_GRAYTEXT),
        highlight: color(COLOR_HIGHLIGHT),
        highlighted_text: color(COLOR_HIGHLIGHTTEXT),
        button: color(COLOR_BTNFACE),
        button_text: color(COLOR_BTNTEXT),
    })
}

#[derive(Default)]
pub(super) struct Changes {
    sent: Rc<Cell<bool>>,
    text_changed: Arc<AtomicBool>,
    text: Option<(UISettings, i64)>,
}

impl Changes {
    pub(super) fn install(
        &mut self,
        window: isize,
        proxy: EventLoopProxy<crate::accessibility::Event>,
    ) {
        let state = Rc::into_raw(self.sent.clone());
        // The HWND owns this reference until WM_NCDESTROY; all access is on
        // its event-loop thread. The subclass does not retain the presenter.
        if unsafe { SetWindowSubclass(window as HWND, Some(changed), 0, state as usize) } == 0 {
            unsafe { drop(Rc::from_raw(state)) };
            eprintln!("exact-windows: could not observe system appearance changes");
        }
        let subscribe = || -> windows::core::Result<_> {
            exact_painted::com::ensure_mta().map_err(windows::core::Error::from_hresult)?;
            let settings = UISettings::new()?;
            let changed = self.text_changed.clone();
            let token = settings.TextScaleFactorChanged(&TypedEventHandler::new(move |_, _| {
                changed.store(true, Ordering::Release);
                let _ = proxy.send_event(crate::accessibility::Event::Wake);
                Ok(())
            }))?;
            Ok((settings, token))
        };
        match subscribe() {
            Ok(subscription) => self.text = Some(subscription),
            Err(error) => eprintln!("exact-windows: text-size notifications: {error}"),
        }
    }

    pub(super) fn text_scale(&self) -> Option<f32> {
        self.text
            .as_ref()?
            .0
            .TextScaleFactor()
            .ok()
            .map(|scale| scale as f32)
    }

    pub(super) fn pending(&self) -> bool {
        self.sent.get() || self.text_changed.load(Ordering::Acquire)
    }

    pub(super) fn take(&self) -> bool {
        let sent = self.sent.replace(false);
        self.text_changed.swap(false, Ordering::AcqRel) || sent
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        if let Some((settings, token)) = self.text.take() {
            let _ = settings.RemoveTextScaleFactorChanged(token);
        }
    }
}

unsafe extern "system" fn changed(
    window: HWND,
    message: u32,
    wparam: usize,
    lparam: isize,
    subclass: usize,
    data: usize,
) -> isize {
    unsafe {
        if message == WM_NCDESTROY {
            RemoveWindowSubclass(window, Some(changed), subclass);
            drop(Rc::from_raw(data as *const Cell<bool>));
        } else if (matches!(
            message,
            WM_SETTINGCHANGE | WM_SYSCOLORCHANGE | WM_THEMECHANGED | WM_TIMECHANGE
        ) || (message == WM_DEVICECHANGE && wparam == DBT_DEVNODES_CHANGED as usize)
            || (message == WM_POWERBROADCAST && wparam == PBT_APMRESUMEAUTOMATIC as usize))
            && !(*(data as *const Cell<bool>)).replace(true)
        {
            // Sent broadcasts need a queued message to wake a waiting loop.
            // A new zone or a resume also requires rereading the place.
            // https://learn.microsoft.com/windows/win32/sysinfo/wm-timechange
            // https://learn.microsoft.com/windows/win32/power/pbt-apmresumeautomatic
            PostMessageW(window, WM_NULL, 0, 0);
        }
        DefSubclassProc(window, message, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::{
        core::w,
        Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, SendMessageW},
    };

    #[test]
    fn settings_time_and_resume_messages_request_a_refresh() {
        unsafe {
            // An invisible window receives the real messages without changing
            // the person's settings or using a process-wide event loop.
            let window = CreateWindowExW(
                0,
                w!("STATIC"),
                w!("Exact settings test"),
                0,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!window.is_null());
            let changes = Changes::default();
            let state = Rc::into_raw(changes.sent.clone());
            assert_ne!(
                SetWindowSubclass(window, Some(changed), 0, state as usize),
                0
            );
            assert!(!changes.pending());
            for (message, wparam, lparam) in [
                (WM_SETTINGCHANGE, 0, w!("intl") as isize),
                (WM_DEVICECHANGE, DBT_DEVNODES_CHANGED as usize, 0),
                (WM_TIMECHANGE, 0, 0),
                (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC as usize, 0),
            ] {
                SendMessageW(window, message, wparam, lparam);
                assert!(changes.pending(), "message {message}");
                assert!(changes.take(), "message {message}");
                assert!(!changes.pending());
                assert!(!changes.take());
            }
            SendMessageW(window, WM_NULL, 0, 0);
            assert!(!changes.pending());
            assert!(!changes.take());
            assert_ne!(DestroyWindow(window), 0);
            assert_eq!(Rc::strong_count(&changes.sent), 1);
        }
    }
}
