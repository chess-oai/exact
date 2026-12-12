// Shared Apple rank checks; the iOS runner selects *IOSTests by name.
#if os(macOS)
import AppKit
#else
import UIKit
#endif
import XCTest
@testable import ExactKit
@testable import ExactEffects
@testable import ExactSvg

final class PaintOrderIOSTests: XCTestCase {
    #if os(macOS)
    private final class HitHolder: NSView {
        var traversals = 0
        override func hitTest(_ point: NSPoint) -> NSView? {
            traversals += 1
            return raisedHit(super.hitTest(point), point)
        }
    }

    func testNestedMacHoldersVisitEachHitBranchOnce() {
        _ = NSApplication.shared
        for depth in [8, 16] {
            let holders = (0..<depth).map { _ in HitHolder(frame: NSRect(x: 0, y: 0, width: 100, height: 100)) }
            for i in 1..<depth { holders[i - 1].addSubview(holders[i]) }
            XCTAssertTrue(holders[0].hitTest(NSPoint(x: 20, y: 20)) === holders.last)
            let traversals = holders.reduce(0) { $0 + $1.traversals }
            print("paint-order: depth \(depth), \(traversals) hit traversals")
            XCTAssertEqual(traversals, depth, "AppKit's successful branch is reused at every holder")
        }
    }
    #endif

    private func fixture(_ style: [String: Any] = [:]) -> Presenter {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        var ops: [[String: Any]] = (1...5).map { ["op": "create", "id": $0, "kind": "view", "props": ["testId": "n\($0)"]] }
        ops += [["op": "style", "id": 1, "style": style],
                ["op": "children", "id": 1, "ids": [2, 3, 4, 5]], ["op": "roots", "ids": [1]]]
        ops += (1...5).map { ["op": "frame", "id": $0, "x": 0, "y": 0, "w": 100, "h": 100] }
        p.apply(wireBatch(ops))
        return p
    }

    func testTenThousandEqualRankChildrenMountInOneBatch() throws {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        let parent = NodeView(id: 1, kind: "view", presenter: p)
        let children = (2...10_001).map { NodeView(id: UInt32($0), kind: "view", presenter: p) }
        let start = CFAbsoluteTimeGetCurrent()
        PaintOrder.begin()
        for child in children {
            parent.addSubview(child)
            child.setRank(1)
        }
        // Nothing scans the growing list during the transaction.
        XCTAssertTrue(children.allSatisfy { $0.paintZPosition == 0 })
        PaintOrder.end()
        let ms = (CFAbsoluteTimeGetCurrent() - start) * 1000
        print("paint-order: mounted 10000 rank-1 children in one batch: \(ms) ms")
        XCTAssertTrue(children.allSatisfy { $0.paintZPosition == 0.001 })
        XCTAssertTrue(NodeView.hitOrder(parent.subviews).first === children.last)
    }

    func testDenseRanksAreLosslessAndRebaseAfterRemoval() throws {
        let p = fixture()
        p.apply(wireBatch([["op": "rank", "id": 2, "rank": -4_294_967_290],
                          ["op": "rank", "id": 3, "rank": 1],
                          ["op": "rank", "id": 4, "rank": 4_294_967_288],
                          ["op": "rank", "id": 5, "rank": 4_294_967_290]]))
        XCTAssertEqual((2...5).map { p.views[UInt32($0)]!.paintZPosition }, [-0.001, 0.001, 0.002, 0.003])
        XCTAssertEqual(p.views[5]?.rank, 4_294_967_290)
        p.apply(wireBatch([["op": "destroy", "id": 4]]))
        XCTAssertEqual(p.views[5]?.paintZPosition, 0.002)
        p.apply(wireBatch([["op": "rank", "id": 3, "rank": 0]]))
        XCTAssertEqual(p.views[5]?.paintZPosition, 0.001)
        XCTAssertEqual(p.views[3]?.paintZPosition, 0)
    }

    func testNativeInspectionPreservesDenseRanksBesideAnUnrankedPlatformView() throws {
        let p = fixture()
        p.apply(wireBatch([["op": "rank", "id": 2, "rank": -4_294_967_290],
                          ["op": "rank", "id": 3, "rank": 1],
                          ["op": "rank", "id": 4, "rank": 4_294_967_288],
                          ["op": "rank", "id": 5, "rank": 4_294_967_290]]))
        let parent = try XCTUnwrap(p.views[1])
        let platform = PaintView(frame: CGRect(x: 1.234, y: 0, width: 100, height: 100))
        #if os(macOS)
        platform.wantsLayer = true
        #endif
        parent.container.addSubview(platform)
        #if os(macOS)
        let dump = p.inspectionDump(parent, kind: "view", depth: 3, limit: 200) { $0.frame }
        #else
        let dump = p.inspectionDump(parent, kind: "view", depth: 3, limit: 200, flatOnly: nil) { view, region in
            region ?? view.frame
        }
        #endif
        let data = try JSONSerialization.data(withJSONObject: dump)
        let reply = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let entries = try XCTUnwrap(reply["entries"] as? [[String: Any]])
        func z(_ entry: [String: Any]) throws -> Double {
            let layer = try XCTUnwrap(entry["layer"] as? [String: Any])
            return try XCTUnwrap(layer["zPosition"] as? Double)
        }
        let unranked = try XCTUnwrap(entries.first { $0["role"] as? String == "unaccounted" })
        let origin = try z(unranked)
        XCTAssertEqual(origin, 0)
        XCTAssertEqual((unranked["frame"] as? [String: Double])?["x"], 1.23)
        for (id, expected) in [(1, 0.0), (2, -0.001), (3, 0.001), (4, 0.002), (5, 0.003)] {
            let entry = try XCTUnwrap(entries.first { $0["node"] as? Int == id })
            let position = try z(entry)
            XCTAssertEqual(position, expected, "node #\(id)")
            if expected > 0 { XCTAssertGreaterThan(position, origin) }
            if expected < 0 { XCTAssertLessThan(position, origin) }
        }
    }

    #if os(iOS)
    /// A native navigation container takes rank ½, the positioned route
    /// holders' rank: over its in-flow siblings, among positioned ones where
    /// its subview place (the routes' place in the tree) puts it, and under
    /// a positive `z-index` overlay. A top-layer view (a popover, a
    /// snapshot) stays over every ranked sibling. Chat2 diary: a root sheet
    /// after the routes, positioned with no `z-index`, lost its taps to the
    /// route's collection view.
    func testANavigationContainerPaintsAtTheRoutesPlace() throws {
        let p = fixture()
        let parent = try XCTUnwrap(p.views[1])
        // Twice the rank: 3 is positioned (½), 5 is `z-index: 30`.
        p.apply(wireBatch([["op": "rank", "id": 3, "rank": 1], ["op": "rank", "id": 5, "rank": 60]]))
        let container = UIView(), top = UIView()
        parent.container.addSubview(container)
        container.setPaintForeground(aboveAuthored: false)
        parent.container.sendSubviewToBack(container)
        p.views[2]?.setRank(1); p.views[2]?.setRank(0)
        XCTAssertEqual(container.layer.zPosition, p.views[3]!.paintZPosition, accuracy: 1e-9)
        XCTAssertGreaterThan(container.layer.zPosition, p.views[4]!.paintZPosition, "over an in-flow sibling after it")
        let order = { NodeView.hitOrder(parent.container.subviews) }
        XCTAssertTrue(order()[1] === p.views[3], "under a positioned sibling after it: the root sheet")
        XCTAssertTrue(order()[2] === container)
        parent.container.insertSubview(container, aboveSubview: p.views[3]!)
        XCTAssertTrue(order()[1] === container, "over a positioned sibling before it")
        XCTAssertGreaterThan(p.views[5]!.paintZPosition, container.layer.zPosition, "the overlay paints over the container")
        XCTAssertTrue(order().first === p.views[5], "and takes the touch first")
        parent.container.addSubview(top)
        top.setPaintForeground()
        XCTAssertGreaterThan(top.layer.zPosition, p.views[5]!.paintZPosition)
        container.setPaintForeground(false)
        XCTAssertEqual(container.layer.zPosition, 0)
    }

    func testAPanelAfterARaisedBarPaintsAndTakesTouchesOverIt() throws {
        let p = fixture()
        let mount = try XCTUnwrap(p.views[1]).container
        let before = try XCTUnwrap(p.views[2]), bar = try XCTUnwrap(p.views[3])
        let panel = try XCTUnwrap(p.views[4]), above = try XCTUnwrap(p.views[5])
        let navigation = UIView()
        mount.insertSubview(navigation, belowSubview: bar)
        navigation.setPaintForeground(aboveAuthored: false)
        before.setRank(1)
        bar.setRank(1)
        panel.setRank(1)
        above.setRank(2)
        let carrier = NodeView(id: 6, kind: "view", presenter: p)
        mount.insertSubview(carrier, aboveSubview: bar)
        carrier.setRank(1)
        carrier.navigationPaint = .represented
        bar.navigationPaint = .besideRoutes
        PaintOrder.changed(mount)

        func order() -> [UIView] {
            NodeView.hitOrder(mount.subviews).filter { $0 is NodeView || $0 === navigation }
        }
        XCTAssertEqual(order(), [above, panel, bar, carrier, navigation, before])
        XCTAssertEqual(panel.paintZPosition, bar.paintZPosition, "equal CSS ranks paint in tree order")
        bar.setRank(0)
        XCTAssertGreaterThan(panel.paintZPosition, bar.paintZPosition)
        XCTAssertGreaterThan(bar.paintZPosition, navigation.layer.zPosition)
        XCTAssertEqual(order(), [above, panel, bar, carrier, navigation, before])
        bar.navigationPaint = .sibling
        PaintOrder.changed(mount)
        XCTAssertEqual(order(), [above, panel, carrier, navigation, before, bar])
    }

    /// A long-pressed row's context menu: UIKit hides the row and adds its
    /// highlight to the route's mount (`LiftTarget.container`) after the route,
    /// at depth 0, under the positioned route's ½. It goes to the route's depth,
    /// where its later place paints it over the route and takes the touch first,
    /// and follows the route through a later ranking. A view UIKit puts behind
    /// the route stays there.
    func testUIKitViewsAddedToAMountPaintOverItsRankedRoute() throws {
        let p = fixture()
        p.apply(wireBatch([["op": "rank", "id": 3, "rank": 1]]))
        let route = try XCTUnwrap(p.views[3]), other = try XCTUnwrap(p.views[4])
        let mount = PresentationMount()
        mount.addSubview(route)
        XCTAssertGreaterThan(route.paintZPosition, 0, "the positioned route paints above the origin")
        let highlight = UIView(), behind = UIView()
        mount.addSubview(highlight)
        mount.insertSubview(behind, at: 0)
        XCTAssertEqual(highlight.layer.zPosition, route.paintZPosition, accuracy: 1e-9)
        XCTAssertTrue(NodeView.hitOrder(mount.subviews).first === highlight)
        XCTAssertEqual(behind.layer.zPosition, 0, "a view behind the route stays behind it")
        mount.insertSubview(other, belowSubview: highlight)
        p.apply(wireBatch([["op": "rank", "id": 4, "rank": 1], ["op": "rank", "id": 3, "rank": 2]]))
        XCTAssertGreaterThan(route.paintZPosition, other.paintZPosition)
        XCTAssertEqual(highlight.layer.zPosition, route.paintZPosition, accuracy: 1e-9, "it follows a later ranking")
        XCTAssertTrue(NodeView.hitOrder(mount.subviews).first === highlight)
    }
    #endif

    func testHitsUseRankAndLaterFirstAmongEqualsAcrossHolders() throws {
        let styles: [[String: Any]] = [[:], ["overflow_y": "scroll"], ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius_top_left": 8]]
        for style in styles {
            let p = fixture(style)
            let parent = try XCTUnwrap(p.views[1]), top = try XCTUnwrap(p.views[2])
            p.apply(wireBatch([["op": "rank", "id": 2, "rank": 1]]))
            let children = parent.container.subviews
            XCTAssertTrue(NodeView.hitOrder(children).first === top)
            #if os(macOS)
            XCTAssertTrue(parent.hitTest(NSPoint(x: 20, y: 20)) === top)
            #else
            XCTAssertTrue(parent.hitTest(CGPoint(x: 20, y: 20), with: nil) === top)
            #endif
            for id in 3...5 { p.views[UInt32(id)]?.setRank(1) }
            XCTAssertEqual(NodeView.hitOrder(parent.container.subviews).compactMap { ($0 as? NodeView)?.id }, [5, 4, 3, 2])
            XCTAssertEqual(parent.container.subviews.compactMap { ($0 as? NodeView)?.id }, [2, 3, 4, 5])
        }
    }

    func testFilterPicturesFollowRanksAndTransientsImmediately() throws {
        let sub: [Double] = [-10, -10, 20, 20]
        let program = sub + [1] + [0, -1, -3] + sub + [0, 2, 2]
        guard SvgFilterGPU.runs(program.map(Float.init)) else { throw missing("metal", "no GPU filter path") }
        let p = fixture()
        let node = try XCTUnwrap(p.views[2])
        node.applyStyle(["background_color": [255, 0, 0, 255], "filter": .object(["p": .array(program.map { .number($0) })])])
        let picture = try XCTUnwrap(node.boxFilter?.picture)
        node.setRank(1)
        XCTAssertEqual(picture.zPosition, node.paintZPosition)
        p.views[5]?.setRank(10)
        node.setLifted(true)
        XCTAssertGreaterThan(picture.zPosition, p.views[5]!.paintZPosition)
        node.setLifted(false)
        XCTAssertEqual(picture.zPosition, 0.001)
        node.setGhost(true)
        XCTAssertEqual(picture.zPosition, node.paintZPosition)
        XCTAssertLessThan(picture.zPosition, p.views[5]!.paintZPosition, "a ghost keeps its rank")
        node.setGhost(false)
        XCTAssertEqual(picture.zPosition, 0.001)
    }

    func testGhostsKeepRanksAndSlotsLiftWinsAndParentRestoresLatestRank() throws {
        let p = fixture()
        let parent = try XCTUnwrap(p.views[1]), ghost = try XCTUnwrap(p.views[2]), lift = try XCTUnwrap(p.views[3])
        let plain = try XCTUnwrap(p.views[4]), raised = try XCTUnwrap(p.views[5])
        raised.setRank(4)
        parent.setRank(-4)
        lift.setLifted(true)
        p.apply(wireBatch([["op": "exit", "id": 2], ["op": "children", "id": 1, "ids": [3, 4, 5]]]))
        XCTAssertTrue(parent.container.subviews.first === ghost)
        XCTAssertEqual(parent.paintRank, -4)
        XCTAssertGreaterThan(lift.paintZPosition, ghost.paintZPosition)
        XCTAssertEqual(ghost.paintRank, 1, "an in-flow ghost paints at level 0, as the web's absolute box does")
        XCTAssertGreaterThan(ghost.paintZPosition, plain.paintZPosition)
        XCTAssertLessThan(ghost.paintZPosition, raised.paintZPosition, "a sibling with a z-index paints over the ghost")
        ghost.setRank(1)
        plain.setRank(1)
        XCTAssertEqual(ghost.paintZPosition, plain.paintZPosition)
        let front = NodeView.hitOrder(parent.container.subviews)
        XCTAssertLessThan(try XCTUnwrap(front.firstIndex { $0 === plain }), try XCTUnwrap(front.firstIndex { $0 === ghost }), "a later equal paints over the ghost")
        ghost.setRank(6)
        XCTAssertGreaterThan(ghost.paintZPosition, raised.paintZPosition, "a ghost keeps its own z-index")
        raised.setRank(4_294_967_290)
        XCTAssertGreaterThan(lift.paintZPosition, raised.paintZPosition, "the lift paints over the highest authored z-index")
        ghost.setLifted(true)
        XCTAssertEqual(ghost.paintRank, lift.paintRank, "a lifted ghost is the lift")
        ghost.setLifted(false)
        parent.setRank(10)
        p.apply(wireBatch([["op": "exit", "id": 4], ["op": "destroy", "id": 2]]))
        XCTAssertEqual(parent.paintRank, 10, "ghost containment preserves the parent's nonzero rank")
        parent.setRank(0)
        XCTAssertEqual(parent.paintRank, 1, "only an in-flow parent needs promotion for containment")
        parent.setRank(10)
        p.apply(wireBatch([["op": "destroy", "id": 4]]))
        XCTAssertEqual(parent.paintRank, 10, "the latest kernel answer survives the override")
        lift.setLifted(false)
        XCTAssertEqual(lift.paintZPosition, 0)
    }

    #if os(iOS)
    /// A node with one ranked child, its only sublayer
    private func lone(rank: Int64) throws -> (Presenter, NodeView, NodeView) {
        let p = Presenter()
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view", "props": [:]], ["op": "create", "id": 2, "kind": "view", "props": [:]],
                           ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
                           ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 100, "h": 100], ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 100, "h": 100],
                           ["op": "rank", "id": 2, "rank": rank]]))
        let parent = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        XCTAssertTrue(parent.layer.sublayers?.count == 1 && parent.layer.sublayers?.first === child.layer)
        return (p, parent, child)
    }

    /// Core Animation's order, back to front: by `zPosition`, then place among the sublayers
    private func backToFront(_ layer: CALayer) -> [CALayer] {
        (layer.sublayers ?? []).enumerated().sorted { ($0.element.zPosition, $0.offset) < ($1.element.zPosition, $1.offset) }.map(\.element)
    }

    /// A ranked child that is its parent node's only sublayer stands at depth 0, where Core Animation does not
    /// prepare its subtree again each frame an ancestor moves, and has its rank's depth back once a second sublayer
    /// joins: a view as UIKit adds it; a layer as Core Animation lays the parent out, which it asks for whenever the
    /// sublayers change, or as a reader orders the sublayers before that. The new sublayer then paints where the
    /// child's rank puts it.
    func testANodesOnlySublayerStaysAtTheOriginUntilASiblingJoins() throws {
        let (_, parent, child) = try lone(rank: 1)
        XCTAssertEqual(child.paintZPosition, 0)
        XCTAssertEqual(child.paintRank, 1)
        let joins: [(String, (CALayer) -> Void)] = [
            ("appended", { parent.layer.addSublayer($0) }),
            ("inserted first", { parent.layer.insertSublayer($0, at: 0) }),
            ("inserted below", { parent.layer.insertSublayer($0, below: child.layer) }),
            ("inserted above", { parent.layer.insertSublayer($0, above: child.layer) }),
            ("set as the list", { parent.layer.sublayers = [child.layer, $0] }),
        ]
        for (way, join) in joins {
            for settle in ["layout", "a reader"] {
                child.setRank(0)
                child.setRank(1)
                XCTAssertEqual(child.paintZPosition, 0, way)
                parent.layer.layoutIfNeeded()
                join(CALayer())
                if settle == "layout" {
                    XCTAssertTrue(parent.layer.needsLayout(), "\(way): Core Animation lays the parent out before the next update")
                    parent.layer.layoutIfNeeded()
                } else {
                    _ = parent.layer.settledSublayers
                }
                XCTAssertEqual(child.paintZPosition, 0.001, "\(way), \(settle)")
                XCTAssertTrue(backToFront(parent.layer).last === child.layer, "\(way), \(settle): the ranked child paints over the new sublayer")
                for layer in parent.layer.sublayers ?? [] where layer !== child.layer { layer.removeFromSuperlayer() }
                parent.layer.layoutIfNeeded()
            }
        }
        child.setRank(0)
        child.setRank(1)
        let view = UIView(frame: .zero)
        parent.addSubview(view)
        XCTAssertEqual(child.paintZPosition, 0.001, "a view's depth is right as UIKit adds it")
        view.removeFromSuperview()
        // Below the origin the child keeps its depth, so a layer inserted under the children, as a box layer is,
        // paints over it with no ranking
        child.setRank(-2)
        XCTAssertEqual(child.paintZPosition, -0.001)
        let first = CALayer()
        parent.layer.insertSublayer(first, at: 0)
        XCTAssertTrue(backToFront(parent.layer).last === first)
        first.removeFromSuperlayer()
        // A plain container, as the document's holder is, leaves its only child at the origin too
        child.setRank(0)
        parent.setRank(1)
        let holder = PlainView(frame: parent.frame)
        holder.addSubview(parent)
        XCTAssertEqual(parent.paintZPosition, 0)
        holder.addSubview(UIView(frame: .zero))
        XCTAssertEqual(parent.paintZPosition, 0.001)
    }

    /// The box layer a node's display adds under its children arrives as Core Animation commits, past any batch.
    func testADisplayThatAddsABoxLayerGivesTheLoneChildItsDepthBack() throws {
        let (p, parent, child) = try lone(rank: 1)
        p.apply(wireBatch([["op": "style", "id": 1, "style": ["box_shadow": [["o": [0, 2], "b": 8, "c": [0, 0, 0, 255]]]]]]))
        XCTAssertEqual(parent.layer.sublayers?.count, 1, "the shadow's layer comes with the display")
        XCTAssertEqual(child.paintZPosition, 0)
        parent.layer.displayIfNeeded()
        XCTAssertGreaterThan(parent.layer.sublayers?.count ?? 0, 1)
        XCTAssertEqual(child.paintZPosition, 0.001)
        XCTAssertTrue(backToFront(parent.layer).last === child.layer)
    }

    /// A layout box after the child hits at depth 0 by its place, so the child alone keeps its rank's depth
    /// beside one and wins the touch, as its rank says.
    func testALoneChildBesideALayoutBoxKeepsItsDepth() throws {
        let (p, parent, child) = try lone(rank: 1)
        XCTAssertEqual(child.paintZPosition, 0)
        // The presenter's batch ranks the boxes' holder before it returns, inside another batch too
        do {
            PaintOrder.begin()
            defer { PaintOrder.end() }
            p.apply(wireBatch([["op": "layoutHits", "id": 1, "boxes": [[NSNull(), [0, 0, 100, 100], 9]]]]))
            XCTAssertEqual(child.paintZPosition, 0.001)
        }
        let boxes = try XCTUnwrap(parent.layoutHits)
        XCTAssertTrue(NodeView.hitChildren(in: parent, at: CGPoint(x: 50, y: 50), with: nil) === child)
        p.apply(wireBatch([["op": "layoutHits", "id": 1, "boxes": []]]))
        XCTAssertNil(parent.layoutHits)
        XCTAssertEqual(child.paintZPosition, 0)
        // Inside a batch that has not ended, a hit reads the child's depth back before it orders the boxes
        PaintOrder.begin()
        defer { PaintOrder.end() }
        parent.layoutHits = boxes
        XCTAssertEqual(child.paintZPosition, 0, "the batch's ranking waits for its end")
        XCTAssertTrue(NodeView.hitChildren(in: parent, at: CGPoint(x: 50, y: 50), with: nil) === child)
        XCTAssertEqual(child.paintZPosition, 0.001)
    }

    /// A layer that joins a container after its lone child, as a flat leaf after it does, paints under the child in
    /// the next frame the render server draws, and in a capture taken before Core Animation lays the container out:
    /// a node, and a plain container, the document's holder.
    func testALayerJoiningALoneChildPaintsUnderItInTheFrameAndTheCapture() throws {
        guard let scene = hostedWindowScene() else { throw missing("scene", "the frame is the render server's, which needs a scene's window") }
        let p = Presenter()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport); window.makeKeyAndVisible()
        defer { window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": [:]],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "rank", "id": 1, "rank": 1], ["op": "rank", "id": 2, "rank": 1],
        ] + (1...2).map { ["op": "frame", "id": $0, "x": 0, "y": 0, "w": 100, "h": 50] }))
        let root = try XCTUnwrap(p.views[1]), child = try XCTUnwrap(p.views[2])
        let document = try XCTUnwrap(root.superview as? PlainView)
        // The screen's colour space moves the channels a little: a pixel is the colour its strongest channel says
        func colour(_ pixel: [UInt8]) -> String {
            pixel[0] > 200 && pixel[2] < 60 ? "red" : pixel[2] > 200 && pixel[0] < 60 ? "blue" : "\(pixel)"
        }
        // A blue layer over the container's whole area, after the lone child, which the child's red covers at the top
        func join(_ container: UIView, after alone: NodeView, asLeaf: Bool = false) -> CALayer {
            alone.setRank(0)
            alone.setRank(1)
            XCTAssertEqual(alone.paintZPosition, 0)
            let layer = asLeaf ? FlatLeafLayer() : CALayer()
            layer.frame = CGRect(x: 0, y: 0, width: 100, height: 100)
            layer.backgroundColor = UIColor.blue.cgColor
            if asLeaf { layer.flatHit = FlatHit(owner: root, frames: [layer.frame]) }
            container.layer.addSublayer(layer)
            XCTAssertEqual(alone.paintZPosition, 0, "nothing has laid the container out yet")
            return layer
        }
        // The colours at the middle of the child and below it in the next frame the render server draws: drawing waits
        // for the screen's update
        func shown() throws -> (child: String, below: String) {
            let format = UIGraphicsImageRendererFormat()
            format.scale = 1
            format.preferredRange = .standard
            var drawn = false
            let frame = try XCTUnwrap(UIGraphicsImageRenderer(bounds: window.bounds, format: format).image { _ in
                drawn = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
            }.cgImage)
            XCTAssertTrue(drawn)
            func at(_ y: Int) throws -> String {
                let pixel = try XCTUnwrap(frame.cropping(to: CGRect(x: 50, y: y, width: 1, height: 1)))
                let context = try XCTUnwrap(CGContext(data: nil, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                                      space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
                context.draw(pixel, in: CGRect(x: 0, y: 0, width: 1, height: 1))
                return colour(Array(UnsafeBufferPointer(start: try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self), count: 4)))
            }
            return (try at(25), try at(75))
        }
        // A frame first, so the containers have displayed and only their layout is left to give the child its depth back
        XCTAssertEqual(try shown().child, "red")
        for (container, alone) in [(root as UIView, child), (document, root)] {
            let layer = join(container, after: alone)
            let frame = try shown()
            XCTAssertEqual(frame.child, "red", "\(type(of: container)): the next frame paints the ranked child over the layer")
            XCTAssertEqual(frame.below, "blue", "\(type(of: container)): and the layer where the child is not")
            layer.removeFromSuperlayer()
        }
        _ = join(root, after: child, asLeaf: true)
        let bitmap = try XCTUnwrap(Bitmap.blank(width: 100, height: 100))
        Capture.draw(root, scale: 1, into: bitmap)
        let bytes = try XCTUnwrap(bitmap.bytes).assumingMemoryBound(to: UInt8.self)
        XCTAssertEqual(colour(Array(UnsafeBufferPointer(start: bytes + (25 * 100 + 50) * 4, count: 4))), "red",
                       "the capture paints the ranked child over the leaf")
        XCTAssertEqual(colour(Array(UnsafeBufferPointer(start: bytes + (75 * 100 + 50) * 4, count: 4))), "blue",
                       "and the leaf where the child is not")
    }
    #endif
}
