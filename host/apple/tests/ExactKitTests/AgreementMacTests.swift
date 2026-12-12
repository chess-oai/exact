#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactContentRegions

/// `layout agree` on AppKit (LLP 1080.001 D3): a content region's surface,
/// this session's by its controller, is accounted for and its interior is
/// the region's; an unrelated view beside it is still a stray. A
/// `position: fixed` holder is accounted for and its interior is judged.
/// A view a reveal took down is removed before a carrier's request reads a
/// live run.
final class AgreementMacTests: XCTestCase {
    func testOnlyTheParagraphsOwnInlineKeyViewsAreAccountedFor() throws {
        _ = NSApplication.shared
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "text"],
            ["op": "paragraph", "id": 1, "runs": [
                ["id": 2, "parent": 1, "paint": true, "props": ["text": "Link", "href": "/next"], "handlers": []],
            ]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 200, "h": 30],
        ]))
        let owner = try XCTUnwrap(p.views[1])
        let keyView = try XCTUnwrap(owner.syncInlineKeyViews().first)
        let kernel = KernelFrames([KernelFrame(id: 1, parent: nil, rect: owner.frame, bits: 0)])
        func agree() -> AgreementReport {
            let report = AgreementReport(tolerance: 1)
            p.inspectAgreement(roots: [(p.root, "document")], kernel: kernel, inFlight: false, report: report) { $0.frame }
            return report
        }
        XCTAssertEqual(agree().counts, [:])
        let dump = p.inspectionDump(owner, kind: "view", depth: 2, limit: 20) { $0.frame }
        let entries = try XCTUnwrap(dump["entries"] as? [[String: Any]])
        XCTAssertEqual(entries.first { $0["class"] as? String == "InlineKeyView" }?["role"] as? String, "editor")
        owner.addSubview(InlineKeyView(owner: owner, id: keyView.id))
        let report = agree()
        XCTAssertEqual(report.counts["stray"], 1, "an unregistered key view is still a stray: \(report.found)")
        XCTAssertEqual(report.found.first?["class"] as? String, "InlineKeyView")
    }

    func testThisSessionsRegionSurfaceIsAccountedForAndASiblingIsNot() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "agreement-region")
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
        ]))
        let owner = try XCTUnwrap(p.views[2])
        owner.addSubview(RegionSurfaceMac(controller: session.regionHost), positioned: .above, relativeTo: nil)
        let kernel = KernelFrames([KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0),
                                   KernelFrame(id: 2, parent: 1, rect: CGRect(x: 0, y: 0, width: 400, height: 200), bits: 0)])
        func agree() -> AgreementReport {
            let report = AgreementReport(tolerance: 1)
            p.inspectAgreement(roots: [(p.root, "document")], kernel: kernel, inFlight: false, report: report) { $0.frame }
            return report
        }
        let clean = agree()
        XCTAssertEqual(clean.counts, [:], "the session's surface is accounted for: \(clean.found)")
        XCTAssertGreaterThan(clean.opaque, 0, "its interior is the region's, counted, not judged")
        owner.addSubview(NSView(frame: NSRect(x: 0, y: 0, width: 10, height: 10)))
        let r = agree()
        XCTAssertEqual(r.counts["stray"], 1, "\(r.found)")
        XCTAssertEqual(r.found.first?["class"] as? String, "NSView")
        XCTAssertEqual(r.found.first?["under"] as? Int, 2)
    }

    /// LLP 1072 §3.5: on a live run a batch that destroys many plain boxes holds
    /// them where they stood and removes them over later turns (`Teardown`). The
    /// walk calls them a stray while mounted, so a carrier's request removes them first.
    func testACarrierRequestRemovesWhatABatchTookDown() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "agreement-teardown")
        defer { session.destroy() }
        // The viewport alone: an `ExactView` in a window boots the app the tests link.
        let p = session.presenter
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        func frame(_ id: Int) -> [String: Any] { ["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0] }
        // Box 2 holds enough plain rows to retire in bulk (`DirectRetire.minimumDestroys`).
        let oldRows = Array(4..<44)
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "view"]]
            + oldRows.flatMap { [["op": "create", "id": $0, "kind": "view"], frame($0)] }
            + [["op": "children", "id": 2, "ids": oldRows], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]], frame(1), frame(2)]))
        let old = try XCTUnwrap(p.views[2]), inner = try XCTUnwrap(p.views[4])
        // Box 3 and its rows replace box 2 and its rows.
        let rows = Array(100..<260)
        p.apply(wireBatch(oldRows.map { ["op": "destroy", "id": $0] } + [["op": "destroy", "id": 2], ["op": "create", "id": 3, "kind": "view"]]
            + rows.flatMap { [["op": "create", "id": $0, "kind": "view"], frame($0)] }
            + [["op": "children", "id": 3, "ids": rows], ["op": "children", "id": 1, "ids": [3]], frame(3)]))
        let nodes: [(UInt32, UInt32?)] = [(1, nil), (3, 1)] + rows.map { (UInt32($0), 3) }
        let kernel = KernelFrames(nodes.map { KernelFrame(id: $0.0, parent: $0.1, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0) })
        func agree() -> AgreementReport {
            let report = AgreementReport(tolerance: 1)
            p.inspectAgreement(roots: [(p.root, "document")], kernel: kernel, inFlight: false, report: report) { $0.frame }
            return report
        }
        let early = agree()
        XCTAssertEqual(early.counts, ["stray": 1], "\(early.found)")
        XCTAssertEqual(early.found.first?["retired"] as? Int, 2)
        XCTAssertTrue(old.superview != nil && p.teardown.holds(old), "not a leak: it waits to be removed")

        ExactSession.drainAll() // what `Agent.handle` runs before it serves a request
        XCTAssertTrue(old.superview == nil && inner.superview == nil)
        let read = agree()
        XCTAssertEqual(read.counts, [:], "\(read.found)")
    }

    /// LLP 1083.001 D4: a fixed node hangs in a holder for its containing
    /// block (the viewport's `3`, a host-given block's `4`, an ancestor's `5`),
    /// and is hidden there when an ancestor it left is.
    func testAFixedHolderIsWalkedAndAForeignViewInItIsAStray() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "agreement-fixed")
        defer { session.destroy() }
        let view = ExactView(session: session), p = session.presenter
        func box(_ id: Int, _ host: String? = nil, style: [String: Any] = [:]) -> [String: Any] {
            ["op": "create", "id": id, "kind": "view", "props": host.map { ["fixedHost": $0] } ?? [:], "style": style]
        }
        p.apply(wireBatch([
            box(1), box(2, style: ["overflow_y": "scroll"]), box(3, "viewport:1"), box(4, "block:2:2"), box(5, "cb:2:2"),
            ["op": "children", "id": 2, "ids": [4, 5]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
        ] + (1...5).map { ["op": "frame", "id": $0, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0] }))
        let block = try XCTUnwrap(p.views[2])
        let holders = try [3, 4, 5].map { try XCTUnwrap(p.views[$0]?.superview as? FixedHolder, "#\($0) hangs in a holder") }
        XCTAssertTrue(holders[0] === p.fixedOverlay.viewportHolder && holders[0].superview === view)
        XCTAssertTrue(holders[1].superview === block && holders[2].superview === block.container && block.container !== block)
        let kernel = KernelFrames([(1, nil), (2, 1), (3, 1), (4, 2), (5, 2)].map {
            KernelFrame(id: $0.0, parent: $0.1, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0)
        })
        func agree() -> AgreementReport {
            let report = AgreementReport(tolerance: 1)
            p.inspectAgreement(roots: [(view, "ExactView")], kernel: kernel, inFlight: false, report: report) { $0.frame }
            return report
        }
        let clean = agree()
        XCTAssertEqual(clean.counts, [:], "each holder is accounted for: \(clean.found)")
        XCTAssertEqual(clean.hiddenCompared, 5, "the fixed nodes are matched in their holders")
        for (holder, under) in zip(holders, [nil, 2, 2] as [Int?]) {
            let foreign = NSView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
            holder.addSubview(foreign)
            let r = agree()
            XCTAssertEqual(r.counts, ["stray": 1], "\(r.found)")
            XCTAssertEqual(r.found.first?["class"] as? String, "NSView")
            XCTAssertEqual(r.found.first?["under"] as? Int, under)
            foreign.removeFromSuperview()
        }
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["fixedHidden": "true"]]]))
        let hidden = agree()
        XCTAssertEqual(hidden.counts, [:], "\(hidden.found)")
        XCTAssertEqual(hidden.claimed, ["fixed": 1])
        let unmounted = FixedHolder(frame: block.bounds)
        block.addSubview(unmounted)
        var r = agree()
        XCTAssertEqual(r.counts, ["stray": 1], "a holder the overlay did not mount is no one's: \(r.found)")
        XCTAssertEqual(r.found.first?["class"] as? String, "FixedHolder")
        unmounted.removeFromSuperview()
        // A hatched block's own subviews are its hatch's; its holder's are not.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["hatch": "x"]]]))
        holders[1].addSubview(NSView())
        r = agree()
        XCTAssertEqual(r.counts, ["stray": 1], "\(r.found)")
        XCTAssertEqual(r.found.first?["under"] as? Int, 2)
    }

    func testOwnDisplayNoneClaimsDisplayAndDetectsHiddenDisagreements() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "agreement-display-none")
        defer { session.destroy() }
        let view = ExactView(session: session), p = session.presenter
        view.frame = NSRect(x: 0, y: 0, width: 400, height: 400)
        let window = NSWindow(contentRect: view.frame, styleMask: [], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        defer { window.close() }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["display": "none"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 0.0, "h": 0.0],
        ]))
        let hiddenNode = try XCTUnwrap(p.views[2])
        XCTAssertTrue(hiddenNode.isHidden)
        func agree(_ bits: Int) -> AgreementReport {
            let kernel = KernelFrames([
                KernelFrame(id: 1, parent: nil, rect: CGRect(x: 0, y: 0, width: 400, height: 400), bits: 0),
                KernelFrame(id: 2, parent: 1, rect: .zero, bits: bits),
            ])
            let report = AgreementReport(tolerance: 1)
            p.inspectAgreement(roots: [(view, "ExactView")], kernel: kernel, inFlight: false, report: report) { $0.frame }
            return report
        }
        // Own display:none in both kernel and view agrees and is claimed under "display".
        let clean = agree(1)
        XCTAssertEqual(clean.counts, [:], "\(clean.found)")
        XCTAssertEqual(clean.claimed, ["display": 1])
        // Host hidden while kernel says display is not none still reports a hidden disagreement.
        let spurious = agree(0)
        XCTAssertEqual(spurious.counts, ["hidden": 1], "\(spurious.found)")
        XCTAssertEqual((spurious.found.first?["expected"] as? [String: Bool])?["hidden"], false)
        // Host visible while kernel says display:none reports expected hidden under "display".
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["display": "block"]]]))
        XCTAssertFalse(hiddenNode.isHidden)
        let unhidden = agree(1)
        XCTAssertEqual(unhidden.counts, ["hidden": 1], "\(unhidden.found)")
        XCTAssertEqual((unhidden.found.first?["expected"] as? [String: Bool])?["hidden"], true)
        XCTAssertEqual(unhidden.found.first?["hider"] as? String, "display")
    }
}
#endif
