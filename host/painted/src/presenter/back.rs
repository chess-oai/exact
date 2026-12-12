//! System Back, in order (LLP 1115.001 D6; LLP 1115 D5, "Back is always
//! there"): the route's part of it, which is the rule the iOS host follows
//! (`NavigationBack.way`), over the same runner.
//!
//! From the navigation root's selected route, Back goes to the first of:
//!
//! 1. **the authored Back control**: an element of that route whose `id` is
//!    the root's `navigationBack`, that takes `press` and is enabled (the
//!    lowest view id among several). It is pressed. A route that declares
//!    one that does not resolve (disabled, or no `press`) refuses Back while
//!    there is a visit beneath it: the author's say;
//! 2. **the root's `navigate`**, with the location of the visit beneath, for
//!    a route that declares no control;
//! 3. **the runner's own `back`** of the router, only for a root with no
//!    `navigate` handler.
//!
//! With no navigation root, or no visit beneath and no control, nothing
//! takes it, and the shell leaves the app — except on Android, where Back at
//! the root of another declared tab returns to the first declared tab through
//! `navigate` or `select` after layers, authored controls and Android TV's
//! Escape target have nothing to take (LLP 1115.001 D6). A node that merely
//! has `id="back"` is not a Back control: the root names it.
//!
//! Who asks: Android's system Back (`canvas/keys.rs`), and on a desktop
//! (LLP 1115.000 D5.4) a mouse's back button and the keys a desktop goes
//! Back by ([`Presenter::back_key`]), whose default action it is. A mouse's
//! forward button goes Forward ([`Presenter::system_forward`], D5.5).
//!
//! Before the route come the soft keyboard, which Android closes itself, and
//! the top layer: an open menu or alert closes first (D6 step 2, D10;
//! `top.rs`), at the head of [`Presenter::system_back`]. On Android the
//! surface is a window of its own, so the system sends Back to it and the
//! shell says it was dismissed; this is the same step for a Back that
//! reaches the presenter. [`Presenter::back_goes`] is what the shell's
//! back callback is enabled by: the presenter tells the shell whenever it
//! changes (`requests.rs`, D5), so Back at the first screen is the system's.
use super::*;

/// How Back goes from the selected route.
#[derive(Debug, Clone, PartialEq)]
enum Back {
    /// Press this authored control.
    Press(ViewId),
    /// Deliver System Back from this visit to this navigation root's `navigate`.
    Navigate(ViewId, u64),
    /// The runner's `back` of the router, from this visit.
    Pop(u64),
    /// The route declares a Back control that does not resolve.
    Refused(ViewId),
}

/// The open Exact layers and the selected sheet, if the route presents one.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct BackLayers {
    pub(crate) route: bool,
    pub(crate) sheet: ViewId,
    pub(crate) stacked_sheets: Vec<ViewId>,
    pub(crate) popover: ViewId,
    pub(crate) menu: ViewId,
    menu_serial: u32,
    pub(crate) window: u32,
    opening: Vec<(i32, u32)>,
}

impl BackLayers {
    fn words(&self) -> Vec<i32> {
        let (active, id) = self.target();
        let mut out = vec![i32::from(self.route), active, id as i32];
        for &id in &self.stacked_sheets {
            out.extend([2, id as i32]);
        }
        for (kind, id) in [(3, self.popover), (4, self.menu), (5, self.window)]
            .into_iter()
            .chain(self.opening.iter().copied())
        {
            if id != 0 {
                out.extend([kind, id as i32]);
            }
        }
        out
    }

    fn target(&self) -> (i32, u32) {
        if let Some(&opening) = self.opening.last() {
            return opening;
        }
        let top_surface = [
            (self.window != 0).then_some((self.window, 5, self.window)),
            (self.menu != 0).then_some((self.menu_serial, 4, self.menu)),
            (self.popover != 0).then_some((self.popover, 3, self.popover)),
        ]
        .into_iter()
        .flatten()
        .max_by_key(|&(serial, kind, _)| (serial, kind));
        if let Some((_, kind, id)) = top_surface {
            (kind, id)
        } else if self.sheet != 0 {
            (2, self.sheet)
        } else if self.route {
            (1, 1)
        } else {
            (0, 0)
        }
    }

    #[cfg(any(target_os = "android", test))]
    pub(crate) fn takes(&self, kind: i32, id: ViewId) -> bool {
        self.target() == (kind, id)
    }
}

impl<D: DataSource> Presenter<D> {
    /// The navigation root that shows: the first node in tree order that
    /// carries `navigationBack` (lowering gives the first root with a
    /// `navigationKey` one, empty where the author named no control).
    /// Authored `inert` on the root does not hide it from Back delivery;
    /// `inert` applies to pressing controls (`authored_visibility`).
    pub(super) fn navigation_root(&self) -> Option<ViewId> {
        let kernel = self.host.kernel();
        if !kernel.has_prop(PropId::NavigationBack) {
            return None;
        }
        kernel
            .preorder_where(&self.host.runner().roots(), |_, props| {
                props.str(PropId::NavigationBack).is_some()
            })
            .into_iter()
            .find(|id| self.host.navigation_root_active(*id))
    }

    /// How Back goes from the selected route now, resolved at use.
    fn back(&self) -> Option<Back> {
        let kernel = self.host.kernel();
        let root = self.navigation_root()?;
        let node = kernel.node(root)?;
        let name = node.props.str(PropId::NavigationBack)?;
        let selected = node.props.str(PropId::NavigationKey)?;
        // The selected route: the route under the root (its child, or a
        // tabpanel's) whose key is the root's.
        let route = kernel
            .preorder_where(&[root], |_, props| {
                props.str(PropId::NavigationKey) == Some(selected)
            })
            .into_iter()
            .find(|id| *id != root)?;
        let within = |mut id: ViewId| loop {
            if id == route {
                break true;
            }
            match kernel.node(id).and_then(|n| n.parent) {
                Some(parent) => id = parent,
                None => break false,
            }
        };
        let declared: Vec<ViewId> = match name.is_empty() {
            true => Vec::new(),
            false => kernel
                .find_by_id(name)
                .iter()
                .filter_map(|key| kernel.node_by_key(*key))
                .map(|n| n.id)
                .filter(|id| within(*id))
                .collect(),
        };
        let control = declared
            .iter()
            .copied()
            .filter(|id| {
                // It hears `press`, or invokes something (a confirmation it asks first).
                let pressable = (self.host.runner().handlers_of(*id)).contains(&EventKind::Press)
                    || kernel
                        .node(*id)
                        .is_some_and(|n| exact_kernel::Invocation::of(kernel, &n).is_some());
                let disabled = kernel
                    .node(*id)
                    .is_some_and(|n| n.props.bool(PropId::Disabled) == Some(true));
                // A control its shell's bar stands for (the Up arrow's) is
                // still the route's own: only its route's state counts.
                pressable && !disabled && !self.host.authored_visibility(*id).1
            })
            .min();
        if let Some(control) = control {
            return Some(Back::Press(control));
        }
        let visit = selected.parse::<u64>().ok()?;
        self.host
            .runner()
            .location_beneath(visit)
            .filter(|location| !location.is_empty())?;
        if !declared.is_empty() {
            return Some(Back::Refused(route));
        }
        let hears = (self.host.runner().handlers_of(root)).contains(&EventKind::Navigate);
        Some(match hears {
            true => Back::Navigate(root, visit),
            false => Back::Pop(visit),
        })
    }

    /// Whether the key `name` (`KeyboardEvent.key`), with the modifiers held
    /// now, is one a desktop goes Back by (LLP 1115.000 D5.4): Alt+Left, as a
    /// browser and GTK's and Qt's apps take it, or a keyboard's own Back key
    /// (the web's `BrowserBack`, evdev's `KEY_BACK`) whatever is held.
    pub(crate) fn back_key(&self, name: &str) -> bool {
        let held = self.modifiers();
        name == "BrowserBack"
            || name == "ArrowLeft" && held.alt && !(held.shift || held.ctrl || held.meta)
    }

    /// The same for Forward (LLP 1115.000 D5.5): Alt+Right, or a keyboard's
    /// Forward key (`BrowserForward`, evdev's `KEY_FORWARD`).
    pub(crate) fn forward_key(&self, name: &str) -> bool {
        let held = self.modifiers();
        name == "BrowserForward"
            || name == "ArrowRight" && held.alt && !(held.shift || held.ctrl || held.meta)
    }

    /// A Back key's keydown, after the page's shortcuts: Back is its default
    /// action, as a browser's Alt+Left is, and a Forward key's is Forward. The `key` handlers at the focus
    /// and above hear it first, and one that prevents it keeps the key (an
    /// editor's own Alt+Left); a field's caret never takes it. A held key's
    /// repeats go back no further. With nowhere to go back to nothing
    /// happens: a desktop app is not left by its Back key.
    pub(crate) fn back_key_down(&mut self, name: &str, code: &str, repeat: bool, now_ms: f64) {
        self.defer_role_recovery(|p| p.back_key_down_inner(name, code, repeat, now_ms));
    }

    fn back_key_down_inner(&mut self, name: &str, code: &str, repeat: bool, now_ms: f64) {
        let kernel = self.host.kernel();
        // With nothing focused the root's handlers hear it (`key_event`).
        let hears = self.focus.is_none_or(|id| {
            self.display.allows(kernel, id)
                && kernel
                    .node(id)
                    .is_some_and(|n| !crate::surfaces::controls::disabled_control(&n))
        });
        if hears {
            let (error, prevented) = self.key_event(EventKind::Key, name, code, repeat, now_ms);
            if let Some(e) = error {
                eprintln!("exact: {e}");
            }
            if prevented {
                return;
            }
        }
        if !repeat && self.forward_key(name) {
            self.system_forward(now_ms);
        } else if !repeat {
            self.system_back(now_ms);
        }
    }

    /// Whether Back would go to the route now, as D6 orders it, and could
    /// take it away: no surface of the top layer takes it first and the
    /// route's Back control is not refused. The preview draws a pop within the
    /// selected stack (`stage/touch.rs`); cross-tab returns switch on release.
    pub(super) fn back_previewable(&self) -> bool {
        !self.surface_takes_back()
            && matches!(
                self.back(),
                Some(Back::Press(_) | Back::Navigate(..) | Back::Pop(_))
            )
    }

    /// Set Android's start-destination Back rule explicitly in unit tests.
    #[cfg(test)]
    pub(crate) fn serve_android_back(&mut self, enabled: bool) {
        self.requests.android_tab_back = enabled;
        self.back_changed();
    }

    /// Android Back at the root of another declared tab returns to the first
    /// declared tab (LLP 1115.001 D6), after layers, `self.back()` and
    /// Android TV's Escape target have nothing to take.
    fn tab_root_back(&self) -> Option<(ViewId, u64)> {
        if !self.requests.android_tab_back {
            return None;
        }
        let target = self.host.runner().tab_back_target()?;
        let root = self.navigation_root()?;
        let kernel = self.host.kernel();
        let node = kernel.node(root)?;
        if node.node_type == NodeType::WebView {
            return None;
        }
        let selected = node.props.str(PropId::NavigationKey)?;
        if selected.is_empty() {
            return None;
        }
        // A root with no keyed child routes renders the router directly
        // (`main navigationKey="app" navigate=follow`); use the runner's target.
        // With keyed child routes, require the selected route key to match the
        // router's visit so non-router modal routes stay out of tab-Back.
        let has_routes = kernel
            .preorder_where(&[root], |_, props| {
                props.str(PropId::NavigationKey).is_some()
            })
            .into_iter()
            .any(|id| id != root);
        if has_routes && selected.parse::<u64>().ok() != Some(target.from) {
            return None;
        }
        Some((root, target.from))
    }

    /// Whether system Back would be taken now: what a shell's back callback
    /// is enabled by, so that Back with nowhere to go leaves the app with
    /// the system's own animation (D6).
    pub fn back_goes(&mut self) -> bool {
        self.surface_takes_back()
            || self.back().is_some()
            || self.remote_back_target().is_some()
            || self.tab_root_back().is_some()
    }

    /// The first hosted view needs the current identities before it registers a callback.
    /// A replacement activity starts with the ordinary one-word Back request again.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn hosted_back(&mut self, notify: Option<fn(&[i32])>) {
        self.requests.back = None;
        self.requests.hosted_back = notify;
        self.requests.back_layers = None;
        self.back_changed();
    }

    /// Admit a layer on the reader's main thread before returning to the presenter.
    /// Asynchronous window and frame reports carry no dispatcher registrations.
    pub(super) fn update_hosted_back(&mut self) {
        let Some(notify) = self.requests.hosted_back else {
            return;
        };
        let layers = self.back_layers();
        if self.requests.back_layers.as_ref() != Some(&layers) {
            notify(&layers.words());
            self.requests.back_layers = Some(layers);
        }
    }

    /// A replacement requests its own callback before closing the old surface. A blur
    /// handler during that close can itself request a presentation.
    pub(super) fn request_back_layer(&mut self, kind: i32) -> Option<u32> {
        self.requests.hosted_back?;
        let serial = self.next_surface_serial();
        self.requests.opening_back_layers.push((kind, serial));
        self.update_hosted_back();
        Some(serial)
    }

    pub(super) fn resolve_back_layer(&mut self, request: Option<u32>) {
        if let Some(serial) = request {
            let opening = self.requests.opening_back_layers.pop();
            debug_assert_eq!(opening.map(|(_, id)| id), Some(serial));
        }
        self.update_hosted_back();
    }

    pub(crate) fn back_layers(&mut self) -> BackLayers {
        let route = self.back().is_some()
            || self.remote_back_target().is_some()
            || self.tab_root_back().is_some();
        let (stacked_sheets, selected) = self.back_sheets();
        let sheet = selected.filter(|_| route);
        debug_assert!(self.menu.is_none() || self.top.menu_serial != 0);
        BackLayers {
            route,
            sheet: sheet.unwrap_or_default(),
            stacked_sheets,
            popover: self.dismissible_alert().map_or(0, |open| open.serial),
            menu: self.menu.unwrap_or_default(),
            menu_serial: self.menu.map_or(0, |_| self.top.menu_serial),
            window: if self.manual_surface() {
                0
            } else {
                self.surface().map_or(0, |window| window.serial)
            },
            opening: self.requests.opening_back_layers.clone(),
        }
    }

    /// Whether an open surface of the top layer hears Back: not a manual
    /// popover, whose page keeps Back (HTML: it has no close watcher).
    fn surface_takes_back(&self) -> bool {
        self.menu.is_some() || self.shape_surface_open() || self.alert_takes_back()
    }

    /// The agent's `back` (LLP 1116.006 D4): system Back, as a desktop's
    /// Back key takes it, answered with what it went to: `dialog` while a
    /// surface of the top layer is open (the web driver's word), else
    /// `route`, and why, when the surface stayed open or the route's Back
    /// control refused it (journaled, as a key's is). `None` with nowhere
    /// to go back to.
    pub(crate) fn agent_back(&mut self, now_ms: f64) -> Option<serde_json::Value> {
        self.live_painted_menu();
        let (what, refused) = if self.surface_takes_back() {
            debug_assert!(self.requests.opening_back_layers.is_empty());
            let target = self.back_layers().target();
            self.system_back(now_ms);
            let stayed_open = match target {
                (3, alert) => self.alerts.iter().any(|a| a.serial == alert),
                (4, menu) => self.menu == Some(menu),
                (5, window) => self.surface_mark().0 == Some(window),
                _ => unreachable!("a surface takes Back"),
            };
            let reason = "the surface stayed open: its closedby is \"none\", it is a manual \
                          popover, or a `cancel` handler prevented the close";
            ("dialog", stayed_open.then_some(reason))
        } else if let Some(back) = self.back() {
            let refused = matches!(back, Back::Refused(_));
            self.system_back(now_ms);
            (
                "route",
                refused.then_some(
                    "the route's navigationBack control is disabled or has no press handler",
                ),
            )
        } else if self.remote_back_target().is_some() || self.tab_root_back().is_some() {
            self.system_back(now_ms);
            ("route", None)
        } else {
            return None;
        };
        let mut answer = serde_json::json!({ "back": what, "delivery": "platform" });
        if let Some(why) = refused {
            answer["refused"] = why.into();
        }
        Some(answer)
    }

    /// System Back at `now_ms`: whether the app took it. `false` is the
    /// shell's to act on (Android finishes the activity).
    pub fn system_back(&mut self, now_ms: f64) -> bool {
        self.system_back_with(now_ms, false)
    }

    pub(super) fn system_back_with(&mut self, now_ms: f64, pointer: bool) -> bool {
        self.advance_overdue(now_ms);
        // D6 step 2: an open select's menu, or an open surface of the top
        // layer (D10), closes before any route is asked, where its own rule
        // lets Back close it.
        self.live_painted_menu();
        if self.alert_above_surface() {
            return self.alert_close_request(now_ms);
        }
        if self.close_painted_menu() || self.dismiss_surface(now_ms) {
            return true;
        }
        self.route_back(now_ms, pointer)
    }

    /// A stale callback may finish its own preview, but cannot start or move another layer's.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn dispatched_progress(
        &mut self,
        kind: i32,
        id: ViewId,
        phase: i32,
        progress: f32,
        edge: i32,
        now_ms: f64,
    ) -> bool {
        if !self.back_layers().takes(kind, id) {
            if self.back_previewing() {
                self.back_progress(2, 0.0, edge, now_ms);
            }
            return false;
        }
        if phase != 0 && !self.back_previewing() {
            return false;
        }
        self.back_progress(phase, progress, edge, now_ms)
    }

    /// Commit only the callback AndroidX selected. The reader and presenter run on different
    /// threads, so a layer can disappear between receiving Back and executing it.
    #[cfg(any(target_os = "android", test))]
    pub(crate) fn dispatched_back(&mut self, kind: i32, id: ViewId, now_ms: f64) -> i32 {
        let layers = self.back_layers();
        if !layers.takes(kind, id) {
            if self.back_previewing() {
                self.back_progress(2, 0.0, 0, now_ms);
            }
            // Redispatch on the reader with the targets this turn observed.
            self.update_hosted_back();
            return -1;
        }
        let taken = match kind {
            1 | 2 => self.route_back(now_ms, false),
            3 => self.alert_close_request(now_ms),
            4 => self.close_painted_menu(),
            5 => self.dismiss_shape_surface(now_ms),
            _ => unreachable!(),
        };
        i32::from(taken)
    }

    fn route_back(&mut self, now_ms: f64, pointer: bool) -> bool {
        let Some(back) = self.back() else {
            // A TV's remote has no Escape key: its Back is one (LLP 1115.001.003 D3).
            if self.remote_back(now_ms) {
                return true;
            }
            let Some((root, visit)) = self.tab_root_back() else {
                return false;
            };
            let error = self.not_the_persons(|p| {
                p.host
                    .host_tab_back(root, visit, now_ms)
                    .or(p.after_commit())
            });
            if let Some(error) = error {
                self.host.log(error);
            }
            self.stage_back_done(now_ms);
            return true;
        };
        let error = match back {
            Back::Press(control) => {
                self.activate_with(control, now_ms, pointer);
                None
            }
            // A Back by the root's `navigate` or a pop starts no work of the person's (LLP 1123
            // D6); the authored control's press above is theirs
            Back::Navigate(root, visit) => self.not_the_persons(|p| {
                (p.host)
                    .host_back_navigate(root, visit, now_ms)
                    .or(p.after_commit())
            }),
            Back::Pop(visit) => self.not_the_persons(|p| match p.host.host_back(visit, now_ms) {
                Ok(_) => p.after_commit(),
                Err(error) => Some(error),
            }),
            Back::Refused(route) => {
                self.host.log(
                    "system Back refused: the route's navigationBack control is disabled or has no press handler",
                );
                self.dispatch_modal_route_cancel(route, now_ms);
                None
            }
        };
        if let Some(error) = error {
            self.host.log(error);
        }
        self.stage_back_done(now_ms);
        true
    }

    /// The selected route when its declared Back control currently refuses Back.
    pub(super) fn route_back_refused(&self) -> Option<ViewId> {
        match self.back() {
            Some(Back::Refused(route)) => Some(route),
            _ => None,
        }
    }

    /// Dispatches `Event::Cancel` on a presented route (`modal`, `popover`,
    /// `fullscreen`) whose dismissal attempt was refused.
    pub(super) fn dispatch_modal_route_cancel(&mut self, route: ViewId, now_ms: f64) {
        let presented = self.host.kernel().node(route).is_some_and(|n| {
            matches!(
                n.props.str(PropId::NavigationPresentation),
                Some("modal" | "popover" | "fullscreen")
            )
        });
        if !presented
            || !self
                .host
                .runner()
                .handlers_of(route)
                .contains(&EventKind::Cancel)
        {
            return;
        }
        let error = self
            .host
            .dispatch_at(route, Event::Cancel, now_ms)
            .or_else(|| self.after_commit());
        if let Some(error) = error {
            self.host.log(error);
        }
    }

    /// The platform's Forward (LLP 1115.000 D5.5): to the location Back
    /// left on the selected stack ([`Runner::location_ahead`]), delivered
    /// as the web host delivers a browser's Forward (LLP 1038 D7): to the
    /// navigation root's `navigate`, else by the runner's own `go`. Whether
    /// it went: not with nothing ahead, nor while a surface of the top
    /// layer is open, which Forward does not close.
    pub fn system_forward(&mut self, now_ms: f64) -> bool {
        self.advance_overdue(now_ms);
        if self.surface_takes_back() {
            return false;
        }
        if self.host.runner().location_ahead().is_none() {
            return false;
        }
        let Some(root) = self.navigation_root() else {
            return false;
        };
        // A Forward starts no work of the person's, as a Back by the root's `navigate` (LLP 1123 D6)
        let error =
            self.not_the_persons(|p| p.host.host_forward(root, now_ms).or(p.after_commit()));
        if let Some(error) = error {
            self.host.log(error);
        }
        true
    }
}

#[cfg(test)]
#[path = "back_tests.rs"]
mod tests;

#[cfg(test)]
mod duplicate_url_tests {
    use super::*;

    #[test]
    fn system_back_pops_duplicate_url_after_push_and_replace() {
        let src = r#"routes nav
  home "/"
    detail "/detail"
component App
  derive d = depth(nav)
  derive topId = top(nav).id
  action pushDetail
    nav = push(nav, "/detail")
  action replaceHome
    nav = replace(nav, "/")
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text `${e.id}:${e.url}`
      button press=pushDetail testId="push"
        text "Push"
      button press=replaceHome testId="replace"
        text "Replace"
"#;
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(src),
            (),
            (400., 600.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let tap = |p: &mut Presenter<()>, test_id: &str| {
            let k = p.host().kernel();
            let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
            p.dispatch_press(id, 0., false);
        };
        let derive_num = |p: &Presenter<()>, name: &str| match p.host().runner().derive(name) {
            Some(exact_runner::Value::Number(n)) => *n,
            other => panic!("derive {name}: {other:?}"),
        };
        let root_id = derive_num(&p, "topId");
        assert!(!p.back_goes());
        tap(&mut p, "push");
        tap(&mut p, "replace");
        assert_eq!(derive_num(&p, "d"), 2.0);
        assert_ne!(derive_num(&p, "topId"), root_id);
        assert!(p.back_goes(), "Back enabled with two visits on stack");

        assert!(p.system_back(10.), "System Back handled by route navigate");
        assert_eq!(
            derive_num(&p, "d"),
            1.0,
            "System Back popped the duplicate top visit"
        );
        assert_eq!(derive_num(&p, "topId"), root_id);
        assert!(!p.back_goes(), "Back disabled once back at the root visit");
    }

    fn boot_android(src: &str) -> Presenter<()> {
        let (mut p, error) = Presenter::boot_with(
            &crate::test_plan(src),
            (),
            (400., 600.),
            1.,
            std::path::PathBuf::new(),
            crate::presenter::PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        p.serve_android_back(true);
        p
    }

    fn tap_id(p: &mut Presenter<()>, test_id: &str) {
        let k = p.host().kernel();
        let id = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id;
        p.dispatch_press(id, 0., false);
    }

    /// Shape 1 (#3187): a direct-router root (`main navigationKey="app" navigate=follow`)
    /// with no keyed child routes uses the runner's tab-Back target.
    #[test]
    fn android_tab_back_handles_direct_router_root_without_child_routes() {
        let src = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
component App
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey="app" navigate=follow width="100%" height="100%"
      text top(nav).url testId="url"
      button press=pick("history") testId="go-history"
        text "History"
"#;
        let mut p = boot_android(src);
        assert!(!p.back_goes(), "first tab root leaves");
        tap_id(&mut p, "go-history");
        assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
        assert!(p.back_goes(), "direct-router root enables Android tab-Back");
        assert!(
            !p.back_previewable(),
            "cross-tab return does not draw a single-stack pop preview"
        );
        assert!(p.system_back(10.));
        assert_eq!(p.host().runner().selected_tab().as_deref(), Some("today"));
        assert!(!p.back_goes(), "back on first tab root disables Back");
    }

    /// Shape 2 (#3187): `inert=true` on `main` while saving still resolves Back
    /// delivery against `main` so `navigate` can keep the tab, while `inert`
    /// still prevents pressing an authored Back control.
    #[test]
    fn android_tab_back_delivers_to_inert_main_while_blocking_inert_controls() {
        let src = r#"routes nav
  tab today "/"
    detail "/detail"
  tab history "/history"
component App
  state saving = false
  state backCalls = 0
  state pressedBack = 0
  action pick(name: string)
    nav = select(nav, name)
  action pushDetail
    nav = push(nav, "/detail")
  action toggleSaving
    saving = not saving
  action pressBack
    pressedBack = pressedBack + 1
    nav = back(nav)
  action follow(url: string)
    backCalls = backCalls + 1
    if not saving
      nav = go(nav, url)
  view
    main inert=saving navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0
          text e.url
          if e.name == "detail"
            button id="back" press=pressBack testId="back-btn"
              text "Back"
      button press=pick("history") testId="go-history"
        text "History"
      button press=pushDetail testId="push-detail"
        text "Detail"
      button press=toggleSaving testId="toggle-saving"
        text "Save"
"#;
        let slot_num = |p: &Presenter<()>, name: &str| match p.host().runner().slot(name) {
            Some(exact_runner::Value::Number(n)) => *n,
            other => panic!("slot {name}: {other:?}"),
        };

        // At History's root with `inert=true`: Back delivers to `navigate` which keeps History.
        let mut p = boot_android(src);
        tap_id(&mut p, "go-history");
        tap_id(&mut p, "toggle-saving");
        assert!(p.back_goes(), "inert main still enables tab-Back delivery");
        assert!(p.system_back(10.), "Back delivered instead of leaving app");
        assert_eq!(slot_num(&p, "backCalls"), 1.0);
        assert_eq!(
            p.host().runner().selected_tab().as_deref(),
            Some("history"),
            "navigate kept History while saving"
        );

        // On a pushed route with an authored Back control and `inert=true`: control is NOT pressed.
        let mut q = boot_android(src);
        tap_id(&mut q, "push-detail");
        tap_id(&mut q, "toggle-saving");
        assert!(q.back_goes());
        assert!(q.system_back(10.));
        assert_eq!(
            slot_num(&q, "pressedBack"),
            0.0,
            "inert Back control must not be pressed"
        );
        assert_eq!(
            slot_num(&q, "backCalls"),
            0.0,
            "declared Back control refuses rather than bypassing to navigate"
        );
    }

    /// Shape 3 (#3187): inline `go(nav, "/history")` and `derive stay = go(nav, "/history")`
    /// behave identically during tab-Back when both tabs share the `"/history"` URL.
    #[test]
    fn android_tab_back_matches_inline_and_derived_go_when_tabs_share_url() {
        let make = |use_derive: bool| {
            let (derive_line, assign_line) = if use_derive {
                (
                    "  derive stay = go(nav, \"/history\")\n",
                    "      nav = stay",
                )
            } else {
                ("", "      nav = go(nav, \"/history\")")
            };
            format!(
                r#"routes nav
  tab today "/"
  tab history "/history"
component App
{derive_line}  action openSharedOnToday
    nav = push(nav, "/history")
  action pick(name: string)
    nav = select(nav, name)
  action follow(url: string)
    if url == "/history"
{assign_line}
  view
    main navigationKey=`${{top(nav).id}}` navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${{e.id}}` position="absolute" inset=0
          text e.url
      button press=openSharedOnToday testId="push-shared"
        text "Shared"
      button press=pick("history") testId="go-history"
        text "History"
"#
            )
        };
        for use_derive in [false, true] {
            let mut p = boot_android(&make(use_derive));
            tap_id(&mut p, "push-shared");
            tap_id(&mut p, "go-history");
            assert_eq!(p.host().runner().selected_tab().as_deref(), Some("history"));
            assert!(p.system_back(10.), "use_derive={use_derive}");
            assert_eq!(
                p.host().runner().selected_tab().as_deref(),
                Some("today"),
                "use_derive={use_derive}: both inline and derive go(nav, \"/history\") select first tab"
            );
        }
    }

    #[test]
    fn agent_back_on_android_tv_presses_escape_shortcut_at_route_root() {
        let mut p = boot_android(
            r#"routes nav
  home "/"
component App
  state escaped = 0
  action onEscape
    escaped = escaped + 1
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      button "Close" press=onEscape aria-keyshortcuts="Escape" testId="esc" width=100 height=40
"#,
        );
        let device = Device {
            night: false,
            font_scale: 1.0,
            orientation: None,
            screen_reader: exact_runner::ScreenReader::Unknown,
            locale: "en-US".into(),
            rtl: false,
            hour24: false,
            reduced_motion: false,
            bold_text: false,
            high_contrast: false,
            touch: false,
            tv: true,
            touch_slop: 8.0,
            dates: String::new(),
            format_locale: String::new(),
        };
        assert!(p.set_device(&device).is_none());
        p.boxes();
        let reply = p
            .agent_back(10.)
            .expect("TV agent_back must take route-root Escape shortcut");
        assert_eq!(reply["back"], "route");
        assert!(reply.get("refused").is_none());
        assert_eq!(
            p.host().runner().slot("escaped"),
            Some(&exact_runner::Value::Number(1.))
        );
    }
}
