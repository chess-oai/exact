//! Known reader sources are compiled with the shared Markdown parser.

use super::resources::HOST_FACTS;
use super::Em;
use crate::base_scale::region_at;
use crate::code::Step;
use crate::style;
use exact_kernel::PropId;
use exact_plan::{ArmsId, BindingKind, NodesId, Opcode, Plan, RegionKind, Value};
use exact_runner::vm::instructions;
use std::fmt::Write as _;

/// Where a text comes from in a resource's value: the resource, then the steps to the text.
fn resource_path(
    plan: &Plan,
    code: &[u8],
    arm: Option<ArmsId>,
    depth: u8,
) -> Option<(usize, Vec<Step>)> {
    if depth == 32 {
        return None;
    }
    let (code, owner) = plan.read_code(code);
    let arm = owner.unwrap_or(arm);
    let mut ins = instructions(code);
    let first = ins.next()?.ok()?;
    let (resource, mut steps) = match first.op {
        Opcode::LoadResource => (first.args[0] as usize, Vec::new()),
        // A derive read where it is used (an argument a row passes to a component) reads the frames of the arm that
        // owns it; any other reads none
        Opcode::LoadDerive => {
            let row = plan.derives.get(first.args[0] as usize)?;
            let owner = if row.unsettled { row.owner } else { None };
            resource_path(plan, plan.code(row.body), owner, depth + 1)?
        }
        // A `for` row's item: every element of the list the row iterates
        Opcode::LoadItem => {
            let region = region_at(plan, arm, first.args[0] as u64)
                .filter(|r| r.kind == RegionKind::Each)?;
            let (resource, mut steps) =
                resource_path(plan, plan.code(region.subject), region.arm, depth + 1)?;
            steps.push(Step::Each);
            (resource, steps)
        }
        _ => return None,
    };
    while let Some(i) = ins.next() {
        let i = i.ok()?;
        match i.op {
            Opcode::Field => steps.push(Step::Field(i.args[0] as usize)),
            Opcode::Return if ins.next().is_none() => return Some((resource, steps)),
            _ => return None,
        }
    }
    None
}

fn initial(plan: &Plan, (resource, steps): &(usize, Vec<Step>)) -> Option<String> {
    let resource = plan.resources.get(*resource)?;
    if resource.reader || HOST_FACTS.contains(&plan.str(resource.source)) {
        return None;
    }
    let value = Value::from_bytes(plan.bytes(resource.initial)).ok()?;
    let mut current = &value;
    for step in steps {
        let (Step::Field(field), Value::Record(fields)) = (step, current) else {
            return None;
        };
        current = fields.get(*field)?;
    }
    current.as_str().map(str::to_owned)
}

impl Em<'_> {
    pub(super) fn markdown(&mut self, node: u32, e: &str, f: &str, code: &[u8]) {
        // Atom faces and their platform views remain runtime bindings.
        let props = || {
            self.plan
                .node(NodesId(node))
                .bindings
                .iter()
                .map(|b| self.plan.binding(b))
                .filter(|b| b.kind == BindingKind::Prop)
        };
        if props().any(|b| b.id == PropId::Atoms as u16) {
            let plain = !props()
                .filter(|b| b.id == PropId::Markup as u16)
                .last()
                .and_then(|b| style::literal(self.plan, self.plan.code(b.expr)))
                .is_some_and(|v| v.as_str() == Some("markdown"));
            let md = self.uses.rt("md");
            let _ = write!(self.out, "{md}({e},{f},false,{plain});");
            return;
        }
        let path = resource_path(self.plan, code, self.plan.node(NodesId(node)).arm, 0);
        let source = style::literal(self.plan, code)
            .and_then(|v| v.as_str().map(str::to_owned))
            .or_else(|| path.as_ref().and_then(|p| initial(self.plan, p)));
        if let Some(path) = path {
            self.uses.markdown_paths.insert(path);
        }
        let prepared = source.map(|source| {
            let pieces = exact_web_capabilities::markdown::pieces(&source, "", "", false);
            self.uses
                .share('m', serde_json::to_string(&(source, pieces)).unwrap())
        });
        let md = self.uses.rt("md");
        let prepared = prepared.map(|v| format!(",{v}")).unwrap_or_default();
        let _ = write!(self.out, "{md}({e},{f}{prepared});");
    }
}

/// The paths to the texts the build prepares, as `compileReaders` (markdown.js) reads them: `[resource, steps]`, a
/// field by its index and every element of a list as `null`.
pub(super) fn paths_json(paths: &std::collections::BTreeSet<(usize, Vec<Step>)>) -> String {
    let paths: Vec<serde_json::Value> = paths
        .iter()
        .map(|(resource, steps)| {
            let steps: Vec<serde_json::Value> = steps
                .iter()
                .map(|step| match step {
                    Step::Field(field) => (*field).into(),
                    Step::Each => serde_json::Value::Null,
                })
                .collect();
            serde_json::json!([resource, steps])
        })
        .collect();
    serde_json::to_string(&paths).unwrap()
}
