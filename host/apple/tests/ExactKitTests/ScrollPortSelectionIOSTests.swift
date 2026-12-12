#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactTextSelection

/// A selectable scroller's selection surface covers the content view where its scroll view sits at the padding box
/// (expo/exact#1947), so a touch at the content's end reaches it.
final class ScrollPortSelectionIOSTests: XCTestCase {
    private var session: ExactSession?
    private var window: UIWindow?
    override func tearDown() { session?.destroy(); session = nil; window?.isHidden = true; window = nil; super.tearDown() }

    func testABorderedScrollersSelectionSurfaceCoversItsContent() throws {
        let session = ExactApp.shared.makeSession(label: "scroll-port-selection")
        self.session = session
        let p = session.presenter
        let w = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        w.rootViewController = UIViewController(); w.makeKeyAndVisible(); window = w
        p.viewport.frame = w.bounds; w.rootViewController?.view.addSubview(p.viewport)
        func text(_ id: Int, _ value: String) -> [String: Any] {
            ["op": "create", "id": id, "kind": "text", "props": ["text": value], "style": ["font_size": 17.0, "line_height": "22px"]]
        }
        // The last paragraph ends where the content ends, at the bottom padding edge: 8 + 922 of 938
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["user_select": "text", "overflow_y": "auto", "border_width": 8.0]],
            text(2, "Top paragraph"), text(3, "Last paragraph"),
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 200],
            ["op": "frame", "id": 2, "x": 8, "y": 8, "w": 360, "h": 22], ["op": "frame", "id": 3, "x": 8, "y": 908, "w": 360, "h": 22],
            ["op": "content", "id": 1, "w": 400, "h": 938],
        ]))
        p.viewport.layoutIfNeeded()
        let scroller = try XCTUnwrap(p.views[1]), top = try XCTUnwrap(p.views[2]), last = try XCTUnwrap(p.views[3])
        XCTAssertEqual(scroller.scroll?.frame, CGRect(x: 8, y: 8, width: 384, height: 184))
        let input = p.selectionHost.install(top)
        let surface = try XCTUnwrap(input.document?.surface)
        XCTAssertTrue(surface.frame.contains(top.frame), "the surface holds the first paragraph: \(surface.frame)")
        XCTAssertTrue(surface.frame.contains(last.frame), "and the last, at the content's end: \(surface.frame) \(last.frame)")
    }
}
#endif
