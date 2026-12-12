//! The editor drawn as source lines: each line's paragraph style and its text
//! cut into segments of one style, hidden syntax included. A host draws a
//! line per `\n`-separated source line, so its text is always the source.

use exact_markdown::{Paragraph, ParagraphKind as K, Range};

use crate::projection::Deco;
use crate::text::utf8;
use crate::Editor;

/// A segment's code units are hidden syntax (the rest are `exact_markdown`'s
/// span flags: bold, italic, code, strike, link, image, marker).
pub const HIDDEN: u8 = 128;

/// Line flags.
pub mod flags {
    /// A code block or table line: monospace, with a block background.
    pub const CODE: u8 = 1;
    /// Hidden entirely: a code fence.
    pub const COLLAPSED: u8 = 2;
    /// The first line of a code background.
    pub const CODE_FIRST: u8 = 4;
    /// The last line of a code background.
    pub const CODE_LAST: u8 = 8;
    /// A list item's line, indented by its depth.
    pub const LIST: u8 = 16;
}

/// One source line as drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The line's first code unit.
    pub start: u32,
    /// One past its last, before the `\n`.
    pub end: u32,
    /// Heading level, or zero.
    pub heading: u8,
    /// Block quote depth.
    pub quote: u8,
    /// List depth.
    pub depth: u8,
    /// [`flags`].
    pub flags: u8,
    /// What its paragraph draws before it, on its first line.
    pub deco: Option<Deco>,
    /// `(start, end, style)`: covering `start..end` in order, no gaps. An
    /// atom's source is one [`HIDDEN`] segment, drawn as its box.
    pub segments: Vec<(u32, u32, u8)>,
    /// The line's atoms (LLP 1045.000): `(start, end, kind, style)`, the
    /// style the span flags its whole label takes.
    pub atoms: Vec<(u32, u32, usize, u8)>,
}

// Each list is ordered and disjoint. Keep the entries crossing the right
// boundary for the next query.
fn overlapping<'a, T>(items: &mut &'a [T], within: Range, range: impl Fn(&T) -> Range) -> &'a [T] {
    while items.first().is_some_and(|x| range(x).end <= within.start) {
        *items = &items[1..];
    }
    &items[..items
        .iter()
        .take_while(|x| range(x).start < within.end)
        .count()]
}

impl Editor {
    /// The source with every hidden code unit removed and each atom as its
    /// label: what a person reads.
    pub fn visible_text(&self) -> String {
        // Hidden clusters drop out; each atom is its label. Neither overlaps
        // the other, and both are sorted.
        let mut skips: Vec<(u32, u32, Option<&str>)> = self
            .proj
            .clusters
            .iter()
            .map(|&(a, b)| (a, b, None))
            .collect();
        skips.extend(
            self.styled
                .atoms
                .iter()
                .map(|a| (a.range.start, a.range.end, Some(a.label.as_str()))),
        );
        skips.sort_by_key(|k| k.0);
        let mut out = String::new();
        let mut at = 0;
        for (a, b, label) in skips {
            out.push_str(&utf8(&self.source()[at as usize..a as usize]));
            out.push_str(label.unwrap_or(""));
            at = b;
        }
        out.push_str(&utf8(&self.source()[at as usize..]));
        out
    }

    pub(crate) fn plain_atom_labels(&self, (from, to): (u32, u32)) -> String {
        if from == to {
            return String::new();
        }
        let source = self.source();
        let mut units = Vec::new();
        let mut at = from;
        for atom in self
            .atoms()
            .iter()
            .filter(|a| a.range.start < to && a.range.end > from)
        {
            units.extend_from_slice(&source[at as usize..atom.range.start.max(from) as usize]);
            units.extend(atom.label.encode_utf16());
            at = atom.range.end.min(to);
        }
        units.extend_from_slice(&source[at as usize..to as usize]);
        crate::text::utf8(&units)
    }

    /// The source as lines to draw.
    pub fn lines(&self) -> Vec<Line> {
        let src = self.source();
        let (st, proj) = (&self.styled, &self.proj);
        let len = src.len() as u32;
        let mut starts = vec![0u32];
        starts.extend(
            src.iter()
                .enumerate()
                .filter(|(_, &c)| c == 10)
                .map(|(i, _)| i as u32 + 1),
        );
        let n = starts.len();
        let end_of = |i: usize| if i + 1 < n { starts[i + 1] - 1 } else { len };
        let mut para: Vec<Option<&Paragraph>> = vec![None; n];
        let mut li = 0;
        for p in &st.paragraphs {
            while li < n && end_of(li) < p.range.start {
                li += 1;
            }
            let mut k = li;
            while k < n && starts[k] <= p.range.end {
                para[k] = Some(p);
                k += 1;
            }
        }
        let mut spans = st.spans.as_slice();
        let mut runs = proj.runs.as_slice();
        let mut atoms = st.atoms.as_slice();
        let mut lines = Vec::with_capacity(n);
        for (i, &a) in starts.iter().enumerate() {
            let b = end_of(i);
            let bounds = Range::new(a, b);
            let here = overlapping(&mut spans, bounds, |s| s.range);
            let hidden = overlapping(&mut runs, bounds, |r| Range::new(r.start, r.end));
            let boxes = overlapping(&mut atoms, bounds, |x| x.range);
            let mut pending = boxes;
            let edges = here
                .iter()
                .filter(|s| overlapping(&mut pending, s.range, |x| x.range).is_empty())
                .flat_map(|s| [s.range.start, s.range.end])
                .chain(hidden.iter().flat_map(|r| [r.start, r.end]))
                .chain(boxes.iter().flat_map(|x| [x.range.start, x.range.end]));
            let mut cuts = Vec::with_capacity(2 * (1 + here.len() + hidden.len() + boxes.len()));
            cuts.extend(edges.chain([a, b]).map(|x| x.clamp(a, b)));
            cuts.sort_unstable();
            cuts.dedup();
            let (mut labels, mut marks, mut styles) = (boxes, hidden, here);
            let segments = cuts
                .windows(2)
                .map(|w| {
                    let (s, e) = (w[0], w[1]);
                    let part = Range::new(s, e);
                    let style = if !overlapping(&mut labels, part, |x| x.range).is_empty()
                        || !overlapping(&mut marks, part, |r| Range::new(r.start, r.end)).is_empty()
                    {
                        HIDDEN
                    } else {
                        overlapping(&mut styles, part, |sp| sp.range)
                            .first()
                            .filter(|sp| sp.range.start <= s && e <= sp.range.end)
                            .map_or(0, |sp| sp.style)
                    };
                    (s, e, style)
                })
                .collect();
            let mut formats = here;
            let mut line = Line {
                start: a,
                end: b,
                heading: 0,
                quote: 0,
                depth: 0,
                flags: 0,
                deco: None,
                segments,
                atoms: boxes
                    .iter()
                    .map(|x| {
                        // The formats every span over the atom shares.
                        let style = overlapping(&mut formats, x.range, |sp| sp.range)
                            .iter()
                            .map(|sp| sp.style)
                            .reduce(|f, g| f & g)
                            .unwrap_or(0);
                        (x.range.start, x.range.end, x.kind, style)
                    })
                    .collect(),
            };
            if let Some(p) = para[i] {
                match p.kind {
                    K::Heading(level) => line.heading = level,
                    K::Code(_) | K::Table => line.flags |= flags::CODE,
                    K::Fence => line.flags |= flags::COLLAPSED,
                    K::Bullet | K::Ordered | K::Task(_) => {
                        line.flags |= flags::LIST;
                        line.depth = p.depth;
                    }
                    _ => {}
                }
                line.quote = p.quote;
                if a <= p.range.start {
                    line.deco = proj
                        .decorations
                        .binary_search_by_key(&p.range.start, |d| d.0)
                        .ok()
                        .map(|k| proj.decorations[k].1);
                }
            }
            lines.push(line);
        }
        let code = |l: Option<&Line>| l.is_some_and(|l| l.flags & flags::CODE != 0);
        for i in 0..lines.len() {
            if code(lines.get(i)) {
                if i == 0 || !code(lines.get(i - 1)) {
                    lines[i].flags |= flags::CODE_FIRST;
                }
                if !code(lines.get(i + 1)) {
                    lines[i].flags |= flags::CODE_LAST;
                }
            }
        }
        lines
    }
}
