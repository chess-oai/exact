// @ref LLP 1104 D6 — one native owner, independent of Keyboard navigation.
#if os(macOS)
import AppKit
import ObjectiveC
import XCTest
@testable import ExactKit
@testable import ExactControls
@testable import ExactCollections

final class NativeButtonFocusMacTests: XCTestCase {
    private var window: NSWindow!
    override func tearDown() { window?.close(); window = nil }

    private func fixture(_ firstProps: [String: String] = [:], firstHandlers: [String] = ["focus", "blur", "key", "keyup"]) throws -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        var face = ButtonFace(); face.title = "Focus"
        p.buttonFace = { _ in face }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.autorecalculatesKeyViewLoop = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["press", "key", "keyup"]],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 400, "h": 300],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "button", "id": "first"].merging(firstProps) { $1 }, "handlers": firstHandlers, "style": ["appearance": "auto"]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 120, "h": 30],
            ["op": "create", "id": 3, "kind": "button", "props": ["id": "bare"], "handlers": []],
            ["op": "frame", "id": 3, "x": 0, "y": 50, "w": 120, "h": 30],
            ["op": "create", "id": 4, "kind": "control", "props": ["type": "button", "id": "last"], "handlers": ["press"], "style": ["appearance": "auto"]],
            ["op": "frame", "id": 4, "x": 0, "y": 100, "w": 120, "h": 30],
            ["op": "children", "id": 1, "ids": [2, 3, 4]], ["op": "roots", "ids": [1]]]))
        p.flushKeyViewLoop()
        return p
    }
    private func key(_ chars: String, _ code: UInt16, flags: NSEvent.ModifierFlags = [], up: Bool = false) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(with: up ? .keyUp : .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                                     windowNumber: window.windowNumber, context: nil, characters: chars,
                                     charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code))
    }
    private func deliver(_ p: Presenter, _ event: NSEvent) {
        if !p.routeKey(event, focused: true, in: window) { window.sendEvent(event) }
    }

    func testBorderlessImageButtonsTabToAnImageShapedFocusRing() throws {
        let p = try fixture()
        let previous = KeyboardNavigation.agent
        KeyboardNavigation.agent = true
        defer { KeyboardNavigation.agent = previous }
        for symbol in ["plus", "xmark"] {
            p.buttonFace = { _ in
                var face = ButtonFace(); face.symbol = symbol; face.macos = "borderless"
                return face
            }
            p.controls.facesChanged()
            p.controls.sync()
            p.flushKeyViewLoop()
            let first = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
            let cell = try XCTUnwrap(first.cell as? NSButtonCell)
            XCTAssertTrue(window.makeFirstResponder(try XCTUnwrap(p.views[3])))
            deliver(p, try key("\t", 48, flags: .shift))
            XCTAssertTrue(window.firstResponder === first)
            XCTAssertEqual(first.focusRingType, .default)
            let imageRect = cell.imageRect(forBounds: first.bounds)
            XCTAssertFalse(imageRect.isEmpty)
            XCTAssertEqual(first.focusRingMaskBounds, imageRect, symbol)

            let hand = NSButton(image: try XCTUnwrap(NSImage(systemSymbolName: symbol, accessibilityDescription: nil)), target: nil, action: nil)
            hand.isBordered = false
            hand.font = NSFont.systemFont(ofSize: NSFont.systemFontSize(for: .regular))
            hand.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: hand.font!.pointSize, weight: .regular)
            hand.frame = first.frame
            let expected = try ringPixels(hand) {
                let cell = try XCTUnwrap(hand.cell as? NSButtonCell)
                cell.drawImage(try XCTUnwrap(hand.image), withFrame: cell.imageRect(forBounds: hand.bounds), in: hand)
            }
            let actual = try ringPixels(first) { first.drawFocusRingMask() }
            XCTAssertEqual(actual, expected, symbol)
        }
    }

    private func ringPixels(_ button: NSButton, draw: () throws -> Void) throws -> Data {
        let width = Int(ceil(button.bounds.width)) + 16, height = Int(ceil(button.bounds.height)) + 16
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        try bytes.withUnsafeMutableBytes { buffer in
            let context = try XCTUnwrap(CGContext(data: buffer.baseAddress, width: width, height: height, bitsPerComponent: 8,
                bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
            context.translateBy(x: 8, y: 8)
            NSFocusRingPlacement.only.set()
            try draw()
        }
        XCTAssertTrue(stride(from: 3, to: bytes.count, by: 4).contains { bytes[$0] > 0 }, "the ring must contain visible pixels")
        return Data(bytes)
    }

    /// LLP 1115.000 D7.2: Tab honours the Mac's Keyboard Navigation setting,
    /// read from AppKit where no drive or test says (this overrides only the
    /// process's AppKit query; it never changes the person's preferences).
    /// On, Tab and Shift-Tab reach each button, only its native owner in the
    /// loop. Off, no button is a key view, as an `NSButton` is none: the
    /// loop holds what takes keys of its own, and Tab from a button an
    /// action focused goes on to the next stop.
    func testTabHonoursKeyboardNavigationAndUsesOnlyTheNativeOwner() throws {
        _ = NSApplication.shared  // NSApp, read below before any fixture creates it
        XCTAssertNil(KeyboardNavigation.agent, "nothing stands in for the setting here: it is AppKit's answer")
        let method = try XCTUnwrap(class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.isFullKeyboardAccessEnabled)))
        let original = method_getImplementation(method)
        defer { method_setImplementation(method, original) }
        for enabled in [false, true] {
            let query: @convention(block) (AnyObject) -> Bool = { _ in enabled }
            let replacement = imp_implementationWithBlock(query)
            method_setImplementation(method, replacement)
            defer { method_setImplementation(method, original); imp_removeBlock(replacement) }
            XCTAssertEqual(NSApp.isFullKeyboardAccessEnabled, enabled)
            XCTAssertEqual(KeyboardNavigation.on, enabled)
            let p = try fixture()
            let first = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
            let bare = try XCTUnwrap(p.views[3])
            let last = try XCTUnwrap(p.controls.controls[4] as? NativeButtonMac)
            let page = try XCTUnwrap(p.views[1])
            XCTAssertTrue(first.acceptsFirstResponder, "focus() and autofocus reach it either way")
            XCTAssertEqual(first.canBecomeKeyView, enabled)
            XCTAssertEqual(bare.canBecomeKeyView, enabled)
            XCTAssertEqual(last.canBecomeKeyView, enabled)
            XCTAssertFalse(try XCTUnwrap(p.views[2]).acceptsFirstResponder)
            XCTAssertFalse(try XCTUnwrap(p.views[2]).canBecomeKeyView)
            XCTAssertTrue(page.canBecomeKeyView, "a box with key handlers takes keys of its own: a stop either way")
            XCTAssertEqual(first.focusRingType, .default)
            XCTAssertTrue(try XCTUnwrap(p.views[2]).focusRingMaskBounds.isEmpty)
            XCTAssertTrue(window.makeFirstResponder(first))
            if enabled {
                XCTAssertTrue(first.nextKeyView === bare)
                XCTAssertTrue(bare.nextKeyView === last)
                XCTAssertTrue(last.nextKeyView === page, "the pressable ancestor has its own independent stop")
                deliver(p, try key("\t", 48))
                XCTAssertTrue(window.firstResponder === bare)
                XCTAssertEqual(bare.focusRingMaskBounds, bare.bounds, "no own press handler needed")
                deliver(p, try key("\t", 48))
                XCTAssertTrue(window.firstResponder === last)
                deliver(p, try key("\t", 48, flags: .shift))
                XCTAssertTrue(window.firstResponder === bare)
                deliver(p, try key("\t", 48, flags: .shift))
                XCTAssertTrue(window.firstResponder === first)
            } else {
                XCTAssertTrue(p.viewport.nextValidKeyView === page, "the loop holds no button")
                deliver(p, try key("\t", 48))
                XCTAssertTrue(window.firstResponder === page, "Tab from a focused button that is no stop goes on to the next stop")
                XCTAssertTrue(window.makeFirstResponder(last))
                deliver(p, try key("\t", 48, flags: .shift))
                XCTAssertTrue(window.firstResponder === page, "and Shift-Tab to the one before")
            }
            window.close(); window = nil
        }
    }

    /// LLP 1104 D6 (amended 2026-11-05): `outline: none` takes AppKit's ring
    /// off a native button and a bare one, which still take the focus;
    /// unset, the ring is back.
    func testOutlineNoneTakesTheRingOffNativeAndBareButtons() throws {
        let p = try fixture()
        let first = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
        let bare = try XCTUnwrap(p.views[3])
        func outline(none: Bool) {
            let quiet: [String: Any] = none ? ["outline_style": "none"] : [:]
            p.apply(wireBatch([["op": "style", "id": 2, "style": quiet.merging(["appearance": "auto"]) { $1 }],
                               ["op": "style", "id": 3, "style": quiet]]))
        }
        XCTAssertTrue(window.makeFirstResponder(bare))
        bare.focusVisible = true
        XCTAssertEqual(bare.focusRingMaskBounds, bare.bounds)
        outline(none: true)
        XCTAssertEqual(first.focusRingType, .none)
        XCTAssertTrue(window.firstResponder === bare, "it keeps the focus")
        XCTAssertEqual(bare.focusRingMaskBounds, .zero)
        XCTAssertTrue(window.makeFirstResponder(first), "the native button still takes the focus")
        outline(none: false)
        XCTAssertEqual(first.focusRingType, .default)
        XCTAssertTrue(window.makeFirstResponder(bare))
        XCTAssertEqual(bare.focusRingMaskBounds, bare.bounds)
    }

    /// A negative `outline-offset` shrinks each axis of the ring's mask on its own (CSS UI 4 §3.4): on
    /// a 120 × 30 button, -20 points leaves 80 of its width and a point of its height, where an empty
    /// mask would take AppKit's ring off.
    func testANegativeOutlineOffsetCollapsingOneAxisKeepsTheRing() throws {
        let p = try fixture()
        let bare = try XCTUnwrap(p.views[3])
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["outline_offset": -20.0]]]))
        XCTAssertTrue(window.makeFirstResponder(bare))
        bare.focusVisible = true
        let ring = NSRect(x: 20, y: 14.5, width: 80, height: 1)
        XCTAssertEqual(bare.focusRingMaskBounds, ring)
        XCTAssertEqual(try XCTUnwrap(bare.focusRingOffsetPath(in: bare.bounds)).bounds, ring)

        // A `textarea` uses `exact.fieldFocus`: collapsing height keeps the 160 pt width and 2 * stroke height.
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "textarea", "style": ["outline_offset": -20.0]],
            ["op": "frame", "id": 5, "x": 0, "y": 150, "w": 200, "h": 30],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5]],
        ]))
        let areaNode = try XCTUnwrap(p.views[5])
        let area = try XCTUnwrap(areaNode.textArea)
        XCTAssertTrue(window.makeFirstResponder(area))
        areaNode.showFieldFocus(true)
        let fieldRing = try XCTUnwrap(areaNode.layer?.sublayers?.first { $0.name == "exact.fieldFocus" })
        XCTAssertEqual(fieldRing.frame, CGRect(x: 20, y: 13, width: 160, height: 4))
    }

    /// A pressable with `backgroundMaterial` and `overflow="hidden"` applies its overflow clip to
    /// `materialContent`, keeping its own layer unclipped so an outward `:focus-visible outline` shows.
    func testAMaterialPressableWithOverflowHiddenKeepsAuthoredFocusOutlineUnclipped() throws {
        let p = try fixture()
        let focusedOutline: [String: Any] = [
            "overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 10.0,
            "outline_style": "solid", "outline_width": 2.0, "outline_color": [255.0, 0, 0, 255],
            "looks": ["focus_visible": ["outline_style": "solid", "outline_width": 2.0, "outline_color": [255.0, 0, 0, 255]]],
        ]
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view", "props": ["backgroundMaterial": "ultra-thin"],
             "handlers": ["press"], "style": focusedOutline],
            ["op": "frame", "id": 10, "x": 20, "y": 150, "w": 120, "h": 40],
            ["op": "create", "id": 11, "kind": "view", "style": ["background_color": [0.0, 0, 255, 255]]],
            ["op": "frame", "id": 11, "x": -10, "y": -10, "w": 140, "h": 60],
            ["op": "children", "id": 10, "ids": [11]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 10]],
        ]))
        let node = try XCTUnwrap(p.views[10])
        let child = try XCTUnwrap(p.views[11])
        let material = try XCTUnwrap(node.materialView)
        let content = try XCTUnwrap(node.materialContent)
        XCTAssertTrue(child.isDescendant(of: material), "both-axis overflow keeps native material hosting")
        XCTAssertFalse(node.clipsToBounds, "node layer stays unclipped so outward focus outline shows")
        XCTAssertEqual(node.layer?.masksToBounds, false)
        XCTAssertEqual(node.layer?.cornerRadius ?? 0, 0, accuracy: 0.001)
        XCTAssertTrue(content.clipsToBounds, "materialContent carries the overflow clip")
        XCTAssertEqual(content.layer?.cornerRadius ?? 0, 10, accuracy: 0.001)
        XCTAssertTrue(window.makeFirstResponder(node))
        node.focusVisible = true
        let authored = try XCTUnwrap(node.layer?.sublayers?.first { $0.name == "exact.authoredFocus" } as? CAShapeLayer)
        let box = try XCTUnwrap(authored.path?.boundingBoxOfPath)
        XCTAssertLessThan(box.minX, 0)
        XCTAssertGreaterThan(box.maxX, node.bounds.maxX)

        // Removing the focus outline returns the clip to the node itself.
        p.apply(wireBatch([["op": "style", "id": 10, "style": ["overflow_x": "hidden", "overflow_y": "hidden", "border_radius": 10.0]]]))
        XCTAssertTrue(node.clipsToBounds)
        XCTAssertFalse(content.clipsToBounds)
    }

    /// Holding `:focus-visible` on an unfocused bare button with only `outline-offset` draws the
    /// platform focus ring at the authored offset, preserves base `outline="none"`, and removes
    /// the ring on release.
    func testHeldFocusVisibleWithOutlineOffsetAloneDrawsAndClearsPlatformRing() throws {
        defer { MainActor.assumeIsolated { HeldState.letGo(nil) } }
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "button", "props": ["id": "offset-only"],
             "style": ["looks": ["focus_visible": ["outline_offset": 4.0]]]],
            ["op": "frame", "id": 20, "x": 20, "y": 150, "w": 120, "h": 36],
            ["op": "create", "id": 21, "kind": "button", "props": ["id": "offset-base-none"],
             "style": ["outline_style": "none", "looks": ["focus_visible": ["outline_offset": 4.0]]]],
            ["op": "frame", "id": 21, "x": 20, "y": 200, "w": 120, "h": 36],
            ["op": "create", "id": 22, "kind": "button", "props": ["id": "restored"],
             "style": ["overflow_x": "hidden", "overflow_y": "hidden", "outline_style": "none",
                       "looks": ["focus_visible": ["outline_style": NSNull()]]]],
            ["op": "frame", "id": 22, "x": 20, "y": 250, "w": 120, "h": 36],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 20, 21, 22]],
        ]))
        let offsetOnly = try XCTUnwrap(p.views[20])
        let baseNone = try XCTUnwrap(p.views[21])
        let restored = try XCTUnwrap(p.views[22])

        XCTAssertNil(offsetOnly.layer?.sublayers?.first { $0.name == "exact.authoredFocus" })
        XCTAssertEqual(offsetOnly.hold("focus-visible", dropped: nil).held, "focus-visible")
        let ring = try XCTUnwrap(offsetOnly.layer?.sublayers?.first { $0.name == "exact.authoredFocus" } as? CAShapeLayer)
        XCTAssertEqual(ring.lineWidth, NodeView.exteriorRing, accuracy: 0.001)
        let box = try XCTUnwrap(ring.path?.boundingBoxOfPath)
        let expectedOutset = 4 + NodeView.exteriorRing / 2
        XCTAssertEqual(box.minX, -expectedOutset, accuracy: 0.01)
        XCTAssertEqual(box.maxX, offsetOnly.bounds.maxX + expectedOutset, accuracy: 0.01)
        _ = offsetOnly.hold(nil, dropped: nil)
        XCTAssertNil(offsetOnly.layer?.sublayers?.first { $0.name == "exact.authoredFocus" })

        XCTAssertEqual(baseNone.hold("focus-visible", dropped: nil).held, "focus-visible")
        XCTAssertNil(baseNone.layer?.sublayers?.first { $0.name == "exact.authoredFocus" }, "base outline=none suppresses the held platform ring")
        _ = baseNone.hold(nil, dropped: nil)

        XCTAssertTrue(restored.hasFocusOutline, ":focus-visible outline=unset moves overflow clip off self")
        XCTAssertFalse(restored.clipsToBounds)
        XCTAssertEqual(restored.layer?.masksToBounds, false)
        XCTAssertNotNil(restored.clipBox)
        XCTAssertEqual(restored.hold("focus-visible", dropped: nil).held, "focus-visible")
        XCTAssertNotNil(restored.layer?.sublayers?.first { $0.name == "exact.authoredFocus" }, ":focus-visible outline=unset restores the held platform ring")
        XCTAssertFalse(restored.clipsToBounds)
        XCTAssertEqual(restored.layer?.masksToBounds, false)
        _ = restored.hold(nil, dropped: nil)
        XCTAssertNil(restored.layer?.sublayers?.first { $0.name == "exact.authoredFocus" })
    }

    func testFocusBlurKeyAndCollectionReadsRelayToTheNodeOnce() throws {
        let p = try fixture()
        let first = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
        var focuses: [UInt32] = [], blurs: [UInt32] = [], keys: [UInt32] = []
        p.onFocus = { focuses.append($0) }; p.onBlur = { blurs.append($0) }
        p.onKey = { id, _ in keys.append(id) }
        p.focusElement(["first"])
        XCTAssertTrue(window.firstResponder === first)
        XCTAssertEqual(focuses, [2])
        XCTAssertTrue(p.focusedNode === p.views[2])
        XCTAssertEqual(p.listHost.focusedView(), 2)
        XCTAssertTrue(p.keyTarget(first) === p.views[2])
        p.focusElement(["first"])
        XCTAssertEqual(focuses, [2], "no second becomeFirstResponder")
        deliver(p, try key("x", 7))
        deliver(p, try key("x", 7, up: true))
        XCTAssertEqual(keys, [2, 1, 2, 1])
        p.blurElement(["last"])
        XCTAssertTrue(window.firstResponder === first)
        p.blurElement(["first"])
        XCTAssertEqual(blurs, [2])
        XCTAssertNil(p.focusedNode)
    }

    /// LLP 1115.000 D7.3: Space presses the focused control, once. Return is
    /// the default button's, and outside a dialog there is none: a merely
    /// focused button does nothing with it (DefaultButtonMacTests holds the
    /// default). A key the app prevented does nothing more.
    func testSpacePressesTheFocusedButtonOnceReturnDoesNotAndCancellationPreventsTheAction() throws {
        let p = try fixture()
        var pressed: [UInt32] = [], heard: [UInt32] = []
        p.onPress = { pressed.append($0) }
        p.onKey = { id, _ in heard.append(id) }
        for target in ["first", "bare", "last"] {
            p.focusElement([target])
            let count = pressed.count
            deliver(p, try key(" ", 49))
            deliver(p, try key(" ", 49, up: true))
            XCTAssertEqual(pressed.count, count + 1)
            XCTAssertEqual(pressed.last, target == "last" ? 4 : 1, "a handlerless button activates its ancestor")
            XCTAssertEqual(p.focusedNode?.props["id"], target, "activation preserves the button's owner")
            deliver(p, try key("\r", 36))
            deliver(p, try key("\r", 36, up: true))
            XCTAssertEqual(pressed.count, count + 1, "\(target): Return presses no merely focused button")
            XCTAssertEqual(p.focusedNode?.props["id"], target)
        }
        p.focusElement(["first"])
        p.onKey = { id, _ in heard.append(id); p.defaultPrevented = true }
        let count = pressed.count
        deliver(p, try key(" ", 49)); deliver(p, try key("\r", 36))
        XCTAssertEqual(pressed.count, count)
        XCTAssertEqual(heard.suffix(4), [2, 1, 2, 1])
    }

    func testAutofocusAndRestartRestoreTheNativeOwner() throws {
        let p = try fixture(["autofocus": "true"])
        let node = try XCTUnwrap(p.views[2]), button = try XCTUnwrap(p.controls.controls[2])
        XCTAssertTrue(window.firstResponder === button)
        let tree = "{\"roots\":[1],\"nodes\":[{\"id\":1,\"type\":\"view\",\"children\":[2,3,4]},{\"id\":2,\"parent\":1,\"type\":\"control\",\"children\":[]}]}"
        let kept = try XCTUnwrap(p.focusPlace(tree: tree))
        p.blurElement([])
        p.restoreFocus(kept, tree: tree)
        XCTAssertTrue(window.firstResponder === button)
        XCTAssertTrue(p.focusedNode === node)
        p.apply(wireBatch([["op": "children", "id": 1, "ids": [3, 4]], ["op": "destroy", "id": 2]]))
        XCTAssertNil(p.focusedNode, "a removed native owner is no logical focus")
        XCTAssertNil(p.listHost.focusedView())
    }

    func testRetainFocusKeepsThePreviousOwnerWhileAnAncestorHandlesThePress() throws {
        let p = try fixture(["retainFocus": "true"])
        var pressed: [UInt32] = []; p.onPress = { pressed.append($0) }
        p.focusElement(["bare"])
        try XCTUnwrap(p.controls.controls[2] as? NSButton).performClick(nil)
        XCTAssertTrue(window.firstResponder === p.views[3])
        XCTAssertEqual(pressed, [1])
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["retainFocus": "false"]],
                          ["op": "props", "id": 1, "set": ["retainFocus": "true"]]]))
        try XCTUnwrap(p.controls.controls[2] as? NSButton).performClick(nil)
        XCTAssertTrue(window.firstResponder === p.views[3])
        XCTAssertEqual(pressed, [1, 1])
    }

    func testNegativeTabIndexStillAllowsScriptFocusAndRestrictionsRefuseIt() throws {
        let p = try fixture(["tabIndex": "-1"])
        let button = try XCTUnwrap(p.controls.controls[2] as? NativeButtonMac)
        XCTAssertTrue(button.acceptsFirstResponder)
        XCTAssertFalse(button.canBecomeKeyView)
        p.focusElement(["first"])
        XCTAssertTrue(window.firstResponder === button)
        p.blurElement([])
        for prop in ["disabled", "inert"] {
            p.apply(wireBatch([["op": "props", "id": 2, "set": [prop: "true"]]]))
            XCTAssertFalse(button.acceptsFirstResponder)
            p.focusElement(["first"])
            XCTAssertFalse(window.firstResponder === button)
            p.apply(wireBatch([["op": "props", "id": 2, "set": [prop: "false"]]]))
        }
        try XCTUnwrap(p.views[2]).isHidden = true
        XCTAssertFalse(button.acceptsFirstResponder)
        p.focusElement(["first"])
        XCTAssertFalse(window.firstResponder === button)
    }

    private func valueFixture() throws -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        p.selectOptions = { _ in SelectMenu(options: [.init(value: "a", label: "Alpha", disabled: false),
                                                     .init(value: "b", label: "Beta", disabled: false)], chosen: 0) }
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 500, height: 400), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.autorecalculatesKeyViewLoop = false
        window.contentView = p.viewport
        var ops: [[String: Any]] = [
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "frame", "id": 1, "x": 0, "y": 0, "w": 500, "h": 400],
            ["op": "create", "id": 2, "kind": "button", "props": ["id": "before"]],
            ["op": "frame", "id": 2, "x": 0, "y": 0, "w": 160, "h": 30]]
        for (index, kind) in ["date", "time", "datetime-local", "select"].enumerated() {
            let id = index + 3
            let value = kind == "date" ? "2026-10-08" : kind == "time" ? "09:30" : kind == "select" ? "a" : "2026-10-08T09:30"
            ops.append(["op": "create", "id": id, "kind": "control", "props": ["id": kind, "type": kind, "value": value],
                        "handlers": ["focus", "blur", "key", "keyup"]])
            ops.append(["op": "frame", "id": id, "x": 0, "y": (index + 1) * 50, "w": 240, "h": 30])
        }
        ops += [["op": "create", "id": 7, "kind": "button", "props": ["id": "after"]],
                ["op": "frame", "id": 7, "x": 0, "y": 250, "w": 160, "h": 30],
                ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7]], ["op": "roots", "ids": [1]]]
        p.apply(wireBatch(ops)); p.flushKeyViewLoop()
        return p
    }

    func testDatesAndSelectTabThroughTheirNativeOwnersWithKeyboardNavigationOnAndOff() throws {
        let method = try XCTUnwrap(class_getInstanceMethod(NSApplication.self, #selector(getter: NSApplication.isFullKeyboardAccessEnabled)))
        let original = method_getImplementation(method)
        defer { method_setImplementation(method, original) }
        for enabled in [false, true] {
            let query: @convention(block) (AnyObject) -> Bool = { _ in enabled }
            let replacement = imp_implementationWithBlock(query)
            method_setImplementation(method, replacement)
            defer { method_setImplementation(method, original); imp_removeBlock(replacement) }
            let p = try valueFixture()
            var focuses: [UInt32] = [], blurs: [UInt32] = []
            p.onFocus = { focuses.append($0) }; p.onBlur = { blurs.append($0) }
            p.focusElement(["before"])
            // Off, the select (6) is no stop, as an NSPopUpButton is none, though it hears focus and keys.
            let forward: [UInt32] = enabled ? [3, 4, 5, 6, 7] : [3, 4, 5]
            let backward: [UInt32] = enabled ? [6, 5, 4, 3, 2] : [4, 3]
            for id in forward {
                deliver(p, try key("\t", 48))
                let owner = p.keyView(of: try XCTUnwrap(p.views[id]))
                XCTAssertTrue(window.firstResponder === owner, "Tab reaches native owner \(id), Keyboard navigation=\(enabled)")
                XCTAssertTrue(p.focusedNode === p.views[id])
                XCTAssertEqual(p.listHost.focusedView(), id)
                if id < 7 {
                    XCTAssertFalse(try XCTUnwrap(p.views[id]).acceptsFirstResponder, "wrapper is not another focus owner")
                    XCTAssertTrue(owner.canBecomeKeyView)
                }
            }
            for id in backward {
                deliver(p, try key("\t", 48, flags: .shift))
                XCTAssertTrue(window.firstResponder === p.keyView(of: try XCTUnwrap(p.views[id])))
            }
            XCTAssertEqual(focuses, enabled ? [3, 4, 5, 6, 6, 5, 4, 3] : [3, 4, 5, 4, 3])
            XCTAssertEqual(blurs, enabled ? [3, 4, 5, 6, 6, 5, 4, 3] : [3, 4, 5, 4])
            window.close(); window = nil
        }
    }

    func testNativeValueFocusHonorsNegativeTabIndexAndRestrictions() throws {
        let p = try valueFixture()
        for id in [UInt32(3), 4, 5, 6] {
            let node = try XCTUnwrap(p.views[id]), control = try XCTUnwrap(p.controls.controls[id])
            p.apply(wireBatch([["op": "props", "id": id, "set": ["tabIndex": "-1"]]]))
            XCTAssertFalse(Presenter.tabbable(node)); XCTAssertFalse(control.canBecomeKeyView)
            p.focusElement([node.props["id"]!])
            XCTAssertTrue(window.firstResponder === control, "negative tabindex allows explicit focus")
            p.blurElement([node.props["id"]!]); XCTAssertNil(p.focusedNode)
            for prop in ["disabled", "inert"] {
                p.apply(wireBatch([["op": "props", "id": id, "set": [prop: "true"]]]))
                XCTAssertFalse(control.acceptsFirstResponder)
                p.focusElement([node.props["id"]!]); XCTAssertFalse(window.firstResponder === control)
                p.apply(wireBatch([["op": "props", "id": id, "set": [prop: "false"]]]))
            }
            node.isHidden = true
            XCTAssertFalse(control.acceptsFirstResponder); XCTAssertFalse(Presenter.tabbable(node))
            node.isHidden = false
            p.apply(wireBatch([["op": "style", "id": id, "style": ["visibility": "hidden"]]]))
            XCTAssertTrue(node.cssVisibilityHidden, "the style op applies visibility to native control \(id)")
            XCTAssertFalse(control.acceptsFirstResponder); XCTAssertFalse(Presenter.tabbable(node))
            p.focusElement([node.props["id"]!]); XCTAssertFalse(window.firstResponder === control)
            p.apply(wireBatch([["op": "style", "id": id, "style": ["visibility": "visible"]]]))
            XCTAssertFalse(node.cssVisibilityHidden)
            XCTAssertTrue(control.acceptsFirstResponder, "visibility restoration restores explicit focus")
        }
    }

    /// Focused native date/select keys participate in Contract's cancellable
    /// handlers before AppKit edits; cancellation leaves their current values.
    func testNativeValueKeysUseTheFocusedNodeAndRespectCancellation() throws {
        let p = try valueFixture()
        var heard: [UInt32] = []
        p.onKey = { id, _ in heard.append(id); p.defaultPrevented = true }
        for id in [UInt32(3), 4, 5, 6] {
            let node = try XCTUnwrap(p.views[id])
            p.focusElement([node.props["id"]!])
            let control = try XCTUnwrap(p.controls.controls[id])
            let before = p.controls.valueObservation(control)
            deliver(p, try key("\u{F700}", 126))
            deliver(p, try key("\u{F700}", 126, up: true))
            XCTAssertEqual(heard.suffix(2), [id, id])
            XCTAssertEqual(p.controls.valueObservation(control)?["value"] as? String, before?["value"] as? String)
            XCTAssertTrue(window.firstResponder === control)
        }
    }

}
#endif
