#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactImages

/// LLP 1031 D3: resources follow the containing view, including a display
/// scale change that leaves every logical point and the live runner intact.
final class DisplayIOSTests: XCTestCase {
    func testDisplayScaleChangesUpdateTheSameSessionsBudgetWithoutResizingIt() {
        let session = ExactApp.shared.makeSession(label: "display")
        defer { session.destroy() }
        let view = ExactView(session: session)
        view.frame = CGRect(x: 0, y: 0, width: 1200, height: 1000)
        view.traitOverrides.displayScale = 1
        view.updateTraitsIfNeeded()
        view.fit()
        XCTAssertTrue(session.booted, session.bootError ?? "did not boot")
        let runtime = session.runtime.rt, raster = session.loader.id
        let points = session.viewportSize
        XCTAssertEqual(session.loader.budget, 38_400_000)
        view.traitOverrides.displayScale = 3
        view.updateTraitsIfNeeded()
        view.fit()
        XCTAssertEqual(session.viewportSize, points)
        XCTAssertEqual(session.runtime.rt, runtime)
        XCTAssertEqual(session.loader.id, raster)
        XCTAssertEqual(session.loader.budget, 192 * 1024 * 1024)
        view.frame.size = CGSize(width: 402, height: 700)
        view.fit()
        XCTAssertEqual(session.viewportSize, CGSize(width: 402, height: 700))
        XCTAssertEqual(session.loader.budget, 81_043_200)
        view.traitOverrides.displayScale = 1
        view.updateTraitsIfNeeded()
        view.fit()
        XCTAssertEqual(session.loader.budget, 32 * 1024 * 1024)
        XCTAssertEqual(session.runtime.rt, runtime)
        XCTAssertEqual(session.loader.id, raster)
    }

    @MainActor
    func testExactViewportFullscreenIsAlwaysFalseOnIOS() throws {
        let savedAgent = DisplayPreferences.agent, savedContrast = DisplayPreferences.agentContrast
        defer { DisplayPreferences.agent = savedAgent; DisplayPreferences.agentContrast = savedContrast }
        let session = ExactApp.shared.makeSession(label: "viewport-fullscreen-ios")
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 390, height: 844))
        let view = ExactView(session: session)
        view.frame = window.bounds
        window.addSubview(view)
        window.makeKeyAndVisible()
        defer { window.isHidden = true; session.destroy() }
        XCTAssertNil(session.boot(plan: try fixturePlan("VIEWPORT_FULLSCREEN"), size: window.bounds.size).error)

        func assertState(mode expectedMode: String, file: StaticString = #filePath, line: UInt = #line) throws {
            let state = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(session.runtime.agent("{\"op\":\"state\"}").utf8)) as? [String: Any], file: file, line: line)
            let device = try XCTUnwrap(state["device"] as? [String: Any], file: file, line: line)
            XCTAssertEqual(device["displayMode"] as? String, expectedMode, file: file, line: line)
            XCTAssertEqual(device["fullscreen"] as? Bool, false, file: file, line: line)
            let viewport = try XCTUnwrap((state["resources"] as? [String: Any])?["viewport"] as? [String: Any], file: file, line: line)
            XCTAssertEqual(viewport["displayMode"] as? String, expectedMode, file: file, line: line)
            XCTAssertEqual(viewport["fullscreen"] as? Bool, false, file: file, line: line)
            XCTAssertEqual(session.presenter.views.values.first { $0.props["testId"] == "fullscreen" }?.props["text"], "false", file: file, line: line)
        }

        try assertState(mode: "standalone")
        XCTAssertNil(session.agentInstance.prefer(["media": ["display-mode": "fullscreen"]])["error"])
        try assertState(mode: "fullscreen")
    }
}
#endif
