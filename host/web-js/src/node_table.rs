//! The build's node table (`.gen/nodes.json`): what the runtime gives each plan node's element when it builds it, for
//! a renderer that writes the element without running the runtime (`host/render`, through `exact_web::document`
//! `NodeTables`). Its served element then has the class and marks adoption would have written (LLP 1048.000 D6).

use exact_plan::Plan;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Default)]
struct NodeEntry {
    class: u32,
    attrs: Vec<(String, String)>,
    refs: Vec<(u16, String, u32)>,
}

#[derive(Default)]
pub(crate) struct Table(
    BTreeMap<u32, NodeEntry>,
    BTreeMap<u32, Vec<(u16, String, bool)>>,
    BTreeSet<u32>,
    BTreeMap<u32, Vec<(u16, String)>>,
    BTreeSet<u32>,
);

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl Table {
    /// Node `node`'s runtime writes `name` beside its bound style row `row`: a mark, a bound z-index's
    /// `data-exact-zi`, or the property a bound font size keeps a text style's fill in, `shell` where that fill
    /// is conditional on the control's shell. In the order the runtime's bindings run.
    pub(crate) fn bind(&mut self, node: u32, row: u16, name: &str, shell: bool) {
        let bound = self.1.entry(node).or_default();
        if !bound.iter().any(|(r, n, _)| *r == row && n == name) {
            bound.push((row, name.into(), shell));
        }
    }

    /// Node `node`'s runtime writes its bound style row `row` as binding code `code` gives it. The table keeps
    /// each text the code can give that a document can serve as written (`exact_web::document::kept_as`),
    /// where every path through the code gives a literal ([`given`]): what a path reads can be any text, one
    /// the kernel holds as it holds a literal among them. A text is not kept where the code can also give the
    /// form the kernel holds it in, as written or as an entry of the plan's theme, and a keyword that clears
    /// the row only where the code gives no other clear, which the kernel holds the same way and the runtime
    /// writes as `unset`.
    pub(crate) fn texts(&mut self, plan: &Plan, node: u32, row: u16, code: &[u8]) {
        use exact_kernel::{
            style::{roles, theme},
            StyleId, StyleValue,
        };
        let Some(id) = StyleId::from_bit(u32::from(row)) else {
            return;
        };
        let Some(mut given) = given(plan, code) else {
            return;
        };
        // A theme's name (case-sensitive) or a colour role it overrides (case-insensitive, excluding
        // tint roles) is written by the runtime's colour map, not as its literal text. At render
        // time `NodeTables::write` skips rows that read a theme token, so non-themed literals beside
        // a theme name keep their written form without colliding when the non-themed arm runs.
        let is_theme = |text: &str| {
            !text.is_empty()
                && plan.theme.iter().any(|row| {
                    let role = plan.str(row.role);
                    let tint = !role.is_empty() && roles::role(role).is_some_and(roles::tint);
                    !tint
                        && (plan.str(row.name) == text
                            || (!role.is_empty()
                                && theme::Kind::of(row.kind) == Some(theme::Kind::Color)
                                && role.eq_ignore_ascii_case(text)))
                })
        };
        given.retain(|text| !is_theme(text));
        let held = |text: &str| exact_web::document::kept_as(id, text);
        // Any non-themed literal that the runtime rewrites or keeps in another form (such as a raw
        // `rgba(...)` or `-exact-platform-color(…, #0000ff)`): do not substitute a colliding colour
        // keyword onto it.
        let direct_held: BTreeSet<String> = given
            .iter()
            .filter(|text| held(text).is_none())
            .filter_map(|text| exact_web::document::held_as(id, text))
            .collect();
        let clears = (given.iter())
            .filter(|text| StyleValue::text_unsets(text, id))
            .count();
        for text in &given {
            let told = |held: &str| {
                (held != "unset" || clears == 1)
                    && !given.contains(held)
                    && !direct_held.contains(held)
            };
            if held(text).is_some_and(|held| told(&held)) {
                let texts = self.3.entry(node).or_default();
                texts.push((row, (*text).into()));
            }
        }
    }

    /// Node `node`'s runtime writes `prop` from a binding. The table keeps it of an `id` alone.
    pub(crate) fn prop(&mut self, node: u32, prop: exact_kernel::PropId) {
        if prop == exact_kernel::PropId::Id {
            self.2.insert(node);
        }
    }

    /// Node `node`'s literal SVG `id` repeats under a `for`, so each instance has its own DOM id.
    pub(crate) fn each_id(&mut self, node: u32) {
        self.4.insert(node);
    }

    /// Node `node`'s static class (`"0"` for none), `data-` attributes, and literal SVG references.
    pub(crate) fn record(
        &mut self,
        node: u32,
        class: &str,
        attrs: &[(String, String)],
        svg_refs: &[(u16, String, u32)],
    ) {
        let marks: Vec<(String, String)> = attrs
            .iter()
            .filter(|(name, _)| name.starts_with("data-"))
            .cloned()
            .collect();
        let class: u32 = class.parse().unwrap_or(0);
        if class != 0 || !marks.is_empty() || !svg_refs.is_empty() {
            self.0.insert(
                node,
                NodeEntry {
                    class,
                    attrs: marks,
                    refs: svg_refs.to_vec(),
                },
            );
        }
    }

    /// The table with each node's `data-exact-media` id; `sites` says a development build's elements name their plan
    /// node. `plan` is the plan it was built from, which a reader checks against its own, and `unnamed` that plan
    /// without the app it names, which a reader whose plan names none checks.
    pub(crate) fn json(&self, plan: &Plan, media: &BTreeMap<u32, usize>, sites: bool) -> String {
        let mut all_ids: BTreeSet<u32> = self.0.keys().copied().collect();
        all_ids.extend(self.1.keys().copied());
        all_ids.extend(self.2.iter().copied());
        all_ids.extend(self.3.keys().copied());
        all_ids.extend(self.4.iter().copied());
        // Keys match `serde_json::json!` alphabetical order: media, nodes, plan, sites, unnamed.
        let mut out = String::with_capacity(all_ids.len() * 64 + 128);
        out.push_str("{\"media\":{");
        for (idx, (k, v)) in media.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{k}\":{v}");
        }
        out.push_str("},\"nodes\":{");
        for (idx, &node) in all_ids.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{node}\":{{\"attrs\":[");
            let entry = self.0.get(&node);
            if let Some(entry) = entry {
                for (ai, (k, v)) in entry.attrs.iter().enumerate() {
                    if ai != 0 {
                        out.push(',');
                    }
                    out.push('[');
                    push_json_str(&mut out, k);
                    out.push(',');
                    push_json_str(&mut out, v);
                    out.push(']');
                }
            }
            out.push(']');
            if let Some(bound) = self.1.get(&node) {
                out.push_str(",\"bound\":[");
                for (bi, (row, name, shell)) in bound.iter().enumerate() {
                    if bi != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, name);
                    let _ = write!(out, ",{shell}]");
                }
                out.push(']');
            }
            let class = entry.map_or(0, |e| e.class);
            let _ = write!(out, ",\"class\":{class}");
            if self.2.contains(&node) {
                out.push_str(",\"id\":true");
            }
            if self.4.contains(&node) {
                out.push_str(",\"eachId\":true");
            }
            if let Some(entry) = entry.filter(|e| !e.refs.is_empty()) {
                out.push_str(",\"refs\":[");
                for (ri, (row, name, target)) in entry.refs.iter().enumerate() {
                    if ri != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, name);
                    let _ = write!(out, ",{target}]");
                }
                out.push(']');
            }
            if let Some(texts) = self.3.get(&node) {
                out.push_str(",\"texts\":[");
                for (ti, (row, text)) in texts.iter().enumerate() {
                    if ti != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, text);
                    out.push(']');
                }
                out.push(']');
            }
            out.push('}');
        }
        out.push_str("},\"plan\":");
        push_json_str(&mut out, &exact_web::document::plan_digest(plan));
        let _ = write!(out, ",\"sites\":{sites}");
        if let Some(unnamed) = exact_web::document::unnamed_digest(plan) {
            out.push_str(",\"unnamed\":");
            push_json_str(&mut out, &unnamed);
        }
        out.push('}');
        out
    }
}

/// The texts `code` can give, where every path through it gives a literal; `None` where a path gives what it
/// read or computed, or the code is more than literals, reads, comparisons, arithmetic, branches and locals.
fn given<'a>(plan: &'a Plan, code: &[u8]) -> Option<BTreeSet<&'a str>> {
    use exact_plan::Opcode as Op;
    #[derive(Clone)]
    enum Value<'a> {
        Text(&'a str),
        Literal,
        Read,
    }
    let ins: Vec<_> = exact_runner::vm::instructions(plan.read_code(code).0)
        .collect::<Result<_, _>>()
        .ok()?;
    let at = |pc: u64| ins.iter().position(|i| i.pc as u64 == pc);
    let mut texts = BTreeSet::new();
    let mut paths = vec![(0, Vec::<Value>::new(), Vec::<Value>::new())];
    let mut steps = 0;
    while let Some((mut next, mut stack, mut locals)) = paths.pop() {
        loop {
            steps += 1;
            let i = ins.get(next).filter(|_| steps < 4096)?;
            next += 1;
            match i.op {
                Op::Str => stack.push(Value::Text(plan.str(exact_plan::StrId(i.args[0] as u32)))),
                Op::Number | Op::Bool | Op::None => stack.push(Value::Literal),
                // An option's `some(x)` is `x` in the JS program (code.rs), and a match on one leaves it in
                // place for the arm it takes.
                Op::Some | Op::Unwrap => {}
                Op::JumpIfNone => paths.push((at(i.args[0])?, stack.clone(), locals.clone())),
                Op::LoadSlot
                | Op::LoadDerive
                | Op::LoadResource
                | Op::LoadParam
                | Op::LoadItem
                | Op::LoadBound => stack.push(Value::Read),
                Op::Field | Op::Not | Op::Neg => {
                    stack.pop()?;
                    stack.push(Value::Read);
                }
                Op::Eq
                | Op::Ne
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                | Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Rem => {
                    stack.pop()?;
                    stack.pop()?;
                    stack.push(Value::Read);
                }
                // Either branch: the condition is not followed.
                Op::JumpIfFalse => {
                    stack.pop()?;
                    paths.push((at(i.args[0])?, stack.clone(), locals.clone()));
                }
                Op::Jump => next = at(i.args[0])?,
                Op::BindLocal => locals.push(stack.pop()?),
                Op::LoadLocal => stack.push(locals.get(i.args[0] as usize)?.clone()),
                Op::DropLocal => {
                    locals.pop()?;
                }
                Op::Pop => {
                    stack.pop()?;
                }
                Op::Return => {
                    match stack.pop()? {
                        Value::Text(text) => {
                            texts.insert(text.trim());
                        }
                        Value::Literal => {}
                        Value::Read => return None,
                    }
                    break;
                }
                _ => return None,
            }
        }
    }
    Some(texts)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    /// A node's entry holds what `h` gives its element: the class of its static rows and its `data-` attributes, the
    /// look set among them; a development build says its elements name their nodes; a node with neither a class nor a
    /// mark has no entry.
    #[test]
    fn the_table_holds_each_nodes_class_and_marks() {
        let plan = contract::compile(
            "component App\n  action go\n  view\n    column overflow-y=\"auto\" height=300 press=go testId=\"scroller\"\n      :hover\n        opacity = 0.5\n      text \"x\"\n",
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let table: serde_json::Value = serde_json::from_str(&out.nodes).unwrap();
        assert_eq!(table["plan"], exact_web::document::plan_digest(&plan));
        assert_eq!(table["sites"], false);
        let column = &table["nodes"]["0"];
        let class = column["class"].as_u64().unwrap();
        assert!(out.css.contains(&format!(".c{class}{{")), "{}", out.css);
        let attrs = column["attrs"].as_array().unwrap();
        let attr = |name: &str| {
            attrs
                .iter()
                .find(|pair| pair[0] == name)
                .map(|pair| pair[1].as_str().unwrap())
        };
        assert_eq!(attr("data-exact-looks"), Some("1"), "{column}");
        assert_eq!(attr("data-testid"), Some("scroller"), "{column}");
        assert!(
            attr("tabindex").is_none(),
            "only `data-` attributes: {column}"
        );
        let dev = crate::emit::emit(&plan, true, false).unwrap();
        let dev: serde_json::Value = serde_json::from_str(&dev.nodes).unwrap();
        assert_eq!(dev["sites"], true, "{dev}");
    }

    /// `source`'s first page as the render host writes it with the build's table, from a kernel and from the
    /// tree a render without one holds, and as the wasm runtime's document has it, which is written with none.
    fn served(source: &str) -> (String, String) {
        use exact_web::document::{project_for_js_with, project_tree, NodeTables, Writing};
        let plan = contract::compile(source).unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
        exact_web::link(exact_web_capabilities::ALL);
        let (mut host, _) =
            exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
        let root = project_for_js_with(host.runner(), host.location(), Some(&tables))
            .unwrap()
            .root;
        // The document escapes `<` and `"` in text and values, so each `<` opens a tag and quotes pair up.
        for tag in root.split('<').filter(|tag| !tag.starts_with(['/', '!'])) {
            let tag = tag.split('>').next().unwrap();
            let names = tag.split('"').step_by(2).flat_map(str::split_whitespace);
            let names: Vec<&str> = names.skip(1).map(|n| n.trim_end_matches('=')).collect();
            let once: BTreeSet<&str> = names.iter().copied().collect();
            assert_eq!(once.len(), names.len(), "a repeated attribute: <{tag}>");
        }
        // A page the tree cannot hold is rendered with a kernel.
        if let Ok(tree) = host.runner_mut().document_tree() {
            let writing = Writing {
                js_target: true,
                tables: Some(&tables),
                ..Writing::at(host.location())
            };
            let (free, _) = project_tree(&tree, host.runner(), writing).unwrap();
            assert_eq!(free.root, root);
        }
        (root, host.document().unwrap().root)
    }

    /// The start tag of the element `root` gives test id `id`.
    fn tag<'a>(root: &'a str, id: &str) -> &'a str {
        let at = root.find(&format!(" data-testid=\"{id}\"")).unwrap();
        &root[root[..at].rfind('<').unwrap()..at + root[at..].find('>').unwrap()]
    }

    /// The value start tag `tag` gives attribute `name`.
    fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
        let value = tag.split_once(&format!(" {name}=\""))?.1;
        Some(&value[..value.find('"')?])
    }

    /// A bound row is served as the text its binding gave it where the runtime writes that text and the kernel
    /// holds it another way, so adopting the page writes no style: a keyword that leaves the row to what it
    /// inherits, which the kernel holds as a clear, and a colour by its name, with an alpha or in `light-dark()`,
    /// which it holds by its channels. A text both write alike is served as before. So is a row whose binding
    /// can give two texts the kernel holds alike, or can give what it read: a held value then does not say
    /// which text gave it, and the kernel's form of a hex colour or a blank is what the runtime's reads back as.
    #[test]
    fn a_bound_row_is_served_as_the_text_its_binding_gave_it() {
        let arm =
            |row: &str, other: &str, text: &str| format!("{row}=(hot ? {other} : \"{text}\")");
        let red = "\"red\"";
        let mut rows: Vec<(String, &str, &str)> = [
            ("font-style", "\"italic\"", "inherit", "inherit"),
            ("font-style", "\"italic\"", "unset", "unset"),
            ("font-style", "\"italic\"", "", "unset"),
            ("letter-spacing", "\"2px\"", "inherit", "inherit"),
            ("width", "\"10px\"", "unset", "unset"),
            ("width", "\"10px\"", "", "unset"),
            ("color", red, "currentcolor", "currentcolor"),
            ("color", red, "Inherit", "Inherit"),
            ("color", red, "unset", "unset"),
            ("color", red, "", "unset"),
            ("color", red, "blue", "blue"),
            ("color", red, "BLUE", "BLUE"),
            ("color", red, "transparent", "transparent"),
            ("color", red, "rgb(0 0 255 / 0.5)", "rgb(0 0 255 / 0.5)"),
            (
                "color",
                red,
                "light-dark(Red, blue)",
                "light-dark(Red, blue)",
            ),
            ("color", red, "oklch(0.5 0.1 200)", "oklch(0.5 0.1 200)"),
            ("color", red, "Canvas", "Canvas"),
            ("color", red, "brand", "rgba(200,16,46,1)"),
            ("background-color", red, "Blue", "Blue"),
            ("background-color", red, "currentcolor", "currentcolor"),
            ("background-color", red, "unset", "unset"),
            ("border-top-color", red, "blue", "blue"),
            ("fill", red, "blue", "blue"),
        ]
        .into_iter()
        .map(|(row, other, text, served)| (arm(row, other, text), row, served))
        .collect();
        rows.extend([
            (
                "color=(pick == 1 ? \"blue\" : (pick == 2 ? \"#00f\" : \"#0000ff\"))".to_string(),
                "color",
                "rgba(0,0,255,1)",
            ),
            (
                "color=(pick == 1 ? \"unset\" : \"inherit\")".to_string(),
                "color",
                "unset",
            ),
            ("color=tone".to_string(), "color", "rgba(0,0,255,1)"),
            // An arm that reads state can give any text, the one a literal beside it is held as included.
            (
                "color=(on ? tone : \"Blue\")".to_string(),
                "color",
                "rgba(0,0,255,1)",
            ),
            (
                "font-style=(on ? blank : \"inherit\")".to_string(),
                "font-style",
                "unset",
            ),
            // A text the binding can give as the kernel holds it is not told from the one held that way.
            (
                "color=(hot ? \"rgba(0,0,255,1)\" : \"blue\")".to_string(),
                "color",
                "rgba(0,0,255,1)",
            ),
            // A text beside one the kernel holds as written, or a theme's name, is served as given.
            (
                "color=(on ? \"Red\" : \"oklch(0.5 0.1 200)\")".to_string(),
                "color",
                "Red",
            ),
            (
                "color=(on ? \"Red\" : \"brand\")".to_string(),
                "color",
                "Red",
            ),
            // A theme's name is held as its entry when that arm ran, and a colliding literal beside it stays as written when the literal arm ran.
            (
                "color=(on ? \"same\" : \"blue\")".to_string(),
                "color",
                "rgba(0,0,255,1)",
            ),
            (
                "color=(hot ? \"same\" : \"blue\")".to_string(),
                "color",
                "blue",
            ),
            // Theme token lookup is case-sensitive, so `Same` (`#ff0000`) never folds onto `same` (`#0000ff`).
            (
                "color=(hot ? \"Same\" : \"blue\")".to_string(),
                "color",
                "blue",
            ),
            // A `-exact-platform-color()` theme entry keeps its serialized paint when that arm ran and leaves `"blue"` untouched when the literal arm ran (on both `color` and SVG `fill`).
            (
                "color=(on ? \"plat\" : \"blue\")".to_string(),
                "color",
                "#0000ffff",
            ),
            (
                "color=(hot ? \"plat\" : \"blue\")".to_string(),
                "color",
                "blue",
            ),
            (
                "fill=(on ? \"plat\" : \"blue\")".to_string(),
                "fill",
                "#0000ffff",
            ),
            (
                "fill=(hot ? \"plat\" : \"blue\")".to_string(),
                "fill",
                "blue",
            ),
            // A direct `-exact-platform-color()` literal whose serialized paint collides with `"blue"` is held as serialized paint rather than rewritten to `"blue"`.
            (
                "fill=(on ? \"-exact-platform-color(ios systemBlueColor, #0000ff)\" : \"blue\")"
                    .to_string(),
                "fill",
                "#0000ffff",
            ),
            // Each arm of a match on an option gives a literal.
            (
                "color=(match choice { case some(n) => \"Blue\", case none => \"red\" })"
                    .to_string(),
                "color",
                "Blue",
            ),
            // A literal the binding compares is none it gives.
            (
                "color=(tone == \"#00f\" ? \"red\" : \"blue\")".to_string(),
                "color",
                "blue",
            ),
        ]);
        let mut source = "theme\n  brand = \"#c8102e\"\n  same = \"#0000ff\"\n  Same = \"#ff0000\"\n  plat = \"-exact-platform-color(ios systemBlueColor, #0000ff)\"\n\ncomponent App\n  state hot = false\n  state pick = 0\n  state choice = some(1)\n  state tone = \"blue\"\n  state blank = \"\"\n  state on = true\n  view\n    column\n".to_string();
        for (at, (bound, _, _)) in rows.iter().enumerate() {
            source.push_str(&format!("      text \"x\" {bound} testId=\"r{at}\"\n"));
        }
        let (root, bare) = served(&source);
        for (at, (bound, row, served)) in rows.iter().enumerate() {
            let style = attr(tag(&root, &format!("r{at}")), "style").unwrap_or_default();
            assert!(
                format!(";{style}").contains(&format!(";{row}:{served};")),
                "{bound}: {style}"
            );
        }
        // Without the table the document writes each as the kernel holds it, as the wasm runtime's does.
        assert!(
            !bare.contains(":blue;") && !bare.contains(":inherit;"),
            "{bare}"
        );
        // The other CSS-wide keywords, `inherit` on a row that does not inherit and `currentcolor` on one that
        // is no colour are no literal of a binding, so no served row holds one of them as a clear.
        for (row, other, text) in [
            ("color", red, "initial"),
            ("color", red, "revert"),
            ("color", red, "revert-layer"),
            ("font-style", "\"italic\"", "initial"),
            ("font-style", "\"italic\"", "currentcolor"),
            ("width", "\"10px\"", "revert"),
            ("width", "\"10px\"", "inherit"),
            ("background-color", red, "inherit"),
        ] {
            let bound = arm(row, other, text);
            let source =
                format!("component App\n  state hot = false\n  view\n    text \"x\" {bound}\n");
            assert!(contract::compile(&source).is_err(), "{bound}");
        }
    }

    /// A button that says its bound fill is served the runtime's list: the template's words, and in front of
    /// them the fill while the node holds one, which the runtime says there when the pointer comes over the
    /// button and adoption keeps. A word the kernel says of a bound edge is the runtime's mark instead.
    #[test]
    fn a_served_button_says_its_bound_fill_before_the_templates_words() {
        let fill = "background-color=(hot ? \"red\" : \"blue\")";
        let buttons = [
            (format!("appearance=\"none\" {fill}"), "background-color appearance"),
            (fill.to_string(), "background-color"),
            (
                "appearance=\"none\" background-color=(hot ? \"red\" : \"transparent\")".to_string(),
                "appearance",
            ),
            (
                format!("appearance=\"none\" border-top-width=1 border-top-style=\"solid\" {fill}"),
                "background-color border-top appearance",
            ),
            (format!("border-top-width=1 {fill}"), "background-color border-top"),
            (
                format!("appearance=\"none\" border-top-width=edge {fill}"),
                "background-color appearance",
            ),
            (
                "appearance=\"none\" border-bottom-style=(hot ? \"solid\" : \"none\") background-color=\"blue\"".to_string(),
                "background-color appearance",
            ),
        ];
        let mut source = "component App\n  state hot = false\n  state edge = 1\n  state plain = \"none\"\n  state place = \"fixed\"\n  state tall = 24\n  action heat\n    hot = true\n  view\n    column\n      header justify-content=\"center\" appearance=plain testId=\"bar\"\n        text \"t\"\n      row role=\"tablist\" border-top-width=1 position=place testId=\"tabs\"\n        text \"t\"\n      button \"n\" buttonStyle=\"bordered\" width=edge testId=\"wide\"\n      select appearance=\"none\" height=tall value=\"a\" aria-label=\"Pick\" testId=\"pick\"\n        option \"A\" value=\"a\"\n".to_string();
        for (at, (rows, _)) in buttons.iter().enumerate() {
            source.push_str(&format!(
                "      button \"b\" press=heat {rows} testId=\"b{at}\"\n"
            ));
        }
        let (root, _) = served(&source);
        for (at, (rows, said)) in buttons.iter().enumerate() {
            let tag = tag(&root, &format!("b{at}"));
            assert_eq!(attr(tag, "data-exact-said"), Some(*said), "{rows}: {tag}");
        }
        // What the kernel says of a bound row's value stays said, for the sheet's rules before the runtime runs: a
        // bound `appearance` at `none`, and a tablist's bound `position` out of the flow. A native button's bound
        // width is its mark alone, and so is a select's bound height.
        for (id, said) in [
            ("bar", Some("justify-content appearance")),
            ("tabs", Some("border-top position")),
            ("wide", None),
            ("pick", Some("appearance")),
        ] {
            assert_eq!(
                attr(tag(&root, id), "data-exact-said"),
                said,
                "{id}: {root}"
            );
        }
        assert_eq!(root.matches(" data-exact-width ").count(), 1, "{root}");
        assert!(tag(&root, "pick").contains(" data-exact-height "), "{root}");
        assert_eq!(root.matches(" data-exact-top-width ").count(), 1, "{root}");
        assert_eq!(
            root.matches(" data-exact-bottom-style ").count(),
            1,
            "{root}"
        );
    }

    /// The render host's element carries what the runtime writes beside a bound row, so adopting it writes none:
    /// the mark of a declared row, the sizing mark of an image while one of its bound rows holds a value or a
    /// literal row sizes it, and the property a bound font size keeps its text style's fill in while the filled
    /// row is bound as well. A row that holds nothing brings no mark.
    #[test]
    fn a_served_element_carries_what_the_runtime_writes_beside_its_bound_rows() {
        let (root, bare) = served(
            "component App\n  state size = \"-exact-title1\"\n  state lead = 2\n  state edge = 1\n  state ar = 2\n  state on = false\n  view\n    column\n      text \"a\" font-size=size line-height=lead\n      column border-top-width=edge border-top-style=\"solid\" border-bottom-width=(on ? 1 : none)\n        text \"c\"\n      image \"assets/x.png\" width=32 aspect-ratio=ar flex-grow=(on ? 1 : none)\n      image \"symbol:star\" aspect-ratio=1 flex-grow=(on ? 1 : none)\n",
        );
        for (written, times) in [
            ("--exact-style-line-height:var(--exact-said-line-height,", 1),
            (" data-exact-top-width ", 1),
            (" data-symbol-sized ", 2),
            ("data-exact-bottom-width", 0),
        ] {
            assert_eq!(root.matches(written).count(), times, "{written}: {root}");
        }
        // Without the table the document has none of them, as the wasm runtime's has not.
        assert!(
            !bare.contains("--exact-style-") && !bare.contains("data-exact-top-width"),
            "{bare}"
        );
    }

    /// An attribute the runtime's template holds and the document writes for itself is served once, as a
    /// repeated attribute is a parse error: a pressable's `data-exact-on`, a link's `data-view`, a list's policy
    /// mark and a `tabindex`, on elements that also have a class, a test id and bound rows.
    #[test]
    fn a_served_element_repeats_no_attribute() {
        let (root, _) = served(
            "component App\n  state hot = false\n  state items = [\"a\"]\n  action heat\n    hot = true\n  view\n    column\n      button \"Go\" press=heat appearance=\"none\" padding=\"8px 12px\" background-color=(hot ? \"red\" : \"blue\") testId=\"go\"\n      button \"Hex\" press=heat padding=\"8px 12px\" background-color=(hot ? \"#ff0000\" : \"#0000ff\") testId=\"hex\"\n      text \"Hi\" press=heat focus=heat tabindex=-1 testId=\"t\"\n      link href=\"/x\" press=heat\n        text \"x\"\n      list virtualized=true height=300 press=heat\n        for item in items key=item\n          text item\n",
        );
        assert_eq!(
            root.matches(" data-exact-on=\"press\"").count(),
            4,
            "{root}"
        );
        assert_eq!(root.matches(" data-exact-on=").count(), 5, "{root}");
    }

    /// A bound `z-index` is served as the runtime writes it for the paint pass (`data-exact-zi`): the integer the
    /// node holds, clamped as the paint summary's, whether or not it applies to the box. `auto` and a value the
    /// row does not take are no attribute.
    #[test]
    fn a_served_element_carries_its_bound_z_index() {
        let (root, bare) = served(
            "component App\n  state layer = 20\n  state top = 2147483647\n  state flat = \"auto\"\n  state far = 3000000000\n  state nel = \"20\u{0085}\"\n  state nbsp = \"20\u{00a0}\"\n  state spaced = \" \t20 \"\n  view\n    column\n      view position=\"relative\" z-index=layer testId=\"layered\"\n      view position=\"relative\" z-index=top testId=\"top\"\n      view position=\"relative\" z-index=flat testId=\"flat\"\n      view position=\"relative\" z-index=far testId=\"far\"\n      view position=\"relative\" z-index=nel testId=\"nel\"\n      view position=\"relative\" z-index=nbsp testId=\"nbsp\"\n      view position=\"relative\" z-index=spaced testId=\"spaced\"\n      view\n        view z-index=layer testId=\"unapplied\"\n",
        );
        let served = [
            "layered",
            "top",
            "flat",
            "far",
            "nel",
            "nbsp",
            "spaced",
            "unapplied",
        ]
        .map(|id| attr(tag(&root, id), "data-exact-zi").unwrap_or_default());
        assert_eq!(
            served,
            ["20", "2147483645", "", "", "", "", "20", "20"],
            "{root}"
        );
        assert!(!bare.contains("data-exact-zi"), "{bare}");
    }

    /// A row that waits to adopt is decided by its served paint summary, which says that a bound row makes it
    /// stack. A `z-index` beside that row does not stand for it: it applies only to a positioned node or a flex
    /// or grid item, which the runtime decides from the summary's other facts.
    #[test]
    fn a_served_summary_says_a_bound_row_stacks_beside_a_z_index() {
        let (root, _) = served(
            "component App\n  state fade = 0.5\n  view\n    view\n      view opacity=fade z-index=1\n        view position=\"absolute\" z-index=-1 width=10 height=10\n",
        );
        let bits = root
            .split("data-exact-paint=\"[")
            .filter_map(|summary| summary.split_once(','))
            .find(|(_, z)| z.starts_with("&quot;1&quot;]"))
            .and_then(|(bits, _)| bits.parse::<u32>().ok());
        assert_eq!(bits.map(|bits| bits & 2), Some(2), "{root}");
    }

    /// And that a bound `position` takes it out of flow, which with its `wrap-flow` makes it the exclusion the
    /// paragraph beside it stacks for (paint.js `excludes`).
    #[test]
    fn a_served_summary_says_a_bound_position_is_out_of_flow() {
        let (root, _) = served(
            "component App\n  state pos = \"absolute\"\n  view\n    view\n      view position=pos wrap-flow=\"both\" width=10 height=10\n      text \"beside\"\n",
        );
        let summaries: Vec<u32> = root
            .split("data-exact-paint=\"[")
            .filter_map(|summary| summary.split_once(',')?.0.parse().ok())
            .collect();
        assert!(summaries.iter().any(|bits| bits & 1537 == 1537), "{root}");
    }

    /// An SVG element's bound `id` is served as the runtime writes it, its value, and a paint or an `href` that
    /// names it as its author wrote it. A literal `id` stays the element's own, and a reference to it that one.
    #[test]
    fn a_served_svg_element_has_its_bound_id_and_a_reference_names_it() {
        let (root, bare) = served(
            "component App\n  state gid = \"shade\"\n  view\n    svg viewBox=\"0 0 24 24\"\n      defs\n        linearGradient id=gid\n          stop offset=0 stop-color=\"#000000\"\n        linearGradient id=\"again\" href=\"#shade\"\n      path d=\"M0 0H24V24H0Z\" fill=\"url(#shade)\"\n      path d=\"M0 0H24V24H0Z\" fill=\"url(#again)\"\n",
        );
        let again = root.split(" data-exact-id=\"again\"").next().unwrap();
        let again = &again[again.rfind(" id=\"").unwrap() + 5..again.len() - 1];
        assert!(again.starts_with('x'), "{root}");
        for written in [" id=\"shade\"", " href=\"#shade\"", "fill:url(#shade)"] {
            assert_eq!(root.matches(written).count(), 1, "{written}: {root}");
        }
        assert!(root.contains(&format!("fill:url(#{again})")), "{root}");
        // The wasm runtime's document names every element by its DOM id.
        assert!(
            !bare.contains("shade") && bare.contains("fill:url(#x"),
            "{bare}"
        );
        // An SVG that is itself named by a bound id is an instance's target under that name.
        let (root, _) = served(
            "component App\n  state name = \"icon\"\n  view\n    column\n      svg id=name viewBox=\"0 0 24 24\"\n        path d=\"M0 0H24V24H0Z\"\n      svg viewBox=\"0 0 24 24\"\n        use href=\"#icon\"\n",
        );
        assert!(
            root.contains(" id=\"icon\"") && root.contains(" href=\"#icon\""),
            "{root}"
        );
    }

    /// A literal SVG `id` outside a `for` is served under the DOM id the runtime's template names its plan node
    /// by, which its static class and `href` name too, even after a keyed list's rows shift later view ids. A
    /// literal SVG `id` repeated inside a `for` is marked `eachId`, so the render host names each copy for its
    /// own kernel view and the static class omits literal references to it (resolved per instance by `Sr`/`Hr`).
    #[test]
    fn a_served_literal_svg_id_is_the_templates_outside_for_and_per_view_inside_for() {
        let source = "component App\n  state items = [\"a\", \"b\"]\n  view\n    column\n      for t in items key=t\n        text t\n      svg viewBox=\"0 0 24 24\"\n        defs\n          linearGradient id=\"solo\"\n            stop offset=0 stop-color=\"#000000\"\n          linearGradient id=\"solo-ref\" href=\"#solo\"\n        path d=\"M0 0H24V24H0Z\" fill=\"url(#solo)\" stroke=\"url(#solo-ref)\"\n      for t in items key=t\n        svg viewBox=\"0 0 24 24\"\n          defs\n            linearGradient id=\"fade\"\n              stop offset=0 stop-color=\"#000000\"\n            linearGradient id=\"again\" href=\"#fade\"\n            clipPath id=\"plot\"\n              rect width=20 height=20\n            mask id=\"hole\"\n              rect width=20 height=20 fill=\"#ffffff\"\n            filter id=\"soft\"\n              feGaussianBlur stdDeviation=0\n            marker id=\"dot\" markerWidth=4 markerHeight=4 refX=2 refY=2\n              circle cx=2 cy=2 r=2 fill=\"#000000\"\n          path d=\"M0 0H24V24H0Z\" fill=\"url(#fade)\" stroke=\"url(#again)\" clip-path=\"url(#plot)\" mask=\"url(#hole)\" filter=\"url(#soft)\" marker-end=\"url(#dot)\"\n";
        let out = crate::emit::emit(&contract::compile(source).unwrap(), false, false).unwrap();
        let (root, bare) = served(source);
        let ids = |html: &str, name: &str| -> Vec<String> {
            html.split(&format!(" data-exact-id=\"{name}\""))
                .filter_map(|before| {
                    let tag = &before[before.rfind('<')?..];
                    let id = &tag[tag.find(" id=\"")? + 5..];
                    Some(id[..id.find('"')?].to_string())
                })
                .collect()
        };
        // Outside `for` (after a keyed list): keeps the template's single DOM id and static class.
        let (solo, solo_ref) = (ids(&root, "solo"), ids(&root, "solo-ref"));
        assert_eq!((solo.len(), solo_ref.len()), (1, 1), "{root}");
        for decl in [
            format!("fill:url(#{});", solo[0]),
            format!("stroke:url(#{});", solo_ref[0]),
        ] {
            assert!(out.css.contains(&decl), "{decl}: {}", out.css);
            assert_eq!(root.matches(&decl).count(), 1, "{decl}: {root}");
        }
        assert_eq!(
            root.matches(&format!(" href=\"#{}\"", solo[0])).count(),
            1,
            "{root}"
        );
        // Inside `for`: each row keeps its own per-view DOM id, and its refs stay off the static class.
        let (fade, again, plot, hole, soft, dot) = (
            ids(&root, "fade"),
            ids(&root, "again"),
            ids(&root, "plot"),
            ids(&root, "hole"),
            ids(&root, "soft"),
            ids(&root, "dot"),
        );
        for (name, list) in [
            ("fade", &fade),
            ("again", &again),
            ("plot", &plot),
            ("hole", &hole),
            ("soft", &soft),
            ("dot", &dot),
        ] {
            assert_eq!(list.len(), 2, "{name}: {root}");
            assert_ne!(list[0], list[1], "{name} must differ per row: {root}");
        }
        for k in 0..2 {
            for expected in [
                format!(" href=\"#{}\"", fade[k]),
                format!("fill:url(#{});", fade[k]),
                format!("stroke:url(#{});", again[k]),
                format!("clip-path:url(#{});", plot[k]),
                format!("mask:url(#{});", hole[k]),
                format!("filter:url(#{});", soft[k]),
                format!("marker-end:url(#{});", dot[k]),
            ] {
                assert_eq!(root.matches(&expected).count(), 1, "{expected}: {root}");
            }
            assert!(
                !out.css.contains(&format!("url(#{})", fade[k])),
                "repeated ref leaked into static css: {}",
                out.css
            );
        }
        // Emitted JS mints per-row ids (`Sid`), resolves literal `href` (`Hr`) and style refs (`Sr`).
        assert!(out.js.contains("Sid("), "{}", out.js);
        assert!(out.js.contains("Hr("), "{}", out.js);
        assert!(out.js.contains("Sr("), "{}", out.js);
        assert!(out.nodes.contains("\"eachId\":true"), "{}", out.nodes);
        // The wasm runtime's document still gives every element its own DOM id.
        let views: BTreeSet<&str> = bare
            .split(" id=\"x")
            .skip(1)
            .filter_map(|id| id.split('"').next())
            .collect();
        assert_eq!(views.len(), 14, "{bare}");
    }

    /// Literal SVG references whose target lives in a closed `if` arm resolve to the template's
    /// DOM id via the node table, so neither a stray inline `fill:url(#fade)` nor an unrewritten
    /// `href="#icon"` is left behind before the arm mounts. Bound `use href=target` and bound
    /// `fill=paint` (with no `url(` literal in the expression) emit `Pr` and `Sr`.
    #[test]
    fn closed_arm_literal_refs_and_bound_svg_refs_match_template_ids() {
        let source = "component App\n  state show = false\n  state target = \"#icon\"\n  state paint = \"url(#grad)\"\n  view\n    svg viewBox=\"0 0 24 24\"\n      if show\n        defs\n          linearGradient id=\"fade\"\n            stop offset=0 stop-color=\"#ff0000\"\n          rect id=\"defIcon\" width=10 height=10\n      defs\n        linearGradient id=\"grad\"\n          stop offset=0 stop-color=\"#0000ff\"\n        rect id=\"icon\" width=10 height=10\n      rect width=10 height=10 fill=\"url(#fade)\" testId=\"closedFill\"\n      use href=\"#defIcon\" testId=\"closedUse\"\n      rect width=10 height=10 fill=paint testId=\"boundFill\"\n      use href=target testId=\"boundUse\"\n";
        let emitted = crate::emit::emit(&contract::compile(source).unwrap(), false, false).unwrap();
        let (root, _) = served(source);
        // Closed-arm literal `fill` and `href` resolve to template `x<node>` ids (matching `.cN`),
        // never leaving unrewritten `#fade` or `#defIcon`.
        let closed_fill = tag(&root, "closedFill");
        assert!(
            !closed_fill.contains("url(#fade)") && closed_fill.contains("fill:url(#x"),
            "{closed_fill}"
        );
        let closed_use = tag(&root, "closedUse");
        assert!(
            !closed_use.contains("href=\"#defIcon\"") && closed_use.contains("href=\"#x"),
            "{closed_use}"
        );
        // Bound `fill` (without a `url(` literal) emits `Sr`, and bound `use href` emits `Pr`.
        assert!(emitted.js.contains("Sr("), "{}", emitted.js);
        assert!(emitted.js.contains("Pr("), "{}", emitted.js);
    }

    /// A repeated literal SVG `id` inside a closed `if` arm under a `for` keeps no static `refs`
    /// entry (so SSR does not bake a shared `x<node>` id), while live dynamic `href`/`fill`
    /// bindings in each `for` row resolve to that row's distinct per-view DOM id via `Pr`/`Sr`.
    #[test]
    fn repeated_closed_arm_omits_static_refs_and_bound_for_row_refs_resolve_per_view() {
        let source = "component App\n  state items = [\"a\", \"b\"]\n  state show = false\n  state target = \"#liveIcon\"\n  state paint = \"url(#liveGrad)\"\n  view\n    column\n      for t in items key=t\n        svg viewBox=\"0 0 24 24\"\n          if show\n            defs\n              linearGradient id=\"closedGrad\"\n                stop offset=0 stop-color=\"#ff0000\"\n              rect id=\"closedIcon\" width=10 height=10\n          defs\n            linearGradient id=\"liveGrad\"\n              stop offset=0 stop-color=\"#0000ff\"\n            rect id=\"liveIcon\" width=10 height=10\n          rect width=10 height=10 fill=\"url(#closedGrad)\" testId=\"rowClosedFill\"\n          use href=\"#closedIcon\" testId=\"rowClosedUse\"\n          rect width=10 height=10 fill=paint testId=\"rowBoundFill\"\n          use href=target testId=\"rowBoundUse\"\n";
        let emitted = crate::emit::emit(&contract::compile(source).unwrap(), false, false).unwrap();
        let (root, _) = served(source);
        // Repeated closed-arm targets must not emit static `refs` or rewrite to a shared `x<node>`.
        assert!(!emitted.nodes.contains("\"refs\":"), "{}", emitted.nodes);
        assert_eq!(root.matches("fill:url(#closedGrad);").count(), 2, "{root}");
        assert_eq!(root.matches("href=\"#closedIcon\"").count(), 2, "{root}");
        // Live repeated targets give each row distinct DOM ids referenced by its bound `fill`/`href`.
        let ids = |name: &str| -> Vec<String> {
            let parts: Vec<&str> = root.split(&format!(" data-exact-id=\"{name}\"")).collect();
            parts[..parts.len().saturating_sub(1)]
                .iter()
                .filter_map(|before| {
                    let t = &before[before.rfind('<')?..];
                    let id = &t[t.find(" id=\"")? + 5..];
                    Some(id[..id.find('"')?].to_string())
                })
                .collect()
        };
        let (grads, icons) = (ids("liveGrad"), ids("liveIcon"));
        assert_eq!((grads.len(), icons.len()), (2, 2), "{root}");
        assert_ne!(grads[0], grads[1], "{root}");
        assert_ne!(icons[0], icons[1], "{root}");
        for k in 0..2 {
            assert_eq!(
                root.matches(&format!("fill:url(#{});", grads[k])).count(),
                1,
                "{root}"
            );
            assert_eq!(
                root.matches(&format!("href=\"#{}\"", icons[k])).count(),
                1,
                "{root}"
            );
        }
        assert!(emitted.js.contains("Sid("), "{}", emitted.js);
        assert!(emitted.js.contains("Hr("), "{}", emitted.js);
        assert!(emitted.js.contains("Sr("), "{}", emitted.js);
        assert!(emitted.js.contains("Pr("), "{}", emitted.js);
    }

    /// The runtime's template names a reference's target among the literal ids alone, so a bound `id` that holds
    /// a literal one's name takes no reference from it, however near: the paint and the `href` are the literal's.
    #[test]
    fn a_reference_names_a_literal_id_before_a_bound_one_of_its_value() {
        let (root, _) = served(
            "component App\n  state gid = \"shade\"\n  view\n    svg viewBox=\"0 0 24 24\"\n      defs\n        linearGradient id=\"shade\"\n          stop offset=0 stop-color=\"#000000\"\n      g\n        linearGradient id=gid\n          stop offset=0 stop-color=\"#ffffff\"\n        linearGradient id=\"again\" href=\"#shade\"\n        path d=\"M0 0H24V24H0Z\" fill=\"url(#shade)\"\n",
        );
        let literal = root.split(" data-exact-id=\"shade\"").next().unwrap();
        let literal = &literal[literal.rfind(" id=\"").unwrap() + 5..literal.len() - 1];
        assert!(
            literal.starts_with('x') && root.contains(" id=\"shade\""),
            "{root}"
        );
        for written in [
            format!(" href=\"#{literal}\""),
            format!("fill:url(#{literal})"),
        ] {
            assert_eq!(root.matches(&written).count(), 1, "{written}: {root}");
        }
    }

    /// A bound font size's fill is conditional on what the runtime's template is: on the shell's leading for a
    /// `select` whose bound `multiple` makes it a list, as for one that is none. And a filled row that is bound
    /// and holds nothing is written as the property the fill is kept in, which the runtime's binding writes.
    #[test]
    fn a_served_fill_is_the_templates_and_an_unheld_row_names_it() {
        let (root, _) = served(
            "component App\n  state many = true\n  state size = \"-exact-title1\"\n  state lead = 2\n  state on = false\n  view\n    column\n      select multiple=many font-size=size line-height=lead\n        option \"A\" value=\"a\"\n      text \"t\" font-size=size line-height=(on ? 2 : none)\n      text \"u\" font-size=lead font-weight=(on ? 600 : none)\n",
        );
        for written in [
            "--exact-style-line-height:var(--exact-shell-line-height,",
            "line-height:var(--exact-style-line-height);--exact-style-line-height:var(--exact-said-line-height,",
            "font-weight:var(--exact-style-font-weight);--exact-style-font-weight:initial;",
        ] {
            assert_eq!(root.matches(written).count(), 1, "{written}: {root}");
        }
        assert!(
            !root.contains(";line-height:var(--exact-said-line-height,"),
            "{root}"
        );
    }

    /// A table is its plan's alone. An edit that only styles a node keeps every node where it was and numbers the
    /// classes anew, so the table from before it would put another element's class on each: it is not the edited
    /// plan's, nor is a table that marks nothing. A plan read back from its bytes, as a render host has it, is the
    /// same plan.
    #[test]
    fn a_table_from_before_a_style_edit_is_not_the_edited_plans() {
        let source = "component App\n  view\n    column\n      text \"a\"\n      text \"b\" color=\"#aa0000\"\n";
        let plan = contract::compile(source).unwrap();
        let edited =
            contract::compile(&source.replace("\"a\"", "\"a\" color=\"#0000aa\"")).unwrap();
        let table = |plan: &exact_plan::Plan| crate::emit::emit(plan, false, false).unwrap().nodes;
        let class = |nodes: &str| {
            serde_json::from_str::<serde_json::Value>(nodes).unwrap()["nodes"]["2"]["class"].clone()
        };
        assert_ne!(class(&table(&plan)), class(&table(&edited)));
        let before = exact_web::document::NodeTables::parse(table(&plan).as_bytes()).unwrap();
        assert!(before.of(&plan));
        assert!(before.of(&exact_plan::Plan::decode(&plan.encode()).unwrap()));
        assert!(!before.of(&edited));
        let nothing = br#"{"plan":"","sites":false,"media":{},"nodes":{}}"#;
        assert!(!exact_web::document::NodeTables::parse(nothing)
            .unwrap()
            .of(&plan));
    }

    /// A bake writes the answers its sources settled on into the plan's resource rows, and marks a row whose source
    /// read the store a reader (`set_resource_reader`; the test marks one). The compiler reads them only for the
    /// page's script (a resource's first value, the Markdown it prepares, a reader's constructor), never for a
    /// class or a mark, so the table of the plan before the bake is the baked plan's, byte for byte.
    #[test]
    fn a_table_is_also_its_plans_with_a_bakes_answers() {
        use exact_plan::Value;
        struct Hello;
        impl exact_runner::DataSource for Hello {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
                Ok(Value::Record(vec![Value::str("**Hello**")].into()))
            }
        }
        let plan = contract::compile(
            "shape Greeting\n  text: string\n\ncomponent App\n  resource greeting = hello() as shape Greeting else empty()\n  view\n    column padding=8\n      text greeting.text color=\"#aa0000\"\n      text greeting.text markup=\"markdown\" testId=\"body\"\n",
        )
        .unwrap();
        let mut baked = contract::bake(plan.clone(), Hello).unwrap();
        assert!(baked.resources.iter().any(|row| row.initial.len > 0));
        baked.resources[0].reader = true;
        let out = |plan: &exact_plan::Plan| crate::emit::emit(plan, false, false).unwrap();
        for answered in ["Hello", "$reader("] {
            assert!(out(&baked).js.contains(answered) && !out(&plan).js.contains(answered));
        }
        assert_eq!(out(&baked).nodes, out(&plan).nodes);
        let table = exact_web::document::NodeTables::parse(out(&plan).nodes.as_bytes()).unwrap();
        assert!(table.of(&baked));
    }

    /// An app with no `app.json` compiles to a plan that names no app, which is the plan a web build makes its table
    /// from. A bake names it after its data source (`contract::bake`): here the manifest's derived id, as
    /// `exact-js-bake` passes it. The table is the baked plan's as well, and another source's plan is still not.
    /// A build may also take the baked plan (`build.mjs --plan`), and its table is the unnamed plan's.
    #[test]
    fn a_table_is_also_its_plans_with_the_name_a_bake_gives_an_unnamed_app() {
        use exact_plan::Value;
        struct Named(String);
        impl exact_runner::DataSource for Named {
            fn app_id(&self) -> &str {
                &self.0
            }
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, exact_runner::DataError> {
                Ok(Value::str(""))
            }
        }
        let dir = std::env::temp_dir().join(format!("exact-web-js-unnamed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let compiled = |source: &str| {
            std::fs::write(dir.join("app.contract"), source).unwrap();
            contract::compile_path_all(&dir.join("app.contract"), false)
                .unwrap()
                .0
        };
        let plan = compiled("component App\n  view\n    column padding=8\n      text \"a\"\n");
        let other = compiled("component App\n  view\n    column padding=9\n      text \"a\"\n");
        let id = contract::Manifest::read(&dir).unwrap().id;
        std::fs::remove_dir_all(&dir).unwrap();
        let baked = contract::bake(plan.clone(), Named(id.clone())).unwrap();
        assert!(plan.app_id.is_empty() && !id.is_empty() && baked.app_id == id);
        let nodes = crate::emit::emit(&plan, false, false).unwrap().nodes;
        let table = exact_web::document::NodeTables::parse(nodes.as_bytes()).unwrap();
        assert!(table.of(&baked));
        let other = contract::bake(other, Named(id)).unwrap();
        assert!(!table.of(&other));
        // And a table made from the baked plan is the unnamed plan's, and not another source's.
        let nodes = |plan| crate::emit::emit(plan, false, false).unwrap().nodes;
        let table = |plan| exact_web::document::NodeTables::parse(nodes(plan).as_bytes()).unwrap();
        assert!(table(&baked).of(&plan));
        assert!(!table(&other).of(&plan));
    }

    /// Rust SSR (`project_for_js_with` and `project_tree`) clamps authored `font-size` and
    /// yields implied grouped-row `font-size` identically to the JS build's `.cN` classes when
    /// `-exact-control-size` comes from deferred `@media` or an initially inactive conditional
    /// class, so `runtime_style` leaves no unclamped inline `font-size` behind on adopted pages.
    #[test]
    fn served_control_size_font_matches_js_classes_under_deferred_media_and_inactive_class() {
        use exact_web::document::{project_for_js_with, project_tree, NodeTables, Writing};
        let source = "\
style Compact
  -exact-control-size = \"small\"

style Plain
  opacity = 1

component App
  state dense = false
  view
    column
      input testId=\"media-12\" font-size=\"12px\" value=\"a\" aria-label=\"Media 12\"
        @media (min-width: 600px)
          -exact-control-size = \"small\"
      select testId=\"media-unset\" font-size=\"unset\" value=\"a\" aria-label=\"Media unset\"
        @media (min-width: 600px)
          -exact-control-size = \"small\"
        option \"A\" value=\"a\"
      input testId=\"cond-12\" class=(dense ? Compact : Plain) font-size=\"12px\" value=\"a\" aria-label=\"Cond 12\"
      select testId=\"cond-inherit\" class=(dense ? Compact : Plain) font-size=\"inherit\" value=\"a\" aria-label=\"Cond inherit\"
        option \"A\" value=\"a\"
";
        let grouped_source = "\
component App
  view
    list appearance=\"auto\" listStyle=\"inset-grouped\"
      section
        select testId=\"grp-media\" value=\"a\" aria-label=\"Grouped media\"
          @media (min-width: 600px)
            -exact-control-size = \"small\"
          option \"A\" value=\"a\"
";
        let check = |src: &str, expect_tree: bool, cases: &[(&str, &str)]| {
            let plan = contract::compile(src).unwrap();
            let out = crate::emit::emit(&plan, false, false).unwrap();
            let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
            exact_web::link(exact_web_capabilities::ALL);
            let (mut host, _) = exact_runner::page::defer_media(true, || {
                exact_web::Host::boot(&plan.encode(), (), Default::default(), "/")
            })
            .unwrap();
            let root = project_for_js_with(host.runner(), host.location(), Some(&tables))
                .unwrap()
                .root;
            if expect_tree {
                let tree = host.runner_mut().document_tree().unwrap();
                let (free, _) = project_tree(
                    &tree,
                    host.runner(),
                    Writing {
                        js_target: true,
                        tables: Some(&tables),
                        ..Writing::at(host.location())
                    },
                )
                .unwrap();
                assert_eq!(free.root, root);
            }
            for (id, want) in cases {
                let el = tag(&root, id);
                let style = attr(el, "style").unwrap_or("");
                assert!(style.contains(want), "{id}: expected `{want}` in `{el}`");
                let class = attr(el, "class").unwrap_or_else(|| panic!("{id}: no class in `{el}`"));
                let needle = format!(".{class}{{");
                let rest = out
                    .css
                    .split_once(&needle)
                    .unwrap_or_else(|| panic!("{id}: missing `{needle}` in {}", out.css))
                    .1;
                let body = &rest[..rest.find('}').unwrap()];
                assert!(
                    body.contains(want),
                    "{id}: class `{class}` (`{body}`) missing `{want}`"
                );
            }
        };
        check(
            source,
            true,
            &[
                (
                    "media-12",
                    "font-size:max(var(--exact-control-floor,0px),12px);",
                ),
                (
                    "media-unset",
                    "font-size:max(var(--exact-control-floor,0px),1em);",
                ),
                (
                    "cond-12",
                    "font-size:max(var(--exact-control-floor,0px),12px);",
                ),
                (
                    "cond-inherit",
                    "font-size:max(var(--exact-control-floor,0px),1em);",
                ),
            ],
        );
        check(
            grouped_source,
            false,
            &[(
                "grp-media",
                "font-size:var(--exact-control-size-used,1rem);",
            )],
        );
        let rem_math_source = "\
component App
  view
    input testId=\"rem-math\" font-size=\"min(24px, calc((max(1rem, 16px) - 16px) / 0))\" value=\"a\" aria-label=\"Rem math\"
      @media (min-width: 600px)
        -exact-control-size = \"small\"
";
        check(
            rem_math_source,
            false,
            &[(
                "rem-math",
                "--exact-control-authored-font-size:min(24px, infinity * (-16px + max(1rem, 16px)));font-size:max(var(--exact-control-floor,0px),var(--exact-control-authored-font-size));",
            )],
        );
    }

    #[test]
    fn dynamic_control_size_font_rejects_raw_var_before_forma_token_map() {
        let dir = std::env::temp_dir().join(format!(
            "exact-web-js-control-size-forma-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("app.forma"),
            "forma t\n\naxes\n  density = regular | compact\n\ntheme\n  type.caption = 400 12px/1.2 system-ui\n    when density=compact: 400 10px/1.2 system-ui\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  state sz = \"type.caption\"\n  view\n    input -exact-control-size=\"small\" font-size=sz value=\"a\"\n",
        )
        .unwrap();
        let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            out.js
                .contains("\"type.caption\":\"var(--x-type-caption-size)\""),
            "expected Forma type token map in emitted JS:\n{}",
            out.js
        );
        let map_name = crate::measures::map_name(
            exact_kernel::StyleId::FontSize,
            false,
            false,
            !crate::base_scale::named(&plan).is_empty(),
        );
        assert!(
            out.js.contains(
                "import{controlFontSize as $controlFontSize}from\"./control-font-size.js\";"
            ),
            "expected optional control-font-size.js import in emitted JS:\n{}",
            out.js
        );
        let expected_call = format!("$controlFontSize(e0,v,{map_name}(v),$textStyles)");
        assert!(
            out.js.contains(&expected_call),
            "expected `{expected_call}` in emitted JS:\n{}",
            out.js
        );
        let plain = contract::compile(
            "component App\n  view\n    input -exact-control-size=\"small\" value=\"a\"\n",
        )
        .unwrap();
        let plain_out = crate::emit::emit(&plain, false, false).unwrap();
        assert!(
            !plain_out.js.contains("control-font-size.js"),
            "static control-size inputs must not pull control-font-size.js:\n{}",
            plain_out.js
        );
    }

    #[test]
    fn folded_native_input_type_emits_data_native_without_appearance_none() {
        let plan = contract::compile(
            "component App\n  view\n    input testId=\"folded\" type=(true ? \"text\" : \"week\") -exact-control-size=\"small\"\n",
        )
        .unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        assert!(
            !out.css.contains("appearance:none"),
            "folded native text input emitted appearance:none:\n{}",
            out.css
        );
        assert!(
            out.js.contains("data-native"),
            "folded native text input missing data-native:\n{}",
            out.js
        );
    }

    /// Static `display: none` marks any element (including leading symbols and tablists) via the template,
    /// bound `display` owns `data-exact-hidden` via `bound` (never duplicating it in static `attrs`),
    /// `<option>` keeps its browser-owned `display` unmarked, and `@media`-only `display: none` never
    /// stamps static `data-exact-hidden` in the JS table or SSR HTML.
    #[test]
    fn data_exact_hidden_covers_static_bound_fallback_and_excludes_media_only() {
        let source = "\
component App
  state hide = true
  action toggle
    hide = not hide
  view
    main navigationKey=\"home\" navigationBack=\"\"
      column navigationKey=\"home\"
        button \"Toggle\" press=toggle
        list appearance=\"auto\" listStyle=\"inset-grouped\"
          section
            row testId=\"r1\"
              image \"symbol:star\" display=\"none\" testId=\"static-sym\"
              text \"Static\"
            row testId=\"r2\"
              image \"symbol:star\" display=(hide ? \"none\" : \"block\") testId=\"bound-sym\"
              text \"Bound\"
            row display=(hide ? \"none\" : \"flex\") testId=\"bound-row\"
              text \"Hidden row\"
            row testId=\"media-row\"
              @media (max-width: 600px)
                display = \"none\"
              text \"Media row\"
        row role=\"tablist\" display=(hide ? \"none\" : \"flex\") testId=\"bound-tabs\"
        select value=\"a\" aria-label=\"Pick\"
          option \"A\" value=\"a\" testId=\"opt\"
";
        let plan = contract::compile(source).unwrap();
        let out = crate::emit::emit(&plan, false, false).unwrap();
        let table: serde_json::Value = serde_json::from_str(&out.nodes).unwrap();
        let (root, bare) = served(source);

        // Static and initially-hidden bound elements are marked in both JS SSR and bare Wasm SSR.
        for id in ["static-sym", "bound-sym", "bound-row", "bound-tabs"] {
            assert!(
                tag(&root, id).contains("data-exact-hidden"),
                "{id} missing data-exact-hidden in JS SSR: {}",
                tag(&root, id)
            );
            assert!(
                tag(&bare, id).contains("data-exact-hidden"),
                "{id} missing data-exact-hidden in Wasm SSR: {}",
                tag(&bare, id)
            );
        }

        // Media-query-only `display: none` and browser-owned `<option>` must NOT get `data-exact-hidden`.
        assert!(
            !tag(&root, "media-row").contains("data-exact-hidden"),
            "media-only row got static data-exact-hidden: {}",
            tag(&root, "media-row")
        );
        for (kind, html) in [("JS SSR", &root), ("Wasm SSR", &bare)] {
            assert!(
                !tag(html, "opt").contains("data-exact-hidden"),
                "option got data-exact-hidden in {kind}: {}",
                tag(html, "opt")
            );
        }

        // Bound `display` keeps `data-exact-hidden` out of static `attrs` (owned by `bound`).
        for id in ["bound-sym", "bound-row", "bound-tabs"] {
            let entry = table["nodes"]
                .as_object()
                .unwrap()
                .values()
                .find(|v| {
                    v["attrs"].as_array().is_some_and(|a| {
                        a.iter()
                            .any(|pair| pair[0] == "data-testid" && pair[1] == id)
                    })
                })
                .unwrap_or_else(|| panic!("{id} missing from nodes.json"));
            assert!(
                !entry["attrs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|pair| pair[0] == "data-exact-hidden"),
                "{id} must not duplicate data-exact-hidden in static attrs: {entry}"
            );
            assert!(
                entry["bound"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item[1] == "data-exact-hidden"),
                "{id} must record data-exact-hidden in bound: {entry}"
            );
        }
    }
}
