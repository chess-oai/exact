// A native module's sources and sends on the JS target (LLP 1133.002 D13,
// §6; LLP 1124 D7, D9), substituted as the runner's `modules.rs` does
// natively, by what each name's `exact.json` declares: a permission's shared
// state, set by `prefer permission.<name>` or a ticket, and its required permissions;
// a source's preferred value (`prefer extension`) or its default; a send
// answered from its `from` source's preferred value, else held under its
// `ticket` for the agent (`type @t …`). A held request is a promise the
// agent's answer settles. A `check` send waits for a tap of the person's
// answer; `facts` overlay a source's default and preferred value with what
// the host can do. Imported by an app's module only when its plan
// names a module or places a package's view (views.js).
//
// Every call is admitted first (LLP 1133.002 D14, as the runner's
// `modules/admit.rs`): the grant lines its name or arguments list, its
// `origin` and its `foreground`. Outside the agent the bound implementation
// then answers; under it, an interface that is its own substitute
// (`implementation` in its declaration) is answered by its implementation,
// told `agent: true`, behind the permission and tickets here, with the
// agent's preferred value laid over each answer; every other by the
// substitute. A call's origin is `app`, `tool` from a handler a module
// called back (`invoke`, LLP 1133.016 D9), `device` from an event a package
// emitted (LLP 1133.004 D6), or `wake` while a wake's work runs (LLP
// 1133.017 D5, wakes.js).
//
// A send that answers nothing (type `u`) is a host command of the source's
// name, run once its commit stands (LLP 1133.004 D5). Where its declaration
// leaves the web out it does nothing on every route: the journal notes it
// once and data code is answered `NotSupportedError`. Elsewhere its declared
// list, value and admission answer under the agent (§7). An event the root
// hears is raised by the host (an activation the implementation binds,
// `isTrusted` only) or emitted (the device's origin), and heard in order,
// once, each as its own commit (D6).
import { data, Resources, commit, R, Failed, nextTicket, say, clock, agentMode, order, drive, Clocked, After, time, Store, Hosts, navigateRoot, locationOf, inflight, Origin, viewId } from "./rt.js";
import { reportTime } from "./navigation.js";
import { releaseAsset, assetUrl } from "./elements.js";
import { packageAsset, packageContext, packageFiles, packageInstances, packageServices } from "./package-session.js";
import { packageViews } from "./views.js";
import { packagePictures } from "./pictures.js";
import { admitsNetwork, appGrantSet, coversPath, rawGrantText } from "./admission.js";
import { samples, groupOf } from "./samples.js";
import { wakes, REFUSED } from "./wakes.js";
import { reach } from "./reach.js";
import { updates, declaredLists } from "./update.js";
import { permissions } from "./permissions.js";
import { spans, fillAll } from "./spans.js";
import { arrivals } from "./arrival.js";
import { devices } from "./devices.js";
import { setSpaceState } from "../web/address-space.js";
import { members } from "./members.js";
import { sheets } from "./sheets.js";
import { errorCode, object, complete, handlesAt, overlay, partial, equalJson, serdeJson, fill, value, undeclaredRefusal, admitRecords } from "./declared-values.js";
import { hatchClock } from "./hatches.js";
import { loadOnce } from '../web/load-once.js';

// The substitute forms a plan declares none of, written false by build.mjs from its module rows.
const PAYMENT_SHEETS = true, DEVICES = true, ARRIVALS = true, REACH = true;
// What only the agent reads of the extensions (agent.js): a release writes it false (agent-gate.mjs).
const AGENT_ADMITTED = true;

const APP_ASSETS = null; // The generation's files under `assets/`, for `context.asset` (build.mjs; LLP 1067.001 D5).

// `rows`: source → [extension.name, send, substitute, type, request, options' type, live, and for an `answersWidget`
// source each reader's type by its resource's name (LLP 1126.005 D4)];
// `bound`: extension → a loader of its web implementation, where the app binds one
// (LLP 1133.001 D4), which answers outside the agent;
// `views`: a package view's tag → [extension, displayed, binding props, agent vocabulary, package] (views.js);
// `events`: extension.event → [its action, taken when heard; activation | emit | wake; hold; its parameters' types; its
// name; a wake's budget].
export function modules(rows, bound = {}, views = {}, events = {}) {
  const loads = {};

  const byKey = new Map(), preferred = new Map(), permission = new Map(), held = [];
  const targetsWeb = row => !Array.isArray(row.sub.implementationTargets) || row.sub.implementationTargets.includes("web");
  const overridden = row => !!row.sub.implementationOverrides?.includes("web");
  const covers = row => targetsWeb(row) && !overridden(row);
  const ownedKey = (key, owner) => key + (owner ? `#${owner}` : "");
  const declaredOf = row => row.key.slice(row.key.indexOf(".") + 1).split("#")[0];
  const declaredUnsupported = (row, send = row.send) => !!row.sub.unsupported?.includes("web") || (send && !targetsWeb(row));
  const unsupported = (row, send = row.send) => declaredUnsupported(row, send) || (send && overridden(row));
  // A permission declared for other targets is no permission here (`targets`, LLP 1133.026 D19 item 2).
  const onWeb = p => !Array.isArray(p?.targets) || p.targets.includes("web");
  const here = sub => {
    if (!sub || typeof sub !== "object") return sub;
    const out = { ...sub };
    if (out.permission && !onWeb(out.permission)) delete out.permission;
    if (Array.isArray(out.permissionList)) out.permissionList = out.permissionList.filter(onWeb);
    return out;
  };
  for (const [source, [key, send, sub, type, request, options, live, readers]] of Object.entries(rows)) {
    const named = ownedKey(key, sub?.owner);
    byKey.set(named, { source, key: named, send, sub: here(sub), type, request, options, live, readers });
  }
  const sampled = samples(t => now() - clock.now + t);
  // Caller's grant scope while admitting a data-code call (narrowed in mixed apps, matching runner `with_module_grants`).
  let callScope = null;
  const activeGrants = () => callScope ? rawGrantText(callScope) : (data.grants ?? "");
  const activeGrantSet = () => callScope ?? appGrantSet();
  const withScope = (scope, fn) => { const prev = callScope; callScope = scope ?? null; try { return fn(); } finally { callScope = prev; } };
  // Another package's members of a ceremony's name (LLP 1133.014 D10 item 1, `members.js`).
  const mb = members(() => [...byKey.values()], row => valueOf(row), activeGrants);
  let wk = null;
  // Commands refused during a wake or background action (LLP 1133.017 D6, runner/src/runner/wakes.rs).
  Origin.wakeRefuses = (name, cause, args) => {
    if (!REFUSED.has(name) && !(name === "focus" && !args?.length)) return false;
    say(`${name}: refused: ${Origin.has(cause, "wake") ? "during a wake" : "during a background action"}`);
    return true;
  };
  const asks = (row, send) => row.request === "always" ? send : row.request === "when-prompt" ? !send : false;
  // A request's own timeout, the option its declaration's `timeout` names: from a Contract call's record, or data code's object.
  const timeoutOf = (row, args) => {
    const name = row.sub.timeout, at = name && row.options ? Object.keys(row.options).indexOf(name) : -1;
    const v = Array.isArray(args?.[0]) ? args[0][at] : args?.[name];
    return typeof v === "number" && v >= 0 ? v : null;
  };
  // A value ticket that would wait `timeout=0` fails `TIMEOUT` at once (D2).
  const decideTimed = (row, send, timeout, args) => { const d = decide(row, send, args); return d.hold === "value" && timeout === 0 ? { now: { error: "TIMEOUT" } } : d; };
  // Value tickets whose timeout has passed on the agent's clock fail `TIMEOUT`, retired (§6).
  Clocked.push(() => { for (const h of held.filter(h => h.deadline != null && h.deadline <= clock.now)) { say(`device position ${h.ticket}: timed out`); release(h, { error: "TIMEOUT" }); } });
  const sibling = (row, declared) => declared && (byKey.get(ownedKey(`${row.key.slice(0, row.key.indexOf("."))}.${declared}`, row.sub.owner)) ?? byKey.get(`${row.key.slice(0, row.key.indexOf("."))}.${declared}`));
  // A word an interface declares for its implementation's agent path alone (`agent`, LLP 1133.012 §9), by key
  // (`speech-recognition.heard`): its type, where the key is no name of the interface.
  const rowOf = key => [...byKey.values()].find(r => r.key.slice(0, r.key.indexOf(".")) === key.slice(0, key.indexOf(".")));
  const viewWords = new Map(Object.values(views).map(([extension, , , words]) => [extension, words]));
  const agentWord = key => {
    if (byKey.has(key) || !key.includes(".")) return undefined;
    const row = rowOf(key), extension = key.slice(0, key.indexOf("."));
    return (row ? row.sub.agent : viewWords.get(extension))?.[key.slice(key.indexOf(".") + 1)];
  };
  const wordFits = (ty, v) => ty === "string" ? typeof v === "string" : ty === "number" ? typeof v === "number" : ty === "bool" ? typeof v === "boolean"
    : ty.endsWith("[]") ? Array.isArray(v) && v.every(x => wordFits(ty.slice(0, -2), x)) : true;
  const { stateOf, permissionOf, permissionsOf, permissionNamed, statusesOf, statusValue } = permissions(() => byKey.values(), permission);
  const isStatus = row => statusesOf(row).length > 0;
  const now = () => reportTime(clock.now)[0] + clock.now; // the agent clock's date, as `exactTime` reads it
  const filled = (row, v) => {
    if (errorCode(v)) return v;
    return fillAll(row.sub, structuredClone(v), now);
  };
  const prefers = row => preferred.has(row.key) ? filled(row, preferred.get(row.key)) : undefined;
  // The web's own facts over a source's (`web`: local authentication's `later` cell, LLP 1133.010 D15). A default has
  // the web's restrictions laid over it (`targets.web`). An interface that is its own substitute takes a partial
  // preferred value, laid over the default (LLP 1133.009 D10 item 11), as does a `partial` source (LLP 1133.011 §9),
  // as the runner's `value_of`.
  const restricted = row => row.sub.default && row.sub.targets?.web ? overlay(structuredClone(row.sub.default), row.sub.targets.web) : row.sub.default;
  const preferredOver = row => {
    const p = prefers(row), d = restricted(row);
    const partial = row.sub.partial || (row.sub.implementation && d && typeof d === "object");
    return partial && p && !errorCode(p) ? overlay(structuredClone(d ?? {}), p) : p;
  };
  const valueOf = row => {
    if (row.sub.index === "entries") return rc?.value(row);
    if (row.sub.listed) return wk.listed(row.sub.listed, row);
    let v = preferred.has(row.key) ? preferredOver(row) : restricted(row);
    if (errorCode(v)) return v;
    if (row.sub.web) v = { ...(v ?? {}), ...row.sub.web };
    // The browser keeps no presence secrets (LLP 1133.010 D15), whatever the preferred status says.
    if (row.sub.facts && v && typeof v === "object" && !Array.isArray(v)) {
      v = structuredClone(v);
      for (const [field, fact] of Object.entries(row.sub.facts ?? {})) if (fact === "presence-secrets") v[field] = false;
    }
    return v;
  };
  // An option source can declare null as its default and answer none.
  const sourceAnswer = row => {
    const value = valueOf(row);
    return value === undefined ? { error: "NotSupportedError" } : value;
  };
  // A denied permission may gate only an option (`continues`: Face ID denied still leaves the passcode, D12).
  const denialFails = (permission, args) => typeof permission?.continues !== "string" || args?.[permission.continues] === true;
  // A read of the app's own item under the agent: no dialog, the implementation opens it as the app's own or fails. On a
  // target its `owned` names, where the app declares that line and the permission is not granted (LLP 1133.019 D11
  // item 4, the runner's `owned_call`).
  const ownedCall = row => {
    const line = row.sub.owned?.web;
    return typeof line === "string" && activeGrants().split("\n").some(l => l.trim().split(/\s+/)[0] === line)
      && stateOf(row.sub.permission?.name ?? "") !== "granted";
  };
  const statusOf = (row, permission = row.sub.permission) => {
    const status = sibling(row, permission?.status);
    return status ? valueOf(status) ?? {} : {};
  };
  const statusAsks = (row, permission) => {
    const status = statusOf(row, permission);
    return Object.entries(permission?.asks ?? {}).every(([k, v]) => equalJson(status[k], v));
  };
  // A name admitted with no permission is never held or refused, and a request answers the status in every state but
  // `prompt` (`admission`, LLP 1133.004 §7).
  // `p` is the permission `permissionOf` selected: none when a permission it requires is not this row's, as in the runner
  const decidePermission = (row, send, p, args = {}) => {
    if (!send && isStatus(row) && (preferred.has(row.key) || (p && row.sub.admission !== "none"))) {
      const status = valueOf(row);
      return { now: errorCode(status) ? status : statusValue(row, status) };
    }
    if (!p || row.sub.admission === "none") return null;
    const state = stateOf(p.name);
    // A source that reads a value of its own until the permission is granted (`ungranted`), as the runner's.
    if (!send && "ungranted" in row.sub && state !== "granted") return { now: structuredClone(row.sub.ungranted) };
    // A request that answers the status answers it denied too (`deniedAnswers`: WebKit's `requestPermission` resolves
    // `denied`, LLP 1133.013 D11)
    const answersDenied = send && row.sub.deniedAnswers === true;
    if (state === "denied" && row.sub.admission !== "request" && denialFails(p, args) && !answersDenied) return { now: { error: p.denied } };
    if (state !== "prompt") return null;
    if (asks(row, send)) return statusAsks(row, p) ? { hold: "permission" } : null;
    // A name that is no request answers the permission's `whilePrompt` while the state is `prompt`, where it has one: an
    // error naming the request that asks (LLP 1133.013 D11), as in the runner
    const { whilePrompt } = p;
    return whilePrompt && typeof whilePrompt === "object" && !Array.isArray(whilePrompt) ? { now: structuredClone(whilePrompt) } : null;
  };
  const decide = (row, send, args = {}) => {
    // A target's own restriction holds under the agent too (§6): the web has no precision request.
    if (unsupported(row, send)) return { now: { error: "NotSupportedError" } };
    const p = decidePermission(row, send, permissionOf(row, args), args);
    if (p) return p;
    const s = sp.decide(row, send, args);
    if (s) return s;
    // A tag's arrival decides its own names (LLP 1133.035 §10, `arrival.js`).
    const arriving = ar?.decide(row, send, args);
    if (arriving) return arriving;
    if (send && row.sub.check) {
      const status = statusOf(row);
      for (const [field, byValue] of Object.entries(row.sub.check.unless ?? {})) {
        const code = byValue[serdeJson(status[field])];
        if (code !== undefined) return { now: { error: code } };
      }
      return { hold: "check" };
    }
    if (send && row.sub.ceremony) return ceremonies.decide(row, args);
    if (send && row.sub.records) return { now: null }; // a signal the substitute records (LLP 1133.011 §9)
    if (send && row.sub.shortcuts === "pin") return { now: rc?.pin(row, args) };
    if (!send) return { now: sourceAnswer(row) };
    // A send that raises another source's value when `raise.when` matches and its optional `raise.grant` is declared.
    const answers = sibling(row, row.sub.answers);
    if (answers) {
      const value = decide(answers, false).now ?? {};
      const when = row.sub.raise?.when;
      const grant = row.sub.raise?.grant;
      const granted = typeof grant !== "string" || activeGrants().split("\n").some(l => l.trim().split(/\s+/)[0] === grant);
      return granted && when && Object.entries(when).every(([k, v]) => value[k] === v) ? { hold: "raise" } : { now: value };
    }
    const from = sibling(row, row.sub.from), v = from && prefers(from);
    if (v !== undefined) return { now: v };
    if (row.sub.ticket && from) return { hold: "value" };
    // With nothing preferred, its declared default (LLP 1133.021 §12: a geocode answers `[]`), as the runner's.
    if (row.sub.default != null) return { now: structuredClone(row.sub.default) };
    return { now: { error: "NotSupportedError" } };
  };
  const answer = (row, json, name) => {
    const code = errorCode(json);
    // The answer's message follows its code, as the runner's `answer_json` writes it: `whilePrompt`'s names the request
    if (code) throw new Failed(typeof json.message === "string" ? `${row.key}: ${code}: ${json.message}` : `${row.key}: ${code}`, "error", code);
    const type = row.readers && Object.hasOwn(row.readers, name) ? row.readers[name] : row.type;
    return value(json, type, row.key);
  };
  const capability = h => h.waits === "permission" ? "permission" : h.waits === "raise" ? h.row.sub.raise.ticket : h.waits === "ceremony" ? h.row.sub.ceremony.ticket
    : h.waits === "check" ? h.row.sub.check.ticket ?? "check" : h.waits === "choose" ? h.row.sub.choose.ticket : h.waits === "device" ? "chooser" : h.row.sub.ticket;
  // `forward`: the implementation's call, made once the ticket allows it.
  // A newer ask of the same reader or mutation supersedes its held one, whatever answers the newer (§6: retired).
  // A forwarded call let go is cancelled at its implementation (LLP 1133.016 D15 item 2).
  const supersede = (row, name) => {
    for (const h of held.filter(h => h.name === name)) {
      // A payment sheet decides for itself what its call let go means (sheets.js).
      if (paySheets?.has(h)) { h.superseded = true; continue; }
      retire(h); say(`device ${capability(h)} ${h.ticket} retired`); h.reject(new Failed(`${row.key}: superseded`));
    }
    const pending = forwarded.get(name);
    if (pending) { forwarded.delete(name); say(`cancel ${pending.key} request ${pending.request}: its call was let go`); pending.impl.cancel(pending.request); }
  };
  const forwarded = new Map();
  let requests = 0;
  // A data-code call is let go with the answer that made it (LLP 1133.035 D16 item 4): once its `kept` reads false
  // after a commit, a held one answers its `stopped` (else its `cancel`) and a forwarded one is cancelled at its
  // implementation, as a Contract send's is.
  const dataCalls = new Set();
  const letGo = h => release(h, h.row.sub.stopped ?? h.row.sub.cancel ?? { error: "AbortError" });
  After.push(() => {
    for (const h of held.filter(h => h.waits === "value" && h.send && !h.kept())) {
      say(`device ${capability(h)} ${h.ticket} retired: its call was let go`);
      letGo(h);
    }
    for (const c of [...dataCalls]) if (!c.kept()) { dataCalls.delete(c); say(`cancel ${c.key} request ${c.request}: its call was let go`); c.impl.cancel(c.request); }
  });
  // `args` choose the permission the call waits on (`permissionOf`), kept by name.
  // `kept`: whether data code's call is still wanted (`ts-data.js`), which a ceremony's reply reads (D11).
  const hold = (row, waits, name, json = false, timeout = null, forward = null, args = {}, kept = () => true) => {
    // Ceremonies follow D9 instead (`ceremonies.begins`): two mutations' calls of one function are two ceremonies.
    if (waits !== "ceremony") supersede(row, name);
    const queued = waits === "ceremony" && ceremonies.begins(row);
    return new Promise((resolve, reject) => {
      const h = { ticket: queued ? null : nextTicket(), row, waits, name, send: row.send, resolve, reject, json, timeout, forward, args, queued, permission: permissionOf(row, args)?.name, deadline: waits === "value" && timeout != null ? clock.now + timeout : null };
      h.kept = () => !h.superseded && kept();
      held.push(h);
      if (!queued) say(`device ${capability(h)} ${h.ticket} held (agent)`);
      ar?.claimed(h);
      if (waits === "ceremony") ceremonies.record(h, queued ? "queued" : "held");
      if (!queued && row.sub.ceremony?.asks) paySheets?.opened(h);
    });
  };
  const retire = h => { const i = held.indexOf(h); if (i >= 0) held.splice(i, 1); };
  const release = (h, json) => {
    retire(h);
    json = ceremonies.ended(h, json);
    if (h.json) return h.resolve(complete(json, h.row.type));
    try { h.resolve(answer(h.row, json, h.name)); } catch (e) { h.reject(e); }
  };
  // `sheet`: a sheet's answer, which reaches the implementation as the call's `preferred` (`{tap}`, `{typed}`).
  const releaseForward = (h, sheet) => { retire(h); h.forward(sheet).then(json => release(h, json), e => h.reject(e)); };
  // Ceremonies (LLP 1133.011 §9), as the runner's `modules/ceremony.rs`: a grant matched by an argument's value, the
  // status rules (`unless`), one sheet at a time, the `credential` ticket's args and answers, the withheld paths, a
  // dropped registration disposed of (D11), and the list `state.extensions` shows.
  const at = (v, path) => path.split(".").reduce((x, k) => x?.[k], v);
  const listed = [];
  const ceremonies = {
    grants(row, args) {
      // A computed colour that is none fails the call (LLP 1133.022 D10 item 2).
      for (const o of row.sub.colorOptions ?? []) if (typeof args?.[o] === "string" && !isColor(args[o])) return { error: "TypeError", message: `${o} is no CSS colour` };
      const lines = activeGrants().split("\n").map(l => l.trim().split(/\s+/));
      for (const [path, spec] of Object.entries(row.sub.nameGrants ?? {})) {
        if (!spec?.line || path.includes("[]")) continue; // a list's values, the sheet's (sheets.js `admit`)
        // A call without the argument the path is in asks nothing of it (a sign-in alone, LLP 1133.014 D3).
        if (path.includes(".") && args?.[path.split(".")[0]] == null) continue;
        const code = spec.refuse ?? "NotAllowedError";
        // An omitted RP ID is the page's effective domain, which must be granted too (D6).
        const value = at(args, path) ?? (spec.omitted === "page" && typeof location === "object" ? location.hostname : undefined);
        if (typeof value !== "string") return { error: code, message: `${path} is omitted, and here no page's host stands for it` };
        if (!lines.some(([l, t]) => l === spec.line && t === value)) return { error: code, message: `grant-missing (${path}=${value} needs \`${spec.line} ${value}\`)` };
      }
      return null;
    },
    rpId(row, args) {
      const path = Object.entries(row.sub.nameGrants ?? {}).find(([, spec]) => spec?.matches === "target")?.[0];
      return (path && at(args, path)) ?? (typeof location === "object" ? location.hostname : null);
    },
    decide(row, args) {
      const c = row.sub.ceremony, status = valueOf(sibling(row, c.status)) ?? {};
      // The owner's status speaks for its own ceremony alone (LLP 1133.014 D3).
      for (const rule of mb.ownsCeremony(row, args) ? c.unless ?? [] : []) {
        const applies = !rule.when || Object.entries(rule.when).every(([k, v]) => args?.[k] === v);
        if (applies && status[rule.field] === rule.is) return { now: { error: rule.error, message: `\`${rule.field}\` is ${rule.is} on web` } };
      }
      return { hold: "ceremony" };
    },
    args(h) {
      if (h.row.sub.ceremony.asks) return paySheets?.args(h);
      const c = h.row.sub.ceremony, declared = declaredOf(h.row);
      const client = c.clientOrigin?.web === "page" && typeof location === "object" ? location.origin : null;
      const owned = mb.ownsCeremony(h.row, h.args);
      return { request: declared, ceremony: declared, mediation: h.args?.mediation ?? "optional", rpId: owned ? ceremonies.rpId(h.row, h.args) : null, clientOrigin: owned ? client : null, options: c.options ? h.args?.[c.options] ?? null : null, origin: "app", ...mb.args(h.row, h.args) };
    },
    // A held conditional ceremony or passive sign-in ends with `AbortError` before another is held; `true` while a modal
    // one is held (D9).
    begins(row) {
      const ext = extensionOf(row), ours = h => h.waits === "ceremony" && !h.queued && extensionOf(h.row) === ext;
      // A passive sign-in (LLP 1133.014 D5) ends as a conditional get does.
      for (const h of held.filter(h => ours(h) && (h.args?.mediation === "conditional" || (h.args?.identity != null && h.args.identity.mode !== "active")))) {
        say(`device ${capability(h)} ${h.ticket} retired`);
        release(h, { error: "AbortError", message: "a newer ceremony replaced this conditional or passive one" });
      }
      return held.some(ours);
    },
    promote() {
      if (held.some(h => h.waits === "ceremony" && !h.queued)) return;
      const next = held.find(h => h.queued);
      if (!next) return;
      next.queued = false; next.ticket = nextTicket();
      say(`device ${capability(next)} ${next.ticket} held (agent)`);
      if (next.row.sub.ceremony?.asks) paySheets?.opened(next);
    },
    record(h, outcome) {
      const entry = paySheets?.entry(h, outcome) ?? { name: declaredOf(h.row), mediation: h.args?.mediation ?? null, rpId: h.row.sub.ceremony ? ceremonies.args(h).rpId : ceremonies.rpId(h.row, h.args), origin: h.row.sub.ceremony ? ceremonies.args(h).clientOrigin : null, outcome, ...(h.row.sub.ceremony ? mb.summary(h.row, h.args) : {}) };
      const i = listed.findIndex(([x]) => x === h);
      if (i >= 0) listed[i][1] = entry; else listed.push([h, entry]);
      if (listed.length > 16) listed.shift();
    },
    // The answer as it leaves: no withheld path; a registration whose call is no longer wanted disposed of (D11).
    ended(h, json) {
      if (json && typeof json === "object" && !errorCode(json)) {
        json = structuredClone(json);
        for (const path of h.row.sub.withhold ?? []) {
          const parts = path.split("."), last = parts.pop(), parent = parts.length ? at(json, parts.join(".")) : json;
          if (parent && typeof parent === "object") delete parent[last];
        }
      }
      if (h.waits !== "ceremony") return json;
      if (!h.kept()) json = ceremonies.dropped(h.row, json);
      ceremonies.record(h, errorCode(json) ?? "answered");
      if (!h.queued) ceremonies.promote();
      return json;
    },
    // A reply its call no longer wants: its registration disposed of, and the call ended with `AbortError`, so its
    // data code, which runs on, never has the response (D11).
    dropped(row, json) {
      // A member's answer carries the member's handles, its package's to dispose of (LLP 1133.014 D12).
      const by = (!errorCode(json) && mb.answering(row, json)) || row;
      const ids = by.sub.handles && !errorCode(json) ? Object.keys(by.sub.handles).flatMap(path => handlesAt(json, path)) : [];
      if (ids.length) {
        say(`dispose ${extensionOf(by)} ${ids.join(", ")}: its reply was dropped`);
        implementation(by)?.then(impl => impl?.dispose?.(ids));
      }
      return row.sub.ceremony ? { error: "AbortError", message: "the call was let go" } : json;
    },
  };
  const paySheets = PAYMENT_SHEETS ? sheets({
    release,
    grants: activeGrants,
    // Its reply is dropped (the ticket was let go), but the call must end, or it stays in flight for `clock settle`.
    retire: h => { retire(h); say(`device ${capability(h)} ${h.ticket} retired`); h.reject(new Failed(`${h.row.key}: closed after its call ended`)); ceremonies.record(h, "closed after its call ended"); ceremonies.promote(); },
  }) : null;
  if (paySheets) {
    Clocked.push(() => paySheets.deadlines());
    After.push(() => paySheets.letGo());
  }
  const reask = keys => {
    Origin.asNone(() => commit(() => { const sources = new Set([...keys].map(k => byKey.get(k).source)); for (const r of Resources) if (sources.has(r.source)) R(r, true); }, "module"));
    for (const key of keys) globalThis.exact?.announceModule?.(key); // data code's readers
  };
  // Serial ports, HID and USB devices (LLP 1133.037 §11): `devices.js`, its readers polled as a sampled source's are.
  const dv = DEVICES ? devices({ byKey, preferred, say, clock, reask: keys => { if (keys.length) reask(keys); },
    polled: row => { live.add(row.key); polls.set(row.key, clock.now); } }) : null;
  // What answers a name: its implementation as in production (outside the agent), its implementation told it runs
  // under the agent (an interface that is its own substitute), or the substitute.
  const extensionOf = row => row.key.slice(0, row.key.indexOf("."));
  const route = row => !covers(row) || !bound[extensionOf(row)] ? "substitute" : !clock.agent ? "real" : row.sub.implementation ? "agent" : "substitute";
  const acquisitionKey = row => route(row) === "substitute" ? `substitute:${row.key}` : `bound:${row.key.split("#")[0]}`;
  // The bound implementation, loaded on first use (LLP 1133.002 D15), with its context (LLP 1133.009 D10 items 2-6):
  // `changed`, `agent`, the session's clock (`now`, the agent's under the agent), whether the page is in the
  // foreground (`foreground()`; `foreground(shown)` on the implementation is told each change), the journal (`log`),
  // the track table (`tracks`), admitted paths' files (`files`), the audio session (`audioSession`), and
  // `clocked(fn)`, which runs `fn` after each move of the session's clock. The web has no session end an
  // implementation could finish in.
  const live = new Set(), ready = new Map(), constructed = new Map(), notifications = new Map();
  // Under the agent the drive's page fact (`prefer visibility-state`, agent.js) is the foreground; the machine's never is.
  let agentShown = true;
  const shown = () => clock.agent ? agentShown : typeof document !== "object" || document.visibilityState !== "hidden";
  // An admitted path's file (LLP 1133.009 D10 item 4), in the store `storage.fs` reads: the app's, or the drive's
  // scratch store under the agent; none when the drive names none.

  const fileStore = () => loadOnce(loads, "store", () => import("./storage-environment.js").then(env => {
    const key = env.storageKey(data.appId);
    if (key == null) throw Object.assign(new Error(env.agentStorageRefusal), { code: "agent" });
    return import(new URL("./storage-fs.js", import.meta.url).href).then(m => m.createFileStore(key));
  }));
  const { tracks, audioSession } = packageServices();
  const files = packageFiles(fileStore);
  const asset = packageAsset(Set.prototype.has.bind(new Set(APP_ASSETS)), url => assetUrl("img", "src", releaseAsset("src", url)));
  // The extension's chunk, and the session's one instance of its implementation, which its names and its views share
  // (LLP 1133.008 D8 item 1).
  const { chunk, instance, loaded } = packageInstances(bound, async (extension, m) => {
    const context = { changed: key => reask([...byKey.values()].filter(r => r.key.split("#")[0] === key && route(r) !== "substitute").map(r => r.key)), agent: clock.agent, ...(clock.agent && extension === "clipboard" && { clipboard: clock.clipboard ??= { item: null } }), config: m.config ?? {}, now: () => { time(); return clock.now; }, clocked: fn => { Clocked.push(fn); }, foreground: shown, log: say, tracks, files, asset, audioSession,
      after: (ms, body) => hatchClock.after(ms, body),
      // The app's grant lines, and the host's auth session for an implementation (LLP 1133.014 D10 item 3).
      grants: data.grants ?? "", get authSession() { return globalThis.exact?.authSession; },
      revokePicture: source => pictures?.revokePicture(source), pictureChanged: source => pictures?.pictureChanged(source), invoke: invoker(extension),
      // A package's own raising has the device's origin; a person's is the host's to give (LLP 1133.004 D6).
      emit: (name, args) => raise(`${extension}.${name}`, args, "device"),
      // The web's wake is the page's own (LLP 1133.017 D8): an implementation raises a declared wake event, and is
      // answered the invocation's outcome (`completed`, `expired`, `refused`, `unheard`).
      wakes: { raise: (name, args, how = {}) => wk.raise(`${extension}.${name}`, args, { hidden: !shown(), ...how }) },
      // Only an event that is the web's user activation (HTML's activation-triggering input events, and `click`), and
      // trusted, is a person's; any other type binds nothing.
      activation: (target, type, name, args, { navigate } = {}) => !ACTIVATING.has(type) ? say(`${extension}.${name}: a ${type} is no person's activation; nothing is bound`) : target.addEventListener(type, e => {
        if (!e.isTrusted) return say(`${extension}.${name}: an untrusted ${type} raises nothing`);
        try { globalThis.focus?.(); } catch {}
        if (navigate) navigateRoot(locationOf(navigate)); else raise(`${extension}.${name}`, args, "app");
      }),
      // An implementation that keeps the declared list (LLP 1133.033 D19: the web's call is the module's own state):
      // `declared(name, args)` is the substitute's answer, after the admission the call already passed; `listed(state,
      // seen)` tells `seen` the list's entries (`{ref, fields}`) now and at each change.
      declared: (name, args) => {
        const row = [...byKey.values()].find(r => extensionOf(r) === extension && declaredOf(r) === name && route(r) !== "substitute");
        if (!row) return { error: "NotSupportedError" };
        return row.send ? applyEffect(row, args ?? {}) : valueOf(row);
      },
      listed: (state, seen) => {
        const name = lists.state({ key: `${extension}.` }, state);
        const tell = () => seen((lists.get(name) ?? []).map(e => ({ ref: e.ref, fields: { ...e.fields } })));
        watchers.set(name, [...(watchers.get(name) ?? []), tell]);
        tell();
      },
      // A Media Session action (W3C Media Session, `setActionHandler`): the browser calls it only for the person's
      // press on its own controls, so the handler set here is a person's act. When it fires, `pick()` names the entry
      // and the declared choice it takes (`[ref, choice]`), applied as `tap @ref <choice>` is. `pick` null clears it.
      // False where the browser has no such action.
      mediaAction: (action, pick) => {
        const ms = typeof navigator === "object" ? navigator.mediaSession : undefined;
        if (!ms?.setActionHandler) return false;
        try {
          ms.setActionHandler(action, pick ? () => {
            const [ref, choice] = pick() ?? [];
            const entry = [...lists.values()].flat().find(e => e.ref === ref);
            if (!entry) return say(`${extension}: media session ${action}: no entry`);
            const done = up.choose(entry, choice);
            if (done?.error) say(`${extension}: media session ${action}: ${done.error}`);
          } : null);
        } catch { return false; }
        say(`${extension}: media session ${action} ${pick ? "set" : "cleared"}`);
        return true;
      } };
    const impl = m.implementation?.(packageContext(context, !globalThis.__exactProduction)) ?? null;
    constructed.set(extension, impl);
    if (clock.agent) await tellPreferred(extension, true);
    ready.set(extension, impl);
    return impl;
  });
  const implementation = row => {
    if (route(row) === "substitute") return null;
    const extension = extensionOf(row);
    return instance(extension).then(async impl => {
      await notifications.get(extension)?.pending;
      return impl;
    });
  };
  // `of`, spans, `played` and `changes` (spans.js).
  const sp = spans({ sibling, valueOf, route, extensionOf, say, raise: (key, args, from) => raise(key, args, from) });
  Clocked.push(sp.due);
  // A send made inside the press (`"gesture": true`, LLP 1133.013 D12 item 5): its implementation is loaded once
  // the page is up, so the send's handler runs in the input event's dispatch, where a browser's gesture holds.
  const gestures = new Set([...byKey.values()].filter(r => r.send && r.sub.gesture && route(r) === "real").map(extensionOf));
  if (gestures.size) setTimeout(() => { for (const extension of gestures) instance(extension); });
  // A list the person acts on from the platform's controls (`tap.choices`, LLP 1133.033 D19): its implementation is
  // loaded with the page, under the agent too, so the controls follow the list from its first entry.
  const chosen = new Set([...byKey.values()].filter(r => r.sub.list?.tap?.choices && bound[extensionOf(r)]).map(extensionOf));
  if (chosen.size) setTimeout(() => { for (const extension of chosen) instance(extension); });
  if (Object.keys(views).length) {
    const table = packageViews(views, chunk, instance, { say, viewId, target: "JS" });
    (globalThis.exact ??= {}).packageViews = table;
    After.push(table.report);
  }
  // A package's `img` scheme (LLP 1133.019 D11 item 1): admitted as the runner's `modules/pictures.rs` admits it on
  // target `web` — the app declares one of its grant lines, an implementation is bound, and under the agent its
  // permission is granted and the app declares that permission's lines — then drawn by its implementation (pictures.js).
  const schemes = {}, imageRows = {}, pictureCounts = new Map();
  for (const row of byKey.values()) {
    const scheme = row.sub.images?.scheme;
    if (typeof scheme === "string" && !imageRows[extensionOf(row)]) { schemes[scheme] = extensionOf(row); imageRows[extensionOf(row)] = row; }
  }
  const pictureDecision = row => {
    const images = row.sub.images, lines = (data.grants ?? "").split("\n").map(l => l.trim().split(/\s+/)[0]);
    if (!images.grants.some(l => lines.includes(l))) return `grant-missing (needs ${images.grants.join(" or ")})`;
    const r = route(row);
    if (r === "substitute") return "no implementation bound";
    const name = images.permission;
    if (typeof name !== "string" || r === "real") return null;
    const entries = [row.sub.permission, ...(row.sub.permissionList ?? []), ...Object.values(row.sub.permissionBy ?? {})].flat();
    const read = entries.filter(p => p?.name === name).flatMap(p => p.grants ?? []).some(l => lines.includes(l));
    if (!read) return `grant-missing (permission ${name})`;
    return stateOf(name) === "granted" ? null : `permission ${name} is ${stateOf(name)}`;
  };
  const admitPicture = extension => {
    const why = pictureDecision(imageRows[extension]), c = pictureCounts.get(extension) ?? { admitted: 0, refused: 0 };
    if (why) { c.refused++; c.refusal = why; } else { c.admitted++; delete c.refusal; }
    pictureCounts.set(extension, c);
    return why;
  };
  const pictures = Object.keys(schemes).length ? packagePictures(schemes, admitPicture, instance, extension => pictureDecision(imageRows[extension])) : null;
  const tell = () => { sampled.visibility(!shown()); for (const impl of loaded.values()) impl.then(i => i?.foreground?.(shown())); };
  if (typeof addEventListener === "function") addEventListener("visibilitychange", tell);
  (globalThis.exact ??= {}).foreground = visible => { if (agentShown !== visible) { agentShown = visible; tell(); ar?.visibility(!visible); } };
  // Deliver immediately so a new preference can cancel work in progress. A call waits for
  // earlier notifications. If an older callback finishes last, restore the current table.
  const tellPreferred = (extension, opening = false) => {
    const impl = constructed.get(extension);
    if (!impl?.preferred) return;
    let state = notifications.get(extension);
    if (!state) notifications.set(extension, state = {sent:0, finished:0});
    const revision = ++state.sent;
    const notify = async () => {
      inflight.n++;
      try {
        await impl.preferred(preferredOf(extension));
        if (revision < state.finished) await tellPreferred(extension);
        else state.finished = revision;
      } catch (e) { if (opening) throw e; say(`${extension}: ${e.message}`); }
      finally { inflight.n--; }
    };
    const update = notify();
    state.pending = Promise.all([state.pending, opening ? update.catch(() => {}) : update]).then(() => {});
    return update;
  };
  // The agent's preferred values for an extension's names, by name.
  const preferredOf = extension => Object.fromEntries([...preferred].filter(([k]) => k.startsWith(`${extension}.`) && (!k.includes("#") || route(byKey.get(k)) === "agent")).map(([k, v]) => [k.slice(extension.length + 1).split("#")[0], v]));
  // Under the agent, the preferred value laid over the implementation's answer field by field (LLP 1133.009 D10 item 11).
  // An implementation that lays it itself (`"overlays": "implementation"`) is told it instead (LLP 1133.016 §9).
  const overlaid = (row, json) => {
    if (route(row) !== "agent" || errorCode(json) || !preferred.has(row.key) || row.sub.overlays === "implementation") return json;
    const p = preferred.get(row.key);
    return errorCode(p) ? p : overlay(structuredClone(json), p);
  };
  // A Contract reader's (`reader`, its resource's name) arguments, by live source: once the implementation has a
  // reader's new arguments, the group no reader asks with any longer is released, `releaseArgs(name, args)` (LLP
  // 1133.009 D10 item 12). A group data code asks for is released only with the whole name.
  const readers = new Map(), groups = new Map();
  // `how`: the call's origin, the reader or mutation that asked (`name`), whose newer call cancels this one, and a held
  // sheet's answer (`sheet`, LLP 1133.018 D13 item 4). The implementation is told the origin and the request's number,
  // which its `cancel(request)` is given, and under the agent the sheet's answer or else the preferred value.
  // A call carrying a member the web cannot put in the owner's request is the member's, whole (LLP 1133.014 D10 item 2).
  const viaImplementation = (row, args, reader, how = {}) => {
    const [option, member] = row.sub.takes ? [...byKey.values()].map(r => [r.sub?.member, r]).find(([o, r]) => r.sub?.memberOf === row.key && args?.[o] != null) ?? [] : [];
    return member ? viaOwn(member, args, reader, how, option) : viaOwn(row, args, reader, how);
  };
  const viaOwn = (row, args, reader, how = {}, as = null) => implementation(row)?.then(async impl => {
    const name = as ?? declaredOf(row);
    // A package without a web implementation can still declare an answer for a supported source (LLP 1133.028 D17).
    if (impl === null && !row.send && !unsupported(row)) return sourceAnswer(row);
    if (!impl?.[name]) return { error: "NotSupportedError" };
    // A call not the app's that would ask is refused while the platform's state is `prompt` (LLP 1133.002 D12).
    const p = row.sub.permission, cause = Origin.from(how.cause ?? how.origin ?? "app"), origin = cause.origin;
    if (origin !== "app" && p?.status && row.sub.admission !== "none" && asks(row, row.send) && impl[p.status]) {
      const status = await impl[p.status]({});
      if (status?.[p.field] === "prompt") { Origin.personRequired?.(cause.owner); say(`${row.key}: refused, person-required (${origin} origin)`); return { error: p.denied }; }
    }
    if (row.live) { live.add(row.key); asking.set(row.key, (asking.get(row.key) ?? 0) + 1); }
    const request = ++requests, asker = how.name ?? reader;
    if (row.send && asker && impl.cancel) forwarded.set(asker, { key: row.key, request, impl });
    const call = row.send && how.kept && impl.cancel ? { key: row.key, request, impl, kept: how.kept } : null;
    if (call) dataCalls.add(call);
    // A pending call's handlers (LLP 1133.034 D5): the ones its handler options name, by `request:<n>` while it runs.
    const callbacks = (row.sub.handlerOptions ?? []).map(o => args?.[o]).filter(h => typeof h === "string");
    if (callbacks.length) handlers.set(`request:${request}`, { names: new Set(callbacks), cause });
    const fixture = byKey.get(row.sub.from);
    const told = { origin, request, ...(route(row) === "agent" ? { preferred: how.sheet ?? preferred.get(row.key) ?? (fixture && valueOf(fixture)) } : {}) };
    const answered = (async () => impl[name](args ?? {}, told))().finally(() => {
      if (forwarded.get(asker)?.request === request) forwarded.delete(asker);
      dataCalls.delete(call); handlers.delete(`request:${request}`);
      if (row.live) { const left = asking.get(row.key) - 1; if (left) asking.set(row.key, left); else asking.delete(row.key); }
    });
    if (row.live && row.sub.poll) {
      polls.set(row.key, clock.now);
      // An error (an id the session does not hold) is not polled again until a reader asks anew.
      answered.then(json => { if (errorCode(json)) failed.add(row.key); else failed.delete(row.key); }, () => failed.add(row.key))
        .finally(() => { if (!clock.agent) setTimeout(pollCheck, periodOf(row) ?? 0); });
    }
    if (row.live && reader) {
      const by = readers.get(row.key) ?? new Map(), key = acquisitionKey(row), told = groups.get(key) ?? new Map(), group = groupOf(args);
      const { after, ...asked } = args ?? {};
      readers.set(row.key, by.set(reader, group));
      groups.set(key, told.set(group, asked));
    }
    return answered.then(json => { handled(row, args, json, cause); polled(row, args, json); return overlaid(row, json); });
  });
  // ---- a send that answers nothing, and its declared substitute (LLP 1133.004 D5, §7)
  const lists = declaredLists({ rows: () => byKey.values() }), setValues = new Map(), effects = [], notedUnsupported = new Set();
  // One clock entry for the next presentation. Equal deadlines keep posting order.
  const presentations = [];
  const presentationTimer = { presentation: true, once: true, i: order(),
    get due() { return unheard.length ? clock.now : (presentations.at(-1)?.at ?? Infinity) - reportTime(clock.now)[0]; },
    action() {
      if (!unheard.length) presentations.pop().present();
      hearOne();
      armPresentations();
      return true;
    }
  };
  function armPresentations() {
    const registered = clock.timers.indexOf(presentationTimer);
    if (presentations.length || unheard.length) {
      if (registered < 0) clock.timers.push(presentationTimer);
    } else if (registered >= 0) clock.timers.splice(registered, 1);
    if (!clock.agent) drive();
  }
  const up = updates({ lists, rows: () => byKey.values(), say, now, changed: state => listedChanged(state),
    raise: (row, event, tap, fields) => raise(`${extensionOf(row)}.${event}`, entryArgs(tap, fields), "app") });
  const rc = REACH ? reach({ say, announce: keys => reask(keys), preferred: key => preferred.get(key) }) : null;
  const listOf = row => [...byKey.values()].filter(r => extensionOf(r) === extensionOf(row) && r.sub.list).map(r => lists.state(r, r.sub.list.state));
  const applyEffect = (row, args) => {
    if (ar?.stops(row)) return null;
    const reached = rc?.effect(row, args, [...byKey.values()]);
    if (reached !== undefined) return reached;
    const name = declaredOf(row), sub = row.sub;
    if (sub.list) {
      // A registration's kind keys it beside its key (LLP 1133.017 §10).
      const fields = { ...Object.fromEntries(Object.keys(row.options ?? {}).map(k => [k, null])), ...args, ...(sub.list.kind ? { kind: sub.list.kind } : {}) };
      const refused = up.listing(sub.list, fields, row);
      if (refused) { say(`${name}: refused: ${refused}`); return { error: refused }; }
      const state = lists.state(row, sub.list.state);
      const entries = lists.get(state) ?? [], value = args[sub.list.key] ?? null, ref = nextTicket(), kind = sub.list.kind;
      // Notifications read an empty tag as no tag; other lists can name an entry "".
      const keyed = value != null && !(sub.list.launch === "notification" && value === "");
      const same = e => e.fields[sub.list.key] === value && e.fields.kind === kind, replaced = keyed ? entries.find(same)?.ref : null;
      const kept = keyed ? entries.filter(e => !same(e)) : entries;
      const entry = { ref, row, fields };
      if (replaced != null) entries.find(e => e.ref === replaced)?.cancelShow?.();
      kept.push(entry);
      lists.set(state, kept);
      say(`${name}: listed${typeof value === "string" ? ` (${value})` : ""} @${ref}`);
      const show = sub.list.show;
      if (show && onWeb(show)) {
        const instant = now(), future = fields[sub.list.at] > instant;
        fields.delivered = !future;
        const emit = () => raise(`${extensionOf(row)}.${show.event}`, keyedArgs(row, show, fields), "device", true);
        if (!future) { if (shown()) emit(); }
        else {
          const pending = { at: fields[sub.list.at], present() {
            delete entry.cancelShow;
            fields.delivered = true;
            if (shown()) emit();
          } };
          const index = presentations.findIndex(other => other.at <= pending.at);
          presentations.splice(index < 0 ? presentations.length : index, 0, pending);
          entry.cancelShow = () => { presentations.splice(presentations.indexOf(pending), 1); armPresentations(); };
          armPresentations();
        }
      }
      if (kind) wk.registered(ref, replaced);
      listedChanged(state);
    }
    // `"unlist": key`, or `{key, kind}` for the entries of one kind.
    const unlist = typeof sub.unlist === "object" ? sub.unlist?.key : sub.unlist, unkind = sub.unlist?.kind;
    if (unlist) {
      for (const state of listOf(row)) {
        lists.set(state, (lists.get(state) ?? []).filter(e => {
          const keep = (e.row.sub.list.launch === "notification" && args[unlist] === "")
            || e.fields[unlist] !== args[unlist] || (unkind != null && e.fields.kind !== unkind);
          if (!keep) e.cancelShow?.();
          return keep;
        }));
        listedChanged(state);
      }
      say(`${name}: unlisted`);
    }
    if (sub.update) return up.update(name, sub.update, args, row);
    if (sub.set) {
      const from = sub.set.from, given = from ? args[from] : undefined;
      const value = !from ? (sub.set.value ?? null) : given == null ? (sub.set.absent ?? null) : given === 0 ? (sub.set.zero ?? null) : given;
      setValues.set(`${extensionOf(row)}/${sub.set.state}`, value);
      say(`${name}: ${sub.set.state} ${JSON.stringify(value)}`);
    }
    return null;
  };
  // The declaration's `checks` every route holds a send to, as the runner's (LLP 1133.030 D2): exactly `one` of some
  // options, an instant option `after` now, options at least a `min`, options `nonEmpty`; each refused with its `error`.
  const checked = (row, args) => {
    const given = o => args?.[o] != null;
    for (const c of row.sub.checks ?? []) {
      const fails = Array.isArray(c.one) ? c.one.filter(given).length !== 1
        : typeof c.after === "string" ? typeof args?.[c.after] === "number" && (!Number.isFinite(args[c.after]) || args[c.after] <= now())
        : c.min ? Object.entries(c.min).some(([o, m]) => typeof args?.[o] === "number" && (!Number.isFinite(args[o]) || args[o] < m))
        : Array.isArray(c.nonEmpty) ? c.nonEmpty.some(o => typeof args?.[o] !== "string" || args[o] === "")
        : false;
      if (fails) return { error: c.error };
    }
    const at = row.sub.list?.at;
    return at && typeof args?.[at] === "number" && !Number.isFinite(args[at]) ? { error: "TypeError" } : null;
  };
  /** One call: done (`null`), refused (`{error}`), or held on the permission ticket until it is answered. */
  const effect = (row, args, from = Origin.cause(), scope = null) => withScope(scope, () => {
    const cause = Origin.from(from), origin = cause.origin, name = declaredOf(row);
    if (row.sub.memberOf) return Promise.resolve({ error: "NotSupportedError", message: `${row.key} is a member of ${row.sub.memberOf}: pass it to that call` });
    const originError = originRefused(row, cause);
    if (originError) return Promise.resolve(originError);
    const byValue = ceremonies.grants(row, args);
    if (byValue) { say(`${row.key}: refused, ${byValue.message}`); return Promise.resolve(byValue); }
    const absent = declaredUnsupported(row);
    if (!absent) {
      const undeclared = undeclaredRefusal(row, args);
      if (undeclared) { say(`${row.key}: refused, ${undeclared.message}`); return Promise.resolve(undeclared); }
    }
    const why = admit(row, args, cause);
    if (why) { if (why.startsWith("person-required")) Origin.personRequired?.(cause.owner); say(`${row.key}: refused, ${why}`); return Promise.resolve(why.startsWith("person-required") ? { error: "NotAllowedError", message: "person-required" } : { error: "NotAllowedError" }); }
    const member = mb.refused(row, args);
    if (member) { say(`${row.key}: refused, ${member.message}`); return Promise.resolve(member); }
    // A send that answers nothing does nothing on a target its declaration leaves out, on every route (LLP 1133.004 D5).
    if (absent) {
      if (!notedUnsupported.has(name)) { notedUnsupported.add(name); say(`${name}: not supported on web, where each call does nothing`); }
      return Promise.resolve({ error: "NotSupportedError" });
    }
    // A name the app binds another implementation over exists on the web, so each call is refused.
    if (unsupported(row)) { say(`${name}: refused: NotSupportedError`); return Promise.resolve({ error: "NotSupportedError" }); }
    const failed = checked(row, args);
    if (failed) { say(`${name}: refused: ${failed.error}`); return Promise.resolve(failed); }
    // An implementation that is its own substitute takes the call under the agent too, told so (LLP 1133.006 D8 item 4).
    const real = route(row) !== "substitute" ? viaImplementation(row, args, null, { origin, cause }) : null;
    if (real) return real.then(r => { if (errorCode(r)) say(`${name}: refused: ${errorCode(r)}`); return errorCode(r) ? r : null; });
    sp.resolveOf(row, args);
    const refused = sp.refusal(row, args);
    if (refused) { say(`${name}: refused: ${refused.error}`); return Promise.resolve(refused); }
    const update = row.sub.update && up.refusal(row.sub.update, args, row);
    if (update) { say(`${name}: refused: ${update.error}`); return Promise.resolve(update); }
    const p = permissionOf(row, args), state = p && row.sub.admission !== "none" ? stateOf(p.name) : null;
    if (state === "denied") { say(`${name}: refused: ${p.denied}`); return Promise.resolve({ error: p.denied }); }
    if (state === "prompt" && asks(row, true)) {
      // Only a person answers a prompt (LLP 1133.002 D12).
      if (origin !== "app") { Origin.personRequired?.(cause.owner); say(`${row.key}: refused, person-required (${origin} origin)`); return Promise.resolve({ error: p.denied }); }
      return new Promise(resolve => { const h = { ticket: nextTicket(), row, args, resolve, permission: p.name }; effects.push(h); say(`device permission ${h.ticket} held (agent)`); });
    }
    const device = dv?.effect(row, args);
    if (device !== undefined) { if (errorCode(device)) say(`${name}: refused: ${errorCode(device)}`); return Promise.resolve(device); }
    const done = applyEffect(row, args);
    if (done === null) sp.effected(row, args, origin);
    return Promise.resolve(done);
  });
  const settleEffects = (name, state) => {
    if (state === "prompt") return;
    for (const h of effects.filter(h => h.permission === name)) {
      effects.splice(effects.indexOf(h), 1);
      const next = permissionOf(h.row, h.args), nextState = next && stateOf(next.name);
      if (state === "granted" && nextState === "prompt" && next.name !== name) {
        h.permission = next.name; h.ticket = nextTicket(); effects.push(h);
        say(`device permission ${h.ticket} held (agent)`);
      } else if (state === "granted" && nextState !== "denied") h.resolve(applyEffect(h.row, h.args));
      else {
        const p = state === "granted" ? next : permissionNamed(h.row, name);
        say(`${declaredOf(h.row)}: refused: ${p.denied}`); h.resolve({ error: p.denied });
      }
    }
  };
  for (const row of byKey.values()) if (row.send && row.sub.effect) Hosts[row.source] = Object.assign((from, record) => { effect(row, object(record, row.options) ?? {}, from); }, { cause: true, origin: true });
  if ([...byKey.values()].some(r => r.sub.list?.due?.into)) clock.listedDue = ms => up.due(reportTime(ms)[0] + ms);
  const delivered = e => { if (e.row.sub.list.show && typeof e.fields.delivered === "boolean") return e.fields.delivered; if (e.row.sub.list.due?.into) return e.fields.delivered !== false; const at = e.row.sub.list.at, t = at ? e.fields[at] : null; return t == null || t <= now(); };
  // A source declared `"listed"` answers from a list: asked again when it changes.
  const watchers = new Map();
  const listedChanged = state => {
    for (const tell of watchers.get(state) ?? []) tell();
    const keys = [...byKey.values()].filter(r => r.sub.listed && lists.state(r, r.sub.listed.state) === state).map(r => r.key);
    if (keys.length) reask(keys);
  };
  wk = wakes({ events, say, value, lists, changed: listedChanged, toEpoch: ms => reportTime(ms)[0] + ms,
    onLine: () => (globalThis.exact?.page?.read?.().online ?? globalThis.navigator?.onLine) !== false,
    run: (f, invId) => Origin.as(Origin.wakeCause(invId), f) });
  Origin.wakeLive = id => wk.live(id);
  // ---- events (LLP 1133.004 D6)
  const unheard = [];
  const ar = ARRIVALS ? arrivals({ rows: () => [...byKey.values()], held, preferred, release: (h, json) => { say(`device ${capability(h)} ${h.ticket} retired`); release(h, json); },
    raise: (key, args) => raise(key, args, "device"), say, valueOf }) : null;
  const raise = (key, args, from, clocked = false) => {
    const declared = events[key];
    if (!declared) return say(`${key}: no handler hears it`);
    const [, raised, bound] = declared;
    if (raised === "wake") return say(`${key}: a wake raises it, at the platform's call`);
    unheard.push({ key, clocked, args: Array.isArray(args) ? args : [], origin: raised === "activation" ? from : "device" });
    // Each event's own bound: past it, its own oldest is dropped.
    while (unheard.filter(q => q.key === key).length > bound) { const old = unheard.splice(unheard.findIndex(q => q.key === key), 1)[0]; say(`${key}: dropped (${typeof old.args[0] === "string" ? old.args[0] : JSON.stringify(old.args[0] ?? null)})`); }
    say(`${key}: raised`);
    if (clocked) armPresentations();
    else queueMicrotask(hear);
  };
  const hear = () => {
    while (unheard.length && !unheard[0].clocked) hearOne();
    if (unheard[0]?.clocked) armPresentations();
  };
  const hearOne = () => {
    if (unheard.length) {
      const { key, args, origin: from } = unheard.shift(), [action, , , types, name] = events[key];
      let values;
      try { values = types.map((t, i) => value(args[i] ?? null, t, key)); } catch (e) { say(`${key}: refused: ${e.message}`); return; }
      say(`${key}: heard by ${name}`);
      Origin.as(from === "app" ? Origin.person() : Origin.device(), () => action()(...values));
    }
  };
  /** An entry's click (§7): its `navigate` field opened, else its event raised as an activation. */
  // An entry's tap's event arguments: each a field of the entry, an object of its fields (or literals, where a value
  // is no field's name), or a literal.
  const entryArgs = (tap, entry) => (tap.args ?? []).map(a => typeof a === "string" ? entry[a] ?? null
    : a && typeof a === "object" ? Object.fromEntries(Object.entries(a).map(([k, f]) => [k, typeof f === "string" ? entry[f] ?? null : f])) : a);
  const keyedArgs = (row, event, entry) => {
    const key = row.sub.list.key;
    return entryArgs(event, key && entry[key] == null ? { ...entry, [key]: "" } : entry);
  };
  const activate = (row, entry, ref) => {
    const tap = row.sub.list.tap ?? {}, location = tap.navigate ? entry[tap.navigate] : null;
    if (typeof location === "string") { navigateRoot(locationOf(location)); return { ref, navigate: location, delivery: "substituted" }; }
    if (!tap.event) return { ref, delivery: "substituted" };
    // In every keyed list, an entry posted without its key is tapped with "" for it (the Notifications API's untagged `tag`).
    raise(`${extensionOf(row)}.${tap.event}`, keyedArgs(row, tap, entry), "app");
    return { ref, event: tap.event, delivery: "substituted" };
  };
  // The handlers a handle's work may call back (LLP 1133.016 D15 item 1): those its call's `handlers` path lists
  // (`tools[].name`), or those of the handle its `handlersFrom` option names, joined with the granting call's cause
  // (runner `modules/invoke.rs`). A call back for any other is refused.
  const handlers = new Map();
  const handled = (row, args, json, cause) => {
    if (errorCode(json) || !(row.sub.handlers || row.sub.handlersFrom)) return;
    const prior = row.sub.handlersFrom ? handlers.get(args?.[row.sub.handlersFrom]) : null;
    const names = row.sub.handlers ? handlesAt(args, row.sub.handlers) : [...(prior?.names ?? [])];
    const grantCause = prior?.cause ? Origin.join(cause, prior.cause) : cause;
    for (const id of Object.keys(row.sub.handles ?? {}).flatMap(path => handlesAt(json, path))) handlers.set(id, { names: new Set(names), cause: grantCause });
  };
  // `invoke(handle, handler, args)`: the data module's handler run for the handle's work, under `modelTool` joined
  // with the handle's granting cause (stripped of any invocation id).
  const invoker = extension => (handle, handler, args) => {
    const at = `${extension}: ${handler} for ${handle}`, grant = handlers.get(handle);
    if (!grant?.names.has(handler)) { say(`${at}: refused, no call made for it lists the handler`); return Promise.resolve({ error: "NotAllowedError" }); }
    const started = clock.now, cause = Origin.join(Origin.withoutInvocation(grant.cause ?? Origin.person()), Origin.modelTool());
    say(`${at}: run, tool:model:${handle}`);
    let run;
    try { run = data.tool?.(handler, args ?? {}, Store, cause); } catch (e) { run = Promise.reject(e); }
    if (!run) { say(`${at}: refused, the data module's \`tools\` has no \`${handler}\``); return Promise.resolve({ error: "NotFoundError" }); }
    return run.then(v => {
      const text = JSON.stringify(v ?? null);
      say(`${at}: answered ${new TextEncoder().encode(text).length} bytes in ${clock.now - started} ms`);
      return { text };
    }, e => {
      say(`${at}: failed: ${e?.message ?? e}`);
      return { error: typeof e?.code === "string" ? e.code : "OperationError", message: String(e?.message ?? e) };
    });
  };
  // A poll that ends with its answer (`poll.while`, LLP 1133.016 D15 item 3): whether each argument group's last
  // answer is one the declaration polls on. While no reader's is, the clock does not ask; an announcement does.
  const within = new Map();
  const polled = (row, args, json) => {
    const w = row.sub.poll?.while;
    if (!w || !row.live) return;
    const by = within.get(row.key) ?? within.set(row.key, new Map()).get(row.key);
    by.set(groupOf(args), !errorCode(json) && Object.entries(w).every(([field, values]) => values.includes(json?.[field])));
  };
  const pollEnded = row => {
    const by = within.get(row.key), groups = [...(readers.get(row.key)?.values() ?? [])];
    return !!row.sub.poll?.while && !!by && groups.length > 0 && groups.every(g => by.get(g) === false);
  };
  // Polled live sources (LLP 1133.009 D10 item 7, as the runner's `modules/poll.rs`): asked again each period of the
  // option `poll` names (or its default) while a reader reads them, once after an advance that crossed a period, and
  // on the live clock once a period. No plan timer: a poll never stops a jump, which waits for the ask it made
  // (`polling`). At most one ask of a source is in flight.
  const polls = new Map(), asking = new Map(), failed = new Set();
  const periodOf = row => {
    const option = typeof row.sub.poll === "string" ? row.sub.poll : row.sub.poll?.option;
    // A reader that names no handle (every handle option empty) reads nothing a poll would change.
    const handles = row.sub.handleOptions ?? [], all = [...(readers.get(row.key)?.values() ?? [])].map(a => JSON.parse(a));
    const polling = all.filter(a => !handles.length || handles.some(h => typeof a[h] === "string" && a[h] !== ""));
    if (all.length && !polling.length) return null;
    const asked = polling.map(a => a[option]).filter(ms => typeof ms === "number" && ms > 0);
    return asked.length ? Math.min(...asked) : row.sub.poll?.default > 0 ? row.sub.poll.default : null;
  };
  const pollCheck = () => {
    time(); // on the live clock, the wall's time: a page with no timer moves no clock
    const due = [...polls].filter(([key, last]) => {
      const row = byKey.get(key), period = periodOf(row);
      return period != null && (route(row) !== "substitute" || sampled.sampled(row) || dv?.role(row)) && !asking.has(key) && !failed.has(key) && !pollEnded(row) && live.has(key) && clock.now - last >= period;
    }).map(([key]) => key);
    for (const key of due) { polls.set(key, clock.now); say(`poll ${key}`); }
    if (due.length) reask(due);
  };
  let pollQueued = false;
  Clocked.push(() => { if (!pollQueued && polls.size) { pollQueued = true; queueMicrotask(() => { pollQueued = false; pollCheck(); }); } });
  // Admission (LLP 1133.002 D14, LLP 1133.035 D16): why the call is refused, or null.
  const admit = (row, args, cause) => {
    const sub = row.sub, lines = activeGrants().split("\n").map(l => l.trim().split(/\s+/)[0]);
    const granted = v => typeof v === "string" ? lines.includes(v) : Array.isArray(v) ? v.some(l => lines.includes(l)) : true;
    const g = sub.nameGrants;
    // An empty list needs no line (a picker's, LLP 1133.018 D4).
    if (Array.isArray(g) && g.length && !granted(g)) return `grant-missing (${g.join(" or ")})`;
    if (g && !Array.isArray(g) && typeof g === "object") {
      for (const [arg, line] of Object.entries(g)) {
        if (given(args, arg) && !granted(line)) return `grant-missing (${arg}= needs ${[line].flat().join(" or ")})`;
      }
    }
    if (Array.isArray(g) && g.length > 1 && !ownedCall(row)) {
      const p = permissionOf(row, args);
      if (p?.grants?.length && !granted(p.grants)) return `grant-missing (permission ${p.name ?? ""})`;
    }
    const grantSet = activeGrantSet();
    // A path option is the app's own file, within its `fs.read` or `fs.write` lines (LLP 1133.009 D10 item 4); each
    // of a list's (LLP 1133.024 D16); a keyed shape's path keys (`keys`), each item's (LLP 1133.006 D8 item 3). One
    // declared a `directory` names a directory, an app root itself included, with or without one trailing `/`.
    for (const [option, path] of Object.entries(sub.paths ?? {})) {
      const capability = `fs.${path.access}`, value = args?.[option];
      for (const given of path.keys ? [value].flat().flatMap(item => path.keys.map(k => item?.[k])) : [value].flat()) {
        if (typeof given !== "string") continue;
        const at = path.directory ? given.replace(/\/$/, "") : given;
        if (!(appPath(path.directory ? at + "/f" : at) && coversPath(grantSet, capability, at))) return `grant-missing (${option}=${given} needs ${capability})`;
      }
    }
    const recordWhy = admitRecords(sub, args, grantSet, admitsNetwork, coversPath, appPath);
    if (recordWhy) return recordWhy;
    if (sub.origin === "input" && (!Origin.inputStarted(cause) || !shown())) return `person-required (${cause.origin} origin)`;
    const applies = !sub.when || Object.entries(sub.when).every(([k, v]) => args?.[k] === v);
    if (applies && Array.isArray(sub.origin?.none)) {
      const hit = sub.origin.none.find(word => Origin.has(cause, word));
      if (hit) return `person-required (a ${hit} among its causes)`;
    }
    // `{whenAny, is: "app"}`: only a call giving one of those options is held to `app` (LLP 1133.012 D12 item 5).
    const appOnly = sub.origin?.whenAny ? sub.origin.whenAny.some(a => given(args, a)) : sub.origin === "app";
    if (applies && appOnly && !Origin.persons(cause)) return `person-required (${cause.origin} origin)`;
    if (applies && sub.foreground && (Origin.has(cause, "action") || !shown())) return "not in the foreground";
    return null;
  };
  // Presence is not delegable (LLP 1133.010 D12): `person` fails before grants and colour parsing.
  const originRefused = (row, cause) => {
    const { origin } = cause;
    if (row.sub.origin !== "person" || origin === "app") return null;
    Origin.personRequired?.(cause.owner);
    say(`${row.key}: refused, person-required (${origin} origin)`);
    return { error: "PERMISSION_DENIED", message: "person-required" };
  };
  // Admitted, then what answers: `{now}`, `{hold}`, or `{forward}` (the implementation).
  const admitted = (row, args, cause, send, timeout, scope = null) => withScope(scope, () => {
    const origin = cause.origin;
    // A member is an option of its owner's call, never a call of its own (LLP 1133.014 D10 item 1).
    if (row.sub.memberOf) return { now: { error: "NotSupportedError", message: `${row.key} is a member of ${row.sub.memberOf}: pass it to that call` } };
    const originError = originRefused(row, cause);
    if (originError) return { now: originError };
    // A grant matched by the argument's value fails with its own code (`SecurityError` for an RP ID, LLP 1133.011 D6).
    const byValue = ceremonies.grants(row, args) ?? (row.sub.ceremony?.asks ? paySheets?.admit(row, args) : null);
    if (byValue) { say(`${row.key}: refused, ${byValue.error}: ${byValue.message}`); return { now: byValue }; }
    const undeclared = undeclaredRefusal(row, args);
    if (undeclared) { say(`${row.key}: refused, ${undeclared.message}`); return { now: undeclared }; }
    const why = admit(row, args, cause);
    if (why) { if (why.startsWith("person-required")) Origin.personRequired?.(cause.owner); say(`${row.key}: refused, ${why}`); return { now: why.startsWith("person-required") ? { error: "NotAllowedError", message: "person-required" } : { error: "NotAllowedError" } }; }
    const member = mb.refused(row, args);
    if (member) { say(`${row.key}: refused, ${member.message}`); return { now: member }; }
    const r = route(row);
    if (r === "real") return { forward: true };
    const p = permissionOf(row, args);
    // Under the agent: the web's own restriction, then the permission's ticket, a sheet's or the raise's (LLP 1133.018
    // D13 item 4); else the implementation.
    const agentDecision = () => unsupported(row, send) ? { now: { error: "NotSupportedError" } }
      : ownedCall(row) ? { forward: true }
      : decidePermission(row, send, p, args) ?? (send && row.sub.choose ? { hold: "choose" } : null) ?? (send && row.sub.raise ? decide(row, send, args) : null) ?? { forward: true };
    const deviceDecision = () => unsupported(row, send) ? { now: { error: "NotSupportedError" } } : decidePermission(row, send, p, args) ?? dv?.decide(row, args);
    let d = r === "agent" ? agentDecision() : dv?.role(row) ? deviceDecision() : decideTimed(row, send, timeout, args);
    // A name whose grants are per argument asks permission only for an argument it was given (LLP 1133.009 D3).
    const g = row.sub.nameGrants, asks = !g || Array.isArray(g) || Object.keys(g).some(a => given(args, a));
    if (d.hold === "permission" && !asks) d = r === "agent" ? { forward: true } : { now: { error: "TypeError" } };
    // Only a person answers a prompt (D12).
    if (d.hold === "permission" && origin !== "app") { Origin.personRequired?.(cause.owner); say(`${row.key}: refused, person-required (${origin} origin)`); return { now: { error: p.denied } }; }
    return d;
  });
  // The last reader of a live source gone, its acquisition stops (D5).
  After.push(() => {
    const acquisitions = new Map(), active = Resources.filter(r => !r.gone && !r.asleep), names = new Set(active.map(r => r.name));
    for (const key of live) {
      const row = byKey.get(key), provider = acquisitionKey(row);
      (acquisitions.get(provider) ?? acquisitions.set(provider, []).get(provider)).push(row);
      for (const name of readers.get(key)?.keys() ?? []) if (!names.has(name)) readers.get(key).delete(name);
    }
    for (const [provider, rows] of acquisitions) {
      const row = rows[0], wanted = rows.filter(row => active.some(r => r.source === row.source) || (globalThis.exact?.moduleReaders?.(row.key, active) ?? []).length);
      if (rows.some(row => asking.has(row.key) || active.some(r => r.source === row.source && r.ticket))) continue;
      if (!wanted.length) {
        for (const row of rows) { live.delete(row.key); readers.delete(row.key); polls.delete(row.key); sampled.release(row.key); }
        groups.delete(provider);
        implementation(row)?.then(impl => impl?.release?.(declaredOf(row)));
        continue;
      }
      const current = new Set(wanted.flatMap(row => [...readers.get(row.key)?.values() ?? []])), told = groups.get(provider);
      for (const [group, was] of [...told ?? []]) if (!current.has(group)) {
        told.delete(group); say(`release ${row.key} ${group}: no reader asks with it`);
        implementation(row)?.then(impl => impl?.releaseArgs?.(declaredOf(row), was));
      }
      for (const row of rows) if (!wanted.includes(row)) { live.delete(row.key); readers.delete(row.key); polls.delete(row.key); sampled.release(row.key); }
    }
  });
  const reserved = (data.reserved ??= {});
  // Handles (LLP 1133.009 D6, D10 item 10): a reply naming the objects a call made is the call's until delivered. A
  // reply to a call its reader or mutation asked again before it landed is dropped, and its implementation told to
  // dispose of them. (The runner also disposes of a refused commit's; here no commit refuses a module's answer.)
  const asked = new Map();
  const disposeDropped = (row, json, name, n) => {
    if (asked.get(name) === n || !row.sub.handles || errorCode(json)) return;
    const ids = Object.keys(row.sub.handles).flatMap(path => handlesAt(json, path));
    if (!ids.length) return;
    say(`dispose ${extensionOf(row)} ${ids.join(", ")}: its reply was dropped`);
    implementation(row)?.then(impl => impl?.dispose?.(ids));
  };
  // A sampled source's reader (LLP 1133.013 D5): the implementation is passed the reader's cursor as `after`; the
  // substitute answers the reader's grid. Either answer moves the cursor.
  const sampledAnswer = (row, d, args, reader) => {
    if (d.forward) { const after = sampled.cursor(row, reader); if (after !== undefined) args.after = after; return d; }
    if (d.hold || errorCode(d.now) || route(row) !== "substitute") return d;
    // Polled as an implementation's reader is: each period's ask answers that period's samples.
    live.add(row.key);
    readers.set(row.key, (readers.get(row.key) ?? new Map()).set(reader, groupOf(args)));
    polls.set(row.key, clock.now);
    const json = sampled.substitute(row, args, reader);
    sampled.answered(row, reader, json);
    return { now: json };
  };
  for (const row of byKey.values()) {
    reserved[row.source] = (_, args, name) => {
      supersede(row, name);
      const given = sampled.clamp(row, args?.[0] !== undefined ? object(args[0], row.options) : {}, say);
      sp.resolveOf(row, given);
      const timeout = row.send ? timeoutOf(row, args) : null, reader = row.send ? null : name;
      const cause = Origin.cause(), origin = cause.origin;
      let d = admitted(row, given, cause, row.send, timeout);
      const spanned = sp.admitted(row, given, origin, d);
      if (spanned) return spanned.then(json => answer(row, json, name));
      const n = (asked.get(name) ?? 0) + 1;
      asked.set(name, n);
      if (reader && sampled.sampled(row)) d = sampledAnswer(row, d, given, reader);
      if (d.forward && row.send && row.sub.gesture && ready.has(extensionOf(row))) {
        const impl = ready.get(extensionOf(row)), declared = declaredOf(row);
        if (impl?.[declared]) {
          // Registered for `cancel` as `viaImplementation` registers, the call staying in the press's dispatch.
          const request = ++requests, callbacks = (row.sub.handlerOptions ?? []).map(o => given?.[o]).filter(h => typeof h === "string");
          if (callbacks.length) handlers.set(`request:${request}`, { names: new Set(callbacks), cause });
          if (impl.cancel) forwarded.set(name, { key: row.key, request, impl });
          return Promise.resolve(impl[declared](given, { origin, request }))
            .finally(() => { handlers.delete(`request:${request}`); if (forwarded.get(name)?.request === request) forwarded.delete(name); })
            .then(json => { handled(row, given, json, cause); return answer(row, json, name); });
        }
      }
      if (d.forward) return viaImplementation(row, given, reader, { name, origin, cause }).then(json => { disposeDropped(row, json, name, n); if (reader) sampled.answered(row, reader, json); return answer(row, json, name); });
      // `call.wanted`: whether the mutation still wants the reply (rt.js `reply`), which a payment sheet reads.
      if (d.hold) {
        const call = {};
        const p = hold(row, d.hold, name, false, timeout, route(row) === "agent" ? sheet => viaImplementation(row, given, reader, { name, sheet, origin, cause }) : null, given, () => call.wanted?.() ?? true);
        p.call = call;
        return p;
      }
      // A name refused now fails its mutation or resource, as on native, rather than the action that sent it or the
      // commit that read it: a source absent on the web shows its `else` (LLP 1133.025 D14).
      return errorCode(d.now) ? Promise.resolve().then(() => answer(row, d.now, name)) : answer(row, d.now, name);
    };
  }
  // `allow` sets the status fields the app's grant line names (its approximate grant reads `approximate`).
  const allow = name => {
    const grants = (data.grants ?? "").split("\n").map(l => l.trim().split(/\s+/)[0]);
    for (const row of byKey.values()) {
      if (row.sub.permission?.name !== name || !isStatus(row)) continue;
      const status = { ...(valueOf(row) ?? {}) };
      delete status[row.sub.permission.field]; // the state is the permission's
      for (const [field, byLine] of Object.entries(row.sub.permission.allow ?? {})) {
        const line = Object.keys(byLine).filter(l => grants.includes(l)).sort((a, b) => b.length - a.length)[0];
        if (line) status[field] = byLine[line];
      }
      preferred.set(row.key, status);
    }
  };
  const setPermission = (name, state) => {
    permission.set(name, state);
    say(`permission ${name}: ${state}`);
    // The substitute stands for the browser's permission of each address space (LLP 1133.036 D19).
    if (name === "local-network" || name === "loopback-network") setSpaceState(name === "local-network" ? "local" : "loopback", state);
    if (state === "granted") allow(name);
    for (const h of [...held]) {
      if (h.permission !== name) continue;
      const p = permissionNamed(h.row, h.permission), fails = denialFails(p, h.args) && !(h.send && h.row.sub.deniedAnswers);
      if (state === "denied" && fails) { release(h, { error: p.denied }); continue; }
      if ((state !== "granted" && state !== "denied") || h.waits !== "permission") continue;
      if (h.send && !h.kept() && !h.row.sub.ceremony) { say(`${h.row.key}: its call was let go`); letGo(h); continue; }
      // A call that needs another permission too asks it next (`getUserMedia(audio=true, video=true)`).
      const next = permissionOf(h.row, h.args);
      if (next && next.name !== name) {
        const d = decidePermission(h.row, h.send, next, h.args);
        if (d?.now) { release(h, d.now); continue; }
        if (d?.hold) { h.permission = next.name; h.ticket = nextTicket(); say(`device ${capability(h)} ${h.ticket} held (agent)`); continue; }
      }
      if (h.forward) { releaseForward(h); continue; }
      const d = decideTimed(h.row, h.send, h.timeout, h.args);
      if (d.hold) { h.waits = d.hold; h.ticket = nextTicket(); h.deadline = d.hold === "value" && h.timeout != null ? clock.now + h.timeout : null; say(`device ${capability(h)} ${h.ticket} held (agent)`); ar?.claimed(h); } else release(h, d.now);
    }
    settleEffects(name, state);
    reask([...byKey.values()].filter(r => permissionNamed(r, name)).map(r => r.key));
  };
  const settleValues = () => {
    for (const h of held.filter(h => h.waits === "value")) {
      const from = sibling(h.row, h.row.sub.from), v = from && prefers(from);
      if (v !== undefined) release(h, v);
    }
  };
  // The agent's value: JSON, or the `short` form, numbers by comma into the declared paths.
  const typed = (row, text) => {
    let v;
    try { v = JSON.parse(text); } catch {}
    if (v === null || typeof v !== "object" || Array.isArray(v)) {
      const short = row.sub.short ?? [], parts = String(text).split(","), numbers = parts.map(Number);
      if (!short.length || numbers.length > short.length || numbers.some(n => !isFinite(n) || parts.some(p => !p.trim()))) {
        throw new Failed(`${row.key}: type its JSON${short.length ? `, or ${short.join(",")}` : ""}`);
      }
      v = {};
      short.forEach((path, i) => { if (i < numbers.length) fill(v, path, numbers[i]); });
    }
    value(filled(row, v), row.type, row.key);
    return v;
  };
  // A call from data code (ts-data.js `__exact_module`): JSON, as the native runtime answers it.
  // `kept`: whether the answer that made the call still wants its reply; a registration it no longer does is disposed of (D11).
  function callData(body, kept, startedByInput, scope) {
    const row = byKey.get(ownedKey(`${body.extension}.${body.source ?? body.send}`, body.owner));
    if (!row || row.send !== !!body.send) return Promise.resolve({ error: "NotSupportedError" });
    let raw = body.args ?? {}; try { raw = structuredClone(raw); } catch { raw = { ...raw }; }
    const args = sampled.clamp(row, raw, say);
    sp.resolveOf(row, args);
    const timeout = row.send ? timeoutOf(row, args) : null, reader = !row.send && sampled.sampled(row) ? `data ${groupOf(args)}` : null;
    const base = Origin.dataCause(body.cause ?? (body.origin ? Origin.from(body.origin) : null));
    const cause = startedByInput ? Origin.withInput(base, true) : base, origin = cause.origin;
    if (row.sub.effect) return effect(row, args, cause, scope);
    let d = admitted(row, args, cause, row.send, timeout, scope);
    const spanned = sp.admitted(row, args, origin, d);
    if (spanned) return spanned.then(json => complete(json, row.type));
    if (reader) d = sampledAnswer(row, d, args, reader);
    if (d.forward) return viaImplementation(row, args, null, { origin, cause, kept }).then(json => { if (reader) sampled.answered(row, reader, json); return complete(kept() ? json : ceremonies.dropped(row, json), row.type); });
    if (d.hold) return hold(row, d.hold, row.key, true, timeout, route(row) === "agent" ? sheet => viaImplementation(row, args, null, { origin, cause, sheet }) : null, args, kept);
    say(`native ${row.key} (${route(row) === "substitute" ? "substituted" : "refused"})`);
    if (row.sub.ceremony || row.sub.records) ceremonies.record({ row, args }, errorCode(d.now) ?? "recorded");
    return Promise.resolve(complete(d.now, row.type));
  }
  Origin.callData = callData;
  if (AGENT_ADMITTED) (globalThis.exact ??= {}).extensions = {
    // A polled source's ask in flight: what a jump waits for (agent.js).
    polling: () => [...asking.keys()].some(key => byKey.get(key).sub.poll),
    // Sends answered after a span (spans.js): no request a settle waits on, and when the soonest ends.
    spans: () => sp.count(),
    spanDue: () => sp.next(),
    // `state.extensions` (LLP 1133.002 §6), as the runner's `extensions_json` writes it.
    state() {
      const out = {};
      for (const row of byKey.values()) {
        const [extension, declared] = [row.key.slice(0, row.key.indexOf(".")), row.key.slice(row.key.indexOf(".") + 1)];
        const e = out[extension] ??= { bound: !clock.agent && !!bound[extension], preferred: {}, readers: {}, held: [] };
        if (route(row) === "agent") e.agent = true;
        if (row.sub.owner) (e.names ??= {})[declared] = { owner: row.sub.owner, route: route(row) };
        // Each permission by name; `permission` too where it has one.
        for (const p of permissionsOf(row)) (e.permissions ??= {})[p.name] = stateOf(p.name);
        const names = Object.keys(e.permissions ?? {});
        if (names.length === 1) e.permission = e.permissions[names[0]]; else delete e.permission;
        if (preferred.has(row.key)) e.preferred[declared] = preferred.get(row.key);
        if (!row.send) e.readers[declared] = [...new Set([...Resources.filter(r => r.source === row.source || r.watches?.has(row.key)).map(r => r.name), ...(globalThis.exact?.moduleReaders?.(row.key) ?? [])])];
        for (const h of held.filter(h => h.row === row && !h.queued)) e.held.push({ ticket: h.ticket, name: declared, origin: "app", waits: h.waits });
        for (const h of effects.filter(h => h.row === row)) e.held.push({ ticket: h.ticket, name: declared, origin: "app", waits: "permission" });
      }
      for (const q of unheard) {
        const extension = q.key.split(".")[0], e = out[extension] ??= { bound: false, preferred: {}, readers: {}, held: [] };
        (e.queued ??= []).push({ event: q.key.split(".")[1], args: q.args, origin: q.origin });
      }
      for (const extension of viewWords.keys()) {
        const e = out[extension] ??= { bound: !clock.agent && !!bound[extension], preferred: {}, readers: {}, held: [] };
        e.preferred = preferredOf(extension);
        if (clock.agent) e.agent = true;
      }
      // An extension may load before its first call (`start: load`).
      for (const [extension, impl] of ready) if (impl && !out[extension]) out[extension] = { bound: !clock.agent && !!bound[extension], preferred: {}, readers: {}, held: [] };
      // What a loaded implementation discloses of its own (`state()`: a language model's sessions, LLP 1133.016 §9).
      for (const [extension, e] of Object.entries(out)) {
        Object.assign(e, sampled.state(extension));
        sp.state(extension, e);
        dv?.state(extension, e);
        rc?.state([...byKey.values()].filter(r => extensionOf(r) === extension), e);
        ar?.state(extension, e);
        const own = ready.get(extension)?.state?.();
        if (own) e.implementation = own;
      }
      for (const [h, entry] of listed) (out[extensionOf(h.row)].ceremonies ??= []).push(entry);
      for (const [extension, c] of pictureCounts) if (out[extension]) out[extension].pictures = { ...c };
      return out;
    },
    // A package's emit, as its context raises it: the device's (the tests' way in, the agent binding no implementation).
    raiseForTests: (key, args = []) => raise(key, args, "device"),
    // Each declared list and value, by its state name (§7), for the agent's top-level state.
    declared() {
      const out = {};
      for (const row of byKey.values()) {
        if (row.sub.list) out[row.sub.list.state] = (lists.get(lists.state(row, row.sub.list.state)) ?? []).map(e => ({ ...e.fields, delivered: delivered(e), ref: e.ref, ...wk.fields(e) }));
        if (row.sub.set && !declaredUnsupported(row)) out[row.sub.set.state] = setValues.get(`${extensionOf(row)}/${row.sub.set.state}`) ?? null;
      }
      return out;
    },
    // A relaunched page's launch flag (`--notification '<entry>'`): the entry as its tap would deliver it.
    // `state.wake` (LLP 1133.017 §10).
    wake: () => wk.state(),
    launch(req) {
      // `--wake '<entry>'`: a registration a cold wake runs for.
      if (req.launch === "wake") {
        let entry;
        try { entry = typeof req.entry === "string" ? JSON.parse(req.entry) : req.entry; } catch (e) { return { error: `--wake: not JSON: ${e.message}` }; }
        const row = [...byKey.values()].find(r => r.sub.list?.kind === entry?.kind && r.sub.list?.tap?.as === "wake");
        return row ? wk.launch(row, entry, nextTicket()) : { error: `--wake: no module of this app lists registrations of kind \`${entry?.kind}\`` };
      }
      const row = [...byKey.values()].find(r => r.sub.list?.launch === req.launch);
      if (!row) return { error: `--${req.launch}: no module of this app lists entries a launch hands over` };
      let entry;
      try { entry = typeof req.entry === "string" ? JSON.parse(req.entry) : req.entry; } catch (e) { return { error: `--${req.launch}: not JSON: ${e.message}` }; }
      say(`launch --${req.launch}`);
      return activate(row, entry ?? {}, 0);
    },
    call: (body, kept = () => true, startedByInput = false, scope = null) => callData(body, kept, startedByInput, scope),
    holds: () => [...held.filter(h => !h.queued).map(h => ({ name: h.name, ticket: h.ticket, device: { capability: capability(h),
      args: h.waits === "permission" ? { capability: h.permission, request: declaredOf(h.row), origin: "app" } : h.waits === "ceremony" ? ceremonies.args(h)
        : h.waits === "check" ? { request: declaredOf(h.row), origin: "app" }
        // A sheet shows what the call asked (the properties, the event).
        : h.waits === "choose" ? { request: declaredOf(h.row), origin: "app", options: h.args ?? {} } : h.waits === "device" ? dv?.ticket(h)?.args : { request: declaredOf(h.row) } } })),
      ...effects.map(h => ({ name: h.row.key, ticket: h.ticket, device: { capability: "permission", args: { capability: h.permission, request: declaredOf(h.row), origin: "app" } } }))],
    // `tap @t allow|deny|cancel`, `type @t <value>`, `tap @ref` on a listed entry; undefined for a ticket that is not a module's.
    answer(req) {
      const entry = req.op === "tap" && [...lists.values()].flat().find(e => e.ref === req.ticket);
      if (entry) {
        if (!delivered(entry)) return { error: `@${req.ticket} is not delivered yet: advance the clock past its time` };
        // A registration's tap is a wake, and leaves it listed; a call's takes the person's choice and leaves it listed.
        if (entry.row.sub.list.tap?.as === "wake") return wk.tap(entry);
        if (req.choice != null || up.chooses(entry)) return req.choice == null ? { error: `@${req.ticket} takes a choice: tap @${req.ticket} <choice>` } : up.choose(entry, req.choice);
        const state = lists.state(entry.row, entry.row.sub.list.state);
        lists.set(state, lists.get(state).filter(e => e !== entry));
        say(`${entry.row.sub.list.state} @${req.ticket}: tapped`);
        return activate(entry.row, entry.fields, req.ticket);
      }
      const e = effects.find(x => x.ticket === req.ticket);
      if (e) {
        if (req.op !== "tap" || !["allow", "deny", "cancel"].includes(req.choice)) return { error: `@${e.ticket} (permission): tap takes cancel | allow | deny` };
        say(`device permission ${e.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
        if (req.choice === "cancel") { effects.splice(effects.indexOf(e), 1); say(`${declaredOf(e.row)}: refused: ${permissionNamed(e.row, e.permission).denied}`); e.resolve({ error: permissionNamed(e.row, e.permission).denied }); }
        else setPermission(e.permission, req.choice === "allow" ? "granted" : "denied");
        return { ticket: req.ticket, capability: "permission", answered: req.choice, delivery: "substituted" };
      }
      const h = held.find(x => x.ticket === req.ticket);
      if (!h) return undefined;
      const cap = capability(h);
      if (h.waits === "ceremony" && h.row.sub.ceremony.asks) return paySheets?.answer(h, req);
      if (h.waits === "ceremony") {
        const c = h.row.sub.ceremony;
        if (req.op === "tap") {
          const choices = [...new Set([...Object.keys(c.choices ?? {}), ...mb.choices(h.row)])];
          if (req.choice !== "cancel" && !choices.includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes ${["cancel", ...choices].join(" | ")}, not ${req.choice}` };
          say(`device ${cap} ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
          release(h, mb.tapped(h.row, h.args, req.choice) ?? (req.choice === "cancel" ? c.cancel : c.choices?.[req.choice]) ?? { error: "NotAllowedError" });
          return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
        }
        let v;
        try { v = JSON.parse(req.text); } catch {}
        const member = mb.typed(h.row, h.args, v);
        if (member) return { error: `@${h.ticket}: ${member}` };
        if (member === null && (!v || typeof v !== "object" || Array.isArray(v) || !mb.ownsCeremony(h.row, h.args) || Object.entries(c.answer ?? {}).some(([k, x]) => v[k] !== x))) {
          return { error: `@${h.ticket}: ${h.row.key}: type the response's JSON, an object with ${JSON.stringify(c.answer ?? {})} (packages/passkeys/test/authenticator.mjs makes one from the ticket's args)` };
        }
        say(`device ${cap} ${h.ticket} answered: a value`);
        release(h, v);
        return { ticket: req.ticket, capability: cap, answered: "value", delivery: "substituted" };
      }
      // A sheet (`choose`, LLP 1133.018 D13 item 4), as the runner's `modules/permits.rs`: a tap of `cancel` or one of
      // its `choices`, or typed ids (`c2,c5`), more than one only where the call set the option `many` names; the
      // implementation answers, told the answer as the call's `preferred`.
      if (h.waits === "choose") {
        const c = h.row.sub.choose, choices = c.choices ?? [], ext = extensionOf(h.row);
        let sheet;
        if (req.op === "tap") {
          if (req.choice !== "cancel" && !choices.includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes ${["cancel", ...choices].join(" | ")}, not ${req.choice}` };
          say(`device ${cap} ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
          sheet = { tap: req.choice };
        } else {
          if (c.typed === false) return { error: `@${h.ticket} (${cap}): answered by tap, not type` };
          let ids;
          try { ids = JSON.parse(req.text); } catch {}
          if (!Array.isArray(ids)) ids = String(req.text).split(",").map(s => s.trim()).filter(Boolean);
          if (c.many && ids.length > 1 && h.args?.[c.many] !== true) return { error: `@${h.ticket}: one id, not ${ids.length}: the call did not set \`${c.many}\`` };
          say(`device ${cap} ${h.ticket} answered: a value`);
          if (c.word) {
            preferred.set(`${ext}.${c.word}`, ids);
            say(`${ext}.${c.word}: chosen by the agent`);
            tellPreferred(ext);
          }
          sheet = { typed: ids };
        }
        if (h.forward) releaseForward(h, sheet); else release(h, {});
        return { ticket: req.ticket, capability: cap, answered: sheet.tap ?? "value", delivery: "substituted" };
      }
      // A device's chooser (LLP 1133.037 D2): `tap @t <id>` or `cancel`.
      if (h.waits === "device") {
        const choices = dv?.ticket(h)?.choices ?? [];
        if (req.op !== "tap") return { error: `@${h.ticket} (${cap}): answered by tap, not type` };
        if (req.choice !== "cancel" && !choices.includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes ${["cancel", ...choices].join(" | ")}, not ${req.choice}` };
        say(`device ${cap} ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
        release(h, dv?.chosen(h, req.choice));
        return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
      }
      if (h.waits === "permission") {
        if (req.op !== "tap") return { error: `@${h.ticket} (permission): answered by tap, not type` };
        if (!["allow", "deny", "cancel"].includes(req.choice)) return { error: `@${h.ticket} (permission): tap takes cancel | allow | deny, not ${req.choice}` };
        say(`device permission ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
        if (req.choice === "allow") setPermission(h.permission, "granted");
        else if (req.choice === "deny") setPermission(h.permission, "denied");
        else release(h, { error: permissionNamed(h.row, h.permission).denied });
        return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
      }
      if (h.waits === "check") {
        if (req.op !== "tap") return { error: `@${h.ticket} (${cap}): answered by tap, not type` };
        const check = h.row.sub.check, choices = ["allow", ...["fail", "lockout"].filter(c => check.choices?.[c] != null)];
        if (req.choice !== "cancel" && !choices.includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes ${["cancel", ...choices].join(" | ")}, not ${req.choice}` };
        say(`device ${cap} ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
        release(h, req.choice === "allow" ? filled(h.row, check.allow ?? {}) : { error: req.choice === "cancel" ? check.cancel : check.choices[req.choice] });
        return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
      }
      if (h.waits === "raise") {
        if (req.op !== "tap") return { error: `@${h.ticket}: answered by tap, not type` };
        if (!["allow", "deny", "cancel"].includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes cancel | allow | deny, not ${req.choice}` };
        const answers = sibling(h.row, h.row.sub.answers);
        if (req.choice === "allow") { preferred.set(answers.key, { ...(preferred.get(answers.key) ?? {}), ...h.row.sub.raise.allow }); say(`${answers.key}: raised by the agent`); }
        // Declined or dismissed is no failure: the call answers the value as it is.
        release(h, decide(answers, false).now);
        reask([answers.key]);
        return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
      }
      const from = sibling(h.row, h.row.sub.from);
      if (req.op === "tap") {
        // A further tap the ticket takes (`taps`: a scan's `timeout`).
        const taps = ar?.taps(h.row) ?? [];
        if (req.choice !== "cancel" && !taps.includes(req.choice)) return { error: `@${h.ticket} (${cap}): tap takes ${["cancel", ...taps].join(" | ")}, not ${req.choice}` };
        say(`device ${cap} ${h.ticket} ${req.choice === "cancel" ? "cancelled" : `answered: ${req.choice}`}`);
        release(h, (req.choice === "cancel" ? h.row.sub.cancel : h.row.sub.taps[req.choice]) ?? { error: "NotSupportedError" });
        return { ticket: req.ticket, capability: cap, answered: req.choice, delivery: "substituted" };
      }
      if (!from) return { error: `@${h.ticket} (${cap}): answered by tap, not type` };
      let v;
      try { v = typed(from, req.text); } catch (e) { return { error: `@${h.ticket}: ${e.message}` }; }
      say(`device ${cap} ${h.ticket} answered: a value`);
      preferred.set(from.key, v);
      settleValues();
      reask([from.key]);
      return { ticket: req.ticket, capability: cap, answered: "value", delivery: "substituted" };
    },
    // `prefer extension` and `prefer permission` (LLP 1124 D7, LLP 1133.002 §6).
    prefer(req, phase) {
      const launching = phase === "launch" || phase === "restore";
      for (const [name, state] of Object.entries(req.permission ?? {})) {
        if (![...byKey.values()].some(r => permissionNamed(r, name))) return { error: `prefer permission: no module here asks for \`${name}\`` };
        if (!["granted", "denied", "prompt"].includes(state)) return { error: `prefer permission.${name}: granted, denied or prompt` };
      }
      const group = req.extension ?? {};
      const clearing = v => !launching && !req.literal && v === "clear";
      for (const [key, v] of Object.entries(group)) {
        const word = agentWord(key);
        if (word) {
          if (!clearing(v) && !wordFits(word, v)) return { error: `prefer extension: \`${key}\` is a ${word}` };
          const refused = phase !== "restore" && !clearing(v) && ar?.refusal(key, v, group);
          if (refused) return { error: refused };
          continue;
        }
        const row = byKey.get(key);
        const sources = [...byKey.values()].filter(r => !r.send).map(r => r.key);
        if (!row) return { error: `prefer extension: no source \`${key}\` in this app; its module sources are ${sources.join(", ") || "none"}` };
        if (row.send && row.sub.from !== declaredOf(row)) return { error: `prefer extension: \`${key}\` is a send, which the module answers` };
        const statuses = statusesOf(row);
        for (const p of statuses) {
          if (p.field.split(".").reduce((at, part) => at?.[part], v) !== undefined)
            return { error: `prefer extension: \`${key}\`'s \`${p.field}\` is set by \`prefer permission.${p.name}\`` };
        }
        // An implementation's own substitute takes a partial overlay (LLP 1133.009 D10 item 11); a declared one, a value.
        if (!clearing(v) && !errorCode(v)) {
          let reader;
          try {
            if (row.sub.network === "browse") networkFixture(v);
            else {
              const types = Object.entries(row.readers ?? {});
              if (!types.length) types.push(["", row.type]);
              for (const [name, type] of types) {
                reader = name;
                if (row.sub.implementation || row.sub.partial) partial(v, type, key);
                else if (sampled.sampled(row)) sampled.check(row, v, (reading, key) => value(filled(row, reading), type, key));
                else if (!reader && !launching && !req.literal && !row.send && typeof v !== "object" && type && typeof type === "object" && !Array.isArray(type)) typed(row, JSON.stringify(v));
                else value(filled(row, statuses.length && v && typeof v === "object" ? statusValue(row, v) : v), type, key);
              }
            }
          } catch (e) { return { error: `prefer extension: ${e.message}${reader ? `, as \`${reader.split("#")[0]}\` reads it` : ""}` }; }
        }
      }
      for (const [name, state] of Object.entries(req.permission ?? {})) setPermission(name, state);
      const moved = [];
      for (const [key, v] of Object.entries(group)) {
        const row = byKey.get(key), before = row?.sub.changes ? valueOf(row) : undefined;
        moved.push([key, preferred.get(key)]);
        if (clearing(v)) preferred.delete(key); else preferred.set(key, v);
        if (row) sampled.prefer(row, clearing(v) ? null : v);
        if (launching) continue;
        dv?.preferred(key);
        say(`prefer extension ${key}`);
        if (row?.sub.changes) sp.changed(row, before, valueOf(row));
      }
      if (launching) return {};
      // An implementation bound under the agent is told its names' preferred values (LLP 1133.008 D8 item 9).
      const told = new Set();
      for (const key of Object.keys(group)) {
        const row = byKey.get(key), extension = key.slice(0, key.indexOf("."));
        if (row ? route(row) === "agent" : clock.agent && (viewWords.has(extension) ||
            [...byKey.values()].some(r => extensionOf(r) === extension && route(r) === "agent"))) told.add(extension);
      }
      for (const extension of told) tellPreferred(extension);
      // A field word's change is an arrival, once every word is set.
      if (ar) for (const [key, before] of moved) ar.moved(key, before, preferred.get(key));
      settleValues();
      const keys = Object.keys(group).filter(k => byKey.has(k));
      if (keys.length) reask(keys);
      return { extension: Object.fromEntries(preferred), permission: Object.fromEntries(permission) };
    },
  };
  if (AGENT_ADMITTED && globalThis.__exactLaunchSubstitutes && agentMode()) {
    const { values, restore } = globalThis.__exactLaunchSubstitutes;
    const result = globalThis.exact.extensions.prefer({ extension: values }, restore ? "restore" : "launch");
    if (result.error) throw new Error(result.error);
  }
}

// DNS-SD fixtures have the same service type and port bounds as the runner's network_checked.
function networkFixture(services) {
  if (!Array.isArray(services)) throw new Error("the network is a list of services");
  for (const service of services) {
    const name = /^_([a-zA-Z0-9-]{1,15})\._(?:tcp|udp)$/.exec(service?.type)?.[1];
    if (!name || !/[a-zA-Z]/.test(name) || /^-|--|-$/.test(name) || typeof service.name !== "string" ||
        typeof service.host !== "string" || !Number.isInteger(service.port) || service.port < 1 || service.port > 65535)
      throw new Error("each service needs a name, DNS-SD type, host and port");
  }
}

/** Whether `c` is a CSS colour: the browser's own parse, else its common forms. */
const isColor = c => globalThis.CSS?.supports ? CSS.supports("color", c) : /^(#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})|(rgb|hsl)a?\(.*\)|[a-z]+)$/i.test(c.trim());

/** Whether a call gave option `arg`: set and not `false`; the grant key `"*"` is every call's. */
const given = (args, arg) => arg === "*" || (args?.[arg] != null && args[arg] !== false);

/** `app:/<root>/<file…>` under `data`, `cache` or `tmp`, with no empty, `.` or `..` segment (`storage::parse_app_path`). */
const appPath = p => /^app:\/(data|cache|tmp)\//.test(p) && p.slice(5).split("/").every(s => s && s !== "." && s !== ".." && !s.includes("\0"));

/** HTML's activation-triggering input events, and `click`: what a person's activation is. */
const ACTIVATING = new Set(["click", "keydown", "mousedown", "pointerdown", "pointerup", "touchend"]);
