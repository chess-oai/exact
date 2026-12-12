use super::*;
use std::cell::RefCell;
use std::rc::Rc;

fn status(p: &Presenter<()>) -> String {
    let status = p.host.runner().slot("status").unwrap();
    status.as_str().unwrap().to_owned()
}

fn journaled(p: &Presenter<()>, text: &str) -> usize {
    p.host
        .runner()
        .journal()
        .filter(|l| l.contains(text))
        .count()
}

/// An app whose `status` gathers each answer `openURL(url, "result")` hears.
fn boot() -> Presenter<()> {
    let source = r#"component App
  state status = ""
  action hear(value: string)
    status = status + value
  view
    input id="result" change=hear
"#;
    let (p, error) = Presenter::boot_with_fixture_fonts(
        &crate::test_plan(source),
        (),
        (300., 500.),
        1.,
        Default::default(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p
}

fn open(p: &mut Presenter<()>) {
    let url = exact_plan::Value::from("https://example.com/a?token=private");
    p.open_url(&[url, exact_plan::Value::from("result")]);
}

type Asked = Rc<RefCell<Vec<(String, UrlAnswer)>>>;

/// An opener that keeps each URL and its answer in `asked`.
fn keeps(asked: &Asked) -> impl Fn(&str, UrlAnswer) + 'static {
    let asked = asked.clone();
    move |url, answer| asked.borrow_mut().push((url.to_owned(), answer))
}

#[test]
fn an_opener_answers_its_open_url_at_the_pump_after_it_sends() {
    let mut p = boot();
    let owed = Asked::default();
    p.set_url_opener_later(keeps(&owed));
    // Answer from another thread, as an opener's own thread does: the
    // presenter must be woken, since the window may be idle.
    let answer = |p: &Presenter<()>, opened: Option<Result<(), String>>| {
        let (url, answer) = owed.borrow_mut().remove(0);
        assert_eq!(url, "https://example.com/a?token=private");
        p.executor.begin_pump();
        assert!(!p.executor.take_wake());
        std::thread::spawn(move || match opened {
            Some(opened) => answer.send(opened),
            None => drop(answer),
        })
        .join()
        .unwrap();
        assert!(p.executor.take_wake(), "an answer that woke nothing");
    };

    open(&mut p);
    assert!(p.pump(0.).is_none());
    assert_eq!(status(&p), "", "an open answered before its opener sent");
    answer(
        &p,
        Some(Err("gio could not open the link (exit status: 2)".into())),
    );
    assert_eq!(status(&p), "", "an answer delivered off the pump");
    assert!(p.pump(0.).is_none());
    assert_eq!(status(&p), "failed");
    assert_eq!(journaled(&p, "openURL: gio could not open the link"), 1);
    open(&mut p);
    answer(&p, Some(Ok(())));
    assert!(p.pump(0.).is_none());
    assert_eq!(status(&p), "failedopened");
    open(&mut p);
    answer(&p, None);
    assert!(p.pump(0.).is_none());
    assert_eq!(status(&p), "failedopenedfailed");
    assert_eq!(journaled(&p, UNANSWERED), 1);

    // The old tree's open holds its place until it answers, and its answer
    // reaches no element.
    open(&mut p);
    p.opens_replaced();
    for _ in 1..OWED_MAX {
        open(&mut p);
    }
    open(&mut p);
    let refused = "refused: 8 links still wait for the desktop's answer";
    assert_eq!(journaled(&p, refused), 1);
    assert_eq!(status(&p), "failedopenedfailedfailed");
    answer(&p, Some(Ok(())));
    assert!(p.pump(0.).is_none());
    assert_eq!(
        status(&p),
        "failedopenedfailedfailed",
        "the old tree's open answered"
    );
    assert_eq!(
        owed.borrow().len(),
        OWED_MAX - 1,
        "an opener asked past its bound"
    );
    owed.borrow_mut().clear();
    assert!(p.pump(0.).is_none());
    assert_eq!(
        status(&p),
        "failedopenedfailedfailed".to_owned() + &"failed".repeat(OWED_MAX - 1)
    );
    assert_eq!(journaled(&p, UNANSWERED), OWED_MAX);
    assert_eq!(
        journaled(&p, "private"),
        0,
        "{:?}",
        p.host.runner().journal().collect::<Vec<_>>()
    );
}

#[test]
fn a_replaced_opener_still_answers_the_opens_it_owes() {
    let mut p = boot();
    let asked = Asked::default();
    p.set_url_opener_later(keeps(&asked));
    open(&mut p);
    p.set_url_opener_later(keeps(&asked));
    open(&mut p);
    let answers: Vec<_> = asked.borrow_mut().drain(..).collect();
    assert_eq!(answers.len(), 2);
    for (_, answer) in answers {
        answer.send(Ok(()));
    }
    assert!(p.pump(0.).is_none());
    assert_eq!(
        status(&p),
        "openedopened",
        "an owed answer the replacement lost"
    );
}

#[test]
fn declares_reads_open_url_schemes_past_raw_value_sentinel_key() {
    let compat = r#"{"inputs":{"keys":{"$serde_json::private::RawValue":{"public":"abc"}},"capabilities":{"openUrlSchemes":["myapp"]}}}"#;
    assert!(serde_json::from_str::<serde_json::Value>(compat).is_err());
    assert!(declares(compat, "myapp"));
    assert!(!declares(compat, "other"));
}
