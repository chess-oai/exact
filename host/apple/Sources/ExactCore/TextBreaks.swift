// CSS line breaking on Apple (LLP 1008 §3, CSS Text 3 §5): where a line may
// end, and min-content's unbreakable pieces, from the shared walker's
// opportunities (UAX #14 as Chrome tailors it, LLP 1043 §4 C) rather than
// CoreText's or CFStringTokenizer's, which break after a `/` before a letter.
import Foundation
import CoreText
import CExact

/// One paragraph layout's opportunities and where it has got to in them.
package struct LineBreakPlan {
    package var boundaries: [Int] = []
    package var contentEnds: [Int] = []
    package var hardEnds: [Int] = []
    package var boundaryIndex = 0, hardIndex = 0
    private var ordinary: [Int] = [], ordinaryContent: [Int] = []
    private var ordinaryIndex = 0
    /// TextKit 2's lines (`prepare`'s `textKit`): the end of each run of
    /// no-break spaces, with its content end, where it breaks a word too
    /// wide for its line before breaking between clusters.
    private var noBreakEnds: [Int] = [], noBreakContent: [Int] = []
    private var noBreakIndex = 0
    private var textKit = false
    /// TextKit 2's lines: where the soft hyphens are, in order.
    private var softHyphens: [Int] = []

    /// The opportunities a line ends at by choice, each with its content
    /// end: all of them less the emergency hyphens, which only a word too
    /// wide for its line breaks at (`suggest`).
    private var chosen: (boundaries: [Int], contentEnds: [Int]) {
        ordinary.isEmpty ? (boundaries, contentEnds) : (ordinary, ordinaryContent)
    }

    package init() {}

    /// Snap a finite `room` arriving through `f32` layout widths onto its
    /// nearest 1/64 pt grid step when within half an `f32` ULP (LLP 1156.008.001 A1).
    package static func snapRoom(_ room: Double) -> Double {
        guard room.isFinite, room > 0 else { return room }
        let grid = (room * 64).rounded() / 64
        let halfUlp = Double(Float(room).ulp) * 0.5
        return abs(grid - room) <= halfUlp ? max(room, grid) : room
    }

    /// Each opportunity's content end, and the forced breaks. `textKit`
    /// fits lines as a Markdown editor's TextKit 2 does: a no-break space
    /// (U+00A0) hangs at a line's end, a word too wide for its line breaks
    /// after its last run of them that fits (`suggest`), a line holds the
    /// first cluster it shows however wide (`next`) and the zero-width
    /// clusters after its last (`fit`), and a word with a soft hyphen breaks
    /// at the hyphenator's points too (`hyphenated`).
    package mutating func prepare(_ text: NSString, length: Int, emergency: [Int] = [],
                                  keepsZeroWidth: (Int) -> Bool = { _ in false }, textKit: Bool = false) {
        (contentEnds, hardEnds) = TextEngine.breakEnds(text, boundaries: boundaries, length: length,
                                                       keepsZeroWidth: keepsZeroWidth, noBreakSpaceHangs: textKit)
        if !emergency.isEmpty {
            let ends = Set(emergency.map { $0 + 1 })
            ordinary = boundaries.filter { !ends.contains($0) }
            ordinaryContent = TextEngine.breakEnds(text, boundaries: ordinary, length: length, keepsZeroWidth: keepsZeroWidth).0
        }
        self.textKit = textKit
        if textKit {
            noBreakEnds = (0..<length).filter { text.character(at: $0) == 0xA0 && ($0 + 1 == length || text.character(at: $0 + 1) != 0xA0) }.map { $0 + 1 }
            noBreakContent = TextEngine.breakEnds(text, boundaries: noBreakEnds, length: length,
                                                  keepsZeroWidth: keepsZeroWidth, noBreakSpaceHangs: true).0
            softHyphens = (0..<length).filter { text.character(at: $0) == 0xAD }
        }
    }
    package mutating func advance(to start: Int) {
        while boundaryIndex < boundaries.count && boundaries[boundaryIndex] <= start { boundaryIndex += 1 }
        while ordinaryIndex < ordinary.count && ordinary[ordinaryIndex] <= start { ordinaryIndex += 1 }
        while noBreakIndex < noBreakEnds.count && noBreakEnds[noBreakIndex] <= start { noBreakIndex += 1 }
        while hardIndex < hardEnds.count && hardEnds[hardIndex] <= start { hardIndex += 1 }
    }
    /// The line's length from `start` in `room`. No opportunities (an
    /// infinite offer): CoreText's own break. A zero-width offer keeps
    /// CoreText's degenerate breaking, as the region worker does, a `normal`
    /// word kept whole. `offset` is the line's horizontal origin from the
    /// paragraph start for tab stops (`CTTypesetter*WithOffset`). When
    /// `skipSoftHyphens` is set (TextKit 2 after `hyphenated` found no fitting
    /// hyphen break), unfitting U+00AD opportunities are skipped in favor of
    /// earlier ordinary boundaries, no-break-space breaks, or cluster breaks.
    package func suggest(_ typesetter: CTTypesetter, start: Int, room: Double, offerWidth: CGFloat, breakWord: Bool,
                         length: Int, text: NSString, offset: Double = 0, skipSoftHyphens: Bool = false) -> Int {
        guard !boundaries.isEmpty else {
            return offset != 0 ? CTTypesetterSuggestLineBreakWithOffset(typesetter, start, room, offset)
                               : CTTypesetterSuggestLineBreak(typesetter, start, room)
        }
        if offerWidth <= 0 {
            var count = offset != 0 ? CTTypesetterSuggestLineBreakWithOffset(typesetter, start, room, offset)
                                    : CTTypesetterSuggestLineBreak(typesetter, start, room)
            if !breakWord {
                var i = boundaryIndex
                while i < boundaries.count && boundaries[i] < start + count { i += 1 }
                if i < boundaries.count { count = boundaries[i] - start }
            }
            return count
        }
        // A forced break ends the line wherever the room is.
        let hard = (hardIndex < hardEnds.count ? hardEnds[hardIndex] : length) - start
        let fitted = fit(typesetter, start: start, room: room, hard: hard, text: text, offset: offset)
        // UILabel keeps a whole word on its own line before using a syllable
        // break inside it. Authored soft hyphens remain ordinary opportunities.
        if !ordinary.isEmpty {
            var i = ordinaryIndex
            while i < ordinary.count && ordinary[i] - start <= hard && ordinaryContent[i] <= start + fitted { i += 1 }
            if i > ordinaryIndex { return ordinary[i - 1] - start }
        }
        if skipSoftHyphens {
            var best = -1
            var i = boundaryIndex
            while i < boundaries.count && boundaries[i] - start <= hard && contentEnds[i] <= start + fitted {
                let boundary = boundaries[i]
                if boundary >= length || text.character(at: boundary - 1) != 0xAD { best = boundary }
                i += 1
            }
            if best > start { return best - start }
            // TextKit 2 breaks a word too wide for its line after its last run
            // of no-break spaces that fits, before it breaks between clusters.
            if noBreakIndex < noBreakEnds.count {
                var j = noBreakIndex
                while j < noBreakEnds.count && noBreakEnds[j] - start <= hard && noBreakContent[j] <= start + fitted { j += 1 }
                if j > noBreakIndex { return noBreakEnds[j - 1] - start }
            }
            if !breakWord {
                var j = boundaryIndex
                while j < boundaries.count && boundaries[j] - start <= hard
                      && boundaries[j] < length && text.character(at: boundaries[j] - 1) == 0xAD { j += 1 }
                if j < boundaries.count { return min(boundaries[j] - start, hard) }
            }
            if fitted > 0 { return fitted }
            return start < text.length ? text.rangeOfComposedCharacterSequence(at: start).length : 0
        }
        return TextEngine.cssBreak(start: start, fitted: fitted, hard: hard, boundaries: boundaries, contentEnds: contentEnds,
                                   from: boundaryIndex, breakWord: breakWord, text: text)
    }
    /// The next line's length from `start` in `room`, as `suggest`, where a
    /// soft hyphen's break shows one, which must fit too (`fitSoftHyphen`).
    package mutating func next(_ typesetter: CTTypesetter, source: NSAttributedString, text: NSString, start: Int, room: Double,
                       offerWidth: CGFloat, breakWord: Bool, length: Int, insets: LineInsets = LineInsets()) -> Int {
        advance(to: start)
        let origin = textKit ? Double(insets.at(start).width) : 0
        // A Markdown editor's line holds the first cluster or box it shows,
        // after the fillers it starts with, however wide: its room is at
        // least that cluster's width rounded up to a whole point
        // (`MarkdownEditing.leastLineWidth`, `TextAreaContainer`).
        var room = room
        if textKit {
            var shown = start
            while shown < length, Self.filler(text.character(at: shown)) { shown += 1 }
            if shown < length, !TextEngine.forcedBreak(text.character(at: shown)) {
                let cluster = text.rangeOfComposedCharacterSequence(at: shown)
                let visible = CFRange(location: shown, length: NSMaxRange(cluster) - shown)
                let line = CTTypesetterCreateLine(typesetter, visible)
                room = max(room, CTLineGetTypographicBounds(line, nil, nil, nil).rounded(.up))
            }
        }
        let plan = self
        func suggest(_ room: Double) -> Int {
            plan.suggest(typesetter, start: start, room: room, offerWidth: offerWidth, breakWord: breakWord,
                         length: length, text: text, offset: origin, skipSoftHyphens: textKit)
        }
        let count: Int
        if textKit {
            count = hyphenated(typesetter, source: source, text: text, start: start, room: room, length: length, offset: origin)
                ?? suggest(room)
        } else {
            count = TextEngine.fitSoftHyphen(start: start, count: suggest(room), room: room, boundaries: boundaries, source: source,
                                             typesetter: typesetter, length: length, retry: suggest)
        }
        let adjusted = TextEngine.breakBeforeRoom(typesetter, source: source, start: start, count: count, room: room, boundaries: boundaries[boundaryIndex...],
                                                  hard: hardIndex < hardEnds.count ? hardEnds[hardIndex] : length, insets: insets)
        return TextEngine.fitCloneEnd(typesetter, source: source, text: text, start: start, count: adjusted, room: room,
                                      offerWidth: offerWidth, breakWord: breakWord, length: length, insets: insets, retry: suggest)
    }

    /// Whether `ch` is a zero-width filler a Markdown editor draws for hidden
    /// source (MarkupHidden.swift), or one the source holds.
    static func filler(_ ch: unichar) -> Bool { ch == 0x200B || ch == 0x2060 }

    /// The clusters from `start` that fit `room`, no further than `hard`.
    /// TextKit 2 takes the zero-width ones after them too, fillers and soft
    /// hyphens, which CoreText leaves out at an exact fit (`**👨**`).
    private func fit(_ typesetter: CTTypesetter, start: Int, room: Double, hard: Int, text: NSString, offset: Double = 0) -> Int {
        let snapped = Self.snapRoom(room)
        let broken = offset != 0
            ? CTTypesetterSuggestClusterBreakWithOffset(typesetter, start, snapped, offset)
            : CTTypesetterSuggestClusterBreak(typesetter, start, snapped)
        var fitted = min(broken, hard)
        func zeroWidth(_ ch: unichar) -> Bool { Self.filler(ch) || ch == 0xAD }
        if textKit { while fitted < hard, zeroWidth(text.character(at: start + fitted)) { fitted += 1 } }
        assert(fitted >= 0 && fitted <= hard)
        return fitted
    }

    /// TextKit 2's line whose last word holds a soft hyphen and does not fit:
    /// once the line reaches a soft hyphen in that word, it breaks at the last
    /// soft hyphen or hyphenator point past that soft hyphen (in the current
    /// locale) that fits with its hyphen, before any earlier opportunity. Nil
    /// when the line has not reached a soft hyphen in the overflowing word or
    /// when none fits with a hyphen.
    private func hyphenated(_ typesetter: CTTypesetter, source: NSAttributedString, text: NSString,
                            start: Int, room: Double, length: Int, offset: Double = 0) -> Int? {
        guard textKit, !softHyphens.isEmpty, room.isFinite, room > 0 else { return nil }
        let hard = hardIndex < hardEnds.count ? hardEnds[hardIndex] : length
        let fitted = start + fit(typesetter, start: start, room: room, hard: hard - start, text: text, offset: offset)
        guard fitted < hard else { return nil }
        // The overflowing word lies between the opportunities around
        // `fitted` that are no soft hyphen's.
        func ordinary(_ end: Int) -> Bool { text.character(at: end - 1) != 0xAD }
        var i = boundaryIndex, wordStart = start, wordEnd = hard
        while i < boundaries.count, boundaries[i] <= fitted { if ordinary(boundaries[i]) { wordStart = boundaries[i] }; i += 1 }
        while i < boundaries.count, boundaries[i] < hard, !ordinary(boundaries[i]) { i += 1 }
        if i < boundaries.count { wordEnd = min(boundaries[i], hard) }
        var first = 0, last = softHyphens.count
        while first < last { let middle = (first + last) / 2; if softHyphens[middle] < wordStart { first = middle + 1 } else { last = middle } }
        guard first < softHyphens.count, softHyphens[first] < wordEnd else { return nil }
        var points = softHyphens[first...].prefix { $0 < fitted }.map { $0 + 1 }
        // TextKit 2 hyphenates the word only when the line reaches one of its
        // soft hyphens, and never before the last soft hyphen the line holds.
        guard let floor = points.last else { return nil }
        let locale = CFLocaleCopyCurrent()
        if CFStringIsHyphenationAvailableForLocale(locale) {
            var before = min(fitted + 1, wordEnd)
            // Each point comes before the last, so the word bounds the loop.
            for _ in wordStart..<wordEnd {
                let point = CFStringGetHyphenationLocationBeforeIndex(text, before, CFRange(location: wordStart, length: wordEnd - wordStart), 0, locale, nil)
                guard point != kCFNotFound, point > floor, point < before else { break }
                points.append(point)
                before = point
            }
        }
        for end in Set(points).sorted(by: >) where end > start && end <= fitted {
            let range = CFRange(location: start, length: end - start)
            let line = offset != 0 ? CTTypesetterCreateLineWithOffset(typesetter, range, offset) : CTTypesetterCreateLine(typesetter, range)
            let width: Double
            if text.character(at: end - 1) == 0xAD {
                width = CTLineGetTypographicBounds(TextEngine.inkedSoftHyphen(line, source: source, range: range, offset: offset), nil, nil, nil)
            } else {
                let hyphen = NSAttributedString(string: "-", attributes: source.attributes(at: end - 1, effectiveRange: nil))
                width = CTLineGetTypographicBounds(line, nil, nil, nil)
                    + CTLineGetTypographicBounds(CTLineCreateWithAttributedString(hyphen), nil, nil, nil)
            }
            if width <= room { return end - start }
        }
        return nil
    }

    /// CSS `text-wrap-style: balance` (LLP 1001 §6) as Blink does it
    /// (`exact_textflow`'s balance): the lengths of the lines before the first
    /// forced break, when those are two to six at `limit` and none overflows.
    /// They break where Blink's scorer puts them; where it gives nothing and
    /// the text has no forced break, at its bisection's width
    /// (`TextEngine.balancedLimit`); nil keeps the greedy lines. `widest` is
    /// those lines' widest broken greedily, measured on the lines the layout
    /// draws, which is still the box's measure: balancing moves breaks, never
    /// the box. `fontSize` is the paragraph's own. Call before the layout
    /// advances this plan; `next` is the layout's own break, `line` the line
    /// it draws of a range, and `removed` the trailing spaces it leaves out
    /// of a line's width, given the line's room.
    ///
    /// A balanced line stays in the box. Blink's scorer leaves a box's end
    /// room out of the line that ends at it (`scored`), and Chrome breaks
    /// there whatever fits; scored lines of which one would overflow are not
    /// taken.
    package func balance(_ limit: Double, length: Int, fontSize: CGFloat, justified: Bool, insets: LineInsets,
                 line: (CFRange, LineInsets) -> CTLine, removed: (CTLine, CGFloat) -> CGFloat,
                 next: (inout LineBreakPlan, Int, Double, LineInsets) -> Int,
                 typesetter: CTTypesetter, source: NSAttributedString) -> (counts: [Int], widest: CGFloat)? {
        let until = hardEnds.first ?? length, ends = Set(chosen.boundaries)
        func inset(_ start: Int, _ active: LineInsets) -> Double { Double(active.at(start).width) }
        // What the line of `count` from `start` takes of its `room`: Core
        // Text's own line, its rooms kerned in logical order, where a room
        // kerned on a space hangs with the space, minus any space-led start
        // room moved onto the next line.
        func taken(_ start: Int, _ count: Int, _ room: Double, _ active: LineInsets) -> CGFloat {
            let range = CFRangeMake(start, count)
            let own = TextEngine.inkedSoftHyphen(CTTypesetterCreateLine(typesetter, range), source: source, range: range)
            let movedOut = active.movedSpaceStart(endingAt: start + count, from: start)?.room ?? 0
            let ce = active.cloneEnd(endingAt: start + count, text: source.string as NSString, length: length)
            return CGFloat(CTLineGetTypographicBounds(own, nil, nil, nil)) - removed(own, CGFloat(room)) - movedOut + ce
        }
        // The greedy lines' lengths at `limit`, with their widths' sum, or
        // nil for more than six or one that overflows its room.
        func greedy(_ limit: Double) -> (counts: [Int], total: CGFloat, insets: LineInsets)? {
            var plan = self, active = insets, start = 0, counts: [Int] = [], total: CGFloat = 0
            while start < until {
                guard counts.count < TextEngine.balanceMaxLines else { return nil }
                let room = limit - inset(start, active)
                var count = next(&plan, start, room, active)
                if count <= 0 { count = length - start }
                let end = start + count
                active.moveSpaceStartIfNeeded(typesetter: typesetter, start: start, end: end, length: length, room: room, force: false)
                let content = taken(start, count, room, active)
                // A word wider than its room, or one broken inside (`break-word`, at an emergency hyphen too).
                if content > CGFloat(room) + 1.0 / 64 || (end < until && !ends.contains(end)) { return nil }
                total += content + CGFloat(inset(start, active))
                counts.append(count); start = end
            }
            return (counts, total, active)
        }
        // Whether balanced lines of these lengths each fit the box (moving any
        // space-led start room onto the line after a balanced break).
        func fit(_ counts: [Int]) -> Bool {
            var active = insets, start = 0
            for (index, count) in counts.enumerated() {
                let end = start + count
                let room = limit - inset(start, active)
                if index + 1 < counts.count {
                    active.moveSpaceStartIfNeeded(typesetter: typesetter, start: start, end: end, length: length, room: room, force: true)
                }
                if taken(start, count, room, active) > CGFloat(room) + 1.0 / 64 { return false }
                start = end
            }
            return true
        }
        guard limit.isFinite, limit > 0, let lines = greedy(limit), lines.counts.count >= 2 else { return nil }
        // The greedy lines' widest, on the lines the layout draws: the
        // measure the paragraph has unbalanced. Those have a room kerned on
        // a hanging space beside a glyph (`placingRooms`), which `taken`
        // leaves out.
        var widest: CGFloat = 0, start = 0
        for count in lines.counts {
            let drawn = line(CFRangeMake(start, count), lines.insets), indent = CGFloat(inset(start, lines.insets))
            widest = max(widest, CGFloat(CTLineGetTypographicBounds(drawn, nil, nil, nil)) - removed(drawn, CGFloat(limit) - indent) + indent)
            start += count
        }
        if let counts = scored(limit, lines: lines.counts.count, until: until, fontSize: fontSize, justified: justified, insets: insets,
                               typesetter: typesetter, source: source), fit(counts) {
            return (counts, widest)
        }
        guard hardEnds.isEmpty,
              let room = TextEngine.balancedLimit(limit, count: lines.counts.count, total: Double(lines.total), fits: {
                  greedy($0).map { $0.counts.count <= lines.counts.count } ?? false
              }), let narrow = greedy(room), fit(narrow.counts) else { return nil }
        return (narrow.counts, widest)
    }

    /// The lengths of the `lines` lines Blink's scorer breaks the text before
    /// `until` into (`exact_text_balanced_breaks`), over this plan's
    /// opportunities, the emergency hyphens left out, and the typesetter's
    /// advances; nil where it gives nothing. A tab keeps it out, as in Blink.
    /// A room kerned after a line's last character is out of that line's
    /// end, as Blink's candidates leave a tag's inline size
    /// (`LineBreakCandidateContext::AppendLine`): a box's end room, and a
    /// later run's start room (`LineInsets.edgeStarts`), kerned on the
    /// character before the run. A line that starts with the run starts
    /// before its room. Where the run begins with the space the line breaks
    /// at, the next line starts after that space, and the room is in neither
    /// line, as in Blink.
    private func scored(_ limit: Double, lines: Int, until: Int, fontSize: CGFloat, justified: Bool, insets: LineInsets,
                        typesetter: CTTypesetter, source: NSAttributedString) -> [Int]? {
        guard insets.cloneSpans.isEmpty else { return nil }
        let text = source.string as NSString
        guard until > 0, text.range(of: "\t", range: NSRange(location: 0, length: until)).location == NSNotFound else { return nil }
        // Each UTF-16 unit's place from the start: its glyphs' advances, in logical order.
        var place = [CGFloat](repeating: 0, count: until + 1)
        for run in CTLineGetGlyphRuns(CTTypesetterCreateLine(typesetter, CFRangeMake(0, until))) as! [CTRun] {
            let count = CTRunGetGlyphCount(run)
            var advances = [CGSize](repeating: .zero, count: count), indices = [CFIndex](repeating: 0, count: count)
            CTRunGetAdvances(run, CFRangeMake(0, 0), &advances)
            CTRunGetStringIndices(run, CFRangeMake(0, 0), &indices)
            for (advance, index) in zip(advances, indices) where index < until { place[index + 1] += advance.width }
        }
        for i in 1...until { place[i] += place[i - 1] }
        var ends: [Float] = [], nexts: [Float] = [], hyphens: [UInt8] = [], offsets: [Int] = []
        var rest: Double?
        for (boundary, content) in zip(chosen.boundaries, chosen.contentEnds) where boundary <= until {
            var end = place[min(content, until)], next = place[boundary]
            if content > 0 { end -= source.attribute(.exactEdgeRoom, at: content - 1, effectiveRange: nil) as? CGFloat ?? 0 }
            let hyphenated = boundary < until && content == boundary && text.character(at: boundary - 1) == 0xAD
            if hyphenated {
                // The hyphen a break here shows, part of its line (`inkedSoftHyphen`).
                let range = CFRangeMake(boundary - 1, 1), plain = CTTypesetterCreateLine(typesetter, range)
                end += CGFloat(CTLineGetTypographicBounds(TextEngine.inkedSoftHyphen(plain, source: source, range: range), nil, nil, nil)
                               - CTLineGetTypographicBounds(plain, nil, nil, nil))
            }
            if boundary < until {
                // The start room of a run that begins here, which the line that starts here starts before.
                let room = insets.edgeStarts[boundary] ?? 0
                next -= room
                // The rest of the inset is the same at every break: a list item's indent.
                rest = Double(insets.at(boundary).width - room)
            }
            ends.append(Float(end)); nexts.append(Float(next)); hyphens.append(hyphenated ? 1 : 0); offsets.append(boundary)
        }
        guard offsets.last == until, let rest else { return nil }
        var breaks = [UInt32](repeating: 0, count: TextEngine.balanceMaxLines)
        let count = exact_text_balanced_breaks(Float(limit - rest), Float(Double(insets.at(0).width) - rest), Float(fontSize), justified ? 1 : 0,
                                               ends, nexts, hyphens, offsets.count, lines, &breaks, breaks.count)
        guard count > 0 else { return nil }
        var counts: [Int] = [], start = 0
        for at in breaks.prefix(count) { counts.append(offsets[Int(at)] - start); start = offsets[Int(at)] }
        return counts + [until - start]
    }
}

extension TextEngine {
    /// The most lines `balance` balances; more break greedily, as in Chromium.
    package static let balanceMaxLines = 6
    /// `exact_textflow::balanced_width` over a paragraph's own breaker,
    /// Blink's bisection: the limit, within 1 pt of the narrowest, at which
    /// a paragraph of `count` greedy lines at `limit`, their widths summing to
    /// `total`, still `fits` (breaks into no more lines, none overflowing).
    /// The search runs in 1/64 pt (a browser layout unit) from 0.8 of the
    /// average line. nil for one line, more than `balanceMaxLines`, or no
    /// narrower limit that fits.
    package static func balancedLimit(_ limit: Double, count: Int, total: Double, fits: (Double) -> Bool) -> Double? {
        guard limit.isFinite, limit > 0, (2...balanceMaxLines).contains(count) else { return nil }
        let box = Int((limit * 64).rounded(.down))
        var lower = Int((Float(Int((max(0, total) * 64).rounded(.down)) / count) * 0.8).rounded()), upper = box
        while lower + 64 < upper {
            let middle = (upper + lower) / 2
            if fits(Double(middle) / 64) { upper = middle } else { lower = middle }
        }
        return upper < box ? Double(upper) / 64 : nil
    }
    /// Whether UTF-16 offset `i` in `source` owns an inline box edge (first-line
    /// indent, its run's start or end padding, an adjacent empty run's room, or
    /// a cloned break edge), so a U+200B there is not dropped as hanging space.
    package static func keepsZeroWidth(source: NSAttributedString, insets: LineInsets) -> (Int) -> Bool {
        let text = source.string as NSString
        return { i in
            assert(i >= 0 && i < text.length)
            if i == 0, insets.textIndent != 0 { return true }
            if insets.startRoom(at: i) != 0 { return true }
            let room = source.attribute(.exactEdgeRoom, at: i, effectiveRange: nil) as? CGFloat ?? 0
            if room - insets.startRoom(at: i + 1) != 0 { return true }
            return insets.cloneStart(at: i) != 0 || insets.cloneEnd(endingAt: i + 1, text: text, length: text.length) != 0
        }
    }
    /// Each opportunity's content end, and the ends of the forced breaks
    /// (CR LF one), in one forward pass. A boundary's own forced break is no
    /// content, and the spaces before it hang (CSS Text 3 §4.1.3): U+0020,
    /// tabs and the other space separators; no-break spaces do not, but for
    /// U+00A0 where `noBreakSpaceHangs` (TextKit 2's lines). U+200B hangs
    /// only when it owns no inline box edge (`keepsZeroWidth`).
    package static func breakEnds(_ text: NSString, boundaries: [Int], length: Int,
                                  keepsZeroWidth: (Int) -> Bool = { _ in false }, noBreakSpaceHangs: Bool = false) -> ([Int], [Int]) {
        func hangs(_ i: Int, _ ch: unichar) -> Bool {
            hangingSpace(ch) || (ch == 0x200B && !keepsZeroWidth(i)) || (noBreakSpaceHangs && ch == 0xA0)
        }
        // runStart[e]: where the spaces and tabs ending at e begin.
        var runStart = [Int](repeating: 0, count: length + 1)
        var hard: [Int] = []
        var i = 0
        while i < length {
            let ch = text.character(at: i)
            runStart[i + 1] = hangs(i, ch) ? runStart[i] : i + 1
            if ch == 13, i + 1 < length, text.character(at: i + 1) == 10 {
                runStart[i + 2] = i + 2; hard.append(i + 2); i += 2; continue
            }
            if forcedBreak(ch) { hard.append(i + 1) }
            i += 1
        }
        let content = boundaries.map { boundary -> Int in
            var end = min(boundary, length)
            if end > 0, forcedBreak(text.character(at: end - 1)) {
                end -= end >= 2 && text.character(at: end - 1) == 10 && text.character(at: end - 2) == 13 ? 2 : 1
            }
            return runStart[end]
        }
        return (content, hard)
    }
    /// A space that hangs at a line's end: U+0020, a tab, or another Unicode
    /// space separator (Zs) that is not a no-break space (U+00A0, U+2007, U+202F).
    package static func hangingSpace(_ ch: unichar) -> Bool {
        ch == 0x20 || ch == 0x09 || ch == 0x1680 || (0x2000...0x200A).contains(ch) && ch != 0x2007 || ch == 0x205F || ch == 0x3000
    }
    package static func forcedBreak(_ ch: unichar) -> Bool {
        ch == 10 || ch == 13 || ch == 0x0B || ch == 0x0C || ch == 0x85 || ch == 0x2028 || ch == 0x2029
    }
    /// Whether `ch` starts a new TextKit / Cocoa paragraph (`NSString.getParagraphStart`:
    /// LF, CR, and U+2029 Paragraph Separator, with CRLF as one break).
    package static func paragraphBreak(_ ch: unichar) -> Bool {
        ch == 0x0A || ch == 0x0D || ch == 0x2029
    }

    /// CSS's choice of where a line ends, `fitted` the most clusters that fit
    /// from `start` (no further than the next forced break, `hard`): the last
    /// opportunity whose content fits; else the first opportunity, letting
    /// the word overflow (`normal`), or inside it at `fitted` (`break-word`).
    package static func cssBreak(start: Int, fitted: Int, hard: Int, boundaries: [Int], contentEnds: [Int],
                         from: Int, breakWord: Bool, text: NSString) -> Int {
        var i = from
        while i < boundaries.count && boundaries[i] <= start { i += 1 }
        let first = i
        while i < boundaries.count && boundaries[i] - start <= hard && contentEnds[i] <= start + fitted { i += 1 }
        if i > first { return boundaries[i - 1] - start }
        if !breakWord, first < boundaries.count { return min(boundaries[first] - start, hard) }
        if fitted > 0 { return fitted }
        return start < text.length ? text.rangeOfComposedCharacterSequence(at: start).length : 0
    }

    /// A break at a soft hyphen shows one, which must fit too, as in Chrome
    /// (CoreText counts the invisible SHY as nothing). When it does not, an
    /// earlier opportunity, which shows no hyphen, takes the original room;
    /// only the first opportunity falls back to `retry` with the hyphen's
    /// advance taken from the room (a break inside it, or its overflow).
    /// TextKit 2 handles soft hyphens in `LineBreakPlan.hyphenated` and skips
    /// unfitting U+00AD boundaries rather than drawing an overflowing hyphen.
    package static func fitSoftHyphen(start: Int, count: Int, room: Double, boundaries: [Int], source: NSAttributedString,
                              typesetter: CTTypesetter, length: Int, retry: (Double) -> Int) -> Int {
        var count = count
        let text = source.string as NSString
        while count > 0, start + count < length, room.isFinite, text.character(at: start + count - 1) == 0xAD {
            let plain = CTTypesetterCreateLine(typesetter, CFRangeMake(start, count))
            let ink = CTLineGetTypographicBounds(inkedSoftHyphen(plain, source: source, range: CFRangeMake(start, count)), nil, nil, nil)
            if ink <= room { break }
            var lo = 0, hi = boundaries.count
            while lo < hi { let mid = (lo + hi) / 2; if boundaries[mid] < start + count { lo = mid + 1 } else { hi = mid } }
            if lo > 0, boundaries[lo - 1] > start { count = boundaries[lo - 1] - start; continue }
            return retry(room - (ink - CTLineGetTypographicBounds(plain, nil, nil, nil)))
        }
        return count
    }

    /// Min-content's pieces of `value`: the text between UAX #14 line-break
    /// opportunities, their hanging spaces dropped (`normal` and `break-word`
    /// alike: CSS counts no break-word break toward min-content).
    package func unbreakablePieces(_ value: String) -> [String] {
        Self.pieces(value as NSString, boundaries: lineBoundaries(value as NSString, length: (value as NSString).length))
    }
    /// The same from a worker.
    package static func unbreakablePieces(_ value: String) -> [String] {
        let text = value as NSString
        return pieces(text, boundaries: lineBreaks(text, length: text.length))
    }
    /// A native face's min-content run, using its own control to measure
    /// each candidate so the title/subtitle fonts and chrome stay the OS's.
    package static func widestButtonRun(_ value: String?, whiteSpace: String?, measure: (String) -> CGFloat) -> String? {
        guard let value else { return nil }
        if whiteSpace == "nowrap" || whiteSpace == "pre" { return value }
        var widest = "", width: CGFloat = -1
        for run in unbreakablePieces(value) {
            let next = measure(run)
            if next > width { widest = run; width = next }
        }
        return widest
    }
    /// Where a line may end, as UTF16 offsets, the last being `length`:
    /// TextKit 2's for a Markdown text area (`textKit`), else Chrome's, the walker's.
    package func lineBoundaries(_ text: NSString, length: Int, textKit: Bool = false) -> [Int] {
        textKit ? Self.textKitLineBreaks(text, length: length) : Self.lineBreaks(text, length: length)
    }
    /// Where TextKit 2 may end a line, as UTF16 offsets, the last being
    /// `length`: UAX #14 as CFStringTokenizer gives it, which, unlike Chrome's
    /// (`lineBreaks`), breaks after a `/` before a letter. Fitted as CSS fits
    /// (`cssBreak`: spaces and U+200B hang, `break-word`), with TextKit 2's
    /// own rules (`LineBreakPlan.prepare`'s `textKit`), they give TextKit 2's
    /// lines.
    package static func textKitLineBreaks(_ text: NSString, length: Int) -> [Int] {
        guard length > 0 else { return [0] }
        let tokenizer = CFStringTokenizerCreate(nil, text, CFRange(location: 0, length: length), kCFStringTokenizerUnitLineBreak, nil)
        var boundaries: [Int] = []
        while CFStringTokenizerAdvanceToNextToken(tokenizer).rawValue != 0 {
            let token = CFStringTokenizerGetCurrentTokenRange(tokenizer)
            if token.location + token.length > (boundaries.last ?? 0) { boundaries.append(token.location + token.length) }
        }
        if boundaries.last != length { boundaries.append(length) }
        return boundaries
    }
    /// Where a line may end, as UTF16 offsets, the last being `length`: the
    /// shared walker's opportunities (`exact_text_line_breaks`), Chrome's, with
    /// CFStringTokenizer's dictionary words inside Thai, Lao, Khmer and Myanmar
    /// runs (TextFlowSource.complexWords). Any thread.
    package static func lineBreaks(_ text: NSString, length: Int) -> [Int] {
        guard length > 0 else { return [0] }
        let string = text as String
        let words = TextFlowSource.complexWords(string)
        var ends = [UInt32](repeating: 0, count: length + 1)
        let count = Array(string.utf8).withUnsafeBufferPointer { bytes in
            words.withUnsafeBufferPointer { words in
                ends.withUnsafeMutableBufferPointer { out in
                    exact_text_line_breaks(bytes.baseAddress, bytes.count, words.baseAddress, words.count, out.baseAddress, out.count)
                }
            }
        }
        var boundaries = ends.prefix(min(count, ends.count)).map { Int($0) }.filter { $0 > 0 && $0 <= length }
        if boundaries.last != length { boundaries.append(length) }
        return boundaries
    }
    package static func pieces(_ text: NSString, boundaries: [Int]) -> [String] {
        pieceRanges(text, boundaries: boundaries).map { piece in
            let s = text.substring(with: piece.range)
            return piece.hyphenated ? String(s.dropLast()) + "-" : s
        }
    }
    /// The pieces as UTF-16 ranges of `text`. A piece is `hyphenated` when it
    /// breaks right after a soft hyphen, which then shows as a hyphen
    /// (CSS Text 3 §5.3) and counts toward the piece's width. A trailing
    /// U+200B is trimmed only when it sits after a hanging space following
    /// content and carries no inline box edge of its own (`keepsZeroWidth`),
    /// so an inline span whose text is U+200B keeps its padding in min-content.
    package static func pieceRanges(_ text: NSString, boundaries: [Int],
                                    keepsZeroWidth: (Int) -> Bool = { _ in false }) -> [(range: NSRange, hyphenated: Bool)] {
        guard text.length > 0 else { return [] }
        func trims(_ ch: unichar) -> Bool { hangingSpace(ch) || forcedBreak(ch) }
        var pieces: [(range: NSRange, hyphenated: Bool)] = []
        var start = 0
        for end in boundaries where end > start {
            var trimmed = end
            while trimmed > start, trims(text.character(at: trimmed - 1)) { trimmed -= 1 }
            if trimmed > start, text.character(at: trimmed - 1) == 0x200B {
                // Step past trailing U+200B only to trim a hanging space before
                // it when content precedes that space and none of the trimmed
                // units owns inline box edges.
                var z = trimmed
                while z > start, text.character(at: z - 1) == 0x200B, !keepsZeroWidth(z - 1) { z -= 1 }
                if z < trimmed, z > start,
                   hangingSpace(text.character(at: z - 1)), !keepsZeroWidth(z - 1) {
                    var w = z
                    while w > start, hangingSpace(text.character(at: w - 1)), !keepsZeroWidth(w - 1) { w -= 1 }
                    if w > start { trimmed = w }
                }
            }
            var lead = start
            while lead < trimmed, trims(text.character(at: lead)) { lead += 1 }
            if trimmed > lead {
                pieces.append((NSRange(location: lead, length: trimmed - lead), trimmed == end && text.character(at: end - 1) == 0xAD))
            }
            start = end
        }
        return pieces
    }
    /// Min-content's pieces of a paragraph: `pieceRanges` over the runs'
    /// joined `text`, from `boundaries` taken over the whole of it, so a run's
    /// end inside a word is no break (CSS Text 3, "Line Breaking Details").
    /// A hung run (a list marker) is no piece and ends the pieces before it.
    /// Each piece carries its run's indent, plus `continuationIndent` after
    /// the first piece of its paragraph (matching `LineInsets`).
    package static func paragraphPieces(_ text: NSString, runs: [Run], boundaries: [Int],
                                        keepsZeroWidth: (Int) -> Bool = { _ in false }) -> [(range: NSRange, hyphenated: Bool, indent: CGFloat)] {
        var pieces: [(range: NSRange, hyphenated: Bool, indent: CGFloat)] = []
        var starts: [(at: Int, indent: CGFloat, continuationIndent: CGFloat)] = []
        var spanStart = 0, offset = 0, next = 0, run = 0
        var prevEnd: Int? = nil
        func hasBreak(from start: Int, to end: Int) -> Bool {
            var i = start
            while i < end {
                if paragraphBreak(text.character(at: i)) { return true }
                i += 1
            }
            return false
        }
        func flush(_ end: Int) {
            guard end > spanStart else { return }
            while next < boundaries.count, boundaries[next] <= spanStart { next += 1 }
            var inside: [Int] = []
            while next < boundaries.count, boundaries[next] < end { inside.append(boundaries[next] - spanStart); next += 1 }
            inside.append(end - spanStart)
            let span = text.substring(with: NSRange(location: spanStart, length: end - spanStart)) as NSString
            for piece in pieceRanges(span, boundaries: inside, keepsZeroWidth: { keepsZeroWidth(spanStart + $0) }) {
                let at = spanStart + piece.range.location
                while run + 1 < starts.count, starts[run + 1].at <= at { run += 1 }
                assert(run < starts.count)
                let firstInParagraph = prevEnd.map { hasBreak(from: $0, to: at) } ?? true
                let indent = starts[run].indent + (firstInParagraph ? 0 : starts[run].continuationIndent)
                pieces.append((NSRange(location: at, length: piece.range.length), piece.hyphenated, indent))
                prevEnd = at + piece.range.length
            }
        }
        for r in runs {
            let end = offset + (r.text as NSString).length
            if r.hang {
                flush(offset)
                spanStart = end
            } else {
                starts.append((offset, r.indent, r.continuationIndent))
            }
            offset = end
        }
        flush(offset)
        return pieces
    }

    /// Min-content width under `overflow-wrap: anywhere` (CSS Text 3 §5.5):
    /// the widest grapheme plus any cloned box-decoration insets and its
    /// paragraph head inset (including list or task continuation indents).
    package static func minContentAnywhereWidth(_ spec: Spec, source: NSAttributedString) -> CGFloat {
        let value = source.string as NSString
        let insets = LineInsets(spec, source: source)
        var widest: CGFloat = 0
        var start = 0
        while start < value.length {
            let range = value.rangeOfComposedCharacterSequence(at: start)
            start = NSMaxRange(range)
            let first = value.character(at: range.location)
            let indent = (range.location == 0 ? spec.firstLineIndent
                          : (insets.edgeStarts[range.location] ?? 0) + (insets.spaceEdgeStarts[range.location]?.room ?? 0))
                + insets.headInset(at: range.location)
            if forcedBreak(first) {
                // No advance, and no break before it (UAX #14 LB6): it starts
                // a line only at the text's start or after another forced
                // break, an empty line with that line's start edges. Its
                // run's end room counts, less the next run's start room, which
                // goes to the next line; a box it closes closes on its line,
                // so only the boxes that go on clone their end.
                let empty = range.location == 0 || forcedBreak(value.character(at: range.location - 1))
                let room = source.attribute(.exactEdgeRoom, at: range.location, effectiveRange: nil) as? CGFloat ?? 0
                let end = max(0, room - insets.startRoom(at: NSMaxRange(range))) + insets.cloneEnd(afterBreak: range, length: value.length)
                widest = max(widest, end + (empty ? insets.cloneStart(at: range.location) + indent : 0))
                continue
            }
            let extra = insets.cloneStart(at: range.location)
                + insets.cloneEnd(endingAt: NSMaxRange(range), text: value, length: value.length)
                + indent
            let nextIsBreak = start < value.length && forcedBreak(value.character(at: start))
            if range.length == 1, hangingSpace(first) {
                // The space hangs (CSS Text 3 §4.1.3) and the box edges beside it
                // do not: its run's end room counts, and the next run's start room
                // goes to the next line unless LB6 forbids breaking before a forced break.
                let room = source.attribute(.exactEdgeRoom, at: range.location, effectiveRange: nil) as? CGFloat ?? 0
                let leaves = nextIsBreak ? 0 : insets.startRoom(at: start)
                widest = max(widest, max(0, room - leaves) + extra)
                continue
            }
            let line = CTLineCreateWithAttributedString(source.attributedSubstring(from: range))
            let leaves = nextIsBreak ? 0 : breakRoom(endingAt: start, in: source)
            widest = max(widest, max(0, CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - leaves) + extra)
        }
        return CSSLineBox.layoutWidth(widest)
    }
}
