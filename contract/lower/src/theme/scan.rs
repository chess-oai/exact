//! What an app's view says about its design's tokens (LLP 1121 D3, D7):
//! the names its literals write, the expressions over tokens they write
//! (each a synthetic token), and whether a colour row is computed, when a
//! string from data may name any token.

use super::role_named;
use contract_syntax::{Attr, Component, Expr, File, Node, Span, Stmt, TemplatePart};
use exact_forma::Design;
use exact_kernel::{StyleCodec, StyleId};
use std::collections::{BTreeSet, HashSet};

/// CSS's colour functions: an expression over a token is one of them.
const COLOUR_FNS: &[&str] = &[
    "light-dark",
    "color-mix",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "color",
    "contrast-color",
    "-exact-platform-color",
];

/// A row whose value is or holds a colour.
pub(crate) fn colour_codec(row: StyleId) -> bool {
    matches!(
        row.codec(),
        StyleCodec::ColorValue
            | StyleCodec::KeywordColor
            | StyleCodec::SymbolPalette
            | StyleCodec::Paint
            | StyleCodec::BackgroundImage
            | StyleCodec::MaskImage
            | StyleCodec::BoxShadow
            | StyleCodec::TextShadow
            | StyleCodec::Filter
    )
}

/// An attribute that may hold a colour: a colour row, or a shorthand
/// (`border`, `outline`, `background`) that sets one.
fn colour_attr(name: &str) -> bool {
    // A state part's row (LLP 1121 D8) or `@media` row is the row it is.
    let name = crate::states::row_name(name);
    match crate::tags::attr(name) {
        Some(crate::tags::AttrTarget::Styles(rows)) => rows.iter().any(|r| colour_codec(*r)),
        Some(crate::tags::AttrTarget::Shorthand) => true,
        _ => false,
    }
}

/// The words of a value, as a name is written in one.
pub(crate) fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_.".contains(c)))
        .filter(|w| !w.is_empty())
}

/// An expression over tokens a literal writes.
#[derive(Clone)]
pub(crate) struct Synthetic {
    /// Its whole text, which names it in the plan.
    pub expr: String,
    /// Where it is first written.
    pub span: Span,
    /// Written in a colour row's value, so it must fold; one only a `fn`, a
    /// state or another attribute writes is dropped when it does not.
    pub strict: bool,
}

#[derive(Default)]
pub(crate) struct Said {
    /// Each expression over a token a literal writes, first where written.
    pub synthetic: Vec<Synthetic>,
    /// A colour row's value is computed somewhere: any token may be named.
    pub computed: bool,
    /// A length or number row's value is computed and may be a string
    /// somewhere: any length or number token may be named (LLP 1121 D7).
    pub computed_measure: bool,
    /// Every word the literals write, a token's name or not: what D7's
    /// retention reads (`forma::Retention`), for this design or an edit of it.
    pub words: BTreeSet<String>,
    /// Every word a colour keyframe writes: a token one names is folded into
    /// the keyframes, so its value is the plan's structure.
    pub folded: BTreeSet<String>,
}

/// The expansion's design-independent token uses, bound to the proposed
/// design's names by `bind`. A raw literal is kept once per strictness,
/// preserving the first source location at which an expression must fold.
#[derive(Clone)]
pub(crate) struct Read {
    literals: Vec<(String, Span, bool)>,
    computed: bool,
    computed_measure: bool,
    folded: BTreeSet<String>,
    /// Literal and typed rows, with their fonts, for the server's trigger
    /// (`rows::check`). SVG rows are renamed and coerced as lowering does.
    pub rows: Vec<super::rows::Said>,
    /// What those rows leave to the build (`rows::Left`).
    pub left: super::rows::Left,
}

/// Persistent label-guard chain matching `Lowerer::under_guard` and
/// `Lowerer::under_bindings` in O(1) per push/shadow instead of O(depth^2)
/// cloning across nested `if` / `for` / `match` regions.
enum GuardLink<'a> {
    Guard(&'a Expr, Option<std::rc::Rc<GuardLink<'a>>>),
    Shadow(
        contract_syntax::Binds<'a>,
        Option<std::rc::Rc<GuardLink<'a>>>,
    ),
}

fn guard_chain_matches(chain: Option<&std::rc::Rc<GuardLink<'_>>>, expr: &Expr) -> bool {
    let Some(link) = chain else {
        return false;
    };
    let target = crate::controls::without_ascriptions(expr);
    let mut shadowed: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut cur = Some(link);
    while let Some(link) = cur {
        match link.as_ref() {
            GuardLink::Guard(g, parent) => {
                if crate::controls::without_ascriptions(g) == target {
                    if !shadowed.is_empty() {
                        let mut reads = Vec::new();
                        crate::disabled_look::free_reads(g, &mut Vec::new(), &mut reads);
                        if reads.iter().any(|name| shadowed.contains(name.as_str())) {
                            // Any outer matching guard has the same free reads under a
                            // superset of `shadowed`, so none can survive either.
                            return false;
                        }
                    }
                    return crate::controls::guarded(expr, std::iter::once(*g));
                }
                cur = parent.as_ref();
            }
            GuardLink::Shadow(binds, parent) => {
                shadowed.extend(binds.iter());
                cur = parent.as_ref();
            }
        }
    }
    false
}

/// What a node of the walk sits in: whether an `svg` encloses it, its
/// parent's tag, the typing of the `for` or `match` arm around it (none
/// where a subject's type isn't known by its form), whether its rows are
/// left to the build, and the `font-family`s of it and the
/// elements around it (`rows::Row::within`).
#[derive(Clone, Default)]
struct Around<'a> {
    svg: bool,
    parent: Option<&'a str>,
    typing: Option<super::rows::Typing>,
    left: bool,
    within: Option<std::sync::Arc<Vec<super::rows::Fonts>>>,
    within_transforms: Option<super::rows::TransformChain>,
    within_icons: Option<super::rows::RequiredIcons>,
    button_context: Option<&'static str>,
    bar_context: bool,
    menu_parent: Option<crate::menu_rows::Parent>,
    guards: Option<std::rc::Rc<GuardLink<'a>>>,
    grouped: Grouped,
    /// The nodes of the section rows around it that lowering styles as the
    /// grouped row (`grouped::row`, which yields a marked node's look), by
    /// their place in the expanded tree (an address: each expanded copy of
    /// a component is its own).
    yielding: Option<std::sync::Arc<Vec<usize>>>,
}

/// Where a node sits in a grouped list: among its sections, in a section's
/// body, or neither.
#[derive(Clone, Copy, Default, PartialEq)]
enum Grouped {
    #[default]
    No,
    Sections,
    Row,
}

/// Whether `list` with `attrs` (its class's rows with its own) is a
/// grouped list (`grouped::style`); an unknown class or a refusal is no.
fn grouped_list(file: &File, tag: &str, attrs: &[Attr]) -> bool {
    let style = |name: &str| {
        file.styles
            .iter()
            .rfind(|s| s.name == name)
            .map(|s| s.attrs.as_slice())
    };
    let Ok(class) = crate::class::rows(attrs, &style) else {
        return false;
    };
    let expanded: Vec<Attr> = class
        .map(|(_, rows)| rows)
        .unwrap_or_default()
        .into_iter()
        .chain(attrs.iter().filter(|a| a.name != "class").cloned())
        .collect();
    matches!(crate::grouped::style(tag, &expanded), Ok(Some(_)))
}

/// Each element of `nodes` by its address, numbered in the order lowering
/// lowers them (depth first, in order): a style's row is keyed by the element
/// applying it, and refused once for its first, as the build refuses it.
fn order(nodes: &[Node], out: &mut std::collections::HashMap<usize, usize>) {
    for node in Node::walk(nodes) {
        if matches!(node, Node::Element { .. }) {
            let next = out.len() + 1;
            out.insert(node as *const Node as usize, next);
        }
    }
}

/// The styles an element's `class=` names (one or any nested ternary choice).
fn class_names(attrs: &[Attr]) -> Vec<&str> {
    attrs
        .iter()
        .find(|a| a.name == "class")
        .map(|c| {
            contract_syntax::class::style_names(&c.value)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `grouped::style` refuses `tag`, its class's rows with its own.
fn grouped_refused(file: &File, tag: &str, attrs: &[Attr]) -> bool {
    let style = |name: &str| {
        file.styles
            .iter()
            .rfind(|s| s.name == name)
            .map(|s| s.attrs.as_slice())
    };
    let Ok(class) = crate::class::rows(attrs, &style) else {
        return false;
    };
    let expanded: Vec<Attr> = class
        .map(|(_, rows)| rows)
        .unwrap_or_default()
        .into_iter()
        .chain(attrs.iter().filter(|a| a.name != "class").cloned())
        .collect();
    crate::grouped::style(tag, &expanded).is_err()
}

/// The address of `node` and of every node inside it, into `out`.
fn addresses(node: &Node, out: &mut std::collections::HashSet<usize>) {
    out.extend(Node::walk(std::slice::from_ref(node)).map(|n| n as *const Node as usize));
}

/// Whether `attrs`' class gives the element a `font-family`.
fn has_class_family(file: &File, attrs: &[Attr]) -> bool {
    let style = |name: &str| {
        file.styles
            .iter()
            .rfind(|s| s.name == name)
            .map(|s| s.attrs.as_slice())
    };
    matches!(crate::class::rows(attrs, &style), Ok(Some((_, rows))) if rows.iter().any(|a| a.name == "font-family"))
}

/// Context updated by an element that passed pre-row admission checks.
type PreparedContext = (Option<&'static str>, bool, Option<crate::menu_rows::Parent>);

/// Whether lowering's animation and SVG admission checks pass the element
/// `tag` with its folded, SVG-coerced `class_own` and `own` rows under
/// `parent`; returns the descendant button/bar/menu context on success, or
/// `None` on refusal.
#[expect(clippy::too_many_arguments)]
fn prepared(
    tag: &str,
    in_svg: bool,
    parent: Option<&str>,
    class_own: &[Attr],
    own: &[Attr],
    span: Span,
    native_button: bool,
    constants: &crate::keyframes::Context<'_>,
    motion_tokens: &[(String, String)],
    keyframes: &dyn Fn(&str) -> Option<crate::keyframes::KeyframeSummary>,
    around: &Around<'_>,
) -> Option<PreparedContext> {
    let joined: Vec<Attr>;
    let base = if class_own.is_empty() && !own.iter().any(|a| a.name == "class") {
        own
    } else {
        joined = class_own
            .iter()
            .chain(own.iter().filter(|a| a.name != "class"))
            .cloned()
            .collect();
        &joined
    };
    let timed = crate::motion::attrs(base, motion_tokens);
    let timed_ref = timed.as_deref().unwrap_or(base);
    let composed = crate::svg::compose_animation(timed_ref).ok()?;
    let expanded = composed.as_deref().unwrap_or(timed_ref);
    if expanded
        .iter()
        .any(crate::keyframes::malformed_motion_literal)
    {
        return None;
    }
    crate::svg::check_svg_with(tag, in_svg, parent, expanded, span, constants, &|a| {
        crate::keyframes::check_element_animation(keyframes, tag, in_svg, expanded, a)
    })
    .ok()?;
    let canonical_type = crate::controls::canonical_type_attrs(tag, expanded);
    let expanded = canonical_type.as_deref().unwrap_or(expanded);
    crate::controls::check_search_results_placement(tag, parent, expanded).ok()?;
    let empty_spans = std::collections::BTreeSet::new();
    let empty_styles = std::collections::BTreeMap::new();
    let branches = crate::controls::ClassBranches::new(&[], &empty_spans, &empty_styles);
    let control = crate::controls::control(tag, expanded, native_button, &branches).ok()?;
    crate::media::check_session(tag, expanded).ok()?;
    crate::media::audio_rows(tag, expanded, span).ok()?;
    let next_menu_parent = crate::menu_rows::Parent::of_children(
        around.menu_parent,
        matches!(tag, "button" | "link"),
        expanded,
    );
    let menu_row = around.menu_parent.is_some() && next_menu_parent.is_none();
    let next_button_context =
        crate::controls::button_context(tag, control, menu_row).or(around.button_context);
    let next_bar_context = crate::buttons::bar_context(tag, expanded, around.bar_context);
    Some((next_button_context, next_bar_context, next_menu_parent))
}

impl Read {
    /// What the styles, decorations, view and its bindings say about token uses.
    /// `declared`: the app's fonts, which a font row is judged with;
    /// `typing`: the root's scope and the file's shapes, which type and
    /// judge a computed row as lowering does; a `for` or `match` arm's
    /// typing pushes its names on it as lowering does.
    pub(crate) fn of(
        file: &File,
        root: &Component,
        declared: &std::sync::Arc<super::rows::Declared>,
        typing: &super::rows::Typing,
        declaration_arms: &HashSet<(u32, u8)>,
        motion_tokens: &[(String, String)],
    ) -> Read {
        let constants = typing.constants(&file.fns);
        let keyframes = crate::keyframes::scan_keyframes(file, &constants, motion_tokens);
        let transform_kfs = crate::box_transform::keyframe_names_from_summaries(&keyframes);
        let kf_lookup = |name: &str| keyframes.get(name).cloned();
        let whole_literals = super::WholeLiterals::collect_file(file);
        let mut literals: Vec<(String, Span, bool)> = Vec::new();
        let mut computed = false;
        let mut computed_measure = false;
        let mut rows: Vec<super::rows::Said> = Vec::new();
        let mut uses_left = super::rows::Left::default();
        // A style row judged where an element applies it, and one some
        // element applying it leaves.
        let mut style_judged: std::collections::HashSet<Span> = Default::default();
        let mut style_left: std::collections::HashSet<Span> = Default::default();
        let mut attrs = |attrs: &[Attr]| {
            for a in attrs {
                let colour = colour_attr(&a.name);
                computed |= colour && !literal(&a.value);
                // A face's colours are read as a computed colour row's
                // (LLP 1045.000 D2): any token may be named.
                computed |= a.name == "atomFaces";
                computed_measure |=
                    measure_attr(&a.name) && !literal(&a.value) && !number(&a.value);
                // A colour row's own value must fold; a literal elsewhere in
                // it (a condition's, a call's argument) may not be one.
                if colour {
                    values(&a.value, &mut literals);
                }
                a.value
                    .walk()
                    .for_each(|e| strings(e, false, &mut literals));
            }
        };
        for s in file.styles.iter().chain(&file.decorations) {
            attrs(&s.attrs);
        }
        // Each node, with whether an `svg` encloses it and its parent's tag,
        // as lowering's `svg::in_svg` reads them (an SVG element's rows are
        // renamed and coerced first, `svg::coerce_lengths`: `fePointLight x`
        // is the prop `lightX`, a unitless `rect x` a number); and whether a
        // typing of the `for` or `match` arm around it, its names pushed as
        // lowering pushes them (`Scope::push_each_of`, `push_some_of`,
        // `push_none`), or none where the subject's type isn't known by its
        // form (`rows::typed`): there the region's rows are the build's.
        // A grouped list's label folded from an `if` chain of texts
        // (`grouped::folds`) holds one text lowering builds anew, at its
        // first arm's place: the chain's rows are left to the build
        // (`left`). A chain lowering keeps is judged at its own elements.
        let mut lowered = std::collections::HashMap::new();
        order(&root.view, &mut lowered);
        let mut tx_intern = crate::box_transform::TransformInterner::default();
        let mut unjudged: HashSet<(Span, Option<StyleId>)> = Default::default();
        let insert_unjudged = |unjudged: &mut HashSet<(Span, Option<StyleId>)>, attr: &Attr| {
            let ids = crate::tags::rows(attr);
            if ids.is_empty() {
                unjudged.insert((attr.span, None));
            } else {
                unjudged.extend(ids.into_iter().map(|id| (attr.span, Some(id))));
            }
        };
        let mut stack: Vec<(&Node, Around)> = root
            .view
            .iter()
            .map(|n| {
                let around = Around {
                    typing: Some(typing.clone()),
                    ..Around::default()
                };
                (n, around)
            })
            .collect();
        while let Some((node, around)) = stack.pop() {
            let Around {
                svg,
                parent,
                typing: here,
                left,
                within,
                within_transforms,
                within_icons,
                button_context,
                bar_context,
                menu_parent,
                guards,
                grouped,
                yielding,
            } = around.clone();
            match node {
                Node::Element {
                    tag,
                    attrs: a,
                    children,
                    span,
                    panel,
                    ..
                } => {
                    attrs(a);
                    // Reuse `constants`'s shared function table; only borrow a
                    // tighter scope when `here` differs from root `typing`.
                    let scoped;
                    let fold_ctx = match &here {
                        Some(t) if t != typing => {
                            scoped = constants.with_borrowed_scope(t.scope());
                            &scoped
                        }
                        _ => &constants,
                    };
                    let fold_fn =
                        |e: &Expr, string_only| fold_ctx.template_constant(e, string_only);
                    let mut folded_a = std::borrow::Cow::Borrowed(a.as_slice());
                    crate::values::fold_attr_templates(&mut folded_a, &fold_fn);
                    let a_folded = folded_a.as_ref();
                    let split = crate::native::split_declared(tag, a_folded);
                    let (declared_props, rest) = match &split {
                        Some((d, r)) => (d.as_slice(), r.as_slice()),
                        None => (&[][..], a_folded),
                    };
                    for r in declared_props {
                        leave(&mut uses_left, r);
                    }
                    let in_svg = crate::svg::in_svg(svg, parent);
                    let svg_typing = here.as_ref().map(|t| (t.scope(), t.shapes()));
                    let coerced = crate::svg::coerce_lengths(tag, in_svg, rest, svg_typing);
                    // An element lowering refuses before its rows (its button
                    // admission, animations, SVG content model and attribute
                    // placement, its class's rows with its own) is the build's,
                    // with everything inside it.
                    let own = coerced.as_deref().unwrap_or(rest);
                    let style = |name: &str| {
                        file.styles
                            .iter()
                            .rfind(|s| s.name == name)
                            .map(|s| s.attrs.as_slice())
                    };
                    let class_result =
                        crate::class::rows_with_origins(rest, &style, here.is_none());
                    let class_raw: &[Attr] = match &class_result {
                        Ok(Some((_, rows, _))) => rows.as_slice(),
                        _ => &[],
                    };
                    let mut folded_class = std::borrow::Cow::Borrowed(class_raw);
                    crate::values::fold_attr_templates(&mut folded_class, &fold_fn);
                    let class_coerced =
                        crate::svg::coerce_lengths(tag, in_svg, &folded_class, svg_typing);
                    let class_own = class_coerced.as_deref().unwrap_or(&folded_class);
                    // A box's `transform` is lowered and checked under the
                    // bound design (`rows::judge`), matching `nodes.rs`'s
                    // combined class+own order so `Alone` vs `Composed` agrees.
                    let mut class_box_transform = None;
                    let mut own_box_transform = None;
                    let mut element_transform = None;
                    let combined = class_own
                        .iter()
                        .chain(own.iter().filter(|r| r.name != "class"));
                    if let Some((pos, mode)) =
                        crate::box_transform::find_in(tag, in_svg, combined, &transform_kfs)
                    {
                        let chosen = if pos < class_own.len() {
                            class_box_transform = Some((pos, mode));
                            class_own[pos].clone()
                        } else {
                            let own_pos = own
                                .iter()
                                .enumerate()
                                .filter(|(_, r)| r.name != "class")
                                .nth(pos - class_own.len())
                                .expect("transform came from own")
                                .0;
                            own_box_transform = Some((own_pos, mode));
                            own[own_pos].clone()
                        };
                        element_transform = Some((chosen, mode));
                    }
                    let parent_transforms = within_transforms;
                    let element_transforms = match &element_transform {
                        Some((attr, mode)) => {
                            Some(tx_intern.push(parent_transforms.as_ref(), attr.clone(), *mode))
                        }
                        None => parent_transforms.clone(),
                    };
                    // A look a marked section row yields to a grouped list's
                    // is dropped there (`row_look::yielded`, from
                    // `grouped::row`: a grouped list's section's body, not
                    // its header or footer): never kept. Elsewhere the
                    // marker goes and the look is judged (`swipe_rows::stray`).
                    // A section's body row: the nodes lowering styles as the
                    // grouped row, it or the content a swipe written by hand
                    // names (`swipe_rows::grouped` asked, recording whom it
                    // gives `row`).
                    // (A grouped list in such a row adds its own rows' to
                    // those around it.)
                    let yielding = match grouped == Grouped::Row
                        && !matches!(tag.as_str(), "header" | "footer")
                    {
                        true => {
                            let around = yielding.as_deref().cloned().unwrap_or_default();
                            let styled = std::cell::RefCell::new(around);
                            // (A row put in its own swipe, `delete=`, is given
                            // rebuilt, outside this tree: it is this node.)
                            let mut tree = std::collections::HashSet::new();
                            addresses(node, &mut tree);
                            crate::swipe_rows::grouped(node, &|n, _| {
                                let at = n as *const Node as usize;
                                let at = match tree.contains(&at) {
                                    true => at,
                                    false => node as *const Node as usize,
                                };
                                styled.borrow_mut().push(at);
                                n.clone()
                            });
                            Some(std::sync::Arc::new(styled.into_inner()))
                        }
                        false => yielding,
                    };
                    let is_grouped_row = yielding
                        .as_ref()
                        .is_some_and(|y| y.contains(&(node as *const Node as usize)));
                    let yields =
                        is_grouped_row && rest.iter().any(|a| a.name == crate::row_look::ROW_LOOK);
                    let mut element_icons = within_icons;
                    let (button_ok, native_button) =
                        if !left && tag == "button" && class_result.is_ok() {
                            let required_icons = std::cell::RefCell::new(Vec::new());
                            let is_guarded = |e: &Expr| guard_chain_matches(guards.as_ref(), e);
                            let has_icon = |r: &str| {
                                if exact_forma::is_name(r) {
                                    required_icons.borrow_mut().push(r.to_string());
                                    true
                                } else {
                                    false
                                }
                            };
                            let check_anim =
                                |a: &Attr| crate::keyframes::check_native_animation(&kf_lookup, a);
                            let ctx = crate::controls::NativeButtonCtx {
                                button_context,
                                bar_context,
                                styles: &style,
                                is_guarded: &is_guarded,
                                has_icon: &has_icon,
                                check_animation: &check_anim,
                            };
                            let site = crate::buttons::button_appearance(
                                crate::buttons::ButtonMode::Scan(&ctx, motion_tokens),
                                tag,
                                &folded_class,
                                rest,
                                children,
                                crate::grouped::button_context(rest),
                                *span,
                            );
                            let ok = site.is_ok();
                            let native = site.ok().flatten().is_some_and(|b| b.native);
                            if ok {
                                let requires_native = {
                                    let all: Vec<Attr> =
                                        folded_class.iter().chain(rest).cloned().collect();
                                    matches!(
                                        crate::buttons::explicit_appearance(&all),
                                        Ok(Some("auto"))
                                    ) || all.iter().any(|a| a.name == "buttonStyle")
                                };
                                let icons = required_icons.into_inner();
                                if requires_native && !icons.is_empty() {
                                    let mut all = element_icons
                                        .as_ref()
                                        .map(|s| s.names.to_vec())
                                        .unwrap_or_default();
                                    for icon in icons {
                                        if !all.contains(&icon) {
                                            all.push(icon);
                                        }
                                    }
                                    element_icons =
                                        Some(super::rows::RequiredIcons::new(all, declared));
                                }
                            }
                            (ok, native)
                        } else {
                            (true, false)
                        };
                    let prep = (!left && button_ok && class_result.is_ok())
                        .then(|| {
                            prepared(
                                tag,
                                in_svg,
                                parent,
                                class_own,
                                own,
                                *span,
                                native_button,
                                fold_ctx,
                                motion_tokens,
                                &kf_lookup,
                                &around,
                            )
                        })
                        .flatten();
                    let left = left || prep.is_none();
                    let (next_button_context, next_bar_context, next_menu_parent) =
                        prep.unwrap_or((button_context, bar_context, menu_parent));
                    // Its `font-family` and those around it: one lowering
                    // can't read (`fonts::font_use`) stops the element there,
                    // under the design a write leaves too (`rows::judge`).
                    let within = match rest.iter().any(|a| a.name == "font-family")
                        || has_class_family(file, rest)
                    {
                        false => within,
                        true => {
                            match super::rows::Fonts::of(file, rest, !children.is_empty(), declared)
                            {
                                Some(f) => {
                                    let mut all = within.as_deref().cloned().unwrap_or_default();
                                    all.push(f);
                                    Some(std::sync::Arc::new(all))
                                }
                                None => within,
                            }
                        }
                    };
                    // An element's own rows, which the build checks where it
                    // lowers the element (a style's are checked where a node
                    // applies it, and may be overridden there).
                    // A font row with its node's fonts, or not at all when
                    // they aren't known (an unknown class, the build's). A
                    // computed row with its type and the typing of the arm
                    // around it (the root's outside any), or not at all when
                    // that arm isn't typed or the row's form doesn't say its
                    // type.
                    let mut fonts = None;
                    let mut judged_own = Vec::new();
                    // A module tag's row lowering refuses is never judged
                    // (`native::refused`, before any check of it).
                    for (index, r) in own.iter().enumerate().filter(|(_, r)| {
                        !left
                            && !(tag == "audio" && r.name == "display")
                            && !(yields && crate::row_look::look(r))
                            && crate::native::refused(tag, r).is_none()
                    }) {
                        let box_transform = own_box_transform
                            .filter(|(i, _)| *i == index)
                            .map(|(_, mode)| mode);
                        let checked = if box_transform.is_some() {
                            element_transform.as_ref().map_or(r, |(t, _)| t)
                        } else {
                            r
                        };
                        let computed = match super::rows::kept(checked, box_transform.is_some()) {
                            Some(false) => None,
                            Some(true) => match here.as_ref().and_then(|t| {
                                super::rows::typed(&checked.value, t).map(|ty| (ty, t.clone()))
                            }) {
                                Some(typed) => Some(typed),
                                None => continue,
                            },
                            _ => continue,
                        };
                        let fonts = match super::rows::font_row(&r.name) {
                            false => None,
                            true => match fonts.get_or_insert_with(|| {
                                super::rows::Fonts::of(file, rest, !children.is_empty(), declared)
                            }) {
                                Some(f) => Some(f.clone()),
                                None => continue,
                            },
                        };
                        judged_own.push(index);
                        rows.push(super::rows::Said {
                            attr: checked.clone(),
                            fonts,
                            computed,
                            within: within.clone(),
                            box_transform,
                            within_transforms: if box_transform.is_some() {
                                parent_transforms.clone()
                            } else {
                                element_transforms.clone()
                            },
                            within_icons: element_icons.clone(),
                            element: 0,
                            index,
                            order: lowered
                                .get(&(node as *const Node as usize))
                                .copied()
                                .unwrap_or(0),
                            authored_whole: whole_literals.contains_attr(r),
                        });
                    }
                    // The element's rows as written, where lowering rewrites
                    // none of them, are each judged or left; plain box
                    // `transform` on standard tags is judged directly by
                    // `first_failing` (only module tags needing `name_the_fix`
                    // or choice transforms fall back to the build).
                    let rewritten = coerced.is_some();
                    for (index, r) in rest.iter().enumerate() {
                        let is_tx = own_box_transform.is_some_and(|(i, _)| i == index);
                        let attr = if is_tx {
                            element_transform.as_ref().map_or(r, |(t, _)| t)
                        } else {
                            r
                        };
                        let leave_tx = is_tx
                            && (crate::native::is_module_tag(tag)
                                || !matches!(attr.value, Expr::Str(..)));
                        if rewritten || !judged_own.contains(&index) || leave_tx {
                            leave(&mut uses_left, attr);
                        }
                    }
                    // A style's rows where an element applies it, as lowering
                    // applies them (`class::rows`: the element's own rows of
                    // a name replace the style's), each judged here with the
                    // element's fonts and typing, keyed by the element too.
                    // Left to the build: a choice of styles, an element whose
                    // class rows lowering rewrites or judges otherwise first
                    // (an SVG element's, coerced; a grouped list's, or one
                    // `grouped::style` refuses, and its rows and sheet; a
                    // `button`'s, which `button_appearance` reads first, a
                    // native one refusing rows of its own; an `audio`'s
                    // `display`; a row a `delete=` swipe expands, whose rows go
                    // before the class's), and one in a `for` or `match` arm
                    // that isn't typed. A style row applied at any such element
                    // is the build's at every element (`unjudged`, below):
                    // there it may be the build's first refusal of it, in its
                    // words.
                    let plain_class = rest.iter().find(|r| r.name == "class").is_some_and(|c| {
                        matches!(contract_syntax::class::fold_expr(&c.value), Expr::Ident(..))
                    });
                    let class_left = left
                        || here.is_none()
                        || !plain_class
                        || grouped != Grouped::No
                        || is_grouped_row
                        || rest.iter().any(|r| r.name == "delete");
                    let class = match class_left {
                        true => None,
                        false => class_result
                            .as_ref()
                            .ok()
                            .and_then(|c| c.as_ref())
                            .map(|_| class_own),
                    };
                    let judged = class.is_some_and(|rows| {
                        let plain: Vec<Attr> = rows
                            .iter()
                            .chain(rest.iter().filter(|a| a.name != "class"))
                            .cloned()
                            .collect();
                        matches!(crate::grouped::style(tag, &plain), Ok(None))
                    });
                    if !judged {
                        // Only an untyped region (`here.is_none()`) suppresses a
                        // style's rows globally across other elements; other
                        // unjudged uses (`class=(c ? A : B)`, `delete=`, failing
                        // elements) leave the style in `uses_left` without
                        // erasing independently judged uses elsewhere.
                        let suppress_globally = here.is_none();
                        match &class_result {
                            Ok(Some((_, rows, meta))) => {
                                if suppress_globally {
                                    unjudged.extend(meta.origins.iter().copied());
                                }
                                for r in rows {
                                    leave(&mut uses_left, r);
                                }
                            }
                            Ok(None) => {}
                            Err(_) => {
                                for name in class_names(rest) {
                                    for r in style(name).into_iter().flatten() {
                                        if suppress_globally {
                                            insert_unjudged(&mut unjudged, r);
                                        }
                                        leave(&mut uses_left, r);
                                    }
                                }
                            }
                        }
                    } else if class_coerced.is_some() {
                        for r in folded_class.iter() {
                            leave(&mut uses_left, r);
                        }
                    }
                    let (mut tried, mut pushed) = (Vec::new(), Vec::new());
                    for (index, r) in class.into_iter().filter(|_| judged).flatten().enumerate() {
                        if crate::native::refused(tag, r).is_some()
                            || (tag == "audio" && r.name == "display")
                        {
                            leave(&mut uses_left, r);
                            continue;
                        }
                        let box_transform = class_box_transform
                            .filter(|(i, _)| *i == index)
                            .map(|(_, mode)| mode);
                        // Leave a button's non-transform class rows to the build
                        // (preserving `rows-style-button`), while judging a plain
                        // `class=Moved` box `transform` like direct `button transform=`.
                        if tag == "button" && box_transform.is_none() {
                            leave(&mut uses_left, r);
                            continue;
                        }
                        tried.push(r.span);
                        let checked = if box_transform.is_some() {
                            element_transform.as_ref().map_or(r, |(t, _)| t)
                        } else {
                            r
                        };
                        let computed = match super::rows::kept(checked, box_transform.is_some()) {
                            Some(false) => None,
                            Some(true) => match here.as_ref().and_then(|t| {
                                super::rows::typed(&checked.value, t).map(|ty| (ty, t.clone()))
                            }) {
                                Some(typed) => Some(typed),
                                None => continue,
                            },
                            _ => continue,
                        };
                        let fonts = match super::rows::font_row(&r.name) {
                            false => None,
                            true => match fonts.get_or_insert_with(|| {
                                super::rows::Fonts::of(file, rest, !children.is_empty(), declared)
                            }) {
                                Some(f) => Some(f.clone()),
                                None => continue,
                            },
                        };
                        pushed.push(r.span);
                        if box_transform.is_some()
                            && (crate::native::is_module_tag(tag)
                                || !matches!(checked.value, Expr::Str(..)))
                        {
                            style_left.insert(r.span);
                        }
                        rows.push(super::rows::Said {
                            attr: checked.clone(),
                            fonts,
                            computed,
                            within: within.clone(),
                            box_transform,
                            within_transforms: if box_transform.is_some() {
                                parent_transforms.clone()
                            } else {
                                element_transforms.clone()
                            },
                            within_icons: element_icons.clone(),
                            element: lowered
                                .get(&(node as *const Node as usize))
                                .copied()
                                .unwrap_or(0),
                            index,
                            order: lowered
                                .get(&(node as *const Node as usize))
                                .copied()
                                .unwrap_or(0),
                            authored_whole: whole_literals.contains_attr(r),
                        });
                    }
                    style_judged.extend(pushed.iter().copied());
                    style_left.extend(tried.into_iter().filter(|s| !pushed.contains(s)));
                    let inside = svg || tag == "svg";
                    let left = left
                        || (grouped == Grouped::Row
                            && crate::grouped::folds(node, declaration_arms));
                    // A grouped list's sections, and a section's body there
                    // (`grouped::style`, `grouped::sections`).
                    let grouped = match grouped {
                        Grouped::Sections if tag == "section" => Grouped::Row,
                        _ if tag == "list" && grouped_list(file, tag, rest) => Grouped::Sections,
                        _ => Grouped::No,
                    };
                    // A list `grouped::style` refuses is lowered no further:
                    // its children are the build's (`prepare_element`).
                    let left = left || (tag == "list" && grouped_refused(file, tag, rest));
                    let inner = Around {
                        svg: inside,
                        parent: Some(tag.as_str()),
                        typing: if panel.is_some() {
                            here.as_ref().map(|t| t.pushed(|s| s.push_none()))
                        } else {
                            here
                        },
                        left,
                        within,
                        within_transforms: element_transforms,
                        within_icons: element_icons,
                        button_context: next_button_context,
                        bar_context: next_bar_context,
                        menu_parent: next_menu_parent,
                        guards,
                        grouped,
                        yielding,
                    };
                    stack.extend(children.iter().map(|c| (c, inner.clone())));
                }
                // An `if`'s arms push a frame binding nothing, as lowering's do.
                Node::When {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    leave_expr(&mut uses_left, cond);
                    let arm = Around {
                        typing: here.as_ref().map(|t| t.pushed(|s| s.push_none())),
                        ..around.clone()
                    };
                    let ruled = crate::controls::ruled_out(cond);
                    let then_arm = if ruled.is_empty() {
                        arm.clone()
                    } else {
                        let mut next = guards;
                        for g in ruled {
                            next = Some(std::rc::Rc::new(GuardLink::Guard(g, next)));
                        }
                        Around {
                            guards: next,
                            ..arm.clone()
                        }
                    };
                    stack.extend(then.iter().map(|c| (c, then_arm.clone())));
                    stack.extend(otherwise.iter().map(|c| (c, arm.clone())));
                }
                // A `for`'s item, and its position when named, typed as
                // lowering types them from the list's type; a `match`'s
                // binding in its `some` arm, and the frame its `none` arm
                // pushes (binding nothing). A subject whose type isn't known
                // by its form leaves the whole region untyped, the `none`
                // arm too: the build lowers the `some` arm first, and its
                // refusal there would be the build's first (Grok's round 1).
                Node::Each {
                    var,
                    index,
                    list,
                    key,
                    body,
                    ..
                } => {
                    leave_expr(&mut uses_left, list);
                    leave_expr(&mut uses_left, key);
                    let typing = here.as_ref().and_then(|t| {
                        let list = super::rows::typed(list, t)?;
                        Some(t.pushed(|s| s.push_each_of(var, index.as_deref(), list)))
                    });
                    let binds = node.scoped_child_lists()[0].1;
                    let guards = match guards {
                        Some(g) if !binds.is_empty() => {
                            Some(std::rc::Rc::new(GuardLink::Shadow(binds, Some(g))))
                        }
                        other => other,
                    };
                    let bound = Around {
                        typing,
                        guards,
                        ..around.clone()
                    };
                    stack.extend(body.iter().map(|c| (c, bound.clone())))
                }
                Node::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    leave_expr(&mut uses_left, subject);
                    let subject = here
                        .as_ref()
                        .and_then(|t| Some((t, super::rows::typed(subject, t)?)));
                    let binds = node.scoped_child_lists()[0].1;
                    let some_guards = match guards {
                        Some(g) if !binds.is_empty() => {
                            Some(std::rc::Rc::new(GuardLink::Shadow(binds, Some(g))))
                        }
                        other => other,
                    };
                    let some_arm = Around {
                        typing: subject
                            .clone()
                            .map(|(t, ty)| t.pushed(|s| s.push_some_of(&some.0, ty))),
                        guards: some_guards,
                        ..around.clone()
                    };
                    let none_arm = Around {
                        typing: subject.map(|(t, _)| t.pushed(|s| s.push_none())),
                        ..around.clone()
                    };
                    stack.extend(some.1.iter().map(|c| (c, some_arm.clone())));
                    stack.extend(none.iter().map(|c| (c, none_arm.clone())));
                }
                // An uninlined `use` is lowering's refusal, its children
                // never lowered.
                Node::Use { .. } => {}
                Node::Children { .. } => {}
            }
        }
        let all_unjudged = |attr: &Attr| {
            let ids = crate::tags::rows(attr);
            if ids.is_empty() {
                unjudged.contains(&(attr.span, None))
            } else {
                ids.iter()
                    .all(|id| unjudged.contains(&(attr.span, Some(*id))))
            }
        };
        // A style row applied where the check leaves class rows to the build
        // is the build's everywhere (only when every row the declaration writes
        // is unjudged; a partial shorthand override keeps the remaining sides).
        rows.retain(|r| r.element == 0 || !all_unjudged(&r.attr));
        // A style row is the build's unless judged at every element that
        // applies it.
        for r in file.styles.iter().flat_map(|s| &s.attrs) {
            if !style_judged.contains(&r.span) || style_left.contains(&r.span) || all_unjudged(r) {
                leave(&mut uses_left, r);
            }
        }
        for r in file.decorations.iter().flat_map(|d| &d.attrs) {
            leave(&mut uses_left, r);
        }
        // A judged row naming a role by another of its names (`label` for
        // `-exact-label`) reads the token overriding it, which the check's
        // reach does not follow.
        let mut seen = std::collections::HashSet::new();
        for r in &rows {
            let mut found = Vec::new();
            r.attr
                .value
                .walk()
                .for_each(|e| strings(e, false, &mut found));
            for (text, _, _) in found {
                if !seen.insert(text.clone()) {
                    continue;
                }
                let aliases = words(&text)
                    .filter(|w| role_named(w).is_some_and(|(_, row)| row != *w))
                    .map(str::to_string);
                uses_left.words.extend(aliases);
            }
        }
        let mut folded = BTreeSet::new();
        // A colour keyframe folds its tokens as a row does (`keyframes::tokens`):
        // its value as the app compiles it, through a palette function's
        // template (`shade("chip")` to `light-dark(chip, #ffffff)`).
        for a in file
            .keyframes
            .iter()
            .flat_map(|k| &k.frames)
            .flat_map(|f| &f.attrs)
        {
            leave(&mut uses_left, a);
            if colour_attr(&a.name) {
                if let Ok(text) = constants.constant(&a.value) {
                    folded.extend(words(&text).map(str::to_string));
                    literals.push((text, a.span, true));
                }
            }
        }
        // A computed row may read a `fn`, a state, a derive or what an
        // action assigns: their literals too.
        let mut loose = |e: &Expr| {
            leave_expr(&mut uses_left, e);
            e.walk().for_each(|e| strings(e, false, &mut literals))
        };
        let bindings = root.derives.iter().chain(&root.states);
        for e in file
            .fns
            .iter()
            .map(|f| &f.body)
            .chain(bindings.map(|b| &b.expr))
        {
            loose(e);
        }
        for a in &root.actions {
            stmts(&a.body, &mut loose);
        }
        let mut seen = std::collections::HashSet::new();
        literals.retain(|(text, _, strict)| seen.insert((text.clone(), *strict)));
        Read {
            literals,
            computed,
            computed_measure,
            folded,
            rows,
            left: super::rows::Left {
                roles: uses_left
                    .words
                    .iter()
                    .filter_map(|w| role_named(w).map(|(_, row)| row))
                    .collect(),
                ..uses_left
            },
        }
    }

    pub(crate) fn bind(&self, design: &Design) -> Said {
        let declared: Vec<&str> = design
            .tokens
            .iter()
            .map(|t| t.name.value.as_str())
            .collect();
        let roles: Vec<u8> = declared
            .iter()
            .filter_map(|n| role_named(n).map(|(id, _)| id))
            .collect();
        let is_token = |w: &str| {
            declared.contains(&w) || role_named(w).is_some_and(|(id, _)| roles.contains(&id))
        };
        let mut said = Said {
            computed: self.computed,
            computed_measure: self.computed_measure,
            folded: self.folded.clone(),
            ..Default::default()
        };
        for (text, span, strict) in &self.literals {
            for w in words(text) {
                said.words.insert(w.to_string());
                if let Some(name) = w.strip_prefix("--").filter(|n| !n.is_empty()) {
                    said.words.insert(name.to_string());
                }
            }
            for expr in expressions(text, &is_token) {
                match said.synthetic.iter_mut().find(|s| s.expr == expr) {
                    Some(s) if *strict && !s.strict => {
                        s.strict = true;
                        s.span = *span;
                    }
                    Some(_) => {}
                    None => said.synthetic.push(Synthetic {
                        expr: expr.to_string(),
                        span: *span,
                        strict: *strict,
                    }),
                }
            }
        }
        said
    }
}

/// `a` as the row map leaves it to the build: every word its literals
/// write, and, for a style row whose value is computed, any token
/// (`rows::Left`).
fn leave(left: &mut super::rows::Left, a: &Attr) {
    leave_expr(left, &a.value);
    let name = crate::states::row_name(&a.name);
    let style = a.name == "atomFaces"
        || matches!(
            crate::tags::attr(name),
            Some(
                crate::tags::AttrTarget::Styles(_)
                    | crate::tags::AttrTarget::Shorthand
                    | crate::tags::AttrTarget::Flex
            )
        );
    left.computed |= style && !literal(&a.value) && !number(&a.value);
}

/// Every word `e`'s literals write, as left to the build.
fn leave_expr(left: &mut super::rows::Left, e: &Expr) {
    let mut found = Vec::new();
    e.walk().for_each(|e| strings(e, false, &mut found));
    for (text, _, _) in &found {
        for w in words(text) {
            left.words.insert(w.to_string());
            if let Some(name) = w.strip_prefix("--").filter(|n| !n.is_empty()) {
                left.words.insert(name.to_string());
            }
        }
    }
}

/// An attribute that sets a row a length or number token may name.
fn measure_attr(name: &str) -> bool {
    let name = crate::states::row_name(name);
    match crate::tags::attr(name) {
        Some(crate::tags::AttrTarget::Styles(rows)) => rows.iter().any(|r| {
            use exact_kernel::style::theme::{admits, Kind};
            [
                Kind::Length,
                Kind::Number,
                Kind::BoxShadow,
                Kind::TextShadow,
            ]
            .into_iter()
            .any(|k| admits(k, *r))
        }),
        Some(crate::tags::AttrTarget::Shorthand) if name == ":focus-visible outline" => true,
        _ => false,
    }
}

/// Whether a value is a number however it is chosen: its leaves through
/// `?:`, `match` and `let` are number literals.
fn number(e: &Expr) -> bool {
    match e {
        Expr::Number(..) => true,
        Expr::Ternary(_, yes, no, _) => number(yes) && number(no),
        Expr::Match { some, none, .. } => number(some) && number(none),
        Expr::Let { body, .. } => number(body),
        _ => false,
    }
}

/// Whether a value is literal: its leaves through `?:`, `match` and `let`
/// are string literals.
fn literal(e: &Expr) -> bool {
    match e {
        Expr::Str(..) => true,
        Expr::Ternary(_, yes, no, _) => literal(yes) && literal(no),
        Expr::Match { some, none, .. } => literal(some) && literal(none),
        Expr::Let { body, .. } => literal(body),
        _ => false,
    }
}

/// The literals a value is, through `?:`, `match` and `let`: strict.
fn values(e: &Expr, out: &mut Vec<(String, Span, bool)>) {
    match e {
        Expr::Ternary(_, yes, no, _) => {
            values(yes, out);
            values(no, out);
        }
        Expr::Match { some, none, .. } => {
            values(some, out);
            values(none, out);
        }
        Expr::Let { body, .. } => values(body, out),
        other => strings(other, true, out),
    }
}

/// The string literals a value is, through `?:`, `match` and `let`.
pub(crate) fn literal_leaves(e: &Expr, out: &mut Vec<(String, Span)>) {
    match e {
        Expr::Str(text, span) => out.push((text.clone(), *span)),
        Expr::Ternary(_, yes, no, _) => {
            literal_leaves(yes, out);
            literal_leaves(no, out);
        }
        Expr::Match { some, none, .. } => {
            literal_leaves(some, out);
            literal_leaves(none, out);
        }
        Expr::Let { body, .. } => literal_leaves(body, out),
        _ => {}
    }
}

/// A string literal's text, or a template's, with its place.
fn strings(e: &Expr, strict: bool, out: &mut Vec<(String, Span, bool)>) {
    match e {
        Expr::Str(text, span) => out.push((text.clone(), *span, strict)),
        Expr::Template(parts, span) => {
            for p in parts {
                if let TemplatePart::Text(text) = p {
                    out.push((text.clone(), *span, strict));
                }
            }
        }
        _ => {}
    }
}

/// Every expression an action's statements hold.
pub(crate) fn stmts(body: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    for s in Stmt::walk(body) {
        match s {
            Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => f(expr),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } | Stmt::Call { args, .. } => {
                args.iter().for_each(&mut *f)
            }
            Stmt::If { cond, .. } => f(cond),
            Stmt::Match { subject, .. } => f(subject),
            Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
        }
    }
}

/// Each outermost colour function in `text` that names a token.
fn expressions<'t>(text: &'t str, is_token: &dyn Fn(&str) -> bool) -> Vec<&'t str> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find('(').map(|k| from + k) {
        let start = text[..open]
            .trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            .len();
        let mut depth = 0;
        let mut end = None;
        for (k, c) in text[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(open + k + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(end) = end else { break };
        let name = &text[start..open];
        if COLOUR_FNS.iter().any(|f| f.eq_ignore_ascii_case(name))
            && words(&text[open..end]).any(is_token)
        {
            out.push(&text[start..end]);
            from = end;
        } else {
            from = open + 1;
        }
    }
    out
}

/// Whether `text` contains a colour function referencing a bound theme token
/// (the expressions the build folds as synthetic tokens).
pub(crate) fn has_synthetic_expr(text: &str) -> bool {
    text.contains('(') && !expressions(text, &exact_kernel::style::theme::names).is_empty()
}

/// `text` with CSS `url(...)` arguments blanked so URL paths and SVG fragment
/// ids (such as `url(#palette/ink.filter)`, `url(assets/*)` and
/// `url(ink.shadow)`) are not read as design token names.
fn blank_urls(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('(') {
        return std::borrow::Cow::Borrowed(text);
    }
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    let mut i = 0;
    while i < bytes.len() {
        let prev_ident =
            i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || matches!(bytes[i - 1], b'-' | b'_'));
        if !prev_ident
            && bytes
                .get(i..i + 4)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"url("))
        {
            out.push_str(&text[copied..i]);
            out.push(' ');
            i += 4;
            let mut quote = 0u8;
            while i < bytes.len() {
                let b = bytes[i];
                if quote != 0 {
                    if b == b'\\' && i + 1 < bytes.len() {
                        i += 2;
                        continue;
                    }
                    if b == quote {
                        quote = 0;
                    }
                    i += 1;
                } else if b == b'"' || b == b'\'' {
                    quote = b;
                    i += 1;
                } else if b == b')' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            copied = i;
        } else {
            i += 1;
        }
    }
    if copied == 0 {
        std::borrow::Cow::Borrowed(text)
    } else {
        out.push_str(&text[copied..]);
        std::borrow::Cow::Owned(out)
    }
}

/// Whether `word` is a dotted identifier, a name a design's token may have
/// (`eu.glow`, `_eu.glow`): Forma's own name grammar (`is_name`), with a
/// `.`. A number, a dimension (`-1.5px`) or a function (`rgb(0.5 0 0)`) is
/// none (stage 12 B3, round 1, Astra 4; round 2, Astra 2).
pub(crate) fn dotted_name(word: &str) -> bool {
    word.contains('.') && exact_forma::is_name(word)
}

/// `forma-unknown-token` or `forma-kind` for a word inside a literal the
/// kernel refused in a row that holds a colour among other words (a shadow,
/// a border, a gradient; LLP 1121 stage 12 B3, QUEUE's item): a dotted word
/// naming no token of the design and no role, in a colour row's words; in a
/// shadow, a length token or a base name, which a literal's px lengths
/// don't read, pointing to a shadow token. `None` otherwise: the kernel's
/// refusal stands.
pub(crate) fn literal_word(
    attr: &str,
    text: &str,
    rows: &[StyleId],
    span: Span,
) -> Option<crate::LowerError> {
    use exact_kernel::style::{scale, theme};
    if !rows.iter().any(|r| colour_codec(*r)) {
        return None;
    }
    let shadow = rows.iter().find_map(|r| match r.codec() {
        StyleCodec::BoxShadow => Some("box-shadow"),
        StyleCodec::TextShadow => Some("text-shadow"),
        _ => None,
    });
    let scanned = blank_urls(text);
    let words = scanned
        .split(|c: char| c.is_whitespace() || matches!(c, ',' | '(' | ')' | '/'))
        .filter(|w| w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_'));
    for word in words {
        let length =
            scale::is_base(word) || super::measure_named(word) == Some(exact_forma::Kind::Length);
        let (id, message) = match shadow {
            Some(kind) if length => (
                "forma-kind",
                format!("`{attr}=\"{text}\"`: a shadow row's lengths are px: name a shadow token (`x: {kind} = 0 {word} 4px black`) to read `{word}`"),
            ),
            _ if dotted_name(word) && theme::bound() && !theme::names(word) && !length => (
                "forma-unknown-token",
                format!("`{attr}=\"{text}\"`: `{word}` is no token of this app's design and no role"),
            ),
            _ => continue,
        };
        return Some(crate::LowerError { id, message, span });
    }
    None
}
