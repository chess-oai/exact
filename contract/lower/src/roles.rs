//! Literal role results checked against the schema (LLP 1166.002 D3), and
//! the roles a written ARIA position or count needs (LLP 1166.001 D3).
use crate::swipe_rows::Constant;
use crate::tags::portal;
use crate::{err, spelling, LowerError, Lowerer, Profile};
use contract_checking::Site;
use contract_syntax::{Attr, Expr, Span};
use exact_kernel::{PropId, ARIA_ROLES};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// The roles that take `aria-posinset` and `aria-setsize` in WAI-ARIA 1.3,
/// those that inherit them included.
const SET_ITEM_ROLES: [&str; 11] = [
    "article",
    "comment",
    "listitem",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "option",
    "radio",
    "row",
    "tab",
    "treeitem",
];

/// A set of [`SET_ITEM_ROLES`], one bit each.
#[derive(Clone, Copy, Default)]
struct Roles(u16);

impl Roles {
    fn of(roles: &[&str]) -> Roles {
        let bit = |r: &&str| SET_ITEM_ROLES.iter().position(|s| s == r);
        Roles(roles.iter().filter_map(bit).fold(0, |set, i| set | 1 << i))
    }

    fn has(self, role: &str) -> bool {
        Roles::of(&[role]).0 & self.0 != 0
    }

    fn contains_all(self, other: Roles) -> bool {
        !other.is_empty() && other.0 & !self.0 == 0
    }

    fn is_empty(self) -> bool {
        self.0 == 0
    }
}

impl std::ops::BitOr for Roles {
    type Output = Roles;
    fn bitor(self, other: Roles) -> Roles {
        Roles(self.0 | other.0)
    }
}

/// A virtualized row whose root's `swipeContent` names an element in the
/// row, which the list numbers when its role is one the list numbers
/// (host/web/navigation/lists.js, `swipeContent` and `roleBearer`).
struct SwipeRow {
    /// Never empty: the empty literal names nothing.
    name: Names,
    /// The roles under which the list numbers that element: never none,
    /// since then the row's wrapper or root has the number.
    roles: Roles,
}

impl SwipeRow {
    /// The roles under which the row numbers an element whose `id` is `id`.
    fn numbers(&self, id: &Names) -> Roles {
        match self.name.may_equal(id) {
            true => self.roles,
            false => Roles::default(),
        }
    }
}

/// Where a node stands among the rows whose root names swipe content.
#[derive(Clone)]
enum Within {
    Nothing,
    Row(Rc<SwipeRow>),
    /// Moved by a `portal` into any box whose `id` may be its destination,
    /// the first, or where it is written, the second: the web leaves it
    /// there when it cannot make the move (host/web-js/portal.js `movable`
    /// and `receives`, as runner/src/instance/portal.rs decides), and the JS
    /// target makes the move only after a list has numbered its rows (rt.js
    /// `settled`).
    Moved(Names, Rc<Within>),
}

/// An element a `portal` may show content in: one with a possibly non-empty
/// `id` that `portal::receives` does not rule out.
struct Destination<'a> {
    id: Names,
    /// Where the content it shows stands.
    inside: Within,
    lies: &'a portal::Within<'a>,
}

/// What the walk knows of a node's ancestors, in one instance of the
/// expanded view.
#[derive(Clone)]
struct Above {
    /// Below a literal `role="menu"` with no layer, item or portal between,
    /// where the web makes a plain `button` a `menuitem` (`menu_button`).
    menu: bool,
    rows: Rows,
    /// Inside HTML's `<button>`, where the web writes an `li` or an
    /// `article` as a `span`, which has no role (host/web/src/element.rs,
    /// `tag_of`).
    in_button: bool,
    within: Within,
}

/// Where an element that writes an ARIA position or count stands.
#[derive(Clone, Copy)]
struct Place {
    in_menu: bool,
    /// The root of a row a `list virtualized=true` numbers.
    row_root: bool,
    /// Whether such a list may number it as the content its row's
    /// `swipeContent` names.
    swiped: bool,
    in_button: bool,
}

/// The ARIA positions and counts a file writes.
#[derive(Default)]
pub(crate) struct AuthoredNumbers {
    /// The span of each one written on an element.
    written: BTreeSet<Span>,
    /// Each element that writes one, by its span and instance.
    places: BTreeMap<(Span, u32), Place>,
}

/// Where a node stands relative to a virtualized list's rows, with what
/// that list numbers.
#[derive(Clone)]
enum Rows {
    Outside,
    /// A child of a `list virtualized=true`: a `for` there repeats its rows,
    /// and anything else is fixed content.
    List(Owner),
    /// That `for`'s body, which lowering holds to one element: a row's root.
    Root(Owner),
}

/// What a `list virtualized=true` may number in a row, for each role it may
/// have: the first of a row's wrapper, its root and the element its root's
/// `swipeContent` names that has a role the list numbers (lists.js
/// `roleBearer`); a `list`'s or a `directory`'s wrapper has one whenever its
/// root does not. Each entry is [`swipe_roles`] of one role.
#[derive(Clone)]
struct Owner(Rc<[Roles]>);

impl Owner {
    /// The roles under which the list numbers the element a row's root's
    /// `swipeContent` names, when every branch of the root takes a role in
    /// `root` ([`root_roles`]): for each role the list may have, those it
    /// numbers unless every branch of the root is numbered first.
    fn swiped(&self, root: Option<Roles>) -> Roles {
        self.0
            .iter()
            .fold(Roles::default(), |set, &roles| match root {
                Some(root) if roles.contains_all(root) => set,
                _ => set | roles,
            })
    }
}

/// The HTML-AAM role of a tag whose role can take a position or a row number.
fn implicit_role(tag: &str, attrs: &[Attr], constant: Constant<'_>) -> Option<&'static str> {
    match tag {
        "li" => Some("listitem"),
        "article" => Some("article"),
        "option" => Some("option"),
        "table" => Some("table"),
        "tr" => Some("row"),
        "input" => {
            let kind = settled(attrs, "type", constant);
            matches!(kind.as_ref().and_then(text), Some(t) if t.eq_ignore_ascii_case("radio"))
                .then_some("radio")
        }
        _ => None,
    }
}

/// Whether the web writes this `button` or `link` as HTML's `<button>`: one
/// with neither an `href` nor a `windowKind`, either of which makes it an
/// `<a>` (host/web/src/element.rs, `element`).
fn html_button(tag: &str, attrs: &[Attr]) -> bool {
    matches!(tag, "button" | "link")
        && last(attrs, "href").is_none()
        && last(attrs, "windowKind").is_none()
}

/// Whether the web makes this element a `menuitem` inside a menu: a
/// `button` written as HTML's `<button>` whose role is its own
/// (host/web/src/roles.rs, `menu_item`). An `<a>` is one only when the web
/// host's URL policy finds that its `href` navigates, which the compiler
/// does not decide, so a link in a menu says `role="menuitem"` itself.
fn menu_button(tag: &str, attrs: &[Attr], constant: Constant<'_>) -> bool {
    tag == "button"
        && html_button(tag, attrs)
        && settled(attrs, "role", constant).is_none_or(|r| text(&r) == Some("button"))
}

/// The attribute `name` that applies: the last one written.
fn last<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Attr> {
    attrs.iter().rev().find(|a| a.name == name)
}

/// A value's text when it is a string literal, its type ascriptions aside.
fn text(e: &Expr) -> Option<&str> {
    match crate::controls::without_ascriptions(e) {
        Expr::Str(s, _) => Some(s),
        _ => None,
    }
}

/// The value of the attribute `name` that applies, as lowering reads it:
/// constant templates folded by `constant`, ascriptions removed.
fn settled(attrs: &[Attr], name: &str, constant: Constant<'_>) -> Option<Expr> {
    last(attrs, name).map(|a| crate::swipe_rows::swipe_name(a, constant))
}

/// Whether a `portal` may move the element: at least one arm can give a
/// non-empty destination (an empty string keeps it where it is declared).
fn moves(attrs: &[Attr], constant: Constant<'_>) -> bool {
    settled(attrs, "portal", constant).is_some_and(|p| !Names::of(&p).is_empty())
}

/// What is known of one result leaf of a name before it is computed.
enum Name {
    Whole(String),
    /// A template's text before its first `${}` and after its last; nothing
    /// of any other value.
    Ends(String, String),
}

/// What is known of all possible non-empty values of a name expression.
#[derive(Clone)]
enum Names {
    /// At least one branch is an unconstrained computed value.
    Any,
    /// Every branch is a literal or template; empty literals are dropped.
    OneOf(Rc<[Name]>),
}

/// A template part's text, when it is text.
fn part_text(p: &contract_syntax::TemplatePart) -> Option<&str> {
    match p {
        contract_syntax::TemplatePart::Text(t) => Some(t),
        contract_syntax::TemplatePart::Expr(_) => None,
    }
}

impl Name {
    fn of(e: &Expr) -> Name {
        match crate::controls::without_ascriptions(e) {
            Expr::Str(s, _) => Name::Whole(s.clone()),
            Expr::Template(parts, _) if parts.iter().all(|p| part_text(p).is_some()) => {
                Name::Whole(parts.iter().filter_map(part_text).collect())
            }
            Expr::Template(parts, _) => {
                let tail: Vec<_> = parts.iter().rev().map_while(part_text).collect();
                let head = parts.iter().map_while(part_text).collect();
                Name::Ends(head, tail.into_iter().rev().collect())
            }
            _ => Name::Ends(String::new(), String::new()),
        }
    }

    fn may_equal(&self, other: &Name) -> bool {
        match (self, other) {
            (Name::Whole(a), Name::Whole(b)) => !a.is_empty() && a == b,
            (Name::Whole(w), Name::Ends(head, tail)) | (Name::Ends(head, tail), Name::Whole(w)) => {
                !w.is_empty()
                    && w.len() >= head.len() + tail.len()
                    && w.starts_with(head.as_str())
                    && w.ends_with(tail.as_str())
            }
            (Name::Ends(h1, t1), Name::Ends(h2, t2)) => {
                (h1.starts_with(h2.as_str()) || h2.starts_with(h1.as_str()))
                    && (t1.ends_with(t2.as_str()) || t2.ends_with(t1.as_str()))
            }
        }
    }
}

impl Names {
    fn of(e: &Expr) -> Names {
        let mut out = Vec::new();
        for leaf in contract_checking::value_leaves(e) {
            match Name::of(leaf) {
                Name::Whole(s) if s.is_empty() => {}
                Name::Ends(ref h, ref t) if h.is_empty() && t.is_empty() => return Names::Any,
                n => out.push(n),
            }
        }
        Names::OneOf(out.into())
    }

    fn is_empty(&self) -> bool {
        matches!(self, Names::OneOf(names) if names.is_empty())
    }

    /// Whether two names may be equal at run time, as an `id` and the name a
    /// `swipeContent` or a `portal` gives are compared: an empty literal names
    /// nothing, and branches are compared pairwise by their literals and
    /// template ends.
    fn may_equal(&self, other: &Names) -> bool {
        if self.is_empty() || other.is_empty() {
            return false;
        }
        match (self, other) {
            (Names::Any, _) | (_, Names::Any) => true,
            (Names::OneOf(a), Names::OneOf(b)) => {
                a.iter().any(|x| b.iter().any(|y| x.may_equal(y)))
            }
        }
    }
}

/// The prop of a written ARIA position or count.
fn number_prop(a: &Attr) -> Option<PropId> {
    match crate::tags::attr(&a.name) {
        Some(crate::tags::AttrTarget::Prop(p)) if p.aria_number().is_some() => Some(p),
        _ => None,
    }
}

/// The roles under which a list whose role is `owner` may number a row's
/// swipe content.
fn swipe_roles(owner: &str) -> Roles {
    let items = match owner {
        "list" | "directory" => &[],
        owner => exact_kernel::props::list_item_roles(owner),
    };
    debug_assert!(items.iter().all(|r| SET_ITEM_ROLES.contains(r)));
    Roles::of(items)
}

/// What a `list virtualized=true` that writes this `role` may number: a
/// computed role may take the text of each of its arms when every arm is a
/// literal, and any role otherwise.
fn owner(role: Option<&Expr>) -> Owner {
    let numbered = |written: &str| applied(written).map_or(Roles::default(), swipe_roles);
    let words: Option<Vec<&str>> = match role {
        None => Some(vec!["list"]),
        Some(role) => contract_checking::value_leaves(role).map(text).collect(),
    };
    Owner(match words {
        Some(words) => words.into_iter().map(numbered).collect(),
        None => ARIA_ROLES.iter().map(|r| swipe_roles(r)).collect(),
    })
}

/// Where an element stands: where it is written, and also in the box its
/// `portal` may show it in.
fn stands(attrs: &[Attr], above: &Above, constant: Constant<'_>) -> Within {
    let here = above.within.clone();
    match settled(attrs, "portal", constant).map(|to| Names::of(&to)) {
        Some(to) if !to.is_empty() => Within::Moved(to, Rc::new(here)),
        _ => here,
    }
}

/// An element's role as the web reads it to choose what a virtualized row
/// numbers, when its `role` attribute takes `written` (`None` when absent):
/// a menu's plain button is a `menuitem`, and of the roles a tag implies only
/// a radio `input`'s and an `article`'s count (lists.js `rowRole` after
/// `writeMenuItemRole`, host/web/src/roles.rs `row_role`).
fn row_role_for(
    tag: &str,
    attrs: &[Attr],
    above: &Above,
    constant: Constant<'_>,
    written: Option<&str>,
) -> Option<&'static str> {
    if above.menu
        && tag == "button"
        && html_button(tag, attrs)
        && matches!(written, None | Some("button"))
    {
        return Some("menuitem");
    }
    match written {
        // An empty role is no role, as in HTML.
        Some(r) if !r.trim().is_empty() => applied(r),
        _ => match tag {
            "article" if !above.in_button => Some("article"),
            "input" => implicit_role(tag, attrs, constant),
            _ => None,
        },
    }
}

/// [`row_role_for`] the element's `role`, when the source settles it.
fn row_role(
    tag: &str,
    attrs: &[Attr],
    above: &Above,
    constant: Constant<'_>,
) -> Option<&'static str> {
    let role = settled(attrs, "role", constant);
    let written = match &role {
        None => None,
        Some(r) => Some(text(r)?),
    };
    row_role_for(tag, attrs, above, constant, written)
}

/// The set-item roles a row's root may have, one for each arm of its `role`;
/// `None` when an arm is computed or gives a role no list numbers.
fn root_roles(tag: &str, attrs: &[Attr], above: &Above, constant: Constant<'_>) -> Option<Roles> {
    let role = settled(attrs, "role", constant);
    let written: Vec<Option<&str>> = match &role {
        None => vec![None],
        Some(r) => contract_checking::value_leaves(r)
            .map(|leaf| text(leaf).map(Some))
            .collect::<Option<_>>()?,
    };
    written.into_iter().try_fold(Roles::default(), |set, w| {
        let bits = Roles::of(&[row_role_for(tag, attrs, above, constant, w)?]);
        (!bits.is_empty()).then_some(set | bits)
    })
}

/// Whether every value `e` may take is a string literal that `holds`.
fn every_literal(e: &Expr, holds: impl Fn(&str) -> bool) -> bool {
    let mut leaves = contract_checking::value_leaves(e).peekable();
    leaves.peek().is_some() && leaves.all(|leaf| text(leaf).is_some_and(&holds))
}

/// What the walk knows below the element `tag`, given what it knew above
/// it; `constant` folds the element's attributes as lowering does.
fn below(tag: &str, attrs: &[Attr], above: &Above, constant: Constant<'_>) -> Above {
    let role = settled(attrs, "role", constant);
    // A role that may be a nested item or is computed in any arm ends a menu,
    // as does a layer, a native item or a portal that may move the subtree
    // out of it (host/web/src/roles.rs `menu_for_children`).
    let item = |r: &Expr| !every_literal(r, |r| !r.starts_with("menuitem"));
    let ends = role.as_ref().is_some_and(item)
        || portal::popover(attrs) != Some(false)
        || matches!(tag, "dialog" | "button" | "link")
        || moves(attrs, constant);
    let virtualized = tag == "list"
        && settled(attrs, "virtualized", constant)
            .is_some_and(|v| matches!(v, Expr::Bool(true, _)));
    // The web looks for a row's swipe content among the root's descendants
    // that no nested row holds; a nested list's fixed content is one.
    let within = match &above.rows {
        Rows::Root(owner) => {
            let roles = owner.swiped(root_roles(tag, attrs, above, constant));
            match settled(attrs, "swipeContent", constant).map(|n| Names::of(&n)) {
                Some(name) if !name.is_empty() && !roles.is_empty() => {
                    Within::Row(Rc::new(SwipeRow { name, roles }))
                }
                _ => Within::Nothing,
            }
        }
        _ => stands(attrs, above, constant),
    };
    Above {
        menu: role
            .as_ref()
            .is_some_and(|r| every_literal(r, |r| r == "menu"))
            || (above.menu && !ends),
        rows: match virtualized {
            true => Rows::List(owner(role.as_ref())),
            false => Rows::Outside,
        },
        in_button: above.in_button || html_button(tag, attrs),
        within,
    }
}

/// The arm each `if` or `match` outside every `for` takes where some places
/// exist together, by the choice's site (`portal::Within::arms`).
type Arms = BTreeMap<Site, usize>;

/// `arms` with those `at` takes; `None` when `at` takes another arm of one,
/// so it cannot exist beside the places that take `arms`.
fn beside(arms: &Arms, at: &portal::Within<'_>) -> Option<Arms> {
    let mut joined = arms.clone();
    for &(site, arm) in at.arms() {
        if *joined.entry(site).or_insert(arm) != arm {
            return None;
        }
    }
    Some(joined)
}

/// The virtualized swipe row at the base of `w`, if any.
fn row_of(mut w: &Within) -> Option<&SwipeRow> {
    loop {
        match w {
            Within::Nothing => return None,
            Within::Row(row) => return Some(row),
            Within::Moved(_, here) => w = here,
        }
    }
}

/// The destination of each `portal` that may move content standing `w`.
fn moves_of(mut w: &Within) -> impl Iterator<Item = &Names> {
    std::iter::from_fn(move || match w {
        Within::Moved(to, here) => {
            w = here;
            Some(to)
        }
        Within::Nothing | Within::Row(_) => None,
    })
}

/// The destinations that stand in a row naming swipe content, or that a
/// `portal` may move into one that can, where both can exist together: no
/// other spends [`swiped`]'s entries.
fn reachable_destinations<'a>(boxes: Vec<Destination<'a>>) -> Vec<Destination<'a>> {
    let mut reach = vec![false; boxes.len()];
    let mut frontier = Vec::new();
    let mut remaining = Vec::new();
    for (i, b) in boxes.iter().enumerate() {
        if row_of(&b.inside).is_some() {
            reach[i] = true;
            frontier.push(i);
        } else {
            remaining.push(i);
        }
    }
    // Each destination enters `frontier` at most once.
    let mut steps = 0;
    while !frontier.is_empty() && !remaining.is_empty() {
        debug_assert!(steps < boxes.len());
        steps += 1;
        let mut next = Vec::new();
        remaining.retain(|&i| {
            let reaches = moves_of(&boxes[i].inside).any(|to| {
                frontier
                    .iter()
                    .any(|&j| to.may_equal(&boxes[j].id) && !boxes[i].lies.excludes(boxes[j].lies))
            });
            if reaches {
                reach[i] = true;
                next.push(i);
                false
            } else {
                true
            }
        });
        frontier = next;
    }
    boxes
        .into_iter()
        .enumerate()
        .filter_map(|(i, b)| reach[i].then_some(b))
        .collect()
}

/// The most entries into intermediate portal destinations [`swiped`] makes for
/// one element; past it, the element is taken as one a list may number, which
/// refuses its position.
const ENTRIES_MAX: usize = 4096;

/// Whether a list may number an element whose `id` is `id` and whose web row
/// role is `role`, as its row's swipe content, where the element stands
/// `within` and `lies` is its place as the portal rules read it: checking each
/// row it may stand in, through each reachable box a portal may show it in,
/// which stands as its own `inside` says. A path of portals holds only boxes
/// that can exist beside the element and each other. A box entered again with
/// the arms of an earlier entry, or more, can reach no more rows, so a cycle
/// of portals ends.
fn swiped(
    within: &Within,
    lies: &portal::Within<'_>,
    id: &Names,
    role: &str,
    boxes: &[Destination<'_>],
) -> bool {
    if row_of(within).is_some_and(|row| row.numbers(id).has(role)) {
        return true;
    }
    if !matches!(within, Within::Moved(..))
        || !boxes
            .iter()
            .any(|b| row_of(&b.inside).is_some_and(|row| row.numbers(id).has(role)))
    {
        return false;
    }
    let start = beside(&Arms::new(), lies).expect("a place takes one arm of each choice");
    let mut entered: Vec<Vec<Rc<Arms>>> = vec![Vec::new(); boxes.len()];
    let mut entries = 0;
    let mut pending = vec![(within, Rc::new(start))];
    while let Some((within, arms)) = pending.pop() {
        match within {
            Within::Nothing => {}
            Within::Row(row) => {
                if row.numbers(id).has(role) {
                    return true;
                }
            }
            Within::Moved(to, here) => {
                pending.push((here, arms.clone()));
                for (i, to_box) in boxes.iter().enumerate() {
                    if !to.may_equal(&to_box.id) {
                        continue;
                    }
                    let Some(joined) = beside(&arms, to_box.lies) else {
                        continue;
                    };
                    if let Within::Row(row) = &to_box.inside {
                        if row.numbers(id).has(role) {
                            return true;
                        }
                        continue;
                    }
                    let covered =
                        |seen: &Rc<Arms>| seen.iter().all(|(s, a)| joined.get(s) == Some(a));
                    if entered[i].iter().any(covered) {
                        continue;
                    }
                    if entries == ENTRIES_MAX {
                        return true;
                    }
                    entries += 1;
                    let joined = Rc::new(joined);
                    entered[i].push(joined.clone());
                    pending.push((&to_box.inside, joined));
                }
            }
        }
    }
    false
}

fn aria_numbers(l: &Lowerer<'_>) -> AuthoredNumbers {
    let checking = contract_checking::Checking::new(l.checked);
    let places = portal::places(&checking.expanded());
    let lies: BTreeMap<Site, &portal::Within<'_>> =
        (places.iter()).map(|(v, at)| (v.site(), at)).collect();
    let start = Above {
        menu: false,
        rows: Rows::Outside,
        in_button: false,
        within: Within::Nothing,
    };
    let walk: Vec<_> = (checking.expanded())
        .scoped_with(start, |v, scope, above, _| {
            let Some((tag, _, attrs)) = v.element() else {
                let rows = match &above.rows {
                    Rows::List(owner) if v.repetition().is_some() => Rows::Root(owner.clone()),
                    _ => Rows::Outside,
                };
                return Above {
                    rows,
                    ..above.clone()
                };
            };
            let constants = l.constants(scope);
            below(tag, attrs, above, &|e, s| constants.template_constant(e, s))
        })
        .collect();
    let lies_at = |v: &contract_checking::Visit<'_>| {
        *(lies.get(&v.site())).expect("the portal walk passes every node the scoped walk does")
    };
    let mut boxes = Vec::new();
    for (v, scope, above) in &walk {
        let Some((tag, _, attrs)) = v.element() else {
            continue;
        };
        let constants = l.constants(scope);
        let constant = |e: &Expr, s| constants.template_constant(e, s);
        let Some(id) = settled(attrs, "id", &constant)
            .map(|e| Names::of(&e))
            .filter(|n| !n.is_empty())
        else {
            continue;
        };
        if portal::receives(tag, attrs, lies_at(v)) != Some(false) {
            let inside = below(tag, attrs, above, &constant).within;
            if !matches!(inside, Within::Nothing) {
                boxes.push(Destination {
                    id,
                    inside,
                    lies: lies_at(v),
                });
            }
        }
    }
    let boxes = reachable_destinations(boxes);
    let mut numbers = AuthoredNumbers::default();
    for (v, scope, above) in &walk {
        let (Some((tag, _, attrs)), Some(instance)) = (v.element(), v.instance()) else {
            continue;
        };
        let written: Vec<Span> = (attrs.iter())
            .filter(|a| number_prop(a).is_some())
            .map(|a| a.span)
            .collect();
        if written.is_empty() {
            continue;
        }
        numbers.written.extend(written);
        let constants = l.constants(scope);
        let constant = |e: &Expr, s| constants.template_constant(e, s);
        // The list reads the role the web gives it, not one its tag implies.
        let swiped = match (
            settled(attrs, "id", &constant)
                .map(|e| Names::of(&e))
                .filter(|n| !n.is_empty()),
            row_role(tag, attrs, above, &constant),
        ) {
            (Some(id), Some(role)) => swiped(
                &stands(attrs, above, &constant),
                lies_at(v),
                &id,
                role,
                &boxes,
            ),
            _ => false,
        };
        let place = Place {
            // Its own portal may move it out of a menu; one above it ended the menu.
            in_menu: above.menu && !moves(attrs, &constant),
            row_root: matches!(above.rows, Rows::Root(_)),
            swiped,
            in_button: above.in_button,
        };
        // A slot's fill placed twice is one identity in two places: a list's
        // row or in a button if either place is, and in a menu only if both are.
        let entry = numbers.places.entry((v.span(), instance)).or_insert(place);
        entry.in_menu &= place.in_menu;
        entry.row_root |= place.row_root;
        entry.swiped |= place.swiped;
        entry.in_button |= place.in_button;
    }
    numbers
}

pub(crate) fn check_aria_number_value(prop: PropId, attr: &Attr) -> Result<(), LowerError> {
    let Some((name, min)) = prop.aria_number() else {
        return Ok(());
    };
    let (max, range) = (i32::MAX, f64::from(min)..=f64::from(i32::MAX));
    for v in contract_checking::value_leaves(&attr.value) {
        let at = [v.span(), attr.span][usize::from(std::ptr::eq(v, &attr.value))];
        if let Some(n) = super::values::numeric_literal(v) {
            if !n.is_finite() || n.fract() != 0.0 || !range.contains(&n) {
                let why = match (prop, n) {
                    (PropId::AccessibilityRowCount, -1.0) => {
                        " (ARIA's unknown count, which UIKit's and AppKit's row counts cannot say)"
                    }
                    _ => "",
                };
                let msg =
                    format!("`{name}` takes a whole number from {min} to {max}; given {n}{why}");
                return err("lower-attr-value", msg, at);
            }
        } else if let Some(ty) = match v {
            Expr::Str(..) | Expr::Template(..) => Some("string"),
            Expr::Bool(..) => Some("bool"),
            Expr::None(..) | Expr::Some(..) => Some("option"),
            Expr::List(..) => Some("list"),
            _ => None,
        } {
            let msg = format!("`{name}` takes a whole number; this expression is `{ty}`");
            return err("lower-attr-type", msg, at);
        }
    }
    Ok(())
}

/// The refusal of `a`, a written ARIA position or count, on the element
/// `tag` with attributes `attrs` (after expansion) at `element`, its span
/// and instance; `None` for an attribute that is neither, or that holds.
pub(crate) fn number_refusal(
    l: &Lowerer<'_>,
    tag: &str,
    attrs: &[Attr],
    element: (Span, u32),
    a: &Attr,
) -> Option<LowerError> {
    let p = number_prop(a)?;
    let (name, _) = p.aria_number()?;
    let refuse = |id, message: String| err::<()>(id, message, a.span).err();
    // The roles that take it and, for a row number, the tag that takes it.
    let (roles, table): (&[&str], _) = match p {
        PropId::AccessibilityRowCount => (&["table", "grid", "treegrid"], Some("table")),
        PropId::AccessibilityRowIndex => (&["row"], Some("tr")),
        _ => (&SET_ITEM_ROLES, None),
    };
    let host = match l.profile {
        Profile::Terminal => Some((
            "terminal",
            "the terminal has no accessibility tree to report a written position or count; put it in the text",
        )),
        Profile::Watch => Some((
            "watchOS",
            "the watch driver does not report written ARIA positions or row counts; put it in the label text",
        )),
        Profile::Web => None,
    };
    if let Some((host, fallback)) = host {
        let why = p.aria_number_refusal(Some(tag)).unwrap_or(fallback);
        let id = ["lower-set-position-host", "lower-row-number-host"][usize::from(table.is_some())];
        return refuse(id, format!("`{name}` is refused on {host}: {why}"));
    }
    let numbers = l.aria_numbers.get_or_init(|| aria_numbers(l));
    // One a class carries is refused as a `style`'s.
    if !numbers.written.contains(&a.span) {
        debug_assert!(l.errors.iter().any(|e| e.span == a.span));
        return None;
    }
    let Some(place) = numbers.places.get(&element) else {
        unreachable!("the expanded view holds each element that writes one");
    };
    let virtualized = |why| {
        let msg = format!("`{name}` is refused here: a `list virtualized=true` numbers its own rows, and {why}; remove it");
        refuse("lower-set-position-virtualized", msg)
    };
    if table.is_none() && place.row_root {
        return virtualized("this is a row's root");
    }
    // Lowering has folded `attrs`' constant templates.
    let folded: Constant<'_> = &|_, _| None;
    let spans = place.in_button && matches!(tag, "li" | "article");
    let implicit = implicit_role(tag, attrs, folded).filter(|_| !spans);
    // An empty role is no role, as in HTML, and leaves the tag's.
    let role = match last(attrs, "role").map(|r| text(&r.value)) {
        None => implicit,
        Some(Some(s)) if s.trim().is_empty() => implicit,
        Some(Some(s)) => applied(s),
        Some(None) => None,
    };
    let role = match place.in_menu && menu_button(tag, attrs, folded) {
        true => Some("menuitem"),
        false => role,
    };
    if table.is_none() && place.swiped {
        return virtualized(
            "this may be the element a row's `swipeContent` names, with a role the list numbers",
        );
    }
    if !role.is_some_and(|r| roles.contains(&r)) {
        let (id, msg) = match table {
            None => ("lower-set-position-role", format!("`{name}` is admitted only on an element whose role takes it: a literal `role` of {}; an `li`, `article`, `option`, `tr` or `input type=\"radio\"` that writes none; or a `button` without an `href` that writes none, in a literal `role=\"menu\"` and not moved by a `portal`. Any other menu item, a `link` included, writes `role=\"menuitem\"`", words(roles))),
            Some(table) => ("lower-row-number-role", format!("`{name}` is admitted only on a `{table}` or an element with a literal `role` of {}", words(roles))),
        };
        return refuse(id, msg);
    }
    check_aria_number_value(p, a).err()
}

/// The WAI-ARIA 1.3 roles that take `aria-multiselectable`.
const MULTISELECTABLE_ROLES: [&str; 5] = ["listbox", "tree", "grid", "treegrid", "tablist"];

/// The WAI-ARIA 1.3 roles that take `aria-readonly`.
const READONLY_ROLES: [&str; 14] = [
    "checkbox",
    "columnheader",
    "combobox",
    "grid",
    "gridcell",
    "listbox",
    "radiogroup",
    "rowheader",
    "searchbox",
    "slider",
    "spinbutton",
    "switch",
    "textbox",
    "treegrid",
];

/// Whether `name` is present in `attrs` and not a literal empty/whitespace string.
fn has_non_empty_attr(attrs: &[Attr], name: &str) -> bool {
    last(attrs, name).is_some_and(|a| {
        !matches!(crate::controls::without_ascriptions(&a.value), Expr::Str(s, _) if s.trim().is_empty())
    })
}

/// Whether `tag` with `attrs` has a concrete HTML-AAM implicit role (other than
/// `generic`, `none` or `presentation`).
fn has_implicit_semantic_role(tag: &str, attrs: &[Attr]) -> bool {
    let named = || {
        has_non_empty_attr(attrs, "aria-label")
            || has_non_empty_attr(attrs, "aria-labelledby")
            || has_non_empty_attr(attrs, "title")
    };
    match tag {
        "main" | "header" | "nav" | "footer" | "article" | "aside" | "dialog" | "hr" | "p"
        | "strong" | "em" | "blockquote" | "ul" | "ol" | "list" | "li" | "time" | "button"
        | "link" | "textarea" | "input" | "select" | "option" | "progress" | "svg" | "table"
        | "caption" | "thead" | "tbody" | "tfoot" | "tr" | "th" | "td" | "dt" | "dd" => true,
        // HTML-AAM: `<section>` is a `region` only when named; otherwise `generic`.
        "section" => named(),
        // HTML-AAM: `<img>` is `img` unless decorative (`alt=""` with no other accessible name).
        "image" => {
            last(attrs, "alt").is_none_or(|a| {
                !matches!(crate::controls::without_ascriptions(&a.value), Expr::Str(s, _) if s.is_empty())
            }) || named()
        }
        _ => false,
    }
}

/// Literal value checks for `aria-roledescription` (shared with unused-component lint).
pub(crate) fn check_aria_state_value(prop: PropId, a: &Attr) -> Result<(), LowerError> {
    if prop != PropId::AccessibilityRoleDescription {
        return Ok(());
    }
    if every_literal(&a.value, |s| s.trim().is_empty()) {
        return err(
            "lower-attr-value",
            "`aria-roledescription` takes a non-empty string",
            a.span,
        );
    }
    for leaf in contract_checking::value_leaves(&a.value) {
        if let Expr::Str(s, sp) = crate::controls::without_ascriptions(leaf) {
            if !s.is_empty() && s.trim().is_empty() {
                let at = [*sp, a.span][usize::from(std::ptr::eq(leaf, &a.value))];
                return err(
                    "lower-attr-value",
                    "`aria-roledescription` takes a non-empty string (whitespace alone is ignored by assistive technology)",
                    at,
                );
            }
        }
    }
    Ok(())
}

/// Role and literal-value refusals for `aria-checked="mixed"`, `aria-multiselectable`,
/// `aria-readonly` and `aria-roledescription` on an expanded element.
pub(crate) fn aria_state_refusal(
    tag: &str,
    input_switch: bool,
    attrs: &[Attr],
    a: &Attr,
) -> Option<LowerError> {
    let folded: Constant<'_> = &|_, _| None;
    match a.name.as_str() {
        "aria-checked" => {
            let mixed_span = contract_checking::value_leaves(&a.value).find_map(|leaf| {
                matches!(crate::controls::without_ascriptions(leaf), Expr::Str(s, _) if s == "mixed")
                    .then(|| [leaf.span(), a.span][usize::from(std::ptr::eq(leaf, &a.value))])
            })?;
            let implicit_binary = || -> Option<&'static str> {
                if tag != "input" {
                    return None;
                }
                let kind = settled(attrs, "type", folded);
                let t = kind.as_ref().and_then(text)?;
                if t.eq_ignore_ascii_case("radio") {
                    Some("radio")
                } else if t.eq_ignore_ascii_case("checkbox") && input_switch {
                    Some("switch")
                } else {
                    None
                }
            };
            let forbidden = match last(attrs, "role") {
                None => implicit_binary(),
                Some(r) => contract_checking::value_leaves(&r.value).find_map(|leaf| {
                    let s = text(leaf)?;
                    if s.trim().is_empty() {
                        return implicit_binary();
                    }
                    applied(s).filter(|r| matches!(*r, "radio" | "menuitemradio" | "switch"))
                }),
            }?;
            err::<()>(
                "lower-attr-value",
                format!(
                    "`aria-checked=\"mixed\"` is refused on `{forbidden}`: a `{forbidden}` takes only `true` or `false`"
                ),
                mixed_span,
            )
            .err()
        }
        "aria-multiselectable" => {
            let ok = last(attrs, "role").is_some_and(|r| {
                every_literal(&r.value, |s| {
                    applied(s).is_some_and(|role| MULTISELECTABLE_ROLES.contains(&role))
                })
            });
            (!ok).then(|| {
                LowerError {
                    id: "lower-aria-role",
                    message: format!(
                        "`aria-multiselectable` is admitted only on an element with a literal `role` of {}",
                        words(&MULTISELECTABLE_ROLES)
                    ),
                    span: a.span,
                }
            })
        }
        "aria-readonly" => {
            if matches!(tag, "input" | "textarea") {
                return Some(LowerError {
                    id: "lower-aria-role",
                    message: format!(
                        "`aria-readonly` is refused on `{tag}`: write HTML's `readonly` instead"
                    ),
                    span: a.span,
                });
            }
            let implicit = matches!(tag, "select" | "th");
            let ok = match last(attrs, "role") {
                None => implicit,
                Some(r) => every_literal(&r.value, |s| {
                    if s.trim().is_empty() {
                        implicit
                    } else {
                        applied(s).is_some_and(|role| READONLY_ROLES.contains(&role))
                    }
                }),
            };
            (!ok).then(|| LowerError {
                id: "lower-aria-role",
                message: format!(
                    "`aria-readonly` is admitted only on a `select`, a `th`, or an element with a literal `role` of {}; on `input` and `textarea` write `readonly`",
                    words(&READONLY_ROLES)
                ),
                span: a.span,
            })
        }
        "aria-roledescription" => {
            let implicit = has_implicit_semantic_role(tag, attrs);
            let has_role = match last(attrs, "role") {
                None => implicit,
                Some(r) => every_literal(&r.value, |s| {
                    if s.trim().is_empty() {
                        implicit
                    } else {
                        applied(s).is_some_and(|role| {
                            !matches!(role, "none" | "presentation" | "generic")
                        })
                    }
                }),
            };
            if !has_role {
                return Some(LowerError {
                    id: "lower-aria-role",
                    message: "`aria-roledescription` is admitted only on an element that has a semantic role: an element with a literal `role` other than `none`, `presentation` or `generic`, or a semantic HTML tag (a `section` needs `aria-label`, `aria-labelledby` or `title`; a decorative `image` with `alt=\"\"` has no role)".into(),
                    span: a.span,
                });
            }
            check_aria_state_value(PropId::AccessibilityRoleDescription, a).err()
        }
        _ => None,
    }
}

/// `a`, `b` or `c`, each in backticks.
fn words(roles: &[&str]) -> String {
    let quoted: Vec<_> = roles.iter().map(|r| format!("`{r}`")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

pub(crate) fn check(value: &Expr) -> Result<(), LowerError> {
    for value in contract_checking::value_leaves(value) {
        check_leaf(value)?;
    }
    Ok(())
}

/// The role that applies to a written `role` (WAI-ARIA 1.3 §5.4: the first
/// token that names a concrete role, matched ASCII case-insensitively, as the
/// web host's `role_is` reads one), in ARIA's own spelling.
pub(crate) fn applied(written: &str) -> Option<&'static str> {
    written.split_ascii_whitespace().find_map(|token| {
        ARIA_ROLES
            .iter()
            .find(|role| role.eq_ignore_ascii_case(token))
            .copied()
    })
}

fn check_leaf(value: &Expr) -> Result<(), LowerError> {
    match value {
        Expr::Str(text, span) => {
            let known = |word: &str| {
                ARIA_ROLES
                    .iter()
                    .any(|role| role.eq_ignore_ascii_case(word))
            };
            // An empty role is no role, as in HTML: one arm of a computed role.
            if text.trim().is_empty() || text.split_ascii_whitespace().any(known) {
                return Ok(());
            }
            const ABSTRACT: &[&str] = &[
                "command",
                "composite",
                "input",
                "landmark",
                "range",
                "roletype",
                "section",
                "sectionhead",
                "select",
                "structure",
                "widget",
                "window",
            ];
            if let Some(role) = text
                .split_ascii_whitespace()
                .find(|word| ABSTRACT.iter().any(|role| role.eq_ignore_ascii_case(word)))
            {
                return err("lower-unknown-role", format!("`role=\"{text}\"`: `{role}` is an abstract role; ARIA forbids authors to write an abstract role"), *span);
            }
            let lower = text.to_ascii_lowercase();
            let hint = spelling::similar_in(lower.split_ascii_whitespace(), |word| {
                ARIA_ROLES.contains(&word)
            })
            .map(|role| format!("; did you mean `{role}`?"))
            .unwrap_or_default();
            err(
                "lower-unknown-role",
                format!("`role=\"{text}\"` has no concrete ARIA role{hint}"),
                *span,
            )
        }
        _ => Ok(()),
    }
}
