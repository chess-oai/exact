//! A task's schedule and, for a gated task (LLP 1092 D7, D9), its gate and
//! key: `when` takes a bool, and a key is a string, number or bool, as a
//! `for` key is.

use super::{infer, Scope, Shapes, Sink, Ty, TypeError};
use contract_syntax::{Component, Expanded, Expr, Owner};
use std::collections::BTreeSet;

pub(crate) mod sequences;

/// The component's declared name, rather than the program-unique name scoping
/// may have generated (`Comments__ui`).
fn declared_name(c: &Component) -> &str {
    c.params
        .identity
        .as_deref()
        .and_then(|identity| identity.rsplit_once('#'))
        .map_or(c.name.as_str(), |(_, name)| name)
}

/// A resource over a list stays at the root, where its request count is explicit.
pub(crate) fn child_owns(root: &str, child: &Component) -> String {
    let name = declared_name(child);
    let r = child.resources.iter().find(|r| r.each.is_some()).unwrap();
    let example = format!("{}{}", lower_first(name), upper_first(&r.name));
    format!(
        "only the root, the root file's first component (`{root}`), may declare a resource over a list (`resource {} = {}(…) for …`, one request per element). Declare it in `{root}` (`resource {example} = {}(…) for …`) and pass its answers down to `{name}` as a prop (docs/contract-for-agents.md, \"A feature's requests\")",
        r.name, r.source, r.source
    )
}

/// A child's state initializer that reads the child's own resource, itself
/// or through a derive (LLP 1035.005.004 D2): an initializer runs once, when
/// the instance is made, before its requests are asked.
pub(crate) fn reads_own_request(child: &Component) -> Option<TypeError> {
    let requests: Vec<&str> = child
        .resources
        .iter()
        .filter(|r| !contract_syntax::inline::reads_device(r))
        .map(|r| r.name.as_str())
        .collect();
    if requests.is_empty() {
        return None;
    }
    // Every name that reads a request: the requests, and the derives that
    // read one, to a fixed point.
    let mut reading: Vec<&str> = requests.clone();
    loop {
        let more: Vec<&str> = child
            .derives
            .iter()
            .filter(|d| !reading.contains(&d.name.as_str()))
            .filter(|d| reading.iter().any(|n| reads_free(&d.expr, n)))
            .map(|d| d.name.as_str())
            .collect();
        if more.is_empty() {
            break;
        }
        reading.extend(more);
    }
    child.states.iter().find_map(|st| {
        let name = reading.iter().find(|n| reads_free(&st.expr, n))?;
        let request = requests
            .iter()
            .find(|r| *r == name)
            .map_or_else(|| format!("`{name}`, which reads a resource"), |r| format!("its resource `{r}`"));
        Some(TypeError::rejected("type-state-reads-request", format!(
                "`state {}` in `{}` reads {request}: a state's initializer runs once, when the instance is made, before its resources are asked, so it would see only the placeholder. Read it in a `derive` or in the view, or set the state from an action that runs once the answer is there",
                st.name, declared_name(child)
            ), st.span))
    })
}

/// A child's state initializer that reads, through a prop, a resource or a
/// mutation of a component around it whose instance is the same: the two uses
/// have no region between them, so their states start together, before the
/// instance's requests (LLP 1035.005.004 D2).
pub(crate) fn starts_from_request(ex: &Expanded) -> Vec<TypeError> {
    let (root, name) = (&ex.root, |n: u32| &ex.instances[n as usize].component);
    let resources = (root.resources.iter())
        .zip(ex.resource_owners.iter().zip(&ex.resource_instances))
        .map(|(r, at)| (r.name.as_str(), "resource", at));
    let mutations = (root.mutations.iter())
        .zip(ex.mutation_owners.iter().zip(&ex.mutation_instances))
        .map(|(m, at)| (m.name.as_str(), "mutation", at));
    let requests: Vec<_> = (resources.chain(mutations))
        .filter(|(.., (owner, _))| **owner != Owner::Root)
        .collect();
    let read = |n: &str| {
        (root.derives.iter().find(|d| d.name == n).map(|d| &d.expr))
            .or_else(|| ex.thunks.iter().find(|t| t.name == n).map(|t| &t.expr))
    };
    (root.states.iter())
        .zip(ex.owners.iter().zip(&ex.state_instances))
        .filter_map(|(state, (owner, &at))| {
            let (request, kind, (_, &of)) = requests.iter().find(|(request, _, (o, &of))| {
                *o == owner && of != at && reads_through(&state.expr, request, &read, &mut BTreeSet::new())
            })?;
            let shown = |n: &str| n.split('#').next().unwrap_or_default().to_string();
            let (seen, told) = match *kind {
                "resource" => ("its placeholder", ", set the state from an action that runs once the answer is there"),
                _ => ("`none`", ""),
            };
            Some(TypeError::rejected("type-state-reads-request", format!(
                    "`state {}` in `{}` starts from a prop that reads the {kind} `{}` of `{}`: with no `if`, `match` or `for` between the two, they start together, and a state's initializer runs once, before its instance's requests are asked, so it would see only {seen}. Read the prop in a `derive` or in the view{told}, or use `{}` inside an `if` that waits for the answer",
                    shown(&state.name), name(at), shown(request), name(of), name(at)
                ), ex.instances[at as usize].span))
        })
        .collect()
}

/// Whether `e` reads `name`, itself or through the derives and instance
/// expressions `read` gives, each looked into once (`seen`).
fn reads_through<'a>(
    e: &'a Expr,
    name: &str,
    read: &impl Fn(&str) -> Option<&'a Expr>,
    seen: &mut BTreeSet<&'a str>,
) -> bool {
    match e {
        Expr::Ident(n, _) if n == name => true,
        Expr::Ident(n, _) => {
            seen.insert(n) && read(n).is_some_and(|e| reads_through(e, name, read, seen))
        }
        _ => (e.operands()).any(|operand| reads_through(operand, name, read, seen)),
    }
}

/// The refusal of a use of a component that declares a request under a
/// repetition its data sizes (LLP 1035.005.004 D1): each row would ask on its
/// own, with nothing at the use saying so. The root's resource over a list
/// asks for every element in one line its author wrote.
pub(crate) fn repeated_owner(
    file: &contract_syntax::File,
    u: &contract_syntax::OwnedUse,
    repeat: contract_syntax::Repeat,
) -> TypeError {
    let root = file.components.first().map_or("", |c| c.name.as_str());
    let comp = file.components.iter().find(|c| c.name == u.component);
    let name = file
        .names
        .written
        .get(&u.span)
        .map(String::as_str)
        .or_else(|| comp.map(declared_name))
        .unwrap_or(u.component.as_str());
    let first = comp.and_then(|c| {
        c.resources
            .iter()
            .find(|r| !contract_syntax::inline::reads_device(r))
    });
    let around = match repeat {
        contract_syntax::Repeat::Each(at) => {
            format!("a `for` over data (line {})", at.line)
        }
        contract_syntax::Repeat::List(at) => format!(
            "a virtualized list (line {}), whose rows its window makes and retires as it scrolls",
            at.line
        ),
    };
    if let Some(t) = comp.and_then(|c| c.tasks.first()) {
        return TypeError::rejected("type-child-resource", format!("`{name}` declares `task {}`, and this use is under {around}: each row would start its own task. Use the component in a tab, screen or `if` arm; for a data-sized list, keep the task in `{root}` and pass its values and actions to the rows", t.name), u.span);
    }
    let Some((r, source)) = first.map(|r| {
        let source = file
            .modules
            .iter()
            .find(|m| m.name == r.source)
            .map_or(r.source.as_str(), |m| m.declared.as_str());
        (r.name.as_str(), source)
    }) else {
        // It owns only mutations (D6): each row would send and run its
        // `then` on its own.
        let m = comp
            .and_then(|c| c.mutations.first())
            .map_or("sent", |m| m.name.as_str());
        let example = format!("{}{}", lower_first(name), upper_first(m));
        return TypeError::rejected("type-child-resource", format!(
                "`{name}` declares `mutation {m}`, and this use is under {around}: each row would send `{m}` and run its `then` on its own. A component that owns requests is used where its instances are tabs, screens or `if` arms. Declare the mutation in `{root}` (`mutation {example} as shape …`) and pass each row an action that sends it (docs/contract-for-agents.md, \"A feature's requests\")"
            ), u.span);
    };
    let example = format!("{}{}", lower_first(name), upper_first(r));
    TypeError::rejected("type-child-resource", format!(
            "`{name}` declares `resource {r}`, and this use is under {around}: each row would ask `{source}` on its own, with nothing here saying how many. A component that owns requests is used where its instances are tabs, screens or `if` arms. For one request per row, declare it in `{root}` over the list, `resource {example} = {source}(x) for x in … key=…`, and pass each row its answer as a prop (docs/contract-for-agents.md, \"A feature's requests\")"
        ), u.span)
}

/// A package's component that owns a request to a source or send its own
/// package's module does not declare (LLP 1035.005.004 D7): the app grants what
/// a package's module declares, so a package asks and sends only through its
/// own. The refusal quotes the call by the name its file wrote, and names the
/// component and what it asks as they are declared: a program-unique name may
/// be generated (`Comments__ui`, `ping__exact`).
pub(crate) fn foreign_source(file: &contract_syntax::File, child: &Component) -> Option<TypeError> {
    use contract_syntax::ModuleKind;
    let package = child.params.package.as_deref()?;
    let own = || file.modules.iter().filter(|m| m.package == package);
    // A name in scope identifies its module uniquely; a bare declared name
    // without a `use` is the app's data, not the package's own.
    let reads = |source: &str| own().any(|m| m.kind == ModuleKind::Source && m.name == source);
    let sends = |source: &str| {
        reads(source) || own().any(|m| m.kind == ModuleKind::Send && m.name == source)
    };
    let effects: BTreeSet<_> = file
        .modules
        .iter()
        .filter(|m| m.kind == ModuleKind::Send && m.answers.is_none())
        .map(|m| m.name.as_str())
        .collect();
    let written = |span| file.names.written.get(&span).map(String::as_str);
    let name = declared_name(child);
    // `kind` and `answers` are what the call needs of a module: a resource
    // reads a source, a `send` a send that answers, a statement one that
    // answers nothing.
    let foreign = |what: String, source: &str, span, kind: ModuleKind, answers: bool| {
        let module = file.modules.iter().find(|m| m.name == source);
        let declared = module.map_or(source, |m| m.declared.as_str());
        let asked = match module {
            Some(m) => format!("`{}`'s `{declared}`", m.package),
            None => format!("`{source}`"),
        };
        // The package's own module of that declared name, which the call does
        // not reach: it names another package's, or writes the name without
        // a `use`.
        let same = own().find(|o| o.declared == declared);
        let not = match (same, module) {
            (None, _) => format!("which `{package}`'s module does not declare"),
            (Some(_), Some(_)) => format!("not `{package}`'s own"),
            (Some(_), None) => format!("which no `use` makes `{package}`'s own"),
        };
        let fits = |o: &contract_syntax::ModuleDecl| {
            o.kind == kind && o.answers.is_some() == answers && !o.data_only
        };
        let repair = match same {
            Some(o) if fits(o) => format!("Use `{package}`'s own `{declared}`, or make"),
            // An interface declares a name once, so only the app is left.
            Some(_) => "Make".to_owned(),
            None => format!("Declare `{declared}` in `{package}`'s `exact.json`, or make"),
        };
        let passed = if effects.contains(source) {
            "an action prop that sends it"
        } else {
            "its answer as a prop"
        };
        TypeError::rejected("type-package-source", format!(
                "`{name}` comes from the package `{package}`, and its {what} asks {asked}, {not}: a package's component owns requests only to its own package's sources, which the app grants. {repair} the request in the app and pass `{name}` {passed}"
            ), span)
    };
    if let Some(r) = child.resources.iter().find(|r| {
        !contract_syntax::inline::DEVICE_FACTS.contains(&r.source.as_str()) && !reads(&r.source)
    }) {
        let written = written(r.span).unwrap_or(&r.source);
        return Some(foreign(
            format!("`resource {} = {written}(…)`", r.name),
            &r.source,
            r.span,
            ModuleKind::Source,
            true,
        ));
    }
    child.actions.iter().find_map(|a| {
        let (target, source, span) = first_send(&a.body, &|source| !sends(source), &effects)?;
        let written = written(span).unwrap_or(source);
        let what = match target {
            Some(target) => format!("`send {target} = {written}(…)`"),
            None => format!("`{written}(…)`"),
        };
        let answers = target.is_some();
        Some(foreign(what, source, span, ModuleKind::Send, answers))
    })
}

/// The first send in `stmts` whose source `pick` takes, including a module's
/// no-answer send written as a command: its target (a command has none),
/// source and span.
fn first_send<'a>(
    stmts: &'a [contract_syntax::Stmt],
    pick: &dyn Fn(&str) -> bool,
    effects: &BTreeSet<&str>,
) -> Option<(Option<&'a str>, &'a str, contract_syntax::Span)> {
    use contract_syntax::Stmt;
    Stmt::walk(stmts).find_map(|st| match st {
        Stmt::Send {
            target,
            source,
            span,
            ..
        } if pick(source) => Some((Some(target.as_str()), source.as_str(), *span)),
        Stmt::Command { name, span, .. } if effects.contains(name.as_str()) && pick(name) => {
            Some((None, name.as_str(), *span))
        }
        _ => None,
    })
}

/// Whether `e` reads `name` free.
fn reads_free(e: &Expr, name: &str) -> bool {
    matches!(e, Expr::Ident(n, _) if n == name)
        || e.scoped_operands()
            .any(|(child, binds)| !binds.contains(name) && reads_free(child, name))
}

/// `s` with its first letter lowercased: a feature's prefix.
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_lowercase().chain(c).collect())
}

/// `s` with its first letter uppercased: a name after a prefix.
fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Check every task of `c` in the component's scope.
pub(crate) fn check_task(
    t: &contract_syntax::Task,
    scope: &Scope,
    shapes: &Shapes,
    sink: &mut Sink,
) {
    match infer(&t.timer.0, scope, shapes) {
        Ok(Ty::Number | Ty::Unknown) => {}
        Ok(ty) if t.is_computed_delay() => sink.push(TypeError::rejected(
            "type-task-delay",
            format!("an `after` delay is a number of milliseconds; this one is {ty}"),
            t.timer.0.span(),
        )),
        Ok(_) => sink.push(TypeError::rejected(
            "type-timer",
            "a task needs a number of milliseconds",
            t.timer.2,
        )),
        Err(e) => sink.push(e),
    }
    check_gate(t.gate.as_ref(), t.key.as_ref(), "task", scope, shapes, sink);
}

/// A gate takes a bool, and a key is a string, number or bool, as a `for`
/// key is: a task's, and a sequence's (LLP 1125 D2).
pub(crate) fn check_gate(
    gate: Option<&Expr>,
    key: Option<&Expr>,
    what: &str,
    scope: &Scope,
    shapes: &Shapes,
    sink: &mut Sink,
) {
    if let Some(gate) = gate {
        match infer(gate, scope, shapes) {
            Ok(Ty::Bool | Ty::Unknown) => {}
            Ok(ty) => sink.push(TypeError::rejected(
                "type-task-gate",
                gate_message(gate, &ty),
                gate.span(),
            )),
            Err(e) => sink.push(e),
        }
    }
    if let Some(key) = key {
        match infer(key, scope, shapes) {
            Ok(Ty::String | Ty::Enum(_) | Ty::Number | Ty::Bool | Ty::Unknown) => {}
            Ok(ty) => sink.push(TypeError::rejected("type-task-key", format!(
                    "a {what}'s `key=` is a string, number or bool, as a `for` key is; this one is {ty}"
                ), key.span())),
            Err(e) => sink.push(e),
        }
    }
}

/// "`when` takes a bool; `toast` is a string; write `toast != ""`".
fn gate_message(gate: &Expr, ty: &Ty) -> String {
    let (what, fix) = match gate {
        Expr::Ident(name, _) => (
            format!("`{name}` is a {ty}"),
            match ty {
                Ty::String | Ty::Enum(_) => format!("; write `{name} != \"\"`"),
                Ty::Number => format!("; write `{name} != 0`"),
                Ty::List(_) => format!("; write `{name}.length > 0`"),
                _ => String::new(),
            },
        ),
        _ => (format!("this condition is a {ty}"), String::new()),
    };
    format!("`when` takes a bool; {what}{fix}")
}
