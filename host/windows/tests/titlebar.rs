#![cfg(all(windows, feature = "titlebar"))]

use exact_windows::{titlebar::TitleBar, Frame};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::ClientToScreen,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};

#[test]
fn blank_space_moves_the_window_but_controls_and_resize_edges_keep_input() {
    extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(hwnd, msg, w, l) }
    }
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_UNAWARE);
        assert!(!previous.is_null());
        let class = windows_sys::core::w!("TitleBarProbe");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class,
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&wc), 0);
        let hwnd = CreateWindowExW(
            0,
            class,
            class,
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            960,
            640,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            wc.hInstance,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        let origin = || {
            let mut p = POINT::default();
            assert_ne!(ClientToScreen(hwnd, &mut p), 0);
            p
        };
        let before = origin();
        let bar = TitleBar::install(hwnd, |x, _| x < 200).unwrap();
        let top = origin();
        assert!(top.y < before.y);
        let hit = |x, y| {
            let point = ((top.x + x) as u16 as isize) | (((top.y + y) as isize) << 16);
            SendMessageW(hwnd, WM_NCHITTEST, 0, point) as u32
        };
        // Let Windows expose the actual caption. In a 96 DPI process on
        // a scaled display the cutout must still fit the original title bar.
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        assert_ne!(MoveWindow(hwnd, 0, 0, 900, 600, 0), 0);
        let (width, height) = bar.inset();
        assert!(height <= before.y - top.y);
        assert!(width > 0 && height > 0);
        let mut client = RECT::default();
        assert_ne!(GetClientRect(hwnd, &mut client), 0);
        let mut frame = Frame::new(client.right as u32, client.bottom as u32, 0xffffff);
        bar.prepare(&mut frame);
        let left = (client.right - width) as usize;
        assert_ne!(frame.pixels[left - 1], 0);
        assert_eq!(frame.pixels[left], 0);
        assert_ne!(
            frame.pixels[height as usize * client.right as usize + left],
            0
        );
        assert_eq!(hit(100, 1), HTTOP);
        assert_eq!(hit(100, height - 1), HTCAPTION);
        assert_eq!(hit(300, height - 1), HTCLIENT);
        assert_eq!(hit(100, height + 5), HTCLIENT);
        assert_ne!(DestroyWindow(hwnd), 0);
        UnregisterClassW(class, wc.hInstance);
        SetThreadDpiAwarenessContext(previous);
    }
}
