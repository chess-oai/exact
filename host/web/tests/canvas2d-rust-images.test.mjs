// Rust Canvas 2D draws on the web's JS target draw images (drawImage and createPattern)
// for both bundled assets and app:/ files, redrawing when an app:/ file is replaced.
import { expect } from 'bun:test';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { deflateSync } from 'node:zlib';
import { suiteBrowser } from '../../../scripts/agent-launch.mjs';
import { engineTests } from '../../../scripts/coverage.mjs';
import { within } from '../../../scripts/paths.mjs';

const { chromium: test } = await engineTests(['chromium']);
const checkout = resolve(import.meta.dir, '../../..');

// Minimal valid RGBA PNG of solid color (width x height).
function solidPng(width, height, [r, g, b, a]) {
  const crcTable = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = (c & 1) ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    crcTable[n] = c >>> 0;
  }
  const crc = bytes => {
    let c = 0xffffffff;
    for (const byte of bytes) c = crcTable[(c ^ byte) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const out = new Uint8Array(12 + data.length), view = new DataView(out.buffer);
    view.setUint32(0, data.length);
    for (let i = 0; i < 4; i++) out[4 + i] = type.charCodeAt(i);
    out.set(data, 8);
    view.setUint32(8 + data.length, crc(out.subarray(4, 8 + data.length)));
    return out;
  };
  const ihdr = new Uint8Array(13), iv = new DataView(ihdr.buffer);
  iv.setUint32(0, width); iv.setUint32(4, height); ihdr[8] = 8; ihdr[9] = 6;
  const raw = new Uint8Array(height * (1 + width * 4));
  for (let y = 0; y < height; y++) {
    const row = y * (1 + width * 4);
    raw[row] = 0;
    for (let x = 0; x < width; x++) {
      raw[row + 1 + x * 4] = r; raw[row + 2 + x * 4] = g;
      raw[row + 3 + x * 4] = b; raw[row + 4 + x * 4] = a;
    }
  }
  const sig = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
  const parts = [sig, chunk('IHDR', ihdr), chunk('IDAT', deflateSync(raw)), chunk('IEND', new Uint8Array(0))];
  const total = parts.reduce((n, p) => n + p.length, 0), out = new Uint8Array(total);
  let at = 0;
  for (const p of parts) { out.set(p, at); at += p.length; }
  return out;
}

test('a Rust draw on the JS target draws asset and app:/ images with drawImage and createPattern', async () => {
  const fixture = mkdtempSync(resolve(tmpdir(), 'exact-rust-draw-img-'));
  const appDir = resolve(fixture, 'app'), dist = resolve(fixture, 'dist');
  let server;
  try {
    mkdirSync(resolve(appDir, 'assets'), { recursive: true });
    mkdirSync(resolve(appDir, 'data/src'), { recursive: true });
    writeFileSync(resolve(appDir, 'assets/swatch.png'), solidPng(4, 4, [255, 0, 0, 255]));
    writeFileSync(resolve(appDir, 'assets/tile.png'), solidPng(2, 2, [0, 180, 0, 255]));
    writeFileSync(resolve(appDir, 'app.json'), JSON.stringify({
      name: 'RustDrawImg',
      app: { id: 'com.example.rustdrawimg', name: 'RustDrawImg' },
      rust: { data: { crate: 'rustdrawimg-data', type: 'rustdrawimg_data::AppData' } },
    }, null, 2));
    writeFileSync(resolve(appDir, 'data/Cargo.toml'), `[package]
name = "rustdrawimg-data"
version.workspace = true
edition.workspace = true
license.workspace = true
publish = false
workspace = "../.exact/shells"

[lib]
name = "rustdrawimg_data"
crate-type = ["rlib"]

[dependencies]
exact-runner.workspace = true
`);
    writeFileSync(resolve(appDir, 'data/src/lib.rs'), `use exact_runner::{
    exact_canvas::{Context2d, DrawError, Frame},
    DataError, DataSource, Value,
};

#[derive(Default)]
pub struct AppData;

impl DataSource for AppData {
    fn grants(&self) -> &'static str {
        "fs.read app:/data\nfs.write app:/data"
    }

    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }

    fn draw_2d(
        &mut self,
        surface: &str,
        _: &[Value],
        ctx: &Context2d,
        _: &Frame,
    ) -> Result<bool, DrawError> {
        if surface != "board" {
            return Err("unknown surface".into());
        }
        ctx.clear_rect(0.0, 0.0, 60.0, 20.0);
        // Left third: bundled asset via drawImage.
        ctx.draw_image_with_image_handle_and_dw_and_dh("assets/swatch.png", 0.0, 0.0, 20.0, 20.0)?;
        // Middle third: bundled asset via createPattern.
        if let Some(pattern) = ctx.create_pattern_with_image_handle("assets/tile.png", "repeat")? {
            ctx.set_fill_style_canvas_pattern(&pattern);
            ctx.fill_rect(20.0, 0.0, 20.0, 20.0);
        }
        // Right third: app:/ file via drawImage.
        ctx.draw_image_with_image_handle_and_dw_and_dh("app:/data/live.png", 40.0, 0.0, 20.0, 20.0)?;
        Ok(false)
    }
}
`);
    writeFileSync(resolve(appDir, 'app.contract'), `component App
  view
    canvas surface=board() width=60 height=20 bitmap-width=60 bitmap-height=20 testId="board"
`);

    const build = Bun.spawn([process.execPath, 'host/web/build.mjs', appDir, '--render', 'none'], {
      cwd: checkout,
      env: { ...process.env, EXACT_WEB_DIST: dist },
      stdout: 'pipe', stderr: 'pipe',
    });
    const [code, out, err] = await Promise.all([
      build.exited, new Response(build.stdout).text(), new Response(build.stderr).text(),
    ]);
    expect(code, out + err).toBe(0);

    const distReal = realpathSync(dist);
    server = Bun.serve({
      hostname: '127.0.0.1', port: 0,
      async fetch({ url }) {
        const path = new URL(url).pathname.replace(/^\/+/, '') || 'index.html';
        const file = resolve(distReal, path);
        if (!within(distReal, file)) return new Response(null, { status: 403 });
        const f = Bun.file(file);
        return await f.exists() ? new Response(f) : new Response(null, { status: 404 });
      },
    });

    const browser = await suiteBrowser();
    const context = await browser.newContext({ deviceScaleFactor: 1 });
    try {
      const page = await context.newPage();
      await page.goto(`${server.url}?agent=1&storage=rust-draw-img`);
      // Wait for initial boot + bundled asset decodes (left red, middle green).
      await page.waitForFunction(() => {
        const c = document.querySelector('[data-testid="board"] canvas');
        if (!c) return false;
        const ctx = c.getContext('2d');
        const left = ctx.getImageData(10, 10, 1, 1).data;
        const mid = ctx.getImageData(30, 10, 1, 1).data;
        return left[0] === 255 && left[1] === 0 && left[3] === 255
          && mid[0] === 0 && mid[1] === 180 && mid[3] === 255;
      }, null, { timeout: 20_000 });

      // Write an app:/data/live.png blue image into the app's file store and notify fileChanged.
      const blueBytes = Array.from(solidPng(4, 4, [0, 0, 255, 255]));
      const yellowBytes = Array.from(solidPng(4, 4, [255, 255, 0, 255]));
      await page.evaluate(async bytes => {
        const { storageKey } = await import('/storage-environment.js');
        const { createFileStore } = await import('/storage-fs.js');
        const store = createFileStore(storageKey(globalThis.exact.data.appId));
        await store.writeFile('app:/data/live.png', new Uint8Array(bytes));
        globalThis.exact.canvas2dHost.fileChanged('app:/data/live.png');
      }, blueBytes);

      await page.waitForFunction(() => {
        const c = document.querySelector('[data-testid="board"] canvas');
        const right = c.getContext('2d').getImageData(50, 10, 1, 1).data;
        return right[0] === 0 && right[1] === 0 && right[2] === 255 && right[3] === 255;
      }, null, { timeout: 10_000 });

      // Overwrite app:/data/live.png with yellow and verify the Rust draw redraws it live.
      await page.evaluate(async bytes => {
        const { storageKey } = await import('/storage-environment.js');
        const { createFileStore } = await import('/storage-fs.js');
        const store = createFileStore(storageKey(globalThis.exact.data.appId));
        await store.writeFile('app:/data/live.png', new Uint8Array(bytes));
        globalThis.exact.canvas2dHost.fileChanged('app:/data/live.png');
      }, yellowBytes);

      await page.waitForFunction(() => {
        const c = document.querySelector('[data-testid="board"] canvas');
        const right = c.getContext('2d').getImageData(50, 10, 1, 1).data;
        return right[0] === 255 && right[1] === 255 && right[2] === 0 && right[3] === 255;
      }, null, { timeout: 10_000 });

      const pixels = await page.evaluate(() => {
        const ctx = document.querySelector('[data-testid="board"] canvas').getContext('2d');
        return [10, 30, 50].map(x => Array.from(ctx.getImageData(x, 10, 1, 1).data));
      });
      expect(pixels).toEqual([
        [255, 0, 0, 255],
        [0, 180, 0, 255],
        [255, 255, 0, 255],
      ]);
    } finally {
      await context.close();
    }
  } finally {
    server?.stop(true);
    rmSync(fixture, { recursive: true, force: true });
  }
}, 300000);
