use super::{DataSource, Event, EventKind, Runner, ViewId};
use exact_kernel::PropId;

impl Event {
    /// Decode a DOM focus event: `<bytes>:<target>`, then `0` with no
    /// related element, `1<id>` for one outside the listening node and
    /// `2<id>` for one inside it. The byte length keeps arbitrary UTF-8 ids,
    /// including newlines, unambiguous; the related element's mark admits no
    /// `within` without one.
    pub fn focus_payload(entering: bool, payload: &str) -> Option<Self> {
        let (len, rest) = payload.split_once(':')?;
        let len = len.parse::<usize>().ok()?;
        let target = rest.get(..len)?.to_owned();
        let (related_target, within) = match rest.get(len..)? {
            "0" => (None, false),
            rest => match rest.split_at_checked(1)? {
                ("1", id) => (Some(id.to_owned()), false),
                ("2", id) => (Some(id.to_owned()), true),
                _ => return None,
            },
        };
        Some(if entering {
            Self::Focusin {
                target,
                related_target,
                within,
            }
        } else {
            Self::Focusout {
                target,
                related_target,
                within,
            }
        })
    }
}

impl<D: DataSource> Runner<D> {
    /// The next view on an event's path: a moved view's declaration parent
    /// (LLP 1013.002 D1), else its kernel parent.
    pub(super) fn event_parent(&self, view: ViewId) -> Option<ViewId> {
        (self.tree.as_ref().and_then(|t| t.declared_parent(view)))
            .or_else(|| self.kernel.node(view).and_then(|n| n.parent))
    }

    pub(super) fn capture_blur_focus(&self, target: ViewId) -> super::super::FocusPath {
        let mut path = Vec::new();
        let mut at = Some(target);
        while let Some(id) = at {
            if let Some((node, frames)) = self.find(id) {
                path.push((id, node, frames));
            }
            at = self.event_parent(id);
        }
        path
    }

    pub(super) fn finish_blur_focus(&mut self, target: ViewId, mut path: super::super::FocusPath) {
        // Chrome builds focusout's path after blur. Only the detached subtree
        // survives here; connected handlers still resolve through the live tree.
        if let Some(end) = path
            .iter()
            .position(|(id, _, _)| self.kernel.node(*id).is_some())
        {
            path.truncate(end);
        }
        path.retain(|(_, node, _)| {
            self.plan
                .node(*node)
                .handlers
                .iter()
                .any(|h| self.plan.handler(h).event == EventKind::Focusout)
        });
        if !path.is_empty() {
            self.detached_focus.push((target, path));
        }
    }

    pub(super) fn detached_focus_target(&self, view: ViewId) -> Option<ViewId> {
        self.detached_focus
            .iter()
            .find_map(|(target, path)| path.iter().any(|(id, _, _)| *id == view).then_some(*target))
    }

    pub(super) fn take_detached_focus(
        &mut self,
        view: ViewId,
    ) -> Option<(super::NodesId, Vec<crate::vm::Frame>)> {
        let group = self
            .detached_focus
            .iter()
            .position(|(_, path)| path.iter().any(|(id, _, _)| *id == view))?;
        let path = &mut self.detached_focus[group].1;
        let index = path.iter().position(|(id, _, _)| *id == view)?;
        let (_, node, frames) = path.drain(..=index).next_back()?;
        if path.is_empty() {
            self.detached_focus.remove(group);
        }
        Some((node, frames))
    }

    /// Whether `related` is `listener` or inside it on the event path as the
    /// tree stands now: DOM's `currentTarget.contains(relatedTarget)`, along
    /// declarations (LLP 1013.002 D1). A removed node is inside nothing.
    pub fn focus_within(&self, listener: ViewId, related: Option<ViewId>) -> bool {
        let Some(related) = related.filter(|&id| self.kernel.node(id).is_some()) else {
            return false;
        };
        std::iter::successors(Some(related), |&id| self.event_parent(id)).any(|id| id == listener)
    }

    /// Whether `event` at `view` is a focus-loss event (`blur` on the control
    /// or bubbling `focusout` on it or an ancestor) that must not spend the
    /// `input -> change` pairing (`own_input`) when `input` disabled the control.
    pub(super) fn keeps_own_input(&self, view: ViewId, event: &Event) -> bool {
        let Some(own) = self.own_input else {
            return false;
        };
        match event {
            Event::Blur => view == own,
            Event::Focusout { .. } => self.focus_within(view, Some(own)),
            _ => false,
        }
    }

    /// Snapshot a bubbling path before any handler can change the tree. A
    /// host that runs handlers before it dispatches one of these events
    /// reads its `within` again with [`Runner::focus_heard`].
    pub fn focus_bubble(
        &self,
        target: ViewId,
        related: Option<ViewId>,
        entering: bool,
    ) -> Vec<(ViewId, Event)> {
        let kernel = self.kernel();
        let name =
            |id| (kernel.node(id)).map(|node| node.props.str(PropId::Id).unwrap_or("").to_owned());
        let Some(target_name) = name(target) else {
            return Vec::new();
        };
        let related_name = related.and_then(name);
        let kind = if entering {
            EventKind::Focusin
        } else {
            EventKind::Focusout
        };
        let mut path = Vec::new();
        let mut at = Some(target);
        while let Some(id) = at {
            if self.handlers_of(id).contains(&kind) {
                let target = target_name.clone();
                let related_target = related_name.clone();
                let within = self.focus_within(id, related);
                let event = if entering {
                    Event::Focusin {
                        target,
                        related_target,
                        within,
                    }
                } else {
                    Event::Focusout {
                        target,
                        related_target,
                        within,
                    }
                };
                path.push((id, event));
            }
            at = self.event_parent(id);
        }
        path
    }

    /// `event`, as `listener` hears it now. A focus event's `within` is read
    /// again, because a handler before it (a `blur` that removes the field
    /// focus leaves) can remove or move `related`, the node on its other
    /// side: the DOM reads `contains` as the event reaches each listener.
    pub fn focus_heard(
        &self,
        listener: ViewId,
        mut event: Event,
        related: Option<ViewId>,
    ) -> Event {
        if let Event::Focusin {
            related_target,
            within,
            ..
        }
        | Event::Focusout {
            related_target,
            within,
            ..
        } = &mut event
        {
            *within = related_target.is_some() && self.focus_within(listener, related);
        }
        event
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, ViewId};

    #[test]
    fn blur_retains_detached_focusout_binding_and_its_scope() {
        let source = r#"component App
  state shown = true
  state log = ""
  action remove
    shown = false
  action left(label: string, e: FocusEvent)
    log = `${log}${label}:${e.target};`
  view
    column
      if shown
        for label in ["wrapper"] key=label
          column focusout=left(label) testId="wrapper"
            input blur=remove testId="a"
      input testId="c" focus=remove
      text log testId="log"
"#;
        let mut r = super::Runner::boot(
            contract::compile(source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        let id = |r: &super::Runner<()>, name| {
            let k = r.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        let a = id(&r, "a");
        let wrapper = id(&r, "wrapper");
        r.dispatch(a, Event::Blur).unwrap();
        assert!(r.kernel().node(wrapper).is_none());
        r.dispatch(id(&r, "c"), Event::Focus).unwrap();
        let event = Event::Focusout {
            target: "a".into(),
            related_target: Some("b".into()),
            within: false,
        };
        r.dispatch(wrapper, event.clone()).unwrap();
        assert_eq!(
            r.kernel()
                .node(id(&r, "log"))
                .unwrap()
                .props
                .str(exact_kernel::PropId::Text),
            Some("wrapper:a;")
        );
        assert!(
            r.dispatch(wrapper, event).is_err(),
            "a detached binding is consumed once"
        );
    }

    #[test]
    fn nested_blurs_keep_independent_outgoing_scopes() {
        for stop in [false, true] {
            let source = format!(
                r#"component App
  state first = true
  state second = true
  state log = ""
  action removeFirst
    first = false
  action removeSecond
    second = false
  action left(label: string)
    log = `${{log}}${{label}};`
    {}
  view
    column
      if first
        column focusout=left("outer") testId="outer"
          column focusout=left("first") testId="first"
            input blur=removeFirst testId="a"
      if second
        column focusout=left("second") testId="second"
          input blur=removeSecond testId="b"
      text log testId="log"
"#,
                if stop { "stopPropagation()" } else { "" }
            );
            let mut r = super::Runner::boot(
                contract::compile(&source).unwrap(),
                (),
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let id = |r: &super::Runner<()>, name| {
                let k = r.kernel();
                k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
            };
            let first = id(&r, "first");
            let second = id(&r, "second");
            let outer = id(&r, "outer");
            r.dispatch(id(&r, "a"), Event::Blur).unwrap();
            r.dispatch(id(&r, "b"), Event::Blur).unwrap();
            let event = Event::Focusout {
                target: String::new(),
                related_target: None,
                within: false,
            };
            r.dispatch(second, event.clone()).unwrap();
            r.dispatch(first, event.clone()).unwrap();
            if !stop {
                r.dispatch(outer, event).unwrap();
            }
            assert_eq!(
                r.kernel()
                    .node(id(&r, "log"))
                    .unwrap()
                    .props
                    .str(exact_kernel::PropId::Text),
                Some(if stop {
                    "second;first;"
                } else {
                    "second;first;outer;"
                })
            );
            assert!(
                r.detached_focus.is_empty(),
                "finished or stopped events release their scopes"
            );
        }
    }

    /// #2782: each listener on the bubbling path hears whether the other
    /// element is it or inside it, along declaration paths (LLP 1013.002
    /// D1), though no node involved has an `id`.
    #[test]
    fn within_is_each_listeners_own_answer_on_the_declaration_path() {
        let source = r#"component App
  state log = ""
  state showB = true
  action heard(e: FocusEvent)
    log = `${log}${e.within};`
  action hideB
    showB = false
  view
    column
      column focusin=heard focusout=heard testId="outer"
        column focusin=heard focusout=heard testId="inner"
          input testId="a"
          if showB
            input testId="b" blur=hideB
        input testId="c"
        column id="dest" testId="dest"
      input testId="d"
      column focusin=heard focusout=heard testId="declared"
        column portal="dest" testId="mover"
          input testId="m"
        input testId="e"
      text log testId="log"
"#;
        let mut r = super::Runner::boot(
            contract::compile(source).unwrap(),
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        fn id(r: &super::Runner<()>, name: &str) -> ViewId {
            let k = r.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        }
        let [outer, inner, declared] = ["outer", "inner", "declared"].map(|n| id(&r, n));
        let mover = id(&r, "mover");
        assert_eq!(r.kernel().node(mover).unwrap().parent, Some(id(&r, "dest")));
        assert_eq!(r.declared_parent(mover), Some(declared));
        let heard = |r: &super::Runner<()>, target, related: Option<&str>, entering| {
            let events = r.focus_bubble(id(r, target), related.map(|n| id(r, n)), entering);
            (events.into_iter())
                .map(|(view, event)| {
                    assert_eq!(matches!(event, Event::Focusin { .. }), entering);
                    let (Event::Focusin {
                        target,
                        related_target,
                        within,
                    }
                    | Event::Focusout {
                        target,
                        related_target,
                        within,
                    }) = event
                    else {
                        unreachable!()
                    };
                    assert_eq!(target, "", "no node has an id");
                    assert_eq!(related_target.as_deref(), related.map(|_| ""));
                    (view, within)
                })
                .collect::<Vec<_>>()
        };
        for entering in [false, true] {
            // Between two children of `inner`: both wrappers hold it.
            assert_eq!(
                heard(&r, "a", Some("b"), entering),
                [(inner, true), (outer, true)]
            );
            // Out of `inner` but not `outer`.
            assert_eq!(
                heard(&r, "a", Some("c"), entering),
                [(inner, false), (outer, true)]
            );
            assert_eq!(heard(&r, "c", Some("a"), entering), [(outer, true)]);
            // Out of both, and from or to no element.
            assert_eq!(
                heard(&r, "a", Some("d"), entering),
                [(inner, false), (outer, false)]
            );
            assert_eq!(
                heard(&r, "a", None, entering),
                [(inner, false), (outer, false)]
            );
            // A mover shown in `outer` is inside its declaration, not `outer`.
            assert_eq!(heard(&r, "m", Some("e"), entering), [(declared, true)]);
            assert_eq!(heard(&r, "m", Some("c"), entering), [(declared, false)]);
            assert_eq!(heard(&r, "c", Some("m"), entering), [(outer, false)]);
        }
        // A related node already removed is none.
        let gone = r.focus_bubble(id(&r, "a"), Some(ViewId::MAX), false);
        assert_eq!(gone.len(), 2);
        for (_, event) in gone {
            let none = Event::Focusout {
                target: String::new(),
                related_target: None,
                within: false,
            };
            assert_eq!(event, none);
        }
        // The action reads each listener's own answer.
        for (view, event) in r.focus_bubble(id(&r, "a"), Some(id(&r, "c")), false) {
            r.dispatch(view, event).unwrap();
        }
        assert_eq!(
            (r.kernel().node(id(&r, "log")).unwrap().props).str(exact_kernel::PropId::Text),
            Some("false;true;")
        );
        // A `blur` that removes the node focus leaves runs before `focusin`:
        // as the event reaches each listener, that node is inside nothing,
        // though it keeps the name it had when focus moved.
        let (a, b) = (id(&r, "a"), id(&r, "b"));
        let incoming = r.focus_bubble(a, Some(b), true);
        assert!(incoming
            .iter()
            .all(|(_, event)| matches!(event, Event::Focusin { within: true, .. })));
        r.dispatch(b, Event::Blur).unwrap();
        assert!(r.kernel().node(b).is_none());
        for (view, event) in incoming {
            let heard = r.focus_heard(view, event, Some(b));
            let none_inside = Event::Focusin {
                target: String::new(),
                related_target: Some(String::new()),
                within: false,
            };
            assert_eq!(heard, none_inside);
        }
    }

    #[test]
    fn focus_wire_preserves_utf8_ids_an_empty_related_id_and_within() {
        assert_eq!(
            Event::focus_payload(true, "3:é\n1"),
            Some(Event::Focusin {
                target: "é\n".into(),
                related_target: Some("".into()),
                within: false,
            }),
        );
        assert_eq!(
            Event::focus_payload(false, "1:a2"),
            Some(Event::Focusout {
                target: "a".into(),
                related_target: Some("".into()),
                within: true,
            }),
        );
        assert_eq!(
            Event::focus_payload(false, "0:0"),
            Some(Event::Focusout {
                target: "".into(),
                related_target: None,
                within: false,
            }),
        );
        for refused in ["4:é\n1", "1:a", "1:a3b", "1:a0b", "1:aéb"] {
            assert!(Event::focus_payload(true, refused).is_none(), "{refused}");
        }
    }

    #[test]
    fn select_change_after_own_input_allows_cleared_value_and_survives_disabled_blur() {
        let boot = |source: &str| {
            crate::Runner::boot(
                contract::compile(source).unwrap(),
                (),
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap()
        };
        let id = |r: &crate::Runner<()>, name: &str| {
            let key = r.kernel().find_by_id(name)[0];
            r.kernel().node_by_key(key).unwrap().id
        };
        let source = r#"component App
  state pick = "a"
  state off = false
  state log = ""
  action on_input(v: string)
    pick = ""
    off = true
    log = `${log}i:${v} `
  action on_change(v: string)
    log = `${log}c:${v} `
  action on_blur
    log = `${log}blur `
  action on_out
    log = `${log}out `
  view
    box focusout=on_out
      select id="pick" value=pick disabled=off input=on_input change=on_change blur=on_blur
        option "A" value="a"
        option "B" value="b"
"#;
        let mut r = boot(source);
        let pick = id(&r, "pick");
        let parent = r.kernel().node(pick).unwrap().parent.unwrap();

        // A standalone `change("")` with no option `""` is still refused.
        assert!(r.dispatch(pick, Event::Change("".into())).is_err());

        // `input` clears `pick` to `""` (no matching option) and disables the select;
        // `blur` and bubbling `focusout` on the parent do not spend `own_input`.
        r.dispatch(pick, Event::Input("b".into())).unwrap();
        r.dispatch(pick, Event::Blur).unwrap();
        r.dispatch(
            parent,
            Event::Focusout {
                target: "pick".into(),
                related_target: None,
                within: false,
            },
        )
        .unwrap();
        r.dispatch(pick, Event::Change("".into())).unwrap();
        assert_eq!(
            r.slot("log").and_then(exact_plan::Value::as_str),
            Some("i:b blur out c: ")
        );

        // Once consumed by `change`, a second `change("")` is refused again.
        assert!(r.dispatch(pick, Event::Change("".into())).is_err());

        // Unrelated non-option bound value also permits web-style empty `change("")`.
        let web_source = r#"component App
  state pick = "a"
  state log = ""
  action on_input(v: string)
    pick = "missing"
    log = `${log}i:${v} `
  action on_change(v: string)
    log = `${log}c:${v} `
  view
    select id="pick" value=pick input=on_input change=on_change
      option "A" value="a"
      option "B" value="b"
"#;
        let mut rw = boot(web_source);
        let wp = id(&rw, "pick");
        rw.dispatch(wp, Event::Input("b".into())).unwrap();
        rw.dispatch(wp, Event::Change("".into())).unwrap();
        assert_eq!(
            rw.slot("log").and_then(exact_plan::Value::as_str),
            Some("i:b c: ")
        );
    }
}
