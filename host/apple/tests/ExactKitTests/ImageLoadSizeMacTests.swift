// @ref LLP 1011 §2 — an image's `load` hands an action that declares one more parameter its `ImageLoadEvent`: the
// natural size the host reported to layout before it. That report waits for the session to be idle (`whenIdle`),
// behind a list fill in flight, and the `load` waits behind it (`RasterLoader.announce`), so the size is in the
// kernel when the runner builds the record.
// It compiles its plan with the Contract compiler through `Process`, which iOS lacks; the loader is shared code.
#if os(macOS)
import AppKit
import XCTest
@testable import ExactImages
@testable import ExactKit

final class ImageLoadSizeMacTests: XCTestCase {
    private var sessions: [ExactSession] = []
    private var windows: [NSWindow] = []

    override func tearDown() {
        sessions.forEach { $0.destroy() }; sessions = []
        windows.forEach { $0.close() }; windows = []
        super.tearDown()
    }

    private func compile(_ source: String) throws -> Data {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        try source.write(to: dir.appendingPathComponent("app.contract"), atomically: true, encoding: .utf8)
        let compiler = Process()
        compiler.executableURL = URL(fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_CONTRACT"], "build.mjs --test builds the Contract compiler and names it"))
        compiler.arguments = ["build", dir.appendingPathComponent("app.contract").path, "-o", dir.appendingPathComponent("app.plan").path]
        let errors = Pipe()
        compiler.standardError = errors
        try compiler.run()
        let said = String(decoding: errors.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        compiler.waitUntilExit()
        XCTAssertEqual(compiler.terminationStatus, 0, said)
        return try Data(contentsOf: dir.appendingPathComponent("app.plan"))
    }

    private func seen(_ session: ExactSession) -> String? {
        let reply = try? JSONSerialization.jsonObject(with: Data(session.agent(#"{"op":"state"}"#).utf8)) as? [String: Any]
        return (reply?["slots"] as? [String: Any])?["seen"] as? String
    }

    private func node(_ session: ExactSession, testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, "missing \(testId)")
    }

    func testALoadHeldBehindAFillHandsTheSizeReportedBeforeItOnce() throws {
        _ = NSApplication.shared
        ExactImages.install()
        // A 4 by 3 PNG, shown by a press once the fill is held, so its size report and its `load` both meet the fill.
        let source = """
        component App
          state shown = false
          state seen = ""
          action show
            shown = true
          action loaded(e: ImageLoadEvent)
            seen = `${seen}${e.naturalWidth}x${e.naturalHeight};`
          view
            column
              button "Show" press=show testId="show"
              if shown
                image "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAADCAYAAAC09K7GAAAAD0lEQVR4nGP4jwYYCAoAAMOnL9EbOor0AAAAAElFTkSuQmCC" width=40 height=30 load=loaded testId="picture"

        """
        let size = CGSize(width: 320, height: 240)
        let session = ExactApp.shared.makeSession(label: "image-load-size")
        sessions.append(session)
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        windows.append(window)
        let view = ExactView(session: session)
        view.frame = NSRect(origin: .zero, size: size)
        window.contentView = view
        XCTAssertNil(session.boot(plan: try compile(source), size: size).error)
        waitForMainQueue("the boot's turn")
        session.drainFill()
        let loader = try XCTUnwrap(session.rasters as? RasterLoader)

        let show = try node(session, testId: "show")
        session.holdFillForTests()
        session.apply(session.runtime.press(show.id, now: session.now()))
        waitFor("the picture mounts") { session.presenter.views.values.contains { $0.props["testId"] == "picture" } }
        let picture = try node(session, testId: "picture")
        waitFor("the picture's load is announced") { loader.testAnnounced.contains { $0.view == picture.id && $0.failure == nil } }
        waitForMainQueue("the announced load's turn")
        XCTAssertEqual(seen(session), "", "the load waits behind the size report, which waits behind the fill")

        session.publishFillForTests(0, Batch(ops: [], timers: false, motion: false, clock: nil, error: nil), lease: session.runtime.completionLease)
        session.drainFill()
        waitFor("the load's action runs") { seen(session) == "4x3;" }
        waitForMainQueue("any later load")
        XCTAssertEqual(seen(session), "4x3;", "one load, with the size reported before it")
    }
}
#endif
