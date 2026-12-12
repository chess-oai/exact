// A textarea's decorations (LLP 1114.007): the app's spans painted over the
// field's TextKit 2 layout, never in its text storage, so the value, typing
// attributes, undo history, layout and intrinsic size are the undecorated
// field's. Colours are rendering attributes on the text layout manager
// (NSTextLayoutManager `addRenderingAttribute(_:value:for:)`), applied again
// to each fragment TextKit lays out anew; TextKit 2 draws a rendering
// attribute's foreground and background colour but not its underline or
// strikethrough, so the field draws those lines itself, at its font's
// underline position, under the range's visual segments. Nothing is
// repainted while text is marked; the paint catches up when it commits.
// `text-shadow` is not painted here. On macOS 27.0.1 and scene-backed
// iOS 27.0, TextKit 2 draws `.shadow` in text storage but not as a rendering
// attribute. FieldShadowTests checks rendering-colour and storage-shadow controls.
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import CExact

final class FieldDecorations {
    /// What the agent's `state` reports: the record's text, whether the
    /// spans painted are provisional, and the spans as painted.
    private(set) var state: [String: Any] = [:]
    private var painted = false
    private var warned: Set<String> = []
    /// The colours painted, again for each fragment TextKit lays out anew,
    /// which drops the rendering attributes it held (`renderingAttributesValidator`).
    private var paints: [(range: NSTextRange, attributes: [NSAttributedString.Key: Any])] = []
    /// Underlined and struck runs, UTF-16 ranges with their stroke paint, for `drawLines`.
    private struct LineRun: Equatable {
        let range: NSRange
        let underline: Bool
        let strike: Bool
        let style: TextDecorationStyle
        let color: PlatformColor?
        let thickness: TextDecorationThickness
        let ink: PlatformColor?
    }
    private var lines: [LineRun] = []

    func restyle(_ node: NodeView) {
        guard let field = node.textArea, !node.fieldComposing else { return }
        guard let manager = field.textLayoutManager, let content = manager.textContentManager else {
            if warned.insert("").inserted { node.presenter?.session?.log("decorations: this field has no TextKit 2 layout manager, so nothing is painted") }
            return
        }
        let source = node.fieldText
        let reply = node.props["decorations"].flatMap { record in
            Self.resolve(record: record, current: source, styles: node.props["decorationStyles"] ?? "{}")
        }
        if painted { manager.setRenderingAttributes([:], for: content.documentRange) }
        painted = false
        defer { (field as? TextArea)?.setNeedsDisplayOfWholeField() }
        lines = []
        paints = []
        // Each painter owns the validator; one detached leaves none behind.
        manager.renderingAttributesValidator = { [weak self, weak node] manager, fragment in
            guard let self, node?.fieldComposing == false else { return }
            for paint in paints {
                guard let range = paint.range.intersection(fragment.rangeInElement) else { continue }
                for (key, value) in paint.attributes { manager.addRenderingAttribute(key, value: value, for: range) }
            }
        }
        guard let reply, let spans = reply["spans"] as? [[String: Any]] else {
            if node.props["decorations"] != nil, warned.insert("record").inserted { node.presenter?.session?.log("decorations refused: the record or its declarations do not parse") }
            state = [:]
            return
        }
        let styles = reply["styles"] as? [String: [String: Any]] ?? [:]
        var shown: [[String: Any]] = []
        // Per code unit, what the lines are and their paint, as the spans leave them.
        struct UnitDecoration: Equatable {
            var underline = false
            var strike = false
            var style: TextDecorationStyle = .solid
            var color: PlatformColor? = nil
            var thickness: TextDecorationThickness = .auto
        }
        let length = source.utf16.count
        var line = [UnitDecoration](repeating: UnitDecoration(), count: length)
        var ink = [PlatformColor?](repeating: nil, count: length)
        // Spans apply in order, attribute by attribute: a later span wins
        // where two overlap, as later highlights paint over earlier ones.
        for span in spans {
            guard let name = span["name"] as? String, let start = span["start"] as? Int, let end = span["end"] as? Int,
                  let range = Self.textRange(content, start, end) else { continue }
            guard let rows = styles[name] else {
                if warned.insert(name).inserted { node.presenter?.session?.log("decorations: no decoration \"\(name)\"") }
                continue
            }
            let attributes = Self.attributes(rows, dark: node.drawsDark)
            for (key, value) in attributes { manager.addRenderingAttribute(key, value: value, for: range) }
            if !attributes.isEmpty { paints.append((range, attributes)) }
            let units = start..<min(end, length)
            if let color = attributes[.foregroundColor] as? PlatformColor { for i in units { ink[i] = color } }
            if let words = rows["text_decoration_line"] as? String {
                let u = words.contains("underline"), s = words.contains("line-through")
                for i in units { line[i].underline = u; line[i].strike = s }
            }
            if let styleName = rows["text_decoration_style"] as? String {
                let st = TextDecorationStyle(styleName)
                for i in units { line[i].style = st }
            }
            if let rawColor = rows["text_decoration_color"] {
                let c = (rawColor as? String) == "currentcolor" ? nil : Self.color(rawColor, dark: node.drawsDark)
                for i in units { line[i].color = c }
            }
            if let rawThickness = rows["text_decoration_thickness"] {
                let th = TextDecorationThickness(json: rawThickness)
                for i in units { line[i].thickness = th }
            }
            painted = true
            shown.append(["name": name, "start": start, "end": end])
        }
        var at = 0
        while at < length {
            let here = line[at]
            guard here.underline || here.strike else { at += 1; continue }
            var end = at + 1
            while end < length, line[end] == here, ink[end] == ink[at] { end += 1 }
            lines.append(LineRun(range: NSRange(location: at, length: end - at), underline: here.underline,
                                 strike: here.strike, style: here.style, color: here.color,
                                 thickness: here.thickness, ink: ink[at]))
            at = end
        }
        if let record = node.props["decorations"].flatMap({ try? JSONSerialization.jsonObject(with: Data($0.utf8)) as? [String: Any] }) {
            state = ["source": source, "recordValue": record["value"] ?? "", "provisional": reply["provisional"] ?? false, "spans": shown]
        }
    }

    func detach(_ node: NodeView) {
        if let manager = node.textArea?.textLayoutManager, let content = manager.textContentManager {
            manager.renderingAttributesValidator = nil
            if painted { manager.setRenderingAttributes([:], for: content.documentRange) }
        }
        painted = false
        paints = []
        lines = []
        state = [:]
        (node.textArea as? TextArea)?.setNeedsDisplayOfWholeField()
    }

    var drawsLines: Bool { !lines.isEmpty }

    /// The underlines and strikethroughs, in the field's own coordinates,
    /// after it draws its text.
    func drawLines(in field: TextArea) {
        guard !lines.isEmpty, let manager = field.textLayoutManager, let content = manager.textContentManager,
              let context = Self.context, let font = field.font else { return }
        let clip = context.boundingBoxOfClipPath
        guard !clip.isNull, !clip.isEmpty else { return }
        let fallback = field.textColor ?? SystemColor.canvasText
        let start = content.documentRange.location
        for run in lines {
            guard let from = content.location(start, offsetBy: run.range.location),
                  let to = content.location(from, offsetBy: run.range.length), let range = NSTextRange(location: from, end: to) else { continue }
            let paint = FieldLines(underline: run.underline, strike: run.strike, style: run.style,
                                   thickness: run.thickness, color: run.color ?? run.ink ?? fallback)
            guard let reach = paint.verticalReach(font: font) else { continue }
            paint.stroke(FieldLines.segments(manager, in: range, origin: field.fieldTextOrigin, clip: clip, verticalReach: reach),
                         font: font, in: context)
        }
    }

    fileprivate static var context: CGContext? {
        #if os(macOS)
        NSGraphicsContext.current?.cgContext
        #else
        UIGraphicsGetCurrentContext()
        #endif
    }

    /// The kernel's reconciliation and the declarations' rows, through the core's Rust.
    static func resolve(record: String, current: String, styles: String) -> [String: Any]? {
        guard let request = try? JSONSerialization.data(withJSONObject: ["record": record, "current": current, "styles": styles]) else { return nil }
        var count = 0
        let reply = request.withUnsafeBytes { bytes in exact_field_decorations(bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count, &count) }
        guard let reply else { return nil }
        return try? JSONSerialization.jsonObject(with: Data(bytes: reply, count: count)) as? [String: Any]
    }

    private static func textRange(_ content: NSTextContentManager, _ start: Int, _ end: Int) -> NSTextRange? {
        guard start < end, let from = content.location(content.documentRange.location, offsetBy: start),
              let to = content.location(from, offsetBy: end - start) else { return nil }
        return NSTextRange(location: from, end: to)
    }

    private static func attributes(_ rows: [String: Any], dark: Bool) -> [NSAttributedString.Key: Any] {
        var out: [NSAttributedString.Key: Any] = [:]
        if let color = color(rows["text_color"], dark: dark) { out[.foregroundColor] = color }
        if let color = color(rows["background_color"], dark: dark) { out[.backgroundColor] = color }
        return out
    }

    private static func color(_ row: Any?, dark: Bool) -> PlatformColor? {
        guard let row, let channels = batch(row).channels(dark: dark) else { return nil }
        return TextEngine.color(channels)
    }

    private static func batch(_ value: Any) -> BatchValue {
        switch value {
        case let value as String: return .string(value)
        case let value as NSNumber: return .number(value.doubleValue)
        case let value as [Any]: return .array(value.map(batch))
        case let value as [String: Any]: return .object(value.mapValues(batch))
        default: return .null
        }
    }
}

extension TextArea {
    func setNeedsDisplayOfWholeField() {
        #if os(macOS)
        needsDisplay = true
        #else
        setNeedsDisplay()
        #endif
    }
}

extension NodeView {
    /// Paint, repaint or remove this textarea's decorations.
    func restyleDecorations() {
        guard let field = textArea as? TextArea else { return }
        if props["decorations"] != nil {
            if field.decorations == nil { field.decorations = FieldDecorations() }
            field.decorations?.restyle(self)
        } else if let decorations = field.decorations, !fieldComposing {
            decorations.detach(self)
            field.decorations = nil
        }
    }

    /// Whether the field holds marked text (an input method's composition).
    var fieldComposing: Bool {
        #if os(macOS)
        textArea?.hasMarkedText() ?? (field?.currentEditor() as? NSTextView)?.hasMarkedText() ?? false
        #else
        (textArea?.markedTextRange ?? selectionField?.markedTextRange) != nil
        #endif
    }

    static let fieldDecorationKeys: [NSAttributedString.Key] = [
        .underlineStyle, .underlineColor, .strikethroughStyle, .strikethroughColor,
    ]

    /// Resolves own and propagated in-flow ancestor `text-decoration` strokes for this field
    /// (CSS Text Decoration 3 §2.1): nearest declaring box wins per line (underline / line-through),
    /// stopping at out-of-flow boxes and atomic controls. The field's own `currentcolor` is
    /// `currentColor`, left unresolved so a dynamic colour resolves in the appearance it is drawn in;
    /// an ancestor's is that ancestor's colour.
    private func fieldDecorationStrokes(currentColor: PlatformColor) -> (underline: FieldLines.Stroke?, strike: FieldLines.Stroke?) {
        var underline: FieldLines.Stroke?
        var strike: FieldLines.Stroke?
        func record(lines: String, from box: NodeView, isOwn: Bool) {
            let color: PlatformColor
            if let explicit = box.cgColor("text_decoration_color") {
                color = FieldLines.ink(explicit)
            } else if isOwn {
                color = currentColor
            } else {
                // The colour the box inherits, resolved in the box's scheme as an inherited
                // `light-dark()` or system colour is; above a root whose look cleared it, `CanvasText`.
                var colored: NodeView? = box
                while let c = colored, c.style["text_color"] == nil { colored = c.nodeSuperview }
                color = colored?.cgColor("text_color", dark: box.drawsDark).map(FieldLines.ink)
                    ?? TextEngine.color(SystemColor.canvasTextChannels(dark: box.drawsDark, contrast: box.drawsHighContrast))
            }
            // A percentage thickness arrives resolved against the decorating box's font (`style.rs`).
            let stroke = FieldLines.Stroke(
                style: TextDecorationStyle(box.style["text_decoration_style"]?.string),
                thickness: box.style["text_decoration_thickness"].map { TextDecorationThickness($0) } ?? .auto,
                color: color
            )
            guard !stroke.isZeroThickness else { return }
            if lines.contains("underline"), underline == nil { underline = stroke }
            if lines.contains("line-through"), strike == nil { strike = stroke }
        }
        if let own = style["text_decoration_line"]?.string, !own.isEmpty, own != "none" {
            record(lines: own, from: self, isOwn: true)
        }
        var box: NodeView = self
        while (underline == nil || strike == nil),
              !["absolute", "fixed"].contains(box.layoutPosition),
              box === self || !(box.actsAsButton || box.kind == "control"),
              let parent = box.nodeSuperview {
            if let lines = parent.style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" {
                record(lines: lines, from: parent, isOwn: false)
            }
            box = parent
        }
        return (underline, strike)
    }

    /// The field's lines: its strokes and its inherited `text-underline-offset`.
    private func fieldLines(currentColor: PlatformColor) -> FieldLines {
        let strokes = fieldDecorationStrokes(currentColor: currentColor)
        return FieldLines(underline: strokes.underline, strike: strokes.strike, underlineOffset: RunPaintRows(style).underlineOffset)
    }

    /// Composed `text-decoration-*` attributes (`style` plus propagated in-flow ancestor lines,
    /// including active `:hover`/`:focus-visible` looks) for `input` and plain `textarea` controls.
    /// Omits strokes the field draws itself (`fieldDrawnLines`).
    func fieldDecorationAttributes(currentColor: PlatformColor) -> [NSAttributedString.Key: Any] {
        let lines = fieldLines(currentColor: currentColor)
        var attrs: [NSAttributedString.Key: Any] = [:]
        if let u = lines.underline, !lines.drawsUnderline {
            attrs[.underlineStyle] = u.underlineStyle.rawValue
            attrs[.underlineColor] = u.color
        }
        if let s = lines.strike, !lines.drawsStrike {
            attrs[.strikethroughStyle] = s.underlineStyle.rawValue
            attrs[.strikethroughColor] = s.color
        }
        return attrs
    }

    static func sameFieldDecoration(
        _ current: [NSAttributedString.Key: Any],
        _ wanted: [NSAttributedString.Key: Any]
    ) -> Bool {
        let intOf = { (d: [NSAttributedString.Key: Any], k: NSAttributedString.Key) -> Int in
            (d[k] as? NSNumber)?.intValue ?? (d[k] as? Int) ?? 0
        }
        let uWanted = intOf(wanted, .underlineStyle)
        let sWanted = intOf(wanted, .strikethroughStyle)
        guard intOf(current, .underlineStyle) == uWanted,
              intOf(current, .strikethroughStyle) == sWanted else { return false }
        let uColor = uWanted != 0 ? (wanted[.underlineColor] as? NSObject) : nil
        let sColor = sWanted != 0 ? (wanted[.strikethroughColor] as? NSObject) : nil
        let curU = uWanted != 0 ? (current[.underlineColor] as? NSObject) : nil
        let curS = sWanted != 0 ? (current[.strikethroughColor] as? NSObject) : nil
        return curU == uColor && curS == sColor
    }

    static func attributedMatchesFieldDecoration(
        _ text: NSAttributedString,
        _ wanted: [NSAttributedString.Key: Any]
    ) -> Bool {
        var at = 0
        let length = text.length
        while at < length {
            var range = NSRange(location: 0, length: 0)
            let attrs = text.attributes(at: at, effectiveRange: &range)
            if !sameFieldDecoration(attrs, wanted) { return false }
            at = max(at + 1, NSMaxRange(range))
        }
        return true
    }
}

extension NodeView {
    /// The composed `text-decoration` of an `input` or `textarea` (own `style` plus propagated
    /// in-flow ancestor strokes, active looks included) where the field draws each stroke over
    /// its laid-out text (`wavy`, custom thickness, an underline offset, or always when `force` is
    /// true — e.g. a Markdown editor whose storage attributes belong to Markdown); `currentColor` is
    /// the ink of the text it lines. Nil where native attributes draw every active stroke, or there are none.
    func fieldDrawnLines(currentColor: PlatformColor, force: Bool = false) -> FieldLines? {
        let lines = fieldLines(currentColor: currentColor)
        let u = force || lines.drawsUnderline ? lines.underline : nil
        let s = force || lines.drawsStrike ? lines.strike : nil
        guard u != nil || s != nil else { return nil }
        return FieldLines(underline: u, strike: s, underlineOffset: lines.underlineOffset)
    }

    /// Whether the field draws its own line (`fieldDrawnLines`), including a Markdown `textarea`
    /// whose field decoration draws over laid-out text so Markdown attributes stay intact.
    var drawsFieldLines: Bool {
        fieldDrawnLines(currentColor: PlatformColor.clear, force: (textArea as? TextArea)?.markup != nil) != nil
    }

    /// Re-apply native underline attributes and redraw custom-drawn lines on this `input` or
    /// `textarea` after an ancestor's decoration, colour or flow participation changed.
    func refreshFieldDecorations() {
        #if os(macOS)
        if field != nil { styleNativeField() }
        if textArea != nil {
            applyTextAreaDecoration()
            (textArea as? TextArea)?.setNeedsDisplayOfWholeField()
        }
        #else
        if let f = field {
            applyFieldDecoration()
            applyPlaceholder(f)
            (f as? TextField)?.showFieldLines()
        }
        if textArea != nil {
            applyTextAreaDecoration()
            textArea?.setNeedsDisplay()
        }
        #endif
    }

    /// A field keeps its strokes' colours resolved (`fieldDecorationStrokes`): where this box's
    /// colours resolve again (an appearance, `color-scheme`, contrast, system colour or tint
    /// change), the fields its lines reach take theirs again.
    func recolorFieldDecorations() {
        guard let lines = style["text_decoration_line"]?.string, !lines.isEmpty, lines != "none" else { return }
        if field != nil || textArea != nil { return refreshFieldDecorations() }
        Self.visitParagraphs(in: subviews, fields: true) { node in
            if !node.isParagraph { node.refreshFieldDecorations() }
        }
    }

    /// Refresh field decorations when a field moves, or a subtree joins or leaves a decorated parent.
    func refreshMovedFieldDecorations() {
        let left = leftDecoratedAncestor
        leftDecoratedAncestor = false
        if field != nil || textArea != nil {
            refreshFieldDecorations()
        } else if left || hasDecoratedInFlowAncestor {
            #if !os(macOS)
            if let presenter, presenter.applying {
                presenter.scheduleFlowDecorations(self)
                return
            }
            #endif
            invalidateFlowDecorations()
        }
    }
}

#if !os(macOS)
extension Presenter {
    /// Coalesces `invalidateFlowDecorations` subtree walks across a batch so
    /// mounting a deep tree under a decorated ancestor walks each subtree once.
    func scheduleFlowDecorations(_ node: NodeView) {
        let first = pendingFlowDecorationRoots.isEmpty
        pendingFlowDecorationRoots.insert(node.id)
        guard first else { return }
        afterBatch { [weak self] in
            guard let self else { return }
            let roots = self.pendingFlowDecorationRoots
            self.pendingFlowDecorationRoots.removeAll(keepingCapacity: false)
            for id in roots {
                guard let view = self.views[id] else { continue }
                var ancestor = view.nodeSuperview
                var covered = false
                while let up = ancestor {
                    if roots.contains(up.id) { covered = true; break }
                    ancestor = up.nodeSuperview
                }
                if !covered { view.invalidateFlowDecorations() }
            }
        }
    }
}
#endif

/// A field's `text-decoration` strokes (own and propagated in-flow ancestor lines), drawn with
/// `TextDecorationPaint` under each line of its laid-out text (LLP 1121 D8).
struct FieldLines {
    /// A line of laid-out text: its horizontal extent and its baseline, y down.
    struct Segment: Equatable {
        let left: CGFloat
        let right: CGFloat
        let baseline: CGFloat
    }

    struct Stroke {
        let style: TextDecorationStyle
        let thickness: TextDecorationThickness
        /// Unresolved, so a dynamic colour resolves in the appearance the line is drawn in.
        let color: PlatformColor

        /// Whether `NSUnderlineStyle` cannot draw it: a wavy line, or one with a thickness of its own.
        var isDrawnCustom: Bool {
            if style == .wavy { return true }
            switch thickness {
            case .points, .percent: return true
            case .auto, .fromFont: return false
            }
        }

        var isZeroThickness: Bool {
            switch thickness {
            case .points(let px): return px <= 0
            case .percent(let pct): return pct <= 0
            case .auto, .fromFont: return false
            }
        }

        var underlineStyle: NSUnderlineStyle {
            switch style {
            case .double: .double
            case .dotted: [.single, .patternDot]
            case .dashed: [.single, .patternDash]
            default: .single
            }
        }
    }

    let underline: Stroke?
    let strike: Stroke?
    /// The field's `text-underline-offset`: `auto` sets the underline at the font's underline position.
    let underlineOffset: TextUnderlineOffset

    init(underline: Stroke?, strike: Stroke?, underlineOffset: TextUnderlineOffset = .auto) {
        self.underline = underline
        self.strike = strike
        self.underlineOffset = underlineOffset
    }

    init(underline: Bool, strike: Bool, style: TextDecorationStyle, thickness: TextDecorationThickness, color: PlatformColor) {
        let stroke = Stroke(style: style, thickness: thickness, color: color)
        self.init(underline: underline ? stroke : nil, strike: strike ? stroke : nil)
    }

    /// Whether the field draws its underline itself: `NSUnderlineStyle` has no offset of its own.
    var drawsUnderline: Bool { underline.map { $0.isDrawnCustom || underlineOffset != .auto } ?? false }
    var drawsStrike: Bool { strike?.isDrawnCustom ?? false }

    /// `color` as the platform's colour type.
    static func ink(_ color: CGColor) -> PlatformColor {
        #if os(macOS)
        NSColor(cgColor: color) ?? SystemColor.canvasText
        #else
        UIColor(cgColor: color)
        #endif
    }

    /// The underline's centre below the baseline, y down, for a stroke `width` wide in `font`: at the
    /// offset (CSS Text Decoration 4 §2.5, a positive one moving it down), else the font's position.
    private func underlineCenter(font: CTFont, width: CGFloat) -> CGFloat {
        guard let offset = underlineOffset.resolve(fontSize: CTFontGetSize(font)) else { return -CTFontGetUnderlinePosition(font) }
        return offset + width / 2
    }

    /// The lines under `segments`, set in `font`: an underline at its offset or the font's underline
    /// position, a line-through at half its x-height. Called while drawing, so each colour resolves
    /// in the appearance being drawn.
    func stroke(_ segments: [Segment], font: PlatformFont, in context: CGContext) {
        let font = font as CTFont, size = CTFontGetSize(font), fontThickness = CTFontGetUnderlineThickness(font)
        let uWidth = underline?.thickness.resolve(fontSize: size, fontThickness: fontThickness)
        let sWidth = strike?.thickness.resolve(fontSize: size, fontThickness: fontThickness)
        guard uWidth != nil || sWidth != nil else { return }
        let below = uWidth.map { underlineCenter(font: font, width: $0) } ?? 0, middle = CTFontGetXHeight(font) / 2
        let uColor = underline?.color.cgColor, sColor = strike?.color.cgColor
        context.saveGState()
        defer { context.restoreGState() }
        for segment in segments {
            if let u = underline, let width = uWidth, let color = uColor {
                TextDecorationPaint.strokeLine(in: context, from: segment.left, to: segment.right, centerY: segment.baseline + below,
                                               thickness: width, style: u.style, color: color, yUp: false, isUnderline: true)
            }
            if let s = strike, let width = sWidth, let color = sColor {
                TextDecorationPaint.strokeLine(in: context, from: segment.left, to: segment.right, centerY: segment.baseline - middle,
                                               thickness: width, style: s.style, color: color, yUp: false, isUnderline: false)
            }
        }
    }

    /// Vertical `(minY, maxY)` of these strokes relative to a line's baseline (y down),
    /// or `nil` when every resolved thickness is zero.
    func verticalReach(font: PlatformFont) -> (minY: CGFloat, maxY: CGFloat)? {
        let ctFont = font as CTFont, size = CTFontGetSize(ctFont), fontThickness = CTFontGetUnderlineThickness(ctFont)
        let middle = CTFontGetXHeight(ctFont) / 2
        var lo = CGFloat.infinity, hi = -CGFloat.infinity
        if let u = underline, let width = u.thickness.resolve(fontSize: size, fontThickness: fontThickness) {
            let ext = TextDecorationPaint.verticalExtent(centerY: underlineCenter(font: ctFont, width: width), thickness: width,
                                                         style: u.style, isUnderline: true, yUp: false)
            lo = min(lo, ext.minY); hi = max(hi, ext.maxY)
        }
        if let s = strike, let width = s.thickness.resolve(fontSize: size, fontThickness: fontThickness) {
            let ext = TextDecorationPaint.verticalExtent(centerY: -middle, thickness: width, style: s.style, isUnderline: false, yUp: false)
            lo = min(lo, ext.minY); hi = max(hi, ext.maxY)
        }
        return lo <= hi ? (lo, hi) : nil
    }

    /// Each visual segment of `range` in `manager`'s layout intersecting `clip` (expanded by
    /// `verticalReach` when given), on its line's baseline, for a view whose text container starts
    /// at `origin`: walks only layout fragments and wrapped line fragments overlapping `clip`,
    /// visiting each visible line once without searching from the paragraph's start.
    static func segments(
        _ manager: NSTextLayoutManager,
        in range: NSTextRange,
        origin: CGPoint,
        clip: CGRect? = nil,
        verticalReach: (minY: CGFloat, maxY: CGFloat)? = nil
    ) -> [Segment] {
        guard let content = manager.textContentManager else { return [] }
        if let clip, clip.isNull || clip.isEmpty { return [] }
        let clipY = clip.flatMap { $0.minY.isFinite && $0.maxY.isFinite ? ($0.minY, $0.maxY) : nil }
        let minRelY = verticalReach?.minY ?? 0
        let maxRelY = verticalReach?.maxY ?? 0
        let topY = clipY.map { $0.0 - origin.y - maxRelY }
        let bottomY = clipY.map { $0.1 - origin.y - minRelY }

        // Start at the first laid-out fragment at or above `topY` without laying out earlier pages.
        var start = range.location
        if let clip, let topY, topY > 0 {
            let probeX = clip.minX.isFinite && clip.maxX.isFinite ? max(0, clip.midX - origin.x) : 0
            if let hit = manager.textLayoutFragment(for: CGPoint(x: probeX, y: topY)),
               hit.layoutFragmentFrame.minY <= topY {
                if hit.rangeInElement.location.compare(range.endLocation) != .orderedAscending { return [] }
                if hit.rangeInElement.location.compare(start) == .orderedDescending {
                    start = hit.rangeInElement.location
                }
            } else if let viewport = manager.textViewportLayoutController.viewportRange,
                      viewport.location.compare(start) == .orderedDescending,
                      let vf = manager.textLayoutFragment(for: viewport.location) {
                if vf.layoutFragmentFrame.minY <= topY {
                    if viewport.location.compare(range.endLocation) != .orderedAscending { return [] }
                    start = viewport.location
                } else if vf.layoutFragmentFrame.minY - topY <= max(64, abs(maxRelY) * 2) {
                    var backed = viewport.location
                    var steps = 0
                    manager.enumerateTextLayoutFragments(from: viewport.location, options: [.reverse, .ensuresLayout]) { fragment in
                        steps += 1
                        if fragment.rangeInElement.location.compare(range.location) == .orderedAscending {
                            backed = range.location
                            return false
                        }
                        if fragment.layoutFragmentFrame.maxY < topY { return false }
                        backed = fragment.rangeInElement.location
                        return fragment.layoutFragmentFrame.minY > topY && steps < 64
                    }
                    if backed.compare(range.endLocation) != .orderedAscending { return [] }
                    start = backed
                }
            }
        }

        var out: [Segment] = []
        manager.enumerateTextLayoutFragments(from: start, options: [.ensuresLayout]) { fragment in
            if fragment.rangeInElement.location.compare(range.endLocation) != .orderedAscending { return false }
            let frame = fragment.layoutFragmentFrame
            if let bottomY, frame.minY > bottomY { return false }
            if let topY, frame.maxY < topY { return true }
            let lines = fragment.textLineFragments
            guard !lines.isEmpty else { return true }

            var lo = 0, hi = lines.count
            if let topY {
                var r = lines.count
                while lo < r {
                    let mid = lo + (r - lo) / 2
                    let base = frame.minY + lines[mid].typographicBounds.minY + lines[mid].glyphOrigin.y
                    if base < topY { lo = mid + 1 } else { r = mid }
                }
            }
            if let bottomY {
                var l = lo, r = lines.count
                while l < r {
                    let mid = l + (r - l) / 2
                    let base = frame.minY + lines[mid].typographicBounds.minY + lines[mid].glyphOrigin.y
                    if base <= bottomY { l = mid + 1 } else { r = mid }
                }
                hi = l
            }
            while lo < hi && lines[lo].characterRange.length == 0 { lo += 1 }
            while hi > lo && lines[hi - 1].characterRange.length == 0 { hi -= 1 }
            guard lo < hi else {
                if let bottomY, lo < lines.count {
                    let base = frame.minY + lines[lo].typographicBounds.minY + lines[lo].glyphOrigin.y
                    if base > bottomY { return false }
                }
                return true
            }

            let startLoc = content.location(fragment.rangeInElement.location, offsetBy: lines[lo].characterRange.location)
                ?? fragment.rangeInElement.location
            let endLoc = content.location(fragment.rangeInElement.location, offsetBy: NSMaxRange(lines[hi - 1].characterRange))
                ?? fragment.rangeInElement.endLocation
            guard startLoc.compare(endLoc) == .orderedAscending,
                  let visibleRange = NSTextRange(location: startLoc, end: endLoc),
                  let clippedRange = visibleRange.intersection(range) else { return true }

            var cursor = lo
            manager.enumerateTextSegments(in: clippedRange, type: .standard, options: [.rangeNotRequired]) { _, segment, _, _ in
                guard segment.width > 0 else { return true }
                let midY = segment.midY
                while cursor + 1 < hi && frame.minY + lines[cursor].typographicBounds.maxY < midY {
                    cursor += 1
                }
                let line: NSTextLineFragment
                let curBounds = lines[cursor].typographicBounds.offsetBy(dx: frame.minX, dy: frame.minY)
                if curBounds.minY <= midY && midY <= curBounds.maxY {
                    line = lines[cursor]
                } else {
                    let middle = CGPoint(x: segment.midX, y: midY)
                    line = lines[lo..<hi].first { $0.typographicBounds.offsetBy(dx: frame.minX, dy: frame.minY).insetBy(dx: -1, dy: 0).contains(middle) }
                        ?? lines[cursor]
                }
                let baseline = origin.y + frame.minY + line.typographicBounds.minY + line.glyphOrigin.y
                out.append(Segment(left: origin.x + segment.minX, right: origin.x + segment.maxX, baseline: baseline))
                return true
            }
            return true
        }
        return out
    }

    /// The lines Core Text sets `text` in within `rect`, y down: wrapped at its width from its top, as a
    /// textarea's placeholder is drawn; or one line, placed at `alignment` (0 left, 1 right) and set at
    /// the top of `rect` or centred in it, as a single-line field's text is.
    static func segments(of text: NSAttributedString, in rect: CGRect, wraps: Bool,
                         alignment: CGFloat = 0, centered: Bool = false) -> [Segment] {
        guard text.length > 0, rect.width > 0 else { return [] }
        if !wraps {
            let line = CTLineCreateWithAttributedString(text)
            var ascent: CGFloat = 0, descent: CGFloat = 0, leading: CGFloat = 0
            let width = CGFloat(CTLineGetTypographicBounds(line, &ascent, &descent, &leading)) - CGFloat(CTLineGetTrailingWhitespaceWidth(line))
            guard width > 0 else { return [] }
            let left = rect.minX + (rect.width - width) * alignment
            let baseline = centered ? rect.midY + (ascent - descent) / 2 : rect.minY + ascent
            return [Segment(left: left, right: left + width, baseline: baseline)]
        }
        let setter = CTFramesetterCreateWithAttributedString(text)
        let frame = CTFramesetterCreateFrame(setter, CFRange(location: 0, length: 0),
                                             CGPath(rect: CGRect(origin: .zero, size: rect.size), transform: nil), nil)
        guard let lines = CTFrameGetLines(frame) as? [CTLine], !lines.isEmpty else { return [] }
        var origins = [CGPoint](repeating: .zero, count: lines.count)
        CTFrameGetLineOrigins(frame, CFRange(location: 0, length: 0), &origins)
        // Core Text's origins are y up from the bottom of the frame's rect.
        return zip(lines, origins).compactMap { line, origin in
            let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - CGFloat(CTLineGetTrailingWhitespaceWidth(line))
            guard width > 0 else { return nil }
            let left = rect.minX + origin.x
            return Segment(left: left, right: left + width, baseline: rect.minY + rect.height - origin.y)
        }
    }
}

#if os(macOS)
typealias FieldTextView = NSTextView
#else
typealias FieldTextView = UITextView
#endif

extension FieldTextView {
    /// Where its text container starts, in its own coordinates.
    var fieldTextOrigin: CGPoint {
        #if os(macOS)
        textContainerOrigin
        #else
        CGPoint(x: textContainerInset.left, y: textContainerInset.top)
        #endif
    }

    /// Draws `lines` under each line of its text, after it draws it: from its TextKit 2 layout, or,
    /// on the Mac, from the TextKit 1 layout a field editor AppKit has moved to.
    func drawFieldLines(_ lines: FieldLines) {
        guard let context = FieldDecorations.context, let font else { return }
        let clip = context.boundingBoxOfClipPath
        guard !clip.isNull, !clip.isEmpty, let reach = lines.verticalReach(font: font) else { return }
        let origin = fieldTextOrigin
        var segments: [FieldLines.Segment] = []
        if let manager = textLayoutManager, let content = manager.textContentManager {
            segments = FieldLines.segments(manager, in: content.documentRange, origin: origin, clip: clip, verticalReach: reach)
        } else {
            #if os(macOS)
            // Asked only where there is no TextKit 2 layout: asking moves a view to TextKit 1.
            guard let manager = layoutManager, let container = textContainer else { return }
            let clipY = clip.minY.isFinite && clip.maxY.isFinite
            let y0 = clipY ? max(0, clip.minY - origin.y - max(0, reach.maxY)) : 0
            let y1 = clipY ? clip.maxY - origin.y - min(0, reach.minY) : container.size.height
            guard !clipY || y1 > y0 else { return }
            let glyphs: NSRange
            if clipY {
                let x0 = clip.minX.isFinite ? clip.minX - origin.x : 0
                let w = clip.width.isFinite ? clip.width : container.size.width
                glyphs = manager.glyphRange(forBoundingRect: CGRect(x: x0, y: y0, width: max(1, w), height: y1 - y0), in: container)
            } else {
                glyphs = manager.glyphRange(for: container)
            }
            guard glyphs.length > 0 else { return }
            manager.enumerateLineFragments(forGlyphRange: glyphs) { rect, used, _, lineGlyphs, _ in
                guard used.width > 0 else { return }
                let baseline = origin.y + rect.minY + manager.location(forGlyphAt: lineGlyphs.location).y
                if clipY && (baseline + reach.maxY < clip.minY || baseline + reach.minY > clip.maxY) { return }
                segments.append(FieldLines.Segment(left: origin.x + used.minX, right: origin.x + used.maxX, baseline: baseline))
            }
            #endif
        }
        lines.stroke(segments, font: font, in: context)
    }
}

#if os(macOS)
extension NSTextFieldCell {
    /// Draws the input's own line (`fieldDrawnLines`) under the value or placeholder the cell has just
    /// drawn, where the field editor does not show it: on the line the cell sets its text on, the top
    /// of `titleRect(forBounds:)`, set in by the field editor's line fragment padding (`cssLine`). It
    /// is cut where the cell cuts its text, at that rect's sides, short of a search field's buttons.
    func drawFieldLines(withFrame cellFrame: NSRect, in controlView: NSView) {
        guard let node = fieldNode, let context = NSGraphicsContext.current?.cgContext else { return }
        let editor = (controlView as? NSTextField)?.currentEditor()
        let empty = editor.map { $0.string.isEmpty } ?? stringValue.isEmpty
        guard empty || editor == nil, let text = empty ? placeholderAttributedString : attributedStringValue,
              text.length > 0 else { return }
        let attributes = text.attributes(at: 0, effectiveRange: nil)
        guard let lines = node.fieldDrawnLines(currentColor: attributes[.foregroundColor] as? NSColor ?? node.fieldInk),
              let font = attributes[.font] as? NSFont ?? self.font else { return }
        // A secure field shows a bullet for each character.
        let shown = !empty && self is NSSecureTextFieldCell
            ? NSAttributedString(string: String(repeating: "\u{2022}", count: text.string.count), attributes: attributes)
            : text
        let side: CGFloat = switch alignment {
        case .right: 1
        case .center: 0.5
        default: 0
        }
        let title = titleRect(forBounds: cellFrame), rect = title.insetBy(dx: NodeView.editorPadding, dy: 0)
        context.saveGState()
        if !controlView.isFlipped {
            context.translateBy(x: 0, y: controlView.bounds.height)
            context.scaleBy(x: 1, y: -1)
        }
        // The whole cell's height: a thick line below the baseline may pass the text's rect.
        context.clip(to: CGRect(x: title.minX, y: cellFrame.minY, width: title.width, height: cellFrame.height))
        lines.stroke(FieldLines.segments(of: shown, in: rect, wraps: false, alignment: side), font: font, in: context)
        context.restoreGState()
    }
}

/// A single-line input's own decoration line (`fieldDrawnLines`) while it is edited. Drawn as an
/// overlay over both the session's `FieldEditor` (keeping `FieldEditor` without a `draw(_:)` override
/// so AppKit stays on TextKit 2) and AppKit's secure password editor, updating on every text edit.
final class EditorLinesView: NSView {
    /// The input's node, whose line it draws.
    weak var owner: NodeView?
    private var observer: NSObjectProtocol?
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        if let observer { NotificationCenter.default.removeObserver(observer) }
        observer = nil
        guard let storage = (superview as? NSTextView)?.textStorage else { return }
        observer = NotificationCenter.default.addObserver(forName: NSTextStorage.didProcessEditingNotification, object: storage, queue: nil) { [weak self] _ in
            guard Thread.isMainThread else { return } // the editor's text changes on the main thread
            MainActor.assumeIsolated { self?.needsDisplay = true }
        }
    }
    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }
    override func draw(_ dirtyRect: NSRect) {
        guard let owner, let editor = superview as? NSTextView,
              owner.editingEditor === editor, !editor.string.isEmpty,
              let lines = owner.fieldDrawnLines(currentColor: owner.fieldInk) else { return }
        editor.drawFieldLines(lines)
    }
}

extension NSTextView {
    /// Shows or redraws the `EditorLinesView` over its text that draws `owner`'s line; removes it for none.
    func showEditorLines(of owner: NodeView?) {
        let view = subviews.lazy.compactMap { $0 as? EditorLinesView }.first
        guard let owner else { view?.removeFromSuperview(); return }
        let lines = view ?? EditorLinesView()
        lines.owner = owner
        if subviews.last !== lines { addSubview(lines) }
        lines.frame = bounds
        lines.autoresizingMask = [.width, .height]
        lines.needsDisplay = true
    }
}
#endif

#if !os(macOS)
/// An input's own line (`fieldDrawnLines`), over the `UITextField` that draws its text in views of its
/// own: under the value it shows, editing or not, or its placeholder. Over them, as UIKit gives no
/// layer between its background and its text.
final class FieldLinesView: UIView {
    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        isOpaque = false
        backgroundColor = .clear
        contentMode = .redraw
    }
    required init?(coder: NSCoder) { nil }

    override func draw(_ rect: CGRect) {
        guard let field = superview as? TextField, let owner = field.owner, let font = field.font,
              let context = UIGraphicsGetCurrentContext() else { return }
        let side: CGFloat = switch field.textAlignment {
        case .right: 1
        case .center: 0.5
        case .natural: field.effectiveUserInterfaceLayoutDirection == .rightToLeft ? 1 : 0
        default: 0
        }
        let value = field.text ?? ""
        let ink: UIColor, box: CGRect, segments: [FieldLines.Segment]
        if value.isEmpty {
            guard let placeholder = field.attributedPlaceholder, placeholder.length > 0 else { return }
            ink = placeholder.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? UIColor ?? owner.fieldInk
            box = field.placeholderRect(forBounds: field.bounds)
            segments = FieldLines.segments(of: placeholder, in: box, wraps: false, alignment: side, centered: true)
        } else if field.isEditing {
            // Where the editor has laid it out and scrolled it to.
            ink = owner.fieldInk
            box = field.editingRect(forBounds: field.bounds)
            let all = field.textRange(from: field.beginningOfDocument, to: field.endOfDocument)
            let middle = (font.ascender + font.descender) / 2
            segments = (all.map { field.selectionRects(for: $0) } ?? []).compactMap { selection in
                let r = convert(selection.rect, from: field.textInputView)
                return r.width > 0 ? FieldLines.Segment(left: r.minX, right: r.maxX, baseline: r.midY + middle) : nil
            }
        } else {
            ink = owner.fieldInk
            box = field.textRect(forBounds: field.bounds)
            // A secure field shows a bullet for each character.
            let shown = field.isSecureTextEntry ? String(repeating: "\u{2022}", count: value.count) : value
            segments = FieldLines.segments(of: NSAttributedString(string: shown, attributes: field.defaultTextAttributes), in: box,
                                           wraps: false, alignment: side, centered: true)
        }
        guard let lines = owner.fieldDrawnLines(currentColor: ink) else { return }
        context.saveGState()
        // Clip horizontally to the text rect (clear of search icons and steppers)
        // while keeping the field's full vertical height so thick, double and wavy
        // underlines paint into vertical padding (matching macOS `NSTextFieldCell`).
        context.clip(to: CGRect(x: box.minX, y: bounds.minY, width: box.width, height: bounds.height))
        lines.stroke(segments, font: font, in: context)
        context.restoreGState()
    }
}

extension TextField {
    /// Shows, redraws or removes its `FieldLinesView`, kept over the views UIKit adds as it edits.
    func showFieldLines() {
        let shown = subviews.lazy.compactMap { $0 as? FieldLinesView }.first
        guard owner?.drawsFieldLines == true else { shown?.removeFromSuperview(); return }
        let lines = shown ?? FieldLinesView()
        if subviews.last !== lines { addSubview(lines) }
        lines.frame = bounds
        lines.setNeedsDisplay()
    }
}
#endif
