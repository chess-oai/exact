import XCTest
@testable import ExactKit
@testable import ExactSticky
#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

final class StickyConstraintTests: XCTestCase {
    func testOppositeInsetsKeepAnOversizedBoxAtTheStartUntilItsContainingBlockEnds() throws {
        // Chrome's positions from kernel/tests/it/fixtures/browser_sticky.tsv,
        // "both insets taller than port", also transposed onto the horizontal axis.
        let samples: [(CGFloat, CGFloat)] = [(0, 0), (20, 20), (50, 50), (100, 100), (400, 350)]
        let vertical = try XCTUnwrap(StickyConstraint([
            "scroller": 1, "natural": [0, 20, 50, 170], "limit": [0, 0, 200, 500],
            "port": [0, 0, 200, 100], "insets": [0, NSNull(), 0, NSNull()],
        ]))
        let horizontal = try XCTUnwrap(StickyConstraint([
            "scroller": 1, "natural": [20, 0, 170, 50], "limit": [0, 0, 500, 200],
            "port": [0, 0, 100, 200], "insets": [NSNull(), 0, NSNull(), 0],
        ]))
        for (scroll, position) in samples {
            XCTAssertEqual(vertical.offset(CGPoint(x: 0, y: scroll)), CGPoint(x: 0, y: position - 20), "scroll \(scroll)")
            XCTAssertEqual(horizontal.offset(CGPoint(x: scroll, y: 0)), CGPoint(x: position - 20, y: 0), "scroll \(scroll)")
        }
    }

    func testEndInsetIsReducedOnlyWhenTheStickyViewRectangleCannotFitTheBox() throws {
        let cases: [(CGFloat, [Any], CGFloat)] = [
            (150, [10, NSNull(), 20, NSNull()], 10),
            (150, [NSNull(), NSNull(), 0, NSNull()], 0),
            (150, [NSNull(), NSNull(), NSNull(), NSNull()], 20),
            (50, [0, NSNull(), 0, NSNull()], 20),
        ]
        for (height, insets, position) in cases {
            let constraint = try XCTUnwrap(StickyConstraint([
                "scroller": 1, "natural": [0, 20, 50, 20 + height], "limit": [0, 0, 200, 500],
                "port": [0, 0, 200, 100], "insets": insets,
            ]))
            XCTAssertEqual(20 + constraint.offset(.zero).y, position, "height \(height), insets \(insets)")
        }
    }
}

#if os(macOS)
final class StickyMacTests: XCTestCase {
    func testScrollingPlacesAnOversizedStickyBoxAtTheScrollportsTop() throws {
        let fixture = try SheetFixture(page: """
        component App
          view
            scroll width=200 height=100 testId="port"
              column height=500
                box height=20
                box position="sticky" top=0 bottom=0 height=150 width=50 testId="sticky"
                box height=330
        """)
        defer { fixture.close() }
        let port = try fixture.node("port"), sticky = try fixture.node("sticky")
        let scroll = try XCTUnwrap(port.scroll)
        let samples: [(CGFloat, CGFloat)] = [(0, 0), (20, 0), (50, 0), (100, 0), (400, -50)]
        for (offset, expected) in samples {
            scroll.contentView.scroll(to: CGPoint(x: 0, y: offset))
            fixture.settle()
            XCTAssertEqual(scroll.contentView.bounds.minY, offset, accuracy: 0.01)
            let drawn = scroll.convert(sticky.bounds, from: sticky)
            XCTAssertEqual(drawn.minY, expected, accuracy: 0.01, "scroll \(offset)")
        }
    }

    func testStickyUsesCssScrollTopUnderNonZeroContentInsets() throws {
        let fixture = try SheetFixture(page: """
        component App
          view
            scroll width=200 height=160 testId="port"
              column height=600
                box position="sticky" top=0 height=30 width=50 testId="sticky"
                box height=570
        """)
        defer { fixture.close() }
        let port = try fixture.node("port"), sticky = try fixture.node("sticky")
        let scroll = try XCTUnwrap(port.scroll)
        scroll.contentInsets = NSEdgeInsets(top: 52, left: 0, bottom: 0, right: 0)
        scroll.contentView.scroll(to: CGPoint(x: 0, y: -52))
        scroll.reflectScrolledClipView(scroll.contentView)
        fixture.settle()
        XCTAssertEqual(sticky.stickyOffset.y, 0, accuracy: 0.01, "CSS scrollTop 0 does not push sticky behind top inset")

        scroll.contentView.scroll(to: CGPoint(x: 0, y: 48))
        scroll.reflectScrolledClipView(scroll.contentView)
        fixture.settle()
        XCTAssertEqual(sticky.stickyOffset.y, 100, accuracy: 0.01, "sticky sticks below top inset at CSS scrollTop 100")
    }
}
#elseif os(iOS)
final class StickyCrossAxisIOSTests: XCTestCase {
    private var window: UIWindow?
    private var presenter: Presenter?

    override func tearDown() {
        presenter?.reset()
        presenter = nil
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    /// `position: sticky` `top` and `left` inside a block child of a cross-passing vertical scroller
    /// stays at its place against the cleared band across folded (`0`) and unfolded (`320`) bands.
    func testStickyTopAndLeftInsideBlockChildOfCrossAxisVerticalScroller() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "sticky cross-axis test requires a window") }
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 928, height: 844)
        let root = UIViewController()
        window.rootViewController = root
        window.makeKeyAndVisible()
        self.window = window

        let base = root.view.safeAreaInsets
        let targetTop: CGFloat = 96, targetBottom: CGFloat = 34, side: CGFloat = 320
        func setSideBand(_ width: CGFloat, sideLeft: CGFloat) -> (safeMinX: CGFloat, safeMaxX: CGFloat, safeTop: CGFloat, safeBottom: CGFloat, openW: CGFloat, openH: CGFloat) {
            window.frame = CGRect(x: 0, y: 0, width: width, height: 844)
            root.additionalSafeAreaInsets = UIEdgeInsets(
                top: max(0, targetTop - base.top),
                left: max(0, sideLeft - base.left),
                bottom: max(0, targetBottom - base.bottom),
                right: 0
            )
            root.view.layoutIfNeeded()
            let s = root.view.safeAreaInsets
            return (s.left, s.right, s.top, s.bottom, width - s.left - s.right, 844 - s.top - s.bottom)
        }
        func outerTerms(_ g: (safeMinX: CGFloat, safeMaxX: CGFloat, safeTop: CGFloat, safeBottom: CGFloat, openW: CGFloat, openH: CGFloat)) -> [String: Any] {
            [
                "reach": [Double(g.safeTop), Double(g.safeMaxX), Double(g.safeBottom), Double(g.safeMinX)],
                "reserved": [NSNull(), NSNull(), NSNull(), NSNull()],
                "keyboard": [0, 0, 0, 0],
                "bandReaches": [true, true, true, true],
                "container": [true, true, true, true],
                "crossAxisX": true,
            ]
        }

        let open = setSideBand(928, sideLeft: side)
        let p = Presenter()
        presenter = p
        p.viewport.frame = root.view.bounds
        root.view.addSubview(p.viewport)

        // Node 1: cross-passing vertical scroller. Node 2: block child in ScrollContent.
        // Node 3: `position: sticky; top: 0; left: 0` with scroller=2 (hits `v.superview?.scrollHolder`).
        // Node 4: `position: sticky; top: 0; left: 0` with scroller=1 (hits `v.scrollView`).
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll", "overflow_x": "hidden"]],
            ["op": "create", "id": 2, "kind": "view", "style": [:]],
            ["op": "create", "id": 3, "kind": "view", "style": ["position_type": "sticky"]],
            ["op": "create", "id": 4, "kind": "view", "style": ["position_type": "sticky"]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": Double(open.safeMinX), "y": Double(open.safeTop), "w": Double(open.openW), "h": Double(open.openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(open.openW), "h": 1400.0],
            ["op": "frame", "id": 3, "x": 20.0, "y": 40.0, "w": 100.0, "h": 50.0],
            ["op": "frame", "id": 4, "x": 140.0, "y": 40.0, "w": 100.0, "h": 50.0],
            ["op": "content", "id": 1, "w": Double(open.openW), "h": 1400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(open)],
            ["op": "sticky", "id": 3, "scroller": 2, "natural": [20, 40, 120, 90],
             "limit": [0, 0, Double(open.openW), 1400], "port": [0, 0, Double(open.openW), Double(open.openH)],
             "insets": [0, NSNull(), NSNull(), 0]],
            ["op": "sticky", "id": 4, "scroller": 1, "natural": [140, 40, 240, 90],
             "limit": [0, 0, Double(open.openW), 1400], "port": [0, 0, Double(open.openW), Double(open.openH)],
             "insets": [0, NSNull(), NSNull(), 0]],
        ]))
        root.view.layoutIfNeeded()

        let scroll = try XCTUnwrap(p.views[1]?.scroll)
        let blockSticky = try XCTUnwrap(p.views[3])
        let directSticky = try XCTUnwrap(p.views[4])
        let winRect: (UIView) -> CGRect = { $0.convert($0.bounds, to: window) }

        XCTAssertTrue(scroll.crossAxisX)
        // Unfolded at rest (scrollTop = 0): neither sticky moves past its place against the cleared band.
        XCTAssertEqual(winRect(blockSticky).minX, open.safeMinX + 20, accuracy: 0.5, "unfolded block-child sticky left at rest")
        XCTAssertEqual(winRect(blockSticky).minY, open.safeTop + 40, accuracy: 0.5, "unfolded block-child sticky top at rest")
        XCTAssertEqual(winRect(directSticky).minX, open.safeMinX + 140, accuracy: 0.5, "unfolded scroller sticky left at rest")
        XCTAssertEqual(winRect(directSticky).minY, open.safeTop + 40, accuracy: 0.5, "unfolded scroller sticky top at rest")

        // Unfolded scrolled down (scrollTop = 120): both stick to `safeTop` while keeping their horizontal place.
        scroll.contentOffset = CGPoint(x: 0, y: 120 - scroll.adjustedContentInset.top)
        p.stickies.scrolled(2)
        p.stickies.scrolled(1)
        XCTAssertEqual(winRect(blockSticky).minX, open.safeMinX + 20, accuracy: 0.5, "unfolded block-child sticky left when scrolled")
        XCTAssertEqual(winRect(blockSticky).minY, open.safeTop, accuracy: 0.5, "unfolded block-child sticky top pinned when scrolled")
        XCTAssertEqual(winRect(directSticky).minX, open.safeMinX + 140, accuracy: 0.5, "unfolded scroller sticky left when scrolled")
        XCTAssertEqual(winRect(directSticky).minY, open.safeTop, accuracy: 0.5, "unfolded scroller sticky top pinned when scrolled")

        // Fold to `left: 0` and verify both rest and scrolled positions.
        let folded = setSideBand(390, sideLeft: 0)
        p.viewport.frame = root.view.bounds
        p.apply(wireBatch([
            ["op": "frame", "id": 1, "x": Double(folded.safeMinX), "y": Double(folded.safeTop), "w": Double(folded.openW), "h": Double(folded.openH)],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": Double(folded.openW), "h": 1400.0],
            ["op": "content", "id": 1, "w": Double(folded.openW), "h": 1400.0],
            ["op": "scrollTerms", "id": 1, "scrollTerms": outerTerms(folded)],
            ["op": "sticky", "id": 3, "scroller": 2, "natural": [20, 40, 120, 90],
             "limit": [0, 0, Double(folded.openW), 1400], "port": [0, 0, Double(folded.openW), Double(folded.openH)],
             "insets": [0, NSNull(), NSNull(), 0]],
            ["op": "sticky", "id": 4, "scroller": 1, "natural": [140, 40, 240, 90],
             "limit": [0, 0, Double(folded.openW), 1400], "port": [0, 0, Double(folded.openW), Double(folded.openH)],
             "insets": [0, NSNull(), NSNull(), 0]],
        ]))
        root.view.layoutIfNeeded()
        XCTAssertEqual(winRect(blockSticky).minX, folded.safeMinX + 20, accuracy: 0.5, "folded block-child sticky left when scrolled")
        XCTAssertEqual(winRect(blockSticky).minY, folded.safeTop, accuracy: 0.5, "folded block-child sticky top pinned when scrolled")
        XCTAssertEqual(winRect(directSticky).minX, folded.safeMinX + 140, accuracy: 0.5, "folded scroller sticky left when scrolled")
        XCTAssertEqual(winRect(directSticky).minY, folded.safeTop, accuracy: 0.5, "folded scroller sticky top pinned when scrolled")

        scroll.contentOffset = CGPoint(x: 0, y: -scroll.adjustedContentInset.top)
        p.stickies.scrolled(2)
        p.stickies.scrolled(1)
        XCTAssertEqual(winRect(blockSticky).minX, folded.safeMinX + 20, accuracy: 0.5, "folded block-child sticky left at rest")
        XCTAssertEqual(winRect(blockSticky).minY, folded.safeTop + 40, accuracy: 0.5, "folded block-child sticky top at rest")
    }
}
#endif
