import ImageIO
import XCTest
import CExact
@testable import ExactKit
@testable import ExactImages
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Pictures off screen give up their room before a picture on screen is
/// decoded smaller than its box (LLP 1010 §6.3). The 32 MiB budget holds
/// seventeen 600 × 600 pictures (1.4 MiB each, 23.7 MiB) and leaves an
/// eighteenth's 8.5 MiB decode peak no room beside them.
final class RasterRoomTests: XCTestCase {
    /// A pushed route's picture planned while the route it covers still held
    /// the screen (UIKit keeps a covered route in the window until the push's
    /// transition ends) is reduced; once that route leaves the window, its
    /// pictures are let go of and the reduced one is decoded at its size.
    func testAPictureReducedBesideACoveredRouteGrowsOnceTheRouteLeavesTheWindow() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        let (thumbnails, viewer) = try reduceBeside(route, root, resolver, presenter, loader, window)

        route.removeFromSuperview()
        waitFor("the picture is decoded at its size") { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.contains { $0.raster == nil }, "the covered route's pictures made the room")
        XCTAssertTrue(entry(loader, viewer)["resolutionFallback"] is NSNull, "no longer reduced for budget")
        XCTAssertLessThanOrEqual(exact_raster_stats(loader.id).peak_bytes, loader.budget)
    }

    /// A scroll that takes the pictures beside a reduced one off screen makes
    /// its room, though no view leaves the window.
    func testAPictureReducedBesideOthersGrowsOnceAScrollTakesThemOffScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let (scroller, content) = makeScroller(in: presenter.viewport)
        let (thumbnails, viewer) = try reduceBeside(content, root, resolver, presenter, loader, window)

        scroll(scroller, to: 5_000)
        waitFor("the picture is decoded at its size", facts: {
            "\(viewer.raster?.image.image.width ?? 0) pixels, \(thumbnails.filter { $0.raster == nil }.count) let go"
        }) { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.contains { $0.raster == nil }, "the pictures scrolled off screen made the room")
        XCTAssertTrue(thumbnails.allSatisfy { $0.window != nil }, "no view left the window")
    }

    /// A reduced picture hidden when room appears is an ordinary picture off
    /// screen: shown again, it is decoded at its size.
    func testAReducedPictureHiddenWhileItsRoomAppearsGrowsOnceShown() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        let (_, viewer) = try reduceBeside(route, root, resolver, presenter, loader, window)

        // A pass runs while it is hidden, and another once the route leaves.
        viewer.isHidden = true
        waitForMainQueue()
        route.removeFromSuperview()
        waitForMainQueue()
        viewer.isHidden = false
        waitFor("the picture is decoded at its size", facts: { "\(viewer.raster?.image.image.width ?? 0) pixels" }) {
            viewer.raster?.image.image.width == 1000
        }
    }

    /// Pictures let go of to make room, which a pass ranked by where they were
    /// planned (on screen), are judged where they are: off screen, they stay
    /// let go of.
    func testPicturesLetGoOfForRoomAreNotAskedForAgainOffScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let scale = displayScale(window)
        let container = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(container)
        var thumbnails: [NodeView] = []
        for i in 0..<17 {
            let view = image(UInt32(i + 10), presenter, in: container, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
            thumbnails.append(view)
            try png(root, "thumbnail-\(i).png", side: 600, identity: i)
            XCTAssertTrue(loader.load(view, source: "thumbnail-\(i).png", resolver: resolver))
        }
        waitFor("the pictures land") { thumbnails.allSatisfy { $0.raster != nil } }
        container.frame.origin.y = 10_000

        let viewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: 1000 / scale, height: 1000 / scale))
        try png(root, "photo.png", side: 1000, identity: 99)
        XCTAssertTrue(loader.load(viewer, source: "photo.png", resolver: resolver))
        waitFor("the picture on screen is decoded at its size") { viewer.raster?.image.image.width == 1000 }
        // A picture never let go of keeps the request that delivered it.
        let asking = thumbnails.filter { loader.interests[$0.id]?.delivered == false && loader.testHasRequest($0.id) }.map(\.id)
        XCTAssertEqual(asking, [], "a picture let go of off screen asks for nothing")
        XCTAssertTrue(thumbnails.contains { loader.interests[$0.id]?.parked == true && $0.raster == nil }, "pictures off screen made the room")
    }

    /// A package picture waiting for its box gives up the picture it holds
    /// off screen; given its box there, it asks for nothing until it is on
    /// screen.
    func testAPackagePictureLetGoOfWhileItWaitsAsksAgainOnlyOnScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer {
            loader.pictures.testAdmit = nil; loader.pictures.testAsk = nil; loader.backend.testAfterInspect = nil
            finish(root, presenter, window, session)
        }
        let side = 600 / displayScale(window)
        let view = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        try png(root, "own.png", side: 600, identity: 1)
        XCTAssertTrue(loader.load(view, source: "own.png", resolver: resolver))
        waitFor("the picture lands") { view.raster != nil }
        let picture = try XCTUnwrap(CGImageSourceCreateWithURL(root.appendingPathComponent("own.png") as CFURL, nil)
            .flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
        loader.pictures.testAdmit = { source, _ in source.hasPrefix("photos:") ? ["extension": "photos", "scheme": "photos"] : nil }
        loader.pictures.testAsk = { _, _, _, _, done in done(.success(RasterInput.picture(picture))) }
        view.applyStyle(["display": .string("none")])
        XCTAssertTrue(loader.load(view, source: "photos:next", resolver: resolver))
        XCTAssertEqual(loader.testPictureWaits, 1, "its next source waits for its box")
        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertNil(view.raster)

        // A worker reads its header and, for a view that asked before then,
        // submits its decode (`askWants`) before this hook runs.
        let inspection = NSLock()
        var inspected = false
        loader.backend.testAfterInspect = { name in
            if name == "photos:next" { inspection.lock(); inspected = true; inspection.unlock() }
        }
        view.applyStyle(["display": .string("block")])
        waitFor("its header is read") { inspection.lock(); defer { inspection.unlock() }; return inspected }
        waitForMainQueue()
        XCTAssertEqual(loader.interests[view.id]?.parked, true, "it gave up its room")
        XCTAssertFalse(loader.testHasRequest(view.id), "off screen, it asks for no decode")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0)

        view.frame.origin.y = 0
        loader.resized(view)
        waitFor("on screen, its picture lands") { view.raster != nil }
    }

    /// A larger budget (a larger viewport) is room for a reduced picture,
    /// though no picture leaves the screen.
    func testAReducedPictureGrowsWhenTheBudgetGrows() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let (thumbnails, viewer) = try reduceBeside(presenter.viewport, root, resolver, presenter, loader, window)

        loader.fit(size: CGSize(width: 4_000, height: 4_000), scale: 1)
        XCTAssertGreaterThan(loader.budget, RasterLoader.minimumBudget)
        waitFor("the picture is decoded at its size") { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.allSatisfy { $0.raster != nil }, "pictures on screen keep theirs")
    }

    /// Layout asks a view to resize (`layoutSubviews`, `layout`). A view that
    /// let its picture go off screen asks for nothing then; laid out on
    /// screen, it takes the picture back and keeps the request for it, so
    /// letting it go again frees its bytes.
    func testAViewLaidOutAfterLettingItsPictureGoTakesItBackOnlyOnScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let side = 600 / displayScale(window)
        let view = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        try png(root, "away.png", side: 600, identity: 1)
        XCTAssertTrue(loader.load(view, source: "away.png", resolver: resolver))
        waitFor("the picture lands") { view.raster != nil }
        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertNil(view.raster)

        loader.resized(view)
        XCTAssertNil(view.raster, "laid out off screen, it takes nothing back")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0, "nor asks for its picture")

        view.frame.origin.y = 0
        loader.resized(view)
        XCTAssertNotNil(view.raster, "laid out on screen, it takes its picture at once")
        XCTAssertEqual(loader.interests[view.id]?.delivered, true)
        view.frame.origin.y = 10_000
        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0, "no request for it is left behind")
    }

    /// The pictures that would make room are held where no view shows them,
    /// as a flight holds its stand-in's: the reduced picture grows once they
    /// are let go of, though no view moves then.
    func testAPictureWhoseRoomIsHeldElsewhereGrowsOnceThatHoldEnds() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        let (thumbnails, viewer) = try reduceBeside(route, root, resolver, presenter, loader, window)
        var elsewhere = thumbnails.map(\.raster)

        route.removeFromSuperview()
        waitFor("the covered route's pictures are let go of") { thumbnails.contains { $0.raster == nil } }
        XCTAssertLessThan(try XCTUnwrap(viewer.raster?.image.image.width), 1000, "no room while their pixels are held")
        elsewhere.removeAll()
        waitFor("the picture is decoded at its size") { viewer.raster?.image.image.width == 1000 }
    }

    /// Off screen, a view whose next decode has not landed (a new size, here
    /// one the core's queue has no place for yet) still holds its last
    /// picture, and gives it up so a picture on screen is decoded at its size.
    func testAPictureAwaitingItsNextDecodeOffScreenMakesRoom() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { loader.testRequest = nil; finish(root, presenter, window, session) }
        var away: [NodeView] = []
        let scale = displayScale(window)
        for i in 0..<17 {
            let frame = CGRect(x: 0, y: 10_000 + CGFloat(i) * 700, width: 600 / scale, height: 600 / scale)
            let view = image(UInt32(i + 10), presenter, in: presenter.viewport, frame)
            away.append(view)
            try png(root, "away-\(i).png", side: 600, identity: i)
            XCTAssertTrue(loader.load(view, source: "away-\(i).png", resolver: resolver))
        }
        waitFor("the pictures off screen land") { away.allSatisfy { $0.raster != nil } }
        var waiting = Set<UInt64>()
        loader.testRequest = { [unowned loader] demand in
            if demand.view == 2 { return (exact_raster_request(loader.id, demand), nil) }
            waiting.insert(demand.view); return (0, 8)
        }
        for view in away {
            view.frame.size = CGSize(width: 400 / scale, height: 400 / scale)
            loader.resized(view)
        }
        XCTAssertEqual(waiting.count, away.count, "each asked for its new size and waits for the queue")
        XCTAssertTrue(away.allSatisfy { $0.raster?.image.image.width == 600 }, "each keeps its last picture meanwhile")

        let near = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
        try png(root, "near.png", side: 600, identity: 99)
        XCTAssertTrue(loader.load(near, source: "near.png", resolver: resolver))
        waitFor("the picture on screen is decoded at its size") { near.raster?.image.image.width == 600 }
        XCTAssertTrue(away.contains { $0.raster == nil }, "pictures off screen made the room")
        XCTAssertTrue(entry(loader, near)["resolutionFallback"] is NSNull, "not reduced for budget")
    }

    /// What making room lets go of. Of two views off screen, one shows the
    /// decode a view on screen shows, so letting it go frees nothing and it
    /// keeps its picture; the other lets its picture go though its next
    /// source waits for its box (a package picture under `display: none`).
    func testRoomIsMadeOnlyFromDecodesNoViewOnScreenShows() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { loader.pictures.testAdmit = nil; finish(root, presenter, window, session) }
        let side = 600 / displayScale(window)
        let shown = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: side, height: side))
        let twin = image(11, presenter, in: presenter.viewport, CGRect(x: 0, y: 20_000, width: side, height: side))
        let waiting = image(12, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        try png(root, "shared.png", side: 600, identity: 1)
        try png(root, "own.png", side: 600, identity: 2)
        for (view, source) in [(shown, "shared.png"), (twin, "shared.png"), (waiting, "own.png")] {
            XCTAssertTrue(loader.load(view, source: source, resolver: resolver))
        }
        waitFor("the pictures land") { [shown, twin, waiting].allSatisfy { $0.raster != nil } }
        let decode = { (view: NodeView) in (view.raster as? NativeRasterLease)?.decoded }
        XCTAssertTrue(decode(twin) === decode(shown), "one decode")
        loader.pictures.testAdmit = { source, _ in source.hasPrefix("photos:") ? ["extension": "photos", "scheme": "photos"] : nil }
        waiting.applyStyle(["display": .string("none")])
        XCTAssertTrue(loader.load(waiting, source: "photos:next", resolver: resolver))
        XCTAssertEqual(loader.testPictureWaits, 1, "its next source waits for its box")

        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertNotNil(twin.raster, "a view on screen shows its decode")
        XCTAssertNil(waiting.raster, "its picture made the room")
    }

    /// A view off screen lets go of its request while a reveal holds that
    /// request's finished picture for a later pass: the picture goes too.
    func testAPictureStagedForARequestGoesWithTheRequest() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let scale = displayScale(window)
        let away = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: 600 / scale, height: 600 / scale))
        try png(root, "away.png", side: 600, identity: 1)
        XCTAssertTrue(loader.load(away, source: "away.png", resolver: resolver))
        waitFor("the picture lands") { away.raster != nil }
        away.frame.size = CGSize(width: 400 / scale, height: 400 / scale)
        loader.resized(away)
        let request = try XCTUnwrap(loader.interests[away.id]?.request)
        XCTAssertNotEqual(request, 0, "it asked for its new size")
        // The decode lands on a worker; the main turn that would take it
        // waits until this test's turn ends.
        XCTAssertEqual(finished(loader, request), 4, "its decode is ready")
        loader.reveal.stagedReady[request] = try XCTUnwrap(NativeRasterLease(exact_raster_take_ready(loader.id, request)))
        let stagedBytes = UInt64(try XCTUnwrap(loader.reveal.stagedReady[request]).decoded.residentBytes)
        XCTAssertGreaterThan(exact_raster_stats(loader.id).pinned_bytes, stagedBytes, "the view's picture and the staged one")

        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertTrue(loader.reveal.stagedReady.isEmpty, "the staged picture went with its request")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0, "nothing holds a picture")
    }

    /// A picture whose box asks for more room than the pictures on screen
    /// leave (the viewport shrank under them) waits on the budget, blank. Once
    /// the route holding them leaves the window, they make its room, and its
    /// first picture is at its size: the pixels they let go of count as room
    /// before their layers let go of them.
    func testAPictureWaitingOnTheBudgetIsDecodedAtItsSizeOnceTheCoveredRouteLeaves() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        loader.fit(size: CGSize(width: 4_000, height: 4_000), scale: 1)
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        let side = 1000 / displayScale(window)
        var covered: [NodeView] = []
        for i in 0..<10 {
            let view = image(UInt32(i + 10), presenter, in: route, CGRect(x: 0, y: 0, width: side, height: side))
            covered.append(view)
            try png(root, "covered-\(i).png", side: 1000, identity: i)
            XCTAssertTrue(loader.load(view, source: "covered-\(i).png", resolver: resolver))
        }
        waitFor("the route's pictures land") { covered.allSatisfy { $0.raster != nil } }
        loader.fit(size: CGSize(width: 320, height: 200), scale: 1)
        XCTAssertGreaterThan(exact_raster_stats(loader.id).pinned_bytes, loader.budget, "they hold more than the budget")
        let viewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: side, height: side))
        try png(root, "photo.png", side: 1000, identity: 99)
        XCTAssertTrue(loader.load(viewer, source: "photo.png", resolver: resolver))
        waitFor("it waits on the budget") {
            loader.interests[viewer.id].map { $0.request != 0 && exact_raster_status(loader.id, $0.request) == 2 } == true
        }
        // The pass its wait woke has run: nothing else moves before the route leaves.
        waitForMainQueue()
        XCTAssertNil(viewer.raster)

        route.removeFromSuperview()
        waitFor("its picture lands", facts: { "\(covered.filter { $0.raster != nil }.count) pictures held" }) { viewer.raster != nil }
        XCTAssertEqual(viewer.raster?.image.image.width, 1000, "its first picture is at its size")
    }

    /// A view that let its picture go off screen stays so through
    /// `display: none` and back: shown off screen, it asks for nothing.
    func testAPictureLetGoOfStaysLetGoOfThroughDisplayNone() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let side = 600 / displayScale(window)
        let view = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        try png(root, "away.png", side: 600, identity: 1)
        XCTAssertTrue(loader.load(view, source: "away.png", resolver: resolver))
        waitFor("the picture lands") { view.raster != nil }
        XCTAssertGreaterThan(loader.release(1), 0)

        view.applyStyle(["display": .string("none")])
        loader.reconcile(.wake)
        view.applyStyle(["display": .string("block")])
        loader.reconcile(.wake)
        XCTAssertEqual(loader.interests[view.id]?.parked, true, "it gave up its room")
        XCTAssertFalse(loader.testHasRequest(view.id), "off screen, it asks for nothing")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0)

        view.frame.origin.y = 0
        loader.resized(view)
        waitFor("on screen, its picture lands") { view.raster != nil }
    }

    /// A package picture let go of off screen whose source changes (PhotoKit's
    /// final rendition after its thumbnail) asks for the new one only on screen.
    func testAPackagePictureLetGoOfAsksForItsChangedPictureOnlyOnScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer {
            loader.pictures.testAdmit = nil; loader.pictures.testAsk = nil; loader.backend.testAfterInspect = nil
            finish(root, presenter, window, session)
        }
        try png(root, "asset.png", side: 600, identity: 1)
        let picture = try XCTUnwrap(CGImageSourceCreateWithURL(root.appendingPathComponent("asset.png") as CFURL, nil)
            .flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
        loader.pictures.testAdmit = { source, _ in source.hasPrefix("photos:") ? ["extension": "photos", "scheme": "photos"] : nil }
        loader.pictures.testAsk = { _, _, _, _, done in done(.success(RasterInput.picture(picture))) }
        let side = 600 / displayScale(window)
        let view = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        XCTAssertTrue(loader.load(view, source: "photos:asset", resolver: resolver))
        waitFor("the picture lands") { view.raster != nil }
        XCTAssertGreaterThan(loader.release(1), 0)

        // A worker reads the changed source's header and, for a view that
        // asked before then, submits its decode (`askWants`) before this hook runs.
        let inspection = NSLock()
        var inspected = false
        loader.backend.testAfterInspect = { name in
            if name == "photos:asset" { inspection.lock(); inspected = true; inspection.unlock() }
        }
        loader.pictureChanged("photos:asset")
        waitFor("its header is read") { inspection.lock(); defer { inspection.unlock() }; return inspected }
        waitForMainQueue()
        XCTAssertEqual(loader.interests[view.id]?.parked, true, "it gave up its room")
        XCTAssertFalse(loader.testHasRequest(view.id), "off screen, it asks for no decode")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0)

        view.frame.origin.y = 0
        loader.resized(view)
        waitFor("on screen, its picture lands") { view.raster != nil }
    }

    /// A reduced picture flying in a shared-element flight is the flight's
    /// stand-in: off screen, it keeps its picture until the flight lands, and
    /// the layout it lands in plans it again.
    func testAReducedPictureKeepsItsPictureWhileItFlies() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let (_, viewer) = try reduceBeside(presenter.viewport, root, resolver, presenter, loader, window)
        viewer.flightLook = FlightLook(image: viewer.bounds)
        viewer.frame.origin.y = 10_000
        loader.lookForRoom()
        loader.reconcile(.wake)
        waitForMainQueue()
        XCTAssertNotNil(viewer.raster, "flying, it keeps its picture")
        XCTAssertEqual(loader.interests[viewer.id]?.delivered, true)

        viewer.flightLook = nil
        loader.resized(viewer)
        waitFor("landed off screen, it lets its picture go") { loader.interests[viewer.id]?.parked == true && viewer.raster == nil }
    }

    /// A layout that moves the pictures beside a reduced one off screen,
    /// though nothing scrolls or leaves the window, makes its room: the
    /// look for room follows the batch.
    func testAPictureReducedBesideOthersGrowsOnceALayoutMovesThemOffScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let rows = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(rows)
        let (thumbnails, viewer) = try reduceBeside(rows, root, resolver, presenter, loader, window)

        rows.frame.origin.y = 10_000
        loader.finishBatchReveal()
        waitFor("the picture is decoded at its size") { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.contains { $0.raster == nil }, "the pictures moved off screen made the room")
    }

    /// Pictures let go of off screen come back once a layout alone moves them
    /// on screen, though no picture is reduced or waits on the budget.
    func testPicturesLetGoOfComeBackOnceALayoutMovesThemOnScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let rows = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(rows)
        let (thumbnails, viewer) = try reduceBeside(rows, root, resolver, presenter, loader, window)

        rows.frame.origin.y = 10_000
        loader.finishBatchReveal()
        waitFor("the picture is decoded at its size") { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(loader.room.reduced.isEmpty, "no picture is reduced")
        XCTAssertEqual(exact_raster_stats(loader.id).waiting_budget, 0, "no request waits on the budget")
        XCTAssertTrue(thumbnails.contains { loader.interests[$0.id]?.parked == true && $0.raster == nil })

        rows.frame.origin.y = 0
        loader.finishBatchReveal()
        waitFor("the pictures let go of come back on screen", facts: {
            "\(thumbnails.filter { $0.raster != nil }.count)/\(thumbnails.count) shown, \(thumbnails.filter { loader.interests[$0.id]?.parked == true }.count) let go"
        }) { thumbnails.allSatisfy { $0.raster != nil && loader.interests[$0.id]?.parked == false } }
    }

    /// A reduced picture whose whole decode fits only once its own pixels go
    /// shows a smaller picture meanwhile, which leaves that room, and grows
    /// to its size: it neither stops short of it nor goes blank.
    func testAPictureWhoseDecodeNeedsItsOwnRoomGrowsThroughASmallerOne() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        // At 1,280 px its decode peaks at 31.3 MiB of the 32 MiB budget.
        let (thumbnails, viewer) = try reduceBeside(route, root, resolver, presenter, loader, window, viewerSide: 1280)
        let reduced = try XCTUnwrap(viewer.raster?.image.image.width)

        route.removeFromSuperview()
        var widths = [reduced]
        waitFor("the picture grows to its size", facts: { "widths \(widths)" }) {
            let width = viewer.raster?.image.image.width ?? 0
            if widths.last != width { widths.append(width) }
            return width == 1280
        }
        XCTAssertFalse(widths.contains(0), "it never went blank: \(widths)")
        XCTAssertTrue(widths.contains { $0 < reduced }, "a smaller picture held its place: \(widths)")
        XCTAssertTrue(thumbnails.allSatisfy { $0.raster == nil }, "the covered pictures made room")
        XCTAssertLessThanOrEqual(exact_raster_stats(loader.id).peak_bytes, loader.budget)
    }

    /// A picture waiting blank on the budget is decoded at its size once a
    /// scroll beside it takes the pictures holding its room off screen. On
    /// iOS that scroller is watched though nothing below it loads.
    func testAPictureWaitingOnTheBudgetGrowsOnceAScrollBesideItTakesOthersOffScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { finish(root, presenter, window, session) }
        loader.fit(size: CGSize(width: 4_000, height: 4_000), scale: 1)
        let (scroller, content) = makeScroller(in: presenter.viewport)
        let side = 1000 / displayScale(window)
        var thumbnails: [NodeView] = []
        for i in 0..<10 {
            let view = image(UInt32(i + 10), presenter, in: content, CGRect(x: 0, y: 0, width: side, height: side))
            thumbnails.append(view)
            try png(root, "scrolled-\(i).png", side: 1000, identity: i)
            XCTAssertTrue(loader.load(view, source: "scrolled-\(i).png", resolver: resolver))
        }
        waitFor("the scroller's pictures land") { thumbnails.allSatisfy { $0.raster != nil } }
        waitForMainQueue()
        loader.fit(size: CGSize(width: 320, height: 200), scale: 1)
        XCTAssertGreaterThan(exact_raster_stats(loader.id).pinned_bytes, loader.budget, "they hold more than the budget")

        let viewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: side, height: side))
        try png(root, "photo.png", side: 1000, identity: 99)
        XCTAssertTrue(loader.load(viewer, source: "photo.png", resolver: resolver))
        waitFor("it waits on the budget") {
            loader.interests[viewer.id].map { $0.request != 0 && exact_raster_status(loader.id, $0.request) == 2 } == true
        }
        waitFor("the look for room its layout queued has run") { !loader.room.checkQueued }
        waitForMainQueue()
        XCTAssertNil(viewer.raster)
        XCTAssertFalse(loader.room.checkQueued)

        scroll(scroller, to: 5_000)
        XCTAssertTrue(loader.room.checkQueued, "the scroll queued a look for room")
        waitFor("it is decoded at its size", facts: {
            "\(viewer.raster?.image.image.width ?? 0) pixels, \(thumbnails.filter { $0.raster == nil }.count) let go"
        }) { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.contains { $0.raster == nil }, "the scrolled pictures made room")
        XCTAssertTrue(thumbnails.allSatisfy { $0.window != nil }, "no view left the window")
    }

    /// A picture whose next size was refused lets go of the one it kept off
    /// screen, which makes room, and asks for that one again on screen.
    func testAPictureWhoseResizeFailedLetsGoOffScreenAndGetsItBackOnScreen() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { loader.testRequest = nil; finish(root, presenter, window, session) }
        let route = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(route)
        let scale = displayScale(window)
        var thumbnails: [NodeView] = []
        for i in 0..<17 {
            let view = image(UInt32(i + 10), presenter, in: route, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
            thumbnails.append(view)
            try png(root, "failed-resize-\(i).png", side: 600, identity: i)
            XCTAssertTrue(loader.load(view, source: "failed-resize-\(i).png", resolver: resolver))
        }
        waitFor("the pictures land at 600 px") { thumbnails.allSatisfy { $0.raster?.image.image.width == 600 } }

        loader.testRequest = { [unowned loader] demand in
            if demand.width == 400 { return (0, 6) }
            return (exact_raster_request(loader.id, demand), nil)
        }
        for view in thumbnails {
            view.frame.size = CGSize(width: 400 / scale, height: 400 / scale)
            loader.resized(view)
        }
        XCTAssertTrue(thumbnails.allSatisfy { loader.interests[$0.id]?.failure != nil }, "each new size was refused")
        XCTAssertTrue(thumbnails.allSatisfy { $0.raster?.image.image.width == 600 }, "each kept its picture")

        let viewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: 1000 / scale, height: 1000 / scale))
        try png(root, "photo.png", side: 1000, identity: 99)
        XCTAssertTrue(loader.load(viewer, source: "photo.png", resolver: resolver))
        waitFor("the picture beside them lands") { viewer.raster != nil }
        XCTAssertLessThan(try XCTUnwrap(viewer.raster?.image.image.width), 1000)

        route.removeFromSuperview()
        waitFor("the picture grows once the route leaves", facts: {
            "\(viewer.raster?.image.image.width ?? 0) pixels, \(thumbnails.filter { $0.raster == nil }.count) let go"
        }) { viewer.raster?.image.image.width == 1000 }
        XCTAssertTrue(thumbnails.contains { $0.raster == nil && loader.interests[$0.id]?.parked == true })

        viewer.withdrawRaster()
        viewer.removeFromSuperview()
        loader.cancel(viewer.id)
        presenter.viewport.addSubview(route)
        waitFor("back on screen, each gets its picture back", facts: {
            "\(thumbnails.filter { $0.raster?.image.image.width == 600 }.count)/\(thumbnails.count) back"
        }) { thumbnails.allSatisfy { $0.raster?.image.image.width == 600 } }
    }

    /// A package picture let go of stays so through a change its admission
    /// refuses for a while: readmitted off screen, it asks for nothing.
    func testAPackagePictureLetGoOfStaysSoThroughARefusedChange() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer {
            loader.pictures.testAdmit = nil; loader.pictures.testAsk = nil; loader.backend.testAfterInspect = nil
            finish(root, presenter, window, session)
        }
        try png(root, "asset.png", side: 600, identity: 1)
        let picture = try XCTUnwrap(CGImageSourceCreateWithURL(root.appendingPathComponent("asset.png") as CFURL, nil)
            .flatMap { CGImageSourceCreateImageAtIndex($0, 0, nil) })
        var allow = true
        loader.pictures.testAdmit = { source, _ in
            guard source.hasPrefix("photos:") else { return nil }
            return allow ? ["extension": "photos", "scheme": "photos"] : ["error": "denied"]
        }
        loader.pictures.testAsk = { _, _, _, _, done in done(.success(RasterInput.picture(picture))) }
        let side = 600 / displayScale(window)
        let view = image(10, presenter, in: presenter.viewport, CGRect(x: 0, y: 10_000, width: side, height: side))
        XCTAssertTrue(loader.load(view, source: "photos:asset", resolver: resolver))
        waitFor("the picture lands") { view.raster != nil }
        XCTAssertGreaterThan(loader.release(1), 0)
        XCTAssertEqual(loader.interests[view.id]?.parked, true)

        allow = false
        loader.pictureChanged("photos:asset")
        XCTAssertTrue(loader.hasRefusedPictures, "the refused picture waits to be readmitted")

        let inspection = NSLock()
        var inspected = false
        loader.backend.testAfterInspect = { name in
            if name == "photos:asset" { inspection.lock(); inspected = true; inspection.unlock() }
        }
        allow = true
        loader.readmitPictures()
        waitFor("its header is read") { inspection.lock(); defer { inspection.unlock() }; return inspected }
        waitForMainQueue()
        XCTAssertEqual(loader.interests[view.id]?.parked, true, "readmitted, it stays let go of")
        XCTAssertFalse(loader.testHasRequest(view.id), "off screen, it asks for no decode")
        XCTAssertEqual(exact_raster_stats(loader.id).pinned_bytes, 0)

        view.frame.origin.y = 0
        loader.resized(view)
        waitFor("on screen, its picture lands") { view.raster != nil }
    }

    /// A deep or HDR picture decoded at 8 bits for want of room, at its full
    /// size, is decoded at its depth once room returns (LLP 1100 D7).
    func testAPictureDecodedAtEightBitsForWantOfRoomGetsItsDepthBack() throws {
        let (root, resolver, presenter, loader, window, session) = try fixture()
        defer { DisplayRange.pinned = nil; finish(root, presenter, window, session) }
        DisplayRange.pinned = 4
        let scale = displayScale(window)

        // A 16-bit Display P3 picture peaks at 24.45 MiB deep and 20.48 MiB at
        // 8 bits; eight 600 px pictures leave 21.88 MiB.
        let deepRoute = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(deepRoute)
        var deepThumbs: [NodeView] = []
        for i in 0..<8 {
            let view = image(UInt32(i + 10), presenter, in: deepRoute, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
            deepThumbs.append(view)
            try png(root, "deep-thumb-\(i).png", side: 600, identity: i)
            XCTAssertTrue(loader.load(view, source: "deep-thumb-\(i).png", resolver: resolver))
        }
        waitFor("the pictures beside the deep one land") { deepThumbs.allSatisfy { $0.raster != nil } }
        try deepPNG(root, "deep-photo.png", side: 1000)
        let deepViewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: 1000 / scale, height: 1000 / scale))
        XCTAssertTrue(loader.load(deepViewer, source: "deep-photo.png", resolver: resolver))
        waitFor("the deep picture lands at 8 bits") { deepViewer.raster != nil }
        XCTAssertEqual(deepViewer.raster?.image.image.width, 1000, "full pixel size")
        XCTAssertEqual(loader.interests[deepViewer.id]?.variant, RasterVariant.reduced8, "8 bits for want of room")

        deepRoute.removeFromSuperview()
        waitFor("it is decoded at 16 bits once the route leaves", facts: {
            "variant \(loader.interests[deepViewer.id]?.variant ?? 0), bpc \(deepViewer.raster?.image.image.bitsPerComponent ?? 0)"
        }) { loader.interests[deepViewer.id]?.variant == RasterVariant.deep && deepViewer.raster?.image.image.bitsPerComponent == 16 }
        deepViewer.withdrawRaster()
        deepViewer.removeFromSuperview()
        loader.cancel(deepViewer.id)
        for view in deepThumbs { view.withdrawRaster(); loader.cancel(view.id) }

        // A gain-map HDR JPEG is decoded as its own 8 bits under the same
        // pressure.
        let fixturesDir = try XCTUnwrap(Bundle.module.resourceURL).appendingPathComponent("ColorFixtures")
        try FileManager.default.copyItem(at: fixturesDir.appendingPathComponent("gainmap-huge.jpg"),
                                         to: root.appendingPathComponent("gainmap-huge.jpg"))
        let hdrRoute = PlatformView(frame: presenter.viewport.bounds)
        presenter.viewport.addSubview(hdrRoute)
        var hdrThumbs: [NodeView] = []
        for i in 0..<8 {
            let view = image(UInt32(i + 30), presenter, in: hdrRoute, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
            hdrThumbs.append(view)
            XCTAssertTrue(loader.load(view, source: "deep-thumb-\(i).png", resolver: resolver))
        }
        waitFor("the pictures beside the HDR one land") { hdrThumbs.allSatisfy { $0.raster != nil } }
        let hdrViewer = image(3, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: 1000 / scale, height: 1000 / scale))
        XCTAssertTrue(loader.load(hdrViewer, source: "gainmap-huge.jpg", resolver: resolver))
        waitFor("the HDR picture lands at 8 bits") { hdrViewer.raster != nil }
        XCTAssertEqual(hdrViewer.raster?.image.image.width, 1000, "full pixel size")
        XCTAssertEqual(loader.interests[hdrViewer.id]?.variant, RasterVariant.own8, "8 bits for want of room")

        hdrRoute.removeFromSuperview()
        waitFor("it is decoded as HDR once the route leaves", facts: {
            "variant \(loader.interests[hdrViewer.id]?.variant ?? 0)"
        }) { loader.interests[hdrViewer.id]?.variant == RasterVariant.hdr && hdrViewer.raster?.image.image.width == 1000 }
    }

    #if os(macOS)
    private typealias PlatformView = NSView
    private typealias Window = NSWindow
    private func displayScale(_ window: Window) -> CGFloat { window.backingScaleFactor }
    private func close(_ window: Window) { window.close() }
    /// A scroller whose content is 10,000 points tall.
    private func makeScroller(in parent: PlatformView) -> (NSScrollView, PlatformView) {
        let scroller = NSScrollView(frame: parent.bounds)
        let content = NSView(frame: CGRect(x: 0, y: 0, width: parent.bounds.width, height: 10_000))
        scroller.documentView = content
        parent.addSubview(scroller)
        return (scroller, content)
    }
    private func scroll(_ scroller: NSScrollView, to y: CGFloat) {
        scroller.contentView.scroll(to: NSPoint(x: 0, y: y)); scroller.reflectScrolledClipView(scroller.contentView)
    }
    #else
    private typealias PlatformView = UIView
    private typealias Window = UIWindow
    private func displayScale(_ window: Window) -> CGFloat { window.screen.scale }
    private func close(_ window: Window) { window.isHidden = true }
    /// A scroller whose content is 10,000 points tall.
    private func makeScroller(in parent: PlatformView) -> (UIScrollView, PlatformView) {
        let scroller = UIScrollView(frame: parent.bounds)
        scroller.contentSize = CGSize(width: parent.bounds.width, height: 10_000)
        parent.addSubview(scroller)
        return (scroller, scroller)
    }
    private func scroll(_ scroller: UIScrollView, to y: CGFloat) { scroller.contentOffset = CGPoint(x: 0, y: y) }
    #endif

    /// Seventeen pictures in `container`, and one of `viewerSide` pixels in
    /// the viewport beside them, reduced for want of the room they hold: at
    /// 1,000 pixels its decode peaks at about 20 MiB, more than the room left.
    private func reduceBeside(_ container: PlatformView, _ root: URL, _ resolver: AssetResolver, _ presenter: Presenter,
                              _ loader: RasterLoader, _ window: Window, viewerSide: Int = 1000) throws -> (thumbnails: [NodeView], viewer: NodeView) {
        let scale = displayScale(window)
        var thumbnails: [NodeView] = []
        for i in 0..<17 {
            let view = image(UInt32(i + 10), presenter, in: container, CGRect(x: 0, y: 0, width: 600 / scale, height: 600 / scale))
            thumbnails.append(view)
            try png(root, "thumbnail-\(i).png", side: 600, identity: i)
            XCTAssertTrue(loader.load(view, source: "thumbnail-\(i).png", resolver: resolver))
        }
        waitFor("the pictures beside it land") { thumbnails.allSatisfy { $0.raster != nil } }
        let viewer = image(2, presenter, in: presenter.viewport, CGRect(x: 0, y: 0, width: CGFloat(viewerSide) / scale, height: CGFloat(viewerSide) / scale))
        try png(root, "photo-\(viewerSide).png", side: viewerSide, identity: 99)
        XCTAssertTrue(loader.load(viewer, source: "photo-\(viewerSide).png", resolver: resolver))
        waitFor("the picture beside them lands") { viewer.raster != nil }
        XCTAssertLessThan(try XCTUnwrap(viewer.raster?.image.image.width), viewerSide, "reduced beside the pictures on screen")
        XCTAssertTrue(thumbnails.allSatisfy { $0.raster != nil }, "pictures on screen keep their room")
        return (thumbnails, viewer)
    }
    /// The status of `request` once the core has finished with it (ready,
    /// 4; failed, 100 and up; gone, 0), or after 30 s. The core notifies no
    /// test, so this polls its cheap status read, leaving the main queue
    /// undrained.
    private func finished(_ loader: RasterLoader, _ request: UInt64) -> UInt32 {
        let until = Date().addingTimeInterval(30)
        while true {
            let state = exact_raster_status(loader.id, request)
            if state == 0 || state == 4 || state >= 100 || Date() >= until { return state }
            Thread.sleep(forTimeInterval: 0.005)
        }
    }
    private func finish(_ root: URL, _ presenter: Presenter, _ window: Window, _ session: ExactSession) {
        presenter.views.values.forEach { $0.raster = nil }
        close(window); session.destroy()
        try? FileManager.default.removeItem(at: root)
    }

    private func fixture() throws -> (URL, AssetResolver, Presenter, RasterLoader, Window, ExactSession) {
        ExactImages.install()
        let session = ExactApp.shared.makeSession(label: "raster-room-\(UUID().uuidString)")
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)
        XCTAssertEqual(loader.budget, RasterLoader.minimumBudget, "the budget these pictures are sized for")
        let presenter = session.presenter
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("exact-raster-room-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
        #if os(macOS)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = presenter.viewport
        #else
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 200))
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        presenter.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(presenter.viewport)
        #endif
        return (root, AssetResolver(root: root), presenter, loader, window, session)
    }
    private func image(_ id: UInt32, _ presenter: Presenter, in parent: PlatformView, _ frame: CGRect) -> NodeView {
        let view = NodeView(id: id, kind: "image", presenter: presenter)
        view.frame = frame; view.loadGeneration = 1
        presenter.views[id] = view; parent.addSubview(view)
        return view
    }
    private func entry(_ loader: RasterLoader, _ view: NodeView) -> [String: Any] {
        (loader.diagnostics["images"] as? [[String: Any]] ?? []).first { $0["view"] as? UInt32 == view.id } ?? [:]
    }
    private func png(_ root: URL, _ name: String, side: Int, identity: Int) throws {
        let space = CGColorSpace(name: CGColorSpace.sRGB)!
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                                              space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(colorSpace: space, components: [CGFloat(identity & 255) / 255, 0.25, 0.5, 1])!)
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }
    /// A 16-bit Display P3 PNG: a deep picture (LLP 1100 D7).
    private func deepPNG(_ root: URL, _ name: String, side: Int) throws {
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3))
        let info = CGImageAlphaInfo.noneSkipLast.rawValue | CGBitmapInfo.byteOrder16Little.rawValue
        let context = try XCTUnwrap(CGContext(data: nil, width: side, height: side, bitsPerComponent: 16, bytesPerRow: side * 8,
                                              space: space, bitmapInfo: info))
        context.setFillColor(CGColor(colorSpace: space, components: [0.2, 0.7, 0.4, 1])!)
        context.fill(CGRect(x: 0, y: 0, width: side, height: side))
        let destination = try XCTUnwrap(CGImageDestinationCreateWithURL(root.appendingPathComponent(name) as CFURL, "public.png" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(context.makeImage()), nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
    }
}
