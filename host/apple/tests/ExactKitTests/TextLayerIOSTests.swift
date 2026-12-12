#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactImages
@testable import ExactTraces

final class TextLayerIOSTests: XCTestCase {
    private func renderRGBA(_ view: UIView, width: Int, height: Int) throws -> [UInt8] {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
            bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: 1, y: -1)
        view.layer.render(in: ctx)
        let ptr = try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self)
        return Array(UnsafeBufferPointer(start: ptr, count: width * height * 4))
    }

    /// What `ink`'s store shows, at its own scale so its coverage meets the pixels one to one: four bytes a pixel
    /// in sRGB, premultiplied. A plain layer shows the store; a coverage layer's own capture paints its coverage.
    private func drawn(_ ink: CALayer) throws -> [UInt8] {
        ink.displayIfNeeded()
        let store = CALayer()
        (store.bounds, store.contentsScale, store.contents) = (ink.bounds, ink.contentsScale, ink.contents)
        let scale = ink.contentsScale, width = Int(ink.bounds.width * scale), height = Int(ink.bounds.height * scale)
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.scaleBy(x: scale, y: scale)
        store.render(in: ctx)
        return Array(UnsafeBufferPointer(start: try XCTUnwrap(ctx.data).assumingMemoryBound(to: UInt8.self), count: width * height * 4))
    }

    /// A session's presenter filling a light window of `scene`, 400 points wide, both ended with the test
    private func hosted(_ label: String, in scene: UIWindowScene, height: CGFloat) -> (Presenter, UIWindow) {
        let window = UIWindow(windowScene: scene)
        window.rootViewController = UIViewController()
        window.frame = CGRect(x: 0, y: 0, width: 400, height: height)
        window.overrideUserInterfaceStyle = .light
        window.makeKeyAndVisible()
        let session = ExactApp.shared.makeSession(label: label)
        addTeardownBlock { window.isHidden = true; session.destroy() }
        session.presenter.viewport.frame = window.bounds
        window.rootViewController!.view.addSubview(session.presenter.viewport)
        return (session.presenter, window)
    }

    private func countUIViews(in root: UIView) -> (total: Int, imageViews: Int) {
        var total = 1
        var imageViews = root is UIImageView ? 1 : 0
        for sub in root.subviews {
            let s = countUIViews(in: sub)
            total += s.total
            imageViews += s.imageViews
        }
        return (total, imageViews)
    }

    /// Single-colour `text` mounts as one `NodeView` with a bare `CoverageLayer` and zero child `UIView`s
    /// (cutting a 200-text row from 401 native views to 201), and parks/reuses cleanly in `NodePool`.
    func testSingleColorTextMountsZeroChildUIViewsAndParksCleanly() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "needs a hosted UIKit window") }
        let (p, window) = hosted("text-layer-single-view", in: scene, height: 800)

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))

        var mountTimes: [Double] = []
        var retireTimes: [Double] = []
        for iter in 0..<12 {
            let base = 100 + iter * 300
            let rowId = base
            var createOps: [[String: Any]] = [
                ["op": "create", "id": rowId, "kind": "view"],
                ["op": "frame", "id": rowId, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ]
            var childIds: [Int] = []
            for i in 0..<200 {
                let tid = base + 1 + i
                childIds.append(tid)
                createOps.append(["op": "create", "id": tid, "kind": "text",
                    "props": ["text": "Row \(iter) Cell \(i)"],
                    "style": ["font_size": 13.0, "text_color": [20.0, 20.0, 20.0, 255.0]]])
                createOps.append(["op": "frame", "id": tid,
                    "x": Double((i % 4) * 100), "y": Double((i / 4) * 16), "w": 96.0, "h": 15.0])
            }
            createOps.append(["op": "children", "id": rowId, "ids": childIds])
            createOps.append(["op": "children", "id": 1, "ids": [rowId]])
            let createBatch = wireBatch(createOps)

            var destroyOps: [[String: Any]] = [["op": "children", "id": 1, "ids": []]]
            for tid in childIds { destroyOps.append(["op": "destroy", "id": tid]) }
            destroyOps.append(["op": "destroy", "id": rowId])
            let destroyBatch = wireBatch(destroyOps)

            let t0 = CACurrentMediaTime()
            p.apply(createBatch)
            window.layoutIfNeeded()
            p.paintVisibleText()
            CATransaction.flush()
            let t1 = CACurrentMediaTime()

            if iter == 0 {
                let rowView = try XCTUnwrap(p.views[UInt32(rowId)])
                let counts = countUIViews(in: rowView)
                XCTAssertEqual(counts.total, 201, "1 row + 200 text NodeViews, zero child UIViews")
                XCTAssertEqual(counts.imageViews, 0, "zero UIImageView children for single-color text")
                for tid in childIds {
                    let node = try XCTUnwrap(p.views[UInt32(tid)])
                    XCTAssertTrue(node.subviews.isEmpty)
                    XCTAssertNil(node.textView)
                    let ink = try XCTUnwrap(node.textRasterLayer as? CoverageLayer)
                    XCTAssertNil(ink.delegate)
                    XCTAssertTrue(ink.superlayer === node.layer)
                    XCTAssertNotNil(ink.contents)
                }
            }

            let t2 = CACurrentMediaTime()
            p.apply(destroyBatch)
            p.pool.reset()
            CATransaction.flush()
            let t3 = CACurrentMediaTime()

            if iter >= 2 {
                mountTimes.append((t1 - t0) * 1000)
                retireTimes.append((t3 - t2) * 1000)
            }
        }
        mountTimes.sort(); retireTimes.sort()
        let summary = String(format: "TEXT_LAYER_BENCH_AFTER mount median=%.2fms (min=%.2fms) retire median=%.2fms (min=%.2fms)",
            mountTimes[mountTimes.count / 2], mountTimes.first!,
            retireTimes[retireTimes.count / 2], retireTimes.first!)
        XCTContext.runActivity(named: summary) { _ in }
    }

    /// Bare `CoverageLayer` preserves dark mode, dynamic `@tint`, Increased Contrast, opacity,
    /// CSS `text-shadow` toggling, clipBox reparenting, multi-color inline text, and `NodePool` reuse.
    func testAppearanceTintContrastOpacityShadowClipBoxAndMulticolorParity() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "needs a hosted UIKit window") }
        let (p, window) = hosted("text-layer-parity", in: scene, height: 600)

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["accent_color": [0.0, 122.0, 255.0, 255.0]]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Label"],
             "style": ["font_size": 32.0, "text_color": ["sys": "labelColor", "c": [[0.0, 0.0, 0.0, 255.0], [255.0, 255.0, 255.0, 255.0]]]]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Tinted"],
             "style": ["font_size": 32.0, "text_color": ["sys": "@tint", "c": [[0.0, 122.0, 255.0, 255.0], [10.0, 132.0, 255.0, 255.0]]]]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Secondary"],
             "style": ["font_size": 32.0, "text_color": ["sys": "secondaryLabelColor", "c": [[60.0, 60.0, 67.0, 153.0], [235.0, 235.0, 245.0, 153.0]]]]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Shadow"],
             "style": ["font_size": 32.0, "text_color": [0.0, 0.0, 0.0, 255.0],
                       "text_shadow": ["o": [6.0, 6.0], "b": 0.0, "c": [255.0, 0.0, 0.0, 255.0]]]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Clipped"],
             "style": ["font_size": 32.0, "text_color": [0.0, 180.0, 0.0, 255.0],
                       "overflow_x": "hidden", "overflow_y": "hidden", "outline_offset": 2.0]],
            ["op": "create", "id": 7, "kind": "text", "style": ["font_size": 32.0]],
            ["op": "paragraph", "id": 7, "runs": [
                ["id": 70, "parent": 7, "paint": true, "props": ["text": "Red"], "style": ["font_size": 32.0, "text_color": [255.0, 0.0, 0.0, 255.0]], "handlers": []],
                ["id": 71, "parent": 7, "paint": true, "props": ["text": "Blue"], "style": ["font_size": 32.0, "text_color": [0.0, 0.0, 255.0, 255.0]], "handlers": []],
            ]],
            ["op": "create", "id": 8, "kind": "text", "props": ["text": "HalfAlpha"],
             "style": ["font_size": 32.0, "text_color": [255.0, 0.0, 0.0, 128.0]]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 8]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 50.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 60.0, "w": 200.0, "h": 50.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 120.0, "w": 200.0, "h": 50.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 180.0, "w": 200.0, "h": 60.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 250.0, "w": 200.0, "h": 50.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 310.0, "w": 240.0, "h": 50.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 370.0, "w": 240.0, "h": 50.0],
        ]))
        let nodes = try (2...8).map { try XCTUnwrap(p.views[UInt32($0)]) }
        window.layoutIfNeeded()
        nodes.forEach { $0.layer.displayIfNeeded() }
        p.paintVisibleText()
        p.textRasters.settleVisible(nodes)

        let labelNode = nodes[0], tintNode = nodes[1], secondaryNode = nodes[2]
        let shadowNode = nodes[3], clippedNode = nodes[4], multiNode = nodes[5], alphaNode = nodes[6]

        // 1. Zero child UIViews for single-color text (except clipBox on clippedNode)
        for n in [labelNode, tintNode, secondaryNode, shadowNode, alphaNode] {
            XCTAssertTrue(n.subviews.isEmpty)
            XCTAssertTrue(n.textRasterLayer is CoverageLayer)
        }

        // 2. Light -> Dark mode updates CoverageLayer color without adding views
        let lightPixels = try renderRGBA(labelNode, width: 200, height: 50)
        XCTAssertGreaterThan(stride(from: 0, to: lightPixels.count, by: 4).filter { lightPixels[$0 + 3] > 200 && lightPixels[$0] < 30 }.count, 50, "dark glyphs in light mode")
        window.overrideUserInterfaceStyle = .dark
        window.layoutIfNeeded()
        p.paintVisibleText()
        p.textRasters.settleVisible([labelNode])
        let darkPixels = try renderRGBA(labelNode, width: 200, height: 50)
        XCTAssertGreaterThan(stride(from: 0, to: darkPixels.count, by: 4).filter { darkPixels[$0 + 3] > 200 && darkPixels[$0] > 220 && darkPixels[$0 + 1] > 220 && darkPixels[$0 + 2] > 220 }.count, 50, "light glyphs in dark mode")
        XCTAssertTrue(labelNode.subviews.isEmpty)
        window.overrideUserInterfaceStyle = .light
        window.layoutIfNeeded()

        // 3. Dynamic tint change updates @tint text on CoverageLayer
        let bluePixels = try renderRGBA(tintNode, width: 200, height: 50)
        XCTAssertGreaterThan(stride(from: 0, to: bluePixels.count, by: 4).filter { bluePixels[$0 + 3] > 200 && bluePixels[$0 + 2] > 200 && bluePixels[$0] < 40 }.count, 50, "blue @tint glyphs")
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["accent_color": [255.0, 45.0, 85.0, 255.0]]]]))
        window.layoutIfNeeded()
        p.paintVisibleText()
        p.textRasters.settleVisible([tintNode])
        let redPixels = try renderRGBA(tintNode, width: 200, height: 50)
        XCTAssertGreaterThan(stride(from: 0, to: redPixels.count, by: 4).filter { redPixels[$0 + 3] > 200 && redPixels[$0] > 200 && redPixels[$0 + 2] < 120 }.count, 50, "updated red @tint glyphs")
        XCTAssertTrue(tintNode.subviews.isEmpty)

        // 4. Increased Contrast trait update re-resolves secondary label
        let normalSecondary = try XCTUnwrap((secondaryNode.textRasterLayer as? CoverageLayer)?.coverage?.color)
        let normalAlpha = secondaryNode.paragraphSpec().color[3]
        window.traitOverrides.accessibilityContrast = .high
        window.layoutIfNeeded()
        p.paintVisibleText()
        p.textRasters.settleVisible([secondaryNode])
        let highContrastAlpha = secondaryNode.paragraphSpec().color[3]
        XCTAssertTrue(highContrastAlpha > normalAlpha || !CFEqual(normalSecondary, (secondaryNode.textRasterLayer as? CoverageLayer)?.coverage?.color), "Increased Contrast updates secondary label resolution")
        window.traitOverrides.remove(UITraitAccessibilityContrast.self)
        window.layoutIfNeeded()

        // 5. A CSS text-shadow is cast from the drawn coverage, which no mask clips, and clears with it shown
        let shadowInk = try XCTUnwrap(shadowNode.textRasterLayer as? CoverageLayer)
        XCTAssertNil(shadowInk.mask)
        shadowInk.displayIfNeeded()
        XCTAssertNotNil(shadowInk.contents)
        XCTAssertEqual(shadowInk.shadowOpacity, 1)
        p.apply(wireBatch([["op": "style", "id": 5, "style": ["font_size": 32.0, "text_color": [0.0, 0.0, 0.0, 255.0]]]]))
        p.paintVisibleText()
        p.textRasters.settleVisible([shadowNode])
        XCTAssertEqual(shadowInk.shadowOpacity, 0, "clearing text-shadow drops the layer's shadow")
        shadowInk.displayIfNeeded()
        XCTAssertNotNil(shadowInk.contents)

        // 6. ClipBox owns bare CoverageLayer cleanly and moves it back when clipBox is removed
        let clipBox = try XCTUnwrap(clippedNode.clipBox)
        let clippedInk = try XCTUnwrap(clippedNode.textRasterLayer as? CoverageLayer)
        XCTAssertTrue(clippedInk.superlayer === clipBox.layer)
        XCTAssertTrue(clipBox.subviews.isEmpty, "clipBox holds bare CoverageLayer, zero child UIViews")
        p.apply(wireBatch([["op": "style", "id": 6, "style": ["font_size": 32.0, "text_color": [0.0, 180.0, 0.0, 255.0]]]]))
        clippedNode.layer.displayIfNeeded()
        XCTAssertNil(clippedNode.clipBox)
        XCTAssertTrue(clippedInk.superlayer === clippedNode.layer, "removing clipBox restores CoverageLayer to node.layer")

        // 7. Half-opacity text applies alpha once: in the coverage, drawn with its colour opaque. Read at the
        // layer's scale: Core Graphics' render at another scale overshoots at glyph edges.
        let alphaPixels = try drawn(try XCTUnwrap(alphaNode.textRasterLayer))
        let peakAlpha = stride(from: 3, to: alphaPixels.count, by: 4).map { alphaPixels[$0] }.max() ?? 0
        XCTAssertEqual(Int(peakAlpha), 128, accuracy: 3, "half-opacity red text keeps exact 0.5 alpha")

        // 8. Multi-color inline text still renders both red and blue pixels via InkLayer
        XCTAssertFalse(multiNode.textRasterLayer is CoverageLayer)
        let multiPixels = try renderRGBA(multiNode, width: 240, height: 50)
        XCTAssertGreaterThan(stride(from: 0, to: multiPixels.count, by: 4).filter { multiPixels[$0 + 3] > 200 && multiPixels[$0] > 200 && multiPixels[$0 + 2] < 40 }.count, 30, "red run")
        XCTAssertGreaterThan(stride(from: 0, to: multiPixels.count, by: 4).filter { multiPixels[$0 + 3] > 200 && multiPixels[$0 + 2] > 200 && multiPixels[$0] < 40 }.count, 30, "blue run")
    }

    /// Text in a scroller draws its coverage in its colour, with no `mask`, at every offset it moves to:
    /// the render inventory of each scrolled frame counts no layer that a mask would make the render server draw
    /// offscreen (LLP 1008 §3).
    func testTextInAMovingScrollerHasNoMask() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "needs a hosted UIKit window") }
        let (p, window) = hosted("text-layer-scroller", in: scene, height: 600)
        let colors: [Any] = [
            [20.0, 20.0, 20.0, 255.0],
            ["cs": [["s": "display-p3", "v": [1.0, 0.0, 0.0, 1.0]]], "c": [255.0, 0.0, 0.0, 255.0]],
            ["sys": "labelColor", "c": [[0.0, 0.0, 0.0, 255.0], [255.0, 255.0, 255.0, 255.0]]],
        ]
        let rows = 40
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "content", "id": 2, "w": 400.0, "h": Double(rows * 60)],
        ]
        for row in 0..<rows {
            ops.append(["op": "create", "id": 10 + row, "kind": "text", "props": ["text": "Row \(row) moves with its scroller"],
                        "style": ["font_size": 17.0, "text_color": colors[row % colors.count]]])
            ops.append(["op": "frame", "id": 10 + row, "x": 16.0, "y": Double(row * 60), "w": 368.0, "h": 24.0])
        }
        ops.append(["op": "children", "id": 2, "ids": (0..<rows).map { 10 + $0 }])
        p.apply(wireBatch(ops))
        let scroll = try XCTUnwrap(p.views[2]?.scroll)
        for offset in [0.0, 333.0, 1200.0] {
            scroll.contentOffset.y = offset
            window.layoutIfNeeded()
            p.paintVisibleText()
            let shown = (0..<rows).compactMap { p.views[UInt32(10 + $0)] }.filter { scroll.bounds.intersects($0.convert($0.bounds, to: scroll)) }
            p.textRasters.ensureUrgent(shown)
            p.textRasters.settleVisible(shown)
            XCTAssertGreaterThan(shown.count, 8, "at \(offset)")
            for node in shown {
                let ink = try XCTUnwrap(node.textRasterLayer as? CoverageLayer, "single-colour text at \(offset): \(node.textRasterLayer as Any)")
                ink.displayIfNeeded()
                XCTAssertNil(ink.mask, "at \(offset)")
                XCTAssertEqual(ink.contentsFormat, .automatic, "at \(offset)")
                XCTAssertNotNil(ink.contents, "drawn at \(offset)")
            }
            let features = try XCTUnwrap(FrameSampler.renderInventory(in: window, scroller: scroll)["features"] as? [String: [Double]])
            XCTAssertEqual(features["mask"], [0, 0], "no masked layer in the frame at \(offset)")
        }
    }

    /// A colour change draws the coverage the paragraph already has in the new colour: the same mask, no layout
    /// asked of the text engine, and the new colour shown. Dark Mode shows a system colour's other value, both
    /// ways, with no layout.
    func testAColourChangeDrawsTheSameCoverageInTheNewColour() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "needs a hosted UIKit window") }
        let (p, window) = hosted("text-layer-recolour", in: scene, height: 300)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Authored"], "style": ["font_size": 32.0, "text_color": [220.0, 30.0, 30.0, 255.0]]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "System"],
             "style": ["font_size": 32.0, "text_color": ["sys": "labelColor", "c": [[0.0, 0.0, 0.0, 255.0], [255.0, 255.0, 255.0, 255.0]]]]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 50.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 100.0, "w": 300.0, "h": 50.0],
        ]))
        let authored = try XCTUnwrap(p.views[2]), system = try XCTUnwrap(p.views[3])
        func settle() {
            window.layoutIfNeeded()
            p.paintVisibleText()
            p.textRasters.settleVisible([authored, system])
        }
        settle()
        // The session's text engine, which lays out both paragraphs
        let engine = try XCTUnwrap(authored.text?.answers)
        // The colour of the most opaque pixel `node` shows, in sRGB, and its coverage's mask
        func shown(_ node: NodeView) throws -> (color: [Int], mask: CGImage) {
            let ink = try XCTUnwrap(node.textRasterLayer as? CoverageLayer)
            let bytes = try drawn(ink)
            let opaque = try XCTUnwrap(stride(from: 0, to: bytes.count, by: 4).max { bytes[$0 + 3] < bytes[$1 + 3] })
            XCTAssertEqual(bytes[opaque + 3], 255, "a glyph's inside is opaque")
            return ((0..<3).map { Int(bytes[opaque + $0]) }, try XCTUnwrap(ink.coverage?.mask))
        }
        func assertColor(_ color: [Int], _ expected: [Int], _ message: String, line: UInt = #line) {
            XCTAssertTrue(zip(color, expected).allSatisfy { abs($0 - $1) <= 2 }, "\(message): \(color)", line: line)
        }
        let red = try shown(authored), black = try shown(system)
        assertColor(red.color, [220, 30, 30], "the authored colour")
        assertColor(black.color, [0, 0, 0], "the label colour in light appearance")
        let laidOut = engine.observation

        p.apply(wireBatch([["op": "style", "id": 2, "style": ["font_size": 32.0, "text_color": [30.0, 30.0, 220.0, 255.0]]]]))
        settle()
        let blue = try shown(authored)
        assertColor(blue.color, [30, 30, 220], "the new authored colour")
        XCTAssertTrue(blue.mask === red.mask, "drawn from the same coverage")

        window.overrideUserInterfaceStyle = .dark
        settle()
        assertColor(try shown(system).color, [255, 255, 255], "the label colour in Dark Mode")

        window.overrideUserInterfaceStyle = .light
        settle()
        assertColor(try shown(system).color, [0, 0, 0], "the label colour back in light appearance")
        XCTAssertEqual(engine.observation, laidOut, "no paragraph was laid out again")
    }
}
#endif
