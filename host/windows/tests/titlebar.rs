//! Compare the extended title bar with what Windows reports for the same window before it.
#![cfg(all(windows, feature = "titlebar"))]

use exact_windows::{
    paint_window,
    titlebar::{Cutout, TitleBar},
    Bitmap, Frame,
};
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{Controls::STATE_SYSTEM_INVISIBLE, HiDpi::*, WindowsAndMessaging::*},
    },
};

unsafe fn origin(hwnd: HWND) -> POINT {
    let mut p = POINT::default();
    assert_ne!(ClientToScreen(hwnd, &mut p), 0);
    p
}

unsafe fn client(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    assert_ne!(GetClientRect(hwnd, &mut r), 0);
    r
}

unsafe fn hit(hwnd: HWND, x: i32, y: i32) -> u32 {
    let point = (x as u16 as isize) | ((y as isize) << 16);
    SendMessageW(hwnd, WM_NCHITTEST, 0, point) as u32
}

/// The screen rectangle and hit code of each button Windows draws, enabled or not.
unsafe fn system_buttons(hwnd: HWND) -> Vec<(RECT, u32)> {
    let mut info = TITLEBARINFOEX {
        cbSize: size_of::<TITLEBARINFOEX>() as u32,
        ..Default::default()
    };
    let data = (&mut info as *mut TITLEBARINFOEX) as LPARAM;
    SendMessageW(hwnd, WM_GETTITLEBARINFOEX, 0, data);
    [(2, HTMINBUTTON), (3, HTMAXBUTTON), (5, HTCLOSE)]
        .into_iter()
        .filter(|&(i, _)| info.rgstate[i] & STATE_SYSTEM_INVISIBLE == 0)
        .map(|(i, code)| (info.rgrect[i], code))
        .collect()
}

unsafe fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    let mut msg = MSG::default();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waiting for {what}"
        );
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A one-pixel frame stretched over the client leaves only the system buttons' area clear.
unsafe fn check_cutout(cutout: &Cutout, client: RECT, (left, height): (i32, i32)) {
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    let bitmap = CreateCompatibleBitmap(screen, client.right, client.bottom);
    ReleaseDC(null_mut(), screen);
    let old = SelectObject(dc, bitmap);
    PatBlt(dc, 0, 0, client.right, client.bottom, WHITENESS);
    cutout.clear(dc);
    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    (info.bmiHeader.biWidth, info.bmiHeader.biHeight) = (1, -1);
    (info.bmiHeader.biPlanes, info.bmiHeader.biBitCount) = (1, 32);
    let pixel = 0xff40_8020_u32;
    let (w, h) = (client.right, client.bottom);
    let bits = (&pixel as *const u32).cast();
    let usage = DIB_RGB_COLORS;
    StretchDIBits(dc, 0, 0, w, h, 0, 0, 1, 1, bits, &info, usage, SRCCOPY);
    // GetPixel refuses a point outside the clip.
    SelectClipRgn(dc, null_mut());
    let page = 0x0020_8040;
    // In full screen the page fills the place of the buttons too.
    let under = if height == 0 { page } else { 0 };
    for (x, y, color) in [
        (left - 1, 0, page),
        (left, 0, under),
        (w - 1, (height - 1).max(0), under),
        (left, height, page),
    ] {
        assert_eq!(GetPixel(dc, x, y), color, "pixel {x},{y}");
    }
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
}

// Exercise the retained presenter with an update that ends inside the buttons.
unsafe fn check_repaint(hwnd: HWND, cutout: &Cutout, client: RECT, left: i32, height: i32) {
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
    let frame = Frame {
        width: client.right as u32,
        height: client.bottom as u32,
        pixels: vec![0xff40_8020; (client.right * client.bottom) as usize],
    };
    // Returning the caption colour to Windows must preserve the window theme.
    for reset in [false, true, false] {
        if reset {
            cutout.reset_tint(hwnd);
        } else {
            cutout.tint(hwnd, &frame, frame.width);
        }
        let mut shown = 0_i32;
        let out = (&mut shown as *mut i32).cast();
        let attr = DWMWA_USE_IMMERSIVE_DARK_MODE as u32;
        if DwmGetWindowAttribute(hwnd, attr, out, 4) >= 0 {
            assert_ne!(shown, 0, "dark caption after reset={reset}");
        }
    }
    let mut bitmap = Bitmap::try_from(frame).unwrap();
    bitmap.reserve_caption(cutout);
    let y = height - 1;
    let dc = GetDC(hwnd);
    PatBlt(dc, left - 1, y, 2, 1, WHITENESS);
    let dirty = RECT {
        left: left - 1,
        top: y,
        right: left + 1,
        bottom: height,
    };
    ValidateRect(hwnd, null());
    InvalidateRect(hwnd, &dirty, 0);
    // UpdateWindow dispatches WM_PAINT synchronously on this thread.
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, &bitmap as *const Bitmap as isize);
    UpdateWindow(hwnd);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    let pair = (GetPixel(dc, left - 1, y), GetPixel(dc, left, y));
    ReleaseDC(hwnd, dc);
    assert_eq!(pair, (0x0020_8040, 0));
}

#[test]
#[ignore = "requires a signed-in Windows session"]
fn system_buttons_and_resize_edges_answer_as_they_did_before() {
    extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            if msg == WM_PAINT {
                let bitmap = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Bitmap;
                if let Some(bitmap) = bitmap.as_ref() {
                    paint_window(hwnd, Some(bitmap));
                    return 0;
                }
            }
            DefWindowProcW(hwnd, msg, w, l)
        }
    }
    const ALL: u32 = WS_OVERLAPPEDWINDOW;
    unsafe {
        let class = w!("TitleBarProbe");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class,
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&wc), 0);
        // In a process unaware of scaling, a scaled display must still give one set of pixels.
        for awareness in [
            DPI_AWARENESS_CONTEXT_UNAWARE,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ] {
            let previous = SetThreadDpiAwarenessContext(awareness);
            assert!(!previous.is_null());
            for (style, limit) in [
                (ALL, 200),
                (ALL & !WS_MAXIMIZEBOX, 250),
                (ALL & !WS_MINIMIZEBOX, 300),
                (ALL & !WS_THICKFRAME, 350),
            ] {
                for zoomed in [false, true] {
                    let hwnd = CreateWindowExW(
                        0,
                        class,
                        class,
                        style,
                        0,
                        0,
                        960,
                        640,
                        null_mut(),
                        null_mut(),
                        wc.hInstance,
                        null(),
                    );
                    assert!(!hwnd.is_null());
                    let show = if zoomed {
                        SW_SHOWMAXIMIZED
                    } else {
                        SW_SHOWNOACTIVATE
                    };
                    ShowWindow(hwnd, show);
                    until("the system buttons", || {
                        system_buttons(hwnd).iter().all(|(r, _)| r.right > r.left)
                    });
                    let what = format!("{style:#x} zoomed {zoomed}");
                    let buttons = system_buttons(hwnd);
                    assert_eq!(buttons.len(), 3, "{what}");
                    let before = origin(hwnd);
                    let row = if zoomed { 0 } else { 2 };
                    let edge = hit(hwnd, before.x + 100, row);
                    let resizes = style & WS_THICKFRAME != 0 && !zoomed;
                    assert_eq!(edge == HTTOP, resizes, "{what}");

                    let cutout = Cutout::default();
                    let draggable = move |x, _| {
                        assert_ne!(x, 7, "a panic leaves this point to the page");
                        x < limit
                    };
                    let bar = TitleBar::install(hwnd, cutout.clone(), draggable).unwrap();
                    let top = origin(hwnd);
                    assert!(top.y < before.y, "{what}");
                    let (width, height) = bar.inset();
                    assert!(bar.set_margins(hwnd, (240, height + 12)));
                    let page = client(hwnd);
                    let left = page.right - width;
                    let reported = buttons.iter().map(|(r, _)| r.left - top.x).min();
                    assert_eq!(Some(left), reported, "{what}");
                    for (r, code) in buttons {
                        assert!(r.bottom - top.y <= height, "{what}");
                        let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
                        assert_eq!(hit(hwnd, x, y), code, "{what}");
                    }
                    let at = |x, y| hit(hwnd, top.x + x, top.y + y);
                    assert_eq!(hit(hwnd, top.x + 100, row), edge, "{what}");
                    assert_eq!(at(limit - 1, height - 1), HTCAPTION, "{what}");
                    for x in [7, limit] {
                        assert_eq!(at(x, height - 1), HTCLIENT, "{what}");
                    }
                    assert_eq!(at(100, height), HTCLIENT, "{what}");
                    check_cutout(&cutout, page, (left, height));
                    if awareness == DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
                        && style == ALL
                        && !zoomed
                    {
                        check_repaint(hwnd, &cutout, page, left, height);
                    }
                    // A repaint can arrive before the new frame or the next measurement.
                    let wider = RECT {
                        right: page.right + 80,
                        ..page
                    };
                    check_cutout(&cutout, wider, (left + 80, height));

                    // F11 takes the frame away, and the page gets the room under it.
                    let mut placement = WINDOWPLACEMENT {
                        length: size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    assert_ne!(GetWindowPlacement(hwnd, &mut placement), 0);
                    let mut monitor = MONITORINFO {
                        cbSize: size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    let screen = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    assert_ne!(GetMonitorInfoW(screen, &mut monitor), 0);
                    let screen = monitor.rcMonitor;
                    let (w, h) = (screen.right - screen.left, screen.bottom - screen.top);
                    let bounds = || {
                        let mut r = RECT::default();
                        assert_ne!(GetWindowRect(hwnd, &mut r), 0);
                        [r.left, r.top, r.right, r.bottom]
                    };
                    let framed = (bounds(), GetWindowLongW(hwnd, GWL_STYLE));
                    let keep = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
                    let bare = framed.1 & !(WS_OVERLAPPEDWINDOW as i32);
                    SetWindowLongW(hwnd, GWL_STYLE, bare);
                    SetWindowPos(hwnd, null_mut(), screen.left, screen.top, w, h, keep);
                    assert_eq!(bar.inset(), (0, 0), "{what}");
                    let whole = client(hwnd);
                    assert_eq!((whole.right, whole.bottom), (w, h), "{what}");
                    check_cutout(&cutout, whole, (w - width, 0));
                    let top = origin(hwnd);
                    for x in [100, w - 10] {
                        assert_eq!(hit(hwnd, top.x + x, top.y), HTCLIENT, "{what}");
                    }
                    // The host has every overlapped style when it leaves full screen.
                    if style == ALL {
                        SetWindowLongW(hwnd, GWL_STYLE, framed.1);
                        SetWindowPlacement(hwnd, &placement);
                        let flags = keep | SWP_NOMOVE | SWP_NOSIZE;
                        SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, flags);
                        assert_eq!(bounds(), framed.0, "{what}");
                        assert_eq!(bar.inset(), (width, height), "{what}");
                    }
                    assert_ne!(DestroyWindow(hwnd), 0);
                }
            }
            SetThreadDpiAwarenessContext(previous);
        }
        UnregisterClassW(class, wc.hInstance);
    }
}
