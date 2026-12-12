#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

/// Scrolling a presented `dialog` (sheet or painted top-layer) pumps visible text
/// rasterization and forwards scroll lifecycle hooks to `ScrollPump` and `ElementScrolls`,
/// matching `RouteController` (`RouteControllerIOS.swift`).
final class DialogScrollIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?

    override func tearDown() {
        if let p = session?.presenter, let controller = window?.rootViewController {
            waitFor("dialog presentation settles") { !p.menus.inTransition }
            p.menus.reset()
            waitFor("dialog dismisses") { controller.presentedViewController == nil && !p.menus.inTransition }
        }
        session?.destroy()
        session = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    private var scene: UIWindowScene? {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first
    }

    private func drainText(_ p: Presenter) {
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        waitFor("text raster jobs settle") { p.textRasters.inFlight == 0 }
    }

    private func fixture(_ scene: UIWindowScene) -> (ExactSession, UIViewController) {
        let session = ExactApp.shared.makeSession(label: "dialog-scroll")
        self.session = session
        let p = session.presenter
        let controller = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 800)
        window.rootViewController = controller
        window.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        self.window = window

        let unit = max(800.0, Double(window.bounds.height))
        let dialogHeight = unit * 3.5
        let bottomY = unit * 3.0
        let painted: [String: Any] = [
            "background_color": [20, 23, 29, 255],
            "written": ["background_color"],
        ]
        // Two tall dialogs (sheet + painted top-layer), each with text at y=20 and past
        // the initial scrollport + one-viewport raster lead band.
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": ["id": "page"], "handlers": []],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": Double(window.bounds.width), "h": Double(window.bounds.height)],

            ["op": "create", "id": 10, "kind": "view", "handlers": [],
             "props": ["id": "tall-sheet", "semanticTag": "dialog"]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 360.0, "h": dialogHeight],
            ["op": "create", "id": 11, "kind": "text",
             "props": ["text": "Sheet header row"], "style": ["font_size": 16.0]],
            ["op": "frame", "id": 11, "x": 20.0, "y": 20.0, "w": 320.0, "h": 40.0],
            ["op": "create", "id": 12, "kind": "text",
             "props": ["text": "Sheet row well below initial viewport"], "style": ["font_size": 16.0]],
            ["op": "frame", "id": 12, "x": 20.0, "y": bottomY, "w": 320.0, "h": 40.0],
            ["op": "children", "id": 10, "ids": [11, 12]],

            ["op": "create", "id": 20, "kind": "view", "handlers": [], "style": painted,
             "props": ["id": "tall-top", "semanticTag": "dialog"]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 360.0, "h": dialogHeight],
            ["op": "create", "id": 21, "kind": "text",
             "props": ["text": "Top-layer header row"], "style": ["font_size": 16.0]],
            ["op": "frame", "id": 21, "x": 20.0, "y": 20.0, "w": 320.0, "h": 40.0],
            ["op": "create", "id": 22, "kind": "text",
             "props": ["text": "Top-layer row well below initial viewport"], "style": ["font_size": 16.0]],
            ["op": "frame", "id": 22, "x": 20.0, "y": bottomY, "w": 320.0, "h": 40.0],
            ["op": "children", "id": 20, "ids": [21, 22]],

            ["op": "children", "id": 1, "ids": [10, 20]],
            ["op": "roots", "ids": [1]],
        ]
        p.apply(wireBatch(ops))
        return (session, controller)
    }

    private func verifyScrollPaintsBelowViewportText(
        dialogId: String,
        headerTextId: UInt32,
        bottomTextId: UInt32,
        expectTopLayer: Bool,
        presenter p: Presenter,
        controller: UIViewController
    ) throws {
        p.dialogCommand("showModal", dialogId)
        waitFor("\(dialogId) finishes presenting") { !p.menus.inTransition }
        let presented = try XCTUnwrap(controller.presentedViewController as? DialogSheetController)
        XCTAssertEqual(presented.topLayer, expectTopLayer)
        presented.view.layoutIfNeeded()
        p.paintVisibleText()
        p.scrollPump.settle()
        drainText(p)

        let header = try XCTUnwrap(p.views[headerTextId])
        XCTAssertTrue(header.textRasterReady, "\(dialogId) header text rasterizes at the initial scroll position")
        XCTAssertNotNil(header.textRaster, "\(dialogId) header text has pixels before scrolling")

        let bottom = try XCTUnwrap(p.views[bottomTextId])
        XCTAssertTrue(bottom.canRasterText, "\(dialogId) bottom text should use text rasterization")
        XCTAssertFalse(p.textIsVisible(bottom), "\(dialogId) bottom text starts below the initial scrollport")
        XCTAssertFalse(bottom.textRasterReady, "\(dialogId) bottom text starts unrasterized past initial lead")
        XCTAssertNil(bottom.textRaster, "\(dialogId) bottom text has no raster before scrolling")
        XCTAssertTrue(p.owedText.contains(bottom.id), "\(dialogId) bottom text stays owed until scrolled in")

        // Scroll the dialog's host scroller so the bottom text enters the visible band.
        let inset = presented.scroller.adjustedContentInset
        let maxY = max(-inset.top, presented.scroller.contentSize.height + inset.bottom - presented.scroller.bounds.height)
        let targetY = min(maxY, max(-inset.top, bottom.frame.minY - presented.scroller.bounds.height / 2))
        presented.scroller.contentOffset = CGPoint(x: 0, y: targetY)
        presented.scroller.layoutIfNeeded()
        XCTAssertTrue(p.textIsVisible(bottom), "\(dialogId) bottom text is visible after scrolling")
        XCTAssertTrue(bottom.textRasterReady, "\(dialogId) scrolling dialog scroller paints scrolled-in text")
        XCTAssertNotNil(bottom.textRaster, "\(dialogId) scrolled-in text acquires raster layer")
        XCTAssertFalse(p.owedText.contains(bottom.id), "\(dialogId) scrolled-in text leaves owedText")

        // Drag, deceleration, and scroll-animation end hooks forward to ScrollPump and ElementScrolls.
        let delegate: UIScrollViewDelegate = presented
        p.scrollPump.refreshInterval = 1.0
        delegate.scrollViewWillBeginDragging?(presented.scroller)
        XCTAssertLessThan(p.scrollPump.refreshInterval, 0.1, "\(dialogId) drag start forwards to ScrollPump.dragBegan")

        p.scrollPump.usesAppClock = true
        defer { p.scrollPump.usesAppClock = false }
        p.scrollPump.requestText()
        XCTAssertTrue(p.scrollPump.asksForFrames)

        FrameClock.shared.drop(p.scrollPump)
        delegate.scrollViewDidEndDragging?(presented.scroller, willDecelerate: true)
        XCTAssertFalse(p.scrollPump.asksForFrames, "\(dialogId) drag end with deceleration waits for deceleration end")

        delegate.scrollViewDidEndDragging?(presented.scroller, willDecelerate: false)
        XCTAssertTrue(p.scrollPump.asksForFrames, "\(dialogId) drag end without deceleration forwards to ScrollPump.scrollEnded")

        FrameClock.shared.drop(p.scrollPump)
        delegate.scrollViewDidEndDecelerating?(presented.scroller)
        XCTAssertTrue(p.scrollPump.asksForFrames, "\(dialogId) deceleration end forwards to ScrollPump.scrollEnded")

        var revealArrived = false
        p.elementScrolls.revealBegan(presented.scroller, to: .zero, target: (1, 1), realigned: { nil }) {
            revealArrived = true
        }
        delegate.scrollViewDidEndScrollingAnimation?(presented.scroller)
        XCTAssertTrue(revealArrived, "\(dialogId) scroll animation end forwards to ElementScrolls.revealEnded")

        p.dialogCommand("close", dialogId)
        waitFor("\(dialogId) finishes dismissing") {
            controller.presentedViewController == nil && !p.menus.inTransition
        }
    }

    func testScrollingDialogSheetAndTopLayerPaintsBelowViewportText() throws {
        guard let scene else { throw missing("scene", "a presentation completes only in a scene's window") }
        let (session, controller) = fixture(scene)
        let p = session.presenter
        try verifyScrollPaintsBelowViewportText(
            dialogId: "tall-sheet",
            headerTextId: 11,
            bottomTextId: 12,
            expectTopLayer: false,
            presenter: p,
            controller: controller
        )
        try verifyScrollPaintsBelowViewportText(
            dialogId: "tall-top",
            headerTextId: 21,
            bottomTextId: 22,
            expectTopLayer: true,
            presenter: p,
            controller: controller
        )
    }
}
#endif
