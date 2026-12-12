#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCore
@testable import ExactImages

/// Scaling and behavioral regressions for `#1375` (first build of a large iOS view tree):
/// verifies linear O(N) scaling across 400 -> 1,600+ nodes on closed-menu, box-extension,
/// populated image-reveal, disabled-root, and deep-nesting workloads.
final class FirstBuildScalingIOSTests: XCTestCase {
    private var window: UIWindow?

    private static let pngDataURL =
        "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="

    override func tearDown() {
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private func makeSession() -> ExactSession {
        let session = ExactApp.shared.makeSession(label: "scale-\(UUID().uuidString)")
        let host = UIViewController()
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let win = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 402, height: 874))
        win.frame = CGRect(x: 0, y: 0, width: 402, height: 874)
        win.rootViewController = host
        win.makeKeyAndVisible()
        let vp = session.presenter.viewport
        host.view.addSubview(vp)
        vp.frame = host.view.bounds
        host.view.layoutIfNeeded()
        window = win
        return session
    }

    private func buildTableBatch(rows: Int, withMenus: Bool = false, duplicateMenuIDs: Bool = false,
                                 withImages: Bool = false, withExtensions: Bool = false,
                                 withDisabledRoot: Bool = false, withDecoratedAncestor: Bool = false,
                                 deepNesting: Int = 0) -> (batch: Batch, nodes: Int, imageIDs: [UInt32]) {
        var ops: [[String: Any]] = []
        var controlReads: [UInt32: ControlRead] = [:]
        var imageIDs: [UInt32] = []
        var nextID: UInt32 = 10

        func alloc() -> UInt32 {
            let id = nextID
            nextID += 1
            return id
        }

        let rootID: UInt32 = 1
        let scrollID: UInt32 = 2
        let listID: UInt32 = 3

        var rootStyle: [String: Any] = ["background_color": "#ffffff"]
        if withDecoratedAncestor { rootStyle["text_decoration_line"] = "underline" }
        var rootProps: [String: Any] = [:]
        if withDisabledRoot { rootProps["accessibilityDisabled"] = "true" }
        ops.append(["op": "create", "id": rootID, "kind": "view", "style": rootStyle, "props": rootProps])
        ops.append(["op": "create", "id": scrollID, "kind": "scroll", "style": ["overflow_y": "scroll"]])

        var wrapperIDs: [UInt32] = []
        for _ in 0..<deepNesting {
            let w = alloc()
            ops.append(["op": "create", "id": w, "kind": "view", "style": [String: Any]()])
            wrapperIDs.append(w)
        }
        ops.append(["op": "create", "id": listID, "kind": "view", "style": [String: Any]()])

        var rowIDs: [UInt32] = []
        var childOps: [[String: Any]] = []
        var frameOps: [[String: Any]] = []

        for r in 0..<rows {
            let row = alloc(), left = alloc(), right = alloc()
            let t1 = alloc(), t2 = alloc(), t3 = alloc(), btn = alloc(), svg = alloc()
            rowIDs.append(row)

            var rowProps: [String: Any] = [:]
            if withExtensions { rowProps["boxExtension"] = "4 4 4 4" }
            ops.append(["op": "create", "id": row, "kind": "view", "style": [String: Any](), "props": rowProps])
            ops.append(["op": "create", "id": left, "kind": "view", "style": [String: Any]()])
            ops.append(["op": "create", "id": right, "kind": "view", "style": [String: Any]()])
            ops.append(["op": "create", "id": t1, "kind": "text", "style": ["font_size": 15.0], "props": ["text": "Row \(r) title", "id": "lbl-\(r)"]])
            ops.append(["op": "create", "id": t2, "kind": "text", "style": ["font_size": 13.0], "props": ["text": "Subtitle \(r)"]])
            ops.append(["op": "create", "id": t3, "kind": "text", "style": ["font_size": 12.0], "props": ["text": "12:34"]])
            ops.append(["op": "create", "id": btn, "kind": "control", "style": [String: Any](),
                        "props": ["type": "button", "accessibilityLabelledBy": "lbl-\(r)"], "handlers": ["press"]])
            controlReads[btn] = ControlRead(face: Data(#"{"button":true,"title":"Open"}"#.utf8))
            ops.append(["op": "create", "id": svg, "kind": "svg", "style": [String: Any]()])

            var leftKids: [UInt32] = [svg, t1, t2]
            var rightKids: [UInt32] = [t3, btn]

            if withImages {
                let img = alloc()
                imageIDs.append(img)
                ops.append(["op": "create", "id": img, "kind": "image", "style": [String: Any](),
                            "props": ["src": Self.pngDataURL, "decoding": "sync"]])
                leftKids.append(img)
                frameOps.append(["op": "frame", "id": img, "x": 0.0, "y": 0.0, "w": 24.0, "h": 24.0])
            }

            if withMenus {
                for m in 0..<2 {
                    let popID = alloc(), item1 = alloc(), item2 = alloc(), trigID = alloc()
                    let popName = duplicateMenuIDs ? "shared-menu-\(m)" : "menu-\(r)-\(m)"
                    ops.append(["op": "create", "id": popID, "kind": "view", "style": [String: Any](),
                                "props": ["popover": "auto", "accessibilityRole": "menu", "id": popName]])
                    ops.append(["op": "create", "id": item1, "kind": "control", "style": [String: Any](),
                                "props": ["type": "button", "accessibilityRole": "menuitem"], "handlers": ["press"]])
                    ops.append(["op": "create", "id": item2, "kind": "control", "style": [String: Any](),
                                "props": ["type": "button", "accessibilityRole": "menuitem"], "handlers": ["press"]])
                    controlReads[item1] = ControlRead(face: Data(#"{"button":true,"title":"Edit"}"#.utf8))
                    controlReads[item2] = ControlRead(face: Data(#"{"button":true,"title":"Delete"}"#.utf8))
                    ops.append(["op": "create", "id": trigID, "kind": "control", "style": [String: Any](),
                                "props": ["type": "button", "popovertarget": popName], "handlers": ["press"]])
                    controlReads[trigID] = ControlRead(face: Data(#"{"button":true,"title":"..."}"#.utf8))
                    childOps.append(["op": "children", "id": popID, "ids": [item1, item2]])
                    rightKids.append(contentsOf: [trigID, popID])
                    frameOps.append(["op": "frame", "id": trigID, "x": 60.0, "y": 4.0, "w": 28.0, "h": 28.0])
                    frameOps.append(["op": "frame", "id": popID, "x": 0.0, "y": 0.0, "w": 160.0, "h": 80.0])
                }
            }

            childOps.append(["op": "children", "id": left, "ids": leftKids])
            childOps.append(["op": "children", "id": right, "ids": rightKids])
            childOps.append(["op": "children", "id": row, "ids": [left, right]])

            let y = Double(r) * 44.0
            frameOps.append(["op": "frame", "id": row, "x": 0.0, "y": y, "w": 390.0, "h": 44.0])
            frameOps.append(["op": "frame", "id": left, "x": 0.0, "y": 0.0, "w": 260.0, "h": 44.0])
            frameOps.append(["op": "frame", "id": right, "x": 260.0, "y": 0.0, "w": 130.0, "h": 44.0])
            frameOps.append(["op": "frame", "id": svg, "x": 8.0, "y": 14.0, "w": 16.0, "h": 16.0])
            frameOps.append(["op": "frame", "id": t1, "x": 32.0, "y": 4.0, "w": 220.0, "h": 18.0])
            frameOps.append(["op": "frame", "id": t2, "x": 32.0, "y": 22.0, "w": 220.0, "h": 16.0])
            frameOps.append(["op": "frame", "id": t3, "x": 0.0, "y": 12.0, "w": 40.0, "h": 16.0])
            frameOps.append(["op": "frame", "id": btn, "x": 44.0, "y": 6.0, "w": 52.0, "h": 30.0])
        }

        ops.append(contentsOf: childOps)
        ops.append(["op": "children", "id": listID, "ids": rowIDs])
        if wrapperIDs.isEmpty {
            ops.append(["op": "children", "id": scrollID, "ids": [listID]])
        } else {
            ops.append(["op": "children", "id": wrapperIDs.last!, "ids": [listID]])
            for idx in stride(from: wrapperIDs.count - 1, through: 1, by: -1) {
                ops.append(["op": "children", "id": wrapperIDs[idx - 1], "ids": [wrapperIDs[idx]]])
            }
            ops.append(["op": "children", "id": scrollID, "ids": [wrapperIDs[0]]])
        }
        ops.append(["op": "children", "id": rootID, "ids": [scrollID]])
        ops.append(["op": "roots", "ids": [rootID]])

        ops.append(["op": "frame", "id": rootID, "x": 0.0, "y": 0.0, "w": 402.0, "h": 874.0])
        ops.append(["op": "frame", "id": scrollID, "x": 0.0, "y": 0.0, "w": 402.0, "h": 874.0])
        let totalH = Double(rows) * 44.0
        ops.append(["op": "content", "id": scrollID, "x": 0.0, "y": 0.0, "w": 402.0, "h": totalH])
        for w in wrapperIDs {
            ops.append(["op": "frame", "id": w, "x": 0.0, "y": 0.0, "w": 402.0, "h": totalH])
        }
        ops.append(["op": "frame", "id": listID, "x": 0.0, "y": 0.0, "w": 402.0, "h": totalH])
        ops.append(contentsOf: frameOps)

        var batch = wireBatch(ops)
        batch.controlReads = controlReads
        return (batch, Int(nextID - 10) + 3, imageIDs)
    }

    private func measureMin(_ name: String, rowsLow: Int, rowsHigh: Int, trials: Int = 2,
                            withMenus: Bool = false, duplicateMenuIDs: Bool = false,
                            withImages: Bool = false, withExtensions: Bool = false,
                            withDisabledRoot: Bool = false, withDecoratedAncestor: Bool = false,
                            deepNesting: Int = 0) -> (ratio: Double, lowNodes: Int, highNodes: Int) {
        func runOnce(_ rows: Int) -> (nodes: Int, applyMs: Double, revealMs: Double, flushMs: Double, parts: [String: Double]) {
            let built = buildTableBatch(
                rows: rows, withMenus: withMenus, duplicateMenuIDs: duplicateMenuIDs,
                withImages: withImages, withExtensions: withExtensions,
                withDisabledRoot: withDisabledRoot, withDecoratedAncestor: withDecoratedAncestor,
                deepNesting: deepNesting
            )
            let session = makeSession()
            let t0 = CACurrentMediaTime()
            ApplyProfile.begin()
            session.presenter.apply(built.batch)
            let parts = ApplyProfile.end()
            let t1 = CACurrentMediaTime()
            if withImages, let loader = session.rasters as? RasterLoader {
                for id in built.imageIDs {
                    if let img = session.presenter.views[id] {
                        img.loadGeneration = 1
                        _ = loader.load(img, source: Self.pngDataURL, resolver: session.app.resolver)
                    }
                }
            }
            let tr0 = CACurrentMediaTime()
            session.rasters?.finishBatchReveal()
            let tr1 = CACurrentMediaTime()
            window?.layoutIfNeeded()
            CATransaction.flush()
            let t3 = CACurrentMediaTime()
            let applyMs = (t1 - t0) * 1000
            let revealMs = (tr1 - tr0) * 1000
            let flushMs = (t3 - tr1) * 1000
            session.destroy()
            window?.isHidden = true
            window = nil
            return (built.nodes, applyMs, revealMs, flushMs, parts)
        }
        // Warm up caches before timing.
        _ = runOnce(rowsLow)
        var bestLow = runOnce(rowsLow)
        var bestHigh = runOnce(rowsHigh)
        for _ in 1..<trials {
            let l = runOnce(rowsLow)
            if l.applyMs < bestLow.applyMs { bestLow = l }
            let h = runOnce(rowsHigh)
            if h.applyMs < bestHigh.applyMs { bestHigh = h }
        }
        let nRatio = Double(bestHigh.nodes) / Double(bestLow.nodes)
        let applyRatio = bestHigh.applyMs / max(0.01, bestLow.applyMs)
        let topLow = bestLow.parts.sorted { $0.value > $1.value }.prefix(5).map { String(format: "%@=%.1f", $0.key, $0.value) }.joined(separator: " ")
        let topHigh = bestHigh.parts.sorted { $0.value > $1.value }.prefix(5).map { String(format: "%@=%.1f", $0.key, $0.value) }.joined(separator: " ")
        print(String(format: "=== %@ ===\n  low : nodes=%4d apply=%6.2fms reveal=%5.2fms flush=%5.2fms | %@\n  high: nodes=%4d apply=%6.2fms reveal=%5.2fms flush=%5.2fms | %@\n  RATIO (%.2fx nodes): apply=%.2fx (linear=%.2fx, quad=%.2fx)",
                     name, bestLow.nodes, bestLow.applyMs, bestLow.revealMs, bestLow.flushMs, topLow,
                     bestHigh.nodes, bestHigh.applyMs, bestHigh.revealMs, bestHigh.flushMs, topHigh,
                     nRatio, applyRatio, nRatio, nRatio * nRatio))
        return (applyRatio, bestLow.nodes, bestHigh.nodes)
    }

    func testFirstBuildScalesLinearlyAcross400To1600Nodes() {
        ExactImages.install()
        let cases: [(String, Int, Int, Bool, Bool, Bool, Bool, Bool, Bool, Int)] = [
            ("Plain table", 50, 200, false, false, false, false, false, false, 0),
            ("Closed menus (unique IDs)", 50, 200, true, false, false, false, false, false, 0),
            ("Closed menus (duplicate IDs)", 50, 200, true, true, false, false, false, false, 0),
            ("Populated images + boxExtension", 50, 200, false, false, true, true, false, false, 0),
            ("Disabled root + text-decoration + 25-deep", 50, 200, false, false, false, false, true, true, 25),
        ]
        for c in cases {
            let res = measureMin(
                c.0, rowsLow: c.1, rowsHigh: c.2,
                withMenus: c.3, duplicateMenuIDs: c.4,
                withImages: c.5, withExtensions: c.6,
                withDisabledRoot: c.7, withDecoratedAncestor: c.8,
                deepNesting: c.9
            )
            // 4x node increase must stay strictly sub-quadratic (linear ~4x, quadratic ~16x).
            XCTAssertLessThan(res.ratio, 8.5, "\(c.0): apply scaling \(res.ratio)x across \(res.lowNodes)->\(res.highNodes) nodes must stay linear")
        }
    }

    func testRegionPopoverChromeIndexTracksMutationsAndCleanup() throws {
        let session = makeSession()
        defer { session.destroy() }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "props": ["popover": "auto", "popoverParent": "2"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]))
        XCTAssertEqual(p.chrome.popovers(forParent: 2), [3])
        XCTAssertTrue(p.views[3]?.superview === p.views[2]?.container, "attachRegionPopovers mounts under popoverParent")

        // Moving popoverParent updates index cleanly.
        p.apply(wireBatch([
            ["op": "props", "id": 3, "set": ["popoverParent": "1"]],
        ]))
        XCTAssertTrue(p.chrome.popovers(forParent: 2).isEmpty)
        XCTAssertEqual(p.chrome.popovers(forParent: 1), [3])
        XCTAssertTrue(p.views[3]?.superview === p.views[1]?.container)

        // Destroying the popover clears the index.
        p.apply(wireBatch([
            ["op": "destroy", "id": 3],
        ]))
        XCTAssertTrue(p.chrome.popovers(forParent: 1).isEmpty)
        XCTAssertTrue(p.chrome.regionPopoverIDs.isEmpty)
    }

    func testBoxExtensionTrackingDecoratedCountAndDisabledSubtreeCorrectness() throws {
        let session = makeSession()
        defer { session.destroy() }
        let p = session.presenter

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view",
             "style": ["text_decoration_line": "underline"],
             "props": ["accessibilityDisabled": "true"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["boxExtension": "4 4 4 4"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Inside"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ]))
        XCTAssertEqual(p.decoratedNodeCount, 1)
        XCTAssertTrue(NodeView.hasAskedToExtend)
        XCTAssertTrue(try XCTUnwrap(p.views[3]).heldAccessibilityTraits.contains(.notEnabled))

        // Clearing accessibilityDisabled propagates to descendants; inert fast-path tracks prop mutations.
        p.apply(wireBatch([
            ["op": "props", "id": 1, "clear": ["accessibilityDisabled"], "set": ["inert": "true"]],
            ["op": "style", "id": 1, "style": [String: Any]()],
        ]))
        XCTAssertEqual(p.decoratedNodeCount, 0)
        XCTAssertFalse(try XCTUnwrap(p.views[3]).heldAccessibilityTraits.contains(.notEnabled))
        XCTAssertTrue(try XCTUnwrap(p.views[3]).authoredInert)

        p.apply(wireBatch([
            ["op": "props", "id": 1, "clear": ["inert"]],
            ["op": "destroy", "id": 3],
            ["op": "destroy", "id": 2],
            ["op": "children", "id": 1, "ids": []],
        ]))
        XCTAssertFalse(try XCTUnwrap(p.views[1]).authoredInert)
        XCTAssertFalse(NodeView.hasAskedToExtend, "destroying extended view clears askedToExtendIDs without weak-slot leaks")
    }
}
#endif
