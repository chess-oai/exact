fn main() {
    exact_js_bake::build_beside(
        std::path::Path::new(".."),
        "linux",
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
    .unwrap_or_else(|error| {
        // What the bake found (tsc's and the compiler's diagnostics), as it is: no panic around it.
        eprintln!("{error}");
        std::process::exit(1);
    });
}
