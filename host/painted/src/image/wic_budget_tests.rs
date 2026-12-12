use super::{decode_rows, inspect, Cursor, DecodePlan};
use crate::image::{
    jpeg_decode,
    png_decode::{Header, PlatformFormat},
    sizing,
};
use exact_raster::{Metadata, PixelSize, RasterKey, SESSION_BYTES};

fn photo(width: u32, height: u32, encoded_bytes: u64, format: PlatformFormat) -> Header {
    Header::platform_format(
        Metadata {
            natural: PixelSize { width, height },
            encoded_bytes,
            header_bytes: 64,
        },
        format,
    )
}

#[test]
fn windows_charges_a_baseline_jpeg_its_rows_and_a_progressive_one_its_frame() {
    let encoded = 8 << 20;
    let jpeg = |width, height, format| photo(width, height, encoded, format);
    let row_scratch = |width| encoded + u64::from(width) * 8 + (1 << 20);
    for (w, h) in [(4000, 3000), (8160, 6120)] {
        let photo = jpeg(w, h, PlatformFormat::Jpeg);
        for (desired, pixels) in [
            ((1868., 1401.), (1920, 1440)),
            ((w as f32, h as f32), (2048, 1536)),
        ] {
            let plan = sizing::plan(photo, desired, SESSION_BYTES).unwrap();
            assert_eq!((plan.pixels.width, plan.pixels.height), pixels);
            assert_eq!(plan.peak_bytes(), row_scratch(w) + plan.output_bytes());
            assert!(plan.peak_bytes() <= SESSION_BYTES);
        }

        let progressive = jpeg(w, h, PlatformFormat::JpegProgressive);
        let plan = DecodePlan::new(progressive, (1868, 1401)).unwrap();
        assert_eq!(
            plan.peak_bytes(),
            row_scratch(w) + u64::from(w) * u64::from(h) * 4 + plan.output_bytes()
        );
    }

    let photo = jpeg(8000, 6000, PlatformFormat::Jpeg);
    let thumb = DecodePlan::new(photo, (200, 150)).unwrap();
    assert_eq!(
        thumb.peak_bytes(),
        row_scratch(8000) + 1000 * 750 * 3 + thumb.output_bytes()
    );
    let turned = jpeg(8008, 6000, PlatformFormat::Jpeg).oriented(6);
    let thumb = DecodePlan::new(turned, (150, 200)).unwrap();
    assert_eq!(
        thumb.peak_bytes(),
        row_scratch(8008) + (1001u64 * 3).next_multiple_of(4) * 750 + 2 * thumb.output_bytes()
    );

    // At 12 MiB, the requested output and the 1×1 DCT path both cost too
    // much. The intermediate size fits by streaming from the source.
    let photo = jpeg(4000, 2502, PlatformFormat::Jpeg);
    let budget = 12 << 20;
    assert!(DecodePlan::new(photo, (1, 1)).unwrap().peak_bytes() > budget);
    let plan = sizing::plan(photo, (2048., 0.), budget).unwrap();
    assert_eq!((plan.pixels.width, plan.pixels.height), (1115, 698));
    assert!(plan.peak_bytes() <= budget);
    let refused = sizing::plan(photo, (2048., 0.), encoded).unwrap();
    assert_eq!((refused.pixels.width, refused.pixels.height), (2048, 1282));
    assert!(refused.peak_bytes() > encoded);
    assert!(sizing::fit(photo, (4000, 2502), encoded).is_none());
    let smallest = DecodePlan::new(photo, (1, 1)).unwrap().for_budget(encoded);
    assert_eq!(smallest.peak_bytes(), row_scratch(4000) + 4);
}

#[test]
fn windows_finds_a_fitting_jpeg_size_between_halves() {
    for (encoded_bytes, expected, min_fits) in [
        (
            28 << 20,
            PixelSize {
                width: 1115,
                height: 698,
            },
            false,
        ),
        (
            24_967_852,
            PixelSize {
                width: 1731,
                height: 1083,
            },
            true,
        ),
    ] {
        let photo = photo(4000, 2502, encoded_bytes, PlatformFormat::Jpeg);
        assert_eq!(
            DecodePlan::new(photo, (1, 1)).unwrap().peak_bytes() <= SESSION_BYTES,
            min_fits
        );
        let view = sizing::plan(photo, (1868., 0.), SESSION_BYTES).unwrap();
        let canvas = sizing::fit(photo, (4000, 2502), SESSION_BYTES).unwrap();
        for fit in [view, canvas] {
            assert_eq!(fit.pixels, expected);
            assert!(fit.peak_bytes() <= SESSION_BYTES, "{fit:?}");
        }
    }
}

#[test]
fn windows_streams_a_thumbnail_when_only_its_dct_bitmap_exceeds_budget() {
    let photo = photo(8000, 6000, 30 << 20, PlatformFormat::Jpeg);
    let fit = sizing::plan(photo, (200., 150.), SESSION_BYTES).unwrap();
    assert_eq!(
        fit.pixels,
        PixelSize {
            width: 256,
            height: 192
        }
    );
    assert_eq!(fit.peak_bytes(), 32_766_464);
    assert!(fit.wic_reduction().is_none());
    let preferred = DecodePlan::new(photo, (256, 192)).unwrap();
    assert_eq!(preferred.peak_bytes(), 35_016_464);
    assert_ne!(preferred.storage(), fit.storage());
}

fn grayscale_jpeg_header(width: u16, height: u16) -> [u8; 25] {
    let mut bytes =
        *b"\xff\xd8\xff\xc0\0\x0b\x08\0\0\0\0\x01\x01\x11\0\xff\xda\0\x08\x01\x01\0\0\x3f\0";
    bytes[7..9].copy_from_slice(&height.to_be_bytes());
    bytes[9..11].copy_from_slice(&width.to_be_bytes());
    bytes
}

#[test]
fn windows_does_not_charge_a_grayscale_jpeg_for_a_bgr_bitmap() {
    let bytes = grayscale_jpeg_header(8000, 6000);
    let header = jpeg_decode::inspect(&mut Cursor::new(bytes), 30 << 20).unwrap();
    let plan = sizing::plan(header, (200., 150.), SESSION_BYTES).unwrap();
    assert_eq!((plan.pixels.width, plan.pixels.height), (256, 192));
    assert_eq!(plan.peak_bytes(), 32_766_464);
}

#[test]
fn windows_streams_a_large_baseline_jpeg_when_the_dct_buffer_is_over_budget() {
    let mut bytes = {
        let mut picture = tiny_skia::Pixmap::new(4000, 3000).unwrap();
        picture.fill(tiny_skia::Color::from_rgba8(180, 90, 40, 255));
        let encoding = exact_runner::canvas_capture::Encoding::new("image/jpeg", Some(0.9));
        crate::canvas2d::capture::encode(&picture, &encoding)
            .unwrap()
            .0
    };
    let header = inspect(&mut Cursor::new(&bytes), bytes.len() as u64).unwrap();
    let plan = sizing::plan(header, (800., 600.), SESSION_BYTES).unwrap();
    assert!(plan.peak_bytes() <= SESSION_BYTES);
    let pixels = decode_rows(Cursor::new(&bytes), &plan, || false).unwrap();
    assert_eq!(jpeg_decode::observed().1, None);
    assert_eq!((pixels.width(), pixels.height()), (896, 672));
    for (actual, expected) in pixels.data()[..4].iter().zip([180, 90, 40, 255]) {
        assert!(actual.abs_diff(expected) <= 3, "{actual} vs {expected}");
    }

    let preferred = DecodePlan::new(header, (128, 96)).unwrap();
    let budget = preferred.peak_bytes() - 1;
    let streamed = preferred.for_budget(budget);
    assert!(preferred.wic_reduction().is_some());
    assert!(streamed.peak_bytes() <= budget);
    let cropped = streamed.part(20, 10, (64, 48)).unwrap();
    for plan in [streamed, cropped] {
        let key = RasterKey {
            source: 1,
            generation: 1,
            pixels: plan.pixels,
            variant: plan.storage(),
            crop: plan.crop,
        };
        let rebuilt = DecodePlan::of_key(header, &key).unwrap();
        assert_eq!(rebuilt.cost, plan.cost);
        let picture = decode_rows(Cursor::new(&bytes), &rebuilt, || false).unwrap();
        assert_eq!(jpeg_decode::observed().1, None);
        assert_eq!(
            (picture.width(), picture.height()),
            (key.pixels.width, key.pixels.height)
        );
    }

    // At thumbnail size, a colour replacement could need an unreserved DCT bitmap.
    let gray = grayscale_jpeg_header(4000, 3000);
    let gray = jpeg_decode::inspect(&mut Cursor::new(gray), bytes.len() as u64).unwrap();
    let thumb = DecodePlan::new(gray, (128, 96)).unwrap();
    assert!(matches!(
        decode_rows(Cursor::new(&bytes), &thumb, || false),
        Err(exact_raster::Refusal::ConflictingMetadata)
    ));

    // A progressive header of the same size must not use a baseline plan.
    let sof = bytes
        .windows(2)
        .position(|marker| marker == [0xff, 0xc0])
        .unwrap();
    bytes[sof + 1] = 0xc2;
    assert!(matches!(
        decode_rows(Cursor::new(&bytes), &plan, || false),
        Err(exact_raster::Refusal::ConflictingMetadata)
    ));
}

#[test]
fn windows_rotated_12mp_jpeg_uses_larger_session_budget() {
    let turned = photo(4000, 3000, 12 << 20, PlatformFormat::Jpeg).oriented(6);
    let capped = sizing::plan(turned, (1401., 1868.), SESSION_BYTES).unwrap();
    assert_eq!((capped.pixels.width, capped.pixels.height), (1365, 1820));
    assert!(capped.peak_bytes() <= SESSION_BYTES);

    let larger = 64 << 20;
    let full = sizing::plan(turned, (1401., 1868.), larger).unwrap();
    assert_eq!((full.pixels.width, full.pixels.height), (1440, 1920));
    assert!(full.peak_bytes() > SESSION_BYTES && full.peak_bytes() <= larger);
    assert!(sizing::resize_changes_decode(
        turned,
        (700., 934.),
        (1401., 1868.),
        larger,
    ));
}
