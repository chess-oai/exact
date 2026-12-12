use super::*;
use crate::executor::pump::Pump;
use std::time::Instant;

impl<D: DataSource> Bridge<D> {
    /// Fulfill ready replies as separate transactions, then lay out and
    /// present one batch within the wake's budget (LLP 1162 D3).
    pub fn pump(&mut self, now_ms: f64) -> u32 {
        self.pump_with_clock(now_ms, Instant::now)
    }

    fn pump_with_clock(&mut self, now_ms: f64, clock: impl Fn() -> Instant) -> u32 {
        if let Some(host) = self.host.as_mut() {
            if host.take_launch_store_change() {
                if let Some(executor) = self.executor.as_deref() {
                    executor.begin_pump();
                } else if let Some(waker) = &self.no_io_waker {
                    waker.begin_pump();
                }
                let out = host.refresh_store_after(false);
                if let Some(executor) = self.executor.as_deref() {
                    executor.notify();
                } else if let Some(waker) = &self.no_io_waker {
                    waker.notify();
                }
                return self.emit(out);
            }
        }
        let out = match (self.host.as_mut(), self.executor.as_deref()) {
            (Some(host), Some(executor)) => {
                struct EndPump<'a>(&'a dyn crate::executor::Io);
                impl Drop for EndPump<'_> {
                    fn drop(&mut self) {
                        self.0.end_pump_batch();
                    }
                }
                executor.begin_pump_batch();
                let _end_pump = EndPump(executor);
                host.runner_mut().collect_aborts();
                let mut pump = Pump::new(clock);
                let turn = &mut self.refusal_turn;
                let out = host.fulfill_ready(
                    |runner| {
                        pump.ready(
                            runner,
                            turn,
                            || executor.ordered_idle(),
                            || executor.drain(),
                        )
                    },
                    now_ms,
                );
                if host.has_request_refusals(executor.ordered_idle())
                    || host.runner().has_deferred_replies()
                {
                    executor.notify();
                }
                out
            }
            // An archive without I/O: what settles is what the bridge
            // refused for want of it (`without_io`), within the same budget,
            // waking again for the rest.
            (Some(host), None) if self.links.io.is_none() => {
                if let Some(waker) = &self.no_io_waker {
                    waker.begin_pump();
                }
                host.runner_mut().collect_aborts();
                let mut pump = Pump::new(clock);
                let turn = &mut self.refusal_turn;
                let out = host
                    .fulfill_ready(|runner| pump.ready(runner, turn, || true, Vec::new), now_ms);
                // Cancellations are an executor's to act on; none runs.
                host.runner_mut().take_explicit_aborts();
                Self::wake_for_refusals(host, self.wake);
                out
            }
            (Some(host), None) => host.fulfill_all(vec![], now_ms),
            _ => not_booted(),
        };
        self.emit(out)
    }
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
