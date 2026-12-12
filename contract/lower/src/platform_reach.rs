//! Static host reachability over `exactPage().platform` tests.
//!
//! Shared between `bake-module-host` (LLP 1024 D1) and
//! `lower-value-moves-reader` (LLP 1123 D9, D17).

use crate::Profile;
use contract_checking::Checking;
use contract_syntax::{
    BinOp, Binding, Binds, Component, Expr, ResourceDecl, Span, UnOp, MODULE_PLATFORMS,
};
use exact_plan::Plan;
use std::collections::BTreeMap;
use std::path::Path;

/// Any platform outside [`MODULE_PLATFORMS`] (terminal or watchOS).
pub const OTHER_PLATFORM: u16 = 1 << MODULE_PLATFORMS.len();
/// Bitmask of all platforms named in [`MODULE_PLATFORMS`].
pub const HATCH_HOSTS: u16 = OTHER_PLATFORM - 1;
/// Bitmask of every host, including [`OTHER_PLATFORM`].
pub const ALL_PLATFORMS: u16 = HATCH_HOSTS | OTHER_PLATFORM;

/// Whether `reach` includes at least one host whose layout Exact solves (every host except web; LLP 1123 D17).
pub fn has_solving_host(reach: u16) -> bool {
    let web = Plan::hatch_platform_bit("web");
    debug_assert!(web != 0 && reach & !ALL_PLATFORMS == 0);
    reach & !web != 0
}

/// Whether `manifest_dir` (and `profile`) includes a host outside [`MODULE_PLATFORMS`] (terminal or watchOS).
pub fn has_other_platform(manifest_dir: &Path, profile: Profile, has_watch: bool) -> bool {
    if matches!(profile, Profile::Terminal | Profile::Watch) || has_watch {
        return true;
    }
    let terminal = manifest_dir.join("terminal.contract");
    crate::inputs::observe(&terminal, crate::inputs::InputRead::Bytes);
    terminal.is_file()
}

fn platform_bit(name: &str) -> u16 {
    let bit = Plan::hatch_platform_bit(name);
    if bit != 0 {
        bit
    } else {
        OTHER_PLATFORM
    }
}

/// Resolve the actual host target a bake compiles for from its policy `platform`
/// (`"web"`, `"macos"`, `"ios"`, `"linux"`, `"windows"`, `"android"`),
/// `CARGO_CFG_TARGET_OS`, and `TARGET` triple: Apple TV and watchOS bake under
/// `"ios"`, and Android's JavaScript bake runs under `"linux"`.
pub fn bake_target<'a>(
    platform: &'a str,
    target_os: Option<&str>,
    target_triple: Option<&str>,
) -> &'a str {
    debug_assert!(!platform.is_empty());
    let os = target_os.or_else(|| {
        let triple = target_triple?;
        if triple.contains("-tvos") {
            Some("tvos")
        } else if triple.contains("-watchos") {
            Some("watchos")
        } else if triple.contains("-android") {
            Some("android")
        } else {
            None
        }
    });
    match (platform, os) {
        ("ios", Some("tvos")) => "tvos",
        ("ios", Some("watchos")) => "watchos",
        ("linux", Some("android")) => "android",
        _ => platform,
    }
}

/// Target bitmask for an app's shipped targets (`ALL_PLATFORMS` when unknown).
pub fn targets_mask<'a>(shipped: impl IntoIterator<Item = &'a str>, other: bool) -> u16 {
    let mask = shipped
        .into_iter()
        .fold(0u16, |acc, name| acc | platform_bit(name));
    match mask {
        0 => ALL_PLATFORMS,
        m if other => m | OTHER_PLATFORM,
        m => m,
    }
}

/// Target bitmask for the owning app at `manifest_dir`, unioned with the bake's
/// actual `target` when known (`ALL_PLATFORMS` when manifest targets are unknown).
/// A watch entry (`Profile::Watch`) runs only on watchOS (`OTHER_PLATFORM`).
pub fn targets_mask_for(manifest_dir: &Path, profile: Profile, target: Option<&str>) -> u16 {
    if profile == Profile::Watch {
        let out = match target {
            Some(name) => {
                debug_assert!(!name.is_empty());
                OTHER_PLATFORM | platform_bit(name)
            }
            None => OTHER_PLATFORM,
        };
        debug_assert!(out != 0 && out & !ALL_PLATFORMS == 0);
        return out;
    }
    let (shipped, has_watch) = crate::icons::shipped_targets_and_watch(manifest_dir);
    let other = has_other_platform(manifest_dir, profile, has_watch);
    let mask = targets_mask(shipped.iter().map(String::as_str), other);
    let out = match target {
        Some(name) => {
            debug_assert!(!name.is_empty());
            mask | platform_bit(name)
        }
        None => mask,
    };
    debug_assert!(out != 0 && out & !ALL_PLATFORMS == 0);
    out
}

/// Visible `exactPage()` resources and one-level platform-test `derive`s of one component.
#[derive(Clone)]
pub struct PlatformScope<'a> {
    pages: Vec<&'a str>,
    derives: Vec<(&'a str, (u16, u16))>,
}

impl<'a> PlatformScope<'a> {
    /// Collect ungated `exactPage()` resources and component `derive`s directly testing `.platform`.
    pub fn new(resources: &'a [ResourceDecl], derives: &'a [Binding]) -> Self {
        let pages: Vec<&'a str> = resources
            .iter()
            .filter(|r| {
                r.source == "exactPage"
                    && r.placeholder.is_none()
                    && r.gate.is_none()
                    && r.each.is_none()
            })
            .map(|r| r.name.as_str())
            .collect();
        let derives = if pages.is_empty() {
            Vec::new()
        } else {
            derives
                .iter()
                .filter_map(|d| {
                    let (yes, no, tested) = eval_expr(&d.expr, &pages, &[]);
                    (tested && (yes, no) != (ALL_PLATFORMS, ALL_PLATFORMS))
                        .then_some((d.name.as_str(), (yes, no)))
                })
                .collect()
        };
        Self { pages, derives }
    }

    /// First visible `exactPage()` resource name, if any.
    pub fn first_page(&self) -> Option<&'a str> {
        self.pages.first().copied()
    }

    /// Copy with any names bound by `binds` removed.
    pub fn shadow(&self, binds: Binds<'_>) -> Self {
        let mut next = self.clone();
        next.pages.retain(|p| !binds.contains(p));
        next.derives.retain(|(d, _)| !binds.contains(d));
        next
    }

    /// `(true_hosts, false_hosts)` masks for `expr`; `fold_bool` folds pure boolean literals (`bake-module-host`).
    pub fn test_hosts(&self, expr: &Expr, fold_bool: bool) -> (u16, u16) {
        let (yes, no, tested) = eval_expr(expr, &self.pages, &self.derives);
        debug_assert_eq!((yes | no) & !ALL_PLATFORMS, 0);
        if fold_bool || tested {
            (yes, no)
        } else {
            (ALL_PLATFORMS, ALL_PLATFORMS)
        }
    }
}

/// Authored `exactPage().platform` guard classifications keyed by authored `Span`,
/// collected before inlining substitutes child derives, props, or `inject`s.
#[derive(Default)]
pub(crate) struct PlatformGuards(BTreeMap<Span, (u16, u16)>);

impl PlatformGuards {
    pub(crate) fn from_authored(checking: &Checking<'_>, components: &[Component]) -> Self {
        let mut guards = Self::default();
        for (i, c) in components.iter().enumerate() {
            let scope = PlatformScope::new(&c.resources, &c.derives);
            if scope.first_page().is_none() {
                continue;
            }
            for p in c.provides.iter().chain(&c.exposes) {
                guards.collect_ternaries(&p.expr, &scope);
            }
            // A derive's own ternary may test `page.platform` directly, not another derive.
            let direct = PlatformScope::new(&c.resources, &[]);
            for d in &c.derives {
                guards.collect_ternaries(&d.expr, &direct);
            }
            for _ in checking
                .authored(i)
                .structure()
                .walk_regions_with(scope, |node, scope| {
                    if let Some(cond) = node.condition() {
                        guards.record_guard(node.span(), scope.test_hosts(cond, false));
                    }
                    let attrs = node
                        .element()
                        .map(|(_, _, a)| a)
                        .or_else(|| node.component_use().map(|(_, _, a)| a));
                    for attr in attrs.into_iter().flatten() {
                        guards.collect_ternaries(&attr.value, scope);
                    }
                    node.bindings().map(|b| Some(scope.shadow(b)))
                })
            {}
        }
        guards
    }

    pub(crate) fn guard_for(&self, span: Span) -> (u16, u16) {
        self.0
            .get(&span)
            .copied()
            .unwrap_or((ALL_PLATFORMS, ALL_PLATFORMS))
    }

    fn record_guard(&mut self, span: Span, pair: (u16, u16)) {
        if span != Span::default() && pair != (ALL_PLATFORMS, ALL_PLATFORMS) {
            let prev = self.0.insert(span, pair);
            debug_assert!(prev.is_none_or(|p| p == pair));
        }
    }

    fn collect_ternaries(&mut self, expr: &Expr, scope: &PlatformScope<'_>) {
        if let Expr::Ternary(cond, a, b, span) = expr {
            self.record_guard(*span, scope.test_hosts(cond, false));
            // Do not descend into `cond`: `Expr::Ternary` shares `cond.span()` (and
            // `Expr::Binary` shares `left.span()`), so a leftmost ternary inside `cond`
            // collides with this span; `safe_area_vars` only walks `a` and `b`.
            self.collect_ternaries(a, scope);
            self.collect_ternaries(b, scope);
            return;
        }
        for (child, binds) in expr.scoped_operands() {
            if binds.iter().next().is_some() {
                self.collect_ternaries(child, &scope.shadow(binds));
            } else {
                self.collect_ternaries(child, scope);
            }
        }
    }
}

fn eval_expr(expr: &Expr, pages: &[&str], derives: &[(&str, (u16, u16))]) -> (u16, u16, bool) {
    match expr {
        Expr::Bool(true, _) => (ALL_PLATFORMS, 0, false),
        Expr::Bool(false, _) => (0, ALL_PLATFORMS, false),
        Expr::Ident(name, _) => derives
            .iter()
            .find(|(d, _)| *d == name.as_str())
            .map_or((ALL_PLATFORMS, ALL_PLATFORMS, false), |&(_, (y, n))| {
                (y, n, true)
            }),
        Expr::Unary(UnOp::Not, value, _) => {
            let (yes, no, tested) = eval_expr(value, pages, derives);
            (no, yes, tested)
        }
        Expr::Binary(op @ (BinOp::And | BinOp::Or), a, b, _) => {
            let (ay, an, at) = eval_expr(a, pages, derives);
            let (by, bn, bt) = eval_expr(b, pages, derives);
            if *op == BinOp::And {
                (ay & by, an | bn, at || bt)
            } else {
                (ay | by, an & bn, at || bt)
            }
        }
        Expr::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b, _) => {
            let (base, field, host) = match (a.as_ref(), b.as_ref()) {
                (Expr::Member(base, field, _), Expr::Str(host, _))
                | (Expr::Str(host, _), Expr::Member(base, field, _)) => (base, field, host),
                _ => return (ALL_PLATFORMS, ALL_PLATFORMS, false),
            };
            let bit = Plan::hatch_platform_bit(host);
            if bit == 0
                || field != "platform"
                || !matches!(&**base, Expr::Ident(name, _) if pages.contains(&name.as_str()))
            {
                return (ALL_PLATFORMS, ALL_PLATFORMS, false);
            }
            if *op == BinOp::Eq {
                (bit, ALL_PLATFORMS ^ bit, true)
            } else {
                (ALL_PLATFORMS ^ bit, bit, true)
            }
        }
        _ => (ALL_PLATFORMS, ALL_PLATFORMS, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_platforms_partition_hatch_hosts() {
        let mut seen = 0u16;
        for host in MODULE_PLATFORMS {
            let bit = Plan::hatch_platform_bit(host);
            assert!(bit != 0 && bit < OTHER_PLATFORM, "{host}: {bit}");
            assert_eq!(seen & bit, 0, "duplicate bit for {host}");
            seen |= bit;
        }
        assert_eq!(seen, HATCH_HOSTS);
        assert!(!has_solving_host(0));
        assert!(!has_solving_host(Plan::hatch_platform_bit("web")));
        assert!(has_solving_host(Plan::hatch_platform_bit("ios")));
        assert!(has_solving_host(OTHER_PLATFORM));
    }

    #[test]
    fn targets_mask_maps_empty_known_watch_and_terminal() {
        let web = Plan::hatch_platform_bit("web");
        let ios = Plan::hatch_platform_bit("ios");
        let tvos = Plan::hatch_platform_bit("tvos");
        assert_eq!(targets_mask([], false), ALL_PLATFORMS);
        assert_eq!(targets_mask(["web", "ios"], false), web | ios);
        assert_eq!(
            targets_mask(["web", "ios"], true),
            web | ios | OTHER_PLATFORM
        );
        assert_eq!(
            targets_mask(["web", "watchos"], false),
            web | OTHER_PLATFORM
        );
        let dir = std::env::temp_dir().join(format!("exact-reach-targets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(targets_mask_for(&dir, Profile::Web, None), ALL_PLATFORMS);
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, Some("web")),
            ALL_PLATFORMS
        );
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, Some("ios")),
            ALL_PLATFORMS
        );
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"dev.t","name":"T"},"host":{"ios":{}},"watch":{"source":"watch.contract","component":"W"}}"#,
        )
        .unwrap();
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, None),
            ios | OTHER_PLATFORM
        );
        assert_eq!(targets_mask_for(&dir, Profile::Watch, None), OTHER_PLATFORM);
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, Some("tvos")),
            ios | tvos | OTHER_PLATFORM
        );
        std::fs::write(
            dir.join("app.json"),
            r#"{"app":{"id":"dev.t","name":"T"},"host":{"web":{},"ios":{}}}"#,
        )
        .unwrap();
        assert_eq!(targets_mask_for(&dir, Profile::Web, None), web | ios);
        assert_eq!(targets_mask_for(&dir, Profile::Web, Some("ios")), web | ios);
        assert_eq!(targets_mask_for(&dir, Profile::Web, Some("web")), web | ios);
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, Some("tvos")),
            web | ios | tvos
        );
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, Some("watchos")),
            web | ios | OTHER_PLATFORM
        );
        std::fs::write(dir.join("terminal.contract"), "").unwrap();
        assert_eq!(
            targets_mask_for(&dir, Profile::Web, None),
            web | ios | OTHER_PLATFORM
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(bake_target("ios", Some("tvos"), None), "tvos");
        assert_eq!(
            bake_target("ios", None, Some("aarch64-apple-tvos-sim")),
            "tvos"
        );
        assert_eq!(bake_target("ios", None, Some("aarch64-apple-tvos")), "tvos");
        assert_eq!(
            bake_target("ios", Some("ios"), Some("aarch64-apple-ios-sim")),
            "ios"
        );
        assert_eq!(
            bake_target("ios", None, Some("aarch64-apple-ios-sim")),
            "ios"
        );
        assert_eq!(bake_target("ios", Some("watchos"), None), "watchos");
        assert_eq!(
            bake_target("ios", None, Some("aarch64-apple-watchos-sim")),
            "watchos"
        );
        assert_eq!(bake_target("linux", Some("android"), None), "android");
        assert_eq!(
            bake_target("linux", None, Some("aarch64-linux-android")),
            "android"
        );
        assert_eq!(
            bake_target("web", Some("unknown"), Some("wasm32-unknown-unknown")),
            "web"
        );
        assert_eq!(
            bake_target("ios", Some("linux"), Some("x86_64-unknown-linux-gnu")),
            "ios"
        );
    }

    #[test]
    fn scope_reads_direct_tests_and_one_level_derives_only() {
        let file = contract_syntax::parse(concat!(
            "shape Page\n  platform: string\n",
            "component App\n",
            "  resource page = exactPage() as shape Page\n",
            "  derive web = page.platform == \"web\"\n",
            "  derive web2 = web\n",
            "  derive never = false\n",
            "  view\n",
            "    if web\n      text \"a\"\n",
            "    if web2\n      text \"b\"\n",
            "    if never\n      text \"c\"\n",
            "    for web in [true] key=web\n      if web\n        text \"d\"\n",
        ))
        .unwrap();
        let c = &file.components[0];
        let scope = PlatformScope::new(&c.resources, &c.derives);
        let web = Plan::hatch_platform_bit("web");
        let cond = |i: usize| match &c.view[i] {
            contract_syntax::Node::When { cond, .. } => cond,
            _ => unreachable!(),
        };
        assert_eq!(scope.test_hosts(cond(0), true), (web, ALL_PLATFORMS ^ web));
        assert_eq!(
            scope.test_hosts(cond(1), true),
            (ALL_PLATFORMS, ALL_PLATFORMS)
        );
        assert_eq!(
            scope.test_hosts(cond(2), true),
            (ALL_PLATFORMS, ALL_PLATFORMS)
        );
        let loop_binds = c.view[3].scoped_child_lists()[0].1;
        assert_eq!(
            scope.shadow(loop_binds).test_hosts(cond(0), true),
            (ALL_PLATFORMS, ALL_PLATFORMS)
        );
        let lit_false = Expr::Bool(false, Span::default());
        let lit_true = Expr::Bool(true, Span::default());
        assert_eq!(scope.test_hosts(&lit_false, true), (0, ALL_PLATFORMS));
        assert_eq!(scope.test_hosts(&lit_true, true), (ALL_PLATFORMS, 0));
        assert_eq!(
            scope.test_hosts(&lit_false, false),
            (ALL_PLATFORMS, ALL_PLATFORMS)
        );
        assert_eq!(
            scope.test_hosts(&lit_true, false),
            (ALL_PLATFORMS, ALL_PLATFORMS)
        );
        assert_eq!(scope.test_hosts(cond(0), false), (web, ALL_PLATFORMS ^ web));
    }
}
