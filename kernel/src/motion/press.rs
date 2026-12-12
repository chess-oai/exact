//! How a press moves each property it changes (LLP 1061 D7 "Timing"): the
//! rule every host that times a press itself reads.
use crate::{StyleId, StyleProps};
use exact_motion::{Property, Transition};

/// What a press moves, each on its own timing, in the order hosts list them.
pub const PRESS_PROPERTIES: [Property; 5] = [
    Property::BackgroundColor,
    Property::Color,
    Property::Opacity,
    Property::Translate,
    Property::Scale,
];

/// Who times a press property at an edge.
#[derive(Debug, Clone, PartialEq)]
pub enum PressTiming {
    /// Item 1: the item of the governing written `transition` that covers
    /// the property, which plays as [`Transition::governing`] says.
    Authored(Transition),
    /// Item 2: no `transition` is written for the edge, so the platform's.
    Platform,
}

/// Whether a node with `style` writes a pressed value for `property`.
pub fn presses(style: &StyleProps, property: Property) -> bool {
    let has = |row| style.mask.has(row);
    match property {
        Property::BackgroundColor => has(StyleId::PressBackgroundColor),
        Property::Color => has(StyleId::PressColor),
        Property::Opacity => has(StyleId::PressOpacity) || has(StyleId::PressOpacityTo),
        Property::Translate => has(StyleId::PressTranslate) || has(StyleId::PressTranslatePercent),
        Property::Scale => style.press_scale != 1.,
        _ => false,
    }
}

/// Whether `:active` writes a `transition`, an empty one included.
pub fn writes_press_transition(style: &StyleProps) -> bool {
    style
        .mask
        .union(style.written)
        .has(StyleId::PressTransition)
}

/// How a press edge (`down`: going in) moves `property` of a node with
/// `style`, or `None` when it lands at once: the node presses no such
/// property, or the written list that governs the edge leaves it out. Going
/// in, `:active`'s list governs where it is written, else the node's own;
/// coming back, the node's own.
pub fn press_timing(style: &StyleProps, property: Property, down: bool) -> Option<PressTiming> {
    if !presses(style, property) {
        return None;
    }
    let written = style.mask.union(style.written);
    let (row, list) = if down && written.has(StyleId::PressTransition) {
        (StyleId::PressTransition, &style.press_transition)
    } else if written.has(StyleId::Transition) {
        (StyleId::Transition, &style.transition)
    } else {
        return Some(PressTiming::Platform);
    };
    // A list written but cleared (`none`) covers nothing.
    if !style.mask.has(row) {
        return None;
    }
    list.matching(property).cloned().map(PressTiming::Authored)
}
