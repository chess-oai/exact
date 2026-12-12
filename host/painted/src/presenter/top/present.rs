//! How a surface of the top layer opens: in the shell's one window, painted
//! in the page, or refused; and where a manual `<select>` waits while
//! another surface holds that window (LLP 1021 D2, LLP 1115.001 D10).
use super::*;
use exact_kernel::PopoverKind;

/// A `<select>` shown in the `manual` state whose window another surface
/// took. HTML leaves it showing, so it opens again when that one closes.
pub(super) struct Aside {
    key: NodeKey,
    invoker: Option<ViewId>,
    point: Option<(f32, f32)>,
    /// Its place in the top layer, which it opens again in.
    order: u32,
}

impl<D: DataSource> Presenter<D> {
    /// Present `target`, the dialog or popover `name` names, as `mode` asks
    /// (a popover by its `popover` state, modally, or as a status item's
    /// menu, the host's own in any state): whether it was. A menu is never
    /// presented modally.
    pub(in crate::presenter) fn present(
        &mut self,
        target: Option<NodeKey>,
        name: &str,
        invoker: Option<ViewId>,
        point: Option<(f32, f32)>,
        mode: SurfaceOpen,
        now_ms: f64,
    ) -> bool {
        debug_assert!(
            mode != SurfaceOpen::SelectList,
            "`present_select` opens a select's list"
        );
        let modal = mode == SurfaceOpen::Modal;
        // Its session's roles (LLP 1121 stage 5): the surface's look resolves them.
        let _roles = self.host.runner().bind_roles();
        // Read before a handler can remove it: a card follows this source.
        let source = invoker.and_then(|id| self.host.kernel().node(id).map(|n| n.key));
        if self.neutral_alerts() {
            return self.alert_present(target, name, source, point, modal, now_ms);
        }
        let mut pop = (target.and_then(|key| self.host.kernel().node_by_key(key)))
            .map(|node| (node.id, node.key, node.parent));
        let popover = mode == SurfaceOpen::Popover;
        let kind = pop
            .and_then(|(_, key, _)| self.popover_kind(key))
            .filter(|_| popover);
        let in_hint =
            popover && pop.is_some_and(|(id, key, _)| self.opens_in_hint_stack(id, key, invoker));
        let manual = kind == Some(PopoverKind::Manual);
        // A select shown in the `hint` or `manual` state is the shell's
        // list while no other surface holds the shell's window and no
        // modal box makes it inert (painted in the page, it is inert there).
        let list = popover
            && kind != Some(PopoverKind::Auto)
            && self.top.open.is_none()
            && pop.is_some_and(|(id, ..)| self.is_select(id) && self.alert_allows(id));
        // A desktop keeps an open manual `<select>`'s surface: a popover
        // opened beside it is painted in the page.
        let keep_manual = popover && self.manual_surface() && self.top.overlay.enabled;
        let mut plan = if keep_manual || (in_hint || manual) && !list {
            None
        } else {
            pop.and_then(|(id, ..)| self.surface_plan(id, mode))
        };
        let id = pop.map(|(id, ..)| id);
        let painted_before = self.painted_surface(id, modal);
        // Its `toggle` handler can mount a menu's rows, paint its surface or,
        // where it is painted, replace its rows with a card's content, so it
        // runs before the shape is read, leaving an open alert or modal dialog
        // open (LLP 1035.001 D11). A menu its author did not paint keeps HTML's
        // toggle, queued after it opens.
        let (toggled, replaced) =
            if popover && !in_hint && !manual && !keep_manual && (plan.is_none() || painted_before)
            {
                self.eager_open_popover_toggle(target, invoker, now_ms)
            } else {
                (false, None)
            };
        if toggled {
            pop = (target.and_then(|key| self.host.kernel().node_by_key(key)))
                .map(|node| (node.id, node.key, node.parent));
            plan = pop.and_then(|(id, ..)| self.surface_plan(id, mode));
        }
        let painted = self.painted_surface(pop.map(|(id, ..)| id), modal);
        let plain_dialog = modal && self.plain_dialog(pop.map(|(id, ..)| id));
        let anchored = popover && pop.is_some_and(|(id, ..)| self.anchor_popover(id));
        // A status item's menu is only ever its own window.
        if plan.is_none()
            && mode != SurfaceOpen::Status
            && (self.top.overlay.enabled
                || ((painted || plain_dialog || in_hint || manual || anchored)
                    && self.has_windows()))
        {
            return self.present_overlay(
                target,
                name,
                (source, point),
                modal,
                now_ms,
                (toggled, replaced),
            );
        }
        let shows =
            |parent: Option<ViewId>| !parent.is_some_and(|p| self.host.route_visibility(p).1);
        let refusal = match (pop, &plan) {
            (None, _) => Some("no live node has that id"),
            (Some((_, _, parent)), _) if !shows(parent) => Some("it is on a route that does not show"),
            (_, Some(Plan::Menu { .. })) if modal => Some("it is a menu, which its invoker opens"),
            (_, None) => Some("this host presents an alert-shaped alertdialog (text, one cancel, at most three buttons), an authored dialog and a menu popover (button rows); this host presents an authored popover only when its author painted its surface (a background colour or image, LLP 1035.001 D11); a chooser and an unpainted popover that is no menu are not built (LLP 1115.001 D10)"),
            _ => None,
        };
        let (Some((id, key, _)), Some(_), None) = (pop, plan, refusal) else {
            let what = if modal { "showModal" } else { "popover" };
            let why = refusal.unwrap_or_default();
            self.host.log(format!("{what} \"{name}\" refused: {why}"));
            if toggled {
                self.settle_eager_toggle(target, false);
            }
            if mode == SurfaceOpen::Status {
                self.top.status = None;
            }
            return false;
        };
        if !self.open_surface((id, key), mode, (invoker, point), replaced, None, now_ms) {
            if toggled {
                self.settle_eager_toggle(Some(key), false);
            }
            return false;
        }
        self.finish_surface_open(key, toggled);
        true
    }

    /// Open `id`/`key` in the shell's window: closes the surface there (a
    /// manual select's waits aside), clears pointer/focus, revalidates after
    /// blur handlers, then measures and places the surface. A select that
    /// was waiting aside keeps waiting; if nothing opens, it comes back.
    /// `order`: the place in the top layer a select coming back from aside
    /// keeps; a new opening takes its serial's.
    pub(super) fn open_surface(
        &mut self,
        (id, key): (ViewId, NodeKey),
        mode: SurfaceOpen,
        (invoker, point): (Option<ViewId>, Option<(f32, f32)>),
        replaced: Option<NodeKey>,
        order: Option<u32>,
        now_ms: f64,
    ) -> bool {
        // Held while this opens: a surface closed on the way does not bring it back.
        let waiting = self.top.aside.take();
        let at = (invoker, point);
        let opened = self.open_surface_now((id, key), mode, at, replaced, order, now_ms);
        if waiting.is_some() {
            debug_assert!(
                self.top.aside.is_none(),
                "one manual select waits at a time"
            );
            self.top.aside = waiting;
        }
        if !opened {
            self.restore_aside(now_ms);
        }
        opened
    }

    fn open_surface_now(
        &mut self,
        (id, key): (ViewId, NodeKey),
        mode: SurfaceOpen,
        (invoker, point): (Option<ViewId>, Option<(f32, f32)>),
        replaced: Option<NodeKey>,
        order: Option<u32>,
        now_ms: f64,
    ) -> bool {
        let modal = mode == SurfaceOpen::Modal;
        let status = mode == SurfaceOpen::Status;
        // Closing a status menu already open clears `top.status`; this
        // one's is put back once that has closed.
        let menu = self.top.status.take().filter(|_| status);
        debug_assert_eq!(
            status,
            menu.is_some(),
            "a status menu opens with its `top.status`"
        );
        let popover = (mode == SurfaceOpen::Popover)
            .then(|| self.popover_kind(key))
            .flatten();
        let manual = popover == Some(PopoverKind::Manual);
        debug_assert!(
            order.is_none() || manual,
            "only a manual select coming back from aside keeps its place"
        );
        let request = (!manual).then(|| self.request_back_layer(5)).flatten();
        let hint_ancestor = (popover == Some(PopoverKind::Hint))
            .then(|| self.popover_ancestor(PopoverKind::Hint, id, invoker));
        let hint_owner = hint_ancestor.and_then(|a| self.hint_owner_for(a, id, invoker));
        let restore_key = if manual {
            None
        } else if let Some(ancestor) = hint_ancestor {
            // A select shown as a hint closes only the hints that are not its ancestors.
            self.alert_close_stack_after(ancestor, PopoverKind::Hint, now_ms);
            (self.focus.or(invoker)).and_then(|id| self.host.kernel().node(id).map(|n| n.key))
        } else {
            self.replace_for_open(id, key, mode, invoker, now_ms)
                .or(replaced)
        };
        if self.top.open.as_ref().is_some_and(|o| o.key != key) && self.manual_surface() {
            self.set_aside(now_ms);
        } else if self.top.open.is_some() {
            self.close_shape_surface(now_ms, false);
        }
        debug_assert!(self.top.open.is_none() && self.top.status.is_none());
        self.top.status = menu;
        let mark = self.surface_mark();
        self.report_top_layer();
        if let Err(e) = self.pointer_cancel(now_ms) {
            self.host.log(e);
        }
        if !self.is_select(id) {
            if let Some(e) = self.set_focus(None, now_ms) {
                self.host.log(e);
            }
        }
        let Some((id, plan)) =
            self.revalidate_surface(key, mode, restore_key, request, mark, now_ms)
        else {
            self.top.status = None;
            return false;
        };
        let restore = restore_key.and_then(|k| self.host.kernel().node_by_key(k).map(|n| n.id));
        let serial = request.unwrap_or_else(|| self.next_surface_serial());
        debug_assert!(order.is_none_or(|order| order < serial));
        let inputs = self.surface_inputs(id);
        let layout = self.measure_surface(&plan, id, &inputs);
        if layout.non_uniform_radius {
            self.host.log("menu border-radius: Android PopupWindow honors only one uniform circular radius; keeping 4 dp");
        }
        self.top.open = Some(Open {
            serial,
            order: order.unwrap_or(serial),
            revision: 0,
            measured: 0,
            key,
            node: id,
            modal,
            select_list: mode == SurfaceOpen::SelectList,
            popover,
            hint_owner,
            kind: match plan {
                Plan::Alert { .. } => SurfaceKind::Alert,
                Plan::Menu { .. } => SurfaceKind::Menu,
            },
            invoker,
            point,
            restore,
            plan,
            inputs,
            anchor: (0.0, 0.0, 0.0, 0.0),
            layout,
            frame: [0; 4],
            scale: self.brush.scale,
            origin: 0,
            pressed: None,
            ripple: None,
            rippled: None,
            drag: None,
            focused: None,
            hovered: None,
            epoch: self.host.kernel().epoch(),
            palette: self.colors.revision(),
            placement: area::History::default(),
            detached: status,
        });
        self.resolve_back_layer(request);
        let anchor = self.surface_anchor();
        if let Some(open) = self.top.open.as_mut() {
            open.anchor = anchor;
        }
        self.place_surface();
        true
    }

    /// Take the open manual select's window for another surface, leaving
    /// it showing: no `toggle` fires, and the hints anchored in its list go.
    fn set_aside(&mut self, now_ms: f64) {
        debug_assert!(self.manual_surface() && self.top.aside.is_none());
        let Some(open) = self.top.open.take() else {
            return;
        };
        self.alert_close_hints_of(open.key, 0, now_ms);
        self.update_hosted_back();
        self.report_top_layer();
        self.top.aside = Some(Aside {
            key: open.key,
            invoker: open.invoker,
            point: open.point,
            order: open.order,
        });
        self.surface_changed();
    }

    /// The node of the manual select waiting aside while it may still show:
    /// it is live, in the `manual` state, and on a route that shows.
    fn aside_node(&self, aside: &Aside) -> Option<ViewId> {
        (self.host.kernel().node_by_key(aside.key))
            .filter(|n| PopoverKind::of(n) == Some(PopoverKind::Manual))
            .filter(|n| !n.parent.is_some_and(|p| self.host.route_visibility(p).1))
            .map(|n| n.id)
    }

    /// After a commit: the manual select waiting aside is hidden as soon as
    /// its node goes or it leaves the `manual` state (HTML's popover
    /// attribute change steps), and its `toggle` says so.
    pub(super) fn sync_aside(&mut self) {
        let Some(aside) = self.top.aside.as_ref() else {
            return;
        };
        if self.aside_node(aside).is_none() {
            let key = aside.key;
            self.top.aside = None;
            self.queue_surface_closed(key, false);
        }
    }

    /// Open the manual select waiting aside again, once no surface holds
    /// the shell's window. One that may no longer show is hidden.
    pub(super) fn restore_aside(&mut self, now_ms: f64) {
        if self.top.open.is_some() {
            return;
        }
        let Some(aside) = self.top.aside.take() else {
            return;
        };
        let node = self.aside_node(&aside);
        let shown = node.is_some_and(|id| {
            let (at, order) = ((aside.invoker, aside.point), Some(aside.order));
            self.open_surface(
                (id, aside.key),
                SurfaceOpen::Popover,
                at,
                None,
                order,
                now_ms,
            )
        });
        if !shown {
            self.queue_surface_closed(aside.key, false);
        }
        self.surface_changed();
    }

    /// Whether `target` is the manual select waiting aside: still showing.
    pub(super) fn aside_is(&self, target: NodeKey) -> bool {
        self.top.aside.as_ref().is_some_and(|a| a.key == target)
    }

    /// `hidePopover` on the manual select waiting aside: it will not come back.
    pub(super) fn close_aside(&mut self, target: NodeKey) -> bool {
        if !self.aside_is(target) {
            return false;
        }
        self.top.aside = None;
        self.queue_surface_closed(target, false);
        true
    }

    /// Close any previous non-manual surface and carry its original focus return target.
    /// Open `popover="manual"` surfaces stay open (HTML popover rules; #2311).
    pub(in crate::presenter) fn replace_surface(
        &mut self,
        invoker: Option<ViewId>,
        now: f64,
    ) -> Option<NodeKey> {
        self.replace_surface_inner(invoker, false, now)
    }

    /// Close prior non-manual popovers and menus while keeping open modal
    /// dialogs and modal confirmations open (HTML top-layer rules; #3179).
    pub(in crate::presenter) fn replace_popover_surface(
        &mut self,
        invoker: Option<ViewId>,
        now: f64,
    ) -> Option<NodeKey> {
        self.replace_surface_inner(invoker, true, now)
    }

    fn replace_surface_inner(
        &mut self,
        invoker: Option<ViewId>,
        keep_modal: bool,
        now: f64,
    ) -> Option<NodeKey> {
        let key = |id| self.host.kernel().node(id).map(|n| n.key);
        let closes_shell = self
            .top
            .open
            .as_ref()
            .is_some_and(|o| !self.manual_surface() && !(keep_modal && o.modal));
        let restore = if closes_shell {
            let open = self.top.open.as_ref().unwrap();
            match self.select_holder_to_replace(open.node) {
                Some(holder) if !(keep_modal && holder.modal) => holder.restore,
                _ => open.restore.and_then(key),
            }
        } else if let Some(open) = self.first_replacing_alert(keep_modal) {
            open.restore
        } else {
            self.focus.or(invoker).and_then(key)
        };
        let select_list = self.top.open.as_ref().is_some_and(|o| o.select_list);
        if closes_shell {
            self.close_shape_surface(now, !select_list);
        }
        if self.menu.is_some() {
            self.close_painted_menu();
        }
        if keep_modal {
            self.alert_close_non_modal_popovers(now);
        } else {
            self.alert_close_non_manual(now);
        }
        restore
    }
}
