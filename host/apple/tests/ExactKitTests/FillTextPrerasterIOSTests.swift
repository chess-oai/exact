#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCore

/// Verifies off-main fill batch text pre-rasterization (LLP 1072, #3286):
/// pre-raster eliminates urgent main-thread rasterization on row mount, matches
/// urgent pixels byte-for-byte, shares live coverage across repeated labels,
/// invalidates across appearance/scale/namespace/reset changes, enforces bounds,
/// skips non-eligible paragraphs cleanly, and works end-to-end on real async fills.
final class FillTextPrerasterIOSTests: XCTestCase {
    private var windows: [UIWindow] = []

    override func tearDown() {
        RegionTextExecutor.queue.isSuspended = false
        for window in windows { window.isHidden = true }
        windows.removeAll()
        super.tearDown()
    }

    private func makeListSession(label: String, size: CGSize = CGSize(width: 400, height: 900),
                                 style: UIUserInterfaceStyle = .light) -> (ExactSession, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label)
        let p = session.presenter
        let window = UIWindow(frame: CGRect(origin: .zero, size: size))
        window.overrideUserInterfaceStyle = style
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        windows.append(window)
        session.activatedGeneration = session.generation
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": Double(size.width), "h": Double(size.height)],
            ["op": "content", "id": 1, "w": Double(size.width), "h": 4000.0],
        ]))
        window.layoutIfNeeded()
        p.textRasters.dropKept()
        p.textRasters.preraster.resetStats()
        return (session, window)
    }

    /// Builds a realistic virtualized list fill batch with `rows` × 5 unique
    /// paragraphs (title, subtitle, rating, price, padded badge).
    private func makeListFillBatch(rows: Int, idBase: Int = 100, rowOffset: Int = 0,
                                   yOffset: Double = 0, rowHeight: Double = 42) -> (Batch, [UInt32]) {
        var ops: [[String: Any]] = []
        var rowIds: [Int] = []
        var textIds: [UInt32] = []
        var nextId = idBase
        for r in 0..<rows {
            let labelIndex = r + rowOffset
            let rowId = nextId; nextId += 1
            rowIds.append(rowId)
            let y = yOffset + Double(r) * rowHeight
            ops.append(["op": "create", "id": rowId, "kind": "view"])
            ops.append(["op": "frame", "id": rowId, "x": 0.0, "y": y, "w": 390.0, "h": rowHeight])

            let specs: [(String, Double, Double, Double, Double, [String: Any], CGRect?)] = [
                ("Kitchen Bistro #\(labelIndex) — Handmade Pasta", 12, 2, 220, 18, ["font_size": 15.0, "font_weight": 600.0, "text_color": [20.0, 20.0, 24.0, 255.0]], nil),
                ("Italian · Fresh Noodles · Row \(labelIndex)", 12, 21, 220, 16, ["font_size": 12.0, "text_color": [110.0, 110.0, 118.0, 255.0]], nil),
                ("4.\(labelIndex % 10) (\(120 + labelIndex))", 240, 2, 70, 16, ["font_size": 12.0, "font_weight": 500.0, "text_color": [40.0, 40.0, 44.0, 255.0]], nil),
                ("$\(10 + labelIndex).95", 316, 2, 62, 18, ["font_size": 14.0, "font_weight": 700.0, "text_align": "right", "text_color": [15.0, 15.0, 18.0, 255.0]], nil),
                ("\(15 + labelIndex) min", 240, 20, 138, 18, ["font_size": 11.0, "text_color": [30.0, 90.0, 180.0, 255.0]], CGRect(x: 4, y: 1, width: 130, height: 16)),
            ]
            var childIds: [Int] = []
            for (text, x, ty, w, h, style, content) in specs {
                let tid = nextId; nextId += 1
                childIds.append(tid)
                textIds.append(UInt32(tid))
                ops.append(["op": "create", "id": tid, "kind": "text", "props": ["text": text], "style": style])
                ops.append(["op": "frame", "id": tid, "x": x, "y": ty, "w": w, "h": h])
                if let content {
                    ops.append(["op": "fieldContent", "id": tid,
                                "x": Double(content.minX), "y": Double(content.minY),
                                "w": Double(content.width), "h": Double(content.height)])
                }
            }
            ops.append(["op": "children", "id": rowId, "ids": childIds])
        }
        ops.append(["op": "children", "id": 1, "ids": rowIds])
        return (wireBatch(ops), textIds)
    }

    private func renderLayerRGBA(_ layer: CALayer, scale: CGFloat) -> [UInt8] {
        let width = max(1, Int((layer.bounds.width * scale).rounded(.up)))
        let height = max(1, Int((layer.bounds.height * scale).rounded(.up)))
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let space = CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        bytes.withUnsafeMutableBytes { raw in
            guard let ctx = CGContext(data: raw.baseAddress, width: width, height: height,
                                      bitsPerComponent: 8, bytesPerRow: width * 4,
                                      space: space, bitmapInfo: info) else { return }
            ctx.scaleBy(x: scale, y: scale)
            layer.render(in: ctx)
        }
        return bytes
    }

    /// Before/after measurement on 20 rows × 5 paragraphs = 100 unique paragraphs:
    /// pre-rastering while the fill waits eliminates urgent main-thread rasters
    /// and main-thread CoreText coverage paints on Core Animation commit (`NodeLayer.display()`).
    func testFillBatchPrerasterEliminatesUrgentMainRastersAndSpeedsDisplay() throws {
        // Wrap the 20 rows in an off-screen container (`id: 90` at `y = 2000`) so `apply`
        // mounts all 100 views without eager paint, then bring the container on-screen so
        // `NodeLayer.display()` exercises the exact #3286 Core Animation commit path.
        func wrappedBatch() -> (Batch, [UInt32]) {
            let (inner, ids) = makeListFillBatch(rows: 20, idBase: 100)
            var ops: [[String: Any]] = [
                ["op": "create", "id": 90, "kind": "view"],
                ["op": "frame", "id": 90, "x": 0.0, "y": 2000.0, "w": 390.0, "h": 840.0],
            ]
            var rowIds: [Int] = []
            for r in 0..<20 {
                let rowId = 100 + r * 6
                rowIds.append(rowId)
                ops.append(["op": "create", "id": rowId, "kind": "view"])
                ops.append(["op": "frame", "id": rowId, "x": 0.0, "y": Double(r) * 42.0, "w": 390.0, "h": 42.0])
                let specs: [(String, Double, Double, Double, Double, [String: Any], CGRect?)] = [
                    ("Kitchen Bistro #\(r) — Handmade Pasta", 12, 2, 220, 18, ["font_size": 15.0, "font_weight": 600.0, "text_color": [20.0, 20.0, 24.0, 255.0]], nil),
                    ("Italian · Fresh Noodles · Row \(r)", 12, 21, 220, 16, ["font_size": 12.0, "text_color": [110.0, 110.0, 118.0, 255.0]], nil),
                    ("4.\(r % 10) (\(120 + r))", 240, 2, 70, 16, ["font_size": 12.0, "font_weight": 500.0, "text_color": [40.0, 40.0, 44.0, 255.0]], nil),
                    ("$\(10 + r).95", 316, 2, 62, 18, ["font_size": 14.0, "font_weight": 700.0, "text_align": "right", "text_color": [15.0, 15.0, 18.0, 255.0]], nil),
                    ("\(15 + r) min", 240, 20, 138, 18, ["font_size": 11.0, "text_color": [30.0, 90.0, 180.0, 255.0]], CGRect(x: 4, y: 1, width: 130, height: 16)),
                ]
                var childIds: [Int] = []
                for (offset, (text, x, ty, w, h, style, content)) in specs.enumerated() {
                    let tid = rowId + 1 + offset
                    childIds.append(tid)
                    ops.append(["op": "create", "id": tid, "kind": "text", "props": ["text": text], "style": style])
                    ops.append(["op": "frame", "id": tid, "x": x, "y": ty, "w": w, "h": h])
                    if let content {
                        ops.append(["op": "fieldContent", "id": tid,
                                    "x": Double(content.minX), "y": Double(content.minY),
                                    "w": Double(content.width), "h": Double(content.height)])
                    }
                }
                ops.append(["op": "children", "id": rowId, "ids": childIds])
            }
            ops.append(["op": "children", "id": 90, "ids": rowIds])
            ops.append(["op": "children", "id": 1, "ids": [90]])
            _ = inner
            return (wireBatch(ops), ids)
        }

        let (batch, textIds) = wrappedBatch()
        XCTAssertEqual(textIds.count, 100)

        // Baseline: pre-raster disabled.
        let (baseSession, baseWindow) = makeListSession(label: "preraster-baseline")
        defer { baseSession.destroy() }
        let basePresenter = baseSession.presenter
        basePresenter.textRasters.preraster.enabled = false
        basePresenter.apply(batch)
        basePresenter.scrollPump.reset()
        basePresenter.views[90]?.frame.origin.y = 0
        baseWindow.layoutIfNeeded()
        let baseDisplayStart = CACurrentMediaTime()
        for id in textIds {
            basePresenter.views[id]?.layer.displayIfNeeded()
        }
        let baseDisplayMs = (CACurrentMediaTime() - baseDisplayStart) * 1000
        let baseStats = basePresenter.textRasters.preraster.snapshotStats()

        // Pre-raster enabled: pre-raster runs while the fill batch waits to land.
        let (preSession, preWindow) = makeListSession(label: "preraster-enabled")
        defer { preSession.destroy() }
        let prePresenter = preSession.presenter
        prePresenter.textRasters.preraster.enabled = true
        let submitted = preSession.prerasterFillForTests(batch, view: 1)
        XCTAssertEqual(submitted, 100, "every unique eligible paragraph submits")
        XCTAssertTrue(prePresenter.textRasters.preraster.waitAll(timeout: 5), "pre-raster workers finish")

        prePresenter.apply(batch)
        prePresenter.scrollPump.reset()
        prePresenter.views[90]?.frame.origin.y = 0
        preWindow.layoutIfNeeded()
        let preDisplayStart = CACurrentMediaTime()
        for id in textIds {
            prePresenter.views[id]?.layer.displayIfNeeded()
        }
        let preDisplayMs = (CACurrentMediaTime() - preDisplayStart) * 1000
        let preStats = prePresenter.textRasters.preraster.snapshotStats()

        XCTContext.runActivity(named: String(
            format: "T preraster 100-paragraphs base(urgent=%d cov=%d display_ms=%.2f) | pre(sub=%d done=%d hits=%d urgent=%d cov=%d display_ms=%.2f speedup=%.2fx)",
            baseStats.urgentMainRasters, baseStats.urgentCoveragePaints, baseDisplayMs,
            preStats.submitted, preStats.completed, preStats.hits,
            preStats.urgentMainRasters, preStats.urgentCoveragePaints, preDisplayMs,
            preDisplayMs > 0 ? baseDisplayMs / preDisplayMs : 0
        )) { _ in }
        print(String(
            format: "J preraster 100p base_urgent=%d base_cov=%d base_display_ms=%.2f pre_sub=%d pre_done=%d pre_hits=%d pre_urgent=%d pre_cov=%d pre_display_ms=%.2f",
            baseStats.urgentMainRasters, baseStats.urgentCoveragePaints, baseDisplayMs,
            preStats.submitted, preStats.completed, preStats.hits,
            preStats.urgentMainRasters, preStats.urgentCoveragePaints, preDisplayMs
        ))

        XCTAssertEqual(baseStats.hits, 0)
        XCTAssertEqual(baseStats.urgentMainRasters, 100, "baseline pays 100 urgent main rasters in display()")
        XCTAssertEqual(baseStats.urgentCoveragePaints, 100, "baseline pays 100 CoreText coverage paints on main")
        XCTAssertEqual(preStats.submitted, 100)
        XCTAssertEqual(preStats.completed, 100)
        XCTAssertEqual(preStats.hits, 100, "all 100 paragraphs hit pre-raster in display()")
        XCTAssertEqual(preStats.urgentMainRasters, 0, "zero urgent main-thread rasters")
        XCTAssertEqual(preStats.urgentCoveragePaints, 0, "zero main-thread CoreText coverage paints")
        XCTAssertLessThan(preDisplayMs, baseDisplayMs, "pre-rastered display() is faster on main than urgent rasterization")
        XCTAssertEqual(prePresenter.textRasters.preraster.storedCount, 0, "consumed entries leave the temporary store")
        XCTAssertEqual(prePresenter.textRasters.preraster.currentStoredBytes, 0)
        for id in textIds {
            let node = try XCTUnwrap(prePresenter.views[id])
            XCTAssertTrue(node.textRasterSettled, "node \(id) settled")
            XCTAssertNotNil(node.textRasterLayer, "node \(id) has raster layer")
        }
    }

    /// Pre-rastered paragraphs (plain single-color coverage, padded/clamped/ellipsized,
    /// multi-color inline `.paragraph` runs, and shadowed text) produce byte-for-byte
    /// identical rendered pixels to urgent main-thread rasterization.
    func testPrerasteredPixelsMatchUrgentRasterByteForByte() throws {
        let ops: [[String: Any]] = [
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 360.0, "h": 260.0],

            // 1. Plain single-color coverage
            ["op": "create", "id": 11, "kind": "text",
             "props": ["text": "Artisanal Sourdough Bakery"],
             "style": ["font_size": 17.0, "font_weight": 600.0, "text_color": [22.0, 28.0, 36.0, 255.0]]],
            ["op": "frame", "id": 11, "x": 8.0, "y": 8.0, "w": 300.0, "h": 24.0],

            // 2. Padded + line-clamp + ellipsis
            ["op": "create", "id": 12, "kind": "text",
             "props": ["text": "Freshly baked every single morning with organic heirloom grain and wild starter culture"],
             "style": ["font_size": 14.0, "line_clamp": 2.0, "overflow_x": "hidden", "text_overflow": "ellipsis",
                       "text_color": [70.0, 74.0, 80.0, 255.0]]],
            ["op": "frame", "id": 12, "x": 8.0, "y": 40.0, "w": 220.0, "h": 44.0],
            ["op": "fieldContent", "id": 12, "x": 6.0, "y": 4.0, "w": 208.0, "h": 36.0],

            // 3. Multi-color inline `.paragraph` runs (RGBA `.pixels` path)
            ["op": "create", "id": 13, "kind": "text",
             "style": ["font_size": 15.0, "text_color": [30.0, 30.0, 30.0, 255.0]]],
            ["op": "paragraph", "id": 13, "runs": [
                ["id": 1301, "parent": 13, "paint": true, "props": ["text": "4.9 ★ "],
                 "style": ["font_size": 15.0, "font_weight": 700.0, "text_color": [220.0, 140.0, 10.0, 255.0]]],
                ["id": 1302, "parent": 13, "paint": true, "props": ["text": "(312 reviews)"],
                 "style": ["font_size": 14.0, "text_color": [100.0, 105.0, 112.0, 255.0]]],
            ]],
            ["op": "frame", "id": 13, "x": 8.0, "y": 96.0, "w": 260.0, "h": 24.0],

            // 4. Text shadow
            ["op": "create", "id": 14, "kind": "text",
             "props": ["text": "Chef's Pick"],
             "style": ["font_size": 18.0, "font_weight": 700.0, "text_color": [255.0, 255.0, 255.0, 255.0],
                       "text_shadow": ["o": [1.0, 2.0], "b": 3.0, "c": [0.0, 0.0, 0.0, 140.0]]]],
            ["op": "frame", "id": 14, "x": 8.0, "y": 132.0, "w": 180.0, "h": 30.0],

            ["op": "children", "id": 10, "ids": [11, 12, 13, 14]],
            ["op": "children", "id": 1, "ids": [10]],
        ]
        let batch = wireBatch(ops)
        let ids: [UInt32] = [11, 12, 13, 14]

        let (preSession, preWindow) = makeListSession(label: "parity-pre")
        defer { preSession.destroy() }
        let preP = preSession.presenter
        XCTAssertEqual(preSession.prerasterFillForTests(batch, view: 1), ids.count)
        XCTAssertTrue(preP.textRasters.preraster.waitAll(timeout: 5))
        preP.apply(batch)
        preWindow.layoutIfNeeded()
        for id in ids { preP.views[id]?.layer.displayIfNeeded() }
        let preStats = preP.textRasters.preraster.snapshotStats()
        XCTAssertEqual(preStats.hits, ids.count)
        XCTAssertEqual(preStats.urgentMainRasters, 0)
        XCTAssertEqual(preStats.urgentCoveragePaints, 0)

        let (urgSession, urgWindow) = makeListSession(label: "parity-urg")
        defer { urgSession.destroy() }
        let urgP = urgSession.presenter
        urgP.textRasters.preraster.enabled = false
        urgP.apply(batch)
        urgWindow.layoutIfNeeded()
        for id in ids { urgP.views[id]?.layer.displayIfNeeded() }
        let urgStats = urgP.textRasters.preraster.snapshotStats()
        XCTAssertEqual(urgStats.hits, 0)
        XCTAssertEqual(urgStats.urgentMainRasters, ids.count)

        let scale = max(1, preWindow.screen.scale)
        for id in ids {
            let preNode = try XCTUnwrap(preP.views[id])
            let urgNode = try XCTUnwrap(urgP.views[id])
            XCTAssertEqual(preNode.textRasterFrame, urgNode.textRasterFrame, "node \(id) frame matches")
            let prePixels = renderLayerRGBA(preNode.layer, scale: scale)
            let urgPixels = renderLayerRGBA(urgNode.layer, scale: scale)
            XCTAssertEqual(prePixels, urgPixels, "node \(id) rendered pixels match byte-for-byte")
            XCTAssertTrue(prePixels.contains(where: { $0 != 0 }), "node \(id) drew visible pixels")
        }
    }

    /// Repeated labels across rows submit once, consume once, and share liveCoverage
    /// with every sibling row without running CoreText coverage paint on main.
    func testDeduplicationAndLiveCoverageSharingAcrossRepeatedLabels() throws {
        var ops: [[String: Any]] = []
        var rowIds: [Int] = []
        var textIds: [UInt32] = []
        var nextId = 200
        for r in 0..<20 {
            let rowId = nextId; nextId += 1
            rowIds.append(rowId)
            ops.append(["op": "create", "id": rowId, "kind": "view"])
            ops.append(["op": "frame", "id": rowId, "x": 0.0, "y": Double(r) * 32.0, "w": 380.0, "h": 30.0])
            let labels: [(String, Double, Double)] = [
                ("Kitchen #\(r)", 8, 160),
                ("Free delivery", 176, 110),
                ("4.9 ★", 294, 70),
            ]
            var children: [Int] = []
            for (text, x, w) in labels {
                let tid = nextId; nextId += 1
                children.append(tid)
                textIds.append(UInt32(tid))
                ops.append(["op": "create", "id": tid, "kind": "text",
                            "props": ["text": text],
                            "style": ["font_size": 14.0, "text_color": [25.0, 25.0, 30.0, 255.0]]])
                ops.append(["op": "frame", "id": tid, "x": x, "y": 4.0, "w": w, "h": 22.0])
            }
            ops.append(["op": "children", "id": rowId, "ids": children])
        }
        ops.append(["op": "children", "id": 1, "ids": rowIds])
        let batch = wireBatch(ops)

        let (session, window) = makeListSession(label: "preraster-dedup")
        defer { session.destroy() }
        let p = session.presenter
        XCTAssertEqual(session.prerasterFillForTests(batch, view: 1), 22, "20 unique + 2 repeated labels")
        XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
        p.apply(batch)
        window.layoutIfNeeded()
        for id in textIds { p.views[id]?.layer.displayIfNeeded() }

        let stats = p.textRasters.preraster.snapshotStats()
        XCTAssertEqual(stats.submitted, 22)
        XCTAssertEqual(stats.completed, 22)
        XCTAssertEqual(stats.hits, 22, "first display of each unique key consumes pre-raster")
        XCTAssertEqual(stats.urgentMainRasters, 0)
        XCTAssertEqual(stats.urgentCoveragePaints, 0, "repeated labels reuse liveCoverage directly")
        for id in textIds {
            XCTAssertTrue(try XCTUnwrap(p.views[id]).textRasterSettled)
        }
    }

    /// Pre-rastered entries never alias stale appearance, scale, system color
    /// generation, text namespace, or survive reset/teardown.
    func testInvalidationOnAppearanceScaleNamespaceSystemColorAndReset() throws {
        let lightDarkBatch = wireBatch([
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 300.0, "h": 40.0],
            ["op": "create", "id": 21, "kind": "text",
             "props": ["text": "Adaptive ink"],
             "style": ["font_size": 16.0, "text_color": [["sys": "labelColor", "c": [0.0, 0.0, 0.0, 255.0]]][0]]],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 260.0, "h": 24.0],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 1, "ids": [20]],
        ])

        // 1. Appearance flip (light -> dark) misses pre-raster cleanly.
        do {
            let (session, window) = makeListSession(label: "inv-dark", style: .light)
            defer { session.destroy() }
            let p = session.presenter
            XCTAssertEqual(session.prerasterFillForTests(lightDarkBatch, view: 1), 1)
            XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
            window.overrideUserInterfaceStyle = .dark
            window.layoutIfNeeded()
            p.apply(lightDarkBatch)
            window.layoutIfNeeded()
            p.views[21]?.layer.displayIfNeeded()
            let stats = p.textRasters.preraster.snapshotStats()
            XCTAssertEqual(stats.hits, 0, "dark mode must not reuse light-mode pre-raster")
            XCTAssertEqual(stats.urgentMainRasters, 1)
            let spec = try XCTUnwrap(p.views[21]).paragraphSpec()
            XCTAssertGreaterThan(spec.color[0], 200, "rendered with dark-mode label ink")
        }

        // 2. Display scale mismatch misses pre-raster cleanly.
        do {
            let offscreenBatch = wireBatch([
                ["op": "create", "id": 22, "kind": "view"],
                ["op": "frame", "id": 22, "x": 0.0, "y": 2000.0, "w": 300.0, "h": 40.0],
                ["op": "create", "id": 23, "kind": "text",
                 "props": ["text": "Scale sensitive"],
                 "style": ["font_size": 16.0, "text_color": [20.0, 20.0, 20.0, 255.0]]],
                ["op": "frame", "id": 23, "x": 0.0, "y": 0.0, "w": 260.0, "h": 24.0],
                ["op": "children", "id": 22, "ids": [23]],
                ["op": "children", "id": 1, "ids": [22]],
            ])
            let (session, window) = makeListSession(label: "inv-scale")
            defer { session.destroy() }
            let p = session.presenter
            XCTAssertEqual(session.prerasterFillForTests(offscreenBatch, view: 1), 1)
            XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
            p.apply(offscreenBatch)
            window.layoutIfNeeded()
            let node = try XCTUnwrap(p.views[23])
            let otherScale = max(1, window.screen.scale) == 2 ? CGFloat(3) : CGFloat(2)
            XCTAssertTrue(p.textRasters.ensure(node, urgent: true, now: true, scale: otherScale))
            let stats = p.textRasters.preraster.snapshotStats()
            XCTAssertEqual(stats.hits, 0, "different display scale must not reuse pre-raster")
            XCTAssertEqual(node.textRasterScale, otherScale)
        }

        // 3. Text namespace change invalidates stored pre-rasters.
        do {
            let (session, window) = makeListSession(label: "inv-ns")
            defer { session.destroy() }
            let p = session.presenter
            XCTAssertEqual(session.prerasterFillForTests(lightDarkBatch, view: 1), 1)
            XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
            XCTAssertEqual(p.textRasters.preraster.storedCount, 1)
            session.text.install(nil)
            p.reconcileTextNamespace()
            XCTAssertEqual(p.textRasters.preraster.storedCount, 0, "namespace change clears pre-raster store")
            p.apply(lightDarkBatch)
            window.layoutIfNeeded()
            p.views[21]?.layer.displayIfNeeded()
            XCTAssertEqual(p.textRasters.preraster.snapshotStats().hits, 0)
        }

        // 4. SystemColor generation invalidation misses pre-raster cleanly.
        do {
            let (session, window) = makeListSession(label: "inv-syscolor")
            defer { session.destroy() }
            let p = session.presenter
            XCTAssertEqual(session.prerasterFillForTests(lightDarkBatch, view: 1), 1)
            XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
            SystemColor.invalidate()
            p.apply(lightDarkBatch)
            window.layoutIfNeeded()
            p.views[21]?.layer.displayIfNeeded()
            XCTAssertEqual(p.textRasters.preraster.snapshotStats().hits, 0, "SystemColor.invalidate bumps generation")
        }

        // 5. Teardown / reset while pre-raster ops are queued cancels safely.
        do {
            let (batch, _) = makeListFillBatch(rows: 6)
            let (session, _) = makeListSession(label: "inv-reset")
            let p = session.presenter
            RegionTextExecutor.queue.isSuspended = true
            let submitted = session.prerasterFillForTests(batch, view: 1)
            XCTAssertEqual(submitted, 30)
            p.reset()
            XCTAssertEqual(p.textRasters.preraster.storedCount, 0)
            XCTAssertEqual(p.textRasters.preraster.currentStoredBytes, 0)
            session.destroy()
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
            XCTAssertEqual(p.textRasters.preraster.storedCount, 0)
        }
    }

    /// Paragraphs that depend on view tint, flow/columns, markdown, numerals,
    /// background-clip text, hidden visibility, or blocking in-batch ancestors
    /// skip pre-raster and render identically via main.
    func testNonEligibleParagraphsSkipPrerasterAndFallbackCleanly() throws {
        let ops: [[String: Any]] = [
            ["op": "create", "id": 30, "kind": "view"],
            ["op": "frame", "id": 30, "x": 0.0, "y": 0.0, "w": 380.0, "h": 400.0],

            // Only eligible paragraph (#31)
            ["op": "create", "id": 31, "kind": "text", "props": ["text": "Eligible label"],
             "style": ["font_size": 15.0, "text_color": [10.0, 10.0, 10.0, 255.0]]],
            ["op": "frame", "id": 31, "x": 0.0, "y": 0.0, "w": 200.0, "h": 22.0],

            // Ineligible: background_clip: text
            ["op": "create", "id": 32, "kind": "text", "props": ["text": "Clipped"],
             "style": ["font_size": 15.0, "background_clip": "text"]],
            ["op": "frame", "id": 32, "x": 0.0, "y": 24.0, "w": 200.0, "h": 22.0],

            // Ineligible: content_transition: numeric
            ["op": "create", "id": 33, "kind": "text", "props": ["text": "42"],
             "style": ["font_size": 15.0, "content_transition": "numeric"]],
            ["op": "frame", "id": 33, "x": 0.0, "y": 48.0, "w": 200.0, "h": 22.0],

            // Ineligible: markdown
            ["op": "create", "id": 34, "kind": "text", "props": ["text": "**Bold**", "markup": "markdown"],
             "style": ["font_size": 15.0]],
            ["op": "frame", "id": 34, "x": 0.0, "y": 72.0, "w": 200.0, "h": 22.0],

            // Ineligible: @tint
            ["op": "create", "id": 35, "kind": "text", "props": ["text": "Tinted"],
             "style": ["font_size": 15.0, "text_color": ["sys": "@tint", "c": [0.0, 122.0, 255.0, 255.0]]]],
            ["op": "frame", "id": 35, "x": 0.0, "y": 96.0, "w": 200.0, "h": 22.0],

            // Ineligible: visibility: hidden
            ["op": "create", "id": 36, "kind": "text", "props": ["text": "Hidden"],
             "style": ["font_size": 15.0, "visibility": "hidden"]],
            ["op": "frame", "id": 36, "x": 0.0, "y": 120.0, "w": 200.0, "h": 22.0],

            // Ineligible: flow exclusion
            ["op": "create", "id": 37, "kind": "text", "props": ["text": "Flowed text"],
             "style": ["font_size": 15.0]],
            ["op": "frame", "id": 37, "x": 0.0, "y": 144.0, "w": 200.0, "h": 22.0],
            ["op": "flow", "id": 37, "shapes": [["kind": "rect", "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0]]],

            // Ineligible: ancestor with text_decoration_line
            ["op": "create", "id": 38, "kind": "view", "style": ["text_decoration_line": "underline"]],
            ["op": "frame", "id": 38, "x": 0.0, "y": 170.0, "w": 200.0, "h": 24.0],
            ["op": "create", "id": 39, "kind": "text", "props": ["text": "Decorated child"], "style": ["font_size": 15.0]],
            ["op": "frame", "id": 39, "x": 0.0, "y": 0.0, "w": 200.0, "h": 22.0],
            ["op": "children", "id": 38, "ids": [39]],

            // Ineligible: ancestor with color_scheme override
            ["op": "create", "id": 40, "kind": "view", "style": ["color_scheme": "dark"]],
            ["op": "frame", "id": 40, "x": 0.0, "y": 200.0, "w": 200.0, "h": 24.0],
            ["op": "create", "id": 41, "kind": "text", "props": ["text": "Dark scheme child"], "style": ["font_size": 15.0]],
            ["op": "frame", "id": 41, "x": 0.0, "y": 0.0, "w": 200.0, "h": 22.0],
            ["op": "children", "id": 40, "ids": [41]],

            // Ineligible: ancestor with display: none
            ["op": "create", "id": 42, "kind": "view", "style": ["display": "none"]],
            ["op": "frame", "id": 42, "x": 0.0, "y": 230.0, "w": 200.0, "h": 24.0],
            ["op": "create", "id": 43, "kind": "text", "props": ["text": "Display none child"], "style": ["font_size": 15.0]],
            ["op": "frame", "id": 43, "x": 0.0, "y": 0.0, "w": 200.0, "h": 22.0],
            ["op": "children", "id": 42, "ids": [43]],

            ["op": "children", "id": 30, "ids": [31, 32, 33, 34, 35, 36, 37, 38, 40, 42]],
            ["op": "children", "id": 1, "ids": [30]],
        ]
        let batch = wireBatch(ops)
        let (session, window) = makeListSession(label: "preraster-ineligible")
        defer { session.destroy() }
        let p = session.presenter
        XCTAssertEqual(session.prerasterFillForTests(batch, view: 1), 1, "only #31 is eligible")
        XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
        p.apply(batch)
        window.layoutIfNeeded()
        for id: UInt32 in [31, 35, 39, 41] {
            p.views[id]?.layer.displayIfNeeded()
        }
        let stats = p.textRasters.preraster.snapshotStats()
        XCTAssertEqual(stats.hits, 1, "only eligible #31 consumed pre-raster")
        XCTAssertTrue(try XCTUnwrap(p.views[31]).textRasterSettled)
        XCTAssertTrue(try XCTUnwrap(p.views[35]).textRasterSettled, "@tint fell back cleanly")
        XCTAssertTrue(try XCTUnwrap(p.views[39]).textRasterSettled, "decorated ancestor fell back cleanly")
        XCTAssertTrue(try XCTUnwrap(p.views[41]).textRasterSettled, "color_scheme ancestor fell back cleanly")
    }

    /// Per-batch submission count and total stored entry/byte budgets stay bounded.
    func testBoundsCapBatchAndStoredEntries() throws {
        let (session, _) = makeListSession(label: "preraster-bounds")
        defer { session.destroy() }
        let p = session.presenter

        let (bigBatch, _) = makeListFillBatch(rows: 40, idBase: 1000) // 200 unique paragraphs
        let firstSubmitted = session.prerasterFillForTests(bigBatch, view: 1)
        XCTAssertEqual(firstSubmitted, FillPrerasterStore.maxBatchEntries, "single batch capped at maxBatchEntries")
        XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
        XCTAssertLessThanOrEqual(p.textRasters.preraster.storedCount, FillPrerasterStore.maxStoredEntries)
        XCTAssertLessThanOrEqual(p.textRasters.preraster.currentStoredBytes, FillPrerasterStore.maxStoredBytes)

        // Two more full batches (384 unique paragraphs total) evict oldest finished entries to stay within limits.
        for batchIndex in 1...2 {
            let (extra, _) = makeListFillBatch(rows: 30, idBase: 2000 + batchIndex * 1000, rowOffset: batchIndex * 100)
            let count = session.prerasterFillForTests(extra, view: 1)
            XCTAssertEqual(count, FillPrerasterStore.maxBatchEntries)
            XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
            XCTAssertLessThanOrEqual(p.textRasters.preraster.storedCount, FillPrerasterStore.maxStoredEntries)
            XCTAssertLessThanOrEqual(p.textRasters.preraster.currentStoredBytes, FillPrerasterStore.maxStoredBytes)
        }
    }

    /// Urgent demand abandons an unstarted queued pre-raster immediately without
    /// blocking; non-urgent refresh attaches a waiter without spawning a duplicate `Work`.
    func testUrgentAbandonsQueuedEntryAndBackgroundAttachesWaiter() throws {
        // 1. Urgent display abandons unstarted queued entry cleanly.
        do {
            let batch = wireBatch([
                ["op": "create", "id": 50, "kind": "view"],
                ["op": "frame", "id": 50, "x": 0.0, "y": 0.0, "w": 320.0, "h": 40.0],
                ["op": "create", "id": 51, "kind": "text", "props": ["text": "Abandon queued urgent"],
                 "style": ["font_size": 16.0, "text_color": [10.0, 10.0, 10.0, 255.0]]],
                ["op": "frame", "id": 51, "x": 0.0, "y": 0.0, "w": 280.0, "h": 24.0],
                ["op": "children", "id": 50, "ids": [51]],
                ["op": "children", "id": 1, "ids": [50]],
            ])
            let (session, window) = makeListSession(label: "preraster-abandon")
            defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
            let p = session.presenter
            RegionTextExecutor.queue.isSuspended = true
            XCTAssertEqual(session.prerasterFillForTests(batch, view: 1), 1)
            p.apply(batch)
            window.layoutIfNeeded()
            let node = try XCTUnwrap(p.views[51])
            XCTAssertTrue(p.textRasters.ensure(node, urgent: true))
            XCTAssertTrue(node.textRasterSettled, "urgent display renders immediately while queue is suspended")
            let stats = p.textRasters.preraster.snapshotStats()
            XCTAssertEqual(stats.abandonedOnUrgent, 1)
            XCTAssertEqual(stats.urgentMainRasters, 1)
            RegionTextExecutor.queue.isSuspended = false
            RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        }

        // 2. Non-urgent refresh attaches waiter and settles with zero duplicate `Work`.
        do {
            let batch = wireBatch([
                ["op": "create", "id": 60, "kind": "view"],
                ["op": "frame", "id": 60, "x": 0.0, "y": 1100.0, "w": 320.0, "h": 40.0],
                ["op": "create", "id": 61, "kind": "text", "props": ["text": "Offscreen attached waiter"],
                 "style": ["font_size": 16.0, "text_color": [10.0, 10.0, 10.0, 255.0]]],
                ["op": "frame", "id": 61, "x": 0.0, "y": 0.0, "w": 280.0, "h": 24.0],
                ["op": "children", "id": 60, "ids": [61]],
                ["op": "children", "id": 1, "ids": [60]],
            ])
            let (session, window) = makeListSession(label: "preraster-attach")
            defer { session.destroy(); RegionTextExecutor.queue.isSuspended = false }
            let p = session.presenter
            RegionTextExecutor.queue.isSuspended = true
            XCTAssertEqual(session.prerasterFillForTests(batch, view: 1), 1)
            p.apply(batch)
            window.layoutIfNeeded()
            let node = try XCTUnwrap(p.views[61])
            XCTAssertTrue(p.textRasters.ensure(node, urgent: false))
            let midStats = p.textRasters.preraster.snapshotStats()
            XCTAssertEqual(midStats.attachedWaiters, 1, "non-urgent attached to in-flight pre-raster")
            XCTAssertEqual(midStats.workerRasters, 0, "no duplicate Work spawned")
            XCTAssertEqual(p.textRasters.inFlight, 0)
            XCTAssertFalse(node.textRasterReady)

            RegionTextExecutor.queue.isSuspended = false
            p.textRasters.settleVisible([node])
            XCTAssertTrue(node.textRasterReady, "waiter published when pre-raster completed")
            XCTAssertTrue(node.textRasterSettled)
        }
    }

    /// End-to-end real virtualized list (`SHOP_SCROLL`) with `ExactSession.asyncFills = true`:
    /// async `sendFill` pre-rasters newly built rows on `RegionTextExecutor.queue` before
    /// they mount and display on main, reducing post-mount raster work.
    func testEndToEndAsyncListFillPrerastersRealRowsOnShopScroll() throws {
        func runShopFill(prerasterEnabled: Bool) throws -> (submitted: Int, hits: Int, urgent: Int, coverage: Int, workers: Int, displayMs: Double) {
            let previous = ExactSession.asyncFills
            ExactSession.asyncFills = true
            defer { ExactSession.asyncFills = previous }

            let session = ExactApp.shared.makeSession(label: "shop-preraster-\(prerasterEnabled)")
            let p = session.presenter
            let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 700))
            defer { session.destroy(); window.isHidden = true }
            window.addSubview(p.viewport)
            p.viewport.frame = window.bounds
            window.makeKeyAndVisible()
            XCTAssertNil(session.boot(plan: try fixturePlan("SHOP_SCROLL"), size: window.bounds.size).error)
            let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "product-grid" })
            let scroll = try XCTUnwrap(node.scrollView)
            for _ in 0..<8 {
                p.scrollPump.settle()
                session.drainFill()
                if p.collections.fillPending.isEmpty { break }
            }
            waitForMainQueue("initial grid settled")
            p.textRasters.dropKept()
            p.textRasters.preraster.enabled = prerasterEnabled
            p.textRasters.preraster.resetStats()

            // Advance the scrollport in realistic steps so `sendFill` posts async fill batches.
            var time = CACurrentMediaTime()
            p.scrollPump.clock = { time }
            var displayMs = 0.0
            for step in 1...12 {
                time += 1.0 / 60
                let target = min(scroll.contentSize.height - scroll.bounds.height, CGFloat(step) * 260)
                scroll.contentOffset.y = target
                p.scrollPump.slice(until: .infinity)
                Owner.shared.sync {}
                if prerasterEnabled {
                    XCTAssertTrue(p.textRasters.preraster.waitAll(timeout: 5))
                }
                let start = CACurrentMediaTime()
                session.drainFill()
                FrameClock.shared.drop(p.scrollPump)
                waitForMainQueue("land async fill")
                window.layoutIfNeeded()
                p.paintVisibleText()
                for textNode in p.textViews.values where p.textIsVisible(textNode) {
                    textNode.layer.displayIfNeeded()
                }
                displayMs += (CACurrentMediaTime() - start) * 1000
            }
            let stats = p.textRasters.preraster.snapshotStats()
            return (stats.submitted, stats.hits, stats.urgentMainRasters, stats.urgentCoveragePaints, stats.workerRasters, displayMs)
        }

        let off = try runShopFill(prerasterEnabled: false)
        let on = try runShopFill(prerasterEnabled: true)
        let offPostMount = off.urgent + off.workers
        let onPostMount = on.urgent + on.workers
        XCTContext.runActivity(named: String(
            format: "T shop-e2e off(urgent=%d cov=%d workers=%d total=%d ms=%.2f) on(sub=%d hits=%d urgent=%d cov=%d workers=%d total=%d ms=%.2f)",
            off.urgent, off.coverage, off.workers, offPostMount, off.displayMs,
            on.submitted, on.hits, on.urgent, on.coverage, on.workers, onPostMount, on.displayMs
        )) { _ in }
        print(String(
            format: "J shop-e2e off(urgent=%d cov=%d workers=%d ms=%.2f) on(sub=%d hits=%d urgent=%d cov=%d workers=%d ms=%.2f)",
            off.urgent, off.coverage, off.workers, off.displayMs,
            on.submitted, on.hits, on.urgent, on.coverage, on.workers, on.displayMs
        ))
        XCTAssertEqual(off.submitted, 0)
        XCTAssertEqual(off.hits, 0)
        XCTAssertGreaterThan(offPostMount, 0, "baseline shop scroll must raster newly mounted rows after mount")
        XCTAssertGreaterThan(on.submitted, 0, "async fills submitted pre-raster jobs")
        XCTAssertGreaterThan(on.hits, 0, "mounted shop rows consumed pre-rastered images")
        XCTAssertLessThan(onPostMount, offPostMount, "pre-raster reduced post-mount raster work on real shop rows")
    }
}
#endif
