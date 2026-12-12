fn main() {
    let platform = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        // tvOS and watchOS reuse the manifest's iOS policy, including interpreted Rust updates.
        Ok("ios" | "tvos" | "watchos") => "ios",
        _ => "macos",
    };
    exact_js_bake::build_beside(
        std::path::Path::new(".."),
        platform,
        &fieldnotes_data::Backup::default(),
        exact_js_bake::hands_out_work!(fieldnotes_data::Backup::default()),
        fieldnotes_data::RUST_SOURCES,
        |javascript, _, base| {
            Box::new(fieldnotes_data::mixed(
                javascript,
                fieldnotes_data::Placement::Main,
                base,
            ))
        },
    )
    .expect("bake Fieldnotes");
}
