fn main() {
    let platform = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        // tvOS and watchOS reuse the manifest's iOS policy, including interpreted Rust updates.
        Ok("ios" | "tvos" | "watchos") => "ios",
        _ => "macos",
    };
    exact_js_bake::build_beside(
        std::path::Path::new(".."),
        platform,
        &canvas_gallery_data::Capture,
        exact_js_bake::hands_out_work!(canvas_gallery_data::Capture),
        canvas_gallery_data::RUST_SOURCES,
        |javascript, _, base| {
            Box::new(canvas_gallery_data::mixed(
                javascript,
                canvas_gallery_data::Placement::Main,
                base,
            ))
        },
    )
    .expect("bake the canvas gallery");
}
