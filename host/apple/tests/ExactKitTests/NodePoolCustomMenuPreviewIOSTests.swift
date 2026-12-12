#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactDialogs

extension NodePoolIOSTests {
    private func sharedContextMenuOps(_ name: String, id: Int = 300) -> [[String: Any]] {
        [
            ["op": "create", "id": id, "kind": "view", "handlers": ["toggle"],
             "props": ["popover": "auto", "id": name, "accessibilityRole": "menu"]],
            ["op": "create", "id": id + 1, "kind": "button", "handlers": ["press"],
             "props": ["popovertarget": name, "popovertargetaction": "hide", "accessibilityLabel": "Pin"]],
            ["op": "create", "id": id + 2, "kind": "text", "props": ["text": "Pin"]],
            ["op": "children", "id": id, "ids": [id + 1]],
            ["op": "children", "id": id + 1, "ids": [id + 2]],
            ["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": id + 1, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": id + 2, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
        ]
    }

    private func previewListFixture(_ ops: [[String: Any]], roots: [Int] = [1, 300],
                                    listChildren: [Int] = [10]) -> Presenter {
        let p = Presenter()
        let controller = UIViewController()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.rootViewController = controller
        window.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        p.apply(wireBatch([collections(listChildren.map { ($0, $0) }),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + ops
            + [["op": "children", "id": 1, "ids": listChildren], ["op": "roots", "ids": roots],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        return p
    }

    /// Reviewer A (round 12) #1: once the context-menu delegate returns a live row view as a
    /// highlight or dismissal preview, that incarnation must not park even if `hidePopover` clears
    /// `context.open` before the dismissal animator completes.
    func testContextMenuPreviewRetainedAcrossHidePopoverDoesNotPark() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let sharedMenuOps = sharedContextMenuOps("shared-ctx-r12")

        // Sequence 1: row root holds `contextPopover` alongside an untouched custom menu button.
        do {
            func ctxRow(_ base: Int, y: Double) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops[0]["props"] = ["testId": "row-\(base)", "contextPopover": "shared-ctx-r12"]
                return ops
            }
            let p = previewListFixture(sharedMenuOps + ctxRow(10, y: 0))
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10])
            let ix = try XCTUnwrap(row10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            let highlight = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configuration: cfg, highlightPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertTrue(highlight.view === row10)
            p.menus.context.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            let dismissal = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configuration: cfg, dismissalPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertTrue(dismissal.view === row10)
            let anim = TestAnimator()
            p.menus.context.contextMenuInteraction(ix, willEndFor: cfg, animator: anim)

            // `hidePopover` clears `context.open` while UIKit still retains the dismissal preview.
            p.menus.action("hidePopover", ["shared-ctx-r12"])
            XCTAssertNil(p.menus.context.open)

            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + ctxRow(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "previewed row 10 must not park after hidePopover")
            XCTAssertEqual(p.pool.takes, 0)
            XCTAssertFalse(row20 === row10, "row 20 must not reuse row 10's previewed view")
            XCTAssertFalse(highlight.view === row20, "retained highlight preview must not point at row 20")
            XCTAssertFalse(dismissal.view === row20, "retained dismissal preview must not point at row 20")
            anim.finish()

            // Positive control: untouched row 20 still parks and is taken by row 30.
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + ctxRow(30, y: 120)
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.parks, 1, "untouched sibling row 20 still parks")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[30] === row20)
        }

        // Sequence 2: dismissal-only preview on a child node inside the row (no highlight call).
        do {
            func childCtxRow(_ base: Int, y: Double) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops += [
                    ["op": "create", "id": base + 6, "kind": "view", "props": ["testId": "badge-\(base)", "contextPopover": "shared-ctx-r12"]],
                    ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                    ["op": "frame", "id": base + 6, "x": 8.0, "y": 8.0, "w": 40.0, "h": 40.0],
                ]
                return ops
            }
            let p = previewListFixture(sharedMenuOps + childCtxRow(10, y: 0))
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), badge10 = try XCTUnwrap(p.views[16])
            let ix = try XCTUnwrap(badge10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            p.menus.context.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)
            let dismissal = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configuration: cfg, dismissalPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertTrue(dismissal.view === badge10)
            let anim = TestAnimator()
            p.menus.context.contextMenuInteraction(ix, willEndFor: cfg, animator: anim)
            p.menus.action("hidePopover", ["shared-ctx-r12"])

            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...16)) + childCtxRow(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20]), badge20 = try XCTUnwrap(p.views[26])
            XCTAssertEqual(p.pool.parks, 0, "row with a dismissal-previewed child must not park")
            XCTAssertFalse(row20 === row10)
            XCTAssertFalse(badge20 === badge10)
            XCTAssertFalse(dismissal.view === badge20)
            XCTAssertFalse(dismissal.target.container === row20)
            anim.finish()
        }
    }

    /// Reviewer A (round 12) #2: dropping an overlay when an invoker's target is removed or
    /// replaced must clear `invoker`, so a detached overlay can neither highlight a reused row nor
    /// mark it touched on a late configuration request.
    func testDetachedOverlayCannotHighlightOrTouchReplacementRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = listFixture(customMenuRowOps(10, y: 0), root: 10)
        defer { p.menus.reset() }
        let invoker10 = try XCTUnwrap(p.views[11])
        let firstOverlay = try XCTUnwrap(invoker10.subviews.compactMap { $0 as? MenuButton }.first)
        XCTAssertTrue(firstOverlay.invoker === invoker10)

        // Remove row 10's menu target (drops `firstOverlay`), then restore it (installs a new overlay).
        p.apply(wireBatch([["op": "props", "id": 11, "set": [String: String](), "clear": ["popovertarget"]]]))
        XCTAssertNil(firstOverlay.superview, "first overlay detached when target removed")
        XCTAssertNil(firstOverlay.invoker, "dropping an overlay clears its invoker")

        p.apply(wireBatch([["op": "props", "id": 11, "set": ["popovertarget": "menu-10"], "clear": [String]()]]))
        let secondOverlay = try XCTUnwrap(invoker10.subviews.compactMap { $0 as? MenuButton }.first)
        XCTAssertFalse(secondOverlay === firstOverlay)

        // Replace row 10 with row 20: row 10 parks and row 20 reuses its views.
        p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]]))
        let invoker20 = try XCTUnwrap(p.views[21])
        XCTAssertEqual(p.pool.parks, 1)
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(invoker20 === invoker10, "row 20 reuses row 10's invoker view")

        // Highlighting the detached first overlay must not set row 20's pressed state.
        firstOverlay.isHighlighted = true
        XCTAssertFalse(invoker20.pressed, "detached overlay must not press replacement row 20")
        XCTAssertNil(firstOverlay.pressing)
        firstOverlay.isHighlighted = false

        // A late configuration request on the detached overlay must not prevent row 20 from parking.
        if let ix = firstOverlay.contextMenuInteraction {
            XCTAssertNil(firstOverlay.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
        }
        firstOverlay.markTouched()
        XCTAssertFalse(p.menus.isTouchedMenuInvoker(invoker20), "detached overlay must not mark replacement row 20 touched")

        p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + customMenuRowOps(30, y: 120)
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertEqual(p.pool.parks, 2, "row 20 still parks after detached overlay callbacks")
        XCTAssertEqual(p.pool.takes, 2)
        XCTAssertTrue(p.views[31] === invoker20)

        // Switching a confirmation overlay to a menu overlay also clears the dropped InvokerButton's invoker.
        p.apply(wireBatch([
            ["op": "props", "id": 32, "set": ["accessibilityRole": "alertdialog"], "clear": [String]()],
        ]))
        let invoker30 = try XCTUnwrap(p.views[31])
        let confirmOverlay = try XCTUnwrap(invoker30.subviews.compactMap { $0 as? InvokerButton }.first)
        XCTAssertFalse(confirmOverlay is MenuButton)
        p.apply(wireBatch([
            ["op": "props", "id": 32, "set": ["accessibilityRole": "menu"], "clear": [String]()],
        ]))
        XCTAssertNil(confirmOverlay.superview)
        XCTAssertNil(confirmOverlay.invoker, "switching overlay kind clears the dropped confirmation overlay's invoker")
        p.apply(wireBatch([collections([(40, 40)])] + destroy(Array(30...35)) + customMenuRowOps(40, y: 180)
            + [["op": "children", "id": 1, "ids": [40]]]))
        let invoker40 = try XCTUnwrap(p.views[41])
        XCTAssertTrue(invoker40 === invoker30)
        confirmOverlay.isHighlighted = true
        XCTAssertFalse(invoker40.pressed, "dropped confirmation overlay must not press replacement row 40")
        confirmOverlay.isHighlighted = false
    }

    /// Reviewer A (round 13): a `MenuButton` highlight or dismissal preview retains the parent row
    /// as `target.container`, and a child context-menu preview retains the parent row via its
    /// `LiftStage` or nil-fallback default preview. Removing the previewed child must not allow
    /// the parent row to park and be reused while UIKit still targets it.
    func testMenuButtonAndContextPreviewProtectParentContainerFromReuse() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }

        // 1. Two custom menu buttons in row 10: request highlight or dismissal preview on the first,
        // remove it, then replace row 10 with row 20 of the post-removal shape.
        for phase in ["highlight", "dismissal"] {
            var ops = customMenuRowOps(10, y: 0)
            ops += [
                ["op": "create", "id": 16, "kind": "button", "handlers": ["press"],
                 "props": ["popovertarget": "menu-10", "accessibilityLabel": "Extra", "testId": "extra-10"],
                 "style": ["appearance": "none"]],
                ["op": "create", "id": 17, "kind": "text", "props": ["text": "Extra"]],
                ["op": "children", "id": 16, "ids": [17]],
                ["op": "children", "id": 10, "ids": [11, 12, 16]],
                ["op": "frame", "id": 16, "x": 180.0, "y": 10.0, "w": 44.0, "h": 44.0],
                ["op": "frame", "id": 17, "x": 0.0, "y": 0.0, "w": 44.0, "h": 44.0],
            ]
            let p = previewListFixture(ops, roots: [1])
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), extra10 = try XCTUnwrap(p.views[16])
            let extraOverlay = try XCTUnwrap(extra10.subviews.compactMap { $0 as? MenuButton }.first)
            let ix = try XCTUnwrap(extraOverlay.contextMenuInteraction)
            let cfg = try XCTUnwrap(extraOverlay.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            let preview = try XCTUnwrap(phase == "highlight"
                ? extraOverlay.contextMenuInteraction(ix, previewForHighlightingMenuWithConfiguration: cfg)
                : extraOverlay.contextMenuInteraction(ix, previewForDismissingMenuWithConfiguration: cfg))
            XCTAssertTrue(preview.view === extra10)
            XCTAssertTrue(preview.target.container === row10)

            p.apply(wireBatch(destroy([16, 17]) + [["op": "children", "id": 10, "ids": [11, 12]]]))
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "row 10 must not park after MenuButton \(phase) preview targeted it")
            XCTAssertEqual(p.pool.takes, 0)
            XCTAssertFalse(row20 === row10)
            XCTAssertFalse(preview.target.container === row20, "\(phase) preview target container must not become row 20")

            // Positive control: untouched row 20 still parks and is taken by row 30.
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + customMenuRowOps(30, y: 120)
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.parks, 1, "untouched sibling row 20 still parks (\(phase))")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[30] === row20)
        }

        // 2. Context-menu child preview via LiftStage (target.container is the stage, whose parent is row 10)
        // and nil-fallback dismissal preview (UIKit default preview targets badge.superview === row 10).
        let sharedCtx = sharedContextMenuOps("shared-ctx-r14")
        for useLiftStage in [true, false] {
            var ops = sharedCtx + customMenuRowOps(10, y: useLiftStage ? 0 : 80)
            ops += [
                ["op": "create", "id": 16, "kind": "view", "props": ["testId": "badge-10", "contextPopover": "shared-ctx-r14"]],
                ["op": "children", "id": 10, "ids": [11, 12, 16]],
                ["op": "frame", "id": 16, "x": 8.0, "y": 8.0, "w": 40.0, "h": 40.0],
            ]
            let p = previewListFixture(ops)
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), badge10 = try XCTUnwrap(p.views[16])
            let ix = try XCTUnwrap(badge10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            if useLiftStage {
                let preview = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configuration: cfg, highlightPreviewForItemWithIdentifier: cfg.identifier))
                XCTAssertTrue(preview.target.container is LiftStage, "clipped badge lifts on a LiftStage")
                p.menus.action("hidePopover", ["shared-ctx-r14"])
            } else {
                // Clearing `open` without a LiftStage makes dismissalPreview return nil (default preview on badge10 in row10).
                p.menus.action("hidePopover", ["shared-ctx-r14"])
                XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, dismissalPreviewForItemWithIdentifier: cfg.identifier))
            }
            p.apply(wireBatch(destroy([16]) + [["op": "children", "id": 10, "ids": [11, 12]]]))
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 140)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "row 10 must not park after child context preview (liftStage=\(useLiftStage))")
            XCTAssertFalse(row20 === row10)
        }
    }

    /// Reviewer A (round 14) and sibling abandonment paths: once a context-menu configuration is
    /// handed to UIKit and abandoned before `willEndFor` completes (via `hidePopover`, renaming
    /// `contextPopover`, or a competing configuration), row 10 must not park so a late highlight or
    /// dismissal callback sees `interaction.view == nil` (matching parking disabled) instead of
    /// reusing and polluting row 20.
    func testAbandonedContextMenuConfigurationDoesNotLeakDefaultPreviewToReplacementRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let sharedA = sharedContextMenuOps("shared-ctx-r15-a", id: 300)
        let sharedB = sharedContextMenuOps("shared-ctx-r15-b", id: 310)

        func ctxRow(_ base: Int, y: Double, popover: String = "shared-ctx-r15-a") -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[0]["props"] = ["testId": "row-\(base)", "contextPopover": popover]
            return ops
        }
        func childCtxRow(_ base: Int, y: Double, popover: String = "shared-ctx-r15-a") -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view", "props": ["testId": "badge-\(base)", "contextPopover": popover]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 8.0, "y": 8.0, "w": 40.0, "h": 40.0],
            ]
            return ops
        }

        // 1. Exact Reviewer A order: configuration -> hidePopover -> replace row -> first highlight/dismissal.
        for childSource in [false, true] {
            let p = previewListFixture(sharedA + (childSource ? childCtxRow(10, y: 0) : ctxRow(10, y: 0)))
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10])
            let source10 = try XCTUnwrap(p.views[childSource ? 16 : 10])
            let ix = try XCTUnwrap(source10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))

            p.menus.action("hidePopover", ["shared-ctx-r15-a"])
            XCTAssertNil(p.menus.context.open)

            let destroyIDs = childSource ? Array(10...16) : Array(10...15)
            p.apply(wireBatch([collections([(20, 20)])] + destroy(destroyIDs)
                + (childSource ? childCtxRow(20, y: 60) : ctxRow(20, y: 60))
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "abandoned config row 10 must not park (child=\(childSource))")
            XCTAssertEqual(p.pool.takes, 0)
            XCTAssertFalse(row20 === row10)
            XCTAssertNil(ix.view, "detached interaction matches non-parking behavior (child=\(childSource))")

            XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, highlightPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, dismissalPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertFalse(p.menus.context.isPreviewed(row20), "late callback must not pollute row 20 (child=\(childSource))")

            // Untouched row 20 still parks and lends to row 30.
            let destroy20 = childSource ? Array(20...26) : Array(20...25)
            p.apply(wireBatch([collections([(30, 30)])] + destroy(destroy20)
                + (childSource ? childCtxRow(30, y: 120) : ctxRow(30, y: 120))
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.parks, 1, "untouched row 20 still parks (child=\(childSource))")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.views[30] === row20)
        }

        // 2. Child context-menu source: configuration -> hidePopover -> remove child -> replace row 10.
        do {
            let p = previewListFixture(sharedA + childCtxRow(10, y: 0))
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), badge10 = try XCTUnwrap(p.views[16])
            let ix = try XCTUnwrap(badge10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            p.menus.action("hidePopover", ["shared-ctx-r15-a"])
            p.apply(wireBatch(destroy([16]) + [["op": "children", "id": 10, "ids": [11, 12]]]))
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "parent row 10 must not park after abandoned child configuration")
            XCTAssertFalse(row20 === row10)
            XCTAssertNil(ix.view)
            XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, highlightPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertFalse(p.menus.context.isPreviewed(row20))
        }

        // 3. Sibling: renaming `contextPopover` clears `open` in `sync()` while keeping `ix` attached.
        do {
            let p = previewListFixture(sharedA + sharedB + ctxRow(10, y: 0), roots: [1, 300, 310])
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10])
            let ix = try XCTUnwrap(row10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            p.apply(wireBatch([["op": "props", "id": 10, "set": ["contextPopover": "shared-ctx-r15-b"], "clear": [String]()]]))
            XCTAssertNil(p.menus.context.open)
            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + ctxRow(20, y: 60, popover: "shared-ctx-r15-b")
                + [["op": "children", "id": 1, "ids": [20]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "row 10 whose config was cleared by popover rename must not park")
            XCTAssertFalse(row20 === row10)
            XCTAssertNil(ix.view)
            XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, highlightPreviewForItemWithIdentifier: cfg.identifier))
            XCTAssertFalse(p.menus.context.isPreviewed(row20))
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + ctxRow(30, y: 120, popover: "shared-ctx-r15-b")
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.parks, 1)
            XCTAssertTrue(p.views[30] === row20)
        }

        // 4. Sibling: a competing configuration replaces `previous = open` while `ix10` stays on row 10.
        do {
            let p = previewListFixture(sharedA + ctxRow(10, y: 0) + ctxRow(40, y: 60), listChildren: [10, 40])
            defer { p.menus.reset() }
            let row10 = try XCTUnwrap(p.views[10]), row40 = try XCTUnwrap(p.views[40])
            let ix10 = try XCTUnwrap(row10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let ix40 = try XCTUnwrap(row40.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let cfg10 = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix10, configurationForMenuAtLocation: .zero))
            let cfg40 = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix40, configurationForMenuAtLocation: .zero))
            XCTAssertTrue(p.menus.context.open?.source === row40)

            p.apply(wireBatch([collections([(20, 20), (40, 40)])] + destroy(Array(10...15)) + ctxRow(20, y: 0)
                + [["op": "children", "id": 1, "ids": [20, 40]]]))
            let row20 = try XCTUnwrap(p.views[20])
            XCTAssertEqual(p.pool.parks, 0, "preempted row 10 must not park")
            XCTAssertFalse(row20 === row10)
            XCTAssertNil(ix10.view)
            XCTAssertNil(p.menus.context.contextMenuInteraction(ix10, configuration: cfg10, highlightPreviewForItemWithIdentifier: cfg10.identifier))
            XCTAssertFalse(p.menus.context.isPreviewed(row20))
            p.menus.context.contextMenuInteraction(ix40, willEndFor: cfg40, animator: nil)
        }
    }

    private final class TestCommitAnimator: NSObject, UIContextMenuInteractionCommitAnimating {
        var preferredCommitStyle: UIContextMenuInteractionCommitStyle = .dismiss
        var previewViewController: UIViewController? { nil }
        var animations: [() -> Void] = []
        var completions: [() -> Void] = []
        func addAnimations(_ animations: @escaping () -> Void) { self.animations.append(animations) }
        func addCompletion(_ completion: @escaping () -> Void) { completions.append(completion) }
        func finish() {
            let run = completions; completions.removeAll()
            run.forEach { $0() }
        }
    }

    /// Reviewer A (round 15) #1: after a preview commit navigates, `dismissalPreviewForItemWithIdentifier`
    /// returns `nil` through `notePreview(nil, interaction:)` so UIKit's default dismissal preview still
    /// protects the child and its parent row if the child is removed during the navigation animation.
    func testNavigatedContextMenuDismissalPreviewProtectsParentContainerFromReuse() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let session = ExactApp.shared.makeSession(label: "pool-nav-preview")
        let p = session.presenter
        defer { p.menus.reset(); session.destroy() }
        let controller = UIViewController()
        let exactView = ExactView(session: session)
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 600))
        window.rootViewController = controller
        window.makeKeyAndVisible()
        exactView.frame = controller.view.bounds
        controller.view.addSubview(exactView)
        exactView.layoutIfNeeded()
        p.reset()

        var row10Ops = customMenuRowOps(10, y: 0)
        row10Ops += [
            ["op": "create", "id": 16, "kind": "view", "props": ["testId": "badge-10", "contextPopover": "nav-ctx"]],
            ["op": "children", "id": 10, "ids": [11, 12, 16]],
            ["op": "frame", "id": 16, "x": 8.0, "y": 8.0, "w": 40.0, "h": 40.0],
        ]
        let popOps: [[String: Any]] = [
            ["op": "create", "id": 300, "kind": "view", "props": ["popover": "auto", "id": "nav-ctx"]],
            ["op": "create", "id": 301, "kind": "button", "handlers": ["press"], "props": ["contextPreview": "true"]],
            ["op": "create", "id": 302, "kind": "button", "handlers": ["press"], "props": ["accessibilityLabel": "Open"]],
            ["op": "children", "id": 300, "ids": [301, 302]],
            ["op": "frame", "id": 300, "x": 0.0, "y": 0.0, "w": 200.0, "h": 160.0],
            ["op": "frame", "id": 301, "x": 0.0, "y": 0.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 302, "x": 0.0, "y": 110.0, "w": 200.0, "h": 44.0],
        ]
        let navCreates: [[String: Any]] = [
            ["op": "create", "id": 900, "kind": "view", "props": ["navigationBack": "back", "navigationKey": "home"]],
            ["op": "create", "id": 901, "kind": "view", "props": ["navigationKey": "home"]],
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
        ]
        let navMount: [[String: Any]] = [
            ["op": "children", "id": 1, "ids": [10]],
            ["op": "children", "id": 901, "ids": [1, 300]],
            ["op": "children", "id": 900, "ids": [901]],
            ["op": "roots", "ids": [900]],
            ["op": "frame", "id": 900, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 901, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "content", "id": 1, "w": 300.0, "h": 2000.0],
        ]
        p.apply(wireBatch([collections([(10, 10)])] + navCreates + popOps + row10Ops + navMount))
        XCTAssertEqual(p.navigation.activeKey, "home")

        // Preview press navigates to a modal route while keeping route 901's views in the window.
        p.onPress = { [weak p] id in
            guard id == 301 else { return }
            p?.apply(wireBatch([
                ["op": "create", "id": 902, "kind": "view",
                 "props": ["navigationKey": "detail", "navigationPresentation": "modal"]],
                ["op": "children", "id": 900, "ids": [901, 902]],
                ["op": "props", "id": 900, "set": ["navigationKey": "detail"], "clear": [String]()],
                ["op": "frame", "id": 902, "x": 0.0, "y": 0.0, "w": 400.0, "h": 600.0],
            ]))
        }

        let row10 = try XCTUnwrap(p.views[10]), badge10 = try XCTUnwrap(p.views[16])
        let ix = try XCTUnwrap(badge10.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
        let cfg = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
        let owner = try XCTUnwrap(p.menus.context.open)
        XCTAssertNotNil(p.menus.context.lift(owner))
        p.menus.context.contextMenuInteraction(ix, willDisplayMenuFor: cfg, animator: nil)

        let commit = TestCommitAnimator()
        p.menus.context.contextMenuInteraction(ix, willPerformPreviewActionForMenuWith: cfg, animator: commit)
        XCTAssertEqual(p.navigation.activeKey, "detail")
        XCTAssertEqual(commit.preferredCommitStyle, .pop)
        XCTAssertNotNil(badge10.window, "badge stays in the outgoing window during the navigation animation")

        // Dismissal-only preview request during the navigation animation (no prior highlight callback).
        XCTAssertNil(p.menus.context.contextMenuInteraction(ix, configuration: cfg, dismissalPreviewForItemWithIdentifier: cfg.identifier))

        // Remove the child during the navigation animation, finish the menu cleanly, then replace row 10.
        p.apply(wireBatch(destroy([16]) + [["op": "children", "id": 10, "ids": [11, 12]]]))
        p.menus.context.contextMenuInteraction(ix, willEndFor: cfg, animator: nil)
        commit.finish()

        p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...15)) + customMenuRowOps(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]]))
        let row20 = try XCTUnwrap(p.views[20])
        XCTAssertEqual(p.pool.parks, 0, "parent row 10 must not park after navigated dismissal preview targeted its child")
        XCTAssertEqual(p.pool.takes, 0)
        XCTAssertFalse(row20 === row10)

        // Positive control: untouched row 20 still parks and lends to row 30.
        p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...25)) + customMenuRowOps(30, y: 120)
            + [["op": "children", "id": 1, "ids": [30]]]))
        XCTAssertEqual(p.pool.parks, 1, "untouched sibling row 20 still parks")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(p.views[30] === row20)
    }

    /// Reviewer A (round 15) #2: a native pull-down beside an untouched custom menu binds its
    /// `UIContextMenuConfiguration` to its owner's incarnation and ignores stale callbacks after
    /// parking or rebind, including when `hidePopover` cleared `menuConfiguration` before display.
    func testNativePullDownCallbacksAreBoundToOwnerIncarnationAcrossReuse() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func mixedRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "control", "handlers": ["press"],
                 "props": ["type": "button", "accessibilityLabel": "Native \(base)", "popovertarget": "native-\(base)"],
                 "style": ["appearance": "auto", "text_color": [0, 0, 0, 255]]],
                ["op": "create", "id": base + 7, "kind": "view", "handlers": ["toggle"],
                 "props": ["popover": "auto", "id": "native-\(base)", "accessibilityRole": "menu"]],
                ["op": "create", "id": base + 8, "kind": "button", "handlers": ["press"],
                 "props": ["popovertarget": "native-\(base)", "popovertargetaction": "hide", "accessibilityLabel": "Item \(base)"]],
                ["op": "children", "id": base + 7, "ids": [base + 8]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6, base + 7]],
                ["op": "frame", "id": base + 6, "x": 180.0, "y": 10.0, "w": 60.0, "h": 40.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
                ["op": "frame", "id": base + 8, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ]
            return ops
        }

        // 1. Exact Reviewer A sequence: request native configuration, hidePopover before display,
        // replace row 10 with row 20, then deliver a late willDisplayMenuFor for row 10's config.
        do {
            let p = previewListFixture(mixedRow(10, y: 0), roots: [1])
            defer { p.menus.reset() }
            p.buttonFace = { _ in var f = ButtonFace(); f.title = "Native"; return f }
            p.apply(wireBatch([]))
            var toggleEvents: [String] = []
            p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

            let native10 = try XCTUnwrap(p.controls.controls[16] as? NativeButtonIOS)
            let ix10 = try XCTUnwrap(native10.contextMenuInteraction)
            let cfg10 = try XCTUnwrap(native10.contextMenuInteraction(ix10, configurationForMenuAtLocation: .zero))
            p.menus.action("hidePopover", ["native-10"])

            p.apply(wireBatch([collections([(20, 20)])] + destroy(Array(10...18)) + mixedRow(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
            let native20 = try XCTUnwrap(p.controls.controls[26] as? NativeButtonIOS)
            let pop20 = try XCTUnwrap(p.views[27])
            XCTAssertFalse(native20 === native10, "abandoned native pull-down must not be reused by row 20")
            XCTAssertNil(native10.window)

            native10.contextMenuInteraction(ix10, willDisplayMenuFor: cfg10, animator: nil)
            XCTAssertFalse(native10.isMenuOpen)
            XCTAssertFalse(native20.isMenuOpen)
            XCTAssertFalse(p.menus.isOpen(pop20), "late callback from row 10 must not mark row 20 open")
            XCTAssertFalse(p.menus.focus.suspended, "late callback must not set aside focus")
            waitForMainQueue()
            XCTAssertTrue(toggleEvents.isEmpty, "late callback must fire no toggle event on row 20: \(toggleEvents)")

            // Positive control: untouched row 20 parks and lends its native button to row 30.
            p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...28)) + mixedRow(30, y: 120)
                + [["op": "children", "id": 1, "ids": [30]]]))
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.controls.controls[36] === native20)
        }

        // 2. Rebound native button after clean close: late callback while parked (incarnation == 0)
        // or after rebind to row 20 (new incarnation) must be ignored, while row 20's own config works.
        do {
            let p = previewListFixture(mixedRow(10, y: 0), roots: [1])
            defer { p.menus.reset() }
            p.buttonFace = { _ in var f = ButtonFace(); f.title = "Native"; return f }
            p.apply(wireBatch([]))
            var toggleEvents: [String] = []
            p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

            let native = try XCTUnwrap(p.controls.controls[16] as? NativeButtonIOS)
            let ix = try XCTUnwrap(native.contextMenuInteraction)
            let cfg10 = try XCTUnwrap(native.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg10, animator: nil)
            native.contextMenuInteraction(ix, willEndFor: cfg10, animator: nil)
            waitForMainQueue()
            toggleEvents.removeAll()

            // Park row 10 without reusing yet: callbacks while parked must be ignored.
            p.apply(wireBatch([collections([])] + destroy(Array(10...18)) + [["op": "children", "id": 1, "ids": []]]))
            XCTAssertEqual(p.pool.parks, 1)
            XCTAssertEqual(native.owner?.incarnation, 0)
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg10, animator: nil)
            XCTAssertFalse(native.isMenuOpen, "parked native button ignores stale willDisplayMenuFor")
            XCTAssertFalse(p.menus.focus.suspended)

            // Row 20 takes the parked button: replaying row 10's cfg10 must not fire row 20's toggle.
            p.apply(wireBatch([collections([(20, 20)])] + mixedRow(20, y: 60) + [["op": "children", "id": 1, "ids": [20]]]))
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(p.controls.controls[26] === native, "reuses parked native button after clean close")
            let pop20 = try XCTUnwrap(p.views[27])
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg10, animator: nil)
            XCTAssertFalse(native.isMenuOpen, "rebound native button ignores previous incarnation's configuration")
            XCTAssertFalse(p.menus.isOpen(pop20))
            XCTAssertFalse(p.menus.focus.suspended)
            waitForMainQueue()
            XCTAssertTrue(toggleEvents.isEmpty, "stale configuration must not fire row 20 toggle: \(toggleEvents)")

            // Row 20's own configuration still works.
            let cfg20 = try XCTUnwrap(native.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            native.contextMenuInteraction(ix, willDisplayMenuFor: cfg20, animator: nil)
            XCTAssertTrue(native.isMenuOpen)
            XCTAssertTrue(p.menus.isOpen(pop20))
            native.contextMenuInteraction(ix, willEndFor: cfg20, animator: nil)
            XCTAssertFalse(native.isMenuOpen)
            waitForMainQueue()
            XCTAssertTrue(toggleEvents.contains { $0.hasPrefix("27:") }, "row 20's own menu toggles normally")
        }
    }

    /// Reviewer A (round 15) #3 and siblings: `agentShow`, `openFromBar`, and `DialogSheets.show`
    /// capture the target's incarnation on entry and revalidate after synchronous auto-popover /
    /// keyboard dismissal so a field `change` handler that replaces row 10 with row 20 cannot open
    /// row 20's reused popover or dialog.
    func testAgentShowAndDialogSheetRevalidateIncarnationAcrossSynchronousDismissal() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func detailsRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view", "handlers": ["toggle"],
                 "props": ["popover": "auto", "id": "details"]],
                ["op": "create", "id": base + 7, "kind": "text", "props": ["text": "Details \(base)"]],
                ["op": "children", "id": base + 6, "ids": [base + 7]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ]
            return ops
        }
        let editorOps: [[String: Any]] = [
            ["op": "create", "id": 300, "kind": "view", "props": ["popover": "auto", "id": "editor"]],
            ["op": "create", "id": 301, "kind": "input", "handlers": ["change"],
             "props": ["value": "draft", "testId": "editor-field"]],
            ["op": "children", "id": 300, "ids": [301]],
            ["op": "frame", "id": 300, "x": 0.0, "y": 0.0, "w": 200.0, "h": 60.0],
            ["op": "frame", "id": 301, "x": 8.0, "y": 8.0, "w": 180.0, "h": 40.0],
            ["op": "create", "id": 302, "kind": "button",
             "props": ["popovertarget": "details", "accessibilityLabel": "Open details"]],
            ["op": "frame", "id": 302, "x": 0.0, "y": 320.0, "w": 120.0, "h": 40.0],
        ]

        // 1. Exact Reviewer A sequence via `action("showPopover", ["details"])` (`agentShow` -> `drop`),
        // and sibling via `openFromBar` (`lightDismiss` -> `drop` -> `agentShow`).
        for viaBar in [false, true] {
            let p = previewListFixture(editorOps + detailsRow(10, y: 0), roots: [1, 300, 302])
            defer { p.menus.reset() }
            var toggleEvents: [String] = []
            p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

            let editor = try XCTUnwrap(p.views[300])
            p.menus.agentShow(editor, named: "editor", from: nil)
            let fieldNode = try XCTUnwrap(p.views[301])
            let textField = try XCTUnwrap(fieldNode.field)
            XCTAssertTrue(textField.becomeFirstResponder())
            textField.text = "edited"
            fieldNode.fieldChanged()

            let details10 = try XCTUnwrap(p.views[16])
            let barButton = try XCTUnwrap(p.views[302])
            var replaced = false
            p.onChange = { [weak self, weak p] id, _ in
                guard let self, id == 301, !replaced else { return }
                replaced = true
                p?.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...17)) + detailsRow(20, y: 60)
                    + [["op": "children", "id": 1, "ids": [20]]]))
            }

            if viaBar {
                _ = p.menus.openFromBar(barButton)
            } else {
                p.menus.action("showPopover", ["details"])
            }
            XCTAssertTrue(replaced, "dismissing editor popover committed its field and replaced row 10 (viaBar=\(viaBar))")
            let details20 = try XCTUnwrap(p.views[26])
            XCTAssertTrue(details20 === details10, "row 20 reused row 10's parked details view (viaBar=\(viaBar))")
            XCTAssertFalse(p.menus.agentOpen.values.contains { $0.name == "details" }, "row 20's details must not open after row 10 was replaced (viaBar=\(viaBar))")
            XCTAssertFalse(p.menus.isOpen(details20))
            XCTAssertTrue(details20.isHidden)
            waitForMainQueue()
            XCTAssertFalse(toggleEvents.contains { $0.hasPrefix("26:") }, "row 20 details must receive no toggle event (viaBar=\(viaBar)): \(toggleEvents)")

            // Positive control: opening details when change does not replace row 20 still opens row 20's details.
            p.menus.agentShow(editor, named: "editor", from: nil)
            XCTAssertTrue(textField.becomeFirstResponder())
            p.onChange = nil
            if viaBar {
                XCTAssertTrue(p.menus.openFromBar(barButton))
            } else {
                p.menus.action("showPopover", ["details"])
            }
            XCTAssertTrue(p.menus.agentOpen[details20.id]?.popover === details20)
            XCTAssertTrue(p.menus.isOpen(details20))
        }

        // 2. Sibling: `DialogSheets.show` resigns an active field whose `change` handler replaces
        // row 10 with row 20; row 20's reused dialog must not be moved into the sheet or presented.
        do {
            func dialogRow(_ base: Int, y: Double) -> [[String: Any]] {
                var ops = customMenuRowOps(base, y: y)
                ops += [
                    ["op": "create", "id": base + 6, "kind": "view",
                     "props": ["semanticTag": "dialog", "id": "sheet-dlg"]],
                    ["op": "create", "id": base + 7, "kind": "view"],
                    ["op": "children", "id": base + 6, "ids": [base + 7]],
                    ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                    ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 240.0, "h": 160.0],
                    ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 240.0, "h": 160.0],
                ]
                return ops
            }
            let fieldOps: [[String: Any]] = [
                ["op": "create", "id": 301, "kind": "input", "handlers": ["change"], "props": ["value": "draft"]],
                ["op": "frame", "id": 301, "x": 0.0, "y": 320.0, "w": 180.0, "h": 40.0],
            ]
            let p = previewListFixture(fieldOps + dialogRow(10, y: 0), roots: [1, 301])
            defer { p.menus.reset() }
            let fieldNode = try XCTUnwrap(p.views[301])
            let textField = try XCTUnwrap(fieldNode.field)
            XCTAssertTrue(textField.becomeFirstResponder())
            XCTAssertTrue(p.focusedNode === fieldNode)
            textField.text = "edited"
            fieldNode.fieldChanged()

            let dialog10 = try XCTUnwrap(p.views[16])
            let host = try XCTUnwrap(window.rootViewController)
            var replaced = false
            p.onChange = { [weak self, weak p] id, _ in
                guard let self, id == 301, !replaced else { return }
                replaced = true
                p?.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...17)) + dialogRow(20, y: 60)
                    + [["op": "children", "id": 1, "ids": [20]]]))
            }

            XCTAssertFalse(p.dialogHost.show(dialog10, from: nil, over: host))
            XCTAssertTrue(replaced)
            let dialog20 = try XCTUnwrap(p.views[26])
            XCTAssertTrue(dialog20 === dialog10, "row 20 reused row 10's parked dialog view")
            XCTAssertFalse(p.dialogHost.owns(dialog20), "row 20's dialog must not be owned by aborted sheet")
            XCTAssertTrue(dialog20.isHidden, "row 20's dialog must stay hidden")
            XCTAssertNil(host.presentedViewController, "aborted dialog must not present over host")
        }
    }

    /// Reviewer A (round 16) #1: cancelling row 10's dialog queues `close` before running `cancel`
    /// synchronously; when `cancel` replaces row 10 with row 20 (reusing the parked dialog view),
    /// neither queued `close` nor queued `cancel` may fire on row 20.
    func testCancelledDialogSheetAndConfirmationEventsValidateIncarnationAcrossReuse() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func dialogRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view", "handlers": ["cancel", "close"],
                 "props": ["semanticTag": "dialog", "id": "dlg-\(base)"]],
                ["op": "create", "id": base + 7, "kind": "view"],
                ["op": "children", "id": base + 6, "ids": [base + 7]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 240.0, "h": 160.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 240.0, "h": 160.0],
            ]
            return ops
        }
        let p = previewListFixture(dialogRow(10, y: 0), roots: [1])
        defer { p.menus.reset() }
        var cancelEvents: [UInt32] = [], closeEvents: [UInt32] = []
        p.onClose = { closeEvents.append($0) }
        p.onCancel = { [weak self, weak p] id in
            cancelEvents.append(id)
            guard let self, id == 16 else { return }
            p?.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...17)) + dialogRow(20, y: 60)
                + [["op": "children", "id": 1, "ids": [20]]]))
        }

        let dialog10 = try XCTUnwrap(p.views[16])
        let host = try XCTUnwrap(window.rootViewController)
        let sheets = try XCTUnwrap(p.dialogHost as? DialogSheets)
        XCTAssertTrue(sheets.show(dialog10, from: nil, over: host))
        let sheet10 = try XCTUnwrap(host.presentedViewController as? DialogSheetController)
        let presentation10 = try XCTUnwrap(sheet10.presentationController)
        // Interactive swipe dismissal runs `ended(cancelled: true)` after returning `dialog10` to row 10.
        host.dismiss(animated: false)
        sheets.presentationControllerDidDismiss(presentation10)
        waitForMainQueue()
        XCTAssertEqual(cancelEvents, [16], "row 10's dialog receives its cancel event")
        XCTAssertEqual(p.pool.parks, 1, "row 10 parks during its cancel handler")
        XCTAssertEqual(p.pool.takes, 1)
        let dialog20 = try XCTUnwrap(p.views[26])
        XCTAssertTrue(dialog20 === dialog10, "row 20 reuses row 10's parked dialog view")
        waitForMainQueue()
        XCTAssertTrue(closeEvents.isEmpty, "queued close from row 10 must not fire on row 20: \(closeEvents)")

        // Positive control: cancelling row 20 without replacing it still fires cancel and close.
        cancelEvents.removeAll(); closeEvents.removeAll()
        XCTAssertTrue(sheets.show(dialog20, from: nil, over: host))
        let sheet20 = try XCTUnwrap(sheets.entries.last?.controller)
        XCTAssertTrue(sheets.closeRequest(sheet20))
        waitForMainQueue()
        XCTAssertEqual(cancelEvents, [26])
        XCTAssertEqual(closeEvents, [26])

        // Sibling: queued confirmation cancel + close before row 20 is replaced by row 30.
        cancelEvents.removeAll(); closeEvents.removeAll()
        dialog20.queueDialogCancel()
        dialog20.queueDialogClose()
        p.apply(wireBatch([collections([(30, 30)])] + destroy(Array(20...27)) + dialogRow(30, y: 120)
            + [["op": "children", "id": 1, "ids": [30]]]))
        let dialog30 = try XCTUnwrap(p.views[36])
        XCTAssertTrue(dialog30 === dialog20, "row 30 reuses row 20's parked dialog view")
        waitForMainQueue()
        XCTAssertTrue(cancelEvents.isEmpty, "queued cancel from row 20 must not fire on row 30: \(cancelEvents)")
        XCTAssertTrue(closeEvents.isEmpty, "queued close from row 20 must not fire on row 30: \(closeEvents)")
    }

    /// Reviewer A (round 16) #2: an external context-menu source lifts a preview from row 10's
    /// popover; when `layOut` synchronously lands a pending list fill that parks row 10 and rebinds
    /// that popover view to row 20, `lift` must not move row 20's `contextPreview` child into
    /// UIKit's preview controller (whether row 20's popover has a different name or the same name).
    func testContextMenuLiftRevalidatesPopoverIncarnationAcrossLayout() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func previewRow(_ base: Int, y: Double, popoverName: String) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view",
                 "props": ["popover": "auto", "id": popoverName, "accessibilityRole": "menu"]],
                ["op": "create", "id": base + 7, "kind": "view",
                 "props": ["contextPreview": "true", "testId": "preview-\(base)"]],
                ["op": "children", "id": base + 6, "ids": [base + 7]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 200.0, "h": 120.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 120.0],
            ]
            return ops
        }

        for row20Name in ["preview-20", "preview-10"] {
            let session = ExactApp.shared.makeSession(label: "pool-lift-\(row20Name)")
            defer { session.destroy() }
            let p = session.presenter
            let controller = UIViewController()
            window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
            window.rootViewController = controller
            window.makeKeyAndVisible()
            p.viewport.frame = controller.view.bounds
            controller.view.addSubview(p.viewport)
            p.apply(wireBatch([collections([(10, 10)]),
                ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]],
                ["op": "create", "id": 300, "kind": "button", "props": ["contextPopover": "preview-10", "accessibilityLabel": "External"]],
                ["op": "frame", "id": 300, "x": 0.0, "y": 320.0, "w": 120.0, "h": 40.0]]
                + previewRow(10, y: 0, popoverName: "preview-10")
                + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 300]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
            defer { p.menus.reset() }

            let source = try XCTUnwrap(p.views[300])
            let pop10 = try XCTUnwrap(p.views[16])
            let preview10 = try XCTUnwrap(p.views[17])
            let ix = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
            let config = try XCTUnwrap(p.menus.context.contextMenuInteraction(ix, configurationForMenuAtLocation: .zero))
            defer { withExtendedLifetime(config) {} }
            let owner = try XCTUnwrap(p.menus.context.open)

            let replace = wireBatch([collections([(20, 20)])] + destroy(Array(10...17))
                + previewRow(20, y: 60, popoverName: row20Name)
                + [["op": "children", "id": 1, "ids": [20]]])
            session.publishFillForTests(1, replace, lease: session.runtime.completionLease)

            let lifted = p.menus.context.lift(owner)
            let pop20 = try XCTUnwrap(p.views[26])
            let preview20 = try XCTUnwrap(p.views[27])
            XCTAssertEqual(p.pool.parks, 1, "row 10 parked during layOut (row20Name=\(row20Name))")
            XCTAssertEqual(p.pool.takes, 1)
            XCTAssertTrue(pop20 === pop10, "row 20 reused row 10's popover view (row20Name=\(row20Name))")
            XCTAssertTrue(preview20 === preview10, "row 20 reused row 10's preview view (row20Name=\(row20Name))")
            XCTAssertNil(lifted, "lift must refuse a rebound popover after layOut (row20Name=\(row20Name))")
            XCTAssertNil(owner.preview, "owner must not adopt row 20's preview (row20Name=\(row20Name))")
            XCTAssertTrue(preview20.superview === pop20.container, "row 20's preview must stay in row 20's popover (row20Name=\(row20Name))")

            // Positive control: opening a fresh context menu on row 20 without replacement lifts row 20's preview.
            if row20Name == "preview-10" {
                p.menus.context.reset()
                p.menus.context.sync()
                let freshIx = try XCTUnwrap(source.interactions.compactMap { $0 as? UIContextMenuInteraction }.first)
                let freshConfig = try XCTUnwrap(p.menus.context.contextMenuInteraction(freshIx, configurationForMenuAtLocation: .zero))
                defer { withExtendedLifetime(freshConfig) {} }
                let freshOwner = try XCTUnwrap(p.menus.context.open)
                let shown = try XCTUnwrap(p.menus.context.lift(freshOwner))
                XCTAssertTrue(preview20.superview === shown.view)
            }
        }
    }

    /// Reviewer A (round 16) #3: an enabled button targeting an `inert` content popover outside any
    /// list opens it (matching HTML and `origin/main`), while `showPopover` keeps its inert guard.
    func testEnabledButtonOpensInertContentPopover() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        let p = Presenter()
        let controller = UIViewController()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        window.rootViewController = controller
        window.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "button",
             "props": ["popovertarget": "status", "accessibilityLabel": "Status"]],
            ["op": "create", "id": 11, "kind": "control",
             "props": ["type": "button", "popovertarget": "status", "accessibilityLabel": "Native Status"]],
            ["op": "create", "id": 20, "kind": "view", "handlers": ["toggle"],
             "props": ["popover": "auto", "id": "status", "inert": "true"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["text": "Ready"]],
            ["op": "children", "id": 20, "ids": [21]],
            ["op": "roots", "ids": [10, 11, 20]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 11, "x": 140.0, "y": 0.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 20, "x": 0.0, "y": 60.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": 21, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
        ]))
        defer { p.menus.reset() }
        var toggleEvents: [String] = []
        p.onClipboard = { id, _, payload in toggleEvents.append("\(id):\(payload)") }

        let customButton = try XCTUnwrap(p.views[10])
        let nativeButton = try XCTUnwrap(p.views[11])
        let status = try XCTUnwrap(p.views[20])
        XCTAssertTrue(status.inert)

        // Custom button activation opens the inert popover.
        p.menus.invoke(customButton)
        XCTAssertTrue(p.menus.isOpen(status), "enabled custom button must open inert content popover")
        XCTAssertTrue(p.menus.agentOpen[status.id]?.popover === status)
        XCTAssertFalse(status.isHidden)
        waitForMainQueue()
        XCTAssertEqual(toggleEvents, ["20:closed,open"])

        // Toggle closes it again.
        toggleEvents.removeAll()
        p.menus.invoke(customButton)
        XCTAssertFalse(p.menus.isOpen(status))
        waitForMainQueue()
        XCTAssertEqual(toggleEvents, ["20:open,closed"])

        // Native button activation also opens the inert popover.
        toggleEvents.removeAll()
        p.menus.invoke(nativeButton)
        XCTAssertTrue(p.menus.isOpen(status), "enabled native button must open inert content popover")
        waitForMainQueue()
        XCTAssertEqual(toggleEvents, ["20:closed,open"])

        // Programmatic `showPopover` still keeps its pre-existing inert refusal.
        p.menus.drop(status.id)
        waitForMainQueue()
        p.menus.action("showPopover", ["status"])
        XCTAssertFalse(p.menus.isOpen(status), "showPopover preserves pre-existing inert guard")
    }

    /// Reviewer A (round 17) #1: a confirmation validates row 10's selected action before calling
    /// `resumeAfterRouteDismissal()`; when the next queued dialog opens a sheet whose synchronous
    /// `layOut` applies a pending list fill that parks row 10 and reuses the action view for row 20,
    /// the press must not dispatch to row 20.
    func testConfirmationActionValidatesIncarnationAcrossResumeAfterRouteDismissal() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "a confirmation alert's dismissal completes in a scene's window")
        }
        func confirmRow(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops += [
                ["op": "create", "id": base + 6, "kind": "view",
                 "props": ["semanticTag": "dialog", "accessibilityRole": "alertdialog",
                           "id": "confirm-\(base)", "accessibilityLabel": "Delete row \(base)?"]],
                ["op": "create", "id": base + 7, "kind": "text", "props": ["text": "Delete row \(base)?"]],
                ["op": "create", "id": base + 8, "kind": "button", "handlers": ["press"],
                 "props": ["commandfor": "confirm-\(base)", "command": "close",
                           "destructive": "true", "accessibilityLabel": "Delete"]],
                ["op": "create", "id": base + 9, "kind": "button",
                 "props": ["commandfor": "confirm-\(base)", "command": "close", "accessibilityLabel": "Cancel"]],
                ["op": "children", "id": base + 6, "ids": [base + 7, base + 8, base + 9]],
                ["op": "children", "id": base, "ids": [base + 1, base + 2, base + 6]],
                ["op": "frame", "id": base + 6, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
                ["op": "frame", "id": base + 7, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
                ["op": "frame", "id": base + 8, "x": 0.0, "y": 30.0, "w": 100.0, "h": 40.0],
                ["op": "frame", "id": base + 9, "x": 110.0, "y": 30.0, "w": 100.0, "h": 40.0],
            ]
            return ops
        }
        let nextDialogOps: [[String: Any]] = [
            ["op": "create", "id": 400, "kind": "view",
             "props": ["semanticTag": "dialog", "accessibilityRole": "alertdialog",
                       "id": "next-dlg", "accessibilityLabel": "Next"]],
            ["op": "create", "id": 401, "kind": "text", "props": ["text": "Queued"]],
            ["op": "create", "id": 402, "kind": "button", "handlers": ["press"],
             "props": ["commandfor": "next-dlg", "command": "close", "accessibilityLabel": "OK"]],
            ["op": "create", "id": 403, "kind": "button",
             "props": ["commandfor": "next-dlg", "command": "close", "accessibilityLabel": "Cancel"]],
            ["op": "children", "id": 400, "ids": [401, 402, 403]],
            ["op": "frame", "id": 400, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
            ["op": "frame", "id": 401, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 402, "x": 0.0, "y": 30.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 403, "x": 110.0, "y": 30.0, "w": 100.0, "h": 40.0],
        ]

        let session = ExactApp.shared.makeSession(label: "pool-confirm-resume")
        let p = session.presenter
        let controller = UIViewController()
        let hosted = UIWindow(windowScene: scene)
        hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        hosted.rootViewController = controller
        hosted.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        window = hosted
        defer {
            p.menus.reset()
            waitFor("presented confirmation/sheet dismisses") { controller.presentedViewController == nil }
            session.destroy()
        }

        p.apply(wireBatch([collections([(10, 10)]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + confirmRow(10, y: 0) + nextDialogOps
            + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 400]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        // Open row 10's confirmation and queue a second dialog behind it.
        p.dialogCommand("showModal", "confirm-10")
        waitFor("row 10 confirmation presents") {
            (controller.presentedViewController as? UIAlertController)?.title == "Delete row 10?" && !p.menus.inTransition
        }
        p.dialogCommand("showModal", "next-dlg")
        let nextDialog = try XCTUnwrap(p.views[400])
        XCTAssertEqual(p.menus.openModally(nextDialog), true)

        // Reshape the queued dialog into a sheet so resuming it runs `layOut(nextDialog)`.
        p.apply(wireBatch(destroy([401, 402, 403]) + [
            ["op": "create", "id": 405, "kind": "view"],
            ["op": "children", "id": 400, "ids": [405]],
            ["op": "props", "id": 400, "set": [String: String](), "clear": ["accessibilityRole"]],
            ["op": "frame", "id": 405, "x": 0.0, "y": 0.0, "w": 240.0, "h": 120.0],
        ]))
        XCTAssertEqual(p.menus.openModally(nextDialog), true)

        // Replace row 10 with same-shaped row 20 synchronously during `layOut(nextDialog)` inside `resumeAfterRouteDismissal`.
        let replace = wireBatch([collections([(20, 20)])] + destroy(Array(10...19)) + confirmRow(20, y: 60)
            + [["op": "children", "id": 1, "ids": [20]]])
        var replaced = false
        session.onApplyForTests = { [weak p, weak session] _ in
            guard !replaced else { return }
            replaced = true
            session?.onApplyForTests = nil
            p?.apply(replace)
        }

        let delete10 = try XCTUnwrap(p.views[18])
        XCTAssertEqual(p.menus.activate(delete10), true)
        waitFor("queued sheet laid out and replaced row 10") {
            replaced && p.views[28] != nil && p.dialogHost.isOpen(nextDialog) && !p.menus.inTransition
        }
        waitForMainQueue()

        let delete20 = try XCTUnwrap(p.views[28])
        XCTAssertTrue(replaced)
        XCTAssertEqual(p.pool.parks, 1, "row 10 parked during queued sheet layout")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(delete20 === delete10, "row 20 reused row 10's parked Delete action view")
        XCTAssertTrue(pressed.isEmpty, "row 10's confirmation must not dispatch Delete to row 20: \(pressed)")

        // Positive control: confirming row 20 without replacing it still dispatches row 20's Delete.
        p.dialogCommand("close", "next-dlg")
        waitFor("queued sheet closes") { controller.presentedViewController == nil && !p.menus.inTransition }
        p.dialogCommand("showModal", "confirm-20")
        waitFor("row 20 confirmation presents") {
            (controller.presentedViewController as? UIAlertController)?.title == "Delete row 20?" && !p.menus.inTransition
        }
        XCTAssertEqual(p.menus.activate(delete20), true)
        waitFor("row 20 confirmation dismisses") { controller.presentedViewController == nil && !p.menus.inTransition }
        waitForMainQueue()
        XCTAssertEqual(pressed, [28], "unreplaced row 20 confirmation still dispatches its Delete action")
    }

    /// Reviewer A (round 17) #2: Shift+F10 (`contextMenuKey`) runs `contextmenu` synchronously; if
    /// row 10's handler moves focus outside the list and replaces row 10 with same-shaped row 20,
    /// `contextMenuKey` must not open row 20's context menu on the reused view.
    func testContextMenuKeyValidatesSourceIncarnationAcrossContextmenuHandler() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        func ctxRow(_ base: Int, y: Double, popoverName: String) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[0]["handlers"] = ["contextmenu"]
            ops[0]["props"] = ["testId": "row-\(base)", "tabIndex": "0", "contextPopover": popoverName]
            return ops
        }
        let outsideOps: [[String: Any]] = [
            ["op": "create", "id": 300, "kind": "button",
             "props": ["tabIndex": "0", "accessibilityLabel": "Outside"]],
            ["op": "frame", "id": 300, "x": 0.0, "y": 320.0, "w": 120.0, "h": 40.0],
        ]
        let p = previewListFixture(outsideOps + sharedContextMenuOps("ctx-10", id: 400)
            + sharedContextMenuOps("ctx-20", id: 410) + ctxRow(10, y: 0, popoverName: "ctx-10"),
            roots: [1, 300, 400, 410])
        defer { p.menus.reset() }

        let row10 = try XCTUnwrap(p.views[10])
        let outside = try XCTUnwrap(p.views[300])
        XCTAssertTrue(row10.becomeFirstResponder())
        XCTAssertTrue(p.focusedNode === row10)

        var contextEvents: [UInt32] = []
        p.onClipboard = { [weak self, weak p, weak outside] id, kind, _ in
            guard kind == 10 else { return }
            contextEvents.append(id)
            guard let self, let p, let outside, id == 10 else { return }
            XCTAssertTrue(outside.becomeFirstResponder())
            p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...15))
                + ctxRow(20, y: 60, popoverName: "ctx-20") + [["op": "children", "id": 1, "ids": [20]]]))
        }

        XCTAssertTrue(p.contextMenuKey())
        let row20 = try XCTUnwrap(p.views[20])
        XCTAssertEqual(contextEvents, [10])
        XCTAssertEqual(p.pool.parks, 1, "row 10 parked after moving focus outside the list")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(row20 === row10, "row 20 reused row 10's parked view")
        XCTAssertNil(p.menus.context.open, "Shift+F10 on row 10 must not open row 20's context menu")
        XCTAssertFalse(p.menus.focus.suspended, "focus must not be set aside for row 20's menu")
        XCTAssertFalse(row20.interactions.contains { $0 is UIEditMenuInteraction },
                       "keyboard edit menu interaction must not attach to row 20")

        // Positive control: Shift+F10 on row 20 without replacing it opens row 20's context menu.
        XCTAssertTrue(row20.becomeFirstResponder())
        XCTAssertTrue(p.focusedNode === row20)
        XCTAssertTrue(p.contextMenuKey())
        XCTAssertEqual(contextEvents, [10, 20])
        XCTAssertTrue(p.menus.context.open?.source === row20)
        XCTAssertTrue(p.menus.context.open?.popover === p.views[410])
    }

    /// Reviewer A (round 17) #3: when a queued dialog in `pendingConfirmations` fails to open because
    /// sheet layout parked row 10 and rebound its dialog view to row 20's same-shaped popover, the
    /// failure branch of `resumeAfterRouteDismissal()` must not emit `open: false` to row 20.
    func testFailedQueuedConfirmationRevalidatesIncarnationBeforeCloseToggle() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "a confirmation alert's dismissal completes in a scene's window")
        }
        func dialogRow10() -> [[String: Any]] {
            var ops = customMenuRowOps(10, y: 0)
            ops += [
                ["op": "create", "id": 16, "kind": "view",
                 "props": ["semanticTag": "dialog", "accessibilityRole": "alertdialog",
                           "id": "dlg-10", "accessibilityLabel": "Row 10"]],
                ["op": "create", "id": 17, "kind": "text", "props": ["text": "Row 10"]],
                ["op": "create", "id": 18, "kind": "button", "handlers": ["press"],
                 "props": ["commandfor": "dlg-10", "command": "close", "accessibilityLabel": "OK"]],
                ["op": "create", "id": 19, "kind": "button",
                 "props": ["commandfor": "dlg-10", "command": "close", "accessibilityLabel": "Cancel"]],
                ["op": "children", "id": 16, "ids": [17, 18, 19]],
                ["op": "children", "id": 10, "ids": [11, 12, 16]],
                ["op": "frame", "id": 16, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
                ["op": "frame", "id": 17, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
                ["op": "frame", "id": 18, "x": 0.0, "y": 30.0, "w": 100.0, "h": 40.0],
                ["op": "frame", "id": 19, "x": 110.0, "y": 30.0, "w": 100.0, "h": 40.0],
            ]
            return ops
        }
        func popoverRow20() -> [[String: Any]] {
            var ops = customMenuRowOps(20, y: 60)
            ops += [
                ["op": "create", "id": 26, "kind": "view", "handlers": ["toggle"],
                 "props": ["popover": "auto", "id": "pop-20"]],
                ["op": "create", "id": 27, "kind": "view"],
                ["op": "children", "id": 26, "ids": [27]],
                ["op": "children", "id": 20, "ids": [21, 22, 26]],
                ["op": "frame", "id": 26, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
                ["op": "frame", "id": 27, "x": 0.0, "y": 0.0, "w": 240.0, "h": 120.0],
            ]
            return ops
        }
        let externalOps: [[String: Any]] = [
            ["op": "create", "id": 300, "kind": "view",
             "props": ["semanticTag": "dialog", "accessibilityRole": "alertdialog",
                       "id": "confirm-300", "accessibilityLabel": "First"]],
            ["op": "create", "id": 301, "kind": "text", "props": ["text": "Blocking alert"]],
            ["op": "create", "id": 302, "kind": "button", "handlers": ["press"],
             "props": ["commandfor": "confirm-300", "command": "close", "accessibilityLabel": "OK"]],
            ["op": "create", "id": 303, "kind": "button",
             "props": ["commandfor": "confirm-300", "command": "close", "accessibilityLabel": "Cancel"]],
            ["op": "children", "id": 300, "ids": [301, 302, 303]],
            ["op": "frame", "id": 300, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
            ["op": "frame", "id": 301, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 302, "x": 0.0, "y": 30.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 303, "x": 110.0, "y": 30.0, "w": 100.0, "h": 40.0],
            ["op": "create", "id": 320, "kind": "view", "handlers": ["toggle"],
             "props": ["popover": "auto", "accessibilityRole": "alertdialog",
                       "id": "pop-320", "accessibilityLabel": "Queued Popover"]],
            ["op": "create", "id": 321, "kind": "text", "props": ["text": "Queued"]],
            ["op": "create", "id": 322, "kind": "button", "handlers": ["press"],
             "props": ["popovertarget": "pop-320", "popovertargetaction": "hide", "accessibilityLabel": "Go"]],
            ["op": "children", "id": 320, "ids": [321, 322]],
            ["op": "frame", "id": 320, "x": 0.0, "y": 0.0, "w": 240.0, "h": 140.0],
            ["op": "frame", "id": 321, "x": 0.0, "y": 0.0, "w": 200.0, "h": 24.0],
            ["op": "frame", "id": 322, "x": 0.0, "y": 30.0, "w": 100.0, "h": 40.0],
        ]

        let session = ExactApp.shared.makeSession(label: "pool-queued-fail")
        let p = session.presenter
        let controller = UIViewController()
        let hosted = UIWindow(windowScene: scene)
        hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        hosted.rootViewController = controller
        hosted.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        window = hosted
        defer {
            p.menus.reset()
            waitFor("presented confirmation dismisses") { controller.presentedViewController == nil }
            session.destroy()
        }

        p.apply(wireBatch([collections([(10, 10)]),
            ["op": "create", "id": 1, "kind": "list", "style": ["overflow_y": "scroll"]]]
            + dialogRow10() + externalOps
            + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1, 300, 320]],
               ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
               ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))
        var toggleEvents: [String] = []
        p.onClipboard = { id, kind, payload in
            if kind == 50 { toggleEvents.append("\(id):\(payload)") }
        }

        // Open the blocking alert and queue row 10's dialog behind it.
        p.dialogCommand("showModal", "confirm-300")
        waitFor("blocking alert presents") {
            (controller.presentedViewController as? UIAlertController)?.title == "First" && !p.menus.inTransition
        }
        p.dialogCommand("showModal", "dlg-10")
        let dialog10 = try XCTUnwrap(p.views[16])
        XCTAssertEqual(p.menus.openModally(dialog10), true)

        // Reshape row 10's dialog into a sheet matching row 20's popover subtree shape.
        p.apply(wireBatch(destroy([17, 18, 19]) + [
            ["op": "create", "id": 117, "kind": "view"],
            ["op": "children", "id": 16, "ids": [117]],
            ["op": "props", "id": 16, "set": [String: String](), "clear": ["accessibilityRole"]],
            ["op": "frame", "id": 117, "x": 0.0, "y": 0.0, "w": 240.0, "h": 120.0],
        ]))
        XCTAssertEqual(p.menus.openModally(dialog10), true)

        // Replace row 10 with row 20 (same shape, popover with toggle) synchronously during `layOut(dialog10)`.
        let replace = wireBatch([collections([(20, 20)])] + destroy([10, 11, 12, 13, 14, 15, 16, 117])
            + popoverRow20() + [["op": "children", "id": 1, "ids": [20]]])
        var replaced = false
        session.onApplyForTests = { [weak p, weak session] _ in
            guard !replaced else { return }
            replaced = true
            session?.onApplyForTests = nil
            p?.apply(replace)
        }

        p.dialogCommand("close", "confirm-300")
        waitFor("queued dialog attempted sheet layout and replaced row 10") {
            replaced && p.views[26] != nil && controller.presentedViewController == nil && !p.menus.inTransition
        }
        waitForMainQueue()

        let pop20 = try XCTUnwrap(p.views[26])
        XCTAssertTrue(replaced)
        XCTAssertEqual(p.pool.parks, 1, "row 10 parked during queued sheet layout")
        XCTAssertEqual(p.pool.takes, 1)
        XCTAssertTrue(pop20 === dialog10, "row 20's popover reused row 10's parked dialog view")
        XCTAssertFalse(p.dialogHost.owns(pop20))
        XCTAssertFalse(p.menus.isOpen(pop20))
        XCTAssertTrue(toggleEvents.isEmpty,
                      "failed queued presentation must not emit close toggle to rebound row 20 popover: \(toggleEvents)")

        // Positive control: a live queued popover that fails to reopen still emits its close toggle.
        p.dialogCommand("showModal", "confirm-300")
        waitFor("blocking alert presents again") {
            (controller.presentedViewController as? UIAlertController)?.title == "First" && !p.menus.inTransition
        }
        p.menus.action("showPopover", ["pop-320"])
        waitForMainQueue()
        XCTAssertEqual(toggleEvents, ["320:closed,open"])
        toggleEvents.removeAll()
        p.apply(wireBatch([["op": "props", "id": 322, "set": ["disabled": "true"], "clear": [String]()]]))
        p.dialogCommand("close", "confirm-300")
        waitFor("failed live queued popover resolves") {
            controller.presentedViewController == nil && !p.menus.inTransition
        }
        waitForMainQueue()
        XCTAssertEqual(toggleEvents, ["320:open,closed"],
                       "live queued popover whose reopen failed still emits close toggle")
    }

    /// Reviewer A (round 21): tapping a loading label inside a zoomable photo viewer defers the
    /// single tap across `ScrollZoom.doubleTapWait`. Replacing only the label during that window
    /// must still deliver one press to the surviving parent while keeping the vanished label from
    /// activating an outer invoker; when the touched child survives, both press and invoker run.
    func testDeferredSingleTapSurvivesReplacedChildLabel() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "zoomable scroller fixture uses a hosted window scene")
        }
        let p = Presenter()
        let controller = UIViewController()
        let hosted = UIWindow(windowScene: scene)
        hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
        hosted.rootViewController = controller
        hosted.makeKeyAndVisible()
        p.viewport.frame = controller.view.bounds
        controller.view.addSubview(p.viewport)
        window = hosted
        defer { p.menus.reset() }

        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "button",
             "props": ["popovertarget": "pop-5"], "style": ["appearance": "none"]],
            ["op": "create", "id": 2, "kind": "scroll",
             "style": ["overflow_x": "auto", "overflow_y": "auto", "min_zoom": 1, "max_zoom": 4]],
            ["op": "create", "id": 10, "kind": "view", "handlers": ["press"]],
            ["op": "create", "id": 11, "kind": "text", "props": ["text": "Loading..."]],
            ["op": "create", "id": 6, "kind": "view", "props": ["popover": "auto", "id": "pop-5"]],
            ["op": "create", "id": 7, "kind": "text", "props": ["text": "Details"]],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 2, "ids": [10]],
            ["op": "children", "id": 5, "ids": [2]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "roots", "ids": [5, 6]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "content", "id": 2, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 10, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 11, "x": 20.0, "y": 20.0, "w": 160.0, "h": 40.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 160.0, "h": 44.0],
        ]))

        let zoom = try XCTUnwrap(p.views[2]?.extras?.zoom, "zoomable scroller installed zoom")
        XCTAssertEqual(zoom.doubleTap?.isEnabled, true)
        let viewer = try XCTUnwrap(p.views[10])
        let pop5 = try XCTUnwrap(p.views[6])
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        weak var weakLabel: NodeView?
        autoreleasepool {
            let label = p.views[11]!
            weakLabel = label
            let tap = TestTouch(label)
            label.touchesBegan([tap], with: nil)
            label.touchesEnded([tap], with: nil)
        }
        XCTAssertNotNil(zoom.heldPress, "single tap on loading label waits on double-tap window")
        XCTAssertEqual(pressed, [])

        // Replace only the loading label with the photo while the parent stays mounted and enabled.
        autoreleasepool {
            p.apply(wireBatch([
                ["op": "destroy", "id": 11],
                ["op": "create", "id": 12, "kind": "image", "props": ["testId": "photo"]],
                ["op": "children", "id": 10, "ids": [12]],
                ["op": "frame", "id": 12, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ]))
        }
        XCTAssertNil(weakLabel, "replaced loading label deallocated before deferred tap ran")
        XCTAssertTrue(p.views[10] === viewer, "parent view survived untouched")

        waitFor("deferred single tap window elapses") { zoom.heldPress == nil }
        waitForMainQueue()
        XCTAssertEqual(pressed, [10], "surviving parent receives one press after child label is replaced")
        XCTAssertFalse(p.menus.isOpen(pop5), "vanished child does not activate outer invoker")

        // Positive control: when the touched child survives, both parent press and invoker run.
        let photo = try XCTUnwrap(p.views[12])
        let tap2 = TestTouch(photo)
        photo.touchesBegan([tap2], with: nil)
        photo.touchesEnded([tap2], with: nil)
        XCTAssertNotNil(zoom.heldPress)
        waitFor("surviving child deferred single tap runs") { zoom.heldPress == nil && pressed == [10, 10] }
        waitForMainQueue()
        XCTAssertEqual(pressed, [10, 10])
        XCTAssertTrue(p.menus.isOpen(pop5), "surviving touched child still activates outer invoker")
    }

    /// Reviewer A (round 22): tapping pressable row 10 (its body, a child label, a native button
    /// inside it, or two simultaneous touches) beside its untouched custom menu button when the
    /// list's `pointerdown` replaces row 10 with same-shaped row 20 via the pool must cancel the
    /// touch before UIKit delivers `touchesBegan` to the rebound view, so lifting never presses row 20.
    func testListPointerDownReplacingRowDoesNotPressReplacementRow() throws {
        if ExactEnv.agentPaints { throw XCTSkip("the agent paints the popover (D4)") }
        guard let scene = hostedWindowScene() else {
            throw missing("scene", "custom menu overlay fixture uses a hosted window scene")
        }
        func rowOps(_ base: Int, y: Double) -> [[String: Any]] {
            var ops = customMenuRowOps(base, y: y)
            ops[0] = ["op": "create", "id": base, "kind": "view", "handlers": ["press"], "props": ["testId": "row-\(base)"]]
            ops.removeAll { $0["op"] as? String == "children" && $0["id"] as? Int == base }
            ops += [
                ["op": "create", "id": base + 6, "kind": "text", "props": ["text": "Row \(base)"]],
                ["op": "create", "id": base + 7, "kind": "control", "handlers": ["press"],
                 "props": ["type": "button", "title": "Add \(base)"]],
                ["op": "children", "id": base, "ids": [base + 6, base + 7, base + 1, base + 2]],
                ["op": "frame", "id": base + 6, "x": 12.0, "y": 10.0, "w": 100.0, "h": 40.0],
                ["op": "frame", "id": base + 7, "x": 120.0, "y": 10.0, "w": 80.0, "h": 40.0],
            ]
            return ops
        }

        for targetKind in ["row", "delayedRow", "child", "nativeButton", "twoTouches"] {
            let p = Presenter(), controller = UIViewController(), hosted = UIWindow(windowScene: scene)
            hosted.frame = CGRect(x: 0, y: 0, width: 400, height: 600)
            hosted.rootViewController = controller; hosted.makeKeyAndVisible()
            p.viewport.frame = controller.view.bounds; controller.view.addSubview(p.viewport)
            window = hosted
            defer { p.menus.reset() }

            p.apply(wireBatch([collections([(10, 10)]),
                ["op": "create", "id": 1, "kind": "list", "handlers": ["pointerdown", "pointerup"],
                 "style": ["overflow_y": "scroll"]]]
                + rowOps(10, y: 0)
                + [["op": "children", "id": 1, "ids": [10]], ["op": "roots", "ids": [1]],
                   ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
                   ["op": "content", "id": 1, "w": 300.0, "h": 2000.0]]))

            let list = try XCTUnwrap(p.views[1])
            let observer = try XCTUnwrap(list.gestureRecognizers?.compactMap { $0 as? PointerRecognizer }.first)
            let row10 = try XCTUnwrap(p.views[10]), body10 = try XCTUnwrap(p.views[16])
            let nativeButton = try XCTUnwrap(p.controls.controls[17] as? NativeButtonIOS)
            XCTAssertNotNil(p.views[11]?.subviews.compactMap { $0 as? MenuButton }.first)
            let oldIncarnation = row10.incarnation
            let hitView: UIView = targetKind == "child" ? body10 : targetKind == "nativeButton" ? nativeButton : row10

            var pressed: [UInt32] = [], replaced = false
            p.onPress = { pressed.append($0) }
            p.onPointer = { id, phase, _ in
                guard id == 1, phase == .down, !replaced else { return }
                replaced = true
                p.apply(wireBatch([self.collections([(20, 20)])] + self.destroy(Array(10...17)) + rowOps(20, y: 0)
                    + [["op": "children", "id": 1, "ids": [20]]]))
            }

            let touch = TestTouch(hitView), secondTouch = TestTouch(hitView), event = UIEvent()
            let downTouches: Set<UITouch> = targetKind == "twoTouches" ? [touch, secondTouch] : [touch]
            observer.touchesBegan(downTouches, with: event)
            XCTAssertEqual(p.pool.parks, 1, "\(targetKind): row 10 parked")
            XCTAssertEqual(p.pool.takes, 1, "\(targetKind): row 20 reused row 10's views")
            XCTAssertTrue(p.views[20] === row10, "\(targetKind): replacement row 20 shares hit view")
            XCTAssertNotEqual(row10.incarnation, oldIncarnation)
            for t in downTouches { XCTAssertTrue(p.cancelledPressTouches.contains(t), "\(targetKind): touch cancelled") }

            if targetKind == "delayedRow" {
                // UIScrollView (`delaysContentTouches`) flushes `touchesBegan`/`touchesEnded` after `observer.touchesEnded`.
                observer.touchesEnded(downTouches, with: event)
                hitView.touchesBegan([touch], with: nil)
                XCTAssertFalse(row10.pressed, "delayed content touch must not arm replacement row")
                hitView.touchesEnded([touch], with: nil)
                XCTAssertEqual(pressed, [], "delayed content touch must not press replacement row")
                waitForMainQueue()
                XCTAssertFalse(p.cancelledPressTouches.contains(touch), "cancelled touch cleared on next turn")
            } else {
                for t in downTouches { hitView.touchesBegan([t], with: nil) }
                XCTAssertFalse(row10.pressed || nativeButton.isHighlighted, "\(targetKind): replacement must not arm")
                observer.touchesEnded(downTouches, with: event)
                for t in downTouches { hitView.touchesEnded([t], with: nil) }
                XCTAssertEqual(pressed, [], "\(targetKind): lifting after replacement must not press row 20")
            }

            // Positive control: a fresh tap on surviving row 20 still presses normally.
            observer.reset()
            let touch2 = TestTouch(hitView), event2 = UIEvent()
            observer.touchesBegan([touch2], with: event2)
            XCTAssertFalse(p.cancelledPressTouches.contains(touch2), "\(targetKind): surviving hit stays live")
            if targetKind == "nativeButton" {
                observer.touchesEnded([touch2], with: event2)
            } else {
                hitView.touchesBegan([touch2], with: nil)
                observer.touchesEnded([touch2], with: event2)
                hitView.touchesEnded([touch2], with: nil)
                XCTAssertEqual(pressed, [20], "\(targetKind): fresh tap on row 20 presses normally")
            }
        }
    }
}
#endif
