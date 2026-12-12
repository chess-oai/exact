import { test, expect } from 'bun:test';
import { symbolBox, symbolMask, symbolSize } from './symbol-geometry.js';

// Shared SVG 2 viewBox vectors also checked in kernel/src/object.rs and host/web/src/element_symbol.rs.
test('symbolBox follows SVG 2 viewBox grammar identically to the kernel and render host', () => {
  const valid = [
    ['0 0 13 24', [0, 0, 13, 24]],
    ['  0, 0, 13, 24  ', [0, 0, 13, 24]],
    ['0,0,13,24', [0, 0, 13, 24]],
    ['0 , 0 , 13 , 24', [0, 0, 13, 24]],
    ['-2.1 1.8 13.3 24', [-2.1, 1.8, 13.3, 24]],
    ['0 0 +13 24', [0, 0, 13, 24]],
    ['0 0 .5 24', [0, 0, 0.5, 24]],
    ['0 0 1e2 24', [0, 0, 100, 24]],
    ['0 0 1e+2 2.5e-1', [0, 0, 100, 0.25]],
    ['0 0\t13\n24', [0, 0, 13, 24]],
    ['0\r0\f13 24', [0, 0, 13, 24]],
    ['-0 0 13 24', [0, 0, 13, 24]],
  ];
  for (const [input, expected] of valid) {
    const got = symbolBox(input);
    expect(got).toEqual(expected);
    expect(Object.is(got[0], -0)).toBe(false);
  }

  const invalid = [
    '',
    '   ',
    '0 0 13 24,',
    ',0 0 13 24',
    ',0 13 24',
    '0,,0 13 24',
    '0, ,0 13 24',
    '0 0 0x10 24',
    '0 0 0b10 24',
    '0 0 0o10 24',
    '0 0 13. 24',
    '0 0 . 24',
    '0 0 1e 24',
    '0 0 1e+ 24',
    '0-1 13 24',
    '0 0\u00a013 24',
    '0 0\v13 24',
    '0 0 0 24',
    '0 0 13 0',
    '0 0 -13 24',
    '0 0 13 -24',
    '0 0 NaN 24',
    '0 0 Infinity 24',
    '0 0 inf 24',
    '0 0 1e40 24',
    '0 0 1e-50 24',
    '0 0 13',
    '0 0 13 24 5',
  ];
  for (const input of invalid) {
    expect(symbolBox(input)).toEqual([0, 0, 24, 24]);
  }

  // Fallback keeps path-only icons square and writes the 24x24 viewBox into the mask.
  expect(symbolSize('0 0 13 24,', 24, 'symbol:icon||0 0 13 24,|M0 0H13V24H0Z|')).toEqual([24, 24]);
  expect(symbolSize('0 0 0x10 24', 24, 'symbol:icon||0 0 0x10 24|M0 0H13V24H0Z|')).toEqual([24, 24]);
  expect(symbolSize('0 0 12 24', 24, 'symbol:icon||0 0 12 24|M0 0H12V24H0Z|')).toEqual([12, 24]);
  expect(symbolMask('M0 0H13V24H0Z', true, true, '0 0 13 24,', 24, 24, 400, false))
    .toContain("viewBox='0 0 24 24'");
});
