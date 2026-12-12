#if os(macOS)
import AppKit
import Darwin
import XCTest
@testable import ExactKit

@_silgen_name("proc_pid_rusage")
private func movedTextRusage(_ pid: Int32, _ flavor: Int32, _ buffer: UnsafeMutableRawPointer) -> Int32

private var movedTextCounted: Set<ObjectIdentifier> = []
private var movedTextDraws = 0

extension NodeView {
    @objc fileprivate dynamic func countMovedLabelDraw(_ rect: CGRect) {
        if movedTextCounted.contains(ObjectIdentifier(self)) { movedTextDraws += 1 }
        countMovedLabelDraw(rect)
    }
}

/// `#1762`: macOS drawn labels keep their backing across placement-only updates
/// (origin, `translate`, `opacity`, paint order) without clipping glyph overhang
/// or showing stale pixels on language, selection, gradient, appearance, tint,
/// contrast, scale, or baseline changes.
final class MovedTextMacTests: XCTestCase {
    private func retiredInstructions() -> UInt64 {
        var info = rusage_info_v4()
        let status = withUnsafeMutablePointer(to: &info) { movedTextRusage(getpid(), 4, $0) }
        XCTAssertEqual(status, 0)
        return info.ri_instructions
    }

    private func makeWindow(rect: CGRect, presenter p: Presenter) -> (NSWindow, NSView) {
        _ = NSApplication.shared
        let window = NSWindow(contentRect: rect, styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.setFrameOrigin(NSPoint(x: 120, y: 200))
        window.colorSpace = .sRGB
        window.hasShadow = false
        let page = NSView(frame: rect)
        page.wantsLayer = true
        window.contentView = page
        page.addSubview(p.viewport)
        p.viewport.frame = rect
        window.orderFrontRegardless()
        return (window, page)
    }

    private func withDrawCounting<T>(for views: [NodeView], _ body: () throws -> T) throws -> T {
        let original = try XCTUnwrap(class_getInstanceMethod(NodeView.self, #selector(NodeView.draw(_:))))
        let counted = try XCTUnwrap(class_getInstanceMethod(NodeView.self, #selector(NodeView.countMovedLabelDraw(_:))))
        method_exchangeImplementations(original, counted)
        movedTextCounted = Set(views.map(ObjectIdentifier.init))
        defer { movedTextCounted.removeAll(); method_exchangeImplementations(original, counted) }
        return try body()
    }

    private func display(_ window: NSWindow, views: [NodeView]) {
        window.displayIfNeeded()
        for v in views { v.layer?.displayIfNeeded() }
        CATransaction.flush()
    }

    private func maxChannelDiff(_ a: NSBitmapImageRep, _ b: NSBitmapImageRep) throws -> Int {
        XCTAssertEqual(a.pixelsWide, b.pixelsWide)
        XCTAssertEqual(a.pixelsHigh, b.pixelsHigh)
        let bytesA = CapturePixels.bytes(a.cgImage), bytesB = CapturePixels.bytes(b.cgImage)
        XCTAssertEqual(bytesA.count, bytesB.count)
        return try XCTUnwrap(zip(bytesA, bytesB).map { abs(Int($0) - Int($1)) }.max())
    }

    func testZeroRedrawsAcross20OriginMovesTranslateOpacityPaintOrderAndSubpixelPhases() throws {
        let session = ExactApp.shared.makeSession(label: "moving-text-zero")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, _) = makeWindow(rect: CGRect(x: 0, y: 0, width: 420, height: 220), presenter: p)
        defer { window.close() }

        var style: [String: Any] = [
            "font_size": 12, "white_space": "nowrap", "position": "absolute",
            "text_color": [220, 0, 0, 255], "background_color": [255, 255, 255, 255],
            "left": 10.0, "top": 20.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Ruler 150"], "style": style],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 64.0, "h": 24.0],
        ]))
        let text = try XCTUnwrap(p.views[2])

        try withDrawCounting(for: [text]) {
            func apply(_ ops: [[String: Any]]) -> Int {
                movedTextDraws = 0
                p.apply(wireBatch(ops))
                display(window, views: [text])
                return movedTextDraws
            }
            movedTextDraws = 0
            text.needsDisplay = true
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 1, "exactly one initial draw")

            // 20 origin moves (left/top): zero redraws.
            for step in 1...20 {
                let x = Double(10 + step * 5)
                let y = Double(20 + (step % 4) * 10)
                style["left"] = x; style["top"] = y
                XCTAssertEqual(apply([
                    ["op": "style", "id": 2, "style": style],
                    ["op": "frame", "id": 2, "x": x, "y": y, "w": 64.0, "h": 24.0],
                ]), 0, "origin move \(step) must not redraw")
            }

            // translate, opacity, and paint-order (rank + z_index): zero redraws.
            XCTAssertEqual(apply([["op": "present", "id": 2, "property": "translate", "x": 12.0, "y": -4.0]]), 0)
            XCTAssertEqual(apply([["op": "present", "id": 2, "property": "opacity", "x": 0.5]]), 0)
            style["z_index"] = 5
            XCTAssertEqual(apply([
                ["op": "rank", "id": 2, "rank": 5],
                ["op": "style", "id": 2, "style": style],
            ]), 0)

            // Nonzero subpixel phases: same painted baseline -> 0 draws; shifted baseline -> repaints.
            _ = apply([["op": "frame", "id": 2, "x": 14.125, "y": 20.0, "w": 64.0, "h": 24.0]])
            let paragraph = try XCTUnwrap(text.paragraphLayout()), baseline = try XCTUnwrap(paragraph.baselines.first)
            let top = text.paragraphBox().minY, factor = p.gridScale
            func localBaseline(_ y: CGFloat) -> CGFloat {
                let place = p.gridPlace(text, CGRect(x: 14.125, y: y, width: 64, height: 24))
                return TextEngine.paintedLine(baseline, top: top + place.baselineDrop, scale: factor, lineScale: paragraph.lineScale)
            }
            let base = localBaseline(20.0)
            let offsets = (1..<64).map { 20.0 + CGFloat($0) / 64.0 }
            let samePhase = try XCTUnwrap(offsets.first { localBaseline($0) == base })
            XCTAssertEqual(apply([["op": "frame", "id": 2, "x": 38.375, "y": Double(samePhase), "w": 64.0, "h": 24.0]]), 0,
                           "move between nonzero subpixel phases at same baseline must not redraw")
            if let differentPhase = offsets.first(where: { localBaseline($0) != base }) {
                XCTAssertGreaterThan(apply([["op": "frame", "id": 2, "x": 38.375, "y": Double(differentPhase), "w": 64.0, "h": 24.0]]), 0,
                                     "subpixel Y shift that moves the painted baseline must repaint")
            }
        }
    }

    func testOverflowingItalicInkMatchesFreshDrawInInteriorAnd10PassesAtViewportEdge() throws {
        let session = ExactApp.shared.makeSession(label: "moving-text-pixels")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let rect = CGRect(x: 0, y: 0, width: 320, height: 200)
        let (window, page) = makeWindow(rect: rect, presenter: p)
        defer { window.close() }

        let style: [String: Any] = [
            "font_size": 14, "font_style": "italic", "white_space": "nowrap",
            "text_color": [220, 0, 0, 255], "background_color": [255, 255, 255, 255],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_x": "hidden", "overflow_y": "hidden", "background_color": [245, 245, 245, 255]]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Overflowing italic label fff"], "style": style],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": 56.0, "h": 30.0],
        ]))
        let text = try XCTUnwrap(p.views[2])

        try withDrawCounting(for: [text]) {
            func redExtent(_ picture: NSBitmapImageRep) -> ClosedRange<Int>? {
                var lo = picture.pixelsWide, hi = -1
                for y in 0..<picture.pixelsHigh {
                    for x in 0..<picture.pixelsWide {
                        guard let c = picture.colorAt(x: x, y: y) else { continue }
                        if c.redComponent - max(c.greenComponent, c.blueComponent) > 0.35 {
                            lo = min(x, lo); hi = max(x, hi)
                        }
                    }
                }
                return hi >= lo ? lo...hi : nil
            }

            movedTextDraws = 0
            text.needsDisplay = true
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 1)

            // Verify bounded visibleRect covers overhanging italic glyphs beyond bounds.maxX.
            let line = try XCTUnwrap(text.paragraphLayout()?.lines.first)
            let pathBounds = CTLineGetBoundsWithOptions(line, .useGlyphPathBounds)
            let initialVisible = text.visibleRect
            XCTAssertGreaterThan(initialVisible.maxX, text.bounds.maxX, "bounded visibleRect includes overflowing italic overhang")
            XCTAssertGreaterThanOrEqual(initialVisible.maxX, text.paragraphBox().minX + pathBounds.maxX + 1.5)
            XCTAssertLessThanOrEqual(initialVisible.minX, text.bounds.minX)

            let expectedW = Int((page.bounds.width * window.backingScaleFactor).rounded())
            let expectedH = Int((page.bounds.height * window.backingScaleFactor).rounded())
            let serverFirst = Capture.windowServerPicture(of: page)
            let hasServer = serverFirst.map { $0.pixelsWide == expectedW && $0.pixelsHigh == expectedH } ?? false

            // Interior move: 0 draws, visibleRect unchanged, overflowing italic ink survives and matches fresh draw.
            movedTextDraws = 0
            p.apply(wireBatch([
                ["op": "frame", "id": 2, "x": 65.0, "y": 20.0, "w": 56.0, "h": 30.0],
                ["op": "style", "id": 2, "style": style],
            ]))
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 0, "interior move must trigger zero redraws")
            XCTAssertEqual(text.visibleRect, initialVisible, "bounded visibleRect stays invariant across interior moves")
            if hasServer {
                let movedInterior = try XCTUnwrap(Capture.windowServerPicture(of: page))
                let scale = CGFloat(movedInterior.pixelsWide) / page.bounds.width
                let redMoved = try XCTUnwrap(redExtent(movedInterior))
                XCTAssertGreaterThan(redMoved.upperBound, Int((65 + 56) * scale), "overflowing italic glyphs past bounds survive")
                text.labelInk = .uncomputed
                text.needsDisplay = true
                display(window, views: [text])
                let freshInterior = try XCTUnwrap(Capture.windowServerPicture(of: page))
                XCTAssertLessThanOrEqual(try maxChannelDiff(movedInterior, freshInterior), 8, "interior move matches fresh destination draw")
            }

            // 10 consecutive passes moving across and along the viewport's right clipping edge.
            let edgeXs: [Double] = [240, 210, 255, 195, 235, 180, 250, 220, 245, 190]
            for (pass, x) in edgeXs.enumerated() {
                movedTextDraws = 0
                p.apply(wireBatch([["op": "frame", "id": 2, "x": x, "y": 20.0, "w": 56.0, "h": 30.0]]))
                display(window, views: [text])
                XCTAssertGreaterThan(movedTextDraws, 0, "viewport edge clip change on pass \(pass) at x=\(x) forces a clean redraw")
                if hasServer {
                    let atEdge = try XCTUnwrap(Capture.windowServerPicture(of: page))
                    text.labelInk = .uncomputed
                    text.needsDisplay = true
                    display(window, views: [text])
                    let freshEdge = try XCTUnwrap(Capture.windowServerPicture(of: page))
                    XCTAssertLessThanOrEqual(try maxChannelDiff(atEdge, freshEdge), 8, "viewport edge pass \(pass) at x=\(x) must match fresh draw")
                }
            }

            // Negative left overhang (italic start glyph past bounds.minX) survives unclipped at 0 draws.
            var italicStartStyle = style
            italicStartStyle["text_align"] = "right"
            p.apply(wireBatch([
                ["op": "style", "id": 2, "style": italicStartStyle],
                ["op": "frame", "id": 2, "x": 80.0, "y": 20.0, "w": 56.0, "h": 30.0],
            ]))
            display(window, views: [text])
            let rightVisible = text.visibleRect
            XCTAssertLessThan(rightVisible.minX, text.bounds.minX, "bounded visibleRect covers negative left overhang")
            movedTextDraws = 0
            p.apply(wireBatch([["op": "frame", "id": 2, "x": 110.0, "y": 20.0, "w": 56.0, "h": 30.0]]))
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 0, "left-overhang italic label moves with zero redraws")
            XCTAssertEqual(text.visibleRect, rightVisible)
            if hasServer {
                let movedLeft = try XCTUnwrap(Capture.windowServerPicture(of: page))
                text.labelInk = .uncomputed
                text.needsDisplay = true
                display(window, views: [text])
                let freshLeft = try XCTUnwrap(Capture.windowServerPicture(of: page))
                XCTAssertLessThanOrEqual(try maxChannelDiff(movedLeft, freshLeft), 8, "left-overhang move matches fresh destination draw")
            }

            // Shadow and filter overflow stay on AppKit's full backing (never clipped to bounds).
            var shadowStyle = style
            shadowStyle["text_shadow"] = ["o": [12.0, 8.0], "b": 6.0, "c": [0.0, 0.0, 0.0, 200.0]]
            p.apply(wireBatch([
                ["op": "style", "id": 2, "style": shadowStyle],
                ["op": "frame", "id": 2, "x": 40.0, "y": 20.0, "w": 56.0, "h": 30.0],
            ]))
            display(window, views: [text])
            XCTAssertGreaterThan(text.visibleRect.width, initialVisible.width, "text-shadow keeps full backing")
        }
    }

    func testLanguageSwitchHyphenationInvalidatesAndRepaintsBoundedLabel() throws {
        let session = ExactApp.shared.makeSession(label: "moving-text-lang")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, _) = makeWindow(rect: CGRect(x: 0, y: 0, width: 320, height: 200), presenter: p)
        defer { window.close() }

        let style: [String: Any] = ["font_size": 14, "hyphens": "auto", "text_color": [20, 20, 20, 255]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Schifffahrt"], "style": style],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 28.0],
        ]))
        let text = try XCTUnwrap(p.views[2])

        try withDrawCounting(for: [text]) {
            p.apply(wireBatch([
                ["op": "language", "lang": "en", "dir": "ltr"],
                ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 100.0, "h": 28.0],
            ]))
            movedTextDraws = 0
            text.needsDisplay = true
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 1)
            XCTAssertEqual(text.paragraphSpec().language, "en")

            // Confirm move while English stays 0 draws.
            movedTextDraws = 0
            p.apply(wireBatch([["op": "frame", "id": 2, "x": 30.0, "y": 10.0, "w": 100.0, "h": 28.0]]))
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 0)

            // Switch document language to German: invalidates and repaints with `de`.
            movedTextDraws = 0
            p.apply(wireBatch([
                ["op": "language", "lang": "de", "dir": "ltr"],
                ["op": "frame", "id": 2, "x": 30.0, "y": 10.0, "w": 100.0, "h": 28.0],
            ]))
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "language switch must repaint auto-hyphenated label")
            XCTAssertEqual(text.paragraphSpec().language, "de")
        }
    }

    func testSelectionRepaintsAndMatchesFreshDrawAcrossSubpixelMove() throws {
        let session = ExactApp.shared.makeSession(label: "moving-text-selection")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, page) = makeWindow(rect: CGRect(x: 0, y: 0, width: 320, height: 200), presenter: p)
        defer { window.close() }

        let style: [String: Any] = ["font_size": 14, "white_space": "nowrap", "text_color": [20, 20, 20, 255], "user_select": "text"]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Select me"], "style": style],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 2, "x": 10.125, "y": 15.125, "w": 100.0, "h": 26.0],
        ]))
        let text = try XCTUnwrap(p.views[2])

        try withDrawCounting(for: [text]) {
            movedTextDraws = 0
            text.needsDisplay = true
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 1)

            // Unselected move: 0 draws.
            movedTextDraws = 0
            p.apply(wireBatch([["op": "frame", "id": 2, "x": 24.0, "y": 15.125, "w": 100.0, "h": 26.0]]))
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 0)

            // Selecting text repaints and drops bounded backing.
            movedTextDraws = 0
            p.selection.set(text, FieldSelection(start: 0, end: 6, direction: "forward"))
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "selection highlight must repaint")

            // Moving a selected label between nonzero subpixel phases repaints and matches a fresh draw.
            movedTextDraws = 0
            p.apply(wireBatch([["op": "frame", "id": 2, "x": 45.375, "y": 32.375, "w": 100.0, "h": 26.0]]))
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "moving selected text must repaint")
            let expectedW = Int((page.bounds.width * window.backingScaleFactor).rounded())
            let expectedH = Int((page.bounds.height * window.backingScaleFactor).rounded())
            if let movedSelected = Capture.windowServerPicture(of: page),
               movedSelected.pixelsWide == expectedW, movedSelected.pixelsHigh == expectedH {
                text.labelInk = .uncomputed
                text.needsDisplay = true
                display(window, views: [text])
                let freshSelected = try XCTUnwrap(Capture.windowServerPicture(of: page))
                if freshSelected.pixelsWide == expectedW && freshSelected.pixelsHigh == expectedH {
                    XCTAssertLessThanOrEqual(try maxChannelDiff(movedSelected, freshSelected), 8)
                }
            }

            // Clearing selection repaints, and subsequent origin moves return to 0 redraws.
            movedTextDraws = 0
            p.selection.clear()
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "clearing selection must repaint")

            movedTextDraws = 0
            p.apply(wireBatch([["op": "frame", "id": 2, "x": 65.0, "y": 32.375, "w": 100.0, "h": 26.0]]))
            display(window, views: [text])
            XCTAssertEqual(movedTextDraws, 0, "unselected moves return to zero redraws")
        }
    }

    func testFixedGradientBackgroundClipTextAppearanceTintContrastAndScaleRepaint() throws {
        let session = ExactApp.shared.makeSession(label: "moving-text-guards")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, _) = makeWindow(rect: CGRect(x: 0, y: 0, width: 320, height: 200), presenter: p)
        defer { window.close() }

        var style: [String: Any] = [
            "font_size": 14, "white_space": "nowrap",
            "background_attachment": "fixed",
            "background_image": [["css": "linear-gradient(90deg, red, blue)"]],
            "transform_origin": "0% 0%",
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Fixed gradient"], "style": style],
            ["op": "children", "id": 10, "ids": [2]],
            ["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 160.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 260.0, "h": 120.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 110.0, "h": 26.0],
        ]))
        let text = try XCTUnwrap(p.views[2])

        try withDrawCounting(for: [text]) {
            func apply(_ ops: [[String: Any]]) -> Int {
                movedTextDraws = 0
                p.apply(wireBatch(ops))
                display(window, views: [text])
                return movedTextDraws
            }
            text.needsDisplay = true
            display(window, views: [text])

            // Fixed gradient repaints on own move, parent move, translate, and transform-origin-only edit.
            XCTAssertGreaterThan(apply([["op": "frame", "id": 2, "x": 40.0, "y": 10.0, "w": 110.0, "h": 26.0]]), 0, "fixed gradient own move")
            XCTAssertGreaterThan(apply([["op": "frame", "id": 10, "x": 20.0, "y": 0.0, "w": 260.0, "h": 120.0]]), 0, "fixed gradient parent move")
            XCTAssertGreaterThan(apply([["op": "present", "id": 2, "property": "translate", "x": 15.0, "y": 0.0]]), 0, "fixed gradient translate")
            style["transform_origin"] = "50% 50%"
            XCTAssertGreaterThan(apply([["op": "style", "id": 2, "style": style]]), 0, "fixed gradient transform-origin edit")

            // background-clip: text stays off bounded backing and repaints on move.
            style["background_clip"] = "text"
            style.removeValue(forKey: "background_attachment")
            _ = apply([["op": "style", "id": 2, "style": style]])
            XCTAssertGreaterThan(apply([["op": "frame", "id": 2, "x": 55.0, "y": 10.0, "w": 110.0, "h": 26.0]]), 0, "background-clip: text keeps full backing")

            // Switch to plain label using system/tint colors and verify appearance, accent, contrast, and scale invalidations.
            let tintStyle: [String: Any] = ["font_size": 14, "white_space": "nowrap", "text_color": ["sys": "@tint", "c": [[0, 122, 255, 255], [10, 132, 255, 255]]]]
            _ = apply([["op": "style", "id": 2, "style": tintStyle]])
            XCTAssertEqual(apply([["op": "frame", "id": 2, "x": 70.0, "y": 10.0, "w": 110.0, "h": 26.0]]), 0, "plain tinted label skips redraw on move")

            // Accent-color change on ancestor repaints tinted descendant.
            XCTAssertGreaterThan(apply([["op": "style", "id": 10, "style": ["accent_color": [220, 40, 40, 255]]]]), 0, "ancestor accent-color change must repaint")

            // Dark/light appearance switch repaints.
            movedTextDraws = 0
            text.appearance = NSAppearance(named: text.drawsDark ? .aqua : .darkAqua)
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "appearance switch must repaint")

            // System colors / contrast change repaints.
            movedTextDraws = 0
            text.systemColorsChanged()
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "system color / contrast change must repaint")

            // Backing scale change repaints.
            movedTextDraws = 0
            text.layer?.contentsScale = (text.layer?.contentsScale ?? 2) == 2 ? 1 : 2
            text.viewDidChangeBackingProperties()
            display(window, views: [text])
            XCTAssertGreaterThan(movedTextDraws, 0, "backing scale change must repaint")
        }
    }

    func testWorkerRasterReusesSurfaceOnWholeMoveAndInvalidatesOnBaselineShift() throws {
        let session = ExactApp.shared.makeSession(label: "moving-raster-mac")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, _) = makeWindow(rect: CGRect(x: 0, y: 0, width: 600, height: 300), presenter: p)
        defer { window.close() }

        let scale = p.viewport.pixelScale ?? 1
        let width = 480.0 / Double(scale), height = 48.0 / Double(scale)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Worker rasterized label"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 20.0, "w": width, "h": height],
        ]))
        let label = try XCTUnwrap(p.views[2])
        XCTAssertTrue(label.rastersText, "large label uses worker raster")
        XCTAssertTrue(p.textRasters.ensure(label, urgent: true))
        let surface = try XCTUnwrap(label.textRaster)

        // Whole-pixel move keeps the exact surface and key.
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 40.0, "y": 30.0, "w": width, "h": height]]))
        XCTAssertTrue(label.textRaster === surface, "whole-pixel move keeps raster surface")
        XCTAssertNotNil(label.textRasterKey, "whole-pixel move keeps raster key")

        // Subpixel Y shift changes paragraphBox().minY -> invalidates key and refreshes the raster at the new baseline.
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 40.0, "y": 30.125, "w": width, "h": height]]))
        XCTAssertTrue(label.textRasterKey == nil || abs((label.textRasterKey?.box.minY ?? 0) - 0.125) < 0.001,
                      "baseline shift must invalidate or refresh the raster key at the new baseline")
        if label.textRasterKey != nil {
            XCTAssertFalse(label.textRaster === surface, "refreshed raster at new baseline replaces old surface")
        } else {
            XCTAssertTrue(label.needsDisplay, "deferred baseline shift schedules redisplay for new raster")
        }
    }

    func testBenchmark100MovingLabels() throws {
        let session = ExactApp.shared.makeSession(label: "bench-100-labels")
        defer { session.destroy() }
        let p = session.presenter
        session.activatedGeneration = session.generation
        let (window, _) = makeWindow(rect: CGRect(x: 0, y: 0, width: 700, height: 300), presenter: p)
        defer { window.close() }

        let count = 100
        let baseStyle: [String: Any] = ["font_size": 9, "white_space": "nowrap", "position": "absolute"]
        var createOps: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
        ]
        var ids: [Int] = []
        for i in 0..<count {
            let id = 10 + i
            ids.append(id)
            var style = baseStyle
            style["left"] = Double((i % 20) * 30)
            style["top"] = Double((i / 20) * 30)
            createOps.append(["op": "create", "id": id, "kind": "text", "props": ["text": "\(i * 50)"], "style": style])
        }
        createOps.append(["op": "children", "id": 1, "ids": ids])
        createOps.append(["op": "roots", "ids": [1]])
        createOps.append(["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 700.0, "h": 300.0])
        for i in 0..<count {
            createOps.append(["op": "frame", "id": 10 + i, "x": Double((i % 20) * 30), "y": Double((i / 20) * 30), "w": 24.0, "h": 14.0])
        }
        p.apply(wireBatch(createOps))
        let labels = try ids.map { try XCTUnwrap(p.views[UInt32($0)]) }

        try withDrawCounting(for: labels) {
            movedTextDraws = 0
            for v in labels { v.needsDisplay = true }
            display(window, views: labels)
            let initialDraws = movedTextDraws
            XCTAssertEqual(initialDraws, count)

            func step(_ t: Int) {
                var ops: [[String: Any]] = []
                ops.reserveCapacity(count * 2)
                for i in 0..<count {
                    let x = Double((i % 20) * 30 + (t % 40))
                    let y = Double((i / 20) * 30)
                    var style = baseStyle
                    style["left"] = x
                    style["top"] = y
                    ops.append(["op": "style", "id": 10 + i, "style": style])
                    ops.append(["op": "frame", "id": 10 + i, "x": x, "y": y, "w": 24.0, "h": 14.0])
                }
                p.apply(wireBatch(ops))
                display(window, views: labels)
            }
            step(1); step(2)

            movedTextDraws = 0
            let t0 = CACurrentMediaTime()
            let i0 = retiredInstructions()
            let steps = 20
            for s in 3..<(3 + steps) { step(s) }
            let i1 = retiredInstructions()
            let t1 = CACurrentMediaTime()
            XCTAssertEqual(movedTextDraws, 0, "moving 100 plain labels must trigger zero redraws")
            let perStepM = Double(i1 - i0) / Double(steps) / 1_000_000.0
            let perStepMs = (t1 - t0) * 1000.0 / Double(steps)
            print(String(format: "BENCH_100_LABELS initialDraws=%d moveDraws=%d steps=%d M_instr_per_step=%.2f ms_per_step=%.2f",
                         initialDraws, movedTextDraws, steps, perStepM, perStepMs))
        }
    }
}
#endif
