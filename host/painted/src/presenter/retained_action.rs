//! Input into the acknowledged CPU picture. Live state can refuse, never
//! retarget. Contacts keep at most two weak scalar bindings and tiny identities;
//! they cannot pin a Picture, paragraph, resource, plan or retired argument set.
use super::*;
use crate::paint::{ActionNode, ActionSlot};
use exact_kernel::NodeKey;
use exact_motion::{HoldToken, Property, SpringDescriptor, Value};
use exact_runner::runner::ActionBinding;
use std::rc::{Rc, Weak};

struct RetainedLink {
    key: NodeKey,
    href: Weak<str>,
}
enum TargetAction {
    Binding {
        binding: Weak<ActionBinding>,
        enclosing_link: Option<RetainedLink>,
    },
    Link(Weak<str>),
}
pub(super) struct Target {
    hit: NodeKey,
    pub(super) key: NodeKey,
    pub(super) kind: EventKind,
    action: TargetAction,
    picture: Weak<()>,
}
pub(super) struct RetainedContact {
    pub(super) press: Option<Target>,
    pub(super) swipe: Option<Target>,
    /// `swipeleft`'s, the mirror of `swipe` (Charlie, 2026-11-10).
    pub(super) swipe_left: Option<Target>,
}
enum MotionPhase {
    Held,
    Returning {
        target: Value,
        spring: Option<Box<SpringDescriptor>>,
    },
}
/// One paint-only authority, with no picture, source or action payload owner.
pub(super) struct MotionPermit {
    key: NodeKey,
    token: HoldToken,
    picture: Weak<()>,
    phase: MotionPhase,
}
impl MotionPermit {
    pub(super) fn allows<D: DataSource>(
        &self,
        host: &Host<D>,
        key: NodeKey,
        picture: &Rc<()>,
    ) -> bool {
        if self.key != key || !Weak::ptr_eq(&self.picture, &Rc::downgrade(picture)) {
            return false;
        }
        let engine = host.engine();
        match &self.phase {
            MotionPhase::Held => host.has_hold(self.token),
            MotionPhase::Returning { target, spring } => {
                // Numeric equality alone cannot identify a foreign replacement.
                // The original token must still own this exact running return.
                engine.owns_return(self.token)
                    && !engine.is_held(self.token.node(), Property::Translate)
                    && engine.target(self.token.node(), Property::Translate) == Some(*target)
                    && engine
                        .spring_descriptor(self.token.node(), Property::Translate)
                        .as_ref()
                        == spring.as_deref()
            }
        }
    }
}
impl RetainedContact {
    /// The swipe target; both of `retained_swipes`' are on one node.
    pub(super) fn swipe_target(&self) -> Option<&Target> {
        self.swipe.as_ref().or(self.swipe_left.as_ref())
    }
    pub(super) fn swipe_ways(&self) -> super::swipe::Ways {
        super::swipe::Ways {
            right: self.swipe.is_some(),
            left: self.swipe_left.is_some(),
        }
    }
    /// The target that dispatches `kind`, a direction's swipe.
    pub(super) fn swipe_for(&self, kind: EventKind) -> Option<&Target> {
        match kind {
            EventKind::Swiperight => self.swipe.as_ref(),
            EventKind::Swipeleft => self.swipe_left.as_ref(),
            _ => None,
        }
    }
}
impl Target {
    fn matches(&self, other: &Self) -> bool {
        self.hit == other.hit
            && self.key == other.key
            && self.kind == other.kind
            && Weak::ptr_eq(&self.picture, &other.picture)
            && match (&self.action, &other.action) {
                (
                    TargetAction::Binding {
                        binding: a,
                        enclosing_link: la,
                    },
                    TargetAction::Binding {
                        binding: b,
                        enclosing_link: lb,
                    },
                ) => {
                    Weak::ptr_eq(a, b)
                        && match (la, lb) {
                            (None, None) => true,
                            (Some(x), Some(y)) => x.key == y.key && Weak::ptr_eq(&x.href, &y.href),
                            _ => false,
                        }
                }
                (TargetAction::Link(a), TargetAction::Link(b)) => Weak::ptr_eq(a, b),
                _ => false,
            }
    }
}
impl<D: DataSource> Presenter<D> {
    fn retained_node(&self, key: NodeKey) -> Option<(&Rc<()>, &ActionNode)> {
        let region = self.host.content_region()?;
        let live = self.host.kernel().node_by_key(key)?;
        let (picture, old) = self.brush.retained_action_node(region, live.id)?;
        if old.key != key
            || old.blocked
            || !self.host.retained_action_eligible(key)
            || live
                .parent
                .and_then(|id| self.host.kernel().node(id))
                .map(|n| n.key)
                != old.parent
        {
            return None;
        }
        Some((picture, old))
    }

    // Err is an explicit captured/live barrier, distinct from no handler. In
    // either case we NEVER continue into ordinary live handler_target.
    fn retained_route(&self, hit: NodeKey, kind: EventKind) -> Result<Option<Target>, ()> {
        let view = self.host.kernel().node_by_key(hit).ok_or(())?.id;
        if !self.display.allows(self.host.kernel(), view) {
            return Err(());
        }
        self.retained_captured_route(hit, kind)
    }
    fn retained_captured_route(&self, hit: NodeKey, kind: EventKind) -> Result<Option<Target>, ()> {
        let mut key = hit;
        let mut selected: Option<Target> = None;
        let mut stop_link_search = kind != EventKind::Press;
        for _ in 0..exact_kernel::region::REGION_NODES {
            let (picture, old) = self.retained_node(key).ok_or(())?;
            if selected.is_none() {
                let slot = match kind {
                    EventKind::Press => &old.press,
                    EventKind::Swiperight => &old.swipe,
                    EventKind::Swipeleft => &old.swipe_left,
                    _ => return Err(()),
                };
                match slot {
                    ActionSlot::Refused => return Err(()),
                    ActionSlot::Bound(binding) => {
                        let node = self.host.kernel().node_by_key(key).ok_or(())?;
                        if !self.display.allows(self.host.kernel(), node.id) {
                            return Err(());
                        }
                        if matches!(kind, EventKind::Swiperight | EventKind::Swipeleft)
                            && !old.swipe_matches(&node, self.host.kernel())
                        {
                            return Err(());
                        }
                        self.host
                            .runner()
                            .validate_action_binding(binding, kind)
                            .map_err(|_| ())?;
                        if old.href.is_some() {
                            stop_link_search = true;
                        }
                        selected = Some(Target {
                            hit,
                            key,
                            kind,
                            action: TargetAction::Binding {
                                binding: Rc::downgrade(binding),
                                enclosing_link: None,
                            },
                            picture: Rc::downgrade(picture),
                        });
                    }
                    ActionSlot::Absent => {
                        if kind == EventKind::Press {
                            if let Some(href) = &old.href {
                                self.live_link(key, href).ok_or(())?;
                                stop_link_search = true;
                                selected = Some(Target {
                                    hit,
                                    key,
                                    kind,
                                    action: TargetAction::Link(Rc::downgrade(href)),
                                    picture: Rc::downgrade(picture),
                                });
                            }
                        }
                    }
                }
                if selected.is_none()
                    && matches!(kind, EventKind::Swiperight | EventKind::Swipeleft)
                    && !matches!(old.press, ActionSlot::Absent)
                {
                    return Err(()); // a child Press, including an unsupported one
                }
            } else if !stop_link_search {
                if let Some(href) = &old.href {
                    stop_link_search = true;
                    if matches!(old.press, ActionSlot::Absent) {
                        self.live_link(key, href).ok_or(())?;
                        if let Some(Target {
                            action: TargetAction::Binding { enclosing_link, .. },
                            ..
                        }) = &mut selected
                        {
                            *enclosing_link = Some(RetainedLink {
                                key,
                                href: Rc::downgrade(href),
                            });
                        }
                    }
                }
            }
            // Qualify all captured ancestors even after selecting a handler;
            // never borrow B's parent chain in headless or display-owned mode.
            let Some(parent) = old.parent else {
                return Ok(selected);
            };
            let Some(node) = self.host.kernel().node_by_key(parent) else {
                return Err(());
            };
            if self
                .brush
                .retained_action_node(self.host.content_region().ok_or(())?, node.id)
                .is_none()
            {
                return Ok(selected); // never seek a shell handler outside A
            }
            key = parent;
        }
        Err(())
    }

    pub(super) fn retained_down(&self, hit: NodeKey) -> Option<RetainedContact> {
        let press = self.retained_route(hit, EventKind::Press).ok().flatten();
        let (swipe, swipe_left) = self.retained_swipes(hit);
        (press.is_some() || swipe.is_some() || swipe_left.is_some()).then_some(RetainedContact {
            press,
            swipe,
            swipe_left,
        })
    }
    /// The captured `swiperight` and `swipeleft` targets for a contact on
    /// `hit`, of the innermost node that has either: both are kept only
    /// when that node has both.
    fn retained_swipes(&self, hit: NodeKey) -> (Option<Target>, Option<Target>) {
        let route = |kind| self.retained_route(hit, kind).ok().flatten();
        let (right, left) = (route(EventKind::Swiperight), route(EventKind::Swipeleft));
        match (right, left) {
            (Some(r), Some(l)) if r.key != l.key => {
                if self.depth(hit, r.key) <= self.depth(hit, l.key) {
                    (Some(r), None)
                } else {
                    (None, Some(l))
                }
            }
            pair => pair,
        }
    }
    pub(super) fn retained_swipe_candidate(&self, hit: NodeKey) -> Option<NodeKey> {
        let (right, left) = self.retained_swipes(hit);
        right.or(left).map(|t| t.key)
    }
    pub(super) fn retained_contact_live(&self, contact: &RetainedContact) -> bool {
        [&contact.press, &contact.swipe, &contact.swipe_left]
            .into_iter()
            .flatten()
            .all(|old| {
                // A's stale text descendant may cease to be a hit in a later
                // A repaint. Keep its captured chain/barriers, but require the
                // selected action node and ancestors in the actual ACK witness.
                self.retained_captured_route(old.hit, old.kind)
                    .ok()
                    .flatten()
                    .is_some_and(|t| old.matches(&t))
            })
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    fn retained_picture_current(&self, key: NodeKey, picture: &Weak<()>) -> bool {
        self.host
            .content_region()
            .and_then(|region| {
                let node = self.host.kernel().node_by_key(key)?;
                self.brush.retained_action_node(region, node.id)
            })
            .is_some_and(|(current, _)| Weak::ptr_eq(picture, &Rc::downgrade(current)))
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(super) fn retained_contact_picture_current(&self, contact: &RetainedContact) -> bool {
        [&contact.press, &contact.swipe, &contact.swipe_left]
            .into_iter()
            .flatten()
            .all(|target| self.retained_picture_current(target.key, &target.picture))
    }
    pub(super) fn begin_retained_motion(&mut self, target: &Target, token: HoldToken) -> bool {
        if !self.host.has_hold(token)
            || token.node() != exact_kernel::motion::motion_node(target.key)
            || token.property() != Property::Translate
            || self.retained_binding(target).is_none()
        {
            return false;
        }
        self.retained_motion = Some(MotionPermit {
            key: target.key,
            token,
            picture: target.picture.clone(),
            phase: MotionPhase::Held,
        });
        true
    }
    pub(super) fn retained_motion_returned(&mut self, token: HoldToken) {
        let Some(permit) = self.retained_motion.as_mut().filter(|p| p.token == token) else {
            return;
        };
        // Called only after this exact token's successful end. No new hold or
        // observer callback can interleave with the scalar descriptor read.
        let engine = self.host.engine();
        if let Some(target) = engine
            .target(token.node(), Property::Translate)
            .filter(|_| engine.owns_return(token))
        {
            permit.phase = MotionPhase::Returning {
                target,
                spring: engine
                    .spring_descriptor(token.node(), Property::Translate)
                    .map(Box::new),
            };
        } else {
            self.retained_motion = None;
        }
    }
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", test))]
    pub(super) fn retire_retained_motion_picture(&mut self) {
        if self
            .retained_motion
            .as_ref()
            .is_some_and(|p| !self.retained_picture_current(p.key, &p.picture))
        {
            let permit = self.retained_motion.take().unwrap();
            // The Host rechecks exact Held/Returning serial ownership directly
            // before mutation; an identical foreign curve is left untouched.
            match self.host.snap_retained_motion(permit.token) {
                Ok(changed) => self.dirty |= changed,
                Err(error) => self.host.log(error),
            }
        }
    }
    /// The node `key`, if it still links to `href` as its captured picture
    /// has it: shown, with the same `href` and no `press` of its own.
    fn live_link(&self, key: NodeKey, href: &str) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let node = kernel.node_by_key(key)?;
        (self.display.allows(kernel, node.id)
            && node.props.link() == Some(href)
            && !self
                .host
                .runner()
                .handlers_of(node.id)
                .contains(&EventKind::Press))
        .then_some(node.id)
    }
    /// Follows the link `key` to `href` from a press on `from`, if the press,
    /// its commit and the blur it caused left the link standing: as captured,
    /// and enabled from `from` up, as a live press's link is. A press whose
    /// node is gone (`None`) is checked from the link.
    fn follow_retained_link(
        &mut self,
        key: NodeKey,
        from: Option<ViewId>,
        href: &str,
        now_ms: f64,
    ) -> bool {
        let Some(owner) = self.live_link(key, href) else {
            return false;
        };
        let from = from.unwrap_or(owner);
        if self.press_link(owner, from, href).href.is_none() {
            return false;
        }
        self.follow(from, href, now_ms);
        true
    }
    fn retained_binding(&self, target: &Target) -> Option<Rc<ActionBinding>> {
        let TargetAction::Binding {
            binding,
            enclosing_link,
        } = &target.action
        else {
            return None;
        };
        if enclosing_link
            .as_ref()
            .is_some_and(|link| link.href.upgrade().is_none())
        {
            return None;
        }
        let current = self
            .retained_captured_route(target.hit, target.kind)
            .ok()
            .flatten()?;
        target
            .matches(&current)
            .then(|| binding.upgrade())
            .flatten()
    }
    fn retained_link(&self, target: &Target) -> Option<Rc<str>> {
        let TargetAction::Link(href) = &target.action else {
            return None;
        };
        let current = self
            .retained_captured_route(target.hit, target.kind)
            .ok()
            .flatten()?;
        target.matches(&current).then(|| href.upgrade()).flatten()
    }
    fn prepare_retained_target(
        &mut self,
        target: &Target,
        held: Option<HoldToken>,
        now_ms: f64,
    ) -> Option<Rc<ActionBinding>> {
        let binding = self.retained_binding(target)?;
        let committed =
            self.host
                .advance_retained_input(target.key, &binding, target.kind, held, now_ms)?;
        if committed {
            if let Some(error) = self.after_commit() {
                self.host.log(error);
            }
        }
        // Recheck the acknowledged picture, ancestors and swipe policy as
        // well as the action arguments. Timers and their effects can change any.
        self.retained_binding(target)
    }
    pub(crate) fn retained_press(&mut self, hit: ViewId, now_ms: f64) -> Option<ViewId> {
        let key = self.host.kernel().node(hit)?.key;
        let target = self.retained_route(key, EventKind::Press).ok().flatten()?;
        self.retained_press_target(&target, now_ms)
    }
    pub(super) fn retained_press_target(&mut self, target: &Target, now_ms: f64) -> Option<ViewId> {
        match &target.action {
            TargetAction::Binding { enclosing_link, .. } => {
                let binding = self.prepare_retained_target(target, None, now_ms)?;
                let enclosing = match enclosing_link {
                    Some(link) => Some((link.key, link.href.upgrade()?)),
                    None => None,
                };
                let view = self.host.kernel().node_by_key(target.key)?.id;
                let press = self.press_event(true);
                match self
                    .host
                    .dispatch_retained(target.key, &binding, press, None)
                {
                    Ok(false) => return None,
                    Err(error) => self.host.log(error),
                    Ok(true) => {}
                }
                // The field the press leaves commits and blurs, as any focus change has it.
                if self.focus.is_some() {
                    if let Some(error) = self.set_focus(None, now_ms) {
                        self.host.log(error);
                    }
                    self.queue_collections();
                }
                if let Some(error) = self.after_commit() {
                    self.host.log(error);
                }
                if let Some((key, href)) = enclosing {
                    // The handler may have removed what was pressed.
                    let kernel = self.host.kernel();
                    let from = [target.hit, target.key]
                        .into_iter()
                        .find_map(|pressed| kernel.node_by_key(pressed))
                        .map(|node| node.id);
                    self.follow_retained_link(key, from, &href, now_ms);
                }
                Some(view)
            }
            TargetAction::Link(_) => {
                let href = self.retained_link(target)?;
                let committed = self
                    .host
                    .advance_retained_link_clock(target.key, &href, now_ms)?;
                if committed {
                    if let Some(error) = self.after_commit() {
                        self.host.log(error);
                    }
                }
                let mut href = self.retained_link(target)?;
                // Blur before navigating so destination `autofocus=true` is neither blocked
                // by a previously focused shell field nor immediately cleared after `follow`.
                if self.focus.is_some() {
                    if let Some(error) = self.set_focus(None, now_ms) {
                        self.host.log(error);
                    }
                    self.queue_collections();
                    href = self.retained_link(target)?;
                }
                let from = self.host.kernel().node_by_key(target.hit)?.id;
                self.follow_retained_link(target.key, Some(from), &href, now_ms)
                    .then_some(from)
            }
        }
    }
    /// The target's own swipe, `swiperight` or `swipeleft`.
    pub(super) fn retained_swipe_dispatch(
        &mut self,
        target: &Target,
        token: exact_motion::HoldToken,
        now_ms: f64,
    ) -> Result<bool, String> {
        let Some(binding) = self.prepare_retained_target(target, Some(token), now_ms) else {
            return Ok(false);
        };
        let event = match target.kind {
            EventKind::Swiperight => Event::Swiperight,
            EventKind::Swipeleft => Event::Swipeleft,
            _ => return Ok(false),
        };
        let accepted = self
            .host
            .dispatch_retained(target.key, &binding, event, Some(token));
        if accepted != Ok(false) {
            if let Some(error) = self.after_commit() {
                return Err(error);
            }
        }
        accepted
    }
}
