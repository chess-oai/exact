//! Infer action interfaces once, then propagate requirements over bindings.
//! @ref LLP 1035.005 D2: invocation, declaration and binding in one diagnostic.

use super::{handler_arity, AnalyzeError, Related, HANDLERS};
use contract_checking::{Checking, View};
use contract_syntax::{Expr, Span};
use contract_types::{Ref, Scope, Ty};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::rc::Rc;

/// A non-action provider still shadows an outer action of the same name.
type Providers = HashMap<String, Option<Binding>>;

#[derive(Clone)]
struct Origin {
    invocation: Span,
    declaration: Span,
}

#[derive(Clone)]
struct Need {
    min: usize,
    max: usize,
    low: Origin,
    high: Origin,
    /// The event's optional record, the slot past `min` (`handler_accepts`).
    record: Option<&'static str>,
}
impl Need {
    fn shifted(&self, bound: usize) -> Self {
        Self {
            min: self.min + bound,
            max: self.max + bound,
            ..self.clone()
        }
    }
    /// The record a count of parameters ends with, when that count is
    /// only this invocation's because of its event's optional record.
    fn record_only(&self, n: usize) -> Option<&'static str> {
        self.record.filter(|_| n == self.max && self.min < self.max)
    }
    fn description(&self) -> String {
        match self.record {
            _ if self.min == self.max => self.min.to_string(),
            Some(record) => format!("{} (or {}, the last its `{record}`)", self.min, self.max),
            None => format!("{} or {}", self.min, self.max),
        }
    }
}
struct Interface {
    name: String,
    declaration: Option<Span>,
    need: Option<Need>,
}
#[derive(Clone)]
enum Target {
    Interface(usize),
    Action { name: String, params: Vec<Ty> },
}
#[derive(Clone)]
struct Binding {
    target: Target,
    bound: usize,
    span: Span,
}
#[derive(Clone)]
struct Edge {
    to: usize,
    bound: usize,
    span: Span,
}
struct Graph<'a> {
    checking: &'a Checking<'a>,
    // Explicit props followed by injects, matching Ref::Prop's indices.
    params: Vec<Vec<Option<usize>>>,
    // Ambient provider channels also cross components that do not inject them.
    contexts: Vec<BTreeMap<String, usize>>,
    interfaces: Vec<Interface>,
    edges: Vec<Vec<Edge>>,
    concrete: Vec<(usize, Binding)>,
    queue: VecDeque<usize>,
}

pub(super) fn check(checking: &Checking<'_>) -> Result<(), AnalyzeError> {
    let mut graph = Graph {
        checking,
        params: Vec::new(),
        contexts: Vec::new(),
        interfaces: Vec::new(),
        edges: Vec::new(),
        concrete: Vec::new(),
        queue: VecDeque::new(),
    };
    let carried = carried(checking);
    for (ci, c) in checking.declarations().enumerate() {
        let mut contexts = BTreeMap::new();
        for name in &carried[ci] {
            let declared = c.injects().iter().find(|p| &p.name == name);
            let id = graph.interface(format!("{}.{}", c.name(), name), declared.map(|p| p.span));
            contexts.insert(name.clone(), id);
        }
        let mut params = Vec::new();
        for (i, p) in c.props().iter().enumerate() {
            params.push(
                matches!(c.prop_types()[i], Ty::Action(_))
                    .then(|| graph.interface(format!("{}.{}", c.name(), p.name), Some(p.span))),
            );
        }
        for (i, p) in c.injects().iter().enumerate() {
            params.push(
                matches!(c.prop_types()[c.props().len() + i], Ty::Action(_))
                    .then(|| contexts[&p.name]),
            );
        }
        graph.params.push(params);
        graph.contexts.push(contexts);
    }
    if graph.interfaces.is_empty() {
        return Ok(());
    }
    // A component that never renders `children` never mounts its fill
    // (LLP 1017 P4b). A `slot` line reads its own component's scope, as a
    // `provide` line does, and joins the providers of each rendered fill
    // (LLP 1006 §2).
    let discarded = checking.discarded_slots();
    debug_assert_eq!(discarded.len(), checking.declarations().len());
    let exposures: Vec<Vec<(String, Option<Binding>)>> = checking
        .declarations()
        .enumerate()
        .map(|(ci, c)| {
            if c.exposes().is_empty() || discarded[ci] {
                return Vec::new();
            }
            let view = checking.authored(ci);
            let scope = view.scope();
            c.exposes()
                .iter()
                .map(|b| (b.name.clone(), graph.binding(ci, &b.expr, scope, b.span)))
                .collect()
        })
        .collect();
    let count = checking.declarations().len();
    let mut own_steps: Vec<Vec<Step>> = (0..count).map(|_| Vec::new()).collect();
    let mut fill_steps: Vec<Vec<Step>> = (0..count).map(|_| Vec::new()).collect();
    for (ci, c) in checking.declarations().enumerate() {
        let view = checking.authored(ci);
        let scope = view.scope();
        // The component's `provide` section covers its whole view (LLP
        // 1035.005.000 D9); a rendered slot fill is collected under its target
        // slot and replayed at that component's `children` site so slot form
        // orders diagnostics the same as its `provide` twin.
        let providers = c
            .provides()
            .iter()
            .map(|b| (b.name.clone(), graph.binding(ci, &b.expr, scope, b.span)))
            .collect();
        graph.collect_steps(
            ci,
            &view,
            providers,
            &discarded,
            &exposures,
            &mut own_steps,
            &mut fill_steps,
        );
    }
    graph.replay_steps(&own_steps, &fill_steps)?;
    while let Some(id) = graph.queue.pop_front() {
        let need = graph.interfaces[id]
            .need
            .clone()
            .expect("queued requirement");
        for edge in graph.edges[id].clone() {
            graph.require(edge.to, need.shifted(edge.bound), Some(edge.span))?;
        }
    }
    for (id, binding) in &graph.concrete {
        let Some(need) = &graph.interfaces[*id].need else {
            continue;
        };
        let Target::Action { name, params } = &binding.target else {
            unreachable!()
        };
        let arity = params.len();
        let remaining = arity.checked_sub(binding.bound);
        // The record's slot takes the record (`handler_accepts`).
        let record = |n: usize| match need.record {
            Some(record) if n == need.max && need.min < need.max => {
                matches!(params.last(), Some(Ty::Record(r)) if r == record)
                    || matches!(params.last(), Some(Ty::Unknown))
            }
            _ => true,
        };
        if remaining.is_some_and(|n| (need.min..=need.max).contains(&n) && record(n)) {
            continue;
        }
        let origin = if remaining.is_some_and(|n| n < need.min) {
            &need.low
        } else {
            &need.high
        };
        let mut error = refusal(
            format!("`{}` requires {} action parameter(s), but this binding to `{name}` supplies {} of its {arity}",
                graph.interfaces[*id].name, need.description(), binding.bound),
            origin.invocation,
            origin.declaration,
            binding.span,
            remaining.map_or_else(
                || format!("binding to `{name}` supplies more arguments than it accepts"),
                |n| format!("bound to `{name}` here; {n} parameter(s) remain")),
        );
        if let Some(span) = graph.interfaces[*id].declaration {
            if span != origin.declaration {
                error.related.push(Related {
                    span,
                    note: "forwarded action interface declared here".into(),
                });
            }
        }
        return Err(error);
    }
    Ok(())
}

/// Only channels reachable from an action inject cross a component.
fn carried(checking: &Checking<'_>) -> Vec<BTreeSet<String>> {
    let uses: Vec<BTreeSet<usize>> = (0..checking.declarations().len())
        .map(|ci| {
            checking
                .authored(ci)
                .walk()
                .filter_map(|node| {
                    let (declaration, _, _) = node.component_use()?;
                    declaration
                })
                .collect()
        })
        .collect();
    let provided: Vec<BTreeSet<&str>> = (checking.declarations())
        .map(|c| c.provides().iter().map(|b| b.name.as_str()).collect())
        .collect();
    let mut carried: Vec<BTreeSet<String>> = checking
        .declarations()
        .map(|c| {
            (c.injects().iter().enumerate())
                .filter(|(i, _)| matches!(c.prop_types()[c.props().len() + i], Ty::Action(_)))
                .map(|(_, p)| p.name.clone())
                .collect()
        })
        .collect();
    let mut parents = vec![Vec::new(); carried.len()];
    for (parent, children) in uses.iter().enumerate() {
        for &child in children {
            parents[child].push(parent);
        }
    }
    let mut queue: VecDeque<_> = carried
        .iter()
        .enumerate()
        .flat_map(|(ci, names)| names.iter().map(move |name| (ci, name.clone())))
        .collect();
    while let Some((child, name)) = queue.pop_front() {
        for &parent in &parents[child] {
            if !provided[parent].contains(name.as_str()) && carried[parent].insert(name.clone()) {
                queue.push_back((parent, name.clone()));
            }
        }
    }
    carried
}

fn refusal(
    message: String,
    span: Span,
    declaration: Span,
    other: Span,
    note: String,
) -> AnalyzeError {
    AnalyzeError {
        id: "analyze-action-arity",
        message,
        span,
        related: vec![
            Related {
                span: declaration,
                note: "action interface declared here".into(),
            },
            Related { span: other, note },
        ],
    }
}

/// One graph action collected during view traversal, replayed with slot fills
/// spliced at their target component's `children` site.
enum Step {
    Error(AnalyzeError),
    Require { id: usize, need: Need },
    Connect { id: usize, binding: Binding },
    Edge { from: usize, edge: Edge },
    Children(usize),
}

impl Graph<'_> {
    fn interface(&mut self, name: String, declaration: Option<Span>) -> usize {
        let id = self.interfaces.len();
        self.interfaces.push(Interface {
            name,
            declaration,
            need: None,
        });
        self.edges.push(Vec::new());
        id
    }

    fn require(
        &mut self,
        id: usize,
        need: Need,
        binding: Option<Span>,
    ) -> Result<(), AnalyzeError> {
        let entry = &mut self.interfaces[id];
        if let Some(old) = &mut entry.need {
            // A count one invocation fills with its event's record and the
            // other with an argument or payload serves neither: narrow both
            // ranges to the counts they agree on (`Need::record_only`).
            let agreed: Vec<usize> = (need.min.max(old.min)..=need.max.min(old.max))
                .filter(|&n| need.record_only(n) == old.record_only(n))
                .collect();
            if need.min > old.max || old.min > need.max || agreed.is_empty() {
                let (incoming, previous) = if need.min > old.max {
                    (&need.low, &old.high)
                } else {
                    (&need.high, &old.low)
                };
                let mut error = refusal(
                    format!(
                        "`{}` has incompatible action requirements: {} and {} parameter(s)",
                        entry.name,
                        old.description(),
                        need.description()
                    ),
                    incoming.invocation,
                    entry.declaration.unwrap_or(incoming.declaration),
                    previous.invocation,
                    "incompatible invocation required here".into(),
                );
                if let Some(span) = binding {
                    error.related.push(Related {
                        span,
                        note: "forwarded through this binding".into(),
                    });
                }
                return Err(error);
            }
            let need = Need {
                min: agreed[0],
                max: agreed[agreed.len() - 1],
                ..need
            };
            if need.min <= old.min && need.max >= old.max {
                return Ok(());
            }
            if need.min > old.min {
                old.min = need.min;
                old.low = need.low;
            }
            if need.max < old.max {
                // Below its record's count, the record no longer ends it.
                if old.record_only(old.max).is_some() {
                    old.record = need.record;
                }
                old.max = need.max;
                old.high = need.high;
            }
        } else {
            entry.need = Some(need);
        }
        self.queue.push_back(id);
        Ok(())
    }

    fn binding(&self, ci: usize, expr: &Expr, scope: &Scope, span: Span) -> Option<Binding> {
        let (name, bound) = match expr {
            Expr::Ident(name, _) => (name, 0),
            Expr::Call(name, args, _) => {
                // Expression calls use the function namespace before actions.
                if self.checking.shapes().fns.contains_key(name) {
                    return None;
                }
                (name, args.len())
            }
            _ => return None,
        };
        let (reference, ty) = scope.lookup(name)?;
        let Ty::Action(params) = ty else { return None };
        let target = match reference {
            Ref::Action(_) => Target::Action {
                name: name.clone(),
                params: params.clone(),
            },
            Ref::Prop(pi) => Target::Interface(self.params[ci][pi as usize]?),
            _ => return None,
        };
        Some(Binding {
            target,
            bound,
            span,
        })
    }

    fn connect(&mut self, id: usize, binding: Binding) {
        match binding.target {
            Target::Interface(to) => self.edges[id].push(Edge {
                to,
                bound: binding.bound,
                span: binding.span,
            }),
            Target::Action { .. } => self.concrete.push((id, binding)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn collect_steps(
        &self,
        ci: usize,
        nodes: &View<'_>,
        providers: Providers,
        discarded: &[bool],
        exposures: &[Vec<(String, Option<Binding>)>],
        own_steps: &mut [Vec<Step>],
        fill_steps: &mut [Vec<Step>],
    ) {
        for (node, scope, (providers, slot_owner)) in nodes.scoped_pruning(
            (Rc::new(providers), None::<usize>),
            |visit, _, (active, slot_owner), _| {
                let Some((Some(target), _, _)) = visit.component_use() else {
                    return Some((Rc::clone(active), *slot_owner));
                };
                if discarded[target] {
                    return None;
                }
                let inner = if exposures[target].is_empty() {
                    Rc::clone(active)
                } else {
                    let mut map = (**active).clone();
                    for (name, binding) in &exposures[target] {
                        map.insert(name.clone(), binding.clone());
                    }
                    Rc::new(map)
                };
                Some((inner, Some(target)))
            },
        ) {
            let scope = &scope;
            let dest = match slot_owner {
                Some(target) => &mut fill_steps[target],
                None => &mut own_steps[ci],
            };
            if node.is_slot() {
                dest.push(Step::Children(ci));
            } else if let Some((tag, _, attrs)) = node.element() {
                let control = contract_syntax::payload_control(tag, attrs);
                for attr in attrs {
                    if !HANDLERS.contains(&attr.name.as_str()) {
                        continue;
                    }
                    let event = contract_syntax::typed_event(&attr.name, control);
                    let (name, given) = match &attr.value {
                        Expr::Ident(name, _) => (name, 0),
                        Expr::Call(name, args, _) => (name, args.len()),
                        _ => continue,
                    };
                    let Some((Ref::Prop(pi), Ty::Action(_))) = scope.lookup(name) else {
                        continue;
                    };
                    let Some(id) = self.params[ci][pi as usize] else {
                        continue;
                    };
                    let declaration = self.interfaces[id]
                        .declaration
                        .expect("authored action parameter");
                    let Some(range) = handler_arity(event, given) else {
                        dest.push(Step::Error(refusal(
                            format!(
                                "`{}=` does not accept explicitly bound arguments",
                                attr.name
                            ),
                            attr.span,
                            declaration,
                            attr.value.span(),
                            "remove the explicit arguments here".into(),
                        )));
                        continue;
                    };
                    let origin = Origin {
                        invocation: attr.value.span(),
                        declaration,
                    };
                    dest.push(Step::Require {
                        id,
                        need: Need {
                            min: *range.start(),
                            max: *range.end(),
                            record: contract_types::event_record(event),
                            low: origin.clone(),
                            high: origin,
                        },
                    });
                }
            } else if let Some((declaration, _, args)) = node.component_use() {
                let target = declaration.expect("checked component invocation");
                for (i, p) in self.checking.declaration(target).props().iter().enumerate() {
                    let Some(id) = self.params[target][i] else {
                        continue;
                    };
                    let Some(arg) = args.iter().find(|arg| arg.name == p.name) else {
                        continue;
                    };
                    if let Some(binding) = self.binding(ci, &arg.value, scope, arg.span) {
                        dest.push(Step::Connect { id, binding });
                    }
                }
                for (name, id) in &self.contexts[target] {
                    match providers.get(name) {
                        Some(Some(binding)) => dest.push(Step::Connect {
                            id: *id,
                            binding: binding.clone(),
                        }),
                        Some(None) => {} // A non-action provider still shadows an outer one.
                        None => dest.push(Step::Edge {
                            from: *id,
                            edge: Edge {
                                to: self.contexts[ci][name],
                                bound: 0,
                                span: node.span(),
                            },
                        }),
                    }
                }
            }
        }
    }

    fn replay_steps(
        &mut self,
        own_steps: &[Vec<Step>],
        fill_steps: &[Vec<Step>],
    ) -> Result<(), AnalyzeError> {
        let mut spliced = vec![false; own_steps.len()];
        let mut stack: Vec<(bool, usize, usize)> = Vec::new();
        for ci in 0..own_steps.len() {
            stack.push((false, ci, 0));
            while let Some(top) = stack.last_mut() {
                let steps = if top.0 {
                    &fill_steps[top.1]
                } else {
                    &own_steps[top.1]
                };
                if top.2 >= steps.len() {
                    stack.pop();
                    continue;
                }
                let step = &steps[top.2];
                top.2 += 1;
                match step {
                    Step::Children(owner) => {
                        if !spliced[*owner] && !fill_steps[*owner].is_empty() {
                            spliced[*owner] = true;
                            stack.push((true, *owner, 0));
                        }
                    }
                    Step::Error(error) => return Err(error.clone()),
                    Step::Require { id, need } => self.require(*id, need.clone(), None)?,
                    Step::Connect { id, binding } => self.connect(*id, binding.clone()),
                    Step::Edge { from, edge } => self.edges[*from].push(edge.clone()),
                }
            }
        }
        for (i, fills) in fill_steps.iter().enumerate() {
            debug_assert!(
                spliced[i] || fills.is_empty(),
                "non-discarded slot component {i} never reached a `children` site"
            );
        }
        Ok(())
    }
}
