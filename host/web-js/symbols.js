import { symbolSize, symbolPlaceholder, symbolMask, syncSymbolPlaceholder, symbolFit, tintPass } from "../web/symbol-geometry.js";
// Symbol images on the JS target (`image "symbol:<role>"`, LLP 1011): the
// web host's rendering (`glue.js` `refreshSymbols`) — the role's path as a
// mask in the node's `color` (LLP 1081 stage 2, as the Apple hosts draw a
// page symbol; a native face or a bar sets its own ink),
// sized by its font — in the pass over the page's pictures (image-pass.js). A
// dynamic source names a role from `table`, the plan's own strings that are
// roles, or, for one its data names (ledger diary F10), from every role,
// loaded once (`symbol-roles.js`, the build's). Imported by an app's module
// only when an image's written source is a symbol or an `app:/` file
// (below); a plan that only binds sources loads it when one first names a
// symbol or a file (image-source.js). The app fills the runtime link through symbols-link.js before this module runs.
import { rt } from "./rt-link.js";
import { loadOnce } from '../web/load-once.js';
import { Images, ScaleDown, image, template, taken, runFullRefresh, watch, sheet } from "./image-pass.js";

const { PropHooks, Hooks, inflight, journal, clock, data, onMount, onEnd } = rt;
const loads = {}, AppURLs = new Map();
Hooks.image = e => {
  const s = e.getAttribute("data-symbol-source");
  if (s?.startsWith("symbol:icon|")) draw(e, s.slice(7));
  else if (s || e.hasAttribute("data-app-src")) image(e);
  else template(e, e.getAttribute("src"), true);
};

let Table = {}, rolesReady = false;
// A role, or an icon token (LLP 1121 D10): by name, by `sf/<name>`, or the build's own form,
// `icon|sf|viewBox|path|svg`; an icon's SVG that is no template is shown as the file. An
// even-odd icon's path starts with the even-odd marker (stage 14 C2). `iconForm` is the page's
// only reader of an icon form (the module exports `symbols` alone; a source it is handed goes
// to `draw`, which hands an icon form here and looks a role's name up as written), the reading of a
// source form, exact_kernel::Icon::parse in JavaScript, held to the same cases
// (kernel/tests/fixtures/icon-forms.json): the first three bars part sf, viewBox and path, the
// rest is the svg; a path with no colon is nonzero; the even-odd marker and a path with no other
// colon is even-odd; any other colon (or too few parts) is no icon, null, which draws nothing.
const iconForm = name => {
  const f = []; let rest = name.slice(5);
  for (let i = 0; i < 3; i++) { const at = rest.indexOf("|"); if (at < 0) return null; f.push(rest.slice(0, at)); rest = rest.slice(at + 1); }
  const [, box, raw] = f, colon = raw.indexOf(":");
  let path = raw, evenOdd = 0;
  if (colon >= 0) {
    const rule = raw.slice(0, colon), d = raw.slice(colon + 1);
    if (rule !== "evenodd" || !d.trim() || d.includes(":")) return null;
    path = d; evenOdd = 1;
  }
  return [path, 1, box, path ? "" : rest, evenOdd];
};
const draw = (e, name) => {
  image(e);
  if (e.$kept) e.$kept = e.$appPending = 0;
  // A form that is no icon draws nothing: no path, viewBox or rule.
  const form = name.startsWith("icon|") ? iconForm(name) : undefined;
  const [path, flags = 0, box, file, evenOdd] = form === undefined ? (Object.hasOwn(Table, name) ? Table[name] : [""]) : form ?? ["", 0, "", "", 0];
  e.toggleAttribute("data-symbol-file", !!file);
  // A file shown as written: no path, viewBox, rule or mask of a path drawn before.
  if (file) {
    for (const a of ["data-symbol-path", "data-symbol-fill", "data-symbol-mirror", "data-symbol-viewbox", "data-symbol-nonzero", "data-symbol-evenodd"]) e.removeAttribute(a);
    e.style.removeProperty("--exact-symbol-mask"); e.symbolKey = e.symbolMask = null;
    e.src = `assets/${file}`; return;
  }
  // An adopted symbol has its path, and writing it again is a mutation the pass's observer reads.
  if (e.getAttribute("data-symbol-path") !== path) e.setAttribute("data-symbol-path", path);
  e.toggleAttribute("data-symbol-fill", !!(flags & 1)); e.toggleAttribute("data-symbol-mirror", !!(flags & 2));
  // An icon's paths are each filled nonzero under its own viewBox (`d`s joined by `;`), or
  // even-odd where its SVG says so (the mask's `fill-rule`, `refresh`).
  e.toggleAttribute("data-symbol-nonzero", (!!form || !!box) && !evenOdd);
  e.toggleAttribute("data-symbol-evenodd", (!!form || !!box) && !!evenOdd);
  if (!box) e.removeAttribute("data-symbol-viewbox"); else if (e.getAttribute("data-symbol-viewbox") !== box) e.setAttribute("data-symbol-viewbox", box);
};
function everyRole() {
  // With every role, each symbol; with none, each picture that kept another for its role, as the role's empty box.
  const drawn = every => { for (const e of Images) if (e.hasAttribute("data-symbol-source") && (every || e.$kept)) { template(e, null); draw(e, e.getAttribute("data-symbol-source").slice(7)); } runFullRefresh(); };
  inflight.n++;
  loadOnce(loads, "All", () => import("./symbol-roles.js").then(m => {
    Table = { ...m.default, ...Table };
    rolesReady = true;
    drawn(true);
  }), error => { journal.push(`t=${clock.now} symbol roles: unavailable: ${error.message}`); drawn(false); }).finally(() => inflight.n--);
}
/** The load of every role, once a source has asked for it: image-source.js's wait for a symbol lasts until it lands. */
export const roles = () => loads.All;
/** `table`: role → [path, filled], for sources a binding names; `tints`: the sheet's tinted classes, where the app
 * imports this module (image-pass.js `sheet`; one that loads it has told `rasters`). Answers the refresh of every
 * image it keeps. */
export function symbols(table, tints) {
  if (tints) sheet(tints);
  Table = table;
  AppURLs.clear();
  if (typeof document === "undefined") return;
  // A hook before this one (pictures.js: a package's scheme) takes its sources first.
  const prior = PropHooks.src;
  PropHooks.src = (e, v) => {
    // Drop any previous symbol or app:/ rendering before delegating (including to
    // pictures.js) so a late app-file reply or old symbol mask cannot paint over it.
    if (!v?.startsWith("symbol:")) unsymbol(e);
    if (e.localName === "img" && e.$app && !v?.startsWith("app:/")) { e.$appUnwatch?.(); e.$appUnwatch = null; e.$app = null; e.$appPending = 0; e.$appSeq = (e.$appSeq ?? 0) + 1; e.removeAttribute("data-app-src"); }
    if (prior?.(e, v)) { template(e, null); return true; }
    if (e.localName === "img" && v?.startsWith("app:/")) { appSource(e, v); return true; }
    // A `data:` source past its bound shows nothing, as on every host (LLP 1011 §2; exact_raster::MAX_DATA_URL_BYTES).
    if (e.localName === "img" && v?.startsWith("data:") && v.length > DATA_LIMIT) { journal.push(`t=${clock.now} image refused: a data: source is over ${DATA_LIMIT} bytes`); e.removeAttribute("src"); return true; }
    if (e.localName !== "img" || !v?.startsWith("symbol:")) { template(e, v); return false; }
    const known = Object.hasOwn(Table, v.slice(7)) || v.startsWith("symbol:icon|");
    if (!known && !loads.All) everyRole();
    e.$unsymbol = () => unsymbol(e);
    // Until every role is here, a role the table has not got keeps what its picture shows: the marks a renderer gave
    // this source, drawn from every role, or the picture before it, a file or another symbol, which `everyRole`
    // draws over in one step. That file is its source no longer, so its `load` and `error` are unsaid (elements.js
    // `settle`, by `$appPending`) until it is the source again (`unsymbol`). A picture that showed nothing is the
    // role's empty box.
    const src = e.getAttribute("src"), same = e.getAttribute("data-symbol-source") === v;
    if (!known && !rolesReady && (same || e.getAttribute("data-symbol-path") || (src && src !== e.symbolPlaceholder))) { if (!same) { e.setAttribute("data-symbol-source", v); e.$kept = 1; } image(e); if (e.$kept) e.$appPending = -1; }
    else { template(e, null); e.setAttribute("data-symbol-source", v); draw(e, v.slice(7)); }
    // Decorative unless its author named it (`alt`, `aria-label`), as the template writes it.
    if (!e.getAttribute("alt")) e.alt = "";
    return true;
  };
  return watch(refresh);
}
function unsymbol(e) {
  if (!e.hasAttribute?.("data-symbol-source") && !e.hasAttribute?.("data-symbol-path")) return;
  for (const a of ["data-symbol-path", "data-symbol-fill", "data-symbol-mirror", "data-symbol-source", "data-symbol-viewbox", "data-symbol-nonzero", "data-symbol-evenodd", "data-symbol-file"]) e.removeAttribute(a);
  e.style.removeProperty("--exact-symbol-mask"); e.style.removeProperty("--exact-symbol-fit"); e.style.removeProperty("--exact-symbol-position");
  // A file kept while a role waited for every role may be the source again, loaded meanwhile with its `load` unsaid
  // (elements.js `ready`). `$kept` and not `$appPending`, which the end of the source's effect has cleared.
  if (e.$kept) { e.$kept = e.$appPending = 0; queueMicrotask(() => e.$appReady?.forEach(ready => ready())); }
  if (e.getAttribute("src") === e.symbolPlaceholder) e.removeAttribute("src");
  e.symbolKey = e.symbolMask = e.symbolPlaceholder = e.symbolRefusal = null;
}
// An `app:/` source (LLP 1069.002 D7): the app's own file — a picked one, or
// one its data module kept in `app:/data` — shown as an object URL by the web
// host's picker glue (`appURL`), as on the wasm host; counted in flight, so
// `clock settle` waits for it. A literal source arrives as `data-app-src`.

const DATA_LIMIT = 1024 * 1024;
function appSource(e, v) {
  image(e);
  const changed = e.$app !== v;
  const unwatch = () => { e.$appUnwatch?.(); e.$appUnwatch = null; };
  e.$app = v;
  const seq = (e.$appSeq = (e.$appSeq ?? 0) + 1);
  if (e.getAttribute("data-app-src") !== v) e.setAttribute("data-app-src", v);
  if (changed) {
    unwatch();
    e.removeAttribute("src");
    template(e, null);
    e.$settled = null;
    e.$why = null;
  }
  onEnd?.(() => { if (e.$appSeq === seq) unwatch(); });
  onMount(() => {
    if (e.$appSeq !== seq || e.$app !== v) return;
    const appId = data.appId;
    const key = `${appId ?? ""}\0${v}`;
    const cached = globalThis.exact?.appURLCached ? globalThis.exact.appURLCached(v) : AppURLs.get(key);
    if (cached && e.getAttribute("src") !== cached) {
      e.$appPending = seq;
      e.setAttribute("src", cached);
      template(e, cached);
    }
    const apply = url => {
      if (url) AppURLs.set(key, url);
      else AppURLs.delete(key);
      const next = url || null;
      if (e.getAttribute("src") !== next) {
        if (next) e.setAttribute("src", next); else e.removeAttribute("src");
        template(e, next);
        taken();
      }
    };
    inflight.n++;
    (loadOnce(loads, "Files", () => import(new URL("./picker-glue.js", import.meta.url).href).then(() => globalThis.exact.appURL)))
      .then(appURL => appURL(v, appId))
      .then(url => {
        const current = globalThis.exact?.watchAppURL ? (globalThis.exact.appURLCached?.(v) ?? "") : url;
        const next = current || null;
        if (e.$appSeq !== seq || e.$app !== v) {
          if (current) AppURLs.set(key, current);
          else AppURLs.delete(key);
          return;
        }
        const confirmed = e.$appPending === seq && next && e.getAttribute("src") === next;
        if (e.$appPending === seq) e.$appPending = 0;
        if (e.getAttribute("src") !== next) {
          apply(current);
        } else {
          if (current) AppURLs.set(key, current);
          else AppURLs.delete(key);
          if (confirmed && e.$appReady) for (const fn of e.$appReady) fn();
        }
        unwatch();
        if (globalThis.exact?.watchAppURL && e.isConnected) {
          const stop = globalThis.exact.watchAppURL(v, updated => {
            if (e.$appSeq !== seq || e.$app !== v || !e.isConnected) {
              stop();
              if (e.$appUnwatch === stop) e.$appUnwatch = null;
              return;
            }
            apply(updated);
          });
          e.$appUnwatch = stop;
        }
      })
      .catch(() => { if (e.$appPending === seq) e.$appPending = 0; })
      .finally(() => inflight.n--);
  }, (e.$appMountKey ??= {}));
}
function refresh(targets, later) {
  if (typeof window === "undefined" || globalThis.__exactRender) return; // the render host's document answers no query and computes no style; the page's glue sizes its symbols
  const symbols = [], rasters = [];
  for (const el of targets ?? Images) {
    if (!el.isConnected) continue;
    if (el.$app === undefined && el.hasAttribute("data-app-src")) appSource(el, el.getAttribute("data-app-src"));
    if (el.hasAttribute("data-symbol-source") && !el.getAttribute("data-symbol-path") && !el.hasAttribute("data-symbol-file")) {
      const role = el.getAttribute("data-symbol-source").slice(7);
      if (Object.hasOwn(Table, role)) draw(el, role);
    }
    if (el.hasAttribute("data-symbol-path")) symbols.push(el);
    else if (el.$template) rasters.push(el);
  }
  // Batch reads before writes; computed styles are live, so keep only scalar values.
  const titles = symbols.flatMap(el => {
    const title = el.parentElement?.matches("button[data-button-style]") && el.parentElement.querySelector(":scope > [data-exact-text]"); if (!title) return [];
    const own = getComputedStyle(el), font = getComputedStyle(title), style = { color: font.color };
    for (const [axis, prop] of [["size", "fontSize"], ["weight", "fontWeight"]]) if (own.getPropertyValue(`--exact-symbol-${axis}-authored`).trim() !== "1") style[prop] = font[prop];
    return [[el, style]]; });
  for (const [el, style] of titles) Object.assign(el.style, style);
  const configs = symbols.map(el => { const cs = getComputedStyle(el);
    return { el, point: parseFloat(cs.fontSize) * (parseFloat(cs.getPropertyValue("--exact-symbol-scale")) || 1), weight: Number(cs.fontWeight), objectFit: cs.objectFit, position: cs.objectPosition || "50% 50%", rtl: cs.direction === "rtl" }; });
  for (const { el, point, weight, rtl } of configs) {
    const path = el.getAttribute("data-symbol-path"), filled = el.hasAttribute("data-symbol-fill"), nonzero = el.hasAttribute("data-symbol-nonzero"), mirror = rtl && el.hasAttribute("data-symbol-mirror"), box = el.getAttribute("data-symbol-viewbox") || "0 0 24 24", source = el.getAttribute("data-symbol-source"), key = `${path}:${filled}:${point}:${weight}:${box}:${nonzero}:${mirror}:${source}`;
    // As the web host says it (glue.js `refreshSymbols`), once every role is here.
    if (!path && rolesReady && !source?.startsWith("symbol:sf/") && source !== "symbol:" && el.symbolRefusal !== source) {
      journal.push(`t=${clock.now} image ${source} refused: unknown symbol role`); el.symbolRefusal = source;
    }
    if (el.symbolKey !== key) {
      el.symbolKey = key;
      const [width, height] = symbolSize(box, point, source);
      el.symbolMask = symbolMask(path, filled, nonzero, box, width, height, weight, mirror);
      el.symbolPlaceholder = symbolPlaceholder(width, height);
    }
    syncSymbolPlaceholder(el, refresh);
    el.style.setProperty("--exact-symbol-mask", el.symbolMask);
  }
  // Sources can set intrinsic size synchronously; percentage padding must resolve against the resulting layout.
  const fits = configs.map(({ el, point, objectFit, position }) => {
    if (objectFit === "scale-down") ScaleDown.add(el); else ScaleDown.delete(el);
    return [el, symbolFit(el,
      ...symbolSize(el.getAttribute("data-symbol-viewbox") || "0 0 24 24", point, el.getAttribute("data-symbol-source")), objectFit), position];
  });
  for (const [el, fit, position] of fits) { el.style.setProperty("--exact-symbol-fit", fit); el.style.setProperty("--exact-symbol-position", position); }
  // A symbol's new intrinsic size can change the space its raster siblings have.
  if (!later?.(rasters)) tintPass(rasters, ScaleDown);
  // Discard style writes made by refresh() itself so syncSymbolPlaceholder refits do not self-trigger.
  taken();
}
