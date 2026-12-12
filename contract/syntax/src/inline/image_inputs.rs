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
    let mut stack = vec![body];
    while let Some(stmts) = stack.pop() {
        for stmt in stmts {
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
                    if !otherwise.is_empty() {
                        stack.push(otherwise.as_mut_slice());
                    }
                    if !then.is_empty() {
                        stack.push(then.as_mut_slice());
                    }
                }
                Stmt::Call { body, .. } => {
                    if !body.is_empty() {
                        stack.push(body.as_mut_slice());
                    }
                }
                _ => {}
            }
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

    const APP: &str = "fn twice(x: number): number = x * 2\n\
        routes nav\n  home \"/\"\n\n\
        component App\n  state n = 0\n  derive wide = twice(n)\n\
        \x20 resource feed = fetchFeed(\"a\") as shape Feed\n\
        \x20 action go\n    send saved = save(n)\n\
        \x20 view\n    text \"a\" height=wide width=\"var(--w)\"\n\
        \x20   Badge(stem=\"ink\")\n    image \"assets/plain.svg\" id=\"logo\"\n\n\
        component Badge\n  props\n    stem: string\n  view\n    image `assets/${stem}.svg`\n";

    fn style(name: &str) -> bool {
        matches!(name, "height" | "width" | "id")
    }

    fn images(file: &File) -> Vec<Expr> {
        let view = super::super::inline(file).unwrap();
        Node::walk(&view)
            .filter_map(|node| match node {
                Node::Element {
                    tag, positional, ..
                } if tag == "image" => positional.first().cloned(),
                _ => None,
            })
            .collect()
    }

    fn edit_view(file: &mut File, mut f: impl FnMut(&mut Node)) {
        fn walk(nodes: &mut [Node], f: &mut impl FnMut(&mut Node)) {
            for node in nodes {
                f(node);
                if let Node::Element { children, .. } | Node::Use { children, .. } = node {
                    walk(children, f);
                }
            }
        }
        for c in &mut file.components {
            walk(&mut c.view, &mut f);
        }
    }

    // A design rewrite keeps the value's span.
    fn set_attr(file: &mut File, name: &str, value: &str) {
        edit_view(file, |node| {
            if let Node::Element { attrs, .. } | Node::Use { args: attrs, .. } = node {
                for a in attrs.iter_mut().filter(|a| a.name == name) {
                    a.value = Expr::Str(value.into(), a.value.span());
                }
            }
        });
    }

    fn str(s: &str) -> Expr {
        Expr::Str(s.into(), Default::default())
    }

    // Reuse is allowed only where the expansions' image paths agree.
    fn reused(raw: &File, compiled: &File) -> bool {
        let same = same_image_inputs(raw, compiled, style);
        if same {
            assert_eq!(images(raw), images(compiled));
        }
        same
    }

    #[test]
    fn inert_differences_keep_the_checked_image_paths() {
        let raw = crate::parse(APP).unwrap();
        assert!(reused(&raw, &raw.clone()));
        let mut compiled = raw.clone();
        set_attr(&mut compiled, "width", "3px");
        compiled.components[0].resources[0].args = vec![str("b")];
        let Stmt::Send { args, .. } = &mut compiled.components[0].actions[0].body[0] else {
            panic!("expected the send");
        };
        *args = vec![str("payload")];
        assert!(reused(&raw, &compiled));
    }

    #[test]
    fn each_expansion_input_that_differs_forces_a_fresh_expansion() {
        let raw = crate::parse(APP).unwrap();
        let changed = |what: &str, raw: &File, f: &dyn Fn(&mut File)| {
            let mut compiled = raw.clone();
            f(&mut compiled);
            assert_ne!(&compiled, raw, "{what}");
            assert!(!reused(raw, &compiled), "{what}");
        };
        changed("routes", &raw, &|f| f.routes = None);
        changed("a function", &raw, &|f| f.fns[0].body = str("x"));
        changed("the components", &raw, &|f| drop(f.components.pop()));
        changed("a prop", &raw, &|f| set_attr(f, "stem", "other"));
        changed("an image path", &raw, &|f| {
            edit_view(f, |node| {
                if let Node::Element { positional, .. } = node {
                    if let Some(Expr::Str(path, _)) = positional.first_mut() {
                        if path == "assets/plain.svg" {
                            *path = "assets/other.svg".into();
                        }
                    }
                }
            })
        });
        changed("a derive read", &raw, &|f| set_attr(f, "height", "24px"));
        changed("an attribute the inliner places by", &raw, &|f| {
            set_attr(f, "id", "mark")
        });
        changed("a derive", &raw, &|f| {
            f.components[0].derives[0].expr = str("x")
        });
        let mut device = raw.clone();
        device.components[0].resources[0].source = "exactViewport".into();
        changed("a device fact's arguments", &device, &|f| {
            f.components[0].resources[0].args = vec![str("b")]
        });
        // A record constructor the source had and the compiler did not.
        let mut with_record = raw.clone();
        with_record.shapes.push(crate::ast::ShapeDecl {
            name: "Badge".into(),
            fields: Vec::new(),
            span: Default::default(),
        });
        assert!(!same_image_inputs(&with_record, &raw, style));
    }
}
