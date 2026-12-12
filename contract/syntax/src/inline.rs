//! Component inlining: uses become the used component's view, props become
//! the use's argument expressions, and names the child binds are renamed
//! apart so an argument expression from the parent can never be captured.
//!
//! Purely syntactic, so both type inference (which needs to see a handler's
//! real call site through a prop) and lowering run on the same expansion.
//!
//! LLP 1017 P4a/P4b live here too: an `inject` is filled from the nearest
//! enclosing component's `provide` section on the way down (the compiler's
//! context — no runtime lookup, a missing provider a refusal; LLP
//! 1035.005.000 D9), and a `slot` component's
//! `children` node is replaced by the nodes indented under its use, inlined
//! in the *use site's* scope — afresh at each `children` node, under the
//! region arms around it, so each place a fill renders is its own instance
//! with its own state (owned by the arm around that `children`).

use crate::ast::{
    Action, Attr, Binding, Component, Expr, File, MutationDecl, Node, Param, ResourceDecl, Stmt,
    TypeExpr,
};
use crate::notfound::{implicit_notfound, implicit_notfound_view};
use crate::parser::{Related, SyntaxError};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

pub mod calls;
mod derives;
mod image_inputs;
mod place;
mod subst;
#[cfg(test)]
mod tests;
mod use_node;

pub use derives::resolved_derives;
pub use image_inputs::same_image_inputs;
use place::{Siblings, Steps};
pub use place::{SourceKind, SourceStep};
use subst::{renamed_locals, subst_expr, subst_stmts, Subst};
pub use use_node::discarded_slots;

fn err<T>(
    id: &'static str,
    message: impl Into<String>,
    span: crate::Span,
) -> Result<T, SyntaxError> {
    Err(SyntaxError {
        id,
        message: message.into(),
        span,
        related: Vec::new(),
    })
}

/// The sources a child may read itself: the device's facts, which hold no
/// app data and open no request, the same for every instance.
pub const DEVICE_FACTS: &[&str] = &["exactViewport", "exactPage"];

/// Whether `r` reads an ungated device fact, which all instances can share.
pub fn reads_device(r: &ResourceDecl) -> bool {
    DEVICE_FACTS.contains(&r.source.as_str())
        && r.args.is_empty()
        && r.placeholder.is_none()
        && r.each.is_none()
        && r.gate.is_none()
}

/// The root's name for child `component`'s device-fact resource `name`:
/// one for every instance, as the answer is. `@` cannot appear in an
/// authored identifier.
pub fn hoisted(component: &str, name: &str) -> String {
    format!("{name}@{component}")
}

/// The root's view with every component use inlined.
pub fn inline(file: &File) -> Result<Vec<Node>, SyntaxError> {
    Ok(expand(file)?.root.view)
}

/// Curried action-prop capture bindings `(capture_name, arg_expr, owner)` of
/// every instance, keyed by instance index (LLP 1089 D7).
pub type PrunedCaptures = BTreeMap<u32, Vec<(String, Expr, Owner)>>;

/// The expanded root (LLP 1017 P4c): its view inlined, plus the
/// `state`s and `action`s of every stateful child use, renamed apart with
/// the use's place, each owned by its instance ([`Owner`]);
/// a child's `derive` is substituted at each read in this view. Lowering may
/// replace those reads with loads of one executable row per use.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Expanded {
    /// The root, with the children's declarations appended.
    pub root: Component,
    /// At-read instance expressions available for sharing during lowering.
    pub thunks: Vec<Thunk>,
    /// For each of `root.states`, what owns it.
    pub owners: Vec<Owner>,
    /// Every component instantiation, in the order the inliner expanded
    /// them; entry 0 is the root (LLP 1035.005 D3). An element's
    /// `instance` and the two vectors below index it.
    pub instances: Vec<Instance>,
    /// For each of `root.states`, the instance whose component declared it
    /// (0 for the root's own; a lifted `name#N` names its child's).
    pub state_instances: Vec<u32>,
    /// For each of `root.actions`, what owns it (`Root` for the root's own;
    /// the use site's owner for a child's lifted action).
    pub action_owners: Vec<Owner>,
    /// For each of `root.actions`, the same.
    pub action_instances: Vec<u32>,
    /// For each of `root.actions`, the captured prop/curried arguments bound
    /// at its declaring use site (empty for root actions).
    pub action_captures: Vec<Vec<Expr>>,
    /// Each curried argument a body call reads that is still, as
    /// substituted, at the span its calling use wrote
    /// (`Leaf(go=run("hello"))`; a state or a row's item read there), by the
    /// hidden parameter that carries it, with that use's owner. A read that
    /// a prop's or a `derive`'s expression replaced, and an outer binding's
    /// argument, are at other spans and are not here.
    pub curried_args: BTreeMap<String, (Expr, Owner)>,
    /// Curried action-prop capture bindings `(capture_name, arg_expr, owner)`
    /// of every instance (whose lifted actions take only the captures they
    /// read), keyed by instance index so sibling capture sharing (LLP 1089 D7)
    /// still types an unbound sibling when any action of the instance is bound
    /// or called.
    pub pruned_captures: PrunedCaptures,
    /// For each of `root.resources`, what owns it (LLP 1035.005.004 D1):
    /// `Root` for the root's own and the device facts hoisted to it; a
    /// child's lifted `name#N`, the instance of its use, as a state's.
    pub resource_owners: Vec<Owner>,
    /// For each of `root.resources`, the instance whose component declared it.
    pub resource_instances: Vec<u32>,
    /// For each of `root.mutations`, what owns it, as for a resource
    /// (LLP 1035.005.004 D6).
    pub mutation_owners: Vec<Owner>,
    /// For each of `root.mutations`, the instance whose component declared it.
    pub mutation_instances: Vec<u32>,
    /// For each of `root.mutations`, the arguments its `then` action takes:
    /// a child's lifted action's captured props, read in the use site's
    /// scope; empty for the root's.
    pub mutation_then_args: Vec<Vec<Expr>>,
    /// Each task's owner, declaring instance and captured action arguments.
    pub task_owners: Vec<Owner>,
    /// For each task, the component use that declared it.
    pub task_instances: Vec<u32>,
    /// For each task, its lifted action’s captured props.
    pub task_args: Vec<Vec<Expr>>,
    /// Every use of a component that declares a request, with the repetition
    /// around it a request may not be under (D1): what the type check refuses.
    pub owned_uses: Vec<OwnedUse>,
    /// Each region tag's declaring instance, for compile-time cost reports.
    pub region_instances: BTreeMap<u32, u32>,
    /// Tags of synthetic lazy `tabpanel` `Node::When` regions (LLP 1075.003 §9.14),
    /// which always carry a literal `true` condition and must not be pruned.
    pub lazy_panels: BTreeSet<u32>,
    /// Local source steps shared by rendered elements and keyed regions.
    pub steps: Vec<SourceStep>,
    /// The source step of each keyed region, indexed by its expansion tag.
    pub each_steps: BTreeMap<u32, u32>,
    /// Each `children` mount: the mount around it, the instance of the slot component
    /// whose view holds the `children`, and its span. Refusal diagnostics read it.
    pub slots: Vec<(Option<u32>, u32, crate::Span)>,
}

/// One instance expression. Source expansion keeps substitution; lowering
/// may replace its occurrences with a load of one executable or cached row.
#[derive(Debug, Clone, PartialEq)]
pub struct Thunk {
    /// A name outside the authored namespace.
    pub name: String,
    /// The resolved expression in the use site's scope.
    pub expr: Expr,
    /// For a child `derive`, the same resolved expression in the component's
    /// lifted action scope (with captured props), so actions share the derive row.
    pub action_expr: Option<Expr>,
    /// The instance frame in which the expression is evaluated.
    pub owner: Owner,
    /// The declaring component use in the source map.
    pub instance: u32,
    /// The declaration or argument's source span.
    pub span: crate::Span,
    /// True for a child component's `derive` declaration (cached per instance);
    /// false for a non-atomic prop or inject argument thunk.
    pub cached: bool,
}

/// What owns a slot of the expanded root, and so when its initializer runs.
/// A child's state lives exactly as long as its instance: it is created,
/// its initializer evaluated in the use site's scope, when the instance is
/// (after settlement, so it may read derives, resources, a `match` binding
/// or a row's item), and dropped with it. It runs once per instance; a
/// later change to what it read does not run it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    /// The root's own `state`: initialized at boot, before settlement.
    Root,
    /// A child used outside every region: a root slot, initialized when
    /// the root instance first renders, after boot settlement.
    Instance,
    /// A child used inside a region: arm `arm` of the region tagged `tag`
    /// (a `for` row is arm 0; an `if`'s then/else and a `match`'s
    /// some/none are arms 0 and 1) owns it, one value per arm instance.
    Arm {
        /// The innermost enclosing region's tag.
        tag: u32,
        /// Which of its arms.
        arm: u8,
    },
}

/// A repetition around a use whose count the data sets, not the router
/// (LLP 1035.005.004 D1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// A `for` over data, written at this span.
    Each(crate::Span),
    /// A virtualized list, whose rows its window makes and retires.
    List(crate::Span),
}

/// A use of a component that declares a request (LLP 1035.005.004 D1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedUse {
    /// The component used.
    pub component: String,
    /// The instance the use makes.
    pub instance: u32,
    /// The use site.
    pub span: crate::Span,
    /// The innermost data-sized repetition around the use, through every
    /// wrapper and slot fill; `None` where the use may own requests.
    pub repeat: Option<Repeat>,
}

/// One component instantiation the inliner expanded (LLP 1035.005 D3):
/// which component, which instantiation's view holds the use, and where the
/// use is written there. The development map walks `parent` to render a
/// node's chain (`Bubble ← Messages app.contract:459`); refusal diagnostics
/// also trace supplied actions through it. None of it reaches the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The component instantiated.
    pub component: String,
    /// The instance whose view holds the use; `None` for the root.
    pub parent: Option<u32>,
    /// The use site in the parent's view; the root's own span for the root.
    pub span: crate::Span,
    /// For a use in the fill of a component whose `slot` lists bindings (LLP
    /// 1006 §2), or in a fill nested in that one, the instance of that
    /// component's use. The use reads values from it as a use in its view
    /// would, so lowering shares its expressions as if it were the parent.
    pub group: Option<u32>,
}

impl Expanded {
    /// Each runner action name and the instance that declared it, including the root.
    pub fn component_actions(&self) -> impl Iterator<Item = (&Instance, &str)> {
        self.root
            .actions
            .iter()
            .zip(&self.action_instances)
            .map(|(action, &instance)| (&self.instances[instance as usize], action.name.as_str()))
    }
}

/// Expand the file's root: inline every use and lift every child's own
/// declarations into it, every action call expanded (LLP 1089).
pub fn expand(file: &File) -> Result<Expanded, SyntaxError> {
    first(expand_all(file, false))
}

/// Expand with development source provenance for the mapped compiler entry.
pub fn expand_mapped(file: &File) -> Result<Expanded, SyntaxError> {
    first(expand_all(file, true))
}

fn first((expanded, mut errors): (Expanded, Vec<SyntaxError>)) -> Result<Expanded, SyntaxError> {
    if errors.is_empty() {
        Ok(expanded)
    } else {
        Err(errors.swap_remove(0))
    }
}

/// Expand, recording every use that cannot be expanded and going on: a use
/// of an unknown component (or one nested too deeply) is left out, and a
/// prop, provider, or derive it lacks reads as `?`, so what depends on it is
/// a consequence the checker does not repeat. The expansion is complete only
/// when no error is returned; a file without a component returns an empty
/// expansion and a refusal. `mapped` keeps source provenance.
pub fn expand_all(file: &File, mapped: bool) -> (Expanded, Vec<SyntaxError>) {
    let (mut expanded, errors) = expand_with_sites(file, mapped, false, &BTreeSet::new());
    hygiene(&mut expanded, file);
    (expanded, errors)
}

/// [`expand_all`] before [`hygiene`]: what the type pass checks, so a
/// caller's own names are still the author's when a `let` is refused.
/// Prop arguments and providers refused in their own scope read as missing.
pub fn expand_checked(
    file: &File,
    mapped: bool,
    refused_bindings: &BTreeSet<crate::Span>,
) -> (Expanded, Vec<SyntaxError>) {
    expand_with_sites(file, mapped, false, refused_bindings)
}

/// [`expand_all`] with every typed prop's and inject's argument ascribed
/// its declared type ([`Expr::Typed`]), so the expansion alone says what
/// each use was checked against: what `contract lean` embeds, for the
/// semantics' checker to judge. The plan compiler expands without it.
/// Its calls are renamed apart as the plan's are ([`hygiene`]).
pub fn expand_typed(file: &File) -> (Expanded, Vec<SyntaxError>) {
    let (mut expanded, errors) = expand_with_sites(file, false, true, &BTreeSet::new());
    hygiene(&mut expanded, file);
    (expanded, errors)
}

/// Rename apart the parameters and binders of every action that calls
/// another ([`calls::hygiene`]): the last step of [`expand_all`].
pub fn hygiene(expanded: &mut Expanded, file: &File) {
    calls::hygiene(&mut expanded.root.actions, &record_constructors(file));
}

/// Every expression inside `body`, recursively across branches and calls.
pub(super) fn stmt_exprs<'a>(body: &'a [Stmt], out: &mut Vec<&'a Expr>) {
    for s in Stmt::walk(body) {
        match s {
            Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => out.push(expr),
            Stmt::Command { args, .. } | Stmt::Send { args, .. } | Stmt::Call { args, .. } => {
                out.extend(args)
            }
            Stmt::If { cond, .. } => out.push(cond),
            Stmt::Match { subject, .. } => out.push(subject),
            Stmt::Forget { .. } | Stmt::Refresh { .. } => {}
        }
    }
}

/// The spans of the calls a child writes of a name it declares no action,
/// `action` prop or injected action of. An action is in its own component's
/// scope only (LLP 1089 D1), so such a call is a `fn`'s, a standard
/// function's or the strings' `t`. Inlining lifts it into the root
/// unchanged, where the root's action of that name would otherwise capture it.
/// Calls in gated or keyed `after` delays undergo substitution and function
/// resolution, so they are included in the returned spans; `visit` also sees
/// calls in literal-only task schedules (`every`, `mount`) and options, where
/// lowering requires literals.
pub fn free_calls(
    file: &File,
    mut visit: impl FnMut(&str, &[Expr], crate::Span),
) -> BTreeSet<crate::Span> {
    let mut out = BTreeSet::new();
    // A child declares no `sequence`, which the type pass refuses.
    for c in file.components.iter().skip(1) {
        let mut exprs: Vec<&Expr> = Vec::new();
        exprs.extend(
            c.provides
                .iter()
                .chain(&c.exposes)
                .chain(&c.states)
                .chain(&c.derives)
                .map(|b| &b.expr),
        );
        for r in &c.resources {
            exprs.extend(r.args.iter().chain(&r.gate));
            exprs.extend(r.placeholder.iter().flat_map(|p| &p.args));
            exprs.extend(
                r.each
                    .iter()
                    .flat_map(|e| std::iter::once(&e.list).chain(&e.key)),
            );
        }
        for t in &c.tasks {
            exprs.extend(
                t.gate
                    .iter()
                    .chain(&t.key)
                    .chain(t.allows_computed_delay().then_some(&t.timer.0)),
            );
        }
        for a in &c.actions {
            stmt_exprs(&a.body, &mut exprs);
        }
        exprs.extend(Node::walk(&c.view).flat_map(Node::exprs));
        let own = |name: &str| {
            c.actions.iter().any(|a| a.name == name)
                || c.props
                    .iter()
                    .chain(&c.injects)
                    .any(|p| p.name == name && p.ty.as_ref().is_some_and(is_action))
        };
        let constants = c.tasks.iter().flat_map(|t| {
            (!t.allows_computed_delay())
                .then_some(&t.timer.0)
                .into_iter()
                .chain(t.options.iter().map(|(_, e, _)| e))
        });
        let roots = exprs
            .into_iter()
            .map(|e| (e, true))
            .chain(constants.map(|e| (e, false)));
        for (root, may_capture_action) in roots {
            for e in root.walk() {
                let Expr::Call(name, args, span) = e else {
                    continue;
                };
                visit(name, args, *span);
                if may_capture_action && !own(name) {
                    out.insert(*span);
                }
            }
        }
    }
    out
}

/// The file's record constructors: every declared shape that is not also a
/// `fn`. A call naming one builds that record ahead of any name in scope
/// (LLP 1035.005.000 D3), so expansion never replaces such a call's head.
fn record_constructors(file: &File) -> BTreeSet<String> {
    file.shapes
        .iter()
        .map(|shape| &shape.name)
        .filter(|name| !file.fns.iter().any(|f| &f.name == *name))
        .cloned()
        .collect()
}

/// Whether `e` holds a `none` or a `[]` outside an [`Expr::Typed`]: a leaf
/// whose element type only a declaration can say.
fn untyped_leaf(e: &Expr) -> bool {
    match e {
        Expr::None(_) => true,
        Expr::List(items, _) if items.is_empty() => true,
        Expr::Typed(..) | Expr::Arrow { .. } => false,
        _ => e.operands().any(untyped_leaf),
    }
}

/// `action`: a prop that names an action, never a value.
pub(crate) fn is_action(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Named(name, _) if name == "action")
}

/// The stand-in for a value a refused use could not supply.
fn absent(span: crate::Span) -> Expr {
    Expr::Ident("?".into(), span)
}

fn expand_with_sites(
    file: &File,
    _capture_sites: bool,
    typed_props: bool,
    refused_bindings: &BTreeSet<crate::Span>,
) -> (Expanded, Vec<SyntaxError>) {
    // Same-component calls first, each in its own component's scope (LLP
    // 1089 D7): lifting then substitutes caller and callee alike.
    let (called, called_errors) = calls::expand_file(file);
    let file: &File = &called;
    let Some(source) = file.components.first() else {
        return (
            Expanded::default(),
            vec![SyntaxError {
                id: "analyze-no-component",
                message: "a file needs a component".into(),
                span: crate::Span::point(1, 1),
                related: Vec::new(),
            }],
        );
    };
    // Expansion replaces the view; retain only the root declarations here.
    let mut root = Component {
        name: source.name.clone(),
        props: source.props.clone(),
        injects: source.injects.clone(),
        provides: source.provides.clone(),
        exposes: source.exposes.clone(),
        slot: source.slot,
        states: source.states.clone(),
        persist: source.persist.clone(),
        derives: source.derives.clone(),
        resources: source.resources.clone(),
        mutations: source.mutations.clone(),
        actions: source.actions.clone(),
        tasks: source.tasks.clone(),
        sequences: source.sequences.clone(),
        tools: source.tools.clone(),
        view: Vec::new(),
        params: source.params.clone(),
        anatomy: source.anatomy.clone(),
        members: Default::default(),
        span: source.span,
    };
    // A child's device facts are the root's resources, one a component.
    for c in file.components.iter().skip(1) {
        for r in c.resources.iter().filter(|r| reads_device(r)) {
            root.resources.push(ResourceDecl {
                name: hoisted(&c.name, &r.name),
                ..r.clone()
            });
        }
    }
    // @ref LLP 1038 D3 — a compiler slot, before authored initializers and
    // before the per-use states are lifted. `none` is only an AST placeholder;
    // types supplies Router and lowering leaves its initialization to launch.
    if let Some(routes) = &file.routes {
        root.states.insert(
            0,
            Binding {
                name: routes.slot.clone(),
                expr: Expr::None(routes.span),
                span: routes.span,
            },
        );
    }
    let mut counter = 0u32;
    let records = record_constructors(file);
    let rendered_slots = use_node::rendered_slots(file);
    let discarded_slots = use_node::discarded_slots_from(file, &rendered_slots);
    let mut steps = Steps::default();
    let entry = steps.intern(SourceStep {
        outer: None,
        kind: SourceKind::Component(source.name.clone()),
        ordinal: 0,
        shared_id: false,
    });
    let mut ctx = Ctx {
        file,
        clock_readers: use_node::clock_readers(file),
        records: &records,
        discarded_slots: &discarded_slots,
        counter: &mut counter,
        depth: 0,
        path: file
            .components
            .first()
            .map(|c| c.name.clone())
            .into_iter()
            .collect(),
        place: place::root(&source.name),
        curried_args: BTreeMap::new(),
        pruned_captures: BTreeMap::new(),
        outer_step: Some(entry),
        steps,
        source_keys: BTreeMap::new(),
        each_steps: BTreeMap::new(),
        site_depth: 0,
        first: true,
        provides: Vec::new(),
        fill: None,
        slot: None,
        slots: Vec::new(),
        arms: Vec::new(),
        tabs: false,
        next_tag: 1,
        region_instances: BTreeMap::new(),
        lazy_panels: BTreeSet::new(),
        thunks: Vec::new(),
        extra_states: Vec::new(),
        extra_actions: Vec::new(),
        extra_resources: Vec::new(),
        extra_mutations: Vec::new(),
        extra_tasks: Vec::new(),
        owned_uses: Vec::new(),
        repeats: Vec::new(),
        router_rows: Vec::new(),
        instance: 0,
        capture_sites: true,
        typed_props,
        refused_bindings,
        errors: Vec::new(),
        refused_names: BTreeMap::new(),
        refused_related: BTreeMap::new(),
        instances: vec![Instance {
            component: file.components[0].name.clone(),
            parent: None,
            span: file.components[0].span,
            group: None,
        }],
        group: None,
    };
    let none = BTreeMap::new();
    let mut subst = Subst::new(&none, &records);
    ctx.provides = substitute_providers(&source.name, false, &source.provides, &mut subst);
    // @ref LLP 1116.009 D2 — an app with no `notfound` route is given one, and
    // its screen where the app draws a route per stack entry.
    let screen = implicit_notfound(file)
        .then(|| {
            let routes = file.routes.as_ref()?;
            implicit_notfound_view(routes, &source.view)
        })
        .flatten();
    let written;
    let source_view = match screen {
        Some(view) => {
            written = view;
            &written
        }
        None => &source.view,
    };
    let renamed = rename_nodes(
        source_view,
        &BTreeMap::new(),
        0,
        &discarded_slots,
        &mut ctx.source_keys,
    );
    let view = inline_nodes(&renamed, &mut subst, &mut ctx, None).unwrap_or_default();
    root.view = view;
    let mut owners = vec![Owner::Root; root.states.len()];
    let mut state_instances = vec![0; root.states.len()];
    for (b, owner, instance) in ctx.extra_states {
        root.states.push(b);
        owners.push(owner);
        state_instances.push(instance);
    }
    let mut action_owners = vec![Owner::Root; root.actions.len()];
    let mut action_instances = vec![0; root.actions.len()];
    let mut action_captures = vec![Vec::new(); root.actions.len()];
    for (a, owner, instance, captures) in ctx.extra_actions {
        root.actions.push(a);
        action_owners.push(owner);
        action_instances.push(instance);
        action_captures.push(captures);
    }
    let mut resource_owners = vec![Owner::Root; root.resources.len()];
    let mut resource_instances = vec![0; root.resources.len()];
    for (r, owner, instance) in ctx.extra_resources {
        root.resources.push(r);
        resource_owners.push(owner);
        resource_instances.push(instance);
    }
    let mut mutation_owners = vec![Owner::Root; root.mutations.len()];
    let mut mutation_instances = vec![0; root.mutations.len()];
    let mut mutation_then_args = vec![Vec::new(); root.mutations.len()];
    for (m, owner, instance, then_args) in ctx.extra_mutations {
        root.mutations.push(m);
        mutation_owners.push(owner);
        mutation_instances.push(instance);
        mutation_then_args.push(then_args);
    }
    let mut task_owners = vec![Owner::Root; root.tasks.len()];
    let mut task_instances = vec![0; root.tasks.len()];
    let mut task_args = vec![Vec::new(); root.tasks.len()];
    for (t, owner, instance, args) in ctx.extra_tasks {
        root.tasks.push(t);
        task_owners.push(owner);
        task_instances.push(instance);
        task_args.push(args);
    }
    calls::resolve(
        &mut root.actions,
        &records,
        &mut ctx.curried_args,
        &mut ctx.errors,
    );
    let mut errors = called_errors;
    errors.append(&mut ctx.errors);
    let expanded = Expanded {
        root,
        thunks: ctx.thunks,
        owners,
        instances: ctx.instances,
        region_instances: ctx.region_instances,
        lazy_panels: ctx.lazy_panels,
        steps: ctx.steps.into_rows(),
        each_steps: ctx.each_steps,
        slots: ctx.slots,
        state_instances,
        action_owners,
        action_instances,
        action_captures,
        curried_args: ctx.curried_args,
        pruned_captures: ctx.pruned_captures,
        resource_owners,
        resource_instances,
        mutation_owners,
        mutation_instances,
        mutation_then_args,
        task_owners,
        task_instances,
        task_args,
        owned_uses: ctx.owned_uses,
    };
    (expanded, errors)
}

/// What inlining carries down the tree besides the substitution.
struct Ctx<'a> {
    file: &'a File,
    clock_readers: BTreeSet<use_node::Reader<'a>>,
    /// The file's record constructors (`record_constructors`).
    records: &'a BTreeSet<String>,
    /// Slot components whose views cannot reach their supplied fill.
    discarded_slots: &'a BTreeSet<String>,
    counter: &'a mut u32,
    depth: u32,
    /// The components whose views are being inlined, outermost first: a use
    /// of one of them is recursion, which never terminates.
    path: Vec<String>,
    /// The structural name of the rendering site (LLP 1029.000.002 D1).
    place: String,
    curried_args: BTreeMap<String, (Expr, Owner)>,
    pruned_captures: PrunedCaptures,
    outer_step: Option<u32>,
    steps: Steps,
    source_keys: BTreeMap<crate::Span, String>,
    each_steps: BTreeMap<u32, u32>,
    /// Emitted view/region sites above the node being expanded. A component
    /// use and a slot's `children` are replaced, so neither consumes a site.
    site_depth: usize,
    /// No site of the expanded view precedes this one.
    first: bool,
    /// Provided bindings in force, outermost component first, each already
    /// substituted into the scope of the component that provides it.
    provides: Vec<Provided>,
    /// What fills `children` here: `Some` inside a slot view that can render
    /// the supplied nodes, `None` elsewhere.
    fill: Option<Rc<Fill>>,
    /// The innermost `children` mount being expanded, an index into `slots`.
    slot: Option<u32>,
    slots: Vec<(Option<u32>, u32, crate::Span)>,
    /// The region arms enclosing the current site, outermost first.
    arms: Vec<Owner>,
    /// Whether the nearest keyed ancestor is a navigation root. A root
    /// binds `navigationBack` or is the first site of the expanded view.
    tabs: bool,
    /// The next region tag.
    next_tag: u32,
    region_instances: BTreeMap<u32, u32>,
    lazy_panels: BTreeSet<u32>,
    /// The children's `state`s lifted into the root, with their owners and
    /// the instance that declared them.
    extra_states: Vec<(Binding, Owner, u32)>,
    thunks: Vec<Thunk>,
    /// The children's `action`s lifted into the root, with their owner, instance, and captured args.
    extra_actions: Vec<(Action, Owner, u32, Vec<Expr>)>,
    /// The children's requests lifted into the root, with their owners and
    /// the instance that declared them (LLP 1035.005.004 D1).
    extra_resources: Vec<(ResourceDecl, Owner, u32)>,
    /// The children's mutations lifted into the root, with their owners, the
    /// instance that declared them and their `then`'s arguments (D6).
    extra_mutations: Vec<(MutationDecl, Owner, u32, Vec<Expr>)>,
    extra_tasks: Vec<(crate::Task, Owner, u32, Vec<Expr>)>,
    owned_uses: Vec<OwnedUse>,
    /// The data-sized repetitions around the current site, outermost first.
    repeats: Vec<Repeat>,
    /// The binders of the `for`s over a router's tabs around the current
    /// site: a `for` over one's `stack` is the router's too.
    router_rows: Vec<String>,
    /// The instantiation whose view is being inlined: 0 at the root.
    instance: u32,
    capture_sites: bool,
    /// Ascribe every typed prop's and inject's argument (`expand_typed`).
    typed_props: bool,
    refused_bindings: &'a BTreeSet<crate::Span>,
    /// Every instantiation so far, the root first (LLP 1035.005 D3).
    instances: Vec<Instance>,
    /// What a use made here records as its [`Instance::group`].
    group: Option<u32>,
    /// Uses that could not be expanded, in the order met.
    errors: Vec<SyntaxError>,
    /// Merged name lists for refusals whose same `(id, span)` can be hit under
    /// different provider sets (`syntax-missing-provide`, `syntax-slot-name-taken`).
    refused_names: BTreeMap<(&'static str, crate::Span), Vec<String>>,
    /// Merged related locations by declared name for [`Self::refused_names`],
    /// so related entries stay in declaration order across visit orders.
    refused_related: BTreeMap<(&'static str, crate::Span), Vec<(String, Related)>>,
}

#[derive(Clone)]
struct Provided {
    binding: Binding,
    component: String,
    slot: bool,
}

/// A `slot` component's fill: the nodes indented under its use, with what
/// they are inlined against there — the use site's substitution, providers,
/// own fill and instance. It is inlined at each `children` node it reaches,
/// under the region arms around that node, so a fill shown twice, or once
/// per row, is a separate instance each time, and a stateful child in it is
/// owned by the arm around `children`, not the arm around the use.
struct Fill {
    nodes: Vec<Node>,
    subst: BTreeMap<String, Expr>,
    value_only: BTreeSet<String>,
    /// The caller's providers stay at the base of the stack while the
    /// slot component adds its own. Only its slot bindings enter the fill.
    caller_depth: usize,
    exposes: Vec<Provided>,
    outer: Option<Rc<Fill>>,
    instance: u32,
    group: Option<u32>,
    /// The use site's component path: a use in the fill is that site's.
    path: Vec<String>,
}

fn substitute_providers(
    component: &str,
    slot: bool,
    bindings: &[Binding],
    subst: &mut Subst<'_, Expr>,
) -> Vec<Provided> {
    bindings
        .iter()
        .map(|b| Provided {
            binding: Binding {
                name: b.name.clone(),
                expr: subst_expr(&b.expr, subst),
                span: b.span,
            },
            component: component.to_owned(),
            slot,
        })
        .collect()
}

impl Ctx<'_> {
    /// A fresh region tag.
    fn tag(&mut self) -> u32 {
        let tag = self.next_tag;
        if self.capture_sites {
            self.region_instances.insert(tag, self.instance);
        }
        self.next_tag += 1;
        tag
    }

    /// Inline under arm `arm` of the region tagged `tag`: what a child used
    /// there declares, that arm's instance owns.
    fn in_arm<T>(&mut self, tag: u32, arm: u8, f: impl FnOnce(&mut Self) -> T) -> T {
        self.arms.push(Owner::Arm { tag, arm });
        let out = f(self);
        self.arms.pop();
        out
    }

    fn refuse(&mut self, id: &'static str, message: impl Into<String>, span: crate::Span) {
        // A fill inlined at two `children` nodes meets its errors twice.
        if self.errors.iter().any(|e| e.id == id && e.span == span) {
            return;
        }
        self.errors.push(SyntaxError {
            id,
            message: message.into(),
            span,
            related: Vec::new(),
        });
    }

    /// Record a refusal parameterized by a list of names, merging names and
    /// related locations across visits that reach the same `(id, span)` under
    /// different providers and keeping `order` (the component's declaration order).
    fn refuse_names(
        &mut self,
        id: &'static str,
        span: crate::Span,
        order: &[&str],
        names: &[&str],
        related: Vec<(&str, Related)>,
        format: impl FnOnce(&[&str]) -> String,
    ) {
        let rank = |name: &str| order.iter().position(|o| *o == name).unwrap_or(usize::MAX);
        let entry = self.refused_names.entry((id, span)).or_default();
        let before = entry.len();
        for &n in names {
            if !entry.iter().any(|seen| seen == n) {
                entry.push(n.to_owned());
            }
        }
        entry.sort_by_key(|n| rank(n));
        let merged: Vec<&str> = entry.iter().map(String::as_str).collect();
        let rel_entry = self.refused_related.entry((id, span)).or_default();
        let rel_before = rel_entry.len();
        for (name, item) in related {
            if !rel_entry.iter().any(|(_, seen)| seen == &item) {
                rel_entry.push((name.to_owned(), item));
            }
        }
        rel_entry.sort_by_key(|(name, _)| rank(name));
        if let Some(existing) = self
            .errors
            .iter_mut()
            .find(|e| e.id == id && e.span == span)
        {
            if entry.len() != before {
                existing.message = format(&merged);
            }
            if rel_entry.len() != rel_before {
                existing.related = rel_entry.iter().map(|(_, r)| r.clone()).collect();
            }
        } else {
            self.errors.push(SyntaxError {
                id,
                message: format(&merged),
                span,
                related: rel_entry.iter().map(|(_, r)| r.clone()).collect(),
            });
        }
    }
}

fn inline_nodes(
    nodes: &[Node],
    subst: &mut Subst<'_, Expr>,
    ctx: &mut Ctx<'_>,
    siblings: Option<&mut Siblings>,
) -> Result<Vec<Node>, SyntaxError> {
    let mut fresh;
    let siblings = match siblings {
        Some(siblings) => siblings,
        None => {
            fresh = Siblings::for_nodes(nodes, subst);
            &mut fresh
        }
    };
    let mut out = Vec::with_capacity(nodes.len());
    for n in nodes {
        let is_site = !matches!(n, Node::Use { .. } | Node::Children { .. });
        if is_site && ctx.site_depth >= 256 {
            ctx.refuse(
                "syntax-inline-depth",
                "inlined views nest more than 256 sites deep",
                n.span(),
            );
            continue;
        }
        let first = ctx.first;
        ctx.first &= !is_site;
        ctx.site_depth += usize::from(is_site);
        let parent = ctx.place.len();
        let outer = ctx.outer_step;
        let place = siblings
            .append_step(&mut ctx.place, n, subst, outer, &ctx.source_keys)
            .map(|step| ctx.steps.intern(step));
        ctx.outer_step = match n {
            Node::Use { .. } | Node::Children { .. } => place,
            Node::Element { .. } | Node::Each { .. } => None,
            Node::When { .. } | Node::Match { .. } => outer,
        };
        match n {
            Node::Use { .. } => out.extend(use_node::inline_use(n, subst, ctx)?),
            Node::Children { span } => match ctx.fill.clone() {
                Some(fill) => {
                    // The use site's scope, providers, fill and instance;
                    // the region arms (and depth) are this node's.
                    let outer_slot = ctx.slot.replace(ctx.slots.len() as u32);
                    ctx.slots.push((outer_slot, ctx.instance, *span));
                    let provides = ctx.provides.split_off(fill.caller_depth);
                    ctx.provides.extend_from_slice(&fill.exposes);
                    let outer_fill = std::mem::replace(&mut ctx.fill, fill.outer.clone());
                    let outer_instance = std::mem::replace(&mut ctx.instance, fill.instance);
                    let outer_group = std::mem::replace(&mut ctx.group, fill.group);
                    let outer_path = std::mem::replace(&mut ctx.path, fill.path.clone());
                    let mut site =
                        Subst::new(&fill.subst, ctx.records).with_value_only(&fill.value_only);
                    let nodes = inline_nodes(&fill.nodes, &mut site, ctx, None);
                    ctx.slot = outer_slot;
                    ctx.provides.truncate(fill.caller_depth);
                    ctx.provides.extend(provides);
                    ctx.fill = outer_fill;
                    ctx.instance = outer_instance;
                    ctx.group = outer_group;
                    ctx.path = outer_path;
                    out.extend(nodes?);
                }
                None => ctx.refuse(
                    "syntax-children-without-slot",
                    "`children` belongs in a component that declares `slot`",
                    *span,
                ),
            },
            Node::Element {
                tag,
                positional,
                attrs,
                children,
                span,
                ..
            } => {
                let attrs: Vec<Attr> = attrs
                    .iter()
                    .map(|a| Attr {
                        name: a.name.clone(),
                        value: map_attr_value(a, |e| subst_expr(e, subst)),
                        span: a.span,
                        written: a.written,
                    })
                    .collect();
                let has = |name: &str| attrs.iter().any(|a| a.name == name);
                // A virtualized list that is a panel waits whole
                // (`exact_runner::instance::panel_sites`); its one `for`
                // already owns its rows' state, and must stay its one child.
                let panel = ctx.tabs
                    && !children.is_empty()
                    && attrs
                        .iter()
                        .any(|a| a.name == "role" && subst::is_tabpanel(&a.value))
                    && attrs.iter().all(|a| {
                        a.name != "virtualized"
                            || matches!(subst::literal(&a.value), Expr::Bool(false, _))
                    });
                let tabs = ctx.tabs;
                if has("navigationKey") {
                    ctx.tabs = first || has("navigationBack");
                }
                // Its rows come and go with its window (LLP 1068): a
                // repetition no request may be under.
                let windowed = attrs.iter().any(|a| {
                    a.name == "virtualized"
                        && !matches!(subst::literal(&a.value), Expr::Bool(false, _))
                });
                if windowed {
                    ctx.repeats.push(Repeat::List(*span));
                }
                // @ref LLP 1075.003 §9.14 — a tab panel's contents are made
                // when its tab is first selected: they are one arm, which
                // owns the state of the children used in it, as an `if`'s
                // arm does, so that state starts when the tab is built.
                let children = if panel {
                    let tag = ctx.tag();
                    ctx.lazy_panels.insert(tag);
                    let then = ctx.in_arm(tag, 0, |ctx| inline_nodes(children, subst, ctx, None));
                    then.map(|then| {
                        vec![Node::When {
                            tag,
                            cond: Expr::Bool(true, *span),
                            then,
                            otherwise: Vec::new(),
                            span: *span,
                        }]
                    })
                } else {
                    inline_nodes(children, subst, ctx, None)
                };
                ctx.tabs = tabs;
                if windowed {
                    ctx.repeats.pop();
                }
                out.push(Node::Element {
                    tag: tag.clone(),
                    positional: positional
                        .iter()
                        .map(|e| map_positional(tag, e, |e| subst_expr(e, subst)))
                        .collect(),
                    attrs,
                    children: children?,
                    span: *span,
                    instance: ctx.instance,
                    place: place.map(|step| (step, ctx.slot)),
                    panel: None,
                })
            }
            Node::When {
                cond,
                then,
                otherwise,
                span,
                ..
            } => {
                let tag = ctx.tag();
                let then = ctx.in_arm(tag, 0, |ctx| inline_nodes(then, subst, ctx, Some(siblings)));
                let otherwise = ctx.in_arm(tag, 1, |ctx| {
                    inline_nodes(otherwise, subst, ctx, Some(siblings))
                });
                out.push(Node::When {
                    tag,
                    cond: subst_expr(cond, subst),
                    then: then?,
                    otherwise: otherwise?,
                    span: *span,
                })
            }
            Node::Each {
                var,
                index,
                list,
                key,
                body,
                span,
                ..
            } => {
                let tag = ctx.tag();
                ctx.each_steps.insert(tag, place.expect("for source step"));
                let list = subst_expr(list, subst);
                // A row of a router's tabs or stack is a tab or a screen
                // someone opened; any other `for` repeats as its data does
                // (LLP 1035.005.004 D1).
                let routed = router_rows(&list, ctx);
                match routed {
                    Some(true) => ctx.router_rows.push(var.clone()),
                    Some(false) => {}
                    None => ctx.repeats.push(Repeat::Each(*span)),
                }
                let body = ctx.in_arm(tag, 0, |ctx| inline_nodes(body, subst, ctx, None));
                match routed {
                    Some(true) => drop(ctx.router_rows.pop()),
                    Some(false) => {}
                    None => drop(ctx.repeats.pop()),
                }
                out.push(Node::Each {
                    tag,
                    var: var.clone(),
                    index: index.clone(),
                    list,
                    key: subst_expr(key, subst),
                    body: body?,
                    span: *span,
                })
            }
            Node::Match {
                subject,
                some,
                none,
                span,
                ..
            } => {
                let tag = ctx.tag();
                let body = ctx.in_arm(tag, 0, |ctx| {
                    inline_nodes(&some.1, subst, ctx, Some(siblings))
                });
                let none = ctx.in_arm(tag, 1, |ctx| inline_nodes(none, subst, ctx, Some(siblings)));
                out.push(Node::Match {
                    tag,
                    subject: subst_expr(subject, subst),
                    some: (some.0.clone(), body?),
                    none: none?,
                    span: *span,
                })
            }
        }
        ctx.outer_step = outer;
        ctx.place.truncate(parent);
        ctx.site_depth -= usize::from(is_site);
    }
    Ok(out)
}

/// Whether a `for` over `list` makes the router's rows: `Some(true)` for its
/// tabs (`nav.tabs`), `Some(false)` for a stack (`stack(nav)`, or `t.stack`
/// of a tab `t`), `None` for any other list.
fn router_rows(list: &Expr, ctx: &Ctx<'_>) -> Option<bool> {
    let slot = &ctx.file.routes.as_ref()?.slot;
    match list {
        Expr::Member(of, field, _) if field == "tabs" => {
            matches!(&**of, Expr::Ident(name, _) if name == slot).then_some(true)
        }
        Expr::Member(of, field, _) if field == "stack" => matches!(
            &**of,
            Expr::Ident(name, _) if ctx.router_rows.contains(name)
        )
        .then_some(false),
        Expr::Call(f, args, _) if f == "stack" => {
            matches!(args.as_slice(), [Expr::Ident(name, _)] if name == slot).then_some(false)
        }
        _ => None,
    }
}

// View binders must differ from lifted declarations as well as parent names:
// a substituted derive or provider still reads its component's scope.
// Borrow renamed strings directly; subst_expr retains each reference's span.
fn rename_nodes(
    nodes: &[Node],
    map: &BTreeMap<String, String>,
    n: u32,
    discarded_slots: &BTreeSet<String>,
    source_keys: &mut BTreeMap<crate::Span, String>,
) -> Vec<Node> {
    let binder = |name: &str| format!("{name}#view{n}");
    nodes
        .iter()
        .map(|node| match node {
            Node::Element {
                tag,
                positional,
                attrs,
                children,
                span,
                instance,
                place,
                panel,
            } => Node::Element {
                tag: tag.clone(),
                positional: positional
                    .iter()
                    .map(|e| map_positional(tag, e, |e| renamed_locals(e, map)))
                    .collect(),
                attrs: attrs
                    .iter()
                    .map(|a| Attr {
                        name: a.name.clone(),
                        value: map_attr_value(a, |e| renamed_locals(e, map)),
                        span: a.span,
                        written: a.written,
                    })
                    .collect(),
                children: rename_nodes(children, map, n, discarded_slots, source_keys),
                span: *span,
                instance: *instance,
                place: *place,
                panel: *panel,
            },
            Node::Use {
                name,
                args,
                children,
                span,
            } => Node::Use {
                name: name.clone(),
                args: args
                    .iter()
                    .map(|a| Attr {
                        name: a.name.clone(),
                        value: renamed_locals(&a.value, map),
                        span: a.span,
                        written: a.written,
                    })
                    .collect(),
                // A fill no one renders is not copied; one placeholder keeps the
                // span `syntax-no-slot` names for a slotless component.
                children: if discarded_slots.contains(name) {
                    children
                        .first()
                        .map(|c| Node::Children { span: c.span() })
                        .into_iter()
                        .collect()
                } else {
                    rename_nodes(children, map, n, discarded_slots, source_keys)
                },
                span: *span,
            },
            Node::Children { span } => Node::Children { span: *span },
            Node::When {
                tag,
                cond,
                then,
                otherwise,
                span,
            } => Node::When {
                tag: *tag,
                cond: renamed_locals(cond, map),
                then: rename_nodes(then, map, n, discarded_slots, source_keys),
                otherwise: rename_nodes(otherwise, map, n, discarded_slots, source_keys),
                span: *span,
            },
            Node::Each {
                tag,
                var,
                index,
                list,
                key,
                body,
                span,
            } => {
                // All uses of the same written loop compare its original key,
                // before this use gives each bound variable a fresh name.
                source_keys.entry(*span).or_insert_with(|| {
                    use sha2::{Digest, Sha256};
                    format!("{:x}", Sha256::digest(crate::share::canonical(key)))
                });
                let mut inner = map.clone();
                let fresh = binder(var);
                inner.insert(var.clone(), fresh.clone());
                let index = index.as_ref().map(|i| {
                    let fresh = binder(i);
                    inner.insert(i.clone(), fresh.clone());
                    fresh
                });
                Node::Each {
                    tag: *tag,
                    var: fresh,
                    index,
                    list: renamed_locals(list, map),
                    key: renamed_locals(key, &inner),
                    body: rename_nodes(body, &inner, n, discarded_slots, source_keys),
                    span: *span,
                }
            }
            Node::Match {
                tag,
                subject,
                some,
                none,
                span,
            } => {
                let mut inner = map.clone();
                let fresh = binder(&some.0);
                inner.insert(some.0.clone(), fresh.clone());
                Node::Match {
                    tag: *tag,
                    subject: renamed_locals(subject, map),
                    some: (
                        fresh,
                        rename_nodes(&some.1, &inner, n, discarded_slots, source_keys),
                    ),
                    none: rename_nodes(none, map, n, discarded_slots, source_keys),
                    span: *span,
                }
            }
        })
        .collect()
}

// Style and surface names are syntax; only their conditions and arguments are values. `DataTransfer(…)` has no
// value of its own either: each argument is its own binding (LLP 1094.000 D1), so each is a value by itself.
fn map_attr_value(a: &Attr, mut f: impl FnMut(&Expr) -> Expr) -> Expr {
    match (a.name.as_str(), &a.value) {
        ("class", e) => crate::class::map_conds(e, &mut f),
        ("surface", Expr::Call(name, args, span)) => {
            Expr::Call(name.clone(), args.iter().map(f).collect(), *span)
        }
        ("dataTransfer", Expr::Call(name, args, span)) => {
            let args = args.iter().map(|arg| match arg {
                Expr::NamedArg(n, value, at) => Expr::NamedArg(n.clone(), Box::new(f(value)), *at),
                other => f(other),
            });
            Expr::Call(name.clone(), args.collect(), *span)
        }
        ("surface", e) => e.clone(),
        (_, e) => f(e),
    }
}

fn map_positional(tag: &str, e: &Expr, f: impl FnOnce(&Expr) -> Expr) -> Expr {
    if crate::ast::is_input_switch(tag, e)
        || crate::ast::is_input_multiple(tag, e)
        || crate::ast::is_scroll_document(tag, e)
    {
        e.clone()
    } else {
        f(e)
    }
}

/// Whether a statement of `body`, in a called action's too, is `name(…)`.
fn commands(body: &[Stmt], name: &str) -> bool {
    Stmt::walk(body).any(|s| matches!(s, Stmt::Command { name: n, .. } if n == name))
}

/// A lifted body whose same-component calls pass each callee's needed captures
/// first (LLP 1089 D9: a call's arguments are the callee's whole parameter
/// list). Marked prop/inject calls (`@call:…`) are absent from `captures` and
/// stay untouched; unexpanded invalid calls whose callee needs captures this
/// caller does not hold also stay untouched so no unbound `@capture:` is added.
fn with_captures(
    mut body: Vec<Stmt>,
    captures: &BTreeMap<&str, Vec<(&str, crate::Span)>>,
    held: &BTreeSet<&str>,
) -> Vec<Stmt> {
    if captures.values().all(Vec::is_empty) {
        return body;
    }
    let mut stack: Vec<&mut [Stmt]> = vec![body.as_mut_slice()];
    while let Some(stmts) = stack.pop() {
        for s in stmts {
            match s {
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if !otherwise.is_empty() {
                        stack.push(otherwise.as_mut_slice());
                    }
                    if !then.is_empty() {
                        stack.push(then.as_mut_slice());
                    }
                }
                Stmt::Match { some, none, .. } => {
                    if !none.is_empty() {
                        stack.push(none.as_mut_slice());
                    }
                    if !some.1.is_empty() {
                        stack.push(some.1.as_mut_slice());
                    }
                }
                Stmt::Call {
                    action,
                    args,
                    body: inner,
                    span,
                    ..
                } => {
                    if let Some(callee) = captures
                        .get(action.as_str())
                        .filter(|c| !c.is_empty() && c.iter().all(|(n, _)| held.contains(n)))
                    {
                        let id = |&(n, at): &(&str, crate::Span)| Expr::Ident(n.to_owned(), at);
                        let mut all: Vec<Expr> = callee.iter().map(id).collect();
                        all.append(args);
                        *args = all;
                        let mut lets: Vec<Stmt> = callee
                            .iter()
                            .map(|c| Stmt::Let {
                                name: c.0.to_owned(),
                                expr: id(c),
                                span: *span,
                            })
                            .collect();
                        let skip = lets.len();
                        lets.append(inner);
                        *inner = lets;
                        if skip < inner.len() {
                            stack.push(&mut inner[skip..]);
                        }
                    } else if !inner.is_empty() {
                        stack.push(inner.as_mut_slice());
                    }
                }
                _ => {}
            }
        }
    }
    body
}

/// A lifted body whose calls of an action prop or injected action, at
/// every position, are marked with the action it named, its curried
/// arguments first, for [`calls::resolve`].
fn call_marked(
    mut body: Vec<Stmt>,
    called: &BTreeMap<String, (String, Vec<Expr>, crate::Span)>,
) -> Vec<Stmt> {
    if called.is_empty() {
        return body;
    }
    let mut stack: Vec<&mut [Stmt]> = vec![body.as_mut_slice()];
    while let Some(stmts) = stack.pop() {
        for s in stmts {
            match s {
                Stmt::Command { name, args, span } => {
                    if let Some((target, held, binding)) = called.get(name.as_str()) {
                        let authored = args.len();
                        let mut all = held.clone();
                        all.extend(std::mem::take(args));
                        *s = Stmt::Call {
                            action: format!("{}{target}", calls::MARK),
                            args: all,
                            body: Vec::new(),
                            authored,
                            curried: 0,
                            binding: Some(*binding),
                            span: *span,
                        };
                    }
                }
                Stmt::If {
                    then, otherwise, ..
                } => {
                    if !otherwise.is_empty() {
                        stack.push(otherwise.as_mut_slice());
                    }
                    if !then.is_empty() {
                        stack.push(then.as_mut_slice());
                    }
                }
                Stmt::Match { some, none, .. } => {
                    if !none.is_empty() {
                        stack.push(none.as_mut_slice());
                    }
                    if !some.1.is_empty() {
                        stack.push(some.1.as_mut_slice());
                    }
                }
                Stmt::Call { body: inner, .. } => {
                    if !inner.is_empty() {
                        stack.push(inner.as_mut_slice());
                    }
                }
                _ => {}
            }
        }
    }
    body
}
