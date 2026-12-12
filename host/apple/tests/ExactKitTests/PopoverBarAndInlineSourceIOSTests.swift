// @ref LLP 1094.002 D5, LLP 1021 D2 — hosted iOS bar button menu presentation
// after losing its last row, and `showPopover(source=)` with inline-run IDs.
#if os(iOS)
import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import ExactControls
@testable import ExactDragIn
@testable import ExactKit
@testable import ExactNavigation

final class PopoverBarAndInlineSourceIOSTests: XCTestCase {
    private var windows: [UIWindow] = []
    private var sessions: [ExactSession] = []

    override func tearDown() {
        for session in sessions { session.destroy() }
        sessions = []
        for win in windows { win.isHidden = true }
        windows = []
        super.tearDown()
    }

    private func makeHostedSession(label: String) -> (ExactSession, Presenter, UIWindow) {
        let session = ExactApp.shared.makeSession(label: label)
        sessions.append(session)
        let p = session.presenter
        let win = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        p.viewport.frame = win.bounds
        win.addSubview(p.viewport)
        win.makeKeyAndVisible()
        windows.append(win)
        return (session, p, win)
    }

    private func center(_ view: UIView) -> CGPoint {
        view.convert(CGPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
    }

    private func customProvider(_ type: String, _ data: String) -> NSItemProvider {
        let provider = NSItemProvider()
        if let apple = DragAccept.appleCustomType(type) {
            provider.registerDataRepresentation(forTypeIdentifier: apple, visibility: .all) { done in
                done(Data(data.utf8), nil)
                return nil
            }
        }
        return provider
    }

    func testHostedBarButtonWhoseMenuLosesItsLastRowDoesNotSpringOpenAsPopover() throws {
        let savedPaints = ExactEnv.agentPaints
        ExactEnv.agentPaints = false
        defer { ExactEnv.agentPaints = savedPaints }

        let (_, p, win) = makeHostedSession(label: "hosted-empty-menu")
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["semanticTag": "header"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Home", "accessibilityRole": "heading"]],
            // Custom hosted bar button opening an explicit role="menu" popover.
            ["op": "create", "id": 4, "kind": "button", "handlers": ["drop"],
             "props": ["accessibilityLabel": "Custom Menu", "popovertarget": "custom-menu",
                       "springload": "true", "dropAccept": "x-exact/landmark"]],
            // Native hosted bar button opening an explicit role="menu" popover.
            ["op": "create", "id": 5, "kind": "control", "handlers": ["drop"],
             "props": ["type": "button", "accessibilityLabel": "Native Menu", "popovertarget": "native-menu",
                       "springload": "true", "dropAccept": "x-exact/landmark"]],
            // Custom hosted bar button opening a plain popover (not a menu).
            ["op": "create", "id": 6, "kind": "button", "handlers": ["drop"],
             "props": ["accessibilityLabel": "Card", "popovertarget": "card-pop",
                       "springload": "true", "dropAccept": "x-exact/landmark"]],
            // Custom hosted bar button opening an alertdialog confirmation.
            ["op": "create", "id": 7, "kind": "button", "handlers": ["drop"],
             "props": ["accessibilityLabel": "Clear", "popovertarget": "confirm-pop",
                       "springload": "true", "dropAccept": "x-exact/landmark"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "custom-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 11, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "menuitem", "accessibilityLabel": "Sort"]],
            ["op": "create", "id": 12, "kind": "view", "props": ["id": "native-menu", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 13, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "menuitem", "accessibilityLabel": "Filter"]],
            ["op": "create", "id": 14, "kind": "view", "props": ["id": "card-pop", "popover": "auto"]],
            ["op": "create", "id": 15, "kind": "text", "props": ["text": "Card body"]],
            ["op": "create", "id": 16, "kind": "view", "props": ["id": "confirm-pop", "popover": "auto", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 17, "kind": "button", "handlers": ["press"],
             "props": ["accessibilityLabel": "Confirm", "popovertarget": "confirm-pop", "popovertargetaction": "hide"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 12, "ids": [13]],
            ["op": "children", "id": 14, "ids": [15]],
            ["op": "children", "id": 16, "ids": [17]],
            ["op": "children", "id": 2, "ids": [3, 4, 5, 6, 7]],
            ["op": "children", "id": 1, "ids": [2, 10, 12, 14, 16]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 44.0, "w": 160.0, "h": 80.0],
            ["op": "frame", "id": 12, "x": 0.0, "y": 44.0, "w": 160.0, "h": 80.0],
            ["op": "frame", "id": 14, "x": 0.0, "y": 44.0, "w": 160.0, "h": 80.0],
        ]))

        let route = RouteController(try XCTUnwrap(p.views[1]))
        func projectHosted() throws -> (HeaderShape, [UInt32: (item: UIBarButtonItem, view: UIView)]) {
            let shape = try XCTUnwrap(HeaderShape(route: try XCTUnwrap(p.views[1]), back: nil, projected: true))
            let items = p.navigationHost.barItems(shape.trailing, route)
            var map: [UInt32: (UIBarButtonItem, UIView)] = [:]
            for item in items {
                if let hosted = item.customView as? HostedItemView { map[hosted.node.id] = (item, hosted) }
            }
            return (shape, map)
        }

        let (initialShape, initialMap) = try projectHosted()
        let customBtn = try XCTUnwrap(p.views[4]), nativeBtn = try XCTUnwrap(p.views[5])
        let cardBtn = try XCTUnwrap(p.views[6]), confirmBtn = try XCTUnwrap(p.views[7])
        let customMenuPop = try XCTUnwrap(p.views[10]), nativeMenuPop = try XCTUnwrap(p.views[12])
        let cardPop = try XCTUnwrap(p.views[14])

        XCTAssertEqual(p.menus.hostedBarPresentation(of: customBtn), .menu)
        XCTAssertEqual(p.menus.hostedBarPresentation(of: nativeBtn), .menu)
        XCTAssertEqual(p.menus.hostedBarPresentation(of: cardBtn), .popover)
        XCTAssertEqual(p.menus.hostedBarPresentation(of: confirmBtn), .confirmation)

        XCTAssertTrue(try XCTUnwrap(initialShape.trailing.first { $0.id == 4 }).menu)
        XCTAssertTrue(try XCTUnwrap(initialShape.trailing.first { $0.id == 5 }).menu)
        XCTAssertFalse(try XCTUnwrap(initialShape.trailing.first { $0.id == 6 }).menu)
        XCTAssertFalse(try XCTUnwrap(initialShape.trailing.first { $0.id == 7 }).menu)
        XCTAssertTrue(initialMap[4]?.item.menuRepresentation is UIMenu)
        XCTAssertTrue(initialMap[5]?.item.menuRepresentation is UIMenu)
        XCTAssertTrue(initialMap[6]?.item.menuRepresentation is UIAction)
        XCTAssertTrue(initialMap[7]?.item.menuRepresentation is UIAction)

        for (index, id) in [UInt32(4), 5, 6, 7].enumerated() {
            let view = try XCTUnwrap(initialMap[id]?.view)
            win.addSubview(view)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: win.leadingAnchor, constant: 40 + CGFloat(index) * 80),
                view.topAnchor.constraint(equalTo: win.topAnchor, constant: 20),
            ])
        }
        win.layoutIfNeeded()

        let dropTarget = try XCTUnwrap(p.dragIn as? DropTarget)
        let windowDrops = try XCTUnwrap(dropTarget.drops)
        let dropInteraction = UIDropInteraction(delegate: EmptyDropDelegate())
        let dragSession = FakeDropSession([customProvider("x-exact/landmark", "1")], at: center(try XCTUnwrap(initialMap[4]?.view)))
        defer { windowDrops.dropInteraction(dropInteraction, sessionDidEnd: dragSession) }

        // Remove the last row from BOTH explicit role="menu" popovers.
        p.apply(wireBatch([
            ["op": "children", "id": 10, "ids": []],
            ["op": "children", "id": 12, "ids": []],
        ]))
        XCTAssertFalse(customMenuPop.menuShaped, "empty role=\"menu\" is no longer menuShaped")
        XCTAssertFalse(nativeMenuPop.menuShaped, "empty role=\"menu\" is no longer menuShaped")
        XCTAssertTrue(p.menus.overlays[4] is MenuButton, "MenuHost.sync keeps the MenuButton overlay for empty role=\"menu\"")
        XCTAssertNotNil(p.menus.nativeMenus[5], "MenuHost.sync keeps the NativeButtonIOS menu for empty role=\"menu\"")

        let (emptyShape, emptyMap) = try projectHosted()
        for id in [UInt32(4), 5] {
            let node = try XCTUnwrap(p.views[id])
            let view = try XCTUnwrap(emptyMap[id]?.view)
            XCTAssertEqual(p.menus.hostedBarPresentation(of: node), .menu, "hosted presentation stays .menu when last row leaves (#\(id))")
            XCTAssertTrue(try XCTUnwrap(emptyShape.trailing.first { $0.id == id }).menu, "HeaderShape.Item.menu stays true (#\(id))")
            XCTAssertTrue(emptyMap[id]?.item.menuRepresentation is UIMenu, "overflow keeps UIMenu (#\(id))")
            let pt = center(view)
            dragSession.point = pt
            XCTAssertEqual(windowDrops.dropInteraction(dropInteraction, sessionDidUpdate: dragSession).operation, .copy)
            let spring = try XCTUnwrap(view.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertFalse(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: id, context: FakeSpringContext(point: pt), interaction: spring),
                           "empty role=\"menu\" hosted button must not be spring-eligible (#\(id))")
            p.navigationHost.barHosted.activateHostedSpringLoad(id: id, context: FakeSpringContext(point: pt), interaction: spring)
            XCTAssertFalse(p.menus.openHostedBarMenu(node), "openHostedBarMenu must refuse menu-owned hosted button (#\(id))")
        }
        XCTAssertFalse(p.menus.isOpen(customMenuPop), "custom empty menu never springs open as a painted popover")
        XCTAssertFalse(p.menus.isOpen(nativeMenuPop), "native empty menu never springs open as a painted popover")
        XCTAssertTrue(p.menus.agentOpen.isEmpty)

        // Plain popover hosted button still springs open via openFromBar.
        let cardView = try XCTUnwrap(emptyMap[6]?.view)
        let cardPt = center(cardView)
        dragSession.point = cardPt
        XCTAssertEqual(windowDrops.dropInteraction(dropInteraction, sessionDidUpdate: dragSession).operation, .copy)
        let cardSpring = try XCTUnwrap(cardView.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
        XCTAssertTrue(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: 6, context: FakeSpringContext(point: cardPt), interaction: cardSpring))
        p.navigationHost.barHosted.activateHostedSpringLoad(id: 6, context: FakeSpringContext(point: cardPt), interaction: cardSpring)
        XCTAssertTrue(p.menus.isOpen(cardPop), "plain popover hosted button springs open")
        p.menus.drop(cardPop.id)

        // Once the menu-owning control is dropped (non-menu content added to custom menu, or role="menu" cleared on native menu),
        // menu setup, spring eligibility, and activation all flip together to .popover.
        p.apply(wireBatch([
            ["op": "create", "id": 18, "kind": "input", "props": ["type": "text"]],
            ["op": "children", "id": 10, "ids": [18]],
            ["op": "props", "id": 12, "clear": ["accessibilityRole"]],
        ]))
        XCTAssertNil(p.menus.overlays[4] as? MenuButton)
        XCTAssertNil(p.menus.nativeMenus[5])
        let (flippedShape, flippedMap) = try projectHosted()
        for (btnId, pop) in [(UInt32(4), customMenuPop), (UInt32(5), nativeMenuPop)] {
            let node = try XCTUnwrap(p.views[btnId])
            let view = try XCTUnwrap(flippedMap[btnId]?.view)
            XCTAssertEqual(p.menus.hostedBarPresentation(of: node), .popover)
            XCTAssertFalse(try XCTUnwrap(flippedShape.trailing.first { $0.id == btnId }).menu)
            XCTAssertTrue(flippedMap[btnId]?.item.menuRepresentation is UIAction)
            let pt = center(view)
            dragSession.point = pt
            _ = windowDrops.dropInteraction(dropInteraction, sessionDidUpdate: dragSession)
            let spring = try XCTUnwrap(view.interactions.compactMap { $0 as? UISpringLoadedInteraction }.first)
            XCTAssertTrue(p.navigationHost.barHosted.shouldAllowHostedSpringLoad(id: btnId, context: FakeSpringContext(point: pt), interaction: spring))
            p.navigationHost.barHosted.activateHostedSpringLoad(id: btnId, context: FakeSpringContext(point: pt), interaction: spring)
            XCTAssertTrue(p.menus.isOpen(pop), "once no longer menu-owned, hosted button opens its popover (#\(btnId))")
            p.menus.drop(pop.id)
        }
    }

    func testShowPopoverWithInlineRunSourceAnchorsToRunFrameAndChecksEligibility() throws {
        guard let scene = UIApplication.shared.connectedScenes.first as? UIWindowScene else {
            throw missing("scene", "lifted popovers and confirmation alerts require a scene window")
        }
        let savedPaints = ExactEnv.agentPaints
        ExactEnv.agentPaints = false
        defer { ExactEnv.agentPaints = savedPaints }

        let session = ExactApp.shared.makeSession(label: "ios-inline-source")
        sessions.append(session)
        let p = session.presenter
        let host = UIViewController()
        let win = UIWindow(windowScene: scene)
        win.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        win.rootViewController = host
        win.makeKeyAndVisible()
        windows.append(win)
        host.view.addSubview(p.viewport)
        p.viewport.frame = host.view.bounds
        p.viewport.layoutIfNeeded()

        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "text"],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "tip", "popover": "auto"],
             "style": ["position_area": "bottom span-right"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Definition"]],
            ["op": "create", "id": 5, "kind": "view", "props": ["id": "confirm-tip", "popover": "auto", "accessibilityRole": "alertdialog"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"],
             "props": ["accessibilityLabel": "Inspect", "popovertarget": "confirm-tip", "popovertargetaction": "hide"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 1, "ids": [2, 3, 5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 40.0, "w": 360.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 100.0, "h": 32.0],
            ["op": "paragraph", "id": 2, "runs": [
                ["id": 10, "parent": 2, "paint": true, "props": ["text": "Leading prefix words "], "style": ["font_size": 16.0]],
                ["id": 11, "parent": 2, "paint": true, "props": ["text": "targetWord", "id": "word-run"], "style": ["font_size": 16.0]],
                ["id": 12, "parent": 2, "paint": true, "props": ["text": " inertWord", "id": "inert-run", "inert": "true"], "style": ["font_size": 16.0]],
                ["id": 13, "parent": 2, "paint": true, "props": ["text": " disabledWord", "id": "disabled-run", "disabled": "true"], "style": ["font_size": 16.0]],
            ]],
        ]))
        win.layoutIfNeeded()

        let paragraph = try XCTUnwrap(p.views[2])
        let pop = try XCTUnwrap(p.views[3])
        let run11 = try XCTUnwrap(p.inlineText(11))
        let runBounds = try XCTUnwrap(paragraph.inlineBounds(run11))
        XCTAssertGreaterThan(runBounds.minX, 60, "targetWord must sit well past the paragraph's leading edge")

        // Ordinary (non-anchor()) showPopover resolves inline-run id and anchors to the run's frame.
        XCTAssertEqual(p.popoverSource(named: "word-run")?.run, 11)
        p.menus.action("showPopover", ["tip", "word-run"])
        XCTAssertTrue(p.menus.isOpen(pop), "showPopover opens with an inline-run source")
        let entry = try XCTUnwrap(p.menus.agentOpen[pop.id])
        XCTAssertEqual(entry.run, 11)
        let popInParagraph = pop.convert(pop.bounds, to: paragraph)
        XCTAssertEqual(popInParagraph.minX, runBounds.minX, accuracy: 2.0,
                       "popover aligns with the inline run's x (\(runBounds.minX)), not the paragraph's 0")

        // togglePopover closes it cleanly.
        p.menus.action("togglePopover", ["tip", "word-run"])
        XCTAssertFalse(p.menus.isOpen(pop))

        // Inert or disabled inline runs are not eligible sources for non-anchor() popovers.
        p.menus.action("showPopover", ["tip", "inert-run"])
        XCTAssertFalse(p.menus.isOpen(pop), "inert inline run must not open non-anchor() popover")
        p.menus.action("showPopover", ["tip", "disabled-run"])
        XCTAssertFalse(p.menus.isOpen(pop), "disabled inline run must not open non-anchor() popover")

        // Popover-style confirmation (no cancel button -> UIAlertController .popover) anchors sourceRect to the inline run.
        p.menus.action("showPopover", ["confirm-tip", "word-run"])
        let owner = try XCTUnwrap(p.menus.confirmation, "confirmation opens from inline-run source")
        XCTAssertEqual(owner.run, 11)
        let presentation = try XCTUnwrap(owner.alert.popoverPresentationController)
        XCTAssertTrue(presentation.sourceView === paragraph)
        XCTAssertEqual(presentation.sourceRect.minX, runBounds.minX, accuracy: 1.0,
                       "confirmation popover sourceRect must match the inline run's frame")
        XCTAssertEqual(presentation.sourceRect.width, runBounds.width, accuracy: 1.0)
        p.menus.action("hidePopover", ["confirm-tip"])
    }
}

private final class EmptyDropDelegate: NSObject, UIDropInteractionDelegate {}

private final class FakeDropSession: NSObject, UIDropSession {
    var items: [UIDragItem]
    var point: CGPoint
    var progress: Progress = Progress()
    var allowsMoveOperation: Bool = false
    var isRestrictedToDraggingApplication: Bool = false
    var localDragSession: UIDragSession? = nil
    var progressIndicatorStyle: UIDropSessionProgressIndicatorStyle = .default

    init(_ providers: [NSItemProvider], at point: CGPoint) {
        self.items = providers.map(UIDragItem.init)
        self.point = point
    }

    func location(in view: UIView) -> CGPoint { view.convert(point, from: nil) }
    func hasItemsConforming(toTypeIdentifiers typeIdentifiers: [String]) -> Bool {
        items.contains { item in typeIdentifiers.contains { item.itemProvider.hasItemConformingToTypeIdentifier($0) } }
    }
    func canLoadObjects(ofClass aClass: NSItemProviderReading.Type) -> Bool {
        items.contains { $0.itemProvider.canLoadObject(ofClass: aClass) }
    }
    func loadObjects(ofClass aClass: NSItemProviderReading.Type, completion: @escaping ([NSItemProviderReading]) -> Void) -> Progress {
        completion([]); return Progress()
    }
}

private final class FakeSpringContext: NSObject, UISpringLoadedInteractionContext {
    var state: UISpringLoadedInteractionEffectState = .activated
    var targetView: UIView?
    var targetItem: Any?
    let point: CGPoint
    init(point: CGPoint) { self.point = point }
    func location(in view: UIView?) -> CGPoint {
        guard let view else { return point }
        return view.convert(point, from: nil)
    }
}
#endif
