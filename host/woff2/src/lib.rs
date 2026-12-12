//! A WOFF2 file decoded to the SFNT font it compresses (W3C, WOFF File
//! Format 2.0, <https://www.w3.org/TR/WOFF2/>), so that a host whose font
//! engine reads only TrueType and OpenType draws a `.woff2` face as a browser
//! does. @ref LLP 1019 D5.
//!
//! Every count and length the file states is checked against its bytes
//! before it is used, and the decoded font is bounded by [`MAX_SFNT_BYTES`].
//! A font collection is refused, WOFF2 or not: a declared face is one font
//! (LLP 1019 D1).

mod glyf;

use brotli_decompressor::{BrotliDecompressStream, BrotliResult, BrotliState, StandardAlloc};
use std::borrow::Cow;
use std::fmt;

/// The bytes a WOFF2 file begins with.
pub const SIGNATURE: [u8; 4] = *b"wOF2";

/// The most bytes a decoded font, or the table data it decompresses, may
/// hold: the limit of the decoder browsers use (Google's `woff2`,
/// `kDefaultMaxSize`), so a file they refuse for its size is refused here.
pub const MAX_SFNT_BYTES: usize = 30 << 20;

/// The most tables a font may hold: many times the sixty or so tags OpenType
/// and Apple's formats register, each of which a font holds once.
pub const MAX_TABLES: u16 = 1024;

/// The most a font's table data may grow when decompressed. Google's
/// `woff2` refuses more (`kMaxPlausibleCompressionRatio`): real fonts stay
/// near twenty.
const MAX_COMPRESSION_RATIO: usize = 100;

/// The version tag of a font collection, and a WOFF2 collection's flavor.
const COLLECTION: u32 = u32::from_be_bytes(*b"ttcf");

/// The version tags of one font: TrueType's two and OpenType's with CFF
/// outlines (OpenType, "Table directory"). A WOFF2 file's flavor is one.
const FONT_VERSIONS: [u32; 3] = [
    0x0001_0000,
    u32::from_be_bytes(*b"true"),
    u32::from_be_bytes(*b"OTTO"),
];

/// The header's length in bytes.
const HEADER_BYTES: usize = 48;

/// The tables OpenType requires of every font ("Required tables"). The
/// font sanitizer browsers run on every web font (OTS) refuses a font
/// without one.
const REQUIRED_TABLES: [&str; 8] = [
    "cmap", "head", "hhea", "hmtx", "maxp", "name", "OS/2", "post",
];

/// The sets of tables that hold a font's glyphs, one of which browsers
/// require: TrueType outlines, CFF or CFF2 outlines, or colour bitmaps.
const GLYPH_TABLES: [&[&str]; 4] = [&["glyf", "loca"], &["CFF "], &["CFF2"], &["CBDT", "CBLC"]];

/// The tags a table directory entry names by index (WOFF2 "Known Table
/// Tags"); index 63 says the tag follows.
const KNOWN_TAGS: [[u8; 4]; 63] = [
    *b"cmap", *b"head", *b"hhea", *b"hmtx", *b"maxp", *b"name", *b"OS/2", *b"post", *b"cvt ",
    *b"fpgm", *b"glyf", *b"loca", *b"prep", *b"CFF ", *b"VORG", *b"EBDT", *b"EBLC", *b"gasp",
    *b"hdmx", *b"kern", *b"LTSH", *b"PCLT", *b"VDMX", *b"vhea", *b"vmtx", *b"BASE", *b"GDEF",
    *b"GPOS", *b"GSUB", *b"EBSC", *b"JSTF", *b"MATH", *b"CBDT", *b"CBLC", *b"COLR", *b"CPAL",
    *b"SVG ", *b"sbix", *b"acnt", *b"avar", *b"bdat", *b"bloc", *b"bsln", *b"cvar", *b"fdsc",
    *b"feat", *b"fmtx", *b"fvar", *b"gvar", *b"hsty", *b"just", *b"lcar", *b"mort", *b"morx",
    *b"opbd", *b"prop", *b"trak", *b"Zapf", *b"Silf", *b"Glat", *b"Gloc", *b"Feat", *b"Sill",
];

/// Why a file is not one font a host can draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A font collection, where a face is one font.
    Collection,
    /// Neither a TrueType or OpenType font nor a WOFF2 file.
    NotAFont,
    /// A TrueType or OpenType font whose table directory breaks the format;
    /// the text says how.
    BrokenFont(&'static str),
    /// A font without one of [`REQUIRED_TABLES`], which it names.
    MissingTable(&'static str),
    /// A font without any of [`GLYPH_TABLES`]' sets.
    NoGlyphs,
    /// The decoded font would exceed [`MAX_SFNT_BYTES`].
    TooLarge,
    /// A WOFF2 file that breaks the format; the text says how.
    Malformed(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Collection => f.write_str("it is a font collection, and a face is one font"),
            Error::NotAFont => f.write_str("it is not a TrueType, OpenType or WOFF2 font"),
            Error::BrokenFont(why) => {
                write!(f, "it is not a valid TrueType or OpenType font: {why}")
            }
            Error::MissingTable(tag) => {
                write!(f, "it has no `{tag}` table, which every font needs")
            }
            Error::NoGlyphs => f.write_str(
                "it has no glyph tables: `glyf` and `loca`, `CFF`, `CFF2`, or `CBDT` and `CBLC`",
            ),
            Error::TooLarge => write!(f, "it decodes to more than {} MiB", MAX_SFNT_BYTES >> 20),
            Error::Malformed(why) => write!(f, "it is not a valid WOFF2 file: {why}"),
        }
    }
}

impl std::error::Error for Error {}

/// Whether `bytes` begin as a WOFF2 file does.
pub fn is_woff2(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

/// The one font in a face's file: a WOFF2 file's, decoded, or the file's
/// own bytes when they are a TrueType or OpenType font. Either way the font
/// must hold what a browser requires before it draws one: a table directory
/// within its bytes, OpenType's required tables and its glyphs. What those
/// tables hold is the font engine's to judge.
pub fn sfnt(bytes: &[u8]) -> Result<Cow<'_, [u8]>, Error> {
    let font = if is_woff2(bytes) {
        Cow::Owned(decode(bytes)?)
    } else {
        Cow::Borrowed(bytes)
    };
    let tags = tags(&font)?;
    let has = |tag: &str| tags.iter().any(|t| t == tag.as_bytes());
    if let Some(missing) = REQUIRED_TABLES.into_iter().find(|tag| !has(tag)) {
        return Err(Error::MissingTable(missing));
    }
    if !GLYPH_TABLES
        .iter()
        .any(|set| set.iter().all(|tag| has(tag)))
    {
        return Err(Error::NoGlyphs);
    }
    Ok(font)
}

/// The tags of an SFNT's tables, each of which lies within its bytes.
fn tags(font: &[u8]) -> Result<Vec<[u8; 4]>, Error> {
    let mut r = Reader::new(font, "its table directory runs past its end");
    let version = r.u32().map_err(|_| Error::NotAFont)?;
    if version == COLLECTION {
        return Err(Error::Collection);
    }
    if !FONT_VERSIONS.contains(&version) {
        return Err(Error::NotAFont);
    }
    let broken = |e| match e {
        Error::Malformed(why) => Error::BrokenFont(why),
        e => e,
    };
    let count = r.u16().map_err(broken)?;
    if count == 0 {
        return Err(Error::BrokenFont("it has no tables"));
    }
    if count > MAX_TABLES {
        return Err(Error::BrokenFont("it has more tables than a font holds"));
    }
    let _search_range_entry_selector_range_shift = r.take(6).map_err(broken)?;
    let mut tags = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        // A record is a tag, a checksum, an offset and a length.
        let record = r.take(16).map_err(broken)?;
        let word = |at: usize| u32::from_be_bytes(record[at..at + 4].try_into().unwrap()) as usize;
        if word(8)
            .checked_add(word(12))
            .is_none_or(|end| end > font.len())
        {
            return Err(Error::BrokenFont("a table lies outside the file"));
        }
        tags.push(record[..4].try_into().unwrap());
    }
    Ok(tags)
}

/// The SFNT font a WOFF2 file compresses.
pub fn decode(woff2: &[u8]) -> Result<Vec<u8>, Error> {
    let header = Header::read(woff2)?;
    let (tables, compressed_at) = directory(woff2, header.tables)?;
    let compressed = header.compressed(woff2, compressed_at)?;
    let stream = decompress(compressed, &tables)?;
    let font = assemble(header.flavor, &tables, &stream)?;
    debug_assert!(font.len() <= MAX_SFNT_BYTES && font.len() % 4 == 0);
    Ok(font)
}

/// Big-endian reads from one part of a file, each failing with `short`,
/// which says what ended early.
#[derive(Debug, Clone)]
pub(crate) struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    short: &'static str,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8], short: &'static str) -> Self {
        Reader {
            bytes,
            at: 0,
            short,
        }
    }

    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8], Error> {
        let end = self
            .at
            .checked_add(count)
            .filter(|&end| end <= self.bytes.len())
            .ok_or(Error::Malformed(self.short))?;
        let taken = &self.bytes[self.at..end];
        self.at = end;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().expect("took N bytes"))
    }

    pub(crate) fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }

    pub(crate) fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub(crate) fn i16(&mut self) -> Result<i16, Error> {
        Ok(i16::from_be_bytes(self.array()?))
    }

    pub(crate) fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    /// WOFF2's `UIntBase128`: seven bits a byte, most significant first,
    /// at most five bytes, with no leading zeros and no overflow.
    fn base128(&mut self) -> Result<u32, Error> {
        let mut value = 0u32;
        for i in 0..5 {
            let byte = self.u8()?;
            if i == 0 && byte == 0x80 {
                return Err(Error::Malformed("a UIntBase128 has leading zeros"));
            }
            if value & 0xfe00_0000 != 0 {
                return Err(Error::Malformed("a UIntBase128 overflows 32 bits"));
            }
            value = value << 7 | u32::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(Error::Malformed("a UIntBase128 is longer than five bytes"))
    }

    /// WOFF2's `255UInt16`: one byte, or a code and one or two more.
    pub(crate) fn u16_255(&mut self) -> Result<u16, Error> {
        const WORD: u8 = 253;
        const ONE_MORE_BYTE_2: u8 = 254;
        const ONE_MORE_BYTE_1: u8 = 255;
        const LOWEST_U_CODE: u16 = 253;
        Ok(match self.u8()? {
            WORD => self.u16()?,
            ONE_MORE_BYTE_1 => u16::from(self.u8()?) + LOWEST_U_CODE,
            ONE_MORE_BYTE_2 => u16::from(self.u8()?) + LOWEST_U_CODE * 2,
            code => u16::from(code),
        })
    }

    /// The bytes read since `from`, a position this reader has passed.
    pub(crate) fn since(&self, from: usize) -> &'a [u8] {
        debug_assert!(from <= self.at);
        &self.bytes[from..self.at]
    }

    pub(crate) fn position(&self) -> usize {
        self.at
    }
}

/// What decoding needs of the WOFF2 header.
struct Header {
    flavor: u32,
    tables: u16,
    compressed_bytes: u32,
    /// The metadata block's and the private block's offset and length,
    /// each `[0, _]` when the file has none.
    blocks: [[u32; 2]; 2],
}

impl Header {
    fn read(woff2: &[u8]) -> Result<Header, Error> {
        let mut r = Reader::new(woff2, "its header ends early");
        if r.take(4).ok() != Some(&SIGNATURE[..]) {
            return Err(Error::Malformed("it does not begin with `wOF2`"));
        }
        let flavor = r.u32()?;
        let length = r.u32()?;
        let tables = r.u16()?;
        let _reserved = r.u16()?;
        let _total_sfnt_size = r.u32()?;
        let compressed_bytes = r.u32()?;
        let _version = r.u32()?;
        let metadata = [r.u32()?, r.u32()?];
        let _metadata_original_length = r.u32()?;
        let blocks = [metadata, [r.u32()?, r.u32()?]];
        debug_assert_eq!(r.position(), HEADER_BYTES);
        if flavor == COLLECTION {
            return Err(Error::Collection);
        }
        if !FONT_VERSIONS.contains(&flavor) {
            return Err(Error::Malformed(
                "its flavor is neither TrueType's nor OpenType's",
            ));
        }
        if usize::try_from(length).ok() != Some(woff2.len()) {
            return Err(Error::Malformed("its header's length is not the file's"));
        }
        if tables == 0 {
            return Err(Error::Malformed("it has no tables"));
        }
        if tables > MAX_TABLES {
            return Err(Error::Malformed("it has more tables than a font holds"));
        }
        for [offset, length] in blocks {
            let end = (offset as usize).checked_add(length as usize);
            if offset != 0 && end.is_none_or(|end| end > woff2.len()) {
                return Err(Error::Malformed(
                    "its metadata or private block lies outside the file",
                ));
            }
        }
        Ok(Header {
            flavor,
            tables,
            compressed_bytes,
            blocks,
        })
    }

    /// The compressed data at `at`, which must be followed, each at the
    /// next four-byte boundary, by the metadata block, the private block
    /// and the end of the file, as Google's `woff2` requires: so no block
    /// overlaps another or the header.
    fn compressed<'a>(&self, woff2: &'a [u8], at: usize) -> Result<&'a [u8], Error> {
        let compressed = at
            .checked_add(self.compressed_bytes as usize)
            .and_then(|end| woff2.get(at..end))
            .ok_or(Error::Malformed(
                "its compressed data runs past the end of the file",
            ))?;
        let mut next = padded(at + compressed.len());
        if next > woff2.len() {
            return Err(Error::Malformed(
                "its compressed data is not padded to four bytes",
            ));
        }
        for [offset, length] in self.blocks.into_iter().filter(|[offset, _]| *offset != 0) {
            if offset as usize != next {
                return Err(Error::Malformed(
                    "its metadata or private block does not follow the data before it",
                ));
            }
            // `read` checked that the block lies within the file.
            next = padded(offset as usize + length as usize);
        }
        if next != padded(woff2.len()) {
            return Err(Error::Malformed("it holds bytes after its last block"));
        }
        Ok(compressed)
    }
}

/// One table directory entry: where the table's data lies in the
/// decompressed stream, and whether it is stored transformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Table {
    pub tag: [u8; 4],
    pub original_bytes: u32,
    pub transformed: bool,
    pub at: usize,
    pub bytes: usize,
}

/// The table directory, and where the compressed data begins in the file.
fn directory(woff2: &[u8], count: u16) -> Result<(Vec<Table>, usize), Error> {
    let mut r = Reader::new(&woff2[HEADER_BYTES..], "its table directory ends early");
    let mut tables: Vec<Table> = Vec::with_capacity(usize::from(count));
    let mut stream_bytes = 0usize;
    for _ in 0..count {
        let flags = r.u8()?;
        let tag = match KNOWN_TAGS.get(usize::from(flags & 0x3f)) {
            Some(tag) => *tag,
            None => r.array()?,
        };
        // glyf and loca's transform is version 0 and their null transform
        // version 3; hmtx's transform is version 1; every other table has
        // only the null transform, version 0.
        let transformed = match (&tag, flags >> 6) {
            (b"glyf" | b"loca", 0) | (b"hmtx", 1) => true,
            (b"glyf" | b"loca", 3) | (_, 0) => false,
            (b"glyf" | b"loca" | b"hmtx", _) => {
                return Err(Error::Malformed(
                    "a table names a transform WOFF2 does not define",
                ))
            }
            _ => {
                return Err(Error::Malformed(
                    "a table other than glyf, loca and hmtx is transformed",
                ))
            }
        };
        let original_bytes = r.base128()?;
        let bytes = (if transformed {
            r.base128()?
        } else {
            original_bytes
        }) as usize;
        if &tag == b"loca" && transformed && bytes != 0 {
            return Err(Error::Malformed("its transformed loca table holds data"));
        }
        if tables.iter().any(|t| t.tag == tag) {
            return Err(Error::Malformed("it names a table twice"));
        }
        tables.push(Table {
            tag,
            original_bytes,
            transformed,
            at: stream_bytes,
            bytes,
        });
        stream_bytes = stream_bytes
            .checked_add(bytes)
            .filter(|&total| total <= MAX_SFNT_BYTES)
            .ok_or(Error::TooLarge)?;
    }
    let find = |tag: &[u8; 4]| tables.iter().find(|t| &t.tag == tag);
    match (find(b"glyf"), find(b"loca")) {
        (None, None) => {}
        (Some(glyf), Some(loca)) if glyf.transformed == loca.transformed => {}
        _ => {
            return Err(Error::Malformed(
                "its glyf and loca tables are not a pair stored alike",
            ))
        }
    }
    // A transformed hmtx leaves out bearings that equal the glyph boxes
    // the transformed glyf gives. Google's `woff2`, which browsers use,
    // refuses one beside a glyf stored as is, so it is refused here too.
    if find(b"hmtx").is_some_and(|t| t.transformed) && !find(b"glyf").is_some_and(|t| t.transformed)
    {
        return Err(Error::Malformed(
            "its hmtx table is transformed but its glyf table is not",
        ));
    }
    Ok((tables, HEADER_BYTES + r.position()))
}

/// The tables' data: the Brotli stream `compressed`, decompressed to
/// exactly the bytes the directory gives its tables.
fn decompress(compressed: &[u8], tables: &[Table]) -> Result<Vec<u8>, Error> {
    let expected = tables.last().map_or(0, |t| t.at + t.bytes);
    debug_assert!(expected <= MAX_SFNT_BYTES);
    if expected > compressed.len().saturating_mul(MAX_COMPRESSION_RATIO) {
        return Err(Error::Malformed(
            "its tables would decompress more than a hundredfold",
        ));
    }
    let mut stream = vec![0; expected];
    // RFC 7932 alone, as Google's `woff2` decodes it: the large-window
    // extension, which `brotli_decompressor`'s other constructors admit,
    // lets a few bytes ask for a 1 GiB history buffer, where RFC 7932's
    // largest is 16 MiB. Decoding into exactly `expected` bytes sees a
    // stream that holds more as one that needs more output.
    let mut state = BrotliState::new_strict(
        StandardAlloc::default(),
        StandardAlloc::default(),
        StandardAlloc::default(),
    );
    let (mut available_in, mut read) = (compressed.len(), 0);
    let (mut available_out, mut written, mut total) = (expected, 0, 0);
    let result = BrotliDecompressStream(
        &mut available_in,
        &mut read,
        compressed,
        &mut available_out,
        &mut written,
        &mut stream,
        &mut total,
        &mut state,
    );
    match result {
        BrotliResult::ResultSuccess if written == expected => Ok(stream),
        BrotliResult::ResultSuccess | BrotliResult::NeedsMoreOutput => Err(Error::Malformed(
            "its tables' data is not the length its directory gives",
        )),
        BrotliResult::NeedsMoreInput => Err(Error::Malformed("its compressed data ends early")),
        BrotliResult::ResultFailure => Err(Error::Malformed(
            "its compressed data is not a Brotli stream",
        )),
    }
}

/// The SFNT: its table directory, sorted by tag as OpenType requires, then
/// each table, rebuilt where it was transformed, at a four-byte boundary.
fn assemble(flavor: u32, tables: &[Table], stream: &[u8]) -> Result<Vec<u8>, Error> {
    let data = |t: &Table| &stream[t.at..t.at + t.bytes];
    let plain = |tag: &[u8; 4]| {
        tables
            .iter()
            .find(|t| &t.tag == tag && !t.transformed)
            .map(data)
    };
    let mut glyphs = None;
    if let Some(glyf) = tables.iter().find(|t| &t.tag == b"glyf" && t.transformed) {
        let loca = tables
            .iter()
            .find(|t| &t.tag == b"loca")
            .expect("directory pairs glyf with loca");
        let head = plain(b"head").ok_or(Error::Malformed("it has glyphs but no head table"))?;
        let index_format = head
            .get(50..52)
            .map(|b| u16::from_be_bytes([b[0], b[1]]))
            .ok_or(Error::Malformed("its head table is short"))?;
        glyphs = Some(glyf::glyphs(data(glyf), index_format, loca.original_bytes)?);
    }
    let mut out: Vec<([u8; 4], Cow<'_, [u8]>)> = Vec::with_capacity(tables.len());
    for t in tables {
        let bytes = match (&t.tag, t.transformed) {
            (_, false) => Cow::Borrowed(data(t)),
            (b"glyf", true) => Cow::Owned(std::mem::take(
                &mut glyphs.as_mut().expect("rebuilt above").glyf,
            )),
            (b"loca", true) => Cow::Owned(std::mem::take(
                &mut glyphs.as_mut().expect("rebuilt above").loca,
            )),
            (b"hmtx", true) => {
                let hhea = plain(b"hhea").ok_or(Error::Malformed(
                    "its hmtx table is transformed but it has no hhea table",
                ))?;
                let metrics = hhea
                    .get(34..36)
                    .map(|b| u16::from_be_bytes([b[0], b[1]]))
                    .ok_or(Error::Malformed("its hhea table is short"))?;
                let x_mins = &glyphs
                    .as_ref()
                    .expect("directory transforms hmtx only with glyf")
                    .x_mins;
                Cow::Owned(glyf::hmtx(data(t), x_mins, metrics)?)
            }
            _ => unreachable!("the directory admits no other transform"),
        };
        out.push((t.tag, bytes));
    }
    out.sort_unstable_by_key(|(tag, _)| *tag);
    let count = out.len();
    let mut size = 12 + 16 * count;
    for (_, bytes) in &out {
        size = size
            .checked_add(padded(bytes.len()))
            .filter(|&size| size <= MAX_SFNT_BYTES)
            .ok_or(Error::TooLarge)?;
    }
    let mut font = Vec::with_capacity(size);
    // OpenType's binary search fields: the largest power of two not above
    // the table count, its log2, and the rest (`count` is at most 1024).
    let entry_selector = count.ilog2() as u16;
    let search_range = 16u16 << entry_selector;
    font.extend(flavor.to_be_bytes());
    font.extend((count as u16).to_be_bytes());
    font.extend(search_range.to_be_bytes());
    font.extend(entry_selector.to_be_bytes());
    font.extend((16 * count as u16 - search_range).to_be_bytes());
    let mut offset = 12 + 16 * count;
    for (tag, bytes) in &out {
        font.extend(tag);
        font.extend([0; 4]);
        font.extend((offset as u32).to_be_bytes());
        font.extend((bytes.len() as u32).to_be_bytes());
        offset += padded(bytes.len());
    }
    for (_, bytes) in &out {
        font.extend_from_slice(bytes);
        font.resize(padded(font.len()), 0);
    }
    debug_assert_eq!(font.len(), size);
    // Each record's checksum, with head's checkSumAdjustment counted as
    // zero, then the adjustment that brings the font's sum to 0xB1B0AFBA
    // (OpenType, "head" and "Calculating checksums").
    let mut head_at = None;
    for i in 0..count {
        let record = 12 + 16 * i;
        let field = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
        let (at, length) = (field(record + 8), field(record + 12));
        if &font[record..record + 4] == b"head" && length >= 12 {
            font[at + 8..at + 12].fill(0);
            head_at = Some(at);
        }
        let sum = checksum(&font[at..at + padded(length)]);
        font[record + 4..record + 8].copy_from_slice(&sum.to_be_bytes());
    }
    if let Some(at) = head_at {
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(checksum(&font));
        font[at + 8..at + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    Ok(font)
}

/// `bytes` rounded up to a four-byte boundary.
fn padded(bytes: usize) -> usize {
    bytes.next_multiple_of(4)
}

/// OpenType's checksum: the sum of big-endian 32-bit words, the last
/// padded with zeros.
pub(crate) fn checksum(bytes: &[u8]) -> u32 {
    bytes.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

#[cfg(test)]
mod tests;
