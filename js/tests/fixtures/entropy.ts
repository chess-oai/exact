// LLP 1069.005: a source's Web Crypto, the same on every executor. Each
// draw of randomness inside an answer counts as a device read; a draw
// during module initialization refuses (D2, D3). A digest is pure and
// allowed anywhere (D1).
const draws: Record<string, () => unknown> = {
  uuid: () => crypto.randomUUID(),
  bytes: () => crypto.getRandomValues(new Uint8Array(4)).length,
  digest: () => typeof crypto.subtle.digest("SHA-256", new Uint8Array(0)).then,
};
const atInit: Record<string, string> = {};
for (const name of Object.keys(draws)) {
  try { atInit[name] = "ran: " + String(draws[name]()); }
  catch (e) { atInit[name] = String(e.message); }
}

Promise.resolve().then(() => {
  for (const name of ["uuid", "bytes"]) {
    try { atInit["late-" + name] = "ran: " + String(draws[name]()); }
    catch (e) { atInit["late-" + name] = String(e.message); }
  }
});

function errorName(call: () => unknown): string {
  try { call(); return "UNGUARDED"; }
  catch (e) { return e.name; }
}

async function rejection(call: () => Promise<unknown>): Promise<string> {
  try { await call(); return "RESOLVED"; }
  catch (e) { return e.name; }
}

const hex = (buffer: ArrayBuffer) =>
  Array.from(new Uint8Array(buffer), b => b.toString(16).padStart(2, "0")).join("");

function pair(): string {
  return [draws.uuid, draws.bytes].map(draw => {
    try { return String(draw()); } catch (e) { return e.message; }
  }).join("\n");
}
async function helper(): Promise<void> { await Promise.resolve(); }
let cached: Promise<number>;
let kept = "";
const factAsks: Record<string, number> = {};
let reportTarget = "";
let reportOutcome = "";
let sharedAbort: AbortController | null = null;
addEventListener("error", () => {
  if (!reportTarget) return;
  const target = reportTarget;
  reportTarget = "";
  fetch(target, { credentials: "include" }).then(
    () => { reportOutcome = "sent"; },
    (e: any) => { reportOutcome = `${e.code ?? e.kind ?? e.name}:${e.message}`; },
  );
});

// The vectors: empty, `abc`, and 1 MiB of `i % 251`, under each SHA-2 size.
function inputs(): Uint8Array[] {
  const large = new Uint8Array(1 << 20);
  for (let i = 0; i < large.length; i++) large[i] = i % 251;
  return [new Uint8Array(0), new TextEncoder().encode("abc"), large];
}

async function digests(): Promise<string> {
  const lines: string[] = [];
  for (const name of ["SHA-256", "SHA-384", "SHA-512"]) {
    for (const data of inputs()) lines.push(hex(await crypto.subtle.digest(name, data)));
  }
  // The web's other spellings: any case, an algorithm object, a view's own
  // bytes (not its whole buffer), and an ArrayBuffer.
  const abc = new TextEncoder().encode("xabcx").subarray(1, 4);
  lines.push(hex(await crypto.subtle.digest({ name: "sha-256" }, abc)));
  lines.push(hex(await crypto.subtle.digest("Sha-256", abc.slice().buffer)));
  return lines.join("\n");
}

async function digestRefusals(): Promise<string> {
  const subtle = crypto.subtle as any;
  return [
    await rejection(() => subtle.digest("SHA-1", new Uint8Array(0))),
    await rejection(() => subtle.digest("MD5", new Uint8Array(0))),
    await rejection(() => subtle.digest("SHA-256", "abc")),
    await rejection(() => subtle.digest.call({}, "SHA-256", new Uint8Array(0))),
    await rejection(() => subtle.encrypt({ name: "AES-CBC" }, null, new Uint8Array(0))),
    await rejection(() => subtle.deriveBits({ name: "ECDH" }, null, 8)),
  ].join("/");
}

function answer(source: string, args: any[], store: any, _storage: any, native: any): unknown {
  switch (source) {
    case "factHost":
      factAsks.host = (factAsks.host ?? 0) + 1;
      return `${exactHost()}:${factAsks.host}`;
    case "factProcess":
      factAsks.process = (factAsks.process ?? 0) + 1;
      return `${exactProcess().id.length}:${factAsks.process}`;
    case "processId":
      return exactProcess().id;
    case "processIdAfterFetch":
      return fetch("https://fixture.exact.test/pid").then(() => exactProcess().id);
    case "fetchFirst":
      return fetch("https://fixture.exact.test/first").then(r => r.text());
    case "processIdFor":
      return fetch(`https://fixture.exact.test/pid?a=${args[0]}`).then(() => exactProcess().id);
    case "callbackAfterFetch":
      return fetch(`https://fixture.exact.test/cb?a=${args[0]}`).then(() => authCallback());
    case "factNative":
      factAsks.native = (factAsks.native ?? 0) + 1;
      return `${String(native?.available)}:${factAsks.native}`;
    case "factCallback":
      factAsks.callback = (factAsks.callback ?? 0) + 1;
      return `${authCallback()}:${factAsks.callback}`;
    case "webMe": {
      const init = exactHost() === "web"
        ? { credentials: "include" }
        : { headers: { authorization: `Bearer ${store.get("session") ?? ""}` } };
      return fetch("https://fixture.exact.test/me", init).then(r => r.text());
    }
    case "webMeReq":
      return fetch(new Request("https://fixture.exact.test/me-req", { credentials: "include" })).then(r => r.text());
    case "webMeCaught":
      return fetch("https://fixture.exact.test/me-caught", { credentials: "include" }).then(r => r.text(), () => "guest");
    case "webPublic":
      return fetch(new Request("https://fixture.exact.test/pub", { credentials: "include" }), { credentials: "omit" }).then(r => r.text());
    case "webSameOrigin":
      return fetch("https://fixture.exact.test/same-origin").then(r => r.text());
    case "webSameOriginCaught":
      return fetch("https://fixture.exact.test/same-origin-caught").then(r => r.text(), () => "guest");
    case "webRelative":
      return fetch("/relative-me").then(r => r.text());
    case "webRelativeOmit":
      return fetch("/relative-pub", { credentials: "omit" }).then(r => r.text());
    case "webCrossOrigin":
      return fetch("https://cdn.exact.test/public").then(r => r.text());
    case "webRedirectToPage":
      return fetch("https://cdn.exact.test/bounce-to-page").then(r => r.text());
    case "webRedirectToPageCaught":
      return fetch("https://cdn.exact.test/bounce-to-page-caught").then(r => r.text(), () => "guest");
    case "webRedirectToCdn":
      return fetch("https://cdn.exact.test/bounce-to-cdn").then(r => r.text());
    case "webRedirectOmit":
      return fetch("https://cdn.exact.test/bounce-omit", { credentials: "omit" }).then(r => r.text());
    case "webRedirectManual":
      return fetch("https://cdn.exact.test/bounce-manual", { redirect: "manual" }).then(r => String(r.status));
    case "webGetterCreds": {
      let n = 0;
      return fetch(new Request("https://cdn.exact.test/getter"), {
        get credentials() { return (++n === 1 ? "include" : "omit") as any; },
      }).then(r => r.text());
    }
    case "factHostPost": {
      const host = exactHost();
      return fetch("https://fixture.exact.test/post", { method: "POST", body: host }).then(r => r.text());
    }
    case "factNativePost": {
      const hasNative = Boolean(native?.available);
      return fetch(String(args[0]), {
        method: "POST",
        credentials: "omit",
        body: String(hasNative),
      }).then(r => r.text());
    }
    case "publicPost":
      return fetch(String(args[0]), {
        method: "POST",
        credentials: "omit",
        body: "public",
      }).then(r => r.text());
    case "postWithArg":
      return fetch(String(args[0]), {
        method: "POST",
        credentials: "omit",
        body: String(args[1]),
      }).then(r => r.text());
    case "postThenFactNative":
      return fetch(String(args[0]), {
        method: "POST",
        credentials: "omit",
        body: "create",
      }).then(r => r.text()).then(body => `${Boolean(native?.available)}:${body}`);
    case "postThenProcess":
      return fetch(String(args[0]), {
        method: "POST",
        credentials: "omit",
        body: "order",
      }).then(r => `${r.status}:${exactProcess().id}`);
    case "callbackFallback": {
      let h = "";
      try { h = exactHost(); } catch { return "waiting"; }
      return h === "web" ? authCallback() : "waiting";
    }
    case "listFactOrGet":
      if (args[0] === "a") return String(Boolean(native?.available));
      return fetch(String(args[1]), { credentials: "omit" }).then(r => r.text());
    case "getThenFactNative":
      return fetch(String(args[0]), {
        credentials: "omit",
      }).then(r => r.text()).then(body => `${Boolean(native?.available)}:${body}`);
    case "raceGetAndPost": {
      const available = Boolean(native?.available);
      return Promise.race([
        fetch(String(args[0]), { credentials: "omit" }).then(r => r.text()),
        fetch(String(args[1]), { method: "POST", credentials: "omit", body: String(available) }).then(r => r.text()),
      ]);
    }
    case "twoGetsThenPost": {
      const slow = fetch(String(args[1]), { credentials: "omit" }).then(r => r.text());
      return fetch(String(args[0]), { credentials: "omit" })
        .then(r => r.text())
        .then(() => {
          const available = Boolean(native?.available);
          return Promise.race([
            slow,
            fetch(String(args[2]), { method: "POST", credentials: "omit", body: String(available) }).then(r => r.text()),
          ]);
        });
    }
    case "webFetchOmit":
      return fetch(String(args[0]), { credentials: "omit" }).then(r => r.text());
    case "webFetchDefault":
      return fetch(String(args[0])).then(r => r.text());
    case "webFetchDefaultCaught":
      return fetch(String(args[0])).then(r => r.text(), () => "guest");
    case "webFetchManual":
      return fetch(String(args[0]), { redirect: "manual" }).then(r => String(r.status));
    case "webFetchTimed":
      return fetch(String(args[0]), { exactTimeout: Number(args[1]) }).then(
        r => `ok:${r.status}`,
        (e: any) => `err:${e.kind ?? e.name}`,
      );
    case "webTriggerReport": {
      reportOutcome = "";
      reportTarget = String(args[0]);
      reportError(new Error("render-boom"));
      return Promise.resolve().then(() => reportOutcome || "none");
    }
    case "factAndSecret":
      factAsks.both = (factAsks.both ?? 0) + 1;
      return `${exactHost()}:${store.get("session") ?? "none"}:${factAsks.both}`;
    case "factHostInFlight": {
      factAsks.inFlight = (factAsks.inFlight ?? 0) + 1;
      const n = factAsks.inFlight;
      const host = exactHost();
      return fetch("https://fixture.exact.test/slow").then(() => `${host}:${n}`);
    }
    case "writeOnReply":
      return fetch("https://fixture.exact.test/write").then(() => {
        store.set("session", String(args[0]));
        return "wrote";
      });
    case "atInit": return atInit[args[0]];
    case "uuid": return crypto.randomUUID();
    case "bytes": return Array.from(crypto.getRandomValues(new Uint8Array(args[0]))).join(",");
    case "entropyTurn":
      switch (args[0]) {
        case "helper": return helper().then(pair);
        case "json": return fetch("https://fixture.exact.test/value").then(response => response.json().then(pair));
        case "yield": return scheduler.yield().then(pair);
        case "microtask": return new Promise(resolve => queueMicrotask(() => resolve(pair())));
        case "cached": cached ??= Promise.resolve(1); return cached.then(pair);
        // A body the module made, by constructor and by `Response.json`.
        case "response": return new Response("{}").json().then(pair);
        case "responseJson": return Response.json({}).clone().text().then(pair);
      }
      throw new Error("unknown turn");
    case "entropyKept": {
      if (!args[0]) return "idle";
      const reply = fetch("https://fixture.exact.test/value", { method: "POST" });
      return args[1] ? (async () => { await reply; return kept = pair(); })() : reply.then(() => kept = pair());
    }
    case "entropyLetGoGet": {
      if (!args[0]) return "idle";
      const reply = fetch("https://fixture.exact.test/value");
      return (async () => {
        try { await reply; } finally {
          const base = pair();
          const gen = await crypto.subtle
            .generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"])
            .then(() => "ok", (e: any) => e.message);
          kept = base + "\n" + gen;
        }
        return "done";
      })();
    }
    case "entropyWorker":
      return args[0] ? (kept = pair()) : "idle";
    case "entropyObserved": return kept;
    case "bytesLater":
      return fetch("https://fixture.exact.test/value").then(() => draws.bytes());
    case "entropyStream": {
      const pair = () => crypto.randomUUID() + "/" + draws.bytes();
      return fetch("https://fixture.exact.test/events", {
        exactStream: args[0] ? async () => { await Promise.resolve(); return pair(); } : pair,
      });
    }
    case "uuidLater":
      return fetch("https://fixture.exact.test/value").then(() => crypto.randomUUID());
    case "refusals": return [
      errorName(() => crypto.getRandomValues(new Uint8Array(65537))),
      errorName(() => crypto.getRandomValues(new Float64Array(1) as any)),
      errorName(() => { const { randomUUID } = crypto; return randomUUID(); }),
    ].join("/");
    case "globals": return [
      typeof crypto.subtle,
      typeof (globalThis as any).SubtleCrypto,
      typeof (globalThis as any).CryptoKey,
      Object.prototype.toString.call(crypto),
      Object.keys(Object.getPrototypeOf(crypto)).sort().join(","),
      Object.prototype.toString.call(crypto.subtle),
    ].join("/");
    case "digests": return digests();
    case "abcDigest": return crypto.subtle.digest("SHA-256", new TextEncoder().encode("abc")).then(hex);
    // What a LAN dev page (no secure context) still has: SHA-256 only.
    case "lan": return (async () => [
      hex(await crypto.subtle.digest("SHA-256", new TextEncoder().encode("abc"))),
      await rejection(() => crypto.subtle.digest("SHA-384", new Uint8Array(0))),
    ].join("/"))();
    case "digestRefusals": return digestRefusals();
    case "digestLater":
      return fetch("https://fixture.exact.test/value")
        .then(() => crypto.subtle.digest("SHA-256", new TextEncoder().encode("abc")))
        .then(hex);
    case "factThenBadFetch": {
      const _ = Boolean(native?.available);
      return fetch("https://fixture.exact.test/bad", { exactStream: true as any });
    }
    case "factFlagArg":
      return `${Boolean(native?.available)}:${args[0]}`;
    case "maybeFact":
      return args[0] === "a" ? String(Boolean(native?.available)) : args[0];
    case "echo":
      return "echo:" + args[0];
    case "abortRaceGetAndPost": {
      const available = Boolean(native?.available);
      sharedAbort = new AbortController();
      const get = fetch(String(args[0]), { credentials: "omit", signal: sharedAbort.signal })
        .then(r => r.text())
        .catch(() => "aborted");
      const post = fetch(String(args[1]), { method: "POST", credentials: "omit", signal: sharedAbort.signal, body: "order" })
        .then(r => r.text())
        .catch(() => "aborted");
      return Promise.race([get, post]);
    }
    case "triggerSharedAbort":
      return fetch(String(args[0]), { credentials: "omit" })
        .then(r => r.text())
        .then(t => {
          sharedAbort?.abort();
          return t;
        });
    case "plain": return "no randomness";
    default: throw new Error("unknown source " + source);
  }
}

(globalThis as any).exact = {
  abi: 1,
  appId: "test.entropy",
  grants: "net.fetch https://fixture.exact.test\nsecret.keep session\nauth.callback test.entropy:/cb\n",
  answer,
};
