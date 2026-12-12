//! Resources whose answer depends on the device or launch and must not compile
//! as `row.initial`: `exactTime()` (LLP 1027.000.000 D2), ambient clock/entropy
//! reads (LLP 1195.000 D2.2, D2.5), and native module sources (LLP 1133 D7).
//! @ref LLP 1027.000.000 D2
//! @ref LLP 1133 D7
use super::resources::ResourceRow;
use super::{DataSource, Runner};
use crate::instance::{Deps, Input};
use crate::machine::Instruction;
use crate::vm::Frame;
use exact_plan::{ArgsRange, ArmsId, Code, Opcode, Plan, Stdlib, Value};
use std::collections::BTreeMap;

fn load_input(i: &Instruction) -> Option<Input> {
    let x = i.args[0] as usize;
    match i.op {
        Opcode::LoadSlot => Some(Input::Slot(x)),
        Opcode::LoadDerive => Some(Input::Derive(x)),
        Opcode::LoadResource
        | Opcode::PendingResource
        | Opcode::CurrentResource
        | Opcode::FailedResource
        | Opcode::FailureResource => Some(Input::Resource(x)),
        _ => None,
    }
}

const WAIT: u8 = 1;
const FACT: u8 = 2;

#[derive(Default)]
struct Inputs {
    reads: Vec<Input>,
    retained_fact: bool,
}

impl Inputs {
    fn extend(&mut self, other: Self) {
        self.reads.extend(other.reads);
        self.retained_fact |= other.retained_fact;
    }
}

impl FromIterator<Input> for Inputs {
    fn from_iter<T: IntoIterator<Item = Input>>(iter: T) -> Self {
        Self {
            reads: iter.into_iter().collect(),
            retained_fact: false,
        }
    }
}

/// Which rows hold a value made from a render-time waiting or device-fact input,
/// laid out flat as `[slots, derives, resources]`.
struct RenderDated {
    ns: usize,
    nd: usize,
    bits: Vec<u8>,
}

impl RenderDated {
    fn bits(&self, inputs: &Inputs) -> u8 {
        let retained = u8::from(inputs.retained_fact) * FACT;
        retained | self.read_bits(&inputs.reads)
    }

    fn read_bits(&self, reads: &[Input]) -> u8 {
        reads.iter().fold(0, |acc, input| {
            let k = match *input {
                Input::Slot(s) if s < self.ns => s,
                Input::Derive(d) if d < self.nd => self.ns + d,
                Input::Resource(r) | Input::PendingResource(r) | Input::FailedResource(r) => {
                    self.ns + self.nd + r
                }
                _ => return acc,
            };
            acc | self.bits.get(k).copied().unwrap_or(0)
        })
    }

    fn mark(&mut self, k: usize, mask: u8) -> bool {
        self.bits.get_mut(k).is_some_and(|h| {
            let prev = *h;
            *h |= mask;
            *h != prev
        })
    }
}

struct Dated {
    slots: Vec<bool>,
    derives: Vec<bool>,
    resources: Vec<bool>,
    mutations: Vec<bool>,
    taint_modules: bool,
}

impl Dated {
    fn reads(&self, inputs: &[Input]) -> bool {
        inputs.iter().any(|&i| {
            let row = match i {
                Input::Slot(s) => self.slots.get(s),
                Input::Derive(d) => self.derives.get(d),
                Input::Resource(r)
                | Input::PendingResource(r)
                | Input::CurrentResource(r)
                | Input::FailedResource(r) => self.resources.get(r),
                Input::PendingMutation(m) => self.mutations.get(m),
                _ => None,
            };
            row == Some(&true)
        })
    }
}

fn mark(row: &mut [bool], i: usize) -> bool {
    row.get_mut(i).is_some_and(|b| !std::mem::replace(b, true))
}

impl<D: DataSource> Runner<D> {
    /// For each resource, whether an argument, gate, list, or enclosing region
    /// is made from the launch's date. An `else source()` row is never one.
    pub fn resources_reading_clock(&self) -> Vec<bool> {
        tainted(
            &self.plan,
            self.sites.deps(),
            false,
            |r| self.plan.str(self.plan.resources[r].source) == crate::time::SOURCE,
            |_| false,
        )
    }

    /// Every declared resource excluded from a baked plan (LLP 1133 D7,
    /// LLP 1195.000 D2.2, D2.5, LLP 1069.005 D2).
    pub fn resources_tainted_for_bake(&self) -> Vec<bool> {
        let ambient = self.site_ambient_taint();
        let mut facts = vec![false; self.plan.resources.len()];
        let mut placeholder_shown = vec![false; self.plan.resources.len()];
        for (i, row) in self.resources.iter().enumerate() {
            if let Some(site) = self.live_site(i) {
                facts[site] |= row.fact_reader || row.ask_fact_reader;
                placeholder_shown[site] |= row.state.as_ref().is_some_and(|s| s.placeholder);
            }
        }
        tainted(
            &self.plan,
            self.sites.deps(),
            true,
            |r| {
                let (c, e) = ambient[r];
                device_source(&self.plan, r) || c || e || facts[r]
            },
            |r| placeholder_shown[r],
        )
    }

    fn live_site(&self, r: usize) -> Option<usize> {
        (!self.member(r).is_some_and(|m| m.gone) && !self.owned_row(r).is_some_and(|o| o.gone))
            .then(|| self.resource_site(r))
    }

    fn render_inputs(
        &self,
        code: exact_plan::Code,
        params: &[Value],
        frames: &[Frame],
        evaluate: bool,
    ) -> Inputs {
        let (plan, deps) = (&self.plan, self.sites.deps());
        let static_inputs = |code| deps.inputs(&deps.reads_of(plan, code)).collect::<Vec<_>>();
        let (inputs, evaluated) = if evaluate {
            let reads = std::cell::RefCell::new(Vec::new());
            let complete = crate::vm::observe_reads(
                plan.code(code),
                &self.env(params, frames),
                &|env, ins| {
                    if let Some(input) = load_input(ins).filter(|input|
                    !matches!(*input, Input::Derive(d) if env.plan.unsettled_body(d as u32).is_some())
                ) {
                    reads.borrow_mut().push(input);
                }
                },
            );
            if complete {
                (reads.into_inner(), true)
            } else {
                (static_inputs(code), false)
            }
        } else {
            (static_inputs(code), false)
        };

        // A value initialized from an unresolved input keeps the paths
        // that could have supplied its value, even after the branch changes.
        let mut inputs: Vec<_> = inputs
            .into_iter()
            .map(|input| (input, !evaluated))
            .collect();
        let mut expanded = std::collections::HashSet::new();
        let mut out = Inputs::default();
        while let Some((input, held)) = inputs.pop() {
            match input {
                Input::Slot(s) => {
                    let facts = match plan.slots[s].owner {
                        Some(arm) if self.data.rendering_document() => {
                            Frame::row_of(frames, plan.arm(arm).region.0).and_then(|row| {
                                let row = row.borrow();
                                row.slots.contains_key(&(s as u32)).then(|| {
                                    row.initializer_facts.get(&(s as u32)).copied().unwrap_or(0)
                                })
                            })
                        }
                        None => self.render_initializer_facts.get(&s).copied(),
                        _ => None,
                    };
                    if let Some(facts) = facts {
                        out.retained_fact |= facts & FACT != 0;
                        if facts & WAIT == 0 {
                            continue;
                        }
                    }
                    if expanded.insert((false, s)) {
                        inputs.extend(
                            static_inputs(plan.slots[s].init)
                                .into_iter()
                                .map(|i| (i, true)),
                        );
                    }
                }
                Input::Derive(d) if held => {
                    if expanded.insert((true, d)) {
                        inputs.extend(deps.inputs(&deps.derives[d]).map(|i| (i, true)));
                    }
                }
                Input::Resource(r) | Input::PendingResource(r) | Input::FailedResource(r) => {
                    let actual = plan.resources[r]
                        .owner
                        .and_then(|arm| Frame::row_of(frames, plan.arm(arm).region.0))
                        .and_then(|row| row.borrow().request(r as u32)?.row)
                        .unwrap_or(r);
                    out.reads.push(Input::Resource(actual));
                }
                _ => out.reads.push(input),
            }
        }
        out
    }

    fn row_inputs(&self, i: usize, frames: Option<&[Frame]>, standing: bool) -> Inputs {
        let (plan, deps) = (&self.plan, self.sites.deps());
        let row = &plan.resources[self.resource_site(i)];
        let mut out = Inputs::default();
        for arm in std::iter::successors(row.owner, |&a| plan.region(plan.arm(a).region).arm)
            .take(plan.regions.len())
        {
            let r = plan.arm(arm).region;
            let region = plan.region(r);
            if let Some(f) = frames.and_then(|f| plan.owner_frames(f, Some(arm), |f| f.region)) {
                let (frame, outer) = f.split_last().expect("region frame");
                out.extend(self.render_inputs(region.subject, &[], outer, true));
                if region.kind == exact_plan::RegionKind::Each {
                    let mut key_frames = f.to_vec();
                    *key_frames.last_mut().expect("region frame") = Frame {
                        item: frame.item.clone(),
                        index: frame.index,
                        ..Frame::default()
                    };
                    out.extend(self.render_inputs(region.key, &[], &key_frames, true));
                }
            } else {
                out.reads.extend(deps.inputs(&deps.subjects[r.0 as usize]));
                out.reads.extend(deps.inputs(&deps.keys[r.0 as usize]));
            }
        }
        for a in row
            .args
            .iter()
            .chain(row.each.iter())
            .chain(row.gate.iter())
        {
            let c = plan.arg(a).expr;
            if let Some(f) = frames {
                out.extend(self.render_inputs(c, self.member_params(i), f, standing));
            } else {
                out.reads.extend(deps.inputs(&deps.reads_of(plan, c)));
            }
        }
        out
    }

    pub(super) fn render_resource_policy(&self, i: usize) -> super::RenderHttpPolicy {
        use super::RenderHttpPolicy::*;
        if self.resources[i].ask_fact_reader {
            return Defer;
        }
        let (dated, resources) =
            self.propagate_render_taint(i, |r, row| u8::from(r != i) * Self::render_bits(row));
        let Some(inputs) = resources.get(i) else {
            return Allow;
        };
        [Allow, Wait, Defer, Wait][dated.bits(inputs) as usize]
    }

    fn render_bits(row: &ResourceRow) -> u8 {
        let wait = row.pending || row.stale || row.awaiting || row.failed_args.is_some();
        let fact = row.fact_reader || row.ask_fact_reader;
        (u8::from(wait) * WAIT) | (u8::from(fact) * FACT)
    }

    fn propagate_render_taint(
        &self,
        rendering: usize,
        seed: impl Fn(usize, &ResourceRow) -> u8,
    ) -> (RenderDated, Vec<Inputs>) {
        let (plan, deps) = (&self.plan, self.sites.deps());
        let nr = self.resources.len();
        let (ns, nd) = (plan.slots.len(), plan.derives.len());
        let mut dated = RenderDated {
            ns,
            nd,
            bits: vec![0; ns + nd + nr],
        };
        for (r, row) in self.resources.iter().enumerate() {
            if self.live_site(r).is_some() {
                dated.bits[ns + nd + r] |= seed(r, row);
            }
        }
        let slots: Vec<Inputs> = plan
            .slots
            .iter()
            .map(|r| deps.inputs(&deps.reads_of(plan, r.init)).collect())
            .collect();
        let derives: Vec<_> = (0..nd)
            .map(|d| {
                let r = &plan.derives[d];
                if r.owner.is_none() && !r.unsettled && self.derives[d].is_some() {
                    self.render_inputs(r.body, &[], &[], true)
                } else {
                    deps.inputs(&deps.derives[d]).collect()
                }
            })
            .collect();
        let owners: std::collections::HashMap<_, _> = self
            .tree
            .as_ref()
            .into_iter()
            .flat_map(|tree| tree.owners())
            .map(|o| (std::rc::Rc::as_ptr(&o.storage), o.frames))
            .collect();
        let mut resources: Vec<_> = (0..nr)
            .map(|r| {
                let frames = if let Some(o) = self.owned_row(r) {
                    owners.get(&o.storage.as_ptr()).map(Vec::as_slice)
                } else {
                    Some(&[][..])
                };
                let standing = rendering == r
                    || !self.is_family(r)
                        && self.resources[r]
                            .state
                            .as_ref()
                            .is_some_and(|s| !s.asleep && !s.placeholder);
                self.row_inputs(r, frames, standing)
            })
            .collect();
        for (r, row) in self.resources.iter().enumerate() {
            if let Some(site) = self.live_site(r) {
                if self.member(r).is_some() {
                    resources[site].reads.push(Input::Resource(r));
                }
                if let Some(p) = self
                    .resource_row(r)
                    .placeholder
                    .filter(|_| row.state.as_ref().is_some_and(|s| s.placeholder))
                {
                    resources[r].reads.push(Input::Resource(p.0 as usize));
                }
            }
        }
        // Each changing pass adds at least one of the two bits to some row.
        for _ in 0..=2 * dated.bits.len() {
            let mut changed = false;
            for (k, ins) in slots.iter().chain(&derives).chain(&resources).enumerate() {
                let mask = dated.bits(ins);
                changed |= dated.mark(k, mask);
            }
            if !changed {
                return (dated, resources);
            }
        }
        unreachable!("taint propagation only adds bits")
    }
}

impl<D: DataSource> crate::instance::InitializerFacts for Runner<D> {
    fn provenance(&self, code: exact_plan::Code, frames: &[Frame]) -> u8 {
        let inputs = self.render_inputs(code, &[], frames, true);
        if inputs.reads.is_empty() {
            return u8::from(inputs.retained_fact) * FACT;
        }
        let (dated, _) = self.propagate_render_taint(usize::MAX, |_, row| Self::render_bits(row));
        dated.bits(&inputs)
    }
}

/// The part of [`Runner::resources_tainted_for_bake`] the plan alone decides:
/// what an `exactTime()` or module source feeds, before any answer shows a
/// clock or entropy read. A development bake defers these before it asks a
/// seed (LLP 1133 D7).
pub fn plan_tainted_for_bake(plan: &Plan) -> Vec<bool> {
    let sites = crate::instance::SiteIndex::new(plan);
    tainted(
        plan,
        sites.deps(),
        true,
        |r| device_source(plan, r),
        |_| false,
    )
}

fn device_source(plan: &Plan, r: usize) -> bool {
    let source = plan.str(plan.resources[r].source);
    source == crate::time::SOURCE || plan.module_named(source).is_some()
}

fn tainted(
    plan: &Plan,
    deps: &Deps,
    for_bake: bool,
    seed: impl Fn(usize) -> bool,
    placeholder_shown: impl Fn(usize) -> bool,
) -> Vec<bool> {
    let (dated, res) = propagate_taint(plan, deps, for_bake, seed, placeholder_shown);
    // An `else source()` row is the bake's for every launch (LLP 1048.003 D6).
    let placeholder =
        |r| (plan.resources.iter()).any(|o| o.placeholder.is_some_and(|p| p.0 as usize == r));
    (0..plan.resources.len())
        .map(|r| {
            let s = for_bake
                && dated.resources[r]
                && plan.str(plan.resources[r].source) != crate::time::SOURCE;
            !placeholder(r) && (dated.reads(&res[r]) || s)
        })
        .collect()
}

fn propagate_taint(
    plan: &Plan,
    deps: &Deps,
    taint_modules: bool,
    seed: impl Fn(usize) -> bool,
    placeholder_shown: impl Fn(usize) -> bool,
) -> (Dated, Vec<Vec<Input>>) {
    let reads = |c: Code| deps.inputs(&deps.reads_of(plan, c)).collect::<Vec<_>>();
    let own = |mut out: Vec<Input>, mut arm: Option<ArmsId>| {
        for _ in 0..plan.regions.len() {
            let Some(a) = arm else { break };
            let r = plan.arm(a).region;
            out.extend(deps.inputs(&deps.subjects[r.0 as usize]));
            out.extend(deps.inputs(&deps.keys[r.0 as usize]));
            arm = plan.region(r).arm;
        }
        out
    };
    // An argument's frame reads are its arm's subjects, which the control holds.
    let arg_reads = |range: ArgsRange| -> Vec<Vec<Input>> {
        range.iter().map(|a| reads(plan.arg(a).expr)).collect()
    };
    let mut gated = Vec::new();
    let add = |c: &mut Vec<Input>, on, code| {
        if on {
            c.extend(reads(code));
        }
    };
    for t in &plan.timers {
        let mut c = own(Vec::new(), t.owner);
        add(&mut c, t.gated, t.gate);
        add(&mut c, t.keyed, t.key);
        add(&mut c, t.computed_delay, t.delay);
        gated.push((t.action.0 as usize, c, arg_reads(t.args)));
    }
    for s in &plan.sequences {
        if let Some(a) = s.ended {
            let mut c = Vec::new();
            add(&mut c, s.gated, s.gate);
            add(&mut c, s.keyed, s.key);
            gated.push((a.0 as usize, c, Vec::new()));
        }
    }
    for node in plan.nodes.iter() {
        // A handler under an arm fires only while the arm's subject holds.
        let control = own(Vec::new(), node.arm);
        for h in node.handlers.iter().map(|id| plan.handler(id)) {
            if h.args.len > 0 || !control.is_empty() {
                gated.push((h.action.0 as usize, control.clone(), arg_reads(h.args)));
            }
        }
    }
    let mut mut_ins = Vec::with_capacity(plan.mutations.len());
    for (m_idx, m) in plan.mutations.iter().enumerate() {
        mut_ins.push(own(Vec::new(), m.owner));
        if let Some(a) = m.then {
            let mut args = arg_reads(m.then_args);
            let pm = Input::PendingMutation(m_idx);
            if m.then_reply {
                args.push(vec![pm, Input::Slot(m.slot.0 as usize)]);
            }
            gated.push((a.0 as usize, vec![pm], args));
        }
    }
    let derives: Vec<_> = (deps.derives.iter().zip(&plan.derives))
        .map(|(r, d)| own(deps.inputs(r).collect(), d.owner))
        .collect();
    let mut resources = Vec::with_capacity(plan.resources.len());
    for (i, r) in plan.resources.iter().enumerate() {
        let mut ins = own(Vec::new(), r.owner);
        for a in r.args.iter().chain(r.gate.iter()).chain(r.each.iter()) {
            ins.extend(reads(plan.arg(a).expr));
        }
        if placeholder_shown(i) {
            if let Some(p) = r.placeholder {
                ins.push(Input::Resource(p.0 as usize));
            }
        }
        resources.push(ins);
    }
    let mut actions: Vec<Vec<Instruction>> = Vec::new();
    for a in &plan.actions {
        let ins = crate::vm::instructions(plan.read_code(plan.code(a.body)).0);
        actions.push(ins.map_while(Result::ok).collect());
    }
    let slots: Vec<_> = (plan.slots.iter())
        .map(|r| own(reads(r.init), r.owner))
        .collect();
    let mut dated = Dated {
        slots: vec![false; plan.slots.len()],
        derives: vec![false; plan.derives.len()],
        resources: (0..plan.resources.len()).map(seed).collect(),
        mutations: vec![false; plan.mutations.len()],
        taint_modules,
    };
    let limit =
        plan.slots.len() + plan.derives.len() + plan.resources.len() + plan.mutations.len() + 1;
    for _ in 0..limit {
        let mut changed = false;
        for (d, ins) in derives.iter().enumerate() {
            changed |= !dated.derives[d] && dated.reads(ins) && mark(&mut dated.derives, d);
        }
        for (r, ins) in resources.iter().enumerate() {
            changed |= !dated.resources[r] && dated.reads(ins) && mark(&mut dated.resources, r);
        }
        for (s, ins) in slots.iter().enumerate() {
            changed |= !dated.slots[s] && dated.reads(ins) && mark(&mut dated.slots, s);
        }
        for (m, ins) in mut_ins.iter().enumerate() {
            if !dated.mutations[m] && dated.reads(ins) {
                let s = plan.mutations[m].slot.0 as usize;
                changed |= mark(&mut dated.mutations, m) | mark(&mut dated.slots, s);
            }
        }
        for body in &actions {
            changed |= writes_dated(&mut dated, plan, body, false, &[]);
        }
        for (action, control, args) in &gated {
            let decided = dated.reads(control);
            let params: Vec<bool> = args.iter().map(|a| dated.reads(a)).collect();
            if (decided || params.iter().any(|&p| p)) && *action < actions.len() {
                changed |= writes_dated(&mut dated, plan, &actions[*action], decided, &params);
            }
        }
        if !changed {
            return (dated, resources);
        }
    }
    debug_assert!(false, "taint fixpoint must converge within row count");
    (dated, resources)
}

fn merge(dst: &mut Vec<bool>, src: &[bool]) {
    dst.resize(dst.len().max(src.len()), false);
    for (d, &s) in dst.iter_mut().zip(src) {
        *d |= s;
    }
}

/// Mark each state or mutation an action writes or sends a tainted value to,
/// or runs under a tainted condition (a task's or sequence's gate or key, a
/// handler's arm or arguments, a mutation's send).
fn writes_dated(
    dated: &mut Dated,
    plan: &Plan,
    body: &[Instruction],
    mut always_decided: bool,
    params: &[bool],
) -> bool {
    use Opcode::*;
    let pop = |s: &mut Vec<bool>, n: usize| s.drain(s.len().saturating_sub(n)..).any(|t| t);
    let (mut changed, mut live) = (false, true);
    let (mut stack, mut locals, mut branches) = (Vec::new(), Vec::new(), Vec::new());
    let mut joins: BTreeMap<(usize, usize), (Vec<bool>, Vec<bool>)> = BTreeMap::new();
    let mut callbacks: Vec<(usize, bool, Vec<bool>, usize)> = Vec::new();
    for (n, i) in body.iter().enumerate() {
        branches.retain(|&end| i.pc < end);
        for _ in 0..=callbacks.len() {
            if let Option::Some((js, jl)) = joins.remove(&(i.pc, callbacks.len())) {
                if std::mem::replace(&mut live, true) {
                    merge(&mut stack, &js);
                    merge(&mut locals, &jl);
                } else {
                    (stack, locals) = (js, jl);
                }
            }
            if !callbacks.last().is_some_and(|c| c.0 == i.pc) {
                break;
            }
            let (_, list, mut caller, saved) = callbacks.pop().expect("checked");
            locals.truncate(saved);
            let done = list || (live && stack.pop().unwrap_or(false));
            caller.push(done || always_decided || !branches.is_empty());
            (stack, live) = (caller, true);
        }
        debug_assert!(!callbacks.last().is_some_and(|c| c.0 == i.pc));
        if !live {
            continue;
        }
        let decided = always_decided || !branches.is_empty();
        let target = i.args[0] as usize;
        match i.op {
            LoadSlot | LoadDerive | LoadResource | PendingResource | FailedResource
            | FailureResource | CurrentResource | PendingMutation | FailedMutation
            | FailureMutation | LoadParam | LoadLocal => {
                let row = match i.op {
                    LoadSlot => &dated.slots,
                    LoadDerive => &dated.derives,
                    PendingMutation | FailedMutation | FailureMutation => &dated.mutations,
                    LoadParam => params,
                    LoadLocal => &locals,
                    _ => &dated.resources,
                };
                stack.push(row.get(target).copied().unwrap_or(false) || decided);
            }
            Number | Bool | Str | None | Unit | LoadItem | LoadBound | LoadIndex => {
                stack.push(decided)
            }
            Some | Field | Neg | Not | Unwrap | Add | Sub | Mul | Div | Rem | Eq | Ne | Lt | Le
            | Gt | Ge | Concat | Record | List | NativeProps | Call => {
                let arity = match i.op {
                    Some | Field | Neg | Not | Unwrap => 1,
                    Record => plan.types.get(target).map_or(0, |t| t.fields.len as usize),
                    List => target,
                    NativeProps => target.saturating_mul(2),
                    Call => Stdlib::from_wire(i.args[0] as u8).map_or(0, Stdlib::arity),
                    _ => 2,
                };
                let v = pop(&mut stack, arity);
                stack.push(v || decided);
            }
            Pop => _ = stack.pop(),
            BindLocal => locals.push(stack.pop().unwrap_or(false) || decided),
            DropLocal => _ = locals.pop(),
            StoreSlot => {
                changed |=
                    (stack.pop().unwrap_or(false) || decided) && mark(&mut dated.slots, target);
            }
            Refresh => {}
            CallFn => {
                let base = i.args[1] as usize;
                let mut taint = decided;
                if target < plan.fn_count() {
                    let row = plan.fn_row(exact_plan::FnsId(target as u32));
                    let arity = row.arity as usize;
                    if let Option::Some(win) = base
                        .checked_add(arity)
                        .and_then(|end| locals.get(base..end))
                    {
                        taint |= win.iter().any(|&t| t);
                    }
                    if !taint {
                        for ins in crate::vm::transitive_instructions(plan, plan.shared(row.body))
                            .flatten()
                        {
                            let Option::Some(input) = load_input(&ins) else {
                                continue;
                            };
                            taint |= match input {
                                Input::Slot(k) => dated.slots.get(k).copied().unwrap_or(false),
                                Input::Derive(k) => dated.derives.get(k).copied().unwrap_or(false),
                                Input::Resource(k) => {
                                    dated.resources.get(k).copied().unwrap_or(false)
                                }
                                _ => false,
                            };
                            if taint {
                                break;
                            }
                        }
                    }
                }
                stack.push(taint);
            }
            Command => {
                _ = pop(&mut stack, i.args[1] as usize);
                if let Option::Some(s) = forgotten(plan, body, n).filter(|_| decided) {
                    changed |= mark(&mut dated.slots, s);
                }
            }
            Send => {
                let arg = pop(&mut stack, i.args[2] as usize);
                let name = plan.strings.get(i.args[1] as usize);
                let is_mod =
                    dated.taint_modules && name.is_some_and(|s| plan.module_named(s).is_some());
                if arg || decided || is_mod {
                    changed |= mark(&mut dated.mutations, target);
                    if let Option::Some(m) = plan.mutations.get(target) {
                        changed |= mark(&mut dated.slots, m.slot.0 as usize);
                    }
                }
            }
            Jump | JumpIfFalse | JumpIfNone => {
                let cond = match i.op {
                    JumpIfFalse => stack.pop().unwrap_or(false),
                    JumpIfNone => stack.last().copied().unwrap_or(false),
                    _ => false,
                };
                let (js, jl) = joins.entry((target, callbacks.len())).or_default();
                merge(js, &stack);
                merge(jl, &locals);
                if i.op == Jump {
                    live = false;
                } else if cond {
                    branches.push(join(body, n, target));
                }
            }
            Map | Filter => {
                let list = stack.pop().unwrap_or(false);
                callbacks.push((target, list, std::mem::take(&mut stack), locals.len()));
                locals.extend([list || decided; 2]);
            }
            Return => (always_decided, live) = (always_decided || decided, false),
        }
    }
    changed
}

fn forgotten(plan: &Plan, body: &[Instruction], n: usize) -> Option<usize> {
    let s = |i: &Instruction| plan.strings.get(i.args[0] as usize);
    let t = body[..n].last().filter(|i| i.op == Opcode::Str)?;
    (s(&body[n]) == Some("@forget")).then(|| super::persist::persisted_slot(plan, s(t)?))?
}

fn join(body: &[Instruction], at: usize, target: usize) -> usize {
    let idx = body[at..].iter().position(|i| i.pc >= target);
    match idx.and_then(|k| body.get((at + k).wrapping_sub(1))) {
        Some(j) if j.op == Opcode::Jump && j.args[0] as usize > target => j.args[0] as usize,
        _ => target,
    }
}
