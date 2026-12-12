//! ISO-BMFF image dimensions (`ftyp` + `meta` -> `pitm`/`iprp`/`ipco`/`ipma`) for
//! HEIF/HEIC (ISO/IEC 23008-12 §6.5.3, §6.5.8, §6.5.10, §9.3.2) and AVIF without decoding.

const MAX_BOXES: usize = 256;
const MAX_PROPS: usize = 256;
const MAX_IPMA_ENTRIES: usize = 1024;

const BRANDS: [&[u8; 4]; 12] = [
    b"avif", b"avis", b"heic", b"heix", b"heim", b"heis", b"mif1", b"msf1", b"hevc", b"hevx",
    b"hevm", b"hevs",
];

enum Prop {
    Ispe(u32, u32),
    Irot(u8),
    Clap(u32, u32),
    Other,
}

struct BoxIter<'a> {
    rest: &'a [u8],
    seen: usize,
}

impl<'a> BoxIter<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self {
            rest: bytes,
            seen: 0,
        }
    }
}

impl<'a> Iterator for BoxIter<'a> {
    type Item = (&'a [u8; 4], &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        if self.seen >= MAX_BOXES || self.rest.len() < 8 {
            return None;
        }
        let size32 = u32::from_be_bytes(self.rest[0..4].try_into().ok()?);
        let kind: &'a [u8; 4] = self.rest[4..8].try_into().ok()?;
        let (hdr, end) = match size32 {
            0 => (8usize, self.rest.len()),
            1 => {
                if self.rest.len() < 16 {
                    return None;
                }
                let size64 = u64::from_be_bytes(self.rest[8..16].try_into().ok()?);
                (16, usize::try_from(size64).ok()?)
            }
            n => (8, n as usize),
        };
        if end < hdr || end > self.rest.len() {
            return None;
        }
        let payload = &self.rest[hdr..end];
        self.rest = &self.rest[end..];
        self.seen += 1;
        Some((kind, payload))
    }
}

fn has_image_brand(ftyp: &[u8]) -> bool {
    if ftyp.len() < 8 || !(ftyp.len() - 8).is_multiple_of(4) {
        return false;
    }
    let major: [u8; 4] = ftyp[0..4].try_into().unwrap();
    let (compat, _) = ftyp[8..].as_chunks::<4>();
    std::iter::once(&major)
        .chain(compat)
        .any(|brand| BRANDS.contains(&brand))
}

fn parse_pitm(payload: &[u8]) -> Option<u32> {
    let version = *payload.first()?;
    if version == 0 {
        Some(u32::from(u16::from_be_bytes(
            payload.get(4..6)?.try_into().ok()?,
        )))
    } else {
        Some(u32::from_be_bytes(payload.get(4..8)?.try_into().ok()?))
    }
}

fn parse_ipco(payload: &[u8]) -> Vec<Prop> {
    let mut props = Vec::new();
    for (kind, body) in BoxIter::new(payload) {
        if props.len() >= MAX_PROPS {
            break;
        }
        let prop = match kind {
            b"ispe" if body.len() >= 12 => {
                let w = u32::from_be_bytes(body[4..8].try_into().unwrap());
                let h = u32::from_be_bytes(body[8..12].try_into().unwrap());
                Prop::Ispe(w, h)
            }
            b"irot" if !body.is_empty() => Prop::Irot(body[0] & 0x03),
            b"clap" if body.len() >= 32 => {
                let wn = u32::from_be_bytes(body[0..4].try_into().unwrap());
                let wd = u32::from_be_bytes(body[4..8].try_into().unwrap());
                let hn = u32::from_be_bytes(body[8..12].try_into().unwrap());
                let hd = u32::from_be_bytes(body[12..16].try_into().unwrap());
                if wd > 0 && hd > 0 {
                    let w = ((u64::from(wn) + u64::from(wd) / 2) / u64::from(wd)) as u32;
                    let h = ((u64::from(hn) + u64::from(hd) / 2) / u64::from(hd)) as u32;
                    Prop::Clap(w, h)
                } else {
                    Prop::Other
                }
            }
            _ => Prop::Other,
        };
        props.push(prop);
    }
    props
}

fn collect_ipma(payload: &[u8], primary_id: u32, out: &mut Vec<usize>) -> Option<()> {
    if payload.len() < 8 {
        return None;
    }
    let version = payload[0];
    let flags = u32::from_be_bytes([0, payload[1], payload[2], payload[3]]);
    let entry_count = u32::from_be_bytes(payload[4..8].try_into().ok()?) as usize;
    if entry_count > MAX_IPMA_ENTRIES {
        return None;
    }
    let wide_index = (flags & 1) != 0;
    let mut pos = 8usize;
    for _ in 0..entry_count {
        let item_id = if version < 1 {
            let id = u32::from(u16::from_be_bytes(
                payload.get(pos..pos + 2)?.try_into().ok()?,
            ));
            pos += 2;
            id
        } else {
            let id = u32::from_be_bytes(payload.get(pos..pos + 4)?.try_into().ok()?);
            pos += 4;
            id
        };
        let assoc_count = usize::from(*payload.get(pos)?);
        pos += 1;
        for _ in 0..assoc_count {
            let index = if wide_index {
                let raw = u16::from_be_bytes(payload.get(pos..pos + 2)?.try_into().ok()?);
                pos += 2;
                usize::from(raw & 0x7fff)
            } else {
                let raw = *payload.get(pos)?;
                pos += 1;
                usize::from(raw & 0x7f)
            };
            if item_id == primary_id && index > 0 {
                out.push(index);
            }
        }
    }
    Some(())
}

fn parse_meta(payload: &[u8]) -> Option<(f64, f64)> {
    // `meta` is a FullBox: 4-byte version+flags followed by child boxes.
    let children = payload.get(4..)?;
    let mut primary_id = None;
    let mut iprp_payload = None;
    for (kind, body) in BoxIter::new(children) {
        match kind {
            b"pitm" if primary_id.is_none() => primary_id = parse_pitm(body),
            b"iprp" if iprp_payload.is_none() => iprp_payload = Some(body),
            _ => {}
        }
    }
    let iprp = iprp_payload?;
    let mut props = Vec::new();
    let mut ipmas = Vec::new();
    for (kind, body) in BoxIter::new(iprp) {
        match kind {
            b"ipco" if props.is_empty() => props = parse_ipco(body),
            b"ipma" => ipmas.push(body),
            _ => {}
        }
    }
    let (mut w, mut h) = if let Some(pid) = primary_id {
        let mut indices = Vec::new();
        for ipma in ipmas {
            collect_ipma(ipma, pid, &mut indices)?;
        }
        let mut dims = None;
        for &idx in &indices {
            if let Some(Prop::Ispe(iw, ih)) = props.get(idx - 1) {
                dims = Some((*iw, *ih));
                break;
            }
        }
        let (mut w, mut h) = dims?;
        // Transformative properties apply in `ipma` association order (ISO/IEC 23008-12 §6.5.8).
        for &idx in &indices {
            match props.get(idx - 1) {
                Some(Prop::Clap(cw, ch)) if *cw > 0 && *ch > 0 && *cw <= w && *ch <= h => {
                    (w, h) = (*cw, *ch);
                }
                Some(Prop::Irot(1 | 3)) => {
                    std::mem::swap(&mut w, &mut h);
                }
                _ => {}
            }
        }
        (w, h)
    } else if ipmas.is_empty() {
        let mut ispes = props.iter().filter_map(|p| match p {
            Prop::Ispe(w, h) => Some((*w, *h)),
            _ => None,
        });
        let first = ispes.next()?;
        if ispes.next().is_some() {
            return None;
        }
        first
    } else {
        return None;
    };
    if w == 0 || h == 0 {
        return None;
    }
    // Keep clippy/compiler happy with non-mut bindings after transforms.
    let _ = (&mut w, &mut h);
    Some((f64::from(w), f64::from(h)))
}

/// Pixel `(width, height)` of an ISO-BMFF still image (HEIC/HEIF/AVIF), after `clap` and `irot`.
pub(super) fn dimensions(bytes: &[u8]) -> Option<(f64, f64)> {
    let mut top = BoxIter::new(bytes);
    let (kind, ftyp) = top.next()?;
    if kind != b"ftyp" || !has_image_brand(ftyp) {
        return None;
    }
    for (kind, body) in top {
        if kind == b"meta" {
            return parse_meta(body);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    fn mk_full_box(kind: &[u8; 4], version: u8, flags: u32, payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::with_capacity(4 + payload.len());
        body.push(version);
        body.extend_from_slice(&flags.to_be_bytes()[1..4]);
        body.extend_from_slice(payload);
        mk_box(kind, &body)
    }

    fn mk_ftyp(major: &[u8; 4], compat: &[&[u8; 4]]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(major);
        body.extend_from_slice(&0u32.to_be_bytes());
        for c in compat {
            body.extend_from_slice(*c);
        }
        mk_box(b"ftyp", &body)
    }

    fn mk_ispe(w: u32, h: u32) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&w.to_be_bytes());
        body.extend_from_slice(&h.to_be_bytes());
        mk_full_box(b"ispe", 0, 0, &body)
    }

    fn mk_clap(wn: u32, wd: u32, hn: u32, hd: u32) -> Vec<u8> {
        let mut body = Vec::new();
        for v in [wn, wd, hn, hd, 0, 1, 0, 1] {
            body.extend_from_slice(&v.to_be_bytes());
        }
        mk_box(b"clap", &body)
    }

    fn mk_ipma_v0(entries: &[(u16, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&(entries.len() as u32).to_be_bytes());
        for &(id, assocs) in entries {
            body.extend_from_slice(&id.to_be_bytes());
            body.push(assocs.len() as u8);
            body.extend_from_slice(assocs);
        }
        mk_full_box(b"ipma", 0, 0, &body)
    }

    fn mk_heic(
        major: &[u8; 4],
        compat: &[&[u8; 4]],
        primary: u16,
        ipco_boxes: &[Vec<u8>],
        ipma: Vec<u8>,
    ) -> Vec<u8> {
        let mut ipco_body = Vec::new();
        for b in ipco_boxes {
            ipco_body.extend_from_slice(b);
        }
        let mut iprp_body = mk_box(b"ipco", &ipco_body);
        iprp_body.extend_from_slice(&ipma);
        let mut meta_body = mk_full_box(b"pitm", 0, 0, &primary.to_be_bytes());
        meta_body.extend_from_slice(&mk_box(b"iprp", &iprp_body));
        let mut out = mk_ftyp(major, compat);
        out.extend_from_slice(&mk_full_box(b"meta", 0, 0, &meta_body));
        out
    }

    #[test]
    fn reads_heic_avif_rotation_clap_and_primary_item_selection() {
        let heic = mk_heic(
            b"heic",
            &[b"mif1", b"heic"],
            2,
            &[mk_ispe(320, 240), mk_ispe(4032, 3024)],
            mk_ipma_v0(&[(1, &[0x81]), (2, &[0x82])]),
        );
        assert_eq!(dimensions(&heic), Some((4032.0, 3024.0)));

        // Quarter-turn `irot` (angle 1 = 90° CCW, angle 3 = 270° CCW) swaps width & height;
        // angle 2 (180°) keeps them.
        for (angle, expected) in [
            (0u8, (4032.0, 3024.0)),
            (1, (3024.0, 4032.0)),
            (2, (4032.0, 3024.0)),
            (3, (3024.0, 4032.0)),
        ] {
            let rotated = mk_heic(
                b"heic",
                &[b"mif1"],
                1,
                &[mk_ispe(4032, 3024), mk_box(b"irot", &[angle])],
                mk_ipma_v0(&[(1, &[0x01, 0x02])]),
            );
            assert_eq!(dimensions(&rotated), Some(expected), "angle={angle}");
        }

        // `clap` crop followed by `irot` 90° swaps the cropped dimensions (AVIF + v1 32-bit `pitm`/`ipma`).
        let mut ipco_body = Vec::new();
        ipco_body.extend_from_slice(&mk_ispe(1920, 1080));
        ipco_body.extend_from_slice(&mk_clap(1200, 1, 800, 1));
        ipco_body.extend_from_slice(&mk_box(b"irot", &[1]));
        let mut ipma_v1_body = Vec::new();
        ipma_v1_body.extend_from_slice(&1u32.to_be_bytes());
        ipma_v1_body.extend_from_slice(&7u32.to_be_bytes());
        ipma_v1_body.push(3);
        for idx in [0x8001u16, 0x8002, 0x8003] {
            ipma_v1_body.extend_from_slice(&idx.to_be_bytes());
        }
        let mut iprp_body = mk_box(b"ipco", &ipco_body);
        iprp_body.extend_from_slice(&mk_full_box(b"ipma", 1, 1, &ipma_v1_body));
        // `iprp` before `pitm` inside `meta` also works.
        let mut meta_body = mk_box(b"iprp", &iprp_body);
        meta_body.extend_from_slice(&mk_full_box(b"pitm", 1, 0, &7u32.to_be_bytes()));
        let mut avif = mk_ftyp(b"avif", &[b"mif1", b"miaf"]);
        avif.extend_from_slice(&mk_box(b"free", &[0; 12]));
        avif.extend_from_slice(&mk_full_box(b"meta", 0, 0, &meta_body));
        assert_eq!(dimensions(&avif), Some((800.0, 1200.0)));
    }

    #[test]
    fn refuses_non_image_brands_zero_dimensions_and_truncated_boxes() {
        let mp4 = mk_heic(
            b"isom",
            &[b"mp41"],
            1,
            &[mk_ispe(1920, 1080)],
            mk_ipma_v0(&[(1, &[1])]),
        );
        assert_eq!(dimensions(&mp4), None);

        let zero = mk_heic(
            b"heic",
            &[b"mif1"],
            1,
            &[mk_ispe(0, 1080)],
            mk_ipma_v0(&[(1, &[1])]),
        );
        assert_eq!(dimensions(&zero), None);

        let valid = mk_heic(
            b"heic",
            &[b"mif1"],
            1,
            &[mk_ispe(640, 480)],
            mk_ipma_v0(&[(1, &[1])]),
        );
        for cut in 0..valid.len() {
            assert_eq!(dimensions(&valid[..cut]), None, "cut={cut}");
        }
    }

    #[test]
    fn copy_in_with_reads_heic_dimensions() {
        let src =
            std::env::temp_dir().join(format!("exact-picker-heic-{}.heic", std::process::id()));
        let heic = mk_heic(
            b"heic",
            &[b"mif1", b"heic"],
            1,
            &[mk_ispe(4032, 3024), mk_box(b"irot", &[1])],
            mk_ipma_v0(&[(1, &[0x01, 0x02])]),
        );
        std::fs::write(&src, &heic).unwrap();
        let app_path = format!("app:/tmp/picked/heic-{}.heic", std::process::id());
        let picked =
            crate::picker::copy_in(&src, &app_path, "image/heic").expect("copy_in succeeds");
        assert_eq!(picked.width, Some(3024.0));
        assert_eq!(picked.height, Some(4032.0));
        assert_eq!(picked.mime, "image/heic");
        let _ = std::fs::remove_file(&src);
        if let Some(dst) = crate::picker::resolve(&app_path) {
            let _ = std::fs::remove_file(dst);
        }
    }
}
