#if os(iOS) || os(macOS)
#if os(iOS)
import UIKit
#else
import AppKit
#endif
import XCTest
@testable import ExactKit

/// CSS `visibility` in transitions and `@keyframes` on macOS and iOS
/// (expo/exact#2788): flips to `visible` at the start and to `hidden` at the
/// end, gating painting, hit testing and accessibility across views.
final class VisibilityMotionTests: XCTestCase {
    #if os(iOS)
    private var window: UIWindow?
    #else
    private var window: NSWindow?
    #endif
    private var session: ExactSession?
    private var agent: Agent?
    private var start: Double = 0

    override func tearDown() {
        #if os(macOS)
        session?.presenter.dialogs.reset()
        #endif
        session?.destroy(); session = nil
        agent = nil
        #if os(iOS)
        window?.isHidden = true
        #else
        window?.close()
        #endif
        window = nil
        super.tearDown()
    }

    @MainActor
    private func boot() throws {
        let plan = try fixturePlan("VISIBILITY_MOTION")
        let session = ExactApp.shared.makeSession(label: "visibility-motion")
        self.session = session
        let size = CGSize(width: 300, height: 400)
        #if os(iOS)
        let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene
        let window = scene.map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(origin: .zero, size: size))
        window.frame = CGRect(origin: .zero, size: size)
        session.presenter.viewport.frame = window.bounds
        window.addSubview(session.presenter.viewport)
        window.makeKeyAndVisible()
        #else
        _ = NSApplication.shared
        let window = NSWindow(contentRect: CGRect(origin: .zero, size: size), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = ExactView(session: session)
        window.orderFront(nil)
        #endif
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: size).error)
        let agent = Agent(session: session)
        self.agent = agent
        start = try XCTUnwrap(agent.clock(["take": true])["clock"] as? Double)
    }

    private func clock(_ ms: Double) throws {
        XCTAssertNil(try XCTUnwrap(agent).clock(["to": start + ms])["error"])
    }

    private func view(_ name: String) throws -> NodeView {
        try XCTUnwrap(try XCTUnwrap(session).presenter.views.values.first { $0.props["testId"] == name }, name)
    }

    private func press(_ name: String) throws {
        let session = try XCTUnwrap(session)
        session.apply(session.runtime.press(try view(name).id, now: session.now()))
    }

    @MainActor
    private func hitsSelf(_ node: NodeView) -> Bool {
        let center = CGPoint(x: node.bounds.midX, y: node.bounds.midY)
        #if os(iOS)
        window?.layoutIfNeeded()
        let pt = node.convert(center, to: window)
        return window?.hitTest(pt, with: nil) === node
        #else
        window?.contentView?.layoutSubtreeIfNeeded()
        let content = window!.contentView!
        let pt = node.convert(center, to: content)
        return content.hitTest(pt) === node
        #endif
    }

    @MainActor
    func testVisibilityTransitionsAndKeyframesGatePaintHitAndAccessibility() throws {
        try boot()
        let parent = try view("parent")
        let child = try view("child")
        let keep = try view("keep")
        let delayed = try view("delayed")
        let keyed = try view("keyed")

        XCTAssertFalse(parent.cssVisibilityHidden)
        XCTAssertFalse(child.cssVisibilityHidden)
        XCTAssertTrue(hitsSelf(child))
        XCTAssertTrue(child.accessibilityExposed)
        XCTAssertTrue(delayed.cssVisibilityHidden)
        XCTAssertFalse(hitsSelf(delayed))
        XCTAssertFalse(delayed.accessibilityExposed)

        // 1. visible -> hidden (200ms linear): visible, hittable, accessible at 100ms; flips hidden at 210ms.
        try clock(100)
        try press("hide-btn")
        try clock(200)
        XCTAssertFalse(parent.cssVisibilityHidden, "parent stays visible mid-transition")
        XCTAssertFalse(child.cssVisibilityHidden, "inheriting child stays visible mid-transition")
        XCTAssertTrue(hitsSelf(child), "inheriting child still hits mid-transition")
        XCTAssertTrue(child.accessibilityExposed, "inheriting child stays accessible mid-transition")

        try clock(310)
        XCTAssertTrue(parent.cssVisibilityHidden, "parent hides at end")
        XCTAssertTrue(child.cssVisibilityHidden, "inheriting child hides at end")
        XCTAssertFalse(hitsSelf(child), "hidden child refuses hits")
        XCTAssertFalse(child.accessibilityExposed, "hidden child leaves accessibility")
        XCTAssertFalse(keep.cssVisibilityHidden, "explicit visibility=visible child stays visible")
        XCTAssertTrue(hitsSelf(keep), "explicit visibility=visible child still hits")
        XCTAssertTrue(keep.accessibilityExposed, "explicit visibility=visible child stays accessible")
        XCTAssertFalse(parent.hiddenWhole, "parent holds a visible descendant")

        // 2. Mid-transition reversal: hidden -> visible -> hidden settles hidden.
        try clock(400)
        try press("hide-btn")
        try clock(450)
        XCTAssertFalse(parent.cssVisibilityHidden, "hidden->visible flips at start")
        XCTAssertFalse(child.cssVisibilityHidden)
        try clock(460)
        try press("hide-btn")
        try clock(480)
        XCTAssertFalse(parent.cssVisibilityHidden, "reversed back to hidden stays visible until shortened end")
        try clock(600)
        XCTAssertTrue(parent.cssVisibilityHidden, "reversed transition settles hidden")
        XCTAssertTrue(child.cssVisibilityHidden)

        // 3. Delayed hidden -> visible (delay 100ms, duration 200ms).
        try clock(700)
        try press("show-btn")
        try clock(750)
        XCTAssertTrue(delayed.cssVisibilityHidden, "stays hidden during delay")
        XCTAssertFalse(hitsSelf(delayed))
        XCTAssertFalse(delayed.accessibilityExposed)
        try clock(820)
        XCTAssertFalse(delayed.cssVisibilityHidden, "flips visible right after delay")
        XCTAssertTrue(hitsSelf(delayed))
        XCTAssertTrue(delayed.accessibilityExposed)

        // 4. @keyframes animating visibility (hidden -> visible forwards).
        try clock(1000)
        try press("anim-btn")
        XCTAssertTrue(keyed.cssVisibilityHidden, "at t=0 of hidden->visible keyframes, hidden")
        XCTAssertFalse(hitsSelf(keyed))
        XCTAssertFalse(keyed.accessibilityExposed)
        try clock(1050)
        XCTAssertFalse(keyed.cssVisibilityHidden, "active phase flips visible")
        XCTAssertTrue(hitsSelf(keyed))
        XCTAssertTrue(keyed.accessibilityExposed)
    }
}
#endif
