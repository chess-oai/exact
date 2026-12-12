//! Whether a node shows: its computed `visibility`, or in a reordering
//! ghost, what the ghost reveals, and inherited walk properties carried down
//! the tree so children do not walk ancestors on every frame.
use exact_kernel::{ColorValue, Kernel, NodeRef, PointerEvents, StyleId, ViewId, Visibility};

/// Inherited visibility, pointer-events, and accent color propagated down the
/// paint walk from a verified parent node.
#[derive(Clone, Copy)]
pub(crate) struct Inherited {
    pub(crate) node: ViewId,
    pub(crate) visible: bool,
    pub(crate) pointer_events: PointerEvents,
    pub(crate) accent: Option<ColorValue>,
}

impl Inherited {
    /// Resolve `node`'s inherited paint properties using the parent entry when
    /// it matches `node.parent`, falling back to ancestor walks otherwise.
    pub(crate) fn enter(
        slot: &mut Option<Self>,
        kernel: &Kernel,
        presented: &dyn Fn(ViewId) -> super::Presented,
        node: &NodeRef<'_>,
        own_visibility: Option<Visibility>,
        reveal: Option<ViewId>,
    ) -> (
        bool,
        PointerEvents,
        Option<exact_kernel::style::roles::AccentScope>,
        Option<Self>,
    ) {
        let (visible, pointer_events, accent, scope) = if let Some(parent) =
            slot.filter(|p| node.parent == Some(p.node))
        {
            let visible = if reveal == Some(node.id) {
                true
            } else if let Some(v) = own_visibility {
                v == Visibility::Visible
            } else if node.style.mask.has(StyleId::Visibility) {
                node.style.visibility == Visibility::Visible
            } else {
                parent.visible
            };
            let pointer_events = if node.style.mask.has(StyleId::PointerEvents) {
                node.style.pointer_events
            } else {
                parent.pointer_events
            };
            let accent = if node.style.mask.has(StyleId::AccentColor) {
                node.style.accent_color
            } else {
                parent.accent
            };
            let scope = (accent != parent.accent)
                .then(|| exact_kernel::style::roles::authored_accent(accent));
            (visible, pointer_events, accent, scope)
        } else {
            let visible = paints_with(kernel, presented, node.id, reveal);
            let pointer_events = node.computed_row(StyleId::PointerEvents, |s| s.pointer_events);
            let accent = accent_of(node);
            let scope = Some(exact_kernel::style::roles::authored_accent(accent));
            (visible, pointer_events, accent, scope)
        };
        let saved = slot.replace(Self {
            node: node.id,
            visible,
            pointer_events,
            accent,
        });
        (visible, pointer_events, scope, saved)
    }
}

/// Whether `id` paints, is hit, and is exposed, honouring active presented
/// `visibility` overrides. In a ghost, [`revealed_with`]; otherwise effective
/// `visibility` (inherited).
pub(crate) fn paints_with(
    kernel: &Kernel,
    presented: &dyn Fn(ViewId) -> super::Presented,
    id: ViewId,
    reveal: Option<ViewId>,
) -> bool {
    match reveal {
        Some(root) => revealed_with(kernel, Some(presented), id, root),
        None => {
            let arena = kernel.arena();
            kernel.effective_visibility(id, |key| {
                arena
                    .resolve(key)
                    .and_then(|slot| presented(arena.local_id(slot)).visibility)
            }) == Visibility::Visible
        }
    }
}

/// [`paints_with`] when a presented lookup is available, else [`paints`].
pub(crate) fn paints_opt(
    kernel: &Kernel,
    presented: Option<&dyn Fn(ViewId) -> super::Presented>,
    id: ViewId,
    reveal: Option<ViewId>,
) -> bool {
    match presented {
        Some(p) => paints_with(kernel, p, id, reveal),
        None => paints(kernel, id, reveal),
    }
}

/// Whether `id` paints, is hit, and is exposed. In a ghost, [`revealed`];
/// otherwise the computed `visibility` (inherited). A missing node does not
/// veto a caller that already has nothing to draw.
pub(crate) fn paints(kernel: &Kernel, id: ViewId, reveal: Option<ViewId>) -> bool {
    match reveal {
        Some(root) => revealed(kernel, id, root),
        None => kernel.node(id).is_none_or(|n| {
            n.computed_row(exact_kernel::StyleId::Visibility, |s| s.visibility)
                == exact_kernel::Visibility::Visible
        }),
    }
}

/// Whether `id` shows in the ghost of `root`: the nearest `visibility` set
/// on it or an ancestor below the ghost's root decides, as in the web's
/// clone whose root alone is made visible (`group-glue.js`); none set shows.
pub(crate) fn revealed(kernel: &Kernel, id: ViewId, root: ViewId) -> bool {
    revealed_with(kernel, None, id, root)
}

fn revealed_with(
    kernel: &Kernel,
    presented: Option<&dyn Fn(ViewId) -> super::Presented>,
    id: ViewId,
    root: ViewId,
) -> bool {
    let arena = kernel.arena();
    let mut at = arena.key_of(id).map(|k| k.index);
    while let Some(slot) = at {
        let local = arena.local_id(slot);
        if local == root {
            return true;
        }
        if let Some(v) = presented.and_then(|p| p(local).visibility) {
            return v == exact_kernel::Visibility::Visible;
        }
        let style = arena.style(slot);
        if style.mask.has(exact_kernel::StyleId::Visibility) {
            return style.visibility == exact_kernel::Visibility::Visible;
        }
        at = arena.parent(slot);
    }
    true
}

/// The painting scope for `node` (`roles::authored_accent`): the roles drawn
/// in the accent read the nearest `accent-color` it or an ancestor authored,
/// as Apple's tint and the web's `var(--exact-accent, AccentColor)` do.
pub(crate) fn accent_scope(node: &NodeRef<'_>) -> exact_kernel::style::roles::AccentScope {
    exact_kernel::style::roles::authored_accent(accent_of(node))
}

/// [`accent_scope`] read from the tree, for painting `node` outside the walk's
/// scope for it. The walk enters one at each box from the root down, where
/// `accent-color: AccentColor` keeps the accent authored above it
/// ([`roles::authored_accent`]): read from below, that is the first other
/// value up the tree.
///
/// [`roles::authored_accent`]: exact_kernel::style::roles::authored_accent
pub(crate) fn tree_accent_scope(
    kernel: &Kernel,
    node: &NodeRef<'_>,
) -> exact_kernel::style::roles::AccentScope {
    use exact_kernel::style::roles;
    let kept = |accent: &Option<ColorValue>| matches!(accent, Some(ColorValue::Role(id)) if *id == roles::accent());
    let authored = std::iter::successors(Some(*node), |node| kernel.node(node.parent?))
        .map(|node| accent_of(&node))
        .find(|accent| !kept(accent))
        .flatten();
    roles::authored_accent(authored)
}

/// The nearest `accent-color` `node` or an ancestor authored.
pub(crate) fn accent_of(node: &NodeRef<'_>) -> Option<exact_kernel::ColorValue> {
    node.computed_row(StyleId::AccentColor, |s| s.accent_color)
}

#[cfg(test)]
mod tests {
    use super::{paints, Inherited};
    use crate::presenter::{PainterChoice, Presenter};
    use exact_kernel::{PointerEvents, StyleId};

    #[test]
    fn inherited_enter_matches_ancestor_walks() {
        let source = r##"
component App
  view
    view testId="root" visibility="hidden" pointer-events="none" accent-color="#112233"
      view testId="parent"
        view testId="child" visibility="visible" pointer-events="auto"
          view testId="leaf"
"##;
        let (p, error) = Presenter::boot_with(
            &crate::test_plan(source),
            (),
            (100., 100.),
            1.,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        assert!(error.is_none(), "{error:?}");
        let k = p.host().kernel();
        let id = |name| k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id;
        let (root, parent, child, leaf) = (id("root"), id("parent"), id("child"), id("leaf"));

        for reveal in [None, Some(parent)] {
            let mut slot = None;
            let identity = |_: exact_kernel::ViewId| super::super::Presented::IDENTITY;
            for node_id in [root, parent, child, leaf] {
                let node = k.node(node_id).unwrap();
                let (vis, pe, _scope, _saved) =
                    Inherited::enter(&mut slot, k, &identity, &node, None, reveal);
                assert_eq!(vis, paints(k, node_id, reveal));
                assert_eq!(
                    pe,
                    node.computed_row(StyleId::PointerEvents, |s| s.pointer_events)
                );
                assert_eq!(slot.unwrap().accent, super::super::accent_of(&node));
            }
            // Mismatched parent in slot falls back to full ancestor walk.
            let leaf_node = k.node(leaf).unwrap();
            let mut stale = Some(Inherited {
                node: root,
                visible: true,
                pointer_events: PointerEvents::Auto,
                accent: None,
            });
            let (vis, pe, _scope, _) =
                Inherited::enter(&mut stale, k, &identity, &leaf_node, None, reveal);
            assert_eq!(vis, paints(k, leaf, reveal));
            assert_eq!(
                pe,
                leaf_node.computed_row(StyleId::PointerEvents, |s| s.pointer_events)
            );
            assert_eq!(stale.unwrap().accent, super::super::accent_of(&leaf_node));
        }
    }
}
