use super::*;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceId, MouseScrollDelta, TouchPhase},
};

pub(super) fn run(events: &ActiveEventLoop, proxy: EventLoopProxy<crate::accessibility::Event>) {
    wheel_routing_keeps_deferred_paints_out_of_the_input_order(events, proxy.clone());
    wheel_enabling_a_frame_task_rechecks_cadence_before_animating(events, proxy.clone());
    modal_wake_admits_one_idle_timer_when_minimized_and_when_drawn(events, proxy.clone());
    modal_wakes_and_timers_preserve_idle_admission_in_a_native_modal_loop(events, proxy.clone());
    sent_ime_composition_flushes_pending_wheel_and_marks_field_input(events, proxy.clone());
    pending_appearance_change_flushes_waiting_wheel_on_service_turn(events, proxy.clone());
    reconcile_wheel_wait_preserves_the_next_dxgi_present_poll(events, proxy.clone());
    windowed_agent_wheel_coalescing_ignores_wall_uptime(events, proxy.clone());
    precision_touchpad_and_high_res_wheel_snap_through_app_window_event(events, proxy);
}

fn wheel_routing_keeps_deferred_paints_out_of_the_input_order(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state count = 0
  state delta = 0
  state order = ""
  action wheel(e: WheelEvent)
    count = count + 1
    delta = delta + e.deltaY
    preventDefault()
  action pointer
    order = `${order} ${delta}`
  view
    box width=160 height=80 wheel=wheel pointermove=pointer
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    // Both paths go through the same window events. Immediate delivery models
    // the original loop using the existing no-frame path.
    let drive = |coalesce: bool| {
        let mut app = windowless_app(proxy.clone(), &plan);
        app.window = Some(window.clone());
        app.direct = false;
        app.frame_limit = Some(u64::MAX);
        app.pointer = (10., 10.);
        app.presenter.as_mut().unwrap().frame();
        let mut seed = 0x3125_u32;
        let mut expected = 0;
        let mut total = 0;
        let mut now_ms = 0.;
        for _ in 0..16 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let ticks = 2 + (seed >> 30);
            app.next_frame = Instant::now() + Duration::from_secs(3600);
            app.service_wake = None;
            for n in 0..ticks {
                now_ms += 1.;
                app.test_now_ms = Some(now_ms);
                app.minimized = !coalesce;
                app.window_event::<false>(
                    events,
                    window.id(),
                    WindowEvent::MouseWheel {
                        device_id: DeviceId::dummy(),
                        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -app.scale)),
                        phase: TouchPhase::Moved,
                    },
                );
                app.minimized = false;
                app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
                if coalesce {
                    assert!(
                        app.wheel.waiting(),
                        "deferred paint between report {n} and its frame"
                    );
                    assert_eq!(
                        events.control_flow(),
                        ControlFlow::WaitUntil(app.next_frame)
                    );
                }
            }
            expected += if coalesce { 1 } else { ticks };
            total += ticks;
            now_ms += 1.;
            app.test_now_ms = Some(now_ms);
            match seed >> 28 & 3 {
                0 => app.service_event::<false>(events, crate::accessibility::Event::Wake),
                1 => app.window_event::<false>(
                    events,
                    window.id(),
                    WindowEvent::Resized(window.inner_size()),
                ),
                _ => {
                    app.next_frame = app.started;
                    app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
                }
            }
            assert!(!app.wheel.waiting());
            assert!(!app.failed);
            let runner = app.presenter.as_ref().unwrap().host().runner();
            assert_eq!(
                runner.slot("count"),
                Some(&exact_runner::Value::Number(f64::from(expected))),
            );
            assert_eq!(
                runner.slot("delta"),
                Some(&exact_runner::Value::Number(f64::from(total))),
            );
            now_ms += 1.;
            app.test_now_ms = Some(now_ms);
            app.window_event::<false>(
                events,
                window.id(),
                WindowEvent::CursorMoved {
                    device_id: DeviceId::dummy(),
                    position: PhysicalPosition::new(10. + f64::from(seed & 1), 10.),
                },
            );
        }
        let runner = app.presenter.as_ref().unwrap().host().runner();
        let order = runner.slot("order").unwrap().as_str().unwrap();
        assert!(!order.is_empty());
        order.to_owned()
    };
    assert_eq!(drive(true), drive(false));

    let plan = contract::compile(
        r#"component App
  state count = 0
  state saved = -1
  action wheel
    count = count + 1
    preventDefault()
  action save
    saved = count
  task idle mount
    after(20, save, wait=idle, max=60000)
  view
    box width=160 height=80 wheel=wheel
"#,
    )
    .unwrap()
    .encode();
    let mut app = windowless_app(proxy.clone(), &plan);
    app.window = Some(window.clone());
    app.pointer = (10., 10.);
    app.started = Instant::now() - Duration::from_millis(23);
    let p = app.presenter.as_mut().unwrap();
    p.frame();
    p.set_live_clock(Some(exact_painted::presenter::wall_since(app.started)));
    let report = || WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        phase: TouchPhase::Moved,
    };
    let check = |app: &App<()>, slot: &str, value| {
        let runner = app.presenter.as_ref().unwrap().host().runner();
        assert_eq!(runner.slot(slot), Some(&exact_runner::Value::Number(value)));
    };
    app.minimized = true;
    app.window_event::<false>(events, window.id(), report());
    check(&app, "count", 1.);
    check(&app, "saved", -1.);
    app.service_event::<false>(events, crate::accessibility::Event::Wake);
    check(&app, "saved", -1.);
    app.about_to_wait::<false>(events);
    check(&app, "saved", 1.);

    app.minimized = false;
    let app = Rc::new(std::cell::RefCell::new(app));
    app.borrow_mut()
        .window_event::<false>(events, window.id(), report());
    check(&app.borrow(), "count", 1.);
    titlebar::app_hit(Rc::downgrade(&app))(10., 10.);
    check(&app.borrow(), "count", 2.);
    assert!(app.borrow().wheel_sync_pending);
    app.borrow_mut()
        .service_event::<false>(events, crate::accessibility::Event::Wake);
    assert!(!app.borrow().wheel_sync_pending);

    // Reconcile newly armed native timers and wake deadlines while a wheel
    // awaits a deferred frame.
    let plan = contract::compile(
        r#"component App
  state armed = false
  state saved = 0
  action arm
    armed = true
  action save
    saved = saved + 1
  task native when armed
    after(500, save)
  task update when armed
    after(500, save, wait=update)
  view
    button "Arm" width=160 height=80 press=arm
"#,
    )
    .unwrap()
    .encode();
    let mut app = windowless_app(proxy, &plan);
    app.window = Some(window);
    app.direct = false;
    app.frame_limit = Some(u64::MAX);
    app.pointer = (10., 10.);
    {
        let p = app.presenter.as_mut().unwrap();
        p.use_native_timers(true);
        p.set_live_clock(Some(exact_painted::presenter::wall_since(app.started)));
        p.frame();
    }
    assert_eq!(app.timers.len(), 0);
    assert!(app.service_wake.is_none());
    app.next_frame = Instant::now() + Duration::from_secs(3600);
    for state in [ElementState::Pressed, ElementState::Released] {
        app.window_event::<false>(
            events,
            app.window.as_ref().unwrap().id(),
            WindowEvent::MouseInput {
                device_id: DeviceId::dummy(),
                state,
                button: MouseButton::Left,
            },
        );
    }
    let id = app.window.as_ref().unwrap().id();
    app.window_event::<false>(events, id, report());
    app.window_event::<false>(events, id, WindowEvent::RedrawRequested);
    app.about_to_wait::<false>(events);
    assert!(app.wheel.waiting());
    assert_eq!(app.timers.len(), 1);
    let wake = app.service_wake.expect("update wait deadline reconciled");
    assert!(wake < app.next_frame);
    assert_eq!(events.control_flow(), ControlFlow::WaitUntil(wake));
}

fn wheel_enabling_a_frame_task_rechecks_cadence_before_animating(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state ticking = false
  state ticks = 0
  action start
    ticking = true
    preventDefault()
  action tick
    ticks = ticks + 1
  task frames when ticking
    every(frame, tick)
  view
    box width=160 height=80 wheel=start
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let mut app = windowless_app(proxy, &plan);
    app.window = Some(window.clone());
    app.direct = false;
    app.pointer = (10., 10.);
    app.presenter.as_mut().unwrap().frame();
    app.next_frame = Instant::now() + Duration::from_secs(3600);
    app.window_event::<false>(
        events,
        window.id(),
        WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
            phase: TouchPhase::Moved,
        },
    );
    assert!(app.wheel.waiting());
    app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
    assert!(!app.wheel.waiting());
    assert!(app.redraw_pending);
    assert_eq!(
        events.control_flow(),
        ControlFlow::WaitUntil(app.next_frame)
    );
    let runner = app.presenter.as_ref().unwrap().host().runner();
    assert_eq!(
        runner.slot("ticking"),
        Some(&exact_runner::Value::Bool(true))
    );
    assert_eq!(
        runner.slot("ticks"),
        Some(&exact_runner::Value::Number(0.)),
        "new every(frame) task must wait for next_frame"
    );

    app.next_frame = app.started;
    app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
    assert!(!app.redraw_pending);
    let runner = app.presenter.as_ref().unwrap().host().runner();
    assert_eq!(runner.slot("ticks"), Some(&exact_runner::Value::Number(1.)));

    // Resample after the wheel pass: a redraw entering at 12 ms whose wheel
    // enables continuous frames and finishes at 24 ms must admit past a 16 ms
    // display deadline instead of deferring on the pre-flush timestamp.
    let (mut p, _) = Presenter::boot_with(
        &plan,
        (),
        (160., 80.),
        1.,
        Default::default(),
        exact_painted::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    p.frame();
    app.presenter = Some(p);
    let base = Instant::now();
    app.next_frame = base + Duration::from_millis(16);
    app.window_event::<false>(
        events,
        window.id(),
        WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
            phase: TouchPhase::Moved,
        },
    );
    assert!(app.wheel.waiting());
    let samples = [
        base + Duration::from_millis(12),
        base + Duration::from_millis(24),
    ];
    let mut index = 0;
    let admitted = app.admit_frame_with::<false>(events, || {
        let sample = samples[index];
        index += 1;
        sample
    });
    assert_eq!(index, 2);
    assert_eq!(admitted, Some(samples[1]));
    assert!(!app.wheel.waiting());
    assert!(!app.redraw_pending);
    assert_eq!(
        next_frame_deadline(app.next_frame, samples[1], Duration::from_millis(16)),
        base + Duration::from_millis(32)
    );
}

fn modal_wake_admits_one_idle_timer_when_minimized_and_when_drawn(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state a = 0
  state b = 0
  action first
    a = a + 1
  action second
    b = b + 1
  task one mount
    after(20, first, wait=idle, max=60000)
  task two mount
    after(20, second, wait=idle, max=60000)
  view
    text "Idle"
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let RawWindowHandle::Win32(raw) = window.window_handle().unwrap().as_raw() else {
        panic!("expected a Win32 window handle");
    };
    let mut app = windowless_app(proxy.clone(), &plan);
    app.window = Some(window);
    app.direct = false;
    app.modal.install(raw.hwnd.get(), proxy);
    let _dialog = app.modal.enter();
    assert!(app.modal.active());
    let check = |app: &App<()>, a: f64, b: f64| {
        let runner = app.presenter.as_ref().unwrap().host().runner();
        assert_eq!(runner.slot("a"), Some(&exact_runner::Value::Number(a)));
        assert_eq!(runner.slot("b"), Some(&exact_runner::Value::Number(b)));
    };
    for minimized in [true, false] {
        app.minimized = minimized;
        app.started = Instant::now() - Duration::from_millis(25);
        app.next_frame = app.started;
        let (mut p, _) = Presenter::boot_with(
            &plan,
            (),
            (160., 80.),
            1.,
            Default::default(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        p.set_live_clock(Some(exact_painted::presenter::wall_since(app.started)));
        p.frame();
        app.presenter = Some(p);
        app.service_event::<false>(events, crate::accessibility::Event::ModalWake);
        check(&app, 1., 0.);
        app.service_event::<false>(events, crate::accessibility::Event::ModalWake);
        check(&app, 1., 1.);
    }
}

fn modal_wakes_and_timers_preserve_idle_admission_in_a_native_modal_loop(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state saved = false
  action save
    saved = true
  task idle mount
    after(20, save, wait=idle, max=60000)
  view
    text "Idle"
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let RawWindowHandle::Win32(raw) = window.window_handle().unwrap().as_raw() else {
        panic!("expected a Win32 window handle");
    };
    let mut app = windowless_app(proxy.clone(), &plan);
    app.window = Some(window);
    app.direct = false;
    app.modal.install(raw.hwnd.get(), proxy);
    let _dialog = app.modal.enter();
    assert!(app.modal.active());
    for timer_callback in [false, true] {
        app.started = Instant::now() - Duration::from_millis(21);
        app.next_frame = app.started;
        let (mut p, _) = Presenter::boot_with(
            &plan,
            (),
            (160., 80.),
            1.,
            Default::default(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        p.set_live_clock(Some(exact_painted::presenter::wall_since(app.started)));
        p.frame();
        let epoch = p.native_timer_generation();
        app.presenter = Some(p);
        let event = if timer_callback {
            crate::accessibility::Event::Timer(crate::timers::Fired::synthetic(
                epoch,
                exact_runner::NativeTimer {
                    index: 0,
                    generation: 99,
                    due_ms: 0.,
                    interval_ms: 0,
                    tolerance_ms: 0,
                    once: true,
                },
            ))
        } else {
            crate::accessibility::Event::Wake
        };
        app.service_event::<false>(events, event);
        let runner = app.presenter.as_ref().unwrap().host().runner();
        assert_eq!(
            runner.slot("saved"),
            Some(&exact_runner::Value::Bool(true)),
            "timer_callback={timer_callback}"
        );
    }
}

#[allow(unsafe_code)]
fn sent_ime_composition_flushes_pending_wheel_and_marks_field_input(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    use std::cell::{OnceCell, RefCell};
    use windows_sys::Win32::{
        Foundation::HWND,
        UI::{
            Input::Ime::GCS_RESULTSTR,
            WindowsAndMessaging::{SendMessageW, MSG, WM_IME_COMPOSITION},
        },
    };

    let plan = contract::compile(
        r#"component App
  state count = 0
  action heard
    count = count + 1
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let RawWindowHandle::Win32(raw) = window.window_handle().unwrap().as_raw() else {
        panic!("expected a Win32 window handle");
    };
    let mut app = windowless_app(proxy, &plan);
    app.window = Some(window.clone());
    app.direct = false;
    app.pointer = (10., 10.);
    app.presenter.as_mut().unwrap().frame();
    let field_input = app.field_input.clone();
    let owner = Rc::new(OnceCell::new());
    let hook = service::editor_input_with(
        owner.clone(),
        field_input.clone(),
        || true,
        |raw| {
            unsafe { raw.cast::<MSG>().as_ref() }
                .is_some_and(|msg| msg.message == WM_IME_COMPOSITION)
        },
    );
    app.ime = crate::ime::InputMethod::new(hook);
    {
        let p = app.presenter.as_ref().unwrap();
        app.ime.sync(&window, p);
    }
    let app = Rc::new(RefCell::new(app));
    assert!(owner.set(Rc::downgrade(&app)).is_ok());

    let wheel = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        phase: TouchPhase::Moved,
    };
    app.borrow_mut()
        .window_event::<false>(events, window.id(), wheel);
    assert!(app.borrow().wheel.waiting());
    assert_eq!(
        app.borrow()
            .presenter
            .as_ref()
            .unwrap()
            .host()
            .runner()
            .slot("count"),
        Some(&exact_runner::Value::Number(0.))
    );
    assert!(!field_input.get());

    // A synchronous WM_IME_COMPOSITION must flush pending wheel input and
    // record pending field edits before the next wheel report arrives.
    let result = unsafe {
        SendMessageW(
            raw.hwnd.get() as HWND,
            WM_IME_COMPOSITION,
            0,
            GCS_RESULTSTR as isize,
        )
    };
    assert_eq!(result, 0);
    assert!(!app.borrow().wheel.waiting());
    assert!(field_input.get());
    assert_eq!(
        app.borrow()
            .presenter
            .as_ref()
            .unwrap()
            .host()
            .runner()
            .slot("count"),
        Some(&exact_runner::Value::Number(1.))
    );

    let wheel2 = WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        phase: TouchPhase::Moved,
    };
    app.borrow_mut()
        .window_event::<false>(events, window.id(), wheel2);
    assert!(!field_input.get(), "queue_wheel drains pending field edits");
    assert!(app.borrow().wheel.waiting());
}

#[allow(unsafe_code)]
fn pending_appearance_change_flushes_waiting_wheel_on_service_turn(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    use windows_sys::{
        core::w,
        Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{SendMessageW, WM_SETTINGCHANGE},
        },
    };

    let plan = contract::compile(
        r#"component App
  state count = 0
  action heard
    count = count + 1
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let RawWindowHandle::Win32(raw) = window.window_handle().unwrap().as_raw() else {
        panic!("expected a Win32 window handle");
    };
    let mut app = windowless_app(proxy.clone(), &plan);
    app.window = Some(window.clone());
    app.direct = false;
    app.frame_limit = Some(u64::MAX);
    app.pointer = (10., 10.);
    app.presenter.as_mut().unwrap().frame();
    app.appearance.install(raw.hwnd.get(), proxy);
    app.next_frame = Instant::now() + Duration::from_secs(3600);
    app.test_now_ms = Some(10.);

    let wheel = || WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        phase: TouchPhase::Moved,
    };
    app.window_event::<false>(events, window.id(), wheel());
    assert!(app.wheel.waiting());
    assert_eq!(
        app.presenter
            .as_ref()
            .unwrap()
            .host()
            .runner()
            .slot("count"),
        Some(&exact_runner::Value::Number(0.))
    );

    // A settings broadcast sets the appearance flag and wakes the loop via WM_NULL.
    // The intervening `about_to_wait` must flush the first wheel before refreshing preferences.
    unsafe {
        SendMessageW(
            raw.hwnd.get() as HWND,
            WM_SETTINGCHANGE,
            0,
            w!("intl") as isize,
        );
    }
    assert!(app.appearance.pending());
    app.about_to_wait::<false>(events);
    assert!(!app.wheel.waiting());
    assert!(!app.appearance.pending());
    assert_eq!(
        app.presenter
            .as_ref()
            .unwrap()
            .host()
            .runner()
            .slot("count"),
        Some(&exact_runner::Value::Number(1.))
    );

    app.test_now_ms = Some(11.);
    app.window_event::<false>(events, window.id(), wheel());
    assert!(app.wheel.waiting());
}

fn reconcile_wheel_wait_preserves_the_next_dxgi_present_poll(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state count = 0
  action heard
    count = count + 1
    preventDefault()
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let mut app = windowless_app(proxy, &plan);
    app.window = Some(window.clone());
    app.direct = false;
    app.frame_limit = Some(u64::MAX);
    app.pointer = (10., 10.);
    app.presenter.as_mut().unwrap().frame();
    let carried = app.presenter.as_mut().unwrap().picture_carried();
    let now = Instant::now();
    let poll_at = now + Duration::from_secs(10);
    app.presents
        .wait_for_test(carried, 1, 16.0, 120_000.0, poll_at);
    app.next_frame = now + Duration::from_secs(3600);
    app.test_now_ms = Some(10.);

    app.window_event::<false>(
        events,
        window.id(),
        WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
            phase: TouchPhase::Moved,
        },
    );
    app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
    app.about_to_wait::<false>(events);
    assert!(app.wheel.waiting());
    assert_eq!(app.service_wake, Some(poll_at));
    assert_eq!(events.control_flow(), ControlFlow::WaitUntil(poll_at));

    // Once the DXGI poll time arrives (well before the 120 s fallback deadline),
    // reconciling the wheel wait must service the poll instead of waiting for paint.
    app.presents
        .wait_for_test(carried, 1, 16.0, 120_000.0, app.started);
    app.about_to_wait::<false>(events);
    assert!(!app.wheel.waiting());
    assert_eq!(app.presents.next_poll(), None);
    assert_eq!(
        app.presenter
            .as_ref()
            .unwrap()
            .host()
            .runner()
            .slot("count"),
        Some(&exact_runner::Value::Number(1.))
    );
}

fn windowed_agent_wheel_coalescing_ignores_wall_uptime(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let plan = contract::compile(
        r#"component App
  state count = 0
  state fired = 0
  action heard
    count = count + 1
    preventDefault()
  action late
    fired = fired + 1
  task delay mount
    after(500, late)
  view
    box width=160 height=80 wheel=heard
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(160, 80)),
            )
            .unwrap(),
    );
    let wheel = || WindowEvent::MouseWheel {
        device_id: DeviceId::dummy(),
        delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., -1.)),
        phase: TouchPhase::Moved,
    };
    for uptime_ms in [100_u64, 2_000_u64] {
        let mut app = windowless_app(proxy.clone(), &plan);
        app.config.agent = true;
        app.window = Some(window.clone());
        app.direct = false;
        app.pointer = (10., 10.);
        app.started = Instant::now() - Duration::from_millis(uptime_ms);
        app.presenter.as_mut().unwrap().frame();

        app.window_event::<false>(events, window.id(), wheel());
        app.about_to_wait::<false>(events);
        assert!(
            app.wheel.waiting(),
            "virtual timer must not flush wheel at {uptime_ms} ms uptime"
        );
        assert_eq!(app.service_wake, None);
        assert_eq!(events.control_flow(), ControlFlow::Wait);

        app.window_event::<false>(events, window.id(), wheel());
        app.window_event::<false>(events, window.id(), WindowEvent::RedrawRequested);
        assert!(!app.wheel.waiting());
        assert!(!app.failed);
        let runner = app.presenter.as_ref().unwrap().host().runner();
        assert_eq!(
            runner.slot("count"),
            Some(&exact_runner::Value::Number(1.)),
            "two reports coalesce at {uptime_ms} ms uptime"
        );
        assert_eq!(
            runner.slot("fired"),
            Some(&exact_runner::Value::Number(0.)),
            "virtual timer stays pending at {uptime_ms} ms uptime"
        );
    }
}

fn precision_touchpad_and_high_res_wheel_snap_through_app_window_event(
    events: &ActiveEventLoop,
    proxy: EventLoopProxy<crate::accessibility::Event>,
) {
    let lines_per_notch = crate::wheel::preferences()[1];
    let step = (lines_per_notch as f32 * crate::wheel::LINE).min(400.);
    if lines_per_notch == 0 || step >= 120. {
        return;
    }
    let plan = contract::compile(
        r#"component App
  view
    column width=400 height=800
      scroll testId="near" width=400 height=400 scroll-snap-type="y"
        column
          for i in [0, 1, 2, 3] key=i
            view width=400 height=400 flex-shrink=0 scroll-snap-align="start"
      scroll testId="pager" width=400 height=400 scroll-snap-type="y mandatory"
        column
          for i in [0, 1, 2, 3] key=i
            view width=400 height=400 flex-shrink=0 scroll-snap-align="start"
"#,
    )
    .unwrap()
    .encode();
    let window = Rc::new(
        events
            .create_window(
                Window::default_attributes()
                    .with_visible(false)
                    .with_inner_size(PhysicalSize::new(400, 800)),
            )
            .unwrap(),
    );
    let mut app = windowless_app(proxy, &plan);
    app.window = Some(window.clone());
    app.direct = false;
    app.frame_limit = Some(u64::MAX);
    {
        let p = app.presenter.as_mut().unwrap();
        p.resize(400., 800.);
        let mut prefs = p.host().runner().viewport().preferences;
        prefs.reduced_motion = true;
        assert!(p.set_preferences(prefs).is_none());
        p.frame();
    }
    let id = |app: &App<()>, name: &str| {
        let k = app.presenter.as_ref().unwrap().host().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let near = id(&app, "near");
    let pager = id(&app, "pager");
    let mut now_ms = 10.;

    // 1. Precision touchpad: fractional ticks + a mid-swipe whole -1.0 line
    // frame (no raw mouse wheel) stay FineLines and rest at nearest (0 on pager).
    app.pointer = (200., 600.);
    for dy in [-0.25, -1., -0.25] {
        now_ms += 8.;
        app.test_now_ms = Some(now_ms);
        app.window_event::<false>(
            events,
            window.id(),
            WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::LineDelta(0., dy),
                phase: TouchPhase::Moved,
            },
        );
    }
    app.flush_wheel_and_sync();
    assert!((app.presenter.as_ref().unwrap().scroll_of(pager).1 - 1.5 * step).abs() < 0.05);
    now_ms += 100.;
    app.test_now_ms = Some(now_ms);
    assert!(app.presenter.as_mut().unwrap().advance(now_ms).is_none());
    assert_eq!(app.presenter.as_ref().unwrap().scroll_of(pager).1, 0.);

    // 2. Precision touchpad on proximity: moves past 1/3 port (133 pt) and stays free.
    app.pointer = (200., 200.);
    let ticks = (200. / (step / 12.)).round() as usize;
    for _ in 0..ticks {
        now_ms += 8.;
        app.test_now_ms = Some(now_ms);
        app.window_event::<false>(
            events,
            window.id(),
            WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::LineDelta(0., -1. / 12.),
                phase: TouchPhase::Moved,
            },
        );
        app.flush_wheel_and_sync();
    }
    let expected_near = ticks as f32 * (step / 12.);
    now_ms += 100.;
    app.test_now_ms = Some(now_ms);
    assert!(app.presenter.as_mut().unwrap().advance(now_ms).is_none());
    assert!((app.presenter.as_ref().unwrap().scroll_of(near).1 - expected_near).abs() < 0.5);

    // 3. High-resolution mouse wheel (RIM_TYPEMOUSE raw event matching -0.25 line)
    // settles in travel direction and advances the mandatory pager from 0 to 400.
    app.pointer = (200., 600.);
    for _ in 0..2 {
        now_ms += 8.;
        app.test_now_ms = Some(now_ms);
        app.wheel.record_raw_mouse_wheel(0., -0.25, now_ms);
        app.window_event::<false>(
            events,
            window.id(),
            WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::LineDelta(0., -0.25),
                phase: TouchPhase::Moved,
            },
        );
    }
    app.flush_wheel_and_sync();
    assert!((app.presenter.as_ref().unwrap().scroll_of(pager).1 - 0.5 * step).abs() < 0.05);
    now_ms += 100.;
    app.test_now_ms = Some(now_ms);
    assert!(app.presenter.as_mut().unwrap().advance(now_ms).is_none());
    assert_eq!(app.presenter.as_ref().unwrap().scroll_of(pager).1, 400.);
}
