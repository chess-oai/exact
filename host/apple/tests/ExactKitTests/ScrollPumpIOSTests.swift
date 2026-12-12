#if os(iOS)
import UIKit
import XCTest
import ExactCore
import ExactSurfaces
@testable import ExactKit
@testable import ExactImages
@testable import ExactCollections
@testable import ExactHeavyLeaves

/// A scroll asks the pump for work only when work is owed: a paragraph
/// without all its pixels, or a list's rows. A screen whose text is all
/// painted scrolls without asking for the end of a UI update.
final class ScrollPumpIOSTests: XCTestCase {
    private var window: UIWindow!

    /// A 400-point square window showing `p`'s viewport.
    private func mount(_ p: Presenter) {
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
    }

    /// Paragraphs below the port and within a port of it, 18 points apart,
    /// which workers prepare: owed while none has its pixels.
    private func belowThePort(_ ids: [Int]) -> [[String: Any]] {
        ids.flatMap { id in [
            ["op": "create", "id": id, "kind": "text", "props": ["text": "Paragraph \(id) below the port"], "style": ["font_size": 16.0]],
            ["op": "frame", "id": id, "x": 0.0, "y": 420.0 + Double(id - ids[0]) * 18, "w": 300.0, "h": 18.0],
        ] as [[String: Any]] }
    }

    private func fixture(_ label: String) -> ExactSession {
        let session = ExactApp.shared.makeSession(label: label)
        let p = session.presenter
        mount(p)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text",
             "props": ["text": "Sign in with your account"], "style": ["font_size": 16.0]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 100.0, "w": 300.0, "h": 40.0],
        ]))
        window.layoutIfNeeded(); p.viewport.layer.displayIfNeeded()
        p.views[2]?.layer.displayIfNeeded()
        drain(p)
        p.scrollPump.reset()
        return session
    }
    private func drain(_ p: Presenter) {
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        let end = Date().addingTimeInterval(2)
        while p.textRasters.inFlight > 0 && Date() < end { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
    }

    private func addLeadText(_ p: Presenter, ids: [Int]) {
        p.apply(wireBatch(belowThePort(ids) + [
            ["op": "children", "id": 1, "ids": [2] + ids],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
        ]))
        window.layoutIfNeeded()
        for id in ids { p.views[UInt32(id)]?.layer.displayIfNeeded() }
    }

    func testUntracedScrollFramesCreateNoSignpostIntervals() throws {
        guard !Presenter.signposts.isEnabled else { throw XCTSkip("Instruments enabled scroll tracing") }
        let session = fixture("pump-no-signpost-state")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter, node = try XCTUnwrap(p.views[1])
        node.applyStyle(["overflow_y": .string("scroll")])
        let scroll = try XCTUnwrap(node.scrollView)
        let intervals = p.scrollSignpostIntervals
        for _ in 0..<120 { node.scrollViewDidScroll(scroll) }
        XCTAssertEqual(p.scrollSignpostIntervals - intervals, 0)
        print("J untraced scroll_frames=120 signpost_intervals=\(p.scrollSignpostIntervals - intervals)")
    }

    func testAPaintedScrollBuildsNoTextSurfacesAndWalksNoTextIndex() throws {
        let session = fixture("pump-no-text-work")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        XCTAssertTrue(try XCTUnwrap(p.views[2]).textRasterSettled)
        p.apply(wireBatch(belowThePort([3])))
        p.apply(wireBatch([
            ["op": "create", "id": 4, "kind": "text", "props": ["text": ""]],
            ["op": "children", "id": 1, "ids": [2, 4]],
        ]))
        XCTAssertNil(p.views[3]?.window, "a pooled or detached paragraph stays in the text table")
        p.scrollPump.reset()
        XCTAssertTrue(p.owedText.isEmpty)
        let surfaces = p.textSurfaceBuilds, visits = p.textIndex.visits
        for _ in 0..<120 { p.scrollPump.scrolled(nil) }
        XCTAssertEqual(p.textSurfaceBuilds - surfaces, 0)
        XCTAssertEqual(p.textIndex.visits - visits, 0)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        print("J quiet frames=120 text_surfaces=\(p.textSurfaceBuilds - surfaces) text_index_walks=\(p.textIndex.visits - visits)")
    }

    func testAnUnpaintedParagraphEnteringTheWindowPaintsInThatScrollFrame() throws {
        let session = fixture("pump-attached-text")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        p.apply(wireBatch(belowThePort([3])))
        let node = try XCTUnwrap(p.views[3])
        node.frame.origin.y = 160
        XCTAssertFalse(node.textRasterReady)
        XCTAssertFalse(p.owedText.contains(3))
        p.root.addSubview(node)
        XCTAssertTrue(p.owedText.contains(3))
        XCTAssertFalse(node.textRasterReady)
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(node.textRasterReady, "no run-loop turn between attachment, scroll and the pixels")
        XCTAssertTrue(node.textRasterFrame.contains(p.textScrollportRect(node)))
        node.removeFromSuperview()
        node.dropTextRaster()
        XCTAssertFalse(p.owedText.contains(3))
        p.root.addSubview(node)
        XCTAssertTrue(p.owedText.contains(3))
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(node.textRasterReady)
        p.scrollPump.settle()
    }

    func testTextInARowBeyondItsOuterScrollportsLeadDoesNotAskForFrames() throws {
        let session = ExactApp.shared.makeSession(label: "pump-clipped-row")
        let p = session.presenter
        mount(p)
        defer { session.destroy(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_x": "scroll", "overflow_y": "hidden"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A title inside the row"], "style": ["font_size": 16]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "content", "id": 1, "w": 400, "h": 1400],
            ["op": "frame", "id": 2, "x": 0, "y": 1000, "w": 400, "h": 120],
            ["op": "content", "id": 2, "w": 600, "h": 120],
            ["op": "frame", "id": 3, "x": 20, "y": 10, "w": 250, "h": 32],
        ]))
        window.layoutIfNeeded()
        p.scrollPump.reset()
        let outer = try XCTUnwrap(p.views[1]?.scrollView), inner = try XCTUnwrap(p.views[2]?.scrollView)
        let title = try XCTUnwrap(p.views[3])
        XCTAssertTrue(title.canRasterText)
        XCTAssertTrue(p.owedText.contains(title.id))
        XCTAssertTrue(inner.bounds.contains(title.convert(title.bounds, to: inner)))

        let frameRequests = (1...6).filter { step in
            inner.contentOffset.x = CGFloat(step * 10)
            return p.scrollPump.asksForFrames
        }
        XCTAssertEqual(inner.contentOffset.x, 60)
        XCTAssertTrue(frameRequests.isEmpty, "movement in the inner scrollport must not queue work beyond the outer scrollport's lead")
        waitForMainQueue("the clipped row's scroll callbacks")
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertFalse(title.textRasterReady)

        outer.contentOffset.y = 400
        XCTAssertTrue(p.scrollPump.asksForFrames, "text within the outer scrollport's lead is eligible for prefetch")
        XCTAssertFalse(title.textRasterReady, "the row is still out of view")

        outer.contentOffset.y = 800
        let visible = p.textScrollportRect(title)
        XCTAssertFalse(visible.isEmpty)
        XCTAssertNotNil(title.textRasterLayer?.superlayer)
        XCTAssertTrue(title.textRasterReady && title.textRasterFrame.contains(visible), "the first visible frame has its text")
    }

    func testFallbackTextSkipsTheRasterPassAndReturnsWhenItCanRasterAgain() throws {
        let session = fixture("pump-fallback-text")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter, node = try XCTUnwrap(p.views[2])
        var style = node.style
        style["background_clip"] = .string("text")
        style["background_color"] = .array([.number(255), .number(0), .number(0), .number(255)])
        node.applyStyle(style)
        node.layer.displayIfNeeded()
        XCTAssertFalse(node.canRasterText)
        XCTAssertNil(node.textRaster)
        XCTAssertFalse(node.textRasterSettled)
        XCTAssertNotNil(node.layer.contents, "UIKit's backing store holds the fallback glyphs")
        let bitmap = try XCTUnwrap(Bitmap.blank(width: Int(node.bounds.width), height: Int(node.bounds.height)))
        let bytes = try XCTUnwrap(bitmap.bytes)
        func pixels() -> [UInt8] {
            bitmap.context.clear(node.bounds)
            node.layer.render(in: bitmap.context)
            return Array(UnsafeBufferPointer(start: bytes.assumingMemoryBound(to: UInt8.self), count: bitmap.bytesPerRow * bitmap.height))
        }
        let before = pixels()
        XCTAssertGreaterThan(stride(from: 3, to: before.count, by: 4).filter { before[$0] > 16 }.count, 50)
        p.scrollPump.reset()
        let surfaces = p.textSurfaceBuilds, visits = p.textIndex.visits
        for _ in 0..<120 { p.scrollPump.scrolled(nil) }
        XCTAssertEqual(p.textSurfaceBuilds - surfaces, 0)
        XCTAssertEqual(p.textIndex.visits - visits, 0)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertEqual(pixels(), before, "the scroll keeps the fallback glyphs")
        print("J fallback frames=120 text_surfaces=\(p.textSurfaceBuilds - surfaces) text_index_walks=\(p.textIndex.visits - visits)")
        node.applyStyle(["font_size": .number(16)])
        XCTAssertTrue(node.canRasterText)
        XCTAssertTrue(p.owedText.contains(node.id), "eligibility changes without a raster-ready transition")
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(node.textRasterReady, "the first eligible scroll frame paints the paragraph")
    }

    func testARequestAsksUntilASliceFindsNothingOwedAndAResetWithdrawsIt() {
        let session = fixture("pump-request")
        defer { session.destroy(); window.isHidden = true }
        let pump = session.presenter.scrollPump
        pump.requestText()
        XCTAssertTrue(pump.asksForFrames)
        pump.slice(until: .infinity)
        XCTAssertFalse(pump.asksForFrames, "the slice found no rows and no text owed")
        pump.requestText()
        pump.reset()
        XCTAssertFalse(pump.asksForFrames)
    }

    func testRasterMembershipFollowsFlowColumnsFailureCaptureAndCanvasAncestry() throws {
        ExactSurfaces.install()
        let session = fixture("pump-raster-eligibility")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter, node = try XCTUnwrap(p.views[2])
        node.applyFlow([["kind": "Circle", "cx": 0, "cy": 1000, "r": 10]])
        XCTAssertFalse(node.usesTextRaster)
        XCTAssertFalse(p.owedText.contains(2))
        XCTAssertFalse(p.paintVisibleText())
        node.applyFlow([])
        XCTAssertTrue(p.owedText.contains(2))
        node.applyColumns(["fragments": [[0, 0, 300, 40, 0, 1, 0, 0]]])
        XCTAssertFalse(node.usesTextRaster)
        XCTAssertFalse(p.owedText.contains(2))
        XCTAssertFalse(p.paintVisibleText())
        node.applyColumns([:])
        XCTAssertTrue(p.owedText.contains(2))
        p.paintVisibleText()
        let key = try XCTUnwrap(node.textRasterKey)
        let namespace = node.textRasterNamespace
        node.dropTextRaster()
        node.textRasterKey = key
        node.textRasterNamespace = namespace
        node.textRasterFailed = true
        XCTAssertFalse(p.owedText.contains(2), "allocation fallback draws through UIKit")
        XCTAssertFalse(p.paintVisibleText())
        node.textRasterFailed = false
        XCTAssertTrue(p.owedText.contains(2))
        Capture.capturing = true
        node.setNeedsDisplay(); node.layer.displayIfNeeded()
        Capture.capturing = false
        XCTAssertTrue(p.owedText.contains(2), "a temporary capture cannot withdraw next frame's raster work")
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(node.textRasterReady)
        let canvas = NodeView(id: 20, kind: "canvas", presenter: p)
        let parent = NodeView(id: 21, kind: "view", presenter: p)
        parent.frame = p.viewport.bounds
        p.root.addSubview(canvas)
        p.root.addSubview(parent)
        parent.addSubview(node)
        node.dropTextRaster()
        XCTAssertTrue(p.owedText.contains(2))
        try XCTUnwrap(canvas.overlay).addSubview(parent)
        XCTAssertFalse(p.owedText.contains(2), "moving an ancestor changes how its text paints")
        XCTAssertFalse(p.paintVisibleText())
        p.root.addSubview(parent)
        XCTAssertTrue(p.owedText.contains(2))
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(node.textRasterReady)
    }

    func testScrollerMembershipFollowsReparentingAndANewScrollContainer() throws {
        let p = Presenter()
        mount(p)
        defer { p.reset(); window.isHidden = true }
        let gradient: [String: Any] = ["linear": 180, "stops": [0, 255, 0, 0, 255, 1, 0, 0, 255, 255]]
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 11, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "create", "id": 13, "kind": "view",
             "style": ["background_image": gradient, "background_attachment": "fixed"]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 10, "ids": [12]],
            ["op": "roots", "ids": [10, 11]],
            ["op": "frame", "id": 10, "x": 0, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 11, "x": 200, "y": 0, "w": 200, "h": 200],
            ["op": "frame", "id": 12, "x": 0, "y": 0, "w": 100, "h": 100],
            ["op": "frame", "id": 13, "x": 0, "y": 0, "w": 100, "h": 50],
        ]))
        let a = try XCTUnwrap(p.views[10]?.scroll), b = try XCTUnwrap(p.views[11]?.scroll)
        let parent = try XCTUnwrap(p.views[12]), member = try XCTUnwrap(p.views[13])
        member.layer.displayIfNeeded()
        XCTAssertNotNil(member.boxGradient)
        XCTAssertTrue(p.gradientsMove(in: a))
        XCTAssertFalse(p.gradientsMove(in: b))
        b.content?.addSubview(parent)
        XCTAssertFalse(p.gradientsMove(in: a))
        XCTAssertTrue(p.gradientsMove(in: b))
        parent.applyStyle(["overflow_y": .string("scroll")])
        let inner = try XCTUnwrap(parent.scroll)
        XCTAssertTrue(p.gradientsMove(in: inner), "a container made after its children inherits their membership")
        p.noteFixedGradient(member, fixed: false)
        XCTAssertFalse(p.gradientsMove(in: inner))
        p.noteFixedGradient(member, fixed: true)
        XCTAssertTrue(p.gradientsMove(in: inner))
        member.removeFromSuperview()
        XCTAssertFalse(p.gradientsMove(in: inner))
    }

    func testFreedSlotsRefillBetweenSlices() throws {
        let session = fixture("pump-completions")
        defer { session.destroy() }
        let p = session.presenter, ids = Array(10..<30)
        RegionTextExecutor.queue.isSuspended = true
        defer { RegionTextExecutor.queue.isSuspended = false }
        addLeadText(p, ids: ids)
        p.refreshVisibleText()
        XCTAssertFalse(p.textRasters.hasRoom)
        let slots = p.textRasters.inFlight
        RegionTextExecutor.queue.isSuspended = false
        RegionTextExecutor.queue.waitUntilAllOperationsAreFinished()
        RegionTextExecutor.queue.isSuspended = true

        // Finished mailboxes still occupy the slots. Run a slice, then
        // consume two mailboxes in this turn, before their queued notifications.
        p.scrollPump.reset()
        p.scrollPump.requestText()
        p.scrollPump.slice(until: .infinity)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        for offset in 0..<2 {
            let node = try XCTUnwrap(p.views[UInt32(ids[offset])])
            XCTAssertTrue(p.textRasters.ensure(node, urgent: true))
            XCTAssertTrue(node.textRasterSettled)
            XCTAssertEqual(p.textRasters.inFlight, slots, "the freed slot starts another job in the completion's turn")
            XCTAssertNotNil(p.views[UInt32(ids[slots + offset])]?.textRasterKey)
            XCTAssertFalse(p.scrollPump.asksForFrames)
        }

        RegionTextExecutor.queue.isSuspended = false
        waitFor("the text settles") { ids.allSatisfy { p.views[UInt32($0)]?.textRasterSettled == true } }
        p.scrollPump.slice(until: .infinity)
        XCTAssertFalse(p.scrollPump.asksForFrames, "a slice that finds nothing owed asks for no more")
    }

    func testACompletionDuringATextWalkWaitsForItsClipGeometry() throws {
        let session = fixture("pump-text-walk")
        defer { session.destroy() }
        let p = session.presenter
        addLeadText(p, ids: [3])
        p.refreshVisibleText()
        drain(p)
        p.scrollPump.reset()
        let node = try XCTUnwrap(p.views[3])
        node.dropTextRaster()
        let clips = TextClips(p.viewport, soon: 0, reach: 0)
        p.textClips = clips
        p.textRasters.slotFreed?()
        p.textRasters.slotFreed?()
        XCTAssertTrue(p.textClips === clips)
        XCTAssertNil(node.textRasterKey, "a completion cannot nest another text walk")
        XCTAssertTrue(p.scrollPump.asksForFrames, "the next update's end hands out the slot")
        p.textClips = nil
        p.scrollPump.slice(until: .infinity)
        XCTAssertTrue(node.textRasterSettled)
    }

    func testACompletionDuringABatchLeavesTextForTheBatchsPass() throws {
        let session = fixture("pump-batch")
        defer { session.destroy() }
        let p = session.presenter
        addLeadText(p, ids: [3])
        drain(p)
        p.scrollPump.reset()
        let node = try XCTUnwrap(p.views[3])
        node.dropTextRaster()
        defer { p.onViewportFit = nil }
        var completed = false
        p.onViewportFit = {
            XCTAssertTrue(p.applying)
            p.textRasters.slotFreed?()
            XCTAssertNil(node.textRasterKey)
            XCTAssertFalse(p.scrollPump.asksForFrames)
            completed = true
        }
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["viewportFit": "cover"]]]))
        XCTAssertTrue(completed)
        XCTAssertTrue(p.scrollPump.asksForFrames, "the batch asks for its text pass")
        p.scrollPump.slice(until: .infinity)
        waitFor("the batch's text pass") { node.textRasterSettled }
    }

    func testAScrollOverPaintedTextAsksForNothing() throws {
        let session = fixture("pump-settled")
        defer { session.destroy() }
        let p = session.presenter
        XCTAssertTrue(try XCTUnwrap(p.views[2]).textRasterSettled)
        for _ in 0..<10 { p.scrollPump.scrolled(nil) }
        XCTAssertFalse(p.scrollPump.asksForFrames, "no update's end is asked for")
    }

    func testQuietFastTravelLimitsDecodesUntilItSlowsOrEnds() throws {
        let p = Presenter()
        mount(p)
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0,
                "count": 1000, "totalExtent": 100_000, "pending": false, "rows": []]]],
            ["op": "roots", "ids": [1]], ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "content", "id": 1, "w": 400, "h": 100_000],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scrollView)
        p.scrollPump.reset()
        node.scrollEnd = ScrollEnd(); node.scrollEnd?.live = true
        var time = CACurrentMediaTime()
        p.scrollPump.clock = { time }
        p.scrollPump.sampleScroll(node)
        time += 1.0 / 60
        scroll.contentOffset.y = 360
        let expectedTravelLimit = RasterWorkers.decodeLimit(
            cores: ProcessInfo.processInfo.activeProcessorCount,
            thermal: ProcessInfo.processInfo.thermalState,
            travelling: true)
        let expectedIdleLimit = RasterWorkers.decodeLimit(
            cores: ProcessInfo.processInfo.activeProcessorCount,
            thermal: ProcessInfo.processInfo.thermalState,
            travelling: false)
        XCTAssertGreaterThan(p.scrollPump.velocity(1), ScrollPump.fastTravel)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertTrue(RasterWorkers.shared.isTravelling, "quiet frames still hold the fast-travel cap")
        XCTAssertEqual(RasterWorkers.shared.activeDecodeLimit, expectedTravelLimit)
        p.scrollPump.slice(until: .infinity)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertTrue(RasterWorkers.shared.isTravelling, "asking for no more updates does not end travel")
        let fills = p.scrollPump.fillPasses, flushes = p.listHost.flushes
        time += 0.16
        XCTAssertEqual(p.scrollPump.velocity(1), 0)
        waitFor("the fast sample expires while the finger stays still") { !RasterWorkers.shared.isTravelling }
        XCTAssertEqual(RasterWorkers.shared.activeDecodeLimit, expectedIdleLimit)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertEqual(p.scrollPump.fillPasses, fills, "expiry needs no pump")
        XCTAssertEqual(p.listHost.flushes, flushes, "expiry sends no report")
        for _ in 0..<6 {
            time += 1.0 / 60
            scroll.contentOffset.y += 360
        }
        XCTAssertTrue(RasterWorkers.shared.isTravelling, "fresh travel limits decodes again")
        time += 1.0 / 60
        scroll.contentOffset.y += 1
        XCTAssertLessThan(p.scrollPump.velocity(1), ScrollPump.fastTravel)
        XCTAssertFalse(RasterWorkers.shared.isTravelling)
        for _ in 0..<3 {
            time += 1.0 / 60
            scroll.contentOffset.y += 360
        }
        XCTAssertGreaterThan(p.scrollPump.velocity(1), ScrollPump.fastTravel)
        XCTAssertTrue(RasterWorkers.shared.isTravelling)
        p.listHost.rested(1)
        XCTAssertFalse(RasterWorkers.shared.isTravelling, "rest clears the latch without another pump")
        time += 1.0 / 60
        scroll.contentOffset.y += 360
        time += 1.0 / 60
        scroll.contentOffset.y += 360
        XCTAssertTrue(RasterWorkers.shared.isTravelling)
        p.scrollPump.reset()
        XCTAssertFalse(RasterWorkers.shared.isTravelling)
    }

    func testRubberBandBounceKeepsZeroVelocityAtBothEndsAndResumesInRange() throws {
        let p = Presenter()
        mount(p)
        defer { p.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0,
                "count": 100, "totalExtent": 2000, "pending": false, "rows": []]]],
            ["op": "roots", "ids": [1]], ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "content", "id": 1, "w": 400, "h": 2000],
        ]))
        let node = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(node.scrollView)
        p.scrollPump.reset()
        var time = CACurrentMediaTime()
        p.scrollPump.clock = { time }

        // Top bounce: overscroll out, turn, spring return, and landing frame at 0.
        p.scrollPump.sampleScroll(node)
        for offset: CGFloat in [-80, -240, -160, -40, 0] {
            time += 1.0 / 120
            scroll.contentOffset.y = offset
            XCTAssertEqual(p.scrollPump.velocity(1), 0, "top bounce at \(offset) must not lead fill")
        }
        // In-range scrolling immediately after landing resumes velocity.
        time += 1.0 / 120
        scroll.contentOffset.y = 20
        XCTAssertGreaterThan(p.scrollPump.velocity(1), 0)

        // End bounce (max offset = 2000 - 400 = 1600): overscroll and landing frame.
        scroll.contentOffset.y = 1600
        p.scrollPump.reset()
        p.scrollPump.clock = { time }
        p.scrollPump.sampleScroll(node)
        for offset: CGFloat in [1700, 1840, 1720, 1630, 1600] {
            time += 1.0 / 120
            scroll.contentOffset.y = offset
            XCTAssertEqual(p.scrollPump.velocity(1), 0, "end bounce at \(offset) must not lead fill")
        }
        time += 1.0 / 120
        scroll.contentOffset.y = 1580
        XCTAssertLessThan(p.scrollPump.velocity(1), 0)

        // Adjusted content insets shift both ends of the scrollable range.
        scroll.contentInset = UIEdgeInsets(top: 60, left: 0, bottom: 40, right: 0)
        scroll.contentOffset.y = -60
        p.scrollPump.reset()
        p.scrollPump.clock = { time }
        p.scrollPump.sampleScroll(node)
        for offset: CGFloat in [-120, -90, -60] {
            time += 1.0 / 120
            scroll.contentOffset.y = offset
            XCTAssertEqual(p.scrollPump.velocity(1), 0, "inset top bounce at \(offset) must not lead fill")
        }
        time += 1.0 / 120
        scroll.contentOffset.y = -40
        XCTAssertGreaterThan(p.scrollPump.velocity(1), 0, "in-range travel inside top inset keeps velocity")
    }

    func testAScrollOverTextWithoutItsPixelsAsksForAPass() throws {
        let session = fixture("pump-owed")
        defer { session.destroy() }
        let p = session.presenter
        p.views[2]?.dropTextRaster()
        p.scrollPump.scrolled(nil)
        XCTAssertTrue(p.scrollPump.asksForFrames, "the pass that gives it its pixels")
    }

    /// While UIKit scrolls a scroller in its updates, which it does through
    /// a finger's drag and a deceleration, the update link only observes
    /// those updates (expo/exact#2180). Otherwise it requests them: at rest,
    /// and under a press, whose lift no callback reports.
    /// A scroller outside a window moves no more, whatever its flags say.
    func testTheUpdateLinkOnlyObservesWhileUIKitScrolls() throws {
        guard #available(iOS 18, *) else { throw XCTSkip("UIUpdateLink needs iOS 18") }
        let session = fixture("pump-link")
        defer { session.destroy() }
        let p = session.presenter
        final class Scroller: UIScrollView {
            var flung = false, dragged = false, touched = false
            override var isDecelerating: Bool { flung }
            override var isDragging: Bool { dragged }
            override var isTracking: Bool { touched }
        }
        let scroller = Scroller(frame: p.viewport.bounds)
        p.viewport.addSubview(scroller)
        defer { scroller.removeFromSuperview() }
        p.scrollPump.dragBegan(scroller)
        scroller.flung = true
        p.scrollPump.requestText()
        XCTAssertTrue(p.scrollPump.asksForFrames, "the text is owed a slice")
        XCTAssertFalse(p.scrollPump.requestsUpdates, "UIKit's deceleration runs the updates")
        // A finger catches the fling and holds
        scroller.touched = true
        scroller.dragged = true
        scroller.flung = false
        p.scrollPump.requestText()
        XCTAssertFalse(p.scrollPump.requestsUpdates, "UIKit runs its updates under a finger that holds a drag still too")
        p.viewport.removeFromSuperview()
        p.scrollPump.windowChanged()
        XCTAssertTrue(p.scrollPump.requestsUpdates, "outside a window UIKit moves it no more")
        window.addSubview(p.viewport)
        scroller.touched = false
        scroller.dragged = false
        p.scrollPump.scrollEnded()
        XCTAssertTrue(p.scrollPump.requestsUpdates, "at rest nothing else runs them")
        scroller.touched = true
        p.scrollPump.requestText()
        XCTAssertTrue(p.scrollPump.requestsUpdates, "a press that never drags lifts with no callback to request them again")
    }

    /// iOS and tvOS 17 have no `UIUpdateLink`: owed work takes frames from
    /// the app's one link there, asked once for the scroll and at no rate of
    /// its own, and gives them up at the frame that finds nothing owed.
    func testWithoutAnUpdateLinkOwedWorkTakesTheAppsClockOnceAndLetsItGo() throws {
        let session = fixture("pump-clock")
        defer { session.destroy() }
        let p = session.presenter
        p.scrollPump.usesAppClock = true
        RegionTextExecutor.queue.isSuspended = true
        defer { RegionTextExecutor.queue.isSuspended = false }
        // Owed at every scroll while its worker cannot run, where a
        // paragraph painted before would take its kept pixels at the first
        p.apply(wireBatch(belowThePort([3]) + [
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        window.layoutIfNeeded(); p.views[3]?.layer.displayIfNeeded()
        var made: Set<Int> = []
        for _ in 0..<20 {
            p.scrollPump.scrolled(nil)
            XCTAssertTrue(FrameClock.shared.wants(p.scrollPump))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.005))
            made.insert(FrameClock.shared.linksMade)
        }
        XCTAssertEqual(made.count, 1, "the app's one link")
        if FrameClock.shared.asking == 1 << UInt64(FrameClock.Order.scroll.rawValue) {
            XCTAssertEqual(FrameClock.shared.rate, .default, "the scroll keeps the rate UIKit gives it")
        }
        RegionTextExecutor.queue.isSuspended = false
        waitFor("the paragraph's pixels") { p.views[3]?.textRasterSettled == true }
        FrameClock.shared.fire(try XCTUnwrap(FrameClock.shared.link))
        XCTAssertFalse(FrameClock.shared.wants(p.scrollPump), "a frame that finds nothing owed lets the clock go")
    }

    /// Text that waits only for a worker's slot asks for no updates: each
    /// slot that frees hands out the next paragraph, a dropped job's too.
    func testTextWaitingForAWorkersSlotAsksForNoFrames() throws {
        let session = ExactApp.shared.makeSession(label: "pump-slots")
        defer { session.destroy() }
        let p = session.presenter
        mount(p)
        // More paragraphs than there are slots
        let ids = Array(10..<30)
        RegionTextExecutor.queue.isSuspended = true
        defer { RegionTextExecutor.queue.isSuspended = false }
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view"]] + belowThePort(ids) + [
            ["op": "children", "id": 1, "ids": ids], ["op": "roots", "ids": [1]], ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0]]))
        window.layoutIfNeeded(); p.viewport.layer.displayIfNeeded()
        for id in ids { p.views[UInt32(id)]?.layer.displayIfNeeded() }
        p.scrollPump.reset()
        p.scrollPump.requestText()
        XCTAssertTrue(p.scrollPump.asksForFrames)
        p.scrollPump.slice(until: .infinity)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertFalse(p.textRasters.hasRoom, "every worker's slot is taken")
        // New words for every paragraph: the next pass drops the jobs in the
        // slots unstarted, and only their freed slots can ask for the passes
        // that give the paragraphs workers again
        p.apply(wireBatch(ids.map { ["op": "props", "id": $0, "set": ["text": "New words for paragraph \($0)"]] }))
        p.scrollPump.slice(until: .infinity)
        XCTAssertFalse(p.scrollPump.asksForFrames)
        XCTAssertFalse(p.textRasters.hasRoom, "every slot is still taken")
        let settled = { ids.allSatisfy { p.views[UInt32($0)]?.textRasterSettled == true } }
        XCTAssertFalse(settled())
        let slotFreed = p.textRasters.slotFreed
        defer { p.textRasters.slotFreed = slotFreed }
        var completions = 0, completionRequestedFrames = false
        p.textRasters.slotFreed = {
            slotFreed?()
            completions += 1
            completionRequestedFrames = completionRequestedFrames || p.scrollPump.asksForFrames
        }
        RegionTextExecutor.queue.isSuspended = false
        // Stuck: no worker in flight and no pass to come, with paragraphs still owed
        let stuck = { p.textRasters.inFlight == 0 && !p.scrollPump.asksForFrames && !settled() }
        waitFor("each freed slot asks for the pass that gives the next paragraph a worker", giveUp: stuck) {
            // This window is in no scene, where UIKit runs no update: run the slice a freed slot asked for
            if p.scrollPump.asksForFrames { p.scrollPump.slice(until: .infinity) }
            return settled() && !p.scrollPump.asksForFrames
        }
        XCTAssertGreaterThan(completions, 0)
        XCTAssertFalse(completionRequestedFrames, "a worker completion starts the next text job without asking for an update")
    }

    /// `ScrollPump` adopts the mounted screen's maximum refresh interval on `dragBegan`, and `recordFillCost` scales
    /// async fill cost estimates.
    func testPumpAdoptsScreenRefreshIntervalAndRecordsAsyncFillCost() throws {
        let session = ExactApp.shared.makeSession(label: "pump-refresh-and-cost")
        defer { session.destroy() }
        let p = session.presenter
        mount(p)
        let scroll = UIScrollView(frame: window.bounds)
        window.addSubview(scroll)
        defer { scroll.removeFromSuperview() }
        let expected = 1.0 / Double(max(1, window.screen.maximumFramesPerSecond))
        p.scrollPump.refreshInterval = 1.0 / 30.0
        p.scrollPump.dragBegan(scroll)
        XCTAssertEqual(p.scrollPump.refreshInterval, expected, accuracy: 0.0001,
                       "dragBegan syncs refreshInterval to the mounted screen's maximum refresh rate")
        XCTAssertEqual(p.scrollPump.sliceBudget, min(0.004, max(0.001, expected * 0.24)), accuracy: 0.0001)
        // Recording an async fill's main-thread apply cost updates the per-list row cost cleanly.
        p.scrollPump.recordFillCost(42, seconds: 0.0004, rows: 4)
        XCTAssertEqual(p.scrollPump.refreshInterval, expected, accuracy: 0.0001)
    }

    /// When an off-main `createOnly` fill lands during active travel (`travelled == true`) inside the
    /// retirement hysteresis band, unacknowledged row measurements alone must not force a synchronous
    /// `retireOwed` round-trip on the next slice; coming to rest still flushes them.
    func testOffMainFillLandingDuringTravelSkipsSynchronousRetireForUnacknowledgedMeasurements() throws {
        let session = ExactApp.shared.makeSession(label: "pump-travel-landed")
        defer { session.destroy() }
        let p = session.presenter
        mount(p)
        let host = try XCTUnwrap(p.collections as? CollectionHost)
        var offMainCalls = 0
        var syncFeedbackCalls = 0
        host.motion = { _ in 500.0 }
        host.onFill = { _, _ in offMainCalls += 1 }
        host.onFeedback = { _ in syncFeedbackCalls += 1 }
        let window: [String: Any] = [
            "built": [0.0, 900.0], "retire": [0.0, 900.0], "reveal": [0.0, 900.0],
            "edges": [0.0, 4000.0], "margin": [0.0, 0.0], "mask": 0, "leadSeconds": 0.25, "maxLead": 1000.0,
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "view"],
            ["op": "children", "id": 1, "ids": [10, 11]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 400.0, "h": 300.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 300.0, "w": 400.0, "h": 300.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 4000.0],
            ["op": "collections", "items": [[
                "view": 1, "revision": 1, "scrollSequence": 1, "count": 20, "totalExtent": 4000.0, "pending": false,
                "window": window,
                "rows": [
                    ["view": 10, "root": 10, "epoch": 1, "index": 0, "measured": false],
                    ["view": 11, "root": 11, "epoch": 1, "index": 1, "measured": false],
                ],
            ]]],
        ]))
        XCTAssertTrue(host.owns(1))

        // Seed `lastFacts` via an initial report so `same == true` enables `onFill` on the next slice.
        host.fillSlice(1, limit: 2)
        XCTAssertEqual(syncFeedbackCalls, 1, "first report without lastFacts runs synchronously")
        syncFeedbackCalls = 0

        // Scroll while travelling so `travelled == true` and the next `fillSlice` dispatches off-main `createOnly`.
        let sv = try XCTUnwrap(p.views[1]?.scroll)
        sv.contentOffset.y = 100
        host.changed(1, user: true)
        host.fillSlice(1, limit: 2)
        XCTAssertEqual(offMainCalls, 1, "fillSlice dispatches off-main build while travelling")
        p.apply(wireBatch([
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "children", "id": 1, "ids": [10, 11, 12]],
            ["op": "frame", "id": 12, "x": 0.0, "y": 600.0, "w": 400.0, "h": 300.0],
            ["op": "collections", "items": [[
                "view": 1, "revision": 2, "scrollSequence": 1, "count": 20, "totalExtent": 4000.0, "pending": false,
                "window": window,
                "rows": [
                    ["view": 10, "root": 10, "epoch": 1, "index": 0, "size": 300.0, "measured": true],
                    ["view": 11, "root": 11, "epoch": 1, "index": 1, "size": 300.0, "measured": true],
                    ["view": 12, "root": 12, "epoch": 1, "index": 2, "measured": false],
                ],
            ]]],
        ]))
        let added = host.landed(1, at: ProcessInfo.processInfo.systemUptime)
        XCTAssertEqual(added, 1, "landed reports newly added rows for async fill cost tracking")
        XCTAssertFalse(host.hasRetireOwed, "unacknowledged measurements alone must not force synchronous retireOwed during travel")
        XCTAssertEqual(syncFeedbackCalls, 0)

        // Coming to rest still flushes unacknowledged measurements.
        host.motion = { _ in nil }
        host.rested(1)
        host.fillSlice(1, limit: 2)
        XCTAssertEqual(offMainCalls + syncFeedbackCalls, 2, "coming to rest reports remaining unacknowledged measurements")
    }

    /// Pending heavy leaves drop `FrameClock` during user scrolling (expo/exact#2180), release at most one per
    /// coalesced post-scroll turn, release under a held drag via timer, and resume at `.default` rate at rest.
    func testHeavyLeavesDropDisplayLinkDuringScrollAndReleaseAtRest() throws {
        let session = ExactApp.shared.makeSession(label: "pump-heavy-leaves")
        defer { session.destroy(); window.isHidden = true }
        let p = session.presenter
        mount(p)
        let leaves = try XCTUnwrap(p.leaves as? HeavyLeaves)
        let savedSamples = HeavyLeaves.saveSamplesForTests()
        defer { HeavyLeaves.restoreSamplesForTests(savedSamples) }
        for _ in 0..<6 { HeavyLeaves.record("video", 1.0) }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 2400.0],
            ["op": "collections", "items": [["view": 1, "revision": 1, "scrollSequence": 0, "count": 50, "totalExtent": 2400.0, "pending": false, "rows": []]]],
        ]))
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 11, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 900.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
            ["op": "collections", "items": [["view": 1, "revision": 2, "scrollSequence": 0, "count": 50, "totalExtent": 2400.0, "pending": false,
                "rows": [["view": 10, "root": 10, "epoch": 1, "index": 15, "measured": true, "size": 60.0]]]]],
        ]))
        let list = try XCTUnwrap(p.views[1]), scroll = try XCTUnwrap(list.scroll), video = try XCTUnwrap(p.views[11])
        XCTAssertTrue(leaves.isPending(video), "far heavy leaf waits")
        XCTAssertFalse(FrameClock.shared.wants(leaves), "far heavy leaf asks for no display link at rest")

        // Exercise dragBegan dropping an active rest clock: bring two far leaves near at rest so the clock starts.
        p.apply(wireBatch([
            ["op": "create", "id": 12, "kind": "view"],
            ["op": "create", "id": 13, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 1, "ids": [10, 12]],
            ["op": "frame", "id": 12, "x": 0.0, "y": 960.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 13, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
        ]))
        let releasedBefore = leaves.released
        scroll.contentOffset.y = 850
        waitForMainQueue("post-scroll pass at rest starts FrameClock for the second near leaf")
        XCTAssertEqual(leaves.released, releasedBefore + 1, "post-scroll pass releases exactly one near leaf")
        XCTAssertTrue(FrameClock.shared.wants(leaves), "remaining near leaf at rest takes FrameClock")

        final class MovingScroll: UIScrollView {
            var fakeDragging = false
            override var isDragging: Bool { fakeDragging }
        }
        let fake = MovingScroll(frame: window.bounds)
        window.addSubview(fake)
        defer { fake.removeFromSuperview() }
        fake.fakeDragging = true
        p.scrollPump.dragBegan(fake)
        XCTAssertFalse(FrameClock.shared.wants(leaves), "dragBegan drops a running HeavyLeaves FrameClock")
        leaves.batchApplied(moved: true)
        XCTAssertFalse(FrameClock.shared.wants(leaves), "batchApplied must not start FrameClock while scrolling")

        // Move two far leaves into view while scrolling: neither builds inside scrollViewDidScroll;
        // the coalesced post-scroll pass builds exactly one, and scrollEnded resumes at `.default` rate.
        p.apply(wireBatch([
            ["op": "create", "id": 14, "kind": "view"],
            ["op": "create", "id": 15, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "create", "id": 16, "kind": "view"],
            ["op": "create", "id": 17, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "children", "id": 14, "ids": [15]],
            ["op": "children", "id": 16, "ids": [17]],
            ["op": "children", "id": 1, "ids": [10, 12, 14, 16]],
            ["op": "frame", "id": 14, "x": 0.0, "y": 1600.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 15, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
            ["op": "frame", "id": 16, "x": 0.0, "y": 1660.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 17, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
        ]))
        let v15 = try XCTUnwrap(p.views[15]), v17 = try XCTUnwrap(p.views[17])
        XCTAssertTrue(leaves.isPending(v15))
        XCTAssertTrue(leaves.isPending(v17))
        XCTAssertFalse(FrameClock.shared.wants(leaves))
        let releasedBeforeMove = leaves.released
        scroll.contentOffset.y = 1500
        XCTAssertTrue(leaves.isPending(v15) && leaves.isPending(v17), "scrolled must not construct heavy leaves inside scrollViewDidScroll")
        XCTAssertFalse(FrameClock.shared.wants(leaves), "no display link while scrolling")
        waitForMainQueue("coalesced post-scroll heavy-leaf release")
        XCTAssertEqual(leaves.released, releasedBeforeMove + 1, "post-scroll pass releases exactly one near leaf")
        XCTAssertFalse(leaves.isPending(v15), "first near leaf realized")
        XCTAssertTrue(leaves.isPending(v17), "second near leaf waits for next turn")
        XCTAssertFalse(FrameClock.shared.wants(leaves), "no display link while another scroller still moves")
        fake.fakeDragging = false
        p.scrollPump.scrollEnded()
        XCTAssertTrue(FrameClock.shared.wants(leaves), "scrollEnded resumes paced release for a near pending leaf")
        if FrameClock.shared.asking == 1 << UInt64(FrameClock.Order.heavyLeaves.rawValue) {
            XCTAssertEqual(FrameClock.shared.rate, .default, "rest release uses .default frame rate, never pinning ProMotion")
        }
        FrameClock.shared.fire(try XCTUnwrap(FrameClock.shared.link))
        XCTAssertFalse(leaves.isPending(v17), "one FrameClock tick at rest realizes the near heavy leaf")
        XCTAssertFalse(FrameClock.shared.wants(leaves), "FrameClock drops once no near heavy leaf waits")

        // Held drag / blocked motion: when motion stays active without new scroll callbacks,
        // the still timer releases a waiting near leaf after `ScrollPump.travelLifetime` with no FrameClock.
        p.apply(wireBatch([
            ["op": "create", "id": 18, "kind": "view"],
            ["op": "create", "id": 19, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "children", "id": 18, "ids": [19]],
            ["op": "children", "id": 1, "ids": [10, 12, 14, 16, 18]],
            ["op": "frame", "id": 18, "x": 0.0, "y": 2100.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 19, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
        ]))
        let v19 = try XCTUnwrap(p.views[19])
        XCTAssertTrue(leaves.isPending(v19))
        fake.fakeDragging = true
        p.scrollPump.dragBegan(fake)
        // Put two near leaves at y=2100..2160 so the post-scroll pass leaves the second waiting for the still timer.
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 21, "kind": "video", "props": ["muted": "true", "playsinline": "true"], "style": ["width": 80, "height": 40]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 1, "ids": [10, 12, 14, 16, 18, 20]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 2160.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 80.0, "h": 40.0],
        ]))
        let v21 = try XCTUnwrap(p.views[21])
        XCTAssertTrue(leaves.isPending(v21))
        scroll.contentOffset.y = 2000
        waitForMainQueue("post-scroll pass releases first leaf and arms still timer for second")
        XCTAssertFalse(leaves.isPending(v19))
        XCTAssertTrue(leaves.isPending(v21))
        XCTAssertFalse(FrameClock.shared.wants(leaves))
        waitFor("still timer realizes waiting near leaf while drag holds", cap: 2) {
            !leaves.isPending(v21) && !FrameClock.shared.wants(leaves)
        }
        fake.fakeDragging = false
        p.scrollPump.scrollEnded()
    }

    /// At rest, when the only owed rows wait for `exact.owner` (`waitingForOwner`) or for an off-main
    /// fill slice in flight (`filling?() == true`), the pump neither requests continuous `UIUpdateLink`
    /// updates nor burns empty `fillCollections` passes; ending either wait resumes scheduling at once.
    func testPumpDoesNotRequestIdleUpdatesWhileWaitingForOwnerOrOffMainFillAndResumesOnCompletion() throws {
        // Use a bare `Presenter` (not an unstarted `ExactSession`) so Core Animation's first draw
        // during `waitFor` does not trigger session activation and owner jobs behind the test's back.
        let p = Presenter()
        defer { p.reset(); window.isHidden = true }
        mount(p)
        p.apply(wireBatch([
            ["op": "create", "id": 100, "kind": "view"],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "list", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view"],
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "children", "id": 2, "ids": [20]],
            ["op": "children", "id": 100, "ids": [1, 2]],
            ["op": "roots", "ids": [100]],
            ["op": "frame", "id": 100, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 200.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "content", "id": 1, "w": 400.0, "h": 2000.0],
            ["op": "content", "id": 2, "w": 400.0, "h": 2000.0],
            ["op": "collections", "items": [
                ["view": 1, "revision": 1, "scrollSequence": 0, "count": 40, "totalExtent": 2000.0, "pending": true,
                 "rows": [["view": 10, "root": 10, "epoch": 1, "index": 0, "measured": true, "size": 200.0]]],
                ["view": 2, "revision": 1, "scrollSequence": 0, "count": 40, "totalExtent": 2000.0, "pending": true,
                 "rows": [["view": 20, "root": 20, "epoch": 1, "index": 0, "measured": true, "size": 200.0]]],
            ]],
        ]))
        window.layoutIfNeeded()
        // Complete the initial facts reports so later slices take the off-main `onFill` path,
        // and drain any boot text work so only collection rows are owed.
        let host = p.listHost, pump = p.scrollPump
        var inFlight = false
        var offMainViews: [UInt32] = []
        host.onFeedback = { _ in }
        host.settle()
        host.onFill = { view, _ in inFlight = true; offMainViews.append(view) }
        host.filling = { inFlight }
        host.drain = {}
        host.fillPending = []
        pump.slice(until: .infinity)
        XCTAssertFalse(pump.asksForFrames)
        XCTAssertFalse(pump.requestsUpdates)

        // 1. Off-main fill in flight while another list still sits in `fillPending`:
        // starting the first slice drops `asksForFrames`/`requestsUpdates` until `landed` finishes.
        host.fillPending = [1, 2]
        pump.requestFill()
        XCTAssertTrue(pump.asksForFrames)
        XCTAssertTrue(pump.requestsUpdates)
        pump.slice(until: .infinity)
        XCTAssertTrue(inFlight)
        XCTAssertEqual(offMainViews, [1])
        XCTAssertTrue(host.fillPending.contains(2), "list 2 still waits while list 1 builds off main")
        XCTAssertFalse(pump.asksForFrames, "must not ask for frames while an off-main slice is in flight")
        XCTAssertFalse(pump.requestsUpdates, "must not request UIUpdateLink continuous updates while waiting on an off-main slice")
        let passesWhileFilling = pump.fillPasses
        pump.slice(until: .infinity)
        XCTAssertEqual(pump.fillPasses, passesWhileFilling, "slice skips fillCollections while filling is true")
        XCTAssertFalse(pump.asksForFrames)
        XCTAssertFalse(pump.requestsUpdates)

        // Even a stale/early-return `landed` (e.g., list 1 removed or missing fillLimits) wakes list 2 immediately.
        inFlight = false
        host.landed(999, at: ProcessInfo.processInfo.systemUptime)
        XCTAssertTrue(pump.asksForFrames, "landed must wake the pump when another list remains in fillPending")
        XCTAssertTrue(pump.requestsUpdates)

        // Finish list 1 via real `landed(1, ...)` while list 1 becomes quiet and list 2 still waits.
        inFlight = true
        pump.requestFill()
        XCTAssertFalse(pump.asksForFrames)
        inFlight = false
        host.landed(1, at: ProcessInfo.processInfo.systemUptime)
        XCTAssertTrue(pump.asksForFrames, "landed wakes the pump for remaining owed lists")
        XCTAssertTrue(pump.requestsUpdates)

        // 2. Waiting on `exact.owner` (`waitingForOwner`):
        // deferring drops `asksForFrames`/`requestsUpdates`; releasing the owner resumes immediately.
        waitFor("owner idle before deferral") { !Owner.shared.isBusy }
        let entered = DispatchSemaphore(value: 0), release = DispatchSemaphore(value: 0)
        Owner.shared.post {
            entered.signal()
            _ = release.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(entered.wait(timeout: .now() + 5), .success)
        XCTAssertTrue(host.deferIfOwnerBusy())
        XCTAssertTrue(host.waitingForOwner)
        XCTAssertFalse(pump.asksForFrames, "must not ask for frames while waiting for exact.owner")
        XCTAssertFalse(pump.requestsUpdates, "must not request continuous updates while waiting for exact.owner")
        let passesWhileOwnerBusy = pump.fillPasses
        pump.slice(until: .infinity)
        XCTAssertEqual(pump.fillPasses, passesWhileOwnerBusy, "slice skips fillCollections while waitingForOwner")
        XCTAssertFalse(pump.asksForFrames)
        XCTAssertFalse(pump.requestsUpdates)

        release.signal()
        waitFor("owner idle resumes deferred collection fill and re-enables pump") {
            !Owner.shared.isBusy && !host.waitingForOwner
        }
        XCTAssertTrue(pump.asksForFrames, "resumeAfterOwnerIdle wakes the pump for remaining fillPending")
        XCTAssertTrue(pump.requestsUpdates)

        // 3. If `resumeAfterOwnerIdle` runs while a batch is open (`batchDepth > 0`), `endBatch` wakes the pump.
        let enteredBatch = DispatchSemaphore(value: 0), releaseBatch = DispatchSemaphore(value: 0)
        Owner.shared.post {
            enteredBatch.signal()
            _ = releaseBatch.wait(timeout: .now() + 5)
        }
        XCTAssertEqual(enteredBatch.wait(timeout: .now() + 5), .success)
        XCTAssertTrue(host.deferIfOwnerBusy())
        XCTAssertFalse(pump.asksForFrames)
        host.beginBatch(wireBatch([]))
        releaseBatch.signal()
        waitFor("owner idle clears waitingForOwner while batch is open") {
            !Owner.shared.isBusy && !host.waitingForOwner
        }
        XCTAssertFalse(pump.asksForFrames, "pump stays off until the open batch ends")
        XCTAssertFalse(pump.requestsUpdates)
        let passesDuringBatch = pump.fillPasses
        pump.requestFill()
        pump.slice(until: .infinity)
        XCTAssertEqual(pump.fillPasses, passesDuringBatch, "slice skips fillCollections while a collection batch is open")
        XCTAssertFalse(pump.asksForFrames, "schedule does not re-enable the pump while a collection batch is open")
        XCTAssertFalse(pump.requestsUpdates)
        host.endBatch()
        XCTAssertTrue(pump.asksForFrames, "endBatch wakes the pump when fillPending remains after batch close")
        XCTAssertTrue(pump.requestsUpdates)
    }

    func testUpdateEndPhaseFallsBackBeforeIOS26() {
        if #available(iOS 18, tvOS 18, *) {
            XCTAssertTrue(UIUpdateActionPhase.exactUpdateEnd(atLeast26: false) === UIUpdateActionPhase.afterCATransactionCommit)
            XCTAssertTrue(UIUpdateActionPhase.exactUpdateEnd(atLeast26: true) === UIUpdateActionPhase.afterUpdateComplete)
            if #available(iOS 26, tvOS 26, *) {
                XCTAssertTrue(UIUpdateActionPhase.exactUpdateEnd === UIUpdateActionPhase.afterUpdateComplete)
            } else {
                XCTAssertTrue(UIUpdateActionPhase.exactUpdateEnd === UIUpdateActionPhase.afterCATransactionCommit)
            }
        }
    }
}
#endif
