//! Character ownership shared by inline backgrounds and client rectangles.
use super::{LayoutGlyph, LayoutRun, Paragraph, RoomKind};
use crate::paint::Rect4;
use std::ops::Range;

pub(super) struct Ownership {
    pub text: String,
    pub runs: Vec<(Range<usize>, usize)>,
    pub hard: Vec<Range<usize>>,
}

pub(super) struct Piece {
    pub lo: f32,
    pub hi: f32,
    pub run: usize,
}

impl Ownership {
    pub fn new(p: &Paragraph) -> Self {
        let text: String = p.runs().iter().map(|r| r.text.as_str()).collect();
        let mut offset = 0;
        let runs = p
            .runs()
            .iter()
            .enumerate()
            .map(|(i, run)| {
                let start = offset;
                offset += run.text.len();
                (start..offset, i)
            })
            .collect();
        let hard = p
            .source
            .data
            .lines
            .iter()
            .map(|line| line.start..line.start + line.text.len())
            .collect();
        Self { text, runs, hard }
    }

    fn overlaps(&self, range: Range<usize>) -> impl Iterator<Item = (Range<usize>, usize)> + '_ {
        let from = self.runs.partition_point(|(r, _)| r.end <= range.start);
        self.runs[from..]
            .iter()
            .take_while(move |(r, _)| r.start < range.end)
            .filter_map(move |(r, run)| {
                let part = r.start.max(range.start)..r.end.min(range.end);
                (!part.is_empty()).then_some((part, *run))
            })
    }

    /// Background paint divides a cross-run ligature by characters in its
    /// bidi direction, without reshaping the paragraph.
    pub fn pieces(&self, g: &LayoutGlyph, range: Range<usize>) -> Vec<Piece> {
        let chars = self.text[range.clone()].chars().count() as f32;
        let mut near = 0.;
        self.overlaps(range)
            .map(|(part, run)| {
                let far = near + self.text[part].chars().count() as f32 / chars * g.w;
                let (lo, hi) = if g.level % 2 == 1 {
                    (g.x + g.w - far, g.x + g.w - near)
                } else {
                    (g.x + near, g.x + far)
                };
                near = far;
                Piece { lo, hi, run }
            })
            .collect()
    }

    /// Chrome's inline client rectangles give a cluster's advance to its
    /// first character's run. Later runs have insertion boxes at its end.
    pub fn cluster_pieces(&self, g: &LayoutGlyph, range: Range<usize>) -> Vec<Piece> {
        let start = range.start;
        let end_x = if g.level % 2 == 1 { g.x } else { g.x + g.w };
        self.overlaps(range)
            .map(|(part, run)| {
                let (lo, hi) = if part.start == start {
                    (g.x, g.x + g.w)
                } else {
                    (end_x, end_x)
                };
                Piece { lo, hi, run }
            })
            .collect()
    }

    pub fn base(&self, p: &Paragraph, line: &LayoutRun<'_>) -> usize {
        if p.flow.as_ref().is_some_and(|f| !f.incomplete) {
            0
        } else {
            self.hard[line.line_i].start
        }
    }
}

/// How far an inline box's border box stands out from its text: past its
/// first and last characters (`NodeRef::inline_background_reach`), above
/// and below its content area (`NodeRef::inline_background_block_reach`),
/// and per-run cloned break reach (`NodeRef::inline_clone_reach_at`).
#[derive(Clone, Debug, Default)]
pub(crate) struct BoxReach {
    pub sides: exact_kernel::InlineEdges,
    pub above: f32,
    pub below: f32,
    /// Per-run `(run_index, clone_reach, join_clone_reach)` when this box or
    /// any descendant inside it uses `box-decoration-break: clone`.
    pub clone_reaches: Vec<(usize, exact_kernel::InlineEdges, exact_kernel::InlineEdges)>,
}

impl Paragraph {
    /// Where the run `run`, which has no text, stands: its line and the x of
    /// its content edge, inside its room (`Run::edges`) as the line draws
    /// it, its start edge on its paragraph's start side; and whether that
    /// paragraph is right to left. With no room, before the character after
    /// it, else after the one before it.
    pub(super) fn empty_run_place(
        &self,
        ownership: &Ownership,
        run: usize,
    ) -> Option<(usize, f32, bool)> {
        let rtl = self.source.spec.direction == exact_kernel::Direction::Rtl;
        let edges = self.source.spec.runs.get(run)?.edges;
        for (i, line) in self.layout_runs().enumerate() {
            if let Some(room) = line.rooms.iter().find(|r| r.run as usize == run) {
                let x = if rtl {
                    room.x + room.w - edges.start
                } else {
                    room.x + edges.start
                };
                return Some((i, x, rtl));
            }
        }
        let at = ownership.runs.get(run)?.0.start;
        let mut after = None;
        for (i, line) in self.layout_runs().enumerate() {
            let base = ownership.base(self, &line);
            for g in line.glyphs {
                let range = g.range();
                let glyph_rtl = g.level % 2 == 1;
                if base + range.start == at && !range.is_empty() {
                    return Some((i, if glyph_rtl { g.x + g.w } else { g.x }, rtl));
                }
                if base + range.end == at && !range.is_empty() {
                    after = Some((i, if glyph_rtl { g.x } else { g.x + g.w }, rtl));
                }
            }
        }
        after
    }

    /// Border-box spans on each line for an inline node whose runs carry no
    /// text (`start == end`) but hold one or more padded/bordered empty rooms.
    fn empty_room_spans(
        &self,
        runs: &Range<usize>,
        reach: &BoxReach,
        paragraph_rtl: bool,
        mut visit_rooms: impl FnMut(usize, &mut dyn FnMut(usize, super::lines::LayoutRoom)),
    ) -> Vec<(usize, f32, f32)> {
        let mut by_line: Vec<(usize, f32, f32)> = Vec::new();
        for r in runs.clone() {
            let Some(spec_run) = self.source.spec.runs.get(r) else {
                continue;
            };
            if spec_run.inline.is_some() {
                continue;
            }
            let edges = spec_run.edges;
            let start_take = if r == runs.start {
                reach.sides.start
            } else {
                edges.start
            };
            let end_take = if r + 1 == runs.end {
                reach.sides.end
            } else {
                edges.end
            };
            let (before, after) = if paragraph_rtl {
                (end_take, start_take)
            } else {
                (start_take, end_take)
            };
            visit_rooms(r, &mut |line, room| {
                let cx = if paragraph_rtl {
                    room.x + room.w - edges.start
                } else {
                    room.x + edges.start
                };
                let (lo, hi) = (cx - before, cx + after);
                by_line.push((line, lo.min(hi), lo.max(hi)));
            });
        }
        if by_line.is_empty() {
            return by_line;
        }
        by_line.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let mut merged: Vec<(usize, f32, f32)> = Vec::new();
        for (line, lo, hi) in by_line {
            match merged.last_mut() {
                Some((prev_line, _, prev_hi)) if *prev_line == line && lo <= *prev_hi + 0.01 => {
                    *prev_hi = prev_hi.max(hi);
                }
                _ => merged.push((line, lo, hi)),
            }
        }
        merged
    }

    pub(crate) fn inline_metrics(&self, style: exact_kernel::TextStyle) -> (f32, f32) {
        let (ascent, descent, _) = self
            .source
            .catalog
            .borrow_mut()
            .font_metrics(&super::Run::from_style("", style));
        (ascent, descent)
    }

    fn room_span(
        ownership: &Ownership,
        room: &super::lines::LayoutRoom,
        runs: &Range<usize>,
        start: usize,
        end: usize,
        reach: &BoxReach,
        paragraph_rtl: bool,
    ) -> Option<(f32, f32)> {
        let run = room.run as usize;
        let (chars, _) = ownership.runs.get(run).filter(|_| runs.contains(&run))?;
        let clone_entry = || {
            reach
                .clone_reaches
                .iter()
                .find(|(r, _, _)| *r == run)
                .map(|(_, cr, jr)| (*cr, *jr))
        };
        let w = match room.kind {
            RoomKind::Start if chars.start == start => reach.sides.start,
            RoomKind::End if chars.end == end => reach.sides.end,
            RoomKind::Start | RoomKind::End => room.w,
            RoomKind::CloneStart => clone_entry().map_or(0.0, |(cr, _)| cr.start),
            RoomKind::CloneEnd => clone_entry().map_or(0.0, |(cr, _)| cr.end),
            RoomKind::JoinStart if chars.start > start => {
                clone_entry().map_or(0.0, |(_, jr)| jr.start)
            }
            RoomKind::JoinEnd if chars.end < end => clone_entry().map_or(0.0, |(_, jr)| jr.end),
            RoomKind::JoinStart | RoomKind::JoinEnd => 0.0,
            _ => room.w,
        }
        .min(room.w);
        if start == end || w <= 0. {
            return None;
        }
        let text_left = room.kind.is_start() == paragraph_rtl;
        let lo = match room.kind {
            RoomKind::Before | RoomKind::After => room.x,
            _ if !text_left => room.x + room.w - w,
            _ => room.x,
        };
        Some((lo, lo + w))
    }

    fn piece_span(
        (mut lo, mut hi): (f32, f32),
        rtl: bool,
        first: bool,
        last: bool,
        reach: &BoxReach,
        end_room: f32,
    ) -> (f32, f32) {
        // Text flowed around shapes draws only a start room, before its run's first glyph.
        if first {
            if rtl {
                hi += reach.sides.start;
            } else {
                lo -= reach.sides.start;
            }
        }
        if last {
            let past = reach.sides.end - end_room;
            if rtl {
                lo -= past;
            } else {
                hi += past;
            }
        }
        (lo, hi)
    }

    /// Byte range and x position of the preserved hard line break ending `line`,
    /// if any: at the line's logical end, or at `line.line_x` on an empty line.
    fn hard_break_fragment(
        ownership: &Ownership,
        line: &LayoutRun<'_>,
        logical_end: usize,
    ) -> Option<(Range<usize>, f32)> {
        let ended = ownership.hard[line.line_i].end;
        let next = ownership.hard.get(line.line_i + 1);
        let broken = ended..next.map_or(ownership.text.len(), |h| h.start);
        if broken.is_empty() {
            return None;
        }
        let x = (line.glyphs.iter())
            .find(|g| g.end as usize == logical_end)
            .map_or(
                line.line_x,
                |g| if g.level % 2 == 1 { g.x } else { g.x + g.w },
            );
        Some((broken, x))
    }

    /// Each contiguous fragment of the addressed inline's border box: its
    /// own ascent and descent and `reach.above` and `reach.below` down, its
    /// glyphs across, and `reach.sides` past its first and last characters
    /// (CSS 2 §10.6.1, §8.6), as Chrome's `getClientRects` answers. Line
    /// height places its baseline; it does not size the box.
    pub(crate) fn inline_rects(
        &self,
        runs: Range<usize>,
        metrics: (f32, f32),
        reach: &BoxReach,
    ) -> Vec<(usize, Rect4)> {
        let ownership = Ownership::new(self);
        self.inline_rects_with(&ownership, runs, metrics, reach)
    }

    fn inline_rects_with(
        &self,
        ownership: &Ownership,
        runs: Range<usize>,
        metrics: (f32, f32),
        reach: &BoxReach,
    ) -> Vec<(usize, Rect4)> {
        let start = ownership
            .runs
            .get(runs.start)
            .map_or(ownership.text.len(), |r| r.0.start);
        let end = runs
            .clone()
            .last()
            .and_then(|i| ownership.runs.get(i))
            .map_or(start, |r| r.0.end);
        let flowed = self.flow.as_ref().is_some_and(|f| !f.incomplete);
        let paragraph_rtl = self.source.spec.direction == exact_kernel::Direction::Rtl;
        // Flowed text: the room after its last glyph, which no glyph there has.
        let end_room = runs
            .clone()
            .rev()
            .find(|i| ownership.runs.get(*i).is_some_and(|r| !r.0.is_empty()))
            .and_then(|i| self.source.spec.runs.get(i))
            .map_or(0., |r| r.edges.end);
        let (ascent, descent) = (metrics.0 + reach.above, metrics.1 + reach.below);
        let rect = |x, y, width| (x, y - ascent, width, ascent + descent);
        let mut out = Vec::new();
        let mut line_y = Vec::new();
        let mut first_at_start = None;
        let mut last_at_end = None;
        let mut insertion = None;
        let mut previous = None;
        let mut lines = self.layout_runs().enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            line_y.push(line.line_y);
            let base = ownership.base(self, &line);
            let logical_end = line
                .glyphs
                .iter()
                .map(|g| g.end as usize)
                .max()
                .unwrap_or(0);
            let trim = if self.source.spec.white_space.model().preserves() {
                logical_end
            } else {
                line.text[..logical_end].trim_end_matches([' ', '\t']).len()
            };
            let mut spans = Vec::new();
            for g in line.glyphs {
                let local = g.range();
                if local.is_empty() {
                    continue;
                }
                let range = base + local.start..base + local.end;
                let rtl = g.level % 2 == 1;
                if start == end {
                    let start_x = if rtl { g.x + g.w } else { g.x };
                    let end_x = if rtl { g.x } else { g.x + g.w };
                    if start == range.start && first_at_start.is_none() {
                        first_at_start = Some((i, start_x));
                    }
                    if start == range.end {
                        last_at_end = Some((i, end_x));
                    }
                    if range.start <= start && start <= range.end && insertion.is_none() {
                        let x = if start == range.start { start_x } else { end_x };
                        insertion = Some((i, rect(x, line.line_y, 0.)));
                    }
                    if range.end <= start {
                        previous = Some((i, rect(end_x, line.line_y, 0.)));
                    }
                }
                if g.w <= 0. || local.start >= trim {
                    continue;
                }
                let first = flowed && range.contains(&start);
                let last = flowed && end > start && range.contains(&(end - 1));
                for piece in ownership.cluster_pieces(g, range.clone()) {
                    if !runs.contains(&piece.run) {
                        continue;
                    }
                    spans.push(Self::piece_span(
                        (piece.lo, piece.hi),
                        rtl,
                        first,
                        last,
                        reach,
                        end_room,
                    ));
                }
            }
            for room in line.rooms {
                if let Some(span) =
                    Self::room_span(ownership, room, &runs, start, end, reach, paragraph_rtl)
                {
                    spans.push(span);
                }
            }
            // A hard break the run owns ends this line: its fragment here is
            // empty, at the line's logical end, as Chrome's client rectangle
            // of a preserved line break is (on an empty line where alignment
            // put it, as an empty run's insertion box is). The paragraph's
            // final break has no hard line after it. Flowed text collapses its
            // hard breaks.
            let ends_hard_line = lines
                .peek()
                .is_none_or(|(_, next)| next.line_i != line.line_i);
            if spans.is_empty() && start < end && !flowed && ends_hard_line {
                if let Some((broken, x)) = Self::hard_break_fragment(ownership, &line, logical_end)
                {
                    if broken.start < end && start < broken.end {
                        spans.push((x, x));
                    }
                }
            }
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f32, f32)> = Vec::new();
            for (lo, hi) in spans {
                match merged.last_mut() {
                    Some(last) if lo <= last.1 + 0.01 => last.1 = last.1.max(hi),
                    _ => merged.push((lo, hi)),
                }
            }
            out.extend(
                merged
                    .into_iter()
                    .map(|(lo, hi)| (i, rect(lo, line.line_y, hi - lo))),
            );
            if start == end && insertion.is_none() && line.glyphs.is_empty() && base == start {
                insertion = Some((i, rect(line.line_x, line.line_y, 0.)));
            }
        }
        if start == end {
            // A run with no text: all its sibling empty rooms merged per line,
            // else its border box around its insertion point.
            let room_spans = self.empty_room_spans(&runs, reach, paragraph_rtl, |r, emit| {
                for (i, line) in self.layout_runs().enumerate() {
                    for room in line.rooms {
                        if room.run as usize == r {
                            emit(i, *room);
                        }
                    }
                }
            });
            if !room_spans.is_empty() {
                return room_spans
                    .into_iter()
                    .map(|(i, lo, hi)| (i, rect(lo, line_y[i], hi - lo)))
                    .collect();
            }
            if let Some((i, x)) = first_at_start.or(last_at_end) {
                let (before, after) = if paragraph_rtl {
                    (reach.sides.end, reach.sides.start)
                } else {
                    (reach.sides.start, reach.sides.end)
                };
                return vec![(i, rect(x - before, line_y[i], before + after))];
            }
            return insertion.or(previous).into_iter().collect();
        }
        out
    }

    /// Single-pass [`Self::inline_rects`] for many inline nodes in one paragraph.
    pub(crate) fn inline_rects_batch<'a>(
        &self,
        items: impl IntoIterator<Item = (Range<usize>, (f32, f32), &'a BoxReach)>,
    ) -> Vec<Vec<(usize, Rect4)>> {
        let items: Vec<_> = items.into_iter().collect();
        let ownership = Ownership::new(self);
        let n_runs = ownership.runs.len();
        let flowed = self.flow.as_ref().is_some_and(|f| !f.incomplete);
        let paragraph_rtl = self.source.spec.direction == exact_kernel::Direction::Rtl;
        let run_bounds = |runs: &Range<usize>| {
            let start = ownership
                .runs
                .get(runs.start)
                .map_or(ownership.text.len(), |r| r.0.start);
            let end = runs
                .clone()
                .last()
                .and_then(|i| ownership.runs.get(i))
                .map_or(start, |r| r.0.end);
            (start, end)
        };
        let mut empty_starts: Vec<usize> = items
            .iter()
            .filter_map(|(runs, ..)| {
                let (start, end) = run_bounds(runs);
                (start == end).then_some(start)
            })
            .collect();
        empty_starts.sort_unstable();
        empty_starts.dedup();
        let track_empty = !empty_starts.is_empty();
        let mut first_at_start: Vec<Option<(usize, f32)>> = vec![None; empty_starts.len()];
        let mut last_at_end: Vec<Option<(usize, f32)>> = vec![None; empty_starts.len()];
        let mut insertion: Vec<Option<(usize, f32)>> = vec![None; empty_starts.len()];
        // `(range.end, layout_seq, line_i, end_x)` for the `previous` fallback when `insertion` is absent.
        let mut glyph_ends: Vec<(usize, usize, usize, f32)> = Vec::new();
        let mut glyph_seq = 0usize;

        let mut line_y = Vec::new();
        let mut run_pieces = vec![Vec::new(); n_runs];
        let mut run_rooms = vec![Vec::new(); n_runs];
        let mut hard_breaks: Vec<(Range<usize>, usize, f32)> = Vec::new();
        let mut lines = self.layout_runs().enumerate().peekable();
        while let Some((i, line)) = lines.next() {
            line_y.push(line.line_y);
            let base = ownership.base(self, &line);
            let logical_end = line
                .glyphs
                .iter()
                .map(|g| g.end as usize)
                .max()
                .unwrap_or(0);
            let trim = if self.source.spec.white_space.model().preserves() {
                logical_end
            } else {
                line.text[..logical_end].trim_end_matches([' ', '\t']).len()
            };
            for g in line.glyphs {
                let local = g.range();
                if local.is_empty() {
                    continue;
                }
                let range = base + local.start..base + local.end;
                let rtl = g.level % 2 == 1;
                if track_empty {
                    let start_x = if rtl { g.x + g.w } else { g.x };
                    let end_x = if rtl { g.x } else { g.x + g.w };
                    let lo = empty_starts.partition_point(|&s| s < range.start);
                    let hi = empty_starts.partition_point(|&s| s <= range.end);
                    for idx in lo..hi {
                        let s = empty_starts[idx];
                        if s == range.start && first_at_start[idx].is_none() {
                            first_at_start[idx] = Some((i, start_x));
                        }
                        if s == range.end {
                            last_at_end[idx] = Some((i, end_x));
                        }
                        if insertion[idx].is_none() {
                            let x = if s == range.start { start_x } else { end_x };
                            insertion[idx] = Some((i, x));
                        }
                    }
                    glyph_ends.push((range.end, glyph_seq, i, end_x));
                    glyph_seq += 1;
                }
                if g.w <= 0. || local.start >= trim {
                    continue;
                }
                for piece in ownership.cluster_pieces(g, range.clone()) {
                    if let Some(bucket) = run_pieces.get_mut(piece.run) {
                        bucket.push((i, piece.lo, piece.hi, range.start, range.end, rtl));
                    }
                }
            }
            for room in line.rooms {
                if let Some(bucket) = run_rooms.get_mut(room.run as usize) {
                    bucket.push((i, *room));
                }
            }
            let ends_hard_line = lines
                .peek()
                .is_none_or(|(_, next)| next.line_i != line.line_i);
            if !flowed && ends_hard_line {
                if let Some((broken, x)) = Self::hard_break_fragment(&ownership, &line, logical_end)
                {
                    debug_assert!(hard_breaks
                        .last()
                        .is_none_or(|(prev, ..)| prev.end <= broken.start));
                    hard_breaks.push((broken, i, x));
                }
            }
            if track_empty && line.glyphs.is_empty() {
                if let Ok(idx) = empty_starts.binary_search(&base) {
                    if insertion[idx].is_none() {
                        insertion[idx] = Some((i, line.line_x));
                    }
                }
            }
        }
        if !glyph_ends.is_empty() {
            glyph_ends.sort_unstable_by_key(|&(end, seq, ..)| (end, seq));
            let mut best = glyph_ends[0];
            for entry in &mut glyph_ends {
                if entry.1 > best.1 {
                    best = *entry;
                } else {
                    entry.1 = best.1;
                    entry.2 = best.2;
                    entry.3 = best.3;
                }
            }
        }
        let mut spans = Vec::new();
        items
            .into_iter()
            .map(|(runs, metrics, reach)| {
                let (start, end) = run_bounds(&runs);
                let (ascent, descent) = (metrics.0 + reach.above, metrics.1 + reach.below);
                if start == end {
                    let rect =
                        |x: f32, y: f32, width: f32| (x, y - ascent, width, ascent + descent);
                    let idx = empty_starts
                        .binary_search(&start)
                        .expect("empty start indexed");
                    let room_spans =
                        self.empty_room_spans(&runs, reach, paragraph_rtl, |r, emit| {
                            if let Some(rooms) = run_rooms.get(r) {
                                for &(i, room) in rooms {
                                    emit(i, room);
                                }
                            }
                        });
                    if !room_spans.is_empty() {
                        return room_spans
                            .into_iter()
                            .map(|(i, lo, hi)| (i, rect(lo, line_y[i], hi - lo)))
                            .collect();
                    }
                    if let Some((i, x)) = first_at_start[idx].or(last_at_end[idx]) {
                        let (before, after) = if paragraph_rtl {
                            (reach.sides.end, reach.sides.start)
                        } else {
                            (reach.sides.start, reach.sides.end)
                        };
                        return vec![(i, rect(x - before, line_y[i], before + after))];
                    }
                    let fallback = insertion[idx].or_else(|| {
                        let p = glyph_ends.partition_point(|e| e.0 <= start);
                        (p > 0).then(|| {
                            let e = glyph_ends[p - 1];
                            (e.2, e.3)
                        })
                    });
                    return fallback
                        .map(|(i, x)| (i, rect(x, line_y[i], 0.)))
                        .into_iter()
                        .collect();
                }
                let end_room = runs
                    .clone()
                    .rev()
                    .find(|i| ownership.runs.get(*i).is_some_and(|r| !r.0.is_empty()))
                    .and_then(|i| self.source.spec.runs.get(i))
                    .map_or(0., |r| r.edges.end);
                spans.clear();
                for r in runs.clone() {
                    if let Some(pieces) = run_pieces.get(r) {
                        for &(line, lo, hi, rstart, rend, rtl) in pieces {
                            let first = flowed && (rstart..rend).contains(&start);
                            let last = flowed && (rstart..rend).contains(&(end - 1));
                            let (lo, hi) =
                                Self::piece_span((lo, hi), rtl, first, last, reach, end_room);
                            spans.push((line, lo, hi));
                        }
                    }
                    if let Some(rooms) = run_rooms.get(r) {
                        for (line, room) in rooms {
                            if let Some((lo, hi)) = Self::room_span(
                                &ownership,
                                room,
                                &runs,
                                start,
                                end,
                                reach,
                                paragraph_rtl,
                            ) {
                                spans.push((*line, lo, hi));
                            }
                        }
                    }
                }
                spans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
                if !hard_breaks.is_empty() {
                    let existing = spans.len();
                    let first = hard_breaks.partition_point(|(broken, ..)| broken.end <= start);
                    for (broken, line, x) in &hard_breaks[first..] {
                        if broken.start >= end {
                            break;
                        }
                        if spans[..existing]
                            .binary_search_by_key(line, |&(l, ..)| l)
                            .is_err()
                        {
                            spans.push((*line, *x, *x));
                        }
                    }
                    if spans.len() > existing {
                        spans.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
                    }
                }
                let mut merged: Vec<(usize, f32, f32)> = Vec::new();
                for &(line, lo, hi) in &spans {
                    match merged.last_mut() {
                        Some(last) if last.0 == line && lo <= last.2 + 0.01 => {
                            last.2 = last.2.max(hi);
                        }
                        _ => merged.push((line, lo, hi)),
                    }
                }
                merged
                    .into_iter()
                    .map(|(line, lo, hi)| {
                        (line, (lo, line_y[line] - ascent, hi - lo, ascent + descent))
                    })
                    .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::{catalog, Run, TextEngine};
    use exact_kernel::{StyleProps, TextStyle, WhiteSpace};

    #[test]
    fn inline_frame_ownership_keeps_separator_offsets_and_empty_lines() {
        let mut engine = TextEngine::with_catalog(catalog::Catalog::from_bytes(
            &[
                include_bytes!("../../../../scripts/fixtures/fonts/assets/DejaVuSans.ttf")
                    .as_slice(),
            ],
            "DejaVu Sans",
        ));
        let style = StyleProps::default().with_rows(|rows| {
            rows.white_space = WhiteSpace::Pre;
        });
        // Only `\n` splits hard lines (#436); `\r` stays at the end of its
        // preceding hard line (with zero advance) and non-LF separators do not
        // split hard lines at all.
        let build = |engine: &mut TextEngine, text: &str| {
            let mut spec = crate::paint::text_spec(&style, "");
            spec.runs = text
                .chars()
                .map(|c| Run::from_style(&c.to_string(), TextStyle::from_style(&style)))
                .collect();
            let p = engine.paragraph(&spec, Some(300.));
            Ownership::new(&p)
        };
        assert_eq!(build(&mut engine, "a\n\nb").hard, [0..1, 2..2, 3..4]);
        assert_eq!(build(&mut engine, "a\r\n\r\nb").hard, [0..2, 3..4, 5..6]);
        for sep in [
            "\r", "\u{c}", "\u{b}", "\u{1c}", "\u{1d}", "\u{1e}", "\u{85}", "\u{2028}", "\u{2029}",
        ] {
            let text = format!("a{sep}{sep}b");
            assert_eq!(
                build(&mut engine, &text).hard,
                std::slice::from_ref(&(0..text.len())),
                "{sep:?}"
            );
        }
    }

    #[test]
    fn inline_rects_batch_matches_single_and_scales_with_empty_runs() {
        let mut engine = TextEngine::with_catalog(catalog::Catalog::from_bytes(
            &[
                include_bytes!("../../../../scripts/fixtures/fonts/assets/DejaVuSans.ttf")
                    .as_slice(),
            ],
            "DejaVu Sans",
        ));
        let ltr = StyleProps::default();
        let pre = StyleProps::default().with_rows(|rows| {
            rows.white_space = WhiteSpace::Pre;
        });
        let pre_center = StyleProps::default().with_rows(|rows| {
            rows.white_space = WhiteSpace::Pre;
            rows.text_align = exact_kernel::TextAlign::Center;
        });
        let rtl = StyleProps::default().with_rows(|rows| {
            rows.direction = exact_kernel::Direction::Rtl;
        });

        type RunSpec<'a> = (&'a str, f32, f32);
        let cases: &[(&str, &StyleProps, &[RunSpec<'_>])] = &[
            (
                "mixed_empty_ltr",
                &ltr,
                &[
                    ("", 0., 0.),
                    ("Alpha ", 0., 0.),
                    ("", 4., 6.),
                    ("", 0., 0.),
                    ("Beta", 0., 0.),
                    ("", 0., 0.),
                ],
            ),
            (
                "empty_lines_pre",
                &pre,
                &[
                    ("a\n", 0., 0.),
                    ("", 0., 0.),
                    ("\n", 0., 0.),
                    ("", 0., 0.),
                    ("b", 0., 0.),
                ],
            ),
            (
                "centered_empty_and_breaks_pre",
                &pre_center,
                &[
                    ("a\r", 0., 0.),
                    ("\n", 0., 0.),
                    ("", 0., 0.),
                    ("\n", 0., 0.),
                    ("b", 0., 0.),
                    ("\n", 0., 0.),
                ],
            ),
            (
                "rtl_with_empties",
                &rtl,
                &[
                    ("", 0., 0.),
                    ("שלום ", 0., 0.),
                    ("", 3., 5.),
                    ("עולם", 0., 0.),
                    ("", 0., 0.),
                ],
            ),
        ];
        for &(name, style, runs) in cases {
            let mut spec = crate::paint::text_spec(style, "");
            let ts = TextStyle::from_style(style);
            spec.runs = runs
                .iter()
                .map(|&(text, start, end)| {
                    let mut r = Run::from_style(text, ts);
                    r.edges = exact_kernel::InlineEdges { start, end };
                    r
                })
                .collect();
            let p = engine.paragraph(&spec, Some(200.));
            let metrics = p.inline_metrics(ts);
            let reaches: Vec<BoxReach> = runs
                .iter()
                .map(|&(_, start, end)| BoxReach {
                    sides: exact_kernel::InlineEdges { start, end },
                    ..Default::default()
                })
                .collect();
            let mut queries: Vec<(Range<usize>, (f32, f32), &BoxReach)> = (0..runs.len())
                .map(|i| (i..i + 1, metrics, &reaches[i]))
                .collect();
            queries.push((0..runs.len(), metrics, &reaches[0]));
            queries.push((0..0, metrics, &reaches[0]));
            let batched = p.inline_rects_batch(queries.iter().cloned());
            for ((range, m, reach), got) in queries.iter().zip(batched) {
                let want = p.inline_rects(range.clone(), *m, reach);
                assert_eq!(got, want, "{name} range={range:?}");
            }
        }

        // 1,024 alternating word/empty pairs must index in one shared pass, not O(N^2).
        let mut spec = crate::paint::text_spec(&ltr, "");
        let ts = TextStyle::from_style(&ltr);
        spec.runs = (0..1024)
            .flat_map(|_| [Run::from_style("word ", ts), Run::from_style("", ts)])
            .collect();
        let p = engine.paragraph(&spec, Some(300.));
        let metrics = p.inline_metrics(ts);
        let reach = BoxReach::default();
        let batched =
            p.inline_rects_batch((0..spec.runs.len()).map(|i| (i..i + 1, metrics, &reach)));
        assert_eq!(batched.len(), 2048);
        for idx in [0, 1, 1023, 1024, 2046, 2047] {
            assert_eq!(
                batched[idx],
                p.inline_rects(idx..idx + 1, metrics, &reach),
                "1024-pair run {idx}"
            );
        }
    }

    #[test]
    fn inline_parent_over_multiple_padded_empty_children_merges_all_rooms_ltr_and_rtl() {
        let mut engine = TextEngine::with_catalog(catalog::Catalog::from_bytes(
            &[
                include_bytes!("../../../../scripts/fixtures/fonts/assets/DejaVuSans.ttf")
                    .as_slice(),
            ],
            "DejaVu Sans",
        ));
        for rtl in [false, true] {
            let style = StyleProps::default().with_rows(|rows| {
                if rtl {
                    rows.direction = exact_kernel::Direction::Rtl;
                }
            });
            let ts = TextStyle::from_style(&style);
            // Outer has margin-start=6, pad-start=4, pad-end=6 around empty
            // children a (pad 3/2) and b (pad 5/7):
            // run 0 edges = (6+4+3=13, 2), run 1 edges = (5, 7+6=13).
            let mut spec = crate::paint::text_spec(&style, "");
            let mut a = Run::from_style("", ts);
            a.edges = exact_kernel::InlineEdges {
                start: 13.0,
                end: 2.0,
            };
            let mut b = Run::from_style("", ts);
            b.edges = exact_kernel::InlineEdges {
                start: 5.0,
                end: 13.0,
            };
            spec.runs = vec![a, b];
            assert!(!spec.is_empty());

            let p = engine.paragraph(&spec, Some(200.0));
            let metrics = p.inline_metrics(ts);
            let outer_reach = BoxReach {
                sides: exact_kernel::InlineEdges {
                    start: 7.0,
                    end: 13.0,
                },
                ..Default::default()
            };
            let a_reach = BoxReach {
                sides: exact_kernel::InlineEdges {
                    start: 3.0,
                    end: 2.0,
                },
                ..Default::default()
            };
            let b_reach = BoxReach {
                sides: exact_kernel::InlineEdges {
                    start: 5.0,
                    end: 7.0,
                },
                ..Default::default()
            };
            let queries = [
                (0..2, metrics, &outer_reach),
                (0..1, metrics, &a_reach),
                (1..2, metrics, &b_reach),
            ];
            let batched = p.inline_rects_batch(queries.clone());
            for ((range, m, reach), got) in queries.into_iter().zip(&batched) {
                assert_eq!(
                    got,
                    &p.inline_rects(range.clone(), m, reach),
                    "rtl={rtl} {range:?}"
                );
            }
            // Outer border box spans 4 + (3+2) + (5+7) + 6 = 27, excluding outer margin 6.
            assert_eq!(batched[0].len(), 1);
            assert!(
                (batched[0][0].1 .2 - 27.0).abs() < 0.01,
                "rtl={rtl} outer={:?}",
                batched[0]
            );
            assert!(
                (batched[1][0].1 .2 - 5.0).abs() < 0.01,
                "rtl={rtl} a={:?}",
                batched[1]
            );
            assert!(
                (batched[2][0].1 .2 - 12.0).abs() < 0.01,
                "rtl={rtl} b={:?}",
                batched[2]
            );
        }
    }
}
