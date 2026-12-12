// @ref LLP 1051.000 D1 — inline frames are the union of the presented fragments.
import Foundation
import CoreText
import CExact
import ExactCore
#if os(macOS)
import AppKit
private typealias PlatformFont = NSFont
private typealias PlatformEdgeInsets = NSEdgeInsets
#else
import UIKit
private typealias PlatformFont = UIFont
private typealias PlatformEdgeInsets = UIEdgeInsets
#endif

extension Runtime {
    func setInlineGeometry(_ read: @escaping (UInt32) -> CGRect?, range: @escaping (UInt32, UInt32, UInt32) -> CGRect?,
                          metrics: @escaping (UInt32) -> [Double]?) {
        inlineFrame = read
        rangeFrame = range
        scrollMetrics = metrics
        let ctx = UInt(bitPattern: Unmanaged.passUnretained(self).toOpaque())
        on {
            exact_set_text_geometry(rt, Self.readInlineFrame, Self.readRangeFrame, Self.readScrollMetrics, UnsafeMutableRawPointer(bitPattern: ctx))
        }
    }

    private static let readScrollMetrics: ExactScrollMetricsFn = { ctx, id, out in
        guard let ctx, let out else { return 0 }
        let runtime = Unmanaged<Runtime>.fromOpaque(ctx).takeUnretainedValue()
        guard let values = Owner.shared.callMain({ runtime.scrollMetrics?(id) }), values.count == 6 else { return 0 }
        for (i, value) in values.enumerated() { out[i] = value }
        return 1
    }

    private static let readRangeFrame: ExactRangeFrameFn = { ctx, id, start, end in
        guard let ctx else { return ExactInlineFrame() }
        let runtime = Unmanaged<Runtime>.fromOpaque(ctx).takeUnretainedValue()
        return Owner.shared.callMain {
            guard let rect = runtime.rangeFrame?(id, start, end) else { return ExactInlineFrame() }
            return ExactInlineFrame(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height), available: 1)
        }
    }

    private static let readInlineFrame: ExactInlineFrameFn = { ctx, id in
        guard let ctx else { return ExactInlineFrame() }
        let runtime = Unmanaged<Runtime>.fromOpaque(ctx).takeUnretainedValue()
        return Owner.shared.callMain {
            guard let rect = runtime.inlineFrame?(id) else { return ExactInlineFrame() }
            return ExactInlineFrame(x: Double(rect.minX), y: Double(rect.minY), width: Double(rect.width), height: Double(rect.height), available: 1)
        }
    }
}

extension Presenter {
    private static func hasHiddenAncestor(_ view: PlatformView) -> Bool {
        var ancestor: PlatformView? = view
        while let current = ancestor {
            if current.isHidden { return true }
            ancestor = current.superview
        }
        return false
    }

    /// CSSOM offsets, scroll size and client size for any mounted, visible scrollport
    /// (LLP 1051.000 D1, #2785).
    func scrollMetrics(_ id: UInt32) -> [Double]? {
        guard let node = views[id], !node.cssVisibilityHidden, node.hasLayoutBox else { return nil }
        if node.textArea != nil { return textareaScrollMetrics(id) }
        guard node.establishesScrollport, node.window != nil, !Self.hasHiddenAncestor(node) else { return nil }
        if scrollFitOwed.contains(id) { ScrollEnd.whileClamping { node.fitScroll() } }
        return node.scrollMetricsValues()
    }

    func textareaScrollMetrics(_ id: UInt32) -> [Double]? {
        guard let node = views[id], let field = node.textArea, field.window != nil, !node.cssVisibilityHidden,
              !Self.hasHiddenAncestor(field) else { return nil }
        #if os(macOS)
        guard let scroll = node.textAreaScroll, let document = scroll.documentView else { return nil }
        scroll.layoutSubtreeIfNeeded()
        let point = scroll.contentView.bounds.origin, port = scroll.contentView.bounds.size, size = document.frame.size
        #else
        field.layoutIfNeeded()
        let inset = field.adjustedContentInset
        let point = CGPoint(x: field.contentOffset.x + inset.left, y: field.contentOffset.y + inset.top)
        let port = CGSize(width: max(0, field.bounds.width - inset.left - inset.right),
                          height: max(0, field.bounds.height - inset.top - inset.bottom))
        let size = field.contentSize
        #endif
        return [point.x, point.y, max(port.width, size.width), max(port.height, size.height), port.width, port.height].map(NodeView.cleanScrollMetric)
    }

    private static func isPlainTextInput(_ node: NodeView) -> Bool {
        TextInputLimit.isPlainText(node.props)
    }

    /// `rangeFrame` (LLP 1114.007): a textarea's or plain text input's UTF-16
    /// range as the platform last laid it out, in viewport points; collapsed,
    /// the caret's rectangle. Nil past the field's text, while text is marked,
    /// for non-plain-text inputs, or when the field is hidden. A Markdown
    /// reader answers its atoms' pills (LLP 1045.000 D7).
    func rangeFrame(_ id: UInt32, start: UInt32, end: UInt32) -> CGRect? {
        guard start <= end, let node = views[id], node.window != nil, !node.cssVisibilityHidden else { return nil }
        if node.textArea == nil, node.field == nil, node.usesAtomMarkup {
            guard !Self.hasHiddenAncestor(node), let rect = node.readerAtomFrame(Int(start), Int(end)) else { return nil }
            return InspectionGeometry.box(rect, of: node, viewport: viewport)
        }
        guard !node.isHidden, !node.fieldComposing, end <= node.fieldText.utf16.count else { return nil }
        if let field = node.textArea {
            guard !Self.hasHiddenAncestor(field) else { return nil }
            return textViewRangeFrame(field, start: Int(start), end: Int(end))
        }
        if let field = node.field {
            guard Self.isPlainTextInput(node), field.window != nil, !Self.hasHiddenAncestor(field),
                  !field.bounds.isEmpty else { return nil }
            return inputRangeFrame(field, start: Int(start), end: Int(end))
        }
        return nil
    }

    private func textViewRangeFrame(_ field: FieldTextView, start: Int, end: Int) -> CGRect? {
        // Each TextKit 2 segment's text box: its glyphs across and its font's
        // content area down (ascent over descent at the segment's baseline),
        // not the line fragment, which a paragraph's line height makes
        // taller (the grammar's, as Chrome and Linux answer; theme2's 22:27).
        guard let manager = field.textLayoutManager, let content = manager.textContentManager,
              let first = content.location(content.documentRange.location, offsetBy: start),
              let last = content.location(content.documentRange.location, offsetBy: end),
              let range = NSTextRange(location: first, end: last) else { return nil }
        manager.ensureLayout(for: range)
        #if os(macOS)
        let origin = field.textContainerOrigin
        guard let storage = field.textStorage else { return nil }
        #else
        let origin = CGPoint(x: field.textContainerInset.left, y: field.textContainerInset.top)
        let storage = field.textStorage
        #endif
        let length = storage.length
        #if os(tvOS)
        // tvOS has no `systemFontSize`; its body style is the system's text size there.
        let systemSize = PlatformFont.preferredFont(forTextStyle: .body).pointSize
        #else
        let systemSize = PlatformFont.systemFontSize
        #endif
        let fallback = field.font ?? field.typingAttributes[.font] as? PlatformFont ?? PlatformFont.systemFont(ofSize: systemSize)
        // A face's content area around `baseline` (its `baselineOffset`
        // raising it), as this host's CSS line box rounds it.
        #if os(macOS)
        let scale = field.pixelScale ?? 1
        #else
        let scale: CGFloat = 1
        #endif
        func area(_ face: PlatformFont, offset: CGFloat, baseline: CGFloat) -> (CGFloat, CGFloat) {
            let (ascent, descent) = CSSLineBox.content(face as CTFont, scale: scale)
            return (baseline - offset - ascent, baseline - offset + descent)
        }
        func face(at index: Int) -> (PlatformFont, CGFloat) {
            guard index >= 0, index < length else { return (fallback, 0) }
            let font = storage.attribute(.font, at: index, effectiveRange: nil) as? PlatformFont ?? fallback
            let offset = (storage.attribute(.baselineOffset, at: index, effectiveRange: nil) as? NSNumber).map { CGFloat($0.doubleValue) } ?? 0
            return (font, offset)
        }
        // The text box over `chars` at `baseline` (y down): every font run's
        // content area in it, or a caret's (the character after it, else
        // before, else the field's font).
        func extent(_ chars: NSRange, caret: Int, baseline: CGFloat) -> (CGFloat, CGFloat) {
            guard chars.length > 0 else {
                let (font, offset) = face(at: caret < length ? caret : caret - 1)
                return area(font, offset: offset, baseline: baseline)
            }
            var (top, bottom) = (CGFloat.infinity, -CGFloat.infinity)
            var at = chars.location
            while at < NSMaxRange(chars) {
                var run = NSRange()
                _ = storage.attributes(at: at, longestEffectiveRange: &run, in: chars)
                let (font, offset) = face(at: at)
                let (t, b) = area(font, offset: offset, baseline: baseline)
                (top, bottom) = (min(top, t), max(bottom, b))
                at = max(NSMaxRange(run), at + 1)
            }
            return (top, bottom)
        }
        let offset = { (location: NSTextLocation) in content.offset(from: content.documentRange.location, to: location) }
        var result = CGRect.null
        // An empty range's `.selection` segment is the insertion point's;
        // TextKit gives each its baseline from the segment's top.
        manager.enumerateTextSegments(in: range, type: start == end ? .selection : .standard, options: []) { segment, rect, baseline, _ in
            let from = segment.map { offset($0.location) } ?? start, to = segment.map { offset($0.endLocation) } ?? from
            let (top, bottom) = extent(NSRange(location: from, length: max(0, to - from)), caret: from, baseline: rect.minY + baseline)
            result = result.union(CGRect(x: rect.minX + origin.x, y: top + origin.y, width: rect.width, height: bottom - top))
            return true
        }
        // No segment (an empty field TextKit has laid nothing out for): the
        // caret's place, and its text box at the line's baseline.
        if result.isNull, start == end, let fragment = manager.textLayoutFragment(for: first) {
            let line = fragment.textLineFragments.last
            let baseline = fragment.layoutFragmentFrame.minY + (line.map { $0.typographicBounds.minY + $0.glyphOrigin.y } ?? 0)
            let (top, bottom) = extent(NSRange(location: start, length: 0), caret: start, baseline: baseline)
            let x = fragment.layoutFragmentFrame.minX + (line?.locationForCharacter(at: 0).x ?? 0)
            result = CGRect(x: x + origin.x, y: top + origin.y, width: 0, height: bottom - top)
        }
        guard !result.isNull, !result.isInfinite else { return nil }
        if start == end { result.size.width = 0 }
        return InspectionGeometry.box(result, of: field, viewport: viewport)
    }

    /// Core Text measurement of a single-line attributed string inside `rect`
    /// (y down), used for an unfocused `NSTextField` or `UITextField`.
    private static func singleLineLineRange(_ attributed: NSAttributedString, font: PlatformFont, in rect: CGRect,
                                            alignment: CGFloat, centered: Bool, scale: CGFloat,
                                            start: Int, end: Int) -> CGRect? {
        guard start >= 0, start <= end, end <= attributed.length else { return nil }
        let (ascent, descent) = CSSLineBox.content(font as CTFont, scale: scale)
        let height = ascent + descent
        guard height > 0 else { return nil }
        let top = centered ? rect.midY - height / 2 : rect.minY
        if attributed.length == 0 {
            return CGRect(x: rect.minX + rect.width * alignment, y: top, width: 0, height: height)
        }
        let line = CTLineCreateWithAttributedString(attributed)
        let lineWidth = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil))
        let originX = rect.minX + (rect.width - lineWidth) * alignment
        if start == end {
            let x = CTLineGetOffsetForStringIndex(line, start, nil)
            return CGRect(x: originX + x, y: top, width: 0, height: height)
        }
        var minX = CGFloat.infinity, maxX = -CGFloat.infinity
        if let runs = CTLineGetGlyphRuns(line) as? [CTRun] {
            for run in runs {
                let range = CTRunGetStringRange(run)
                let lo = max(start, range.location), hi = min(end, range.location + range.length)
                guard lo < hi else { continue }
                let a = CTLineGetOffsetForStringIndex(line, lo, nil)
                let b = CTLineGetOffsetForStringIndex(line, hi, nil)
                minX = min(minX, min(a, b))
                maxX = max(maxX, max(a, b))
            }
        }
        if !minX.isFinite || !maxX.isFinite {
            let a = CTLineGetOffsetForStringIndex(line, start, nil)
            let b = CTLineGetOffsetForStringIndex(line, end, nil)
            minX = min(a, b); maxX = max(a, b)
        }
        return CGRect(x: originX + minX, y: top, width: max(0, maxX - minX), height: height)
    }

    #if os(macOS)
    private func inputRangeFrame(_ field: NSTextField, start: Int, end: Int) -> CGRect? {
        if let editor = field.currentEditor() as? NSTextView {
            guard !editor.hasMarkedText() else { return nil }
            if editor.textLayoutManager != nil {
                return textViewRangeFrame(editor, start: start, end: end)
            }
            return textKit1RangeFrame(editor, fallbackFont: field.font, start: start, end: end)
        }
        guard let cell = field.cell as? NSTextFieldCell else { return nil }
        let title = cell.titleRect(forBounds: field.bounds)
        let rect = title.insetBy(dx: NodeView.editorPadding, dy: 0)
        guard rect.width >= 0, rect.height > 0 else { return nil }
        let font = field.font ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let attributed: NSAttributedString
        if field.attributedStringValue.length > 0 {
            attributed = field.attributedStringValue
        } else {
            attributed = NSAttributedString(string: field.stringValue, attributes: [.font: font])
        }
        let side: CGFloat = switch field.alignment {
        case .right: 1
        case .center: 0.5
        case .natural: field.userInterfaceLayoutDirection == .rightToLeft ? 1 : 0
        default: 0
        }
        let scale = field.pixelScale ?? 1
        guard let local = Self.singleLineLineRange(attributed, font: font, in: rect, alignment: side,
                                                   centered: false, scale: scale, start: start, end: end) else { return nil }
        return InspectionGeometry.box(local, of: field, viewport: viewport)
    }

    /// TextKit 1 fallback for AppKit's shared `NSTextField` field editor.
    private func textKit1RangeFrame(_ editor: NSTextView, fallbackFont: NSFont?, start: Int, end: Int) -> CGRect? {
        guard let manager = editor.layoutManager, let container = editor.textContainer,
              let storage = editor.textStorage, end <= storage.length else { return nil }
        manager.ensureLayout(for: container)
        let origin = editor.textContainerOrigin
        let scale = editor.pixelScale ?? 1
        let fallback = editor.font ?? fallbackFont ?? NSFont.systemFont(ofSize: NSFont.systemFontSize)
        let (fallbackAscent, fallbackDescent) = CSSLineBox.content(fallback as CTFont, scale: scale)
        let fallbackHeight = fallbackAscent + fallbackDescent
        if storage.length == 0 {
            let extra = manager.extraLineFragmentRect
            let used = manager.extraLineFragmentUsedRect
            let x = (extra.width > 0 ? used.minX : container.lineFragmentPadding) + origin.x
            let y = (extra.height > 0 ? extra.minY : 0) + origin.y
            return InspectionGeometry.box(CGRect(x: x, y: y, width: 0, height: fallbackHeight), of: editor, viewport: viewport)
        }
        let charRange = NSRange(location: start, length: end - start)
        let glyphRange = manager.glyphRange(forCharacterRange: charRange, actualCharacterRange: nil)
        let sampleGlyph = min(glyphRange.location, max(0, manager.numberOfGlyphs - 1))
        let lineRect = manager.lineFragmentRect(forGlyphAt: sampleGlyph, effectiveRange: nil)
        let baseline = lineRect.minY + manager.location(forGlyphAt: sampleGlyph).y
        let fontIndex = start < storage.length ? start : max(0, storage.length - 1)
        let font = storage.attribute(.font, at: fontIndex, effectiveRange: nil) as? NSFont ?? fallback
        let (ascent, descent) = CSSLineBox.content(font as CTFont, scale: scale)
        let top = origin.y + baseline - ascent, height = ascent + descent
        if start == end {
            if let window = editor.window {
                let screen = editor.firstRect(forCharacterRange: charRange, actualRange: nil)
                if !screen.isNull, !screen.isInfinite, screen.height > 0 {
                    let local = editor.convert(window.convertFromScreen(screen), from: nil)
                    if local.minX.isFinite, local.minY.isFinite {
                        return InspectionGeometry.box(CGRect(x: local.minX, y: top, width: 0, height: height), of: editor, viewport: viewport)
                    }
                }
            }
            let x: CGFloat
            if start == storage.length {
                x = origin.x + manager.lineFragmentUsedRect(forGlyphAt: sampleGlyph, effectiveRange: nil).maxX
            } else {
                x = origin.x + manager.boundingRect(forGlyphRange: NSRange(location: sampleGlyph, length: 1), in: container).minX
            }
            return InspectionGeometry.box(CGRect(x: x, y: top, width: 0, height: height), of: editor, viewport: viewport)
        }
        var result = CGRect.null
        manager.enumerateEnclosingRects(forGlyphRange: glyphRange, withinSelectedGlyphRange: NSRange(location: NSNotFound, length: 0), in: container) { rect, _ in
            guard rect.width > 0 else { return }
            result = result.union(CGRect(x: origin.x + rect.minX, y: top, width: rect.width, height: height))
        }
        guard !result.isNull, !result.isInfinite else { return nil }
        return InspectionGeometry.box(result, of: editor, viewport: viewport)
    }
    #else
    private func inputRangeFrame(_ field: UITextField, start: Int, end: Int) -> CGRect? {
        guard !field.isSecureTextEntry else { return nil }
        #if os(tvOS)
        let defaultFont = UIFont.preferredFont(forTextStyle: .body)
        #else
        let defaultFont = UIFont.systemFont(ofSize: UIFont.systemFontSize)
        #endif
        let font = field.font ?? defaultFont
        if field.isEditing {
            guard field.markedTextRange == nil else { return nil }
            field.layoutIfNeeded()
            guard let from = field.position(from: field.beginningOfDocument, offset: start),
                  let to = start == end ? from : field.position(from: field.beginningOfDocument, offset: end) else { return nil }
            let (ascent, descent) = CSSLineBox.content(font as CTFont)
            let textHeight = ascent + descent
            if start == end {
                var rect = field.caretRect(for: from)
                guard !rect.isNull, !rect.isInfinite, rect.minX.isFinite, rect.minY.isFinite, rect.height > 0 else { return nil }
                rect = CGRect(x: rect.minX, y: rect.midY - textHeight / 2, width: 0, height: textHeight)
                return InspectionGeometry.box(rect, of: field.textInputView, viewport: viewport)
            }
            guard let range = field.textRange(from: from, to: to) else { return nil }
            var rect = field.selectionRects(for: range).map(\.rect)
                .filter { !$0.isNull && !$0.isInfinite && $0.width > 0 && $0.height > 0 }
                .reduce(CGRect.null) { $0.union($1) }
            if rect.isNull {
                let first = field.firstRect(for: range)
                if !first.isNull, !first.isInfinite, first.height > 0 { rect = first }
            }
            guard !rect.isNull, !rect.isInfinite, rect.minX.isFinite, rect.minY.isFinite,
                  rect.width >= 0, rect.height > 0 else { return nil }
            rect = CGRect(x: rect.minX, y: rect.midY - textHeight / 2, width: rect.width, height: textHeight)
            return InspectionGeometry.box(rect, of: field.textInputView, viewport: viewport)
        }
        let box = field.textRect(forBounds: field.bounds)
        guard box.width >= 0, box.height > 0 else { return nil }
        let value = field.text ?? ""
        let attributed: NSAttributedString
        if let attr = field.attributedText, attr.length == value.utf16.count, attr.length > 0 {
            attributed = attr
        } else {
            var attrs = field.defaultTextAttributes
            if attrs[.font] == nil { attrs[.font] = font }
            attributed = NSAttributedString(string: value, attributes: attrs)
        }
        let side: CGFloat = switch field.textAlignment {
        case .right: 1
        case .center: 0.5
        case .natural: field.effectiveUserInterfaceLayoutDirection == .rightToLeft ? 1 : 0
        default: 0
        }
        guard let local = Self.singleLineLineRange(attributed, font: font, in: box, alignment: side,
                                                   centered: true, scale: 1, start: start, end: end) else { return nil }
        return InspectionGeometry.box(local, of: field, viewport: viewport)
    }
    #endif

    func inlineFrame(_ id: UInt32) -> CGRect? {
        guard let run = inlineText(id), let owner = textHost(id), owner.window != nil else { return nil }
        let rect = owner.inlineRects(run).map { InspectionGeometry.box($0, of: owner, viewport: viewport) }
            .reduce(CGRect.null) { $0.union($1) }
        return rect.isNull ? nil : rect
    }
}

extension NodeView {
    static func cleanScrollMetric(_ value: CGFloat) -> Double {
        let d = Double(value)
        return d == 0 ? 0 : d
    }

    /// Mirrors `is_scrollport` in `host/apple/src/geometry.rs` (CSS Overflow 3 §3).
    var establishesScrollport: Bool {
        switch kind {
        case "view", "scroll", "list", "text", "button":
            if semanticTag == "hr" || semanticTag == "option" { return false }
            if presenter?.tableGrid.sizes[id] != nil || presenter?.tableGrid.places[id] != nil { return false }
            if ["thead", "tbody", "tfoot"].contains(semanticTag), style["display"] == nil, owningTable?.tableSize != nil { return false }
            let ox = style["overflow_x"]?.string ?? "visible"
            let defaultY = (kind == "scroll" || kind == "list") ? "auto" : "visible"
            let oy = style["overflow_y"]?.string ?? defaultY
            let scrolls = { (axis: String) in axis == "auto" || axis == "scroll" || axis == "hidden" }
            return scrolls(ox) || scrolls(oy)
        default:
            return false
        }
    }

    private var scrollBorderInsets: PlatformEdgeInsets {
        let uniform = number("border_width")
        return PlatformEdgeInsets(
            top: number("border_width_top", uniform),
            left: number("border_width_left", uniform),
            bottom: number("border_width_bottom", uniform),
            right: number("border_width_right", uniform)
        )
    }

    /// Six CSSOM scroll metrics (`[scrollLeft, scrollTop, scrollWidth, scrollHeight, clientWidth, clientHeight]`),
    /// shared with `sendScrollEvent()` so reads and `scroll=` events agree before and after scrolling.
    func scrollMetricsValues() -> [Double] {
        #if os(macOS)
        if let sv = scroll {
            if sv.contentView.bounds.size == .zero && !sv.bounds.isEmpty { sv.tile() }
            return liveScrollMetrics(sv)
        }
        #else
        if let sv = scrollView {
            if groupedOwner, sv.layer.needsLayout() || sv.contentSize == .zero { sv.layoutIfNeeded() }
            return liveScrollMetrics(sv)
        }
        #endif
        let box = laidOutBox.size, b = scrollBorderInsets
        let port = CGSize(width: max(0, box.width - b.left - b.right),
                          height: max(0, box.height - b.top - b.bottom))
        let range = CGSize(width: max(0, content.width - box.width),
                           height: max(0, content.height - box.height))
        return [0, 0, port.width + range.width, port.height + range.height,
                port.width, port.height].map(Self.cleanScrollMetric)
    }

    #if os(macOS)
    func liveScrollMetrics(_ sv: ChainingScrollView) -> [Double] {
        let b = scrollBorderInsets
        if sv.zoom != nil {
            let clip = sv.contentView, i = sv.contentInsets, z = sv.magnification, o = clip.bounds.origin
            let document = sv.documentView?.frame.size ?? .zero
            let rawPort = clip.frame.size
            let port = CGSize(width: max(0, rawPort.width - b.left - b.right),
                              height: max(0, rawPort.height - b.top - b.bottom))
            let rawExtent = CGSize(width: max(rawPort.width, i.left + document.width * z + i.right),
                                   height: max(rawPort.height, i.top + document.height * z + i.bottom))
            let extent = CGSize(width: port.width + max(0, rawExtent.width - rawPort.width),
                                height: port.height + max(0, rawExtent.height - rawPort.height))
            return [o.x * z + i.left, o.y * z + i.top, extent.width, extent.height,
                    port.width, port.height].map(Self.cleanScrollMetric)
        }
        let raw = sv.contentView.bounds.origin, r = sv.scrollRange
        let point = NSPoint(x: raw.x - sv.contentShift.x - r.minX, y: raw.y - sv.contentShift.y - r.minY)
        // CSS's extents (`ScrollEvent`): the unobstructed padding-box port, and the port plus the
        // range the clip view clamps to, so at the end `scrollHeight - scrollTop - clientHeight` is 0 (chat F4).
        let vis = sv.visibleScrollport.size
        let port = CGSize(width: max(0, vis.width - b.left - b.right),
                          height: max(0, vis.height - b.top - b.bottom))
        let range = CGSize(width: max(0, r.maxX - r.minX), height: max(0, r.maxY - r.minY))
        return [point.x, point.y, port.width + range.width, port.height + range.height,
                port.width, port.height].map(Self.cleanScrollMetric)
    }
    #else
    func liveScrollMetrics(_ sv: UIScrollView) -> [Double] {
        let left = scrollLeftInset(sv), top = scrollTopInset(sv), shift = (sv as? ScrollView)?.contentShift ?? .zero
        let point = CGPoint(x: sv.contentOffset.x + left, y: sv.contentOffset.y + top)
        // CSS's extents (`ScrollEvent`): the padding-box port inside UI insets (native padding
        // and footer room remain content), and the port plus the range UIKit clamps a settled
        // offset to, so at the end `scrollHeight - scrollTop - clientHeight` is 0 (chat F4). The port loses the
        // borders still inside the scroll view's frame (`portBorder`).
        let inset = sv.adjustedContentInset, rawPort = scrollPort(sv).size, b = portBorder
        let port = CGSize(width: max(0, rawPort.width - b.left - b.right),
                          height: max(0, rawPort.height - b.top - b.bottom))
        let range = CGSize(width: max(0, sv.contentSize.width + inset.right - sv.bounds.width + left + shift.x),
                           height: max(0, sv.contentSize.height + inset.bottom - sv.bounds.height + top + shift.y))
        return [point.x, point.y, port.width + range.width, port.height + range.height,
                port.width, port.height].map(Self.cleanScrollMetric)
    }
    #endif
}

#if EXACT_AGENT
extension Agent {
    #if os(macOS)
    func inlineLayout() -> [[String: Any]] {
        presenter.inlineOwners.keys.sorted().compactMap { id in
            guard let r = presenter.inlineFrame(id) else { return nil }
            return ["id": Int(id), "x": Self.r2(r.minX), "y": Self.r2(r.minY), "w": Self.r2(r.width), "h": Self.r2(r.height)]
        }
    }
    #else
    func inlineLayout(scrolls: PresentedScrolls? = nil) -> [[String: Any]] {
        let scrolls = scrolls ?? PresentedScrolls(presenter.viewport)
        return presenter.inlineOwners.keys.sorted().compactMap { id in
            guard let owner = presenter.textHost(id), let frame = presenter.inlineFrame(id) else { return nil }
            let shift = scrolls.shift(of: owner)
            let r = frame.offsetBy(dx: shift.x, dy: shift.y)
            return ["id": Int(id), "x": Self.r2(r.minX), "y": Self.r2(r.minY), "w": Self.r2(r.width), "h": Self.r2(r.height)]
        }
    }
    #endif
}
#endif

extension NodeView {
    /// The glyph that `index` is in, in `line`'s coordinates: its left and
    /// right, whether it runs right to left, and the inline boxes' room
    /// kerned after it (`exactEdgeRoom`), which its advance includes.
    static func glyph(_ line: CTLine, at index: Int) -> (lo: CGFloat, hi: CGFloat, rtl: Bool, room: CGFloat)? {
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let range = CTRunGetStringRange(run), count = CTRunGetGlyphCount(run)
            guard count > 0, index >= range.location, index < range.location + range.length else { continue }
            var indices = [CFIndex](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            CTRunGetStringIndices(run, CFRange(), &indices)
            CTRunGetPositions(run, CFRange(), &positions)
            CTRunGetAdvances(run, CFRange(), &advances)
            // The glyph whose characters start nearest at or before it.
            guard let g = indices.indices.filter({ indices[$0] <= index }).max(by: { indices[$0] < indices[$1] }) else { return nil }
            let a = positions[g].x, b = a + advances[g].width
            let room = (CTRunGetAttributes(run) as NSDictionary)[NSAttributedString.Key.exactEdgeRoom] as? CGFloat ?? 0
            return (min(a, b), max(a, b), CTRunGetStatus(run).contains(.rightToLeft), room)
        }
        return nil
    }

    /// Where the inline box over UTF-16 `extent` is across `line`, in the
    /// line's coordinates: its glyphs, less the room kerned on them
    /// (`exactEdgeRoom`), and the room beside its runs where the line draws
    /// it (`placedRooms`): all of each inner run's and, at its own start and
    /// end, `before` and `after` of it, beside its text. With `hangs`, the
    /// line's trailing white space hangs and has none. Pieces that touch are
    /// one.
    static func boxSpans(_ line: CTLine, _ extent: NSRange, before: CGFloat, after: CGFloat, hangs: Bool,
                         boxId: UInt32 = 0, boxClone: Bool = false, runs: [Run] = []) -> [ClosedRange<CGFloat>] {
        var pieces: [(CGFloat, CGFloat)] = []
        // Past the line's width under an `ltr` base, left of its pen under `rtl` (CoreText's).
        let trailing = hangs ? CGFloat(CTLineGetTrailingWhitespaceWidth(line)) : 0
        let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - trailing
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            let count = CTRunGetGlyphCount(run)
            guard count > 0 else { continue }
            var indices = [CFIndex](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            CTRunGetStringIndices(run, CFRange(), &indices)
            CTRunGetPositions(run, CFRange(), &positions)
            CTRunGetAdvances(run, CFRange(), &advances)
            let attributes = CTRunGetAttributes(run) as NSDictionary
            let room = attributes[NSAttributedString.Key.exactEdgeRoom] as? CGFloat ?? 0
            let rtlBase = (attributes[NSAttributedString.Key.paragraphStyle] as? NSParagraphStyle)?.baseWritingDirection == .rightToLeft
            let reach = (0..<count).max { positions[$0].x + advances[$0].width < positions[$1].x + advances[$1].width }
            for i in 0..<count where NSLocationInRange(indices[i], extent) {
                let a = positions[i].x, b = a + advances[i].width
                let (lo, hi) = (min(a, b), max(a, b) - (i == reach ? room : 0))
                if trailing > 0, hi > lo, rtlBase ? lo < -0.001 : lo > width - 0.001 { continue }
                pieces.append((lo, hi))
            }
        }
        for room in TextEngine.placedRooms(line) where NSIntersectionRange(room.run.range, extent) == room.run.range {
            let raw: CGFloat
            let cloneReach = runs.indices.contains(room.run.index)
                ? runs[room.run.index].cloneReaches.first(where: { $0.box == boxId }) : nil
            switch room.kind {
            case .start:
                raw = room.run.range.location == extent.location ? before : room.width
            case .end:
                raw = NSMaxRange(room.run.range) == NSMaxRange(extent) ? after : room.width
            case .cloneStart:
                raw = cloneReach?.start ?? (boxClone ? before : 0)
            case .cloneEnd:
                raw = cloneReach?.end ?? (boxClone ? after : 0)
            case .joinStart:
                raw = extent.location < room.run.range.location ? (cloneReach?.joinStart ?? (boxClone ? before : 0)) : 0
            case .joinEnd:
                raw = NSMaxRange(extent) > NSMaxRange(room.run.range) ? (cloneReach?.joinEnd ?? (boxClone ? after : 0)) : 0
            }
            let w = min(room.width, raw)
            guard w > 0 else { continue }
            let lo = room.textLeft ? room.x : room.x + room.width - w
            pieces.append((lo, lo + w))
        }
        var merged: [ClosedRange<CGFloat>] = []
        for (lo, hi) in pieces.sorted(by: { $0.0 < $1.0 }) where hi >= lo {
            if let last = merged.last, lo <= last.upperBound + 0.01 {
                merged[merged.count - 1] = last.lowerBound...max(last.upperBound, hi)
            } else { merged.append(lo...hi) }
        }
        return merged
    }

    /// The start of the first rendered text baseline in the paragraph view's coordinates.
    func firstPaintedBaseline(_ run: InlineText?) -> CGPoint? {
        guard isParagraph, let text else { return nil }
        let box = paragraphBox()
        #if os(macOS)
        if let reader = readerParagraph {
            guard run == nil, reader.hasPixels, let geometry = reader.accepted?.metadata,
                  let first = geometry.baselines.first else { return nil }
            return CGPoint(x: box.minX, y: box.minY + geometry.source.painted(first))
        }
        let scale = pixelScale ?? 1
        #else
        let scale = traitCollection.displayScale
        #endif
        guard let paragraph = paragraphLayout() else { return nil }
        if let run {
            guard run.range.length > 0, let rect = inlineRects(run).first(where: { $0.width > 0 }) else { return nil }
            let fit = props["fitScale"].flatMap(Float.init) ?? 1
            let font = text.font(run.run(dark: drawsDark).scaled(fit)) as CTFont
            let (above, _) = CSSLineBox.content(font, scale: paragraph.lineScale)
            return CGPoint(x: rect.minX, y: rect.minY + above + run.lightRun.backgroundAbove)
        }
        guard let line = paragraph.lines.firstIndex(where: { CTLineGetGlyphCount($0) > 0 }) else { return nil }
        var point = CGPoint(x: box.minX + paragraph.origin(line, align: paragraphSpec().align, width: box.width),
                            y: TextEngine.paintedLine(paragraph.baselines[line], top: box.minY, scale: scale, lineScale: paragraph.lineScale))
        if let fragments = columnRecord?.fragments, !fragments.isEmpty {
            guard let fragment = fragments.first(where: { $0.lines.contains(line) }) else { return nil }
            point.x += fragment.dx
            point.y += fragment.dy
        }
        return point
    }

    func inlineBounds(_ run: InlineText) -> CGRect? {
        let rect = inlineRects(run).reduce(CGRect.null) { $0.union($1) }
        return rect.isNull ? nil : rect
    }

    func inlineRects(_ run: InlineText) -> [CGRect] {
        inlineFragmentRects(run, clipToFragment: false)
    }

    func inlineFragmentRects(_ run: InlineText, clipToFragment: Bool) -> [CGRect] {
        guard let text else { return [] }
        let spec = paragraphSpec()
        // Source ranges precede whitespace collapse and inserted hyphens.
        let start = spec.source.collapsed(run.range.location), end = spec.source.collapsed(NSMaxRange(run.range))
        let fit = props["fitScale"].flatMap(Float.init) ?? 1
        let r = run.lightRun
        // A run with no text: the room kerned after its place (`Spec.roomPast`).
        let past = run.range.length == 0 ? inlineText.filter(\.paints).firstIndex { $0.id == run.id }
            .flatMap { spec.runs.indices.contains($0) ? spec.roomPast($0) : nil } : nil
        return shapedRects(start, end, empty: run.range.length == 0, font: text.font(run.run(dark: drawsDark).scaled(fit)) as CTFont,
                           reach: (r.backgroundBefore, r.backgroundAfter, r.backgroundAbove, r.backgroundBelow), past: past ?? 0,
                           boxId: run.id, boxClone: r.boxDecorationBreakClone, clipToFragment: clipToFragment)
    }

    /// `run`'s per-line boxes clipped to their column fragments and grown by
    /// its `-exact-hit-slop` (matches `PaintedInline::slop_run_at`).
    func inlineSlopRects(_ run: InlineText) -> [CGRect] {
        guard run.hasHitSlop else { return [] }
        return inlineFragmentRects(run, clipToFragment: true).compactMap { rect in
            let grown = run.hitSlop.grow(rect)
            return grown.width > 0 && grown.height > 0 ? grown : nil
        }
    }

    /// `run`'s hit area: its slop-grown fragments when it has slop, else its line boxes.
    func inlineHitRects(_ run: InlineText) -> [CGRect] {
        run.hasHitSlop ? inlineSlopRects(run) : inlineFragmentRects(run, clipToFragment: true)
    }

    /// Outer hit bounds of eligible inline runs' hit slop in this paragraph,
    /// clipped to `ownBox` when the paragraph clips its overflow.
    var inlineHitSlopBounds: CGRect? {
        guard isParagraph, hasInlineHitSlop else { return nil }
        var union = CGRect.null
        for run in inlineText where run.hasHitSlop && isInlinePointerTarget(run) {
            for rect in inlineSlopRects(run) { union = union.union(rect) }
        }
        guard !union.isNull else { return nil }
        if clipsOwnOverflow {
            union = union.intersection(ownBox)
            guard !union.isNull, !union.isEmpty else { return nil }
        }
        return union
    }

    /// Whether `point` lies inside any eligible inline run's hit slop in this paragraph.
    func inlineSlopContains(_ point: CGPoint) -> Bool {
        guard isParagraph, hasInlineHitSlop else { return false }
        if clipsOwnOverflow && !ownBox.contains(point) { return false }
        for run in inlineText where run.hasHitSlop && isInlinePointerTarget(run) {
            if inlineSlopRects(run).contains(where: { $0.contains(point) }) { return true }
        }
        return false
    }

    /// The fragments of the shaped text `start..<end` as the paragraph lays it
    /// out, each its line's slice of `font`'s content area. With `reach`, an
    /// inline box's reach past its text (`InlineBackground.reach`), each its
    /// slice of that box's border box instead (CSS 2 §10.6.1, §8.6), as
    /// WebKit's `getClientRects` answers (`boxSpans`), every slice `above`
    /// and `below` its content area. An empty range's box stands either side
    /// of its place, `past` before the end of the room kerned on the
    /// character before it.
    func shapedRects(_ start: Int, _ end: Int, empty: Bool, font: CTFont, line onlyLine: Int? = nil,
                     reach: (before: CGFloat, after: CGFloat, above: CGFloat, below: CGFloat)? = nil, past: CGFloat = 0,
                     boxId: UInt32 = 0, boxClone: Bool = false, clipToFragment: Bool = false) -> [CGRect] {
        guard let paragraph = paragraphLayout() else { return [] }
        let spec = paragraphSpec(), box = paragraphBox()
        let (ascent, descent) = CSSLineBox.content(font, scale: paragraph.lineScale)
        let (above, below) = (ascent + (reach?.above ?? 0), descent + (reach?.below ?? 0))
        #if os(iOS) || os(tvOS)
        let scale = traitCollection.displayScale
        #else
        let scale = pixelScale ?? 1
        #endif
        var placedEmpty = false
        return paragraph.lines.indices.flatMap { index -> [CGRect] in
            if let onlyLine, index != onlyLine { return [] }
            let line = paragraph.lines[index], range = CTLineGetStringRange(line)
            let lo = max(start, range.location), hi = min(end, range.location + range.length)
            if empty {
                guard !placedEmpty, start >= range.location, start <= range.location + range.length else { return [] }
                placedEmpty = true
            } else if hi <= lo { return [] }
            let x = box.minX + paragraph.origin(index, align: spec.align, width: box.width)
            let y = TextEngine.paintedLine(paragraph.baselines[index], top: box.minY, scale: scale, lineScale: paragraph.lineScale) - above
            let spans: [ClosedRange<CGFloat>]
            if empty {
                // After the glyph before it, whose advance has its room, as the painter places it.
                let anchor = lo > range.location ? Self.glyph(line, at: lo - 1) : nil
                let rtl = anchor?.rtl == true
                let place = anchor.map { rtl ? $0.lo + past : $0.hi - past } ?? CTLineGetOffsetForStringIndex(line, lo, nil)
                let (before, after) = rtl ? (reach?.after ?? 0, reach?.before ?? 0) : (reach?.before ?? 0, reach?.after ?? 0)
                spans = [place - before...place + after]
            } else if let reach {
                spans = Self.boxSpans(line, NSRange(location: start, length: end - start), before: reach.before, after: reach.after,
                                      hangs: spec.whiteSpace != 1 && spec.whiteSpace != 4,
                                      boxId: boxId, boxClone: boxClone, runs: spec.runs)
                if spans.isEmpty { return [] }
            } else { spans = TextEngine.selectionSpans(line, range: NSRange(location: lo, length: hi - lo)) }
            return spans.compactMap { span in
                var rect = CGRect(x: x + span.lowerBound, y: y, width: span.upperBound - span.lowerBound, height: above + below)
                // An empty inline box keeps its insertion point and font height.
                // A nonempty run covering only hanging wrap space has no fragment.
                // Hanging white space has no fragment: past the line's width
                // under an `ltr` base, left of its pen under `rtl` (CoreText's).
                if !empty && reach == nil && spec.whiteSpace != 1 && spec.whiteSpace != 4 {
                    let trailing = CGFloat(CTLineGetTrailingWhitespaceWidth(line))
                    let width = CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil)) - trailing
                    let start = max(rect.minX, x), end = min(rect.maxX, x + width)
                    guard end > start else { return nil }
                    rect.origin.x = start; rect.size.width = end - start
                }
                if let fragments = columnRecord?.fragments, !fragments.isEmpty {
                    guard let fragment = fragments.first(where: { $0.lines.contains(index) }) else { return nil }
                    rect = rect.offsetBy(dx: fragment.dx, dy: fragment.dy)
                    if clipToFragment {
                        // Preserve in-clip zero-width insertion rects until after slop growth.
                        let clip = fragment.rect
                        guard clip.width > 0, clip.height > 0 else { return nil }
                        let y0 = max(rect.minY, clip.minY), y1 = min(rect.maxY, clip.maxY)
                        guard y1 > y0 else { return nil }
                        if rect.width == 0 {
                            guard rect.minX >= clip.minX, rect.minX <= clip.maxX else { return nil }
                            rect = CGRect(x: rect.minX, y: y0, width: 0, height: y1 - y0)
                        } else {
                            let x0 = max(rect.minX, clip.minX), x1 = min(rect.maxX, clip.maxX)
                            guard x1 > x0 else { return nil }
                            rect = CGRect(x: x0, y: y0, width: x1 - x0, height: y1 - y0)
                        }
                    }
                }
                return rect
            }
        }
    }
}
