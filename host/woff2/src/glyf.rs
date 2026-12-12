//! The transformed glyf, loca and hmtx tables rebuilt as TrueType stores
//! them (WOFF2, "Transformed glyf table format", "Transformed hmtx table
//! format"; OpenType, "glyf", "loca" and "hmtx").

use crate::{Error, Reader, MAX_SFNT_BYTES};

/// The rebuilt glyf and loca tables, and each glyph's least x, which a
/// transformed hmtx table leaves out as its left side bearing.
pub(crate) struct Glyphs {
    pub glyf: Vec<u8>,
    pub loca: Vec<u8>,
    pub x_mins: Vec<i16>,
}

// A simple glyph's point flags (OpenType "glyf").
const ON_CURVE: u8 = 0x01;
const X_SHORT: u8 = 0x02;
const Y_SHORT: u8 = 0x04;
const REPEAT: u8 = 0x08;
const X_SAME_OR_POSITIVE: u8 = 0x10;
const Y_SAME_OR_POSITIVE: u8 = 0x20;
const OVERLAP_SIMPLE: u8 = 0x40;

// A composite glyph's component flags (OpenType "glyf").
const ARGS_ARE_WORDS: u16 = 0x0001;
const HAVE_A_SCALE: u16 = 0x0008;
const MORE_COMPONENTS: u16 = 0x0020;
const HAVE_X_AND_Y_SCALE: u16 = 0x0040;
const HAVE_TWO_BY_TWO: u16 = 0x0080;
const HAVE_INSTRUCTIONS: u16 = 0x0100;

/// The transformed glyf table's streams, each read in glyph order.
struct Streams<'a> {
    contours: Reader<'a>,
    points: Reader<'a>,
    flags: Reader<'a>,
    glyph: Reader<'a>,
    composite: Reader<'a>,
    bbox: Reader<'a>,
    instructions: Reader<'a>,
}

/// Rebuild glyf and loca from `transformed`, the stored glyf table. `head_format`
/// is head's `indexToLocFormat` and `loca_bytes` the loca table's original
/// length, both of which the transformed table must agree with.
pub(crate) fn glyphs(
    transformed: &[u8],
    head_format: u16,
    loca_bytes: u32,
) -> Result<Glyphs, Error> {
    let mut header = Reader::new(transformed, "its glyf table's header ends early");
    let _reserved = header.u16()?;
    let options = header.u16()?;
    let count = usize::from(header.u16()?);
    let index_format = header.u16()?;
    let mut sizes = [0; 7];
    for size in &mut sizes {
        *size = header.u32()? as usize;
    }
    let mut rest = Reader::new(
        &transformed[header.position()..],
        "its glyf table's streams run past its end",
    );
    let mut stream = |size, short| Ok::<_, Error>(Reader::new(rest.take(size)?, short));
    let mut s = Streams {
        contours: stream(sizes[0], "its contour counts end early")?,
        points: stream(sizes[1], "its contours' point counts end early")?,
        flags: stream(sizes[2], "its point flags end early")?,
        glyph: stream(sizes[3], "its glyph stream ends early")?,
        composite: stream(sizes[4], "its composite glyphs end early")?,
        bbox: stream(sizes[5], "its bounding boxes end early")?,
        instructions: stream(sizes[6], "its instructions end early")?,
    };
    // Bit i, most significant first, of the bitmaps that lead the bounding
    // box stream and follow the instructions.
    let bit = |bitmap: &[u8], i: usize| bitmap[i / 8] & (0x80 >> (i % 8)) != 0;
    let with_bbox = s.bbox.take(count.div_ceil(32) * 4)?;
    let overlap = if options & 1 != 0 {
        Some(rest.take(count.div_ceil(8))?)
    } else {
        None
    };
    if index_format > 1 {
        return Err(Error::Malformed(
            "its glyf table names a loca format OpenType does not define",
        ));
    }
    if index_format != head_format {
        return Err(Error::Malformed(
            "its glyf and head tables name different loca formats",
        ));
    }
    // A glyph starts at a multiple of two bytes under the short loca
    // format, which stores half of each offset, so every font that format
    // holds still fits it rebuilt; under the long format, at a multiple of
    // four, as OpenType recommends.
    let (entry_bytes, alignment) = if index_format == 0 { (2, 2) } else { (4, 4) };
    if loca_bytes as usize != (count + 1) * entry_bytes {
        return Err(Error::Malformed(
            "its loca table's length is not its glyph count's",
        ));
    }
    let mut glyf = Vec::new();
    let mut offsets = Vec::with_capacity(count + 1);
    let mut x_mins = Vec::with_capacity(count);
    let mut points = Vec::new();
    for i in 0..count {
        offsets.push(glyf.len());
        let boxed = bit(with_bbox, i);
        let x_min = match s.contours.i16()? {
            0 if boxed => return Err(Error::Malformed("an empty glyph has a bounding box")),
            0 => 0,
            -1 if !boxed => return Err(Error::Malformed("a composite glyph has no bounding box")),
            -1 => composite(&mut s, &mut glyf)?,
            contours @ 1.. => {
                let overlaps = overlap.is_some_and(|bitmap| bit(bitmap, i));
                simple(contours, boxed, overlaps, &mut s, &mut points, &mut glyf)?
            }
            _ => {
                return Err(Error::Malformed(
                    "a glyph's contour count is negative but not -1",
                ))
            }
        };
        x_mins.push(x_min);
        glyf.resize(glyf.len().next_multiple_of(alignment), 0);
        if glyf.len() > MAX_SFNT_BYTES {
            return Err(Error::TooLarge);
        }
    }
    offsets.push(glyf.len());
    let mut loca = Vec::with_capacity(loca_bytes as usize);
    if index_format == 0 {
        if glyf.len() > 2 * usize::from(u16::MAX) {
            return Err(Error::Malformed(
                "its glyphs outgrow the short loca format it names",
            ));
        }
        offsets
            .iter()
            .for_each(|&o| loca.extend(((o / 2) as u16).to_be_bytes()));
    } else {
        offsets
            .iter()
            .for_each(|&o| loca.extend((o as u32).to_be_bytes()));
    }
    debug_assert!(offsets.iter().all(|o| o % alignment == 0));
    debug_assert_eq!(loca.len(), loca_bytes as usize);
    debug_assert_eq!(x_mins.len(), count);
    Ok(Glyphs { glyf, loca, x_mins })
}

/// A point of a simple glyph, at its absolute position.
#[derive(Clone, Copy)]
struct Point {
    x: i16,
    y: i16,
    on_curve: bool,
}

/// Write a simple glyph of `contours` contours; its least x.
fn simple(
    contours: i16,
    boxed: bool,
    overlaps: bool,
    s: &mut Streams<'_>,
    points: &mut Vec<Point>,
    out: &mut Vec<u8>,
) -> Result<i16, Error> {
    debug_assert!(contours > 0);
    let header_at = out.len();
    out.extend([0; 10]);
    let mut total = 0usize;
    for _ in 0..contours {
        let count = usize::from(s.points.u16_255()?);
        if count == 0 {
            return Err(Error::Malformed("a glyph has a contour without points"));
        }
        total += count;
        // A contour's end is a 16-bit point index.
        if total > 1 << 16 {
            return Err(Error::Malformed(
                "a glyph has more points than TrueType can number",
            ));
        }
        out.extend(((total - 1) as u16).to_be_bytes());
    }
    points.clear();
    let (mut x, mut y) = (0i32, 0i32);
    for _ in 0..total {
        let flag = s.flags.u8()?;
        let (dx, dy) = triplet(flag & 0x7f, &mut s.glyph)?;
        x += dx;
        y += dy;
        let (Ok(px), Ok(py)) = (i16::try_from(x), i16::try_from(y)) else {
            return Err(Error::Malformed(
                "a glyph's point lies outside TrueType's coordinates",
            ));
        };
        points.push(Point {
            x: px,
            y: py,
            on_curve: flag & 0x80 == 0,
        });
    }
    let instructions = s.glyph.u16_255()?;
    out.extend(instructions.to_be_bytes());
    out.extend_from_slice(s.instructions.take(usize::from(instructions))?);
    let bbox = if boxed {
        [s.bbox.i16()?, s.bbox.i16()?, s.bbox.i16()?, s.bbox.i16()?]
    } else {
        bounds(points)
    };
    encode_points(points, overlaps, out)?;
    let mut header = Vec::with_capacity(10);
    header.extend(contours.to_be_bytes());
    bbox.iter().for_each(|v| header.extend(v.to_be_bytes()));
    out[header_at..header_at + 10].copy_from_slice(&header);
    Ok(bbox[0])
}

/// The least box holding `points`: x min, y min, x max, y max.
fn bounds(points: &[Point]) -> [i16; 4] {
    let Some(first) = points.first() else {
        return [0; 4];
    };
    points.iter().fold(
        [first.x, first.y, first.x, first.y],
        |[x0, y0, x1, y1], p| [x0.min(p.x), y0.min(p.y), x1.max(p.x), y1.max(p.y)],
    )
}

/// A simple glyph's flags, then its x and y deltas, as TrueType packs them.
fn encode_points(points: &[Point], overlaps: bool, out: &mut Vec<u8>) -> Result<(), Error> {
    let mut flags = Vec::with_capacity(points.len());
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    let (mut last_x, mut last_y) = (0i16, 0i16);
    for (i, p) in points.iter().enumerate() {
        let mut flag = if p.on_curve { ON_CURVE } else { 0 };
        if i == 0 && overlaps {
            flag |= OVERLAP_SIMPLE;
        }
        flag |= delta(
            i32::from(p.x) - i32::from(last_x),
            X_SHORT,
            X_SAME_OR_POSITIVE,
            &mut xs,
        )?;
        flag |= delta(
            i32::from(p.y) - i32::from(last_y),
            Y_SHORT,
            Y_SAME_OR_POSITIVE,
            &mut ys,
        )?;
        flags.push(flag);
        (last_x, last_y) = (p.x, p.y);
    }
    // A run of one flag is written once, then the count that repeats it.
    let mut i = 0;
    while i < flags.len() {
        let flag = flags[i];
        let run = flags[i..]
            .iter()
            .take(256)
            .take_while(|&&f| f == flag)
            .count();
        if run > 1 {
            out.extend([flag | REPEAT, (run - 1) as u8]);
        } else {
            out.push(flag);
        }
        i += run;
    }
    out.extend(xs);
    out.extend(ys);
    Ok(())
}

/// One coordinate delta into `out`, as a byte when it fits one; the flag
/// bits that say how.
fn delta(delta: i32, short: u8, same_or_positive: u8, out: &mut Vec<u8>) -> Result<u8, Error> {
    if delta == 0 {
        return Ok(same_or_positive);
    }
    if let Ok(magnitude) = u8::try_from(delta.unsigned_abs()) {
        out.push(magnitude);
        return Ok(short | if delta > 0 { same_or_positive } else { 0 });
    }
    let delta = i16::try_from(delta)
        .map_err(|_| Error::Malformed("a glyph's points lie farther apart than TrueType stores"))?;
    out.extend(delta.to_be_bytes());
    Ok(0)
}

/// One point's x and y deltas from its flag (`0..128`) and the bytes it
/// takes from the glyph stream (WOFF2, "Decoding of variable-length X and Y
/// coordinates"). The flag's low bit is x's sign and its next y's: set is
/// positive.
fn triplet(flag: u8, glyph: &mut Reader<'_>) -> Result<(i32, i32), Error> {
    debug_assert!(flag < 128);
    let sign = |bit: u8, magnitude: i32| if bit & 1 != 0 { magnitude } else { -magnitude };
    let f = i32::from(flag);
    let mut byte = || glyph.u8().map(i32::from);
    Ok(match flag {
        0..=9 => (0, sign(flag, ((f & 14) << 7) + byte()?)),
        10..=19 => (sign(flag, (((f - 10) & 14) << 7) + byte()?), 0),
        20..=83 => {
            let (b0, b1) = (f - 20, byte()?);
            (
                sign(flag, 1 + (b0 & 0x30) + (b1 >> 4)),
                sign(flag >> 1, 1 + ((b0 & 0x0c) << 2) + (b1 & 0x0f)),
            )
        }
        84..=119 => {
            let (b0, b1, b2) = (f - 84, byte()?, byte()?);
            (
                sign(flag, 1 + ((b0 / 12) << 8) + b1),
                sign(flag >> 1, 1 + (((b0 % 12) >> 2) << 8) + b2),
            )
        }
        120..=123 => {
            let (b1, b2, b3) = (byte()?, byte()?, byte()?);
            (
                sign(flag, (b1 << 4) + (b2 >> 4)),
                sign(flag >> 1, ((b2 & 0x0f) << 8) + b3),
            )
        }
        _ => {
            let (b1, b2, b3, b4) = (byte()?, byte()?, byte()?, byte()?);
            (sign(flag, (b1 << 8) + b2), sign(flag >> 1, (b3 << 8) + b4))
        }
    })
}

/// Write a composite glyph: its box, its components as stored, and its
/// instructions when a component says it has them; its least x.
fn composite(s: &mut Streams<'_>, out: &mut Vec<u8>) -> Result<i16, Error> {
    let start = s.composite.position();
    let mut instructions = false;
    // maxp counts a glyph's components in 16 bits.
    let mut more = true;
    for _ in 0..u16::MAX {
        let flags = s.composite.u16()?;
        let arguments = if flags & ARGS_ARE_WORDS != 0 { 4 } else { 2 };
        let scale = if flags & HAVE_A_SCALE != 0 {
            2
        } else if flags & HAVE_X_AND_Y_SCALE != 0 {
            4
        } else if flags & HAVE_TWO_BY_TWO != 0 {
            8
        } else {
            0
        };
        // The component's glyph index, its arguments and its scale.
        s.composite.take(2 + arguments + scale)?;
        instructions |= flags & HAVE_INSTRUCTIONS != 0;
        more = flags & MORE_COMPONENTS != 0;
        if !more {
            break;
        }
    }
    if more {
        return Err(Error::Malformed(
            "a composite glyph has more components than maxp counts",
        ));
    }
    let bbox = s.bbox.take(8)?;
    out.extend((-1i16).to_be_bytes());
    out.extend_from_slice(bbox);
    out.extend_from_slice(s.composite.since(start));
    if instructions {
        let count = s.glyph.u16_255()?;
        out.extend(count.to_be_bytes());
        out.extend_from_slice(s.instructions.take(usize::from(count))?);
    }
    Ok(i16::from_be_bytes([bbox[0], bbox[1]]))
}

/// Rebuild hmtx from `transformed`, which leaves out the left side
/// bearings that equal a glyph's least x: those of the glyphs with their
/// own advance (flag bit 0), the rest's (bit 1), or both. `metrics` is
/// hhea's `numberOfHMetrics`.
pub(crate) fn hmtx(transformed: &[u8], x_mins: &[i16], metrics: u16) -> Result<Vec<u8>, Error> {
    let mut r = Reader::new(transformed, "its hmtx table ends early");
    let flags = r.u8()?;
    if flags & 0xfc != 0 {
        return Err(Error::Malformed("its hmtx table sets reserved flags"));
    }
    if flags & 3 == 0 {
        return Err(Error::Malformed(
            "its hmtx table is transformed but leaves nothing out",
        ));
    }
    let glyphs = x_mins.len();
    let metrics = usize::from(metrics);
    if metrics == 0 || metrics > glyphs {
        return Err(Error::Malformed(
            "its hhea table's metric count is not between one and its glyph count",
        ));
    }
    let advances = r.take(2 * metrics)?;
    let proportional = if flags & 1 == 0 {
        Some(r.take(2 * metrics)?)
    } else {
        None
    };
    let monospaced = if flags & 2 == 0 {
        Some(r.take(2 * (glyphs - metrics))?)
    } else {
        None
    };
    let bearing = |stored: Option<&[u8]>, i: usize, glyph: usize| {
        stored.map_or(x_mins[glyph].to_be_bytes(), |b| [b[2 * i], b[2 * i + 1]])
    };
    let mut out = Vec::with_capacity(4 * metrics + 2 * (glyphs - metrics));
    for i in 0..metrics {
        out.extend_from_slice(&advances[2 * i..2 * i + 2]);
        out.extend(bearing(proportional, i, i));
    }
    for i in 0..glyphs - metrics {
        out.extend(bearing(monospaced, i, metrics + i));
    }
    Ok(out)
}
