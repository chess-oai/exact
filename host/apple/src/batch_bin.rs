//! Binary wire format (`0xEB 0x01`) for Apple batches with per-batch style interning.
//!
//! Negotiated via bit 3 of `exact_launch_modes` and carried over the existing
//! `exact_out` buffer; Swift auto-detects magic `[0xEB, 0x01]` vs JSON `'{'`.

use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::hash::{Hash, Hasher};

use super::{ContentBox, HitRegion};

pub(crate) const MAGIC: [u8; 2] = [0xEB, 0x01];
/// Sentinel returned in place of JSON when a binary batch was stored in `LAST_BINARY`.
pub(crate) const BIN_MARKER: &str = "\x1bB";

// Envelope boolean flags (`envelope_flags: u32`)
pub(crate) const FLAG_TIMERS: u32 = 1 << 0;
pub(crate) const FLAG_MOTION: u32 = 1 << 1;
pub(crate) const FLAG_CANVAS: u32 = 1 << 2;
pub(crate) const FLAG_SPATIAL: u32 = 1 << 3;
pub(crate) const FLAG_FRAMES: u32 = 1 << 4;
pub(crate) const FLAG_PRESENT_ONLY: u32 = 1 << 5;
pub(crate) const FLAG_CANVAS_OWED: u32 = 1 << 6;
pub(crate) const FLAG_REPLACES_TREE: u32 = 1 << 7;
pub(crate) const FLAG_LAYOUT_PROVISIONAL: u32 = 1 << 8;
pub(crate) const FLAG_REFUSED: u32 = 1 << 9;
pub(crate) const FLAG_CONTROLS: u32 = 1 << 10;
pub(crate) const FLAG_FACTS: u32 = 1 << 11;
pub(crate) const FLAG_LANDING: u32 = 1 << 12;
pub(crate) const FLAG_STORED: u32 = 1 << 13;
pub(crate) const FLAG_STORE_READ_PENDING: u32 = 1 << 15;
pub(crate) const FLAG_STORE_ACTIVATION_PENDING: u32 = 1 << 16;
pub(crate) const FLAG_WAIT_CONTINUE: u32 = 1 << 21;
pub(crate) const FLAG_NEEDS_APPLY: u32 = 1 << 22;

// Optional envelope field bits (`envelope_opt_mask: u32`)
const OPT_CLOCK: u32 = 1 << 0;
const OPT_TIMER_DUE_MS: u32 = 1 << 1;
const OPT_ERROR: u32 = 1 << 2;
const OPT_RIDES: u32 = 1 << 3;
const OPT_WAITS: u32 = 1 << 4;
const OPT_NATIVE_TIMERS: u32 = 1 << 5;
const OPT_SEQ: u32 = 1 << 6;
const OPT_WAKELOCK: u32 = 1 << 7;
const OPT_MUST_FINISH: u32 = 1 << 8;
const OPT_DELIVERY_HOLD: u32 = 1 << 9;
const OPT_BUDGET_WARNING: u32 = 1 << 10;
const OPT_ALERTS: u32 = 1 << 13;
const OPT_JOURNAL: u32 = 1 << 14;
const OPT_ANNOUNCED: u32 = 1 << 15;
const OPT_CANVAS_IMAGES: u32 = 1 << 16;
const OPT_CANVAS_IMAGES_DROPPED: u32 = 1 << 17;
const OPT_WINDOW_STATE: u32 = 1 << 18;
const OPT_ORIENTATIONLOCK: u32 = 1 << 20;
const OPT_ROUTE_INSPECTORS: u32 = 1 << 21;
const OPT_ROOT_TABS: u32 = 1 << 22;
const OPT_SEGMENT_GROUPS: u32 = 1 << 23;

// Binary op opcodes
pub(crate) const OP_FRAME: u8 = 0x01;
pub(crate) const OP_PRESENT: u8 = 0x02;
pub(crate) const OP_PRESENT4: u8 = 0x03;
pub(crate) const OP_CREATE: u8 = 0x04;
pub(crate) const OP_STYLE: u8 = 0x05;
pub(crate) const OP_PROPS: u8 = 0x06;
pub(crate) const OP_CHILDREN: u8 = 0x07;
pub(crate) const OP_DESTROY: u8 = 0x08;
pub(crate) const OP_RENEW: u8 = 0x09;
pub(crate) const OP_ROOTS: u8 = 0x0A;
pub(crate) const OP_RANK: u8 = 0x0B;
pub(crate) const OP_CONTENT: u8 = 0x0C;
pub(crate) const OP_FIELD_CONTENT: u8 = 0x0D;
pub(crate) const OP_LAYOUT_PROMOTE: u8 = 0x0E;
pub(crate) const OP_LAYOUT_HITS: u8 = 0x0F;
pub(crate) const OP_LAYOUT_HITS_WITHDRAWN: u8 = 0x10;
pub(crate) const OP_PARAGRAPH: u8 = 0x11;
pub(crate) const OP_COLLECTIONS: u8 = 0x12;
pub(crate) const OP_TITLE: u8 = 0x13;
pub(crate) const OP_ROLES: u8 = 0x14;
pub(crate) const OP_COLLECTIONS_BIN: u8 = 0x15;
pub(crate) const OP_SVG_SIMPLE: u8 = 0x16;
pub(crate) const OP_RAW_JSON: u8 = 0xFE;

thread_local! {
    static BINARY_WIRE: Cell<bool> = const { Cell::new(false) };
    static LAST_BINARY: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// RAII scope binding binary wire output for the current owner-thread call.
pub struct BinaryWireGuard {
    prev_on: bool,
    prev_buf: Option<Vec<u8>>,
}

impl Drop for BinaryWireGuard {
    fn drop(&mut self) {
        BINARY_WIRE.set(self.prev_on);
        LAST_BINARY.with(|slot| *slot.borrow_mut() = self.prev_buf.take());
    }
}

/// Enable or disable binary wire output for `Batch`es built within the returned guard's scope.
pub fn bind_binary_wire(on: bool) -> BinaryWireGuard {
    let prev_on = BINARY_WIRE.replace(on);
    let prev_buf = LAST_BINARY.with(|slot| slot.borrow_mut().take());
    BinaryWireGuard { prev_on, prev_buf }
}

/// Temporarily switch `BINARY_WIRE` without disturbing any pending `LAST_BINARY` frame.
pub(crate) struct WireModeGuard(bool);

impl Drop for WireModeGuard {
    fn drop(&mut self) {
        BINARY_WIRE.set(self.0);
    }
}

pub(crate) fn bind_wire_mode_only(on: bool) -> WireModeGuard {
    WireModeGuard(BINARY_WIRE.replace(on))
}

pub(crate) fn is_binary_wire() -> bool {
    BINARY_WIRE.get()
}

pub(crate) fn put_binary_wire(bytes: Vec<u8>) {
    LAST_BINARY.with(|slot| *slot.borrow_mut() = Some(bytes));
}

pub(crate) fn take_binary_wire() -> Option<Vec<u8>> {
    LAST_BINARY.with(|slot| slot.borrow_mut().take())
}

pub(crate) fn peek_binary_wire() -> Option<Vec<u8>> {
    LAST_BINARY.with(|slot| slot.borrow().clone())
}

fn mark_flag(reply: &mut String, flag: u32, key: &str) {
    if reply == BIN_MARKER {
        LAST_BINARY.with(|slot| {
            if let Some(buf) = slot.borrow_mut().as_mut() {
                if buf.len() >= 10 && buf[0..2] == MAGIC {
                    let flags = u32::from_le_bytes([buf[6], buf[7], buf[8], buf[9]]);
                    buf[6..10].copy_from_slice(&(flags | flag).to_le_bytes());
                }
            }
        });
    } else {
        reply.pop();
        reply.push_str(",\"");
        reply.push_str(key);
        reply.push_str("\":true}");
    }
}

/// Mark `waitContinue` on a finished batch, whether binary or JSON.
pub(crate) fn mark_wait_continue(reply: &mut String) {
    mark_flag(reply, FLAG_WAIT_CONTINUE, "waitContinue");
}

#[inline]
fn push_var_u32(out: &mut Vec<u8>, mut v: u32) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn push_var_u64(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push(((v as u8) & 0x7F) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

#[inline]
fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_i64(out: &mut Vec<u8>, v: i64) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_f32(out: &mut Vec<u8>, v: f32) {
    // Match `style::push_num` normalization of -0.0 to +0.0.
    let n = if v == 0.0 { 0.0 } else { v };
    out.extend_from_slice(&n.to_le_bytes());
}

#[inline]
fn push_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}

#[inline]
fn push_str(out: &mut Vec<u8>, s: &str) {
    push_var_u32(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

#[inline]
fn push_u32_slice(out: &mut Vec<u8>, ids: &[u32]) {
    push_var_u32(out, ids.len() as u32);
    out.reserve(ids.len() * 4);
    for &id in ids {
        out.extend_from_slice(&id.to_le_bytes());
    }
}

#[inline]
fn push_str_list(out: &mut Vec<u8>, items: &[String]) {
    push_var_u32(out, items.len() as u32);
    for s in items {
        push_str(out, s);
    }
}

#[inline]
fn present_prop_tag(prop: &str) -> u8 {
    match prop {
        "translate" => 0,
        "scale" => 1,
        "rotate" => 2,
        "layout" => 3,
        "height" => 4,
        "opacity" => 5,
        "flight" => 6,
        "clip" => 7,
        "filter" => 8,
        "backdrop" => 9,
        _ => 0xFF,
    }
}

#[inline]
fn kind_tag(kind: &str) -> u8 {
    match kind {
        "view" => 0,
        "text" => 1,
        "image" => 2,
        "scroll" => 3,
        "input" => 4,
        "button" => 5,
        "canvas" => 6,
        "canvas2d" => 7,
        "video" => 8,
        "svg" => 9,
        "list" => 10,
        "symbol" => 11,
        _ => 0xFF,
    }
}

fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    bytes.hash(&mut h);
    h.finish()
}

/// Binary ops buffer + per-batch deduplicated style table.
#[derive(Debug, Default)]
pub(crate) struct BinOpsBuf {
    pub(crate) buf: Vec<u8>,
    pub(crate) ends: Vec<usize>,
    pub(crate) styles: Vec<String>,
    style_ptrs: FxHashMap<(usize, usize), u32>,
    style_hashes: FxHashMap<u64, u32>,
    styles_bytes: usize,
}

impl BinOpsBuf {
    pub(crate) fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    pub(crate) fn intern_style(&mut self, style: &str) -> u32 {
        let ptr_key = (style.as_ptr() as usize, style.len());
        if let Some(&idx) = self.style_ptrs.get(&ptr_key) {
            if self.styles[idx as usize] == style {
                return idx;
            }
        }
        let h = hash_bytes(style.as_bytes());
        if let Some(&idx) = self.style_hashes.get(&h) {
            if self.styles[idx as usize] == style {
                self.style_ptrs.insert(ptr_key, idx);
                return idx;
            }
            for (i, existing) in self.styles.iter().enumerate() {
                if existing == style {
                    let idx = i as u32;
                    self.style_ptrs.insert(ptr_key, idx);
                    return idx;
                }
            }
        }
        let idx = self.styles.len() as u32;
        self.styles_bytes += 4 + style.len();
        self.styles.push(style.to_owned());
        self.style_ptrs.insert(ptr_key, idx);
        self.style_hashes.entry(h).or_insert(idx);
        idx
    }

    #[inline]
    fn finish_op(&mut self) {
        self.ends.push(self.buf.len());
    }

    pub(crate) fn push_raw_json(&mut self, json: &str) {
        self.buf.reserve(5 + json.len());
        self.buf.push(OP_RAW_JSON);
        push_u32(&mut self.buf, json.len() as u32);
        self.buf.extend_from_slice(json.as_bytes());
        self.finish_op();
    }

    pub(crate) fn write_raw_json(&mut self, write: impl FnOnce(&mut String)) {
        let mut s = String::with_capacity(96);
        write(&mut s);
        self.push_raw_json(&s);
    }

    pub(crate) fn op_frame(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32) {
        self.buf.reserve(21);
        self.buf.push(OP_FRAME);
        push_u32(&mut self.buf, id);
        push_f32(&mut self.buf, x);
        push_f32(&mut self.buf, y);
        push_f32(&mut self.buf, w);
        push_f32(&mut self.buf, h);
        self.finish_op();
    }

    pub(crate) fn op_present(&mut self, id: u32, property: &str, x: f64, y: f64) {
        let tag = present_prop_tag(property);
        self.buf
            .reserve(22 + if tag == 0xFF { property.len() + 2 } else { 0 });
        self.buf.push(OP_PRESENT);
        push_u32(&mut self.buf, id);
        self.buf.push(tag);
        if tag == 0xFF {
            push_str(&mut self.buf, property);
        }
        push_f64(&mut self.buf, x);
        push_f64(&mut self.buf, y);
        self.finish_op();
    }

    pub(crate) fn op_present4(&mut self, id: u32, property: &str, v: [f64; 4]) {
        let tag = present_prop_tag(property);
        self.buf
            .reserve(38 + if tag == 0xFF { property.len() + 2 } else { 0 });
        self.buf.push(OP_PRESENT4);
        push_u32(&mut self.buf, id);
        self.buf.push(tag);
        if tag == 0xFF {
            push_str(&mut self.buf, property);
        }
        for val in v {
            push_f64(&mut self.buf, val);
        }
        self.finish_op();
    }

    pub(crate) fn op_create<'a>(
        &mut self,
        id: u32,
        kind: &str,
        props: impl IntoIterator<Item = (&'a str, &'a str)>,
        style: &str,
        handlers: &[&str],
    ) {
        let style_idx = self.intern_style(style);
        let ktag = kind_tag(kind);
        self.buf.reserve(32);
        self.buf.push(OP_CREATE);
        push_u32(&mut self.buf, id);
        // Fixed offset 5..9 for in-place style index remapping on buffer merges.
        push_u32(&mut self.buf, style_idx);
        self.buf.push(ktag);
        if ktag == 0xFF {
            push_str(&mut self.buf, kind);
        }
        let count_pos = self.buf.len();
        push_u32(&mut self.buf, 0);
        let mut pcount = 0u32;
        for (k, v) in props {
            push_str(&mut self.buf, k);
            push_str(&mut self.buf, v);
            pcount += 1;
        }
        self.buf[count_pos..count_pos + 4].copy_from_slice(&pcount.to_le_bytes());
        push_var_u32(&mut self.buf, handlers.len() as u32);
        for &h in handlers {
            push_str(&mut self.buf, h);
        }
        self.finish_op();
    }

    pub(crate) fn op_style(&mut self, id: u32, style: &str) {
        let style_idx = self.intern_style(style);
        self.buf.reserve(9);
        self.buf.push(OP_STYLE);
        push_u32(&mut self.buf, id);
        // Fixed offset 5..9 for in-place style index remapping on buffer merges.
        push_u32(&mut self.buf, style_idx);
        self.finish_op();
    }

    pub(crate) fn op_props<'a>(
        &mut self,
        id: u32,
        set: impl IntoIterator<Item = (&'a str, &'a str)>,
        clear: &[&str],
    ) {
        self.buf.reserve(16);
        self.buf.push(OP_PROPS);
        push_u32(&mut self.buf, id);
        let count_pos = self.buf.len();
        push_u32(&mut self.buf, 0);
        let mut scount = 0u32;
        for (k, v) in set {
            push_str(&mut self.buf, k);
            push_str(&mut self.buf, v);
            scount += 1;
        }
        self.buf[count_pos..count_pos + 4].copy_from_slice(&scount.to_le_bytes());
        push_var_u32(&mut self.buf, clear.len() as u32);
        for &c in clear {
            push_str(&mut self.buf, c);
        }
        self.finish_op();
    }

    pub(crate) fn op_children(&mut self, id: u32, ids: &[u32]) {
        self.buf.reserve(10 + ids.len() * 4);
        self.buf.push(OP_CHILDREN);
        push_u32(&mut self.buf, id);
        push_u32_slice(&mut self.buf, ids);
        self.finish_op();
    }

    pub(crate) fn op_id_only(&mut self, opcode: u8, id: u32) {
        self.buf.reserve(5);
        self.buf.push(opcode);
        push_u32(&mut self.buf, id);
        self.finish_op();
    }

    pub(crate) fn op_roots(&mut self, ids: &[u32]) {
        self.buf.reserve(6 + ids.len() * 4);
        self.buf.push(OP_ROOTS);
        push_u32_slice(&mut self.buf, ids);
        self.finish_op();
    }

    pub(crate) fn op_rank(&mut self, id: u32, rank: i64) {
        self.buf.reserve(13);
        self.buf.push(OP_RANK);
        push_u32(&mut self.buf, id);
        push_i64(&mut self.buf, rank);
        self.finish_op();
    }

    pub(crate) fn op_content(&mut self, id: u32, x: f32, y: f32, w: f32, h: f32, fit: Option<f32>) {
        let mut flags = 0u8;
        if fit.is_some() {
            flags |= 1;
        }
        if x != 0.0 || y != 0.0 {
            flags |= 2;
        }
        self.buf.reserve(26);
        self.buf.push(OP_CONTENT);
        push_u32(&mut self.buf, id);
        self.buf.push(flags);
        if flags & 2 != 0 {
            push_f32(&mut self.buf, x);
            push_f32(&mut self.buf, y);
        }
        push_f32(&mut self.buf, w);
        push_f32(&mut self.buf, h);
        if let Some(fh) = fit {
            push_f32(&mut self.buf, fh);
        }
        self.finish_op();
    }

    pub(crate) fn op_field_content(&mut self, id: u32, content: Option<ContentBox>, cell: bool) {
        self.buf.reserve(40);
        self.buf.push(OP_FIELD_CONTENT);
        push_u32(&mut self.buf, id);
        match content {
            None => self.buf.push(0),
            Some(c) => {
                let mut flags = 1u8;
                if c.padding.is_some() {
                    flags |= 2;
                }
                if cell {
                    flags |= 4;
                }
                self.buf.push(flags);
                push_f32(&mut self.buf, c.rect.x);
                push_f32(&mut self.buf, c.rect.y);
                push_f32(&mut self.buf, c.rect.width);
                push_f32(&mut self.buf, c.rect.height);
                if let Some(sides) = c.padding {
                    let mut mask = 0u8;
                    for (i, side) in sides.iter().enumerate() {
                        if side.is_some() {
                            mask |= 1 << i;
                        }
                    }
                    self.buf.push(mask);
                    for side in sides.into_iter().flatten() {
                        push_f32(&mut self.buf, side);
                    }
                }
            }
        }
        self.finish_op();
    }

    pub(crate) fn op_layout_promote(
        &mut self,
        id: u32,
        parent: u32,
        frame: [f32; 4],
        children: &[(u32, [f32; 4])],
        keep: &[u32],
    ) {
        self.buf.reserve(32 + children.len() * 20 + keep.len() * 4);
        self.buf.push(OP_LAYOUT_PROMOTE);
        push_u32(&mut self.buf, id);
        push_u32(&mut self.buf, parent);
        for v in frame {
            push_f32(&mut self.buf, v);
        }
        push_var_u32(&mut self.buf, children.len() as u32);
        for &(cid, rect) in children {
            push_u32(&mut self.buf, cid);
            for v in rect {
                push_f32(&mut self.buf, v);
            }
        }
        push_u32_slice(&mut self.buf, keep);
        self.finish_op();
    }

    pub(crate) fn op_layout_hits(&mut self, id: u32, boxes: &[HitRegion]) {
        self.buf.reserve(10 + boxes.len() * 29);
        self.buf.push(OP_LAYOUT_HITS);
        push_u32(&mut self.buf, id);
        push_var_u32(&mut self.buf, boxes.len() as u32);
        for &(before, rect, hit_id, end) in boxes {
            let mask = u8::from(before.is_some()) | (u8::from(end.is_some()) << 1);
            self.buf.push(mask);
            if let Some(b) = before {
                push_u32(&mut self.buf, b);
            }
            for v in rect {
                push_f32(&mut self.buf, v);
            }
            push_u32(&mut self.buf, hit_id);
            if let Some(e) = end {
                push_u32(&mut self.buf, e);
            }
        }
        self.finish_op();
    }

    pub(crate) fn op_layout_hits_withdrawn(&mut self, id: u32, ids: &[u32]) {
        self.buf.reserve(10 + ids.len() * 4);
        self.buf.push(OP_LAYOUT_HITS_WITHDRAWN);
        push_u32(&mut self.buf, id);
        push_u32_slice(&mut self.buf, ids);
        self.finish_op();
    }

    pub(crate) fn op_paragraph(&mut self, id: u32, runs_json: &str) {
        self.buf.reserve(10 + runs_json.len());
        self.buf.push(OP_PARAGRAPH);
        push_u32(&mut self.buf, id);
        push_str(&mut self.buf, runs_json);
        self.finish_op();
    }

    pub(crate) fn op_collections(&mut self, field: &str, records_json: &str) {
        let tag = match field {
            "items" => 0u8,
            "tables" => 1u8,
            _ => {
                self.write_raw_json(|s| {
                    s.push_str("{\"op\":\"collections\",\"");
                    s.push_str(field);
                    s.push_str("\":");
                    s.push_str(records_json);
                    s.push('}');
                });
                return;
            }
        };
        self.buf.reserve(7 + records_json.len());
        self.buf.push(OP_COLLECTIONS);
        self.buf.push(tag);
        push_str(&mut self.buf, records_json);
        self.finish_op();
    }

    pub(crate) fn op_collections_bin(&mut self, snaps: &[exact_runner::CollectionSnapshot]) {
        self.buf.reserve(20 + snaps.len() * 128);
        self.buf.push(OP_COLLECTIONS_BIN);
        let len_pos = self.buf.len();
        push_u32(&mut self.buf, 0);
        let payload_start = self.buf.len();
        push_var_u32(&mut self.buf, snaps.len() as u32);
        for c in snaps {
            push_u32(&mut self.buf, c.view);
            let mut f1 = 0u8;
            if c.axis == exact_runner::ListAxis::Horizontal {
                f1 |= 1 << 0;
            }
            if c.parent.is_some() {
                f1 |= 1 << 1;
            }
            if c.pending {
                f1 |= 1 << 2;
            }
            if c.seeking {
                f1 |= 1 << 3;
            }
            if c.waiting {
                f1 |= 1 << 4;
            }
            if c.live {
                f1 |= 1 << 5;
            }
            if c.at_end {
                f1 |= 1 << 6;
            }
            if c.window.is_some() {
                f1 |= 1 << 7;
            }
            let mut f2 = 0u8;
            if c.correction.is_some() {
                f2 |= 1 << 0;
            }
            if c.seeking || c.waiting {
                f2 |= 1 << 1;
            }
            if c.request > 0 {
                f2 |= 1 << 2;
            }
            if !c.fixed.is_empty() {
                f2 |= 1 << 3;
            }
            if c.window.as_ref().is_some_and(|w| w.visible_range.is_some()) {
                f2 |= 1 << 4;
            }
            self.buf.push(f1);
            self.buf.push(f2);
            if let Some(parent) = c.parent {
                push_u32(&mut self.buf, parent);
            }
            push_var_u64(&mut self.buf, c.revision);
            push_var_u64(&mut self.buf, c.scroll_sequence);
            push_var_u64(&mut self.buf, c.count as u64);
            push_f64(&mut self.buf, c.total_extent);
            if f2 & (1 << 1) != 0 {
                push_var_u64(&mut self.buf, c.request);
            }
            if f2 & (1 << 2) != 0 {
                push_var_u64(&mut self.buf, c.request);
            }
            if let Some(w) = &c.window {
                for pair in [w.built, w.retire, w.reveal, w.edges, w.margin] {
                    push_f64(&mut self.buf, pair[0]);
                    push_f64(&mut self.buf, pair[1]);
                }
                self.buf.push(w.mask);
                push_f64(&mut self.buf, w.lead_seconds);
                push_f64(&mut self.buf, w.max_lead);
                if let Some(vr) = w.visible_range {
                    push_f64(&mut self.buf, vr[0]);
                    push_f64(&mut self.buf, vr[1]);
                    self.buf.push(w.visible_range_mask);
                }
            }
            if !c.fixed.is_empty() {
                push_var_u32(&mut self.buf, c.fixed.len() as u32);
                for fx in &c.fixed {
                    push_u32(&mut self.buf, fx.view);
                    push_f64(&mut self.buf, fx.size);
                    push_u32_slice(&mut self.buf, &fx.roots);
                }
            }
            push_var_u32(&mut self.buf, c.rows.len() as u32);
            self.buf.reserve(c.rows.len() * 22);
            for row in &c.rows {
                push_u32(&mut self.buf, row.view);
                push_u32(&mut self.buf, row.root);
                push_var_u64(&mut self.buf, row.index as u64);
                push_f64(&mut self.buf, row.size);
                push_var_u64(&mut self.buf, row.epoch);
                self.buf.push(u8::from(row.measured));
            }
            if let Some(corr) = c.correction {
                let mut cf = 0u8;
                if corr.from.is_some() {
                    cf |= 1;
                }
                if corr.smooth {
                    cf |= 2;
                }
                if corr.to_end {
                    cf |= 4;
                }
                self.buf.push(cf);
                push_var_u64(&mut self.buf, corr.scroll_sequence);
                push_f64(&mut self.buf, corr.offset);
                if let Some(from) = corr.from {
                    push_f64(&mut self.buf, from);
                }
            }
        }
        let payload_len = (self.buf.len() - payload_start) as u32;
        self.buf[len_pos..len_pos + 4].copy_from_slice(&payload_len.to_le_bytes());
        self.finish_op();
    }

    pub(crate) fn op_svg_simple(&mut self, id: u32, payload: &[u8]) {
        self.buf.reserve(9 + payload.len());
        self.buf.push(OP_SVG_SIMPLE);
        push_u32(&mut self.buf, id);
        push_u32(&mut self.buf, payload.len() as u32);
        self.buf.extend_from_slice(payload);
        self.finish_op();
    }

    pub(crate) fn op_title(&mut self, title: Option<&str>, edited: bool) {
        let flags = u8::from(title.is_some()) | (u8::from(edited) << 1);
        self.buf.reserve(8 + title.map_or(0, str::len));
        self.buf.push(OP_TITLE);
        self.buf.push(flags);
        if let Some(t) = title {
            push_str(&mut self.buf, t);
        }
        self.finish_op();
    }

    pub(crate) fn op_roles(&mut self, entries: &[(&str, String)]) {
        let mut json = String::with_capacity(64);
        json.push('{');
        for (i, (name, colour)) in entries.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            super::quote(name, &mut json);
            json.push(':');
            json.push_str(colour);
        }
        json.push('}');
        self.buf.reserve(6 + json.len());
        self.buf.push(OP_ROLES);
        push_str(&mut self.buf, &json);
        self.finish_op();
    }

    pub(crate) fn try_reserve_ops(&mut self, ops: usize) -> Result<(), String> {
        self.ends
            .try_reserve_exact(ops)
            .map_err(|_| "native diff allocation".into())
    }

    pub(crate) fn append_checked(&mut self, other: Self, max: usize) -> Result<(), String> {
        if other.is_empty() {
            return Ok(());
        }
        let bytes = other
            .buf
            .len()
            .checked_add(other.styles_bytes)
            .and_then(|n| n.checked_add(1))
            .ok_or("native diff byte overflow")?;
        if bytes > max {
            return Err("native encoded diff capacity".into());
        }
        self.ends
            .try_reserve_exact(other.ends.len())
            .map_err(|_| "native append allocation")?;
        self.buf
            .try_reserve(other.buf.len())
            .map_err(|_| "native append allocation")?;
        self.styles
            .try_reserve(other.styles.len())
            .map_err(|_| "native append allocation")?;
        self.append_raw(other);
        Ok(())
    }

    fn append_raw(&mut self, other: Self) {
        if other.is_empty() {
            return;
        }
        let style_shift = self.styles.len() as u32;
        if !other.styles.is_empty() {
            self.styles_bytes += other.styles_bytes;
            self.styles.extend(other.styles);
            self.style_ptrs.clear();
            self.style_hashes.clear();
        }
        let base = self.buf.len();
        self.buf.extend_from_slice(&other.buf);
        let mut start = 0usize;
        for end in other.ends {
            let op_start = base + start;
            if style_shift != 0 {
                let code = self.buf[op_start];
                if code == OP_CREATE || code == OP_STYLE {
                    let s = op_start + 5;
                    let idx = u32::from_le_bytes([
                        self.buf[s],
                        self.buf[s + 1],
                        self.buf[s + 2],
                        self.buf[s + 3],
                    ]);
                    self.buf[s..s + 4].copy_from_slice(&(idx + style_shift).to_le_bytes());
                }
            }
            self.ends.push(base + end);
            start = end;
        }
    }

    pub(crate) fn prepend(&mut self, mut other: Self) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            *self = other;
            return;
        }
        let current = std::mem::take(self);
        other.append_raw(current);
        *self = other;
    }

    /// Prepend these ops (which carry no styles) into an already finished binary frame.
    pub(crate) fn prepend_to_frame(self, frame: &mut Vec<u8>) {
        if self.is_empty() {
            return;
        }
        assert!(
            frame.len() >= 14 && frame[0..2] == MAGIC,
            "expected a binary batch frame"
        );
        debug_assert!(
            self.styles.is_empty(),
            "prepended presenter ops do not carry style tables"
        );
        let ops_offset = u32::from_le_bytes([frame[2], frame[3], frame[4], frame[5]]) as usize;
        let old_count = u32::from_le_bytes([
            frame[ops_offset],
            frame[ops_offset + 1],
            frame[ops_offset + 2],
            frame[ops_offset + 3],
        ]);
        let new_count = old_count + self.ends.len() as u32;
        frame[ops_offset..ops_offset + 4].copy_from_slice(&new_count.to_le_bytes());
        let insert_at = ops_offset + 4;
        frame.splice(insert_at..insert_at, self.buf);
    }

    pub(crate) fn withhold(&mut self, keep_motion: bool) {
        if self.is_empty() {
            return;
        }
        let mut kept_buf = Vec::with_capacity(self.buf.len());
        let mut kept_ends = Vec::with_capacity(self.ends.len());
        let mut start = 0usize;
        for &end in &self.ends {
            let op = &self.buf[start..end];
            start = end;
            let keep = match op[0] {
                OP_FRAME | OP_CONTENT | OP_FIELD_CONTENT | OP_LAYOUT_HITS | OP_SVG_SIMPLE => false,
                OP_PRESENT | OP_PRESENT4 => {
                    if keep_motion {
                        true
                    } else {
                        let tag = op[5];
                        if tag <= 4 {
                            false
                        } else if tag == 0xFF {
                            // Custom property name: none of the 5 geometry names map to 0xFF.
                            true
                        } else {
                            true
                        }
                    }
                }
                OP_RAW_JSON => {
                    let json = std::str::from_utf8(&op[5..]).unwrap_or("");
                    !super::layout_geometry(json)
                        || (keep_motion && json.starts_with("{\"op\":\"present\""))
                }
                _ => true,
            };
            if keep {
                kept_buf.extend_from_slice(op);
                kept_ends.push(kept_buf.len());
            }
        }
        self.buf = kept_buf;
        self.ends = kept_ends;
    }
}

/// Serialize a binary-mode `Batch` into its complete `[0xEB, 0x01]` wire frame.
pub(crate) fn finish_binary(
    batch: super::Batch,
    ops: BinOpsBuf,
    timer_due_ms: Option<f64>,
    motion: bool,
    clock_ms: f64,
    error: Option<&str>,
) -> Vec<u8> {
    let timers = timer_due_ms.is_some()
        || batch
            .native_timers
            .as_ref()
            .is_some_and(|timers| !timers.is_empty());

    let mut flags = 0u32;
    if timers {
        flags |= FLAG_TIMERS;
    }
    if motion {
        flags |= FLAG_MOTION;
    }
    if batch.canvas {
        flags |= FLAG_CANVAS;
    }
    if batch.spatial {
        flags |= FLAG_SPATIAL;
    }
    if batch.frames {
        flags |= FLAG_FRAMES;
    }
    if batch.present_only {
        flags |= FLAG_PRESENT_ONLY;
    }
    if batch.canvas_owed {
        flags |= FLAG_CANVAS_OWED;
    }
    if batch.replaces_tree {
        flags |= FLAG_REPLACES_TREE;
    }
    if batch.layout_provisional {
        flags |= FLAG_LAYOUT_PROVISIONAL;
    }
    if batch.refused {
        flags |= FLAG_REFUSED;
    }
    if batch.controls {
        flags |= FLAG_CONTROLS;
    }
    if batch.facts {
        flags |= FLAG_FACTS;
    }
    if batch.landing {
        flags |= FLAG_LANDING;
    }
    if batch.needs_apply {
        flags |= FLAG_NEEDS_APPLY;
    }
    if batch.stored {
        flags |= FLAG_STORED;
    }
    if let Some((read, activation)) = batch.store_status {
        if read {
            flags |= FLAG_STORE_READ_PENDING;
        }
        if activation {
            flags |= FLAG_STORE_ACTIVATION_PENDING;
        }
    }

    let mut opt = OPT_CLOCK;
    if timer_due_ms.is_some() {
        opt |= OPT_TIMER_DUE_MS;
    }
    if error.is_some() {
        opt |= OPT_ERROR;
    }
    if !batch.rides.is_empty() {
        opt |= OPT_RIDES;
    }
    if batch.waits.is_some() {
        opt |= OPT_WAITS;
    }
    if batch.native_timers.is_some() {
        opt |= OPT_NATIVE_TIMERS;
    }
    if batch.seq.is_some() {
        opt |= OPT_SEQ;
    }
    if batch.wakelock.is_some() {
        opt |= OPT_WAKELOCK;
    }
    if batch.must_finish.is_some() {
        opt |= OPT_MUST_FINISH;
    }
    if batch.delivery_hold.is_some() {
        opt |= OPT_DELIVERY_HOLD;
    }
    if batch.budget_warning.is_some() {
        opt |= OPT_BUDGET_WARNING;
    }
    if !batch.alerts.is_empty() {
        opt |= OPT_ALERTS;
    }
    if !batch.journal.is_empty() {
        opt |= OPT_JOURNAL;
    }
    if !batch.announced.is_empty() {
        opt |= OPT_ANNOUNCED;
    }
    if !batch.images.is_empty() {
        opt |= OPT_CANVAS_IMAGES;
    }
    if !batch.dropped_images.is_empty() {
        opt |= OPT_CANVAS_IMAGES_DROPPED;
    }
    if batch.window_state.is_some() {
        opt |= OPT_WINDOW_STATE;
    }
    if batch.orientationlock.is_some() {
        opt |= OPT_ORIENTATIONLOCK;
    }
    if batch.route_inspectors.is_some() {
        opt |= OPT_ROUTE_INSPECTORS;
    }
    if batch.root_tabs.is_some() {
        opt |= OPT_ROOT_TABS;
    }
    if batch.segment_groups.is_some() {
        opt |= OPT_SEGMENT_GROUPS;
    }

    let mut out = Vec::with_capacity(64 + ops.styles_bytes + ops.buf.len());
    out.extend_from_slice(&MAGIC);
    push_u32(&mut out, 0); // placeholder for ops_offset at [2..6]
    push_u32(&mut out, flags); // [6..10]
    push_u32(&mut out, opt); // [10..14]

    push_f64(&mut out, clock_ms);
    if let Some(due) = timer_due_ms {
        push_f64(&mut out, due);
    }
    if let Some(err) = error {
        push_str(&mut out, err);
    }
    if !batch.rides.is_empty() {
        push_u32_slice(&mut out, &batch.rides);
    }
    if let Some(waits) = batch.waits {
        push_var_u32(&mut out, 4);
        for wait in [waits.frame, waits.update, waits.scrollend, waits.idle] {
            let v = if wait.held {
                -2.0
            } else {
                wait.due_ms.unwrap_or(-1.0)
            };
            push_f64(&mut out, v);
        }
    }
    if let Some(timers) = &batch.native_timers {
        push_var_u32(&mut out, timers.len() as u32);
        for t in timers {
            push_u32(&mut out, t.index);
            push_u64(&mut out, t.generation);
            push_f64(&mut out, t.due_ms);
            push_u32(&mut out, t.interval_ms);
            push_u32(&mut out, t.tolerance_ms);
            out.push(u8::from(t.once));
        }
    }
    if let Some((first, last)) = batch.seq {
        push_u64(&mut out, first);
        push_u64(&mut out, last);
    }
    if let Some(v) = batch.wakelock {
        out.push(u8::from(v));
    }
    if let Some(v) = batch.must_finish {
        out.push(u8::from(v));
    }
    if let Some(v) = batch.delivery_hold {
        out.push(u8::from(v));
    }
    if let Some(ref w) = batch.budget_warning {
        push_str(&mut out, w);
    }
    if !batch.alerts.is_empty() {
        push_str_list(&mut out, &batch.alerts);
    }
    if !batch.journal.is_empty() {
        push_str_list(&mut out, &batch.journal);
    }
    if !batch.announced.is_empty() {
        push_str_list(&mut out, &batch.announced);
    }
    if !batch.images.is_empty() {
        push_str_list(&mut out, &batch.images);
    }
    if !batch.dropped_images.is_empty() {
        push_str_list(&mut out, &batch.dropped_images);
    }
    if let Some(ref s) = batch.window_state {
        push_str(&mut out, s);
    }
    if let Some(ref s) = batch.orientationlock {
        push_str(&mut out, s);
    }
    if let Some(ref s) = batch.route_inspectors {
        push_str(&mut out, s);
    }
    if let Some(ref s) = batch.root_tabs {
        push_str(&mut out, s);
    }
    if let Some(ref s) = batch.segment_groups {
        push_str(&mut out, s);
    }

    // Deduplicated style table
    push_var_u32(&mut out, ops.styles.len() as u32);
    for style in &ops.styles {
        push_str(&mut out, style);
    }

    // Record ops_offset at header [2..6]
    let ops_offset = out.len() as u32;
    out[2..6].copy_from_slice(&ops_offset.to_le_bytes());

    // Op count (fixed u32 so `prepend_to_frame` updates in place) + packed ops
    push_u32(&mut out, ops.len() as u32);
    out.extend_from_slice(&ops.buf);
    out
}

/// Write `timer_due_ms` and `nativeTimers` onto a JSON batch object; returns whether any timer is armed.
pub(crate) fn write_timer_schedule_json(
    out: &mut String,
    timer_due_ms: Option<f64>,
    native_timers: Option<&[exact_runner::NativeTimer]>,
) -> bool {
    use std::fmt::Write as _;
    if let Some(due) = timer_due_ms {
        debug_assert!(due.is_finite(), "timer deadline must be finite");
        let _ = write!(out, ",\"timer_due_ms\":{due}");
    }
    if let Some(timers) = native_timers {
        out.push_str(",\"nativeTimers\":[");
        for (i, t) in timers.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            debug_assert!(t.due_ms.is_finite(), "native timer deadline must be finite");
            let _ = write!(
                out,
                "{{\"index\":{},\"generation\":\"{}\",\"due\":{},\"interval\":{},\"tolerance\":{},\"once\":{}}}",
                t.index, t.generation, t.due_ms, t.interval_ms, t.tolerance_ms, t.once
            );
        }
        out.push(']');
    }
    timer_due_ms.is_some() || native_timers.is_some_and(|timers| !timers.is_empty())
}

pub(crate) fn finish_json(
    batch: super::Batch,
    timer_due_ms: Option<f64>,
    motion: bool,
    clock_ms: f64,
    error: Option<&str>,
) -> String {
    use std::fmt::Write as _;
    let tail_hint = 256 + batch.images.iter().map(|i| i.len() + 3).sum::<usize>();
    let mut s = batch.ops.into_prefix_string(tail_hint);
    s.push(']');
    let timers = write_timer_schedule_json(&mut s, timer_due_ms, batch.native_timers.as_deref());
    if let Some(waits) = batch.waits {
        s.push_str(",\"waits\":[");
        for (i, wait) in [waits.frame, waits.update, waits.scrollend, waits.idle]
            .iter()
            .enumerate()
        {
            if i != 0 {
                s.push(',');
            }
            let value = if wait.held {
                -2.0
            } else {
                wait.due_ms.unwrap_or(-1.0)
            };
            let _ = write!(s, "{value}");
        }
        s.push(']');
    }
    if !batch.rides.is_empty() {
        s.push_str(",\"rides\":");
        super::id_list(&batch.rides, &mut s);
    }
    for (key, present) in [
        ("spatial", batch.spatial),
        ("frames", batch.frames),
        ("presentOnly", batch.present_only),
        ("canvasOwed", batch.canvas_owed),
        ("replacesTree", batch.replaces_tree),
        ("layoutProvisional", batch.layout_provisional),
        ("refused", batch.refused),
        ("controls", batch.controls),
        ("facts", batch.facts),
        ("landing", batch.landing),
        ("needsApply", batch.needs_apply),
        ("stored", batch.stored),
    ] {
        if present {
            let _ = write!(s, r#","{key}":true"#);
        }
    }
    if let Some(archive) = &batch.window_state {
        let _ = write!(s, r#","windowState":{archive}"#);
    }
    if let Some(held) = batch.wakelock {
        let _ = write!(s, ",\"wakelock\":{held}");
    }
    if let Some(lock) = &batch.orientationlock {
        let _ = write!(s, ",\"orientationlock\":{lock}");
    }
    if let Some(must) = batch.must_finish {
        let _ = write!(s, ",\"mustFinish\":{must}");
    }
    if let Some(held) = batch.delivery_hold {
        let _ = write!(s, ",\"deliveryHold\":{held}");
    }
    if let Some(warning) = &batch.budget_warning {
        s.push_str(",\"budgetWarning\":");
        super::quote(warning, &mut s);
    }
    if let Some(inspectors) = &batch.route_inspectors {
        let _ = write!(s, ",\"routeInspectors\":{inspectors}");
    }
    if let Some(tabs) = &batch.root_tabs {
        let _ = write!(s, ",\"rootTabs\":{tabs}");
    }
    if let Some(groups) = &batch.segment_groups {
        let _ = write!(s, ",\"segmentGroups\":{groups}");
    }
    for (key, srcs) in [
        ("canvasImages", &batch.images),
        ("canvasImagesDropped", &batch.dropped_images),
    ] {
        if srcs.is_empty() {
            continue;
        }
        let _ = write!(s, ",\"{key}\":[");
        for (i, src) in srcs.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            super::quote(src, &mut s);
        }
        s.push(']');
    }
    if let Some((read, activation)) = batch.store_status {
        let _ = write!(
            s,
            ",\"storeReadPending\":{read},\"storeActivationPending\":{activation}"
        );
    }
    if let Some((first, last)) = batch.seq {
        let _ = write!(s, ",\"seq\":[{first},{last}]");
    }
    for (key, lines) in [
        ("alerts", &batch.alerts),
        ("journal", &batch.journal),
        ("announced", &batch.announced),
    ] {
        if lines.is_empty() {
            continue;
        }
        let _ = write!(s, ",\"{key}\":[");
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            super::quote(line, &mut s);
        }
        s.push(']');
    }
    let _ = write!(
        s,
        ",\"timers\":{timers},\"motion\":{motion},\"canvas\":{},\"clock\":{clock_ms},\"error\":",
        batch.canvas
    );
    match error {
        Some(e) => super::quote(e, &mut s),
        None => s.push_str("null"),
    }
    s.push('}');
    s
}
