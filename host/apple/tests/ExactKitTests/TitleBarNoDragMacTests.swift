#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// `app-region="no-drag"` cutouts under a Mac title bar (LLP 1039 D8):
/// transforms, clips, visibility/display/pointer-events/inert, scrolling,
/// nested drag regions, embedded view moves, teardown, and isolation from
/// hit-testing, Tab focus, accessibility and layout agreement.
final class TitleBarNoDragMacTests: XCTestCase {
    private static func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    private func mount(plan: Data, overlay: Bool = false, embeddedFrame: NSRect? = nil,
                       window made: ExactDrivenWindow? = nil) throws -> (NSWindow, ExactSession, ExactView) {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "title-bar-no-drag")
        let window = made ?? ExactDrivenWindow(contentRect: NSRect(x: 100, y: 100, width: 900, height: 600),
                                               styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                                               backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        if overlay {
            window.toolbar = NSToolbar(identifier: "title-bar-no-drag")
            window.toolbarStyle = .unified
        }
        let view = ExactView(session: session)
        view.controlsOverlay = overlay
        let bootSize: CGSize
        if let embeddedFrame {
            let root = NSView(frame: NSRect(x: 0, y: 0, width: 900, height: 600))
            view.frame = embeddedFrame
            root.addSubview(view)
            window.contentView = root
            bootSize = embeddedFrame.size
        } else {
            window.contentView = view
            bootSize = CGSize(width: 900, height: 600)
        }
        XCTAssertNil(session.boot(plan: plan, size: bootSize).error)
        window.orderFront(nil)
        view.layoutSubtreeIfNeeded()
        view.syncInsets()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        window.displayIfNeeded()
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        return (window, session, view)
    }

    private func node(_ id: String, in session: ExactSession) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == id })
    }

    private func drawnCenter(_ node: NodeView) -> NSPoint {
        let r = node.drawnRect(node.bounds)
        return NSPoint(x: r.midX, y: r.midY)
    }

    private func ensureMovingRegion(_ window: NSWindow) throws {
        let end = Date().addingTimeInterval(2)
        repeat {
            window.displayIfNeeded()
            if TitleBarAreaMac.movingRegion(of: window) != nil { return }
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.05))
        } while Date() < end
        throw XCTSkip("AppKit keeps no record of the region that moves the window in the form read here")
    }

    private func settleMovingRegion(_ window: NSWindow, at point: NSPoint, moves expected: Bool) -> Bool {
        let end = Date().addingTimeInterval(1.5)
        repeat {
            window.displayIfNeeded()
            if TitleBarAreaMac.movingRegion(of: window) != nil,
               TitleBarAreaMac.windowServerMoves(window, at: point) == expected { return true }
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        } while Date() < end
        return TitleBarAreaMac.windowServerMoves(window, at: point) == expected
    }

    private func tap(_ id: String, in session: ExactSession) throws {
        let v = try node(id, in: session)
        let reply = session.agentInstance.tap(["op": "tap", "id": Int(v.id)])
        XCTAssertNil(reply["error"], "\(id): \(reply)")
    }

    /// A `no-drag` box moved by CSS `translate` (within the title bar, out of it, or
    /// pulled up into it from below) or collapsed by `scale="0"` updates AppKit's moving
    /// region without resizing the window.
    func testNoDragCutoutFollowsTransformsWithoutWindowResize() throws {
        let plan = try Self.compile("""
        component App
          state shiftX = 0
          state shiftY = 0
          state zero = false
          state lift = false
          action moveRight
            shiftX = 140
          action moveDown
            shiftY = 100
          action collapse
            shiftY = 0
            zero = true
          action pullUp
            lift = true
          view
            main viewport-fit="cover" width="100%" height="100%" display="flex" flex-direction="column"
              box position="absolute" top=6 left=180 width=60 height=20 app-region="no-drag" translate=`${shiftX}px ${shiftY}px` scale=(zero ? "0" : "1") testId="mover" background-color="-exact-fill"
              box position="absolute" top=80 left=460 width=60 height=20 app-region="no-drag" translate=(lift ? "0px -74px" : "0px 0px") testId="lifted" background-color="-exact-fill"
              row margin-top=140 gap=8
                button press=moveRight testId="btn-right"
                  text "Right"
                button press=moveDown testId="btn-down"
                  text "Down"
                button press=collapse testId="btn-zero"
                  text "Zero"
                button press=pullUp testId="btn-up"
                  text "Up"
        """)
        let (window, session, _) = try mount(plan: plan, overlay: false)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)

        let mover = try node("mover", in: session)
        let start = drawnCenter(mover)
        let shifted = NSPoint(x: start.x + 140, y: start.y)
        XCTAssertGreaterThan(start.y, window.contentLayoutRect.maxY)
        XCTAssertTrue(settleMovingRegion(window, at: start, moves: false), "initial no-drag position excluded")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: shifted), "destination starts in moving region")

        try tap("btn-right", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: start, moves: true), "old position returns to moving region without resizing window")
        XCTAssertTrue(settleMovingRegion(window, at: shifted, moves: false), "transformed position leaves moving region without resizing window")

        try tap("btn-down", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: shifted, moves: true), "translated below title bar restores moving region")

        try tap("btn-zero", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: shifted, moves: true), "scale(0) singular transform leaves no cutout")

        let liftedSpot = NSPoint(x: 490, y: start.y)
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: liftedSpot))
        try tap("btn-up", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: liftedSpot, moves: false), "box translated up from body into title bar gets a cutout")
    }

    /// Ancestor `overflow="hidden"`, one-axis `overflow-x="clip"`, and `clip-path`
    /// trim the cutout to the visible part of the `no-drag` box.
    func testNoDragCutoutRespectsOverflowAndClipPath() throws {
        let plan = try Self.compile("""
        component App
          view
            main viewport-fit="cover" width="100%" height="100%"
              box position="absolute" top=6 left=180 width=50 height=20 overflow="hidden" testId="clip-box"
                box width=120 height=20 app-region="no-drag" testId="clipped" background-color="-exact-fill"
              box position="absolute" top=6 left=360 width=100 height=20 app-region="no-drag" clip-path="inset(0px 60px 0px 0px)" testId="pathed" background-color="-exact-fill"
              box position="absolute" top=6 left=520 width=40 height=20 overflow-x="clip" overflow-y="visible" testId="one-axis"
                box width=100 height=20 app-region="no-drag" testId="one-axis-child" background-color="-exact-fill"
        """)
        let (window, session, _) = try mount(plan: plan, overlay: false)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)

        let clipBox = try node("clip-box", in: session)
        let y = drawnCenter(clipBox).y
        XCTAssertGreaterThan(y, window.contentLayoutRect.maxY)

        XCTAssertTrue(settleMovingRegion(window, at: NSPoint(x: 205, y: y), moves: false), "visible left part excluded")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 270, y: y)), "overflow-hidden right half stays in moving region")

        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 380, y: y)), "visible part inside clip-path excluded")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 440, y: y)), "clipped part outside clip-path stays in moving region")

        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 540, y: y)), "visible part inside one-axis clip excluded")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 600, y: y)), "clipped X overflow stays in moving region")
    }

    /// `display: none`, `visibility: hidden`, `pointer-events: none` and `inert`
    /// remove the cutout, while a `visibility: visible` or `pointer-events: auto`
    /// descendant of a hidden/pass-through `no-drag` ancestor keeps its own cutout.
    func testNoDragCutoutFollowsVisibilityDisplayPointerEventsAndInert() throws {
        let plan = try Self.compile("""
        component App
          state shown = true
          state vis = true
          state isInert = false
          action toggleDisplay
            shown = !shown
          action toggleVis
            vis = !vis
          action toggleInert
            isInert = !isInert
          view
            main viewport-fit="cover" width="100%" height="100%"
              box position="absolute" top=6 left=180 width=60 height=20 app-region="no-drag" display=(shown ? "block" : "none") testId="disp" background-color="-exact-fill"
              box position="absolute" top=6 left=260 width=100 height=20 app-region="no-drag" visibility=(vis ? "visible" : "hidden") testId="vis-parent"
                box width=40 height=20 visibility="visible" testId="vis-child" background-color="-exact-fill"
              box position="absolute" top=6 left=380 width=100 height=20 app-region="no-drag" pointer-events="none" testId="pe-parent"
                box width=40 height=20 pointer-events="auto" testId="pe-child" background-color="-exact-fill"
              box position="absolute" top=6 left=500 width=60 height=20 app-region="no-drag" inert=isInert testId="inert-box" background-color="-exact-fill"
              row margin-top=140 gap=8
                button press=toggleDisplay testId="btn-disp"
                  text "Display"
                button press=toggleVis testId="btn-vis"
                  text "Vis"
                button press=toggleInert testId="btn-inert"
                  text "Inert"
        """)
        let (window, session, _) = try mount(plan: plan, overlay: false)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)

        let y = drawnCenter(try node("disp", in: session)).y
        let dispPt = NSPoint(x: 210, y: y)
        let visChildPt = NSPoint(x: 280, y: y)
        let visParentRightPt = NSPoint(x: 340, y: y)
        let peChildPt = NSPoint(x: 400, y: y)
        let peParentRightPt = NSPoint(x: 460, y: y)
        let inertPt = NSPoint(x: 530, y: y)

        XCTAssertTrue(settleMovingRegion(window, at: dispPt, moves: false))
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: visChildPt))
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: visParentRightPt))
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: peChildPt), "pointer-events: auto child keeps cutout")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: peParentRightPt), "pointer-events: none parent alone gets no cutout")
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: inertPt))

        try tap("btn-disp", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: dispPt, moves: true), "display: none removes cutout")
        try tap("btn-disp", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: dispPt, moves: false), "restored display restores cutout")

        try tap("btn-vis", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: visParentRightPt, moves: true), "visibility: hidden parent loses cutout on its own area")
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: visChildPt), "visibility: visible child inside hidden no-drag parent keeps cutout")

        try tap("btn-inert", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: inertPt, moves: true), "inert removes cutout")
    }

    /// A `no-drag` box scrolled into and back out of the title bar updates AppKit's
    /// moving region live, while plain scrolled content stays draggable.
    func testNoDragCutoutFollowsScrollingWhilePlainContentMovesWindow() throws {
        let plan = try Self.compile("""
        component App
          view
            main viewport-fit="cover" width="100%" height="100%"
              scroll position="absolute" top=0 left=160 width=300 height=200 testId="scroller"
                column width="100%" height=600
                  box width=100 height=100 testId="plain-top" background-color="-exact-fill"
                  box width=100 height=24 app-region="no-drag" testId="scrolled-no-drag" background-color="-exact-fill"
                  box width=100 height=476
        """)
        let (window, session, _) = try mount(plan: plan, overlay: false)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)

        let scroller = try node("scroller", in: session)
        let scroll = try XCTUnwrap(scroller.scroll)
        let probeY = window.contentLayoutRect.maxY + 12
        let probe = NSPoint(x: 210, y: probeY)

        // Initially plain content lies in the title bar: window still drags there.
        XCTAssertTrue(settleMovingRegion(window, at: probe, moves: true), "plain scrolled box stays in moving region")

        // Scroll the `no-drag` box (y=100..124) up into the title bar.
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 96))
        scroll.reflectScrolledClipView(scroll.contentView)
        XCTAssertTrue(settleMovingRegion(window, at: probe, moves: false), "scrolled-in no-drag box leaves moving region")

        // Scroll it past the top of the scrollport: moving region returns.
        scroll.contentView.scroll(to: NSPoint(x: 0, y: 200))
        scroll.reflectScrolledClipView(scroll.contentView)
        XCTAssertTrue(settleMovingRegion(window, at: probe, moves: true), "scrolled-out no-drag box returns to moving region")
    }

    /// Nested `app-region="drag"` inside `no-drag` punches a drag hole back into
    /// the moving region, and an inner `no-drag` grandchild restores the cutout.
    func testNestedDragInsideNoDragAndInnerNoDragGrandchild() throws {
        let plan = try Self.compile("""
        component App
          view
            main viewport-fit="cover" width="100%" height="100%"
              row position="absolute" top=6 left=180 width=260 height=20 app-region="no-drag" testId="outer"
                box width=60 height=20
                row width=140 height=20 app-region="drag" testId="middle-drag"
                  box width=40 height=20
                  box width=50 height=20 app-region="no-drag" testId="inner-no-drag"
                  box width=50 height=20
                box width=60 height=20
        """)
        let (window, session, _) = try mount(plan: plan, overlay: false)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)

        let y = drawnCenter(try node("outer", in: session)).y
        XCTAssertTrue(settleMovingRegion(window, at: NSPoint(x: 210, y: y), moves: false), "outer left no-drag wing")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 260, y: y)), "nested drag left zone moves window")
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 305, y: y)), "inner no-drag grandchild excluded again")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 355, y: y)), "nested drag right zone moves window")
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: NSPoint(x: 410, y: y)), "outer right no-drag wing")
    }

    /// An embedded `ExactView` that moves inside its host window, leaves the title bar,
    /// or has its session destroyed keeps AppKit's moving region synchronized and leaves
    /// no stale cutout behind.
    func testEmbeddedViewMovesAndSessionDestroyCleanUpCutouts() throws {
        let plan = try Self.compile("""
        component App
          view
            main viewport-fit="cover" width="100%" height="100%"
              box position="absolute" top=6 left=60 width=60 height=20 app-region="no-drag" testId="embedded-box" background-color="-exact-fill"
        """)
        // Place ExactView at top-left (x=140, y=300..600 in a 600pt tall window).
        let (window, session, view) = try mount(plan: plan, overlay: false, embeddedFrame: NSRect(x: 140, y: 300, width: 300, height: 300))
        defer { window.close(); if session.state != .destroyed { session.destroy() } }
        try ensureMovingRegion(window)

        let box = try node("embedded-box", in: session)
        let first = drawnCenter(box)
        XCTAssertGreaterThan(first.y, window.contentLayoutRect.maxY)
        XCTAssertTrue(settleMovingRegion(window, at: first, moves: false), "embedded view under title bar creates cutout")

        // Move the embedded ExactView 150pt right.
        view.setFrameOrigin(NSPoint(x: 290, y: 300))
        let second = NSPoint(x: first.x + 150, y: first.y)
        XCTAssertTrue(settleMovingRegion(window, at: first, moves: true), "old embedded position returns to moving region")
        XCTAssertTrue(settleMovingRegion(window, at: second, moves: false), "new embedded position leaves moving region")

        // Move the embedded ExactView down below the title bar.
        view.setFrameOrigin(NSPoint(x: 290, y: 100))
        XCTAssertTrue(settleMovingRegion(window, at: second, moves: true), "embedded view moved below title bar drops cutout")

        // Move back into the title bar, then destroy the session while the host window stays open.
        view.setFrameOrigin(NSPoint(x: 290, y: 300))
        XCTAssertTrue(settleMovingRegion(window, at: second, moves: false))
        session.destroy()
        XCTAssertTrue(settleMovingRegion(window, at: second, moves: true), "session.destroy removes cutouts from open window")
        XCTAssertFalse(view.subviews.contains { $0 is TitleBarNoDragHost }, "host view removed on destroy")
    }

    /// Moving an ancestor wrapper of an embedded `ExactView` (without changing
    /// `ExactView`'s own frame), dynamically toggling `app-region`, and
    /// `-exact-hit-slop` on a `no-drag` box all keep AppKit's moving region in sync.
    func testAncestorWrapperMoveDynamicAppRegionAndHitSlop() throws {
        let plan = try Self.compile("""
        component App
          state region = "no-drag"
          action toDrag
            region = "drag"
          action toNoDrag
            region = "no-drag"
          view
            main viewport-fit="cover" width="100%" height="100%"
              box position="absolute" top=6 left=40 width=40 height=20 app-region=region -exact-hit-slop-right=24 testId="slopped" background-color="-exact-fill"
              row margin-top=140 gap=8
                button press=toDrag testId="btn-drag"
                  text "Drag"
                button press=toNoDrag testId="btn-nodrag"
                  text "NoDrag"
        """)
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "title-bar-wrapper")
        let window = ExactDrivenWindow(contentRect: NSRect(x: 100, y: 100, width: 900, height: 600),
                                       styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                                       backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 900, height: 600))
        let wrapper = NSView(frame: NSRect(x: 160, y: 300, width: 320, height: 300))
        let view = ExactView(session: session)
        view.frame = NSRect(x: 0, y: 0, width: 320, height: 300)
        wrapper.addSubview(view)
        content.addSubview(wrapper)
        window.contentView = content
        defer { window.close(); session.destroy() }
        XCTAssertNil(session.boot(plan: plan, size: view.frame.size).error)
        window.orderFront(nil)
        view.layoutSubtreeIfNeeded()
        view.syncInsets()
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        try ensureMovingRegion(window)

        let box = try node("slopped", in: session)
        let centerPt = drawnCenter(box)
        let slopPt = NSPoint(x: centerPt.x + 32, y: centerPt.y) // inside +24 right slop (box half-width 20 + 12)
        let pastSlopPt = NSPoint(x: centerPt.x + 56, y: centerPt.y)
        XCTAssertTrue(settleMovingRegion(window, at: centerPt, moves: false))
        XCTAssertFalse(TitleBarAreaMac.windowServerMoves(window, at: slopPt), "hit-slop extension is also excluded")
        XCTAssertTrue(TitleBarAreaMac.windowServerMoves(window, at: pastSlopPt), "past hit-slop stays draggable")

        // Move the ancestor wrapper without changing ExactView's frame.
        wrapper.setFrameOrigin(NSPoint(x: 320, y: 300))
        let movedCenter = NSPoint(x: centerPt.x + 160, y: centerPt.y)
        XCTAssertTrue(settleMovingRegion(window, at: centerPt, moves: true), "old wrapper spot returns to moving region")
        XCTAssertTrue(settleMovingRegion(window, at: movedCenter, moves: false), "new wrapper spot gets cutout")

        // Dynamically switch `app-region` from `no-drag` to `drag` and back.
        try tap("btn-drag", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: movedCenter, moves: true), "switching to drag restores moving region")
        try tap("btn-nodrag", in: session)
        XCTAssertTrue(settleMovingRegion(window, at: movedCenter, moves: false), "switching back to no-drag restores cutout")
    }

    /// Cutout controls stay invisible to hit-testing, Tab focus (`KeyViewLoop`),
    /// accessibility (`accessibilityChildren`), and `layout agree`.
    func testCutoutsAreInvisibleToHitTestingFocusAccessibilityAndLayoutAgree() throws {
        let plan = try Self.compile("""
        component App
          state clicks = 0
          action hit
            clicks = clicks + 1
          view
            main viewport-fit="cover" width="100%" height="100%" display="flex" flex-direction="column"
              row margin-left="env(titlebar-area-x, 0px)" height="env(titlebar-area-height, 52px)" align-items="center" gap=12
                box app-region="no-drag" press=hit testId="no-drag-btn" width=60 height=20 background-color="-exact-fill"
              button press=hit testId="after"
                text "After"
        """)
        for overlay in [false, true] {
            let (window, session, view) = try mount(plan: plan, overlay: overlay)
            defer { window.close(); session.destroy() }
            try ensureMovingRegion(window)

            let target = try node("no-drag-btn", in: session)
            let p = drawnCenter(target)
            XCTAssertTrue(settleMovingRegion(window, at: p, moves: false))

            // 1. Cutout host is mounted, and every cutout control refuses key view and hit testing.
            let host = try XCTUnwrap(view.subviews.first { $0 is TitleBarNoDragHost })
            XCTAssertFalse(host.subviews.isEmpty)
            for sub in host.subviews {
                XCTAssertFalse(sub.canBecomeKeyView)
                XCTAssertNil(sub.hitTest(NSPoint(x: sub.frame.midX, y: sub.frame.midY)))
                XCTAssertFalse(sub.isAccessibilityElement())
            }

            // 2. Window hit test reaches the page node, never the cutout.
            let frame = try XCTUnwrap(window.contentView?.superview)
            let hit = try XCTUnwrap(frame.hitTest(p))
            XCTAssertTrue(hit === target || hit.isDescendant(of: target), "overlay \(overlay): hit \(hit)")

            // 3. Key-view loop never includes the cutout host or any cutout control.
            session.presenter.syncKeyViewLoop()
            var seen = Set<ObjectIdentifier>()
            var cur: NSView? = session.presenter.viewport.nextKeyView
            while let v = cur, seen.insert(ObjectIdentifier(v)).inserted {
                XCTAssertFalse(v === host || v.isDescendant(of: host), "Tab loop reached cutout \(v)")
                cur = v.nextKeyView
            }

            // 4. Accessibility children never expose the cutout host or its controls.
            func hasCutout(_ element: Any) -> Bool {
                if let v = element as? NSView, v === host || v.isDescendant(of: host) { return true }
                if let kids = (element as? NSView)?.accessibilityChildren() ?? (element as? NSAccessibilityElement)?.accessibilityChildren() {
                    return kids.contains(where: hasCutout)
                }
                return false
            }
            XCTAssertFalse((view.accessibilityChildren() ?? []).contains(where: hasCutout))
            XCTAssertFalse((window.accessibilityChildren() ?? []).contains(where: hasCutout))

            // 5. `layout agree` accounts for `TitleBarNoDragHost` with zero strays/disagreements.
            let agree = session.agentInstance.agreement(limit: 50)
            let report = try XCTUnwrap(agree["agreement"] as? [String: Any], "\(agree)")
            let disagreements = report["disagreements"] as? [[String: Any]] ?? []
            XCTAssertTrue(disagreements.isEmpty, "overlay \(overlay): \(disagreements)")
        }
    }

    /// A layout pass lays out every node it resizes, and each tells the regions that something may
    /// have moved. The cutouts are reckoned once for the pass, not once for each node: counted by
    /// the window's `contentLayoutRect`, which a reckoning reads once. Two hundred rows and a
    /// header laid out again, and the cutout stays over the `no-drag` box.
    func testALayoutPassReckonsTheCutoutsOnce() throws {
        final class CountingWindow: ExactDrivenWindow {
            var layoutRectReads = 0
            override var contentLayoutRect: NSRect { layoutRectReads += 1; return super.contentLayoutRect }
        }
        let plan = try Self.compile("""
        component App
          view
            main viewport-fit="cover" width="100%" height="100%" display="flex" flex-direction="column"
              row height=52 align-items="center" padding-left=80 app-region="drag"
                box app-region="no-drag" testId="no-drag" width=60 height=20 background-color="-exact-fill"
              scroll flex=1 min-height=0
                for i in range(200) key=i
                  row height=20 gap=4
                    box width=12 height=12
                    text `Row ${i}`
        """)
        _ = NSApplication.shared
        let counting = CountingWindow(contentRect: NSRect(x: 100, y: 100, width: 900, height: 600),
                                      styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                                      backing: .buffered, defer: false)
        let (window, session, view) = try mount(plan: plan, window: counting)
        defer { window.close(); session.destroy() }
        try ensureMovingRegion(window)
        let target = drawnCenter(try node("no-drag", in: session))
        XCTAssertTrue(settleMovingRegion(window, at: target, moves: false), "no-drag box excluded")

        let nodes = Array(session.presenter.views.values)
        XCTAssertGreaterThan(nodes.count, 400)
        for node in nodes { node.needsLayout = true }
        counting.layoutRectReads = 0
        view.layoutSubtreeIfNeeded()
        waitForMainQueue()
        XCTAssertLessThanOrEqual(counting.layoutRectReads, 1, "\(nodes.count) nodes laid out")
        XCTAssertTrue(settleMovingRegion(window, at: target, moves: false), "no-drag box still excluded")
    }
}
#endif
