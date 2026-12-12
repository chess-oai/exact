// @ref LLP 1021 D2 (#3150) — iOS popover literal block `anchor()` inset
// placement parity with Chromium 159 (`host/web/tests/fixtures/popover-anchor-inset.json`),
// inline word runs (plain, scrolled, multi-column), unanchored fallbacks, RTL
// static inline position, dual-inset stretched child layout, and source dismissal.
#if os(iOS)
import XCTest
@testable import ExactKit
import UIKit

final class PopoverAnchorInsetIOSTests: XCTestCase {
    private var window: UIWindow?
    private var session: ExactSession?
    override func tearDown() {
        session?.destroy(); session = nil
        window?.isHidden = true; window = nil
        super.tearDown()
    }

    private struct TableCase {
        let name: String
        let scrollY: CGFloat
        let viewportH: CGFloat
        let openRect: CGRect
        let afterRect: CGRect
    }

    private func loadTable() throws -> ([TableCase], [String: (open: CGRect, after: CGRect)]) {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_ANCHOR_INSET_JSON"], "xctest.mjs exports EXACT_ANCHOR_INSET_JSON")
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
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

    private func booted(_ key: String, in scene: UIWindowScene, size: CGSize = CGSize(width: 400, height: 600)) throws -> (ExactSession, UIWindow, UIViewController, ExactView) {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment[key], "xctest.mjs compiles \(key)")
        let plan = try Data(contentsOf: URL(fileURLWithPath: path))
        let session = ExactApp.shared.makeSession(label: key.lowercased())
        self.session = session
        let view = ExactView(session: session), host = UIViewController()
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: size)
        window.rootViewController = host
        window.makeKeyAndVisible()
        waitFor("zero safe area") {
            let safe = window.safeAreaInsets
            host.additionalSafeAreaInsets = UIEdgeInsets(top: -safe.top, left: -safe.left, bottom: -safe.bottom, right: -safe.right)
            host.view.layoutIfNeeded()
            return host.view.safeAreaInsets == .zero
        }
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        waitForActivation(session)
        return (session, window, host, view)
    }

    private func node(_ p: Presenter, _ testId: String) throws -> NodeView {
        try XCTUnwrap(p.views.values.first { $0.props["testId"] == testId }, testId)
    }

    private func rectInLayer(_ pop: NodeView) throws -> CGRect {
        let layer = try XCTUnwrap(pop.superview as? PopoverLayer, "lifted into PopoverLayer")
        return pop.convert(pop.laidOutBox, to: layer)
    }

    private func assertRect(_ got: CGRect, _ want: CGRect, accuracy: CGFloat = 0.5, _ note: String) {
        XCTAssertEqual(got.minX, want.minX, accuracy: accuracy, "\(note): x got \(got) want \(want)")
        XCTAssertEqual(got.minY, want.minY, accuracy: accuracy, "\(note): y got \(got) want \(want)")
        XCTAssertEqual(got.width, want.width, accuracy: accuracy, "\(note): w got \(got) want \(want)")
        XCTAssertEqual(got.height, want.height, accuracy: accuracy, "\(note): h got \(got) want \(want)")
    }

    func testPlacementTableMatchesChromiumInProductionMode() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a lifted popover's layer mounts in a scene's window")
        }
        let savedPaints = ExactEnv.agentPaints
        ExactEnv.agentPaints = false
        defer { ExactEnv.agentPaints = savedPaints }

        let (cases, outside) = try loadTable()
        let (session, window, host, view) = try booted("EXACT_ANCHOR_INSET_TABLE_PLAN", in: scene)
        let p = session.presenter
        let page = try node(p, "page")
        let sv = try XCTUnwrap(page.scrollView)

        for (n, row) in cases.enumerated() {
            window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
            host.view.layoutIfNeeded()
            view.frame = host.view.bounds
            view.layoutIfNeeded()
            sv.setContentOffset(.zero, animated: false)
            p.scrollPump.scrolled(page)
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))

            let pop = try node(p, "card-\(n)")
            p.press(try node(p, "open-\(n)").id)
            waitFor("open \(row.name)") { p.menus.isOpen(pop) && p.regionsUntold[pop.id] == nil }

            let wantOpen = outside[row.name]?.open ?? row.openRect
            let wantAfter = outside[row.name]?.after ?? row.afterRect
            assertRect(try rectInLayer(pop), wantOpen, "\(row.name) open")

            if row.scrollY != 0 {
                sv.setContentOffset(CGPoint(x: 0, y: row.scrollY), animated: false)
                p.scrollPump.scrolled(page)
                waitFor("scroll \(row.name)") { p.regionsUntold[pop.id] == nil }
            }
            if row.viewportH != 600 {
                window.frame = CGRect(x: 0, y: 0, width: 400, height: row.viewportH)
                host.view.layoutIfNeeded()
                view.frame = host.view.bounds
                view.layoutIfNeeded()
                waitFor("resize \(row.name)") {
                    p.menus.rehostPopovers()
                    return p.regionsUntold[pop.id] == nil
                }
            }
            assertRect(try rectInLayer(pop), wantAfter, "\(row.name) after")

            p.press(try node(p, "close-\(n)").id)
            waitFor("close \(row.name)") { !p.menus.isOpen(pop) && !p.menus.isLaidOut(pop) }
        }
    }

    func testInlineSourcesUnanchoredDualLayoutAndLifecycle() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a lifted popover's layer mounts in a scene's window")
        }
        let savedPaints = ExactEnv.agentPaints
        ExactEnv.agentPaints = false
        defer { ExactEnv.agentPaints = savedPaints }

        let (session, _, _, _) = try booted("EXACT_ANCHOR_INSET_EXTRAS_PLAN", in: scene)
        let p = session.presenter

        // 1. Unanchored fallback: no source, self-anchor, display:none source -> [14, 0, 372, 80].
        let unanchored = try node(p, "card-unanchored")
        p.press(try node(p, "open-none").id)
        waitFor("unanchored open") { p.menus.isOpen(unanchored) && p.regionsUntold[unanchored.id] == nil }
        assertRect(try rectInLayer(unanchored), CGRect(x: 14, y: 0, width: 372, height: 80), "no source")

        let selfCard = try node(p, "card-self")
        p.press(try node(p, "open-self").id)
        waitFor("self-anchor open") { p.menus.isOpen(selfCard) && p.regionsUntold[selfCard.id] == nil }
        assertRect(try rectInLayer(selfCard), CGRect(x: 14, y: 0, width: 372, height: 80), "self source")

        // 2. display:none source opens unanchored, then tracks once revealed.
        let dispCard = try node(p, "card-disp")
        p.press(try node(p, "open-disp").id)
        waitFor("disp open") { p.menus.isOpen(dispCard) && p.regionsUntold[dispCard.id] == nil }
        assertRect(try rectInLayer(dispCard), CGRect(x: 14, y: 0, width: 372, height: 80), "display:none at open")
        p.press(try node(p, "reveal-disp").id)
        waitFor("disp revealed") { (try? rectInLayer(dispCard).minY) ?? -1 > 200 }
        assertRect(try rectInLayer(dispCard), CGRect(x: 14, y: 280, width: 372, height: 80), "revealed source")

        // 3. Dual block insets stretch card and lay out child via BlockAxis::Inset.
        let dualCard = try node(p, "card-dual"), dualFoot = try node(p, "dual-foot")
        p.press(try node(p, "open-dual").id)
        waitFor("dual open") { p.menus.isOpen(dualCard) && p.regionsUntold[dualCard.id] == nil }
        assertRect(try rectInLayer(dualCard), CGRect(x: 14, y: 290, width: 372, height: 296), "dual card")
        XCTAssertEqual(dualFoot.frame.minY, 272, accuracy: 1.0, "justify-content=flex-end child sits at stretched bottom")

        // 4. LTR document with direction=rtl on main keeps narrow uninset card at x=0.
        let narrow = try node(p, "card-narrow")
        p.press(try node(p, "open-narrow").id)
        waitFor("narrow open") { p.menus.isOpen(narrow) && p.regionsUntold[narrow.id] == nil }
        assertRect(try rectInLayer(narrow), CGRect(x: 0, y: 290, width: 120, height: 40), "ltr doc rtl main")

        // 5. Inline word run (plain, scrolled container, multi-column), plus removal dismissal.
        let wordCard = try node(p, "card-word")
        let wordRun = try XCTUnwrap(p.popoverSource(named: "w-word"))
        p.press(try node(p, "open-word").id)
        waitFor("word card open") { p.menus.isOpen(wordCard) && p.regionsUntold[wordCard.id] == nil }
        let wordLayer = try XCTUnwrap(wordCard.superview as? PopoverLayer)
        let wordRect = try XCTUnwrap(p.anchorDrawnRect(wordRun.view, run: wordRun.run, in: wordLayer))
        assertRect(try rectInLayer(wordCard), CGRect(x: 14, y: wordRect.maxY, width: 372, height: 80), accuracy: 1.0, "plain inline word")
        p.press(try node(p, "remove-word").id)
        waitFor("word removed closes card") { !p.menus.isOpen(wordCard) }

        let paraScroll = try node(p, "para-scroll"), sv = try XCTUnwrap(paraScroll.scrollView)
        sv.setContentOffset(CGPoint(x: 0, y: 220), animated: false)
        p.scrollPump.scrolled(paraScroll)
        let scrollCard = try node(p, "card-scrolled")
        let scrollWord = try XCTUnwrap(p.popoverSource(named: "w-scrolled"))
        p.press(try node(p, "open-scrolled-word").id)
        waitFor("scrolled word open") { p.menus.isOpen(scrollCard) && p.regionsUntold[scrollCard.id] == nil }
        let scrollLayer = try XCTUnwrap(scrollCard.superview as? PopoverLayer)
        let scrollWordRect = try XCTUnwrap(p.anchorDrawnRect(scrollWord.view, run: scrollWord.run, in: scrollLayer))
        assertRect(try rectInLayer(scrollCard), CGRect(x: 14, y: scrollWordRect.maxY, width: 372, height: 80), accuracy: 1.0, "scrolled inline word")

        let colCard = try node(p, "card-col")
        let colWord = try XCTUnwrap(p.popoverSource(named: "w-col2"))
        p.press(try node(p, "open-col-word").id)
        waitFor("col2 word open") { p.menus.isOpen(colCard) && p.regionsUntold[colCard.id] == nil }
        let colLayer = try XCTUnwrap(colCard.superview as? PopoverLayer)
        let colWordRect = try XCTUnwrap(p.anchorDrawnRect(colWord.view, run: colWord.run, in: colLayer))
        XCTAssertGreaterThan(colWordRect.minX, 180, "w-col2 lies in second column")
        assertRect(try rectInLayer(colCard), CGRect(x: 14, y: colWordRect.maxY, width: 372, height: 80), accuracy: 1.0, "multi-column inline word")

        p.press(try node(p, "close-all").id)
        waitFor("closed all") { !p.menus.isOpen(colCard) }

        // 6. Removing auto card's source closes it and fires toggle open>closed.
        let autoCard = try node(p, "card-auto"), toggleNode = try node(p, "toggles")
        p.press(try node(p, "open-auto").id)
        waitFor("auto open") {
            p.menus.isOpen(autoCard) && toggleNode.paragraphSpec().runs.map(\.text).joined().contains("closed>open")
        }
        p.press(try node(p, "remove-live").id)
        waitFor("removing source closes auto") { !p.menus.isOpen(autoCard) }
        waitFor("toggle recorded") { toggleNode.paragraphSpec().runs.map(\.text).joined().contains("open>closed") }

        // 7. inert, visibility:hidden, display:none keep manual card open; leaving route closes it.
        let routedCard = try node(p, "card-routed")
        p.press(try node(p, "open-routed").id)
        waitFor("routed open") { p.menus.isOpen(routedCard) }
        p.press(try node(p, "make-inert").id)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertTrue(p.menus.isOpen(routedCard), "inert keeps anchored card open")
        p.press(try node(p, "make-hidden").id)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertTrue(p.menus.isOpen(routedCard), "visibility:hidden keeps anchored card open")
        p.press(try node(p, "make-none").id)
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        XCTAssertTrue(p.menus.isOpen(routedCard), "display:none keeps anchored card open")
        p.press(try node(p, "go-next").id)
        waitFor("leaving route closes anchored card") { !p.menus.isOpen(routedCard) }
    }

    func testRtlDocumentPlacesUninsetCardAtRightEdge() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "a lifted popover's layer mounts in a scene's window")
        }
        let savedPaints = ExactEnv.agentPaints
        ExactEnv.agentPaints = false
        defer { ExactEnv.agentPaints = savedPaints }

        let (session, _, _, _) = try booted("EXACT_ANCHOR_INSET_RTL_PLAN", in: scene)
        let p = session.presenter
        let narrow = try node(p, "narrow")
        p.press(try node(p, "open").id)
        waitFor("rtl open") { p.menus.isOpen(narrow) && p.regionsUntold[narrow.id] == nil }
        assertRect(try rectInLayer(narrow), CGRect(x: 280, y: 100, width: 120, height: 40), "rtl document static inline start")
    }
}
#endif
