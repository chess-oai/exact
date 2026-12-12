//! The Canvas gallery on Linux: its TypeScript data module draws every
//! canvas (LLP 1056), replayed into tiny-skia.

include!(concat!(env!("OUT_DIR"), "/module.rs"));
const PLAN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/app.plan"));
const COMPAT: &str = include_str!(concat!(env!("OUT_DIR"), "/compat.json"));

type ExactEmbeddedData = canvas_gallery_data::Data<exact_js::Placed<exact_js::Module>>;
fn embedded_data() -> ExactEmbeddedData {
    canvas_gallery_data::mixed(
        exact_js::Module::new(APP_BYTECODE, APP, GRANTS)
            .with_canvas_surfaces(CANVAS_SURFACES)
            .placed(TYPESCRIPT_PLACEMENT),
        RUST_PLACEMENT,
        APP_BASE,
    )
}
include!(concat!(env!("OUT_DIR"), "/logic.rs"));
include!(concat!(env!("OUT_DIR"), "/packages.rs"));
include!(concat!(env!("OUT_DIR"), "/hatches.rs"));
include!(concat!(env!("OUT_DIR"), "/linux.rs"));
