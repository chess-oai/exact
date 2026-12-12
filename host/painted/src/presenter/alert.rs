//! Authored desktop top-layer boxes, laid out and painted as ordinary subtrees.
//! Alerts keep their title prefix; dialogs add a scrim; popovers anchor to an invoker.
use super::*;
use exact_kernel::{position_try::anchor, BlockAxis, HostBlock, NodeKey, PopoverKind};
use std::collections::BTreeSet;

#[path = "alert_anchor.rs"]
mod anchor_probe;
mod hint;
pub(in crate::presenter) use hint::PopoverDown;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Alert,
    Dialog,
    Popover,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Dialog => "dialog",
            Self::Popover => "popover",
        }
    }
}
pub(super) struct Open {
    kind: Kind,
    pub(super) modal: bool,
    invoker: Option<NodeKey>,
    anchor: Option<Rect4>,
    reading_anchor: bool,
    point: Option<(f32, f32)>,
    pub(super) serial: u32,
    pub(super) key: NodeKey,
    pub(super) restore: Option<NodeKey>,
    /// Whether the invoker is a programmatic `source` (it invokes nothing
    /// that targets this box), which stays exempt from light dismiss.
    by_source: bool,
    /// Popover stack on open (`Auto`, `Hint`, or `None`) and owning auto/menu key.
    stack: Option<PopoverKind>,
    hint_owner: Option<NodeKey>,
    /// The top-layer box's untransformed placement in viewport points.
    placed: Option<[f64; 4]>,
    title: Option<(String, Rect4)>,
    measured: Option<Inputs>,
    placement: top::area::History,
    /// Remembered `flip-block` side for a block-`anchor()` card (LLP 1021 D2).
    anchor_flip: Option<bool>,
}
#[derive(PartialEq)]
struct Inputs {
    epoch: u64,
    env: exact_kernel::Env,
    frame: exact_kernel::Frame,
    viewport: (f32, f32),
    root_font: f32,
    scale: f32,
    fonts: usize,
    dark: bool,
    direction: exact_kernel::Direction,
    scroll: (f32, f32),
    anchor: Option<Rect4>,
    source: Option<Rect4>,
    stack: Option<PopoverKind>,
}
impl<D: DataSource> Presenter<D> {
    fn invoker_id(&self, open: &Open) -> Option<ViewId> {
        open.invoker
            .and_then(|key| self.host.kernel().node_by_key(key).map(|n| n.id))
    }

    fn alert_anchor_scroll(&self, invoker: ViewId) -> (f32, f32) {
        let k = self.host.kernel();
        let mut at = k.node(invoker);
        let mut scroll = (0., 0.);
        while let Some(n) = at {
            if k.host_block(n.id).is_some() {
                return scroll;
            }
            at = n.parent.and_then(|id| k.node(id));
            if let Some(parent) = at {
                let offset = self.scroll_of(parent.id);
                scroll.0 += offset.0;
                scroll.1 += offset.1;
            }
        }
        (scroll.0 + self.page.0, scroll.1 + self.page.1)
    }

    fn alert_scroll(&self, id: ViewId) -> (f32, f32) {
        self.host
            .kernel()
            .node(id)
            .filter(|node| {
                let (x, y) = crate::paint::effective_overflow(node);
                x != exact_kernel::Overflow::Visible || y != exact_kernel::Overflow::Visible
            })
            .map_or((0., 0.), |_| self.scroll_of(id))
    }

    pub(crate) fn neutral_alerts(&self) -> bool {
        crate::paint::look::neutral() && !self.has_windows() && !self.has_bars()
    }
    pub(super) fn alert_roots(&self) -> Vec<ViewId> {
        let k = self.host.kernel();
        self.alerts
            .iter()
            .filter_map(|a| k.node_by_key(a.key).map(|n| n.id))
            .collect()
    }
    pub(super) fn is_alert_root(&self, id: ViewId) -> bool {
        let k = self.host.kernel();
        self.alerts
            .iter()
            .any(|a| k.node_by_key(a.key).is_some_and(|n| n.id == id))
    }
    pub(super) fn active_alert(&self) -> Option<&Open> {
        self.alerts
            .iter()
            .rev()
            .find(|a| a.modal)
            .or_else(|| self.dismissible_alert())
            .or_else(|| self.alerts.last())
    }
    fn is_dismissible(&self, open: &Open) -> bool {
        self.host.kernel().node_by_key(open.key).is_some() && !self.manual_popover(open)
    }
    pub(super) fn dismissible_alert(&self) -> Option<&Open> {
        self.alerts.iter().rev().find(|a| self.is_dismissible(a))
    }
    pub(super) fn first_replacing_alert(&self, keep_modal: bool) -> Option<&Open> {
        self.alerts
            .iter()
            .find(|a| self.is_dismissible(a) && !(keep_modal && a.modal))
    }
    pub(super) fn alert_root(&self) -> Option<ViewId> {
        self.active_alert()
            .and_then(|a| self.host.kernel().node_by_key(a.key))
            .map(|n| n.id)
    }
    /// Whether the page under the open box takes input: not under a modal
    /// dialog or an alert, and under a popover, as HTML's page stays live.
    pub(crate) fn alert_allows(&self, id: ViewId) -> bool {
        !self.alert_inert() || self.alert_holds(id)
    }
    /// Whether an open box is modal, so the page under it is inert.
    pub(crate) fn alert_inert(&self) -> bool {
        self.alerts.iter().any(|a| a.modal)
    }
    /// Whether the page is inert: under a modal box or a shape surface.
    pub(crate) fn page_inert(&self) -> bool {
        self.shape_surface_open() || self.alert_inert()
    }
    /// Whether `id` is inert under an open top-layer surface: either a covering
    /// shape surface blocks it, or a modal box covers the page outside the
    /// topmost modal box.
    pub(crate) fn top_inert(&self, id: ViewId) -> bool {
        (self.shape_surface_open() && (self.modal_surface_open() || !self.hint_holds(id)))
            || !self.alert_allows(id)
    }
    #[cfg(test)]
    pub(super) fn alert_or_modal_open(&self) -> bool {
        let slot = self.top.open.as_ref();
        self.alert_inert() || slot.is_some_and(|o| o.kind == top::SurfaceKind::Alert || o.modal)
    }
    /// Dialog or popover with a written background surface (LLP 1035.001 D11, #1020, #3179).
    pub(super) fn painted_surface(&self, id: Option<ViewId>, modal: bool) -> bool {
        use exact_kernel::StyleId::{BackgroundColor, BackgroundImage};
        id.and_then(|id| self.host.kernel().node(id))
            .is_some_and(|n| {
                let s = n.style.written;
                (modal || n.props.str(PropId::Popover).is_some())
                    && (s.has(BackgroundColor) || s.has(BackgroundImage))
            })
    }
    /// Authored modal `<dialog>` without `role="alertdialog"`.
    pub(super) fn plain_dialog(&self, id: Option<ViewId>) -> bool {
        id.and_then(|id| self.host.kernel().node(id))
            .is_some_and(|n| {
                n.props.str(PropId::SemanticTag) == Some("dialog")
                    && n.props.str(PropId::AccessibilityRole) != Some("alertdialog")
            })
    }
    /// Menu-roled popovers may mount rows on their opening `toggle` (#1877).
    pub(super) fn menu_role(&self, id: Option<ViewId>) -> bool {
        id.and_then(|id| self.host.kernel().node(id))
            .and_then(|n| n.props.str(PropId::AccessibilityRole))
            .is_some_and(|r| matches!(r, "menu" | "listbox"))
    }
    pub(super) fn open_holds_key(&self, key: NodeKey, id: ViewId) -> bool {
        let mut at = self.host.kernel().node(id);
        while let Some(node) = at {
            if node.key == key {
                return true;
            }
            at = node.parent.and_then(|p| self.host.kernel().node(p));
        }
        false
    }
    /// Whether `id` is inside the active modal box (when modal) or any open popover.
    pub(crate) fn alert_holds(&self, id: ViewId) -> bool {
        if self.alerts.is_empty() {
            return true;
        }
        if let Some(modal) = self.alerts.iter().rev().find(|a| a.modal) {
            return self.open_holds_key(modal.key, id);
        }
        self.alerts
            .iter()
            .any(|open| self.open_holds_key(open.key, id))
    }
    pub(super) fn alert_mode(&self, target: NodeKey) -> Option<bool> {
        self.alerts
            .iter()
            .find(|open| open.key == target)
            .map(|open| open.modal)
    }
    fn sync_shown_popovers(&mut self) -> Result<(), String> {
        let ids: Vec<ViewId> = self
            .alerts
            .iter()
            .filter(|a| !a.modal)
            .filter_map(|a| self.host.kernel().node_by_key(a.key).map(|n| n.id))
            .collect();
        self.host.show_authored_popovers(ids)
    }
    fn alert_kind(&self, id: ViewId, modal: bool) -> Option<Kind> {
        let k = self.host.kernel();
        let n = k.node(id)?;
        if n.props.bool(PropId::Inert) == Some(true) || self.parent_inert(id) {
            return None;
        }
        if !modal {
            return (PopoverKind::of(&n).is_some()
                && (!self.neutral_alerts()
                    || n.props.str(PropId::AccessibilityRole) != Some("menu")
                    || self.anchor_popover(id)))
            .then_some(Kind::Popover);
        }
        if n.props.str(PropId::SemanticTag) != Some("dialog")
            || n.props.get(PropId::NavigationKey).is_some()
        {
            return None;
        }
        Some(
            if n.props.str(PropId::AccessibilityRole) == Some("alertdialog") {
                Kind::Alert
            } else {
                Kind::Dialog
            },
        )
    }
    /// Open `target` as a dialog or popover. `invoker_key` is its invoker or
    /// source, read before any handler of this opening ran.
    pub(super) fn alert_present(
        &mut self,
        target: Option<NodeKey>,
        name: &str,
        invoker_key: Option<NodeKey>,
        point: Option<(f32, f32)>,
        modal: bool,
        now: f64,
    ) -> bool {
        let invoker = invoker_key.and_then(|key| self.host.kernel().node_by_key(key).map(|n| n.id));
        let node = target.and_then(|key| self.host.kernel().node_by_key(key));
        let Some((id, key, kind)) =
            node.and_then(|n| self.alert_kind(n.id, modal).map(|kind| (n.id, n.key, kind)))
        else {
            if !modal && self.neutral_alerts() {
                self.host.log(crate::navigation::POPOVER_UNSUPPORTED);
            } else {
                let (what, box_) = if modal {
                    ("showModal", "dialog")
                } else {
                    ("popover", "popover")
                };
                self.host.log(format!(
                    "{what} {name:?} refused: no available {box_} has that id"
                ));
            }
            return false;
        };
        if self.alerts.iter().any(|a| a.key == key) {
            return true;
        }
        if modal
            && (self.host.kernel().host_block(id).is_some()
                || self
                    .host
                    .kernel()
                    .arena()
                    .slot_of(id)
                    .is_some_and(|s| self.host.kernel().arena().cover(s).is_some()))
        {
            self.host
                .log("showModal refused: dialog already has a host container");
            return false;
        }
        let anchor = invoker.and_then(|id| self.anchor_rect(id));
        let pointer = point;
        let pop_kind = (!modal).then(|| self.popover_kind(key)).flatten();
        debug_assert!(modal || pop_kind.is_some());
        let hint_anc = matches!(pop_kind, Some(PopoverKind::Hint | PopoverKind::Auto))
            .then(|| self.popover_ancestor(PopoverKind::Hint, id, invoker))
            .flatten();
        let stack = match pop_kind {
            Some(PopoverKind::Hint) => Some(PopoverKind::Hint),
            Some(PopoverKind::Auto) if hint_anc.is_some() => Some(PopoverKind::Hint),
            Some(PopoverKind::Auto) => Some(PopoverKind::Auto),
            _ => None,
        };
        let hint_owner = (stack == Some(PopoverKind::Hint))
            .then(|| self.hint_owner_for(hint_anc, id, invoker))
            .flatten();
        let dismissible = modal || stack.is_some();
        let request = dismissible.then(|| self.request_back_layer(3)).flatten();
        let restore = if stack == Some(PopoverKind::Hint) {
            self.alert_close_stack_after(hint_anc, PopoverKind::Hint, now);
            self.focus
                .or(invoker)
                .and_then(|id| self.host.kernel().node(id).map(|n| n.key))
        } else if modal {
            self.replace_surface(invoker, now)
        } else if dismissible {
            self.replace_popover_surface(invoker, now)
        } else {
            None
        };
        let mark = self.surface_mark();
        if let Err(e) = self.pointer_cancel(now) {
            self.host.log(e);
        }
        // HTML's popover leaves the focus where it was (its focusing steps
        // move it only to what autofocuses inside); a modal box takes it.
        if modal {
            if let Some(e) = self.set_focus(None, now) {
                self.host.log(e);
            }
        }
        // A surface presented by a synchronous blur handler owns focus and paint.
        if self.surface_mark() != mark {
            self.resolve_back_layer(request);
            return false;
        }
        // A blur or pointercancel handler can destroy, replace, or already open the
        // box. An anchored card whose source a handler of this opening removed does
        // not open: `alert_sync` would close it, after a frame showed it unanchored.
        let k = self.host.kernel();
        let gone = k.node_by_key(key).is_none()
            || self.alert_kind(id, modal) != Some(kind)
            || self.alerts.iter().any(|a| a.key == key);
        let form = !gone && !modal && pointer.is_none() && k.is_top_layer(id);
        let form = form
            && k.node(id)
                .is_some_and(|n| anchor::card_form(n.style, &k.env_of(id)));
        if gone || (form && !self.source_live(invoker_key)) {
            let restore = restore
                .and_then(|key| self.host.kernel().node_by_key(key))
                .map(|node| node.id)
                .filter(|id| self.focusable(*id) && self.focus_refusal(*id).is_none());
            if let Some(e) = self.set_focus(restore, now) {
                self.host.log(e);
            }
            self.resolve_back_layer(request);
            return false;
        }
        let serial = request.unwrap_or_else(|| self.next_surface_serial());
        let node = self.host.kernel().node(id);
        let by_source = invoker
            .and_then(|i| self.host.kernel().node(i))
            .is_some_and(|n| {
                exact_kernel::Invocation::of(self.host.kernel(), &n).is_none_or(|i| i.target != key)
            });
        // HTML runs the dialog focusing steps for a `dialog`, modal or a popover.
        let dialog =
            modal || node.is_some_and(|n| n.props.str(PropId::SemanticTag) == Some("dialog"));
        debug_assert!(!self.alerts.iter().any(|a| a.key == key));
        let invoker_live =
            invoker_key.and_then(|key| self.host.kernel().node_by_key(key).map(|n| n.id));
        let self_anchor = invoker_live.is_some_and(|s| self.open_holds_key(key, s));
        let source = invoker_live.filter(|_| form && !self_anchor).and_then(|s| {
            match self.display.attached() {
                false => {
                    self.boxes();
                    self.anchor_rect_live(s)
                }
                true => self.probe_anchor_source(s),
            }
        });
        self.alerts.push(Open {
            kind,
            modal,
            invoker: invoker_key,
            anchor,
            reading_anchor: false,
            point: if form { None } else { pointer },
            serial,
            key,
            restore,
            by_source,
            stack,
            hint_owner,
            placed: None,
            title: None,
            measured: None,
            placement: top::area::History::default(),
            anchor_flip: form.then_some(false),
        });
        self.resolve_back_layer(request);
        if !modal {
            self.host.runner_mut().kernel_mut().measure_dialog(id, true);
            if let Err(e) = self
                .host
                .runner_mut()
                .kernel_mut()
                .set_popover_source_visible(id, anchor.is_some())
            {
                self.host.log(format!("popover source: {e:?}"));
            }
            if let Err(e) = self.sync_shown_popovers() {
                self.host.log(e);
                self.alert_close_key(key, now);
                return false;
            }
        }
        if let Err(e) = self.alert_layout_key(key, self_anchor, source) {
            self.host.log(e);
            self.alert_close_key(key, now);
            return false;
        }
        self.dirty = true;
        // An attached display still has the page's previous boxes. Initial
        // dialog focus follows its new layout before that picture is acknowledged.
        let inside = self.host.kernel().preorder_where(&[id], |_, _| true);
        let mut boxed: BTreeSet<ViewId> = (inside.iter().copied())
            .filter(|id| !self.alert_message(*id))
            .filter(|id| {
                self.host
                    .kernel()
                    .node(*id)
                    .is_some_and(|n| n.frame.width > 0. && n.frame.height > 0.)
            })
            .collect();
        self.extend_inline_boxes(&inside, &mut boxed);
        let autofocus = inside.iter().copied().find(|cand| {
            boxed.contains(cand)
                && ((*cand == id && dialog) || self.focusable(*cand))
                && self.focus_refusal(*cand).is_none()
                && self
                    .host
                    .kernel()
                    .node(*cand)
                    .is_some_and(|n| n.props.bool(PropId::Autofocus) == Some(true))
        });
        let error = match autofocus {
            Some(id) => self.set_focus(Some(id), now),
            None if dialog => {
                // The dialog is the fallback, even when Windows makes its
                // scroll container a Tab stop.
                boxed.remove(&id);
                // HTML's focus delegate of a dialog: its first sequentially
                // focusable descendant in tree order. A positive `tabindex`,
                // the focus and a fragment's starting point do not move it.
                let first = (inside.iter().copied())
                    .find(|id| self.tabbable(*id, &boxed) && self.focus_refusal(*id).is_none());
                first.and_then(|first| self.set_focus(Some(first), now))
            }
            None => None,
        };
        if let Some(e) = error {
            self.host.log(e);
        }
        // HTML's dialog focusing steps fall back to the dialog itself.
        if dialog
            && self.focus_refusal(id).is_none()
            && self.focus.is_none_or(|f| !self.open_holds_key(key, f))
            && self.alerts.iter().any(|a| a.serial == serial)
        {
            if let Some(e) = self.set_focus(Some(id), now) {
                self.host.log(e);
            }
        }
        self.top.popover_down = None;
        self.queue_toggle(key, true);
        self.report_top_layer();
        self.back_changed();
        true
    }
    pub(super) fn alert_close(&mut self, now: f64) {
        if let Some(key) = self
            .dismissible_alert()
            .or_else(|| self.alerts.last())
            .map(|a| a.key)
        {
            self.alert_close_key(key, now);
        }
    }
    pub(super) fn alert_close_non_manual(&mut self, now: f64) {
        self.alert_close_where(|p, a| !p.manual_popover(a), now);
    }
    pub(super) fn alert_close_key(&mut self, key: NodeKey, now: f64) {
        // Removed before the cancel: a `pointercancel` handler can remove, replace
        // or reopen the dialog, and the commit's sync must find nothing left to
        // close. Its picture stays through the cancel: a held node hears
        // `pointercancel` only while it has a rectangle (`record_for`).
        let Some(pos) = self.alerts.iter().position(|a| a.key == key) else {
            return;
        };
        match self.alert_stack(&self.alerts[pos]) {
            Some(PopoverKind::Hint) => {
                self.alert_close_stack_after(Some(key), PopoverKind::Hint, now);
            }
            Some(PopoverKind::Auto) => self.alert_close_hints_of(key, 0, now),
            _ => {}
        }
        let Some(pos) = self.alerts.iter().position(|a| a.key == key) else {
            return;
        };
        let open = self.alerts.remove(pos);
        self.retire_select_list_in(key, now);
        let mark_before_cancel = self.surface_mark();
        self.update_hosted_back();
        self.queue_surface_closed(open.key, open.modal);
        self.report_top_layer();
        if let Err(e) = self.pointer_cancel(now) {
            self.host.log(e);
        }
        let reopened = self.alerts.iter().any(|new| new.key == open.key);
        if !reopened {
            self.brush.alerts.retain(|p| p.key != open.key);
            // A frame painted during the cancel still shows it.
            self.dirty = true;
            if let Some(node) = self.host.kernel().node_by_key(open.key) {
                let id = node.id;
                let k = self.host.runner_mut().kernel_mut();
                if open.kind == Kind::Alert {
                    let _ = k.set_alert_prefix(id, false);
                }
                if !open.modal {
                    k.measure_dialog(id, false);
                    let _ = k.set_popover_source_visible(id, false);
                }
                let _ = k.set_host_block(id, None);
                if let Err(e) = self.host.layout() {
                    self.host.log(e);
                }
            }
        }
        if !open.modal {
            if let Err(e) = self.sync_shown_popovers() {
                self.host.log(e);
            }
        }
        if !reopened && self.brush.has_native_output() {
            self.host.row_dirty.node(key);
        }
        // A new opening triggered during pointer cancel owns its own paint and focus.
        if self.surface_mark() != mark_before_cancel {
            return;
        }
        // A popover gives the focus back only from inside it, and a manual
        // one keeps nothing to give (HTML's hide popover steps); a modal box
        // always does.
        let inside = |p: &Self, id: ViewId| p.open_holds_key(open.key, id);
        if !open.modal && self.focus.is_none_or(|id| !inside(self, id)) {
            self.dirty = true;
            self.back_changed();
            return;
        }
        if let Some(e) = self.set_focus(None, now) {
            self.host.log(e);
        }
        if self.manual_popover(&open) {
            self.dirty = true;
            self.back_changed();
            return;
        }
        let restore = open
            .restore
            .and_then(|key| self.host.kernel().node_by_key(key))
            .map(|n| n.id)
            .filter(|id| {
                self.focusable(*id)
                    && self.focus_refusal(*id).is_none()
                    && !self.host.route_visibility(*id).1
            });
        if let Some(e) = self.set_focus(restore, now) {
            self.host.log(e);
        }
        self.dirty = true;
        self.back_changed();
    }
    pub(super) fn alert_close_request(&mut self, now: f64) -> bool {
        self.defer_role_recovery(|p| p.alert_close_request_inner(now))
    }

    fn alert_close_request_inner(&mut self, now: f64) -> bool {
        let Some(open) = self.dismissible_alert() else {
            return false;
        };
        let (key, serial, modal) = (open.key, open.serial, open.modal);
        let Some(root) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
            return false;
        };
        if self.host.kernel().node(root).is_some_and(|node| {
            if modal {
                node.props.str(PropId::Closedby) != Some("none")
            } else {
                PopoverKind::of(&node).is_some_and(|kind| kind != PopoverKind::Manual)
            }
        }) && (!modal || !self.dialog_close_prevented(root, now))
            && self.alerts.iter().any(|a| a.serial == serial)
        {
            self.alert_close_key(key, now);
        }
        true
    }
    pub(super) fn alert_sync(&mut self) {
        if self.alerts.is_empty() {
            return;
        }
        let snapshot: Vec<_> = self
            .alerts
            .iter()
            .map(|a| (a.key, a.modal, a.kind, a.anchor_flip.is_some(), a.invoker))
            .collect();
        for (key, modal, kind, anchored, invoker) in snapshot {
            let k = self.host.kernel();
            let valid = (!anchored || self.source_live(invoker))
                && k.node_by_key(key)
                    .is_some_and(|n| self.alert_kind(n.id, modal) == Some(kind));
            if !valid {
                self.alert_close_key(key, self.host.now());
            }
        }
        // CSS Anchor Positioning §3.3: an open alert can only anchor to an
        // earlier top-layer entry (`v < u`), so open order is already topological
        // and any edge into the same or a later top-layer entry is unavailable.
        let plan: Vec<_> = self
            .alerts
            .iter()
            .enumerate()
            .map(|(u, a)| {
                let tracks = !a.modal
                    && (a.anchor_flip.is_some()
                        || (self.alert_point(a).is_none() && !self.alert_inset_origin(a)));
                let blocked = self
                    .invoker_id(a)
                    .filter(|_| tracks)
                    .and_then(|id| self.enclosing_alert(id))
                    .is_some_and(|v| v >= u);
                (a.key, blocked)
            })
            .collect();
        for (key, blocked) in plan {
            if let Err(e) = self.alert_layout_key(key, blocked, None) {
                self.host.log(e);
                self.alert_close_key(key, self.host.now());
            }
        }
    }
    /// Whether `open` places at its CSS `viewport_origin` (authored `right`/`bottom` or
    /// `position-try-fallbacks: none`) rather than point-flipped (`at_point`).
    fn alert_inset_origin(&self, open: &Open) -> bool {
        open.anchor_flip.is_none()
            && open.point.is_none()
            && self.popover_authored_inset(Some(open.key), open.modal)
    }
    /// Context-click point for `open`, or its current computed `left`/`top` inset point.
    fn alert_point(&self, open: &Open) -> Option<(f32, f32)> {
        if open.anchor_flip.is_some() || self.alert_inset_origin(open) {
            None
        } else {
            open.point
                .or_else(|| self.popover_inset_point(Some(open.key), open.modal))
        }
    }
    /// Whether an anchored card's source, if it named one, is still on the
    /// page: live, attached to a root, and not on an inactive route or tab
    /// (LLP 1021 D2).
    fn source_live(&self, source: Option<NodeKey>) -> bool {
        let k = self.host.kernel();
        source.is_none_or(|key| {
            k.node_by_key(key)
                .is_some_and(|s| attached(k, s.id) && !self.host.navigation.route_inactive(k, s.id))
        })
    }
    fn alert_layout_key(
        &mut self,
        key: NodeKey,
        blocked: bool,
        initial_source: Option<Rect4>,
    ) -> Result<(), String> {
        let Some(idx) = self.alerts.iter().position(|a| a.key == key) else {
            return Ok(());
        };
        let Some(id) = self.host.kernel().node_by_key(key).map(|n| n.id) else {
            return Ok(());
        };
        // A source read may paint a frame, which syncs every card; none is placed inside it.
        if self.alerts.iter().any(|a| a.reading_anchor) {
            return Ok(());
        }
        let fresh = !self.display.attached() || self.display.submitting();
        let invoker = self.invoker_id(&self.alerts[idx]);
        let current_point = self.alert_point(&self.alerts[idx]);
        let current_inset = self.alert_inset_origin(&self.alerts[idx]);
        let open = &mut self.alerts[idx];
        let follows = open.anchor_flip.is_some();
        if follows && !fresh && open.placed.is_some() {
            open.measured = None;
            return Ok(());
        }
        let mut source = initial_source;
        let wants_anchor = !follows && current_point.is_none() && !current_inset;
        if let Some(invoker) =
            invoker.filter(|_| !blocked && !open.modal && (follows && fresh || wants_anchor))
        {
            // box_of may paint fresh geometry, which synchronizes this surface again.
            open.reading_anchor = true;
            // An attached display keeps its old hit boxes until acknowledgement.
            // During submission, place against the page being painted instead.
            if self.display.submitting() {
                let _ = self.frame_for(crate::paint::FrameTarget::Geometry);
            }
            let direct = follows && self.display.submitting();
            let box_rect = wants_anchor.then(|| self.anchor_rect(invoker)).flatten();
            let fresh_source = if follows && fresh {
                if !self.display.attached() {
                    self.boxes();
                }
                self.anchor_rect_live(invoker)
            } else {
                source
            };
            let Some(open) = self.alerts.iter_mut().find(|a| a.key == key) else {
                return Ok(());
            };
            open.reading_anchor = false;
            if direct && !self.last_frame_succeeded {
                return Ok(());
            }
            if wants_anchor {
                open.anchor = box_rect.or(open.anchor);
            }
            source = fresh_source;
        }
        let Some(idx) = self.alerts.iter().position(|a| a.key == key) else {
            return Ok(());
        };
        let (a, block_src) = (self.alerts[idx].anchor, follows.then_some(source).flatten());
        if self.alerts[idx].measured.as_ref() == self.alert_inputs(id, a, block_src).as_ref() {
            return Ok(());
        }
        let (kind, modal) = (self.alerts[idx].kind, self.alerts[idx].modal);
        if modal {
            self.host
                .runner_mut()
                .kernel_mut()
                .set_host_block(
                    id,
                    Some(HostBlock {
                        tactic: Default::default(),
                        width: BlockAxis::Fit(self.viewport.0),
                        height: BlockAxis::Fit(self.viewport.1),
                    }),
                )
                .map_err(|e| format!("top-layer block: {e:?}"))?;
        }
        let label = self
            .host
            .kernel()
            .node(id)
            .filter(|_| kind == Kind::Alert)
            .and_then(|node| node.props.str(PropId::AccessibilityLabel))
            .map(str::to_owned);
        if kind == Kind::Alert {
            self.host
                .runner_mut()
                .kernel_mut()
                .set_alert_prefix(id, label.is_some())
                .map_err(|e| format!("alert title: {e:?}"))?;
        }
        let anchor = self.alerts.iter().find(|a| a.key == key).and_then(|open| {
            open.anchor.filter(|_| {
                !modal
                    && !follows
                    && self.alert_point(open).is_none()
                    && !self.alert_inset_origin(open)
            })
        });
        if !modal && !follows && (anchor.is_none() || !self.host.kernel().is_top_layer(id)) {
            self.host
                .runner_mut()
                .kernel_mut()
                .set_host_block(id, None)
                .map_err(|e| format!("top-layer block: {e:?}"))?;
        }
        self.host.layout()?;
        let (placement, anchor_placed) = if follows {
            let Some(flipped) = self
                .alerts
                .iter()
                .find(|a| a.key == key)
                .and_then(|a| a.anchor_flip)
            else {
                return Ok(());
            };
            let k = self.host.kernel();
            let style = k
                .node(id)
                .ok_or("popover removed during layout")?
                .style
                .clone();
            let env = k.env_of(id);
            let placed = anchor::place(&style, &env, source, self.viewport, flipped, |block| {
                self.measure_anchor_card(id, block)
            })?;
            let want_block = placed.map(|p| p.block);
            let k = self.host.kernel();
            if k.host_block(id) != want_block && (want_block.is_some() || !k.host_block_implied(id))
            {
                self.host
                    .runner_mut()
                    .kernel_mut()
                    .set_host_block(id, want_block)
                    .map_err(|e| format!("popover anchor block: {e:?}"))?;
                self.host.layout()?;
            }
            (None, placed)
        } else if let Some(anchor) = anchor {
            let k = self.host.kernel();
            // The placement reads its margins as physical.
            let style = k
                .node(id)
                .ok_or("popover removed during layout")?
                .placed_style(exact_kernel::StyleMask::INHERITED);
            let env = k.env_of(id);
            let frame = k.node(id).unwrap().frame;
            let scroll = self
                .alerts
                .iter()
                .find(|a| a.key == key)
                .and_then(|a| self.invoker_id(a))
                .map_or((0., 0.), |invoker| self.alert_anchor_scroll(invoker));
            let Some(pos) = self.alerts.iter().position(|a| a.key == key) else {
                return Ok(());
            };
            let history = &mut self.alerts[pos].placement;
            let placement = if k.host_block(id).is_none() {
                exact_kernel::position_try::area::Placement {
                    origin: top::area::origin(
                        &style,
                        &env,
                        k.document_direction(),
                        anchor,
                        (frame.width, frame.height),
                        self.viewport,
                        history,
                    ),
                    block: None,
                }
            } else {
                top::area::place(
                    &style,
                    &env,
                    k.document_direction(),
                    anchor,
                    self.viewport,
                    scroll,
                    history,
                    |block| self.host.runner_mut().kernel_mut().measure_block(id, block),
                )
                .map_err(|e| format!("popover measurement: {e:?}"))?
            };
            let k = self.host.kernel();
            if k.host_block(id) != placement.block
                && (placement.block.is_some() || !k.host_block_implied(id))
            {
                self.host
                    .runner_mut()
                    .kernel_mut()
                    .set_host_block(id, placement.block)
                    .map_err(|e| format!("popover region: {e:?}"))?;
                self.host.layout()?;
            }
            (Some(placement), None)
        } else {
            (None, None)
        };
        let k = self.host.kernel();
        let node = k.node(id).ok_or("alert removed during layout")?;
        let key = node.key;
        let style = node.alert_title_style();
        let prefix = k.alert_prefix_frame(id);
        let title = label.filter(|label| !label.is_empty()).map(|label| {
            let shown = style.hyphens.shown(style.text_transform.apply(&label, ""));
            let p = self.text.borrow_mut().paragraph(
                &crate::paint::text_spec(&style, &shown),
                Some(prefix.map_or(0., |frame| frame.width)),
            );
            (label, p)
        });
        let node = self
            .host
            .kernel()
            .node_by_key(key)
            .ok_or("alert removed during title layout")?;
        let f = node.frame;
        let Some(open) = self.alerts.iter().find(|a| a.key == key) else {
            return Ok(());
        };
        let (serial, above_surface, open_point, open_inset) = (
            open.serial,
            self.alert_stack(open) == Some(PopoverKind::Hint),
            self.alert_point(open),
            self.alert_inset_origin(open),
        );
        let origin = if let Some(placed) = anchor_placed {
            let x = self
                .host
                .kernel()
                .viewport_origin(id, self.viewport)
                .map_or(0., |p| p.0);
            if let Some(open) = self.alerts.iter_mut().find(|a| a.key == key) {
                open.anchor_flip = Some(fresh && placed.flipped);
            }
            (x, placed.y)
        } else if open_inset {
            self.host
                .kernel()
                .viewport_origin(id, self.viewport)
                .unwrap_or((0., 0.))
        } else if let Some(point) = open_point {
            top::area::at_point(point, (f.width, f.height), self.viewport)
        } else if let Some(placement) = placement {
            placement.origin
        } else {
            (
                (self.viewport.0 - f.width) / 2.,
                (self.viewport.1 - f.height) / 2.,
            )
        };
        let offset = (f.x - origin.0, f.y - origin.1);
        let dark = self.dark_at(id);
        let backdrop = self.backdrop(id, dark);
        let scroll = self.alert_scroll(id);
        let title = title.map(|(label, p)| {
            let frame = prefix.expect("a nonempty label has a generated item");
            let rect = (frame.x, frame.y, frame.width, frame.height);
            let shown = (
                rect.0 - offset.0 - scroll.0,
                rect.1 - offset.1 - scroll.1,
                rect.2,
                rect.3,
            );
            if let Some(open) = self.alerts.iter_mut().find(|a| a.key == key) {
                open.title = Some((label, shown));
            }
            (
                p,
                rect,
                crate::text::RunPaint {
                    color: crate::paint::rgba(style.text_color.resolve(dark)),
                    source: id,
                },
            )
        });
        if title.is_none() {
            if let Some(open) = self.alerts.iter_mut().find(|a| a.key == key) {
                open.title = None;
            }
        }
        // A forced palette's scrim stays, as forced colours replace an
        // authored background on the web.
        let scrim = modal.then(|| match &self.colors.contrast.palette {
            Some(p) => [p.window[0], p.window[1], p.window[2], 204],
            None => backdrop.unwrap_or_else(|| self.scrim()),
        });
        let picture = crate::paint::AlertPicture {
            key,
            serial,
            above_surface,
            offset,
            title,
            scrim,
            filter: if modal {
                self.backdrop_filter(id)
            } else {
                None
            },
        };
        if let Some(existing) = self.brush.alerts.iter_mut().find(|p| p.key == key) {
            *existing = picture;
        } else {
            self.brush.alerts.push(picture);
            // The row it is authored in stops naming its players, though none of its boxes moved.
            if self.brush.has_native_output() {
                self.host.row_dirty.node(key);
            }
        }
        // Keep painter pictures in the exact top-layer open order of `self.alerts`.
        let order: Vec<NodeKey> = self.alerts.iter().map(|a| a.key).collect();
        self.brush
            .alerts
            .sort_by_key(|p| order.iter().position(|k| *k == p.key).unwrap_or(usize::MAX));
        let measured = self.alert_inputs(id, a, block_src);
        // The runner takes a block root's rectangle as its block, the root
        // sitting in it by its frame (margins included): the border box
        // then lands where it is drawn, before its own transform.
        let (bw, bh, fx, fy) = match self.host.kernel().host_block_size(id) {
            Some((w, h)) => (w, h, f.x, f.y),
            None => (f.width, f.height, 0., 0.),
        };
        let placed = [origin.0 - fx, origin.1 - fy, bw, bh].map(f64::from);
        let Some(open) = self.alerts.iter_mut().find(|a| a.key == key) else {
            return Ok(());
        };
        open.measured = measured.filter(|_| !follows || fresh);
        // Reads see an open top-layer box where it is placed, before its own transform.
        let moved = open.placed.replace(placed) != Some(placed);
        self.dirty = true;
        if moved {
            self.report_top_layer();
        }
        Ok(())
    }
    /// The author's `::backdrop` colour beneath the modal dialog `id`, which
    /// wins over the platform's dim (LLP 1035.001 D11).
    pub(in crate::presenter) fn backdrop(&self, id: ViewId, dark: bool) -> Option<[u8; 4]> {
        let node = self.host.kernel().node(id)?;
        node.style
            .mask
            .has(exact_kernel::StyleId::BackdropColor)
            .then(|| crate::paint::rgba(node.style.rare.backdrop_color.resolve(dark)))
    }
    /// The author's `::backdrop` filter beneath the modal dialog `id`, drawn
    /// beneath its scrim (LLP 1035.001 D11).
    pub(in crate::presenter) fn backdrop_filter(
        &self,
        id: ViewId,
    ) -> Option<exact_kernel::style::BackdropFilter> {
        let node = self.host.kernel().node(id)?;
        let filter = &node.style.rare.backdrop_part_filter;
        (node
            .style
            .mask
            .has(exact_kernel::StyleId::BackdropPartFilter)
            && !filter.is_none())
        .then(|| filter.clone())
    }
    /// The platform's dim beneath a modal dialog.
    fn scrim(&self) -> [u8; 4] {
        if self.desktop_overlays() {
            return [0, 0, 0, 77];
        }
        let alpha = crate::paint::look::number(exact_kernel::generated::metric::SCRIM_ALPHA);
        [0, 0, 0, (255. * alpha).round() as u8]
    }
    fn alert_inputs(
        &self,
        id: ViewId,
        anchor: Option<Rect4>,
        source: Option<Rect4>,
    ) -> Option<Inputs> {
        let k = self.host.kernel();
        let node = k.node(id)?;
        let stack = self
            .alerts
            .iter()
            .find(|a| a.key == node.key)
            .and_then(|a| self.alert_stack(a));
        Some(Inputs {
            epoch: k.epoch(),
            env: k.env_of(id),
            frame: node.frame,
            viewport: self.viewport,
            root_font: k.root_font_size(),
            scale: self.brush.scale,
            fonts: self.host.runner().runtime_font_count(),
            dark: self.dark_at(id),
            direction: k.document_direction(),
            scroll: self.alert_scroll(id),
            anchor,
            source,
            stack,
        })
    }
    pub(crate) fn alert_message(&self, id: ViewId) -> bool {
        self.active_alert().is_some_and(|a| a.kind == Kind::Alert)
            && self.alert_root().is_some_and(|root| {
                self.host.kernel().node(id).is_some_and(|node| {
                    node.parent == Some(root)
                        && node.props.str(PropId::AlertPart) == Some("message")
                })
            })
    }

    pub(crate) fn alert_message_overflows(&self, id: ViewId) -> bool {
        self.alert_message(id)
            && self.host.kernel().node(id).is_some_and(|node| {
                let bounds = self.brush.scroll_bounds(
                    self.host.kernel(),
                    self.host.content_region(),
                    &node,
                    None,
                    &|id| self.host.presented(id),
                    self.host.transformed_presented(),
                );
                bounds.min.0 < 0. || bounds.min.1 < 0. || bounds.max.0 > 0. || bounds.max.1 > 0.
            })
    }

    fn alert_message_key(&mut self, name: &str) -> bool {
        let Some(id) = self.focus.filter(|id| self.alert_message(*id)).or_else(|| {
            (matches!(
                name,
                "ArrowLeft"
                    | "ArrowRight"
                    | "ArrowUp"
                    | "ArrowDown"
                    | "PageUp"
                    | "PageDown"
                    | "Home"
                    | "End"
            ) && !self.focus.is_some_and(|id| {
                self.host
                    .kernel()
                    .node(id)
                    .is_some_and(|n| n.node_type == NodeType::TextInput)
            }))
            .then(|| self.alert_root())
            .flatten()
        }) else {
            return false;
        };
        self.restore_scroll_anchors();
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return false;
        };
        let bounds = self.brush.scroll_bounds(
            kernel,
            self.host.content_region(),
            &node,
            None,
            &|id| self.host.presented(id),
            self.host.transformed_presented(),
        );
        let border = node
            .computed_style(exact_kernel::StyleMask::EMPTY)
            .border_widths_in(&kernel.env_of(id));
        // Chrome 151: arrows move 40 CSS px; Page and Space move 87.5% of
        // clientHeight (200 -> 175, 400 -> 350, 669 -> 585, 800 -> 700).
        let page = (node.frame.height - border[0] - border[2]).max(0.) * 0.875;
        let (dx, dy) = match name {
            "ArrowLeft" => (-40., 0.),
            "ArrowRight" => (40., 0.),
            "ArrowUp" => (0., -40.),
            "ArrowDown" => (0., 40.),
            "PageUp" => (0., -page),
            "PageDown" => (0., page),
            " " => (0., if self.modifiers().shift { -page } else { page }),
            "Home" => (0., -(bounds.max.1 - bounds.min.1)),
            "End" => (0., bounds.max.1 - bounds.min.1),
            _ => return false,
        };
        self.scroll_container_by(id, bounds, dx, dy, false);
        true
    }

    pub(super) fn alert_key(&mut self, name: &str, code: &str, repeat: bool, now: f64) -> bool {
        let Some(dismissible) = self.dismissible_alert() else {
            return false;
        };
        let active = self.active_alert().unwrap_or(dismissible);
        let (opening, kind) = (
            if name == "Escape" {
                dismissible.serial
            } else {
                active.serial
            },
            active.kind,
        );
        // Under a popover the page is live: only Escape is the popover's
        // (its close request); every other key takes the page's own path,
        // shortcuts and Back included.
        if !self.alert_inert() && (name != "Escape" || !self.alert_takes_back()) {
            return false;
        }
        let focus = self
            .focus
            .and_then(|id| self.host.kernel().node(id).map(|n| n.key));
        let (error, prevented) = self.key_event(EventKind::Key, name, code, repeat, now);
        if let Some(error) = error {
            self.host.log(error);
        }
        if prevented
            || !self.alerts.iter().any(|a| a.serial == opening)
            || name != "Escape"
                && self
                    .focus
                    .and_then(|id| self.host.kernel().node(id).map(|n| n.key))
                    != focus
        {
            return true;
        }
        if kind != Kind::Alert {
            if name == "Escape" {
                self.alert_close_request(now);
            } else {
                self.key_default(name, code, repeat, now);
            }
            return true;
        }
        if !matches!(name, "Escape" | "Tab") {
            if let Some(id) = self.focus.filter(|id| {
                self.host
                    .kernel()
                    .node(*id)
                    .is_some_and(|n| n.node_type == NodeType::TextInput)
            }) {
                let chord = self.chord_key(name, code);
                self.field_key(id, chord, now);
                return true;
            }
        }
        if self.alert_message_key(name) {
            return true;
        }
        match name {
            "Escape" => {
                self.alert_close_request(now);
            }
            "Tab" => {
                if let Some(e) = self.move_focus(self.modifiers().shift, now) {
                    self.host.log(e);
                }
            }
            "Enter" | " " => {
                if let Some(id) = self
                    .focus
                    .filter(|id| self.alert_holds(*id) && !self.alert_message(*id))
                {
                    self.invoke(id, now, false);
                }
            }
            _ => {}
        }
        true
    }
    /// Whether a press outside the open box closes it: a modal dialog's only
    /// under `closedby="any"`, a popover's unless it is `manual`. An open
    /// select list takes the press first, including a mouse's Back button.
    pub(super) fn alert_light_dismiss(&self) -> bool {
        if self.select_list_owner().is_some() {
            return false;
        }
        let Some(open) = self.dismissible_alert() else {
            return false;
        };
        self.host.kernel().node_by_key(open.key).is_some_and(|n| {
            if open.modal {
                n.props.str(PropId::Closedby) == Some("any")
            } else {
                PopoverKind::of(&n).is_some_and(|kind| kind != PopoverKind::Manual)
            }
        })
    }
    /// Every open top-layer box's root and placement, in open order, split into
    /// those painted below and above the open non-modal shell surface `over`,
    /// plus the index of the frontmost modal dialog.
    pub(super) fn alert_top_layer_frames(
        &self,
        over: Option<u32>,
    ) -> (
        [Vec<exact_runner::geometry::TopLayerFrame>; 2],
        Option<usize>,
    ) {
        let mut frames = [Vec::new(), Vec::new()];
        let mut modal = None;
        let inert = self.alert_inert();
        let k = self.host.kernel();
        for a in &self.alerts {
            let (Some(node), Some(placed)) = (k.node_by_key(a.key), a.placed) else {
                continue;
            };
            let above = !inert && !a.modal && over.is_some_and(|s| self.alert_over_surface(a, s));
            if a.modal {
                modal = Some(frames[0].len());
            }
            frames[usize::from(above)].push((node.id, placed, None));
        }
        (frames, modal)
    }
    /// Whether `id` is inside an open popover (a non-modal box).
    pub(super) fn in_popover(&self, id: ViewId) -> bool {
        !self.alert_inert()
            && self
                .alerts
                .iter()
                .any(|a| !a.modal && self.open_holds_key(a.key, id))
    }
    /// Whether Back would close an open box: not a manual popover's.
    pub(crate) fn alert_takes_back(&self) -> bool {
        self.dismissible_alert().is_some()
    }
    pub(super) fn popover_kind(&self, key: NodeKey) -> Option<PopoverKind> {
        self.host
            .kernel()
            .node_by_key(key)
            .and_then(|n| PopoverKind::of(&n))
    }
    /// Whether `open` is a manual popover: no light dismiss, no close request, no focus back.
    pub(super) fn manual_popover(&self, open: &Open) -> bool {
        !open.modal && self.popover_kind(open.key) == Some(PopoverKind::Manual)
    }
    /// HTML popover stack for `open` (`Hint`, `Auto`, or `None`; LLP 1021 D2).
    pub(super) fn alert_stack(&self, open: &Open) -> Option<PopoverKind> {
        (!open.modal)
            .then(|| match self.popover_kind(open.key) {
                Some(PopoverKind::Auto) if open.stack == Some(PopoverKind::Hint) => {
                    Some(PopoverKind::Hint)
                }
                Some(PopoverKind::Manual) => None,
                other => other.or(open.stack),
            })
            .flatten()
    }
    fn anchor_rect(&mut self, id: ViewId) -> Option<Rect4> {
        self.surface_row_rect(id)
            .or_else(|| self.box_of(id).map(|b| b.rect))
            .or_else(|| self.bar_anchor_rect(id))
    }
    /// The sequential focus order, `(tabindex rank, tree position, view)`
    /// entries already sorted, with an open popover's stops, in their own
    /// order, right after where its invoker sorts, a stop or not (HTML's
    /// popover focus scope). Unchanged with no popover, no invoker, or an
    /// invoker inside the popover (Chromium's rule).
    pub(super) fn alert_tab_order(
        &self,
        mut order: Vec<(i64, usize, ViewId)>,
    ) -> Vec<(i64, usize, ViewId)> {
        for open in &self.alerts {
            if open.modal {
                continue;
            }
            let Some(slot) = self.open_tab_scope(open) else {
                continue;
            };
            let inside: Vec<_> = order
                .iter()
                .copied()
                .filter(|o| self.open_holds_key(open.key, o.2))
                .collect();
            order.retain(|o| !self.open_holds_key(open.key, o.2));
            let after = order.partition_point(|o| (o.0, o.1) <= slot);
            order.splice(after..after, inside);
        }
        order
    }
    fn open_tab_scope(&self, open: &Open) -> Option<(i64, usize)> {
        let invoker = self
            .invoker_id(open)
            .filter(|i| !self.open_holds_key(open.key, *i))?;
        let at = self.host.preorder().iter().position(|id| *id == invoker)?;
        let rank = (self.host.kernel().node(invoker))
            .and_then(|n| n.props.get(PropId::TabIndex).and_then(|v| v.as_int()))
            .filter(|&i| i > 0)
            .unwrap_or(i64::MAX);
        Some((rank, at))
    }
    /// The invoker's rank and tree position, when it owns a popover focus
    /// scope. A popover without an outside invoker stays in the page's scope.
    pub(super) fn alert_tab_scope(&self) -> Option<(i64, usize)> {
        let open = self.active_alert().filter(|a| !a.modal)?;
        self.open_tab_scope(open)
    }
    /// Whether `id` is inside the open popover's invoker or any button that
    /// targets it, whose press is no light dismiss (HTML): its toggle acts.
    fn open_invoker_holds(&self, key: NodeKey, id: ViewId) -> bool {
        let Some(open) = self.alerts.iter().find(|a| a.key == key) else {
            return false;
        };
        let k = self.host.kernel();
        use exact_kernel::invocation::Action;
        // The button's current target, not what opened it; a programmatic
        // `source` stays its invoker.
        std::iter::successors(k.node(id), |n| n.parent.and_then(|p| k.node(p))).any(|n| {
            open.by_source && Some(n.key) == open.invoker
                || exact_kernel::Invocation::of(k, &n).is_some_and(|i| {
                    i.target == open.key
                        && matches!(i.action, Action::Show | Action::Hide | Action::Toggle)
                })
        })
    }
    /// The agent's `tap` on a node under the open box: a press outside it,
    /// which dismisses it where a person's would. Under a modal box it
    /// presses nothing; under a popover it goes on to the page.
    pub(super) fn alert_outside_tap(&mut self, id: ViewId) -> Option<Result<String, String>> {
        let open = self.dismissible_alert()?;
        let (serial, modal) = (open.serial, open.modal);
        if self.alert_allows(id) || !self.alert_light_dismiss() {
            return None;
        }
        // When a modal box makes the page inert, `id` lies outside it and
        // cannot be pressed; dismiss the topmost light-dismissible stack (all
        // hints above the modal, or the modal itself).
        debug_assert!(self.alert_inert());
        if modal {
            self.alert_close_request(self.host.now());
        } else {
            self.close_popovers_until(None, self.host.now());
        }
        let dismissed = (!self.alerts.iter().any(|a| a.serial == serial)).then_some(serial);
        Some(Ok(
            serde_json::json!({"tapped": id, "dismissed": dismissed}).to_string(),
        ))
    }
    pub(crate) fn alert_json(&self) -> serde_json::Value {
        let Some(open) = self.active_alert() else {
            return serde_json::Value::Null;
        };
        let k = self.host.kernel();
        let Some(id) = k.node_by_key(open.key).map(|n| n.id) else {
            return serde_json::Value::Null;
        };
        let title = open
            .title
            .as_ref()
            .map(|(text, rect)| serde_json::json!({"text":text,"rect":rect}));
        let rows: Vec<_> = self
            .boxes
            .iter()
            .filter(|b| self.open_holds_key(open.key, b.id))
            .map(|b| serde_json::json!({"id":b.id,"rect":b.rect}))
            .collect();
        // Every painted surface open, as `access_tree` walks them: a modal one alone, else each in order.
        let entry = |kind: &str, node: ViewId, serial: u32, modal: bool| serde_json::json!({"kind": kind, "modal": modal, "node": node, "serial": serial});
        let open_surfaces: Vec<_> = if open.modal {
            vec![entry(open.kind.name(), id, open.serial, true)]
        } else {
            (self.alerts.iter())
                .filter_map(|a| {
                    Some(entry(
                        a.kind.name(),
                        k.node_by_key(a.key)?.id,
                        a.serial,
                        a.modal,
                    ))
                })
                .collect()
        };
        serde_json::json!({"kind":open.kind.name(), "modal":open.modal, "node":id, "title":title, "rows":rows, "open":open_surfaces})
    }
}

#[cfg(test)]
#[path = "alert_input_tests.rs"]
mod input_tests;

#[cfg(test)]
#[path = "alert_popover_tests.rs"]
mod popover_tests;

#[cfg(test)]
#[path = "alert_hint_tests.rs"]
mod hint_tests;

#[cfg(test)]
#[path = "alert_hint_surface_tests.rs"]
mod hint_surface_tests;

#[cfg(test)]
#[path = "alert_hint_interaction_tests.rs"]
mod hint_interaction_tests;

#[cfg(test)]
#[path = "alert_hint_shell_tests.rs"]
mod hint_shell_tests;

#[cfg(test)]
#[path = "alert_hint_press_tests.rs"]
mod hint_press_tests;

#[cfg(test)]
#[path = "press_point_tests.rs"]
mod press_point_tests;

#[cfg(test)]
#[path = "alert_anchor_tests.rs"]
mod anchor_tests;

#[cfg(test)]
#[path = "painted_popover_tests.rs"]
mod painted_popover_tests;
