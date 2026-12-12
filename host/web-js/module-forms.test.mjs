// A release leaves out the substitute forms of modules.js no module row declares (glue.mjs unusedModuleForms): a page
// whose modules are passkeys ships neither payment sheets nor devices, arrivals or the content index. local-auth.test.mjs
// runs a permission and its check with every form left out.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseSync } from 'rolldown/utils';
import { unusedModuleForms, writeFalse } from './glue.mjs';
import { gateAgent } from './agent-gate.mjs';

// The plan as facts.rs module_rows writes it: an `answersWidget` source's readers ride as element 7, under computed keys.
const plan = (rows, before = '') => parseSync('app.js', `${before}import{modules as $modules}from"./modules.js";$modules({${rows}},{},{},{});`).program;
const row = (name, sub, readers = '') => `${JSON.stringify(name)}:["x.${name}",true,${JSON.stringify(sub)},"u","never",{},false${readers}]`;

test('a form no module row\'s substitute declares is left out, one a nested key declares is kept', () => {
  expect(unusedModuleForms(parseSync('app.js', 'const a=1;').program)).toEqual([]);
  expect(unusedModuleForms(plan(row('get', { ceremony: { answer: { type: 'public-key' } }, grants: ['auth.passkey'] })))).toEqual(['PAYMENT_SHEETS', 'DEVICES', 'ARRIVALS', 'REACH']);
  // A string holding a key's text declares nothing, nor does a string earlier in the plan that looks like the call.
  expect(unusedModuleForms(plan(`${row('a', { note: '"asks":' })},${row('b', { device: { role: 'open' } })}`, 'const s="$modules({\\"x\\":[0,0,{\\"asks\\":1}]})";')))
    .toEqual(['PAYMENT_SHEETS', 'ARRIVALS', 'REACH']);
  expect(unusedModuleForms(plan(`${row('pay', { ceremony: { asks: { ticket: 'payment' } } })},${row('set', { index: 'set' })}`))).toEqual(['DEVICES', 'ARRIVALS']);
  // An answersWidget row's readers (a computed key, element 7) are no substitute keys.
  expect(unusedModuleForms(plan(row('widget', { answersWidget: true }, ',{["asks"]:"s",["index"]:"s"}')))).toEqual(['PAYMENT_SHEETS', 'DEVICES', 'ARRIVALS', 'REACH']);
});

test('modules.js declares each form flag and its agent surface where a release writes them false', () => {
  const source = readFileSync(resolve(import.meta.dir, 'modules.js'), 'utf8');
  const out = gateAgent(writeFalse(source, 'host/web-js/modules.js', ['PAYMENT_SHEETS', 'DEVICES', 'ARRIVALS', 'REACH']), 'modules.js');
  expect(out).toContain('const PAYMENT_SHEETS = false, DEVICES = false, ARRIVALS = false, REACH = false;');
  expect(out).toContain('const AGENT_ADMITTED = false;');
  expect(out).toMatch(/if \(AGENT_ADMITTED\) \(globalThis\.exact \?\?= \{\}\)\.extensions = /);
});
