//! A navigation tab built when it is first selected (LLP 1075.003 §3.7).
//!
//! A tab panel ([`panel_sites`]) is made empty. Its contents — their views,
//! rows and the state their components declare — are made in the update
//! whose tree first selects it, as `UITabBarController` loads a tab's view
//! controller when the tab is first selected and SwiftUI's `TabView` builds
//! a tab's content when it is first shown. Once made they stay, as a visited
//! tab's stack does. The inliner makes a panel's contents one `if true` arm
//! (`contract_syntax::inline`), which owns the state of a component used
//! directly in it, so that state too starts at the first selection.
//!
//! Which panel is selected is what every host's projection reads
//! (`head.rs` `unselected`): the panel whose routes hold the navigation
//! root's `navigationKey`. While no made panel holds it, the panel whose tab
//! is `aria-selected` is made, else the first waiting one in tab order,
//! until one does or none waits; a root that names no route of any panel
//! shows all of them, as the projection does.

use super::bound::literal_str;
use super::*;
use crate::head::{tab_panels, HeadNode};
use exact_kernel::{props::split_width, PropId, PropList, PropValue};
use exact_plan::StrId;
use std::collections::{HashMap, HashSet};

/// The props the selection reads.
const READ: [PropId; 8] = [
    PropId::AccessibilityRole,
    PropId::Id,
    PropId::NavigationKey,
    PropId::NavigationBack,
    PropId::NavigationPresentation,
    PropId::NavigationSplit,
    PropId::AccessibilityControls,
    PropId::AccessibilitySelected,
];

/// The plan's tab panels, sorted: each node whose `role` is the literal
/// `"tabpanel"` and whose nearest ancestor with a `navigationKey` binding is
/// a navigation root (it binds `navigationBack` too), not a route — the
/// panels a root's tablist names (`head.rs` `tab_panels`) when the app
/// writes them as the recipe does. The web JS target defers the same sites,
/// and the inliner makes their contents one arm (`contract_syntax::inline`),
/// but for a virtualized list's, whose one `for` owns its rows' state.
pub fn panel_sites(plan: &Plan) -> Vec<NodesId> {
    (0..plan.nodes.len() as u32)
        .map(NodesId)
        .filter(|&n| literal_str(plan, n, PropId::AccessibilityRole) == Some("tabpanel"))
        .filter(|&n| {
            let mut at = enclosing(plan, n);
            while let Some((a, _)) = at {
                if binds(plan, a, PropId::NavigationKey) {
                    return binds(plan, a, PropId::NavigationBack);
                }
                at = enclosing(plan, a);
            }
            false
        })
        .collect()
}

/// The plan's route containers, sorted: each node that binds `navigationKey`
/// without `navigationBack` and whose nearest ancestor with a `navigationKey`
/// binding is a navigation root (binds `navigationBack`), not another route
/// (LLP 1038: deferred on `render=build` while covered).
pub fn route_sites(plan: &Plan) -> Vec<NodesId> {
    (0..plan.nodes.len() as u32)
        .map(NodesId)
        .filter(|&n| {
            binds(plan, n, PropId::NavigationKey) && !binds(plan, n, PropId::NavigationBack)
        })
        .filter(|&n| {
            let mut at = enclosing(plan, n);
            while let Some((a, _)) = at {
                if binds(plan, a, PropId::NavigationKey) {
                    return binds(plan, a, PropId::NavigationBack);
                }
                at = enclosing(plan, a);
            }
            false
        })
        .collect()
}

/// Whether each of `sites`, the plan's tab panels ([`panel_sites`]), needs a
/// navigation controller: its panel can hold more than one route, or its
/// route can show a header, which the platform shows as its navigation bar
/// (LLP 1115.000 D5.2). A panel holds more than one route when a route of
/// its own (a node with a `navigationKey` and no route between it and the
/// panel) stands inside a `for` below it, as `for e in t.stack` draws one
/// per entry, or when its template holds more than one route. A route can
/// show a bar when a `header` is its child or, on iOS, it has a bottom toolbar.
/// A panel with one route outside any `for` and neither bar shows one fixed route with
/// no bar, which a host shows without a navigation controller (LLP 1075.003
/// §3.7). It is read from the plan, so it holds for a panel still waiting
/// for its first selection. One template serves every tab a `for t in
/// nav.tabs` draws, so a template that needs one for some tabs answers
/// `true` for all of them: a navigation controller can show one route with
/// no bar, and a plain one shows no bar and no pushed route.
pub fn sites_need_navigation(
    plan: &Plan,
    sites: &[NodesId],
    platform: crate::page::Platform,
) -> Vec<bool> {
    let mut headed: Vec<NodesId> = (0..plan.nodes.len() as u32)
        .map(NodesId)
        .filter(|&n| {
            literal_str(plan, n, PropId::SemanticTag) == Some("header")
                || (platform == crate::page::Platform::Ios
                    && literal_str(plan, n, PropId::ToolbarPlacement) == Some("bottom"))
        })
        .filter_map(|n| enclosing(plan, n).map(|(parent, _)| parent))
        .filter(|&parent| binds(plan, parent, PropId::NavigationKey))
        .collect();
    headed.sort_unstable();
    headed.dedup();
    let mut routes = vec![0usize; sites.len()];
    let mut navigation = vec![false; sites.len()];
    for route in (0..plan.nodes.len() as u32).map(NodesId) {
        if !binds(plan, route, PropId::NavigationKey) {
            continue;
        }
        let (mut at, mut each) = (enclosing(plan, route), false);
        while let Some((a, crossed)) = at {
            each |= crossed;
            if let Ok(i) = sites.binary_search(&a) {
                routes[i] += 1;
                navigation[i] |= each || routes[i] > 1 || headed.binary_search(&route).is_ok();
                break;
            }
            if binds(plan, a, PropId::NavigationKey) {
                break;
            }
            at = enclosing(plan, a);
        }
    }
    navigation
}

/// Whether a route's `navigationSplit` asks for a split: `split`, or the
/// list column's width.
fn asks_split(said: &str) -> bool {
    said == "split" || split_width(said).is_some()
}

/// Panel templates with a keyed child route that can request an iPad split.
/// An unopened panel's contents will choose the route at first selection.
pub(crate) fn split_panel_sites(plan: &Plan) -> Vec<NodesId> {
    let mut sites: Vec<_> = (0..plan.nodes.len() as u32)
        .map(NodesId)
        .filter(|&n| {
            literal_str(plan, n, PropId::NavigationSplit).is_some_and(asks_split)
                && binds(plan, n, PropId::NavigationKey)
        })
        .filter_map(|route| enclosing(plan, route).map(|(parent, _)| parent))
        .collect();
    sites.sort_unstable();
    sites.dedup();
    sites
}

/// Matches `e.name == "X"` or a binary `||` tree of such comparisons (`expr.rs`).
fn route_guard(plan: &Plan, r: RegionsId, d: usize, out: &mut Vec<StrId>) -> Option<()> {
    use exact_plan::Opcode::*;
    let r = plan.region(r);
    let (code, owner) =
        (r.kind == RegionKind::When).then(|| plan.read_code(plan.code(r.subject)))?;
    // An alias's body runs in its owner's frame, `cut` frames above the region's.
    let cut = owner.map_or(Option::Some(0), |o| plan.frame_cut(r.arm, o))?;
    let d = d.checked_sub(cut as usize)? as u64;
    let (mut it, mut open) = (crate::vm::instructions(code), Vec::new());
    let (mut next, ok) = (|| it.next()?.ok(), |b: bool| b.then_some(()));
    out.clear();
    for _ in 0..code.len() {
        let [a, b, s, e] = [next()?, next()?, next()?, next()?];
        ok((a.op, b.op, s.op, e.op, a.args[0], b.args[0]) == (LoadItem, Field, Str, Eq, d, 1))?;
        ok((s.args[0] as usize) < plan.strings.len())?;
        out.push(StrId(s.args[0] as u32));
        let mut i = next()?;
        while i.op == Jump {
            let ((other, slot), l, g) = (open.pop()?, next()?, next()?);
            ok((l.op, g.op, l.pc, g.pc + 1, l.args[0])
                == (LoadLocal, DropLocal, other, i.args[0] as usize, slot))?;
            i = next()?;
        }
        if i.op == Return {
            return ok(open.is_empty() && it.next().is_none());
        }
        let [b, n, j, g] = [next()?, next()?, next()?, next()?];
        ok((i.op, b.op, n.op, j.op, g.op) == (BindLocal, LoadLocal, Not, JumpIfFalse, DropLocal))?;
        open.push((j.args[0] as usize, b.args[0]));
    }
    Option::None
}

/// The slot (`(1, i)`) or settled derive (`(2, i)`) a `when` region tests, and whether
/// it is negated: row-independent regions with one key read one value in every row.
fn cond_key(plan: &Plan, r: RegionsId) -> Option<((u8, u32), bool)> {
    use exact_plan::Opcode as O;
    let r = plan.region(r);
    let mut c = (r.kind == RegionKind::When).then(|| plan.code(r.subject))?;
    let mut neg = false;
    for _ in 0..64 {
        c = plan.read_code(c).0.strip_suffix(&[O::Return as u8])?;
        if let Some(rest) = c.strip_suffix(&[O::Not as u8]) {
            (c, neg) = (rest, !neg);
        }
        let &[op, a, b, x, d] = c else { return None };
        let i = u32::from_le_bytes([a, b, x, d]);
        if op == O::LoadSlot as u8 {
            return Some(((1, i), neg));
        }
        match (op == O::LoadDerive as u8).then(|| plan.unsettled_body(i))? {
            Some(row) => c = plan.code(row.body),
            None => return Some(((2, i), neg)),
        }
    }
    None
}

/// Euler-tour `(tin, tout)` intervals on the plan's arm tree (`O(N)` time and space).
fn arm_spans(plan: &Plan) -> Vec<(u32, u32)> {
    let n = plan.arms.len();
    let (mut kids, mut span) = (vec![Vec::new(); n + 1], vec![(0, 0); n]);
    let (mut st, mut clock) = (vec![(n, false)], 0);
    for r in &plan.regions {
        kids[r.arm.map_or(n, |a| a.0 as usize)].push(r.arms);
    }
    for _ in 0..n * 2 + 1 {
        let Some((a, exit)) = st.pop() else { break };
        if exit {
            span[a].1 = clock;
        } else {
            if a < n {
                (span[a].0, clock) = (clock, clock + 1);
                st.push((a, true));
            }
            for r in &kids[a] {
                st.extend(r.iter().map(|k| (k.0 as usize, false)));
            }
        }
    }
    debug_assert_eq!(clock as usize, n);
    span
}

/// Paired three-column split sites, each stored once (LLP 1127 D1): roots by site with
/// their stack loop, and middles with their loop, route and root route.
pub type SplitMiddleSites = (
    Vec<(NodesId, RegionsId)>,
    HashMap<NodesId, (RegionsId, StrId, StrId)>,
);

/// Whether `plan` declares a router and a non-tab child route under a non-tab
/// parentless root, the precondition for [`split_middle_sites`] (LLP 1127 D1).
pub fn may_have_split_middle(plan: &Plan) -> bool {
    plan.router.is_some()
        && plan.routes.iter().any(|r| {
            r.parent.is_some_and(|p| {
                let p = plan.route(p);
                !r.tab && p.parent.is_none() && !p.tab
            })
        })
}

pub(crate) fn split_middle_sites(plan: &Plan, deps: &Deps) -> SplitMiddleSites {
    use exact_plan::{Opcode as O, Stdlib};
    use {std::iter::successors, Input::*, PropId::*};
    let (has, txt) = (|n, p| binds(plan, n, p), |id| plan.str(id));
    let lit = |n, p| literal_str(plan, n, p);
    let parent = |r: &exact_plan::RoutesRow| {
        let p = plan.route(r.parent?);
        (!r.tab && p.parent.is_none() && !p.tab).then_some((txt(r.name), p.name))
    };
    let parents: HashMap<_, _> = plan.routes.iter().filter_map(parent).collect();
    let Some(rt) = plan.router.filter(|_| !parents.is_empty()) else {
        return Default::default();
    };
    let root_routes: HashSet<_> = parents.values().map(|&id| txt(id)).collect();
    let root = |g| root_routes.get(txt(g)).copied();
    let tail = [O::Call as u8, Stdlib::Stack as u8, O::Return as u8];
    let stack = |c: &[u8]| {
        c.len() == 8 && c[0] == O::LoadSlot as u8 && c[1..5] == rt.0.to_le_bytes() && c[5..] == tail
    };
    let indep = |r: RegionsId, d: usize, m: u64, ea| {
        let rd = &deps.subjects[r.0 as usize];
        let hi = 1u64.checked_shl(d as u32 + 1).map_or(u64::MAX, |x| x - 1);
        let forbid = (hi & !m) | (u64::from(d >= 63) << 63);
        let owner = |x| match x {
            Slot(i) => plan.slots[i].owner,
            Derive(i) => plan.derives[i].owner,
            Resource(i) | PendingResource(i) | FailedResource(i) => plan.resources[i].owner,
            PendingMutation(i) => plan.mutations[i].owner,
            _ => None,
        };
        let cut = |x| plan.frame_cut(ea, owner(x)).is_some();
        !rd.opaque && rd.frames & forbid == 0 && deps.inputs(rd).all(cut)
    };
    let is_panel =
        |p| has(p, AccessibilityRole) && lit(p, AccessibilityRole).is_none_or(|r| r == "tabpanel");
    let (reg, span) = (|a| plan.region(plan.arm(a).region), arm_spans(plan));
    let anc = |at, arm, climb: bool, f: &dyn Fn(NodesId) -> bool| {
        successors(Some((at, arm)), |&(at, arm)| match (at, arm) {
            (Some(p), _) => Some((plan.node(p).parent, plan.node(p).arm.filter(|_| climb))),
            (None, Some(a)) if climb => Some((reg(a).parent, reg(a).arm)),
            _ => None,
        })
        .take(plan.regions.len() + plan.nodes.len() + 1)
        .any(|(at, _)| at.is_some_and(f))
    };
    let key = |i| has(i, NavigationKey);
    // Per stack loop: `guards` holds each route guard's two arm spans per root route it
    // names, `conds` each row-independent condition's arm spans by key and the value the
    // arm needs, and `prev` chains an arm's conditions up to the loop. A keyed site that
    // is neither an asking root nor a middle is a veto; `req` counts the guard first arms
    // that hold it.
    let (mut ask_roots, mut vetos, mut guards) = (Vec::new(), Vec::new(), Vec::new());
    let (mut conds, mut roots_in, mut mids_in) = (Vec::new(), Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    let mut prev = vec![((0u8, 0u32), false, None); plan.arms.len()];
    let (mut path, mut gbuf) = (Vec::<(_, ArmsId, bool)>::new(), Vec::new());
    for n in (0..plan.nodes.len() as u32).map(NodesId) {
        let node = plan.node(n);
        if !has(n, NavigationKey) || has(n, NavigationBack) || anc(node.parent, None, false, &key) {
            continue;
        }
        let Some(site_arm) = node.arm else { continue };
        let ask = lit(n, NavigationSplit).is_some_and(asks_split);
        let pres = has(n, NavigationPresentation);
        let unpres = !pres
            || lit(n, NavigationPresentation)
                .is_some_and(|w| !matches!(w, "modal" | "popover" | "fullscreen"));
        let tin = span[site_arm.0 as usize].0;
        let (mut up, mut crossed_each, mut inner_panel) = (Some(site_arm), false, false);
        path.clear();
        for _ in 0..plan.regions.len() {
            let Some(arm) = up else { break };
            let (cur, r) = (plan.arm(arm).region, reg(arm));
            let f = r.arms.start == arm.0;
            if f && r.kind == RegionKind::Each
                && stack(plan.read_code(plan.code(r.subject)).0)
                && !anc(r.parent, r.arm, true, &is_panel)
            {
                let top = !crossed_each && !inner_panel && node.parent.is_none();
                let cand = path.first().filter(|x| x.2 && top && ask).and_then(|x| {
                    route_guard(plan, x.0, path.len() - 1, &mut gbuf)
                        .filter(|_| gbuf.len() == 1)
                        .map(|_| gbuf[0])
                });
                let (mut ri, mut mask, mut req) = (None, 0u64, 0u32);
                let (mut saw_each, mut dead) = (false, false);
                for (d, &(reg, a, t)) in path.iter().rev().enumerate() {
                    let (m, rr) = (mask, plan.region(reg));
                    let s = rr.arms.start as usize;
                    mask <<= 1;
                    saw_each |= rr.kind == RegionKind::Each;
                    if route_guard(plan, reg, d, &mut gbuf).is_some() {
                        if seen.insert((reg, cur)) {
                            debug_assert_eq!(rr.arms.len, 2);
                            gbuf.sort_unstable_by_key(|&g| txt(g));
                            gbuf.dedup_by_key(|&mut g| txt(g));
                            let (b0, b1) = (span[s], span[s + 1]);
                            for rt in gbuf.iter().filter_map(|&g| root(g)) {
                                guards.extend([((true, cur, rt), b0), ((false, cur, rt), b1)]);
                            }
                        }
                        req += u32::from(t);
                        dead |= cand.is_some_and(|c| gbuf.iter().any(|&g| txt(g) == txt(c)) != t);
                    } else if !saw_each && indep(reg, d, m, r.arm) {
                        debug_assert_eq!(rr.arms.len, 2);
                        let (k, neg) = cond_key(plan, reg).unwrap_or(((0, reg.0), false));
                        if seen.insert((reg, cur)) {
                            conds.extend([((cur, k, !neg), span[s]), ((cur, k, neg), span[s + 1])]);
                        }
                        let pol = t ^ neg;
                        match successors(ri, |&p: &ArmsId| prev[p.0 as usize].2)
                            .take(prev.len())
                            .find(|&p| prev[p.0 as usize].0 == k)
                        {
                            Some(p) => dead |= prev[p.0 as usize].1 != pol,
                            None => (prev[a.0 as usize], ri) = ((k, pol, ri), Some(a)),
                        }
                        mask |= 1;
                    }
                    if dead {
                        break;
                    }
                }
                if !dead {
                    match cand.map(|name| (name, txt(name))) {
                        Some((name, s)) if !pres && parents.contains_key(s) => {
                            mids_in.push((n, cur, name, parents[s], tin, ri));
                        }
                        Some((_, s)) if unpres && root_routes.contains(s) => {
                            ask_roots.push(((cur, s), tin));
                            roots_in.push((n, cur, s, ri));
                        }
                        _ => vetos.push((cur, (tin, req))),
                    }
                }
            }
            crossed_each |= r.kind == RegionKind::Each;
            inner_panel |= anc(r.parent, None, false, &is_panel);
            path.push((cur, arm, f));
            up = r.arm.filter(|_| !anc(r.parent, None, false, &key));
        }
    }
    ask_roots.sort_unstable();
    vetos.sort_unstable();
    guards.sort_unstable();
    conds.sort_unstable();
    fn slice<K: Ord, V>(s: &[(K, V)], k: K) -> &[(K, V)] {
        let lo = s.partition_point(|x| x.0 < k);
        &s[lo..lo + s[lo..].partition_point(|x| x.0 <= k)]
    }
    fn compat<T>(v: &[T], f: &[(u32, u32)], tin: impl Fn(&T) -> u32) -> usize {
        let (mut bad, mut end) = (0, 0);
        for &(lo, hi) in f {
            if hi > end {
                debug_assert!(lo >= end);
                bad += v.partition_point(|x| tin(x) < hi) - v.partition_point(|x| tin(x) < lo);
                end = hi;
            }
        }
        debug_assert!(v.len() >= bad);
        v.len() - bad
    }
    let fill = |e, h, f: &mut Vec<(u32, u32)>| {
        f.clear();
        for a in successors(h, |&a: &ArmsId| prev[a.0 as usize].2).take(prev.len()) {
            let (k, pol, _) = prev[a.0 as usize];
            f.extend(slice(&conds, (e, k, !pol)).iter().map(|x| x.1));
        }
        f.sort_unstable();
    };
    mids_in.sort_unstable_by_key(|&(_, e, _, r, tin, _)| (e, txt(r), tin));
    let (mut middles, mut valid, mut active) = (HashMap::new(), Vec::new(), Vec::new());
    let (mut open, mut forbid, mut last) = (Vec::new(), Vec::new(), None);
    for (s, e, n, r, tin, ri) in mids_in {
        let rt = txt(r);
        if last.replace((e, rt)) != Some((e, rt)) {
            // A veto can mount for `rt` when no second arm of a guard naming `rt` holds it
            // (`cover`) and every guard first arm holding it names `rt` (`open`).
            active.clear();
            open.clear();
            let g = |t| slice(&guards, (t, e, rt));
            let (mut es, mut is, mut cover) = (g(false), g(true), 0);
            for &(_, (vtin, req)) in slice(&vetos, e) {
                while es.first().is_some_and(|a| a.1 .0 <= vtin) {
                    (cover, es) = (cover.max(es[0].1 .1), &es[1..]);
                }
                while open.last().is_some_and(|&hi| hi <= vtin) {
                    open.pop();
                }
                while is.first().is_some_and(|a| a.1 .0 <= vtin) {
                    open.extend((is[0].1 .1 > vtin).then_some(is[0].1 .1));
                    is = &is[1..];
                }
                debug_assert!(open.windows(2).all(|w| w[0] >= w[1]));
                active.extend((vtin >= cover && open.len() == req as usize).then_some(vtin));
            }
        }
        fill(e, ri, &mut forbid);
        if compat(&active, &forbid, |&t| t) == 0
            && compat(slice(&ask_roots, (e, rt)), &forbid, |x| x.1) > 0
        {
            valid.push(((e, rt), tin));
            middles.insert(s, (e, n, r));
        }
    }
    let roots: Vec<_> = roots_in
        .into_iter()
        .filter_map(|(s, e, r, ri)| {
            fill(e, ri, &mut forbid);
            (compat(slice(&valid, (e, r)), &forbid, |x| x.1) > 0).then_some((s, e))
        })
        .collect();
    debug_assert!(valid.windows(2).all(|w| w[0] <= w[1]));
    debug_assert!(
        roots.windows(2).all(|w| w[0].0 < w[1].0) && roots.is_empty() == middles.is_empty()
    );
    (roots, middles)
}

/// Whether node `n` binds `prop`.
fn binds(plan: &Plan, n: NodesId, prop: PropId) -> bool {
    plan.node(n)
        .bindings
        .iter()
        .any(|b| plan.binding(b).kind == BindingKind::Prop && plan.binding(b).id == prop as u16)
}

/// A site's enclosing node, its parent, else its arm's region's, and
/// whether a `for` lies between them.
fn enclosing(plan: &Plan, n: NodesId) -> Option<(NodesId, bool)> {
    let node = plan.node(n);
    if let Some(parent) = node.parent {
        return Some((parent, false));
    }
    let (mut arm, mut each) = (node.arm, false);
    while let Some(a) = arm {
        let region = plan.region(plan.arm(a).region);
        each |= region.kind == RegionKind::Each;
        if let Some(parent) = region.parent {
            return Some((parent, each));
        }
        arm = region.arm;
    }
    None
}

/// The instance tree as the selection reads it: each node's [`READ`] props
/// as its bindings last left them, its children as its kernel view has them,
/// and its parent.
#[derive(Default)]
struct Index {
    nodes: HashMap<ViewId, (NodeType, PropList, Vec<ViewId>)>,
    parent: HashMap<ViewId, ViewId>,
}

impl Index {
    fn of(plan: &Plan, sites: &SiteIndex, children: &[Child]) -> Index {
        let mut index = Index::default();
        index.visit(plan, sites, children, None);
        index
    }

    fn visit(
        &mut self,
        plan: &Plan,
        sites: &SiteIndex,
        children: &[Child],
        parent: Option<ViewId>,
    ) {
        for c in children {
            match c {
                Child::Node(n) => {
                    let row = plan.node(n.node);
                    let node_type = NodeType::from_wire(row.node_type).unwrap_or(NodeType::View);
                    let mut props = PropList::new();
                    for (i, b) in row.bindings.iter().enumerate() {
                        let b = plan.binding(b);
                        let read = READ.iter().any(|p| *p as u16 == b.id);
                        if let (BindingKind::Prop, true) = (b.kind, read) {
                            let Some(v) = n.emitted(plan, sites, i) else {
                                continue;
                            };
                            if let Ok((prop, value)) = bridge::prop_value(node_type, b.id, &v) {
                                props.set(prop, bridge::icon_source(plan, prop, value));
                            }
                        }
                    }
                    let kids = roots_of(&n.children);
                    self.nodes.insert(n.view, (node_type, props, kids));
                    if let Some(p) = parent {
                        self.parent.insert(n.view, p);
                    }
                    self.visit(plan, sites, &n.children, Some(n.view));
                }
                Child::Region(r) => match &r.active {
                    Active::Arm { roots, .. } => self.visit(plan, sites, roots, parent),
                    Active::Rows { rows } => {
                        for row in rows {
                            self.visit(plan, sites, &row.roots, parent);
                        }
                    }
                },
            }
        }
    }

    fn node(&self, id: ViewId) -> Option<HeadNode<'_>> {
        self.nodes
            .get(&id)
            .map(|(t, p, c)| (*t, p, crate::head::Children::ids(c)))
    }

    /// The navigation root whose tab panel `panel` may be: its nearest
    /// ancestor with a `navigationKey`, when that has a `navigationBack`.
    fn root_of(&self, panel: ViewId) -> Option<ViewId> {
        let mut at = self.parent.get(&panel).copied();
        while let Some(a) = at {
            let props = &self.nodes.get(&a)?.1;
            if props.str(PropId::NavigationKey).is_some() {
                return props.str(PropId::NavigationBack).is_some().then_some(a);
            }
            at = self.parent.get(&a).copied();
        }
        None
    }
}

/// The instance tree's tab state, kept in [`Ids`], which lasts the
/// runner's life and every update reaches.
#[derive(Clone, Debug, Default)]
pub(crate) struct Tabs {
    /// The plan's [`panel_sites`], found when first asked; none once every
    /// tab is built ([`Tabs::build_every_tab`]).
    sites: Option<Vec<NodesId>>,
    /// The panels the update under way made empty.
    made: Vec<ViewId>,
    /// The panels whose contents wait for their first selection.
    panels: Vec<ViewId>,
    /// Whether covered route containers wait on this boot (`render=build`, LLP 1038).
    defer_routes: bool,
    /// The plan's [`route_sites`], found when first asked.
    route_sites: Option<Vec<NodesId>>,
    /// The routes the update under way made empty.
    made_routes: Vec<ViewId>,
    /// The covered routes whose contents wait for their first reveal.
    routes: Vec<ViewId>,
    /// Each waiting panel's or route's navigation root and what lies between it
    /// and its routes (its tablist and tabs, its panels), sorted: a child list one
    /// of them changes, or one of them destroyed, can change which tab or route is
    /// selected.
    zone: Vec<ViewId>,
    /// What a reload carried ([`CarriedPanels`]), until each panel is built.
    pub(crate) carried: CarriedPanels,
}

impl Tabs {
    pub(crate) fn for_boot() -> Self {
        Self {
            defer_routes: crate::page::defer_covered_routes_at_boot(),
            ..Self::default()
        }
    }

    /// The panels whose contents wait for their first selection.
    pub(crate) fn waiting(&self) -> &[ViewId] {
        &self.panels
    }

    /// The covered routes whose contents wait for their first reveal (`render=build`).
    pub(crate) fn waiting_routes(&self) -> &[ViewId] {
        &self.routes
    }

    /// From now on no tab panel waits for its selection.
    pub(crate) fn build_every_tab(&mut self) {
        self.sites = Some(Vec::new());
    }
}

/// Whether node `node`'s new view `view` is a tab panel or covered route whose
/// contents wait: then it is noted, and they are not made with it.
pub(super) fn wait(u: &mut Update<'_>, node: NodesId, view: ViewId) -> bool {
    let plan = u.env.plan;
    let tabs = &mut u.ids.tabs;
    let panel = tabs
        .sites
        .get_or_insert_with(|| panel_sites(plan))
        .binary_search(&node)
        .is_ok();
    if panel {
        tabs.made.push(view);
        return true;
    }
    if tabs.defer_routes {
        let route = tabs
            .route_sites
            .get_or_insert_with(|| route_sites(plan))
            .binary_search(&node)
            .is_ok();
        if route {
            tabs.made_routes.push(view);
            return true;
        }
    }
    false
}

impl Tree {
    /// Build every waiting panel now; with [`Tabs::build_every_tab`], none
    /// waits again (a page rendered ahead of its runtime, which adopts it
    /// whole). Covered routes stay deferred when `defer_routes` is enabled.
    pub(crate) fn open_every_tab(&mut self, u: &mut Update<'_>) -> Result<(), InstanceError> {
        let tabs = &mut u.ids.tabs;
        tabs.panels.append(&mut tabs.made);
        while !u.ids.tabs.panels.is_empty() {
            let open = std::mem::take(&mut u.ids.tabs.panels);
            let mut left = open.len();
            open_in(u, &mut self.children, &[], &open, true, &mut left)?;
            let tabs = &mut u.ids.tabs;
            tabs.panels.append(&mut tabs.made);
        }
        self.open_tabs(u)
    }

    /// Build the waiting panels among `panels` now, selecting none; a tab
    /// panel inside their contents waits like any other, unless its root
    /// selects it.
    pub(crate) fn open_panels(
        &mut self,
        u: &mut Update<'_>,
        panels: &[ViewId],
    ) -> Result<(), InstanceError> {
        let tabs = &mut u.ids.tabs;
        tabs.panels.append(&mut tabs.made);
        let (open, waiting): (Vec<ViewId>, Vec<ViewId>) = std::mem::take(&mut tabs.panels)
            .into_iter()
            .partition(|w| panels.contains(w));
        tabs.panels = waiting;
        if open.is_empty() {
            return Ok(());
        }
        let mut left = open.len();
        open_in(u, &mut self.children, &[], &open, true, &mut left)?;
        self.open_tabs(u)
    }

    /// Make the contents of each waiting panel or deferred route its root now
    /// shows, in this update's batch; a panel no root's tablist names is made at
    /// once. Asked when this update made a panel/route, set a prop the selection
    /// reads, or changed the children of or destroyed a view of a waiting
    /// panel's or route's root above its routes.
    pub(super) fn open_tabs(&mut self, u: &mut Update<'_>) -> Result<(), InstanceError> {
        let tabs = &mut u.ids.tabs;
        let made = !tabs.made.is_empty() || !tabs.made_routes.is_empty();
        tabs.panels.append(&mut tabs.made);
        tabs.routes.append(&mut tabs.made_routes);
        let around = &tabs.zone;
        let read = |op: &Op| match op {
            Op::SetProp { prop, .. } | Op::ClearProp { prop, .. } => READ.contains(prop),
            Op::SetChildren { id, .. } | Op::DestroyView { id } => around.binary_search(id).is_ok(),
            _ => false,
        };
        // A detached kernel's update writes no prop ops to read.
        if (tabs.panels.is_empty() && tabs.routes.is_empty())
            || !(made || u.discard || u.ops.iter().any(read))
        {
            return Ok(());
        }
        loop {
            let index = Index::of(u.env.plan, u.sites, &self.children);
            let tabs = &mut u.ids.tabs;
            tabs.panels.retain(|w| index.nodes.contains_key(w));
            tabs.routes.retain(|w| index.nodes.contains_key(w));
            let open_p = to_open(&index, &tabs.panels);
            let open_r = to_open_routes(&index, &tabs.routes);
            if open_p.is_empty() && open_r.is_empty() {
                tabs.zone = zone(&index, &tabs.panels, &tabs.routes);
                return Ok(());
            }
            tabs.panels.retain(|w| !open_p.contains(w));
            tabs.routes.retain(|w| !open_r.contains(w));
            if !open_p.is_empty() {
                let mut left = open_p.len();
                open_in(u, &mut self.children, &[], &open_p, true, &mut left)?;
            }
            if !open_r.is_empty() {
                let mut left = open_r.len();
                open_in(u, &mut self.children, &[], &open_r, false, &mut left)?;
            }
            let tabs = &mut u.ids.tabs;
            tabs.panels.append(&mut tabs.made);
            tabs.routes.append(&mut tabs.made_routes);
        }
    }
}

/// [`Tabs::zone`] for the waiting `panels` and `routes`, over `index`.
fn zone(index: &Index, panels: &[ViewId], routes: &[ViewId]) -> Vec<ViewId> {
    let mut zone = Vec::new();
    let mut stack: Vec<ViewId> = panels
        .iter()
        .chain(routes.iter())
        .filter_map(|p| index.root_of(*p))
        .collect();
    while let Some(id) = stack.pop() {
        let Some((_, props, kids)) = index.nodes.get(&id) else {
            continue;
        };
        let route = props.str(PropId::NavigationKey).is_some()
            && props.str(PropId::NavigationBack).is_none();
        if route || zone.contains(&id) {
            continue;
        }
        zone.push(id);
        stack.extend(kids);
    }
    zone.sort_unstable();
    zone
}

/// Of the waiting `waiting`, the panels to make now: at most one per
/// navigation root.
fn to_open(index: &Index, waiting: &[ViewId]) -> Vec<ViewId> {
    let node = |id| index.node(id);
    let key_of = |id| {
        index
            .nodes
            .get(&id)
            .and_then(|n| n.1.str(PropId::NavigationKey))
    };
    let named: Vec<&str> = index
        .nodes
        .values()
        .filter(|(_, p, _)| p.get(PropId::AccessibilitySelected) == Some(&PropValue::Bool(true)))
        .filter_map(|(_, p, _)| p.str(PropId::AccessibilityControls))
        .filter(|name| !name.is_empty())
        .collect();
    let (mut open, mut roots) = (Vec::new(), Vec::new());
    for &w in waiting {
        let at = index.root_of(w).and_then(|r| Some((r, node(r)?)));
        let panels = at
            .as_ref()
            .map(|(_, at)| tab_panels(&node, &at.2))
            .unwrap_or_default();
        let Some((root, at)) = at.filter(|_| panels.contains(&w)) else {
            open.push(w);
            continue;
        };
        if roots.contains(&root) {
            continue;
        }
        roots.push(root);
        let key = at.1.str(PropId::NavigationKey);
        let held = panels.iter().any(|p| {
            index
                .nodes
                .get(p)
                .is_some_and(|(_, _, kids)| kids.iter().any(|r| key_of(*r) == key))
        });
        if held {
            continue;
        }
        let waits = || panels.iter().filter(|p| waiting.contains(p));
        let chosen = waits()
            .find(|p| {
                let id = index.nodes.get(p).and_then(|n| n.1.str(PropId::Id));
                id.is_some_and(|id| named.contains(&id))
            })
            .or_else(|| waits().next());
        open.extend(chosen);
    }
    open
}

/// Of the waiting deferred `routes`, those visible under their navigation root:
/// the shown route, any sheet and its underlying page, any split's master
/// (`navigationSplit="split"` or a width) beneath the shown route, or any route
/// whose root names no matching route.
fn to_open_routes(index: &Index, waiting: &[ViewId]) -> Vec<ViewId> {
    let node = |id| index.node(id);
    let key_of = |id| {
        index
            .nodes
            .get(&id)
            .and_then(|n| n.1.str(PropId::NavigationKey))
    };
    let sheet_like = |id| {
        index
            .nodes
            .get(&id)
            .and_then(|n| n.1.presentation())
            .is_some_and(exact_kernel::props::Presentation::sheet_like)
    };
    let route_kids = |container: ViewId| -> Vec<ViewId> {
        index
            .nodes
            .get(&container)
            .map(|(_, _, kids)| {
                kids.iter()
                    .copied()
                    .filter(|id| key_of(*id).is_some())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut open = Vec::new();
    for &w in waiting {
        let Some((root, at)) = index.root_of(w).and_then(|r| Some((r, node(r)?))) else {
            open.push(w);
            continue;
        };
        let panels = tab_panels(&node, &at.2);
        let stacks: Vec<Vec<ViewId>> = if panels.is_empty() {
            vec![route_kids(root)]
        } else {
            panels.iter().map(|&p| route_kids(p)).collect()
        };
        let Some((s_idx, r_idx)) = stacks
            .iter()
            .enumerate()
            .find_map(|(si, stack)| stack.iter().position(|&id| id == w).map(|ri| (si, ri)))
        else {
            open.push(w);
            continue;
        };
        let key = at.1.str(PropId::NavigationKey);
        let Some(active) = stacks
            .iter()
            .position(|routes| routes.iter().any(|&r| key_of(r) == key))
        else {
            open.push(w);
            continue;
        };
        if s_idx != active {
            continue;
        }
        let routes = &stacks[active];
        let shown = routes.iter().position(|&r| key_of(r) == key).unwrap_or(0);
        let sheet = sheet_like(routes[shown]);
        let beneath = (0..shown)
            .rev()
            .find(|&j| !sheet_like(routes[j]))
            .unwrap_or(0);
        let split = index
            .nodes
            .get(&w)
            .is_some_and(|n| n.1.str(PropId::NavigationSplit).is_some_and(asks_split));
        if r_idx == shown
            || (sheet && r_idx >= beneath && r_idx < shown)
            || (split && r_idx < shown)
        {
            open.push(w);
        }
    }
    open
}

/// The state of components in tab panels a reload carries (LLP 1075.003
/// §9.14): each value with its panel's `id` and its slot's name, until that
/// panel is built again. A panel's contents are one arm, which owns that
/// state (`contract_syntax::inline`); no other arm's state is carried.
pub type CarriedPanels = Vec<(String, String, Value)>;

/// A panel's contents, made now: its one arm, whose state is what a reload
/// carried for this panel where that still conforms, else its initializers'.
fn open_panel(
    u: &mut Update<'_>,
    n: &NodeInst,
    frames: &[Frame],
) -> Result<Children, InstanceError> {
    let plan = u.env.plan;
    let arm = plan.node(n.node).arm;
    let (region, contents) = match u.sites.children(Some(n.node), arm) {
        &[(_, Site::Region(r))] if plan.region(r).kind == RegionKind::When => {
            match plan.region(r).arms.iter().next() {
                Some(contents) => (r, contents),
                None => return Children::realize(u, n.node, arm, frames),
            }
        }
        _ => return Children::realize(u, n.node, arm, frames),
    };
    let id = n
        .bound_prop(plan, u.sites, PropId::Id)
        .as_ref()
        .and_then(Value::as_str)
        .map(str::to_owned);
    let mut frame = ArmFrame {
        region: Some(region.0),
        ..ArmFrame::default()
    };
    if super::region::owns_slots(plan, contents) {
        let slots: RowSlots = crate::vm::Owned::shared();
        frame.region = Some(region.0);
        frame.row = Some(slots.clone());
        let inner = with_frame(frames, frame.scope());
        for (i, s) in plan.slots.iter().enumerate() {
            if s.owner != Some(contents) {
                continue;
            }
            let name = plan.str(s.name);
            let carried = id.as_deref().and_then(|id| {
                let carried = &mut u.ids.tabs.carried;
                let at = carried.iter().position(|(p, n, _)| p == id && n == name)?;
                Some(carried.remove(at).2)
            });
            let v = match carried.filter(|v| v.conforms(plan, s.ty)) {
                Some(v) => v,
                None => u.eval_named(s.init, &inner, || {
                    crate::RunnerError::state_initializer(plan.str(s.name))
                })?,
            };
            if !v.conforms(plan, s.ty) {
                return Err(InstanceError::slot_type(plan, &v, s.ty, name));
            }
            super::region::write_initializer(u, i as u32, v, &slots, &inner);
        }
        super::region::init_requests(u, contents, &slots);
    }
    let roots = realize(u, None, Some(contents), &with_frame(frames, frame.scope()))?;
    Ok(Children::one(Child::Region(RegionInst {
        region,
        contains_collections: u.sites.data.region_contains_collections[region.0 as usize],
        subject: None,
        active: Active::Arm {
            arm: Some(0),
            frame,
            roots,
        },
    })))
}

impl Tree {
    /// The state of each built tab panel's contents, for a reload to carry,
    /// with what an earlier reload carried for panels not built since.
    pub(crate) fn carry_panels(
        &self,
        plan: &Plan,
        index: &SiteIndex,
        left: &CarriedPanels,
    ) -> CarriedPanels {
        let sites = panel_sites(plan);
        let mut out = Vec::new();
        let mut stack: Vec<&Child> = self.children.iter().collect();
        while let Some(c) = stack.pop() {
            match c {
                Child::Node(n) => {
                    let id = n.bound_prop(plan, index, PropId::Id);
                    let id = id.as_ref().and_then(Value::as_str);
                    if let ([Child::Region(r)], Some(id)) = (&n.children[..], id) {
                        if let Active::Arm {
                            frame:
                                ArmFrame {
                                    row: Some(slots), ..
                                },
                            ..
                        } = &r.active
                        {
                            if sites.binary_search(&n.node).is_ok() {
                                for (i, v) in slots.borrow().slots.iter() {
                                    let name = plan.str(plan.slots[*i as usize].name);
                                    out.push((id.to_owned(), name.to_owned(), v.clone()));
                                }
                            }
                        }
                    }
                    stack.extend(n.children.iter());
                }
                Child::Region(r) => match &r.active {
                    Active::Arm { roots, .. } => stack.extend(roots),
                    Active::Rows { rows } => stack.extend(rows.iter().flat_map(|r| &r.roots)),
                },
            }
        }
        let built: Vec<String> = out.iter().map(|(p, _, _)| p.clone()).collect();
        out.extend(left.iter().filter(|(p, _, _)| !built.contains(p)).cloned());
        out
    }
}

/// Make the contents of the panels or routes `open` names, found under `children`
/// in `frames`, as [`NodeInst::create`] would have made them.
fn open_in(
    u: &mut Update<'_>,
    children: &mut [Child],
    frames: &[Frame],
    open: &[ViewId],
    panel: bool,
    left: &mut usize,
) -> Result<(), InstanceError> {
    for c in children {
        if *left == 0 {
            return Ok(());
        }
        match c {
            Child::Node(n) => {
                let saved = n.enter(u, n.tuple);
                let done = if open.contains(&n.view) {
                    *left -= 1;
                    // A virtualized list that is a panel or route makes its window's
                    // rows now, as it would have when made.
                    n.create_list(u, frames).and_then(|()| match n.list() {
                        Some(_) => Ok(()),
                        None => {
                            let made = if panel {
                                open_panel(u, n, frames)
                            } else {
                                Children::realize(u, n.node, u.env.plan.node(n.node).arm, frames)
                            };
                            made.map(|made| {
                                n.children = made;
                                n.emit_children(u);
                            })
                        }
                    })
                } else {
                    open_in(u, &mut n.children, frames, open, panel, left)
                };
                u.theme = saved;
                done.map_err(|e| e.at_view(n.view, n.node))?;
            }
            Child::Region(r) => match &mut r.active {
                Active::Arm { roots, frame, .. } => {
                    u.with_frame(frames, frame.scope(), |u, inner| {
                        open_in(u, roots, inner, open, panel, left)
                    })?;
                }
                Active::Rows { rows } => {
                    for row in rows {
                        u.with_frame(frames, row.frame.clone(), |u, inner| {
                            open_in(u, &mut row.roots, inner, open, panel, left)
                        })?;
                    }
                }
            },
        }
    }
    Ok(())
}
