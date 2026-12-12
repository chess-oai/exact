//! `contract lean --components`: the file *before* component expansion, as
//! a `Contract.Components.CProgram` (`semantics/Contract/Components.lean`):
//! every component with its props, injects, `provide` section, `slot`,
//! states, derives, resources and actions, and a view whose uses are still uses.
//! Its meaning is `semantics/Contract/CompSem.lean`; `Contract.Expand` mirrors
//! the expander that turns it into what [`super::lean`] emits.
//!
//! The root's own declarations carry the expanded root's checked types
//! (its first entries); a child's carry the types the checker gave the
//! child standalone (`Types::components`, file order).

use super::{declared_views_beside, list, load, read, string, strings_beside, ty, Emitter};
use crate::CompileError;
use contract_syntax::{Component, File, Node, TypeExpr};
use contract_types::{Checked, ComponentTypes};
use std::fmt::Write as _;
use std::path::Path;

/// Compile one source text and emit `def <name> : Contract.Components.CProgram`.
pub fn lean_components(src: &str, name: &str) -> Result<String, CompileError> {
    crate::compile(src)?;
    let mut file = contract_syntax::parse(src)?;
    crate::params(&mut file)?;
    emit_file(&file, name, None, Default::default())
}

/// [`lean_components`] for a file, resolving its `use`s.
pub fn lean_components_path(path: &Path, name: &str) -> Result<String, CompileError> {
    let src = read(path)?;
    crate::compile_path_source(path, &src)?;
    emit_file(
        &load(path, &src)?,
        name,
        strings_beside(path)?,
        declared_views_beside(path)?,
    )
}

fn emit_file(
    file: &File,
    name: &str,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    declared_views: std::collections::BTreeMap<String, contract_lower::DeclaredView>,
) -> Result<String, CompileError> {
    let checked = contract_types::check_all(file, false, contract_lower::tags::style, strings)
        .map_err(|mut all| CompileError::from(all.swap_remove(0)))?;
    let e = Emitter {
        out: String::new(),
        checked: &checked,
        root: checked.expanded.root.clone(),
        format_used: Default::default(),
        records: Default::default(),
        declared_views,
    };
    e.components(name)
}

/// The next node number.
fn next(ids: &mut usize) -> usize {
    let i = *ids;
    *ids += 1;
    i
}

/// Whether a prop is an `action` prop.
fn is_action(t: &Option<TypeExpr>) -> bool {
    matches!(t, Some(TypeExpr::Named(n, _)) if n == "action")
}

impl Emitter<'_> {
    /// `Program.moduleEffects`: sorted sends from imported modules that answer nothing.
    pub(super) fn module_effects_list(&self) -> Option<String> {
        let mut effects: Vec<&str> = self
            .checked
            .types
            .shapes
            .effects
            .iter()
            .map(String::as_str)
            .collect();
        if effects.is_empty() {
            return None;
        }
        effects.sort_unstable();
        Some(format!(
            "[{}]",
            effects
                .into_iter()
                .map(string)
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    pub(super) fn components(&self, name: &str) -> Result<String, CompileError> {
        let checked: &Checked = self.checked;
        let file = checked.file;
        let mut o = String::new();
        let _ = writeln!(o, "  fns := {},", self.fns_list()?);
        let records: Vec<String> = file
            .shapes
            .iter()
            .filter(|s| !file.fns.iter().any(|f| f.name == s.name))
            .map(|s| string(&s.name))
            .collect();
        let _ = writeln!(o, "  records := [{}],", records.join(", "));
        let _ = writeln!(o, "  root := {},", self.component(&file.components[0], 0)?);
        let mut children = Vec::new();
        for (k, c) in file.components.iter().enumerate().skip(1) {
            children.push(self.component(c, k)?);
        }
        let _ = writeln!(o, "  components := [{}],", children.join(",\n    "));
        let _ = writeln!(o, "  routes := {},", self.routes_list());
        let _ = writeln!(o, "  router := {},", self.router());
        let _ = writeln!(o, "  strings := {},", self.strings_list());
        let _ = writeln!(o, "  locale := {},", self.locale());
        if let Some(effects) = self.module_effects_list() {
            let _ = writeln!(o, "  moduleEffects := {effects},");
        }
        let _ = writeln!(o, "  format := {}", self.format());
        o.push_str("}\n");
        let head = format!(
            "def {name} : Contract.Components.CProgram := {{\n  shapes := {},\n",
            self.shapes_list(&o)
        );
        Ok(head + &o)
    }

    /// Component `k` of the file (0 the root).
    fn component(&self, c: &Component, k: usize) -> Result<String, CompileError> {
        let types = &self.checked.types;
        let ct: &ComponentTypes = &types.components[k];
        // The root's slots in the expanded root follow the router's.
        let offset = if k == 0 && self.checked.file.routes.is_some() {
            1
        } else {
            0
        };
        let prop = |p: &contract_syntax::Param| {
            let t =
                p.ty.as_ref()
                    .and_then(|t| types.shapes.resolve(t).ok())
                    .map_or(".unknown".into(), |t| ty(&t));
            format!(
                "{{ name := {}, ty := {t}, declared := {}, action := {} }}",
                string(&p.name),
                p.ty.is_some(),
                is_action(&p.ty)
            )
        };
        let props: Vec<String> = c.props.iter().map(prop).collect();
        let injects: Vec<String> = c.injects.iter().map(prop).collect();
        let provider = |b: &contract_syntax::Binding| -> Result<String, CompileError> {
            Ok(format!(
                "{{ name := {}, expr := {}, span := .some {{ sourceId := {}, line := {}, col := {}, endCol := {} }} }}",
                string(&b.name),
                self.expr(&b.expr)?,
                b.span.source_id,
                b.span.line,
                b.span.col,
                b.span.end_col,
            ))
        };
        let mut provides = Vec::new();
        for b in &c.provides {
            provides.push(provider(b)?);
        }
        let mut exposes = Vec::new();
        for b in &c.exposes {
            exposes.push(provider(b)?);
        }
        let mut states = Vec::new();
        for (i, s) in c.states.iter().enumerate() {
            states.push(format!(
                "{{ name := {}, ty := {}, init := {}{} }}",
                string(&s.name),
                ct.slots.get(offset + i).map_or(".unknown".into(), ty),
                self.expr(&s.expr)?,
                if c.persists(&s.name) {
                    ", persist := true"
                } else {
                    ""
                }
            ));
        }
        // The root's view holds the `notfound` screen the compiler writes
        // (LLP 1116.009 D2), as the expanded root does.
        let file = self.checked.file;
        let screen = (k == 0 && contract_syntax::implicit_notfound(file))
            .then(|| contract_syntax::implicit_notfound_view(file.routes.as_ref()?, &c.view))
            .flatten();
        let mut ids = 0usize;
        let view = self.cnodes(screen.as_deref().unwrap_or(&c.view), &mut ids)?;
        let resources = self.resources_list(c, ct, &[])?;
        let mutations = self.mutations_list(c, ct, &[], &[])?;
        let tasks = self.tasks_list(c, &[], &[], &[])?;
        Ok(format!(
            "{{\n      name := {}, props := [{}], injects := [{}], provides := [{}], slot := {}, exposes := [{}],\n      \
             states := [{}],\n      derives := {},\n      resources := {},\n      mutations := {},\n      \
             actions := {},\n      tasks := {},\n      view := {} }}",
            string(&c.name),
            props.join(", "),
            injects.join(", "),
            provides.join(", "),
            c.slot,
            exposes.join(", "),
            states.join(",\n        "),
            self.derives_list(c, ct)?,
            resources,
            mutations,
            self.actions_list(&c.actions, ct)?,
            tasks,
            view
        ))
    }

    /// A view as written, each region, use and `children` node numbered in
    /// preorder within its component.
    fn cnodes(&self, nodes: &[Node], ids: &mut usize) -> Result<String, CompileError> {
        let mut parts = Vec::new();
        for n in nodes {
            parts.push(self.cnode(n, ids)?);
        }
        Ok(format!("[{}]", parts.join(", ")))
    }

    fn cnode(&self, n: &Node, ids: &mut usize) -> Result<String, CompileError> {
        Ok(match n {
            Node::Element {
                tag,
                positional,
                attrs,
                children,
                ..
            } => {
                let (props, handlers) = self.attrs(tag, attrs)?;
                format!(
                    "(.element {} {} [{}] [{}] {})",
                    string(tag),
                    list(positional, |x| self.expr(x))?,
                    props.join(", "),
                    handlers.join(", "),
                    self.cnodes(children, ids)?
                )
            }
            Node::When {
                cond,
                then,
                otherwise,
                ..
            } => {
                let i = next(ids);
                format!(
                    "(.when {i} {} {} {})",
                    self.expr(cond)?,
                    self.cnodes(then, ids)?,
                    self.cnodes(otherwise, ids)?
                )
            }
            Node::Each {
                var,
                index,
                list: items,
                key,
                body,
                ..
            } => {
                let i = next(ids);
                format!(
                    "(.each {i} {} {} {} {} {})",
                    string(var),
                    match index {
                        Some(x) => format!("(.some {})", string(x)),
                        None => ".none".into(),
                    },
                    self.expr(items)?,
                    self.expr(key)?,
                    self.cnodes(body, ids)?
                )
            }
            Node::Match {
                subject,
                some,
                none,
                ..
            } => {
                let i = next(ids);
                format!(
                    "(.matchN {i} {} {} {} {})",
                    self.expr(subject)?,
                    string(&some.0),
                    self.cnodes(&some.1, ids)?,
                    self.cnodes(none, ids)?
                )
            }
            Node::Use {
                name,
                args,
                children,
                ..
            } => {
                let i = next(ids);
                let mut a = Vec::new();
                for arg in args {
                    a.push(format!(
                        "({}, {})",
                        string(&arg.name),
                        self.expr(&arg.value)?
                    ));
                }
                format!(
                    "(.use {i} {} [{}] {})",
                    string(name),
                    a.join(", "),
                    self.cnodes(children, ids)?
                )
            }
            Node::Children { .. } => format!("(.children {})", next(ids)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    /// Beside an app `fn hit`, a child's `hit(ms)` calls the child's `action hit`
    /// unless a binder named `hit` shadows it, through either entry point.
    /// `Contract.Expand` resolves a child's computed delay by the same rule
    /// (`semantics/Apps/Proofs/ComputedDelay.lean`).
    #[test]
    fn a_child_action_shadows_a_fn_of_its_name_unless_a_binder_does() {
        let src = |delay: &str| {
            format!(
                "\
fn hit(x: number): number = x * 2
component App
  view
    Child(ms=25)
component Child
  props
    ms: number
  state n = 0
  action hit
    n = n + 1
  task t when n >= 0
    after({delay}, hit)
  view
    text `${{n}}`
"
            )
        };
        let free = src("hit(ms)");
        for refused in [
            crate::lean::lean(&free, "free"),
            lean_components(&free, "free"),
        ] {
            let err = refused.expect_err("`hit(ms)` calls the child's action");
            assert_eq!(err.id, "type-task-delay", "{err:?}");
        }
        let bound = src("match some(1) { case some(hit) => hit(ms), case none => 0 }");
        let flat = crate::lean::lean(&bound, "bound").expect("flat");
        assert!(
            flat.contains(r#"(.call "hit" [(.num 0x4039000000000000)])"#),
            "{flat}"
        );
        assert!(flat.contains("computedDelay := true"), "{flat}");
        let components = lean_components(&bound, "bound").expect("components");
        assert!(
            components.contains(r#"(.call "hit" [(.var "ms")])"#),
            "{components}"
        );
        assert!(components.contains("computedDelay := true"), "{components}");
        let plan = crate::compile(&bound).expect("compile");
        let runner = exact_runner::Runner::boot(
            plan,
            (),
            exact_kernel::Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .expect("boot");
        assert_eq!(runner.timer_due_ms(), Some(50.0));
    }

    /// Strings tables in `en` and `de`, each holding `rows`.
    fn strings(rows: &[(&str, &str)]) -> Arc<contract_types::strings::Strings> {
        let table: BTreeMap<String, String> = rows
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let tables = ["en", "de"].map(|l| (l.to_string(), table.clone())).into();
        Arc::new(contract_types::strings::Strings {
            base: "en".into(),
            tables,
        })
    }

    /// A placeholder's value is a one-part template through either entry
    /// point, so an app's `fn toString` or a child's `action toString` does
    /// not print it.
    #[test]
    fn a_placeholder_is_not_a_call_a_declaration_can_take() {
        let file = contract_syntax::parse(
            "\
fn toString(x: number): string = \"fn\"
component App
  state n = 3
  view
    text t(\"greeting\", name=n)
    Child(ms=25)
component Child
  props
    ms: number
  state m = 0
  action toString
    m = 1
  view
    text t(\"greeting\", name=ms)
",
        )
        .expect("parse");
        let strings = strings(&[("greeting", "Hello, {$name}!")]);
        let flat = super::super::emit_file(
            &file,
            "flat",
            Some(strings.clone()),
            Default::default(),
            true,
        )
        .expect("flat");
        let components =
            emit_file(&file, "components", Some(strings), Default::default()).expect("components");
        for (emitted, placeholders) in [
            (&flat, [r#"(.var "n")"#, r#"(.num 0x4039000000000000)"#]),
            (&components, [r#"(.var "n")"#, r#"(.var "ms")"#]),
        ] {
            for value in placeholders {
                assert!(
                    emitted.contains(&format!(r#"(.str "name"), (.template [{value}])])"#)),
                    "{emitted}"
                );
            }
            assert!(!emitted.contains(r#"(.call "toString""#), "{emitted}");
        }
    }

    /// A child's `t(…)` and `formatNumber(…)` read the app's locale and format
    /// slots, which `Contract.Expand` must admit in a child's delay.
    #[test]
    fn a_child_reads_the_locale_and_format_slots() {
        let file = contract_syntax::parse(
            "\
component App
  view
    Child()
component Child
  derive a = t(\"title\").length
  derive b = formatNumber(1000, \"decimal\").length
  view
    text `${a}:${b}`
",
        )
        .expect("parse");
        let emitted = emit_file(
            &file,
            "localized",
            Some(strings(&[("title", "Ready")])),
            Default::default(),
        )
        .expect("emit");
        for slot in ["#locale", "#format"] {
            assert!(
                emitted.contains(&format!(r#"(.var "{slot}")"#)),
                "{emitted}"
            );
        }
        assert!(
            emitted.contains(r##"locale := .some "#locale""##),
            "{emitted}"
        );
        assert!(
            emitted.contains(r##"format := .some "#format""##),
            "{emitted}"
        );
    }
}
