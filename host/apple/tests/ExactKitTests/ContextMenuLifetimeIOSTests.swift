#if os(iOS)
import ObjectiveC
import UIKit
import XCTest
@testable import ExactKit

/// The lifted row's lifetime, on a bare presenter: batches while it is in the
/// preview, its source invalidated, an inert popover refusing the commit.
final class ContextMenuLifetimeIOSTests: XCTestCase {
    private var window: UIWindow!

    func testIdleAndCleanRowBatchesDoNotReadMountedLinkInteractions() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = Presenter()
        defer { p.reset() }
        let links = Array(20..<170)
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"], ["op": "create", "id": 2, "kind": "scroll"],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Before"]],
        ]
        ops += links.map { ["op": "create", "id": $0, "kind": "button", "props": ["href": "https://example.org"]] }
        ops += [["op": "children", "id": 1, "ids": [2] + links], ["op": "children", "id": 2, "ids": [3]], ["op": "roots", "ids": [1]]]
        p.apply(wireBatch(ops))
        p.apply(wireBatch([]))
        let interactions = links.compactMap { p.views[UInt32($0)]?.interactions.compactMap { $0 as? UIContextMenuInteraction }.first }
        XCTAssertEqual(interactions.count, 150)

        let getter = #selector(getter: UIContextMenuInteraction.view)
        let method = try XCTUnwrap(class_getInstanceMethod(UIContextMenuInteraction.self, getter))
        typealias ReadView = @convention(c) (UIContextMenuInteraction, Selector) -> UIView?
        let original = method_getImplementation(method)
        let readView = unsafeBitCast(original, to: ReadView.self)
        var reads = 0
        let count: @convention(block) (UIContextMenuInteraction) -> UIView? = { interaction in
            if interaction.delegate === p.menus.context { reads += 1 }
            return readView(interaction, getter)
        }
        let replacement = imp_implementationWithBlock(count)
        method_setImplementation(method, replacement)
        defer { method_setImplementation(method, original); imp_removeBlock(replacement) }
        XCTAssertNotNil(try XCTUnwrap(interactions.first).view)
        XCTAssertEqual(reads, 1, "the counter sees a read of an installed interaction")

        reads = 0
        let before = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(reads, 0, "the idle batch does not check link interactions")
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["text": "After"]]]))
        XCTAssertEqual(reads, 0, "the clean row fill does not check link interactions")
        XCTAssertEqual(p.menus.kept.syncCount, before)
    }

    private final class Commit: NSObject, UIContextMenuInteractionCommitAnimating {
        var preferredCommitStyle: UIContextMenuInteractionCommitStyle = .pop
        var previewViewController: UIViewController? { nil }
        func addAnimations(_ animations: @escaping () -> Void) { animations() }
        func addCompletion(_ completion: @escaping () -> Void) { completion() }
    }
    private final class Animation: NSObject, UIContextMenuInteractionAnimating {
        var previewViewController: UIViewController? { nil }
        var completions: [() -> Void] = []
        func addAnimations(_ animations: @escaping () -> Void) { animations() }
        func addCompletion(_ completion: @escaping () -> Void) { completions.append(completion) }
        func finish() { completions.forEach { $0() }; completions.removeAll() }
    }
    /// A source (1) naming popover 2, whose rows are a preview (3) and an item (4).
    private func presenter(kind: String = "button") -> Presenter {
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": kind, "handlers": ["press", "focus", "blur"], "props": ["contextPopover": "m"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["popover": "auto", "id": "m"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["contextPreview": "true"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Pin"]],
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3, 4]], ["op": "children", "id": 9, "ids": [1, 2]], ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 100.0, "w": 400.0, "h": 60.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 316.0, "h": 260.0],
            ["op": "frame", "id": 3, "x": 8.0, "y": 8.0, "w": 300.0, "h": 180.0],
            ["op": "frame", "id": 4, "x": 8.0, "y": 192.0, "w": 300.0, "h": 44.0],
        ]))
        return p
    }
    private final class LongPress: UILongPressGestureRecognizer {
        override var state: UIGestureRecognizer.State { get { .began } set {} }
    }

    func testContextPopoverInteractionFollowsThePresentationOwner() throws {
        let p = presenter(kind: "view")
        defer { p.menus.reset(); window.isHidden = true }
        let source = try XCTUnwrap(p.views[1]), popover = try XCTUnwrap(p.views[2])
        let interactions = source.interactions.compactMap { $0 as? UIContextMenuInteraction }
        XCTAssertEqual(interactions.count, ExactEnv.agentPaints ? 0 : 1,
                       "UIKit owns the interaction unless the agent paints the popover")
        if ExactEnv.agentPaints {
            XCTAssertTrue(p.menus.agentContext(source))
            XCTAssertTrue(p.menus.isOpen(popover), "the default agent path still opens its painted popover")
        } else {
            let interaction = try XCTUnwrap(interactions.first)
            let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
            XCTAssertNotNil(p.menus.context.menu(try XCTUnwrap(p.menus.context.open)))
            p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
            XCTAssertNil(p.menus.context.open)
        }
        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["contextPopover"]]]))
        XCTAssertTrue(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.isEmpty)
        XCTAssertNil(p.menus.context.open)
    }

    private final class ProjectedCell: UIView, GroupedMenuSurface {
        var menuSource: NodeView?
    }

    func testProjectedContextMenuFollowsThePresentationOwnerAndRetiresOnReuse() throws {
        let p = presenter(kind: "view")
        defer { p.menus.reset(); window.isHidden = true }
        let cell = ProjectedCell(frame: CGRect(x: 0, y: 200, width: 400, height: 60))
        p.viewport.addSubview(cell)
        cell.menuSource = try XCTUnwrap(p.views[1])
        p.menus.context.syncProjected(cell)
        let interactions = cell.interactions.compactMap { $0 as? UIContextMenuInteraction }
        XCTAssertEqual(interactions.count, ExactEnv.agentPaints ? 0 : 1)
        if !ExactEnv.agentPaints {
            let interaction = try XCTUnwrap(interactions.first)
            let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
            XCTAssertNotNil(p.menus.context.menu(try XCTUnwrap(p.menus.context.open)))
            p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
            XCTAssertNil(p.menus.context.open)
        }
        cell.menuSource = nil
        p.menus.context.syncProjected(cell)
        XCTAssertTrue(cell.interactions.isEmpty, "reuse removes the menu and its UIKit companions")
        XCTAssertNil(p.menus.context.open)
    }

    func testDisabledOnAContainerDoesNotSuppressItsContextMenu() throws {
        let p = presenter(kind: "view")
        defer { p.menus.reset(); window.isHidden = true }
        let source = try XCTUnwrap(p.views[1]), pop = try XCTUnwrap(p.views[2])
        source.handlers.insert("contextmenu")
        p.apply(wireBatch([
            ["op": "props", "id": 1, "set": ["disabled": "true"]],
            ["op": "props", "id": 9, "set": ["disabled": "true"]],
        ]))
        XCTAssertTrue(p.menus.eligible(source, contextMenu: true), "disabled on the source or a container ancestor means nothing")
        XCTAssertTrue(source.contextMenuSource === source)
        var heard: [UInt32] = []
        p.onClipboard = { id, kind, _ in if kind == 10 { heard.append(id) } }
        source.openContext(LongPress())
        XCTAssertEqual(heard, [1], "the recognized long press runs its context action")
        if ExactEnv.agentPaints {
            p.menus.reset()
            XCTAssertTrue(p.menus.agentContext(source))
            XCTAssertTrue(p.menus.isOpen(pop))
        } else {
            let (interaction, configuration, _) = try opened(p)
            XCTAssertEqual(heard, [1, 1], "the native interaction runs its context action too")
            p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        }
        p.menus.reset()
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["inert": "true"]]]))
        XCTAssertFalse(p.menus.eligible(source, contextMenu: true))
        XCTAssertNil(source.contextMenuSource)

        let button = presenter()
        defer { button.menus.reset(); window.isHidden = true }
        button.apply(wireBatch([["op": "props", "id": 1, "set": ["disabled": "true"]]]))
        XCTAssertFalse(button.menus.eligible(try XCTUnwrap(button.views[1]), contextMenu: true), "a form control stays disabled")
    }

    private func opened(_ p: Presenter) throws -> (UIContextMenuInteraction, UIContextMenuConfiguration, UIViewController) {
        let source = try XCTUnwrap(p.views[1])
        let interaction = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let configuration = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        let controller = try XCTUnwrap(p.menus.context.lift(try XCTUnwrap(p.menus.context.open)))
        XCTAssertTrue(p.menus.context.lift(try XCTUnwrap(p.menus.context.open)) === controller, "asked again, the same controller")
        return (interaction, configuration, controller)
    }

    func testContextMenuTransitionsEndWithUIKitsAnimations() throws {
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (interaction, configuration, _) = try opened(p)
        _ = try XCTUnwrap(p.menus.context.menu(try XCTUnwrap(p.menus.context.open)))
        let showing = Animation()
        p.menus.context.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: showing)
        XCTAssertTrue(p.menus.inTransition, "clock settle must wait for UIKit's presentation")
        showing.finish()
        XCTAssertFalse(p.menus.inTransition)
        XCTAssertNotNil(p.menus.observation())
        let hiding = Animation()
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: hiding)
        XCTAssertTrue(p.menus.inTransition, "the menu and its preview are still leaving")
        hiding.finish()
        XCTAssertFalse(p.menus.inTransition)
        XCTAssertNil(p.menus.observation())
    }

    func testCommandsCloseTheContextMenuAndReturnItsPreviewImmediately() throws {
        let p = presenter()
        defer { p.menus.reset() }
        let pop = try XCTUnwrap(p.views[2]), row = try XCTUnwrap(p.views[3])
        for command in ["hidePopover", "togglePopover"] {
            let (interaction, configuration, _) = try opened(p)
            p.menus.context.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: nil)
            XCTAssertTrue(p.menus.isOpen(pop))
            p.menus.action(command, ["m"])
            XCTAssertFalse(p.menus.isOpen(pop), command)
            XCTAssertTrue(pop.isHidden)
            XCTAssertTrue(row.superview === pop.container)
            p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        }
    }

    func testLiftedPreviewKeepsAuthoredARIAUnavailableAndRefreshesItsButton() throws {
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        p.buttonFace = { _ in var face = ButtonFace(); face.title = "Inside"; return face }
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "control", "props": ["type": "button"], "handlers": ["press"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 5, "x": 0, "y": 0, "w": 80, "h": 40],
            ["op": "children", "id": 3, "ids": [5]],
        ]))
        let (_, _, controller) = try opened(p)
        let preview = try XCTUnwrap(p.views[3]), child = try XCTUnwrap(p.views[5])
        XCTAssertTrue(preview.superview === controller.view)
        let button = try XCTUnwrap(p.controls.controls[5] as? UIButton)
        for disabled in [true, false, true] {
            p.apply(wireBatch([["op": "props", "id": 9, "set": ["accessibilityDisabled": String(disabled)]]]))
            XCTAssertEqual(child.ariaUnavailable, disabled)
            XCTAssertEqual(button.accessibilityTraits.contains(.notEnabled), disabled)
            XCTAssertTrue(button.isEnabled, "ARIA changes exposure, not input")
        }
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityDisabled": "false"]]]))
        XCTAssertFalse(child.ariaUnavailable, "the nearest explicit value wins")
        XCTAssertFalse(button.accessibilityTraits.contains(.notEnabled))
    }

    func testAnExitRetiresTheContextMenusLiftedPreview() throws {
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (_, _, controller) = try opened(p)
        let preview = try XCTUnwrap(p.views[3])
        XCTAssertTrue(preview.superview === controller.view)
        p.apply(wireBatch([["op": "exit", "id": 9], ["op": "roots", "ids": []]]))
        XCTAssertNil(p.views[3], "a lifted preview is an authored descendant of the leaving root")
        XCTAssertNil(p.menus.context.open)
        XCTAssertNil(preview.superview)
        XCTAssertTrue(controller.view.subviews.isEmpty)
        XCTAssertEqual(Set(try XCTUnwrap(p.leaving[9]).members.map(\.id)), [1, 2, 3, 4, 9])
        p.apply(wireBatch([["op": "destroy", "id": 9]]))
        XCTAssertNil(preview.presenter)
    }

    func testABatchWhileLiftedMovesTheRowsHomeAndItsSize() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let (interaction, configuration, controller) = try opened(p)
        let row = try XCTUnwrap(p.views[3]), pop = try XCTUnwrap(p.views[2])
        // A frame op at the same origin, a new height; a children op on the popover.
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 8.0, "y": 8.0, "w": 300.0, "h": 240.0], ["op": "children", "id": 2, "ids": [3, 4]]]))
        XCTAssertTrue(row.superview === controller.view, "a children op leaves it in the preview")
        XCTAssertEqual(row.frame, CGRect(x: 0, y: 0, width: 300, height: 240))
        XCTAssertEqual(controller.preferredContentSize, CGSize(width: 300, height: 240))
        // At the origin with the same size: the rect the preview already
        // shows it at, and still its new home.
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 300.0, "h": 240.0]]))
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        XCTAssertTrue(row.superview === pop.container)
        XCTAssertEqual(row.frame, CGRect(x: 0, y: 0, width: 300, height: 240), "home is the last frame the kernel gave it")
    }

    func testASourceThatStopsNamingThePopoverEndsTheMenuAndReturnsTheRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        defer { p.menus.reset() }
        let (interaction, configuration, _) = try opened(p)
        let source = try XCTUnwrap(p.views[1])
        XCTAssertTrue(source.becomeFirstResponder())
        p.menus.context.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: nil)
        XCTAssertTrue(p.menus.focus.suspended)
        let row = try XCTUnwrap(p.views[3]), pop = try XCTUnwrap(p.views[2])
        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["contextPopover"]]]))
        XCTAssertNil(p.menus.context.open)
        XCTAssertTrue(row.superview === pop.container, "back without waiting for willEnd")
        XCTAssertNil(interaction.view)
        XCTAssertFalse(p.menus.focus.suspended)
        XCTAssertTrue(source.isFirstResponder)
    }

    func testAConfigurationThatNeverShowsIsNoMenuAndADroppedRowStaysOut() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let source = try XCTUnwrap(p.views[1])
        let interaction = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        _ = try XCTUnwrap(p.menus.context.contextMenuInteraction(interaction, configurationForMenuAtLocation: .zero))
        XCTAssertNil(p.menus.observation(), "asked for, never shown (a tap): no menu is up")
        let (_, configuration, controller) = try opened(p)
        XCTAssertEqual(p.menus.observation()?["kind"] as? String, "contextmenu")
        // Its popover's children op drops the row, then another parent takes it.
        let row = try XCTUnwrap(p.views[3]), other = try XCTUnwrap(p.views[9])
        p.apply(wireBatch([["op": "children", "id": 2, "ids": [4]], ["op": "children", "id": 9, "ids": [1, 2, 3]]]))
        XCTAssertTrue(row.superview === controller.view, "still the preview's while the menu shows")
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        XCTAssertTrue(row.superview === other.container, "then where the kernel put it")
    }

    /// UIKit's type-to-select takes a focus that is not text and, with no
    /// hardware keyboard, raises the software keyboard over the menu: the
    /// focus is set aside while the menu shows, dispatching neither `blur`
    /// nor `focus` (MenuFocusIOS).
    func testTheFocusIsSetAsideQuietlyWhileTheMenuShows() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let source = try XCTUnwrap(p.views[1])
        XCTAssertTrue(source.becomeFirstResponder())
        var events: [String] = []
        p.onFocus = { _ in events.append("focus") }
        p.onBlur = { _ in events.append("blur") }
        let (interaction, configuration, _) = try opened(p)
        p.menus.context.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: nil)
        XCTAssertFalse(source.isFirstResponder, "set aside as the menu shows")
        p.menus.context.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        XCTAssertTrue(source.isFirstResponder, "and back when it has ended")
        XCTAssertEqual(events, [], "neither blur nor focus reaches the app")
    }

    private func showWebLinkMenu(_ p: Presenter) throws -> (NodeView, UIContextMenuInteraction, UIContextMenuConfiguration) {
        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["contextPopover"], "set": ["href": "https://example.com/detail"]]]))
        let source = try XCTUnwrap(p.views[1])
        let interaction = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let host = p.menus.context
        let configuration = try XCTUnwrap(host.contextMenuInteraction(interaction, configurationForMenuAtLocation: CGPoint(x: 20, y: 20)))
        XCTAssertEqual(host.open?.isLink, true)
        _ = try XCTUnwrap(host.menu(try XCTUnwrap(host.open)))
        XCTAssertTrue(source.becomeFirstResponder())
        host.contextMenuInteraction(interaction, willDisplayMenuFor: configuration, animator: nil)
        XCTAssertTrue(p.menus.focus.suspended)
        XCTAssertFalse(source.isFirstResponder)
        return (source, interaction, configuration)
    }

    func testAWebLinkMenuReturnsFocusWhenItsLinkBecomesAnInAppLink() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        XCTAssertNil(ExactEnv.appMetadata["ExactOrigin"], "the fixture has no declared origin")
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (source, interaction, _) = try showWebLinkMenu(p)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["href": "/detail"]]]))
        XCTAssertNil(p.menus.context.open)
        XCTAssertNil(interaction.view, "the in-app link has no interaction")
        XCTAssertFalse(p.menus.focus.suspended)
        XCTAssertTrue(source.isFirstResponder, "the link gets its focus back without willEndFor")
    }

    func testAWebLinkMenuReturnsFocusWhenAnAuthoredMenuReplacesIt() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (source, interaction, configuration) = try showWebLinkMenu(p)
        let host = p.menus.context
        p.apply(wireBatch([["op": "props", "id": 9, "set": ["contextPopover": "m"]]]))
        XCTAssertNil(host.open)
        XCTAssertNil(interaction.view)
        XCTAssertFalse(p.menus.focus.suspended)
        XCTAssertTrue(source.isFirstResponder)

        p.menus.focus.setAside()
        host.contextMenuInteraction(interaction, willEndFor: configuration, animator: nil)
        XCTAssertTrue(p.menus.focus.suspended, "a late dismissal leaves a later focus suspension alone")
    }

    func testAWebLinkMenuKeepsFocusAsideUntilDismissalEnds() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (source, interaction, configuration) = try showWebLinkMenu(p)
        let host = p.menus.context
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["href": "https://example.com/other"]]]))
        XCTAssertNil(host.open)
        XCTAssertTrue(interaction.view === source)
        XCTAssertTrue(p.menus.focus.suspended, "the interaction keeps focus aside during dismissal")
        let dismissal = Animation()
        host.contextMenuInteraction(interaction, willEndFor: configuration, animator: dismissal)
        XCTAssertFalse(source.isFirstResponder)
        dismissal.finish()
        XCTAssertFalse(p.menus.focus.suspended)
        XCTAssertTrue(source.isFirstResponder)
    }

    func testAPressThatClearsItsSourcesPopoverEndsTheMenuAndItsInteraction() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let (interaction, configuration, _) = try opened(p)
        let row = try XCTUnwrap(p.views[3]), pop = try XCTUnwrap(p.views[2]), source = try XCTUnwrap(p.views[1])
        p.onPress = { [weak p] _ in p?.apply(wireBatch([["op": "props", "id": 1, "clear": ["contextPopover"]]])) }
        let commit = Commit()
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: commit)
        XCTAssertEqual(commit.preferredCommitStyle, .dismiss)
        XCTAssertNil(p.menus.context.open)
        XCTAssertTrue(row.superview === pop.container, "the row back in its popover")
        XCTAssertTrue(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.isEmpty, "and the interaction gone with the popover's name")
    }

    /// A touch on a bar leaves a focused node blurred, as a touch on a page's
    /// chrome leaves an element on the web (`BarTouch`).
    func testABarsTouchBlursAFocusedNode() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let source = try XCTUnwrap(p.views[1])
        XCTAssertTrue(source.becomeFirstResponder())
        var events: [String] = []
        p.onBlur = { _ in events.append("blur") }
        p.menus.focus.setAside(untilTouch: true)
        XCTAssertFalse(source.isFirstResponder)
        XCTAssertEqual(events, ["blur"])
        XCTAssertFalse(p.menus.focus.untilNextTouch, "with no session view, nothing waits to return")
        // The bar's recognizer is installed once, and holds no touch.
        let bar = UINavigationBar(frame: CGRect(x: 0, y: 0, width: 400, height: 44))
        p.menus.focus.watch(bar)
        p.menus.focus.watch(bar)
        let touches = (bar.gestureRecognizers ?? []).filter { $0 is BarTouch }
        XCTAssertEqual(touches.count, 1)
        XCTAssertEqual(touches.first?.cancelsTouchesInView, false)
        XCTAssertEqual(touches.first?.delaysTouchesBegan, false)
        XCTAssertEqual((p.viewport.gestureRecognizers ?? []).filter { $0 is BarTouch }.count, 1, "and one on the viewport, carried into a presentation")
    }

    func testDisabledPopoverRefusesThePreviewPress() throws {
        try XCTSkipIf(ExactEnv.agentPaints, "the agent paints the popover")
        let p = presenter()
        defer { p.menus.reset(); window.isHidden = true }
        let (interaction, configuration, _) = try opened(p)
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["disabled": "true"]]]))
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: Commit())
        XCTAssertEqual(pressed, [], "a preview press keeps the raw disabled check on its authored ancestry")
    }

    func testAnInertPopoverRefusesTheCommit() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = presenter()
        let (interaction, configuration, _) = try opened(p)
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["inert": "true"], "clear": []]]))
        let commit = Commit()
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: commit)
        XCTAssertEqual(pressed, [], "inert where it is authored, though not in the preview's tree")
        XCTAssertEqual(commit.preferredCommitStyle, .dismiss)
        p.apply(wireBatch([["op": "props", "id": 2, "clear": ["inert"]], ["op": "style", "id": 3, "style": ["display": "none"]]]))
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: commit)
        XCTAssertEqual(pressed, [], "nor a row hidden where it is authored")
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["display": "block"]], ["op": "style", "id": 2, "style": ["display": "none"]]]))
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: commit)
        XCTAssertEqual(pressed, [], "nor a popover the author hid, rather than the host")
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["display": "block"]]]))
        p.menus.context.contextMenuInteraction(interaction, willPerformPreviewActionForMenuWith: configuration, animator: commit)
        XCTAssertEqual(pressed, [3])
        XCTAssertEqual(commit.preferredCommitStyle, .dismiss, "a press that stays")
        XCTAssertTrue(p.menus.context.contextMenuInteraction(interaction, configuration: configuration, dismissalPreviewForItemWithIdentifier: configuration.identifier)?.view === p.views[1],
                      "and returns to its source")
    }

    /// #3312: late `willDisplayMenuFor` and `willPerformPreviewActionForMenuWith` callbacks for a
    /// superseded configuration A must not fire toggles or follow links on the active configuration B.
    func testLateDisplayAndPreviewCommitCallbacksForSupersededConfigurationAreIgnored() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 800))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { p.menus.reset(); window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "popA"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["toggle"], "props": ["popover": "auto", "id": "popA"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Action A"]],
            ["op": "create", "id": 4, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "popB"]],
            ["op": "create", "id": 5, "kind": "view", "handlers": ["toggle"], "props": ["popover": "auto", "id": "popB"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Action B"]],
            ["op": "create", "id": 7, "kind": "button", "handlers": ["press"], "props": ["href": "https://example.com/b", "accessibilityLabel": "Link B"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 9, "ids": [1, 2, 4, 5, 7]],
            ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 800.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 60.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 44.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 120.0, "w": 200.0, "h": 44.0],
        ]))
        let srcA = try XCTUnwrap(p.views[1]), srcB = try XCTUnwrap(p.views[4]), linkB = try XCTUnwrap(p.views[7])
        let intA = try XCTUnwrap(srcA.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let intB = try XCTUnwrap(srcB.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let intLink = try XCTUnwrap(linkB.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)

        // 1. Open A then supersede with B; late willDisplayMenuFor(A) must not toggle B's popover.
        let cfgA = try XCTUnwrap(p.menus.context.contextMenuInteraction(intA, configurationForMenuAtLocation: .zero))
        let cfgB = try XCTUnwrap(p.menus.context.contextMenuInteraction(intB, configurationForMenuAtLocation: .zero))
        var toggles: [(UInt32, String)] = []
        p.onClipboard = { id, kind, detail in if kind == 50 { toggles.append((id, detail)) } }
        p.menus.context.contextMenuInteraction(intA, willDisplayMenuFor: cfgA, animator: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        XCTAssertEqual(p.menus.context.open?.toggled, false, "late display for cfgA must not mark cfgB toggled")
        XCTAssertTrue(toggles.isEmpty, "late display for cfgA must not fire popover toggle for popB: \(toggles)")
        p.menus.context.contextMenuInteraction(intB, willDisplayMenuFor: cfgB, animator: nil)
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        XCTAssertEqual(p.menus.context.open?.toggled, true)
        XCTAssertEqual(toggles.map(\.0), [5])
        XCTAssertEqual(toggles.map(\.1), ["closed,open"])

        // 2. Open link B; late willPerformPreviewActionForMenuWith(cfgA) must not follow link B.
        let cfgLink = try XCTUnwrap(p.menus.context.contextMenuInteraction(intLink, configurationForMenuAtLocation: .zero))
        XCTAssertEqual(p.menus.context.open?.isLink, true)
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.menus.context.contextMenuInteraction(intA, willPerformPreviewActionForMenuWith: cfgA, animator: Commit())
        XCTAssertEqual(pressed, [], "late preview commit for cfgA must not follow link B")
        p.menus.context.contextMenuInteraction(intLink, willPerformPreviewActionForMenuWith: cfgLink, animator: Commit())
        XCTAssertEqual(pressed, [7], "matching preview commit for cfgLink follows link B")
    }
}
#endif
