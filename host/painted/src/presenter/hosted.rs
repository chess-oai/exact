//! Text fields the shell hosts (LLP 1115.001 D8). On Android each `input`
//! of a text type and each `textarea` is the framework's own `EditText`,
//! over the container this host paints (`paint/field.rs`). The text, the
//! caret, the selection, the keyboard and the composition are the
//! platform's; the node, its box, its value as the app sees it and the
//! focus are the presenter's. What crosses is this:
//!
//! - **What the reader is told** ([`Presenter::reader_fields`]), with each
//!   frame: every live field, where its content box was painted and under
//!   which clip, which scroller's rows it moves with, what it shows, and
//!   how it looks and what keyboard it asks for. A field a statement leaves
//!   out is gone. A field's **generation** moves on when its node is
//!   renewed for another row's item (LLP 1078): the reader's view then
//!   starts over, with no selection and no undo of the last item's.
//! - **A touch** in a field's box is the field's, not the presenter's:
//!   [`Presenter::reader_under`] says which hosted field is under a point,
//!   by the presenter's own hit test, so a field under a bar or a sheet is
//!   not touched through it.
//! - **What the reader tells back**: the field took or lost the focus
//!   ([`Presenter::reader_field_focused`]), its text changed
//!   ([`Presenter::reader_field_edited`]), its selection moved
//!   ([`Presenter::reader_field_selected`]), its action key or Tab was
//!   pressed ([`Presenter::reader_field_action`]).
//!
//! **Who owns the text.** The field does, while the person edits it. Each
//! edit the reader tells is numbered, and a statement says the last number
//! that reached here beside the value the app then shows: the reader takes
//! a told value only when it answers its newest edit, and only when it
//! differs from what the field holds. So a commit that sets the value the
//! field already has changes nothing in it (its composition and its
//! selection stand), and one that sets another replaces the text.
//!
//! **The app's value never ends a composition** (LLP 1115.000 §5, ruling 6;
//! LLP 1115.001 D8 as corrected): an action that rewrites what it hears
//! without asking `isComposing` would end a Japanese or Chinese
//! composition at its first keystroke, and on Android, where the keyboard
//! composes ordinary words, every word. The reader says when a field's
//! composition starts and ends ([`Presenter::reader_field_composing`]),
//! which the app hears as `compositionstart` and `compositionend`. While it
//! composes, a statement says the field's own text where the app's value
//! differs, so the reader changes nothing; the app's value is held here,
//! the last one, which is whatever it shows when the composition ends,
//! committed or cancelled.
//! The statement after that says it, and the reader's field takes it then.
//! An edit that ends the composition reaches the app first.
//!
//! **Composing text is reported as it composes**, as the web reports it and
//! as an Android `TextWatcher` hears it: `input` fires for each change of
//! the field's text, the composing region included. Android's keyboards
//! compose ordinary words (for autocorrect and glide typing), so reporting
//! on commit, as AppKit does, would hold every word back until its space.
//!
//! Desktop Linux hosts nothing and reads none of this ([`crate::fields`]).
use super::field::utf16_len;
use super::*;
use exact_kernel::style::roles;
use exact_kernel::{ColorValue, StyleId, StyleMask};
use exact_runner::{FieldSelection, InputDetails, SelectionDirection};
use std::collections::BTreeSet;

/// An edit the reader told, from the text before it and after, as the
/// web's `InputEvent` names it: the text put in where the two differ
/// (`insertText`, or `insertCompositionText`, which cannot be prevented,
/// while the field composes), else a deletion.
fn told_edit(before: &str, after: &str, composing: bool) -> InputDetails {
    let same = |a: &mut dyn Iterator<Item = char>, b: &mut dyn Iterator<Item = char>| {
        a.zip(b)
            .take_while(|(x, y)| x == y)
            .map(|(x, _)| x.len_utf8())
            .sum::<usize>()
    };
    let head = same(&mut before.chars(), &mut after.chars());
    let most = before.len().min(after.len()) - head;
    let tail = same(&mut before.chars().rev(), &mut after.chars().rev()).min(most);
    let inserted = &after[head..after.len() - tail];
    let input_type = match (inserted.is_empty(), composing) {
        (true, _) => "deleteContentBackward",
        (false, true) => "insertCompositionText",
        (false, false) => "insertText",
    };
    InputDetails {
        input_type: input_type.into(),
        data: (!inserted.is_empty()).then(|| inserted.to_owned()),
        cancelable: !composing,
        is_composing: composing,
    }
}

/// The action key or Tab, as the reader names it
/// ([`Presenter::reader_field_action`]): what the key said it does.
pub mod action {
    /// Enter with no action of its own (a hardware keyboard's, or the
    /// `enter` hint).
    pub const ENTER: i32 = 0;
    /// `done`.
    pub const DONE: i32 = 2;
    /// `go`.
    pub const GO: i32 = 3;
    /// `next`.
    pub const NEXT: i32 = 4;
    /// `previous`.
    pub const PREVIOUS: i32 = 5;
    /// `search`.
    pub const SEARCH: i32 = 6;
    /// `send`.
    pub const SEND: i32 = 7;
    /// Tab.
    pub const TAB: i32 = 16;
    /// Shift+Tab.
    pub const BACKTAB: i32 = 17;
}

/// A statement's flags for a field: it was painted, so its box is where
/// its view goes; it takes no touch or focus (disabled, or under a route
/// that covers it); and its own node takes a drop, so its editor marks no
/// drop place under a drag (LLP 1094.001 D5).
const PLACED: i32 = 1;
const INERT: i32 = 2;
const DROP_OWN: i32 = 4;

/// A field's look: a `textarea`, a password, disabled, read-only, no
/// autocorrect, no suggestions, italic, and whether Enter submits.
const MULTILINE: i32 = 1;
const PASSWORD: i32 = 2;
const DISABLED: i32 = 4;
const READONLY: i32 = 8;
const NO_CORRECT: i32 = 16;
const NO_SUGGEST: i32 = 32;
const ITALIC: i32 = 64;
const SUBMITS: i32 = 128;
/// Another field that can take the focus follows it in the tree: an enter
/// key left unsaid then says Next, as the platform's own field's does.
const FOLLOWED: i32 = 256;
const RTL: i32 = 512;
/// `inputmode` asks for a numeric or telephone keypad on a text input: the
/// host requests that keyboard via `EditorInfo.inputType` without installing a
/// restrictive key listener that strips decimal commas or pasted punctuation.
const KEYBOARD_HINT: i32 = 1024;
/// Composed text-decoration flags (own plus propagated in-flow ancestor lines,
/// base plus active `:hover`/`:focus-visible` looks): underline (bit 11),
/// line-through (bit 12), 3-bit underline style in bits 13..15, underline
/// `currentcolor` (bit 16), Material floating label (bit 17), 3-bit line-through
/// style in bits 18..20, line-through `currentcolor` (bit 21), and an underline
/// offset (bit 22).
const DECORATION_UNDERLINE: i32 = 2048;
const DECORATION_STRIKE: i32 = 4096;
const DECORATION_STYLE_SHIFT: i32 = 13;
/// The underline is the field's own `currentcolor`: the reader draws it in
/// the ink of what the field shows, its value's or its placeholder's.
const DECORATION_CURRENT_COLOR: i32 = 1 << 16;
/// Material paints this field's placeholder as its floating label (`paint/material.rs`):
/// the hosted `EditText` keeps the hint string for TalkBack without drawing a duplicate
/// placeholder decoration over it.
const FLOATED_LABEL: i32 = 1 << 17;
const DECORATION_STRIKE_STYLE_SHIFT: i32 = 18;
const DECORATION_STRIKE_CURRENT_COLOR: i32 = 1 << 21;
/// The underline sits at the field's `text-underline-offset` below the
/// baseline, the look's last word, rather than at the font's position.
const UNDERLINE_OFFSET: i32 = 1 << 22;
/// The words of a field's look in [`Presenter::reader_fields`].
pub(super) const LOOK_WORDS: usize = 23;

/// What the presenter keeps of one field the reader hosts.
#[derive(Debug, Default, Clone, Copy)]
struct Known {
    /// Moved on when the node is renewed for another item.
    generation: u32,
    /// The reader's last edit that reached here.
    seq: u32,
    /// Moved on when a command sets the selection, with what it set.
    select: u32,
    at: (u32, u32),
}

impl Known {
    fn renew(&mut self) {
        *self = Self {
            generation: self.generation.wrapping_add(1),
            ..Default::default()
        };
    }
}

/// A composition of a field the shell hosts.
struct Composing {
    /// The field's own text as the shell last told it: what a statement
    /// says of it until the composition ends, so a value the app writes
    /// meanwhile is held.
    own: String,
    /// The text the app last heard the field hold: what `compositionend`
    /// passes.
    heard: String,
}

/// What the presenter keeps of the fields its shell hosts.
#[derive(Default)]
pub(super) struct State {
    known: BTreeMap<ViewId, Known>,
    /// The fields that compose now.
    composing: BTreeMap<ViewId, Composing>,
    /// The fields whose shell composes with no composition here: the app
    /// ended it (the focus left, or the field took no more of it), or it
    /// began where the field took none. Their edits are told back until the
    /// shell says that composition ended.
    refused: BTreeSet<ViewId>,
    /// The last statement [`Presenter::reader_fields`] returned.
    last: Vec<i32>,
}

impl State {
    pub(super) fn composing_ids(&self) -> impl Iterator<Item = ViewId> + '_ {
        self.composing.keys().copied()
    }

    pub(super) fn known_generations(&self) -> impl Iterator<Item = (ViewId, u32)> + '_ {
        self.known.iter().map(|(&id, k)| (id, k.generation))
    }
}

fn bits(v: f32) -> i32 {
    v.to_bits() as i32
}

fn argb(c: [u8; 4]) -> i32 {
    i32::from_be_bytes([c[3], c[0], c[1], c[2]])
}

/// The keyboard a field asks for, from `inputmode`, else its `type`: 0
/// text, 1 email, 2 URL, 3 telephone, 4 digits, 5 a decimal number, 6
/// search, 7 none (`inputmode="none"`: the app has its own keys).
fn keyboard(kind: &str, mode: Option<&str>) -> i32 {
    match mode {
        Some("none") => 7,
        Some("text") => 0,
        Some("email") => 1,
        Some("url") => 2,
        Some("tel") => 3,
        Some("numeric") => 4,
        Some("decimal") => 5,
        Some("search") => 6,
        _ => match kind {
            "email" => 1,
            "url" => 2,
            "tel" => 3,
            "number" => 5,
            "search" => 6,
            _ => 0,
        },
    }
}

impl<D: DataSource> Presenter<D> {
    /// Whether a field the shell hosts is composing.
    pub(super) fn hosted_composing(&self) -> bool {
        !self.hosted.composing.is_empty()
    }

    /// The shell editor's text while it holds a composition.
    pub(crate) fn hosted_composing_text(&self, id: ViewId) -> Option<&str> {
        self.hosted.composing.get(&id).map(|c| c.own.as_str())
    }

    /// The live text fields the shell hosts, in tree order.
    fn hosted_ids(&self) -> Vec<ViewId> {
        let kernel = self.host.kernel();
        if crate::fields::hosting().is_none() || !kernel.has_type(NodeType::TextInput) {
            return Vec::new();
        }
        kernel.preorder_where(&kernel.roots(), |kind, props| {
            kind == NodeType::TextInput && props.str(PropId::Markup) != Some("markdown")
        })
    }

    /// Whether the shell hosts field `id`, a live one.
    pub(crate) fn hosts_field(&self, id: ViewId) -> bool {
        (self.host.kernel().node(id)).is_some_and(|node| crate::fields::hosts(&node))
    }

    /// The hosted field that holds the focus, if one does: the software
    /// keyboard is then that field's own (`requests.rs`).
    pub(super) fn hosted_focus(&self) -> ViewId {
        self.focus.filter(|id| self.hosts_field(*id)).unwrap_or(0)
    }

    /// The hosted field a touch on `hit` is for: `hit` itself, when the
    /// shell hosts it and it takes touches.
    pub(super) fn hosted_at(&self, hit: ViewId) -> Option<ViewId> {
        let node = self.host.kernel().node(hit)?;
        (crate::fields::hosts(&node)
            && !self.field_inert(hit)
            && !self.host.route_visibility(hit).0)
            .then_some(hit)
    }

    /// What the reader is told of the text fields it hosts, in its pixels
    /// (`scale` to a point), when that is not what it was last told
    /// (`None`). A count, then for each field, in tree order:
    ///
    /// - its id, its generation, flags (bit 0 it was painted and the box
    ///   that follows is where it goes, bit 1 it takes no touch and no
    ///   focus, bit 2 its own node takes a drop), and the scroller whose
    ///   rows it was painted among (0 none);
    /// - as float bits its content box (x, y, width, height) and the clip
    ///   it was painted under (x, y, width, height; a negative width for
    ///   none), where the last paint put them;
    /// - the number of the reader's last edit that reached here, and the
    ///   value the app shows as of it (a string: its bytes' count, then
    ///   UTF-8 padded to whole words);
    /// - its look, [`LOOK_WORDS`] words: what it is (bit 0 a `textarea`, 1 a
    ///   password, 2 disabled, 3 read-only, 4 no autocorrect, 5 no
    ///   suggestions, 6 italic, 7 Enter submits, 8 a field that can take
    ///   the focus follows it, 9 right-to-left, 10 `inputmode` is a keyboard
    ///   hint only on a text field, 11 underline, 12 line-through, 13..15
    ///   underline style 0 solid / 1 double / 2 dotted / 3 dashed / 4 wavy,
    ///   16 underline `currentcolor`, 17 Material floating label, 18..20
    ///   line-through style, 21 line-through `currentcolor`, 22 an underline
    ///   offset);
    ///   its keyboard ([`keyboard`]); its capitalization (0 none, 1 sentences,
    ///   2 words, 3 characters); its enter key (0 unsaid, 1 enter, 2 done,
    ///   3 go, 4 next, 5 previous, 6 search, 7 send); its `maxlength` (-1 none);
    ///   its alignment (0 start, 1 centre, 2 end); the colours of its
    ///   text, its placeholder, its caret, its handles and its selection
    ///   (ARGB); its font's size in pixels, weight, tracking in ems and
    ///   line height in pixels (0: the font's own) as float bits (the
    ///   weight a count); the revision, start and end of the selection
    ///   a command last set; its underline and line-through decoration
    ///   colours (ARGB) and thicknesses in pixels (0: `auto`/`from-font`) as
    ///   float bits; and its `text-underline-offset` in pixels as float bits
    ///   (0 without bit 22);
    /// - five strings: its placeholder, its `autocomplete`, its font's
    ///   file ([`crate::fields::FieldFace::family`]) and its axes as
    ///   `font-variation-settings` ([`crate::fields::FieldFace::axes`]),
    ///   then its effective OpenType features ([`crate::fields::FieldFace::features`]).
    ///
    /// A field the reader knew that a statement leaves out is gone.
    pub fn reader_fields(&mut self, scale: f32) -> Option<Vec<i32>> {
        // The fields' colours resolve its session's roles (LLP 1121 stage 5).
        let _roles = self.host.runner().bind_roles();
        let ids = self.hosted_ids();
        if ids.is_empty() {
            if !self.hosted.known.is_empty() {
                self.hosted.known.clear();
                self.hosted.composing.clear();
                self.hosted.refused.clear();
                self.brush.field_content.clear();
            }
            // The last field went: said once, with nothing in it.
            return (self.hosted.last.len() > 1).then(|| {
                self.hosted.last = vec![0];
                vec![0]
            });
        }
        let wanted: BTreeSet<ViewId> = ids.iter().copied().collect();
        self.hosted.known.retain(|id, _| wanted.contains(id));
        self.hosted.composing.retain(|id, _| wanted.contains(id));
        self.hosted.refused.retain(|id| wanted.contains(id));
        self.brush.field_content.retain(|id, _| wanted.contains(id));
        // Where the last paint put each: its box, among which rows.
        let mut painted: BTreeMap<ViewId, usize> = BTreeMap::new();
        for (at, b) in self.boxes.iter().enumerate() {
            if wanted.contains(&b.id) {
                painted.entry(b.id).or_insert(at);
            }
        }
        // The last field that can take the focus: every one before it is
        // followed by a field.
        let last = ids.iter().rposition(|id| {
            self.focusable(*id)
                && !self.top_inert(*id)
                && self.host.route_visibility(*id) == (false, false)
        });
        let mut out = vec![ids.len() as i32];
        for (at, id) in ids.into_iter().enumerate() {
            let followed = last.is_some_and(|last| at < last);
            self.field_words(id, painted.get(&id).copied(), followed, scale, &mut out);
        }
        if out == self.hosted.last {
            return None;
        }
        self.hosted.last.clone_from(&out);
        self.sync_field_drafts();
        Some(out)
    }

    /// Whether hosted field `id` takes no touch, no focus and no drag: it is
    /// disabled, under a route or top-layer surface that covers it, or in flight.
    pub(crate) fn field_inert(&self, id: ViewId) -> bool {
        let disabled = (self.host.kernel().node(id))
            .is_some_and(|n| n.props.bool(PropId::Disabled) == Some(true));
        self.host.route_visibility(id).1 || disabled || self.host.flying(id) || self.top_inert(id)
    }

    fn field_words(
        &mut self,
        id: ViewId,
        painted: Option<usize>,
        followed: bool,
        scale: f32,
        out: &mut Vec<i32>,
    ) {
        let known = *self.hosted.known.entry(id).or_default();
        let hidden = self.host.route_visibility(id).0;
        let inert = self.field_inert(id);
        let kernel = self.host.kernel();
        let place = painted
            .filter(|_| !hidden && self.display.allows(kernel, id))
            .and_then(|at| {
                let b = &self.boxes[at];
                let editing = b.editing?;
                let rect = if b.on_pixel_grid() {
                    let map = b.scroll_mapping()?;
                    let r = b.scroll_bounds_of(&map, editing)?;
                    [r.0, r.1, r.2, r.3]
                } else {
                    let r = b.scroll_rect();
                    [
                        b.rect.0 + (editing.0 - r.0),
                        b.rect.1 + (editing.1 - r.1),
                        editing.2,
                        editing.3,
                    ]
                };
                let groups = self.brush.row_groups();
                let group = groups.iter().rfind(|g| g.1 <= at && at < g.2);
                Some((b, rect, group.map_or(0, |g| g.0)))
            });
        let mut flags = 0;
        if place.is_some() {
            flags |= PLACED;
        }
        if inert {
            flags |= INERT;
        }
        if self.drop_owner(id) == 1 {
            flags |= DROP_OWN;
        }
        let group = place.as_ref().map_or(0, |p| p.2);
        out.extend([id as i32, known.generation as i32, flags, group as i32]);
        let (rect, clip) = match place {
            Some((b, rect, _)) => (
                rect,
                b.clip
                    .map_or([0.0, 0.0, -1.0, -1.0], |c| [c.0, c.1, c.2, c.3]),
            ),
            None => ([0.0; 4], [0.0, 0.0, -1.0, -1.0]),
        };
        out.extend(rect.iter().chain(&clip).map(|v| bits(v * scale)));
        out.push(known.seq as i32);
        // While it composes the field is told its own text: the app's
        // value, where it differs, is held until the composition ends.
        match self.hosted.composing.get(&id) {
            Some(c) => requests::string(out, &c.own),
            None => requests::string(out, &self.field_text(id)),
        }
        self.field_look(id, known, followed, scale, out);
    }

    /// A field's look and its keyboard, as [`Presenter::reader_fields`] has
    /// them: computed from the node, with the colours the roles resolve to
    /// in its scheme and an authored `color`, `caret-color` or
    /// `accent-color` winning.
    fn field_look(&self, id: ViewId, known: Known, followed: bool, scale: f32, out: &mut Vec<i32>) {
        let kernel = self.host.kernel();
        let Some(node) = kernel.node(id) else {
            return;
        };
        let props = node.props;
        let style = node.computed_style(StyleMask::INHERITED);
        let dark = node.color_scheme_dark().unwrap_or(self.brush.dark);
        let textarea = props.str(PropId::SemanticTag) == Some("textarea");
        let kind = exact_kernel::control::resolved_input_type(props);
        let disabled = props.bool(PropId::Disabled) == Some(true);
        let off = |id: PropId| matches!(props.str(id), Some("off" | "false"));
        let face = crate::fields::face(
            &mut self.text.borrow_mut(),
            &node.text_style(),
            textarea,
            scale,
        );
        let submits = (self.host.runner().handlers_of(id)).contains(&EventKind::Submit);
        let mut what = 0;
        for (bit, on) in [
            (MULTILINE, textarea),
            (PASSWORD, kind == "password"),
            (
                KEYBOARD_HINT,
                kind == "text"
                    && matches!(
                        props.str(PropId::InputMode),
                        Some("decimal" | "numeric" | "tel")
                    ),
            ),
            (DISABLED, disabled),
            (READONLY, props.bool(PropId::Editable) == Some(false)),
            (NO_CORRECT, off(PropId::Autocorrect)),
            (
                NO_SUGGEST,
                node.spellcheck() == Some(false) || node.writing_suggestions() == Some(false),
            ),
            (ITALIC, face.italic),
            (SUBMITS, submits),
            (FOLLOWED, followed),
            (RTL, style.direction == exact_kernel::Direction::Rtl),
        ] {
            if on {
                what |= bit;
            }
        }
        let capitalize = match props.str(PropId::Autocapitalize) {
            Some("sentences" | "on") => 1,
            Some("words") => 2,
            Some("characters") => 3,
            _ => 0,
        };
        let enter = match props.str(PropId::EnterKeyHint) {
            Some("enter") => 1,
            Some("done") => action::DONE,
            Some("go") => action::GO,
            Some("next") => action::NEXT,
            Some("previous") => action::PREVIOUS,
            Some("search") => action::SEARCH,
            Some("send") => action::SEND,
            _ => 0,
        };
        let maxlength = exact_kernel::control::text_maxlength(props).map_or(-1, |n| n as i32);
        let align = match style.text_align.physical(style.direction) {
            exact_kernel::TextAlign::Center => 1,
            exact_kernel::TextAlign::Right => 2,
            _ => 0,
        };
        let rgba = crate::paint::rgba;
        let _accent = crate::paint::accent_scope(&node);
        let role = |name: &str| roles::role(name).map(|r| rgba(ColorValue::Role(r).resolve(dark)));
        // Material's field's text is `onSurface`, at 38 % disabled: an
        // inherited `color` does not tint it (LLP 1115.001 D9), the node's own does.
        let own = node.style.written.has(StyleId::TextColor);
        let native = node.style.appearance != exact_kernel::Appearance::None;
        let default_ink = match (own, native, disabled) {
            (true, _, _) | (false, false, _) => None,
            (false, true, true) => role("GrayText"),
            (false, true, false) => role("FieldText"),
        };
        let shown = self.host.presented(id);
        let presented = |v| self.host.presented(v);
        let ink = match default_ink {
            Some(base) => {
                // A native field's colour starts at it: only its own motion,
                // look (including `unset` through the start, LLP 1104 D4), and
                // press move it.
                let base = shown
                    .colors
                    .color(exact_motion::Property::Color)
                    .unwrap_or(base);
                crate::paint::presented::overlay_own_text_color(
                    kernel,
                    &node,
                    &shown,
                    Some(&presented),
                    dark,
                    base,
                )
            }
            None => crate::paint::presented::presented_text_color(
                kernel,
                &node,
                &shown,
                Some(&presented),
                dark,
            ),
        };
        let style_code = |s: exact_kernel::TextDecorationStyle| match s {
            exact_kernel::TextDecorationStyle::Solid => 0,
            exact_kernel::TextDecorationStyle::Double => 1,
            exact_kernel::TextDecorationStyle::Dotted => 2,
            exact_kernel::TextDecorationStyle::Dashed => 3,
            exact_kernel::TextDecorationStyle::Wavy => 4,
        };
        let (underline, strike) = crate::paint::text_decoration::hosted_field_decorations(
            kernel,
            &node,
            &presented,
            self.brush.dark,
            scale,
            face.size,
        );
        let (underline_color, underline_thickness, underline_offset) = match underline {
            Some(stroke) => {
                what |= DECORATION_UNDERLINE | (style_code(stroke.style) << DECORATION_STYLE_SHIFT);
                if stroke.color.is_none() {
                    what |= DECORATION_CURRENT_COLOR;
                }
                let font_size = node.computed_row(StyleId::FontSize, |s| s.font_size);
                let offset =
                    crate::paint::text_decoration::resolve_underline_offset(kernel, id, font_size);
                if offset.is_some() {
                    what |= UNDERLINE_OFFSET;
                }
                let offset_px = offset.map_or(0.0, |px| px * scale);
                (
                    stroke.color.unwrap_or([0; 4]),
                    stroke.thickness_px,
                    offset_px,
                )
            }
            None => ([0; 4], 0.0, 0.0),
        };
        let (strike_color, strike_thickness) = match strike {
            Some(stroke) => {
                what |=
                    DECORATION_STRIKE | (style_code(stroke.style) << DECORATION_STRIKE_STYLE_SHIFT);
                if stroke.color.is_none() {
                    what |= DECORATION_STRIKE_CURRENT_COLOR;
                }
                (stroke.color.unwrap_or([0; 4]), stroke.thickness_px)
            }
            None => ([0; 4], 0.0),
        };
        // Material's field paints its placeholder as its floating label
        // (`paint/material.rs`): the field keeps it as its hint, for
        // TalkBack, and draws it in no colour.
        let floated = native
            && !crate::paint::look::neutral()
            && crate::paint::material::label(&node).is_some();
        if floated {
            what |= FLOATED_LABEL;
        }
        let hint = match floated {
            true => [0; 4],
            false => crate::paint::control::authored_placeholder(node.style, dark)
                .or_else(|| role("-exact-placeholder"))
                .unwrap_or([0x75, 0x75, 0x75, 0xff]),
        };
        let authored = crate::paint::control::accent(&node, dark);
        let accent = crate::paint::control::accents(authored, dark).color;
        let caret = style.caret_color.map_or(accent, |c| rgba(c.resolve(dark)));
        // The selection is the accent, thinned: the `Highlight` role where
        // the accent is the platform's, as Material's is `primary` at 40%.
        let thinned = [accent[0], accent[1], accent[2], 0x66];
        let highlight = match authored {
            Some(_) => thinned,
            None => role("Highlight").unwrap_or(thinned),
        };
        let look_at = out.len();
        out.extend([
            what,
            keyboard(kind, props.str(PropId::InputMode)),
            capitalize,
            enter,
        ]);
        out.extend([maxlength, align]);
        out.extend([ink, hint, caret, accent, highlight].map(argb));
        out.extend([
            bits(face.size),
            i32::from(face.weight),
            bits(face.spacing),
            bits(face.line),
        ]);
        out.extend([known.select as i32, known.at.0 as i32, known.at.1 as i32]);
        out.extend([
            argb(underline_color),
            bits(underline_thickness),
            argb(strike_color),
            bits(strike_thickness),
            bits(underline_offset),
        ]);
        debug_assert_eq!(
            out.len() - look_at,
            LOOK_WORDS,
            "the reader reads a look this long"
        );
        requests::string(out, props.str(PropId::Placeholder).unwrap_or(""));
        requests::string(out, props.str(PropId::Autocomplete).unwrap_or(""));
        requests::string(out, &face.family);
        requests::string(out, &face.axes);
        requests::string(out, &face.features);
    }

    /// Whether `id` is a field the reader hosts and knows at `generation`:
    /// what it says of a field renewed since, or gone, is dropped.
    fn hosted_live(&self, id: ViewId, generation: u32) -> bool {
        (self.hosted.known.get(&id)).is_some_and(|known| known.generation == generation)
            && self.hosts_field(id)
    }

    /// Keep the platform editor’s offset for action reads at rest.
    pub fn reader_field_scrolled(&mut self, id: ViewId, generation: u32, (x, y): (f64, f64)) {
        if self.hosted_live(id, generation) {
            self.host.runner_mut().scrolled(Some(id), x, y);
        }
    }

    /// The reader's field took the focus (a finger tapped it), or lost it
    /// with nothing else of the page taking it: the presenter's focus
    /// follows, with the `blur`, `change` and `focus` that move makes.
    pub fn reader_field_focused(
        &mut self,
        id: ViewId,
        generation: u32,
        focused: bool,
        now_ms: f64,
    ) {
        self.advance_overdue(now_ms);
        if !self.hosted_live(id, generation) {
            return;
        }
        if focused {
            self.hold_input(Some(id)); // a finger on the field lets a hold of it go (presenter/held.rs)
        }
        // Under an open surface of the top layer the page outside it is inert
        // (LLP 1115.001 D10): a field there is not given the focus, whatever
        // made its view take it (a hardware key ends touch mode, and the
        // platform then focuses the window's first focusable view). A field
        // inside the active modal dialog stays live. The shell is told again
        // that no field holds focus, which blurs a rejected view.
        if focused && self.top_inert(id) {
            self.keyboard_changed();
            return;
        }
        if focused {
            self.dismiss_popovers_for(Some(id), now_ms);
        }
        let next = match focused {
            true if self.focusable(id) => Some(id),
            false if self.focus == Some(id) => None,
            _ => return,
        };
        if self.focus == next {
            return;
        }
        if let Some(e) = self.set_focus(next, now_ms) {
            eprintln!("exact: {e}");
        }
        self.queue_collections();
    }

    /// The reader's field had real input that may change nothing it says
    /// otherwise: 0 for an IME edit, 1 for a pointer down, 2 for a hardware
    /// key that counts as keyboard modality. A hold of the field lets go.
    pub fn reader_field_input(&mut self, id: ViewId, generation: u32, kind: i32) {
        if self.hosted_live(id, generation) {
            // A person's input is later than a `focus()` waiting for its
            // node to land, and supersedes it as a later `focus()` would.
            self.host.flights.focus = None;
            self.host.flights.focus_prevent_scroll = false;
            self.hold_input(Some(id));
            match kind {
                1 => {
                    self.touched();
                    if !self.top_inert(id) {
                        let now = self.host.now();
                        self.dismiss_popovers_for(Some(id), now);
                    }
                }
                2 => self.key_shows_ring("Unidentified"),
                _ => {}
            }
        }
    }

    /// The reader's field holds `value` after its edit number `seq`, with
    /// the selection at `start` to `end` (UTF-16 units): an edit of the
    /// person's, composing text included, `composing` when the field
    /// composes after it. It is the field's text from now on and its `input`
    /// fires, as for a key typed on desktop Linux; the field's `change`
    /// waits for the focus to leave or the action key. A text the field
    /// already shows changes only where the selection is.
    pub fn reader_field_edited(
        &mut self,
        id: ViewId,
        (generation, seq): (u32, u32),
        value: &str,
        (start, end): (u32, u32),
        composing: bool,
        now_ms: f64,
    ) {
        self.advance_overdue(now_ms);
        if !self.hosted_live(id, generation) {
            return;
        }
        self.hold_input(Some(id)); // real input on the field lets a hold of it go (presenter/held.rs)
        if let Some(known) = self.hosted.known.get_mut(&id) {
            known.seq = seq;
        }
        if let Some(c) = self.hosted.composing.get_mut(&id) {
            value.clone_into(&mut c.own);
        }
        let shown = self.hosted_shown(id);
        let len = utf16_len(value);
        let selection =
            FieldSelection::clamped(start.into(), end.into(), SelectionDirection::None, len);
        if shown == value {
            self.note_field(id, value, selection);
            return;
        }
        // Told back what it shows, so the next statement answers this edit:
        // an uneditable field's, and one of a composition with none here
        // (its start's handler, or since, took the focus or the editing),
        // its commit included, which the reader's field then ends too.
        if !self.field_editable(id) || !self.hosted_takes(id, composing) {
            return;
        }
        self.forget_replaced_choices();
        // The platform's field made the edit already, but the app has not
        // heard it: `beforeinput` runs first, as on desktop, and an edit it
        // prevents goes no further, nor one of a composition it ended. The
        // next statement answers such an edit with the text from before,
        // which the reader's field then takes.
        let edit = told_edit(&shown, value, composing);
        let bound = self.bound_text(id);
        let error = match self.before_input(id, &edit, now_ms) {
            Err(e) => Some(e),
            Ok(true) if self.hosted_takes(id, composing) => {
                let at = field::EditSelection::Native(selection);
                let edit = InputDetails {
                    cancelable: false,
                    ..edit
                };
                self.apply_field_edit(id, value.to_owned(), at, bound, now_ms, edit)
            }
            Ok(_) => None,
        };
        if let Some(e) = error {
            eprintln!("exact: {e}");
        }
        // A field the app made uneditable as it heard the edit composes no more.
        if !self.field_editable(id) {
            if let Some(error) = self.hosted_composition_end(id, now_ms, true).1 {
                self.host.log(error);
            }
        }
    }

    /// The reader's field began to compose, holding `value`, told before the
    /// edit that began it; or its composition ended, committed or cancelled,
    /// told after any edit that ended it. `compositionstart` and
    /// `compositionend` pass the text the app has heard. While a field
    /// composes, a value the app writes is held: a statement says the
    /// field's own text ([`Self::reader_fields`]), and the next one after the
    /// end says the app's value.
    pub fn reader_field_composing(
        &mut self,
        id: ViewId,
        generation: u32,
        composing: bool,
        value: &str,
        now_ms: f64,
    ) {
        if !self.hosted_live(id, generation) {
            return;
        }
        self.hold_input(Some(id)); // real input on the field lets a hold of it go (presenter/held.rs)
        let error = match composing {
            false => self.hosted_composition_ended(id, now_ms),
            true => self.hosted_composition_start(id, now_ms),
        };
        if let Some(c) = self.hosted.composing.get_mut(&id).filter(|_| composing) {
            value.clone_into(&mut c.own);
        }
        if let Some(error) = error {
            self.host.log(error);
        }
    }

    /// The shell's `id` begins to compose. If it holds the focus and takes
    /// edits, `compositionstart` passes the text the app has heard;
    /// otherwise the composition is refused: a shell reports its editor as
    /// it stood, which may be after exact2 moved the focus from it. The
    /// handler's commands run at once, as a `focus()` does on the web, and a
    /// handler that takes the field's focus or its editing ends the
    /// composition as it begins. The shell's editor began the composition
    /// before this hears it: the reader tells exact2 on exact2's thread once
    /// the keyboard's call has returned, and RichEdit composes inside its own
    /// window procedure. So a selection or a text the handler sets does not
    /// move what the composition replaces, as it does in a painted field
    /// ([`Self::ime_begin`]); moving it would mean replacing the editor's
    /// text, which ends the platform's composition.
    pub(super) fn hosted_composition_start(&mut self, id: ViewId, now_ms: f64) -> Option<String> {
        if self.hosted.composing.contains_key(&id) {
            return None;
        }
        self.hosted.refused.remove(&id);
        if self.focus != Some(id) || !self.field_editable(id) {
            self.hosted.refused.insert(id);
            return None;
        }
        let before = self.field_text(id);
        let (own, heard) = (before.clone(), before.clone());
        self.hosted.composing.insert(id, Composing { own, heard });
        self.sync_field_drafts();
        let start = self.send_composition(id, EventKind::Compositionstart, before, now_ms, true);
        self.run_commands_now();
        let end = match self.field_editable(id) && self.focus == Some(id) {
            true => None,
            false => self.hosted_composition_end(id, now_ms, true).1,
        };
        start.1.or(end)
    }

    /// A native editor that owns its text (Windows' RichEdit,
    /// `windows_field.rs`) reports `value`, `composing` when its text
    /// composes now and `began` when a composition began since its last
    /// report; `apply` tells the app the edit. Its compositions start and end
    /// as the reader's do ([`Self::reader_field_composing`]): `compositionend`
    /// after the edit that ended one, `compositionstart` before the edit that
    /// began one, and an edit of a composition the app ended or refused,
    /// its commit included, is refused, so the editor shows the app's value
    /// once it stops composing.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn native_composition(
        &mut self,
        id: ViewId,
        value: &str,
        (began, composing): (bool, bool),
        now_ms: f64,
        apply: impl FnOnce(&mut Self) -> Option<String>,
    ) -> Option<String> {
        // One ended and another began between two reports: the first ends
        // with the text the app heard.
        let mut error = match began {
            true => self.hosted_composition_ended(id, now_ms),
            false => None,
        };
        let open = self.hosted.composing.contains_key(&id) || self.hosted.refused.contains(&id);
        if began || (composing && !open) {
            error = error.or(self.hosted_composition_start(id, now_ms));
        }
        if let Some(c) = self.hosted.composing.get_mut(&id) {
            value.clone_into(&mut c.own);
        }
        if !self.hosted.refused.contains(&id) {
            error = error.or(apply(self));
            // A field the app made uneditable as it heard the edit composes
            // no more.
            if !self.field_editable(id) {
                error = error.or(self.hosted_composition_end(id, now_ms, true).1);
            }
        }
        match composing {
            false => error.or(self.hosted_composition_ended(id, now_ms)),
            true => error,
        }
    }

    /// A native editor that owns its text (Windows' RichEdit,
    /// `windows_field.rs`) reports `value` and `selection`, with the
    /// composition state [`Self::native_composition`] reads; `shut` when the
    /// field takes no edit at all (disabled, or under a route). An edit is
    /// measured against the text the app heard, as the reader's is.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn native_field_report(
        &mut self,
        id: ViewId,
        value: &str,
        selection: FieldSelection,
        (began, composing): (bool, bool),
        shut: bool,
        now_ms: f64,
    ) -> Option<String> {
        let apply = |p: &mut Self| {
            if shut {
                return None;
            }
            if p.hosted_shown(id) == value {
                p.mark_field(id, value, selection, false);
                return None;
            }
            if !p.field_editable(id) {
                return None;
            }
            let details = InputDetails {
                input_type: if composing {
                    "insertCompositionText"
                } else {
                    "insertText"
                }
                .into(),
                data: None,
                cancelable: false,
                is_composing: composing,
            };
            let bound = p.bound_text(id);
            let at = field::EditSelection::Native(selection);
            p.apply_field_edit(id, value.to_owned(), at, bound, now_ms, details)
        };
        self.native_composition(id, value, (began, composing), now_ms, apply)
    }

    /// What `id` held before the shell's edit, as the app heard it: while it
    /// composes, a value the app wrote meanwhile is held, and the field still
    /// shows the text the app heard.
    fn hosted_shown(&self, id: ViewId) -> String {
        match self.hosted.composing.get(&id) {
            Some(c) => c.heard.clone(),
            None => self.field_text(id),
        }
    }

    /// Whether the app hears the shell's edit of `id`: not one of a
    /// composition the app ended or refused, its commit included.
    fn hosted_takes(&self, id: ViewId, composing: bool) -> bool {
        !self.hosted.refused.contains(&id)
            && (!composing || self.hosted.composing.contains_key(&id))
    }

    /// The app hears `id` hold `value` (`apply_field_edit`): what its
    /// composition's end passes.
    pub(super) fn hosted_heard(&mut self, id: ViewId, value: &str) {
        if let Some(c) = self.hosted.composing.get_mut(&id) {
            value.clone_into(&mut c.heard);
        }
    }

    /// The app ends `id`'s composition, if it has one: `compositionend`
    /// passes the text it heard. The shell may compose on, and its edits are
    /// told back until it says that composition ended. Whether a handler
    /// ran, and its error.
    pub(super) fn hosted_composition_end(
        &mut self,
        id: ViewId,
        now_ms: f64,
        service: bool,
    ) -> (bool, Option<String>) {
        let Some(c) = self.hosted.composing.remove(&id) else {
            return (false, None);
        };
        self.sync_field_drafts();
        self.hosted.refused.insert(id);
        self.send_composition(id, EventKind::Compositionend, c.heard, now_ms, service)
    }

    /// The shell's composition in `id` ended, committed or cancelled: one
    /// here ends with it, and its edits are heard again.
    fn hosted_composition_ended(&mut self, id: ViewId, now_ms: f64) -> Option<String> {
        let error = self.hosted_composition_end(id, now_ms, true).1;
        self.hosted.refused.remove(&id);
        error
    }

    /// The shell's editor of `id` is gone: Windows' RichEdit retired it
    /// (`fields::Edit::retired`), its field removed, replaced, renewed or
    /// no longer drawn in one, and it composes no more. A `live` field's
    /// composition ends, as one does where the field is disabled or hidden;
    /// a removed field hears nothing, as it hears no `blur`.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub(super) fn hosted_editor_gone(
        &mut self,
        id: ViewId,
        live: bool,
        now_ms: f64,
    ) -> Option<String> {
        if live {
            return self.hosted_composition_ended(id, now_ms);
        }
        self.hosted.composing.remove(&id);
        self.hosted.refused.remove(&id);
        None
    }

    /// The reader's field moved its selection with no edit: kept for the
    /// next `input` and `change`, and `select` fires for a range the
    /// person made, as it does for Shift and an arrow on desktop Linux.
    pub fn reader_field_selected(
        &mut self,
        id: ViewId,
        generation: u32,
        (start, end): (u32, u32),
        now_ms: f64,
    ) {
        self.advance_overdue(now_ms);
        if !self.hosted_live(id, generation) {
            return;
        }
        self.hold_input(Some(id)); // real input on the field lets a hold of it go (presenter/held.rs)
        let value = self.field_text(id);
        let selection = FieldSelection::clamped(
            start.into(),
            end.into(),
            SelectionDirection::None,
            utf16_len(&value),
        );
        let before = self.field_selection(id);
        if (before.start, before.end) == (selection.start, selection.end) {
            return;
        }
        self.note_field(id, &value, selection);
        if selection.start != selection.end {
            self.field_select(id, &value, selection, now_ms);
        }
    }

    /// The reader's field had its action key pressed, or Enter or Tab on a
    /// hardware keyboard. `action` is what the key said it does
    /// ([`action`]), and the key does that, as the other hosts' return key
    /// does:
    ///
    /// - Enter first, as a key: the `key` handlers hear it, and unless one
    ///   prevents it a single-line field commits (`change`) and submits,
    ///   and a textarea breaks its line under any label, which is all the
    ///   key does there (LLP 1115.000 D9.2);
    /// - then, in a single-line field, `next` and `previous` move to the
    ///   field after or before this one, and with none there the focus
    ///   leaves; `done`, `go`, `search` and `send` leave the field, which
    ///   puts the keyboard away;
    /// - Tab and Shift+Tab are the page's own Tab.
    pub fn reader_field_action(&mut self, id: ViewId, generation: u32, action: i32, now_ms: f64) {
        self.advance_overdue(now_ms);
        if !self.hosted_live(id, generation) || self.top_inert(id) || !self.focusable(id) {
            return;
        }
        self.hold_input(Some(id)); // real input on the field lets a hold of it go (presenter/held.rs)
        if self.focus != Some(id) {
            if let Some(e) = self.set_focus(Some(id), now_ms) {
                eprintln!("exact: {e}");
            }
        }
        if matches!(action, action::TAB | action::BACKTAB) {
            let shift = self.held & 1;
            self.hold_modifier("ShiftLeft", action == action::BACKTAB);
            self.key_down_with("Tab", "Tab", false, now_ms);
            self.hold_modifier("ShiftLeft", shift != 0);
            return;
        }
        let (error, prevented) = self.key_event(EventKind::Key, "Enter", "Enter", false, now_ms);
        if let Some(e) = error {
            eprintln!("exact: {e}");
        }
        if prevented || self.focus != Some(id) {
            return;
        }
        let textarea = (self.host.kernel().node(id))
            .is_some_and(|n| n.props.str(PropId::SemanticTag) == Some("textarea"));
        self.field_key(id, "Enter", now_ms);
        if textarea {
            return;
        }
        if self.focus != Some(id) {
            return;
        }
        let next = match action {
            action::NEXT | action::PREVIOUS => self.field_beside(id, action == action::PREVIOUS),
            action::DONE | action::GO | action::SEARCH | action::SEND => None,
            _ => return,
        };
        if let Some(e) = self.set_focus(next, now_ms) {
            eprintln!("exact: {e}");
        }
        if let Some(next) = next {
            self.keep_in_view(next, reveal::Cause::FieldNavigation);
        }
        self.queue_collections();
    }

    /// The text field after `id` in the tree (`backward`: before it) that
    /// can take the focus.
    fn field_beside(&self, id: ViewId, backward: bool) -> Option<ViewId> {
        let kernel = self.host.kernel();
        let fields = kernel.preorder_where(&kernel.roots(), |kind, _| kind == NodeType::TextInput);
        let at = fields.iter().position(|f| *f == id)?;
        let takes = |f: &&ViewId| {
            self.focusable(**f)
                && !self.top_inert(**f)
                && self.host.route_visibility(**f) == (false, false)
        };
        match backward {
            true => fields[..at].iter().rev().find(takes).copied(),
            false => fields[at + 1..].iter().find(takes).copied(),
        }
    }

    /// Tell the hosted field where a presenter edit or selection command placed the caret.
    pub(super) fn hosted_commanded(&mut self, id: ViewId, selection: FieldSelection) {
        if let Some(known) = self.hosted.known.get_mut(&id) {
            known.select += 1;
            known.at = (selection.start, selection.end);
        }
    }

    /// Views were renewed (LLP 1078: a list's row rebound to another
    /// item). A hosted field among them is another field from here on: its
    /// generation moves on, and nothing kept for the last item's text
    /// (typed text, its selection, a `change` owed) stands. A picker the
    /// shell has up for one answers nothing (`picks_renewed`).
    pub(super) fn hosted_renewed(&mut self, renewed: &[ViewId]) {
        self.picks_renewed(renewed);
        // A composition of the last item ends unheard, as it does in a
        // painted field (`ime_forget`). Windows' RichEdit, which the reader's
        // statement does not tell, replaces the field's editor.
        for id in renewed {
            self.hosted.composing.remove(id);
            self.hosted.refused.remove(id);
            #[cfg(windows)]
            exact_ink::device::d3d11::fields::renew(*id);
        }
        if self.hosted.known.is_empty() {
            return;
        }
        for id in renewed {
            let Some(known) = self.hosted.known.get_mut(id) else {
                continue;
            };
            known.renew();
            self.fields.remove(id);
            self.chosen.remove(id);
            if self.edited == Some(*id) {
                self.edited = None;
            }
        }
    }

    /// The host was replaced (`replace.rs`): the new tree starts its view
    /// ids from the beginning, so every hosted field advances its generation
    /// to renew any reused shell view and reject callbacks from the old tree.
    /// `hosted.last` stays so a tree with no fields still emits an empty
    /// statement to release them.
    pub(super) fn hosted_replaced(&mut self) {
        for known in self.hosted.known.values_mut() {
            known.renew();
        }
        self.hosted.composing.clear();
        self.hosted.refused.clear();
    }

    /// The reader was made again: it is told every field anew, and its new
    /// views compose nothing.
    pub(super) fn hosted_reset(&mut self) {
        self.hosted.last.clear();
        self.hosted.composing.clear();
        self.hosted.refused.clear();
    }

    /// A text field's own starting font follows the device's font scale
    /// where the shell hosts it (LLP 1115.001 D8): the platform's field is
    /// set at 16 scaled pixels, as its body text is, where desktop Linux
    /// keeps the page's initial 16.
    pub(super) fn scale_field_font(&mut self, font_scale: f32) -> Option<String> {
        crate::fields::hosting()?;
        match self.host.set_field_font_size(16.0 * font_scale) {
            Ok(true) => self.after_commit(),
            Ok(false) => None,
            Err(e) => Some(e),
        }
    }
}

#[cfg(test)]
#[path = "hosted_tests.rs"]
mod tests;
