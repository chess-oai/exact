//! The agent's `layout` reply on the painted hosts.
use super::*;
use exact_runner::json::{error, field_bool};

/// Most targets one `layout` `targets` snapshot request accepts.
const MAX_LAYOUT_TARGETS: usize = 64;

/// Parse a JSON node ID as a finite integer in `0..=u32::MAX`, accepting float-encoded
/// integers such as `1e0` and `1.0` to match the web and Apple hosts.
fn parse_layout_node_id(value: &serde_json::Value) -> Option<u32> {
    if let Some(n) = value.as_u64() {
        return u32::try_from(n).ok();
    }
    if value.as_i64().is_some() {
        return None;
    }
    let f = value.as_f64()?;
    (f.is_finite() && f.fract() == 0.0 && f >= 0.0 && f <= f64::from(u32::MAX)).then_some(f as u32)
}

/// Validate mutually exclusive `layout` selectors and parse a `targets` snapshot
/// before world/entity dispatch or layout handling.
pub(crate) fn parse_layout_snapshot(
    request: &serde_json::Value,
) -> Result<Option<Vec<&str>>, String> {
    if let Some(raw) = request.get("targets") {
        if [
            "id", "agree", "native", "world", "entity", "contact", "x", "y",
        ]
        .iter()
        .any(|k| request.get(*k).is_some())
        {
            return Err(serde_json::json!({
                "error": "layout: targets cannot be combined with id, native, agree, at or world",
                "malformed": true,
            })
            .to_string());
        }
        let Some(targets) = raw
            .as_array()
            .filter(|arr| !arr.is_empty() && arr.len() <= MAX_LAYOUT_TARGETS)
            .and_then(|arr| {
                arr.iter()
                    .map(|v| v.as_str())
                    .collect::<Option<Vec<&str>>>()
            })
        else {
            return Err(serde_json::json!({
                "error": "layout: targets must be a non-empty array of at most 64 string testIds",
                "malformed": true,
            })
            .to_string());
        };
        return Ok(Some(targets));
    }
    if request.get("agree").is_some()
        && ["id", "native", "world", "entity", "contact", "x", "y"]
            .iter()
            .any(|k| request.get(*k).is_some())
    {
        return Err(serde_json::json!({
            "error": "layout agree: refused with a target, at or world (no scoped form)",
            "malformed": true,
        })
        .to_string());
    }
    if request.get("native").is_some()
        && ["agree", "world", "entity", "contact", "x", "y"]
            .iter()
            .any(|k| request.get(*k).is_some())
    {
        return Err(serde_json::json!({
            "error": "layout native: refused with agree, at or world",
            "malformed": true,
        })
        .to_string());
    }
    Ok(None)
}

impl<D: DataSource> Presenter<D> {
    /// A retained CSS-hidden subtree has a known empty rectangle. A host cover
    /// can also set the kernel's HIDDEN bit, so check the authored display on
    /// the path to a mounted root before using that rectangle.
    fn laid_out_display_none(&self, id: ViewId) -> bool {
        let kernel = self.host.kernel();
        let arena = kernel.arena();
        let Some(mut slot) = arena.slot_of(id) else {
            return false;
        };
        if !arena.flags(slot).has(exact_kernel::NodeFlags::HIDDEN) {
            return false;
        }
        let alerts = self.alert_roots();
        if !self.display.allows_hidden(kernel, id, &alerts) {
            return false;
        }
        let mut hidden = false;
        loop {
            hidden |= arena.style(slot).display == exact_kernel::Display::None;
            if arena.is_root(slot) || alerts.contains(&arena.local_id(slot)) {
                return hidden;
            }
            let Some(parent) = arena.parent(slot) else {
                return false;
            };
            slot = parent;
        }
    }

    fn write_layout_header(&self, clock: f64, s: &mut String) {
        let (vw, vh) = self.viewport;
        // LLP 1012 §1: the insets a device's shell told (`window.rs`; zeros
        // on a host with none, which has no safe area or software keyboard);
        // the segment rectangles are the same ones CSS reads (LLP 1078).
        let fold = self.host.runner().viewport().fold;
        let [top, right, bottom, left, keyboard] = self.env_insets().map(|v| num(r2(v)));
        let _ = write!(
            s,
            "{{\"clock\":{},\"viewport\":{{\"w\":{},\"h\":{}}},\"env\":{{\"safe-area-inset-top\":{top},\"safe-area-inset-right\":{right},\"safe-area-inset-bottom\":{bottom},\"safe-area-inset-left\":{left},\"keyboard-inset-height\":{keyboard},\"device-posture\":\"{}\",\"horizontal-viewport-segments\":{},\"vertical-viewport-segments\":{},\"viewport-segments\":[",
            num(clock),
            num(r2(vw)),
            num(r2(vh)),
            fold.posture.keyword(),
            fold.cols,
            fold.rows
        );
        for (i, r) in self.host.kernel().env().segments.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                "[{},{},{},{}]",
                num(r2(r.x)),
                num(r2(r.y)),
                num(r2(r.width)),
                num(r2(r.height))
            );
        }
        s.push_str("]}");
        if let Some(win) = self.window.window {
            let (ox, oy) = self.page_origin();
            let _ = write!(
                s,
                ",\"capture\":{{\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
                num(r2(ox)),
                num(r2(oy)),
                num(r2(win.size.0)),
                num(r2(win.size.1)),
            );
        }
    }

    fn node_detail_json(
        &mut self,
        id: u32,
        include_plan: bool,
        clock: f64,
    ) -> Result<String, String> {
        let detail = self.host.agent(&format!(
            "{{\"op\":\"node\",\"id\":{id},\"plan\":{include_plan}}}"
        ));
        if detail.starts_with("{\"error\"") {
            return Err(detail);
        }
        // Reopen the runner's object: exactly its last brace, never the
        // inner object's before it.
        let mut detail = detail;
        if detail.ends_with('}') {
            detail.pop();
        }
        // @ref LLP 1038 D6; LLP 1035.002 D1 — hidden rows remain in
        // the kernel, but have no painted box and refuse input.
        let (route_hidden, inert) = self.host.route_visibility(id);
        let painted = self.box_of(id);
        let empty = !route_hidden
            && (self.placement_hidden(id) || painted.is_none() && self.laid_out_display_none(id));
        let hidden = route_hidden || empty;
        let _ = write!(
            detail,
            ",\"visible\":{{\"hidden\":{hidden},\"inert\":{inert}}}"
        );
        match painted {
            Some(b) => {
                let local = if self.host.kernel().node(id).is_some_and(|node| node.is_inline_run()) {
                    self.inline_block(id).and_then(|owner| self.brush.inline_text.get(&owner)?.local_baseline(id))
                } else {
                    b.baseline
                };
                let baseline = local.and_then(|(x, y)| {
                    let y = crate::placement::map(&b.scroll_mapping()?, x, y).1;
                    y.is_finite().then_some(y)
                }).map_or_else(String::new, |y| {
                    format!(",\"baseline\":{}", num(r2(y)))
                });
                let _ = write!(
                    detail,
                    ",\"space\":{{\"viewport\":{{\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}{baseline},\"capture\":{{\"scale\":1}}}}",
                    num(r2(b.rect.0)),
                    num(r2(b.rect.1)),
                    num(r2(b.rect.2)),
                    num(r2(b.rect.3))
                );
            }
            None if empty => detail.push_str(",\"space\":{\"viewport\":{\"x\":0,\"y\":0,\"w\":0,\"h\":0},\"capture\":{\"scale\":1}}"),
            None => detail.push_str(",\"space\":{\"capture\":{\"scale\":1}}"),
        }
        // @ref LLP 1043.000 §3 D7 — ordinary paragraphs keep the existing
        // reply shape, while a flowed empty paragraph still reports its facts.
        if let Some(p) = self.paragraph(id).filter(|p| p.flow_line_height() > 0.0) {
            detail.push_str(",\"fragments\":[");
            for (i, f) in p.fragments().iter().enumerate() {
                if i > 0 {
                    detail.push(',');
                }
                let _ = write!(detail, "{{\"start\":{},\"end\":{},\"x\":{},\"y\":{},\"width\":{},\"band\":{},\"height\":{}}}", f.start, f.end, num(f.x as f64), num(f.y as f64), num(f.width as f64), f.line, num(p.flow_line_height() as f64));
            }
            detail.push(']');
        }
        detail.push_str(",\"native\":{\"unavailable\":true");
        if let Some(source) = self
            .host
            .runner()
            .kernel()
            .node(id)
            .filter(|n| n.node_type == NodeType::Image)
            .and_then(|n| n.props.str(PropId::ImageSource))
            .filter(|s| s.starts_with("symbol:"))
        {
            let name = &source[7..];
            let file = crate::image::file_icon(source).is_some();
            let reason = if name == "sf/" || name.is_empty() {
                "empty"
            } else if !name.starts_with("sf/") && exact_kernel::symbol_path(name).is_none() {
                "role"
            } else {
                "platform"
            };
            let _ = write!(detail, ",\"symbol\":{{\"found\":{file},\"source\":");
            quote(source, &mut detail);
            detail.push_str(",\"name\":");
            quote(name.strip_prefix("sf/").unwrap_or(name), &mut detail);
            if !file {
                let _ = write!(detail, ",\"reason\":\"{reason}\"");
            }
            detail.push('}');
        }
        let _ = write!(detail, "}},\"observed\":{{\"clock\":{}}}", num(clock));
        if let Some(held) = self.held_detail_json(id) {
            let _ = write!(detail, ",\"held\":{held}");
        }
        detail.push('}');
        Ok(detail)
    }

    pub(crate) fn layout_request(
        &mut self,
        line: &str,
        request: &serde_json::Value,
        node: Option<u32>,
    ) -> String {
        debug_assert!(
            request.is_object(),
            "layout_request requires a parsed JSON object"
        );
        match parse_layout_snapshot(request) {
            Err(err) => return err,
            Ok(Some(targets)) => {
                return self.layout_targets_json(&targets, field_bool(line, "plan"));
            }
            Ok(None) => {}
        }
        // LLP 1080.001: neither inspection form has platform views here.
        if line.contains("\"agree\"") {
            return format!(
                "{{\"agreement\":{{\"unavailable\":\"no platform views\"}},{}",
                &exact_runner::agent::tags(self.host.runner())[1..]
            );
        }
        if line.contains("\"native\"") {
            let mut reply: serde_json::Value =
                match serde_json::from_str(&self.layout_json(node, field_bool(line, "plan"))) {
                    Ok(reply) => reply,
                    Err(_) => return error("layout: unreadable"),
                };
            if let Some(o) = reply.as_object_mut() {
                o.remove("nodes");
            }
            if let Some(native) = reply.pointer_mut("/node/native") {
                native["subviews"] = serde_json::json!({ "unavailable": "no platform views" });
            }
            return reply.to_string();
        }
        self.layout_json(node, field_bool(line, "plan"))
    }

    fn snapshot_tags(&self) -> (u64, u64, u64) {
        let runner = self.host.runner();
        let kernel = runner.kernel();
        (runner.generation(), kernel.epoch(), kernel.incarnation())
    }

    fn ensure_display_shows(&self, epoch: u64) -> Result<(), String> {
        if self.display.shows_epoch(epoch) {
            Ok(())
        } else {
            Err(error(
                "layout snapshot: the presenter has not shown the runner's newest commit. Run clock settle first.",
            ))
        }
    }

    pub(crate) fn layout_targets_json(&mut self, targets: &[&str], include_plan: bool) -> String {
        debug_assert!(!targets.is_empty() && targets.len() <= MAX_LAYOUT_TARGETS);
        let tree = crate::agent::tree_value(self, r#"{"op":"tree"}"#);
        if tree.get("error").is_some() {
            return tree.to_string();
        }
        let tree_tags = (
            tree["generation"].as_u64(),
            tree["epoch"].as_u64(),
            tree["incarnation"].as_u64(),
        );
        let empty = Vec::new();
        let nodes = tree["nodes"].as_array().unwrap_or(&empty);
        let mut ids = Vec::new();
        let mut seen_targets = std::collections::HashSet::with_capacity(targets.len());
        let mut seen_ids = std::collections::HashSet::with_capacity(targets.len());
        for &target in targets {
            if !seen_targets.insert(target) {
                continue;
            }
            let matches: Vec<&serde_json::Value> = nodes
                .iter()
                .filter(|n| n["props"]["testId"].as_str() == Some(target))
                .collect();
            let active: Vec<&serde_json::Value> = matches
                .iter()
                .copied()
                .filter(|n| n["inactive"].as_bool() != Some(true))
                .collect();
            let candidates = if active.is_empty() { &matches } else { &active };
            if candidates.len() != 1 || candidates[0].get("unshown").is_some() {
                continue;
            }
            if let Some(id) = parse_layout_node_id(&candidates[0]["id"]) {
                if seen_ids.insert(id) {
                    ids.push(id);
                }
            }
        }
        let clock = self.host.now();
        let _ = self.boxes();
        let (generation, epoch, incarnation) = self.snapshot_tags();
        if tree_tags != (Some(generation), Some(epoch), Some(incarnation)) {
            return error("layout snapshot spanned a commit during inspection");
        }
        if let Err(err) = self.ensure_display_shows(epoch) {
            return err;
        }
        let mut s = String::new();
        self.write_layout_header(clock, &mut s);
        let _ = write!(
            s,
            ",\"generation\":{generation},\"epoch\":{epoch},\"incarnation\":{incarnation},\"tree\":"
        );
        s.push_str(&serde_json::to_string(nodes).unwrap_or_else(|_| "[]".into()));
        s.push_str(",\"ids\":");
        s.push_str(&serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()));
        s.push_str(",\"details\":[");
        for (i, &id) in ids.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            match self.node_detail_json(id, include_plan, clock) {
                Ok(detail) | Err(detail) => s.push_str(&detail),
            }
        }
        debug_assert_eq!(self.snapshot_tags(), (generation, epoch, incarnation));
        debug_assert!(self.display.shows_epoch(epoch));
        s.push_str("]}");
        s
    }

    /// The agent's `layout`: every node's box in the viewport (scroll
    /// folded in), scroll containers with their offsets, by id. With a
    /// `node`, the runner's explanation of that node (LLP 1035.002 D1) plus
    /// what a painter knows — its painted box and a 1:1 capture; no window,
    /// no screen, nothing mounted, and the reply says so rather than
    /// guessing.
    pub fn layout_json(&mut self, node: Option<u32>, include_plan: bool) -> String {
        let clock = self.host.now();
        self.boxes();
        let mut boxes: Vec<PaintedBox> = self.resolved_boxes();
        boxes.sort_by_key(|b| b.id);
        let mut s = String::new();
        self.write_layout_header(clock, &mut s);
        s.push_str(",\"nodes\":[");
        let limits = self.collection_scroll_limits();
        for (i, b) in boxes.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                "{{\"id\":{},\"x\":{},\"y\":{},\"w\":{},\"h\":{}",
                b.id,
                num(r2(b.rect.0)),
                num(r2(b.rect.1)),
                num(r2(b.rect.2)),
                num(r2(b.rect.3))
            );
            if let Some((sx, sy)) = b.scroll {
                let (rx, ry) = self.scroll_range(b.id, &limits);
                let _ = write!(
                    s,
                    ",\"sx\":{},\"sy\":{},\"rx\":{},\"ry\":{}",
                    num(r2(sx)),
                    num(r2(sy)),
                    num(r2(rx)),
                    num(r2(ry))
                );
                self.zoom_layout(b.id, &mut s);
            }
            s.push('}');
        }
        s.push(']');
        self.status_bar_layout(&mut s);
        if let Some(id) = node {
            let detail = match self.node_detail_json(id, include_plan, clock) {
                Ok(detail) => detail,
                Err(err) => return err,
            };
            s.push_str(",\"node\":");
            s.push_str(&detail);
        }
        s.push('}');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_targets_snapshot_matches_single_targeted_details_and_refuses_malformed() {
        let plan = contract::compile(
            "component App\n  view\n    column padding=\"20px\"\n      box testId=\"row-at\" width=120 height=40\n        button \"Row\" testId=\"row\" width=120 height=40\n      text \"Hi\" testId=\"label\"\n      box testId=\"dup\" width=10 height=10\n      box testId=\"dup\" width=20 height=10\n",
        )
        .unwrap();
        let (mut p, _) = Presenter::boot_with(
            &plan.encode(),
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        let tree: serde_json::Value =
            serde_json::from_str(&crate::agent::handle(&mut p, r#"{"op":"tree"}"#)).unwrap();
        let id_of = |name: &str| {
            tree["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["props"]["testId"] == name)
                .unwrap()["id"]
                .as_u64()
                .unwrap()
        };
        let row = id_of("row");
        let marker = id_of("row-at");
        let label = id_of("label");
        let single_row: serde_json::Value = serde_json::from_str(&crate::agent::handle(
            &mut p,
            &format!(r#"{{"op":"layout","id":{row}}}"#),
        ))
        .unwrap();
        let single_label: serde_json::Value = serde_json::from_str(&crate::agent::handle(
            &mut p,
            &format!(r#"{{"op":"layout","id":{label}}}"#),
        ))
        .unwrap();
        let by_target: serde_json::Value = serde_json::from_str(&crate::agent::handle(
            &mut p,
            r#"{"op":"layout","targets":["row","row-at","label","dup","missing","row"]}"#,
        ))
        .unwrap();
        assert!(by_target.get("nodes").is_none());
        for key in ["generation", "epoch", "incarnation"] {
            assert_eq!(
                by_target[key], tree[key],
                "by_target.{key} must match tree.{key}"
            );
            for d in by_target["details"].as_array().unwrap() {
                assert_eq!(
                    d[key], by_target[key],
                    "by_target detail.{key} must match reply.{key}"
                );
            }
        }
        assert_eq!(by_target["ids"], serde_json::json!([row, marker, label]));
        assert_eq!(by_target["details"][0], single_row["node"]);
        assert_eq!(by_target["details"][1]["id"], marker);
        assert_eq!(by_target["details"][1]["props"]["testId"], "row-at");
        assert_eq!(by_target["details"][2], single_label["node"]);
        assert_eq!(by_target["tree"], tree["nodes"]);
        let over_targets: Vec<&str> = vec!["row"; 65];
        for bad in [
            r#"{"op":"layout","targets":[1e400]}"#.to_string(),
            r#"{"targets":[1e400],"op":"layout"}"#.to_string(),
            r#"{"op":"layout","targets":[1,}"#.to_string(),
            format!(r#"{{"op":"layout","id":{row},"world":true,"targets":[1e400]}}"#),
            r#"{"op":"layout","targets":[]}"#.to_string(),
            format!(r#"{{"op":"layout","id":{row},"targets":["row"],"world":true}}"#),
            r#"{"op":"layout","targets":["row"],"entity":"hero"}"#.to_string(),
            r#"{"op":"layout","targets":["row"],"agree":false}"#.to_string(),
            r#"{"op":"layout","targets":["row"],"native":false}"#.to_string(),
            r#"{"op":"layout","targets":[1]}"#.to_string(),
            serde_json::json!({"op":"layout","targets":over_targets}).to_string(),
            format!(r#"{{"op":"layout","id":{row},"agree":true,"world":true}}"#),
            format!(r#"{{"op":"layout","id":{row},"native":{{}},"world":true}}"#),
        ] {
            let reply: serde_json::Value =
                serde_json::from_str(&crate::agent::handle(&mut p, &bad)).unwrap();
            assert_eq!(reply["malformed"], true, "{bad} -> {reply}");
            assert!(reply.get("nodes").is_none(), "{bad} -> {reply}");
            assert!(reply.get("refused").is_none(), "{bad} -> {reply}");
        }
    }

    #[test]
    fn layout_targets_refuse_unacknowledged_commit_while_targeted_layout_reads_acknowledged_boxes()
    {
        let plan = contract::compile(
            "component App\n  state swapped = false\n  action swap\n    swapped = !swapped\n  view\n    column\n      button press=swap testId=\"swap\"\n        text \"Swap\"\n      box testId=\"marker\" position=\"absolute\" left=0 top=20 width=120 height=40\n      box testId=\"marker-at\" position=\"absolute\" left=0 top=20 width=120 height=40\n      box testId=(swapped ? \"old-row\" : \"row\") position=\"absolute\" left=0 top=40 width=120 height=40\n      box testId=(swapped ? \"row\" : \"other\") position=\"absolute\" left=0 top=(swapped ? 180 : 100) width=120 height=40\n",
        )
        .unwrap();
        let (mut p, _) = Presenter::boot_with(
            &plan.encode(),
            (),
            (320.0, 240.0),
            1.0,
            std::path::PathBuf::new(),
            PainterChoice::Cpu,
        )
        .unwrap();
        let tree: serde_json::Value =
            serde_json::from_str(&crate::agent::handle_for_window(&mut p, r#"{"op":"tree"}"#))
                .unwrap();
        let id_of = |name: &str| {
            tree["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["props"]["testId"] == name)
                .unwrap()["id"]
                .as_u64()
                .unwrap()
        };
        let swap = id_of("swap");
        let marker = id_of("marker");
        let marker_at = id_of("marker-at");
        let first = id_of("row");
        let second = id_of("other");
        let assert_refused = |p: &mut Presenter<()>, req: &str| {
            let reply: serde_json::Value =
                serde_json::from_str(&crate::agent::handle_for_window(p, req)).unwrap();
            assert!(reply["error"].is_string(), "{req} -> {reply}");
            assert!(reply.get("malformed").is_none(), "{req} -> {reply}");
            assert!(reply.get("details").is_none(), "{req} -> {reply}");
        };

        // Attached display before first acknowledgement: target snapshots refuse rather than read empty boxes.
        let initial = p.display_frame().unwrap();
        assert_refused(&mut p, r#"{"op":"layout","targets":["row"]}"#);
        assert!(p.display_complete(&initial));

        let rest_targets: serde_json::Value = serde_json::from_str(
            &crate::agent::handle_for_window(&mut p, r#"{"op":"layout","targets":["row"]}"#),
        )
        .unwrap();
        assert_eq!(rest_targets["ids"], serde_json::json!([first]));
        assert_eq!(rest_targets["details"][0]["space"]["viewport"]["y"], 40.0);

        // Commit the swap without acknowledging the next display frame: the runner now maps
        // `row` to `second` at top 180, while `boxes()` still holds the acknowledged top 100.
        let tap: serde_json::Value = serde_json::from_str(&crate::agent::handle_for_window(
            &mut p,
            &format!(r#"{{"op":"tap","id":{swap}}}"#),
        ))
        .unwrap();
        assert!(tap.get("error").is_none(), "{tap}");

        // Targeted `layout <id>` on unchanged nodes still returns their acknowledged boxes (so ordinary
        // `expect layout "marker" top == layout "marker-at" top` keeps passing), while `targets` refuses.
        for id in [marker, marker_at] {
            let single: serde_json::Value = serde_json::from_str(&crate::agent::handle_for_window(
                &mut p,
                &format!(r#"{{"op":"layout","id":{id}}}"#),
            ))
            .unwrap();
            assert!(single.get("error").is_none(), "{single}");
            assert_eq!(single["node"]["space"]["viewport"]["y"], 20.0);
        }

        assert_refused(&mut p, r#"{"op":"layout","targets":["row"]}"#);
        assert_refused(&mut p, r#"{"op":"layout","targets":["marker"]}"#);

        // Submitting the frame without acknowledging it must still refuse `targets`.
        let swapped_frame = p.display_frame().unwrap();
        assert_refused(&mut p, r#"{"op":"layout","targets":["row"]}"#);

        // Once the display acknowledges the swapped frame, `targets` returns top 180 at the new epoch.
        assert!(p.display_complete(&swapped_frame));
        let expected_epoch = p.host.kernel().epoch();
        let after_targets: serde_json::Value = serde_json::from_str(
            &crate::agent::handle_for_window(&mut p, r#"{"op":"layout","targets":["row"]}"#),
        )
        .unwrap();
        assert!(after_targets.get("error").is_none(), "{after_targets}");
        assert_eq!(after_targets["epoch"], expected_epoch);
        assert_eq!(after_targets["ids"], serde_json::json!([second]));
        assert_eq!(after_targets["details"][0]["id"], second);
        assert_eq!(after_targets["details"][0]["space"]["viewport"]["y"], 180.0);
    }

    #[test]
    fn windowed_layout_reports_full_window_capture_under_keyboard_shrink_and_bar_insets() {
        for (fit, bars, keyboard, want_vp, want_cap) in [
            (
                r#"viewport-fit="cover""#,
                [24., 0., 24., 0.],
                [0., 0., 299., 0.],
                (390., 545.),
                (0., 0., 390., 844.),
            ),
            (
                "",
                [36., 0., 24., 0.],
                [0., 0., 299., 0.],
                (390., 509.),
                (0., 36., 390., 844.),
            ),
        ] {
            let source = format!(
                r#"component App
  view
    column {fit} width="100%" height="100%"
      text "Hi"
"#
            );
            let (mut p, error) = Presenter::boot_with(
                &crate::test_plan(&source),
                (),
                (390., 844.),
                1.,
                std::path::PathBuf::new(),
                PainterChoice::Cpu,
            )
            .unwrap();
            assert!(error.is_none(), "{error:?}");
            assert!(p
                .set_window(crate::presenter::Window {
                    size: (390., 844.),
                    bars,
                    keyboard,
                    ..Default::default()
                })
                .is_none());
            let reply: serde_json::Value =
                serde_json::from_str(&p.layout_json(None, false)).unwrap();
            assert_eq!(
                (
                    reply["viewport"]["w"].as_f64(),
                    reply["viewport"]["h"].as_f64()
                ),
                (Some(want_vp.0), Some(want_vp.1)),
                "{fit}: {reply}"
            );
            assert_eq!(
                (
                    reply["capture"]["x"].as_f64(),
                    reply["capture"]["y"].as_f64(),
                    reply["capture"]["w"].as_f64(),
                    reply["capture"]["h"].as_f64(),
                ),
                (
                    Some(want_cap.0),
                    Some(want_cap.1),
                    Some(want_cap.2),
                    Some(want_cap.3),
                ),
                "{fit}: {reply}"
            );
        }
    }
}
