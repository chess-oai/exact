use super::*;
use exact_runner::viewport::DisplayMode;

// Use the suggested outer size as winit would, without actually moving
// the test window to a different monitor or changing system DPI.
unsafe extern "system" fn apply_suggested_size(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    app: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_DPICHANGED {
            let rect = &*(lp as *const RECT);
            let sized = SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
            // Handle the resulting resize before the outer DPI message returns.
            let app = &*(app as *const std::cell::RefCell<crate::window::App<()>>);
            app.borrow_mut().resized();
            return sized as LRESULT;
        }
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(apply_suggested_size), id);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}

#[test]
#[ignore = "requires a native Windows desktop"]
#[allow(deprecated)]
fn native_overlay_hit_test_follows_authored_drag_and_slop() {
    use crate::accessibility::Event;
    use std::{cell::RefCell, time::Duration};
    use winit::{
        event_loop::EventLoop,
        platform::{pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows},
    };

    let mut events = EventLoop::<Event>::with_user_event()
        .with_any_thread(true)
        .build()
        .unwrap();
    let plan = contract::compile(r#"component App
  view
    row width="env(titlebar-area-width, 100%)" height=100 margin-left="env(titlebar-area-x, 0px)" app-region="drag"
      box width=48 height=90 app-region="no-drag" -exact-hit-slop-right=8
      box width=10 height="env(titlebar-area-height, 40px)" testId="bar-height"
"#).unwrap().encode();
    let compat = r#"{"windowControlsOverlay":true,"painter":"cpu"}"#;
    let mut app = crate::window::tests::windowless_app(events.create_proxy(), &plan);
    app.config = crate::window::tests::test_config(&plan, compat);
    app.config.size = (440., 200.);
    app.direct = false;
    app.painter = crate::window::PainterBoot::windows::<false>(compat);
    let app = Rc::new(RefCell::new(app));
    app.borrow_mut().own_app = Rc::downgrade(&app);
    let mut native = crate::window::file_drop::Window::<_, false>::new(app.clone());
    events.pump_app_events(Some(Duration::ZERO), &mut native);
    let window = app.borrow().window.clone().expect("window started");
    let hwnd = super::hwnd(&window).unwrap();
    let data = {
        let state = app.borrow();
        let bar = state
            .titlebar
            .as_ref()
            .expect("overlay installed at startup");
        assert!(bar.frame.enabled.get());
        Rc::as_ptr(&bar.frame) as usize
    };

    // Place the synthetic DPI size handler below the production subclass.
    // Keep the production callback's reference until WM_NCDESTROY.
    unsafe {
        assert_ne!(RemoveWindowSubclass(hwnd, Some(message), 0), 0);
        assert_ne!(
            SetWindowSubclass(
                hwnd,
                Some(apply_suggested_size),
                0,
                Rc::as_ptr(&app) as usize
            ),
            0
        );
        assert_ne!(SetWindowSubclass(hwnd, Some(message), 0, data), 0);
    }
    let mut hidden = crate::placement::test_frame(hwnd).unwrap();
    assert_eq!(hidden.margins[1], 0);
    hidden.on_screen = false;
    hidden.dpi = 192;
    hidden.monitor_dpi = 96;
    let shown = crate::placement::shown(&hidden, (1., 1.));
    assert_eq!(shown.client.origin[1], shown.outer[1]);
    assert_eq!(
        shown.outer[3] - shown.outer[1] - hidden.margins[3],
        (f64::from(hidden.client[3] - hidden.client[1]) / 2.).round() as i32
    );
    let inner_height = window.inner_size().height as i32;
    let outer = window.outer_size();
    // A synthetic message doesn't change this HWND's monitor DPI. Windows
    // still measures the bottom frame at its real DPI after we remove the
    // stock top calculated for the simulated DPI.
    let bottom_frame = outer.height as i32 - inner_height;
    let (style, ex_style) = unsafe {
        (
            GetWindowLongW(hwnd, GWL_STYLE) as u32,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        )
    };
    for (scale, dpi) in [(0.5, 96), (1., 192)] {
        let expected = (inner_height as f32 * scale).round() as i32;
        let mut stock = RECT::default();
        unsafe {
            assert_ne!(
                AdjustWindowRectExForDpi(&mut stock, style, 0, ex_style, dpi),
                0
            );
        }
        assert!(stock.top < 0);
        let mut suggested = RECT {
            right: outer.width as i32,
            bottom: expected - stock.top + bottom_frame,
            ..Default::default()
        };
        unsafe {
            assert_ne!(
                SendMessageW(
                    hwnd,
                    WM_DPICHANGED,
                    (dpi as usize) | ((dpi as usize) << 16),
                    (&mut suggested as *mut RECT) as LPARAM,
                ),
                0
            );
        }
        assert_eq!(window.inner_size().height as i32, expected);
        assert_eq!(
            app.borrow()
                .titlebar
                .as_ref()
                .unwrap()
                .frame
                .dpi_caption
                .get(),
            0
        );
    }
    let geometry = app
        .borrow()
        .titlebar
        .as_ref()
        .unwrap()
        .frame
        .geometry
        .get()
        .unwrap();
    let size = window.inner_size();
    let scale = geometry.dpi as f32 / 96.;
    {
        let mut state = app.borrow_mut();
        let p = state.presenter.as_mut().unwrap();
        assert_eq!(
            p.resize_scaled(size.width as f32 / scale, size.height as f32 / scale, scale),
            None
        );
        p.frame();
    }
    let mut client = RECT::default();
    unsafe {
        assert_ne!(GetClientRect(hwnd, &mut client), 0);
    }
    let origin = unsafe { client_origin(hwnd, client) };
    let classify = |x: f32, y: f32| {
        let x = origin.x + (x * scale).round() as i32;
        let y = origin.y + (y * scale).round() as i32;
        let coordinates = (x as u16 as u32) | ((y as u16 as u32) << 16);
        unsafe { SendMessageW(hwnd, WM_NCHITTEST, 0, coordinates as LPARAM) }
    };
    let area = app
        .borrow()
        .presenter
        .as_ref()
        .unwrap()
        .host()
        .kernel()
        .env()
        .titlebar_area
        .unwrap();
    assert!(area.height < 80.);
    assert_eq!(classify(area.x + 52., 80.), HTCLIENT as LRESULT);
    assert_eq!(classify(area.x + 120., 80.), HTCAPTION as LRESULT);
    let held = app.borrow_mut();
    assert_eq!(classify(area.x + 120., 80.), HTCLIENT as LRESULT);
    drop(held);

    let plain = contract::compile("component App\n  view\n    view\n")
        .unwrap()
        .encode();
    {
        let mut state = app.borrow_mut();
        let presenter = state.presenter.as_mut().unwrap();
        presenter.reload(&plain, ()).unwrap();
        assert_eq!(presenter.host().kernel().env().titlebar_area, Some(area));
    }
    let suggested = RECT {
        right: outer.width as i32,
        bottom: outer.height as i32,
        ..Default::default()
    };
    unsafe {
        assert_ne!(
            SendMessageW(
                hwnd,
                WM_DPICHANGED,
                192 | (192 << 16),
                (&suggested as *const RECT) as LPARAM,
            ),
            0
        );
    }
    let state = app.borrow();
    let frame = &state.titlebar.as_ref().unwrap().frame;
    assert!(!frame.enabled.get());
    assert!(frame.geometry.get().is_none());
    assert_eq!(
        state
            .presenter
            .as_ref()
            .unwrap()
            .host()
            .kernel()
            .env()
            .titlebar_area,
        None
    );
    drop(state);

    let mut state = app.borrow_mut();
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        ShowWindow, SC_MINIMIZE, SW_RESTORE, WM_SYSCOMMAND,
    };
    unsafe {
        SendMessageW(hwnd, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0);
        ShowWindow(hwnd, SW_RESTORE);
    }
    let restored = window.outer_size();
    state.sync_fullscreen(Some(true), crate::fullscreen::UpdateSource::Command);
    assert_eq!(
        state
            .presenter
            .as_ref()
            .unwrap()
            .host()
            .kernel()
            .env()
            .titlebar_area,
        None
    );
    state.presenter.as_mut().unwrap().reload(&plan, ()).unwrap();
    state
        .fit_viewport(crate::fullscreen::UpdateSource::Draw)
        .unwrap();
    {
        let presenter = state.presenter.as_ref().unwrap();
        let bar = state.titlebar.as_ref().unwrap();
        assert!(bar.enabled());
        assert_eq!(bar.frame.unpainted(), None);
        assert_eq!(
            presenter.host().kernel().env().titlebar_area,
            Some(Rect::default())
        );
        let kernel = presenter.host().kernel();
        let height = kernel
            .node_by_key(kernel.find_by_test_id("bar-height")[0])
            .unwrap()
            .frame
            .height;
        assert_eq!(height, 0.);
        assert_eq!(
            presenter
                .host()
                .runner()
                .viewport()
                .preferences
                .display_mode,
            DisplayMode::Fullscreen
        );
    }
    state.hide();
    state.sync_fullscreen(Some(false), crate::fullscreen::UpdateSource::Command);
    state.bring_forward();
    assert!(
        state.pending_show.is_some(),
        "the restored frame has yet to be revealed"
    );
    assert_eq!(window.outer_size(), restored);
    let presenter = state.presenter.as_ref().unwrap();
    assert_eq!(
        presenter
            .host()
            .runner()
            .viewport()
            .preferences
            .display_mode,
        DisplayMode::WindowControlsOverlay
    );
    assert!(presenter
        .host()
        .kernel()
        .env()
        .titlebar_area
        .is_some_and(|restored_area| restored_area.height > 0.));
    let scale = window.scale_factor() as f32;
    let client = window.inner_size();
    assert_eq!(
        presenter.viewport(),
        (client.width as f32 / scale, client.height as f32 / scale)
    );
}

#[test]
fn a_left_caption_leaves_the_area_to_its_right() {
    let area = available_area(1000, [0, 0, 138, 32], 6);
    assert_eq!(
        [area.left, area.top, area.right, area.bottom],
        [138, 6, 1000, 32]
    );
}

#[test]
fn a_partial_maximized_caption_measurement_keeps_the_whole_strip() {
    let client = RECT {
        right: 1_000,
        bottom: 600,
        ..Default::default()
    };
    let group = client_rect(
        RECT {
            left: 867,
            top: 0,
            right: 1_012,
            bottom: 54,
        },
        -13,
        -13,
        client,
    );
    let close = client_rect(
        RECT {
            left: 1932,
            top: 25,
            right: 1980,
            bottom: 81,
        },
        -980,
        -25,
        client,
    )
    .unwrap();
    assert_eq!(
        [close.left, close.top, close.right, close.bottom],
        [952, 0, 1000, 56]
    );
    let union = caption_bounds(group, &[None, None, Some((close, HTCLOSE as LRESULT))]).unwrap();
    assert_eq!(
        [union.left, union.top, union.right, union.bottom],
        [854, 0, 1000, 56]
    );
}

#[test]
fn a_close_only_measurement_reserves_room_for_three_buttons() {
    let client = RECT {
        right: 1_000,
        bottom: 600,
        ..Default::default()
    };
    for (close, expected) in [([952, 1000], [856, 1000]), ([0, 48], [0, 144])] {
        let [left, right] = close;
        let close = RECT {
            left,
            right,
            top: 0,
            bottom: 56,
        };
        let buttons = [None, None, Some((close, HTCLOSE as LRESULT))];
        let group = caption_fallback(client, &buttons, 0, 40, 45, false);
        let bounds = caption_bounds(group, &buttons).unwrap();
        assert_eq!([bounds.left, bounds.right], expected);
        assert_eq!([bounds.top, bounds.bottom], [0, 56]);
        let geometry = Geometry {
            area: RECT::default(),
            buttons: Some([bounds.left, bounds.top, bounds.right, bounds.bottom]),
            maximized_buttons: buttons,
            dpi: 96,
        };
        let missing = if left == 0 { 90 } else { 910 };
        let hit = |x| caption_hit(&geometry, POINT { x, y: 25 });
        assert_eq!(hit(missing), Some(HTCLIENT as LRESULT));
        assert_eq!(hit(left + 24), Some(HTCLOSE as LRESULT));
        assert_eq!(hit(500), None);
    }
}
