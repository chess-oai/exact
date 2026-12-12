#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCore
@testable import ExactCollections

/// Deterministic verification for #3285:
/// 1. Subtree-once detachment on UIKit `op.destroy` (cutting per-descendant `removeFromSuperview()`).
/// 2. Landing at the next frame's start for late-arriving async fills while UIKit scrolls.
final class RetireAlignIOSTests: XCTestCase {
    private var windows: [UIWindow] = []

    override func tearDown() {
        DeferredDetaches.enabled = true
        DeferredDetaches.onDetachForTests = nil
        for w in windows { w.endEditing(true); w.isHidden = true }
        windows.removeAll()
        super.tearDown()
    }

    /// A session whose viewport is in a window of `scene`, whose UI updates UIKit runs, or in a window of no scene
    private func makeSession(label: String, size: CGSize = CGSize(width: 390, height: 844), in scene: UIWindowScene? = nil) -> (ExactSession, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label)
        let p = session.presenter
        let window = scene.map(UIWindow.init(windowScene:)) ?? UIWindow()
        window.frame = CGRect(origin: .zero, size: size)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        windows.append(window)
        session.activatedGeneration = session.generation
        return (session, window)
    }

    /// Builds a 200-view card subtree (including an inner `scroll` container with
    /// intermediate `UIScrollView` / `PlainView` wrappers) rooted at `rootId`.
    private func buildCardOps(rootId: Int, childBase: Int, count: Int = 200) -> (create: [[String: Any]], allIds: [Int]) {
        precondition(count >= 10)
        var ops: [[String: Any]] = []
        var ids: [Int] = [rootId]
        ops.append(["op": "create", "id": rootId, "kind": "view", "style": ["padding": 8.0]])
        ops.append(["op": "frame", "id": rootId, "x": 0.0, "y": 0.0, "w": 390.0, "h": 240.0])

        // Group 0 is a nested scroll box so `hasLeavingAncestor` spans non-NodeView wrappers.
        let groupCount = 5
        var groupIds: [Int] = []
        var nextId = childBase
        for g in 0..<groupCount {
            let gid = nextId; nextId += 1
            groupIds.append(gid); ids.append(gid)
            let kind = g == 0 ? "scroll" : "view"
            let style: [String: Any] = g == 0 ? ["overflow_y": "scroll"] : ["background_color": [245.0, 245.0, 248.0, 255.0]]
            ops.append(["op": "create", "id": gid, "kind": kind, "style": style])
            ops.append(["op": "frame", "id": gid, "x": 0.0, "y": Double(g) * 44.0, "w": 374.0, "h": 42.0])
            if g == 0 { ops.append(["op": "content", "id": gid, "w": 374.0, "h": 120.0]) }
        }
        let leavesTotal = count - 1 - groupCount
        var groupChildren = Array(repeating: [Int](), count: groupCount)
        for i in 0..<leavesTotal {
            let lid = nextId; nextId += 1
            let g = i % groupCount
            groupChildren[g].append(lid); ids.append(lid)
            if i % 3 == 0 {
                ops.append(["op": "create", "id": lid, "kind": "text",
                            "props": ["text": "Item \(lid)"],
                            "style": ["font_size": 14.0, "text_color": [20.0, 20.0, 24.0, 255.0]]])
            } else {
                // Include a handler so views remain real `NodeView`s (not flattened into bare CALayers).
                ops.append(["op": "create", "id": lid, "kind": "view",
                            "handlers": ["press"],
                            "style": ["background_color": [230.0, 232.0, 238.0, 255.0]]])
            }
            ops.append(["op": "frame", "id": lid, "x": Double((i % 6) * 60), "y": 4.0, "w": 56.0, "h": 18.0])
        }
        for g in 0..<groupCount {
            ops.append(["op": "children", "id": groupIds[g], "ids": groupChildren[g]])
        }
        ops.append(["op": "children", "id": rootId, "ids": groupIds])
        return (ops, ids)
    }

    /// Destroying a 200-view card invokes `removeFromSuperview()` on only the card
    /// root (1 call instead of 200) and records destroy timings without asserting
    /// wall-clock ordering.
    func testSubtreeOnceDestroyDetachesOnlyCardRootAndMeasuresSpeedup() throws {
        func runCycles(coalesced: Bool, cycles: Int) throws -> (detaches: Int, ms: Double) {
            DeferredDetaches.enabled = coalesced
            defer { DeferredDetaches.enabled = true; DeferredDetaches.onDetachForTests = nil }
            let (session, window) = makeSession(label: "detach-\(coalesced)")
            defer { session.destroy() }
            let p = session.presenter
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ]))
            window.layoutIfNeeded()

            var detachCount = 0
            var totalMs = 0.0
            for cycle in 0..<cycles {
                let rootId = 100 + cycle * 1000
                let (cardOps, allIds) = buildCardOps(rootId: rootId, childBase: rootId + 1, count: 200)
                XCTAssertEqual(allIds.count, 200)
                p.apply(wireBatch(cardOps + [["op": "children", "id": 1, "ids": [rootId]]]))
                window.layoutIfNeeded()
                let cardRoot = try XCTUnwrap(p.views[UInt32(rootId)])
                XCTAssertNotNil(cardRoot.window)

                // Destroy bottom-up (worst case for per-node detachment) without a parent `.children` op.
                let destroyOps: [[String: Any]] = allIds.reversed().map { ["op": "destroy", "id": $0] }
                let destroyBatch = wireBatch(destroyOps)
                var cycleDetachedIds: [UInt32] = []
                DeferredDetaches.onDetachForTests = { cycleDetachedIds.append($0.id) }
                let began = CACurrentMediaTime()
                p.apply(destroyBatch)
                totalMs += (CACurrentMediaTime() - began) * 1000
                DeferredDetaches.onDetachForTests = nil

                detachCount += cycleDetachedIds.count
                if coalesced {
                    XCTAssertEqual(cycleDetachedIds, [UInt32(rootId)], "only the leaving card root calls removeFromSuperview()")
                } else {
                    XCTAssertEqual(cycleDetachedIds.count, 200)
                }
                XCTAssertNil(cardRoot.superview)
                XCTAssertNil(cardRoot.window)
                for id in allIds {
                    XCTAssertNil(p.views[UInt32(id)], "view \(id) removed from presenter.views")
                }
            }
            return (detachCount, totalMs)
        }

        let cycles = 8
        let baseline = try runCycles(coalesced: false, cycles: cycles)
        let coalesced = try runCycles(coalesced: true, cycles: cycles)
        XCTContext.runActivity(named: String(
            format: "T destroy-200x%d base(detaches=%d ms=%.2f) coalesced(detaches=%d ms=%.2f speedup=%.2fx)",
            cycles, baseline.detaches, baseline.ms, coalesced.detaches, coalesced.ms,
            coalesced.ms > 0 ? baseline.ms / coalesced.ms : 0
        )) { _ in }
        print(String(
            format: "J destroy-200x%d base_detaches=%d base_ms=%.2f coal_detaches=%d coal_ms=%.2f",
            cycles, baseline.detaches, baseline.ms, coalesced.detaches, coalesced.ms
        ))
        XCTAssertEqual(baseline.detaches, 200 * cycles)
        XCTAssertEqual(coalesced.detaches, cycles, "1 detach per 200-view card")
    }

    /// Reparenting a surviving child out of a destroyed ancestor in the same batch
    /// preserves the child in its new live parent regardless of op order.
    func testSubtreeDestroyPreservesReparentedChildInSameBatch() throws {
        for destroyFirst in [true, false] {
            let (session, window) = makeSession(label: "reparent-\(destroyFirst)")
            defer { session.destroy() }
            let p = session.presenter
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "view"],
                ["op": "create", "id": 10, "kind": "view", "handlers": ["press"]],
                ["op": "create", "id": 11, "kind": "view", "handlers": ["press"]],
                ["op": "create", "id": 12, "kind": "text", "props": ["text": "Survivor"], "style": ["font_size": 15.0]],
                ["op": "create", "id": 20, "kind": "view", "handlers": ["press"]],
                ["op": "children", "id": 11, "ids": [12]],
                ["op": "children", "id": 10, "ids": [11]],
                ["op": "children", "id": 1, "ids": [10, 20]],
                ["op": "roots", "ids": [1]],
                ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
                ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 100.0],
                ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 50.0],
                ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 120.0, "h": 24.0],
                ["op": "frame", "id": 20, "x": 0.0, "y": 120.0, "w": 390.0, "h": 100.0],
            ]))
            window.layoutIfNeeded()

            let survivor = try XCTUnwrap(p.views[12])
            let target = try XCTUnwrap(p.views[20])
            let destroyOps: [[String: Any]] = [["op": "destroy", "id": 11], ["op": "destroy", "id": 10]]
            let moveOps: [[String: Any]] = [["op": "children", "id": 20, "ids": [12]], ["op": "children", "id": 1, "ids": [20]]]
            p.apply(wireBatch(destroyFirst ? (destroyOps + moveOps) : (moveOps + destroyOps)))
            window.layoutIfNeeded()

            XCTAssertNil(p.views[10])
            XCTAssertNil(p.views[11])
            XCTAssertTrue(p.views[12] === survivor, "reparented child remains live")
            XCTAssertTrue(survivor.superview === target.container, "reparented child is mounted in surviving parent")
            XCTAssertTrue(survivor.window === window, "reparented child remains attached to window")
        }
    }

    /// Destroying a card whose nested `input` holds first responder resigns focus
    /// cleanly while detaching only the card root once.
    func testSubtreeDestroyResignsFocusedDescendantFieldCleanly() throws {
        let (session, window) = makeSession(label: "destroy-focus")
        defer { session.destroy() }
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 11, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 12, "kind": "input", "props": ["value": "hello"]],
            ["op": "children", "id": 11, "ids": [12]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 80.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 60.0],
            ["op": "frame", "id": 12, "x": 8.0, "y": 8.0, "w": 240.0, "h": 40.0],
        ]))
        window.layoutIfNeeded()

        let field = try XCTUnwrap(p.views[12]?.field)
        XCTAssertTrue(field.becomeFirstResponder())
        XCTAssertTrue(field.isFirstResponder)

        var detached: [UInt32] = []
        DeferredDetaches.onDetachForTests = { detached.append($0.id) }
        p.apply(wireBatch([
            ["op": "destroy", "id": 12],
            ["op": "destroy", "id": 11],
            ["op": "destroy", "id": 10],
        ]))
        DeferredDetaches.onDetachForTests = nil

        XCTAssertEqual(detached, [10], "only card root detached")
        XCTAssertFalse(field.isFirstResponder, "focused descendant field resigned cleanly")
        XCTAssertNil(p.views[10])
        XCTAssertNil(p.views[12])
    }

    /// Multiple leaving cards detach once per card root, and flat leaves still
    /// clean up through `FlatLeaves.destroy` without affecting subtree detachment.
    func testSubtreeDestroyHandlesMultipleSiblingCardsAndFlatLeaves() throws {
        let (session, window) = makeSession(label: "destroy-multi-flat")
        defer { session.destroy() }
        let p = session.presenter
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            // Flat leaf child (inert plain view with background color only)
            ["op": "create", "id": 50, "kind": "view", "style": ["background_color": [200.0, 200.0, 210.0, 255.0]]],
            ["op": "frame", "id": 50, "x": 0.0, "y": 0.0, "w": 100.0, "h": 20.0],
        ]
        var cardRoots: [Int] = []
        var allDestroyIds: [Int] = [50]
        for c in 0..<3 {
            let rootId = 200 + c * 100
            cardRoots.append(rootId)
            let (cardOps, ids) = buildCardOps(rootId: rootId, childBase: rootId + 1, count: 40)
            ops += cardOps
            allDestroyIds += ids
        }
        ops.append(["op": "children", "id": 1, "ids": [50] + cardRoots])
        p.apply(wireBatch(ops))
        window.layoutIfNeeded()

        var detached: [UInt32] = []
        DeferredDetaches.onDetachForTests = { detached.append($0.id) }
        p.apply(wireBatch(allDestroyIds.reversed().map { ["op": "destroy", "id": $0] }))
        DeferredDetaches.onDetachForTests = nil

        XCTAssertEqual(Set(detached), Set(cardRoots.map(UInt32.init)), "exactly 3 card roots detached for 120 views")
        XCTAssertEqual(detached.count, 3)
        XCTAssertTrue(p.flats.leaves.isEmpty, "flat leaf destroyed cleanly")
    }

    /// Sets up a covered virtualized list fixture on `session` ready for fill-alignment tests.
    private func makeCoveredListSession(label: String, in scene: UIWindowScene? = nil) -> (ExactSession, UIWindow) {
        let (session, window) = makeSession(label: label, size: CGSize(width: 390, height: 600), in: scene)
        let p = session.presenter
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "collections", "items": [[
                "view": 1, "revision": 1, "scrollSequence": 0,
                "count": 50, "totalExtent": 3000.0, "pending": false,
                "rows": (0..<10).map { ["view": 10 + $0, "root": 10 + $0, "epoch": 1, "index": $0, "size": 60.0, "measured": true] },
                "correction": NSNull(),
            ]]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 11, "kind": "view"],
            ["op": "frame", "id": 11, "x": 0.0, "y": 60.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "frame", "id": 12, "x": 0.0, "y": 120.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 13, "kind": "view"],
            ["op": "frame", "id": 13, "x": 0.0, "y": 180.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 14, "kind": "view"],
            ["op": "frame", "id": 14, "x": 0.0, "y": 240.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 15, "kind": "view"],
            ["op": "frame", "id": 15, "x": 0.0, "y": 300.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 16, "kind": "view"],
            ["op": "frame", "id": 16, "x": 0.0, "y": 360.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 17, "kind": "view"],
            ["op": "frame", "id": 17, "x": 0.0, "y": 420.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 18, "kind": "view"],
            ["op": "frame", "id": 18, "x": 0.0, "y": 480.0, "w": 390.0, "h": 60.0],
            ["op": "create", "id": 19, "kind": "view"],
            ["op": "frame", "id": 19, "x": 0.0, "y": 540.0, "w": 390.0, "h": 60.0],
            ["op": "children", "id": 1, "ids": Array(10..<20)],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "content", "id": 1, "w": 390.0, "h": 3000.0],
        ]))
        window.layoutIfNeeded()
        p.scrollPump.reset()
        XCTAssertTrue(p.collections.covers(1), "list fixture covers its viewport")
        // Keep the wait's bound out of the tests that are not about it: no frame comes here unless a test brings one
        session.published.aligner.waitBoundOverrideForTests = 3600
        return (session, window)
    }

    private func makeRowBatch(id: Int) -> Batch {
        wireBatch([
            ["op": "create", "id": id, "kind": "view", "handlers": ["press"]],
            ["op": "frame", "id": id, "x": 0.0, "y": 600.0, "w": 390.0, "h": 60.0],
        ])
    }

    /// A late-arriving async fill (> frameDuration/3 past the scroll callback) while UIKit scrolls waits for UIKit's
    /// next UI update of the viewport and lands in it, before the update dispatches its events. It asks nothing of
    /// the app's clock, whose display link would run through the scroll (iOS and tvOS 18).
    func testLateFillWhileUIKitScrollsLandsInItsNextUpdateAndAsksNoDisplayLink() throws {
        guard #available(iOS 18, *) else { throw XCTSkip("UIUpdateLink needs iOS 18") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "UIKit runs UI updates for a scene's windows") }
        let prevAsync = ExactSession.asyncFills
        ExactSession.asyncFills = true
        defer { ExactSession.asyncFills = prevAsync }

        let (session, _) = makeCoveredListSession(label: "align-update", in: scene)
        defer { session.destroy() }
        let p = session.presenter, aligner = session.published.aligner
        var now: TimeInterval = 100.0
        p.scrollPump.clock = { now }
        aligner.scrollingOverrideForTests = true
        aligner.frameDurationOverrideForTests = 1.0 / 120.0
        p.scrollPump.scrolled(p.views[1])
        now = 100.0045

        // Whether the update that is running has dispatched its events, heard from before the fill parks
        var eventsDispatched = false
        let updates = UIUpdateLink(view: p.viewport)
        updates.addAction(to: .afterEventDispatch) { _, _ in eventsDispatched = true }
        updates.addAction(to: .afterUpdateComplete) { _, _ in eventsDispatched = false }
        updates.isEnabled = true
        defer { updates.isEnabled = false }

        var landedIds: [UInt32] = [], landedInAnUpdate: Bool?, landedAfterEvents: Bool?
        session.onLandForTests = { kind, _ in
            guard case .fill(let view) = kind else { return }
            landedIds.append(view)
            landedInAnUpdate = UIUpdateInfo.current(for: p.viewport) != nil
            landedAfterEvents = eventsDispatched
        }
        session.publishFillForTests(1, makeRowBatch(id: 500), lease: session.runtime.completionLease)
        // The main queue's next block, after the one that parks the fill
        var askedTheAppClock: Bool?
        DispatchQueue.main.async { askedTheAppClock = aligner.asksAppClockForTests }
        waitForMainQueue("the late fill parks")
        XCTAssertEqual(aligner.deferredCountForTests, 1, "the late fill parks")
        XCTAssertEqual(askedTheAppClock, false, "the parked fill asks for no display link")

        // Nothing scrolls here, so the test asks UIKit for the update a scroll would bring
        updates.requiresContinuousUpdates = true
        waitFor("UIKit's next update of the viewport lands the fill") { !landedIds.isEmpty }
        XCTAssertEqual(landedIds, [1])
        XCTAssertEqual(landedInAnUpdate, true, "the fill lands in one of UIKit's updates")
        XCTAssertEqual(landedAfterEvents, false, "before the update dispatches its events")
        XCTAssertEqual(aligner.alignedLandCountForTests, 1)
        XCTAssertEqual(aligner.immediateLandCountForTests, 0)
        XCTAssertFalse(aligner.isArmedForTests, "the landing ends the wait")
        XCTAssertNotNil(p.views[500], "the fill's row is mounted")
    }

    /// A parked fill holds the session's timers and replies, so its wait is bounded: when no frame comes, as in a
    /// window UIKit does not update, the fill lands two frames later in a main-queue turn.
    func testAParkedFillThatNoFrameComesForLandsAfterTwoFrames() throws {
        let prevAsync = ExactSession.asyncFills
        ExactSession.asyncFills = true
        defer { ExactSession.asyncFills = prevAsync }

        // A window of no scene gets no UI update
        let (session, _) = makeCoveredListSession(label: "align-bound")
        defer { session.destroy() }
        let p = session.presenter, aligner = session.published.aligner
        var now: TimeInterval = 100.0
        p.scrollPump.clock = { now }
        aligner.waitBoundOverrideForTests = nil
        aligner.scrollingOverrideForTests = true
        aligner.frameDurationOverrideForTests = 1.0 / 120.0
        p.scrollPump.scrolled(p.views[1])
        FrameClock.shared.drop(p.scrollPump)
        now = 100.0045

        var landedIds: [UInt32] = []
        session.onLandForTests = { kind, _ in if case .fill(let v) = kind { landedIds.append(v) } }
        session.publishFillForTests(1, makeRowBatch(id: 500), lease: session.runtime.completionLease)
        waitForMainQueue("the late fill parks")
        XCTAssertEqual(aligner.deferredCountForTests, 1, "the late fill parks")
        waitFor("the wait's bound lands the fill") { !landedIds.isEmpty }
        XCTAssertEqual(landedIds, [1])
        XCTAssertEqual(aligner.alignedLandCountForTests, 0, "no frame landed it")
        XCTAssertFalse(aligner.isArmedForTests, "the landing ends the wait")
        XCTAssertFalse(session.hasPublished())
        XCTAssertNotNil(p.views[500], "the fill's row is mounted")
    }

    /// The schedule of iOS and tvOS 17, which have no update link: the late fill waits for the app clock's next
    /// tick and lands first in it.
    func testLateFillDuringActiveScrollDefersToNextDisplayLinkTick() throws {
        let prevAsync = ExactSession.asyncFills
        ExactSession.asyncFills = true
        defer { ExactSession.asyncFills = prevAsync }

        let (session, _) = makeCoveredListSession(label: "align-late")
        defer { session.destroy() }
        let p = session.presenter
        var now: TimeInterval = 100.0
        p.scrollPump.clock = { now }
        session.published.aligner.usesAppClock = true
        session.published.aligner.scrollingOverrideForTests = true
        session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0 // 8.333 ms

        // Scroll callback marks frame start at t = 100.000.
        p.scrollPump.scrolled(p.views[1])
        FrameClock.shared.drop(p.scrollPump)

        // Fill completes late at t = 100.0045 (4.5 ms > 2.778 ms = frameDuration / 3).
        now = 100.0045
        var landedIds: [UInt32] = []
        session.onLandForTests = { kind, _ in if case .fill(let v) = kind { landedIds.append(v) } }
        session.publishFillForTests(1, makeRowBatch(id: 500), lease: session.runtime.completionLease)
        waitForMainQueue("queued landPublished runs and defers late fill")

        XCTAssertEqual(session.published.aligner.deferredCountForTests, 1, "late fill deferred")
        XCTAssertTrue(session.published.aligner.isArmedForTests, "one-shot FrameClock callback armed")
        XCTAssertTrue(session.hasPublished(), "fill waits in PublishedBatches until next frame")
        XCTAssertTrue(landedIds.isEmpty)
        XCTAssertNil(p.views[500])

        // Next display-link frame fires at t = 100.00833.
        now = 100.00833
        let link = try XCTUnwrap(FrameClock.shared.link)
        FrameClock.shared.fire(link)

        XCTAssertFalse(session.published.aligner.isArmedForTests, "one-shot disarms itself on fire")
        XCTAssertEqual(session.published.aligner.alignedLandCountForTests, 1)
        XCTAssertFalse(session.hasPublished())
        XCTAssertEqual(landedIds, [1])
        XCTAssertNotNil(p.views[500], "fill row mounted at start of next frame")
    }

    /// Early fills, non-scrolling fills, virtual-clock fills, sync-mode fills and
    /// uncovered gap rescues land at once.
    func testEarlyNonScrollingVirtualClockSyncModeAndUncoveredRescueLandImmediately() throws {
        let prevAsync = ExactSession.asyncFills
        defer { ExactSession.asyncFills = prevAsync }

        // A. Early in frame (1.5 ms <= 2.778 ms) lands immediately.
        do {
            ExactSession.asyncFills = true
            let (session, _) = makeCoveredListSession(label: "align-early")
            defer { session.destroy() }
            let p = session.presenter
            var now: TimeInterval = 200.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 200.0015
            session.publishFillForTests(1, makeRowBatch(id: 510), lease: session.runtime.completionLease)
            waitForMainQueue("early fill lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertEqual(session.published.aligner.immediateLandCountForTests, 1)
            XCTAssertFalse(session.published.aligner.isArmedForTests)
            XCTAssertNotNil(p.views[510])
        }

        // B. Not scrolling lands immediately even when late in frame.
        do {
            ExactSession.asyncFills = true
            let (session, _) = makeCoveredListSession(label: "align-idle")
            defer { session.destroy() }
            let p = session.presenter
            var now: TimeInterval = 210.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = false
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 210.005
            session.publishFillForTests(1, makeRowBatch(id: 511), lease: session.runtime.completionLease)
            waitForMainQueue("idle fill lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertNotNil(p.views[511])
        }

        // C. Virtual clock (`session.clock != nil`) lands immediately.
        do {
            ExactSession.asyncFills = true
            let (session, _) = makeCoveredListSession(label: "align-vclock")
            defer { session.destroy() }
            session.clock = 1000
            let p = session.presenter
            var now: TimeInterval = 220.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 220.005
            session.publishFillForTests(1, makeRowBatch(id: 512), lease: session.runtime.completionLease)
            waitForMainQueue("virtual clock fill lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertNotNil(p.views[512])
        }

        // D. Synchronous mode (`EXACT_FILL_SYNC=1` / `asyncFills == false`) lands immediately.
        do {
            ExactSession.asyncFills = false
            let (session, _) = makeCoveredListSession(label: "align-sync")
            defer { session.destroy() }
            let p = session.presenter
            var now: TimeInterval = 230.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 230.005
            session.publishFillForTests(1, makeRowBatch(id: 513), lease: session.runtime.completionLease)
            waitForMainQueue("sync fill mode lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertNotNil(p.views[513])
        }

        // E. Uncovered viewport gap (`!collections.covers(1)`) lands immediately.
        do {
            ExactSession.asyncFills = true
            let (session, _) = makeCoveredListSession(label: "align-uncovered")
            defer { session.destroy() }
            let p = session.presenter
            var now: TimeInterval = 240.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            // Jump far past the mounted rows (0..600) so viewport [1800, 2400] is uncovered.
            p.views[1]?.scrollView?.contentOffset.y = 1800
            XCTAssertFalse(p.collections.covers(1), "viewport gap is uncovered")
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 240.005
            session.publishFillForTests(1, makeRowBatch(id: 514), lease: session.runtime.completionLease)
            waitForMainQueue("uncovered rescue fill lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertNotNil(p.views[514])
        }

        // F. A viewport in no window, whose updates the aligner would not hear, lands immediately.
        do {
            ExactSession.asyncFills = true
            let (session, _) = makeCoveredListSession(label: "align-no-window")
            defer { session.destroy() }
            let p = session.presenter
            var now: TimeInterval = 260.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            p.viewport.removeFromSuperview()
            XCTAssertTrue(p.collections.covers(1), "the list still covers its port")
            now = 260.005
            session.publishFillForTests(1, makeRowBatch(id: 515), lease: session.runtime.completionLease)
            waitForMainQueue("a fill for a viewport in no window lands immediately")
            XCTAssertEqual(session.published.aligner.deferredCountForTests, 0)
            XCTAssertNotNil(p.views[515])
        }
    }

    /// `drainFill()`, non-fill publication arrival (strict sequence order),
    /// `scrollEnded()`, and `destroy()` immediately flush or disarm a deferred fill.
    func testDeferredFillFlushesOnDrainNonFillScrollEndAndDestroyPreservingOrder() throws {
        let prevAsync = ExactSession.asyncFills
        ExactSession.asyncFills = true
        defer { ExactSession.asyncFills = prevAsync }

        func parkLateFill(label: String, rowId: Int) -> (ExactSession, UIWindow) {
            let (session, window) = makeCoveredListSession(label: label)
            let p = session.presenter
            var now: TimeInterval = 300.0
            p.scrollPump.clock = { now }
            session.published.aligner.scrollingOverrideForTests = true
            session.published.aligner.frameDurationOverrideForTests = 1.0 / 120.0
            p.scrollPump.scrolled(p.views[1])
            FrameClock.shared.drop(p.scrollPump)
            now = 300.005
            session.publishFillForTests(1, makeRowBatch(id: rowId), lease: session.runtime.completionLease)
            waitForMainQueue("late fill parks")
            XCTAssertTrue(session.published.aligner.isArmedForTests)
            XCTAssertTrue(session.hasPublished())
            return (session, window)
        }

        // A. Synchronous `drainFill()` / `drainForRead()` flushes immediately.
        do {
            let (session, _) = parkLateFill(label: "flush-drain", rowId: 601)
            defer { session.destroy() }
            session.drainForRead()
            XCTAssertFalse(session.published.aligner.isArmedForTests)
            XCTAssertFalse(session.hasPublished())
            XCTAssertNotNil(session.presenter.views[601])
        }

        // B. Non-fill publication wakes deferral and preserves strict `Batch.sequence` order.
        do {
            let (session, _) = parkLateFill(label: "flush-nonfill", rowId: 602)
            defer { session.destroy() }
            var landedOrder: [UInt64] = []
            session.onLandForTests = { _, batch in landedOrder.append(batch.sequence) }
            session.noticesInFlight += 1
            session.publish(.notice, RuntimeCompletion(
                lease: session.runtime.completionLease,
                batch: wireBatch([["op": "create", "id": 603, "kind": "view"]])
            ))
            waitForMainQueue("non-fill wakes deferred fill in sequence order")
            XCTAssertFalse(session.published.aligner.isArmedForTests)
            XCTAssertFalse(session.hasPublished())
            XCTAssertEqual(landedOrder.count, 2)
            XCTAssertLessThan(landedOrder[0], landedOrder[1], "strict Batch.sequence ordering preserved")
            XCTAssertNotNil(session.presenter.views[602])
            XCTAssertNotNil(session.presenter.views[603])
        }

        // C. `scrollEnded()` flushes deferred fill immediately.
        do {
            let (session, _) = parkLateFill(label: "flush-scroll-end", rowId: 604)
            defer { session.destroy() }
            session.published.aligner.scrollingOverrideForTests = false
            session.presenter.scrollPump.scrollEnded()
            waitForMainQueue("scrollEnded flushes deferred fill")
            XCTAssertFalse(session.published.aligner.isArmedForTests)
            XCTAssertFalse(session.hasPublished())
            XCTAssertNotNil(session.presenter.views[604])
        }

        // D. `destroy()` ends the parked fill's wait.
        do {
            let (session, _) = parkLateFill(label: "flush-destroy", rowId: 605)
            session.destroy()
            XCTAssertFalse(session.published.aligner.isArmedForTests, "destroy ends the wait")
        }
    }
}
#endif
