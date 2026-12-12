//! The events beyond press and change (LLP 1005 §3), as the web and Apple
//! hosts dispatch them: `focus` and `blur` as the focus moves from node to
//! node, `keycapture`, `key` and `keyup` by the web's name at the focused node with the
//! physical key (`code`) and auto-repeat (#140), `submit` for Enter in a
//! single-line input, and `hover` in and out as the pointer crosses nodes.
use super::*;

#[derive(Copy, Clone, PartialEq, Eq)]
pub(super) enum FocusService {
    None,
    Sync,
    After,
}

impl<D: DataSource> Presenter<D> {
    /// A carrier's memory-pressure notification releases idle painter targets.
    pub fn memory_warning(&mut self) {
        self.brush.trim(self.host.runner().page().hidden);
        self.images.trim_app_files(true);
    }

    /// A desktop window's activation preserves the focused allocation for
    /// its return. Explicit focus changes while inactive take precedence.
    pub fn set_window_active(&mut self, active: bool) {
        if self.requests.packages.window_inactive.replace(!active) == !active {
            return;
        }
        if !active {
            self.dirty |= self.host.cancel_presses();
            let hidden = self.host.runner().page().hidden;
            self.brush.trim(hidden);
            self.images.trim_app_files(hidden);
            self.window_focus = self
                .focus
                .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
            self.held = 0;
            self.shortcut_keys.clear();
            self.blur();
            return;
        }
        let Some(key) = self.window_focus.take().filter(|_| self.focus.is_none()) else {
            return;
        };
        let Some(id) = self
            .host
            .kernel()
            .node_by_key(key)
            .map(|n| n.id)
            .filter(|&id| self.focusable(id) && self.focus_refusal(id).is_none())
        else {
            return;
        };
        if let Some(error) = self.set_focus(Some(id), self.host.now()) {
            self.host.log(error);
        }
    }

    /// The reader reports preferred content sizes in dp, once per frame and binding.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_module_sizes(&mut self, json: &str) -> bool {
        type Row = (ViewId, u32, u32, u64, Option<(f32, f32)>);
        let Ok(rows) = serde_json::from_str::<Vec<Row>>(json) else {
            return false;
        };
        let kernel = self.host.kernel();
        let mut changed = Vec::new();
        for (id, index, generation, session, size) in rows {
            let key = exact_kernel::NodeKey { index, generation };
            if session == self.brush.native_session
                && kernel
                    .node(id)
                    .is_some_and(|n| n.key == key && n.node_type == NodeType::NativeView)
                && size.is_none_or(|(w, h)| w.is_finite() && h.is_finite() && w > 0. && h > 0.)
                && kernel.arena().intrinsic(index) != size
            {
                changed.push((id, size));
            }
        }
        if changed.is_empty() {
            return false;
        }
        if let Some(error) = self.host.set_intrinsics(changed) {
            self.host.log(error);
        }
        self.dirty = true;
        true
    }

    /// A native module may only answer for the session and allocation its painted view represents.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_module_event(
        &mut self,
        id: ViewId,
        key: exact_kernel::NodeKey,
        session: u64,
        kind: &str,
        payload: String,
        now_ms: f64,
    ) -> bool {
        self.advance_overdue(now_ms);
        let valid = session == self.brush.native_session
            && self
                .host
                .kernel()
                .node(id)
                .is_some_and(|node| node.node_type == NodeType::NativeView && node.key == key);
        if !valid {
            return false;
        }
        let Some(kind) = EventKind::from_name(kind) else {
            return false;
        };
        // A control can be hidden or disabled after the reader bound its callback.
        let interactive = matches!(
            kind,
            EventKind::Press
                | EventKind::Change
                | EventKind::Input
                | EventKind::Focus
                | EventKind::Submit
                | EventKind::Key
        );
        let eligible = self.host.retained_action_eligible(key) && self.host.paints(id);
        if (interactive || (kind == EventKind::Hover && payload == "true")) && !eligible
            || (kind == EventKind::Hover && payload == "true" && self.top_inert(id))
        {
            return false;
        }
        let dismissed =
            interactive && !self.top_inert(id) && self.dismiss_popovers_for(Some(id), now_ms);
        if matches!(kind, EventKind::Focus | EventKind::Blur) {
            let next = match kind {
                EventKind::Focus if self.focus_refusal(id).is_none() => Some(id),
                EventKind::Blur => {
                    let waiting = self.host.flights.focus == Some(key);
                    if waiting {
                        self.host.flights.focus = None;
                        self.host.flights.focus_prevent_scroll = false;
                    }
                    if self.focus != Some(id) {
                        return waiting;
                    }
                    None
                }
                _ => return dismissed,
            };
            if let Some(error) = self.set_focus(next, now_ms) {
                eprintln!("exact: native module: {error}");
            }
            self.queue_collections();
            return true;
        }
        if !self.host.runner().handlers_of(id).contains(&kind) {
            return dismissed;
        }
        let event = match kind {
            EventKind::Press => Event::Press,
            EventKind::Change => Event::Change(payload.into()),
            EventKind::Input => Event::Input(payload.into()),
            EventKind::Hover => Event::Hover(payload == "true"),
            EventKind::Key => {
                let Some(key) = exact_runner::KeyboardEvent::parse(&payload) else {
                    return dismissed;
                };
                Event::Key(key)
            }
            EventKind::Submit => Event::Submit,
            EventKind::Load => Event::Load(None),
            EventKind::Message => Event::Message(payload),
            _ => return false,
        };
        if let Some(error) = self.host.dispatch_at(id, event, now_ms) {
            eprintln!("exact: native module: {error}");
        }
        if let Some(error) = self.after_commit() {
            eprintln!("exact: native module: {error}");
        }
        true
    }

    /// A document finished in the iframe for this session and allocation.
    pub(crate) fn reader_frame_loaded(
        &mut self,
        id: ViewId,
        key: exact_kernel::NodeKey,
        session: u64,
    ) -> bool {
        if session != self.brush.native_session
            || !self
                .host
                .kernel()
                .node(id)
                .is_some_and(|node| node.node_type == NodeType::WebView && node.key == key)
            || !self
                .host
                .runner()
                .handlers_of(id)
                .contains(&EventKind::Load)
        {
            return false;
        }
        let dispatched = self.host.dispatch_now(id, Event::Load(None));
        let committed = self.after_commit();
        if let Some(error) = dispatched.or(committed) {
            self.host.log(error);
        }
        true
    }

    /// An unpartitioned iframe's `window.postMessage` string, for this
    /// session and allocation (LLP 1020 §11; LLP 1156.008.001 B1).
    pub(crate) fn reader_frame_message(
        &mut self,
        id: ViewId,
        key: exact_kernel::NodeKey,
        session: u64,
        text: &str,
    ) -> bool {
        if session != self.brush.native_session
            || !self.host.kernel().node(id).is_some_and(|node| {
                node.node_type == NodeType::WebView
                    && node.key == key
                    && node.props.str(PropId::Partition).is_none()
            })
            || !self
                .host
                .runner()
                .handlers_of(id)
                .contains(&EventKind::Message)
        {
            return false;
        }
        let dispatched = self.host.dispatch_now(id, Event::Message(text.to_owned()));
        let committed = self.after_commit();
        if let Some(error) = dispatched.or(committed) {
            self.host.log(error);
        }
        true
    }

    /// A record of the iframe for this session and allocation (LLP 1020.002 D2).
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn reader_frame_event(
        &mut self,
        id: ViewId,
        key: exact_kernel::NodeKey,
        session: u64,
        event: &str,
        record: &str,
    ) -> bool {
        if session != self.brush.native_session
            || !(self.host.kernel().node(id))
                .is_some_and(|node| node.node_type == NodeType::WebView && node.key == key)
        {
            return false;
        }
        self.frame_event(id, event, record);
        true
    }

    /// A restart with carried state (a dev reload, a delivered update)
    /// replaces the tree. Focus follows the focused node's place in the
    /// runner's tree — its index among its siblings at each level, and its
    /// type — and the restarted tree autofocuses nothing; a node mounted
    /// later still may.
    pub(super) fn focus_place(&self) -> Option<(Vec<usize>, NodeType)> {
        let (kernel, roots) = (self.host.kernel(), self.host.runner().roots());
        let node_type = kernel.node(self.focus?)?.node_type;
        let (mut path, mut at) = (Vec::new(), self.focus?);
        loop {
            let parent = kernel.node(at)?.parent;
            let siblings = parent.map_or(Some(roots.clone()), |p| {
                kernel.node(p).map(|n| n.children())
            })?;
            path.push(siblings.iter().position(|&id| id == at)?);
            let Some(parent) = parent else { break };
            at = parent;
        }
        path.reverse();
        Some((path, node_type))
    }
    pub(super) fn restore_focus(&mut self, kept: Option<(Vec<usize>, NodeType)>) {
        let kernel = self.host.kernel();
        let rows = kernel.rows(None).unwrap_or_default();
        self.autofocus_processed = rows.iter().map(|r| r.id).collect();
        self.route_focus = Default::default();
        let target = kept.and_then(|(path, node_type)| {
            let (mut ids, mut id) = (self.host.runner().roots(), None);
            for index in path {
                let at = *ids.get(index)?;
                ids = kernel.node(at)?.children();
                id = Some(at);
            }
            id.filter(|&id| kernel.node(id).is_some_and(|n| n.node_type == node_type))
        });
        // The old ids no longer name their nodes. The same-place restore
        // keeps the current ring, subject to the platform's input modality.
        let ring = !self.brush.pointer_modality
            || (!self.brush.winui_focus
                && !self.brush.touch_mode
                && self.focus.is_some_and(|id| self.brush.ringless != Some(id)));
        self.focus = target.filter(|&id| self.focusable(id) && !self.host.route_visibility(id).1);
        self.brush.ringless = if !ring {
            self.focus.and_then(|id| self.unringed(id))
        } else {
            None
        };
        self.focus_state.moves = self.focus_state.moves.wrapping_add(1);
        self.focus_state.pending = None;
        self.focus_state.out = self
            .focus
            .map(|id| self.host.runner().focus_bubble(id, None, false))
            .unwrap_or_default();
        self.watch_focus(self.focus);
        self.sync_autofocus();
    }

    /// A removed (or route-hidden) focused node still sends `focusout` to
    /// its ancestors that remain mounted, on the path snapshotted before
    /// the commit removed it. True when a handler ran: that handler's commit
    /// has then been serviced. When an actual removal drops a `roles`-table
    /// member, returns its commit-boundary recovery for `service_commit` to
    /// run or defer (LLP 1166.000 D6).
    pub(crate) fn clear_removed_focus(
        &mut self,
    ) -> (bool, Option<String>, Option<tabs::PendingRecovery>) {
        let Some(id) = self.focus else {
            return (false, None, None);
        };
        // A control a commit disabled or hid via CSS loses the focus (except a
        // disabled control under a TV remote, where there is nowhere else for
        // it until an arrow moves it; remote_tests.rs), unless its route hid it
        // too, in which case the route's path below keeps it to restore
        // (`route_focus.inert`). A hidden `portal` mover blurs the same way
        // (LLP 1013.002 D5).
        if (self.focus_fixup(id) && !self.host.route_visibility(id).1) || self.in_hidden_mover(id) {
            let (sent, error) = self.blur_disabled_focus(id);
            return (sent, error, None);
        }
        if self.host.kernel().node(id).is_some() && !self.host.route_visibility(id).1 {
            self.focus_state.out = self.host.runner().focus_bubble(id, None, false);
            self.watch_focus(Some(id));
            return (false, None, None);
        }
        // A TV remote's focus on a bar's target: its node is inert under the
        // route the bar lifted it from, and keeps the focus (LLP 1115.001.003 D4).
        if self.host.kernel().node(id).is_some() && self.remote() && self.bar_node(id) {
            self.focus_state.out = self.host.runner().focus_bubble(id, None, false);
            self.watch_focus(None);
            return (false, None, None);
        }
        // Gone, or inert under its route (`arrive.rs` keeps which).
        let gone = self.host.kernel().node(id).is_none();
        let removed = gone
            .then(|| self.host.runner_mut().kernel_mut().take_removed_focus())
            .flatten();
        self.release_focus();
        let moves = self.focus_state.moves;
        let saved_batches = removed
            .is_some()
            .then(|| self.focus_state.record_batches.replace(Vec::new()));
        let (mut error, mut sent, now) = (None, false, self.host.now());
        for (at, event) in std::mem::take(&mut self.focus_state.out) {
            if self.host.kernel().node(at).is_some() {
                error = error.or(self.host.dispatch_at(at, event, now));
                sent = true;
                if self.take_focus_commands() {
                    break;
                }
            }
        }
        // Finish the outgoing path before a replacement can autofocus.
        // Inside service_commit: no recursive collection refinement.
        if sent {
            error = error.or(self.sync_commit());
        }
        let recorded = saved_batches.map(|prev| self.end_record_batches(prev, true));
        let pending = removed.map(|(recovery, removed_id, batch)| {
            let mut batches = recorded.unwrap_or_default();
            tabs::push_unique(&mut batches, batch);
            tabs::PendingRecovery {
                recovery,
                removed_id,
                moves,
                batch,
                batches,
                open_scope: self.focus_state.defer_recovery > 0,
                next_turn: false,
            }
        });
        (sent, error, pending)
    }

    /// Whether `id` loses focus under HTML's focus fixup: hidden via CSS
    /// (`visibility: hidden`/`collapse`, or `display: none` on itself or an
    /// ancestor), or a disabled HTML form control (a button, an input, a
    /// select; not a link, box, or progress — and kept on a TV remote until an
    /// arrow leaves it).
    pub(crate) fn focus_fixup(&self, id: ViewId) -> bool {
        self.host.focus_lost(id, self.remote(), &self.alert_roots())
    }

    /// Between one press's events (a checkbox's click, input and change), a
    /// focused control the last one disabled or hid loses the focus before the
    /// next runs, as the web's fixup runs at once; `clear_removed_focus` after
    /// the commit is otherwise where it does.
    pub(crate) fn blur_disabled_now(&mut self) -> Option<String> {
        let id = self.focus?;
        if !self.focus_fixup(id) || self.host.route_visibility(id).1 {
            return None;
        }
        self.blur_disabled_focus(id).1
    }

    /// A focused control that a commit disabled loses the focus as a blur
    /// does (`set_focus`: a typed field commits, then its `blur` and the
    /// bubbling `focusout`, staged and serviced), as the web's focus fixup
    /// drops it. It does not get the focus back when enabled again.
    fn blur_disabled_focus(&mut self, id: ViewId) -> (bool, Option<String>) {
        self.disabled_blur.push(id);
        let now = self.host.now();
        // Every event first, then one servicing, as a removed focus's path.
        let (sent, mut error) =
            self.move_focus_serviced(None, now, FocusService::None, None, true, false);
        if sent {
            error = error.or(self.sync_commit());
        }
        (sent, error)
    }

    // Keep this event's flags out of commits that can dispatch another focus
    // event. Other commands retain their order and wake the host as usual.
    fn take_focus_commands(&mut self) -> bool {
        let commands = self.host.take_commands();
        let had = !commands.is_empty();
        let stopped = commands.iter().any(|c| c.name == "stopPropagation");
        let host: Vec<_> = commands.into_iter().filter(Self::is_host_command).collect();
        if !host.is_empty() {
            self.queue_commit_commands(host);
        } else if had {
            self.executor.notify();
        }
        stopped
    }

    /// CSS cursor at the current painted hit. Hosts choose the system cursor;
    /// `auto` leaves their existing control/default behavior intact.
    pub fn cursor_at(&mut self, x: f32, y: f32) -> exact_kernel::Cursor {
        #[cfg(target_os = "linux")]
        if let Some(cursor) = self.web_cursor_at(x, y) {
            return cursor;
        }
        match self.hit_cursor(x, y, PaintHit::Published) {
            Some((_, Some(c))) => c,
            Some((id, None)) => match self.host.kernel().node(id) {
                Some(n) => n.computed_style(exact_kernel::StyleMask::INHERITED).cursor,
                None => exact_kernel::Cursor::Auto,
            },
            None => exact_kernel::Cursor::Auto,
        }
    }

    /// `blur()` drops the focus; `blur(id)` only when that node holds it.
    /// A node a `focus()` waits to focus once it lands (`flights.focus`)
    /// holds it, as on the web, where the `focus()` has already moved it
    /// there: a blur that applies drops the wait too.
    pub(crate) fn blur_command(&mut self, args: &[exact_plan::Value]) {
        let kernel = self.host.kernel();
        let holder = match self.host.flights.focus {
            Some(key) => kernel.node_by_key(key),
            None => self.focus.and_then(|id| kernel.node(id)),
        };
        let applies = args
            .first()
            .and_then(exact_plan::Value::as_str)
            .is_none_or(|name| holder.is_some_and(|n| n.props.str(PropId::Id) == Some(name)));
        if applies {
            let waiting = self.host.navigation.arriving.is_some()
                || self.route_focus.pending.is_some()
                || self.host.has_flights();
            self.host.flights.focus = None;
            self.host.flights.focus_prevent_scroll = false;
            self.route_focus.pending = None;
            self.route_focus.arrived = None;
            if waiting {
                self.route_focus.blurred = true;
            }
            self.blur();
        }
    }

    /// Focus uses the current tree, without requiring a painted box. Region
    /// pictures and window-backed surfaces have separate input boundaries.
    pub(crate) fn focus_refusal(&self, id: ViewId) -> Option<&'static str> {
        if self.shape_surface_open()
            && !self.select_list_surface_of(id)
            && (self.modal_surface_open() || !self.hint_holds(id))
        {
            return Some("page under surface is inert");
        }
        if !self.alert_allows(id) {
            return Some("page under the open surface is inert");
        }
        let kernel = self.host.kernel();
        let shown = self.alert_roots();
        let (hidden, inert, arriving) = self.host.route_visibility_parts(id, &shown);
        if hidden || inert {
            return Some("not rendered");
        }
        let region = self.host.content_region();
        let content = region.map(|r| r.binding().content);
        if self.brush.region_blocks_action(id) {
            return Some("content region is not live");
        }
        // The successful presentation owns this boundary, including across a
        // failed replacement or a picture awaiting display acknowledgement.
        let skipped_pending = region
            .filter(|r| matches!(self.brush.published_region(r), Ok(Some(_))))
            .map(|r| r.binding().pending);
        if !self.host.paints(id) {
            return Some("not rendered");
        }
        if kernel
            .node(id)
            .is_some_and(|n| n.node_type.is_svg_element())
        {
            if let Some(reason) = self.svg_focus_refusal(id) {
                return Some(reason);
            }
        }
        // Paint starts at an open alert's root, independently of its page
        // ancestors. Every inherited eligibility check ends there too.
        let mut at = kernel.node(id);
        while let Some(node) = at {
            if node.style.display == exact_kernel::Display::None
                || matches!(
                    self.brush.placements.get(&node.id),
                    Some(crate::placement::Placement::Hidden)
                )
                || Some(node.key) == skipped_pending
            {
                return Some("not rendered");
            }
            if Some(node.key) == content {
                // Pending content and newly inserted descendants have no
                // retained-picture ID; current publications also replay.
                return Some("content region is not live");
            }
            if shown.contains(&node.id) {
                break;
            }
            if node.props.str(PropId::SemanticTag) == Some("dialog")
                || node.props.str(PropId::Popover).is_some()
            {
                return Some("not rendered");
            }
            at = node.parent.and_then(|parent| kernel.node(parent));
        }
        // An arriving route's or flight's content takes no focus until it lands.
        if arriving {
            return Some(crate::navigation::ARRIVING);
        }
        if self.host.flying(id) {
            return Some(crate::host::flights::IN_FLIGHT);
        }
        None
    }

    /// `focus(id)` selects a surface row or a live, eligible page node.
    /// A refusal goes to the journal, as it does on the web host.
    pub(crate) fn focus_command(&mut self, args: &[exact_plan::Value]) -> Option<ViewId> {
        // Bare `focus()` is the window's (LLP 1133.025 §8): the headless and
        // DRM hosts bring none forward (LLP 1133.005 D10).
        if args.is_empty() {
            match &self.window_focuser {
                Some(focus) => focus(),
                None => self
                    .host
                    .log("focus window: unsupported: this host brings no window forward"),
            }
            return None;
        }
        let Some(name) = args.first().and_then(exact_plan::Value::as_str) else {
            eprintln!("exact: focus requires an element id");
            return None;
        };
        let prevent_scroll = match args.get(1) {
            None => false,
            Some(v) if args.len() == 2 => match v.as_bool() {
                Some(flag) => flag,
                None => {
                    eprintln!("exact: focus preventScroll requires a boolean");
                    return None;
                }
            },
            Some(_) => {
                eprintln!("exact: focus takes an element id and optional preventScroll boolean");
                return None;
            }
        };
        let kernel = self.host.kernel();
        let found = kernel
            .rows(None)
            .unwrap_or_default()
            .into_iter()
            .map(|row| row.id)
            .find(|&id| {
                kernel
                    .node(id)
                    .is_some_and(|n| n.props.str(PropId::Id) == Some(name))
            });
        let reason = match found {
            None => "no live node with that id",
            Some(id) if self.surface_focus(id, !prevent_scroll) => return Some(id),
            Some(id) if !self.focusable(id) => "not focusable",
            Some(id) => {
                if let Some(reason) = self.focus_refusal(id) {
                    // A flying or arriving node is focused when it lands (`focus_landed`).
                    if reason == crate::host::flights::IN_FLIGHT
                        || reason == crate::navigation::ARRIVING
                    {
                        self.host.flights.focus = self.host.kernel().node(id).map(|n| n.key);
                        self.host.flights.focus_prevent_scroll = prevent_scroll;
                        self.route_focus.blurred = false;
                        return None;
                    }
                    self.host.log(format!("focus \"{name}\" refused: {reason}"));
                    return None;
                }
                if let Some(e) = self.focus_node(id, !prevent_scroll) {
                    eprintln!("exact: {e}");
                }
                return (self.focus == Some(id)).then_some(id);
            }
        };
        self.host.log(format!("focus \"{name}\" refused: {reason}"));
        None
    }

    pub(super) fn focus_node(&mut self, id: ViewId, reveal: bool) -> Option<String> {
        let before = self.focus;
        let error = self
            .move_focus_serviced(
                Some(id),
                self.host.now(),
                FocusService::After,
                None,
                true,
                !reveal,
            )
            .1;
        if reveal && self.focus == Some(id) && before != Some(id) {
            if self.display.allows(self.host.kernel(), id) {
                self.keep_in_view(id, reveal::Cause::FocusMove);
            } else {
                self.focus_reveal = self.host.kernel().node(id).map(|n| n.key);
            }
        }
        error
    }

    /// `id` as the focus no ring marks, unless it is a text field, which
    /// matches `:focus-visible` however it was focused, as in Chrome. In
    /// Android's touch mode a text field too shows no ring (LLP 1115.001 D7.6).
    pub(crate) fn unringed(&self, id: ViewId) -> Option<ViewId> {
        let field =
            (self.host.kernel().node(id)).is_some_and(|n| n.node_type == NodeType::TextInput);
        (!field || self.brush.touch_mode).then_some(id)
    }

    /// A script focus follows input modality. Chrome also carries a visible
    /// ring from an unchanged non-text focus; a field's always-visible focus
    /// does not turn pointer input into keyboard input.
    pub(crate) fn focus_shows_ring(&self) -> bool {
        !self.brush.pointer_modality
            || (!self.brush.winui_focus
                && !self.brush.touch_mode
                && self.focus.is_some_and(|id| {
                    self.unringed(id).is_some() && self.brush.ringless != Some(id)
                }))
    }

    /// Move the focus in DOM order, with both bubbling paths fixed before an
    /// action on either path can change the tree.
    pub(crate) fn set_focus(&mut self, next: Option<ViewId>, now_ms: f64) -> Option<String> {
        self.move_focus_serviced(next, now_ms, FocusService::After, None, true, false)
            .1
    }

    pub(crate) fn set_focus_ring(
        &mut self,
        next: Option<ViewId>,
        now_ms: f64,
        ring: bool,
    ) -> Option<String> {
        self.move_focus_serviced(next, now_ms, FocusService::After, Some(ring), true, false)
            .1
    }

    /// Pointer focus onto a painted field defers caret reveal until `press_field`
    /// places the caret at the clicked point, so a horizontally scrolled field
    /// does not jump to its previous caret before hit-testing.
    pub(crate) fn set_focus_press(
        &mut self,
        next: Option<ViewId>,
        now_ms: f64,
        reveal: bool,
    ) -> Option<String> {
        self.move_focus_serviced(
            next,
            now_ms,
            FocusService::After,
            Some(false),
            reveal,
            false,
        )
        .1
    }

    /// [`Self::set_focus`]; `FocusService::None` leaves its handlers' commits to
    /// the caller (inside `service_commit`: one `sync_commit` after the last
    /// event, so no autofocus or route arrival runs between a blur and its
    /// focusout), while `FocusService::Sync` services each event with
    /// `sync_commit` without recursing through collection refinement.
    pub(super) fn move_focus_serviced(
        &mut self,
        next: Option<ViewId>,
        now_ms: f64,
        service: FocusService,
        ring: Option<bool>,
        reveal: bool,
        prevent_scroll: bool,
    ) -> (bool, Option<String>) {
        if service == FocusService::After {
            self.advance_overdue(now_ms);
            if next.is_some_and(|id| self.host.kernel().node(id).is_none()) {
                return (false, None);
            }
        }
        if next.is_some_and(|id| !self.alert_allows(id)) {
            return (
                false,
                Some("focus refused: page under the open surface is inert".into()),
            );
        }
        // Every way to the focus ends here: a flight's content takes none.
        if next.is_some_and(|id| self.host.flying(id)) {
            let refused = format!("focus refused: {}", crate::host::flights::IN_FLIGHT);
            return (false, Some(refused));
        }
        // An explicit focus move or blur supersedes a `focus()` or route arrival
        // waiting to land; a blur during an arrival or flight suppresses landing
        // autofocus until that transition settles.
        if next.is_some() {
            self.host.flights.focus = None;
            self.host.flights.focus_prevent_scroll = false;
            self.route_focus.pending = None;
            self.route_focus.blurred = false;
        } else if service == FocusService::After {
            let waiting = self.host.navigation.arriving.is_some()
                || self.route_focus.pending.is_some()
                || self.host.has_flights();
            self.host.flights.focus = None;
            self.host.flights.focus_prevent_scroll = false;
            self.route_focus.pending = None;
            self.route_focus.arrived = None;
            if waiting {
                self.route_focus.blurred = true;
            }
        }
        let previous = self.focus;
        if previous != next {
            self.route_focus.arrived = None;
        }
        if previous == next {
            if next.is_none() {
                self.focus_state.moves = self.focus_state.moves.wrapping_add(1);
                self.focus_state.pending = None;
            } else {
                debug_assert!(self.focus_state.pending.is_none());
            }
            return (false, None);
        }
        self.focus_state.moves = self.focus_state.moves.wrapping_add(1);
        self.focus_state.pending = None;
        if next.is_some() {
            self.focus_start = None;
        }
        self.brush.ringless = if ring.unwrap_or_else(|| self.focus_shows_ring()) {
            None
        } else {
            next.and_then(|id| self.unringed(id))
        };
        let out = previous
            .map(|id| self.host.runner().focus_bubble(id, next, false))
            .unwrap_or_default();
        let incoming = next
            .map(|id| self.host.runner().focus_bubble(id, previous, true))
            .unwrap_or_default();
        if let Some(rec) = self.focus_state.record_batches.as_mut() {
            rec.clear();
        }
        self.focus = next;
        self.focus_reveal = None;
        self.focus_prevented_scroll = if prevent_scroll { next } else { None };
        if reveal {
            self.field_reveal = true;
        }
        if next.is_some() {
            self.pads_follow_focus();
        }
        self.focus_state.out = next
            .map(|id| self.host.runner().focus_bubble(id, None, false))
            .unwrap_or_default();
        self.watch_focus(next);
        self.dirty = true;
        let run_events = |p: &mut Self| {
            let (mut dispatched, mut error) = match previous {
                Some(id) => p.ime_leave(id, now_ms, service != FocusService::None),
                None => (false, None),
            };
            // A typed field commits as it loses the focus, before its `blur`.
            if let Some(result) = previous.and_then(|id| p.commit_text(id, now_ms)) {
                error = error.or(result);
                dispatched = true;
            }
            let mut events = Vec::new();
            if let Some(id) =
                previous.filter(|&id| p.host.runner().handlers_of(id).contains(&EventKind::Blur))
            {
                events.push((id, Event::Blur));
            }
            events.extend(out);
            if let Some(id) =
                next.filter(|&id| p.host.runner().handlers_of(id).contains(&EventKind::Focus))
            {
                events.push((id, Event::Focus));
            }
            events.extend(incoming);
            let mut stage = 0;
            let mut stopped = false;
            let mut detached = None;
            for (id, event) in events.iter().cloned() {
                let next_stage = match event {
                    Event::Focusout { .. } => 1,
                    Event::Focus => 2,
                    Event::Focusin { .. } => 3,
                    _ => 0,
                };
                if next_stage != stage {
                    stage = next_stage;
                    stopped = false;
                }
                if stopped {
                    continue;
                }
                let live = p.host.kernel().node(id).is_some();
                let eligible = if stage == 1 {
                    detached
                        .as_ref()
                        .map_or(live, |path: &Vec<ViewId>| path.contains(&id))
                } else {
                    live
                };
                if eligible {
                    let related = if stage == 1 { next } else { previous };
                    let event = p.host.runner().focus_heard(id, event, related);
                    error = error.or(p.host.dispatch_at(id, event, now_ms));
                    if stage == 0 && previous.is_some_and(|id| p.host.kernel().node(id).is_none()) {
                        detached = Some(
                            events
                                .iter()
                                .filter(|(_, event)| matches!(event, Event::Focusout { .. }))
                                .take_while(|(id, _)| p.host.kernel().node(*id).is_none())
                                .map(|(id, _)| *id)
                                .collect(),
                        );
                    }
                    dispatched = true;
                    let stop = p.take_focus_commands();
                    match service {
                        FocusService::After => error = error.or(p.after_commit()),
                        FocusService::Sync => error = error.or(p.sync_commit()),
                        FocusService::None => {}
                    }
                    stopped = stop && (stage == 1 || stage == 3);
                }
            }
            if dispatched {
                match service {
                    FocusService::After => error = error.or(p.after_commit()),
                    FocusService::Sync => error = error.or(p.sync_commit()),
                    FocusService::None => {}
                }
            }
            (dispatched, error)
        };
        if service != FocusService::None {
            self.defer_role_recovery(run_events)
        } else {
            run_events(self)
        }
    }

    /// A modifier key went down or up, by its code (`ShiftLeft`…): what
    /// the next key's event says is held.
    pub fn hold_modifier(&mut self, code: &str, down: bool) {
        let bit = match code {
            "ShiftLeft" => 1,
            "ShiftRight" => 2,
            "ControlLeft" => 4,
            "ControlRight" => 8,
            "AltLeft" => 16,
            "AltRight" => 32,
            "MetaLeft" => 64,
            "MetaRight" => 128,
            _ => return,
        };
        if down {
            self.held |= bit;
        } else {
            self.held &= !bit;
        }
    }

    /// Run `pointer` with `modifiers` held, as the seat that sent a pointer
    /// event held them when it sent it, then give the keyboard back its own:
    /// a host whose pointer and keys reach it on separate queues (Linux's
    /// Wayland window) keeps each event's modifiers in that event's order.
    pub fn with_pointer_modifiers<R>(
        &mut self,
        modifiers: exact_runner::KeyModifiers,
        pointer: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let keyboard = self.held;
        self.held = u8::from(modifiers.shift)
            | u8::from(modifiers.ctrl) << 2
            | u8::from(modifiers.alt) << 4
            | u8::from(modifiers.meta) << 6;
        let result = pointer(self);
        self.held = keyboard;
        result
    }

    /// The modifiers held, as a `key` event carries them.
    pub fn modifiers(&self) -> exact_runner::KeyModifiers {
        exact_runner::KeyModifiers {
            shift: self.held & 3 != 0,
            ctrl: self.held & 12 != 0,
            alt: self.held & 48 != 0,
            meta: self.held & 192 != 0,
        }
    }

    /// A key at the focused node, or at the session's first root when
    /// nothing is focused (the DOM's `window` listeners hear a key whose
    /// target is `<body>`), by the web's name, with its physical key
    /// (`code`, "" when unknown) and whether it is an auto-repeat: every
    /// `keycapture` hears a keydown outermost first, then each `key` handler
    /// (`kind`; `keyup` for a release, #140) at or above it hears it,
    /// innermost first as the keydown bubbles — the path fixed
    /// before the first runs; one that called `stopPropagation()` is the
    /// last. True when one called `preventDefault()`: the caller skips the
    /// key's default action (docs/contract-grammar.md#events).
    pub(crate) fn key_event(
        &mut self,
        kind: EventKind,
        name: &str,
        code: &str,
        repeat: bool,
        now_ms: f64,
    ) -> (Option<String>, bool) {
        let target = self
            .focus
            .or_else(|| self.alert_root().filter(|_| self.alert_inert()))
            .or_else(|| self.host.roots().first().copied());
        self.key_event_at(target, kind, name, code, repeat, now_ms)
    }

    /// [`Self::key_event`] at `target` rather than the focus.
    pub(crate) fn key_event_at(
        &mut self,
        target: Option<ViewId>,
        kind: EventKind,
        name: &str,
        code: &str,
        repeat: bool,
        now_ms: f64,
    ) -> (Option<String>, bool) {
        let mut path = Vec::new();
        let mut at = target.and_then(|id| self.handler_target(id, kind));
        while let Some(id) = at {
            path.push(id);
            at = (self.host.runner().declared_parent(id))
                .or_else(|| self.host.kernel().node(id).and_then(|n| n.parent))
                .and_then(|p| self.handler_target(p, kind));
        }
        let mut capture = Vec::new();
        if kind == EventKind::Key {
            let mut at = target.and_then(|id| self.handler_target(id, EventKind::Keycapture));
            while let Some(id) = at {
                capture.push(id);
                at = (self.host.runner().declared_parent(id))
                    .or_else(|| self.host.kernel().node(id).and_then(|n| n.parent))
                    .and_then(|p| self.handler_target(p, EventKind::Keycapture));
            }
            capture.reverse();
        }
        self.defer_role_recovery(|p| {
            let (mut error, mut prevented) = (None, false);
            for (id, phase) in capture
                .into_iter()
                .map(|id| (id, EventKind::Keycapture))
                .chain(path.into_iter().map(|id| (id, kind)))
            {
                let key = exact_runner::KeyboardEvent {
                    key: name.to_owned(),
                    code: code.to_owned(),
                    repeat: repeat && kind == EventKind::Key,
                    // No input method composes text here (LLP 1005).
                    is_composing: false,
                    held: p.modifiers(),
                };
                let event = if phase == EventKind::Keycapture {
                    Event::Keycapture(key)
                } else if phase == EventKind::Keyup {
                    Event::Keyup(key)
                } else {
                    Event::Key(key)
                };
                let from = p.commands.len();
                error = error.or(p.host.dispatch_at(id, event, now_ms).or(p.after_commit()));
                prevented |= p.prevented_since(from);
                // `stopPropagation()`: no ancestor hears it (files diary F8).
                let queued = p.commands.len();
                p.commands.retain(|c| c.name != "stopPropagation");
                if p.commands.len() != queued {
                    break;
                }
            }
            (error, prevented)
        })
    }

    /// A key's release at the focus (or the root): its `keyup` handlers (#140), by the
    /// name its keydown had (`Space` is " "). A release has no default here.
    pub(crate) fn key_up(&mut self, key: &str, code: &str, now_ms: f64) {
        self.advance_before_key(now_ms);
        let name = match key {
            "Space" => " ",
            "NumpadEnter" => "Enter",
            name => name,
        };
        let mark = self.hatch_key_mark();
        if let Some(e) = self
            .key_event(EventKind::Keyup, name, code, false, now_ms)
            .0
        {
            eprintln!("exact: {e}");
        }
        self.hatch_key(mark, name, code, false, false);
    }

    /// Enter in a single-line input: the web's implicit submission, at the
    /// input's own `submit` handler.
    pub(crate) fn submit_event(&mut self, input: ViewId, now_ms: f64) -> Option<String> {
        self.advance_overdue(now_ms);
        if !self
            .host
            .runner()
            .handlers_of(input)
            .contains(&EventKind::Submit)
        {
            return None;
        }
        self.host
            .dispatch_at(input, Event::Submit, now_ms)
            .or(self.after_commit())
    }

    /// The pointer at a point (or gone): `hover` out of every node with a
    /// handler it left and into every one it entered, outermost first, each
    /// on its own — the web's `mouseleave`/`mouseenter`.
    pub(crate) fn hover_at(&mut self, at: Option<(f32, f32)>, now_ms: f64) -> Option<String> {
        self.advance_overdue(now_ms);
        self.hover_point = at;
        self.lowered_svg_hover_at = at.map(|_| self.svg_hit_time_s());
        let hit = at.and_then(|(x, y)| self.hit(x, y));
        self.refresh_scrollbar_hover();
        self.hover_node_within(hit, None, now_ms)
    }

    /// Update hovered nodes, `:hover` looks, and `hover` handlers for `hit`
    /// (stopping after `stop` when hovering inside a separate surface or bar).
    pub(super) fn hover_node_within(
        &mut self,
        hit: Option<ViewId>,
        stop: Option<ViewId>,
        now_ms: f64,
    ) -> Option<String> {
        let mut under = Vec::new();
        // Its `:hover` looks follow the same point, a resting one's too (LLP 1121 D8).
        self.refresh_looks(Some(hit));
        let mut node = hit;
        while let Some(id) = node {
            if self
                .host
                .runner()
                .handlers_of(id)
                .contains(&EventKind::Hover)
            {
                under.push(id);
            }
            if stop == Some(id) {
                break;
            }
            node = self.host.kernel().node(id).and_then(|n| n.parent);
        }
        let left: Vec<_> = self
            .hovered
            .iter()
            .copied()
            .filter(|id| !under.contains(id))
            .collect();
        let entered: Vec<_> = under
            .iter()
            .rev()
            .copied()
            .filter(|id| !self.hovered.contains(id))
            .collect();
        if left.is_empty() && entered.is_empty() {
            return None;
        }
        self.hovered = under;
        self.defer_role_recovery(|p| {
            let mut error = None;
            for (id, over) in left
                .into_iter()
                .map(|id| (id, false))
                .chain(entered.into_iter().map(|id| (id, true)))
            {
                if p.host.kernel().node(id).is_some() {
                    error = error.or(p.host.dispatch_at(id, Event::Hover(over), now_ms));
                    // A focused control a hover disabled loses the focus before the next.
                    error = error.or(p.blur_disabled_now());
                }
            }
            error.or(p.after_commit())
        })
    }

    /// After a painted frame: what the layout, a scroll or the tree moved
    /// under a resting pointer is hovered, as a browser's hover follows
    /// layout and scrolling without a move (a synthetic mouse move's
    /// boundary events; #139). Only a pointer that has moved (a display's
    /// boot-time cursor hovers nothing), and no hover event while a button
    /// or a contact is down. The `:hover` looks (LLP 1121 D8) and the wash
    /// of the control under the point follow it all the same, as a move's
    /// do. Never inside `frame()`: its pixels and witness are the tree it
    /// painted.
    pub fn follow_pointer(&mut self) {
        let Some(at) = self.hover_point else { return };
        if !self.held_down() {
            if let Some(error) = self.hover_at(Some(at), self.host.now()) {
                self.host.log(error);
            }
        }
        self.refresh_feedback();
    }

    /// Where a mouse or a pen above the screen rests over the view, as last
    /// moved or followed; `None` once it left, or under a finger.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn hover_point(&self) -> Option<(f32, f32)> {
        self.hover_point
    }

    /// Whether a button or a contact is down, which then owns the pointer:
    /// one the presenter routed; one a sheet's scrim or header button took
    /// before routing, which makes no contact (`stage_down`); and a touch
    /// the shell says is down on its view, whoever it gave the touch to (a
    /// scroll, a field, a hosted view; [`Presenter::set_touching`]).
    pub(crate) fn held_down(&self) -> bool {
        self.contact.is_some()
            || self.pointer_held.is_some()
            || self.pointer_buttons != 0
            || self.pressed & super::pointer::POINTER_BUTTONS != 0
            || self.touching
    }

    /// A mouse with no button down, or a pen above the screen, which the
    /// shell hears apart from its contacts (Android's hover events), moved
    /// to (`x`, `y`) or left the view (`None`): it hovers, and its moves are
    /// heard as a desktop mouse's are, with its own `pointerType`. While a
    /// contact or a button is down the pointer is that contact's: a move
    /// changes nothing, and a leave only ends the hover, so the contact's
    /// lift finds nothing to hover again.
    pub fn pointer_hover(
        &mut self,
        kind: PointerKind,
        at: Option<(f32, f32)>,
        now_ms: f64,
    ) -> Result<(), String> {
        debug_assert_ne!(kind, PointerKind::Touch, "a finger hovers nothing");
        let held = self.held_down();
        if !held {
            self.pointer_kind = kind;
            self.pointers.pen_above = kind == PointerKind::Pen && at.is_some();
        }
        let Some((x, y)) = at else {
            let error = self.hover_at(None, now_ms);
            self.refresh_feedback();
            debug_assert!(self.hover_point.is_none());
            return error.map_or(Ok(()), Err);
        };
        if held {
            return Ok(());
        }
        debug_assert!(!self.direct());
        self.pointer_move(x, y, now_ms).map(drop)
    }

    /// The pointer [`Presenter::pointer_hover`] moved rests at (`x`, `y`)
    /// of the page as it is placed now: the page moved under it in the
    /// window, or a contact that held the pointer let go. It hovers what is
    /// there with the boundary events a browser sends when a page moves
    /// under a resting pointer, and no move ([`Presenter::follow_pointer`]).
    /// While a button or a contact is down the pointer is that contact's,
    /// and only its `:hover` look follows the page.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn pointer_rest(&mut self, kind: PointerKind, (x, y): (f32, f32)) {
        debug_assert_ne!(kind, PointerKind::Touch, "a finger hovers nothing");
        debug_assert!(x.is_finite() && y.is_finite());
        if !self.held_down() {
            self.pointer_kind = kind;
            self.pointers.pen_above = kind == PointerKind::Pen;
            self.hover_point = Some((x, y));
        }
        self.follow_pointer();
    }

    /// The agent's hover (`tap … hover`, LLP 1012): the pointer to the node's
    /// projected center, as a mouse moved there — never a press.
    pub fn hover(&mut self, id: ViewId) -> Result<String, String> {
        self.hover_target(id, None)
    }

    /// The agent's hover at an optional point in the target's local coordinates.
    pub fn hover_target(&mut self, id: ViewId, at: Option<(f32, f32)>) -> Result<String, String> {
        let (x, y) = self.pointer_target(id, at)?;
        self.set_pointer(Some((x, y)));
        self.set_pointer_kind(PointerKind::Mouse);
        if let Some(error) = self.hover_at(Some((x, y)), self.host.now()) {
            return Err(error);
        }
        self.refresh_feedback();
        Ok(format!(
            "{{\"tapped\":{id},\"hover\":true,\"delivery\":\"recognized\"}}"
        ))
    }

    pub(crate) fn mouse_request(
        &mut self,
        id: Option<ViewId>,
        request: &serde_json::Value,
    ) -> Result<String, String> {
        let mouse = request["mouse"].as_bool() == Some(true);
        if mouse
            && [
                "contextmenu",
                "dblclick",
                "phase",
                "wheel",
                "hover",
                "pinch",
                "history",
                "into",
                "resize",
            ]
            .iter()
            .any(|name| request.get(name).is_some())
        {
            return Err("mouse cannot be combined with another input mode".into());
        }
        let at = match request.get("at") {
            None => None,
            Some(value) => match value.as_array().map(Vec::as_slice) {
                Some([x, y]) => match (x.as_f64(), y.as_f64()) {
                    (Some(x), Some(y)) if (x as f32).is_finite() && (y as f32).is_finite() => {
                        Some((x as f32, y as f32))
                    }
                    _ => return Err("mouse/contextmenu at needs two finite numbers".into()),
                },
                _ => return Err("mouse/contextmenu at needs two finite numbers".into()),
            },
        };
        let id = id.ok_or("mouse/contextmenu needs an id")?;
        if mouse {
            self.mouse_click(id, at, false)
        } else {
            self.contextmenu(id, at)
        }
    }

    /// The host's context-menu gesture: a recognized long press on Android,
    /// a secondary mouse click on the desktop (LLP 1115.001 D10, LLP 1021 §5.1).
    pub(crate) fn contextmenu(
        &mut self,
        id: ViewId,
        at: Option<(f32, f32)>,
    ) -> Result<String, String> {
        // Android's reader makes separate surface windows; desktop shells
        // overlay the page. The gesture follows the shell, whether the node
        // names a menu or only handles `contextmenu`.
        if self.separate_surface_windows() {
            let (x, y) = self.pointer_target(id, at)?;
            let now = self.host.now();
            return match self.long_press(x, y, now) {
                true => Ok(format!("{{\"tapped\":{id},\"contextmenu\":true}}")),
                false => Err(format!("view {id} opened no context menu")),
            };
        }
        // A desktop shell without menu presentation keeps the popover
        // refusal, including a click on a child of the invoker.
        let names_popover = {
            let kernel = self.host.kernel();
            let mut at = kernel.node(id);
            while at.is_some_and(|node| node.props.str(PropId::ContextPopover).is_none()) {
                at = at
                    .and_then(|node| node.parent)
                    .and_then(|parent| kernel.node(parent));
            }
            at.is_some()
        };
        self.mouse_click(id, at, true).map_err(|refusal| {
            if names_popover && refusal.contains("canvas") {
                self.host.log(crate::navigation::POPOVER_UNSUPPORTED);
                crate::navigation::POPOVER_UNSUPPORTED.into()
            } else {
                refusal
            }
        })
    }

    /// An explicit mouse click, including on hosts whose ordinary tap uses touch.
    pub(crate) fn mouse_click(
        &mut self,
        id: ViewId,
        at: Option<(f32, f32)>,
        secondary: bool,
    ) -> Result<String, String> {
        let kind = if secondary { "contextmenu" } else { "mouse" };
        if self.contact_position().is_some() {
            return Err(format!("{kind} requires the held contact to be released"));
        }
        let (x, y) = self.pointer_target(id, at)?;
        let canvas = self.hover_canvas(x, y);
        if (canvas.is_none() || canvas != self.input_surface(id))
            && !(secondary && self.desktop_overlays())
        {
            return Err(format!("view {id} does not carry canvas {kind} input"));
        }
        let now = self.host.now();
        self.with_pointer(PointerKind::Mouse, |p| -> Result<(), String> {
            p.set_pointer(Some((x, y)));
            p.pointer_move(x, y, now)?;
            if secondary {
                p.pointer_aux(2, true, x, y, now);
                p.pointer_aux(2, false, x, y, now);
                if p.desktop_overlays() {
                    p.agent_contextmenu_at((x, y))?;
                }
            } else {
                // The click lifts whatever its down did, so no press is left held.
                let down = p.pointer_down(x, y, now);
                let up = p.pointer_up(x, y, now);
                down?;
                up?;
            }
            Ok(())
        })?;
        Ok(format!(
            "{{\"tapped\":{id},\"{kind}\":true,\"at\":[{},{}],\"delivery\":\"presenter\"}}",
            num(r2(x)),
            num(r2(y))
        ))
    }

    pub(super) fn pointer_target(
        &mut self,
        id: ViewId,
        at: Option<(f32, f32)>,
    ) -> Result<(f32, f32), String> {
        self.boxes();
        if self.host.route_visibility(id).1 || self.placement_hidden(id) {
            return Err(format!("view {id} is hidden or inert"));
        }
        let b = self
            .box_of(id)
            .ok_or_else(|| format!("no view {id} on screen"))?;
        let svg_overflow = self
            .host
            .kernel()
            .node(id)
            .is_some_and(|n| super::svg_hit::svg_overflows(&n));
        let (x, y) = match at {
            Some((x, y))
                if x.is_finite()
                    && y.is_finite()
                    && (svg_overflow || (x >= 0. && y >= 0. && x < b.rect.2 && y < b.rect.3)) =>
            {
                (b.rect.0 + x, b.rect.1 + y)
            }
            Some(_) => {
                return Err(format!(
                    "view {id}: mouse/contextmenu at must be a finite point inside its box"
                ))
            }
            None => {
                let inline_frags = self.inline_fragment_boxes(id);
                self.default_target_point(id, &b, &inline_frags, PaintHit::Published, None)
            }
        };
        if x < 0. || y < 0. || x >= self.viewport.0 || y >= self.viewport.1 {
            return Err(format!("view {id}: pointer point is outside the viewport"));
        }
        let mut hit = self.hit(x, y);
        while hit.is_some() && hit != Some(id) {
            hit = hit.and_then(|n| self.host.kernel().node(n).and_then(|n| n.parent));
        }
        if hit != Some(id) {
            return Err(format!(
                "view {id} is covered or not hit at the requested point"
            ));
        }
        Ok((x, y))
    }
}

/// Whether `id` is hidden by CSS `visibility` (inherited) or by
/// `display: none` on itself or an ancestor, stopping at an open alert's root.

#[cfg(test)]
#[path = "focus_disabled_tests.rs"]
mod focus_disabled_tests;
#[cfg(test)]
#[path = "focus_rendered_tests.rs"]
mod focus_rendered_tests;
#[cfg(test)]
#[path = "portal_tests.rs"]
mod portal_tests;
