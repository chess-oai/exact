//! The layout lint (LLP 1017 P1d): first-frame checks that run once the runner
//! has booted and laid out at [`crate::LINT_VIEWPORT`].

use crate::{BakeError, LINT_VIEWPORT};
use exact_kernel::{Dimension, Kernel, NodeType, Offer, PropValue};
use exact_runner::{DataSource, Runner};

/// The layout lint (LLP 1017 P1d): the compiler cannot see layout, bake can.
/// The first frame is laid out at [`LINT_VIEWPORT`] on the monospace
/// measurer, and two things the diaries lost hours to are refused with the
/// node's name: a `scroll` that is exactly as tall as its children with
/// nothing bounding it (it grows, and never scrolls — 0102, 0103), and a
/// pressable with zero area (nothing can press it — valet 0003). A pressable
/// holding an image or a canvas is exempt: their size is the host's.
/// A pressable no person can reach (under `display: none`, in a closed `dialog`,
/// `inert`, or with computed `visibility` other than `visible`) is skipped.
///
/// Unanswered (`answered` false, [`crate::check`]), a verdict that could rest on a
/// placeholder is not given: an empty list's `scroll`, or a button whose
/// label is a resource's empty zero. A zero-area pressable is still refused
/// if its own `width` or `height` is explicitly zero.
pub(crate) fn lint<D: DataSource>(runner: &mut Runner<D>, answered: bool) -> Result<(), BakeError> {
    // Unanswered (`contract::check`) skips unbounded-scroll checks and only
    // refuses a pressable or button whose own width or height is explicitly 0.
    // Skip Taffy layout entirely when no live node can trigger that refusal.
    if !answered {
        let kernel = runner.kernel();
        let needs_layout = kernel
            .rows(None)
            .unwrap_or_default()
            .into_iter()
            .any(|row| {
                let Some(node) = kernel.node(row.id) else {
                    return false;
                };
                (node.node_type == NodeType::Pressable
                    || (node.node_type == NodeType::Control
                        && node.props.str(exact_kernel::PropId::Type) == Some("button")))
                    && has_zero_dimension(node)
                    && !hidden(kernel, node)
                    && !in_placeholder(kernel, node)
            });
        if !needs_layout {
            return Ok(());
        }
    }
    let (w, h) = LINT_VIEWPORT;
    let roots = runner.roots();
    for root in &roots {
        let site = runner.site_of(*root).map(|(site, _)| site);
        runner
            .kernel_mut()
            .compute_layout(*root, Offer::definite(w, h))
            .map_err(|e| BakeError::Lint {
                site,
                id: "bake-layout",
                message: format!("the first frame does not lay out: {e:?}"),
            })?;
    }
    let kernel = runner.kernel();
    for row in kernel.rows(None).unwrap_or_default() {
        let Some(node) = kernel.node(row.id) else {
            continue;
        };
        let test_id = node.props.iter().find_map(|(id, v)| match v {
            PropValue::Str(s) if id.name() == "testId" => Some(s.to_string()),
            _ => None,
        });
        let at = match &test_id {
            Some(t) => format!("`{}` testId=\"{t}\"", node.node_type.name()),
            None => format!("`{}` #{}", node.node_type.name(), node.id),
        };
        match node.node_type {
            NodeType::ScrollView | NodeType::List if answered => {
                if node.node_type == NodeType::List
                    && !node.props.iter().any(|(id, value)| {
                        id == exact_kernel::PropId::Virtualized
                            && matches!(value, PropValue::Bool(true))
                    })
                {
                    continue;
                }
                let s = node.style;
                if matches!(s.overflow_y, exact_kernel::Overflow::Hidden) {
                    continue;
                }
                let unbounded = s.height.is_content_sized()
                    && s.max_height.is_content_sized()
                    && s.flex_grow == 0.0;
                if !unbounded {
                    continue;
                }
                // The children's extent below the node's top, in its own space.
                let extent = node
                    .children()
                    .iter()
                    .filter_map(|c| kernel.node(*c))
                    .map(|c| c.frame.y + c.frame.height - node.frame.y)
                    .fold(0.0f32, f32::max);
                let bottom_padding = match s.padding_bottom {
                    Dimension::Points(p) => p,
                    _ => 0.0,
                };
                if extent > 0.0 && (node.frame.height - (extent + bottom_padding)).abs() < 0.5 {
                    return Err(BakeError::Lint {
                        site: runner.site_of(node.id).map(|(site, _)| site),
                        id: "bake-scroll-unbounded",
                        message: format!(
                            "{at} is exactly as tall as its children ({:.0} pt) at {w:.0}×{h:.0} and nothing bounds it, so it grows with its content and never scrolls — give it a `height`, `max-height`, or `flex`",
                            node.frame.height
                        ),
                    });
                }
            }
            NodeType::Pressable | NodeType::Control
                if node.node_type == NodeType::Pressable
                    || node.props.str(exact_kernel::PropId::Type) == Some("button") =>
            {
                if hidden(kernel, node) {
                    continue;
                }
                if node.frame.width > 0.0 && node.frame.height > 0.0 {
                    continue;
                }
                if (!answered && !has_zero_dimension(node)) || in_placeholder(kernel, node) {
                    continue;
                }
                let mut stack = node.children();
                let mut replaced = false;
                while let Some(id) = stack.pop() {
                    if let Some(c) = kernel.node(id) {
                        if matches!(c.node_type, NodeType::Image | NodeType::Canvas) {
                            replaced = true;
                            break;
                        }
                        stack.extend(c.children());
                    }
                }
                if !replaced {
                    return Err(BakeError::Lint {
                        site: runner.site_of(node.id).map(|(site, _)| site),
                        id: "bake-zero-size",
                        message: format!(
                            "{at} has zero area ({:.0}×{:.0}) at {w:.0}×{h:.0}, so nothing can press it — give it children or a size",
                            node.frame.width, node.frame.height
                        ),
                    });
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Whether a node is in the split's own placeholder (LLP 1116.006 D2): no box
/// but where a wide window's split shows it, which this layout is not.
fn in_placeholder(kernel: &Kernel, node: exact_kernel::NodeRef<'_>) -> bool {
    let mut at = Some(node);
    while let Some(n) = at {
        if n.props.str(exact_kernel::PropId::NavigationSplit) == Some("placeholder") {
            return true;
        }
        at = n.parent.and_then(|p| kernel.node(p));
    }
    false
}

fn has_zero_dimension(node: exact_kernel::NodeRef<'_>) -> bool {
    let zero = |d: Dimension| matches!(d, Dimension::Points(p) if p == 0.0);
    zero(node.style.width.clone()) || zero(node.style.height.clone())
}

fn hidden(kernel: &Kernel, node: exact_kernel::NodeRef<'_>) -> bool {
    if !kernel.is_reachable(node.id) {
        return true;
    }
    let mut at = Some(node);
    for _ in 0..kernel.live_count() {
        let Some(n) = at else {
            return false;
        };
        if kernel.is_closed_dialog(n.id) {
            return true;
        }
        at = n.parent.and_then(|p| kernel.node(p));
    }
    debug_assert!(at.is_none(), "parent chain exceeded live node count");
    at.is_some()
}
