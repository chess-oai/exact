// LLP 1056 D1 on the JS target: a Rust `draw`'s arguments are encoded by the declared types the build emits for every
// surface argument (ts-data.js's field-named form), as rust-data.js's type codes; one without a type by its shape.
import { test, expect, mock } from "bun:test";

mock.module("./canvas2d-glue.js", () => ({}));
mock.module("./draw.js", () => ({ drawer: null }));

test("a Rust draw's arguments are encoded by their declared types", async () => {
  const kept = ["getComputedStyle", "matchMedia", "document", "exact"].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
  try {
    globalThis.getComputedStyle = () => ({ color: "rgb(0, 0, 0)", direction: "ltr" });
    globalThis.matchMedia = () => new EventTarget();
    globalThis.document = { documentElement: {}, addEventListener() {} };
    globalThis.exact = { canvas2dGlue: () => ({ op() {}, geometry() {} }) };
    const encoded = [], memory = { buffer: new ArrayBuffer(64) };
    const writer = () => ({ u8() {}, u32() {}, f64() {}, str() {}, done: () => new Uint8Array(1) });
    const reply = [7, 5, 0, 0, 0];
    const reader = () => ({ u32: () => reply.shift(), u8: () => reply.shift(), bytes() {}, str() {} });
    const exports = { memory, exact_logic_draw: () => 0, exact_logic_alloc: () => 16, exact_logic_dealloc() {}, exact_logic_output: () => 0, exact_logic_output_len: () => 0 };
    const logic = { writer, reader, ABI: 7, exports, session: 1, encode: (w, v, t) => encoded.push([v, t]) };
    const { engine } = await import("./canvas2d.js");
    const canvases = engine({ data: { logic, ready() {} }, clock: { now: 0 }, inflight: { n: 0 }, journal: [], After: [], views: new Map(), viewId: () => 4 });
    const node = { id: "s", x: "n", at: ["?", "n"] };
    canvases.args({ e: { isConnected: true, dataset: {} }, name: "map", args: [[["a", 1, null]], "on", 3], types: [["[", node], "s", 0], names: [] });
    globalThis.exact.wasm.exact_canvas_geometry(4, 10, 10, 1);
    expect(encoded).toEqual([[[["a", 1, null]], "[{sn?n}"], ["on", "s"], [3, "n"]]);
  } finally { for (const [name, d] of kept) d ? Object.defineProperty(globalThis, name, d) : delete globalThis[name]; }
});

test("a Rust draw exchanges image handles and decoded sizes with the page host", async () => {
  const kept = ["getComputedStyle", "matchMedia", "document", "exact"].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
  try {
    globalThis.getComputedStyle = () => ({ color: "rgb(0, 0, 0)", direction: "ltr" });
    globalThis.matchMedia = () => new EventTarget();
    globalThis.document = { documentElement: {}, addEventListener() {} };
    const asked = [];
    globalThis.exact = {
      canvas2dGlue: () => ({ op() {}, geometry() {} }),
      canvas2dHost: { image: json => { asked.push(JSON.parse(json)); return ""; } },
    };
    const seen = [], memory = { buffer: new ArrayBuffer(256) };
    const writer = () => {
      const log = [];
      return {
        u8: v => log.push(["u8", v]),
        u32: v => log.push(["u32", v]),
        f64: v => log.push(["f64", v]),
        str: v => log.push(["str", v]),
        done: () => { seen.push(log); return new Uint8Array(1); },
      };
    };
    const replies = [
      [7, 5, 0, 0, 0, 2, "assets/a.png", "app:/data/b.png"],
      [7, 5, 0, 0, 0, 2, "assets/a.png", "app:/data/b.png"],
    ];
    const reader = () => {
      const cur = replies.shift();
      return { u32: () => cur.shift(), u8: () => cur.shift(), bytes() {}, str: () => cur.shift() };
    };
    const exports = { memory, exact_logic_draw: () => 0, exact_logic_alloc: () => 16, exact_logic_dealloc() {}, exact_logic_output: () => 0, exact_logic_output_len: () => 0 };
    const logic = { writer, reader, ABI: 7, exports, session: 1, encode() {} };
    const inflight = { n: 0 };
    const { engine } = await import("./canvas2d.js");
    const canvases = engine({ data: { logic, ready() {} }, clock: { now: 0 }, inflight, journal: [], After: [], views: new Map(), viewId: () => 4 });
    canvases.args({ e: { isConnected: true, dataset: {} }, name: "scene", args: [], types: [], names: [] });
    globalThis.exact.wasm.exact_canvas_geometry(4, 20, 20, 1);

    // Draw 1: bit 3 (IMAGES=8) set, empty known image table, both returned handles requested from host.
    expect(seen).toHaveLength(1);
    expect(seen[0].slice(-2)).toEqual([["u8", 8], ["u32", 0]]);
    const lifetime = asked[0]?.canvas;
    expect(lifetime).toBeGreaterThan(0);
    expect(asked).toEqual([
      { canvas: lifetime, src: "assets/a.png" },
      { canvas: lifetime, src: "app:/data/b.png" },
    ]);
    expect(inflight.n).toBe(2);

    // Once the page finishes decoding an image, the redraw carries its decoded dimensions in the request.
    globalThis.exact.writeIn(`assets/a.png\x0016\x0012\x001\x00[${lifetime}]`);
    globalThis.exact.wasm.exact_canvas_image();
    expect(inflight.n).toBe(1);
    expect(seen).toHaveLength(2);
    expect(seen[1].slice(-5)).toEqual([["u8", 8], ["u32", 1], ["str", "assets/a.png"], ["u32", 16], ["u32", 12]]);
  } finally { for (const [name, d] of kept) d ? Object.defineProperty(globalThis, name, d) : delete globalThis[name]; }
});
