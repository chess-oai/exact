//! The design server's write check of the rows a write reaches (LLP 1121
//! D3 and D7; QUEUE's "the server's write check doesn't see a Contract
//! row's kind", theme2's 14:19 ruling). The retention build's walk
//! (`scan::Read::of`) keeps each style row whose value is literal
//! ([`kept`]), and the design server keeps that map beside the
//! retention. On a write, [`check`] runs the compiler's own check of a row
//! (`values::check_style_value`) on just the rows that name a token the
//! write touches, through any chain of references, with the design bound
//! as the compiler binds it ([`super::fold`], [`super::bind`]). A row that
//! passes under the design before the write and fails after is refused,
//! in the compiler's words. A row already failing is the file's own, as
//! the build says, so a write that only turns one failure into another is
//! not refused either.
//!
//! A font row (`font`, `font-family`, `font-weight`, `font-style`) is
//! judged with its node's fonts ([`Fonts`]) through lowering's own
//! `type_tokens::tokens_named` and `fonts::font_use` (stage 13 D1).
//!
//! A row whose value is computed (a name, a template with holes, a choice
//! with such an arm) is judged whole, as the build judges it: its literal
//! arms, and, where its type is a string for certain ([`typed`]), every
//! number token a number row's value may name (stage 13 D2). Under a `for`
//! or `match` it is typed and judged in the arm's scope, the names pushed
//! as lowering pushes them, and through a `let` with its binding typed
//! (stage 14 E).
//!
//! An SVG element's rows are judged as lowering lowers them, renamed and
//! coerced first (`svg::coerce_lengths`, stage 13 D3): a light's `x` is the
//! prop `lightX`, no row; a rect's `x` a row, a unitless one a number.
//!
//! A `style`'s row is judged where an element applies it, as lowering
//! applies it there (`class::rows`), with that element's fonts and typing,
//! keyed by the element too: refused once, at the style row, as the build
//! refuses it (theme2's 02:08 ruling).
//!
//! A written shorthand or `flex` row is expanded by lowering's own
//! `shorthands::component` or `values::flex_component`, and each longhand
//! judged in row order, the row's own refusal the build's of that row
//! (theme2's ruling on the shorthand plan).
//!
//! Not checked here, and still caught by the build after a miss: a
//! computed row whose type its scope doesn't give by its form (a call, an
//! index, a `let` inside another form), and any computed row in a `for` or
//! `match` (either arm) whose subject is such, whose number tokens are the
//! build's (a literal row there is judged as anywhere); a computed
//! shorthand or `flex`; a state part's row; a style's row any element
//! applying it leaves to the build (lowering rewrites its class rows first,
//! it chooses between styles, or the `for` or `match` around it isn't typed:
//! `scan::Read::of`); and refusals outside a style row (an SVG attribute, a
//! canvas). A newly failing row is the design server's trigger: the first
//! diagnostic of the proposed design's build is the refusal, which
//! [`first_failing`] says when every use the write reaches is a row judged
//! here ([`Left`]) and the build before it passed, and only a build
//! otherwise.

pub(crate) use super::row_index::FontFile;
pub use super::row_index::{Declared, RequiredIcons, RowSet, Rows};
use super::{bind, fold, profiles, scan, Origin, Refusals, Sink, ThemeEntry};
pub use crate::box_transform::{BoxTransform, TransformChain};
use crate::LowerError;
use contract_syntax::{Attr, Expr, Span};
use exact_forma as forma;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

thread_local! {
    /// The literal rows the last design lowered on this thread names.
    static ROWS: RefCell<Rows> = RefCell::new(Rows::default());
    /// What those rows leave to the build.
    static LEFT: RefCell<Left> = RefCell::new(Left::default());
}

/// The design's uses the row map leaves to the build: every word a literal
/// writes outside a judged row (a role's other name inside one too), each
/// role such a word names, and whether a style row it leaves is computed,
/// where a string from data may name any token.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Left {
    pub(crate) words: std::collections::BTreeSet<String>,
    pub(crate) roles: std::collections::BTreeSet<String>,
    pub(crate) computed: bool,
}

impl Left {
    /// Whether a write to `touched`, folded as `folded`, reaches a use the
    /// row map leaves to the build, whose refusal only a build can place.
    pub fn reaches(&self, touched: &[&str], folded: &forma::Folding) -> bool {
        self.computed
            || reach(touched, folded)
                .iter()
                .any(|h| self.words.contains(h) || self.roles.contains(h))
    }
}

/// Leave `left` for [`left`] beside the rows.
pub(crate) fn note_left(left: Left) {
    LEFT.with(|l| *l.borrow_mut() = left);
}

/// What the last build's rows on this thread leave to the build, taken.
pub fn left() -> Left {
    LEFT.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// A literal row, and every place it is written alike (one name, one
/// literal: an expanded app writes most rows many times over).
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The row as first written.
    pub attr: Attr,
    /// Each place it is written.
    pub places: Vec<Place>,
    /// A font row's node's fonts, as lowering judges the row with them.
    pub fonts: Option<Fonts>,
    /// A computed row's type as lowering types it, and the scope and
    /// shapes it is judged in; `None` for a literal row.
    pub computed: Option<(contract_types::Ty, Typing)>,
    /// The `font-family` of its element and of each element around it, as
    /// lowering reads them before any row (`fonts::font_use`): one it can't
    /// read under a design leaves the row to the build there.
    pub within: Option<Arc<Vec<Fonts>>>,
    /// When this row is a box's `transform`, its lowering mode under the bound
    /// design (`box_transform::lower_attr`).
    pub box_transform: Option<BoxTransform>,
    /// Interned box `transform` chain on this element and its ancestors; one
    /// already failing under the pre-write design leaves the row to the build.
    pub within_transforms: Option<TransformChain>,
    /// Forma icon names required by an enclosing explicit native button's face;
    /// an unresolved icon under `before` leaves the row to the build.
    pub within_icons: Option<RequiredIcons>,
    /// Whether this row's authored value was one whole literal, rather than an
    /// arm split from a choice (`?:` or `match`).
    pub whole: bool,
}

/// The scope lowering judges a computed row in and the file's shapes
/// (`values::check_style_value` types its computed arms in them): the
/// root's, or that of the `for` or `match` arm around the node, with the
/// names it binds pushed as lowering pushes them
/// (`Scope::push_each_of`, `push_some_of`, `push_none`). One per region
/// of a build, the shapes shared by all.
#[derive(Debug, Clone)]
pub struct Typing {
    scope: Arc<contract_types::Scope>,
    shapes: Arc<contract_types::Shapes>,
}

impl Typing {
    pub(crate) fn new(scope: contract_types::Scope, shapes: contract_types::Shapes) -> Typing {
        Typing {
            scope: Arc::new(scope),
            shapes: Arc::new(shapes),
        }
    }

    pub(super) fn constants<'a>(
        &'a self,
        fns: &'a [contract_syntax::FnDecl],
    ) -> crate::keyframes::Context<'a> {
        crate::keyframes::Context::new(fns, &self.scope, &self.shapes)
    }

    pub(super) fn scope(&self) -> &contract_types::Scope {
        &self.scope
    }

    pub(super) fn shapes(&self) -> &contract_types::Shapes {
        &self.shapes
    }

    /// This typing with its scope as `push` leaves it.
    pub(crate) fn pushed(&self, push: impl FnOnce(&mut contract_types::Scope)) -> Typing {
        let mut scope = (*self.scope).clone();
        push(&mut scope);
        Typing {
            scope: Arc::new(scope),
            shapes: self.shapes.clone(),
        }
    }
}

impl PartialEq for Typing {
    fn eq(&self, other: &Typing) -> bool {
        Arc::ptr_eq(&self.scope, &other.scope) && Arc::ptr_eq(&self.shapes, &other.shapes)
    }
}

/// What lowering judges a node's font row with: the node's `font-family`
/// and `font-style` (its own or its class's, as `fonts::font_use` reads
/// them), whether it has element children (`type_tokens::tokens_named`
/// refuses a type token varying by an axis there), and the app's declared
/// fonts.
#[derive(Debug, Clone, PartialEq)]
pub struct Fonts {
    pub(super) attrs: Vec<Attr>,
    children: bool,
    pub(super) declared: Arc<Declared>,
}

impl Fonts {
    /// The fonts of an element whose rows are `attrs` (`file`'s classes
    /// applied as lowering applies them, `crate::class::rows`) and whose
    /// children are `children`; `None` when a class is unknown, which the
    /// build refuses.
    pub(crate) fn of(
        file: &contract_syntax::File,
        attrs: &[Attr],
        children: bool,
        declared: &Arc<Declared>,
    ) -> Option<Fonts> {
        let style = |name: &str| {
            file.styles
                .iter()
                .rfind(|s| s.name == name)
                .map(|s| s.attrs.as_slice())
        };
        let class = crate::class::rows(attrs, &style).ok()?;
        let all = class.map(|(_, rows)| rows).unwrap_or_default();
        let attrs = all
            .iter()
            .chain(attrs)
            .filter(|a| matches!(a.name.as_str(), "font-family" | "font-style"))
            .cloned()
            .collect();
        Some(Fonts {
            attrs,
            children,
            declared: declared.clone(),
        })
    }
}

/// Whether `name` is a row lowering judges with its node's fonts.
pub(crate) fn font_row(name: &str) -> bool {
    matches!(name, "font" | "font-family" | "font-weight" | "font-style")
}

/// Where a literal is written: the authored row it is a literal of (one
/// row may write several, a choice's arms), where a refusal of the row is
/// said (the attribute for a plain literal, the arm's own literal for an
/// arm), and the literal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// The authored row's attribute.
    pub row: Span,
    /// Where a refusal at the row is said.
    pub at: Span,
    /// The literal.
    pub literal: Span,
    /// For a style's row, the element that applies it, numbered in the order
    /// lowering lowers elements (`scan`), where the build judges it: one row
    /// written in a style is judged, and passes or fails, per element
    /// (theme2's 02:08 Q1). 0 for a row of the element's own.
    pub element: usize,
    /// The element's number in that order, its own row's or its style's: a
    /// write's refusals are said as the build reaches them (0 for none).
    pub order: usize,
    /// Its row's place among the element's own rows, or its style's: the
    /// order the build judges an element's rows in (0 for none).
    pub index: usize,
}

impl Place {
    /// A place of one literal written plainly at `span` (a test's).
    pub fn plain(span: Span) -> Place {
        Place {
            row: span,
            at: span,
            literal: span,
            element: 0,
            order: 0,
            index: 0,
        }
    }
}

/// `attrs` as indexed [`Rows`]: each literal a row may write (every arm of a
/// `?:` or `match`, which the build checks each of, whatever the condition), as
/// a row of its own; those alike, with alike fonts, as one.
pub(crate) fn grouped(attrs: Vec<Said>) -> Rows {
    let mut out: Vec<Row> = Vec::new();
    let mut at: std::collections::HashMap<(String, bool, bool, String, usize), usize> =
        Default::default();
    let mut tx_at: std::collections::HashMap<(String, BoxTransform, bool, usize), usize> =
        Default::default();
    let mut whole: std::collections::HashMap<(String, Span, usize), Vec<usize>> =
        Default::default();
    let mut seen: std::collections::HashMap<String, usize> = Default::default();
    let mut tx_seen: std::collections::HashMap<u32, usize> = Default::default();
    let mut next_node = 1usize;
    for Said {
        attr: a,
        fonts,
        computed,
        within,
        box_transform,
        within_transforms,
        within_icons,
        element,
        order,
        index,
        authored_whole,
    } in attrs
    {
        let node = match (&fonts, &within, &within_transforms, &within_icons) {
            (None, None, None, None) => 0,
            (None, None, Some(chain), None) => *tx_seen.entry(chain.id()).or_insert_with(|| {
                let id = next_node;
                next_node += 1;
                id
            }),
            _ => {
                let around: Vec<&Vec<Attr>> = within
                    .iter()
                    .flat_map(|w| w.iter().map(|f| &f.attrs))
                    .collect();
                let tx = within_transforms.as_ref().map_or(0, TransformChain::id);
                let icons: &[String] = within_icons.as_ref().map_or(&[], |i| &i.names);
                let key = match &fonts {
                    Some(f) => format!("{:?} {} {around:?} {tx} {icons:?}", f.attrs, f.children),
                    None => format!("- {around:?} {tx} {icons:?}"),
                };
                *seen.entry(key).or_insert_with(|| {
                    let id = next_node;
                    next_node += 1;
                    id
                })
            }
        };
        if let Some(mode) = box_transform {
            let place = Place {
                row: a.span,
                at: a.span,
                literal: a.value.span(),
                element,
                order,
                index,
            };
            let is_whole = authored_whole;
            let k = (
                crate::box_transform::attr_key(&a.value),
                mode,
                is_whole,
                node,
            );
            match tx_at.get(&k) {
                Some(&i) => out[i].places.push(place),
                None => {
                    tx_at.insert(k, out.len());
                    out.push(Row {
                        attr: a,
                        places: vec![place],
                        fonts,
                        computed,
                        within,
                        box_transform: Some(mode),
                        within_transforms,
                        within_icons,
                        whole: is_whole,
                    });
                }
            }
            continue;
        }
        if computed.is_some()
            || matches!(a.name.as_str(), "font" | "font-family")
            || expanded(&a).is_some()
        {
            let place = Place {
                row: a.span,
                at: a.span,
                literal: a.value.span(),
                element,
                order,
                index,
            };
            let k = (a.name.clone(), a.value.span(), node);
            let alike = whole.entry(k).or_default();
            let same = |r: &Row| {
                r.attr.value == a.value
                    && r.whole == authored_whole
                    && r.computed.as_ref().map(|(t, _)| t) == computed.as_ref().map(|(t, _)| t)
            };
            match alike.iter().copied().find(|&i| same(&out[i])) {
                Some(i) => out[i].places.push(place),
                None => {
                    let is_whole = authored_whole;
                    alike.push(out.len());
                    out.push(Row {
                        attr: a,
                        places: vec![place],
                        fonts,
                        computed,
                        within,
                        box_transform: None,
                        within_transforms,
                        within_icons,
                        whole: is_whole,
                    });
                }
            }
            continue;
        }
        // A plain literal is refused at its attribute; an arm of a choice at
        // its own literal, as the build refuses it. Rows alike share a
        // representative only with their own kind of place.
        let plain = matches!(a.value, Expr::Str(..) | Expr::Number(..));
        let mut all = Vec::new();
        written(&a.value, &mut all);
        for value in all.into_iter().cloned() {
            let (key, literal) = match &value {
                Expr::Str(t, s) => (format!("s{t}"), *s),
                Expr::Number(n, s) => (format!("n{n}"), *s),
                _ => continue,
            };
            let place = Place {
                row: a.span,
                at: if plain { a.span } else { literal },
                literal,
                element,
                order,
                index,
            };
            let is_whole = authored_whole;
            let k = (a.name.clone(), plain, is_whole, key, node);
            match at.get(&k) {
                Some(&i) => out[i].places.push(place),
                None => {
                    at.insert(k, out.len());
                    out.push(Row {
                        attr: Attr {
                            span: place.at,
                            value,
                            ..a.clone()
                        },
                        places: vec![place],
                        fonts: fonts.clone(),
                        computed: None,
                        within: within.clone(),
                        box_transform: None,
                        within_transforms: within_transforms.clone(),
                        within_icons: within_icons.clone(),
                        whole: is_whole,
                    });
                }
            }
        }
    }
    Rows::new(out)
}

/// Whether the retention walk keeps `a`, an element's style row [`check`]
/// judges as the build does, and how. `Some(false)`: a literal value
/// (strings or numbers, or a `?:` or `match` whose arms all are; for a
/// shorthand or `flex`, `none` arms too, [`cleared`]).
/// `Some(true)`: a computed one (a name, a template with holes, or a choice
/// with such an arm beside literal ones), judged whole where its type and
/// scope are known ([`typed`]): its literal arms, and, in a number row,
/// every number token a string may name, or its string arms where the
/// design has none (stage 13 D2); through a `let` too, typed with its
/// binding (stage 14 E). A shorthand or `flex` only literal (its
/// longhands judged as the build expands them, [`expanded`]), and `font`,
/// whose type tokens are judged whole ([`font_row`]); not a transition's
/// or an animation's, whose motion
/// tokens the loader writes in before this map is read.
pub(crate) fn kept(a: &Attr, box_transform: bool) -> Option<bool> {
    if box_transform {
        return crate::box_transform::is_literal(&a.value).then_some(false);
    }
    let mut leaves = Vec::new();
    match written(&a.value, &mut leaves) {
        true => (style_row(a) || expanded(a).is_some()).then_some(false),
        // A shorthand's or `flex`'s choice may clear with `none` in an arm,
        // which lowering expands too (Grok's round 3).
        false if expanded(a).is_some() && cleared(&a.value) => Some(false),
        false => style_row(a).then_some(true),
    }
}

/// A written value's type as `expr::compile` gives it: a number, a string,
/// a choice's arms unified (a choice of both not known, as there).
fn literal_ty(e: &Expr) -> contract_types::Ty {
    use contract_types::Ty;
    let either = |a: &Expr, b: &Expr| literal_ty(a).unify(&literal_ty(b)).unwrap_or(Ty::Unknown);
    match e {
        Expr::Number(..) => Ty::Number,
        Expr::Str(..) => Ty::String,
        Expr::Ternary(_, a, b, _) => either(a, b),
        Expr::Match { some, none, .. } => either(some, none),
        Expr::Let { body, .. } => literal_ty(body),
        Expr::None(_) => Ty::Option(Box::new(Ty::Unknown)),
        _ => Ty::Unknown,
    }
}

/// Whether `v` is literals and `none`, through `?:` and `match`.
fn cleared(v: &Expr) -> bool {
    match v {
        Expr::Str(..) | Expr::Number(..) | Expr::None(..) => true,
        Expr::Ternary(_, yes, no, _) => cleared(yes) && cleared(no),
        Expr::Match { some, none, .. } => cleared(some) && cleared(none),
        _ => false,
    }
}

/// Longhand `index` of shorthand or `flex` row `a`, by the build's own
/// expansion (`bind_shorthand`'s `component`, the Flex arm's).
pub(super) fn component_of(a: &Attr, index: usize) -> Result<Expr, LowerError> {
    component_of_checked(a, index, false)
}

fn component_of_checked(a: &Attr, index: usize, whole: bool) -> Result<Expr, LowerError> {
    match crate::tags::attr_valued(&a.name, &a.value) {
        Some(crate::tags::AttrTarget::Flex) => crate::values::flex_component(&a.value, index),
        _ => crate::shorthands::component_checked(&a.value, &a.name, index, &|_, _| whole),
    }
}

/// A shorthand or `flex` row's longhands, as lowering expands it before
/// judging each (`bind_shorthand`, `values::flex_component`): `None` for
/// any other row, and for a transition's or an animation's.
pub(super) fn expanded(a: &Attr) -> Option<Vec<exact_kernel::StyleId>> {
    let n = a.name.as_str();
    // A `font` is a type token's or a text style, never a design's longhands
    // (`type_font`; `shorthands::font` names only text styles).
    if n.contains("transition") || n.contains("animation") || n == "font" {
        return None;
    }
    use exact_kernel::StyleId::{FlexBasis, FlexGrow, FlexShrink};
    match crate::tags::attr_valued(n, &a.value) {
        Some(crate::tags::AttrTarget::Shorthand) => Some(crate::shorthands::rows(n).to_vec()),
        Some(crate::tags::AttrTarget::Flex) => Some(vec![FlexGrow, FlexShrink, FlexBasis]),
        _ => None,
    }
}

/// Each longhand of shorthand or `flex` row `a` judged as lowering judges
/// it: expanded by the build's own function, typed as `expr::compile`
/// types it ([`literal_ty`]), then
/// `values::check_style_value` on the one row, in row order, the first
/// refusal the row's.
fn judge_expanded(
    a: &Attr,
    rows: &[exact_kernel::StyleId],
    uses: &[crate::FontUse],
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
    whole: bool,
) -> Result<bool, LowerError> {
    let authored_map = super::authored_literals_in(&a.value);
    let mut errs = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let value = component_of_checked(a, index, whole)?;
        let component = Attr { value, ..a.clone() };
        let ty = literal_ty(&component.value);
        crate::values::check_style_all(
            &component,
            &[*row],
            &ty,
            uses,
            scope,
            shapes,
            Some(&authored_map),
            &|_, _| whole,
            &mut errs,
        );
    }
    if let Some(e) = super::reconcile_split_errors(a, errs).into_iter().next() {
        return Err(e);
    }
    Ok(true)
}

/// `v`'s type as lowering's `expr::compile` gives it, for the values it
/// types by their form alone in `typing`'s scope (a string, a template, a
/// name, a field of a record, a `?:` of those, a number, and a `let` whose
/// value is one, its body typed with the name pushed as lowering pushes it,
/// `Scope::push_let`); `None` for any other (a call, a `match`, a `let`
/// inside another form).
pub(crate) fn typed(v: &Expr, typing: &Typing) -> Option<contract_types::Ty> {
    use contract_types::Ref;
    if let Expr::Let {
        name, value, body, ..
    } = v
    {
        // (The local's index is the compiler's own; no type reads it.)
        let ty = typed(value, typing)?;
        return typed(body, &typing.pushed(|s| s.push_let(name, 0, ty)));
    }
    let scope = &*typing.scope;
    // Every name it reads, a condition's and a hole's too, one `compile`
    // loads (a state, a derive, a resource or a mutation, or a name a
    // `for`, a `match` or a `let` around it binds): a root prop or an action
    // as a value is lowering's refusal of its own (Grok's D2 round 2).
    let mut loads = true;
    v.walk().for_each(|e| {
        if let Expr::Ident(name, _) = e {
            loads &= matches!(
                scope.lookup(name),
                Some((
                    Ref::Slot(_)
                        | Ref::Derive(_)
                        | Ref::Resource(_)
                        | Ref::Mutation(_)
                        | Ref::Item(_)
                        | Ref::Index(_)
                        | Ref::Bound(_)
                        | Ref::Local(_),
                    _
                ))
            );
        }
    });
    if !loads {
        return None;
    }
    shape(v, scope, &typing.shapes)
}

/// [`typed`]'s type of `v` by its form, its names loaded.
fn shape(
    v: &Expr,
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
) -> Option<contract_types::Ty> {
    use contract_types::Ty;
    match v {
        Expr::Str(..) | Expr::Template(..) => Some(Ty::String),
        Expr::Number(..) => Some(Ty::Number),
        Expr::Ident(name, _) => scope.lookup(name).map(|(_, t)| t.clone()),
        // A record's field, as `expr::compile` types `Expr::Member`.
        Expr::Member(obj, field, _) => {
            let obj = shape(obj, scope, shapes)?;
            shapes.member(&obj, field).map(|(_, t)| t.clone())
        }
        Expr::Ternary(_, yes, no, _) => {
            let (yes, no) = (shape(yes, scope, shapes)?, shape(no, scope, shapes)?);
            Some(yes.unify(&no).unwrap_or(Ty::Unknown))
        }
        _ => None,
    }
}

/// [`kept`]'s rows, whatever the value.
fn style_row(a: &Attr) -> bool {
    let n = a.name.as_str();
    !(n.contains("transition")
        || n.contains("animation")
        || crate::states::row_name(n) != n
        || crate::tags::rows(a).is_empty()
        || (n != "font"
            && matches!(
                crate::tags::attr_valued(n, &a.value),
                Some(crate::tags::AttrTarget::Shorthand | crate::tags::AttrTarget::Flex)
            )))
}

/// Each literal `v` writes as written, into `out`: a string or number, or
/// each arm of a `?:` or `match`, when every arm is one; never a `let`
/// (the build judges its bound literal through the binding, as the row:
/// QUEUE's) nor a name a derive binds (checked where it is bound). Whether
/// `v` is so written: a choice with a computed arm is not, and is judged
/// whole as a computed row ([`kept`]); a shorthand's or `flex`'s literal
/// choice is judged whole by its expansion instead ([`judge_expanded`]).
fn written<'e>(v: &'e Expr, out: &mut Vec<&'e Expr>) -> bool {
    match v {
        Expr::Str(..) | Expr::Number(..) => {
            out.push(v);
            true
        }
        Expr::Ternary(_, yes, no, _) => written(yes, out) && written(no, out),
        Expr::Match { some, none, .. } => written(some, out) && written(none, out),
        _ => false,
    }
}

/// A row the retention build's walk keeps ([`scan::Read::of`]): the row,
/// a font row's node's fonts, and a computed row's type ([`Row`]'s).
#[derive(Clone)]
pub(crate) struct Said {
    pub attr: Attr,
    pub fonts: Option<Fonts>,
    pub computed: Option<(contract_types::Ty, Typing)>,
    pub within: Option<Arc<Vec<Fonts>>>,
    pub box_transform: Option<BoxTransform>,
    pub within_transforms: Option<TransformChain>,
    pub within_icons: Option<RequiredIcons>,
    /// The element applying a style's row (`Place::element`), 0 for its own.
    pub element: usize,
    /// The element's number in lowering's order (`Place::order`).
    pub order: usize,
    /// Its row's place among the element's rows (`Place::index`).
    pub index: usize,
    /// Whether this attribute is an unmodified authored whole string literal
    /// (not synthesized by `box_transform::lower` or a `:state` part).
    pub authored_whole: bool,
}

/// Leave `rows` for [`rows`] (the design server's build reads it).
pub(crate) fn note(rows: Vec<Said>) {
    ROWS.with(|r| *r.borrow_mut() = grouped(rows));
}

pub(crate) fn note_grouped(rows: Rows) {
    ROWS.with(|r| *r.borrow_mut() = rows);
}

/// The literal rows the last build on this thread names, taken: the map
/// the design server checks a write's rows from.
pub fn rows() -> Rows {
    ROWS.with(|r| std::mem::take(&mut *r.borrow_mut()))
}

/// A row a write breaks: the row, and the compiler's refusal of it.
#[derive(Debug, Clone)]
pub struct Broken {
    /// The row, as written.
    pub row: Attr,
    /// The compiler's refusal, its words unchanged.
    pub error: LowerError,
}

/// Each of `rows` that names a token `touched` names or reaches, through
/// any chain of references in `after` (a write to `space.md` reaches
/// `padding="cards.pad"` with `cards.pad = space.md`), passing under
/// `before` and failing under `after`, each the laid design (packages
/// joined, params laid, as the build lays them). `exprs` are the app's
/// synthetic tokens, `params` its params as tokens (a refusal names one in
/// full). `before` is folded only when a row fails after.
pub fn check(
    rows: &(impl RowSet + ?Sized),
    touched: &[&str],
    after: &forma::Design,
    folded: &forma::Folding,
    before: impl FnOnce() -> Option<forma::Design>,
    exprs: &[(String, bool)],
    params: &[crate::params::ParamToken],
) -> Vec<Broken> {
    let (reached, _) = rows.reached_rows(&reach(touched, folded));
    if reached.is_empty() {
        return Vec::new();
    }
    let Some(failing) = judged(after, Some(folded), &reached, exprs, params, false) else {
        return Vec::new();
    };
    let failing: Vec<(&Row, LowerError, bool)> = reached
        .into_iter()
        .zip(failing)
        .filter_map(|(a, r)| r.err().map(|(e, pre)| (a, e, pre)))
        .collect();
    if failing.is_empty() {
        return Vec::new();
    }
    // Only the authored rows that passed before are the write's: every
    // literal of the row judged under `before`, not the failing one alone
    // (theme2's Q1, a row's own).
    let Some(before) = before() else {
        return Vec::new();
    };
    // A place is its authored row and element instance (theme2's 02:08 Q1):
    // passes before, fails after, per expanded element so one component
    // instance under a failing transform never hides an independent sibling.
    let key = |p: &Place| (p.row, p.element, p.order);
    let authored: std::collections::HashSet<(Span, usize, usize)> = failing
        .iter()
        .flat_map(|(r, _, _)| r.places.iter().map(key))
        .collect();
    let theirs: Vec<&Row> = rows.rows_at_places(&authored);
    let Some(was) = judged(&before, None, &theirs, exprs, params, true) else {
        return Vec::new();
    };
    let failed_before: std::collections::HashSet<(Span, usize, usize)> = theirs
        .iter()
        .zip(&was)
        // Failing, or not judged here (a `font` naming no type token, the
        // build's to judge another way): not known to have passed.
        .filter(|(_, w)| !matches!(w, Ok(true)))
        .flat_map(|(r, _)| r.places.iter().map(key))
        .collect();
    in_order(failing, |p| failed_before.contains(&key(p)))
}

/// The build's first refusal of a row `touched` reaches, when a whole build
/// under the design before the write passed: every row reached, judged
/// under `after`, the first failing in the build's order. `None` when the
/// check cannot say it: a reached row it does not judge, a font file read
/// since changed, or a design that does not fold.
pub fn first_failing(
    rows: &(impl RowSet + ?Sized),
    touched: &[&str],
    after: &forma::Design,
    folded: &forma::Folding,
    exprs: &[(String, bool)],
    params: &[crate::params::ParamToken],
) -> Option<Broken> {
    let (reached, stale) = rows.reached_rows(&reach(touched, folded));
    if stale {
        return None;
    }
    let verdicts = judged(after, Some(folded), &reached, exprs, params, false)?;
    if verdicts.iter().any(|v| matches!(v, Ok(false))) {
        return None;
    }
    let failing = reached
        .into_iter()
        .zip(verdicts)
        .filter_map(|(a, r)| r.err().map(|(e, pre)| (a, e, pre)))
        .collect();
    in_order(failing, |_| false).into_iter().next()
}

/// Every name that is touched or reaches one: back from the touched names
/// over who names whom, once.
pub(crate) fn reach(
    touched: &[&str],
    folded: &forma::Folding,
) -> std::collections::HashSet<String> {
    let mut named_by: std::collections::HashMap<&str, Vec<&str>> = Default::default();
    for t in &folded.tokens {
        for r in t.names.iter().chain(&t.bases) {
            named_by.entry(r.as_str()).or_default().push(&t.name);
        }
    }
    let mut hit: std::collections::HashSet<String> =
        touched.iter().map(|t| t.to_string()).collect();
    let mut todo: Vec<&str> = touched.to_vec();
    while let Some(n) = todo.pop() {
        for &by in named_by.get(n).map_or(&[][..], Vec::as_slice) {
            if hit.insert(by.to_string()) {
                todo.push(by);
            }
        }
    }
    hit
}

/// Each place of each failing row not `skipped`, as the build reaches it.
fn in_order(
    failing: Vec<(&Row, LowerError, bool)>,
    skipped: impl Fn(&Place) -> bool,
) -> Vec<Broken> {
    // Each place the row is written whose authored row passed, refused
    // there: where the representative's refusal was, moved alike. A style's
    // row newly failing at several elements is one refusal, the build's
    // (theme2's 02:08 condition 2): at the row, said once.
    // Said as the build reaches them: by element, pre-row `box_transform::lower`
    // refusals (0) before style rows (1) before own rows (2), each in order.
    let mut out: Vec<(Reached, Broken)> = Vec::new();
    let mut style: BTreeMap<(u32, u32, u32, u32), (Reached, Broken)> = BTreeMap::new();
    for (row, error, pre_row) in failing {
        let first = row.places[0];
        for p in row.places.iter().filter(|p| !skipped(p)) {
            let at = if error.span == first.literal {
                p.literal
            } else if error.span == first.at {
                p.at
            } else {
                error.span
            };
            let broken = Broken {
                row: Attr {
                    span: p.row,
                    ..row.attr.clone()
                },
                error: LowerError {
                    span: at,
                    ..error.clone()
                },
            };
            // A style's row, refused once: for the first element applying
            // it that the build lowers, in that one's words.
            if p.element != 0 {
                let k = (p.row.source_id, p.row.line, p.row.col, p.row.end_col);
                let at = (p.element, if pre_row { 0 } else { 1 }, p.index);
                if style.get(&k).is_none_or(|(e, _)| at < *e) {
                    style.insert(k, (at, broken));
                }
                continue;
            }
            out.push(((p.order, if pre_row { 0 } else { 2 }, p.index), broken));
        }
    }
    out.extend(style.into_values());
    // By element, its style rows then its own, each in the order written
    // (an expansion's literal may sit anywhere: the row's place decides).
    out.sort_by_key(|(at, b)| {
        (
            *at,
            b.error.span.source_id,
            b.error.span.line,
            b.error.span.col,
        )
    });
    out.into_iter().map(|(_, b)| b).collect()
}

/// Where the build reaches a refusal: its element in lowering's order, a
/// style row (0) before an own row (1), the row's place among them.
type Reached = (usize, u8, usize);

/// Whether `r` is a computed row in a row every number token suits, which
/// lowering judges against the design's number tokens, whichever a write
/// touches: a string against each (`theme::measure_row`), its string arms
/// where there is none (`values::style_value`'s `number_tokens`). Every
/// write reaches it, one removing or retyping the last number token too.
pub(super) fn reads_numbers(r: &Row) -> bool {
    r.computed.is_some()
        && crate::tags::rows(&r.attr).iter().all(|id| {
            exact_kernel::style::theme::admits(exact_kernel::style::theme::Kind::Number, *id)
        })
}

/// The design server's [`Sink`]: its refusals are the fold's, not the
/// write's, and it keeps no plan.
struct Quiet;

impl Refusals for Quiet {
    fn push(&mut self, _: LowerError) {}
    fn span(&self, _: &Origin, _: u32, _: u32) -> Span {
        Span::default()
    }
}

impl Sink for Quiet {
    fn said(&self, _: Span, _: &str) -> bool {
        false
    }
    fn plan(&mut self, _: &[ThemeEntry], _: &forma::Folding) {}
    fn stacks(&mut self, entries: &[ThemeEntry]) -> Vec<String> {
        entries.iter().map(|e| e.value.clone()).collect()
    }
}

/// Resolve only the icons listed in `rows`'s `within_icons`, never reading
/// SVGs for unrelated icons in `icons`.
fn resolve_referenced_icons<'a>(
    rows: &[&Row],
    icons: &'a [forma::Icon],
    mut resolves: impl FnMut(&'a forma::Icon, &Declared) -> bool,
) -> std::collections::HashSet<&'a str> {
    let mut needed: std::collections::HashSet<&str> = Default::default();
    let mut declared = None;
    for r in rows {
        if let Some(req) = &r.within_icons {
            declared.get_or_insert(&req.declared);
            needed.extend(req.names.iter().map(String::as_str));
        }
    }
    let Some(declared) = declared.filter(|_| !needed.is_empty()) else {
        return Default::default();
    };
    icons
        .iter()
        .filter(|icon| needed.contains(icon.name.as_str()) && resolves(icon, declared))
        .map(|i| i.name.as_str())
        .collect()
}

/// Each of `rows` judged as the compiler judges it, `design` bound as the
/// compiler binds it (`folded`, its fold, when the caller has it); `None`
/// when the design doesn't fold (no row is the write's then: the build
/// says the design). `Ok(true)` a row that passes, `Ok(false)` one not
/// judged here ([`judge`]).
fn judged(
    design: &forma::Design,
    folded: Option<&forma::Folding>,
    rows: &[&Row],
    exprs: &[(String, bool)],
    params: &[crate::params::ParamToken],
    check_transforms: bool,
) -> Option<Vec<Result<bool, (LowerError, bool)>>> {
    let original = design;
    let mut design = design.clone();
    let origin = Origin::Inline(Vec::new());
    let profiled = profiles(&mut Quiet, &mut design, &origin);
    let mut synthetic: Vec<scan::Synthetic> = exprs
        .iter()
        .map(|(expr, strict)| scan::Synthetic {
            expr: expr.clone(),
            span: Span::default(),
            strict: *strict,
        })
        .collect();
    // The design's own fold where nothing joins it (no synthetic token, no
    // profile colour), as the compiler's would be.
    let refolded;
    let folding = match folded {
        Some(f) if synthetic.is_empty() && profiled.is_empty() => f,
        _ => {
            refolded = fold(&design, &mut synthetic, &mut |_, _| {})?;
            &refolded
        }
    };
    let names: Vec<String> = synthetic.iter().map(|s| s.expr.clone()).collect();
    // The server thread's tables as they were, put back however this ends.
    let _kept = Kept::take();
    let mut declared: std::collections::HashSet<String> =
        params.iter().map(|p| p.token.clone()).collect();
    super::whole::note_design_names(&mut declared, original);
    let var_declared = declared.clone();
    super::whole::set_known(super::whole::KnownTokens {
        state: super::whole::DesignState::Present,
        declared: Some(declared),
        unparsed_package_namespaces: Default::default(),
        library_namespaces: Default::default(),
    });
    super::set_shown(params.to_vec());
    super::PARAMS.with(|p| *p.borrow_mut() = params.to_vec());
    let (_, _scope) = bind(&mut Quiet, folding, &names, &profiled, &origin);
    let shapes = contract_types::Shapes::default();
    let scope = contract_types::Scope::default();
    let mut tx_cache = std::collections::HashMap::new();
    let resolved_icons: std::collections::HashSet<&str> = if check_transforms {
        let mut shipped = None;
        resolve_referenced_icons(rows, &folding.icons, |icon, declared| {
            let root = declared.asset_root.as_deref();
            let targets = shipped.get_or_insert_with(|| crate::icons::app_targets(root));
            let home = crate::icons::Home::of(icon, root, &declared.package_designs, params);
            crate::icons::resolves(icon, home, targets)
        })
    } else {
        Default::default()
    };
    let out = rows
        .iter()
        .map(|r| {
            judge(
                r,
                &scope,
                &shapes,
                check_transforms,
                &resolved_icons,
                &var_declared,
                &mut tx_cache,
            )
            .map_err(|(e, pre)| (super::shown_errors(vec![e]).remove(0), pre))
        })
        .collect();
    Some(out)
}

/// One row judged as lowering judges it, under the design bound: a type
/// or family token's row by `type_tokens::tokens_named`, as `type_font`
/// and `family_token` judge it (a value naming none is the shorthand's or
/// a literal family's, left to the build); any other by
/// `values::check_style_value`, with the node's fonts as
/// `fonts::font_use` reads them, and a computed row's type as the walk
/// knew it. `Ok(false)` when it isn't judged here.
fn judge(
    r: &Row,
    scope: &contract_types::Scope,
    shapes: &contract_types::Shapes,
    check_transforms: bool,
    resolved_icons: &std::collections::HashSet<&str>,
    var_declared: &std::collections::HashSet<String>,
    tx_cache: &mut std::collections::HashMap<usize, bool>,
) -> Result<bool, (LowerError, bool)> {
    let rewritten = super::row_index::rewrite_attr(&r.attr, var_declared);
    let (a, fonts) = (rewritten.as_ref(), r.fonts.as_ref());
    // A `font-family` lowering can't read stops its element before any
    // row, and every element inside it.
    let unread = |f: &Fonts| crate::fonts::font_use(&f.declared.fonts, &f.attrs).is_err();
    if r.within.iter().flat_map(|w| w.iter()).any(unread) {
        return Ok(false);
    }
    if check_transforms
        && r.within_icons.as_ref().is_some_and(|icons| {
            icons
                .names
                .iter()
                .any(|name| !resolved_icons.contains(name.as_str()))
        })
    {
        return Ok(false);
    }
    // `nodes.rs` records a failing box `transform` and continues lowering
    // sibling and child rows: only treat a failing ancestor/sibling transform
    // as pre-existing failure under `before`, never suppressing `after`.
    if check_transforms
        && r.within_transforms.as_ref().is_some_and(|c| {
            !crate::box_transform::chain_ok(c, scope, shapes, literal_ty, tx_cache)
        })
    {
        return Ok(false);
    }
    // A family list lowering refuses stops the element before any font
    // check (`nodes.rs`'s `font_use(expanded)?`): not judged here.
    let uses = match fonts.map(|f| crate::fonts::font_use(&f.declared.fonts, &f.attrs)) {
        Some(Err(_)) => return Ok(false),
        Some(Ok(uses)) => uses,
        None => Vec::new(),
    };
    if let Some(mode) = r.box_transform {
        return crate::box_transform::judge(a, mode, &uses, scope, shapes, literal_ty);
    }
    let kind = match a.name.as_str() {
        "font" => Some((forma::Kind::Type, &uses[..])),
        "font-family" => Some((forma::Kind::Family, &[][..])),
        _ => None,
    };
    if let (Some((kind, uses)), Some(f)) = (kind, fonts) {
        return crate::type_tokens::tokens_named(a, kind, uses, &f.declared.fonts, f.children)
            .map(|named| named.is_some())
            .map_err(|e| (e, false));
    }
    if let Some(rows) = expanded(a).filter(|_| r.computed.is_none()) {
        return judge_expanded(a, &rows, &uses, scope, shapes, r.whole).map_err(|e| (e, false));
    }
    let rows = crate::tags::rows(a);
    let mut leaves = Vec::new();
    super::leaves(&a.value, &mut Vec::new(), &mut leaves);
    let (ty, scope, shapes) = match (
        &r.computed,
        leaves.iter().all(|e| matches!(e, Expr::Number(..))),
    ) {
        (Some((ty, typing)), _) => (ty.clone(), &*typing.scope, &*typing.shapes),
        (None, true) => (contract_types::Ty::Number, scope, shapes),
        (None, false) => (contract_types::Ty::String, scope, shapes),
    };
    let checked = if r.whole {
        crate::values::check_whole_style_value(a, &rows, &ty, &uses, scope, shapes, || true)
    } else {
        crate::values::check_style_value(a, &rows, &ty, &uses, scope, shapes)
    };
    checked.map(|()| true).map_err(|e| (e, false))
}

/// The tables [`bind`] and the params set, as they were before a check,
/// put back when it ends: the design server's thread keeps no check's.
pub(super) struct Kept {
    shown: super::ShownParams,
    params: Vec<crate::params::ParamToken>,
    measures: Vec<(String, forma::Kind, Vec<String>)>,
    motion: Vec<(String, String)>,
    axes: Vec<(String, Vec<String>)>,
    roles: Vec<(String, Span)>,
    declared: Vec<String>,
    known: super::whole::KnownTokens,
}

impl Kept {
    pub(super) fn take() -> Kept {
        Kept {
            shown: super::take_shown(),
            params: super::PARAMS.with(|c| std::mem::take(&mut *c.borrow_mut())),
            measures: super::MEASURES.with(|c| std::mem::take(&mut *c.borrow_mut())),
            motion: super::MOTION.with(|c| std::mem::take(&mut *c.borrow_mut())),
            axes: super::AXES.with(|c| std::mem::take(&mut *c.borrow_mut())),
            roles: super::ROLES.with(|c| std::mem::take(&mut *c.borrow_mut())),
            declared: crate::scale::declared(),
            known: super::whole::take_known(),
        }
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        super::restore_shown(std::mem::take(&mut self.shown));
        super::PARAMS.with(|c| *c.borrow_mut() = std::mem::take(&mut self.params));
        super::MEASURES.with(|c| *c.borrow_mut() = std::mem::take(&mut self.measures));
        super::MOTION.with(|c| *c.borrow_mut() = std::mem::take(&mut self.motion));
        super::AXES.with(|c| *c.borrow_mut() = std::mem::take(&mut self.axes));
        super::ROLES.with(|c| *c.borrow_mut() = std::mem::take(&mut self.roles));
        crate::scale::declare(std::mem::take(&mut self.declared));
        super::whole::set_known(std::mem::take(&mut self.known));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_row(name: &str, value: &str, whole: bool) -> Row {
        Row {
            attr: Attr {
                name: name.into(),
                value: Expr::Str(value.into(), Span::default()),
                span: Span::default(),
                written: true,
            },
            places: vec![Place::plain(Span::default())],
            fonts: None,
            computed: None,
            within: None,
            box_transform: None,
            within_transforms: None,
            within_icons: None,
            whole,
        }
    }

    /// A check leaves the thread's tables as they were (Astra's round 1):
    /// the design server's later builds read none of its binding.
    #[test]
    fn a_check_puts_the_threads_tables_back() {
        let sentinel = vec![(
            "kept".to_string(),
            forma::Kind::Length,
            vec!["1px".to_string()],
        )];
        super::super::MEASURES.with(|m| *m.borrow_mut() = sentinel.clone());
        super::super::ROLES.with(|r| *r.borrow_mut() = vec![("label".into(), Span::default())]);
        super::super::whole::set_known(super::super::whole::KnownTokens::default());
        crate::scale::declare(vec!["kept".into()]);
        let design = forma::parse("forma t\n\ntheme\n  gap = 10px\n").unwrap();
        let folded = forma::check_design(design.clone(), &super::super::vocab()).unwrap();
        let broken = check(
            &[plain_row("padding", "gap", true)],
            &["gap"],
            &design,
            &folded,
            || None,
            &[],
            &[],
        );
        assert!(broken.is_empty());
        assert_eq!(
            super::super::MEASURES.with(|m| m.borrow().clone()),
            sentinel
        );
        assert_eq!(super::super::ROLES.with(|r| r.borrow().len()), 1);
        assert!(super::super::whole::with_known(|k| {
            k.state == super::super::whole::DesignState::NotLoaded && k.declared.is_none()
        }));
        assert_eq!(crate::scale::declared(), vec!["kept".to_string()]);
        // Removing a dotted length token refuses an authored row as `forma-unknown-token`,
        // while a non-authored row stays `lower-attr-value` as `contract build` reports it.
        let before = forma::parse("forma t\n\ntheme\n  space.row = 10px\n").unwrap();
        let after = forma::parse("forma t\n\ntheme\n  ink = #111111\n").unwrap();
        let after_folded = forma::check_design(after.clone(), &super::super::vocab()).unwrap();
        let removed = check(
            &[plain_row("width", "space.row", true)],
            &["space.row"],
            &after,
            &after_folded,
            || Some(before.clone()),
            &[],
            &[],
        );
        assert_eq!(removed.len(), 1);
        assert_eq!(removed[0].error.id, "forma-unknown-token");
        assert!(
            removed[0]
                .error
                .message
                .contains("`space.row` is no token of this app's design"),
            "{}",
            removed[0].error.message
        );
        let removed_arm = check(
            &[plain_row("width", "space.row", false)],
            &["space.row"],
            &after,
            &after_folded,
            || Some(before.clone()),
            &[],
            &[],
        );
        assert_eq!(removed_arm.len(), 1);
        assert_eq!(removed_arm[0].error.id, "lower-attr-value");
    }

    /// A style's row is keyed by the element applying it too (theme2's
    /// 02:08 Q1): one already failing where one element applies it doesn't
    /// hide it newly broken where another does; and broken at several, it
    /// is one refusal (condition 2). (Here the two elements' rows differ in
    /// their literal; in an app, in what lowering judges them with, their
    /// fonts.)
    #[test]
    fn a_style_row_is_judged_per_element_and_refused_once() {
        let row = Span {
            line: 2,
            col: 3,
            end_col: 9,
            source_id: 0,
        };
        let at = |element: u32, value: &str| Row {
            attr: Attr {
                name: "padding".into(),
                value: Expr::Str(value.into(), row),
                span: row,
                written: true,
            },
            places: vec![Place {
                element: element as usize,
                ..Place::plain(row)
            }],
            fonts: None,
            computed: None,
            within: None,
            box_transform: None,
            within_transforms: None,
            within_icons: None,
            whole: true,
        };
        let design = |gap: &str| {
            forma::parse(&format!(
                "forma t\n\ntheme\n  gap = {gap}\n  wide = {gap}\n  bad = #222222\n"
            ))
            .unwrap()
        };
        let after = design("#333333");
        let folded = forma::check_design(after.clone(), &super::super::vocab()).unwrap();
        // `bad` fails before and after at one element; `gap` passes before at
        // the other and fails after: refused, by its element's key.
        let rows = [at(6, "bad"), at(8, "gap")];
        let broken = check(
            &rows,
            &["gap"],
            &after,
            &folded,
            || Some(design("8px")),
            &[],
            &[],
        );
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert!(broken[0].error.message.contains("\"gap\""), "{broken:?}");
        // Newly broken at two elements, in other words at each: one refusal,
        // at the row, the first element's (the one the build lowers first).
        let rows = [at(8, "wide"), at(6, "gap")];
        let broken = check(
            &rows,
            &["gap", "wide"],
            &after,
            &folded,
            || Some(design("8px")),
            &[],
            &[],
        );
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert_eq!(broken[0].row.span, row);
        assert!(broken[0].error.message.contains("\"gap\""), "{broken:?}");
    }

    /// A written shorthand's longhand is typed as `expr::compile` types it:
    /// a nested choice of a number and strings is a string, its arms unified
    /// (Astra's round 2), a choice of a number and a string not known.
    #[test]
    fn a_written_values_type_is_the_compilers() {
        use contract_types::Ty;
        let s = |t: &str| Expr::Str(t.into(), Span::default());
        let n = |v: f64| Expr::Number(v, Span::default());
        let c = |a: Expr, b: Expr| {
            Expr::Ternary(Box::new(s("c")), Box::new(a), Box::new(b), Span::default())
        };
        assert_eq!(literal_ty(&n(1.0)), Ty::Number);
        assert_eq!(literal_ty(&c(s("8px"), s("auto"))), Ty::String);
        assert_eq!(literal_ty(&c(c(n(8.0), s("auto")), s("auto"))), Ty::String);
        assert_eq!(literal_ty(&c(n(1.0), s("auto"))), Ty::Unknown);
    }

    /// A font file the build read that has changed since leaves the font
    /// rows to the build (Astra's D1 round 2): `body` made `700` over a
    /// family whose faces the build read as 400 alone is refused while the
    /// file is as it was, and not once it changes (it may be variable now).
    #[test]
    fn a_changed_font_file_leaves_font_rows_to_the_build() {
        let file = std::env::temp_dir().join(format!("exact-rows-font-{}", std::process::id()));
        let _cleanup = crate::TestPath(file.clone());
        std::fs::write(&file, b"static").unwrap();
        let m = std::fs::metadata(&file).unwrap();
        let fonts = [(
            "F".to_string(),
            crate::DeclaredFont {
                stack: exact_plan::StacksId(0),
                faces: vec![(400, false)],
            },
        )];
        let declared = Arc::new(Declared::new(
            fonts.into_iter().collect(),
            vec![(
                file.clone(),
                file.canonicalize().unwrap(),
                m.len(),
                m.modified().ok(),
            )],
        ));
        let parse = |t: &str| forma::parse(t).unwrap();
        let before = "forma t\n\ntheme\n  body = 400 1rem \"F\"\n";
        let after = parse("forma t\n\ntheme\n  body = 700 1rem \"F\"\n");
        let folded = forma::check_design(after.clone(), &super::super::vocab()).unwrap();
        let row = Row {
            fonts: Some(Fonts {
                attrs: Vec::new(),
                children: false,
                declared,
            }),
            ..plain_row("font", "body", true)
        };
        let rows = [row];
        let check = || {
            check(
                &rows,
                &["body"],
                &after,
                &folded,
                || Some(parse(before)),
                &[],
                &[],
            )
        };
        let broken = check();
        assert_eq!(broken.len(), 1, "{broken:?}");
        assert_eq!(broken[0].error.id, "lower-font-face");
        std::fs::write(&file, b"variable now").unwrap();
        assert!(check().is_empty());
        let _ = std::fs::remove_file(&file);
    }

    /// A font path the app names that a link resolves: retargeted to another
    /// file, the old one untouched, the font rows are the build's too
    /// (Astra's D1 round 3).
    #[cfg(unix)]
    #[test]
    fn a_retargeted_font_link_leaves_font_rows_to_the_build() {
        let dir = std::env::temp_dir().join(format!("exact-rows-link-{}", std::process::id()));
        let _cleanup = crate::TestPath(dir.clone());
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (old, new, link) = (
            dir.join("static.ttf"),
            dir.join("variable.ttf"),
            dir.join("face.ttf"),
        );
        std::fs::write(&old, b"static").unwrap();
        std::fs::write(&new, b"variable").unwrap();
        std::os::unix::fs::symlink(&old, &link).unwrap();
        let m = std::fs::metadata(&old).unwrap();
        let declared = Declared::new(
            Default::default(),
            vec![(
                link.clone(),
                link.canonicalize().unwrap(),
                m.len(),
                m.modified().ok(),
            )],
        );
        assert!(!declared.stale());
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&new, &link).unwrap();
        assert!(declared.stale());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A `font` row naming no type token isn't judged here, so it never
    /// counts as having passed (Astra's D1 round 1): `font="choice"` with
    /// `choice = 1` (a shorthand the build refuses another way), whose
    /// token a write makes a family, is not the write's to refuse.
    #[test]
    fn a_font_row_not_judged_here_never_passed() {
        let parse = |t: &str| forma::parse(t).unwrap();
        let before = "forma t\n\ntheme\n  choice = 1\n";
        let after = parse("forma t\n\ntheme\n  choice: family = Georgia\n");
        let folded = forma::check_design(after.clone(), &super::super::vocab()).unwrap();
        let row = Row {
            fonts: Some(Fonts {
                attrs: Vec::new(),
                children: false,
                declared: Default::default(),
            }),
            ..plain_row("font", "choice", true)
        };
        let broken = check(
            &[row],
            &["choice"],
            &after,
            &folded,
            || Some(parse(before)),
            &[],
            &[],
        );
        assert!(broken.is_empty(), "{broken:?}");
    }

    /// Only icons listed in `within_icons` are resolved; unrelated icons in
    /// `folding.icons` are never touched.
    #[test]
    fn resolve_referenced_icons_ignores_unrelated_icons() {
        let design = forma::parse(
            "forma t\n\nicons\n  icon.go = icon(sf \"star\")\n  icon.bad_a = icon(svg \"absent-a.svg\")\n  icon.bad_b = icon(svg \"absent-b.svg\")\n",
        )
        .unwrap();
        let folded = forma::check_design(design, &super::super::vocab()).unwrap();
        let declared = Arc::new(Declared::default());
        let row = Row {
            within_icons: Some(RequiredIcons::new(vec!["icon.go".into()], &declared)),
            ..plain_row("transform", "translate(space.row)", true)
        };
        let mut visited = Vec::new();
        let ok = resolve_referenced_icons(&[&row], &folded.icons, |icon, _| {
            visited.push(icon.name.clone());
            icon.svg.is_none()
        });
        assert_eq!(visited, vec!["icon.go"]);
        assert!(ok.contains("icon.go"));
    }
}
