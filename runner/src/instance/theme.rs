//! A design's app modes in the instance tree (LLP 1121 D5, D7): the tuple
//! around each node, the rows that read a token, and a mode boundary's
//! implied rows. Names resolve where a row's text is parsed
//! (`bridge::set_plan_style`), in the theme table of the node's tuple; the
//! kernel stores only selected values, and the runner keeps each themed row
//! beside its text, to set it again when a slice or a token changes.

use exact_kernel::{StyleId, ViewId};
use exact_plan::{BindingKind, NodesRow, Plan, Value};
use std::{collections::HashMap, rc::Rc};

/// The inherited rows that hold a colour, which a mode boundary writes
/// again (D7): every one the schema marks inherited, in this order.
pub(super) const INHERITED: [StyleId; 8] = [
    StyleId::TextColor,
    StyleId::CaretColor,
    StyleId::Fill,
    StyleId::Stroke,
    StyleId::AccentColor,
    StyleId::TextShadow,
    StyleId::TextStrokeColor,
    StyleId::SymbolPalette,
];

/// What the nodes being visited are in: their app tuple, and for each
/// [`INHERITED`] row the text of the nearest ancestor's row when that row
/// read a token (`None` when it read none, or no ancestor sets it).
#[derive(Debug, Clone, Default)]
pub struct Around {
    /// The app tuple: the window's, overridden by the pins above.
    pub tuple: u32,
    /// The nearest themed text of each inherited colour row.
    pub inherited: [Option<Value>; 8],
    /// Every themed row is set again and every node visited: the window's
    /// tuple changed (`setMode`) or a pin above the visit did.
    pub retheme: bool,
}

/// One row whose text read a token.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemedRow {
    /// The style row.
    pub style: StyleId,
    /// Its text as set.
    pub text: Value,
    /// The app tuple it was set in.
    pub tuple: u32,
    /// Its author wrote it (LLP 1115.000 D2); a boundary's implied row not.
    pub written: bool,
    /// A boundary set it (D7's implied row), not a binding.
    pub implied: bool,
    /// The tokens it read, as `theme::name_bit`s.
    pub tokens: u64,
}

impl ThemedRow {
    /// Its text parsed in `tuple`; `None` when the row refuses it there.
    pub fn resolve_in(&self, plan: &Plan, tuple: u32) -> Option<exact_kernel::StyleProps> {
        let mut patch = exact_kernel::StyleProps::default();
        let _tuple = Bound::new(tuple);
        let set = crate::bridge::set_plan_style(&mut patch, self.style as u16, &self.text, plan);
        set.is_ok().then_some(patch)
    }
}

/// A Markdown node's `atomFaces` whose colours read a token (LLP 1045.000
/// D2): the faces as the bridge named them, read again in their tuple when
/// a token changes, as a row's text is.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemedFaces {
    /// The faces' named JSON, the colours as written.
    pub text: exact_kernel::PropValue,
    /// The app tuple they were read in.
    pub tuple: u32,
    /// The tokens they read, as `theme::name_bit`s.
    pub tokens: u64,
    /// The colours the faces as last set refused, as written. A read again
    /// that refuses one of these sets the faces anyway; one that refuses
    /// any other colour, which the faces as set took, keeps them.
    pub refused: Vec<String>,
}

/// A field's declaration table and its last resolved paint.
#[derive(Debug, Clone)]
pub(crate) struct ThemedDecorations {
    pub(crate) text: exact_kernel::PropValue,
    pub(crate) tuple: u32,
    pub(crate) resolved: crate::decorations::ResolvedStyles,
}

/// The end of a refused colour's journal line. A first read sets the faces
/// with the colour empty, so its kind's paint stands; a read again that
/// refuses a colour the faces as set took keeps those faces.
pub(crate) const KIND: &str = "its kind's paint stands";
pub(crate) const KEPT: &str = "its faces stay as they were";

/// The colours a read again refused (`now`) that the faces as set took:
/// those faces refused only `set`. Any such colour keeps them.
pub(crate) fn newly_refused(now: &[String], set: &[String]) -> Vec<String> {
    now.iter().filter(|t| !set.contains(t)).cloned().collect()
}

/// Every row that read a token and took its text, by view and row (D7's
/// index): what a token's new value sets again, with no tree visited and no
/// binding evaluated, unless a row refuses it (`Runner::set_tokens`). The
/// row and look maps allocate on first insertion. Checkpoints share them
/// until they change.
#[derive(Debug, Default, Clone)]
pub struct ThemeIndex {
    rows: Option<Rc<HashMap<(ViewId, u16), ThemedRow>>>,
    /// Each node's state looks that read a token (LLP 1121 D8): what a
    /// token's new value resolves again, as `rows` are.
    looks: Option<Rc<HashMap<ViewId, super::looks::Looks>>>,
    /// Each Markdown node's faces that read a token, likewise.
    faces: std::collections::HashMap<ViewId, ThemedFaces>,
    /// Each field's decoration declarations that read a token, likewise.
    pub(crate) decorations: std::collections::HashMap<ViewId, ThemedDecorations>,
    /// Each row whose text read a token and was refused, by view, row and
    /// whether a boundary implied it: the tokens it read. An edit of one
    /// may make the row take its text, which changes what its node passes
    /// on, so it visits the tree (`Runner::set_tokens`).
    refused: std::collections::HashMap<(ViewId, u16, bool), u64>,
    /// The window's app tuple (`setMode`), which a visit starts in.
    pub window: u32,
    /// The window's tuple moved since a visit last started: the next one
    /// sets every themed row again.
    pub moved: bool,
}

impl ThemeIndex {
    /// `view`'s `row`, which read a token.
    pub(super) fn put(&mut self, view: ViewId, row: ThemedRow) {
        Rc::make_mut(self.rows.get_or_insert_default()).insert((view, row.style as u16), row);
    }

    pub(super) fn set_look(&mut self, view: ViewId, looks: super::looks::Looks) {
        if looks.tokens != 0 {
            Rc::make_mut(self.looks.get_or_insert_default()).insert(view, looks);
        } else if let Some(looks) = self
            .looks
            .as_mut()
            .filter(|looks| Rc::strong_count(looks) == 1 || looks.contains_key(&view))
        {
            Rc::make_mut(looks).remove(&view);
        }
    }

    /// `view`'s `style`, when it read a token.
    pub fn row(&self, view: ViewId, style: StyleId) -> Option<&ThemedRow> {
        self.rows.as_ref()?.get(&(view, style as u16))
    }

    /// `view`'s `style`, set again, read `tokens` too: a token's new value
    /// may read one its old value didn't (a shadow over a base the design
    /// sets, LLP 1121 stage 12 B3), which an edit of that one then sets
    /// again. The bits are added, never replaced: a row whose text no
    /// longer reads a token keeps its bit, which costs at most one re-set
    /// that changes nothing (bits are already shared by names, `name_bit`),
    /// where replacing them could drop a read the parse didn't repeat.
    pub(crate) fn also_read(&mut self, view: ViewId, style: StyleId, tokens: u64) {
        let key = (view, style as u16);
        if let Some(rows) = self
            .rows
            .as_mut()
            .filter(|rows| rows.get(&key).is_some_and(|row| tokens & !row.tokens != 0))
        {
            Rc::make_mut(rows).get_mut(&key).unwrap().tokens |= tokens;
        }
    }

    /// `view`'s state looks, resolved again, read `tokens` too, added as
    /// [`ThemeIndex::also_read`] adds a row's.
    pub(crate) fn looks_read(&mut self, view: ViewId, tokens: u64) {
        if let Some(looks) = self.looks.as_mut().filter(|looks| {
            looks
                .get(&view)
                .is_some_and(|look| tokens & !look.tokens != 0)
        }) {
            Rc::make_mut(looks).get_mut(&view).unwrap().tokens |= tokens;
        }
    }

    /// `view`'s faces, read again, read `tokens` too, added as
    /// [`ThemeIndex::also_read`] adds a row's.
    pub(crate) fn faces_read(&mut self, view: ViewId, tokens: u64) {
        if let Some(f) = self.faces.get_mut(&view) {
            f.tokens |= tokens;
        }
    }

    /// `view`'s faces, set again, refuse `refused`.
    pub(crate) fn faces_set(&mut self, view: ViewId, refused: Vec<String>) {
        if let Some(f) = self.faces.get_mut(&view) {
            f.refused = refused;
        }
    }

    /// Each Markdown node's faces that read a token, by view.
    pub fn faces(&self) -> impl Iterator<Item = (ViewId, &ThemedFaces)> + '_ {
        self.faces.iter().map(|(view, f)| (*view, f))
    }

    pub(super) fn decoration_styles(
        &self,
        view: ViewId,
        text: &exact_kernel::PropValue,
    ) -> Option<&crate::decorations::ResolvedStyles> {
        self.decorations
            .get(&view)
            .filter(|table| table.text == *text)
            .map(|table| &table.resolved)
    }

    /// `view`'s `style`, from its binding or a boundary (`implied`), was
    /// refused a text that read `tokens`; none when it took it, or read none.
    pub(super) fn refused(&mut self, view: ViewId, style: StyleId, implied: bool, tokens: u64) {
        let key = (view, style as u16, implied);
        match tokens {
            0 => self.refused.remove(&key),
            _ => self.refused.insert(key, tokens),
        };
    }

    /// How many rows `live` says are shown were refused a text that read
    /// one of `tokens`.
    pub(crate) fn refuses(&self, tokens: u64, live: impl Fn(ViewId) -> bool) -> usize {
        (self.refused.iter())
            .filter(|((view, ..), read)| *read & tokens != 0 && live(*view))
            .count()
    }

    /// `view`'s `style` reads no token now.
    pub(super) fn drop_row(&mut self, view: ViewId, style: StyleId) {
        let key = (view, style as u16);
        if let Some(rows) = self
            .rows
            .as_mut()
            .filter(|rows| Rc::strong_count(rows) == 1 || rows.contains_key(&key))
        {
            Rc::make_mut(rows).remove(&key);
        }
    }

    /// Forget the views `live` says are gone.
    pub(super) fn retain(&mut self, live: &impl Fn(ViewId) -> bool) {
        if let Some(rows) = self
            .rows
            .as_mut()
            .filter(|rows| Rc::strong_count(rows) == 1 || rows.keys().any(|(view, _)| !live(*view)))
        {
            Rc::make_mut(rows).retain(|(view, _), _| live(*view));
        }
        if let Some(looks) = self
            .looks
            .as_mut()
            .filter(|looks| Rc::strong_count(looks) == 1 || looks.keys().any(|view| !live(*view)))
        {
            Rc::make_mut(looks).retain(|view, _| live(*view));
        }
        self.faces.retain(|view, _| live(*view));
        self.decorations.retain(|view, _| live(*view));
        self.refused.retain(|(view, ..), _| live(*view));
    }

    /// Each node's state looks that read a token, by view.
    pub fn looks(&self) -> impl Iterator<Item = (ViewId, &super::looks::Looks)> + '_ {
        self.looks
            .iter()
            .flat_map(|looks| looks.iter())
            .map(|(view, l)| (*view, l))
    }

    /// `view`'s state looks, when they read a token.
    pub fn look(&self, view: ViewId) -> Option<&super::looks::Looks> {
        self.looks.as_ref()?.get(&view)
    }

    /// Every themed row, in no order.
    pub fn rows(&self) -> impl Iterator<Item = (ViewId, &ThemedRow)> + '_ {
        self.rows
            .iter()
            .flat_map(|rows| rows.iter())
            .map(|((view, _), r)| (*view, r))
    }

    /// How many rows read a token.
    pub fn len(&self) -> usize {
        self.rows.as_deref().map_or(0, HashMap::len)
    }

    /// Whether no row reads a token.
    pub fn is_empty(&self) -> bool {
        self.rows.as_deref().is_none_or(HashMap::is_empty)
    }
}

/// The index of `row`'s binding of `style`, if it has one.
pub(super) fn binding_of(plan: &Plan, row: &NodesRow, style: StyleId) -> Option<usize> {
    row.bindings.iter().position(|b| {
        let b = plan.binding(b);
        b.kind == BindingKind::Style && b.id == style as u16
    })
}

/// The active binding of `style` on `row`, when any binding sets it.
fn active_binding_of(
    plan: &Plan,
    row: &NodesRow,
    themed: &Themed,
    style: StyleId,
) -> Option<usize> {
    (0..row.bindings.len as usize).rev().find(|&i| {
        let b = plan.binding(exact_plan::BindingsId(row.bindings.start + i as u32));
        b.kind == BindingKind::Style && b.id == style as u16 && themed.sets(i)
    })
}

/// Whether `row` is a mode boundary: it pins modes or sets a scheme (D7).
pub(crate) fn boundary(plan: &Plan, row: &NodesRow) -> bool {
    binding_of(plan, row, StyleId::Mode).is_some()
        || binding_of(plan, row, StyleId::ColorScheme).is_some()
}

/// The tuple a node pinning `pin` makes over `around`; `around` with no pin,
/// or one the plan's axes refuse (its row was unset and said so).
pub(super) fn tuple_of(plan: &Plan, pin: Option<&Value>, around: u32) -> u32 {
    pin.and_then(Value::as_str)
        .and_then(|text| crate::bridge::pinned(plan, text, around))
        .unwrap_or(around)
}

/// Per binding of a node: whether its last text read a token, and whether
/// it set its row (a row it unset, or whose value the row refused, is the
/// inherited one's). A bit a binding, the first 64 inline and the rest, for
/// the rare node with more bindings, beside.
#[derive(Debug, Default, Clone)]
pub(super) struct Themed {
    named: u64,
    set: u64,
    rest: Option<Box<[Vec<bool>; 2]>>,
}

impl Themed {
    fn bit(&self, inline: u64, list: usize, i: usize) -> bool {
        match i {
            0..64 => inline & (1 << i) != 0,
            _ => (self.rest.as_ref()).is_some_and(|rest| rest[list].get(i - 64) == Some(&true)),
        }
    }

    pub(super) fn get(&self, i: usize) -> bool {
        self.bit(self.named, 0, i)
    }

    pub(super) fn sets(&self, i: usize) -> bool {
        self.bit(self.set, 1, i)
    }

    pub(super) fn set(&mut self, i: usize, named: bool, set: bool) {
        let put = |word: &mut u64, on: bool| match on {
            true => *word |= 1 << i,
            false => *word &= !(1 << i),
        };
        match i {
            0..64 => {
                put(&mut self.named, named);
                put(&mut self.set, set);
            }
            _ if !named && !set && self.rest.is_none() => {}
            _ => {
                let rest = self.rest.get_or_insert_with(Default::default);
                for (list, on) in rest.iter_mut().zip([named, set]) {
                    if list.len() <= i - 64 {
                        list.resize(i - 63, false);
                    }
                    list[i - 64] = on;
                }
            }
        }
    }
}

/// The app tuple rows are parsed in, restored when dropped (a refused
/// binding returns early).
pub(super) struct Bound(u32);

impl Bound {
    pub(super) fn new(tuple: u32) -> Bound {
        Bound(crate::bridge::set_tuple(tuple))
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        crate::bridge::set_tuple(self.0);
    }
}

impl super::NodeInst {
    pub(super) fn decoration_styles(
        &mut self,
        u: &mut super::Update<'_>,
        i: usize,
        text: exact_kernel::PropValue,
    ) -> exact_kernel::PropValue {
        let _roles = u.roles.map(exact_kernel::style::roles::bind);
        let tuple = self.tuple;
        let previous = u.ids.theme.decoration_styles(self.view, &text);
        let resolved = crate::decorations::resolve_styles(u.env.plan, tuple, &text, previous);
        let value = resolved.value.clone();
        self.themed.set(i, resolved.tokens != 0, false);
        if resolved.tokens != 0 {
            u.ids.theme.decorations.insert(
                self.view,
                ThemedDecorations {
                    text,
                    tuple,
                    resolved,
                },
            );
        } else {
            u.ids.theme.decorations.remove(&self.view);
        }
        value
    }

    /// Enter this node's children: their tuple is its own, their inherited
    /// colours what it sets or passes on, and a tuple that moved since
    /// `before` sets every themed row below again. The modes it was in.
    pub(super) fn enter(&mut self, u: &mut super::Update<'_>, before: u32) -> Around {
        let plan = u.env.plan;
        if plan.theme.is_empty() {
            return u.theme.clone();
        }
        let row = plan.node(self.node);
        // A row it sets passes its text on when that read a token, else
        // nothing; a row it does not set, its implied row's or the one around.
        let inherited = std::array::from_fn(|k| {
            match active_binding_of(plan, &row, &self.themed, INHERITED[k]) {
                Some(b) => self
                    .themed
                    .get(b)
                    .then(|| self.emitted(plan, u.sites, b))
                    .flatten(),
                None => match self
                    .rare
                    .as_ref()
                    .and_then(|r| r.implied.as_ref()?[k].clone())
                {
                    Some(text) => Some(text),
                    None => u.theme.inherited[k].clone(),
                },
            }
        });
        let saved = u.theme.clone();
        // A pin that moved, or a colour its descendants inherit, which a
        // boundary below sets again in its own tuple.
        let moved = std::mem::take(&mut self.colour_moved);
        u.theme.retheme |= self.tuple != before || moved;
        u.theme.tuple = self.tuple;
        u.theme.inherited = inherited;
        saved
    }

    /// Binding `i`'s `atomFaces` (LLP 1045.000 D2), each face's colours read
    /// as a bound colour row's are, in this node's tuple
    /// (`bridge::atom_face_paint`): the value to set, or `None` to leave the
    /// faces as they are. A first read journals each colour that is none,
    /// which then leaves its kind's paint. A read again of the same faces,
    /// when the tuple moves, leaves them as they were if it refuses a colour
    /// the faces as set took, and journals that colour; one they already
    /// refused is refused again without a line. Faces that read a token are
    /// kept in the index, read again when the token changes, and their
    /// binding is set again when the tuple moves, as a themed row's is.
    pub(super) fn faces(
        &mut self,
        u: &mut super::Update<'_>,
        i: usize,
        text: exact_kernel::PropValue,
    ) -> Option<exact_kernel::PropValue> {
        let again = (u.ids.theme.faces.get(&self.view))
            .filter(|f| f.text == text)
            .map(|f| (f.refused.clone(), f.tokens));
        exact_kernel::style::theme::take_named();
        let mut refused = Vec::new();
        let painted = crate::bridge::atom_face_paint(
            u.env.plan,
            exact_kernel::PropId::AtomFaces,
            text.clone(),
            &mut refused,
        );
        let mut tokens = exact_kernel::style::theme::take_named();
        let view = self.view;
        let (value, refused) = match again {
            Some((set, read)) => {
                tokens |= read;
                let newly = newly_refused(&refused, &set);
                for text in &newly {
                    u.notes.push(super::invalid_face(view, text.clone(), KEPT));
                }
                match newly.is_empty() {
                    true => (Some(painted), refused),
                    false => (None, set),
                }
            }
            None => {
                for text in &refused {
                    u.notes.push(super::invalid_face(view, text.clone(), KIND));
                }
                (Some(painted), refused)
            }
        };
        self.themed.set(i, tokens != 0, false);
        match tokens {
            0 => {
                u.ids.theme.faces.remove(&view);
            }
            _ => {
                let tuple = self.tuple;
                let faces = ThemedFaces {
                    text,
                    tuple,
                    tokens,
                    refused,
                };
                u.ids.theme.faces.insert(view, faces);
            }
        }
        value
    }

    /// Binding `i`'s faces are cleared: they read no token now.
    pub(super) fn unthemed_faces(&mut self, u: &mut super::Update<'_>, i: usize) {
        self.themed.set(i, false, false);
        u.ids.theme.faces.remove(&self.view);
    }

    /// Binding `i` set `style`'s row from `text` (`ok`): kept beside the
    /// tokens the parse read, else forgotten. A text the row refused that
    /// read one is read again when the tuple moves, and its tokens kept, as
    /// the token's value in another tuple, or after an edit, may be one the
    /// row takes (a mix over a token that is a platform colour in one mode,
    /// LLP 1095 D10).
    pub(super) fn index(
        &mut self,
        u: &mut super::Update<'_>,
        i: usize,
        binding: &exact_plan::BindingsRow,
        text: &Value,
        ok: bool,
    ) {
        let tokens = exact_kernel::style::theme::take_named();
        let Some(style) = StyleId::from_bit(binding.id as u32) else {
            return;
        };
        self.colour_moved |= INHERITED.contains(&style);
        self.themed.set(i, tokens != 0, ok);
        if !ok {
            self.unimply(style);
        }
        u.ids
            .theme
            .refused(self.view, style, false, if ok { 0 } else { tokens });
        match ok && tokens != 0 {
            true => u.ids.theme.put(
                self.view,
                ThemedRow {
                    style,
                    text: text.clone(),
                    tuple: self.tuple,
                    written: binding.written,
                    implied: false,
                    tokens,
                },
            ),
            false => u.ids.theme.drop_row(self.view, style),
        }
    }

    /// Binding `i`'s `style` row was unset: it reads no token.
    pub(super) fn unthemed(&mut self, u: &mut super::Update<'_>, i: usize, style: StyleId) {
        self.colour_moved |= INHERITED.contains(&style);
        self.themed.set(i, false, false);
        u.ids.theme.drop_row(self.view, style);
        u.ids.theme.refused(self.view, style, false, 0);
        self.unimply(style);
    }

    /// The binding's clear (or a value the row refused) cleared `style`'s
    /// row, an implied one with it: a boundary sets it again (`boundary_rows`),
    /// unwritten, though what it implies has not changed since.
    fn unimply(&mut self, style: StyleId) {
        let k = INHERITED.iter().position(|s| *s == style);
        if let (Some(k), Some(implied)) = (k, self.rare.as_mut().and_then(|r| r.implied.as_mut())) {
            implied[k] = None;
        }
    }

    /// A mode boundary's implied rows (D7): each inherited colour row it does
    /// not set, whose nearest ancestor's row read a token, set again from
    /// that text in this node's tuple. `force` sets them whatever they were.
    pub(super) fn boundary_rows(
        &mut self,
        u: &mut super::Update<'_>,
        patch: &mut Option<Box<exact_kernel::StyleProps>>,
        force: bool,
    ) {
        let plan = u.env.plan;
        let row = plan.node(self.node);
        let (view, tuple) = (self.view, self.tuple);
        for (k, style) in INHERITED.into_iter().enumerate() {
            // Its own row stands: an implied one is set again when it goes.
            if active_binding_of(plan, &row, &self.themed, style).is_some() {
                if let Some(implied) = self.rare.as_mut().and_then(|r| r.implied.as_mut()) {
                    implied[k] = None;
                }
                u.ids.theme.refused(view, style, true, 0);
                continue;
            }
            let mut want = u.theme.inherited[k].clone();
            let implied = self.rare().implied.get_or_insert_with(Default::default);
            if want == implied[k] && !force {
                continue;
            }
            if let Some(text) = &want {
                let p = patch.get_or_insert_with(Box::default);
                exact_kernel::style::theme::take_named();
                let set = crate::bridge::set_plan_style(p, style as u16, text, plan);
                let tokens = exact_kernel::style::theme::take_named();
                let refused = if set.is_ok() { 0 } else { tokens };
                u.ids.theme.refused(view, style, true, refused);
                if set.is_ok() {
                    u.ids.theme.put(
                        view,
                        ThemedRow {
                            style,
                            text: text.clone(),
                            tuple,
                            written: false,
                            implied: true,
                            tokens,
                        },
                    );
                    implied[k] = want;
                    continue;
                }
                // Refused in this tuple: the text is left unset, so the next
                // visit parses it again, and a row it implied before goes.
                want = None;
            } else {
                u.ids.theme.refused(view, style, true, 0);
            }
            if implied[k].is_some() {
                let mut mask = exact_kernel::StyleMask::default();
                mask.set(style);
                u.ops.push(exact_kernel::Op::ClearStyle {
                    id: view,
                    mask,
                    written: false,
                });
                u.ids.theme.drop_row(view, style);
            }
            implied[k] = want;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::looks::Looks;

    #[test]
    fn retain_keeps_unchanged_theme_maps_shared() {
        let mut theme = ThemeIndex::default();
        theme.put(
            1,
            ThemedRow {
                style: StyleId::TextColor,
                text: Value::str("var(--ink)"),
                tuple: 0,
                written: true,
                implied: false,
                tokens: 1,
            },
        );
        theme.set_look(
            2,
            Looks {
                tuple: 0,
                tokens: 1,
                states: vec![],
            },
        );
        let checkpoint = theme.clone();
        let rows = checkpoint.rows.as_ref().unwrap();
        let looks = checkpoint.looks.as_ref().unwrap();

        theme.retain(&|_| true);
        assert!(
            Rc::ptr_eq(theme.rows.as_ref().unwrap(), rows),
            "themed rows"
        );
        assert!(
            Rc::ptr_eq(theme.looks.as_ref().unwrap(), looks),
            "themed looks"
        );

        theme.retain(&|view| view != 1);
        assert!(theme.row(1, StyleId::TextColor).is_none());
        assert!(checkpoint.row(1, StyleId::TextColor).is_some());
        assert!(Rc::ptr_eq(theme.looks.as_ref().unwrap(), looks));

        theme.retain(&|view| view != 2);
        assert!(theme.look(2).is_none());
        assert!(checkpoint.look(2).is_some());
    }

    #[test]
    fn hosted_readout_with_color_scheme_keeps_bar_label_color() {
        use crate::{DataError, DataSource, Runner};
        use exact_kernel::{ColorValue, ControlFont, FontStyle, HostBlock, HostCover, Kernel};

        struct Empty;
        impl DataSource for Empty {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                unreachable!()
            }
        }

        const APP: &str = r#"theme
  ink="light-dark(#22221b, #d4d1c9)"
  accent="light-dark(#4a5a3a, #a2b585)"

component App
  view
    column
      header testId="hdr" color="ink"
        row testId="readout" color-scheme="dark"
          text "Count" testId="label"
        row testId="nested"
          row color-scheme="dark"
            text "Nested" testId="nested-label"
        row testId="authored" color-scheme="dark" color="accent"
          text "Authored" testId="authored-label"
"#;
        let plan = contract::compile(APP).unwrap();
        let mut r = Runner::boot(
            plan,
            Empty,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();

        let view_of = |r: &Runner<Empty>, id: &str| {
            let k = r.kernel();
            k.node_by_key(k.find_by_test_id(id)[0]).unwrap().id
        };
        let hdr = view_of(&r, "hdr");
        let readout = view_of(&r, "readout");
        let label_view = view_of(&r, "label");
        let nested = view_of(&r, "nested");
        let nested_label = view_of(&r, "nested-label");
        let authored = view_of(&r, "authored");
        let authored_label = view_of(&r, "authored-label");

        let mut env = r.kernel().env().clone();
        env.bar_item_font = Some(ControlFont {
            family: "system-ui".into(),
            family_id: 0,
            size: 17.0,
            weight: 500,
            style: FontStyle::Normal,
        });
        r.kernel_mut().set_env(env).unwrap();
        r.kernel_mut()
            .set_host_cover(hdr, Some(HostCover::Bar))
            .unwrap();
        let block = HostBlock {
            tactic: Default::default(),
            width: exact_kernel::BlockAxis::AtMost(300.0),
            height: exact_kernel::BlockAxis::AtMost(44.0),
        };
        for item in [readout, nested, authored] {
            r.kernel_mut().set_host_block(item, Some(block)).unwrap();
            r.set_bar_item(item, true).unwrap();
        }

        let bar_label = ColorValue::Role(
            exact_kernel::style::roles::role("-exact-label").expect("schema role"),
        );
        let color_of = |r: &Runner<Empty>, view| r.kernel().node(view).unwrap().text_color();

        assert_eq!(
            color_of(&r, label_view),
            bar_label,
            "hosted readout writing color-scheme must take the bar's label colour, not the header's implied ink"
        );
        assert_eq!(
            color_of(&r, nested_label),
            bar_label,
            "mode boundary inside a hosted readout must also keep the bar's label colour"
        );
        assert_ne!(
            color_of(&r, authored_label),
            bar_label,
            "authored color on a hosted readout must win over the bar's label colour"
        );

        // Unhosting restores the header's implied dark-mode ink token colour.
        r.set_bar_item(readout, false).unwrap();
        assert_ne!(
            color_of(&r, label_view),
            bar_label,
            "unhosting a readout restores the header's implied token colour"
        );
    }
}
