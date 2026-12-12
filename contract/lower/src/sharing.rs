//! Share instance expressions after type and shape checks have seen substitution.
use crate::{expr, theme, LowerError, Lowerer};
use contract_syntax::{
    inline::{Owner, Thunk},
    Expr, Node, Span,
};
use contract_types::{Scope, Ty};
use exact_plan::{asm::Asm, ArmsId, DerivesId, NodesId, Plan};
use std::collections::{BTreeMap, BTreeSet};

// Keep sixteen of the executors' 64 call frames free. Sharing is optional;
// an unusually deep dependency stays substituted instead of spending them.
const MAX_SHARED_DEPTH: usize = 48;

#[derive(Clone, Copy)]
struct AdmissionAt<'a> {
    plan: &'a Plan,
    parents: &'a [Option<u32>],
    active_depth: usize,
    candidate_active: bool,
    reader_instance: u32,
    candidate_instance: u32,
    reader_arm: Option<ArmsId>,
    owner_arm: Option<ArmsId>,
    reader_scope: &'a Scope,
    owner_scope: &'a Scope,
    reader_expr: &'a Expr,
    candidate_expr: &'a Expr,
}

fn ancestors(parents: &[Option<u32>], instance: u32) -> impl Iterator<Item = u32> + '_ {
    std::iter::successors(Some(instance), |&instance| {
        parents.get(instance as usize).copied().flatten()
    })
}

fn admitted_cut(site: AdmissionAt<'_>) -> Option<u32> {
    if site.active_depth >= MAX_SHARED_DEPTH || site.candidate_active {
        return None;
    }
    if !ancestors(site.parents, site.reader_instance)
        .any(|instance| instance == site.candidate_instance)
        || site.reader_expr != site.candidate_expr
    {
        return None;
    }
    // A `for` key has its item scope before its row arm exists. Arm distance
    // proves owner reachability; lexical depth independently rebases reads.
    site.plan.frame_cut(site.reader_arm, site.owner_arm)?;
    let cut = site
        .reader_scope
        .region_depth()
        .checked_sub(site.owner_scope.region_depth())?;
    // A callback or expression-local binder can shadow a prop's argument.
    // Only free value reads must resolve as they do in the owner frame.
    if !same_reads(
        site.reader_expr,
        site.reader_scope,
        site.owner_scope,
        cut,
        &mut Vec::new(),
    ) {
        return None;
    }
    #[cfg(test)]
    tests::ADMISSIONS.set(tests::ADMISSIONS.get() + 1);
    Some(cut)
}

pub(super) struct Sharing<'a> {
    thunks: &'a [Thunk],
    by_span: BTreeMap<Span, BTreeMap<u32, Vec<usize>>>,
    /// Cached child derives keyed by `(action_expr.span(), instance) -> Vec<(thunk_idx, canonical_idx)>`.
    by_action_span: BTreeMap<Span, BTreeMap<u32, Vec<(usize, usize)>>>,
    rows: Vec<Option<(DerivesId, Ty, usize)>>,
    active: BTreeSet<usize>,
    body_depths: Vec<usize>,
    pub root_scope: Scope,
    pub arm: Option<ArmsId>,
    pub instance: u32,
    pub in_action: bool,
    regions: &'a BTreeMap<u32, u32>,
    parents: Vec<Option<u32>>,
}

impl<'a> Sharing<'a> {
    /// Whether an instance expression is registered at `span`: a read there may lower to a load
    /// of its arm-owned row rather than to the expression's own code.
    pub(crate) fn shares_span(&self, span: Span) -> bool {
        self.by_span.contains_key(&span)
    }

    pub(super) fn region_instance(&self, tag: u32, inherited: u32) -> u32 {
        self.regions.get(&tag).copied().unwrap_or(inherited)
    }

    pub fn new(ex: &'a contract_syntax::Expanded) -> Self {
        let thunks = &ex.thunks;
        let mut by_span = BTreeMap::<_, BTreeMap<_, Vec<usize>>>::new();
        let mut by_action_span = BTreeMap::<_, BTreeMap<_, Vec<(usize, usize)>>>::new();
        for (i, thunk) in thunks.iter().enumerate() {
            let candidates = by_span
                .entry(thunk.expr.span())
                .or_default()
                .entry(thunk.instance)
                .or_default();
            // Equivalent declarations in one instance are one body. Registering
            // each alias would let an active body call an equivalent sibling.
            // Prefer a cached child derive over an equivalent uncached argument thunk.
            let canonical = if let Some(pos) = candidates
                .iter()
                .position(|&j| thunks[j].owner == thunk.owner && thunks[j].expr == thunk.expr)
            {
                let existing = candidates[pos];
                if thunk.cached && !thunks[existing].cached {
                    candidates[pos] = i;
                    i
                } else {
                    existing
                }
            } else {
                candidates.push(i);
                i
            };
            if thunk.cached {
                if let Some(action_expr) = &thunk.action_expr {
                    let action_candidates = by_action_span
                        .entry(action_expr.span())
                        .or_default()
                        .entry(thunk.instance)
                        .or_default();
                    if !action_candidates.iter().any(|&(j, _)| {
                        thunks[j].owner == thunk.owner && thunks[j].action_expr == thunk.action_expr
                    }) {
                        action_candidates.push((i, canonical));
                    }
                }
            }
        }
        Self {
            thunks,
            by_span,
            by_action_span,
            rows: vec![None; thunks.len()],
            active: BTreeSet::new(),
            body_depths: Vec::new(),
            root_scope: Scope::default(),
            arm: None,
            instance: 0,
            in_action: false,
            regions: &ex.region_instances,
            parents: ex.instances.iter().map(|i| i.group.or(i.parent)).collect(),
        }
    }
}

impl Lowerer<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn nodes(
        &mut self,
        nodes: &[Node],
        parent: Option<NodesId>,
        arm: Option<ArmsId>,
        scope: &Scope,
        locals: u16,
        parent_tag: Option<&str>,
    ) -> Result<(), LowerError> {
        let outer = (self.sharing.arm, self.sharing.instance);
        self.sharing.arm = arm;
        for (order, n) in nodes.iter().enumerate() {
            if theme::retained::stops_at_refusal() && !self.errors.is_empty() {
                break;
            }
            self.sharing.instance = match n {
                Node::Element { instance, .. } => *instance,
                Node::When { tag, .. } | Node::Each { tag, .. } | Node::Match { tag, .. } => {
                    self.sharing.region_instance(*tag, outer.1)
                }
                _ => outer.1,
            };
            if let Err(e) = self.node(n, parent, arm, order as u32, scope, locals, parent_tag) {
                self.errors.push(e);
            }
        }
        (self.sharing.arm, self.sharing.instance) = outer;
        Ok(())
    }

    pub(crate) fn shared_expression(
        &mut self,
        e: &Expr,
        scope: &Scope,
    ) -> Result<Option<(DerivesId, Ty)>, LowerError> {
        if self.sharing.in_action {
            return self.shared_action_expression(e, scope);
        }
        let Some(by_instance) = self.sharing.by_span.get(&e.span()) else {
            return Ok(None);
        };
        let found = ancestors(&self.sharing.parents, self.sharing.instance)
            .filter_map(|i| by_instance.get(&i))
            .flatten()
            .copied()
            .find_map(|i| {
                let (owner, own_scope) = match self.sharing.thunks[i].owner {
                    Owner::Root | Owner::Instance => (None, &self.sharing.root_scope),
                    Owner::Arm { tag, arm } => {
                        let (id, scope) = self.arm_scopes.get(&(tag, arm))?;
                        (Some(*id), scope)
                    }
                };
                admitted_cut(AdmissionAt {
                    plan: self.b.plan(),
                    parents: &self.sharing.parents,
                    active_depth: self.sharing.active.len(),
                    candidate_active: self.sharing.active.contains(&i),
                    reader_instance: self.sharing.instance,
                    candidate_instance: self.sharing.thunks[i].instance,
                    reader_arm: self.sharing.arm,
                    owner_arm: owner,
                    reader_scope: scope,
                    owner_scope: own_scope,
                    reader_expr: e,
                    candidate_expr: &self.sharing.thunks[i].expr,
                })?;
                Some((i, owner, own_scope))
            });
        let Some((i, owner, own_scope)) = found else {
            return Ok(None);
        };
        if let Some((row, ty, depth)) = &self.sharing.rows[i] {
            // Only the body depth remains to check after selecting the first match.
            if self.sharing.active.len() + *depth > MAX_SHARED_DEPTH {
                return Ok(None);
            }
            if let Some(parent) = self.sharing.body_depths.last_mut() {
                *parent = (*parent).max(*depth);
            }
            return Ok(Some((*row, ty.clone())));
        }
        let own_scope = own_scope.clone();
        self.emit_shared_row(i, owner, &own_scope)
    }

    fn shared_action_expression(
        &mut self,
        e: &Expr,
        scope: &Scope,
    ) -> Result<Option<(DerivesId, Ty)>, LowerError> {
        let Some(candidates) = self
            .sharing
            .by_action_span
            .get(&e.span())
            .and_then(|by_instance| by_instance.get(&self.sharing.instance))
        else {
            return Ok(None);
        };
        let found = candidates.iter().copied().find_map(|(cand, canonical)| {
            if self.sharing.active.len() >= MAX_SHARED_DEPTH
                || self.sharing.active.contains(&canonical)
                || self.sharing.thunks[cand].action_expr.as_ref() != Some(e)
            {
                return None;
            }
            let (owner, own_scope) = match self.sharing.thunks[canonical].owner {
                Owner::Root | Owner::Instance => (None, &self.sharing.root_scope),
                Owner::Arm { tag, arm } => {
                    let (id, scope) = self.arm_scopes.get(&(tag, arm))?;
                    (Some(*id), scope)
                }
            };
            self.b.plan().frame_cut(self.sharing.arm, owner)?;
            if !no_local_shadow(e, scope, &mut Vec::new()) {
                return None;
            }
            Some((canonical, owner, own_scope))
        });
        let Some((canonical, owner, own_scope)) = found else {
            return Ok(None);
        };
        if let Some((row, ty, depth)) = &self.sharing.rows[canonical] {
            if self.sharing.active.len() + *depth > MAX_SHARED_DEPTH {
                return Ok(None);
            }
            return Ok(Some((*row, ty.clone())));
        }
        let own_scope = own_scope.clone();
        self.emit_shared_row(canonical, owner, &own_scope)
    }

    fn emit_shared_row(
        &mut self,
        i: usize,
        owner: Option<ArmsId>,
        own_scope: &Scope,
    ) -> Result<Option<(DerivesId, Ty)>, LowerError> {
        let thunk = &self.sharing.thunks[i];
        let (arm, instance, in_action) = (
            self.sharing.arm,
            self.sharing.instance,
            self.sharing.in_action,
        );
        self.sharing.active.insert(i);
        self.sharing.body_depths.push(0);
        self.sharing.arm = owner;
        self.sharing.instance = thunk.instance;
        self.sharing.in_action = false;
        let mut asm = Asm::new();
        let result = expr::compile(self, &mut asm, &thunk.expr, own_scope, &mut 0);
        let depth = self.sharing.body_depths.pop().unwrap() + 1;
        self.sharing.active.remove(&i);
        self.sharing.arm = arm;
        self.sharing.instance = instance;
        self.sharing.in_action = in_action;
        let ty = result?;
        let type_id = self.ty_id(&ty)?;
        let body = self.b.code(asm);
        let row = self.b.derive(&thunk.name, type_id, body);
        if thunk.cached {
            self.b.set_derive_cached(row, owner);
        } else {
            self.b.set_derive_unsettled(row, owner);
        }
        if let Some(sites) = &mut self.sites {
            sites.derives.push(crate::sites::Declared {
                name: thunk.name.clone(),
                span: thunk.span,
                instance: thunk.instance,
                component: None,
            });
        }
        self.sharing.rows[i] = Some((row, ty.clone(), depth));
        if let Some(parent) = self.sharing.body_depths.last_mut() {
            *parent = (*parent).max(depth);
        }
        Ok(Some((row, ty)))
    }
}

/// True when no free identifier in `e` resolves to a statement-local or match binder in `scope`.
fn no_local_shadow(e: &Expr, scope: &Scope, bound: &mut Vec<String>) -> bool {
    use contract_types::Ref;
    if let Expr::Ident(name, _) = e {
        if bound.contains(name) {
            return true;
        }
        return !matches!(
            scope.lookup(name).map(|(r, _)| r),
            Some(Ref::Local(_) | Ref::Bound(_) | Ref::Item(_) | Ref::Index(_))
        );
    }
    match e {
        Expr::Let {
            name, value, body, ..
        } => {
            if !no_local_shadow(value, scope, bound) {
                return false;
            }
            bound.push(name.clone());
            let yes = no_local_shadow(body, scope, bound);
            bound.pop();
            yes
        }
        Expr::Arrow { params, body, .. } => {
            let n = bound.len();
            bound.extend(params.iter().cloned());
            let yes = no_local_shadow(body, scope, bound);
            bound.truncate(n);
            yes
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            if !no_local_shadow(subject, scope, bound) || !no_local_shadow(none, scope, bound) {
                return false;
            }
            bound.push(var.clone());
            let yes = no_local_shadow(some, scope, bound);
            bound.pop();
            yes
        }
        _ => e.operands().all(|e| no_local_shadow(e, scope, bound)),
    }
}

fn same_reads(e: &Expr, reader: &Scope, owner: &Scope, cut: u32, bound: &mut Vec<String>) -> bool {
    use contract_types::Ref;
    if let Expr::Ident(name, _) = e {
        if bound.contains(name) {
            return true;
        }
        let rebase = |r| match r {
            Ref::Item(d) => d.checked_sub(cut).map(Ref::Item),
            Ref::Index(d) => d.checked_sub(cut).map(Ref::Index),
            Ref::Bound(d) => d.checked_sub(cut).map(Ref::Bound),
            Ref::Local(_) => None,
            r => Some(r),
        };
        return reader.lookup(name).and_then(|(r, _)| rebase(r))
            == owner.lookup(name).map(|(r, _)| r);
    }
    match e {
        Expr::Let {
            name, value, body, ..
        } => {
            if !same_reads(value, reader, owner, cut, bound) {
                return false;
            }
            bound.push(name.clone());
            let yes = same_reads(body, reader, owner, cut, bound);
            bound.pop();
            yes
        }
        Expr::Arrow { params, body, .. } => {
            let n = bound.len();
            bound.extend(params.iter().cloned());
            let yes = same_reads(body, reader, owner, cut, bound);
            bound.truncate(n);
            yes
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => {
            if !same_reads(subject, reader, owner, cut, bound)
                || !same_reads(none, reader, owner, cut, bound)
            {
                return false;
            }
            bound.push(var.clone());
            let yes = same_reads(some, reader, owner, cut, bound);
            bound.pop();
            yes
        }
        _ => e
            .operands()
            .all(|e| same_reads(e, reader, owner, cut, bound)),
    }
}

#[cfg(test)]
mod tests {
    use super::{admitted_cut, same_reads, AdmissionAt};
    use contract_syntax::{BinOp, Expr, Span};
    use contract_types::{Ref, Scope, Ty};
    use exact_plan::{builder::PlanBuilder, Opcode, Operand, Plan, RegionKind, Value};

    fn scope(names: Vec<(&str, Ref, Ty)>) -> Scope {
        let mut scope = Scope::default();
        scope.push(
            names
                .into_iter()
                .map(|(name, reference, ty)| (name.into(), reference, ty))
                .collect(),
        );
        scope
    }

    fn agrees(e: &Expr, reader: &Scope, owner: &Scope, cut: u32) -> bool {
        same_reads(e, reader, owner, cut, &mut Vec::new())
    }

    fn lower(source: &str) -> Plan {
        let file = contract_syntax::parse(source).unwrap();
        let checked = contract_types::check_all(&file, false, crate::tags::style, None).unwrap();
        let analysis = contract_analyze::check_all(&checked).unwrap();
        crate::lower(&checked, &analysis, None).unwrap()
    }

    fn opcodes(code: &[u8]) -> Vec<(Opcode, Option<u32>)> {
        let mut at = 0;
        let mut out = Vec::new();
        while at < code.len() {
            let op = Opcode::from_wire(code[at]).unwrap();
            at += 1;
            let mut index = None;
            for operand in op.operands() {
                let width = match operand {
                    Operand::U8 | Operand::Enum(_) => 1,
                    Operand::U16 => 2,
                    Operand::U32 | Operand::Str | Operand::Idx(_) => 4,
                    Operand::F64 => 8,
                };
                if op == Opcode::LoadDerive {
                    index = Some(u32::from_le_bytes(code[at..at + 4].try_into().unwrap()));
                }
                at += width;
            }
            out.push((op, index));
        }
        out
    }

    #[test]
    fn matcher_admits_bound_names_and_rebased_free_reads() {
        let s = Span::default();
        let mut reader = scope(vec![
            ("local", Ref::Local(0), Ty::Number),
            ("root", Ref::Slot(0), Ty::Number),
        ]);
        reader.push_region(Some(("item".into(), Ref::Item(0), Ty::String)));
        reader.push_none();
        let mut owner = scope(vec![
            ("local", Ref::Slot(1), Ty::Number),
            ("root", Ref::Slot(0), Ty::Number),
        ]);
        owner.push_region(Some(("item".into(), Ref::Item(0), Ty::Number)));
        let body = Expr::Let {
            name: "local".into(),
            value: Box::new(Expr::Ident("root".into(), s)),
            body: Box::new(Expr::Binary(
                BinOp::Add,
                Expr::Ident("local".into(), s).into(),
                Expr::Ident("item".into(), s).into(),
                s,
            )),
            span: s,
        };

        assert!(agrees(&body, &reader, &owner, 1));
        assert!(!agrees(&Expr::Ident("local".into(), s), &reader, &owner, 1));
    }

    #[test]
    fn matcher_refuses_unreachable_depths_and_different_owners() {
        let s = Span::default();
        let reader = scope(vec![("item", Ref::Item(0), Ty::String)]);
        let same_owner = scope(vec![("item", Ref::Item(0), Ty::String)]);
        let other_owner = scope(vec![("item", Ref::Slot(0), Ty::String)]);
        let item = Expr::Ident("item".into(), s);

        assert!(!agrees(&item, &reader, &same_owner, 1));
        assert!(!agrees(&item, &reader, &other_owner, 0));
    }

    #[test]
    fn literal_enum_arguments_stay_substituted() {
        let plan = lower(
            r#"component App
  state on = true
  view
    column
      Child(size="sm", shown=on)
      Child(size="md", shown=not on)

component Child
  props
    size: enum<"sm", "md">
    shown: bool
  view
    column
      text size opacity=(shown ? 1 : 0.5)
      text (size == "sm" ? "small" : "big")
"#,
        );
        let derives: Vec<_> = plan.derives.iter().map(|row| plan.str(row.name)).collect();
        assert_eq!(derives.len(), 1, "{derives:?}");
        assert!(derives[0].starts_with("@argument:shown#"), "{derives:?}");
    }

    thread_local! {
        pub(super) static ADMISSIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    #[test]
    fn child_derives_stay_shared_in_for_keys() {
        ADMISSIONS.set(0);
        let plan = lower(
            r#"component App
  state names = ["a", "b"]
  view
    Child(names=names)

component Child
  props
    names: string[]
  derive prefix = names.join("-")
  derive keyOnly = names.join(":")
  view
    column
      text prefix
      for first in names key=`${prefix}:${first}`
        text first
      for second in names key=`${prefix}!${second}`
        text second
      for third in names key=keyOnly
        text third
"#,
        );
        let row = |name: &str| {
            plan.derives
                .iter()
                .position(|row| plan.str(row.name).contains(name))
                .unwrap() as u32
        };
        // The text and each of the three keys need one successful scope check apiece.
        assert_eq!(ADMISSIONS.get(), 4);
        let prefix = row("prefix");
        let key_only = row("keyOnly");
        let keys = plan
            .regions
            .iter()
            .filter(|region| region.kind == RegionKind::Each)
            .map(|region| opcodes(plan.code(region.key)))
            .collect::<Vec<_>>();

        assert_eq!(keys.len(), 3);
        for key in &keys[..2] {
            assert!(key.contains(&(Opcode::LoadDerive, Some(prefix))));
            assert!(!key.iter().any(|(op, _)| *op == Opcode::Call));
        }
        assert_eq!(
            keys[2],
            vec![(Opcode::LoadDerive, Some(key_only)), (Opcode::Return, None)]
        );
        assert!(opcodes(plan.code(plan.derives[prefix as usize].body))
            .iter()
            .any(|(op, _)| *op == Opcode::Call));
        assert!(opcodes(plan.code(plan.derives[key_only as usize].body))
            .iter()
            .any(|(op, _)| *op == Opcode::Call));
    }

    #[test]
    fn sharing_indexes_the_original_instance_expressions() {
        let source = include_str!("../../corpus/derive-form/stateless.contract");
        let file = contract_syntax::parse(source).unwrap();
        let expanded = contract_syntax::inline::expand(&file).unwrap();
        let sharing = super::Sharing::new(&expanded);
        assert!(!expanded.thunks.is_empty());
        assert_eq!(sharing.thunks.as_ptr(), expanded.thunks.as_ptr());
    }

    #[test]
    fn sibling_instances_keep_their_own_values_through_nested_readers() {
        let plan = lower(
            r#"component App
  state seed = 1
  view
    column
      Branch(value=seed, label="first")
      Branch(value=seed + 10, label="second")
component Branch
  props
    value: number
    label: string
  derive score = value + 1
  view
    Group(score=score, label=label)
component Group
  props
    score: number
    label: string
  view
    for value in [label] key=value
      Label(score=score, label=value)
component Label
  props
    score: number
    label: string
  view
    text `${score}` testId=label
"#,
        );
        let runner = exact_runner::Runner::boot(
            plan,
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for (id, expected) in [("first", "2"), ("second", "12")] {
            let key = runner.kernel().find_by_test_id(id)[0];
            let node = runner.kernel().node_by_key(key).unwrap();
            assert_eq!(node.props.str(exact_kernel::PropId::Text), Some(expected));
        }
    }

    #[test]
    fn cached_body_at_the_depth_limit_stays_inline_in_its_next_reader() {
        let mut source = String::from(
            "component App\n  state seed = 1\n  view\n    Child(n=seed)\n\
             component Child\n  props\n    n: number\n  derive d0 = n + 1\n",
        );
        for i in 1..=48 {
            source.push_str(&format!("  derive d{i} = d{} + 1\n", i - 1));
        }
        source.push_str("  view\n    column\n      text `${d47}`\n      text `${d48}`\n");
        let plan = lower(&source);
        let additions = |name: &str| {
            let row = plan
                .derives
                .iter()
                .find(|d| plan.str(d.name).contains(name))
                .unwrap();
            opcodes(plan.code(row.body))
                .iter()
                .filter(|(op, _)| *op == Opcode::Add)
                .count()
        };
        // One call fits at depth 47. At depth 48 the caller must inline one addition.
        assert_eq!((additions("d47"), additions("d48")), (1, 2));
    }

    #[test]
    fn shared_expression_admission_checks_the_whole_conjunction() {
        let mut plan = PlanBuilder::new(0, 1);
        let unit = plan.constant(&Value::Unit);
        let (_, outer) = plan.region(RegionKind::When, None, None, 0, unit, unit, 2);
        let (_, nested) = plan.region(RegionKind::Each, None, Some(outer[0]), 0, unit, unit, 1);
        let (_, sibling) = plan.region(RegionKind::Each, None, None, 1, unit, unit, 1);

        let mut owner_scope = scope(vec![("root", Ref::Slot(0), Ty::Number)]);
        owner_scope.push_region(Some(("item".into(), Ref::Item(0), Ty::Number)));
        let mut reader_scope = owner_scope.clone();
        reader_scope.push_none();
        let wrong_owner_scope = {
            let mut scope = scope(vec![("root", Ref::Slot(0), Ty::Number)]);
            scope.push_region(Some(("item".into(), Ref::Slot(1), Ty::Number)));
            scope
        };
        let s = Span::default();
        let expression = Expr::Let {
            name: "shadow".into(),
            value: Box::new(Expr::Ident("item".into(), s)),
            body: Box::new(Expr::Binary(
                BinOp::Add,
                Expr::Ident("shadow".into(), s).into(),
                Expr::Ident("root".into(), s).into(),
                s,
            )),
            span: s,
        };
        let other_expression = Expr::Ident("root".into(), s);
        let slot_expression = Expr::Ident("root".into(), s);
        let slot_owner_scope = scope(vec![("root", Ref::Slot(0), Ty::Number)]);
        let mut slot_reader_scope = slot_owner_scope.clone();
        slot_reader_scope.push_none();
        let mut deeper_slot_owner_scope = slot_reader_scope.clone();
        deeper_slot_owner_scope.push_none();
        let parents = [None, Some(0), None];
        let admitted = AdmissionAt {
            plan: plan.plan(),
            parents: &parents,
            active_depth: 1,
            candidate_active: false,
            reader_instance: 1,
            candidate_instance: 0,
            reader_arm: Some(nested[0]),
            owner_arm: Some(outer[0]),
            reader_scope: &reader_scope,
            owner_scope: &owner_scope,
            reader_expr: &expression,
            candidate_expr: &expression,
        };

        assert_eq!(admitted_cut(admitted), Some(1));
        assert_eq!(
            admitted_cut(AdmissionAt {
                reader_arm: Some(sibling[0]),
                ..admitted
            }),
            None,
            "a sibling reader cannot reach the candidate's owner frame"
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                candidate_instance: 2,
                ..admitted
            }),
            None
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                candidate_active: true,
                ..admitted
            }),
            None
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                reader_arm: Some(outer[0]),
                owner_arm: Some(outer[0]),
                reader_scope: &slot_reader_scope,
                owner_scope: &slot_owner_scope,
                reader_expr: &slot_expression,
                candidate_expr: &slot_expression,
                ..admitted
            }),
            Some(1),
            "scope rebasing is independent of an equal reader and owner arm"
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                reader_scope: &slot_owner_scope,
                owner_scope: &slot_owner_scope,
                reader_expr: &slot_expression,
                candidate_expr: &slot_expression,
                ..admitted
            }),
            Some(0),
            "arm reachability is independent of an equal reader and owner scope depth"
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                reader_scope: &slot_reader_scope,
                owner_scope: &deeper_slot_owner_scope,
                reader_expr: &slot_expression,
                candidate_expr: &slot_expression,
                ..admitted
            }),
            None,
            "a reader shallower than its owner has no scope rebase cut"
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                owner_scope: &wrong_owner_scope,
                ..admitted
            }),
            None
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                candidate_expr: &other_expression,
                ..admitted
            }),
            None
        );
        assert_eq!(
            admitted_cut(AdmissionAt {
                active_depth: 48,
                ..admitted
            }),
            None
        );
    }
}
