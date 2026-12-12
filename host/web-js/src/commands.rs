//! What a compiled plan links only because it uses it (LLP 1047.002 D1): the
//! host commands its actions name, imported from commands.js by name, the
//! dialog glue its dialogs, alerts, menus and popovers need on the page, and
//! the pieces its links, iframes, lists and buttons need.
use crate::code::Uses;
use crate::style;
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, NodesId, Plan};
use exact_web::host::template::Parts;
use std::collections::BTreeSet;

/// Whether a link binds its `href`, `rel` or `target`: its `rel` and `target`
/// then follow them (links.js). A static link's the template wrote whole
/// (element.rs `props_of`).
pub(super) fn links(plan: &Plan, parts: &[Option<Parts>]) -> bool {
    parts
        .iter()
        .zip(plan.nodes.iter())
        .any(|(p, n)| p.as_ref().is_some_and(|p| p.tag == "a") && binds_link(plan, &n))
}

/// A link that binds its `href`, `rel` or `target` carries its author's own
/// `rel` and `target`, in place of what element.rs `props_of` wrote for the
/// static ones alone: links.js writes what the three need as the bound ones
/// arrive.
pub(crate) fn authored_link(
    plan: &Plan,
    node: &exact_plan::NodesRow,
    authored: Option<exact_kernel::NodeRef<'_>>,
    parts: &mut Parts,
) {
    if parts.tag != "a" || !binds_link(plan, node) {
        return;
    }
    // A tab's `rel` is no attribute (element.rs `props_of`).
    let tab = authored
        .as_ref()
        .is_some_and(|n| n.props.str(PropId::AccessibilityRole) == Some("tab"));
    for (name, id) in [("rel", PropId::Rel), ("target", PropId::Target)] {
        let said = authored.as_ref().and_then(|n| n.props.str(id));
        match said.filter(|_| !(tab && id == PropId::Rel)) {
            Some(v) => parts.props.insert(name.into(), v.into()),
            None => parts.props.remove(name),
        };
    }
}

/// Whether `node` has an authored literal `role="link"` as its last `role` binding.
pub(crate) fn authored_literal_link_role(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    node.bindings
        .iter()
        .map(|b| plan.binding(b))
        .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
        .last()
        .is_some_and(|b| {
            b.written
                && style::literal(plan, plan.code(b.expr))
                    .is_some_and(|v| v.as_str() == Some("link"))
        })
}

/// Whether `node` is a modal/fullscreen/popover route root or a reorder grip, where
/// the page projects `dialog` or `button` if no `role` attribute is present.
pub(crate) fn projects_host_role(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    let dialog = |b: exact_plan::BindingsRow| {
        style::literal(plan, plan.code(b.expr))
            .is_none_or(|v| matches!(v.as_str(), Some("modal" | "fullscreen" | "popover")))
    };
    node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
        b.kind == BindingKind::Prop
            && (b.id == PropId::ReorderFor as u16
                || (b.id == PropId::NavigationPresentation as u16 && dialog(b)))
    })
}

/// Whether an `<a>` from Contract's `link` with an authored `role` must keep
/// `role="link"` written even while `href` is present so host role projection
/// (`input-glue.js` `dialog`, `group-glue.js` `bind`) does not overwrite it (#2782).
pub(crate) fn keeps_link_role(plan: &Plan, node: &exact_plan::NodesRow, parts: &Parts) -> bool {
    parts.tag == "a"
        && exact_web::host::is_authored_link_node(plan, node)
        && projects_host_role(plan, node)
}

/// Whether links.js writes the `role="link"` the author wrote on a link that
/// binds its `href` (or has a scheme-dependent `href`), while the link has none
/// (expo/exact#2782). Modal route roots and reorder grips keep `role="link"`
/// statically via [`keeps_link_role`] instead of toggling it.
pub(crate) fn link_role(plan: &Plan, node: &exact_plan::NodesRow, parts: &Parts) -> bool {
    parts.tag == "a" && authored_literal_link_role(plan, node) && !projects_host_role(plan, node)
}

/// Literal native role stripped from static attributes that must be restored
/// whenever a bound attribute (`href` on `<a>`, `multiple` on `<select>`) removes
/// the element's native role at runtime.
pub(crate) fn role_fallback(
    plan: &Plan,
    node: &exact_plan::NodesRow,
    parts: &Parts,
    prop: PropId,
) -> Option<&'static str> {
    if prop == PropId::Href && link_role(plan, node, parts) {
        return Some(",\"link\"");
    }
    if prop == PropId::Multiple && parts.tag == "select" {
        let combobox = node
            .bindings
            .iter()
            .map(|b| plan.binding(b))
            .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
            .last()
            .is_some_and(|b| {
                b.written
                    && style::literal(plan, plan.code(b.expr))
                        .is_some_and(|v| v.as_str() == Some("combobox"))
            });
        if combobox {
            return Some(",\"combobox\"");
        }
    }
    if prop == PropId::AccessibilityRole {
        if parts.tag == "button" && exact_web::host::is_authored_link_node(plan, node) {
            return Some(",\"button\"");
        }
        if keeps_link_role(plan, node, parts) {
            return Some(",\"link\"");
        }
    }
    None
}

/// Whether the node binds `href`, `rel` or `target` to other than a literal, or
/// has a literal `href` with no literal `target` whose external classification
/// depends on the served page's protocol or non-root `host.web.base`, or a
/// scheme-dependent literal `href` paired with an authored `role="link"`.
fn binds_link(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    let mut has_target = false;
    let mut dynamic_target = false;
    let mut dynamic_role = false;
    for b in node.bindings.iter().map(|b| plan.binding(b)) {
        if b.kind != BindingKind::Prop
            || ![PropId::Href, PropId::Rel, PropId::Target]
                .iter()
                .any(|id| b.id == *id as u16)
        {
            continue;
        }
        match style::literal(plan, plan.code(b.expr)) {
            None => return true,
            Some(v) if b.id == PropId::Target as u16 => has_target = v.as_str().is_some(),
            Some(v) if b.id == PropId::Href as u16 => {
                if let Some(href) = v.as_str() {
                    dynamic_target = exact_web::document::scheme_dependent_href(href)
                        || exact_web::document::base_dependent_href(href);
                    dynamic_role = exact_web::document::scheme_dependent_navigable(href)
                        && authored_literal_link_role(plan, node)
                        && !projects_host_role(plan, node);
                }
            }
            Some(_) => {}
        }
    }
    (dynamic_target && !has_target) || dynamic_role
}

/// Whether the view has an iframe, whose guest origin, sources and app files
/// iframes.js keeps.
pub(super) fn iframes(parts: &[Option<Parts>]) -> bool {
    parts.iter().flatten().any(|p| p.tag == "iframe")
}

/// Whether any node may say `prop`, literal or bound. The plan's nodes include deferred arms and component mounts.
pub(super) fn has_prop(plan: &Plan, prop: PropId) -> bool {
    plan.nodes.iter().any(|n| {
        n.bindings
            .iter()
            .map(|b| plan.binding(b))
            .any(|b| b.kind == BindingKind::Prop && b.id == prop as u16)
    })
}

/// Whether the view has a List, whose rows list-items.js keeps as list items
/// (navigation.js `listItem`).
pub(super) fn lists(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|n| n.node_type == NodeType::List as u8)
}

/// Whether a `button` may be other than a platform control (one without
/// `data-button-style`), whose bound fill is read on the page (button-fill.js).
/// The style is a static attribute (element.rs `props_of`) unless it is bound.
pub(super) fn button_fills(plan: &Plan, parts: &[Option<Parts>]) -> bool {
    parts.iter().zip(plan.nodes.iter()).any(|(p, n)| {
        p.as_ref().is_some_and(|p| {
            p.tag == "button"
                && (!p.props.contains_key("data-button-style")
                    || n.bindings
                        .iter()
                        .map(|b| plan.binding(b))
                        .any(|b| b.kind == BindingKind::Prop && b.id == PropId::ButtonStyle as u16))
        })
    })
}

/// The names host/web-js/commands.js exports: the host commands a compiled
/// plan imports from it by name. Read from the file as the compiler is built,
/// so the list and the module cannot drift; a command the file does not export
/// is rt.js's own or a loaded piece's.
fn commands_js_exports() -> &'static BTreeSet<&'static str> {
    static EXPORTS: std::sync::OnceLock<BTreeSet<&'static str>> = std::sync::OnceLock::new();
    EXPORTS.get_or_init(|| {
        include_str!("../commands.js")
            .lines()
            .filter_map(|line| line.strip_prefix("export const "))
            .map(|rest| {
                rest.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '$'))
                    .next()
                    .unwrap_or("")
            })
            .filter(|name| !name.is_empty())
            .collect()
    })
}

/// The commands the plan's actions name that commands.js exports, in name
/// order. A command rt.js carries itself, or a loaded piece adds, is not among
/// them and is dispatched as before.
pub(super) fn linked(uses: &Uses) -> Vec<String> {
    (uses.commands.iter())
        .filter(|name| commands_js_exports().contains(name.as_str()))
        .cloned()
        .collect()
}

/// The import of each, as `$c_<name>`, and a haptic's lifecycle watcher.
pub(super) fn import(commands: &[String]) -> String {
    format!(
        "import{{{}}}from\"./commands.js\";{}",
        commands
            .iter()
            .map(|c| format!("{c} as $c_{c}"))
            .collect::<Vec<_>>()
            .join(","),
        if commands.iter().any(|c| c == "haptic") {
            "import{watchOutput as $watchOutput}from\"./output.js\";"
        } else {
            ""
        }
    )
}

/// The call that hands them to the runtime (rt.js `useCommands`); `slot` is
/// that function as the module imported it.
pub(super) fn install(slot: &str, commands: &[String]) -> String {
    let table: Vec<String> = commands.iter().map(|c| format!("{c}:$c_{c}")).collect();
    format!(
        "{}{slot}({{{}}});",
        if commands.iter().any(|c| c == "haptic") {
            "$watchOutput();"
        } else {
            ""
        },
        table.join(",")
    )
}

/// Whether the node is a dialog, an alertdialog, a menu or a popover, literal
/// or bound (a bound role or popover counts as any): the page then adds
/// prompt-glue.js, alert-message.js and menu-rows.js (main.rs `dialogs.flag`,
/// build.mjs).
pub(super) fn dialog_glue(
    plan: &Plan,
    tag: &str,
    attrs: &[(String, String)],
    node: NodesId,
) -> bool {
    tag == "dialog"
        || attrs.iter().any(|a| {
            a.0 == "popover" || (a.0 == "role" && ["alertdialog", "menu"].contains(&a.1.as_str()))
        })
        || plan
            .node(node)
            .bindings
            .iter()
            .map(|b| plan.binding(b))
            .any(|b| {
                b.kind == BindingKind::Prop
                    && (b.id == PropId::Popover as u16
                        || b.id == PropId::AccessibilityRole as u16
                            && match style::literal(plan, plan.code(b.expr)) {
                                Some(v) => matches!(v.as_str(), Some("alertdialog" | "menu")),
                                None => true,
                            })
            })
}

/// Hands the locale slot `s_<slot>` to chosen.js, for a plan that calls
/// `setLocale`: its choice is written there before the state initializers run.
pub(super) fn locale_slot(plan: &Plan, body: &mut String, slot: impl std::fmt::Display) {
    use std::fmt::Write as _;
    if exact_runner::uses::chooses_locale(plan) {
        let _ = write!(body, "$localeSlot(s_{slot});");
    }
}

/// The format slot `s_<format>`, for a plan whose tables carry format data
/// (LLP 1054.000.003 D6): format-locale.js takes each table's record and
/// makes the slot from the locale slot `s_<locale>`, before any initializer,
/// which may format.
pub(super) fn format_slot(plan: &Plan, body: &mut String, locale: u32) {
    use std::fmt::Write as _;
    let Some(format) = plan.format else {
        return;
    };
    let records: Vec<String> = plan
        .locales
        .iter()
        .map(|row| serde_json::to_string(&[plan.str(row.name), plan.str(row.format)]).unwrap())
        .collect();
    let _ = write!(
        body,
        "$formats([{}]);const s_{}=$formatSlot(s_{locale});",
        records.join(","),
        format.0
    );
}

/// The surfaces the app's GPU modules draw, as the build read them from
/// their compiled registries (`EXACT_JS_GPU_SURFACES`, comma-separated;
/// host/web-js/build.mjs).
pub(super) fn gpu_surfaces() -> Vec<String> {
    surface_list("EXACT_JS_GPU_SURFACES")
}

/// The surfaces of packages whose GPU `targets` omit the web that nothing
/// else draws, neither a GPU module of the app nor a data source on
/// Canvas 2D (`EXACT_JS_UNREGISTERED_SURFACES`; LLP 1153.003 D5.8).
pub(super) fn unregistered_surfaces() -> Vec<String> {
    surface_list("EXACT_JS_UNREGISTERED_SURFACES")
}

std::thread_local! {
    static SURFACE_OVERRIDE: std::cell::RefCell<Option<(String, String)>> =
        const { std::cell::RefCell::new(None) };
}

/// Run `f` with explicit GPU and unregistered surface lists (used by
/// `compile-serve` so per-request surface settings never mutate process env).
pub(crate) fn with_surfaces<R>(gpu: String, unregistered: String, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<(String, String)>);
    impl Drop for Restore {
        fn drop(&mut self) {
            let prev = self.0.take();
            SURFACE_OVERRIDE.with(|s| *s.borrow_mut() = prev);
        }
    }
    let prev = SURFACE_OVERRIDE.with(|s| s.borrow_mut().replace((gpu, unregistered)));
    let _restore = Restore(prev);
    f()
}

fn surface_list(var: &str) -> Vec<String> {
    let raw = SURFACE_OVERRIDE.with(|s| {
        s.borrow().as_ref().map(|(gpu, unregistered)| {
            if var == "EXACT_JS_GPU_SURFACES" {
                gpu.clone()
            } else {
                unregistered.clone()
            }
        })
    });
    raw.unwrap_or_else(|| std::env::var(var).unwrap_or_default())
        .split(',')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    fn emitted(view: &str) -> String {
        let source = format!(
            "component App\n  state on = false\n  action go\n    on = not on\n  view\n    column\n{view}"
        );
        crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
            .unwrap()
            .js
    }

    /// @ref LLP 1047.002 D1 — list-items.js (a List's rows kept as list
    /// items) is linked only by a plan with a List.
    #[test]
    fn list_items_link_only_where_a_plan_has_a_list() {
        let js = emitted("      list\n        for x in [1, 2] key=x\n          text `${x}`\n");
        assert!(js.contains("import\"./list-items.js\";"), "{js}");
        let js = emitted("      for x in [1, 2] key=x\n        text `${x}`\n");
        assert!(!js.contains("list-items.js"), "{js}");
    }

    #[test]
    fn page_scrolling_links_where_a_plan_can_make_a_page_scroller() {
        let root = "component App\n  view\n    main navigationKey=\"home\" navigationBack=\"back\"\n      column navigationKey=\"home\"\n        text \"Page\"\n";
        let root = crate::emit::emit(&contract::compile(root).unwrap(), false, false)
            .unwrap()
            .js;
        for js in [
            emitted("      scroll document height=100\n        text \"Page\"\n"),
            emitted("      if on\n        scroll document=(not on) height=100\n          text \"Page\"\n"),
            root,
        ] {
            let install = js.find("$installDocumentScroll();");
            assert!(js.contains("from\"./document-scroll.js\";"), "{js}");
            assert!(install.is_some() && install < js.find("mount($R=>"), "{js}");
        }
        let js = emitted("      scroll height=100\n        text \"Page\"\n");
        assert!(!js.contains("document-scroll.js"), "{js}");
    }

    /// expo/exact#2782 — links.js is handed `role="link"` only for a link
    /// whose author wrote it and bound its `href`, and that is no route the
    /// page may present as a dialog and no reorder grip.
    #[test]
    fn an_authored_link_role_goes_with_a_bound_href() {
        let handed = |said: &str| {
            let link = "      link href=(on ? \"/docs\" : \"\")";
            emitted(&format!("{link}{said}\n        text \"Docs\"\n")).contains(",\"link\");")
        };
        assert!(handed(" role=\"link\""));
        assert!(handed(
            " role=\"link\" navigationKey=\"docs\" navigationPresentation=\"push\""
        ));
        for said in [
            "",
            " role=\"button\"",
            " role=(on ? \"link\" : \"button\")",
            " role=\"link\" navigationKey=\"docs\" navigationPresentation=\"modal\"",
            " role=\"link\" navigationKey=\"docs\" navigationPresentation=(on ? \"modal\" : \"push\")",
            " role=\"link\" reorderFor=\"rows\"",
        ] {
            assert!(!handed(said), "{said}");
        }
    }

    /// @ref LLP 1047.002 D1 — button-fill.js (a bound fill on a button that is
    /// not a platform control) is linked only by a plan with such a button, or
    /// one whose style is bound.
    #[test]
    fn button_fill_links_only_where_a_button_may_not_be_a_platform_control() {
        for view in [
            "      button press=go appearance=\"none\"\n        text \"Go\"\n",
            "      button press=go buttonStyle=(on ? \"filled\" : \"bordered\")\n        text \"Go\"\n",
        ] {
            assert!(emitted(view).contains("import\"./button-fill.js\";"), "{view}");
        }
        let js = emitted("      button press=go\n        text \"Go\"\n");
        assert!(!js.contains("button-fill.js"), "{js}");
    }

    #[test]
    fn links_js_links_for_scheme_dependent_static_href_only_without_target() {
        for view in [
            "      link href=\"http:docs.example/help\"\n        text \"Go\"\n",
            "      link href=\"https:/docs.example/help\"\n        text \"Go\"\n",
            "      link href=\"/\\\\docs.example/guide\"\n        text \"Go\"\n",
            "      link href=\"\\\\\\\\example.invalid\\\\guide\"\n        text \"Go\"\n",
        ] {
            assert!(emitted(view).contains("from\"./links.js\";"), "{view}");
        }
        for view in [
            "      link href=\"https://example.invalid/\"\n        text \"Go\"\n",
            "      link href=\"//example.invalid/guide\"\n        text \"Go\"\n",
            "      link href=\"https:#help\"\n        text \"Go\"\n",
            "      link href=\"http:docs.example/help\" target=\"_self\"\n        text \"Go\"\n",
            "      link href=\"/\\\\docs.example/guide\" target=\"_self\"\n        text \"Go\"\n",
        ] {
            assert!(!emitted(view).contains("links.js"), "{view}");
        }
    }
}
