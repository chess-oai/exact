//! Semantic button faces, shared by host queries and layout. LLP 1069.011.001 D1–D3.
use super::*;
use crate::{ButtonFaceStyle, ButtonImagePlacement, ControlKind, PressFace};

const TITLE_ROWS: &[StyleId] = &[
    StyleId::FontSize,
    StyleId::FontWeight,
    StyleId::TextColor,
    StyleId::WhiteSpace,
    StyleId::LineClamp,
    StyleId::TextAlign,
];

fn mask(rows: &[StyleId]) -> StyleMask {
    let mut mask = StyleMask::EMPTY;
    for &row in rows {
        mask.set(row);
    }
    mask
}

impl NodeArena {
    /// Whether a slot is a `<button>` element on the web: a Pressable,
    /// whatever its ARIA role, unless an `href` makes it an `<a>`.
    pub(crate) fn is_button(&self, slot: u32) -> bool {
        self.node_type(slot) == NodeType::Pressable && !self.props(slot).has_link_destination()
    }

    pub(crate) fn is_native_button(&self, slot: u32) -> bool {
        ControlKind::of(self.node_type(slot), self.props(slot)) == Some(ControlKind::Button)
    }

    /// Whether `visibility` hides `slot` inside its button: a value that is
    /// not `visible`, which keeps a box and paints nothing of it
    /// ([CSS 2 §11.2](https://www.w3.org/TR/CSS2/visufx.html#visibility)),
    /// set on `slot` or on a box between it and its nearest button ancestor,
    /// or anywhere above it when it is in no button. A value the button has,
    /// its own or inherited, hides the whole button, which is its host's or
    /// its projection's to honour, and none of its face: a reader of a
    /// hidden button, and a name an `aria-labelledby` takes from one, read
    /// what it would show. A native button reads its children whatever
    /// their `visibility`: Contract admits none on its title or image, and
    /// its hosts measure and draw one face, a text badge's words included,
    /// so leaving a part out would need a layout that no `visibility` change
    /// asks for.
    fn hidden_in_its_button(&self, slot: u32) -> bool {
        // The nearest value set on `slot` or above it, below its button.
        let mut set = None;
        let mut at = slot;
        loop {
            if set.is_none() && self.style(at).mask.has(StyleId::Visibility) {
                set = Some(self.style(at).visibility);
            }
            let Some(parent) = self.parent(at) else { break };
            if self.is_native_button(parent) {
                return false;
            }
            if self.node_type(parent) == NodeType::Pressable {
                break;
            }
            at = parent;
        }
        set.is_some_and(|value| value != crate::Visibility::Visible)
    }

    /// Whether a face reads `child`: it has a box, which a `display: none`
    /// child has not, and it is not a text or an image `visibility` hides
    /// inside its button ([`Self::hidden_in_its_button`]). Any other hidden
    /// box is read, and keeps a face from fitting, since a descendant of it
    /// may be `visible` again.
    fn face_child(&self, child: u32) -> bool {
        self.style(child).display != crate::Display::None
            && !(matches!(self.node_type(child), NodeType::Text | NodeType::Image)
                && self.hidden_in_its_button(child))
    }

    /// The children a face reads ([`Self::face_child`]): no other is a
    /// title, a symbol or a badge, or a bar to fitting.
    fn face_children(&self, slot: u32) -> impl Iterator<Item = u32> + '_ {
        self.children(slot)
            .iter()
            .copied()
            .filter(|&child| self.face_child(child))
    }

    fn neutral_bar_symbol(&self, slot: u32) -> Option<(f32, f32)> {
        self.face_children(slot)
            .find_map(|child| self.bar_symbol_size(child))
            .map(|size| (self.root_font_size(), size))
    }

    pub(crate) fn neutral_tab_root(&self, slot: u32) -> Option<f32> {
        (self.is_neutral_tab(slot)
            && self.is_native_button(slot)
            && matches!(
                self.props(slot)
                    .str(PropId::ButtonStyle)
                    .unwrap_or("bordered"),
                "bordered" | "gray"
            ))
        .then(|| self.root_font_size())
    }

    pub(crate) fn neutral_tab_min_height(&self, slot: u32) -> Option<f32> {
        let root = self.neutral_tab_root(slot)?;
        let own = self.style(slot);
        if own.mask.union(own.written).has(StyleId::MinHeight) {
            return None;
        }
        // A known authored height bypasses the intrinsic measurement;
        // CSS's minimum must also constrain that engine size.
        crate::style::metrics::length_in(
            crate::generated::metric::TABBAR_HEIGHT,
            crate::style::metrics::Column::Neutral,
            self.computed_source(slot, StyleId::FontSize).font_size,
            root,
        )
    }

    fn neutral_role_floor(&self, slot: u32) -> bool {
        if matches!(
            self.props(slot).str(PropId::AccessibilityRole),
            Some("tab" | "radio")
        ) {
            return true;
        }
        self.neutral_menu_row(slot)
    }

    fn neutral_menu_row(&self, slot: u32) -> bool {
        let mut parent = self.parent(slot);
        while let Some(at) = parent {
            if self.props(at).str(PropId::AccessibilityRole) == Some("menu")
                || self.alert_state.choosers.contains(at)
            {
                return true;
            }
            parent = self.parent(at);
        }
        false
    }

    /// Whether a popover a shown source opens is a chooser, as the web's
    /// `beforetoggle` handler marks `data-exact-chooser`
    /// (navigation/popover.js): an `alertdialog` with no text of its own and
    /// no input anywhere in it.
    pub(crate) fn chooser_shape(&self, slot: u32) -> bool {
        let props = self.props(slot);
        props.str(PropId::AccessibilityRole) == Some("alertdialog")
            && props.get(PropId::Popover).is_some()
            && !self
                .children(slot)
                .iter()
                .any(|&c| self.node_type(c) == NodeType::Text)
            && !self
                .subtree(slot)
                .iter()
                .any(|&c| match self.props(c).str(PropId::SemanticTag) {
                    Some(tag) => tag == "input",
                    None => {
                        self.node_type(c) == NodeType::TextInput
                            || (self.node_type(c) == NodeType::Control
                                && !matches!(
                                    self.props(c).str(PropId::Type),
                                    Some("button" | "select" | "progress")
                                ))
                    }
                })
    }

    pub(crate) fn neutral_sheet_word(&self, slot: u32) -> bool {
        if crate::style::metrics::column() != crate::style::metrics::Column::Neutral {
            return false;
        }
        let Some(face) = self.press_face(slot) else {
            return false;
        };
        if face.label.is_none()
            || face.title.is_some()
            || face.subtitle.is_some()
            || face.symbol.is_none()
        {
            return false;
        }
        if face.symbol.as_deref() == Some("close")
            && self.parent(slot).is_some_and(|parent| {
                self.children(parent)
                    .iter()
                    .take_while(|&&c| c != slot)
                    .any(|&c| self.props(c).str(PropId::AccessibilityRole) == Some("heading"))
            })
        {
            return false;
        }
        let modal = |s| {
            self.props(s)
                .presentation()
                .is_some_and(crate::props::Presentation::sheet_like)
        };
        let mut parent = self.parent(slot);
        while let Some(header) = parent {
            parent = self.parent(header);
            if self.props(header).str(PropId::SemanticTag) != Some("header") {
                continue;
            }
            let Some(container) = parent else { continue };
            let in_sheet = modal(container)
                || self.parent(container).is_some_and(|sheet| {
                    modal(sheet)
                        && self.children(sheet).first() == Some(&container)
                        && self.children(container).first() == Some(&header)
                });
            // Only a written `appearance: none` takes the header out of the
            // sheet's rule (`data-exact-said~="appearance"`, element.rs).
            let style = self.style(header);
            let unsaid = !(style.written.has(StyleId::Appearance)
                && style.appearance == crate::Appearance::None);
            if in_sheet && unsaid && !crate::bars::site_header(&FaceTree(self), header) {
                return true;
            }
        }
        false
    }

    /// A face's text as read ([`Self::read_runs`]), its white space collapsed
    /// as its `white-space` has the web collapse it.
    fn read_words(&self, text: u32) -> String {
        self.collapse_runs(text, self.read_runs(text).concat())
    }

    /// A face's spoken text ([`Self::spoken_runs`]), collapsed like [`Self::read_words`].
    fn read_spoken_words(&self, text: u32) -> String {
        self.collapse_runs(text, self.spoken_runs(text).concat())
    }

    fn collapse_runs(&self, text: u32, words: String) -> String {
        let white_space = self
            .computed_source(text, StyleId::WhiteSpace)
            .white_space
            .model();
        exact_textflow::collapse(&[words.as_str()], white_space)
            .map_or(words, |collapsed| collapsed.runs.concat())
    }

    pub(crate) fn press_face(&self, slot: u32) -> Option<PressFace> {
        if !self.is_native_button(slot) && self.node_type(slot) != NodeType::Pressable {
            return None;
        }
        let mut face = PressFace {
            label: self
                .props(slot)
                .str(PropId::AccessibilityLabel)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            fits: true,
            ..PressFace::default()
        };
        let (mut texts, mut images, mut badges) = (0, 0, Vec::new());
        for child in self.face_children(slot) {
            match self.node_type(child) {
                NodeType::Text => {
                    texts += 1;
                    if texts <= 2 {
                        let text = self.read_words(child);
                        let text = (!text.is_empty()).then_some(text);
                        if texts == 1 {
                            face.spoken_title = text.as_ref().and_then(|drawn| {
                                let spoken = self.read_spoken_words(child);
                                (spoken != *drawn).then_some(spoken)
                            });
                            face.title = text;
                        } else {
                            face.subtitle = text;
                        }
                    }
                }
                NodeType::Image => {
                    images += 1;
                    if images == 1 {
                        let source = self.props(child).str(PropId::ImageSource);
                        match source.and_then(|s| s.strip_prefix("symbol:")) {
                            Some(symbol) => face.symbol = Some(symbol.to_owned()),
                            None => {
                                face.raster = source.is_some_and(|s| !s.is_empty());
                                face.fits &= self
                                    .computed_source(child, StyleId::ImageRendering)
                                    .image_rendering
                                    == crate::ImageRendering::Auto;
                                face.image = source.filter(|s| !s.is_empty()).map(|s| {
                                    crate::control::ButtonRasterImage {
                                        view: self.local_id(child),
                                        source: s.to_owned(),
                                        size: self.intrinsic(child),
                                    }
                                });
                            }
                        }
                        face.leading = face.title.is_none() && face.subtitle.is_none();
                    }
                }
                _ if self.is_badge_box(slot, child) => {
                    if let Some(badge) = self.read_badge(child) {
                        badges.push(badge);
                    }
                }
                _ => face.fits = false,
            }
        }
        face.fits &= texts <= 1 && images <= 1;
        // One badge box beside a face, or none: a box alone is a drawn face
        // (avatar/monogram), and two badge boxes make none.
        let has_face = face.title.is_some() || face.symbol.is_some() || face.raster;
        if has_face && badges.len() == 1 {
            let only = badges.pop().expect("len checked");
            face.badge = only.text.clone();
            face.item_badge = Some(only);
        }
        face.placement = match (self.style(slot).flex_direction, face.leading) {
            (crate::FlexDirection::Column | crate::FlexDirection::ColumnReverse, true) => {
                ButtonImagePlacement::Top
            }
            (crate::FlexDirection::Column | crate::FlexDirection::ColumnReverse, false) => {
                ButtonImagePlacement::Bottom
            }
            (_, true) => ButtonImagePlacement::Leading,
            (_, false) => ButtonImagePlacement::Trailing,
        };
        Some(face)
    }

    /// Whether `slot` is inside a navigation bar or toolbar (not inside a
    /// popover, dialog, or menu nested under that bar).
    pub(crate) fn inside_bar(&self, slot: u32) -> bool {
        let mut parent = self.parent(slot);
        while let Some(p) = parent {
            let props = self.props(p);
            if matches!(props.str(PropId::SemanticTag), Some("header"))
                || matches!(
                    props.str(PropId::ToolbarPlacement),
                    Some("bottom" | "window" | "navigation")
                )
            {
                return true;
            }
            if matches!(props.str(PropId::SemanticTag), Some("popover" | "dialog"))
                || props.get(PropId::Popover).is_some()
                || props.str(PropId::AccessibilityRole) == Some("menu")
            {
                return false;
            }
            parent = self.parent(p);
        }
        false
    }

    /// Whether `child` is a badge box of tab or bar button `slot` (LLP 1075.003
    /// §9.9, #2489): a box holding either nothing (indicator dot) or one text.
    pub(crate) fn is_badge_box(&self, slot: u32, child: u32) -> bool {
        let panel_tab = self.props(slot).str(PropId::AccessibilityRole) == Some("tab")
            && self
                .props(slot)
                .str(PropId::AccessibilityControls)
                .is_some_and(|s| !s.is_empty());
        (panel_tab || self.inside_bar(slot))
            && self.node_type(child) == NodeType::View
            && (self.children(child).is_empty()
                || matches!(self.children(child), [only] if self.node_type(*only) == NodeType::Text))
    }

    /// A tab or bar button's badge box in its face ([`Self::face_children`])
    /// when it shows: neither it nor its text is fully transparent or hidden
    /// inside the button ([`Self::hidden_in_its_button`]), its text is not
    /// `display: none`, its fill is visible, and if it holds text the text
    /// is non-empty.
    fn read_badge(&self, badge: u32) -> Option<crate::ButtonBadge> {
        let fill = self.style(badge).background_color?;
        if self.style(badge).opacity <= 0.0
            || self.hidden_in_its_button(badge)
            || (fill.resolve(false).a() == 0 && fill.resolve(true).a() == 0)
        {
            return None;
        }
        let badge_hidden =
            self.props(badge).bool(PropId::AccessibilityElementsHidden) == Some(true);
        let non_empty_label = |slot: u32| {
            self.props(slot)
                .str(PropId::AccessibilityLabel)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let badge_label = (!badge_hidden).then(|| non_empty_label(badge)).flatten();
        match self.children(badge) {
            [] => Some(crate::ButtonBadge {
                view: self.local_id(badge),
                accessibility_text: badge_label,
                text: None,
                background: fill,
                foreground: None,
            }),
            [text] => {
                let style = self.style(*text);
                if style.display == crate::Display::None
                    || style.opacity <= 0.0
                    || self.hidden_in_its_button(*text)
                {
                    return None;
                }
                let words = self.read_words(*text);
                let words = words.trim();
                if words.is_empty() {
                    return None;
                }
                let foreground = if self.style(*text).written.has(StyleId::TextColor) {
                    Some(self.style(*text).text_color)
                } else if self.style(badge).written.has(StyleId::TextColor) {
                    Some(self.style(badge).text_color)
                } else {
                    None
                };
                let accessibility_text = if badge_hidden {
                    None
                } else if let Some(label) = badge_label {
                    Some(label)
                } else if self.props(*text).bool(PropId::AccessibilityElementsHidden) == Some(true)
                {
                    None
                } else if let Some(label) = non_empty_label(*text) {
                    Some(label)
                } else {
                    let spoken = self.read_spoken_words(*text);
                    let spoken = spoken.trim();
                    (!spoken.is_empty()).then(|| spoken.to_owned())
                };
                Some(crate::ButtonBadge {
                    view: self.local_id(badge),
                    accessibility_text,
                    text: Some(words.to_owned()),
                    background: fill,
                    foreground,
                })
            }
            _ => None,
        }
    }

    pub(crate) fn button_face_style(&self, slot: u32) -> Option<ButtonFaceStyle> {
        let mut face = self.button_face_style_unresolved(slot)?;
        face.resolve_geometry(
            &self.env_of(slot),
            self.button_bases.get(&slot).copied().flatten(),
            self.frame(slot),
        );
        Some(face)
    }

    pub(crate) fn button_face_style_unresolved(&self, slot: u32) -> Option<ButtonFaceStyle> {
        if !self.is_native_button(slot) {
            return None;
        }
        let own = self.style(slot);
        let mac_menu_row = self.mac_menu_part(slot) == Some(super::alert::MacMenuPart::Button);
        let neutral_tab_root = self.neutral_tab_root(slot);
        let mut title_mask = mask(TITLE_ROWS);
        if crate::style::metrics::column() == crate::style::metrics::Column::Neutral {
            title_mask = title_mask.union(mask(&crate::TextStyle::ROWS));
        }
        let own_mask = if own.mask.has(StyleId::FontSize)
            && !own.written.has(StyleId::FontSize)
            && self.control_size_overrides_implied_font(slot)
        {
            own.mask.minus(StyleMask::of(StyleId::FontSize))
        } else {
            own.mask
        };
        let text_style = |child: Option<u32>| {
            let at = child.unwrap_or(slot);
            let mut style = self.computed_rows(at, title_mask);
            // Non-inheriting rows (line-clamp) also map from button to title.
            for &row in TITLE_ROWS {
                // A text style the title names gives its own (LLP 1115.000
                // D12.2).
                if !self.style(at).mask.has(row)
                    && own_mask.has(row)
                    && self.text_style_source(at, row).is_none()
                {
                    let mut one = StyleMask::EMPTY;
                    one.set(row);
                    style.copy_rows(own, one);
                }
            }
            style.mask = own_mask.union(self.style(at).mask).intersect(title_mask);
            if mac_menu_row {
                let align = StyleMask::of(StyleId::TextAlign);
                style.mask = style
                    .mask
                    .minus(align)
                    .union(own.written.union(self.style(at).written).intersect(align));
                style.direction = self.computed_source(at, StyleId::Direction).direction;
                style.mask.set(StyleId::Direction);
            }
            // A text style's weight and leading (LLP 1115.000 D12.2) are the
            // title's as much as its own rows are.
            for row in [StyleId::FontWeight, StyleId::LineHeight] {
                if title_mask.has(row) && self.text_style_source(at, row).is_some() {
                    style.mask.set(row);
                }
            }
            // Bold Text's step (LLP 1115.000 D12.3) on the weight the title
            // has, the button's included, said so the host paints it.
            if self.bold_text {
                let family = self.computed_source(at, StyleId::FontFamily).font_family;
                let weight = self.emboldened(at, style.font_weight, family);
                if weight != style.font_weight {
                    style.font_weight = weight;
                    style.mask.set(StyleId::FontWeight);
                }
            }
            style
        };
        let mut texts = self
            .face_children(slot)
            .filter(|&c| self.node_type(c) == NodeType::Text);
        let title = text_style(texts.next());
        let image = self
            .face_children(slot)
            .find(|&c| self.node_type(c) == NodeType::Image);
        let mut symbol = image.map_or_else(StyleProps::default, |c| {
            self.computed_style(c, StyleMask::INHERITED)
        });
        symbol.mask = image
            .map_or(StyleMask::EMPTY, |c| self.style(c).mask)
            .intersect(mask(&[
                StyleId::TintColor,
                StyleId::SymbolRendering,
                StyleId::FontSize,
                StyleId::FontWeight,
            ]));
        if !symbol.mask.has(StyleId::FontSize)
            && !(neutral_tab_root.is_some() && symbol.written.has(StyleId::FontSize))
        {
            symbol.font_size = title.font_size;
        }
        if !symbol.mask.has(StyleId::FontWeight) {
            symbol.font_weight = title.font_weight;
        }
        let mut button = self.computed_style(slot, StyleMask::INHERITED);
        button.mask = own.mask.intersect(mask(&[
            StyleId::PaddingTop,
            StyleId::PaddingRight,
            StyleId::PaddingBottom,
            StyleId::PaddingLeft,
            StyleId::BorderRadiusTopLeft,
            StyleId::BorderRadiusTopRight,
            StyleId::BorderRadiusBottomRight,
            StyleId::BorderRadiusBottomLeft,
            StyleId::ControlSize,
            StyleId::ControlCornerStyle,
            StyleId::RowGap,
            StyleId::ColumnGap,
            StyleId::FlexDirection,
        ]));
        let row_inset = if mac_menu_row {
            Some(
                [super::alert::mac_menu_metric(crate::generated::metric::MENU_ROW_PADDING_INLINE);
                    2],
            )
        } else {
            crate::rows::row_inset(self, slot)
        };
        // A platform row inset is the padding the host measures and places the title by.
        if let Some([left, right]) = row_inset {
            for (id, length) in [(StyleId::PaddingLeft, left), (StyleId::PaddingRight, right)] {
                if !own.written.has(id) {
                    let side = match id {
                        StyleId::PaddingLeft => &mut button.padding_left,
                        _ => &mut button.padding_right,
                    };
                    *side = crate::style::Dimension::Points(length);
                    button.mask.set(id);
                }
            }
        }
        // The Neutral tab's floor is below an own minimum, including a clear.
        // Keep this provenance when narrowing the host's configuration rows.
        if neutral_tab_root.is_some() && own.mask.has(StyleId::MinHeight) {
            button.mask.set(StyleId::MinHeight);
        }
        let column = matches!(
            own.flex_direction,
            crate::FlexDirection::Column | crate::FlexDirection::ColumnReverse
        );
        let (gap_row, gap) = if column {
            (StyleId::RowGap, own.row_gap)
        } else {
            (StyleId::ColumnGap, own.column_gap)
        };
        Some(ButtonFaceStyle {
            root_font_size: self.root_font_size(),
            neutral_bar_symbol: self.neutral_bar_symbol(slot),
            neutral_tab_root,
            neutral_role_floor: self.neutral_role_floor(slot),
            neutral_menu_row: self.neutral_menu_row(slot),
            mac_menu_row,
            title,
            subtitle: texts.next().map(|c| text_style(Some(c))),
            symbol,
            button,
            image_gap: own.mask.has(gap_row).then_some(gap),
            segment: self.segment_place(slot),
        })
    }

    /// A bar button that draws its face from the box its author gave it: a
    /// pressable or native button inside a bar with a width and a height
    /// written. A header the bar replaces is laid out as `display: none`, so
    /// no frame tells the host the points (LLP 1115: the author's geometry
    /// wins).
    pub(crate) fn bar_face_button(&self, slot: u32) -> bool {
        (self.is_native_button(slot) || self.node_type(slot) == NodeType::Pressable)
            && self.inside_bar(slot)
            && self.style(slot).written.has(StyleId::Width)
            && self.style(slot).written.has(StyleId::Height)
    }
}

impl crate::NodeRef<'_> {
    /// A direct badge box beside a bar button or link's face carries its
    /// authored sizing rows because the bar projects it without a layout frame.
    pub fn is_bar_badge_box(&self) -> bool {
        self.arena.parent(self.slot).is_some_and(|parent| {
            (self.arena.is_native_button(parent)
                || self.arena.node_type(parent) == NodeType::Pressable)
                && self.arena.is_badge_box(parent, self.slot)
                && self.arena.inside_bar(parent)
        })
    }

    /// [`Self::is_bar_face_button`]'s face: a direct child of one, whose own
    /// authored size the bar draws inside the button's authored box.
    pub fn is_bar_face_button_child(&self) -> bool {
        self.arena
            .parent(self.slot)
            .is_some_and(|parent| self.arena.bar_face_button(parent))
    }

    /// Whether this bar button draws its face from the box its author gave
    /// it (LLP 1115: the author's geometry wins).
    pub fn is_bar_face_button(&self) -> bool {
        self.arena.bar_face_button(self.slot)
    }

    /// Whether a reader of what a button shows reads this node, as
    /// `Kernel::press_face` reads a button's children: it has a box, and it
    /// is not a text or an image that `visibility` hides inside a custom
    /// button, by a value on it or on a box between it and the button, or
    /// anywhere when it is in no button. A value the button itself has
    /// hides nothing of its face, and a native button's children are read
    /// whatever their `visibility`. A host that reads a button's children
    /// beside its face asks this, so that both read the same ones.
    pub fn shows_in_face(&self) -> bool {
        self.arena.face_child(self.slot)
    }
}

/// The arena as the shared header rules read it (`bars::site_header`).
struct FaceTree<'a>(&'a NodeArena);

impl crate::bars::Tree for FaceTree<'_> {
    type Node = u32;

    fn facts(&self, slot: u32) -> u32 {
        let arena = self.0;
        let node = crate::NodeFacts {
            id: arena.local_id(slot),
            node_type: arena.node_type(slot),
            style: arena.style(slot),
            props: arena.props(slot),
            has_looks: false,
            is_root: arena.parent(slot).is_none(),
            inline_run: false,
            symbol_color: false,
        };
        let press = arena.is_native_button(slot) || node.node_type == NodeType::Pressable;
        crate::bars::fact::of(&node, press, false, None)
    }

    fn children(&self, slot: u32) -> Vec<u32> {
        self.0.children(slot).to_vec()
    }
}
