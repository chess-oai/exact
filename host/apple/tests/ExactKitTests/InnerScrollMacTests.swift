#if os(macOS)
import AppKit
import XCTest
import ObjectiveC
@testable import ExactKit

final class InnerScrollMacTests: XCTestCase {
    private static var preferredStyle: NSScroller.Style = .overlay
    @objc private class func forcedScrollerStyle() -> NSScroller.Style { preferredStyle }

    private func forceScrollerStyle() throws -> () -> Void {
        _ = NSApplication.shared
        let original = try XCTUnwrap(class_getClassMethod(NSScroller.self, #selector(getter: NSScroller.preferredScrollerStyle)))
        let replacement = try XCTUnwrap(class_getClassMethod(Self.self, #selector(Self.forcedScrollerStyle)))
        method_exchangeImplementations(original, replacement)
        Self.preferredStyle = .overlay
        return { method_exchangeImplementations(original, replacement) }
    }

    /// A scroller's column rules scroll with its columns: across in either
    /// direction, where six unbreakable rows make six columns, and down,
    /// where two rows are taller than the scroller.
    func testColumnRulesStayInTheirGapsWhileScrolling() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        let cases = [("ltr", "ltr", 150, 6), ("rtl", "rtl", 150, 6), ("vertical", "ltr", 400, 2)]
        let plan = try compile("component App\n  view\n    column\n" + cases.map { name, direction, rowHeight, count in
            "      view width=300 height=200 overflow=\"auto\" direction=\"\(direction)\" column-count=2 column-gap=20 column-rule=\"4px solid\" testId=\"\(name)\"\n"
                + (0..<count).map { "        view height=\(rowHeight) testId=\"\(name)-\($0)\"\n" }.joined()
        }.joined() + "\n")
        let session = ExactApp.shared.makeSession(label: "column-rules-scroll")
        defer { session.destroy() }
        let size = NSSize(width: 400, height: 640)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        window.orderFrontRegardless()
        view.layoutSubtreeIfNeeded()
        let p = session.presenter
        func node(_ name: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }) }
        // Six 140-point columns 20 apart: the first rule is 148 to 152 across, and the second, 308 to 312,
        // is past the 300-point port, which clips it. The capture's rows run down from the view's top.
        let capture = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: capture)
        let scale = CGFloat(capture.pixelsWide) / view.bounds.width, ltr = try node("ltr"), box = ltr.convert(ltr.bounds, to: view)
        func color(_ x: CGFloat) throws -> NSColor {
            try XCTUnwrap(capture.colorAt(x: Int((box.minX + x) * scale), y: Int((view.bounds.height - box.midY) * scale)))
        }
        XCTAssertNotEqual(try color(150), try color(100), "the first rule is drawn in its gap")
        XCTAssertEqual(try color(310), try color(350), "no rule is drawn past the port")
        for (name, _, _, count) in cases {
            let parent = try node(name), scroll = try XCTUnwrap(parent.scroll)
            let clip = scroll.contentView
            let start = clip.bounds.origin
            let offset = CGPoint(x: name == "rtl" ? -48 : name == "ltr" ? 48 : 0, y: name == "vertical" ? 48 : 0)
            let target = CGPoint(x: start.x + offset.x, y: start.y + offset.y)
            clip.scroll(to: target)
            scroll.reflectScrolledClipView(clip)
            XCTAssertEqual(clip.bounds.origin, target, name)

            let host = try XCTUnwrap(scroll.documentView)
            let rules = try XCTUnwrap(ruleLayer(in: host))
            XCTAssertNil(ruleLayer(in: parent), name)
            let ruleLayers = try XCTUnwrap(rules.sublayers)
            let rows = try (0..<count).map { try node("\(name)-\($0)") }.map { $0.convert($0.bounds, to: nil) }
            XCTAssertEqual(ruleLayers.count, rows.count - 1, name)
            for (rule, pair) in zip(ruleLayers, zip(rows, rows.dropFirst())) {
                let (left, right) = pair.0.minX < pair.1.minX ? pair : (pair.1, pair.0)
                let frame = host.convert(host.convertFromLayer(rules.convert(rule.frame, to: host.layer)), to: nil)
                XCTAssertEqual(frame.midX, (left.maxX + right.minX) / 2, accuracy: 0.001, name)
                XCTAssertEqual(frame.maxY, left.maxY, accuracy: 0.001, name)
                XCTAssertEqual(frame.maxY, right.maxY, accuracy: 0.001, name)
            }
        }
    }

    private func ruleLayer(in view: NSView) -> CALayer? {
        view.layer?.sublayers?.first { $0.name == "exact-column-rules" }
    }

    private func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let contract = dir.appendingPathComponent("app.contract"), plan = dir.appendingPathComponent("app.plan")
        try source.write(to: contract, atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", contract.path, "-o", plan.path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: plan)
    }

    /// Legacy scrollers whose gutter makes the content fit settle: the gutter
    /// is on the axis that overflows only, and is kept once its scroller hides.
    func testALegacyGutterThatMakesItsContentFitSettles() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        let plan = try compile("""
        component App
          view
            column
              view width=300 height=200 overflow="auto" testId="fill"
                view width="100%" height="100%" padding-bottom=1 testId="fill-child"
              view width=300 height=200 overflow="auto" testId="ratio"
                view width="100%" aspect-ratio="300 / 201" testId="ratio-child"

        """)
        let session = ExactApp.shared.makeSession(label: "gutter-settles")
        defer { session.destroy() }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 500), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: NSSize(width: 400, height: 500)).error)
        window.orderFrontRegardless()
        view.layoutSubtreeIfNeeded()
        let p = session.presenter
        var deliveries = 0, depth = 0, deepest = 0
        let deliver = p.onCovers
        p.onCovers = { changes in
            deliveries += 1
            guard deliveries < 64 else { return }
            depth += 1
            deepest = max(deepest, depth)
            deliver?(changes)
            depth -= 1
        }
        defer { p.onCovers = deliver }
        Self.preferredStyle = .legacy
        NotificationCenter.default.post(name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
        for _ in 0..<10 {
            view.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        }
        XCTAssertLessThan(deliveries, 8, "the gutters settle")
        XCTAssertEqual(deepest, 1, "a delivery returns before the next one starts")
        for name in ["fill", "ratio"] {
            let scroll = try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }?.scroll)
            XCTAssertTrue(scroll.horizontalScroller!.isHidden, "\(name): nothing overflows horizontally")
            if !ExactEnv.agentFreezes { XCTAssertEqual(p.covers.delivered[scroll.pointerOwner!.id], .gutter(right: scroll.verticalScroller!.frame.width, bottom: 0), name) }
        }
    }

    func testInnerContentMatchesTheClipAcrossSystemScrollerStyles() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        let plan = try compile("""
        component App
          view
            column
              view width=300 height=200 overflow="auto" testId="vertical"
                view width="100%" height=600 testId="vertical-child"
              view width=300 height=200 overflow="auto" testId="horizontal"
                view width=600 height="100%" testId="horizontal-child"
              view width=300 height=200 overflow="auto" direction="rtl" scroll-padding-left="10%" testId="rtl"
                view width="100%" height=600 testId="rtl-child"
              view width=300 height=200 overflow="auto" scrollbar-width="none" testId="hidden"
                view width="100%" height=600 testId="hidden-child"

        """)
        let session = ExactApp.shared.makeSession(label: "inner-scroll")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: plan, size: NSSize(width: 800, height: 800)).error)
        let p = session.presenter
        func node(_ name: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }) }
        for style in [NSScroller.Style.overlay, .legacy, .overlay, .legacy] {
            Self.preferredStyle = style
            NotificationCenter.default.post(name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
            for name in ["vertical", "horizontal", "hidden", "rtl"] {
                let parent = try node(name), child = try node(name + "-child")
                let scroll = try XCTUnwrap(parent.scroll)
                XCTAssertEqual(scroll.scrollerStyle, ExactEnv.agentFreezes ? .overlay : style)
                XCTAssertEqual(scroll.userInterfaceLayoutDirection, name == "rtl" ? .rightToLeft : .leftToRight)
                if name == "rtl" {
                    let drawn = child.convert(child.bounds, to: parent)
                    let port = parent.snapport(in: scroll.contentView.bounds)
                    XCTAssertEqual(port.minX - scroll.contentView.bounds.minX, drawn.width / 10, accuracy: 0.001)
                    XCTAssertEqual(drawn.minX, scroll.contentView.frame.minX, accuracy: 0.001)
                    XCTAssertEqual(drawn.maxX, scroll.contentView.frame.maxX, accuracy: 0.001)
                }
                if name == "horizontal" {
                    XCTAssertEqual(child.frame.height, scroll.contentView.bounds.height, accuracy: 0.001)
                    XCTAssertTrue(scroll.verticalScroller!.isHidden, "a horizontal gutter must not create vertical overflow")
                } else {
                    XCTAssertEqual(child.frame.width, scroll.contentView.bounds.width, accuracy: 0.001)
                    XCTAssertTrue(scroll.horizontalScroller!.isHidden, "\(name): a vertical gutter must not create horizontal overflow; content \(parent.content), document \(scroll.documentView!.frame), clip \(scroll.contentView.frame), bounds \(scroll.contentView.bounds)")
                    XCTAssertEqual(child.frame.width < 300, style == .legacy && name != "hidden" && !ExactEnv.agentFreezes)
                }
            }
        }
    }

    /// A right-to-left multi-column scroller's rule sits in the gap between
    /// its columns' boxes as AppKit draws them, under either scroller style.
    /// Each 300-point row is unbreakable, so it overflows its 200-point
    /// column and a legacy vertical scroller shows.
    func testRightToLeftColumnRulesSitInTheirGap() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        let plan = try compile("""
        component App
          view
            view width=300 height=200 overflow="auto" direction="rtl" column-count=2 column-rule="4px solid" testId="columns"
              view height=300 testId="first"
              view height=300 testId="second"

        """)
        let session = ExactApp.shared.makeSession(label: "rtl-column-rules")
        defer { session.destroy() }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: NSSize(width: 400, height: 400)).error)
        window.orderFrontRegardless()
        let p = session.presenter
        func node(_ name: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }) }
        for style in [NSScroller.Style.overlay, .legacy, .overlay] {
            Self.preferredStyle = style
            NotificationCenter.default.post(name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
            let parent = try node("columns"), scroll = try XCTUnwrap(parent.scroll)
            let first = try node("first"), second = try node("second")
            let gutter = style == .legacy && !ExactEnv.agentFreezes
            waitFor("\(style) columns take the scrollbar gutter") {
                view.layoutSubtreeIfNeeded()
                let origin = scroll.kernelDocumentOrigin.x
                return (origin > 0) == gutter && abs((second.grid?.layout.minX ?? .infinity) - origin) < 0.001
            }
            let a = first.convert(first.bounds, to: parent), b = second.convert(second.bounds, to: parent)
            XCTAssertLessThan(b.maxX, a.minX, "\(style): the second column is left of the first")
            let document = try XCTUnwrap(scroll.documentView)
            let rules = try XCTUnwrap(ruleLayer(in: document))
            let rule = try XCTUnwrap(rules.sublayers?.first)
            let frame = document.convert(document.convertFromLayer(rules.convert(rule.frame, to: document.layer)), to: parent)
            // Column rules snap onto the same device pixel grid as their columns (`PixelGrid.place`), at 1x and 2x alike.
            XCTAssertEqual(frame.midX, (b.maxX + a.minX) / 2, accuracy: 0.001, "\(style): the rule is in the gap")
        }
    }

    /// At 1x scale and fractional column edges, `layoutColumnRules` snaps every rule edge onto the same
    /// device pixel grid as its columns (`PixelGrid.place`).
    func testColumnRuleSnapsToPixelGridAtOneXAndFractionalPosition() throws {
        let session = ExactApp.shared.makeSession(label: "column-rule-pixel-grid")
        defer { session.destroy() }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = ExactView(session: session)
        window.contentView = view
        window.orderFrontRegardless()
        session.pageZoom = Double(1 / window.backingScaleFactor)
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["column_rule_style": "solid", "column_rule_width": 4.0, "column_rule_color": [0, 0, 0, 255]]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.25, "y": 0.0, "w": 285.0, "h": 100.0],
            ["op": "fragments", "id": 1, "columns": [
                [0.0, 0.0, 134.5, 80.0, 1.0],
                [150.5, 0.0, 134.5, 80.0, 1.0],
            ]],
        ]))
        let parent = try XCTUnwrap(p.views[1])
        let rules = try XCTUnwrap(ruleLayer(in: parent))
        let rule = try XCTUnwrap(rules.sublayers?.first)
        let scale = p.gridScale(under: parent.contentGridOrigin)
        XCTAssertEqual(scale, 1.0, accuracy: 0.001)
        let expected = PixelGrid.place(CGRect(x: 140.5, y: 0.0, width: 4.0, height: 80.0), in: parent.contentGridOrigin, scale: scale).drawn
        XCTAssertEqual(rule.frame.minX, expected.minX, accuracy: 0.001)
        XCTAssertEqual(rule.frame.width, expected.width, accuracy: 0.001)
        XCTAssertEqual((rule.frame.minX * scale).rounded(), rule.frame.minX * scale, accuracy: 0.001)
        XCTAssertEqual((rule.frame.maxX * scale).rounded(), rule.frame.maxX * scale, accuracy: 0.001)
        // Changing zoom regrids the container and snaps its rule to the new device pixel grid.
        session.pageZoom = Double(1.25 / window.backingScaleFactor)
        p.regridAll()
        let zoomedRule = try XCTUnwrap(ruleLayer(in: parent)?.sublayers?.first)
        let zoomedScale = p.gridScale(under: parent.contentGridOrigin)
        XCTAssertEqual(zoomedScale, 1.25, accuracy: 0.001)
        let zoomedExpected = PixelGrid.place(CGRect(x: 140.5, y: 0.0, width: 4.0, height: 80.0), in: parent.contentGridOrigin, scale: zoomedScale).drawn
        XCTAssertEqual(zoomedRule.frame.minX, zoomedExpected.minX, accuracy: 0.001)
        XCTAssertEqual(zoomedRule.frame.width, zoomedExpected.width, accuracy: 0.001)
    }

    /// A column rule is drawn from its columns' top to their bottom in either
    /// direction: beside three 20-point rows a column in an 80-point scroller,
    /// and beside two where a 40-point scroller makes a third column. Overlay
    /// scrollers, so that third column's overflow takes no gutter from the 40
    /// points.
    func testColumnRulesAreDrawnBesideTheirColumns() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        let cases = [("ltr", 80), ("rtl", 80), ("ltr", 40), ("rtl", 40)]
        let plan = try compile("component App\n  view\n    column gap=20\n" + cases.map { direction, height in
            "      view width=390 height=\(height) overflow=\"auto\" direction=\"\(direction)\" column-count=2 column-rule=\"4px solid\" testId=\"\(direction)-\(height)\"\n"
                + (0..<6).map { "        view height=20 testId=\"\(direction)-\(height)-\($0)\"\n" }.joined()
        }.joined() + "\n")
        let session = ExactApp.shared.makeSession(label: "column-rules-beside-columns")
        defer { session.destroy() }
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let view = ExactView(session: session)
        window.contentView = view
        XCTAssertNil(session.boot(plan: plan, size: NSSize(width: 400, height: 400)).error)
        window.orderFrontRegardless()
        view.layoutSubtreeIfNeeded()
        let capture = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: capture)
        let scale = CGFloat(capture.pixelsWide) / view.bounds.width
        let p = session.presenter
        func node(_ name: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }) }
        for (direction, height) in cases {
            let name = "\(direction)-\(height)", parent = try node(name)
            let rows = try (0..<6).map { try node("\(name)-\($0)") }.map { $0.convert($0.bounds, to: parent) }
            let top = try XCTUnwrap(rows.map(\.minY).min()), bottom = try XCTUnwrap(rows.map(\.maxY).max())
            XCTAssertEqual(bottom - top, CGFloat(min(height, 60)), "\(name): the columns' height")
            // The capture's rows run down from the view's top. The first gap is 187 to 203 across: a row
            // of it holds the rule where its middle is not the colour of the column beside it. The 20
            // rows under the scroller, the way to the next, hold none.
            let box = parent.convert(parent.bounds, to: view)
            let ruled = try (0..<height + 20).filter { row in
                let y = Int((view.bounds.height - box.maxY + CGFloat(row) + 0.5) * scale)
                func color(_ x: CGFloat) throws -> NSColor { try XCTUnwrap(capture.colorAt(x: Int((box.minX + x) * scale), y: y)) }
                return try color(195) != color(100)
            }
            XCTAssertEqual(ruled, Array(Int(top)..<Int(bottom)), "\(name): the rows of the capture that hold the rule")
        }
    }

    /// Under a classic (legacy) scrollbar style, LTR stops cross-axis passing on the right gutter
    /// edge while keeping the left band open; RTL stops both horizontal edges because Taffy
    /// reserves an RTL vertical gutter on the left while AppKit keeps its vertical scroller on the
    /// right (and `HostCover::Gutter` reports gutter width without physical side). Under overlay
    /// scrollbars both side bands pass through ordinary batches.
    func testClassicScrollbarGutterStopsCrossAxisPassOnGutterEdge() throws {
        let restore = try forceScrollerStyle()
        defer { restore() }
        for direction in ["ltr", "rtl"] {
            let plan = try compile("""
            component App
              view
                column
                  column testId="pane" height="100%"
                    scroll testId="outer" direction="\(direction)" flex=1 min-height=0
                      view testId="hero" width="100%" height=120 background-color="#336699" -exact-safe-area-extend="left right"
                      row testId="strip" overflow-x="scroll" overflow-y="hidden" height=140
                        column width=900 height=120 background-color="#228844"
                      view height=600

            """)
            let session = ExactApp.shared.makeSession(label: "classic-gutter-cross-axis-\(direction)")
            defer { session.destroy() }
            let size = NSSize(width: 600, height: 400)
            XCTAssertNil(session.boot(plan: plan, size: size).error)
            let p = session.presenter
            func node(_ name: String) throws -> NodeView { try XCTUnwrap(p.views.values.first { $0.props["testId"] == name }) }
            let pane = try node("pane"), outer = try node("outer"), hero = try node("hero"), strip = try node("strip")
            let outerScroll = try XCTUnwrap(outer.scroll), stripScroll = try XCTUnwrap(strip.scroll)
            let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: size.width, height: size.height),
                                  styleMask: [.titled, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            defer { window.close() }
            let content = try XCTUnwrap(window.contentView)
            let container = BlockView(frame: content.bounds)
            container.autoresizingMask = [.width, .height]
            container.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 60, bottom: 0, right: 60)
            content.addSubview(container)
            window.orderFrontRegardless()
            p.blocks.show(pane, in: container, block: .size(container.bounds.size))

            let rtl = direction == "rtl"
            func extensionEdges() -> [CGFloat] {
                let parts = (hero.props["boxExtension"] ?? "0 0 0 0").split(separator: " ").compactMap { Double($0).map { CGFloat($0) } }
                return parts.count == 4 ? parts : [0, 0, 0, 0]
            }
            for style in [NSScroller.Style.overlay, .legacy, .overlay] {
                Self.preferredStyle = style
                NotificationCenter.default.post(name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
                let legacy = style == .legacy && !ExactEnv.agentFreezes
                let expectLeft: CGFloat = legacy && rtl ? 0 : 60
                let expectRight: CGFloat = legacy ? 0 : 60
                waitFor("\(direction) \(style) cross-axis pass settles") {
                    container.layoutSubtreeIfNeeded()
                    let ext = extensionEdges()
                    guard let terms = p.ownerTerms.terms[strip.id] else { return false }
                    return abs(ext[3] - expectLeft) < 0.5 && abs(ext[1] - expectRight) < 0.5
                        && abs(terms.reach[3] - expectLeft) < 0.5 && abs(terms.reach[1] - expectRight) < 0.5
                }
                let ext = extensionEdges()
                XCTAssertEqual(ext[3], expectLeft, accuracy: 0.5, "\(direction) \(style): hero left extension")
                XCTAssertEqual(ext[1], expectRight, accuracy: 0.5, "\(direction) \(style): hero right extension")
                let stripRect = stripScroll.convert(stripScroll.bounds, to: container)
                if expectLeft > 0 {
                    XCTAssertEqual(stripRect.minX, 0, accuracy: 0.5, "\(direction) \(style): strip reaches left band")
                    let pt = container.convert(NSPoint(x: 30, y: stripRect.midY), to: nil)
                    XCTAssertTrue(content.hitTest(pt)?.isDescendant(of: stripScroll) ?? false, "\(direction) \(style): left band hits strip")
                    outerScroll.contentView.isHidden = true
                    XCTAssertFalse(content.hitTest(pt)?.isDescendant(of: stripScroll) ?? false, "\(direction) \(style): hidden contentView is not pierced")
                    outerScroll.contentView.isHidden = false
                } else {
                    XCTAssertGreaterThanOrEqual(stripRect.minX, 60 - 0.5, "\(direction) \(style): strip stops at left safe-area edge")
                    let pt = container.convert(NSPoint(x: 30, y: stripRect.midY), to: nil)
                    XCTAssertFalse(content.hitTest(pt)?.isDescendant(of: stripScroll) ?? false, "\(direction) \(style): stopped left band does not hit strip")
                }
                if expectRight > 0 {
                    XCTAssertEqual(stripRect.maxX, container.bounds.width, accuracy: 0.5, "\(direction) \(style): strip reaches right band")
                    let pt = container.convert(NSPoint(x: container.bounds.width - 30, y: stripRect.midY), to: nil)
                    XCTAssertTrue(content.hitTest(pt)?.isDescendant(of: stripScroll) ?? false, "\(direction) \(style): right band hits strip")
                } else {
                    XCTAssertLessThanOrEqual(stripRect.maxX, container.bounds.width - 60 + 0.5, "\(direction) \(style): strip stops at right safe-area edge")
                    let pt = container.convert(NSPoint(x: container.bounds.width - 30, y: stripRect.midY), to: nil)
                    XCTAssertFalse(content.hitTest(pt)?.isDescendant(of: stripScroll) ?? false, "\(direction) \(style): stopped right band does not hit strip")
                }
            }
        }
    }
}
#endif
