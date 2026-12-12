use exact_kernel::Kernel;
use exact_plan::MAX_SITE_DEPTH;
use exact_runner::{Runner, OWNER_STACK_BYTES};

fn deep_if_chain_source(branches: usize) -> String {
    assert!(branches >= 1);
    let mut source =
        format!("component Repro\n  state screen = {branches}\n  view\n    main testId=\"root\"\n");
    for i in 1..=branches {
        let head = if i == 1 { "if" } else { "else if" };
        source.push_str(&format!(
            "      {head} screen == {i}\n        text \"Screen {i}\" testId=\"screen-{i}\"\n"
        ));
    }
    source
}

fn deep_column_source(levels: usize) -> String {
    assert!(levels >= 2);
    let mut source = String::from("component Repro\n  view\n");
    for level in 0..(levels - 1) {
        source.push_str(&" ".repeat(4 + level * 2));
        source.push_str("column\n");
    }
    source.push_str(&" ".repeat(4 + (levels - 1) * 2));
    source.push_str("text \"leaf\" testId=\"leaf\"\n");
    source
}

fn boot_deep_source(source: String, expected_test_id: String, expected_text: String) {
    let plan = std::thread::Builder::new()
        .name("compile-deep-view".into())
        .stack_size(OWNER_STACK_BYTES)
        .spawn(move || contract::compile(&source).unwrap())
        .unwrap()
        .join()
        .unwrap();
    std::thread::Builder::new()
        .name("boot-deep-view".into())
        .stack_size(OWNER_STACK_BYTES)
        .spawn(move || {
            let runner = Runner::boot(
                plan,
                crate::boxed(()),
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let ids = runner.kernel().find_by_test_id(&expected_test_id);
            assert_eq!(ids.len(), 1, "expected node {expected_test_id} to mount");
            let node = runner.kernel().node_by_key(ids[0]).unwrap();
            assert_eq!(node.read_runs().concat(), expected_text);
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Verifies that plans nested up to `MAX_SITE_DEPTH` (256) via a 254-branch
/// `if` / `else if` chain under `main` (256 sites with its leaf `text`), and up
/// to `exact_kernel::MAX_DEPTH` (128) nested elements, boot cleanly on a thread
/// requesting `OWNER_STACK_BYTES` (8 MiB), while one site deeper than
/// `MAX_SITE_DEPTH` is refused at compile time with depth and limit.
#[test]
fn max_site_depth_plans_boot_on_owner_stack() {
    let max_branches = MAX_SITE_DEPTH - 2;
    boot_deep_source(
        deep_if_chain_source(30),
        "screen-30".into(),
        "Screen 30".into(),
    );
    boot_deep_source(
        deep_if_chain_source(max_branches),
        format!("screen-{max_branches}"),
        format!("Screen {max_branches}"),
    );
    boot_deep_source(
        deep_column_source(exact_kernel::MAX_DEPTH as usize),
        "leaf".into(),
        "leaf".into(),
    );

    let too_deep = deep_if_chain_source(max_branches + 1);
    let err = contract::compile(&too_deep).unwrap_err();
    assert_eq!(err.id, "syntax-view-depth", "{err}");
    assert!(
        err.message.contains(&format!(
            "{} sites deep, over the limit of {MAX_SITE_DEPTH}",
            MAX_SITE_DEPTH + 1
        )),
        "{err}"
    );
}
