//! Development-only source locations beside a plan, never inside its bytes.
//! @ref LLP 1035.005 D3; LLP 1035.002 D6.

use crate::{sources::Sources, BakeError, CompileError, RelatedLocation};
use contract_lower::{Declared, Origin, Sites};
use contract_syntax::Span;
use sha2::{Digest, Sha256};
use std::io::Write;

#[path = "component_costs.rs"]
mod component_costs;

/// Compiler-owned locations for plan nodes and named declarations.
/// Source files resolve through each span's identity, including slot fills and
/// declarations imported separately from their component call sites.
pub struct SourceMap {
    sites: Sites,
    sources: Sources,
}

/// The Contract text or entry file whose compiled bytes a tool compares.
pub enum ComparisonInput<'a> {
    /// Standalone text with no relative imports.
    Text(&'a str),
    /// An entry whose imports resolve from its directory.
    Path(&'a std::path::Path),
}

/// Compile the ordinary GUI plan with authored place rows and references omitted
/// before their names enter the string pool (LLP 1116.017).
pub fn compile_for_comparison(
    input: ComparisonInput<'_>,
) -> Result<exact_plan::Plan, CompileError> {
    let output = contract_lower::SourceOutput::Comparison;
    match input {
        ComparisonInput::Text(src) => crate::compile_text(src, output),
        ComparisonInput::Path(path) => crate::compile_path_checked(
            path,
            &crate::read_source(path)?,
            output,
            true,
            contract_lower::Profile::Web,
        )
        .map(|(plan, _)| plan)
        .map_err(crate::first),
    }
}

/// SHA-256 of the final encoded plan, matching the development envelope.
pub fn plan_digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

impl SourceMap {
    pub(crate) fn new(sites: Sites, sources: Sources) -> Self {
        Self { sites, sources }
    }

    /// Paths checked while resolving imports, including candidates that did not exist.
    pub fn resolution_paths(&self) -> &[std::path::PathBuf] {
        &self.sources.consulted
    }

    /// Every source file and its SHA-256 hex digest as compiled.
    pub fn source_digests(&self) -> Vec<(&std::path::Path, &str)> {
        self.sources.digested().collect()
    }

    /// A producer compiled a verified copy of the app tree. Restore its original
    /// filenames by relative path, without reading newer source contents. Every
    /// source must belong to the captured tree; a refusal changes no locations.
    pub fn relocate_sources(
        &mut self,
        captured: &std::path::Path,
        original: &std::path::Path,
    ) -> Result<(), String> {
        self.relocate_sources_through(&[(captured.to_path_buf(), original.to_path_buf())])
    }

    /// [`relocate_sources`](Self::relocate_sources) through several captured
    /// directories: each pair maps the sources under its first path to the
    /// second, the first pair that holds a source winning.
    pub fn relocate_sources_through(
        &mut self,
        moves: &[(std::path::PathBuf, std::path::PathBuf)],
    ) -> Result<(), String> {
        self.sources.relocate(moves)
    }

    /// Whether the source as compiled says `w` where it says it was
    /// written: its name at its place, then `=`. A row the compiler
    /// composed or renamed (an animation's longhands, a symbol's tint, a
    /// grouped field's `flex` made `flex-grow`) keeps another attribute's
    /// span and says nowhere (LLP 1122 D6, fail closed). `lines` keeps
    /// each source's line starts.
    fn written_there(
        &self,
        lines: &mut std::collections::HashMap<u32, Vec<usize>>,
        w: &contract_lower::Written,
    ) -> bool {
        let id = w.span.source_id;
        let Some(text) = self.sources.texts.get(id as usize) else {
            return false;
        };
        let starts = lines.entry(id).or_insert_with(|| {
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect()
        });
        let Some(&start) = starts.get((w.span.line as usize).wrapping_sub(1)) else {
            return false;
        };
        let line = text[start..].split('\n').next().unwrap_or("");
        line.get((w.span.col as usize).wrapping_sub(1)..)
            .and_then(|rest| rest.strip_prefix(w.name.as_str()))
            .is_some_and(|rest| rest.trim_start_matches(' ').starts_with('='))
    }

    /// Cached version of written row provenance, avoiding repeated line-table lookups,
    /// `paint_row` checks, and file-path quoting across identical style-class rows.
    fn written_cached(
        &self,
        out: &mut Vec<u8>,
        lines: &mut std::collections::HashMap<u32, Vec<usize>>,
        quoted_files: &[Vec<u8>],
        cache: &mut std::collections::HashMap<(Span, String), Vec<u8>>,
        origin: &Origin,
    ) {
        let Some(w) = origin.written() else {
            return;
        };
        if let Some(bytes) = cache.get(&(w.span, w.name.clone())) {
            out.extend_from_slice(bytes);
            return;
        }
        let mut buf = Vec::new();
        if self.written_there(lines, w) {
            buf.extend_from_slice(b",\"at\":{");
            self.at_cached(&mut buf, w.span, quoted_files);
            buf.extend_from_slice(b"},\"attr\":");
            quote(&mut buf, &w.name);
            let written = contract_syntax::Attr {
                name: w.name.clone(),
                value: contract_syntax::Expr::Str(String::new(), w.span),
                span: w.span,
                written: true,
            };
            if !crate::paint_row(&written) {
                buf.extend_from_slice(b",\"layout\":true");
            }
        }
        out.extend_from_slice(&buf);
        cache.insert((w.span, w.name.clone()), buf);
    }

    fn at_cached(&self, out: &mut Vec<u8>, span: Span, quoted_files: &[Vec<u8>]) {
        out.extend_from_slice(b"\"file\":");
        if let Some(quoted) = quoted_files.get(span.source_id as usize) {
            out.extend_from_slice(quoted);
        } else {
            quote(out, &self.sources.path(span).to_string_lossy());
        }
        write!(
            out,
            ",\"line\":{},\"col\":{},\"end_col\":{}",
            span.line, span.col, span.end_col
        )
        .unwrap();
    }

    fn at(&self, out: &mut Vec<u8>, span: Span) {
        out.extend_from_slice(b"\"file\":");
        quote(out, &self.sources.path(span).to_string_lossy());
        write!(
            out,
            ",\"line\":{},\"col\":{},\"end_col\":{}",
            span.line, span.col, span.end_col
        )
        .unwrap();
    }

    /// Site `site`'s chain as the page's walk up its own tree takes it (host/web-js/inspect-dev.js `selectUp`):
    /// from the node, each plan ancestor whose instance is one not yet seen is a step. Each step is
    /// `(call, at, slot)`: a lexical ancestor `at` is reached through the call of its child on the way
    /// (`call`), as the map's `chain` writes it; any other instance is a slot's host, named by its own call.
    /// None when the steps are the chain itself (no fill on the way, no instance without elements).
    fn steps(&self, site: usize, copies: &[usize]) -> Option<Vec<(u32, u32, bool)>> {
        let (nodes, instances) = (&self.sites.nodes, &self.sites.instances);
        let node = &nodes[site];
        let mut lexical = Vec::new();
        let mut at = node.instance;
        while let Some(parent) = instances[at as usize].parent {
            lexical.push((at, parent, false));
            at = parent;
        }
        let (mut seen, mut from, mut steps) = (
            vec![copies[node.instance as usize]],
            node.instance,
            Vec::new(),
        );
        let mut up = node.parent;
        while let Some(p) = up {
            let x = nodes[p as usize].instance;
            let k = copies[x as usize];
            if !seen.contains(&k) {
                seen.push(k);
                // The child of `x` on `from`'s lexical chain, if `x` is a lexical ancestor of it.
                let mut child = from;
                let lexical_step = loop {
                    match instances[child as usize].parent {
                        Some(parent) if parent == x => break Some(child),
                        Some(parent) => child = parent,
                        None => break None,
                    }
                };
                steps.push(match lexical_step {
                    Some(call) => (call, x, false),
                    None => (x, x, true),
                });
                from = x;
            }
            up = nodes[p as usize].parent;
        }
        (steps != lexical).then_some(steps)
    }

    fn declarations(&self, out: &mut Vec<u8>, declarations: &[Declared]) {
        out.push(b'{');
        for (i, declaration) in declarations.iter().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            quote(out, &declaration.name);
            out.extend_from_slice(b":{");
            self.at(out, declaration.span);
            out.extend_from_slice(b",\"component\":");
            quote(
                out,
                declaration
                    .component
                    .as_deref()
                    .unwrap_or(&self.sites.instances[declaration.instance as usize].component),
            );
            out.push(b'}');
        }
        out.push(b'}');
    }

    /// Where plan node `node` was declared: its file and span.
    pub fn node(&self, node: usize) -> Option<(&std::path::Path, Span)> {
        let site = self.sites.nodes.get(node)?;
        Some((self.sources.path(site.span), site.span))
    }

    /// Source buttons D9's migration must make explicitly bare. These facts
    /// come from lowering's admission check and merged rows, never source text.
    pub fn button_migrations(&self) -> Vec<(&std::path::Path, Span)> {
        self.sites
            .nodes
            .iter()
            .filter(|node| node.button.as_ref().is_some_and(|b| b.migrate))
            .map(|node| (self.sources.path(node.span), node.span))
            .collect()
    }

    /// Where the plan's slot, derive, resource or action named `name` was declared.
    pub fn declared(&self, name: &str) -> Option<(&std::path::Path, Span)> {
        let d = self
            .sites
            .slots
            .iter()
            .chain(&self.sites.derives)
            .chain(&self.sites.resources)
            .chain(&self.sites.actions)
            .find(|d| d.name == name)?;
        Some((self.sources.path(d.span), d.span))
    }

    /// Resolve a bake refusal through the node the runner actually measured.
    /// Refusals without a node keep an absent file and zero source range.
    pub fn bake_error(&self, error: &BakeError) -> CompileError {
        let (id, message, site) = match error {
            BakeError::Lint { id, message, site } => (*id, message.clone(), *site),
            BakeError::Runner(_) => ("bake-runner", error.to_string(), None),
        };
        let node = site.and_then(|site| self.sites.nodes.get(site.0 as usize));
        let mut related = Vec::new();
        if let Some(node) = node {
            let mut instance = node.instance as usize;
            while let Some(parent) = self.sites.instances[instance].parent {
                let call = &self.sites.instances[instance];
                related.push(RelatedLocation {
                    span: call.span,
                    file: Some(self.sources.path(call.span).to_path_buf()),
                    note: format!("`{}` is instantiated here", call.component),
                });
                instance = parent as usize;
            }
        }
        CompileError {
            pass: "bake",
            id: id.into(),
            message,
            span: node.map_or_else(Span::default, |node| node.span),
            file: node.map(|node| self.sources.path(node.span).into()),
            related: related.into_boxed_slice(),
        }
    }

    /// What each component costs the plan (LLP 1054 L10): every use is
    /// inlined, so a component's plan nodes are its instances' nodes,
    /// including those of the components it uses. `(component, instances,
    /// nodes)`, most nodes first; the root is left out.
    pub fn component_costs(&self) -> Vec<(String, usize, usize)> {
        let mut costs: std::collections::BTreeMap<&str, (usize, usize)> = Default::default();
        for inst in self.sites.instances.iter().skip(1) {
            costs.entry(inst.component.as_str()).or_default().0 += 1;
        }
        for node in &self.sites.nodes {
            let mut instance = node.instance as usize;
            let mut seen: Vec<&str> = Vec::new();
            while instance != 0 {
                let name = self.sites.instances[instance].component.as_str();
                if !seen.contains(&name) {
                    seen.push(name);
                    costs.entry(name).or_default().1 += 1;
                }
                match self.sites.instances[instance].parent {
                    Some(parent) => instance = parent as usize,
                    None => break,
                }
            }
        }
        let mut out: Vec<(String, usize, usize)> = costs
            .into_iter()
            .map(|(name, (uses, nodes))| (name.to_string(), uses, nodes))
            .collect();
        out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        out
    }

    /// Values, so the caller supplies the encoded bytes *after* baking.
    /// `nodes[site].bare_reason` is the first default-button refusal (LLP 1104
    /// D2). The agent can join it by plan digest and site, as it joins row
    /// origins, and render `bare: <reason>` in `layout`. Hosts need no new prop.
    pub fn json(&self, plan_bytes: &[u8]) -> String {
        // Serialize directly: no second tree of JSON objects proportional to
        // all nodes and repeated call chains on the edit-to-plan path.
        let mut out = Vec::with_capacity(self.sites.nodes.len() * 256);
        let mut lines = std::collections::HashMap::new();
        let quoted_files: Vec<Vec<u8>> = self
            .sources
            .paths()
            .iter()
            .map(|p| {
                let mut buf = Vec::new();
                quote(&mut buf, &p.to_string_lossy());
                buf
            })
            .collect();
        let quoted_components: Vec<Vec<u8>> = self
            .sites
            .instances
            .iter()
            .map(|inst| {
                let mut buf = Vec::new();
                quote(&mut buf, &inst.component);
                buf
            })
            .collect();
        // Pre-build each instance's serialized `chain` array once; all nodes
        // within an instance share the same call chain.
        let mut chains: Vec<Vec<u8>> = vec![Vec::new(); self.sites.instances.len()];
        for (idx, inst) in self.sites.instances.iter().enumerate() {
            let Some(parent) = inst.parent else { continue };
            let mut chain = Vec::new();
            chain.push(b'{');
            self.at_cached(&mut chain, inst.span, &quoted_files);
            chain.extend_from_slice(b",\"component\":");
            chain.extend_from_slice(&quoted_components[parent as usize]);
            chain.push(b'}');
            let parent_chain = &chains[parent as usize];
            if !parent_chain.is_empty() {
                chain.push(b',');
                chain.extend_from_slice(parent_chain);
            }
            chains[idx] = chain;
        }
        // When every node's parent is in the same instance or its immediate
        // lexical parent instance (no slot fills or wrapper-only components),
        // every node's walk equals its lexical chain so `steps` is always None.
        let all_lexical = self.sites.nodes.iter().all(|n| match n.parent {
            None => n.instance == 0 && self.sites.instances[0].parent.is_none(),
            Some(p) => {
                let pi = self.sites.nodes[p as usize].instance;
                pi == n.instance || self.sites.instances[n.instance as usize].parent == Some(pi)
            }
        });
        out.extend_from_slice(b"{\"digest\":");
        quote(&mut out, &plan_digest(plan_bytes));
        out.extend_from_slice(b",\"nodes\":[");
        let (mut walks, mut walk_index) = (
            Vec::<Vec<usize>>::new(),
            std::collections::HashMap::<Vec<usize>, usize>::new(),
        );
        // Each instance's copy, as `copies` keys one: its call-site chain (one call expanded twice is one copy).
        let mut copies = Vec::new();
        if !all_lexical {
            copies.reserve(self.sites.instances.len());
            let mut copy_ids = std::collections::HashMap::<(Span, usize), usize>::new();
            for instance in &self.sites.instances {
                let id = instance.parent.map(|p| {
                    let next = copy_ids.len() + 1;
                    *copy_ids
                        .entry((instance.span, copies[p as usize]))
                        .or_insert(next)
                });
                copies.push(id.unwrap_or(0));
            }
        }
        let (mut walk_steps, mut step_index) = (
            Vec::<Vec<u8>>::new(),
            std::collections::HashMap::<(Span, &str, bool), usize>::new(),
        );
        // Component copies often have identical bindings. Keep a range into
        // the output per declaration, since the call chain is already written.
        let mut bindings =
            std::collections::HashMap::<Span, (usize, std::ops::Range<usize>)>::new();
        let mut written_cache = std::collections::HashMap::<(Span, String), Vec<u8>>::new();
        for (i, node) in self.sites.nodes.iter().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            out.push(b'{');
            self.at_cached(&mut out, node.span, &quoted_files);
            out.extend_from_slice(b",\"component\":");
            out.extend_from_slice(&quoted_components[node.instance as usize]);
            // The part its element is named as (LLP 1139 D5).
            if let Some(part) = &node.part {
                out.extend_from_slice(b",\"part\":");
                quote(&mut out, part);
            }
            // The exported library component it is of (LLP 1139 D5).
            if let Some(identity) = &node.library {
                out.extend_from_slice(b",\"library\":");
                quote(&mut out, identity);
            }
            out.extend_from_slice(b",\"chain\":[");
            out.extend_from_slice(&chains[node.instance as usize]);
            out.push(b']');
            // The chain as a page's walk up its tree meets it, where that differs: a slot's host is a step, a
            // component that only renders another none (stage 15 D3). Written once in `walks`, each node naming
            // its own by index (`walk`): the copies of a component share theirs.
            if !all_lexical {
                if let Some(steps) = self.steps(i, &copies) {
                    // (Each step once in `walk_steps`, each walk a list of their indices: hosts and calls repeat.)
                    let walk: Vec<usize> = steps
                        .into_iter()
                        .map(|(call, at, slot)| {
                            let call_span = self.sites.instances[call as usize].span;
                            let at_comp = self.sites.instances[at as usize].component.as_str();
                            let key = (call_span, at_comp, slot);
                            if let Some(&idx) = step_index.get(&key) {
                                return idx;
                            }
                            let mut step = Vec::new();
                            step.push(b'{');
                            self.at_cached(&mut step, call_span, &quoted_files);
                            step.extend_from_slice(b",\"component\":");
                            step.extend_from_slice(&quoted_components[at as usize]);
                            if slot {
                                step.extend_from_slice(b",\"slot\":true");
                            }
                            step.push(b'}');
                            let next = walk_steps.len();
                            walk_steps.push(step);
                            step_index.insert(key, next);
                            next
                        })
                        .collect();
                    let index = if let Some(&idx) = walk_index.get(&walk) {
                        idx
                    } else {
                        let next = walks.len();
                        walks.push(walk.clone());
                        walk_index.insert(walk, next);
                        next
                    };
                    write!(out, ",\"walk\":{index}").unwrap();
                }
            }
            if let Some(reason) = node.button.as_ref().and_then(|b| b.bare_reason.as_deref()) {
                out.extend_from_slice(b",\"bare_reason\":");
                quote(&mut out, reason);
            }
            out.extend_from_slice(b",\"bindings\":[");
            if let Some((prev, range)) = bindings.get(&node.span) {
                let other = &self.sites.nodes[*prev];
                if node.rows == other.rows && node.looks == other.looks {
                    out.extend_from_within(range.clone());
                    continue;
                }
            }
            let start = out.len();
            // Each row once (theme2's 02:46 and 03:18 rulings): its base
            // value's origin and place where a base row writes it (none
            // for a row only a state part writes, a press row among them),
            // and each state part that writes it, `:active`'s press paint
            // and the looks' rows, keyed by (row, state), never by row alone.
            let mut rows: Vec<(exact_kernel::StyleId, Option<&Origin>, Vec<&Origin>)> = Vec::new();
            for (row, origin) in &node.rows {
                match origin {
                    Origin::State { .. } => rows.push((*row, None, vec![origin])),
                    Origin::Folded { base, parts } => {
                        rows.push((*row, base.as_deref(), parts.iter().collect()))
                    }
                    _ => rows.push((*row, Some(origin), Vec::new())),
                }
            }
            for (row, origin) in node.looks.iter().flat_map(|(_, rows)| rows) {
                match rows.iter_mut().find(|(r, ..)| r == row) {
                    Some((.., states)) => states.push(origin),
                    None => rows.push((*row, None, vec![origin])),
                }
            }
            for (i, (row, base, states)) in rows.iter().enumerate() {
                if i != 0 {
                    out.push(b',');
                }
                out.extend_from_slice(b"{\"row\":");
                quote(&mut out, row.name());
                if let Some(origin) = base {
                    out.extend_from_slice(b",\"origin\":");
                    quote(&mut out, &origin.label());
                    self.written_cached(
                        &mut out,
                        &mut lines,
                        &quoted_files,
                        &mut written_cache,
                        origin,
                    );
                }
                // Each state part's row: its state, origin and where it is written (LLP 1121 D8).
                for (i, part) in states.iter().enumerate() {
                    let Origin::State { of, state, span } = part else {
                        continue;
                    };
                    out.extend_from_slice(if i == 0 { b",\"states\":[" } else { b"," });
                    out.extend_from_slice(b"{\"state\":");
                    quote(&mut out, state);
                    out.extend_from_slice(b",\"origin\":");
                    quote(&mut out, &of.label());
                    // (A conditional class's part is either style's, as its
                    // base row is: it says nowhere.)
                    if !matches!(&**of, Origin::Class(label, _) if label.contains('/')) {
                        out.extend_from_slice(b",\"at\":{");
                        self.at_cached(&mut out, *span, &quoted_files);
                        out.push(b'}');
                    }
                    out.push(b'}');
                }
                if !states.is_empty() {
                    out.push(b']');
                }
                out.push(b'}');
            }
            out.extend_from_slice(b"]}");
            bindings.insert(node.span, (i, start..out.len()));
        }
        // Each source as compiled (LLP 1122 D5): a reader checks a file it
        // joins against its digest, and fails closed on one that moved.
        out.extend_from_slice(b"],\"sources\":[");
        for (i, (path, digest)) in self.sources.digested().enumerate() {
            if i != 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"file\":");
            quote(&mut out, &path.to_string_lossy());
            out.extend_from_slice(b",\"sha256\":");
            quote(&mut out, digest);
            // Its components' identities' home (LLP 1121 D15): a param's
            // full name, `<home>#<component>.<param>`, from the file it
            // is read in (LLP 1122's queue item (2)).
            if let Some(home) = self.sources.home(i) {
                out.extend_from_slice(b",\"home\":");
                quote(&mut out, home);
            }
            out.push(b'}');
        }
        out.push(b']');
        if !walks.is_empty() {
            out.extend_from_slice(b",\"walk_steps\":[");
            out.extend_from_slice(&walk_steps.join(&b',')[..]);
            out.extend_from_slice(b"],\"walks\":[");
            for (k, walk) in walks.iter().enumerate() {
                if k != 0 {
                    out.push(b',');
                }
                let list: Vec<String> = walk.iter().map(usize::to_string).collect();
                write!(out, "[{}]", list.join(",")).unwrap();
            }
            out.push(b']');
        }
        out.extend_from_slice(b",\"slots\":");
        self.declarations(&mut out, &self.sites.slots);
        out.extend_from_slice(b",\"derives\":");
        self.declarations(&mut out, &self.sites.derives);
        out.extend_from_slice(b",\"resources\":");
        self.declarations(&mut out, &self.sites.resources);
        out.extend_from_slice(b",\"actions\":");
        self.declarations(&mut out, &self.sites.actions);
        out.push(b'}');
        String::from_utf8(out).expect("JSON serialization is UTF-8")
    }
}

fn quote(out: &mut Vec<u8>, value: &str) {
    serde_json::to_writer(out, value).expect("writing JSON into a Vec cannot fail");
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    #[test]
    fn source_map_json_and_digests_match_across_repeated_and_slot_components() {
        let src = "\
style B
  padding = 8
  color = \"#ffffff\"

component App
  view
    column
      Frame()
        Button(label=\"One\")
        Button(label=\"Two\")
        Button(label=\"Three\")

component Frame
  slot
  view
    column class=B
      children

component Button
  props
    label: string
  view
    button class=B
      text label
";
        let (plan, map) =
            crate::compile_path_source_all(std::path::Path::new("app.contract"), src, true)
                .expect("compile");
        let mut map = map.expect("source map");
        let bytes = plan.encode();
        let json_text = map.json(&bytes);
        let parsed: Value = serde_json::from_str(&json_text).expect("valid JSON");
        let sources = parsed["sources"].as_array().expect("sources array");
        let digests = map.source_digests();
        assert_eq!(sources.len(), digests.len());
        for (entry, (path, sha)) in sources.iter().zip(digests) {
            assert_eq!(
                entry["file"].as_str(),
                Some(path.to_string_lossy().as_ref())
            );
            assert_eq!(entry["sha256"].as_str(), Some(sha));
        }
        // Copies share the bindings but keep the location of each call.
        let buttons: Vec<_> = map
            .sites
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, site)| site.button.is_some())
            .map(|(i, _)| i)
            .collect();
        let [a, b, c] = buttons[..] else {
            panic!("expected three buttons")
        };
        let nodes = &parsed["nodes"];
        assert_ne!(nodes[a]["chain"], nodes[b]["chain"]);
        assert_eq!(nodes[a]["bindings"], nodes[b]["bindings"]);
        assert!(!nodes[c]["bindings"].as_array().unwrap().is_empty());
        // A shared declaration span alone cannot establish identical origins.
        map.sites.nodes[c].rows.clear();
        let changed: Value = serde_json::from_str(&map.json(&bytes)).unwrap();
        assert_eq!(changed["nodes"][b], nodes[b]);
        assert_eq!(changed["nodes"][c]["bindings"], serde_json::json!([]));
        // Repeated slot-filled calls produce deduplicated walk_steps and valid walks.
        let walks = parsed["walks"].as_array().expect("slot-filled walks");
        assert!(!walks.is_empty());
        let walk_steps = parsed["walk_steps"].as_array().expect("walk_steps");
        for walk in walks {
            for idx in walk.as_array().unwrap() {
                assert!((idx.as_u64().unwrap() as usize) < walk_steps.len());
            }
        }
    }
}
