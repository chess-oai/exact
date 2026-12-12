// @ref LLP 1043.000 §3 D7 — every consumer uses fragment origins and band bounds.
import Foundation
import CoreText

extension TextEngine {
    package static func selectionSegments(_ line: CTLine, range: NSRange) -> [TextSelectionSpan] {
        TextSelectionRun.segments(range, runs: TextSelectionRun.capture(line)) {
            CTLineGetOffsetForStringIndex(line, $0, nil)
        }
    }

    package static func selectionSpans(_ line: CTLine, range: NSRange) -> [ClosedRange<CGFloat>] {
        TextSelectionRun.spans(range, runs: TextSelectionRun.capture(line)) {
            CTLineGetOffsetForStringIndex(line, $0, nil)
        }
    }

    /// A broken line as CSS finishes it, for every Apple path that makes one
    /// from a range (layout, rasters, regions): its inline boxes' room is
    /// where it draws it (`placingRooms`). A line that ends at a soft hyphen
    /// (U+00AD) shows a hyphen there, as the browser does; CoreText breaks
    /// there but keeps the character invisible. With `justify` (CSS
    /// `text-align: justify` at that width) every line but the paragraph's
    /// last and one ending in a forced break fills the width
    /// (`text-align-last: auto`). Indices stay the source's, so hit testing,
    /// selection and later layouts read the same ranges. The reader diary
    /// found both missing only on Apple.
    package static func finishedLine(_ line: CTLine, source: NSAttributedString, range: CFRange, justify width: Double?,
                                     offset: Double = 0, insets: LineInsets? = nil) -> CTLine {
        let line = placingRooms(inkedSoftHyphen(line, source: source, range: range, offset: offset),
                                source: source, range: range, insets: insets)
        return width.map { justified(line, source: source, range: range, width: $0) } ?? line
    }

    /// What a line's trailing white space adds to its width that CSS does
    /// not count. Collapsible spaces at a line's end are removed (CSS Text 3
    /// §4.1.2, Phase II rule 3). `pre-wrap`'s (`whiteSpace` 1) hang at a soft
    /// wrap and, before a forced break, which the end of the block also is
    /// (§5), conditionally hang: only as far as they would not fit in `room`
    /// (rule 4). §8.2 counts conditionally hanging spaces in a max-content
    /// size, so a `pre-wrap` "Say " is as wide as "Say" and its space, as
    /// Chrome measures it. `pre`'s (4) count.
    package static func uncountedTrailingWidth(_ line: CTLine, whiteSpace: Int, source: NSAttributedString, room: CGFloat,
                                             keepsZeroWidth: ((Int) -> Bool)? = nil) -> CGFloat {
        // The start room of a run the next line starts with (`exactBreakRoom`),
        // less the room drawn left of its glyphs, which it counts (`leftRoom`).
        let range = CTLineGetStringRange(line)
        return trailingSpaces(line, whiteSpace: whiteSpace, source: source, room: room, keepsZeroWidth: keepsZeroWidth)
            + breakRoom(endingAt: range.location + range.length, in: source) - leftRoom(line)
    }

    private static func trailingSpaces(_ line: CTLine, whiteSpace: Int, source: NSAttributedString, room: CGFloat,
                                       keepsZeroWidth: ((Int) -> Bool)? = nil) -> CGFloat {
        if whiteSpace == 4 { return 0 }
        var trailing = CGFloat(CTLineGetTrailingWhitespaceWidth(line))
        if trailing == 0 { return 0 }
        let range = CTLineGetStringRange(line), end = range.location + range.length, text = source.string as NSString
        // An edge-bearing U+200B has no glyph in CoreText, so CoreText's
        // trailing-whitespace scan can cross it into a space before it. Only
        // glyphs strictly after that U+200B hang at the line's end.
        if end > range.location, end <= text.length {
            var i = end
            while i > range.location {
                let ch = text.character(at: i - 1)
                if forcedBreak(ch) || hangingSpace(ch) { i -= 1; continue }
                if ch == 0x200B {
                    let kept = keepsZeroWidth?(i - 1) ?? (
                        (source.attribute(.exactRoomRun, at: i - 1, effectiveRange: nil) as? InlineRoomRun)
                            .map { hasOwnEdge($0, at: i - 1, length: text.length) } ?? false
                    )
                    if kept {
                        trailing = min(trailing, trailingGlyphWidth(line, from: i))
                        break
                    }
                    i -= 1; continue
                }
                break
            }
        }
        guard whiteSpace == 1 else { return trailing }
        guard end > 0, end <= text.length else { return trailing }
        if end < text.length {
            guard let last = Unicode.Scalar(text.character(at: end - 1)), CharacterSet.newlines.contains(last) else { return trailing }
        }
        return min(trailing, max(0, CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - room))
    }

    private static func trailingGlyphWidth(_ line: CTLine, from cut: Int) -> CGFloat {
        var width: CGFloat = 0
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let count = CTRunGetGlyphCount(run)
            guard count > 0 else { continue }
            var indices = [CFIndex](repeating: 0, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            CTRunGetStringIndices(run, CFRange(), &indices)
            CTRunGetAdvances(run, CFRange(), &advances)
            for k in 0..<count where indices[k] >= cut { width += advances[k].width }
        }
        return width
    }

    private static func hasOwnEdge(_ run: InlineRoomRun, at i: Int, length: Int) -> Bool {
        if run.start != 0 && run.range.location == i { return true }
        if run.end != 0 && NSMaxRange(run.range) == i + 1 { return true }
        guard !run.clone.isEmpty else { return false }
        if i > 0, (i == run.range.location ? run.clone.joinStart : run.clone.start) != 0 { return true }
        return i + 1 < length && (i + 1 == NSMaxRange(run.range) ? run.clone.joinEnd : run.clone.end) != 0
    }

    /// The part of a line's trailing white space that its width counts
    /// (`uncountedTrailingWidth` leaves the rest out), in a box `room` wide.
    package static func countedTrailingWidth(_ line: CTLine, whiteSpace: Int, source: NSAttributedString, room: CGFloat) -> CGFloat {
        max(0, CGFloat(CTLineGetTrailingWhitespaceWidth(line)) - trailingSpaces(line, whiteSpace: whiteSpace, source: source, room: room))
    }

    package static func inkedSoftHyphen(_ line: CTLine, source: NSAttributedString, range: CFRange, offset: Double = 0) -> CTLine {
        let end = range.location + range.length
        guard range.length > 0, end <= source.length,
              (source.string as NSString).character(at: end - 1) == 0xAD else { return line }
        // The prefix keeps every UTF-16 index where it was; only the chosen
        // SHY becomes ink (the exclusion path's rule, TextFlow).
        let visible = NSMutableAttributedString(attributedString: source.attributedSubstring(from: NSRange(location: 0, length: end)))
        visible.replaceCharacters(in: NSRange(location: end - 1, length: 1), with: "-")
        let typesetter = CTTypesetterCreateWithAttributedString(visible)
        return offset != 0 ? CTTypesetterCreateLineWithOffset(typesetter, range, offset) : CTTypesetterCreateLine(typesetter, range)
    }

    package static func justified(_ line: CTLine, source: NSAttributedString, range: CFRange, width: Double) -> CTLine {
        let end = range.location + range.length
        let text = source.string as NSString
        guard width.isFinite, range.length > 0, end < source.length,
              ![0x0A, 0x0D, 0x2028, 0x2029].contains(text.character(at: end - 1)) else { return line }
        // A line with no justification opportunity (a word separator, or
        // ideographs) stays at the start, as Chrome's does: CoreText would
        // otherwise spread a lone word's letters.
        let trimmed = text.substring(with: NSRange(location: range.location, length: range.length))
            .trimmingCharacters(in: .whitespaces)
        guard trimmed.unicodeScalars.contains(where: {
            $0.properties.generalCategory == .spaceSeparator || $0.properties.isIdeographic
        }) else { return line }
        return CTLineCreateJustifiedLine(line, 1.0, width) ?? line
    }
}

package struct TextSelectionSpan {
    package let extent: ClosedRange<CGFloat>
    package let rtl: Bool
    package let containsStart: Bool
    package let containsEnd: Bool
}

/// A bidi boundary has two carets. A selection takes the edge of the run it
/// reaches; interior carets retain CoreText's placement within ligatures.
/// Only numeric geometry crosses from a reader worker to its snapshot.
package struct TextSelectionRun: Sendable {
    private let range: NSRange
    private let start: CGFloat
    private let end: CGFloat
    private let rtl: Bool
    /// The string indices of the run's first and last glyphs, and the extent
    /// of the glyphs at the last. A run's string range can hold characters
    /// with no glyph before or after them (a U+200F that ends a word), and
    /// CoreText places their carets elsewhere on the line.
    private let glyphs: ClosedRange<Int>
    private let last: ClosedRange<CGFloat>

    package static func capture(_ line: CTLine) -> [Self] {
        (CTLineGetGlyphRuns(line) as! [CTRun]).compactMap { run in
            let count = CTRunGetGlyphCount(run)
            guard count > 0 else { return nil }
            let range = CTRunGetStringRange(run)
            var indices = [CFIndex](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            CTRunGetStringIndices(run, CFRange(), &indices)
            CTRunGetPositions(run, CFRange(), &positions)
            CTRunGetAdvances(run, CFRange(), &advances)
            let first = indices.min()!, final = indices.max()!
            var left = CGFloat.infinity, right = -CGFloat.infinity
            var lastLeft = CGFloat.infinity, lastRight = -CGFloat.infinity
            // Cursive attachment and combining marks can advance backwards.
            for i in 0..<count {
                let a = positions[i].x, b = a + advances[i].width
                left = min(left, a, b); right = max(right, a, b)
                if indices[i] == final { lastLeft = min(lastLeft, a, b); lastRight = max(lastRight, a, b) }
            }
            let rtl = CTRunGetStatus(run).contains(.rightToLeft)
            return Self(range: NSRange(location: range.location, length: range.length),
                        start: rtl ? right : left, end: rtl ? left : right, rtl: rtl,
                        glyphs: first...final, last: lastLeft...lastRight)
        }
    }

    /// One piece for each run the selection reaches. A piece of characters
    /// with no glyph paints nothing and is dropped unless every piece is one;
    /// a selection endpoint in it moves to the nearest piece that paints.
    package static func segments(_ selection: NSRange, runs: [Self], offset: (Int) -> CGFloat) -> [TextSelectionSpan] {
        var pieces: [(lo: Int, hi: Int, extent: ClosedRange<CGFloat>, rtl: Bool)] = []
        for run in runs {
            let lo = max(selection.location, run.range.location)
            let hi = min(NSMaxRange(selection), NSMaxRange(run.range))
            guard hi > lo else { continue }
            let a = run.offset(at: lo, caret: offset)
            let b = run.offset(at: hi, caret: offset)
            pieces.append((lo, hi, min(a, b)...max(a, b), run.rtl))
        }
        let painted = pieces.filter { $0.extent.upperBound > $0.extent.lowerBound }
        let kept = painted.isEmpty ? pieces : painted
        let starts = pieces.contains { $0.lo == selection.location }, first = kept.map(\.lo).min()
        let ends = pieces.contains { $0.hi == NSMaxRange(selection) }, last = kept.map(\.hi).max()
        return kept.map {
            TextSelectionSpan(extent: $0.extent, rtl: $0.rtl, containsStart: starts && $0.lo == first, containsEnd: ends && $0.hi == last)
        }.sorted { $0.extent.lowerBound < $1.extent.lowerBound }
    }

    private func offset(at index: Int, caret: (Int) -> CGFloat) -> CGFloat {
        if index <= glyphs.lowerBound { return start }
        if index == NSMaxRange(range) { return end }
        let x = caret(index)
        // Past the last glyph's first character only a ligature's own caret
        // falls inside that glyph; anything else has only glyphless
        // characters after it in the run.
        if index > glyphs.upperBound, !(x > last.lowerBound && x < last.upperBound) { return end }
        // An invisible directional control can belong to this run's string
        // range while CoreText places its caret across a neighbouring run.
        return min(max(x, min(start, end)), max(start, end))
    }

    package static func spans(_ selection: NSRange, runs: [Self], offset: (Int) -> CGFloat) -> [ClosedRange<CGFloat>] {
        var merged: [ClosedRange<CGFloat>] = []
        for segment in segments(selection, runs: runs, offset: offset) {
            let piece = segment.extent
            if let last = merged.last, piece.lowerBound <= last.upperBound {
                merged[merged.count - 1] = last.lowerBound...max(last.upperBound, piece.upperBound)
            } else { merged.append(piece) }
        }
        return merged
    }
}

extension TextEngine {
    /// Where a line starts in a box `room` wide, flush `flush` (0 left, 0.5
    /// centre, 1 right). The line aligns as its ink and the trailing spaces
    /// its width counts (`countedTrailingWidth`, from `whiteSpace` and the
    /// line's `source`): they do not hang, and only a hanging glyph is left
    /// out of alignment (CSS Text 3 §8.2). CoreText's pen offset leaves every
    /// trailing space out. A right-aligned `pre-wrap` "Say " ends its space,
    /// not its "y", at the right edge, as in Chrome. CoreText draws a
    /// right-to-left line's trailing spaces left of its pen, so there the
    /// pen moves right by them. A line wider than its box is start-aligned
    /// and overflows its end edge, as §6.1 has it ("the contents are
    /// start-aligned") and Chrome draws it. CoreText flushes the overlong
    /// line the other way, so a right-aligned column at an accessibility
    /// text size spilled left over its neighbour (round 13's weather: the
    /// "High" header ran into "Low") where the web spills right.
    package static func penOffset(_ line: CTLine, flush: CGFloat, room: Double, rtl: Bool, whiteSpace: Int = 0, source: NSAttributedString? = nil) -> CGFloat {
        // Room drawn left of the line's glyphs (`leftRoom`) moves them right of its start.
        let left = leftRoom(line)
        // A left-aligned left-to-right line starts at its box's start edge
        if flush == 0 && !rtl { return left }
        let counted = source.map { countedTrailingWidth(line, whiteSpace: whiteSpace, source: $0, room: CGFloat(room)) } ?? 0
        // The room beside the line's ink (CoreText's offset for a right flush)
        let slack = CGFloat(CTLineGetPenOffsetForFlush(line, 1, room)) - left
        guard slack - counted >= 0 else { return (rtl ? slack : 0) + left }
        // The start room of the run the next line starts with is kerned on
        // this line's last glyph, and is the next line's (`exactBreakRoom`).
        let range = CTLineGetStringRange(line)
        let leaves = rtl ? 0 : source.map { breakRoom(endingAt: range.location + range.length, in: $0) } ?? 0
        return CGFloat(CTLineGetPenOffsetForFlush(line, flush, room)) - counted * flush + (rtl ? counted : 0) + leaves * flush + left * (1 - flush)
    }
}

/// One styled run: what changes glyph metrics.
extension Run {
    /// This run at `scale` of its size, in the kernel's f32 arithmetic
    /// (`TextStyle::scaled`, LLP 1116.001 D1.4: a fitted paragraph).
    package func scaled(_ scale: Float) -> Run {
        guard scale != 1 else { return self }
        var run = self
        run.size = CGFloat(Float(size) * scale)
        run.lineHeight = lineHeight.map { CGFloat(Float($0) * scale) }
        run.letterSpacing = CGFloat(Float(letterSpacing) * scale)
        // Its boxes' room and reach come from the kernel at its scale.
        return run
    }
}

/// Where each line of a paragraph starts, from its start edge (which a
/// right-to-left base puts on the right): CSS `text-indent` on the first line, and a Markdown
/// list item's head indent on each of its lines, the first one's less the
/// marker hung before it — the `padding-left` and outside marker the web
/// lays the same item out with (LLP 1045 D4). Measure, layout, paint, hits
/// and raster workers all start lines here.
package struct LineInsets: Sendable {
    package var textIndent: CGFloat = 0
    package var rtl = false
    /// Natural text's paragraphs (LLP 1060.000 D3), UTF-16 starts in order,
    /// each with its own base; empty, every line's base is `rtl`.
    package var bases: [(start: Int, rtl: Bool)] = []
    /// The indented paragraphs (each ends after its newline), UTF-16
    /// [start, end), in order: the first line's inset and the others'.
    package var heads: [(start: Int, end: Int, first: CGFloat, rest: CGFloat)] = []
    /// A run with an inline start room that begins with hanging spaces at `offset`;
    /// keyed by the first UTF-16 offset after those spaces (`spaceEdgeStarts`).
    package struct SpaceEdgeStart: Hashable, Sendable {
        package let offset: Int
        package let room: CGFloat
    }

    /// Where a later run with an inline box's start room begins, the room a
    /// line starting there takes (`TextEngine.kernInlineEdges`).
    package var edgeStarts: [Int: CGFloat] = [:]
    /// Space-led start rooms, keyed by the UTF-16 offset right after their
    /// leading hanging spaces (`LineInsets.collectEdgeStarts`).
    package var spaceEdgeStarts: [Int: SpaceEdgeStart] = [:]
    /// Break offsets in `spaceEdgeStarts` whose start room moved from the
    /// previous line onto the line starting there.
    package var movedSpaceStarts: Set<Int> = []
    /// Per-run cloned break insets (`box-decoration-break: clone`, LLP 1093 §5).
    package var cloneSpans: [CloneSpanEntry] = []

    package init() {}
    /// `spec`'s; `marker` is the width of a hung run's UTF-16 range, as
    /// the paragraph's own source shapes it.
    package init(_ spec: Spec, marker: (CFRange) -> CGFloat) {
        textIndent = spec.firstLineIndent; rtl = spec.direction == 1
        (edgeStarts, spaceEdgeStarts) = Self.collectEdgeStarts(spec.runs)
        cloneSpans = Self.cloneSpans(spec.runs)
        if spec.natural { bases = TextEngine.naturalBases(spec.runs.map(\.text).joined(), fallback: spec.direction) }
        guard spec.runs.contains(where: { $0.indent != 0 || $0.continuationIndent != 0 }) else { return }
        var open: (start: Int, first: CGFloat, rest: CGFloat)?
        var at = 0
        var pendingCR = false
        func close(_ end: Int) {
            if let p = open, p.first != 0 || p.rest != 0 { heads.append((p.start, end, p.first, p.rest)) }
            open = nil
        }
        for run in spec.runs {
            var offset = at
            for unit in run.text.utf16 {
                if pendingCR {
                    pendingCR = false
                    if unit == 0x0A {
                        offset += 1
                        close(offset)
                        continue
                    }
                    close(offset)
                }
                if open == nil {
                    // A paragraph takes its indent from its first run.
                    let hung = run.hang && offset == at ? marker(CFRange(location: at, length: run.text.utf16.count)) : 0
                    open = (offset, run.indent - hung, run.indent + run.continuationIndent)
                }
                offset += 1
                if unit == 0x0D { pendingCR = true }
                else if TextEngine.paragraphBreak(unit) { close(offset) }
            }
            at = offset
        }
        close(at)
    }

    /// The paragraph head inset at UTF-16 `location`: `first` at a paragraph's
    /// start, `rest` (indent + continuationIndent) on its continuation lines.
    package func headInset(at location: Int) -> CGFloat {
        var lo = 0, hi = heads.count
        while lo < hi { let mid = (lo + hi) / 2; if heads[mid].start <= location { lo = mid + 1 } else { hi = mid } }
        guard lo > 0, location < heads[lo - 1].end else { return 0 }
        return location == heads[lo - 1].start ? heads[lo - 1].first : heads[lo - 1].rest
    }

    /// The inset of the line that starts at UTF-16 `location`: how far
    /// right its start moves (`left`) and how much room it gives (`width`).
    package func at(_ location: Int) -> (left: CGFloat, width: CGFloat) {
        let moved = movedSpaceStarts.contains(location) ? (spaceEdgeStarts[location]?.room ?? 0) : 0
        var width: CGFloat = location == 0 ? textIndent : (edgeStarts[location] ?? 0) + moved + cloneStart(at: location)
        width += headInset(at: location)
        return (rtl(at: location) ? 0 : width, width)
    }

    /// Total start room kerned before UTF-16 `offset`, including space-led runs beginning at `offset`.
    package func startRoom(at offset: Int) -> CGFloat {
        var total = edgeStarts[offset] ?? 0
        for entry in spaceEdgeStarts.values where entry.offset == offset { total += entry.room }
        return total
    }

    /// The moved space-led start room leaving a line `start..<end`, if any.
    package func movedSpaceStart(endingAt end: Int, from start: Int) -> SpaceEdgeStart? {
        guard movedSpaceStarts.contains(end), let entry = spaceEdgeStarts[end], entry.offset > start else { return nil }
        return entry
    }

    /// The moved space-led start room entering a line starting at `location`, if any.
    package func movedSpaceStart(startingAt location: Int) -> SpaceEdgeStart? {
        movedSpaceStarts.contains(location) ? spaceEdgeStarts[location] : nil
    }

    /// Moves a space-led start room from `start..<end` onto the line starting at `end`
    /// when `force` (a balanced break) or when keeping it on `start..<end` exceeds `room`.
    @discardableResult
    package mutating func moveSpaceStartIfNeeded(typesetter: CTTypesetter, start: Int, end: Int, length: Int,
                                                 room: Double, force: Bool) -> Bool {
        guard end < length, let entry = spaceEdgeStarts[end], entry.offset > start else { return false }
        if !force {
            let raw = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: end - start))
            let withRoom = CTLineGetTypographicBounds(raw, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(raw)
            guard withRoom > LineBreakPlan.snapRoom(room) else { return false }
        }
        movedSpaceStarts.insert(end)
        return true
    }

    /// Whether the line that starts at UTF-16 `location` has a right-to-left
    /// base: its paragraph's in natural text, else the paragraph's `rtl`.
    package func rtl(at location: Int) -> Bool {
        var lo = 0, hi = bases.count
        while lo < hi { let mid = (lo + hi) / 2; if bases[mid].start <= location { lo = mid + 1 } else { hi = mid } }
        return lo > 0 ? bases[lo - 1].rtl : rtl
    }
}

extension TextShape {
    /// This source's `LineInsets`, its markers shaped by its own typesetter.
    package var lineInsets: LineInsets {
        if let insets { return insets }
        let made = LineInsets(spec) { CGFloat(CTLineGetTypographicBounds(CTTypesetterCreateLine(self.typesetter, $0), nil, nil, nil)) }
        insets = made
        return made
    }
}

extension LineInsets {
    /// `spec`'s, its markers shaped from `source` (a raster worker's copy).
    package init(_ spec: Spec, source: NSAttributedString) {
        self.init(spec) { range in
            let marker = source.attributedSubstring(from: NSRange(location: range.location, length: range.length))
            return CGFloat(CTLineGetTypographicBounds(CTLineCreateWithAttributedString(marker), nil, nil, nil))
        }
    }
}

extension Paragraph {
    package func origin(_ index: Int, align: Int, width: CGFloat) -> CGFloat {
        if origins.indices.contains(index) { return origins[index] }
        let flush: CGFloat = align == 1 ? 0.5 : align == 2 ? 1 : 0
        // CSS `text-indent` and a list item's indent: the line aligns in
        // what its inset leaves.
        let location = CTLineGetStringRange(lines[index]).location, inset = insets.at(location)
        return inset.left + TextEngine.penOffset(lines[index], flush: flush, room: Double(width - inset.width), rtl: insets.rtl(at: location),
                                                 whiteSpace: shape?.spec.whiteSpace ?? 0, source: shape?.attributed)
    }

    /// First select the band, then the closest painted fragment in that band.
    /// A click in an exclusion chooses the adjacent caret, never a different row.
    package func lineIndex(at point: CGPoint, align: Int, width: CGFloat) -> Int? {
        guard !lines.isEmpty else { return nil }
        var first = lines.count - 1
        for i in lines.indices where point.y < (lineBottoms.indices.contains(i) ? lineBottoms[i] : height) {
            first = i; break
        }
        let baseline = baselines[first]
        var best = first, distance = CGFloat.infinity
        for i in lines.indices where baselines[i] == baseline {
            let x = origin(i, align: align, width: width)
            let advance = CGFloat(CTLineGetTypographicBounds(lines[i], nil, nil, nil))
            let d = max(0, max(x - point.x, point.x - x - advance))
            if d < distance { best = i; distance = d }
        }
        return best
    }

    package func stringIndex(in line: Int, at x: CGFloat) -> Int {
        if fragments.indices.contains(line), CTLineGetGlyphCount(lines[line]) == 0 {
            return fragments[line].utf16_start
        }
        return CTLineGetStringIndexForPosition(lines[line], CGPoint(x: x, y: 0))
    }

    package func selectionRects(_ range: NSRange, align: Int, in bounds: CGRect, dirty: CGRect) -> [CGRect] {
        selectedLines(range, align: align, in: bounds, dirty: dirty).map(\.rect)
    }

    /// `selectionRects`, each with the line it is on: what paints a
    /// selection's glyphs as well as its fill.
    package func selectedLines(_ range: NSRange, align: Int, in bounds: CGRect, dirty: CGRect) -> [(line: Int, rect: CGRect)] {
        selectionBands(range, align: align, in: bounds, dirty: dirty).flatMap { band in
            TextEngine.selectionSpans(lines[band.line], range: range).map { span in
                (band.line, CGRect(x: band.rect.minX + span.lowerBound, y: band.rect.minY,
                                   width: max(1, span.upperBound - span.lowerBound), height: band.rect.height))
            }
        }
    }

    /// UIKit needs each run's direction and logical endpoints, even where
    /// adjacent highlights merge into one painted rectangle.
    package func selectionSegments(_ range: NSRange, align: Int, in bounds: CGRect, dirty: CGRect)
        -> [(line: Int, rect: CGRect, span: TextSelectionSpan)] {
        selectionBands(range, align: align, in: bounds, dirty: dirty).flatMap { band in
            TextEngine.selectionSegments(lines[band.line], range: range).map { span in
                (band.line, CGRect(x: band.rect.minX + span.extent.lowerBound, y: band.rect.minY,
                                   width: max(1, span.extent.upperBound - span.extent.lowerBound), height: band.rect.height), span)
            }
        }
    }

    private func selectionBands(_ range: NSRange, align: Int, in bounds: CGRect, dirty: CGRect) -> [(line: Int, rect: CGRect)] {
        guard range.location >= 0, range.length > 0 else { return [] }
        var rects: [(line: Int, rect: CGRect)] = []
        for i in lines.indices {
            let line = lines[i], r = CTLineGetStringRange(line)
            let lo = max(range.location, r.location), hi = min(NSMaxRange(range), r.location + r.length)
            guard hi > lo else { continue }
            var above: CGFloat = 0, below: CGFloat = 0
            _ = CTLineGetTypographicBounds(line, &above, &below, nil)
            let y = bounds.minY + (baselines[i] * lineScale).rounded() / lineScale
            guard y + below >= dirty.minY, y - above <= dirty.maxY else { continue }
            let x = bounds.minX + origin(i, align: align, width: bounds.width)
            rects.append((i, CGRect(x: x, y: y - above, width: 0, height: above + below)))
        }
        return rects
    }

    /// Full logical coverage and visible ranges are separate: trailing whitespace
    /// belongs to a fragment even though CoreText never paints it. Work is O(F).
    package var flowFacts: [String: Any] {
        ["line_height": flowLineHeight, "height": height,
         "prepare_count": shape?.prepareCount ?? 0,
         "utf8_length": shape?.flow?.utf8Count ?? 0,
         "complete": (fragments.last?.end ?? 0) == shape?.flow?.utf8Count,
         "fragments": fragments.enumerated().map { i, f -> [String: Any] in
             ["start": f.start, "end": f.end, "utf16_start": f.utf16_start, "utf16_end": f.utf16_end,
              "paint_start": f.paint_start, "paint_end": f.paint_end, "line": f.line,
              "x": origins[i], "y": f.y, "width": f.width, "available": f.available,
              "paint_width": CTLineGetTypographicBounds(lines[i], nil, nil, nil),
              "baseline": baselines[i], "bottom": lineBottoms[i]]
         }]
    }
}

private enum HyphenationCache {
    private static let lock = NSLock()
    private static var locales: [String: (locale: CFLocale, available: Bool)] = [:]
    private static var words: [String: [String: [UInt16]]] = [:]
    private static let maxWordsPerLocale = 4_096

    static func locale(for language: String) -> (key: String, locale: CFLocale)? {
        let key = language.isEmpty ? "en" : language
        lock.lock()
        if let cached = locales[key] {
            lock.unlock()
            return cached.available ? (key, cached.locale) : nil
        }
        lock.unlock()
        let canonical = CFLocaleCreateCanonicalLocaleIdentifierFromString(nil, key as CFString)
        guard let loc = CFLocaleCreate(nil, canonical) else { return nil }
        let available = CFStringIsHyphenationAvailableForLocale(loc)
        lock.lock()
        if locales.count >= 64 { locales.removeAll(keepingCapacity: true) }
        locales[key] = (loc, available)
        lock.unlock()
        return available ? (key, loc) : nil
    }

    static func appendBreaks(for word: String, offset: Int, localeKey: String, locale: CFLocale, into out: inout [Int]) {
        let cacheable = word.utf16.count <= 128
        if cacheable {
            lock.lock()
            if let hit = words[localeKey]?[word] {
                lock.unlock()
                for r in hit { out.append(offset + Int(r)) }
                return
            }
            lock.unlock()
        }
        let ns = word as NSString
        let len = ns.length
        let range = CFRange(location: 0, length: len)
        var points: [Int] = []
        var limit = len - 2
        while limit > 2 {
            let point = CFStringGetHyphenationLocationBeforeIndex(ns, limit, range, 0, locale, nil)
            guard point != kCFNotFound, point >= 2, point <= len - 2 else { break }
            points.append(point)
            limit = point
        }
        points.reverse()
        for r in points { out.append(offset + r) }
        if cacheable {
            let stored = points.map(UInt16.init)
            lock.lock()
            if (words[localeKey]?.count ?? 0) >= maxWordsPerLocale {
                words[localeKey]?.removeAll(keepingCapacity: true)
            }
            words[localeKey, default: [:]][word] = stored
            lock.unlock()
        }
    }
}

extension Spec {
    package var emergencyHyphens: Bool { hyphens == 0 && automaticHyphens }
    package var automaticHyphens: Bool { Self.insertsHyphens(hyphens, wrap: overflowWrap) }
    package static func insertsHyphens(_ hyphens: Int, wrap: Int) -> Bool {
        if hyphens == 2 { return true }
        #if os(iOS)
        return hyphens == 0 && wrap == 1
        #else
        return false
        #endif
    }

    @inline(__always)
    private static func isHyphenationLetter(_ unit: unichar) -> Bool {
        if unit < 128 {
            return (unit >= 0x41 && unit <= 0x5A) || (unit >= 0x61 && unit <= 0x7A)
        }
        guard let scalar = UnicodeScalar(unit) else { return false }
        return CharacterSet.letters.contains(scalar)
    }

    /// CSS `hyphens: auto`: a soft hyphen at each of the language's own
    /// hyphenation points (CoreFoundation's dictionaries, as Safari's), which
    /// then break and show as authored ones do. Chrome's limits: a word of 5
    /// letters or more, 2 before a point and 2 after; a word with an authored
    /// soft hyphen keeps only those. An unknown language is the web page's
    /// default `lang="en"`; one CoreFoundation cannot hyphenate is left as
    /// `manual`. The source map takes the inserted characters back out.
    package mutating func hyphenateAuto(allowEmergency: Bool = true) {
        guard automaticHyphens, allowEmergency || !emergencyHyphens, source.inserted.isEmpty else { return }
        guard let (localeKey, locale) = HyphenationCache.locale(for: language) else { return }
        var shaped = 0
        var inserted: [Int] = []
        var utf16Buf: [unichar] = []
        var outBuf: [unichar] = []
        var points: [Int] = []
        for i in runs.indices {
            let runText = runs[i].text
            let len = runText.utf16.count
            guard len >= 5 else { shaped += len; continue }
            utf16Buf.removeAll(keepingCapacity: true)
            utf16Buf.append(contentsOf: runText.utf16)
            points.removeAll(keepingCapacity: true)
            var at = 0
            while at < len {
                guard Self.isHyphenationLetter(utf16Buf[at]) else { at += 1; continue }
                var end = at + 1
                var sawSoftHyphen = false
                while end < len {
                    let u = utf16Buf[end]
                    if u == 0xAD { sawSoftHyphen = true; end += 1 }
                    else if Self.isHyphenationLetter(u) { end += 1 }
                    else { break }
                }
                let wordLen = end - at
                if wordLen >= 5 && !sawSoftHyphen {
                    let word = utf16Buf.withUnsafeBufferPointer { buf in
                        String(utf16CodeUnits: buf.baseAddress! + at, count: wordLen)
                    }
                    HyphenationCache.appendBreaks(for: word, offset: at, localeKey: localeKey, locale: locale, into: &points)
                }
                at = end
            }
            guard !points.isEmpty else { shaped += len; continue }
            outBuf.removeAll(keepingCapacity: true)
            outBuf.reserveCapacity(len + points.count)
            var prev = 0
            for (k, p) in points.enumerated() {
                if p > prev { outBuf.append(contentsOf: utf16Buf[prev..<p]) }
                outBuf.append(0xAD)
                inserted.append(shaped + p + k)
                prev = p
            }
            if prev < len { outBuf.append(contentsOf: utf16Buf[prev..<len]) }
            runs[i].text = outBuf.withUnsafeBufferPointer { String(utf16CodeUnits: $0.baseAddress!, count: $0.count) }
            shaped += outBuf.count
        }
        source.inserted = inserted
        emergencyBreaks = emergencyHyphens ? inserted : []
    }
}

/// Glyph values can cross the owner/paint boundary; CoreText layout objects
/// cannot. CTFont is immutable and shared, as Apple's Core Text threading
/// guidance permits: https://developer.apple.com/documentation/coretext
package struct MeasuredGlyphs {
    package struct Run {
        package let font: CTFont
        package let glyphs: [CGGlyph]
        package let positions: [CGPoint]
    }
    package struct Line {
        package let runs: [Run]
        package let origin: CGFloat
        private let cachedInk: CGRect?
        package var ink: CGRect { cachedInk ?? Self.computeInk(runs: runs) }
        package let box: CGRect
        package let hasColorGlyphs: Bool
        package init(runs: [Run], origin: CGFloat, ink: CGRect?, box: CGRect, hasColorGlyphs: Bool) {
            self.runs = runs; self.origin = origin; self.cachedInk = ink; self.box = box; self.hasColorGlyphs = hasColorGlyphs
        }
        /// Returns a copy with `ink` already computed so callers that read it
        /// twice (frame sizing + `TextDrawing` line filtering) compute it once.
        package func withResolvedInk() -> Line {
            if cachedInk != nil { return self }
            return Line(runs: runs, origin: origin, ink: Self.computeInk(runs: runs), box: box, hasColorGlyphs: hasColorGlyphs)
        }
        private static func computeInk(runs: [Run]) -> CGRect {
            var union = CGRect.null
            var rects: [CGRect] = []
            for run in runs where !run.glyphs.isEmpty {
                let count = run.glyphs.count
                if rects.count < count { rects = [CGRect](repeating: .zero, count: count) }
                _ = CTFontGetBoundingRectsForGlyphs(run.font, .default, run.glyphs, &rects, count)
                for i in 0..<count {
                    let r = rects[i]
                    guard !r.isNull, !r.isEmpty else { continue }
                    let p = run.positions[i]
                    union = union.union(CGRect(x: r.minX + p.x, y: r.minY + p.y, width: r.width, height: r.height))
                }
            }
            return union
        }
    }
    package let lines: [Line]
    package let hasColorGlyphs: Bool
    /// Whether every line's origin is width-independent (left-aligned with all
    /// paragraph bases LTR, including under natural text direction).
    package let fixedOrigin: Bool
    package var bytes: Int { lines.reduce(32) { $0 + $1.bytes } }
    package init?(_ paragraph: Paragraph, spec: Spec, width: CGFloat) {
        guard spec.reusesMeasuredGlyphs, spec.runs.reduce(0, { $0 + $1.text.utf16.count }) <= 1024 else { return nil }
        var lines: [Line] = []
        lines.reserveCapacity(paragraph.lines.count)
        var anyColor = false
        for (index, line) in paragraph.lines.enumerated() {
            guard let glyphs = Line(line, origin: paragraph.origin(index, align: spec.align, width: width), allowColorGlyphs: true, deferInk: true) else { return nil }
            if glyphs.hasColorGlyphs { anyColor = true }
            lines.append(glyphs)
        }
        self.lines = lines
        self.hasColorGlyphs = anyColor
        self.fixedOrigin = !spec.balance && spec.align == 0 && !paragraph.insets.rtl && paragraph.insets.bases.allSatisfy { !$0.rtl }
    }
}

extension MeasuredGlyphs.Line {
    /// A laid-out line's glyph values, its pen at `origin`, without the
    /// runs `paints` leaves out. Nil where CoreText's line drawing differs
    /// from its glyphs drawn alone: a disallowed colour glyph, a run's own text
    /// matrix, or cursive attachment with vertical offsets.
    package init?(_ line: CTLine, origin: CGFloat, allowColorGlyphs: Bool = false, deferInk: Bool = false, paints: (CTRun) -> Bool = { _ in true }) {
        let cfRuns = CTLineGetGlyphRuns(line)
        let runCount = CFArrayGetCount(cfRuns)
        var runs: [MeasuredGlyphs.Run] = []
        runs.reserveCapacity(runCount)
        var hasColor = false
        let fontKey = Unmanaged.passUnretained(kCTFontAttributeName).toOpaque()
        for i in 0..<runCount {
            let run = unsafeBitCast(CFArrayGetValueAtIndex(cfRuns, i), to: CTRun.self)
            guard paints(run) else { continue }
            guard let rawFont = CFDictionaryGetValue(CTRunGetAttributes(run), fontKey) else { return nil }
            let font = unsafeBitCast(rawFont, to: CTFont.self)
            let isColor = CTFontGetSymbolicTraits(font).contains(.traitColorGlyphs)
            guard (allowColorGlyphs || !isColor), CTRunGetTextMatrix(run).isIdentity else { return nil }
            if isColor { hasColor = true }
            let count = CTRunGetGlyphCount(run)
            let glyphs: [CGGlyph]
            let positions: [CGPoint]
            if count == 0 {
                glyphs = []; positions = []
            } else {
                if let ptr = CTRunGetGlyphsPtr(run) {
                    glyphs = Array(UnsafeBufferPointer(start: ptr, count: count))
                } else {
                    var buf = [CGGlyph](repeating: 0, count: count)
                    CTRunGetGlyphs(run, CFRange(), &buf)
                    glyphs = buf
                }
                if let ptr = CTRunGetPositionsPtr(run) {
                    positions = Array(UnsafeBufferPointer(start: ptr, count: count))
                } else {
                    var buf = [CGPoint](repeating: .zero, count: count)
                    CTRunGetPositions(run, CFRange(), &buf)
                    positions = buf
                }
            }
            // CTFontDrawGlyphs differs from CTLineDraw for cursive attachment
            // with vertical offsets. Keep that ink on CoreText's line path.
            guard positions.allSatisfy({ $0.y == 0 }) else { return nil }
            runs.append(MeasuredGlyphs.Run(font: font, glyphs: glyphs, positions: positions))
        }
        var ascent: CGFloat = 0, descent: CGFloat = 0
        let advance = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, nil))
        // Non-color glyph ink can be computed lazily on the raster worker from font glyph bounds.
        let ink: CGRect? = (!deferInk || hasColor) ? CTLineGetBoundsWithOptions(line, .useGlyphPathBounds) : nil
        self.init(runs: runs, origin: origin, ink: ink,
                  box: CGRect(x: 0, y: -ascent, width: advance, height: ascent + descent),
                  hasColorGlyphs: hasColor)
    }

    package var bytes: Int {
        MemoryLayout<Self>.stride + runs.reduce(32) {
            $0 + MemoryLayout<MeasuredGlyphs.Run>.stride + 256 + $1.glyphs.count * (MemoryLayout<CGGlyph>.stride + MemoryLayout<CGPoint>.stride)
        }
    }
}

extension Spec {
    package var reusesMeasuredGlyphs: Bool {
        lineClamp == 0 && !ellipsis && align != 3 && shadow == nil && runs.allSatisfy {
            $0.opacity.isEmpty && !$0.hidden && !$0.fixedInk && ($0.color == nil || $0.color == color) && $0.decoration.isEmpty
                && $0.decorationSpec.underline == nil && $0.decorationSpec.strike == nil && $0.background == nil
                && $0.border == nil && $0.outerBackgrounds.isEmpty && $0.box == nil && $0.atomIcon == nil
                && $0.shadow == nil && $0.stroke == nil && $0.href.isEmpty && $0.baselineOffset == 0 && !$0.ignoresStrut
        }
    }

    /// Whether the run covering UTF-16 `location` clears the document strut's
    /// authored `line-height` (a Markdown editor heading paragraph).
    package func ignoresStrut(at location: Int, runEnds: [Int]) -> Bool {
        var first = 0, last = runEnds.count
        while first < last {
            let middle = first + (last - first) / 2
            if runEnds[middle] <= location { first = middle + 1 } else { last = middle }
        }
        return first < runs.count && runs[first].ignoresStrut
    }
}
