#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `layout agree` (LLP 1080.001 D2, D5): the walk over what the presenter
/// mounted against the kernel's frames. A clean tree reports nothing; each
/// kind fails when its fact is broken by hand, and a parked or leaving
/// tree's classification never excuses it from showing or taking input.
/// UIKit, so a simulator runs it: bun host/apple/build.mjs --test --ios
final class AgreementIOSTests: XCTestCase {
    private var window: UIWindow!

    private func collections(_ rows: [(view: Int, root: Int)]) -> [String: Any] {
        ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 50, "totalExtent": 2000,
            "rows": rows.map { ["view": $0.view, "root": $0.root, "epoch": 1] }, "correction": NSNull()]]]
    }
    /// NodePoolIOSTests' row: a box (`base`) holding a symbol image and a button.
    private func rowOps(_ base: Int) -> [[String: Any]] {
        [
            ["op": "create", "id": base, "kind": "view", "props": ["testId": "row-\(base)"], "style": ["background_color": [255, 255, 255, 255]]],
            ["op": "create", "id": base + 1, "kind": "image", "props": ["imageSource": "symbol:bookmark", "symbolName": "bookmark"], "style": ["font_size": 17.0]],
            ["op": "create", "id": base + 2, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Save"]],
            ["op": "children", "id": base, "ids": [base + 1, base + 2]],
            ["op": "frame", "id": base, "x": 0.0, "y": 0.0, "w": 300.0, "h": 44.0],
            ["op": "frame", "id": base + 1, "x": 8.0, "y": 10.0, "w": 20.0, "h": 24.0],
            ["op": "frame", "id": base + 2, "x": 200.0, "y": 0.0, "w": 44.0, "h": 44.0],
        ]
    }
    private func fixture() -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([collections([(10, 10)]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + rowOps(10)
            + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        return p
    }
    /// The kernel's frames for the list and, when `row`, its row.
    private func kernel(row: Bool = true, complete: Bool = true) -> KernelFrames {
        var rows = [KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 300, height: 300), bits: 0)]
        if row {
            rows += [KernelFrame(id: 10, parent: 1, rect: CGRect(x: 0, y: 0, width: 300, height: 44), bits: 0),
                     KernelFrame(id: 11, parent: 10, rect: CGRect(x: 8, y: 10, width: 20, height: 24), bits: 0),
                     KernelFrame(id: 12, parent: 10, rect: CGRect(x: 200, y: 0, width: 44, height: 44), bits: 0)]
        }
        var k = KernelFrames(rows)
        k.complete = complete
        return k
    }
    private func agree(_ p: Presenter, _ k: KernelFrames) -> AgreementReport {
        let report = AgreementReport(tolerance: 1 / 3)
        p.inspectAgreement(roots: [(p.viewport, "viewport")], kernel: k, inFlight: false, report: report) { $0.convert($0.bounds, to: p.viewport) }
        return report
    }

    func testACleanTreeReportsNothingAndComparesItsFrames() {
        let p = fixture()
        let r = agree(p, kernel())
        XCTAssertEqual(r.counts, [:], "\(r.found)")
        XCTAssertTrue(r.incomplete.isEmpty)
        XCTAssertEqual(r.compared, 3, "the list, the glyph and the button by origin")
        XCTAssertEqual(r.sizeOnly, 1, "the row, in its list's content")
        XCTAssertGreaterThan(r.judged, 0)
        XCTAssertEqual(r.hiddenCompared, 4)
    }

    func testAParkedRowIsCountedAndMustStayHidden() throws {
        let p = fixture()
        let row = try XCTUnwrap(p.views[10])
        p.apply(wireBatch([collections([])] + [10, 11, 12].map { ["op": "destroy", "id": $0] } + [["op": "children", "id": 1, "ids": []]]))
        XCTAssertTrue(p.pool.isParked(row))
        var r = agree(p, kernel(row: false))
        XCTAssertEqual(r.counts, [:], "a parked tree is accounted for: \(r.found)")
        XCTAssertEqual(r.parkedRoots, 1)
        row.isHidden = false
        r = agree(p, kernel(row: false))
        XCTAssertEqual(r.counts["parked-visible"], 1, "classification never excuses a parked root that shows")
    }

    func testAForgottenViewInAListsScrollViewIsAStray() throws {
        let p = fixture()
        let scroll = try XCTUnwrap(p.views[1]?.scroll)
        scroll.flashScrollIndicators()
        scroll.layoutIfNeeded()
        XCTAssertEqual(agree(p, kernel()).counts["stray"], nil, "UIKit's own indicators are named, not strays")
        scroll.addSubview(UIView(frame: CGRect(x: 0, y: 44, width: 300, height: 44)))
        let r = agree(p, kernel())
        XCTAssertEqual(r.counts["stray"], 1)
        XCTAssertEqual(r.found.first?["under"] as? Int, 1)
    }

    func testAMovedViewDisagreesAndATransformedOneIsSkipped() throws {
        let p = fixture()
        try XCTUnwrap(p.views[11]).frame.origin.y += 2
        let button = try XCTUnwrap(p.views[12])
        button.transform = CGAffineTransform(scaleX: 0.95, y: 0.95)
        let r = agree(p, kernel())
        XCTAssertEqual(r.counts["frame"], 1, "\(r.found)")
        XCTAssertEqual(r.found.first?["id"] as? Int, 11)
        XCTAssertEqual(r.skipped["transformed"], 1, "press feedback's transform is skipped, not judged")
    }

    func testAViewHiddenByNoHostDisagrees() throws {
        let p = fixture()
        try XCTUnwrap(p.views[12]).isHidden = true
        let r = agree(p, kernel())
        XCTAssertEqual(r.counts["hidden"], 1)
        XCTAssertEqual(r.found.first?["id"] as? Int, 12)
    }

    func testADisagreementCarriesTheTestIdOfItsOwnSnapshot() throws {
        let p = fixture()
        try XCTUnwrap(p.views[10]).isHidden = true
        let r = agree(p, kernel())
        XCTAssertEqual(r.found.first?["id"] as? Int, 10)
        XCTAssertEqual(r.found.first?["testId"] as? String, "row-10", "labelled from the walk's presenter, never a later tree")
        // A node the kernel retired is not labelled from a map entry left behind.
        let gone = agree(p, kernel(row: false))
        XCTAssertEqual(gone.found.first?["retired"] as? Int, 10)
        XCTAssertNil(gone.found.first?["testId"])
    }

    func testALeavingTreeMustNotTakeInput() throws {
        let p = fixture()
        p.beginExit(12)
        let leaving = try XCTUnwrap(p.leaving[12]?.view)
        var k = kernel()
        k.frames[12] = nil; k.order.removeAll { $0 == 12 }
        var r = agree(p, k)
        XCTAssertEqual(r.counts, [:], "\(r.found)")
        XCTAssertEqual(r.leaving, 1)
        leaving.isUserInteractionEnabled = true
        r = agree(p, k)
        XCTAssertEqual(r.counts["leaving-interactive"], 1)
    }

    func testAViewTheMapKeepsAfterTheKernelRetiredItIsAStray() {
        let p = fixture()
        // The kernel retired the row; the presenter still maps and mounts it.
        let r = agree(p, kernel(row: false))
        XCTAssertEqual(r.counts["stray"], 1, "\(r.found)")
        XCTAssertEqual(r.found.first?["retired"] as? Int, 10)
        XCTAssertEqual(r.found.first?["inMap"] as? Bool, true)
        XCTAssertTrue(r.incomplete.isEmpty, "a complete walk that disagrees, not an incomplete one")
    }

    func testARetiredNodeViewInsideAControllersViewIsAStray() throws {
        let p = fixture()
        // A controller's interior is UIKit's (opaque), but a node view in it
        // is still matched: one the kernel and the map both dropped is a leak.
        let controller = UIViewController()
        let row = try XCTUnwrap(p.views[10])
        controller.view.frame = row.bounds
        row.addSubview(controller.view)
        XCTAssertEqual(agree(p, kernel()).counts, [:], "the controller's view is accounted for")
        controller.view.addSubview(NodeView(id: 99, kind: "view", presenter: p))
        let r = agree(p, kernel())
        XCTAssertEqual(r.counts["stray"], 1, "\(r.found)")
        XCTAssertEqual(r.found.first?["retired"] as? Int, 99)
        XCTAssertTrue(r.incomplete.isEmpty)
        withExtendedLifetime(controller) {}
    }

    /// LLP 1083.001 D4: a fixed node hangs in a holder on its containing
    /// block (a host-given block's `3`, an ancestor's `4`), and is hidden
    /// there when an ancestor it left is.
    func testAContainingBlocksFixedHolderIsWalkedAndAForeignViewInItIsAStray() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        func box(_ id: Int, _ host: String? = nil, style: [String: Any] = [:]) -> [String: Any] {
            ["op": "create", "id": id, "kind": "view", "props": host.map { ["fixedHost": $0] } ?? [:], "style": style]
        }
        let rect = CGRect(x: 0, y: 0, width: 300, height: 300)
        p.apply(wireBatch([
            box(1), box(2, style: ["overflow_y": "scroll"]), box(3, "block:2:2"), box(4, "cb:2:2"),
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
        ] + (1...4).map { ["op": "frame", "id": $0, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0] }))
        let block = try XCTUnwrap(p.views[2])
        let holders = try [3, 4].map { try XCTUnwrap(p.views[$0]?.superview as? FixedHolder, "#\($0) hangs in a holder") }
        XCTAssertTrue(holders[0].superview === block && holders[1].superview === block.container && block.container !== block)
        let k = KernelFrames([(1, nil), (2, 1), (3, 2), (4, 2)].map { KernelFrame(id: $0.0, parent: $0.1, rect: rect, bits: 0) })
        let clean = agree(p, k)
        XCTAssertEqual(clean.counts, [:], "each holder is accounted for: \(clean.found)")
        XCTAssertEqual(clean.hiddenCompared, 4, "the fixed nodes are matched in their holders")
        for holder in holders {
            let foreign = UIView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
            holder.addSubview(foreign)
            let r = agree(p, k)
            XCTAssertEqual(r.counts, ["stray": 1], "\(r.found)")
            XCTAssertEqual(r.found.first?["class"] as? String, "UIView")
            XCTAssertEqual(r.found.first?["under"] as? Int, 2)
            foreign.removeFromSuperview()
        }
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["fixedHidden": "true"]]]))
        let hidden = agree(p, k)
        XCTAssertEqual(hidden.counts, [:], "\(hidden.found)")
        XCTAssertEqual(hidden.claimed, ["fixed": 1])
        let unmounted = FixedHolder(frame: block.bounds)
        block.addSubview(unmounted)
        var r = agree(p, k)
        XCTAssertEqual(r.counts, ["stray": 1], "a holder the overlay did not mount is no one's: \(r.found)")
        XCTAssertEqual(r.found.first?["class"] as? String, "FixedHolder")
        unmounted.removeFromSuperview()
        // A hatched block's own subviews are its hatch's; its holder's are not.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["hatch": "x"]]]))
        holders[0].addSubview(UIView())
        r = agree(p, k)
        XCTAssertEqual(r.counts, ["stray": 1], "\(r.found)")
        XCTAssertEqual(r.found.first?["under"] as? Int, 2)
    }

    /// A paragraph's words are painted in a text box view of its own
    /// (`NodeView.makeTextBox`), which the walk accounts to the paragraph:
    /// not a stray, and `text` of it in the dump.
    func testAParagraphsWordsAreItsOwnNotAStray() throws {
        let session = ExactApp.shared.makeSession(label: "agreement-text")
        defer { session.destroy() }
        let p = session.presenter
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text", "props": ["text": "Library", "role": "heading"], "style": ["font_size": 20.0]],
            ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 40.0],
            ["op": "fieldContent", "id": 2, "rect": [0.0, 0.0, 400.0, 40.0]],
        ]))
        let text = try XCTUnwrap(p.views[2])
        p.paintVisibleText()
        p.textRasters.settleVisible([text])
        let end = Date().addingTimeInterval(2)
        while !text.textRasterReady, Date() < end { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        let words = try XCTUnwrap(text.textRasterLayer as? CoverageLayer)
        XCTAssertTrue(words.superlayer === text.layer, "the words sit as a bare layer in the paragraph's own layer, with no box or child UIView")
        XCTAssertNil(text.textView)
        XCTAssertTrue(text.subviews.isEmpty)
        let k = KernelFrames([KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0),
                              KernelFrame(id: 2, parent: 1, rect: CGRect(x: 0, y: 0, width: 400, height: 40), bits: 0)])
        let r = agree(p, k)
        XCTAssertEqual(r.counts, [:], "\(r.found)")
        let entries = try XCTUnwrap(p.inspectionDump(text, kind: "view", depth: 2, limit: 50, flatOnly: nil) { v, r in v.convert(r ?? v.bounds, to: p.viewport) }["entries"] as? [[String: Any]])
        XCTAssertFalse(entries.contains { ($0["class"] as? String)?.contains("ImageView") == true }, "no UIImageView child in the view dump")
    }

    /// Flat leaves (LLP 1068 §6.1) under a box: two alike bars of `size`.
    private func flats(size: Double) -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        func bar(_ id: Int, x: Double) -> [[String: Any]] {
            [["op": "create", "id": id, "kind": "view",
              "style": ["width": size, "height": size, "background_color": [0, 122, 255, 255], "text_color": [0, 0, 0, 255]]],
             ["op": "frame", "id": id, "x": x, "y": 0.0, "w": size, "h": size]]
        }
        // 5 is a view (its prop), holding the run.
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 5, "kind": "view", "props": ["testId": "row"]]]
            + bar(6, x: 0) + bar(7, x: size)
            + [["op": "children", "id": 5, "ids": [6, 7]], ["op": "children", "id": 1, "ids": [5]], ["op": "roots", "ids": [1]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
               ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 100.0, "h": 20.0]]))
        return p
    }
    private func dump(_ p: Presenter, depth: Int) throws -> [String: Any] {
        try p.inspectionDump(XCTUnwrap(p.views[1]), kind: "view", depth: depth, limit: 200, flatOnly: nil) { v, r in v.convert(r ?? v.bounds, to: p.viewport) }
    }

    func testARunOfZeroSizedLeavesHasAnEmptyPathThatEncodes() throws {
        let p = flats(size: 0)
        XCTAssertEqual(p.flats.observation["flatLeaves"] as? Int, 2)
        let out = try dump(p, depth: 3)
        XCTAssertTrue(JSONSerialization.isValidJSONObject(out), "\(out)")
        let entries = try XCTUnwrap(out["entries"] as? [[String: Any]])
        let run = try XCTUnwrap(entries.first { $0["kind"] as? String == "layer" })
        XCTAssertEqual(run["leaves"] as? [Int], [6, 7])
        XCTAssertEqual((run["path"] as? [String: Any])?["empty"] as? Bool, true)
    }

    func testAFlatLayerPastTheDepthIsCutLikeAView() throws {
        let p = flats(size: 3)
        let shallow = try dump(p, depth: 1)
        let cut = try XCTUnwrap(shallow["entries"] as? [[String: Any]])
        XCTAssertEqual(cut.map { $0["depth"] as? Int }, [0, 1], "no layer below the bound: \(cut)")
        XCTAssertEqual(shallow["truncated"] as? [String], ["depth"])
        XCTAssertEqual(shallow["complete"] as? Bool, false)
        let deep = try dump(p, depth: 2)
        let all = try XCTUnwrap(deep["entries"] as? [[String: Any]])
        XCTAssertEqual(all.filter { $0["kind"] as? String == "layer" }.map { $0["depth"] as? Int }, [2])
        XCTAssertEqual(deep["complete"] as? Bool, true)
    }

    func testFramesCutAtTheirCapMakeTheWalkIncomplete() {
        let p = fixture()
        let r = agree(p, kernel(complete: false))
        XCTAssertEqual(r.incomplete, ["frames-cap"])
        XCTAssertEqual(r.json(limit: 32)["complete"] as? Bool, false)
    }

    func testReachedParentLaidOutOriginComparesChildrenInLaidOutBox() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "reached"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["testId": "child"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 62.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 20.0, "w": 400.0, "h": 80.0],
        ]))
        let parent = try XCTUnwrap(p.views[2]), child = try XCTUnwrap(p.views[3])
        p.setReach(2, UIEdgeInsets(top: 62, left: 0, bottom: 0, right: 0))
        XCTAssertEqual(parent.laidOutOrigin, CGPoint(x: 0, y: 62))
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 82, width: 400, height: 80))
        let k = KernelFrames([
            KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0),
            KernelFrame(id: 2, parent: 1, rect: CGRect(x: 0, y: 62, width: 400, height: 300), bits: 0),
            KernelFrame(id: 3, parent: 2, rect: CGRect(x: 0, y: 20, width: 400, height: 80), bits: 0),
        ])
        let clean = agree(p, k)
        XCTAssertEqual(clean.counts, [:], "child shifted by parent.laidOutOrigin must agree: \(clean.found)")

        // Misaligning the child still reports a real frame disagreement.
        child.frame.origin.y = 20
        let drifted = agree(p, k)
        XCTAssertEqual(drifted.counts, ["frame": 1], "\(drifted.found)")
        XCTAssertEqual(drifted.found.first?["id"] as? Int, 3)
    }

    func testOwnDisplayNoneClaimsDisplayAndDetectsHiddenDisagreements() throws {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["testId": "root"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["testId": "box"], "style": ["display": "none"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 0.0, "h": 0.0],
        ]))
        let hiddenNode = try XCTUnwrap(p.views[2])
        XCTAssertTrue(hiddenNode.isHidden)
        func run(_ bits: Int) -> AgreementReport {
            agree(p, KernelFrames([
                KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0),
                KernelFrame(id: 2, parent: 1, rect: .zero, bits: bits),
            ]))
        }
        let clean = run(1)
        XCTAssertEqual(clean.counts, [:], "\(clean.found)")
        XCTAssertEqual(clean.claimed, ["display": 1])
        let spurious = run(0)
        XCTAssertEqual(spurious.counts, ["hidden": 1], "\(spurious.found)")
        XCTAssertEqual((spurious.found.first?["expected"] as? [String: Bool])?["hidden"], false)
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["display": "block"]]]))
        XCTAssertFalse(hiddenNode.isHidden)
        let unhidden = run(1)
        XCTAssertEqual(unhidden.counts, ["hidden": 1], "\(unhidden.found)")
        XCTAssertEqual((unhidden.found.first?["expected"] as? [String: Bool])?["hidden"], true)
        XCTAssertEqual(unhidden.found.first?["hider"] as? String, "display")
    }

    func testButtonMeasurementProbeContainerInSameTurnIsAccountedNotAStray() throws {
        let session = ExactApp.shared.makeSession(label: "agreement-button-probe")
        defer { session.destroy() }
        let frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        window = UIWindow(frame: frame)
        let exactView = ExactView(session: session)
        exactView.frame = frame
        window.addSubview(exactView)
        window.makeKeyAndVisible()
        XCTAssertNil(session.boot(size: frame.size).error)
        let face = Data(#"{"title":"Measure me","style":"bordered"}"#.utf8)
        let measured = session.buttonMeasurements.answer(face: face, widthKind: 0, width: 200)
        XCTAssertGreaterThan(measured.width, 0)
        let probe = try XCTUnwrap(session.buttonMeasurements.probeView, "probe container stays attached for the rest of this main turn")
        XCTAssertTrue(probe.superview === exactView)

        // Running `layout agree` in the same turn (before `dropProbes()` runs async) must account for `probe`.
        let reply = session.agentInstance.agreement(limit: 50)
        let report = try XCTUnwrap(reply["agreement"] as? [String: Any], "\(reply)")
        let disagreements = report["disagreements"] as? [[String: Any]] ?? []
        XCTAssertTrue(disagreements.isEmpty, "button probe container must not be reported as stray: \(disagreements)")

        let dump = session.presenter.inspectionDump(exactView, kind: "view", depth: 2, limit: 100, flatOnly: nil) { v, r in
            v.convert(r ?? v.bounds, to: session.presenter.viewport)
        }
        let entries = try XCTUnwrap(dump["entries"] as? [[String: Any]])
        XCTAssertTrue(entries.contains { $0["role"] as? String == "probe" && $0["class"] as? String == "UIView" },
                      "probe container should be classified as role=probe in inspection dump: \(entries)")
    }
}
#endif
