//! Authored inset placement beside the shared region placement (LLP 1021 D2).
pub(in crate::presenter) use exact_kernel::position_try::area::{origin, place, History};
use exact_kernel::{Dimension, Env, StyleProps};

/// The top-left of a box `size` big asked for at `point` in `viewport`:
/// there, or on an axis where that overflows, the other way from `point`
/// (matching Apple's `PositionArea.at` and web `neutral.css`'s
/// `--exact-inset-start`/`-up`), clamped inside `viewport` only when neither
/// side fits (LLP 1021 D2).
pub(in crate::presenter) fn at_point(
    point: (f32, f32),
    size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let axis = |at: f32, length: f32, high: f32| {
        if at + length <= high {
            at.max(0.)
        } else if at - length >= 0. {
            at - length
        } else {
            at.min(high - length).max(0.)
        }
    };
    (
        axis(point.0, size.0, viewport.0),
        axis(point.1, size.1, viewport.1),
    )
}

/// Place a platform menu with an authored `position-area` (not `none`),
/// keeping persistent fallback history on `top::Open` across re-measures,
/// anchor moves and document-direction changes (CSS Anchor Positioning 1
/// §3.1, §6.5; #2788). `safe_y` is `(top, bottom)` system-bar insets so
/// Android popup windows stay clear of status and navigation bars.
#[allow(clippy::too_many_arguments)]
pub(in crate::presenter) fn menu_origin(
    style: &StyleProps,
    env: &Env,
    containing_block: exact_kernel::Direction,
    anchor: (f32, f32, f32, f32),
    size: (f32, f32),
    window: (f32, f32),
    safe_y: (f32, f32),
    history: &mut History,
) -> (f32, f32) {
    let shifted = (anchor.0, anchor.1 - safe_y.0, anchor.2, anchor.3);
    let bounds = (window.0, (window.1 - safe_y.0 - safe_y.1).max(0.0));
    let at = origin(style, env, containing_block, shifted, size, bounds, history);
    (at.0, at.1 + safe_y.0)
}

/// Whether authored CSS insets place an in-page popover directly at its CSS
/// `viewport_origin` without point-flipping: any authored `right` or `bottom`,
/// or authored `left`/`top` with explicit `position-try-fallbacks: none`, when
/// no `position-area` is authored (LLP 1021 D2; matches web
/// `data-exact-inset-author`).
pub(in crate::presenter) fn authored_inset_origin(style: &StyleProps, env: &Env) -> bool {
    if style.position_area != exact_kernel::PositionArea::None {
        return false;
    }
    let written = |d: &Dimension| d.resolve(env) != Dimension::Auto;
    if written(&style.right) || written(&style.bottom) {
        return true;
    }
    let fallbacks_none = style
        .mask
        .union(style.written)
        .has(exact_kernel::StyleId::PositionTryFallbacks)
        && style.position_try_fallbacks.css() == "none";
    fallbacks_none && (written(&style.left) || written(&style.top))
}

/// Where a popover's authored `left` and `top` put its border box in a
/// viewport `viewport` big (LLP 1021 D2), `style` its computed one with its
/// pairs placed (`NodeRef::placed_style`): past its margin, as CSS places a
/// fixed box by its insets; an axis with none at its margin. `None` when it
/// writes neither (or writes `right` or `bottom`, which use CSS
/// `viewport_origin`), and its invoker places it; `None` too under an authored
/// `position-area`, which CSS lets win. A host presents it as it presents a
/// context menu at that point.
pub(in crate::presenter) fn inset_point(
    style: &StyleProps,
    env: &Env,
    viewport: (f32, f32),
) -> Option<(f32, f32)> {
    if style.position_area != exact_kernel::PositionArea::None {
        return None;
    }
    let written = |d: &Dimension| (d.resolve(env) != Dimension::Auto).then(|| d.clone());
    if written(&style.right).is_some() || written(&style.bottom).is_some() {
        return None;
    }
    let (left, top) = (written(&style.left), written(&style.top));
    if left.is_none() && top.is_none() {
        return None;
    }
    let at = |inset: Option<Dimension>, margin: Dimension, basis: f32| {
        inset.map_or(0., |d| d.at_basis(env, basis)) + margin.at_basis(env, viewport.0)
    };
    Some((
        at(left, style.margin_left.clone(), viewport.0),
        at(top, style.margin_top.clone(), viewport.1),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_point_flips_and_clamps_inside_the_viewport() {
        // When flipping to the other side of the point fits, open there rather than clamping.
        assert_eq!(
            at_point((280., 190.), (80., 50.), (300., 200.)),
            (200., 140.)
        );
        // `left=300 width=100` in a 360 px window flips to 200 (not clamped to 260).
        assert_eq!(
            at_point((300., 20.), (100., 50.), (360., 640.)),
            (200., 20.)
        );
        // When neither side fits, clamp into the viewport.
        assert_eq!(
            at_point((150., 80.), (250., 160.), (360., 200.)),
            (110., 40.)
        );
    }

    #[test]
    fn placed_logical_inset_moves_to_right_under_rtl() {
        let mut s = StyleProps::default();
        for (id, v) in [
            (exact_kernel::StyleId::InsetInlineSides, "logical"),
            (exact_kernel::StyleId::Left, "40px"),
        ] {
            s.set_dynamic(id, &exact_kernel::StyleValue::Text(v.into()))
                .unwrap();
            s.written.set(id);
        }
        let mut ltr = s.clone();
        ltr.place_sides(exact_kernel::Direction::Ltr);
        assert_eq!(
            inset_point(&ltr, &Env::default(), (300., 200.)),
            Some((40., 0.))
        );
        let mut rtl = s;
        rtl.place_sides(exact_kernel::Direction::Rtl);
        assert_eq!(inset_point(&rtl, &Env::default(), (300., 200.)), None);
        assert_eq!(rtl.right, Dimension::Points(40.));
    }
}

#[cfg(test)]
#[path = "area_tests.rs"]
mod area_tests;
