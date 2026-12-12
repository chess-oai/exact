import { test, expect, mock } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { stageRuntime } from '../web/tests/stand-ins.mjs';

// A Rust page that does not wait for its module asks for MIDI before the module's grants are known; the host's port
// report (midi-glue.js: `unavailable` at install on a browser with no Web MIDI) can land first. It is kept, and
// applied when the grant arrives, as a native host that knows the grant at boot applies it.
const nav = await import('../web/navigation.js');
mock.module('./navigation.js', () => nav);
mock.module('./prompt-glue.js', () => ({}));
mock.module('./alert-message.js', () => ({}));
mock.module('./menu-rows.js', () => ({}));
mock.module('./names.js', () => ({ sourceTypes: {} }));
const { data } = await import('./rt.js');
const { midi } = await import('./midi.js');

const MIDI_REAL = [
  'rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js',
  'strings.js', 'request-send.js', 'presence-bindings.js', 'rows.js', 'uploads.js', 'held.js',
  'overlay.js', 'roster.js', 'router.js', 'route-pattern.js', 'budget.js', 'shape.js',
  'resource-inspection.js', 'rt-link.js', 'midi.js', 'format.js', 'output.js',
];

test('a MIDI port report that arrives before the grant applies once it does', () => {
  midi({}, true);
  expect(exact.midi.state().state).toBe('denied');
  exact.midi.deliver({ ports: { state: 'unavailable' } });
  expect(exact.midi.state().state).toBe('denied');
  data.grants = 'device.midi\n';
  for (const f of data.q.splice(0)) f();
  expect(exact.midi.state().state).toBe('unavailable');
});

test('a refused midi then commit keeps the next scheduled MIDI timestamp', async () => {
  const dir = mkdtempSync(resolve(tmpdir(), 'exact-midi-refusal-'));
  const prevExact = globalThis.exact;
  globalThis.exact = undefined;
  try {
    stageRuntime(dir, MIDI_REAL, {
      'admission.js': { grantWords: 'value => String(value).split(/\\p{White_Space}+/u).filter(Boolean)' },
    });
    const rt = await import(pathToFileURL(resolve(dir, 'rt.js')).href);
    const { midi: initMidi } = await import(pathToFileURL(resolve(dir, 'midi.js')).href);
    rt.clock.agent = true;
    rt.clock.now = 0;
    rt.data.grants = 'device.midi\n';
    initMidi({ m: [['state', 'sent'], { sent: ['output', 'data', 'at'] }] }, true);
    rt.mut('write', rt.sig(null, '?n'), [], 'n');
    globalThis.exact.midi.prefer({ state: 'granted', inputs: [], outputs: ['out'] });
    const m = rt.res('m', 'exactMIDI', () => [], ['granted', []], [], null, ['granted', []], true);
    let refuse = false;
    rt.memo(() => {
      const v = m();
      if (refuse) throw new rt.Refusal('stop midi');
      return v;
    });
    rt.Sounds.midiApply([
      ['sendMIDI', ['', [0x90, 60, 100], 100]],
      ['sendMIDI', ['', [0x90, 62, 100], 500]],
    ]);
    expect(rt.Sounds.midiAnswer.due).toBe(100);
    refuse = true;
    const err = rt.advance(100, false);
    expect(typeof err).toBe('string');
    expect(rt.Sounds.midiAnswer.due).toBe(500);
    refuse = false;
    expect(rt.advance(500, false)).toBe(false);
    expect(m()[1].map(entry => entry[2])).toEqual([100, 500]);
    expect(rt.Sounds.midiAnswer.due).toBe(Infinity);
  } finally {
    globalThis.exact = prevExact;
    rmSync(dir, { recursive: true, force: true });
  }
});
