//! An SVG file as an image on Linux (LLP 1011.001 D4): sniffed by its bytes,
//! its natural size the root tag's (D1), planned at the box's drawn pixels
//! rather than under the natural size, parsed and resolved by
//! `exact-svg-file` on the decode worker, and painted as an island is
//! (`Painter::svg_picture`): on the worker when the picture has no text,
//! on the paint thread, where the host shapes text, when it has (D3).
use super::png_decode::{DecodePlan, Header};
use crate::text::Shared;
use exact_kernel::svg::Scene;
use exact_kernel::ObjectFit;
use exact_raster::{DecodePermit, Metadata, PixelSize, Refusal, ResidentBytes, MAX_HEADER_BYTES};
use std::io::{Read, Seek, SeekFrom};
use std::sync::Arc;
use tiny_skia::Pixmap;

/// The largest side a picture is drawn at, in device pixels: the island's.
pub(super) const MAX_SIDE: u32 = 4096;

/// What a decode of this picture asks beyond its plan: how it fits its
/// box, and the pixels per CSS pixel it is wanted at (the device's times the
/// zooms above the box). A cap lowers what the raster gets, which the plan's
/// crop carries ([`scale_crop`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ask {
    pub fit: ObjectFit,
    pub scale: f32,
}

impl Default for Ask {
    fn default() -> Self {
        Ask {
            fit: ObjectFit::Fill,
            scale: 1.0,
        }
    }
}

/// Whether the first bytes could begin an XML document (a BOM, white space,
/// then `<`): what earns the prefix read, which a raster's header never
/// pays (metadata inspection allocates nothing for one).
pub(super) fn could_be(head: &[u8]) -> bool {
    let head = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    head.iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'<')
}

/// The header of an SVG document, from a prefix of at most
/// [`MAX_HEADER_BYTES`]: its natural size in CSS pixels taken as layout
/// units, rounded up to whole pixels. `Ok(None)` when the bytes are not an
/// SVG's.
pub(super) fn inspect(
    input: &mut (impl Read + Seek),
    encoded_bytes: u64,
) -> Result<Option<Header>, Refusal> {
    input
        .seek(SeekFrom::Start(0))
        .map_err(|_| Refusal::DecodeFailed)?;
    let want = encoded_bytes.min(MAX_HEADER_BYTES) as usize;
    let mut prefix = vec![0; want];
    let mut read = 0;
    while read < want {
        match input.read(&mut prefix[read..]) {
            Ok(0) => break,
            Ok(n) => read += n,
            Err(_) => return Err(Refusal::DecodeFailed),
        }
    }
    prefix.truncate(read);
    if !exact_svg_file::sniff(&prefix) {
        return Ok(None);
    }
    // An SVG whose root tag is past the prefix has no readable size.
    let Some(natural) = exact_svg_file::natural(&prefix) else {
        return Err(Refusal::HeaderLimit);
    };
    let (w, h) = natural.size();
    if !(w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0) {
        return Err(Refusal::InvalidDimensions);
    }
    let (width, height) = (w.ceil() as u32, h.ceil() as u32);
    if u64::from(width) * u64::from(height) > exact_raster::MAX_SOURCE_PIXELS {
        return Err(Refusal::SourcePixels);
    }
    Ok(Some(Header::svg(Metadata {
        natural: PixelSize { width, height },
        encoded_bytes,
        header_bytes: read as u64,
    })))
}

/// The pixels a picture is drawn at for a box of `desired` device pixels
/// (D1): under `fill` the box's own two axes; under the other fits the
/// natural ratio at the size `object-fit` places it, `none` at the natural
/// size in device pixels; a box not laid out yet at the natural size.
/// [`MAX_SIDE`] and the budget shrink both axes together, and the plan's crop
/// carries the pixels per CSS pixel that leaves ([`scale_crop`]): the scene
/// is resolved for the box whatever capped its raster.
pub(super) fn plan(
    header: Header,
    desired: (f32, f32),
    ask: Ask,
    available: u64,
) -> Result<DecodePlan, Refusal> {
    let natural = header.metadata.natural;
    let (nw, nh) = (natural.width as f32, natural.height as f32);
    let laid_out = desired.0 > 0.0 && desired.1 > 0.0;
    let (w, h) = match ask.fit {
        _ if !laid_out => (nw * ask.scale, nh * ask.scale),
        ObjectFit::Fill => desired,
        ObjectFit::None => (nw * ask.scale, nh * ask.scale),
        ObjectFit::Contain | ObjectFit::ScaleDown | ObjectFit::Cover => {
            let (sx, sy) = (desired.0 / nw, desired.1 / nh);
            let s = match ask.fit {
                ObjectFit::Cover => sx.max(sy),
                ObjectFit::ScaleDown => sx.min(sy).min(ask.scale),
                _ => sx.min(sy),
            };
            (nw * s, nh * s)
        }
    };
    let (width, height) = (w.ceil().max(1.0) as u32, h.ceil().max(1.0) as u32);
    let longest = width.max(height);
    let mut side = longest.min(MAX_SIDE);
    loop {
        let capped = |axis| (u64::from(axis) * u64::from(side)).div_ceil(u64::from(longest)) as u32;
        let pixels = (capped(width), capped(height));
        let candidate = DecodePlan::new(header, pixels);
        if candidate
            .as_ref()
            .is_ok_and(|p| p.peak_bytes() <= available)
            || pixels == (1, 1)
        {
            return candidate.map(|mut plan| {
                plan.crop = scale_crop(ask.scale * (side as f32 / longest as f32));
                plan
            });
        }
        side = side.div_ceil(2);
    }
}

/// The raster's pixels per CSS pixel, carried in an SVG's `RasterKey::crop`. SVGs decode
/// whole, so `full` stays zero (`crop.whole() == true`) while `x` keys the
/// cache by scale and passes it to workers without a sidecar table.
pub(super) fn scale_crop(scale: f32) -> exact_raster::Crop {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    exact_raster::Crop {
        x: scale.to_bits(),
        y: 0,
        full: PixelSize::default(),
    }
}

pub(super) fn scale_from_crop(crop: exact_raster::Crop) -> f32 {
    if crop.whole() && crop.x != 0 {
        let scale = f32::from_bits(crop.x);
        if scale.is_finite() && scale > 0.0 {
            return scale;
        }
    }
    1.0
}

/// Whether a box's new size or fit wants another picture. A fit change asks
/// again when the plans differ, in pixels or in crop (the raster's scale).
/// Otherwise either axis asks again when its planned pixels, or the CSS
/// viewport they are resolved for, grow by more than a quarter or fall under
/// half (under `fill` a ratio change is a different picture). With no zoom
/// and no cap the viewport moves with the pixels; a zoom alone leaves it as
/// it was; a box resized while a zoom holds its pixels moves it. A change of
/// the device's scale is the caller's to ask for.
pub(super) fn resize_changes(
    header: Header,
    previous_ask: Ask,
    previous: (f32, f32),
    next_ask: Ask,
    next: (f32, f32),
    budget: u64,
) -> bool {
    if previous_ask == next_ask && previous == next {
        return false;
    }
    let (Ok(before), Ok(after)) = (
        plan(header, previous, previous_ask, budget),
        plan(header, next, next_ask, budget),
    ) else {
        return false;
    };
    if previous_ask.fit != next_ask.fit {
        return (before.pixels, before.crop) != (after.pixels, after.crop);
    }
    let pixel_band = |before: u32, after: u32| {
        u64::from(after) * 4 > u64::from(before) * 5 || u64::from(after) * 2 < u64::from(before)
    };
    if pixel_band(before.pixels.width, after.pixels.width)
        || pixel_band(before.pixels.height, after.pixels.height)
    {
        return true;
    }
    // At the same scale the pixel comparison also covers the CSS viewport,
    // without rounding either side of the band.
    if before.crop == after.crop {
        return false;
    }
    let before_css = css_size(before.pixels, scale_from_crop(before.crop));
    let after_css = css_size(after.pixels, scale_from_crop(after.crop));
    let css_band = |before: f32, after: f32| after > before * 1.25 || after < before * 0.5;
    css_band(before_css.0, after_css.0) || css_band(before_css.1, after_css.1)
}

/// A picture parsed and resolved on the worker, waiting for the paint
/// thread to draw it with its own font stacks (D3).
pub(super) struct Pending {
    pub permit: DecodePermit,
    pub scene: Scene,
    pub fonts: Vec<Vec<(bool, String)>>,
    pub css: (f32, f32),
    pub scale: f32,
    pub natural: (u32, u32),
    pub source: Arc<super::workers::SourceOwner>,
}

/// What the worker made of a picture.
pub(super) enum Decoded {
    /// Painted, on the worker.
    Pixels(Pixmap),
    /// Resolved; the paint thread paints it.
    Later(Scene, Vec<Vec<(bool, String)>>),
}

/// Parse `bytes` and resolve the scene at the CSS size the plan's pixels
/// are at `scale`, then paint it here unless it has text.
pub(super) fn decode(
    name: &str,
    bytes: &[u8],
    plan: &DecodePlan,
    scale: f32,
    cancelled: impl Fn() -> bool,
) -> Result<Decoded, Refusal> {
    // No credentials, query, fragment, or `data:` payload is logged, and the
    // parser's diagnostics, which quote what the file holds, are counted, not
    // quoted (a bundled file's are the compiler's to name, LLP 1011.001 D5).
    let name = super::journal::journal_source(name);
    let log = |line: String| eprintln!("{}", super::remote::redacted(&line, &name));
    let text = std::str::from_utf8(bytes).map_err(|_| {
        log(format!("exact: image `{name}`: not UTF-8 text"));
        Refusal::DecodeFailed
    })?;
    let loaded = exact_svg_file::load(text).map_err(|_| {
        log(format!("exact: image `{name}`: not an SVG this host reads"));
        Refusal::DecodeFailed
    })?;
    if !loaded.document.warnings.is_empty() {
        let count = loaded.document.warnings.len();
        log(format!(
            "exact: image `{name}`: {count} parts this host does not draw"
        ));
    }
    if cancelled() {
        return Err(Refusal::Stale);
    }
    let css = css_size(plan.pixels, scale);
    let scene = loaded.scene(css.0, css.1);
    if let Some(limit) = scene.over {
        log(format!("exact: image `{name}`: {limit}"));
        return Err(Refusal::DecodeFailed);
    }
    if loaded.document.text {
        return Ok(Decoded::Later(scene, loaded.document.fonts));
    }
    WORKER_TEXT
        .with(|engine| paint(engine.clone(), &scene, css, scale, plan.pixels))
        .map(Decoded::Pixels)
}

/// The CSS size a plan's pixels cover at `scale` raster pixels per CSS pixel.
pub(super) fn css_size(pixels: PixelSize, scale: f32) -> (f32, f32) {
    (pixels.width as f32 / scale, pixels.height as f32 / scale)
}

thread_local! {
    /// A worker's own text engine: a painter needs one, and a picture
    /// without text asks it for nothing.
    static WORKER_TEXT: Shared = crate::text::TextEngine::shared();
}

/// `scene` painted into `pixels`, exactly.
pub(super) fn paint(
    text: Shared,
    scene: &Scene,
    css: (f32, f32),
    scale: f32,
    pixels: PixelSize,
) -> Result<Pixmap, Refusal> {
    let drawn =
        crate::paint::Painter::svg_picture(text, scene, css, scale, false).map_err(|e| {
            let line = format!("exact: an SVG image did not draw: {e}");
            eprintln!("{}", super::remote::without_queries(&line));
            Refusal::DecodeFailed
        })?;
    if (drawn.width(), drawn.height()) != (pixels.width, pixels.height) {
        return Err(Refusal::ActualExceedsReservation);
    }
    Ok(drawn)
}

/// Finish a pending picture on the paint thread: paint it with the
/// image's font stacks and complete its permit as the worker completes a
/// raster's.
pub(super) fn finish(text: &Shared, pending: Pending) {
    let Pending {
        permit,
        scene,
        fonts,
        css,
        scale,
        natural,
        source,
    } = pending;
    if permit.is_cancelled() {
        permit.fail();
        return;
    }
    let pixels = permit.key().pixels;
    // This charge precedes the painter's allocation of the picture.
    let charge = permit.allocation_charge();
    let text = if fonts.is_empty() {
        text.clone()
    } else {
        text.borrow().for_svg(&fonts)
    };
    match paint(text, &scene, css, scale, pixels) {
        Ok(drawn) => {
            let bitmap = Arc::new(super::Bitmap::from_source(
                drawn.into(),
                natural,
                exact_raster::Crop::default(),
                charge,
                source,
            ));
            let bytes = bitmap.bytes();
            let _ = permit.complete(
                bitmap,
                ResidentBytes {
                    output: bytes,
                    copy: 0,
                },
            );
        }
        Err(_) => permit.fail(),
    }
}
