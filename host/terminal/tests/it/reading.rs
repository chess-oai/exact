//! What a reader needs from the terminal host (the LLP reader, LLP 1101):
//! `scrollIntoView` by an element's `id`, the page's keys scrolling when
//! nothing is focused, a shortcut that acts without taking the focus, and a
//! data module's continuation run to its answer.

use exact_plan::Value;
use exact_runner::{Answer, DataError, DataSource, Outcome, Request, Response, Store};
use exact_terminal::host::{Host, Key, Mode};
use exact_terminal::vt::Vt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The host work these tests hand out (LLP 1047.001 D12).
struct TestWork;
impl exact_runner::HostWork for TestWork {}

/// Forty numbered lines in a scroller under a one-row header, a status
/// line with two shortcuts, and actions that bring a line into view.
const PAGE: &str = r#"component App
  state pressed = 0
  action toLine(id: string)
    scrollIntoView(id, block="start")
  action centre(id: string)
    scrollIntoView(id, block="center")
  action bump
    pressed = pressed + 1
  action by(rows: number)
    scrollBy("page", 0, rows * 16)
  view
    column width="100%" height="100%"
      text `header ${pressed}`
      scroll id="page" flex=1 min-height=0 testId="page"
        for i in LINES key=i
          text `line ${i}` id=`l${i}`
      row
        button appearance="none" press=toLine("l30") aria-keyshortcuts="j" testId="jump"
          text "j jump"
        button appearance="none" press=centre("l20") aria-keyshortcuts="c" testId="centre"
          text "c centre"
        button appearance="none" press=bump aria-keyshortcuts="b" testId="bump"
          text "b bump"
        button appearance="none" press=by(1) aria-keyshortcuts="d" testId="down"
          text "d"
        button appearance="none" press=by(-3) aria-keyshortcuts="u" testId="up"
          text "u"
"#;

fn boot() -> (Host<()>, Vt) {
    let lines: Vec<String> = (0..40).map(|i| i.to_string()).collect();
    let src = PAGE.replace("LINES", &format!("[{}]", lines.join(", ")));
    let plan = contract::compile(&src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 30, 12).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    (host, vt)
}

/// The first `line N` on the screen.
fn top(vt: &Vt) -> usize {
    vt.text(false)
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("line ")?
                .trim_end_matches(['┃', '│', ' '])
                .parse()
                .ok()
        })
        .expect("a line on the screen")
}

fn keys(host: &mut Host<()>, vt: &mut Vt, keys: &[Key]) {
    host.read_at = host.frames;
    for k in keys {
        host.key(k.clone());
    }
    vt.render(host);
}

#[test]
fn scroll_into_view_brings_an_element_to_the_start_or_the_centre() {
    let (mut host, mut vt) = boot();
    assert_eq!(top(&vt), 0);
    keys(&mut host, &mut vt, &[Key::Char('j')]);
    assert_eq!(top(&vt), 30, "{}", vt.text(false));
    // Ten rows of page: line 20 in the middle has line 15 or 16 at the top.
    keys(&mut host, &mut vt, &[Key::Char('c')]);
    let at = top(&vt);
    assert!((15..=16).contains(&at), "{at}:\n{}", vt.text(false));
}

#[test]
fn with_nothing_focused_the_page_keys_scroll() {
    let (mut host, mut vt) = boot();
    keys(
        &mut host,
        &mut vt,
        &[Key::Named("ArrowDown"), Key::Named("ArrowDown")],
    );
    assert_eq!(top(&vt), 2);
    keys(&mut host, &mut vt, &[Key::Char(' ')]);
    assert_eq!(top(&vt), 11, "a page is the scroller's height less a row");
    keys(&mut host, &mut vt, &[Key::Named("End")]);
    assert_eq!(top(&vt), 30);
    keys(&mut host, &mut vt, &[Key::Named("Home")]);
    assert_eq!(top(&vt), 0);
}

#[test]
fn a_shortcut_acts_without_taking_the_focus() {
    let (mut host, mut vt) = boot();
    keys(&mut host, &mut vt, &[Key::Char('b')]);
    assert!(vt.text(false).contains("header 1"), "{}", vt.text(false));
    // The arrows still scroll the page: nothing took the focus.
    keys(&mut host, &mut vt, &[Key::Named("ArrowDown")]);
    assert_eq!(top(&vt), 1);
}

/// A source whose answer comes from work run off the runner's thread.
#[derive(Default)]
struct Slow {
    done: Arc<AtomicBool>,
}

impl DataSource for Slow {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::record(vec![Value::str("loading")]))
    }

    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(if self.done.load(Ordering::SeqCst) {
            Answer::Now(Value::record(vec![Value::str("read")]))
        } else {
            Answer::Later(Request::continuation::<TestWork>(7))
        })
    }

    fn continuation(&mut self, token: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
        assert_eq!(token, 7);
        let done = self.done.clone();
        Some(Box::new(move || {
            std::thread::sleep(Duration::from_millis(20));
            done.store(true, Ordering::SeqCst);
            Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: Vec::new(),
            })
        }))
    }

    fn parse(
        &mut self,
        store: &mut Store,
        source: &str,
        args: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        self.answer(store, source, args)
    }
}

#[test]
fn a_continuation_runs_and_its_answer_lands() {
    let src = "shape Word\n  text: string\ncomponent App\n  resource word = word(\"x\") as shape Word\n  view\n    text `word ${word.text}`\n";
    let plan = contract::compile(src).expect("compiles");
    let mut host = Host::boot(plan, Slow::default(), Mode::Fullscreen, 30, 4).expect("boots");
    let woken = Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    host.listen(Arc::new(move || flag.store(true, Ordering::SeqCst)));
    let start = Instant::now();
    loop {
        if woken.swap(false, Ordering::SeqCst) {
            host.announced();
        }
        if host.frame().grid.text().contains("word read") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            host.frame().grid.text()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn scroll_by_moves_a_scroller_by_rows() {
    let (mut host, mut vt) = boot();
    keys(
        &mut host,
        &mut vt,
        &[
            Key::Char('d'),
            Key::Char('d'),
            Key::Char('d'),
            Key::Char('d'),
        ],
    );
    assert_eq!(top(&vt), 4, "{}", vt.text(false));
    keys(&mut host, &mut vt, &[Key::Char('u')]);
    assert_eq!(top(&vt), 1);
    // Past the start it stops there.
    keys(&mut host, &mut vt, &[Key::Char('u')]);
    assert_eq!(top(&vt), 0);
}

#[test]
fn n_and_shift_n_are_two_shortcuts() {
    let src = "component App\n  state said = \"\"\n  action say(w: string)\n    said = `${said}${w}`\n  view\n    column\n      text `said ${said}`\n      button appearance=\"none\" press=say(\"n\") aria-keyshortcuts=\"n\"\n        text \"next\"\n      button appearance=\"none\" press=say(\"N\") aria-keyshortcuts=\"Shift+N\"\n        text \"prev\"\n";
    let plan = contract::compile(src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 30, 4).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    host.read_at = host.frames;
    for c in ['n', 'N', 'n'] {
        host.key(Key::Char(c));
    }
    vt.render(&mut host);
    assert!(vt.text(false).contains("said nNn"), "{}", vt.text(false));
}

/// A paragraph with a run that has a handler and one that only links out.
const RUNS: &str = r#"component App
  state n = 0
  action hit
    n = n + 1
  view
    column
      text `n ${n}`
      text
        text "see "
        text "here" press=hit
        text " or "
        text "the web" href="https://example.com/a"
"#;

fn at(vt: &Vt, word: &str) -> (i32, i32) {
    let screen = vt.text(false);
    let (y, line) = screen
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(word))
        .expect(word);
    (line.find(word).unwrap() as i32, y as i32)
}

#[test]
fn a_click_on_an_inline_run_presses_it_or_follows_its_link() {
    let plan = contract::compile(RUNS).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 4).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    let (x, y) = at(&vt, "here");
    host.click(x + 1, y);
    vt.render(&mut host);
    assert!(vt.text(false).contains("n 1"), "{}", vt.text(false));
    // A run that only links goes out of the app.
    let (x, y) = at(&vt, "the web");
    host.click(x + 4, y);
    assert_eq!(host.outbound, vec!["https://example.com/a".to_string()]);
    // Between the runs, nothing.
    host.outbound.clear();
    let (x, y) = at(&vt, " or ");
    host.click(x + 1, y);
    vt.render(&mut host);
    assert!(host.outbound.is_empty() && vt.text(false).contains("n 1"));
}

/// A link run with no `press` of its own takes its click: it is followed and
/// the `press` above its paragraph hears none, where a click beside it
/// presses that box.
#[test]
fn a_click_on_a_link_run_in_a_pressed_box_follows_it_and_presses_nothing() {
    let src = RUNS.replace("    column\n", "    column press=hit\n");
    let plan = contract::compile(&src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 4).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    let (x, y) = at(&vt, "the web");
    host.click(x + 4, y);
    vt.render(&mut host);
    assert_eq!(host.outbound, vec!["https://example.com/a".to_string()]);
    assert!(vt.text(false).contains("n 0"), "{}", vt.text(false));
    let (x, y) = at(&vt, " or ");
    host.click(x + 1, y);
    vt.render(&mut host);
    assert!(vt.text(false).contains("n 1"), "{}", vt.text(false));
}

/// A `display: none` run makes no run: the run after it paints as itself
/// and follows its own link.
#[test]
fn a_hidden_run_lends_the_next_run_nothing() {
    let src = r#"component App
  view
    column
      text
        text "go "
        text "gone " href="https://example.com/hidden" display="none"
        text "out" href="https://example.com/b"
"#;
    let plan = contract::compile(src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 4).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    assert!(vt.text(false).contains("go out"), "{}", vt.text(false));
    let (x, y) = at(&vt, "out");
    host.click(x + 1, y);
    assert_eq!(host.outbound, vec!["https://example.com/b".to_string()]);
}

#[test]
fn a_link_to_a_route_navigates() {
    let src = r##"routes nav
  home "/"
  note "/note/:note"
  notfound

component App
  derive current = top(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${current.id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` position="absolute" inset=0 background-color="#000000"
          text `at ${e.name}`
          text
            text "go to "
            text "note three" href="/note/3"
"##;
    let plan = contract::compile(src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 40, 4).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    assert!(vt.text(false).contains("at home"), "{}", vt.text(false));
    let (x, y) = at(&vt, "note three");
    host.click(x, y);
    vt.render(&mut host);
    assert!(vt.text(false).contains("at note"), "{}", vt.text(false));
    assert!(host.outbound.is_empty());
}

#[test]
fn compile_terminal_applies_the_terminal_profile() {
    let cells = "component App\n  view\n    column width=\"10ch\"\n      text \"ok\"\n";
    contract::compile_terminal(cells).expect("cells are a terminal's lengths");
    let pixels = "component App\n  view\n    column width=80\n      text \"no\"\n";
    let refused = contract::compile_terminal(pixels).expect_err("pixels are refused");
    assert!(refused.message.contains("ch"), "{refused}");
    // The same source compiles for every other surface.
    contract::compile(pixels).expect("a pixel width elsewhere");
}

/// LLP 1016.000 D8 in the terminal: a long poll attached to the module's own
/// work (a continuation) is refused before that work runs, and the source
/// parses the refusal.
#[derive(Default)]
struct PollsOtherWork {
    ran: Arc<AtomicBool>,
}

impl DataSource for PollsOtherWork {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::record(vec![Value::str("asking")]))
    }

    fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
        Ok(Answer::Later(
            Request::continuation::<TestWork>(7).long_poll("since", "seq"),
        ))
    }

    fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
        let ran = self.ran.clone();
        Some(Box::new(move || {
            ran.store(true, Ordering::SeqCst);
            Outcome::Storage(Vec::new())
        }))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        let said = match outcome {
            Outcome::Failed { message, .. } if message.starts_with("exactLongPoll") => "refused",
            _ => "ran",
        };
        Ok(Answer::Now(Value::record(vec![Value::str(said)])))
    }
}

#[test]
fn a_long_poll_on_other_work_is_refused_before_its_work_runs() {
    let src = "shape Word\n  text: string\ncomponent App\n  resource word = word(\"x\") as shape Word\n  view\n    text `word ${word.text}`\n";
    let plan = contract::compile(src).expect("compiles");
    let source = PollsOtherWork::default();
    let ran = source.ran.clone();
    let mut host = Host::boot(plan, source, Mode::Fullscreen, 30, 4).expect("boots");
    let woken = Arc::new(AtomicBool::new(false));
    let flag = woken.clone();
    host.listen(Arc::new(move || flag.store(true, Ordering::SeqCst)));
    let start = Instant::now();
    loop {
        // (asked as it booted, before the loop listened: its refusal waits for the loop's next turn)
        woken.store(false, Ordering::SeqCst);
        host.announced();
        if host.frame().grid.text().contains("word refused") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{}",
            host.frame().grid.text()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!ran.load(Ordering::SeqCst), "its work never ran");
}

/// The screen a terminal makes of the frames, row by row, and the grid's
/// own rows: a cell the terminal does not advance for shifts the first.
fn rows(source: &str, cols: usize) -> (Vec<String>, Vec<String>) {
    let plan = contract::compile_terminal(source).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, cols, 8).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    let lines = |s: String| s.lines().map(str::to_string).collect();
    (lines(vt.text(false)), lines(host.frame().grid.text()))
}

/// A format character (Unicode category Cf) takes no column, in text and
/// in a field, so a row after one is where the terminal draws it.
#[test]
fn a_zero_width_format_character_takes_no_column() {
    for mark in ['\u{feff}', '\u{200e}', '\u{2060}', '\u{202e}'] {
        let (screen, grid) = rows(
            &format!(
                "component App\n  view\n    column width=\"8ch\" border=\"thin solid\"\n      text \"a{mark}b\"\n      input value=\"c{mark}d\" appearance=\"none\"\n"
            ),
            20,
        );
        assert_eq!(screen[1..3], ["│ab      │", "│cd      │"], "{mark:?}");
        assert_eq!(grid[1..3], screen[1..3], "{mark:?}");
    }
}

/// A preserved tab stops every eight columns (`tab-size`'s initial value).
#[test]
fn a_preserved_tab_stops_every_eight_columns() {
    for space in ["pre", "pre-wrap"] {
        let (screen, _) = rows(
            &format!(
                "component App\n  view\n    column\n      text \"a\\tb\\n\\tc\" white-space=\"{space}\"\n"
            ),
            20,
        );
        assert_eq!(screen[..2], ["a       b", "        c"], "{space}");
    }
    // Under `pre-wrap` the tab hangs at the end of a line it does not fit.
    let (screen, _) = rows(
        "component App\n  view\n    column width=\"10ch\"\n      text \"abc\\tdefgh\" white-space=\"pre-wrap\"\n",
        20,
    );
    assert_eq!(screen[..2], ["abc", "defgh"]);
}

#[test]
fn a_box_link_follows_outbound_and_route_hrefs_without_firing_outer_press() {
    let src = r#"routes nav
  home "/"
  note "/note/:id"

component App
  state outer = 0
  state own = 0
  action hitOuter
    outer = outer + 1
  action hitOwn
    own = own + 1
  action goTo(url: string)
    nav = go(nav, url)
  view
    column press=hitOuter navigationKey=`${top(nav).id}` navigationBack="back" navigate=goTo
      text `route ${top(nav).name} outer ${outer} own ${own}`
      link href="https://example.com/box" testId="outbound"
        text "Open docs"
      link href="/note/3" testId="internal"
        text "Note three"
      link href="https://example.com/ignored" press=hitOwn testId="handled"
        text "Own press"
      link href="https://example.com/disabled" disabled=true testId="off"
        text "Disabled link"
"#;
    let plan = contract::compile(src).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 50, 8).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);

    // Click an outbound box link inside a press= container: follows href and skips outer press.
    let (x, y) = at(&vt, "Open docs");
    host.click(x + 2, y);
    vt.render(&mut host);
    assert_eq!(host.outbound, vec!["https://example.com/box".to_string()]);
    assert!(
        vt.text(false).contains("route home outer 0 own 0"),
        "{}",
        vt.text(false)
    );

    // Keyboard activation (Enter on focused box link) follows it too.
    host.outbound.clear();
    keys(&mut host, &mut vt, &[Key::Named("Enter")]);
    assert_eq!(host.outbound, vec!["https://example.com/box".to_string()]);

    // Click an in-app route box link: navigates without adding to outbound.
    host.outbound.clear();
    let (x, y) = at(&vt, "Note three");
    host.click(x + 2, y);
    vt.render(&mut host);
    assert!(host.outbound.is_empty());
    assert!(
        vt.text(false).contains("route note outer 0 own 0"),
        "{}",
        vt.text(false)
    );

    // A box link with its own press handler runs that handler instead of following href.
    let (x, y) = at(&vt, "Own press");
    host.click(x + 2, y);
    vt.render(&mut host);
    assert!(host.outbound.is_empty());
    assert!(
        vt.text(false).contains("route note outer 0 own 1"),
        "{}",
        vt.text(false)
    );

    // A disabled box link does nothing.
    let off = host.by_test_id("off").expect("disabled link node");
    host.press(off);
    vt.render(&mut host);
    assert!(host.outbound.is_empty());
    assert!(
        vt.text(false).contains("route note outer 0 own 1"),
        "{}",
        vt.text(false)
    );
}

/// `blur()` clears the focused terminal control and `blur(id)` clears it only
/// when that node holds focus, dispatching `blur` and preserving command order.
#[test]
fn blur_commands_clear_matching_focus_and_dispatch_blur() {
    let source = r#"component App
  state a = ""
  state b = ""
  state log = ""
  state rebound = false
  action editA(value)
    a = value
  action editB(value)
    b = value
  action onBlurA
    log = log + "A;"
    if rebound
      focus("second")
  action onBlurB
    log = log + "B;"
  action blurAny
    blur()
  action blurFirst
    blur("first")
  action blurSecond
    blur("second")
  action blurMissing
    blur("missing")
  action focusFirst
    focus("first")
  action focusSecond
    focus("second")
  action focusThenBlur
    focus("first")
    blur("first")
  action blurThenFocus
    blur("first")
    focus("second")
  action enableRebound
    rebound = true
  view
    column
      input id="first" testId="first" value=a input=editA blur=onBlurA
      input id="second" testId="second" value=b input=editB blur=onBlurB
      text `a:${a} b:${b} log:${log}`
"#;
    let plan = contract::compile_terminal(source).expect("compiles");
    let mut host = Host::boot(plan, (), Mode::Fullscreen, 60, 8).expect("boots");
    let mut vt = Vt::new(&mut host);
    vt.render(&mut host);
    let first = host.by_test_id("first").expect("first");
    let text = |h: &mut Host<()>| h.frame().grid.text();

    host.focus(Some(first));
    keys(&mut host, &mut vt, &[Key::Char('a')]);
    // Non-matching and unknown ids are silent no-ops.
    host.act("blurSecond");
    host.act("blurMissing");
    keys(&mut host, &mut vt, &[Key::Char('b')]);
    assert!(
        text(&mut host).contains("a:ab b: log:"),
        "{}",
        text(&mut host)
    );

    // Matching `blur(id)` clears focus and dispatches `blur`.
    host.act("blurFirst");
    keys(&mut host, &mut vt, &[Key::Char('c')]);
    assert!(
        text(&mut host).contains("a:ab b: log:A;"),
        "{}",
        text(&mut host)
    );

    // Bare `blur()` clears whichever control holds focus.
    host.act("focusSecond");
    keys(&mut host, &mut vt, &[Key::Char('x')]);
    host.act("blurAny");
    keys(&mut host, &mut vt, &[Key::Char('y')]);
    assert!(
        text(&mut host).contains("a:ab b:x log:A;B;"),
        "{}",
        text(&mut host)
    );

    // Commands run in authored order: focus -> blur leaves unfocused, blur -> focus moves focus.
    host.act("focusThenBlur");
    keys(&mut host, &mut vt, &[Key::Char('z')]);
    assert!(
        text(&mut host).contains("a:ab b:x log:A;B;A;"),
        "{}",
        text(&mut host)
    );
    host.act("focusFirst");
    host.act("blurThenFocus");
    keys(&mut host, &mut vt, &[Key::Char('w')]);
    assert!(
        text(&mut host).contains("a:ab b:xw log:A;B;A;A;"),
        "{}",
        text(&mut host)
    );

    // A `focus()` issued inside `blur`'s handler stands (`focusFirst` blurs `second` first).
    host.act("focusFirst");
    host.act("enableRebound");
    host.act("blurFirst");
    keys(&mut host, &mut vt, &[Key::Char('r')]);
    assert!(
        text(&mut host).contains("a:ab b:xwr log:A;B;A;A;B;A;"),
        "{}",
        text(&mut host)
    );
}
