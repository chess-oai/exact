import XCTest
@testable import ExactKit
import ExactEffects
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// A multi-column container's rule layer: when it has one, and where its rules are.
final class ColumnRulesTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactEffects.install() }
    #if os(macOS)
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil; super.tearDown() }
    #else
    private var window: UIWindow?
    override func tearDown() { window?.isHidden = true; window = nil; super.tearDown() }
    #endif

    private let shown: [String: Any] = ["column_rule_style": "solid", "column_rule_width": 4]
    private var scrolling: [String: Any] {
        shown.merging(["overflow_x": "auto", "overflow_y": "auto"]) { _, new in new }
    }

    private func scrollLayer(_ node: NodeView) -> CALayer? {
        #if os(macOS)
        node.scroll?.documentView?.layer
        #else
        node.scroll?.content?.layer
        #endif
    }

    private func ruleLayers(_ host: CALayer?) -> [CALayer] {
        host?.sublayers?.filter { $0.name == "exact-column-rules" } ?? []
    }

    private func rules(_ node: NodeView) -> CALayer? {
        ruleLayers(scrollLayer(node)).first ?? ruleLayers(node.layer).first
    }

    private func mount(_ p: Presenter) {
        #if os(macOS)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        #else
        let window = UIWindow(frame: p.viewport.frame)
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        #endif
        self.window = window
    }

    /// A 120 by 80 container with a solid 4-point rule and these columns.
    private func container(columns: [[Double]], scrolls: Bool = false, mounted: Bool = true, kind: String = "view",
                           style: [String: Any] = [:]) throws -> (Presenter, NodeView) {
        #if os(macOS)
        _ = NSApplication.shared
        #endif
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 200, height: 120)
        if mounted { mount(p) }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": kind, "style": (scrolls ? scrolling : shown).merging(style) { _, new in new }],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 8.0, "y": 12.0, "w": 120.0, "h": 80.0],
            ["op": "content", "id": 1, "w": 200.0, "h": 150.0],
            ["op": "fragments", "id": 1, "columns": columns],
        ]))
        return (p, try XCTUnwrap(p.views[1]))
    }

    /// A hidden container paints no column rules, as Linux skips them when the
    /// container itself does not paint, whether or not it scrolls. Showing it
    /// again puts them back.
    func testHiddenContainerDropsItsRules() throws {
        for scrolls in [false, true] {
            let (p, node) = try container(columns: [[0, 0, 40, 80, 1], [52, 0, 40, 80, 1]], scrolls: scrolls)
            let layer = try XCTUnwrap(rules(node))
            var style = scrolls ? scrolling : shown
            style["visibility"] = "hidden"
            p.apply(wireBatch([["op": "style", "id": 1, "style": style]]))
            XCTAssertTrue(node.cssVisibilityHidden)
            XCTAssertEqual(node.style["column_rule_style"]?.string, "solid")
            XCTAssertNil(layer.superlayer)
            XCTAssertNil(rules(node))
            style["visibility"] = "visible"
            p.apply(wireBatch([["op": "style", "id": 1, "style": style]]))
            XCTAssertEqual(ruleLayers(scrolls ? scrollLayer(node) : node.layer).count, 1)
        }
    }

    /// Rectangles in window coordinates with y increasing downwards.
    private func ruleFrames(_ node: NodeView) throws -> [CGRect] {
        let rules = try XCTUnwrap(rules(node))
        let host = try XCTUnwrap(rules.superlayer)
        #if os(macOS)
        let view = host === node.layer ? node : try XCTUnwrap(node.scroll?.documentView)
        #else
        let view: UIView = host === node.layer ? node : try XCTUnwrap(node.scroll?.content)
        #endif
        return try XCTUnwrap(rules.sublayers).map { rule in
            let box = rules.convert(rule.frame, to: host)
            #if os(macOS)
            let frame = view.convert(view.convertFromLayer(box), to: nil)
            return CGRect(x: frame.minX, y: -frame.maxY, width: frame.width, height: frame.height)
            #else
            return view.convert(box, to: view.window)
            #endif
        }
    }

    private func scroll(_ node: NodeView, to offset: CGPoint) throws {
        let scroll = try XCTUnwrap(node.scroll)
        #if os(macOS)
        let clip = scroll.contentView
        clip.scroll(to: offset)
        scroll.reflectScrolledClipView(clip)
        XCTAssertEqual(clip.bounds.origin, offset)
        #else
        scroll.contentOffset = offset
        XCTAssertEqual(scroll.contentOffset, offset)
        #endif
    }

    func testRulesMoveWithBothScrollAxes() throws {
        let (p, node) = try container(columns: [[0, 10, 56, 140, 1], [72, 10, 56, 140, 1], [144, 10, 56, 140, 1]], scrolls: true)
        let box = node.convert(node.bounds, to: nil)
        #if os(macOS)
        let top = -box.maxY
        #else
        let top = box.minY
        #endif
        let before = try ruleFrames(node)
        XCTAssertEqual(before, [62.0, 134.0].map { CGRect(x: box.minX + $0, y: top + 10, width: 4, height: 140) })
        let offset = CGPoint(x: 32, y: 24)
        try scroll(node, to: offset)
        XCTAssertEqual(try ruleFrames(node), before.map { $0.offsetBy(dx: -offset.x, dy: -offset.y) })
        withExtendedLifetime(p) {}
    }

    /// A zoomable scroller places its one child apart from the rest of its content (`ScrollZoom.swift`),
    /// and its rules stay in the node's own layer.
    func testAZoomableScrollerKeepsItsRules() throws {
        let (p, node) = try container(columns: [[0, 10, 40, 50, 1], [52, 10, 40, 50, 1]], scrolls: true, style: ["min_zoom": 1, "max_zoom": 4])
        XCTAssertNotNil(node.scroll)
        XCTAssertEqual(ruleLayers(node.layer).count, 1)
        XCTAssertTrue(ruleLayers(scrollLayer(node)).isEmpty)
        p.apply(wireBatch([["op": "style", "id": 1, "style": scrolling]]))
        XCTAssertEqual(ruleLayers(scrollLayer(node)).count, 1, "with no zoom range the rules scroll")
        XCTAssertTrue(ruleLayers(node.layer).isEmpty)
    }

    #if !os(macOS)
    /// A paragraph paints its own text, so `overflow: auto`/`scroll` creates no empty `ScrollView`:
    /// its rules stay in the paragraph's own layer and overflow clips at its box (matching AppKit).
    func testAScrollingParagraphKeepsItsRules() throws {
        let (p, node) = try container(columns: [[0, 10, 56, 140, 1], [72, 10, 56, 140, 1], [144, 10, 56, 140, 1]], scrolls: true, kind: "text")
        XCTAssertNil(node.scroll, "a paragraph creates no scroll view")
        XCTAssertEqual(ruleLayers(node.layer).count, 1)
        XCTAssertTrue(node.overflowClips, "overflow: scroll clips the paragraph box")
        XCTAssertTrue(node.layer.masksToBounds)
        withExtendedLifetime(p) {}
    }
    #endif

    /// The rules are laid out before the container is in a window, and move
    /// between its own layer and its scroller's as `overflow` changes.
    func testRulesFollowOverflowRestyles() throws {
        let (p, node) = try container(columns: [[0, 10, 40, 50, 1], [52, 10, 40, 50, 1]], scrolls: true, mounted: false)
        let firstHost = try XCTUnwrap(scrollLayer(node))
        XCTAssertEqual(ruleLayers(firstHost).count, 1)
        XCTAssertTrue(ruleLayers(node.layer).isEmpty)
        mount(p)
        let before = try ruleFrames(node)

        let visible = shown.merging(["overflow_x": "visible", "overflow_y": "visible"]) { _, new in new }
        p.apply(wireBatch([["op": "style", "id": 1, "style": visible]]))
        XCTAssertNil(node.scroll)
        XCTAssertEqual(ruleLayers(node.layer).count, 1)
        XCTAssertTrue(ruleLayers(firstHost).isEmpty)
        XCTAssertEqual(try ruleFrames(node), before)

        p.apply(wireBatch([["op": "style", "id": 1, "style": scrolling]]))
        XCTAssertEqual(ruleLayers(scrollLayer(node)).count, 1)
        XCTAssertTrue(ruleLayers(node.layer).isEmpty)
        XCTAssertTrue(ruleLayers(firstHost).isEmpty)
        XCTAssertEqual(try ruleFrames(node), before)
    }

    #if !os(macOS)
    /// A swipe owner's scroller has no scroll view until one is needed (`needScroll`).
    func testRulesFollowAWaitingScroller() throws {
        let (p, node) = try container(columns: [[0, 10, 40, 50, 1], [52, 10, 40, 50, 1]])
        node.swipeOwner = true
        p.apply(wireBatch([["op": "style", "id": 1, "style": scrolling]]))
        XCTAssertTrue(node.scrollDormant)
        let before = try ruleFrames(node)
        XCTAssertEqual(ruleLayers(node.layer).count, 1)

        node.needScroll()
        XCTAssertEqual(ruleLayers(scrollLayer(node)).count, 1)
        XCTAssertTrue(ruleLayers(node.layer).isEmpty)
        XCTAssertEqual(try ruleFrames(node), before)
    }
    #endif

    /// A scroller's child placed after its rules is over them, also when it is the first of the children
    /// or ranked under them (a negative `z-index`): the rules are deeper than each child, and Core
    /// Animation paints sublayers by depth before their order.
    func testAScrollersRulesStayUnderItsChildren() throws {
        let (p, node) = try container(columns: [[0, 10, 40, 50, 1], [52, 10, 40, 50, 1]], scrolls: true)
        let layer = try XCTUnwrap(rules(node)), host = try XCTUnwrap(layer.superlayer)
        func assertUnder(_ children: Int, _ what: String) throws {
            #if os(macOS)
            window?.displayIfNeeded() // AppKit puts a new subview's layer in its superview's as it displays
            #endif
            let siblings = try XCTUnwrap(host.sublayers), at = try XCTUnwrap(siblings.firstIndex { $0 === layer })
            XCTAssertEqual(siblings.count, children + 1, "\(what): the rules and each child")
            for (index, sibling) in siblings.enumerated() where sibling !== layer {
                XCTAssertLessThan(layer.zPosition, sibling.zPosition, "\(what): the rules, sublayer \(at), are under sublayer \(index)")
            }
        }
        for (child, order) in [(2, [2]), (3, [3, 2]), (4, [3, 4, 2]), (5, [5, 2, 4, 3])] {
            p.apply(wireBatch([
                ["op": "create", "id": child, "kind": "view", "props": ["testId": "child-\(child)"]], // a view of its own
                ["op": "children", "id": 1, "ids": order],
                ["op": "frame", "id": child, "x": 0.0, "y": 10.0, "w": 40.0, "h": 50.0],
            ]))
            try assertUnder(order.count, "child \(child)")
        }
        p.apply(wireBatch([["op": "rank", "id": 4, "rank": -1]]))
        XCTAssertLessThan(try XCTUnwrap(p.views[4]).paintZPosition, 0)
        try assertUnder(4, "a child ranked under the others")
    }

    /// A rule covers columns that are shorter than their container and start
    /// below its top, also when the container is drawn past its box (reach,
    /// LLP 1123 D13), which moves its bounds' origin.
    func testAColumnRuleCoversColumnsShorterThanTheirContainer() throws {
        let (p, node) = try container(columns: [[0, 10, 40, 50, 1], [52, 10, 40, 50, 1]])
        /// The rule in the container's own coordinates, y down from its box's top.
        func rule() throws -> CGRect {
            let layer = try XCTUnwrap(rules(node))
            let inHost = layer.convert(try XCTUnwrap(layer.sublayers?.first).frame, to: node.layer)
            #if os(macOS)
            return node.convertFromLayer(inHost)
            #else
            return inHost.offsetBy(dx: -node.laidOutOrigin.x, dy: -node.laidOutOrigin.y)
            #endif
        }
        XCTAssertEqual(try rule(), CGRect(x: 44, y: 10, width: 4, height: 50))
        p.setReach(1, .init(top: 20, left: 0, bottom: 0, right: 0))
        #if os(macOS)
        XCTAssertEqual(node.bounds.minY, -20, "the reach is above the box")
        #else
        XCTAssertEqual(node.laidOutOrigin.y, 20, "the reach is above the box")
        #endif
        XCTAssertEqual(try rule(), CGRect(x: 44, y: 10, width: 4, height: 50), "existing rules follow a reach")
        p.apply(wireBatch([["op": "fragments", "id": 1, "columns": [[0, 10, 40, 60, 1], [52, 10, 40, 60, 1]]]]))
        XCTAssertEqual(try rule(), CGRect(x: 44, y: 10, width: 4, height: 60), "new columns under a reach")
    }

    /// Core Animation's back-to-front order among a layer's direct sublayers.
    private func backToFront(_ layer: CALayer) -> [CALayer] {
        (layer.sublayers ?? []).enumerated().sorted {
            ($0.element.zPosition, $0.offset) < ($1.element.zPosition, $1.offset)
        }.map(\.element)
    }

    private func assertOrder(_ layers: [CALayer], in host: CALayer, _ message: String) throws {
        let ordered = backToFront(host)
        let indices = try layers.map { target in
            try XCTUnwrap(ordered.firstIndex { $0 === target }, "\(message): missing layer \(target)")
        }
        for (a, b) in zip(indices, indices.dropFirst()) {
            XCTAssertLessThan(a, b, "\(message): got indices \(indices)")
        }
    }

    private let sampleGradient: [String: Any] = [
        "linear": 90.0,
        "stops": [0.0, 255.0, 0.0, 0.0, 255.0, 1.0, 0.0, 0.0, 255.0, 255.0],
    ]

    private func syncLayers(_ p: Presenter, _ node: NodeView) {
        #if os(macOS)
        window?.displayIfNeeded()
        node.applyLayerPaint()
        p.viewport.layoutSubtreeIfNeeded()
        window?.displayIfNeeded()
        #else
        node.layoutIfNeeded()
        node.layer.displayIfNeeded()
        #endif
    }

    /// Restyling `column-rule-style` to `none` and back on a box that already has
    /// a gradient and border keeps the rules above them and below children; a first
    /// child joining a box that already has layers lands above all of them.
    func testNonScrollingRulesStayAboveGradientAndBorderAndBelowChildren() throws {
        let decorated = shown.merging([
            "background_image": sampleGradient,
            "border_width": 2.0,
            "border_color": [0.0, 0.0, 0.0, 255.0],
        ]) { _, new in new }
        let (p, node) = try container(columns: [[0, 0, 40, 80, 1], [52, 0, 40, 80, 1]], style: decorated)
        syncLayers(p, node)
        #if os(macOS)
        let host = try XCTUnwrap(node.layer)
        #else
        let host = node.layer
        #endif
        let gradient = try XCTUnwrap(node.boxGradient)
        let border = try XCTUnwrap(node.boxBorder)
        let firstRules = try XCTUnwrap(rules(node))
        try assertOrder([gradient, border, firstRules], in: host, "initial box layers")

        // Insert a first child into a box that already has gradient, border, and rules layers.
        p.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "child-1"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
        ]))
        let child = try XCTUnwrap(p.views[2])
        syncLayers(p, node)
        #if os(macOS)
        let childLayer = try XCTUnwrap(child.layer)
        #else
        let childLayer = child.layer
        #endif
        try assertOrder([gradient, border, firstRules, childLayer], in: host, "first child above box layers")

        // Toggle `column-rule-style` to `none` and back: rules rejoin above gradient & border, below child.
        var noneStyle = decorated
        noneStyle["column_rule_style"] = "none"
        p.apply(wireBatch([["op": "style", "id": 1, "style": noneStyle]]))
        XCTAssertNil(rules(node))
        p.apply(wireBatch([["op": "style", "id": 1, "style": decorated]]))
        syncLayers(p, node)
        let secondRules = try XCTUnwrap(rules(node))
        try assertOrder([gradient, border, secondRules, childLayer], in: host, "restyled rules above gradient/border and below child")
    }

    /// A clipping box with a shaped-radius border keeps both its border and its
    /// column rules above its gradient and below its children.
    func testClippingPartialRadiusBorderAndRulesStayBelowChildren() throws {
        var style = shown.merging([
            "overflow_x": "hidden",
            "overflow_y": "hidden",
            "background_image": sampleGradient,
            "border_width": 2.0,
            "border_color": [0.0, 0.0, 0.0, 255.0],
            "border_radius_top_left": 10.0,
        ]) { _, new in new }
        #if !os(macOS)
        // iOS uses `CAShapeLayer` (`shapedRadii`) when corner radii differ; macOS uses it for partial corners.
        style["border_radius_bottom_right"] = 4.0
        #endif
        let (p, node) = try container(columns: [[0, 0, 40, 80, 1], [52, 0, 40, 80, 1]], style: style)
        p.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "clipped-child"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "frame", "id": 2, "x": 4.0, "y": 4.0, "w": 32.0, "h": 32.0],
        ]))
        let child = try XCTUnwrap(p.views[2])
        syncLayers(p, node)
        #if os(macOS)
        let host = try XCTUnwrap(node.layer), childLayer = try XCTUnwrap(child.layer)
        #else
        let host = node.layer, childLayer = child.layer
        #endif
        let gradient = try XCTUnwrap(node.boxGradient)
        let border = try XCTUnwrap(node.boxBorder)
        let ruleLayer = try XCTUnwrap(rules(node))
        try assertOrder([gradient, border, ruleLayer, childLayer], in: host, "partial-radius clipped box")

        // Restyling border and rules after the child is mounted keeps them beneath the child.
        var toggled = style
        toggled["column_rule_style"] = "none"
        toggled["border_width"] = 0.0
        p.apply(wireBatch([["op": "style", "id": 1, "style": toggled]]))
        syncLayers(p, node)
        p.apply(wireBatch([["op": "style", "id": 1, "style": style]]))
        syncLayers(p, node)
        let newBorder = try XCTUnwrap(node.boxBorder)
        let newRules = try XCTUnwrap(rules(node))
        try assertOrder([gradient, newBorder, newRules, childLayer], in: host, "re-applied partial-radius border and rules below child")
    }

    /// A negatively ranked child inside an isolating box paints above the box's own
    /// background, border, and column rules, and below in-flow siblings (CSS 2.1 Appendix E).
    func testNegativeZIndexChildInIsolatingBoxPaintsAboveBoxLayers() throws {
        let style = shown.merging([
            "isolation": "isolate",
            "background_image": sampleGradient,
            "border_width": 2.0,
            "border_color": [0.0, 0.0, 0.0, 255.0],
        ]) { _, new in new }
        let (p, node) = try container(columns: [[0, 0, 40, 80, 1], [52, 0, 40, 80, 1]], style: style)
        p.apply(wireBatch([
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "neg"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "zero"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 40.0, "h": 40.0],
            ["op": "rank", "id": 2, "rank": -1],
        ]))
        let neg = try XCTUnwrap(p.views[2]), zero = try XCTUnwrap(p.views[3])
        syncLayers(p, node)
        #if os(macOS)
        let host = try XCTUnwrap(node.layer), negLayer = try XCTUnwrap(neg.layer), zeroLayer = try XCTUnwrap(zero.layer)
        #else
        let host = node.layer, negLayer = neg.layer, zeroLayer = zero.layer
        #endif
        let gradient = try XCTUnwrap(node.boxGradient)
        let border = try XCTUnwrap(node.boxBorder)
        let ruleLayer = try XCTUnwrap(rules(node))
        XCTAssertLessThan(neg.paintZPosition, 0)
        try assertOrder([gradient, border, ruleLayer, negLayer, zeroLayer], in: host, "negative child over box layers")

        // A box layer added while a negatively ranked child is present inherits the depth below it.
        var noneStyle = style
        noneStyle["column_rule_style"] = "none"
        p.apply(wireBatch([["op": "style", "id": 1, "style": noneStyle]]))
        p.apply(wireBatch([["op": "style", "id": 1, "style": style]]))
        syncLayers(p, node)
        let restoredRules = try XCTUnwrap(rules(node))
        try assertOrder([gradient, border, restoredRules, negLayer, zeroLayer], in: host, "re-added rules stay under negative child")

        // Clearing the negative rank restores box decoration layers to depth 0.
        p.apply(wireBatch([["op": "rank", "id": 2, "rank": 0]]))
        XCTAssertEqual(gradient.zPosition, 0)
        XCTAssertEqual(border.zPosition, 0)
        XCTAssertEqual(restoredRules.zPosition, 0)
        try assertOrder([gradient, border, restoredRules, negLayer, zeroLayer], in: host, "restored rank-0 order")
    }

    #if os(iOS) || os(tvOS)
    /// On iOS, a multi-column paragraph with `overflow: auto` must not wrap itself in an empty
    /// scroll view (matching AppKit's `ownScroller`): it clips its overflow and column rules instead.
    func testMultiColumnParagraphWithOverflowAutoClipsWithoutScrollView() throws {
        let p = Presenter()
        var style = shown
        style["overflow_x"] = "auto"
        style["overflow_y"] = "auto"
        style["column_count"] = 2.0
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text", "props": ["text": "One two three four five six"]],
            ["op": "style", "id": 1, "style": style],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "columns", "id": 1, "columns": [[0, 0, 40, 40, 1], [52, 0, 40, 40, 1], [104, 0, 40, 40, 1]]],
            ["op": "roots", "ids": [1]],
        ]))
        let node = try XCTUnwrap(p.views[1])
        XCTAssertNil(node.scroll, "a paragraph with overflow: auto creates no UIScrollView")
        XCTAssertFalse(node.scrollDormant, "a paragraph is never a dormant scroller")
        XCTAssertTrue(node.overflowClips, "a paragraph with overflow: auto clips its box")
        node.needScroll()
        XCTAssertNil(node.scroll, "needScroll() still creates no UIScrollView for a paragraph")
        XCTAssertTrue(node.layer.masksToBounds, "the paragraph's layer clips overflow and out-of-bounds column rules")
    }
    #endif
}
