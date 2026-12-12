fn main() {
    exact_js_bake::build_beside(
        std::path::Path::new(".."),
        "web",
        &update_lab_data::Probe,
        exact_js_bake::hands_out_work!(update_lab_data::Probe),
        update_lab_data::RUST_SOURCES,
        |javascript, _, base| {
            Box::new(update_lab_data::compose_probe(
                javascript,
                update_lab_data::Placement::Main,
                base,
            ))
        },
    )
    .expect("bake Update Lab");
}
