//! An outgoing command can open a scheme the app declared. Inline links
//! from rendered content keep the narrower link policy (LLP 1133.024).
use super::*;
use std::sync::mpsc;

/// Whether a URL opened, or why not.
type Opened = Result<(), String>;

type Open = Box<dyn Fn(&str, UrlAnswer)>;

/// The host's URL opener and the answers it still owes.
pub(in crate::presenter) struct UrlOpener {
    open: Open,
    owed: Vec<Owed>,
}

/// An answer still owed, and the `openURL` element that waits for it.
struct Owed {
    element: Option<String>,
    answer: mpsc::Receiver<Opened>,
}

/// The most answers an opener owes at once, an old tree's included: more
/// links than this still waiting means the desktop is not answering. An
/// opener that holds something until it answers, such as a thread, holds
/// at most this many.
const OWED_MAX: usize = 8;

/// Where a host's URL opener says whether the URL opened, once, at once or
/// later from any thread. Dropped unsent, it says the opener ended without
/// an answer.
pub struct UrlAnswer {
    /// Taken by the one answer.
    sender: Option<mpsc::SyncSender<Opened>>,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
}

impl UrlAnswer {
    /// Whether the URL opened, or why not. It wakes the presenter, which
    /// gives it to the `openURL` that asked at its next pump.
    pub fn send(mut self, opened: Opened) {
        self.deliver(opened);
    }

    fn deliver(&mut self, opened: Opened) {
        let Some(sender) = self.sender.take() else {
            return;
        };
        // The receiver goes with the presenter: no `openURL` is left to
        // answer.
        if sender.send(opened).is_ok() {
            (self.wake)();
        }
    }
}

impl Drop for UrlAnswer {
    fn drop(&mut self) {
        self.deliver(Err(UNANSWERED.into()));
    }
}

/// An opener that dropped its [`UrlAnswer`] unsent, as when its thread
/// ended early.
const UNANSWERED: &str = "the opener ended without an answer";

fn external(url: &str) -> bool {
    crate::text::markup::target(url).is_some_and(|t| !t.starts_with('/') && !t.contains('\0'))
}

fn declares(compat: &str, scheme: &str) -> bool {
    let name = scheme.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "javascript"
            | "vbscript"
            | "data"
            | "file"
            | "filesystem"
            | "blob"
            | "about"
            | "view-source"
            | "jar"
            | "intent"
            | "content"
            | "doc"
            | "app"
            | "app-settings"
    ) {
        return false;
    }
    crate::compat_json(compat).ok().is_some_and(|compat| {
        compat
            .pointer("/inputs/capabilities/openUrlSchemes")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|list| list.iter().any(|s| s.as_str() == Some(name.as_str())))
    })
}

/// RFC 3986's `scheme`, lowercased: a letter, then letters, digits, `+`, `-` or `.`.
fn refused_scheme(url: &str) -> Option<String> {
    let (scheme, _) = url.split_once(':')?;
    let mut chars = scheme.chars();
    (chars.next()?.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
    .then(|| scheme.to_ascii_lowercase())
}

impl<D: DataSource> Presenter<D> {
    /// Use the window's default browser, mail app or dialer for external
    /// links. `open` says at once whether the URL opened.
    pub fn set_url_opener(&mut self, open: impl Fn(&str) -> Opened + 'static) {
        self.set_url_opener_later(move |url, answer| answer.send(open(url)));
    }

    /// As [`Self::set_url_opener`], for an opener that learns only later
    /// whether the URL opened, when a launcher it started exits: it sends
    /// that through its [`UrlAnswer`]. While 8 answers are owed, the
    /// presenter refuses a URL without asking the opener. The answers a
    /// replaced opener still owes stay owed, each to its `openURL`.
    pub fn set_url_opener_later(&mut self, open: impl Fn(&str, UrlAnswer) + 'static) {
        let owed = self.url_opener.take().map(|o| o.owed).unwrap_or_default();
        self.url_opener = Some(UrlOpener {
            open: Box::new(open),
            owed,
        });
    }

    pub(in crate::presenter) fn open_url(&mut self, args: &[exact_plan::Value]) {
        let raw = args
            .first()
            .and_then(exact_plan::Value::as_str)
            .unwrap_or_default();
        let url = raw.trim();
        let element = args.get(1).and_then(exact_plan::Value::as_str);
        if external(url) && self.hand_url(url, element) {
            return;
        }
        let settings = raw == "app-settings:";
        let scheme = url.split_once(':').map_or("", |(scheme, _)| scheme);
        let declared = !settings
            && self.has_shell()
            && !scheme.is_empty()
            && !url.contains('\0')
            && declares(&self.compat, scheme);
        if settings && !self.has_shell() {
            self.host
                .log("openURL app-settings: unavailable on this host");
        } else if settings || declared {
            let agent = self.agent || std::env::var("EXACT_AGENT").as_deref() == Ok("1");
            let action = if agent {
                "journaled under the agent"
            } else if settings {
                "opens the app's page in Settings"
            } else {
                "opens the declared scheme"
            };
            self.host.log(format!("openURL {scheme}: {action}"));
            if agent {
                self.answer_open(element, true);
            } else {
                self.queue_open(url, element);
            }
            return;
        } else {
            // The URL's path and query can carry a token, so the journal names only its scheme.
            let named = refused_scheme(url)
                .map_or_else(|| "a URL with no scheme".to_owned(), |s| format!("{s}:"));
            self.host.log(format!("openURL refused: {named} is not an absolute http, https, mailto or tel URL or a declared outgoing scheme"));
        }
        self.answer_open(element, false);
    }

    pub(in crate::presenter) fn leave(&mut self, url: &str) -> bool {
        let url = url.trim();
        external(url) && self.hand_url(url, None)
    }

    fn hand_url(&mut self, url: &str, element: Option<&str>) -> bool {
        let Some(opener) = self.url_opener.as_mut() else {
            if !self.has_shell() {
                return false;
            }
            self.queue_open(url, element);
            return true;
        };
        if opener.owed.len() >= OWED_MAX {
            let refused = format!("refused: {OWED_MAX} links still wait for the desktop's answer");
            self.url_opened(element, Err(refused));
            return true;
        }
        let (sender, answer) = mpsc::sync_channel(1);
        let wake = self.executor.waker();
        let sender = Some(sender);
        (opener.open)(url, UrlAnswer { sender, wake });
        match answer.try_recv() {
            Ok(opened) => self.url_opened(element, opened),
            // Still to come; or forgotten unsent, which the pump reports.
            Err(_) => opener.owed.push(Owed {
                element: element.map(str::to_owned),
                answer,
            }),
        }
        true
    }

    /// The answers the URL opener sent since the last pump, each to the
    /// `openURL` that asked.
    pub(in crate::presenter) fn finish_url_opens(&mut self) {
        let Some(opener) = self.url_opener.as_mut() else {
            return;
        };
        debug_assert!(opener.owed.len() <= OWED_MAX);
        let mut answered = Vec::new();
        opener.owed.retain_mut(|owed| {
            let opened = match owed.answer.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Ok(opened) => opened,
                Err(mpsc::TryRecvError::Disconnected) => Err(UNANSWERED.into()),
            };
            answered.push((owed.element.take(), opened));
            false
        });
        for (element, opened) in answered {
            self.url_opened(element.as_deref(), opened);
        }
    }

    fn url_opened(&mut self, element: Option<&str>, opened: Opened) {
        if let Err(error) = &opened {
            self.host.log(format!("openURL: {error}"));
        }
        self.answer_open(element, opened.is_ok());
    }

    fn queue_open(&mut self, url: &str, element: Option<&str>) {
        let id = self.request(Request::Open(url.into()));
        let scheme = url
            .split_once(':')
            .expect("an absolute URL")
            .0
            .to_ascii_lowercase();
        self.requests.waiting.insert(
            id,
            Waiting::Open {
                element: element.map(str::to_owned),
                scheme,
            },
        );
    }

    /// An open already handed over still opens; its answer is the old
    /// tree's, so it reaches no element, and it holds its place until then.
    pub(in crate::presenter) fn opens_replaced(&mut self) {
        self.requests
            .waiting
            .retain(|_, w| !matches!(w, Waiting::Open { .. }));
        if let Some(opener) = self.url_opener.as_mut() {
            for owed in &mut opener.owed {
                owed.element = None;
            }
        }
    }

    pub(in crate::presenter) fn answer_open(&mut self, element: Option<&str>, opened: bool) {
        let Some(id) = element else {
            return;
        };
        let request = serde_json::json!({ "command": "openURL", "id": id });
        let ruling = exact_runner::commands::request(self.host.runner_mut(), &request.to_string());
        let ruling: serde_json::Value = serde_json::from_str(&ruling).unwrap_or_default();
        self.dirty = true;
        let Some(view) = ruling["view"].as_u64() else {
            return;
        };
        let answer = if opened { "opened" } else { "failed" };
        let now = self.host.now();
        let change = Event::Change(ControlValue::Text(answer.into()));
        if let Some(e) = self.host.dispatch_at(view as ViewId, change, now) {
            eprintln!("exact: {e}");
        }
        if let Some(e) = self.after_commit() {
            eprintln!("exact: {e}");
        }
    }
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod tests;
