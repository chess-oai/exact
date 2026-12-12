//! Whether the Canvas recorder gives a node a layer and its reader can play
//! these properties of it as CSS does ([`playable`]).

use super::node_u64;
use exact_kernel::svg::Paint;
use exact_kernel::{Dimension, NodeType};
use exact_motion::Property;

/// Whether the reader can show these animated properties of `n` as CSS
/// does: a box's transform and opacity; an SVG element's opacity; a filled
/// circle's radius as a scale about its centre.
pub(super) fn playable(
    kernel: &exact_kernel::Kernel,
    engine: &exact_motion::Engine,
    n: &exact_kernel::NodeRef<'_>,
    props: &[Property],
) -> bool {
    // What the host paints over the node's own (a press, a look: LLP 1061 D7,
    // LLP 1121 D8; a symbol's effect: LLP 1077 D12) is composed where the
    // engine samples, so it stays there.
    if (props.iter()).any(|p| {
        crate::host::press::paints_over(n, *p) || crate::paint::symbol_effect::composes(n, *p)
    }) {
        return false;
    }
    // A paragraph draws its runs (`paint/inline_opacity.rs`).
    if n.is_inline_run()
        || exact_kernel::svg::in_blended_scene(kernel, n)
        || layerless(kernel, engine, n)
    {
        return false;
    }
    if props.contains(&Property::Opacity) && in_header(kernel, n) {
        return false;
    }
    let s = n.style;
    let svg = n.node_type.is_svg_element();
    let served = |p: &Paint| matches!(p, Paint::Url(..));
    let turns = props
        .iter()
        .any(|p| matches!(p, Property::Translate | Property::Scale | Property::Rotate));
    let node_id = exact_kernel::motion::motion_node(n.key);
    if props.contains(&Property::Transform)
        || (turns
            && (engine.is_active(node_id, Property::Transform)
                || engine.presented_transform(node_id).is_some()))
    {
        return false;
    }
    if (!svg || turns) && exact_kernel::motion::rotation_needs_sampling(s)
        || !svg && s.translate_z != 0.0
    {
        return false;
    }
    // The reader turns and scales a layer along the screen's axes: by what it
    // plays, and by every active or resting `rotate` and `scale` of the node
    // under a played move (all three share `LOWER_TRANSFORM` / `LAYER_BASE`).
    // CSS turns and scales it along the axes of the boxes around it (CSS
    // Transforms 1 §6). A move alone the layer's matrix carries. A played
    // scale counts as uneven: its tracks are not read here.
    let node = node_u64(n.key);
    let has_track = |prop: Property| {
        engine.is_active(node, prop)
            || engine.transition_ends(node, prop).is_some()
            || engine
                .animation_plays(node)
                .iter()
                .any(|p| p.animation.keyframes.properties().contains(&prop))
    };
    let scales = props.contains(&Property::Scale) || (turns && has_track(Property::Scale));
    let rotates = props.contains(&Property::Rotate) || (turns && has_track(Property::Rotate));
    let spins = scales
        || rotates
        || turns
            && (s.rotate != 0.0
                || s.scale.x != 1.0
                || s.scale.y != 1.0
                || engine
                    .value(node, Property::Rotate)
                    .is_some_and(|v| v.x != 0.0)
                || engine
                    .value(node, Property::Scale)
                    .is_some_and(|v| v.x != 1.0 || v.y != 1.0));
    let stretches = scales
        || turns
            && (s.scale.x != s.scale.y
                || engine
                    .value(node, Property::Scale)
                    .is_some_and(|v| v.x != v.y));
    if spins
        && match ancestor_shape(kernel, engine, n) {
            Shape::Upright => false,
            Shape::Turned => stretches,
            Shape::Other => true,
        }
    {
        return false;
    }
    if svg {
        // The scene keeps an animated element's transform in parts about its
        // origin; a non-scaling stroke would scale, a clip or effect would not
        // move, and a blend reads the backdrop, which a layer does not hold.
        let moves = props
            .iter()
            .any(|p| matches!(p, Property::Cx | Property::Cy));
        if !s.filter.is_none()
            || s.mix_blend_mode != exact_kernel::MixBlendMode::Normal
            || s.rare.svg_mask.url().is_some()
            || s.rare.clip_path.url().is_some()
            || s.rare.clip_path.has_path()
            || served(&s.fill)
            || served(&s.stroke)
            || (turns && s.vector_effect == exact_kernel::VectorEffect::NonScalingStroke)
        {
            return false;
        }
        let point = |d: Dimension| matches!(d, Dimension::Points(_));
        // A circle's centre is a translation of its drawing, when its centre
        // is a length; not with a turn (two pivots).
        if moves
            && (n.node_type != NodeType::SvgCircle
                || turns
                || !point(s.cx.clone())
                || !point(s.cy.clone()))
        {
            return false;
        }
        // A radius scales the whole drawing: a fill alone. A dash offset is one
        // stroked path's phase; the two in one layer would scale the dash.
        if props.contains(&Property::R) {
            return n.node_type == NodeType::SvgCircle
                && !turns
                && matches!(s.stroke, Paint::None)
                && !props.contains(&Property::StrokeDashoffset)
                && matches!(s.r, Dimension::Points(r) if r > 0.0);
        }
        if props.contains(&Property::StrokeDashoffset) {
            return !turns && n.node_type.is_svg_shape() && !matches!(s.stroke, Paint::None);
        }
        return true;
    }
    !props.contains(&Property::R)
}

/// How a box's `rotate`, `scale` and `transform` list map the plane, for the
/// reader's turn and scale of a layer inside it, which it applies along the
/// screen's axes. Ordered from what keeps the most to what keeps the least.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Shape {
    /// A move and an even scale (a half turn included): a turn and a scale
    /// inside it land as CSS composes them.
    Upright,
    /// A turn besides: an even scale and a turn inside it land, an uneven
    /// scale stretches along the screen's axes, not the box's.
    Turned,
    /// A shear, a reflection, an uneven scale or no inverse: neither lands.
    Other,
}

fn matrix_shape([a, b, c, d, ..]: [f64; 6]) -> Shape {
    let size = a.abs().max(b.abs()).max(c.abs()).max(d.abs());
    let near = |x: f64, y: f64| (x - y).abs() <= 1e-9 * size;
    if !(size > 0.0 && size.is_finite() && near(a, d) && near(b, -c)) {
        Shape::Other
    } else if near(b, 0.0) {
        Shape::Upright
    } else {
        Shape::Turned
    }
}

/// The least a box keeps of its `rotate` and `scale`, and of its list,
/// each taken alone. A box whose `translate`, `rotate` or `scale` the reader
/// plays records only its list around what it holds (`Presented::unplayed`),
/// so the two must not cancel: under `scale="2 1"` and `scaleX(0.5)` the
/// recorded matrix is the uneven list alone.
fn shape(style: &exact_kernel::StyleProps) -> Shape {
    use exact_kernel::svg::transform::{mul_f64, TransformFn};
    let own = mul_f64(
        TransformFn::Rotate(style.rotate, 0.0, 0.0).matrix_f64(),
        TransformFn::Scale(style.scale.x, style.scale.y).matrix_f64(),
    );
    let list = (!style.transform.0.is_empty()).then(|| style.transform.matrix_f64());
    list.map_or(matrix_shape(own), |list| {
        matrix_shape(own).max(matrix_shape(list))
    })
}

/// Whether `node` has a running `prop` transition, hold, or keyframe
/// animation that the engine samples (the reader does not play it).
pub(super) fn engine_running(engine: &exact_motion::Engine, node: u64, prop: Property) -> bool {
    if engine.is_active(node, prop) && !engine.is_played(node, prop) {
        return true;
    }
    if engine.lowered_for(node, prop) {
        return false;
    }
    let now = engine.sample_time();
    let bound = engine.timeline_binding(node).is_some();
    engine.animation_plays(node).iter().any(|play| {
        play.animation.keyframes.properties().contains(&prop)
            && (play.hold.is_none() && play.local(now) < play.animation.end_time()
                || bound && play.follows_timeline() && play.hold.is_some_and(|h| !h.is_nan()))
    })
}

fn ancestor_node_shape(engine: &exact_motion::Engine, a: &exact_kernel::NodeRef<'_>) -> Shape {
    use exact_kernel::svg::transform::{mul_f64, TransformFn};
    let aid = node_u64(a.key);
    if engine.is_active(aid, Property::Transform)
        || engine.presented_transform(aid).is_some()
        || engine_running(engine, aid, Property::Transform)
    {
        return Shape::Other;
    }
    if engine_running(engine, aid, Property::Scale) {
        return Shape::Other;
    }
    let mut out = shape(a.style);
    if engine_running(engine, aid, Property::Rotate) {
        out = out.max(Shape::Turned);
    }
    // A settled `forwards`-filled or paused engine animation still records
    // its presented `rotate`/`scale` around descendants.
    let rot = (!engine.lowered_for(aid, Property::Rotate))
        .then(|| {
            engine.animated(
                aid,
                Property::Rotate,
                exact_motion::Value::scalar(f64::from(a.style.rotate)),
            )
        })
        .flatten();
    if rot.is_some_and(|v| v.y != 0.0 || v.z != 0.0) {
        return Shape::Other;
    }
    let scl = (!engine.lowered_for(aid, Property::Scale))
        .then(|| {
            engine.animated(
                aid,
                Property::Scale,
                exact_motion::Value::new(f64::from(a.style.scale.x), f64::from(a.style.scale.y)),
            )
        })
        .flatten();
    if rot.is_some() || scl.is_some() {
        let r = rot.map_or(a.style.rotate, |v| {
            exact_motion::rotation::presented(v).x as f32
        });
        let sx = scl.map_or(a.style.scale.x, |v| v.x as f32);
        let sy = scl.map_or(a.style.scale.y, |v| v.y as f32);
        let own = mul_f64(
            TransformFn::Rotate(r, 0.0, 0.0).matrix_f64(),
            TransformFn::Scale(sx, sy).matrix_f64(),
        );
        out = out.max(matrix_shape(own));
    }
    out
}

fn ancestor_shape(
    kernel: &exact_kernel::Kernel,
    engine: &exact_motion::Engine,
    n: &exact_kernel::NodeRef<'_>,
) -> Shape {
    ancestors(kernel, n)
        .filter(|a| !a.node_type.is_svg_element())
        .map(|a| ancestor_node_shape(engine, &a))
        .max()
        .unwrap_or(Shape::Upright)
}

/// Active `rotate`, `scale`, or `transform` animations/transitions on `n` or
/// an ancestor (when sampled by the engine rather than played by the reader)
/// that keep a held transform play off the reader until they finish.
pub(super) fn awaited_transform<'k>(
    kernel: &'k exact_kernel::Kernel,
    engine: &'k exact_motion::Engine,
    n: &exact_kernel::NodeRef<'k>,
) -> impl Iterator<Item = (u64, Property)> + 'k {
    let own = node_u64(n.key);
    let shape = ancestor_shape(kernel, engine, n);
    let watch_rotate =
        shape == Shape::Other && engine.transition_ends(own, Property::Rotate).is_some();
    let watch_scale =
        shape != Shape::Upright && engine.transition_ends(own, Property::Scale).is_some();
    let watch_own_tf = engine.transition_ends(own, Property::Transform).is_some();
    let own_watches = [
        watch_rotate.then_some((own, Property::Rotate)),
        watch_scale.then_some((own, Property::Scale)),
        watch_own_tf.then_some((own, Property::Transform)),
    ]
    .into_iter()
    .flatten();
    let around = ancestors(kernel, n)
        .filter(|a| !a.node_type.is_svg_element())
        .flat_map(move |a| {
            let aid = node_u64(a.key);
            [
                (
                    engine.transition_ends(aid, Property::Transform).is_some()
                        || engine_running(engine, aid, Property::Transform),
                    Property::Transform,
                ),
                (
                    engine_running(engine, aid, Property::Scale),
                    Property::Scale,
                ),
                (
                    engine_running(engine, aid, Property::Rotate),
                    Property::Rotate,
                ),
            ]
            .into_iter()
            .filter_map(move |(runs, p)| runs.then_some((aid, p)))
        });
    own_watches.chain(around)
}

/// Whether a box around `n` draws it where the Canvas recorder opens no
/// reader layer: a canvas, whose surface may place its children or
/// composite them into its texture (LLP 1014 D2, D5), as only the loaded
/// surface says; one turned or moved in depth (`rotate` about another axis
/// than z, `translate` in z), which the painter projects as one plane
/// (`paint/space.rs`); or one with a `filter`, which the painter may run on
/// the CPU into a picture (`paint/box_filter.rs`). The reader runs a filter
/// only from Android 12 and within a size budget (`canvas/filter.rs`), which
/// only the paint settles. So does, while it runs, a transition that does
/// either to a box around `n`, or that turns `n` itself ([`awaited`]).
fn layerless(
    kernel: &exact_kernel::Kernel,
    engine: &exact_motion::Engine,
    n: &exact_kernel::NodeRef<'_>,
) -> bool {
    ancestors(kernel, n).any(|a| {
        a.node_type == NodeType::Canvas
            || exact_kernel::motion::rotation_needs_sampling(a.style)
            || a.style.translate_z != 0.0
            || !a.style.filter.is_none()
    }) || awaited(kernel, engine, n).next().is_some()
}

/// The transitions, by box and property, that draw `n` where the recorder
/// opens no layer while they run ([`layerless`]): a `filter`'s on a box
/// around it (LLP 1003.002 D8: one to `none` keeps the picture until it
/// ends; `n`'s own is drawn in its layer), and a `rotate`'s that turns `n`
/// or a box around it about another axis than z on its way (the painter
/// projects by the presented axis).
pub(super) fn awaited<'k>(
    kernel: &'k exact_kernel::Kernel,
    engine: &'k exact_motion::Engine,
    n: &exact_kernel::NodeRef<'k>,
) -> impl Iterator<Item = (u64, Property)> + 'k {
    let turns = |a: u64| {
        (engine.transition_ends(a, Property::Rotate))
            .is_some_and(|t| !exact_motion::rotation::planar(t.from, t.to))
    };
    let own = node_u64(n.key);
    let around = ancestors(kernel, n).flat_map(move |a| {
        let a = node_u64(a.key);
        [
            (engine.is_active(a, Property::Filter), Property::Filter),
            (turns(a), Property::Rotate),
        ]
        .into_iter()
        .filter_map(move |(runs, p)| runs.then_some((a, p)))
    });
    (turns(own).then_some((own, Property::Rotate)).into_iter()).chain(around)
}

/// Whether an element is inside a `<header>` (LLP 1075.003 §9.10): a projected
/// top app bar paints its heading and subtitle at their sampled opacity, so
/// transitions and keyframes inside `<header>` stay sampled rather than
/// lowering to a page layer the bar hides.
fn in_header(kernel: &exact_kernel::Kernel, n: &exact_kernel::NodeRef<'_>) -> bool {
    ancestors(kernel, n).any(|a| a.props.str(exact_kernel::PropId::SemanticTag) == Some("header"))
}

/// `n`'s ancestors, nearest first.
pub(super) fn ancestors<'k>(
    kernel: &'k exact_kernel::Kernel,
    n: &exact_kernel::NodeRef<'k>,
) -> impl Iterator<Item = exact_kernel::NodeRef<'k>> + 'k {
    std::iter::successors(n.parent.and_then(|p| kernel.node(p)), move |a| {
        a.parent.and_then(|p| kernel.node(p))
    })
}
