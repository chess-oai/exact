//! The page's live clock while it owns time (the timers RFC, D1): told to
//! the running host and kept for every boot, a dev restart's included; and
//! what the agent's clock waits on or hands the worlds between its frames.

use super::Bridge;
use exact_runner::DataSource;

impl<D: DataSource> Bridge<D> {
    /// The keyboard reported by the browser before boot.
    pub fn set_launch_keyboard(&mut self, keyboard: u32) {
        self.launch_facts.keyboard = exact_runner::page::Keyboard::from_code(keyboard);
    }

    /// The date the next boot's first settle reads; the running host is
    /// not told. A date that does not validate leaves the last one.
    pub fn set_launch_time(&mut self, epoch_at_zero: f64, utc_offset: f64) {
        let time = exact_runner::time::WallTime {
            epoch_at_zero,
            utc_offset,
        };
        if time.validate().is_ok() {
            self.launch_facts.time = Some(time);
        }
    }

    /// Where the viewer is, for the next boot's first settle
    /// (`locale NUL timeZone NUL seed [NUL formatLocale [NUL platform [NUL sourceFaults]]]`);
    /// the running host is not told.
    pub fn set_launch_place(&mut self, len: usize) {
        let text = std::str::from_utf8(&self.input[..len.min(self.input.len())]).unwrap_or("");
        if let Some(place) = exact_runner::time::Place::launched(text) {
            self.launch_facts.place = Some(place);
        }
        self.launch_facts.platform = text
            .split('\0')
            .nth(4)
            .filter(|s| !s.is_empty())
            .and_then(exact_runner::page::Platform::from_name);
        self.launch_facts.faults = text
            .split('\0')
            .nth(5)
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
    }

    /// The browser copied a completed drawing before asynchronous PNG encoding.
    pub fn canvas_snapshotted(&mut self, ticket: u64) -> bool {
        self.host
            .as_mut()
            .is_some_and(|h| h.canvas_snapshotted(ticket))
    }

    /// The page applied the requesting commit's layout and drawing.
    pub fn canvas_capture_ready(&mut self, ticket: u64) -> u32 {
        let out = self.host.as_mut().map_or_else(
            || crate::batch::Batch::new().finish(None, false, 0.0, Some("not booted")),
            |host| host.canvas_capture_ready(ticket),
        );
        self.emit(out)
    }

    /// Move the clock: `mode` 0 fires every timer due (the wall clock), 1
    /// stops after a timer that sends (the agent's jump), 2 lands only the
    /// `then`s already armed, the clock unmoved (an agent's input's end),
    /// and 3 also releases already due answer timers (`clock data`).
    pub fn advance(&mut self, now_ms: f64, mode: u32) -> u32 {
        if mode >= 4 {
            return self.timer_waits(now_ms, mode);
        }
        let out = match self.host.as_mut() {
            // The `then`s an agent's input settled (Runner::land_then).
            Some(h) if mode == 2 || mode == 3 => {
                let a = if mode == 3 {
                    h.runner_mut().land_due(exact_runner::DueMode::Data)
                } else {
                    h.runner_mut().land_then()
                };
                h.advanced(a)
            }
            Some(h) if mode == 1 => h.advance_until_request(now_ms),
            Some(h) => h.advance(now_ms),
            None => "{\"ops\":[],\"timers\":false,\"error\":\"not booted\"}".to_string(),
        };
        self.emit(out)
    }

    pub(super) fn timer_waits(&mut self, cutoff: f64, mode: u32) -> u32 {
        let out = self
            .host
            .as_mut()
            .map(|h| {
                if mode == 4 {
                    h.runner_mut().hold_waits(exact_runner::WaitKinds::ALL);
                    return h.advance(cutoff);
                }
                if mode == 8 {
                    let a = h.runner_mut().complete_frame_tasks(cutoff);
                    return h.advanced(a);
                }
                let a = h.runner_mut().release_waits(
                    exact_runner::WaitKinds::from_bits((mode >> 8) as u8),
                    cutoff,
                );
                let continuing = a.continuing;
                let mut batch = h.advanced(a.advanced);
                if continuing {
                    batch.pop();
                    batch.push_str(",\"waitContinue\":true}");
                }
                batch
            })
            .unwrap_or_else(|| "{\"ops\":[]}".into());
        self.emit(out)
    }

    /// Requests that hold a clock or a module replacement, including turns parked
    /// inside a source: `0` none, `1` active (`Runner::has_pending`: clocks and
    /// replacement wait), `2` replacement-only (superseded request with effects
    /// awaiting settlement). Declared holds and streams after their first message
    /// keep the runner's exemptions.
    pub fn requests_pending(&self) -> u32 {
        self.host.as_ref().map_or(0, |h| {
            let runner = h.runner();
            if runner.has_pending() {
                1
            } else if runner.has_replacement_pending() {
                2
            } else {
                0
            }
        })
    }

    /// Whether the live runner holds a module replacement back
    /// (`Runner::holds_replacement`). After a failed activation its waiting
    /// sends would wait for the session, so only requests in flight hold then.
    pub fn holds_replacement(&self) -> u32 {
        u32::from(self.host.as_ref().is_some_and(|h| {
            let runner = h.runner();
            if self.activation_failed {
                runner.has_replacement_pending()
            } else {
                runner.holds_replacement()
            }
        }))
    }

    /// Whether clock data can release an answer timer before waiting for requests.
    pub fn answer_timer_due(&self) -> bool {
        self.host
            .as_ref()
            .is_some_and(|h| h.runner().answer_timer_due_now())
    }

    /// Whether the substitute feeds a canvas a sensor's samples (LLP
    /// 1133.013 D6): the agent's clock then steps the worlds a frame at a time.
    pub fn sensor_inputs(&self) -> u32 {
        u32::from((self.host.as_ref()).is_some_and(|h| h.runner().surface_sensor_inputs()))
    }

    /// The samples the substitute's canvas inputs owe their surfaces up to
    /// `to_ms`, as `[{"surface", "event"}]`, each event the input JSON a
    /// canvas takes.
    pub fn sensor_events(&mut self, to_ms: f64) -> u32 {
        let events = (self.host.as_mut())
            .map(|h| h.runner_mut().surface_sensor_events(to_ms))
            .unwrap_or_default();
        let out: Vec<serde_json::Value> = (events.into_iter())
            .map(|(surface, event)| serde_json::json!({ "surface": surface, "event": event }))
            .collect();
        self.emit(serde_json::Value::Array(out).to_string())
    }

    /// The page's clock owns time (`Some`), or the agent's seekable one does
    /// (`None`): the running runner and every one booted later take it.
    pub fn set_live_clock(&mut self, now: Option<fn() -> f64>) {
        self.live_clock = now;
        // On the page's clock the browser presents what the runner commits:
        // `presented` waits for the first picture (LLP 1069.000 D2 r7). The
        // page sets the clock before every boot, so every runner it makes
        // reads this.
        exact_runner::page::set_awaits_present(now.is_some());
        self.give_clock();
    }

    /// The first animation frame after a runner's first commit: the present
    /// of the page's first picture (LLP 1069.000 D2 r7).
    pub fn page_presented(&mut self) -> u32 {
        let out = self
            .host
            .as_mut()
            .map_or_else(|| "{\"ops\":[]}".into(), |h| h.page_presented());
        self.emit(out)
    }

    /// `prefer presented`: 0 gives the fact back to the page, 1 holds it
    /// false, 2 true (LLP 1069.000 D6).
    pub fn prefer_presented(&mut self, code: u32) -> u32 {
        let preferred = [None, Some(false), Some(true)]
            .get(code as usize)
            .copied()
            .flatten();
        let out = self
            .host
            .as_mut()
            .map_or_else(|| "{\"ops\":[]}".into(), |h| h.prefer_presented(preferred));
        self.emit(out)
    }

    /// What a boot is told at launch: the date and place last told, and the
    /// page's clock now, where a fresh runner's clock starts (a checkpoint
    /// keeps its own).
    pub(super) fn launch(&self) -> exact_runner::time::Launch {
        exact_runner::time::Launch {
            clock: self.live_clock.map(|now| now()),
            ..self.launch_facts.clone()
        }
    }

    pub(super) fn give_clock(&mut self) {
        let sample = self
            .live_clock
            .map(|now| Box::new(now) as Box<dyn FnMut() -> f64>);
        if let Some(h) = self.host.as_mut() {
            h.runner_mut().hold_waits(exact_runner::WaitKinds::ALL);
            h.runner_mut().set_live_clock(sample);
            // A held spring starts at the browser's ready time; under the
            // agent's clock at its commit (LLP 1003.001 D7, D9).
            h.set_start_on_frame(self.live_clock.is_some());
        }
    }
}

/// `exact_live_clock(on)`, in the artifact `host!` makes: nonzero, the
/// page's clock owns time; zero, the agent's seekable one does (the timers
/// RFC, D1). The page's clock is the `exact_clock.now` import, which this
/// crate, forbidding `unsafe`, cannot declare; the artifact does, as it
/// declares its exports.
#[macro_export]
#[doc(hidden)]
macro_rules! live_clock_export {
    ($bridge:ident) => {
        /// Whether a clock must wait for a runner request, even without host work.
        #[no_mangle]
        pub extern "C" fn exact_requests_pending() -> u32 {
            $bridge.with(|b| b.borrow().requests_pending())
        }

        /// Nonzero while requests in flight or waiting sends hold a module replacement back.
        #[no_mangle]
        pub extern "C" fn exact_holds_replacement() -> u32 {
            $bridge.with(|b| b.borrow().holds_replacement())
        }

        /// Whether clock data can release an answer timer before waiting for requests.
        #[no_mangle]
        pub extern "C" fn exact_answer_timer_due() -> u32 {
            $bridge.with(|b| u32::from(b.borrow().answer_timer_due()))
        }

        /// Nonzero while the substitute feeds a canvas a sensor's samples.
        #[no_mangle]
        pub extern "C" fn exact_sensor_inputs() -> u32 {
            $bridge.with(|b| b.borrow().sensor_inputs())
        }

        /// The samples owed the canvases up to `to_ms`; returns the length.
        #[no_mangle]
        pub extern "C" fn exact_sensor_events(to_ms: f64) -> u32 {
            $bridge.with(|b| b.borrow_mut().sensor_events(to_ms))
        }

        /// The first animation frame after a runner's first commit.
        #[no_mangle]
        pub extern "C" fn exact_page_presented() -> u32 {
            $bridge.with(|b| b.borrow_mut().page_presented())
        }

        /// `prefer presented`: 0 none, 1 false, 2 true.
        #[no_mangle]
        pub extern "C" fn exact_prefer_presented(code: u32) -> u32 {
            $bridge.with(|b| b.borrow_mut().prefer_presented(code))
        }

        /// Nonzero: the page's clock owns time; zero: the agent's does.
        #[no_mangle]
        pub extern "C" fn exact_live_clock(on: u32) {
            // `performance.now()` from the origin the glue gives every
            // other time from, in the runner's milliseconds.
            #[cfg(target_arch = "wasm32")]
            fn page_now() -> f64 {
                #[link(wasm_import_module = "exact_clock")]
                extern "C" {
                    fn now() -> f64;
                }
                // SAFETY: a pure read of the page's clock.
                unsafe { now() }
            }
            // Off the page there is no page clock: a sample that is no time.
            #[cfg(not(target_arch = "wasm32"))]
            fn page_now() -> f64 {
                f64::NAN
            }
            let now = (on != 0).then_some(page_now as fn() -> f64);
            $bridge.with(|b| b.borrow_mut().set_live_clock(now))
        }
    };
}

#[cfg(test)]
#[path = "clock_tests.rs"]
mod clock_tests;
