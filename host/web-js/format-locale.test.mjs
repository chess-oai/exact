// format-locale.js against the runner's oracle rows (runner/tests/it/format_locales.json, Intl's in Bun 1.4.2): each
// formatter in each locale through the record the compiler bakes, which the runner's test holds to the compiler's.
import { test, expect, mock } from 'bun:test';
import { readFileSync } from 'node:fs';

mock.module('./rt.js', () => ({ memo: (f) => f }));
mock.module('./navigation.js', () => ({ reportPlace: () => 'de-DE\0UTC\x001\0de-DE-u-hc-h12' }));
const roster = await import('./format.js');
const { formats, formatSlot, formatTag } = await import('./format-locale.js');
const oracle = JSON.parse(readFileSync(new URL('../../runner/tests/it/format_locales.json', import.meta.url), 'utf8'));
formats(Object.entries(oracle.records));
const arg = (a) => (a === '-0' ? -0 : a);

test('every formatter is Intl\'s in each locale, as the runner\'s', () => {
  const wrong = [];
  for (const [loc, name, args, want] of oracle.rows) {
    const got = roster[`x_${name}`](...args.map(arg), loc);
    if (got !== want) wrong.push(`${loc} ${name}(${JSON.stringify(args)}): ${JSON.stringify(got)}, Intl ${JSON.stringify(want)}`);
  }
  expect(wrong).toEqual([]);
  expect(oracle.rows.length).toBeGreaterThan(5000);
});

test('the format slot is the table with the hour cycle the page forces', () => {
  expect(formatTag('de', 'en-US-u-hc-h23')).toBe('de h23');
  expect(formatTag('de', 'en-US-u-rg-gbzzzz-hc-h12')).toBe('de h12');
  expect(formatTag('de-u-ca-gregory', 'en-US-u-hc-h12')).toBe('de-u-ca-gregory h12');
  expect(formatTag('de-u-hc-h12', 'en-US-u-hc-h23')).toBe('de-u-hc-h12');
  expect(formatTag('de', 'de-DE-u-hc-h11')).toBe('de');
  expect(formatTag('de', 'de-DE')).toBe('de');
  expect(formatSlot(() => 'fr')()).toBe('fr h12');
  // "" formats en-US, with no record.
  expect(roster.x_formatTime(0, 0, 'short', '')).toBe('12:00 AM');
});

test('formatDate labels strict day keys without shifting their calendar day', () => {
  for (const key of ['2026-10-16', '2024-02-29', '2000-02-29', '2400-02-29', '0001-01-01', '0099-12-31', '9999-12-31']) {
    const ms = Date.parse(`${key}T00:00:00Z`);
    for (const loc of ['', 'de', 'fr', 'ar-EG']) {
      for (const style of ['medium', 'month-year', 'month-day', 'weekday', 'weekday-short', 'weekday-narrow', 'month', 'month-short', 'iso']) {
        const want = roster.x_formatDate(ms, 0, style, loc);
        for (const offset of [-1080, -720, -420, 0, 345.5, 840, 1080]) {
          expect(roster.x_formatDate(key, offset, style, loc)).toBe(want);
        }
      }
    }
  }
  for (const key of ['', '2026-02-29', '1900-02-29', '2100-02-29', '2024-04-31',
    '2024-00-01', '2024-13-01', '2024-01-00', '2024-01-32', '0000-01-01',
    '10000-01-01', '2024-2-09', '24-02-09', '2024/02/09', ' 2024-02-09',
    '2024-02-09 ', '2024-02-09\n', '2024-02-09T00:00:00Z', '1707436800000',
    '２０２４-02-09', '2024-٠٢-09']) {
    for (const loc of ['', 'de']) {
      for (const style of ['medium', 'month-year', 'month-day', 'weekday', 'weekday-short', 'weekday-narrow', 'month', 'month-short', 'iso']) {
        expect(roster.x_formatDate(key, 0, style, loc)).toBe('');
      }
    }
  }
  for (const offset of [NaN, Infinity, -1081, 1080.1]) {
    expect(roster.x_formatDate('2026-10-16', offset, 'medium', '')).toBe('');
  }
});

test('formatTime iso is 24-hour zero-padded ASCII across every locale', () => {
  const cases = [
    [0, 0, '00:00:00'],
    [-0.5, 0, '00:00:00'],
    [-0.5, 60, '01:00:00'],
    [0, -1e-20, '00:00:00'],
    [-1, 0, '23:59:59'],
    [-1000, 0, '23:59:59'],
    [3720000, 0, '01:02:00'],
    [43200000, 0, '12:00:00'],
    [86399999, 0, '23:59:59'],
    [1790000000000, 0, '14:13:20'],
    [1790000000000.9, 345, '19:58:20'],
    [0, 1080, '18:00:00'],
    [0, -1080, '06:00:00'],
    [-62135596800000, 0, '00:00:00'],
    [253402300799999, 0, '23:59:59'],
    [-62135596800001, 0, ''],
    [253402300800000, 0, ''],
    [0, 1081, ''],
    [0, -1081, ''],
    [NaN, 0, ''],
    [Infinity, 0, ''],
    [0, -Infinity, ''],
  ];
  for (const [ms, offset, want] of cases) {
    for (const loc of ['', 'de', 'ar-EG', 'dz']) {
      expect(roster.x_formatTime(ms, offset, 'iso', loc)).toBe(want);
    }
  }
});

test('computed currency codes and digit counts match en-US and de, and invalid values print ""', () => {
  const codes = Object.keys(roster.CODES);
  expect(codes.length).toBe(24);
  for (const loc of ['', 'de']) {
    const intl = loc || 'en-US';
    for (const code of codes) {
      const want = new Intl.NumberFormat(intl, { style: 'currency', currency: code }).format(1234.5);
      expect(roster.x_formatNumber(1234.5, 'currency', code, loc)).toBe(want);
    }
    for (const bad of ['XXX', 'usd', ' USD', '', 'toString', '__proto__', 'constructor']) {
      expect(roster.x_formatNumber(1.5, 'currency', bad, loc)).toBe('');
    }
    for (const bad of [-1, 101, 2.5, NaN, Infinity, -Infinity]) {
      expect(roster.x_formatNumber(1.5, 'decimal', bad, loc)).toBe('');
    }
    for (const n of [1.5, -0]) {
      expect(roster.x_formatNumber(n, 'decimal', -0, loc)).toBe(roster.x_formatNumber(n, 'decimal', 0, loc));
    }
  }
  for (const bad of [-1, 101, 2.5, NaN, Infinity, -Infinity]) {
    expect(roster.x_toFixed(1.5, bad)).toBe('');
    expect(roster.x_toFixed(1e21, bad)).toBe('');
  }
  for (const n of [1.5, -0]) {
    expect(roster.x_toFixed(n, -0)).toBe(roster.x_toFixed(n, 0));
  }
});
