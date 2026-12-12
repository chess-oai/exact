//! The batch: what the presenter applies, as JSON built by hand (the shape
//! is nine op kinds and a handful of strings).
//!
//! @ref LLP 1008 §1

use std::fmt::Write as _;

#[path = "batch_bin.rs"]
mod bin;
#[path = "batch_ops.rs"]
mod ops;
pub use bin::bind_binary_wire;
pub(crate) use bin::{
    bind_wire_mode_only, is_binary_wire, mark_wait_continue, peek_binary_wire, put_binary_wire,
    take_binary_wire, write_timer_schedule_json, BinaryWireGuard, BIN_MARKER,
};
use ops::OpsBuf;

use crate::style::push_int;

/// What `fieldContent` says, in the node's own space: a native text
/// control's editor inside its chrome (LLP 1104 D5), or a box's CSS content
/// box with the padding layout resolved (top, right, bottom, left), which
/// the presenter places content and insets by. A native button's side its
/// author left unsaid is `None` (JSON `null`): UIKit's own inset stays there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ContentBox {
    pub(crate) rect: exact_kernel::Frame,
    pub(crate) padding: Option<[Option<f32>; 4]>,
}

/// A JSON writer for one batch.
#[derive(Debug, Default)]
pub struct Batch {
    /// Deferred store read and data activation still need a retry (LLP 1126.001 WP12).
    pub store_status: Option<(bool, bool)>,
    pub(crate) ops: OpsBuf,
    /// The first frame updates the native views left by the previous runner.
    pub(crate) replaces_tree: bool,
    /// The views this batch creates: each starts at its presentation's identity (`Host::present`).
    created: exact_kernel::id::IdSet<u32>,
    /// The properties this batch presents of a view it creates: one
    /// presented away from identity is no longer at it.
    presented_new: exact_kernel::id::IdMap<u32, Vec<&'static str>>,
    /// What moves changes place or size (`Engine::spatial`): the display
    /// link asks for the panel's full rate (LLP 1061 D4).
    pub spatial: bool,
    /// A frame task wants each display frame (LLP 1073 D5): the display link runs and each tick is `exact_frame`.
    pub frames: bool,
    /// The lists whose rows the layout after a runner commit moved, `"rides":[…]`:
    /// each of their rows moves from where it showed (`Host::emit_rides`).
    pub rides: Vec<u32>,
    /// The display link runs only for the present of the page's first
    /// picture, on a page with no canvas (`motion` with nothing animating or
    /// held for a frame, LLP 1069.000 D2 r7): that tick sets
    /// `exactPage().presented` as `set_page` sets the page's other facts.
    pub present_only: bool,
    /// Pending timer observation deadlines and held kinds (LLP 1147).
    pub waits: Option<exact_runner::Waits>,
    /// Independent platform timer instances, including an empty cancellation list.
    pub native_timers: Option<Vec<exact_runner::NativeTimer>>,
    /// The kernel transactions this batch carries, `"seq":[first,last]`,
    /// when the runner measures (LLP 1079 D3): the frame sampler's join.
    pub seq: Option<(u64, u64)>,
    /// Failure lines for the platform log, each carried once (LLP 1142 D4).
    pub alerts: Vec<String>,
    /// The latest overrun for the session's development overlay.
    pub budget_warning: Option<String>,
    /// Other journal lines for the platform log at a lower level (LLP 1143).
    pub journal: Vec<String>,
    /// A 2D canvas asked for another frame (LLP 1056 D5).
    canvas: bool,
    /// A canvas draw is owed to a turn of its own (LLP 1072 §8.5).
    canvas_owed: bool,
    /// A control's viewless contents changed (a native button's face, a
    /// select's options), which put no op on any view: the presenter
    /// configures its controls (LLP 1069.011 §9).
    pub controls: bool,
    /// Whether the batch used provisional field chrome; presenters count these batches.
    pub layout_provisional: bool,
    /// The call changed nothing: the host sends what it carried again (LLP 1123 D2).
    pub refused: bool,
    /// Image handles a 2D canvas asked for (LLP 1056 D9): the presenter
    /// decodes each and answers `exact_canvas_image`.
    images: Vec<String>,
    /// Image handles no mounted canvas's latest draw asks for: the
    /// presenter lets each go, decoded, failed or loading.
    dropped_images: Vec<String>,
    /// The root font size or the window's modes moved (`Host::facts_moved`).
    pub facts: bool,
    /// A timer's continuation an advance released is still out
    /// (`Runner::data_timer_landing`): the agent's jump waits for its reply.
    pub landing: bool,
    /// The runner yielded this batch so the host applies it before running a
    /// change action that became due (`Advanced::needs_apply`).
    pub needs_apply: bool,
    /// A shared write landed. Other sessions refresh (LLP 1030.004 D2).
    pub stored: bool,
    /// The window's restorable slots as JSON, at boot and whenever they change.
    pub window_state: Option<String>,
    /// Topics this batch's durable writes announced to other sessions (LLP 1030.004 D2).
    pub announced: Vec<String>,
    /// Whether a displayed element holds the wake lock, when that changed (`Host::wakelock_moved`, LLP 1125 D11).
    pub wakelock: Option<bool>,
    /// The session's orientation lock, JSON, when it changed (`Host::orientation_moved`, LLP 1133.029 D3).
    pub orientationlock: Option<String>,
    /// Whether the app must finish work an answer started, when that changed (`Host::finish_moved`).
    pub must_finish: Option<bool>,
    /// Whether any mounted element holds warm OTA replacement (`Host::delivery_hold_moved`).
    pub delivery_hold: Option<bool>,
    /// Every navigation root's tabs, a JSON array, when they changed (`Host::navigation_shapes`, LLP 1115.001 D11).
    pub root_tabs: Option<String>,
    /// Each changed UIKit tablist or radio group control, as the kernel decides it (`Kernel::take_apple_groups`).
    pub segment_groups: Option<String>,
    /// Each Mac route’s full-height trailing aside, when those panes change.
    pub route_inspectors: Option<String>,
    /// Geometry `present` ops written to this batch, to replay after a provisional withhold.
    geometry_presents: Vec<(u32, &'static str)>,
}

pub use exact_runner::json::quote;

/// A reply whose batch must receive presenter work before it is wrapped.
pub struct WrappedBatch {
    pub(crate) batch: String,
    fields: String,
}

impl WrappedBatch {
    pub(crate) fn new(fields: impl Into<String>, batch: String) -> Self {
        Self {
            batch,
            fields: fields.into(),
        }
    }

    /// Serialize the reply with its batch under `batch`.
    pub fn finish(self) -> String {
        format!("{{{},\"batch\":{}}}", self.fields, self.batch)
    }
}

fn string_map_iter<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>, out: &mut String) {
    out.push('{');
    for (i, (k, v)) in pairs.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote(k, out);
        out.push(':');
        quote(v, out);
    }
    out.push('}');
}

fn string_list(items: &[&str], out: &mut String) {
    out.push('[');
    for (i, s) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        quote(s, out);
    }
    out.push(']');
}

/// An omitted box's hit region: the presented child its descendants start
/// before, its frame, its id, and the presented child after its descendants.
pub(crate) type HitRegion = (Option<u32>, [f32; 4], u32, Option<u32>);

fn id_list(ids: &[u32], out: &mut String) {
    out.push('[');
    for (i, c) in ids.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_int(out, i64::from(*c));
    }
    out.push(']');
}

fn push_rect(r: [f32; 4], out: &mut String) {
    out.push('[');
    for (i, &v) in r.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        crate::style::push_num(out, v);
    }
    out.push(']');
}

fn push_opt_id(id: Option<u32>, out: &mut String) {
    if let Some(v) = id {
        push_int(out, i64::from(v));
    } else {
        out.push_str("null");
    }
}

impl Batch {
    pub(crate) fn layout_promote(
        &mut self,
        id: u32,
        parent: u32,
        frame: [f32; 4],
        children: &[(u32, [f32; 4])],
        keep: &[u32],
    ) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_layout_promote(id, parent, frame, children, keep);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"layoutPromote\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"parent\":");
            push_int(s, i64::from(parent));
            s.push_str(",\"frame\":");
            push_rect(frame, s);
            s.push_str(",\"children\":[");
            for (i, &(cid, rect)) in children.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push('[');
                push_int(s, i64::from(cid));
                s.push(',');
                push_rect(rect, s);
                s.push(']');
            }
            s.push_str("],\"keep\":");
            id_list(keep, s);
            s.push('}');
        });
    }

    /// Omitted boxes destroyed: their hit regions leave `id`'s, and a contact
    /// one holds ends. Not geometry, so a withheld layout keeps it.
    pub(crate) fn layout_hits_withdrawn(&mut self, id: u32, ids: &[u32]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_layout_hits_withdrawn(id, ids);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"layoutHitsWithdrawn\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"ids\":");
            id_list(ids, s);
            s.push('}');
        });
    }

    pub(crate) fn layout_hits(&mut self, id: u32, boxes: &[HitRegion]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_layout_hits(id, boxes);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"layoutHits\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"boxes\":[");
            for (i, &(before, rect, hit_id, end)) in boxes.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push('[');
                push_opt_id(before, s);
                s.push(',');
                push_rect(rect, s);
                s.push(',');
                push_int(s, i64::from(hit_id));
                s.push(',');
                push_opt_id(end, s);
                s.push(']');
            }
            s.push_str("]}");
        });
    }

    /// @ref LLP 1095 D4 — the roles the app's theme replaces, by the
    /// schema's name, each with the colour that replaces it as a style row
    /// sends one; sent at boot, an empty table clearing the last plan's. A
    /// surface the platform draws (a grouped list's ground, a bar's title)
    /// colours itself from it where it would read the role.
    pub fn roles(&mut self, entries: &[(&str, String)]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_roles(entries);
            return;
        }
        let mut s = String::from("{\"op\":\"roles\",\"roles\":{");
        for (i, (name, colour)) in entries.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            quote(name, &mut s);
            s.push(':');
            s.push_str(colour);
        }
        s.push_str("}}");
        self.ops.push(s);
    }

    /// The resolved strings table owns the document's language and direction.
    pub fn language(&mut self, lang: &str, dir: &str) {
        let mut s = String::from("{\"op\":\"language\",\"lang\":");
        quote(lang, &mut s);
        s.push_str(",\"dir\":");
        quote(dir, &mut s);
        s.push('}');
        self.ops.push(s);
    }

    /// A node's published box (`ContentBox`), or an explicit clear; `cell`
    /// when the field is a grouped list row's content, which iOS draws
    /// borderless in its cell (LLP 1116.005 D2).
    pub(crate) fn field_content(&mut self, id: u32, content: Option<ContentBox>, cell: bool) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_field_content(id, content, cell);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"fieldContent\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"rect\":");
            match content {
                None => s.push_str("null"),
                Some(c) => {
                    let r = c.rect;
                    push_rect([r.x, r.y, r.width, r.height], s);
                    if let Some(sides) = c.padding {
                        s.push_str(",\"padding\":[");
                        for (i, p) in sides.into_iter().enumerate() {
                            if i > 0 {
                                s.push(',');
                            }
                            match p {
                                Some(v) => crate::style::push_num(s, v),
                                None => s.push_str("null"),
                            }
                        }
                        s.push(']');
                    }
                    if cell {
                        s.push_str(",\"cell\":true");
                    }
                }
            }
            s.push('}');
        });
    }

    /// One paragraph's complete inline identity/style table, replacing its old runs.
    pub fn paragraph(&mut self, id: u32, runs: &str) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_paragraph(id, runs);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"paragraph\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"runs\":");
            s.push_str(runs);
            s.push('}');
        });
    }

    /// Encode a textual descendant without allocating a native view operation.
    /// `opacity` is its presented opacity times its enclosing runs': a run
    /// has no layer, so its paragraph multiplies it into the run's paint.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn inline_run(
        out: &mut String,
        id: u32,
        parent: u32,
        props: &exact_kernel::SortedMap<&'static str, String>,
        style: &str,
        handlers: &[&str],
        paints: bool,
        opacity: f64,
    ) {
        out.push_str("{\"id\":");
        push_int(out, i64::from(id));
        out.push_str(",\"parent\":");
        push_int(out, i64::from(parent));
        out.push_str(if paints {
            ",\"paint\":true,\"props\":"
        } else {
            ",\"paint\":false,\"props\":"
        });
        string_map_iter(props.iter().map(|(k, v)| (*k, v.as_str())), out);
        out.push_str(",\"style\":");
        out.push_str(style);
        out.push_str(",\"handlers\":");
        string_list(handlers, out);
        if opacity != 1.0 {
            // The row is an `f32`: its shortest form, `0.3`, not `0.30000001…`.
            let _ = write!(out, ",\"opacity\":{}", opacity as f32);
        }
        out.push('}');
    }

    /// @ref LLP 1043.000 §3 D4 — empty geometry clears a former flow.
    pub fn flow(&mut self, id: u32, shapes: &[exact_kernel::FlowShape]) {
        let mut s = format!("{{\"op\":\"flow\",\"id\":{id},\"shapes\":[");
        for (i, shape) in shapes.iter().enumerate() {
            if i != 0 {
                s.push(',');
            }
            shape.write_json(&mut s);
        }
        s.push_str("]}");
        self.ops.push(s);
    }

    /// The caller has preflighted source/structural/wire bounds. Allocate the
    /// staging vector before encoding; appending moves complete ops only.
    pub(crate) fn staging(ops: usize) -> Result<Self, String> {
        let mut out = Self::new();
        out.ops.try_reserve_ops(ops)?;
        Ok(out)
    }
    pub(crate) fn append_checked(&mut self, other: Self, max: usize) -> Result<(), String> {
        self.ops.append_checked(other.ops, max)?;
        self.geometry_presents.extend(other.geometry_presents);
        Ok(())
    }
    pub(crate) fn region(&mut self, json: &str) {
        self.ops.push(json);
    }
    pub(crate) fn transform_drag(
        &mut self,
        view: u32,
        runtime: u64,
        handle: exact_kernel::NodeKey,
        binding: Option<[(exact_kernel::NodeKey, u32); 2]>,
        axis: &str,
    ) {
        use exact_kernel::motion::motion_node;
        let id = |i: usize| binding.map_or("null".into(), |b| b[i].1.to_string());
        let key =
            |i: usize| binding.map_or("null".into(), |b| format!("\"{}\"", motion_node(b[i].0)));
        self.ops.push(format!("{{\"op\":\"transform-drag\",\"id\":{view},\"runtime\":\"{runtime}\",\"handleKey\":\"{}\",\"target\":{},\"targetKey\":{},\"clip\":{},\"clipKey\":{},\"axis\":\"{axis}\"}}",motion_node(handle),id(0),key(0),id(1),key(1)));
    }

    pub(crate) fn retire_transform_token(
        &mut self,
        view: u32,
        runtime: u64,
        token: exact_motion::HoldToken,
    ) {
        self.ops.push(format!("{{\"op\":\"retire-motion\",\"id\":{view},\"property\":\"{}\",\"runtime\":\"{runtime}\",\"token\":\"{}\"}}",token.property().name(),token.serial()));
    }

    /// A new native presentation hold. Its serial is a decimal string, never a JSON float.
    pub fn hold(&mut self, token: u64, x: f64, y: f64) {
        self.ops.push(format!(
            "{{\"op\":\"hold\",\"token\":\"{token}\",\"x\":{x},\"y\":{y}}}"
        ));
    }

    /// One Arrange contact's state (LLP 1041 §8.5): its reorder serial as a
    /// decimal string, the List and lifted wrapper views (0 once gone), and
    /// `active`, `settling`, `finished` or `refused`.
    /// A grouped session's `reorder` op, built whole (`arrange_group.rs`).
    pub(crate) fn push_op(&mut self, op: String) {
        self.ops.push(op);
    }
    pub(crate) fn reorder(&mut self, token: u64, ids: (u32, u32), phase: &str, dispatched: bool) {
        self.ops.push(format!("{{\"op\":\"reorder\",\"token\":\"{token}\",\"list\":{},\"wrapper\":{},\"phase\":\"{phase}\",\"dispatched\":{dispatched}}}", ids.0, ids.1));
    }

    /// An authored header's resolved binding, with exact generational keys.
    pub fn height_drag(&mut self, id: u32, handle_key: u64, target: Option<(u32, u64)>) {
        let (target, target_key) = target.map_or_else(
            || ("null".into(), "null".into()),
            |(id, key)| (id.to_string(), format!("\"{key}\"")),
        );
        self.ops.push(format!("{{\"op\":\"height-drag\",\"id\":{id},\"target\":{target},\"handleKey\":\"{handle_key}\",\"targetKey\":{target_key}}}"));
    }

    /// Empty.
    pub fn new() -> Batch {
        Batch::default()
    }

    /// Empty JSON-mode batch (for error replies whose JSON text is spliced).
    pub(crate) fn new_json() -> Batch {
        Batch {
            ops: OpsBuf::new_json(),
            ..Batch::default()
        }
    }

    /// @ref LLP 1038 D7 — one coalesced router change beside commands; its
    /// `url` carries the visit's fragment, `scroll` asks for the scroll to it
    /// (LLP 1153 D5), and `external` says the route table admits an
    /// external entry there unchanged (LLP 1133.004 §9 P5).
    pub fn router(&mut self, revision: u64, change: Option<&exact_runner::RouterChange>) {
        let mut s = format!("{{\"op\":\"router\",\"revision\":\"{revision}\"");
        let Some(change) = change else {
            s.push('}');
            self.ops.push(s);
            return;
        };
        let _ = write!(s, ",\"top\":{},\"url\":", change.top);
        quote(&change.location(), &mut s);
        if change.external {
            s.push_str(",\"external\":true");
        }
        s.push_str(",\"fragment\":");
        quote(&change.fragment, &mut s);
        s.push_str(if change.scroll {
            ",\"scroll\":true"
        } else {
            ",\"scroll\":false"
        });
        s.push_str(",\"activation\":");
        s.push_str(&change.activation.to_string());
        s.push_str(",\"removed\":[");
        for (i, id) in change.removed.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "{id}");
        }
        // The route pattern and params name the screen in navigation metrics.
        s.push_str("],\"pattern\":");
        quote(&change.pattern, &mut s);
        s.push_str(",\"params\":{");
        for (i, (k, v)) in change.params.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            quote(k, &mut s);
            s.push(':');
            quote(v, &mut s);
        }
        // Work that fell due made it: the program's navigation, even in an input's batch.
        s.push_str(if change.due { "},\"due\":true}" } else { "}}" });
        self.ops.push(s);
    }

    /// Whether nothing was recorded.
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    pub(crate) fn repeatable(&self) -> bool {
        self.ops.is_empty()
            && self.images.is_empty()
            && self.seq.is_none()
            && self.alerts.is_empty()
            && self.budget_warning.is_none()
            && self.journal.is_empty()
            && self.announced.is_empty()
            && self.store_status.is_none()
            && !self.controls
            && !self.layout_provisional
            && !self.facts
            && self.window_state.is_none()
            && !self.stored
            && self.wakelock.is_none()
            && self.orientationlock.is_none()
            && self.must_finish.is_none()
            && self.delivery_hold.is_none()
            && self.root_tabs.is_none()
            && self.segment_groups.is_none()
            && self.route_inspectors.is_none()
    }

    /// Publish collection snapshots or changes to a split table's section index.
    pub fn collections(&mut self, field: &'static str, records: &str) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_collections(field, records);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"collections\",\"");
            s.push_str(field);
            s.push_str("\":");
            s.push_str(records);
            s.push('}');
        });
    }

    pub(crate) fn is_binary(&self) -> bool {
        matches!(self.ops, OpsBuf::Binary(_))
    }

    pub(crate) fn collections_bin(&mut self, snaps: &[exact_runner::CollectionSnapshot]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_collections_bin(snaps);
        }
    }

    /// `{"op":"create","id":…,"kind":…,"props":{…},"style":{…},"handlers":[…]}`;
    /// `style` is a JSON object (`style::style_json`).
    pub fn create(
        &mut self,
        id: u32,
        kind: &str,
        props: &[(&str, String)],
        style: &str,
        handlers: &[&str],
    ) {
        self.create_iter(
            id,
            kind,
            props.iter().map(|(k, v)| (*k, v.as_str())),
            style,
            handlers,
        );
    }

    pub(crate) fn create_iter<'a>(
        &mut self,
        id: u32,
        kind: &str,
        props: impl IntoIterator<Item = (&'a str, &'a str)>,
        style: &str,
        handlers: &[&str],
    ) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_create(id, kind, props, style, handlers);
            self.created.insert(id);
            return;
        }
        self.ops.write_with(|s| {
            s.reserve(64 + kind.len() + style.len());
            s.push_str("{\"op\":\"create\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"kind\":");
            quote(kind, s);
            s.push_str(",\"props\":");
            string_map_iter(props, s);
            s.push_str(",\"style\":");
            s.push_str(style);
            s.push_str(",\"handlers\":");
            string_list(handlers, s);
            s.push('}');
        });
        self.created.insert(id);
    }

    /// Whether this batch creates `id`.
    pub fn creates(&self, id: u32) -> bool {
        self.created.contains(&id)
    }

    /// Whether the presenter shows `id`'s `property` at its identity
    /// unless this batch presents it: the batch creates the view and has
    /// presented none of that property yet. A batch can present twice (a
    /// commit, then a `resize` round's), and a view the first presented
    /// away from identity stays there until a `present` says otherwise.
    pub fn at_identity(&self, id: u32, property: &str) -> bool {
        self.created.contains(&id)
            && !self
                .presented_new
                .get(&id)
                .is_some_and(|p| p.contains(&property))
    }

    fn note_present(&mut self, id: u32, property: &'static str) {
        if matches!(property, "translate" | "scale" | "rotate" | "layout") {
            self.geometry_presents.push((id, property));
        }
        if self.created.contains(&id) {
            let p = self.presented_new.entry(id).or_default();
            if !p.contains(&property) {
                p.push(property);
            }
        }
    }

    pub(crate) fn take_geometry_presents(&mut self) -> Vec<(u32, &'static str)> {
        std::mem::take(&mut self.geometry_presents)
    }

    /// `{"op":"props","id":…,"set":{…},"clear":[…]}`.
    pub fn props(&mut self, id: u32, set: &[(&str, String)], clear: &[&str]) {
        self.props_iter(id, set.iter().map(|(k, v)| (*k, v.as_str())), clear);
    }

    pub(crate) fn props_iter<'a>(
        &mut self,
        id: u32,
        set: impl IntoIterator<Item = (&'a str, &'a str)>,
        clear: &[&str],
    ) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_props(id, set, clear);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"props\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"set\":");
            string_map_iter(set, s);
            s.push_str(",\"clear\":");
            string_list(clear, s);
            s.push('}');
        });
    }

    /// `{"op":"style","id":…,"style":{…}}` — the whole dictionary.
    pub fn style(&mut self, id: u32, style: &str) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_style(id, style);
            return;
        }
        self.ops.write_with(|s| {
            s.reserve(32 + style.len());
            s.push_str("{\"op\":\"style\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"style\":");
            s.push_str(style);
            s.push('}');
        });
    }

    /// `{"op":"children","id":…,"ids":[…]}`.
    pub fn children(&mut self, id: u32, ids: &[u32]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_children(id, ids);
            return;
        }
        self.ops.write_with(|s| {
            s.reserve(32 + 8 * ids.len());
            s.push_str("{\"op\":\"children\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"ids\":");
            id_list(ids, s);
            s.push('}');
        });
    }

    /// Takes out the layout geometry, and the motion samples unless
    /// `keep_motion` (`Host::write`).
    pub(crate) fn withhold(&mut self, keep_motion: bool) {
        self.ops.withhold(keep_motion);
    }

    /// A 2D canvas's stamped lists (LLP 1056 D4), in order, for the Core
    /// Graphics replayer: `[address, length]` pairs the reader copies out
    /// as it decodes the batch (the host keeps them alive until then). `fresh` starts a new bitmap at `w`×`h`;
    /// the presenter shows it at the view's content box;
    /// `p3` and `float16` are its getContext settings (LLP 1100 D12a).
    pub fn canvas2d(&mut self, c: &exact_runner::CanvasList) {
        let mut s = String::new();
        let _ = write!(
            s,
            "{{\"op\":\"canvas2d\",\"id\":{},\"lifetime\":{},\"generation\":{},\"seq\":{},\"fresh\":{},\"w\":{},\"h\":{},\"scale\":{},\"stretch\":{},\"animating\":{},\"p3\":{},\"float16\":{},\"lists\":[",
            c.view, c.lifetime, c.generation, c.seq, c.fresh, c.pixel_width, c.pixel_height, c.scale, c.stretch, c.animating, c.settings.p3, c.settings.float16
        );
        for (i, l) in c.lists.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = write!(s, "[{},{}]", l.as_ptr() as usize, l.len());
        }
        s.push_str("]}");
        self.ops.push(s);
    }

    /// Whether a 2D canvas wants the next display frame (LLP 1056 D5).
    pub fn canvas_frames(&mut self, wants: bool) {
        self.canvas = wants;
    }

    /// Whether a deferred canvas draw is owed (`exact_canvas_draw`, LLP
    /// 1072 §8.5).
    pub fn canvas_owed(&mut self, owed: bool) {
        self.canvas_owed = owed;
    }

    /// Image handles for the presenter to decode (LLP 1056 D9).
    pub fn canvas_images(&mut self, srcs: Vec<String>) {
        self.images.extend(srcs);
    }

    /// Image handles for the presenter to let go.
    pub fn canvas_images_dropped(&mut self, srcs: Vec<String>) {
        self.dropped_images.extend(srcs);
    }

    /// A canvas binding, preserving positional values or authored argument names.
    pub fn surface(&mut self, update: &exact_runner::SurfaceUpdate) {
        let mut s = String::new();
        let _ = write!(s, "{{\"op\":\"surface\",\"id\":{},\"name\":", update.view);
        quote(&update.name, &mut s);
        s.push_str(",\"values\":");
        s.push_str(&update.arguments_json());
        s.push('}');
        self.ops.push(s);
    }

    /// `{"op":"auth","ticket":N,"url":…,"callback":…,"ephemeral":…}`: open
    /// an authentication session (LLP 1069.006 D3). The `state` stays in
    /// Rust, which checks the completion.
    pub fn auth(&mut self, ticket: u64, session: &exact_runner::auth::Session) {
        let mut s = format!("{{\"op\":\"auth\",\"ticket\":{ticket},\"url\":");
        quote(&session.url, &mut s);
        s.push_str(",\"callback\":");
        quote(&session.callback, &mut s);
        // A loopback callback's receiver checks `state` itself (LLP 1133.005 D9).
        if let Some((host, port, path)) = exact_runner::auth::loopback_callback(&session.callback) {
            s.push_str(&format!(
                ",\"loopback\":{{\"host\":\"{host}\",\"port\":{port},\"path\":"
            ));
            quote(&path, &mut s);
            if let Some(message) = &session.message {
                s.push_str(",\"message\":");
                quote(message, &mut s);
            }
            s.push_str("},\"state\":");
            quote(&session.state, &mut s);
        }
        s.push_str(&format!(
            ",\"logout\":{},\"ephemeral\":{}}}",
            session.logout, session.ephemeral
        ));
        self.ops.push(s);
    }

    /// `{"op":"presence","call":N,"name":…,"account":…,"service":…,"policy":…,
    /// "reason":…,"origin":…}`: the platform's check for a presence call
    /// (LLP 1133.010 D13), and, with a `service`, the item the host reads
    /// after it, one op per ask. Nothing secret: the value comes back by
    /// `exact_presence`.
    pub fn presences(&mut self, asks: Vec<String>) {
        for ask in asks {
            self.ops
                .push(format!("{{\"op\":\"presence\",{}", &ask[1..]));
        }
    }

    /// A reserved activity send, dispatched to the demand-loaded arm.
    pub fn activity(&mut self, ticket: u64, request: &str) {
        self.ops.push(format!(
            "{{\"op\":\"activity\",\"ticket\":{ticket},\"request\":{request}}}"
        ));
    }

    /// Cancel the authentication session whose ticket the runner let go.
    pub fn auth_cancel(&mut self, ticket: u64) {
        self.ops.push(format!(
            "{{\"op\":\"auth\",\"ticket\":{ticket},\"cancel\":true}}"
        ));
    }

    /// Presenter-owned capture or restore work for one named surface.
    pub fn surface_work(&mut self, request: &exact_runner::RequestOut, refusal: Option<&str>) {
        let Some(work) = request.request.surface.as_deref() else {
            return;
        };
        let (mode, name, bytes) = match work {
            exact_runner::SurfaceRequest::Capture { name } => ("capture", name, None),
            exact_runner::SurfaceRequest::Restore { name, bytes } => {
                ("restore", name, Some(bytes.as_slice()))
            }
            // `Host::surface_work` sends a capture as `canvas_capture`.
            exact_runner::SurfaceRequest::Canvas { .. } => return,
        };
        let mut s = format!(
            "{{\"op\":\"surfaceWork\",\"ticket\":{},\"mode\":\"{mode}\",\"name\":",
            request.ticket
        );
        quote(name, &mut s);
        if let Some(bytes) = bytes.filter(|_| refusal.is_none()) {
            s.push_str(",\"body\":\"");
            s.push_str(&exact_runner::agent::base64(bytes));
            s.push('"');
        }
        if let Some(refusal) = refusal {
            s.push_str(",\"refusal\":");
            quote(refusal, &mut s);
        }
        s.push('}');
        self.ops.push(s);
    }

    /// `{"op":"surfaceWork","mode":"canvas","ticket","id","lifetime","generation","w","h","type","quality"?}`:
    /// the presenter encodes that canvas's bitmap (`canvas_capture.rs`) as
    /// `type` if ImageIO writes it, else PNG; with none, `"refused":true`,
    /// which it hands straight back.
    pub fn canvas_capture(
        &mut self,
        ticket: u64,
        c: Option<&exact_runner::canvas_capture::CanvasCapture>,
    ) {
        self.ops.push(match c {
            Some(c) => {
                let mut op = format!(
                    "{{\"op\":\"surfaceWork\",\"mode\":\"canvas\",\"ticket\":{ticket},\"id\":{},\"lifetime\":{},\"generation\":{},\"sequence\":{},\"w\":{},\"h\":{},\"type\":",
                    c.view, c.lifetime, c.generation, c.sequence, c.width, c.height
                );
                exact_runner::json::quote(&c.encoding.media_type, &mut op);
                if let Some(q) = c.encoding.quality {
                    op.push_str(&format!(",\"quality\":{}", exact_runner::json::num(q)));
                }
                op.push('}');
                op
            }
            None => format!(
                "{{\"op\":\"surfaceWork\",\"mode\":\"canvas\",\"ticket\":{ticket},\"refused\":true}}"
            ),
        });
    }

    /// Prepend these ops to an already finished batch from the same writer.
    pub fn prepend_to(self, finished: &mut String) {
        self.ops.prepend_to(finished);
    }

    /// `{"op":"command","name":…,"args":[…]}` — a capability an action
    /// called (LLP 1005 §3), for the presenter to execute after the commit.
    pub fn command(&mut self, name: &str, args: &[exact_plan::Value], source: Option<u32>) {
        let mut s = String::from("{\"op\":\"command\",\"name\":");
        quote(name, &mut s);
        s.push_str(",\"args\":[");
        for (i, v) in args.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            value_json(v, &mut s);
        }
        s.push(']');
        if let Some(id) = source {
            s.push_str(&format!(",\"source\":{id}"));
        }
        s.push('}');
        self.ops.push(s);
    }

    /// `{"op":"sound","files":[…],"ops":[…]}` (LLP 1096 D8): the voice
    /// table's `play` (with `playbackRate` and `pan` when not 1 and 0, LLP
    /// 1125 D10) and `end` ops in runner milliseconds, and at a boot
    /// the files to decode, in declaration order (a new boot silences the
    /// last one's voices). A sequence's `playing` state accompanies even
    /// an empty op list, so the output stays eligible between hits.
    pub fn sound(
        &mut self,
        ops: Vec<exact_runner::sound::SoundOp>,
        plan: Option<&exact_plan::Plan>,
        playing: Option<bool>,
    ) {
        use exact_runner::sound::SoundOp;
        let files = plan.filter(|p| !p.sounds.is_empty());
        if ops.is_empty() && files.is_none() && playing.is_none() {
            return;
        }
        let mut s = String::from("{\"op\":\"sound\"");
        if let Some(playing) = playing {
            let _ = write!(s, ",\"playing\":{playing}");
        }
        if let Some(plan) = files {
            s.push_str(",\"files\":[");
            for (i, row) in plan.sounds.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                quote(plan.str(row.src), &mut s);
            }
            s.push(']');
        }
        s.push_str(",\"ops\":[");
        for (i, op) in ops.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            let _ = match op {
                SoundOp::Play {
                    id,
                    sound,
                    at,
                    gain,
                    playback_rate,
                    pan,
                } => {
                    let _ = write!(
                        s,
                        "{{\"op\":\"play\",\"id\":{id},\"sound\":{sound},\"at\":{},\"gain\":{}",
                        exact_runner::json::num(*at),
                        exact_runner::json::num(*gain)
                    );
                    if *playback_rate != 1.0 {
                        let _ = write!(
                            s,
                            ",\"playbackRate\":{}",
                            exact_runner::json::num(*playback_rate)
                        );
                    }
                    if *pan != 0.0 {
                        let _ = write!(s, ",\"pan\":{}", exact_runner::json::num(*pan));
                    }
                    write!(s, "}}")
                }
                // LLP 1096 D14: only the values the call gave.
                SoundOp::Set {
                    id,
                    at,
                    gain,
                    playback_rate,
                    pan,
                    ramp,
                } => {
                    let _ = write!(
                        s,
                        "{{\"op\":\"set\",\"id\":{id},\"at\":{}",
                        exact_runner::json::num(*at)
                    );
                    for (name, v) in [
                        ("gain", gain),
                        ("playbackRate", playback_rate),
                        ("pan", pan),
                    ] {
                        if let Some(v) = v {
                            let _ = write!(s, ",\"{name}\":{}", exact_runner::json::num(*v));
                        }
                    }
                    write!(s, ",\"ramp\":{}}}", exact_runner::json::num(*ramp))
                }
                SoundOp::End { id, at } => write!(
                    s,
                    "{{\"op\":\"end\",\"id\":{id},\"at\":{}}}",
                    exact_runner::json::num(*at)
                ),
                // A sequence step's haptic, at its time (LLP 1125 D3).
                SoundOp::Haptic { id, kind, at } => {
                    let _ = write!(s, "{{\"op\":\"haptic\",\"id\":{id},\"kind\":");
                    quote(kind, &mut s);
                    write!(s, ",\"at\":{}}}", exact_runner::json::num(*at))
                }
                SoundOp::Unhaptic { id } => write!(s, "{{\"op\":\"unhaptic\",\"id\":{id}}}"),
            };
        }
        s.push_str("]}");
        self.ops.push(s);
    }

    pub(crate) fn prepend(&mut self, other: Self) {
        self.ops.prepend(other.ops);
    }

    /// The runner's timed outputs since the last take (LLP 1096 D7, LLP
    /// 1125 D7): the voice table's `sound` op and the MIDI queue's `midi`
    /// op; at a `boot`, the files to decode and whether MIDI's arm loads.
    pub fn timed<D: exact_runner::DataSource>(
        &mut self,
        runner: &mut exact_runner::Runner<D>,
        boot: bool,
    ) {
        if runner.take_activities_demand() {
            self.ops.push("{\"op\":\"activity\",\"demand\":true}");
        }
        let playing =
            (boot || !runner.plan().sequences.is_empty()).then(|| runner.transport_playing());
        self.sound(runner.take_sounds(), boot.then(|| runner.plan()), playing);
        let uses = boot && exact_runner::uses::uses_midi(runner.plan());
        if let Some(op) = exact_runner::midi::batch_op(&runner.take_midi(), uses) {
            self.ops.push(op);
        }
    }

    /// `{"op":"renew","id":…}` — the view now shows another list item (LLP
    /// 1078): the presenter drops what it keeps for it beyond its props,
    /// style and presented values (a press, a hover, a nested scroller's
    /// offset, a picture of another source, its scene and animations), as a
    /// new view has none of it. It comes before the batch's props and style
    /// for the view. Its presented values stay the engine's: a renewed node
    /// at rest keeps them, and one forgotten is presented whole, as new.
    pub fn renew(&mut self, id: u32) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_id_only(bin::OP_RENEW, id);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"renew\",\"id\":");
            push_int(s, i64::from(id));
            s.push('}');
        });
    }

    /// `{"op":"destroy","id":…}`.
    pub fn destroy(&mut self, id: u32) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_id_only(bin::OP_DESTROY, id);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"destroy\",\"id\":");
            push_int(s, i64::from(id));
            s.push('}');
        });
    }

    /// `{"op":"exit","id":…}` — the view leaves with its `-exact-exit-animation`
    /// (LLP 1063): the presenter keeps it and everything under it where they
    /// are, without input or accessibility, until a `destroy` names it.
    pub fn exit(&mut self, id: u32) {
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"exit\",\"id\":");
            push_int(s, i64::from(id));
            s.push('}');
        });
    }

    /// `{"op":"flight","id":…,"from":…}` — the view's shared-element name
    /// arrives from `from` (LLP 1013.000 D4). Sent before the batch's
    /// destroys: the presenter captures where `from` is shown, then, once
    /// the batch is applied, lifts `id` and flies it from there to its place
    /// by the `flight` progress it is presented.
    pub fn flight(&mut self, id: u32, from: u32) {
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"flight\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"from\":");
            push_int(s, i64::from(from));
            s.push('}');
        });
    }

    /// `{"op":"land","id":…}` — the flight's curve settled: the view goes
    /// back to its place.
    pub fn land(&mut self, id: u32) {
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"land\",\"id\":");
            push_int(s, i64::from(id));
            s.push('}');
        });
    }

    /// `{"op":"roots","ids":[…]}`.
    pub fn roots(&mut self, ids: &[u32]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_roots(ids);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"roots\",\"ids\":");
            id_list(ids, s);
            s.push('}');
        });
    }

    /// `{"op":"title","title":…,"edited":…}`: the active head's title,
    /// `null` when no head sets one (LLP 1048.003 D1), and whether it says
    /// the document is `edited` (LLP 1069.010 D6). The app owning the window
    /// or scene shows them; an embedded view never claims that chrome.
    pub fn title(&mut self, title: Option<&str>, edited: bool) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_title(title, edited);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"title\",\"title\":");
            match title {
                Some(title) => quote(title, s),
                None => s.push_str("null"),
            }
            s.push_str(if edited {
                ",\"edited\":true}"
            } else {
                ",\"edited\":false}"
            });
        });
    }

    /// `{"op":"frame","id":…,"x":…,"y":…,"w":…,"h":…}` — the node's frame in
    /// its parent's coordinate space, in points.
    pub fn frame(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_frame(id, x, y, w, h);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"frame\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"x\":");
            crate::style::push_num(s, x);
            s.push_str(",\"y\":");
            crate::style::push_num(s, y);
            s.push_str(",\"w\":");
            crate::style::push_num(s, w);
            s.push_str(",\"h\":");
            crate::style::push_num(s, h);
            s.push('}');
        });
    }

    /// Twice the sibling paint rank, losslessly encoded (LLP 1083.000 D4).
    pub fn rank(&mut self, id: u32, rank: i64) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_rank(id, rank);
            return;
        }
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"rank\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"rank\":");
            push_int(s, rank);
            s.push('}');
        });
    }

    /// `{"op":"fragments","id":…,"fragments":[[x,y,w,h,first,end,dx,dy],…],
    /// "columns":[[x,y,w,h,holds],…]}` — a box's fragments in its own frame
    /// and a container's columns in its border box (LLP 1093 D7), or
    /// `{"op":"fragments","id":…}` when it has neither any more.
    pub fn fragments(&mut self, id: u32, record: &str) {
        self.ops
            .push(format!("{{\"op\":\"fragments\",\"id\":{id}{record}}}"));
    }

    /// Where a table's rows and cells stand (LLP 1153 D7.3), for the
    /// platform's table accessibility:
    /// `{"op":"table","id":…,"size":[rows,columns],"order":[…]}` for a
    /// table, its captions aside, with its children's ids in the order it
    /// draws them when that is not the order written;
    /// `{"op":"table","id":…,"table":…,"place":[row,rows,column,columns]}`
    /// for a row or cell, the table that placed it, and its first row and
    /// column from 0 and how many of each it covers; `{"op":"table","id":…}`
    /// when it is neither any more.
    pub fn table(&mut self, id: u32, record: &str) {
        self.ops
            .push(format!("{{\"op\":\"table\",\"id\":{id}{record}}}"));
    }

    /// `{"op":"sticky","id":…,"scroller":…,"natural":[…],"limit":[…],
    /// "port":[…],"insets":[…]}` — a sticky box's constraint (LLP 1083 D3),
    /// or `{"op":"sticky","id":…}` when it is no longer sticky.
    pub fn sticky(&mut self, id: u32, constraint: Option<&exact_kernel::StickyConstraint>) {
        let mut s = format!("{{\"op\":\"sticky\",\"id\":{id}");
        if let Some(c) = constraint {
            let _ = write!(s, ",\"scroller\":{}", c.scroller);
            for (name, rect) in [("natural", c.natural), ("limit", c.limit), ("port", c.port)] {
                let _ = write!(s, ",\"{name}\":[");
                for (i, v) in rect.into_iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    crate::style::push_num(&mut s, v);
                }
                s.push(']');
            }
            s.push_str(",\"insets\":[");
            for (i, v) in c.insets.into_iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                match v {
                    Some(v) => crate::style::push_num(&mut s, v),
                    None => s.push_str("null"),
                }
            }
            s.push(']');
        }
        s.push('}');
        self.ops.push(s);
    }

    /// `{"op":"block","id":…,"w":…,"h":…,"x":…,"y":…}` — the used size of
    /// the containing block a host gave this subtree (LLP 1115.002 D8.2),
    /// or the kernel did (a popover's, the viewport), and where the root
    /// sits in it: a top-layer box is reported by its block's rectangle.
    pub fn block(&mut self, id: u32, (w, h): (f32, f32), (x, y): (f32, f32)) {
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"block\",\"id\":");
            push_int(s, i64::from(id));
            s.push_str(",\"w\":");
            crate::style::push_num(s, w);
            s.push_str(",\"h\":");
            crate::style::push_num(s, h);
            s.push_str(",\"x\":");
            crate::style::push_num(s, x);
            s.push_str(",\"y\":");
            crate::style::push_num(s, y);
            s.push('}');
        });
    }

    /// `{"op":"block","id":…}` — the subtree has no block any more (a
    /// popover out of the top layer): its block's rectangle is forgotten.
    pub fn unblock(&mut self, id: u32) {
        self.ops.write_with(|s| {
            s.push_str("{\"op\":\"block\",\"id\":");
            push_int(s, i64::from(id));
            s.push('}');
        });
    }

    /// Scrollable extent, with an independent natural height for a fitted
    /// detent. The presenter applies its client-size minimum to the extent.
    pub fn content(&mut self, id: u32, w: f32, h: f32, fit_height: Option<f32>) {
        self.content_at(id, (0.0, 0.0, w, h), fit_height);
    }
    pub(crate) fn content_at(&mut self, id: u32, e: (f32, f32, f32, f32), fit: Option<f32>) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_content(id, e.0, e.1, e.2, e.3, fit);
            return;
        }
        self.ops.write_with(|s| {
            crate::host::layout::scroll_overflow::push_content_op(s, id, e.0, e.1, e.2, e.3, fit);
        });
    }

    /// `{"op":"present","id":…,"property":…,"x":…,"y":…}` — a motion
    /// property's presentation value this frame (`y` for `translate` and `scale`).
    pub fn present(&mut self, id: u32, property: &'static str, x: f64, y: f64) {
        self.note_present(id, property);
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_present(id, property, x, y);
            return;
        }
        self.ops.write_with(|s| {
            let _ = write!(
                s,
                "{{\"op\":\"present\",\"id\":{id},\"property\":\"{property}\",\"x\":{x},\"y\":{y}}}"
            );
        });
    }

    /// `{"op":"present","id":…,"property":"layout","x":…,"y":…,"w":…,"h":…}`
    /// — a layout transition's offset from the laid-out box and its size's
    /// difference from it (LLP 1063).
    pub fn present4(&mut self, id: u32, property: &'static str, [x, y, w, h]: [f64; 4]) {
        self.note_present(id, property);
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_present4(id, property, [x, y, w, h]);
            return;
        }
        self.ops.write_with(|s| {
            let _ = write!(
                s,
                "{{\"op\":\"present\",\"id\":{id},\"property\":\"{property}\",\"x\":{x},\"y\":{y},\"w\":{w},\"h\":{h}}}"
            );
        });
    }

    /// `{"op":"svg","id":…,"scene":{…}}`: an `svg`'s whole scene (LLP 1055 D4).
    pub fn svg(&mut self, id: u32, scene: &str) {
        self.ops
            .push(format!("{{\"op\":\"svg\",\"id\":{id},\"scene\":{scene}}}"));
    }

    /// Binary `OP_SVG_SIMPLE` op for a static shape-only SVG scene.
    pub(crate) fn svg_simple(&mut self, id: u32, payload: &[u8]) {
        if let OpsBuf::Binary(b) = &mut self.ops {
            b.op_svg_simple(id, payload);
        }
    }

    /// `{"op":"animations","id":…,"specs":[…]}`: a view's Core Animation
    /// specs for its CSS animations (LLP 1055 D7); `[]` removes them.
    pub fn animations(&mut self, id: u32, specs: &str) {
        self.ops.push(format!(
            "{{\"op\":\"animations\",\"id\":{id},\"specs\":{specs}}}"
        ));
    }

    /// @ref LLP 1043.000 §3 D8 — carry the runner deadline, not a poll interval.
    /// The batch as one JSON document:
    /// `{"ops":[…],"timers":bool,"motion":bool,"error":null|"…"}`, with
    /// `"spatial":true` before `timers` when what moves changes place or size.
    pub fn finish(
        mut self,
        timer_due_ms: Option<f64>,
        motion: bool,
        clock_ms: f64,
        error: Option<&str>,
    ) -> String {
        if matches!(self.ops, OpsBuf::Binary(_)) {
            let OpsBuf::Binary(ops) = std::mem::replace(&mut self.ops, OpsBuf::new_json()) else {
                unreachable!()
            };
            let bytes = bin::finish_binary(self, ops, timer_due_ms, motion, clock_ms, error);
            bin::put_binary_wire(bytes);
            return bin::BIN_MARKER.to_owned();
        }
        bin::finish_json(self, timer_due_ms, motion, clock_ms, error)
    }
}

/// Operation discriminators are written first by every Batch writer.
fn layout_geometry(op: &str) -> bool {
    let kind = op
        .strip_prefix("{\"op\":\"")
        .and_then(|s| s.split('"').next());
    match kind {
        Some(
            "frame" | "content" | "fieldContent" | "flow" | "sticky" | "fragments" | "region"
            | "native-region" | "svg" | "layoutHits",
        ) => true,
        Some("present") => [
            "\"property\":\"translate\"",
            "\"property\":\"scale\"",
            "\"property\":\"rotate\"",
            "\"property\":\"layout\"",
            "\"property\":\"height\"",
        ]
        .iter()
        .any(|p| op.contains(p)),
        _ => false,
    }
}

/// A plan value as JSON.
pub fn value_json(v: &exact_plan::Value, out: &mut String) {
    use exact_plan::Value;
    match v {
        Value::Number(n) if n.is_finite() => {
            let _ = write!(out, "{n}");
        }
        Value::Number(_) | Value::Unit | Value::Option(None) => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        v @ exact_plan::str_value!() => quote(v.text(), out),
        Value::Option(Some(inner)) => value_json(inner, out),
        Value::List(items) | Value::Record(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                value_json(item, out);
            }
            out.push(']');
        }
    }
}

#[cfg(test)]
#[path = "batch_timer_tests.rs"]
mod timer_tests;

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;

/// The fields of a `fragments` op ([`Batch::fragments`]), each with a leading comma.
pub fn fragments_json(
    fragments: Option<&[exact_kernel::fragment::Fragment]>,
    columns: Option<&exact_kernel::fragment::Columns>,
) -> String {
    let mut s = String::new();
    let push_row = |s: &mut String, i: usize, values: &[f32]| {
        s.push_str(if i > 0 { ",[" } else { "[" });
        for (j, &v) in values.iter().enumerate() {
            if j > 0 {
                s.push(',');
            }
            crate::style::push_num(s, v);
        }
        s.push(']');
    };
    if let Some(frags) = fragments {
        s.push_str(",\"fragments\":[");
        for (i, g) in frags.iter().enumerate() {
            push_row(
                &mut s,
                i,
                &[
                    g.x,
                    g.y,
                    g.width,
                    g.height,
                    g.lines.0 as f32,
                    g.lines.1 as f32,
                    g.dx,
                    g.dy,
                ],
            );
        }
        s.push(']');
    }
    if let Some(c) = columns {
        s.push_str(",\"columns\":[");
        for (i, c) in c.columns.iter().enumerate() {
            push_row(
                &mut s,
                i,
                &[c.x, c.y, c.width, c.height, f32::from(u8::from(c.holds))],
            );
        }
        s.push(']');
    }
    s
}
