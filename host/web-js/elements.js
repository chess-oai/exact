import { naturalSize, completeFailed } from "../web/symbol-geometry.js";
// One activation button per click; authored writes and reentrant click() keep their order.
let Invokers = new Map();
const invocationAttrs = new Set(["popovertarget", "commandfor"]);

export const suppressedInvocation = (e, name) => Invokers.has(e) && invocationAttrs.has(name);

function muteInvoker(e) {
  if (Invokers.has(e)) return;
  const values = new Map([...invocationAttrs].map(k => [k, e.getAttribute(k)]));
  const set = e.setAttribute, remove = e.removeAttribute;
  const setOwn = Object.getOwnPropertyDescriptor(e, "setAttribute");
  const removeOwn = Object.getOwnPropertyDescriptor(e, "removeAttribute");
  for (const k of invocationAttrs) remove.call(e, k);
  e.setAttribute = function(k, v) {
    k = String(k).toLowerCase();
    if (invocationAttrs.has(k)) values.set(k, String(v));
    else set.call(this, k, v);
  };
  e.removeAttribute = function(k) {
    k = String(k).toLowerCase();
    if (invocationAttrs.has(k)) values.set(k, null);
    else remove.call(this, k);
  };
  Invokers.set(e, () => {
    if (setOwn) Object.defineProperty(e, "setAttribute", setOwn);
    else delete e.setAttribute;
    if (removeOwn) Object.defineProperty(e, "removeAttribute", removeOwn);
    else delete e.removeAttribute;
    for (const [k, v] of values) {
      if (v == null) remove.call(e, k);
      else set.call(e, k, v);
    }
  });
}

export function oneActivation(e) {
  const click = e.click;
  e.click = function() {
    const outer = Invokers, nodes = [...outer.keys()];
    for (const restore of outer.values()) restore();
    Invokers = new Map();
    try { return click.call(this); }
    finally {
      for (const restore of Invokers.values()) restore();
      outer.clear();
      Invokers = outer;
      for (const node of nodes) muteInvoker(node);
    }
  };
  e.addEventListener("click", ev => {
    const target = ev.composedPath().find(n => n.localName === "button" || n.localName === "a" && n.hasAttribute("href"));
    if (target === e) return;
    muteInvoker(e);
    const scope = Invokers;
    setTimeout(() => {
      if (Invokers !== scope) return;
      for (const restore of scope.values()) restore();
      Invokers = new Map();
    });
  }, true);
}

// Root-relative app files belong to the page's published release (LLP 1038 D7), or to the build generation it
// booted (host/web/generations.mjs: a dev or drive server's `.exact/gen/<id>/` base).
let Release;
export const releaseAsset = (k, v) => (k === "src" || k === "poster") && /^\/(assets|deck|shaders)\//.test(v ?? "")
  && (Release ??= (() => {
    try { return /^\/\.exact\/root\/web\/releases\/[0-9a-f]{64}\/$|^\/(?:[^/]+\/)*\.exact\/gen\/[0-9a-f]{32}\/$/.test(new URL(document.baseURI).pathname); }
    catch { return false; }
  })()) ? "." + v : v;

// Replaced at build time with `{ "assets/...": "<hash>" }` for referenced media assets (LLP 1153.004); stays `null`
// when unused so the bundler folds `assetUrl` away.
const ASSET_HASHES = null;
export function assetUrl(tag, k, v, e) {
  if (!ASSET_HASHES) return v;
  let out = v;
  if (typeof v === "string" && ((k === "src" && (tag === "img" || tag === "video" || tag === "audio")) || (k === "poster" && tag === "video"))) {
    const q = v.search(/[?#]/), base = q < 0 ? v : v.slice(0, q), m = /^(\.\/|\/)?(assets\/.+)$/.exec(base);
    if (m) {
      let rel = m[2];
      try { rel = decodeURIComponent(rel); } catch { rel = null; }
      const hash = rel && Object.hasOwn(ASSET_HASHES, rel) ? ASSET_HASHES[rel] : null;
      if (hash) {
        const slash = rel.lastIndexOf("/"), dot = rel.lastIndexOf(".");
        const named = dot > slash + 1 ? `${rel.slice(0, dot)}-${hash}${rel.slice(dot)}` : `${rel}-${hash}`;
        out = `${m[1] ?? ""}${m[2] === rel ? named : named.split("/").map(encodeURIComponent).join("/")}${q < 0 ? "" : v.slice(q)}`;
      }
    }
  }
  if (e && k === "src" && tag === "img") e.$unhashedSrc = out !== v ? v : null;
  return out;
}

// An image's `load` and `error` (LLP 1011 §2) as HTML `<img>` fires them, once per source, the load with its `ImageLoadEvent` and the error with its message (glue.js `imageEvents`); a symbol fires neither. A tinted raster paints
// through its CSS mask, a CORS fetch, and is fetched in CORS mode itself (element_symbol.rs `image_marks`): from an origin that sends no CORS headers it fails, and a probe outside CORS mode says whether the file is there, for the message. One whose author chose another mode loads, and a CORS probe says whether its mask does. An adopted page's image may have settled before this attached.
const IMAGE_ERROR = "the image did not load", CORS_ERROR = "a tinted image from another origin needs CORS (Access-Control-Allow-Origin)", Probes = new Map(), srcOf = e => e.$why != null ? `why:${e.$why}` : e.currentSrc, verdictKey = (e, src) => `${e.$srcGen ?? 0}\0${e.getAttribute("src") ?? ""}\0${e.getAttribute("data-exact-picture") ?? ""}\0${e.getAttribute("data-app-src") ?? ""}\0${src}`; // `$why`: a package picture's refusal (pictures.js), which an image's `error` says
export function imageEvent(e, kind, f, inflight, onMount = g => g(), onEnd = () => {}) {
  let gone = false, timer = null;
  const probe = (src, cors) => { const key = `${cors}\0${src}`; return Probes.get(key) ?? (inflight.n++, Probes.set(key, new Promise(ok => { Object.assign(new Image(), cors ? { crossOrigin: "anonymous" } : {}, { onload: () => ok(true), onerror: () => ok(false) }).src = src; }).finally(() => inflight.n--)).get(key)); };
  const settle = failed => { const src = srcOf(e), key = verdictKey(e, src); if (gone || !e.isConnected || e.$appPending || (!failed && !e.getAttribute("src")) || e.hasAttribute("data-symbol-path") || e.$settled?.[kind] === key) return; const cors = e.crossOrigin === "anonymous", away = e.hasAttribute("data-exact-tinted") && e.$why == null && !/^(data|blob):/.test(src) && new URL(src, location.href).origin !== location.origin; (away && failed === cors ? probe(src, !cors) : Promise.resolve(null)).then(probed => { const ok = !failed && probed !== false; if (gone || verdictKey(e, srcOf(e)) !== key || !e.isConnected || e.$appPending || (e.$settled ??= {})[kind] === key) return; e.$settled[kind] = key; if (ok ? kind === "load" : kind === "error") ok ? f(naturalSize(e)) : f(failed && !probed ? (e.$why ?? IMAGE_ERROR) : CORS_ERROR); }); };
  const caughtUp = () => { const key = verdictKey(e, srcOf(e)); completeFailed(e).then(failed => { if (verdictKey(e, srcOf(e)) === key) settle(failed); }); };
  const ready = () => { if (!gone && !e.$appPending && e.complete && e.getAttribute("src")) caughtUp(); };
  (e.$appReady ??= new Set()).add(ready);
  onEnd(() => { gone = true; clearTimeout(timer); e.$appReady?.delete(ready); });
  e.addEventListener("load", () => settle(false)); e.addEventListener("error", () => settle(true)); onMount(() => { if (!gone && !e.$appPending && e.complete && e.getAttribute("src")) timer = setTimeout(() => !gone && !e.$appPending && e.complete && e.getAttribute("src") && caughtUp()); });
}
