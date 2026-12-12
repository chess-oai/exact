// @ref LLP 1021 D2 (#3150) — macOS popover literal block `anchor()` inset
// placement parity with Chromium 159 (`host/web/tests/fixtures/popover-anchor-inset.json`),
// inline word runs (plain, scrolled, multi-column), unanchored fallbacks, RTL
// static inline position, dual-inset stretched child layout, and source dismissal.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit

final class PopoverAnchorInsetMacTests: XCTestCase {
    private final class AnchorFixture {
        let session: ExactSession
        let window: NSWindow
        let view: ExactView
        var presenter: Presenter { session.presenter }

        init(plan: Data, size: CGSize) {
            _ = NSApplication.shared
            session = ExactApp.shared.makeSession(label: "anchor-\(UUID().uuidString.prefix(6))")
            XCTAssertNil(session.boot(plan: plan, size: size).error)
            window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled, .resizable], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false
            view = ExactView(session: session)
            view.frame = NSRect(origin: .zero, size: size)
            window.contentView = view
            window.orderFrontRegardless()
            window.layoutIfNeeded()
            settle()
        }

        func close() {
            presenter.reset()
            session.destroy()
            window.close()
        }

        func settle() {
            for _ in 0..<3 {
                presenter.settlePump()
                session.drainFill()
                RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.002))
            }
            window.layoutIfNeeded()
        }

        func node(_ id: String) throws -> NodeView {
            try XCTUnwrap(presenter.views.values.first { $0.props["testId"] == id }, id)
        }

        func press(_ id: String) throws {
            presenter.press(try node(id).id)
            settle()
        }
    }

    private var fixture: AnchorFixture?
    override func tearDown() { fixture?.close(); fixture = nil; super.tearDown() }

    private struct TableCase {
        let name: String
        let scrollY: CGFloat
        let viewportH: CGFloat
        let openRect: CGRect
        let afterRect: CGRect
    }

    private func loadTable() throws -> ([TableCase], [String: (open: CGRect, after: CGRect)]) {
        let jsonPath = ProcessInfo.processInfo.environment["EXACT_ANCHOR_INSET_JSON"]
            ?? #filePath.replacingOccurrences(of: "host/apple/tests/ExactKitTests/PopoverAnchorInsetMacTests.swift",
                                              with: "host/web/tests/fixtures/popover-anchor-inset.json")
        let data = try Data(contentsOf: URL(fileURLWithPath: jsonPath))
        let root = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let rect = { (arr: [Double]) -> CGRect in CGRect(x: arr[0], y: arr[1], width: arr[2], height: arr[3]) }
        let rawCases = try XCTUnwrap(root["cases"] as? [[Any]])
        let cases = try rawCases.map { row -> TableCase in
            let name = try XCTUnwrap(row[0] as? String)
            let scrollY = CGFloat((row[4] as? NSNumber)?.doubleValue ?? 0)
            let viewportH = CGFloat((row[5] as? NSNumber)?.doubleValue ?? 600)
            let open = rect((row[6] as? [NSNumber] ?? []).map(\.doubleValue))
            let after = rect((row[7] as? [NSNumber] ?? []).map(\.doubleValue))
            return TableCase(name: name, scrollY: scrollY, viewportH: viewportH, openRect: open, afterRect: after)
        }
        var outside: [String: (open: CGRect, after: CGRect)] = [:]
        for item in root["outsideForm"] as? [[String: Any]] ?? [] {
            if let name = item["name"] as? String,
               let o = item["openRect"] as? [NSNumber],
               let a = item["afterRect"] as? [NSNumber] {
                outside[name] = (rect(o.map(\.doubleValue)), rect(a.map(\.doubleValue)))
            }
        }
        return (cases, outside)
    }

    private func bootPlan(_ envKey: String, size: CGSize = CGSize(width: 400, height: 600)) throws -> AnchorFixture {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment[envKey], "xctest.mjs compiles \(envKey)")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        return AnchorFixture(plan: plan, size: size)
    }

    private func waitUntil(_ label: String, _ f: AnchorFixture, timeout: TimeInterval = 3, _ pred: () -> Bool) {
        let end = Date().addingTimeInterval(timeout)
        while !pred(), Date() < end { f.settle() }
        XCTAssertTrue(pred(), "timed out waiting for: \(label)")
    }

    private func rectInLayer(_ pop: NodeView, _ f: AnchorFixture) throws -> CGRect {
        let layer = try XCTUnwrap(f.presenter.menus.entries.first { $0.popover === pop }?.layer, "popover must stay painted in PopoverLayer")
        return pop.convert(pop.laidOutBox, to: layer)
    }

    private func assertRect(_ got: CGRect, _ want: CGRect, accuracy: CGFloat = 0.5, _ note: String) {
        XCTAssertEqual(got.minX, want.minX, accuracy: accuracy, "\(note): x got \(got) want \(want)")
        XCTAssertEqual(got.minY, want.minY, accuracy: accuracy, "\(note): y got \(got) want \(want)")
        XCTAssertEqual(got.width, want.width, accuracy: accuracy, "\(note): w got \(got) want \(want)")
        XCTAssertEqual(got.height, want.height, accuracy: accuracy, "\(note): h got \(got) want \(want)")
    }

    func testPlacementTableMatchesChromiumInProductionMode() throws {
        let (cases, outside) = try loadTable()
        let f = try bootPlan("EXACT_ANCHOR_INSET_TABLE_PLAN")
        fixture = f
        // Production presentation: anchor() cards stay painted in PopoverLayer, never NSPopover.
        f.presenter.menus.painted = false
        let page = try f.node("page")
        let scrollView = try XCTUnwrap(page.scroll)

        for (n, row) in cases.enumerated() {
            f.window.setContentSize(NSSize(width: 400, height: 600))
            f.view.frame = NSRect(origin: .zero, size: CGSize(width: 400, height: 600))
            f.view.layoutSubtreeIfNeeded()
            scrollView.contentView.setBoundsOrigin(.zero)
            scrollView.reflectScrolledClipView(scrollView.contentView)
            f.settle()

            let pop = try f.node("card-\(n)")
            try f.press("open-\(n)")
            waitUntil("open \(row.name)", f) { f.presenter.menus.isOpen(pop) && f.presenter.regionsUntold[pop.id] == nil }
            f.presenter.menus.layout(); f.settle()
            XCTAssertTrue(f.presenter.menus.windowed.isEmpty, "\(row.name) must not open as NSPopover")

            // `space.md` resolves to `grouped-row-inset`, which is 10 pt on macOS vs 16 pt on web/iOS.
            let macOverride: (open: CGRect, after: CGRect)? = row.name == "base-scale-insets"
                ? (CGRect(x: 10, y: 60, width: 380, height: 80), CGRect(x: 10, y: 60, width: 380, height: 80))
                : nil
            let wantOpen = macOverride?.open ?? outside[row.name]?.open ?? row.openRect
            let wantAfter = macOverride?.after ?? outside[row.name]?.after ?? row.afterRect
            let gotOpen = try rectInLayer(pop, f)
            assertRect(gotOpen, wantOpen, "\(row.name) open")

            if row.scrollY != 0 {
                scrollView.contentView.setBoundsOrigin(NSPoint(x: 0, y: row.scrollY))
                scrollView.reflectScrolledClipView(scrollView.contentView)
                f.presenter.scrolled(id: page.id)
                waitUntil("scroll \(row.name)", f) { f.presenter.regionsUntold[pop.id] == nil }
            }
            if row.viewportH != 600 {
                let nextSize = NSSize(width: 400, height: row.viewportH)
                f.window.setContentSize(nextSize)
                f.view.frame = NSRect(origin: .zero, size: nextSize)
                f.view.layoutSubtreeIfNeeded()
                f.settle(); f.presenter.menus.layout(); f.settle()
                waitUntil("resize \(row.name)", f) { f.presenter.regionsUntold[pop.id] == nil }
            }
            let gotAfter = try rectInLayer(pop, f)
            assertRect(gotAfter, wantAfter, "\(row.name) after")

            try f.press("close-\(n)")
            waitUntil("close \(row.name)", f) { !f.presenter.menus.isOpen(pop) }
        }
    }

    func testInlineSourcesUnanchoredDualLayoutAndLifecycle() throws {
        let f = try bootPlan("EXACT_ANCHOR_INSET_EXTRAS_PLAN")
        fixture = f
        f.presenter.menus.painted = false
        let p = f.presenter

        // 1. Unanchored fallback: no source, self-anchor, and display:none source -> [14, 0, 372, 80].
        let unanchored = try f.node("card-unanchored")
        try f.press("open-none")
        waitUntil("unanchored open", f) { p.menus.isOpen(unanchored) && p.regionsUntold[unanchored.id] == nil }
        assertRect(try rectInLayer(unanchored, f), CGRect(x: 14, y: 0, width: 372, height: 80), "no source")

        let selfCard = try f.node("card-self")
        try f.press("open-self")
        waitUntil("self-anchor open", f) { p.menus.isOpen(selfCard) && p.regionsUntold[selfCard.id] == nil }
        assertRect(try rectInLayer(selfCard, f), CGRect(x: 14, y: 0, width: 372, height: 80), "self source")

        // 2. display:none source opens unanchored, then tracks once revealed.
        let dispCard = try f.node("card-disp")
        try f.press("open-disp")
        waitUntil("disp open", f) { p.menus.isOpen(dispCard) && p.regionsUntold[dispCard.id] == nil }
        assertRect(try rectInLayer(dispCard, f), CGRect(x: 14, y: 0, width: 372, height: 80), "display:none at open")
        try f.press("reveal-disp")
        waitUntil("disp revealed", f) { (try? rectInLayer(dispCard, f).minY) ?? -1 > 200 }
        assertRect(try rectInLayer(dispCard, f), CGRect(x: 14, y: 280, width: 372, height: 80), "revealed source")

        // 3. Dual block insets stretch card and lay out child via BlockAxis::Inset.
        let dualCard = try f.node("card-dual"), dualFoot = try f.node("dual-foot")
        try f.press("open-dual")
        waitUntil("dual open", f) { p.menus.isOpen(dualCard) && p.regionsUntold[dualCard.id] == nil }
        f.settle()
        assertRect(try rectInLayer(dualCard, f), CGRect(x: 14, y: 290, width: 372, height: 296), "dual card")
        XCTAssertEqual(dualFoot.frame.minY, 272, accuracy: 1.0, "justify-content=flex-end child sits at stretched bottom")

        // 4. LTR document with direction=rtl on main keeps narrow uninset card at x=0.
        let narrow = try f.node("card-narrow")
        try f.press("open-narrow")
        waitUntil("narrow open", f) { p.menus.isOpen(narrow) && p.regionsUntold[narrow.id] == nil }
        assertRect(try rectInLayer(narrow, f), CGRect(x: 0, y: 290, width: 120, height: 40), "ltr doc rtl main")

        // 5. Inline word run (plain, scrolled container, multi-column), plus removal dismissal.
        let wordCard = try f.node("card-word")
        let wordRun = try XCTUnwrap(p.popoverSource(named: "w-word"))
        try f.press("open-word")
        waitUntil("word card open", f) { p.menus.isOpen(wordCard) && p.regionsUntold[wordCard.id] == nil }
        let wordLayer = try XCTUnwrap(p.menus.entries.first { $0.popover === wordCard }?.layer)
        let wordRect = try XCTUnwrap(p.anchorDrawnRect(wordRun.view, run: wordRun.run, in: wordLayer))
        assertRect(try rectInLayer(wordCard, f), CGRect(x: 14, y: wordRect.maxY, width: 372, height: 80), accuracy: 1.0, "plain inline word")
        try f.press("remove-word")
        waitUntil("word removed closes card", f) { !p.menus.isOpen(wordCard) }

        let paraScroll = try f.node("para-scroll"), sv = try XCTUnwrap(paraScroll.scroll)
        sv.contentView.setBoundsOrigin(NSPoint(x: 0, y: 220))
        sv.reflectScrolledClipView(sv.contentView)
        p.scrolled(id: paraScroll.id); f.settle()
        let scrollCard = try f.node("card-scrolled")
        let scrollWord = try XCTUnwrap(p.popoverSource(named: "w-scrolled"))
        try f.press("open-scrolled-word")
        waitUntil("scrolled word open", f) { p.menus.isOpen(scrollCard) && p.regionsUntold[scrollCard.id] == nil }
        let scrollLayer = try XCTUnwrap(p.menus.entries.first { $0.popover === scrollCard }?.layer)
        let scrollWordRect = try XCTUnwrap(p.anchorDrawnRect(scrollWord.view, run: scrollWord.run, in: scrollLayer))
        assertRect(try rectInLayer(scrollCard, f), CGRect(x: 14, y: scrollWordRect.maxY, width: 372, height: 80), accuracy: 1.0, "scrolled inline word")

        let colCard = try f.node("card-col")
        let colWord = try XCTUnwrap(p.popoverSource(named: "w-col2"))
        try f.press("open-col-word")
        waitUntil("col2 word open", f) { p.menus.isOpen(colCard) && p.regionsUntold[colCard.id] == nil }
        let colLayer = try XCTUnwrap(p.menus.entries.first { $0.popover === colCard }?.layer)
        let colWordRect = try XCTUnwrap(p.anchorDrawnRect(colWord.view, run: colWord.run, in: colLayer))
        XCTAssertGreaterThan(colWordRect.minX, 180, "w-col2 lies in second column")
        assertRect(try rectInLayer(colCard, f), CGRect(x: 14, y: colWordRect.maxY, width: 372, height: 80), accuracy: 1.0, "multi-column inline word")

        try f.press("close-all"); f.settle()

        // 6. Removing auto card's source closes it and fires toggle open>closed.
        let autoCard = try f.node("card-auto"), toggleNode = try f.node("toggles")
        try f.press("open-auto")
        waitUntil("auto open", f) {
            p.menus.isOpen(autoCard) && toggleNode.paragraphSpec().runs.map(\.text).joined().contains("closed>open")
        }
        try f.press("remove-live")
        waitUntil("removing source closes auto", f) { !p.menus.isOpen(autoCard) }
        waitUntil("toggle recorded", f) { toggleNode.paragraphSpec().runs.map(\.text).joined().contains("open>closed") }

        // 7. inert, visibility:hidden, display:none keep manual card open; leaving route closes it.
        let routedCard = try f.node("card-routed")
        try f.press("open-routed")
        waitUntil("routed open", f) { p.menus.isOpen(routedCard) }
        try f.press("make-inert"); f.settle()
        XCTAssertTrue(p.menus.isOpen(routedCard), "inert keeps anchored card open")
        try f.press("make-hidden"); f.settle()
        XCTAssertTrue(p.menus.isOpen(routedCard), "visibility:hidden keeps anchored card open")
        try f.press("make-none"); f.settle()
        XCTAssertTrue(p.menus.isOpen(routedCard), "display:none keeps anchored card open")
        try f.press("go-next")
        waitUntil("leaving route closes anchored card", f) { !p.menus.isOpen(routedCard) }
    }

    func testRtlDocumentPlacesUninsetCardAtRightEdge() throws {
        ExactSession.launchDirectionRTL = { true }
        defer { ExactSession.launchDirectionRTL = nil }
        let f = try bootPlan("EXACT_ANCHOR_INSET_RTL_PLAN")
        fixture = f
        f.presenter.menus.painted = false
        let narrow = try f.node("narrow")
        try f.press("open")
        waitUntil("rtl open", f) { f.presenter.menus.isOpen(narrow) && f.presenter.regionsUntold[narrow.id] == nil }
        assertRect(try rectInLayer(narrow, f), CGRect(x: 280, y: 100, width: 120, height: 40), "rtl document static inline start")
    }
}
#endif
