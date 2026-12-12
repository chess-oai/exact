// PNG, the little the fixtures, the agent's film and app icons need and nothing more:
// decode any PNG to RGBA bytes; encode RGBA
// bytes as an unfiltered RGBA image, as an animated PNG of equal frames, or as
// a contact sheet of them; shrink one. Node's zlib does the compression; this does the
// chunks, the filters, and the CRC. No dependency (rules/RULES.md: none).
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { deflateSync, inflateSync } from 'node:zlib';

const COLOR_CHUNKS = new Set(['iCCP', 'cICP', 'sRGB', 'gAMA', 'cHRM']);

/** Read samples in sRGB for comparison. ColorSync handles tagged captures on Apple hosts. */
export function readSrgbPng(path) {
  const bytes = readFileSync(path);
  if (process.platform !== 'darwin') return decodePng(bytes);
  const tags = new Set();
  for (const [type] of pngChunks(bytes)) {
    if (type === 'IDAT') break;
    if (COLOR_CHUNKS.has(type)) tags.add(type);
  }
  if (!tags.size || (tags.has('sRGB') && !tags.has('cICP'))) return decodePng(bytes);
  const dir = mkdtempSync(join(tmpdir(), 'exact-srgb-'));
  try {
    const out = join(dir, 'srgb.png');
    const r = spawnSync('sips', ['--matchTo', '/System/Library/ColorSync/Profiles/sRGB Profile.icc', path, '--out', out], { encoding: 'utf8' });
    if (r.status !== 0) throw new Error(`sips ${path}: ${r.stderr?.trim() || r.error?.message || 'conversion failed'}`);
    return decodePng(readFileSync(out));
  } finally { rmSync(dir, { recursive: true, force: true }); }
}

function* pngChunks(buf) {
  if (!buf.subarray(0, 8).equals(SIGNATURE)) throw new Error('not a PNG');
  for (let pos = 8; pos + 8 <= buf.length;) {
    const len = buf.readUInt32BE(pos);
    const type = buf.toString('latin1', pos + 4, pos + 8);
    yield [type, buf.subarray(pos + 8, pos + 8 + len)];
    if (type === 'IEND') break;
    pos += 12 + len;
  }
}

/** RGBA bytes from a PNG, optionally retaining colour-space chunks and measuring opacity before conversion to eight bits. */
export function decodePng(buf, { preserveColor = false, checkOpacity = false } = {}) {
  let width = 0, height = 0, depth = 0, color = 0, interlace = 0, palette = null, trns = null;
  const idat = [], colorChunks = [];
  for (const [type, data] of pngChunks(buf)) {
    if (type === 'IHDR') { width = data.readUInt32BE(0); height = data.readUInt32BE(4); depth = data[8]; color = data[9]; interlace = data[12]; }
    else if (type === 'PLTE') palette = data;
    else if (type === 'tRNS') trns = data;
    else if (type === 'IDAT') idat.push(data);
    // PNG requires an RGB ICC profile for RGBA output. Gray profiles cannot describe the converted pixels.
    else if (preserveColor && COLOR_CHUNKS.has(type) && (type !== 'iCCP' || (color & 2))) {
      colorChunks.push([type, Buffer.from(data)]);
    }
  }
  const metadata = colorChunks.length ? { colorChunks } : {};
  if (checkOpacity) metadata.opaque = true;
  const channels = { 0: 1, 2: 3, 3: 1, 4: 2, 6: 4 }[color];
  if (!channels || (color === 3 && !palette)) throw new Error(`unsupported PNG: color type ${color}${color === 3 ? ' without a palette' : ''}`);
  const bits = channels * depth, bpp = Math.max(1, bits >> 3), raw = inflateSync(idat.length === 1 ? idat[0] : Buffer.concat(idat));
  // In RGBA8 each output row starts before its source by one filter byte per row.
  // Unfilter left to right into that space, keeping the previous output row for prediction.
  const compact = color === 6 && depth === 8 && !interlace && raw.length === (4 * width + 1) * height;
  const size = width * height * 4;
  const out = compact ? new Uint8Array(raw.buffer, raw.byteOffset, size) : new Uint8Array(size);
  const sample = (row, x, c) => {
    const bit = (x * channels + c) * depth;
    if (depth === 16) return (row[bit >> 3] << 8) | row[(bit >> 3) + 1];
    if (depth === 8) return row[bit >> 3];
    return (row[bit >> 3] >> (8 - depth - (bit & 7))) & ((1 << depth) - 1);
  };
  const fullAlpha = (1 << depth) - 1;
  const byte = (v) => depth === 16 ? v >> 8 : depth === 8 ? v : Math.round((v * 255) / ((1 << depth) - 1));
  // Adam7's seven passes, each a smaller image of every dx-th pixel of every dy-th row.
  const passes = interlace ? [[0, 0, 8, 8], [4, 0, 8, 8], [0, 4, 4, 8], [2, 0, 4, 4], [0, 2, 2, 4], [1, 0, 2, 2], [0, 1, 1, 2]] : [[0, 0, 1, 1]];
  let at = 0;
  for (const [x0, y0, dx, dy] of passes) {
    const w = Math.ceil((width - x0) / dx), h = Math.ceil((height - y0) / dy);
    if (w <= 0 || h <= 0) continue;
    const stride = Math.ceil((w * bits) / 8);
    let prev = new Uint8Array(stride), cur = compact ? null : new Uint8Array(stride);
    for (let y = 0; y < h; y++) {
      if (compact) cur = out.subarray(y * stride, (y + 1) * stride);
      unfilter(raw[at], raw.subarray(at + 1, at + 1 + stride), prev, cur, bpp);
      at += 1 + stride;
      if (compact) {
        if (metadata.opaque) for (let i = 3; i < stride; i += 4) {
          if (cur[i] !== 255) { metadata.opaque = false; break; }
        }
      } else if (color === 2 && depth === 8 && !interlace && !trns) expandRgb(cur, out, y * width * 4);
      else for (let x = 0; x < w; x++) {
        const d = ((y0 + y * dy) * width + x0 + x * dx) * 4;
        if (color === 3) {
          const k = sample(cur, x, 0);
          out[d] = palette[3 * k]; out[d + 1] = palette[3 * k + 1]; out[d + 2] = palette[3 * k + 2]; out[d + 3] = trns && k < trns.length ? trns[k] : 255;
          if (checkOpacity && out[d + 3] !== 255) metadata.opaque = false;
        } else {
          const grey = color === 0 || color === 4, v = grey ? [sample(cur, x, 0)] : [0, 1, 2].map((c) => sample(cur, x, c));
          const [r, g, b] = (grey ? [v[0], v[0], v[0]] : v).map(byte);
          // Without an alpha channel, tRNS names the one colour that is transparent.
          const keyed = trns && v.every((s, c) => s === trns.readUInt16BE(2 * c));
          const alpha = color === 4 || color === 6 ? sample(cur, x, channels - 1) : keyed ? 0 : fullAlpha;
          out[d] = r; out[d + 1] = g; out[d + 2] = b; out[d + 3] = byte(alpha);
          if (checkOpacity && alpha !== fullAlpha) metadata.opaque = false;
        }
      }
      [prev, cur] = [cur, prev];
    }
  }
  return { width, height, data: out, ...metadata };
}
/** One scanline's bytes into `cur`, undoing its filter `f` against the line before (`prev`); `bpp` is the bytes a
 * pixel takes, at least one. */
function unfilter(f, line, prev, cur, bpp) {
  if (f === 0) return cur.set(line);
  for (let i = 0; i < line.length; i++) {
    const a = i >= bpp ? cur[i - bpp] : 0, b = prev[i], c = i >= bpp ? prev[i - bpp] : 0;
    let x = line[i];
    switch (f) {
      case 1: x += a; break;
      case 2: x += b; break;
      case 3: x += (a + b) >> 1; break;
      case 4: { const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c); x += pa <= pb && pa <= pc ? a : pb <= pc ? b : c; break; }
    }
    cur[i] = x & 255;
  }
}
function expandRgb(row, out, d) {
  for (let s = 0; s < row.length; s += 3, d += 4) {
    out[d] = row[s]; out[d + 1] = row[s + 1]; out[d + 2] = row[s + 2]; out[d + 3] = 255;
  }
}

/** An image's compressed, unfiltered scanlines. */
function scanlines({ width, height, data }) {
  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) { raw[y * (stride + 1)] = 0; Buffer.from(data.buffer, data.byteOffset + y * stride, stride).copy(raw, y * (stride + 1) + 1); }
  return deflateSync(raw);
}
const SIGNATURE = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);
/** Pixel dimensions from the first 24 bytes of a PNG. */
export function pngDimensions(buf) {
  if (buf.length < 24 || !buf.subarray(0, 8).equals(SIGNATURE) || buf.toString('latin1', 12, 16) !== 'IHDR')
    throw new Error('not a PNG');
  return { width: buf.readUInt32BE(16), height: buf.readUInt32BE(20) };
}

function header(width, height) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0); ihdr.writeUInt32BE(height, 4); ihdr[8] = 8; ihdr[9] = 6; ihdr[10] = 0; ihdr[11] = 0; ihdr[12] = 0;
  return chunk('IHDR', ihdr);
}

/** A PNG buffer from RGBA bytes and optional colour-space chunks. */
export function encodePng(image) {
  const colors = image.colorChunks?.map(([type, data]) => chunk(type, data)) ?? [];
  return Buffer.concat([SIGNATURE, header(image.width, image.height), ...colors, chunk('IDAT', scanlines(image)), chunk('IEND', Buffer.alloc(0))]);
}

/** An animated PNG of equal-size RGBA frames, each shown `delayMs` (one for all, or one each), looping. A viewer without APNG shows the first. */
export function encodeApng(frames, delayMs) {
  const { width, height } = frames[0];
  if (frames.some(f => f.width !== width || f.height !== height)) throw new Error('animated PNG: every frame must be one size');
  const actl = Buffer.alloc(8);
  actl.writeUInt32BE(frames.length, 0); actl.writeUInt32BE(0, 4);
  const parts = [SIGNATURE, header(width, height), chunk('acTL', actl)];
  let seq = 0;
  frames.forEach((frame, i) => {
    const fctl = Buffer.alloc(26);
    fctl.writeUInt32BE(seq++, 0); fctl.writeUInt32BE(width, 4); fctl.writeUInt32BE(height, 8);
    fctl.writeUInt16BE(Math.min(65535, Math.round(Array.isArray(delayMs) ? delayMs[i] : delayMs)), 20); fctl.writeUInt16BE(1000, 22);
    parts.push(chunk('fcTL', fctl));
    const data = scanlines(frame);
    if (i === 0) parts.push(chunk('IDAT', data));
    else { const fdat = Buffer.alloc(4 + data.length); fdat.writeUInt32BE(seq++, 0); data.copy(fdat, 4); parts.push(chunk('fdAT', fdat)); }
  });
  parts.push(chunk('IEND', Buffer.alloc(0)));
  return Buffer.concat(parts);
}

/** Equal-size RGBA frames in a grid, left to right, at most `columns` wide, a one-pixel gray gap between cells; shrunk by a whole factor (box average) until the sheet is at most `maxWidth` wide. `cell` is one frame's size in it. */
export function contactSheet(frames, { columns = 6, maxWidth = 2048 } = {}) {
  const cols = Math.min(columns, frames.length), rows = Math.ceil(frames.length / cols);
  const k = Math.max(1, Math.ceil((cols * frames[0].width + cols - 1) / maxWidth));
  const w = Math.floor(frames[0].width / k), h = Math.floor(frames[0].height / k);
  const width = cols * w + cols - 1, height = rows * h + rows - 1;
  const data = new Uint8Array(width * height * 4).fill(128);
  for (let i = 3; i < data.length; i += 4) data[i] = 255;
  frames.forEach((f, i) => {
    const ox = (i % cols) * (w + 1), oy = Math.floor(i / cols) * (h + 1);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
      const d = ((oy + y) * width + ox + x) * 4;
      for (let c = 0; c < 4; c++) {
        let sum = 0;
        for (let dy = 0; dy < k; dy++) for (let dx = 0; dx < k; dx++) sum += f.data[((y * k + dy) * f.width + x * k + dx) * 4 + c];
        data[d + c] = Math.round(sum / (k * k));
      }
    }
  });
  return { width, height, data, cell: [w, h] };
}

/** An image shrunk to w×h, each at most its own, by area: every pixel the mean of the pixels it covers, each
 * weighted by how much of it is covered — a box average when the factor is whole (a screenshot's `--scale`). */
export function shrink({ width, height, data, colorChunks }, w, h) {
  if (!(Number.isInteger(w) && Number.isInteger(h) && w >= 1 && h >= 1 && w <= width && h <= height)) throw new Error(`shrink: ${width}×${height} to ${w}×${h}: whole sizes, at most the image's`);
  // One axis at a time: for each pixel out, the [source, weight] pairs it covers.
  const spans = (from, to) => Array.from({ length: to }, (_, i) => {
    const f = from / to, a = i * f, b = (i + 1) * f, cells = [];
    for (let s = Math.floor(a); s < Math.min(from, Math.ceil(b)); s++) cells.push([s, (Math.min(b, s + 1) - Math.max(a, s)) / f]);
    return cells;
  });
  const xs = spans(width, w), ys = spans(height, h), mid = new Float64Array(w * height * 4), out = new Uint8Array(w * h * 4);
  for (let y = 0; y < height; y++) for (let x = 0; x < w; x++) for (const [s, k] of xs[x]) for (let c = 0; c < 4; c++) mid[(y * w + x) * 4 + c] += data[(y * width + s) * 4 + c] * k;
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) for (let c = 0; c < 4; c++) {
    let sum = 0;
    for (const [s, k] of ys[y]) sum += mid[(s * w + x) * 4 + c] * k;
    out[(y * w + x) * 4 + c] = Math.min(255, Math.round(sum));
  }
  return { width: w, height: h, data: out, ...(colorChunks ? { colorChunks } : {}) };
}

/** The RGBA bytes of a rectangle of an image, as an image. */
export function crop({ width, data }, x, y, w, h) {
  const out = new Uint8Array(w * h * 4);
  for (let row = 0; row < h; row++) out.set(data.subarray(((y + row) * width + x) * 4, ((y + row) * width + x + w) * 4), row * w * 4);
  return { width: w, height: h, data: out };
}

/** Two images of one size compared: the share of pixels whose largest channel difference exceeds `band`, and the mean absolute difference. */
export function diff(a, b, band = 8) {
  if (a.width !== b.width || a.height !== b.height) return { differing: 1, mean: 255, size: `${a.width}×${a.height} vs ${b.width}×${b.height}` };
  let over = 0, sum = 0;
  for (let i = 0; i < a.data.length; i += 4) {
    let m = 0;
    for (let c = 0; c < 3; c++) { const d = Math.abs(a.data[i + c] - b.data[i + c]); sum += d; if (d > m) m = d; }
    if (m > band) over++;
  }
  const n = a.data.length / 4;
  return { differing: over / n, mean: sum / (n * 3), size: `${a.width}×${a.height}` };
}

const CRC = new Int32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c; });
function crc32(buf) { let c = -1; for (const b of buf) c = CRC[(c ^ b) & 255] ^ (c >>> 8); return (c ^ -1) >>> 0; }
function chunk(type, data) {
  const out = Buffer.alloc(12 + data.length);
  out.writeUInt32BE(data.length, 0); out.write(type, 4, 'latin1'); data.copy(out, 8);
  out.writeUInt32BE(crc32(out.subarray(4, 8 + data.length)), 8 + data.length);
  return out;
}
