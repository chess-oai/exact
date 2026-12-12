#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit
@testable import ExactSurfaces

/// The iOS agent at a world's canvas, on `SurfaceControlTests`' fixture.
/// UIKit, so a simulator runs it: bun host/apple/build.mjs --test --ios
final class SurfaceControlIOSTests: XCTestCase {
    override class func setUp() { super.setUp(); ExactSurfaces.install() } // LLP 1047.001 D4

    private final class CanvasTouch: UITouch {
        let target: UIView
        var point: CGPoint
        init(_ point: CGPoint, on target: UIView) { self.point = point; self.target = target; super.init() }
        override var view: UIView? { target }
        override func location(in view: UIView?) -> CGPoint { view.map { $0.convert(point, from: nil) } ?? point }
        override func previousLocation(in view: UIView?) -> CGPoint { location(in: view) }
    }

    func testCanvasKeepsBothTouchesThroughMovesAndUps() {
        let (s, canvas, _) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let first = CanvasTouch(CGPoint(x: 130, y: 80), on: canvas)
        let second = CanvasTouch(CGPoint(x: 160, y: 110), on: canvas)
        controlEvents = []

        canvas.touchesBegan([first], with: nil)
        canvas.touchesBegan([second], with: nil)
        first.point.x += 10; second.point.x += 10
        canvas.touchesMoved([first, second], with: nil)
        canvas.touchesEnded([first], with: nil)
        canvas.touchesEnded([second], with: nil)

        let pointers = controlEvents.filter { $0["t"] as? String == "pointer" }
        XCTAssertEqual(pointers.compactMap { $0["phase"] as? String }, ["down", "down", "move", "move", "up", "up"])
        let idsByPhase = Dictionary(grouping: pointers, by: { $0["phase"] as? String ?? "" })
        for phase in ["down", "move", "up"] {
            XCTAssertEqual(Set(idsByPhase[phase, default: []].compactMap { $0["id"] as? Int }), Set([1, 2]), "both fingers reach \(phase)")
        }
        XCTAssertFalse(pointers.contains { $0["phase"] as? String == "cancel" })

        controlEvents = []
        let third = CanvasTouch(CGPoint(x: 130, y: 80), on: canvas)
        let fourth = CanvasTouch(CGPoint(x: 160, y: 110), on: canvas)
        canvas.touchesBegan([third, fourth], with: nil)
        canvas.touchesEnded([third, fourth], with: nil)
        XCTAssertEqual(controlEvents.compactMap { $0["phase"] as? String }, ["down", "down", "up", "up"], "one callback also delivers both contacts")
        withExtendedLifetime(window) {}
    }

    func testChildOfSurfaceControlForwardsMoveUpAndCancel() {
        let (s, _, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let child = NodeView(id: 102, kind: "text", presenter: s.presenter)
        child.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        jump.addSubview(child); s.presenter.views[102] = child
        controlEvents = []

        let released = CanvasTouch(CGPoint(x: 20, y: 20), on: child)
        child.touchesBegan([released], with: nil)
        released.point.x += 5
        child.touchesMoved([released], with: nil)
        child.touchesEnded([released], with: nil)

        let cancelled = CanvasTouch(CGPoint(x: 30, y: 20), on: child)
        child.touchesBegan([cancelled], with: nil)
        child.touchesCancelled([cancelled], with: nil)

        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "control" }
            .compactMap { $0["phase"] as? String }, ["down", "move", "up", "down", "cancel"])
        XCTAssertTrue(s.surfaceHost.entries[100]?.controls.isEmpty == true, "no control remains held")
        withExtendedLifetime(window) {}
    }

    func testOverflowChildOfSurfaceControlKeepsEditingOnRelease() throws {
        let (s, _, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let child = NodeView(id: 102, kind: "text", presenter: s.presenter)
        child.frame = CGRect(x: 110, y: 10, width: 40, height: 40)
        jump.addSubview(child); s.presenter.views[102] = child
        let input = NodeView(id: 103, kind: "input", presenter: s.presenter)
        input.frame = CGRect(x: 0, y: 150, width: 100, height: 34)
        s.presenter.root.addSubview(input); s.presenter.views[103] = input
        let field = try XCTUnwrap(input.field)
        XCTAssertTrue(field.becomeFirstResponder())
        let point = child.convert(CGPoint(x: 10, y: 10), to: nil)
        let hit = try XCTUnwrap(window.hitTest(window.convert(point, from: nil), with: nil))
        XCTAssertTrue(hit === child, "the overflow child must be UIKit's actual hit")
        controlEvents = []
        let touch = CanvasTouch(point, on: hit)
        child.touchesBegan([touch], with: nil)
        child.touchesEnded([touch], with: nil)
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "control" }.compactMap { $0["phase"] as? String }, ["down", "up"])
        XCTAssertTrue(field.isFirstResponder, "the surface control's release leaves editing as an in-bounds release does")
        withExtendedLifetime(window) {}
    }

    private final class Key: UIKey {
        var chars = " "
        var usage: UIKeyboardHIDUsage = .keyboardSpacebar
        override var characters: String { chars }
        override var charactersIgnoringModifiers: String { chars }
        override var keyCode: UIKeyboardHIDUsage { usage }
        override var modifierFlags: UIKeyModifierFlags { [] }
    }
    private final class Press: UIPress {
        let value = Key()
        convenience init(chars: String, usage: UIKeyboardHIDUsage) {
            self.init(); value.chars = chars; value.usage = usage
        }
        override var key: UIKey? { value }
    }

    /// A hardware Space at a focused canvas reaches its world as a down and
    /// a release; at a surface control (Jump) it presses the control and the
    /// world hears no key. Every release asks the controls first; one no
    /// control holds still reaches the world.
    func testSpaceAtACanvasIsReleasedAndAtAControlPressesIt() {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        for _ in 0..<2 {
            let press = Press()
            canvas.pressesBegan([press], with: nil)
            canvas.pressesEnded([press], with: nil)
        }
        let keys = controlEvents.filter { $0["t"] as? String == "key" }
        XCTAssertEqual(keys.compactMap { $0["code"] as? String }, ["Space", "Space", "Space", "Space"])
        XCTAssertEqual(keys.compactMap { $0["down"] as? Bool }, [true, false, true, false])
        XCTAssertEqual(keys.compactMap { $0["repeat"] as? Bool }, [false, false, false, false])

        XCTAssertTrue(jump.becomeFirstResponder())
        controlEvents = []
        let press = Press()
        jump.pressesBegan([press], with: nil)
        jump.pressesBegan([press], with: nil)
        jump.pressesEnded([press], with: nil)
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "control" }.compactMap { $0["phase"] as? String }, ["down", "up"],
                       "a second down while the control holds the key sends nothing")
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "key" }, "the control took the key")
        withExtendedLifetime(window) {}
    }

    func testDriverModUsesCommandOnApple() throws {
        let chord = try XCTUnwrap(KeyCodes.driverChord("Shift+Mod+K"))
        XCTAssertEqual(KeyCodes.split(chord).key, "K")
        XCTAssertEqual(KeyCodes.modifierPresses(chord).map(\.key), ["Shift", "Meta"])
        XCTAssertEqual(KeyCodes.driverChord("Mod++"), "Meta++")
        for invalid in ["Mod", "Mod+", "Mod+Mod+K", "Control+Mod+K", "Mod+Meta+K"] {
            XCTAssertNil(KeyCodes.driverChord(invalid))
        }
    }

    /// b6 review B6: a chord the iOS agent types at a world's canvas is split
    /// before the keyboard's route; nothing taking it, the world hears its key.
    func testAgentChordAtACanvasReachesTheWorldByItsKey() {
        let (s, _, _) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        controlEvents = []
        let reply = s.agentInstance.type(["id": 100, "key": "Shift+KeyO"])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertEqual(controlEvents.compactMap { $0["code"] as? String }, ["KeyO", "KeyO"])
        withExtendedLifetime(window) {}
    }

    /// A HUD button over a world takes no focus from a tap, a finger's or
    /// the agent's, as UIKit's take none: the world keeps the keyboard and
    /// is never blurred, so held keys stay held. A native button's
    /// activation and the agent's tap on it do the same.
    func testATappedHUDButtonLeavesTheKeyboardWithItsWorld() throws {
        let (s, canvas, button) = SurfaceControlTests().fixture(); defer { s.destroy() }
        button.props["action"] = nil; button.handlers = ["press"]
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        let touch: Set<UITouch> = [UITouch()]
        button.touchesBegan(touch, with: nil); button.touchesEnded(touch, with: nil)
        let reply = s.agentInstance.tap(["op": "tap", "id": Int(button.id)])
        XCTAssertNil(reply["error"], "\(reply)")
        XCTAssertFalse(button.isFirstResponder)
        let native = NodeView(id: 103, kind: "control", presenter: s.presenter)
        native.props["type"] = "button"; native.handlers = ["press"]; native.frame = CGRect(x: 100, y: 0, width: 80, height: 44)
        canvas.addSubview(native); s.presenter.views[103] = native
        native.activateNative()
        XCTAssertNil(s.agentInstance.tap(["op": "tap", "id": 103])["error"])
        XCTAssertFalse(native.isFirstResponder)
        XCTAssertTrue(canvas.isFirstResponder, "movement keys still reach the world")
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "the world is never blurred")
        withExtendedLifetime(window) {}
    }

    /// A surface control's focus from its touch (Jump, which forwards
    /// movement keys to its world) is touch focus, which a later autofocus
    /// may take, unless it held the focus already; and it stays through a HUD
    /// button's tap (Pause): a press ends only text editing.
    func testASurfaceControlsTouchFocusStaysThroughAHUDTap() throws {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let pause = NodeView(id: 103, kind: "button", presenter: s.presenter)
        pause.handlers = ["press"]; pause.frame = CGRect(x: 100, y: 100, width: 80, height: 44)
        canvas.addSubview(pause); s.presenter.views[103] = pause
        XCTAssertTrue(jump.becomeFirstResponder())
        XCTAssertTrue(jump.focusSurfacePointer())
        XCTAssertFalse(jump.focusedBySurfaceTouch, "a touch keeps the focus Tab or focus(id) gave it the app's")
        _ = jump.resignFirstResponder()
        XCTAssertTrue(jump.focusSurfacePointer())
        XCTAssertTrue(jump.isFirstResponder && jump.focusedBySurfaceTouch, "the touch's focus")
        let touch: Set<UITouch> = [UITouch()]
        pause.touchesBegan(touch, with: nil); pause.touchesEnded(touch, with: nil)
        XCTAssertNil(s.agentInstance.tap(["op": "tap", "id": 103])["error"])
        XCTAssertTrue(jump.isFirstResponder, "movement keys still reach the world through Jump")
        withExtendedLifetime(window) {}
    }

    /// A HUD button that asked for focus (a tabindex) keeps the focus its
    /// tap gave it, as any node that asked does: nothing hands it back.
    func testAHUDButtonThatAskedForFocusKeepsIt() throws {
        let (s, canvas, button) = SurfaceControlTests().fixture(); defer { s.destroy() }
        button.props["action"] = nil; button.handlers = ["press"]; button.props["tabIndex"] = "0"
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        XCTAssertTrue(canvas.becomeFirstResponder())
        let touch: Set<UITouch> = [UITouch()]
        button.touchesBegan(touch, with: nil); button.touchesEnded(touch, with: nil)
        XCTAssertTrue(button.isFirstResponder)
        XCTAssertFalse(canvas.isFirstResponder)
        withExtendedLifetime(window) {}
    }

    func testCanvasTouchSurvivesTappingSurfaceControl() {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let stick = CanvasTouch(CGPoint(x: 140, y: 120), on: canvas)
        let tap = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        controlEvents = []

        canvas.touchesBegan([stick], with: nil)
        XCTAssertTrue(canvas.isFirstResponder)
        stick.point.x += 12
        canvas.touchesMoved([stick], with: nil)

        jump.touchesBegan([tap], with: nil)
        XCTAssertTrue(jump.isFirstResponder)
        jump.touchesEnded([tap], with: nil)
        waitForMainQueue()

        stick.point.x += 12
        canvas.touchesMoved([stick], with: nil)
        canvas.touchesEnded([stick], with: nil)

        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "focus moving to a surface control inside the canvas must not blur it")
        let pointers = controlEvents.filter { $0["t"] as? String == "pointer" }
        XCTAssertEqual(pointers.compactMap { $0["phase"] as? String }, ["down", "move", "move", "up"])
        XCTAssertEqual(Set(pointers.compactMap { $0["id"] as? Int }), Set([1]))
        let controls = controlEvents.filter { $0["t"] as? String == "control" }
        XCTAssertEqual(controls.compactMap { $0["phase"] as? String }, ["down", "up"])
        withExtendedLifetime(window) {}
    }

    func testHeldSurfaceControlSurvivesCanvasFocusAndSecondControlTap() {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let move = NodeView(id: 102, kind: "button", presenter: s.presenter)
        move.props["action"] = "move"
        move.frame = CGRect(x: 0, y: 100, width: 100, height: 100)
        canvas.addSubview(move); s.presenter.views[102] = move
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let stick = CanvasTouch(CGPoint(x: 40, y: 140), on: move)
        let miss = CanvasTouch(CGPoint(x: 150, y: 150), on: canvas)
        let tap = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        controlEvents = []

        move.touchesBegan([stick], with: nil)
        stick.point.y -= 10
        move.touchesMoved([stick], with: nil)
        canvas.touchesBegan([miss], with: nil)
        canvas.touchesEnded([miss], with: nil)
        XCTAssertTrue(canvas.isFirstResponder)
        jump.touchesBegan([tap], with: nil)
        jump.touchesEnded([tap], with: nil)
        waitForMainQueue()

        stick.point.y -= 10
        move.touchesMoved([stick], with: nil)
        move.touchesEnded([stick], with: nil)

        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" })
        let movePhases = controlEvents.filter { $0["t"] as? String == "control" && $0["name"] as? String == "move" }
            .compactMap { $0["phase"] as? String }
        XCTAssertEqual(movePhases, ["down", "move", "move", "up"])
        let jumpPhases = controlEvents.filter { $0["t"] as? String == "control" && $0["name"] as? String == "jump" }
            .compactMap { $0["phase"] as? String }
        XCTAssertEqual(jumpPhases, ["down", "up"])
        withExtendedLifetime(window) {}
    }

    func testLeavingCanvasOrSurfaceControlForExternalFocusOrEditorBlurs() throws {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let external = NodeView(id: 102, kind: "button", presenter: s.presenter)
        external.frame = CGRect(x: 0, y: 210, width: 80, height: 40)
        s.presenter.root.addSubview(external); s.presenter.views[102] = external
        let innerInput = NodeView(id: 103, kind: "input", presenter: s.presenter)
        innerInput.frame = CGRect(x: 110, y: 110, width: 80, height: 34)
        canvas.addSubview(innerInput); s.presenter.views[103] = innerInput
        let innerField = try XCTUnwrap(innerInput.field)

        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(external.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "leaving canvas for external focus blurs")

        XCTAssertTrue(jump.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(external.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "leaving a surface control for external focus blurs")

        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(innerField.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "focusing an editable input inside the canvas blurs")
        withExtendedLifetime(window) {}
    }

    func testHeldPointerControlSurvivesExternalEditorAndKeyboardControlBlurs() throws {
        let (s, _, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 260))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let externalButton = NodeView(id: 102, kind: "button", presenter: s.presenter)
        externalButton.frame = CGRect(x: 0, y: 210, width: 80, height: 40)
        s.presenter.root.addSubview(externalButton); s.presenter.views[102] = externalButton
        let externalInput = NodeView(id: 103, kind: "input", presenter: s.presenter)
        externalInput.frame = CGRect(x: 90, y: 210, width: 100, height: 34)
        s.presenter.root.addSubview(externalInput); s.presenter.views[103] = externalInput
        let externalField = try XCTUnwrap(externalInput.field)

        let hold = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        controlEvents = []
        jump.touchesBegan([hold], with: nil)
        XCTAssertTrue(externalField.becomeFirstResponder())
        waitForMainQueue()
        hold.point.x += 10
        jump.touchesMoved([hold], with: nil)
        jump.touchesEnded([hold], with: nil)
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "an editor outside the canvas keeps a held pointer control")
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "control" }.compactMap { $0["phase"] as? String }, ["down", "move", "up"])

        XCTAssertTrue(jump.becomeFirstResponder())
        controlEvents = []
        let space = Press()
        jump.pressesBegan([space], with: nil)
        XCTAssertTrue(externalButton.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "control" && $0["phase"] as? String == "cancel" })
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "a keyboard-held control does not suppress blur on external focus")
        withExtendedLifetime(window) {}
    }

    func testSameTurnInnerEditorRoundTripAndNestedCanvasBlur() throws {
        let (s, canvas, _) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 200))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let innerInput = NodeView(id: 102, kind: "input", presenter: s.presenter)
        innerInput.frame = CGRect(x: 110, y: 110, width: 80, height: 34)
        canvas.addSubview(innerInput); s.presenter.views[102] = innerInput
        let innerField = try XCTUnwrap(innerInput.field)

        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(innerField.becomeFirstResponder())
        XCTAssertTrue(canvas.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "returning to the canvas in the same turn must not erase an inner editor blur")

        let nested = NodeView(id: 200, kind: "canvas", presenter: s.presenter)
        nested.frame = CGRect(x: 10, y: 110, width: 80, height: 80)
        canvas.addSubview(nested); s.presenter.views[200] = nested
        let entry = CanvasesHost.Entry(view: nested, name: "nested", values: Data("[]".utf8))
        entry.id = 2; entry.wantsInput = true; entry.module = s.surfaceHost.modules[""]
        s.surfaceHost.entries[200] = entry
        nested.canvasInput = CanvasInputHost(view: nested)

        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(nested.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "focusing a nested input canvas blurs the enclosing canvas")

        let radio = NodeView(id: 104, kind: "control", presenter: s.presenter)
        radio.props["type"] = "radio"; radio.frame = CGRect(x: 110, y: 60, width: 30, height: 30)
        canvas.addSubview(radio); s.presenter.views[104] = radio
        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(radio.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "blur" }, "focusing an in-canvas radio blurs the canvas")

        let innerArea = NodeView(id: 105, kind: "textarea", presenter: s.presenter)
        innerArea.frame = CGRect(x: 110, y: 150, width: 80, height: 40)
        canvas.addSubview(innerArea); s.presenter.views[105] = innerArea
        let textView = try XCTUnwrap(innerArea.textArea)
        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        XCTAssertTrue(textView.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "blur" }.count, 1, "focusing an inner textarea sends exactly one blur")
        withExtendedLifetime(window) {}
    }

    func testUnfocusedHudRemovalKeepsTouchAndExternalFocusReleasesHeldKey() throws {
        let (s, canvas, jump) = SurfaceControlTests().fixture(); defer { s.destroy() }
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 200, height: 260))
        s.presenter.viewport.frame = window.bounds
        s.presenter.root.frame = window.bounds
        window.addSubview(s.presenter.viewport); window.makeKeyAndVisible()
        let externalInput = NodeView(id: 102, kind: "input", presenter: s.presenter)
        externalInput.frame = CGRect(x: 10, y: 210, width: 120, height: 34)
        s.presenter.root.addSubview(externalInput); s.presenter.views[102] = externalInput
        let externalField = try XCTUnwrap(externalInput.field)
        let hudLabel = NodeView(id: 103, kind: "text", presenter: s.presenter)
        hudLabel.frame = CGRect(x: 110, y: 10, width: 80, height: 24)
        canvas.addSubview(hudLabel); s.presenter.views[103] = hudLabel

        XCTAssertTrue(externalField.becomeFirstResponder())
        waitForMainQueue()
        controlEvents = []
        let drag = CanvasTouch(CGPoint(x: 140, y: 120), on: canvas)
        canvas.touchesBegan([drag], with: nil)
        XCTAssertTrue(externalField.isFirstResponder)
        s.presenter.apply(wireBatch([["op": "destroy", "id": Int(hudLabel.id)]]))
        waitForMainQueue()
        drag.point.x += 12
        canvas.touchesMoved([drag], with: nil)
        canvas.touchesEnded([drag], with: nil)
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "removing an unfocused HUD child must not blur an active touch drag")
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "pointer" }.compactMap { $0["phase"] as? String }, ["down", "move", "up"])

        XCTAssertTrue(canvas.becomeFirstResponder())
        controlEvents = []
        let keyW = Press(chars: "w", usage: .keyboardW)
        canvas.pressesBegan([keyW], with: nil)
        let hold = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        jump.touchesBegan([hold], with: nil)
        XCTAssertTrue(jump.controlKey("Space", down: true))
        XCTAssertTrue(externalField.becomeFirstResponder())
        waitForMainQueue()
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "held pointer control stays alive under external editor focus")
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "key" && $0["code"] as? String == "KeyW" }.compactMap { $0["down"] as? Bool }, [true, false], "held hardware key is released when focus leaves even while a pointer control is held")
        XCTAssertTrue(controlEvents.contains { $0["t"] as? String == "control" && $0["id"] as? Int == NodeView.spaceContact && $0["phase"] as? String == "cancel" }, "keyboard control contact cancels when focus leaves")
        hold.point.x += 10
        jump.touchesMoved([hold], with: nil)
        jump.touchesEnded([hold], with: nil)
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "control" && ($0["id"] as? Int ?? 0) < NodeView.firstReservedContact }.compactMap { $0["phase"] as? String }, ["down", "move", "up"])

        let hudGroup = NodeView(id: 199, kind: "row", presenter: s.presenter)
        hudGroup.frame = CGRect(x: 10, y: 110, width: 80, height: 80)
        canvas.addSubview(hudGroup); s.presenter.views[199] = hudGroup
        let innerCanvas = NodeView(id: 200, kind: "canvas", presenter: s.presenter)
        innerCanvas.frame = CGRect(x: 0, y: 0, width: 80, height: 80)
        hudGroup.addSubview(innerCanvas); s.presenter.views[200] = innerCanvas
        let innerEntry = CanvasesHost.Entry(view: innerCanvas, name: "nested", values: Data("[]".utf8))
        innerEntry.id = 2; innerEntry.wantsInput = true; innerEntry.module = s.surfaceHost.modules[""]
        s.surfaceHost.entries[200] = innerEntry
        innerCanvas.canvasInput = CanvasInputHost(view: innerCanvas)

        XCTAssertTrue(innerCanvas.becomeFirstResponder())
        waitForMainQueue()
        controlEvents = []
        let outerDrag = CanvasTouch(CGPoint(x: 150, y: 150), on: canvas)
        s.presenter.preventedTouches.add(outerDrag)
        canvas.touchesBegan([outerDrag], with: nil)
        XCTAssertTrue(innerCanvas.isFirstResponder, "prevented touch keeps focus on the nested canvas")
        s.presenter.apply(wireBatch([["op": "destroy", "id": 200], ["op": "destroy", "id": 199]]))
        waitForMainQueue()
        outerDrag.point.x += 10
        canvas.touchesMoved([outerDrag], with: nil)
        canvas.touchesEnded([outerDrag], with: nil)
        s.presenter.preventedTouches.remove(outerDrag)
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "blur" }, "destroying a focused nested canvas and its wrapper must not blur an unfocused outer canvas drag")
        XCTAssertEqual(controlEvents.filter { $0["t"] as? String == "pointer" }.compactMap { $0["phase"] as? String }, ["down", "move", "up"])

        XCTAssertTrue(externalField.becomeFirstResponder())
        waitForMainQueue()
        controlEvents = []
        let editorHold = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        jump.touchesBegan([editorHold], with: nil)
        XCTAssertTrue(s.surfaceHost.pressedControlKey("Space", down: true))
        jump.touchesEnded([editorHold], with: nil)
        XCTAssertTrue(s.surfaceHost.pressedControlKey("Space", down: false))
        let spacePhases = controlEvents.filter { $0["t"] as? String == "control" && $0["id"] as? Int == NodeView.spaceContact }
            .compactMap { $0["phase"] as? String }
        XCTAssertEqual(spacePhases, ["down", "up"], "Space pressed under external focus completes up after the pointer touch lifts")

        XCTAssertTrue(canvas.becomeFirstResponder())
        let externalButton = NodeView(id: 104, kind: "button", presenter: s.presenter)
        externalButton.frame = CGRect(x: 140, y: 210, width: 50, height: 34)
        s.presenter.root.addSubview(externalButton); s.presenter.views[104] = externalButton
        XCTAssertTrue(externalButton.becomeFirstResponder())
        let oldHost = try XCTUnwrap(canvas.canvasInput as? CanvasInputHost)
        oldHost.blurPending = true
        s.surfaceHost.destroy(view: canvas.id)
        let replacement = CanvasesHost.Entry(view: canvas, name: "world2", values: Data("[]".utf8))
        replacement.id = 3; replacement.wantsInput = true; replacement.module = s.surfaceHost.modules[""]
        s.surfaceHost.entries[canvas.id] = replacement
        canvas.canvasInput = CanvasInputHost(view: canvas)
        controlEvents = []
        let staleTouch = CanvasTouch(CGPoint(x: 40, y: 40), on: jump)
        XCTAssertFalse(oldHost.touches([staleTouch], phase: "down", source: jump), "a detached CanvasInputHost drops touch down after replacement")
        XCTAssertTrue(replacement.controls.isEmpty, "replacement surface receives no orphaned control contact")

        let clearedControl = NodeView(id: 105, kind: "button", presenter: s.presenter)
        clearedControl.frame = CGRect(x: 0, y: 0, width: 60, height: 60)
        canvas.addSubview(clearedControl); s.presenter.views[105] = clearedControl
        let liveHost = try XCTUnwrap(canvas.canvasInput as? CanvasInputHost)
        controlEvents = []
        let strayTouch = CanvasTouch(CGPoint(x: 20, y: 20), on: clearedControl)
        XCTAssertFalse(liveHost.touches([strayTouch], phase: "down", source: clearedControl), "a cleared control source does not fall through as a raw canvas touch")
        XCTAssertFalse(controlEvents.contains { $0["t"] as? String == "pointer" }, "non-canvas source never emits raw canvas pointer events")
        withExtendedLifetime(window) {}
    }
}
#endif
