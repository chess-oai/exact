// @ref LLP 1115.000 D7.9 — the I-beam over selectable text, from the page's
// one tracking area and the hit test a pointer move already makes.
#if os(macOS)
import AppKit

extension Presenter {
    /// The pointer moved, or what lies under it did, and `leaf` is the node
    /// the page's hit test found there (`hoverAt`). Over text a drag would
    /// select, the cursor is the I-beam, as over an `NSTextView`; `region`
    /// says the hit was a content region's surface, which is such text.
    ///
    /// It is set here and is no cursor rect: a rect on each paragraph is
    /// rebuilt by AppKit for every view whenever a scroll view moves, which
    /// on a long page is thousands of calls a frame (`syncHoverTracking`
    /// says what that cost). This adds no state to a view and nothing to a
    /// scroll: one walk up from the hit for each move the page already
    /// hit-tests.
    ///
    /// An authored `cursor` and a link's pointing hand are cursor rects and
    /// keep the point (`cursorRect`). Leaving the text for a place with
    /// neither brings the arrow back; elsewhere AppKit's rects decide, and
    /// only a cursor this set is ever taken away. As cursor rects are, it is
    /// the key window's. The agent's pointer is not the system's cursor,
    /// which stays the person's: under the agent only the answer is kept.
    func pointerCursor(over leaf: NodeView?, at point: NSPoint, region: Bool = false, svgCursor: String? = nil, window: NSWindow? = nil) {
        let svgDynamic: NSCursor?
        if let leaf, !leaf.cursorInert, leaf.hasSvgShapeCursor {
            svgCursorName = svgCursor
            svgDynamic = svgCursor.map { CSSCursor.value($0) ?? .arrow } ?? (leaf.cursorRect(at: point) ?? .arrow)
        } else if let leaf, !leaf.cursorInert, leaf.kind == "svg", !leaf.bounds.contains(leaf.local(point)),
                  let svgCursor, let cursor = CSSCursor.value(svgCursor) {
            svgCursorName = svgCursor
            svgDynamic = cursor
        } else {
            svgCursorName = nil
            svgDynamic = nil
        }
        let text = svgDynamic == nil && (region || leaf?.takesTextCursor(at: point) == true)
        pointerOverText = text
        let desired = svgDynamic ?? (text ? .iBeam : nil)
        let hostWindow = window ?? leaf?.window ?? viewport.window
        let cursorActive = hostWindow?.isKeyWindow == true
            || (hostWindow != nil && hostWindow !== viewport.window && hosts(hostWindow!) && viewport.window?.isKeyWindow == true)
        guard agentPointer == nil, !ExactEnv.agentMode else { return }
        if let desired, cursorActive {
            if NSCursor.current !== desired { desired.set() }
            dynamicCursor = desired
        } else if let previous = dynamicCursor {
            dynamicCursor = nil
            if NSCursor.current === previous { (leaf?.cursorRect(at: point) ?? .arrow).set() }
        }
    }

    /// Defer cursor-rect invalidation until the enclosing batch has applied
    /// its final geometry, styles, and input gates so `resetCursorRects()`
    /// never reads stale mid-batch state in a key window.
    func noteCursorRects(_ node: NodeView) {
        if applying {
            dirtyCursorRects.insert(node.id)
        } else if !node.held {
            node.window?.invalidateCursorRects(for: node)
        }
    }

    func flushCursorRects() {
        guard !dirtyCursorRects.isEmpty else { return }
        let ids = dirtyCursorRects
        dirtyCursorRects.removeAll(keepingCapacity: true)
        for id in ids {
            guard let view = views[id], !view.held else { continue }
            view.window?.invalidateCursorRects(for: view)
        }
    }
}

extension NodeView {
    /// An inert node is skipped by pointer hit testing and cannot claim its cursor.
    /// True when the caller needs to invalidate rectangles for the new input gate.
    func setCursorInert(_ inert: Bool) -> Bool {
        guard cursorInert != inert else { return false }
        cursorInert = inert
        return hasCursorRects
    }

    var boxCursor: NSCursor? {
        if let name = style["cursor"]?.string, name != "auto", let cursor = CSSCursor.value(name) { return cursor }
        return props["accessibilityRole"] == "link" || !(props["href"] ?? "").isEmpty ? .pointingHand : nil
    }

    var svgRootCursor: String { style["cursor"]?.string ?? "auto" }
    var hasSvgShapeCursor: Bool {
        guard kind == "svg", let svg = presenter?.svg else { return false }
        if svg.hasShapeCursor(id, rootCursor: svgRootCursor) { return true }
        return boxCursor != nil && svgOverflowTrackingRect() != nil
    }
    var hasCursorRects: Bool { boxCursor != nil || hasSvgShapeCursor || inlineText.contains { $0.isLink && isInlinePointerTarget($0) } }
    var hasInlineLinkCursorRects: Bool { boxCursor == nil && inlineText.contains { $0.isLink && isInlinePointerTarget($0) } }

    /// Whether a point over this node, in window points, shows the I-beam:
    /// it is text a drag from here selects (`selectsText`, `textSelectable`:
    /// a control's label and the chrome's are not), and no cursor rect has
    /// the point.
    func takesTextCursor(at windowPoint: NSPoint) -> Bool {
        isParagraph && selectsText && textSelectable && cursorRect(at: windowPoint) == nil
    }

    /// The box's cursor covers its bounds. Else an inline link uses its
    /// pointing hand, and the rest falls through to the nearest ancestor's cursor.
    func cursorRect(at windowPoint: NSPoint) -> NSCursor? {
        guard !cursorInert else { return nil }
        if let cursor = boxCursor { return cursor }
        if isParagraph, inlineText.contains(where: { $0.isLink && !$0.hidden }), inlineLink(at: local(windowPoint)) != nil { return .pointingHand }
        var view: NSView = self
        while let parent = view.superview {
            if let node = parent as? NodeView, !node.cursorInert, let cursor = node.boxCursor { return cursor }
            view = parent
        }
        return nil
    }
}
#endif
