// A `text` inside a paragraph is an inline box whose padding, border and
// margin take room in the line beside its text (the kernel's
// `TextRun::edges`, LLP 1001; expo/exact#389), as a `<span>`'s do.
import Foundation
import CoreText
import CExact

/// Cloned inline-box break insets for one run (`TextRun::clone_edges`,
/// CSS Fragmentation 3 §5.1, LLP 1093 §5).
package struct InlineCloneEdges: Hashable, Sendable {
    package var start: CGFloat = 0
    package var end: CGFloat = 0
    package var joinStart: CGFloat = 0
    package var joinEnd: CGFloat = 0
    package var isEmpty: Bool { start == 0 && end == 0 && joinStart == 0 && joinEnd == 0 }
    package init(start: CGFloat = 0, end: CGFloat = 0, joinStart: CGFloat = 0, joinEnd: CGFloat = 0) {
        self.start = start; self.end = end; self.joinStart = joinStart; self.joinEnd = joinEnd
    }
    package init(_ r: ExactTextRun) {
        start = CGFloat(r.clone_start); end = CGFloat(r.clone_end)
        joinStart = CGFloat(r.join_start); joinEnd = CGFloat(r.join_end)
    }
}

/// Per-run cloned border-box reach for one enclosing inline box
/// (`NodeRef::inline_clone_reach_at`, LLP 1093 §5).
package struct InlineCloneReach: Hashable, Sendable {
    package var box: UInt32
    package var start: CGFloat
    package var end: CGFloat
    package var joinStart: CGFloat
    package var joinEnd: CGFloat
    package init(box: UInt32, start: CGFloat, end: CGFloat, joinStart: CGFloat, joinEnd: CGFloat) {
        self.box = box; self.start = start; self.end = end; self.joinStart = joinStart; self.joinEnd = joinEnd
    }
    package static func parse(_ prop: String?) -> [InlineCloneReach] {
        guard let prop, !prop.isEmpty else { return [] }
        return prop.split(separator: ";").compactMap { item in
            let p = item.split(separator: " ")
            guard p.count == 5, let id = UInt32(p[0]),
                  let a = Float(p[1]), let b = Float(p[2]), let c = Float(p[3]), let d = Float(p[4]) else { return nil }
            return InlineCloneReach(box: id, start: CGFloat(a), end: CGFloat(b), joinStart: CGFloat(c), joinEnd: CGFloat(d))
        }
    }
}

/// One run's UTF-16 range and cloned break insets within a paragraph.
package struct CloneSpanEntry: Hashable, Sendable {
    package let index: Int
    package let range: NSRange
    package let edges: InlineCloneEdges
}

extension NSAttributedString.Key {
    /// The inline boxes' room kerned after this character (`Run.inlineEnd`
    /// of its run, `inlineStart` of the next): no glyph's ink, so no
    /// background but its own boxes' reaches into it.
    package static let exactEdgeRoom = NSAttributedString.Key("ExactInlineEdgeRoom")
    /// The next run's start room kerned after this character, which is no
    /// white space: where a line breaks after it, that room goes to the next
    /// line with the run's text, as Chrome keeps a `<span>`'s padding with
    /// its text, and this line does not count it.
    package static let exactBreakRoom = NSAttributedString.Key("ExactInlineBreakRoom")
}

extension TextEngine {
    /// The room inline boxes take beside their text (`Run.inlineStart`,
    /// `inlineEnd`), as Core Text's kern after a glyph: a run's end after its
    /// last character, its start after the character before it. The first
    /// run's start has none before it and is the first line's indent
    /// (`Spec.firstLineIndent`); a line that starts with a later run starts
    /// with its start (`LineInsets.edgeStarts`), which the line before does
    /// not count (a space hangs; any other character's `exactBreakRoom`).
    /// Each run with room is marked as its own (`InlineRoomRun`), its boxes
    /// right to left under `rtl`, for each line to place it
    /// (`placingRooms`).
    package static func kernInlineEdges(_ s: NSMutableAttributedString, runs: [Run], rtl: Bool) {
        guard runs.contains(where: { $0.inlineStart != 0 || $0.inlineEnd != 0 || !$0.cloneEdges.isEmpty }) else { return }
        kernInlineEdges(s, runs: runs.map { (text: $0.text, start: $0.inlineStart, end: $0.inlineEnd, clone: $0.cloneEdges) }, rtl: rtl)
    }

    /// Each run's text and its room before and after it, as `Run`'s.
    package static func kernInlineEdges(_ s: NSMutableAttributedString, runs: [(text: String, start: CGFloat, end: CGFloat)], rtl: Bool) {
        kernInlineEdges(s, runs: runs.map { ($0.text, $0.start, $0.end, InlineCloneEdges()) }, rtl: rtl)
    }

    /// Each run's text, its edge room, and its cloned break insets.
    package static func kernInlineEdges(_ s: NSMutableAttributedString, runs: [(text: String, start: CGFloat, end: CGFloat, clone: InlineCloneEdges)], rtl: Bool) {
        guard runs.contains(where: { $0.start != 0 || $0.end != 0 || !$0.clone.isEmpty }) else { return }
        let text = s.string as NSString
        func add(_ room: CGFloat, before end: Int, breaks: Bool) {
            guard room != 0, end > 0 else { return }
            let range = text.rangeOfComposedCharacterSequence(at: end - 1)
            func more(_ key: NSAttributedString.Key) {
                let had = (s.attribute(key, at: range.location, effectiveRange: nil) as? CGFloat) ?? 0
                s.addAttribute(key, value: had + room, range: range)
            }
            more(.kern); more(.exactEdgeRoom)
            if breaks, let scalar = Unicode.Scalar(text.character(at: end - 1)), !scalar.properties.isWhitespace {
                more(.exactBreakRoom)
            }
        }
        var offset = 0
        for (index, r) in runs.enumerated() {
            let length = r.text.utf16.count
            add(r.start, before: offset, breaks: true)
            add(r.end, before: offset + length, breaks: false)
            if length > 0, r.start != 0 || r.end != 0 || !r.clone.isEmpty {
                let range = NSRange(location: offset, length: length)
                s.addAttribute(.exactRoomRun, value: InlineRoomRun(index: index, range: range, start: r.start, end: r.end, rtl: rtl, clone: r.clone, sourceLength: text.length), range: range)
            }
            offset += length
        }
    }

    /// The start room a line ending at `end` leaves to the next line
    /// (`exactBreakRoom`), which its width does not count.
    package static func breakRoom(endingAt end: Int, in source: NSAttributedString) -> CGFloat {
        guard end > 0, end < source.length else { return 0 }
        return source.attribute(.exactBreakRoom, at: end - 1, effectiveRange: nil) as? CGFloat ?? 0
    }

    /// The line from `start` taken on to the first opportunity past `count`
    /// that ends right before a run with a start room after a character that
    /// is no white space (between two CJK characters), or right after the
    /// leading hanging spaces of a space-led run whose start room was kerned on
    /// the character before them, where the line fits without that room, which
    /// goes to the next line as Chrome puts it. Core Text's own break counted
    /// the room on this line.
    package static func breakBeforeRoom(_ typesetter: CTTypesetter, source: NSAttributedString, start: Int, count: Int,
                                        room: Double, boundaries: ArraySlice<Int>, hard: Int, insets: LineInsets = LineInsets()) -> Int {
        guard source.length > 0, let b = boundaries.first(where: { $0 > start + count }), b <= hard else { return count }
        let snapped = LineBreakPlan.snapRoom(room)
        let leaves = breakRoom(endingAt: b, in: source)
        if leaves != 0 {
            let line = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: b - start))
            return CTLineGetTypographicBounds(line, nil, nil, nil) - Double(leaves) <= snapped ? b - start : count
        }
        if let spaceStart = insets.spaceEdgeStarts[b], spaceStart.offset > start {
            let line = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: b - start))
            let visible = CTLineGetTypographicBounds(line, nil, nil, nil)
                - CTLineGetTrailingWhitespaceWidth(line)
                - Double(spaceStart.room)
            return visible <= snapped ? b - start : count
        }
        return count
    }

    /// Shrink a broken line's candidate length when closing an open
    /// `box-decoration-break: clone` inline box makes the line exceed `room`
    /// (CSS Fragmentation 3 §5.1, LLP 1093 §5). Guarantees at least one
    /// unbreakable piece / cluster of forward progress.
    package static func fitCloneEnd(_ typesetter: CTTypesetter, source: NSAttributedString, text: NSString, start: Int, count: Int,
                                    room: Double, offerWidth: CGFloat, breakWord: Bool, length: Int,
                                    insets: LineInsets, retry: (Double) -> Int) -> Int {
        guard !insets.cloneSpans.isEmpty, room.isFinite, offerWidth > 0, count > 0 else { return count }
        let end = start + count
        let ce = Double(insets.cloneEnd(endingAt: end, text: text, length: length))
        guard ce > 0 else { return count }
        let line = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: count))
        let visible = CTLineGetTypographicBounds(line, nil, nil, nil)
            - CTLineGetTrailingWhitespaceWidth(line)
            - Double(breakRoom(endingAt: end, in: source))
        if visible + ce <= LineBreakPlan.snapRoom(room) { return count }
        let shrunk = retry(max(0, room - ce))
        if shrunk > 0, shrunk < count { return shrunk }
        if breakWord {
            let clusters = CTTypesetterSuggestClusterBreak(typesetter, start, max(0, room - ce))
            if clusters > 0, clusters < count { return clusters }
        }
        return count
    }
}

/// A run with no text, at UTF-16 `offset`: its attributes, which no
/// character carries, and the room kerned after its content edge on the
/// character before it (`Spec.roomPast`).
package struct EmptyRun {
    package let offset: Int
    package let attributes: [NSAttributedString.Key: Any]
    package let past: CGFloat
    package init(offset: Int, attributes: [NSAttributedString.Key: Any], past: CGFloat) {
        self.offset = offset; self.attributes = attributes; self.past = past
    }
}

extension Spec {
    /// For the run `index`, which has no text: the room kerned after its
    /// place on the character before it (`TextEngine.kernInlineEdges`), past
    /// its own start: its end, the room of the runs with no text after it,
    /// and the start of the run that follows them.
    package func roomPast(_ index: Int) -> CGFloat {
        Self.roomPast(runs.map { (text: $0.text, start: $0.inlineStart, end: $0.inlineEnd) }, index)
    }

    /// `roomPast` over each run's text and its start and end room, for a caller without a `Spec`.
    package static func roomPast(_ runs: [(text: String, start: CGFloat, end: CGFloat)], _ index: Int) -> CGFloat {
        var past = runs[index].end
        for r in runs.dropFirst(index + 1) {
            past += r.start
            guard r.text.isEmpty else { break }
            past += r.end
        }
        return past
    }

    /// Where the first line starts: `text-indent`, and the start edge of
    /// the inline boxes the first run is in, which nothing precedes to kern
    /// (`TextEngine.kernInlineEdges`).
    package var firstLineIndent: CGFloat { textIndent + (runs.first?.inlineStart ?? 0) }
}

extension LineInsets {
    /// The UTF-16 starts of the runs with an inline box's start room: a
    /// line starting there starts with it, as Chrome keeps a `<span>`'s
    /// padding with its text, while the line before leaves its kern out
    /// (a space hangs; `exactBreakRoom`). Elsewhere the kern is the room.
    /// A run that begins with hanging spaces (`spaceEdgeStarts`) keeps its
    /// start room on the previous line when it fits under greedy wrapping and
    /// moves it to the first character after those spaces otherwise (and always
    /// at a balanced break).
    package static func edgeStarts(_ runs: [Run]) -> [Int: CGFloat] {
        collectEdgeStarts(runs).starts
    }

    /// Each run's text and its room before it, as `Run`'s.
    package static func edgeStarts(_ runs: [(text: String, start: CGFloat)]) -> [Int: CGFloat] {
        collectEdgeStarts(runs).starts
    }

    package static func collectEdgeStarts(_ runs: [Run]) -> (starts: [Int: CGFloat], spaceStarts: [Int: SpaceEdgeStart]) {
        guard runs.dropFirst().contains(where: { $0.inlineStart != 0 }) else { return ([:], [:]) }
        return collectEdgeStarts(runs.map { (text: $0.text, start: $0.inlineStart) })
    }

    package static func collectEdgeStarts(_ runs: [(text: String, start: CGFloat)]) -> (starts: [Int: CGFloat], spaceStarts: [Int: SpaceEdgeStart]) {
        guard runs.dropFirst().contains(where: { $0.start != 0 }) else { return ([:], [:]) }
        let joined = runs.map(\.text).joined() as NSString
        let total = joined.length
        var starts: [Int: CGFloat] = [:], spaceStarts: [Int: SpaceEdgeStart] = [:], offset = 0
        for r in runs {
            if r.start != 0, offset > 0 {
                var after = offset
                while after < total, TextEngine.hangingSpace(joined.character(at: after)) { after += 1 }
                if after > offset, after < total {
                    let prev = spaceStarts[after]
                    spaceStarts[after] = SpaceEdgeStart(offset: prev?.offset ?? offset, room: (prev?.room ?? 0) + r.start)
                } else {
                    starts[offset, default: 0] += r.start
                }
            }
            offset += r.text.utf16.count
        }
        return (starts, spaceStarts)
    }

    package static func cloneSpans(_ runs: [Run]) -> [CloneSpanEntry] {
        guard runs.contains(where: { !$0.cloneEdges.isEmpty }) else { return [] }
        return cloneSpans(runs.map { ($0.text, $0.cloneEdges) })
    }

    package static func cloneSpans(_ runs: [(text: String, clone: InlineCloneEdges)]) -> [CloneSpanEntry] {
        guard runs.contains(where: { !$0.clone.isEmpty }) else { return [] }
        var out: [CloneSpanEntry] = [], offset = 0
        for (index, r) in runs.enumerated() {
            let len = r.text.utf16.count
            if len > 0, !r.clone.isEmpty {
                out.append(CloneSpanEntry(index: index, range: NSRange(location: offset, length: len), edges: r.clone))
            }
            offset += len
        }
        return out
    }

    /// Cloned start inset on a continuation line beginning at UTF-16 `location`.
    package func cloneStart(at location: Int) -> CGFloat {
        guard location > 0, !cloneSpans.isEmpty else { return 0 }
        for span in cloneSpans where span.range.location <= location && location < NSMaxRange(span.range) {
            return location == span.range.location ? span.edges.joinStart : span.edges.start
        }
        return 0
    }

    /// Cloned end inset on the line the forced break at UTF-16 `range` ends.
    /// Blink keeps the close tags after a forced break on its line, so at
    /// its run's end only the boxes that go on into the next run clone
    /// their end (`joinEnd`); its own run's end room is the kern on it.
    package func cloneEnd(afterBreak range: NSRange, length: Int) -> CGFloat {
        let end = NSMaxRange(range)
        guard end < length, !cloneSpans.isEmpty else { return 0 }
        for span in cloneSpans where NSLocationInRange(range.location, span.range) {
            return end >= NSMaxRange(span.range) ? span.edges.joinEnd : span.edges.end
        }
        return 0
    }

    /// Cloned end inset on a line ending at UTF-16 `end` (`< length`, or at a
    /// hard newline inside a cloned span).
    package func cloneEnd(endingAt end: Int, text: NSString, length: Int) -> CGFloat {
        guard end > 0, end < length, !cloneSpans.isEmpty else { return 0 }
        var breakEnd = end
        let last = text.character(at: end - 1)
        if last == 0x0A || last == 0x0D || last == 0x2028 || last == 0x2029 { breakEnd -= 1 }
        guard breakEnd > 0 else { return 0 }
        for span in cloneSpans where span.range.location < breakEnd && breakEnd <= NSMaxRange(span.range) {
            return breakEnd == NSMaxRange(span.range) ? span.edges.joinEnd : span.edges.end
        }
        return 0
    }
}
