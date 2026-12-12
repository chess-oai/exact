#if os(iOS)
import UIKit
import XCTest
@testable import ExactDialogs
@testable import ExactGroupedLists
@testable import ExactKit

/// Regression tests for native UIKit hierarchy mutations between idle empty batches (#3189).
final class MenuEmptyBatchIOSTests: XCTestCase {
    private func hostedPresenter(width: CGFloat = 390, height: CGFloat = 844) -> (Presenter, UIWindow, UIViewController) {
        let p = Presenter(), host = UIViewController()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: width, height: height))
        window.rootViewController = host
        window.makeKeyAndVisible()
        host.view.addSubview(p.viewport)
        p.viewport.frame = window.bounds
        return (p, window, host)
    }

    private func labelButton(_ id: Int, textID: Int, _ label: String, props: [String: Any], handlers: [String] = []) -> [[String: Any]] {
        [
            ["op": "create", "id": id, "kind": "button", "props": props, "handlers": handlers],
            ["op": "create", "id": textID, "kind": "text", "props": ["text": label]],
            ["op": "children", "id": id, "ids": [textID]],
        ]
    }

    private func menuOverlay(in p: Presenter, buttonID: UInt32) -> MenuButton? {
        p.views[buttonID]?.subviews.compactMap { $0 as? MenuButton }.first
    }

    private func settleToIdle(_ actual: Presenter, _ oracle: Presenter, file: StaticString = #filePath, line: UInt = #line) {
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([]))
        oracle.menus.sync()
        oracle.menus.updateKeptMenu()
        let settled = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settled, "idle empty batch must skip MenuHost.sync", file: file, line: line)
    }

    /// Switching an existing arrangement from horizontal split to overlay
    /// reattaches its secondary pane without a batch op; the next empty batch must
    /// reconcile menus so a visible menu button under `aria-disabled="true"` gets `.notEnabled`.
    func testSwitchingArrangementFromHorizontalSplitToOverlayReconcilesMenuEnabledTrait() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }

        let (actual, windowA, _) = hostedPresenter(width: 390, height: 844)
        let (oracle, windowO, _) = hostedPresenter(width: 390, height: 844)
        defer {
            actual.reset(); oracle.reset()
            windowA.isHidden = true; windowO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": ["accessibilityDisabled": "true"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["hatch": "arrangement-switch"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(5, textID: 6, "Actions", props: ["popovertarget": "menu"])
          + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 390.0, "h": 422.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 422.0, "w": 390.0, "h": 422.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))

        let controllerA = UIArrangementViewController()
        let controllerO = UIArrangementViewController()
        controllerA.updateArrangement(.split.axes(.horizontal), animated: false)
        controllerO.updateArrangement(.split.axes(.horizontal), animated: false)
        XCTAssertTrue(actual.arrangements.set(2, controller: controllerA))
        XCTAssertTrue(oracle.arrangements.set(2, controller: controllerO))
        windowA.layoutIfNeeded(); controllerA.view.layoutIfNeeded()
        windowO.layoutIfNeeded(); controllerO.view.layoutIfNeeded()

        settleToIdle(actual, oracle)
        let secondaryA = try XCTUnwrap(controllerA.viewController(for: .secondary))
        let secondaryO = try XCTUnwrap(controllerO.viewController(for: .secondary))
        XCTAssertNil(secondaryA.viewIfLoaded?.window, "horizontal split on phone width keeps secondary pane detached")
        XCTAssertFalse(try XCTUnwrap(menuOverlay(in: actual, buttonID: 5)).accessibilityTraits.contains(.notEnabled))

        // Switch the same controller from horizontal split to overlay, reattaching secondary.
        controllerA.updateArrangement(.overlay, animated: false)
        controllerO.updateArrangement(.overlay, animated: false)
        windowA.layoutIfNeeded(); controllerA.view.layoutIfNeeded()
        windowO.layoutIfNeeded(); controllerO.view.layoutIfNeeded()
        XCTAssertNotNil(secondaryA.viewIfLoaded?.window, "overlay attaches secondary pane into the window")
        XCTAssertNotNil(secondaryO.viewIfLoaded?.window)

        let beforeSwitchBatch = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([]))
        oracle.menus.sync()
        oracle.menus.updateKeptMenu()

        XCTAssertEqual(actual.menus.kept.syncCount, beforeSwitchBatch + 1, "empty batch after arrangement switch must reconcile menus")
        let overlayA = try XCTUnwrap(menuOverlay(in: actual, buttonID: 5))
        let overlayO = try XCTUnwrap(menuOverlay(in: oracle, buttonID: 5))
        XCTAssertTrue(overlayA.accessibilityTraits.contains(.notEnabled), "reattached menu button under aria-disabled must have .notEnabled")
        XCTAssertEqual(overlayA.accessibilityTraits, overlayO.accessibilityTraits)

        let settled = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settled, "subsequent idle empty batch after arrangement switch must skip")

        // Also verify detaching and reattaching a pane explicitly on the same controller.
        controllerA.setViewController(nil, for: .secondary)
        controllerO.setViewController(nil, for: .secondary)
        controllerA.view.layoutIfNeeded(); controllerO.view.layoutIfNeeded()
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(overlayA.accessibilityTraits, overlayO.accessibilityTraits)
        XCTAssertFalse(overlayA.accessibilityTraits.contains(.notEnabled))

        let settledDetached = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settledDetached, "idle empty batch while pane stays detached skips")

        controllerA.setViewController(secondaryA, for: .secondary)
        controllerO.setViewController(secondaryO, for: .secondary)
        controllerA.view.layoutIfNeeded(); controllerO.view.layoutIfNeeded()
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertTrue(overlayA.accessibilityTraits.contains(.notEnabled), "re-added pane restores .notEnabled on empty batch")
        XCTAssertEqual(overlayA.accessibilityTraits, overlayO.accessibilityTraits)
    }

    /// Offscreen (no window) pane detach/reattach still marks menus owed through
    /// `ArrangementPaneController.didMove(toParent:)` and `MeasuredPaneView.didMoveToSuperview()`.
    func testOffscreenArrangementPaneReattachReconcilesMenuEnabledTrait() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }

        let actual = Presenter(), oracle = Presenter()
        let hostA = UIViewController(), hostO = UIViewController()
        hostA.view.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        hostO.view.frame = CGRect(x: 0, y: 0, width: 390, height: 844)
        hostA.view.addSubview(actual.viewport); actual.viewport.frame = hostA.view.bounds
        hostO.view.addSubview(oracle.viewport); oracle.viewport.frame = hostO.view.bounds
        defer { actual.reset(); oracle.reset() }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "props": ["accessibilityDisabled": "true"]],
            ["op": "create", "id": 2, "kind": "view", "props": ["hatch": "arrangement-offscreen"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(5, textID: 6, "Actions", props: ["popovertarget": "menu"])
          + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 2, "ids": [3, 4]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))

        let controllerA = UIArrangementViewController(), controllerO = UIArrangementViewController()
        controllerA.updateArrangement(.overlay, animated: false)
        controllerO.updateArrangement(.overlay, animated: false)
        XCTAssertTrue(actual.arrangements.set(2, controller: controllerA))
        XCTAssertTrue(oracle.arrangements.set(2, controller: controllerO))
        let secondaryA = try XCTUnwrap(controllerA.viewController(for: .secondary))
        let secondaryO = try XCTUnwrap(controllerO.viewController(for: .secondary))
        XCTAssertNil(actual.viewport.window, "fixture stays offscreen without a window")

        // Detach secondary pane offscreen, settle to idle, then reattach.
        controllerA.setViewController(nil, for: .secondary)
        controllerO.setViewController(nil, for: .secondary)
        settleToIdle(actual, oracle)
        let overlayA = try XCTUnwrap(menuOverlay(in: actual, buttonID: 5))
        let overlayO = try XCTUnwrap(menuOverlay(in: oracle, buttonID: 5))
        XCTAssertFalse(overlayA.accessibilityTraits.contains(.notEnabled))

        controllerA.setViewController(secondaryA, for: .secondary)
        controllerO.setViewController(secondaryO, for: .secondary)
        controllerA.view.layoutIfNeeded(); controllerO.view.layoutIfNeeded()
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(overlayA.accessibilityTraits, overlayO.accessibilityTraits, "offscreen arrangement matches oracle before entering a window")

        // Mounting the host into a window lets UIKit attach the re-added pane without a batch op.
        let windowA = UIWindow(frame: hostA.view.bounds), windowO = UIWindow(frame: hostO.view.bounds)
        windowA.rootViewController = hostA; windowA.makeKeyAndVisible()
        windowO.rootViewController = hostO; windowO.makeKeyAndVisible()
        defer { windowA.isHidden = true; windowO.isHidden = true }
        windowA.layoutIfNeeded(); controllerA.view.layoutIfNeeded()
        windowO.layoutIfNeeded(); controllerO.view.layoutIfNeeded()

        let before = actual.menus.kept.syncCount
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(actual.menus.kept.syncCount, before + 1)
        XCTAssertTrue(overlayA.accessibilityTraits.contains(.notEnabled))
        XCTAssertEqual(overlayA.accessibilityTraits, overlayO.accessibilityTraits)

        let settled = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settled)
    }

    /// Opening a content popover under an `aria-labelledby` parent, running
    /// `mountsChanged()` while lifted, then closing the popover before another batch
    /// must restore the menu button's label on the next empty batch.
    func testClosingContentPopoverAfterMountsChangedRestoresAriaLabelledByOnEmptyBatch() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }

        let (actual, windowA, _) = hostedPresenter()
        let (oracle, windowO, _) = hostedPresenter()
        defer {
            actual.reset(); oracle.reset()
            windowA.isHidden = true; windowO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "lbl-host"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "float-pop", "popover": "auto"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Float"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["popovertarget": "menu", "accessibilityLabelledBy": "lbl-host"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 5, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))
        settleToIdle(actual, oracle)

        let overlayA = try XCTUnwrap(menuOverlay(in: actual, buttonID: 5))
        let overlayO = try XCTUnwrap(menuOverlay(in: oracle, buttonID: 5))
        XCTAssertEqual(overlayA.accessibilityLabel, "Float")

        // Open content popover (lifts it out of its parent), run mountsChanged() while lifted,
        // then close it before any batch runs.
        for p in [actual, oracle] {
            let pop = try XCTUnwrap(p.views[3])
            p.menus.agentShow(pop, named: "float-pop", from: nil)
            p.mountsChanged()
        }
        XCTAssertEqual(overlayA.accessibilityLabel ?? "", "", "lifted popover leaves parent label empty during mountsChanged()")

        for p in [actual, oracle] {
            p.menus.drop(3)
        }

        let beforeCloseBatch = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        oracle.apply(wireBatch([]))
        oracle.menus.sync()
        oracle.menus.updateKeptMenu()

        XCTAssertEqual(actual.menus.kept.syncCount, beforeCloseBatch + 1, "empty batch after popover close must reconcile menus")
        XCTAssertEqual(overlayA.accessibilityLabel, "Float", "returning content popover restores aria-labelledby name")
        XCTAssertEqual(overlayA.accessibilityLabel, overlayO.accessibilityLabel)

        let settled = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settled, "subsequent idle empty batch after popover close must skip")
    }

    /// Reparenting a `NodeView` outside a batch (such as dialog sheets, search results,
    /// bar readouts, or panel siblings) reconciles menus on the next empty batch and
    /// skips again on the following idle batch.
    func testNativeViewReparentingBetweenBatchesReconcilesMenusOnNextEmptyBatch() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }

        let (actual, windowA, _) = hostedPresenter()
        let (oracle, windowO, _) = hostedPresenter()
        defer {
            actual.reset(); oracle.reset()
            windowA.isHidden = true; windowO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "lbl-box"]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Moved"]],
            ["op": "create", "id": 4, "kind": "button", "props": ["popovertarget": "menu", "accessibilityLabelledBy": "lbl-box"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 4, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 4, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))
        settleToIdle(actual, oracle)

        let overlayA = try XCTUnwrap(menuOverlay(in: actual, buttonID: 4))
        let overlayO = try XCTUnwrap(menuOverlay(in: oracle, buttonID: 4))
        XCTAssertEqual(overlayA.accessibilityLabel, "Moved")

        let standA = UIView(), standO = UIView()
        windowA.addSubview(standA); windowO.addSubview(standO)
        defer { standA.removeFromSuperview(); standO.removeFromSuperview() }

        // Lift node out of its parent into a native stand (as tab accessory, bar readout, search results, or dialog sheet does).
        standA.addSubview(try XCTUnwrap(actual.views[3]))
        standO.addSubview(try XCTUnwrap(oracle.views[3]))
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(overlayA.accessibilityLabel ?? "", "")
        XCTAssertEqual(overlayA.accessibilityLabel, overlayO.accessibilityLabel)

        let settledLifted = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settledLifted, "idle batch while lifted skips")

        // Return node back to its parent.
        try XCTUnwrap(actual.views[2]).container.addSubview(try XCTUnwrap(actual.views[3]))
        try XCTUnwrap(oracle.views[2]).container.addSubview(try XCTUnwrap(oracle.views[3]))
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(overlayA.accessibilityLabel, "Moved")
        XCTAssertEqual(overlayA.accessibilityLabel, overlayO.accessibilityLabel)

        let settledReturned = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settledReturned, "idle batch after return skips")
    }

    /// Closing a dialog sheet after a direct `mountsChanged()` pass returns the dialog
    /// node to its `aria-labelledby` parent; the next empty batch restores the button name.
    func testClosingDialogSheetAfterMountsChangedRestoresAriaLabelledByOnEmptyBatch() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        ExactDialogs.install()

        let (actual, windowA, _) = hostedPresenter()
        let (oracle, windowO, _) = hostedPresenter()
        defer {
            actual.reset(); oracle.reset()
            windowA.isHidden = true; windowO.isHidden = true
        }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "dlg-host"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["semanticTag": "dialog", "id": "sheet-dlg"]],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "SheetTitle"]],
            ["op": "create", "id": 6, "kind": "input", "props": ["type": "text"]],
            ["op": "create", "id": 5, "kind": "button", "props": ["popovertarget": "menu", "accessibilityLabelledBy": "dlg-host"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 3, "ids": [4, 6]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 5, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 320.0, "h": 240.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        actual.apply(wireBatch(ops))
        oracle.apply(wireBatch(ops))
        settleToIdle(actual, oracle)

        let overlayA = try XCTUnwrap(menuOverlay(in: actual, buttonID: 5))
        let overlayO = try XCTUnwrap(menuOverlay(in: oracle, buttonID: 5))
        XCTAssertEqual(overlayA.accessibilityLabel, "SheetTitle")

        for p in [actual, oracle] {
            p.dialogCommand("showModal", "sheet-dlg")
            p.mountsChanged()
        }
        XCTAssertTrue(actual.dialogs.isOpen(try XCTUnwrap(actual.views[3])))
        XCTAssertEqual(overlayA.accessibilityLabel ?? "", "")

        for p in [actual, oracle] {
            p.dialogCommand("close", "sheet-dlg")
        }
        waitFor("dialog sheets close") {
            !actual.dialogs.isOpen(actual.views[3]!) && !oracle.dialogs.isOpen(oracle.views[3]!)
        }

        let before = actual.menus.kept.syncCount
        actual.apply(wireBatch([])); oracle.apply(wireBatch([])); oracle.menus.sync()
        XCTAssertEqual(actual.menus.kept.syncCount, before + 1)
        XCTAssertEqual(overlayA.accessibilityLabel, "SheetTitle")
        XCTAssertEqual(overlayA.accessibilityLabel, overlayO.accessibilityLabel)

        let settled = actual.menus.kept.syncCount
        actual.apply(wireBatch([]))
        XCTAssertEqual(actual.menus.kept.syncCount, settled)
    }

    /// Cancelling a native pull-down configuration before display (`hidePopover` or
    /// retargeting `popovertarget`) keeps the button ineligible for pooling without
    /// disabling empty-batch menu skipping (#3189, #3312).
    func testCancelledPreDisplayNativePullDownSettlesEmptyBatchSkipping() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }

        let (p, window, _) = hostedPresenter()
        defer {
            p.reset()
            window.isHidden = true
        }
        p.buttonFace = { _ in var f = ButtonFace(); f.title = "Actions"; return f }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "handlers": ["press"],
             "props": ["type": "button", "accessibilityLabel": "First", "popovertarget": "menu-a"],
             "style": ["appearance": "auto"]],
            ["op": "create", "id": 3, "kind": "control", "handlers": ["press"],
             "props": ["type": "button", "accessibilityLabel": "Second", "popovertarget": "menu-a"],
             "style": ["appearance": "auto"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu-a", "popover": "auto", "accessibilityRole": "menu"]],
            ["op": "create", "id": 20, "kind": "view", "props": ["id": "menu-b", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu-a", "popovertargetaction": "hide"], handlers: ["press"])
          + labelButton(21, textID: 22, "Share", props: ["popovertarget": "menu-b", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "children", "id": 1, "ids": [2, 3, 10, 20]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
            ["op": "frame", "id": 3, "x": 16.0, "y": 72.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))

        let nativeA = try XCTUnwrap(p.controls.controls[2] as? NativeButtonIOS)
        let nativeB = try XCTUnwrap(p.controls.controls[3] as? NativeButtonIOS)
        let nodeA = try XCTUnwrap(p.views[2])
        let nodeB = try XCTUnwrap(p.views[3])
        let ixA = try XCTUnwrap(nativeA.contextMenuInteraction)
        let ixB = try XCTUnwrap(nativeB.contextMenuInteraction)

        p.apply(wireBatch([]))
        let initialSettled = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, initialSettled, "idle native pull-downs skip empty batches")

        // 1. Pre-display configuration kept in flight must continue running empty-batch menu sync.
        _ = try XCTUnwrap(nativeA.contextMenuInteraction(ixA, configurationForMenuAtLocation: .zero))
        XCTAssertTrue(nativeA.isPresentingMenu)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["testId": "pending"]]]))
        let beforePendingEmpty = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, beforePendingEmpty + 1)
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, beforePendingEmpty + 2, "active pre-display configuration keeps menu sync owed")

        // Cancelling before display via hidePopover leaves the button unpoolable, while empty batches settle again.
        p.menus.action("hidePopover", ["menu-a"])
        XCTAssertFalse(nativeA.isPresentingMenu)
        XCTAssertFalse(nativeA.menuAtRest, "abandoned native pull-down stays ineligible for pooling")
        XCTAssertFalse(p.controls.parks(nodeA))

        p.apply(wireBatch([["op": "props", "id": 1, "set": ["testId": "after-hide"]]]))
        p.apply(wireBatch([]))
        let afterHide = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, afterHide, "second empty batch after hidePopover skips MenuHost.sync")

        // 2. Retargeting popovertarget before display likewise leaves the button unpoolable without breaking empty-batch skipping.
        _ = try XCTUnwrap(nativeB.contextMenuInteraction(ixB, configurationForMenuAtLocation: .zero))
        XCTAssertTrue(nativeB.isPresentingMenu)
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["popovertarget": "menu-b"]]]))
        XCTAssertFalse(nativeB.isPresentingMenu)
        XCTAssertFalse(nativeB.menuAtRest, "retargeted pre-display native pull-down stays ineligible for pooling")
        XCTAssertFalse(p.controls.parks(nodeB))

        p.apply(wireBatch([]))
        let afterRetarget = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, afterRetarget, "second empty batch after retarget skips MenuHost.sync")
    }

    /// A grouped section carrying its custom row into a collection cell still supplies that row's text
    /// when referenced by a menu button's `aria-labelledby`, across a full menu sync and empty batches.
    func testGroupedSectionKeepsCarriedRowsTextWhenLabelingAMenuButton() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        ExactGroupedLists.install()
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }
        let host = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        host.model = { id in
            guard id == 2 else { return nil }
            return GroupedListModel(style: "inset-grouped", sections: [
                .init(view: 3, header: nil, footer: nil, rows: [
                    .init(view: 5, custom: true, pressable: true),
                ]),
            ])
        }
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "list", "props": ["listStyle": "inset-grouped"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "view", "props": ["id": "sec", "semanticTag": "section"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Carried Row"]],
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "menu", "accessibilityLabelledBy": "sec"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 7, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 240.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 320.0, "h": 50.0],
            ["op": "frame", "id": 7, "x": 16.0, "y": 260.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))
        let list = try XCTUnwrap(host.lists[2])
        list.collection.layoutIfNeeded()
        let carriedRow = try XCTUnwrap(p.views[5])
        XCTAssertTrue(host.cell(carrying: carriedRow) != nil, "UIKit carries the custom row into a collection cell")
        p.menus.sync()
        let overlay = try XCTUnwrap(menuOverlay(in: p, buttonID: 7))
        XCTAssertEqual(overlay.accessibilityLabel, "Carried Row", "section keeps its carried row's text")
        p.apply(wireBatch([]))
        XCTAssertEqual(overlay.accessibilityLabel, "Carried Row", "empty batch preserves the label")
    }

    /// An arrangement's authored box still supplies its panes' text when referenced by a menu button's
    /// `aria-labelledby` while UIKit holds those panes in its pane controllers.
    func testArrangementBoxKeepsPanesTextWhenLabelingAMenuButton() throws {
        guard #available(iOS 27.1, *) else { throw XCTSkip("arrangements require iOS 27.1") }
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["id": "arr-box", "hatch": "arr-label"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "Primary"]],
            ["op": "create", "id": 5, "kind": "view"],
            ["op": "create", "id": 6, "kind": "text", "props": ["text": "Secondary"]],
            ["op": "create", "id": 7, "kind": "button", "props": ["popovertarget": "menu", "accessibilityLabelledBy": "arr-box"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 2, "ids": [3, 5]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 7, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
            ["op": "frame", "id": 7, "x": 16.0, "y": 420.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))
        let controller = UIArrangementViewController()
        controller.updateArrangement(.overlay, animated: false)
        XCTAssertTrue(p.arrangements.set(2, controller: controller))
        window.layoutIfNeeded(); controller.view.layoutIfNeeded()
        p.menus.sync()
        let overlay = try XCTUnwrap(menuOverlay(in: p, buttonID: 7))
        XCTAssertEqual(overlay.accessibilityLabel, "Primary Secondary", "arrangement box keeps its panes' text")
        p.apply(wireBatch([]))
        XCTAssertEqual(overlay.accessibilityLabel, "Primary Secondary", "empty batch preserves the label")
    }

    /// A parked context-menu row sitting idle in `ContextMenuHost.parkedViews` must not force
    /// `MenuHost.sync()` on every empty batch; lending it back via `taken(_:)` marks menus owed once.
    func testParkedContextMenuRowSkipsEmptyBatchesUntilTaken() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "ctx"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "ctx", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "ctx", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 16.0, "w": 200.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))
        let row = try XCTUnwrap(p.views[2])
        p.menus.context.parked(row)

        p.apply(wireBatch([]))
        let settled = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, settled, "idle parked context-menu row must skip empty batches")

        // Lending the parked view back to a live node marks menus owed for one sync, then settles.
        p.menus.context.taken(row)
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, settled + 1, "taken parked view reconciles menus on next empty batch")
        let afterTake = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, afterTake, "subsequent idle batch skips again")
    }

    /// Abandoning an unshown context-menu configuration/preview controller cleans up independently
    /// without keeping empty batches syncing or clearing an unrelated visible pull-down's `KeptMenu`.
    func testAbandonedContextMenuConfigurationReapsWithoutClearingPullDownKeptMenu() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["contextmenu"],
             "props": ["popovertarget": "menu", "contextPopover": "menu", "accessibilityLabel": "Both"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "menu", "popover": "auto", "accessibilityRole": "menu", "keepsMenuPresented": "true"]],
            // Item under keepsMenuPresented without popovertargetaction="hide" keeps menu presented (`keeps = true`).
        ] + labelButton(11, textID: 12, "Pin", props: ["accessibilityRole": "menuitemcheckbox", "accessibilityChecked": "false"], handlers: ["press"]) + [
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 16.0, "y": 16.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))

        let opener = try XCTUnwrap(p.views[2])
        let pop = try XCTUnwrap(p.views[10])
        let pullButton = try XCTUnwrap(menuOverlay(in: p, buttonID: 2))
        let pullInteraction = try XCTUnwrap(pullButton.contextMenuInteraction)
        let ctxInteraction = try XCTUnwrap(opener.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)

        // 1. Open the pull-down so KeptMenu holds its `.button` presentation with `keeps == true`.
        let pullCfg = try XCTUnwrap(pullButton.contextMenuInteraction(pullInteraction, configurationForMenuAtLocation: .zero))
        _ = p.menus.items(of: pop, opener: opener, presentation: pullButton.activePresentation)
        XCTAssertTrue(p.menus.kept.keeps, "pull-down records keepsMenuPresented under its own presentation token")

        // 2. Ask for a context-menu configuration on the same button & popover, then abandon it without willDisplay/willEnd.
        autoreleasepool {
            let abandoned = p.menus.context.contextMenuInteraction(ctxInteraction, configurationForMenuAtLocation: .zero)
            XCTAssertNotNil(abandoned)
            XCTAssertNotNil(p.menus.context.open)
        }
        // Once UIKit releases the unshown configuration (no preview controller either), context.open reaps cleanly.
        p.apply(wireBatch([]))
        XCTAssertNil(p.menus.context.open, "abandoned unshown context configuration must be reaped")
        XCTAssertTrue(p.menus.kept.keeps, "reaping an abandoned context menu must not clear the pull-down's KeptMenu")

        // 3. Competing context-menu open + dismissal on the same button & popover also leaves pull-down's KeptMenu intact.
        let competing = try XCTUnwrap(p.menus.context.contextMenuInteraction(ctxInteraction, configurationForMenuAtLocation: .zero))
        p.menus.context.contextMenuInteraction(ctxInteraction, willEndFor: competing, animator: nil)
        XCTAssertNil(p.menus.context.open)
        XCTAssertTrue(p.menus.kept.keeps, "competing context dismissal must not clear the pull-down's KeptMenu")

        // 4. Closing the pull-down itself clears its KeptMenu entry and stops empty-batch menu syncing.
        pullButton.contextMenuInteraction(pullInteraction, willEndFor: pullCfg, animator: nil)
        XCTAssertFalse(p.menus.kept.keeps, "closing the pull-down clears its own KeptMenu entry")

        p.apply(wireBatch([]))
        let settled = p.menus.kept.syncCount
        p.apply(wireBatch([]))
        XCTAssertEqual(p.menus.kept.syncCount, settled, "empty batches skip MenuHost.sync after pull-down closes")
    }

    /// `ContextMenuHost.detach` cleans up recorded companion interactions even when
    /// `interaction.view` is already nil, and `syncMounts` replaces nil-view mount entries.
    func testContextMenuDetachCleansCompanionsWithNilViewAndSyncMountsReplacesDetachedEntry() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }

        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view", "handlers": ["contextmenu"], "props": ["contextPopover": "ctx"]],
            ["op": "create", "id": 2, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "ctx", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "ctx", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 400.0],
        ]
        p.apply(wireBatch(ops))

        let source = try XCTUnwrap(p.views[1])
        let route = try XCTUnwrap(p.views[2])
        let interaction = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)

        // Install a mount relay interaction for `route` under ancestor `source`.
        let mountView = PresentationMount(frame: CGRect(x: 0, y: 0, width: 320, height: 240))
        window.addSubview(mountView)
        p.menus.context.syncMountList([(mountView, route)], presenter: p, sources: [source])
        let mount = try XCTUnwrap(p.menus.context.mountInteractions[ObjectIdentifier(mountView)])
        XCTAssertTrue(mount.view === mountView)

        // Remove `interaction` directly so `interaction.view == nil`, then detach:
        // recorded companion interactions must still be removed using the retained weak view reference.
        source.removeInteraction(interaction)
        XCTAssertNil(interaction.view)
        XCTAssertFalse(source.interactions.isEmpty, "UIKit leaves a companion interaction after removing only UIContextMenuInteraction")
        p.menus.context.detach(interaction)
        XCTAssertTrue(source.interactions.isEmpty, "detach must clean up companion interactions even when interaction.view is nil")

        // Detach the mount interaction directly so `mount.view == nil`; syncMountList must replace it and clear its companions.
        let staleCompanions = mountView.interactions.filter { $0 !== mount }
        XCTAssertFalse(staleCompanions.isEmpty)
        mountView.removeInteraction(mount)
        XCTAssertNil(mount.view)
        p.menus.context.syncMountList([(mountView, route)], presenter: p, sources: [source])
        let replaced = try XCTUnwrap(p.menus.context.mountInteractions[ObjectIdentifier(mountView)])
        XCTAssertTrue(replaced !== mount, "syncMounts must replace nil-view mountInteractions entry")
        XCTAssertTrue(replaced.view === mountView, "replacement mount interaction must be attached to mountView")
        let remainingStale = mountView.interactions.filter { current in staleCompanions.contains { $0 === current } }
        XCTAssertTrue(remainingStale.isEmpty, "syncMounts must clean up stale mount companion interactions before replacing")
    }

    /// A link inside a carried grouped row under an authored section `contextPopover` must follow
    /// authored ancestry and not receive a native link context-menu interaction underneath.
    func testCarriedGroupedRowsLinkUnderAuthoredSectionContextMenuGetsNoNativeLinkMenu() throws {
        if ExactEnv.agentPaints { throw XCTSkip("UIKit menus are disabled while agent paints") }
        ExactGroupedLists.install()
        let (p, window, _) = hostedPresenter()
        defer { p.reset(); window.isHidden = true }

        let host = try XCTUnwrap(p.groupedLists as? GroupedListHost)
        host.model = { id in
            guard id == 2 else { return nil }
            return GroupedListModel(style: "inset-grouped", sections: [
                .init(view: 3, header: nil, footer: nil, rows: [
                    .init(view: 5, custom: true, pressable: true),
                ]),
            ])
        }
        let ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "list", "props": ["listStyle": "inset-grouped"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 3, "kind": "view", "handlers": ["contextmenu"], "props": ["semanticTag": "section", "contextPopover": "sec-menu"]],
            ["op": "create", "id": 4, "kind": "view"],
            ["op": "create", "id": 5, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 6, "kind": "button", "handlers": ["press"], "props": ["href": "https://example.com", "accessibilityLabel": "Docs"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["id": "sec-menu", "popover": "auto", "accessibilityRole": "menu"]],
        ] + labelButton(11, textID: 12, "Edit", props: ["popovertarget": "sec-menu", "popovertargetaction": "hide"], handlers: ["press"]) + [
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 10]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 390.0, "h": 844.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 390.0, "h": 240.0],
            ["op": "frame", "id": 5, "x": 16.0, "y": 16.0, "w": 320.0, "h": 50.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 120.0, "h": 44.0],
        ]
        p.apply(wireBatch(ops))
        let list = try XCTUnwrap(host.lists[2])
        list.collection.layoutIfNeeded()
        let carriedRow = try XCTUnwrap(p.views[5])
        let link = try XCTUnwrap(p.views[6])
        XCTAssertTrue(host.cell(carrying: carriedRow) != nil, "UIKit carries the custom row into a collection cell")
        p.menus.sync()
        XCTAssertTrue(link.interactions.compactMap { $0 as? UIContextMenuInteraction }.isEmpty,
                      "carried grouped row's link under section contextPopover must not install a native link menu")
    }
}
#endif
