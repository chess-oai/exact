use super::*;
use exact_runner::{DataError, Value};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

fn desktop_presenter<D: DataSource>(source: &str, data: D) -> Presenter<D> {
    let plan = contract::compile(source).unwrap().encode();
    desktop_plan(&plan, data)
}

fn desktop_plan<D: DataSource>(plan: &[u8], data: D) -> Presenter<D> {
    let (mut presenter, warning) = Presenter::boot_with(
        plan,
        data,
        (320.0, 240.0),
        1.0,
        std::path::PathBuf::new(),
        exact_painted::presenter::PainterChoice::Cpu,
    )
    .unwrap();
    assert_eq!(warning, None);
    presenter.presents_pictures(true);
    assert_eq!(apply_initial_desktop_page(&mut presenter), None);
    presenter
}

const LAUNCH_DOCUMENT: &str = r#"component App
  state focused = "before focus"
  state opened = ""
  action onFocus
    focused = "after focus"
  action moveFocus
    focus("editor")
  action open(path: string)
    opened = focused
  task idle mount
    after(10, moveFocus, wait=idle)
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
      text opened testId="opened"
"#;

fn hidden_with_launch_document<D: DataSource>(
    source: &str,
    data: D,
) -> (Presenter<D>, Rc<Cell<f64>>) {
    let mut presenter = desktop_presenter(source, data);
    let wall_ms = hide_before_first_paint(&mut presenter, 9.0, Some("launch.md"));
    (presenter, wall_ms)
}

fn hide_before_first_paint<D: DataSource>(
    presenter: &mut Presenter<D>,
    hide_ms: f64,
    document: Option<&str>,
) -> Rc<Cell<f64>> {
    let wall_ms = Rc::new(Cell::new(0.0));
    let clock = wall_ms.clone();
    presenter.set_live_clock(Some(Rc::new(move || clock.get())));
    assert_eq!(presenter.data_state(), 0);
    if let Some(path) = document {
        presenter.open_document_when_active(path.into());
    }
    wall_ms.set(hide_ms);
    assert_eq!(apply_hide_page(presenter), None);
    assert!(!presenter.first_pixel_told());
    wall_ms
}

fn opened<D: DataSource>(presenter: &Presenter<D>) -> Option<&str> {
    presenter
        .host()
        .runner()
        .slot("opened")
        .and_then(Value::as_str)
}

fn timer_arms_change(action: &str) -> String {
    LAUNCH_DOCUMENT.replace(
        "  task idle mount\n    after(10, moveFocus, wait=idle)",
        &format!(
            "  state armed = false
  action arm
    armed = true
  task start mount
    after(10, arm)
  task next when armed key=armed
    change({action})"
        ),
    )
}

#[test]
fn hidden_first_paint_dispatches_idle_commands_before_opening_the_launch_document() {
    let (mut presenter, wall_ms) = hidden_with_launch_document(LAUNCH_DOCUMENT, ());
    assert!(!presenter.host().runner().waits().idle.held);
    wall_ms.set(10.0);
    assert_eq!(
        desktop_turn(&mut presenter, wall_ms.get(), true, || ()),
        None
    );
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_first_paint_dispatches_frame_timer_commands_before_opening_the_launch_document() {
    let source = LAUNCH_DOCUMENT.replace("wait=idle", "wait=frame");
    let (mut presenter, wall_ms) = hidden_with_launch_document(&source, ());
    wall_ms.set(10.0);
    assert_eq!(
        desktop_turn(&mut presenter, wall_ms.get(), true, || ()),
        None
    );
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_launch_document_waits_for_idle_enabled_by_focus() {
    let source = LAUNCH_DOCUMENT
        .replace(
            "  task idle mount",
            "  state blocking = true
  action block
    focused = \"blocker fired\"
  action unblock
    blocking = false
  action focusBlocker
    focus(\"blocker\")
  task blocked when blocking
    after(20, block)
  task cancel mount
    after(10, focusBlocker)
  task idle mount",
        )
        .replace(
            "      input id=\"editor\"",
            "      input id=\"blocker\" focus=unblock\n      input id=\"editor\"",
        );
    let (mut presenter, wall_ms) = hidden_with_launch_document(&source, ());
    wall_ms.set(10.0);
    assert_eq!(desktop_turn(&mut presenter, 10.0, true, || ()), None);
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_launch_document_matches_delivery_one_turn_later() {
    // Generate in one order so the cases stay fixed regardless of thread order.
    let mut seed = 2660_u32;
    let mut draw = |bound| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % bound
    };
    let waits = ["", ", wait=frame", ", wait=idle"];
    let plans: Vec<_> = (0..32)
        .map(|_| {
            let act_ms = 6 + draw(7);
            let act_wait = waits[draw(3) as usize];
            let move_ms = 6 + draw(7);
            let move_wait = waits[draw(3) as usize];
            let block_ms = 14 + draw(12);
            let armed_timer =
                ["change(moveFocus)", "after(1, moveFocus, wait=frame)"][draw(2) as usize];
            let source = format!(
                r#"component App
  state trace = "start"
  state opened = ""
  state blocking = true
  state armed = false
  action unblock
    trace = trace + " U"
    blocking = false
    armed = true
  action act
    trace = trace + " A"
    focus("blocker")
  action moveFocus
    trace = trace + " M"
    focus("first")
  action redirect
    trace = trace + " R"
    focus("editor")
  action onFocus
    trace = trace + " F"
  action block
    trace = trace + " B"
  action open(path: string)
    opened = trace
  task actTimer mount
    after({act_ms}, act{act_wait})
  task moveTimer mount
    after({move_ms}, moveFocus{move_wait})
  task blocked when blocking
    after({block_ms}, block)
  task armedTimer when armed key=armed
    {armed_timer}
  view
    column
      input testId="open-file" change=open
      input id="blocker" focus=unblock
      input id="first" focus=redirect
      input id="editor" focus=onFocus
"#
            );
            let plan = contract::compile(&source).unwrap().encode();
            let times: Vec<_> = (0..64)
                .map(|_| {
                    let hide_ms = draw(13);
                    (hide_ms, hide_ms + draw(13))
                })
                .collect();
            (source, plan, times)
        })
        .collect();

    std::thread::scope(|scope| {
        for plans in plans.chunks(8) {
            scope.spawn(move || {
                for (source, plan, times) in plans {
                    for &(hide_ms, turn_ms) in times {
                        let (hide_ms, turn_ms) = (f64::from(hide_ms), f64::from(turn_ms));
                        let mut early = desktop_plan(plan, ());
                        let wall_ms =
                            hide_before_first_paint(&mut early, hide_ms, Some("launch.md"));
                        wall_ms.set(turn_ms);
                        let turn = (1..=4)
                            .find(|_| {
                                assert_eq!(desktop_turn(&mut early, turn_ms, true, || ()), None);
                                opened(&early) != Some("")
                            })
                            .expect("the launch document opens within four turns");

                        let mut late = desktop_plan(plan, ());
                        let wall_ms = hide_before_first_paint(&mut late, hide_ms, None);
                        wall_ms.set(turn_ms);
                        for _ in 0..=turn {
                            assert_eq!(desktop_turn(&mut late, turn_ms, true, || ()), None);
                        }
                        assert_eq!(late.data_state(), 1);
                        late.open_document_when_active("launch.md".into());
                        assert_eq!(
                            opened(&early),
                            opened(&late),
                            "hide at {hide_ms} ms, turn {turn} at {turn_ms} ms\n{source}",
                        );
                    }
                }
            });
        }
    });
}

#[test]
fn hidden_preload_completion_dispatches_idle_commands_before_opening_the_launch_document() {
    type Wake = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    struct LoadingData {
        preloaded: Rc<Cell<bool>>,
        wake: Rc<RefCell<Option<Wake>>>,
    }
    impl DataSource for LoadingData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn preload(&self) -> Result<bool, DataError> {
            Ok(self.preloaded.get())
        }
        fn when_preloaded(&self, wake: Wake) {
            *self.wake.borrow_mut() = Some(wake);
        }
    }

    let data = LoadingData::default();
    let (preloaded, wake) = (data.preloaded.clone(), data.wake.clone());
    let (mut presenter, wall_ms) = hidden_with_launch_document(LAUNCH_DOCUMENT, data);
    wall_ms.set(10.0);
    presenter.timer_observation(false, false, true);
    assert_eq!(
        desktop_turn(&mut presenter, wall_ms.get(), true, LoadingData::default),
        None
    );
    assert!(presenter.first_pixel_told());
    assert!(presenter.last_frame_succeeded());
    assert!(presenter.data_activating());
    assert!(presenter.host().runner().waits().idle.held);
    assert_eq!(opened(&presenter), Some(""));

    preloaded.set(true);
    wake.borrow_mut().take().expect("preload wake registered")();
    presenter.timer_observation(false, false, false);
    assert_eq!(
        desktop_turn(&mut presenter, wall_ms.get(), true, LoadingData::default),
        None
    );
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_launch_document_waits_for_a_change_action_armed_by_a_due_timer() {
    let source = timer_arms_change("moveFocus");
    let (mut presenter, wall_ms) = hidden_with_launch_document(&source, ());
    wall_ms.set(10.0);
    assert_eq!(presenter.host().runner().timer_due_ms(), Some(10.0));
    assert_eq!(desktop_turn(&mut presenter, 10.0, true, || ()), None);
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_launch_document_waits_for_focus_redirected_by_an_idle_timer() {
    let source = LAUNCH_DOCUMENT
        .replace(
            "  action moveFocus\n    focus(\"editor\")",
            "  action redirect
    focus(\"editor\")
  action moveFocus
    focus(\"first\")",
        )
        .replace(
            "      input id=\"editor\"",
            "      input id=\"first\" focus=redirect\n      input id=\"editor\"",
        );
    let (mut presenter, wall_ms) = hidden_with_launch_document(&source, ());
    wall_ms.set(10.0);
    assert_eq!(desktop_turn(&mut presenter, 10.0, true, || ()), None);
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn hidden_launch_document_waits_after_the_command_drain_reaches_its_bound() {
    let source = LAUNCH_DOCUMENT
        .replace(
            "  action moveFocus\n    focus(\"editor\")",
            "  state moves = 0
  action first
    moves = moves + 1
    if moves < 17
      focus(\"second\")
    else
      focus(\"editor\")
  action second
    moves = moves + 1
    focus(\"first\")
  action moveFocus
    focus(\"first\")",
        )
        .replace(
            "      input id=\"editor\"",
            "      input id=\"first\" focus=first
      input id=\"second\" focus=second
      input id=\"editor\"",
        );
    let (mut presenter, wall_ms) = hidden_with_launch_document(&source, ());
    wall_ms.set(10.0);
    assert_eq!(desktop_turn(&mut presenter, 10.0, true, || ()), None);
    assert!(!presenter.first_pixel_told());
    assert_eq!(
        presenter.host().runner().slot("moves"),
        Some(&Value::Number(16.0))
    );
    assert_eq!(opened(&presenter), Some(""));
    assert_eq!(presenter.host().runner().timer_due_ms(), None);
    let fd = presenter.executor_fd();
    assert!(crate::event_loop::poll(&[fd], fd, 0).expect("poll deferred turn wake"));

    assert_eq!(desktop_turn(&mut presenter, 10.0, true, || ()), None);
    assert_eq!(opened(&presenter), Some("after focus"));
}

#[test]
fn active_hidden_window_does_not_draw_for_a_held_update() {
    use exact_runner::{exact_canvas::Context2d, DrawReply, DrawRequest, Drawn};

    #[derive(Default)]
    struct CanvasData {
        draws: usize,
    }
    impl DataSource for CanvasData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn canvas_surfaces(&self) -> Vec<(String, usize)> {
            vec![("ink".into(), 0)]
        }
        fn draw(&mut self, _: &DrawRequest<'_>, _: &Context2d) -> Drawn {
            self.draws += 1;
            Drawn::Now(DrawReply {
                wants_frame: true,
                ..Default::default()
            })
        }
    }

    let mut presenter = desktop_presenter(
        r#"component App
  action apply
    deliveryActivate()
  task update mount
    after(10, apply)
  view
    column deliveryHold=true
      canvas surface=ink() width=80 height=80
"#,
        CanvasData::default(),
    );
    let wall_ms = Rc::new(Cell::new(0.0));
    let clock = wall_ms.clone();
    presenter.set_live_clock(Some(Rc::new(move || clock.get())));
    let first = presenter.display_frame().expect("initial visible frame");
    assert!(presenter.display_complete(&first));
    assert_eq!(presenter.data_state(), 1);
    presenter.frame();
    assert!(presenter.host().canvas_wants_frame());
    assert!(presenter.host().runner().delivery_held());
    assert_eq!(apply_hide_page(&mut presenter), None);
    let shown_draws = presenter.host().runner().data_ref().draws;

    for now_ms in [10.0, 20.0, 30.0] {
        wall_ms.set(now_ms);
        assert_eq!(
            desktop_turn(&mut presenter, now_ms, true, CanvasData::default),
            None
        );
        assert!(presenter.delivery_pending());
    }
    assert_eq!(presenter.host().runner().data_ref().draws - shown_draws, 0);
}

#[test]
fn hidden_preload_completion_during_probe_keeps_its_wake() {
    use exact_runner::Changed;

    // When preload completes during the readiness probe while an executor
    // wake is already pending and a due timer dirties the tree, the turn
    // must either activate data or leave the executor wake armed for the
    // next turn (both clean and dirty entry).
    type Wake = Box<dyn FnOnce() + Send>;
    #[derive(Clone, Default)]
    struct RacingData {
        loaded: Rc<Cell<bool>>,
        finish_on_probe: Rc<Cell<bool>>,
        wake: Rc<RefCell<Option<Wake>>>,
        changed: Rc<RefCell<Changed>>,
        active: bool,
    }
    impl DataSource for RacingData {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(Value::str("ok"))
        }
        fn preload(&self) -> Result<bool, DataError> {
            let ready = self.loaded.get();
            if self.finish_on_probe.replace(false) {
                self.loaded.set(true);
                self.wake
                    .borrow_mut()
                    .take()
                    .expect("preload wake registered")();
            }
            Ok(ready)
        }
        fn when_preloaded(&self, wake: Wake) {
            *self.wake.borrow_mut() = Some(wake);
        }
        fn changes(&mut self, changed: Changed) {
            *self.changed.borrow_mut() = changed;
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.active = true;
            Ok(())
        }
        fn ready(&self) -> bool {
            self.active
        }
    }
    const DIRTY_TIMER: &str = r#"component App
  state ticks = 0
  action tick
    ticks = ticks + 1
  task beat mount
    after(1, tick)
  view
    text `${ticks}` testId="ticks"
"#;
    let dirty_plan = contract::compile(DIRTY_TIMER)
        .expect("compile dirty timer contract")
        .encode();
    for dirty_before_turn in [false, true] {
        let race = RacingData::default();
        let (finish_on_probe, changed) = (race.finish_on_probe.clone(), race.changed.clone());
        let (mut hidden, warning) = Presenter::boot_with(
            &dirty_plan,
            race,
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            exact_painted::presenter::PainterChoice::Cpu,
        )
        .expect("boot racing presenter");
        assert!(warning.is_none(), "unexpected warning: {warning:?}");
        hidden.presents_pictures(true);
        assert_eq!(apply_initial_desktop_page(&mut hidden), None);
        assert_eq!(apply_hide_page(&mut hidden), None);
        assert_eq!(
            desktop_turn(&mut hidden, 0.5, true, RacingData::default),
            None
        );
        assert!(hidden.first_pixel_told());
        assert_eq!(hidden.data_state(), 0);
        if dirty_before_turn {
            hidden.repaint();
            assert!(hidden.dirty());
        }
        finish_on_probe.set(true);
        changed.borrow().topic("unrelated");
        let fd = hidden.executor_fd();
        assert!(
            crate::event_loop::poll(&[fd], fd, 0).expect("poll executor fd"),
            "precondition: executor wake must be pending before the turn"
        );
        assert_eq!(
            desktop_turn(&mut hidden, 1.0, true, RacingData::default),
            None
        );
        if hidden.data_state() == 0 {
            let wake_armed =
                crate::event_loop::poll(&[fd], fd, 0).expect("poll executor fd after turn");
            assert!(
                wake_armed,
                "dirty_before_turn={dirty_before_turn}: preload completion during probe must activate or leave a wake armed (turn_due_ms={:?})",
                hidden.turn_due_ms(1.0)
            );
            assert_eq!(
                desktop_turn(&mut hidden, 1.0, true, RacingData::default),
                None
            );
        }
        assert_eq!(
            hidden.data_state(),
            1,
            "dirty_before_turn={dirty_before_turn}: data must activate"
        );
    }
}

type WakeCallback = Rc<RefCell<Option<Box<dyn FnOnce() + Send>>>>;

#[derive(Clone)]
struct SyncActivationData {
    loaded: Rc<Cell<bool>>,
    wake: WakeCallback,
    clock_bump: Option<(Rc<Cell<f64>>, f64)>,
    active: bool,
}

impl Default for SyncActivationData {
    fn default() -> Self {
        Self {
            loaded: Rc::new(Cell::new(true)),
            wake: Rc::new(RefCell::new(None)),
            clock_bump: None,
            active: false,
        }
    }
}

impl DataSource for SyncActivationData {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        if let Some((clock, target)) = &self.clock_bump {
            clock.set(clock.get().max(*target));
        }
        match name {
            "loadConfig" => Ok(Value::str("ready")),
            _ => Err(DataError::UnknownSource(name.into())),
        }
    }
    fn preload(&self) -> Result<bool, DataError> {
        Ok(self.loaded.get())
    }
    fn when_preloaded(&self, wake: Box<dyn FnOnce() + Send>) {
        *self.wake.borrow_mut() = Some(wake);
    }
    fn activate(&mut self) -> Result<(), DataError> {
        self.active = true;
        Ok(())
    }
    fn ready(&self) -> bool {
        self.active
    }
}

const ACTIVATION_ARMS_CHANGE: &str = r#"component App
  resource config = loadConfig() as shape string else empty()
  state focused = "before focus"
  state opened = ""
  action onFocus
    focused = "after focus"
  action moveFocus
    focus("editor")
  action open(path: string)
    opened = focused
  task onReady when config != "" key=config
    change(moveFocus)
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
      text opened testId="opened"
"#;

#[test]
fn hidden_launch_document_waits_for_work_made_runnable_by_data_activation() {
    // Ordering 1 (hidden): synchronous launch resource returns on activation,
    // arming `change(moveFocus)` -> `focus("editor")` before `open-file`.
    let (mut hidden, wall_ms) =
        hidden_with_launch_document(ACTIVATION_ARMS_CHANGE, SyncActivationData::default());
    wall_ms.set(10.0);
    assert_eq!(
        desktop_turn(&mut hidden, 10.0, true, SyncActivationData::default),
        None
    );
    assert_eq!(hidden.data_state(), 1);
    assert_eq!(opened(&hidden), Some("after focus"));

    // Matches delivering the launch document one turn later at the same time.
    let mut late = desktop_presenter(ACTIVATION_ARMS_CHANGE, SyncActivationData::default());
    let late_wall = hide_before_first_paint(&mut late, 9.0, None);
    late_wall.set(10.0);
    assert_eq!(
        desktop_turn(&mut late, 10.0, true, SyncActivationData::default),
        None
    );
    assert_eq!(
        desktop_turn(&mut late, 10.0, true, SyncActivationData::default),
        None
    );
    late.open_document_when_active("launch.md".into());
    assert_eq!(opened(&hidden), opened(&late));

    // Activation unblocking a held `wait=idle` timer also runs before `open-file`.
    const ACTIVATION_UNBLOCKS_IDLE: &str = r#"component App
  resource config = loadConfig() as shape string else empty()
  state focused = "before focus"
  state opened = ""
  action onFocus
    focused = "after focus"
  action moveFocus
    focus("editor")
  action block
    focused = "blocker"
  action open(path: string)
    opened = focused
  task blocked when config == ""
    after(20, block)
  task idle mount
    after(10, moveFocus, wait=idle)
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
"#;
    let (mut idle_hidden, idle_wall) =
        hidden_with_launch_document(ACTIVATION_UNBLOCKS_IDLE, SyncActivationData::default());
    idle_wall.set(10.0);
    assert_eq!(
        desktop_turn(&mut idle_hidden, 10.0, true, SyncActivationData::default),
        None
    );
    assert_eq!(opened(&idle_hidden), Some("after focus"));
}

#[test]
fn visible_first_present_settles_activation_queued_focus_and_connects_hatches() {
    // Ordering 1 (visible): synchronous launch resource returns on visible first
    // present and arms `change(moveFocus)` -> `focus("editor")` before `open-file`.
    let mut visible = desktop_presenter(ACTIVATION_ARMS_CHANGE, SyncActivationData::default());
    let wall_ms = Rc::new(Cell::new(10.0));
    let clock = wall_ms.clone();
    visible.set_live_clock(Some(Rc::new(move || clock.get())));
    thread_local! {
        static VISIBLE_HATCH_CONNECTS: Cell<u32> = const { Cell::new(0) };
    }
    struct VisibleHatches;
    impl Default for VisibleHatches {
        fn default() -> Self {
            VISIBLE_HATCH_CONNECTS.with(|n| n.set(n.get() + 1));
            Self
        }
    }
    impl exact_painted::Hatches for VisibleHatches {}
    VISIBLE_HATCH_CONNECTS.with(|n| n.set(0));
    visible.set_hatches(Some(exact_painted::hatches::install::<VisibleHatches>(&[])));
    visible.open_document_when_active("launch.md".into());

    let frame = visible.display_frame().expect("first visible frame");
    assert_eq!(
        complete_visible_frame(&mut visible, &frame, 10.0, SyncActivationData::default),
        (true, None)
    );
    assert_eq!(visible.data_state(), 1);
    assert_eq!(
        VISIBLE_HATCH_CONNECTS.with(Cell::get),
        1,
        "visible first display_complete must connect hatches"
    );
    assert_eq!(opened(&visible), Some("after focus"));

    // Queued focus redirect from the frame's `animation_frame` runs before `open-file`.
    let redirect_source = LAUNCH_DOCUMENT
        .replace("wait=idle", "wait=frame")
        .replace(
            "  action moveFocus\n    focus(\"editor\")",
            "  action redirect
    focus(\"editor\")
  action moveFocus
    focus(\"first\")",
        )
        .replace(
            "      input id=\"editor\"",
            "      input id=\"first\" focus=redirect\n      input id=\"editor\"",
        );
    let mut framed = desktop_presenter(&redirect_source, ());
    let framed_wall = Rc::new(Cell::new(0.0));
    let c = framed_wall.clone();
    framed.set_live_clock(Some(Rc::new(move || c.get())));
    framed.open_document_when_active("launch.md".into());
    framed_wall.set(10.0);
    assert_eq!(framed.advance(10.0), None);
    assert!(framed.wants_frames());
    assert_eq!(framed.animation_frame(10.0), None);
    // Focus command is queued from animation_frame; first visible present must drain
    // both `focus("first")` and its redirect `focus("editor")` before `open-file`.
    let frame = framed.display_frame().expect("first visible frame");
    assert_eq!(
        complete_visible_frame(&mut framed, &frame, 10.0, || ()),
        (true, None)
    );
    assert_eq!(opened(&framed), Some("after focus"));

    // Async preload completing on a visible `desktop_turn` settles activation work too.
    let async_data = SyncActivationData {
        loaded: Rc::new(Cell::new(false)),
        ..SyncActivationData::default()
    };
    let (loaded, wake) = (async_data.loaded.clone(), async_data.wake.clone());
    let mut async_visible = desktop_presenter(ACTIVATION_ARMS_CHANGE, async_data);
    let async_wall = Rc::new(Cell::new(10.0));
    let c = async_wall.clone();
    async_visible.set_live_clock(Some(Rc::new(move || c.get())));
    async_visible.open_document_when_active("launch.md".into());
    let frame = async_visible.display_frame().expect("first visible frame");
    assert_eq!(
        complete_visible_frame(
            &mut async_visible,
            &frame,
            10.0,
            SyncActivationData::default
        ),
        (true, None)
    );
    assert_eq!(async_visible.data_state(), 0);
    assert_eq!(opened(&async_visible), Some(""));

    loaded.set(true);
    wake.borrow_mut().take().expect("preload wake registered")();
    assert_eq!(
        desktop_turn(&mut async_visible, 10.0, false, SyncActivationData::default),
        None
    );
    assert_eq!(async_visible.data_state(), 1);
    assert_eq!(opened(&async_visible), Some("after focus"));
}

#[test]
fn hidden_and_visible_launch_documents_wait_for_work_due_at_sampled_callback_clock() {
    // Ordering 2: turn enters at 9.99 ms while a 10 ms timer waits; a callback
    // (either an earlier timer or data activation) samples the live clock at 10.01 ms.
    // Both hidden and visible first presents must drain the 10 ms timer and its
    // commands before delivering `open-file`.
    for wait_clause in ["", ", wait=idle"] {
        let timer_source = format!(
            r#"component App
  state ticked = false
  state focused = "before focus"
  state opened = ""
  action bump
    ticked = true
  action onFocus
    focused = "after focus"
  action moveFocus
    focus("editor")
  action open(path: string)
    opened = focused
  task early mount
    after(5, bump)
  task target mount
    after(10, moveFocus{wait_clause})
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
"#
        );

        // Hidden: live clock reads 9.99 ms at turn entry and jumps to 10.01 ms
        // when the 5 ms timer's commit samples the clock.
        let mut hidden = desktop_presenter(&timer_source, ());
        let samples = Rc::new(Cell::new(0_u32));
        let hidden_samples = samples.clone();
        hidden.set_live_clock(Some(Rc::new(move || {
            let n = hidden_samples.get();
            hidden_samples.set(n + 1);
            if n <= 1 {
                9.99
            } else {
                10.01
            }
        })));
        hidden.open_document_when_active("launch.md".into());
        assert_eq!(apply_hide_page(&mut hidden), None);
        assert_eq!(desktop_turn(&mut hidden, 9.99, true, || ()), None);
        assert_eq!(
            opened(&hidden),
            Some("after focus"),
            "hidden sampled-clock timer (wait={wait_clause:?}) must settle before open-file"
        );

        // Visible: `data_ready` activation samples the live clock at 10.01 ms while
        // the visible frame completes at 9.99 ms.
        let activation_clock_source = format!(
            r#"component App
  resource config = loadConfig() as shape string else empty()
  state focused = "before focus"
  state opened = ""
  action onFocus
    focused = "after focus"
  action moveFocus
    focus("editor")
  action open(path: string)
    opened = focused
  task target mount
    after(10, moveFocus{wait_clause})
  view
    column
      input testId="open-file" change=open
      input id="editor" focus=onFocus
"#
        );
        for hidden_mode in [true, false] {
            let wall_ms = Rc::new(Cell::new(9.99));
            let data = SyncActivationData {
                clock_bump: Some((wall_ms.clone(), 10.01)),
                ..SyncActivationData::default()
            };
            let mut presenter = desktop_presenter(&activation_clock_source, data);
            let c = wall_ms.clone();
            presenter.set_live_clock(Some(Rc::new(move || c.get())));
            presenter.open_document_when_active("launch.md".into());
            if hidden_mode {
                assert_eq!(apply_hide_page(&mut presenter), None);
                assert_eq!(
                    desktop_turn(&mut presenter, 9.99, true, SyncActivationData::default),
                    None
                );
            } else {
                let frame = presenter.display_frame().expect("first visible frame");
                assert_eq!(
                    complete_visible_frame(
                        &mut presenter,
                        &frame,
                        9.99,
                        SyncActivationData::default
                    ),
                    (true, None)
                );
            }
            assert_eq!(
                opened(&presenter),
                Some("after focus"),
                "hidden={hidden_mode}, wait={wait_clause:?}: activation clock sample must settle 10 ms timer before open-file"
            );
        }
    }
}

#[test]
fn post_activation_and_visible_drain_respect_16_pass_bound_and_fifo_queue() {
    let source = ACTIVATION_ARMS_CHANGE
        .replace(
            "  state opened = \"\"",
            "  state opened = \"\"\n  state moves = 0",
        )
        .replace(
            "  action moveFocus\n    focus(\"editor\")",
            "  action first
    moves = moves + 1
    if moves < 17
      focus(\"second\")
    else
      focus(\"editor\")
  action second
    moves = moves + 1
    focus(\"first\")
  action moveFocus
    focus(\"first\")",
        )
        .replace(
            "  action open(path: string)\n    opened = focused",
            "  action open(path: string)\n    opened = opened + path + \":\" + focused + \" \"",
        )
        .replace(
            "      input id=\"editor\"",
            "      input id=\"first\" focus=first\n      input id=\"second\" focus=second\n      input id=\"editor\"",
        );

    for hidden_mode in [true, false] {
        let mut presenter = desktop_presenter(&source, SyncActivationData::default());
        let wall_ms = Rc::new(Cell::new(10.0));
        let c = wall_ms.clone();
        presenter.set_live_clock(Some(Rc::new(move || c.get())));
        presenter.open_document_when_active("first.md".into());
        if hidden_mode {
            assert_eq!(apply_hide_page(&mut presenter), None);
            assert_eq!(
                desktop_turn(&mut presenter, 10.0, true, SyncActivationData::default),
                None
            );
        } else {
            let frame = presenter.display_frame().expect("first visible frame");
            assert_eq!(
                complete_visible_frame(&mut presenter, &frame, 10.0, SyncActivationData::default),
                (true, None)
            );
        }
        assert_eq!(presenter.data_state(), 1);
        assert_eq!(
            presenter.host().runner().slot("moves"),
            Some(&Value::Number(16.0)),
            "hidden={hidden_mode}: post-activation drain must stop at 16 passes"
        );
        assert_eq!(
            opened(&presenter),
            Some(""),
            "hidden={hidden_mode}: launch document stays queued when 16-pass cap is reached"
        );
        assert!(presenter.has_pending_launch_documents());
        let fd = presenter.executor_fd();
        assert!(
            crate::event_loop::poll(&[fd], fd, 0).expect("poll deferred wake"),
            "hidden={hidden_mode}: deferred turn must arm wake"
        );

        // A second document arriving while the first is still deferred queues behind it in FIFO order.
        presenter.open_document_when_active("second.md".into());
        assert_eq!(opened(&presenter), Some(""));

        assert_eq!(
            desktop_turn(
                &mut presenter,
                10.0,
                hidden_mode,
                SyncActivationData::default
            ),
            None
        );
        assert_eq!(
            opened(&presenter),
            Some("first.md:after focus second.md:after focus "),
            "hidden={hidden_mode}: queued documents must open in FIFO order after settlement"
        );
        assert!(!presenter.has_pending_launch_documents());
    }
}

#[test]
fn activation_and_sampled_clock_schedules_match_late_delivery_hidden_and_visible() {
    let mut seed = 26602_u32;
    let mut draw = |bound| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % bound
    };
    let waits = ["", ", wait=idle"];
    let plans: Vec<_> = (0..16)
        .map(|_| {
            let act_ms = 6 + draw(6);
            let act_wait = waits[draw(2) as usize];
            let target_ms = 10 + draw(4);
            let target_wait = waits[draw(2) as usize];
            let bump_on_query = draw(2) == 1;
            let source = format!(
                r#"component App
  resource config = loadConfig() as shape string else empty()
  state trace = "start"
  state opened = ""
  state blocking = true
  action unblock
    trace = trace + " U"
    blocking = false
  action act
    trace = trace + " A"
    focus("blocker")
  action fromData
    trace = trace + " D"
    focus("first")
  action redirect
    trace = trace + " R"
    focus("editor")
  action onFocus
    trace = trace + " F"
  action onTarget
    trace = trace + " T"
    focus("editor")
  action block
    trace = trace + " B"
  action open(path: string)
    opened = trace
  task actTimer mount
    after({act_ms}, act{act_wait})
  task targetTimer mount
    after({target_ms}, onTarget{target_wait})
  task blocked when blocking
    after(25, block)
  task onReady when config != "" key=config
    change(fromData)
  view
    column
      input testId="open-file" change=open
      input id="blocker" focus=unblock
      input id="first" focus=redirect
      input id="editor" focus=onFocus
"#
            );
            let plan = contract::compile(&source).unwrap().encode();
            let cases: Vec<_> = (0..32)
                .map(|_| {
                    let hidden_mode = draw(2) == 1;
                    let turn_ms = 5 + draw(10);
                    let bump_to = if bump_on_query {
                        f64::from(target_ms) + 0.01
                    } else {
                        f64::from(turn_ms)
                    };
                    (hidden_mode, f64::from(turn_ms), bump_to)
                })
                .collect();
            (source, plan, cases)
        })
        .collect();

    std::thread::scope(|scope| {
        for chunk in plans.chunks(4) {
            scope.spawn(move || {
                for (source, plan, cases) in chunk {
                    for &(hidden_mode, turn_ms, bump_to) in cases {
                        let run_case = |early_doc: bool| {
                            let wall = Rc::new(Cell::new(turn_ms));
                            let data = SyncActivationData {
                                clock_bump: (bump_to > turn_ms).then(|| (wall.clone(), bump_to)),
                                ..SyncActivationData::default()
                            };
                            let mut p = desktop_plan(plan, data);
                            let c = wall.clone();
                            p.set_live_clock(Some(Rc::new(move || c.get())));
                            if early_doc {
                                p.open_document_when_active("launch.md".into());
                            }
                            if hidden_mode {
                                assert_eq!(apply_hide_page(&mut p), None);
                                assert_eq!(
                                    desktop_turn(
                                        &mut p,
                                        turn_ms,
                                        true,
                                        SyncActivationData::default
                                    ),
                                    None
                                );
                            } else {
                                let frame = p.display_frame().expect("visible frame");
                                assert_eq!(
                                    complete_visible_frame(
                                        &mut p,
                                        &frame,
                                        turn_ms,
                                        SyncActivationData::default,
                                    ),
                                    (true, None)
                                );
                            }
                            if !early_doc {
                                // Settle one more turn at the sampled clock, then open late.
                                let settled_ms = wall.get().max(turn_ms);
                                assert_eq!(
                                    desktop_turn(
                                        &mut p,
                                        settled_ms,
                                        hidden_mode,
                                        SyncActivationData::default,
                                    ),
                                    None
                                );
                                assert_eq!(p.data_state(), 1);
                                p.open_document_when_active("launch.md".into());
                            }
                            opened(&p).unwrap_or("").to_owned()
                        };
                        let early = run_case(true);
                        let late = run_case(false);
                        assert_eq!(
                            early, late,
                            "hidden={hidden_mode} turn={turn_ms} bump={bump_to}\n{source}"
                        );
                    }
                }
            });
        }
    });
}
