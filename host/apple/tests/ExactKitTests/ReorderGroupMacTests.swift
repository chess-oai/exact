#if os(macOS)
import AppKit
import XCTest
@testable import ExactKit
@testable import ExactCollections

/// A grouped grip on a Mac (LLP 1094 stage 4): a ghost that follows a drag
/// in any direction into another grouped list, a drop that holds with the
/// ghost kept, the hold's end landing it, and the keys.
final class ReorderGroupMacTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactCollections.install() } // LLP 1047.001 D10
    private var window: NSWindow?
    override func tearDown() { window?.close(); window = nil }

    /// Two grouped lists side by side: 1 (row wrapper 2, grip 3, text 4)
    /// and 5 (row wrapper 6, grip 7).
    private func fixture(_ calls: ReorderGroupRecorder, gripLabel: String? = "Reorder") -> (Presenter, NodeView) {
        _ = NSApplication.shared
        let p = Presenter()
        p.viewport.frame = NSRect(x: 0, y: 0, width: 400, height: 300)
        p.reorderHost!.groupCalls = calls
        var gripProps = ["reorderFor": "col-a", "testId": "grip"]
        gripProps["accessibilityLabel"] = gripLabel
        let entry = { (list: Int, wrapper: Int, root: Int) -> [String: Any] in
            ["view": list, "revision": 1, "scrollSequence": 0, "count": 1, "totalExtent": 40,
             "rows": [["view": wrapper, "root": root, "epoch": 7]], "correction": NSNull()]
        }
        p.apply(wireBatch([
            ["op": "collections", "items": [entry(1, 2, 3), entry(5, 6, 7)]],
            ["op": "create", "id": 9, "kind": "view"],
            ["op": "create", "id": 1, "kind": "list", "props": ["id": "col-a", "reorderGroup": "cards"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 2, "kind": "view"],
            ["op": "create", "id": 3, "kind": "view", "props": gripProps],
            ["op": "create", "id": 4, "kind": "text", "props": ["text": "≡"]],
            ["op": "create", "id": 5, "kind": "list", "props": ["id": "col-b", "reorderGroup": "cards"], "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "create", "id": 7, "kind": "view", "props": ["reorderFor": "col-b"]],
            ["op": "children", "id": 9, "ids": [1, 5]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 5, "ids": [6]],
            ["op": "children", "id": 6, "ids": [7]],
            ["op": "roots", "ids": [9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 200.0],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 150.0, "h": 200.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 10.0, "w": 100.0, "h": 20.0],
            ["op": "frame", "id": 5, "x": 200.0, "y": 0.0, "w": 150.0, "h": 200.0],
            ["op": "frame", "id": 6, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 0.0, "y": 0.0, "w": 150.0, "h": 40.0],
            ["op": "content", "id": 1, "w": 150.0, "h": 200.0],
            ["op": "content", "id": 5, "w": 150.0, "h": 200.0]
        ]))
        let window = NSWindow(contentRect: p.viewport.frame, styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        self.window = window
        return (p, p.views[4]!)
    }
    private func event(_ type: NSEvent.EventType, _ view: NSView, down: CGFloat, right: CGFloat = 0) -> NSEvent {
        let at = view.convert(NSPoint(x: view.bounds.midX, y: view.bounds.midY), to: nil)
        return NSEvent.mouseEvent(with: type, location: NSPoint(x: at.x + right, y: at.y - down), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window!.windowNumber, context: nil,
            eventNumber: 1, clickCount: 1, pressure: 1)!
    }

    func testThePointerChoosesTheDestinationWhenTheGhostStillCoversTheSource() throws {
        let calls = ReorderGroupRecorder()
        let (presenter, _) = fixture(calls)
        let grip = try XCTUnwrap(presenter.views[3])
        let destination = try XCTUnwrap(presenter.views[5])
        let start = grip.convert(NSPoint(x: grip.bounds.maxX - 10, y: grip.bounds.midY), to: nil)
        let point = destination.convert(NSPoint(x: 5, y: destination.bounds.midY), to: nil)
        let hold = try XCTUnwrap(ReorderGroupHold(grip, point: start, ghost: true))
        XCTAssertTrue(hold.move(point))
        let ghost = try XCTUnwrap(hold.ghost)
        XCTAssertLessThan(ghost.frame.midX, destination.convert(destination.bounds, to: nil).minX)
        XCTAssertEqual(calls.log.last, "into 5")
        hold.cancel()
    }

    func testStateReadsOnlyAGroupedOp() {
        let op: [String: Any] = ["op": "reorder", "group": true, "token": "18446744073709551615", "list": 1, "wrapper": 2,
            "phase": "settling", "ending": "timeout", "target": 5, "row": 6, "dispatched": true]
        let state = ReorderGroupState(op)
        XCTAssertEqual(state?.token, UInt64.max)
        XCTAssertEqual(state?.ending, "timeout")
        XCTAssertEqual(state?.row, 6)
        var plain = op; plain["group"] = nil
        XCTAssertNil(ReorderGroupState(plain), "Arrange's own op is not the group's")
        XCTAssertEqual(ReorderGroupStep(key: "ArrowRight"), .nextList)
        XCTAssertEqual(ReorderGroupStep.actions.map(\.0), ["Move earlier", "Move later", "Move to previous list", "Move to next list"])
    }

    func testADragInAnyDirectionLiftsAGhostThatHoldsUntilTheMoveShows() throws {
        let calls = ReorderGroupRecorder()
        let (p, text) = fixture(calls)
        text.mouseDown(with: event(.leftMouseDown, text, down: 0))
        text.mouseDragged(with: event(.leftMouseDragged, text, down: 0, right: 3))
        XCTAssertEqual(calls.log, [], "inside the slop nothing is recognized")
        text.mouseDragged(with: event(.leftMouseDragged, text, down: 0, right: 20))
        XCTAssertEqual(calls.log.first, "begin 3 ghost", "a sideways move lifts a grouped grip")
        let hold = try XCTUnwrap(p.reorderHost!.group)
        let ghost = try XCTUnwrap(hold.ghost)
        XCTAssertTrue(ghost.view.superview != nil, "the ghost is in the window's top layer")
        // The pointer crosses into the second list.
        NSApp.sendEvent(event(.leftMouseDragged, text, down: 10, right: 220))
        XCTAssertEqual(calls.log.last, "into 5")
        NSApp.sendEvent(event(.leftMouseUp, text, down: 10, right: 220))
        XCTAssertEqual(calls.log.suffix(2), ["into 5", "drop"])
        XCTAssertEqual(hold.state.phase, "holding")
        XCTAssertTrue(p.reorderHost!.group === hold, "a hold keeps the ghost and the pin")
        XCTAssertNotNil(hold.ghost?.view.superview)
        // Escape does nothing while holding: its send is out.
        p.reorders.mouse.cancel()
        XCTAssertFalse(calls.log.contains("cancel"))
        p.views[1]?.applyProps(set: ["id": "backlog"], clear: [])
        p.reorders.cancel("backlog")
        XCTAssertEqual(hold.state.phase, "holding")
        XCTAssertFalse(calls.log.contains("cancel"))
        // The answer showed the move: the ghost lands on the row, then the session finishes.
        let landed = expectation(description: "the ghost lands, then the session finishes")
        hold.observe(ReorderGroupState(calls.state("settling", target: 5, row: 6, ending: "landed", dispatched: true).ops[0].payload))
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.8) { landed.fulfill() }
        wait(for: [landed], timeout: 2)
        XCTAssertEqual(calls.log.last, "finish")
        XCTAssertNil(p.reorderHost!.group)
        XCTAssertNil(ghost.view.superview, "the ghost is gone")
    }

    func testTheListCanCancelWhileTheMouseIsStillDown() throws {
        let calls = ReorderGroupRecorder(), (p, grip) = fixture(calls)
        p.views[1]?.applyProps(set: ["id": "backlog"], clear: [])
        p.views[3]?.applyProps(set: ["reorderFor": "backlog"], clear: [])
        p.views[5]?.applyProps(set: ["id": "done"], clear: [])
        p.views[7]?.applyProps(set: ["reorderFor": "done"], clear: [])
        let mouse = p.reorders.mouse
        mouse.arm(grip, event: event(.leftMouseDown, grip, down: 0))
        XCTAssertTrue(mouse.drag(event(.leftMouseDragged, grip, down: 20)))
        XCTAssertTrue(mouse.drag(event(.leftMouseDragged, grip, down: 20, right: 220)))
        XCTAssertEqual(calls.log.last, "into 5")
        p.reorders.cancel("done")
        XCTAssertTrue(mouse.engaged)
        p.reorders.cancel("backlog")
        XCTAssertFalse(mouse.engaged)
        XCTAssertFalse(p.reorders.groupActive)
        XCTAssertFalse(mouse.drag(event(.leftMouseDragged, grip, down: 40)))
        XCTAssertFalse(mouse.up(event(.leftMouseUp, grip, down: 40)))
        XCTAssertTrue(calls.log.contains("cancel"))
        XCTAssertFalse(calls.log.contains("drop"))
    }

    func testADropReleasesThePointerWhileTheReorderHolds() throws {
        let calls = ReorderGroupRecorder()
        let (p, text) = fixture(calls)
        defer { p.reorderHost!.group?.abandon() }
        let parent = try XCTUnwrap(p.views[9])
        let target = try XCTUnwrap(p.views[5])
        parent.handlers = ["pointerdown", "pointermove", "pointerup"]
        target.handlers = ["hover"]
        var heard: [String] = [], hovered: [UInt32] = []
        p.onPointer = { id, phase, _ in heard.append("\(phase) \(id)") }
        p.onHover = { id, inside in if inside { hovered.append(id) } }

        text.mouseDown(with: event(.leftMouseDown, text, down: 0))
        text.mouseDragged(with: event(.leftMouseDragged, text, down: 0, right: 20))
        XCTAssertEqual(heard, ["down 9", "move 9"])
        XCTAssertEqual(p.pointerHeld, 9)
        XCTAssertTrue(p.pointerSource === text)
        let hold = try XCTUnwrap(p.reorderHost!.group)
        // The grouped contact's monitor consumes the up before any view sees it.
        NSApp.sendEvent(event(.leftMouseDragged, text, down: 10, right: 220))
        NSApp.sendEvent(event(.leftMouseUp, text, down: 10, right: 220))
        XCTAssertEqual(heard, ["down 9", "move 9", "up 9"])
        XCTAssertNil(p.pointerHeld)
        XCTAssertNil(p.pointerSource)
        XCTAssertTrue(p.pointerPath.isEmpty)
        XCTAssertEqual(hold.state.phase, "holding")
        XCTAssertTrue(p.reorderHost!.group === hold)
        XCTAssertNotNil(hold.ghost?.view.superview)

        heard = []
        p.trackPointer(event(.mouseMoved, target, down: 0))
        p.flushHoverMove()
        XCTAssertEqual(heard, ["move 9"])
        XCTAssertTrue(hovered.contains(5), "hover resumes before another click")

        heard = []
        target.mouseDown(with: event(.leftMouseDown, target, down: 0))
        target.mouseUp(with: event(.leftMouseUp, target, down: 0))
        XCTAssertEqual(heard, ["down 9", "up 9"])
        XCTAssertNil(p.pointerHeld)
    }

    func testTheKeysLiftStepAndDropWithoutAGhost() throws {
        let calls = ReorderGroupRecorder()
        calls.hold = false
        let (p, _) = fixture(calls)
        let grip = try XCTUnwrap(p.views[3])
        XCTAssertTrue(grip.reorderKeys)
        XCTAssertTrue(grip.acceptsFirstResponder, "a grouped grip is in the key view loop")
        XCTAssertTrue(grip.reorderKey(" "))
        XCTAssertNil(p.reorderHost!.group?.ghost)
        XCTAssertTrue(grip.reorderKey("ArrowRight"))
        XCTAssertTrue(grip.reorderKey("Enter"))
        XCTAssertEqual(calls.log, ["begin 3", "step 4", "drop", "finish"], "no ghost: it finishes as the hold ends")
        XCTAssertNil(p.reorderHost!.group)
    }

    func testAGroupedBoxGripIsOneAccessibilityButton() throws {
        let calls = ReorderGroupRecorder()
        calls.hold = false
        let (p, _) = fixture(calls)
        let grip = try XCTUnwrap(p.views[3])
        let elements = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        let matches = elements.filter { $0["testId"] as? String == "grip" }
        XCTAssertEqual(matches.count, 1)
        let element = try XCTUnwrap(matches.first)
        XCTAssertEqual(element["role"] as? String, "button")
        XCTAssertEqual(element["name"] as? String, "Reorder")
        XCTAssertFalse(elements.contains { $0["name"] as? String == "≡" })
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .button)
        XCTAssertEqual(grip.accessibilityAttributeValue(.role) as? String, grip.accessibilityRole()?.rawValue)
        XCTAssertEqual(grip.accessibilityAttributeValue(.roleDescription) as? String, grip.accessibilityRoleDescription())
        XCTAssertEqual(grip.accessibilityLabel(), "Reorder")
        XCTAssertTrue(grip.accessibilityChildren()?.isEmpty ?? true)

        XCTAssertEqual(try servedAccessibilityValue(grip, "AXRole") as? String, "AXButton")
        XCTAssertEqual(try servedAccessibilityValue(grip, "AXRoleDescription") as? String, NSAccessibility.Role.button.description(with: nil))
        XCTAssertEqual(try servedAccessibilityValue(grip, "AXDescription") as? String, "Reorder")
        XCTAssertNil(try servedAccessibilityValue(grip, "AXSubrole"))

        let actions = try XCTUnwrap(grip.accessibilityCustomActions())
        let moves = ["Move earlier", "Move later", "Move to previous list", "Move to next list"]
        XCTAssertEqual(actions.map(\.name), moves)
        let names = try offered(grip)
        for move in moves { XCTAssertTrue(names.contains { $0.contains(move) }, "\(move) is missing from \(names)") }
        let later = try XCTUnwrap(actions.first { $0.name == "Move later" })
        XCTAssertEqual(later.handler?(), true)
        XCTAssertEqual(calls.log, ["begin 3", "step 2", "drop", "finish"])

        p.views[7]?.handlers = ["press"]
        p.apply(wireBatch([
            ["op": "props", "id": 7, "set": ["id": "reset", "accessibilityLabel": "Reset"]],
            ["op": "props", "id": 4, "set": ["id": "caption", "text": "Reorder cards"]],
            ["op": "props", "id": 3, "set": ["accessibilityLabelledBy": "caption", "accessibilityActions": "reset"]]
        ]))
        XCTAssertEqual(grip.accessibilityRole(), .button)
        XCTAssertEqual(grip.accessibilityLabel(), "Reorder cards")
        XCTAssertEqual(grip.accessibilityCustomActions()?.map(\.name), moves + ["Reset"])
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["text": "Move this card"]]]))
        XCTAssertEqual(grip.accessibilityLabel(), "Move this card")
        grip.handlers = ["press"]
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .group)
        XCTAssertEqual(grip.accessibilityLabel(), "Move this card")
    }

    func testAGroupedBoxGripFollowsItsHandlersAndListGroup() throws {
        let (p, _) = fixture(ReorderGroupRecorder(), gripLabel: nil)
        let grip = try XCTUnwrap(p.views[3])
        XCTAssertEqual(grip.accessibilityRole(), .button)
        XCTAssertEqual(grip.accessibilityLabel(), "≡")
        grip.handlers = ["press"]
        XCTAssertFalse(grip.isAccessibilityElement())
        XCTAssertNotEqual(grip.accessibilityRole(), .button)
        XCTAssertNotEqual(grip.accessibilityAttributeValue(.role) as? String, "AXButton")
        grip.handlers = []
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .button)

        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["reorderGroup"]]]))
        XCTAssertFalse(grip.isAccessibilityElement())
        XCTAssertNotEqual(grip.accessibilityRole(), .button)
        XCTAssertNil(grip.accessibilityCustomActions())
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["reorderGroup": "cards"]]]))
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .button)

        XCTAssertEqual(grip.accessibilityLabel(), "≡")
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityRole": "group"]]]))
        XCTAssertEqual(grip.accessibilityRole(), .group)
        XCTAssertNil(grip.accessibilityLabel())

        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityRole": "img", "accessibilityLabel": "Reorder"]]]))
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .image)
    }

    func testADialogKeepsItsAccessibilityRoleWhenItIsAReorderGrip() throws {
        let (p, _) = fixture(ReorderGroupRecorder(), gripLabel: nil)
        let grip = try XCTUnwrap(p.views[3])
        XCTAssertEqual(grip.accessibilityRole(), .button)
        XCTAssertEqual(grip.accessibilityLabel(), "≡")
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["semanticTag": "dialog"]]]))
        XCTAssertNil(grip.accessibilityLabel())
        p.apply(wireBatch([["op": "props", "id": 3, "clear": ["reorderFor"]]]))
        let description = try XCTUnwrap(grip.accessibilityRoleDescription())
        let attributes: [NSAccessibility.Attribute] = [.role, .roleDescription, .subrole]
        let before = attributes.map { grip.accessibilityAttributeValue($0) as? String }
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["reorderFor": "col-a"]]]))
        XCTAssertTrue(grip.reorderKeys)
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .group)
        XCTAssertEqual(grip.accessibilitySubrole()?.rawValue, "AXApplicationDialog")
        XCTAssertEqual(grip.accessibilityRoleDescription(), description)
        XCTAssertEqual(attributes.map { grip.accessibilityAttributeValue($0) as? String }, before)
    }

    func testAPaintedListBoxGripIsAnAccessibilityButton() throws {
        _ = NSApplication.shared
        let plan = try XCTUnwrap(ProcessInfo.processInfo.environment["EXACT_GROUPED_SETTINGS_PLAN"])
        let session = ExactApp.shared.makeSession(label: "painted-reorder-actions")
        defer { session.destroy() }
        XCTAssertNil(session.boot(plan: try Data(contentsOf: URL(fileURLWithPath: plan)), size: CGSize(width: 400, height: 600)).error)
        let grip = try XCTUnwrap(session.presenter.views.values.first { $0.props["testId"] == "move-Privacy" })
        XCTAssertNotNil(grip.mountedReorderRow)
        XCTAssertTrue(grip.isAccessibilityElement())
        XCTAssertEqual(grip.accessibilityRole(), .button)
        XCTAssertEqual(grip.accessibilityLabel(), "Move Privacy")
        XCTAssertTrue(grip.accessibilityChildren()?.isEmpty ?? true)
        XCTAssertEqual(grip.accessibilityCustomActions()?.map(\.name), ["Move earlier", "Move later"])
    }

    func testAGripNamingAnotherListTakesNoKeysOrButtonRole() throws {
        let calls = ReorderGroupRecorder()
        let (p, _) = fixture(calls, gripLabel: nil)
        let grip = try XCTUnwrap(p.views[3])
        XCTAssertNotNil(grip.reorderGroupList)
        XCTAssertTrue(grip.reorderKeys)
        XCTAssertTrue(grip.acceptsFirstResponder)
        XCTAssertEqual(grip.accessibilityRole(), .button)

        // Pointing reorderFor at a different list id disqualifies the grip from keys, focus, and button role.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["reorderFor": "col-b"]]]))
        XCTAssertNil(grip.reorderGroupList)
        XCTAssertFalse(grip.reorderKeys)
        XCTAssertFalse(grip.acceptsFirstResponder)
        XCTAssertFalse(grip.isAccessibilityElement())
        XCTAssertFalse(grip.reorderKey(" "))
        XCTAssertTrue(calls.log.isEmpty)

        // Matching the enclosing list id again restores it; renaming the enclosing list drops it again.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["reorderFor": "col-a"]]]))
        XCTAssertTrue(grip.reorderKeys)
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["id": "renamed"]]]))
        XCTAssertNil(grip.reorderGroupList)
        XCTAssertFalse(grip.reorderKeys)
        XCTAssertFalse(grip.acceptsFirstResponder)
    }

    /// A grouped `section` or `article` grip becomes an implicit button matching the web,
    /// and `aria-pressed`, `aria-expanded`, `aria-selected`, and `aria-current` apply on it.
    func testSectionAndArticleGripsAndAriaButtonStatesMatchWeb() throws {
        let (p, _) = fixture(ReorderGroupRecorder())
        let grip = try XCTUnwrap(p.views[3])

        for tag in ["section", "article"] {
            p.apply(wireBatch([["op": "props", "id": 3, "set": ["semanticTag": tag]]]))
            XCTAssertTrue(grip.isAccessibilityElement(), tag)
            XCTAssertEqual(grip.accessibilityRole(), .button, tag)
            XCTAssertEqual(grip.accessibilityAttributeValue(.role) as? String, "AXButton", tag)
            XCTAssertNil(grip.accessibilitySubrole(), "\(tag) must not keep AXLandmarkRegion while acting as a grip button")
            XCTAssertNil(grip.accessibilityAttributeValue(.subrole), tag)
            XCTAssertEqual(grip.accessibilityLabel(), "Reorder", tag)
            XCTAssertEqual(grip.accessibilityCustomActions()?.count, 4, tag)
        }

        // aria-pressed, aria-expanded, aria-selected, aria-current on the implicit button.
        p.apply(wireBatch([["op": "props", "id": 3, "set": [
            "accessibilityPressed": "true",
            "accessibilityExpanded": "true",
            "accessibilitySelected": "true",
            "accessibilityCurrent": "page",
        ]]]))
        XCTAssertEqual(grip.accessibilityRole(), .checkBox)
        XCTAssertEqual(grip.accessibilitySubrole(), .toggle)
        XCTAssertEqual(grip.accessibilityValue() as? NSNumber, 1)
        XCTAssertEqual(grip.accessibilityAttributeValue(.role) as? String, "AXCheckBox")
        XCTAssertEqual(grip.accessibilityAttributeValue(.subrole) as? String, "AXToggle")
        XCTAssertEqual(grip.accessibilityAttributeValue(.value) as? NSNumber, 1)
        XCTAssertTrue(grip.isAccessibilitySelected())
        XCTAssertEqual(grip.accessibilityAttributeValue(.selected) as? Bool, true)
        XCTAssertEqual(grip.accessibilityAttributeValue(.expanded) as? Bool, true)
        XCTAssertEqual(grip.accessibilityAttributeValue(NSAccessibility.Attribute(rawValue: "AXARIACurrent")) as? String, "page")
        XCTAssertEqual(try servedAccessibilityValue(grip, "AXARIACurrent") as? String, "page")

        let elements = try XCTUnwrap(p.axElements(roots: [p.viewport])["elements"] as? [[String: Any]])
        let ax = try XCTUnwrap(elements.first { $0["testId"] as? String == "grip" })
        let states = try XCTUnwrap(ax["states"] as? [String: Any])
        XCTAssertEqual(ax["role"] as? String, "button")
        XCTAssertEqual(states["pressed"] as? Bool, true)
        XCTAssertEqual(states["expanded"] as? Bool, true)
        XCTAssertEqual(states["selected"] as? Bool, true)

        // Mixed pressed state reports value 2 / "mixed".
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["accessibilityPressed": "mixed"]]]))
        XCTAssertEqual(grip.accessibilityValue() as? NSNumber, 2)

        // Losing grip button eligibility (press handler) restores section's landmark subrole and clears derived toggle state.
        p.apply(wireBatch([["op": "props", "id": 3, "set": ["semanticTag": "section"]]]))
        grip.handlers = ["press"]
        XCTAssertEqual(grip.accessibilityRole(), .group)
        XCTAssertEqual(grip.accessibilitySubrole()?.rawValue, "AXLandmarkRegion")
        XCTAssertNil(grip.accessibilityValue())
        XCTAssertFalse(grip.isAccessibilitySelected())
    }
}
#endif
