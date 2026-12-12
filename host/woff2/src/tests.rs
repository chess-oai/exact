//! The fixtures are subsets made with fontTools 4.60.2, each a TTF and the
//! WOFF2 fontTools encodes from it with glyf, loca and hmtx transformed:
//! `DejaVuSans-Hi` of `scripts/fixtures/fonts/assets/DejaVuSans.ttf`
//! (licence beside it) to "Hi éÅfi", with H's first point marked as
//! overlapping and é's components given instructions so that every glyph
//! stream is read; `InterVariable-Hi` of
//! `host/apple/tests/fonts/InterVariable.ttf` (licence beside it) to
//! "Hi é", variable, with its glyphs unpadded so the TTF's loca is long.

use super::*;
use std::collections::BTreeMap;

const DEJAVU: (&[u8], &[u8]) = (
    include_bytes!("../fixtures/DejaVuSans-Hi.ttf"),
    include_bytes!("../fixtures/DejaVuSans-Hi.woff2"),
);
const INTER: (&[u8], &[u8]) = (
    include_bytes!("../fixtures/InterVariable-Hi.ttf"),
    include_bytes!("../fixtures/InterVariable-Hi.woff2"),
);

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(b[at..at + 4].try_into().unwrap())
}

/// An SFNT's tables by tag.
fn tables(font: &[u8]) -> BTreeMap<[u8; 4], &[u8]> {
    (0..usize::from(u16_at(font, 4)))
        .map(|i| {
            let record = 12 + 16 * i;
            let (at, length) = (
                u32_at(font, record + 8) as usize,
                u32_at(font, record + 12) as usize,
            );
            (
                font[record..record + 4].try_into().unwrap(),
                &font[at..at + length],
            )
        })
        .collect()
}

/// One glyph as its outline reads, whatever bytes encode it.
#[derive(Debug, PartialEq)]
enum Glyph {
    Empty,
    Simple {
        bbox: Vec<u8>,
        ends: Vec<u16>,
        instructions: Vec<u8>,
        points: Vec<(i32, i32, bool)>,
        overlap: bool,
    },
    Composite {
        bbox: Vec<u8>,
        components: Vec<u8>,
        instructions: Vec<u8>,
    },
}

/// Every glyph of a TrueType font, read through its loca.
fn glyphs(font: &[u8]) -> Vec<Glyph> {
    let t = tables(font);
    let (glyf, loca) = (t[b"glyf"], t[b"loca"]);
    let long = u16_at(t[b"head"], 50) == 1;
    let count = usize::from(u16_at(t[b"maxp"], 4));
    let offset = |i: usize| {
        if long {
            u32_at(loca, 4 * i) as usize
        } else {
            2 * usize::from(u16_at(loca, 2 * i))
        }
    };
    (0..count)
        .map(|i| glyph(&glyf[offset(i)..offset(i + 1)]))
        .collect()
}

fn glyph(g: &[u8]) -> Glyph {
    if g.is_empty() {
        return Glyph::Empty;
    }
    let contours = u16_at(g, 0) as i16;
    let bbox = g[2..10].to_vec();
    if contours == -1 {
        let mut at = 10;
        let mut instructed = false;
        loop {
            let flags = u16_at(g, at);
            at += 4 + if flags & 1 != 0 { 4 } else { 2 };
            at += [(8, 2), (0x40, 4), (0x80, 8)]
                .iter()
                .find(|(bit, _)| flags & bit != 0)
                .map_or(0, |(_, n)| *n);
            instructed |= flags & 0x100 != 0;
            if flags & 0x20 == 0 {
                break;
            }
        }
        let instructions = if instructed {
            g[at + 2..at + 2 + usize::from(u16_at(g, at))].to_vec()
        } else {
            Vec::new()
        };
        return Glyph::Composite {
            bbox,
            components: g[10..at].to_vec(),
            instructions,
        };
    }
    let ends: Vec<u16> = (0..contours as usize)
        .map(|c| u16_at(g, 10 + 2 * c))
        .collect();
    let mut at = 10 + 2 * ends.len();
    let length = usize::from(u16_at(g, at));
    let instructions = g[at + 2..at + 2 + length].to_vec();
    at += 2 + length;
    let total = usize::from(*ends.last().unwrap()) + 1;
    let mut flags = Vec::new();
    while flags.len() < total {
        let flag = g[at];
        at += 1;
        let run = if flag & 8 != 0 {
            at += 1;
            1 + usize::from(g[at - 1])
        } else {
            1
        };
        flags.extend(std::iter::repeat_n(flag, run));
    }
    let mut coordinate = |flag: u8, short: u8, same: u8| -> i32 {
        if flag & short != 0 {
            at += 1;
            let v = i32::from(g[at - 1]);
            if flag & same != 0 {
                v
            } else {
                -v
            }
        } else if flag & same != 0 {
            0
        } else {
            at += 2;
            i32::from(u16_at(g, at - 2) as i16)
        }
    };
    let dxs: Vec<i32> = flags.iter().map(|&f| coordinate(f, 2, 0x10)).collect();
    let dys: Vec<i32> = flags.iter().map(|&f| coordinate(f, 4, 0x20)).collect();
    let (mut x, mut y) = (0, 0);
    let points = (0..total)
        .map(|i| {
            (x, y) = (x + dxs[i], y + dys[i]);
            (x, y, flags[i] & 1 != 0)
        })
        .collect();
    Glyph::Simple {
        bbox,
        ends,
        instructions,
        points,
        overlap: flags[0] & 0x40 != 0,
    }
}

/// `head` without what a WOFF2 encoder may change: the checksum
/// adjustment, flag 11 (the font was transformed) and the loca format.
fn head_kept(head: &[u8]) -> Vec<u8> {
    let mut head = head.to_vec();
    head[8..12].fill(0);
    head[16] &= !0x08;
    head[50..52].fill(0);
    head
}

/// `decoded` holds `original`'s tables and glyphs, with valid checksums.
fn assert_same_font(decoded: &[u8], original: &[u8]) {
    let (d, o) = (tables(decoded), tables(original));
    assert_eq!(d.keys().collect::<Vec<_>>(), o.keys().collect::<Vec<_>>());
    for (tag, bytes) in &o {
        match tag {
            b"glyf" | b"loca" => {}
            b"head" => assert_eq!(head_kept(d[tag]), head_kept(bytes)),
            _ => assert_eq!(d[tag], *bytes, "{}", String::from_utf8_lossy(tag)),
        }
    }
    assert_eq!(glyphs(decoded), glyphs(original));
    for i in 0..d.len() {
        let record = 12 + 16 * i;
        let (at, length) = (
            u32_at(decoded, record + 8) as usize,
            u32_at(decoded, record + 12) as usize,
        );
        let mut table = decoded[at..at + length].to_vec();
        if &decoded[record..record + 4] == b"head" {
            table[8..12].fill(0);
        }
        assert_eq!(at % 4, 0);
        assert_eq!(checksum(&table), u32_at(decoded, record + 4));
    }
    assert_eq!(checksum(decoded), 0xB1B0_AFBA);
    let records: Vec<&[u8]> = (0..d.len())
        .map(|i| &decoded[12 + 16 * i..16 + 16 * i])
        .collect();
    assert!(
        records.windows(2).all(|w| w[0] < w[1]),
        "records are sorted by tag"
    );
}

#[test]
fn a_woff2_file_decodes_to_the_font_it_compresses() {
    for (ttf, woff2) in [DEJAVU, INTER] {
        assert!(is_woff2(woff2) && !is_woff2(ttf));
        assert_same_font(&decode(woff2).unwrap(), ttf);
        assert_eq!(sfnt(woff2).unwrap(), decode(woff2).unwrap());
    }
    // The fixtures read every stream: overlap flags, composite instructions,
    // computed and stored boxes, and an hmtx that leaves bearings out.
    let dejavu = glyphs(&decode(DEJAVU.1).unwrap());
    assert!(dejavu
        .iter()
        .any(|g| matches!(g, Glyph::Simple { overlap: true, .. })));
    assert!(dejavu
        .iter()
        .any(|g| matches!(g, Glyph::Composite { instructions, .. } if !instructions.is_empty())));
    assert!(dejavu.contains(&Glyph::Empty));
}

#[test]
fn a_truetype_or_opentype_font_is_its_own_sfnt() {
    let (ttf, _) = DEJAVU;
    for version in [[0, 1, 0, 0], *b"true", *b"OTTO"] {
        let mut font = ttf.to_vec();
        font[..4].copy_from_slice(&version);
        assert!(matches!(sfnt(&font), Ok(Cow::Borrowed(bytes)) if bytes == font));
    }
}

#[test]
fn a_file_that_is_not_one_font_is_refused_with_why() {
    let (ttf, _) = DEJAVU;
    for bytes in [&b""[..], b"not a font", b"wOFF and more", &ttf[..3]] {
        assert_eq!(sfnt(bytes), Err(Error::NotAFont));
    }
    let mut collection = ttf.to_vec();
    collection[..4].copy_from_slice(b"ttcf");
    assert_eq!(sfnt(&collection), Err(Error::Collection));
    let broken = |bytes: &[u8]| match sfnt(bytes) {
        Err(Error::BrokenFont(why)) => why,
        other => panic!("read: {:?}", other.map(|f| f.len())),
    };
    assert_eq!(broken(&ttf[..20]), "its table directory runs past its end");
    assert_eq!(
        broken(&ttf[..ttf.len() - 4]),
        "a table lies outside the file"
    );
    let mut none = ttf.to_vec();
    none[4..6].fill(0);
    assert_eq!(broken(&none), "it has no tables");
    assert_eq!(
        Error::NotAFont.to_string(),
        "it is not a TrueType, OpenType or WOFF2 font"
    );
}

/// `font` with its table records renamed by `tag`, or dropped where it
/// gives `None`; each table's bytes stay where they are.
fn retagged(font: &[u8], tag: impl Fn(&[u8; 4]) -> Option<[u8; 4]>) -> Vec<u8> {
    let records: Vec<Vec<u8>> = (0..usize::from(u16_at(font, 4)))
        .map(|i| &font[12 + 16 * i..28 + 16 * i])
        .filter_map(|record| {
            let renamed = tag(record[..4].try_into().unwrap())?;
            Some([&renamed[..], &record[4..]].concat())
        })
        .collect();
    let mut out = font.to_vec();
    out[4..6].copy_from_slice(&(records.len() as u16).to_be_bytes());
    for (i, record) in records.iter().enumerate() {
        out[12 + 16 * i..28 + 16 * i].copy_from_slice(record);
    }
    out
}

/// A face's font holds what browsers require before they draw one:
/// OpenType's required tables and one set of glyph tables.
#[test]
fn a_font_without_a_table_every_font_needs_is_refused() {
    let (ttf, woff2) = DEJAVU;
    let without = |gone: &[&[u8; 4]]| {
        sfnt(&retagged(ttf, |t| (!gone.contains(&t)).then_some(*t))).map(|f| f.len())
    };
    for tag in REQUIRED_TABLES {
        let gone: [u8; 4] = tag.as_bytes().try_into().unwrap();
        assert_eq!(without(&[&gone]), Err(Error::MissingTable(tag)));
    }
    assert_eq!(without(&[b"loca"]), Err(Error::NoGlyphs));
    assert_eq!(without(&[b"glyf", b"loca"]), Err(Error::NoGlyphs));
    // `Xxxx` is no registered tag: what was loca is then no table a font
    // engine reads.
    for glyphs in [
        [*b"CFF ", *b"Xxxx"],
        [*b"CFF2", *b"Xxxx"],
        [*b"CBDT", *b"CBLC"],
    ] {
        let renamed = retagged(ttf, |t| match t {
            b"glyf" => Some(glyphs[0]),
            b"loca" => Some(glyphs[1]),
            _ => Some(*t),
        });
        assert!(
            sfnt(&renamed).is_ok(),
            "{}",
            String::from_utf8_lossy(&glyphs[0])
        );
    }
    // A WOFF2 file is judged by the font it decodes to: here, one whose
    // only table is an empty name table.
    let name = Table {
        tag: *b"name",
        original_bytes: 0,
        transformed: false,
        at: 0,
        bytes: 0,
    };
    let lone = woff2_of(u32::from_be_bytes([0, 1, 0, 0]), &[(name, &[])]);
    assert!(decode(&lone).is_ok());
    assert_eq!(sfnt(&lone), Err(Error::MissingTable("cmap")));
    assert!(sfnt(woff2).is_ok());
    assert_eq!(
        Error::MissingTable("OS/2").to_string(),
        "it has no `OS/2` table, which every font needs"
    );
}

/// A fixture's directory and decompressed tables, to edit and wrap again.
fn unwrap(woff2: &[u8]) -> (u32, Vec<Table>, Vec<u8>) {
    let header = Header::read(woff2).unwrap();
    let (tables, at) = directory(woff2, header.tables).unwrap();
    let compressed = header.compressed(woff2, at).unwrap();
    let stream = decompress(compressed, &tables).unwrap();
    (header.flavor, tables, stream)
}

/// Where a fixture's compressed data begins.
fn compressed_at(woff2: &[u8]) -> usize {
    directory(woff2, Header::read(woff2).unwrap().tables)
        .unwrap()
        .1
}

/// A WOFF2 file of `tables` over `compressed`, their data as a Brotli
/// stream.
fn wrap(flavor: u32, tables: &[Table], compressed: &[u8]) -> Vec<u8> {
    let base128 = |out: &mut Vec<u8>, value: u32| {
        let groups = (1..5).take_while(|i| value >> (7 * i) != 0).count();
        for i in (0..=groups).rev() {
            out.push((value >> (7 * i)) as u8 & 0x7f | if i > 0 { 0x80 } else { 0 });
        }
    };
    let mut directory = Vec::new();
    for t in tables {
        let index = KNOWN_TAGS.iter().position(|k| *k == t.tag);
        let version = match (&t.tag, t.transformed) {
            (b"glyf" | b"loca", false) => 3,
            (b"hmtx", true) => 1,
            _ => 0,
        };
        directory.push(index.unwrap_or(63) as u8 | version << 6);
        if index.is_none() {
            directory.extend(t.tag);
        }
        base128(&mut directory, t.original_bytes);
        if t.transformed {
            base128(&mut directory, t.bytes as u32);
        }
    }
    let mut file = Vec::new();
    file.extend(SIGNATURE);
    file.extend(flavor.to_be_bytes());
    file.extend([0; 4]);
    file.extend((tables.len() as u16).to_be_bytes());
    file.extend([0; 6]);
    file.extend((compressed.len() as u32).to_be_bytes());
    file.extend([0, 1, 0, 0]);
    file.extend([0; 20]);
    file.extend(directory);
    file.extend(compressed);
    file.resize(padded(file.len()), 0);
    set_length(&mut file);
    file
}

fn set_u32(file: &mut [u8], at: usize, value: u32) {
    file[at..at + 4].copy_from_slice(&value.to_be_bytes());
}

/// Set the header's length to the file's.
fn set_length(file: &mut [u8]) {
    let length = file.len() as u32;
    set_u32(file, 8, length);
}

/// A WOFF2 file of `tables` in this order, each with the bytes it stores.
fn woff2_of(flavor: u32, tables: &[(Table, &[u8])]) -> Vec<u8> {
    let mut directory = Vec::new();
    let mut data = Vec::new();
    for (t, bytes) in tables {
        directory.push(Table {
            at: data.len(),
            bytes: bytes.len(),
            ..*t
        });
        data.extend_from_slice(bytes);
    }
    wrap(flavor, &directory, &stored(WINDOW_16, &data))
}

/// RFC 7932's code for a 16-bit window: its value, then its bit count.
const WINDOW_16: (u32, u32) = (0, 1);

/// The large-window extension's code (Brotli's `BROTLI_LARGE_MAX_WBITS`)
/// for a 30-bit window: 1, 000, 100 and 0 (bits read least significant
/// first), then 30 in six bits.
const LARGE_WINDOW_30: (u32, u32) = (1 | 1 << 4 | 30 << 8, 14);

/// A Brotli stream that stores `data` uncompressed in meta-blocks of at
/// most 64 KiB, then an empty last one (RFC 7932 §9.2), so that a test can
/// say any bytes; `window` is the window size's code.
fn stored(window: (u32, u32), data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut bit = 0;
    let push = |out: &mut Vec<u8>, bit: &mut u32, value: u32, count: u32| {
        for i in 0..count {
            if *bit == 0 {
                out.push(0);
            }
            *out.last_mut().unwrap() |= ((value >> i & 1) as u8) << *bit;
            *bit = (*bit + 1) % 8;
        }
    };
    push(&mut out, &mut bit, window.0, window.1);
    for chunk in data.chunks(1 << 16) {
        push(&mut out, &mut bit, 0, 1); // ISLAST
        push(&mut out, &mut bit, 0, 2); // MNIBBLES: 4
        push(&mut out, &mut bit, chunk.len() as u32 - 1, 16);
        push(&mut out, &mut bit, 1, 1); // ISUNCOMPRESSED
        bit = 0;
        out.extend(chunk);
    }
    push(&mut out, &mut bit, 0b11, 2); // ISLAST, ISLASTEMPTY
    out
}

/// The fixture `font` wrapped again after `edit` changes its tables.
fn edited(font: &[u8], edit: impl FnOnce(&mut Vec<Table>, &mut Vec<u8>)) -> Result<Vec<u8>, Error> {
    let (flavor, mut tables, mut stream) = unwrap(font);
    edit(&mut tables, &mut stream);
    decode(&wrap(flavor, &tables, &stored(WINDOW_16, &stream)))
}

fn table<'a>(tables: &'a mut [Table], tag: &[u8; 4]) -> &'a mut Table {
    tables.iter_mut().find(|t| &t.tag == tag).unwrap()
}

#[test]
fn a_rewrapped_fixture_decodes_as_before() {
    for (ttf, woff2) in [DEJAVU, INTER] {
        assert_same_font(&edited(woff2, |_, _| {}).unwrap(), ttf);
    }
}

/// The directory may list tables in any order; the font's records are
/// sorted by tag, as OpenType requires.
#[test]
fn an_unsorted_directory_decodes_to_sorted_records() {
    let (ttf, woff2) = DEJAVU;
    let (flavor, tables, stream) = unwrap(woff2);
    let reversed: Vec<(Table, &[u8])> = tables
        .iter()
        .rev()
        .map(|t| (*t, &stream[t.at..t.at + t.bytes]))
        .collect();
    assert!(reversed[0].0.tag > reversed[1].0.tag);
    assert_same_font(&decode(&woff2_of(flavor, &reversed)).unwrap(), ttf);
}

/// WOFF2 stores glyf, loca and hmtx as they are, or transformed; Google's
/// `woff2`, which browsers use, rebuilds a transformed hmtx only from a
/// transformed glyf, and refuses one beside a glyf stored as is.
#[test]
fn tables_stored_as_they_are_decode_but_hmtx_needs_glyf_transformed() {
    let (ttf, woff2) = DEJAVU;
    let (flavor, tables, stream) = unwrap(woff2);
    let original = self::tables(ttf);
    let stored_as_is = |transform_hmtx: bool| {
        let tables: Vec<(Table, &[u8])> = tables
            .iter()
            .map(|t| match &t.tag {
                b"hmtx" if transform_hmtx => (*t, &stream[t.at..t.at + t.bytes]),
                b"glyf" | b"loca" | b"hmtx" => {
                    let bytes = original[&t.tag];
                    let t = Table {
                        original_bytes: bytes.len() as u32,
                        transformed: false,
                        ..*t
                    };
                    (t, bytes)
                }
                _ => (*t, &stream[t.at..t.at + t.bytes]),
            })
            .collect();
        decode(&woff2_of(flavor, &tables))
    };
    assert_same_font(&stored_as_is(false).unwrap(), ttf);
    assert_eq!(
        stored_as_is(true),
        Err(Error::Malformed(
            "its hmtx table is transformed but its glyf table is not"
        ))
    );
}

/// After the compressed data come the metadata block, then the private
/// block, each at the next four-byte boundary, then the end of the file:
/// as Google's `woff2` reads them, so that no block overlaps another or the
/// header.
#[test]
fn blocks_follow_the_compressed_data_in_order() {
    let (_, woff2) = DEJAVU;
    let refused = |file: &[u8]| match decode(file) {
        Err(Error::Malformed(why)) => why,
        other => panic!("decoded: {:?}", other.map(|f| f.len())),
    };
    // The header's metadata offset and length are at 28, its private
    // block's at 40.
    let with_block = |at: usize, offset: usize, bytes: usize, trailing: usize| {
        let mut file = woff2.to_vec();
        file.resize(woff2.len() + bytes + trailing, 7);
        set_length(&mut file);
        set_u32(&mut file, at, offset as u32);
        set_u32(&mut file, at + 4, bytes as u32);
        file
    };
    let end = woff2.len();
    assert_eq!(end % 4, 0);
    for at in [28, 40] {
        // A last block need not be padded.
        assert_eq!(decode(&with_block(at, end, 5, 0)), decode(woff2));
        let not_after = "its metadata or private block does not follow the data before it";
        assert_eq!(refused(&with_block(at, 4, 4, 0)), not_after);
        assert_eq!(refused(&with_block(at, end - 4, 8, 0)), not_after);
        assert_eq!(refused(&with_block(at, end + 4, 4, 4)), not_after);
        assert_eq!(
            refused(&with_block(at, end, 4, 4)),
            "it holds bytes after its last block"
        );
    }
    let mut both = with_block(28, end, 5, 0);
    both.resize(end + 8 + 4, 7);
    set_length(&mut both);
    set_u32(&mut both, 40, (end + 8) as u32);
    set_u32(&mut both, 44, 4);
    assert_eq!(decode(&both), decode(woff2));
    // The private block before the metadata block.
    for (at, offset, bytes) in [(28, end + 8, 4), (40, end, 5)] {
        set_u32(&mut both, at, offset as u32);
        set_u32(&mut both, at + 4, bytes);
    }
    assert_eq!(
        refused(&both),
        "its metadata or private block does not follow the data before it"
    );
    // Compressed data that ends between four-byte boundaries, and the file
    // with it.
    let (flavor, tables, stream) = unwrap(woff2);
    let mut compressed = stored(WINDOW_16, &stream);
    let at = compressed_at(&wrap(flavor, &tables, &compressed));
    while (at + compressed.len()) % 4 != 1 {
        compressed.push(0);
    }
    let mut file = wrap(flavor, &tables, &compressed);
    assert!(
        decode(&file).is_ok(),
        "the Brotli stream ends before its junk"
    );
    file.truncate(at + compressed.len());
    set_length(&mut file);
    assert_eq!(
        refused(&file),
        "its compressed data is not padded to four bytes"
    );
}

#[test]
fn a_long_loca_table_is_rebuilt_long() {
    let (ttf, woff2) = INTER;
    let decoded = edited(woff2, |tables, stream| {
        let glyf = *table(tables, b"glyf");
        let head = *table(tables, b"head");
        // The glyf header's indexFormat and head's indexToLocFormat say long.
        stream[glyf.at + 6..glyf.at + 8].copy_from_slice(&1u16.to_be_bytes());
        stream[head.at + 50..head.at + 52].copy_from_slice(&1u16.to_be_bytes());
        let loca = table(tables, b"loca");
        loca.original_bytes *= 2;
    })
    .unwrap();
    assert_eq!(u16_at(tables(&decoded)[b"head"], 50), 1);
    assert_same_font(&decoded, ttf);
}

/// A font of `count` copies of one 21-byte TrueType glyph, a triangle,
/// whose WOFF2 file names the short loca format: rebuilt at two-byte
/// boundaries, the glyphs fit that format up to 5,957 of them; at four-byte
/// boundaries, only up to 5,461.
fn triangles(count: u16) -> Vec<u8> {
    let n = usize::from(count);
    let mut glyf = Vec::new();
    // Reserved, options, the glyph count and the short loca format.
    for field in [0, 0, count, 0] {
        glyf.extend(field.to_be_bytes());
    }
    let bitmap = n.div_ceil(32) * 4;
    // The streams' sizes: contour counts, point counts, flags, the glyph
    // stream, composites, the box bitmap and its boxes, instructions.
    for size in [2 * n, n, 3 * n, 4 * n, 0, bitmap, 0] {
        glyf.extend((size as u32).to_be_bytes());
    }
    let mut streams: [Vec<u8>; 4] = Default::default();
    for _ in 0..n {
        streams[0].extend(1i16.to_be_bytes());
        streams[1].push(3);
        // (+1, +1), (+100, 0) and (0, +100) from (0, 0), all on the curve.
        streams[2].extend([23, 11, 1]);
        // Their coordinate bytes, then no instructions.
        streams[3].extend([0, 100, 100, 0]);
    }
    streams.iter().for_each(|s| glyf.extend(s));
    glyf.extend(vec![0; bitmap]);
    let mut head = vec![0; 54];
    head[..4].copy_from_slice(&[0, 1, 0, 0]);
    let mut maxp = vec![0, 0, 0x50, 0];
    maxp.extend(count.to_be_bytes());
    let table = |tag: &[u8; 4], original_bytes: usize, transformed, bytes: &[u8]| Table {
        tag: *tag,
        original_bytes: original_bytes as u32,
        transformed,
        at: 0,
        bytes: bytes.len(),
    };
    let tables = [
        table(b"glyf", 22 * n, true, &glyf),
        table(b"loca", 2 * (n + 1), true, &[]),
        table(b"head", head.len(), false, &head),
        table(b"maxp", maxp.len(), false, &maxp),
    ];
    let stream = [glyf, head, maxp].concat();
    wrap(0x0001_0000, &tables, &stored(WINDOW_16, &stream))
}

#[test]
fn a_short_loca_table_holds_every_glyph_its_format_can() {
    let font = decode(&triangles(5_900)).unwrap();
    let t = tables(&font);
    assert_eq!(u16_at(t[b"head"], 50), 0, "the loca format stays short");
    assert_eq!(t[b"glyf"].len(), 22 * 5_900);
    let loca = t[b"loca"];
    assert!((0..=5_900).all(|i| u16_at(loca, 2 * i) as usize == 11 * i));
    let triangle = Glyph::Simple {
        bbox: [1i16, 1, 101, 101]
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect(),
        ends: vec![2],
        instructions: Vec::new(),
        points: vec![(1, 1, true), (101, 1, true), (101, 101, true)],
        overlap: false,
    };
    assert!(glyphs(&font).iter().all(|g| *g == triangle));
    assert_eq!(checksum(&font), 0xB1B0_AFBA);
    assert_eq!(
        decode(&triangles(5_958)),
        Err(Error::Malformed(
            "its glyphs outgrow the short loca format it names"
        ))
    );
}

#[test]
fn a_collection_is_refused() {
    let mut collection = DEJAVU.1.to_vec();
    collection[4..8].copy_from_slice(b"ttcf");
    assert_eq!(decode(&collection), Err(Error::Collection));
    assert_eq!(
        Error::Collection.to_string(),
        "it is a font collection, and a face is one font"
    );
}

/// Brotli's large-window extension is no part of RFC 7932, which WOFF2
/// names, and would let a stream claim a 1 GiB window before its first
/// byte of output.
#[test]
fn a_brotli_stream_with_a_large_window_is_refused() {
    let (flavor, tables, stream) = unwrap(DEJAVU.1);
    assert_eq!(
        decode(&wrap(flavor, &tables, &stored(LARGE_WINDOW_30, &stream))),
        Err(Error::Malformed(
            "its compressed data is not a Brotli stream"
        ))
    );
}

#[test]
fn a_file_that_breaks_the_format_is_refused_with_why() {
    let (_, woff2) = DEJAVU;
    let refused = |result: Result<Vec<u8>, Error>| match result {
        Err(Error::Malformed(why)) => why,
        other => panic!("decoded: {:?}", other.map(|f| f.len())),
    };
    let mut longer = woff2.to_vec();
    longer.push(0);
    assert_eq!(
        refused(decode(&longer)),
        "its header's length is not the file's"
    );
    assert_eq!(refused(decode(&woff2[..20])), "its header ends early");
    assert_eq!(
        refused(decode(b"wOFF and more")),
        "it does not begin with `wOF2`"
    );
    let mut none = woff2.to_vec();
    none[12..14].fill(0);
    assert_eq!(refused(decode(&none)), "it has no tables");
    let mut junk = woff2.to_vec();
    junk[4..8].copy_from_slice(b"JUNK");
    assert_eq!(
        refused(decode(&junk)),
        "its flavor is neither TrueType's nor OpenType's"
    );
    let (flavor, tables, stream) = unwrap(woff2);
    let compressed = stored(WINDOW_16, &stream);
    assert_eq!(
        refused(decode(&wrap(
            flavor,
            &tables,
            &compressed[..compressed.len() - 8]
        ))),
        "its compressed data ends early"
    );

    assert_eq!(
        refused(edited(woff2, |tables, _| tables.retain(|t| &t.tag != b"loca"))),
        "its glyf and loca tables are not a pair stored alike"
    );
    assert_eq!(
        refused(edited(woff2, |tables, _| table(tables, b"cmap")
            .original_bytes += 1)),
        "its tables' data is not the length its directory gives"
    );
    assert_eq!(
        refused(edited(woff2, |tables, _| table(tables, b"loca")
            .original_bytes += 2)),
        "its loca table's length is not its glyph count's"
    );
    assert_eq!(
        refused(edited(woff2, |tables, stream| {
            let head = table(tables, b"head").at;
            stream[head + 51] = 1;
        })),
        "its glyf and head tables name different loca formats"
    );
    // The space, glyph 1, is empty: its box bit is the first byte's second.
    assert_eq!(
        refused(edited(woff2, |tables, stream| {
            let glyf = table(tables, b"glyf").at;
            let sizes: Vec<usize> = (0..5)
                .map(|i| u32_at(stream, glyf + 8 + 4 * i) as usize)
                .collect();
            stream[glyf + 36 + sizes.iter().sum::<usize>()] |= 0x40;
        })),
        "an empty glyph has a bounding box"
    );
    // A window-size code RFC 7932 leaves invalid: 1, 000, 001.
    let mut file = woff2.to_vec();
    file[compressed_at(woff2)] = 0x11;
    assert_eq!(
        refused(decode(&file)),
        "its compressed data is not a Brotli stream"
    );
}

#[test]
fn sizes_are_bounded_before_anything_is_allocated() {
    let (_, woff2) = DEJAVU;
    let big = |bytes: usize| {
        edited(woff2, |tables, _| {
            let last = tables.last_mut().unwrap();
            last.bytes = bytes;
            last.original_bytes = bytes as u32;
        })
    };
    assert_eq!(big(MAX_SFNT_BYTES + 1), Err(Error::TooLarge));
    assert_eq!(
        big(8 << 20),
        Err(Error::Malformed(
            "its tables would decompress more than a hundredfold"
        ))
    );
}

#[test]
fn no_byte_of_a_file_or_its_tables_makes_the_decoder_panic() {
    for (_, woff2) in [DEJAVU, INTER] {
        // Each byte of the header's counts and the directory, every bit flipped.
        let mut file = woff2.to_vec();
        for at in 12..compressed_at(woff2) {
            file[at] = !file[at];
            let _ = decode(&file);
            file[at] = !file[at];
        }
        // Each byte of the tables a decoder rebuilds or reads, likewise.
        let (flavor, tables, mut stream) = unwrap(woff2);
        for t in tables
            .iter()
            .filter(|t| t.transformed || [b"head", b"hhea"].contains(&&t.tag))
        {
            for at in t.at..t.at + t.bytes {
                stream[at] = !stream[at];
                let _ = assemble(flavor, &tables, &stream);
                stream[at] = !stream[at];
            }
        }
    }
}
