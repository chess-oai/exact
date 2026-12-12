// A stream's head admitted as exact-update admits it, and the sequence the next release takes above
// everything the stream has authenticated (LLP 1030.000 D3 item 5): scripts/deploy.mjs's classifier and
// publisher read both.
import { verify } from 'node:crypto';
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { dirname, resolve } from 'node:path';
import { refuse, canonicalBytes, canonicalJson, ENVELOPE_BYTES, fileCard, publicKeyFromRaw, indexCard, parseExactJson, readAssetIndex, stringifyExactJson, validateRawIntegers } from './deploy-signing.mjs';
import { canonicalBase64, hasCompositeKey } from './deploy-composite.mjs';
import { allocateSeq, readMark, resolveKeysDir } from './deploy-marks.mjs';
import { channelOrigin, MAX_FILE_BYTES, OriginUnavailable, safeRelative, sha256, streamPath } from './origin.mjs';
import { VerifierError, verifyHeads } from './verify-heads.mjs';

const maxSeq = (a, b) => (a == null ? b : b == null ? a : BigInt(a) >= BigInt(b) ? a : b);
const compareSeqDesc = (a, b) => (BigInt(b) > BigInt(a) ? 1 : BigInt(b) < BigInt(a) ? -1 : 0);
/** A seq exact-update admits: a JSON integer in 0..2^64 - 1, a `BigInt` past 2^53. */
const isSeq = (seq) => (Number.isSafeInteger(seq) && seq >= 0) || (typeof seq === 'bigint' && seq >= 0n && seq < 1n << 64n);
/** The most envelopes one `exact-bake verify-head` run reads (`MAX_BATCH`, bake/src/verify_head.rs). */
const VERIFY_BATCH = 64;
const signingKeys = (app) => app.manifest.deploy?.signing?.keys ?? {};

/** A stream's trust roots: the key table its binary embeds, the `keys` of the inputs its compatibility id hashes. Each
 * of `compats` (`{ id, inputs }`) of the stream's id names them: a checked cohort's, a production build's or a
 * compatibility receipt's. Without one, the manifest's table, which signs the stream's next head. */
function streamRoots(app, stream, ...compats) {
  const known = compats.find((c) => c?.id === stream.compatibilityId && c.inputs?.keys && typeof c.inputs.keys === 'object');
  return known ? known.inputs.keys : signingKeys(app);
}

/** Binary source evidence travels as a blob: a full compiler input roster
 * can exceed the envelope's size limit. Its digest is signed in the cohort. */
export function binaryInputFile(build) {
  if (!build?.binary?.sourceInputs) return null;
  const bytes = canonicalBytes(build.binary.sourceInputs);
  return { name: 'binary-inputs.json', bytes, sha256: sha256(bytes) };
}

/** Frozen capabilities and binary evidence. Absolute source paths stay in
 * the private build receipt. */
export function cohortReceipt(build) {
  if (build?.version !== 1 || build.graph?.version !== 1 || !build.binary?.sha256) throw new Error('missing completed bake graph and binary receipt');
  const evidence = binaryInputFile(build);
  return {version:1,compat:{id:build.compat.id,inputs:build.compat.inputs,target:build.compat.target,
    ...(typeof build.compat.buildHost === 'string' ? {buildHost:build.compat.buildHost} : {}),
    ...(build.compat.targetCfg ? {targetCfg:build.compat.targetCfg} : {}),
    ...(Array.isArray(build.compat.linksOverrides) && build.compat.linksOverrides.length ? {linksOverrides:build.compat.linksOverrides} : {}),
  },sources:build.graph.sources,surfaceCalls:build.graph.surfaceCalls??{},binary:build.binary.sha256,
    ...(evidence ? {binaryInputs:{sha256:evidence.sha256,bytes:evidence.bytes.length}} : {})};
}

function cohortBlob(name, bytes, prefix) {
  const digest = sha256(bytes);
  const card = { url: `${prefix}${digest}`, sha256: digest, bytes: bytes.length };
  return { name, bytes, sha256: digest, card };
}

export function cohortFiles(receipt, canonicalReceiptBytes = null) {
  const bytes = canonicalReceiptBytes ?? canonicalBytes(receipt, { preserveNumbers: true });
  if (bytes.length <= MAX_FILE_BYTES) return [cohortBlob('cohort receipt', bytes, '../../blobs/')];
  const chunks = [];
  for (let offset = 0; offset < bytes.length; offset += MAX_FILE_BYTES) {
    chunks.push(cohortBlob('cohort receipt chunk', bytes.subarray(offset, offset + MAX_FILE_BYTES), './'));
  }
  const index = canonicalBytes({ chunks: chunks.map(chunk => chunk.card) });
  const manifest = cohortBlob('cohort receipt manifest', index, '../../blobs/');
  manifest.card.chunked = true;
  return [manifest, ...chunks];
}

export function sameCohortPayload(a, b) {
  return a.sha256 === b.sha256 && a.bytes === b.bytes && a.chunked === b.chunked;
}

function cohortForStream(receipt, stream) {
  return receipt?.version === 1 && receipt.compat?.id === stream.compatibilityId
    && receipt.compat.inputs && receipt.sources && receipt.binary ? receipt : null;
}

function headFiles(origin, app, stream) {
  const configured = origin.url ?? channelOrigin(app.manifest, stream.channel);
  const root = new URL(/^https?:\/\//.test(configured) ? `${configured.replace(/\/+$/, '')}/` : 'https://origin.invalid/');
  if (root.username || root.password) refuse('the stream origin must not carry credentials');
  const headUrl = new URL(`${streamPath(stream)}/exact.json`, root);
  return { headUrl, async read(card, base = headUrl) {
    const url = resolveCardURL(base, card.url);
    if (origin.getURL) return { url, raw: await origin.getURL(url.href) };
    if (!url.pathname.startsWith(root.pathname)) refuse('the file card is outside the directory origin');
    const path = decodeURIComponent(url.pathname.slice(root.pathname.length));
    return { url, raw: await origin.get(safeRelative(path)) };
  } };
}

// Same-origin HTTP file cards use the same URL rules as exact-update, comparing
// origins in WHATWG ASCII form (IDN punycode, lowercase scheme, effective port).
function resolveCardURL(base, reference) {
  if (reference.includes('\\') || /[\x00-\x20]/.test(reference)) {
    refuse('the file card must name an HTTP file on the stream origin');
  }
  const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):/.exec(reference)?.[1] ?? null;
  const absolute = Boolean((scheme && reference.startsWith(`${scheme}://`)) || reference.startsWith('//'));
  const authority = /^(?:https?:)?\/\/([^/?#]+)/.exec(reference);
  if (absolute ? !authority || authority[1].includes('@') || authority[1].endsWith(':') : Boolean(scheme)) {
    refuse('the file card must name an HTTP file on the stream origin');
  }
  const rawPath = (absolute ? reference.slice(authority[0].length) : reference).split(/[?#]/, 1)[0];
  let depth = absolute || rawPath.startsWith('/') ? 0 : base.pathname.split('/').length - 2;
  for (const segment of rawPath.replace(/^\//, '').split('/')) {
    if (segment === '.') continue;
    if (segment === '..') {
      if (depth === 0) refuse('the file card climbs above the stream origin');
      depth--;
    } else depth++;
  }
  let url;
  try { url = new URL(reference, base); }
  catch { refuse('the file card must name an HTTP file on the stream origin'); }
  if (url.origin !== base.origin || url.username || url.password) refuse('the file card must name an HTTP file on the stream origin');
  url.hash = '';
  return url;
}

function cohortCard(card, name) {
  fileCard(card, name);
  if (card.bytes > MAX_FILE_BYTES) refuse(`${name} is ${card.bytes} bytes; the most is ${MAX_FILE_BYTES}`);
}

function checkedCohortBytes(card, raw, label) {
  if (!raw || raw.length !== card.bytes || sha256(raw) !== card.sha256) refuse(`${label} is not the bytes its envelope names`);
  return raw;
}

function cohortJson(raw, label, { exactIntegers = false } = {}) {
  let text;
  // Preserve a leading BOM so JSON.parse rejects it as the native parser does.
  try { text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(raw); }
  catch (error) { refuse(`${label} is not UTF-8: ${error.message}`); }
  if (exactIntegers) validateRawIntegers(text, label);
  try { return parseExactJson(text); }
  catch (error) { refuse(`${label} is not JSON: ${error.message}`); }
}

/** Read the cohort from a head whose signature has already been checked. */
async function readHeadCohort(files, head, stream) {
  const card = head.cohortReceipt;
  // The additive envelope format (LLP 1030 D9) also reads signed inline receipts.
  if (!card) return cohortForStream(head.cohort, stream);
  const { url, raw } = await files.read(card);
  let bytes = checkedCohortBytes(card, raw, 'the cohort receipt');
  if (card.chunked) {
    const chunks = cohortJson(bytes, 'the cohort receipt manifest', { exactIntegers: true })?.chunks;
    if (!Array.isArray(chunks) || !chunks.length) refuse('the cohort receipt manifest has no chunks');
    for (const chunk of chunks) cohortCard(chunk, 'a cohort receipt chunk');
    const bodies = [];
    for (const chunk of chunks) {
      const { raw } = await files.read(chunk, url);
      bodies.push(checkedCohortBytes(chunk, raw, 'a cohort receipt chunk'));
    }
    bytes = Buffer.concat(bodies);
  }
  const receipt = cohortJson(bytes, 'the cohort receipt');
  const cohort = cohortForStream(receipt, stream);
  if (!cohort) refuse(`the cohort receipt does not describe cohort ${stream.compatibilityId} in version 1`);
  return cohort;
}

function checkCohortCard(card) {
  cohortCard(card, 'the cohort receipt');
  if (card.chunked !== undefined && card.chunked !== true) refuse('the cohort receipt has an invalid chunked flag');
}

/** Authenticate the head, then verify its asset index and cohort receipt. The manifest's key table authenticates it,
 * and the stream's binary accepts it only when its own table, the cohort's, holds that same key: a head signed by any
 * other has no say in the stream's sequence or capabilities. */
export async function admitHead(origin, found, app, stream) {
  const admission = inspectHead(found, app, stream);
  if (!admission.usable) return admission;
  try {
    const files = headFiles(origin, app, stream);
    admission.cohort = await readHeadCohort(files, admission.head, stream);
    if (admission.authenticated && admission.cohort) {
      const { keyId } = admission.head.signature, roots = admission.cohort.compat.inputs.keys;
      if (!roots || typeof roots !== 'object' || !Object.hasOwn(roots, keyId) || roots[keyId] !== signingKeys(app)[keyId]) {
        return { usable: false, authenticated: false, head: found.json ?? null, seq: null, problem: `the head is signed by ${keyId}, which the stream's binary does not carry` };
      }
    }
    const card = admission.head.assets;
    const assets = card ? readAssetIndex(card, (await files.read(card)).raw) : [];
    return { ...admission, head: { ...admission.head, assets } };
  } catch (error) {
    if (error instanceof OriginUnavailable) throw error;
    return { ...admission, usable: false, seq: admission.authenticated ? admission.seq : null, problem: error.message || String(error) };
  }
}

/** A composite head's admission from its `exact-bake verify-head` reply, which production trust under a composite key
 * table authenticates or refuses. `json` is the head as read, kept for an unusable one. */
function compositeAdmission(verdict, json) {
  if (verdict.problem) return { usable: false, authenticated: false, head: json ?? null, seq: null, problem: verdict.problem };
  if (!verdict.authenticated) throw new VerifierError('exact-bake verify-head accepted a production composite head as unauthenticated');
  const { head: h, inlineCohort, cohortCard: card } = verdict, seq = h.stream.seq;
  const head = {
    exact: 1, app: h.app, plan: h.plan, stream: h.stream,
    ...(h.assets ? { assets: h.assets } : {}), ...(h.sunset ? { sunset: h.sunset } : {}),
    ...(h.release !== null ? { release: h.release } : {}), ...(h.signature ? { signature: h.signature } : {}),
    ...(inlineCohort ? { cohort: inlineCohort.value } : {}), ...(card ? { cohortReceipt: card.value } : {}),
  };
  const extra = inlineCohort ? { inlineCohortBytes: Buffer.from(inlineCohort.canonical, 'utf8') } : {};
  if (typeof seq === 'bigint') return { usable: false, authenticated: true, head, seq, problem: `the stream is at seq ${seq}, above the largest exact JavaScript seq; a higher repair seq cannot be allocated safely` };
  if (head.cohortReceipt !== undefined) {
    try { checkCohortCard(head.cohortReceipt); }
    catch (error) { return { usable: false, authenticated: true, head, seq, problem: error.message || String(error) }; }
  }
  return { usable: true, authenticated: true, head, seq, problem: null, ...extra };
}

/** Parse and authenticate a head before `admitHead` reads its payloads, under `keys`: the manifest's table, or a
 * stream's (`streamRoots`). */
export function inspectHead(found, app, stream, keys = signingKeys(app)) {
  try {
    if (!Buffer.isBuffer(found?.bytes)) throw new Error('the origin returned no head bytes');
    if (found.bytes.length > ENVELOPE_BYTES) throw new Error(`the envelope is ${found.bytes.length} bytes; the most is ${ENVELOPE_BYTES}`);
    if (hasCompositeKey(keys)) return compositeAdmission(verifyHeads([found.bytes], app, stream, 'production', { keys })[0], found.json);
    const text = new TextDecoder('utf-8', { fatal: true }).decode(found.bytes);
    validateRawIntegers(text);
    // A repeated member has no single reading, and exact-update refuses it.
    const head = parseExactJson(text);
    if (!head || typeof head !== 'object' || Array.isArray(head)) throw new Error('the envelope is not a JSON object');
    canonicalBytes(head); // recursively rejects every inexact JSON number
    if (head.exact !== 1) throw new Error(`the envelope is exact ${head.exact ?? '(missing)'}; this binary reads exact 1`);
    if (!head.app || typeof head.app !== 'object' || Array.isArray(head.app)) throw new Error('the envelope names no app');
    if (typeof head.app.id !== 'string' || !head.app.id) throw new Error('the envelope names no nonempty app id');
    fileCard(head.plan, 'app.plan');
    if (!head.stream || typeof head.stream !== 'object' || Array.isArray(head.stream)) throw new Error('the envelope names no stream');
    if (typeof head.stream.channel !== 'string') throw new Error('the stream names no channel');
    if (typeof head.stream.compatibilityId !== 'string') throw new Error('the stream names no compatibility id');
    if (!Number.isSafeInteger(head.stream.seq) || head.stream.seq < 0) throw new Error('the stream names no exact nonnegative seq');
    if (head.assets !== undefined) indexCard(head.assets);
    if (head.cohortReceipt !== undefined) checkCohortCard(head.cohortReceipt);
    if (head.sunset !== undefined) {
      if (!head.sunset || typeof head.sunset !== 'object' || Array.isArray(head.sunset)) throw new Error('the sunset card is not an object');
      if (typeof head.sunset.message !== 'string') throw new Error('the sunset card has no message');
    }
    let signature = null;
    if (head.signature !== undefined) {
      if (!head.signature || typeof head.signature !== 'object' || Array.isArray(head.signature)) throw new Error('the signature is not an object');
      if (typeof head.signature.keyId !== 'string') throw new Error('the signature names no key id');
      signature = canonicalBase64(head.signature.ed25519, 64, 'the signature');
    }
    if (head.app.id !== app.id) throw new Error(`the head is for ${head.app.id}; this binary is ${app.id}`);
    if (head.app.name !== app.displayName) throw new Error(`the head calls ${app.id} ${JSON.stringify(head.app.name)}, not ${JSON.stringify(app.displayName)}`);
    if (typeof head.stream.app === 'string' && head.stream.app !== app.id) throw new Error(`the head's stream is for ${head.stream.app}; this binary is ${app.id}`);
    if (head.stream.channel !== stream.channel) throw new Error(`the head is for channel ${head.stream.channel}; this binary is ${stream.channel}`);
    if (head.stream.compatibilityId !== stream.compatibilityId) throw new Error(`the head is for cohort ${head.stream.compatibilityId}; this binary is ${stream.compatibilityId}`);
    let authenticated = false;
    if (Object.keys(keys).length) {
      if (!signature) throw new Error('the head is unsigned and this binary carries keys');
      if (!Object.hasOwn(keys, head.signature.keyId)) throw new Error(`the head is signed by ${head.signature.keyId}, which this binary does not carry`);
      const key = canonicalBase64(keys[head.signature.keyId], 32, `the embedded key ${head.signature.keyId}`);
      if (!verify(null, canonicalBytes(head), publicKeyFromRaw(key), signature)) throw new Error(`the head's signature by ${head.signature.keyId} does not verify`);
      authenticated = true;
    }
    return { usable: true, authenticated, head, seq: head.stream.seq, problem: null };
  } catch (error) {
    if (error instanceof VerifierError) throw error;
    return { usable: false, authenticated: false, head: found?.json ?? null, seq: null, problem: error.message || String(error) };
  }
}

/** Each listed release record's seq authenticated under `roots` (`streamRoots`): a kept one from `keptRecords`, the
 * rest read and checked, a batch of at most `VERIFY_BATCH` at a time. `retain` keeps each record read, for
 * `latestRecord`; `recordAt` reads one again. */
async function scanReleaseRecords(origin, app, stream, names, roots, { strict = false, retain = false } = {}) {
  const kept = keptRecords(origin, app, stream, roots), added = {}, read = retain ? new Map() : null, seqs = retain ? {} : null;
  const composite = hasCompositeKey(roots);
  const fetchRecord = async (name) => {
    const bytes = await origin.get(`${streamPath(stream)}/releases/${name}`);
    if (!bytes && strict) throw new OriginUnavailable(`the listed release record ${origin.describe()}/${streamPath(stream)}/releases/${name} disappeared while establishing the authenticated sequence floor`);
    return bytes;
  };
  let floor = null, batch = [];
  const take = (name, seq) => {
    floor = maxSeq(floor, seq);
    if (seqs) seqs[name] = seq;
  };
  const flush = () => {
    authenticatedRecords(batch, app, stream, roots).forEach((entry, i) => {
      if (!entry) return;
      const { name, sha256: digest } = batch[i];
      take(name, entry.seq);
      if (read) read.set(name, entry);
      added[name] = { sha256: digest, seq: entry.seq };
    });
    batch = [];
  };
  for (const name of names.filter((n) => n.endsWith('.json'))) {
    const entry = Object.hasOwn(kept.entries, name) ? kept.entries[name] : null;
    if (entry && kept.byName) { take(name, entry.seq); continue; }
    const bytes = await fetchRecord(name);
    if (!bytes) continue;
    const digest = sha256(bytes);
    if (entry?.sha256 === digest) { take(name, entry.seq); continue; }
    const carried = carriedEnvelope(bytes, composite, retain);
    if (!carried) continue;
    batch.push({ name, sha256: digest, ...carried });
    if (batch.length === VERIFY_BATCH) flush();
  }
  flush();
  kept.keep(added);
  const recordAt = async (name) => {
    const bytes = await fetchRecord(name);
    const carried = bytes ? carriedEnvelope(bytes, composite, true) : null;
    return carried ? authenticatedRecords([carried], app, stream, roots)[0] : null;
  };
  return { floor, seqs, read, recordAt };
}

/** The largest sequence authenticated inside an immutable release record, under `roots`, the key table the stream's
 * binary embeds (`streamRoots`): a key the manifest no longer names still binds the clients that accepted it.
 * The record wrapper is audit metadata; only its embedded signed envelope is
 * authority for a client's rollback floor. Malformed, foreign, and unsigned
 * records do not contribute a number. */
export async function authenticatedReleaseFloor(origin, app, stream, roots = signingKeys(app)) {
  // Hidden names were accepted by older publishers. Include them while
  // recovering the rollback floor even though new release ids cannot begin
  // with a dot.
  const names = await origin.list(`${streamPath(stream)}/releases`, { includeHidden: true });
  // A missing directory on the writable filesystem origin is authoritative
  // emptiness. Other adapters use null when they cannot enumerate history;
  // that is not evidence that no client has observed a higher sequence.
  if (names === null && origin.kind !== 'directory') return { known: false, empty: false, floor: null };
  if (names === null || names.length === 0) return { known: true, empty: true, floor: null };
  const { floor } = await scanReleaseRecords(origin, app, stream, names, roots, { strict: true });
  return { known: true, empty: false, floor };
}

/** A release record's envelope as a served head of it would be: its canonical form. The record may indent the
 * envelope, so its bound is that form's length, as `Envelope::parse_carried` bounds it, and the signature covers that
 * form. Null for a record that is not JSON or carries no envelope within the bound. `withRecord` keeps the record
 * itself, for `latestRecord`. */
function carriedEnvelope(bytes, composite, withRecord) {
  try {
    // The wrapper's formatting, a leading BOM included, says nothing about the signed envelope inside it.
    const text = new TextDecoder('utf-8', { fatal: true }).decode(bytes);
    // A composite head can carry integers past 2^53, which its signature covers exactly.
    const record = composite ? parseExactJson(text) : JSON.parse(text);
    const envelope = record?.envelope;
    if (!envelope || typeof envelope !== 'object' || Array.isArray(envelope)) return null;
    const head = Buffer.from(canonicalJson(envelope, false, { preserveNumbers: true }), 'utf8');
    if (head.length > ENVELOPE_BYTES) return null;
    return { head, appName: envelope.app?.name, record: withRecord ? record : null };
  } catch {
    return null;
  }
}

/** For each carried envelope (`carriedEnvelope`), its record's seq authenticated under `roots`, or null when it does
 * not authenticate for `stream`: the record wrapper is audit metadata, and an unauthenticated record has no say in the
 * floor nor any capability authority. A composite batch is one `exact-bake verify-head` run. */
function authenticatedRecords(carried, app, stream, roots) {
  if (!carried.length) return [];
  if (carried.length > VERIFY_BATCH) throw new Error(`a release-record batch holds ${carried.length} envelopes; the most is ${VERIFY_BATCH}`);
  const admissions = hasCompositeKey(roots)
    ? verifyHeads(carried.map((c) => c.head), app, stream, 'production', { keys: roots }).map((verdict) => compositeAdmission(verdict, null))
    // A record keeps the display name its release had; only a live head's must be the app's now.
    : carried.map((c) => inspectHead({ bytes: c.head }, { ...app, displayName: c.appName }, stream, roots));
  return admissions.map((admission, i) => {
    if (!admission.authenticated || admission.seq == null) return null;
    const { record } = carried[i];
    if (record) record.envelope = admission.head;
    return { record, seq: admission.seq, ...(admission.inlineCohortBytes ? { inlineCohortBytes: admission.inlineCohortBytes } : {}) };
  });
}

/** The authenticated seqs this machine keeps for a stream's release records, each with its record's SHA-256, under the
 * origin, app and key table (`roots`) that verified them. A seq is kept where checking its record again would cost a
 * request or a verifier process. AppDrop keeps release records write-once, so a name kept there is not read again.
 * Under a composite key table every listed record is read, and a kept seq counts while the record's bytes are the ones
 * verified: another directory or server can stand at the same address. An Ed25519 record elsewhere is checked again
 * in process, and nothing is kept. Only names the origin still lists count. */
function keptRecords(origin, app, stream, roots) {
  const byName = origin.kind === 'appdrop';
  if (!byName && !hasCompositeKey(roots)) return { byName, entries: {}, keep() {} };
  const cache = process.env.XDG_CACHE_HOME?.startsWith('/') ? process.env.XDG_CACHE_HOME : resolve(homedir(), '.cache');
  const scope = { origin: origin.describe(), stream: streamPath(stream), app: app.id, keys: roots };
  const file = resolve(cache, 'exact/release-seqs', `${sha256(canonicalBytes(scope))}.json`);
  const entries = {};
  try {
    for (const [name, entry] of Object.entries(parseExactJson(readFileSync(file, 'utf8')))) {
      if (typeof entry?.sha256 === 'string' && /^[0-9a-f]{64}$/.test(entry.sha256) && isSeq(entry.seq)) entries[name] = { sha256: entry.sha256, seq: entry.seq };
    }
  } catch { /* none kept, or unreadable: every record is read */ }
  return { byName, entries, keep(added) {
    if (!Object.keys(added).length) return;
    try {
      mkdirSync(dirname(file), { recursive: true });
      const temporary = `${file}.${process.pid}`;
      writeFileSync(temporary, stringifyExactJson({ ...entries, ...added }));
      renameSync(temporary, file);
    } catch { /* the next publication reads these records again */ }
  } };
}

/** Keep the record a publication wrote (`keptRecords`) under the stream's `roots`: its bytes hold the seq their own
 * signed envelope names. */
export const keepRecord = (origin, app, stream, name, bytes, seq, roots = signingKeys(app)) => keptRecords(origin, app, stream, roots).keep({ [name]: { sha256: sha256(bytes), seq } });

/** The highest sequence authenticated by the origin's head or signed history
 * (0 for a missing head with empty history), the history under `roots` (`streamRoots`). A missing payload can make a
 * signed head unusable while its sequence still binds clients. */
export async function originFloor(origin, app, stream, admission, at, { startingCohort = false, roots } = {}) {
  const history = await authenticatedReleaseFloor(origin, app, stream, roots);
  if (startingCohort && history.floor !== null) refuse(`${at} has authenticated release history but no authenticated capability receipt for this publication; run deploy to recover it`);
  let floor;
  if (admission?.seq != null) floor = maxSeq(admission.seq, history.floor ?? 0);
  else {
    if (!history.known) throw new OriginUnavailable(`${at} ${admission ? `is unusable (${admission.problem})` : 'is missing'}, but ${origin.describe()} cannot enumerate its authenticated release history; a rollback-safe sequence cannot be allocated`);
    floor = history.floor;
    if (floor === null && !admission && history.empty) return 0;
    if (floor === null) refuse(`${at} ${admission ? `is unusable (${admission.problem}) and its` : 'is missing, and its nonempty'} release history has no authenticated sequence floor; restore a signed release record before repairing it`);
  }
  if (typeof floor === 'bigint' || floor >= Number.MAX_SAFE_INTEGER) {
    refuse(`${at} is at ${typeof floor === 'bigint' ? `seq ${floor}, above the` : 'the'} largest exact JavaScript seq; a higher repair seq cannot be allocated safely`);
  }
  return floor;
}

/** Allocate above the verified head, signed history, local mark and `--seq-above`. */
export async function nextSeq(origin, app, stream, admission, at, above = 0, { startingCohort = false, keys } = {}) {
  const localMark = readMark(resolveKeysDir(keys), app, stream);
  const floor = await originFloor(origin, app, stream, admission, at, { startingCohort });
  return allocateSeq(floor, above, localMark, at);
}

/** The latest release record signed under `roots` (`streamRoots`) and a verified cohort from its history.
 * A signed head's receipt card fixes which payload can be recovered. */
export async function latestRecord(origin, app, stream, admission = null, roots = signingKeys(app)) {
  const names = await origin.list(`${streamPath(stream)}/releases`, { includeHidden: true });
  if (!names?.length) return null;
  // Each record not kept is checked (`keptRecords`); then the one with the largest seq, read again unless it was among them.
  const { seqs, read, recordAt } = await scanReleaseRecords(origin, app, stream, names, roots, { retain: true });
  const files = headFiles(origin, app, stream);
  let latest = null;
  let required = admission?.authenticated ? admission.head.cohortReceipt : null;
  let cohortProblem = required ? admission.problem : null;
  const failed = new Set();
  for (const name of Object.keys(seqs).sort((a, b) => compareSeqDesc(seqs[a], seqs[b]))) {
    const entry = read.get(name) ?? await recordAt(name);
    const record = entry?.record;
    if (!record) continue;
    latest ??= record;
    const card = record.envelope.cohortReceipt;
    if (card && required && !sameCohortPayload(card, required)) continue;
    const key = card ? JSON.stringify([card.url, card.sha256, card.bytes, card.chunked]) : null;
    if (failed.has(key)) continue;
    try {
      const cohort = await readHeadCohort(files, record.envelope, stream);
      if (!required || (cohort && sameCohortPayload(required, card ?? cohortFiles(cohort, entry.inlineCohortBytes)[0].card))) {
        return { ...latest, cohort, cohortCard: card, ...(!card && entry.inlineCohortBytes ? { cohortBytes: entry.inlineCohortBytes } : {}) };
      }
    }
    catch (error) {
      if (error instanceof OriginUnavailable) throw error;
      failed.add(key);
      required ??= card;
      cohortProblem ??= error.message || String(error);
    }
  }
  return latest ? { ...latest, cohort: null, cohortCard: required, cohortProblem } : null;
}

/** The cohort a production receipt of the stream's id freezes, with the bytes whose digest `card` signs. Its inputs are
 * the receipt's own or those of a compatibility receipt of the id (`exact`, `{ id, inputs }`), which keeps the bake's
 * number spellings where an older receipt read `1.0` back as `1`. A publisher wrote the bytes with those spellings, or,
 * before receipts kept them, with each number as JavaScript reads it. */
function matchingBuildCohort(card, build, stream, exact) {
  if (!card || build?.trust !== 'production' || build.compat.id !== stream.compatibilityId) return null;
  const inputs = [build.compat.inputs, ...exact.filter((c) => c?.id === stream.compatibilityId).map((c) => c.inputs)];
  for (const each of inputs) {
    const cohort = cohortReceipt({ ...build, compat: { ...build.compat, inputs: each } });
    for (const raw of [true, false]) {
      const bytes = canonicalBytes(cohort, { preserveNumbers: true, raw });
      if (sameCohortPayload(card, cohortFiles(cohort, bytes)[0].card)) return { cohort, cohortBytes: bytes };
    }
  }
  return null;
}

/** Recover a frozen cohort from the signed head, a matching production
 * receipt (`matchingBuildCohort`), or history signed under the stream's trust
 * roots, which `build` and `exact` name when they hold its id (`streamRoots`).
 * Keep any verified card and its original URL. */
export async function recoverCohort(origin, app, stream, admission, build, exact = []) {
  const card = admission?.authenticated ? admission.head.cohortReceipt : null;
  if (admission?.authenticated && admission.cohort) {
    return { cohort: admission.cohort, cohortCard: card, ...(!card && admission.inlineCohortBytes ? { cohortBytes: admission.inlineCohortBytes } : {}) };
  }
  const fromHead = matchingBuildCohort(card, build, stream, exact);
  if (fromHead) return fromHead;
  const record = await latestRecord(origin, app, stream, admission, streamRoots(app, stream, build?.compat, ...exact));
  if (record?.cohort) return record;
  const fromHistory = matchingBuildCohort(record?.cohortCard, build, stream, exact);
  return fromHistory ? { ...record, ...fromHistory, cohortCard: null } : record;
}

/** Fetch an unauthenticated head's `cohortReceipt` blob (or manifest and chunks when chunked) under `readHeadCohort`'s rules. */
export async function readCohortReceiptBlob(origin, found, app, stream) {
  if (!Buffer.isBuffer(found?.bytes) || found.bytes.length > ENVELOPE_BYTES) return null;
  let head;
  try { head = cohortJson(found.bytes, 'the envelope'); }
  catch { return null; }
  const card = head?.cohortReceipt;
  if (!card || typeof card !== 'object' || Array.isArray(card)) return null;
  checkCohortCard(card);
  const get = (path) => origin.operation({ op: 'get', path, maxBytes: MAX_FILE_BYTES }).then((v) => (v === null ? null : Buffer.from(v, 'base64')));
  const reader = !origin.getURL && origin.kind === 'directory' && typeof origin.operation === 'function' ? { url: origin.url, get } : origin;
  const files = headFiles(reader, app, stream);
  const { url, raw } = await files.read(card);
  if (!raw) return null;
  if (raw.length > MAX_FILE_BYTES) refuse(`the cohort receipt is ${raw.length} bytes; the most is ${MAX_FILE_BYTES}`);
  if (!card.chunked) return raw;
  checkedCohortBytes(card, raw, 'the cohort receipt');
  const chunks = cohortJson(raw, 'the cohort receipt manifest', { exactIntegers: true })?.chunks;
  if (!Array.isArray(chunks) || !chunks.length) refuse('the cohort receipt manifest has no chunks');
  if (chunks.length > VERIFY_BATCH) refuse(`the cohort receipt manifest names ${chunks.length} chunks; the most is ${VERIFY_BATCH}`);
  for (const chunk of chunks) cohortCard(chunk, 'a cohort receipt chunk');
  const bodies = [];
  for (const chunk of chunks) {
    const body = (await files.read(chunk, url)).raw ?? null;
    if (!body) return null;
    if (body.length > MAX_FILE_BYTES) refuse(`a cohort receipt chunk is ${body.length} bytes; the most is ${MAX_FILE_BYTES}`);
    bodies.push(body);
  }
  return { manifest: raw, chunks: bodies };
}
