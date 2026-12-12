#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

/// A list below the page's own title row (LLP 1039 D8, LLP 1123 D13): under `viewport-fit="cover"` the row fills the
/// title bar's band and the list starts at the band's inner side, so the list is no scroller at the window's top and
/// its scroll view stays in its box, under a bare title bar and under `window-controls-overlay`'s toolbar alike. A list
/// at the window's top still runs under the band and takes it as its content inset. The row's translucent hairline
/// along its bottom paints where it lies, and the row's white shows over the rest of the band.
final class TitleRowListMacTests: XCTestCase {
    private static let plans = [false: Result { try plan(header: false) }, true: Result { try plan(header: true) }]
    private static func plan(header: Bool) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let row = header ? """
              row testId="header" height="env(safe-area-inset-top)" flex-shrink=0 align-items="center" padding-left="env(titlebar-area-x, 0px)" background-color="#ffffff" position="relative"
                button app-region="no-drag" press=pressTab testId="tab"
                  text `tab ${tabs}`
                view testId="hairline" position="absolute" left=0 right=0 bottom=0 height=1 background-color="rgba(0, 0, 0, 0.06)" pointer-events="none"
        """ : ""
        let source = """
        component App
          state tabs = 0
          state rows = 0
          action pressTab
            tabs = tabs + 1
          action pressRow
            rows = rows + 1
          view
            main viewport-fit="cover" width="100%" height="100%" display="flex" flex-direction="column"
        \(row)
              column testId="list" flex=1 min-height=0 overflow-y="auto"
                button press=pressRow testId="row"
                  text `row ${rows}`
                box height=2000

        """
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"]))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        try compiler.run(); compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    /// The window ExactMac's `coverChrome` makes for `viewport-fit="cover"`, with `overlay`'s empty unified toolbar
    /// standing in the title bar, showing the plan; the caller closes it and destroys the session.
    private func mount(header: Bool, overlay: Bool) throws -> (NSWindow, ExactSession) {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "title-row-list")
        let window = ExactDrivenWindow(contentRect: NSRect(x: 100, y: 100, width: 900, height: 600),
                                       styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                                       backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.titlebarSeparatorStyle = .none
        if overlay {
            window.toolbar = NSToolbar(identifier: "title-row-list")
            window.toolbarStyle = .unified
        }
        let view = ExactView(session: session)
        view.controlsOverlay = overlay
        window.contentView = view
        XCTAssertNil(session.boot(plan: try XCTUnwrap(Self.plans[header]).get(), size: CGSize(width: 900, height: 600)).error)
        window.orderFront(nil)
        view.layoutSubtreeIfNeeded()
        view.syncInsets()
        waitForActivation(session)
        // The page is laid out under the band once the row fills it, or the list takes it as its inset
        let band = window.frame.height - window.contentLayoutRect.height
        waitFor("the layout under the band") {
            let node = { (id: String) in session.presenter.views.values.first { $0.props["testId"] == id } }
            if header { return abs((node("header")?.bounds.height ?? 0) - band) < 0.5 }
            return abs((node("list")?.scroll?.contentInsets.top ?? 0) - band) < 0.5
        }
        return (window, session)
    }

    private func node(_ id: String, in session: ExactSession) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == id }, id)
    }

    private func slot(_ name: String, in session: ExactSession) -> String {
        let json = try? JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any]
        return ((json?["slots"] as? [String: Any])?[name]).map { "\($0)" } ?? ""
    }

    /// The colour of `window`'s content at `point`, down from its top, as the bitmap's channels, 0 to 255.
    private func pixel(_ window: NSWindow, at point: NSPoint) throws -> [Int] {
        let content = try XCTUnwrap(window.contentView)
        let rep = try XCTUnwrap(content.bitmapImageRepForCachingDisplay(in: content.bounds))
        content.cacheDisplay(in: content.bounds, to: rep)
        let scale = CGFloat(rep.pixelsWide) / content.bounds.width
        let color = try XCTUnwrap(rep.colorAt(x: Int(point.x * scale), y: Int(point.y * scale)))
        return [color.redComponent, color.greenComponent, color.blueComponent].map { Int(($0 * 255).rounded()) }
    }

    /// CSS `scrollTop` of `scroll`: its clip view's offset from the top of its content inset.
    private func scrollTop(_ scroll: NSScrollView) -> CGFloat {
        scroll.contentView.bounds.origin.y + scroll.contentInsets.top
    }

    func testAListBelowTheTitleRowStaysInItsBoxAndTheRowTakesItsClicks() throws {
        for overlay in [false, true] {
            let (window, session) = try mount(header: true, overlay: overlay)
            defer { window.close(); session.destroy() }
            let header = try node("header", in: session), list = try node("list", in: session), tab = try node("tab", in: session)
            let scroll = try XCTUnwrap(list.scroll)
            let band = window.frame.height - window.contentLayoutRect.height
            XCTAssertEqual(header.bounds.height, band, accuracy: 0.5, "overlay \(overlay): the row fills the band")

            XCTAssertEqual(list.reach.top, 0, "overlay \(overlay): the list reaches nothing")
            XCTAssertEqual(scroll.frame, list.laidOutBox, "overlay \(overlay): its scroll view is its box")
            XCTAssertEqual(scroll.contentInsets.top, 0, "overlay \(overlay): no band lies over it")
            XCTAssertEqual(scroll.contentView.bounds.origin.y, 0, "overlay \(overlay): at rest at its top")
            XCTAssertEqual(scrollTop(scroll), 0, "overlay \(overlay)")

            // The window's own hit test, which routes a person's click, finds the tab in the row, and the agent's tap,
            // delivered through the application, presses it
            let middle = tab.convert(NSPoint(x: tab.bounds.midX, y: tab.bounds.midY), to: nil)
            let frame = try XCTUnwrap(window.contentView?.superview)
            let hit = try XCTUnwrap(frame.hitTest(middle))
            XCTAssertTrue(hit === tab || hit.isDescendant(of: tab), "overlay \(overlay): the window hits \(hit), not the tab")
            let reply = session.agentInstance.tap(["op": "tap", "id": Int(tab.id)])
            XCTAssertNil(reply["error"], "overlay \(overlay): \(reply)")
            XCTAssertEqual(slot("tabs", in: session), "1", "overlay \(overlay): the tap pressed the tab")
            XCTAssertEqual(slot("rows", in: session), "0", "overlay \(overlay)")
        }
    }

    func testTheRowsWhiteShowsInTheBandAndItsHairlineWhereItLies() throws {
        for overlay in [false, true] {
            let (window, session) = try mount(header: true, overlay: overlay)
            defer { window.close(); session.destroy() }
            let hairline = try node("hairline", in: session)
            let band = window.frame.height - window.contentLayoutRect.height
            XCTAssertEqual(hairline.reach.top, 0, "overlay \(overlay): the hairline reaches nothing")
            XCTAssertEqual(hairline.frame.height, 1, "overlay \(overlay)")
            XCTAssertEqual(try pixel(window, at: NSPoint(x: 600, y: band / 2)), [255, 255, 255], "overlay \(overlay): the row's white")
            let line = try pixel(window, at: NSPoint(x: 600, y: band - 0.5))
            XCTAssertTrue(line.allSatisfy { $0 < 250 }, "overlay \(overlay): the hairline, \(line)")
        }
    }

    func testAListAtTheWindowsTopRunsUnderTheBandAndTakesItAsItsInset() throws {
        for overlay in [false, true] {
            let (window, session) = try mount(header: false, overlay: overlay)
            defer { window.close(); session.destroy() }
            let list = try node("list", in: session)
            let scroll = try XCTUnwrap(list.scroll)
            let band = window.frame.height - window.contentLayoutRect.height
            XCTAssertGreaterThan(band, 0, "overlay \(overlay)")
            XCTAssertEqual(list.placedFrame.minY, 0, "overlay \(overlay): the list's box starts at the window's top")
            XCTAssertEqual(scroll.contentInsets.top, band, accuracy: 0.5, "overlay \(overlay): the band is its inset")
            XCTAssertEqual(scrollTop(scroll), 0, "overlay \(overlay)")
            let row = try node("row", in: session)
            XCTAssertEqual(row.convert(row.bounds, to: list).minY, band, accuracy: 0.5, "overlay \(overlay): its content starts below the band")
        }
    }
}
#endif
