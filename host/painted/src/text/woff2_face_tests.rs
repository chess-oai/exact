//! LLP 1019 D5: a declared WOFF2 face draws as the font it compresses, from
//! a bundled file or from a delivered generation's bytes.
use super::*;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

const TTF: &[u8] = include_bytes!("../../../woff2/fixtures/DejaVuSans-Hi.ttf");
const WOFF2: &[u8] = include_bytes!("../../../woff2/fixtures/DejaVuSans-Hi.woff2");
const TEXT: &str = "Hi éÅ";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../woff2/fixtures")
}

/// A catalog of one family per source, each one 400 face, and each
/// family's stack.
fn declared(sources: &[&str], assets: &Assets) -> (catalog::Catalog, Vec<u16>) {
    let plan = contract::compile("component App\n  view\n    text \"fixture\"\n").unwrap();
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
    let mut stacks = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let face = exact_plan::builder::Face {
            source,
            weight: [400, 400],
            stretch: [1000, 1000],
            italic: false,
        };
        let family = builder.font_family(&format!("Face {i}"), &[face]);
        stacks.push(
            builder
                .font_stack(&[(StackMemberKind::Family, Some(family))])
                .0 as u16,
        );
    }
    let plan = builder.finish().unwrap();
    (catalog::Catalog::for_assets(&plan, assets), stacks)
}

fn shape(engine: &mut TextEngine, family: u16) -> Rc<Paragraph> {
    let style = exact_kernel::StyleProps::default().with_rows(|rows| {
        rows.font_family = family;
        rows.font_size = 32.;
    });
    engine.paragraph(&crate::paint::text_spec(&style, TEXT), None)
}

fn glyphs(p: &Paragraph) -> Vec<(u32, f32)> {
    p.layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|g| (g.glyph_id, g.w)))
        .collect()
}

#[test]
fn a_woff2_face_draws_as_the_font_it_compresses() {
    let bytes = |name: &str| match name {
        "DejaVuSans-Hi.ttf" => Some(Arc::from(TTF)),
        "DejaVuSans-Hi.woff2" => Some(Arc::from(WOFF2)),
        _ => None,
    };
    let bundled = Assets::embedded(fixtures());
    let delivered = Assets::selected(PathBuf::new(), Arc::new(move |name| Ok(bytes(name))));
    let sfnt = exact_woff2::decode(WOFF2).unwrap();
    for assets in [bundled, delivered] {
        let (catalog, stacks) = declared(&["DejaVuSans-Hi.ttf", "DejaVuSans-Hi.woff2"], &assets);
        for &stack in &stacks {
            assert!(
                matches!(
                    catalog.families[usize::from(stack)].as_slice(),
                    [FamilyChoice::Declared(_)]
                ),
                "each face registers"
            );
        }
        let mut engine = TextEngine::with_catalog(catalog);
        let (ttf, woff2) = (shape(&mut engine, stacks[0]), shape(&mut engine, stacks[1]));
        assert_eq!(glyphs(&woff2), glyphs(&ttf));
        assert!(
            glyphs(&ttf).iter().all(|(id, _)| *id != 0),
            "every letter is in the face"
        );
        assert_eq!(woff2.width, ttf.width);
        let face = &woff2.lines().faces[0].font;
        assert_eq!(face.data.data(), sfnt.as_slice());
        // No file holds the decoded bytes, so no path names them.
        assert_eq!(engine.catalog.borrow().file(face), None);
    }
}

#[test]
fn a_woff2_face_that_does_not_decode_leaves_its_family_absent() {
    let mut collection = WOFF2.to_vec();
    collection[4..8].copy_from_slice(b"ttcf");
    let collection: Arc<[u8]> = Arc::from(collection);
    let assets = Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| Ok((name == "brand.woff2").then(|| collection.clone()))),
    );
    let (catalog, stacks) = declared(&["brand.woff2"], &assets);
    assert!(
        matches!(
            catalog.families[usize::from(stacks[0])].as_slice(),
            [FamilyChoice::SansSerif]
        ),
        "the stack falls through to the last resort"
    );
}

/// Stacks that name one WOFF2 file share one decoded font, from one read
/// of a delivered generation's bytes, rather than a copy each.
#[test]
fn stacks_that_name_one_woff2_file_share_its_decoded_font() {
    let reads = Arc::new(AtomicUsize::new(0));
    let counted = reads.clone();
    let delivered = Assets::selected(
        PathBuf::new(),
        Arc::new(move |name| {
            counted.fetch_add(1, Ordering::Relaxed);
            Ok((name == "DejaVuSans-Hi.woff2").then(|| Arc::from(WOFF2)))
        }),
    );
    for assets in [Assets::embedded(fixtures()), delivered] {
        let (catalog, stacks) = declared(&["DejaVuSans-Hi.woff2"; 3], &assets);
        let mut engine = TextEngine::with_catalog(catalog);
        let blobs: Vec<u64> = stacks
            .iter()
            .map(|&stack| shape(&mut engine, stack).lines().faces[0].font.data.id())
            .collect();
        assert_eq!(blobs.len(), 3);
        assert!(blobs.windows(2).all(|w| w[0] == w[1]), "{blobs:?}");
    }
    assert_eq!(reads.load(Ordering::Relaxed), 1);
}
