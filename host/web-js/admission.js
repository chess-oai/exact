import { rt } from './rt-link.js';
import { bundledAsset, admittingGrant, admitsFetchHop, isSelfGrant, sameOriginRequest, selfWithoutPage, admitsNetwork, admitsSecret, coversPath, createGrantSet, grantError, grantWords, hasGrant, knownFolderPath, rawGrantText, scopedGrantSet, unionGrantSets, timeoutRefusal, keepaliveRefusal } from '../web/grant-admission.js';
import { answeredFetch, captureSyncRequest, countFault, countHoldTimeout, delayFixture, faultMessage, matchFault, matchHold, nextFetchSeq, parkFetch, recordFetch } from '../web/faults.js';
import { redirectFor, reachRefusal, UNATTRIBUTED } from '../web/address-space.js';
import { loadOnce } from '../web/load-once.js';

export { socketProtocols, admitsNetwork, admitsSecret, coversPath, createGrantSet, grantError, grantWords, hasGrant, rawGrantText, trimGrant, sameGrantDeclaration, scopedGrantSet, unionGrantSets } from '../web/grant-admission.js';
// A driver's fixtures and faults answer only where the agent may drive the page: a release has none, and its bundle
// drops their code (agent-gate.mjs writes this false).
const AGENT_ADMITTED = true;

// Captured while the entry graph loads. App source injection never replaces
// the page global, so separately loaded host modules retain browser authority.
const browserFetch = globalThis.fetch?.bind(globalThis);

export class FetchError extends Error {
  constructor(kind, message) { super(String(message)); this.name = 'FetchError'; this.kind = String(kind); }
}

const refusal = capability => `outside the app's grants (${capability})`;
// Keep the authored asset spelling for the host's bundled-file exception. Other inputs take
// their URL at the call, before a stream, mutation or file read can wait for a different base.
export function fetchTarget(input, init) {
  if (input instanceof Request) return input;
  if (bundledAsset(input) && init?.exactStream === undefined && !init?.exactPrefetch && init?.exactBodyFrom === undefined &&
      hostAsset(input, init ?? {}) && (!globalThis.__exactRender || globalThis.document?.URL)) return input;
  try { return fetchURL(String(input)); }
  catch (error) { throw new FetchError(error.kind ?? 'Network', error.message); }
}
const fetchURL = value => globalThis.__exactRender ? new Request(value).url
  : new URL(value, globalThis.document?.baseURI ?? globalThis.location?.href).href;
const noHeaders = headers => headers == null || [...new Headers(headers)].length === 0;
const hostAsset = (input, init) => bundledAsset(input) && String(init.method ?? 'GET').toUpperCase() === 'GET'
  && init.body == null && noHeaders(init.headers);

// `exactTimeout` (ms): the whole exchange ends by then, as on native, and the
// fetch rejects with a FetchError of kind "Timeout".
function deadlineOf(init) {
  const ms = init.exactTimeout;
  if (ms === undefined) return null;
  if (!Number.isInteger(ms) || ms < 1 || ms > 3600000) throw new TypeError('exactTimeout must be an integer number of milliseconds from 1 to 3600000');
  return { ms };
}

// `exactIndependentHttp.maxResponseBytes`: the largest body the fetch takes,
// checked with Hermes's words (js/src/fetch.js); without it, the ordered
// lane's 64 MiB, as on native. Browsers have no lanes, so only the bound applies.
function ceilingOf(init) {
  const independent = init.exactIndependentHttp;
  if (independent === undefined) return 64 * 1024 * 1024;
  const n = independent?.maxResponseBytes;
  if (!Number.isInteger(n) || n <= 0 || n > 67108864) throw new TypeError('exactIndependentHttp.maxResponseBytes must be an integer from 1 to 67108864');
  return n;
}

const utf8 = new TextEncoder();
// A string has at least as many UTF-8 bytes as UTF-16 code units, so past 64 Ki units its length settles the limit.
const utf8Bytes = s => s.length > 65536 ? s.length : utf8.encode(s).byteLength;
// The platform's own accessors, taken as this module loads: a body's own `size` or `toString` changes neither what
// Fetch sends nor what is measured here. A server render has no Blob, File or FormData (render.mjs).
const { Blob: PageBlob, File: PageFile, FormData: PageFormData, URLSearchParams: PageSearchParams } = globalThis;
const accessor = (T, name) => T && Object.getOwnPropertyDescriptor(T.prototype, name)?.get;
const TypedArray = Object.getPrototypeOf(Uint8Array);
const bufferBytes = accessor(ArrayBuffer, 'byteLength'), viewBytes = accessor(TypedArray, 'byteLength'), viewBuffer = accessor(TypedArray, 'buffer'),
  dataViewBytes = accessor(DataView, 'byteLength'), dataViewBuffer = accessor(DataView, 'buffer'), resizable = accessor(ArrayBuffer, 'resizable'),
  growable = accessor(globalThis.SharedArrayBuffer, 'growable'), blobSize = accessor(PageBlob, 'size'), blobType = accessor(PageBlob, 'type'),
  fileName = accessor(PageFile, 'name'), searchText = PageSearchParams.prototype.toString, formEntries = PageFormData?.prototype.entries,
  streamLocked = accessor(ReadableStream, 'locked');
// What the platform's `read` answers for `value` when `value` has its internal slot, whatever its realm; else
// undefined. No look-alike object passes.
const slotted = (read, value) => { if (!read) return undefined; try { return read.call(value); } catch { return undefined; } };

// HTML's multipart/form-data encoding algorithm of `form`, as the Blob sent in its place, since the size of the
// browser's own encoding is not known before it goes. Line breaks in names and string values become CRLF; CR, LF and
// `"` in a name or filename are percent-escaped. The boundary is random, as a browser's is, and lowercase, as
// `Blob.type` keeps it.
function multipartBlob(form) {
  const boundary = `----exactformboundary${Array.from(crypto.getRandomValues(new Uint8Array(8)), b => b.toString(16).padStart(2, '0')).join('')}`;
  const crlf = s => s.replace(/\r\n|\r|\n/g, '\r\n'), escaped = s => s.replace(/\r/g, '%0D').replace(/\n/g, '%0A').replace(/"/g, '%22');
  const parts = [];
  for (const [name, value] of formEntries.call(form)) {
    const head = `--${boundary}\r\nContent-Disposition: form-data; name="${escaped(crlf(name))}"`;
    if (typeof value === 'string') parts.push(`${head}\r\n\r\n${crlf(value)}\r\n`);
    else parts.push(`${head}; filename="${escaped(fileName.call(value))}"\r\nContent-Type: ${blobType.call(value) || 'application/octet-stream'}\r\n\r\n`, value, '\r\n');
  }
  parts.push(`--${boundary}--\r\n`);
  return new PageBlob(parts, { type: `multipart/form-data; boundary=${boundary}` });
}

/** What Fetch's "extract a body" sends for `body`, and how many bytes, known now: `bytes` is null for a stream and
 *  undefined for an object of no body type this realm can recognise. A FormData is sent as `multipartBlob` encodes it,
 *  and a URLSearchParams as a copy taken now, so what goes is what was measured. */
export function sentBody(body) {
  if (typeof body !== 'object' && typeof body !== 'function') { const text = `${body}`; return { body: text, bytes: utf8Bytes(text) }; }
  const size = slotted(blobSize, body);
  if (size !== undefined) return { body, bytes: size };
  // Its serialization is ASCII, so its length is its byte count.
  const search = slotted(searchText, body);
  if (search !== undefined) return { body: new PageSearchParams(search), bytes: search.length };
  if (slotted(formEntries, body) !== undefined) { const blob = multipartBlob(body); return { body: blob, bytes: blobSize.call(blob) }; }
  if (slotted(streamLocked, body) !== undefined) return { body, bytes: null };
  // An ArrayBuffer or a view of one, as a render's module may have from its host's realm. One that can resize has no
  // size known now: Fetch's WebIDL refuses it, but Bun's Fetch sends it at the size it has when it reads it.
  for (const [byteLength, bufferOf] of [[bufferBytes], [viewBytes, viewBuffer], [dataViewBytes, dataViewBuffer]]) {
    const bytes = slotted(byteLength, body);
    if (bytes === undefined) continue;
    const buffer = bufferOf ? bufferOf.call(body) : body;
    return { body, bytes: slotted(resizable, buffer) || slotted(growable, buffer) ? undefined : bytes };
  }
  // A host realm's Blob or FormData in a render, or an object Fetch converts to its string: it goes as it is, for
  // Fetch to extract.
  return { body, bytes: undefined };
}

/** The bytes each Request the module's Request made sends (ts-fetch.js `ModuleRequest`), null for a stream and
 *  undefined for a body of no size known when it was made: the size of a Request's own body is known only from what
 *  made it. */
export const requestBodies = new WeakMap();

/** A TypeScript fetch's `keepalive`, read once from `init` (`Request::keepalive_refusal`): `null` when `init` leaves
 *  it to a Request input that has none, `false` when `init` clears it, else `{ body }`, the body sent in `init`'s
 *  place (`undefined` when it gives none, so a Request input's own goes). A request Fetch would not send keepalive is
 *  a TypeError now, before a hold, a fixture or the network takes it. */
export function keepaliveOf(input, init) {
  const isRequest = input instanceof Request, asked = init?.keepalive;
  if (asked === undefined ? !(isRequest && input.keepalive) : !asked) return asked === undefined ? null : false;
  if (init?.exactStream !== undefined || init?.exactStreamOpen || init?.exactUploadProgress || init?.exactLongPoll !== undefined) throw new TypeError('keepalive: a stream cannot use keepalive');
  const url = isRequest ? input.url : String(input);
  if (/^[a-z][a-z0-9+.-]*:/i.test(url) && !/^https?:/i.test(url)) throw new TypeError('keepalive: only HTTP takes keepalive');
  if (init?.exactBodyFrom !== undefined) throw new TypeError('keepalive: cannot be combined with exactBodyFrom');
  if (init?.exactBodyTo !== undefined) throw new TypeError('keepalive: cannot be combined with exactBodyTo');
  // A body of `null` is none, so a Request input's own goes, as Fetch takes it.
  const given = init?.body, sent = given == null ? null : sentBody(given);
  const bytes = sent ? sent.bytes : isRequest && input.body != null ? requestBodies.get(input) : 0;
  if (bytes === null) throw new TypeError('keepalive: ReadableStream request bodies cannot use keepalive');
  if (bytes === undefined) throw new TypeError(sent || requestBodies.has(input) ? "keepalive: this body's size is not known before it is sent; send a string, a Blob, FormData, URLSearchParams or bytes of a fixed length"
    : "keepalive: this Request's body has no known size; make the Request with new Request() or request.clone()");
  if (bytes > 65536) throw new TypeError('keepalive: request body exceeds 64 KiB');
  return { body: sent?.body };
}
// For ts-fetch.js, whose tests stand in for this module but keep `fetchTarget`.
Object.assign(fetchTarget, { keepaliveOf, sentBody, requestBodies });

// Read a response's clone to its end, refused the moment it passes `limit`
// (LLP 1109 D3: a response over its size limit is `refused` on every host).
// A failed read lets both branches go at once: a branch's cancel settles only
// when the other's does, so awaiting one would wait on a body that never ends.
export async function within(response, limit) {
  const reader = response.clone().body?.getReader();
  if (!reader) return;
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      if ((size += value.length) > limit) throw new FetchError('Refused', 'HTTP response exceeds limit');
    }
  } catch (error) { reader.cancel().catch(() => {}); response.body?.cancel().catch(() => {}); throw error; }
}

// `expires`, when a caller already spent part of the deadline (an
// `exactBodyFrom` read, ts-fetch.js): its instant on the page's clock and the
// deadline as the caller gave it, checked just before the request goes out.
/** `fetch`'s `redirect` as the native prelude checks it, read once: the
 * init's, else a `Request`'s, else `follow`; any other word is a `TypeError`. */
export function redirectOf(input, init) {
  const raw = init?.redirect;
  const mode = raw !== undefined ? String(raw) : typeof Request === 'function' && input instanceof Request ? input.redirect : 'follow';
  if (mode !== 'follow' && mode !== 'manual' && mode !== 'error') throw new TypeError('redirect must be follow, manual or error');
  return mode;
}

/** `{...init}` without `skip`, whose getters are not run again. */
export function ownWithout(init, skip) {
  const copy = {};
  for (const key of Object.keys(init)) if (!skip.includes(key)) copy[key] = init[key];
  return copy;
}

/** Where a request takes the deadline of the `AbortSignal.timeout` it carries (ts-fetch.js sets `arm`): called with
 * the signal the request reads and its `exactTimeout`, `arm` answers the function that ends that deadline once the
 * request is done, or nothing when the request has no such deadline. */
export const signalDeadline = { arm: null, inspect: null, seq: () => AGENT_ADMITTED && !globalThis.__exactRender ? nextFetchSeq() : 0 };

// `read`: how the body is taken before the fetch answers, within the deadline (`exactBodyTo`'s writes it to a file).
// `origin`: who asked it (LLP 1133.036 D6); a tool's, a wake's or the device's reach to a less public space is checked.
// `decided`: `fetchOf` has already armed the signal's deadline before the file work, or found the request has none
// (ts-fetch.js), so it is not weighed again. `kept`: what `keepaliveOf` answered for `init` when its caller read it.
export async function fetchWith(set, input, init = {}, expires = null, redirect = redirectOf(input, init), read = within, origin = 'app', decided = false, forced, wait, seq = 0, kept = undefined) {
  let value, asset, deadline, signal, own, armed, relay;
  init ??= {};
  const rawDeadline = deadlineOf(init);
  const timeoutReportMs = expires?.ms ?? rawDeadline?.ms ?? null;
  const clockNow = () => rt.clock?.now ?? 0;
  const askedAt = clockNow();
  const exactDeadlineAt = rawDeadline ? askedAt + rawDeadline.ms : null;
  let until = expires ?? (rawDeadline ? { at: performance.now() + rawDeadline.ms, ms: rawDeadline.ms } : null);
  const ceiling = ceilingOf(init);
  if (kept === undefined) kept = keepaliveOf(input, init);
  try {
    asset = hostAsset(input, init);
    if (asset && globalThis.__exactRender && !globalThis.document?.URL) fetchURL(input);
    value = typeof Request === 'function' && input instanceof Request ? input.url
      : asset ? new URL(String(input), globalThis.location?.href).href : fetchURL(String(input));
  }
  catch (error) { throw new FetchError(error?.kind ?? 'Network', error?.message ?? error); }
  if (asset && new URL(value).origin !== globalThis.location?.origin)
    throw new FetchError('Refused', 'host asset left the app origin');
  const invalid = grantError(set);
  if (invalid) throw new FetchError('Refused', invalid);
  const grant = !asset && admittingGrant(set, value, 'fetch');
  const self = globalThis.__exactFetchSelf !== false && isSelfGrant(set, grant);
  if (!asset && !grant) {
    if (globalThis.__exactRender && admitsNetwork(set, value, 'fetch', false)) throw Object.assign(new Error("fetch() outside the render server's grants"), { renderDeferred: true, unavailable: 'a network grant held by the reader' });
    if (globalThis.__exactFetchSelf !== false && selfWithoutPage(set, value)) throw new FetchError('Refused', "outside the app's grants (net.fetch): net.fetch self needs a trusted HTTP(S) page URL");
    throw new FetchError('Refused', refusal('net.fetch'));
  }
  const suppliedMethod = init.method;
  const method = suppliedMethod === undefined ? input?.method ?? 'GET' : String(suppliedMethod);
  const unreached = asset ? null : reachRefusal(value, origin);
  if (unreached) throw new FetchError('Refused', `NotAllowedError: ${unreached}`);
  redirect = redirectFor(origin, redirect);
  try {
    const rest = ownWithout(init, ['method', 'keepalive', ...(kept ? ['body'] : []), 'exactBodyTo', 'exactTimeout', 'exactIndependentHttp', 'exactPreload', 'exactPrefetch', 'redirect', 'signal']);
    if (kept?.body !== undefined) rest.body = kept.body;
    if (suppliedMethod !== undefined) rest.method = method;
    // A forced ask reloads unless the request stores nothing; Fetch allows only-if-cached same-origin (LLP 1162 D4).
    const cache = init.cache ?? input?.cache, sent = forced && cache !== 'no-store' ? 'reload' : cache;
    const mode = init.mode ?? (sent === 'only-if-cached' && 'same-origin');
    if (sent) rest.cache = sent;
    if (mode) rest.mode = mode;
    if (kept !== null) rest.keepalive = !!kept;
    // The caller's signal, read once by name, as `fetch` reads its init's members (an inherited one too), else the
    // input `Request`'s (`null` clears the Request's, `undefined` keeps it, as `fetch` has them).
    const given = init.signal;
    if (given !== undefined) rest.signal = given;
    own = given !== undefined ? given : typeof Request === 'function' && input instanceof Request ? input.signal : undefined;
    if (own?.aborted) throw own.reason;
    const requestInput = typeof Request === 'function' && input instanceof Request ? input : value;
    const options = { ...rest, redirect };
    // The browser validates the request even when a hold or driver fixture intercepts it.
    const asked = new Request(requestInput, options);
    const checked = self && !globalThis.__exactRender ? sameOriginRequest(asked) : asked;
    // An admitted non-safe HTTP fetch (RFC 9110 §9.2.1; `Request::has_effects`) outlives a let-go answer.
    const safeMethod = ['GET', 'HEAD', 'OPTIONS', 'TRACE'].includes(asked.method.toUpperCase());
    if (wait?.keep && !asset && /^https?:\/\//i.test(asked.url) && !safeMethod) wait.effects = true;
    const normMethod = /^(get|post|put|head|delete|options)$/i.test(asked.method) ? asked.method.toUpperCase() : asked.method;
    const sigMeta = signalDeadline.inspect?.(own);
    const isLetGo = () => {
      const t = wait?.call?.ticket, o = t?.owner;
      return !!t && (!(o.parallel ? o.tickets?.includes(t) : o.ticket === t) || !!o.gone);
    };
    let wasHeld = false, issueSeq = seq || 0, heldSnapshot = null;
    if (AGENT_ADMITTED && !asset) {
      for (;;) {
        const holdRule = matchHold(value, normMethod);
        if (!holdRule) break;
        if (globalThis.__exactRender) {
          throw Object.assign(new Error('held HTTP fetch'), { renderDeferred: true, unavailable: 'the test clock' });
        }
        wasHeld = true;
        if (!issueSeq) issueSeq = nextFetchSeq();
        if (!heldSnapshot && checked.body != null && rest.body != null && typeof rest.body === 'object') {
          heldSnapshot = captureSyncRequest(checked, rest.body);
        }
        await parkFetch(
          { clock: rt.clock, drive: rt.drive, LetGo: rt.LetGo },
          wait, holdRule, value, normMethod,
          exactDeadlineAt, timeoutReportMs,
          own, sigMeta,
          safeMethod && !wait?.effects, isLetGo,
        );
        if (own?.aborted) throw own.reason;
        if (exactDeadlineAt !== null && clockNow() >= exactDeadlineAt) {
          countHoldTimeout(holdRule, value);
          throw new FetchError('Timeout', `the request timed out after ${timeoutReportMs} ms`);
        }
      }
    }
    const now = clockNow();
    const remExactMs = exactDeadlineAt === null ? null : Math.max(0, exactDeadlineAt - now);
    const remSigMs = sigMeta && !own?.aborted ? Math.max(0, sigMeta.due - now) : null;
    // @ref LLP 1103 D1, D2 — consult the current fault table (after any `release fetch`).
    const fixture = AGENT_ADMITTED && !asset ? matchFault(value, true, normMethod) : null;
    if (fixture && !fixture.response) { countFault(value, fixture); throw new FetchError('Network', faultMessage(value)); }
    const delay = fixture?.response?.afterMs ?? 0;
    let liveInit;
    if (!fixture) {
      const realExactMs = wasHeld ? (remExactMs === null ? null : Math.max(1, Math.ceil(remExactMs))) : rawDeadline?.ms ?? null;
      if (wasHeld && realExactMs !== null) until = { at: performance.now() + realExactMs, ms: timeoutReportMs };
      if (!decided) armed = signalDeadline.arm?.(own, realExactMs ?? undefined);
      // The signal's deadline replaces an `exactTimeout` no earlier, as natively (time.js `timers`: `left`)
      if (armed) { deadline = until = null; }
      else if (realExactMs !== null) {
        deadline = { ms: realExactMs, signal: AbortSignal.timeout(realExactMs) };
        const ended = new AbortController();
        relay = () => ended.abort(deadline.signal.reason);
        deadline.signal.addEventListener('abort', relay, { once: true });
        signal = own ? AbortSignal.any([own, ended.signal]) : ended.signal;
        liveInit = kept ? { signal, keepalive: true } : { signal };
      } else signal = rest.signal;
      // By the clock, just before it goes out: grant work and a body read that
      // held the event loop past the deadline fire no timer first.
      if (until && performance.now() >= until.at) throw new FetchError('Timeout', `the request timed out after ${until.ms} ms`);
      if (own?.aborted) throw own.reason;
    } else if (delay) {
      until = null;
    }
    const admits = (url, render) => asset && bundledAsset(input, value, url) || admitsFetchHop(set, url, self, render, value);
    const call = wait?.call, ticket = wait?.renderTicket;
    const renderPost = globalThis.__exactRender && !safeMethod && (call || ticket);
    if (renderPost && globalThis.__exactWaitHttp && rt.renderHttp) {
      await globalThis.__exactWaitHttp(() => rt.renderHttp(call?.owner ?? ticket?.r, call?.fact || ticket?.fact), own);
      if (isLetGo() || wait.active?.() === false) throw new FetchError('Aborted', 'the answer was let go before this fetch');
    }
    const dispatched = renderPost ? () => {
      if (call) call.replayUnsafe = true;
      if (ticket) ticket.replayUnsafe = true;
    } : undefined;
    const response = fixture ? answeredFetch(fixture.response, checked) : await (globalThis.__exactRender
      ? browserFetch(checked, liveInit, admits, dispatched)
      : liveInit ? browserFetch(checked, liveInit) : browserFetch(checked));
    if (fixture && !(delay && globalThis.__exactRender)) {
      recordFetch(fixture, heldSnapshot ?? captureSyncRequest(checked, rest.body), issueSeq || nextFetchSeq());
    }
    // A no-cors response hides its destination; a manual redirect is the browser's opaque-redirect result.
    if (!response.url && response.type !== 'opaqueredirect') {
      response.body?.cancel().catch(() => {});
      throw new FetchError('Refused', "outside the app's grants (net.fetch): response URL is unavailable");
    }
    // A redirect that left the grants names where it led (podcast F5), as
    // the native executor does; the browser followed it to this last hop.
    if (response.url && !admits(response.url)) throw new FetchError('Refused', `${refusal('net.fetch')}: redirected to ${new URL(response.url).origin}`);
    const landingRefusal = !asset && response.url ? reachRefusal(response.url, origin) : null;
    if (landingRefusal) { response.body?.cancel().catch(() => {}); throw new FetchError('Refused', `NotAllowedError: ${landingRefusal}`); }
    // Its clone is read whole before it answers, as the native executor
    // collects a body: within the deadline, so a stalled body is this fetch's
    // Timeout, and a body the network cuts off is its Network failure
    // (`failure(x)`'s `offline`, LLP 1109 D3); one over its ceiling is
    // Refused, and the response is let go. The response keeps its URL,
    // type and null body, and its own read is served from what the clone took.
    if (fixture && delay) {
      if (own?.aborted) throw own.reason;
      if (globalThis.__exactRender) {
        throw Object.assign(new Error('delayed HTTP fixture'), { renderDeferred: true, unavailable: 'the test clock' });
      }
      if (init.exactBodyTo === undefined) await read(response, ceiling);
      const exactBeats = remExactMs !== null && remExactMs <= delay;
      const sigBeats = remSigMs !== null && remSigMs <= delay;
      const sigWins = sigBeats && (!exactBeats || remSigMs <= remExactMs);
      const due = sigWins ? sigMeta.due : exactBeats ? exactDeadlineAt : now + delay;
      try {
        await delayFixture({ clock: rt.clock, drive: rt.drive }, wait, due, own);
      } catch (e) {
        if (sigMeta && sigMeta.fired() && own?.aborted && own.reason === sigMeta.signal.reason) {
          countFault(value, fixture, true);
        }
        throw e;
      }
      if (sigWins) {
        sigMeta.expire();
        countFault(value, fixture, true);
        throw own.reason;
      }
      if (exactBeats) {
        countFault(value, fixture, true);
        throw new FetchError('Timeout', `the request timed out after ${timeoutReportMs} ms`);
      }
      if (init.exactBodyTo !== undefined) await read(response, ceiling);
      countFault(value, fixture, false);
    } else {
      await read(response, ceiling);
      if (fixture) {
        if (until && performance.now() >= until.at) throw new FetchError('Timeout', `the request timed out after ${until.ms} ms`);
        if (own?.aborted) throw own.reason;
        countFault(value, fixture, false);
      }
    }
    if (deadline) deadline.signal.removeEventListener('abort', relay);
    return response;
  }
  catch (error) {
    if (globalThis.__exactRender && error?.renderDeferred) throw error;
    if (error instanceof FetchError) throw error;
    if (error?.kind === 'Timeout' || error?.kind === 'Aborted') throw new FetchError(error.kind, error.message);
    if (globalThis.__exactRender && error?.kind === 'Refused') throw new FetchError('Refused', error.message);
    if (deadline && signal?.aborted && signal.reason === deadline.signal.reason) throw new FetchError('Timeout', `the request timed out after ${until.ms} ms`);
    // The caller's own abort rejects with its signal's reason, as Fetch and the native prelude do: an
    // `AbortError` for a bare `abort()`, or the very value the app gave it.
    if (own?.aborted) throw own.reason;
    if (error?.name === 'AbortError') throw new FetchError('Aborted', error?.message ?? error);
    throw new FetchError('Network', error?.message ?? error);
  }
  finally {
    if (deadline && relay) deadline.signal.removeEventListener('abort', relay);
    armed?.cancel();
  }
}

export function fetchHostAsset(input, init = {}) {
  const url = new URL(input, globalThis.document?.baseURI ?? globalThis.location?.href);
  if (url.origin !== globalThis.location?.origin) return Promise.reject(new Error('host asset left the app origin'));
  return browserFetch(url, { ...init, redirect: 'error' });
}

const READ_RANGE_LIMIT_BYTES = 12_582_900;
function renderReadRangeError(payload, admitted) {
  if (typeof payload !== 'string') return null;
  if (new TextEncoder().encode(payload).length > (16 << 20)) return 'storage request exceeds its byte limit';
  let request;
  try { request = JSON.parse(payload); } catch { return null; }
  if (!request || request.version !== 1 || request.op !== 'fs.readRange') return null;
  const args = request.args;
  if (!args || typeof args !== 'object' || typeof args.path !== 'string') return 'invalid portable storage request';
  if (knownFolderPath(args.path)) return 'NotSupportedError: well-known folders are unavailable on this host';
  const nonNeg = n => typeof n === 'number' && Number.isSafeInteger(n) && n >= 0;
  const safeInt = n => typeof n === 'number' && Number.isSafeInteger(n);
  if (!nonNeg(args.position)) return 'fs.readRange: position must be a non-negative safe integer';
  if (!nonNeg(args.length)) return 'fs.readRange: length must be a non-negative safe integer';
  if (args.expect !== undefined && args.expect !== null) {
    const expect = args.expect;
    if (!expect || typeof expect !== 'object' || !safeInt(expect.modifiedMs) || !nonNeg(expect.size)) {
      return 'fs.readRange: expect must be a stat (modifiedMs and size)';
    }
  }
  if (args.path.startsWith('app:/')) {
    const parts = args.path.slice(5).split('/').filter(Boolean);
    if (!['data', 'cache', 'tmp'].includes(parts[0])) return 'filesystem: unknown app directory';
    if (parts.some(p => p === '.' || p === '..' || p.includes('\0'))) return 'filesystem: app path contains traversal or NUL';
    const normalized = `app:/${parts.join('/')}`;
    if (!coversPath(admitted, 'fs.read', normalized)) return `denied: fs.read ${normalized}`;
  } else if (args.path.startsWith('doc:/')) {
    if (!coversPath(admitted, 'fs.read', args.path)) return `denied: fs.readRange ${args.path}: needs \`fs.read doc:/\``;
  } else {
    return 'invalid portable storage request';
  }
  if (args.length > READ_RANGE_LIMIT_BYTES) return 'storage result exceeds its byte limit';
  return null;
}

export function createRequestExecutor(appId, sourceSet, readBody = response => response.arrayBuffer()) {
  const loads = {};

  return async (req, signal, controller, call) => {
    const deadlineWhy = timeoutRefusal(req);
    if (deadlineWhy) return { failed: 2, message: deadlineWhy };
    const keepaliveWhy = keepaliveRefusal(req);
    if (keepaliveWhy) return { failed: 2, message: keepaliveWhy };
    if (req.surface) throw new Error('surface work is not carried by the JS target');
    if (req.url === 'exact-share-ack:') {
      let id = null;
      try {
        const raw = typeof req.body === 'string' ? req.body : new TextDecoder().decode(req.raw ?? new Uint8Array());
        id = JSON.parse(raw)?.id;
      } catch {}
      const valid = typeof id === 'string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(id);
      const status = valid ? 501 : 400;
      const msg = valid
        ? 'acknowledgeShare: this host has no durable share inbox (LLP 1133.024 D3)'
        : 'acknowledgeShare(id): id must be a canonical UUID string';
      return { status, headers: [['content-type', 'text/plain']], body: new TextEncoder().encode(msg) };
    }
    const admitted = scopedGrantSet(sourceSet, req.scope);
    const why = grantError(admitted);
    if (why) return { failed: 2, message: why };
    if (req.canvas) {
      if (globalThis.__exactRender) return { refused: 'canvas capture' };
      const active = controller?.active ?? (() => true), ready = rt.canvasCommitted(req.canvas.surface, active, { type: req.canvas.type, quality: req.canvas.quality });
      ready.catch(() => {});
      const { captureCanvas, writeCanvas } = await import('./canvas-capture.js');
      let status = 200, value;
      try {
        value = await captureCanvas(req.canvas.surface, req.canvas.path,
          (path, bytes) => writeCanvas(appId, admitted, path, bytes, active), ready, active);
      } catch (e) { status = 400; value = { name: e?.name ?? 'EncodingError', message: String(e?.message ?? e) }; }
      return { status, headers: [['content-type', 'application/json']], body: new TextEncoder().encode(JSON.stringify(value)) };
    }
    if (req.storage != null) {
      if (globalThis.__exactRender) {
        const renderError = renderReadRangeError(req.storage, admitted);
        if (renderError) return { storage: new TextEncoder().encode(JSON.stringify({ error: renderError })) };
        return { refused: 'storage request' };
      }
      loadOnce(loads, "storage", () => import(new URL('./storage-request.js', import.meta.url).href).then(m => m.createStorageRequests(appId, sourceSet)));
      return { storage: await (await loads.storage).run(req.storage, admitted) };
    }
    try {
      // Its ceiling bounds the read inside `fetchWith` too, so an oversized body that never ends is refused, not awaited.
      // It goes out as the asking commit's origin (LLP 1133.036 D6): one it does not carry is not taken for the app's.
      const init = { method: req.method, headers: req.headers, cache: req.forced && req.cache !== 'no-store' ? 'reload' : req.cache, mode: req.mode, body: ['GET', 'HEAD'].includes(req.method) ? undefined : req.raw,
        signal, ...(req.keepalive ? { keepalive: true } : {}), ...(req.maxResponseBytes != null ? { exactIndependentHttp: { maxResponseBytes: req.maxResponseBytes } } : {}), ...(req.timeoutMs != null ? { exactTimeout: req.timeoutMs } : {}) };
      const response = await fetchWith(admitted, req.url, init, null, redirectOf(req.url, init), within, req.origin ?? UNATTRIBUTED, false, undefined, { call, kind: req.held ? 'held' : undefined, renderTicket: controller?.renderTicket, active: controller?.active });
      return { status: response.status, headers: [...response.headers], body: new Uint8Array(await readBody(response, req.maxResponseBytes)) };
    } catch (error) {
      if (globalThis.__exactRender && error?.renderDeferred) return { refused: error.message };
      const failed = error?.kind === 'Refused' ? 2 : error?.kind === 'Timeout' ? 9 : 1;
      return { failed, message: String(error?.message ?? error) };
    }
  };
}

let appSet = null;
export function setAppGrantSet(...sets) {
  appSet = sets.length === 1 ? createGrantSet(sets[0]) : unionGrantSets(...sets);
  return rawGrantText(appSet);
}
export const appGrantSet = () => appSet;

// While a source's `overlay` runs (overlay.js): it shows writes over an answer and has no effects, so `fetch`,
// storage, the store, `native` and `crypto` refuse by name, as the prelude refuses them (js/src/prelude.js): a call
// that returns a promise rejects, any other throws.
export const overlaying = { on: false, say: null }; // `say`: the journal, set by ts-data.js
export const inOverlay = api => {
  const e = Object.assign(new Error(`${api} is unavailable in an overlay, which runs synchronously and has no effects; do the work in the source's answer or the mutation, and pass the overlay what it needs in the mutation's arguments`), { overlay: true });
  overlaying.say?.(`overlay refused: ${e.message}`);
  return e;
};
const effect = api => { if (overlaying.on) throw inOverlay(api); };
// The `secret.keep` names whose line carries a presence policy (LLP 1133.010 D4), each with whether the person may
// leave it plain (`optional`). The web keeps no locked secret (D15): a name that must be locked is never kept here.
const mustLock = (set, name) => (set?.entries ?? []).some(([, source, grant]) => {
  const words = grantWords(source);
  return grant?.[0] === 'secret-keep' && words[1] === String(name) && words.length > 2 && words[3] !== 'optional';
});
// Each backing store's names with a `keepKey` writing its pair, to the newest call's handle. By store, not facade:
// every answer has a facade of its own over the one store.
const keepingByStore = new WeakMap();
const keeping = store => {
  let names = keepingByStore.get(store);
  if (!names) keepingByStore.set(store, names = new Map());
  return names;
};
const unsupported = name => Object.assign(new Error(`NotSupportedError: ${name} is kept locked, and the web keeps no locked secret`), { name: 'NotSupportedError', code: 'NotSupportedError' });
/** `writeCause()`: the cause of the answer the facade is for as it stands at a write: the commit that asked it, with
 * what its ticket was kept under since. What follows a write outside a commit has no more than it (rt.js
 * `Store.set`). */
export function createSecretFacade(store, admitted, keys, writeCause = null, readNames = null, writer = null) {
  const refused = name => {
    const parse = grantError(admitted);
    return `secret ${name} is not granted${parse ? ': ' + parse : ''}`;
  };
  const allowed = name => {
    if (globalThis.__exactRender) throw new Error("a render's store is empty and refuses writes"); // LLP 1048.000 D9
    if (!admitsSecret(admitted, name)) throw new Error(refused(name));
  };
  const seen = {
    read: false,
    // the names read or written, for an answer kept across a refused commit (resources.js `unheard`)
    names: new Set(),
    get(name) {
      effect('store.get()'); name = String(name);
      if (name.startsWith('exact.kept.')) return null;
      seen.read = true; seen.names.add(name);
      if (admitsSecret(admitted, name)) readNames?.add(name);
      return !globalThis.__exactRender && admitsSecret(admitted, name) && !mustLock(admitted, name) ? store.get(name) ?? null : null;
    },
    exclusive(name, work) {
      const context = globalThis.__exact_async_context, owner = context?.current(), call = owner?.[0] ?? owner?.[4];
      // The answer's promise (ts-fetch.js `AnswerPromise`), so what follows the lease is still the answer's
      const P = context?.Promise ?? Promise;
      try { effect('store.exclusive()'); name = String(name); allowed(name); } catch (e) { return P.reject(e); }
      if (mustLock(admitted, name)) return P.reject(unsupported(name));
      // An answer holds one lease at a time, waiting or held, as on every host (LLP 1146 D5): none holds one name
      // while it waits for another. The answer is the one running, or a promise reaction's (ts-fetch.js
      // `AnswerPromise`); `arm` is ts-fetch.js's for a request with effects.
      if (call?.lease) return P.reject(new Error('nested secret leases are unsupported'));
      const lease = call ? (call.lease = { arm: null }) : null;
      let leased;
      try {
        leased = P.resolve(store.exclusive(name, arm => {
          if (lease) lease.arm = arm;
          const before = context?.swap(owner);
          try { return work(); } finally { context?.swap(before); }
        }));
      } catch (e) { leased = P.reject(e); }
      return leased.finally(() => { if (call?.lease === lease) delete call.lease; });
    },
    has(name) { return seen.get(name) !== null; },
    locked(name) { effect('store.locked()'); name = String(name); seen.read = true; seen.names.add(name); if (admitsSecret(admitted, name)) readNames?.add(name); return false; },
    unlock(name) { try { return Promise.resolve(seen.get(name)); } catch (e) { return Promise.reject(e); } },
    protect(name) { return overlaying.on ? Promise.reject(inOverlay('store.protect()')) : Promise.reject(unsupported(name)); },
    unprotect() { return overlaying.on ? Promise.reject(inOverlay('store.unprotect()')) : Promise.resolve(); },
    set(name, value) {
      effect('store.set()');
      name = String(name); value = String(value);
      allowed(name);
      if (mustLock(admitted, name)) throw unsupported(name);
      seen.names.add(name); store.set(name, value, writeCause?.(), writer); keeping(store).delete(name);
    },
    forget(name) {
      effect('store.forget()'); name = String(name); allowed(name);
      seen.names.add(name); store.set(name, null, writeCause?.(), writer); keeping(store).delete(name);
    },
    // The name holds the new handle only once the key service has the pair, so a refused write leaves the key it
    // held; a later keepKey, set or forget of the name while the pair is written supersedes it.
    async keepKey(name, pair) {
      if (overlaying.on) throw inOverlay('store.keepKey()');
      name = String(name); allowed(name);
      if (mustLock(admitted, name)) throw unsupported(name);
      const handle = 'exact.key:' + crypto.randomUUID(), latest = keeping(store), key = String(name);
      latest.set(key, handle);
      let kept;
      try {
        kept = await keys().then(service => service.put(handle, pair));
      } catch (e) {
        if (latest.get(key) === handle) latest.delete(key);
        throw e;
      }
      if (latest.get(key) !== handle) return;
      latest.delete(key);
      store.set(name, kept ?? handle, writeCause?.(), writer);
    },
    key(name) { if (overlaying.on) return Promise.reject(inOverlay('store.key()')); const handle = seen.get(name); return handle == null ? Promise.resolve(null) : keys().then(service => service.get(handle) ?? null); },
  };
  return seen;
}
