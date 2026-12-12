// LLP 1162 D1, D2: the answer records the order its fetches resume in.
const delivered: string[] = [];
let tail: Promise<void> = Promise.resolve();

function serial<T>(fn: () => Promise<T>): Promise<T> {
  const next = tail.then(fn, fn);
  tail = next.then(
    () => undefined,
    () => undefined
  );
  return next;
}

async function read(origin: string, path: string, method: string): Promise<string> {
  const response = await fetch(`${origin}/${path}`, method === "POST" ? {
    method,
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ query: "query Row($id: ID!) { row(id: $id) { id } }", variables: { id: path } }),
  } : { method });
  const text = await response.text();
  delivered.push(path);
  return text;
}

const sharedScope = new AbortController();
// What a body read's answer saw outside its own reply, read back by `probe`.
const observed: Record<string, string> = {};
const commitOrderLog: string[] = [];
// What reading the store and `exactHost()` gave once an answer's read failed: its error's kind, then each refusal.
function refusals(err: any, store: any): string {
  const refused = (read: () => unknown) => {
    try { read(); return "read"; } catch (e: any) { return String(e.message); }
  };
  return [err.kind, refused(() => store.get("token")), refused(() => (globalThis as any).exactHost())].join("|");
}
// A reader two answers share: `holder` reads from it first, `userOfBody` next.
let shareReader: (reader: any) => void = () => {};
const sharedReader = new Promise<any>((resolve) => { shareReader = resolve; });
// A cloned response two answers share: `cloneHolder` clones and reads branch 1, `cloneUser` reads branch 2.
let shareClone: (response: any) => void = () => {};
const sharedClone = new Promise<any>((resolve) => { shareClone = resolve; });
// A piped stream two answers share: `pipeHolder` pipes a fetch body, `pipeUser` reads from it.
let sharePiped: (stream: any) => void = () => {};
const sharedPiped = new Promise<any>((resolve) => { sharePiped = resolve; });
// What `laterRead` waits for, released by a probe of "release" after its answer has replied.
let stash: any;
let release: () => void = () => {};
const released = new Promise<void>((resolve) => { release = resolve; });
async function statusOnly(origin: string) {
  return (await fetch(origin + "/body", { signal: sharedScope.signal })).status;
}

(globalThis as any).exact = {
  abi: 1,
  appId: "test.network",
  grants: "net.fetch http:\nfs.read app:/data\nfs.write app:/data\nsecret.keep token\nsecret.keep seen\nsecret.keep diary_cache\nsecret.keep plan_cache\n",
  tools: {
    async fetchJson(args: any, store: any) {
      const response = await fetch(`${args.origin}/${args.path}`, {
        headers: { authorization: `Bearer ${store.get("token") || ""}` },
      });
      const data = await response.json();
      const token = store.get("token") || "";
      store.set("seen", String(data.value));
      return { value: String(data.value), token, host: (globalThis as any).exactHost() };
    },
  },
  async answer(source: string, args: unknown[], store: any, storage: any) {
    const origin = String(args[0]);
    if (source === "probe") {
      if (args[0] === "release") release();
      return { text: observed[String(args[0])] ?? "", order: "" };
    }
    if (source === "bodyWithStore") {
      // #3597: the continuation after a body read keeps its answer's store and `exactHost()`.
      const mode = String(args[1]);
      const path = String(args[2]);
      const init: any = mode === "post"
        ? { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ path }) }
        : { method: "GET" };
      const response = await fetch(`${origin}/${mode}/${path}`, init);
      let value = "";
      if (mode === "json" || mode === "post") {
        value = String((await response.json()).value);
      } else if (mode === "text") {
        value = await response.text();
      } else if (mode === "reader") {
        const reader = response.body!.getReader();
        const decoder = new TextDecoder();
        for (;;) {
          const chunk = await reader.read();
          if (chunk.done) break;
          value += decoder.decode(chunk.value, { stream: true });
        }
      } else if (mode === "arrayBuffer") {
        const buf = await response.arrayBuffer();
        value = new TextDecoder().decode(new Uint8Array(buf));
      } else if (mode === "bytes") {
        const bytes = await (response as any).bytes();
        value = new TextDecoder().decode(bytes);
      } else if (mode === "blob") {
        const blob = await response.blob();
        value = await blob.text();
      } else if (mode === "forAwait") {
        const decoder = new TextDecoder();
        for await (const chunk of response.body as any) {
          value += decoder.decode(chunk, { stream: true });
        }
        value += decoder.decode();
      } else if (mode === "pipeText") {
        const reader = (response.body as any).pipeThrough(new (globalThis as any).TextDecoderStream()).getReader();
        for (;;) {
          const chunk = await reader.read();
          if (chunk.done) break;
          value += chunk.value;
        }
      } else if (mode === "pipeGzip") {
        const decompressed = (response.body as any).pipeThrough(new (globalThis as any).DecompressionStream("gzip"));
        value = await new Response(decompressed).text();
      } else if (mode === "clone") {
        const clone = response.clone();
        const a = String((await response.json()).value);
        const b = String((await clone.json()).value);
        value = `${a}+${b}`;
      } else if (mode === "supersede") {
        try {
          value = String((await response.json()).value);
        } catch (err: any) {
          observed.superseded = refusals(err, store);
          throw err;
        }
      }
      const token = store.get("token") || "";
      store.set("seen", value);
      const host = (globalThis as any).exactHost();
      const uuid = (globalThis as any).crypto.randomUUID();
      return { text: `${value}|${token}|${host}|${uuid.length}`, order: mode };
    }
    if (source === "prospreLoad") {
      const path = String(args[1]);
      const cacheKey = String(args[2]);
      const response = await fetch(`${origin}/${path}`, {
        headers: { authorization: `Bearer ${store.get("token") || ""}` },
      });
      const body = await response.json();
      store.set(cacheKey, JSON.stringify(body));
      const token = store.get("token") || "";
      const host = (globalThis as any).exactHost();
      return { text: `${body.value}|${token}|${host}`, order: cacheKey };
    }
    if (source === "promiseAllJson") {
      const [a, b] = await Promise.all([
        fetch(`${origin}/all/a`).then((r) => r.json()),
        fetch(`${origin}/all/b`).then((r) => r.json()),
      ]);
      const token = store.get("token") || "";
      store.set("seen", `${a.value}+${b.value}`);
      return { text: `${a.value}+${b.value}|${token}|${(globalThis as any).exactHost()}`, order: "all" };
    }
    if (source === "promiseAllBodies") {
      // Wait for both headers first so both `.json()` body pulls yield in one turn (`more_for`).
      const [ra, rb] = await Promise.all([fetch(`${origin}/bodies/a`), fetch(`${origin}/bodies/b`)]);
      const [a, b] = await Promise.all([ra.json(), rb.json()]);
      const token = store.get("token") || "";
      store.set("seen", `${a.value}+${b.value}`);
      return { text: `${a.value}+${b.value}|${token}|${(globalThis as any).exactHost()}`, order: "bodies" };
    }
    if (source === "exclusiveJson") {
      const value = await store.exclusive("token", async () => {
        const response = await fetch(`${origin}/exclusive`);
        const body = await response.json();
        const prev = store.get("token") || "";
        store.set("token", String(body.value));
        return `${prev}->${body.value}|${(globalThis as any).exactHost()}`;
      });
      return { text: value, order: "exclusive" };
    }
    if (source === "timedJson") {
      const beforeFetch = args[1] === true;
      if (beforeFetch) setTimeout(() => {}, 50);
      const response = await fetch(`${origin}/timedJson/${beforeFetch ? "before" : "after"}`);
      if (!beforeFetch) setTimeout(() => {}, 50);
      const body = await response.json();
      const token = store.get("token") || "";
      store.set("seen", String(body.value));
      return { text: `${body.value}|${token}|${(globalThis as any).exactHost()}`, order: "timedJson" };
    }
    if (source === "cloneHolder") {
      const response = await fetch(`${origin}/clone/${args[1]}`);
      const second = response.clone();
      shareClone(second);
      const body = await response.json();
      return { text: String(body.value), order: "holder" };
    }
    if (source === "cloneUser") {
      const second = await sharedClone;
      const body = await second.json();
      const token = store.get("token") || "";
      store.set("seen", String(body.value));
      return { text: `${body.value}|${token}|${(globalThis as any).exactHost()}`, order: "cloneUser" };
    }
    if (source === "pipeHolder") {
      const response = await fetch(`${origin}/pipe/${args[1]}`);
      const piped = (response.body as any).pipeThrough(new (globalThis as any).TextDecoderStream());
      sharePiped(piped);
      // Wait on a second request so this holder can be superseded while `pipeUser` reads the piped stream.
      await fetch(`${origin}/pipeHold/${args[1]}`);
      return { text: "held", order: "pipeHolder" };
    }
    if (source === "pipeUser") {
      const piped = await sharedPiped;
      const reader = piped.getReader();
      let text = "";
      for (;;) {
        const chunk = await reader.read();
        if (chunk.done) break;
        text += chunk.value;
      }
      const token = store.get("token") || "";
      store.set("seen", text);
      return { text: `${text}|${token}|${(globalThis as any).exactHost()}`, order: "pipeUser" };
    }
    if (source === "commitOrder") {
      const path = String(args[1]);
      const data = await (await fetch(`${origin}/${path}`)).json();
      store.set(String(args[2]), String(data.value));
      commitOrderLog.push(path);
      return { text: String(data.value), order: commitOrderLog.join("/") };
    }
    if (source === "timedRead") {
      const response = await fetch(`${origin}/timed/${args[1]}`);
      const reader = response.body!.getReader();
      const decoder = new TextDecoder();
      let text = "";
      // Armed and never awaited: it fires during the first read, which then runs on as module work.
      setTimeout(() => {}, 50);
      try {
        for (;;) {
          const chunk = await reader.read();
          if (chunk.done) break;
          text += decoder.decode(chunk.value, { stream: true });
        }
      } catch (err: any) {
        observed.timed = refusals(err, store);
        throw err;
      }
      store.set("seen", text);
      return { text: `${text}|${(globalThis as any).exactHost()}`, order: "" };
    }
    if (source === "raceBody") {
      const response = await fetch(`${origin}/race`);
      const body = response.json().then((d: any) => {
        observed.late = String(d.value);
        return { text: String(d.value), order: "body" };
      }, (e: any) => {
        observed.late = "error: " + String(e.message);
        throw e;
      });
      const timeout = new Promise<{ text: string; order: string }>((resolve) =>
        setTimeout(() => resolve({ text: "timeout", order: "timer" }), 50));
      return await Promise.race([body, timeout]);
    }
    if (source === "raceReader") {
      const reader = (await fetch(`${origin}/raceReader`)).body!.getReader();
      const all = (async () => {
        let bytes = 0;
        for (;;) {
          const chunk = await reader.read();
          if (chunk.done) break;
          bytes += chunk.value.length;
        }
        observed.raceReader = String(bytes);
        return { text: "body", order: "body" };
      })();
      const timeout = new Promise<{ text: string; order: string }>((resolve) =>
        setTimeout(() => resolve({ text: "timeout", order: "timer" }), 50));
      return await Promise.race([all, timeout]);
    }
    if (source === "holder") {
      const reader = (await fetch(`${origin}/share/${args[1]}`)).body!.getReader();
      const first = reader.read();
      shareReader(reader);
      return { text: new TextDecoder().decode((await first).value), order: "holder" };
    }
    if (source === "userOfBody") {
      // Asked while `holder`'s read is in flight, so its pull runs in the turn that read lands in.
      const chunk = await (await sharedReader).read();
      const text = new TextDecoder().decode(chunk.value);
      store.set("seen", text);
      return { text, order: "user" };
    }
    if (source === "stashedBody") {
      // Asked again while parked on its second GET: this ask's first request is a read of the first GET's body.
      if (stash) {
        const text = await stash.text();
        stash = undefined;
        return { text, order: "stashed" };
      }
      try {
        stash = await fetch(`${origin}/stash`);
        await fetch(`${origin}/hold`);
        return { text: "held", order: "" };
      } catch (e: any) {
        observed.stashed = String(e.kind);
        throw e;
      }
    }
    if (source === "laterRead") {
      const response = await fetch(`${origin}/later`);
      (async () => {
        await released;
        try {
          observed.later = await response.text();
        } catch (e: any) {
          observed.later = "error: " + String(e.message);
        }
      })();
      return { text: String(response.status), order: "" };
    }
    if (source === "postReturnRead") {
      const response = await fetch(`${origin}/post`);
      Promise.resolve().then(() => response.text()).then(
        (t: string) => { observed.postReturn = t; },
        (e: any) => { observed.postReturn = "error: " + String(e.message); }
      );
      return { text: String(response.status), order: "" };
    }
    if (source === "backgroundBodyRead") {
      const response = await fetch(`${origin}/bg`);
      storage.fs.writeFile(storage.fs.directories.data + "/bg.txt", new Uint8Array([1])).then(() => response.text()).then(
        (t: string) => { observed.background = t; },
        (e: any) => { observed.background = "error: " + String(e.message); }
      );
      return { text: String(response.status), order: "" };
    }
    if (source === "readBody") {
      const response = await fetch(origin + "/body");
      const reader = response.body!.getReader();
      await fetch(origin + "/head-" + response.status);
      const first = await reader.read();
      await fetch(origin + "/first-" + first.value![0]);
      const tail = Array.from(first.value!.subarray(1));
      for (;;) {
        const chunk = await reader.read();
        if (chunk.done) break;
        tail.push(...chunk.value);
      }
      return { text: tail.join(","), order: "" };
    }
    if (source === "wholeBody") {
      const text = await (await fetch(origin + "/large")).text();
      return { text: String(text.length), order: text.slice(262139, 262142) };
    }
    if (source === "pausedBody") {
      const response = await fetch(origin + "/large");
      const other = await fetch(origin + "/probe");
      if (await other.text() !== "ready") throw new Error("another request was held by the reader");
      const reader = response.body!.getReader();
      let size = 0;
      for (;;) {
        const chunk = await reader.read();
        if (chunk.done) break;
        for (let i = 0; i < chunk.value.length; i++) {
          if (chunk.value[i] !== ((size + i) % 251)) throw new Error("a resumed byte differed");
        }
        size += chunk.value.length;
      }
      return { text: String(size), order: "" };
    }
    if (source === "abandonBody") {
      const status = await statusOnly(origin);
      // Cross collection and turn boundaries while the request signal stays live.
      for (let turn = 0; turn < 4; turn++) {
        const garbage = Array.from({ length: 16384 }, (_, i) => ({ i }));
        await (globalThis as any).scheduler.yield();
        if (garbage.length !== 16384) throw new Error("incomplete turn");
      }
      return { text: String(status), order: String(sharedScope.signal.aborted) };
    }
    if (source === "cancelBody") {
      const controller = new AbortController();
      const response = await fetch(origin + "/body", { signal: controller.signal });
      if (args[1] === "abort-idle") {
        const reader = response.body!.getReader();
        const closed = reader.closed.then(() => { throw new Error("aborted reader closed normally"); }, error => error);
        await fetch(origin + "/abort");
        controller.abort(new Error("stopped between reads"));
        if (await closed !== controller.signal.reason) throw new Error("idle reader lost the abort reason");
      } else if (args[1] !== "cancel") {
        const reader = args[1] === "abort" ? response.body!.getReader() : null;
        if (reader) await reader.read();
        const pending = (reader ? reader.read() : response.text()).then(() => { throw new Error("cancelled read resolved"); }, error => error);
        await fetch(origin + "/abort");
        controller.abort(new Error("stopped"));
        if ((await pending) !== controller.signal.reason) throw new Error("lost abort reason");
      } else {
        await response.body!.cancel();
      }
      return { text: String(response.status), order: "" };
    }
    if (source === "batch") {
      const values = await Promise.all(Array.from({ length: Number(args[1]) }, (_, i) =>
        read(origin, String(i), String(args[2]))));
      return { text: values.join("/"), order: delivered.join("/") };
    }
    if (source === "one") {
      const text = args[3] === false ? "idle" : await read(origin, String(args[1]), String(args[2]));
      return { text, order: delivered.join("/") };
    }
    if (source === "independent") {
      // args[1] is "<maxResponseBytes>-<n>": a lane-1 request held at the server.
      const maxResponseBytes = Number(String(args[1]).split("-")[0]);
      const response = await fetch(origin + "/wait", { exactIndependentHttp: { maxResponseBytes } });
      return { text: String(response.status), order: "" };
    }
    if (source === "serial") {
      const label = String(args[0]);
      const mode = String(args[1]);
      return serial(async () => {
        if (mode === "storage") {
          await storage.fs.readdir(storage.fs.directories.data);
        } else {
          await (globalThis as any).scheduler.yield();
        }
        return { text: label, order: `${mode}:${label}` };
      });
    }
    throw { kind: "UnknownSource", message: source };
  },
};
