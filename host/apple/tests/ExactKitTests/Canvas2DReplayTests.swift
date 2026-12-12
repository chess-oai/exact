import XCTest
#if os(macOS)
import AppKit
#endif
import CoreGraphics
import QuartzCore
@testable import ExactKit
@testable import ExactSurfaces

/// Canvas 2D replay off the main thread (LLP 1056 §8.3): a canvas drawn
/// every frame faster than it replays still presents, and its backlog is
/// one replay waiting, not one per frame.
final class Canvas2DReplayTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() } // LLP 1047.001 D4
    /// A list: `fillColor` then `count` full-bitmap `fillRect`s.
    private func list(_ rgb: (Double, Double, Double), rects count: Int = 1) -> Data {
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func f64(_ v: Double) { withUnsafeBytes(of: v.bitPattern.littleEndian) { d.append(contentsOf: $0) } }
        u32(0x4432_4345); u32(1)
        u32(Canvas2DOp.fillColor.rawValue); u32(4); f64(rgb.0); f64(rgb.1); f64(rgb.2); f64(1)
        for _ in 0..<count { u32(Canvas2DOp.fillRect.rawValue); u32(4); f64(0); f64(0); f64(150); f64(100) }
        return d
    }

    private func op(_ lists: [Data], fresh: Bool) -> [String: Any] {
        ["lifetime": 1, "generation": 0, "fresh": fresh, "w": 300, "h": 200, "scale": 2.0,
         "stretch": true, "lists": lists]
    }

    /// The shown bitmap's first pixel, as RGB bytes.
    private func pixel(_ layer: CALayer) throws -> [UInt8] {
        let image = try XCTUnwrap(layer.contents.map { $0 as! CGImage })
        var px = [UInt8](repeating: 0, count: 4)
        let c = try XCTUnwrap(CGContext(data: &px, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4,
                                        space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        c.draw(image, in: CGRect(x: 0, y: 0, width: 1, height: 1))
        return Array(px[0..<3])
    }

    func testAReplayDoneShowsThoughNewerListsArrivedMeanwhile() throws {
        let host = Canvas2DHost(), parent = CALayer()
        host.apply(7, op([list((255, 0, 0))], fresh: true), layer: parent)
        Thread.sleep(forTimeInterval: 0.3)  // the red replay ends; its showing waits for the main thread
        // A slow list arrives before the red one's result reaches the main thread.
        host.apply(7, op([list((0, 0, 255), rects: 20_000)], fresh: false), layer: parent)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        let layer = try XCTUnwrap(parent.sublayers?.first)
        XCTAssertNotNil(layer.contents, "the finished replay shows while a newer one runs")
        host.waitForReplays(timeout: 30)
        XCTAssertEqual(try pixel(layer), [0, 0, 255], "then the newest")
    }

    func testFramesFasterThanReplayWaitAsOneReplayAndHoldTheFrameRequest() throws {
        let host = Canvas2DHost(), parent = CALayer()
        var held: [Bool] = [], clearedAtEnd = false, showedAtEnd = false
        host.onHeld = { view, h in XCTAssertEqual(view, 7); held.append(h) }
        host.onReplayEnded = { [unowned host] showed in clearedAtEnd = host.loadingCount == 0; showedAtEnd = showed }
        host.apply(7, op([list((255, 0, 0), rects: 20_000)], fresh: true), layer: parent)
        for i in 1...100 { host.apply(7, op([list((0, Double(i), 0))], fresh: false), layer: parent) }
        XCTAssertLessThanOrEqual(host.loadingCount, 2, "one replay running, one waiting: frames join it")
        XCTAssertEqual(held.first, true, "the runner holds the canvas's frame request")
        host.waitForReplays(timeout: 30)
        waitForMainQueue("the release the last replay queued")
        XCTAssertEqual(host.loadingCount, 0)
        XCTAssertEqual(held.last, false, "and releases it once the replay caught up")
        XCTAssertTrue(clearedAtEnd, "the last replay to end tells `onReplayEnded`, with nothing left loading")
        XCTAssertTrue(showedAtEnd, "a replay that installs pixels reports changedScreen")
        XCTAssertEqual(try pixel(try XCTUnwrap(parent.sublayers?.first)), [0, 100, 0], "every list applied, the last on top")
    }

    func testAFreshBitmapSupersedesTheListsWaitingBeforeIt() throws {
        let host = Canvas2DHost(), parent = CALayer()
        host.apply(7, op([list((255, 0, 0), rects: 2_000)], fresh: true), layer: parent)
        for _ in 0..<10 { host.apply(7, op([list((0, 255, 0))], fresh: false), layer: parent) }
        host.apply(7, op([], fresh: true), layer: parent)
        host.waitForReplays(timeout: 30)
        let px = try pixel(try XCTUnwrap(parent.sublayers?.first))
        XCTAssertEqual(px, [0, 0, 0], "a new bitmap is cleared; the lists before it are dropped")
    }

    /// The main thread's font scan skips every other record's operands and
    /// finds the fonts a full decode finds, in order.
    func testTheFontScanFindsWhatAFullReadFinds() {
        var d = Data()
        func u32(_ v: UInt32) { withUnsafeBytes(of: v.littleEndian) { d.append(contentsOf: $0) } }
        func f64(_ v: Double) { withUnsafeBytes(of: v.bitPattern.littleEndian) { d.append(contentsOf: $0) } }
        func font(_ size: Double, _ family: String) {
            let cps = family.unicodeScalars.map { Double($0.value) }
            u32(Canvas2DOp.font.rawValue); u32(UInt32(9 + cps.count))
            [size, 700, 0, 100, 0, 0, 0, 0, 0].forEach(f64); cps.forEach(f64)
        }
        u32(0x4432_4345); u32(1)
        u32(Canvas2DOp.fillRect.rawValue); u32(4); [0, 0, 10, 10].forEach(f64)
        font(12, "serif")
        u32(Canvas2DOp.beginPath.rawValue); u32(0)
        u32(Canvas2DOp.cubicTo.rawValue); u32(6); [1, 2, 3, 4, 5, 6].forEach(f64)
        font(30, "Exposure Sans,monospace")
        var full: [Canvas2DFont] = []
        XCTAssertTrue(Canvas2DReplayer.read(d) { op, n, count in if op == .font { full.append(Canvas2DFont(record: n, count: count)) } })
        XCTAssertEqual(full.count, 2)
        XCTAssertEqual(Canvas2DReplayer.fonts(in: d), full)
        XCTAssertEqual(Canvas2DReplayer.fonts(in: d.prefix(d.count - 8)), [full[0]], "a truncated record ends the scan")
    }

    /// A canvas that shows gets its first pixels before the frame commits: `landFirstPixels` returns with them on
    /// its layer, no turn of the main queue later. One that does not show waits for nothing.
    func testTheFirstPixelsOfACanvasThatShowsLandBeforeTheFrame() throws {
        let host = Canvas2DHost(), shown = CALayer(), hidden = CALayer()
        host.apply(7, op([list((255, 0, 0))], fresh: true), layer: shown)
        host.apply(8, op([list((0, 255, 0))], fresh: true), layer: hidden)
        host.landFirstPixels { $0 == 7 }
        XCTAssertEqual(try pixel(try XCTUnwrap(shown.sublayers?.first)), [255, 0, 0], "drawn as the call returns")
        host.waitForReplays(timeout: 30)
        XCTAssertEqual(try pixel(try XCTUnwrap(hidden.sublayers?.first)), [0, 255, 0], "the other lands a turn later")
    }

    /// A capture copies on main from the replay queue (`CanvasRuntime.captureCanvas`), so while one is on its way
    /// main does not wait on that queue, which would wait on main: the first pixels land a turn later.
    func testMainDoesNotWaitOnTheReplaysBehindACapture() throws {
        let host = Canvas2DHost(), parent = CALayer()
        var captured = false
        host.capture(7, lifetime: 1, generation: 0, sequence: 1, width: 300, height: 200,
                     snapshot: { copy in DispatchQueue.main.sync { copy() } }) { _ in captured = true }
        host.apply(7, op([list((255, 0, 0))], fresh: true), layer: parent)
        host.landFirstPixels { _ in true }
        XCTAssertNil(parent.sublayers?.first?.contents, "not waited for")
        host.waitForReplays(timeout: 30)
        XCTAssertEqual(try pixel(try XCTUnwrap(parent.sublayers?.first)), [255, 0, 0])
        XCTAssertTrue(captured)
    }

    /// A batch that brings a shown canvas its first lists, after the batch that made it, has its pixels on screen when
    /// it has applied: one that moves nothing, as when the canvas's module became active after its mount.
    func testABatchShowsTheFirstPixelsOfACanvasItDraws() throws {
        let p = Presenter()
        p.viewport.frame = CGRect(x: 0, y: 0, width: 300, height: 200)
        // What shows is in a window: on the Mac what its page's clip view shows
        #if os(macOS)
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        defer { window.close() }
        #else
        guard let scene = hostedWindowScene() else { throw missing("scene", "only a window a scene shows reaches the screen") }
        let window = UIWindow(windowScene: scene)
        window.frame = p.viewport.frame
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        #endif
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 200.0],
        ]))
        #if os(macOS)
        p.viewport.layoutSubtreeIfNeeded()
        #else
        p.viewport.layoutIfNeeded()
        #endif
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "canvas2d"],
            ["op": "children", "id": 1, "ids": [5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 150.0, "h": 100.0],
            ["op": "canvas2d", "id": 5, "lifetime": 1, "generation": 0, "seq": 0, "fresh": true, "w": 300, "h": 200,
             "scale": 2.0, "stretch": false, "lists": [String]()],
        ]))
        var batch = wireBatch([
            ["op": "canvas2d", "id": 5, "lifetime": 1, "generation": 0, "seq": 1, "fresh": false, "w": 300, "h": 200,
             "scale": 2.0, "stretch": false],
        ])
        // The lists as the reader copies them out of the runtime's memory (`BatchReader.canvasLists`)
        batch.ops[0].payload["lists"] = [list((255, 0, 0))]
        p.apply(batch)
        let layer = try XCTUnwrap(p.views[5]?.layer)
        XCTAssertEqual(try pixel(try XCTUnwrap(layer.sublayers?.first { $0.contents != nil }, "a bitmap shows")), [255, 0, 0])
    }
}
