//! Content-addressed output, per-test, and app-analysis caching for `contract test` (#3705).

use crate::scratch::Scratch;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static CASE_SEQ: AtomicU64 = AtomicU64::new(0);

fn scratch_dir(label: &str) -> Scratch {
    let seq = CASE_SEQ.fetch_add(1, Ordering::Relaxed);
    Scratch::new(format!(
        "exact-test-cache-{label}-{}-{seq}",
        std::process::id()
    ))
}

fn run_contract_test(cwd: &Path, test: &Path, app: Option<&Path>, no_cache: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_contract"));
    cmd.current_dir(cwd).arg("test").arg(test);
    if let Some(app) = app {
        cmd.arg("--app").arg(app);
    }
    if no_cache {
        cmd.env("EXACT_NO_CACHE", "1");
    } else {
        cmd.env_remove("EXACT_NO_CACHE");
    }
    cmd.output().expect("contract test command runs")
}

fn cache_files(cache_dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(cache_dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(prefix))
        })
        .collect();
    found.sort();
    found
}

fn write_basic_app(dir: &Path) {
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.test.cache","name":"CacheTest"}}"#,
    )
    .unwrap();
    std::fs::write(dir.join("helper.contract"), "shape Item\n  count: number\n").unwrap();
    std::fs::write(
        dir.join("app.contract"),
        concat!(
            "use Item from \"./helper.contract\"\n",
            "component App\n",
            "  state a = 1 persist\n",
            "  state b = 2\n",
            "  state item = Item(count=1)\n",
            "  resource feed = loadFeed() as shape Item\n",
            "  view\n",
            "    text `${a}` testId=\"out\"\n",
        ),
    )
    .unwrap();
    std::fs::write(
        dir.join("app.test.contract"),
        concat!(
            "test \"first\"\n",
            "  stored a \"1\"\n",
            "  fail source loadFeed\n",
            "  expect state a == state b\n",
            "  expect state item.count == state a\n",
            "test \"second\"\n",
            "  tap \"out\"\n",
            "  expect state a == state b\n",
        ),
    )
    .unwrap();
}

#[test]
fn identical_rerun_hits_cache_and_matches_uncached_stdout_across_working_directories() {
    let dir = scratch_dir("hit-and-cwd");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");
    let cache_dir = dir.join(".exact/test-cache");

    let uncached = run_contract_test(&dir, &test, Some(&dir), true);
    assert!(
        uncached.status.success(),
        "{}",
        String::from_utf8_lossy(&uncached.stderr)
    );
    assert!(
        !cache_dir.exists(),
        "EXACT_NO_CACHE=1 should not write cache files"
    );

    let cold = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        cold.status.success(),
        "{}",
        String::from_utf8_lossy(&cold.stderr)
    );
    assert_eq!(cold.stdout, uncached.stdout);

    let file_caches = cache_files(&cache_dir, "file-");
    assert_eq!(file_caches.len(), 1);
    assert_eq!(cache_files(&cache_dir, "app-").len(), 1);
    assert_eq!(cache_files(&cache_dir, "plan-").len(), 1);

    // Replace cached output with a sentinel to prove the second run serves from Tier 1.
    let mut entry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file_caches[0]).unwrap()).unwrap();
    let sentinel = r#"{"tests":[{"name":"from-tier1-cache","steps":[]}],"properties":[]}"#;
    entry["output"] = serde_json::Value::String(sentinel.into());
    std::fs::write(&file_caches[0], serde_json::to_vec(&entry).unwrap()).unwrap();

    // Run from a different cwd using relative paths vs absolute paths: must hit the same entry.
    let parent = dir.parent().unwrap();
    let rel_test = Path::new(dir.file_name().unwrap()).join("app.test.contract");
    let rel_app = Path::new(dir.file_name().unwrap());
    let warm = run_contract_test(parent, &rel_test, Some(rel_app), false);
    assert!(warm.status.success());
    assert_eq!(String::from_utf8_lossy(&warm.stdout).trim(), sentinel);

    // EXACT_NO_CACHE=1 bypasses the cached entry.
    let bypassed = run_contract_test(&dir, &test, Some(&dir), true);
    assert!(bypassed.status.success());
    assert_eq!(bypassed.stdout, uncached.stdout);
}

#[test]
fn editing_one_test_reuses_unchanged_test_and_app_cache_while_recompiling_edited_test() {
    let dir = scratch_dir("per-test");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");
    let cache_dir = dir.join(".exact/test-cache");

    let first = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let file_cache = cache_files(&cache_dir, "file-").pop().unwrap();

    // Poison per-test entry for "first" while leaving "second" to be edited.
    let mut entry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file_cache).unwrap()).unwrap();
    let per_test = entry["per_test"].as_object_mut().unwrap();
    assert_eq!(per_test.len(), 2);
    let first_key = per_test
        .iter()
        .find(|(_, v)| v.as_str().unwrap().contains("\"name\":\"first\""))
        .map(|(k, _)| k.clone())
        .unwrap();
    per_test.insert(
        first_key,
        serde_json::Value::String(r#"{"name":"reused-first","steps":[]}"#.into()),
    );
    std::fs::write(&file_cache, serde_json::to_vec(&entry).unwrap()).unwrap();

    // Edit ONLY test "second".
    std::fs::write(
        &test,
        concat!(
            "test \"first\"\n",
            "  stored a \"1\"\n",
            "  fail source loadFeed\n",
            "  expect state a == state b\n",
            "  expect state item.count == state a\n",
            "test \"second-edited\"\n",
            "  tap \"out\"\n",
            "  expect state a == state b\n",
        ),
    )
    .unwrap();

    let edited = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        edited.status.success(),
        "{}",
        String::from_utf8_lossy(&edited.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&edited.stdout).unwrap();
    assert_eq!(parsed["tests"][0]["name"], "reused-first");
    assert_eq!(parsed["tests"][1]["name"], "second-edited");

    // Fresh uncached compilation must match the non-poisoned rerun once cache is cleared.
    std::fs::remove_dir_all(&cache_dir).unwrap();
    let fresh_cached = run_contract_test(&dir, &test, Some(&dir), false);
    let fresh_uncached = run_contract_test(&dir, &test, Some(&dir), true);
    assert!(fresh_cached.status.success() && fresh_uncached.status.success());
    assert_eq!(fresh_cached.stdout, fresh_uncached.stdout);

    // Introducing a test error fails cleanly and does not overwrite the valid file cache.
    std::fs::write(&test, "test \"bad\"\n  fail source missingSource\n").unwrap();
    let failed = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("unknown source `missingSource`"));
}

#[test]
fn editing_app_contract_or_transitive_import_invalidates_cache() {
    let dir = scratch_dir("app-and-import-invalidation");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");

    let ok = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&ok.stdout).unwrap();
    assert_eq!(
        json["tests"][0]["steps"][0]["window"],
        serde_json::Value::Null
    );

    // 1. Editing app.contract (`state a = 1 persist` -> `state a = 1 persist window`) updates resolved output immediately.
    let app_src = std::fs::read_to_string(dir.join("app.contract")).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        app_src.replace("state a = 1 persist", "state a = 1 persist window"),
    )
    .unwrap();
    let updated = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        updated.status.success(),
        "{}",
        String::from_utf8_lossy(&updated.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert_eq!(json["tests"][0]["steps"][0]["window"], true);

    // 2. Editing a transitive imported file (`helper.contract`) invalidates state type checks immediately.
    std::fs::write(dir.join("helper.contract"), "shape Item\n  count: string\n").unwrap();
    let broken_import = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        !broken_import.status.success(),
        "changing imported shape field type must invalidate cache and fail"
    );

    // Restore helper.contract and break state b's type in app.contract.
    std::fs::write(dir.join("helper.contract"), "shape Item\n  count: number\n").unwrap();
    assert!(run_contract_test(&dir, &test, Some(&dir), false)
        .status
        .success());
    let app_src = std::fs::read_to_string(dir.join("app.contract")).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        app_src.replace("state b = 2", "state b = \"two\""),
    )
    .unwrap();
    let type_mismatch = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        !type_mismatch.status.success(),
        "changing state type in app.contract must invalidate cache and fail"
    );
    assert!(String::from_utf8_lossy(&type_mismatch.stderr).contains("cannot compare"));
}

#[test]
fn editing_app_json_app_forma_or_strings_invalidates_cache() {
    let dir = scratch_dir("manifest-forma-strings");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");

    assert!(run_contract_test(&dir, &test, Some(&dir), false)
        .status
        .success());

    // 1. Adding a previously absent `app.forma` (invalid syntax) invalidates immediately.
    std::fs::write(dir.join("app.forma"), "not valid forma syntax {{{{").unwrap();
    let bad_forma = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        !bad_forma.status.success(),
        "creating invalid app.forma must invalidate cache"
    );
    std::fs::remove_file(dir.join("app.forma")).unwrap();
    assert!(run_contract_test(&dir, &test, Some(&dir), false)
        .status
        .success());

    // 2. Adding a previously absent `strings/` table and then adding an invalid sibling invalidates.
    std::fs::create_dir(dir.join("strings")).unwrap();
    std::fs::write(dir.join("strings/en.json"), r#"{"hello":"Hello"}"#).unwrap();
    assert!(run_contract_test(&dir, &test, Some(&dir), false)
        .status
        .success());
    std::fs::write(dir.join("strings/fr.json"), r#"{"extra":"Bonjour"}"#).unwrap();
    let bad_strings = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        !bad_strings.status.success(),
        "adding strings/fr.json with unknown key must invalidate cache"
    );
    std::fs::remove_file(dir.join("strings/fr.json")).unwrap();
    assert!(run_contract_test(&dir, &test, Some(&dir), false)
        .status
        .success());

    // 3. Editing `app.json` (invalid `strings.base`) invalidates immediately.
    std::fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.test.cache","name":"CacheTest"},"strings":{"base":"zz"}}"#,
    )
    .unwrap();
    let bad_manifest = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        !bad_manifest.status.success(),
        "editing app.json strings.base to missing locale must invalidate cache"
    );
}

#[test]
fn corrupt_or_stale_compiler_cache_falls_back_cleanly() {
    let dir = scratch_dir("corrupt-and-compiler");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");
    let cache_dir = dir.join(".exact/test-cache");

    let expected = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(expected.status.success());

    // Mutate compiler identity + sentinel output: must ignore stale compiler entry.
    let file_cache = cache_files(&cache_dir, "file-").pop().unwrap();
    let mut entry: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file_cache).unwrap()).unwrap();
    entry["compiler"] = serde_json::Value::String("v1:old-compiler".into());
    entry["output"] = serde_json::Value::String(r#"{"tests":[],"properties":[]}"#.into());
    std::fs::write(&file_cache, serde_json::to_vec(&entry).unwrap()).unwrap();

    let after_compiler = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(after_compiler.status.success());
    assert_eq!(after_compiler.stdout, expected.stdout);

    // Corrupt every cache artifact on disk: must recover cleanly without error.
    for path in cache_files(&cache_dir, "") {
        std::fs::write(&path, b"{corrupt-not-json-or-plan").unwrap();
    }
    let recovered = run_contract_test(&dir, &test, Some(&dir), false);
    assert!(
        recovered.status.success(),
        "{}",
        String::from_utf8_lossy(&recovered.stderr)
    );
    assert_eq!(recovered.stdout, expected.stdout);
}

#[test]
fn concurrent_runs_succeed_without_races_and_nested_fixtures_share_app_exact_dir() {
    let dir = scratch_dir("concurrent-and-nested");
    write_basic_app(&dir);
    let test = dir.join("app.test.contract");
    let expected = run_contract_test(&dir, &test, Some(&dir), true);
    assert!(expected.status.success());

    // 6 parallel processes hitting the cold cache at the exact same time.
    let children: Vec<_> = (0..6)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_contract"))
                .current_dir(&dir)
                .arg("test")
                .arg(&test)
                .arg("--app")
                .arg(&dir)
                .env_remove("EXACT_NO_CACHE")
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .expect("spawn concurrent contract test")
        })
        .collect();
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, expected.stdout);
    }
    let cache_dir = dir.join(".exact/test-cache");
    assert!(
        cache_files(&cache_dir, ".tmp.").is_empty(),
        "no stray temp files after concurrent runs"
    );

    // Nested fixture beside app.json stores its cache under `<app>/.exact/test-cache/`,
    // never creating `<app>/sub/.exact/`.
    let sub = dir.join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(
        sub.join("fixture.contract"),
        "component App\n  view\n    text \"Sub\" testId=\"sub\"\n",
    )
    .unwrap();
    std::fs::write(
        sub.join("fixture.test.contract"),
        "test \"nested\"\n  tap \"sub\"\n",
    )
    .unwrap();
    let nested = run_contract_test(&sub, &sub.join("fixture.test.contract"), None, false);
    assert!(
        nested.status.success(),
        "{}",
        String::from_utf8_lossy(&nested.stderr)
    );
    assert!(
        !sub.join(".exact").exists(),
        "nested fixture must use ancestor app's .exact/, not create sub/.exact/"
    );
    assert!(cache_files(&cache_dir, "file-").len() >= 2);
}
