//! What opens and closes a surface of the top layer: a button's invocation
//! (`commandfor`, `popovertarget`), an action's popover command, `showModal`
//! and `close`, and a long press on a node that names a context menu.
use super::*;

impl<D: DataSource> Presenter<D> {
    /// The button a press at `hit` invokes the top layer through: the
    /// nearest button at or above it, when it names something (a non-empty
    /// `commandfor` or `popovertarget`). With no top layer, `hit` itself where
    /// it is a popover's invoker, which is then refused
    /// ([`Presenter::invoke`]), as it always was.
    pub(crate) fn top_invoker(&self, hit: ViewId) -> Option<ViewId> {
        let kernel = self.host.kernel();
        if !self.has_windows() && !self.neutral_alerts() {
            return crate::navigation::popover_invoker(kernel, hit).then_some(hit);
        }
        let mut at = Some(hit);
        while let Some(id) = at {
            let node = kernel.node(id)?;
            if node.props.bool(PropId::Disabled) == Some(true) {
                return None;
            }
            if shape::is_button(&node) {
                let names = |prop| node.props.str(prop).is_some_and(|name| !name.is_empty());
                return (names(PropId::Commandfor) || names(PropId::Popovertarget)).then_some(id);
            }
            at = node.parent;
        }
        None
    }

    /// A press on `invoker` ([`Presenter::top_invoker`]): its own `press`
    /// runs first, as a click's listeners run before its default action,
    /// then what the surviving button invokes ([`Presenter::follow_invocation`]).
    /// The node pressed, or `None` on a host with no top layer, which
    /// refuses it.
    pub(crate) fn invoke(&mut self, invoker: ViewId, now_ms: f64, pointer: bool) -> Option<ViewId> {
        self.overlay_input(!pointer);
        if !self.has_windows() && !self.neutral_alerts() {
            self.host.log(crate::navigation::POPOVER_UNSUPPORTED);
            return None;
        }
        let key = self.host.kernel().node(invoker)?.key;
        self.defer_role_recovery(|p| {
            if (p.host.runner().handlers_of(invoker)).contains(&EventKind::Press) {
                p.dispatch_press(invoker, now_ms, pointer);
            }
            p.follow_invocation(key, invoker, now_ms);
        });
        Some(invoker)
    }

    /// After a button's `press` has run: what the button `key` holds invokes
    /// then, if it is still that node, enabled and shown (a bar's button is
    /// out of the page and still its route's to press). A popover opens or
    /// closes by its action, a dialog opens modally by `show-modal` and
    /// closes by `close`; a popover command leaves a surface open modally
    /// alone, and `close` one open as a popover.
    pub(crate) fn follow_invocation(&mut self, key: NodeKey, invoker: ViewId, now_ms: f64) {
        if !self.has_windows() && !self.neutral_alerts() {
            return;
        }
        let kernel = self.host.kernel();
        let Some(node) = kernel.node_by_key(key).filter(|node| {
            node.props.bool(PropId::Disabled) != Some(true)
                && node.style.display != exact_kernel::Display::None
                && !self.host.authored_visibility(node.id).1
        }) else {
            return;
        };
        let Some(invocation) = exact_kernel::Invocation::of(kernel, &node) else {
            return;
        };
        let (target, name) = (invocation.target, self.name_of(invocation.target));
        match (invocation.action, self.open_mode(target)) {
            (Action::Show | Action::Toggle, None) => {
                self.present(
                    Some(target),
                    &name,
                    Some(invoker),
                    None,
                    SurfaceOpen::Popover,
                    now_ms,
                );
            }
            (Action::ShowModal, None) => {
                self.present(
                    Some(target),
                    &name,
                    Some(invoker),
                    None,
                    SurfaceOpen::Modal,
                    now_ms,
                );
            }
            (Action::Hide | Action::Toggle, Some(false)) | (Action::Close, Some(true)) => {
                self.close_target(target, now_ms)
            }
            _ => {}
        }
    }

    /// The open shape surface's key, place in the top layer and whether it
    /// is modal, if one is open.
    pub(in crate::presenter) fn shape_surface_meta(&self) -> Option<(NodeKey, u32, bool)> {
        self.top.open.as_ref().map(|o| (o.key, o.order, o.modal))
    }

    /// Whether the page leaves `id` nowhere to show: its parent is hidden
    /// or inert. The shell shows the open surface's subtree, which the page
    /// counts a closed popover, so in it each node up to the surface is read
    /// on its own (a closed popover or an inert node still hides `id`), and
    /// the surface's parent stands for the rest.
    pub(in crate::presenter) fn parent_inert(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let Some(parent) = kernel.node(id).and_then(|n| n.parent) else {
            return false;
        };
        let surface = (self.top.open.as_ref())
            .filter(|o| !o.detached && self.open_holds_key(o.key, parent))
            .map(|o| o.node);
        let Some(surface) = surface else {
            return self.host.route_visibility(parent).1;
        };
        // Climbs one parent a step, so it ends at the surface that holds `parent`.
        let mut at = parent;
        while at != surface {
            if self.host.route_visibility_to(at, &[at]).1 {
                return true;
            }
            let Some(up) = kernel.node(at).and_then(|n| n.parent) else {
                unreachable!("the open surface holds view {parent}");
            };
            at = up;
        }
        (kernel.node(surface).and_then(|n| n.parent))
            .is_some_and(|p| self.host.route_visibility(p).1)
    }

    /// Viewport rectangle of `id` when it is (or lies inside) a row of the
    /// open non-detached shell surface, so a popover anchored with `source=`
    /// to a shell-menu or select-list row places beside that row.
    pub(in crate::presenter) fn surface_row_rect(&self, id: ViewId) -> Option<Rect4> {
        let open = self
            .top
            .open
            .as_ref()
            .filter(|o| !o.detached && o.scale > 0.0)?;
        let kernel = self.host.kernel();
        let target = std::iter::successors(Some(id), |&cur| kernel.node(cur)?.parent)
            .find_map(|cur| open.layout.targets.iter().find(|t| t.node == cur))?;
        let (ox, oy) = self.surface_client((target.rect.0, target.rect.1))?;
        Some((ox, oy, target.rect.2, target.rect.3))
    }

    /// The `id` of the node `key` holds, for what the log says.
    pub(super) fn name_of(&self, key: NodeKey) -> String {
        let node = self.host.kernel().node_by_key(key);
        node.and_then(|node| node.props.str(PropId::Id))
            .unwrap_or_default()
            .to_string()
    }

    /// A node pressed by a contact that kept its own press feedback: the
    /// top layer's invoker where it is one, else its `press`.
    pub(in crate::presenter) fn activate(&mut self, id: ViewId, now_ms: f64) {
        self.activate_with(id, now_ms, true);
    }

    /// `id` activated by a pointer or by a key (Enter, Space, a shortcut):
    /// an invoker's `press` and then what it invokes, else its `press`.
    /// A surface that a key opens on a desktop's overlay is entered
    /// ([`Self::surface_enter`]); whether that was at its first row.
    pub(in crate::presenter) fn activate_with(
        &mut self,
        id: ViewId,
        now_ms: f64,
        pointer: bool,
    ) -> bool {
        self.overlay_input(!pointer);
        let serial = self.top.last;
        if (self.has_windows() || self.neutral_alerts()) && self.top_invoker(id) == Some(id) {
            self.invoke(id, now_ms, pointer);
        } else {
            self.press_then_follow(id, now_ms, pointer);
        }
        !pointer
            && self.top.overlay.enabled
            && self
                .top
                .open
                .as_ref()
                .is_some_and(|open| open.serial != serial && open.focused.is_none())
            && self.surface_enter()
    }

    /// ArrowDown or ArrowUp at `id`, a focused button that opens a closed
    /// menu (`Kernel::role_menu_button`), where a desktop's overlay paints
    /// it: the button is pressed as Enter presses it, which opens the menu at
    /// its `autofocus` row or its first eligible row, and ArrowUp then moves
    /// on from the first to the last, as End would (LLP 1166.000 D4). Its
    /// `key` handlers have heard the key and not prevented it. As on the web,
    /// a modifier or an auto-repeat leaves the key to the page. Whether the
    /// key was taken.
    pub(in crate::presenter) fn menu_button_key(
        &mut self,
        id: ViewId,
        name: &str,
        repeat: bool,
        now_ms: f64,
    ) -> bool {
        let held = self.modifiers();
        if !self.desktop_overlays() || repeat || held.shift || held.ctrl || held.alt || held.meta {
            return false;
        }
        if self.host.kernel().role_menu_button(id, name).is_none() {
            return false;
        }
        // The web runs a handler's commands before the key's default: a
        // `focus(…)` the handlers asked for moves the focus first, and then
        // the button no longer has it.
        if !self.commands.is_empty() {
            self.run_commands_now();
            if self.focus != Some(id) {
                return true;
            }
        }
        let Some((menu, last)) = self.host.kernel().role_menu_button(id, name) else {
            return false;
        };
        if self.open_mode(menu).is_some() {
            return false;
        }
        self.note_press(id);
        let at_first = self.activate_with(id, now_ms, false);
        let kernel = self.host.kernel();
        // Only a menu entered at its first row moves on to its last: an
        // `autofocus` row keeps the focus, and a popover that the press
        // opened in the menu's place is entered as Enter enters it.
        let at_menu = (self.top.open.as_ref())
            .and_then(|open| kernel.node(open.node))
            .is_some_and(|node| node.props.str(PropId::AccessibilityRole) == Some("menu"));
        if last && at_first && at_menu {
            self.surface_edge(true);
        }
        true
    }

    /// `id`'s `press`, then what it invokes if it is a button its handler
    /// gave something to invoke.
    pub(crate) fn press_then_follow(&mut self, id: ViewId, now_ms: f64, pointer: bool) {
        let key = self.host.kernel().node(id).map(|node| node.key);
        self.defer_role_recovery(|p| {
            p.dispatch_press(id, now_ms, pointer);
            if let Some(key) = key {
                p.follow_invocation(key, id, now_ms);
            }
        });
    }

    pub(in crate::presenter) fn popover_command(
        &mut self,
        command: &str,
        args: &[exact_plan::Value],
    ) {
        if !self.has_windows() && !self.neutral_alerts() {
            self.host.log(format!(
                "{command} unsupported: this host has no popover presentation"
            ));
            return;
        }
        let Some(name) = args.first().and_then(exact_plan::Value::as_str) else {
            return;
        };
        let target = self.commanded(command, name).filter(|key| {
            (self.host.kernel().node_by_key(*key))
                .is_some_and(|n| n.props.str(PropId::Popover).is_some())
        });
        let Some(target) = target else {
            self.host
                .log(format!("{command} refused: no popover has that id"));
            return;
        };
        let source_name = args.get(1).and_then(exact_plan::Value::as_str);
        let source = source_name
            .and_then(|name| {
                if let Some(note) = exact_kernel::invocation::duplicate_note(
                    self.host.kernel(),
                    &format!("{command} source"),
                    name,
                ) {
                    self.host.log(note);
                }
                exact_kernel::invocation::source(self.host.kernel(), name)
            })
            .and_then(|key| self.host.kernel().node_by_key(key).map(|n| n.id));
        if source_name.is_some() && source.is_none() {
            self.host
                .log(format!("{command} refused: no source has that id"));
            return;
        }
        match self.open_mode(target) {
            Some(true) => self.host.log(format!(
                "{command} ignored: \"{name}\" is open as a modal dialog, which popover commands leave alone"
            )),
            Some(false) if command == "hidePopover" || command == "togglePopover" => {
                self.close_target(target, self.host.now())
            }
            None if command != "hidePopover" => {
                let now = self.host.now();
                self.present(Some(target), name, source, None, SurfaceOpen::Popover, now);
            }
            _ => {}
        }
    }

    /// `showModal(id)` from an action (LLP 1115 D6): the confirmation whose
    /// `id` that is, with no invoker (`source`: the node whose input ran
    /// the action, where the focus returns).
    pub(in crate::presenter) fn show_modal(
        &mut self,
        args: &[exact_plan::Value],
        source: Option<ViewId>,
    ) {
        let Some(name) = args.first().and_then(exact_plan::Value::as_str) else {
            return self.host.log("showModal requires an element id");
        };
        let target = self.commanded("showModal", name).filter(|key| {
            (self.host.kernel().node_by_key(*key))
                .is_some_and(|n| exact_kernel::invocation::shows_modally(&n))
        });
        let Some(target) = target else {
            return self.host.log(format!(
                "showModal \"{name}\" refused: no dialog or alertdialog popover has that id"
            ));
        };
        if self.open_mode(target).is_some() {
            return self
                .host
                .log(format!("showModal \"{name}\" ignored: it is open"));
        }
        let now = self.host.now();
        self.present(Some(target), name, source, None, SurfaceOpen::Modal, now);
    }

    /// `close(id)` from an action: the open surface, when it is that node
    /// open modally, closes as its cancel closes it (HTML's `close` does
    /// nothing to a dialog shown as a popover).
    pub(in crate::presenter) fn close_modal(&mut self, args: &[exact_plan::Value]) {
        let name = args.first().and_then(exact_plan::Value::as_str);
        let target = name.and_then(|name| self.commanded("close", name));
        if let Some(key) = target.filter(|key| self.open_mode(*key) == Some(true)) {
            let now = self.host.now();
            self.close_target(key, now);
        }
    }

    /// The element an action's `command` names by `id` ([`Self::element`]).
    /// An `id` more than one element carries is said in the journal.
    fn commanded(&mut self, command: &str, name: &str) -> Option<NodeKey> {
        let note = exact_kernel::invocation::duplicate_note(self.host.kernel(), command, name);
        if let Some(note) = note {
            self.host.log(note);
        }
        self.element(name)
    }

    /// A finger held still at (`x`, `y`) for the platform's long-press
    /// time, which the shell measures: the nearest node at or above it that
    /// names a context menu (`contextPopover`) or hears `contextmenu` takes
    /// it. Its `contextmenu` runs first, then its menu opens where the
    /// finger is, and the touch presses nothing when it lifts. A node with
    /// `draggable` nearer the finger, or with no menu at all, takes it
    /// instead for the platform's drag (LLP 1094.000 D7, D8). One with both
    /// opens its menu, and the finger moving on lifts its drag
    /// ([`Self::lift_moved`]). Whether a node took it. Nothing on a host
    /// with no top layer.
    pub fn long_press(&mut self, x: f32, y: f32, now_ms: f64) -> bool {
        self.advance_overdue(now_ms);
        let menu = self.context_menu_at(x, y);
        let source = self.lift_source_at(x, y);
        if self.recognize_arrange_hold(now_ms) {
            return true;
        }
        if let Some(source) = source {
            if menu
                .as_ref()
                .is_none_or(|(id, ..)| self.inside(source, *id))
                && self.drag_out(source, x, y, now_ms, false)
            {
                self.top.long_presses = self.top.long_presses.wrapping_add(1);
                // The platform's own long-click feedback, as the menu's below.
                self.request(Request::Haptic(Haptic::ImpactHeavy));
                return true;
            }
        }
        self.top.lift = source.map(|source| (source, x, y));
        // Capture the record while the contact is still held, before
        // `pointer_cancel` clears `pointer_held` or lets a handler move `id`.
        // Button -1 and buttons 0 match Chromium's touch long-press
        // `contextmenu` (`Button::kNoButton`, no button-down bit).
        let record = menu
            .as_ref()
            .filter(|(_, _, hears)| *hears)
            .and_then(|(id, _, _)| self.pointer_record_or_client(*id, x, y, -1, 0));
        debug_assert!(
            !menu.as_ref().is_some_and(|(_, _, hears)| *hears)
                || !x.is_finite()
                || !y.is_finite()
                || record.is_some()
        );
        self.open_context_menu(menu, x, y, now_ms, record)
    }

    pub(in crate::presenter) fn arrange_hold_at(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<exact_runner::ReorderBinding> {
        let hit = self.hit(x, y)?;
        let super::super::contact::Candidate::Arrange(binding) =
            self.arrange_candidate(self.host.kernel().node(hit)?.key)?
        else {
            return None;
        };
        let handle = self.host.kernel().node_by_key(binding.handle)?.id;
        let menu = self.context_menu_at(x, y);
        let source = self.lift_source_at(x, y);
        (!menu.is_some_and(|(id, ..)| self.inside(id, handle))
            && !source.is_some_and(|id| self.inside(id, handle)))
        .then_some(binding)
    }

    pub(crate) fn recognize_arrange_hold(&mut self, now: f64) -> bool {
        let Some((binding, (x, y))) = self.pending_arrange() else {
            return false;
        };
        if self.arrange_hold_at(x, y) != Some(binding) || !self.lift_arrange(binding, now) {
            return false;
        }
        self.top.long_presses = self.top.long_presses.wrapping_add(1);
        self.request(Request::Haptic(Haptic::ImpactHeavy));
        true
    }

    /// The context menu a long press at (`x`, `y`) found, opened: what a
    /// finger held there opens when no drag takes it, and what an
    /// assistive service's long click opens. A pointer long press supplies
    /// its `PointerEvent` record; an assistive service passes `None` and
    /// dispatches bare `Event::Contextmenu`. Whether there was one.
    pub(in crate::presenter) fn open_context_menu(
        &mut self,
        menu: Option<(ViewId, Option<String>, bool)>,
        x: f32,
        y: f32,
        now_ms: f64,
        record: Option<exact_runner::PointerEvent>,
    ) -> bool {
        let Some((id, names, hears)) = menu else {
            return false;
        };
        debug_assert!(x.is_finite() && y.is_finite());
        self.top.long_presses = self.top.long_presses.wrapping_add(1);
        if let Err(e) = self.pointer_cancel(now_ms) {
            self.host.log(e);
        }
        // The platform's own long-press click.
        self.request(Request::Haptic(Haptic::ImpactHeavy));
        self.defer_role_recovery(|p| {
            if hears {
                let event = record.map_or(Event::Contextmenu, Event::ContextmenuAt);
                let error = p.host.dispatch_at(id, event, now_ms);
                if let Some(e) = error.or(p.after_commit()) {
                    eprintln!("exact: {e}");
                }
            }
            if let Some(name) = names {
                let menu = p.element(&name);
                p.present(
                    menu,
                    &name,
                    Some(id),
                    Some((x, y)),
                    SurfaceOpen::Popover,
                    now_ms,
                );
            }
        });
        true
    }

    /// The node a long press at (`x`, `y`) would give to: its id, the
    /// context menu it names and whether it hears `contextmenu`. The
    /// Android reader asks it with the hit reply, so that a hosted view
    /// under the finger does not start its own long click for a press
    /// exact2 takes.
    pub(in crate::presenter) fn context_menu_at(
        &mut self,
        x: f32,
        y: f32,
    ) -> Option<(ViewId, Option<String>, bool)> {
        if (!self.has_windows() && !self.neutral_alerts()) || self.shape_surface_open() {
            return None;
        }
        let hit = self.hit(x, y)?;
        let (kernel, runner) = (self.host.kernel(), self.host.runner());
        let mut at = Some(hit);
        while let Some(node) = at.and_then(|id| kernel.node(id)) {
            if node.props.bool(PropId::Disabled) == Some(true) {
                break;
            }
            let names = node
                .props
                .str(PropId::ContextPopover)
                .filter(|n| !n.is_empty());
            let hears = runner
                .handlers_of(node.id)
                .contains(&EventKind::Contextmenu);
            if names.is_some() || hears {
                return Some((node.id, names.map(str::to_string), hears));
            }
            at = node.parent;
        }
        None
    }

    /// A popover's inset anchor point from its authored `left` or `top` (LLP 1021 D2).
    pub(in crate::presenter) fn popover_inset_point(
        &self,
        target: Option<NodeKey>,
        modal: bool,
    ) -> Option<(f32, f32)> {
        let node = self.host.kernel().node_by_key(target?)?;
        let style = node.placed_style(exact_kernel::StyleMask::INHERITED);
        (!modal && node.props.str(PropId::Popover).is_some())
            .then(|| area::inset_point(&style, &self.host.kernel().env_of(node.id), self.viewport))
            .flatten()
    }

    /// Whether `id` is a popover placed by a literal block `anchor()` inset
    /// (with no `position-area`), which opens through `alert_present` even when
    /// its children are menu-shaped button rows (LLP 1021 D2, #3150).
    pub(in crate::presenter) fn anchor_popover(&self, id: ViewId) -> bool {
        let k = self.host.kernel();
        k.node(id)
            .is_some_and(|n| exact_kernel::position_try::anchor::card_form(n.style, &k.env_of(id)))
    }

    /// Whether authored insets place an in-page popover at its CSS `viewport_origin`.
    pub(in crate::presenter) fn popover_authored_inset(
        &self,
        target: Option<NodeKey>,
        modal: bool,
    ) -> bool {
        let Some(node) = target.and_then(|key| self.host.kernel().node_by_key(key)) else {
            return false;
        };
        if modal || node.props.str(PropId::Popover).is_none() {
            return false;
        }
        let style = node.placed_style(exact_kernel::StyleMask::INHERITED);
        area::authored_inset_origin(&style, &self.host.kernel().env_of(node.id))
    }

    /// Dispatch `toggle` (`closed` -> `open`, preserving any queued `old_open`)
    /// before reading a popover's shape when it currently has no rows (e.g. rows
    /// guarded by `if open` mounted by its own `toggle` handler), matching HTML
    /// and iOS pull-down menus (#1877), or when its author painted it, where
    /// what the handler leaves decides between a card and a menu. An `auto`
    /// popover first closes any non-modal popover it would replace and delivers
    /// that close toggle, keeping open modal dialogs and confirmations open.
    pub(super) fn eager_open_popover_toggle(
        &mut self,
        target: Option<NodeKey>,
        invoker: Option<ViewId>,
        now_ms: f64,
    ) -> (bool, Option<NodeKey>) {
        let Some(key) = target else {
            return (false, None);
        };
        if self.open_mode(key).is_some() {
            return (false, None);
        }
        let listens = self.host.kernel().node_by_key(key).is_some_and(|n| {
            !n.parent.is_some_and(|p| self.host.route_visibility(p).1)
                && n.props.str(PropId::Popover).is_some()
                && self
                    .host
                    .runner()
                    .handlers_of(n.id)
                    .contains(&EventKind::Toggle)
        });
        if !listens {
            return (false, None);
        }
        let replaces = self.host.kernel().node_by_key(key).is_some_and(|n| {
            exact_kernel::PopoverKind::of(&n) == Some(exact_kernel::PopoverKind::Auto)
                && !self.opens_in_hint_stack(n.id, key, invoker)
        });
        let closes_shell = self
            .top
            .open
            .as_ref()
            .is_some_and(|o| !self.manual_surface() && !o.modal);
        let replaced_restore =
            if replaces && (closes_shell || self.first_replacing_alert(true).is_some()) {
                let restore = self.replace_popover_surface(invoker, now_ms);
                let mark = self.surface_mark();
                self.dispatch_toggles();
                if self.surface_mark() != mark {
                    return (false, restore);
                }
                restore
            } else {
                None
            };
        let Some(id) = self.host.kernel().node_by_key(key).and_then(|n| {
            (!n.parent.is_some_and(|p| self.host.route_visibility(p).1)
                && n.props.str(PropId::Popover).is_some())
            .then_some(n.id)
        }) else {
            return (false, replaced_restore);
        };
        // Preserve any prior queued `old_open` (e.g. hide then show in one turn).
        let old_open = self
            .top
            .toggles
            .iter()
            .position(|(k, _, _)| *k == key)
            .is_some_and(|idx| self.top.toggles.remove(idx).1);
        if let Some(error) = self
            .host
            .dispatch_at(
                id,
                Event::Toggle {
                    old_open,
                    new_open: true,
                },
                now_ms,
            )
            .or(self.after_commit())
        {
            self.host.log(error);
        }
        (true, replaced_restore)
    }

    /// Finish toggle accounting after an eager open toggle: drop duplicate open
    /// toggles only while the target remains open, and otherwise deliver a
    /// `open -> closed` toggle so author state reverts cleanly.
    pub(super) fn settle_eager_toggle(&mut self, key: Option<NodeKey>, opened: bool) {
        let Some(key) = key else {
            return;
        };
        let still_open = opened && self.open_mode(key).is_some();
        if still_open {
            self.top.toggles.retain(|(k, _, new)| !(*k == key && *new));
        } else {
            self.top.toggles.retain(|(k, _, _)| *k != key);
            self.top.toggles.push((key, true, false));
        }
    }

    /// Revalidate a surface target after synchronous cancel/blur handlers in
    /// `open_surface`: returns the fresh `(id, plan)` when still presentable,
    /// otherwise restores focus and resolves the back layer.
    pub(super) fn revalidate_surface(
        &mut self,
        key: NodeKey,
        mode: super::select::SurfaceOpen,
        restore_key: Option<NodeKey>,
        request: Option<u32>,
        mark: (Option<u32>, Option<u32>),
        now_ms: f64,
    ) -> Option<(ViewId, super::Plan)> {
        let modal = mode == super::select::SurfaceOpen::Modal;
        let unchanged = self.surface_mark() == mark;
        let valid = unchanged
            .then(|| {
                let node = self.host.kernel().node_by_key(key)?;
                if mode == super::select::SurfaceOpen::SelectList {
                    if self.top.open.is_some() || !self.select_list_allowed(node.id) {
                        return None;
                    }
                } else if node.parent.is_some_and(|p| self.host.route_visibility(p).1) {
                    return None;
                }
                let plan = self.surface_plan(node.id, mode)?;
                (!(modal && matches!(plan, super::Plan::Menu { .. }))).then_some((node.id, plan))
            })
            .flatten();
        if valid.is_some() {
            return valid;
        }
        let back = restore_key
            .and_then(|k| self.host.kernel().node_by_key(k).map(|n| n.id))
            .filter(|id| self.focusable(*id) && self.focus_refusal(*id).is_none());
        if self.surface_mark() == mark && self.focus.is_none() && back.is_some() {
            if let Some(e) = self.set_focus(back, now_ms) {
                self.host.log(e);
            }
        }
        self.resolve_back_layer(request);
        None
    }

    /// Finish opening a desktop overlay or painted modal through `alert_present`,
    /// preserving any replaced surface's focus target and settling an eager toggle.
    pub(super) fn present_overlay(
        &mut self,
        target: Option<NodeKey>,
        name: &str,
        (source, point): (Option<NodeKey>, Option<(f32, f32)>),
        modal: bool,
        now_ms: f64,
        (toggled, replaced): (bool, Option<NodeKey>),
    ) -> bool {
        let opened = self.alert_present(target, name, source, point, modal, now_ms);
        if let (true, Some(r)) = (opened, replaced) {
            if let Some(a) = self.alerts.iter_mut().find(|a| Some(a.key) == target) {
                a.restore = Some(r);
            }
        }
        if toggled {
            self.settle_eager_toggle(target, opened);
        }
        opened
    }

    /// Finish presenting a shell surface: step remote/desktop alerts, settle or
    /// queue the toggle, and notify surface listeners.
    pub(super) fn finish_surface_open(&mut self, key: NodeKey, toggled: bool) {
        let desktop_alert = self.top.overlay.enabled
            && self
                .top
                .open
                .as_ref()
                .is_some_and(|o| o.kind == super::SurfaceKind::Alert);
        if self.remote() || desktop_alert {
            self.surface_step(false);
        }
        if toggled {
            self.settle_eager_toggle(Some(key), true);
        } else {
            self.queue_toggle(key, true);
        }
        self.surface_changed();
    }

    /// Whether a pick on `row` leaves the open menu open: `keepsMenuPresented`
    /// on the row, else on the menu it is a row of, as UIKit's attribute of
    /// that name. A link row is a row only by its `press`, which takes the
    /// place of following the link, as it does on iOS. Never for a row that
    /// invokes something, nor in a status item's menu, nor on Windows, where
    /// the menu takes WinUI's `MenuFlyout` look and closes at every pick as
    /// it does.
    pub(super) fn keeps_open(&self, row: ViewId) -> bool {
        let Some(open) = self.top.open.as_ref().filter(|open| !open.detached) else {
            return false;
        };
        if cfg!(target_os = "windows") {
            return false;
        }
        let kernel = self.host.kernel();
        let menu = (kernel.node(open.node)).and_then(|m| m.props.bool(PropId::KeepsMenuPresented));
        kernel.node(row).is_some_and(|node| {
            node.props.bool(PropId::KeepsMenuPresented).or(menu) == Some(true)
                && exact_kernel::Invocation::of(kernel, &node).is_none()
        })
    }

    /// How many long presses a node has taken, wrapping.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn long_presses(&self) -> u32 {
        self.top.long_presses
    }
}
