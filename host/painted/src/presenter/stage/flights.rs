//! Shared elements across a route change on the stage (LLP 1013.004 D4).
use super::*;
use exact_kernel::handoff::pair_routes;
use exact_motion::Transition;

/// Compose's default `boundsTransform` for a shared element, `spring()`
/// with damping ratio 1 and stiffness 400 (LLP 1013.004 D4).
pub(super) fn bounds_spring() -> Transition {
    Transition {
        property: exact_motion::TransitionProperty::All,
        duration: 0.0,
        delay: 0.0,
        timing: exact_motion::TimingFunction::Spring(exact_motion::SpringConfig {
            stiffness: 400.0,
            damping: 40.0,
            mass: 1.0,
        }),
    }
}

impl<D: DataSource> Presenter<D> {
    /// The names a push from `old` to `new`, or a pop of `old`, pairs.
    pub(super) fn pairs(
        &self,
        forward: bool,
        (old, new): (NodeKey, NodeKey),
    ) -> Vec<(NodeKey, NodeKey)> {
        match forward {
            true => pair_routes(self.host.kernel(), old, new),
            false if self.stage.pops.1 == Some((old, new)) => self.stage.pops.2.clone(),
            false => Vec::new(),
        }
    }

    /// Fly the names a push from `old` to `new`, or a pop of `old`, pairs.
    pub(super) fn fly_routes(
        &mut self,
        forward: bool,
        (old, new): (NodeKey, NodeKey),
        curve: &Transition,
    ) {
        for (from, to) in self.pairs(forward, (old, new)) {
            self.host.fly(from, to, curve, true);
        }
    }

    /// Take the crossing's pose off each flight's destination, so the
    /// reader aims at its rest, as Compose aims at the lookahead bounds
    /// (LLP 1013.004 D4). On a container's clock, from the source to the
    /// rest, they move with its box as one transform: aimed at their pose
    /// in it, they would move with it twice.
    pub(crate) fn unpose_flights(&mut self) {
        let crossing = |s: &&Shift| !s.through;
        let Some(shift) = self.stage.shift.as_ref().filter(crossing) else {
            return;
        };
        let poses = self.shift_poses(self.host.now(), shift.sheet);
        // Where each crossing route rests in the page: at its frame in a sheet's block, at the sheet's origin, or in a
        // split's column, at the column's (`pane_frame`)
        let block = (shift.sheet.and_then(|m| self.sheet_block_origin(m))).unwrap_or_default();
        let rest = |key: NodeKey| {
            let node = self.host.kernel().node_by_key(key)?;
            match shift.sheet {
                Some(_) => Some((block.0 + node.frame.x, block.1 + node.frame.y)),
                None => self.pane_frame(node.id).map(|f| (f.x, f.y)),
            }
        };
        let rests = [shift.incoming, shift.outgoing].map(|key| (key, rest(key)));
        let kernel = self.host.kernel();
        for f in &mut self.brush.shared.frames {
            let mut route = kernel.node_by_key(f.to);
            while let Some(node) = route
                .as_ref()
                .filter(|n| ![shift.incoming, shift.outgoing].contains(&n.key))
            {
                route = node.parent.and_then(|id| kernel.node(id));
            }
            let Some(route) = route else {
                continue;
            };
            let pose = if route.key == shift.incoming {
                poses.1
            } else {
                poses.0
            };
            let Some(at) = (rests.iter())
                .find(|(key, _)| *key == route.key)
                .and_then(|(_, at)| *at)
            else {
                continue;
            };
            // posed = at + d + o + s(p - o) for p in the route, s each
            // axis's scale; rest = at + p.
            let (o, d) = (pose.origin, (pose.dx, pose.dy));
            let s = (
                pose.scale * pose.scale_axes.0,
                pose.scale * pose.scale_axes.1,
            );
            // A route scaled to nothing has no rest to aim at yet, and a
            // turned one's is no box's scale and offset (LLP 1013.004).
            if s.0.abs() < 1e-3 || s.1.abs() < 1e-3 || pose.rotate != 0.0 {
                continue;
            }
            f.unpose = [
                1.0 / s.0,
                1.0 / s.1,
                at.0 + o.0 - (at.0 + d.0 + o.0) / s.0,
                at.1 + o.1 - (at.1 + d.1 + o.1) / s.1,
            ];
        }
    }

    /// The pairs a pop of the top route would fly, kept: a pop has removed
    /// the route by the time its crossing starts (LLP 1013.004 D1).
    pub(super) fn remember_pops(&mut self, keys: &[NodeKey], kinds: &[Presented]) {
        let stamp = self.host.pops_stamp();
        let route_pair = match keys.len() {
            n if n > 1 && kinds[n - 1] != Presented::Sheet => Some((keys[n - 1], keys[n - 2])),
            _ => None,
        };
        if (self.stage.pops.0, self.stage.pops.1) != (stamp, route_pair) {
            let pairs = match route_pair {
                Some((leaving, arriving)) => {
                    #[cfg(test)]
                    {
                        self.stage.pops_rebuilds += 1;
                    }
                    pair_routes(self.host.kernel(), leaving, arriving)
                }
                None => Vec::new(),
            };
            self.stage.pops = (stamp, route_pair, pairs);
        }
    }

    /// A Back preview ends, and a pop that flies nothing lets its flights go.
    pub(super) fn settle_preview(&mut self, keys: &[NodeKey], now: f64) {
        // A cancelled preview shows the route beneath until the flights it
        // sent back have landed.
        let (host, pairs) = (&self.host, &self.stage.pops.2);
        self.stage.preview.take_if(|p| {
            !p.live(keys) || p.returned(now) && !pairs.iter().any(|(_, to)| host.in_flight(*to))
        });
        // A pop whose crossing flies nothing (a fade through) ends a
        // preview's flights where Back went; a container lets its names go
        // when it lands.
        let carries = (self.stage.shift.as_ref()).is_some_and(|s| s.names.is_some());
        if self.stage.preview.is_none() && !carries {
            self.host.release_flights(&bounds_spring(), true);
        }
    }

    /// A crossing's names under motion turned off, on a container's clock,
    /// and as the crossing ends.
    pub(super) fn settle_shift(&mut self, now: f64) {
        if self.motion_off() {
            if self.stage.shift.take().is_some_and(|s| s.names.is_some()) {
                self.host.land_seeking();
            }
            self.stage.preview = None;
        }
        if let Some((names, seeked)) = (self.stage.shift.as_ref()).and_then(|s| {
            let (names, from) = s.names.as_ref()?;
            Some((
                names.clone(),
                from + (1.0 - from) * s.progress.at(now).clamp(0.0, 1.0),
            ))
        }) {
            self.host.seek_flights(&names, seeked);
        }
        // A route that flies in as a whole covers the route beneath only
        // when it lands, so that one is drawn until then. A container's own
        // names land with it, below.
        let flies_in = |s: &Shift| {
            s.forward
                && !(s.names.as_ref())
                    .is_some_and(|(n, _)| n.iter().any(|&(_, to)| to == s.incoming))
                && (self.host.kernel().node_by_key(s.incoming))
                    .is_some_and(|n| self.host.flying(n.id))
        };
        if (self.stage.shift.as_ref()).is_some_and(|s| !s.progress.moving(now) && !flies_in(s))
            && self.stage.shift.take().is_some_and(|s| s.names.is_some())
        {
            self.host.land_seeking();
        }
    }

    /// Settle a finished route shift and release its arriving hold on a motion tick.
    pub(in crate::presenter) fn settle_stage_shift(&mut self, now: f64) {
        if self.stage.shift.is_none() {
            return;
        }
        self.settle_shift(now);
        self.hold_arriving();
    }

    /// The route on top of the stage.
    pub(in crate::presenter) fn stage_top(&self) -> Option<NodeKey> {
        self.stage.seen.last().copied()
    }

    /// A view transition's commit lands its push or pop without the
    /// stage's own motion, as on iOS (LLP 1013.003 D3).
    pub(in crate::presenter) fn land_shift(&mut self) {
        if self.stage.shift.take().is_some_and(|s| s.names.is_some()) {
            self.host.land_seeking();
        }
        self.hold_arriving();
    }

    /// Fly the names a crossing from `old` to `new` pairs; `kind`: whether
    /// it is a fade through, and its container; `preview`: the Back it commits.
    pub(super) fn fly_shift(
        &mut self,
        forward: bool,
        (old, new): (NodeKey, NodeKey),
        kind: (bool, Option<zoom::Container>),
        preview: Option<touch::Preview>,
    ) {
        // The names both routes hold fly on the crossing's own timing,
        // whatever their authored curve (LLP 1013.004 D2, D4).
        match kind {
            (true, _) => {}
            (false, Some(_)) => {
                let pairs = self.pairs(forward, (old, new));
                let seeked =
                    (preview.and_then(|p| p.progress_for(old))).map_or(0.0, zoom::emphasized);
                self.host.seek_flights(&pairs, seeked);
                if let Some(s) = self.stage.shift.as_mut() {
                    s.names = Some((pairs, seeked));
                }
            }
            (false, None) => self.fly_routes(forward, (old, new), &bounds_spring()),
        }
    }

    /// The leaving and arriving routes' poses in a crossing or a
    /// predictive Back, in the page or in the sheet `sheet` opened.
    pub(super) fn shift_poses(&self, now: f64, sheet: Option<NodeKey>) -> (Pose, Pose) {
        let width = match sheet {
            Some(_) => self.sheet_span().1,
            None => self.viewport.0,
        };
        if let Some(shift) = self.stage.shift.as_ref().filter(|s| s.sheet == sheet) {
            if let Some(part) = &shift.authored {
                // About the moving route's settled border box while it is live, its block installed and its band
                // cleared; a removed route keeps the size it left with
                let moving = if shift.forward {
                    shift.incoming
                } else {
                    shift.outgoing
                };
                let pose = part.pose_at(now - shift.progress.start, self.posed_size(moving));
                return match shift.forward {
                    true => (Pose::REST, pose),
                    false => (pose, Pose::REST),
                };
            }
            let (t, linear) = (
                shift.progress.at(now).clamp(0.0, 1.0),
                shift.progress.linear(now),
            );
            if let Some(container) = shift.container {
                let pose = container.pose(shift.forward, t, shift.from);
                return match shift.forward {
                    true => (Pose::REST, pose),
                    false => (pose, Pose::REST),
                };
            }
            if shift.through {
                let (w, h) = self.window().map_or(self.viewport, |window| window.size);
                let page = self.chrome().frame;
                let out_pose = Pose {
                    opacity: (1.0 - t / AXIS_FADE).clamp(0.0, 1.0),
                    ..Pose::REST
                };
                // MaterialFadeThrough applies its interpolator to both
                // providers: FadeThrough's threshold is eased progress,
                // and Scale runs for the whole transition.
                let in_pose = Pose {
                    scale: FADE_THROUGH_SCALE + (1.0 - FADE_THROUGH_SCALE) * t,
                    origin: (w / 2.0 - page[0], h / 2.0 - page[1]),
                    opacity: ((t - AXIS_FADE) / (1.0 - AXIS_FADE)).clamp(0.0, 1.0),
                    ..Pose::REST
                };
                return (out_pose, in_pose);
            }
            let way = if shift.forward != shift.rtl {
                1.0
            } else {
                -1.0
            };
            // The fades go by the clock, the moves by the curve.
            let out_fade = (1.0 - linear / AXIS_FADE).clamp(0.0, 1.0);
            let in_fade = ((linear - AXIS_FADE) / (1.0 - AXIS_FADE)).clamp(0.0, 1.0);
            let out_pose = match shift.from {
                Some(from) => Pose {
                    dx: from.dx + (from.dx.signum() * width * 0.1) * t,
                    opacity: out_fade,
                    ..from
                },
                None => Pose {
                    dx: -way * AXIS_SHIFT * t,
                    opacity: out_fade,
                    ..Pose::REST
                },
            };
            let in_pose = match shift.from {
                Some(_) => Pose::REST,
                None => Pose {
                    dx: way * AXIS_SHIFT * (1.0 - t),
                    opacity: in_fade,
                    ..Pose::REST
                },
            };
            return (out_pose, in_pose);
        }
        match &self.stage.preview {
            Some(p) => match self.previewed_exit(p) {
                Some(exit) => {
                    let size = (self.stage.top.as_ref()).and_then(|top| self.posed_size(top.key));
                    (
                        exit.pose_at(self.play_ms(p.shown(now), exit.ms()), size),
                        Pose::REST,
                    )
                }
                None => (p.page_pose(now, width, self.viewport.1), Pose::REST),
            },
            None => (Pose::REST, Pose::REST),
        }
    }
}
