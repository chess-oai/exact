//! Opt-in caption for a Win32 window presenting CPU frames (LLP 1197 D1).
use crate::Frame;
use std::{cell::Cell, mem::size_of, rc::Rc};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    UI::{
        Controls::{
            MARGINS, STATE_SYSTEM_INVISIBLE, STATE_SYSTEM_OFFSCREEN, STATE_SYSTEM_UNAVAILABLE,
        },
        HiDpi::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

/// A right-hand system caption. Coordinates match the client bitmap.
pub struct TitleBar {
    band: Cell<Band>,
    draggable: fn(i32, i32) -> bool,
}

#[derive(Clone, Copy, Default)]
struct Band {
    width: i32,
    height: i32,
    left: i32,
    edge: i32,
    buttons: [Option<(RECT, u32)>; 3],
}

impl TitleBar {
    /// Install once before showing a left-to-right overlapped window.
    /// The window holds a reference until destruction. The callback must
    /// decline hits on controls, including during reentrant window messages.
    ///
    /// # Safety
    /// Call on the window's owning thread with a live HWND.
    pub unsafe fn install(hwnd: HWND, draggable: fn(i32, i32) -> bool) -> Result<Rc<Self>, String> {
        if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYOUTRTL != 0 {
            return Err("expected a right-hand caption".into());
        }
        if !extend(hwnd) {
            return Err("could not extend the title bar".into());
        }
        let bar = Rc::new(Self {
            band: Cell::default(),
            draggable,
        });
        let data = Rc::into_raw(bar.clone());
        if SetWindowSubclass(hwnd, Some(message), 0, data as usize) == 0 {
            drop(Rc::from_raw(data));
            DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            return Err("could not install the title bar".into());
        }
        if SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        ) == 0
        {
            if RemoveWindowSubclass(hwnd, Some(message), 0) != 0 {
                drop(Rc::from_raw(data));
            }
            DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            return Err("could not resize the title bar".into());
        }
        bar.measure(hwnd);
        Ok(bar)
    }

    /// Width reserved on the right and height of the title bar, in client pixels.
    pub fn inset(&self) -> (i32, i32) {
        let band = self.band.get();
        (band.width - band.left, band.height)
    }

    /// Black pixels in the extended glass let Windows draw its own buttons.
    pub fn prepare(&self, frame: &mut Frame) {
        let b = self.band.get();
        if frame.width == 0 || frame.width as i32 != b.width {
            return;
        }
        for row in frame
            .pixels
            .chunks_exact_mut(frame.width as usize)
            .take(b.height as usize)
        {
            row[b.left as usize..].fill(0);
        }
    }

    unsafe fn measure(&self, hwnd: HWND) {
        let mut client = RECT::default();
        let mut window = RECT::default();
        let mut origin = POINT::default();
        if IsIconic(hwnd) != 0
            || GetClientRect(hwnd, &mut client) == 0
            || GetWindowRect(hwnd, &mut window) == 0
            || ClientToScreen(hwnd, &mut origin) == 0
        {
            return;
        }
        let dpi = GetDpiForWindow(hwnd);
        let edge = if IsZoomed(hwnd) != 0 { 0 } else { border(dpi) };
        let mut rect = RECT::default();
        // DWM returns window-relative bounds only after the window is visible.
        let measured = IsWindowVisible(hwnd) != 0
            && DwmGetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_BUTTON_BOUNDS as u32,
                (&mut rect as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            ) >= 0
            && rect.right > rect.left
            && rect.bottom > rect.top;
        let (mut left, mut bottom) = if measured {
            (
                rect.left + window.left - origin.x,
                rect.bottom + window.top - origin.y,
            )
        } else {
            (
                client.right - 3 * GetSystemMetricsForDpi(SM_CXSIZE, dpi),
                edge + GetSystemMetricsForDpi(SM_CYCAPTION, dpi),
            )
        };
        // Some maximized windows report the group but decline individual
        // button hits. Only route a hit to a button the system measured.
        let buttons = if IsZoomed(hwnd) != 0 {
            caption_buttons(hwnd, origin)
        } else {
            [None; 3]
        };
        for (r, _) in buttons.iter().flatten() {
            left = left.min(r.left);
            bottom = bottom.max(r.bottom);
        }
        self.band.set(Band {
            buttons,
            width: client.right,
            left: left.clamp(0, client.right),
            height: bottom.clamp(0, client.bottom),
            edge,
        });
    }

    unsafe fn hit(&self, hwnd: HWND, point: LPARAM) -> LRESULT {
        let mut p = POINT {
            x: point as i16 as i32,
            y: (point >> 16) as i16 as i32,
        };
        let b = self.band.get();
        if ScreenToClient(hwnd, &mut p) == 0 {
            return HTCLIENT as LRESULT;
        }
        if p.y < b.edge && b.edge > 0 {
            return if p.x < 0 {
                HTTOPLEFT
            } else if p.x >= b.width {
                HTTOPRIGHT
            } else {
                HTTOP
            } as LRESULT;
        }
        for (rect, code) in b.buttons.iter().flatten() {
            if PtInRect(rect, p) != 0 {
                return *code as LRESULT;
            }
        }
        let native = DefSubclassProc(hwnd, WM_NCHITTEST, 0, point);
        if native == HTCLIENT as LRESULT
            && (0..b.left).contains(&p.x)
            && (0..b.height).contains(&p.y)
            && (self.draggable)(p.x, p.y)
        {
            return HTCAPTION as LRESULT;
        }
        native
    }
}

unsafe fn caption_buttons(hwnd: HWND, origin: POINT) -> [Option<(RECT, u32)>; 3] {
    let mut info = TITLEBARINFOEX {
        cbSize: size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    SendMessageW(
        hwnd,
        WM_GETTITLEBARINFOEX,
        0,
        (&mut info as *mut TITLEBARINFOEX) as LPARAM,
    );
    [(2, HTMINBUTTON), (3, HTMAXBUTTON), (5, HTCLOSE)].map(|(i, code)| {
        let mut rect = info.rgrect[i];
        let hidden = STATE_SYSTEM_INVISIBLE | STATE_SYSTEM_OFFSCREEN | STATE_SYSTEM_UNAVAILABLE;
        if info.rgstate[i] & hidden != 0 || IsRectEmpty(&rect) != 0 {
            return None;
        }
        OffsetRect(&mut rect, -origin.x, -origin.y);
        Some((rect, code))
    })
}

unsafe fn border(dpi: u32) -> i32 {
    GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
}

unsafe fn extend(hwnd: HWND) -> bool {
    let dpi = GetDpiForWindow(hwnd);
    let margins = MARGINS {
        cyTopHeight: border(dpi) + GetSystemMetricsForDpi(SM_CYCAPTION, dpi),
        ..Default::default()
    };
    DwmExtendFrameIntoClientArea(hwnd, &margins) >= 0
}

unsafe extern "system" fn message(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    let ptr = data as *const TitleBar;
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(message), id);
        drop(Rc::from_raw(ptr));
        return DefSubclassProc(hwnd, msg, w, l);
    }
    // A nested close may release the window's reference during dispatch.
    Rc::increment_strong_count(ptr);
    let bar = Rc::from_raw(ptr);
    if msg == WM_NCCALCSIZE && w != 0 {
        let params = l as *mut NCCALCSIZE_PARAMS;
        let outer = (*params).rgrc[0];
        DefSubclassProc(hwnd, msg, w, l);
        // Keep the other three frame edges. A maximized window extends
        // above the work area by the thickness of its resize frame.
        let top = if IsZoomed(hwnd) != 0 {
            border(GetDpiForWindow(hwnd))
        } else {
            0
        };
        (*params).rgrc[0].top = outer.top + top;
        return 0;
    }
    match msg {
        WM_SIZE
        | WM_SHOWWINDOW
        | WM_ACTIVATE
        | WM_THEMECHANGED
        | WM_DPICHANGED
        | WM_DWMCOMPOSITIONCHANGED
        | WM_SETTINGCHANGE => {
            if msg != WM_SIZE {
                extend(hwnd);
            }
            bar.measure(hwnd);
            InvalidateRect(hwnd, std::ptr::null(), 0);
        }
        _ => {}
    }
    let mut result = 0;
    if DwmDefWindowProc(hwnd, msg, w, l, &mut result) != 0
        && (msg != WM_NCHITTEST || (result != 0 && result != HTCLIENT as LRESULT))
    {
        return result;
    }
    if msg == WM_NCHITTEST {
        return bar.hit(hwnd, l);
    }
    DefSubclassProc(hwnd, msg, w, l)
}
