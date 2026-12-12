//! TypeScript data-module runtime level and static feature detection for the compatibility id.

/// The data-module runtime a TypeScript bundle may rely on in the binary's
/// own prelude (`js/src/prelude.js`, compiled into the host): moved when the
/// prelude learns something a bundle cannot do without and an older prelude
/// would silently ignore. 1: `fetch`'s `exactBodyFrom` (LLP 1108 D6 R2),
/// which an older prelude would send as an empty body. 2: `fetch`'s
/// `redirect`, which an older prelude would ignore and follow. 3: `fetch`'s
/// `exactLongPoll` (LLP 1016.000 D8), which an older prelude would ignore and
/// open as an event stream. 4: `fetch`'s `exactBodyTo` (LLP 1108 D6 R2),
/// which an older prelude would ignore, reading the body into memory and
/// writing no file. 5: an aborted `fetch`'s request cancelled on the wire and
/// its answer resumed at the abort (docs/reference.md), which an older
/// prelude would leave running, its reply (a 429 included) dropped; and,
/// sharing it (no binary had shipped 5), an aborted kept write's rejection in
/// a module turn (LLP 1146 D2), which an older prelude would run in the
/// aborting turn, where a refused commit drops its continuation's writes; and,
/// sharing it as well, `fetch`'s `exactUploadProgress` (LLP 1016.000 D10),
/// which an older prelude would ignore, giving the mapper no progress and the
/// reply as a byte stream's messages. 6: `storage.fs`'s `lstat`, `readlink`,
/// `access`, `chmod`, `symlink`, `digest` and `flock`, and `stat`'s `mode`
/// and `isSymbolicLink` (LLP 1133.007 D6a), which an older prelude lacks: a
/// call throws a plain `TypeError` rather than `NotSupportedError`, and the
/// fields read `undefined`. The operations work on `app:/` paths under an
/// existing `fs` grant, so the grant ceiling does not keep them from an
/// older binary. A module that reads only `stat().mode` names nothing below
/// and is not detected. 7: Fetch's `Response`: data code's own (its
/// constructor, `Response.json`, `Response.redirect`), a reply's `clone()`,
/// `statusText` and `bodyUsed`, and a body read once, which an older prelude
/// would make with no status and no body, refuse, or answer `undefined`.
/// 8: `Response` consumes a `ReadableStream` body and `fetch` refuses one,
/// where older preludes stringify the stream.
/// 9: `fetch`'s `exactIdleTimeout` (LLP 1016.000 D11), which an older
/// prelude would ignore, leaving a quiet socket open.
/// 10: `storage.sqlite`'s `transaction(commands, { foreignKeys: "check" })`,
/// whose options an older prelude drops, running a migration's rebuild with
/// enforcement on: the drop deletes a cascading child's rows and the batch
/// commits. The options can come from data (a migration read from JSON) and
/// the method through an alias, so no text in the bundle shows the call: a
/// module whose grants admit `sqlite.open` needs 10 ([`typescript_runtime_of`]).
/// 11: Fetch's `cache` (LLP 1162 D4), which an older prelude ignores.
/// 12: `exactProtocols`, which an older prelude would ignore (LLP 1016.000).
/// 13: `exactPreload` and `exactPrefetch`, which an older prelude ignores
/// (LLP 1162.000 D1, D5).
/// 14: the settings a launch may give (LLP 1153.002), which the bundle's
/// launch module asks the prelude for (`__exact_launch_settings`) before any
/// other module runs: an older prelude has none, and gives the module the
/// build's value whatever the launch set.
/// 15: `exactIdleTimeout` on an event stream or a byte stream (LLP 1016.000
/// D11), which a prelude of 9 to 14 refuses, failing the stream. A bundle
/// names the option alike on a socket, so every use needs 15.
/// 16: per-source turn budgets. Older native hosts give every source 100 ms.
/// 17: browser automation uses document realms. An older binary ignores the
/// target and could run the call in an unnamed frame.
/// 18: browser automation passes functions for channel arguments and delivers their messages.
/// 19: LLP 1195.000 Stage 1 — minimal frozen `process` shim, virtualized
/// `Date`/`performance.now()`/`Math.random()`, WHATWG `Blob`/`File`/`FormData`/`Request`,
/// and `crypto.subtle` HMAC, AES-GCM, PBKDF2, HKDF, RSASSA-PKCS1-v1_5 verify, and Ed25519.
/// 20: `fetch`'s `exactStreamOpen` (LLP 1016.000 D12), which an older prelude would ignore,
/// delivering no `open` head event when an HTTP stream opens.
/// 21: `acknowledgeShare(id)` (LLP 1133.024 D3), which an older prelude does not expose.
/// 22: `exactProcess()` (LLP 1133.000 §2, #2380), which an older prelude does not expose.
/// 23: `TextDecoderStream`, `TextEncoderStream`, `Symbol.dispose`, and `Symbol.asyncDispose` (#2759).
/// 24: `Headers.prototype.getSetCookie()` and native `fetch` `Set-Cookie` response headers (LLP 1195.000 D5, #2721).
/// 25: `StreamSocket.notifyWhenLow(threshold)` one-shot buffer-low notification (LLP 1016.000 D7, #3003).
/// 26: `storage.fs.readRange(path, position, length, options?)` stateless bounded range read (#3640).
/// 27: `fetch`'s `keepalive` validation and `Request.keepalive` parity (LLP 1016 D4, LLP 1162, #3606).
/// 28: the effective credentials mode is preserved by Request and native fetch.
pub(crate) const TYPESCRIPT_RUNTIME: u32 = 28;

/// What each runtime past the first added that a bundle names to use (see
/// [`TYPESCRIPT_RUNTIME`]): a `fetch` option an older prelude would ignore,
/// or, for 5's abort changes, what makes an abort signal. `mode` and
/// `access` are left out of 6's: they would match far more than D6a. 7's are
/// the `Response` itself and what it newly has, however a bundle reaches them
/// (`globalThis.Response`, a `clone` taken apart and called through `.call`).
/// `Response` now needs 8, as do constructors whose readable side can become
/// a request body. `structuredClone` names none of them. 10 is read from the
/// grants, not the bundle.
const RUNTIME_OPTIONS: [(u32, &str); 48] = [
    (28, "credentials"),
    (27, "keepalive"),
    (26, "readRange"),
    (25, "notifyWhenLow"),
    (24, "getSetCookie"),
    (23, "TextDecoderStream"),
    (23, "TextEncoderStream"),
    (23, "Symbol.dispose"),
    (23, "Symbol.asyncDispose"),
    (22, "exactProcess"),
    (21, "acknowledgeShare"),
    (20, "exactStreamOpen"),
    (19, "FormData"),
    (19, "RSASSA-PKCS1-v1_5"),
    (19, "AES-GCM"),
    (19, "PBKDF2"),
    (19, "HKDF"),
    (19, "Ed25519"),
    (19, "HMAC"),
    (16, "turnBudgetsJson"),
    (15, "exactIdleTimeout"),
    (14, "__exact_launch_settings"),
    (13, "exactPrefetch"),
    (13, "exactPreload"),
    (12, "exactProtocols"),
    (11, "cache"),
    (8, "Response"),
    (8, "ReadableStream"),
    (8, "TransformStream"),
    (8, "CompressionStream"),
    (8, "DecompressionStream"),
    (7, "clone"),
    (7, "statusText"),
    (7, "bodyUsed"),
    (6, "isSymbolicLink"),
    (6, "symlink"),
    (6, "readlink"),
    (6, "lstat"),
    (6, "chmod"),
    (6, "digest"),
    (6, "flock"),
    (5, "exactUploadProgress"),
    (5, "AbortController"),
    (5, "AbortSignal"),
    (4, "exactBodyTo"),
    (3, "exactLongPoll"),
    (2, "redirect"),
    (1, "exactBodyFrom"),
];

/// The names in a TypeScript bundle that can leave an answer pending past its
/// turn, for the executor to resume (LLP 1047.001 D12): the prelude's timers,
/// `setTimeout` and `AbortSignal.timeout` (`js/src/time.js`), and
/// `scheduler.yield()`. A native slot's `native.later()` is the bake's to
/// report (it knows the slot); every other wait is on a grant's work (fetch,
/// storage, secrets, listeners), which the grant links.
const HOST_WORK_NAMES: [&str; 3] = ["setTimeout", "AbortSignal", "scheduler"];

/// Whether a TypeScript `bundle` can hand the executor work no grant names: it
/// names one of [`HOST_WORK_NAMES`] anywhere. A name in a string or a comment
/// counts too: such a module links I/O it may not need. A name the module
/// builds at run time (`globalThis["set" + "Timeout"]`) is not seen; the host
/// refuses that work by name.
pub fn typescript_host_work(bundle: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bundle);
    HOST_WORK_NAMES.iter().any(|name| text.contains(name))
}

/// The lowest runtime a TypeScript `bundle` needs: the newest whose option
/// it names anywhere (a property name survives bundling), else none. A push
/// records it, so a module that uses nothing newer still goes to a binary
/// whose prelude is older (LLP 1016.000 D10). A name in a string or a
/// comment counts too: such a module asks for more than it needs, never less.
/// A module whose `grants` admit `sqlite.open` needs 10: only such a module
/// can open a database (the host refuses any other), and none of its code
/// can show whether a transaction's options will ask to check foreign keys.
/// A line's capability is its first word, as `exact-grants` parses it.
pub fn typescript_runtime_of(bundle: &[u8], grants: &str) -> u32 {
    let text = String::from_utf8_lossy(bundle);
    let named = RUNTIME_OPTIONS
        .iter()
        .find(|(_, option)| text.contains(option))
        .map_or(0, |(runtime, _)| *runtime);
    grants.lines().fold(named, |runtime, line| {
        match line.split_whitespace().next() {
            Some("browser.automation") => runtime.max(18),
            Some("sqlite.open") => runtime.max(10),
            _ => runtime,
        }
    })
}
