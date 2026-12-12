import WebKit
import XCTest
@testable import ExactKit
@testable import ExactNativeViews
@testable import ExactWebViews
#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// When a frame's web view is made (LLP 1020.002 §9): at its create op, once
/// the node has its props, as it was told to show; a hatched one waits for the
/// module's hatches, or is made without them when the module never comes.
final class IframeEmbedTests: XCTestCase {
    private var sessions: [ExactSession] = []
    #if os(macOS)
    private var window: NSWindow?
    #else
    private var window: UIWindow?
    #endif

    override func tearDown() {
        sessions.forEach { $0.destroy() }
        sessions = []
        #if os(macOS)
        window?.close()
        #else
        window?.isHidden = true
        #endif
        window = nil
        super.tearDown()
    }

    private func until(_ seconds: Double, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
    }

    /// A session shown in a window, its first pixel drawn.
    private func session(_ label: String) throws -> ExactSession {
        guard let arm = ProcessInfo.processInfo.environment["EXACT_TEST_WEB_MODULE"] else {
            throw missing("module", "no WebKit arm: name a built one with EXACT_TEST_WEB_MODULE")
        }
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        session.webHost.moduleLocation = { arm }
        XCTAssertNil(session.boot(size: CGSize(width: 400, height: 300)).error)
        #if os(macOS)
        _ = NSApplication.shared
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFrontRegardless()
        #else
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 300)
        let host = UIViewController()
        window.rootViewController = host
        window.makeKeyAndVisible()
        let view = ExactView(session: session)
        view.frame = host.view.bounds
        host.view.addSubview(view)
        #endif
        self.window = window
        waitForActivation(session)
        return session
    }

    private func mount(_ session: ExactSession, _ props: [String: Any], style: [String: Any] = [:], y: Double = 0) {
        session.presenter.apply(wireBatch([
            ["op": "create", "id": 7001, "kind": "iframe", "props": props, "style": style],
            ["op": "roots", "ids": [7001]],
            ["op": "frame", "id": 7001, "x": 0.0, "y": y, "w": 200.0, "h": 100.0],
        ]))
    }

    func testTapAtAFramePointReachesTheZoomedGuestButton() throws {
        let session = try session("frame-point")
        let name = "app:/tmp/frame-point-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
        <button style="position:absolute;left:10px;top:10px;width:25px;height:15px"
          onclick="parent.postMessage([event.clientX,event.clientY,event.isTrusted].join(','), '*')">ready</button>
        """.utf8).write(to: file)
        let loaded = expectation(description: "guest loaded")
        session.presenter.onLoad = { if $0 == 7001 { loaded.fulfill() } }
        let pressed = expectation(description: "guest button received the click")
        session.presenter.onMessage = { id, value in
            if id == 7001 {
                XCTAssertEqual(value, "20,15,false")
                pressed.fulfill()
            }
        }
        mount(session, ["src": name])
        let node = try XCTUnwrap(session.presenter.views[7001])
        node.handlers.formUnion(["load", "message"])
        wait(for: [loaded], timeout: 30)
        let web = try XCTUnwrap(node.web as? WKWebView)
        web.pageZoom = 2
        let reply = session.webviews.tap(node, request: ["at": [40.0, 30.0]], at: [40, 30])
        XCTAssertEqual(reply["delivery"] as? String, "synthetic", "\(reply)")
        wait(for: [pressed], timeout: 5)
    }

    /// A frame whose create op already clips it with rounded corners and gives it an outward
    /// focus ring has its clip box before its web view: the page is made inside that box,
    /// so it never paints into the corners (`embedPlatformView`).
    func testAFrameMadeClippedWithAFocusRingMakesItsPageInsideTheClip() throws {
        let session = try session("frame-made-clipped")
        mount(session, ["src": ""], style: [
            "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 20,
            "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2, "outline_color": [255, 0, 0, 255]]],
        ])
        let node = try XCTUnwrap(session.presenter.views[7001])
        until(5) { node.web != nil }
        let web = try XCTUnwrap(node.web)
        let box = try XCTUnwrap(node.clipBox, "the ring leaves the clip to a box")
        XCTAssertFalse(node.clipsToBounds)
        XCTAssertTrue(web.isDescendant(of: box), "the page is clipped")
    }

    func testEmptySourcesLoadBlankAndPathlessSourcesShowMissingFiles() throws {
        let session = try session("frame-empty-source")
        let sources: [String?] = ["", "#", "?", "#missing.html", "?missing.html", "", nil]
        for (index, source) in sources.enumerated() {
            let loaded = expectation(description: "loaded source \(String(describing: source))")
            session.presenter.onLoad = { id in
                if id == 7001 { loaded.fulfill() }
            }
            if index == 0 {
                mount(session, ["src": ""])
                try XCTUnwrap(session.presenter.views[7001]).handlers.insert("load")
            } else {
                let node = try XCTUnwrap(session.presenter.views[7001])
                node.props["src"] = source
                session.webviews.update(node)
            }
            wait(for: [loaded], timeout: 30)
            let web = try XCTUnwrap(session.presenter.views[7001]?.web as? WKWebView)
            let checked = expectation(description: "source document checked")
            let readText = """
                const frame = document.getElementById('exact-frame');
                (frame ? frame.contentDocument : document).body.innerText;
                """
            web.evaluateJavaScript(readText, in: nil, in: .page) { result in
                switch result {
                case .success(let value):
                    let text = value as? String
                    if let source, !source.isEmpty {
                        XCTAssertTrue(text?.hasPrefix("\(source) is not a file under ") == true, "\(text ?? "no text")")
                    } else {
                        XCTAssertEqual(text, "")
                    }
                case .failure(let error): XCTFail("\(error)")
                }
                checked.fulfill()
            }
            wait(for: [checked], timeout: 30)
        }
    }

    /// `visibility: hidden` at create, before the web view exists, hides it
    /// once made, held or not.
    func testAHiddenFramesWebViewStaysHidden() throws {
        let session = try session("frame-hidden")
        mount(session, [:], style: ["visibility": "hidden"])
        let node = try XCTUnwrap(session.presenter.views[7001])
        until(5) { node.web != nil }
        let web = try XCTUnwrap(node.web)
        XCTAssertTrue(web.isHidden, "the web view of a frame hidden at create")
        // A new partition is a new web view in the old one's place, hidden too.
        node.props["partition"] = "memory-hidden"
        session.webviews.update(node)
        until(5) { node.web != nil && node.web !== web }
        let replaced = try XCTUnwrap(node.web)
        XCTAssertFalse(replaced === web, "a partition change replaces the web view")
        XCTAssertTrue(replaced.isHidden, "the replacing web view of a hidden frame")
    }

    #if os(macOS)
    /// A hatched frame mounted while the module may still connect waits; a
    /// module that fails to load makes it, uncalled, though it is two
    /// viewports below the window's bottom, where a held leaf waits to come near.
    func testAHatchedFrameWaitsForTheModuleOrMadeWithoutIt() throws {
        let session = try session("frame-waits")
        let natives = session.nativeViews!
        NativeViews.uninstallTable()
        natives.hasAppModule = true
        defer { natives.hasAppModule = false; NativeViews.uninstallTable() }
        XCTAssertTrue(natives.hatchesMayConnect("frame"))
        mount(session, ["hatch": "frame"], y: 900)
        let node = try XCTUnwrap(session.presenter.views[7001])
        until(0.5) { node.web != nil }
        XCTAssertNil(node.web, "a hatched frame waits for the module's hatches")
        // No artifact at the module's path: the load fails, and the frame is made.
        natives.prepareAppModule()
        XCTAssertFalse(natives.hatchesMayConnect("frame"))
        until(5) { node.web != nil }
        XCTAssertNotNil(node.web, "made without its hatch once the module will not connect")
    }
    #endif

    #if os(macOS)
    /// A page in a frame mounted 180 points down a session whose view, its owner's, has a 40-point bottom band, the
    /// frame reaching 10 above its box and 20 below, so its web view fills 130 points and its last 40 lie in the band.
    private func reachedFrame(_ label: String, page: String) throws -> (NSView, NodeView, WKWebView) {
        let session = try session(label)
        let owner = try XCTUnwrap(window?.contentView)
        owner.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: 40, right: 0)
        owner.layoutSubtreeIfNeeded()
        let name = "app:/tmp/\(label)-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: file) }
        try Data(page.utf8).write(to: file)
        let loaded = expectation(description: "guest loaded")
        session.presenter.onLoad = { if $0 == 7001 { loaded.fulfill() } }
        mount(session, ["src": name], y: 180)
        let node = try XCTUnwrap(session.presenter.views[7001])
        node.handlers.insert("load")
        wait(for: [loaded], timeout: 30)
        session.presenter.setReach(7001, NSEdgeInsets(top: 10, left: 0, bottom: 20, right: 0))
        let web = try XCTUnwrap(node.web as? WKWebView)
        XCTAssertEqual(web.frame, node.bounds, "the web view fills the reached frame")
        XCTAssertEqual(node.bounds.size, CGSize(width: 200, height: 130))
        return (owner, node, web)
    }

    /// LLP 1123 D15 on AppKit: a frame that reach draws into its owner's band tells WebKit what the band covers, and
    /// the page's fixed footer keeps clear of it.
    func testAFrameReachingIntoItsOwnersBandKeepsThePagesFixedFooterClearOfItOnTheMac() throws {
        guard #available(macOS 26.0, *) else { throw XCTSkip("WebKit's obscured insets are macOS 26's") }
        let (owner, node, web) = try reachedFrame("obscured", page: """
        <!doctype html><div id="footer" style="position:fixed;left:0;right:0;bottom:0;height:10px"></div>
        """)
        node.writeObscured(in: owner, configuration: nil)
        XCTAssertEqual(web.obscuredContentInsets.bottom, 40, accuracy: 0.01)
        XCTAssertEqual(web.obscuredContentInsets.top, 0, accuracy: 0.01)
        var footer: Double?
        until(5) {
            web.evaluateJavaScript("document.getElementById('footer').getBoundingClientRect().bottom") { value, _ in footer = value as? Double }
            return footer == 90
        }
        XCTAssertEqual(footer, 90, "the fixed footer ends above the band")
    }

    /// LLP 1123 D15 on AppKit: the range a reached frame's obscured insets move through in its owner's configuration
    /// is WebKit's viewport range; another configuration starts the range again.
    func testAFramesViewportRangeIsItsBandsRangeInItsOwnersConfigurationOnTheMac() throws {
        let (owner, node, web) = try reachedFrame("viewport-range", page: """
        <!doctype html><div id="large" style="height:100lvh"></div><div id="small" style="height:100svh"></div>
        """)
        func band(_ bottom: CGFloat, _ configuration: UInt64) {
            owner.additionalSafeAreaInsets = NSEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0)
            owner.layoutSubtreeIfNeeded()
            node.writeObscured(in: owner, configuration: configuration)
        }
        band(40, 1)
        band(20, 1)
        XCTAssertEqual(web.minimumViewportInset.bottom, 20, "the least of the band")
        XCTAssertEqual(web.maximumViewportInset.bottom, 40, "the most of it")
        var heights: [Double] = []
        until(5) {
            web.evaluateJavaScript("[large.offsetHeight, small.offsetHeight]") { value, _ in heights = (value as? [Double]) ?? [] }
            return heights.count == 2 && heights[0] - heights[1] == 20
        }
        XCTAssertEqual(heights.count == 2 ? heights[0] - heights[1] : nil, 20, "lvh less svh, \(heights)")
        band(20, 2)
        XCTAssertEqual(web.minimumViewportInset.bottom, 20)
        XCTAssertEqual(web.maximumViewportInset.bottom, 20)
    }
    #endif

    #if os(iOS)
    /// LLP 1123 D15: a frame that reach draws into its owner's band tells WebKit what the band covers.
    func testAFrameReachingIntoItsOwnersBandKeepsThePagesFixedFooterClearOfIt() throws {
        // The owner's controller gives its view a 40-point bottom band; the frame, 100 high, reaches 10
        // above its box and 20 below, so its web view fills the 130 points and its last 40 lie in the band
        let session = try session("obscured")
        let owner = try XCTUnwrap(window?.rootViewController)
        owner.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: 40, right: 0)
        owner.view.layoutIfNeeded()
        let name = "app:/tmp/obscured-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
        <div id="footer" style="position:fixed;left:0;right:0;bottom:0;height:10px"></div>
        """.utf8).write(to: file)
        let loaded = expectation(description: "guest loaded")
        session.presenter.onLoad = { if $0 == 7001 { loaded.fulfill() } }
        mount(session, ["src": name], y: 180)
        let node = try XCTUnwrap(session.presenter.views[7001])
        node.handlers.insert("load")
        wait(for: [loaded], timeout: 30)
        session.presenter.setReach(7001, UIEdgeInsets(top: 10, left: 0, bottom: 20, right: 0))
        let web = try XCTUnwrap(node.web as? WKWebView)
        XCTAssertEqual(web.frame, node.bounds, "the web view fills the reached frame")
        XCTAssertEqual(node.bounds.size, CGSize(width: 200, height: 130))
        node.writeObscured(in: owner.view, configuration: nil)
        guard #available(iOS 26.0, *) else { return }
        XCTAssertEqual(web.obscuredContentInsets, UIEdgeInsets(top: 0, left: 0, bottom: 40, right: 0))
        // The page's fixed footer ends where the band begins, 40 points above the web view's bottom
        var footer: Double?
        until(5) {
            web.evaluateJavaScript("document.getElementById('footer').getBoundingClientRect().bottom") { value, _ in footer = value as? Double }
            return footer == 90
        }
        XCTAssertEqual(footer, 90, "the fixed footer ends above the band")
    }

    /// LLP 1123 D15: the range a reached frame's obscured insets move through in its owner's
    /// configuration is WebKit's viewport range, so the page's large viewport clears the least of
    /// the band and its small one the most; another configuration starts the range again. The host
    /// writes them in the owner's own configuration as the band moves, so the test does too.
    func testAFramesViewportRangeIsItsBandsRangeInItsOwnersConfiguration() throws {
        let session = try session("viewport-range")
        let owner = try XCTUnwrap(window?.rootViewController)
        let name = "app:/tmp/range-\(UUID().uuidString).html"
        let file = try XCTUnwrap(AppFiles.url(name))
        try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: file) }
        try Data("""
        <!doctype html><meta name="viewport" content="width=device-width, initial-scale=1">
        <div id="large" style="height:100lvh"></div><div id="small" style="height:100svh"></div>
        """.utf8).write(to: file)
        let loaded = expectation(description: "guest loaded")
        session.presenter.onLoad = { if $0 == 7001 { loaded.fulfill() } }
        mount(session, ["src": name], y: 180)
        let node = try XCTUnwrap(session.presenter.views[7001])
        node.handlers.insert("load")
        wait(for: [loaded], timeout: 30)
        session.presenter.setReach(7001, UIEdgeInsets(top: 10, left: 0, bottom: 20, right: 0))
        let web = try XCTUnwrap(node.web as? WKWebView)
        func band(_ bottom: CGFloat) {
            owner.additionalSafeAreaInsets = UIEdgeInsets(top: 0, left: 0, bottom: bottom, right: 0)
            owner.view.layoutIfNeeded()
            node.syncWebObscured()
        }
        band(0)
        band(40)
        band(20)
        XCTAssertEqual(web.minimumViewportInset.bottom, 0, "the least of the band")
        XCTAssertEqual(web.maximumViewportInset.bottom, 40, "the most of it")
        // The page's large viewport is taller than its small one by the range
        var heights: [Double] = []
        until(5) {
            web.evaluateJavaScript("[large.offsetHeight, small.offsetHeight]") { value, _ in heights = (value as? [Double]) ?? [] }
            return heights.count == 2 && heights[0] - heights[1] == 40
        }
        XCTAssertEqual(heights.count == 2 ? heights[0] - heights[1] : nil, 40, "lvh less svh, \(heights)")
        // Another configuration starts again from the band as it is
        let configuration = try XCTUnwrap(OwnerUpdateIOS.configuration(of: owner, view: owner.view, tabs: nil))
        node.writeObscured(in: owner.view, configuration: configuration &+ 1)
        XCTAssertEqual(web.minimumViewportInset.bottom, 20)
        XCTAssertEqual(web.maximumViewportInset.bottom, 20)
    }
    #endif
}
