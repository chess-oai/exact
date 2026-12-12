// SVG 2 §8.2 viewBox (exact_kernel::object::parse_view_box): four decimal `<number>`s separated by
// ASCII whitespace and/or a single comma, finite in single precision with positive width and height.
const VB_NUM = '([+-]?(?:\\d+(?:\\.\\d+)?|\\.\\d+)(?:[eE][+-]?\\d+)?)';
const VB_SEP = '(?:[\\t\\n\\f\\r ]+(?:,[\\t\\n\\f\\r ]*)?|,[\\t\\n\\f\\r ]*)';
const VIEW_BOX = new RegExp(`^[\\t\\n\\f\\r ]*${VB_NUM}${VB_SEP}${VB_NUM}${VB_SEP}${VB_NUM}${VB_SEP}${VB_NUM}[\\t\\n\\f\\r ]*$`);
export function symbolBox(text) {
  const m = typeof text === 'string' ? VIEW_BOX.exec(text) : null;
  const box = m && m.slice(1).map(s => +s || 0);
  return box && box.every(n => Number.isFinite(Math.fround(n))) && Math.fround(box[2]) > 0 && Math.fround(box[3]) > 0
    ? box : [0, 0, 24, 24];
}

// A path-only template uses one em along the longer side of its viewBox.
export function symbolSize(text, point, source) {
  if (!source?.startsWith('symbol:icon||')) return [point, point];
  const [, , w, h] = symbolBox(text);
  return [point * (w / Math.max(w, h)), point * (h / Math.max(w, h))];
}

// Spelled as element_symbol.rs writes a served symbol's source, so the pass finds a served source of its size already
// there. Each side is rounded to the thousandth of a pixel: a relative font size is a 32-bit product in a document and
// a decimal in a computed style, and the two differ in their last digits.
export function symbolPlaceholder(width, height) {
  width = Math.round(width * 1000) / 1000; height = Math.round(height * 1000) / 1000;
  const ratio = width === height ? '' : ` viewBox='0 0 ${width} ${height}'`;
  return `data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='${width}' height='${height}'${ratio}/%3E`;
}

// A served symbol's mask is this text (dom.js; element_symbol.rs `document_symbol` spells the SVG and its escape to the
// byte), so the pass that draws an adopted symbol finds its own mask there wherever the document's tree said what the
// pass computes. A page repeats the mask at each use, and compression shares the repeats: defining each distinct mask
// once on `:root` made the docs site's pages 2% larger gzipped, not smaller. The SVG quotes with `'` and percent-escapes
// only `%` and `#`, which the URL reads, `"` and `\`, which the CSS string reads, `<`, `>` and bytes outside printable
// ASCII: `encodeURIComponent`, which also escapes each space, `=`, `/` and the colon, made the pages 7% larger gzipped.
export function symbolMask(path, filled, nonzero, box, width, height, weight, mirror) {
  const [minX, minY, w, h] = symbolBox(box);
  const stroke = 1.1 + (Math.max(100, Math.min(900, weight)) - 100) / 400;
  const paint = filled
    ? `fill='black' fill-rule='${nonzero ? 'nonzero' : 'evenodd'}'`
    : `fill='none' stroke='black' stroke-width='${stroke}' stroke-linecap='round' stroke-linejoin='round'`;
  const shapes = path.split(';').map((d) => `<path d='${d}' ${paint}/>`).join('');
  const body = mirror ? `<g transform='translate(${2 * minX + w} 0) scale(-1 1)'>${shapes}</g>` : shapes;
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' ${width === height ? `width='${width}' height='${height}' ` : ''}viewBox='${minX} ${minY} ${w} ${h}'>${body}</svg>`;
  return `url("data:image/svg+xml,${svg.replace(/[%#<>"\\]|[^ -~]+/g, encodeURIComponent)}")`;
}

const pendingRefits = new Map();
function refitAfterPlaceholder({ currentTarget: el }) {
  const refit = el.symbolRefit;
  el.symbolRefit = null;
  if (!el.isConnected || el.getAttribute('src') !== el.symbolPlaceholder) return;
  // Icons without fixed CSS dimensions (path-only templates or symbols with authored
  // auto/sizing rules) can shift sibling layout on placeholder load and need a full refit.
  const full = el.getAttribute('data-symbol-source')?.startsWith('symbol:icon||')
    || el.hasAttribute('data-symbol-sized')
    || el.hasAttribute('data-exact-width')
    || el.hasAttribute('data-exact-height')
    || el.style.width === 'auto'
    || el.style.height === 'auto';
  if (!pendingRefits.has(refit)) {
    pendingRefits.set(refit, full ? null : new Set([el]));
    requestAnimationFrame(() => {
      const batch = pendingRefits.get(refit);
      pendingRefits.delete(refit);
      batch ? refit(batch) : refit();
    });
  } else if (full) {
    pendingRefits.set(refit, null);
  } else {
    pendingRefits.get(refit)?.add(el);
  }
}

export function syncSymbolPlaceholder(el, refit) {
  const src = el.symbolPlaceholder;
  // A served symbol holds the source already and may still be loading it.
  if (el.getAttribute('src') !== src) el.src = src;
  else if (el.complete) return;
  if (el.complete && el.currentSrc === el.src) return;
  // An uncached placeholder can change the layout after the commit's fit pass.
  el.symbolRefit = refit;
  el.addEventListener('load', refitAfterPlaceholder, { once: true });
}

function fitsContentBox(cs, width, height) {
  let w = parseFloat(cs.width), h = parseFloat(cs.height);
  if (cs.boxSizing === 'border-box') {
    w -= parseFloat(cs.paddingLeft) + parseFloat(cs.paddingRight) + parseFloat(cs.borderLeftWidth) + parseFloat(cs.borderRightWidth);
    h -= parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth) + parseFloat(cs.borderBottomWidth);
  }
  return width <= w && height <= h;
}

// SVG's default preserveAspectRatio meets the viewBox inside a filled viewport. Only `scale-down` reads the box, which
// brings style up to date after the pass's writes: the caller reads every other value before them.
export function symbolFit(el, width, height, fit) {
  const fits = fit === 'scale-down' && fitsContentBox(getComputedStyle(el), width, height);
  return fit === 'none' || fits ? `${width}px ${height}px`
    : fit === 'fill' ? '100% 100%' : fit === 'scale-down' ? 'contain' : fit;
}

const rasterMaskSize = {
  fill: '100% 100%',
  contain: 'contain',
  cover: 'cover',
  none: 'auto',
  'scale-down': 'var(--exact-tint-fit,contain)',
};

// A tinted raster's mask follows the computed fit and position, using the decoded size for scale-down: its computed
// `object-fit`, and each declaration its own style needs for that, none where its style or the page's rule
// (index.html) already gives the value. Reads only, so a pass over many pictures reads them all before it writes.
export function tintFits(el) {
  if (!globalThis.CSS?.supports || !el.hasAttribute('data-exact-tinted')) return [null, []];
  const cs = getComputedStyle(el), fit = cs.objectFit, writes = [];
  if (!rasterMaskSize[fit]) return [fit, writes]; // out of the document, it computes nothing
  const want = (name, value, computed, resolved = value) => { const own = el.style.getPropertyValue(name); if (own ? own !== value : computed !== resolved) writes.push([name, value]); };
  // Validate after var() substitution: an invalid mask-position would reset to top left.
  const position = cs.getPropertyValue('--exact-object-position').trim();
  want('mask-size', rasterMaskSize[fit], cs.maskSize, fit === 'scale-down' ? cs.getPropertyValue('--exact-tint-fit').trim() || 'contain' : undefined);
  want('mask-position', CSS.supports('object-position', position) ? position : '50% 50%', cs.maskPosition);
  if (fit !== 'scale-down') return [fit, writes];
  if (!el.complete) { el.addEventListener('load', tintOnLoad, { once: true }); return [fit, writes]; }
  want('--exact-tint-fit', fitsContentBox(cs, el.naturalWidth, el.naturalHeight) ? 'auto' : 'contain');
  return [fit, writes];
}
const tintOnLoad = ({ currentTarget: el }) => tintFit(el);
export function tintFit(el) {
  for (const [name, value] of tintFits(el)[1]) el.style.setProperty(name, value);
}

// A pass over tinted rasters: each one's fit and mask, all read before any is written. `scaleDown` keeps the ones whose
// fit follows their box, for the caller to pass again when a box may have changed.
export function tintPass(rasters, scaleDown) {
  const tints = rasters.map(el => {
    const [fit, writes] = tintFits(el);
    // A class's mask is the build's URL for the file, which is not the picture's where the page's release moves its
    // `src` (elements.js `releaseAsset`).
    if (!el.style.getPropertyValue('mask-image') && getComputedStyle(el).maskImage !== `url("${el.src}")`) writes.push(['mask-image', `url(${JSON.stringify(el.getAttribute('src'))})`]);
    return [el, fit, writes];
  });
  for (const [el, fit, writes] of tints) {
    for (const [name, value] of writes) el.style.setProperty(name, value);
    if (fit === 'scale-down') scaleDown.add(el); else scaleDown.delete(el);
  }
}

// An image's natural size as its `load` hands it, the `ImageLoadEvent` (LLP 1011 §2): HTML's `naturalWidth` and
// `naturalHeight`, or, where the browser gives 0 on an axis (an SVG whose own size is 0 there), the size layout gave
// its content box, which `width` and `height` read.
export function naturalSize(img) {
  return img.naturalWidth && img.naturalHeight ? [img.naturalWidth, img.naturalHeight] : [img.width, img.height];
}

// Whether an image already complete when its listeners attached had failed. A broken image and a loaded picture whose
// own width is 0 (an SVG) both have a `naturalWidth` of 0; HTML's `decode()` resolves for the picture and rejects for
// the broken one.
export function completeFailed(img) {
  return img.naturalWidth ? Promise.resolve(false) : img.decode().then(() => false, () => true);
}
