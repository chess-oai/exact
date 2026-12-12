// @ref LLP 1115.002 D6 — the Mac's grouped form, where a row's look is a
// control's: a field with no bezel, AppKit's mini switch, and a push button
// round a `destructive` row's title. Each is what the sheet's metrics say
// in the Mac's column, stated here as the batch the kernel then sends.
#if os(macOS)
import AppKit
import CExact
import XCTest
@testable import ExactKit
@testable import ExactControls

final class FormRowsMacTests: XCTestCase {
    private var window: NSWindow!
    override func tearDown() { window?.close(); window = nil }

    private func form(_ ops: [[String: Any]]) -> Presenter {
        _ = NSApplication.shared
        let p = Presenter()
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 560, height: 200), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = p.viewport
        p.apply(wireBatch([["op": "create", "id": 1, "kind": "view"], ["op": "roots", "ids": [1]],
                           ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 560.0, "h": 200.0]] + ops))
        return p
    }

    /// A field in a row has no bezel, no ground and no ring, and is measured
    /// as that: its chrome is nothing round one line, so the row stays 36
    /// points where a bezelled field made it 42. Out of a row it is the
    /// platform's field again. A text area in a row is borderless too.
    func testAFieldInAFormRowIsBorderlessAndMeasuredSo() throws {
        _ = NSApplication.shared
        let session = ExactApp.shared.makeSession(label: "form-row-field")
        defer { session.destroy() }
        let node = NodeView(id: 1, kind: "input", presenter: session.presenter)
        node.frame = NSRect(x: 0, y: 0, width: 240, height: 16)
        node.applyProps(set: ["value": "Middlemarch"], clear: [])
        node.applyStyle(["font_size": .number(13), "text_align": .string("right")])
        node.applyFieldContent(["rect": [0.0, 0.0, 240.0, 16.0], "cell": true])
        let field = try XCTUnwrap(node.field)
        XCTAssertFalse(field.isBezeled)
        XCTAssertFalse(field.drawsBackground)
        XCTAssertEqual(field.focusRingType, .none)
        XCTAssertEqual(field.alignment, .right)
        // Its text stands at the node's edges, where a title's does: AppKit
        // sets it in by the field editor's padding, so the field is that wider.
        let pad = NodeView.editorPadding
        XCTAssertGreaterThan(pad, 0)
        XCTAssertEqual(field.frame, node.bounds.insetBy(dx: -pad, dy: 0))
        node.applyFieldContent(["rect": [4.0, 3.0, 232.0, 16.0]])
        XCTAssertTrue(field.isBezeled)
        XCTAssertEqual(field.frame, node.bounds)
        XCTAssertEqual(field.focusRingType, .default)

        let cache = FieldChromeCache()
        cache.configure(NSAppearance(named: .aqua)!, scale: 2)
        let engine = TextEngine(resolve: { _ in nil })
        let family: UInt16 = 9
        let weight = UInt16(TextEngine.controlWeight(cache.body))
        engine.registerControlFont(cache.body, family: family)
        cache.prefill(family: family, font: cache.body, weight: weight, italic: false)
        func chrome(_ kind: UInt8) -> ExactFieldChrome {
            cache.answer(ExactFieldChromeRequest(kind: kind, control_size: 2, family_id: family, size: Float(cache.body.pointSize), weight: weight, italic: 0), font: cache.body)
        }
        for kind in [UInt8(4), 5] {
            let bare = kind == 5 ? NSSecureTextField() : NSTextField()
            bare.isBezeled = false; bare.isBordered = false; bare.font = cache.body; bare.stringValue = "Hg"
            let cell = chrome(kind), bezelled = chrome(kind & 3)
            XCTAssertEqual(cell.provisional, 0, "measured with the others, before a first frame")
            XCTAssertEqual([cell.top, cell.right, cell.bottom, cell.left], [0, 0, 0, 0])
            XCTAssertEqual(cell.minimum_height, Float(bare.fittingSize.height))
            XCTAssertLessThan(cell.minimum_height, bezelled.minimum_height)
        }
        let area = chrome(3), areaInRow = chrome(7)
        XCTAssertEqual([areaInRow.top, areaInRow.left, areaInRow.minimum_height], [0, 0, 0])
        XCTAssertGreaterThan(area.left, areaInRow.left)

        let textarea = NodeView(id: 2, kind: "textarea", presenter: session.presenter)
        textarea.applyFieldContent(["rect": [0.0, 0.0, 240.0, 60.0], "cell": true])
        XCTAssertEqual(textarea.textAreaScroll?.borderType, .noBorder)
        XCTAssertEqual(textarea.textArea?.textContainerInset, .zero)
        XCTAssertEqual(textarea.textArea?.drawsBackground, false)
        textarea.applyFieldContent(["rect": [4.0, 3.0, 232.0, 54.0]])
        XCTAssertEqual(textarea.textAreaScroll?.borderType, .bezelBorder)
    }

    /// A row's switch is the size its sheet names: AppKit's mini, 36 by 16,
    /// which is the one SwiftUI's grouped `Form` shows and leaves the row at
    /// 36 points. Unsaid, it is the regular one.
    func testAFormRowsSwitchIsTheSizeItsSheetNames() throws {
        let p = form([
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch", "checked": "true"], "handlers": ["change"], "style": ["control_size": "mini"]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch"], "handlers": ["change"], "style": [:]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 36.0, "h": 16.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 40.0, "w": 54.0, "h": 24.0],
        ])
        let mini = try XCTUnwrap(p.controls.controls[2] as? NSSwitch), regular = try XCTUnwrap(p.controls.controls[3] as? NSSwitch)
        XCTAssertEqual(mini.controlSize, .mini)
        XCTAssertEqual(regular.controlSize, .regular)
        XCTAssertEqual(mini.state, .on)
        XCTAssertLessThan(mini.intrinsicContentSize.height, regular.intrinsicContentSize.height)
        XCTAssertEqual(mini.frame.size, mini.intrinsicContentSize, "the size it reports is the size it is drawn at")
    }

    func testAFormPickerUsesTheInlineMenusEighteenPointHeight() throws {
        let p = form([
            ["op": "create", "id": 2, "kind": "list", "props": ["listStyle": "inset-grouped"]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "select"], "handlers": ["change"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
        ])
        let picker = try XCTUnwrap(p.controls.controls[3] as? NSPopUpButton)
        XCTAssertEqual(picker.bezelStyle, .inline)
        picker.addItem(withTitle: "One")
        XCTAssertEqual(p.controls.naturalSize(picker).height, 18, "with 20 points of row padding, the reference's 38-point picker row")
        p.apply(wireBatch([["op": "children", "id": 2, "ids": []], ["op": "children", "id": 1, "ids": [2, 3]]]))
        XCTAssertEqual(picker.bezelStyle, .push)
    }

    /// A pressable row whose sheet says `appearance: auto` is a push button
    /// round its parts: from the row's padding edge to as far past its title
    /// as the title is in, as high as the row's content, under the title and
    /// taking no click of its own. A row that says nothing has none, and the
    /// bezel follows its title's width.
    func testADestructiveFormRowIsAPushButtonRoundItsTitle() throws {
        let row: [String: Any] = ["appearance": "auto", "padding_left": 12.0, "padding_top": 10.0, "padding_bottom": 10.0, "press_scale": 0.97]
        let p = form([
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["testId": "remove"], "style": row],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Remove from Library"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "props": ["testId": "plain"], "style": ["padding_left": 12.0]],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Sign Out"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "children", "id": 1, "ids": [2, 4]],
            ["op": "frame", "id": 2, "x": 10.0, "y": 0.0, "w": 500.0, "h": 44.0],
            contentOp(2, 500, 44, padding: [10, 0, 10, 12]),
            ["op": "frame", "id": 3, "x": 12.0, "y": 14.0, "w": 126.0, "h": 16.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 50.0, "w": 500.0, "h": 36.0],
            ["op": "frame", "id": 5, "x": 12.0, "y": 10.0, "w": 60.0, "h": 16.0],
        ])
        let remove = try XCTUnwrap(p.views[2]), plain = try XCTUnwrap(p.views[4])
        remove.layoutSubtreeIfNeeded(); plain.layoutSubtreeIfNeeded()
        func bezel(_ node: NodeView) -> NSButton? { node.subviews.compactMap { $0 as? NSButton }.first }
        let button = try XCTUnwrap(bezel(remove))
        XCTAssertNil(bezel(plain))
        XCTAssertEqual(button.bezelStyle, .push)
        XCTAssertEqual(button.alignmentRect(forFrame: button.frame), NSRect(x: 0, y: 10, width: 150, height: 24))
        XCTAssertTrue(remove.subviews.first === button, "under the row's parts")
        XCTAssertNil(button.hitTest(NSPoint(x: 20, y: 20)), "the row takes the press")
        XCTAssertFalse(button.acceptsFirstResponder)
        XCTAssertEqual((remove.rowBezelObservation?["frame"] as? [Double]) ?? [], [0, 10, 150, 24])
        XCTAssertNotNil(remove.hitTest(NSPoint(x: 30, y: 20)))
        XCTAssertNil(remove.hitTest(NSPoint(x: 300, y: 20)), "only the button's bezel takes a click")
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }
        func event(_ type: NSEvent.EventType, _ x: CGFloat) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: remove.convert(NSPoint(x: x, y: 20), to: nil), modifierFlags: [],
                               timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        remove.mouseDown(with: event(.leftMouseDown, 30))
        XCTAssertEqual(remove.press.to, 0.97)
        remove.mouseDragged(with: event(.leftMouseDragged, 300))
        XCTAssertEqual(remove.press.to, 1, "the unused row area releases the bezel's feedback")
        remove.mouseUp(with: event(.leftMouseUp, 300))
        XCTAssertTrue(pressed.isEmpty, "releasing outside the visible button cancels its action")
        pressed.removeAll()
        remove.mouseDown(with: event(.leftMouseDown, 30))
        remove.mouseDragged(with: event(.leftMouseDragged, 300))
        remove.mouseDragged(with: event(.leftMouseDragged, 30))
        XCTAssertEqual(remove.press.to, 0.97, "returning inside restores feedback")
        remove.mouseUp(with: event(.leftMouseUp, 30))
        XCTAssertEqual(pressed, [remove.id])
        // A longer title, and the bezel is as much longer.
        p.apply(wireBatch([["op": "frame", "id": 3, "x": 12.0, "y": 14.0, "w": 160.0, "h": 16.0]]))
        remove.layoutSubtreeIfNeeded()
        XCTAssertEqual(button.alignmentRect(forFrame: button.frame).width, 184)
        // The sheet's row gone (an author's `appearance`), the bezel goes.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["appearance": "none", "padding_left": 12.0]]]))
        remove.layoutSubtreeIfNeeded()
        XCTAssertNil(bezel(remove))
    }

    /// LLP 1069.011.001 D8 (#3641): `-exact-control-size` maps to AppKit
    /// `NSControl.controlSize` across native single-line fields, number steppers,
    /// pop-up selects, sliders, date pickers, switches, checkboxes and radios,
    /// updating `NSPopUpButton`/`NSDatePicker` fonts and restoring pristine size
    /// on clear.
    func testControlSizeMapsToAppKitControlSizeAcrossFieldsAndControls() throws {
        let p = form([
            ["op": "create", "id": 2, "kind": "input", "props": ["type": "text", "value": "Hi"]],
            ["op": "create", "id": 3, "kind": "input", "props": ["type": "password", "value": "pw"]],
            ["op": "create", "id": 4, "kind": "input", "props": ["type": "search", "value": "q"]],
            ["op": "create", "id": 5, "kind": "input", "props": ["type": "number", "value": "5"]],
            ["op": "create", "id": 6, "kind": "control", "props": ["type": "select"], "handlers": ["change"]],
            ["op": "create", "id": 7, "kind": "control", "props": ["type": "range", "value": "50"], "handlers": ["change"]],
            ["op": "create", "id": 8, "kind": "control", "props": ["type": "date", "value": "2026-12-06"], "handlers": ["change"]],
            ["op": "create", "id": 9, "kind": "control", "props": ["type": "checkbox", "accessibilityRole": "switch"], "handlers": ["change"]],
            ["op": "create", "id": 10, "kind": "control", "props": ["type": "checkbox"], "handlers": ["change"]],
            ["op": "create", "id": 11, "kind": "control", "props": ["type": "radio"], "handlers": ["change"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 5, 6, 7, 8, 9, 10, 11]],
        ])
        p.selectOptions = { _ in SelectMenu(options: [.init(value: "a", label: "Alpha", disabled: false)], chosen: 0) }
        p.apply(wireBatch([["op": "props", "id": 6, "set": ["value": "a"]]]))

        let text = try XCTUnwrap(p.views[2]?.field)
        let secure = try XCTUnwrap(p.views[3]?.field)
        let search = try XCTUnwrap(p.views[4]?.field)
        let numberField = try XCTUnwrap(p.views[5]?.field)
        let stepper = try XCTUnwrap(p.views[5]?.stepper)
        let popup = try XCTUnwrap(p.controls.controls[6] as? NSPopUpButton)
        let slider = try XCTUnwrap(p.controls.controls[7] as? NSSlider)
        let picker = try XCTUnwrap(p.controls.controls[8] as? NSDatePicker)
        let sw = try XCTUnwrap(p.controls.controls[9] as? NSSwitch)
        let checkbox = try XCTUnwrap(p.controls.controls[10] as? NSButton)
        let radio = try XCTUnwrap(p.controls.controls[11] as? NSButton)
        let all: [NSControl] = [text, secure, search, numberField, stepper, popup, slider, picker, sw, checkbox, radio]

        // Hatch-set pristine controlSize on an untouched control is preserved when cleared,
        // and hatch-set stepper settings (including its cell subclass, formatter, and action
        // mask) survive both ordinary text edits and controlSize cell replacement.
        final class HatchStepperCell: NSStepperCell {
            var hatchNote = "custom"
            override func copy(with zone: NSZone? = nil) -> Any {
                let copy = super.copy(with: zone) as! HatchStepperCell
                copy.hatchNote = hatchNote
                return copy
            }
        }
        let readActionMask: (NSStepper) -> NSEvent.EventTypeMask = { s in
            let raw = s.sendAction(on: [])
            let mask = NSEvent.EventTypeMask(rawValue: UInt64(bitPattern: Int64(raw)))
            let wasContinuous = s.isContinuous
            _ = s.sendAction(on: mask)
            s.isContinuous = wasContinuous
            return mask
        }
        slider.controlSize = .small
        let hatchCell = HatchStepperCell()
        hatchCell.hatchNote = "preserved"
        let stepperFormatter = NumberFormatter()
        stepperFormatter.minimumFractionDigits = 2
        let origTarget = stepper.target
        let origAction = stepper.action
        stepper.cell = hatchCell
        stepper.target = origTarget
        stepper.action = origAction
        stepper.autorepeat = true
        stepper.valueWraps = false
        stepper.formatter = stepperFormatter
        XCTAssertTrue(stepper.autorepeat)
        XCTAssertFalse(stepper.valueWraps)
        // With autorepeat left at its default `true`, `sendAction(on: .leftMouseUp)` must
        // survive cell replacement (setting `autorepeat = true` alone resets the mask to
        // `.leftMouseDown`).
        stepper.tag = 42
        _ = stepper.sendAction(on: .leftMouseUp)
        XCTAssertEqual(readActionMask(stepper), .leftMouseUp)
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["value": "6"]]]))
        XCTAssertTrue(stepper.autorepeat, "ordinary text edit preserves stepper autorepeat")
        XCTAssertEqual(readActionMask(stepper), .leftMouseUp, "ordinary text edit preserves hatch-set stepper action mask")
        XCTAssertEqual((stepper.cell as? HatchStepperCell)?.hatchNote, "preserved")
        XCTAssertTrue(stepper.formatter === stepperFormatter)
        var prevHeights: [UInt32: CGFloat] = [:]
        var prevStepperHeight: CGFloat = 0
        for (name, expected, label) in [
            ("mini", NSControl.ControlSize.mini, "mini"),
            ("small", NSControl.ControlSize.small, "small"),
            ("medium", NSControl.ControlSize.regular, "regular"),
            ("large", NSControl.ControlSize.large, "large"),
        ] {
            let ops = (2...11).map { id -> [String: Any] in
                ["op": "style", "id": id, "style": ["control_size": name, "written": ["control_size"]]]
            }
            p.apply(wireBatch(ops))
            for control in all {
                XCTAssertEqual(control.controlSize, expected, "\(name): \(type(of: control))")
            }
            let expectedFont = NSFont.systemFontSize(for: expected)
            XCTAssertEqual(popup.font?.pointSize, expectedFont, "\(name): popup font")
            XCTAssertEqual(picker.font?.pointSize, expectedFont, "\(name): date picker font")
            XCTAssertEqual(p.views[2]?.fieldControlSizeObservation, label)
            XCTAssertEqual(p.views[5]?.stepperObservation?["controlSize"] as? String, label)
            XCTAssertEqual((stepper.cell as? HatchStepperCell)?.hatchNote, "preserved", "\(name): size change preserves hatch stepper cell subclass")
            XCTAssertTrue(stepper.formatter === stepperFormatter, "\(name): size change preserves hatch stepper formatter")
            XCTAssertTrue(stepper.autorepeat, "\(name): size cell replacement preserves autorepeat")
            XCTAssertEqual(stepper.tag, 42, "\(name): size cell replacement preserves hatch-set tag")
            XCTAssertEqual(readActionMask(stepper), .leftMouseUp, "\(name): size cell replacement preserves hatch-set action mask")
            XCTAssertFalse(stepper.isContinuous, "\(name): size cell replacement preserves non-continuous state for .leftMouseUp")
            XCTAssertEqual(p.controls.observation(try XCTUnwrap(p.views[6]))?["controlSize"] as? String, label)
            let freshStepper = NSStepper()
            freshStepper.controlSize = expected
            XCTAssertEqual(stepper.fittingSize, freshStepper.fittingSize, "\(name): stepper fittingSize matches a fresh stepper")
            XCTAssertGreaterThan(stepper.fittingSize.height, prevStepperHeight, "stepper height strictly grows at \(name)")
            prevStepperHeight = stepper.fittingSize.height
            for id in UInt32(6)...UInt32(11) {
                let h = p.controls.naturalSize(try XCTUnwrap(p.controls.controls[id])).height
                if let prev = prevHeights[id] {
                    XCTAssertGreaterThanOrEqual(h, prev, "id \(id) height monotonic at \(name)")
                }
                prevHeights[id] = h
            }
        }
        // Now override `autorepeat = false`, `valueWraps = true`, and `.leftMouseDown` together
        // before clearing `control_size` to verify each survives cell replacement independently.
        stepper.autorepeat = false
        stepper.valueWraps = true
        _ = stepper.sendAction(on: .leftMouseDown)
        p.apply(wireBatch([["op": "props", "id": 5, "set": ["value": "6"]]]))
        XCTAssertFalse(stepper.autorepeat, "ordinary text edit preserves hatch-set stepper autorepeat")
        XCTAssertTrue(stepper.valueWraps, "ordinary text edit preserves hatch-set stepper valueWraps")
        XCTAssertEqual(readActionMask(stepper), .leftMouseDown, "ordinary text edit preserves hatch-set .leftMouseDown mask")
        // Clearing control_size restores each control's pristine size (including slider's .small).
        let clearOps = (2...11).map { id -> [String: Any] in ["op": "style", "id": id, "style": [String: Any]()] }
        p.apply(wireBatch(clearOps))
        XCTAssertEqual(slider.controlSize, .small, "clearing restores pristine hatch size")
        XCTAssertEqual((stepper.cell as? HatchStepperCell)?.hatchNote, "preserved", "clearing size preserves hatch stepper cell subclass")
        XCTAssertTrue(stepper.formatter === stepperFormatter, "clearing size preserves hatch stepper formatter")
        let freshRegularStepper = NSStepper()
        freshRegularStepper.controlSize = .regular
        XCTAssertEqual(stepper.fittingSize, freshRegularStepper.fittingSize, "clearing size restores fresh regular stepper fittingSize")
        XCTAssertFalse(stepper.autorepeat, "clearing size preserves hatch-set stepper autorepeat")
        XCTAssertTrue(stepper.valueWraps, "clearing size preserves hatch-set stepper valueWraps")
        XCTAssertEqual(stepper.tag, 42, "clearing size preserves hatch-set stepper tag")
        XCTAssertEqual(readActionMask(stepper), .leftMouseDown, "clearing size preserves hatch-set .leftMouseDown mask")
        stepper.doubleValue = stepper.shown + 1
        stepper.sendAction(stepper.action, to: stepper.target)
        XCTAssertEqual(numberField.stringValue, "7", "stepper target/action survives size cell replacement")
        for control in [text, secure, search, numberField, stepper, popup, picker, sw, checkbox, radio] {
            XCTAssertEqual(control.controlSize, .regular, "clearing restores default size on \(type(of: control))")
        }
        XCTAssertEqual(popup.font?.pointSize, NSFont.systemFontSize(for: .regular))
        XCTAssertEqual(picker.font?.pointSize, NSFont.systemFontSize(for: .regular))

        // With a live TextEngine, authored font-size on a sized select or date picker
        // wins over the control-size system font while keeping controlSize on the chrome.
        let session = ExactApp.shared.makeSession(label: "select-authored-font")
        defer { session.destroy() }
        let sp = session.presenter
        sp.selectOptions = { _ in SelectMenu(options: [.init(value: "a", label: "Alpha", disabled: false)], chosen: 0) }
        sp.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "control", "props": ["type": "select"], "handlers": ["change"],
             "style": ["control_size": "small", "font_size": 20, "written": ["control_size", "font_size"]]],
            ["op": "create", "id": 3, "kind": "control", "props": ["type": "date", "value": "2026-12-06"], "handlers": ["change"],
             "style": ["control_size": "small", "font_size": 20, "written": ["control_size", "font_size"]]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 120.0],
            ["op": "roots", "ids": [1]],
        ]))
        let sPopup = try XCTUnwrap(sp.controls.controls[2] as? NSPopUpButton)
        let sPicker = try XCTUnwrap(sp.controls.controls[3] as? NSDatePicker)
        XCTAssertEqual(sPopup.controlSize, .small)
        XCTAssertEqual(sPopup.font?.pointSize, 20)
        XCTAssertEqual(sPicker.controlSize, .small)
        XCTAssertEqual(sPicker.font?.pointSize, 20)
        sp.apply(wireBatch([
            ["op": "style", "id": 2, "style": ["control_size": "small", "written": ["control_size"]]],
            ["op": "style", "id": 3, "style": ["control_size": "small", "written": ["control_size"]]],
        ]))
        XCTAssertEqual(sPopup.controlSize, .small)
        XCTAssertEqual(sPopup.font?.pointSize, NSFont.systemFontSize(for: .small))
        XCTAssertEqual(sPicker.controlSize, .small)
        XCTAssertEqual(sPicker.font?.pointSize, NSFont.systemFontSize(for: .small))

        // A hatch-set `font = nil` is captured across repeated size passes and restored on clear.
        let nilPopup = NSPopUpButton(frame: .zero, pullsDown: false)
        let nilPicker = NSDatePicker(frame: .zero)
        nilPopup.font = nil
        nilPicker.font = nil
        let nilOwner = NodeView(id: 99, kind: "control", presenter: sp)
        nilOwner.applyStyle(["control_size": .string("small"), "written": .array([.string("control_size")])])
        for c in [nilPopup as NSControl, nilPicker as NSControl] {
            c.applyExactControlSize("small")
            c.applyExactControlFont(owner: nilOwner, authoredSize: "small")
            XCTAssertEqual(c.font?.pointSize, NSFont.systemFontSize(for: .small))
            // Second pass with the override already applied must not overwrite the captured nil.
            c.applyExactControlFont(owner: nilOwner, authoredSize: "small")
            XCTAssertEqual(c.font?.pointSize, NSFont.systemFontSize(for: .small))
        }
        nilOwner.applyStyle([:])
        for c in [nilPopup as NSControl, nilPicker as NSControl] {
            c.applyExactControlSize(nil)
            c.applyExactControlFont(owner: nilOwner, authoredSize: nil)
            XCTAssertNil(c.font, "clearing restores hatch-set nil font on \(type(of: c))")
        }
    }

    func testFieldChromeCacheDistinguishesControlSizeAndMeasuresSearchInsets() throws {
        let engine = TextEngine.pair(resolve: { _ in nil })
        let cache = FieldChromeCache()
        cache.configure(NSAppearance(named: .aqua)!, scale: 2)
        engine.fieldChrome = cache
        Owner.shared.sync { engine.measuring.fieldChrome = cache }
        let family: UInt16 = 9
        let body = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, 0, family) }
        XCTAssertEqual(body.size, Float(NSFont.systemFontSize(for: .regular)))
        let expectedSizes: [NSControl.ControlSize] = [.mini, .small, .regular, .large]
        for (i, sz) in expectedSizes.enumerated() {
            let answer = Owner.shared.sync { TextEngine.controlText(engine.measuring.opaque, UInt8(6 + i), family) }
            XCTAssertEqual(answer.size, Float(NSFont.systemFontSize(for: sz)), "kind \(6 + i)")
        }
        // Search field chrome insets and minimum heights vary with control_size.
        var searchHeights: [Float] = []
        var searchLefts: [Float] = []
        for (code, sz) in expectedSizes.enumerated() {
            let font = NSFont.systemFont(ofSize: NSFont.systemFontSize(for: sz))
            let req = ExactFieldChromeRequest(kind: 2, control_size: UInt8(code), family_id: family,
                                              size: Float(font.pointSize), weight: 400, italic: 0)
            _ = cache.answer(req, font: font)
            let exact = cache.answer(req, font: font)
            XCTAssertEqual(exact.provisional, 0)
            let probe = NSSearchField(frame: .zero)
            probe.controlSize = sz; probe.font = font; probe.stringValue = "Hg"
            XCTAssertEqual(exact.minimum_height, Float(probe.fittingSize.height), accuracy: 0.01)
            searchHeights.append(exact.minimum_height)
            searchLefts.append(exact.left)
        }
        XCTAssertLessThan(searchHeights[0], searchHeights[1])
        XCTAssertLessThan(searchHeights[1], searchHeights[2])
        XCTAssertLessThan(searchHeights[2], searchHeights[3])
        XCTAssertLessThan(searchLefts[0], searchLefts[3], "search magnifier inset grows with controlSize")
    }

    /// A push-button form row whose children move into a `ClipBox` (either because it clips overflow under an outer
    /// shadow or because it clips one axis) keeps its bezel geometry, stacking order, and hit bounds.
    func testPushButtonRowKeepsItsBezelWhenChildrenSitInAClipBox() throws {
        let shadow: [Any] = [["o": [0.0, 2.0], "b": 4.0, "s": 0.0, "c": [0, 0, 0, 128]]]
        let clippedShadowRow: [String: Any] = [
            "appearance": "auto", "padding_left": 12.0, "padding_top": 10.0, "padding_bottom": 10.0,
            "overflow_x": "hidden", "overflow_y": "hidden", "box_shadow": shadow, "written": ["box_shadow"],
        ]
        let oneAxisClipRow: [String: Any] = [
            "appearance": "auto", "padding_left": 12.0, "padding_top": 10.0, "padding_bottom": 10.0,
            "overflow_x": "clip", "overflow_y": "visible",
        ]
        let p = form([
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "style": clippedShadowRow],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Remove from Library"]],
            ["op": "create", "id": 4, "kind": "button", "handlers": ["press"], "style": oneAxisClipRow],
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Remove from Library"]],
            ["op": "create", "id": 6, "kind": "view"],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 4, "ids": [5, 6]],
            ["op": "children", "id": 1, "ids": [2, 4]],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 500.0, "h": 44.0],
            contentOp(2, 500, 44, padding: [10, 0, 10, 12]),
            ["op": "frame", "id": 3, "x": 12.0, "y": 14.0, "w": 126.0, "h": 16.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 80.0, "w": 500.0, "h": 44.0],
            contentOp(4, 500, 44, padding: [10, 0, 10, 12]),
            ["op": "frame", "id": 5, "x": 12.0, "y": 14.0, "w": 126.0, "h": 16.0],
            // Extends above y = 0 along the visible axis so `placeClipBox` shifts `clipBox.frame` and `bounds.origin`.
            ["op": "frame", "id": 6, "x": 12.0, "y": -8.0, "w": 20.0, "h": 10.0],
        ])
        let shadowRow = try XCTUnwrap(p.views[2]), oneAxisRow = try XCTUnwrap(p.views[4])
        shadowRow.layoutSubtreeIfNeeded(); oneAxisRow.layoutSubtreeIfNeeded()

        for (label, row) in [("overflow + shadow clipBox", shadowRow), ("single-axis clipBox", oneAxisRow)] {
            let clip = try XCTUnwrap(row.clipBox, "\(label): row hosts children in a ClipBox")
            XCTAssertTrue(row.container === clip, "\(label): container is the ClipBox")
            let bezel = try XCTUnwrap(row.subviews.compactMap { $0 as? NSButton }.first, "\(label): RowBezel must survive ClipBox")
            XCTAssertEqual(row.rowBezelRect, NSRect(x: 0, y: 10, width: 150, height: 24), "\(label): bezel wraps parts in row space")
            XCTAssertTrue(row.subviews.first === bezel, "\(label): bezel stays behind ClipBox")
            let inside = row.convert(NSPoint(x: 30, y: 20), to: row.superview)
            let outside = row.convert(NSPoint(x: 300, y: 20), to: row.superview)
            XCTAssertNotNil(row.hitTest(inside), "\(label): bezel takes clicks inside it")
            XCTAssertNil(row.hitTest(outside), "\(label): unused row area outside bezel does not take clicks")
        }
        // Removing the clip box returns children to the row and keeps the bezel intact.
        p.apply(wireBatch([["op": "style", "id": 2, "style": ["appearance": "auto", "padding_left": 12.0, "padding_top": 10.0, "padding_bottom": 10.0]]]))
        shadowRow.layoutSubtreeIfNeeded()
        XCTAssertNil(shadowRow.clipBox)
        XCTAssertEqual(shadowRow.rowBezelRect, NSRect(x: 0, y: 10, width: 150, height: 24))
    }
}
#endif
