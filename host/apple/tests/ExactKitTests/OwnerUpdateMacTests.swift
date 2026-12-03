// LLP 1123 D2 on AppKit: an owner's update sampled from its container view as AppKit lays it out, its band, Exact's
// contributions, its chain and relations, its margins, its map into its window and its configuration, which the
// kernel decodes.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class OwnerUpdateMacTests: XCTestCase {
    private var windows: [NSWindow] = []
    private var session: ExactSession?

    override func tearDown() {
        session?.destroy(); session = nil
        windows.forEach { $0.close() }; windows = []
        super.tearDown()
    }

    private func plan(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        compiler.standardError = FileHandle.nullDevice
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    /// A session whose pane is shown as an owner in a container filling a full-size-content window, sampling owners, under
    /// the owner layout where `ownerLayout`.
    private static let paneText = "component App\n  view\n    column\n      column testId=\"pane\"\n        text \"Pane\"\n"
    private func owner(ownerLayout: Bool = false, source: String = paneText) throws -> (ExactSession, NodeView, BlockView, NSWindow) {
        _ = NSApplication.shared
        let s = ExactApp.shared.makeSession(label: "owner-update-mac", ownerLayout: ownerLayout)
        session = s
        // The pane lies in the page's root, as a split's pane does: a root is laid out in its offer, never in a block
        XCTAssertNil(s.boot(plan: try plan(source), size: CGSize(width: 600, height: 400)).error)
        let p = s.presenter
        let node = try XCTUnwrap(p.views.values.first { $0.props["testId"] == "pane" })
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        windows.append(window)
        let content = try XCTUnwrap(window.contentView)
        let container = BlockView(frame: content.bounds)
        container.autoresizingMask = [.width, .height]
        content.addSubview(container)
        window.orderFront(nil)
        if !ownerLayout { p.blocks.samplesOwners = true }
        p.blocks.show(node, in: container, block: .size(container.bounds.size))
        return (s, node, container, window)
    }

    /// Under the owner layout an owner's update goes with its block (LLP 1123 D2), so its content root clears the band it
    /// carries and its first box lies below the title bar its full-size content view spans, and no cover pads it (D3);
    /// without the owner layout a cover pads it to the same place.
    func testUnderTheOwnerLayoutAnOwnersUpdateGoesWithItsBlockAndNoCoverPadsIt() throws {
        for on in [true, false] {
            let (s, node, container, window) = try owner(ownerLayout: on)
            let safe = container.safeAreaInsets.top
            XCTAssertGreaterThan(safe, 0, "under the title bar")
            let text = try XCTUnwrap(node.subviews.compactMap { $0 as? NodeView }.first)
            let top = { text.convert(text.laidOutBox, to: container).minY }
            let deadline = Date().addingTimeInterval(5)
            while abs(top() - safe) > 0.5, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
            XCTAssertEqual(top(), safe, accuracy: 0.5, "owner layout \(on): the first box lies below the title bar")
            XCTAssertEqual(s.presenter.covers.delivered[node.id] != nil, !on, "owner layout \(on): a cover pads it only without the owner layout")
            if on { XCTAssertTrue(s.presenter.blocks.pending.isEmpty, "its update went with its block") }
            s.destroy(); session = nil
            window.close(); windows.removeAll()
        }
    }

    /// Under the owner layout a pane's scroller at its top reaches under the title bar, and D14's writer puts its content
    /// back below the bar from the kernel's terms: its scroll view runs to its container's top, AppKit's adjustment off,
    /// its top content inset the band (LLP 1123 D13, D14).
    func testUnderTheOwnerLayoutAPanesScrollerReachesUnderTheTitleBarAndIsWritten() throws {
        let source = "component App\n  view\n    column\n      column testId=\"pane\" height=\"100%\"\n        scroll testId=\"list\" flex=1 min-height=0\n          column height=1000\n"
        let (s, _, container, _) = try owner(ownerLayout: true, source: source)
        let list = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "list" }), sv = try XCTUnwrap(list.scroll)
        let safe = container.safeAreaInsets.top
        XCTAssertGreaterThan(safe, 0, "under the title bar")
        let deadline = Date().addingTimeInterval(5)
        while ScrollInsetsMac.claim(of: sv) == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        let claim = try XCTUnwrap(ScrollInsetsMac.claim(of: sv), "the writer holds it")
        XCTAssertTrue(sv.writerHolds)
        XCTAssertTrue(NSEdgeInsetsEqual(claim.scrollers, NSEdgeInsetsZero),
                      "the claim finds the zero scroller insets it was made with: no chrome writer changed them first")
        XCTAssertEqual(sv.convert(sv.bounds, to: container).minY, 0, accuracy: 0.5, "it reaches the container's top")
        XCTAssertEqual(list.convert(list.bounds, to: container).minY, safe, accuracy: 0.5, "its box lies below the title bar")
        XCTAssertFalse(sv.automaticallyAdjustsContentInsets)
        XCTAssertEqual(sv.contentInsets.top, safe, accuracy: 0.5, "its content starts below the bar")
    }

    /// Under the owner layout a box scroller is held by D14's writer from creation and after release, rewrites when
    /// its authored scroll-inset rows change without new kernel terms, and rewrites against its container's new safe
    /// area when window chrome (a toolbar) grows at the same window size (LLP 1123 D14).
    func testUnderTheOwnerLayoutAScrollerIsHeldFromCreationAndRewrittenOnStyleAndChromeChanges() throws {
        let source = """
            component App
              state bumped = false
              action bump
                bumped = true
              view
                column
                  column testId="pane" -exact-safe-area-ignore="container" height="100%"
                    scroll testId="list" -exact-scroll-content-inset=(bumped ? "18 0 0 0" : "0 0 0 0") flex=1 min-height=0
                      button press=bump testId="bump" height=40
                        text "Bump"
                      column height=1000
            """
        let (s, _, container, window) = try owner(ownerLayout: true, source: source)
        let list = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "list" })
        let sv = try XCTUnwrap(list.scroll)
        let safe = container.safeAreaInsets.top
        XCTAssertGreaterThan(safe, 0, "under the title bar")
        XCTAssertTrue(sv.writerHolds, "held from creation under the owner layout")
        let deadline = Date().addingTimeInterval(5)
        while ScrollInsetsMac.claim(of: sv) == nil, Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        let claim = try XCTUnwrap(ScrollInsetsMac.claim(of: sv))
        XCTAssertTrue(NSEdgeInsetsEqual(claim.scrollers, NSEdgeInsetsZero), "creation baseline kept untouched")
        XCTAssertEqual(sv.contentInsets.top, safe, accuracy: 0.5)

        // Changing an authored scroll-inset row rewrites the scroller without new kernel terms.
        let bump = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "bump" })
        s.presenter.press(bump.id)
        let rowDeadline = Date().addingTimeInterval(5)
        while abs(sv.contentInsets.top - (safe + 18)) > 0.5, Date() < rowDeadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertEqual(sv.contentInsets.top, safe + 18, accuracy: 0.5, "authored row change rewrites the scroller")

        // Showing a toolbar grows the container's safe area while the pane ignores the band (terms stay unchanged).
        window.toolbar = NSToolbar(identifier: "mac-writer-claim")
        window.toolbar?.isVisible = true
        window.contentView?.layoutSubtreeIfNeeded()
        let taller = container.safeAreaInsets.top
        XCTAssertGreaterThan(taller, safe, "toolbar deepens the band")
        let chromeDeadline = Date().addingTimeInterval(5)
        while abs(sv.contentInsets.top - (taller + 18)) > 0.5, Date() < chromeDeadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertEqual(sv.contentInsets.top, taller + 18, accuracy: 0.5, "chrome change rewrites against the new band")

        // Releasing the claim restores the zero creation baseline, and writerHolds keeps legacy chrome writers off.
        ScrollInsetsMac.release(sv)
        XCTAssertTrue(sv.writerHolds, "remains held after release under the owner layout")
        sv.tile()
        XCTAssertTrue(NSEdgeInsetsEqual(sv.scrollerInsets, NSEdgeInsetsZero), "legacy chrome writer leaves it after release")
    }

    /// Under the owner layout a box scroller is held before it enters a window (with no claim yet), writes on window
    /// entry via `viewDidMoveToWindow` alone (without `blocks.show`), keeps bordered `clipInsets` clearance, rewrites
    /// when an ancestor shifts its band or when its block is released back to the session view, skips unchanged
    /// scrollers so a resting offset is not jumped, clears stale `reach` when `overflow` becomes visible,
    /// forgets active terms on destroy, and leaves `ownerLayout == false` legacy chrome writing untouched (LLP 1123 D14).
    func testUnderTheOwnerLayoutWriterHoldCoversWindowEntryMovesReleaseWithdrawalAndLegacyMode() throws {
        _ = NSApplication.shared
        // 1. Creation hold before window mount + isolated `viewDidMoveToWindow` + `ExactView.syncInsets` + unchanged rewrite.
        let src1 = """
            component App
              state pushed = false
              state plain = false
              state gone = false
              action pushDown
                pushed = true
              action makePlain
                plain = !plain
              action dropList
                gone = true
              view
                column
                  column height=(pushed ? 80 : 0)
                  if !gone
                    scroll testId="list" overflow=(plain ? "visible" : "scroll") scrollFollowEnd=true border="6px solid #333" height=300
                      column height=1200
                  button press=pushDown testId="push" height=20
                    text "Push"
                  button press=makePlain testId="plain" height=20
                    text "Plain"
                  button press=dropList testId="drop" height=20
                    text "Drop"
            """
        let s = ExactApp.shared.makeSession(label: "mac-writer-hold-isolated", ownerLayout: true)
        session = s
        XCTAssertNil(s.boot(plan: try plan(src1), size: CGSize(width: 600, height: 400)).error)
        let list = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "list" })
        let sv = try XCTUnwrap(list.scroll)
        // Before mounting into any window: held from creation with no claim yet.
        XCTAssertNil(sv.window)
        XCTAssertNil(ScrollInsetsMac.claim(of: sv), "not claimed before window entry")
        XCTAssertTrue(sv.writerHolds, "held from creation even before claim or window")
        sv.tile()
        XCTAssertTrue(NSEdgeInsetsEqual(sv.scrollerInsets, NSEdgeInsetsZero), "legacy chrome writer skipped before window")

        // Mount ExactView directly into a window (no `blocks.show`): `viewDidMoveToWindow` + `ExactView.syncInsets` claim it.
        let view = ExactView(session: s)
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        windows.append(window)
        window.contentView = view
        window.orderFront(nil)
        view.layoutSubtreeIfNeeded()
        let deadline1 = Date().addingTimeInterval(5)
        while ScrollInsetsMac.claim(of: sv) == nil, Date() < deadline1 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        let claim = try XCTUnwrap(ScrollInsetsMac.claim(of: sv), "claimed upon entering window")
        XCTAssertTrue(claim.owner === view)
        let safe = view.safeAreaInsets.top
        XCTAssertGreaterThan(safe, 0)
        XCTAssertEqual(sv.contentInsets.top, safe, accuracy: 0.5)
        // Bordered scroller preserves `clipInsets` floor (6pt border) on indicator edges.
        XCTAssertGreaterThanOrEqual(sv.contentInsets.right + sv.scrollerInsets.right, 6 - 0.5, "bordered scroller clears padding mask")

        // Resting 0.75pt short of `end` on a `scrollFollowEnd` scroller is NOT jumped by unchanged `rewriteAll` / `rewrite`.
        let docHeight = sv.documentView?.frame.height ?? 0
        let endY = max(-sv.contentInsets.top, docHeight + sv.contentInsets.bottom - sv.contentView.bounds.height)
        let nearEnd = NSPoint(x: 0, y: endY - 0.75)
        sv.contentView.scroll(to: nearEnd)
        XCTAssertEqual(sv.contentView.bounds.origin.y, nearEnd.y, accuracy: 0.05)
        s.presenter.ownerTerms.rewriteAll()
        ScrollInsetsMac.rewrite(sv)
        XCTAssertEqual(sv.contentView.bounds.origin.y, nearEnd.y, accuracy: 0.05, "unchanged rewriteAll/rewrite must not jump offset")

        // Moving an ancestor frame pushes `list` below the title bar: `writeScrollers(geometryChanged:)` clears band to 0.
        let push = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "push" })
        s.presenter.press(push.id)
        let deadline2 = Date().addingTimeInterval(5)
        while abs(sv.contentInsets.top) > 0.5, Date() < deadline2 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertEqual(sv.contentInsets.top, 0, accuracy: 0.5, "ancestor frame shift rewrites band to 0")

        // Changing overflow to visible withdraws scrollTerms and clears non-zero stale reach on the non-scrolling NodeView.
        list.setReach(NSEdgeInsets(top: 12, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(list.reach.top, 12, accuracy: 0.01, "precondition: non-zero reach before withdrawal")
        let plain = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "plain" })
        s.presenter.press(plain.id)
        let deadline3 = Date().addingTimeInterval(5)
        while s.presenter.ownerTerms.terms[list.id] != nil || list.scroll != nil, Date() < deadline3 {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertNil(list.scroll)
        XCTAssertNil(s.presenter.ownerTerms.terms[list.id])
        XCTAssertTrue(NSEdgeInsetsEqual(list.reach, NSEdgeInsetsZero), "stale reach cleared after overflow: visible")

        // Restoring overflow: scroll re-registers active terms, then destroying the node forgets them immediately.
        s.presenter.press(plain.id)
        let deadline3b = Date().addingTimeInterval(5)
        while s.presenter.ownerTerms.terms[list.id] == nil, Date() < deadline3b {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02))
        }
        XCTAssertNotNil(s.presenter.ownerTerms.terms[list.id], "precondition: active terms before destroy")
        let drop = try XCTUnwrap(s.presenter.views.values.first { $0.props["testId"] == "drop" })
        s.presenter.press(drop.id)
        let deadline4 = Date().addingTimeInterval(5)
        while s.presenter.views[list.id] != nil, Date() < deadline4 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertNil(s.presenter.ownerTerms.terms[list.id])

        // 2. BlockHost.release reparents a claimed scroller back to ExactView and updates claim.owner.
        s.destroy(); session = nil
        window.close(); windows.removeAll()
        let src2 = "component App\n  view\n    column\n      column testId=\"pane\" height=\"100%\"\n        scroll testId=\"list\" flex=1 min-height=0\n          column height=1000\n"
        let (s2, pane2, block2, win2) = try owner(ownerLayout: true, source: src2)
        let list2 = try XCTUnwrap(s2.presenter.views.values.first { $0.props["testId"] == "list" })
        let sv2 = try XCTUnwrap(list2.scroll)
        let d5 = Date().addingTimeInterval(5)
        while ScrollInsetsMac.claim(of: sv2) == nil, Date() < d5 { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(ScrollInsetsMac.claim(of: sv2)?.owner === block2)
        let hostWin = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable, .fullSizeContentView],
                               backing: .buffered, defer: false)
        hostWin.isReleasedWhenClosed = false
        windows.append(hostWin)
        let hostView = ExactView(session: s2)
        hostWin.contentView = hostView
        hostWin.orderFront(nil)
        hostView.layoutSubtreeIfNeeded()
        s2.presenter.blocks.release(pane2)
        XCTAssertTrue(ScrollInsetsMac.claim(of: sv2)?.owner === hostView, "release rewrites claim owner to ExactView")
        s2.destroy(); session = nil
        win2.close(); hostWin.close(); windows.removeAll()

        // 3. Legacy `ownerLayout: false` leaves writerHolds false before claim and after release.
        let s3 = ExactApp.shared.makeSession(label: "mac-legacy-hold", ownerLayout: false)
        session = s3
        XCTAssertNil(s3.boot(plan: try plan(src2), size: CGSize(width: 600, height: 400)).error)
        let list3 = try XCTUnwrap(s3.presenter.views.values.first { $0.props["testId"] == "list" })
        let sv3 = try XCTUnwrap(list3.scroll)
        XCTAssertFalse(sv3.writerHolds, "legacy mode does not hold before claim")
    }

    /// The session's update on AppKit (LLP 1123 D2): its band is the session view's safe area, the title bar over a
    /// full-size content view, which the page's viewport fills; it has no margins, since AppKit fits no page inside the
    /// safe area (D13, D17), no keyboard, and the view among its relations; the kernel takes it.
    func testTheSessionsUpdateIsTheSessionViewsSafeArea() throws {
        _ = NSApplication.shared
        let s = ExactApp.shared.makeSession(label: "session-update-mac", ownerLayout: true)
        session = s
        XCTAssertNil(s.boot(plan: try plan("component App\n  view\n    column\n      text \"Page\"\n"), size: CGSize(width: 600, height: 400)).error)
        let view = ExactView(session: s)
        let window = NSWindow(contentRect: NSRect(x: 100, y: 100, width: 600, height: 400), styleMask: [.titled, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        windows.append(window)
        window.contentView = view
        window.orderFront(nil)
        view.layoutSubtreeIfNeeded()
        let update = s.presenter.sessionUpdate(of: view)
        XCTAssertGreaterThan(view.safeAreaInsets.top, 0, "under the title bar")
        XCTAssertEqual(update.band.top, view.safeAreaInsets.top / s.presenter.viewport.magnification, accuracy: 0.01)
        XCTAssertEqual(update.margins, .zero)
        XCTAssertEqual(update.keyboard, .unreported)
        XCTAssertNil(update.keyboardPolicy)
        XCTAssertTrue(update.relations.contains { $0.relation == OwnerUpdateMac.Relation.session && $0.target.id == TargetIds.id(of: view) })
        XCTAssertNotNil(update.configuration)
        XCTAssertNil(s.runtime.ownerReports(session: update.encode()).error)
    }

    func testAnOwnersUpdateIsItsContainersBandMapAndConfiguration() throws {
        let (s, node, container, window) = try owner()
        let blocks = s.presenter.blocks
        let update = try XCTUnwrap(blocks.toldUpdates[node.id], "sampled as it is shown")
        XCTAssertEqual(update.band, OwnerUpdateMac.edges(container.safeAreaInsets))
        XCTAssertGreaterThan(update.band?.top ?? 0, 0, "under the title bar its full-size content spans")
        let map = try XCTUnwrap(update.windowMap)
        XCTAssertEqual([map.tx, map.ty, map.a, map.d], [0, 0, 1, 1], "the container's origin at the window's top left, y down")
        XCTAssertNotNil(update.configuration)
        XCTAssertEqual(update.keyboard, .unreported, "AppKit has no software keyboard")
        // AppKit's margins: the container's, and a plain view's those less its safe area; no minimum or readable width
        let margins = try XCTUnwrap(update.margins)
        let native = LayoutRegionsMac.margins(of: container), safe = container.safeAreaInsets
        XCTAssertEqual([margins.root.top, margins.root.right, margins.root.bottom, margins.root.left], native)
        XCTAssertEqual([margins.plain.top, margins.plain.right, margins.plain.bottom, margins.plain.left],
                       [native[0] - safe.top, native[1] - safe.right, native[2] - safe.bottom, native[3] - safe.left])
        XCTAssertGreaterThan(margins.root.top, update.band?.top ?? 0, "from the safe area under the title bar")
        XCTAssertNil(margins.minimum)
        XCTAssertNil(margins.readableWidth)
        // The screen's auxiliary areas in the owner's space, empty where the screen has no camera housing
        let screen = try XCTUnwrap(window.screen), chrome = try XCTUnwrap(update.chrome)
        XCTAssertNil(chrome.verticalBarEdge)
        XCTAssertNil(chrome.sidebarAvailable)
        if let area = screen.auxiliaryTopLeftArea {
            let local = container.convert(window.convertFromScreen(area), from: nil)
            XCTAssertEqual(chrome.auxiliaryTopLeft, local, "beside the housing, in the owner's space")
        } else {
            XCTAssertEqual(chrome.auxiliaryTopLeft, .zero, "none on this screen")
        }
        XCTAssertEqual(chrome.auxiliaryTopRight, screen.auxiliaryTopRightArea == nil ? .zero : chrome.auxiliaryTopRight)
        _ = blocks.takeUpdates()
        // A toolbar shown at the same size moves the band and the configuration, sampled in the container's layout
        window.toolbar = NSToolbar(identifier: "owner-update")
        window.toolbar?.isVisible = true
        window.contentView?.layoutSubtreeIfNeeded()
        let shown = try XCTUnwrap(blocks.pending[node.id], "a new sample at the same size")
        XCTAssertEqual(shown.band, OwnerUpdateMac.edges(container.safeAreaInsets))
        XCTAssertGreaterThan(shown.band?.top ?? 0, update.band?.top ?? 0, "the toolbar's depth")
        XCTAssertNotEqual(shown.configuration, update.configuration)
        _ = blocks.takeUpdates()
        // Exact's contribution to the container, with its effect, AppKit's addition
        ContributionsMac.of(container).write(.init(node: node.id, operation: .additionalInsets), NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 20))
        window.contentView?.layoutSubtreeIfNeeded()
        let added = try XCTUnwrap(blocks.pending[node.id])
        XCTAssertEqual(added.contributions, [.init(node: node.id, operation: ContributionOperation.additionalInsets.rawValue, effect: .init(top: 0, right: 20, bottom: 0, left: 0))])
        XCTAssertEqual(added.band?.right ?? 0, (shown.band?.right ?? 0) + 20, accuracy: 0.5)
        XCTAssertEqual(LayoutRegionsMac.margins(of: container)[1], (shown.margins?.root.right ?? 0) + 20, accuracy: 0.5, "AppKit adds it to the margins")
        XCTAssertEqual(added.margins?.root, shown.margins?.root, "the root's margins less the contribution, as the band is")
        XCTAssertEqual(added.margins?.plain, shown.margins?.plain)
        // A negative contribution takes the safe area past zero, as AppKit adds it, and the margins less it are as before
        ContributionsMac.of(container).write(.init(node: node.id, operation: .additionalInsets), NSEdgeInsets(top: -100, left: 0, bottom: 0, right: 20))
        window.contentView?.layoutSubtreeIfNeeded()
        let negative = try XCTUnwrap(blocks.pending[node.id])
        XCTAssertEqual(negative.margins?.root, shown.margins?.root, "the root's, less the contributions")
        XCTAssertEqual(negative.margins?.plain, shown.margins?.plain, "a plain view's")
        // The kernel decodes it, and refuses a truncated one
        let encoded = added.encode()
        XCTAssertNil(s.runtime.ownerReports(updates: [(node.id, encoded)]).error)
        XCTAssertNotNil(s.runtime.ownerReports(updates: [(node.id, Data(encoded.prefix(encoded.count - 1)))]).error)
        // Released, its update goes
        blocks.release(node)
        XCTAssertNil(blocks.toldUpdates[node.id])
        XCTAssertNil(blocks.pending[node.id])
    }

    /// D9 on AppKit: a pane's chain is its container, the split item it is, and the split controller above, and its
    /// relations are the window's root, content view and content layout rectangle, and its screen.
    func testAPanesChainAndRelationsAreAppKits() throws {
        let (s, node, container, window) = try owner()
        container.removeFromSuperview()
        let split = NSSplitViewController(), pane = NSViewController(), other = NSViewController()
        pane.view = container
        other.view = NSView()
        split.addSplitViewItem(NSSplitViewItem(viewController: other))
        split.addSplitViewItem(NSSplitViewItem(viewController: pane))
        window.contentViewController = split
        window.setContentSize(NSSize(width: 600, height: 400))
        window.contentView?.layoutSubtreeIfNeeded()
        let update = OwnerUpdateMac.sample(container, session: s.view)
        XCTAssertEqual(update.chain.map(\.kinds), [OwnerUpdateMac.Kind.column, OwnerUpdateMac.Kind.split], "the item, then the split")
        XCTAssertEqual(update.chain.map(\.target.id), [TargetIds.id(of: container), TargetIds.id(of: split.view)])
        XCTAssertEqual(update.chain.first?.target.insets, OwnerUpdateMac.edges(container.safeAreaInsets))
        let relations = Dictionary(uniqueKeysWithValues: update.relations.map { ($0.relation, $0.target) })
        XCTAssertEqual(relations[OwnerUpdateMac.Relation.root]?.id, TargetIds.id(of: split.view), "the window's root controller")
        XCTAssertEqual(relations[OwnerUpdateMac.Relation.window]?.id, TargetIds.id(of: try XCTUnwrap(window.contentView)))
        let content = try XCTUnwrap(relations[OwnerUpdateMac.Relation.windowContent])
        XCTAssertEqual(content.insets?.top ?? 0, window.frame.height - window.contentLayoutRect.maxY, accuracy: 0.5, "the title bar's depth")
        XCTAssertGreaterThan(content.insets?.top ?? 0, 0)
        if let screen = window.screen {
            XCTAssertEqual(relations[OwnerUpdateMac.Relation.screen]?.insets, OwnerUpdateMac.edges(screen.safeAreaInsets))
        }
        XCTAssertNil(relations[OwnerUpdateMac.Relation.presenter], "no sheet's parent")
        XCTAssertNil(s.runtime.ownerReports(updates: [(node.id, update.encode())]).error, "the kernel takes AppKit's relations")
    }

    /// D9's registration on AppKit, as on UIKit: a name is refused when invalid or taken, freed when disposed of, and
    /// the kernel takes the registration.
    func testARegistrationOnAppKitIsUIKits() throws {
        let (s, _, _, window) = try owner()
        let (map, other) = (NSView(), NSView())
        window.contentView?.addSubview(map)
        XCTAssertThrowsError(try ExactNativeTarget.register(name: "Map", view: map, in: s)) {
            XCTAssertEqual($0 as? ExactNativeTarget.Refusal, .invalidName("Map"))
        }
        let held = try ExactNativeTarget.register(name: "map", view: map, in: s)
        XCTAssertThrowsError(try ExactNativeTarget.register(name: "map", view: other, in: s)) {
            XCTAssertEqual($0 as? ExactNativeTarget.Refusal, .taken("map"))
        }
        held.dispose()
        XCTAssertNoThrow(try ExactNativeTarget.register(name: "map", view: other, in: s))
        let record = ExactNativeTarget.encode(name: "pane", target: OwnerUpdateMac.target(map))
        XCTAssertNil(s.runtime.ownerReports(registrations: [record]).error)
        XCTAssertNotNil(s.runtime.ownerReports(registrations: [Data(record.prefix(record.count - 1))]).error)
    }
}
#endif
