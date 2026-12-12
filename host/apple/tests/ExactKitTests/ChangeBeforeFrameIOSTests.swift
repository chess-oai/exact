#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactCollections

/// A change action a commit makes due runs before the frame that shows the commit (LLP 1092 D14): rows that mount with
/// an instant keyed `scrollIntoView` due show its row centred in every frame Core Animation commits with them.
final class ChangeBeforeFrameIOSTests: XCTestCase {
    private var window: UIWindow?
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    /// `host/apple/tests/fixtures/change-before-frame.contract`: a press mounts 300 rows of 44 to 104 points, estimated
    /// at 32, in a list that opens at its end, and its change action centres row 150.
    func testRowsAPressMountsShowTheRowItsChangeRevealsCentredFromTheirFirstFrame() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "Core Animation commits frames only in a scene window") }
        try checkFrames(opening: "open")
    }

    /// The same rows mounted by a timer, whose advance the owner posts to main (LLP 1072.000 §4 B).
    func testRowsATimerMountsShowTheRowItsChangeRevealsCentredFromTheirFirstFrame() throws {
        guard UIApplication.shared.connectedScenes.first is UIWindowScene else { throw missing("scene", "Core Animation commits frames only in a scene window") }
        try checkFrames(opening: "open-later")
    }

    /// Presses `opening` and checks each frame from the first with a row in the window, after Core Animation's commit
    /// (its observer's order is 2,000,000): row 150 shows in the port's middle.
    private func checkFrames(opening: String) throws {
        let session = try fixture("CHANGE_BEFORE_FRAME")
        var frames = 0, worst: (gap: CGFloat, at: String) = (0, ""), trace: [String] = []
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 2_000_001) { _, _ in
            guard let list = view(session, "list"), list.window != nil, let sv = list.scroll, !sv.bounds.isEmpty,
                  session.presenter.views.values.contains(where: { $0.window != nil && ($0.props["testId"] ?? "").hasPrefix("row-") }) else { return }
            frames += 1
            let port = list.convert(sv.frame, to: nil)
            let middle = (port.minY + sv.adjustedContentInset.top + port.maxY - sv.adjustedContentInset.bottom) / 2
            let row = view(session, "row-150").flatMap { $0.window == nil ? nil : $0.convert($0.bounds, to: nil) }
            let gap = row.map { $0.midY - middle } ?? .infinity
            trace.append("\(frames): gap \(row == nil ? "absent" : "\(Int(gap.rounded()))") offset \(Int(sv.contentOffset.y)) reveals \(view(session, "reveals")?.props["text"] ?? "-")")
            if abs(gap) > abs(worst.gap) { worst = (gap, "frame \(frames): row 150 \(row == nil ? "absent" : "\(gap) points from the port's middle")") }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
        defer { CFRunLoopRemoveObserver(CFRunLoopGetMain(), observer, .commonModes) }
        session.presenter.press(try XCTUnwrap(view(session, opening)).id)
        until("the change revealed row 150") { view(session, "reveals")?.props["text"] == "1" && view(session, "row-150")?.window != nil }
        RunLoop.main.run(until: Date().addingTimeInterval(0.5))
        XCTAssertGreaterThan(frames, 0, "frames were committed with rows in the window")
        XCTAssertLessThanOrEqual(abs(worst.gap), 1, "every committed frame with rows shows row 150 centred: \(worst.at); \(trace.prefix(8).joined(separator: ", "))")
    }

    /// The fixture `key` in a window of the test host's scene, the screen's size.
    private func fixture(_ key: String) throws -> ExactSession {
        let plan = try fixturePlan(key)
        let session = ExactApp.shared.makeSession(label: "change-before-frame")
        sessions.append(session)
        let view = ExactView(session: session)
        let host = UIViewController()
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.first as? UIWindowScene)
        let window = UIWindow(windowScene: scene)
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: plan, size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        until("the page is laid out") { view.window != nil && !session.presenter.views.isEmpty }
        view.fit()
        return session
    }

    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(done(), what)
    }
}

/// The node whose `testId` is `testId`, or nil while it is not there.
private func view(_ session: ExactSession, _ testId: String) -> NodeView? {
    session.presenter.views.values.first { $0.props["testId"] == testId }
}
#endif
