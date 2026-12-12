// Source-backed TextKit 2 Markdown styling, shared by UIKit and AppKit.
// @ref LLP 1045 D1, D5, D11 — only attributes change; source and native selection
// stay intact. Hosts guard composition before entering this styler. A link's
// destination is hidden, as the web editor hides it, and so is the syntax of
// each block the selection does not touch (`MarkupHidden.swift`); the syntax
// of a block it touches is dimmed at full advance.
#if canImport(UIKit)
import UIKit
#else
import AppKit
#endif
import CoreText
import CExact
import ExactKit

final class MarkupEditor: NSObject, MarkdownEditing {
    private(set) var styling = false
    var applying = false
    /// The range whose blocks the last restyle outside a press showed (nil:
    /// none, the field had no focus), and that range as a press began: a
    /// restyle during the press, for a style or the focus, keeps it, so no
    /// syntax shows or hides under the pointer.
    private var lastReveal: NSRange?
    private(set) var frozenReveal: NSRange?
    private var carryingFrozen = false
    var pressing = false {
        didSet {
            guard pressing != oldValue else { return }
            frozenReveal = pressing ? lastReveal : nil
        }
    }
    func carryingFrozenReveal(through edit: FieldTextEdit, filtered: Bool, _ mutate: () -> Void) {
        if pressing, let frozen = frozenReveal {
            frozenReveal = carrySelection(frozen, through: edit, filtered: filtered)
        }
        let was = carryingFrozen
        carryingFrozen = true
        defer { carryingFrozen = was }
        mutate()
    }
    func restoreFrozenReveal(_ reveal: NSRange?) {
        if pressing { frozenReveal = reveal }
    }
    var bookmark: NSRange?
    var lastSelectionState: String?
    private(set) var plainAttributes: [NSAttributedString.Key: Any] = [:]
    /// Each line's base direction as drawn (LLP 1045 D11).
    private(set) var directions = MarkupDirections()
    /// The `paragraphDirs` the last restyle placed.
    var paragraphDirs: String { directions.said }
    /// The atoms the last restyle drew.
    private(set) var atoms = MarkdownAtoms()
    func direction(at location: Int) -> NSWritingDirection { directions.direction(at: location) }
    /// The words each undo and redo step of the field's undo manager returns
    /// to, one set a step (LLP 1045 D11), and the set an undo or redo gives
    /// back to the restyle after it.
    private var undoWords: [MarkupDirections.Words] = [], redoWords: [MarkupDirections.Words] = []
    private var wordsBack: MarkupDirections.Words?
    private weak var watched: UndoManager?
    private var observers: [NSObjectProtocol] = []
    /// What the last restyle drew, forgotten when anything else writes the
    /// storage: the look's key, the selection and the styler's answer.
    private var drawn: (look: Look.Key, selection: NSRange, wire: [String: [[Any]]])?
    private(set) weak var observedStorage: NSTextStorage?
    private var storageObserver: NSObjectProtocol?
    /// Cached `needsLineWidening` result for `observedStorage` at one width.
    var wideningCache: (line: CGFloat, available: CGFloat, needed: Bool)?

    deinit {
        forgetHistory()
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
    }

    struct Look {
        let font: (CGFloat, Int, Int, Bool) -> PlatformFont
        let size: CGFloat
        let weight: Int
        let family: Int
        let italic: Bool
        let lineHeight: CGFloat?
        var letterSpacing: CGFloat = 0
        let ink: PlatformColor
        /// The checkbox fill when checked: authored `accent-color`, else platform accent.
        #if canImport(UIKit)
        var accent: PlatformColor = .tintColor
        #else
        var accent: PlatformColor = .controlAccentColor
        #endif
        /// The device pixels a point its line boxes round to (`CSSLineBox`).
        var lineScale: CGFloat = 1
        /// The opacity of the platform's secondary label colour in the
        /// appearance the field draws in; the adapters read it there.
        var secondaryOpacity: CGFloat = 0.5
        /// The node's inline atoms (LLP 1045.000), and the appearance their pills draw for.
        var atoms = MarkdownAtoms()
        /// The app's base direction for each line, `paragraphDirs` (LLP 1045 D11).
        var paragraphDirs = ""
        /// The field's own direction is right to left: a line without a word takes it.
        var rtl = false
        /// Text alignment for plain-atom fields (natural for Markdown).
        var alignment: NSTextAlignment = .natural
        /// The field's node, whose app an atom's icon is read from.
        weak var node: NodeView?
    }

    /// The attributes plain typing takes, whatever the caret sits beside.
    func baseAttributes(_ look: Look) -> [NSAttributedString.Key: Any] {
        let paragraph = NSMutableParagraphStyle(), font = look.font(look.size, look.weight, look.family, look.italic)
        paragraph.alignment = look.alignment
        paragraph.setLineHeight(look.lineHeight, font: font, scale: look.lineScale)
        let tabInterval = TextEngine.tabInterval(font as CTFont, letterSpacing: look.letterSpacing)
        if tabInterval > 0 {
            paragraph.tabStops = []
            paragraph.defaultTabInterval = tabInterval
        }
        var attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: look.ink, .paragraphStyle: paragraph]
        if look.letterSpacing != 0 { attributes[.kern] = look.letterSpacing }
        return attributes
    }

    /// The base attributes in the direction of the line `caret` is on, as the
    /// last restyle drew it: an empty last line has no text of its own, and
    /// draws its caret and its placeholder by these.
    func typingAttributes(_ look: Look, caret: Int) -> [NSAttributedString.Key: Any] {
        var attributes = baseAttributes(look)
        let paragraph = (attributes[.paragraphStyle] as! NSParagraphStyle).mutableCopy() as! NSMutableParagraphStyle
        paragraph.baseWritingDirection = directions.direction(at: caret)
        attributes[.paragraphStyle] = paragraph
        return attributes
    }

    /// Remove all Markdown attributes when the authored row becomes `none`.
    func detach(_ storage: NSTextStorage) {
        styling = true; defer { styling = false }
        wideningCache = nil
        storage.setAttributes(plainAttributes, range: NSRange(location: 0, length: storage.length))
        wideningCache = nil
        drawn = nil
        forgetHistory()
    }

    /// Keep the words beside the field's undo manager, which holds nothing
    /// of ours: an action of ours in a step ends AppKit's typing coalescing,
    /// so that each keystroke becomes a step. A step's words are taken as its
    /// top-level group opens, before its first edit changes the text: the
    /// event's group of a typed, pasted, cut or dropped edit, of a
    /// composition's first marked text and, grouping by event, of a command;
    /// `setRangeText`'s own, which groups alone. An edit coalesced into an
    /// open step adds none.
    private func watch(_ manager: UndoManager?) {
        guard let manager, watched !== manager else { return }
        forgetHistory()
        watched = manager
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: .NSUndoManagerDidOpenUndoGroup, object: manager, queue: nil) { [weak self, weak manager] _ in
                guard let self, let manager, manager.groupingLevel == 1, !manager.isUndoing, !manager.isRedoing, self.directions.hasWords else { return }
                // The manager's history went (an app's value resets it): so do the steps' words.
                if !manager.canUndo { self.undoWords = [] }
                self.undoWords.append(self.directions.memory)
                self.redoWords = []
            },
            center.addObserver(forName: .NSUndoManagerWillUndoChange, object: manager, queue: nil) { [weak self] _ in self?.step(back: true) },
            center.addObserver(forName: .NSUndoManagerWillRedoChange, object: manager, queue: nil) { [weak self] _ in self?.step(back: false) },
        ]
    }

    /// Undo or redo of a step moves one set, as the manager moves one step:
    /// the words drawn now go to the opposite stack, and the step's come back
    /// with its source. A stack can hold fewer steps than the manager (the
    /// app's new words forgot the older ones' words); a step without a set
    /// carries its words.
    private func step(back: Bool) {
        guard directions.hasWords else { return }
        let words = back ? undoWords.popLast() : redoWords.popLast()
        if back { redoWords.append(directions.memory) } else { undoWords.append(directions.memory) }
        wordsBack = words
    }

    private func forgetHistory() {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
        watched = nil; observers = []
        undoWords = []; redoWords = []; wordsBack = nil
    }

    /// Restyle the source storage for its current selection (`focused` false
    /// hides every block's syntax while keeping `selection` for inline-atom
    /// styling); `undo` is the field's undo manager, whose steps keep its
    /// lines' words. `selectionMoved`: the call is for a moved selection, so
    /// when nothing else changed since the last restyle, only the blocks the
    /// move changes are rewritten. While `pressing` is true, syntax reveal
    /// stays frozen at the pre-press state. Returns whether metric-affecting
    /// syntax ranges (hidden marks or footnote size changes) changed relative
    /// to the prior restyle, or nil when no prior restyle of the same storage
    /// state is available.
    @discardableResult
    func restyle(_ storage: NSTextStorage, selection: NSRange, focused: Bool = true, look: Look, undo: UndoManager? = nil, selectionMoved: Bool = false) -> Bool? {
        guard !styling else { return nil }
        styling = true; defer { styling = false }
        let before = drawn
        drawn = nil
        var text = storage.string
        let length = storage.length
        // A press keeps the blocks shown that were shown as it began.
        let reveal: NSRange? = pressing ? frozenReveal : (focused && selection.location != NSNotFound ? selection : nil)
        var json: UnsafePointer<UInt8>? = nil
        var count = 0
        let revealStart: UInt32 = reveal.map { UInt32(clamping: min($0.location, length)) } ?? .max
        let revealEnd: UInt32 = reveal.map { UInt32(clamping: min(NSMaxRange($0), length)) } ?? .max
        let handle = text.withUTF8 { bytes in
            exact_markup_style(bytes.baseAddress, bytes.count, AtomHandle.of(look.atoms), revealStart, revealEnd, &json, &count)
        }
        defer { exact_markup_free(handle) }
        guard handle != 0, let json,
              let object = try? JSONSerialization.jsonObject(with: Data(bytes: json, count: count)) as? [String: [[Any]]] else { return nil }
        let base = baseAttributes(look)
        plainAttributes = base
        self.atoms = look.atoms
        // Each line's base direction (LLP 1045 D11): the most common one is
        // every paragraph's, in the base style; runs that differ follow the rows.
        watch(undo)
        let back = wordsBack
        wordsBack = nil
        let placed = directions.update(text: text, said: look.paragraphDirs, rtl: look.rtl, atoms: look.atoms, back: back) {
            MarkupCommands.auto(text, atoms: AtomHandle.of(look.atoms))
        }
        // The app's new words forget the steps', whatever else this restyle does.
        if placed { undoWords = []; redoWords = [] }
        let paragraph = (base[.paragraphStyle] as! NSParagraphStyle).mutableCopy() as! NSMutableParagraphStyle
        paragraph.baseWritingDirection = directions.base
        var directed = base
        directed[.paragraphStyle] = paragraph
        let key = look.key(base: base)
        let layoutChanged: Bool? = (observedStorage === storage && before != nil)
            ? !Self.sameMetricSyntax(before!.wire, object)
            : nil
        // A moved selection over the same text, look and words, with nothing
        // written to the storage since, rewrites only what the styler's two
        // answers disagree on, each range its own edit, so that TextKit lays
        // out those blocks again and no others. Document-wide changes fall
        // back to a single whole-storage edit.
        let whole = NSRange(location: 0, length: length)
        var ranges = [whole]
        if selectionMoved, !placed, back == nil, observedStorage === storage, let before, before.look == key {
            ranges = Self.changed(from: before.wire, to: object, selections: [before.selection, selection])
                .map { NSIntersectionRange($0, whole) }
                .filter { $0.length > 0 }
            if ranges.count >= 32, ranges.reduce(0, { $0 + $1.length }) * 2 >= length {
                ranges = [whole]
            }
        }
        let source = text as NSString
        if !ranges.isEmpty {
            let slices = Self.partition(object, directions: directions.runs, length: length, into: ranges)
            let atomRows = object["a"] ?? []
            let paint = atomRows.isEmpty ? [:] : AtomPaint.resolve(look.atoms)
            let metrics = atomRows.isEmpty ? [:] : AtomPaint.metrics(look.atoms)
            let atomHandle = (object["t"]?.isEmpty == false) ? AtomHandle.of(look.atoms) : 0
            for (within, slice) in zip(ranges, slices) {
                storage.beginEditing()
                draw(slice, in: storage, within: within, source: source, selection: selection, look: look, directed: directed, paragraph: paragraph, paint: paint, metrics: metrics, atomHandle: atomHandle)
                wideningCache = nil
                storage.endEditing()
            }
            wideningCache = nil
        }
        drawn = (key, selection, object)
        if !pressing { lastReveal = reveal }
        observe(storage)
        return layoutChanged
    }

    /// Whether two styler answers for the same source lay out alike: the
    /// same syntax hidden (fence lines and task prefixes stay shown) and the
    /// same footnote marks (`r` kind 4 and up, drawn at 0.75 of the size).
    private static func sameMetricSyntax(_ a: [String: [[Any]]], _ b: [String: [[Any]]]) -> Bool {
        func footnotes(_ wire: [String: [[Any]]]) -> [Range<Int>] {
            (wire["r"] ?? []).compactMap { row in
                guard row.count >= 3, ((row[2] as? Int) ?? 0) > 3,
                      let s = row[0] as? Int, let e = row[1] as? Int, e > s else { return nil }
                return s..<e
            }
        }
        let ar = a["r"] ?? [], br = b["r"] ?? []
        if !(ar as NSArray).isEqual(to: br), footnotes(a) != footnotes(b) { return false }
        let ah = a["h"] ?? [], bh = b["h"] ?? []
        if (ah as NSArray).isEqual(to: bh) { return true }
        func active(_ wire: [String: [[Any]]]) -> [Range<Int>] {
            var excluded: [Range<Int>] = []
            for p in wire["p"] ?? [] where p.count >= 3 && (p[2] as? Int) == 6 {
                if let s = p[0] as? Int, let e = p[1] as? Int, e > s { excluded.append(s..<e) }
            }
            for t in wire["t"] ?? [] where t.count >= 2 {
                if let s = t[0] as? Int, let e = t[1] as? Int, e > s { excluded.append(s..<e) }
            }
            excluded.sort { ($0.lowerBound, $0.upperBound) < ($1.lowerBound, $1.upperBound) }
            var merged: [Range<Int>] = []
            for r in excluded {
                if let last = merged.last, r.lowerBound <= last.upperBound {
                    merged[merged.count - 1] = last.lowerBound..<max(last.upperBound, r.upperBound)
                } else { merged.append(r) }
            }
            var hidden: [Range<Int>] = []
            for h in wire["h"] ?? [] where h.count >= 2 {
                if let s = h[0] as? Int, let e = h[1] as? Int, e > s { hidden.append(s..<e) }
            }
            hidden.sort { ($0.lowerBound, $0.upperBound) < ($1.lowerBound, $1.upperBound) }
            var out: [Range<Int>] = []
            var ex = 0
            for r in hidden {
                while ex < merged.count, merged[ex].upperBound <= r.lowerBound { ex += 1 }
                if ex < merged.count, merged[ex].lowerBound <= r.lowerBound, r.upperBound <= merged[ex].upperBound { continue }
                out.append(r)
            }
            return out
        }
        return active(a) == active(b)
    }

    private struct Slice {
        var p: [[Any]] = []
        var s: [[Any]] = []
        var h: [[Any]] = []
        var r: [[Any]] = []
        var l: [(Int, [Any])] = []
        var a: [[Any]] = []
        var t: [[Any]] = []
        var dirs: [(NSRange, NSWritingDirection)] = []
    }

    /// Partition every styler row among the sorted, disjoint `ranges` in one
    /// pass so partial restyles never rescan the whole answer per range.
    private static func partition(_ object: [String: [[Any]]], directions: [(NSRange, NSWritingDirection)], length: Int, into ranges: [NSRange]) -> [Slice] {
        assert(zip(ranges, ranges.dropFirst()).allSatisfy { NSMaxRange($0.0) <= $0.1.location })
        var slices = [Slice](repeating: Slice(), count: ranges.count)
        let clamp = { (a: Any, b: Any) -> NSRange in
            let s = min((a as? Int) ?? 0, length), e = min((b as? Int) ?? 0, length)
            return NSRange(location: s, length: max(0, e - s))
        }
        func bucket(for range: NSRange) -> Int? {
            var lo = 0, hi = ranges.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if NSMaxRange(ranges[mid]) <= range.location { lo = mid + 1 } else { hi = mid }
            }
            guard lo < ranges.count, ranges[lo].location <= range.location, NSMaxRange(range) <= NSMaxRange(ranges[lo]) else { return nil }
            return lo
        }
        for p in object["p"] ?? [] where p.count >= 6 {
            if let i = bucket(for: clamp(p[0], p[1])) { slices[i].p.append(p) }
        }
        for s in object["s"] ?? [] where s.count >= 4 {
            let range = clamp(s[0], s[1])
            if range.length > 0, let i = bucket(for: range) { slices[i].s.append(s) }
        }
        for h in object["h"] ?? [] where h.count >= 2 {
            if let i = bucket(for: clamp(h[0], h[1])) { slices[i].h.append(h) }
        }
        for r in object["r"] ?? [] where r.count >= 4 {
            let range = clamp(r[0], r[1])
            if range.length > 0, let i = bucket(for: range) { slices[i].r.append(r) }
        }
        for (n, l) in (object["l"] ?? []).enumerated() where l.count >= 4 {
            let open = clamp(l[0], l[1]), close = clamp(l[2], l[3])
            guard close.length > 0, let i = bucket(for: close), open.length == 0 || bucket(for: open) == i else { continue }
            slices[i].l.append((n, l))
        }
        for row in object["a"] ?? [] where row.count >= 2 {
            if let i = bucket(for: clamp(row[0], row[1])) { slices[i].a.append(row) }
        }
        for row in object["t"] ?? [] where row.count >= 4 {
            let range = clamp(row[0], row[1])
            guard range.length > 0 else { continue }
            let lineEnd = min(max(NSMaxRange(range), (row[3] as? Int) ?? NSMaxRange(range)), length)
            let span = NSRange(location: range.location, length: lineEnd - range.location)
            if let i = bucket(for: span) { slices[i].t.append(row) }
        }
        for (line, direction) in directions where NSMaxRange(line) <= length && line.length > 0 {
            var lo = 0, hi = ranges.count
            while lo < hi {
                let mid = (lo + hi) >> 1
                if NSMaxRange(ranges[mid]) <= line.location { lo = mid + 1 } else { hi = mid }
            }
            while lo < ranges.count, ranges[lo].location < NSMaxRange(line) {
                let hit = NSIntersectionRange(line, ranges[lo])
                if hit.length > 0 { slices[lo].dirs.append((hit, direction)) }
                lo += 1
            }
        }
        return slices
    }

    private func observe(_ storage: NSTextStorage) {
        guard observedStorage !== storage else { return }
        if let storageObserver { NotificationCenter.default.removeObserver(storageObserver) }
        observedStorage = storage
        wideningCache = nil
        storageObserver = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification, object: storage, queue: nil) { [weak self] note in
            guard let self, !self.styling else { return }
            self.drawn = nil
            self.wideningCache = nil
            if !self.carryingFrozen, self.pressing, let frozen = self.frozenReveal,
               let edited = note.object as? NSTextStorage, edited.editedMask.contains(.editedCharacters) {
                let range = edited.editedRange
                let delta = edited.changeInLength
                let oldLength = max(0, range.length - delta)
                let oldEnd = range.location + oldLength
                let carry = { (p: Int) -> Int in
                    if p <= range.location { return p }
                    if p >= oldEnd { return max(0, min(edited.length, p + delta)) }
                    return max(0, min(edited.length, oldEnd + delta))
                }
                let start = carry(frozen.location), stop = carry(NSMaxRange(frozen))
                self.frozenReveal = NSRange(location: start, length: max(0, stop - start))
            }
        }
    }

    /// Style the pre-partitioned rows of `slice` inside `within`, which holds
    /// each row it meets whole.
    private func draw(_ slice: Slice, in storage: NSTextStorage, within: NSRange, source: NSString, selection: NSRange,
                      look: Look, directed: [NSAttributedString.Key: Any], paragraph: NSParagraphStyle,
                      paint: [String: AtomRows], metrics: [String: AtomMetrics], atomHandle: UInt64) {
        let length = storage.length
        let clamp = { (a: Any, b: Any) -> NSRange in
            let s = min((a as? Int) ?? 0, length), e = min((b as? Int) ?? 0, length)
            return NSRange(location: s, length: max(0, e - s))
        }
        let baseFont = directed[.font] as! PlatformFont
        storage.setAttributes(directed, range: within)
        var rules: [NSRange] = [], fences: [NSRange] = []
        // Paragraphs: headings scale and embolden; code is monospace on a
        // tint; quotes dim; list items and quotes indent.
        for p in slice.p {
            let range = clamp(p[0], p[1])
            let kind = (p[2] as? Int) ?? 0, level = (p[3] as? Int) ?? 0, depth = (p[4] as? Int) ?? 0, quote = (p[5] as? Int) ?? 0
            if kind == 5 {
                // The break's own characters, after any quote's `>`.
                let marks = source.rangeOfCharacter(from: CharacterSet(charactersIn: "-*_"), options: [], range: range)
                if marks.location != NSNotFound { rules.append(NSRange(location: marks.location, length: NSMaxRange(range) - marks.location)) }
            }
            if kind == 6 { fences.append(range) }
            var attributes: [NSAttributedString.Key: Any] = [:]
            let style = paragraph.mutableCopy() as! NSMutableParagraphStyle
            let indent = CGFloat(depth) * 20 + CGFloat(quote) * 16
            style.headIndent = indent; style.firstLineHeadIndent = indent
            switch kind {
            case 1:
                let scale: CGFloat = [1.6, 1.4, 1.2, 1.1, 1.0, 1.0][max(0, min(5, level - 1))]
                attributes[.font] = look.font((look.size * scale).rounded(), 700, look.family, look.italic)
                if look.lineHeight != nil { style.setLineHeight(nil, font: baseFont) }
            case 2, 3:
                style.headIndent = indent + 20
            case 4:
                style.headIndent = indent + TaskBoxAttachment.width(for: baseFont)
                if level != 0 { attributes[.foregroundColor] = look.ink.withAlphaComponent(look.secondaryOpacity) }
            case 6, 7, 9:
                attributes[.font] = look.font((look.size * 0.92).rounded(), look.weight, MarkupRuns.monospaceFamily, false)
                attributes[.backgroundColor] = look.ink.withAlphaComponent(0.06)
            default: break
            }
            if quote > 0 { attributes[.foregroundColor] = look.ink.withAlphaComponent(0.62) }
            attributes[.paragraphStyle] = style
            storage.addAttributes(attributes, range: range)
        }
        for (range, direction) in slice.dirs {
            storage.enumerateAttribute(.paragraphStyle, in: range) { value, run, _ in
                let style = (value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
                style.baseWritingDirection = direction
                storage.addAttribute(.paragraphStyle, value: style, range: run)
            }
        }
        for s in slice.s {
            let range = clamp(s[0], s[1])
            let flags = (s[2] as? Int) ?? 0
            let href = (s[3] as? String) ?? ""
            var attributes: [NSAttributedString.Key: Any] = [:]
            let current = storage.attribute(.font, at: range.location, effectiveRange: nil) as? PlatformFont ?? baseFont
            if flags & 64 != 0 { attributes[.foregroundColor] = look.ink.withAlphaComponent(0.4) }
            if flags & 7 != 0 {
                let mono = flags & 4 != 0
                #if canImport(UIKit)
                let bold = flags & 1 != 0 || current.fontDescriptor.symbolicTraits.contains(.traitBold)
                #else
                let bold = flags & 1 != 0 || current.fontDescriptor.symbolicTraits.contains(.bold)
                #endif
                attributes[.font] = look.font(mono ? (current.pointSize * 0.92).rounded() : current.pointSize, bold ? 700 : look.weight, mono ? MarkupRuns.monospaceFamily : look.family, flags & 2 != 0 || look.italic)
                if mono { attributes[.backgroundColor] = look.ink.withAlphaComponent(0.06) }
            }
            if flags & 8 != 0 { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            if flags & 16 != 0 {
                attributes[.underlineStyle] = NSUnderlineStyle.single.rawValue
                attributes[.foregroundColor] = look.ink
                if let url = MarkupRuns.navigationURL(href) { attributes[.link] = url }
            }
            storage.addAttributes(attributes, range: range)
        }
        // Syntax outside the blocks the selection touches takes no space,
        // but a fence's lines, which stay quieter at full advance.
        for h in slice.h {
            let range = clamp(h[0], h[1])
            storage.addAttributes([.foregroundColor: look.ink.withAlphaComponent(0.3), .markupHidden: Self.hiddenSyntax], range: range)
        }
        for range in fences { storage.removeAttribute(.markupHidden, range: range) }
        for r in slice.r {
            let range = clamp(r[0], r[1])
            let kind = (r[2] as? Int) ?? 0
            switch kind {
            case 0:
                // The bullet marker, dimmed, until a drawn bullet replaces it.
                storage.addAttribute(.foregroundColor, value: look.ink.withAlphaComponent(0.4), range: range)
            case 1, 2, 3: break // task boxes are replaced via `t` below; thematic breaks via `rules`
            default:
                // A footnote mark: the label in a small raised run.
                storage.addAttributes([.font: look.font((look.size * 0.75).rounded(), look.weight, look.family, false), .baselineOffset: look.size * 0.33, .foregroundColor: look.ink.withAlphaComponent(0.62)], range: range)
            }
        }
        // A thematic break is its source in the field's secondary text (its
        // ink at the platform's secondary label opacity), whatever the
        // selection: as faint as other syntax, a dark ground loses it.
        let secondary = look.ink.withAlphaComponent(look.secondaryOpacity)
        for range in rules { storage.addAttribute(.foregroundColor, value: secondary, range: range) }
        // A link's `](target)`, whatever the selection, and its `[`
        // (MarkupHidden.swift). One value marks both of a link.
        for (n, l) in slice.l {
            let open = clamp(l[0], l[1]), close = clamp(l[2], l[3])
            storage.addAttribute(.markupHidden, value: n, range: close)
            if open.length > 0 { storage.addAttribute(.markupOpener, value: n, range: open) }
        }
        // Each inline atom, drawn as its pill whatever the selection
        // (MarkupHidden.swift); one covered by the selection draws selected.
        for row in slice.a {
            guard let (range, atom) = MarkupAtom.of(row, paint: paint, metrics: metrics, selection: selection, atoms: look.atoms, node: look.node),
                  NSMaxRange(range) <= length else { continue }
            storage.addAttribute(.markupAtom, value: atom, range: range)
        }
        // Each task item's checkbox prefix (`- [ ] `, `- [x] `), drawn as a
        // platform checkbox whatever the selection (LLP 1045 D5/D6, #2418).
        for row in slice.t {
            let range = clamp(row[0], row[1])
            let checked = ((row[2] as? Int) ?? 0) != 0
            let lineEnd = min(max(NSMaxRange(range), (row[3] as? Int) ?? NSMaxRange(range)), length)
            let content = NSRange(location: NSMaxRange(range), length: lineEnd - NSMaxRange(range))
            let raw = content.length > 0 ? source.substring(with: content) : ""
            let label = (raw.isEmpty ? "" : (MarkupCommands.plain(raw, atoms: atomHandle, range: nil, spoken: true) ?? storage.shownText(in: content)))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            let task = MarkupTask(checked: checked, label: label, dark: look.atoms.dark, contrast: look.atoms.contrast, accent: look.accent, ink: look.ink)
            // Its `- ` is the checkbox's to draw, not hidden syntax.
            storage.removeAttribute(.markupHidden, range: range)
            storage.addAttribute(.markupTask, value: task, range: range)
        }
    }

    /// The ranges a moved selection restyles, from the styler's answers
    /// before and after it: each row one answer has and the other has not,
    /// and each atom either selection overlaps (the selection, not the
    /// answer, draws it selected), widened until every row lies wholly in a
    /// range or outside them all.
    static func changed(from old: [String: [[Any]]], to new: [String: [[Any]]], selections: [NSRange]) -> [NSRange] {
        // A row's extent: its range, with a link's destination and a task's line.
        func extent(_ key: String, _ row: [Any]) -> Range<Int>? {
            let at = { (i: Int) in i < row.count ? row[i] as? Int : nil }
            guard var start = at(0), var end = at(1) else { return nil }
            if key == "l", let s = at(2), let e = at(3), e > s { start = end > start ? min(start, s) : s; end = max(end, e) }
            if key == "t", let line = at(3) { end = max(end, line) }
            return start..<max(start, end)
        }
        var rawDirty: [Range<Int>] = []
        for key in Set(old.keys).union(new.keys) {
            let a = old[key] ?? [], b = new[key] ?? []
            // Walked side by side, a row met by an equal one is in both; any
            // other changed. The answers' order only decides how many more.
            var i = 0, j = 0
            while i < a.count || j < b.count {
                if i < a.count, j < b.count, (a[i] as NSArray).isEqual(to: b[j]) { i += 1; j += 1; continue }
                let x = i < a.count ? (a[i].first as? Int) ?? 0 : .max, y = j < b.count ? (b[j].first as? Int) ?? 0 : .max
                if x <= y { if let r = extent(key, a[i]), !r.isEmpty { rawDirty.append(r) }; i += 1 }
                if y <= x { if let r = extent(key, b[j]), !r.isEmpty { rawDirty.append(r) }; j += 1 }
            }
        }
        for row in new["a"] ?? [] {
            guard let r = extent("a", row), !r.isEmpty else { continue }
            if selections.contains(where: { $0.location != NSNotFound && $0.length > 0 && $0.location < r.upperBound && r.lowerBound < NSMaxRange($0) }) {
                rawDirty.append(r)
            }
        }
        guard !rawDirty.isEmpty else { return [] }
        rawDirty.sort { ($0.lowerBound, $0.upperBound) < ($1.lowerBound, $1.upperBound) }
        var dirty: [Range<Int>] = []
        for r in rawDirty {
            if let last = dirty.last, r.lowerBound <= last.upperBound {
                dirty[dirty.count - 1] = last.lowerBound..<max(last.upperBound, r.upperBound)
            } else { dirty.append(r) }
        }
        // Group all `new` row extents into disjoint connected clusters in one
        // sort + sweep; strict overlap merges because touching extents share no index.
        var extents: [Range<Int>] = []
        for (key, rows) in new {
            for row in rows {
                if let r = extent(key, row), !r.isEmpty { extents.append(r) }
            }
        }
        extents.sort { ($0.lowerBound, $0.upperBound) < ($1.lowerBound, $1.upperBound) }
        var clusters: [Range<Int>] = []
        for r in extents {
            if let last = clusters.last, r.lowerBound < last.upperBound {
                clusters[clusters.count - 1] = last.lowerBound..<max(last.upperBound, r.upperBound)
            } else { clusters.append(r) }
        }
        var out: [Range<Int>] = []
        var c = 0
        for dr in dirty {
            while c < clusters.count, clusters[c].upperBound <= dr.lowerBound { c += 1 }
            var lo = dr.lowerBound, hi = dr.upperBound
            while c < clusters.count, clusters[c].lowerBound < dr.upperBound {
                lo = min(lo, clusters[c].lowerBound)
                hi = max(hi, clusters[c].upperBound)
                c += 1
            }
            if let last = out.last, lo <= last.upperBound {
                out[out.count - 1] = last.lowerBound..<max(last.upperBound, hi)
            } else { out.append(lo..<hi) }
        }
        return out.map { NSRange(location: $0.lowerBound, length: $0.count) }
    }
}

extension MarkupEditor.Look {
    /// Everything of a look the styling reads, its fonts by the base font
    /// its closure returns.
    struct Key: Equatable {
        let size: CGFloat, weight: Int, family: Int, italic: Bool, lineHeight: CGFloat?, letterSpacing: CGFloat
        let ink: PlatformColor, accent: PlatformColor, lineScale: CGFloat, secondaryOpacity: CGFloat
        let atoms: MarkdownAtoms, paragraphDirs: String, rtl: Bool, alignment: NSTextAlignment, node: ObjectIdentifier?, base: NSDictionary
    }
    func key(base: [NSAttributedString.Key: Any]) -> Key {
        Key(size: size, weight: weight, family: family, italic: italic, lineHeight: lineHeight, letterSpacing: letterSpacing, ink: ink, accent: accent, lineScale: lineScale,
            secondaryOpacity: secondaryOpacity, atoms: atoms, paragraphDirs: paragraphDirs, rtl: rtl, alignment: alignment, node: node.map(ObjectIdentifier.init), base: base as NSDictionary)
    }
}
