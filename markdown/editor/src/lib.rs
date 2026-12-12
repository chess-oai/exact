//! WYSIWYG Markdown editing over the source string.
//!
//! @ref LLP 1045 D1/D5 — the editor's value is the Markdown source and nothing
//! else. Syntax is hidden, never removed: a host draws [`Editor::lines`], one
//! per source line, with [`view::HIDDEN`] segments kept out of layout, so the
//! drawn text is the source and the platform's own typing, composition and
//! spelling work on it directly. What the platform must not decide — where a
//! caret sits around hidden syntax, what Backspace removes, where typed text
//! goes beside a bold word, list Return, pending formats, undo — is decided
//! here, once, for every host.
//!
//! Optional by construction: nothing below the hosts depends on this crate,
//! and the web ships it as its own wasm (`abi`), fetched when a textarea with
//! Markdown or atoms mounts. Offsets are UTF-16 code units, as in `exact-markdown`.

#![deny(unsafe_code)]
#![deny(missing_docs)]

mod direction;
mod editor;
mod projection;
mod selection;
mod text;
pub mod view;

/// The wasm exports the web host's `markup-editor.js` calls. Only the wasm
/// build has them: a native host that links this crate for
/// [`link_destinations`] exports none of them.
#[cfg(target_arch = "wasm32")]
pub mod abi;

pub use direction::{auto_directions, auto_directions_atoms, AUTO_LTR, AUTO_NONE, AUTO_RTL};
pub use editor::{Change, Editor, Facts, Input, Outcome, Selected, SelectionMode};
pub use projection::Deco;
pub use view::Line;

/// Each link's and image's `[` (or `![`) and `](target)` in `styled`, in
/// UTF-16 code units: the destinations a host with active-block syntax reveal
/// (Apple, LLP 1045 D5) keeps out of layout even in blocks the selection
/// touches, with the opener a deletion keeps beside a kept destination. A
/// link whose syntax the styler never hides (`LinkSyntax::hides`) is left out.
pub fn link_destinations(styled: &exact_markdown::Styled) -> Vec<[u32; 4]> {
    styled
        .links
        .iter()
        .filter(|l| l.hides)
        .map(|l| [l.open.start, l.open.end, l.close.start, l.close.end])
        .collect()
}
