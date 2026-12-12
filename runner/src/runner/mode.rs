//! The window's app modes (LLP 1121 D5): `setMode(axis, value)` from an
//! action, or the agent's `prefer mode`. A node's tuple is the window's,
//! overridden by the nearest `-exact-mode` pin; a new window tuple sets every
//! themed row again in the commit that changed it, which paints (a colour
//! token moves no geometry). Neither persists across a launch (§9 Q5); a
//! reload carries the window's.

use super::{DataSource, Runner, RunnerError};
use exact_kernel::style::theme;
use exact_kernel::{CommitReceipt, StyleId, StyleProps, ViewId};
use exact_plan::Value;
use std::borrow::Cow;

impl<D: DataSource> Runner<D> {
    /// The app tuple `view` is in: the nearest pin's at or above it, else
    /// the window's.
    pub fn tuple_at(&self, view: ViewId) -> u32 {
        let kernel = self.kernel();
        let mut at = kernel.node(view);
        while let Some(node) = at {
            // A pin's row holds the tuple it makes, plus one (bridge.rs).
            if node.style.mask.has(StyleId::Mode) && node.style.mode > 0 {
                return node.style.mode - 1;
            }
            at = node.parent.and_then(|p| kernel.node(p));
        }
        self.ids.theme.window
    }

    /// Whether `view` is a mode boundary (LLP 1121 D7): in a plan with a
    /// theme, its site pins modes or sets a scheme, so it writes the colours
    /// it inherits again in its own tuple, whatever its pin or scheme is now.
    pub fn is_boundary(&self, view: ViewId) -> bool {
        if self.plan.theme.is_empty() {
            return false;
        }
        (self.ids.site(view))
            .is_some_and(|n| crate::instance::theme::boundary(&self.plan, &self.plan.node(n)))
    }

    /// `view`'s state looks resolved in `tuple` (LLP 1121 D7, D8): a
    /// boundary below `view` takes a look's colour in its own tuple. The
    /// kernel's when they read no token, as they are the same in every
    /// tuple.
    pub fn looks_in(&self, view: ViewId, tuple: u32) -> Cow<'_, [(u8, StyleProps)]> {
        match self.ids.theme.look(view) {
            Some(looks) => Cow::Owned(theme::recorded(|| looks.resolve_in(&self.plan, tuple).0).0),
            None => Cow::Borrowed(self.kernel().node(view).map_or(&[][..], |n| n.looks())),
        }
    }

    /// Whether `view`'s `style` row read a theme token when it was set.
    pub fn row_themed(&self, view: ViewId, style: StyleId) -> bool {
        self.ids.theme.row(view, style).is_some()
    }

    /// `view`'s row `style` resolved in `tuple`, when its text read a token
    /// (LLP 1121 D7): a boundary below `view` takes `view`'s press colour in
    /// its own tuple. `None` when it read none, or the row refuses its text
    /// there.
    pub fn row_in(&self, view: ViewId, style: StyleId, tuple: u32) -> Option<StyleProps> {
        let row = self.ids.theme.row(view, style)?;
        theme::recorded(|| row.resolve_in(&self.plan, tuple)).0
    }

    /// The window's app modes: each declared app axis of the plan with its value.
    pub fn modes(&self) -> Vec<(String, String)> {
        self.modes_of(self.ids.theme.window)
            .into_iter()
            .filter(|(a, _)| a != "contrast")
            .collect()
    }

    /// Tuple `tuple`'s modes: each axis of the plan with its value.
    fn modes_of(&self, tuple: u32) -> Vec<(String, String)> {
        let mut rest = tuple;
        let mut out: Vec<(String, String)> = Vec::new();
        for axis in self.plan.axes.iter().rev() {
            let values: Vec<&str> = self.plan.str(axis.values).split('|').collect();
            let digit = rest as usize % values.len();
            rest /= values.len() as u32;
            out.push((self.plan.str(axis.name).into(), values[digit].into()));
        }
        out.reverse();
        out
    }

    /// The window's tuple with each `(axis, value)` of `pins`; `None` when
    /// one names no axis or value of the plan's, or an axis twice.
    pub(super) fn window_with(&self, pins: &[(&str, &str)]) -> Option<u32> {
        let axes: Vec<(&str, Vec<&str>)> = self
            .plan
            .axes
            .iter()
            .map(|a| {
                (
                    self.plan.str(a.name),
                    self.plan.str(a.values).split('|').collect(),
                )
            })
            .collect();
        let mut digits = vec![0u32; axes.len()];
        let mut rest = self.ids.theme.window;
        for (i, (_, values)) in axes.iter().enumerate().rev() {
            digits[i] = rest % values.len() as u32;
            rest /= values.len() as u32;
        }
        let mut seen = vec![false; axes.len()];
        for (axis, value) in pins {
            // `contrast` is the host's trait, never set by `setMode` or `prefer mode` (LLP 1121 D5).
            if *axis == "contrast" {
                return None;
            }
            let i = axes.iter().position(|(name, _)| name == axis)?;
            if std::mem::replace(&mut seen[i], true) {
                return None;
            }
            digits[i] = axes[i].1.iter().position(|v| v == value)? as u32;
        }
        Some(
            axes.iter()
                .zip(&digits)
                .fold(0, |tuple, ((_, values), d)| tuple * values.len() as u32 + d),
        )
    }

    /// A reload's carried window modes: each axis the new plan still has
    /// at that value keeps it; one it lacks, or a value gone, starts again.
    pub(super) fn carry_modes(&mut self, modes: &[(String, String)]) {
        let pins: Vec<(&str, &str)> = modes
            .iter()
            .map(|(a, v)| (a.as_str(), v.as_str()))
            .filter(|pin| self.window_with(&[*pin]).is_some())
            .collect();
        if let Some(tuple) = self.window_with(&pins) {
            self.set_window(tuple);
        }
        self.sync_contrast_window();
    }

    /// Synchronize the window tuple's trailing `contrast` bit with `viewport.preferences.contrast` (LLP 1121 D5).
    pub(super) fn sync_contrast_window(&mut self) -> bool {
        if !crate::bridge::has_contrast(&self.plan) {
            return false;
        }
        let bit = u32::from(self.viewport.preferences.contrast == crate::Contrast::More);
        let next = (self.ids.theme.window & !1) | bit;
        self.set_window(next)
    }

    /// Set the window's tuple, to be set again in the next visit.
    pub(super) fn set_window(&mut self, tuple: u32) -> bool {
        let moved = tuple != self.ids.theme.window;
        self.ids.theme.window = tuple;
        self.ids.theme.moved |= moved;
        moved
    }

    /// The commit's `setMode`s from `from` on, each applied and taken out:
    /// the runner's alone, set in this commit's update; no host is told.
    pub(super) fn take_set_modes(&mut self, from: usize) {
        // A call's work leaves it to D4a's filter, which refuses it (`calls.rs`).
        if self.cause().is_call() {
            return;
        }
        let mut i = from;
        while i < self.commands.len() {
            match self.commands[i].name == "setMode" {
                true => {
                    let args = self.commands.remove(i).args;
                    self.app_set_mode(&args);
                }
                false => i += 1,
            }
        }
    }

    /// The app's `setMode(axis, value)`, in the commit of the action that
    /// called it. `false`, and a journal line, for an axis or value the plan
    /// does not have, which changes nothing.
    pub(super) fn app_set_mode(&mut self, args: &[Value]) -> bool {
        // (On an axis a development host holds over the app's own: kept as asked, not applied.)
        if let [axis, value] = args {
            if let Some(pin) = axis
                .as_str()
                .zip(value.as_str())
                .filter(|pin| self.window_with(&[*pin]).is_some())
            {
                if self.held_mode(pin.0, pin.1) {
                    return true;
                }
            }
        }
        let tuple = match args {
            [axis, value] => axis
                .as_str()
                .zip(value.as_str())
                .and_then(|pin| self.window_with(&[pin])),
            _ => None,
        };
        match tuple {
            Some(tuple) => {
                self.set_window(tuple);
                true
            }
            None => {
                let mut said = String::new();
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        said.push_str(", ");
                    }
                    crate::json::untyped_json(a, &mut said);
                }
                self.log(format!(
                    "setMode({said}) refused: an axis of the app's design and one of its values"
                ));
                false
            }
        }
    }

    /// Set the app modes `pins` names, each axis to its value, and commit
    /// what they move in one commit (the agent's `prefer mode`, D13): every
    /// pin is checked before any is set. `None` when they are the window's
    /// already.
    pub fn set_modes(
        &mut self,
        pins: &[(&str, &str)],
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let tuple = self.checked_modes(pins)?;
        let previous = self.ids.theme.window;
        if !self.set_window(tuple) {
            return Ok(None);
        }
        let result = self.commit_again(Vec::new(), "app mode");
        // A refused commit put the tree back: so is the tuple, set again in
        // the next visit. A poisoned runner keeps the tree it wrote.
        if result.is_err() && !self.poisoned {
            self.ids.theme.window = previous;
            self.ids.theme.moved = true;
        }
        result.map(Some)
    }

    /// Whether [`Runner::set_modes`] would take `pins`, changing nothing: a
    /// host's `prefer` asks before it sets any of its facts.
    pub fn check_modes(&self, pins: &[(&str, &str)]) -> Result<(), RunnerError> {
        self.checked_modes(pins).map(|_| ())
    }

    /// The window's tuple `pins` make; refused on a poisoned runner, or for
    /// an axis or value the design lacks, or an axis twice.
    fn checked_modes(&self, pins: &[(&str, &str)]) -> Result<u32, RunnerError> {
        if self.poisoned {
            return Err(RunnerError::Poisoned);
        }
        self.window_with(pins)
            .ok_or_else(|| RunnerError::InvalidValue {
                event: "setMode",
                reason: format!(
                    "{} names an axis or value the app's design lacks, or an axis twice",
                    pins.iter()
                        .map(|(a, v)| format!("`{a}={v}`"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            })
    }

    /// [`Runner::set_modes`] for one axis.
    pub fn set_mode(
        &mut self,
        axis: &str,
        value: &str,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.set_modes(&[(axis, value)])
    }

    /// `view`'s look row `style` in `state` (LLP 1121 D8) as the theme index
    /// holds it, for `layout <node>`: the tokens its written text read, the
    /// text, and the tuple; `None` when it read no token.
    pub fn look_token(
        &self,
        view: exact_kernel::ViewId,
        state: u8,
        style: exact_kernel::StyleId,
    ) -> Option<(Vec<String>, String, String, bool)> {
        let looks = self.ids.theme.looks().find(|(v, _)| *v == view)?.1;
        let (_, rows) = looks.states.iter().find(|(s, _)| *s == state)?;
        let (_, value, _) = rows.iter().find(|(id, _, _)| *id == style as u16)?;
        let tuple = crate::bridge::set_tuple(looks.tuple);
        let mut scratch = exact_kernel::StyleProps::default();
        let (_, read) = exact_kernel::style::theme::recorded(|| {
            crate::bridge::set_plan_style(&mut scratch, style as u16, value, &self.plan)
        });
        crate::bridge::set_tuple(tuple);
        let names = self.token_names(read);
        if names.is_empty() {
            return None;
        }
        let text = match value {
            t @ exact_plan::str_value!() => t.text().to_string(),
            other => {
                let mut s = String::new();
                crate::json::untyped_json(other, &mut s);
                s
            }
        };
        let modes = (self.modes_of(looks.tuple).into_iter())
            .filter(|(a, v)| !(a == "contrast" && v == "no-preference"))
            .map(|(a, v)| format!("{a}={v}"))
            .collect::<Vec<_>>()
            .join(",");
        Some((names, text, modes, false))
    }

    /// The theme's names for what a parse read, each once (an override read
    /// by a role's spelling too).
    fn token_names(&self, read: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for entry in read {
            let entry = entry.as_ref();
            let token = self.plan.theme.iter().find(|t| {
                *self.plan.str(t.name) == *entry
                    || self.plan.str(t.role).eq_ignore_ascii_case(entry)
            });
            let name = token.map_or(entry.to_string(), |t| self.plan.str(t.name).to_string());
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// `view`'s `style` row as D7's index holds it, for `layout <node>`:
    /// the tokens it read (the theme's names its text names), its text, the
    /// tuple it was set in as `axis=value` by commas, and whether a boundary
    /// set it (an implied row) rather than a binding. `None` when it read no
    /// token.
    pub fn row_token(
        &self,
        view: exact_kernel::ViewId,
        style: exact_kernel::StyleId,
    ) -> Option<(Vec<String>, String, String, bool)> {
        let row = self.ids.theme.row(view, style)?;
        let text = match &row.text {
            t @ exact_plan::str_value!() => t.text().to_string(),
            other => {
                let mut s = String::new();
                crate::json::untyped_json(other, &mut s);
                s
            }
        };
        // The entries a parse of its text reads in its tuple, each by its
        // token's name (an override read by a role's spelling too).
        let (_, read) = theme::recorded(|| row.resolve_in(&self.plan, row.tuple));
        let names = self.token_names(read);
        let modes = self
            .modes_of(row.tuple)
            .into_iter()
            .filter(|(a, v)| !(a == "contrast" && v == "no-preference"))
            .map(|(a, v)| format!("{a}={v}"))
            .collect::<Vec<_>>()
            .join(",");
        Some((names, text, modes, row.implied))
    }

    /// The app modes `view`'s node is in, `[(axis, value)]` (LLP 1121 D5):
    /// the window's, overridden by the pins above it.
    pub fn modes_of_view(&self, view: exact_kernel::ViewId) -> Option<Vec<(String, String)>> {
        self.tree.as_ref().and_then(|t| t.tuple_of(view)).map(|t| {
            self.modes_of(t)
                .into_iter()
                .filter(|(a, _)| a != "contrast")
                .collect()
        })
    }

    /// Every remembered instance view with its plan site and the plan's
    /// digest, as JSON `{"planDigest": …, "sites": [[view, site], …]}`: a
    /// development page's map from views to sites (LLP 1122 D5's outline),
    /// in one read.
    pub fn view_sites_json(&self) -> String {
        let mut out = String::from("{\"planDigest\":");
        crate::json::quote(self.inspection_digest(), &mut out);
        out.push_str(",\"sites\":[");
        for (i, (view, site)) in self.ids.sites().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&format!("[{view},{}]", site.0));
        }
        out.push_str("]}");
        out
    }

    /// [`Self::modes_of_view`] as JSON, `{"axis": "value", …}`.
    pub fn modes_of_view_json(&self, view: exact_kernel::ViewId) -> Option<String> {
        let modes = self.modes_of_view(view)?;
        let mut out = String::from("{");
        for (i, (axis, value)) in modes.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            crate::json::quote(axis, &mut out);
            out.push(':');
            crate::json::quote(value, &mut out);
        }
        out.push('}');
        Some(out)
    }

    /// The window's modes as JSON, `{"axis": "value", …}`, for a host's reply.
    pub fn modes_json(&self) -> String {
        let mut out = String::from("{");
        for (i, (axis, value)) in self.modes().into_iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            crate::json::quote(&axis, &mut out);
            out.push(':');
            crate::json::quote(&value, &mut out);
        }
        out.push('}');
        out
    }
}
