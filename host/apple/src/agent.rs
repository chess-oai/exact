//! Read operations over the Apple host's settled layout and runner, and
//! the `then`s an input settled.
use super::*;
use std::fmt::Write;

impl<D: DataSource> Host<D> {
    /// Land due work with the clock unmoved: `mode` 2 runs
    /// [`exact_runner::Runner::land_then`], 3 runs [`exact_runner::DueMode::First`],
    /// 4 enters close/quit drain (suppressing canvas frames, surface updates
    /// and commands) and runs [`exact_runner::DueMode::Queues`], and 5 runs
    /// [`exact_runner::DueMode::Data`].
    pub fn land_then(&mut self, mode: u32) -> String {
        let a = match mode {
            3 => self.runner.land_due(exact_runner::DueMode::First),
            4 => {
                self.holds_told.quit_drain = true;
                self.runner.land_due(exact_runner::DueMode::Queues)
            }
            5 => self.runner.land_due(exact_runner::DueMode::Data),
            _ => self.runner.land_then(),
        };
        self.advanced(a)
    }

    /// Action endings are delivery, separate from the agent's recent history.
    pub fn take_ended_actions(&mut self) -> String {
        format!("{{\"ended\":{}}}", self.runner.take_ended_actions())
    }

    pub(crate) fn agent_batch(&mut self, request: &str) -> Option<Result<String, String>> {
        if exact_runner::json::field_str(request, "op").as_deref() == Some("pictureHold") {
            let held = exact_runner::json::field_bool(request, "held");
            return Some(Ok(self.set_picture_hold(held)));
        }
        self.drop_stream(request)
            .or_else(|| self.release_fetch(request))
    }

    pub(crate) fn drop_stream(&mut self, request: &str) -> Option<Result<String, String>> {
        exact_runner::agent::drop_stream(&mut self.runner, request).map(|result| {
            result.map(|drop| self.commit(&drop.receipts, drop.error.map(|e| format!("{e:?}"))))
        })
    }

    pub(crate) fn release_fetch(&mut self, request: &str) -> Option<Result<String, String>> {
        exact_runner::agent::release_fetch(&mut self.runner, request).map(|result| {
            result.map(|adv| self.commit(&adv.receipts, adv.error.map(|e| format!("{e:?}"))))
        })
    }

    /// The agent API's read operations (LLP 1012): `tree`, `state`, and
    /// `logs` from the runner; `settle` — the clock at which the last
    /// transition in flight ends, milliseconds, `null` when quiescent — from
    /// the engine (and a resource's re-ask), which is what the presenter's
    /// `clock` advances to.
    pub fn agent(&self, request: &str) -> String {
        if exact_runner::json::field_str(request, "op").as_deref() == Some("settle") {
            let engine = self.engine.settle_time().map(|t| t * 1000.0);
            return match engine
                .into_iter()
                .chain(self.runner.text_axes_settle_ms())
                // A re-ask after a turn over its budget: no I/O to wait on, so
                // the clock goes to it (exact-runner's `overrun.rs`).
                .chain(self.runner.reask_due_ms())
                // An answer waiting on its own timer (`data_timers.rs`): the clock goes to it too.
                .chain(self.runner.data_timer_due_ms())
                // A route-overflow check owed by the wake's throttle (`route_overflow.rs`).
                .chain(self.route_overflow_owed_ms())
                .reduce(f64::max)
            {
                Some(t) => format!("{{\"settle\":{}}}", exact_runner::json::num(t)),
                None => "{\"settle\":null}".to_string(),
            };
        }
        // A native content region's frames are the host's, not the kernel's
        // (LLP 1080.001 D2): `layout agree` must not compare them.
        if exact_runner::json::field_str(request, "op").as_deref() == Some("frames") {
            return exact_runner::agent::frames(&self.runner, request, &|id| {
                self.native_protected_id(id)
            });
        }
        match exact_runner::json::field_str(request, "op").as_deref() {
            Some("saveWindow") => exact_data::storage::save_test_window(
                &self.runner,
                crate::picker::agent_secret_root(self.runner.data_ref().app_id()),
                request,
            ),
            Some("node") => self.node_reply(request),
            Some("state") => self.state_reply(request),
            Some("boxLayout") => self.box_layout_reply(),
            Some("clockCounts") => format!(
                "{{\"inflight\":{},\"background\":{}{}{}}}",
                self.runner.in_flight().len(),
                self.runner.background_operations(),
                if exact_runner::json::field_bool(request, "data")
                    && self.runner.answer_timer_due_now()
                {
                    ",\"answerTimerDue\":true"
                } else {
                    ""
                },
                if self.route_overflow_requested() {
                    ",\"routeOverflowPending\":true"
                } else {
                    ""
                },
            ),
            _ => exact_runner::agent::handle(&self.runner, request),
        }
    }

    /// The runner's `node` for `{"id":V}` (`"plan":true` adds the plan's
    /// digest), with what this host lays out itself (its flat views).
    pub fn node_reply(&self, request: &str) -> String {
        let reply = exact_runner::agent::node_request(&self.runner, request);
        let mut reply = exact_runner::agent::tagged(&self.runner, reply);
        if let Some(id) = exact_runner::json::field_num(request, "id").map(|v| v as ViewId) {
            self.flat_agent(id, &mut reply);
        }
        reply
    }

    /// The runner's `state`, with the kernel's provisional layouts.
    pub fn state_reply(&self, request: &str) -> String {
        if exact_runner::agent::has_mask_payload(request) {
            return exact_runner::agent::mask_state_request(&self.runner, request);
        }
        let reply = exact_runner::agent::state_with(&self.runner, request);
        let mut reply = exact_runner::agent::tagged(&self.runner, reply);
        if reply.ends_with('}') {
            reply.pop();
            let _ = write!(
                reply,
                ",\"kernelLayout\":{{\"provisionalLayouts\":{}}}}}",
                self.runner.kernel().provisional_layouts()
            );
        }
        reply
    }

    /// Layout inputs for UIKit's `boxes` read, independent of the presenter's cache.
    fn box_layout_reply(&self) -> String {
        use exact_kernel::LayoutAnchor;
        use serde_json::{json, Map};
        let kernel = self.runner.kernel();
        let anchor = |anchor| match anchor {
            LayoutAnchor::Flow => json!("flow"),
            LayoutAnchor::ContainingBlock(owner) => json!(owner),
        };
        let anchors: Map<_, _> = kernel
            .layout_anchors()
            .into_iter()
            .map(|(id, x, y)| (id.to_string(), json!([anchor(x), anchor(y)])))
            .collect();
        let spacers = match self.runner.collection_spacers(1 << 20) {
            Ok(spacers) => spacers,
            Err(reason) => return json!({"error": format!("boxes: {reason}")}).to_string(),
        };
        let spacers: Map<_, _> = spacers
            .into_iter()
            .map(|(id, axis, extent, gap)| {
                let axis = if axis == exact_runner::ListAxis::Horizontal {
                    "x"
                } else {
                    "y"
                };
                (
                    id.to_string(),
                    json!({"axis": axis, "extent": extent, "gap": gap}),
                )
            })
            .collect();
        let stickies: Map<_, _> = kernel
            .sticky_nodes()
            .into_iter()
            .filter_map(|key| {
                let id = kernel.node_by_key(key)?.id;
                let c = kernel.sticky_constraint(key)?;
                Some((
                    id.to_string(),
                    json!({
                        "scroller": c.scroller, "natural": c.natural, "limit": c.limit,
                        "port": c.port, "insets": c.insets,
                    }),
                ))
            })
            .collect();
        let timelines: Map<_, _> = (self.timeline_offsets().into_iter())
            .map(|(id, offset)| (id.to_string(), json!(offset)))
            .collect();
        json!({
            "anchors": anchors, "spacers": spacers, "stickies": stickies, "timelines": timelines,
        })
        .to_string()
    }

    /// The agent's `sensorEvents` (LLP 1133.013 D6): what the substitute's
    /// canvas inputs owe their surfaces up to `to`, which the Swift agent
    /// hands each surface before it steps the worlds a frame; `inputs` is
    /// false when no input runs or has an end still to deliver.
    pub(crate) fn sensor_events(&mut self, request: &str) -> String {
        let to = exact_runner::json::field_num(request, "to").unwrap_or(0.0);
        let inputs = self.runner.surface_sensor_inputs();
        let events: Vec<String> = if inputs {
            (self.runner.surface_sensor_events(to).into_iter())
                .map(|(surface, event)| {
                    let surface = serde_json::to_string(&surface).unwrap_or_default();
                    format!("{{\"surface\":{surface},\"event\":{event}}}")
                })
                .collect()
        } else {
            Vec::new()
        };
        format!("{{\"inputs\":{inputs},\"events\":[{}]}}", events.join(","))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::MonospaceMeasurer;
    use exact_plan::Value;
    use exact_runner::DataError;

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    #[test]
    fn box_layout_reply_uses_the_runner_and_kernel_geometry() {
        let source = r#"keyframes drift
  to translate="0px 40px"

component App
  view
    column width=320 height=740
      box testId="list" position="relative" width=320 height=740 display="flex" flex-direction="column"
        box testId="static-footer" display="block" height=100
          box testId="abs-top" position="absolute" top=10 left=10 width=20 height=20
          box testId="abs-right" position="absolute" right=10 width=20 height=20
        box testId="rel-footer" position="relative" height=80
          box testId="abs-in-rel" position="absolute" top=10 width=20 height=20
        box testId="fixed-vp" position="fixed" top=12 left=12 width=20 height=20
      box testId="ignore-list" position="relative" display="block" -exact-safe-area-ignore="container" width=320 height=100
        box testId="ignore-abs" position="absolute" width=20 height=20
      scroll testId="port" height=100
        view testId="sticky" position="sticky" top=20 height=30
        view height=200
      list testId="cards" virtualized=true display="flex" width=300 height=100 gap=8 overflow-x="scroll" overflow-y="hidden" estimated-item-width=56
        for n in range(1000) key=n
          view width=56 height=100
      scroll testId="page" height=100 scroll-timeline="--page y"
        view testId="follower" height=300 animation="drift 1s linear both" animation-timeline="--page"
"#;
        let plan = contract::compile(source).unwrap().encode();
        let measurer = Box::new(MonospaceMeasurer::default());
        let (mut host, _) = Host::boot(&plan, NoData, measurer, 320.0, 740.0).unwrap();
        let id = |name: &str| {
            let k = host.runner.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let reply: serde_json::Value =
            serde_json::from_str(&host.agent(r#"{"op":"boxLayout"}"#)).unwrap();
        let anchors = reply["anchors"].as_object().unwrap();
        let list = serde_json::json!(id("list"));
        let rel_footer = serde_json::json!(id("rel-footer"));
        let ignore_list = serde_json::json!(id("ignore-list"));
        assert_eq!(
            anchors[&id("abs-top").to_string()],
            serde_json::json!([list, list])
        );
        assert_eq!(
            anchors[&id("abs-right").to_string()],
            serde_json::json!([list, "flow"])
        );
        assert_eq!(
            anchors[&id("abs-in-rel").to_string()],
            serde_json::json!([rel_footer, rel_footer])
        );
        assert_eq!(
            anchors[&id("fixed-vp").to_string()],
            serde_json::json!([null, null])
        );
        assert_eq!(
            anchors[&id("ignore-abs").to_string()],
            serde_json::json!([ignore_list, "flow"])
        );
        assert!(!anchors.contains_key(&id("static-footer").to_string()));
        let sticky = &reply["stickies"][id("sticky").to_string()];
        assert_eq!(sticky["scroller"], id("port"));
        assert_eq!(
            sticky["insets"],
            serde_json::json!([20.0, null, null, null])
        );
        let list = host.runner.collection(id("cards")).unwrap();
        let omitted = list.count - list.rows.len();
        assert!(omitted > 0);
        let spacers = reply["spacers"].as_object().unwrap();
        assert_eq!(spacers.len(), 1);
        let (_, spacer) = spacers.iter().next().unwrap();
        assert_eq!(spacer["axis"], "x");
        assert_eq!(spacer["gap"], 8.0);
        assert_eq!(spacer["extent"], (64 * omitted - 8) as f64);
        // A timeline's consumer is listed with its scroller's offset on the
        // timeline's axis.
        let follower = id("follower").to_string();
        assert_eq!(reply["timelines"], serde_json::json!({ &follower: 0.0 }));
        host.timeline_scrolled(Some(id("page")), 0.0, 120.0);
        let reply: serde_json::Value =
            serde_json::from_str(&host.agent(r#"{"op":"boxLayout"}"#)).unwrap();
        assert_eq!(reply["timelines"], serde_json::json!({ &follower: 120.0 }));
    }

    #[test]
    fn state_reply_masks_host_sections_payload() {
        let plan = contract::compile(
            r#"component App
  view
    column
      input type="password" value="pa\nss"
      input type="password" value="bound-secret"
"#,
        )
        .unwrap()
        .encode();
        let measurer = Box::new(MonospaceMeasurer::default());
        let (host, _) = Host::boot(&plan, NoData, measurer, 320.0, 240.0).unwrap();
        let reply = host.state_reply(
            r#"{"passwords":["hunter2"],"mask":{"window":{"title":"hunter2"},"bound":"bound-secret","displayed":"pass","other":"visible"}}"#,
        );
        assert_eq!(
            reply,
            r#"{"window":{"title":"•••"},"bound":"•••","displayed":"•••","other":"visible"}"#
        );
    }
}
