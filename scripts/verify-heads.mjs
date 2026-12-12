import { spawnSync } from 'node:child_process';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { assertOwnTarget, parseManifest } from './paths.mjs';
import { ENVELOPE_BYTES, Refusal, parseExactJson, refuse, stringifyExactJson } from './deploy-signing.mjs';

const MAX_REQUEST_BYTES = 64 << 20, UTF8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
const isObj = (v) => Boolean(v) && typeof v === 'object' && !Array.isArray(v), isOptStr = (v) => v === null || typeof v === 'string';
const isInt = (v) => (typeof v === 'number' && Number.isSafeInteger(v) && v >= 0) || (typeof v === 'bigint' && v >= 0n);
const isSha256 = (v) => typeof v === 'string' && /^[0-9a-f]{64}$/.test(v);
const isFileCard = (v) => isObj(v) && typeof v.url === 'string' && isSha256(v.sha256) && isInt(v.bytes);
const isCarried = (v) => v === null || (isObj(v) && typeof v.raw === 'string' && typeof v.canonical === 'string' && Object.hasOwn(v, 'value'));
const frame = (bytes) => { const len = Buffer.alloc(4); len.writeUInt32BE(bytes.length); return [len, bytes]; };

/** The verifier process failed to run or returned an unreadable reply: callers must fail closed rather than treat a head or record as unauthenticated. */
export class VerifierError extends Refusal {}

/** Validate one reply line from `exact-bake verify-head`, throwing `VerifierError` on any malformed shape. */
export function validateVerifyReply(answer, index = 0) {
  const fail = (detail) => { throw new VerifierError(`exact-bake verify-head returned malformed reply ${index}: ${detail}`); };
  if (!isObj(answer)) fail('expected a JSON object');
  const keys = Object.keys(answer);
  if (Object.hasOwn(answer, 'problem')) {
    if (typeof answer.problem !== 'string' || !answer.problem) fail('problem must be a nonempty string');
    for (const k of keys) if (k !== 'problem' && k !== 'foreignApp' && k !== 'malformedJson') fail(`unexpected key ${JSON.stringify(k)}`);
    if ((answer.foreignApp !== undefined && answer.foreignApp !== true) || (answer.malformedJson !== undefined && answer.malformedJson !== true)) fail('invalid problem flag');
    return answer;
  }
  for (const k of keys) if (!['authenticated', 'entryDigest', 'head', 'inlineCohort', 'cohortCard'].includes(k)) fail(`unexpected key ${JSON.stringify(k)}`);
  if (typeof answer.authenticated !== 'boolean' || !isSha256(answer.entryDigest)) fail('invalid authenticated/entryDigest');
  const h = answer.head;
  if (!isObj(h) || !isObj(h.app) || typeof h.app.id !== 'string' || !h.app.id || !isOptStr(h.app.name)
    || !isFileCard(h.plan) || (h.plan.formatVersion !== undefined && !isInt(h.plan.formatVersion))
    || (h.plan.kernelSchema !== undefined && typeof h.plan.kernelSchema !== 'string')) fail('invalid head.app/plan');
  if (!isObj(h.stream) || !isOptStr(h.stream.app) || typeof h.stream.channel !== 'string' || typeof h.stream.compatibilityId !== 'string' || !isInt(h.stream.seq)) fail('invalid head.stream');
  if ((h.assets !== null && (!isFileCard(h.assets) || !isInt(h.assets.count))) || !isOptStr(h.release)) fail('invalid head.assets/release');
  if (h.sunset !== null && (!isObj(h.sunset) || typeof h.sunset.message !== 'string' || !isOptStr(h.sunset.store))) fail('invalid head.sunset');
  if (answer.authenticated ? (!isObj(h.signature) || typeof h.signature.keyId !== 'string') : h.signature !== null) fail('invalid head.signature');
  if (!isCarried(answer.inlineCohort) || !isCarried(answer.cohortCard)) fail('invalid carried cohort');
  return answer;
}

const root = fileURLToPath(new URL('../', import.meta.url));
let verifier;

function exactBake() {
  const target = resolve(root, process.env.CARGO_TARGET_DIR ?? 'target');
  assertOwnTarget(target, root);
  if (verifier?.target === target) return verifier.binary;
  const built = spawnSync('cargo', ['build', '--quiet', '--locked', '--offline', '-p', 'exact-bake', '--bin', 'exact-bake',
    '--target-dir', target, '--target', 'host-tuple', '--message-format=json-render-diagnostics'], {
    cwd: root, encoding: 'utf8', maxBuffer: 64 << 20, timeout: 600_000,
  });
  if (built.status !== 0) throw new VerifierError(`could not build exact-bake: ${built.error?.message ?? (built.stderr.trim() || built.signal || built.status)}`);
  const artifacts = built.stdout.split('\n').filter(Boolean).map(line => JSON.parse(line));
  const binary = artifacts.find(message => message.reason === 'compiler-artifact' && message.target.name === 'exact-bake' && message.target.kind.includes('bin'))?.executable;
  if (!binary) throw new VerifierError('could not build exact-bake: Cargo reported no executable');
  verifier = { target, binary };
  return binary;
}

/** Resolve AppDrop's origin URL (or validate `deploy.signing` when `check` is
 * true) through `exact-bake` so the publisher and bake share
 * `exact_update::TrustRoot`'s parser and refusals for the whole key table
 * (LLP 1026 D11). */
export function resolveAppdropOrigin(signing, { check = false } = {}) {
  const payload = Buffer.from(JSON.stringify(signing ?? null, (_key, value) => (value === undefined ? null : value)));
  if (payload.length > 0xffffffff) refuse('deploy.signing JSON exceeds 4 GiB frame limit');
  const args = check ? ['appdrop-origin', '--check'] : ['appdrop-origin'];
  const result = spawnSync(exactBake(), args, {
    input: Buffer.concat(frame(payload)), encoding: 'utf8', maxBuffer: payload.length * 4 + (16 << 20), timeout: 60_000,
  });
  if (result.error || result.status !== 0) {
    const raw = result.error?.message ?? (result.stderr.trim() || String(result.signal || result.status));
    refuse(raw.replace(/^exact-bake appdrop-origin:\s*/, ''));
  }
  if (check) return null;
  const url = result.stdout.trim();
  if (!url) refuse('exact-bake appdrop-origin returned no URL');
  return url;
}

/** The request names the binary's trust roots once: the cohort's `inputs` when given, whose `keys` the binary embeds,
 * else `keys`, a stream's key table, else the manifest's. */
function runVerifyHead(app, stream, trust, bodies, inputs, keys) {
  if (inputs !== undefined && !isObj(inputs)) throw new VerifierError('verify-head cohort inputs must be a JSON object');
  if (inputs !== undefined && keys !== undefined) throw new Error('a verify-head request names the trust roots once, as inputs or as keys');
  const config = Buffer.from(stringifyExactJson({ app: app.id, channel: stream.channel, compatibilityId: stream.compatibilityId, trust,
    ...(inputs !== undefined ? { inputs } : { keys: keys ?? app.manifest.deploy?.signing?.keys ?? {} }) }));
  if (config.length > MAX_REQUEST_BYTES) throw new VerifierError(`verify-head request is ${config.length} bytes; the most is ${MAX_REQUEST_BYTES}`);
  const input = Buffer.concat([...frame(config), ...bodies.flatMap(frame)]);
  return spawnSync(exactBake(), ['verify-head'], { input, maxBuffer: input.length * 2 + (16 << 20), timeout: 60_000 });
}

/** Validate a cohort's `compat.inputs` through `exact-bake verify-head` (bake compatibility digest and trust roots) before signing. */
export function verifyCohortInputs(app, stream, inputs, label, trust = 'production') {
  if (!isObj(inputs)) refuse(`${label}: missing cohort compatibility inputs`);
  if (!isObj(inputs.keys) || !Object.keys(inputs.keys).length) refuse(`${label}: compat.inputs carries no verification keys`);
  const r = runVerifyHead(app, stream, trust, [], inputs);
  const detail = r.error?.message ?? (r.stderr?.toString('utf8').trim() || r.signal || r.status);
  if (r.error || r.signal || (r.status !== 0 && r.status !== 1)) throw new VerifierError(`exact-bake verify-head failed: ${detail}`);
  if (r.status === 1) {
    const problem = r.stderr?.toString('utf8').trim().replace(/^exact-bake verify-head:\s*/, '');
    if (!problem) throw new VerifierError('exact-bake verify-head exited with status 1 and no error message');
    refuse(`${label}: ${problem}`);
  }
  if (r.stdout?.length) throw new VerifierError('exact-bake verify-head returned unexpected stdout for a cohort check');
}

/** Pass the binary's trust policy explicitly in a framed stdin record so large key tables never hit argv limits. */
export function verifyHeads(bodies, app, stream, trust, { inputs, keys } = {}) {
  if (!bodies.length) return [];
  const result = runVerifyHead(app, stream, trust, bodies, inputs, keys);
  if (result.error || result.status !== 0) throw new VerifierError(`exact-bake verify-head failed: ${result.error?.message ?? (result.stderr?.toString('utf8').trim() || result.signal || result.status)}`);
  // An authenticated sequence or receipt can contain integers wider than a JS number.
  let text, answers;
  try { text = UTF8.decode(result.stdout ?? Buffer.alloc(0)); } catch (e) { throw new VerifierError(`exact-bake verify-head returned invalid UTF-8: ${e.message}`); }
  try {
    const lines = text.replace(/\r?\n$/, '').split('\n');
    if (lines.length === 1 && !lines[0]) throw new Error('empty stdout');
    answers = lines.map(parseExactJson);
  } catch (e) { throw new VerifierError(`exact-bake verify-head returned invalid JSON: ${e.message}`); }
  if (answers.length !== bodies.length) throw new VerifierError(`exact-bake verify-head returned ${answers.length} replies for ${bodies.length} inputs`);
  for (let i = 0; i < answers.length; i++) validateVerifyReply(answers[i], i);
  return answers;
}

/** Prove through `exact-bake verify-head --retired` that an unauthenticated head belongs to another key table (LLP 1156.006.000 D25). */
export function verifyRetiredHead(tool, headBytes, receiptBytes, app, stream, exactInputs = null) {
  const fail = (problem) => ({ retired: false, problem });
  if (typeof tool !== 'string' || !tool || !Buffer.isBuffer(headBytes)) return fail('no retired-head verifier or head bytes');
  const payload = { app: app.id, channel: stream.channel, compatibilityId: stream.compatibilityId, keys: app.manifest.deploy?.signing?.keys ?? {}, ...(isObj(exactInputs) ? { inputs: exactInputs } : {}) };
  const request = Buffer.from(stringifyExactJson(payload));
  const chunked = isObj(receiptBytes) && receiptBytes.manifest instanceof Uint8Array && Array.isArray(receiptBytes.chunks);
  if (chunked && receiptBytes.chunks.length > 64) return fail(`the cohort receipt has ${receiptBytes.chunks.length} chunks; the most is 64`);
  const receiptFrame = chunked ? receiptBytes.manifest : receiptBytes instanceof Uint8Array ? receiptBytes : Buffer.alloc(0);
  const chunkFrames = chunked ? receiptBytes.chunks.map((c) => ['cohort receipt chunk', c instanceof Uint8Array ? c : Buffer.alloc(0), MAX_REQUEST_BYTES]) : [];
  const frames = [['request', request, MAX_REQUEST_BYTES], ['envelope', headBytes, ENVELOPE_BYTES], ['cohort receipt', receiptFrame, MAX_REQUEST_BYTES], ...chunkFrames];
  for (const [name, bytes, max] of frames) if (bytes.length > max) return fail(`the ${name} is ${bytes.length} bytes; the most is ${max}`);
  const r = spawnSync(tool, ['verify-head', '--retired'], { input: Buffer.concat(frames.flatMap(([, bytes]) => frame(bytes))), maxBuffer: 1 << 20, timeout: 60_000 });
  if (r.error || r.status !== 0) return fail((r.error?.message ?? (r.stderr?.toString('utf8').trim() || String(r.signal || r.status))).replace(/^exact-bake verify-head:\s*/, ''));
  try {
    const lines = UTF8.decode(r.stdout ?? Buffer.alloc(0)).replace(/\r?\n$/, '').split('\n');
    if (lines.length !== 1 || !lines[0]) return fail('exact-bake verify-head did not return one reply line');
    const answer = parseManifest(lines[0]);
    if (answer?.retired === true && !Array.isArray(answer) && Object.keys(answer).length === 2 && (answer.platform === null || typeof answer.platform === 'string')) return { retired: true, platform: answer.platform };
    return fail(typeof answer?.problem === 'string' && answer.problem ? answer.problem : 'exact-bake verify-head did not prove retirement');
  } catch (e) {
    return fail(`exact-bake verify-head returned an invalid reply: ${e.message}`);
  }
}
