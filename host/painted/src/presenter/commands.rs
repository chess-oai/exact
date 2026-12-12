//! The commands a commit issues (LLP 1005 §3), run after it: what this
//! host has, and the rest named as unsupported. What asks the platform for
//! something (a haptic, the clipboard, a link out, the share sheet) is asked
//! of the host's shell where it has one (`requests.rs`, LLP 1115.001 D5).

use super::replacement::Waiting;
use super::{Presenter, Request};
use crate::host::HostError;
use exact_kernel::{NodeKey, NodeType, PropId, ViewId};
use exact_plan::EventKind;
use exact_runner::{DataSource, Event};

pub(super) type WindowFullscreen = Box<dyn Fn(bool) -> Result<(), String>>;
pub(super) type WindowBoundsSetter = Box<dyn Fn([f64; 4], bool) -> Result<(), String>>;
pub(super) type WindowAspectRatioSetter = Box<dyn Fn(f64) -> Result<(), String>>;

/// An iframe's command: its name, arguments, frame and whether its commit carries an identified
/// input's lineage.
type FrameCommand = (
    String,
    Vec<exact_plan::Value>,
    Option<(ViewId, NodeKey)>,
    bool,
);

impl<D: DataSource> Presenter<D> {
    pub(super) const COMMAND_DRAIN_PASSES: usize = 16;
    /// Maximum active settlement passes allowed in one turn before deferring to the next wake.
    pub const TURN_SETTLE_PASSES: usize = Self::COMMAND_DRAIN_PASSES;

    /// Close the carrier's window for a bare `close()`, without asking `beforeunload` again.
    pub fn set_window_closer(&mut self, close: impl Fn() + 'static) {
        self.window_closer = Some(Box::new(close));
    }

    /// Show the carrier's window if hidden and bring it forward, for a bare
    /// `focus()` (LLP 1133.025 §8).
    pub fn set_window_focuser(&mut self, focus: impl Fn() + 'static) {
        self.window_focuser = Some(Box::new(focus));
    }

    /// Put the carrier's window away with the app still running, for
    /// `hideWindow()` (LLP 1133.025 D4); the carrier refuses it where the app
    /// would end without its window.
    pub fn set_window_hider(&mut self, hide: impl Fn() + 'static) {
        self.window_hider = Some(Box::new(hide));
    }

    /// Ask the session's window owner to enter or leave full screen.
    pub fn set_window_fullscreen(&mut self, change: impl Fn(bool) -> Result<(), String> + 'static) {
        self.window_fullscreen = Some(Box::new(change));
    }

    /// Declare a window whose owner has yet to implement the commands.
    pub fn refuse_window_fullscreen(&mut self) {
        self.set_window_fullscreen(|_| Err("not built on this host yet".into()));
    }

    /// Place and resize the session's window (`setBounds`, LLP 1178 D1).
    pub fn set_window_bounds(
        &mut self,
        change: impl Fn([f64; 4], bool) -> Result<(), String> + 'static,
    ) {
        self.window_bounds = Some(Box::new(change));
    }

    /// Lock or unlock the session window's content aspect ratio (`setAspectRatio`, LLP 1178 D1).
    pub fn set_window_aspect_ratio(
        &mut self,
        change: impl Fn(f64) -> Result<(), String> + 'static,
    ) {
        self.window_aspect_ratio = Some(Box::new(change));
    }

    #[cfg(test)]
    pub(crate) fn headless_aspect_ratio(&self) -> Option<f64> {
        self.headless_aspect_ratio
    }

    /// Run the last commits' commands (LLP 1005 §3): delivery belongs to the
    /// store (LLP 1030 D7); `setScheme` chooses this painter's `light-dark()`
    /// appearance (LLP 1034 D2); anything else is named.
    pub fn run_commands(&mut self, data: impl FnMut() -> D) {
        self.run_turn_commands(data);
    }

    /// Drain work runnable in this turn — immediate executor work (once data is
    /// active), due timers, eligible wait/idle timers, commands and hatches —
    /// advancing the cutoff through any later clock sample taken by a callback.
    /// Decrements `budget` on each active pass and returns `true` once a full
    /// pass makes no progress, or `false` when `budget` is exhausted.
    pub fn settle_turn(
        &mut self,
        now: f64,
        budget: &mut usize,
        data: impl Fn() -> D,
        mut record: impl FnMut(Option<String>),
    ) -> bool {
        let revision = |p: &Self| {
            let runner = p.host.runner();
            (runner.generation(), runner.work_revision())
        };
        let sampled_now = |p: &Self| now.max(p.host.now()).max(p.host.runner().now_ms());
        let outer_budget = self.focus_state.drain_budget.take();
        let mut settled = false;
        while *budget > 0 {
            let before = revision(self);
            let cutoff = sampled_now(self);
            let budget_before = *budget;
            self.focus_state.drain_budget = Some(*budget);
            let mut did_work = false;
            if !self.data_activating() {
                record(self.pump_without_activation(cutoff));
            }
            *budget = self.focus_state.drain_budget.unwrap_or(*budget);
            if *budget == 0 {
                break;
            }
            let advance_at = sampled_now(self);
            let (error, timer_yielded) = self.advance_yielding(advance_at);
            record(error);
            did_work |= timer_yielded;
            *budget = self.focus_state.drain_budget.unwrap_or(*budget);
            if *budget == 0 {
                break;
            }
            let idle_at = sampled_now(self);
            // If advancing timers sampled a later time, run any newly-due
            // ordinary work on the next pass before admitting idle timers.
            if idle_at == advance_at {
                let (error, idle_yielded) = self.admit_idle_timer_yielding(idle_at);
                record(error);
                did_work |= idle_yielded;
                *budget = self.focus_state.drain_budget.unwrap_or(*budget);
                if *budget == 0 {
                    break;
                }
            }
            let ran_commands = self.run_turn_commands(&data);
            did_work |= ran_commands;
            *budget = self.focus_state.drain_budget.unwrap_or(*budget);
            self.hatch_turn();
            let after_cutoff = sampled_now(self);
            if !did_work
                && *budget == budget_before
                && after_cutoff == cutoff
                && revision(self) == before
            {
                settled = true;
                break;
            }
            if *budget == budget_before {
                *budget = budget.saturating_sub(1);
            }
        }
        self.focus_state.drain_budget = outer_budget;
        settled
    }

    fn run_turn_commands(&mut self, mut data: impl FnMut() -> D) -> bool {
        // Every loop runs this each turn, and a reader's shell is served
        // before its first: whether a shell keeps the screen on is known.
        self.wakelock_unavailable();
        self.orientation_unavailable();
        self.package_turn();
        let ran_commands = self.run_queued_commands();
        self.resume_reload();
        if self.update_ready() && !self.activation_deferred() {
            let Some(Waiting::Update { explicit, .. }) = self.waiting.take() else {
                return ran_commands;
            };
            let waits = |hold| {
                Some(Waiting::Update {
                    explicit,
                    hold: Some(hold),
                })
            };
            match self.activate_update(data()) {
                Ok(true) => {}
                Ok(false) => eprintln!("exact update: nothing is staged"),
                Err(HostError::PreparingModule) => self.waiting = waits("module"),
                Err(HostError::RequestsPending) => self.waiting = waits("requests"),
                Err(e) => eprintln!("exact update: activate: {e}"),
            }
        }
        ran_commands
    }

    /// The packages' part of a turn: the pads' effects due by now start or
    /// end (`pads.rs`), then the module calls queued since are handed out.
    /// The agent runs it too while it waits for replies.
    pub(crate) fn package_turn(&mut self) {
        crate::pads::tick(self.host.now());
        for line in crate::pads::take_recorded() {
            self.host.log(line);
        }
        // A hot key's press, the host's to raise (LLP 1133.025 D11 item 3).
        crate::desktop::raise(self.host.runner_mut());
        self.modules_in();
        self.agent_reader_turn();
    }

    /// `postMessage(text, name)` into the named surface's canvas, stamped now
    /// and held until one is live; the driver's `post` too (LLP 1139.004 D1).
    pub(crate) fn post_message(&mut self, name: &str, text: &str) -> Result<(), String> {
        let event = serde_json::json!({"t":"message","text":text,"at":self.host.now()});
        if self.surfaces.post(name, event) {
            Ok(())
        } else {
            Err(format!(
                "postMessage: dropped: {} posts already wait for surface \"{name}\"",
                crate::surfaces::POST_BOUND
            ))
        }
    }

    /// [`Presenter::run_commands`] but for activating a staged update, which
    /// waits for the next full run: it needs a data source.
    pub(super) fn run_queued_commands(&mut self) -> bool {
        let (mut floats, mut frames) = (Vec::new(), Vec::new());
        let commands = std::mem::take(&mut self.commands);
        let ran_commands = !commands.is_empty();
        let mut recovered = false;
        if let Some(p) = self.focus_state.pending.as_mut() {
            p.next_turn = false;
        }
        self.focus_state.draining_commands += 1;
        let mut iter = commands.into_iter();
        while let Some(c) = iter.next() {
            recovered |= self.flush_recovery_before_batch(c.batch, iter.as_slice());
            let (lineage, batch) = (c.lineage, c.batch);
            self.issued(lineage, |p| {
                p.cancel_recovery_for_command(&c);
                p.with_open_scope(Some(batch), |p| p.run_command(c, &mut floats, &mut frames));
            });
        }
        for (id, reason, lineage) in floats {
            self.issued(lineage, |p| p.refuse_picture_in_picture(&id, reason));
        }
        for (name, args, target, lineage) in frames {
            self.issued(lineage, |p| p.frame_command(&name, &args, target));
        }
        // Selection events are queued tasks: the input's commands run first. They and a popover's
        // toggle report a change, which is no act of the person's (LLP 1123 D6)
        self.not_the_persons(Self::drain_field_select_tasks);
        self.with_open_scope(None, |p| p.not_the_persons(Self::dispatch_toggles));
        self.focus_state.draining_commands -= 1;
        let (did, error) = self.flush_pending_recovery();
        if let Some(error) = error {
            self.host.log(error);
        }
        ran_commands || recovered || did
    }

    /// Run `f`, a command's work, so that what the command dispatches keeps the issuing commit's
    /// lineage and no other (LLP 1123 D6): with the person's act's mark when that commit carries an
    /// identified input's lineage, whether or not an act is still open, and bare otherwise.
    fn issued<T>(&mut self, lineage: bool, f: impl FnOnce(&mut Self) -> T) -> T {
        match lineage {
            true => self.with_the_persons_mark(f),
            false => self.not_the_persons(f),
        }
    }

    /// Run one command a commit issued; an iframe's and a refused picture in picture are
    /// answered once all have run, each with its commit's lineage.
    fn run_command(
        &mut self,
        c: exact_runner::Command,
        floats: &mut Vec<(String, &'static str, bool)>,
        frames: &mut Vec<FrameCommand>,
    ) {
        match c.name.as_str() {
            // An iframe's (LLP 1020.002 D3, D7, D11), answered once the commands have run.
            name if super::frames::is(name, &c.args) => {
                let target = self.frame_by_id(super::frames::id(&c.args));
                frames.push((c.name, c.args, target, c.lineage));
            }
            "deliveryCheck" => {
                if !self.check_update() {
                    eprintln!("exact update: no store, or a check is already running");
                }
            }
            "deliveryActivate" => self.owe_update(true),
            "relaunch" => self.host.log(if self.agent {
                "relaunch refused: the agent owns this process; start a new drive on the same storage".to_string()
            } else {
                format!("relaunch refused: process relaunch is unsupported on {}", crate::agent::HOST_NAME)
            }),
            "setScheme" => self.app_scheme(super::preferences::app_dark(c.args.first())),
            // The shell's haptic engine (LLP 1077 D14); desktop Linux has
            // none, and there is nothing to feel there.
            "haptic" => {
                let kind = c.args.first().and_then(exact_plan::Value::as_str);
                self.haptic(kind.unwrap_or_default());
            }
            // The runner's own (LLP 1096 D9): its table is the record; no output here.
            "playSound" | "playSounds" | "stopSounds" | "setSounds" | "sendMIDI" => {}
            // No MIDI here (LLP 1125 D6); under the agent the runner answered.
            "requestMIDIAccess" => self.midi_unavailable(),
            // The runner's own too: it laid out at the app's root font size (LLP 1069.000 D3).
            "setRootFontSize" => {}
            // Outside a bubbling event (a key's, focus's, the pointer's
            // or a wheel's, which take theirs), nothing to prevent or stop.
            "preventDefault" | "stopPropagation" => {}
            // Recorded in the journal for launch parts such as Observe.
            n @ ("observe" | "observeAttributes" | "observeError" | "observeFeedback") => {
                crate::journal::host_command(n, &c.args)
            }
            // The shell's share sheet; with no shell, refused into the
            // journal. Held for the agent like every host (LLP 1069.003 D6).
            "share" => self.share(&c.args, c.source),
            // Platform file preview (`ACTION_VIEW` on Android, `LaunchFileAsync`
            // on Windows, `unavailable` on Linux; LLP 1069.012).
            "showFile" => self.show_file(&c.args, c.source),
            "cancelReorder" => {
                if let Some(id) = c.args.first().and_then(exact_plan::Value::as_str) {
                    if let Err(error) = self.cancel_reorder(id) {
                        self.host.log(error);
                    }
                }
            }
            "blur" => self.blur_command(&c.args),
            "focus" => {
                self.focus_command(&c.args);
            }
            // The whole text, which the next key replaces (focus_command).
            "selectText" => self.select_text(&c.args),
            // A text field's selection, the focus unmoved (x2apps codeedit #2).
            "setSelectionRange" => self.set_selection_range(&c.args),
            "setRangeText" => self.set_range_text(&c.args),
            // An element's, by its id (minesweeper F3); a row's is the runner's.
            "scrollIntoView" => self.scroll_element_into_view(&c.args),
            // The runner's own, once a fragment's route has its content (LLP 1153 D5).
            "scrollToFragment" => self.scroll_to_fragment(&c.args),
            // `Window.scrollBy(x, y)` on the page, or `Element.scrollBy(x, y)` by its id.
            "scrollBy" => self.scroll_element_by(&c.args),
            // The inverse of `message=`: text into the named surface's
            // canvas, stamped now and delivered in order with its input.
            "postMessage" => {
                let arg = |i: usize| c.args.get(i).and_then(exact_plan::Value::as_str);
                let (text, name) = (arg(0).unwrap_or_default(), arg(1).unwrap_or_default());
                if arg(2) == Some("iframe") {
                    self.post_frame_message(name, text);
                    return;
                }
                if let Err(refused) = self.post_message(name, text) {
                    self.host.log(refused);
                }
            }
            // @ref LLP 1115.001 D5 — request the shell's file picker;
            // without a shell, refuse or hold for the agent (LLP 1069.002 D8–D9).
            "showPicker" => match c.args.first().and_then(exact_plan::Value::as_str) {
                Some(id) => self.show_picker(id),
                _ => eprintln!("exact: showPicker requires an element id"),
            },
            // @ref LLP 1069.010 D3 — no save panel here: refused with
            // `cancel`, or held for the agent like every host.
            "saveFile" => self.save_file(&c.args),
            // @ref LLP 1069.010 D2 — no picker here either: refused with
            // `cancel`, or held for the agent.
            name @ ("showOpenFilePicker" | "showDirectoryPicker" | "showSaveFilePicker") => {
                self.document_picker(name, &c.args)
            }
            // @ref LLP 1069.010.000 D7 — answered here, as every native host does.
            "requestPermission" => self.request_permission(&c.args),
            // The top layer, where a shell presents one (LLP 1115 D6;
            // LLP 1115.001 D10): a confirmation by its `id`, and its
            // close. With no windows, the journal names the refusal.
            name @ ("showPopover" | "hidePopover" | "togglePopover") => {
                self.popover_command(name, &c.args)
            }
            "showModal" if self.has_windows() || self.neutral_alerts() => self.show_modal(&c.args, c.source),
            "close" if (self.has_windows() || self.neutral_alerts()) && !c.args.is_empty() => self.close_modal(&c.args),
            "showModal" => self
                .host
                .log("showModal refused: dialogs unsupported on the headless/DRM host"),
            "close" if !c.args.is_empty() => self
                .host
                .log("close refused: dialogs unsupported on the headless/DRM host"),
            "close" if self.window_closer.is_some() => self.window_closer.as_ref().unwrap()(),
            "hideWindow" if self.window_hider.is_some() => self.window_hider.as_ref().unwrap()(),
            // The shell's clipboard, and its browser, mail app and dialer.
            "copyText" if self.clipboard.is_some() || self.has_shell() => self.copy_text(&c.args),
            "openURL" if self.has_shell() || self.url_opener.is_some() => self.open_url(&c.args),
            name @ ("requestFullscreen" | "exitFullscreen") if c.args.is_empty() => {
                let result = if let Some(change) = &self.window_fullscreen {
                    change(name == "requestFullscreen")
                } else {
                    Err("this host has no window".into())
                };
                if let Err(reason) = result {
                    self.host.log(format!("{name} refused: {reason}"));
                }
            }
            // A reader's players take them (LLP 1042.001 §5, piece 4).
            name @ ("fastSeek" | "load" | "requestFullscreen") if cfg!(target_os = "android") => {
                self.media_command(name, &c.args)
            }
            "exitPictureInPicture" if cfg!(target_os = "android") && self.serves_requests() => {
                self.request(Request::VideoPictureInPicture(None));
            }
            "format" => {
                let field = c.args.first().and_then(exact_plan::Value::as_str).unwrap_or("");
                self.host.log(format!("format \"{field}\" refused: this host edits Markdown as plain source"));
            }
            // Without a shell, or a clipboard or URL opener of the host's
            // own, there is no clipboard or browser; and no dev menu or
            // window to close on any Linux host, and no media player
            // (LLP 1042 §8) or floating window (§9): known, and named so.
            name @ ("copyText" | "openURL" | "reload" | "close" | "fastSeek"
            | "load" | "exitPictureInPicture") => {
                eprintln!("exact: {name} unsupported on the headless/DRM host");
                if name == "openURL" {
                    self.answer_open(c.args.get(1).and_then(exact_plan::Value::as_str), false);
                }
            }
            // The image hears the refusal too, once the commands have run (LLP 1042 §9).
            "requestPictureInPicture" => {
                if let Some(id) = c.args.first().and_then(exact_plan::Value::as_str) {
                    let kernel = self.host.kernel();
                    let target = kernel.find_by_id(id).into_iter().find_map(|k| kernel.node_by_key(k));
                    let Some(node) = target else {
                        self.host.log(format!("requestPictureInPicture \"{id}\" refused: no live node with that id"));
                        return;
                    };
                    let video = node.node_type == NodeType::Video && node.props.str(PropId::SemanticTag) != Some("audio");
                    let reason = if video && c.args.len() > 1 {
                        "presentation, title, width and height are image-only options"
                    } else if cfg!(target_os = "android") && self.serves_requests() && video && node.props.str(PropId::Src).is_some() {
                        self.request(Request::VideoPictureInPicture(Some((node.id, node.key, self.brush.native_session))));
                        return;
                    } else if cfg!(target_os = "android") && video && self.serves_requests() {
                        "Android picture in picture requires a URL-backed video"
                    } else {
                        "picture in picture is unsupported on the headless/DRM host"
                    };
                    floats.push((id.to_owned(), reason, c.lineage));
                }
            }
            // A window that fades is the Mac's (LLP 1069.010).
            "panel" => self.host.log("panel unsupported: route panels are available on macOS only"),
            "setBounds" => self.set_bounds_command(&c.args),
            "setAspectRatio" => self.set_aspect_ratio_command(&c.args),
            name @ ("setWindowAlwaysOnTop" | "setWindowIgnoreMouseEvents") => {
                self.host.log(format!("{name} refused: supported on macOS only"))
            }
            "setWindowOpacity" => self
                .host
                .log("setWindowOpacity refused: the window's opacity is on the Mac host only"),
            // A window put away with the app still running is a desktop host's
            // (`set_window_hider`, LLP 1133.025 D4).
            "hideWindow" => self.host.log(
                "hideWindow refused: a window that hides while the app keeps running is on desktop hosts (macOS, Windows, and Wayland Linux) only",
            ),
            // Begun as its commit reached the host (`view_transition`).
            "startViewTransition" => {}
            // A page zoom is the Mac's so far (LLP 1021 §5.3.1).
            "setPageZoom" => self
                .host
                .log("setPageZoom refused: page zoom is on the Mac host only"),
            // Recording a trace is the Apple hosts'
            name @ ("startTrace_EXPERIMENTAL" | "stopTrace_EXPERIMENTAL") => self
                .host
                .log(format!("{name} refused: trace recording is on Apple hosts only")),
            other => eprintln!("exact: unknown command {other}"),
        }
    }

    fn set_bounds_command(&mut self, args: &[exact_plan::Value]) {
        let Some((rect, animate)) = parse_bounds_args(args) else {
            self.host.log(
                "setBounds refused: expected a finite DOMRect with positive dimensions and an optional boolean",
            );
            return;
        };
        if !(rect[0] + rect[2]).is_finite() || !(rect[1] + rect[3]).is_finite() {
            self.host
                .log("setBounds refused: frame exceeds screen coordinates");
            return;
        }
        if let Some(change) = &self.window_bounds {
            if let Err(reason) = change(rect, animate) {
                self.host.log(format!("setBounds refused: {reason}"));
            }
        } else if crate::desktop::is_headless_displays() {
            let (w, h) = (rect[2] as f32, rect[3] as f32);
            if !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0 {
                self.host
                    .log("setBounds refused: frame exceeds screen coordinates");
                return;
            }
            crate::desktop::set_headless_origin([rect[0], rect[1]]);
            if let Some(error) = self.resize(w, h) {
                self.host.log(format!("setBounds refused: {error}"));
            }
        } else {
            self.host
                .log("setBounds refused: supported on desktop windows only");
        }
    }

    fn set_aspect_ratio_command(&mut self, args: &[exact_plan::Value]) {
        let ratio = match args {
            [exact_plan::Value::Number(ratio)] if ratio.is_finite() && *ratio >= 0.0 => *ratio,
            _ => {
                self.host
                    .log("setAspectRatio refused: expected a positive ratio or zero to unlock");
                return;
            }
        };
        if let Some(change) = &self.window_aspect_ratio {
            if let Err(reason) = change(ratio) {
                self.host.log(format!("setAspectRatio refused: {reason}"));
            }
        } else if crate::desktop::is_headless_displays() {
            self.headless_aspect_ratio = (ratio > 0.0).then_some(ratio);
        } else {
            self.host
                .log("setAspectRatio refused: supported on desktop windows only");
        }
    }
}

fn parse_bounds_args(args: &[exact_plan::Value]) -> Option<([f64; 4], bool)> {
    use exact_plan::Value;
    let animate = match args.len() {
        1 => false,
        2 => match args[1] {
            Value::Bool(flag) => flag,
            _ => return None,
        },
        _ => return None,
    };
    let Value::Record(fields) = &args[0] else {
        return None;
    };
    if fields.len() != 4 {
        return None;
    }
    let mut rect = [0.0; 4];
    for (slot, value) in rect.iter_mut().zip(fields.iter()) {
        let Value::Number(n) = value else {
            return None;
        };
        if !n.is_finite() {
            return None;
        }
        *slot = *n;
    }
    (rect[2] > 0.0 && rect[3] > 0.0).then_some((rect, animate))
}

impl<D: DataSource> Presenter<D> {
    /// `startViewTransition()` (LLP 1013.003): the window fades from the
    /// last frame it showed into the commit over 0.25 s
    /// (`paint/window_fade.rs`). It begins as the commit reaches the host,
    /// before anything paints it, from `service_commit`, which says which
    /// route was on top before the commit. The commit's own push or pop
    /// lands without its own motion, as on iOS; a sheet it opens or closes
    /// keeps its own under the fade, and a route's motion it did not start
    /// goes on. While the person asks for less motion it cuts, as the web's
    /// does, and as the stage moves nothing then.
    pub(super) fn view_transition(
        &mut self,
        commands: &[exact_runner::Command],
        top: Option<NodeKey>,
    ) {
        if !commands.iter().any(|c| c.name == "startViewTransition") {
            return;
        }
        if self.host.runner().viewport().preferences.reduced_motion {
            self.host
                .log("startViewTransition: cut: the person asked for less motion");
            return;
        }
        if !self.brush.window.begin(self.host.now()) {
            self.host
                .log("startViewTransition: cut: no frame was shown before the commit");
            return;
        }
        if self.stage_top() != top {
            self.land_shift();
        }
        self.dirty = true;
    }

    /// `requestPictureInPicture(id)` refused: the image's `pictureinpictureerror`, with the reason.
    fn refuse_picture_in_picture(&mut self, id: &str, reason: &str) {
        self.host.log(format!(
            "requestPictureInPicture \"{id}\" refused: {reason}"
        ));
        let kernel = self.host.kernel();
        let Some(view) = kernel
            .find_by_id(id)
            .into_iter()
            .find_map(|key| kernel.node_by_key(key).map(|n| n.id))
        else {
            return;
        };
        if !self
            .host
            .runner()
            .handlers_of(view)
            .contains(&EventKind::Pictureinpictureerror)
        {
            return;
        }
        let event = Event::Media(EventKind::Pictureinpictureerror, reason.into());
        let sent = self.host.dispatch_now(view, event);
        if let Some(error) = sent.or(self.after_commit()) {
            self.host.log(error);
        }
    }

    /// `copyText(text)` on a host whose shell has a clipboard. On Android,
    /// reserves the clipboard write sequence synchronously at command time and
    /// supersedes any awaiting promised package write before queueing the shell
    /// request (LLP 1133.006 D2).
    pub(super) fn copy_text(&mut self, args: &[exact_plan::Value]) {
        match args {
            [text] if text.is_str() => {
                if let Some(clipboard) = &mut self.clipboard {
                    if let Err(error) = clipboard.write_text(text.text()) {
                        self.host.log(error);
                    }
                } else {
                    #[cfg(target_os = "android")]
                    let order = super::requests::android::begin_clipboard_write();
                    #[cfg(not(target_os = "android"))]
                    let order = 0u64;
                    if order != 0
                        && self
                            .host
                            .runner_mut()
                            .sequence_advanced("clipboard:write", &order.to_string())
                    {
                        self.release_held_work();
                    }
                    self.request(Request::Copy(text.text().to_string(), order));
                }
            }
            _ => self.host.log("copyText requires one string"),
        }
    }
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "view_transition_tests.rs"]
mod view_transition_tests;
