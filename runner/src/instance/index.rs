//! Immutable plan indexing and each runner's evaluated binding values.
use super::*;
use exact_plan::EventKind;

type SiteParent = (Option<NodesId>, Option<ArmsId>);
type StaticStyleCache =
    std::collections::HashMap<Vec<(u16, exact_plan::Code, bool)>, (Vec<Value>, Box<StyleProps>)>;

/// Child sites shared by runners of one immutable plan; evaluated values stay local.
#[derive(Debug)]
pub struct SiteIndex {
    pub(crate) data: std::sync::Arc<SiteData>,
    pub(super) keyframes: bridge::KeyframesTable,
    pub(super) resolve_keyframes: bridge::KeyframesLink,
    /// Values may contain runner-owned references; only indexing is shared.
    pub(super) constants: RefCell<BTreeMap<u32, Value>>,
    /// Cached static `StyleProps` patches for nodes whose style bindings are all
    /// constant literals (keyed by `(style_id, expr_code, written)` sequence).
    pub(super) static_styles: RefCell<StaticStyleCache>,
}

/// Per-node binding metadata, indexed by `(node, local_index)` so overlapping
/// `row.bindings` ranges across nodes never collide.
#[derive(Clone, Copy, Debug)]
pub(super) struct NodeBindingMeta {
    /// Dense index in `NodeInst::last`, or `u32::MAX` if constant.
    pub(super) slot: u32,
    /// Earlier local binding index on this node with identical bytecode, or `u32::MAX`.
    pub(super) dup_of: u32,
    /// True if a later binding on this node reuses this binding's evaluated value.
    pub(super) dup_source: bool,
    /// True when this is `TranslatePercent` or `TranslateZ` duplicating this node's `Translate`.
    pub(super) dup_translate: bool,
}

#[derive(Debug)]
pub(crate) struct SiteData {
    groups: Vec<(SiteParent, std::ops::Range<usize>)>,
    sites: Vec<(u32, Site)>,
    pub(super) contains_regions: Vec<bool>,
    pub(super) may_be_list: Vec<bool>,
    pub(super) contains_collections: Vec<bool>,
    pub(super) region_contains_collections: Vec<bool>,
    pub(super) deps: Deps,
    pub(super) projections: Vec<vm::Prepared>,
    /// Deduplicated pre-compiled fast programs, bounded per plan.
    pub(crate) fast_progs: Vec<vm::FastProg>,
    /// Index into `fast_progs` per binding, or `u32::MAX` when uncompiled.
    pub(crate) binding_fast_prog: Vec<u32>,
    /// Per node: style rows that have more than one binding on the node.
    pub(super) layered_styles: Vec<exact_kernel::StyleMask>,
    /// Per-node binding metadata, concatenated in node order.
    node_bindings: Vec<NodeBindingMeta>,
    /// Range in `node_bindings` for each node.
    node_binding_ranges: Vec<std::ops::Range<usize>>,
    /// Non-constant local binding indices per node, concatenated.
    pub(super) dynamic_bindings: Vec<u32>,
    /// Range in `dynamic_bindings` for each node.
    pub(super) node_dynamic: Vec<std::ops::Range<usize>>,
    /// The type and family tokens that vary by an app axis, sorted.
    varying_type: Vec<Box<str>>,
    /// Whether each plan node handles `EventKind::Intersect`; empty when no
    /// handler in the plan does.
    intersect_nodes: Vec<bool>,
    /// Like `intersect_nodes`, for `EventKind::Resize`.
    resize_nodes: Vec<bool>,
}

impl SiteData {
    /// A binding's value: through its compiled program when it has one,
    /// otherwise through its recognized shape or the general VM.
    pub(super) fn eval_binding(
        &self,
        binding: exact_plan::BindingsId,
        code: &[u8],
        env: &Env<'_>,
        frames: &[Frame],
        scratch: &mut vm::Scratch,
    ) -> Result<Value, vm::Trap> {
        match self.binding_fast_prog[binding.0 as usize] {
            u32::MAX => self.projections[binding.0 as usize].eval(code, env, frames, scratch),
            at => {
                let env = Env { frames, ..*env };
                vm::eval_compiled(&self.fast_progs[at as usize], code, &env, scratch)
            }
        }
    }

    #[inline]
    pub(super) fn node_binding(&self, node: NodesId, local: usize) -> NodeBindingMeta {
        let range = &self.node_binding_ranges[node.0 as usize];
        self.node_bindings[range.start + local]
    }
}

impl SiteIndex {
    /// Index the exact parent/arm pair, preserving authored order and rank
    /// ties, with every capability linked.
    pub fn new(plan: &Plan) -> Self {
        Self::linked(plan, crate::RunnerLinks::ALL.keyframes)
    }

    /// [`SiteIndex::new`], resolving keyframes as `keyframes` links.
    pub fn linked(plan: &Plan, keyframes: bridge::KeyframesLink) -> Self {
        let mut entries = Vec::with_capacity(plan.nodes.len() + plan.regions.len());
        for (i, n) in plan.nodes.iter().enumerate() {
            entries.push(((n.parent, n.arm), n.order, Site::Node(NodesId(i as u32))));
        }
        for (i, r) in plan.regions.iter().enumerate() {
            entries.push((
                (r.parent, r.arm),
                r.order,
                Site::Region(RegionsId(i as u32)),
            ));
        }
        let key = |i: usize| (entries[i].0, entries[i].1, entries[i].2.rank());
        let order = stable_order(entries.len(), &|i, j| key(i) < key(j));
        let mut groups: Vec<(SiteParent, std::ops::Range<usize>)> = Vec::new();
        let mut sites = Vec::with_capacity(entries.len());
        for (parent, order, site) in order.into_iter().map(|i| entries[i]) {
            let end = sites.len() + 1;
            if let Some((previous, range)) = groups
                .last_mut()
                .filter(|(previous, _)| *previous == parent)
            {
                debug_assert_eq!(*previous, parent);
                range.end = end;
            } else {
                groups.push((parent, sites.len()..end));
            }
            sites.push((order, site));
        }
        groups.shrink_to_fit();
        // Only a region can hold instance storage. Mark the plain nodes whose
        // children the owner walk may need, including nodes not realized yet.
        let mut contains_regions = vec![false; plan.nodes.len()];
        for region in &plan.regions {
            let mut parent = region.parent;
            while let Some(node) = parent {
                let marked = &mut contains_regions[node.0 as usize];
                if *marked {
                    break;
                }
                *marked = true;
                parent = plan.node(node).parent;
            }
        }
        let mut may_be_list = vec![false; plan.nodes.len()];
        let mut contains_collections = vec![false; plan.nodes.len()];
        let mut region_contains_collections = vec![false; plan.regions.len()];
        let mut list_work: Vec<Site> = Vec::new();
        for (i, n) in plan.nodes.iter().enumerate() {
            let mut has_virtualized = false;
            for b in n.bindings.iter() {
                let b = plan.binding(b);
                if b.kind == BindingKind::Prop {
                    if b.id == exact_kernel::PropId::Virtualized as u16 {
                        may_be_list[i] = true;
                        has_virtualized = true;
                    } else if matches!(
                        b.id,
                        id if id == exact_kernel::PropId::ReachMargin as u16
                            || id == exact_kernel::PropId::InitialItemCount as u16
                            || id == exact_kernel::PropId::ScrollFollowEnd as u16
                            || id == exact_kernel::PropId::KeepMounted as u16
                            || id == exact_kernel::PropId::ScrollStart as u16
                            || id == exact_kernel::PropId::EstimatedItemHeight as u16
                            || id == exact_kernel::PropId::EstimatedItemWidth as u16
                    ) {
                        may_be_list[i] = true;
                    }
                }
            }
            if has_virtualized {
                list_work.push(Site::Node(NodesId(i as u32)));
            }
        }
        while let Some(site) = list_work.pop() {
            let (parent, arm) = match site {
                Site::Node(n) => {
                    let row = plan.node(n);
                    (row.parent, row.arm)
                }
                Site::Region(r) => {
                    let row = plan.region(r);
                    (row.parent, row.arm)
                }
            };
            if let Some(p) = parent {
                if !contains_collections[p.0 as usize] {
                    contains_collections[p.0 as usize] = true;
                    list_work.push(Site::Node(p));
                }
            }
            if let Some(a) = arm {
                let r = plan.arm(a).region;
                if !region_contains_collections[r.0 as usize] {
                    region_contains_collections[r.0 as usize] = true;
                    list_work.push(Site::Region(r));
                }
            }
        }
        use exact_kernel::style::theme::Kind;
        let mut varying_type: Vec<Box<str>> = plan
            .theme
            .iter()
            .filter(|r| {
                matches!(Kind::of(r.kind), Some(Kind::Type | Kind::Family)) && r.slices.len > 0
            })
            .map(|r| plan.str(r.name).into())
            .collect();
        varying_type.sort_unstable();
        let projections: Vec<vm::Prepared> = plan
            .bindings
            .iter()
            .map(|b| vm::Prepared::new(plan.code(b.expr)))
            .collect();
        let mut fast_progs: Vec<vm::FastProg> = Vec::new();
        let mut binding_fast_prog: Vec<u32> = Vec::with_capacity(plan.bindings.len());
        let mut compiled_by_code = std::collections::HashMap::new();
        let mut total_fast_ops: usize = 0;
        for (b, p) in plan.bindings.iter().zip(&projections) {
            if !matches!(p, vm::Prepared::General) {
                binding_fast_prog.push(u32::MAX);
                continue;
            }
            let key = b.expr;
            let idx = if let Some(&cached) = compiled_by_code.get(&key) {
                cached
            } else {
                // Decoding stops at the budget left, so no program larger
                // than the plan's remaining share is ever built.
                let left = vm::MAX_FAST_OPS - total_fast_ops;
                let compiled = match vm::FastProg::compile(plan.code(b.expr), plan, left) {
                    Some(prog) => {
                        total_fast_ops += prog.len();
                        let id = fast_progs.len() as u32;
                        fast_progs.push(prog);
                        id
                    }
                    _ => u32::MAX,
                };
                compiled_by_code.insert(key, compiled);
                compiled
            };
            binding_fast_prog.push(idx);
        }
        let mut index = Self {
            data: std::sync::Arc::new(SiteData {
                groups,
                sites,
                contains_regions,
                may_be_list,
                contains_collections,
                region_contains_collections,
                deps: Deps::default(),
                projections,
                fast_progs,
                binding_fast_prog,
                layered_styles: Vec::new(),
                node_bindings: Vec::new(),
                node_binding_ranges: Vec::new(),
                dynamic_bindings: Vec::new(),
                node_dynamic: Vec::new(),
                varying_type,
                intersect_nodes: observer_sites(plan, EventKind::Intersect),
                resize_nodes: observer_sites(plan, EventKind::Resize),
            }),
            keyframes: bridge::keyframes(plan),
            resolve_keyframes: keyframes,
            constants: RefCell::default(),
            static_styles: RefCell::default(),
        };
        let deps = Deps::new(plan, &index);
        let mut layered_styles = Vec::with_capacity(plan.nodes.len());
        let mut node_bindings: Vec<NodeBindingMeta> = Vec::with_capacity(plan.bindings.len());
        let mut node_binding_ranges = Vec::with_capacity(plan.nodes.len());
        let mut dynamic_bindings = Vec::new();
        let mut node_dynamic = Vec::with_capacity(plan.nodes.len());
        let mut seen_code: std::collections::HashMap<&[u8], (u32, u16)> =
            std::collections::HashMap::new();
        for row in plan.nodes.iter() {
            let mut seen = exact_kernel::StyleMask::default();
            let mut layered = exact_kernel::StyleMask::default();
            let mut slot = 0u32;
            let meta_start = node_bindings.len();
            let dyn_start = dynamic_bindings.len();
            let len = row.bindings.len as usize;
            seen_code.clear();
            for i in 0..len {
                let bi = (row.bindings.start + i as u32) as usize;
                let b = plan.binding(exact_plan::BindingsId(bi as u32));
                let is_mode =
                    b.kind == BindingKind::Style && b.id == exact_kernel::StyleId::Mode as u16;
                if b.kind == BindingKind::Style {
                    if let Some(style) = exact_kernel::StyleId::from_bit(b.id as u32) {
                        if seen.has(style) {
                            layered.set(style);
                        } else {
                            seen.set(style);
                        }
                    }
                }
                let reads = &deps.bindings[bi];
                let mut meta = NodeBindingMeta {
                    slot: u32::MAX,
                    dup_of: u32::MAX,
                    dup_source: false,
                    dup_translate: false,
                };
                if !reads.is_constant() {
                    meta.slot = slot;
                    slot += 1;
                    dynamic_bindings.push(i as u32);
                    if b.kind == BindingKind::Style && !reads.opaque && !is_mode {
                        let code_i = plan.code(b.expr);
                        if let Some(&(first_j, first_id)) = seen_code.get(code_i) {
                            meta.dup_of = first_j;
                            node_bindings[meta_start + first_j as usize].dup_source = true;
                            if first_id == exact_kernel::StyleId::Translate as u16
                                && (b.id == exact_kernel::StyleId::TranslatePercent as u16
                                    || b.id == exact_kernel::StyleId::TranslateZ as u16)
                            {
                                meta.dup_translate = true;
                            }
                        } else {
                            seen_code.insert(code_i, (i as u32, b.id));
                        }
                    }
                }
                node_bindings.push(meta);
            }
            layered_styles.push(layered);
            node_binding_ranges.push(meta_start..node_bindings.len());
            node_dynamic.push(dyn_start..dynamic_bindings.len());
        }
        let data = std::sync::Arc::get_mut(&mut index.data).unwrap();
        data.deps = deps;
        data.layered_styles = layered_styles;
        data.node_bindings = node_bindings;
        data.node_binding_ranges = node_binding_ranges;
        data.dynamic_bindings = dynamic_bindings;
        data.node_dynamic = node_dynamic;
        index
    }

    pub(crate) fn sharing(
        plan: &Plan,
        data: std::sync::Arc<SiteData>,
        keyframes: bridge::KeyframesLink,
    ) -> Self {
        Self {
            data,
            keyframes: bridge::keyframes(plan),
            resolve_keyframes: keyframes,
            constants: RefCell::default(),
            static_styles: RefCell::default(),
        }
    }

    /// What every binding, site, derive and resource argument reads.
    pub(crate) fn deps(&self) -> &Deps {
        &self.data.deps
    }

    /// What a region's row body reads outside its own item and position.
    pub fn row_dependencies(&self, region: RegionsId) -> RowDependencies {
        self.data.deps.row_dependencies(region.0 as usize)
    }

    /// Paired three-column split root and middle sites (LLP 1127 D1).
    pub fn split_middle_sites(&self, plan: &Plan) -> super::tabs::SplitMiddleSites {
        super::tabs::split_middle_sites(plan, &self.data.deps)
    }

    /// Whether `name` is a type or family token that varies by an app axis.
    pub(super) fn varying_type(&self, name: &str) -> bool {
        (self.data.varying_type)
            .binary_search_by(|n| (**n).cmp(name))
            .is_ok()
    }

    /// Whether site `node` has child sites: nodes, or regions, in any arm.
    pub(super) fn has_children(&self, node: NodesId) -> bool {
        let groups = &self.data.groups;
        let at = groups.partition_point(|((parent, _), _)| *parent < Some(node));
        groups
            .get(at)
            .is_some_and(|((parent, _), _)| *parent == Some(node))
    }

    /// Whether site `node` handles `EventKind::Intersect`.
    pub(crate) fn has_intersect(&self, node: NodesId) -> bool {
        !self.data.intersect_nodes.is_empty() && self.data.intersect_nodes[node.0 as usize]
    }

    pub(crate) fn has_resize_handlers(&self) -> bool {
        !self.data.resize_nodes.is_empty()
    }

    pub(crate) fn has_resize(&self, node: NodesId) -> bool {
        self.has_resize_handlers() && self.data.resize_nodes[node.0 as usize]
    }

    pub(super) fn children(&self, parent: Option<NodesId>, arm: Option<ArmsId>) -> &[(u32, Site)] {
        self.data
            .groups
            .binary_search_by_key(&(parent, arm), |(key, _)| *key)
            .map_or(&[], |i| &self.data.sites[self.data.groups[i].1.clone()])
    }
}

fn observer_sites(plan: &Plan, event: EventKind) -> Vec<bool> {
    if !plan.handlers.iter().any(|h| h.event == event) {
        return Vec::new();
    }
    plan.nodes
        .iter()
        .map(|n| n.handlers.iter().any(|h| plan.handler(h).event == event))
        .collect()
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
