// Location serialization shared by the web hosts (LLP 1038 §3 and D7).
const HEX = "0123456789ABCDEF";
let utf8;
const encodeUtf8 = (s) => (utf8 ??= new TextEncoder()).encode(s);
export const enc = (s, esc) => { let o = ""; for (const b of encodeUtf8(s)) o += esc(b) ? "%" + HEX[b >> 4] + HEX[b & 15] : String.fromCharCode(b); return o; };
export const dec = (s, plus) => { const out = []; for (let i = 0; i < s.length; i++) { const c = s.charCodeAt(i); if (c === 37 && /^[0-9a-f]{2}$/i.test(s.substr(i + 1, 2))) { out.push(parseInt(s.substr(i + 1, 2), 16)); i += 2; } else if (plus && c === 43) out.push(32); else out.push(...encodeUtf8(s[i])); } return new TextDecoder("utf-8", { ignoreBOM: true }).decode(new Uint8Array(out)); };
// Scan inward to keep long runs of interior spaces linear.
export function cleanURL(s) {
  let start = 0;
  let end = s.length;
  while (start < end && s.charCodeAt(start) <= 0x20) start++;
  while (end > start && s.charCodeAt(end - 1) <= 0x20) end--;
  return s.slice(start, end).replace(/[\t\n\r]/g, "");
}
/** `canonical` (route/src/location.rs): path and query, dot segments resolved, escaped. */
export function canonical(location) {
  let input = cleanURL(location[0] === "/" ? location : "/" + location).split("#")[0];
  let [path, ...q] = input.split("?"); const query = q.join("?");
  path = path.replace(/\\/g, "/").replace(/^\//, "");
  const segs = [], parts = path.split("/");
  parts.forEach((seg, i) => {
    const d = seg.toLowerCase(), last = i === parts.length - 1;
    if (d === "." || d === "%2e") { if (last) segs.push(""); }
    else if (["..", ".%2e", "%2e.", "%2e%2e"].includes(d)) { segs.pop(); if (last) segs.push(""); }
    else segs.push(enc(seg, b => b < 0x21 || b > 0x7e || '"#<>?^`{}|'.includes(String.fromCharCode(b))));
  });
  return "/" + segs.join("/") + (query ? "?" + enc(query, b => b < 0x21 || b > 0x7e || "\"#<>'".includes(String.fromCharCode(b))) : "");
}
/** `fragment_of` (route/src/location.rs): what follows the first `#`, the fragment percent-encode set applied (LLP 1153 D5). */
export const fragmentOf = location => { const s = cleanURL(location), at = s.indexOf("#"); return at < 0 ? "" : enc(s.slice(at + 1), b => b < 0x21 || b > 0x7e || '"<>`'.includes(String.fromCharCode(b))); };
/** `location_of` (route/src/location.rs): an incoming URL uses the router's path serializer, its fragment kept. */
export function locationOf(href) {
  const input = cleanURL(href), scheme = /^([A-Za-z][A-Za-z0-9+.-]*):([\s\S]*)$/.exec(input), fragment = fragmentOf(input), hash = fragment ? "#" + fragment : "";
  if (!scheme) return canonical(input) + hash;
  if (!/^https?$/i.test(scheme[1])) {
    // An empty authority adds no segment. A leading backslash is a slash, as path_query folds it.
    const path = scheme[2].replace(/^\/\//, '').replace(/^\\/, '/');
    return canonical(path[0] === '/' ? path : '/' + path) + hash;
  }
  const after = scheme[2].replace(/^[/\\]+/, ''), end = after.search(/[/\\?#]/);
  // A leading backslash folds to `/` first, as path_query folds before it strips one `/`.
  const rest = end < 0 ? '' : after.slice(end);
  return canonical(rest[0] === '\\' ? '/' + rest.slice(1) : rest) + hash;
}
/** Mount an app-relative location. Always add the prefix: a route may itself start with the base's name. */
export const withBase = (location, base = "/") => base === "/" ? location : base.slice(0, -1) + location;

/** Mount app-relative paths. Leave fragment and query references for `writeLinkHref` to resolve against the page. */
export function mountedHref(value, base = "/") {
  if (value == null) return value;
  const href = cleanURL(value);
  if (href === '' || /^[?#]|^[a-z][a-z0-9+.-]*:|^\/\//i.test(href)) return base === "/" ? value : href;
  if (base === "/" && /^[/\\]/.test(href)) return value;
  const path = withBase(canonical(href), base), fragment = fragmentOf(href);
  // A path starting with two slashes would be read as an authority.
  return (path.startsWith("//") ? "/." + path : path) + (fragment ? '#' + fragment : '');
}

const HREF_BASE = typeof EXACT_HREF_BASE === "string" ? EXACT_HREF_BASE : "/";
export const linkHref = value => mountedHref(value, HREF_BASE);

const pageReference = href => href[0] === "#" || href[0] === "?";
const HREF = "data-exact-href";
export const htmlAnchor = el => el.localName === "a" && (el.namespaceURI == null || el.namespaceURI === "http://www.w3.org/1999/xhtml");
const pageAuthoredHref = el => el.getAttribute(HREF);
export const authoredHref = el => pageAuthoredHref(el) ?? el.getAttribute("href");

// URL.search omits an empty query, which still belongs to the document's URL.
export function webPathQuery({ pathname, search, href }) {
  return pathname + (search || (href.split("#", 1)[0].endsWith("?") ? "?" : ""));
}

// LLP 1007 §4: the base is for files. A leading pair of slashes in a path
// must survive writing that path back to an attribute without naming a host.
export function pageHref(href, path, origin) {
  const resolved = new URL(href, origin + path).href.slice(origin.length);
  return resolved.startsWith("//") ? "/." + resolved : resolved;
}

export function linkDestination(link, shown) {
  const href = cleanURL(pageAuthoredHref(link) ?? "");
  try {
    return new URL(shown?.startsWith("/") && location.origin !== "null" && pageReference(href)
      ? pageHref(href, shown.split("#")[0], location.origin) : link.href, location.href);
  } catch {
    return null;
  }
}

function setHref(el, href) {
  if (el.getAttribute("href") === href) return;
  if (href == null) el.removeAttribute("href");
  else el.setAttribute("href", href);
}

export function refreshLinkHref(link) {
  if (!htmlAnchor(link)) return;
  const authored = pageAuthoredHref(link);
  if (authored !== null) writeLinkHref(link, authored);
}

export function refreshLinkHrefs(root) {
  for (const link of root.querySelectorAll(`a[${HREF}]`)) refreshLinkHref(link);
}

let address;
/** A prepared subtree can miss an address change while it is off-document. */
export function refreshPreparedLinkHrefs(root) {
  if (address !== undefined) refreshLinkHrefs(root);
}

function refreshPageHrefs() {
  const path = webPathQuery(location);
  if (address === path) return;
  address = path;
  refreshLinkHrefs(document);
}

function watchPageHrefs() {
  if (address !== undefined || globalThis.__exactRender || !globalThis.history) return;
  address = webPathQuery(location);
  addEventListener("popstate", refreshPageHrefs, true);
  if (globalThis.navigation?.currentEntry) globalThis.navigation.addEventListener("currententrychange", refreshPageHrefs);
  else for (const method of ["pushState", "replaceState"]) {
    const owner = Object.hasOwn(history, method) ? history : Object.getPrototypeOf(history);
    const descriptor = Object.getOwnPropertyDescriptor(owner, method);
    if (!descriptor?.writable || typeof descriptor.value !== "function") continue;
    const original = descriptor.value;
    const wrapped = function (...args) {
      const result = original.apply(this, args);
      if (this === history) refreshPageHrefs();
      return result;
    };
    Object.defineProperty(owner, method, { ...descriptor, value: wrapped });
  }
}

export function writeLinkHref(el, authored, written = authored) {
  const href = authored == null ? "" : cleanURL(authored);
  if (pageReference(href)) {
    if (pageAuthoredHref(el) !== authored) el.setAttribute(HREF, authored);
    const { pathname, origin } = location;
    written = pathname.startsWith("/") && origin !== "null" ? pageHref(href, webPathQuery(location), origin) : authored;
    watchPageHrefs();
  } else {
    if (el.hasAttribute(HREF)) el.removeAttribute(HREF);
    if (written != null && /^https?:(?![/\\]{2})/i.test(href) && globalThis.document?.baseURI && !navigableURL(written)) {
      written = null;
    }
  }
  setHref(el, written);
}
/** A different or unknown HTTP(S) scheme also turns a slashless path into an authority. */
export function leavesApp(href, protocol = globalThis.location?.protocol) {
  const [, scheme, rest] = /^(https?:)?([\s\S]*)$/i.exec(cleanURL(href ?? ""));
  return /^[/\\]{2}/.test(rest) || !!(scheme && (!protocol || scheme.toLowerCase() !== protocol.toLowerCase()) && /^[/\\]*[^/\\?#]/.test(rest));
}

// Use the browser URL parser to normalize schemes, including hidden whitespace, for every navigable URL.
// openURL also permits declared external schemes, excluding schemes that execute or read page content.
export const declaredScheme = (protocol) => !/^(javascript|vbscript|data|file|filesystem|blob|about|view-source|jar|intent|content):$/.test(protocol) && (globalThis.exact?.openSchemes ?? []).includes(protocol.slice(0, -1));
export function navigableURL(href, base = document.baseURI) {
  try {
    const url = new URL(href, base);
    return [
      "http:",
      "https:",
      "mailto:",
      "tel:"
    ].includes(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}
/** Opens the absolute `href` in a new tab for openURL; false when it did not ask the browser to.
 * `noopener,noreferrer` gives the new page no handle on the app, no `Referer` and no copy of its `sessionStorage`,
 * and makes `window.open` return null whether or not a window opened (HTML's window open steps), so the browser's
 * answer cannot be read. Its pop-up blocker opens one only inside a press's transient activation, so an open whose
 * outcome is `answered` is tried only inside one: outside, the answer would be a guess. Unanswered, the browser
 * decides, and can offer the person the window it blocked. A browser without `navigator.userActivation` is always asked. */
export function openBlank(href, answered, say) {
  if (answered && navigator.userActivation && !navigator.userActivation.isActive) {
    say(`openURL refused: ${new URL(href).protocol} outside a press; a browser's pop-up blocker opens no window there, and a noopener open cannot say whether it did`);
    return false;
  }
  window.open(href, "_blank", "noopener,noreferrer");
  return true;
}
export const navigates = (el, name) => name === "href" || name === "src" && el.localName === "iframe";
// A present sandbox without `allow-same-origin` gives an opaque origin; tokens use ASCII whitespace and ignore case.
export const opaqueSandbox = (sandbox) => sandbox != null && !sandbox.toLowerCase().split(/[\t\n\f\r ]+/).includes("allow-same-origin");
export function dataURL(src, base = document.baseURI) {
  try {
    return src != null && new URL(src, base).protocol === "data:";
  } catch {
    return false;
  }
}
/** Whether an iframe in `sandbox` shows `src`: a `navigableURL`, or a `data:`
* document in an opaque sandbox, whose script cannot reach this page (LLP 1020 §10). */
export const frameURL = (src, sandbox, base = document.baseURI) => navigableURL(src, base) !== null || opaqueSandbox(sandbox) && dataURL(src, base);
export const pageGivenFiles = (src, base = document.baseURI) => {
  try {
    const url = new URL(src, base);
    return url.origin === new URL(base).origin && /[?&][^&=]*=app(:|%3a)/i.test(url.search);
  } catch {
    return false;
  }
};
// a frame source that may give its page app files (LLP 1020.001 D7), read as the URL parser reads it: a page of the app's own origin whose query has a value beginning `app:`; picker-glue.js decides which pages are given which files
/** A refused URL is never written: a link loses its `href`, an iframe shows about:blank. */
export function refuseURL(el, name, value) {
  console.warn(`exact: refused ${name} ${JSON.stringify(String(value).slice(0, 80))}: only http, https, mailto and tel navigate${name === "src" ? ", and data: in a sandbox without allow-same-origin" : ""}`);
  if (name === "src") {
    el.setAttribute("src", "about:blank");
  } else {
    el.removeAttribute(name);
  }
}
// An iframe guest's origin as authored when its `src` or `sandbox` was committed (an opaque
// sandbox posts as "null"), which a `message` from it must match. The authored document owns
// the channel: a later load revokes it until the app commits a new source.
const iframeOrigins = new WeakMap();
export function commitGuestOrigin(el) {
  const src = el.getAttribute("src"), sandbox = el.getAttribute("sandbox"), previous = iframeOrigins.get(el);
  if (previous?.src === src && previous?.sandbox === sandbox) {
    return;
  }
  if (previous) {
    el.removeEventListener("load", previous.loaded);
  }
  const opaque = opaqueSandbox(sandbox);
  let origin = null;
  if (!opaque) {
    try {
      origin = !src || src === "about:blank" ? location.origin : new URL(src, document.baseURI).origin;
    } catch {}
    if (origin === "null") {
      origin = null;
    }
  }
  const state = {
    src,
    sandbox,
    origin,
    opaque,
    committed: false,
    revoked: false
  };
  state.loaded = () => {
    if (iframeOrigins.get(el) !== state) {
      return;
    }
    if (state.committed && !state.revoked) {
      state.revoked = true;
      if (!el.hasAttribute("partition")) el.dispatchEvent(new Event("close"));
    }
    state.committed = true;
  };
  iframeOrigins.set(el, state);
  el.exactFrameChannel = state;
  el.addEventListener("load", state.loaded);
}
export function guestMessageAuthorized(el, eventOrigin) {
  const state = iframeOrigins.get(el);
  return Boolean(state && !state.revoked && (state.opaque ? eventOrigin === "null" : eventOrigin === state.origin));
}
