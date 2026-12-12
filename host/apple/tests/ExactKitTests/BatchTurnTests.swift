#if os(iOS) || os(macOS)
#if os(iOS)
import UIKit
#else
import AppKit
#endif
import XCTest
@testable import ExactKit

/// Every batch applies in the turn it arrives, as UIKit and AppKit apply a
/// change to their own views: a batch of 400 rows is in the window when
/// `apply` returns (LLP 1072 T13).
final class BatchTurnTests: XCTestCase {
    private var session: ExactSession?
    #if os(iOS)
    private var window: UIWindow?
    override func tearDown() { session?.destroy(); session = nil; window?.isHidden = true; window = nil; super.tearDown() }
    #else
    private var window: NSWindow?
    override func tearDown() { session?.destroy(); session = nil; window?.close(); window = nil; super.tearDown() }
    #endif

    func testALargeBatchIsWholeInTheWindowWhenApplyReturns() throws {
        let session = ExactApp.shared.makeSession(label: "batch-turn")
        self.session = session
        let bounds = CGRect(x: 0, y: 0, width: 390, height: 844)
        session.presenter.viewport.frame = bounds
        #if os(iOS)
        let window = UIWindow(frame: bounds)
        window.addSubview(session.presenter.viewport)
        window.makeKeyAndVisible()
        #else
        _ = NSApplication.shared
        let window = NSWindow(contentRect: bounds, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = session.presenter.viewport
        #endif
        self.window = window
        session.activatedGeneration = session.generation
        session.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
        ]))
        // `testId` keeps each row a view of its own, not a flat leaf
        let rows = (2...UInt32(401)).map { $0 }
        session.apply(wireBatch(rows.map { ["op": "create", "id": $0, "kind": "view", "props": ["testId": "row-\($0)"]] } + [["op": "children", "id": 1, "ids": rows]]))
        XCTAssertTrue(session.pending.isEmpty)
        for id in rows { XCTAssertNotNil(session.presenter.views[id]?.window, "#\(id)") }
    }
}
#endif
