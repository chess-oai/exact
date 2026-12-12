// Verified https links (LLP 1038 D8, amended 2026-11-15 & 2026-12-02): whether an app's web addresses open the
// installed app is declared in Web App Manifest vocabulary (`handle_links`, `scope`, `scope_extensions`), optionally
// refined per origin by `link_scopes`, or paired with raw platform lists (`host.ios.associatedDomains`,
// `host.android.appLinks`). Nothing here reads a file: the manifest is the input, so web, Apple and Android derive
// the same claims.

/** Exact's own paths (the web's sign-in callback page, `host/web/build.mjs`): never claimed, so a sign-in that returns
 * there in a browser stays in the browser. */
import { withBase } from '../host/web-js/route-pattern.js';

export const EXACT_PATHS = '/.exact/';

/** The path of the web's sign-in callback page on the app's origin: `host.web.authCallback`, else Exact's own. */
export const WEB_AUTH_CALLBACK = `${EXACT_PATHS}auth/callback`;
export const authCallbackPath = (manifest) => manifest?.host?.web?.authCallback ?? WEB_AUTH_CALLBACK;
/** Whether `route` is the callback page at `callback` or its script beside it. */
export const callbackRoute = (route, callback) => route === callback || route === `${callback}.js`;
/** What a claim on the app's own origin leaves to the browser: Exact's paths under `base`, and a moved callback page
 * with its script. */
export const ownPaths = (manifest, base = '/') => {
  const page = authCallbackPath(manifest);
  return [withBase(EXACT_PATHS, base), ...(page === WEB_AUTH_CALLBACK ? [] : [page, `${page}.js`])];
};
/** `text`'s origin as the URL Standard serializes it (`:443` dropped, any other port kept), or null. */
const originOf = (text) => { try { return new URL(text).origin; } catch { return null; } };

/** A web popup return must stay in the browser, including its percent-encoded spellings: Exact's path, and on
 * `app.origin` the manifest's `host.web.authCallback`, which a deployed web app grants as its `auth.callback`. */
export const webAuthCallback = (url, manifest) => {
  let path;
  try { path = decodeURIComponent(url.pathname); } catch { return false; } // a malformed escape names no page
  if (url.protocol !== 'https:') return false;
  const own = manifest?.app?.origin && originOf(manifest.app.origin);
  return path.endsWith(WEB_AUTH_CALLBACK) || (!!own && url.origin === own && path === authCallbackPath(manifest));
};

/** The callbacks Android registers: private schemes and native HTTPS endpoints, without HTTP loopback or web popup returns. */
export const androidAuthCallbacks = (callbacks, manifest) => [...new Set(callbacks.filter(callback => {
  const url = new URL(callback);
  return url.protocol !== 'http:' && !webAuthCallback(url, manifest);
}))];

/** `text` as an origin a claim may name, or why it cannot be one. The URL Standard's parser serializes it: the host
 * lower-cased and written as A-labels, `:443` dropped. Another port is refused: Apple's entitlement is
 * `<service>:<fully qualified domain>` (Apple, "Associated Domains Entitlement") and Android fetches `assetlinks.json`
 * from the host itself. */
export function claimedOrigin(text) {
  let url;
  try { url = new URL(text); } catch { return { problem: 'is not a URL' }; }
  if (url.protocol !== 'https:') return { problem: 'is not https' };
  if (url.hostname.includes('*')) return { problem: 'is a wildcard origin, which scope_extensions does not have; claim every subdomain on Apple with applinks:*.<domain> in host.ios.associatedDomains' };
  if (url.port) return { problem: `names port ${url.port}: Apple's applinks: has no port and Android verifies the host itself` };
  if (url.username || url.password || url.pathname !== '/' || /[?#]/.test(text)) return { problem: 'carries a path, query, fragment or user: name the origin alone' };
  return { origin: url.origin, host: url.hostname };
}

const DNS_LABEL = /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/;

/** `text` as a concrete bare hostname for `host.android.appLinks` and `host.android.webCredentials`,
 * normalized through `claimedOrigin` and checked for valid DNS A-labels. */
export function claimedHost(text) {
  if (typeof text !== 'string' || !text.trim()) return { problem: 'is not a hostname' };
  if (/[\x00-\x1f\x7f]/.test(text)) return { problem: 'contains control characters' };
  if (/:\/\//.test(text)) return { problem: 'includes a scheme; name the hostname alone' };
  if (/[/?#@:\s\\'%"]/.test(text)) return { problem: 'is not a bare hostname (no path, port, user, query, quote, percent-escape or whitespace)' };
  if (text.includes('*')) return { problem: 'is a wildcard host; name each concrete host' };
  if (text.startsWith('.') || text.endsWith('.') || text.includes('..')) return { problem: 'is not a valid DNS hostname' };
  const parsed = claimedOrigin(`https://${text}`);
  if (parsed.problem) return { problem: `is not a valid hostname (${parsed.problem})` };
  if (/^\d+(?:\.\d+){3}$/.test(parsed.host) && text !== parsed.host) {
    return { problem: 'is not a canonical IPv4 address' };
  }
  if (parsed.host.length > 253 || parsed.host.split('.').some((label) => !DNS_LABEL.test(label))) {
    return { problem: 'is not a valid DNS hostname' };
  }
  return parsed;
}

/** The manifest's default `scope`: `start_url` resolved against `.`, its file name, query and fragment removed. */
export const defaultScope = (startUrl = '/') => new URL('.', new URL(startUrl, 'https://scope.invalid')).pathname;

/** The `scope` the app's claim on `app.origin` is narrowed to: as declared, else the default. */
export const effectiveScope = (manifest) => manifest.scope ?? defaultScope(manifest.start_url);

/** The manifest's processed `id` (Web App Manifest, "Processing the id member"): `id` resolved against `start_url`'s
 * origin, or `start_url` when there is none, without its fragment. Null without `app.origin`, which `start_url` is
 * resolved against. */
export function processedId(manifest) {
  const origin = manifest.app?.origin && claimedOrigin(manifest.app.origin).origin;
  if (!origin) return null;
  const start = new URL(manifest.start_url ?? '/', origin);
  const id = manifest.id === undefined ? start : new URL(manifest.id, start.origin);
  id.hash = '';
  return id.href;
}

/** The base app's identities, which the association files name whatever variant a build is for (LLP 1030.008 D8). */
export function baseIdentity(manifest) {
  const id = manifest.app.id, base = manifest.variant?.base ?? id, suffix = id.slice(base.length);
  const unsuffix = (value) => suffix && value?.endsWith(suffix) ? value.slice(0, -suffix.length) : value;
  const android = manifest.host?.android?.id ? unsuffix(manifest.host.android.id) : base;
  // A variant's clip id is its id followed by the base clip id's remainder (`resolveVariant`).
  const clipId = manifest.host?.ios?.appClip?.id, clip = !manifest.host?.ios?.appClip ? null : clipId ? base + clipId.slice(id.length) : `${base}.Clip`;
  return { appId: base, androidPackage: android.replaceAll('-', '_'), clipId: clip };
}

/** The raw Apple list, `host.ios.associatedDomains`, for what has no web name. */
export const rawAppleDomains = (manifest) => Array.isArray(manifest.host?.ios?.associatedDomains) ? manifest.host.ios.associatedDomains : [];

const ANDROID_INT32_MAX = 2147483647;
const ANDROID_PATTERN_MAX_STORAGE = 2048;

/** Match a parsed Android `PATTERN_ADVANCED_GLOB` token list greedily without backtracking (AOSP `PatternMatcher`). */
function matchAdvancedGlob(tokens, text) {
  let pos = 0;
  for (const token of tokens) {
    let matched = 0;
    while (pos < text.length && matched < token.max) {
      const ch = text[pos];
      let ok = false;
      if (token.kind === 'any') ok = true;
      else if (token.kind === 'lit') ok = ch === token.ch;
      else {
        let inSet = token.singles.has(ch);
        if (!inSet) {
          for (const [lo, hi] of token.ranges) {
            if (ch >= lo && ch <= hi) { inSet = true; break; }
          }
        }
        ok = token.neg ? !inSet : inSet;
      }
      if (!ok) break;
      pos++;
      matched++;
    }
    if (matched < token.min) return false;
  }
  return pos === text.length;
}

/** Whether parsed `PATTERN_ADVANCED_GLOB` tokens contain a literal `.` or `..` path segment. */
function hasLiteralDotSegment(tokens) {
  const segments = [[]];
  for (const t of tokens) {
    if (t.max === 0) continue;
    if (t.kind === 'lit' && t.ch === '/' && t.min === 1 && t.max === 1) segments.push([]);
    else segments[segments.length - 1].push(t);
  }
  return segments.some((seg) => {
    if (!seg.length || !seg.every((t) => t.kind === 'lit' && t.ch === '.')) return false;
    const min = seg.reduce((s, t) => s + t.min, 0);
    const max = seg.reduce((s, t) => s + t.max, 0);
    return min <= 2 && max >= 1;
  });
}

/** Parse an Android `PATTERN_ADVANCED_GLOB` path pattern (API 26+, `PatternMatcher.PATTERN_ADVANCED_GLOB`) into
 * greedy non-backtracking tokens and its guaranteed leading literal prefix, or `{ problem }`. */
function parseAdvancedPattern(pattern) {
  if (/[\x00-\x1f\x7f]/.test(pattern)) return { problem: 'contains control characters' };
  if (!/^\/(?!\/)/.test(pattern) || /[?#\s]/.test(pattern)) {
    return { problem: 'is not an absolute path pattern (one leading /, no query, fragment or whitespace)' };
  }
  if (pattern.includes('//')) return { problem: 'contains an empty path segment ("//")' };
  if (pattern.includes('%')) return { problem: 'contains %; write the decoded path without percent-encoding' };
  const tokens = [];
  let canQuantify = false;
  for (let i = 0; i < pattern.length; i++) {
    const c = pattern[i];
    if (c === '\\') {
      if (i + 1 >= pattern.length) return { problem: 'ends with an unescaped backslash' };
      tokens.push({ kind: 'lit', ch: pattern[++i], min: 1, max: 1 });
      canQuantify = true;
    } else if (c === '[') {
      let j = i + 1, neg = false;
      if (j < pattern.length && pattern[j] === '^') { neg = true; j++; }
      const rawItems = [];
      while (j < pattern.length && pattern[j] !== ']') {
        if (pattern[j] === '\\') {
          if (j + 1 >= pattern.length) return { problem: 'has an unescaped backslash inside [...]' };
          rawItems.push({ ch: pattern[++j], escaped: true });
        } else if (pattern[j] === '[') {
          return { problem: 'contains an unescaped "[" inside [...]' };
        } else {
          rawItems.push({ ch: pattern[j], escaped: false });
        }
        j++;
      }
      if (j >= pattern.length) return { problem: 'has an unclosed "["' };
      if (!rawItems.length) return { problem: 'has an empty character class' };
      const singles = new Set(), ranges = [];
      let classPairs = 0;
      for (let k = 0; k < rawItems.length; k++) {
        if (k + 2 < rawItems.length && !rawItems[k + 1].escaped && rawItems[k + 1].ch === '-') {
          const lo = rawItems[k].ch, hi = rawItems[k + 2].ch;
          if (lo > hi) return { problem: `has an inverted character range "${lo}-${hi}"` };
          ranges.push([lo, hi]);
          classPairs++;
          k += 2;
        } else {
          singles.add(rawItems[k].ch);
          classPairs++;
        }
      }
      tokens.push({ kind: 'set', neg, singles, ranges, classPairs, min: 1, max: 1, quant: null });
      i = j;
      canQuantify = true;
    } else if (c === ']' || c === '}') {
      return { problem: `contains an unmatched "${c}"` };
    } else if (c === '.') {
      tokens.push({ kind: 'any', min: 1, max: 1, quant: null });
      canQuantify = true;
    } else if (c === '*' || c === '+') {
      if (!canQuantify) return { problem: `has an unexpected "${c}" quantifier` };
      const last = tokens[tokens.length - 1];
      last.min = c === '*' ? 0 : 1;
      last.max = Infinity;
      last.quant = 'op';
      canQuantify = false;
    } else if (c === '{') {
      if (!canQuantify) return { problem: 'has an unexpected "{" quantifier' };
      const end = pattern.indexOf('}', i + 1);
      if (end < 0) return { problem: 'has an unclosed "{"' };
      const body = pattern.slice(i + 1, end);
      const match = /^(\d+)(?:,(\d*))?$/.exec(body);
      if (!match) return { problem: `has an invalid "{${body}}" quantifier` };
      const open = match[2] === '';
      const min = Number(match[1]);
      const max = match[2] === undefined ? min : open ? Infinity : Number(match[2]);
      if (!Number.isFinite(min) || min > ANDROID_INT32_MAX || (!open && (!Number.isFinite(max) || max > ANDROID_INT32_MAX))) {
        return { problem: `has a "{${body}}" quantifier exceeding Android's 32-bit integer limit (${ANDROID_INT32_MAX})` };
      }
      if (max < min) return { problem: `has an inverted "{${body}}" quantifier` };
      const last = tokens[tokens.length - 1];
      last.min = min;
      last.max = max;
      last.quant = 'range';
      i = end;
      canQuantify = false;
    } else {
      tokens.push({ kind: 'lit', ch: c, min: 1, max: 1, quant: null });
      canQuantify = true;
    }
  }
  // AOSP PatternMatcher.parseAndVerifyAdvancedPattern checks `it > MAX_PATTERN_STORAGE - 3` (2045) before each
  // iteration and emits no trailing EOS token, so the maximum accepted compiled length is MAX_PATTERN_STORAGE - 2 (2046).
  let storage = 0;
  for (const t of tokens) {
    storage += t.kind === 'set' ? 2 + 2 * t.classPairs : 1;
    if (t.quant === 'op') storage += 1;
    else if (t.quant === 'range') storage += 4;
    if (storage > ANDROID_PATTERN_MAX_STORAGE - 2) {
      return { problem: `exceeds Android's PatternMatcher buffer limit (${ANDROID_PATTERN_MAX_STORAGE})` };
    }
  }
  if (hasLiteralDotSegment(tokens)) return { problem: 'has a dot segment' };
  let literalPrefix = '';
  for (const t of tokens) {
    if (t.kind !== 'lit' || t.min < 1) break;
    literalPrefix += t.ch.repeat(Math.min(t.min, 256));
    if (t.max !== t.min || t.min > 256) break;
  }
  return { tokens, literalPrefix };
}

/** Concrete web credential hosts from `host.android.webCredentials`, normalized and sorted for deterministic emission. */
export function rawAndroidWebCredentials(manifest) {
  const entries = Array.isArray(manifest?.host?.android?.webCredentials) ? manifest.host.android.webCredentials : [];
  if (!entries.length) return [];
  const byHost = new Map();
  for (const entry of entries) {
    const target = claimedHost(entry);
    if (target.host && !byHost.has(target.host)) byHost.set(target.host, target);
  }
  return [...byHost.values()].sort((a, b) => a.host.localeCompare(b.host));
}

/** The raw Android App Links list, `host.android.appLinks`, normalized and sorted for deterministic emission. */
export function rawAndroidAppLinks(manifest, callbacks = []) {
  const entries = Array.isArray(manifest.host?.android?.appLinks) ? manifest.host.android.appLinks : [];
  if (!entries.length) return [];
  const own = manifest.app?.origin ? claimedOrigin(manifest.app.origin) : null;
  const base = manifest.host?.web?.base ?? '/';
  return entries.flatMap((entry) => {
    const target = claimedHost(entry.host);
    if (!target.host) return [];
    const pathPrefixes = [...(entry.pathPrefixes ?? [])].sort();
    const paths = [...(entry.paths ?? [])].sort();
    const pathAdvancedPatterns = [...(entry.pathAdvancedPatterns ?? [])].sort();
    if (!pathPrefixes.length && !paths.length && !pathAdvancedPatterns.length) return [];
    const exclude = excluded(own?.origin === target.origin ? ownPaths(manifest, base) : [], target.origin, callbacks);
    return [{
      ...target,
      scope: pathPrefixes.length === 1 && !paths.length && !pathAdvancedPatterns.length ? pathPrefixes[0] : null,
      pathPrefixes,
      paths,
      pathAdvancedPatterns,
      exclude,
    }];
  });
}

/** Whether the raw entry `domain` (`applinks:<host>` or `applinks:*.<domain>`, a `?mode=` aside) covers `host`: a
 * wildcard claims the domain it names and its subdomains (Apple, "Supporting associated domains"; TN3155). */
export function appleCovers(domain, host) {
  const name = domain.split('?')[0];
  return name === `applinks:${host}` || (name.startsWith('applinks:*.') && `.${host}`.endsWith(name.slice('applinks:*'.length)));
}

const decodePath = (p) => { try { return decodeURIComponent(p); } catch { return p; } };
/** The https callback paths on `origin` (`auth.callback` grants), outside `ownDir` when claiming `app.origin`.
 * Kept percent-encoded for Apple AASA (`appleComponents`); Android decodes them in `androidFilterFor`. */
const callbackPaths = (origin, callbacks, ownDir = null) => callbacks.filter((c) => originOf(c) === origin)
  .map((c) => new URL(c).pathname).filter((p) => !ownDir || !p.startsWith(ownDir));
/** A claim's `exclude`: `own` (`ownPaths` on the app's origin) and the callback paths on `origin`, each once. */
const excluded = (own, origin, callbacks) => [...new Set([...own, ...callbackPaths(origin, callbacks, own[0] ?? null)])];

/** Whether a claimed matcher set covers `target` (an excluded path or directory prefix). For a directory prefix
 * (`isDir`, Exact's `/.exact/` tree on `app.origin`), any `pathAdvancedPattern` not provably disjoint via its leading
 * literal prefix is treated as intersecting so Android 15+ emits the `allow="false"` deny group. */
const matchersCover = (pathPrefixes, paths, target, pathAdvancedPatterns = [], isDir = target.endsWith(EXACT_PATHS)) => pathPrefixes.some((p) => target.startsWith(p) || (isDir && p.startsWith(target)))
  || paths.some((p) => p === target || (isDir && p.startsWith(target)))
  || pathAdvancedPatterns.some((p) => {
    const parsed = parseAdvancedPattern(p);
    if (!parsed.tokens) return false;
    if (isDir) {
      return target.startsWith(parsed.literalPrefix) || parsed.literalPrefix.startsWith(target);
    }
    return matchAdvancedGlob(parsed.tokens, target);
  });

/** What `handle_links: "preferred"` claims, each `{ origin, host, scope, pathPrefixes, paths, exclude }`:
 * when `link_scopes` is declared, those explicit per-origin matchers replace the implicit `app.origin` (`scope`)
 * and `scope_extensions` whole-origin claims; otherwise `app.origin` is narrowed to `scope` and each extension origin
 * is claimed whole. `exclude` lists the paths left to the browser (`/.exact/` on `app.origin` and https auth
 * callbacks). Empty for any other `handle_links` value or an invalid manifest (`linkProblems` refuses it). */
export function linkClaims(manifest, callbacks = []) {
  if (manifest.handle_links !== 'preferred') return [];
  const own = manifest.app?.origin ? claimedOrigin(manifest.app.origin) : null;
  const base = manifest.host?.web?.base ?? '/';
  if (Array.isArray(manifest.link_scopes)) {
    return manifest.link_scopes.flatMap((entry) => {
      const target = claimedOrigin(entry.origin);
      if (!target.origin) return [];
      const mount = (p) => own?.origin === target.origin ? withBase(p, base) : p;
      const pathPrefixes = [...(entry.pathPrefixes ?? [])].map(mount).sort();
      const paths = [...(entry.paths ?? [])].map(mount).sort();
      if (!pathPrefixes.length && !paths.length) return [];
      const exclude = excluded(own?.origin === target.origin ? ownPaths(manifest, base) : [], target.origin, callbacks);
      return [{ ...target, scope: pathPrefixes.length === 1 && !paths.length ? pathPrefixes[0] : null, pathPrefixes, paths, exclude }];
    });
  }
  if (!own?.origin) return [];
  const extensions = (manifest.scope_extensions ?? []).map((e) => claimedOrigin(e.origin)).filter((e) => e.origin);
  const scope = withBase(effectiveScope(manifest), base);
  return [{ ...own, scope, pathPrefixes: [scope], paths: [], exclude: excluded(ownPaths(manifest, base), own.origin, callbacks) },
    ...extensions.map((e) => ({ ...e, scope: '/', pathPrefixes: ['/'], paths: [], exclude: excluded([], e.origin, callbacks) }))];
}

/** The `applinks:` entries the claims derive, for iOS, iPadOS and macOS. */
export const appleLinkDomains = (manifest) => linkClaims(manifest).map((c) => `applinks:${c.host}`);

/** An `apple-app-site-association` `applinks` entry's `components` for `claim`: each excluded path first, then
 * exact paths and prefix matchers (Apple, "Supporting associated domains": the first matching component decides).
 * Pass `ownDir` (`withBase(EXACT_PATHS, base)` on `app.origin`, `null` on external origins) so only Exact's own
 * directory widens to `*`; omitting `ownDir` falls back to `p.endsWith(EXACT_PATHS)` for direct callers. */
export function appleComponents(claim, ownDir = undefined) {
  const isDir = (p) => ownDir === undefined ? p.endsWith(EXACT_PATHS) : p === ownDir;
  const excludes = (claim.exclude ?? []).map((p) => ({ '/': isDir(p) ? `${p}*` : p, exclude: true }));
  const prefixes = claim.pathPrefixes ?? (claim.scope ? [claim.scope] : []);
  const exact = claim.paths ?? [];
  return [...excludes, ...exact.map((p) => ({ '/': p })), ...prefixes.map((p) => ({ '/': `${p}*` }))];
}

/** Convert one normalized claim (from `linkClaims` or `rawAndroidAppLinks`) into its Android filter descriptor.
 * Single-prefix claims preserve the `{ host, pathPrefix, exclude, allow, claimed }` shape; multi-prefix or exact-path
 * claims emit `{ host, pathPrefix: null, pathPrefixes, paths, exclude, allow: null, allowPrefixes, allowPaths, claimed }`
 * so `withAppLinks` keeps one `<intent-filter>` per host without outer `<data>` bypassing Android 15+ exclusions. */
function androidFilterFor(claim, from15, ownDir = null) {
  const prefixes = claim.pathPrefixes ?? (claim.scope ? [claim.scope] : []);
  const paths = claim.paths ?? [];
  const pathAdvancedPatterns = claim.pathAdvancedPatterns ?? [];
  const excludes = [...new Set(claim.exclude.map(decodePath))];
  const inside = excludes.filter((p) => matchersCover(prefixes, paths, p, pathAdvancedPatterns, p === ownDir));
  const exactOf = (list) => {
    const exact = list.filter((p) => p.endsWith(EXACT_PATHS) && p !== ownDir);
    return exact.length ? { excludeExact: exact } : {};
  };
  if (prefixes.length === 1 && !paths.length && !pathAdvancedPatterns.length) {
    const scope = prefixes[0], grouped = inside.length > 0 && (scope === '/' || from15);
    const exclude = grouped ? inside : [];
    return { host: claim.host, pathPrefix: scope === '/' || grouped ? null : scope, exclude, ...exactOf(exclude), allow: scope, claimed: grouped ? [] : inside };
  }
  const grouped = inside.length > 0 && from15;
  const exclude = grouped ? inside : [];
  return {
    host: claim.host, pathPrefix: null,
    pathPrefixes: grouped ? [] : prefixes,
    paths: grouped ? [] : paths,
    ...(pathAdvancedPatterns.length ? { pathAdvancedPatterns: grouped ? [] : pathAdvancedPatterns } : {}),
    exclude, ...exactOf(exclude), allow: null,
    allowPrefixes: grouped ? prefixes : [],
    allowPaths: grouped ? paths : [],
    ...(pathAdvancedPatterns.length ? { allowAdvancedPatterns: grouped ? pathAdvancedPatterns : [] } : {}),
    claimed: grouped ? [] : inside,
  };
}

/** Android's App Link filters for both unified `handle_links: "preferred"` claims and raw `host.android.appLinks`.
 * A filter's own `<data>` paths are matched before its `<uri-relative-filter-group>`s and accept what they match
 * (Android, "<uri-relative-filter-group>"), so an excluded path inside a narrowed claim is left out only when the
 * groups carry the claim instead, which releases before 15 ignore: that is done only when `host.android.minimumOS`
 * (default 12) is 15 or newer. */
export function androidLinkFilters(manifest, callbacks = []) {
  const from15 = Number(manifest.host?.android?.minimumOS ?? '12') >= 15;
  const own = manifest.app?.origin ? claimedOrigin(manifest.app.origin) : null;
  const base = manifest.host?.web?.base ?? '/';
  const ownDir = (c) => own?.origin === c.origin ? withBase(EXACT_PATHS, base) : null;
  return [...linkClaims(manifest, callbacks), ...rawAndroidAppLinks(manifest, callbacks)].map((c) => androidFilterFor(c, from15, ownDir(c)));
}

/** `host.ios.associatedDomains`'s removed boolean, refused by name. */
export const REMOVED_DOMAINS = {
  true: 'host.ios.associatedDomains: true was removed: declare "handle_links": "preferred", which claims app.origin on iOS, macOS and Android',
  false: 'host.ios.associatedDomains: false was removed: delete it; nothing is claimed unless handle_links is "preferred"',
};

/** Whether a `protocol_handlers` scheme is the web's own: `http` and
 * `https` make a native app a web browser (LLP 1030 D2, 2026-10-20), and
 * no browser registers them (WHATWG HTML's protocol handler safelist). */
export const isWebScheme = (protocol) => ['http', 'https'].includes(protocol.toLowerCase());
export function protocolHandlerProblems({ protocol_handlers = [], host }) {
  const web = protocol_handlers.filter((h) => isWebScheme(h.protocol));
  const pair = web.length && (new Set(web.map((h) => h.protocol.toLowerCase())).size !== 2 || web.some((h) => h.url !== web[0].url || !h.distribution_only !== !web[0].distribution_only));
  const claimed = ['ios', 'macos', 'android'].flatMap((platform) => (host?.[platform]?.urlSchemes ?? []).filter(isWebScheme).map((s) => `host.${platform}.urlSchemes: ${s} is the web's own scheme; declare http and https together in protocol_handlers`));
  for (const scheme of host?.android?.urlSchemes ?? []) {
    if (protocol_handlers.some(({ protocol }) => protocol.toLowerCase() === scheme.toLowerCase())) {
      claimed.push(`host.android.urlSchemes: ${scheme} is also declared in protocol_handlers`);
    }
  }
  return [...claimed, ...protocol_handlers.flatMap(({ protocol }, i) => protocol_handlers.findIndex(h => h.protocol.toLowerCase() === protocol.toLowerCase()) === i ? [] : [`protocol_handlers[${i}].protocol: ${protocol} is declared more than once`]),
    ...(host?.ios?.webBrowser && web.length === 0 ? ['host.ios.webBrowser: declare http and https together in protocol_handlers'] : []),
    ...(pair ? ['protocol_handlers: http and https come together, with one url and one distribution_only: a web browser claims both'] : [])];
}

/** Validate `pathPrefixes`, `paths`, and (for `host.android.appLinks`) `pathAdvancedPatterns`. */
function matcherProblems(entry, at, { allowAdvancedPatterns = false } = {}) {
  const problems = [], prefixes = entry.pathPrefixes ?? [], paths = entry.paths ?? [];
  const patterns = allowAdvancedPatterns ? (entry.pathAdvancedPatterns ?? []) : [];
  if (!prefixes.length && !paths.length && !patterns.length) {
    return [`${at}: declare at least one path in ${allowAdvancedPatterns ? 'pathPrefixes, paths or pathAdvancedPatterns' : 'pathPrefixes or paths'}`];
  }
  const check = (value, where, isPrefix) => {
    if (!/^\/(?!\/)/.test(value) || /[?#\s\\]/.test(value)) {
      return `${where}: ${JSON.stringify(value)} is not an absolute path (one leading /, no query, fragment, backslash or whitespace)`;
    }
    if (value.includes('//')) return `${where}: ${JSON.stringify(value)} contains an empty path segment ("//")`;
    if (value.includes('*')) return `${where}: ${JSON.stringify(value)} contains *, which is literal in Android's filters and a wildcard in Apple's components`;
    if (value.includes('%')) return `${where}: ${JSON.stringify(value)} contains %; write the decoded path without percent-encoding`;
    if (/(^|\/)\.\.?(\/|$)/.test(value)) return `${where}: ${JSON.stringify(value)} has a dot segment`;
    if (isPrefix && !value.endsWith('/')) {
      return `${where}: ${JSON.stringify(value)} must end with "/" so Android pathPrefix does not match sibling prefixes like "${value}x"; use paths for an exact path`;
    }
    return null;
  };
  const seenPrefixes = new Set(), seenPaths = new Set(), seenPatterns = new Set();
  const validPrefixes = [], validPaths = [], validPatterns = [];
  prefixes.forEach((p, i) => {
    const err = check(p, `${at}.pathPrefixes[${i}]`, true);
    if (err) return problems.push(err);
    if (seenPrefixes.has(p)) return problems.push(`${at}.pathPrefixes[${i}]: ${JSON.stringify(p)} is declared more than once`);
    seenPrefixes.add(p);
    validPrefixes.push(p);
  });
  paths.forEach((p, i) => {
    const err = check(p, `${at}.paths[${i}]`, false);
    if (err) return problems.push(err);
    if (seenPaths.has(p)) return problems.push(`${at}.paths[${i}]: ${JSON.stringify(p)} is declared more than once`);
    seenPaths.add(p);
    validPaths.push(p);
  });
  patterns.forEach((p, i) => {
    const parsed = parseAdvancedPattern(p);
    if (parsed.problem) return problems.push(`${at}.pathAdvancedPatterns[${i}]: ${JSON.stringify(p)} ${parsed.problem}`);
    if (seenPatterns.has(p)) return problems.push(`${at}.pathAdvancedPatterns[${i}]: ${JSON.stringify(p)} is declared more than once`);
    seenPatterns.add(p);
    validPatterns.push({ pattern: p, ...parsed });
  });
  if (problems.length) return problems;
  for (const p of validPrefixes) {
    for (const other of validPrefixes) {
      if (p !== other && other.startsWith(p)) problems.push(`${at}.pathPrefixes: ${JSON.stringify(p)} already covers ${JSON.stringify(other)}`);
    }
    for (const exact of validPaths) {
      if (exact.startsWith(p)) problems.push(`${at}.paths: ${JSON.stringify(exact)} is already covered by pathPrefix ${JSON.stringify(p)}`);
    }
    for (const { pattern, literalPrefix } of validPatterns) {
      if (literalPrefix.startsWith(p)) problems.push(`${at}.pathAdvancedPatterns: ${JSON.stringify(pattern)} is already covered by pathPrefix ${JSON.stringify(p)}`);
    }
  }
  return problems;
}

/** What `handle_links`, `scope`, `scope_extensions`, `link_scopes` and `host.android.appLinks` get wrong beyond the
 * schema (LLP 1038 D8), every problem. */
export function linkProblems(manifest) {
  const problems = [], { handle_links: handle, scope, scope_extensions: extensions = [], link_scopes: linkScopes } = manifest;
  const appOrigin = manifest.app?.origin;
  if (scope !== undefined) {
    if (!/^\/(?!\/)/.test(scope) || /[?#]/.test(scope)) problems.push(`scope: ${JSON.stringify(scope)} is not an absolute path on app.origin (one leading /, no query or fragment)`);
    else if (/[*?]/.test(scope)) problems.push(`scope: ${JSON.stringify(scope)} contains *, which is literal on the web and in Android's pathPrefix and a wildcard in Apple's components`);
    else if (/(^|\/)\.\.?(\/|$)/.test(scope)) problems.push(`scope: ${JSON.stringify(scope)} has a dot segment`);
    else {
      const start = new URL(manifest.start_url ?? '/', 'https://scope.invalid');
      if (start.origin !== 'https://scope.invalid' || !start.pathname.startsWith(scope)) problems.push(`start_url: ${manifest.start_url ?? '/'} is outside scope ${scope}, so the web manifest would ignore the scope`);
    }
  }
  const own = appOrigin ? claimedOrigin(appOrigin) : null;
  if (handle === 'preferred') {
    if (!linkScopes && !appOrigin) problems.push('handle_links: "preferred" claims app.origin, which the manifest does not declare');
    else if (own?.problem) problems.push(`app.origin: ${appOrigin} ${own.problem}`);
  }
  if (linkScopes !== undefined) {
    if (handle !== 'preferred') problems.push('link_scopes: requires "handle_links": "preferred"');
    const seenOrigins = new Set();
    linkScopes.forEach((entry, i) => {
      const at = `link_scopes[${i}]`, { origin, problem } = claimedOrigin(entry.origin);
      if (problem) problems.push(`${at}.origin: ${entry.origin} ${problem}`);
      else if (seenOrigins.has(origin)) problems.push(`${at}.origin: ${entry.origin} repeats another entry`);
      else seenOrigins.add(origin);
      problems.push(...matcherProblems(entry, at));
    });
  }
  const seen = new Set(own?.origin ? [own.origin] : []);
  extensions.forEach((entry, i) => {
    if (entry.type !== 'origin') return problems.push(`scope_extensions[${i}].type: ${JSON.stringify(entry.type)} is not "origin", the only type there is`);
    const { origin, problem } = claimedOrigin(entry.origin);
    if (problem) return problems.push(`scope_extensions[${i}].origin: ${entry.origin} ${problem}`);
    if (seen.has(origin)) return problems.push(`scope_extensions[${i}].origin: ${entry.origin} repeats ${own?.origin === origin ? 'app.origin' : 'another entry'}`);
    seen.add(origin);
  });
  const rawApple = rawAppleDomains(manifest).filter((d) => d.startsWith('applinks:'));
  if (handle === 'not-preferred' && rawApple.length) problems.push(`handle_links: "not-preferred" beside host.ios.associatedDomains ${rawApple.join(', ')}: the two disagree on whether links open the app`);
  const rawAndroid = Array.isArray(manifest.host?.android?.appLinks) ? manifest.host.android.appLinks : [];
  if (handle === 'not-preferred' && rawAndroid.length) problems.push(`handle_links: "not-preferred" beside host.android.appLinks: the two disagree on whether links open the app`);
  const seenAndroidHosts = new Set();
  rawAndroid.forEach((entry, i) => {
    const at = `host.android.appLinks[${i}]`, { host, problem } = claimedHost(entry.host);
    if (problem) problems.push(`${at}.host: ${entry.host} ${problem}`);
    else if (seenAndroidHosts.has(host)) problems.push(`${at}.host: ${entry.host} repeats another entry`);
    else seenAndroidHosts.add(host);
    problems.push(...matcherProblems(entry, at, { allowAdvancedPatterns: true }));
  });
  const rawWebCredentials = Array.isArray(manifest.host?.android?.webCredentials) ? manifest.host.android.webCredentials : [];
  const seenCredentialHosts = new Set();
  rawWebCredentials.forEach((entry, i) => {
    const at = `host.android.webCredentials[${i}]`, { host, problem } = claimedHost(entry);
    if (problem) problems.push(`${at}: ${entry} ${problem}`);
    else if (seenCredentialHosts.has(host)) problems.push(`${at}: ${entry} repeats another entry`);
    else seenCredentialHosts.add(host);
  });
  if (!problems.length) {
    const claims = linkClaims(manifest);
    for (const { host } of claims) for (const d of rawApple.filter((d) => appleCovers(d, host))) {
      problems.push(`host.ios.associatedDomains: ${d} covers ${host}, which handle_links claims: one source decides each host's paths, so delete it`);
    }
    const claimedHosts = new Set(claims.map((c) => c.host));
    for (const host of seenAndroidHosts) {
      if (claimedHosts.has(host)) {
        problems.push(`host.android.appLinks: ${host} is already claimed by handle_links: one source decides each host's paths, so delete it`);
      }
    }
  }
  return problems;
}

/** Where a build cannot claim what the manifest asks: one line per host that claims nothing natively, or null. */
export function unclaimedNote(manifest, host) {
  if (manifest.handle_links !== 'preferred') return null;
  const why = {
    tvos: 'tvOS claims no links until an app needs them (LLP 1038 D8)', watchos: 'watchOS claims no links until an app needs them (LLP 1038 D8)',
    windows: 'Windows claims no links: its app URI handlers need a packaged app (LLP 1038 D8)',
    linux: 'Linux has no verified link registration (LLP 1038 D8)' }[host];
  return `handle_links "preferred": ${why}, so links open in the browser`;
}

/** What an APK's App Links cannot do on the releases it supports (`host.android.minimumOS`, default 12): below 12, one
 * navigation or auth callback host that fails verification leaves every autoVerify filter of the app unverified (Android, "Verify App Links");
 * below 15, the excluded paths open the app; an excluded path a narrower scope keeps (`claimed`) opens it on every
 * release. Each is said when the app signs in (`signsIn`), the case the exclusions are for. */
export function androidLinkNotes(manifest, filters, { signsIn = false, callbacks = [] } = {}) {
  const minimum = Number(manifest.host?.android?.minimumOS ?? '12'), notes = [];
  const returns = androidAuthCallbacks(callbacks, manifest).map(c => new URL(c)).filter(url => url.protocol === 'https:');
  const hosts = [...new Set([...filters.map(f => f.host), ...returns.map(url => url.hostname)])];
  if (hosts.length > 1 && minimum < 12) notes.push(`App Links: below Android 12 one unverified host of ${hosts.join(', ')} leaves all of them unverified`);
  const paths = (key) => filters.flatMap((f) => f[key].map((p) => `${f.host}${p}`)), excluded = paths('exclude'), claimed = paths('claimed');
  const opens = (list) => `${list.join(', ')} open${list.length === 1 ? 's' : ''} the app rather than the browser`;
  if (signsIn && excluded.length && minimum < 15) notes.push(`App Links: below Android 15 ${opens(excluded)}, since a filter cannot exclude a path there`);
  if (signsIn && claimed.length) notes.push(`App Links: ${opens(claimed)} on every Android release, since the filter's own path, the scope, matches before an exclusion; with host.android.minimumOS "15" the filter leaves ${claimed.length === 1 ? 'it' : 'them'} to the browser`);
  return notes;
}
