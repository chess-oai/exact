//! A call into a Rust data source that holds the UI thread past a
//! TypeScript turn's default budget (100 ms) is journaled while the runner
//! measures, as exact-js journals such a turn, and not while it does not.
use exact_kernel::Kernel;
use exact_plan::Value;
use exact_runner::{
    Answer, Console, DataError, DataSource, Native, Outcome, Report, Reporter, Request, Response,
    Runner, Store,
};

const HELD: &str = "a data turn held the UI thread";

/// Each source but `quick` and `rows` holds the thread past the budget in
/// `answer` once `n` is 1; `rows` holds it in `parse`. Besides that:
/// - `said` journals its own hold, as exact-js hands it over;
/// - `stale` hands over a hold exact-js journaled for another source, `other`;
/// - `away` ends with the page leaving the background;
/// - `tell` makes a report and writes a `console` line.
#[derive(Default)]
struct Slow {
    logs: Vec<String>,
    reports: Vec<Report>,
    native: Option<Native>,
}

fn holds(args: &[Value]) -> bool {
    let holds = args == [Value::Number(1.)];
    if holds {
        std::thread::sleep(std::time::Duration::from_millis(110));
    }
    holds
}

impl DataSource for Slow {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn grants(&self) -> &str {
        "net.fetch https://example.test"
    }

    fn answer(&mut self, _: &mut Store, source: &str, args: &[Value]) -> Result<Answer, DataError> {
        if source == "rows" {
            return Ok(Answer::Later(Request::get("https://example.test/rows")));
        }
        if source == "quick" || !holds(args) {
            return Ok(Answer::Now(Value::str(source)));
        }
        let journaled = |of: &str| format!("console: {HELD} 110 ms (0 ms of its own): `{of}`");
        match source {
            "said" => self.logs.push(journaled("said")),
            "stale" => self.logs.push(journaled("other")),
            "away" => self.native.as_ref().unwrap().set_background(false),
            "tell" => {
                self.reports.push(Report {
                    token: 1,
                    request: Request::get("https://example.test/report"),
                    by: Reporter::None,
                });
                self.logs.push(Console::Log.mark("told"));
            }
            _ => {}
        }
        Ok(Answer::Now(Value::str(source)))
    }

    fn parse(
        &mut self,
        _: &mut Store,
        source: &str,
        args: &[Value],
        _: Outcome,
    ) -> Result<Answer, DataError> {
        holds(args);
        Ok(Answer::Now(Value::str(source)))
    }

    fn take_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    fn take_reports(&mut self) -> Vec<Report> {
        std::mem::take(&mut self.reports)
    }
}

/// `app` booted on [`Slow`], measuring or not.
fn boot(app: &str, measuring: bool) -> Runner<Slow> {
    let plan = contract::compile(app).unwrap();
    let mut r = Runner::boot(
        plan,
        Slow::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.measure(measuring, false);
    r
}

/// The sources the journal says held the thread. `quick` is left out: a
/// machine that keeps this thread off the core 100 ms would name it rightly.
fn held(r: &Runner<Slow>) -> Vec<String> {
    let mut held: Vec<String> = (r.journal())
        .filter_map(|line| Some(line.split_once(HELD)?.1.to_string()))
        .map(|line| line.rsplit_once(' ').unwrap().1.to_string())
        .filter(|source| source != "`quick`")
        .collect();
    held.sort();
    held
}

#[test]
fn a_call_that_holds_the_ui_thread_is_journaled_once_while_measuring() {
    const APP: &str = "component App
  state n = 0
  resource rows = rows(n) as shape string
  resource quick = quick(n) as shape string
  resource said = said(n) as shape string
  resource stale = stale(n) as shape string
  mutation saved as shape string
  action bump
    n = 1
  action save
    send saved = save(1)
  view
    text `${rows} ${quick} ${said} ${stale}`
";
    for measuring in [true, false] {
        let mut r = boot(APP, measuring);
        r.act("save", vec![]).unwrap();
        r.act("bump", vec![]).unwrap();
        let asked = (r.take_requests().into_iter())
            .last()
            .expect("rows(1) asked");
        r.fulfill(
            asked.ticket,
            Outcome::Response(Response {
                status: 200,
                headers: Vec::new(),
                body: Vec::new(),
            }),
        )
        .unwrap();
        assert_eq!(r.resource("rows"), Some(&Value::str("rows")));
        let expected: &[&str] = if measuring {
            &["`other`", "`rows`", "`said`", "`save`", "`stale`"]
        } else {
            &["`other`", "`said`"]
        };
        assert_eq!(held(&r), expected, "measuring: {measuring}");
    }
}

#[test]
fn time_the_page_spent_in_the_background_is_not_a_hold() {
    const APP: &str = "component App
  state n = 0
  resource away = away(n) as shape string
  action bump
    n = 1
  view
    text away
";
    for background in [false, true] {
        let mut r = boot(APP, true);
        let native = r.native_slot();
        native.set_background(background);
        r.data().native = Some(native);
        r.act("bump", vec![]).unwrap();
        let expected: &[&str] = if background { &[] } else { &["`away`"] };
        assert_eq!(held(&r), expected, "background: {background}");
    }
}

#[test]
fn a_hold_is_journaled_after_the_calls_reports_and_lines() {
    const APP: &str = "component App
  mutation told as shape string
  action tell
    send told = tell(1)
  view
    text \"tell\"
";
    let mut r = boot(APP, true);
    r.act("tell", vec![]).unwrap();
    let journal: Vec<&str> = r.journal().collect();
    let at = |what: &str| {
        (journal.iter())
            .position(|line| line.contains(what))
            .unwrap_or_else(|| panic!("{what} in {journal:#?}"))
    };
    let (report, line, hold) = (
        at("https://example.test/report"),
        at("console: told"),
        at(HELD),
    );
    assert!(report < line && line < hold, "{journal:#?}");
}
