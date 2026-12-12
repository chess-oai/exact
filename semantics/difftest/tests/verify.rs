//! `difftest verify` prints one search, whatever `DIFFTEST_JOBS` is.

use std::process::{Command, Stdio};

mod unanswered;

/// A program with a persisted state (stored variants), two properties its
/// walks find false (findings to shrink) and an action that refuses.
const APP: &str = r#"component App
  state n = 0 persist
  state angle = 0
  state zero = 0
  derive wave = sin(angle) + cos(sin(n))
  action add
    n = n + 1
  action turn
    angle = angle + 1
  action refuse
    zero = 1 / zero
  view
    column
      text `${wave}` testId="wave"
      button "Add" testId="add" press=add
      button "Turn" testId="turn" press=turn
      button "Refuse" testId="refuse" press=refuse
"#;

const TESTS: &str = r#"test "adds"
  tap "add"
  tap "turn"
  expect state n == 1

test "refuses"
  tap "refuse"
  tap "add"

always "at most three"
  expect state n <= 3

always "the angle is small"
  expect state angle <= 5
"#;

/// `output` without what two runs of one search differ in: each time in
/// seconds, and the process id in the names of the files a run keeps.
fn stable(output: &str, pid: u32) -> String {
    let seconds = |word: &str| {
        let number = word.trim_end_matches([';', ',']).strip_suffix('s');
        number.is_some_and(|n| n.contains('.') && n.parse::<f64>().is_ok())
    };
    output
        .replace(&format!("/failures/{pid}-"), "/failures/<pid>-")
        .lines()
        .map(|line| {
            let words: Vec<&str> = line
                .split(' ')
                .map(|word| if seconds(word) { "<s>" } else { word })
                .collect();
            words.join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The search and its SDK receipt stay the same across thread counts and working directories.
#[test]
fn verify_prints_the_same_search_on_one_thread_and_on_four() {
    let dir = TempDir::new("jobs");
    std::fs::write(dir.join("app.contract"), APP).unwrap();
    std::fs::write(dir.join("app.test.contract"), TESTS).unwrap();
    let run = |jobs: &str, cwd: &std::path::Path| {
        let child = Command::new(env!("CARGO_BIN_EXE_difftest"))
            .current_dir(cwd)
            .arg("verify")
            .arg(dir.join("app.contract"))
            .args(["--runner-only", "--walks", "4", "--steps", "24"])
            .args(["--walk-seed", "2641"])
            .env("DIFFTEST_JOBS", jobs)
            // Its kept files go under the directory this test removes.
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code(),
            stable(&String::from_utf8_lossy(&out.stdout), pid),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let one = run("1", &TempDir::new("cwd"));
    let four = run("4", std::path::Path::new("."));
    // The search ran: its walks, their stored variants, and findings.
    assert!(one.1.contains(" 14 search scripts; "), "{one:?}");
    assert!(!one.1.contains("; 0 findings; "), "{}", one.1);
    assert_eq!(one, four);
}

/// Issue #3019: `verify` checks `expect text` on field values and row child
/// text using the same live-tree text rule as `bun exact.mjs test` when the
/// test supplies `answer source`.
#[test]
fn verify_expect_text_handles_field_values_and_row_children_with_answer_source() {
    let app = r#"shape Item
  id: string
  name: string

component App
  state draft = ""
  resource items = loadItems() as shape Item[] else empty()
  action edit(v: string)
    draft = v
  view
    column
      input value=draft input=edit testId="draft"
      for item in items key=item.id
        row testId=`row-${item.id}`
          text item.name
"#;
    let pass_tests = r#"test "field value and row child text"
  answer source loadItems with [{"id":"1","name":"Milk"}]
  type "draft" "oat"
  expect text "draft" == "oat"
  expect text "row-1" == "Milk"
"#;
    let dir = std::env::temp_dir().join(format!("difftest-verify-3019-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.contract"), app).unwrap();
    std::fs::write(dir.join("app.test.contract"), pass_tests).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_difftest"))
            .arg("verify")
            .arg(dir.join("app.contract"))
            .args(["--runner-only", "--walks", "0"])
            .env("CARGO_TARGET_DIR", dir.join("target"))
            .output()
            .unwrap()
    };
    let ok_out = run();
    let stdout = String::from_utf8_lossy(&ok_out.stdout);
    let stderr = String::from_utf8_lossy(&ok_out.stderr);
    assert!(
        ok_out.status.success(),
        "stdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(!stdout.contains("FAIL "), "stdout:\n{stdout}");

    let fail_tests = r#"test "wrong row text fails"
  answer source loadItems with [{"id":"1","name":"Milk"}]
  expect text "row-1" == "Bread"
"#;
    std::fs::write(dir.join("app.test.contract"), fail_tests).unwrap();
    let bad_out = run();
    let bad_stdout = String::from_utf8_lossy(&bad_out.stdout);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!bad_out.status.success(), "expected FAIL:\n{bad_stdout}");
    assert!(
        bad_stdout.contains("FAIL ") && bad_stdout.contains("(got \"Milk\")"),
        "stdout:\n{bad_stdout}"
    );
}

/// Issue #3658: `verify` reads a list's `length` in a state path as the
/// test drivers do (`scripts/agent-test-state.mjs`): a right count holds and
/// a wrong one fails.
#[test]
fn verify_expect_state_reads_a_list_length() {
    let app = r#"component App
  state items: string[] = []
  action add
    items = items.concat(["x"])
  view
    column
      button "Add" press=add testId="add"
      text `${items.length}` testId="count"
"#;
    let tests = r#"test "a press adds one item"
  expect state items.length == 0
  tap "add"
  expect text "count" == "1"
  expect state items.length == 1

test "a wrong count fails"
  tap "add"
  expect state items.length == 2
"#;
    let dir = TempDir::new("3658");
    std::fs::write(dir.join("app.contract"), app).unwrap();
    std::fs::write(dir.join("app.test.contract"), tests).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_difftest"))
        .arg("verify")
        .arg(dir.join("app.contract"))
        .args(["--runner-only", "--walks", "0"])
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let fails: Vec<&str> = stdout.lines().filter(|l| l.starts_with("FAIL ")).collect();
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert_eq!(fails.len(), 1, "{stdout}");
    assert!(
        fails[0].contains(": a wrong count fails: ")
            && fails[0].contains("State(\"items.length\", Equal, [\"n4000000000000000\"])"),
        "{stdout}"
    );
}

/// Removes its directory when dropped so a failing test leaves nothing behind.
struct TempDir(std::path::PathBuf);
impl TempDir {
    fn new(tag: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("difftest-verify-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Issue #3074 (I1): verify fails on the runner's list sizing refusal with the
/// runner's sentence and the list's `file:line:col`, both with `--runner-only`
/// and with Lean, and never reports `DIVERGE`. Skipped tests still boot.
#[test]
fn verify_fails_on_list_sizing_refusal_without_diverging() {
    verify_list_sizing_refusal(&TempDir::new("3074-i1-runner"), true);
}

#[test]
#[ignore = "async lane: needs the Lean toolchain"]
fn verify_reports_list_refusals_with_lean() {
    contract_difftest::leanrun::build().unwrap();
    verify_list_sizing_refusal(&TempDir::new("3074-i1-lean"), false);
    verify_first_poison_reason(&TempDir::new("3074-i4-lean"), false);
    verify_generated_list_programs(true);
    corpus_preserves_expectation_failure_before_list_refusal();
}

fn corpus_preserves_expectation_failure_before_list_refusal() {
    let dir = TempDir::new("3074-corpus");
    let app = r#"component App
  state open = false
  state zero = 0
  action show
    open = true
  view
    column
      button "Show" testId="show" press=show
      if open
        list virtualized=true estimated-item-height=zero height=200
          for x in [1, 2, 3] key=x
            text `${x}`

test "false before refusal"
  expect state open == true
  tap "show"
"#;
    std::fs::write(dir.join("app.contract"), app).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_difftest"))
        .arg("corpus")
        .arg(dir.join("app.contract"))
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{stdout}");
    assert!(
        stdout.contains("EXPECT ")
            && stdout.contains("UNSUPPORTED ")
            && stdout.contains("1 failed expectations, 1 outside the semantics"),
        "{stdout}"
    );
}

fn verify_list_sizing_refusal(dir: &TempDir, runner_only: bool) {
    let app = r#"shape Row
  id: string

shape Window
  rowEstimate: number
  rows: Row[]

component App
  resource window = readWindow() as shape Window
  view
    list virtualized=true estimated-item-height=window.rowEstimate height=200 testId="rows"
      for r in window.rows key=r.id
        text r.id
"#;
    let tests = r#"test "zero estimate"
  answer source readWindow with {"rowEstimate": 0, "rows": [{"id": "a"}]}
"#;
    std::fs::write(dir.join("app.contract"), app).unwrap();
    std::fs::write(dir.join("app.test.contract"), tests).unwrap();

    let stdout = verify_refusal(dir, runner_only);
    assert!(
        stdout.lines().any(|line| {
            line.starts_with("FAIL ")
                && line.contains("at boot")
                && line.contains("estimated item height must be positive and finite")
        }) && stdout.lines().any(|line| {
            line.starts_with("  the list is ") && line.ends_with("app.contract:11:5")
        }),
        "{stdout}"
    );
    if !runner_only {
        return;
    }

    // Skipped tests (first step undeliverable) still boot when they supply
    // leading answers (Astra r2.1) or ask the oracle nothing (Astra r3.1).
    let skipped_with_answer = r#"test "skipped zero estimate"
  answer source readWindow with {"rowEstimate": 0, "rows": [{"id": "a"}]}
  reload
"#;
    std::fs::write(dir.join("app.test.contract"), skipped_with_answer).unwrap();
    let stdout = verify_refusal(dir, true);
    assert!(
        stdout.contains("SKIP ")
            && stdout.contains("FAIL ")
            && stdout.contains("estimated item height must be positive and finite")
            && stdout.contains("app.contract:11:5")
            && stdout.lines().any(|line| {
                line.starts_with("REFUSED ") && line.ends_with(": skipped zero estimate (list):")
            }),
        "Astra r2.1:\n{stdout}"
    );

    let state_only_app = r#"component App
  state zero = 0
  view
    list virtualized=true estimated-item-height=zero height=200 testId="rows"
      for x in range(3) key=x
        text `${x}`
"#;
    let skipped_state_only = r#"test "skipped state zero"
  reload
"#;
    let dir2 = TempDir::new("3074-i1-r31");
    std::fs::write(dir2.join("app.contract"), state_only_app).unwrap();
    std::fs::write(dir2.join("app.test.contract"), skipped_state_only).unwrap();
    let stdout = verify_refusal(&dir2, true);
    assert!(
        stdout.contains("SKIP ")
            && stdout.contains("FAIL ")
            && stdout.contains("estimated item height must be positive and finite")
            && stdout.contains("app.contract:4:5"),
        "Astra r3.1:\n{stdout}"
    );
}

fn verify_refusal(dir: &TempDir, runner_only: bool) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_difftest"));
    command
        .arg("verify")
        .arg(dir.join("app.contract"))
        .args(["--walks", "0"])
        .env("CARGO_TARGET_DIR", dir.join("target"));
    if runner_only {
        command.arg("--runner-only");
    }
    let out = command.output().unwrap();
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert_eq!(
        out.status.code(),
        Some(1),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!stdout.contains("DIVERGE"), "{stdout}");
    if !runner_only {
        assert!(stdout.contains("  semantics: agreed on"), "{stdout}");
        assert!(
            stdout.lines().any(|line| line.starts_with("OUTSIDE ")),
            "{stdout}"
        );
    }
    stdout
}

#[test]
fn verify_treats_an_unreached_answer_as_oracle_data() {
    let dir = TempDir::new("3074-unreached-answer");
    let app = r#"shape Config
  estimate: number

component App
  state n = 0
  resource config = readConfig() as shape Config
  action go
    n = n + 1
  view
    column
      button "Go" press=go testId="go"
      list virtualized=true estimated-item-height=(config.estimate > 0 ? 1e308 : 1.1e308) height=200
        for x in [1, 2, 3] key=x
          text `${x}`
"#;
    let tests = r#"test "oracle at boot"
  tap "go"
  answer source readConfig with {"estimate": 40}
"#;
    std::fs::write(dir.join("app.contract"), app).unwrap();
    std::fs::write(dir.join("app.test.contract"), tests).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_difftest"))
        .arg("verify")
        .arg(dir.join("app.contract"))
        .args(["--runner-only", "--walks", "0"])
        .env("CARGO_TARGET_DIR", dir.join("target"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        stdout.contains("REFUSED ")
            && stdout.contains("collection height exceeds finite geometry")
            && !stdout.contains("FAIL "),
        "{stdout}"
    );
}

#[test]
fn verify_reports_poison_from_a_due_transport_answer() {
    let dir = TempDir::new("3074-transport");
    let app = r#"shape Transport
  state: string
  reason: string
component App
  resource transport = exactTransport() as shape Transport
  state playing = true
  state estimate = 0
  action start
    playing = true
  sequence pulse when playing
    play([], bpm=60)
  view
    column
      button "Go" press=start testId="go"
      if transport.state == "playing"
        list virtualized=true estimated-item-height=estimate height=100
          for x in [0,1] key=x
            text `${x}`

test "due on tap"
  tap "go"
"#;
    std::fs::write(dir.join("app.contract"), app).unwrap();

    let stdout = verify_refusal(&dir, true);
    assert!(
        stdout.lines().any(|line| line.starts_with("FAIL ")
            && line.contains("tap \"go\"")
            && line.contains("estimated item height must be positive and finite"))
            && stdout.lines().any(|line| {
                line.starts_with("  the list is ") && line.ends_with("app.contract:16:9")
            }),
        "{stdout}"
    );
}

/// Issue #3074 (I4 / Astra r1.2): when a `due` task poisons before a tap, the
/// tap's own aggregate outcome says `Poisoned`, and `FAIL` must report the
/// task's originating reason and list site, never the `Poisoned` echo.
#[test]
fn verify_reports_first_poison_reason_not_poisoned_echo() {
    verify_first_poison_reason(&TempDir::new("3074-i4-runner"), true);
}

fn verify_first_poison_reason(dir: &TempDir, runner_only: bool) {
    let app = r#"component App
  state armed = true
  state open = false
  state est = 0
  state zero = 0
  action refuseFirst
    zero = 1 / zero
  action openBad
    open = true
  action go
    armed = armed
  task first when armed key=armed
    change(refuseFirst)
  task delayed when armed key=armed
    change(openBad)
  view
    column
      button "Go" press=go testId="go"
      if open
        list virtualized=true estimated-item-height=est height=200 testId="rows"
          for x in [1, 2] key=x
            text `${x}`
"#;
    let tests = r#"test "due task poisons before tap"
  tap "go"

always "closed before the refusal"
  expect state open == false

never refuses "refuseFirst"
"#;
    std::fs::write(dir.join("app.contract"), app).unwrap();
    std::fs::write(dir.join("app.test.contract"), tests).unwrap();

    let stdout = verify_refusal(dir, runner_only);
    let fail_line = stdout
        .lines()
        .find(|l| l.starts_with("FAIL "))
        .unwrap_or_else(|| panic!("expected FAIL line:\n{stdout}"));
    assert!(
        fail_line.contains("estimated item height must be positive and finite")
            && !fail_line.ends_with(": Poisoned"),
        "FAIL reported echo instead of task reason:\n{stdout}"
    );
    assert!(
        stdout.contains("ran task openBad poisoned") && stdout.contains("app.contract:20:9"),
        "expected task commit line and list site:\n{stdout}"
    );
    assert!(
        stdout.contains("PROPERTY \"refuseFirst\" is false")
            && !stdout.contains("PROPERTY \"closed before the refusal\" is false"),
        "{stdout}"
    );
}

/// Issue #3074 (I2): across generated list programs (estimates in {0, -1,
/// 1e308, trap, 40}; placed at boot, in an arm, in an eager row, or in
/// a virtualized row past the bootstrap), no list refusal diverges against
/// Lean, and the authored test's `verify` verdict is `FAIL` if and only if the
/// runner's observation holds a refused boot or a poisoned line.
/// Seed: 0x3074_0001; Count: 48.
#[test]
fn verify_generated_list_programs_fail_iff_runner_poisons() {
    verify_generated_list_programs(false);
}

fn verify_generated_list_programs(lean: bool) {
    use contract_difftest::{check, rng::Rng, script, Verdict};

    const SEED: u64 = 0x3074_0001;
    const COUNT: usize = 48;
    const ESTIMATES: [&str; 5] = ["0", "-1", "1e308", "trap", "40"];
    const PLACEMENTS: [&str; 4] = ["boot", "arm", "eager row", "unmounted row"];
    const PAIRS: usize = ESTIMATES.len() * PLACEMENTS.len();

    let mut rng = Rng::new(SEED);
    let mut programs = Vec::with_capacity(COUNT);
    for i in 0..COUNT {
        let (estimate, placement) = if i < PAIRS {
            (
                ESTIMATES[i % ESTIMATES.len()],
                PLACEMENTS[i / ESTIMATES.len()],
            )
        } else {
            (*rng.pick(&ESTIMATES), *rng.pick(&PLACEMENTS))
        };
        let use_source = rng.chance(1, 2);
        let trigger = i < PAIRS || rng.chance(3, 4);
        let rows = if estimate == "1e308" || rng.chance(1, 2) {
            "[1, 2, 3]"
        } else {
            "[1, 2]"
        };
        let (shape, decls, expr, answer) = if estimate == "trap" {
            (
                "",
                "  state neg = -1\n".into(),
                "range(neg).length",
                String::new(),
            )
        } else if use_source {
            (
                "shape Cfg\n  est: number\n\n",
                "  resource cfg = readCfg() as shape Cfg\n".into(),
                "cfg.est",
                format!("  answer source readCfg with {{\"est\": {estimate}}}\n"),
            )
        } else {
            (
                "",
                format!("  state est = {estimate}\n"),
                "est",
                String::new(),
            )
        };
        let (action, tap, view) = match placement {
            "boot" => (
                "",
                "",
                format!(
                    r#"    list virtualized=true estimated-item-height={expr} height=200 testId="rows"
      for x in {rows} key=x
        text `${{x}}`
"#
                ),
            ),
            "arm" => (
                "  state open = false\n  action show\n    open = true\n",
                "show",
                format!(
                    r#"    column
      button "Show" press=show testId="show"
      if open
        list virtualized=true estimated-item-height={expr} height=200 testId="rows"
          for x in {rows} key=x
            text `${{x}}`
"#
                ),
            ),
            "eager row" => (
                "",
                "",
                format!(
                    r#"    column
      for row in [0, 1] key=row
        list virtualized=true estimated-item-height=(row == 0 ? 40 : {expr}) height=120
          for x in {rows} key=x
            text `${{x}}`
"#
                ),
            ),
            "unmounted row" => (
                "  action seek\n    scrollIntoView(\"outer\", 1, block=\"start\")\n",
                "seek",
                format!(
                    r#"    column
      button "Seek" press=seek testId="seek"
      list virtualized=true initial-item-count=1 estimated-item-height=100 height=200 id="outer" testId="outer"
        for row in [0, 1] key=row
          list virtualized=true display="flex" width=200 height=80 overflow-x="scroll" overflow-y="hidden" estimated-item-width=(row == 0 ? 40 : {expr})
            for x in {rows} key=x
              view width=40 height=40 flex-shrink=0
"#
                ),
            ),
            _ => unreachable!(),
        };
        let app = format!("{shape}component App\n{decls}{action}  view\n{view}");
        let mut test = format!("test \"case {i}\"\n{answer}");
        if trigger && !tap.is_empty() {
            test.push_str(&format!("  tap \"{tap}\"\n"));
        }
        let mut scripted =
            script::scripted(&format!("list-i2-{i}"), &format!("{app}\n{test}"), None).unwrap();
        assert_eq!(scripted.len(), 1);
        programs.push((app, test, scripted.pop().unwrap().case));
    }

    if lean {
        let cases = programs.into_iter().map(|(_, _, case)| case).collect();
        let outcomes = check(cases, COUNT, "list-i2").unwrap();
        assert_eq!(outcomes.len(), COUNT);
        assert!(outcomes.iter().any(|o| matches!(o.verdict, Verdict::Agree)));
        assert!(outcomes
            .iter()
            .any(|o| matches!(o.verdict, Verdict::Unsupported(_))));
        for outcome in outcomes {
            assert!(
                matches!(outcome.verdict, Verdict::Agree | Verdict::Unsupported(_)),
                "{} unexpected verdict: {:?}\n{}",
                outcome.case.name,
                outcome.verdict,
                outcome.case.source
            );
        }
        return;
    }

    let has_refused_boot_or_poison = |rust: &[String]| -> bool {
        let mut in_boot = false;
        for line in rust {
            if line == "== boot" {
                in_boot = true;
            } else if line.starts_with("== ") {
                in_boot = false;
            } else if (in_boot && line == "outcome refused")
                || line == "outcome poisoned"
                || (line.starts_with("ran ") && line.ends_with(" poisoned"))
            {
                return true;
            }
        }
        false
    };

    let runner_failed: Vec<_> = programs
        .iter()
        .map(|(_, _, case)| {
            let plan = contract_difftest::compile(case).unwrap();
            let oracle = contract_difftest::oracle::Oracle::for_case(&plan, case);
            let (rust, _) = contract_difftest::observe::run(plan, oracle, &case.events);
            has_refused_boot_or_poison(&rust)
        })
        .collect();
    assert!(runner_failed.contains(&true) && runner_failed.contains(&false));

    let root = TempDir::new("3074-i2");
    let mut failures = Vec::new();
    for (i, ((app, test, _), expected_fail)) in programs.iter().zip(runner_failed).enumerate() {
        let dir = root.join(format!("c{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.contract"), app).unwrap();
        std::fs::write(dir.join("app.test.contract"), test).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_difftest"))
            .arg("verify")
            .arg(dir.join("app.contract"))
            .args(["--runner-only", "--walks", "0"])
            .env("CARGO_TARGET_DIR", root.join("target"))
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let exit = i32::from(expected_fail);
        if out.status.code() != Some(exit)
            || stdout.lines().any(|line| line.starts_with("FAIL ")) != expected_fail
            || (expected_fail && !stdout.contains("the list is "))
        {
            failures.push(format!(
                "case {i}: expected exit {exit}\n{app}\n{test}\n{stdout}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[cfg(unix)]
#[path = "../../../contract/cli/tests/it/nonblocking_output.rs"]
mod nonblocking_output;

/// Issue #3584: `difftest verify` under an inherited nonblocking stdout pipe
/// makes stdout and stderr blocking and delivers a > 64 KiB burst of `SKIP`
/// lines without panicking with `EAGAIN` (exit 101).
#[cfg(unix)]
#[test]
fn verify_delivers_all_skip_lines_on_a_nonblocking_stdout_pipe() {
    use std::fmt::Write as _;

    let dir = TempDir::new("3584-nonblocking");
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    text \"hi\"\n",
    )
    .unwrap();
    let mut tests = String::new();
    for i in 0..400 {
        let _ = writeln!(tests, "test \"case {i}\"\n  screenshot \"out-{i}.png\"\n");
    }
    std::fs::write(dir.join("app.test.contract"), tests).unwrap();

    nonblocking_output::assert_nonblocking_matches_blocking_with(
        || {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_difftest"));
            cmd.arg("verify")
                .arg(dir.join("app.contract"))
                .args(["--runner-only", "--walks", "0"])
                .env("CARGO_TARGET_DIR", dir.join("target"));
            cmd
        },
        nonblocking_output::Stream::Stdout,
        |bytes| stable(&String::from_utf8_lossy(bytes), 0).into_bytes(),
    );
}
