#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactImages

/// Regression coverage for `#3288`: moving a large `NodeView` subtree out of
/// and into a `UIWindow` (as UIKit's navigation push/pop transitions do) must
/// not trigger O(N^2) subtree raster walks, per-node `leftScreen` storms,
/// non-glass `joining` inserts, or redundant tint/text invalidations, while
/// preserving every single-node window-move semantic.
@MainActor
final class WindowMoveCascadeIOSTests: XCTestCase {
    private var windows: [UIWindow] = []

    override func tearDown() {
        for w in windows { w.endEditing(true); w.isHidden = true }
        windows.removeAll()
        super.tearDown()
    }

    private func makeWindow(style: UIUserInterfaceStyle = .light) -> UIWindow {
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        win.overrideUserInterfaceStyle = style
        win.makeKeyAndVisible()
        windows.append(win)
        return win
    }

    private func spin(_ seconds: Double = 0.05) {
        RunLoop.main.run(until: Date().addingTimeInterval(seconds))
    }

    /// Tiny valid 1x1 red PNG as a data URL (avoids network traffic in tests).
    private static let pngDataURL: String = {
        let renderer = UIGraphicsImageRenderer(size: CGSize(width: 2, height: 2))
        let img = renderer.image { ctx in
            UIColor.red.setFill()
            ctx.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
        }
        return "data:image/png;base64," + (img.pngData() ?? Data()).base64EncodedString()
    }()

    private final class CountingLoader: ImageLoader {
        var affectedCalls = 0
        var destinationsCalls = 0
        var leftScreenCalls = 0
        var viewMovedCalls = 0
        var hasRefusedPictures: Bool { false }
        var loadingOnScreen: Int { 0 }
        var diagnostics: [String: Any] { [:] }
        var encodedHTTPCache: Any { [:] }
        func load(_ view: NodeView, source: String, resolver: AssetResolver) -> Bool {
            MainActor.assumeIsolated { view.hasRasterInterest = true }
            return true
        }
        func cancel(_ view: UInt32) {}
        func resized(_ view: NodeView) {}
        func destinationsChanged(under root: NodeView?) { destinationsCalls += 1 }
        func rangeChanged(_ view: NodeView) {}
        func displayChanged() {}
        func fit(size: CGSize, scale: CGFloat) {}
        func setPaused(_ paused: Bool) {}
        func invalidate(_ source: String) {}
        func reset() {}
        func bootPass() {}
        func readmitPictures() {}
        func visibilityChanged() {}
        func leftScreen() { leftScreenCalls += 1 }
        func shutdown() {}
        func sampleBlank() {}
        func trimCold(keeping bytes: UInt64?) {}
        func loading(inside root: NodeView) -> Bool { false }
        func pictureChanged(_ source: String) {}
        func revokePicture(_ source: String) {}
        func affected(under root: NodeView) { affectedCalls += 1 }
        func viewMovedToWindow(_ view: NodeView) { viewMovedCalls += 1 }
    }

    private final class CountingVideo: VisibilityRefreshing {
        weak var owner: NodeView?
        var refreshes = 0
        init(owner: NodeView) { self.owner = owner }
        func refreshVisibility() { refreshes += 1 }
    }

    private func buildHeavyTree(presenter: Presenter, rows: Int) -> (root: NodeView, images: [NodeView], tintedTexts: [NodeView], allTexts: [NodeView], totalNodes: Int) {
        let tint: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
        let ink: [String: Any] = ["c": [20, 20, 20, 255]]
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": Double(rows * 72)],
        ]
        var nextId = 2
        var rowIds: [Int] = []
        var imageIds: [UInt32] = []
        var tintedTextIds: [UInt32] = []
        var allTextIds: [UInt32] = []
        for r in 0..<rows {
            let rowId = nextId; nextId += 1
            rowIds.append(rowId)
            let y = Double(r * 72)
            ops.append(["op": "create", "id": rowId, "kind": "view", "props": [:], "handlers": ["press"], "style": ["padding": 8]])
            ops.append(["op": "frame", "id": rowId, "x": 0.0, "y": y, "w": 390.0, "h": 72.0])

            let cardId = nextId; nextId += 1
            ops.append(["op": "create", "id": cardId, "kind": "view", "props": [:], "handlers": [], "style": ["border_radius": 8]])
            ops.append(["op": "frame", "id": cardId, "x": 0.0, "y": 0.0, "w": 374.0, "h": 64.0])

            let imgId = nextId; nextId += 1
            imageIds.append(UInt32(imgId))
            ops.append(["op": "create", "id": imgId, "kind": "image", "props": [:], "handlers": [], "style": ["width": 48, "height": 48]])
            ops.append(["op": "frame", "id": imgId, "x": 8.0, "y": 8.0, "w": 48.0, "h": 48.0])

            let bodyId = nextId; nextId += 1
            ops.append(["op": "create", "id": bodyId, "kind": "view", "props": [:], "handlers": [], "style": [:]])
            ops.append(["op": "frame", "id": bodyId, "x": 64.0, "y": 8.0, "w": 300.0, "h": 48.0])

            var bodyChildren: [Int] = []
            for j in 0..<4 {
                let tid = nextId; nextId += 1
                bodyChildren.append(tid)
                allTextIds.append(UInt32(tid))
                let isTinted = (j == 3)
                if isTinted { tintedTextIds.append(UInt32(tid)) }
                ops.append(["op": "create", "id": tid, "kind": "text", "props": ["text": "Row \(r) col \(j)"],
                            "handlers": [], "style": ["text_color": isTinted ? tint : ink, "font_size": 15]])
                ops.append(["op": "frame", "id": tid, "x": Double(j * 70), "y": 0.0, "w": 68.0, "h": 20.0])
            }
            let metaId = nextId; nextId += 1
            bodyChildren.append(metaId)
            ops.append(["op": "create", "id": metaId, "kind": "view", "props": [:], "handlers": [], "style": [:]])
            ops.append(["op": "frame", "id": metaId, "x": 0.0, "y": 24.0, "w": 300.0, "h": 20.0])
            var metaChildren: [Int] = []
            for m in 0..<6 {
                let mid = nextId; nextId += 1
                metaChildren.append(mid)
                let mProps: [String: Any] = m % 2 == 0 ? [:] : ["text": "m\(m)"]
                let mStyle: [String: Any] = m % 2 == 0 ? ["border_radius": 4] : ["text_color": ink, "font_size": 12]
                if m % 2 != 0 { allTextIds.append(UInt32(mid)) }
                ops.append(["op": "create", "id": mid, "kind": m % 2 == 0 ? "view" : "text",
                            "props": mProps, "handlers": [], "style": mStyle])
                ops.append(["op": "frame", "id": mid, "x": Double(m * 45), "y": 0.0, "w": 40.0, "h": 18.0])
            }
            ops.append(["op": "children", "id": metaId, "ids": metaChildren])
            ops.append(["op": "children", "id": bodyId, "ids": bodyChildren])
            ops.append(["op": "children", "id": cardId, "ids": [imgId, bodyId]])
            ops.append(["op": "children", "id": rowId, "ids": [cardId]])
        }
        ops.append(["op": "children", "id": 1, "ids": rowIds])
        ops.append(["op": "roots", "ids": [1]])
        presenter.apply(wireBatch(ops))
        let root = presenter.views[1]!
        return (
            root,
            imageIds.compactMap { presenter.views[$0] },
            tintedTextIds.compactMap { presenter.views[$0] },
            allTextIds.compactMap { presenter.views[$0] },
            nextId - 1
        )
    }

    func test64KeptRowsNavigationPushEliminatesWindowMoveCascade() throws {
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "n3288-push-\(UUID().uuidString)")
        defer { session.destroy() }
        let p = session.presenter

        let win = makeWindow()
        let rootVC = UIViewController()
        let nav = UINavigationController(rootViewController: rootVC)
        win.rootViewController = nav
        rootVC.view.frame = win.bounds

        let (treeRoot, images, tintedTexts, _, totalNodes) = buildHeavyTree(presenter: p, rows: 64)
        rootVC.view.addSubview(treeRoot)
        win.layoutIfNeeded()

        // Also register an unrelated glass group so `glassGroups.groups.count > 0` is exercised.
        let dummyGroup = NodeView(id: 99_999, kind: "view", presenter: p)
        p.glassGroups.groups.add(dummyGroup)

        for t in tintedTexts { _ = t.paragraphSpec() }
        let realLoader = try XCTUnwrap(session.rasters as? RasterLoader)
        for img in images {
            img.loadGeneration = 1
            _ = realLoader.load(img, source: Self.pngDataURL, resolver: session.app.resolver)
        }
        realLoader.reveal.clearBatchAffected()

        p.inputStarted = CACurrentMediaTime()
        let t0 = CACurrentMediaTime()
        let detailVC = UIViewController()
        nav.pushViewController(detailVC, animated: true)
        nav.view.layoutIfNeeded()
        let pushMs = (CACurrentMediaTime() - t0) * 1000
        let subtreesAfterPush = realLoader.reveal.affectedSubtrees.count
        let viewsAfterPush = realLoader.reveal.affectedViews.count
        let joiningAfterPush = p.glassGroups.joining.count
        let invalidatedTinted = tintedTexts.filter { $0.cachedTextSpecKey == nil }.count

        let tReveal0 = CACurrentMediaTime()
        realLoader.finishBatchReveal()
        let revealMs = (CACurrentMediaTime() - tReveal0) * 1000

        XCTAssertEqual(subtreesAfterPush, 0, "window move must not add every NodeView to affectedSubtrees")
        XCTAssertEqual(viewsAfterPush, images.count, "only image views with interests enter affectedViews")
        XCTAssertEqual(joiningAfterPush, 0, "non-glass views must not enter glassGroups.joining")
        XCTAssertEqual(invalidatedTinted, 0, "unchanged tint across reparenting must keep cached text specs")

        var totalCycleMs = 0.0
        var totalRevealCycleMs = 0.0
        for _ in 0..<5 {
            realLoader.reveal.clearBatchAffected()
            let c0 = CACurrentMediaTime()
            treeRoot.removeFromSuperview()
            rootVC.view.addSubview(treeRoot)
            totalCycleMs += (CACurrentMediaTime() - c0) * 1000
            let r0 = CACurrentMediaTime()
            realLoader.finishBatchReveal()
            totalRevealCycleMs += (CACurrentMediaTime() - r0) * 1000
        }

        let prevMake = ImageLink.makeLoader
        let spy = CountingLoader()
        ImageLink.makeLoader = { spy }
        let spySession = ExactApp.shared.makeSession(label: "n3288-spy-\(UUID().uuidString)")
        ImageLink.makeLoader = prevMake
        defer { spySession.destroy() }
        let (spyRoot, spyImages, _, _, _) = buildHeavyTree(presenter: spySession.presenter, rows: 64)
        rootVC.view.addSubview(spyRoot)
        spy.affectedCalls = 0; spy.destinationsCalls = 0; spy.leftScreenCalls = 0; spy.viewMovedCalls = 0

        spyRoot.removeFromSuperview()
        rootVC.view.addSubview(spyRoot)
        spyRoot.removeFromSuperview()

        XCTAssertEqual(spy.affectedCalls, 0, "didMoveToWindow must not invoke subtree affected(under:)")
        XCTAssertLessThanOrEqual(spy.destinationsCalls, 3, "destinationsChanged only fires on reparented root didMoveToSuperview")
        XCTAssertEqual(spy.leftScreenCalls, 1, "leftScreen coalesces once per turn across all leaving nodes")
        XCTAssertEqual(spy.viewMovedCalls, spyImages.count, "only image views notify viewMovedToWindow")

        print(String(format: "N3288_METRIC nodes=%d images=%d push_ms=%.3f reveal_ms=%.3f avg_reparent_ms=%.3f avg_reveal_ms=%.3f subtrees=%d views=%d joining=%d invalidated_tinted=%d spy_affected=%d spy_dest=%d spy_left=%d spy_view_moved=%d",
                     totalNodes, images.count, pushMs, revealMs, totalCycleMs / 5.0, totalRevealCycleMs / 5.0,
                     subtreesAfterPush, viewsAfterPush, joiningAfterPush, invalidatedTinted,
                     spy.affectedCalls, spy.destinationsCalls, spy.leftScreenCalls, spy.viewMovedCalls))
    }

    func testSingleNodeWindowMovePreservesRasterLoadAndVideoVisibility() throws {
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "n3288-single-\(UUID().uuidString)")
        defer { session.destroy() }
        let p = session.presenter
        let win = makeWindow()

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "create", "id": 2, "kind": "image", "props": ["imageSource": Self.pngDataURL], "handlers": [], "style": ["width": 40, "height": 40]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 100.0, "h": 100.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
        ]))
        let root = try XCTUnwrap(p.views[1])
        let img = try XCTUnwrap(p.views[2])
        XCTAssertTrue(img.hasRasterInterest)

        // Park the off-window image so its raster is cleared until it enters a window.
        let realLoader = try XCTUnwrap(session.rasters as? RasterLoader)
        let initDeadline = Date().addingTimeInterval(3)
        while img.raster == nil, Date() < initDeadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertNotNil(img.raster)
        var item = try XCTUnwrap(realLoader.interests[img.id])
        realLoader.park(img.id, &item, img)
        realLoader.interests[img.id] = item
        XCTAssertNil(img.raster, "parked off-window image has no raster before entering a window")

        let videoHost = VideoVisibilityHost()
        p.videoVisibility = videoHost
        let video = CountingVideo(owner: root)
        videoHost.track(video)
        spin(0.05)
        let beforeRefreshes = video.refreshes

        // Mounting into window triggers viewMovedToWindow wake (unparking raster)
        // and a single coalesced video visibility refresh.
        win.addSubview(root)
        let deadline = Date().addingTimeInterval(3)
        while (img.raster == nil || video.refreshes == beforeRefreshes), Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertNotNil(img.raster, "parked image entering window must unpark and restore its raster")
        XCTAssertEqual(video.refreshes, beforeRefreshes + 1, "video visibility refreshes once for the window-move turn")

        // Leaving window refreshes video visibility again on the next turn.
        root.removeFromSuperview()
        let leaveDeadline = Date().addingTimeInterval(1)
        while video.refreshes == beforeRefreshes + 1, Date() < leaveDeadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertEqual(video.refreshes, beforeRefreshes + 2)
    }

    func testWindowMovePreservesPendingFocusAutofocusPressCancelAndElementScrolls() throws {
        let p = Presenter()
        let win = makeWindow()

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "input", "props": ["id": "entry", "value": "hi"], "handlers": ["focus"], "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "target"], "handlers": ["pointerdown"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 600.0, "w": 200.0, "h": 40.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 800.0],
        ]))
        let scroller = try XCTUnwrap(p.views[1])
        let input = try XCTUnwrap(p.views[2])
        let target = try XCTUnwrap(p.views[3])
        XCTAssertTrue(target.hasPointerRecognizer)

        // Hold both a pending focus and a scrollIntoView while off-window.
        p.focusNode(input)
        XCTAssertTrue(p.pendingFocusNode === input)
        p.elementScrolls.hold(target, "target", ["target", "start", "nearest", "instant"])
        XCTAssertTrue(p.hasHeldElementScrolls)

        // Mounting into window synchronously flushes pending focus and held element scroll.
        win.addSubview(scroller)
        XCTAssertNil(p.pendingFocusNode, "pending focus must flush synchronously when target enters window")
        XCTAssertTrue(input.field?.isFirstResponder == true)
        XCTAssertFalse(p.hasHeldElementScrolls, "held element scroll must flush synchronously when target enters window")
        XCTAssertGreaterThan(scroller.scrollView?.contentOffset.y ?? 0, 0)

        // Leaving window re-arms autofocus and cancels press contact + bumps pressEpoch.
        p.autofocusedThisTurn = input
        p.autofocusProcessed.insert(ObjectIdentifier(input))
        let epochBefore = target.pressEpoch
        let contact = PressContact(UITouch(), incarnation: target.incarnation)
        contact.bubbled = true
        target.pressContact = contact
        scroller.removeFromSuperview()
        XCTAssertNil(p.autofocusedThisTurn, "autofocus in same turn must re-arm when leaving window")
        XCTAssertFalse(p.autofocusProcessed.contains(ObjectIdentifier(input)))
        XCTAssertEqual(target.pressEpoch, epochBefore + 1)
        XCTAssertTrue(contact.cancelled)
    }

    func testWindowMovePreservesAppearanceRefreshTintChangesAndCoalescedTextRasterDrop() throws {
        let lightWin = makeWindow(style: .light)
        lightWin.tintColor = .systemRed
        let darkWin = makeWindow(style: .dark)
        darkWin.tintColor = .systemGreen

        let p = Presenter()
        let tint: [String: Any] = ["sys": "@tint", "c": [0, 122, 255, 255]]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:], "handlers": [], "style": [:]],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Hello"], "handlers": [], "style": ["text_color": tint, "font_size": 16]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 30.0],
        ]))
        let root = try XCTUnwrap(p.views[1])
        let label = try XCTUnwrap(p.views[2])

        lightWin.addSubview(root)
        _ = label.paragraphSpec()
        XCTAssertNotNil(label.cachedTextSpecKey)
        XCTAssertEqual(label.cachedTextSpecKey?.dark, false)

        // Reparenting within the same red light window keeps cached text spec intact.
        root.removeFromSuperview()
        lightWin.addSubview(root)
        XCTAssertNotNil(label.cachedTextSpecKey, "same tint and appearance must not wipe cached spec")

        // Dimming tint on the same subtree DOES invalidate and refresh.
        root.tintAdjustmentMode = .dimmed
        lightWin.layoutIfNeeded()
        XCTAssertNil(label.cachedTextSpecKey, "tint dimming must invalidate tinted text")
        _ = label.paragraphSpec()
        root.tintAdjustmentMode = .automatic
        lightWin.layoutIfNeeded()
        XCTAssertNil(label.cachedTextSpecKey, "ending tint dimming must invalidate tinted text")
        _ = label.paragraphSpec()

        // Changing window tint color DOES invalidate and refresh.
        lightWin.tintColor = .systemOrange
        lightWin.layoutIfNeeded()
        XCTAssertNil(label.cachedTextSpecKey, "window tint color change must invalidate tinted text")
        _ = label.paragraphSpec()

        // Moving into a dark/green window invalidates cached text spec for both appearance and tint.
        root.removeFromSuperview()
        darkWin.addSubview(root)
        darkWin.layoutIfNeeded()
        XCTAssertNil(label.cachedTextSpecKey, "dark/green window move must invalidate cached spec")
        _ = label.paragraphSpec()
        XCTAssertEqual(label.cachedTextSpecKey?.dark, true)

        // Coalesced off-window text raster drop: returning in same turn keeps raster;
        // staying off-window drops it on the next turn.
        let cg = try XCTUnwrap(UIGraphicsImageRenderer(size: CGSize(width: 4, height: 4)).image { _ in }.cgImage)
        label.textRaster = TextInk.pixels(cg)
        root.removeFromSuperview()
        XCTAssertEqual(p.offWindowTextRasters.count, 1)
        darkWin.addSubview(root)
        spin(0.05)
        XCTAssertNotNil(label.textRaster, "raster returning to window in same turn must survive")
        XCTAssertTrue(p.offWindowTextRasters.isEmpty)

        root.removeFromSuperview()
        XCTAssertEqual(p.offWindowTextRasters.count, 1)
        spin(0.05)
        XCTAssertNil(label.textRaster, "raster staying off-window must drop on next turn")
        XCTAssertTrue(p.offWindowTextRasters.isEmpty)
    }
}
#endif
