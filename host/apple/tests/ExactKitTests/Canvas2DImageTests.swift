import XCTest
import CoreGraphics
import ImageIO
@testable import ExactKit
@testable import ExactSurfaces

final class Canvas2DImageTests: XCTestCase {
    private let colors: [[UInt8]] = [[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255], [255, 255, 0, 255]]

    private func jpeg(orientation: Int?) throws -> Data {
        var bytes: [UInt8] = []
        for y in 0..<20 {
            for x in 0..<40 { bytes += colors[(y < 10 ? 0 : 2) + (x < 20 ? 0 : 1)] }
        }
        let image = try XCTUnwrap(Canvas2DSpace.srgb8.image(bytes, width: 40, height: 20))
        let data = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(data, "public.jpeg" as CFString, 1, nil))
        var properties: [CFString: Any] = [kCGImageDestinationLossyCompressionQuality: 1]
        if let orientation { properties[kCGImagePropertyOrientation] = orientation }
        CGImageDestinationAddImage(destination, image, properties as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        return data as Data
    }

    private func draw(_ host: Canvas2DHost, _ image: CGImage, src: String = "p") throws -> CGContext {
        var data = Data()
        func u32(_ value: UInt32) { withUnsafeBytes(of: value.littleEndian) { data.append(contentsOf: $0) } }
        u32(0x4432_4345); u32(1)
        let records: [(Canvas2DOp, [Double])] = [(.image, [1] + src.utf8.map(Double.init)),
            (.drawImage, [1, 0, 0, Double(image.width), Double(image.height), 0, 0, Double(image.width), Double(image.height)])]
        for (op, numbers) in records {
            u32(op.rawValue); u32(UInt32(numbers.count))
            for value in numbers { withUnsafeBytes(of: value.bitPattern.littleEndian) { data.append(contentsOf: $0) } }
        }
        let replay = Canvas2DReplayer(width: 60, height: 60, scale: 1, lifetime: 1, generation: 0)
        replay.env = host
        XCTAssertTrue(replay.apply(data))
        return try XCTUnwrap(replay.context)
    }

    private func pixel(_ context: CGContext, x: Int, y: Int) throws -> [UInt8] {
        let bytes = try XCTUnwrap(context.data).assumingMemoryBound(to: UInt8.self)
        let offset = y * context.bytesPerRow + x * 4
        return [bytes[offset + 2], bytes[offset + 1], bytes[offset], bytes[offset + 3]]
    }

    /// Past the budget the handle drawn least recently is let go, and the
    /// runtime told; one let go while a draw in flight used it is decoded again.
    func testDecodedHandlesPastTheBudgetAreLetGoLeastRecentlyDrawnFirst() throws {
        let budget = Canvas2DHost.imageBudget, recently = Canvas2DHost.drawnRecently
        defer { Canvas2DHost.imageBudget = budget; Canvas2DHost.drawnRecently = recently }
        Canvas2DHost.drawnRecently = 0
        let host = Canvas2DHost(), bytes = try jpeg(orientation: nil)
        host.assetBytes = { _ in bytes }
        var decoded: [String] = [], released: [String] = []
        host.onRelease = { released.append($0) }
        func load(_ src: String) throws {
            let loaded = expectation(description: "\(src) decoded")
            host.onImage = { src, image in XCTAssertNotNil(image); decoded.append(src); loaded.fulfill() }
            host.load([src])
            wait(for: [loaded], timeout: 10)
        }
        try load("a")
        let one = try XCTUnwrap(host.canvasImage("a")).bytesPerRow * 20
        Canvas2DHost.imageBudget = 2 * one
        try load("b")
        XCTAssertEqual(released, [], "two fit")
        host.drew(["a"], missed: [])
        try load("c")
        XCTAssertEqual(released, ["b"], "the one drawn least recently")
        XCTAssertNotNil(host.canvasImage("a"))
        XCTAssertNil(host.canvasImage("b"))
        let again = expectation(description: "b decoded again")
        host.onImage = { src, _ in decoded.append(src); again.fulfill() }
        host.drew([], missed: ["b"])
        wait(for: [again], timeout: 10)
        XCTAssertEqual(decoded, ["a", "b", "c", "b"])
        XCTAssertNotNil(host.canvasImage("b"))
    }

    func testReplacedImageHandlesDrawThePublishedPixels() throws {
        let host = Canvas2DHost()
        let lock = NSLock()
        var bytes = Data()
        host.assetBytes = { _ in lock.withLock { bytes } }
        for color: [UInt8] in [[255, 0, 0, 255], [0, 255, 0, 255]] {
            let image = try XCTUnwrap(Canvas2DSpace.srgb8.image(color, width: 1, height: 1))
            let encoded = try XCTUnwrap(canvas2DEncode(image, type: "image/png", quality: nil))
            lock.withLock { bytes = encoded }
            let loaded = expectation(description: "published pixels decoded")
            host.onImage = { _, _ in loaded.fulfill() }
            if host.canvasImage("p") == nil { host.load(["p"]) }
            else { host.pictureChanged("p") }
            wait(for: [loaded], timeout: 10)
            let canvas = try draw(host, XCTUnwrap(host.canvasImage("p")))
            XCTAssertEqual(try pixel(canvas, x: 0, y: 0), color)
        }
    }

    func testAHandleWhoseFileWasMissingDecodesItOncePublished() throws {
        let host = Canvas2DHost()
        let lock = NSLock()
        var bytes: Data?
        host.assetBytes = { _ in lock.withLock { bytes } }
        let missing = expectation(description: "missing file reported")
        host.onImage = { _, image in XCTAssertNil(image); missing.fulfill() }
        host.load(["p"])
        wait(for: [missing], timeout: 10)
        let color: [UInt8] = [0, 0, 255, 255]
        let image = try XCTUnwrap(Canvas2DSpace.srgb8.image(color, width: 1, height: 1))
        let encoded = try XCTUnwrap(canvas2DEncode(image, type: "image/png", quality: nil))
        lock.withLock { bytes = encoded }
        let loaded = expectation(description: "published pixels decoded")
        host.onImage = { _, image in XCTAssertNotNil(image); loaded.fulfill() }
        host.pictureChanged("p")
        wait(for: [loaded], timeout: 10)
        let canvas = try draw(host, XCTUnwrap(host.canvasImage("p")))
        XCTAssertEqual(try pixel(canvas, x: 0, y: 0), color)
    }

    /// A handle the runtime let go, failed or decoded, is not decoded when its file changes.
    func testADroppedHandleIsNotDecodedWhenItsFileChanges() throws {
        let host = Canvas2DHost()
        let image = try XCTUnwrap(Canvas2DSpace.srgb8.image([0, 0, 255, 255], width: 1, height: 1))
        let png = try XCTUnwrap(canvas2DEncode(image, type: "image/png", quality: nil))
        let lock = NSLock()
        var published = false
        host.assetBytes = { src in src == "decoded" || lock.withLock { published } ? png : nil }
        let answered = expectation(description: "both answered")
        answered.expectedFulfillmentCount = 2
        host.onImage = { _, _ in answered.fulfill() }
        host.load(["failed", "decoded"])
        wait(for: [answered], timeout: 10)
        XCTAssertNotNil(host.canvasImage("decoded"))
        host.drop(["failed", "decoded"])
        XCTAssertNil(host.canvasImage("decoded"))
        lock.withLock { published = true }
        host.pictureChanged("failed")
        host.pictureChanged("decoded")
        XCTAssertEqual(host.loadingCount, 0)
    }

    func testLocalAssetBytesReadRunsOffTheMainThread() throws {
        XCTAssertTrue(Thread.isMainThread)
        let host = Canvas2DHost(), bytes = try jpeg(orientation: nil)
        let lock = NSLock()
        var readOnMain: Bool?
        var requestedName: String?
        host.assetBytes = { name in
            lock.withLock { readOnMain = Thread.isMainThread; requestedName = name }
            return bytes
        }
        let loaded = expectation(description: "local handle decoded off main")
        host.onImage = { src, image in
            XCTAssertTrue(Thread.isMainThread)
            XCTAssertEqual(src, "/assets/hero.jpg")
            XCTAssertNotNil(image)
            loaded.fulfill()
        }
        host.load(["/assets/hero.jpg"])
        wait(for: [loaded], timeout: 10)
        XCTAssertEqual(lock.withLock { readOnMain }, false, "assetBytes must not run synchronously on main")
        XCTAssertEqual(lock.withLock { requestedName }, "assets/hero.jpg")
    }

    func testImageHandlesReportAndDrawAllExifOrientationsAtFullSize() throws {
        let quadrants = [[0, 1, 2, 3], [0, 1, 2, 3], [1, 0, 3, 2], [3, 2, 1, 0], [2, 3, 0, 1],
                         [0, 2, 1, 3], [2, 0, 3, 1], [3, 1, 2, 0], [1, 3, 0, 2]]
        for orientation in 0...8 {
            let host = Canvas2DHost(), bytes = try jpeg(orientation: orientation == 0 ? nil : orientation)
            host.assetBytes = { _ in bytes }
            let loaded = expectation(description: "orientation \(orientation) decoded")
            var decoded: CGImage?
            host.onImage = { _, image in decoded = image; loaded.fulfill() }
            host.load(["p"])
            wait(for: [loaded], timeout: 10)
            let image = try XCTUnwrap(decoded)
            let (w, h) = orientation >= 5 ? (20, 40) : (40, 20)
            XCTAssertEqual(image.width, w, "orientation \(orientation)")
            XCTAssertEqual(image.height, h, "orientation \(orientation)")
            let context = try draw(host, image)
            for i in 0..<4 {
                let actual = try pixel(context, x: w * (i % 2 * 2 + 1) / 4, y: h * (i / 2 * 2 + 1) / 4)
                let expected = colors[quadrants[orientation][i]]
                for channel in 0..<4 {
                    XCTAssertEqual(Int(actual[channel]), Int(expected[channel]), accuracy: 8,
                                   "orientation \(orientation), quadrant \(i), channel \(channel)")
                }
            }
            XCTAssertEqual(try pixel(context, x: w + 5, y: 5), [0, 0, 0, 0])
            XCTAssertEqual(try pixel(context, x: 5, y: h + 5), [0, 0, 0, 0])
        }
    }

    func testAppFileHandlesDecodeDrawEncodeReloadAndRefuseSymlinks() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("canvas2d-app-\(UUID().uuidString)")
        let freeze = root.appendingPathComponent("freeze", isDirectory: true)
        let outside = FileManager.default.temporaryDirectory.appendingPathComponent("canvas2d-outside-\(UUID().uuidString).png")
        try FileManager.default.createDirectory(at: freeze, withIntermediateDirectories: true)
        defer {
            try? FileManager.default.removeItem(at: root)
            try? FileManager.default.removeItem(at: outside)
        }
        AppFiles.learn(["roots": ["tmp": root.path]])

        let host = Canvas2DHost()
        host.assetBytes = { _ in XCTFail("app:/ handles must not read bundled assets"); return nil }
        let src = "app:/tmp/freeze/screen-0.png"
        let disk = freeze.appendingPathComponent("screen-0.png")

        func encode(_ color: [UInt8]) throws -> Data {
            let img = try XCTUnwrap(Canvas2DSpace.srgb8.image(color, width: 1, height: 1))
            return try XCTUnwrap(canvas2DEncode(img, type: "image/png", quality: nil))
        }

        let first: [UInt8] = [220, 40, 20, 255]
        try encode(first).write(to: disk)
        let loaded = expectation(description: "app:/ handle decoded")
        host.onImage = { name, image in
            XCTAssertEqual(name, src)
            XCTAssertNotNil(image)
            loaded.fulfill()
        }
        host.load([src])
        wait(for: [loaded], timeout: 10)
        let drawn = try draw(host, try XCTUnwrap(host.canvasImage(src)), src: src)
        XCTAssertEqual(try pixel(drawn, x: 0, y: 0), first)
        XCTAssertNotNil(canvas2DEncode(try XCTUnwrap(drawn.makeImage()), type: "image/png", quality: nil))

        // Replacing the file and notifying pictureChanged decodes the new pixels.
        let second: [UInt8] = [20, 180, 90, 255]
        try encode(second).write(to: disk, options: .atomic)
        let reloaded = expectation(description: "app:/ handle reloaded")
        host.onImage = { name, image in
            XCTAssertEqual(name, src)
            XCTAssertNotNil(image)
            reloaded.fulfill()
        }
        host.pictureChanged(src)
        wait(for: [reloaded], timeout: 10)
        let redrawn = try draw(host, try XCTUnwrap(host.canvasImage(src)), src: src)
        XCTAssertEqual(try pixel(redrawn, x: 0, y: 0), second)

        // Symbolic links inside the app root are refused.
        try encode(first).write(to: outside)
        try FileManager.default.createSymbolicLink(at: freeze.appendingPathComponent("escape.png"), withDestinationURL: outside)
        let escaped = expectation(description: "symlink handle refused")
        host.onImage = { name, image in
            XCTAssertEqual(name, "app:/tmp/freeze/escape.png")
            XCTAssertNil(image)
            escaped.fulfill()
        }
        host.load(["app:/tmp/freeze/escape.png"])
        wait(for: [escaped], timeout: 10)
    }

    /// A missing `app:/` file fails once and does not re-dispatch background decodes on
    /// repeated `load` calls until the file actually appears on disk with a stamp.
    func testMissingAppFileStaysFailedUntilFileArrives() throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("canvas2d-missing-\(UUID().uuidString)")
        let freeze = root.appendingPathComponent("freeze", isDirectory: true)
        try FileManager.default.createDirectory(at: freeze, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        AppFiles.learn(["roots": ["tmp": root.path]])

        let host = Canvas2DHost()
        let src = "app:/tmp/freeze/late.png"
        let disk = freeze.appendingPathComponent("late.png")

        var results: [Bool] = []
        let failedOnce = expectation(description: "missing app:/ fails once")
        host.onImage = { name, image in
            XCTAssertEqual(name, src)
            results.append(image != nil)
            if results.count == 1 { failedOnce.fulfill() }
        }
        host.load([src])
        wait(for: [failedOnce], timeout: 10)
        XCTAssertEqual(results, [false])

        // Repeating load while the file is still missing must not start another decode.
        host.load([src])
        XCTAssertEqual(host.loadingCount, 0, "missing app:/ handle must not thrash background decodes")

        // Writing the file gives it a stamp; the next load decodes it cleanly.
        let img = try XCTUnwrap(Canvas2DSpace.srgb8.image([10, 200, 30, 255], width: 1, height: 1))
        try XCTUnwrap(canvas2DEncode(img, type: "image/png", quality: nil)).write(to: disk)
        let loaded = expectation(description: "late app:/ decodes once present")
        host.onImage = { name, image in
            XCTAssertEqual(name, src)
            XCTAssertNotNil(image)
            loaded.fulfill()
        }
        host.load([src])
        wait(for: [loaded], timeout: 10)
        XCTAssertNotNil(host.canvasImage(src))
    }
}
