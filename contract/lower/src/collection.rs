//! Conservative initial flow shape for opt-in variable-size collections: a
//! block list scrolls vertically; a flex row scrolls horizontally, CSS's
//! carousel (LLP 1070 H2).
use super::{err, values::numeric_literal, LowerError, Lowerer};
use contract_syntax::{Attr, Expr, Node, Span};
use contract_types::{Scope, Ty};
use exact_kernel::{
    style::{metrics::Column, scale::COLUMNS, theme, window_margin},
    StyleMask, StyleValue,
};
use std::sync::Arc;

fn literal<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a Attr> {
    attrs.iter().find(|a| a.name == name)
}
fn string(a: &Attr) -> Option<&str> {
    match &a.value {
        Expr::Str(s, _) => Some(s),
        _ => None,
    }
}
fn attr_style_name(name: &str) -> &str {
    contract_syntax::state::state_of(name)
        .map(|(_, row)| row)
        .or_else(|| contract_syntax::media::media_of(name).map(|(_, row)| row))
        .unwrap_or(name)
}
fn valid_align_content(expr: &Expr, row: bool) -> bool {
    match expr {
        Expr::None(_) => true,
        Expr::Str(s, _) if row => s == "normal",
        Expr::Str(s, _) => matches!(
            s.as_str(),
            "normal" | "start" | "flex-start" | "end" | "flex-end"
        ),
        Expr::Ternary(_, t, f, _) => valid_align_content(t, row) && valid_align_content(f, row),
        _ => false,
    }
}

/// Whether a virtualized list's attributes make it a row list: `display:
/// flex`, whose `flex-direction` is CSS's default `row`. Only literals
/// count; the collection's axis is fixed when it is created.
pub(super) fn row_list(attrs: &[Attr]) -> bool {
    literal(attrs, "display").and_then(string) == Some("flex")
}

/// `reach-margin` (@ref LLP 1145 D4): one or two literal nonnegative px or
/// % lengths, before and after, as the runner and list.js read them.
fn reach_margin(a: &Attr, virtualized: bool) -> Result<(), LowerError> {
    if !virtualized {
        return err("lower-list-virtualized", "`reach-margin` sets how far ahead of an edge a virtualized list's `reachstart` and `reachend` fire; it goes on `list virtualized=true`", a.span);
    }
    let length = |part: &str| {
        let part = part.to_ascii_lowercase();
        part.strip_suffix("px")
            .or_else(|| part.strip_suffix('%'))
            .is_some_and(|n| {
                super::intersect::css_number(n)
                    && n.parse::<f64>().is_ok_and(|n| n.is_finite() && n >= 0.0)
            })
    };
    match string(a) {
        Some(s)
            if (1..=2).contains(&s.split_ascii_whitespace().count())
                && s.split_ascii_whitespace().all(length) =>
        {
            Ok(())
        }
        _ => err("lower-reach-margin", "`reach-margin` takes a literal: one or two nonnegative px or % lengths, before and after, a % being of the list's port (for example \"200%\" or \"0px 800px\"); the default is one port, \"100%\"", a.span),
    }
}

fn fixed_offset(value: &Expr) -> bool {
    numeric_literal(value) == Some(0.0)
        || matches!(value, Expr::Str(s, _) if s == "auto"
            || s.strip_suffix("px").unwrap_or(s).parse::<f64>() == Ok(0.0))
}

fn fixed_margin(value: &Expr) -> bool {
    let number = match value {
        Expr::Str(s, _) => exact_kernel::style::cells::parse(s)
            .or_else(|| exact_kernel::style::relative::parse(s).map(|(_, n)| n))
            .or_else(|| {
                let mut style = exact_kernel::StyleProps::default();
                style
                    .set_dynamic(
                        exact_kernel::StyleId::MarginTop,
                        &exact_kernel::StyleValue::Text(s.into()),
                    )
                    .ok()?;
                match style.margin_top {
                    exact_kernel::Dimension::Points(n) | exact_kernel::Dimension::Percent(n) => {
                        Some(n)
                    }
                    _ => None,
                }
            })
            .map(f64::from),
        _ => numeric_literal(value),
    };
    number.is_some_and(|n| n.is_finite() && n >= 0.0)
}

impl Lowerer<'_> {
    fn window_margin_text(&self, text: &str) -> Result<(), String> {
        let takes = |kind, _| kind == theme::Kind::Length;
        let check = |value: &str| window_margin(&StyleValue::Text(value.into()));
        if theme::measure(text, takes).is_none() {
            return check(text)
                .map(drop)
                .map_err(|why| format!("{text:?} {why}"));
        }
        let tables = self.window_margin_themes.get_or_init(|| {
            let count = self.theme.iter().map(|e| e.slices.len()).max().unwrap_or(0);
            (0..count.max(1))
                .map(|mode| {
                    theme::kinded(self.theme.iter().filter_map(|e| {
                        let kind = super::theme::kernel_kind(e.kind)?;
                        let value = e.slices.get(mode).unwrap_or(&e.value);
                        Some((
                            e.name.as_str(),
                            value.as_str(),
                            false,
                            kind,
                            !e.slices.is_empty(),
                        ))
                    }))
                })
                .collect()
        });
        let mut varies = false;
        for (host, column) in COLUMNS {
            let terminal = self.profile == super::Profile::Terminal;
            if terminal != (column == Column::Terminal) {
                continue;
            }
            let mut first = None;
            for table in tables {
                let _scope = theme::bind(table);
                let (_, resolved) = theme::measure_in(text, takes, column)
                    .ok_or_else(|| format!("{text:?} does not resolve to a length on {host}"))?;
                let length = check(&resolved).map_err(|why| {
                    let place = if tables.len() > 1 {
                        " in an app mode"
                    } else {
                        ""
                    };
                    format!("{text:?} resolves to {resolved:?} on {host}{place}, which {why}")
                })?;
                varies |= *first.get_or_insert(length) != length;
            }
        }
        if varies {
            return Err(format!("{text:?} changes with the app's modes"));
        }
        Ok(())
    }

    fn window_margin_value(
        &self,
        value: &Expr,
        written: Option<&str>,
        row_names: [Option<&str>; 2],
    ) -> Result<(), String> {
        if let Some(n) = numeric_literal(value) {
            return window_margin(&StyleValue::Number(n))
                .map(drop)
                .map_err(|why| format!("{n} {why}"));
        }
        if let Expr::Str(text, _) = value {
            return self.window_margin_text(text);
        }
        let why = if value
            .walk()
            .any(|e| matches!(e, Expr::Ident(n, _) if row_names.contains(&Some(n.as_str()))))
        {
            "reads the row or its index"
        } else {
            "is computed at run time"
        };
        let value = written.map_or_else(|| "The expression".into(), |text| format!("`{text}`"));
        Err(format!("{value} {why}"))
    }

    /// `keep-mounted=keys` (@ref LLP 1010 §6.11): a list of row keys, each a
    /// string, number or bool or an option of one, as a `for`'s `key=` is.
    pub(super) fn bind_keep_mounted(
        &mut self,
        attr: &Attr,
        scope: &Scope,
        locals: u16,
        bindings: &mut Vec<exact_plan::BindingsRow>,
    ) -> Result<(), LowerError> {
        let (code, ty) = self.typed_code(&attr.value, scope, locals)?;
        let key = |t: &Ty| {
            matches!(
                t,
                Ty::String | Ty::Number | Ty::Bool | Ty::Enum(_) | Ty::Unknown
            )
        };
        let keys = match &ty {
            Ty::List(item) => match item.as_ref() {
                Ty::Option(inner) => key(inner),
                item => key(item),
            },
            _ => false,
        };
        if !keys {
            return err(
                "lower-attr-type",
                format!("`keep-mounted` takes a list of row keys, each a string, number or bool (or an option of one, `none` naming no row), as the `for`'s `key=` gives them: `keep-mounted=[first(ids), ids.at(-1)]`; this is {ty}"),
                attr.span,
            );
        }
        bindings.push(super::prop_row(
            exact_kernel::PropId::KeepMounted,
            code,
            attr.written,
        ));
        Ok(())
    }

    pub(super) fn check_collection(
        &self,
        tag: &str,
        attrs: &[Attr],
        children: &[Node],
        span: Span,
        scope: &Scope,
        panel: bool,
    ) -> Result<(), LowerError> {
        let virtualized = tag == "list"
            && attrs
                .iter()
                .any(|a| a.name == "virtualized" && matches!(a.value, Expr::Bool(true, _)));
        if !virtualized {
            if let Some(edge) = attrs
                .iter()
                .find(|a| matches!(a.name.as_str(), "reachstart" | "reachend"))
            {
                return err(
                    "lower-collection-edge",
                    super::vocab::collection_edge_refusal(&edge.name),
                    edge.span,
                );
            }
            if let Some(range) = attrs.iter().find(|a| a.name == "visiblerangechange") {
                return err(
                    "lower-list-virtualized",
                    super::vocab::collection_visible_range_refusal(),
                    range.span,
                );
            }
        }
        if let Some(margin) = literal(attrs, "reach-margin") {
            reach_margin(margin, virtualized)?;
        }
        if let Some(keep) = literal(attrs, "keep-mounted") {
            if !virtualized {
                return err("lower-list-virtualized", "`keep-mounted` names rows a virtualized list keeps mounted wherever its window is; it goes on `list virtualized=true`, whose rows are the only ones that unmount", keep.span);
            }
            self.check_kept_keys(keep, children, scope)?;
        }
        let reorder = literal(attrs, "reorderdrop");
        if let Some(reorder) = reorder {
            if !virtualized && !(tag == "list" && literal(attrs, "listStyle").is_some()) {
                return err("lower-reorder-collection", format!("`reorderdrop` needs a vertical virtualized list or a grouped settings list. On `{tag}`, write `list virtualized=true` with one keyed `for`, or `list appearance=\"auto\"` with sections; name the list's id with `reorderFor`"), reorder.span);
            }
            let layout = self.with_class_rows(attrs);
            let display = literal(&layout, "display");
            let horizontal = matches!(display.and_then(string), Some("flex" | "inline-flex"))
                && literal(&layout, "flex-direction").and_then(string) != Some("column");
            if !virtualized
                && (display
                    .is_some_and(|a| matches!(string(a), None | Some("grid" | "inline-grid")))
                    || horizontal)
            {
                return err(
                    "lower-collection-reorder",
                    "reordering a grouped list needs vertical sections in block flow",
                    reorder.span,
                );
            }
        }
        if tag == "list" {
            for child in Node::walk(children) {
                if let Node::Element {
                    tag, attrs: inner, ..
                } = child
                {
                    if tag == "list"
                        && (literal(attrs, "listStyle").is_some() && reorder.is_some()
                            || literal(inner, "reorderdrop").is_some()
                                && crate::grouped::style(tag, &self.with_class_rows(inner))?
                                    .is_some())
                    {
                        return err("lower-collection-reorder", "reordering a grouped list is confined to a single list; move the nested list outside it", child.span());
                    }
                }
            }
        }
        self.check_group(tag, virtualized, attrs)?;
        if let Some(opt) = literal(attrs, "virtualized")
            .filter(|opt| tag != "list" || !matches!(opt.value, Expr::Bool(..)))
        {
            return err(
                "lower-collection-opt-in",
                "`virtualized` requires a literal boolean on `list`",
                opt.span,
            );
        }
        if !virtualized {
            if reorder.is_some() {
                let mut inner;
                let scope = if panel {
                    inner = scope.clone();
                    inner.push_none();
                    &inner
                } else {
                    scope
                };
                self.check_grouped_reorder_keys(attrs, children, scope)?;
            }
            return Ok(());
        }
        // A class's rows are its literals: a percentage there is refused too.
        let own = self.with_class_rows(attrs);
        let row = row_list(&own);
        self.collection_axis(attrs, row, span, scope)?;
        // Computed bounds are checked by the bake's measured-layout lint.
        // Merely spelling `auto` or a non-growing flex is not a bound.
        if !row
            && !attrs.iter().any(|a| match a.name.as_str() {
                "height" | "max-height" => !matches!(&a.value, Expr::Str(s, _) if s == "auto"),
                "flex" => super::values::flex_bounds(&a.value),
                _ => false,
            })
        {
            return err("lower-collection-unbounded", "a virtualized list needs height, max-height, or flex constraining its vertical scrollport", span);
        }
        self.collection_inset(&own, row, scope)?;
        self.collection_flow(&own, attrs.len(), Some(row), [None; 2])?;
        let mut rows = children.iter().filter(|n| matches!(n, Node::Each { .. }));
        let Some(
            each @ Node::Each {
                body,
                key,
                var,
                index,
                ..
            },
        ) = rows.next()
        else {
            return err(
                "lower-collection-template",
                "a virtualized list needs one direct keyed `for`; put its data rows in that `for`",
                span,
            );
        };
        if rows.next().is_some() {
            return err("lower-collection-template", "a virtualized list holds one direct `for`; put another `for` inside an element (all its rows mount), or use a separate list", span);
        }
        if children.len() > 1 {
            if row {
                return err("lower-collection-fixed", "fixed content needs a vertical virtualized list; move it outside this horizontal list", span);
            }
            if literal(&own, "appearance").and_then(string) != Some("none") {
                return err("lower-collection-fixed", "fixed content in a virtualized cells list is not supported yet; write appearance=\"none\" on the list", span);
            }
            for fixed in children.iter().filter(|n| !matches!(n, Node::Each { .. })) {
                let fixed = std::slice::from_ref(fixed);
                // Its flow roots: elements other than `display: contents`, seen
                // through those and through `if`, `for` and `match`.
                let roots = Node::walk_with(fixed, (), |node, _| {
                    let through = match node {
                        Node::Element { attrs, .. } => {
                            literal(&self.with_class_rows(attrs), "display").and_then(string)
                                == Some("contents")
                        }
                        _ => true,
                    };
                    [through.then_some(()); 2]
                });
                for (node, ()) in roots {
                    if let Node::Element {
                        tag, attrs, span, ..
                    } = node
                    {
                        self.check_fixed_root(tag, attrs, *span)?;
                    }
                }
                for node in Node::walk(fixed) {
                    if let Node::Element { attrs, .. } = node {
                        if let Some(opt) = literal(attrs, "virtualized")
                            .filter(|a| !matches!(a.value, Expr::Bool(false, _)))
                        {
                            return err("lower-collection-fixed", "a virtualized list cannot live in fixed content; move it into a data row or outside the enclosing list, or write virtualized=false", opt.span);
                        }
                    }
                }
            }
        }
        self.check_nested(body, false)?;
        let [Node::Element { tag, attrs, .. }] = body.as_slice() else {
            return err("lower-collection-template", "a `for` in a virtualized list needs exactly one element flow root (wrap conditional or multiple roots in column)", span);
        };
        if tag == "dialog" {
            return err(
                "lower-collection-flow",
                "a virtual row root must participate in normal flow",
                span,
            );
        }
        let [inner, _] =
            contract_types::view_frames(each, &Arc::new(scope.clone()), &self.types.shapes);
        let row_scope = inner.as_deref().unwrap_or(scope);
        let constant =
            |e: &Expr, string_only| self.constants(row_scope).template_constant(e, string_only);
        let mut row_attrs = std::borrow::Cow::Owned(self.with_class_rows(attrs));
        super::values::fold_attr_templates(&mut row_attrs, &constant);
        self.collection_flow(&row_attrs, attrs.len(), None, [Some(var), index.as_deref()])?;
        if reorder.is_some() {
            if let Some(inner) = inner {
                self.check_reorder_key(key, &inner)?;
            }
        }
        Ok(())
    }

    /// An element's attributes followed by its class's rows. An unknown
    /// class is the element's own refusal; here it has no rows.
    fn with_class_rows(&self, attrs: &[Attr]) -> Vec<Attr> {
        let mut expanded = attrs.to_vec();
        if let Some((_, rows)) = self.class_rows(attrs).ok().flatten() {
            expanded.extend(rows);
        }
        expanded
    }

    /// `reorderGroup` (@ref LLP 1094 D1): lists that share one exchange rows,
    /// so each takes the drop (`reorderdrop`) and is named by its `id` in the
    /// drop's `ReorderEvent`. A row list and a nested list are refused by
    /// their own reorder rules, and a grouped list, which builds every row
    /// and reorders within itself, joins none (LLP 1094 §7).
    fn check_group(&self, tag: &str, virtualized: bool, attrs: &[Attr]) -> Result<(), LowerError> {
        let Some(group) = attrs.iter().find(|a| a.name == "reorderGroup") else {
            if let Some(event) = attrs.iter().find(|a| a.name == "reordertargetchange") {
                return err(
                    "lower-reorder-group",
                    "`reordertargetchange` needs a list with a `reorderGroup`",
                    event.span,
                );
            }
            return Ok(());
        };
        let has = |name: &str| attrs.iter().any(|a| a.name == name);
        // Its repair is not `virtualized=true`, which a grouped list refuses too
        if let Ok(Some(_)) = crate::grouped::style(tag, &self.with_class_rows(attrs)) {
            return err("lower-reorder-group", "a grouped list's rows move only within it, so it joins no `reorderGroup`: remove `reorderGroup`, or, for rows that move between lists, give up the grouping: write `list appearance=\"none\" virtualized=true` without `listStyle`, its sections flattened into one keyed `for` directly in the list", group.span);
        }
        if !virtualized || !has("reorderdrop") || !has("id") {
            return err("lower-reorder-group", "`reorderGroup` joins lists that take a drop: give this `list virtualized=true` a `reorderdrop` and an `id`", group.span);
        }
        Ok(())
    }

    /// `reorderdrop`'s action takes the dragged row's key and the key it
    /// lands before as strings, and a host lifts no row keyed otherwise.
    fn check_reorder_key(&self, key: &Expr, scope: &Scope) -> Result<(), LowerError> {
        match contract_types::infer(key, scope, &self.types.shapes) {
            Ok(ty) if !ty.is_string() && ty.is_complete() => err(
                "lower-reorder-key",
                format!("`reorderdrop` passes row keys as strings, so key this `for` by a string that identifies the item, not by a `{ty}`"),
                key.span(),
            ),
            _ => Ok(()),
        }
    }

    /// A grouped settings list's reorder rows: a row is an element in a
    /// section's card, keyed by the nearest `for` inside that card, and it
    /// reorders when it renders an active grip naming this list — either in
    /// place (not moved away by a constant `portal`) or delivered into a box
    /// inside the row by a `portal`. Grips under literal `inert=true` or
    /// `disabled=true` are inactive and ignored.
    fn check_grouped_reorder_keys(
        &self,
        attrs: &[Attr],
        children: &[Node],
        scope: &Scope,
    ) -> Result<(), LowerError> {
        fn literal_true(attrs: &[Attr], name: &str) -> bool {
            attrs
                .iter()
                .rev()
                .find(|a| a.name == name)
                .is_some_and(|a| matches!(a.value, Expr::Bool(true, _)))
        }
        fn inactive(attrs: &[Attr]) -> bool {
            literal_true(attrs, "inert") || literal_true(attrs, "disabled")
        }
        #[derive(Clone)]
        enum PortalTo {
            None,
            Const(String),
            Computed,
        }
        let portal_of = |attrs: &[Attr]| match attrs.iter().rev().find(|a| a.name == "portal") {
            None => PortalTo::None,
            Some(a) => match crate::routes::constant_text(&a.value) {
                Some(s) if s.is_empty() => PortalTo::None,
                Some(s) => PortalTo::Const(s),
                None => PortalTo::Computed,
            },
        };
        let id_of = |attrs: &[Attr]| -> Option<Option<String>> {
            let a = attrs.iter().rev().find(|a| a.name == "id")?;
            match crate::routes::constant_text(&a.value) {
                Some(s) if s.is_empty() => None,
                Some(s) => Some(Some(s)),
                None => Some(None),
            }
        };
        let may_match = |to: &PortalTo, dest: &Option<String>| match (to, dest) {
            (PortalTo::None, _) => false,
            (PortalTo::Const(t), Some(d)) => t == d,
            (PortalTo::Const(_), None) | (PortalTo::Computed, _) => true,
        };
        let blocks_portal_children = |tag: &str, attrs: &[Attr]| -> bool {
            let plain = crate::tags::tag(tag).is_some_and(|t| {
                let fixed = |p| {
                    t.fixed_props
                        .iter()
                        .find(|(id, _)| *id == p)
                        .map(|(_, v)| *v)
                };
                t.node_type == exact_kernel::NodeType::View
                    && exact_kernel::props::plain_box(fixed(exact_kernel::PropId::SemanticTag))
                    && fixed(exact_kernel::PropId::AccessibilityRole).is_none()
            });
            !plain
                || tag == "list"
                || tag == "svg"
                || attrs
                    .iter()
                    .rev()
                    .find(|a| a.name == "role")
                    .and_then(|a| crate::routes::constant_text(&a.value))
                    .as_deref()
                    == Some("tablist")
        };
        let can_receive = |tag: &str, attrs: &[Attr], blocked_parent: bool| -> bool {
            if blocked_parent || crate::tags::portal::popover(attrs) == Some(true) {
                return false;
            }
            let plain = crate::tags::tag(tag).is_some_and(|t| {
                let fixed = |p| {
                    t.fixed_props
                        .iter()
                        .find(|(id, _)| *id == p)
                        .map(|(_, v)| *v)
                };
                t.node_type == exact_kernel::NodeType::View
                    && exact_kernel::props::plain_box(fixed(exact_kernel::PropId::SemanticTag))
                    && fixed(exact_kernel::PropId::AccessibilityRole).is_none()
            });
            plain
                && !["role", "navigationKey"].into_iter().any(|k| {
                    attrs
                        .iter()
                        .rev()
                        .find(|a| a.name == k)
                        .and_then(|a| crate::routes::constant_text(&a.value))
                        .is_some_and(|s| !s.is_empty())
                })
        };
        if inactive(attrs) {
            return Ok(());
        }
        let name = |a: &Attr| crate::routes::constant_text(&a.value);
        let Some(id) = literal(attrs, "id")
            .map(name)
            .filter(|id| id.as_deref() != Some(""))
        else {
            return Ok(());
        };
        let matches_grip = |attrs: &[Attr]| {
            attrs
                .iter()
                .rev()
                .find(|a| a.name == "reorderFor")
                .is_some_and(|grip| match (name(grip), &id) {
                    (Some(grip), Some(id)) => grip == *id,
                    (Some(grip), None) => !grip.is_empty(),
                    (None, _) => true,
                })
        };
        #[derive(Clone)]
        enum Place<'a> {
            List,
            Section,
            Card(Option<(&'a Expr, Arc<Scope>)>),
        }
        let shapes = &self.types.shapes;
        let nodes = Node::walk_with(
            children,
            (Arc::new(scope.clone()), Place::List),
            |node, (scope, place)| {
                if let Node::Element { tag, attrs, .. } = node {
                    if inactive(attrs) {
                        return [None, None];
                    }
                    // `grouped::sections` wraps the rows in the section's column.
                    let next = match (place, tag.as_str()) {
                        (Place::List, "section") => Place::Section,
                        (Place::Section, "column") => Place::Card(None),
                        _ => return [None, None],
                    };
                    let [inner, _] = contract_types::view_frames(node, scope, shapes);
                    return [inner.map(|inner| (inner, next)), None];
                }
                contract_types::view_frames(node, scope, shapes).map(|inner| {
                    inner.map(|inner| {
                        let place = match (place, node) {
                            (Place::Card(_), Node::Each { key, .. }) => {
                                Place::Card(Some((key, inner.clone())))
                            }
                            _ => place.clone(),
                        };
                        (inner, place)
                    })
                })
            },
        );
        // Walk a subtree (either a row or a portal mover) for active grips and
        // receiving destinations that stay inside it. `root` is checked without
        // applying `portal` exclusion to itself; descendants moved away by a
        // constant `portal` or blocked by literal `inert=true`/`disabled=true`
        // stop the descent.
        let scan_subtree = |root: &Node, dests: &mut Vec<Option<String>>| -> bool {
            let mut found = false;
            let walk = Node::walk_with(
                std::slice::from_ref(root),
                (true, false),
                |node, &(is_root, blocked_parent)| {
                    let Node::Element { tag, attrs, .. } = node else {
                        return [Some((false, blocked_parent)), Some((false, blocked_parent))];
                    };
                    if inactive(attrs) {
                        return [None, None];
                    }
                    if !is_root && matches!(portal_of(attrs), PortalTo::Const(_)) {
                        return [None, None];
                    }
                    let next_blocked = (blocked_parent || blocks_portal_children(tag, attrs))
                        && tag != "foreignObject";
                    [Some((false, next_blocked)), None]
                },
            );
            for (node, (is_root, blocked_parent)) in walk {
                let Node::Element { tag, attrs, .. } = node else {
                    continue;
                };
                if inactive(attrs) || (!is_root && matches!(portal_of(attrs), PortalTo::Const(_))) {
                    continue;
                }
                if matches_grip(attrs) {
                    found = true;
                }
                if can_receive(tag, attrs, blocked_parent) {
                    if let Some(dest_id) = id_of(attrs) {
                        dests.push(dest_id);
                    }
                }
            }
            found
        };
        let mut rows: Vec<(&Expr, Arc<Scope>)> = Vec::new();
        let mut has_grip: Vec<bool> = Vec::new();
        let mut row_dests: Vec<(Option<String>, usize)> = Vec::new();
        for (row, (_, place)) in nodes {
            let (Node::Element { attrs, .. }, Place::Card(Some((key, scope)))) = (row, place)
            else {
                continue;
            };
            if inactive(attrs) {
                continue;
            }
            let row_idx = rows.len();
            rows.push((key, scope));
            let mut dests = Vec::new();
            let direct = scan_subtree(row, &mut dests);
            has_grip.push(direct);
            for d in dests {
                row_dests.push((d, row_idx));
            }
        }
        // Propagate grips moved by `portal` anywhere in the expanded view into
        // receiving boxes inside the list's rows (including chained portals).
        if !row_dests.is_empty() {
            struct Mover {
                to: PortalTo,
                has_grip: bool,
            }
            let mut movers: Vec<Mover> = Vec::new();
            let mut mid_dests: Vec<(Option<String>, usize)> = Vec::new();
            for node in Node::walk(&self.checked.expanded.root.view) {
                let Node::Element { attrs, .. } = node else {
                    continue;
                };
                let to = portal_of(attrs);
                if matches!(to, PortalTo::None) || inactive(attrs) {
                    continue;
                }
                let idx = movers.len();
                let mut dests = Vec::new();
                let grips = scan_subtree(node, &mut dests);
                movers.push(Mover {
                    to,
                    has_grip: grips,
                });
                for d in dests {
                    mid_dests.push((d, idx));
                }
            }
            let mut visited = vec![false; movers.len()];
            let mut queue: Vec<usize> = movers
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.has_grip.then_some(i))
                .collect();
            for &i in &queue {
                visited[i] = true;
            }
            let mut head = 0;
            while head < queue.len() {
                debug_assert!(head < movers.len());
                let m = queue[head];
                head += 1;
                let to = &movers[m].to;
                for (dest, row_idx) in &row_dests {
                    if may_match(to, dest) {
                        has_grip[*row_idx] = true;
                    }
                }
                for (dest, outer) in &mid_dests {
                    if !visited[*outer] && may_match(to, dest) {
                        visited[*outer] = true;
                        queue.push(*outer);
                    }
                }
            }
        }
        for ((key, scope), active) in rows.into_iter().zip(has_grip) {
            if active {
                self.check_reorder_key(key, &scope)?;
            }
        }
        Ok(())
    }

    /// `keep-mounted`'s keys are the `for`'s key type: a number never names
    /// a row keyed by a string (@ref LLP 1010 §6.11).
    fn check_kept_keys(
        &self,
        keep: &Attr,
        children: &[Node],
        scope: &Scope,
    ) -> Result<(), LowerError> {
        let Some(Node::Each {
            var,
            index,
            list,
            key,
            ..
        }) = children.iter().find(|n| matches!(n, Node::Each { .. }))
        else {
            return Ok(());
        };
        let shapes = &self.types.shapes;
        let kind = |t: &Ty| match t {
            Ty::String | Ty::Enum(_) => Some("string"),
            Ty::Number => Some("number"),
            Ty::Bool => Some("bool"),
            _ => None,
        };
        let kept = match contract_types::infer(&keep.value, scope, shapes) {
            Ok(Ty::List(item)) => match *item {
                Ty::Option(inner) => kind(&inner),
                item => kind(&item),
            },
            _ => None,
        };
        let item = match contract_types::infer(list, scope, shapes) {
            Ok(Ty::List(item)) => *item,
            _ => Ty::Unknown,
        };
        let mut inner = scope.clone();
        inner.push_each(var, index.as_deref(), item);
        let keyed = contract_types::infer(key, &inner, shapes)
            .ok()
            .and_then(|t| kind(&t));
        match (kept, keyed) {
            (Some(kept), Some(keyed)) if kept != keyed => err("lower-attr-type", format!("`keep-mounted` names rows by the `for`'s key, a {keyed}; these keys are {kept}s and would name no row"), keep.span),
            _ => Ok(()),
        }
    }

    /// Whether `value` is a number of points: a literal one at least
    /// `least` (`positive`: more than it), or a computed one; a string could
    /// be `auto` or a percentage.
    fn points(&self, value: &Expr, scope: &Scope, positive: bool) -> bool {
        match (numeric_literal(value), value) {
            (Some(n), _) => n.is_finite() && if positive { n > 0.0 } else { n >= 0.0 },
            (None, Expr::Ternary(_, yes, no, _)) => {
                self.points(yes, scope, positive) && self.points(no, scope, positive)
            }
            (None, Expr::Str(..) | Expr::Bool(..)) => false,
            (None, value) => matches!(
                contract_types::infer(value, scope, &self.types.shapes),
                Ok(Ty::Number) | Err(_)
            ),
        }
    }

    /// The rules that make a list's axis CSS's and keep its index's starts
    /// prefix sums (LLP 1070 H2, §8, as amended for #226): a row list is a
    /// flex row of a definite height, left to right, that neither wraps,
    /// reverses nor spreads its items; its `gap` is a number of points the
    /// index counts between items. A vertical list is a block, where CSS lays
    /// out no gap.
    fn collection_axis(
        &self,
        attrs: &[Attr],
        row: bool,
        span: Span,
        scope: &Scope,
    ) -> Result<(), LowerError> {
        if let Some(display) = literal(attrs, "display") {
            if !matches!(string(display), Some("block" | "flex")) {
                return err("lower-collection-flow", "a virtualized list's `display` is a literal `block` (it scrolls vertically) or `flex` (a row that scrolls horizontally)", display.span);
            }
        }
        if let Some(direction) = literal(attrs, "flex-direction") {
            if !row {
                return err("lower-collection-flow", "`flex-direction` needs `display=\"flex\"` on a virtualized list; CSS ignores it on a block, and the list would silently scroll vertically", direction.span);
            }
            if string(direction) != Some("row") {
                return err("lower-collection-flow", "a virtualized flex list is a `flex-direction: row`; a reversed row is an inverted list, and a column is `display: block`", direction.span);
            }
        }
        let [own, other] = if row {
            ["estimated-item-width", "estimated-item-height"]
        } else {
            ["estimated-item-height", "estimated-item-width"]
        };
        if let Some(estimate) = literal(attrs, other) {
            return err("lower-collection-estimate", format!("`{other}` estimates the other axis; this list scrolls {}, so its estimate is `{own}`", if row { "horizontally" } else { "vertically" }), estimate.span);
        }
        if let Some(restoration) = literal(attrs, "scroll-restoration") {
            if !matches!(string(restoration), Some("auto" | "manual")) {
                return err("lower-attr-value", "`scroll-restoration` is `auto` (a nested list keeps where its reader left it) or `manual` (the app does)", restoration.span);
            }
        }
        if let Some(start) = literal(attrs, "scroll-start") {
            if !matches!(string(start), Some("start" | "end")) {
                return err("lower-attr-value", "`scroll-start` is `start` (the default) or `end` (the list opens at its last row)", start.span);
            }
        }
        if let Some(reorder) = literal(attrs, "reorderdrop").filter(|_| row) {
            return err("lower-collection-reorder", "reordering is vertical; a virtualized row list refuses `reorderdrop` until a consumer needs it (LLP 1070 §4.7)", reorder.span);
        }
        for gap in attrs
            .iter()
            .filter(|a| matches!(a.name.as_str(), "gap" | "row-gap" | "column-gap"))
        {
            if !row && numeric_literal(&gap.value) != Some(0.0) {
                return err("lower-collection-flow", format!("`{}` on a vertical virtualized list: it is a block, where CSS lays out no gap; space rows with a `margin-bottom` on the row root", gap.name), gap.span);
            }
            if row && !self.points(&gap.value, scope, false) {
                return err("lower-collection-flow", format!("`{}` on a virtualized row list is a nonnegative number of points, a literal or a computed number, which the list counts between its items", gap.name), gap.span);
            }
        }
        if !row {
            for a in attrs {
                let base = attr_style_name(&a.name);
                if base == "justify-content" && !matches!(a.value, Expr::None(_)) {
                    return err(
                        "lower-collection-flow",
                        "`justify-content` on a vertical virtualized list: it is a block, where CSS ignores `justify-content`; use `align-content=\"end\"` to bottom-align a short vertical list",
                        a.span,
                    );
                }
                if base == "align-content"
                    && (a.name != "align-content" || !valid_align_content(&a.value, false))
                {
                    return err(
                        "lower-collection-flow",
                        "`align-content` on a vertical virtualized list accepts only `normal`, `start`, `flex-start`, `end` or `flex-end` (as a literal)",
                        a.span,
                    );
                }
            }
            return Ok(());
        }
        if !literal(attrs, "height").is_some_and(|a| self.points(&a.value, scope, true)) {
            return err("lower-collection-cross", "a virtualized row list needs a `height` in points, a literal or a computed number: an auto height would be its tallest mounted item, which changes as items mount", span);
        }
        for a in attrs {
            let base = attr_style_name(&a.name);
            let refusal = match base {
                "flex-wrap" if string(a) != Some("nowrap") => Some("a wrapping virtualized list is a grid, which is not windowed"),
                "justify-content" if !matches!(string(a), Some("flex-start" | "normal")) => Some("main-axis alignment would move the items' starts; space items with a margin on the row root"),
                "align-content" if !valid_align_content(&a.value, true) => Some("a single-line flex row ignores `align-content`; align items across the row with `align-items`"),
                "direction" if string(a) == Some("rtl") => Some("a right-to-left virtualized row list is not windowed yet; its `scrollLeft` counts from the right edge"),
                _ => None,
            };
            if let Some(reason) = refusal {
                return err(
                    "lower-collection-flow",
                    format!("`{}` on a virtualized row list: {reason}", a.name),
                    a.span,
                );
            }
        }
        Ok(())
    }

    /// Refuses a flow root of fixed content that could overlap the data rows;
    /// `check_collection` finds the roots.
    fn check_fixed_root(&self, tag: &str, attrs: &[Attr], span: Span) -> Result<(), LowerError> {
        if tag == "dialog" {
            return err("lower-collection-fixed-flow", "a fixed collection root must participate in normal flow; move the dialog outside the list", span);
        }
        let expanded = self.with_class_rows(attrs);
        if literal(&expanded, "display").and_then(string) == Some("contents") {
            return Ok(());
        }
        for a in &expanded {
            let allowed = match a.name.as_str() {
                "position" => matches!(string(a), Some("static" | "relative")),
                "margin"
                | "margin-top"
                | "margin-bottom"
                | "margin-left"
                | "margin-right"
                | "margin-inline"
                | "margin-inline-start"
                | "margin-inline-end" => match super::shorthands::sides(&a.name, &a.value)? {
                    Some(sides) => sides.iter().all(fixed_margin),
                    None => fixed_margin(&a.value),
                },
                "top" | "bottom" => fixed_offset(&a.value),
                "inset" => {
                    let sides = super::shorthands::sides(&a.name, &a.value)?;
                    [0, 2].into_iter().all(|i| {
                        let value = sides.as_ref().map_or(&a.value, |s| &s[i]);
                        fixed_offset(value)
                    })
                }
                _ => true,
            };
            if !allowed {
                return err("lower-collection-fixed-flow", format!("`{}` on a fixed collection root can overlap the data rows; use static or relative positioning without vertical offsets, nonnegative margin lengths (including percentages and font-relative units), or move it outside the list", a.name), a.span);
            }
        }
        Ok(())
    }

    // Component uses and slots have already expanded before lowering. Inspect
    // all arms, even currently inactive ones. A row may hold one virtualized
    // list, one level down, whose lifetime is the row's (LLP 1070 N1, N6); it
    // may not hold another, reorder, or scroll vertically without a literal
    // height, since a row's height is its content's and `flex` alone bounds
    // nothing there.
    fn check_nested(&self, nodes: &[Node], inner: bool) -> Result<(), LowerError> {
        for node in nodes {
            match node {
                Node::Element {
                    attrs,
                    children,
                    span,
                    ..
                } => {
                    // `virtualized` is a prop, which no `style` may hold.
                    let opt = attrs.iter().find(|a| a.name == "virtualized");
                    if let Some(opt) = opt.filter(|a| matches!(a.value, Expr::Bool(true, _))) {
                        if inner {
                            return err("lower-collection-depth", "virtualized lists nest one level deep: this list is inside a virtualized list that is itself in a virtualized list's row", opt.span);
                        }
                        if let Some(reorder) = attrs.iter().find(|a| a.name == "reorderdrop") {
                            return err("lower-collection-reorder", "reordering is not built for a virtualized list in another's row (LLP 1070 §4.7)", reorder.span);
                        }
                        let bounded = attrs.iter().any(|a| {
                            matches!(a.name.as_str(), "height" | "max-height")
                                && numeric_literal(&a.value).is_some_and(|n| n > 0.0)
                        });
                        if !row_list(attrs) && !bounded {
                            return err("lower-collection-unbounded", "a virtualized list in a virtualized list's row needs a literal `height` or `max-height`: the row's height is its content's, so `flex` bounds nothing there", *span);
                        }
                        self.check_nested(children, true)?;
                        continue;
                    }
                    self.check_nested(children, inner)?;
                }
                node => {
                    for list in node.child_lists() {
                        self.check_nested(list, inner)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Main-axis padding on a virtualized list (@ref LLP 1010 §6.9): CSS's
    /// room before the first row and after the last, inside the scroll
    /// content. It takes what padding takes elsewhere (a number,
    /// `env(safe-area-inset-*)`, `calc(env(…) ± px)`), computed too: each
    /// host reports the padding it laid out with the list's offset.
    /// A percentage is refused: Apple's hosts place rows from the authored
    /// padding, which has no containing block to resolve one against.
    /// `scroll-padding` along the axis takes the same forms: the inset a
    /// `scrollIntoView` aligns within, which the runner reads from the
    /// list's style when the request is made.
    fn collection_inset(&self, attrs: &[Attr], row: bool, scope: &Scope) -> Result<(), LowerError> {
        let (ends, sides) = if row {
            (["left", "right"], [3, 1])
        } else {
            (["top", "bottom"], [0, 2])
        };
        // A row's inline start and end are on its axis in either direction.
        let main_axis = |name: &str| {
            row && matches!(
                name,
                "padding-inline" | "padding-inline-start" | "padding-inline-end"
            ) || ["padding", "scroll-padding"].into_iter().any(|family| {
                name == family || ends.iter().any(|end| name == format!("{family}-{end}"))
            })
        };
        for a in attrs {
            // A logical side's `@media` row is laid out as its property is.
            // A physical one's is not checked, so a program that built
            // without a logical side still builds.
            let name = match contract_syntax::media::media_of(&a.name) {
                Some((_, row)) if crate::logical_sides::pair(row).is_some() => row,
                Some(_) => continue,
                None => a.name.as_str(),
            };
            if !main_axis(name) {
                continue;
            }
            let main = match super::shorthands::sides(name, &a.value)? {
                Some(values) if name == "padding-inline" => values,
                Some(four) if name == "padding" || name == "scroll-padding" => {
                    sides.map(|i| four[i].clone()).to_vec()
                }
                _ => vec![a.value.clone()],
            };
            for value in &main {
                self.inset_value(a, value, scope)?;
            }
        }
        Ok(())
    }
    fn inset_value(&self, a: &Attr, value: &Expr, scope: &Scope) -> Result<(), LowerError> {
        match value {
            Expr::Str(s, _) if s.contains('%') => err("lower-collection-flow", format!("`{}` on a virtualized list is a length: a percentage resolves against the containing block's width, which the list's windowing does not follow; write points or `env(safe-area-inset-*)`", a.name), a.span),
            Expr::Str(..) | Expr::Number(..) => Ok(()),
            Expr::Ternary(_, yes, no, _) => {
                self.inset_value(a, yes, scope)?;
                self.inset_value(a, no, scope)
            }
            _ => match contract_types::infer(value, scope, &self.types.shapes) {
                Ok(Ty::Number) => Ok(()),
                // The value's own binding names a type error.
                Err(_) => Ok(()),
                Ok(_) => err("lower-collection-flow", format!("a computed `{}` on a virtualized list is a number (points): a computed string could be a percentage, which the list's windowing does not follow; choose between literal lengths instead", a.name), a.span),
            },
        }
    }

    fn collection_flow(
        &self,
        attrs: &[Attr],
        inline_count: usize,
        row: Option<bool>,
        row_names: [Option<&str>; 2],
    ) -> Result<(), LowerError> {
        let container = row.is_some();
        let horizontal = row == Some(true);
        let (inline, class) = attrs.split_at(inline_count);
        let mut sides = StyleMask::EMPTY;
        // Walk from highest precedence, as node lowering writes class rows
        // before inline rows. Each shorthand claims only its winning sides.
        for a in inline.iter().rev().chain(class.iter().rev()) {
            if !matches!(
                a.name.as_str(),
                "margin" | "margin-top" | "margin-right" | "margin-bottom" | "margin-left"
            ) && crate::logical_sides::pair(&a.name)
                != Some(exact_kernel::style::sides::Pair::Margin)
            {
                continue;
            }
            for (id, value) in super::shorthands::style_values(&a.name, &a.value)? {
                if sides.has(id) {
                    continue;
                }
                sides.set(id);
                if matches!(a.name.as_str(), "margin-right" | "margin-left")
                    || crate::logical_sides::pair(&a.name).is_some()
                {
                    continue;
                }
                let val_span = value.span();
                let authored = self.margin_values.get(&a.span).filter(|(span, _)| {
                    span.source_id == val_span.source_id
                        && span.line <= val_span.line
                        && (span.line < val_span.line
                            || (span.col <= val_span.col && val_span.end_col <= span.end_col))
                });
                let written = authored.map(|(_, text)| text.as_ref());
                if let Err(why) = self.window_margin_value(&value, written, row_names) {
                    let (root, uniform) = if container {
                        ("virtualized list", "")
                    } else {
                        ("windowed row root", ", the same for every row")
                    };
                    return err(
                        "lower-collection-flow",
                        format!(
                            "a {root}'s `{}` must be one fixed nonnegative length{uniform}. {why}.",
                            a.name
                        ),
                        authored.map_or(val_span, |(span, _)| *span),
                    );
                }
            }
        }
        for a in attrs {
            let allowed = match a.name.as_str() {
                "position" => {
                    matches!(&a.value, Expr::Str(s, _) if s == "relative" || s == "static")
                }
                "display" if container => true, // `collection_axis`
                "flex-direction" | "flex-wrap" | "justify-content" | "direction" if horizontal => {
                    true // `collection_axis`
                }
                "display" => !matches!(&a.value, Expr::Str(s, _) if s == "contents"),
                "overflow" if container => {
                    matches!(&a.value, Expr::Str(s, _) if s == "scroll" || s == "auto")
                }
                // The main axis scrolls; the cross axis is `hidden`, as a
                // vertical list's `overflow-x` has always been.
                "overflow-y" | "overflow-x" if container => {
                    let main = if horizontal {
                        "overflow-x"
                    } else {
                        "overflow-y"
                    };
                    matches!(&a.value, Expr::Str(s, _) if if a.name == main { s == "scroll" || s == "auto" } else { s == "hidden" })
                }
                "gap" | "row-gap" | "column-gap" if container => true, // `collection_axis`
                "flex-direction" | "flex-wrap" | "grid-template-rows" | "grid-template-columns"
                    if container =>
                {
                    false
                }
                _ => true,
            };
            if !allowed
                && a.name == "position"
                && matches!(&a.value, Expr::Str(s, _) if s == "sticky")
            {
                // @ref LLP 1083 D5 — each row is laid out in a wrapper of its own.
                return err("lower-collection-flow", "a windowed row's root would stick only inside its own row: make a section one row, and its header `position: sticky` inside it", a.span);
            }
            if !allowed {
                return err("lower-collection-flow", format!("`{}` is not supported on this virtual collection flow root; absolute/overlapping rows and alternate container layouts are not windowed", a.name), a.span);
            }
        }
        Ok(())
    }
}

/// Whether `attrs` make a `list` virtualized; `check_collection` refuses any
/// value but a literal boolean.
fn virtualized(tag: &str, attrs: &[Attr]) -> bool {
    tag == "list"
        && attrs
            .iter()
            .any(|a| a.name == "virtualized" && matches!(a.value, Expr::Bool(true, _)))
}

/// A keyed `scrollIntoView(listId, key, …)` (LLP 1070.000 §1) with a literal
/// `listId` that no `list virtualized=true` in the expanded view can carry,
/// where the runner looks for it, is refused here: the runner would refuse it
/// into the journal every time it ran. Without a row the runner looks outside
/// every virtualized list's rows; with one, directly in an outer list's row.
/// Where a node is not expanded, any id may name a list, and the runner checks.
pub(crate) fn check_into_view_list(view: &[Node], args: &[Expr]) -> Result<(), LowerError> {
    let mut positional = args.iter().filter(|a| !matches!(a, Expr::NamedArg(..)));
    let (Some(Expr::Str(id, at)), Some(_)) = (positional.next(), positional.next()) else {
        return Ok(());
    };
    // Whether the runner looks in an outer list's row: `row=none` is no row,
    // and a computed `row=` may or may not be one.
    let row = match args.iter().find_map(|a| match a {
        Expr::NamedArg(name, value, _) if name == "row" => Some(value.as_ref()),
        _ => None,
    }) {
        None | Some(Expr::None(_)) => Some(false),
        Some(Expr::Number(..) | Expr::Str(..) | Expr::Template(..) | Expr::Bool(..)) => Some(true),
        Some(_) => None,
    };
    // The depth of each virtualized list that could carry the id: how many
    // virtualized lists' rows hold it. And the first other element that does.
    let mut lists = Vec::new();
    let mut other = None;
    for (node, depth) in Node::walk_with(view, 0u32, |node, &depth| {
        let inner = match node {
            Node::Element { tag, attrs, .. } if virtualized(tag, attrs) => depth + 1,
            _ => depth,
        };
        [Some(inner), Some(inner)]
    }) {
        let (tag, attrs) = match node {
            Node::Element { tag, attrs, .. } => (tag, attrs),
            Node::Use { .. } | Node::Children { .. } => return Ok(()),
            _ => continue,
        };
        let Some(own) = attrs.iter().rev().find(|a| a.name == "id") else {
            continue;
        };
        if virtualized(tag, attrs) && crate::stmts::could_name(&own.value, id) {
            if row.map_or(depth <= 1, |row| depth == u32::from(row)) {
                return Ok(());
            }
            lists.push(depth);
        } else if matches!(&own.value, Expr::Str(s, _) if s == id) {
            other.get_or_insert(tag);
        }
    }
    let message = match (lists.first(), other) {
        (Some(0), _) => format!("`row=` names a row of the list that holds this one, and the virtualized list `id={id:?}` is in no virtualized list's rows: remove `row=`"),
        (Some(_), _) if row == Some(false) => format!("the virtualized list `id={id:?}` is in another virtualized list's rows: name the row that holds it, `scrollIntoView({id:?}, key, row=outerKey)`"),
        (_, Some(tag)) => format!("`scrollIntoView({id:?}, key)` reveals a virtualized list's row by its key, and `id={id:?}` is a `{tag}`{}: give the row's element an `id` and reveal it with `scrollIntoView(rowId)`, or make the scroller a `list virtualized=true` with one keyed `for`", if tag == "list" { " without `virtualized=true`" } else { "" }),
        _ => format!("`scrollIntoView({id:?}, key)` names no virtualized list: nothing in the view is a `list virtualized=true` with `id={id:?}`"),
    };
    err("type-scroll-into-view", message, *at)
}
