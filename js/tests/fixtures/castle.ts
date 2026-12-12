// A request-answering data source in TypeScript — Weird Castle's login in
// miniature, the executor's fixture for LLP 1027 D1a: `fetch` is the web's
// and goes through the host's ticket path; the store is the seam's; an
// answer may await two fetches in a row; a refusal is a thrown `DataError`.

type Session = { ok: boolean; username: string; error: string };

interface Store {
  get(name: string): string | null;
  set(name: string, value: string): void;
  forget(name: string): void;
}

class DataError extends Error {
  constructor(public kind: "UnknownSource" | "BadArguments" | "Unavailable", message: string) {
    super(message);
  }
}

const SECRET = "castle.session";
const API = "https://api.castle.xyz/graphql";
const LOGIN = "mutation Login($who: String!, $password: String!) { loginV2(who: $who, password: $password) { token username } }";

const idle: Session = { ok: false, username: "", error: "" };
let flushing = false, lastError = "";

function text(args: unknown[], i: number): string {
  const v = args[i];
  if (typeof v === "string") return v;
  throw new DataError("BadArguments", `argument ${i}`);
}

function remember(store: Store): Session {
  const kept = store.get(SECRET);
  if (kept === null) return idle;
  const k = JSON.parse(kept) as { token: string; username: string };
  return { ok: true, username: k.username, error: "" };
}

async function login(who: string, password: string, store: Store): Promise<Session> {
  who = who.trim();
  if (who === "" || password === "") return { ...idle, error: "Enter a username and a password" };
  let r: Response;
  try {
    r = await fetch(API, {
      method: "POST",
      headers: { "content-type": "application/json", accept: "application/json" },
      body: JSON.stringify({ query: LOGIN, variables: { who, password } }),
    });
  } catch (e: any) {
    const error =
      e.kind === "Refused" ? "Castle is not a host this app may reach"
      : e.kind === "Unsupported" ? "This host cannot reach Castle yet"
      : `Couldn't reach Castle (${e.message})`;
    return { ...idle, error };
  }
  let j: any;
  try { j = await r.json(); } catch { return { ...idle, error: `Castle answered HTTP ${r.status} without JSON` }; }
  const user = j?.data?.loginV2;
  if (user && typeof user.token === "string" && user.token !== "") {
    store.set(SECRET, JSON.stringify({ token: user.token, username: String(user.username ?? "") }));
    return { ok: true, username: String(user.username ?? ""), error: "" };
  }
  return { ...idle, error: String(j?.errors?.[0]?.message ?? `Login failed (HTTP ${r.status})`) };
}

// Two fetches in a row: who am I, then that user's profile — the second
// request depends on the first reply (LLP 1027 D1a, `parse` → `Later`).
async function profile(store: Store): Promise<Session> {
  const kept = store.get(SECRET);
  if (kept === null) return { ...idle, error: "Not signed in" };
  const token = (JSON.parse(kept) as { token: string }).token;
  await Promise.resolve(); // A microtask before the first fetch still owns this call.
  const me = await fetch("https://api.castle.xyz/me", { headers: { "x-auth-token": token } });
  const username = String(((await me.json()) as any).username ?? "");
  const p = await fetch(`https://api.castle.xyz/profile/${encodeURIComponent(username)}`);
  return { ok: true, username, error: await p.text() };
}

function logout(store: Store): Session {
  store.forget(SECRET);
  return idle;
}

// An answer that awaits something no fetch will ever resolve.
async function stuck(): Promise<Session> {
  await new Promise<void>(() => {});
  return idle;
}

// A refusal, thrown, and one thrown after a fetch.
function refused(): Session {
  throw new DataError("Unavailable", "refused on purpose");
}
async function refusedLater(): Promise<Session> {
  await fetch("https://api.castle.xyz/ping");
  throw new Error("after the fetch");
}
// A session written after the reply, then a refusal (expo/exact#3771).
async function markLater(store: Store): Promise<Session> {
  const r = await fetch("https://api.castle.xyz/ping");
  store.set(SECRET, JSON.stringify({ token: "mark", username: `marked ${r.status}` }));
  throw new Error(`refused: HTTP ${r.status}`);
}
// A session written in the answer's first turn, then a throw.
function markNow(n: number, store: Store): Session {
  if (n === 0) return idle;
  store.set(SECRET, JSON.stringify({ token: "mark", username: "marked now" }));
  throw new Error("refused now");
}
// A session written past an `await` of a settled promise, then a throw.
async function markSettled(n: number, store: Store): Promise<Session> {
  if (n === 0) return idle;
  await Promise.resolve();
  store.set(SECRET, JSON.stringify({ token: "mark", username: "marked settled" }));
  throw new Error("refused settled");
}
// The same, refused with a kind that refuses natively the commit that asked.
async function markUnknown(n: number, store: Store): Promise<Session> {
  if (n === 0) return idle;
  await Promise.resolve();
  store.set(SECRET, JSON.stringify({ token: "mark", username: "marked unknown" }));
  throw new DataError("UnknownSource", "refused unknown");
}
// The session's user, failing without one.
function needSession(store: Store): Session {
  if (store.get(SECRET) === null) throw new Error("not signed in");
  return remember(store);
}
// Counts `own` in the session one past `other`, then throws.
function tally(own: string, other: string, store: Store): Session {
  const counts = JSON.parse(store.get(SECRET) ?? "{}") as Record<string, number>;
  counts[own] = (counts[other] ?? 0) + 1;
  store.set(SECRET, JSON.stringify(counts));
  throw new Error(`tallied ${own}`);
}
// A Snapback refusal as the snapback4 driver throws it (`refused`): its code
// is `failure(x).reason`; an `E_OFFLINE` one is also a fetch's `Network`.
async function refusedWhy(offline: string): Promise<Session> {
  await fetch("https://api.castle.xyz/ping");
  const code = offline ? "E_OFFLINE" : "SLOT_FULL", error = Object.assign(new Error(`${code}: no`), { code, reason: code });
  throw offline ? Object.defineProperties(error, { name: { value: "FetchError" }, kind: { value: "Network" } }) : error;
}

// One fetch two answers share, as a page's code memoizes one (hn-reader
// F7): the second answer awaits the first's request, not one of its own.
const items = new Map<string, Promise<string>>();
function item(id: string): Session | Promise<Session> {
  if (!id) return idle;
  if (!items.has(id)) items.set(id, fetch(`https://api.castle.xyz/item/${id}`).then(r => r.text()));
  return items.get(id)!.then(error => ({ ok: true, username: id, error }));
}

// It awaits the shared fetch, then fetches again: that continuation runs as
// the answer whose reply settled the shared one, so its request lands among
// that answer's tickets (review r4a 1).
async function followup(id: string): Promise<Session> {
  if (!id) return idle;
  const first = await item(id);
  const more = await fetch(`https://api.castle.xyz/comments/${id}`);
  return { ok: true, username: id, error: first.error + " + " + await more.text() };
}

// A save that does not await its POST: the answer is given at once, the
// request still goes (a browser runs it), even while another answer is in
// flight (Grok's batch 2 review, runtime).
async function saveQuietly(id: string): Promise<Session> {
  void fetch(`https://api.castle.xyz/save/${id}`, { method: "POST", body: id });
  return { ok: true, username: id, error: "saved" };
}

// A reused controller must not retain listeners after a fetch. Browser realms
// listen on dependent signals; Hermes uses hooks and freezes the intrinsic,
// so count only listeners on the supplied signal there.
const reusedController = new AbortController();
const listening = { added: 0, removed: 0 };
{
  const signal = (Object.isFrozen(AbortSignal.prototype) ? reusedController.signal : AbortSignal.prototype) as any;
  const add = signal.addEventListener, remove = signal.removeEventListener;
  signal.addEventListener = function (...args: unknown[]) { listening.added++; return add.apply(this, args); };
  signal.removeEventListener = function (...args: unknown[]) { listening.removed++; return remove.apply(this, args); };
}
async function reused(): Promise<Session> {
  await fetch("https://api.castle.xyz/reused", { signal: reusedController.signal });
  return { ok: true, username: "", error: `${listening.added}/${listening.removed}` };
}

async function parallel(): Promise<Session> {
  const [a, b] = await Promise.all([fetch("https://api.castle.xyz/a"), fetch("https://api.castle.xyz/b")]);
  // A fetched reply's clone reads the same bytes; its statusText is empty: the host gives none. Its headers, and its
  // clone's, take no change, and its body reads once, as a fetched Response's do (Fetch's "immutable" guard, "consume
  // body").
  const said = (f: () => unknown): string => { try { f(); return "changed"; } catch (e) { return (e as Error).name; } };
  const read = await b.text(), again = await b.text().then(() => "read again", (e: Error) => e.name);
  return {ok:true,username:"parallel",error:[Array.from(new Uint8Array(await a.clone().arrayBuffer())).join(","), read, JSON.stringify(a.statusText),
    said(() => a.headers.set("x-a", "b")), said(() => a.clone().headers.set("x-a", "b")), again, String(b.bodyUsed), said(() => b.clone())].join("/")};
}

// A fetch the app aborts from another answer (the abort runtime gap): its
// controller kept by id; the aborted fetch rejects, and this answer goes on.
const held = new Map<string, AbortController>();
async function holding(id: string, method: string): Promise<Session> {
  const controller = new AbortController();
  // A call again replaces its last fetch: the source aborts it (the same key).
  held.get(id)?.abort(new Error("replaced"));
  held.set(id, controller);
  try {
    await fetch(`https://api.castle.xyz/held/${id}`, { method, body: method === "GET" ? undefined : id, signal: controller.signal });
    return { ok: true, username: id, error: "fetched" };
  } catch (e) {
    // It rejects with its signal's reason, as Fetch does: that very value, or
    // an AbortError for a bare abort().
    if (e !== controller.signal.reason) return { ok: false, username: id, error: `not its reason: ${(e as Error).name}` };
    if (e instanceof DOMException) return { ok: false, username: id, error: `aborted: ${e.name}` };
    return { ok: false, username: id, error: `aborted: ${(e as Error).message}` };
  }
}
function abortHeld(id: string, bare?: boolean): Session {
  if (bare) held.get(id)?.abort();
  else held.get(id)?.abort(new Error("by the app"));
  return { ok: true, username: id, error: "aborting" };
}
// Aborted, it falls back to another fetch of its own: the abort, answered
// after the first request's reply landed, must not reach the second.
async function fallingBack(id: string): Promise<Session> {
  const controller = new AbortController();
  held.set(id, controller);
  try {
    await fetch(`https://api.castle.xyz/held/${id}`, { signal: controller.signal });
    return { ok: true, username: id, error: "fetched" };
  } catch {
    const r = await fetch(`https://api.castle.xyz/fallback/${id}`);
    return { ok: true, username: id, error: `fell back: ${await r.text()}` };
  }
}
// Two fetches, the second aborted before its answer awaits it: withdrawn
// unsent; the answer awaits the first.
async function withdrawn(): Promise<Session> {
  const controller = new AbortController();
  const first = fetch("https://api.castle.xyz/first");
  const second = fetch("https://api.castle.xyz/second", { signal: controller.signal });
  controller.abort();
  const why = await second.then(() => "sent", (e: Error) => e.name);
  return { ok: true, username: await (await first).text(), error: why };
}

function answer(source: string, args: unknown[], store: Store): unknown {
  switch (source) {
    case "remember": return remember(store);
    case "login": return login(text(args, 0), text(args, 1), store);
    case "profile": return profile(store);
    case "readResponse": return readResponse(text(args, 0));
    case "readResponseBody": return readResponseBody(text(args, 0));
    case "logout": return logout(store);
    case "stuck": return stuck();
    case "refused": return refused();
    case "refusedLater": return refusedLater();
    case "markLater": return markLater(store);
    case "markNow": return markNow(Number(args[0]), store);
    case "markSettled": return markSettled(Number(args[0]), store);
    case "markUnknown": return markUnknown(Number(args[0]), store);
    case "needSession": return needSession(store);
    case "tally": return tally(text(args, 0), text(args, 1), store);
    case "refusedWhy": return refusedWhy(text(args, 0));
    case "parallel": return parallel();
    case "item": case "thread": return item(text(args, 0));
    case "followup": return followup(text(args, 0));
    case "reused": return reused();
    case "holding": return holding(text(args, 0), text(args, 1));
    case "abortHeld": return abortHeld(text(args, 0));
    case "abortBare": return abortHeld(text(args, 0), true);
    case "withdrawn": return withdrawn();
    case "fallingBack": return fallingBack(text(args, 0));
    case "saveQuietly": return saveQuietly(text(args, 0));
    // An answer that keeps coming (LLP 1016.000): each event, and the end.
    case "events": return fetch("https://api.castle.xyz/events?since=" + args[0], {
      exactStream: (e: { type: string; data: string; lastEventId: string; coalesced: number; message?: string }) =>
        e.type === "error" ? `ended: ${e.message}` : `${e.type} ${e.lastEventId}:${e.data}:${e.coalesced}:${store.get("castle.session") ?? "-"}`,
    } as RequestInit);
    // A long poll (LLP 1016.000 D8): each reply an event, its cursor the id.
    case "changes": return fetch("https://api.castle.xyz/changes?since=" + args[0] + "&wait=25", {
      exactStream: (e: { type: string; data: string; lastEventId: string; message?: string }) =>
        e.type === "error" ? `ended: ${e.message}` : `${e.lastEventId}:${e.data}`,
      exactLongPoll: { cursor: "since", from: "seq", ...(args[1] ? { sameCursor: args[1] } : {}) },
    } as RequestInit);
    // What a long poll refuses, each before anything is sent.
    case "pollRefused": {
      const poll: Record<string, unknown> = { cursor: "since", from: "seq" };
      const map = (e: { type: string }) => e.type;
      const asks: Record<string, [string, Record<string, unknown>]> = {
        stream: ["https://api.castle.xyz/c", { exactLongPoll: poll }],
        socket: ["wss://api.castle.xyz/c", { exactStream: map, exactLongPoll: poll }],
        post: ["https://api.castle.xyz/c", { method: "POST", exactStream: map, exactLongPoll: poll }],
        shape: ["https://api.castle.xyz/c", { exactStream: map, exactLongPoll: "since" }],
        cursor: ["https://api.castle.xyz/c", { exactStream: map, exactLongPoll: { from: "seq" } }],
        from: ["https://api.castle.xyz/c", { exactStream: map, exactLongPoll: { cursor: "since", from: "x".repeat(257) } }],
        same: ["https://api.castle.xyz/c", { exactStream: map, exactLongPoll: { ...poll, sameCursor: "always" } }],
      };
      const [url, init] = asks[text(args, 0)];
      return fetch(url, init as RequestInit).then(() => "sent", (e: Error) => e.message);
    }
    // A body that is not events is bytes (LLP 1016.000, the byte stream).
    // LLP 1133.003 §9: the gate's stub decode is there under the agent only.
    case "gate": return typeof (globalThis as { __exact_gate_decode?: unknown }).__exact_gate_decode;
    case "bytes": return fetch("https://api.castle.xyz/screen.avcc", {
      exactStream: (e: { type: string; data: ArrayBuffer | string; message?: string }) =>
        e.type === "error" ? `ended: ${e.message}` : `${e.type}:${e.data instanceof ArrayBuffer ? new Uint8Array(e.data).join(",") : "text"}`,
    } as RequestInit);
    // A socket is the same answer with a `wss:` URL (LLP 1069.004 slice 3):
    // Jetstream's shape, the cursor a query parameter.
    case "socket": return fetch("wss://jetstream.castle.xyz/subscribe?cursor=" + args[0], {
      exactStream: (e: { type: string; data: string; message?: string }) =>
        e.type === "error" ? `closed: ${e.message}` : `${e.type}:${e.data}`,
    } as RequestInit);
    case "scheduled": return fetch("https://api.castle.xyz/search/" + args[0], {
      method: "POST",
      ...(args[2] ? { exactIndependentHttp: { maxResponseBytes: args[1] } } : {}),
    }).then(r => r.text());
    // A send that marks the module busy across its fetch, and the mark.
    case "flush":
      flushing = true;
      return fetch("https://api.castle.xyz/send", { method: "POST", body: text(args, 0) })
        .then(r => r.text(), (e: { kind: string; message: string }) => { lastError = `${e.kind}: ${e.message}`; return "failed"; })
        .finally(() => { flushing = false; });
    case "flushing": return `${flushing} ${lastError}`;
    // A read whose rejection, run with no store, reads the store (LLP 1146 D3).
    case "peek":
      return fetch("https://api.castle.xyz/peek").then(r => r.text(), () => {
        try { return `kept ${store.get("castle.session")}`; } catch (e) { lastError = (e as Error).message; return "threw"; }
      });
    // Each store operation tried where there is no store, what each said kept for `flushing`.
    case "peekAll":
      return fetch("https://api.castle.xyz/peek").then(r => r.text(), async () => {
        const s = store as unknown as Record<string, (...a: unknown[]) => unknown>;
        const said: string[] = [];
        for (const [op, ...a] of [["get", "castle.session"], ["has", "castle.session"], ["locked", "castle.session"], ["unlock", "castle.session"], ["protect", "castle.session"], ["unprotect", "castle.session"], ["set", "castle.session", "x"], ["forget", "castle.session"], ["keepKey", "castle.key", null], ["key", "castle.key"]]) {
          try { await s[op](...a); said.push(`${op} answered`); } catch (e) { said.push((e as Error).message.split(". ")[0]); }
        }
        lastError = said.join(" | ");
        return "threw";
      });
    // A BufferSource body goes as its bytes (LLP 1069.002 D4): a view into
    // the middle of a buffer, the buffer itself, and a DataView, each once.
    case "upload": {
      const all = new Uint8Array([9, 0, 255, 128, 10, 13, 0, 9]);
      const bodies = {
        buffer: all.buffer, view: all.subarray(1, 7), dataview: new DataView(all.buffer, 1, 6),
        wide: new Uint16Array(all.buffer, 2, 2), one: all.subarray(1, 2), two: all.subarray(1, 3),
        emptyBuffer: new ArrayBuffer(0), emptyView: all.subarray(3, 3), emptyDataView: new DataView(all.buffer, 3, 0),
      };
      const body = bodies[text(args, 0) as keyof typeof bodies];
      const sent = fetch("https://api.castle.xyz/blob", { method: "POST", headers: { "content-type": "image/png" }, body });
      all[1] = 7; // a write after the call changes nothing sent
      return sent.then(r => r.text());
    }
    case "largeUpload": {
      const offset = args[0] === "buffer" ? 0 : 1;
      const all = new Uint8Array(2_000_000 + offset * 2).fill(0xa5);
      const bytes = all.subarray(offset, offset + 2_000_000);
      for (let i = 0; i < 256; i++) bytes[i] = i;
      const body = args[0] === "buffer" ? all.buffer : args[0] === "dataview" ? new DataView(all.buffer, offset, bytes.length) : bytes;
      const sent = fetch("https://api.castle.xyz/blob", {
        method: "POST", body,
        get cache() { all.fill(0); return "default"; },
      });
      all.fill(7);
      return sent.then(r => r.text());
    }
    case "parallelUpload": {
      const all = new Uint8Array([9, 0, 255, 9]);
      const send = (body: BodyInit) => fetch("https://api.castle.xyz/blob", { method: "POST", body }).then(r => r.text());
      const first = send(all.subarray(1, 3));
      all[1] = 128;
      const second = send(new DataView(all.buffer, 1, 2));
      const empty = send(new ArrayBuffer(0));
      all.fill(0);
      return Promise.all([first, second, empty]).then(replies => replies.join("/"));
    }
    case "typedUpload": {
      const forms = new URLSearchParams({ code: "a b" });
      Object.defineProperty(forms, "toString", { value: () => "wrong" });
      const bodies: Record<string, BodyInit | null | undefined> = {
        string: "hello", empty: "",
        form: new URLSearchParams({ grant_type: "authorization_code", code: "a b" }),
        emptyForm: new URLSearchParams(), formOwnString: forms,
        view: new Uint8Array([0, 255]), buffer: new Uint8Array([0, 255]).buffer,
        dataview: new DataView(new Uint8Array([0, 255]).buffer),
        emptyBytes: new Uint8Array(0), null: null, undefined: undefined,
      };
      const headers = args[2] === "record" ? { "CoNtEnT-TyPe": "application/custom" }
        : args[2] === "pairs" ? [["CONTENT-TYPE", "application/custom"]] as [string, string][]
        : args[2] === "other" ? new Headers({ "X-Test": "kept" })
        : args[2] === "headers" ? new Headers({ "Content-Type": "" }) : undefined;
      const before = JSON.stringify(Array.from(new Headers(headers)));
      const sent = fetch("https://api.castle.xyz/token", {
        method: text(args, 1), headers, body: bodies[text(args, 0)],
      });
      if (JSON.stringify(Array.from(new Headers(headers))) !== before) throw new Error("fetch changed init.headers");
      return sent.then(r => r.text());
    }
    // Fetch's refusals of a body, before any request: any body on a GET or
    // HEAD, and what Web IDL's BufferSource leaves out. A detached buffer is
    // no bytes. "unsupported" where the engine has no such buffer.
    case "oddUpload": {
      const B = ArrayBuffer as unknown as { new (n: number, o?: { maxByteLength: number }): ArrayBuffer; prototype: { transfer?: () => ArrayBuffer } };
      let init: RequestInit;
      if (args[0] === "get") init = { body: new ArrayBuffer(0) };
      else if (args[0] === "head") init = { method: "HEAD", body: new Uint8Array(1) };
      else if (args[0] === "shared") {
        if (typeof SharedArrayBuffer === "undefined") return "unsupported";
        init = { method: "POST", body: new Uint8Array(new SharedArrayBuffer(2)) };
      } else if (args[0] === "resizable") {
        const b = new B(3, { maxByteLength: 6 }) as ArrayBuffer & { resizable?: boolean };
        if (b.resizable !== true) return "unsupported";
        init = { method: "POST", body: new Uint8Array(b) };
      } else {
        const b = new Uint8Array([1, 2]).buffer as ArrayBuffer & { transfer?: () => ArrayBuffer };
        if (typeof b.transfer !== "function") return "unsupported";
        const view = new Uint8Array(b);
        b.transfer();
        init = { method: "POST", body: view };
      }
      return fetch("https://api.castle.xyz/blob", init).then(r => r.text(), (e: Error) => `refused: ${e.message}`);
    }
    // A HEAD's reply has no body (Fetch, "HTTP-network fetch"): it reads empty as often as asked, and is never used
    case "head": return fetch("https://api.castle.xyz/blob", { method: "HEAD" })
      .then(async r => [JSON.stringify(await r.text()), JSON.stringify(await r.text()), String(r.bodyUsed)].join("/"));
    // Nor has a reply whose status has none (a 204's, a 205's, a 304's)
    case "noBody": return fetch("https://api.castle.xyz/blob")
      .then(async r => [r.status, JSON.stringify(await r.text()), JSON.stringify(await r.text()), String(r.bodyUsed)].join("/"));
    // A deadline for the whole exchange: a timeout rejects with its kind.
    case "timed": return fetch("https://api.castle.xyz/slow", { exactTimeout: args[0] } as RequestInit)
      .then(r => r.text(), (e: { kind: string; message: string }) => `failed: ${e.kind}: ${e.message}`);
    // A reply the server may hold (LLP 1016.000 D9): marked on the request; beside a stream, or not a boolean, refused.
    case "held": return fetch("https://api.castle.xyz/changes", (args[0] === "stream" || args[0] === "yes-stream"
      ? { exactHeld: args[0] === "stream" ? true : "yes", exactStream: (event: unknown) => event }
      : { exactHeld: args[0] === "true" ? true : args[0] === "false" ? false : args[0] }) as RequestInit).then(r => r.text(), (e: Error) => `refused: ${e.message}`);
    case "prefetched": return fetch("https://api.castle.xyz/feed", {
      ...(args[0] === "stream" ? { exactStream: (event: unknown) => event } : {}),
      ...(args[0] === "file" ? { exactBodyTo: "app:/data/reply" } : {}),
      ...(args[0] === "independent" ? { exactIndependentHttp: { maxResponseBytes: 1024 } } : {}),
      get exactPrefetch() {
        if (args[0] === "throws") throw new Error("prefetch getter");
        return args[0] === "absent" ? undefined : args[0] === "false" ? false : args[0] === "number" ? 7 : args[0] === "null" ? null : true;
      },
    } as RequestInit).then(r => r.text(), (e: Error) => `${e instanceof TypeError ? "TypeError" : "Error"}: ${e.message}`);
    case "preloaded": return fetch("https://api.castle.xyz/feed", args[0] === "absent" ? {} : {
      get exactPreload() {
        if (args[0] === "throws") throw new Error("preload getter");
        return args[0] === "number" ? 7 : args[0] === "null" ? null : args[0];
      },
    } as RequestInit).then(r => r.text(), (e: Error) => `${e instanceof TypeError ? "TypeError" : "Error"}: ${e.message}`);
    case "cached": return fetch("https://api.castle.xyz/cache", args[0] === "absent" ? {} : {
      get cache() {
        if (args[0] === "throws") throw new Error("cache getter");
        return args[0] === "number" ? 7 : args[0] === "null" ? null : args[0];
      },
    } as RequestInit).then(r => r.text(), (e: Error) => `${e instanceof TypeError ? "TypeError" : "Error"}: ${e.message}`);
    case "redirected": return fetch("https://api.castle.xyz/moved", {
      ...(args[0] === "" ? {} : { redirect: args[0] }),
    }).then(r => r.status + " " + (r.headers.get("location") ?? ""));
    // A `redirect` getter that throws rejects the fetch, which the source can recover from.
    case "redirectThrows": return fetch("https://api.castle.xyz/moved", {
      get redirect(): RequestRedirect { throw new Error("no mode"); },
    }).then(() => "sent", (e: Error) => `recovered: ${e.message}`);
    // A bad mode is a TypeError before an aborted signal's reason, as Fetch checks it first.
    case "redirectAborted": {
      const aborted = new AbortController();
      aborted.abort(new Error("stop"));
      return fetch("https://api.castle.xyz/moved", { redirect: "sideways" as RequestRedirect, signal: aborted.signal })
        .then(() => "sent", (e: Error) => `${e instanceof TypeError ? "TypeError" : "other"}: ${e.message}`);
    }
    default: throw new DataError("UnknownSource", source);
  }
}

async function readResponse(method: string): Promise<string> {
  const reply = await fetch(API, { method });
  const json = reply.clone().json().then((value) => ({ value }), (error: Error) => ({ error: error.name }));
  const buffer = await reply.clone().arrayBuffer();
  const bytes = await (reply.clone() as Response & { bytes(): Promise<Uint8Array> }).bytes();
  const blob = await reply.clone().blob();
  return JSON.stringify({
    status: reply.status,
    text: await reply.text(),
    json: await json,
    buffer: [...new Uint8Array(buffer)],
    bytes: [...bytes],
    blob: [...new Uint8Array(await blob.arrayBuffer())],
    type: blob.type,
    used: reply.bodyUsed,
    again: await reply.text().then((value) => ({ value }), (error: Error) => ({ error: error.name })),
  });
}

async function readResponseBody(method: string): Promise<string> {
  const reply = await fetch(API, { method });
  const body = reply.body;
  if (body === null) {
    return JSON.stringify({
      status: reply.status,
      isNull: true,
      used: reply.bodyUsed,
    });
  }
  const same = body === reply.body;
  const hasReader = typeof body === "object" && "getReader" in body;
  const usedBefore = reply.bodyUsed;
  // Clone AFTER touching .body (tees the original stream and replaces reply.body with branch 0, per WHATWG Fetch).
  const cloned = reply.clone();
  const afterTextSource = reply.clone();
  const reader = reply.body!.getReader();
  const lockedTextErr = await reply.text().then(() => "ok", (e: Error) => e.name);
  let lockedCloneErr = "ok";
  try { reply.clone(); } catch (e) { lockedCloneErr = (e as Error).name; }
  const chunks: number[] = [];
  let chunkCount = 0;
  for (;;) {
    const step = await reader.read();
    if (step.done) break;
    chunkCount += 1;
    chunks.push(...step.value);
  }
  const usedAfter = reply.bodyUsed;
  const cloneText = await cloned.text();
  // Reading .body AFTER .text() returns a closed, locked, disturbed stream (matching WHATWG Fetch).
  const preText = await afterTextSource.text();
  const dead = afterTextSource.body;
  const deadSame = dead === afterTextSource.body;
  const deadLocked = dead !== null && dead.locked;
  // Also test buffered Response consumed via .text() BEFORE .body is ever touched.
  const bufferedUsed = new Response(preText);
  await bufferedUsed.text();
  const bufferedDead = bufferedUsed.body;
  const bufferedDeadOk =
    bufferedDead !== null &&
    bufferedDead === bufferedUsed.body &&
    bufferedDead.locked &&
    bufferedUsed.bodyUsed;
  // new Response(stream).body returns the original stream; new Response(null).body is null.
  const custom = new ReadableStream({ start(c) { c.enqueue(new Uint8Array([1, 2])); c.close(); } });
  const customSame = new Response(custom).body === custom;
  const nullBody = new Response(null).body === null;
  return JSON.stringify({
    status: reply.status,
    isNull: false,
    same,
    hasReader,
    usedBefore,
    lockedTextErr,
    lockedCloneErr,
    chunks,
    chunkCount,
    usedAfter,
    cloneText,
    preText,
    deadSame,
    deadLocked,
    deadUsed: afterTextSource.bodyUsed,
    bufferedDeadOk,
    customSame,
    nullBody,
  });
}

(globalThis as any).exact = {
  abi: 1,
  appId: "xyz.castle.test",
  grants: "net.fetch https://api.castle.xyz\nsecret.keep castle.session\n",
  answer,
};
