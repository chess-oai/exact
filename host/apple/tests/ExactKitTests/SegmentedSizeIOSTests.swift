#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// A segmented control's `-exact-control-size` (LLP 1069.011.001 D8): UIKit's control is drawn
/// as tall as SwiftUI's segmented picker of that size, centred in its tablist's box.
final class SegmentedSizeIOSTests: XCTestCase {
    private var window: UIWindow!

    override func tearDown() {
        window?.isHidden = true
        window = nil
        super.tearDown()
    }

    func testASegmentDrawsTheRunAndOmitsItFromItsName() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 4, "kind": "text"],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Two"]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "children", "id": 2, "ids": [4]], ["op": "children", "id": 3, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 300, "h": 40],
            paragraphWithHiddenRun(4, before: "One", hidden: " (new)", after: ""),
        ], segments: [segmented(1, [2, 3])]))
        let control = try XCTUnwrap(p.segments.control(of: 1) as? LabelledSegmentedControl)
        XCTAssertEqual(control.titleForSegment(at: 0), "One (new)")
        XCTAssertEqual(control.segmentLabels, ["One", nil])
    }

    func testALargeSegmentedControlIsSwiftUIsLargePickersHeight() throws {
        let p = Presenter()
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "accessibilitySelected": "true"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Reading"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Finished"]],
            ["op": "children", "id": 3, "ids": [5]], ["op": "children", "id": 4, "ids": [6]],
            ["op": "children", "id": 2, "ids": [3, 4]], ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 20, "y": 100, "w": 360, "h": 64],
        ], segments: [segmented(2, [3, 4])]))
        window.layoutIfNeeded()
        let control = try XCTUnwrap(p.segments.control(of: 2))
        let own = control.intrinsicContentSize.height
        XCTAssertEqual(control.frame.height, own, accuracy: 0.5, "unsized, UIKit's own height")

        p.apply(wireBatch([["op": "style", "id": 2, "style": ["control_size": "large"]]]))
        window.layoutIfNeeded()
        // SwiftUI's segmented picker on iOS 27.1: 31 points at regular, 48 at large
        XCTAssertEqual(control.frame.height, own + 17, accuracy: 0.5, "large, SwiftUI's large picker's height")
        XCTAssertEqual(control.frame.midY, 32, accuracy: 0.5, "centred in the tablist's box")

        // The hidden tabs' height, the box before the runtime answers the control's own
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 20, "y": 100, "w": 360, "h": 37]]))
        window.layoutIfNeeded()
        XCTAssertEqual(control.frame.height, own + 17, accuracy: 0.5, "large in a shorter box, still its own height")
        XCTAssertEqual(control.frame.midY, 18.5, accuracy: 0.5, "centred in the shorter box")

        p.apply(wireBatch([["op": "style", "id": 2, "style": ["control_size": "medium"]]]))
        window.layoutIfNeeded()
        XCTAssertEqual(control.frame.height, own, accuracy: 0.5, "medium, UIKit's own height again")
    }

    /// A newly projected segmented control joins its owner already holding its segments, initial
    /// selection, and frame, with no `autoresizingMask` that would resize it outside `moveOrPlace`'s
    /// unanimated placement when the tablist narrows (e.g. a split detail column settling on launch).
    func testNewSegmentedControlHasNoAutoresizingMaskAndDoesNotAnimateOnInitialMountOrResize() throws {
        let p = Presenter()
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 700, height: 400))
        window.frame = CGRect(x: 0, y: 0, width: 700, height: 400)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "accessibilitySelected": "true"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 5, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "no-limit"]],
            ["op": "create", "id": 7, "kind": "text", "props": ["text": "constrained"]],
            ["op": "create", "id": 8, "kind": "text", "props": ["text": "standard"]],
            ["op": "children", "id": 3, "ids": [6]], ["op": "children", "id": 4, "ids": [7]], ["op": "children", "id": 5, "ids": [8]],
            ["op": "children", "id": 2, "ids": [3, 4, 5]], ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 700, "h": 400],
            ["op": "frame", "id": 2, "x": 20, "y": 40, "w": 640, "h": 31],
        ], segments: [segmented(2, [3, 4, 5])]))
        let control = try XCTUnwrap(p.segments.control(of: 2) as? LabelledSegmentedControl)
        XCTAssertEqual(control.autoresizingMask, [], "segment host places the control explicitly without autoresizing")
        XCTAssertEqual(control.numberOfSegments, 3)
        XCTAssertEqual(control.selectedSegmentIndex, 0)
        XCTAssertEqual(control.frame.width, 640, accuracy: 0.5)
        let mount = try XCTUnwrap(control.firstWindowMount, "entering a window records the pre-mount snapshot")
        XCTAssertEqual(mount.segments, 3, "segments were populated before joining the window")
        XCTAssertEqual(mount.selected, 0, "initial selection was set before joining the window")
        XCTAssertEqual(mount.frame.width, 640, accuracy: 0.5, "initial frame was sized before joining the window")
        XCTAssertEqual(mount.autoresizing, [], "no autoresizingMask when joining the window")

        // Permanent CAMatchMoveAnimation keys (e.g. iOS 26/27 Liquid Glass lens punchout) stay attached;
        // check `Agent.wallMotion` so any real timed motion animation fails immediately.
        XCTAssertFalse(Agent.wallMotion(under: control.layer), "initial mount adds no in-flight motion animations")

        // Changing `owner.frame` directly must not autoresizing-resize `control` with animations enabled.
        let owner = try XCTUnwrap(p.views[2])
        owner.frame = CGRect(x: 20, y: 40, width: 357, height: 31)
        XCTAssertEqual(control.frame.width, 640, accuracy: 0.5, "owner frame change alone does not bypass moveOrPlace")

        // Narrow the tablist through a batch (as a split view's detail column narrows on launch).
        p.apply(wireBatch([["op": "frame", "id": 2, "x": 20, "y": 40, "w": 357, "h": 31]]))
        XCTAssertEqual(control.frame.width, 357, accuracy: 0.5)
        XCTAssertFalse(Agent.wallMotion(under: control.layer), "unanimated resize adds no in-flight motion animations")
    }

    /// A `role="switch"` with initial `checked="true"` mounts in its ON state without animating
    /// before its owner has been shown (exercising `ExactSwitch`'s debug assertion).
    func testSwitchWithInitialCheckedMountsWithoutAnimation() throws {
        let p = Presenter()
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch", "checked": "true"]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 20, "y": 40, "w": 60, "h": 31],
        ]))
        let toggle = try XCTUnwrap(p.controls.controls[2] as? UISwitch)
        XCTAssertTrue(toggle.isOn, "initial checked state lands immediately")
        XCTAssertFalse(Agent.wallMotion(under: toggle.layer), "initial checked mount adds no in-flight motion animations")
    }

    /// A tablist the kernel decides is a tab bar, each of its tabs a symbol over its words once a third child leaves,
    /// is UIKit's tab bar of those tabs, whose faces are read from the children that stay: a child leaving keeps its
    /// place for its exit but is no longer its tab's. The bar spans the box's whole height, so its report is the
    /// least the content box can be, the bar's height less the padding above it.
    func testATabBarReportsItsContentBoxFromTheTabsThatStay() throws {
        let p = Presenter()
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        var reports: [CGSize?] = []
        p.onIntrinsic = { sizes in
            for (id, size) in sizes where id == 2 { reports.append(size) }
        }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "accessibilitySelected": "true"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 5, "kind": "image", "props": ["imageSource": "symbol:add"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "New"]],
            ["op": "create", "id": 7, "kind": "image", "props": ["imageSource": "symbol:star"]],
            ["op": "create", "id": 8, "kind": "text", "props": ["text": "Saved"]],
            ["op": "create", "id": 9, "kind": "text", "props": ["text": "Draft"]],
            ["op": "children", "id": 3, "ids": [5, 6, 9]], ["op": "children", "id": 4, "ids": [7, 8]],
            ["op": "children", "id": 2, "ids": [3, 4]], ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 400],
            ["op": "frame", "id": 2, "x": 0, "y": 100, "w": 400, "h": 70],
            contentOp(2, 400, 70, padding: [10, 0, 0, 0]),
        ]))
        XCTAssertNil(p.segments.bar(of: 2), "kept as authored")
        p.apply(wireBatch([["op": "exit", "id": 9]], segments: [tabBar(2, [3, 4])]))
        let bar = try XCTUnwrap(p.segments.bar(of: 2))
        XCTAssertEqual(bar.items?.map(\.title), ["New", "Saved"], "a leaving child is no longer its tab's")
        window.layoutIfNeeded()
        waitForMainQueue("the bar's report")
        let height = bar.sizeThatFits(CGSize(width: 400, height: 0)).height
        XCTAssertEqual(bar.frame.height, 70, "the box's whole height")
        XCTAssertEqual(try XCTUnwrap(reports.last ?? nil).height, height - 10, accuracy: 0.5, "its content box's least")

        p.apply(wireBatch([
            ["op": "props", "id": 6, "clear": ["text"]],
            paragraphWithHiddenRun(6, before: "New", hidden: " (local)", after: ""),
        ]))
        XCTAssertEqual(bar.items?.first?.title, "New (local)")
        XCTAssertEqual(bar.items?.first?.accessibilityLabel, "New")

        // The text-only fallback names the item from the tab's content.
        p.apply(wireBatch([["op": "children", "id": 3, "ids": [6]]], segments: [tabBar(2, [3, 4])]))
        XCTAssertEqual(bar.items?.first?.title, "New (local)")
        XCTAssertEqual(bar.items?.first?.accessibilityLabel, "New")
    }

    /// UIKit's heights are measured once for each set of traits (`SegmentedMeasureCache.configure`): the same traits
    /// again build no probe control, and new ones measure again.
    func testUIKitsHeightsAreMeasuredOncePerSetOfTraits() throws {
        let cache = SegmentedMeasureCache()
        let original = try XCTUnwrap(ControlLink.segmentHeights)
        defer { ControlLink.segmentHeights = original }
        var probes = 0
        ControlLink.segmentHeights = { probes += 1; return original($0) }
        let surface = UIView(frame: CGRect(x: 0, y: 0, width: 400, height: 100))
        let large = UITraitCollection(preferredContentSizeCategory: .large)
        XCTAssertTrue(cache.configure(large, in: surface))
        XCTAssertFalse(cache.configure(large, in: surface))
        XCTAssertEqual(probes, 1, "the same traits measure nothing")
        cache.configure(UITraitCollection(preferredContentSizeCategory: .accessibilityExtraExtraExtraLarge), in: surface)
        XCTAssertEqual(probes, 2, "new traits measure again")
    }

    /// The kernel asks for UIKit's control's height before the layout that places it (`SegmentedMeasureCache`):
    /// the boot's first batch has each group at its final height, the control's where its tabs are shorter (words,
    /// small pictures, a large radio group), its tabs' where they are taller (native buttons' symbols), and the
    /// reports of the controls' sizes, a turn later, lay nothing out. Once the boot's layouts are counted one more
    /// follows, in whichever turn it lands: the commit of the data's activation, which waits for the first draw.
    func testASegmentedControlsTablistHasItsHeightInTheFirstLayout() throws {
        let session = try boot()
        var first: [String: CGFloat] = [:]
        for id in ["choices", "pictures", "symbols", "large"] {
            let group = try node(session, id)
            let drawn = try XCTUnwrap(session.presenter.segments.control(of: group.id), "\(id) is a segmented control")
            first[id] = group.bounds.height
            if id != "symbols" {
                XCTAssertEqual(group.bounds.height, drawn.frame.height, accuracy: 0.5, "\(id): the control's height in the first batch")
            }
        }
        XCTAssertEqual(first["large"] ?? 0, (first["choices"] ?? 0) + 17, accuracy: 0.5, "SwiftUI's large picker's height")
        let booted = try kernelLayouts(session)
        until("the data's activation and the controls' sizes reported") {
            session.dataActivated && !session.presenter.controls.owesSizes && session.presenter.intrinsicSizes.isEmpty
        }
        waitForMainQueue("the reports applied")
        XCTAssertEqual(try kernelLayouts(session), booted + 1, "the data's activation lays out once, and the reports lay nothing out")
        for (id, height) in first {
            XCTAssertEqual(try node(session, id).bounds.height, height, accuracy: 0.5, "\(id) keeps its first height")
        }
        let list = try node(session, "choices")
        XCTAssertEqual(try node(session, "below").frame.minY, list.frame.maxY, accuracy: 0.5, "what follows stays put")
    }

    /// A tablist whose tabs have no press handler is kept as authored, as the kernel knows (`Kernel::set_presses`):
    /// it has its tabs' own height in the batch that shows it, and the host's report of no control lays nothing out.
    func testATablistKeptAsAuthoredHasItsTabsHeightInTheBatchThatShowsIt() throws {
        let session = try boot()
        until("the data's activation and the boot's reports") {
            session.dataActivated && !session.presenter.controls.owesSizes && session.presenter.intrinsicSizes.isEmpty
        }
        waitForMainQueue("the reports applied")
        session.presenter.press(try node(session, "show-plain").id)
        let plain = try node(session, "plain")
        XCTAssertNil(session.presenter.segments.control(of: plain.id), "kept as authored")
        // Its tabs' words and padding are shorter than UIKit's control
        XCTAssertLessThan(plain.bounds.height, 30.5, "its tabs' own height in the press's batch")
        let pressed = try kernelLayouts(session)
        until("the host's report") { !session.presenter.controls.owesSizes && session.presenter.intrinsicSizes.isEmpty }
        waitForMainQueue("the report applied")
        XCTAssertEqual(try kernelLayouts(session), pressed, "the report lays nothing out")
    }

    /// `segmented-first-layout.contract` booted in a window, its first batch applied.
    private func boot() throws -> ExactSession {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_SEGMENTED_FIRST_LAYOUT_PLAN"], "build.mjs --test --ios compiles the fixture's plan")
        let session = ExactApp.shared.makeSession(label: "segmented-first-layout")
        addTeardownBlock { session.destroy() }
        let p = session.presenter
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        window.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: window.bounds.size).error)
        window.layoutIfNeeded()
        return session
    }

    private func node(_ session: ExactSession, _ testId: String) throws -> NodeView {
        try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == testId }, "no \(testId)")
    }

    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(done(), what)
    }

    /// The kernel layouts the session has run, which a development build counts from boot (`perf`).
    private func kernelLayouts(_ session: ExactSession) throws -> Int {
        let reply = session.agent("{\"op\":\"perf\"}")
        let object = try XCTUnwrap(try JSONSerialization.jsonObject(with: Data(reply.utf8)) as? [String: Any], reply)
        let counts = (object["work"] as? [String: Any])?["counts"] as? [String: Any]
        return try XCTUnwrap(counts?["kernelLayouts"] as? Int, reply)
    }
}
#endif
