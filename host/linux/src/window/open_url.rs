//! `openURL` and a followed link leave the app through the desktop's handler
//! for the URL's scheme, as a GTK app's `gtk_show_uri` does: GIO's `gio
//! open`, which goes through the OpenURI portal inside a Flatpak, else
//! xdg-utils' `xdg-open` where GLib's tools are not installed.
//!
//! The presenter hands over only an absolute `http`, `https`, `mailto` or
//! `tel` URL. It reaches the opener as one argument, never through a shell.
//! Neither opener takes `--` as the end of its options (`gio open` opens it
//! as a file when an argument starting with `-` follows; `xdg-open` refuses
//! it), so a URL that does not begin with its scheme, which an opener could
//! read as an option, is refused here.
//!
//! The opener starts before [`open`] returns, so an action that closes the
//! window after `openURL` still opens the URL. The answer is the opener's
//! own acknowledgement ([`Ack`]). A thread of its own waits for each opener
//! to exit, so the window never does.
//!
//! On Wayland the opener has the window's activation token in
//! `XDG_ACTIVATION_TOKEN`, and a handler it starts inherits it. `gio open`
//! has no launch context, so a handler GIO activates over D-Bus instead
//! (`DBusActivatable=true`, such as GNOME Web) gets no `activation-token`
//! in its platform data, and the compositor may show it without raising it.

use exact_painted::presenter::UrlAnswer;
use std::io::ErrorKind;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

/// When an opener has handed the URL on, and so when it is answered.
#[derive(Clone, Copy, Debug)]
enum Ack {
    /// When it exits, by its exit status. `gio open` exits once the handler
    /// has started (at the reply for an app it starts over D-Bus, and at
    /// the person's choice in the portal's chooser), or with an error when
    /// nothing could take the URL.
    Exit,
    /// When it starts. Outside a desktop environment it knows, `xdg-open`
    /// runs the handler in the foreground until it is closed, and when the
    /// handler exits unsuccessfully it tries the next browser it knows, so
    /// its exit status says how the handler ended, not whether it opened.
    /// SDL's `SDL_OpenURL` answers at the same point. Its exit is reaped,
    /// and an unsuccessful one is logged.
    Start,
}

/// A program the URL can go to: its name, the arguments before the URL,
/// and when it is answered.
struct Opener<'a> {
    program: &'a str,
    args: &'a [&'a str],
    ack: Ack,
}

/// The openers in the order they are tried. When one does not start (it is
/// not installed), the next is tried; the first that runs gives the answer,
/// so no URL goes to two.
const OPENERS: [Opener<'static>; 2] = [
    Opener {
        program: "gio",
        args: &["open"],
        ack: Ack::Exit,
    },
    Opener {
        program: "xdg-open",
        args: &[],
        ack: Ack::Start,
    },
];

/// The threads that wait for openers to exit. The presenter owes at most 8
/// answers, which bounds those for openers answered at their exit; one
/// answered at its start may run on, as long as the browser it started
/// does, so the threads have a bound of their own. Past it a URL is
/// refused rather than handed on.
static WAITING: Waiting = Waiting::new(32);

/// A count of the threads that wait for openers, and its bound.
struct Waiting {
    running: AtomicUsize,
    max: usize,
}

impl Waiting {
    const fn new(max: usize) -> Self {
        Self {
            running: AtomicUsize::new(0),
            max,
        }
    }

    fn take(&'static self) -> Option<Place> {
        self.running
            .try_update(Ordering::AcqRel, Ordering::Acquire, |running| {
                (running < self.max).then_some(running + 1)
            })
            .ok()?;
        Some(Place(self))
    }
}

/// One waiting thread's place, given back as the thread ends.
struct Place(&'static Waiting);

impl Drop for Place {
    fn drop(&mut self) {
        let before = self.0.running.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(before > 0 && before <= self.0.max, "{before} places");
    }
}

/// Open `url` with the desktop's handler for its scheme; `answer` hears
/// whether it did. `token` is the window's activation token for the app
/// the handler shows (`xdg_activation_v1`), which the opener and the
/// handler it starts read from `XDG_ACTIVATION_TOKEN`.
pub(super) fn open(url: &str, token: Option<&str>, answer: UrlAnswer) {
    open_with(url, token, &OPENERS, &WAITING, move |opened| {
        answer.send(opened)
    });
}

/// The opener that started, its name, and its answer if its exit gives it.
type Job<A> = (Child, String, Option<A>);

fn open_with<A>(
    url: &str,
    token: Option<&str>,
    openers: &[Opener],
    waiting: &'static Waiting,
    answer: A,
) where
    A: FnOnce(Result<(), String>) + Send + 'static,
{
    if !url.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return answer(Err(
            "only a URL that begins with its scheme goes to the desktop".into(),
        ));
    }
    let Some(place) = waiting.take() else {
        let max = waiting.max;
        return answer(Err(format!(
            "refused: the {max} openers this host waits for at once are all running"
        )));
    };
    // The thread starts first, so an opener never starts with no thread to
    // wait for it; its job follows, and a thread that cannot start leaves
    // the answer here to say why.
    let (job, jobs) = mpsc::sync_channel::<Job<A>>(1);
    let thread = std::thread::Builder::new()
        .name("exact-open-url".into())
        .spawn(move || {
            let _place = place;
            let Ok((mut opener, program, answer)) = jobs.recv() else {
                return;
            };
            let exit = opener.wait();
            match answer {
                Some(answer) => answer(verdict(&program, exit)),
                None => match exit {
                    Ok(status) if status.success() => {}
                    Ok(status) => eprintln!(
                        "exact: openURL: {program}, answered as opened when it started, ended with {status}"
                    ),
                    Err(error) => eprintln!("exact: openURL: {program}: {error}"),
                },
            }
        });
    if let Err(error) = thread {
        return answer(Err(format!("no thread to wait for the opener on: {error}")));
    }
    let mut unstarted = Vec::with_capacity(openers.len());
    for opener in openers {
        let program = opener.program;
        match command(program, opener.args, url, token).spawn() {
            Ok(child) => {
                let answer = match opener.ack {
                    Ack::Exit => Some(answer),
                    Ack::Start => {
                        answer(Ok(()));
                        None
                    }
                };
                job.send((child, program.to_owned(), answer))
                    .expect("the opener's thread waits for its job");
                return;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
                unstarted.push(format!("{program} is not installed"));
            }
            Err(error) => unstarted.push(format!("{program} did not start: {error}")),
        }
    }
    answer(Err(format!("no opener started: {}", unstarted.join("; "))));
}

/// The opener and the handler it starts read nothing and write nowhere the
/// app can see. gio's own error messages repeat the whole URL, and a URL can
/// carry a token; the errors this host logs name only the opener and its
/// exit status.
fn command(program: &str, args: &[&str], url: &str, token: Option<&str>) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(token) = token {
        command.env("XDG_ACTIVATION_TOKEN", token);
    }
    crate::drag_copy::inherit_stdio_only(&mut command);
    command
}

fn verdict(program: &str, exit: std::io::Result<std::process::ExitStatus>) -> Result<(), String> {
    match exit {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{program} could not open the link ({status})")),
        Err(error) => Err(format!("{program}: {error}")),
    }
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod tests;
