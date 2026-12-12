use exact_kernel::Rect;
use exact_painted::Presenter;
use exact_runner::DataSource;
use std::{cell::Cell, mem::size_of, rc::Rc};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::{
        Dwm::{
            DwmDefWindowProc, DwmExtendFrameIntoClientArea, DwmGetWindowAttribute,
            DWMWA_CAPTION_BUTTON_BOUNDS,
        },
        Gdi::{
            GetMonitorInfoW, MapWindowPoints, MonitorFromRect, MONITORINFO,
            MONITOR_DEFAULTTONEAREST,
        },
    },
    UI::{
        Controls::{
            MARGINS, STATE_SYSTEM_INVISIBLE, STATE_SYSTEM_OFFSCREEN, STATE_SYSTEM_UNAVAILABLE,
        },
        HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::{
            GetClientRect, GetWindowLongW, GetWindowRect, IsWindowVisible, IsZoomed, SendMessageW,
            SetWindowPos, GWL_EXSTYLE, GWL_STYLE, HTCAPTION, HTCLIENT, HTCLOSE, HTMAXBUTTON,
            HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, NCCALCSIZE_PARAMS, SM_CXPADDEDBORDER,
            SM_CXSIZE, SM_CXSIZEFRAME, SM_CYCAPTION, SM_CYSIZEFRAME, STYLESTRUCT, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, TITLEBARINFOEX, WINDOWPOS,
            WM_ACTIVATE, WM_DPICHANGED, WM_DWMCOMPOSITIONCHANGED, WM_GETTITLEBARINFOEX,
            WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST, WM_SETTINGCHANGE, WM_SHOWWINDOW, WM_SIZE,
            WM_STYLECHANGED, WM_THEMECHANGED, WM_WINDOWPOSCHANGING, WS_CAPTION, WS_EX_LAYOUTRTL,
            WS_EX_NOREDIRECTIONBITMAP,
        },
    },
};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub(super) struct TitleBar {
    frame: Rc<Frame>,
    cutout: Rc<dyn Fn() -> Option<[i32; 4]>>,
    generation: Cell<Option<u64>>,
}

struct Frame {
    geometry: Cell<Option<Geometry>>,
    draggable: Box<dyn Fn(f32, f32) -> bool>,
    repaint: Cell<bool>,
    dpi_caption: Cell<i32>,
    enabled: Cell<bool>,
    caption: Cell<bool>,
}

impl Frame {
    fn unpainted(&self) -> Option<[i32; 4]> {
        self.geometry.get()?.buttons
    }

    unsafe fn refresh(&self, hwnd: HWND) {
        let next = self
            .caption
            .get()
            .then(|| unsafe { geometry(hwnd) })
            .flatten();
        if self.geometry.replace(next).and_then(|g| g.buttons) != next.and_then(|g| g.buttons) {
            self.repaint.set(true);
        }
    }

    unsafe fn activate(&self, hwnd: HWND, requested: bool) -> Result<bool, String> {
        unsafe {
            if requested && !extend_frame(hwnd) {
                return Ok(false);
            }
            let previous = self.enabled.replace(requested);
            if !requested {
                let glass =
                    if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP != 0 {
                        -1
                    } else {
                        0
                    };
                DwmExtendFrameIntoClientArea(
                    hwnd,
                    &MARGINS {
                        cxLeftWidth: glass,
                        cxRightWidth: glass,
                        cyTopHeight: glass,
                        cyBottomHeight: glass,
                    },
                );
            }
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            ) == 0
            {
                self.enabled.set(previous);
                return Err(format!(
                    "title bar frame: {}",
                    std::io::Error::last_os_error()
                ));
            }
            if requested {
                self.refresh(hwnd);
            } else {
                self.geometry.set(None);
            }
            self.repaint.set(true);
            Ok(true)
        }
    }
}

impl TitleBar {
    // A window using the module’s swap chain cannot later switch to GDI.
    // Only the initial plan can opt this HWND into retaining the cutout.
    pub(super) fn install(
        window: &Window,
        compat: &str,
        presenter: &mut Presenter<impl DataSource>,
        draggable: impl Fn(f32, f32) -> bool + 'static,
    ) -> Result<Option<Self>, String> {
        if !presenter.uses_window_drag_regions()
            || window.fullscreen().is_some()
            || exact_painted::compat_json(compat)
                .ok()
                .and_then(|json| json["windowControlsOverlay"].as_bool())
                != Some(true)
        {
            return Ok(None);
        }
        let Some(hwnd) = hwnd(window) else {
            return Ok(None);
        };
        let frame = Rc::new(Frame {
            geometry: Cell::new(None),
            draggable: Box::new(draggable),
            repaint: Cell::new(false),
            dpi_caption: Cell::new(0),
            enabled: Cell::new(false),
            caption: Cell::new(
                unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32 & WS_CAPTION == WS_CAPTION,
            ),
        });
        let source = frame.clone();
        let bar = Self {
            frame,
            cutout: Rc::new(move || source.unpainted()),
            generation: Cell::new(None),
        };
        unsafe {
            let data = Rc::into_raw(bar.frame.clone());
            if SetWindowSubclass(hwnd, Some(message), 0, data as usize) == 0 {
                drop(Rc::from_raw(data));
                return Ok(None);
            }
        }
        bar.fit(window, presenter)?;
        Ok(bar.frame.enabled.get().then_some(bar))
    }

    pub(super) fn fit(
        &self,
        window: &Window,
        presenter: &mut Presenter<impl DataSource>,
    ) -> Result<bool, String> {
        let generation = presenter.host().runner().generation();
        let mut changed_frame = false;
        if self.generation.replace(Some(generation)) != Some(generation) {
            if let Some(hwnd) = hwnd(window) {
                let enabled = self.frame.enabled.get();
                let requested = presenter.uses_window_drag_regions();
                if requested != enabled {
                    changed_frame = unsafe { self.frame.activate(hwnd, requested) }?;
                }
            }
        }
        if self.frame.repaint.replace(false) {
            presenter.repaint();
        }
        Ok(changed_frame)
    }

    pub(super) fn area(&self) -> Option<Rect> {
        self.frame.geometry.get().map(Geometry::logical_area)
    }

    pub(super) fn enabled(&self) -> bool {
        self.frame.enabled.get()
    }

    pub(super) fn clear_gdi(&self, pixels: &mut [u32], width: usize) {
        let Some([left, top, right, bottom]) = self.frame.unpainted() else {
            return;
        };
        let left = (left as usize).min(width);
        let right = (right as usize).min(width);
        // A black GDI pixel in the extended glass leaves the caption visible.
        for row in pixels
            .chunks_exact_mut(width)
            .take(bottom as usize)
            .skip(top as usize)
        {
            row[left..right].fill(0);
        }
    }
}

pub(super) fn app_hit<D: DataSource + 'static>(
    weak: std::rc::Weak<std::cell::RefCell<super::App<D>>>,
) -> impl Fn(f32, f32) -> bool + 'static {
    move |x, y| {
        let Some(app) = weak.upgrade() else {
            return false;
        };
        let Ok(mut app) = app.try_borrow_mut() else {
            return false;
        };
        app.flush_wheel_from_callback();
        app.presenter
            .as_ref()
            .is_some_and(|p| p.window_drag_hit(x, y))
    }
}

pub(super) fn refit_replacement(
    titlebar: &Option<TitleBar>,
    window: &Window,
    presenter: &mut Presenter<impl DataSource>,
    previous: u64,
) -> Result<bool, String> {
    let Some(bar) = titlebar.as_ref() else {
        return Ok(false);
    };
    if previous != presenter.host().runner().generation() {
        bar.fit(window, presenter)?;
        window.request_redraw();
        return Ok(true);
    }
    Ok(false)
}

fn hwnd(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

unsafe fn extend_frame(hwnd: HWND) -> bool {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let height = unsafe { GetSystemMetricsForDpi(SM_CYCAPTION, dpi) + top_frame(dpi) };
    unsafe {
        DwmExtendFrameIntoClientArea(
            hwnd,
            &MARGINS {
                cyTopHeight: height,
                ..Default::default()
            },
        ) >= 0
    }
}

unsafe fn top_frame(dpi: u32) -> i32 {
    unsafe {
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    area: RECT,
    buttons: Option<[i32; 4]>,
    maximized_buttons: [Option<(RECT, LRESULT)>; 3],
    dpi: u32,
}

impl Geometry {
    fn logical_area(self) -> Rect {
        let scale = 96.0 / self.dpi as f32;
        let area = self.area;
        Rect::new(
            area.left as f32 * scale,
            area.top as f32 * scale,
            (area.right - area.left) as f32 * scale,
            (area.bottom - area.top) as f32 * scale,
        )
    }
}

/// Title-bar area in client pixels. DWM reports its buttons in window coordinates.
unsafe fn geometry(hwnd: HWND) -> Option<Geometry> {
    let mut client = RECT::default();
    let mut window = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) == 0 || GetWindowRect(hwnd, &mut window) == 0 } {
        return None;
    }
    let origin = unsafe { client_origin(hwnd, client) };
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        return None;
    }
    let x = window.left - origin.x;
    let y = window.top - origin.y;
    let maximized = unsafe { IsZoomed(hwnd) } != 0;
    let resize_top = if !maximized {
        (y + unsafe { top_frame(dpi) }).clamp(0, client.bottom)
    } else {
        0
    };
    let maximized_buttons = if maximized {
        unsafe { maximized_caption_buttons(hwnd, origin, client) }
    } else {
        [None; 3]
    };
    let mut grouped = RECT::default();
    let grouped = (unsafe {
        IsWindowVisible(hwnd) != 0
            && DwmGetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_BUTTON_BOUNDS as u32,
                (&mut grouped as *mut RECT).cast(),
                size_of::<RECT>() as u32,
            ) >= 0
    } && grouped.left >= 0)
        .then(|| client_rect(grouped, x, y, client))
        .flatten();
    let group = grouped.or_else(|| unsafe {
        caption_fallback(
            client,
            &maximized_buttons,
            resize_top,
            GetSystemMetricsForDpi(SM_CXSIZE, dpi),
            GetSystemMetricsForDpi(SM_CYCAPTION, dpi),
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYOUTRTL != 0,
        )
    });
    let bounds = caption_bounds(group, &maximized_buttons)?;
    let buttons = [bounds.left, bounds.top, bounds.right, bounds.bottom];
    let [left, top, right, bottom] = buttons;
    Some(Geometry {
        area: available_area(client.right, buttons, resize_top),
        buttons: (left < right && top < bottom).then_some(buttons),
        dpi,
        maximized_buttons,
    })
}

fn available_area(width: i32, [left, top, right, bottom]: [i32; 4], resize_top: i32) -> RECT {
    let (left, right) = if left >= width - right {
        (0, left)
    } else {
        (right, width)
    };
    let top = top.max(resize_top);
    RECT {
        left,
        top,
        right,
        bottom: bottom.max(top),
    }
}

unsafe fn client_origin(hwnd: HWND, mut client: RECT) -> POINT {
    // With two points, MapWindowPoints normalizes a mirrored client rectangle.
    unsafe {
        MapWindowPoints(
            hwnd,
            std::ptr::null_mut(),
            (&mut client as *mut RECT).cast(),
            2,
        )
    };
    POINT {
        x: client.left,
        y: client.top,
    }
}

fn corrected_height(height: i32, stock_caption: i32) -> i32 {
    height.saturating_sub(stock_caption).max(1)
}

fn caption_at_dpi(hwnd: HWND, dpi: u32) -> i32 {
    let mut stock = RECT::default();
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if AdjustWindowRectExForDpi(&mut stock, style, 0, ex_style, dpi) != 0 {
            (-stock.top).max(0)
        } else {
            0
        }
    }
}

fn client_rect(rect: RECT, x: i32, y: i32, client: RECT) -> Option<RECT> {
    let rect = RECT {
        left: (rect.left + x).clamp(0, client.right),
        top: (rect.top + y).clamp(0, client.bottom),
        right: (rect.right + x).clamp(0, client.right),
        bottom: (rect.bottom + y).clamp(0, client.bottom),
    };
    (rect.right > rect.left && rect.bottom > rect.top).then_some(rect)
}

fn caption_fallback(
    client: RECT,
    buttons: &[Option<(RECT, LRESULT)>; 3],
    top: i32,
    button_width: i32,
    height: i32,
    mirrored: bool,
) -> Option<RECT> {
    if buttons.iter().all(Option::is_some) {
        return None;
    }
    // Reserve room for all the controls even when Windows reports only one.
    // The measured rectangles still determine which button takes a hit.
    let measured = buttons.iter().flatten().map(|(rect, _)| rect);
    let left_side = measured
        .clone()
        .next()
        .map_or(mirrored, |rect| rect.left < client.right - rect.right);
    let width = (measured.fold(button_width, |width, rect| {
        width.max(rect.right - rect.left)
    }) * 3)
        .min(client.right);
    let left = if left_side { 0 } else { client.right - width };
    Some(RECT {
        left,
        top,
        right: left + width,
        bottom: (top + height).min(client.bottom),
    })
}

fn caption_bounds(group: Option<RECT>, buttons: &[Option<(RECT, LRESULT)>; 3]) -> Option<RECT> {
    // Grouped bounds still reserve all controls if Windows can only describe
    // some of the individual buttons.
    group
        .into_iter()
        .chain(buttons.iter().flatten().map(|&(rect, _)| rect))
        .reduce(|a, b| RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
}

unsafe fn maximized_caption_buttons(
    hwnd: HWND,
    origin: POINT,
    client: RECT,
) -> [Option<(RECT, LRESULT)>; 3] {
    let mut info = TITLEBARINFOEX {
        cbSize: size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    unsafe {
        SendMessageW(
            hwnd,
            WM_GETTITLEBARINFOEX,
            0,
            (&mut info as *mut TITLEBARINFOEX) as LPARAM,
        )
    };
    [(2, HTMINBUTTON), (3, HTMAXBUTTON), (5, HTCLOSE)].map(|(index, hit)| {
        let rect = info.rgrect[index];
        let state = info.rgstate[index];
        let hidden = state & (STATE_SYSTEM_INVISIBLE | STATE_SYSTEM_OFFSCREEN) != 0;
        let hit = if state & STATE_SYSTEM_UNAVAILABLE == 0 {
            hit as LRESULT
        } else {
            0
        };
        if hidden {
            return None;
        }
        client_rect(rect, -origin.x, -origin.y, client).map(|rect| (rect, hit))
    })
}

pub(super) fn surface(
    window: Rc<Window>,
    bar: Option<&TitleBar>,
) -> exact_ink::device::Result<exact_ink::device::d3d11::Window> {
    let owned = exact_ink::device::d3d11::Window::from_owner(window)?;
    Ok(match bar {
        Some(bar) => owned.with_unpainted(bar.cutout.clone()),
        None => owned,
    })
}

unsafe extern "system" fn message(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(message), id);
            drop(Rc::from_raw(data as *const Frame));
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        let frame = &*(data as *const Frame);
        if msg == WM_STYLECHANGED && wparam as i32 == GWL_STYLE {
            let caption = (*(lparam as *const STYLESTRUCT)).styleNew & WS_CAPTION == WS_CAPTION;
            frame.caption.set(caption);
            if !caption && frame.geometry.replace(None).is_some() {
                frame.repaint.set(true);
            } else if caption && frame.enabled.get() {
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                extend_frame(hwnd);
                frame.refresh(hwnd);
                return result;
            }
        }
        if !frame.enabled.get() || !frame.caption.get() {
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        if msg == WM_NCCALCSIZE && wparam != 0 {
            let params = lparam as *mut NCCALCSIZE_PARAMS;
            let window = (*params).rgrc[0];
            // Keep the ordinary frame on the other three sides. When maximized,
            // the top frame is outside the monitor's work area as well.
            DefSubclassProc(hwnd, msg, wparam, lparam);
            let client = &mut (*params).rgrc[0];
            client.top = window.top;
            if IsZoomed(hwnd) != 0 {
                let monitor = MonitorFromRect(&window, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info) != 0 {
                    client.top = client.top.max(info.rcWork.top);
                }
            }
            return 0;
        }
        match msg {
            WM_DPICHANGED => {
                let previous = frame.dpi_caption.replace(if IsZoomed(hwnd) == 0 {
                    caption_at_dpi(hwnd, wparam as u16 as u32)
                } else {
                    0
                });
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                frame.dpi_caption.set(previous);
                if frame.enabled.get() {
                    extend_frame(hwnd);
                    frame.refresh(hwnd);
                }
                return result;
            }
            WM_WINDOWPOSCHANGING => {
                let position = &mut *(lparam as *mut WINDOWPOS);
                if position.flags & SWP_NOSIZE == 0 {
                    let caption = frame.dpi_caption.take();
                    if caption > 0 {
                        position.cy = corrected_height(position.cy, caption);
                    }
                }
            }
            WM_ACTIVATE
            | WM_DWMCOMPOSITIONCHANGED
            | WM_SHOWWINDOW
            | WM_SETTINGCHANGE
            | WM_THEMECHANGED => {
                let result = DefSubclassProc(hwnd, msg, wparam, lparam);
                if frame.enabled.get() {
                    extend_frame(hwnd);
                    frame.refresh(hwnd);
                }
                return result;
            }
            WM_SIZE => frame.refresh(hwnd),
            _ => {}
        }
        let mut result = 0;
        let handled = DwmDefWindowProc(hwnd, msg, wparam, lparam, &mut result) != 0;
        if msg == WM_NCHITTEST && handled && result != 0 && result != HTCLIENT as LRESULT {
            return result;
        }
        if msg == WM_NCHITTEST {
            let native = if handled && result != 0 {
                result
            } else {
                DefSubclassProc(hwnd, msg, wparam, lparam)
            };
            return hit(hwnd, lparam, native, frame);
        }
        if handled {
            result
        } else {
            DefSubclassProc(hwnd, msg, wparam, lparam)
        }
    }
}

unsafe fn hit(hwnd: HWND, point: LPARAM, native: LRESULT, frame: &Frame) -> LRESULT {
    unsafe {
        let point = POINT {
            x: point as i16 as i32,
            y: (point >> 16) as i16 as i32,
        };
        let Some(geometry) = frame.geometry.get() else {
            return native;
        };
        let dpi = geometry.dpi;
        let mut window = RECT::default();
        let maximized = IsZoomed(hwnd) != 0;
        if !maximized
            && GetWindowRect(hwnd, &mut window) != 0
            && point.y >= window.top
            && point.y < window.top + top_frame(dpi)
            && point.x >= window.left
            && point.x < window.right
        {
            let side = GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi)
                + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
            return if point.x < window.left + side {
                HTTOPLEFT
            } else if point.x >= window.right - side {
                HTTOPRIGHT
            } else {
                HTTOP
            } as LRESULT;
        }
        if native != HTCLIENT as LRESULT {
            return native;
        }
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client) == 0 {
            return native;
        }
        let origin = client_origin(hwnd, client);
        let point = POINT {
            x: point.x - origin.x,
            y: point.y - origin.y,
        };
        if let Some(caption) = caption_hit(&geometry, point) {
            return caption;
        }
        let scale = 96.0 / dpi as f32;
        if (frame.draggable)(point.x as f32 * scale, point.y as f32 * scale) {
            HTCAPTION as LRESULT
        } else {
            native
        }
    }
}

fn caption_hit(geometry: &Geometry, point: POINT) -> Option<LRESULT> {
    let contains = |[left, top, right, bottom]: [i32; 4]| {
        (left..right).contains(&point.x) && (top..bottom).contains(&point.y)
    };
    for &(rect, hit) in geometry.maximized_buttons.iter().flatten() {
        if hit != 0 && contains([rect.left, rect.top, rect.right, rect.bottom]) {
            return Some(hit);
        }
    }
    // Keep the whole caption strip out of authored dragging, including
    // buttons whose native hit or exact bounds Windows did not report.
    geometry
        .buttons
        .filter(|bounds| contains(*bounds))
        .map(|_| HTCLIENT as LRESULT)
}

#[cfg(test)]
mod tests;
