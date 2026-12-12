use super::*;

impl<D: DataSource> Presenter<D> {
    /// `hit` and its listener ancestors that hear `dragenter`, `dragover`
    /// or `dragleave`, innermost first.
    pub(super) fn drag_chain(&self, hit: Option<ViewId>) -> Vec<NodeKey> {
        let mut chain = Vec::new();
        let mut at = hit;
        while let Some(node) = at.and_then(|id| self.pointer_node(id, &HOVER)) {
            let kernel = self.host.kernel();
            let Some(key) = kernel.node(node).map(|n| n.key) else {
                break;
            };
            chain.push(key);
            at = self.listener_parent(kernel, node);
        }
        chain
    }

    pub(super) fn drag_point(&mut self, point: (f32, f32), held: KeyModifiers) -> Option<ViewId> {
        self.drag_in.over = true;
        self.drag_in.point = point;
        self.drag_in.held = held;
        self.drag_hit(point)
    }

    /// Record the chain at `point` and queue its crossings before any are sent.
    pub(super) fn drag_at(&mut self, point: (f32, f32), held: KeyModifiers) -> Option<ViewId> {
        let hit = self.drag_point(point, held);
        let chain = self.drag_chain(hit);
        self.drag_crossings(chain);
        self.drag_in.edge = if self.drag_in.native {
            self.drag_edge_at(point)
        } else {
            None
        };
        if self.drag_in.edge.is_none() {
            self.drag_in.edge_clock = None;
        }
        hit
    }

    /// The innermost node that takes a drop over `hit`.
    pub(super) fn drop_target(&self, hit: Option<ViewId>) -> Option<ViewId> {
        self.pointer_node(hit?, &[EventKind::Drop])
    }

    /// The drag is over `keys`, innermost first: a node it left will hear a
    /// leave if it heard an enter, and one it came over an enter, unless a
    /// pending drop is over that node, whose enter then waits for the drop
    /// to land (LLP 1094.001 D2).
    pub(super) fn drag_crossings(&mut self, keys: Vec<NodeKey>) {
        let previous = std::mem::take(&mut self.drag_in.chain);
        let pending = &self.drag_in.pending;
        let chain: Vec<Member> = keys
            .into_iter()
            .map(|key| {
                let before = previous.iter().find(|m| m.key == key);
                let was = before.is_some_and(|m| m.entered);
                let waits = pending
                    .iter()
                    .any(|p| p.visit.is_some_and(|m| m.key == key));
                Member {
                    key,
                    entered: was || !waits,
                    heard: before.is_some_and(|m| m.heard),
                    exit: before.and_then(|m| m.exit),
                    // A node still under the drag keeps its visit, and what it last heard
                    over: before.and_then(|m| m.over),
                }
            })
            .collect();
        let (point, held) = (self.drag_in.point, self.drag_in.held);
        for m in previous
            .iter()
            .filter(|m| m.entered && !chain.iter().any(|n| n.key == m.key))
        {
            self.drag_send_leave(*m, (point, held), None);
        }
        for m in chain
            .iter()
            .filter(|m| m.entered && !previous.iter().any(|p| p.key == m.key && p.entered))
        {
            self.drag_in
                .send(m.key, EventKind::Dragenter, (point, held), None);
        }
        self.drag_in.chain = chain;
    }

    /// The drag dropped where no node took it: the nodes under it that
    /// waited for a pending drop hear their enter, then every one its leave.
    pub(super) fn drag_ended(&mut self) {
        self.drag_in.over = false;
        self.drag_edge_ended();
        let (point, held) = (self.drag_in.point, self.drag_in.held);
        let chain = std::mem::take(&mut self.drag_in.chain);
        for m in chain.iter().filter(|m| !m.entered) {
            self.drag_in
                .send(m.key, EventKind::Dragenter, (point, held), None);
        }
        for m in chain {
            self.drag_send_leave(m, (point, held), None);
        }
    }

    pub(super) fn drag_send_leave(
        &mut self,
        member: Member,
        at: ((f32, f32), KeyModifiers),
        drop: Option<u32>,
    ) {
        self.drag_in
            .send(member.key, EventKind::Dragleave, at, drop);
        let sent = self.drag_in.outbox.back_mut().expect("leave was queued");
        sent.retiring = member.exit;
        sent.release_leave = member.heard;
    }

    /// Send captures in order. A skipped enter owes no leave, and renewal closes the old visit.
    pub(super) fn drag_flush(&mut self) {
        if self.drag_in.claiming {
            return;
        }
        // Every record this flush sends is taken before any of its handlers runs, since one may move what the next
        // measures
        self.drag_take_records(false);
        self.drag_refresh_exit_records();
        let limit = self.drag_in.outbox.len() + self.drag_in.chain.len();
        for _ in 0..limit {
            self.drag_retire_visits();
            let DragIn {
                outbox, pending, ..
            } = &mut self.drag_in;
            let sent = outbox
                .pop_front_if(|sent| !waits(pending, sent))
                .or_else(|| {
                    // A held enter can wait for an earlier payload. An already entered ancestor can leave now.
                    let ready = outbox.iter().position(|sent| {
                        sent.release_leave
                            && sent.drop.is_some_and(|id| {
                                pending.iter().any(|p| p.id == id && !p.synchronous)
                            })
                    })?;
                    outbox.remove(ready)
                });
            let Some(sent) = sent else {
                break;
            };
            let live = self.host.kernel().node_by_key(sent.key).map(|n| n.id);
            let enter = sent.kind == EventKind::Dragenter;
            let Some(id) = live.or(sent.retiring.map(|exit| exit.view)) else {
                if enter {
                    self.drag_unentered(sent.key, sent.drop);
                }
                continue;
            };
            // A leave uses the captured box even if an earlier handler hid a still-mounted node.
            let record = sent.record.flatten();
            if !enter {
                let detached = sent.retiring.is_some_and(|exit| self.drag_exit_gone(exit));
                let hears = live.is_some()
                    && self
                        .host
                        .runner()
                        .handlers_of(id)
                        .contains(&EventKind::Dragleave);
                if record.is_some() && (hears || detached) {
                    self.drag_event(id, sent.kind, record, sent.held, detached);
                } else if sent.retiring.is_some() {
                    self.host.runner_mut().discard_drag_visit(id);
                }
                continue;
            }
            let eligible = self.pointer_node(id, &HOVER) == Some(id)
                && self
                    .pointer_record(id, sent.point.0, sent.point.1, -1, 0)
                    .is_some();
            let needs_scope = eligible
                && record.is_some()
                && !self.drag_in.outbox.iter().any(|next| {
                    next.key == sent.key
                        && next.drop == sent.drop
                        && next.kind == EventKind::Dragleave
                });
            let exit = needs_scope
                .then(|| self.capture_exit_scope(id, record))
                .flatten();
            let heard = eligible && self.drag_event(id, sent.kind, record, sent.held, false);
            let active = (heard && sent.drop.is_none())
                .then(|| self.drag_in.chain.iter_mut().find(|m| m.key == sent.key))
                .flatten();
            if let Some(member) = active {
                member.heard = true;
                debug_assert!(member.exit.is_none());
                member.exit = exit;
            } else if let Some(exit) = exit {
                if heard && self.drag_exit_gone(exit) {
                    self.drag_unentered(sent.key, sent.drop);
                    self.drag_event(id, EventKind::Dragleave, exit.record, sent.held, true);
                } else {
                    self.host.runner_mut().discard_drag_visit(exit.view);
                }
            }
            if !heard {
                self.drag_unentered(sent.key, sent.drop);
            }
            // An enter of the drag under way that went out, a held one included, owes the frame's look
            if heard && sent.drop.is_none() {
                self.drag_owes_look();
            }
        }
    }

    /// A frame of the drag (LLP 1094.000 D18): the `dragover` records owed
    /// and the queued enters' and leaves' records are all taken before any
    /// handler runs, then the enters and leaves go out, then each node still
    /// in the chain, still entered and still hearing `dragover` hears its
    /// record when it differs from the last it heard on this visit.
    pub(super) fn drag_look(&mut self) {
        let looked = self.drag_in.look;
        let records = self.drag_overs_owed();
        self.drag_flush();
        // The enters this frame sent were looked at with it
        if looked {
            self.drag_in.look = false;
        }
        self.drag_overs_send(records);
    }

    /// The look's records: each node in the chain that is entered or about
    /// to be, and hears `dragover`, at the latest point, with the host's
    /// answer for it from the saved offer. None unless a look is owed.
    pub(super) fn drag_overs_owed(&mut self) -> Vec<(NodeKey, Over)> {
        if !std::mem::take(&mut self.drag_in.look) || !self.drag_in.over || self.drag_in.paused {
            return Vec::new();
        }
        let (point, held) = (self.drag_in.point, self.drag_in.held);
        let hit = self.drag_hit(point);
        let target = self.drop_target(hit);
        // An Android field keeps a drag that carries no file, unless its own node takes drops (LLP 1094.001 D5)
        let kept = !self.drag_in.offer.files
            && cfg!(target_os = "android")
            && hit.is_some_and(|hit| self.field_keeps_at(hit, point));
        let members: Vec<NodeKey> = self
            .drag_in
            .chain
            .iter()
            .filter(|m| m.entered)
            .map(|m| m.key)
            .collect();
        let mut records = Vec::new();
        for key in members {
            let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
                continue;
            };
            if self.pointer_node(id, &[EventKind::Dragover]) != Some(id) {
                continue;
            }
            let Some(record) = self.pointer_record(id, point.0, point.1, -1, 0) else {
                continue;
            };
            let over = Over {
                offset: (record.offset_x, record.offset_y),
                client: (record.client_x, record.client_y),
                held,
                copy: self.drag_in.offer.copy && target == Some(id) && !kept,
            };
            records.push((key, over));
        }
        records
    }

    /// Each record goes to its node if it is still entered (its enter went
    /// out, and no pending drop holds it), still hears `dragover` and heard
    /// a different one last, each checked as it goes, so an action that
    /// disables an ancestor or replaces a row stops that node's.
    pub(super) fn drag_overs_send(&mut self, records: Vec<(NodeKey, Over)>) {
        for (key, over) in records {
            let queued = self.drag_in.outbox.iter().any(|s| s.key == key);
            let member = self
                .drag_in
                .chain
                .iter()
                .find(|m| m.key == key && m.entered);
            if queued || member.is_none_or(|m| m.over == Some(over)) {
                continue;
            }
            let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
                continue;
            };
            // Checked again as it goes: a node an earlier handler hid has no box now, though its record was taken
            let point = self.drag_in.point;
            if self.pointer_node(id, &[EventKind::Dragover]) != Some(id)
                || self.pointer_record(id, point.0, point.1, -1, 0).is_none()
            {
                continue;
            }
            if let Some(member) = self.drag_in.chain.iter_mut().find(|m| m.key == key) {
                member.over = Some(over);
            }
            let data = DropEvent {
                offset_x: over.offset.0,
                offset_y: over.offset.1,
                client_x: over.client.0,
                client_y: over.client.1,
                held: over.held,
                files: Vec::new(),
                text: String::new(),
                url: String::new(),
                drop_effect: if over.copy {
                    exact_runner::DropEffect::Copy
                } else {
                    exact_runner::DropEffect::None
                },
                types: Vec::new(),
                items: Vec::new(),
            };
            if let Some(error) = self.pointer_dispatch(
                id,
                EventKind::Dragover,
                Event::Dragover(data),
                self.pointer_now(),
            ) {
                self.host.log(error);
            }
        }
    }

    /// Every queued enter and leave not yet measured is measured now: a
    /// release's, before any of its handlers runs, though a drop it is
    /// released behind may hold their delivery.
    pub(super) fn drag_take_records(&mut self, include_waiting: bool) {
        for at in 0..self.drag_in.outbox.len() {
            let sent = &self.drag_in.outbox[at];
            if !include_waiting && waits(&self.drag_in.pending, sent) {
                break;
            }
            if sent.record.is_none() {
                let (key, point, kind, retiring) = (sent.key, sent.point, sent.kind, sent.retiring);
                let view = self.host.kernel().node_by_key(key).map(|n| n.id);
                let record = view
                    .and_then(|id| self.pointer_record(id, point.0, point.1, -1, 0))
                    .map(|r| ((r.offset_x, r.offset_y), (r.client_x, r.client_y)));
                let retiring = retiring.or_else(|| {
                    if record.is_some() && kind == EventKind::Dragleave {
                        view.and_then(|id| self.capture_exit_scope(id, record))
                    } else {
                        None
                    }
                });
                let sent = &mut self.drag_in.outbox[at];
                sent.record = Some(record.or(retiring.and_then(|exit| exit.record)));
                sent.retiring = retiring;
            }
        }
    }

    fn drag_unentered(&mut self, key: NodeKey, drop: Option<u32>) {
        let runner = self.host.runner_mut();
        self.drag_in
            .unentered(key, drop, |view| runner.discard_drag_visit(view));
    }

    fn drag_exit_gone(&self, exit: ExitVisit) -> bool {
        let kernel = self.host.kernel();
        kernel.node(exit.view).is_none() && kernel.node_by_key(exit.root).is_none()
    }

    fn drag_refresh_exit_records(&mut self) {
        let point = self.drag_in.point;
        for index in 0..self.drag_in.chain.len() {
            let Some(mut exit) = self.drag_in.chain[index].exit else {
                continue;
            };
            if let Some(record) = self.pointer_record(exit.view, point.0, point.1, -1, 0) {
                exit.record = Some((
                    (record.offset_x, record.offset_y),
                    (record.client_x, record.client_y),
                ));
                self.drag_in.chain[index].exit = Some(exit);
            }
        }
    }

    /// A handler can retire ancestors that are still in the active chain.
    fn drag_retire_visits(&mut self) {
        let kernel = self.host.kernel();
        let drag = &mut self.drag_in;
        let mut retired = Vec::new();
        let mut discarded = Vec::new();
        drag.chain.retain(|member| {
            let Some(exit) = member.exit.filter(|exit| kernel.node(exit.view).is_none()) else {
                return true;
            };
            if kernel.node_by_key(exit.root).is_none() {
                retired.push(Sent {
                    key: member.key,
                    kind: EventKind::Dragleave,
                    point: drag.point,
                    held: drag.held,
                    drop: None,
                    after: None,
                    record: Some(exit.record),
                    retiring: Some(exit),
                    release_leave: false,
                });
            } else {
                discarded.push(exit.view);
            }
            false
        });
        for leave in retired.into_iter().rev() {
            drag.outbox.push_front(leave);
        }
        for view in discarded {
            self.host.runner_mut().discard_drag_visit(view);
        }
    }

    /// Painted removes exiting pixels immediately. The leave can still use the retiring row's arguments.
    fn capture_exit_scope(&mut self, view: ViewId, record: Record) -> Option<ExitVisit> {
        if !self
            .host
            .runner()
            .handlers_of(view)
            .contains(&EventKind::Dragleave)
        {
            return None;
        }
        let kernel = self.host.kernel();
        let mut at = Some(view);
        for _ in 0..=exact_kernel::MAX_DEPTH {
            let node = at.and_then(|id| kernel.node(id))?;
            if !node.style.rare.exit_animation.0.is_empty() {
                let root = node.key;
                self.host.runner_mut().begin_drag_visit(view);
                return Some(ExitVisit { view, root, record });
            }
            at = node.parent;
        }
        debug_assert!(at.is_none(), "drag visit exceeds the kernel's depth limit");
        None
    }

    /// Send an enter or a leave, which carry no data (LLP 1094.001 D1), to
    /// `id`, its offsets and viewport point as `drag_flush` took them, with
    /// `held`; false when it had no box to take a record from.
    fn drag_event(
        &mut self,
        id: ViewId,
        kind: EventKind,
        record: Option<((f64, f64), (f64, f64))>,
        held: KeyModifiers,
        detached: bool,
    ) -> bool {
        let Some((offset, client)) = record else {
            return false;
        };
        let data = DropEvent {
            offset_x: offset.0,
            offset_y: offset.1,
            client_x: client.0,
            client_y: client.1,
            held,
            files: Vec::new(),
            text: String::new(),
            url: String::new(),
            drop_effect: exact_runner::DropEffect::None,
            types: Vec::new(),
            items: Vec::new(),
        };
        let event = match kind {
            EventKind::Dragenter => Event::Dragenter(data),
            _ => Event::Dragleave(data),
        };
        let now = self.pointer_now();
        let error = if detached {
            debug_assert_eq!(kind, EventKind::Dragleave);
            self.host
                .dispatch_at(id, event, now)
                .or(self.after_commit())
        } else {
            self.pointer_dispatch(id, kind, event, now)
        };
        if let Some(error) = error {
            self.host.log(error);
        }
        true
    }
}
