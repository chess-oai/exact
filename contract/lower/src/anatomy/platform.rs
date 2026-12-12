//! `lower-library-platform` (LLP 1139 D6): nothing in a library package
//! reads the host it runs on. A resource of `exactDelivery` or
//! `exactSurface`; and `exactViewport`'s `displayMode`, read from the
//! viewport wherever the package carries it: an alias (a derive, a state
//! an action assigns, a `let` in its own scope), a choice, an action's or a
//! `fn`'s parameter (a `fn` that returns its argument, or passes it on, as
//! well), an inject whose nearest supplier in the package, a `provide`
//! line or a `slot` line, supplies it, and the parameter of the action
//! that a call of an inject passes it to. A prop's `displayMode` is the
//! app's data, never the host's; an inject the package doesn't supply is
//! the deferred limit (QUEUE).

use crate::LowerError;
use contract_syntax::{Binding, Component, Expr, File, Node, Param, Span, Stmt, TypeExpr};
use contract_types::{Ty, Types};
use std::collections::BTreeSet;

/// The host sources a library may not read (D6).
const HOST: [&str; 3] = ["exactDelivery", "exactSurface", "exactCanvasPerformance"];

/// Each host read in the components of `file` that are a library
/// package's (`lower-library-platform`), `types` none beside a type
/// refusal.
pub(crate) fn check(file: &File, types: Option<&Types>) -> Vec<LowerError> {
    let reach = &Reach::new(file, types);
    let fns = summaries(file);
    let components = &reach.members[..];
    let scan = Scan {
        fns: &fns,
        dead: &reach.discarded,
    };
    let supplied: Vec<_> = (0..components.len()).map(|i| reach.suppliers(i)).collect();
    // A call hands the viewport only to an action's parameter of its shape,
    // so the viewport is followed once for each shape it is read as.
    let mut shapes: Vec<Option<&str>> = (components.iter().flat_map(|(c, _)| &c.resources))
        .filter(|r| r.source == "exactViewport")
        .map(|r| named(&r.shape))
        .collect();
    shapes.sort_unstable();
    shapes.dedup();
    let mut reads: Vec<Vec<Span>> = vec![Vec::new(); components.len()];
    for shape in shapes {
        let helds = taint(&scan, reach, &supplied, shape);
        for (i, (c, _)) in components.iter().enumerate() {
            let mut found = Found::default();
            visit(&scan, c, &helds[i].0, &helds[i].1, &mut found);
            reads[i].extend(found.reads);
        }
    }
    let mut out = Vec::new();
    for (i, (c, _)) in components.iter().enumerate() {
        let comp = &c.name;
        let refuse = |what: String, span: Span| {
            LowerError {
            id: "lower-library-platform",
            message: format!("{what} in `{comp}` reads the host a library runs on: a library never forks per OS; read dimensions, media preferences, page facts or capabilities instead (LLP 1139 D6)"),
            span,
        }
        };
        for r in c
            .resources
            .iter()
            .filter(|r| HOST.contains(&r.source.as_str()))
        {
            out.push(refuse(
                format!("the resource `{}` of `{}`", r.name, r.source),
                r.span,
            ));
        }
        let mut spans = std::mem::take(&mut reads[i]);
        spans.sort_by_key(|s| (s.source_id, s.line, s.col));
        spans.dedup();
        out.extend(
            spans
                .into_iter()
                .map(|s| refuse("`displayMode` of `exactViewport`".into(), s)),
        );
    }
    out
}

/// What each component holds the viewport read as `shape` in, to a fixed
/// point over the package's lines: an inject holds it when a line that
/// supplies it does, and an action's parameter when a call [`relay`]s it.
fn taint(
    scan: &Scan,
    reach: &Reach,
    supplied: &[Vec<Vec<Supplier>>],
    shape: Option<&str>,
) -> Vec<Held> {
    let components = &reach.members[..];
    let mut injected: Vec<(usize, String)> = Vec::new();
    let mut called: Vec<(usize, String, usize)> = Vec::new();
    loop {
        let helds: Vec<Held> = components
            .iter()
            .enumerate()
            .map(|(i, (c, _))| held(scan, c, shape, &injected, &called, i))
            .collect();
        let mut injects = Vec::new();
        for (i, (c, _)) in components.iter().enumerate() {
            for (p, lines) in c.injects.iter().zip(&supplied[i]) {
                // A `slot` line of this shape into an inject of another is
                // `type-provide`, which `fits` cannot ask beside a type
                // refusal.
                let fits = |s: &Supplier| !s.slot || holds(p.ty.as_ref(), shape);
                let reached = |s: &Supplier| scan.viewport(&s.line.expr, &helds[s.at].0);
                if lines.iter().any(|s| fits(s) && reached(s)) {
                    injects.push((i, p.name.clone()));
                }
            }
        }
        let calls = relay(reach, supplied, &helds, shape);
        debug_assert!(
            injected.iter().all(|x| injects.contains(x))
                && called.iter().all(|x| calls.contains(x)),
            "the walk only adds"
        );
        if injects == injected && calls == called {
            break helds;
        }
        (injected, called) = (injects, calls);
    }
}

/// Each action's parameter that a call of an inject passing the viewport
/// reaches through the lines that supply the inject ([`callee`]), where
/// the parameter holds `shape` (else `type-argument`).
fn relay(
    reach: &Reach,
    supplied: &[Vec<Vec<Supplier>>],
    helds: &[Held],
    shape: Option<&str>,
) -> Vec<(usize, String, usize)> {
    let components = &reach.members[..];
    // A line only adds arguments, so one at or past the most parameters an
    // action takes reaches none: `seen` holds at most each inject at each
    // index below that, either way.
    let actions = components.iter().flat_map(|(c, _)| &c.actions);
    let arity = actions.map(|a| a.params.len()).max().unwrap_or(0);
    let mut todo: Vec<(usize, &str, usize)> = (helds.iter().enumerate())
        .flat_map(|(i, held)| held.1.iter().map(move |(n, k)| (i, n.as_str(), *k)))
        .collect();
    let (mut seen, mut out) = (Vec::new(), Vec::new());
    while let Some(call @ (i, name, k)) = todo.pop() {
        let Some(p) = components[i].0.injects.iter().position(|p| p.name == name) else {
            continue;
        };
        if seen.contains(&call) {
            continue;
        }
        seen.push(call);
        for s in &supplied[i][p] {
            let (c, theirs) = components[s.at];
            debug_assert_eq!(theirs, components[i].1, "a line of its own package");
            let Some((name, k)) = callee(c, &s.line.expr, k, 0).filter(|c| c.1 < arity) else {
                continue;
            };
            let takes = |p: &Param| holds(p.ty.as_ref(), shape);
            let action = c.actions.iter().find(|a| a.name == name);
            if c.injects.iter().any(|p| p.name == name) {
                todo.push((s.at, name, k));
            } else if action.is_some_and(|a| a.params.get(k).is_some_and(takes)) {
                out.push((s.at, name.to_owned(), k));
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// What a walk of a component finds: each read, each state an action
/// assigns the viewport, each action's or inject's parameter a call passes
/// it.
#[derive(Default)]
struct Found {
    reads: Vec<Span>,
    states: Vec<String>,
    params: Vec<(String, usize)>,
}

/// Walk all of `c`'s expressions with `held` the names holding the
/// viewport, each action's tainted parameters `params` added to its own.
fn visit(scan: &Scan, c: &Component, held: &[String], params: &[(String, usize)], f: &mut Found) {
    let callees: Vec<&str> = (c.actions.iter().map(|a| a.name.as_str()))
        .chain(c.injects.iter().map(|p| p.name.as_str()))
        .collect();
    let mut cx = Cx {
        scan,
        callees: &callees,
        found: f,
    };
    cx.nodes(&c.view, held);
    for e in c
        .states
        .iter()
        .chain(&c.derives)
        .chain(&c.provides)
        .chain(&c.exposes)
        .map(|b| &b.expr)
        .chain(c.resources.iter().flat_map(|r| &r.args))
    {
        cx.expr(e, held);
    }
    for q in &c.sequences {
        let options = q.options.iter().map(|(_, e, _)| e);
        for e in q
            .gate
            .iter()
            .chain(&q.key)
            .chain([&q.tracks])
            .chain(options)
        {
            cx.expr(e, held);
        }
    }
    for t in &c.tasks {
        for e in t
            .gate
            .iter()
            .chain(&t.key)
            .chain(std::iter::once(&t.timer.0))
        {
            cx.expr(e, held);
        }
    }
    for a in &c.actions {
        let mut own = held.to_vec();
        for (i, p) in a.params.iter().enumerate() {
            if params.contains(&(a.name.clone(), i)) {
                own.push(p.name.clone());
            } else {
                own.retain(|h| *h != p.name);
            }
        }
        cx.stmts(&a.body, own);
    }
}

/// The names in component `i` (`c`) that hold the viewport read as
/// `shape`: its `exactViewport` resources of that shape, its injects in
/// `injected`, and, to a fixed point, a derive or state whose value is one,
/// a state an action assigns one, and an action's or an inject's parameter
/// a call passes one, each of `called`'s for `i` too (kept per action).
fn held(
    scan: &Scan,
    c: &Component,
    shape: Option<&str>,
    injected: &[(usize, String)],
    called: &[(usize, String, usize)],
    i: usize,
) -> Held {
    let base: Vec<String> = c
        .resources
        .iter()
        .filter(|r| r.source == "exactViewport" && named(&r.shape) == shape)
        .map(|r| r.name.clone())
        .chain(
            injected
                .iter()
                .filter(|(j, _)| *j == i)
                .map(|(_, n)| n.clone()),
        )
        .collect();
    let mut held = base;
    let mut params: Vec<(String, usize)> = (called.iter())
        .filter(|(j, ..)| *j == i)
        .map(|(_, action, k)| (action.clone(), *k))
        .collect();
    loop {
        let before = (held.len(), params.len());
        for b in c.states.iter().chain(&c.derives) {
            if !held.contains(&b.name) && scan.viewport(&b.expr, &held) {
                held.push(b.name.clone());
            }
        }
        let mut found = Found::default();
        visit(scan, c, &held, &params, &mut found);
        for s in found.states {
            if !held.contains(&s) {
                held.push(s);
            }
        }
        for p in found.params {
            if !params.contains(&p) {
                params.push(p);
            }
        }
        if (held.len(), params.len()) == before {
            break;
        }
    }
    (held, params)
}

/// The names a component holds the viewport in, and each action's or
/// inject's parameter a call passes it (`(name, index)`).
type Held = (Vec<String>, Vec<(String, usize)>);

/// The name of shape `t`, when it is one.
fn named(t: &TypeExpr) -> Option<&str> {
    match t {
        TypeExpr::Named(n, _) => Some(n),
        _ => None,
    }
}

/// Whether a parameter of type `ty` takes the viewport read as `shape`: an
/// untyped one does, one of that shape (any, where no name says the shape),
/// or an option of one. Shapes are nominal.
fn holds(ty: Option<&TypeExpr>, shape: Option<&str>) -> bool {
    match ty {
        None => true,
        Some(TypeExpr::Named(n, _)) => shape.is_none_or(|s| s == n),
        Some(TypeExpr::Option(inner, _)) => holds(Some(inner), shape),
        Some(TypeExpr::Enum(..) | TypeExpr::List(..)) => false,
    }
}

/// What a call of `e`, a line's value in component `c`, passing the
/// viewport as argument `k` runs: each action or inject it names, itself or
/// through `c`'s derives, with the argument's index there, after those it
/// curries. The checker refuses any other action value.
fn callee<'c>(c: &'c Component, e: &'c Expr, k: usize, depth: usize) -> Option<(&'c str, usize)> {
    let (name, k) = match e {
        Expr::Ident(name, _) => (name, k),
        Expr::Call(name, curried, _) => (name, curried.len() + k),
        Expr::Typed(inner, ..) => return callee(c, inner, k, depth),
        _ => return None,
    };
    // The checker refuses a cycle of derives; `depth` bounds one anyway.
    match c.derives.iter().find(|d| d.name == *name) {
        Some(d) if depth < c.derives.len() => callee(c, &d.expr, k, depth + 1),
        Some(_) => None,
        None => Some((name, k)),
    }
}

/// A component of any package (whether or not that package ships a design),
/// with its package name and its index in [`Reach::members`] when it is a
/// library package's.
struct PackageComponent<'f> {
    component: &'f Component,
    package: &'f str,
    member: Option<usize>,
}

/// A file's library components, each with its package, and what decides
/// which `slot` lines reach them.
struct Reach<'f> {
    members: Vec<(&'f Component, &'f str)>,
    /// Every package component in the file, so supplier walks cross packages
    /// that ship no design.
    packages: Vec<PackageComponent<'f>>,
    /// Index in `packages` for each entry in `members`.
    member_pkg: Vec<usize>,
    /// Whether the app may write each entry of `packages` in a fill: one its
    /// package exports (LLP 1139 D0), or one a component outside its package
    /// writes (an `exports` subpath reaches it).
    writable: Vec<bool>,
    /// The components whose views never render a use's fill.
    discarded: BTreeSet<String>,
    /// The types a `slot` line is asked for; none beside a type refusal,
    /// where [`taint`] asks only its inject's written shape.
    typed: Option<(&'f File, &'f Types)>,
}

impl<'f> Reach<'f> {
    fn new(file: &'f File, types: Option<&'f Types>) -> Self {
        let members = super::members(file);
        let mut packages = Vec::new();
        let mut member_pkg = vec![0; members.len()];
        for c in &file.components {
            if let Some(mi) = members.iter().position(|(m, _)| std::ptr::eq(*m, c)) {
                member_pkg[mi] = packages.len();
                packages.push(PackageComponent {
                    component: c,
                    package: members[mi].1,
                    member: Some(mi),
                });
            } else if let Some(package) = c.params.package.as_deref() {
                packages.push(PackageComponent {
                    component: c,
                    package,
                    member: None,
                });
            }
        }
        // Only a `slot` line reaches a part the app writes, so with none
        // nothing walks the views.
        let slots = packages.iter().any(|p| !p.component.exposes.is_empty());
        let package = |name: &str| {
            packages
                .iter()
                .find(|p| p.component.name == name)
                .map(|p| p.package)
        };
        let written: Vec<(&str, Option<&str>)> = (file.components.iter().filter(|_| slots))
            .flat_map(|c| {
                let by = package(&c.name);
                uses(&c.view, |_| None::<()>, |_| false)
                    .into_iter()
                    .map(move |(used, _)| (used, by))
            })
            .collect();
        let writable = (packages.iter())
            .map(|p| {
                let c = p.component;
                let exported = c.params.identity.as_ref();
                exported.is_some_and(|id| file.library.contains(id))
                    || (written.iter()).any(|(used, by)| *used == c.name && *by != Some(p.package))
            })
            .collect();
        let discarded = if members.is_empty() {
            BTreeSet::new()
        } else {
            contract_syntax::inline::discarded_slots(file)
        };
        let typed = types.map(|t| (file, t));
        Reach {
            members,
            packages,
            member_pkg,
            writable,
            discarded,
            typed,
        }
    }

    /// Each line of member `i`'s package that may supply each of its
    /// injects, a `slot` line only where its group renders its fill and
    /// the line's type is the inject's, as the checker asks of it
    /// (`type-provide`; it judges an action where it is called).
    fn suppliers(&self, i: usize) -> Vec<Vec<Supplier<'f>>> {
        let (part, package) = self.members[i];
        let fits = |s: &Supplier, j: usize| {
            let group = self.members[s.at].0;
            !self.discarded.contains(&group.name)
                && self.typed.is_none_or(|(file, types)| {
                    let at = |c| {
                        (file.components.iter().position(|k| std::ptr::eq(k, c))).expect("a member")
                    };
                    let want = &types.components[at(part)].props[part.props.len() + j];
                    let scope = types.component_scope(group, &types.components[at(group)]);
                    match contract_types::infer(&s.line.expr, &scope, &types.shapes) {
                        Ok(got) => contract_types::can_unify(want, &got),
                        Err(_) => matches!(want, Ty::Action(_)),
                    }
                })
        };
        (part.injects.iter().enumerate())
            .map(|(j, p)| {
                let mut lines = self.supplying(self.member_pkg[i], &p.name, &mut Vec::new());
                lines.retain(|s| self.members[s.at].1 == package && (!s.slot || fits(s, j)));
                lines
            })
            .collect()
    }

    /// Each line that may supply inject `name` of package component `pkg`, of
    /// any package: its nearest supplier on each path a use of it takes (LLP
    /// 1006 §2). A use in the fill of a component whose `slot` lists `name`
    /// reads the innermost such line; any other use reads its writer's
    /// `provide` line, or what supplies its writer (`seen` ends a cycle).
    /// The path passes through every package's components (including packages
    /// without a design), and skips a use in a fill that is never rendered.
    /// The app may write a `writable` component in the fill of a `writable`
    /// group, so that group's line may supply it too.
    fn supplying(&self, pkg: usize, name: &str, seen: &mut Vec<usize>) -> Vec<Supplier<'f>> {
        if seen.contains(&pkg) {
            return Vec::new();
        }
        seen.push(pkg);
        let me = self.packages[pkg].component;
        // Each package component whose `slot` lists `name`, with that line.
        let line = |h: usize| {
            self.packages[h]
                .component
                .exposes
                .iter()
                .find(|b| b.name == name)
        };
        let listed: Vec<(usize, &Binding)> = (0..self.packages.len())
            .filter_map(|h| Some((h, line(h)?)))
            .collect();
        let slot = true;
        let mut out: Vec<Supplier> = (listed.iter())
            .filter(|&&(h, _)| self.writable[pkg] && self.writable[h])
            .filter_map(|&(h, line)| {
                let at = self.packages[h].member?;
                Some(Supplier { at, line, slot })
            })
            .collect();
        let group = |used: &str| {
            (listed.iter().copied()).find(|&(h, _)| self.packages[h].component.name == used)
        };
        let dead = |used: &str| self.discarded.contains(used);
        for (j, p) in self.packages.iter().enumerate() {
            let used = uses(&p.component.view, group, dead);
            for (_, around) in used.into_iter().filter(|u| u.0 == me.name) {
                match (around, p.component.provides.iter().find(|b| b.name == name)) {
                    (Some((h, line)), _) => {
                        if let Some(at) = self.packages[h].member {
                            out.push(Supplier { at, line, slot });
                        }
                    }
                    (None, Some(line)) => {
                        if let Some(at) = p.member {
                            out.push(Supplier {
                                at,
                                line,
                                slot: false,
                            });
                        }
                    }
                    (None, None) => out.extend(self.supplying(j, name, seen)),
                }
            }
        }
        out
    }
}

/// A line that may supply an inject (LLP 1006 §2).
#[derive(Clone, Copy)]
struct Supplier<'c> {
    /// The index of the member that writes it.
    at: usize,
    line: &'c Binding,
    /// A `slot` line, not a `provide` line.
    slot: bool,
}

/// Each use in `nodes`, in a fill too unless `dead` names the component
/// whose use holds it, by the name of the component it uses, with what
/// `group` answers for the innermost use around it that it names.
fn uses<T: Copy>(
    nodes: &[Node],
    group: impl Fn(&str) -> Option<T>,
    dead: impl Fn(&str) -> bool,
) -> Vec<(&str, Option<T>)> {
    Node::walk_with(nodes, None, |node, around| {
        let inner = match node {
            Node::Use { name, .. } if dead(name) => return [None, None],
            Node::Use { name, .. } => group(name).or(*around),
            _ => *around,
        };
        [Some(inner), Some(inner)]
    })
    .filter_map(|(node, around)| match node {
        Node::Use { name, .. } => Some((name.as_str(), around)),
        _ => None,
    })
    .collect()
}

/// A `fn`: which parameters' `displayMode` it reads, itself or through a
/// `fn` it passes them to, and which it may return.
struct Summary {
    name: String,
    reads: Vec<usize>,
    returns: Vec<usize>,
}

/// Every `fn`'s [`Summary`], to a fixed point.
fn summaries(file: &File) -> Vec<Summary> {
    let mut all: Vec<Summary> = file
        .fns
        .iter()
        .map(|f| Summary {
            name: f.name.clone(),
            reads: Vec::new(),
            returns: Vec::new(),
        })
        .collect();
    loop {
        let next: Vec<(Vec<usize>, Vec<usize>)> = file
            .fns
            .iter()
            .map(|f| {
                // A `fn` has no view, so no fill.
                let scan = Scan {
                    fns: &all,
                    dead: &BTreeSet::new(),
                };
                let (mut reads, mut returns) = (Vec::new(), Vec::new());
                for (i, p) in f.params.iter().enumerate() {
                    let held = std::slice::from_ref(&p.name);
                    let mut found = Found::default();
                    let mut cx = Cx {
                        scan: &scan,
                        callees: &[],
                        found: &mut found,
                    };
                    cx.expr(&f.body, held);
                    if !found.reads.is_empty() {
                        reads.push(i);
                    }
                    if scan.viewport(&f.body, held) {
                        returns.push(i);
                    }
                }
                (reads, returns)
            })
            .collect();
        let changed = all
            .iter()
            .zip(&next)
            .any(|(s, (r, t))| s.reads != *r || s.returns != *t);
        for (s, (r, t)) in all.iter_mut().zip(next) {
            s.reads = r;
            s.returns = t;
        }
        if !changed {
            break;
        }
    }
    all
}

struct Scan<'a> {
    fns: &'a [Summary],
    /// The components whose fill the walk skips, as never rendered.
    dead: &'a BTreeSet<String>,
}

impl Scan<'_> {
    /// Whether `e`'s value may be the viewport a name of `held` holds.
    fn viewport(&self, e: &Expr, held: &[String]) -> bool {
        match e {
            Expr::Ident(n, _) => held.iter().any(|h| h == n),
            Expr::Ternary(_, a, b, _) => self.viewport(a, held) || self.viewport(b, held),
            Expr::Some(x, _) => self.viewport(x, held),
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                let inner = bound(held, var, self.viewport(subject, held));
                self.viewport(some, &inner) || self.viewport(none, held)
            }
            Expr::Let {
                name, value, body, ..
            } => self.viewport(body, &bound(held, name, self.viewport(value, held))),
            Expr::Typed(body, _, _) => self.viewport(body, held),
            Expr::Call(f, args, _) => self.fns.iter().any(|s| {
                s.name == *f
                    && s.returns
                        .iter()
                        .any(|&i| args.get(i).is_some_and(|a| self.viewport(a, held)))
            }),
            _ => false,
        }
    }
}

/// `held` with `name` holding the viewport (`yes`) or shadowed.
fn bound(held: &[String], name: &str, yes: bool) -> Vec<String> {
    let mut out = without(held, name);
    if yes {
        out.push(name.to_string());
    }
    out
}

fn without(held: &[String], name: &str) -> Vec<String> {
    held.iter().filter(|h| *h != name).cloned().collect()
}

/// One walk's context.
struct Cx<'a, 'f> {
    scan: &'a Scan<'a>,
    /// The actions and injects whose calls it follows.
    callees: &'a [&'a str],
    found: &'f mut Found,
}

impl Cx<'_, '_> {
    fn nodes(&mut self, nodes: &[Node], held: &[String]) {
        for n in nodes {
            match n {
                Node::Element {
                    positional,
                    attrs,
                    children,
                    ..
                } => {
                    for e in positional.iter().chain(attrs.iter().map(|a| &a.value)) {
                        self.expr(e, held);
                    }
                    self.nodes(children, held);
                }
                Node::Use {
                    name,
                    args,
                    children,
                    ..
                } => {
                    for a in args {
                        self.expr(&a.value, held);
                    }
                    if !self.scan.dead.contains(name) {
                        self.nodes(children, held);
                    }
                }
                Node::Each {
                    var,
                    index,
                    list,
                    key,
                    body,
                    ..
                } => {
                    self.expr(list, held);
                    let mut inner = without(held, var);
                    if let Some(i) = index {
                        inner.retain(|h| h != i);
                    }
                    self.expr(key, &inner);
                    self.nodes(body, &inner);
                }
                Node::When {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.expr(cond, held);
                    self.nodes(then, held);
                    self.nodes(otherwise, held);
                }
                Node::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.expr(subject, held);
                    let yes = self.scan.viewport(subject, held);
                    self.nodes(&some.1, &bound(held, &some.0, yes));
                    self.nodes(none, held);
                }
                Node::Children { .. } => {}
            }
        }
    }

    /// Each read in `e`, each name bound in its own scope.
    fn expr(&mut self, e: &Expr, held: &[String]) {
        match e {
            Expr::Member(base, field, span) => {
                if field == "displayMode" && self.scan.viewport(base, held) {
                    self.found.reads.push(*span);
                }
                self.expr(base, held);
            }
            Expr::Call(name, args, span) => {
                for a in args {
                    self.expr(a, held);
                }
                let passed = |i: usize| args.get(i).is_some_and(|a| self.scan.viewport(a, held));
                if let Some(s) = self.scan.fns.iter().find(|s| s.name == *name) {
                    if s.reads.iter().any(|&i| passed(i)) {
                        self.found.reads.push(*span);
                    }
                }
                if self.callees.contains(&name.as_str()) {
                    let tainted: Vec<usize> = (0..args.len()).filter(|&i| passed(i)).collect();
                    self.found
                        .params
                        .extend(tainted.into_iter().map(|i| (name.clone(), i)));
                }
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.expr(subject, held);
                let yes = self.scan.viewport(subject, held);
                self.expr(some, &bound(held, var, yes));
                self.expr(none, held);
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.expr(value, held);
                let yes = self.scan.viewport(value, held);
                self.expr(body, &bound(held, name, yes));
            }
            Expr::Arrow { params, body, .. } => {
                let inner: Vec<String> = held
                    .iter()
                    .filter(|h| !params.contains(h))
                    .cloned()
                    .collect();
                self.expr(body, &inner);
            }
            _ => {
                for x in e.operands() {
                    self.expr(x, held);
                }
            }
        }
    }

    /// Each read in an action's statements, a `let` held for the
    /// statements after it in its block; an inlined call's own body left
    /// out when it is a prop's or an inject's (its writer's).
    fn stmts(&mut self, body: &[Stmt], mut held: Vec<String>) {
        for s in body {
            match s {
                Stmt::Let { name, expr, .. } => {
                    self.expr(expr, &held);
                    let yes = self.scan.viewport(expr, &held);
                    held = bound(&held, name, yes);
                }
                Stmt::Assign { target, expr, .. } => {
                    self.expr(expr, &held);
                    if self.scan.viewport(expr, &held) {
                        self.found.states.push(target.clone());
                    }
                }
                Stmt::Command { name, args, span } => {
                    // A call of another action, unexpanded (the lint's).
                    let call = Expr::Call(name.clone(), args.clone(), *span);
                    self.expr(&call, &held);
                }
                Stmt::Send { args, .. } => args.iter().for_each(|a| self.expr(a, &held)),
                Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    let (mut cond, mut then, mut otherwise) =
                        (cond, then.as_slice(), otherwise.as_slice());
                    loop {
                        self.expr(cond, &held);
                        self.stmts(then, held.clone());
                        if let [Stmt::If {
                            cond: nc,
                            then: nt,
                            otherwise: no,
                            ..
                        }] = otherwise
                        {
                            cond = nc;
                            then = nt.as_slice();
                            otherwise = no.as_slice();
                        } else {
                            self.stmts(otherwise, held.clone());
                            break;
                        }
                    }
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.expr(subject, &held);
                    let yes = self.scan.viewport(subject, &held);
                    self.stmts(&some.1, bound(&held, &some.0, yes));
                    self.stmts(none, held.clone());
                }
                Stmt::Call {
                    args,
                    body,
                    binding,
                    ..
                } => {
                    args.iter().for_each(|a| self.expr(a, &held));
                    if binding.is_none() {
                        self.stmts(body, held.clone());
                    }
                }
            }
        }
    }
}
