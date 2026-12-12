//! Typed node properties.
//!
//! A prop is a [`PropId`] from the generated table with a value of its declared
//! [`PropKind`]. Booleans are booleans — never `"true"`. A node's props live in
//! a [`PropList`]: a small vector sorted by id, contiguous per node, with no
//! hashing on the read path.

use crate::generated::{PropId, PropKind};
use crate::NodeType;
use smol_str::SmolStr;

/// Why every build but the web refuses a row number on a grid built from
/// boxes (LLP 1166.001 D3).
const ARIA_GRID_NATIVE_REFUSAL: &str = "a native host presents only a real `table` as a table, so a grid built from boxes has no row numbers there (LLP 1166.001 D3); remove it and put the row's place, or the row count, in the label text";

impl PropId {
    /// Whether this ARIA prop admits `option<bool>`: `none` clears or omits the
    /// prop, and `some(b)` sets the bool (or `"true"`/`"false"` on the five
    /// word-valued ARIA props that also take a bool).
    pub const fn admits_option_bool(self) -> bool {
        matches!(
            self,
            PropId::AccessibilityChecked
                | PropId::AccessibilitySelected
                | PropId::AccessibilityExpanded
                | PropId::AccessibilityDisabled
                | PropId::AccessibilityBusy
                | PropId::AccessibilityElementsHidden
                | PropId::AccessibilityModal
                | PropId::AccessibilityRequired
                | PropId::AccessibilityAtomic
                | PropId::AccessibilityMultiselectable
                | PropId::AccessibilityReadOnly
                | PropId::AccessibilityPressed
                | PropId::AccessibilityInvalid
                | PropId::AccessibilityHasPopup
                | PropId::AccessibilityCurrent
        )
    }

    /// Whether `""` on this prop on `node_type` is no value: the prop is left
    /// out on mount and cleared on update, on every host. A browser reads an
    /// empty attribute as a value (Chromium exposes `aria-valuenow=""` as 0;
    /// HTML turns `spellcheck=""` and `autocorrect=""` on; empty ARIA
    /// references and labels confuse host and CSS selectors).
    ///
    /// Kept as written: `aria-invalid` (`option<bool>`'s `none` leaves it out),
    /// `role`, `writingsuggestions` (whose `""` overrides an ancestor's
    /// `false`), and a decorative image's `alt=""` (`AccessibilityLabel` on
    /// `NodeType::Image`, HTML §4.8.4.4.4).
    pub const fn omits_empty(self, node_type: NodeType) -> bool {
        match self {
            PropId::AccessibilityLabel => !matches!(node_type, NodeType::Image),
            PropId::AccessibilityActiveDescendant
            | PropId::AccessibilityControls
            | PropId::AccessibilityLabelledBy
            | PropId::AccessibilityOrientation
            | PropId::AccessibilityCurrent
            | PropId::AccessibilityKeyShortcuts
            | PropId::AccessibilityValueNow
            | PropId::AccessibilityValueMin
            | PropId::AccessibilityValueMax
            | PropId::AccessibilityValueText
            | PropId::AccessibilityHint
            | PropId::AccessibilityDescribedBy
            | PropId::AccessibilityLive
            | PropId::AccessibilityChecked
            | PropId::AccessibilityPressed
            | PropId::AccessibilityHasPopup
            | PropId::AccessibilitySort
            | PropId::AccessibilityRoleDescription
            | PropId::AccessibilityActions
            | PropId::Spellcheck
            | PropId::Autocapitalize
            | PropId::Autocorrect
            | PropId::EnterKeyHint
            | PropId::InputMode => true,
            _ => false,
        }
    }

    /// The author-facing name and minimum of a whole-number ARIA position or
    /// count, whose maximum is `i32::MAX` (LLP 1166.001 D3).
    pub fn aria_number(self) -> Option<(&'static str, i32)> {
        match self {
            Self::AccessibilityPosInSet => Some(("aria-posinset", 1)),
            Self::AccessibilitySetSize => Some(("aria-setsize", -1)),
            Self::AccessibilityRowCount => Some(("aria-rowcount", 0)),
            Self::AccessibilityRowIndex => Some(("aria-rowindex", 1)),
            _ => None,
        }
    }

    /// Why a native build refuses a written row number on an element whose
    /// HTML tag is `tag` (LLP 1166.001 D3): `Some` only for `aria-rowcount`
    /// on anything but a `table` and `aria-rowindex` on anything but a `tr`,
    /// since a native host presents only a real `table` as a table. `None`
    /// for real tables, set positions, and every other prop.
    pub fn aria_number_refusal(self, tag: Option<&str>) -> Option<&'static str> {
        let table = match self {
            Self::AccessibilityRowCount => "table",
            Self::AccessibilityRowIndex => "tr",
            _ => return None,
        };
        (tag != Some(table)).then_some(ARIA_GRID_NATIVE_REFUSAL)
    }
}

/// Whether a view whose HTML tag is `semantic_tag` (`None` for a `div`) is a
/// plain box, which can receive content a `portal` moves (LLP 1013.002 D3).
/// The runner places by it and the compiler proves by it;
/// host/web-js/portal.js `PLAIN` holds the same tags.
pub fn plain_box(semantic_tag: Option<&str>) -> bool {
    matches!(
        semantic_tag,
        None | Some("main" | "section" | "article" | "aside" | "nav" | "footer")
    )
}

/// The roles of the items a virtualized list whose role is `owner` numbers
/// (a list with no role is a `list`): the web writes a row's position on
/// the row's root, or on the element its `swipeContent` names, whichever
/// has one of these (host/web/navigation/lists.js, `itemRoles`, holds the
/// same table).
pub fn list_item_roles(owner: &str) -> &'static [&'static str] {
    match owner {
        "list" | "directory" => &["listitem"],
        "listbox" => &["option"],
        "menu" | "menubar" => &["menuitem", "menuitemcheckbox", "menuitemradio"],
        "grid" => &["row"],
        "tablist" => &["tab"],
        "radiogroup" => &["radio"],
        "feed" => &["article"],
        _ => &[],
    }
}

/// The list column's width a `navigationSplit` value names, in px: a whole
/// number from 1 to 999999, digits with no leading zero, and nothing else (LLP
/// 1127 D1), whose values every float type holds exactly; any other word names
/// no width. The compiler judges a written width by it, and the runner reads
/// one by it.
pub fn split_width(said: &str) -> Option<f32> {
    let width = (1..=6).contains(&said.len())
        && !said.starts_with('0')
        && said.bytes().all(|b| b.is_ascii_digit());
    width.then(|| said.parse::<f32>().ok()).flatten()
}

/// A typed prop value.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    /// Immutable UTF-8 text: short strings inline, longer strings shared.
    Str(SmolStr),
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// A double.
    Float(f64),
}

impl PropValue {
    /// The value's kind.
    pub fn kind(&self) -> PropKind {
        match self {
            PropValue::Str(_) => PropKind::Str,
            PropValue::Bool(_) => PropKind::Bool,
            PropValue::Int(_) => PropKind::Int,
            PropValue::Float(_) => PropKind::Float,
        }
    }

    /// The string, if this is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            PropValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// The boolean, if this is a boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            PropValue::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// The integer, if this is an integer.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            PropValue::Int(i) => Some(*i),
            _ => None,
        }
    }

    /// The double, if this is a double.
    pub fn as_float(&self) -> Option<f64> {
        match self {
            PropValue::Float(f) => Some(*f),
            _ => None,
        }
    }
}

impl From<&str> for PropValue {
    fn from(s: &str) -> Self {
        PropValue::Str(s.into())
    }
}

impl From<String> for PropValue {
    fn from(s: String) -> Self {
        PropValue::Str(s.into())
    }
}

impl From<bool> for PropValue {
    fn from(b: bool) -> Self {
        PropValue::Bool(b)
    }
}

impl From<i64> for PropValue {
    fn from(i: i64) -> Self {
        PropValue::Int(i)
    }
}

impl From<f64> for PropValue {
    fn from(f: f64) -> Self {
        PropValue::Float(f)
    }
}

/// One node's props, sorted by [`PropId`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PropList {
    entries: Vec<(PropId, PropValue)>,
}

/// @ref LLP 1123 D7 — how a route is presented (`navigationPresentation`). A popover starts a
/// presentation's stack as a sheet does, and is shown as one where a host has no popovers and where
/// UIKit adapts it in a compact-width window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// `modal`: a sheet.
    Sheet,
    /// `popover`: anchored to the element its `navigationPopoverAnchor` names.
    Popover,
    /// `fullscreen`: over the whole screen.
    FullScreen,
}

impl Presentation {
    /// Whether it is a sheet where a host has no popovers: a sheet or a popover.
    pub fn sheet_like(self) -> bool {
        matches!(self, Self::Sheet | Self::Popover)
    }
}

impl PropList {
    /// An empty list.
    pub const fn new() -> Self {
        PropList {
            entries: Vec::new(),
        }
    }

    fn position(&self, id: PropId) -> Result<usize, usize> {
        self.entries.binary_search_by_key(&id, |(k, _)| *k)
    }

    /// The value for `id`, if set.
    pub fn get(&self, id: PropId) -> Option<&PropValue> {
        self.position(id).ok().map(|i| &self.entries[i].1)
    }

    /// The string value for `id`, if set and a string.
    pub fn str(&self, id: PropId) -> Option<&str> {
        self.get(id).and_then(PropValue::as_str)
    }

    /// The boolean value for `id`, if set and a boolean.
    pub fn bool(&self, id: PropId) -> Option<bool> {
        self.get(id).and_then(PropValue::as_bool)
    }

    /// How the route these props are is presented; `None` where it is pushed or not a route.
    pub fn presentation(&self) -> Option<Presentation> {
        match self.str(PropId::NavigationPresentation)? {
            "modal" => Some(Presentation::Sheet),
            "popover" => Some(Presentation::Popover),
            "fullscreen" => Some(Presentation::FullScreen),
            _ => None,
        }
    }

    /// The HTML elements that a semantic tag selects ahead of the node's usual element.
    pub const SEMANTIC_ELEMENTS: &[&str] = &[
        // HTML grouping and phrasing content.
        "p",
        "strong",
        "em",
        "blockquote",
        "ol",
        "ul",
        "li",
        // Landmarks, time and dialog.
        "time",
        "main",
        "header",
        "nav",
        "section",
        "footer",
        "article",
        "aside",
        "dialog",
        // @ref LLP 1021 D1 — HTML's separator, void: the kernel gives it no
        // children, and its UA rows are the node's own.
        "hr",
        // @ref LLP 1153 D7 — HTML's own elements, laid out by the browser's
        // table algorithm and its UA sheet (`display: table` and the rest);
        // the plan carries no grid rows for them.
        "table",
        "caption",
        "thead",
        "tbody",
        "tfoot",
        "tr",
        "th",
        "td",
        "dl",
        "dt",
        "dd",
    ];

    /// The HTML element selected by a semantic tag, when it overrides the node type.
    pub fn semantic_element(&self) -> Option<&'static str> {
        let tag = self.str(PropId::SemanticTag)?;
        Self::SEMANTIC_ELEMENTS
            .iter()
            .copied()
            .find(|&element| element == tag)
    }

    /// Panel links have an anchor's box even on hosts that refuse the press.
    pub fn has_link_destination(&self) -> bool {
        self.str(PropId::Href).is_some() || self.str(PropId::PanelHref).is_some()
    }

    /// Where the node links to: its `href`, unless that turns out empty.
    /// @ref LLP 1115 §3 — an empty `href` is no link on any host: no link
    /// colour, role or pointer, and nothing to follow. It is HTML's `<a>`
    /// with no `href`: the node is still that element, which is what
    /// `Arena::is_button` reads from the row's presence, so its box is laid
    /// out as it was. Every host asks this and not the row.
    pub fn link(&self) -> Option<&str> {
        self.str(PropId::Href).filter(|href| !href.is_empty())
    }

    /// The level of a heading: its `aria-level`, else ARIA's default 2,
    /// which lowering also writes. `None` when the node is no heading.
    /// @ref LLP 1115.000 D12.5 — only `role="heading"` makes one, to
    /// assistive technology as to the bar and the heading's style: an
    /// `aria-level` alone is not a heading on any host (`treeitem`, `row`
    /// and `listitem` take a level of their own). Every host asks this.
    pub fn heading(&self) -> Option<i64> {
        (self.str(PropId::AccessibilityRole) == Some("heading")).then(|| {
            match self.get(PropId::AccessibilityHeadingLevel) {
                Some(PropValue::Int(level)) if *level >= 1 => *level,
                _ => 2,
            }
        })
    }

    /// Whether `id` is set.
    pub fn contains(&self, id: PropId) -> bool {
        self.position(id).is_ok()
    }

    /// Insert or replace. Returns the previous value.
    pub fn set(&mut self, id: PropId, value: PropValue) -> Option<PropValue> {
        match self.position(id) {
            Ok(i) => Some(std::mem::replace(&mut self.entries[i].1, value)),
            Err(i) => {
                // Grow 0 -> 1 -> 2 -> 4 -> 8 so one-prop nodes stay exact while multi-prop nodes avoid linear reallocations
                let len = self.entries.len();
                if len == self.entries.capacity() {
                    self.entries.reserve_exact(len.max(1));
                }
                self.entries.insert(i, (id, value));
                None
            }
        }
    }

    /// Remove. Returns the previous value.
    pub fn remove(&mut self, id: PropId) -> Option<PropValue> {
        match self.position(id) {
            Ok(i) => Some(self.entries.remove(i).1),
            Err(_) => None,
        }
    }

    /// Iterate in id order.
    pub fn iter(&self) -> impl Iterator<Item = (PropId, &PropValue)> {
        self.entries.iter().map(|(k, v)| (*k, v))
    }

    /// Number of props set.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no prop is set.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Remove every prop.
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Remove every prop, dropping oversized backing storage.
    pub(crate) fn clear_reusable(&mut self, max_capacity: usize) {
        if self.entries.capacity() > max_capacity {
            self.entries = Vec::new();
        } else {
            self.entries.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_split_width_is_a_whole_number_of_px_up_to_six_digits_and_nothing_else() {
        for (said, width) in [
            ("280", Some(280.0)),
            ("1", Some(1.0)),
            ("999999", Some(999999.0)),
        ] {
            assert_eq!(split_width(said), width, "{said}");
        }
        for said in [
            "",
            "0",
            "0.5",
            "320.5",
            "999999.99",
            "0280",
            "1000000",
            " 300",
            "300 ",
            "+300",
            "-300",
            "300.",
            ".5",
            "1.2.3",
            "1e3",
            "0x100",
            "300px",
            "inf",
            "NaN",
        ] {
            assert_eq!(split_width(said), None, "{said}");
        }
    }

    #[test]
    fn short_text_is_inline_and_long_text_clones_share_storage() {
        for text in ["", "a", "界é", "12345678901234567890123"] {
            let PropValue::Str(value) = PropValue::from(text) else {
                unreachable!()
            };
            assert!(!value.is_heap_allocated());
            assert_eq!(value.as_str(), text);
            assert_eq!(PropValue::from(text.to_string()).as_str(), Some(text));
        }
        for text in ["123456789012345678901234", "界".repeat(1024).as_str()] {
            let value = PropValue::from(text);
            let kept = value.clone();
            assert_eq!(
                value.as_str().unwrap().as_ptr(),
                kept.as_str().unwrap().as_ptr()
            );
            drop(value);
            assert_eq!(kept.as_str(), Some(text));
        }
    }

    #[test]
    fn text_storage_preserves_wire_exports_and_independent_kernel_forks() {
        use crate::{wire, Kernel, MonospaceMeasurer, NodeType, Op};
        for text in [
            "".to_string(),
            "12345678901234567890123".to_string(),
            "123456789012345678901234".to_string(),
            "界é\0e\u{301}\r\n".repeat(300),
            "\n\n          ".repeat(8),
        ] {
            let set = Op::SetProp {
                id: 1,
                prop: PropId::Text,
                value: text.as_str().into(),
            };
            let mut encoded = wire::codec::Writer::new();
            set.encode_payload(&mut encoded);
            let mut expected = wire::codec::Writer::new();
            expected.u16(PropId::Text as u16);
            expected.u8(PropKind::Str as u8);
            expected.string(&text);
            assert_eq!(encoded.into_vec(), expected.into_vec());
            let ops = [
                Op::CreateView {
                    id: 1,
                    node_type: NodeType::Text,
                },
                set,
                Op::AttachRoot { id: 1 },
            ];
            let mut structured = Kernel::with_monospace();
            structured.apply(0, 1, &ops).unwrap();
            let mut decoded = Kernel::with_monospace();
            decoded.apply_frame(&wire::encode(0, 1, &ops)).unwrap();
            drop(ops);
            assert_eq!(
                structured.export(None).unwrap(),
                decoded.export(None).unwrap()
            );
            let snapshot = crate::export::decode(&decoded.export(None).unwrap()).unwrap();
            assert_eq!(snapshot.props[0].str(PropId::Text), Some(text.as_str()));
            let fork = structured.rehydrate(Box::new(MonospaceMeasurer::default()));
            structured
                .apply(
                    0,
                    2,
                    &[Op::SetProp {
                        id: 1,
                        prop: PropId::Text,
                        value: "changed".into(),
                    }],
                )
                .unwrap();
            assert_eq!(
                fork.node(1).unwrap().props.str(PropId::Text),
                Some(text.as_str())
            );
            assert_eq!(
                decoded.node(1).unwrap().props.str(PropId::Text),
                Some(text.as_str())
            );
        }
    }

    #[test]
    fn set_get_remove_keep_sorted_order() {
        let mut list = PropList::new();
        assert!(list.set(PropId::TestId, "b".into()).is_none());
        assert!(list.set(PropId::Text, "a".into()).is_none());
        assert!(list.set(PropId::Disabled, true.into()).is_none());
        let ids: Vec<_> = list.iter().map(|(id, _)| id).collect();
        assert_eq!(ids, vec![PropId::Text, PropId::Disabled, PropId::TestId]);
        assert_eq!(list.str(PropId::Text), Some("a"));
        assert_eq!(list.bool(PropId::Disabled), Some(true));
        assert_eq!(
            list.set(PropId::Text, "c".into()),
            Some(PropValue::Str("a".into()))
        );
        assert_eq!(list.remove(PropId::Disabled), Some(PropValue::Bool(true)));
        assert!(list.remove(PropId::Disabled).is_none());
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn kinds_match_declared_kinds() {
        assert_eq!(PropValue::from("x").kind(), PropKind::Str);
        assert_eq!(PropValue::from(true).kind(), PropKind::Bool);
        assert_eq!(PropValue::from(3i64).kind(), PropKind::Int);
        assert_eq!(PropValue::from(1.5f64).kind(), PropKind::Float);
        assert_eq!(PropId::Text.kind(), PropKind::Str);
        assert_eq!(PropId::Disabled.kind(), PropKind::Bool);
        assert_eq!(PropId::TabIndex.kind(), PropKind::Int);
        assert_eq!(PropId::Volume.kind(), PropKind::Float);
    }

    #[test]
    fn admits_option_bool_matches_every_bool_and_bool_word_aria_prop() {
        let bool_words = [
            PropId::AccessibilityChecked,
            PropId::AccessibilityPressed,
            PropId::AccessibilityInvalid,
            PropId::AccessibilityHasPopup,
            PropId::AccessibilityCurrent,
        ];
        let mut admitted = 0;
        for prop in PropId::ALL {
            let expected = (prop.name().starts_with("accessibility")
                && prop.kind() == PropKind::Bool)
                || bool_words.contains(&prop);
            assert_eq!(
                prop.admits_option_bool(),
                expected,
                "{prop:?} ({}, {:?})",
                prop.name(),
                prop.kind()
            );
            admitted += usize::from(expected);
        }
        assert_eq!(admitted, 15);
    }

    #[test]
    fn omits_empty_matches_omitted_str_aria_and_field_hints() {
        let excluded_aria = [PropId::AccessibilityRole, PropId::AccessibilityInvalid];
        let hints = [
            PropId::Spellcheck,
            PropId::Autocapitalize,
            PropId::Autocorrect,
            PropId::EnterKeyHint,
            PropId::InputMode,
        ];
        for (node_type, expected_count) in [
            (NodeType::View, 25),
            (NodeType::TextInput, 25),
            (NodeType::Pressable, 25),
            (NodeType::Image, 24),
        ] {
            let mut count = 0;
            for prop in PropId::ALL {
                let decorative_alt =
                    prop == PropId::AccessibilityLabel && node_type == NodeType::Image;
                let expected = (prop.name().starts_with("accessibility")
                    && prop.kind() == PropKind::Str
                    && !excluded_aria.contains(&prop)
                    && !decorative_alt)
                    || hints.contains(&prop);
                assert_eq!(
                    prop.omits_empty(node_type),
                    expected,
                    "{node_type:?} {prop:?} ({}, {:?})",
                    prop.name(),
                    prop.kind()
                );
                if expected {
                    assert_eq!(prop.kind(), PropKind::Str, "{prop:?}");
                    count += 1;
                }
            }
            assert_eq!(count, expected_count, "{node_type:?}");
        }
    }
}
