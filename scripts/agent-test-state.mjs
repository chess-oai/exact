// Resolve and format dotted `expect state` paths over an agent `state` reply (LLP 1017.000 P7).
import assert from 'node:assert/strict';
import { checkMasked } from './agent-drag-during.mjs';

/** Format a state value; revealed strings and containers print type and size only (LLP 1156.001 D6). */
export function formatStateValue(v, revealed = false) {
  if (!revealed || v === null || typeof v === 'number' || typeof v === 'boolean') return JSON.stringify(v);
  if (Array.isArray(v)) return `a list of ${v.length}`;
  if (typeof v === 'object') { const n = Object.keys(v).length; return `an object of ${n} ${n === 1 ? 'key' : 'keys'}`; }
  return `a ${typeof v}`;
}

/** Whether a masked state reply needs a revealed read to decide `stateHolds(got, step)` (LLP 1156.001 D6). */
export function needsReveal(got, exp, step, limit) {
  if (step.comparison === 'at-least' || step.comparison === 'at-most') return false;
  if (step.comparison !== 'in' && (got === null || exp === null || typeof got !== typeof exp
    || Array.isArray(got) !== Array.isArray(exp) || got === '' || exp === '')) return false;
  const masked = (v) => { const r = checkMasked(v, limit); return r.masked || r.exceeded; };
  return masked(got) || (step.state !== undefined && masked(exp));
}

const PLAIN_SEG = /^(?:[A-Za-z_$][\w$-]*|\d+)$/;

/** Format one path segment for error messages (`.field` or `["key"]`). */
export const formatStateField = (field) => (PLAIN_SEG.test(field) ? `.${field}` : `[${JSON.stringify(field)}]`);

/** Scan `<root>` followed by `.field`, `.index`, or `["json-key"]` segments from the start of `text`. */
export function parseStatePathPrefix(text, { allowDotSpaces = false, strictRoot = false, allowBrackets = true } = {}) {
  const rootRe = strictRoot ? /^[A-Za-z_$][\w$-]*/ : /^[^\s.[\]=!<>]+/;
  const rm = rootRe.exec(text);
  if (!rm) return null;
  const root = rm[0], fields = [];
  let i = root.length, raw = root;
  while (i < text.length) {
    let j = i;
    if (allowDotSpaces) while (j < text.length && /\s/.test(text[j])) j++;
    if (text[j] === '.') {
      const rest = text.slice(j + 1);
      const sm = (strictRoot ? /^(?:[A-Za-z_$][\w$-]*|\d+)/ : /^[^\s.[\]=!<>]+/).exec(rest);
      if (!sm) return null;
      fields.push(sm[0]);
      raw += `.${sm[0]}`;
      i = j + 1 + sm[0].length;
      continue;
    }
    if (allowBrackets && text[i] === '[') {
      if (text[i + 1] !== '"') return null;
      let k = i + 2;
      while (k < text.length && text[k] !== '"') {
        if (text[k] === '\\') k++;
        k++;
      }
      if (k >= text.length || text[k] !== '"' || text[k + 1] !== ']') return null;
      let key;
      try { key = JSON.parse(text.slice(i + 1, k + 1)); } catch { return null; }
      if (typeof key !== 'string') return null;
      fields.push(key);
      raw += `[${text.slice(i + 1, k + 1)}]`;
      i = k + 2;
      continue;
    }
    break;
  }
  return { root, fields, end: i, raw };
}

/** Parse a full `expect state` path (`name` with optional leading `.` for reply records). */
export function parseStatePath(name) {
  const record = name.startsWith('.');
  const body = record ? name.slice(1) : name;
  const parsed = parseStatePathPrefix(body, { strictRoot: record, allowBrackets: record });
  if (!parsed || parsed.end !== body.length) return { record, root: '', fields: [] };
  return { record, root: parsed.root, fields: parsed.fields };
}

/** Resolve a dotted/bracketed state path without formatting any value on failure. */
export function resolveStatePath(state, name) {
  assert(state && typeof state === 'object' && !Array.isArray(state) && typeof name === 'string' && name.length > 0, 'invalid state path lookup');
  const { record, root, fields } = parseStatePath(name);
  const bag = record ? state : { ...state.resources, ...state.derives, ...state.slots };
  if (!root || !Object.hasOwn(bag, root)) {
    return record
      ? { ok: false, kind: 'record', root, records: Object.keys(state).sort() }
      : { ok: false, kind: 'root', root, hasRecord: Boolean(root) && Object.hasOwn(state, root) };
  }
  let value = bag[root], path = record ? `state.${root}` : root;
  for (const field of fields) {
    if (value === null || typeof value !== 'object' || !Object.hasOwn(value, field)) {
      return { ok: false, kind: 'field', path, field, value };
    }
    value = value[field]; path += formatStateField(field);
  }
  return { ok: true, value };
}

export function formatStatePathError(res, revealed = false) {
  if (res.kind === 'record') return `no record named "${res.root}" in the state reply (it has: ${res.records.join(', ') || 'none'})`;
  if (res.kind === 'root') return `no state named "${res.root}"${res.hasRecord ? `; the reply's record is \`expect state.${res.root}\`` : ''}`;
  const description = res.value !== null && typeof res.value === 'object' && !Array.isArray(res.value)
    ? `its fields: ${Object.keys(res.value).join(', ')}` : `it is ${String(formatStateValue(res.value, revealed)).slice(0, 200)}`;
  return `${res.path} has no field "${res.field}" (${description})`;
}

export const readStatePath = (state, name, r = resolveStatePath(state, name)) => (r.ok ? { value: r.value } : { message: formatStatePathError(r) });
