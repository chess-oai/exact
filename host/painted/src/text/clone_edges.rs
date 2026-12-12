//! Inline-box edge and `box-decoration-break: clone` room preparation for
//! painted text shaping and line extraction (CSS Fragmentation 3 §5.1,
//! LLP 1093 §5).

use super::lines::{Room, RoomKind};
use super::shaping::SplitLine;
use super::Spec;
use std::ops::Range;

/// One canonical run's cloned break insets within a hard line.
#[derive(Clone, Debug)]
pub(super) struct HardCloneSpan {
    pub range: Range<usize>,
    pub run: u32,
    pub start: f32,
    pub end: f32,
    pub join_start: f32,
    pub join_end: f32,
    pub inline_box: Option<u64>,
}

impl HardCloneSpan {
    pub(super) fn to_parley(&self) -> parley::CloneSpan {
        parley::CloneSpan {
            range: self.range.clone(),
            start: self.start,
            end: self.end,
            join_start: self.join_start,
            join_end: self.join_end,
            inline_box: self.inline_box,
        }
    }
}

/// A hard line's inline-box room (`Run::edges` and `Run::clone_edges`), each
/// static room shaped as advance on one cluster, which line breaking keeps it
/// with, plus its per-run cloned spans for soft wraps.
#[derive(Default)]
pub(super) struct Edges {
    pub rooms: Vec<Room>,
    pub box_leads: Vec<(u32, f32)>,
    pub clone_spans: Vec<HardCloneSpan>,
}

pub(super) fn run_edges(spec: &Spec, pieces: &[SplitLine<'_>]) -> Vec<Edges> {
    let mut out: Vec<Edges> = (0..pieces.len()).map(|_| Edges::default()).collect();
    if spec
        .runs
        .iter()
        .all(|r| r.edges.is_empty() && r.clone_edges.is_empty())
    {
        return out;
    }
    // Each run's first and last place: its hard line and its byte range there.
    let mut first: Vec<Option<(usize, usize)>> = vec![None; spec.runs.len()];
    let mut last: Vec<Option<(usize, usize)>> = vec![None; spec.runs.len()];
    for (h, (_, _, runs, boxes, empties)) in pieces.iter().enumerate() {
        for (range, index) in runs {
            first[*index].get_or_insert((h, range.start));
            last[*index] = Some((h, range.end));
        }
        for &(at, index) in boxes {
            first[index].get_or_insert((h, at));
            last[index] = Some((h, at));
        }
        for &(at, index) in empties {
            first[index] = Some((h, at));
        }
    }
    // A run's bytes in hard line `h`: the characters its room is drawn beside.
    let span = |h: usize, index: usize| {
        let mut owned = pieces[h].2.iter().filter(|(_, i)| *i == index);
        let lo = owned.next().map(|(r, _)| r.clone());
        lo.map(|lo| {
            let hi = owned.next_back().map_or(lo.end, |(r, _)| r.end);
            lo.start..hi
        })
    };
    for (index, run) in spec.runs.iter().enumerate() {
        if run.inline.is_some() {
            if run.edges.start != 0.0 {
                if let Some(h) = pieces.iter().position(|p| p.3.iter().any(|b| b.1 == index)) {
                    out[h].box_leads.push((index as u32, run.edges.start));
                }
            }
            continue;
        }
        if run.text.is_empty() {
            let room = run.edges.start + run.edges.end;
            if let Some((h, at)) = first[index].filter(|_| room != 0.0) {
                let text = &pieces[h].1;
                let (at, kind) = if at < text.len() {
                    (at, RoomKind::Before)
                } else if let Some((before, _)) = text[..at].char_indices().last() {
                    (before, RoomKind::After)
                } else if text.is_empty() && pieces[h].3.is_empty() {
                    (0, RoomKind::Before)
                } else {
                    continue;
                };
                out[h].rooms.push(Room {
                    at,
                    w: room,
                    run: index as u32,
                    kind,
                    span: at..at,
                });
            }
            continue;
        }
        if run.edges.start != 0.0 {
            if let Some((h, start)) = first[index] {
                if let Some(span) = span(h, index) {
                    out[h].rooms.push(Room {
                        at: start,
                        w: run.edges.start,
                        run: index as u32,
                        kind: RoomKind::Start,
                        span,
                    });
                }
            }
        }
        if run.edges.end != 0.0 {
            if let Some((h, end)) = last[index] {
                let at = pieces[h].1[..end].char_indices().last().map(|(at, _)| at);
                if let (Some(at), Some(span)) = (at, span(h, index)) {
                    out[h].rooms.push(Room {
                        at,
                        w: run.edges.end,
                        run: index as u32,
                        kind: RoomKind::End,
                        span,
                    });
                }
            }
        }
    }

    // Hard breaks (`\n`) split a paragraph into separate Parley layouts before
    // line breaking: add static cloned start/end rooms where a hard break falls
    // inside a cloned inline box, and record per-run `HardCloneSpan`s for soft
    // wraps inside each hard line.
    let hard_count = pieces.len();
    for (h, (_, text, runs, boxes, _)) in pieces.iter().enumerate() {
        if h > 0 {
            if let Some((range, index)) = runs.iter().find(|(r, _)| !r.is_empty()) {
                let c = spec.runs[*index].clone_edges;
                let starts_earlier = first[*index].is_some_and(|(fh, _)| fh < h);
                let (w, kind) = if starts_earlier {
                    (c.start, RoomKind::CloneStart)
                } else {
                    (c.join_start, RoomKind::JoinStart)
                };
                if w != 0.0 {
                    if let Some(span) = span(h, *index) {
                        out[h].rooms.push(Room {
                            at: range.start,
                            w,
                            run: *index as u32,
                            kind,
                            span,
                        });
                    }
                }
            }
        }
        if h + 1 < hard_count {
            if let Some((range, index)) = runs.iter().rev().find(|(r, _)| !r.is_empty()) {
                let c = spec.runs[*index].clone_edges;
                let ends_later = last[*index].is_some_and(|(lh, _)| lh > h);
                let (w, kind) = if ends_later {
                    (c.end, RoomKind::CloneEnd)
                } else {
                    (c.join_end, RoomKind::JoinEnd)
                };
                if w != 0.0 {
                    if let (Some((at, _)), Some(span)) =
                        (text[..range.end].char_indices().last(), span(h, *index))
                    {
                        out[h].rooms.push(Room {
                            at,
                            w,
                            run: *index as u32,
                            kind,
                            span,
                        });
                    }
                }
            }
        }
        for (range, index) in runs {
            let c = spec.runs[*index].clone_edges;
            if !c.is_empty() && !range.is_empty() {
                if let Some(prev) = out[h]
                    .clone_spans
                    .last_mut()
                    .filter(|s| s.inline_box.is_none() && s.run == *index as u32)
                {
                    prev.range.end = prev.range.end.max(range.end);
                } else {
                    out[h].clone_spans.push(HardCloneSpan {
                        range: range.clone(),
                        run: *index as u32,
                        start: c.start,
                        end: c.end,
                        join_start: c.join_start,
                        join_end: c.join_end,
                        inline_box: None,
                    });
                }
            }
        }
        for &(at, index) in boxes {
            let c = spec.runs[index].clone_edges;
            if !c.is_empty() {
                out[h].clone_spans.push(HardCloneSpan {
                    range: at..at,
                    run: index as u32,
                    start: 0.0,
                    end: 0.0,
                    join_start: c.join_start,
                    join_end: c.join_end,
                    inline_box: Some(index as u64),
                });
            }
        }
    }

    for edges in &mut out {
        // In logical order: by place, then by run (a stable sort).
        edges.rooms.sort_by_key(|r| r.at);
    }
    out
}

/// Synthesize dynamic cloned break rooms for one Parley visual line from its
/// `line.clone_insets()`.
pub(super) fn dynamic_clone_rooms(
    line: &parley::Line<'_, u32>,
    text: &str,
    preserves: bool,
    spans: &[HardCloneSpan],
    out: &mut Vec<Room>,
) {
    let (clone_start, clone_end) = line.clone_insets();
    if (clone_start == 0.0 && clone_end == 0.0) || spans.is_empty() {
        return;
    }
    let range = line.text_range();
    if clone_start != 0.0 && !range.is_empty() {
        let start_byte = range.start;
        if let Some(span) = spans.iter().find(|s| {
            s.inline_box.is_none() && s.range.start <= start_byte && start_byte < s.range.end
        }) {
            let kind = if start_byte == span.range.start {
                RoomKind::JoinStart
            } else {
                RoomKind::CloneStart
            };
            out.push(Room {
                at: start_byte,
                w: clone_start,
                run: span.run,
                kind,
                span: span.range.clone(),
            });
        }
    }
    if clone_end != 0.0 && !range.is_empty() {
        let break_byte = if line.break_reason() == parley::BreakReason::Explicit {
            text[range.start..range.end]
                .char_indices()
                .last()
                .map_or(range.end, |(i, _)| range.start + i)
        } else {
            range.end
        };
        let visible_end = if preserves {
            break_byte
        } else {
            text[..break_byte].trim_end_matches([' ', '\t']).len()
        };
        let target_end = if visible_end > range.start {
            visible_end
        } else {
            break_byte
        };
        if let Some((offset, _)) = text[range.start..target_end].char_indices().last() {
            let at = range.start + offset;
            if let Some(span) = spans
                .iter()
                .find(|s| s.inline_box.is_none() && s.range.start <= at && at < s.range.end)
            {
                let kind = if target_end == span.range.end {
                    RoomKind::JoinEnd
                } else {
                    RoomKind::CloneEnd
                };
                out.push(Room {
                    at,
                    w: clone_end,
                    run: span.run,
                    kind,
                    // Exclude hanging trailing whitespace after `target_end` so
                    // `lines::place` puts the cloned end room right beside the
                    // last visible glyph.
                    span: span.range.start..target_end.min(span.range.end),
                });
            }
        }
    }
}
