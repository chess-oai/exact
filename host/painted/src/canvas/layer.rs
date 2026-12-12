//! The recorder's layers (`crate::host::lower`): a node its reader animates
//! is drawn by reference (`LAYER_REF`) from its row, its drawing sent apart
//! (`LAYER_SET`) only when it changes, with the transform, pivot and base
//! values the reader moves it from. A layer no kept row or frame draws any
//! more is freed (`LAYER_FREE`); its keyframes (`TRACKS`) come from the host
//! after the paint.
use super::{Recorder, ViewId, NATIVE, RESTORE};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use tiny_skia::Transform;

/// `[29, id]`: draw layer `id` here (its reader's node, recorded from the
/// last `LAYER_SET`).
pub(super) const LAYER_REF: u32 = 29;
/// `[30, id, len, m0..m5, px, py, tx, ty, scaleX, rotate, opacity, r, dash, scaleY,
/// at, ops…]`: a layer's matrix (points → the stream's pixels), its pivot and
/// base values in points before the matrix (`dash`: path units per dash
/// offset unit), where its drawing's dash phase is (a word index into the
/// ops, or `u32::MAX`), then its drawing.
pub(super) const LAYER_SET: u32 = 30;
pub(super) const HEADER_WORDS: usize = 17;
/// `[31, id, len, words…]`: a layer's keyframes (`Host::layer_tracks`);
/// none: it shows its base values.
pub(crate) const TRACKS: u32 = 31;
/// `[32, id]`: layer `id` is gone.
pub(super) const LAYER_FREE: u32 = 32;
/// `[33, lo, hi]`: the monotonic clock's nanoseconds at the host's zero, so
/// the reader samples tracks on the engine's clock.
pub(crate) const CLOCK: u32 = 33;
/// `[34, id, tx, ty, scaleX, rotate, opacity, r, dash, scaleY]`: a live layer's
/// updated base values when its recorded drawing is unchanged.
pub(super) const LAYER_BASE: u32 = 34;

/// Inputs to the scalar tracks sent to the Android layer player. CSS permits implicit
/// keyframes at the underlying value and percentages of the current transform box.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Basis {
    pub(super) base: [f32; 8],
    pub(super) reference: (f32, f32),
}

thread_local! {
    /// The layers alive after the last finished recording: id, node, base.
    pub(crate) static ALIVE: RefCell<Vec<(u32, u64, Basis)>> = const { RefCell::new(Vec::new()) };
}

/// The recorder's layer state.
#[derive(Default)]
pub(super) struct Layers {
    ids: HashMap<u64, u32>,
    info: HashMap<u32, (u64, Basis)>,
    next: u32,
    /// Each layer's static drawing `(m, pivot, dash, body)` and `base[0..8]` as last sent.
    sent: HashMap<u32, (Vec<u32>, [u32; 8])>,
    /// Layers recording, innermost last.
    open: Vec<Open>,
    /// `LAYER_SET`s to write after the row (or the outermost layer).
    pub(super) sets: Vec<u32>,
    /// The layers each kept row draws, those the recording row draws, and
    /// those drawn outside rows this frame.
    rows: HashMap<u32, Vec<u32>>,
    row: Vec<u32>,
    frame: Vec<u32>,
}

struct Open {
    id: u32,
    dash: Option<u32>,
    /// Opened inside a row. One opened outside may draw a row, whose body
    /// leaves the layer's ops once the row is kept.
    in_row: bool,
    header: Vec<u32>,
    ops: Vec<u32>,
    matrix: Option<[f32; 6]>,
    emitted: Vec<bool>,
}

impl Layers {
    pub(super) fn any_native(
        &self,
        mut ops: &[u32],
        pred: &dyn Fn(ViewId, u32, &[u32], usize) -> bool,
    ) -> bool {
        while let Some(next) = super::stream::end(ops, 0) {
            let hit = match ops[0] {
                NATIVE => pred(ops[1], ops[2] & 255, &ops[16..next], ops[15] as usize),
                LAYER_REF => self
                    .sent
                    .get(&ops[1])
                    .is_some_and(|(layer, _)| self.any_native(&layer[9..], pred)),
                super::shared::SET => super::shared::set_body(&ops[..next])
                    .is_some_and(|body| self.any_native(body, pred)),
                _ => false,
            };
            if hit {
                return true;
            }
            ops = &ops[next..];
        }
        false
    }

    pub(super) fn shared_ancestors(&self) -> Vec<u32> {
        self.open.iter().map(|layer| layer.id).collect()
    }
    pub(super) fn open_len(&self) -> usize {
        self.open.len()
    }
    /// Clips open around the innermost recording layer opened since `from`.
    pub(super) fn clips_outside(&self, from: usize) -> usize {
        self.open
            .get(from..)
            .and_then(|s| s.last())
            .map_or(0, |o| o.emitted.len())
    }
    pub(super) fn clip_depths(&self, from: usize) -> impl Iterator<Item = usize> + '_ {
        self.open
            .get(from..)
            .into_iter()
            .flatten()
            .map(|o| o.emitted.len())
    }

    pub(super) fn needs_world(&self) -> bool {
        self.sent
            .values()
            .any(|(ops, _)| super::stream::needs_world(&ops[9..]))
    }

    pub(super) fn unlayered(&self) -> bool {
        self.open.is_empty()
    }

    pub(super) fn row_has_layers(&self) -> bool {
        !self.row.is_empty()
    }

    /// A new frame: nothing open, nothing drawn outside rows yet.
    pub(super) fn begin(&mut self) {
        self.open.clear();
        self.sets.clear();
        self.frame.clear();
        self.row.clear();
    }

    /// The recording row ended as kept row `id`.
    pub(super) fn row_end(&mut self, id: u32) {
        self.rows.insert(id, std::mem::take(&mut self.row));
    }

    /// Row `id` is drawn this frame: its layers are alive while the reader
    /// draws it, which it does until the next stream even when the row is
    /// freed in this one (a row the painter could not keep: one with a
    /// hosted field or a caret is recorded again at every paint and freed
    /// at its end). Counted by the row's freeing alone, such a row's layers
    /// were freed in the stream that set them, and got no tracks.
    pub(super) fn row_drawn(&mut self, id: u32) {
        if let Some(layers) = self.rows.get(&id) {
            self.frame.extend(layers);
        }
    }

    /// Kept row `id` is gone.
    pub(super) fn row_free(&mut self, id: u32) {
        self.rows.remove(&id);
    }

    /// The innermost open layer is recorded again by its reader in a colour
    /// transition's colours.
    pub(super) fn note_recolored(&mut self) {
        if let Some(open) = self.open.last_mut() {
            open.dash.get_or_insert(RECOLORED);
        }
    }

    /// A dash phase is written at `at` (an index into the recording ops):
    /// the innermost open layer's first is the one its reader moves, unless
    /// it is in a row that layer draws (`in_row`, the layer opened outside
    /// one), which is not in the layer's ops once kept.
    pub(super) fn note_dash(&mut self, at: usize, in_row: bool) {
        if let Some(open) = self.open.last_mut().filter(|o| o.in_row || !in_row) {
            open.dash.get_or_insert(at as u32);
        }
    }
}

/// In a `LAYER_SET`'s dash word: no dash, and the reader keeps the drawing
/// to record it again in a transition's colours (`crate::host::lower`).
pub(super) const RECOLORED: u32 = u32::MAX - 1;

impl Recorder {
    /// Open layer `key` (see [`crate::paint::Backend::layer_begin`]).
    pub(super) fn layer_open(
        &mut self,
        key: u64,
        ts: Transform,
        pivot: (f32, f32),
        reference: (f32, f32),
        base: [f32; 8],
    ) {
        // The clips around the layer stay where they are while the reader
        // moves it: written before it, never in its drawing, where the
        // first drawing that needs them would put them (a clipped spinner
        // turned its container's clip with it). Written whole, not as the
        // drawing's bounds need: the layer moves past them.
        if !self.clips.is_empty() {
            self.materialize(self.clips.len() - 1);
        }
        let l = &mut self.layers;
        let id = *l.ids.entry(key).or_insert_with(|| {
            l.next += 1;
            l.next
        });
        l.info.insert(id, (key, Basis { base, reference }));
        let in_row = self.row.is_some();
        if in_row {
            l.row.push(id);
        } else {
            l.frame.push(id);
        }
        self.ops.extend([LAYER_REF, id]);
        let s = self.scale;
        let m = [
            ts.sx * s,
            ts.ky * s,
            ts.kx * s,
            ts.sy * s,
            (ts.tx - self.origin.0) * s,
            (ts.ty - self.origin.1) * s,
        ];
        let header = m
            .into_iter()
            .chain([pivot.0, pivot.1])
            .chain(base)
            .map(f32::to_bits)
            .collect();
        let emitted = self.clips.iter().map(|c| c.emitted()).collect();
        let ops = std::mem::take(&mut self.ops);
        let matrix = self.matrix.take();
        self.layers.open.push(Open {
            id,
            dash: None,
            in_row,
            header,
            ops,
            matrix,
            emitted,
        });
    }

    /// Close the innermost open layer.
    pub(super) fn layer_close(&mut self) {
        let Some(Open {
            id,
            dash,
            header,
            ops,
            matrix,
            emitted,
            ..
        }) = self.layers.open.pop()
        else {
            return;
        };
        // Clips the drawing wrote close inside the layer: outside, pending again.
        for i in (0..self.clips.len()).rev() {
            if self.clips[i].emitted() && !emitted.get(i).copied().unwrap_or(false) {
                self.ops.push(RESTORE);
                self.clips[i].reopen();
            }
        }
        let body = std::mem::replace(&mut self.ops, ops);
        self.matrix = matrix;
        let dash_word = dash.unwrap_or(u32::MAX);
        let base_words: [u32; 8] = header[8..16].try_into().expect("8 base words");
        let mut static_part = Vec::with_capacity(9 + body.len());
        static_part.extend_from_slice(&header[..8]);
        static_part.push(dash_word);
        static_part.extend_from_slice(&body);
        let l = &mut self.layers;
        match l.sent.get_mut(&id) {
            Some((prev_static, prev_base)) if *prev_static == static_part => {
                if *prev_base != base_words {
                    l.sets.extend([LAYER_BASE, id]);
                    l.sets.extend_from_slice(&base_words);
                    *prev_base = base_words;
                }
            }
            _ => {
                let len = header.len() + 1 + body.len();
                l.sets.extend([LAYER_SET, id, len as u32]);
                l.sets.extend_from_slice(&header);
                l.sets.push(dash_word);
                l.sets.extend_from_slice(&body);
                l.sent.insert(id, (static_part, base_words));
            }
        }
        // Outside rows and other layers, the drawing follows at once.
        if self.row.is_none() && l.open.is_empty() {
            let sets = std::mem::take(&mut l.sets);
            self.ops.extend(sets);
        }
    }

    /// At the frame's end: free layers nothing draws, and publish the rest.
    pub(super) fn layers_finish(&mut self) {
        let l = &mut self.layers;
        let alive: HashSet<u32> = l.rows.values().flatten().chain(&l.frame).copied().collect();
        let dead: Vec<u32> = l
            .info
            .keys()
            .filter(|id| !alive.contains(id))
            .copied()
            .collect();
        for id in dead {
            if let Some((key, _)) = l.info.remove(&id) {
                l.ids.remove(&key);
            }
            l.sent.remove(&id);
            self.ops.extend([LAYER_FREE, id]);
        }
        let list = l
            .info
            .iter()
            .map(|(id, (key, base))| (*id, *key, *base))
            .collect();
        ALIVE.with(|a| *a.borrow_mut() = list);
    }
}

#[cfg(test)]
#[path = "layer_tests.rs"]
mod tests;
