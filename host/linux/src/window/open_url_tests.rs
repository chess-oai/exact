use super::*;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

/// Long enough that an answer, not the bound, ends each wait on a loaded machine.
const SETTLED: Duration = Duration::from_secs(10);

/// Room for every test's openers at once.
static ROOMY: Waiting = Waiting::new(32);

/// Shell metacharacters a shell would expand or split on.
const URL: &str = "https://example.com/a b?c=1&d=$(touch x);e'f\"g`h`";

/// A fake opener the tests run as `/bin/sh <path>`, so no test executes a
/// file it has just written while another test's fork may hold it open.
fn script(dir: &Path, name: &str, body: &str) -> String {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    path.to_str().unwrap().to_owned()
}

/// What a fake opener wrote beside itself under `suffix`.
fn wrote(script: &str, suffix: &str) -> Option<String> {
    std::fs::read_to_string(format!("{script}.{suffix}")).ok()
}

/// What a recording opener was given, one argument a line after their count.
fn recorded(script: &str) -> Option<String> {
    wrote(script, "argv")
}

/// A fake opener's body that records its arguments beside itself.
const RECORD: &str = "printf '%s\\n' \"$#\" \"$@\" > \"$0.argv\"\n";

/// `/bin/sh` running `args`, answered as `ack` says.
fn sh<'a>(args: &'a [&'a str], ack: Ack) -> Opener<'a> {
    Opener {
        program: "/bin/sh",
        args,
        ack,
    }
}

/// Open `url` with `openers`: the channel its answer arrives on.
fn ask(
    url: &str,
    token: Option<&str>,
    openers: &[Opener],
    waiting: &'static Waiting,
) -> mpsc::Receiver<Result<(), String>> {
    let (answer, answered) = mpsc::channel();
    open_with(url, token, openers, waiting, move |opened| {
        answer.send(opened).unwrap()
    });
    answered
}

fn answer(url: &str, openers: &[Opener]) -> Result<(), String> {
    ask(url, None, openers, &ROOMY)
        .recv_timeout(SETTLED)
        .unwrap()
}

/// A FIFO an opener reads a line from, and the end the test releases it
/// by. Opening a FIFO to read and write waits for no reader (fifo(7)). The
/// opener's read waits for a line, or for this end to close if the test
/// fails first, so no opener outlives its test.
fn gate(dir: &Path) -> (std::fs::File, String) {
    let path = dir.join("gate");
    rustix::fs::mknodat(
        rustix::fs::CWD,
        &path,
        rustix::fs::FileType::Fifo,
        rustix::fs::Mode::RUSR | rustix::fs::Mode::WUSR,
        0,
    )
    .unwrap();
    let release = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    (release, path.to_str().unwrap().to_owned())
}

/// A fake opener that waits at the gate named by its first argument, then
/// leaves `<script>.exited` and ends with `exit`.
fn gated(dir: &Path, name: &str, exit: &str) -> String {
    let body = format!("read -r _ < \"$1\"\n: > \"$0.exited\"\n{exit}\n");
    script(dir, name, &body)
}

#[test]
fn the_first_installed_opener_takes_the_url_as_one_argument_the_token_and_no_other_descriptor() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("gio");
    let missing = missing.to_str().unwrap();
    // A descriptor without close-on-exec, as a launcher's pipe would be.
    let held = dir.path().join("held");
    let _inherited = rustix::io::dup(std::fs::File::create(&held).unwrap()).unwrap();
    // Each descriptor's target, since the shell keeps descriptors of its
    // own whose numbers a leaked one could also have.
    let first = script(
        dir.path(),
        "first",
        &format!(
            "for fd in /proc/$$/fd/*; do readlink \"$fd\"; done > \"$0.fd\"\n\
             printf '%s\\n' \"$XDG_ACTIVATION_TOKEN\" > \"$0.token\"\n{RECORD}"
        ),
    );
    let second = script(dir.path(), "second", RECORD);
    let (first_args, second_args) = ([first.as_str(), "open"], [second.as_str()]);
    let openers = [
        Opener {
            program: missing,
            args: &["open"],
            ack: Ack::Exit,
        },
        sh(&first_args, Ack::Exit),
        sh(&second_args, Ack::Start),
    ];
    let opened = ask(URL, Some("token-1"), &openers, &ROOMY);
    assert_eq!(opened.recv_timeout(SETTLED).unwrap(), Ok(()));
    assert_eq!(recorded(&first), Some(format!("2\nopen\n{URL}\n")));
    assert_eq!(recorded(&second), None, "an opener after the one that ran");
    assert_eq!(wrote(&first, "token").unwrap(), "token-1\n");
    let targets = wrote(&first, "fd").unwrap();
    let listing = format!("{first}.fd");
    assert!(targets.lines().any(|target| target == listing), "{targets}");
    let held = held.to_str().unwrap();
    assert!(
        !targets.lines().any(|target| target == held),
        "the opener inherited {held}: {targets}"
    );
}

#[test]
fn an_opener_that_ran_answers_and_none_starting_is_an_error_before_open_returns() {
    let dir = tempfile::tempdir().unwrap();
    let refusing = script(dir.path(), "refusing", "exit 3\n");
    let after = script(dir.path(), "after", RECORD);
    let args = [[refusing.as_str()], [after.as_str()]];
    let openers = [sh(&args[0], Ack::Exit), sh(&args[1], Ack::Start)];
    assert_eq!(
        answer(URL, &openers),
        Err("/bin/sh could not open the link (exit status: 3)".into())
    );
    assert_eq!(recorded(&after), None, "a URL handed to a second opener");

    // Each opener is tried on the caller's thread, so a window closed right
    // after `openURL` cannot end the app before its opener starts.
    let (gio, xdg_open) = (dir.path().join("gio"), dir.path().join("xdg-open"));
    let (gio, xdg_open) = (gio.to_str().unwrap(), xdg_open.to_str().unwrap());
    let openers = [
        Opener {
            program: gio,
            args: &["open"],
            ack: Ack::Exit,
        },
        Opener {
            program: xdg_open,
            args: &[],
            ack: Ack::Start,
        },
    ];
    assert_eq!(
        ask(URL, None, &openers, &ROOMY).try_recv(),
        Ok(Err(format!(
            "no opener started: {gio} is not installed; {xdg_open} is not installed"
        )))
    );

    let openers = [sh(&args[1], Ack::Exit)];
    for url in ["-x", "--help", "/etc/passwd", " https://example.com/", ""] {
        assert_eq!(
            answer(url, &openers),
            Err("only a URL that begins with its scheme goes to the desktop".into()),
            "{url:?}"
        );
    }
    assert_eq!(
        recorded(&after),
        None,
        "a URL an opener could read as an option"
    );
}

#[test]
fn gio_is_answered_when_it_exits_and_xdg_open_when_it_starts() {
    let dir = tempfile::tempdir().unwrap();
    let (mut release, gate) = gate(dir.path());
    for (name, ack, exit, opened) in [
        (
            "refusing",
            Ack::Exit,
            "exit 2",
            Err("/bin/sh could not open the link (exit status: 2)".into()),
        ),
        ("opening", Ack::Exit, "exit 0", Ok(())),
        // xdg-open's exit status once the browser it ran is closed.
        ("starting", Ack::Start, "exit 3", Ok(())),
    ] {
        let opener = gated(dir.path(), name, exit);
        let exited = format!("{opener}.exited");
        let args = [opener.as_str(), gate.as_str()];
        let (answer, answered) = mpsc::channel();
        open_with(URL, None, &[sh(&args, ack)], &ROOMY, move |result| {
            let exited = Path::new(&exited).exists();
            answer.send((result, exited)).unwrap()
        });
        // The opener cannot exit before the gate opens, so an answer to an
        // opener answered at its exit that saw no `.exited` came too soon.
        if let Ack::Exit = ack {
            release.write_all(b"\n").unwrap();
        }
        let answer = answered.recv_timeout(SETTLED).unwrap();
        assert_eq!(answer, (opened, matches!(ack, Ack::Exit)), "{name}");
        if let Ack::Start = ack {
            release.write_all(b"\n").unwrap();
        }
    }
}

#[test]
fn a_url_past_the_waiting_bound_is_refused_until_a_place_is_given_back() {
    static ONE: Waiting = Waiting::new(1);
    let dir = tempfile::tempdir().unwrap();
    let (mut release, gate) = gate(dir.path());
    let running = gated(dir.path(), "running", "exit 0");
    let args = [running.as_str(), gate.as_str()];
    let first = ask(URL, None, &[sh(&args, Ack::Start)], &ONE);
    assert_eq!(first.recv_timeout(SETTLED).unwrap(), Ok(()));
    let refused = script(dir.path(), "refused", RECORD);
    let refused_args = [refused.as_str()];
    let openers = [sh(&refused_args, Ack::Start)];
    assert_eq!(
        ask(URL, None, &openers, &ONE).try_recv(),
        Ok(Err(
            "refused: the 1 openers this host waits for at once are all running".into()
        ))
    );
    assert_eq!(recorded(&refused), None, "an opener started past the bound");

    // The place comes back once its opener has been reaped; nothing says
    // so, so the count is polled.
    release.write_all(b"\n").unwrap();
    let deadline = Instant::now() + SETTLED;
    while ONE.running.load(Ordering::Acquire) > 0 {
        assert!(Instant::now() < deadline, "a place never given back");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        ask(URL, None, &openers, &ONE).recv_timeout(SETTLED),
        Ok(Ok(()))
    );
}
