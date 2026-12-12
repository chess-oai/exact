//! Bounded native I/O: the executor Apple shares (`exact-executor`). A
//! nonblocking socketpair makes completions and admission refusals visible
//! to the Linux display loop.
use crate::wake::Stream as UnixStream;
pub use exact_executor::pump;
use exact_executor::{Core, WorkerBudget};
use exact_runner::{CompletionTiming, Outcome, RequestOut, Work};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::io::{AsRawFd, RawFd};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
/// Each test thread shares a worker budget among its presenters. The
/// dev-dependency enables this for integration tests; production shares one process bound.
const BUDGET: WorkerBudget = if cfg!(any(test, feature = "test-budget")) {
    WorkerBudget::Thread
} else {
    WorkerBudget::Process
};

/// The executor a shell links for its data modules.
pub type Start = fn(&str) -> Executor;

/// Ordered native work plus explicitly independent HTTP, with a poll wake.
pub struct Executor {
    core: Core,
    wake: UnixStream,
    wake_pending: Arc<AtomicBool>,
    note: Option<String>,
}
static DEFAULT_USER_AGENT: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

fn sanitize_ua_token(raw: &str) -> String {
    raw.bytes()
        .filter(|&b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
        .map(char::from)
        .collect()
}

fn platform_ua_label() -> &'static str {
    #[cfg(target_os = "android")]
    {
        "Android"
    }
    #[cfg(target_os = "linux")]
    {
        "Linux"
    }
    #[cfg(target_os = "windows")]
    {
        "Windows"
    }
    #[cfg(target_os = "macos")]
    {
        "macOS"
    }
    #[cfg(not(any(
        target_os = "android",
        target_os = "linux",
        target_os = "windows",
        target_os = "macos"
    )))]
    {
        "Exact"
    }
}

/// Coarse, privacy-preserving default `User-Agent` (`<Name>/<version> (<OS>)`)
/// derived from the binary's `compat.json` (no device model or OS build ID).
pub(crate) fn default_user_agent_from_compat(compat: &str) -> String {
    let receipt = crate::compat_json(compat).unwrap_or_default();
    let display_name = receipt["embedded"]["displayName"]
        .as_str()
        .map(sanitize_ua_token)
        .filter(|s| !s.is_empty());
    let app_tail = receipt["inputs"]["app"]
        .as_str()
        .and_then(|id| id.rsplit('.').next())
        .map(sanitize_ua_token)
        .filter(|s| !s.is_empty());
    let exe_name = Some(sanitize_ua_token(&crate::frames::app_name())).filter(|s| !s.is_empty());
    let name = display_name
        .or(app_tail)
        .or(exe_name)
        .unwrap_or_else(|| "Exact".to_string());
    let version = receipt["embedded"]["version"]
        .as_str()
        .map(sanitize_ua_token)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1".to_string());
    format!("{name}/{version} ({})", platform_ua_label())
}

/// Record the app's default `User-Agent` from `compat.json` before portable
/// transports open requests or WebSockets.
pub(crate) fn configure_user_agent_from_compat(compat: &str) {
    let receipt = crate::compat_json(compat).unwrap_or_default();
    let has_identity = receipt["embedded"]["displayName"]
        .as_str()
        .is_some_and(|s| !s.is_empty())
        || receipt["inputs"]["app"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
        || receipt["embedded"]["version"]
            .as_str()
            .is_some_and(|s| !s.is_empty());
    let mut guard = DEFAULT_USER_AGENT
        .write()
        .unwrap_or_else(|e| e.into_inner());
    if has_identity || guard.is_none() {
        *guard = Some(default_user_agent_from_compat(compat));
    }
}

/// The default `User-Agent` for portable HTTP and WebSocket transports.
pub(crate) fn default_user_agent() -> String {
    DEFAULT_USER_AGENT
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| default_user_agent_from_compat(""))
}

/// The portable host's transports: rustls over ureq and the portable WebSocket,
/// both carrying the app's coarse default `User-Agent`.
fn portable_host() -> ibex2::host::Host {
    let ua = default_user_agent();
    ibex2::host::Host::with_transports(
        Box::new(ibex2::transport::RustlsHttpTransport::new().with_user_agent(ua.clone())),
        Box::new(ibex2::transport::websocket::TcpSocketTransport::new().with_user_agent(ua)),
    )
}

impl Executor {
    /// Start native transport owners from the app's grants.
    pub fn start(grants: &str) -> Self {
        Self::start_notifying(grants, || ())
    }

    /// Observe wake delivery in tests without replacing the host's signal.
    pub(crate) fn start_notifying(
        grants: &str,
        notified: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        // A Mac build takes the platform's transports, but under conformance's network
        // (`EXACT_NET_PROXY`, host/web-js/conformance/net.mjs) speaks as the Linux one
        // does: rustls and portable sockets take the run's proxy and trust from the
        // environment, and NSURLSession takes neither
        let portable =
            cfg!(not(target_vendor = "apple")) || std::env::var_os("EXACT_NET_PROXY").is_some();
        if portable {
            let roots = ibex2::transport::RustlsHttpTransport::new().roots();
            Self::with_host(
                grants,
                notified,
                portable_host,
                Some(format!("trust roots: {roots}")),
            )
        } else {
            Self::with_host(grants, notified, ibex2::host::Host::new, None)
        }
    }

    /// Local I/O and host work for a binary whose data grants admit no network.
    pub fn local(grants: &str) -> Self {
        Self::with_host(grants, || (), ibex2::host::Host::without_network, None)
    }

    fn with_host(
        grants: &str,
        notified: impl Fn() + Send + Sync + 'static,
        host: fn() -> ibex2::host::Host,
        note: Option<String>,
    ) -> Self {
        #[cfg(unix)]
        exact_executor::listen::install(listen_module());
        let (wake, signal) = UnixStream::pair().expect("executor socketpair");
        wake.set_nonblocking(true).expect("nonblocking wake");
        signal.set_nonblocking(true).expect("nonblocking signal");
        let wake_pending = Arc::new(AtomicBool::new(false));
        let signal_pending = Arc::clone(&wake_pending);
        // Grants that do not parse hold nothing: the journal says so once,
        // and every request's refusal names the line (the core's).
        let (bindings, note) = match ibex2::grant::GrantSet::parse(&exact_runner::io_grants(grants))
        {
            Ok(g) => (Some(host().endow(g)), note),
            Err(e) => {
                let why = format!("the app's grants did not parse: {e}; every request is refused");
                (
                    None,
                    Some(note.map_or(why.clone(), |n| format!("{n}; {why}"))),
                )
            }
        };
        // The other owners, scoped grants and streams take the same transports as the first
        let core = Core::start_on(
            bindings,
            grants,
            Box::new(move || {
                // EAGAIN means a wake is already pending. Never block the worker
                // (or retirement) because the presenter hasn't drained a pipe.
                let _ = (&signal).write(&[1]);
                signal_pending.store(true, Ordering::Release);
                notified();
            }),
            std::sync::Arc::new(host),
            BUDGET,
        );
        core.enable_http_cache();
        // Linux starts programs for data code, and so does this host where it
        // runs on a Mac. Windows only installs storage roots (LLP 1173 D4).
        if cfg!(any(target_os = "linux", target_os = "macos", windows)) {
            core.allow_processes();
        }
        adopt_into(&core);
        Self {
            core,
            wake,
            wake_pending,
            note,
        }
    }
    /// Where the app's files are, for a request whose body is one of them
    /// (LLP 1108 D6 R2): set before the first request.
    pub fn set_app_roots(&self, roots: [std::path::PathBuf; 3]) {
        self.core.set_app_roots(roots);
    }
    /// A note for the journal: the transport's trust roots, and grants
    /// that do not parse.
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }
    /// FD readable when the presenter should pump.
    #[cfg(unix)]
    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }
    /// Earlier admitted ordered outcomes have all reached the UI pump.
    pub fn ordered_idle(&self) -> bool {
        self.core.ordered_idle()
    }
    /// Called only after the runner has no retained ordered admission refusals.
    /// Admits the ordered requests held behind them; returns any of those
    /// refused at a limit, for the host to record on their tickets.
    pub fn resume_ordered(&self) -> Vec<(u64, String)> {
        self.core.resume_ordered()
    }
    /// Let go of the work for tickets the runner no longer holds.
    pub fn forget(&self, held: impl Fn(u64) -> bool) {
        self.core.forget(held);
    }
    /// The uploads let go that had begun to go out, for
    /// `Runner::uploads_started` (LLP 1016.000 D10).
    pub fn let_go_started(&self, held: impl Fn(u64) -> bool) -> Vec<u64> {
        self.core.let_go_started(held)
    }
    /// Cancel the requests the app aborted, whatever their method.
    pub fn cancel(&self, tickets: &[u64]) {
        self.core.cancel(tickets);
    }
    /// Settle a re-ask (`Dispatch::Again`) in its ordered place, with no
    /// work (LLP 1041 §8.4, amended 2026-10-09); kept pending while the
    /// window is full. An error is terminal, for the host to record.
    pub fn again(&self, request: &RequestOut) -> Result<(), String> {
        self.core.again(request.ticket, request.class)
    }
    /// Admit work, or return a refusal without an overflow queue.
    pub fn run(&self, request: RequestOut, work: Option<Work>) -> Result<(), String> {
        self.core.run_owned(request, work)
    }
    fn ack_wake(&self) {
        if self.wake_pending.load(Ordering::Acquire) {
            self.wake_pending.swap(false, Ordering::AcqRel);
            let mut bytes = [0; 256];
            while let Ok(n) = (&self.wake).read(&mut bytes) {
                if n == 0 {
                    break;
                }
            }
        }
    }
    /// Acknowledge a coalesced wake, including turns used by refusal settlement.
    pub fn begin_pump(&self) {
        self.ack_wake();
        self.core.begin_pump();
    }
    /// Acknowledge a coalesced wake for one pump turn and defer any trailing
    /// wake for remaining completions until the returned guard drops.
    pub fn pump_scope(&self) -> pump::PumpScope {
        self.ack_wake();
        self.core.pump_scope()
    }
    #[cfg(test)]
    pub(crate) fn take_wake(&self) -> bool {
        (&self.wake).read(&mut [0; 1]).is_ok_and(|n| n > 0)
    }
    /// Take the next ready outcome, rearming the FD if more remain.
    pub fn drain(&self) -> Vec<(u64, Outcome, Option<CompletionTiming>)> {
        self.core.drain()
    }
    /// Wake for a refusal stored on a runner ticket.
    pub fn notify(&self) {
        self.core.notify();
    }
    /// A wake another thread may keep: a native module's announcements.
    pub fn waker(&self) -> std::sync::Arc<dyn Fn() + Send + Sync> {
        self.core.waker()
    }
    /// Send a mutation's or mapper call's socket batch whose commit stood
    /// (LLP 1016.000 D7).
    pub fn socket(&self, batch: &exact_runner::SocketSend) -> exact_runner::SocketPublished {
        self.core.socket(batch)
    }
    /// Close and fail an open socket whose accepted data frames were discarded.
    pub fn fail_socket(&self, ticket: u64, kind: exact_runner::FailureKind, message: String) {
        self.core.fail_socket(ticket, kind, message);
    }
    /// Each open socket's buffered bytes, by its stream ticket, live.
    pub fn socket_reader(&self) -> exact_runner::SocketReader {
        self.core.socket_reader()
    }
    /// Each long poll's backoff wait, by its stream ticket, live (D8).
    pub fn retry_reader(&self) -> exact_runner::RetryReader {
        self.core.retry_reader()
    }
    /// The session's live driver faults for individual long-poll attempts.
    pub fn set_fetch_fault(&self, fault: exact_runner::runner::faults::FetchFault) {
        self.core.set_fetch_fault(fault);
    }
    /// Each listener's address and connections, by its stream ticket, live.
    pub fn listen_reader(&self) -> exact_runner::listen::ListenReader {
        self.core.listen_reader()
    }
    /// The clock its process work keeps under the agent (LLP 1133.007 §7).
    pub fn work_clock(&self) -> Option<std::sync::Arc<dyn exact_runner::WorkClock>> {
        self.core.work_clock()
    }
}

/// The listener this host links (LLP 1133.005 D13: a plain dependency here,
/// as the SVG island rasterizer is).
#[cfg(unix)]
fn listen_module() -> exact_executor::listen::Module {
    use exact_listen::abi::*;
    exact_executor::listen::Module {
        open: exact_listen_open,
        send: exact_listen_send,
        buffered: exact_listen_buffered,
        view: exact_listen_view,
        close: exact_listen_close,
    }
}

#[cfg(target_os = "android")]
mod launch_preloads {
    use super::*;
    use exact_executor::preload::{preload_url, Definition as Preload, Preloads};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    };

    const EXCLUSIONS: &[&str] = &["EXACT_AGENT", "EXACT_PLAN", "EXACT_DEV_PLAN", "EXACT_TESTS"];
    static STARTED: AtomicBool = AtomicBool::new(false);
    static ADOPTED: AtomicBool = AtomicBool::new(false);
    static STAGED: Mutex<Option<Preloads>> = Mutex::new(None);

    pub(crate) fn begin(plan: &'static [u8], compat: &'static str) {
        if plan.is_empty()
            || EXCLUSIONS
                .iter()
                .any(|name| std::env::var_os(name).is_some())
            || STARTED.swap(true, Ordering::AcqRel)
        {
            return;
        }
        configure_user_agent_from_compat(compat);
        let receipt = crate::compat_json(compat).unwrap_or_default();
        let grants = receipt["inputs"]["grantCeiling"]
            .as_str()
            .unwrap_or("")
            .to_owned();
        let owner = Preloads::start(Vec::new(), "", portable_host);
        let control = owner.control();
        control.definitions_pending(true);
        *STAGED.lock().unwrap_or_else(|e| e.into_inner()) = Some(owner);
        let worker_control = control.clone();
        if std::thread::Builder::new()
            .name("exact-launch".into())
            .spawn(move || {
                let (declared, effective_grants) = declared_preloads(plan, &grants);
                for def in &declared {
                    worker_control.defined(&def.name);
                }
                if !declared.is_empty() {
                    worker_control.extend(
                        declared,
                        &effective_grants,
                        std::sync::Arc::new(|_, _| ()),
                    );
                }
                worker_control.launch_pending(None);
                worker_control.definitions_pending(false);
            })
            .is_err()
        {
            control.definitions_pending(false);
        }
    }

    pub(crate) fn drop_staged() {
        STAGED.lock().unwrap_or_else(|e| e.into_inner()).take();
    }

    pub(crate) fn adopt_into(core: &Core) {
        if let Some(set) = STAGED.lock().unwrap_or_else(|e| e.into_inner()).take() {
            if core.adopt_preloads(set).is_ok() {
                ADOPTED.store(true, Ordering::Release);
            }
        }
    }

    pub(crate) fn take_adopted() -> bool {
        ADOPTED.swap(false, Ordering::AcqRel)
    }

    fn declared_preloads(plan_bytes: &[u8], grants: &str) -> (Vec<Preload>, String) {
        let Ok(plan) = exact_plan::Plan::decode(plan_bytes) else {
            return (Vec::new(), String::new());
        };
        if plan.fetches.is_empty() {
            return (Vec::new(), String::new());
        }
        let mut out = Vec::new();
        for resource in &plan.resources {
            if out.len() >= 8 {
                break;
            }
            if resource.owner.is_some()
                || resource.late
                || resource.gate.len != 0
                || resource.each.len != 0
                || resource.args.len != 0
                || (resource.initial.len != 0 && resource.placeholder.is_none())
            {
                continue;
            }
            let name = plan.str(resource.source);
            if out.iter().any(|d: &Preload| d.name == name) {
                continue;
            }
            let Some(row) = plan.fetch_named(name) else {
                continue;
            };
            if plan.str(row.method) != "GET"
                || !plan.str(row.body).is_empty()
                || row.params.len != 0
            {
                continue;
            }
            let url = plan.str(row.url);
            if url.contains('{') || preload_url(url).is_none() {
                continue;
            }
            let mut request = exact_runner::Request::get(url);
            request.grants = Some(format!("net.fetch {}", plan.str(row.origin)));
            let mut valid = true;
            for (h_name, h_val) in plan.fetch_parts(row.headers) {
                if h_val.contains('{') || h_val.contains(['\r', '\n', '\0']) {
                    valid = false;
                    break;
                }
                request.headers.push((h_name.to_owned(), h_val.to_owned()));
            }
            if !valid {
                continue;
            }
            if !request
                .headers
                .iter()
                .any(|(n, _)| n.eq_ignore_ascii_case("accept"))
            {
                request
                    .headers
                    .push(("Accept".into(), "application/json".into()));
            }
            out.push(Preload {
                name: name.to_owned(),
                request,
                deadline_ms: None,
                secrets: Vec::new(),
            });
        }
        if out.is_empty() {
            return (out, String::new());
        }
        let effective = exact_runner::grants::with_declared(grants, &plan);
        (out, effective)
    }
}

/// Begin unconditional root-component static GET preloads before boot on Android.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn begin_launch_preloads(plan: &'static [u8], compat: &'static str) {
    #[cfg(target_os = "android")]
    launch_preloads::begin(plan, compat);
    #[cfg(not(target_os = "android"))]
    let _ = (plan, compat);
}

/// Discard staged launch preloads when an OTA update replaces the baked plan.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn drop_launch_preloads() {
    #[cfg(target_os = "android")]
    launch_preloads::drop_staged();
}

/// Whether the session adopted staged launch preloads.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn take_adopted_launch_preloads() -> bool {
    #[cfg(target_os = "android")]
    {
        launch_preloads::take_adopted()
    }
    #[cfg(not(target_os = "android"))]
    {
        false
    }
}

fn adopt_into(core: &Core) {
    #[cfg(target_os = "android")]
    launch_preloads::adopt_into(core);
    #[cfg(not(target_os = "android"))]
    let _ = core;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_user_agent_sanitizes_display_name_and_version() {
        let compat = r#"{"embedded":{"displayName":"Weather Light","version":"2.3.4"},"inputs":{"app":"com.exact.weather"}}"#;
        assert_eq!(
            default_user_agent_from_compat(compat),
            format!("WeatherLight/2.3.4 ({})", platform_ua_label())
        );
    }

    #[test]
    fn default_user_agent_falls_back_to_bundle_id_tail_when_name_has_no_ascii_tokens() {
        let compat = r#"{"embedded":{"displayName":"天気","version":""},"inputs":{"app":"com.example.tenki"}}"#;
        assert_eq!(
            default_user_agent_from_compat(compat),
            format!("tenki/1 ({})", platform_ua_label())
        );
    }

    #[test]
    fn default_user_agent_strips_crlf_and_non_token_characters() {
        let compat =
            r#"{"embedded":{"displayName":"Bad/App\r\nX-Inject: 1","version":"1.0\r\n(evil)"}}"#;
        let ua = default_user_agent_from_compat(compat);
        assert!(!ua.contains('\r') && !ua.contains('\n'), "{ua}");
        assert_eq!(
            ua,
            format!("BadAppX-Inject1/1.0evil ({})", platform_ua_label())
        );
    }
}
