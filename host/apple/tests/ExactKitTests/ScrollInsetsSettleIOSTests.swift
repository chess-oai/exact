#if os(iOS)
@testable import ExactKit
@testable import ExactCollections
@testable import ExactGroupedLists
import ExactCore
import UIKit
import XCTest

/// Per-axis preservation of a scroll UIKit runs while a side band leaves.
@MainActor
final class ScrollInsetsSettleIOSTests: XCTestCase {
    private var window: UIWindow?
    /// The presenter of a test that has one, which its nodes hold weakly.
    private var presenter: Presenter?

    override func tearDown() {
        window = nil
        presenter = nil
        super.tearDown()
    }

    /// A vertical scroller that clears a side band with its inset (a bordered one, which the kernel keeps out of
    /// cross-axis mode) follows the band as it leaves while UIKit animates the scroller's vertical scroll, as a fold hides
    /// a sidebar during a scroll: while the scroll runs and once it lands, its content moves left with the band, not
    /// staying 320 points into the window where the band was, and the scroll keeps its vertical course.
    func testAVerticalScrollUnderWayLeavesTheSideInsetToFollowTheBand() throws {
        guard #available(iOS 17.4, *) else { throw XCTSkip("an animated scroll reports itself from iOS 17.4") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a side band needs a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 600)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window
        root.view.layoutIfNeeded()
        let base = root.view.safeAreaInsets
        root.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: max(0, 320 - base.left), bottom: 0, right: 0)
        root.view.layoutIfNeeded()
        let side = root.view.safeAreaInsets.left
        func terms(_ left: CGFloat) -> [String: Any] {
            ["reach": [0, 0, 0, Double(left)], "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
             "keyboard": [0, 0, 0, 0], "bandReaches": [true, true, true, true],
             "container": [true, true, true, true], "crossAxisX": false]
        }
        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view",
             "style": ["overflow_y": "scroll", "overflow_x": "hidden", "border_width_left": 1.0, "border_style_left": "solid"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "card"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(side), "y": 0.0, "w": Double(928 - side), "h": 600.0],
            ["op": "frame", "id": 2, "x": 28.0, "y": 0.0, "w": 240.0, "h": 180.0],
            ["op": "content", "id": 1, "w": Double(928 - side), "h": 3000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": terms(side)],
        ]))
        root.view.layoutIfNeeded()
        let sv = try XCTUnwrap(p.views[1]?.scroll)
        let card = try XCTUnwrap(p.views[2])
        func winX(_ v: UIView) -> CGFloat { v.convert(v.bounds, to: window).minX }
        XCTAssertFalse(sv.crossAxisX)
        let start = winX(card)
        XCTAssertGreaterThanOrEqual(start, side + 28, "the card starts past the band")

        sv.setContentOffset(CGPoint(x: sv.contentOffset.x, y: 800), animated: true)
        XCTAssertTrue(sv.scrollsItself, "UIKit animates the scroll")
        // The band leaves, and the kernel lays the scroller out without it
        root.additionalSafeAreaInsets.left = 0
        root.view.layoutIfNeeded()
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(base.left), "y": 0.0, "w": Double(928 - base.left), "h": 600.0],
            ["op": "content", "id": 1, "w": Double(928 - base.left), "h": 3000.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": terms(base.left)],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertTrue(sv.scrollsItself, "the scroll still runs")
        XCTAssertEqual(winX(card), start - (side - base.left), accuracy: 0.5, "the card follows the band away while the scroll runs")
        waitFor("the scroll lands") { !sv.scrollsItself }
        XCTAssertEqual(winX(card), start - (side - base.left), accuracy: 0.5, "the card follows the band away")
        XCTAssertEqual(sv.contentOffset.y, 800, accuracy: 1, "the scroll lands where UIKit aimed it")
    }

}

#endif
