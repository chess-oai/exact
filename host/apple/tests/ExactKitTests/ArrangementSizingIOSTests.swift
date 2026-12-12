#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNativeViews

final class ArrangementSizingIOSTests: XCTestCase {
    private var session: ExactSession?
    private var window: UIWindow?
    /// What a hatch does when it hears its words change.
    nonisolated(unsafe) private static var changed: (() -> Void)?

    override func tearDown() {
        session?.destroy(); session = nil
        window?.isHidden = true; window = nil
        Self.changed = nil
        NativeViews.uninstallTable()
        super.tearDown()
    }

    private func booted(_ size: CGSize = CGSize(width: 600, height: 800)) throws -> ExactSession {
        let path = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_ARRANGEMENT_SIZING_PLAN"])
        let session = ExactApp.shared.makeSession(label: "arrangement-sizing")
        self.session = session
        let host = UIViewController(), view = ExactView(session: session)
        let window = UIWindow(frame: CGRect(origin: .zero, size: size))
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(view)
        self.window = window
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: path)), size: window.bounds.size).error)
        view.frame = host.view.bounds
        view.layoutIfNeeded()
        return session
    }

    @available(iOS 27.1, *)
    private func fixture(_ size: CGSize = CGSize(width: 600, height: 800)) throws -> (ExactSession, UIArrangementViewController, UIView) {
        let session = try booted(size)
        let controller = UIArrangementViewController()
        controller.updateArrangement(split(.intrinsic))
        XCTAssertTrue(session.presenter.arrangements.set(try node("arrangement").id, controller: controller))
        let pane = try XCTUnwrap(controller.viewController(for: .primary)?.view)
        return (session, controller, pane)
    }

    /// Put the fixture in the scene's window and report whether UIKit shows both panes.
    @available(iOS 27.1, *)
    private func showAcross(_ controller: UIArrangementViewController, in scene: UIWindowScene) -> Bool {
        window?.windowScene = scene
        controller.updateArrangement(across(.automatic))
        window?.layoutIfNeeded(); controller.view.layoutIfNeeded()
        return controller.viewController(for: .secondary)?.viewIfLoaded?.window != nil
    }

    private func node(_ name: String) throws -> NodeView {
        try XCTUnwrap(session?.presenter.views.values.first { $0.props["testId"] == name }, name)
    }

    @available(iOS 27.1, *)
    private func split(_ dimension: UISplitArrangement.Dimension) -> UISplitArrangement {
        var split = UISplitArrangement().axes(.vertical)
        var properties = split.defaultViewProperties
        properties.height.minimum = .absolute(0)
        properties.height.preferred = dimension
        properties.height.maximum = .fractional(1)
        split.setViewProperties(properties, for: .primary)
        return split
    }

    /// Panes side by side, the primary's width `dimension`.
    @available(iOS 27.1, *)
    private func across(_ dimension: UISplitArrangement.Dimension) -> UISplitArrangement {
        var split = UISplitArrangement().axes(.horizontal)
        var properties = split.defaultViewProperties
        properties.width.minimum = .absolute(0)
        properties.width.preferred = dimension
        properties.width.maximum = .fractional(1)
        split.setViewProperties(properties, for: .primary)
        return split
    }

    private func fitted(_ pane: UIView, width: CGFloat) -> CGSize {
        pane.systemLayoutSizeFitting(CGSize(width: width, height: 800),
                                    withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel)
    }

    /// LLP 1123 D2, D16: a shown pane's update is sampled with its block, as a route's is, so its band moving at an
    /// unchanged size is an update the take holds.
    func testAShownPanesUpdateIsTakenWithItsBlock() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements are iOS 27.1's") }
        let (session, controller, _) = try fixture()
        let p = session.presenter, primary = try node("primary")
        p.owners.samplesOwners = true
        let holder = try XCTUnwrap(p.arrangements.shownPanes[primary.id], "the primary pane is shown")
        // A pane of a set height, which a band leaves at its size; one sized to its content grows by the band (LLP 1123 D7)
        controller.updateArrangement(split(.absolute(300)))
        p.owners.publish()
        waitFor("the pane's update is taken at its set height") {
            self.window?.layoutIfNeeded()
            return p.owners.toldUpdates[primary.id] != nil && p.owners.told[primary.id]?.block == .size(holder.view.bounds.size)
                && abs(holder.view.bounds.height - 300) < 1
        }
        let top = holder.view.safeAreaInsets.top, block = p.owners.told[primary.id]?.block
        holder.additionalSafeAreaInsets.top += 20
        window?.layoutIfNeeded()
        p.owners.publish()
        // Each take sends the updates it sampled with the blocks, so the update told is the one taken
        waitFor("the band's move is an update") { p.owners.toldUpdates[primary.id]?.band?.top == top + 20 }
        XCTAssertEqual(p.owners.told[primary.id]?.block, block, "at the size it had")
        holder.additionalSafeAreaInsets.top -= 20
    }

    func testWithoutNavigationAPaneTakenOutIsCoveredWholeUntilItIsPutBack() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let make = NavigationLink.make, makeModals = NavigationLink.makeModals
        NavigationLink.make = nil; NavigationLink.makeModals = nil
        defer { NavigationLink.make = make; NavigationLink.makeModals = makeModals }
        try takeOutAndPutBack(navigation: false)
    }

    func testAPaneTakenOutStaysCoveredWholeThroughANavigationReset() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        try takeOutAndPutBack(navigation: true)
    }

    @available(iOS 27.1, *)
    private func takeOutAndPutBack(navigation linked: Bool) throws {
        let (session, controller, _) = try fixture()
        let p = session.presenter
        XCTAssertEqual(p.navigation is NoNavigation, !linked)
        XCTAssertEqual(p.modals is NoModals, !linked)
        let holder = try XCTUnwrap(controller.viewController(for: .secondary) as? ArrangementPaneController), id = holder.node.id
        waitForMainQueue("the arrangement's setup pass")
        var told: [HostCover?] = [], tell = p.onCovers
        p.onCovers = { changes in told += changes.filter { $0.0 == id }.map(\.1); tell?(changes) }
        controller.setViewController(nil, for: .secondary)
        waitFor("the pane taken out is told covered whole") { told.last == .whole && holder.node.bounds.isEmpty }
        if linked {
            // A batch on a root without `navigationBack` resets the navigation host, which tells nothing of the pane
            p.apply(facesBatch())
            waitForMainQueue("the batch's work")
            XCTAssertEqual(told, [.whole])
        }
        controller.setViewController(holder, for: .secondary)
        waitFor("the pane put back is told uncovered and laid out") { told.last == .some(nil) && !holder.node.bounds.isEmpty }
        waitForMainQueue("a pass still queued")
        XCTAssertEqual(told, [.whole, nil], "each change is told once, and a pane shown is never told covered")
    }

    /// A batch can draw a pane whose arrangement just went as a bare layer, as it draws any inert box: a cover its
    /// arrangement left it goes all the same.
    func testAPaneDrawnAsALayerIsUncovered() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let p = Presenter(), host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 600, height: 800))
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["hatch": "arrangement"]],
            ["op": "create", "id": 2, "kind": "view", "style": ["background_color": [255, 0, 0, 255]]],
            ["op": "create", "id": 3, "kind": "view", "style": ["background_color": [0, 0, 255, 255]]],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 800.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 600.0, "h": 400.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 400.0, "w": 600.0, "h": 400.0],
        ]))
        let controller = UIArrangementViewController()
        XCTAssertTrue(p.arrangements.set(1, controller: controller))
        let holder = try XCTUnwrap(controller.viewController(for: .secondary) as? ArrangementPaneController), id = holder.node.id
        waitForMainQueue("the arrangement's setup pass")
        var told: [HostCover?] = []
        p.onCovers = { changes in told += changes.filter { $0.0 == id }.map(\.1) }
        controller.setViewController(nil, for: .secondary)
        waitFor("the pane taken out is told covered whole") { told == [.whole] }
        XCTAssertTrue(p.arrangements.set(1, controller: nil))
        p.apply(wireBatch([["op": "style", "id": Int(id), "style": ["background_color": [0, 255, 0, 255]]]]))
        XCTAssertTrue(p.flats.isFlat(id), "the pane is drawn as a layer before the next pass")
        waitFor("and is told uncovered") { told == [.whole, nil] }
    }

    /// A popover's or dialog's cover is the menus' to tell, as the kernel opens one told uncovered: a native arrangement
    /// tells none for a pane that is one, with navigation and without, and uncovers none that became one while hidden.
    func testAPaneThatIsAPopoverOrDialogIsToldNoCover() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let make = NavigationLink.make, makeModals = NavigationLink.makeModals
        defer { NavigationLink.make = make; NavigationLink.makeModals = makeModals }
        let popover = ["popover": "auto"], cases: [(created: [String: String], becomes: [String: String])] =
            [(popover, [:]), (["semanticTag": "dialog"], [:]), ([:], popover)]
        for linked in [true, false] {
            NavigationLink.make = linked ? make : nil; NavigationLink.makeModals = linked ? makeModals : nil
            for (created, becomes) in cases { try takeOutAndPutBack(created: created, becomes: becomes, linked: linked) }
        }
    }

    @available(iOS 27.1, *)
    private func takeOutAndPutBack(created: [String: String], becomes: [String: String], linked: Bool) throws {
        let what = "\(created) \(becomes), navigation \(linked)"
        let p = Presenter(), host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 600, height: 800))
        window.rootViewController = host
        window.makeKeyAndVisible()
        self.window = window
        defer { window.isHidden = true }
        XCTAssertEqual(p.navigation is NoNavigation, !linked)
        p.viewport.frame = host.view.bounds
        host.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["hatch": "arrangement"]],
            ["op": "create", "id": 2, "kind": "view"], ["op": "create", "id": 3, "kind": "view", "props": created],
            ["op": "children", "id": 1, "ids": [2, 3]], ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 600.0, "h": 800.0],
        ]))
        let controller = UIArrangementViewController()
        XCTAssertTrue(p.arrangements.set(1, controller: controller), what)
        let holder = try XCTUnwrap(controller.viewController(for: .secondary) as? ArrangementPaneController)
        XCTAssertEqual(holder.node.id, 3, what)
        waitForMainQueue("the arrangement's setup pass")
        var told: [HostCover?] = []
        p.onCovers = { changes in told += changes.filter { $0.0 == 3 }.map(\.1) }
        controller.setViewController(nil, for: .secondary)
        waitFor("a pass reads the pane hidden") { p.arrangements.hidden.contains(3) }
        waitForMainQueue("its report")
        let hidden: [HostCover?] = becomes.isEmpty ? [] : [.whole]
        XCTAssertEqual(told, hidden, what)
        p.apply(wireBatch([["op": "props", "id": 3, "set": becomes]]))
        controller.setViewController(holder, for: .secondary)
        controller.view.layoutIfNeeded()
        waitFor("a pass reads the pane shown") { !p.arrangements.hidden.contains(3) }
        waitForMainQueue("its report")
        XCTAssertEqual(told, hidden, what)
    }

    func testProposalsMeasureAuthoredTextWithoutChangingItsAllocation() throws {
        let session = try booted()
        let primary = try node("primary")
        session.apply(session.runtime.blocks([(primary.id, .size(CGSize(width: 600, height: 300)))]))
        let holder = ArrangementPaneController(node: primary, room: { CGSize(width: 600, height: 800) }, changed: {})
        let pane = try XCTUnwrap(holder.view)
        let frame = primary.frame, batches = session.appliedBatches
        XCTAssertEqual(fitted(pane, width: 240), CGSize(width: 240, height: 60))
        XCTAssertEqual(pane.sizeThatFits(CGSize(width: 240, height: 800)).height, 60)
        XCTAssertEqual(pane.systemLayoutSizeFitting(CGSize(width: 240, height: 0),
                       withHorizontalFittingPriority: .required, verticalFittingPriority: .fittingSizeLevel),
                       CGSize(width: 240, height: 60), "a fitting height is content sized even under a zero proposal")
        XCTAssertEqual(primary.frame, frame, "trial measurement preserves committed geometry")
        XCTAssertEqual(session.appliedBatches, batches, "measurement sends no allocation back")
        session.presenter.press(try node("change-text").id)
        let wide = fitted(pane, width: 240), narrow = fitted(pane, width: 120)
        XCTAssertGreaterThan(wide.height, 60)
        XCTAssertGreaterThan(narrow.height, wide.height, "the proposal determines text wrapping")
        let before = primary.frame
        for _ in 0..<10 { XCTAssertEqual(fitted(pane, width: 120), narrow) }
        XCTAssertEqual(primary.frame, before)
    }

    func testContentChangesInvalidateTheHoldersIntrinsicSizeAndAllocationDoesNot() throws {
        let session = try booted(), primary = try node("primary")
        let holder = ArrangementPaneController(node: primary, room: { CGSize(width: 600, height: 800) }, changed: {})
        let pane = try XCTUnwrap(holder.view)
        XCTAssertEqual(pane.intrinsicContentSize.width, UIView.noIntrinsicMetric, "the initial block has not been installed")
        session.apply(session.runtime.blocks([(primary.id, .size(.zero))]))
        holder.contentChanged()
        XCTAssertEqual(pane.intrinsicContentSize.height, 60, "a refused measurement is retried after allocation")
        let stack = UIStackView(arrangedSubviews: [pane, UIView()])
        stack.axis = .vertical
        stack.frame = CGRect(x: 0, y: 0, width: 600, height: 800)
        window?.rootViewController?.view.addSubview(stack)
        stack.layoutIfNeeded()
        XCTAssertEqual(pane.bounds.height, 60)
        session.presenter.press(try node("add-row").id)
        holder.contentChanged()
        stack.layoutIfNeeded()
        XCTAssertEqual(pane.bounds.height, 80)
        session.presenter.press(try node("change-text").id)
        holder.contentChanged()
        stack.layoutIfNeeded()
        XCTAssertGreaterThan(pane.bounds.height, 80)
        let expected = pane.bounds.size
        let before = session.appliedBatches
        session.apply(session.runtime.blocks([(primary.id, .size(expected))]))
        holder.contentChanged()
        stack.layoutIfNeeded()
        XCTAssertEqual(pane.bounds.size, expected, "the allocation does not feed back into the content measure")
        XCTAssertEqual(session.appliedBatches, before + 1, "measurement emits no further batch")
    }

    func testPaneMarginsAreIncludedAndMarginChangesInvalidateItsSize() throws {
        let session = try booted(), primary = try node("primary")
        session.presenter.press(try node("change-margin").id)
        session.apply(session.runtime.blocks([(primary.id, .size(CGSize(width: 600, height: 300)))]))
        let holder = ArrangementPaneController(node: primary, room: { CGSize(width: 600, height: 800) }, changed: {})
        let pane = try XCTUnwrap(holder.view)
        XCTAssertEqual(fitted(pane, width: 240), CGSize(width: 240, height: 80))
        XCTAssertEqual(pane.sizeThatFits(CGSize(width: 240, height: 800)).height, 80)
        XCTAssertEqual(pane.systemLayoutSizeFitting(CGSize(width: 240, height: 40),
                       withHorizontalFittingPriority: .required, verticalFittingPriority: .required),
                       CGSize(width: 240, height: 40), "required axes keep the proposed allocation")
        XCTAssertEqual(pane.intrinsicContentSize.height, 80)
        let stack = UIStackView(arrangedSubviews: [pane, UIView()])
        stack.axis = .vertical
        stack.frame = CGRect(x: 0, y: 0, width: 600, height: 800)
        window?.rootViewController?.view.addSubview(stack)
        stack.layoutIfNeeded()
        XCTAssertEqual(pane.bounds.height, 80)
        session.apply(session.runtime.blocks([(primary.id, .size(pane.bounds.size))]))
        XCTAssertEqual(primary.frame.minY, 10)
        XCTAssertEqual(primary.frame.maxY, 70, "the allocation holds the border box and both margins")
        session.presenter.press(try node("change-margin").id)
        holder.contentChanged()
        stack.layoutIfNeeded()
        XCTAssertEqual(pane.bounds.height, 100, "a margin-only change invalidates the intrinsic size")
        XCTAssertEqual(fitted(pane, width: 240), CGSize(width: 240, height: 100))
        let before = session.appliedBatches
        session.apply(session.runtime.blocks([(primary.id, .size(pane.bounds.size))]))
        holder.contentChanged()
        stack.layoutIfNeeded()
        XCTAssertEqual(primary.frame.minY, 20)
        XCTAssertEqual(primary.frame.maxY, 80)
        XCTAssertEqual(pane.bounds.height, 100)
        XCTAssertEqual(session.appliedBatches, before + 1, "allocation and measurement do not feed back")
    }

    /// A percentage height on a pane its arrangement sizes to its content is cyclic (LLP 1123 D7): the pane takes its
    /// content's height, not the room's; given an absolute allocation, the percentage has it as its basis, within the
    /// pane's maximum.
    func testAPercentageHeightIsCyclicUnderIntrinsicSizingAndHasTheAllocationOtherwise() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        // `height: 100%`, at most 280, landed before the arrangement takes the pane
        let session = try booted(), primary = try node("primary")
        session.presenter.press(try node("cap").id)
        waitForActivation(session)
        waitFor("the cap lands") { !session.ownerInFlight && !session.hasPublished() }
        let controller = UIArrangementViewController()
        controller.updateArrangement(split(.intrinsic))
        XCTAssertTrue(session.presenter.arrangements.set(try node("arrangement").id, controller: controller))
        let pane = try XCTUnwrap(controller.viewController(for: .primary)?.view)
        func layout() { window?.layoutIfNeeded(); controller.view.layoutIfNeeded() }
        // UIKit settles the pane at its content's height after it attaches, not the room's, though a region gives it its maximum
        waitFor("the pane takes its content's 60 points", cap: 5, facts: { "pane \(pane.bounds.height), primary \(primary.frame.height)" }) {
            layout(); return abs(pane.bounds.height - 60) < 1 && abs(primary.frame.height - 60) < 1
        }
        XCTAssertEqual(session.runtime.measureBlock(primary.id, in: .region(CGSize(width: 600, height: 800)))?.used.height, 280, "the cap is in")
        for (allocation, height) in [(CGFloat(200), CGFloat(200)), (400, 280)] {
            controller.updateArrangement(split(.absolute(allocation)))
            waitFor("100% of \(allocation), at most 280", cap: 5, facts: { "pane \(pane.bounds.height), primary \(primary.frame.height)" }) {
                layout(); return abs(pane.bounds.height - allocation) < 1 && abs(primary.frame.height - height) < 1
            }
        }
    }

    /// Side by side, in a window wide enough for UIKit to put them so, the axis the split sizes is the width: a
    /// `width: 100%` pane's intrinsic and fitted widths are its content's, while its `height: 50%` keeps the room's height,
    /// or a fitting target's, as its basis; and an overlay that stacks its panes, which sizes no axis, gives the width its basis back.
    /// Each answer is the pane's content root's size plus the band of the frame UIKit gives it, the content root the
    /// basis of its percentages (LLP 1123 D3, D7).
    func testOnlyTheAxisTheSplitSizesTakesThePanesPercentagesAsCyclic() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let (session, controller, pane) = try fixture(CGSize(width: 1000, height: 600))
        let primary = try node("primary")
        controller.updateArrangement(across(.intrinsic))
        let primaryHolder = try XCTUnwrap(controller.viewController(for: .primary))
        let axis = { controller.placement(for: primaryHolder).flatMap { controller.state(for: $0)?.splitAxis } }
        waitFor("UIKit reports the split side by side", cap: 5, facts: { "splitAxis \(String(describing: axis()))" }) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded(); return axis() == .horizontal
        }
        session.presenter.press(try node("across").id)
        // Half of what a height leaves inside the pane's band, with the band
        let band = { primaryHolder.view.safeAreaInsets.top + primaryHolder.view.safeAreaInsets.bottom }
        let half = { (height: CGFloat) in (height - band()) / 2 + band() }
        let used = { session.runtime.measureBlock(primary.id, in: .region(CGSize(width: 600, height: 800)))?.used }
        waitFor("the percentages land", cap: 5, facts: { "used \(String(describing: used())), band \(primaryHolder.view.safeAreaInsets)" }) {
            used() == CGSize(width: 600, height: half(800))
        }
        controller.view.layoutIfNeeded()
        let intrinsic = pane.intrinsicContentSize
        let room = controller.view.bounds.size
        XCTAssertLessThan(intrinsic.width, room.width / 2, "the content's width, not the room's")
        XCTAssertEqual(intrinsic.height, half(room.height), accuracy: 1, "half the room's height")
        let fitted = pane.systemLayoutSizeFitting(CGSize(width: 600, height: 300), withHorizontalFittingPriority: .fittingSizeLevel,
                                                  verticalFittingPriority: .fittingSizeLevel)
        XCTAssertEqual(fitted, CGSize(width: intrinsic.width, height: half(300)), "the width the content's, the height half the target's")
        // UIKit settles the pane's allocation at the content's width
        waitFor("the side-by-side pane settles at its content's width", cap: 5, facts: { "pane \(pane.bounds.width)" }) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded(); return abs(pane.bounds.width - intrinsic.width) < 1
        }
        controller.updateArrangement(.overlay)
        controller.view.layoutIfNeeded()
        pane.invalidateIntrinsicContentSize()
        XCTAssertEqual(pane.intrinsicContentSize.width, room.width, accuracy: 1, "an overlay that stacks the panes sizes no axis: the room's")
    }

    /// As a Duo folds, UIKit lays the panes out again inside an animation: a pane's content takes its new box in that layout,
    /// so that the animation moves it with the pane.
    func testAPanesContentMovesInTheAnimationUIKitLaysThePaneOutIn() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a frame that shows the pane needs a scene") }
        let (session, controller, pane) = try fixture(CGSize(width: 1000, height: 600))
        let primary = try node("primary")
        guard showAcross(controller, in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        controller.updateArrangement(across(.absolute(300)))
        waitFor("a frame shows the pane's content 300 points wide", cap: 5, facts: { "pane \(pane.bounds), content \(primary.frame)" }) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded()
            return abs(primary.bounds.width - 300) < 1 && session.presenter.showed(primary)
        }
        UIView.animate(withDuration: 0.5) {
            controller.updateArrangement(self.across(.absolute(400)))
            controller.view.layoutIfNeeded()
        }
        XCTAssertEqual(pane.bounds.width, 400, accuracy: 1)
        XCTAssertEqual(primary.bounds.width, pane.bounds.width, accuracy: 1, "laid out with the pane")
        XCTAssertNotNil(primary.layer.animation(forKey: "bounds.size") ?? primary.layer.animation(forKey: "bounds"), "and moved with it")
    }

    /// UIKit's animated update says no duration (`Presenter.inPaneLayout`): a view no frame has shown takes its place in it
    /// all the same.
    func testWhatNoFrameShowedTakesItsPlaceAsAnArrangementMovesItsPanes() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a frame that shows the pane needs a scene") }
        let (session, controller, pane) = try fixture(CGSize(width: 1000, height: 600))
        let primary = try node("primary"), message = try node("message")
        guard showAcross(controller, in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        controller.updateArrangement(across(.absolute(300)))
        waitFor("a frame shows the pane's content 300 points wide", cap: 5, facts: { "pane \(pane.bounds), content \(primary.frame)" }) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded()
            return abs(primary.bounds.width - 300) < 1 && session.presenter.showed(message)
        }
        message.isHidden = true
        waitFor("a frame hides the text") { message.layer.presentation()?.isHidden == true }
        message.isHidden = false
        controller.updateArrangement(across(.absolute(400)), animated: true)
        XCTAssertEqual(primary.bounds.width, 400, accuracy: 1, "laid out with the pane")
        waitFor("a frame draws the pane's content on its way") { (primary.layer.presentation()?.bounds.width).map { $0 > 301 && $0 < 399 } ?? false }
        XCTAssertEqual(message.layer.presentation()?.bounds.width ?? 0, message.bounds.width, accuracy: 1, "the text shown again is where it is laid out")
    }

    /// A hatch that hears its words change and animates its arrangement: the panes' content has its new box before UIKit's
    /// animation ends its block.
    func testAPanesContentMovesInTheAnimationAHatchStarts() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let (session, controller, pane) = try fixture(CGSize(width: 1000, height: 600))
        let primary = try node("primary")
        controller.updateArrangement(across(.absolute(300)))
        waitFor("the pane's content is 300 points wide", cap: 5, facts: { "pane \(pane.bounds), content \(primary.frame)" }) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded(); return abs(primary.bounds.width - 300) < 1
        }
        waitForActivation(session)
        waitFor("the session's own work lands") { !session.ownerInFlight && !session.hasPublished() }
        let natives = try XCTUnwrap(session.nativeViews)
        natives.install(module: UnsafeMutableRawPointer(bitPattern: 1)!)
        natives.hatchesConnected = true
        var widths: [CGFloat] = []
        let wide = across(.absolute(400))
        natives.elementCall = { _, event, _, _, _, _ in
            if event == RouteHatchEvent.changed.rawValue { ArrangementSizingIOSTests.changed?() }
            return 0
        }
        Self.changed = {
            controller.updateArrangement(wide, animated: true)
            widths.append(primary.bounds.width)
        }
        session.apply(wireBatch([["op": "create", "id": 9_000, "kind": "view", "props": ["hatch": "arranged", "dataset": #"{"layout":"narrow"}"#]]]))
        session.apply(wireBatch([["op": "props", "id": 9_000, "set": ["dataset": #"{"layout":"wide"}"#]]]))
        XCTAssertEqual(widths.count, 1, "the hatch hears the change as the batch is applied")
        XCTAssertEqual(widths.first ?? 0, 400, accuracy: 1, "laid out inside the animation")
    }

    /// An author's `arrangement` (LLP 1188 D3): UIKit's panes, one controller across its words, and CSS's boxes again
    /// at `none`. A controller a hatch gave the box keeps it, and the author's comes back as the hatch lets go.
    func testAnAuthorsArrangementKeepsOneControllerAcrossItsWordsAndYieldsToAHatchs() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let session = try booted(CGSize(width: 1000, height: 600)), arrangements = session.presenter.arrangements
        let box = try node("arrangement"), panes = [try node("primary"), try node("secondary")]
        func say(_ word: String) { session.apply(wireBatch([["op": "props", "id": box.id, "set": ["arrangement": word]]])) }
        say("split")
        let made = try XCTUnwrap(arrangements.entries[box.id])
        XCTAssertEqual(made.panes, panes, "the first child is the primary")
        XCTAssertTrue(panes.allSatisfy { $0.isDescendant(of: made.controller.view) })
        func secondary(_ says: String, of entry: ArrangementHost.Entry, _ holds: @escaping (CGFloat) -> Bool) {
            waitFor(says, cap: 5) { self.window?.layoutIfNeeded(); return holds(entry.isHidden(entry.holders[1]) ? 0 : entry.holders[1].view.bounds.width) }
        }
        secondary("beside the primary", of: made) { $0 > 0 && $0 < 900 }
        say("split vertical")
        secondary("not beside it", of: made) { $0 == 0 || $0 > 900 }
        say("split horizontal")
        secondary("beside it again", of: made) { $0 > 0 && $0 < 900 }
        say("overlay")
        secondary("under it, as wide as the box", of: made) { $0 > 900 }
        XCTAssertTrue(arrangements.entries[box.id]?.controller === made.controller, "one controller's")
        for word in ["none", "sideways"] {
            say(word)
            XCTAssertNil(arrangements.entries[box.id], "\(word) is CSS's layout")
            XCTAssertEqual(box.container.subviews.compactMap { $0 as? NodeView }, panes, "in their order")
            say("split")
            XCTAssertNotNil(arrangements.entries[box.id])
        }
        let own = UIArrangementViewController()
        XCTAssertTrue(arrangements.set(box.id, controller: own), "over the author's")
        XCTAssertTrue(arrangements.entries[box.id]?.controller === own, "the hatch's")
        say("overlay")
        XCTAssertTrue(arrangements.entries[box.id]?.controller === own, "still")
        XCTAssertTrue(arrangements.set(box.id, controller: nil))
        let back = try XCTUnwrap(arrangements.entries[box.id])
        XCTAssertFalse(back.controller === own, "the author's again")
        secondary("an overlay, as said while the hatch had it", of: back) { $0 > 900 }
    }

    /// Where UIKit's arrangement cannot stand, an author's is CSS's layout and the journal says why, once (LLP 1188 D3).
    func testAnAuthorsArrangementInAScrollerOrWithoutTwoChildrenIsCSSs() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let session = try booted(CGSize(width: 1000, height: 600)), arrangements = session.presenter.arrangements
        let box = try node("arrangement")
        func journal() throws -> Int {
            let reply = session.agent(#"{"op":"logs"}"#)
            return reply.components(separatedBy: "`arrangement` on").count - 1
        }
        session.apply(wireBatch([
            ["op": "create", "id": 9_000, "kind": "view", "props": ["arrangement": "split"]], ["op": "create", "id": 9_001, "kind": "view"],
            ["op": "create", "id": 9_002, "kind": "view"], ["op": "create", "id": 9_010, "kind": "scroll", "style": ["overflow_y": "auto"]],
            ["op": "create", "id": 9_011, "kind": "view", "props": ["arrangement": "split"]], ["op": "create", "id": 9_012, "kind": "view"], ["op": "create", "id": 9_013, "kind": "view"],
            ["op": "children", "id": 9_000, "ids": [9_001]], ["op": "children", "id": 9_011, "ids": [9_012, 9_013]], ["op": "children", "id": 9_010, "ids": [9_011]],
            ["op": "children", "id": box.id, "ids": [try node("primary").id, try node("secondary").id, 9_000, 9_010]],
            ["op": "frame", "id": 9_010, "x": 0, "y": 0, "w": 400, "h": 100], ["op": "content", "id": 9_010, "w": 400, "h": 500], ["op": "frame", "id": 9_011, "x": 0, "y": 0, "w": 400, "h": 500],
        ]))
        XCTAssertTrue(arrangements.entries.isEmpty)
        XCTAssertEqual(try journal(), 2)
        session.apply(wireBatch([["op": "children", "id": 9_000, "ids": [9_001, 9_002]]]))
        XCTAssertNotNil(arrangements.entries[9_000], "two children now")
        XCTAssertEqual(try journal(), 2, "and each reason is said once")
        // Into the scroller and out of it, and from inside one arrangement to the outer one's place, in one batch
        func place(_ ids: [UInt32: [UInt32]]) { session.apply(wireBatch(ids.map { ["op": "children", "id": $0.key, "ids": $0.value] })) }
        let outside = [try node("primary").id, try node("secondary").id]
        place([box.id: outside + [9_010], 9_010: [9_011, 9_000]])
        XCTAssertNil(arrangements.entries[9_000], "in a scroll view")
        XCTAssertEqual(try journal(), 3)
        place([box.id: outside + [9_000, 9_010], 9_010: [9_011]])
        XCTAssertNotNil(arrangements.entries[9_000], "out of it")
        place([9_001: [9_011], 9_010: []])
        XCTAssertNil(arrangements.entries[9_011], "in another arrangement")
        session.apply(wireBatch([["op": "props", "id": 9_000, "set": ["arrangement": "none"]]]))
        XCTAssertNotNil(arrangements.entries[9_011], "the outer one is CSS's")
    }

    func testIntrinsicAllocationFollowsContentAndOtherDimensionsStillWork() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let (session, controller, pane) = try fixture()
        func layout() { window?.layoutIfNeeded(); controller.view.layoutIfNeeded() }
        waitFor("the intrinsic pane takes its content height", cap: 5) { layout(); return abs(pane.bounds.height - 60) < 1 }
        session.presenter.press(try node("add-row").id)
        waitFor("new content resizes the intrinsic pane", cap: 5) { layout(); return abs(pane.bounds.height - 80) < 1 }
        session.presenter.press(try node("change-text").id)
        var expected = fitted(pane, width: pane.bounds.width).height
        XCTAssertGreaterThan(expected, 80)
        waitFor("changed text resizes the intrinsic pane", cap: 5) { layout(); return abs(pane.bounds.height - expected) < 1 }
        session.presenter.press(try node("change-margin").id)
        expected = fitted(pane, width: pane.bounds.width).height
        waitFor("changed margins resize the intrinsic pane", cap: 5) { layout(); return abs(pane.bounds.height - expected) < 1 }
        // A fraction is of the arrangement view's height. Each allocation is far from the last, so the dimension, not the
        // content, is what moves the pane.
        let arranged = controller.view.bounds.height
        for (dimension, height) in [(UISplitArrangement.Dimension.absolute(expected + 100), expected + 100), (.fractional(0.5), arranged / 2)] {
            XCTAssertGreaterThan(abs(pane.bounds.height - height), 20, "the dimension changes the allocation")
            controller.updateArrangement(split(dimension))
            waitFor("the native dimension sets the allocation", cap: 5, facts: { "pane \(pane.bounds.height), arranged in \(controller.view.bounds.height)" }) {
                layout(); return abs(pane.bounds.height - height) < 1
            }
        }
        controller.updateArrangement(split(.automatic))
        layout()
        XCTAssertGreaterThan(pane.bounds.height, 0)
        controller.updateArrangement(split(.intrinsic))
        waitFor("intrinsic sizing resumes", cap: 5) { layout(); return abs(pane.bounds.height - expected) < 1 }
        // Count from a quiet session: the data's activation and the runtime's answers to the resumed allocation land first
        waitForActivation(session)
        waitFor("the session's own work lands") { !session.ownerInFlight && !session.hasPublished() }
        let batches = session.appliedBatches
        for _ in 0..<5 { layout(); waitForMainQueue() }
        XCTAssertEqual(session.appliedBatches, batches, "allocation and measurement settle without feedback")
    }

    /// A covered node's `boxFill` sublayer (`hasCoverPastOwn == true`, as on an `ArrangementPane` scroller
    /// reaching under the Duo's 84pt side rail) must animate with its parent inside an animated arrangement
    /// instead of snapping under `CATransaction.setDisableActions(true)`.
    func testCoveredBoxFillAnimatesWithItsParentInsideAnAnimatedArrangement() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        guard let scene = hostedWindowScene() else { throw missing("scene", "a frame that shows the pane needs a scene") }
        let (session, controller, pane) = try fixture(CGSize(width: 1000, height: 600))
        let primary = try node("primary")
        guard showAcross(controller, in: scene) else { throw missing("hinge", "the scene must show both panes side by side") }
        controller.updateArrangement(across(.absolute(300)))
        waitFor("the pane settles at 300 points", cap: 5) {
            self.window?.layoutIfNeeded(); controller.view.layoutIfNeeded()
            return abs(primary.bounds.width - 300) < 1 && session.presenter.showed(primary)
        }
        // Give `primary` a translucent background and reach its child `message` past the right edge so
        // `primary.requiredCover()` keeps `hasCoverPastOwn == true` (`boxFill`) across the resize.
        let message = try node("message")
        session.apply(wireBatch([
            ["op": "style", "id": primary.id, "style": ["background_color": [255, 149, 0, 31]]],
            ["op": "reach", "id": message.id, "reach": [0.0, 40.0, 0.0, 0.0]],
        ]))
        let fill = try XCTUnwrap(primary.boxFill, "covered node with background paints via boxFill")
        XCTAssertTrue(fill is BoxPartLayer, "boxFill uses BoxPartLayer so geometry follows UIKit animations")
        let initialWidth = fill.frame.width
        XCTAssertEqual(initialWidth, primary.ownBox.width, accuracy: 1)

        UIView.animate(withDuration: 0.3) {
            controller.updateArrangement(self.across(.absolute(400)))
            controller.view.layoutIfNeeded()
        }
        XCTAssertEqual(pane.bounds.width, 400, accuracy: 1)
        XCTAssertTrue(primary.boxFill === fill, "boxFill stays mounted across covered resize")
        XCTAssertEqual(fill.frame.width, primary.ownBox.width, accuracy: 1, "boxFill resized with ownBox")
        XCTAssertGreaterThan(fill.frame.width, initialWidth + 50)
        XCTAssertNotNil(fill.animation(forKey: "bounds.size") ?? fill.animation(forKey: "bounds") ?? fill.animation(forKey: "position"),
                        "covered boxFill animates with its parent instead of snapping")
    }

    /// An unchanged `arrangements.sync()` must neither bump `scrollLayoutEpoch` nor trigger a redundant
    /// `owners.publish()`, and off-window arrangement entries are skipped during `refreshContentSizes()`.
    func testUnchangedArrangementSyncDoesNotBumpScrollEpochOrPublishOwners() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        let (session, controller, _) = try fixture(CGSize(width: 1000, height: 600))
        let arrangements = session.presenter.arrangements
        window?.layoutIfNeeded(); controller.view.layoutIfNeeded()
        waitForActivation(session)
        waitFor("arrangement settles") { !session.ownerInFlight && !session.hasPublished() }

        let epochBefore = NodeView.scrollLayoutEpoch
        let batchesBefore = session.appliedBatches
        arrangements.sync()
        XCTAssertEqual(NodeView.scrollLayoutEpoch, epochBefore,
                       "unchanged arrangement sync must not bump scrollLayoutEpoch")
        XCTAssertEqual(session.appliedBatches, batchesBefore,
                       "unchanged arrangement sync must not trigger redundant owner publish batches")
    }
}
#endif
