//! Compare the loader's two inputs before reusing image paths from a successful expansion.

use super::derives::read_outside_derives;
use crate::ast::{Component, Expr, File, Node, Stmt};
use crate::Rewrite;

/// Whether the graph walk's and compiler's inputs can expand to the same image paths.
/// Only reuse paths from a successful type check, before pruning.
pub fn same_image_inputs(raw: &File, compiled: &File, style_attr: fn(&str) -> bool) -> bool {
    if raw.routes != compiled.routes
        || raw.fns != compiled.fns
        || raw.components.len() != compiled.components.len()
    {
        return false;
    }
    let raw_records = super::record_constructors(raw);
    let compiled_records = super::record_constructors(compiled);
    if !raw_records.is_subset(&compiled_records) {
        return false;
    }
    let added_records: Vec<_> = compiled_records.difference(&raw_records).collect();
    raw.components
        .iter()
        .zip(&compiled.components)
        .all(|(a, b)| {
            if a == b && added_records.is_empty() {
                return true;
            }
            let raw_reads = read_outside_derives(a);
            // A record constructor takes precedence over the inliner's substitution
            // of call heads. Ignore new records only if the authored code never
            // reads their names.
            if added_records
                .iter()
                .any(|name| raw_reads.contains(name.as_str()))
                || a.derives
                    .iter()
                    .flat_map(|d| d.expr.walk())
                    .any(|e| matches!(e, Expr::Call(name, ..) if added_records.contains(&name)))
            {
                return false;
            }
            if a == b {
                return true;
            }
            let compiled_reads = read_outside_derives(b);
            let same_reads = a.derives.iter().all(|d| {
                raw_reads.contains(d.name.as_str()) == compiled_reads.contains(d.name.as_str())
            });
            same_reads
                && without_inert_inputs(a.clone(), style_attr)
                    == without_inert_inputs(b.clone(), style_attr)
        })
}

fn without_inert_inputs(mut c: Component, style_attr: fn(&str) -> bool) -> Component {
    c.view = drop_style_values(c.view, style_attr);
    for resource in &mut c.resources {
        // Arguments can distinguish a device fact from an owned request.
        if !super::DEVICE_FACTS.contains(&resource.source.as_str()) {
            resource.args.clear();
        }
    }
    for action in &mut c.actions {
        drop_send_payloads(&mut action.body);
    }
    c
}

fn drop_style_values(nodes: Vec<Node>, style_attr: fn(&str) -> bool) -> Vec<Node> {
    Node::rewrite_tree(nodes, |mut node| {
        if let Node::Element { attrs, .. } = &mut node {
            // These attributes decide places and ownership in the inliner.
            for a in attrs.iter_mut().filter(|a| {
                style_attr(&a.name)
                    && !matches!(
                        a.name.as_str(),
                        "id" | "role" | "virtualized" | "navigationKey" | "navigationBack"
                    )
            }) {
                a.value = Expr::None(a.value.span());
            }
        }
        Rewrite::Keep(node)
    })
}

fn drop_send_payloads(body: &mut [Stmt]) {
    for stmt in body {
        match stmt {
            Stmt::Send { args, .. } => args.clear(),
            Stmt::If {
                then, otherwise, ..
            }
            | Stmt::Match {
                some: (_, then),
                none: otherwise,
                ..
            } => {
                drop_send_payloads(then);
                drop_send_payloads(otherwise);
            }
            Stmt::Call { body, .. } => drop_send_payloads(body),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_constructor_can_take_over_a_call_that_inlined_to_an_image_path() {
        let raw = crate::parse(
            "component App\n  view\n    Icon(asset=\"assets/icon.svg\")\n\
             component Icon\n  props\n    asset: action\n  view\n    image asset()\n",
        )
        .unwrap();
        let mut compiled = raw.clone();
        compiled.shapes.push(crate::ast::ShapeDecl {
            name: "asset".into(),
            fields: Vec::new(),
            span: Default::default(),
        });
        let image = |file| match super::super::inline(file).unwrap().remove(0) {
            Node::Element { mut positional, .. } => positional.remove(0),
            _ => panic!("expected the inlined image"),
        };
        assert!(matches!(image(&raw), Expr::Str(path, _) if path == "assets/icon.svg"));
        assert!(matches!(image(&compiled), Expr::Call(name, ..) if name == "asset"));
        assert!(!same_image_inputs(&raw, &compiled, |_| false));
    }
}
