#if os(iOS)
import ObjectiveC
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactNavigation

/// What `setRightBarButtonItems(_:animated:)` was asked, in order: UIKit
/// shows no animation of the bar's items in its layers to test for.
private var trailingSets: [Bool] = []

extension UINavigationItem {
    /// Swapped with `setRightBarButtonItems(_:animated:)`, so this name calls UIKit's.
    @objc fileprivate func recordedRightBarButtonItems(_ items: [UIBarButtonItem]?, animated: Bool) {
        trailingSets.append(animated)
        recordedRightBarButtonItems(items, animated: animated)
    }
}

extension NavigationBarIOSTests {
    /// A text size the window takes while a route shows reaches the item that writes only a weight, in the
    /// bar showing and on a route another covers, in the batch the change sends.
    func testAWeightOnlyItemFollowsATextSizeTakenWhileItShows() throws {
        let session = try fixture("item-text-size", module: false, plan: "BAR_ITEM_WEIGHT")
        let presenter = session.presenter
        let nav = try XCTUnwrap(presenter.navigationHost.primaryNavigation)
        let open = try node(session, "open")
        let window = try XCTUnwrap(self.window)
        func labels(_ view: UIView) -> [UILabel] {
            guard !view.isHidden, view.alpha > 0 else { return [] }
            return (view as? UILabel).map { [$0] } ?? view.subviews.flatMap(labels)
        }
        window.traitOverrides.legibilityWeight = .regular
        for category: UIContentSizeCategory in [.large, .accessibilityExtraExtraExtraLarge, .extraLarge] {
            window.traitOverrides.preferredContentSizeCategory = category
            window.updateTraitsIfNeeded()
            nav.view.layoutIfNeeded()
            let drawn = try XCTUnwrap(labels(nav.navigationBar).first { $0.text == "Open" }?.font, category.rawValue)
            XCTAssertEqual(drawn.pointSize, HeaderShape.Item.titleFont(window.traitCollection).pointSize, category.rawValue)
            XCTAssertEqual(TextEngine.controlWeight(drawn), 300, category.rawValue)
        }
        presenter.press(open.id)
        until("the pushed route covers the first") { nav.topViewController?.navigationItem.title == "Notes" && nav.transitionCoordinator == nil }
        XCTAssertNil(open.window, "the covered route's button is in no window")
        window.traitOverrides.preferredContentSizeCategory = .accessibilityExtraExtraExtraLarge
        window.updateTraitsIfNeeded()
        let covered = try XCTUnwrap(nav.viewControllers.first?.navigationItem.rightBarButtonItems?.first { $0.title == "Open" })
        XCTAssertEqual((covered.titleTextAttributes(for: .normal)?[.font] as? UIFont)?.pointSize,
                       HeaderShape.Item.titleFont(window.traitCollection).pointSize, "the covered route's item")
    }

    func assertBarLayout(_ agent: Agent, _ node: NodeView, _ view: UIView, region: CGRect? = nil,
                         file: StaticString = #filePath, line: UInt = #line) throws {
        let reply = agent.layout(["id": Int(node.id)])
        let target = try XCTUnwrap(reply["node"] as? [String: Any], file: file, line: line)
        let space = try XCTUnwrap(target["space"] as? [String: Any], file: file, line: line)
        let expected = agent.box(view, region: region)
        XCTAssertFalse(expected.isEmpty, file: file, line: line)
        let viewport = ["x": Agent.r2(expected.minX), "y": Agent.r2(expected.minY), "w": Agent.r2(expected.width), "h": Agent.r2(expected.height)]
        XCTAssertEqual(space["viewport"] as? [String: Double], viewport, file: file, line: line)
        let row = try XCTUnwrap((reply["nodes"] as? [[String: Any]])?.first { $0["id"] as? Int == Int(node.id) }, file: file, line: line)
        for (key, value) in viewport { XCTAssertEqual(row[key] as? Double, value, key, file: file, line: line) }
        XCTAssertEqual((target["visible"] as? [String: Any])?["hidden"] as? Bool, false, file: file, line: line)
        XCTAssertNil(target["radii"], file: file, line: line)
    }

    func assertInlineTitleCopies(_ agent: Agent, _ heading: NodeView, in bar: UINavigationBar, at frame: CGRect) throws {
        let copy = UIControl(frame: frame.offsetBy(dx: 1 / bar.traitCollection.displayScale, dy: 0))
        let label = UILabel(frame: copy.bounds)
        label.text = bar.topItem?.title
        copy.addSubview(label)
        bar.addSubview(copy)
        defer { copy.removeFromSuperview() }
        func target() throws -> [String: Any] {
            try XCTUnwrap(agent.layout(["id": Int(heading.id)])["node"] as? [String: Any])
        }
        XCTAssertEqual((try target()["visible"] as? [String: Any])?["hidden"] as? Bool, false, "glass copies at one frame")
        copy.frame.origin.y += 5
        XCTAssertEqual((try target()["visible"] as? [String: Any])?["hidden"] as? Bool, true, "two distinct title frames")
    }

    func testLayoutDoesNotGiveAnUnidentifiedTabAnotherTabsControl() throws {
        let agent = Agent(session: try fixture("tab-identity", module: false))
        let bar = UITabBar(frame: CGRect(x: 0, y: 0, width: 300, height: 50))
        let first = UITabBarItem(title: "Shared", image: nil, tag: 1)
        let second = UITabBarItem(title: "Shared", image: nil, tag: 2)
        first.accessibilityIdentifier = "first"
        second.accessibilityIdentifier = "second"
        bar.items = [first, second]
        let other = UIButton(frame: CGRect(x: 160, y: 2, width: 100, height: 44))
        other.accessibilityIdentifier = "second"
        other.accessibilityLabel = "Shared"
        other.setTitle("Shared", for: .normal)
        bar.addSubview(other)
        XCTAssertFalse(agent.drawnTabControl(first, in: bar) === other)
        first.title = "First"
        other.setTitle("First", for: .normal)
        XCTAssertFalse(agent.drawnTabControl(first, in: bar) === other)
    }

    func testLayoutFollowsTheShowingBarAndItsItems() throws {
        let session = try fixture("bar-layout", module: false)
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation), bar = nav.navigationBar
        let agent = Agent(session: session), header = try node(session, "header-home"), button = try node(session, "compose-home")
        let item = try XCTUnwrap(nav.topViewController?.navigationItem.rightBarButtonItems?.first)
        try assertBarLayout(agent, header, bar)
        try assertBarLayout(agent, button, bar, region: XCTUnwrap(item.frame(in: bar)))
        let tabs = try XCTUnwrap(session.presenter.navigationHost.tabController)
        let shown = try XCTUnwrap(tabs.shownTabBar)
        try assertBarLayout(agent, node(session, "tabs"), shown)
        if shown === tabs.tabBar, !shown.traitCollection.placesVerticalBar {
            let first = try XCTUnwrap(InspectHost.buttonBoxes(in: shown).first)
            let hit = try XCTUnwrap(shown.hitTest(CGPoint(x: first.midX, y: first.midY), with: nil))
            let control = try XCTUnwrap(sequence(first: hit, next: \.superview).first { $0 is UIControl })
            try assertBarLayout(agent, node(session, "tab-home"), control)
        }
        nav.setNavigationBarHidden(true, animated: false)
        for target in [header, button] {
            let detail = try XCTUnwrap(agent.layout(["id": Int(target.id)])["node"] as? [String: Any])
            let space = try XCTUnwrap(detail["space"] as? [String: Any])
            XCTAssertEqual((space["viewport"] as? [String: Double])?["w"], 0)
            XCTAssertEqual((detail["visible"] as? [String: Any])?["hidden"] as? Bool, true)
        }
    }

    /// A pressable header button's face is drawn, and reported, at the points its author gave it: a profile button
    /// of a circular 42 pt avatar in a 44 pt glass capsule with a 1 pt inset (LLP 1115: the author's geometry wins).
    /// Neither is UIKit's 36 pt bar image.
    func testAnAuthoredHeaderFaceIsDrawnAndReportedAtItsAuthoredSize() throws {
        let session = try fixture("bar-authored-face", module: false, plan: "BAR_AUTHORED_FACE")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        nav.view.layoutIfNeeded()
        let agent = Agent(session: session)
        let profile = try node(session, "profile"), avatar = try node(session, "avatar")
        let item = try XCTUnwrap(nav.topViewController?.navigationItem.rightBarButtonItems?.first)
        let controller = try XCTUnwrap(nav.topViewController as? RouteController)
        let made = try XCTUnwrap(controller.barItemsMade[profile.id])
        XCTAssertEqual(made.item.badge?.size, CGSize(width: 42, height: 42), "the bar draws the face at its authored 42 pt")
        XCTAssertEqual(item.image?.size, CGSize(width: 44, height: 44), "the item's control is the authored 44 pt box the face sits in")
        let rows = try XCTUnwrap(agent.layout()["nodes"] as? [[String: Any]])
        func box(_ node: NodeView) throws -> CGSize {
            let row = try XCTUnwrap(rows.first { $0["id"] as? Int == Int(node.id) }, "no layout row for \(node.id)")
            return CGSize(width: try XCTUnwrap(row["w"] as? Double), height: try XCTUnwrap(row["h"] as? Double))
        }
        XCTAssertEqual(try box(profile), CGSize(width: 44, height: 44), "the button reports its authored 44 pt capsule")
        XCTAssertEqual(try box(avatar), CGSize(width: 42, height: 42), "the face reports its authored 42 pt")
    }

    /// A bar button's direct child face keeps its authored 24 pt size across the wire: the bar draws
    /// it in the button's 44 pt box, not filling the 42 pt content box (LLP 1115).
    func testAnAuthoredChildFaceSizeSurvivesTheWire() throws {
        let session = try fixture("bar-authored-face", module: false, plan: "BAR_AUTHORED_FACE")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        nav.view.layoutIfNeeded()
        let filter = try node(session, "filter")
        let controller = try XCTUnwrap(nav.topViewController as? RouteController)
        let made = try XCTUnwrap(controller.barItemsMade[filter.id], "the leading item is drawn")
        XCTAssertEqual(made.item.badge?.size, CGSize(width: 24, height: 24),
                       "the child's authored size crossed the wire")
        XCTAssertEqual(made.item.faceBox?.size, CGSize(width: 44, height: 44))
        XCTAssertEqual(made.item.image(dimmed: false)?.size, CGSize(width: 44, height: 44),
                       "the bar draws the authored control, not the face alone")
    }

    /// A face box whose width is zero draws no face, though the face's own authored box is 24 pt:
    /// the control's authored geometry stands (LLP 1115).
    func testAZeroAxisFaceBoxDrawsNoFace() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                "width": 0, "height": 44, "box_sizing": "border-box", "written": ["width", "height"],
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "background_color": [239, 68, 68, 255], "width": 24, "height": 24,
                "written": ["width", "height"],
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let item = HeaderShape.Item(try XCTUnwrap(p.views[1]))
        XCTAssertEqual(item.faceBox?.size, CGSize(width: 0, height: 44))
        XCTAssertEqual(item.badge?.size, CGSize(width: 24, height: 24), "the face's own size")
        XCTAssertEqual(try XCTUnwrap(item.image(dimmed: false)).size, .zero, "no extent, no face")
    }

    /// Insets move a face that already fills the authored box: a 44 pt face in a 44 pt box whose
    /// 8 pt left padding leaves 36 pt of content sits 4 pt right of where the face alone would
    /// (LLP 1115).
    func testInsetsMoveAFaceThatFillsTheAuthoredBox() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                "width": 44, "height": 44, "box_sizing": "border-box", "written": ["width", "height"],
                "padding_left": 8,
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "background_color": [239, 68, 68, 255], "width": 44, "height": 44,
                "written": ["width", "height"],
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let item = HeaderShape.Item(try XCTUnwrap(p.views[1]))
        XCTAssertEqual(item.faceBox?.insets, UIEdgeInsets(top: 0, left: 8, bottom: 0, right: 0))
        XCTAssertEqual(item.badge?.size, CGSize(width: 44, height: 44), "the face fills the box's size")
        let image = try XCTUnwrap(try XCTUnwrap(item.image(dimmed: false)?.cgImage))
        XCTAssertEqual(try XCTUnwrap(SharePictureCase.rgba(image, x: 2, y: image.height / 2)).3, 0,
                       "the inset leaves the face's left edge clear")
        XCTAssertEqual(try XCTUnwrap(SharePictureCase.rgba(image, x: image.width - 2, y: image.height / 2)).3, 255,
                       "the face still reaches the right edge")
    }

    /// UIKit gives a tab's button its identifier only once an accessibility client asks, so one it makes after that (a
    /// tab out of More, as the bar widens) has its name alone.
    func testATouchAimsAtATabsButtonThatHasNoIdentifier() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit names its tab bar's buttons only for an assistive client") }
        let session = try fixture("tab-aim", module: false)
        let controller = try XCTUnwrap(session.presenter.navigationHost.tabController)
        guard let bar = controller.shownTabBar as? UITabBar, let title = bar.items?.first?.title else { throw XCTSkip("no UITabBar shows the tabs") }
        let place = bar.convert(bar.bounds, to: nil)
        var buttons: [UIControl] = [], pending: [UIView] = [controller.view]
        while let view = pending.popLast() {
            let middle = view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
            if let button = view as? UIControl, button.accessibilityLabel == title, place.contains(middle) {
                button.accessibilityIdentifier = nil
                buttons.append(button)
            } else if !(view is NodeView) {
                pending += view.subviews
            }
        }
        XCTAssertFalse(buttons.isEmpty)
        let aim = Agent(session: session).tabItem(try node(session, "tab-home"))
        guard case .success(let aimed)? = aim else { return XCTFail(String(describing: aim)) }
        XCTAssertTrue(buttons.contains { $0 === aimed })
    }

    /// A press that changes the bar of a route that shows sets its items with
    /// UIKit's animation, as a hand-built bar's
    /// `setRightBarButtonItems(_:animated: true)` does, whether the bar held
    /// controls or only a readout.
    func testABarsItemsChangedOnARouteThatShowsAreSetWithUIKitsAnimation() throws {
        let session = try fixture("bar-items-animated", module: false, plan: "BAR_SHARE")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        nav.view.layoutIfNeeded()
        let uikit = try XCTUnwrap(class_getInstanceMethod(UINavigationItem.self, #selector(UINavigationItem.setRightBarButtonItems(_:animated:))))
        let recorded = try XCTUnwrap(class_getInstanceMethod(UINavigationItem.self, #selector(UINavigationItem.recordedRightBarButtonItems(_:animated:))))
        method_exchangeImplementations(uikit, recorded)
        defer { method_exchangeImplementations(uikit, recorded) }
        trailingSets = []
        let items = { nav.topViewController?.navigationItem.rightBarButtonItems ?? [] }
        let more = try XCTUnwrap(items().first { $0.accessibilityIdentifier == "more-home" })
        // UIKit's send; a test process with no connected scene (a parallel worker's bare xctest) refuses it (false), so
        // there the item's own target and action, which UIKit's send calls
        if !UIApplication.shared.sendAction(try XCTUnwrap(more.action), to: more.target, from: more, for: nil) {
            _ = (more.target as AnyObject?)?.perform(more.action)
        }
        until("the press adds its control") { items().contains { $0.accessibilityIdentifier == "star-home" } }
        XCTAssertEqual(trailingSets, [true], "the items are set once, animated")
        // A bar left only a readout, then given its controls back: each change animates
        let toggle = try node(session, "bare-toggle").id
        trailingSets = []
        session.presenter.onPress?(toggle)
        until("the controls go, the readout comes") {
            !items().contains { $0.accessibilityIdentifier == "share-home" } && items().contains { $0.accessibilityIdentifier == "status-home" }
        }
        session.presenter.onPress?(toggle)
        until("the controls come back") { items().contains { $0.accessibilityIdentifier == "share-home" } }
        // The controls go, the readout comes in once it is laid out (LLP 1141.004 D3), the controls come back
        XCTAssertEqual(trailingSets, [true, true, true], "the readout-only bar's changes animate too")
    }

    /// The bar leaves a touch on none of its own controls to an authored
    /// title that lies under it, and keeps every other touch.
    func testTheBarLeavesATouchOnAnAuthoredTitleUnderItToTheTitle() throws {
        let session = try fixture("authored-title-touch", module: false)
        let p = session.presenter
        p.press(try node(session, "chat").id)
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        until("chat is pushed") { nav.viewControllers.count == 2 && nav.transitionCoordinator == nil }
        let bar = try XCTUnwrap(nav.navigationBar as? RouteNavigationBar)
        let tap = try node(session, "title-group")
        p.apply(wireBatch([["op": "style", "id": Int(tap.id), "style": ["appearance": "none", "written": ["appearance"]]]]))
        nav.view.layoutIfNeeded()
        // Where a route drawn under its bar would place it: across the bar's middle, which shows no title now.
        let middle = CGPoint(x: bar.bounds.midX, y: bar.bounds.midY)
        tap.frame = try XCTUnwrap(tap.superview).convert(CGRect(x: middle.x - 40, y: middle.y - 10, width: 80, height: 20), from: bar)
        XCTAssertTrue(bar.authoredControl(at: middle) === tap)
        XCTAssertNil(bar.hitTest(middle, with: nil), "the touch goes on to the title")
        let beside = CGPoint(x: middle.x + 80, y: middle.y)
        XCTAssertNil(bar.authoredControl(at: beside))
        XCTAssertNotNil(bar.hitTest(beside, with: nil), "the bar keeps its empty areas")
        tap.isHidden = true
        XCTAssertNil(bar.authoredControl(at: middle), "a hidden control takes no touch")
        tap.isHidden = false
        p.apply(wireBatch([["op": "style", "id": Int(tap.id), "style": ["appearance": "auto", "written": ["appearance"]]]]))
        XCTAssertNil(bar.authoredControl(at: middle), "a projected title is the bar's own")
    }

    /// A header control the navigation bar draws as its item is hidden in
    /// the page, and its `aria-keyshortcuts` chord is still a key command
    /// that presses it, as the same button's in the page is (#501).
    func testABarItemsShortcutIsAKeyCommandThatPressesIt() throws {
        let session = try fixture("bar-item-shortcut", module: false, plan: "BAR_SHARE")
        let nav = try XCTUnwrap(session.presenter.navigationHost.primaryNavigation)
        nav.view.layoutIfNeeded()
        let more = try node(session, "more-home")
        session.presenter.apply(wireBatch([["op": "props", "id": Int(more.id), "set": ["accessibilityKeyShortcuts": "Meta+Z"]]]))
        XCTAssertFalse(more.accessibilityVisible, "the bar's item stands for the control")
        XCTAssertNotNil(session.presenter.navigationHost.tipItem(more), "the bar that shows draws it")
        let p = session.presenter, toggle = try node(session, "bare-toggle")
        p.apply(wireBatch([
            ["op": "props", "id": Int(more.id), "set": ["id": "more", "accessibilityActions": "toggle"]],
            ["op": "props", "id": Int(toggle.id), "set": ["id": "toggle", "accessibilityLabel": "Toggle bar", "accessibilityActions": "more"]]
        ]))
        let item = try XCTUnwrap(p.navigationHost.tipItem(more)?.0)
        XCTAssertEqual(item.accessibilityCustomActions?.map(\.name), ["Toggle bar"])
        let fromPage = try XCTUnwrap(toggle.accessibilityCustomActions?.first)
        XCTAssertEqual(fromPage.name, "More")
        var presses: [UInt32] = []
        let saved = p.onPress
        p.onPress = { presses.append($0) }
        defer { p.onPress = saved }
        XCTAssertEqual(fromPage.actionHandler?(fromPage), true)
        let fromBar = try XCTUnwrap(item.accessibilityCustomActions?.first)
        XCTAssertEqual(fromBar.actionHandler?(fromBar), true)
        XCTAssertEqual(presses, [more.id, toggle.id])
        let commands = session.presenter.shortcutCommands(#selector(UIResponder.becomeFirstResponder))
        XCTAssertEqual(commands.map { [$0.input, $0.title] }, [["z", "More"]], "one command, named for the button")
        XCTAssertTrue(session.presenter.shortcut(key: "z", held: "Meta+", focus: nil) === more)
    }

    /// A release app without native modules runs with `NoElementHatches`: bar items
    /// and header segments must still run their `press` handlers (#1951).
    func testBarItemsAndSegmentsPressWithoutNativeElementHatches() throws {
        let session = try fixture("bar-press-no-hatches", module: false)
        let p = session.presenter
        p.elements = NoElementHatches()
        let top = try XCTUnwrap(p.navigationHost.primaryNavigation?.topViewController)
        let item = try XCTUnwrap(top.navigationItem.rightBarButtonItems?.first { $0.accessibilityLabel == "Compose" })
        try tap(item)
        until("bar item pressed without ElementHatches") { self.state(session, "composed") as? Double == 1 }

        // Inert bar buttons are ignored when pressed.
        let button = try node(session, "compose-home")
        p.apply(wireBatch([["op": "props", "id": Int(button.id), "set": ["inert": "true"]]]))
        try tap(item)
        waitForMainQueue()
        XCTAssertEqual(state(session, "composed") as? Double, 1, "inert bar item does not fire")
        p.apply(wireBatch([["op": "props", "id": Int(button.id), "clear": ["inert"]]]))

        // Header segmented control tabs also run without ElementHatches.
        let control = try XCTUnwrap(top.navigationItem.titleView as? UISegmentedControl)
        let segment = try XCTUnwrap(control.allTargets.first as? SegmentPress)
        control.selectedSegmentIndex = 1
        let action = try XCTUnwrap(control.actions(forTarget: segment, forControlEvent: .valueChanged)?.first)
        _ = segment.perform(NSSelectorFromString(action), with: control)
        until("header segment pressed without ElementHatches") { self.state(session, "segment") as? String == "missed" }

        // A queued bar press is dropped if the presenter resets before the next turn.
        var fired = 0
        let saved = p.onPress
        p.onPress = { _ in fired += 1 }
        defer { p.onPress = saved }
        try tap(item)
        XCTAssertEqual(p.deferredPresses.inFlight, 1)
        p.reset()
        XCTAssertEqual(p.deferredPresses.inFlight, 0)
        waitForMainQueue()
        XCTAssertEqual(fired, 0, "reset cancels queued bar presses")
    }

    /// A button whose one child fills it: the face the bar draws, in a 60×40 border box with the
    /// padding given, as an author writes a wide control.
    private func wideFaceButton(_ p: Presenter, padding: [String: Any]) -> NodeView {
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                "width": 60, "height": 40, "box_sizing": "border-box", "written": ["width", "height"],
            ].merging(padding) { $1 }],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "background_color": [239, 68, 68, 255], "width": ["pct": 100], "height": ["pct": 100],
                "written": ["width", "height"],
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        return p.views[1]!
    }

    /// The face box keeps both sides and every inset its author wrote: a 60×40 control with
    /// `padding-left: 8px` is not a 40 pt square, and its face is not centred in it (LLP 1115).
    func testAnAuthoredFaceBoxKeepsItsWidthHeightAndInsets() throws {
        let p = Presenter()
        let button = wideFaceButton(p, padding: [
            "padding_top": 3, "padding_right": 2, "padding_bottom": 1, "padding_left": 8,
         ])
        let item = HeaderShape.Item(button)
        let box = try XCTUnwrap(item.faceBox)
        XCTAssertEqual(box.size, CGSize(width: 60, height: 40), "both sides, not the shorter squared")
        XCTAssertEqual(box.insets, UIEdgeInsets(top: 3, left: 8, bottom: 1, right: 2))
        XCTAssertEqual(box.content, CGSize(width: 50, height: 36))
        XCTAssertEqual(item.badge?.size, CGSize(width: 50, height: 36), "the face fills the content box")
        XCTAssertEqual(try XCTUnwrap(item.image(dimmed: false)).size, CGSize(width: 60, height: 40),
                       "the item's control is the authored box")
    }

    /// Padding that consumes the content box leaves no face, and no 36 pt face either: the
    /// authored geometry stands (LLP 1115).
    func testAFaceBoxWhosePaddingConsumesTheContentIsKept() throws {
        let p = Presenter()
        let button = wideFaceButton(p, padding: [
            "padding_top": 30, "padding_right": 30, "padding_bottom": 30, "padding_left": 30,
         ])
        let item = HeaderShape.Item(button)
        let box = try XCTUnwrap(item.faceBox, "the authored box is still reported")
        XCTAssertEqual(box.content, .zero)
        XCTAssertEqual(item.badge?.size, .zero, "the content box leaves the face nothing")
        XCTAssertEqual(try XCTUnwrap(item.image(dimmed: false)).size, box.size,
                       "the bar draws the authored control, never a 36 pt face")
    }

    /// A runaway authored box is clamped to the bar's bounds, so the item draws a bounded
    /// bitmap rather than the author's 10000 pt square.
    func testAnAuthoredFaceBoxIsBoundedToTheBar() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                "width": 10_000, "height": 10_000, "box_sizing": "border-box", "written": ["width", "height"],
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "background_color": [239, 68, 68, 255], "width": ["pct": 100], "height": ["pct": 100],
                "written": ["width", "height"],
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let item = HeaderShape.Item(try XCTUnwrap(p.views[1]))
        XCTAssertEqual(item.faceBox?.size, CGSize(width: 2048, height: 96))
        XCTAssertEqual(try XCTUnwrap(item.image(dimmed: false)).size, CGSize(width: 2048, height: 96))
    }

    /// A change only to the outer box redraws the item: with the face kept at 42 pt, 44 pt with
    /// `padding=1` and 46 pt with `padding=2` are different controls (LLP 1115).
    func testAnOuterFaceBoxChangeRedrawsTheItemImage() throws {
        func item(_ side: CGFloat, padding: CGFloat) throws -> HeaderShape.Item {
            let p = Presenter()
            p.apply(wireBatch([
                ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                    "width": side, "height": side, "box_sizing": "border-box", "written": ["width", "height"],
                    "padding_top": padding, "padding_right": padding, "padding_bottom": padding, "padding_left": padding,
                ]],
                ["op": "create", "id": 2, "kind": "view", "style": [
                    "background_color": [239, 68, 68, 255], "width": ["pct": 100], "height": ["pct": 100],
                    "written": ["width", "height"],
                ]],
                ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
                ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
            ]))
            return HeaderShape.Item(try XCTUnwrap(p.views[1]))
        }
        let narrow = try item(44, padding: 1), wide = try item(46, padding: 2)
        XCTAssertEqual(narrow.badge?.size, CGSize(width: 42, height: 42))
        XCTAssertEqual(wide.badge?.size, CGSize(width: 42, height: 42), "the face is the same size")
        XCTAssertFalse(narrow.hasSameImage(as: wide), "the item's control changed, so its image does")
        XCTAssertEqual(try XCTUnwrap(narrow.image(dimmed: false)).size, CGSize(width: 44, height: 44))
        XCTAssertEqual(try XCTUnwrap(wide.image(dimmed: false)).size, CGSize(width: 46, height: 46))
    }

    /// A fully round face leaves the corners of its item's image clear, so iOS 26's push
    /// transition has no square edge to show as its glass animates.
    func testACircularFaceDrawsClearCorners() throws {
        let p = Presenter()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "button", "handlers": ["press"], "style": [
                "width": 44, "height": 44, "box_sizing": "border-box", "written": ["width", "height"],
                "padding_top": 1, "padding_right": 1, "padding_bottom": 1, "padding_left": 1,
            ]],
            ["op": "create", "id": 2, "kind": "view", "style": [
                "background_color": [239, 68, 68, 255], "border_radius": 999,
                "width": ["pct": 100], "height": ["pct": 100], "written": ["width", "height"],
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "A"]],
            ["op": "children", "id": 2, "ids": [3]], ["op": "children", "id": 1, "ids": [2]], ["op": "roots", "ids": [1]],
        ]))
        let item = HeaderShape.Item(try XCTUnwrap(p.views[1]))
        let image = try XCTUnwrap(try XCTUnwrap(item.image(dimmed: false)).cgImage)
        for (x, y) in [(0, 0), (image.width - 1, 0), (0, image.height - 1), (image.width - 1, image.height - 1)] {
            XCTAssertEqual(try XCTUnwrap(SharePictureCase.rgba(image, x: x, y: y)).3, 0, "clear corner at \(x), \(y)")
        }
        XCTAssertEqual(try XCTUnwrap(SharePictureCase.rgba(image, x: image.width / 2, y: image.height / 2)).3, 255,
                       "the avatar is drawn")
    }

    /// An item the bar moves into its overflow menu reports no face or picture box over the More
    /// button: only an item with its own bar frame is drawn there.
    func testAnOverflowedFaceReportsNoBoxOverTheMoreButton() throws {
        let session = try fixture("bar-overflow-face", module: false, plan: "BAR_OVERFLOW_FACE")
        let p = session.presenter, agent = Agent(session: session)
        p.press(try node(session, "open-board").id)
        let nav = try XCTUnwrap(p.navigationHost.primaryNavigation)
        until("the board is pushed") {
            nav.viewControllers.count == 2 && nav.transitionCoordinator == nil && !agent.nativeInFlight()
        }
        let avatar = try node(session, "avatar"), bar = nav.navigationBar
        let navigationItem = try XCTUnwrap(nav.topViewController?.navigationItem)
        /// UIKit reports the More button's frame for an item it moves into its menu.
        func overflowed() -> Bool {
            guard let more = navigationItem.overflowPresentationSource?.frame(in: bar), !more.isEmpty else { return false }
            let item = navigationItem.rightBarButtonItems?.first { $0.accessibilityLabel == "Profile" }
            let frame = item?.frame(in: bar) ?? .zero
            return item?.isHidden == true || frame.isEmpty || more.contains(CGPoint(x: frame.midX, y: frame.midY))
        }
        XCTAssertFalse(overflowed(), "the profile item shows in the bar")
        XCTAssertNotNil(agent.drawnBarBoxes()[avatar.id], "the drawn face's picture is in the bar")
        p.press(try node(session, "add-items").id)
        until("the bar moves the profile item into More") {
            nav.view.layoutIfNeeded()
            return overflowed()
        }
        XCTAssertNil(agent.drawnBarBoxes()[avatar.id], "an overflowed item has no picture box over the More button")
    }
}
#endif
