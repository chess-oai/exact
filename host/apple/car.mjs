// CoreUI storage version 17 catalogs. The lookup indexes are checked against
// Apple-generated fixtures and UIKit's named-resource APIs.
import { createHash } from 'node:crypto';
import { mkdirSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { basename, extname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { plistFile } from './assets.mjs';
import { bitmapPixels, pngHeader, pngPixels, pngBytes, resizePixels } from './image.mjs';
import { BOM, le, u16, fixed } from './car-format.mjs';
import { composerRecords } from './icon-composer.mjs';

function colorRendition(record) {
  const body = Buffer.alloc(16 + record.rgba.length * 8); le(0x434f4c52, 1, record.space, record.rgba.length).copy(body);
  record.rgba.forEach((value, i) => body.writeDoubleLE(value, 16 + i * 8));
  const tvl = le(1004, 8, 0, 0, 1006, 4, 1);
  const header = Buffer.concat([le(0x43545349, 1, 0, 0, 0, 0, 0, 0, 0), u16(1009, 0), fixed(record.name, 128), le(tvl.length, 1, 0, body.length)]);
  return Buffer.concat([header, tvl, body]);
}

/** Compress a bitmap buffer into an Apple LZFSE stream using LZVN (`bvxn`) blocks
 *  (falling back to uncompressed `bvx-` blocks when a chunk does not shrink). */
function encodeLzvnBlock(src) {
  const n = src.length, out = [], head = new Int32Array(1 << 15).fill(-1);
  let i = 0, litStart = 0;
  const emitLiterals = (start, end) => {
    for (let p = start; p < end;) {
      const rem = end - p;
      if (rem >= 16) {
        const chunk = Math.min(rem, 271);
        out.push(0xe0, chunk - 16);
        for (let k = 0; k < chunk; k++) out.push(src[p + k]);
        p += chunk;
      } else {
        out.push(0xe0 | rem);
        for (let k = 0; k < rem; k++) out.push(src[p + k]);
        p += rem;
      }
    }
  };
  while (i + 3 <= n) {
    const h = ((src[i] | (src[i + 1] << 8) | (src[i + 2] << 16)) * 2654435761) >>> 17;
    const prev = head[h];
    head[h] = i;
    const d = prev >= 0 ? i - prev : 0;
    if (d > 0 && d <= 65535 && src[prev] === src[i] && src[prev + 1] === src[i + 1] && src[prev + 2] === src[i + 2]) {
      let m = 3;
      const maxM = Math.min(n - i, 4096);
      while (m < maxM && src[prev + m] === src[i + m]) m++;
      emitLiterals(litStart, i);
      const firstM = Math.min(m, 10);
      // L = 0 lrg_d opcode: byte0 in {0x07, 0x0f, ..., 0x3f}, 16-bit LE distance.
      out.push(((firstM - 3) << 3) | 0x07, d & 0xff, (d >> 8) & 0xff);
      for (let remM = m - firstM; remM > 0;) {
        if (remM >= 16) { const chunk = Math.min(remM, 271); out.push(0xf0, chunk - 16); remM -= chunk; }
        else { out.push(0xf0 | remM); remM = 0; }
      }
      i += m; litStart = i;
    } else i++;
  }
  emitLiterals(litStart, n);
  out.push(0x06, 0, 0, 0, 0, 0, 0, 0);
  const payload = Buffer.from(out);
  if (payload.length + 12 >= n + 8) return Buffer.concat([Buffer.from('bvx-'), le(n), src]);
  return Buffer.concat([Buffer.from('bvxn'), le(n, payload.length), payload]);
}

function encodeLzfse(src) {
  const chunks = [];
  for (let off = 0; off < src.length; off += 65536) {
    chunks.push(encodeLzvnBlock(src.subarray(off, Math.min(off + 65536, src.length))));
  }
  chunks.push(Buffer.from('bvx$'));
  return Buffer.concat(chunks);
}

function imageRendition(record) {
  const { width, height, pixels, stride } = record;
  // CoreUI reads MLEC opacity (flags bit 1) and premultiplied GA8 alpha only on compressed encodings;
  // compress tinted bitmaps with LZFSE (`bvxn` LZVN blocks, falling back to `bvx-` when incompressible).
  const body = record.opaque == null
    ? Buffer.concat([Buffer.from('MLEC'), le(0, 0, pixels.length), pixels])
    : (() => {
        const compressed = encodeLzfse(pixels);
        return Buffer.concat([Buffer.from('MLEC'), le(record.opaque ? 2 : 0, 4, compressed.length), compressed]);
      })();
  const tvl = le(1001, 20, 1, 0, 0, width, height, 1003, 28, 1, 0, 0, 0, 0, width, height, 1004, 8, 0, 0x3f800000, 1006, 4, 1, 1007, 4, stride);
  const header = Buffer.concat([le(0x43545349, 1, record.kind === 'icon' ? 0 : 16, width, height, (record.scale ?? 1) * 100, record.format ?? 0x41524742, record.space ?? 1, 0), u16(12, 0), fixed(record.filename, 128), le(tvl.length, 1, 0, body.length)]);
  return Buffer.concat([header, tvl, body]);
}

function multisizeRendition(record) {
  const body = Buffer.concat([Buffer.from('SISM'), le(1, record.sizes.length), ...record.sizes.map(size => le(...size))]);
  const tvl = le(1004, 8, 0, 0, 1006, 4, 1);
  return Buffer.concat([le(0x43545349, 1, 0, 0, 0, 0, 0, 0, 0), u16(1010, 0), fixed(record.name, 128), le(tvl.length, 1, 0, body.length), tvl, body]);
}

export function assetCatalog(records, minimum = '17.0') {
  // actool writes one MultiSized Image per icon name and idiom at UIAppearanceAny (0).
  const iconGroups = new Map();
  for (const record of records.filter(record => record.kind === 'icon')) {
    const key = `${record.name}:${record.idiom}`, size = [record.width / record.scale, record.height / record.scale, record.index];
    if (!iconGroups.has(key)) iconGroups.set(key, { ...record, dark: false, appearance: 0, kind: 'multisize', sizes: [] });
    if (!iconGroups.get(key).sizes.some(s => s[0] === size[0] && s[1] === size[1] && s[2] === size[2])) iconGroups.get(key).sizes.push(size);
  }
  const renditions = [...records, ...iconGroups.values()], composed = records.some(record => record.kind === 'composer'), dimension = composed || iconGroups.size > 0;
  const names = [...new Set(records.map(record => record.name))].sort();
  if (names.length >= 65536) throw new Error('host/apple: too many named assets');
  const identifiers = new Map(names.map((name, i) => [name, i + 1]));
  const bom = new BOM(), hash = createHash('sha256');
  for (const record of records) { hash.update(JSON.stringify({ ...record, pixels: undefined, original: undefined })); if (record.pixels) hash.update(record.pixels); }
  const header = Buffer.concat([le(0x43544152, 974, 17, 0, renditions.length), fixed('@(#)PROGRAM:CoreUI  PROJECT:CoreUI-974.1', 128), fixed('Exact portable asset compiler', 256), hash.digest().subarray(0, 16), le(0, 2, 1, 2)]);
  bom.variable('CARHEADER', header);
  const part = record => record.part ?? ({ image: 181, icon: 220, multisize: 218 })[record.kind] ?? 217;
  const attributes = [7, 13, 12, 15, 16, ...(dimension ? [9] : []), ...(composed ? [24] : []), 17, 1, 2];
  bom.tree('RENDITIONS', renditions.map(record => [u16(record.appearance ?? (record.dark ? 1 : 0), 0, record.scale ?? 1, record.idiom ?? 0, 0, ...(dimension ? [record.kind === 'icon' ? record.index : 0] : []), ...(composed ? [0] : []), identifiers.get(record.name), 85, part(record)),
    record.kind === 'composer' ? record.encode(identifiers) : record.kind === 'multisize' ? multisizeRendition(record) : ['image', 'icon'].includes(record.kind) ? imageRendition(record) : colorRendition(record)]));
  bom.tree('FACETKEYS', names.map(name => [Buffer.from(name), u16(0, 0, 3, 1, 85, 2, part(records.find(record => record.name === name && record.part === 245) ?? records.find(record => record.name === name)), 17, identifiers.get(name))]));
  const used = new Set(records.map(record => record.appearance ?? (record.dark ? 1 : 0)));
  const appearances = [['UIAppearanceAny', 0], ['UIAppearanceDark', 1], ['UIAppearanceLight', 4], ['ISAppearanceTintable', 10]]
    .filter(([, id]) => composed || used.has(id) || (id === 0 && !records.length)).map(([name, id]) => [Buffer.from(name), u16(id)]);
  const appearanceIds = new Set([0, ...appearances.map(([, id]) => id.readUInt16LE(0))]);
  for (const record of renditions) if (!appearanceIds.has(record.appearance ?? (record.dark ? 1 : 0))) throw new Error(`host/apple: undeclared appearance id for ${record.name}`);
  bom.tree('APPEARANCEKEYS', appearances);
  bom.variable('KEYFORMAT', le(0x6b666d74, 0, attributes.length, ...attributes));
  const metadata = Buffer.alloc(1028); metadata.write('META'); metadata.write(minimum, 260, 255); metadata.write('ios', 516); metadata.write('Exact portable asset compiler', 772);
  bom.variable('EXTENDED_METADATA', metadata);
  bom.tree('BITMAPKEYS', names.map(name => {
    const matching = renditions.filter(record => record.name === name);
    const mask = read => matching.reduce((bits, record) => bits | (1 << read(record)), 0) >>> 0;
    return [identifiers.get(name), le(1, 0, 4 + attributes.length * 4, attributes.length, 0xffffffff, 1, mask(record => record.scale ?? 1), mask(record => record.idiom ?? 0), 1,
      ...(dimension ? [mask(record => record.kind === 'icon' ? record.index : 0)] : []), ...(composed ? [1] : []), 0xffffffff, 0xffffffff, 0xffffffff)];
  }), true, 1024);
  return bom.finish();
}

function component(value, where) {
  if (!['string', 'number'].includes(typeof value) || value === '') throw new Error(`host/apple: invalid color component in ${where}`);
  const number = typeof value === 'string' && /^0x[\da-f]{2}$/i.test(value) ? parseInt(value.slice(2), 16) / 255 : Number(value);
  if (!Number.isFinite(number) || number < 0 || number > 1) throw new Error(`host/apple: invalid color component in ${where}`);
  return number;
}

function decodePng(file, decode) {
  try { return decode(); }
  catch (error) {
    const message = error instanceof Error ? error.message : String(error);
    if (message.includes(file)) throw error;
    throw new Error(`${message.startsWith('host/apple:') ? message : `host/apple: ${message}`} in ${file}`, { cause: error });
  }
}

/** Each catalog's records; `fallbacks`, by icon name, the PNG an Icon Composer project's icon
 * is drawn from for older iOS (`--exact-icon-fallback <name>=<png>`). */
export function catalogRecords(catalogs, fallbacks = {}) {
  const records = [], seen = new Set();
  const walk = (path, namespace = '') => {
    const suffix = extname(path), contents = resolve(path, 'Contents.json');
    if (suffix === '.icon') {
      const icon = composerRecords(path, fallbacks[basename(path, suffix)]);
      for (const name of new Set(icon.map(record => record.name))) {
        if (seen.has(name)) throw new Error(`host/apple: duplicate named asset ${name}`); seen.add(name);
      }
      records.push(...icon); return;
    }
    if (['.colorset', '.imageset', '.appiconset'].includes(suffix)) {
      const name = namespace + basename(path, suffix), declaration = JSON.parse(readFileSync(contents, 'utf8'));
      if (seen.has(name)) throw new Error(`host/apple: duplicate named asset ${name}`); seen.add(name);
      const variants = new Set();
      if (Object.keys(declaration.properties ?? {}).length) throw new Error(`host/apple: portable asset properties are not implemented yet in ${contents}`);
      for (const entry of declaration.colors ?? declaration.images ?? []) {
        if (suffix !== '.colorset' && !entry.filename) continue;
        const appearances = entry.appearances ?? [];
        // iOS 18's tinted icon (ISAppearanceTintable, 10) is valid only in an .appiconset; actool drops explicit `light` there.
        const values = suffix === '.appiconset' ? ['dark', 'tinted'] : ['light', 'dark'];
        if (!Array.isArray(appearances) || appearances.length > 1 || appearances.some(a => a?.appearance !== 'luminosity' || !values.includes(a.value)))
          throw new Error(`host/apple: unsupported asset appearance in ${contents}`);
        const appearance = { dark: 1, light: 4, tinted: 10 }[appearances[0]?.value] ?? 0;
        const dark = appearance === 1, light = appearance === 4, tinted = appearance === 10, idiom = { universal: 0, iphone: 1, ipad: 2 }[entry.idiom ?? 'universal'];
        if (idiom == null) throw new Error(`host/apple: unsupported asset idiom in ${contents}`);
        if (suffix === '.imageset' || suffix === '.appiconset') {
          const scale = { '1x': 1, '2x': 2, '3x': 3 }[entry.scale ?? '1x'], filename = entry.filename;
          if (!scale || basename(filename) !== filename || extname(filename).toLowerCase() !== '.png') throw new Error(`host/apple: unsupported image source in ${contents}`);
          const file = resolve(path, filename), bytes = readFileSync(file);
          if (suffix === '.appiconset') {
            const header = decodePng(file, () => pngHeader(bytes));
            if (entry.idiom !== 'universal' || entry.platform !== 'ios' || entry.size !== '1024x1024' || header.width !== 1024 || header.height !== 1024 || scale !== 1)
              throw new Error(`host/apple: portable app icons currently require a universal iOS 1024x1024 image in ${contents}`);
            const variant = appearances[0]?.value ?? 'any';
            if (variants.has(variant)) throw new Error(`host/apple: duplicate icon appearance in ${contents}`); variants.add(variant);
            const original = decodePng(file, () => pngPixels(bytes, tinted ? { reject16Bit: file } : undefined));
            const bitmap = bitmapPixels(original, { monochrome: tinted, file });
            for (const idiom of [1, 2]) records.push({ name, kind: 'icon', dark, ...(tinted ? { appearance: 10 } : {}), idiom, scale, index: 1, filename, original, ...bitmap });
            continue;
          }
          const original = decodePng(file, () => pngPixels(bytes));
          const variant = `${appearance}:${idiom}:${scale}`;
          if (variants.has(variant)) throw new Error(`host/apple: duplicate image variant in ${contents}`); variants.add(variant);
          records.push({ name, kind: 'image', dark, ...(light ? { appearance: 4 } : {}), idiom, scale, filename, ...bitmapPixels(original) });
          continue;
        }
        const color = entry.color, c = color?.components, space = { srgb: 1, 'gray-gamma-22': 2, 'display-p3': 3 }[color?.['color-space']];
        if (!c || !space) throw new Error(`host/apple: unsupported color encoding in ${contents}`);
        const variant = `${appearance}:${idiom}`;
        if (variants.has(variant)) throw new Error(`host/apple: duplicate color variant in ${contents}`); variants.add(variant);
        records.push({ name, dark, ...(light ? { appearance: 4 } : {}), idiom, space, rgba: (space === 2 ? [c.white, c.alpha] : [c.red, c.green, c.blue, c.alpha]).map(value => component(value, contents)) });
      }
      if (!variants.size) throw new Error(`host/apple: empty asset set in ${contents}`);
      return;
    }
    if (suffix && suffix !== '.xcassets') throw new Error(`host/apple: the portable asset compiler does not yet implement ${suffix} (${path})`);
    const entries = readdirSync(path, { withFileTypes: true });
    const info = entries.some(entry => entry.name === 'Contents.json') ? JSON.parse(readFileSync(contents, 'utf8')) : {};
    const prefix = namespace + (info.properties?.['provides-namespace'] ? basename(path) + '/' : '');
    for (const entry of entries.sort((a, b) => a.name.localeCompare(b.name, 'en'))) if (entry.isDirectory()) walk(resolve(path, entry.name), prefix);
  };
  for (const path of catalogs) walk(path);
  return records;
}

/** Read names and rendition metadata from the compiled file, independently of its source catalog. */
export function assetCatalogInfo(bytes) {
  const fail = () => { throw new Error('host/apple: malformed asset catalog'); };
  const range = (offset, length) => { if (!Number.isSafeInteger(offset) || !Number.isSafeInteger(length) || offset < 0 || length < 0 || offset + length > bytes.length) fail(); return bytes.subarray(offset, offset + length); };
  const integer = offset => range(offset, 4).readUInt32BE();
  if (range(0, 8).toString() !== 'BOMStore' || integer(8) !== 1) fail();
  const index = integer(16), count = integer(index); range(index + 4, count * 8);
  const block = id => { if (!id || id >= count) fail(); return range(integer(index + 4 + id * 8), integer(index + 8 + id * 8)); };
  const variables = new Map(), start = integer(24), end = start + integer(28); range(start, end - start);
  let offset = start + 4;
  for (let i = 0; i < integer(start); i++) {
    const id = integer(offset), length = range(offset + 4, 1)[0];
    if (offset + 5 + length > end) fail();
    const name = range(offset + 5, length).toString(); if (variables.has(name)) fail();
    variables.set(name, id); offset += 5 + length;
  }
  const tree = name => {
    const header = block(variables.get(name));
    if (header.length < 29 || header.subarray(0, 4).toString() !== 'tree') fail();
    const rows = [], visited = new Set();
    const visit = (id, depth = 0) => {
      if (visited.has(id) || depth > 32) fail(); visited.add(id);
      const node = block(id); if (node.length < 12) fail();
      const leaf = node.readUInt16BE(), length = node.readUInt16BE(2);
      if (leaf > 1 || 12 + length * 8 > node.length) fail();
      for (let i = 0; i < length; i++) {
        const value = node.readUInt32BE(12 + i * 8), key = node.readUInt32BE(16 + i * 8);
        if (leaf) rows.push([header[20] ? key : block(key), block(value)]); else visit(value, depth + 1);
      }
    };
    visit(header.readUInt32BE(8)); return rows;
  };
  const format = block(variables.get('KEYFORMAT'));
  if (format.length < 12 || format.readUInt32LE() !== 0x6b666d74 || format.readUInt32LE(8) > 64 || format.length !== 12 + format.readUInt32LE(8) * 4) fail();
  const attributes = Array.from({ length: format.readUInt32LE(8) }, (_, i) => format.readUInt32LE(12 + i * 4));
  if (![12, 15, 17, 2].every(attribute => attributes.includes(attribute))) fail();
  const names = new Map();
  for (const [key, value] of tree('FACETKEYS')) {
    if (value.length < 6 || value.length !== 6 + value.readUInt16LE(4) * 4) fail();
    for (let i = 6; i < value.length; i += 4) if (value.readUInt16LE(i) === 17) names.set(value.readUInt16LE(i + 2), key.toString());
  }
  const appearanceEntries = variables.has('APPEARANCEKEYS') ? tree('APPEARANCEKEYS').map(([key, value]) => { if (value.length !== 2) fail(); return [key.toString(), value.readUInt16LE(0)]; }) : [];
  const appearanceNames = new Map(appearanceEntries.map(([name, id]) => [id, name]));
  const attributeNames = { 1: 'kCRThemeElementName', 2: 'kCRThemePartName', 7: 'kCRThemeAppearanceName', 9: 'kCRThemeDimension2Name', 12: 'kCRThemeScaleName', 13: 'kCRThemeLocalizationName', 15: 'kCRThemeIdiomName', 16: 'kCRThemeSubtypeName', 17: 'kCRThemeIdentifierName', 24: 'kCRThemeDisplayGamutName' };
  const compressions = { 1: 'rle', 2: 'zip', 3: 'lzvn', 4: 'lzfse', 5: 'jpeg-lzfse', 6: 'blurred', 7: 'astc', 8: 'palette-img', 10: 'deepmap-lzfse', 11: 'deepmap2' };
  const car = block(variables.get('CARHEADER'));
  if (car.length !== 436 || car.readUInt32LE() !== 0x43544152 || car.readUInt32LE(8) !== 17) fail();
  const info = [{ StorageVersion: car.readUInt32LE(8), ...(appearanceEntries.length ? { Appearances: Object.fromEntries(appearanceEntries) } : {}), ...(attributes.every(attribute => attributeNames[attribute]) ? { 'Key Format': attributes.map(attribute => attributeNames[attribute]) } : {}) }];
  for (const [key, value] of tree('RENDITIONS')) {
    if (key.length !== attributes.length * 2 || value.length < 184 || value.readUInt32LE() !== 0x43545349) fail();
    const token = attribute => key.readUInt16LE(attributes.indexOf(attribute) * 2), name = names.get(token(17));
    const layout = value.readUInt16LE(36), types = { 12: token(2) === 220 ? 'Icon Image' : 'Image', 9: 'Vector', 1009: 'Color', 1010: 'MultiSized Image', 1019: 'Icon Stack', 1020: 'Icon Group', 1021: 'Gradient' };
    if (!name || !types[layout]) fail();
    const body = 184 + value.readUInt32LE(168), length = value.readUInt32LE(180);
    if (body + length !== value.length) fail();
    const idiom = { 0: 'universal', 1: 'phone', 2: 'pad' }[token(15)];
    const appearanceId = attributes.includes(7) ? token(7) : 0, appearance = appearanceId ? appearanceNames.get(appearanceId) : undefined;
    if (appearanceId && !appearance) fail();
    const zero = value.indexOf(0, 40), renditionName = value.subarray(40, zero < 0 || zero > 168 ? 168 : zero).toString();
    const encoding = { 0x41524742: { BitsPerComponent: 8, ColorModel: 'RGB', Encoding: 'ARGB' }, 0x47413820: { BitsPerComponent: 8, ColorModel: 'Monochrome', Encoding: 'Gray' } }[value.readUInt32LE(24)];
    const colorspace = { 1: 'srgb', 2: 'gray gamma 22', 3: 'p3', 5: 'extended linear srgb' }[value.readUInt32LE(28)];
    let bitmap, sizes;
    if (layout === 12) {
      const data = value.subarray(body, body + length);
      if (data.length) {
        if (data.length < 16 || data.subarray(0, 4).toString() !== 'MLEC') fail();
        const mlecFlags = data.readUInt32LE(4), mlecEncoding = data.readUInt32LE(8), compression = compressions[mlecEncoding];
        if (!(mlecFlags & 1) && 16 + data.readUInt32LE(12) > data.length) fail();
        bitmap = { ...(mlecEncoding === 0 || compression ? { Opaque: Boolean(compression && (mlecFlags & 2)) } : {}), ...(compression ? { Compression: compression } : {}) };
      }
    } else if (layout === 1010) {
      const data = value.subarray(body, body + length);
      if (data.length < 12 || data.subarray(0, 4).toString() !== 'SISM') fail();
      const sizeCount = data.readUInt32LE(8);
      if (sizeCount > 65536 || 12 + sizeCount * 12 > data.length) fail();
      sizes = Array.from({ length: sizeCount }, (_, i) => `${data.readUInt32LE(12 + i * 12)}x${data.readUInt32LE(16 + i * 12)} index:${data.readUInt32LE(20 + i * 12)} idiom:${idiom}`);
    }
    info.push({ ...(appearance ? { Appearance: appearance } : {}), Name: name, NameIdentifier: token(17), AssetType: types[layout], Scale: token(12), Idiom: idiom,
      ...(layout === 12 ? { PixelWidth: value.readUInt32LE(12), PixelHeight: value.readUInt32LE(16), RenditionName: renditionName, ...(encoding ?? {}), ...(colorspace ? { Colorspace: colorspace } : {}), ...(bitmap ?? {}), ...(token(2) === 220 && attributes.includes(9) ? { 'Icon Index': token(9) } : {}) } : {}),
      ...(sizes ? { Sizes: sizes } : {}) });
  }
  return info;
}

export function compileCatalogCommand(args) {
  const options = {}, catalogs = [];
  const flags = new Set(['--compile', '--platform', '--minimum-deployment-target', '--target-device', '--app-icon', '--alternate-app-icon', '--accent-color', '--output-partial-info-plist', '--output-format', '--exact-icon-fallback']);
  for (let i = 0; i < args.length; i++) {
    if (flags.has(args[i])) { const flag = args[i]; if (args[i + 1] == null) throw new Error(`${flag} needs a value`); const value = args[++i]; options[flag] = ['--alternate-app-icon', '--exact-icon-fallback'].includes(flag) ? [...(options[flag] ?? []), value] : value; }
    else if (args[i].startsWith('-')) throw new Error(`host/apple: unsupported asset compiler option ${args[i]}`);
    else catalogs.push(resolve(args[i]));
  }
  if (!['iphoneos', 'iphonesimulator'].includes(options['--platform'])) throw new Error('host/apple: the portable catalog compiler currently targets iOS');
  const output = options['--compile'], minimum = options['--minimum-deployment-target'] ?? '17.0';
  if (!output || !catalogs.length || !/^\d+(\.\d+){0,2}$/.test(minimum)) throw new Error('host/apple: asset compilation needs catalogs, an output directory and a valid deployment target');
  const fallbacks = Object.fromEntries((options['--exact-icon-fallback'] ?? []).map(value => {
    const at = value.indexOf('=');
    if (at < 1) throw new Error(`host/apple: --exact-icon-fallback takes <icon name>=<png>, not ${value}`);
    return [value.slice(0, at), value.slice(at + 1)];
  }));
  const records = catalogRecords(catalogs, fallbacks), bytes = assetCatalog(records, minimum);
  const keys = options['--accent-color'] ? { NSAccentColorName: options['--accent-color'] } : {};
  const primary = options['--app-icon'], alternates = options['--alternate-app-icon'] ?? [];
  const primaryDefault = primary && records.find(record => record.kind === 'icon' && record.name === primary && !record.dark && !record.appearance);
  for (const name of [primary, ...alternates].filter(Boolean)) if (!records.some(record => record.kind === 'icon' && record.name === name)) throw new Error(`host/apple: no app icon named ${name}`);
  // For iOS 17, Exact's floor, the pinned actool (Xcode 27.2) lists an alternate by its name alone, and writes
  // CFBundleIconFiles and fallback PNGs only for a primary with default artwork.
  if (primary) {
    const alternateKeys = alternates.length ? { CFBundleAlternateIcons: Object.fromEntries(alternates.map(name => [name, { CFBundleIconName: name }])) } : {};
    for (const [key, files] of [['CFBundleIcons', [`${primary}60x60`]], ['CFBundleIcons~ipad', [`${primary}60x60`, `${primary}76x76`]]])
      keys[key] = { CFBundlePrimaryIcon: { ...(primaryDefault ? { CFBundleIconFiles: files } : {}), CFBundleIconName: primary }, ...alternateKeys };
  } else if (alternates.length) throw new Error('host/apple: alternate icons require a primary app icon');
  mkdirSync(output, { recursive: true }); writeFileSync(resolve(output, 'Assets.car'), bytes);
  if (primaryDefault) for (const [name, size] of [[`${primary}60x60@2x.png`, 120], [`${primary}76x76@2x~ipad.png`, 152]])
    writeFileSync(resolve(output, name), pngBytes(resizePixels(primaryDefault.original, size, size)));
  if (options['--output-partial-info-plist']) writeFileSync(options['--output-partial-info-plist'], plistFile(keys));
  return { records, keys };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    if (process.argv[2] === '--info' && process.argv.length === 4) console.log(JSON.stringify(assetCatalogInfo(readFileSync(process.argv[3]))));
    else compileCatalogCommand(process.argv.slice(2));
  }
  catch (error) { console.error(error.message); process.exitCode = 1; }
}
