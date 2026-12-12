//! Keys and paste, routed as LLP 1101 D6 says.
//!
//! A key goes to the focused node's (or its nearest ancestor's) `key`
//! handler first, with nothing focused to the root's (as the web's `window`
//! listener hears a key at `<body>`), then to its default: unless the handler
//! called `preventDefault()`, a field edits, a dialog's Escape closes it,
//! `aria-keyshortcuts` presses its node (without moving the focus), Tab and
//! the arrows move the focus — or, with nothing focused, the arrows, Space,
//! Home and End scroll, as a page's keys do. Ctrl-C leaves and Ctrl-Z
//! suspends unless the app claims them with `preventDefault()`. Ctrl-\ leaves
//! before any of this: no handler or shortcut can take it, so an app that
//! claims every key still has one that ends it.

use crate::host::{After, Host, Key};
use exact_kernel::{NodeRef, NodeType, PropId, ViewId};
use exact_plan::EventKind;
use exact_runner::{ControlValue, DataSource, Event};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Whether `node`'s bound `value` still shows the same text as `at`, the bound
/// value a typed draft was kept against.
pub(crate) fn bound_at(node: &NodeRef<'_>, at: &str) -> bool {
    let bound = node.props.str(PropId::Value).unwrap_or("");
    at == bound
        || node.node_type == NodeType::TextInput
            && exact_kernel::control::field_value(node.props, at)
                == exact_kernel::control::field_value(node.props, bound)
}

impl<D: DataSource> Host<D> {
    pub(crate) fn is_field(&self, id: ViewId) -> bool {
        self.kernel()
            .node(id)
            .is_some_and(|n| n.node_type == NodeType::TextInput)
    }

    pub(crate) fn is_textarea(&self, id: ViewId) -> bool {
        self.kernel()
            .node(id)
            .is_some_and(|n| n.props.str(PropId::SemanticTag) == Some("textarea"))
    }

    pub(crate) fn draft(&self, id: ViewId) -> Option<&str> {
        let (key, typed, bound) = self.drafts.get(&id)?;
        let node = self.kernel().node(id)?;
        (node.key == *key && bound_at(&node, bound)).then_some(typed.as_str())
    }

    pub(crate) fn value(&self, id: ViewId) -> String {
        if let Some(typed) = self.draft(id) {
            return typed.to_owned();
        }
        self.kernel()
            .node(id)
            .map(|n| exact_kernel::control::bound_field_value(n.props).into_owned())
            .unwrap_or_default()
    }

    pub(crate) fn prune_drafts(&mut self) {
        let kernel = self.runner.kernel();
        self.drafts.retain(|&id, (key, _, bound)| {
            kernel
                .node(id)
                .is_some_and(|n| n.key == *key && bound_at(&n, bound))
        });
    }

    /// Move the focus to a node (or nowhere), telling the app (`blur` →
    /// `focusout` → `focus` → `focusin`).
    pub fn focus(&mut self, to: Option<ViewId>) {
        self.focus_with(to, true);
    }

    pub(crate) fn focus_with(&mut self, to: Option<ViewId>, reveal: bool) {
        if to.is_some_and(|id| !self.input_eligible(id)) || to == self.focus {
            return;
        }
        let old = self.focus.take();
        if let Some(old) = old {
            let out = self.runner.focus_bubble(old, to, false);
            if self.runner.handlers_of(old).contains(&EventKind::Blur) {
                self.dispatch(old, Event::Blur);
            }
            let detached = self.kernel().node(old).is_none().then(|| {
                out.iter()
                    .take_while(|(id, _)| self.kernel().node(*id).is_none())
                    .map(|(id, _)| *id)
                    .collect::<Vec<_>>()
            });
            for (id, event) in out {
                let eligible = detached
                    .as_ref()
                    .map_or(self.kernel().node(id).is_some(), |d| d.contains(&id));
                if eligible {
                    let event = self.runner.focus_heard(id, event, to);
                    self.dispatch(id, event);
                }
            }
        }
        // The blur/focusout commit may have focused something (`focus()`, a
        // dialog's autofocus), or made the target ineligible: that stands.
        if self.focus.is_some() || to.is_some_and(|id| !self.input_eligible(id)) {
            self.changed();
            self.settle_collections();
            return;
        }
        self.focus = to;
        if let Some(new) = to {
            self.caret = self.value(new).graphemes(true).count();
            let incoming = self.runner.focus_bubble(new, old, true);
            if self.runner.handlers_of(new).contains(&EventKind::Focus) {
                self.dispatch(new, Event::Focus);
            }
            for (id, event) in incoming {
                if self.kernel().node(id).is_some() {
                    let event = self.runner.focus_heard(id, event, old);
                    self.dispatch(id, event);
                }
            }
            if reveal && self.focus == Some(new) {
                self.reveal(new);
            }
        }
        self.changed();
        self.settle_collections();
    }

    pub(crate) fn clamp_caret(&mut self) {
        if let Some(f) = self.focus.filter(|f| self.is_field(*f)) {
            self.caret = self.caret.min(self.value(f).graphemes(true).count());
        }
    }

    pub(crate) fn step_focus(&mut self, back: bool) {
        if self.step_collection_focus(back) {
            return;
        }
        let all = self.focusables();
        if all.is_empty() {
            return;
        }
        let at = self.focus.and_then(|f| all.iter().position(|id| *id == f));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => all.len() - 1,
            (Some(i), false) => (i + 1) % all.len(),
            (Some(i), true) => (i + all.len() - 1) % all.len(),
        };
        self.focus(Some(all[next]));
    }

    pub(crate) fn is_scroller(n: &exact_kernel::NodeRef<'_>) -> bool {
        matches!(
            n.node_type,
            exact_kernel::NodeType::ScrollView | exact_kernel::NodeType::List
        ) || matches!(
            n.style.overflow_y,
            exact_kernel::Overflow::Scroll | exact_kernel::Overflow::Auto
        )
    }

    fn delete(&mut self, id: ViewId, range: impl FnOnce(&[&str], usize) -> Range<usize>) {
        let previous = self.value(id);
        let clusters: Vec<_> = previous.graphemes(true).collect();
        let cut = range(&clusters, self.caret.min(clusters.len()));
        let mut next = clusters[..cut.start].concat();
        let byte = next.len();
        next.extend(clusters[cut.end..].iter().copied());
        self.edit(id, next, byte);
    }

    fn insert(&mut self, id: ViewId, text: &str) {
        let mut next = self.value(id);
        let byte = next
            .grapheme_indices(true)
            .nth(self.caret)
            .map_or(next.len(), |(i, _)| i);
        next.insert_str(byte, text);
        self.edit(id, next, byte + text.len());
    }

    fn edit(&mut self, id: ViewId, next: String, byte: usize) {
        let Some((key, bound)) = self
            .kernel()
            .node(id)
            .map(|n| (n.key, n.props.str(PropId::Value).unwrap_or("").to_owned()))
        else {
            return;
        };
        self.drafts.insert(id, (key, next.clone(), bound));
        // An inserted combining mark can join the preceding grapheme.
        self.caret = next[..byte].graphemes(true).count();
        // `input=` hears every keystroke; `change=` hears the commit (Enter, blur).
        let receipt = self.runner.dispatch(
            id,
            Event::Input(ControlValue::Text(next.clone())).acted(self.act),
        );
        if receipt.is_ok_and(|r| r.reconcile_field == Some(key)) {
            self.drafts.remove(&id);
        }
        self.after_commit();
        // Typed text that matches what the field shows of its bound value needs no draft.
        let same_as_bound = self
            .drafts
            .get(&id)
            .zip(self.kernel().node(id))
            .is_some_and(|((_, typed, _), n)| {
                *typed == exact_kernel::control::bound_field_value(n.props)
            });
        if same_as_bound {
            self.drafts.remove(&id);
        }
        let accepted = self.value(id);
        if self.focus == Some(id) && accepted != next {
            let carried = exact_runner::FieldSelection::at_end(&next[..byte])
                .through_rewrite(&next, &accepted)
                .end as usize;
            let mut units = 0;
            self.caret = accepted
                .graphemes(true)
                .take_while(|g| {
                    let before = units;
                    units += g.encode_utf16().count();
                    units <= carried
                        || carried.saturating_sub(before) > units.saturating_sub(carried)
                })
                .count();
        }
    }

    /// A paste: text for the focused field, never keys (a pasted letter
    /// must not fire a shortcut). A single-line field takes line breaks as
    /// spaces.
    pub fn paste(&mut self, text: &str) {
        self.advance_for_input();
        let Some(f) = self.focus.filter(|f| self.is_field(*f) && self.armed(*f)) else {
            return;
        };
        let text: String = text
            .chars()
            .filter_map(|c| match c {
                '\r' => None,
                '\n' if !self.is_textarea(f) => Some(' '),
                '\t' => Some(' '),
                c if c.is_control() && c != '\n' => None,
                c => Some(c),
            })
            .collect();
        self.insert(f, &text);
    }

    /// The node whose `aria-keyshortcuts` names this chord, among the
    /// focusable (and so displayed, enabled, in the open layer) nodes.
    fn shortcut(&self, chord: &str) -> Option<ViewId> {
        let kernel = self.kernel();
        self.focusables()
            .into_iter()
            .filter(|id| self.armed(*id))
            .find(|id| {
                kernel.node(*id).is_some_and(|n| {
                    n.props
                        .str(PropId::AccessibilityKeyShortcuts)
                        .is_some_and(|s| s.split_whitespace().any(|k| same_chord(k, chord)))
                })
            })
    }

    /// Field editing; `true` when the key was the field's.
    fn field_key(&mut self, f: ViewId, key: &Key) -> bool {
        let count = |h: &Self| h.value(f).graphemes(true).count();
        match key {
            Key::Char(c) => self.insert(f, &c.to_string()),
            Key::Named("Backspace") => self.delete(f, |_, at| at.saturating_sub(1)..at),
            Key::Named("Delete") | Key::Ctrl('d') if !self.value(f).is_empty() => {
                self.delete(f, |v, at| at..(at + 1).min(v.len()))
            }
            Key::Ctrl('u') => self.delete(f, |_, at| 0..at),
            Key::Ctrl('w') => self.delete(f, |v, at| {
                let mut start = at;
                while start > 0 && v[start - 1].trim().is_empty() {
                    start -= 1;
                }
                while start > 0 && !v[start - 1].trim().is_empty() {
                    start -= 1;
                }
                start..at
            }),
            Key::Named("ArrowLeft") | Key::Ctrl('b') => {
                self.caret = self.caret.min(count(self)).saturating_sub(1);
                self.changed();
            }
            Key::Named("ArrowRight") | Key::Ctrl('f') => {
                let len = count(self);
                self.caret = (self.caret.min(len) + 1).min(len);
                self.changed();
            }
            Key::Named(dir @ ("ArrowUp" | "ArrowDown")) if self.is_textarea(f) => {
                // By visual line, keeping the column; at the first or last
                // line the caret stays (LLP 1101.001 P15): the arrows never
                // leave the field.
                let up = *dir == "ArrowUp";
                let width = self.kernel().node(f).map_or(1, |n| {
                    crate::paint::content_cells(self.kernel(), &n, 0.0, 0.0)
                        .w
                        .max(1) as usize
                });
                let value = self.value(f);
                let lines = visual_lines(&value, width);
                let caret = self.caret.min(lines.last().map_or(0, |l| l.1));
                let at = lines
                    .iter()
                    .rposition(|(start, _)| *start <= caret)
                    .unwrap_or(0);
                let column = caret - lines[at].0;
                let target = if up {
                    at.checked_sub(1)
                } else {
                    (at + 1 < lines.len()).then_some(at + 1)
                };
                if let Some(t) = target {
                    let (start, end) = lines[t];
                    self.caret = (start + column).min(end);
                    self.changed();
                }
            }
            Key::Named("Home") | Key::Ctrl('a') => {
                self.caret = 0;
                self.changed();
            }
            Key::Named("End") | Key::Ctrl('e') => {
                self.caret = count(self);
                self.changed();
            }
            Key::Chord(c) if c.ends_with("+Enter") && self.is_textarea(f) => self.insert(f, "\n"),
            Key::Ctrl('j') if self.is_textarea(f) => self.insert(f, "\n"),
            Key::Named("Enter") if self.is_textarea(f) => self.insert(f, "\n"),
            Key::Named("Enter") => {
                if self.runner.handlers_of(f).contains(&EventKind::Submit) {
                    self.dispatch(f, Event::Submit);
                    self.caret = count(self);
                }
            }
            _ => return false,
        }
        true
    }

    /// A key, routed as the module comment says.
    pub fn key(&mut self, key: Key) -> After {
        if key == Key::Ctrl('\\') {
            return After::Quit;
        }
        self.advance_for_input();
        let chord = key.chord();
        // A focused control the screen has not shown yet (a dialog this
        // read opened) takes no typed-ahead key: not its handler, not its
        // text, not its submit (LLP 1101.002 §0 P1).
        let focus = self.focus.filter(|f| self.armed(*f));
        // The focused node's (or its nearest ancestor's) `key` handler
        // first; with nothing focused, the first root's.
        self.prevented = false;
        let target = match self.focus {
            Some(_) => focus.and_then(|f| self.handler(f, EventKind::Key)),
            None => (self.runner.roots().first().copied())
                .filter(|r| self.runner.handlers_of(*r).contains(&EventKind::Key)),
        };
        if let Some(target) = target {
            self.dispatch(target, Event::key(&chord));
        }
        if self.quit {
            return After::Quit;
        }
        if std::mem::take(&mut self.prevented) {
            return After::Continue;
        }
        // The handler may have moved the focus, or covered the field.
        let field =
            |h: &Self, f: ViewId| h.focus == Some(f) && h.input_eligible(f) && h.is_field(f);
        if let Some(f) = focus.filter(|f| field(self, *f)) {
            if self.field_key(f, &key) {
                return After::Continue;
            }
        }
        if let Some((top, ..)) = self.layers.last().copied() {
            if key == Key::Named("Escape") {
                let none = self
                    .kernel()
                    .node(top)
                    .and_then(|n| n.props.str(PropId::Closedby).map(str::to_string));
                if none.as_deref() != Some("none") {
                    self.dismiss(top);
                }
                return After::Continue;
            }
        }
        if let Some(id) = self.shortcut(&chord) {
            if self.is_field(id) {
                self.focus(Some(id));
            } else {
                // A shortcut acts where the person is: the arrows still
                // scroll what they were reading afterwards.
                self.press_with(id, false);
            }
            return After::Continue;
        }
        match key {
            // Ctrl-C and Ctrl-D leave when nothing took them.
            Key::Ctrl('c') | Key::Ctrl('d') => return After::Quit,
            Key::Ctrl('z') => return After::Suspend,
            // With nothing focused the keys scroll, as a page's do on the
            // web; with a control focused the arrows move among controls
            // (a terminal list's convention, LLP 1101 D6).
            Key::Named("ArrowDown") if self.focus.is_none() => self.scroll_rows(1),
            Key::Named("ArrowUp") if self.focus.is_none() => self.scroll_rows(-1),
            Key::Char(' ') if self.focus.is_none() => self.page(true),
            Key::Named("Home") if self.focus.is_none() => self.scroll_edge(false),
            Key::Named("End") if self.focus.is_none() => self.scroll_edge(true),
            Key::Named("Tab") | Key::Named("ArrowDown") => self.step_focus(false),
            Key::BackTab | Key::Named("ArrowUp") => self.step_focus(true),
            Key::Named("Enter") | Key::Char(' ') => {
                if let Some(f) = focus.filter(|f| self.armed(*f)) {
                    self.press(f);
                }
            }
            Key::Named("Escape") => self.focus(None),
            Key::Named("PageDown") => self.page(true),
            Key::Named("PageUp") => self.page(false),
            _ => {}
        }
        After::Continue
    }
}

/// Whether a declared shortcut names this chord, as the web host matches
/// one: the same modifiers exactly, the key ignoring case (`Shift+n` is
/// `Shift+N`; `n` is not `Shift+N`).
fn same_chord(declared: &str, chord: &str) -> bool {
    fn split(c: &str) -> (Vec<String>, String) {
        let mut parts: Vec<&str> = c.split('+').collect();
        // `+` itself, alone or after modifiers (`Control++`).
        let key = if c.ends_with('+') && c.len() > 1 && parts.len() >= 2 {
            parts.truncate(parts.len() - 2);
            "+".to_string()
        } else {
            parts.pop().unwrap_or_default().to_string()
        };
        let mut mods: Vec<String> = parts.iter().map(|m| m.to_ascii_lowercase()).collect();
        mods.sort();
        (mods, key.to_ascii_lowercase())
    }
    let primary = if cfg!(target_vendor = "apple") {
        "Meta"
    } else {
        "Control"
    };
    exact_plan::shortcut::resolve(declared, primary).is_some_and(|d| split(&d) == split(chord))
}

/// A textarea's visual lines as (first cluster, end cluster) pairs, broken
/// at newlines and at `width` columns, as the painter lays them out.
fn visual_lines(value: &str, width: usize) -> Vec<(usize, usize)> {
    let mut lines = vec![(0, 0)];
    let mut col = 0;
    for (i, (g, w)) in crate::paint::clusters(value).into_iter().enumerate() {
        if g == "\n" {
            lines.last_mut().expect("a line").1 = i;
            lines.push((i + 1, i + 1));
            col = 0;
            continue;
        }
        if crate::paint::wraps_before(col, w, width) {
            lines.last_mut().expect("a line").1 = i;
            lines.push((i, i));
            col = 0;
        }
        col += w;
        lines.last_mut().expect("a line").1 = i + 1;
    }
    lines
}

#[cfg(test)]
mod tests {
    #[test]
    fn visual_lines_break_at_newlines_and_width() {
        assert_eq!(super::visual_lines("ab\ncd", 10), vec![(0, 2), (3, 5)]);
        assert_eq!(super::visual_lines("abcdef", 4), vec![(0, 4), (4, 6)]);
        assert_eq!(super::visual_lines("", 4), vec![(0, 0)]);
    }

    /// ArrowUp and ArrowDown move through the lines the screen shows: a
    /// textarea's border and padding are not its lines' columns.
    #[test]
    fn arrows_move_through_the_lines_painted() {
        use crate::host::{Host, Key, Mode};
        for (value, frame, end, up) in [
            (
                "abcdefghijklmnopqrstuvwxy",
                "border=\"thin solid\" padding=\"0 1ch\"",
                (7, 3),
                (7, 2),
            ),
            (
                "abcdefghijkl",
                "border=\"thin solid\" padding=\"0 1ch\"",
                (4, 2),
                (4, 1),
            ),
            ("abcdefghijkl", "", (2, 1), (2, 0)),
        ] {
            let plan = contract::compile_terminal(&format!(
                "component App\n  state draft = \"{value}\"\n  action write(v: string)\n    draft = v\n  view\n    column\n      textarea value=draft input=write appearance=\"none\" autofocus=true width=\"10ch\" rows=4 {frame}\n"
            ))
            .unwrap();
            let mut host = Host::boot(plan, (), Mode::Fullscreen, 20, 8).unwrap();
            host.arm = false;
            assert_eq!(host.frame().grid.cursor, Some(end), "{value} {frame}");
            host.key(Key::Named("ArrowUp"));
            assert_eq!(host.frame().grid.cursor, Some(up), "{value} {frame}");
        }
    }

    /// #3271: moving focus dispatches `blur` -> `focusout` -> `focus` ->
    /// `focusin` with bubbling and live `within` flags, matching every other
    /// host (`docs/contract-for-agents.md`).
    #[test]
    fn focus_dispatches_focusin_and_focusout_with_bubbling_and_within() {
        use crate::host::{Host, Mode};
        use exact_kernel::PropId;
        let plan = contract::compile_terminal(
            r#"component App
  state log = ""
  action note(tag: string)
    log = `${log}${tag};`
  action onIn(tag: string, e: FocusEvent)
    let rel = match e.relatedTarget { case some(v) => v, case none => "-" }
    log = `${log}${tag}:${e.target}:${rel}:${e.within};`
  action onOut(tag: string, e: FocusEvent)
    let rel = match e.relatedTarget { case some(v) => v, case none => "-" }
    log = `${log}${tag}:${e.target}:${rel}:${e.within};`
  view
    column
      column id="wrap" focusin=onIn("in") focusout=onOut("out")
        input id="a" testId="a" value="1" focus=note("fa") blur=note("ba")
        input id="b" testId="b" value="2" focus=note("fb") blur=note("bb")
      input id="c" testId="c" value="3" focus=note("fc") blur=note("bc")
"#,
        )
        .unwrap();
        let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 10).unwrap();
        host.arm = false;
        let a = host
            .find(|n| n.props.str(PropId::TestId) == Some("a"))
            .unwrap();
        let b = host
            .find(|n| n.props.str(PropId::TestId) == Some("b"))
            .unwrap();
        let c = host
            .find(|n| n.props.str(PropId::TestId) == Some("c"))
            .unwrap();

        host.focus(Some(a));
        assert_eq!(
            host.runner.slot("log").map(|v| v.text().to_owned()),
            Some("fa;in:a:-:false;".into())
        );

        host.focus(Some(b));
        assert_eq!(
            host.runner.slot("log").map(|v| v.text().to_owned()),
            Some("fa;in:a:-:false;ba;out:a:b:true;fb;in:b:a:true;".into())
        );

        host.focus(Some(c));
        assert_eq!(
            host.runner.slot("log").map(|v| v.text().to_owned()),
            Some("fa;in:a:-:false;ba;out:a:b:true;fb;in:b:a:true;bb;out:b:c:false;fc;".into())
        );
    }

    /// #1733: a terminal field keeps its typed draft across input handlers
    /// that validate without rewriting the bound `value` prop, and drops the
    /// draft once the bound value actually changes.
    #[test]
    fn field_keeps_draft_across_validation_only_input() {
        use crate::host::{Host, Key, Mode};
        use exact_kernel::PropId;
        let plan = contract::compile_terminal(
            r#"component App
  state bound = "4"
  state heard = ""
  action onInput(v: string)
    heard = v
  action resetBound
    bound = "9"
  view
    column
      input testId="n" value=bound input=onInput autofocus=true
      text heard testId="heard"
"#,
        )
        .unwrap();
        let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 10).unwrap();
        host.arm = false;
        let n = host
            .find(|n| n.props.str(PropId::TestId) == Some("n"))
            .unwrap();
        assert_eq!(host.value(n), "4");

        host.key(Key::Char('-'));
        assert_eq!(
            host.runner.slot("heard").map(|v| v.text().to_owned()),
            Some("4-".into())
        );
        assert_eq!(host.value(n), "4-");
        assert!(host.frame().grid.text().contains("4-"));

        host.key(Key::Char('2'));
        assert_eq!(
            host.runner.slot("heard").map(|v| v.text().to_owned()),
            Some("4-2".into())
        );
        assert_eq!(host.value(n), "4-2");
        assert!(host.frame().grid.text().contains("4-2"));

        // A later bound update replaces the draft.
        host.act("resetBound");
        assert_eq!(host.value(n), "9");
        assert!(host.frame().grid.text().contains("9"));
    }
}
