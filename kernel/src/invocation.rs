//! What pressing a button does to an element it names, as HTML's button
//! activation resolves it, for the commands Exact runs: the popover
//! commands, `show-modal` and `close`.
//!
//! A `commandfor` that names an element governs and nothing falls back, even
//! when its `command` cannot act on that element; otherwise `popovertarget`
//! acts by `popovertargetaction`. Keywords match ASCII case-insensitively and
//! untrimmed; an invalid `popovertargetaction` toggles. (HTML: the button
//! element's activation behaviour, and the popover target attribute
//! activation behaviour.)
//!
//! The kernel's header rule (`bars.rs`) and the hosts that read the kernel's
//! tree resolve through here; the Apple hosts resolve their own view mirror
//! by the same rule, in the tree order their batches state
//! (`Invocation.swift`). Both read one table of cases,
//! `kernel/tests/it/fixtures/invocation.tsv`.

use crate::generated::PropId;
use crate::{ControlKind, Kernel, NodeKey, NodeRef, NodeType};

/// HTML `popover` keyword kind (LLP 1021 D2): `""`/`"auto"` is `Auto`,
/// `"hint"` is `Hint`, and any other string is `Manual` (ASCII case-insensitive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopoverKind {
    /// Light dismisses, closes on Escape/Back, and stacks with `auto` popovers.
    Auto,
    /// Light dismisses, closes on Escape/Back, and stacks with `hint` popovers.
    Hint,
    /// Closed only explicitly; participates in neither stack.
    Manual,
}

impl PopoverKind {
    /// Popover kind for `node`'s `popover` attribute, or `None` if absent.
    pub fn of(node: &NodeRef<'_>) -> Option<Self> {
        let v = node.props.str(PropId::Popover)?;
        Some(if v.is_empty() || v.eq_ignore_ascii_case("auto") {
            Self::Auto
        } else if v.eq_ignore_ascii_case("hint") {
            Self::Hint
        } else {
            Self::Manual
        })
    }
}

/// What a button does to its target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// `show-popover`, or `popovertargetaction="show"`.
    Show,
    /// `hide-popover`, or `popovertargetaction="hide"`.
    Hide,
    /// `toggle-popover`, or a `popovertarget` with any other action.
    Toggle,
    /// `show-modal` on a `dialog`.
    ShowModal,
    /// `close` on a `dialog`.
    Close,
}

/// A button's target and what activating it does there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Invocation {
    /// The element named, held by key: presentation acts on it, never on
    /// its name read again.
    pub target: NodeKey,
    /// What activating the button does to it.
    pub action: Action,
}

impl Invocation {
    /// What `source` invokes now; `None` when it is not a button or invokes
    /// nothing.
    pub fn of(kernel: &Kernel, source: &NodeRef<'_>) -> Option<Invocation> {
        let button = source.node_type == NodeType::Pressable
            || ControlKind::of(source.node_type, source.props) == Some(ControlKind::Button);
        if !button {
            return None;
        }
        let named_by = |prop| source.props.str(prop).filter(|name| !name.is_empty());
        if let Some(target) = named_by(PropId::Commandfor).and_then(|name| named(kernel, name)) {
            let Named::View(commanded) = target else {
                return None;
            };
            let popover = PopoverKind::of(&commanded).is_some();
            let dialog = commanded.props.str(PropId::SemanticTag) == Some("dialog");
            let command = source.props.str(PropId::Command)?;
            let action = if popover && command.eq_ignore_ascii_case("show-popover") {
                Action::Show
            } else if popover && command.eq_ignore_ascii_case("hide-popover") {
                Action::Hide
            } else if popover && command.eq_ignore_ascii_case("toggle-popover") {
                Action::Toggle
            } else if dialog && command.eq_ignore_ascii_case("show-modal") {
                Action::ShowModal
            } else if dialog && command.eq_ignore_ascii_case("close") {
                Action::Close
            } else {
                return None;
            };
            return Some(Invocation {
                target: commanded.key,
                action,
            });
        }
        let Named::View(popover) = named(kernel, named_by(PropId::Popovertarget)?)? else {
            return None;
        };
        PopoverKind::of(&popover)?;
        let action = match source.props.str(PropId::Popovertargetaction) {
            Some(a) if a.eq_ignore_ascii_case("show") => Action::Show,
            Some(a) if a.eq_ignore_ascii_case("hide") => Action::Hide,
            _ => Action::Toggle,
        };
        Some(Invocation {
            target: popover.key,
            action,
        })
    }

    /// Whether it can put its target up (`show`, `toggle`, `show-modal`).
    pub fn opens(&self) -> bool {
        !matches!(self.action, Action::Hide | Action::Close)
    }

    /// Whether it closes `target` while that shows modally or as a popover:
    /// HTML's dialog `close` closes a modal dialog, and `hide-popover` a
    /// popover.
    pub fn closes(&self, target: &NodeRef<'_>, modally: bool) -> bool {
        let dialog = target.props.str(PropId::SemanticTag) == Some("dialog");
        let closing = if modally && dialog {
            Action::Close
        } else {
            Action::Hide
        };
        self.target == target.key && self.action == closing
    }

    /// Whether it opens a popover, as a header's menu button does:
    /// `show-modal` on a `dialog` that is also a popover is no menu.
    pub fn opens_popover(&self) -> bool {
        matches!(self.action, Action::Show | Action::Toggle)
    }
}

/// The element an action's command names by `id` (`showModal(id)`,
/// `showPopover(id)`), by the rule a button's `commandfor` follows; `None`
/// when nothing does or what does is a run, which no command acts on.
pub fn element(kernel: &Kernel, name: &str) -> Option<NodeKey> {
    match named(kernel, name)? {
        Named::View(node) => Some(node.key),
        Named::Run(_) => None,
    }
}

/// Whether an action's `showModal(id)` opens `node`: a `dialog`, or a
/// popover whose role is `alertdialog`, as the web's dialog commands and
/// iOS's confirmations take one. HTML's `showModal` is a dialog's alone.
pub fn shows_modally(node: &NodeRef<'_>) -> bool {
    node.props.str(PropId::SemanticTag) == Some("dialog")
        || PopoverKind::of(node).is_some()
            && node.props.str(PropId::AccessibilityRole) == Some("alertdialog")
}

/// The journal's line when an action's `command` names `name` and more than
/// one element in the tree carries that `id`. HTML's ids are unique, so the
/// author meant one; the command takes the first in tree order ([`element`]),
/// as `document.getElementById` does. `None` when one or none does.
pub fn duplicate_note(kernel: &Kernel, command: &str, name: &str) -> Option<String> {
    let keys = kernel.find_by_id(name);
    if keys.len() < 2 {
        return None;
    }
    let carriers = keys.into_iter().filter(|key| kernel.in_tree(*key)).count();
    (carriers > 1).then(|| {
        format!("{command} \"{name}\": {carriers} elements have that id; it names the first in tree order")
    })
}

/// The element a popover's `source` names by `id`, including an inline run of a
/// paragraph (`text` inside `text`), first in tree order, matching [`element`].
pub fn source(kernel: &Kernel, name: &str) -> Option<NodeKey> {
    match named(kernel, name)? {
        Named::View(node) | Named::Run(node) => Some(node.key),
    }
}

/// What an `id` names: a view, or a run of a paragraph (accepted as a popover
/// `source`, refused as a command target; the Apple hosts fold runs into their
/// paragraph's text).
enum Named<'a> {
    View(NodeRef<'a>),
    Run(NodeRef<'a>),
}

/// The element an `id` names: of the views and paragraph runs that carry
/// it, the first in tree order, as HTML's `document.getElementById` takes it
/// (an author's duplicate `id`, which HTML forbids and a build refuses where
/// it can see one: LLP 1021). A run first names an element no command acts
/// on, as a `span` first does on the web.
fn named<'a>(kernel: &'a Kernel, name: &str) -> Option<Named<'a>> {
    let carriers = kernel.find_by_id(name);
    let ids = carriers.iter().filter_map(|key| kernel.node_by_key(*key));
    let node = kernel.node(kernel.first_in_tree_order(ids.map(|node| node.id))?)?;
    let run = node.node_type == NodeType::Text
        && (node.parent)
            .and_then(|parent| kernel.node(parent))
            .is_some_and(|p| p.node_type == NodeType::Text);
    Some(if run {
        Named::Run(node)
    } else {
        Named::View(node)
    })
}
