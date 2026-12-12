//! Deferred `scrollIntoView` reveals when the target was not in the previous
//! acknowledged frame (#3987), plus pre-paint reveals for flights and focus.
use super::*;

const PENDING_SCROLL_REVEAL_BOUND: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScrollAlign {
    Start,
    Center,
    End,
    Nearest,
}

impl ScrollAlign {
    pub(super) fn parse(value: Option<&str>, default: Self) -> Self {
        match value {
            None => default,
            Some("start") => Self::Start,
            Some("center") => Self::Center,
            Some("end") => Self::End,
            Some(_) => Self::Nearest,
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Center => "center",
            Self::End => "end",
            Self::Nearest => "nearest",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PendingScrollReveal {
    pub(super) key: exact_kernel::NodeKey,
    pub(super) block: ScrollAlign,
    pub(super) inline: ScrollAlign,
    pub(super) glide: bool,
    pub(super) act: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ScrollApply {
    Immediate,
    Stage,
    Glide,
}

impl<D: DataSource> Presenter<D> {
    pub(in crate::presenter) fn has_instant_scroll_reveal(&self) -> bool {
        if self.display.attached() {
            self.display.submitting()
                && self
                    .pending_scroll_reveals
                    .first()
                    .is_some_and(|r| !r.glide)
        } else {
            !self.pending_scroll_reveals.is_empty()
        }
    }

    pub(in crate::presenter) fn reveal_before_paint(&mut self) {
        let arrivals = std::mem::take(&mut self.host.flights.reveal);
        let focus = self.focus_reveal.take().filter(|key| {
            self.focus
                .and_then(|id| self.host.kernel().node(id))
                .is_some_and(|n| n.key == *key)
        });
        for (key, clear_pinned) in arrivals
            .into_iter()
            .map(|k| (k, false))
            .chain(focus.into_iter().map(|k| (k, true)))
        {
            let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
                continue;
            };
            self.scroll_into_with(
                id,
                false,
                true,
                ScrollApply::Immediate,
                clear_pinned,
                Geometry::Current,
                |t, p| {
                    (
                        aligned("nearest", t.0, t.0 + t.2, p.0, p.2) - p.0,
                        aligned("nearest", t.1, t.1 + t.3, p.1, p.3) - p.1,
                    )
                },
            );
        }
        let submitting = self.display.submitting();
        let ready: Vec<_> = if self.display.attached() {
            if submitting {
                let n = self
                    .pending_scroll_reveals
                    .iter()
                    .take_while(|r| !r.glide)
                    .count();
                self.pending_scroll_reveals.drain(..n).collect()
            } else {
                Vec::new()
            }
        } else {
            std::mem::take(&mut self.pending_scroll_reveals)
        };
        for req in ready {
            let Some(id) = self.host.kernel().node_by_key(req.key).map(|n| n.id) else {
                continue;
            };
            if !self.reveal_live_paintable(id) {
                continue;
            }
            let apply = if submitting {
                ScrollApply::Stage
            } else if req.glide {
                ScrollApply::Glide
            } else {
                ScrollApply::Immediate
            };
            self.with_lineage(req.act, |p| {
                p.apply_scroll_into_view(id, req.block, req.inline, apply, Geometry::Current);
            });
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(in crate::presenter) fn drain_pending_scroll_reveals(&mut self) {
        if self.pending_scroll_reveals.is_empty() {
            return;
        }
        let pending = std::mem::take(&mut self.pending_scroll_reveals);
        let current = self
            .display
            .boxes_current(self.host.kernel().epoch(), self.viewport);
        let mut keep = Vec::new();
        for req in pending {
            let Some(id) = self.host.kernel().node_by_key(req.key).map(|n| n.id) else {
                continue;
            };
            if !self.reveal_live_paintable(id) {
                continue;
            }
            if !keep.is_empty() {
                keep.push(req);
                continue;
            }
            if self.reveal_box(id, Geometry::Presented).is_some() {
                let apply = if req.glide {
                    ScrollApply::Glide
                } else {
                    ScrollApply::Immediate
                };
                self.with_lineage(req.act, |p| {
                    p.apply_scroll_into_view(id, req.block, req.inline, apply, Geometry::Presented);
                });
            } else if !current {
                keep.push(req);
            }
        }
        self.pending_scroll_reveals = keep;
    }

    pub(super) fn queue_scroll_reveal(&mut self, req: PendingScrollReveal) {
        self.pending_scroll_reveals.retain(|r| r.key != req.key);
        if self.pending_scroll_reveals.len() >= PENDING_SCROLL_REVEAL_BOUND {
            self.pending_scroll_reveals.remove(0);
        }
        self.pending_scroll_reveals.push(req);
        debug_assert!(self.pending_scroll_reveals.len() <= PENDING_SCROLL_REVEAL_BOUND);
    }

    pub(super) fn reveal_live_paintable(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let mut at = Some(id);
        let mut rooted = false;
        while let Some(cur) = at {
            let Some(node) = kernel.node(cur) else {
                return false;
            };
            if node.style.display == exact_kernel::Display::None {
                return false;
            }
            if node.is_root {
                rooted = true;
                break;
            }
            at = node.parent;
        }
        rooted && !self.host.route_hidden_but(id, &self.stage_shows())
    }

    pub(in crate::presenter) fn effective_scroll_of(&self, id: ViewId) -> (f32, f32) {
        let off = self.scroll_of(id);
        self.pending_model_scroll(id)
            .map_or(off, |p| (p.left.unwrap_or(off.0), p.top))
    }

    pub(super) fn apply_scroll_into_view(
        &mut self,
        id: ViewId,
        block: ScrollAlign,
        inline: ScrollAlign,
        apply: ScrollApply,
        geometry: Geometry,
    ) {
        let (block, inline) = (block.as_str(), inline.as_str());
        self.scroll_into_with(id, true, true, apply, false, geometry, |t, p| {
            (
                aligned(inline, t.0, t.0 + t.2, p.0, p.2) - p.0,
                aligned(block, t.1, t.1 + t.3, p.1, p.3) - p.1,
            )
        });
    }
}
