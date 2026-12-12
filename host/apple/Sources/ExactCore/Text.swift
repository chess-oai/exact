// Core Text measurement, shaping and paragraph geometry shared by headless
// and presented sessions (LLP 1126 D8, LLP 1008 §3). ExactKit paints these same
// CTLines; it supplies paint attributes, controls and Markdown through
// TextPresentation. The ink index and ellipsized lines remain here because
// they are geometry over shaped text, with no drawing or platform view API.
// One Core Text engine measures and paints: TextKit wrapped about 5× slower,
// and measuring and painting with different engines costs correctness (exact1 LLP 0418/0430).
// Each session owns its font catalog and caches (LLP 1031 D12); a declared
// face's file and its process-wide registration are FontFiles.swift's.
#if canImport(UIKit)
import UIKit
package typealias PlatformFont = UIFont
package typealias PlatformColor = UIColor
#else
import AppKit
package typealias PlatformFont = NSFont
package typealias PlatformColor = NSColor
#endif
import CExact
import CoreText

package struct Run: Hashable {
    package var text: String
    package var size: CGFloat
    package var weight: Int
    package var family: Int
    package var italic: Bool
    package var lineHeight: CGFloat?
    package var letterSpacing: CGFloat
    /// CSS `font-variant-numeric` bits: 1 is `tabular-nums`, the face's own
    /// `tnum` feature. It changes advances: a metric (LLP 1053 G4).
    package var numeric: Int = 0
    /// CSS `font-variant-ligatures` as the kernel's `FontVariantLigatures`
    /// bits: the face's ligature features on or off. A metric.
    package var ligatures: Int = 0
    /// CSS `font-stretch`, percent of normal width: a metric (LLP 1019 D8).
    package var stretch: CGFloat = 100
    /// CSS `font-variation-settings`: a metric (LLP 1019 D9).
    package var variations: [FontAxis] = []
    /// CSS `font-feature-settings`: a metric, applied after `numeric` and
    /// `ligatures` and winning for the same feature.
    package var features: [FontFeature] = []
    /// Opacity groups from the outermost inline box inward; each alpha is relative to its parent.
    package var opacity: [InlineOpacity] = []
    /// An inherited background can belong to an ancestor's group.
    package var backgroundOpacity: [InlineOpacity] = []
    package var color: [Double]? = nil
    package var decoration: String = ""
    /// Own and propagated decoration style, colour, thickness and underline offset (TextDecoration.swift). Paint.
    package var decorationSpec = RunDecoration()
    package var href: String = ""
    /// The inline box's `background-color`: paint, never metrics.
    package var background: [Double]? = nil
    /// The inline box that `background` is (its node's id, 0 for none) and
    /// that box's `border-radius` (top-left, top-right, bottom-right,
    /// bottom-left; empty for square): paint, never metrics. A box's runs
    /// share one background, rounded only at the box's own ends.
    package var backgroundBox: UInt32 = 0
    package var backgroundRadii: [InlineRadius] = []
    /// How far that box's padding box stands out from its first and last characters: its background covers it. Paint.
    package var backgroundBefore: CGFloat = 0, backgroundAfter: CGFloat = 0
    /// How far it stands above and below the run's content area, which the line makes no room for (CSS 2 §10.6.1). Paint.
    package var backgroundAbove: CGFloat = 0, backgroundBelow: CGFloat = 0
    /// That box's border, which paints over its background. Paint.
    package var border: InlineBorder?
    /// The boxes around that one with backgrounds or borders of their own, nearest first. Paint.
    package var outerBackgrounds: [OuterBackground] = []
    /// CSS visibility hides ink without changing shaping or descendant visibility.
    package var hidden = false
    /// Its colour is one its author fixed: a literal or a `light-dark()`
    /// pair, not a role and not unsaid (`BatchValue.fixesInk`). Selected on
    /// the Mac in the light appearance, such text keeps its ink, as an
    /// `NSTextView` leaves it (LLP 1115.000 D7.9). Paint, never metrics.
    package var fixedInk = false
    /// Its own `text-shadow` (offset x, y, blur, r g b a) when the
    /// paragraph cannot share it (`Spec.gatherShadows`), and its
    /// `-webkit-text-stroke` (width, r g b a): paint (LLP 1077 D3, D7).
    package var shadow: [Double]? = nil
    package var stroke: [Double]? = nil
    /// A Markdown list item's head indent, wrapped-line continuation indent,
    /// and hung marker (LLP 1045 D4, D5, `LineInsets`): where its lines start.
    package var indent: CGFloat = 0, continuationIndent: CGFloat = 0
    package var hang = false
    /// CoreText baseline shift (`.baselineOffset`): a metric (raised footnote mark).
    package var baselineOffset: CGFloat = 0
    /// Paragraph clears the document strut's authored `line-height` (a Markdown editor heading).
    package var ignoresStrut = false
    /// An image in the paragraph's text (LLP 1011.002): the box this run's
    /// U+FFFC reserves. A metric.
    package var box: InlineBox?
    /// The reader atom's icon; its box reserves horizontal room only.
    package var atomIcon: AtomIconRun?
    /// Its inline boxes' room before its first glyph and after its last, in the paragraph's direction
    /// (`TextRun::edges`): a metric, kerned in (`TextEngine.kernInlineEdges`).
    package var inlineStart: CGFloat = 0, inlineEnd: CGFloat = 0
    /// Cloned break insets (metric) and per-fragment clone paint flags/reaches (`LLP 1093 §5`).
    package var cloneEdges = InlineCloneEdges(), boxDecorationBreakClone = false, cloneReaches: [InlineCloneReach] = []

    package static func == (lhs: Run, rhs: Run) -> Bool {
        guard lhs.size == rhs.size, lhs.weight == rhs.weight, lhs.family == rhs.family,
              lhs.italic == rhs.italic, lhs.lineHeight == rhs.lineHeight,
              lhs.letterSpacing == rhs.letterSpacing, lhs.numeric == rhs.numeric, lhs.ligatures == rhs.ligatures, lhs.stretch == rhs.stretch,
              lhs.variations == rhs.variations, lhs.features == rhs.features, lhs.color == rhs.color,
              lhs.opacity == rhs.opacity, lhs.backgroundOpacity == rhs.backgroundOpacity,
              lhs.decoration == rhs.decoration, lhs.decorationSpec == rhs.decorationSpec, lhs.href == rhs.href,
              lhs.hidden == rhs.hidden, lhs.fixedInk == rhs.fixedInk, lhs.background == rhs.background, lhs.backgroundBox == rhs.backgroundBox,
              lhs.backgroundRadii == rhs.backgroundRadii, lhs.shadow == rhs.shadow, lhs.stroke == rhs.stroke,
              lhs.backgroundBefore == rhs.backgroundBefore, lhs.backgroundAfter == rhs.backgroundAfter,
              lhs.backgroundAbove == rhs.backgroundAbove, lhs.backgroundBelow == rhs.backgroundBelow, lhs.border == rhs.border, lhs.outerBackgrounds == rhs.outerBackgrounds,
              lhs.indent == rhs.indent, lhs.continuationIndent == rhs.continuationIndent, lhs.hang == rhs.hang, lhs.baselineOffset == rhs.baselineOffset, lhs.ignoresStrut == rhs.ignoresStrut, lhs.box == rhs.box, lhs.atomIcon == rhs.atomIcon,
              lhs.inlineStart == rhs.inlineStart, lhs.inlineEnd == rhs.inlineEnd, lhs.cloneEdges == rhs.cloneEdges,
              lhs.boxDecorationBreakClone == rhs.boxDecorationBreakClone, lhs.cloneReaches == rhs.cloneReaches else { return false }
        // CoreText's ranges address the original UTF16 source. Swift String's
        // canonical equality would alias NFC/NFD paragraphs with different
        // source lengths, so both equality and hashing use the exact UTF8.
        var a = lhs.text, b = rhs.text
        return a.withUTF8 { left in b.withUTF8 { right in left.elementsEqual(right) } }
    }

    package func hash(into hasher: inout Hasher) {
        // Native Strings expose their existing storage; no byte-array key or
        // full-text copy is created for each lookup. Foreign Strings may need
        // UTF8 materialization, but use the identical byte/hash contract.
        var value = text
        value.withUTF8 { hasher.combine(bytes: UnsafeRawBufferPointer($0)) }
        hasher.combine(size)
        hasher.combine(weight)
        hasher.combine(family)
        hasher.combine(italic)
        hasher.combine(lineHeight)
        hasher.combine(letterSpacing)
        hasher.combine(numeric)
        hasher.combine(ligatures)
        hasher.combine(stretch)
        hasher.combine(variations)
        hasher.combine(features)
        hasher.combine(color)
        hasher.combine(opacity)
        hasher.combine(backgroundOpacity)
        hasher.combine(decoration)
        hasher.combine(decorationSpec)
        hasher.combine(href)
        hasher.combine(background)
        hasher.combine(backgroundBox)
        hasher.combine(backgroundRadii)
        hasher.combine(backgroundBefore)
        hasher.combine(backgroundAfter)
        hasher.combine(backgroundAbove)
        hasher.combine(backgroundBelow)
        hasher.combine(border)
        hasher.combine(outerBackgrounds)
        hasher.combine(hidden)
        hasher.combine(fixedInk)
        hasher.combine(shadow)
        hasher.combine(stroke)
        hasher.combine(indent)
        hasher.combine(continuationIndent)
        hasher.combine(hang)
        hasher.combine(baselineOffset)
        hasher.combine(ignoresStrut)
        hasher.combine(box)
        hasher.combine(atomIcon)
        hasher.combine(inlineStart); hasher.combine(inlineEnd)
        hasher.combine(cloneEdges); hasher.combine(boxDecorationBreakClone); hasher.combine(cloneReaches)
    }
    package init(text: String, size: CGFloat, weight: Int, family: Int, italic: Bool, lineHeight: CGFloat?, letterSpacing: CGFloat, numeric: Int = 0, ligatures: Int = 0, stretch: CGFloat = 100, variations: [FontAxis] = [], features: [FontFeature] = [], color: [Double]? = nil, decoration: String = "", href: String = "", background: [Double]? = nil, hidden: Bool = false, fixedInk: Bool = false, shadow: [Double]? = nil, stroke: [Double]? = nil, indent: CGFloat = 0, hang: Bool = false) {
        self.text = text
        self.size = size
        self.weight = weight
        self.family = family
        self.italic = italic
        self.lineHeight = lineHeight
        self.letterSpacing = letterSpacing
        self.numeric = numeric
        self.ligatures = ligatures
        self.stretch = stretch
        self.variations = variations
        self.features = features
        self.color = color
        self.decoration = decoration
        self.href = href
        self.background = background
        self.hidden = hidden
        self.fixedInk = fixedInk
        self.shadow = shadow
        self.stroke = stroke
        self.indent = indent
        self.hang = hang
    }
}

/// A paragraph's specification: runs plus paragraph style.
package struct Spec: Hashable {
    package var runs: [Run]
    package var align: Int // 0 left, 1 center, 2 right, 3 justify
    package var lineClamp: Int
    package var color: [Double] // r g b a, 0–255
    package var overflowWrap: Int = 0 // CSS: normal, break-word, anywhere
    package var direction: Int = 0 // CSS: ltr, rtl
    /// Natural text (LLP 1060.000 D3): each paragraph's base is its first
    /// strong character's (`TextEngine.naturalBases`), `direction` where it
    /// has none; `direction` alone resolves alignment.
    package var natural = false
    package var whiteSpace: Int = 0 // CSS: normal, pre-wrap, nowrap, pre-line, pre (runs already collapsed unless pre-wrap or pre)
    /// `white-space-collapse: preserve` (pre-wrap, pre): spaces, tabs and breaks are text.
    package var preserves: Bool { whiteSpace == 1 || whiteSpace == 4 }
    /// `text-wrap-mode: wrap`: soft wrap opportunities may end a line (not nowrap, not pre).
    package var wraps: Bool { whiteSpace != 2 && whiteSpace != 4 }
    package var strut: Run? = nil // paragraph minimum line box, including smaller inline runs
    /// CSS `text-overflow: ellipsis` in a clipping box: paint ends an
    /// over-wide line in "…"; never metrics (LLP 1053 G5).
    package var ellipsis = false
    /// Collapsed → source offsets for the runs above (LLP 1053 G5).
    package var source = SourceMap()
    /// CSS `text-indent` in points, the paragraph's first line only.
    package var textIndent: CGFloat = 0
    /// CSS `hyphens`: 0 manual (the initial value), 1 none (soft hyphens
    /// already arrive as U+034F), 2 auto.
    package var hyphens = 0
    /// Synthetic emergency opportunities affect line choice even when shaped text matches authored soft hyphens.
    package var emergencyBreaks: [Int] = []
    /// The document language whose hyphenation points `auto` takes; empty
    /// for `none` and `manual`, which need none.
    package var language = ""
    /// CSS `text-shadow` (LLP 1077 D3) shared by every run: offset x, y and
    /// blur in points, then the colour's r g b a (0–255), resolved for the
    /// appearance. Nil when it must stay with the runs (`gatherShadows`).
    package var shadow: [Double]? = nil
    /// CSS `text-box-trim` (0 none, 1 trim-start, 2 trim-end, 3 trim-both)
    /// and `text-box-edge`'s over (0 text, 1 cap, 2 ex) and under (0 text,
    /// 1 alphabetic) edges: the paragraph is cut to its fonts' own metrics,
    /// for measuring and painting alike.
    package var textBoxTrim = 0
    package var textBoxOver = 0
    package var textBoxUnder = 0
    /// CSS `text-wrap-style: balance` (TextBreaks.swift, `balance`).
    package var balance = false
    /// Lines break and take their heights as a Markdown text area's TextKit 2
    /// lays them out (`TextEngine.textKitLineBreaks`), not as CSS's.
    package var textKitLines = false
    /// `-webkit-font-smoothing: antialiased` (LLP 1019 D12): the glyphs
    /// paint with Core Graphics font smoothing off. Paint only.
    package var antialiased = false
    package init(runs: [Run], align: Int, lineClamp: Int, color: [Double], overflowWrap: Int = 0, direction: Int = 0, whiteSpace: Int = 0, strut: Run? = nil, ellipsis: Bool = false, source: SourceMap = SourceMap(), textIndent: CGFloat = 0, hyphens: Int = 0, language: String = "", shadow: [Double]? = nil, textBoxTrim: Int = 0, textBoxOver: Int = 0, textBoxUnder: Int = 0, balance: Bool = false) {
        self.runs = runs
        self.align = align
        self.lineClamp = lineClamp
        self.color = color
        self.overflowWrap = overflowWrap
        self.direction = direction
        self.whiteSpace = whiteSpace
        self.strut = strut
        self.ellipsis = ellipsis
        self.source = source
        self.textIndent = textIndent
        self.hyphens = hyphens
        self.language = language
        self.shadow = shadow
        self.textBoxTrim = textBoxTrim
        self.textBoxOver = textBoxOver
        self.textBoxUnder = textBoxUnder
        self.balance = balance
    }
}

/// Where collapsed white space went, from `exact_text_collapse`: offsets
/// into the shaped (collapsed) text map to the node's source text. Carried
/// beside a Spec but never part of its identity: equal shaped text is equal.
package struct SourceMap: Hashable {
    package var edits: [ExactCollapseEdit] = []
    /// Where `hyphens: auto` put a soft hyphen, as shaped UTF-16 offsets
    /// (`Spec.hyphenateAuto`): text the source does not have.
    package var inserted: [Int] = []
    package static func == (_: SourceMap, _: SourceMap) -> Bool { true }
    package func hash(into hasher: inout Hasher) {}
    /// A shaped UTF-16 offset's source offset.
    package func source(_ shaped: Int) -> Int {
        var lo = 0, hi = inserted.count
        while lo < hi { let mid = (lo + hi) / 2; if inserted[mid] < shaped { lo = mid + 1 } else { hi = mid } }
        return beforeInsertion(shaped - lo)
    }
    /// A source UTF-16 offset's shaped offset; removed text maps to where it
    /// was, and an offset after an inserted soft hyphen stays after it.
    package func collapsed(_ source: Int) -> Int {
        var at = collapsedBeforeInsertion(source)
        for p in inserted where p <= at { at += 1 }
        return at
    }
    /// A collapsed UTF-16 offset's source offset.
    private func beforeInsertion(_ collapsed: Int) -> Int {
        var lo = 0, hi = edits.count
        while lo < hi { let mid = (lo + hi) / 2; if Int(edits[mid].utf16) <= collapsed { lo = mid + 1 } else { hi = mid } }
        return collapsed + (lo == 0 ? 0 : Int(edits[lo - 1].removed))
    }
    /// A source UTF-16 offset's collapsed offset; removed text maps to where it was.
    private func collapsedBeforeInsertion(_ source: Int) -> Int {
        var lo = 0, hi = edits.count
        while lo < hi { let mid = (lo + hi) / 2; if Int(edits[mid].utf16 + edits[mid].removed) <= source { lo = mid + 1 } else { hi = mid } }
        let at = source - (lo == 0 ? 0 : Int(edits[lo - 1].removed))
        return lo < edits.count && at >= Int(edits[lo].utf16) ? Int(edits[lo].utf16) : at
    }

    /// CSS white space collapsing of `runs` (normal, nowrap, pre-line), as the
    /// measurer collapses them in Rust before its callback: the same function.
    package static func collapse(_ runs: inout [Run], whiteSpace: Int) -> SourceMap {
        var joined = Data(); var lens: [Int] = []
        for r in runs { let bytes = Data(r.text.utf8); joined.append(bytes); lens.append(bytes.count) }
        return joined.withUnsafeBytes { raw -> SourceMap in
            let utf8 = raw.bindMemory(to: UInt8.self).baseAddress
            let mode = UInt8(whiteSpace)
            let count = exact_text_collapse(utf8, joined.count, lens, lens.count, mode, nil, nil, nil, 0)
            guard count > 0 else { return SourceMap() }
            var out = [UInt8](repeating: 0, count: joined.count)
            var outLens = [Int](repeating: 0, count: lens.count)
            var edits = [ExactCollapseEdit](repeating: ExactCollapseEdit(), count: count - 1)
            _ = exact_text_collapse(utf8, joined.count, lens, lens.count, mode, &out, &outLens, &edits, edits.count)
            var at = 0
            for i in runs.indices {
                runs[i].text = String(decoding: out[at..<at + outLens[i]], as: UTF8.self)
                at += outLens[i]
            }
            return SourceMap(edits: edits)
        }
    }
    package init(edits: [ExactCollapseEdit] = [], inserted: [Int] = []) {
        self.edits = edits; self.inserted = inserted
    }
}

/// Where a measured paragraph's lines break, as plain values: what
/// measurement publishes and painting shapes its own lines from (LLP 1072
/// §8.1). `clamped`: a `line-clamp`'s last line, made again ending in "…"
/// (`TextEngine.clampedLine`).
package struct LineGeometry {
    package let ranges: [CFRange]
    package let baselines: [CGFloat]
    package var clamped: CFRange? = nil
    package init(ranges: [CFRange], baselines: [CGFloat], clamped: CFRange? = nil) {
        self.ranges = ranges; self.baselines = baselines; self.clamped = clamped
    }
    /// A clamped last line's own range is the ellipsized line's; the
    /// geometry keeps the range it broke at.
    package init(_ p: Paragraph) {
        var ranges = p.lines.map { CTLineGetStringRange($0) }
        if let clamped = p.clampedRange, !ranges.isEmpty { ranges[ranges.count - 1] = clamped }
        self.init(ranges: ranges, baselines: p.baselines, clamped: p.clampedRange)
    }
}

/// A wrapped paragraph at one width: what is measured is what is painted.
package final class Paragraph {
    package let lines: [CTLine]
    /// Baseline of each line, measured from the top.
    package let baselines: [CGFloat]
    /// Flow origins already include interval alignment; empty for ordinary text.
    package let origins: [CGFloat]
    /// Where each line starts: `text-indent`, a list item's head indent.
    package var insets = LineInsets()
    /// Logical source ownership, including trimmed whitespace, one per fragment.
    package let fragments: [ExactFlowFragment]
    package var flowIncomplete = false
    /// A `line-clamp` paragraph whose last line ends in "…": that line's
    /// range as it broke, before the ellipsis (`TextEngine.clampedLine`).
    package var clampedRange: CFRange?
    /// The device pixels a point its line boxes were rounded to
    /// (`TextEngine.lineScale`), which its baselines paint on.
    package var lineScale: CGFloat = 1
    package let flowLineHeight: CGFloat
    package let width: CGFloat
    package let height: CGFloat
    package let lineBottoms: [CGFloat]
    package let shape: TextShape?
    package let residencyKey: TextParagraphKey?
    package let coreTextEstimateBytes: Int
    package var ownedPayloadBytes: Int {
        lines.count * MemoryLayout<CTLine>.stride
            + (baselines.count + lineBottoms.count + origins.count) * MemoryLayout<CGFloat>.stride
            + fragments.count * MemoryLayout<ExactFlowFragment>.stride
            + (cachedInk?.storageBytes ?? 0)
    }
    /// Admission reserves the known lazy array shape, without constructing ink.
    /// Diagnostics still report only the payload actually allocated above.
    package var admissionPayloadBytes: Int {
        ownedPayloadBytes - (cachedInk?.storageBytes ?? 0)
            + ParagraphInkIndex.storageBytes(lineCount: lines.count)
    }
    private(set) package var cachedInk: ParagraphInkIndex?
    /// The C seam uses -1 when no line supplies a baseline.
    package var firstBaseline: CGFloat { baselines.first ?? -1 }
    private var truncated: (width: CGFloat, lines: [Int: CTLine])?

    /// CSS `text-overflow: ellipsis`: a line wider than the box ends in "…",
    /// as painted; the measured line (and every metric) is unchanged.
    package func ellipsized(_ index: Int, spec: Spec, width: CGFloat) -> CTLine {
        let line = lines[index]
        guard CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - CTLineGetTrailingWhitespaceWidth(line) > width + 0.5,
              let source = shape?.attributed else { return line }
        if truncated?.width != width { truncated = (width, [:]) }
        if let kept = truncated?.lines[index] { return kept }
        let range = CTLineGetStringRange(line)
        let made = TextEngine.ellipsis(line, range: NSRange(location: range.location, length: range.length),
                                       width: Double(width), source: source) ?? line
        truncated?.lines[index] = made
        return made
    }
    package init(lines: [CTLine], baselines: [CGFloat], width: CGFloat, height: CGFloat, lineBottoms: [CGFloat] = [],
         shape: TextShape? = nil, offeredWidth: CGFloat? = nil, glyphCount: Int = 0,
         origins: [CGFloat] = [], fragments: [ExactFlowFragment] = [], flowLineHeight: CGFloat = 0) {
        self.origins = origins; self.fragments = fragments; self.flowLineHeight = flowLineHeight
        self.shape = shape
        residencyKey = shape.flatMap { shape in offeredWidth.map { TextParagraphKey(shape: shape.key, width: $0) } }
        coreTextEstimateBytes = glyphCount * 64 + lines.count * 256
        self.lineBottoms = lineBottoms
        self.lines = lines
        self.baselines = baselines
        self.width = width
        self.height = height
    }

    /// Built only when a dirty viewport is first painted, then shared by every
    /// subsequent clip of this immutable paragraph. Measurement stays ink-free.
    package func inkBounds() -> ParagraphInkIndex {
        if let cachedInk { return cachedInk }
        let index = ParagraphInkIndex(lines: lines, baselines: baselines)
        cachedInk = index
        return index
    }
}

/// A segment tree in logical paint order. Each node encloses the ink of its
/// descendant lines; pruning is safe even when baselines go backwards or many
/// zero-height lines overlap. Horizontal culling would also need alignment and
/// overhang, so this index deliberately considers only the dirty vertical band.
package final class ParagraphInkIndex {
    private struct Span {
        var top: CGFloat = .infinity
        var bottom: CGFloat = -.infinity
    }
    private let spans: [Span]
    private let leaves: Int
    private let count: Int
    /// Array payload only: excludes the object/array headers and allocator slack.
    package var storageBytes: Int { spans.count * MemoryLayout<Span>.stride }

    private static func leafCount(_ count: Int) -> Int {
        var size = 1
        while size < count { size *= 2 }
        return size
    }
    package static func storageBytes(lineCount: Int) -> Int {
        leafCount(lineCount) * 2 * MemoryLayout<Span>.stride
    }
    package init(lines: [CTLine], baselines: [CGFloat]) {
        count = lines.count
        let size = Self.leafCount(count)
        leaves = size
        var spans = [Span](repeating: Span(), count: size * 2)
        for (i, line) in lines.enumerated() {
            let ink = CTLineGetBoundsWithOptions(line, .useGlyphPathBounds)
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            _ = CTLineGetTypographicBounds(line, &ascent, &descent, &leading)
            // Glyph paths include overhang; typographic extents also include
            // whitespace and decoration space. Retain the existing 2pt raster
            // allowance and use the same rounded baseline as CTLineDraw.
            let above = max(ascent + max(leading, 0), ink.isNull ? 0 : ink.maxY)
            let below = max(descent + max(leading, 0), ink.isNull ? 0 : -ink.minY)
            let top = baselines[i].rounded() - above - 2
            let bottom = baselines[i].rounded() + below + 2
            spans[size + i] = top.isFinite && bottom.isFinite
                ? Span(top: top, bottom: bottom) : Span(top: -.infinity, bottom: .infinity)
        }
        if size > 1 {
            for i in stride(from: size - 1, through: 1, by: -1) {
                spans[i] = Span(top: min(spans[i * 2].top, spans[i * 2 + 1].top),
                                bottom: max(spans[i * 2].bottom, spans[i * 2 + 1].bottom))
            }
        }
        self.spans = spans
    }

    package func forEachLine(from top: CGFloat, through bottom: CGFloat, _ body: (Int) -> Void) {
        func visit(_ node: Int) {
            let span = spans[node]
            guard span.top <= bottom && span.bottom >= top else { return }
            if node >= leaves {
                let line = node - leaves
                if line < count { body(line) }
            } else {
                visit(node * 2)
                visit(node * 2 + 1)
            }
        }
        visit(1)
    }
}

/// A session's text: two engines of one kind, never shared (LLP 1072 §8.1).
/// This one paints, on main; its `measurer` answers the kernel's
/// measurements on the owner thread. Each keeps its own fonts, shaped text
/// and caches; what painting reuses from measuring crosses as plain values
/// (`TextAnswers`): metrics, line breaks and optional glyph copies with immutable fonts.
package final class TextEngine {
    package let presentation: TextPresentation?
    /// The engine the kernel measures with, on the owner thread; nil in the
    /// measurer itself.
    private(set) package var measurer: TextEngine?
    /// The painting engine a measurer belongs to.
    private(set) package weak var painter: TextEngine?
    /// Where the measurer publishes what it measured: it answers from there
    /// before typesetting, and the painter takes its line breaks there.
    private(set) package var answers: TextAnswers?
    /// This engine's key for a lookup there (`TextAnswerKey`), reused.
    var answerKey: [UInt8] = []
    /// Whether this engine is a measurer whose answers are published: its
    /// residency then keeps shaped text only, the table the answers.
    private var publishes: Bool { painter != nil && (answers?.limit ?? 0) > 0 }
    private(set) package var fonts: [FontKey: PlatformFont] = [:]
    private var residency: TextResidency
    package var residencyStats: TextResidencyStats { residency.stats }
    /// The NodeView's existing cachedTextLayout is the accepted lease. The
    /// cache keeps only a weak lookup once that view owns the paragraph.
    package func accepted(_ paragraph: Paragraph) { residency.accepted(paragraph) }
    /// Under memory pressure, drop cached fonts and shaped text no view holds.
    /// Live paragraphs retain the fonts they use.
    package func dropCold() {
        clearFonts()
        residency.dropCold()
        answers?.discardGlyphs()
    }
    /// At rest (`ExactSession.rest`): shaped text no view holds goes.
    package func dropColdShaped() { residency.dropColdShaped(); answers?.discardGlyphs() }
    /// A screen shows about `visibleParagraphs` paragraphs: cold shaped
    /// text is held to two screens of them (`TextResidency.fitShaped`).
    package func fitShaped(visibleParagraphs: Int) { residency.fitShaped(visibleParagraphs: visibleParagraphs) }
    package var catalog: [Int: [RegisteredFace]] = [:]
    /// Declared family names to their plan stacks, for Canvas 2D's `font`
    /// (LLP 1056 D8).
    private var familyStacks: [String: Int] = [:]
    /// Canvas 2D's fonts and lines over this engine (LLP 1056 D8), which the
    /// Surfaces module makes at first use (LLP 1047.001 D4).
    package var canvasTextCache: AnyObject?

    /// A declared family's stack, by name.
    package func stack(named name: String) -> Int? { familyStacks[name] }
    /// Where a declared face's relative source resolves: the app's resolver
    /// (LLP 1031 D1 — the committed complete generation, else the root).
    package let assetResolver: AssetResolver?
    package let resolve: (String) -> URL?
    package let read: (String) -> Data?
    /// A face's file in the signed app bundle, when the generation is the
    /// embedded one (LLP 1019 D5: the descriptor from the sandboxed URL).
    /// CoreText maps it, so its pages stay clean; a delivered generation has
    /// none and binds the verified bytes instead.
    package let bundled: (String) -> URL?
    private var pendingFonts: [URL] = []
    #if DEBUG
    package var pendingFontURLs: [URL] { pendingFonts }
    #endif
    /// Native callback entries, native cache hits, and native cache/layout time
    /// since session start. Rust identified-metric hits bypass this callback;
    /// the timer below excludes C-run decoding and Swift String construction.
    package var measureCount = 0
    package var measureHits = 0
    package var measureSeconds = 0.0

    package init(assets resolve: @escaping (String) -> URL?, read: ((String) -> Data?)? = nil,
         bundled: @escaping (String) -> URL? = { _ in nil },
         coldTextTargetBytes: Int = TextResidency.defaultSoftTargetBytes, presentation: TextPresentation? = nil, assetResolver: AssetResolver? = nil) {
        self.assetResolver = assetResolver
        self.presentation = presentation
        residency = TextResidency(softTargetBytes: coldTextTargetBytes)
        self.resolve = resolve
        self.bundled = bundled
        self.read = read ?? { name in resolve(name).flatMap { try? Data(contentsOf: $0) } }
    }

    package func connect(measurer: TextEngine, answerBytes: Int) {
        let answers = TextAnswers(limit: answerBytes)
        self.measurer = measurer; self.answers = answers
        measurer.painter = self; measurer.answers = answers
        measurer.residency.keepsAnswers = !measurer.publishes
    }
    /// The context the kernel's measure and font hooks get: the measurer's.
    package var measuring: TextEngine { measurer ?? self }

    package func commitFonts() {
        for url in pendingFonts { _ = FontRegistry.register(url) }
        pendingFonts = []
        if let m = measurer { Owner.shared.sync { m.commitFonts() } }
    }

    /// This engine as the context the C callbacks hand back.
    package var opaque: UnsafeMutableRawPointer { Unmanaged.passUnretained(self).toOpaque() }

    /// The live plan's exact text state while a reload candidate boots.
    /// Dictionary copies retain the already-shaped paragraphs and fonts;
    /// candidate `removeAll` calls detach through copy-on-write.
    package final class Checkpoint {
        private let pendingFonts: [URL]
        private let fonts: [FontKey: PlatformFont]
        private let residency: TextResidency
        private let catalog: [Int: [RegisteredFace]]
        private let familyStacks: [String: Int]
        private let lineScale: CGFloat
        private let restorePresentation: (() -> Void)?
        private let measurer: Checkpoint?

        fileprivate init(_ engine: TextEngine) {
            // The measurer's state is the owner's (LLP 1072 §8.1).
            measurer = engine.measurer.map { m in Owner.shared.sync { Checkpoint(m) } }
            restorePresentation = engine.presentation?.checkpoint()
            pendingFonts = engine.pendingFonts
            fonts = engine.fonts
            residency = engine.residency
            catalog = engine.catalog
            familyStacks = engine.familyStacks
            lineScale = engine.lineScale
        }

        fileprivate func restore(into engine: TextEngine) {
            restorePresentation?()
            engine.pendingFonts = pendingFonts
            engine.fonts = fonts
            engine.residency = residency
            engine.residency.refreshAfterRestore()
            // Paragraphs measured at another scale than the window's now are not kept.
            if lineScale != engine.lineScale {
                engine.residency = TextResidency(softTargetBytes: residency.softTargetBytes)
                engine.residency.keepsAnswers = !engine.publishes
            }
            engine.catalog = catalog
            engine.familyStacks = familyStacks
            engine.canvasTextCache = nil
            engine.dropMeasuredBreaks()
            if let measurer, let m = engine.measurer { Owner.shared.sync { measurer.restore(into: m) } }
        }
    }

    package func checkpoint() -> Checkpoint { Checkpoint(self) }
    package func restore(_ checkpoint: Checkpoint) { checkpoint.restore(into: self) }

    /// The device pixels a point line boxes round to (`CSSLineBox`): 1
    /// unless the Mac presenter says its window's backing scale.
    private(set) package var lineScale: CGFloat = 1

    /// Round line boxes to `scale` device pixels a point from now on, in
    /// this engine and its measurer. Whether it changed: what was measured at
    /// the old scale is dropped, as a new catalog's is, and the kernel is to
    /// measure every paragraph again (`exact_text_scale_changed`).
    @discardableResult
    package func setLineScale(_ scale: CGFloat) -> Bool {
        let scale = scale.isFinite ? max(1, scale) : 1
        guard scale != lineScale else { return false }
        lineScale = scale
        residency = TextResidency(softTargetBytes: residency.softTargetBytes)
        residency.keepsAnswers = !publishes
        dropMeasuredBreaks()
        if let m = measurer { Owner.shared.sync { m.setLineScale(scale) } }
        return true
    }

    /// Replace this session's plan-scoped catalog before layout. A fresh
    /// residency namespace prevents old accepted font identities from aliasing
    /// the candidate; checkpoints retain and restore their original namespace.
    /// `keepingAnswers`: the painter takes the catalog its measurer already
    /// installed, so the shared table holds only answers made under it.
    package func install(_ fonts: FontCatalog?, keepingAnswers: Bool = false) {
        presentation?.reset()
        clearFonts()
        residency = TextResidency(softTargetBytes: residency.softTargetBytes)
        residency.keepsAnswers = !publishes
        dropMeasuredBreaks(keepingAnswers: keepingAnswers)
        catalog.removeAll(keepingCapacity: true)
        familyStacks.removeAll()
        pendingFonts.removeAll(keepingCapacity: true)
        canvasTextCache = nil
        guard let fonts else { return }
        var staged: [Int: [RegisteredFace]] = [:]
        var failed = Set<Int>()
        var queued = Set<URL>()
        for row in fonts.faces {
            let stack = row.stack
            if let name = row.family, !name.isEmpty, familyStacks[name] == nil { familyStacks[name] = stack }
            let name = row.family ?? ""
            if row.sourceLength == 0 {
                if stack < 8 { continue }
                staged[stack, default: []] += installedMember(name, generic: row.weight == 1)
                continue
            }
            guard let source = row.source else { failed.insert(stack); continue }
            guard URL(string: source)?.scheme == nil, !source.hasPrefix("/"),
                  let made = descriptors(source), let descriptor = made.descriptors.first else {
                failed.insert(stack)
                continue
            }
            if made.fromFile, let url = fontURL(source), !FontRegistry.isRegistered(url), queued.insert(url).inserted {
                pendingFonts.append(url)
            }
            // One declared weight is pinned on the axis now; a range is set
            // per request (`RegisteredFace.drawn`).
            let weights = row.weight...max(row.weight, row.weightMax)
            let stretches = CGFloat(row.stretchMin) / 10...CGFloat(max(row.stretchMin, row.stretchMax)) / 10
            staged[stack, default: []].append(RegisteredFace(
                family: name, generic: nil, weights: weights, stretches: stretches, italic: row.italic,
                descriptor: weights.count == 1 ? Self.declaredFace(descriptor, weight: row.weight) : descriptor))
        }
        for stack in failed {
            staged.removeValue(forKey: stack)
            fputs("[Fonts] font.registration.failed: stack=\(stack)\n", stderr)
        }
        catalog = staged
    }

    /// SVG images have their own stack ids and use only installed fonts.
    package func installPictureFonts(_ stacks: [[(Bool, String)]]) {
        install(nil)
        for (index, members) in stacks.enumerated() {
            catalog[index + 8] = members.flatMap { installedMember($0.1, generic: !$0.0) }
        }
    }

    private func fontURL(_ source: String) -> URL? {
        guard URL(string: source)?.scheme == nil, !source.hasPrefix("/") else { return nil }
        return resolve(source)
    }

    package func font(_ run: Run) -> PlatformFont {
        font(size: run.size, weight: run.weight, family: run.family, italic: run.italic, numeric: run.numeric,
             ligatures: run.ligatures, stretch: run.stretch, variations: run.variations, features: run.features)
    }

    /// CSS `tabular-nums` is the chosen face's own OpenType `tnum` feature,
    /// never a substitute monospaced face; a face without it is unchanged.
    /// `ligatures` (CSS `font-variant-ligatures`) sets its ligature features
    /// alike (`ligatureFeatures`), and `settings` (CSS `font-feature-settings`)
    /// any feature by tag, after both and winning for the same tag (CSS Fonts
    /// 4 §7.2).
    package func font(size: CGFloat, weight: Int, family: Int, italic: Bool, numeric: Int, ligatures: Int = 0,
                      stretch: CGFloat = 100, variations: [FontAxis] = [], features settings: [FontFeature] = []) -> PlatformFont {
        let base = font(size: size, weight: weight, family: family, italic: italic, stretch: stretch, variations: variations)
        if (numeric & 1) == 0 && ligatures == 0 && settings.isEmpty { return base }
        var features = (numeric & 1 != 0 ? [("tnum", 1)] : []) + TextEngine.ligatureFeatures(ligatures)
        for f in settings {
            features.removeAll { $0.0 == f.tag }
            features.append((f.tag, Int(f.value)))
        }
        guard !features.isEmpty else { return base }
        let named = features.map { "\($0.0)=\($0.1)" }.joined(separator: ",")
        let extra = variations.isEmpty ? "f:\(named)" : "f:\(FontAxis.key(variations))/\(named)"
        let key = FontKey(family: family, size: size, weight: weight, italic: italic, stretch: stretch, extra: extra)
        if let f = fonts[key] { return f }
        let settings = features.map { [kCTFontOpenTypeFeatureTag: $0.0, kCTFontOpenTypeFeatureValue: $0.1] } as CFArray
        let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontFeatureSettingsAttribute: settings] as CFDictionary)
        let f = CTFontCreateCopyWithAttributes(base as CTFont, size, nil, descriptor) as PlatformFont
        return cacheFont(f, for: key)
    }

    /// `stretch` is CSS `font-stretch`: it chooses among a declared family's
    /// faces and sets a variable face's `wdth`, a platform family's and the
    /// control font's too (San Francisco's widths). `variations` is CSS
    /// `font-variation-settings`, set after both.
    package func font(size: CGFloat, weight: Int, family: Int, italic: Bool, stretch: CGFloat = 100,
                      variations: [FontAxis] = []) -> PlatformFont {
        let control = presentation?.controlFont(self, size: size, weight: weight, family: family, italic: italic)
        if let control, stretch == 100, variations.isEmpty { return control }
        let key = FontKey(family: family, size: size, weight: weight, italic: italic, stretch: stretch,
                          extra: variations.isEmpty ? nil : "v:\(FontAxis.key(variations))")
        if let f = fonts[key] { return f }
        if let control { return cacheFont(TextEngine.cssAxes(control, stretch: stretch, variations: variations, size: size), for: key) }
        if let faces = catalog[family], !faces.isEmpty {
            let face = TextEngine.matched(faces, weight: weight, italic: italic, stretch: stretch)
            func candidate(_ face: RegisteredFace) -> PlatformFont {
                if let generic = face.generic {
                    return font(size: size, weight: weight, family: generic, italic: italic, stretch: stretch, variations: variations)
                }
                return CTFontCreateWithFontDescriptor(face.drawn(weight: weight, stretch: stretch, size: size, variations: variations),
                                                      size, nil) as PlatformFont
            }
            let base = candidate(face)
            // The other families fall back in stack order; a one-family stack
            // is its face alone.
            var seen: Set<String> = [face.family], cascade: [CTFontDescriptor] = []
            for member in faces where seen.insert(member.family).inserted {
                let group = faces.filter { $0.family == member.family }
                cascade.append(CTFontCopyFontDescriptor(candidate(TextEngine.matched(group, weight: weight, italic: italic, stretch: stretch)) as CTFont))
            }
            guard !cascade.isEmpty else { return cacheFont(base, for: key) }
            let descriptor = CTFontDescriptorCreateWithAttributes([kCTFontCascadeListAttribute: cascade] as CFDictionary)
            let f = CTFontCreateCopyWithAttributes(base as CTFont, size, nil, descriptor) as PlatformFont
            return cacheFont(f, for: key)
        }
        // Each hundred's named instance is kept under its own key, so a
        // weight between two (a transition's frame) makes one font.
        var f = weight % 100 == 0 && (100...900).contains(weight)
            ? TextEngine.namedSystemFace(size: size, weight: TextEngine.namedWeight(weight), family: family, italic: italic)
            : TextEngine.cssWeight(weight, size: size) { self.font(size: size, weight: $0, family: family, italic: italic) }
        f = TextEngine.cssAxes(f, stretch: stretch, variations: variations, size: size)
        return cacheFont(f, for: key)
    }

    /// Sizes and axes can change every frame. Bound every insertion, including
    /// the named weights and generic fallbacks a request resolves recursively.
    package func cacheFont(_ font: PlatformFont, for key: FontKey) -> PlatformFont {
        if fonts.count >= 256 { clearFonts() }
        fonts[key] = font
        return font
    }

    package func clearFonts() { fonts.removeAll(keepingCapacity: true) }
    /// The system faces' weights (`systemStops`) this engine's fonts and
    /// measurements were made at.
    var fontStops = TextEngine.systemStops

    /// Invalidate cached fonts, residency, and measured breaks when a system
    /// text preference moved the system faces (LLP 1156.008.001 A1): Bold
    /// Text, on iOS and tvOS. A notice that moved none (a screen, a window,
    /// an appearance, the app's activation) keeps what was made and the
    /// namespace that names it, so no paragraph is laid out or drawn again
    /// for it (`Presenter.reconcileTextNamespace`).
    package func invalidatePreferences() {
        let stops = TextEngine.systemStops
        guard stops != fontStops else { return }
        fontStops = stops
        clearFonts(); residency = TextResidency(softTargetBytes: residency.softTargetBytes)
        residency.keepsAnswers = !publishes; dropMeasuredBreaks()
    }

    /// A color from the style dictionary's `[r,g,b,a]` bytes (sRGB), or
    /// `textChannels`' nine, in the colour's own space (LLP 1100 D2).

    package func attributed(_ spec: Spec) -> NSAttributedString {
        // The measure callback sees dense paragraphs as many small runs. Build
        // their text once, then assign UTF-16 spans, instead of allocating and
        // appending an attributed string for every run.
        let s = NSMutableAttributedString(string: spec.runs.map(\.text).joined())
        var offset = 0, empties: [EmptyRun] = []
        for (index, r) in spec.runs.enumerated() {
            var a: [NSAttributedString.Key: Any] = [.font: font(r)]
            if r.letterSpacing != 0 { a[.kern] = r.letterSpacing }
            if r.baselineOffset != 0 { a[.baselineOffset] = r.baselineOffset }
            presentation?.attributes(r, color: spec.color, scale: lineScale, attributes: &a)
            if let box = r.box { TextEngine.boxAttributes(box, font: font(r) as CTFont, index: index, scale: lineScale, into: &a) }
            let length = r.text.utf16.count
            if length > 0 { s.setAttributes(a, range: NSRange(location: offset, length: length)) }
            else if r.box == nil { empties.append(EmptyRun(offset: offset, attributes: a, past: spec.roomPast(index))) }
            offset += length
        }
        if spec.lineClamp > 0, s.length > 0, var block = spec.strut ?? spec.runs.first {
            if block.shadow == spec.shadow { block.shadow = nil }
            var a: [NSAttributedString.Key: Any] = [.font: font(block)]
            if block.letterSpacing != 0 { a[.kern] = block.letterSpacing }
            presentation?.attributes(block, color: spec.color, scale: lineScale, attributes: &a)
            s.addAttribute(.exactClampStyle, value: a, range: NSRange(location: 0, length: s.length))
        }
        TextEngine.kernInlineEdges(s, runs: spec.runs, rtl: spec.direction == 1)
        TextEngine.setBaseDirection(s, direction: spec.direction, natural: spec.natural)
        presentation?.finish(s, empties: empties)
        if spec.preserves, s.string.contains("\t"), let first = spec.strut ?? spec.runs.first {
            setTabStops(s, run: first)
        }
        return s
    }

    /// Urgent raster work stays on the text engine's owning thread and uses
    /// the existing bounded residency policy for its exact painted typesetter.
    package func rasterLines(_ spec: Spec, ranges: [CFRange], width: CGFloat = .infinity) -> (NSAttributedString, [CTLine]) {
        let identity = residency.identity(spec)
        let source = shape(TextShapeKey(identity: identity, paint: TextPaint(spec)), identity: identity)
        let insets = source.lineInsets
        return (source.attributed, ranges.map {
            let inset = insets.at($0.location).width
            return TextEngine.finishedLine(CTTypesetterCreateLine(source.typesetter, $0), source: source.attributed, range: $0,
                                           justify: spec.align == 3 ? Double(width - inset) : nil)
        })
    }

    /// The line geometry the kernel's measurement of `spec` at `width`
    /// produced, if that measurement is still resident. Plain values: a
    /// worker typesets its own lines from them (TextRasterJob).
    package func measuredBreaks(_ spec: Spec, width: CGFloat) -> LineGeometry? {
        let identity = residency.identity(spec)
        if let kept = measuredBreakCache[MeasuredBreakKey(token: identity.token, width: width)] { return kept }
        if let published = publishedLines(identity, width: width) { return published }
        if let measured = residency.geometry(identity, width: width) { return LineGeometry(measured) }
        // Scalar answers keep lines only for unclamped text (TextResidency).
        return residency.answerLines(identity, width: width).map { LineGeometry(ranges: $0.0, baselines: $0.1) }
    }

    /// The breaks of recent definite-width measurements, as plain values. The
    /// measured paragraph itself is weakly resident and is usually gone by
    /// the time its row asks for pixels; without these the main thread would
    /// typeset the paragraph a second time just to tell a worker where its
    /// lines end.
    private struct MeasuredBreakKey: Hashable {
        let token: TextIdentityToken
        let width: CGFloat
    }
    private var measuredBreakCache: [MeasuredBreakKey: LineGeometry] = [:]
    private var measuredBreakOrder: [MeasuredBreakKey] = []
    private static let measuredBreakLimit = 512

    /// This engine's identity namespace (`TextNamespace`): pixels kept by paint
    /// (`TextRasterizer`) under another may name another face by the same family index.
    private(set) package var namespace = TextNamespace.next()

    /// A new identity namespace (a font catalog, a restored checkpoint) keys nothing here.
    private func dropMeasuredBreaks(keepingAnswers: Bool = false) {
        if !keepingAnswers { answers?.clear() }
        namespace = TextNamespace.next()
        measuredBreakCache.removeAll(keepingCapacity: true)
        measuredBreakOrder.removeAll(keepingCapacity: true)
    }

    private func keepBreaks(_ p: Paragraph, identity: TextIdentity, width: CGFloat) {
        let key = MeasuredBreakKey(token: identity.token, width: width)
        // Published again when the table let it go: a put it already holds is a touch.
        if let kept = measuredBreakCache[key] { publish(identity, offer: TextAnswerKey.offer(width: width), p, lines: kept); return }
        if measuredBreakOrder.count >= Self.measuredBreakLimit {
            measuredBreakCache.removeValue(forKey: measuredBreakOrder.removeFirst())
        }
        measuredBreakOrder.append(key)
        let geometry = LineGeometry(p)
        measuredBreakCache[key] = geometry
        publish(identity, offer: TextAnswerKey.offer(width: width), p, lines: geometry)
    }

    /// The measurer's answer for `identity` at an offer, for both engines.
    private func publish(_ identity: TextIdentity, offer: UInt64, _ p: Paragraph, lines: LineGeometry?, metrics: ExactMetrics? = nil, glyphsWidth: CGFloat? = nil) {
        guard publishes, let answers else { return }
        let hash = TextAnswerKey.write(identity.geometry, into: &answerKey)
        guard answers.metrics(hash: hash, key: answerKey, offer: offer) == nil else { return }
        let width = glyphsWidth ?? CGFloat(Double(bitPattern: offer))
        let out = metrics ?? ExactMetrics(width: CSSLineBox.ceilFloatWidth(p.width), height: Float(p.height), baseline: Float(p.firstBaseline))
        answers.put(hash: hash, key: answerKey, offer: offer, metrics: out, lines: lines,
                    glyphs: width.isFinite ? MeasuredGlyphs(p, spec: identity.geometry, width: width) : nil)
    }
    private func publish(_ identity: TextIdentity, offer: UInt64, _ metrics: ExactMetrics, lines: LineGeometry?) {
        guard publishes, let answers else { return }
        let hash = TextAnswerKey.write(identity.geometry, into: &answerKey)
        answers.put(hash: hash, key: answerKey, offer: offer, metrics: metrics, lines: lines)
    }
    private func publishedLines(_ identity: TextIdentity, width: CGFloat) -> LineGeometry? {
        guard let answers else { return nil }
        let g = identity.geometry
        let hash = TextAnswerKey.write(g, into: &answerKey)
        return answers.lines(hash: hash, key: answerKey, width: width, greedy: !g.balance && g.lineClamp == 0 && g.align != 3 && !g.ellipsis)
    }
    package func measuredGlyphs(_ spec: Spec, width: CGFloat) -> MeasuredGlyphs? {
        guard spec.reusesMeasuredGlyphs, let answers else { return nil }
        let hash = TextAnswerKey.write(spec, into: &answerKey)
        return answers.takeGlyphs(hash: hash, key: answerKey, width: width, fixedOrigin: !spec.balance && spec.align == 0 && spec.direction == 0 && !spec.natural)
    }

    /// Wrap the complete source synchronously. Views/checkpoints keep accepted
    /// widths alive; a new width retires obsolete cache ownership before work.
    package func paragraph(_ spec: Spec, width: CGFloat) -> Paragraph {
        let identity = residency.identity(spec)
        return paragraph(spec, identity: identity, width: width)
    }

    private func paragraph(_ spec: Spec, identity: TextIdentity, width: CGFloat) -> Paragraph {
        let key = TextParagraphKey(shape: TextShapeKey(identity: identity, paint: TextPaint(spec)), width: width)
        if let p = residency.paragraph(key) { return p }
        // Preserve matching measured line breaks while replacing their black
        // CTLines with the real paint attributes. No colored/black width history.
        let breaks = spec.lineClamp > 0 ? nil : residency.geometry(identity, width: width)
        residency.retireWidths(key)
        let shape = shape(key.shape, identity: identity)
        residency.prepare(estimatedBytes: identity.utf16Count * 64)
        let ranges = spec.lineClamp == 0
            ? measuredBreakCache[MeasuredBreakKey(token: identity.token, width: width)]?.ranges
                ?? (painter == nil ? publishedLines(identity, width: width)?.ranges : nil)
                ?? residency.answerLines(identity, width: width)?.0 : nil
        let p = layout(shape, width: width, breaks: breaks, ranges: ranges)
        shape.lastParagraph = p
        if width.isFinite { residency.put(p) }
        return p
    }

    // @ref LLP 1043.000 §3 D4–D7 — only the view retains a flowed width.
    package func paragraph(_ spec: Spec, width: CGFloat, flow: [TextFlowShape]) -> Paragraph {
        guard !flow.isEmpty else { return paragraph(spec, width: width) }
        let identity = residency.identity(spec)
        let source = shape(TextShapeKey(identity: identity, paint: TextPaint(spec)), identity: identity)
        let result = layoutFlow(source, width: width, flow: flow)
        residency.refresh(source)
        return result
    }

    private func shape(_ key: TextShapeKey, identity: TextIdentity) -> TextShape {
        if let cached = residency.shape(key) { return cached }
        residency.prepare(estimatedBytes: identity.ownedBytes + identity.utf16Count * 32)
        let shape = TextShape(key: key, identity: identity, attributed: attributed(key.paint.applying(to: identity)))
        residency.put(shape)
        return shape
    }

    package func layout(_ shape: TextShape, width: CGFloat, breaks: Paragraph? = nil, ranges: [CFRange]? = nil) -> Paragraph {
        let spec = shape.spec, typesetter = shape.typesetter
        var insets = shape.lineInsets
        let length = shape.identity.utf16Count
        let strut = spec.strut ?? spec.runs.first
        func extents(_ run: Run) -> TextLineBox { TextLineBox(font(run) as CTFont, height: run.lineHeight, scale: lineScale, baselineOffset: run.baselineOffset, textKit: spec.textKitLines) }
        let minimum = strut.map(extents) ?? TextLineBox()
        let naturalMinimum = strut.map { TextLineBox(font($0) as CTFont, height: nil, scale: lineScale, textKit: spec.textKitLines) } ?? TextLineBox()
        let hasStrutOverride = spec.runs.contains(where: \.ignoresStrut)
        var explicit = false
        func authoredExtents(_ run: Run) -> TextLineBox {
            // Reuse only this layout's exact strut metrics. Font keys preserve
            // signed zero; nonfinite inputs keep their original computation.
            guard let strut, let height = run.lineHeight, let strutHeight = strut.lineHeight,
                  run.size.isFinite, strut.size.isFinite, height.isFinite, strutHeight.isFinite,
                  Double(run.size).bitPattern == Double(strut.size).bitPattern,
                  run.weight == strut.weight, run.family == strut.family, run.italic == strut.italic,
                  Double(height).bitPattern == Double(strutHeight).bitPattern else { return extents(run) }
            return minimum
        }
        // Source spans stay ordered even when CoreText reorders bidi glyph runs.
        // The interned identity owns the UTF-16 boundaries used by every layout.
        let runEnds = shape.identity.runEnds
        let previous = spec.lineClamp == 0 ? shape.lastParagraph : nil
        var lineBottoms: [CGFloat] = []
        var lines: [CTLine] = []
        var glyphCount = 0
        var baselines: [CGFloat] = []
        var maxWidth: CGFloat = 0
        var y: CGFloat = 0
        var start = 0
        var clampedRange: CFRange?
        let limit = width.isFinite ? Double(width) : Double.greatestFiniteMagnitude
        // CSS breaks a line at the last line-break opportunity that fits;
        // `break-word` and `anywhere` break inside a word only when none
        // does (TextBreaks.swift).
        var plan = LineBreakPlan()
        let text = shape.attributed.string as NSString
        // `nowrap` takes no soft break (below), so it needs none of them.
        // Reused breaks still balance: the box measures as the greedy lines.
        let keepsZeroWidth = Self.keepsZeroWidth(source: shape.attributed, insets: insets)
        if spec.wraps && width.isFinite && ((breaks == nil && ranges == nil) || (spec.balance && spec.lineClamp == 0)) {
            if let cached = shape.lineBreakBoundaries { plan.boundaries = cached }
            else {
                plan.boundaries = lineBoundaries(text, length: length, textKit: spec.textKitLines)
                shape.lineBreakBoundaries = plan.boundaries
                residency.refresh(shape)
            }
            plan.prepare(text, length: length, emergency: spec.emergencyBreaks, keepsZeroWidth: keepsZeroWidth, textKit: spec.textKitLines)
        }
        func next(_ plan: inout LineBreakPlan, _ start: Int, _ room: Double, _ active: LineInsets) -> Int {
            plan.next(typesetter, source: shape.attributed, text: text, start: start, room: room, offerWidth: width,
                      breakWord: spec.overflowWrap != 0, length: length, insets: active)
        }
        // What a line's trailing spaces add to its width that the box's measure leaves out, in its `room`
        func removed(_ line: CTLine, _ room: CGFloat) -> CGFloat {
            TextEngine.uncountedTrailingWidth(line, whiteSpace: spec.whiteSpace, source: shape.attributed, room: room,
                                              keepsZeroWidth: keepsZeroWidth)
        }
        func made(_ range: CFRange, _ active: LineInsets) -> CTLine {
            let offset = spec.textKitLines ? Double(active.at(range.location).width) : 0
            let raw = offset != 0 ? CTTypesetterCreateLineWithOffset(typesetter, range, offset) : CTTypesetterCreateLine(typesetter, range)
            return TextEngine.finishedLine(raw, source: shape.attributed, range: range, justify: nil, offset: offset, insets: active)
        }
        // CSS `text-wrap-style: balance` (TextBreaks.swift): the lines before the first forced break.
        let balanced = spec.balance && spec.lineClamp == 0 && !plan.boundaries.isEmpty && width > 0
            ? plan.balance(limit, length: length, fontSize: (spec.strut ?? spec.runs.first)?.size ?? 0, justified: spec.align == 3, insets: insets,
                           line: made, removed: removed, next: next, typesetter: typesetter, source: shape.attributed) : nil
        while start < length {
            if spec.lineClamp > 0 && lines.count == spec.lineClamp { break }
            let isBalancedLine = balanced.map { lines.count < $0.counts.count } ?? false
            var count: Int
            if let breaks, lines.count < breaks.lines.count {
                count = CTLineGetStringRange(breaks.lines[lines.count]).length
            } else if let ranges, lines.count < ranges.count {
                count = ranges[lines.count].length
            } else if spec.whiteSpace == 2 {
                // CSS nowrap: no soft wrap opportunity, so the whole source is one line.
                count = length - start
            } else if spec.whiteSpace == 4 {
                // CSS pre: preserved like pre-wrap, so a forced break (the
                // ones CoreText and pre-wrap take) ends a line; nothing else does.
                count = CTTypesetterSuggestLineBreak(typesetter, start, Double.greatestFiniteMagnitude)
            } else if let balanced, lines.count < balanced.counts.count {
                count = balanced.counts[lines.count]
            } else {
                // CSS `text-indent` takes its room from the first line only,
                // a list item's indent from each of its lines.
                count = next(&plan, start, limit - Double(insets.at(start).width), insets)
            }
            if count <= 0 { count = length - start }
            let indent = insets.at(start).width
            let room = limit - Double(indent)
            let forceMove = isBalancedLine && balanced.map { lines.count + 1 < $0.counts.count } == true
            if spec.wraps {
                insets.moveSpaceStartIfNeeded(typesetter: typesetter, start: start, end: start + count, length: length,
                                              room: room, force: forceMove)
            }
            let range = CFRangeMake(start, count)
            let oldLine = previous.flatMap { lines.count < $0.lines.count ? $0.lines[lines.count] : nil }
            let sameMoved = previous.map { prev in
                prev.insets.movedSpaceStarts.contains(start) == insets.movedSpaceStarts.contains(start)
                    && prev.insets.movedSpaceStarts.contains(start + count) == insets.movedSpaceStarts.contains(start + count)
            } ?? false
            var line: CTLine
            // Ordinary CTLines depend on this immutable shape and their exact
            // source range. Width-dependent ellipses never enter this path.
            // A justified one also depends on the width, so it is made again.
            if spec.align != 3, sameMoved, let oldLine, CTLineGetStringRange(oldLine).location == start, CTLineGetStringRange(oldLine).length == count {
                line = oldLine
            } else {
                line = made(range, insets)
            }
            var clamps = false
            // A word too long for its line keeps its width in layout, as CSS
            // measures it; only what is drawn ends in "…".
            var natural: CGFloat?
            if spec.lineClamp > 0 && lines.count + 1 == spec.lineClamp
                && Self.clampsLast(line, start: start, count: count, length: length, width: room) {
                if start + count == length { natural = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) }
                line = ellipsizedLine(spec, range: NSRange(location: start, length: count), width: room) ?? line
                clampedRange = range
                clamps = true
            }
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            // The natural width, the first line's indent in it: justification
            // fills the box, never sizes it.
            let drawn = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading))
            let w = max(0, (natural ?? (drawn - removed(line, CGFloat(limit) - indent))) + indent)
            if spec.align == 3, !clamps, width.isFinite {
                line = TextEngine.justified(line, source: shape.attributed, range: range, width: limit - Double(indent))
            }
            // CSS inline boxes share a baseline. Include the paragraph strut
            // and only the runs on this line, preserving each font's half-leading.
            let lineIgnoresStrut = hasStrutOverride && spec.ignoresStrut(at: start, runEnds: runEnds)
            // TextKit 2 imposes no base-font strut when line-height is normal (or ignored),
            // so a line holding only a raised footnote label takes its own metrics.
            let dropStrut = spec.textKitLines && (lineIgnoresStrut || strut?.lineHeight == nil)
            var box = dropStrut ? TextLineBox() : (lineIgnoresStrut ? naturalMinimum : minimum)
            for glyphRun in CTLineGetGlyphRuns(line) as! [CTRun] {
                let range = CTRunGetStringRange(glyphRun)
                var first = 0, last = runEnds.count
                while first < last {
                    let middle = first + (last - first) / 2
                    if runEnds[middle] <= range.location { first = middle + 1 }
                    else { last = middle }
                }
                var matched = false, includesNormal = false
                // CoreText can coalesce adjacent spans with the same glyph
                // attributes even when their authored line heights differ.
                for index in first..<spec.runs.count {
                    let offset = index == 0 ? 0 : runEnds[index - 1]
                    if offset >= range.location + range.length { break }
                    let authored = spec.runs[index]
                    matched = true
                    if let b = authored.box {
                        // An image's box, wherever its line breaks (LLP 1011.002).
                        box.include(b.lineBox(font(authored) as CTFont, scale: lineScale))
                    } else if authored.lineHeight != nil {
                        // Explicit boxes use authored metrics; fallback ink
                        // can overflow without enlarging the inline box.
                        box.include(authoredExtents(authored))
                    } else if spec.textKitLines {
                        // TextKit 2 sizes a line by its text's own fonts, never by a fallback's.
                        box.include(extents(authored))
                    } else {
                        includesNormal = true
                    }
                }
                if !matched, !lineIgnoresStrut, let strut, strut.lineHeight != nil {
                    box.include(extents(strut))
                    continue
                }
                if matched && !includesNormal { continue }
                let attributes = CTRunGetAttributes(glyphRun) as NSDictionary
                let shapedFont = attributes[kCTFontAttributeName] as! CTFont
                let shift = (attributes[NSAttributedString.Key.baselineOffset] as? NSNumber).map { CGFloat($0.doubleValue) } ?? 0
                // Normal line height includes the actual emoji/fallback face's
                // line box, as the browser's does.
                box.include(TextLineBox(shapedFont, height: nil, scale: lineScale, baselineOffset: shift, textKit: spec.textKitLines))
            }
            if box.height == 0 { box = naturalMinimum }
            explicit = explicit || box.explicit
            baselines.append(y + box.baseline)
            y += box.height
            lineBottoms.append(y)
            maxWidth = max(maxWidth, w)
            glyphCount += CTLineGetGlyphCount(line)
            lines.append(line)
            start += count
        }
        // An authored CSS line height fixes the line box, including fractions;
        // a `normal` one rounds each font metric to whole device pixels (CSSLineBox).
        // A width rounds up to the browser's
        // 1/64 layout unit, so text laid out again at its own measured width
        // still fits on its lines.
        // Balancing moves breaks, never the box: it measures as its greedy lines do.
        maxWidth = max(maxWidth, balanced?.widest ?? 0)
        var height = explicit || spec.textKitLines ? y : CSSLineBox.normalHeight(y, scale: lineScale)
        // CSS `text-box-trim`: the first line cut at its fonts' text, cap or
        // ex top, the last at their baseline or descent, as the measurer and
        // the painter both see it (`Spec.textBoxTrim`).
        trimTextBox(spec, lines: lines, baselines: &baselines, lineBottoms: &lineBottoms, height: &height)
        let paragraph = Paragraph(lines: lines, baselines: baselines, width: CSSLineBox.layoutWidth(maxWidth),
                                  height: height, lineBottoms: lineBottoms,
                                  shape: shape, offeredWidth: width, glyphCount: glyphCount)
        paragraph.clampedRange = clampedRange
        paragraph.insets = insets
        paragraph.lineScale = lineScale
        return paragraph
    }

    /// An over-wide line truncated at `width` with the ellipsis in the style
    /// of the character it replaces; the browser keeps the first character
    /// when not even the token fits.
    /// The ellipsis's attributes: the text's it replaces, marked as the
    /// token, which stands for what was cut (an inline box's end is not in it).
    private static func truncation(_ attributes: [NSAttributedString.Key: Any]) -> [NSAttributedString.Key: Any] {
        var marked = attributes
        marked[.exactTruncation] = true
        return marked
    }
    package static func ellipsis(_ line: CTLine, range: NSRange, width: Double, source: NSAttributedString) -> CTLine? {
        let at = max(range.location, min(NSMaxRange(range), source.length) - 1)
        let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: truncation(source.attributes(at: at, effectiveRange: nil))))
        return CTLineCreateTruncatedLine(line, width, .end, token)
    }

    /// Whether a `line-clamp`'s last line, `line` broken from `start` with
    /// `count` of `length` characters, ends in "…": when text follows it, as
    /// CSS clamps; and when it is wider than `width` though nothing follows (a
    /// word longer than the line), which CSS leaves to overflow but UILabel's
    /// `.byTruncatingTail` truncates, as an author asking for an ellipsis means.
    package static func clampsLast(_ line: CTLine, start: Int, count: Int, length: Int, width: Double) -> Bool {
        start + count < length || (width < Double.greatestFiniteMagnitude
            && CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line) > width + 0.5)
    }

    package func ellipsizedLine(_ spec: Spec, range: NSRange, width: Double, source: NSAttributedString? = nil) -> CTLine? {
        Self.clampedLine(source ?? attributed(spec), range: range, width: width)
    }

    /// A `line-clamp`'s last line: its text as it broke, then "…", truncated
    /// to `width`, with the block container's style (CSS Overflow 4 §5.2).
    /// Pure over `source`, so raster workers make the same line as layout.
    package static func clampedLine(_ source: NSAttributedString, range: NSRange, width: Double) -> CTLine? {
        let string = source.string as NSString
        var end = NSMaxRange(range)
        // A wrapped line already fits. Include the ellipsis before asking
        // CoreText to make room for it, removing the line's trailing break/space.
        while end > range.location && [9, 10, 13, 32, 0x2028, 0x2029].contains(Int(string.character(at: end - 1))) { end -= 1 }
        let candidate = NSMutableAttributedString(attributedString: source.attributedSubstring(from: NSRange(location: 0, length: end)))
        let block = source.attribute(.exactClampStyle, at: 0, effectiveRange: nil) as? [NSAttributedString.Key: Any]
            ?? source.attributes(at: 0, effectiveRange: nil)
        candidate.append(NSAttributedString(string: "…", attributes: truncation(block)))
        let typesetter = CTTypesetterCreateWithAttributedString(candidate)
        let line = CTTypesetterCreateLine(typesetter, CFRange(location: range.location, length: end - range.location + 1))
        // Keep paragraph-global indices, including the token, for AppKit hits.
        let token = CTTypesetterCreateLine(typesetter, CFRange(location: end, length: 1))
        // If even the token cannot fit, retain the first clipped character,
        // as the browser does, rather than replacing it with a partial ellipsis.
        return CTLineCreateTruncatedLine(line, width, .end, token)
    }

    /// As narrow as the content can be: the longest unbreakable piece, cut
    /// at the line-break opportunities layout takes (UAX #14), not only at
    /// spaces: a URL's hyphen is one, as in the browser.
    package func minContentWidth(_ spec: Spec) -> CGFloat {
        let identity = residency.identity(spec)
        if let width = residency.minimum(identity) { return width }
        residency.retireWidths(TextParagraphKey(shape: TextShapeKey(identity: identity, paint: TextPaint(spec)), width: .infinity))
        residency.prepare(estimatedBytes: identity.utf16Count * 32)
        var widest: CGFloat = 0
        if !spec.wraps {
            // CSS nowrap and pre have no soft break opportunity: min-content is max-content.
            widest = paragraph(spec, width: .infinity).width
            residency.putMinimum(identity, width: widest)
            return widest
        }
        if spec.overflowWrap == 2 {
            let widest = Self.minContentAnywhereWidth(spec, source: attributed(spec))
            residency.putMinimum(identity, width: widest)
            return widest
        }
        // Each piece is measured as a line of the paragraph's typesetter, so
        // the paragraph is shaped once. A resident shape is used if there is
        // one; this measure does not make one resident.
        // `text-indent` applies to the first line only (CSS Text 3 §8.1), so
        // only to the first piece. A run's own indent (a list item's) applies to
        // each piece that starts in it.
        let resident = residency.shape(TextShapeKey(identity: identity, paint: TextPaint(spec)))
        let source = resident?.attributed ?? attributed(spec)
        let typesetter = resident?.typesetter ?? CTTypesetterCreateWithAttributedString(source)
        var indent = spec.firstLineIndent
        let cloneInsets = LineInsets(spec) { _ in 0 }, edgeStarts = cloneInsets.edgeStarts
        let text = source.string as NSString
        let emergencyEnds = Set(spec.emergencyBreaks.map { $0 + 1 })
        let boundaries = (resident?.lineBreakBoundaries ?? lineBoundaries(text, length: text.length, textKit: spec.textKitLines)).filter { !emergencyEnds.contains($0) }
        let keepsZeroWidth = Self.keepsZeroWidth(source: source, insets: cloneInsets)
        for piece in Self.paragraphPieces(text, runs: spec.runs, boundaries: boundaries, keepsZeroWidth: keepsZeroWidth) {
            let range = CFRange(location: piece.range.location, length: piece.range.length)
            var line = CTTypesetterCreateLine(typesetter, range)
            if piece.hyphenated { line = Self.inkedSoftHyphen(line, source: source, range: range) }
            let leaves = TextEngine.breakRoom(endingAt: NSMaxRange(piece.range), in: source) // the next piece's
            let cloned = cloneInsets.cloneStart(at: piece.range.location) + cloneInsets.cloneEnd(endingAt: NSMaxRange(piece.range), text: text, length: text.length)
            let startRoom = (edgeStarts[piece.range.location] ?? 0) + (cloneInsets.spaceEdgeStarts[piece.range.location]?.room ?? 0)
            widest = max(widest, CSSLineBox.layoutWidth(CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - leaves + cloned) + indent + piece.indent + startRoom)
            indent = 0
        }
        residency.putMinimum(identity, width: widest)
        return widest
    }

    /// The kernel's measurer for one request: called for every paragraph
    /// it lays out. The paragraph wrapped to answer is the one the presenter
    /// paints.
    package var requiresMarkdownExpansion = false
    package var refusedMarkdown: UInt32?
    package func measure(_ request: ExactMeasureRequest) -> ExactMetrics {
        measureCount += 1
        if requiresMarkdownExpansion, request.markup != 0, presentation == nil {
            refusedMarkdown = request.view
            return ExactMetrics(width: 0, height: 0, baseline: -1)
        }
        if let pending = presentation?.measure(self, request) { return pending }
        let lookupStarted = Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9
        let intrinsic = request.width < 0
        let offer = request.width == EXACT_MIN_CONTENT ? TextAnswerKey.minContent
            : intrinsic ? TextAnswerKey.maxContent : TextAnswerKey.offer(width: CGFloat(request.width))
        // What this measurer answered before: no identity, shape or paragraph is touched for it.
        if publishes, let answers, request.exclusion_count == 0, request.markup == 0 {
            let hash = TextAnswerKey.write(request, into: &answerKey)
            let greedy: CGFloat? = !intrinsic && request.width > 0 && request.line_clamp == 0 && request.text_wrap_style == 0 && request.align != 3 && request.text_indent >= 0 ? CGFloat(request.width) : nil
            if let metrics = answers.metrics(hash: hash, key: answerKey, offer: offer, greedyWidth: greedy, allowDefiniteGreedy: !Spec.insertsHyphens(Int(request.hyphens), wrap: Int(request.overflow_wrap))) {
                measureHits += 1
                measureSeconds += Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - lookupStarted
                return metrics
            }
        }
        let knownIdentity = residency.borrowedIdentity(request)
        let kind: TextScalarKind = request.width == EXACT_MIN_CONTENT ? .minContent
            : intrinsic ? .maxContent : .definite(Double(request.width == 0 ? 0 : request.width).bitPattern)
        // A measurer whose answers are published keeps none in its residency.
        if request.exclusion_count == 0, let identity = knownIdentity {
            if !publishes, let metrics = residency.scalar(identity, kind: kind) {
                measureHits += 1
                measureSeconds += Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - lookupStarted
                return metrics
            }
            if !intrinsic, let p = residency.geometry(identity, width: CGFloat(request.width)) {
                keepBreaks(p, identity: identity, width: CGFloat(request.width))
                measureHits += 1
                measureSeconds += Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - lookupStarted
                return ExactMetrics(width: CSSLineBox.ceilFloatWidth(p.width), height: Float(p.height), baseline: Float(p.firstBaseline))
            }
        }
        // Preserve measureSeconds as cache/layout work, excluding Run/Spec
        // decoding: a fallback adds its failed borrowed lookup interval below.
        let lookupSeconds = Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - lookupStarted
        // A new width needs layout, but exact borrowed matching already
        // proved these owned runs and metric fields are the same request.
        let spec = knownIdentity?.geometry ?? requestSpec(request)
        let started = Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9
        if request.exclusion_count > 0, let shapes = request.exclusions {
            let flow = UnsafeBufferPointer(start: shapes, count: request.exclusion_count).map(TextFlowShape.init)
            let width = request.width >= 0 ? CGFloat(request.width) : request.width == EXACT_MIN_CONTENT ? minContentWidth(spec) : paragraph(spec, width: .infinity).width
            let p = paragraph(spec, width: width, flow: flow)
            measureSeconds += lookupSeconds + (Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - started)
            return ExactMetrics(width: CSSLineBox.ceilFloatWidth(p.width), height: Float(p.height), baseline: Float(p.firstBaseline))
        }
        let identity = knownIdentity ?? residency.identityAfterBorrowedMiss(spec)
        if knownIdentity == nil, !publishes, let metrics = residency.scalar(identity, kind: kind) {
            measureHits += 1
            measureSeconds += lookupSeconds + (Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - started)
            return metrics
        }
        let width: CGFloat = request.width == EXACT_MIN_CONTENT ? minContentWidth(spec) : intrinsic ? .infinity : CGFloat(request.width)
        let p: Paragraph
        if (intrinsic || knownIdentity == nil), let cached = residency.geometry(identity, width: width) { measureHits += 1; p = cached }
        else if intrinsic {
            // Intrinsic probes publish only scalar metrics. Their full CTLines
            // leave this scope; shaped source remains subject to the same budget.
            let key = TextParagraphKey(shape: TextShapeKey(identity: identity, paint: TextPaint(spec)), width: width)
            residency.retireWidths(key)
            let shape = shape(key.shape, identity: identity)
            residency.prepare(estimatedBytes: identity.utf16Count * 64)
            p = layout(shape, width: width)
        } else { p = paragraph(spec, identity: identity, width: width) }
        if !intrinsic { keepBreaks(p, identity: identity, width: width) }
        let metrics = ExactMetrics(width: CSSLineBox.ceilFloatWidth(p.width), height: Float(p.height), baseline: Float(p.firstBaseline))
        if intrinsic {
            if publishes {
                if request.width != EXACT_MIN_CONTENT && spec.lineClamp == 0 && !spec.balance {
                    publish(identity, offer: offer, p, lines: LineGeometry(p), metrics: metrics,
                            glyphsWidth: spec.align == 0 && !p.insets.rtl && p.insets.bases.allSatisfy { !$0.rtl } ? p.width : .infinity)
                } else { publish(identity, offer: offer, metrics, lines: nil) }
            } else { residency.put(identity, kind: kind, metrics: metrics) }
        }
        if spec.emergencyHyphens, publishes, request.markup == 0, let answers {
            // Raw callbacks reuse scalar answers; prepared keys retain their synthetic line offsets.
            let hash = TextAnswerKey.write(request, into: &answerKey)
            answers.put(hash: hash, key: answerKey, offer: offer, metrics: metrics, lines: nil)
        }
        measureSeconds += lookupSeconds + (Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) * 1e-9 - started)
        return metrics
    }

    /// The paragraph a request describes, as the presenter paints it.
    package func requestSpec(_ request: ExactMeasureRequest) -> Spec {
        func run(_ run: ExactTextRun) -> Run {
            Run(text: String(decoding: UnsafeBufferPointer(start: run.text, count: run.len), as: UTF8.self), size: CGFloat(run.font_size), weight: Int(run.font_weight), family: Int(run.font_family), italic: run.italic != 0, lineHeight: run.has_line_height != 0 ? CGFloat(run.line_height) : nil, letterSpacing: CGFloat(run.letter_spacing), numeric: Int(run.font_variant_numeric), ligatures: Int(run.font_variant_ligatures), stretch: CGFloat(run.font_stretch), variations: FontAxis.of(run), features: FontFeature.of(run))
        }
        var runs = UnsafeBufferPointer(start: request.runs, count: request.count).map { r in
            var made = run(r)
            // An image's box draws no ink of its own (LLP 1011.002).
            if let box = InlineBox(r) { made.box = box; made.hidden = true }
            made.inlineStart = CGFloat(r.inline_start); made.inlineEnd = CGFloat(r.inline_end)
            made.cloneEdges = InlineCloneEdges(r)
            return made
        }
        // Markdown and plain-atom source arrive as one run; the archive expands
        // it the same way the presenter paints it (LLP 1045 D3, LLP 1045.000),
        // and a text area's value as its editor lays it out, the kernel's caret line after it.
        let isEditor = request.markup == 2 || request.markup == 4
        let plainAtoms = request.markup == 3 || request.markup == 4
        if request.markup != 0, let source = runs.first {
            let utf8 = { (p: UnsafePointer<UInt8>?, n: Int) in p.map { String(decoding: UnsafeBufferPointer(start: $0, count: n), as: UTF8.self) } ?? "" }
            let atoms = utf8(request.atoms, request.atoms_len), faces = utf8(request.faces, request.faces_len)
            if isEditor, let laid = presentation?.editorMarkdown(self, request: request, source: source, atoms: atoms, faces: faces, rtl: request.direction == 1, plain: plainAtoms, width: request.width >= 0 ? CGFloat(request.width) : nil) {
                runs = laid + runs.dropFirst()
            } else if let expanded = presentation?.markdown(self, source: source, lineHeightRatio: request.markupLineHeightRatio, atoms: atoms, faces: faces, rtl: request.direction == 1, plain: plainAtoms) {
                runs = presentation?.resolveRuns(self, runs: expanded) ?? expanded
                if request.markup == 3, request.white_space != 1, request.white_space != 4 {
                    _ = SourceMap.collapse(&runs, whiteSpace: Int(request.white_space))
                }
            } else if requiresMarkdownExpansion { refusedMarkdown = request.view; runs = [] }
        }
        // TextKit 2's Markdown/atom editor emergency-wraps overlong words without automatic hyphenation.
        let wrap = isEditor && request.overflow_wrap == 0 ? 1 : Int(request.overflow_wrap)
        var made = Spec(runs: runs, align: Int(request.align), lineClamp: Int(request.line_clamp), color: [0, 0, 0, 255], overflowWrap: wrap, direction: Int(request.direction), whiteSpace: Int(request.white_space), strut: run(request.strut))
        made.textIndent = CGFloat(request.text_indent); made.hyphens = isEditor ? 0 : Int(request.hyphens)
        made.textBoxTrim = Int(request.text_box_trim); made.textBoxOver = Int(request.text_box_over); made.textBoxUnder = Int(request.text_box_under)
        made.balance = request.text_wrap_style == 1; made.natural = request.natural != 0
        made.textKitLines = isEditor
        if !isEditor {
            if made.automaticHyphens, let lang = request.lang {
                made.language = String(decoding: UnsafeBufferPointer(start: lang, count: request.lang_len), as: UTF8.self)
            }
            made.hyphenateAuto(allowEmergency: request.exclusion_count == 0)
        }
        return made
    }

    /// The C ABI's synchronous font seam, invoked before the kernel asks its
    /// first text measurement; `ctx` is the session's engine, the measurer.
    /// Its painter takes a copy of the same catalog on main without the owner
    /// waiting (`Owner.postMain`): main installs it before it reads what this
    /// call's job made, and the owner measures with its own.
    package static let installFonts: ExactFontsFn = { ctx, catalog in
        guard let ctx else { return }
        let engine = Unmanaged<TextEngine>.fromOpaque(ctx).takeUnretainedValue()
        let fonts = catalog.map { FontCatalog($0.pointee) }
        engine.install(fonts)
        if let painter = engine.painter { Owner.shared.postMain { painter.install(fonts, keepingAnswers: true) } }
    }

    /// The kernel's text measurer; `ctx` is the session's engine.
    package static let measureText: ExactMeasureFn = { ctx, request in
        guard let ctx, let request = request?.pointee else { return ExactMetrics(width: 0, height: 0, baseline: -1) }
        return Unmanaged<TextEngine>.fromOpaque(ctx).takeUnretainedValue().measure(request)
    }
}

