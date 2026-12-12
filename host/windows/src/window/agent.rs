//! Stdio drives an opted-in Windows desktop on the window thread.
use exact_painted::Presenter;
use exact_runner::{json::field_num, DataSource};
use serde_json::json;

/// The windowed driver announces `ready` only after the presenter has acknowledged first pixel
/// (activating its data module and connecting hatches): after a successful window frame when
/// visible, or after `first_pixel_unshown` on a hidden launch.
pub(crate) fn ready_to_announce<D: DataSource>(
    presenter: Option<&Presenter<D>>,
    hidden: bool,
    frames: u64,
) -> bool {
    presenter.is_some_and(|p| p.first_pixel_told() && (hidden || frames > 0))
}

/// Install the desktop URL opener only outside agent mode, so a windowed drive keeps the
/// headless agent's opener behavior and never launches the user's browser.
pub(crate) fn install_url_opener<D: DataSource>(
    presenter: &mut Presenter<D>,
    agent: bool,
    open: impl Fn(&str) -> Result<(), String> + 'static,
) {
    if !agent {
        presenter.set_url_opener(open);
    }
}

/// Caret blinking runs only while focused, visible, clean, and not driven by display or animation
/// frames. Both `blink` and `wait` read this predicate so `wait` never schedules an expired caret
/// deadline that `blink` would skip.
pub(crate) fn caret_eligible<D: DataSource>(
    presenter: &Presenter<D>,
    focused: bool,
    visible: bool,
) -> bool {
    focused
        && visible
        && !presenter.dirty()
        && !presenter.wants_display_frames()
        && !presenter.needs_animation_frame()
}

/// Continuous display-cadence redraws run when bounded by a frame limit, or outside agent mode
/// while the presenter wants display or animation frames.
pub(crate) fn continuous_frames<D: DataSource>(
    presenter: Option<&Presenter<D>>,
    frame_limit: Option<u64>,
    agent: bool,
) -> bool {
    frame_limit.is_some()
        || (!agent
            && presenter.is_some_and(|p| p.wants_display_frames() || p.needs_animation_frame()))
}

/// Runner service time for `wait`: virtual presenter time in agent mode, or wall clock since
/// launch otherwise (never a wheel test's `test_now_ms`).
pub(crate) fn service_now_ms<D: DataSource>(
    presenter: &Presenter<D>,
    started: std::time::Instant,
    agent: bool,
) -> f64 {
    if agent {
        presenter.host().now()
    } else {
        started.elapsed().as_secs_f64() * 1000.0
    }
}

/// Answer one stdio request against a windowed presenter, reporting the window owner's confirmed
/// full-screen observation in `state.windows[0].fullScreen` without appending unmasked string
/// fields after masking.
pub(crate) fn answer_window<D: DataSource + Default>(
    presenter: &mut Presenter<D>,
    line: &str,
    native_scale: f32,
    full_screen: bool,
) -> String {
    let op = exact_painted::agent::carrier_op(line);
    if op.as_deref() == Some("quit") {
        return json!({"quit": true}).to_string();
    }
    let reply =
        exact_painted::agent::handle_for_window_at_native_scale(presenter, line, native_scale);
    if op.as_deref() == Some("state") && field_num(line, "id").is_none() {
        if let Ok(serde_json::Value::Object(mut state)) = serde_json::from_str(&reply) {
            if !state.contains_key("error") {
                state.insert("windows".into(), json!([{"fullScreen": full_screen}]));
                return json!(state).to_string();
            }
        }
    }
    reply
}

#[cfg(windows)]
mod os {
    use super::super::*;
    use super::answer_window;
    use crate::accessibility::Event;
    use serde_json::json;
    use std::io::{self, BufRead, Read, Write};

    const LINE_BYTES: u64 = 32 * 1024 * 1024;
    const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

    pub(in crate::window) fn start<D: DataSource>(
        app: &App<D>,
        boot_error: Option<&str>,
    ) -> Result<(), String> {
        let proxy = app.proxy.clone();
        let ready = json!({
            "ready": true, "boot": app.started.elapsed().as_secs_f64() * 1000.,
            "views": app.presenter.as_ref().map_or(0, Presenter::node_count), "error": boot_error
        });
        std::thread::Builder::new()
            .name("windows-agent".into())
            .spawn(move || {
                if let Err(error) = serve(&proxy, ready) {
                    eprintln!("exact-windows agent: {error}");
                }
                drop(proxy.send_event(Event::AgentClosed));
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn serve(proxy: &EventLoopProxy<Event>, ready: serde_json::Value) -> io::Result<()> {
        let mut input = io::stdin().lock();
        let mut output = io::stdout();
        let mut line = String::new();
        writeln!(output, "{ready}")?;
        output.flush()?;
        while input.by_ref().take(LINE_BYTES).read_line(&mut line)? != 0 {
            if !line.ends_with('\n') {
                return Err(io::Error::other(
                    "agent request has no newline within 32 MiB",
                ));
            }
            let (reply, receive) = std::sync::mpsc::sync_channel(1);
            let quit = exact_painted::agent::carrier_op(&line).as_deref() == Some("quit");
            proxy
                .send_event(Event::Agent(std::mem::take(&mut line), reply))
                .map_err(|_| io::Error::other("the window's event loop has ended"))?;
            let answer = receive
                .recv_timeout(REPLY_TIMEOUT)
                .map_err(io::Error::other)?;
            writeln!(output, "{answer}")?;
            output.flush()?;
            if quit {
                break;
            }
        }
        Ok(())
    }

    impl<D: DataSource + Default + 'static> App<D> {
        pub(in crate::window) fn agent_answer(&mut self, line: &str) -> String {
            if exact_painted::agent::carrier_op(line).as_deref() == Some("quit") {
                return json!({"quit": true}).to_string();
            }
            let (Some(presenter), Some(window)) = (&mut self.presenter, &self.window) else {
                return exact_runner::json::error("the window is unavailable");
            };
            answer_window(
                presenter,
                line,
                window.scale_factor() as f32,
                self.fullscreen.reported_fullscreen(),
            )
        }
    }
}

#[cfg(windows)]
pub(super) use os::start;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_painted::presenter::PainterChoice;

    #[derive(Default)]
    struct ProbeHatch;
    impl exact_painted::Hatches for ProbeHatch {}

    fn boot(plan: &[u8], viewport: (f32, f32)) -> Presenter<()> {
        let (p, error) = Presenter::boot_with(
            plan,
            (),
            viewport,
            1.,
            Default::default(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p
    }

    fn boot_source(source: &str, viewport: (f32, f32)) -> Presenter<()> {
        let plan = contract::compile(source).unwrap().encode();
        boot(&plan, viewport)
    }

    fn boot_hatched() -> Presenter<()> {
        let mut p = boot_source(
            "component App\n  view\n    column hatch=\"probe\" width=40 height=40\n",
            (300., 200.),
        );
        p.set_hatches(Some(exact_painted::hatches::install::<ProbeHatch>(&[
            "probe",
        ])));
        p
    }

    fn state(p: &mut Presenter<()>) -> serde_json::Value {
        serde_json::from_str(&exact_painted::agent::handle_for_window_at_native_scale(
            p,
            r#"{"op":"state"}"#,
            1.0,
        ))
        .unwrap()
    }

    #[test]
    fn windowed_agent_waits_for_first_pixel_on_visible_and_hidden_launches() {
        assert!(!ready_to_announce::<()>(None, true, 0));
        assert!(!ready_to_announce::<()>(None, false, 1));
        // Visible launch: not ready before the first presented frame and first_pixel(); querying
        // state before then exposes no live hatches.
        let mut visible = boot_hatched();
        assert!(!ready_to_announce(Some(&visible), false, 0));
        assert!(!ready_to_announce(Some(&visible), false, 1));
        assert_eq!(
            state(&mut visible)["hatches"]["words"],
            serde_json::json!({})
        );

        let _ = visible.frame();
        visible.first_pixel();
        assert!(!ready_to_announce(Some(&visible), false, 0));
        assert!(ready_to_announce(Some(&visible), false, 1));
        assert!(
            state(&mut visible)["hatches"]["words"]
                .get("probe")
                .is_some(),
            "visible first pixel must connect hatches before ready"
        );

        // Hidden launch: ready after first_pixel_unshown() even with zero presented window frames.
        let mut hidden = boot_hatched();
        assert!(!ready_to_announce(Some(&hidden), true, 0));
        hidden.first_pixel_unshown();
        assert!(ready_to_announce(Some(&hidden), true, 0));
        assert!(
            state(&mut hidden)["hatches"]["words"]
                .get("probe")
                .is_some(),
            "hidden first_pixel_unshown must connect hatches before ready"
        );
    }

    #[test]
    fn windowed_agent_state_masks_password_and_reports_fullscreen() {
        let mut p = boot_source(
            r#"component App
  state secret = "hunter2"
  view
    column
      head title=secret
      input type="password" value=secret testId="pw"
"#,
            (400., 300.),
        );

        let reply = answer_window(&mut p, r#"{"op":"state"}"#, 1.0, false);
        assert!(
            !reply.contains("hunter2"),
            "windowed state leaked live password: {reply}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(parsed["head"]["title"], "•••");
        assert_eq!(parsed["device"]["fullscreen"], false);
        assert_eq!(parsed["windows"], json!([{"fullScreen": false}]));

        assert_eq!(
            p.set_window_display(
                (1920., 1080.),
                1.0,
                exact_runner::viewport::DisplayMode::Fullscreen,
                true,
                None,
            ),
            None
        );
        let reply = answer_window(&mut p, r#"{"op":"state"}"#, 1.0, true);
        assert!(
            !reply.contains("hunter2"),
            "windowed full-screen state leaked live password: {reply}"
        );
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(parsed["device"]["fullscreen"], true);
        assert_eq!(parsed["windows"], json!([{"fullScreen": true}]));

        // Agent state reports the window owner's observed bit even when Contract's published
        // display mode disagreed after a double failure.
        let reply = answer_window(&mut p, r#"{"op":"state"}"#, 1.0, false);
        let parsed: serde_json::Value = serde_json::from_str(&reply).unwrap();
        assert_eq!(parsed["device"]["fullscreen"], true);
        assert_eq!(parsed["windows"], json!([{"fullScreen": false}]));
    }

    #[test]
    fn windowed_agent_does_not_install_desktop_url_opener() {
        use std::{cell::RefCell, rc::Rc};

        let plan = contract::compile(
            r#"component App
  state status = "idle"
  action open
    openURL("https://example.com/", "opened")
  action answered(value: string)
    status = value
  view
    column
      button "Open" press=open testId="open"
      input id="opened" change=answered
"#,
        )
        .unwrap()
        .encode();

        // Agent mode: desktop URL opener must not be installed, keeping headless agent behavior.
        let mut agent_p = boot(&plan, (400., 300.));
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let seen = opened.clone();
        install_url_opener(&mut agent_p, true, move |url| {
            seen.borrow_mut().push(url.to_owned());
            Ok(())
        });
        let key = agent_p.host().kernel().find_by_test_id("open")[0];
        let id = agent_p.host().kernel().node_by_key(key).unwrap().id;
        let _ = answer_window(
            &mut agent_p,
            &json!({"op": "tap", "id": id}).to_string(),
            1.0,
            false,
        );
        assert!(
            opened.borrow().is_empty(),
            "agent drive invoked desktop URL opener: {:?}",
            opened.borrow()
        );
        let state: serde_json::Value = serde_json::from_str(&answer_window(
            &mut agent_p,
            r#"{"op":"state"}"#,
            1.0,
            false,
        ))
        .unwrap();
        assert_eq!(state["slots"]["status"], "failed");

        // Outside agent mode: desktop URL opener is installed and answers openURL.
        let mut live_p = boot(&plan, (400., 300.));
        let opened = Rc::new(RefCell::new(Vec::<String>::new()));
        let seen = opened.clone();
        install_url_opener(&mut live_p, false, move |url| {
            seen.borrow_mut().push(url.to_owned());
            Ok(())
        });
        let key = live_p.host().kernel().find_by_test_id("open")[0];
        let id = live_p.host().kernel().node_by_key(key).unwrap().id;
        live_p.tap(id).unwrap();
        live_p.run_commands(|| ());
        assert_eq!(opened.borrow().as_slice(), ["https://example.com/"]);
        let state: serde_json::Value =
            serde_json::from_str(&exact_runner::agent::state(live_p.host().runner())).unwrap();
        assert_eq!(state["slots"]["status"], "opened");
    }

    #[test]
    fn windowed_agent_suppresses_caret_when_frames_are_wanted_without_animating() {
        let mut p = boot_source(
            "component App\n  state ticks = 0\n  action tick\n    ticks = ticks + 1\n  task f mount\n    every(frame, tick)\n  view\n    input testId=\"field\"\n",
            (400., 300.),
        );
        let _ = p.frame();
        assert!(!p.dirty());
        assert!(p.wants_display_frames());
        // Caret wakes follow presenter frame demand regardless of agent mode, while automatic
        // continuous redraws stay off in agent mode unless bounded by a frame limit.
        assert!(!caret_eligible(&p, true, true));
        assert!(!continuous_frames(Some(&p), None, true));
        assert!(continuous_frames(Some(&p), None, false));
        assert!(continuous_frames(Some(&p), Some(10), true));

        let mut idle_p = boot_source(
            "component App\n  view\n    input testId=\"field\"\n",
            (400., 300.),
        );
        assert!(
            !caret_eligible(&idle_p, true, true),
            "dirty suppresses caret"
        );
        let _ = idle_p.frame();
        assert!(caret_eligible(&idle_p, true, true));
        assert!(!caret_eligible(&idle_p, false, true));
        assert!(!caret_eligible(&idle_p, true, false));
        assert!(!continuous_frames(Some(&idle_p), None, false));
    }

    #[test]
    fn service_now_ms_uses_wall_clock_outside_agent_and_presenter_time_in_agent() {
        use std::time::{Duration, Instant};

        let mut p = boot_source("component App\n  view\n    text \"idle\"\n", (400., 300.));
        let started = Instant::now() - Duration::from_millis(200);
        assert!(service_now_ms(&p, started, false) >= 150.0);
        assert_eq!(service_now_ms(&p, started, true), 0.0);
        assert_eq!(p.clock(42.0), (42.0, None));
        assert_eq!(service_now_ms(&p, started, true), 42.0);
    }

    #[test]
    fn windowed_agent_routes_source_holds_before_quit_and_state() {
        let mut l = exact_runner::time::Launch::NONE;
        l.faults = Some(String::new());
        let mut p = exact_runner::time::launching_with(l, || {
            boot_source("component App\n  view\n    text \"idle\"\n", (400., 300.))
        });
        let hold_quit = r#"{"\u006fp":"prefer","op":"quit","faults":{"holdSource":"feed"}}"#;
        let hold_state = r#"{"\u006fp":"prefer","op":"state","faults":{"holdSource":"feed"}}"#;
        let rel_quit = r#"{"\u006fp":"prefer","op":"quit","faults":{"releaseSource":"feed"}}"#;
        let parse = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
        let armed = parse(answer_window(&mut p, hold_quit, 1.0, false));
        assert_eq!(armed["faults"][0]["family"], "holdSource");
        let kept = parse(answer_window(&mut p, hold_state, 1.0, true));
        assert!(kept["faults"][0]["family"] == "holdSource" && kept.get("windows").is_none());
        let released = parse(answer_window(&mut p, rel_quit, 1.0, false));
        assert_eq!(released["faults"], json!([]));
    }
}
