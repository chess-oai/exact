// @ref LLP 1094.002 D5 — UIKit's spring loading on grouped-list cells: the
// collection view itself does not spring-load, a spring press pushes as a tap
// does and keeps the selection, and the route controller clears it on return.
#if os(iOS)
import UIKit
import XCTest
@testable import ExactDragIn
@testable import ExactGroupedLists
@testable import ExactKit
@testable import ExactNavigation

final class GroupedSpringLoadIOSTests: GroupedListFixture {
    private func until(_ what: String, _ seconds: Double = 5, _ done: () -> Bool) {
        let deadline = Date().addingTimeInterval(seconds)
        while !done(), Date() < deadline { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.02)) }
        XCTAssertTrue(done(), what)
    }

    func testGroupedCellSpringLoadAndOrdinaryTapDuringActiveDrag() throws {
        ExactNavigation.install()
        let p = presenter { self.model(custom: true) }
        defer { window.isHidden = true }
        let l = try list(p)
        XCTAssertFalse(l.collection.isSpringLoaded, "the collection view does not spring-load, so didSelectItemAt means a tap only")

        // Row 20, a standard row, declares `springload` and `dropAccept`; row 21, a custom row, declares `springload`
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.apply(wireBatch([
            ["op": "props", "id": 20, "set": ["springload": "true", "dropAccept": "x-exact/landmark"]],
            ["op": "props", "id": 21, "set": ["springload": "true"]],
        ]))
        try XCTUnwrap(p.views[20]).handlers.insert("drop")
        p.dragIn?.sync()
        var snapshot = l.source.snapshot()
        snapshot.reconfigureItems([20, 21])
        l.source.apply(snapshot, animatingDifferences: false)

        let cell20 = try XCTUnwrap(try cell(p, 20) as? GroupedCell)
        let cell21 = try XCTUnwrap(try cell(p, 21) as? GroupedCell)
        XCTAssertEqual(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.count, 1)
        XCTAssertEqual(cell21.interactions.compactMap { $0 as? UISpringLoadedInteraction }.count, 1)
        // The carried custom row's root carries no `UISpringLoadedInteraction` of its own
        XCTAssertTrue(try XCTUnwrap(p.views[21]).interactions.compactMap { $0 as? UISpringLoadedInteraction }.isEmpty)

        // A drag over the standard row 20: the `WindowDrops` proposal, `performDrop` and the
        // `GroupedCell`'s spring callbacks agree on the row
        let drag = try XCTUnwrap(p.dragIn as? DropTarget)
        let drops = try XCTUnwrap(drag.drops)
        let quiet = QuietDropDelegate()
        let inter = UIDropInteraction(delegate: quiet)
        let cell20Point = cell20.convert(CGPoint(x: cell20.bounds.midX, y: cell20.bounds.midY), to: nil)
        let cell20Ctx = MockSpringContext(point: cell20Point)
        let matchingProv = NSItemProvider()
        matchingProv.registerDataRepresentation(forTypeIdentifier: "dev.exact.type.landmark", visibility: .all) { done in done(Data("1".utf8), nil); return nil }
        let activeSession = MockDropSession([matchingProv], at: cell20Point)
        XCTAssertEqual(drops.dropInteraction(inter, sessionDidUpdate: activeSession).operation, .copy,
                       "the standard cell stands for row 20 in WindowDrops's copy verdict")
        XCTAssertTrue(cell20.shouldAllowSpringLoad(cell20Ctx), "the standard cell springs where WindowDrops accepts the drag")

        // A tap on row 21 while the drag is active
        if let path21 = l.source.indexPath(for: 21) {
            l.collectionView(l.collection, didSelectItemAt: path21)
            XCTAssertEqual(pressed, [21], "a tap on row 21 still presses it during the drag")
        }

        // Springing row 20 selects it before `pressSelected` and presses it; a press that pushes nothing
        // clears the selection after, and one that pushes keeps it (the next test)
        pressed = []
        var selectedDuringSpringPress = false
        let path20 = try XCTUnwrap(l.source.indexPath(for: 20))
        p.onPress = { id in
            pressed.append(id)
            if id == 20 { selectedDuringSpringPress = l.collection.indexPathsForSelectedItems?.contains(path20) == true }
        }
        cell20.activateSpringLoad(cell20Ctx)
        XCTAssertEqual(pressed, [20], "springing row 20 presses it while the drag matches")
        XCTAssertTrue(selectedDuringSpringPress, "cell is selected before pressSelected runs")
        XCTAssertFalse(l.collection.indexPathsForSelectedItems?.contains(path20) == true, "a press that pushes nothing clears the selection after")

        // A drop on the standard row 20 reaches row 20's `drop`
        var droppedOnRow20 = false
        p.onDrop = { id, _ in if id == 20 { droppedOnRow20 = true }; return true }
        drops.dropInteraction(inter, performDrop: activeSession)
        until("performDrop on the standard cell delivers row 20's drop") { droppedOnRow20 }

        // A drag row 20 refuses: `WindowDrops` forbids it, and `activateSpringLoad` does nothing
        let wrongProv = NSItemProvider()
        wrongProv.registerDataRepresentation(forTypeIdentifier: "dev.exact.type.other", visibility: .all) { done in done(Data("9".utf8), nil); return nil }
        let wrongSession = MockDropSession([wrongProv], at: cell20Point)
        drops.dropInteraction(inter, sessionDidEnd: activeSession)
        XCTAssertEqual(drops.dropInteraction(inter, sessionDidUpdate: wrongSession).operation, .forbidden,
                       "the standard cell stands for row 20 in WindowDrops's forbidden verdict")
        XCTAssertFalse(cell20.shouldAllowSpringLoad(cell20Ctx))
        pressed = []
        cell20.activateSpringLoad(cell20Ctx)
        XCTAssertTrue(pressed.isEmpty, "row 20 does not spring for a drag it refuses")
        // A tap after the refused spring hover still presses
        l.collectionView(l.collection, didSelectItemAt: path20)
        XCTAssertEqual(pressed, [20], "a tap right after the refused spring hover presses")

        // A new incarnation of the row, then a rebind, gets a new interaction, and a late callback from the old one does nothing
        drops.dropInteraction(inter, sessionDidEnd: wrongSession)
        XCTAssertEqual(drops.dropInteraction(inter, sessionDidUpdate: activeSession).operation, .copy)
        let oldCell20Spring = try XCTUnwrap(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let row20Node = try XCTUnwrap(p.views[20])
        row20Node.incarnation &+= 1
        pressed = []
        cell20.activateSpringLoad(cell20Ctx, interaction: oldCell20Spring)
        XCTAssertTrue(pressed.isEmpty, "an old incarnation springs nothing")
        // Reconfiguring cell20 installs a new interaction; a late callback from `oldCell20Spring` still presses nothing
        var snapRebind = l.source.snapshot()
        snapRebind.reconfigureItems([20])
        l.source.apply(snapRebind, animatingDifferences: false)
        let newCell20Spring = try XCTUnwrap(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        XCTAssertFalse(newCell20Spring === oldCell20Spring, "reconfiguring after a new incarnation makes a new spring interaction")
        XCTAssertFalse(cell20.shouldAllowSpringLoad(cell20Ctx, interaction: oldCell20Spring))
        cell20.activateSpringLoad(cell20Ctx, interaction: oldCell20Spring)
        XCTAssertTrue(pressed.isEmpty, "the old spring interaction does not activate the new incarnation")

        // A control nested in the carried custom row 21 that declares `springload`: the `GroupedCell` yields to it
        p.apply(wireBatch([
            ["op": "create", "id": 210, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "children", "id": 21, "ids": [210]],
            ["op": "frame", "id": 210, "x": 10.0, "y": 4.0, "w": 60.0, "h": 32.0],
        ]))
        let nestedBtn = try XCTUnwrap(p.views[210])
        XCTAssertEqual(nestedBtn.interactions.compactMap { $0 as? UISpringLoadedInteraction }.count, 1, "nested control keeps its own interaction")
        let nestedCtx = MockSpringContext(point: nestedBtn.convert(CGPoint(x: 30, y: 16), to: nil))
        XCTAssertFalse(cell21.shouldAllowSpringLoad(nestedCtx), "the GroupedCell yields where the point falls on the nested control")

        // `prepareForReuse()` takes the spring interaction off
        cell20.prepareForReuse()
        XCTAssertTrue(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.isEmpty)
        drops.dropInteraction(inter, sessionDidEnd: activeSession)
    }

    /// A sidebar row springs with nothing while the drag may spring it, then the cell's own highlight held while UIKit
    /// activates it, apart from UIKit's touch highlight. A carried custom row keeps UIKit's default effect.
    func testASidebarRowSpringsWithItsCellsOwnHighlightHeld() throws {
        ExactNavigation.install()
        // Card-less sections, whose rows draw their highlight through the list's configuration handler
        var tenIsCustom = false
        let p = presenter {
            var m = self.model("sidebar", custom: true)
            for i in m.sections.indices { m.sections[i].card = false }
            if tenIsCustom { m.sections[0].rows[0] = Row(view: 10, custom: true, pressable: true) }
            return m
        }
        defer { window.isHidden = true }
        let l = try list(p)
        p.apply(wireBatch([
            ["op": "props", "id": 10, "set": ["springload": "true"]],
            ["op": "props", "id": 21, "set": ["springload": "true"]],
        ]))
        func springs(_ cell: GroupedCell) -> [UISpringLoadedInteraction] { cell.interactions.compactMap { $0 as? UISpringLoadedInteraction } }
        // Row 10, a standard row with an icon
        let row = try XCTUnwrap(try cell(p, 10) as? GroupedCell)
        let interaction = try XCTUnwrap(springs(row).first)
        let effect = try XCTUnwrap(interaction.interactionEffect as? GroupedSpringLoadEffect, "the row's interaction carries its own effect, not UIKit's default")
        let context = MockSpringContext(point: row.convert(CGPoint(x: row.bounds.midX, y: row.bounds.midY), to: nil))
        func tell(_ state: UISpringLoadedInteractionEffectState, _ effect: GroupedSpringLoadEffect, _ interaction: UISpringLoadedInteraction) {
            context.state = state
            effect.interaction(interaction, didChangeWith: context)
        }
        // UIKit's own highlight of the row, as a touch gives it: a sidebar row's icon and title fade
        func look() -> [AnyHashable?] {
            row.layoutIfNeeded()
            return [row.backgroundConfiguration.map(AnyHashable.init), (row.contentConfiguration as? UIListContentConfiguration).map(AnyHashable.init)]
        }
        let resting = look()
        row.isHighlighted = true
        let highlighted = look()
        row.isHighlighted = false
        XCTAssertNotEqual(highlighted, resting, "UIKit's highlight changes the row's look")
        XCTAssertEqual(look(), resting)

        tell(.possible, effect, interaction)
        XCTAssertEqual(look(), resting, "a drag that may spring the row cues nothing yet")
        tell(.activating, effect, interaction)
        XCTAssertEqual(look(), highlighted, "UIKit activating the row shows its own highlight")
        XCTAssertFalse(row.isHighlighted, "UIKit's own highlight stays UIKit's")
        tell(.activating, effect, interaction)
        XCTAssertEqual(look(), highlighted, "a repeated activation holds it")
        tell(.activated, effect, interaction)
        XCTAssertEqual(look(), resting, "UIKit activating the row ends the cue")

        // A drag that leaves while UIKit activates the row clears the cue
        tell(.activating, effect, interaction)
        XCTAssertTrue(row.configurationState.isHighlighted)
        tell(.inactive, effect, interaction)
        XCTAssertFalse(row.configurationState.isHighlighted)

        // UIKit's touch highlight and the spring cue each keep the other, in either order
        row.isHighlighted = true
        tell(.activating, effect, interaction)
        tell(.inactive, effect, interaction)
        XCTAssertTrue(row.configurationState.isHighlighted, "the drag leaving keeps a touch's highlight")
        row.isHighlighted = false
        tell(.activating, effect, interaction)
        row.isHighlighted = true
        row.isHighlighted = false
        XCTAssertTrue(row.configurationState.isHighlighted, "a touch ending keeps the spring cue")
        tell(.inactive, effect, interaction)
        XCTAssertFalse(row.configurationState.isHighlighted)

        // A new incarnation of the row gets a new interaction from the next batch, which clears the old one's lit cue;
        // a late callback from the old one neither shows the cue nor clears the new one's
        tell(.activating, effect, interaction)
        XCTAssertTrue(row.springHighlighted)
        try XCTUnwrap(p.views[10]).incarnation &+= 1
        p.apply(wireBatch([["op": "props", "id": 10, "set": ["springload": "true", "testId": "row10b"]]]))
        l.collection.layoutIfNeeded()
        XCTAssertFalse(row.springHighlighted, "the rebind clears the old interaction's cue")
        let renewed = try XCTUnwrap(springs(row).first)
        XCTAssertFalse(renewed === interaction, "the new incarnation gets a new interaction")
        let renewedEffect = try XCTUnwrap(renewed.interactionEffect as? GroupedSpringLoadEffect)
        tell(.activating, effect, interaction)
        XCTAssertFalse(row.springHighlighted, "a late activation from the old interaction cues nothing")
        tell(.activating, renewedEffect, renewed)
        tell(.inactive, effect, interaction)
        XCTAssertTrue(row.springHighlighted, "a late end from the old interaction leaves the new one's cue")

        // The batch that turns `springload` off takes the interaction and its cue off while UIKit activates the row
        p.apply(wireBatch([["op": "props", "id": 10, "set": ["springload": "false"]]]))
        l.collection.layoutIfNeeded()
        XCTAssertTrue(springs(row).isEmpty)
        XCTAssertFalse(row.configurationState.isHighlighted, "a row that stops spring loading keeps no cue from it")

        // A lit standard row that turns custom in the same cell takes UIKit's default effect, and its cue goes
        p.apply(wireBatch([["op": "props", "id": 10, "set": ["springload": "true"]]]))
        l.collection.layoutIfNeeded()
        let standardSpring = try XCTUnwrap(springs(row).first)
        tell(.activating, try XCTUnwrap(standardSpring.interactionEffect as? GroupedSpringLoadEffect), standardSpring)
        XCTAssertTrue(row.springHighlighted)
        tenIsCustom = true
        p.apply(wireBatch([["op": "props", "id": 10, "set": ["testId": "row10c"]]]))
        l.collection.layoutIfNeeded()
        XCTAssertTrue(try cell(p, 10) === row, "the same cell")
        XCTAssertEqual(springs(row).count, 1)
        XCTAssertFalse(try XCTUnwrap(springs(row).first).interactionEffect is GroupedSpringLoadEffect)
        XCTAssertFalse(row.springHighlighted)

        // Carried custom row 21 keeps UIKit's default effect, which darkens its views too, and a style batch giving it
        // a ground of its own keeps its interaction
        let custom = try XCTUnwrap(try cell(p, 21) as? GroupedCell)
        let customSpring = try XCTUnwrap(springs(custom).first)
        XCTAssertFalse(customSpring.interactionEffect is GroupedSpringLoadEffect, "a carried custom row keeps UIKit's default effect")
        p.apply(wireBatch([["op": "style", "id": 21, "style": ["text_color": [0, 0, 0, 255], "background_color": [255, 255, 255, 255], "written": ["background_color"]]]]))
        l.collection.layoutIfNeeded()
        XCTAssertEqual(springs(custom).count, 1)
        XCTAssertTrue(springs(custom).first === customSpring, "a style batch keeps the row's interaction")
    }

    /// The spring cue is no press: a row's authored `:active` paint shows only while a touch holds the row, and the
    /// cue shows UIKit's own highlight (Contract `:active`).
    func testTheSpringCueLeavesARowsAuthoredPressPaintToATouch() throws {
        ExactNavigation.install()
        let p = presenter { self.model() }
        defer { window.isHidden = true }
        let row = try XCTUnwrap(try cell(p, 10) as? GroupedCell)
        func fill() -> UIColor? {
            row.layoutIfNeeded()
            return row.backgroundConfiguration?.backgroundColor?.resolvedColor(with: row.traitCollection)
        }
        // UIKit's own highlight of the row, before it has authored press paint
        let resting = fill()
        row.isHighlighted = true
        let highlighted = fill()
        row.isHighlighted = false
        XCTAssertNotEqual(highlighted, resting)
        p.apply(wireBatch([
            ["op": "props", "id": 10, "set": ["springload": "true"]],
            ["op": "style", "id": 10, "style": ["press_background_color": [255, 0, 0, 255]]],
        ]))
        waitForMainQueue()
        XCTAssertTrue(try cell(p, 10) === row, "the same cell")
        let spring = try XCTUnwrap(row.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let effect = try XCTUnwrap(spring.interactionEffect as? GroupedSpringLoadEffect)
        row.isHighlighted = true
        XCTAssertEqual(fill(), .red, "a touch shows the authored press paint")
        row.isHighlighted = false
        let context = MockSpringContext(point: .zero)
        context.state = .activating
        effect.interaction(spring, didChangeWith: context)
        XCTAssertTrue(row.configurationState.isHighlighted)
        XCTAssertEqual(fill(), highlighted, "a lit cue shows UIKit's highlight, not the authored press paint")
        row.isHighlighted = true
        XCTAssertEqual(fill(), .red, "a touch over the lit cue shows the authored press paint")
        row.isHighlighted = false
        XCTAssertTrue(row.configurationState.isHighlighted)
        XCTAssertEqual(fill(), highlighted, "the touch ending leaves the cue without it")
        context.state = .inactive
        effect.interaction(spring, didChangeWith: context)
    }

    /// A grouped row whose spring press pushes onto a `UINavigationController` stays
    /// selected through the push, and Exact's `RouteController.viewWillAppear`, through
    /// `groupedLists.appearing`, clears the selection on return.
    func testGroupedCellSpringPushPersistsSelectionAndRouteControllerPopClearsIt() throws {
        ExactNavigation.install()
        let p = presenter { self.model(custom: true) }
        defer { window.rootViewController = nil; window.isHidden = true }
        let l = try list(p)
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["springload": "true", "dropAccept": "x-exact/landmark"]]]))
        try XCTUnwrap(p.views[20]).handlers.insert("drop")
        p.dragIn?.sync()
        var snapshot = l.source.snapshot()
        snapshot.reconfigureItems([20])
        l.source.apply(snapshot, animatingDifferences: false)

        let listNode = try XCTUnwrap(p.views[1])
        let route = RouteController(listNode)
        route.host = p.navigationHost
        let nav = UINavigationController(rootViewController: route)
        window.rootViewController = nav
        route.view.insertSubview(p.viewport, at: 0)
        p.viewport.frame = route.view.bounds
        window.layoutIfNeeded()
        until("row 20 shows in the pushed route") { (try? self.cell(p, 20)) is GroupedCell }

        let cell20 = try XCTUnwrap(try cell(p, 20) as? GroupedCell)
        let path20 = try XCTUnwrap(l.source.indexPath(for: 20))
        let drag = try XCTUnwrap(p.dragIn as? DropTarget)
        let drops = try XCTUnwrap(drag.drops)
        let quiet = QuietDropDelegate()
        let inter = UIDropInteraction(delegate: quiet)
        let matchingProv = NSItemProvider()
        matchingProv.registerDataRepresentation(forTypeIdentifier: "dev.exact.type.landmark", visibility: .all) { done in done(Data("1".utf8), nil); return nil }
        let pushedPoint = cell20.convert(CGPoint(x: cell20.bounds.midX, y: cell20.bounds.midY), to: nil)
        let activeSession = MockDropSession([matchingProv], at: pushedPoint)
        XCTAssertEqual(drops.dropInteraction(inter, sessionDidUpdate: activeSession).operation, .copy)

        var pressed: [UInt32] = []
        let detail = UIViewController()
        p.onPress = { id in
            pressed.append(id)
            if id == 20 { nav.pushViewController(detail, animated: false) }
        }
        // UIKit activates the row while its cue is lit, telling the effect first and then the handler, as the probe
        // recorded: the cue ends, and the press selects the row
        let spring = try XCTUnwrap(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let effect = try XCTUnwrap(spring.interactionEffect as? GroupedSpringLoadEffect)
        let context = MockSpringContext(point: pushedPoint)
        context.state = .activating
        effect.interaction(spring, didChangeWith: context)
        XCTAssertTrue(cell20.configurationState.isHighlighted)
        context.state = .activated
        effect.interaction(spring, didChangeWith: context)
        cell20.activateSpringLoad(context, interaction: spring)
        XCTAssertFalse(cell20.springHighlighted)
        XCTAssertTrue(l.collection.indexPathsForSelectedItems?.contains(path20) == true, "the press selects the row")
        window.layoutIfNeeded()
        until("the spring press pushes the detail") { nav.topViewController === detail }
        XCTAssertEqual(pressed, [20])
        XCTAssertTrue(nav.topViewController === detail, "the spring press pushed the detail controller")
        XCTAssertTrue(l.collection.indexPathsForSelectedItems?.contains(path20) == true, "the row stays selected through the push")

        nav.popViewController(animated: false)
        window.layoutIfNeeded()
        until("the route controller clears row 20's selection on return") {
            nav.topViewController === route && l.collection.indexPathsForSelectedItems?.contains(path20) != true
        }
        XCTAssertTrue(nav.topViewController === route, "back on the route controller")
        XCTAssertFalse(l.collection.indexPathsForSelectedItems?.contains(path20) == true, "RouteController.viewWillAppear clears the selection on return")
        drops.dropInteraction(inter, sessionDidEnd: activeSession)
    }

    /// LLP 1094.002 D5: a late UIKit spring-load callback after a cell leaves display or its window
    /// must be refused and press nothing.
    func testGroupedRowSpringLoadRefusesCallbackAfterCellLeavesWindow() throws {
        let p = presenter { self.model(custom: false) }
        defer { window.isHidden = true }
        let l = try list(p)
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["springload": "true"]]]))
        var snapshot = l.source.snapshot()
        snapshot.reconfigureItems([20])
        l.source.apply(snapshot, animatingDifferences: false)
        window.layoutIfNeeded()
        until("row 20 shows as a GroupedCell") { (try? self.cell(p, 20)) is GroupedCell }

        let cell20 = try XCTUnwrap(try cell(p, 20) as? GroupedCell)
        let path20 = try XCTUnwrap(l.source.indexPath(for: 20))
        let spring = try XCTUnwrap(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let pt = cell20.convert(CGPoint(x: cell20.bounds.midX, y: cell20.bounds.midY), to: nil)
        let ctx = MockSpringContext(point: pt)
        XCTAssertTrue(cell20.shouldAllowSpringLoad(ctx, interaction: spring))

        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        // 1. Cell leaves window without didEndDisplaying (e.g. list detached from window): must refuse.
        p.viewport.removeFromSuperview()
        XCTAssertNil(cell20.window)
        XCTAssertFalse(cell20.shouldAllowSpringLoad(ctx, interaction: spring), "off-window cell must refuse shouldAllowSpringLoad")
        cell20.activateSpringLoad(ctx, interaction: spring)
        XCTAssertEqual(pressed, [], "off-window cell must not press")

        // Reattach to window and verify live again, then deliver didEndDisplaying.
        window.addSubview(p.viewport)
        window.layoutIfNeeded()
        XCTAssertTrue(cell20.shouldAllowSpringLoad(ctx, interaction: spring))
        l.collectionView(l.collection, didEndDisplaying: cell20, forItemAt: path20)
        XCTAssertFalse(cell20.interactions.contains { $0 === spring }, "didEndDisplaying retires the spring-load interaction")
        XCTAssertFalse(cell20.shouldAllowSpringLoad(ctx, interaction: spring), "retired interaction refuses late callback")
        cell20.activateSpringLoad(ctx, interaction: spring)
        XCTAssertEqual(pressed, [], "late callback after didEndDisplaying must not press")
    }

    /// LLP 1094.002 D5: if `endEditing` or `checkRadio` inside `activateSpringLoad` turns off
    /// `springload` or retires the row, spring activation must undo provisional selection and not press;
    /// an unaffected row still presses once.
    func testGroupedRowSpringActivationRechecksEligibilityAfterBlurAndRadioCallbacks() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw XCTSkip("UIKit first responder requires a hosted UIWindowScene")
        }
        ExactGroupedLists.install()
        let p = Presenter()
        host(p).model = { id in
            guard id == 10 else { return nil }
            return GroupedListModel(style: "inset-grouped", sections: [
                .init(view: 11, header: nil, footer: nil, rows: [
                    Row(view: 20, title: "Row 20", pressable: true),
                    Row(view: 21, title: "Row 21", accessory: "radio", target: 31, pressable: true),
                    Row(view: 22, title: "Row 22", pressable: true),
                ]),
            ])
        }
        window = UIWindow(windowScene: scene)
        window.frame = CGRect(x: 0, y: 0, width: 390, height: 600)
        window.rootViewController = UIViewController()
        window.makeKeyAndVisible()
        p.viewport.frame = window.bounds
        window.rootViewController?.view.addSubview(p.viewport)
        defer { window.endEditing(true); window.isHidden = true; p.reset() }

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "input", "handlers": ["blur"], "props": ["type": "text", "value": "hi"]],
            ["op": "create", "id": 10, "kind": "list", "props": ["groupedList": "inset-grouped"]],
            ["op": "create", "id": 11, "kind": "view"],
            ["op": "create", "id": 20, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "create", "id": 21, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "create", "id": 31, "kind": "control", "handlers": ["change"], "props": ["type": "radio", "name": "g", "value": "a"]],
            ["op": "create", "id": 22, "kind": "button", "handlers": ["press"], "props": ["springload": "true"]],
            ["op": "children", "id": 21, "ids": [31]],
            ["op": "children", "id": 11, "ids": [20, 21, 22]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 50.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 390.0, "h": 200.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 44.0, "w": 390.0, "h": 44.0],
            ["op": "frame", "id": 31, "x": 0.0, "y": 0.0, "w": 20.0, "h": 20.0],
            ["op": "frame", "id": 22, "x": 0.0, "y": 88.0, "w": 390.0, "h": 44.0],
        ]))
        window.layoutIfNeeded()
        let l = try XCTUnwrap(host(p).lists[10])
        until("all 3 grouped cells are shown") {
            l.source.indexPath(for: 20).flatMap { l.collection.cellForItem(at: $0) } is GroupedCell
                && l.source.indexPath(for: 21).flatMap { l.collection.cellForItem(at: $0) } is GroupedCell
                && l.source.indexPath(for: 22).flatMap { l.collection.cellForItem(at: $0) } is GroupedCell
        }

        let inputField = try XCTUnwrap(p.views[2]?.field)
        let cell20 = try XCTUnwrap(l.collection.cellForItem(at: try XCTUnwrap(l.source.indexPath(for: 20))) as? GroupedCell)
        let cell21 = try XCTUnwrap(l.collection.cellForItem(at: try XCTUnwrap(l.source.indexPath(for: 21))) as? GroupedCell)
        let cell22 = try XCTUnwrap(l.collection.cellForItem(at: try XCTUnwrap(l.source.indexPath(for: 22))) as? GroupedCell)
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        // 1. Blur turns off row 20's springload: provisional selection undone, no press.
        XCTAssertTrue(inputField.becomeFirstResponder())
        p.onBlur = { _ in
            p.apply(wireBatch([["op": "props", "id": 20, "set": ["springload": "false"]]]))
        }
        let spring20: UISpringLoadedInteraction = try XCTUnwrap(cell20.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let ctx20 = MockSpringContext(point: cell20.convert(CGPoint(x: cell20.bounds.midX, y: cell20.bounds.midY), to: nil))
        cell20.activateSpringLoad(ctx20, interaction: spring20)
        XCTAssertEqual(pressed, [], "row 20 must not press after blur disabled springload")
        XCTAssertTrue(l.collection.indexPathsForSelectedItems?.isEmpty ?? true, "provisional selection undone")

        // 2. Radio change turns off row 21's springload: provisional selection undone, no press.
        p.onBlur = nil
        p.onChange = { _, _ in
            p.apply(wireBatch([["op": "props", "id": 21, "set": ["springload": "false"]]]))
        }
        let spring21: UISpringLoadedInteraction = try XCTUnwrap(cell21.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let ctx21 = MockSpringContext(point: cell21.convert(CGPoint(x: cell21.bounds.midX, y: cell21.bounds.midY), to: nil))
        cell21.activateSpringLoad(ctx21, interaction: spring21)
        XCTAssertEqual(pressed, [], "row 21 must not press after checkRadio disabled springload")
        XCTAssertTrue(l.collection.indexPathsForSelectedItems?.isEmpty ?? true, "provisional selection undone")

        // 3. Positive control: blur that leaves row 22 eligible still presses row 22 once.
        XCTAssertTrue(inputField.becomeFirstResponder())
        var blurred = 0
        p.onBlur = { _ in blurred += 1 }
        p.onChange = nil
        let spring22: UISpringLoadedInteraction = try XCTUnwrap(cell22.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        let ctx22 = MockSpringContext(point: cell22.convert(CGPoint(x: cell22.bounds.midX, y: cell22.bounds.midY), to: nil))
        cell22.activateSpringLoad(ctx22, interaction: spring22)
        XCTAssertEqual(blurred, 1)
        XCTAssertEqual(pressed, [22], "eligible row 22 still presses once after blur")
    }
}
#endif
