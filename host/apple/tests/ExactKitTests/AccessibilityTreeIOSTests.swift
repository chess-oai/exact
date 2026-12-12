#if os(iOS)
import UIKit
import XCTest
@testable import ExactKit

/// `tree --ax` on UIKit (LLP 1080.002 §3 stage 2): the walk reports what
/// UIKit exposes after the host's own assignments, joins each element to
/// its view, and flags a modal view's leak by UIKit's rule. UIKit, so a
/// simulator runs it:
///   bun host/apple/build.mjs --test --ios
final class AccessibilityTreeIOSTests: XCTestCase {
    private var window: UIWindow!

    func testANamedGroupExposesItsChildrenWithoutCombiningThem() throws {
        let p = try fixture()
        p.apply(wireBatch([["op": "props", "id": 4, "set": [
            "accessibilityRole": "group", "accessibilityLabel": "Pump assembly"]]]))
        let box = try XCTUnwrap(p.views[4])
        XCTAssertFalse(box.isAccessibilityElement)
        XCTAssertEqual(box.accessibilityContainerType, .semanticGroup)
        let ax = p.axElements(roots: [p.viewport])
        let group = try XCTUnwrap(element(ax, "box"))
        XCTAssertEqual(group["role"] as? String, "group")
        XCTAssertEqual(group["name"] as? String, "Pump assembly")
        XCTAssertEqual(element(ax, "inside")?["parent"] as? Int, group["i"] as? Int)
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityRole": "list"], "clear": ["accessibilityLabel"]]]))
        XCTAssertEqual(box.accessibilityContainerType, .list)
        let listed = p.axElements(roots: [p.viewport])
        let list = try XCTUnwrap(element(listed, "box"))
        XCTAssertEqual(list["role"] as? String, "list")
        XCTAssertEqual(element(listed, "inside")?["parent"] as? Int, list["i"] as? Int)
        p.apply(wireBatch([["op": "props", "id": 4, "clear": ["accessibilityRole"]]]))
        XCTAssertEqual(box.accessibilityContainerType, .none)
        let ungrouped = p.axElements(roots: [p.viewport])
        XCTAssertNil(element(ungrouped, "box"))
        XCTAssertNotNil(element(ungrouped, "inside"))
    }

    /// A native view's accessibility element with a non-finite frame (infinite,
    /// NaN, or overflowing coordinate rounding) is reported without a frame
    /// instead of crashing JSONSerialization.
    func testNonFiniteAccessibilityFramesAreOmittedInsteadOfCrashingJson() throws {
        let p = try fixture()
        let drawn = UIView(frame: CGRect(x: 200, y: 0, width: 60, height: 60))
        let cases: [(String, CGRect)] = [
            ("Infinite", CGRect(x: -1e38, y: -1e38, width: CGFloat.infinity, height: .infinity)),
            ("NaN", CGRect(x: CGFloat.nan, y: 0, width: 60, height: 60)),
            ("Overflow", CGRect(x: -1e308, y: 0, width: 60, height: 60)),
        ]
        drawn.accessibilityElements = cases.map { name, rect in
            let element = UIAccessibilityElement(accessibilityContainer: drawn)
            element.accessibilityLabel = name
            element.accessibilityFrame = rect
            return element
        }
        try XCTUnwrap(p.views[4]).addSubview(drawn)
        let ax = p.axElements(roots: [p.viewport])
        XCTAssertNoThrow(try JSONSerialization.data(withJSONObject: ax))
        for (name, _) in cases {
            let found = try XCTUnwrap(elements(ax).first { $0["name"] as? String == name }, name)
            XCTAssertNil(found["frame"], name)
        }
    }

    func testLabelledImagesExposeTheirTraitAndDecorativeImagesStayHidden() throws {
        let p = try fixture()
        let image = NodeView(id: 20, kind: "image", presenter: p)
        p.views[image.id] = image
        p.root.addSubview(image)
        image.frame = CGRect(x: 200, y: 0, width: 60, height: 60)
        image.applyProps(set: ["accessibilityLabel": "Station map"], clear: [])
        XCTAssertTrue(image.isAccessibilityElement)
        XCTAssertTrue(image.accessibilityTraits.contains(.image))
        XCTAssertEqual(image.accessibilityLabel, "Station map")
        image.applyProps(set: ["imageSource": "symbol:train.side.front.car", "symbolName": "train.side.front.car"], clear: [])
        image.updateSymbol()
        XCTAssertTrue(image.isAccessibilityElement)
        XCTAssertTrue(image.accessibilityTraits.contains(.image))
        image.applyProps(set: [:], clear: ["accessibilityLabel"])
        XCTAssertFalse(image.isAccessibilityElement)
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        image.applyProps(set: ["accessibilityLabel": ""], clear: [])
        XCTAssertFalse(image.isAccessibilityElement)
        image.applyProps(set: ["accessibilityLabel": "Station map"], clear: [])
        p.apply(wireBatch([["op": "style", "id": 20, "style": ["visibility": "hidden"]]]))
        image.applyProps(set: [:], clear: ["accessibilityLabel"])
        p.apply(wireBatch([["op": "style", "id": 20, "style": ["visibility": "visible"]]]))
        XCTAssertFalse(image.isAccessibilityElement, "clearing a label while hidden also clears its stored exposure")
    }

    func testAnImagesExplicitRangeRoleKeepsItsSpokenValue() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "image", "props": [
                "accessibilityLabel": "Download", "accessibilityRole": "progressbar", "accessibilityValueNow": "50"]],
            ["op": "children", "id": 4, "ids": [5, 20]],
            ["op": "frame", "id": 20, "x": 110.0, "y": 0.0, "w": 60.0, "h": 60.0],
        ]))
        let image = try XCTUnwrap(p.views[20])
        XCTAssertTrue(image.isAccessibilityElement)
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        XCTAssertEqual(image.accessibilityValue, image.rangeValueText)
        XCTAssertNotNil(image.accessibilityValue)
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["accessibilityValueNow": "75"]]]))
        XCTAssertEqual(image.accessibilityValue, image.rangeValueText)
        p.apply(wireBatch([["op": "props", "id": 20, "clear": ["accessibilityRole"]]]))
        XCTAssertTrue(image.accessibilityTraits.contains(.image))
        XCTAssertNil(image.accessibilityValue)
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["accessibilityRole": "progressbar"]]]))
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        XCTAssertEqual(image.accessibilityValue, image.rangeValueText)
        p.apply(wireBatch([
            ["op": "create", "id": 21, "kind": "text", "props": ["id": "caption", "text": "Download progress"]],
            ["op": "children", "id": 4, "ids": [5, 20, 21]],
            ["op": "props", "id": 20, "set": ["accessibilityLabelledBy": "caption"]],
        ]))
        XCTAssertEqual(image.accessibilityLabel, "Download progress")
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        XCTAssertEqual(image.accessibilityValue, image.rangeValueText)
    }

    /// A `spinbutton`'s value is its number, whatever its bounds, as WebKit
    /// on iOS speaks one and `UIPickerView`'s adjustable column its row ("3");
    /// ARIA gives the role no default bounds. A slider's is a percentage of
    /// its range, as `UISlider` speaks its own ("30%").
    func testASpinbuttonSpeaksItsNumberAndASliderItsPercentage() throws {
        let p = try fixture()
        func range(_ id: UInt32, _ props: [String: String]) -> NodeView {
            let node = NodeView(id: id, kind: "view", presenter: p)
            p.views[node.id] = node
            p.root.addSubview(node)
            node.frame = CGRect(x: 0, y: 300 + CGFloat(id - 40) * 30, width: 100, height: 24)
            node.applyProps(set: props, clear: [])
            return node
        }
        let bounded = range(40, ["accessibilityRole": "spinbutton", "accessibilityLabel": "Quantity",
                                 "accessibilityValueNow": "3", "accessibilityValueMin": "1", "accessibilityValueMax": "99"])
        let unbounded = range(41, ["accessibilityRole": "spinbutton", "accessibilityValueNow": "3"])
        let slider = range(42, ["accessibilityRole": "slider", "accessibilityValueNow": "30"])
        XCTAssertTrue(bounded.isAccessibilityElement)
        XCTAssertEqual(bounded.accessibilityValue, "3", "not 2%, its place between 1 and 99")
        XCTAssertEqual(unbounded.accessibilityValue, "3", "not 3%, as if bounded by 0 and 100")
        XCTAssertNil(unbounded.rangeNumbers?.min)
        XCTAssertNil(unbounded.rangeNumbers?.max)
        XCTAssertEqual(slider.accessibilityValue, NumberFormatter.localizedString(from: 0.3, number: .percent))
        bounded.applyProps(set: ["accessibilityValueNow": "2.5"], clear: [])
        XCTAssertEqual(bounded.accessibilityValue, NumberFormatter.localizedString(from: 2.5, number: .decimal))
        bounded.applyProps(set: ["accessibilityValueText": "3 tickets"], clear: [])
        XCTAssertEqual(bounded.accessibilityValue, "3 tickets", "`aria-valuetext` first")
    }

    /// A drawn `slider` or `spinbutton` is adjustable, and VoiceOver's
    /// increment and decrement are the keys WebKit sends an ARIA range: down
    /// and up at the node, ArrowRight and ArrowLeft for a slider (swapped where
    /// its `direction` is `rtl`, which the document's sets unless the node says
    /// its own), ArrowUp and ArrowDown for a vertical one and a spin button. A
    /// `progressbar` is not adjustable, nor a node whose role goes.
    func testADrawnSliderOrSpinbuttonStepsByItsKeys() throws {
        let p = try fixture()
        let node = NodeView(id: 40, kind: "view", presenter: p)
        p.views[node.id] = node
        p.root.addSubview(node)
        node.frame = CGRect(x: 0, y: 300, width: 200, height: 30)
        node.handlers = ["key", "keyup"]
        var heard: [String] = []
        p.onKey = { id, press in heard.append("\(id):\(press.up ? "up" : "down"):\(press.chord):\(press.code)") }
        node.applyProps(set: ["accessibilityRole": "slider", "accessibilityValueNow": "30"], clear: [])
        XCTAssertTrue(node.accessibilityTraits.contains(.adjustable))
        node.accessibilityIncrement()
        node.accessibilityDecrement()
        XCTAssertEqual(heard, ["40:down:ArrowRight:ArrowRight", "40:up:ArrowRight:ArrowRight", "40:down:ArrowLeft:ArrowLeft", "40:up:ArrowLeft:ArrowLeft"])
        func keys(_ step: () -> Void) -> [String] {
            heard = []
            step()
            return heard.filter { $0.contains(":down:") }.map { String($0.split(separator: ":")[2]) }
        }
        p.apply(wireBatch([["op": "language", "lang": "ar", "dir": "rtl"]]))
        XCTAssertEqual(keys { node.accessibilityIncrement(); node.accessibilityDecrement() }, ["ArrowLeft", "ArrowRight"])
        // The node's own computed `direction` wins over the document's.
        node.applyStyle(["direction": "ltr"])
        XCTAssertEqual(keys { node.accessibilityIncrement(); node.accessibilityDecrement() }, ["ArrowRight", "ArrowLeft"])
        p.apply(wireBatch([["op": "language", "lang": "en", "dir": "ltr"]]))
        node.applyStyle(["direction": "rtl"])
        XCTAssertEqual(keys { node.accessibilityIncrement(); node.accessibilityDecrement() }, ["ArrowLeft", "ArrowRight"])
        node.applyProps(set: ["accessibilityOrientation": "vertical"], clear: [])
        XCTAssertEqual(keys { node.accessibilityIncrement(); node.accessibilityDecrement() }, ["ArrowUp", "ArrowDown"])
        node.applyProps(set: ["accessibilityRole": "spinbutton"], clear: ["accessibilityOrientation"])
        XCTAssertTrue(node.accessibilityTraits.contains(.adjustable))
        XCTAssertEqual(keys { node.accessibilityIncrement(); node.accessibilityDecrement() }, ["ArrowUp", "ArrowDown"])
        node.applyProps(set: ["accessibilityRole": "progressbar"], clear: [])
        XCTAssertFalse(node.accessibilityTraits.contains(.adjustable))
        XCTAssertEqual(keys { node.accessibilityIncrement() }, [])
        node.applyProps(set: ["accessibilityRole": "slider"], clear: [])
        node.applyProps(set: [:], clear: ["accessibilityRole"])
        XCTAssertFalse(node.accessibilityTraits.contains(.adjustable))
    }

    /// A native control is named by `aria-labelledby` as by `aria-label`
    /// (accname), and follows the text it names.
    func testANativeCheckboxIsNamedByTheTextItsLabelledbyNames() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "control", "props": ["type": "checkbox", "accessibilityLabelledBy": "notify"], "handlers": ["change"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["id": "notify", "text": "Notify me"]],
            ["op": "children", "id": 4, "ids": [5, 20, 21]],
            ["op": "frame", "id": 20, "x": 110.0, "y": 0.0, "w": 22.0, "h": 22.0],
            ["op": "frame", "id": 21, "x": 140.0, "y": 0.0, "w": 100.0, "h": 22.0],
        ]))
        let control = try XCTUnwrap(p.controls.controls[20])
        XCTAssertEqual(control.accessibilityLabel, "Notify me")
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["text": "Email me"]]]))
        XCTAssertEqual(control.accessibilityLabel, "Email me")
    }

    /// A name read from another element goes with its reference, and a role that later shows the view to VoiceOver
    /// shows it with no name left from it
    func testANameReadFromAnotherElementGoesWithItsReference() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "view", "props": ["accessibilityLabelledBy": "notify"]],
            ["op": "create", "id": 21, "kind": "text", "props": ["id": "notify", "text": "Notify me"]],
            ["op": "children", "id": 4, "ids": [5, 20, 21]],
            ["op": "frame", "id": 20, "x": 110.0, "y": 0.0, "w": 100.0, "h": 22.0],
            ["op": "frame", "id": 21, "x": 220.0, "y": 0.0, "w": 100.0, "h": 22.0],
        ]))
        let view = try XCTUnwrap(p.views[20])
        XCTAssertEqual(view.accessibilityLabel, "Notify me")
        p.apply(wireBatch([["op": "props", "id": 20, "clear": ["accessibilityLabelledBy"]]]))
        XCTAssertEqual(view.accessibilityLabel ?? "", "", "the name goes with its reference")
        p.apply(wireBatch([["op": "props", "id": 20, "set": ["accessibilityRole": "button"]]]))
        XCTAssertTrue(view.isAccessibilityElement, "a button VoiceOver reads")
        XCTAssertEqual(view.accessibilityLabel ?? "", "", "with no name left from the reference")
    }

    func testImageExposureFollowsItsReferencedCaptionsArrivalAndRemoval() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "image", "props": ["accessibilityLabelledBy": "caption"]],
            ["op": "children", "id": 4, "ids": [5, 20]],
            ["op": "frame", "id": 20, "x": 110.0, "y": 0.0, "w": 60.0, "h": 60.0],
        ]))
        let image = try XCTUnwrap(p.views[20])
        XCTAssertFalse(image.isAccessibilityElement)
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        p.apply(wireBatch([
            ["op": "create", "id": 21, "kind": "text", "props": ["id": "caption", "text": "Station map"]],
            ["op": "children", "id": 4, "ids": [5, 20, 21]],
            ["op": "frame", "id": 21, "x": 180.0, "y": 0.0, "w": 100.0, "h": 30.0],
        ]))
        XCTAssertEqual(image.accessibilityLabel, "Station map")
        XCTAssertTrue(image.isAccessibilityElement)
        XCTAssertTrue(image.accessibilityTraits.contains(.image))
        p.apply(wireBatch([
            ["op": "create", "id": 22, "kind": "image", "props": ["accessibilityLabelledBy": "caption"]],
            ["op": "children", "id": 4, "ids": [5, 20, 21, 22]],
            ["op": "frame", "id": 22, "x": 110.0, "y": 65.0, "w": 60.0, "h": 60.0],
        ]))
        let alreadyNamed = try XCTUnwrap(p.views[22])
        XCTAssertTrue(alreadyNamed.isAccessibilityElement)
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["text": ""]]]))
        XCTAssertFalse(image.isAccessibilityElement)
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        XCTAssertFalse(alreadyNamed.isAccessibilityElement)
        XCTAssertFalse(alreadyNamed.accessibilityTraits.contains(.image))
        p.apply(wireBatch([["op": "props", "id": 21, "set": ["text": "Updated map"]]]))
        XCTAssertEqual(image.accessibilityLabel, "Updated map")
        XCTAssertTrue(image.isAccessibilityElement)
        XCTAssertTrue(image.accessibilityTraits.contains(.image))
        p.apply(wireBatch([
            ["op": "children", "id": 4, "ids": [5, 20, 22]],
            ["op": "destroy", "id": 21],
        ]))
        XCTAssertFalse(image.isAccessibilityElement)
        XCTAssertFalse(image.accessibilityTraits.contains(.image))
        XCTAssertFalse(alreadyNamed.isAccessibilityElement)
        XCTAssertFalse(alreadyNamed.accessibilityTraits.contains(.image))
    }

    func testToggleButtonsReportFalseTrueAndMixedFromThePlatform() throws {
        let p = try fixture()
        for value in ["false", "true", "mixed"] {
            p.apply(wireBatch([["op": "props", "id": 2, "set": ["accessibilityPressed": value]]]))
            p.syncAccessibility()
            let ax = p.axElements(roots: [p.viewport])
            let button = try XCTUnwrap(element(ax, "named"))
            XCTAssertEqual(button["role"] as? String, "button")
            let states = try XCTUnwrap(button["states"] as? [String: Any])
            if value == "mixed" { XCTAssertEqual(states["pressed"] as? String, "mixed") }
            else { XCTAssertEqual(states["pressed"] as? Bool, value == "true") }
            XCTAssertNil(states["checked"])
            XCTAssertTrue((ax["observes"] as? [String] ?? []).contains("pressed"))
        }
        p.apply(wireBatch([["op": "props", "id": 2, "clear": ["accessibilityPressed"]]]))
        let ax = p.axElements(roots: [p.viewport])
        let button = try XCTUnwrap(element(ax, "named"))
        XCTAssertNil((button["states"] as? [String: Any])?["pressed"])
    }

    func testUnjoinedTogglesUseTheirControlRoleAndDoNotInventPressedState() throws {
        let p = try fixture()
        let toggle = UISwitch(frame: CGRect(x: 200, y: 250, width: 60, height: 40))
        toggle.isOn = true
        toggle.isAccessibilityElement = true
        toggle.accessibilityLabel = "Native switch"
        toggle.accessibilityValue = "1"
        p.viewport.addSubview(toggle)
        let unknown = UIView(frame: CGRect(x: 200, y: 300, width: 60, height: 40))
        unknown.isAccessibilityElement = true
        unknown.accessibilityTraits = .toggleButton
        unknown.accessibilityLabel = "Unknown toggle"
        unknown.accessibilityValue = "2"
        p.viewport.addSubview(unknown)
        let ax = p.axElements(roots: [p.viewport])
        let native = try XCTUnwrap(elements(ax).first { $0["name"] as? String == "Native switch" })
        XCTAssertTrue(native["id"] is NSNull)
        XCTAssertEqual(native["role"] as? String, "switch")
        let state = native["states"] as? [String: Any] ?? [:]
        XCTAssertEqual(state["checked"] as? Bool, true)
        XCTAssertNil(state["pressed"])
        let other = try XCTUnwrap(elements(ax).first { $0["name"] as? String == "Unknown toggle" })
        XCTAssertTrue(other["id"] is NSNull)
        let unknownState = other["states"] as? [String: Any] ?? [:]
        XCTAssertNil(unknownState["checked"])
        XCTAssertNil(unknownState["pressed"])
    }

    /// Two buttons (one named, one an image with no name) and a column.
    private func fixture() throws -> Presenter {
        let p = Presenter()
        let frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        window = hostedWindowScene().map { UIWindow(windowScene: $0) } ?? UIWindow(frame: frame)
        window.frame = frame
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "button", "handlers": ["press"], "props": ["testId": "named", "accessibilityLabel": "Play"]],
            ["op": "create", "id": 3, "kind": "button", "handlers": ["press"], "props": ["testId": "bare"]],
            ["op": "create", "id": 4, "kind": "view", "props": ["testId": "box"]],
            ["op": "create", "id": 5, "kind": "button", "handlers": ["press"], "props": ["testId": "inside", "accessibilityLabel": "Inside"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4]],
            ["op": "children", "id": 4, "ids": [5]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 50.0, "w": 40.0, "h": 40.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 100.0, "w": 400.0, "h": 100.0],
            ["op": "frame", "id": 5, "x": 0.0, "y": 0.0, "w": 100.0, "h": 40.0],
        ]))
        p.syncAccessibility()
        window.layoutIfNeeded()
        return p
    }
    private func elements(_ ax: [String: Any]) -> [[String: Any]] { ax["elements"] as? [[String: Any]] ?? [] }

    /// A tablist's tabs are hidden by the host while a segmented control draws their words: what the
    /// tablist labels, and a live region that holds it, read the same once the control is adopted.
    func testATablistASegmentedControlDrawsStillNamesAndSpeaks() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 29, "kind": "view", "props": ["accessibilityLive": "polite"]],
            ["op": "create", "id": 30, "kind": "view", "props": ["id": "views"]],
            ["op": "create", "id": 31, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 32, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab"]],
            ["op": "create", "id": 33, "kind": "text", "props": ["text": "One"]],
            ["op": "create", "id": 34, "kind": "text", "props": ["text": "Two"]],
            ["op": "create", "id": 35, "kind": "control", "props": ["type": "checkbox", "accessibilityLabelledBy": "views"], "handlers": ["change"]],
            ["op": "children", "id": 31, "ids": [33]], ["op": "children", "id": 32, "ids": [34]],
            ["op": "children", "id": 30, "ids": [31, 32]], ["op": "children", "id": 29, "ids": [30]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 29, 35]],
            ["op": "frame", "id": 29, "x": 0, "y": 220, "w": 250, "h": 40],
            ["op": "frame", "id": 30, "x": 0, "y": 0, "w": 250, "h": 40],
            ["op": "frame", "id": 35, "x": 0, "y": 270, "w": 22, "h": 22],
        ]))
        let live = try XCTUnwrap(p.views[29]), tab = try XCTUnwrap(p.views[31]), control = try XCTUnwrap(p.controls.controls[35])
        func reads(_ when: String) {
            p.syncAccessibility()
            XCTAssertEqual(control.accessibilityLabel, "One Two", when)
            XCTAssertEqual(live.liveText, "One Two", when)
        }
        XCTAssertNil(p.segments.control(of: 30))
        XCTAssertFalse(tab.isHidden)
        reads("as authored")
        p.apply(wireBatch([["op": "props", "id": 30, "set": ["accessibilityRole": "tablist"]]], segments: [segmented(30, [31, 32])]))
        XCTAssertNotNil(p.segments.control(of: 30))
        XCTAssertTrue(tab.isHidden)
        reads("drawn by the segmented control")
    }

    func testProjectedSegmentsJoinTheirAuthoredTabsAndStaySuppressedWithTheirOwner() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit's segments need its accessibility runtime") }
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 30, "kind": "view", "props": ["accessibilityRole": "tablist"]],
            ["op": "create", "id": 31, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "testId": "one"]],
            ["op": "create", "id": 32, "kind": "button", "handlers": ["press"], "props": ["accessibilityRole": "tab", "testId": "two"]],
            ["op": "create", "id": 33, "kind": "text", "props": ["text": "One"]],
            ["op": "create", "id": 34, "kind": "text", "props": ["text": "Two"]],
            ["op": "children", "id": 31, "ids": [33]], ["op": "children", "id": 32, "ids": [34]],
            ["op": "children", "id": 30, "ids": [31, 32]], ["op": "children", "id": 1, "ids": [2, 3, 4, 30]],
            ["op": "frame", "id": 30, "x": 0, "y": 220, "w": 250, "h": 40],
        ], segments: [segmented(30, [31, 32])]))
        let control = try XCTUnwrap(p.segments.control(of: 30))
        control.layoutIfNeeded()
        func projected() -> [[String: Any]] { elements(p.axElements(roots: [p.viewport])).filter { ($0["name"] as? String).map(["One", "Two"].contains) == true } }
        let shown = projected()
        XCTAssertEqual(Set(shown.compactMap { $0["id"] as? UInt32 }), [31, 32])
        XCTAssertEqual(Set(shown.compactMap { $0["testId"] as? String }), ["one", "two"])
        XCTAssertTrue(shown.allSatisfy { $0["via"] as? String == "owner" })
        for prop in ["accessibilityElementsHidden", "inert"] {
            p.apply(wireBatch([["op": "props", "id": 30, "set": [prop: "true"]]]))
            XCTAssertTrue(projected().isEmpty)
            p.apply(wireBatch([["op": "props", "id": 30, "clear": [prop]]]))
            XCTAssertEqual(projected().count, 2)
        }
    }
    private func element(_ ax: [String: Any], _ testId: String) -> [String: Any]? { elements(ax).first { $0["testId"] as? String == testId } }

    /// LLP 1115.000 D11.6: a `link` is a link to VoiceOver. The tag lowers
    /// to a pressable whose role is `link`, and iOS called every pressable a
    /// button: only a plain box with `role="link"` got the link trait.
    func testALinkIsALinkToVoiceOver() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "button", "props": ["testId": "link", "accessibilityRole": "link", "href": "https://example.com/", "accessibilityLabel": "Example"]],
            ["op": "create", "id": 7, "kind": "button", "handlers": ["press"], "props": ["testId": "pressed-link", "accessibilityRole": "link", "accessibilityLabel": "Open"]],
            ["op": "children", "id": 4, "ids": [5, 6, 7]],
            ["op": "frame", "id": 6, "x": 110.0, "y": 0.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 7, "x": 220.0, "y": 0.0, "w": 100.0, "h": 40.0],
        ]))
        p.syncAccessibility()
        for id: UInt32 in [6, 7] {
            let link = try XCTUnwrap(p.views[id])
            XCTAssertTrue(link.accessibilityTraits.contains(.link), "a link element is a link")
            XCTAssertFalse(link.accessibilityTraits.contains(.button), "and not also a button")
        }
        XCTAssertTrue(try XCTUnwrap(p.views[2]).accessibilityTraits.contains(.button), "a button is a button")
        XCTAssertFalse(try XCTUnwrap(p.views[2]).accessibilityTraits.contains(.link))
        XCTAssertEqual(element(p.axElements(roots: [p.viewport]), "link")?["role"] as? String, "link", "`tree --ax` reads it as UIKit says it")
        // The role taken away, it is a button again.
        p.apply(wireBatch([["op": "props", "id": 7, "set": [:], "clear": ["accessibilityRole"]]]))
        XCTAssertTrue(try XCTUnwrap(p.views[7]).accessibilityTraits.contains(.button))
        XCTAssertFalse(try XCTUnwrap(p.views[7]).accessibilityTraits.contains(.link))
    }

    /// accname's name from content (step 2F): a link's spoken name joins
    /// its descendants' names, each a labelled one's own label (an image's
    /// `alt` or `aria-label`, a `role="img"` box's) in place of its content,
    /// as on the web. An unlabelled or `aria-hidden` image adds nothing, and
    /// the words the link shows stay its words.
    func testALinksNameCountsALabelledImageInside() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 40, "kind": "button", "handlers": ["press"], "props": ["testId": "row", "accessibilityRole": "link"]],
            ["op": "create", "id": 41, "kind": "view", "props": ["accessibilityRole": "img", "accessibilityLabel": "Signal"]],
            ["op": "create", "id": 42, "kind": "image", "props": ["accessibilityElementsHidden": "true"]],
            ["op": "create", "id": 43, "kind": "image", "props": ["accessibilityLabel": "WhatsApp"]],
            ["op": "create", "id": 44, "kind": "text", "props": ["text": "Ada"]],
            ["op": "create", "id": 45, "kind": "image"],
            ["op": "create", "id": 46, "kind": "image", "props": ["accessibilityLabel": "Hidden", "accessibilityElementsHidden": "true"]],
            ["op": "children", "id": 41, "ids": [42]],
            ["op": "children", "id": 40, "ids": [41, 43, 44, 45, 46]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 40]],
            ["op": "frame", "id": 40, "x": 0.0, "y": 210.0, "w": 400.0, "h": 60.0],
        ]))
        p.syncAccessibility()
        let row = try XCTUnwrap(p.views[40])
        XCTAssertEqual(row.accessibilityLabel, "Signal WhatsApp Ada")
        XCTAssertEqual(element(p.axElements(roots: [p.viewport]), "row")?["name"] as? String, "Signal WhatsApp Ada", "`tree --ax` reads the same name")
        XCTAssertEqual(row.drawnContent, "Ada", "its words are the text it shows")
    }

    func testElementsAreUIKitsAnswersJoinedToTheirViews() throws {
        guard hostedWindowScene() != nil else { throw missing("scene", "UIKit computes an element's accessibility frame only in a window a scene holds") }
        let p = try fixture()
        let ax = p.axElements(roots: [p.viewport])
        XCTAssertEqual(ax["source"] as? String, "uikit")
        XCTAssertEqual(ax["order"] as? String, "containment")
        let named = try XCTUnwrap(element(ax, "named"))
        XCTAssertEqual(named["role"] as? String, "button")
        XCTAssertEqual(named["name"] as? String, "Play")
        XCTAssertEqual(named["id"] as? UInt32, 2)
        XCTAssertEqual(named["via"] as? String, "self")
        XCTAssertEqual(named["interactive"] as? Bool, true)
        // UIKit was given no name for the bare button: the reply says so.
        XCTAssertEqual(element(ax, "bare")?["name"] as? String, "")
        // Frames are UIKit's to compute, and it does so only with its
        // accessibility runtime loaded; without it the reply says coverage
        // is incomplete, and why.
        let coverage = try XCTUnwrap(ax["coverage"] as? [String: Any])
        if Presenter.axRuntimeLoaded {
            let frame = try XCTUnwrap(named["frame"] as? [String: Any])
            XCTAssertEqual(frame["w"] as? Double, 100)
            XCTAssertEqual(frame["source"] as? String, "element")
            XCTAssertEqual(coverage["complete"] as? Bool, true)
        } else {
            XCTAssertEqual(coverage["complete"] as? Bool, false)
            XCTAssertEqual((coverage["excluded"] as? [[String: Any]])?.first?["root"] as? String, "process")
        }
    }

    func testHiddenSubtreesReturnWhenTheirExclusionsAreCleared() throws {
        let p = try fixture()
        let box = try XCTUnwrap(p.views[4])
        box.accessibilityElementsHidden = true
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"), "hidden from UIKit, so not exposed")
        let listed = try XCTUnwrap(element(p.axElements(roots: [p.viewport], excluded: true), "inside"))
        XCTAssertEqual(listed["excluded"] as? [String], ["elementsHidden"])
        // A negative through the walk: cleared after mount, the subtree is exposed again.
        box.accessibilityElementsHidden = false
        XCTAssertNotNil(element(p.axElements(roots: [p.viewport]), "inside"))
        // UIKit's settled snapshot omits a fully transparent subtree.
        box.alpha = 0
        let ax = p.axElements(roots: [p.viewport])
        XCTAssertNil(element(ax, "inside"))
        XCTAssertEqual((ax["coverage"] as? [String: Any])?["limits"] as? [String], ["reading-order"])
    }

    func testAnEmptyNativeContainerExcludesItsSubtreeUntilBothAxesHaveArea() throws {
        let p = try fixture()
        let holder = UIView(frame: CGRect(x: 0, y: 100, width: 400, height: 100))
        holder.addSubview(try XCTUnwrap(p.views[5]))
        p.viewport.addSubview(holder)
        for size in [CGSize(width: 400, height: 0), CGSize(width: 0, height: 100)] {
            holder.bounds.size = size
            XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"))
            let hidden = try XCTUnwrap(element(p.axElements(roots: [p.viewport], excluded: true), "inside"))
            XCTAssertEqual(hidden["excluded"] as? [String], ["emptyBounds"])
        }
        holder.bounds.size = CGSize(width: 1, height: 1)
        XCTAssertNotNil(element(p.axElements(roots: [p.viewport]), "inside"), "a point on both axes is enough")
    }

    /// UIKit's accessibility enters an empty view that tells it to ignore its frame, as SwiftUI's containers do.
    func testAnEmptyContainerThatHasUIKitIgnoreItsFrameKeepsItsSubtree() throws {
        let p = try fixture()
        let holder = InvalidFrameContainer(frame: CGRect(x: 0, y: 100, width: 0, height: 0))
        holder.addSubview(try XCTUnwrap(p.views[5]))
        p.viewport.addSubview(holder)
        holder.ignoresInvalidFrames = true
        XCTAssertNotNil(element(p.axElements(roots: [p.viewport]), "inside"))
        holder.clipsToBounds = true
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"), "an empty view that clips shows nothing under it")
        holder.clipsToBounds = false
        holder.ignoresInvalidFrames = false
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"), "an empty view that does not is out with its subtree")
    }

    func testAZeroScaleOrFullyTransparentContainerIsAbsentFromTheSettledTree() throws {
        let p = try fixture(), box = try XCTUnwrap(p.views[4])
        box.transform = CGAffineTransform(scaleX: 0, y: 0)
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"))
        XCTAssertEqual(element(p.axElements(roots: [p.viewport], excluded: true), "inside")?["excluded"] as? [String], ["emptyFrame"])
        box.transform = .identity
        box.alpha = 0
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"))
        XCTAssertEqual(element(p.axElements(roots: [p.viewport], excluded: true), "inside")?["excluded"] as? [String], ["transparent"])
        box.alpha = -0.01
        XCTAssertNil(element(p.axElements(roots: [p.viewport]), "inside"))
        XCTAssertEqual(element(p.axElements(roots: [p.viewport], excluded: true), "inside")?["excluded"] as? [String], ["transparent"])
        box.alpha = 0.001
        XCTAssertNotNil(element(p.axElements(roots: [p.viewport]), "inside"), "UIKit exposes even this faint subtree")
    }

    func testAModalViewHidesItsSiblingsAndALeakIsMarked() throws {
        let p = try fixture()
        // The box is modal: UIKit's rule hides its siblings (the two buttons),
        // so they are not exposed; an element beside the viewport leaks.
        let box = try XCTUnwrap(p.views[4])
        box.accessibilityViewIsModal = true
        // A plain element: a UIButton is one only with UIKit's accessibility runtime loaded.
        let outside = UIView()
        outside.isAccessibilityElement = true
        outside.accessibilityLabel = "Outside"
        outside.accessibilityTraits = .button
        outside.frame = CGRect(x: 0, y: 300, width: 100, height: 40)
        window.addSubview(outside)
        let ax = p.axElements(roots: [p.viewport, outside])
        let modal = try XCTUnwrap(ax["modal"] as? [String: Any])
        XCTAssertEqual(modal["present"] as? Bool, true)
        XCTAssertEqual(modal["id"] as? UInt32, 4)
        XCTAssertNil(element(ax, "named"), "a sibling of the modal view is hidden by UIKit's rule")
        XCTAssertNil(element(ax, "bare"))
        let listed = p.axElements(roots: [p.viewport, outside], excluded: true)
        XCTAssertEqual(element(listed, "named")?["excluded"] as? [String], ["modalSibling"])
        let leak = try XCTUnwrap(elements(ax).first { $0["name"] as? String == "Outside" })
        XCTAssertEqual(leak["outsideModal"] as? Bool, true)
        XCTAssertEqual(leak["via"] as? String, "none")
        XCTAssertEqual(element(ax, "inside")?["outsideModal"] as? Bool, false, "inside the modal view")
        // A modal view UIKit owns, which covers the window as a presentation's dimming view does, is reported, and its
        // sibling rule is not guessed.
        box.accessibilityViewIsModal = false
        let dimming = UIView(frame: p.viewport.bounds)
        dimming.accessibilityViewIsModal = true
        p.viewport.addSubview(dimming)
        let kit = p.axElements(roots: [p.viewport])
        XCTAssertNotNil(element(kit, "named"))
        let kitModal = try XCTUnwrap(kit["modal"] as? [String: Any])
        XCTAssertEqual(kitModal["present"] as? Bool, true)
        XCTAssertTrue(kitModal["id"] is NSNull, "a modal view that is no node of the session's")
        let limits = (kit["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertTrue(limits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true }, "the sibling rule is reported as not reproduced")
        XCTAssertEqual((kit["coverage"] as? [String: Any])?["complete"] as? Bool, false)
        // Scoped to a view beside the UIKit modal view: the gap still covers it.
        let scopedOutside = p.axElements(roots: [p.viewport], scope: [2])
        let outsideLimits = (scopedOutside["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertTrue(outsideLimits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true })
        XCTAssertEqual((scopedOutside["coverage"] as? [String: Any])?["complete"] as? Bool, false)
        // Scoped to a view inside a UIKit-owned modal container: its sibling-hiding gap does not cover it.
        let insideModal = NodeView(id: 90, kind: "button", presenter: p)
        insideModal.frame = CGRect(x: 10, y: 10, width: 80, height: 40)
        insideModal.applyProps(set: ["testId": "in-kit-modal", "accessibilityLabel": "Done"], clear: [])
        insideModal.handlers = ["press"]
        insideModal.isAccessibilityElement = true
        p.views[90] = insideModal
        dimming.addSubview(insideModal)
        let scopedInside = p.axElements(roots: [p.viewport], scope: [90])
        let insideLimits = (scopedInside["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertFalse(insideLimits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true })
        if Presenter.axRuntimeLoaded {
            XCTAssertEqual((scopedInside["coverage"] as? [String: Any])?["complete"] as? Bool, true)
        }
        // A UIKit-owned modal view that is the only child of a wrapper hides no sibling:
        // a named button elsewhere on the page is not covered by its gap.
        dimming.removeFromSuperview()
        let wrapper = UIView(frame: CGRect(x: 0, y: 200, width: 400, height: 100))
        let wrappedModal = UIView(frame: wrapper.bounds)
        wrappedModal.accessibilityViewIsModal = true
        wrapper.addSubview(wrappedModal)
        p.viewport.addSubview(wrapper)
        let outsideWrapper = p.axElements(roots: [p.viewport], scope: [2])
        let outsideWrapperLimits = (outsideWrapper["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertFalse(outsideWrapperLimits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true })
        XCTAssertEqual(element(outsideWrapper, "named")?["name"] as? String, "Play")
        if Presenter.axRuntimeLoaded {
            XCTAssertEqual((outsideWrapper["coverage"] as? [String: Any])?["complete"] as? Bool, true)
        }
        // A sibling inside the same wrapper is covered by the modal view's gap; the button outside is not.
        let siblingInWrapper = NodeView(id: 91, kind: "button", presenter: p)
        siblingInWrapper.frame = CGRect(x: 10, y: 10, width: 80, height: 40)
        siblingInWrapper.applyProps(set: ["testId": "wrapper-sibling", "accessibilityLabel": "Sibling"], clear: [])
        siblingInWrapper.handlers = ["press"]
        siblingInWrapper.isAccessibilityElement = true
        p.views[91] = siblingInWrapper
        wrapper.addSubview(siblingInWrapper)
        let scopedSibling = p.axElements(roots: [p.viewport], scope: [91])
        let siblingLimits = (scopedSibling["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertTrue(siblingLimits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true })
        XCTAssertEqual((scopedSibling["coverage"] as? [String: Any])?["complete"] as? Bool, false)
        let stillOutside = p.axElements(roots: [p.viewport], scope: [2])
        let stillOutsideLimits = (stillOutside["coverage"] as? [String: Any])?["excluded"] as? [[String: Any]] ?? []
        XCTAssertFalse(stillOutsideLimits.contains { ($0["reason"] as? String)?.hasPrefix("a modal view UIKit owns") == true })
    }

    /// `aria-modal` (LLP 1080.003) is the property UIKit's rule reads, only
    /// while the view is exposed: the walk then hides the box's siblings, and
    /// clearing it, `display: none` or an exit exposes them again.
    func testAriaModalIsUIKitsModalViewWhileExposed() throws {
        let p = try fixture()
        let box = try XCTUnwrap(p.views[4])
        let named = { self.element(p.axElements(roots: [p.viewport]), "named") }
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityModal": "true"]]]))
        XCTAssertTrue(box.accessibilityViewIsModal)
        XCTAssertEqual((p.axElements(roots: [p.viewport])["modal"] as? [String: Any])?["id"] as? UInt32, 4)
        XCTAssertNil(named(), "a sibling of the aria-modal view is hidden")
        XCTAssertNotNil(element(p.axElements(roots: [p.viewport]), "inside"))
        XCTAssertEqual(p.announcedModal?.id, 4)
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityModal": "false"]]]))
        XCTAssertFalse(box.accessibilityViewIsModal)
        XCTAssertNotNil(named())
        XCTAssertNil(p.announcedModal?.id, "VoiceOver goes back to the screen")
        // Shown and hidden by `display`, with the prop left true.
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityModal": "true"]]]))
        p.apply(wireBatch([["op": "style", "id": 4, "style": ["display": "none"]]]))
        XCTAssertFalse(box.accessibilityViewIsModal, "a modal that is not displayed hides nothing")
        XCTAssertNotNil(named())
        p.apply(wireBatch([["op": "style", "id": 4, "style": ["display": "flex"]]]))
        XCTAssertTrue(box.accessibilityViewIsModal)
        // Of two modal siblings only the front one is modal; UIKit would hide each from the other.
        p.apply(wireBatch([
            ["op": "create", "id": 6, "kind": "view", "props": ["testId": "front", "accessibilityModal": "true"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 6]],
            ["op": "frame", "id": 6, "x": 0.0, "y": 50.0, "w": 400.0, "h": 200.0],
        ]))
        let front = try XCTUnwrap(p.views[6])
        XCTAssertTrue(front.accessibilityViewIsModal)
        XCTAssertFalse(box.accessibilityViewIsModal)
        XCTAssertEqual(p.announcedModal?.id, 6)
        // A leaving modal hides nothing while it exits.
        p.apply(wireBatch([["op": "exit", "id": 6]]))
        XCTAssertFalse(front.accessibilityViewIsModal)
        XCTAssertTrue(box.accessibilityViewIsModal, "the one left is modal again, though the leaver still covers it")
        p.apply(wireBatch([["op": "props", "id": 4, "clear": ["accessibilityModal"]]]))
        XCTAssertFalse(box.accessibilityViewIsModal, "a cleared prop is not modal")
        XCTAssertNotNil(named())
        XCTAssertNil(p.announcedModal?.id)
    }

    /// A modal inside a branch another modal hides is not modal; an
    /// accessibility-hidden ancestor or a destroy ends modality; a sibling
    /// painted over the modal (a sheet's stack) does too (LLP 1080.003 D2).
    func testAriaModalFollowsTheHierarchyAndDestroy() throws {
        let p = try fixture()
        // A (the box, 4) and B (7) are sibling modals, B in front; C (8) is a newer modal inside A.
        p.apply(wireBatch([
            ["op": "props", "id": 4, "set": ["accessibilityModal": "true"]],
            ["op": "create", "id": 7, "kind": "view", "props": ["testId": "b", "accessibilityModal": "true"]],
            ["op": "create", "id": 8, "kind": "view", "props": ["testId": "c", "accessibilityModal": "true"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 7]],
            ["op": "children", "id": 4, "ids": [5, 8]],
            ["op": "frame", "id": 7, "x": 0.0, "y": 300.0, "w": 400.0, "h": 50.0],
            ["op": "frame", "id": 8, "x": 0.0, "y": 50.0, "w": 100.0, "h": 40.0],
        ]))
        let a = try XCTUnwrap(p.views[4]), b = try XCTUnwrap(p.views[7]), c = try XCTUnwrap(p.views[8])
        XCTAssertEqual([a.accessibilityViewIsModal, b.accessibilityViewIsModal, c.accessibilityViewIsModal], [false, true, false])
        XCTAssertEqual(p.announcedModal?.id, 7, "C is inside the branch B hides")
        // Destroying B makes A modal, and C inside it the innermost.
        p.apply(wireBatch([["op": "destroy", "id": 7], ["op": "children", "id": 1, "ids": [2, 3, 4]]]))
        XCTAssertEqual([a.accessibilityViewIsModal, c.accessibilityViewIsModal], [true, true])
        XCTAssertEqual(p.announcedModal?.id, 8)
        // An accessibility-hidden ancestor hides both.
        p.apply(wireBatch([["op": "props", "id": 1, "set": ["accessibilityElementsHidden": "true"]]]))
        XCTAssertEqual([a.accessibilityViewIsModal, c.accessibilityViewIsModal], [false, false])
        XCTAssertNil(p.announcedModal?.id)
        p.apply(wireBatch([["op": "props", "id": 1, "clear": ["accessibilityElementsHidden"]]]))
        XCTAssertEqual(p.announcedModal?.id, 8)
        // A visible sibling painted over A (as a sheet's stack is) ends its modality.
        let sheetController = UIViewController()
        let sheet: UIView = sheetController.view
        sheet.frame = a.frame
        a.superview?.addSubview(sheet)
        p.syncModal()
        XCTAssertEqual([a.accessibilityViewIsModal, c.accessibilityViewIsModal], [false, false], "C is under the covered A")
        XCTAssertNil(p.announcedModal?.id)
        sheet.removeFromSuperview()
        p.syncModal()
        XCTAssertEqual([a.accessibilityViewIsModal, c.accessibilityViewIsModal], [true, true])
        XCTAssertEqual(p.announcedModal?.id, 8)
    }

    func testOnlyAnOpaqueFullCoverDisqualifiesAnAuthoredModal() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "dialog", "accessibilityModal": "true"]],
            ["op": "create", "id": 12, "kind": "view", "props": ["testId": "cover"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 10, 12]],
            ["op": "frame", "id": 10, "x": 0.0, "y": 100.0, "w": 200.0, "h": 100.0],
            ["op": "frame", "id": 12, "x": 180.0, "y": 180.0, "w": 40.0, "h": 40.0],
        ]))
        let modal = try XCTUnwrap(p.views[10]), cover = try XCTUnwrap(p.views[12])
        XCTAssertTrue(modal.accessibilityViewIsModal, "an empty overlapping corner covers nothing")
        p.apply(wireBatch([["op": "frame", "id": 12, "x": 0.0, "y": 100.0, "w": 200.0, "h": 100.0]]))
        XCTAssertTrue(modal.accessibilityViewIsModal, "a full-size transparent sibling covers nothing")
        p.apply(wireBatch([["op": "style", "id": 12, "style": ["background_color": [0, 0, 0, 255], "visibility": "hidden"]]]))
        XCTAssertTrue(cover.cssVisibilityHidden)
        XCTAssertTrue(modal.accessibilityViewIsModal, "visibility:hidden is not a cover")
        p.apply(wireBatch([["op": "style", "id": 12, "style": ["background_color": [0, 0, 0, 255], "visibility": "visible"]]]))
        XCTAssertFalse(modal.accessibilityViewIsModal, "a fully opaque painted cover hides the dialog")
        p.apply(wireBatch([["op": "style", "id": 12, "style": ["background_color": [0, 0, 0, 128], "visibility": "visible"]]]))
        XCTAssertTrue(modal.accessibilityViewIsModal, "a translucent cover leaves the dialog exposed")
        p.apply(wireBatch([["op": "style", "id": 12, "style": ["background_color": [0, 0, 0, 255], "visibility": "visible"]]]))
        XCTAssertFalse(modal.accessibilityViewIsModal)
        p.apply(wireBatch([["op": "frame", "id": 12, "x": 180.0, "y": 180.0, "w": 40.0, "h": 40.0]]))
        XCTAssertTrue(modal.accessibilityViewIsModal, "a painted corner leaves the dialog exposed")
    }

    /// The post itself: once per change of the innermost modal, never for an
    /// unchanged batch, and once when the only modal is destroyed with no
    /// reference left to it (LLP 1080.003 D2).
    func testAriaModalPostsOncePerChangeAndOnDestroy() throws {
        var posts = 0
        let post = Presenter.postScreenChanged
        Presenter.postScreenChanged = { _ in posts += 1 }
        defer { Presenter.postScreenChanged = post }
        let p = try fixture()
        posts = 0
        p.apply(wireBatch([
            ["op": "create", "id": 9, "kind": "view", "props": ["testId": "dialog", "accessibilityModal": "true"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 9]],
            ["op": "frame", "id": 9, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
        ]))
        XCTAssertEqual(posts, 1, "VoiceOver moves into the dialog")
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["accessibilityLabel": "Pause"]]]))
        p.syncModal()
        XCTAssertEqual(posts, 1, "an unchanged modal is not announced again")
        weak var dialog = p.views[9]
        p.apply(wireBatch([["op": "destroy", "id": 9], ["op": "children", "id": 1, "ids": [2, 3, 4]]]))
        XCTAssertEqual(posts, 2, "and back out when it is destroyed")
        XCTAssertNil(p.announcedModal)
        _ = dialog
    }

    func testATargetScopesTheReplyAndTheWireRefusesWhatD1Refuses() throws {
        let p = try fixture()
        let box = try XCTUnwrap(p.views[4])
        _ = box
        // A projected element (a swipe cell, here a declared owner) lives
        // outside its view's subtree; the scope is the joined ids, so it stays.
        final class Projected: UIAccessibilityElement, InspectionOwned { var inspectionViewId: UInt32? { 5 } }
        let projected = Projected(accessibilityContainer: try XCTUnwrap(p.views[2]))
        projected.isAccessibilityElement = true
        projected.accessibilityLabel = "Projected"
        p.views[2]?.isAccessibilityElement = false
        p.views[2]?.accessibilityElements = [projected]
        let ax = p.axElements(roots: [p.viewport], scope: [4, 5])
        XCTAssertEqual(Set(elements(ax).compactMap { $0["name"] as? String }), ["Inside", "Projected"])
        XCTAssertNotNil(ax["ancestors"])
        let session = ExactApp.shared.makeSession(label: "ax-wire")
        defer { session.destroy() }
        let agent = Agent(session: session)
        XCTAssertNotNil(agent.accessibilityElementsTree(["op": "tree", "ax": true, "shallow": true])["error"])
        XCTAssertNotNil(agent.accessibilityElementsTree(["op": "tree", "ax": true, "limit": "5"])["error"])
        XCTAssertNotNil(agent.accessibilityElementsTree(["op": "tree", "ax": true, "limit": 2.5])["error"])
        XCTAssertNotNil(agent.accessibilityElementsTree(["op": "tree", "ax": true, "limit": 0])["error"])
        XCTAssertNotNil(agent.accessibilityElementsTree(["op": "tree", "ax": true, "target": "no-such-view"])["error"])
    }

    func testAWalkStopsEnumeratingAtItsBudget() throws {
        let p = try fixture()
        final class Many: UIView {
            var asked = 0
            override func accessibilityElementCount() -> Int { 100_000 }
            override func accessibilityElement(at index: Int) -> Any? {
                asked += 1
                let e = UIAccessibilityElement(accessibilityContainer: self); e.isAccessibilityElement = true; e.accessibilityLabel = "\(index)"; return e
            }
        }
        let many = Many(frame: CGRect(x: 0, y: 0, width: 100, height: 100))
        p.views[1]?.addSubview(many)
        let ax = p.axElements(roots: [p.viewport], limit: 1)
        XCTAssertLessThan(many.asked, 200, "enumeration is bounded by the visit budget, not the reported count")
        XCTAssertEqual((ax["truncated"] as? [String: Any])?["elements"] as? String, "unknown")
    }

    func testAnOwnedElementJoinsItsDeclaredViewAndASecureValueIsOmitted() throws {
        let p = try fixture()
        let box = try XCTUnwrap(p.views[4])
        final class Owned: UIAccessibilityElement, InspectionOwned { var inspectionViewId: UInt32? { 5 } }
        let owned = Owned(accessibilityContainer: box)
        owned.accessibilityLabel = "Declared"
        owned.isAccessibilityElement = true
        let paragraph = UIAccessibilityElement(accessibilityContainer: box)
        paragraph.accessibilityLabel = "Text"
        paragraph.isAccessibilityElement = true
        box.accessibilityElements = [paragraph, owned]
        let field = UITextField(frame: CGRect(x: 0, y: 50, width: 100, height: 30))
        field.isSecureTextEntry = true
        field.text = "hunter2"
        p.views[2]?.addSubview(field)
        let ax = p.axElements(roots: [p.viewport])
        let declared = try XCTUnwrap(elements(ax).first { $0["name"] as? String == "Declared" })
        XCTAssertEqual(declared["id"] as? UInt32, 5)
        XCTAssertEqual(declared["via"] as? String, "owner")
        let text = try XCTUnwrap(elements(ax).first { $0["name"] as? String == "Text" })
        XCTAssertEqual([text["id"] as? UInt32, text["via"] as? String] as [AnyHashable?], [4, "owner"])
        // The named button is an element, so UIKit never descends into it: the field is not walked there.
        p.views[2]?.isAccessibilityElement = false
        // A field is an element only with UIKit's accessibility runtime.
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit's accessibility runtime is not loaded") }
        let secure = try XCTUnwrap(elements(p.axElements(roots: [p.viewport])).first { $0["role"] as? String == "textbox" })
        XCTAssertNil(secure["value"])
        XCTAssertEqual((secure["states"] as? [String: Any])?["protected"] as? Bool, true)
    }

    /// A button with no name that shows only a symbol is named by it, as a
    /// `UIButton` with an SF Symbol image is ("Share"); one with words, or
    /// whose symbol is `aria-hidden`, is not.
    func testASymbolOnlyButtonIsNamedByItsSymbol() throws {
        guard Presenter.axRuntimeLoaded else { throw missing("accessibility", "UIKit names a symbol only with its accessibility runtime") }
        let p = try fixture()
        let symbol: [String: Any] = ["imageSource": "symbol:sf/square.and.arrow.up", "symbolName": "square.and.arrow.up"]
        p.apply(wireBatch([
            ["op": "create", "id": 30, "kind": "image", "props": symbol, "style": ["font_size": 17]],
            ["op": "create", "id": 31, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 32, "kind": "image", "props": symbol, "style": ["font_size": 17]],
            ["op": "create", "id": 33, "kind": "text", "props": ["text": "Send"]],
            ["op": "create", "id": 34, "kind": "button", "handlers": ["press"]],
            ["op": "create", "id": 35, "kind": "image", "props": symbol.merging(["accessibilityElementsHidden": "true"]) { a, _ in a }, "style": ["font_size": 17]],
            ["op": "children", "id": 3, "ids": [30]],
            ["op": "children", "id": 31, "ids": [32, 33]],
            ["op": "children", "id": 34, "ids": [35]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 31, 34]],
            ["op": "frame", "id": 31, "x": 0.0, "y": 210.0, "w": 100.0, "h": 40.0],
            ["op": "frame", "id": 34, "x": 0.0, "y": 260.0, "w": 40.0, "h": 40.0],
        ]))
        p.syncAccessibility()
        let share = try XCTUnwrap(UIImage(systemName: "square.and.arrow.up")?.accessibilityLabel)
        XCTAssertEqual(p.views[3]?.accessibilityLabel, share)
        XCTAssertEqual(p.views[31]?.accessibilityLabel, "Send")
        XCTAssertEqual(p.views[34]?.accessibilityLabel ?? "", "")
    }

    /// A box's extension view (LLP 1123 D13), hidden from accessibility, spends none of the walk's visits: a box whose
    /// plain children fill the visit budget exactly (`axElements`: five visits an element, and 64) is walked whole,
    /// before it extends and after.
    func testABoxsExtensionSpendsNoneOfTheBudget() throws {
        guard #available(iOS 26, *) else { throw XCTSkip("UIBackgroundExtensionView needs iOS 26") }
        let p = try fixture()
        let budget = 5 * 1 + 64, kids = (0..<(budget - 1)).map { 100 + $0 }
        p.apply(wireBatch([["op": "create", "id": 6, "kind": "view", "props": ["testId": "outer"]]]
            + kids.flatMap { id -> [[String: Any]] in
                [["op": "create", "id": id, "kind": "view", "props": ["testId": "plain-\(id)"]],
                 ["op": "frame", "id": id, "x": 0.0, "y": 0.0, "w": 10.0, "h": 10.0]]
            }
            + [["op": "children", "id": 6, "ids": kids], ["op": "children", "id": 1, "ids": [2, 3, 4, 6]],
               ["op": "frame", "id": 6, "x": 0.0, "y": 200.0, "w": 400.0, "h": 100.0]]))
        let box = try XCTUnwrap(p.views[6])
        XCTAssertNil(p.axElements(roots: [box], limit: 1)["truncated"], "the box and its children fill the visits")
        box.setExtension(UIEdgeInsets(top: 20, left: 0, bottom: 0, right: 0))
        XCTAssertNotNil(box.boxExtension)
        XCTAssertNil(p.axElements(roots: [box], limit: 1)["truncated"], "and the box's extension spends none")
    }

    func testACycleIsCutAndBudgetsBoundTheWalk() throws {
        let p = try fixture()
        let box = try XCTUnwrap(p.views[4])
        box.accessibilityElements = [box, p.views[5] as Any]
        let ax = p.axElements(roots: [p.viewport])
        XCTAssertEqual(ax["cycles"] as? Int, 1)
        let small = p.axElements(roots: [p.viewport], limit: 2)
        XCTAssertEqual(elements(small).count, 2)
        XCTAssertEqual((small["coverage"] as? [String: Any])?["complete"] as? Bool, false)
        XCTAssertNotNil(small["truncated"])
    }

    /// The native boundary (round 3): a 300 KB testId is cut before the
    /// element is budgeted, and a whole reply over 256 KB is cut, counted.
    func testTheNativeReplyIsBoundedAtTheBoundary() throws {
        let p = try fixture()
        p.views[2]?.props["testId"] = String(repeating: "t", count: 300_000)
        let ax = p.axElements(roots: [p.viewport])
        let named = try XCTUnwrap(elements(ax).first { $0["id"] as? UInt32 == 2 })
        XCTAssertLessThanOrEqual((named["testId"] as? String)?.count ?? 0, 200)
        let big: [[String: Any]] = (0..<3000).map { ["i": $0, "name": String(repeating: "é", count: 200)] }
        let bounded = Presenter.axBounded(["epoch": 1, "ax": ["elements": big, "coverage": ["complete": true], "truncated": ["elements": 0, "fields": 0]]])
        let data = try JSONSerialization.data(withJSONObject: bounded)
        XCTAssertLessThanOrEqual(data.count, 256 * 1024)
        let out = try XCTUnwrap(bounded["ax"] as? [String: Any])
        let kept = (out["elements"] as? [Any])?.count ?? 0
        XCTAssertEqual((out["truncated"] as? [String: Any])?["elements"] as? Int, 3000 - kept)
        XCTAssertEqual((out["coverage"] as? [String: Any])?["complete"] as? Bool, false)
        if #available(iOS 18, *) { XCTAssertTrue((ax["observes"] as? [String])?.contains("expanded") == true) }
        else { XCTAssertFalse((ax["observes"] as? [String])?.contains("expanded") == true) }
    }

    func testClearingExpandedResetsStatusEvenWhenRoleLeavesButton() throws {
        let p = try fixture()
        let view = try XCTUnwrap(p.views[4])
        p.apply(wireBatch([["op": "props", "id": 4, "set": [
            "accessibilityRole": "button", "accessibilityExpanded": "true", "accessibilityLabel": "Disclosure"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .expanded) }
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityRole": "img"], "clear": ["accessibilityExpanded"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .unsupported) }
        p.apply(wireBatch([["op": "props", "id": 4, "set": [
            "accessibilityRole": "button", "accessibilityExpanded": "false"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .collapsed) }
        p.apply(wireBatch([["op": "props", "id": 4, "clear": ["accessibilityExpanded"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .unsupported) }
    }

    func testChangingRoleToTreeitemPreservesAuthoredExpandedStatus() throws {
        let p = try fixture()
        let view = try XCTUnwrap(p.views[4])
        p.apply(wireBatch([["op": "props", "id": 4, "set": [
            "accessibilityRole": "button", "accessibilityExpanded": "true", "accessibilityLabel": "Folder"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .expanded) }
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityRole": "treeitem"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .expanded) }
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["accessibilityExpanded": "false"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .collapsed) }
        p.apply(wireBatch([["op": "props", "id": 4, "clear": ["accessibilityExpanded"]]]))
        if #available(iOS 18, *) { XCTAssertEqual(view.accessibilityExpandedStatus, .unsupported) }
    }

    func testMixedCheckedAndReadOnlyRangeOnIOS() throws {
        let p = try fixture()
        p.apply(wireBatch([
            ["op": "create", "id": 60, "kind": "button", "handlers": ["press"],
             "props": ["testId": "cb", "accessibilityRole": "checkbox", "accessibilityChecked": "mixed", "accessibilityLabel": "All"]],
            ["op": "create", "id": 61, "kind": "button", "handlers": ["press"],
             "props": ["testId": "sw", "accessibilityRole": "switch", "accessibilityChecked": "mixed", "accessibilityLabel": "Wifi"]],
            ["op": "create", "id": 62, "kind": "view",
             "props": ["testId": "sl", "accessibilityRole": "slider", "accessibilityValueNow": "50", "accessibilityValueMin": "0", "accessibilityValueMax": "100"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4, 60, 61, 62]],
            ["op": "frame", "id": 60, "x": 0.0, "y": 210.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 61, "x": 0.0, "y": 260.0, "w": 120.0, "h": 40.0],
            ["op": "frame", "id": 62, "x": 0.0, "y": 310.0, "w": 120.0, "h": 40.0],
        ]))
        let cb = try XCTUnwrap(p.views[60])
        XCTAssertTrue(cb.accessibilityTraits.contains(.toggleButton))
        XCTAssertEqual(cb.accessibilityValue, "2")
        p.apply(wireBatch([["op": "props", "id": 60, "set": ["accessibilityChecked": "true"]]]))
        XCTAssertEqual(cb.accessibilityValue, "1")

        let sw = try XCTUnwrap(p.views[61])
        XCTAssertEqual(sw.accessibilityValue, "0", "switch clamps mixed to 0")

        let sl = try XCTUnwrap(p.views[62])
        XCTAssertTrue(sl.accessibilityTraits.contains(.adjustable))
        p.apply(wireBatch([["op": "props", "id": 62, "set": ["accessibilityReadOnly": "true"]]]))
        XCTAssertFalse(sl.accessibilityTraits.contains(.adjustable))
        p.apply(wireBatch([["op": "props", "id": 62, "clear": ["accessibilityReadOnly"]]]))
        XCTAssertTrue(sl.accessibilityTraits.contains(.adjustable))
    }
}

private final class InvalidFrameContainer: UIView {
    var ignoresInvalidFrames = false
    @objc func _accessibilityOverridesInvalidFrames() -> Bool { ignoresInvalidFrames }
}

/// Each input's field has a `UITextField`'s traits: no adjustable trait for
/// a number input, as the Mac's fields offer a stepper's actions only on one
/// (`FieldAccessibilityOfferMacTests`).
final class FieldTraitsIOSTests: XCTestCase {
    func testEachInputsFieldHasAUITextFieldsTraits() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        let inputs: [(id: Int, props: [String: String])] = [
            (11, ["accessibilityLabel": "Plain"]),
            (12, ["type": "search", "accessibilityLabel": "Search"]),
            (13, ["accessibilityRole": "combobox", "accessibilityExpanded": "false", "accessibilityLabel": "Combo"]),
            (14, ["type": "number", "min": "0", "max": "10", "value": "3", "accessibilityLabel": "Number"]),
        ]
        var ops: [[String: Any]] = [["op": "create", "id": 1, "kind": "view"], ["op": "roots", "ids": [1]],
                                    ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0]]
        for (i, input) in inputs.enumerated() {
            ops.append(["op": "create", "id": input.id, "kind": "input", "handlers": ["input"], "props": input.props])
            ops.append(["op": "frame", "id": input.id, "x": 10.0, "y": 10.0 + Double(i) * 40, "w": 280.0, "h": 32.0])
        }
        ops.append(["op": "children", "id": 1, "ids": inputs.map(\.id)])
        p.apply(wireBatch(ops))
        p.syncAccessibility()
        let plain = UITextField().accessibilityTraits
        for input in inputs {
            let field = try XCTUnwrap(p.views[UInt32(input.id)]?.field, input.props["accessibilityLabel"]!)
            XCTAssertEqual(field.accessibilityTraits, plain, input.props["accessibilityLabel"]!)
        }
    }

    func testIncrementalLabelledByUpdatesOnTextRenameVisibilityAndInlineExit() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": ["accessibilityLabelledBy": "lbl"]],
            ["op": "create", "id": 3, "kind": "view"],
            ["op": "create", "id": 4, "kind": "text", "props": ["id": "lbl", "text": "First"]],
            ["op": "children", "id": 3, "ids": [4]],
            ["op": "children", "id": 1, "ids": [2, 3]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 100.0, "h": 30.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 40.0, "w": 200.0, "h": 30.0],
            ["op": "frame", "id": 4, "x": 0.0, "y": 0.0, "w": 200.0, "h": 30.0],
        ]))
        let carrier = try XCTUnwrap(p.views[2])
        XCTAssertEqual(carrier.accessibilityLabel, "First")
        // Target text update
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["text": "Second"]]]))
        XCTAssertEqual(carrier.accessibilityLabel, "Second")
        // Ancestor display:none then reset back to initial (omitted)
        p.apply(wireBatch([["op": "style", "id": 3, "style": ["display": "none"]]]))
        p.apply(wireBatch([["op": "style", "id": 3, "style": [:]]]))
        XCTAssertEqual(carrier.accessibilityLabel, "Second")
        // Target id renamed away and restored
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["id": "other"]]]))
        XCTAssertNil(carrier.accessibilityLabel)
        p.apply(wireBatch([["op": "props", "id": 4, "set": ["id": "lbl"]]]))
        XCTAssertEqual(carrier.accessibilityLabel, "Second")
        // Inline run id on a paragraph that starts exiting
        p.apply(wireBatch([
            ["op": "create", "id": 5, "kind": "text", "props": ["text": "Inline"]],
            ["op": "paragraph", "id": 5, "runs": [["id": 6, "parent": 5, "text": "Inline", "props": ["id": "inlbl"], "handlers": [], "style": [:]]]],
            ["op": "props", "id": 2, "set": ["accessibilityLabelledBy": "inlbl"]],
            ["op": "children", "id": 1, "ids": [2, 3, 5]],
            ["op": "frame", "id": 5, "x": 0.0, "y": 80.0, "w": 200.0, "h": 30.0],
        ]))
        XCTAssertEqual(carrier.accessibilityLabel, "Inline")
        p.apply(wireBatch([["op": "exit", "id": 5]]))
        XCTAssertNil(carrier.accessibilityLabel, "exiting paragraph's inline id clears labelledBy immediately")
    }

    func testRemovingRoleAtRuntimeClearsElementFlagTraitsAndValue() throws {
        let p = Presenter()
        let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))
        p.viewport.frame = window.bounds
        window.addSubview(p.viewport)
        window.makeKeyAndVisible()
        defer { window.isHidden = true }
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "props": [
                "accessibilityRole": "link",
                "accessibilitySelected": "true",
            ]],
            ["op": "create", "id": 3, "kind": "text", "props": ["text": "Child text"]],
            ["op": "children", "id": 2, "ids": [3]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
            ["op": "frame", "id": 3, "x": 0.0, "y": 0.0, "w": 200.0, "h": 40.0],
        ]))
        let box = try XCTUnwrap(p.views[2])
        let child = try XCTUnwrap(p.views[3])
        XCTAssertTrue(box.isAccessibilityElement)
        XCTAssertTrue(box.accessibilityTraits.contains(.link))
        XCTAssertTrue(box.accessibilityTraits.contains(.selected))

        // Clearing role="link" restores non-element container so children are reachable again.
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["accessibilityRole", "accessibilitySelected"]]]))
        XCTAssertFalse(box.isAccessibilityElement, "plain view must not hide its children after role removal")
        XCTAssertFalse(box.accessibilityTraits.contains(.link))
        XCTAssertFalse(box.accessibilityTraits.contains(.button))
        XCTAssertFalse(box.accessibilityTraits.contains(.selected))
        XCTAssertTrue(child.isAccessibilityElement)

        // Clearing role="switch" removes button/toggle traits and accessibilityValue.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["accessibilityRole": "switch", "accessibilityChecked": "true"], "clear": []]]))
        XCTAssertTrue(box.isAccessibilityElement)
        XCTAssertTrue(box.accessibilityTraits.contains(.button))
        XCTAssertTrue(box.accessibilityTraits.contains(.toggleButton))
        XCTAssertEqual(box.accessibilityValue, "1")
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["accessibilityRole", "accessibilityChecked"]]]))
        XCTAssertFalse(box.isAccessibilityElement)
        XCTAssertFalse(box.accessibilityTraits.contains(.button))
        XCTAssertFalse(box.accessibilityTraits.contains(.toggleButton))
        XCTAssertNil(box.accessibilityValue)

        // Clearing role="slider" removes element flag, adjustable trait and range value.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["accessibilityRole": "slider", "accessibilityValueNow": "40", "accessibilityValueMin": "0", "accessibilityValueMax": "100"], "clear": []]]))
        XCTAssertTrue(box.isAccessibilityElement)
        XCTAssertTrue(box.accessibilityTraits.contains(.adjustable))
        XCTAssertNotNil(box.accessibilityValue)
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["accessibilityRole", "accessibilityValueNow", "accessibilityValueMin", "accessibilityValueMax"]]]))
        XCTAssertFalse(box.isAccessibilityElement)
        XCTAssertFalse(box.accessibilityTraits.contains(.adjustable))
        XCTAssertNil(box.accessibilityValue)

        // Clearing role="img" removes element flag and image trait.
        p.apply(wireBatch([["op": "props", "id": 2, "set": ["accessibilityRole": "img", "accessibilityLabel": "Chart"], "clear": []]]))
        XCTAssertTrue(box.isAccessibilityElement)
        XCTAssertTrue(box.accessibilityTraits.contains(.image))
        p.apply(wireBatch([["op": "props", "id": 2, "set": [:], "clear": ["accessibilityRole", "accessibilityLabel"]]]))
        XCTAssertFalse(box.isAccessibilityElement)
        XCTAssertFalse(box.accessibilityTraits.contains(.image))
    }

    func testOpaqueFixedOverlayInFixedHolderDisqualifiesCoveredModal() throws {
        let p = Presenter()
        let frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        let window = UIWindow(frame: frame)
        let mount = UIView(frame: frame)
        window.addSubview(mount)
        for view in [p.viewport, p.fixedOverlay.viewportHolder] { view.frame = frame; mount.addSubview(view) }
        window.makeKeyAndVisible()
        defer { window.isHidden = true }

        let opaque: [String: Any] = ["background_color": [0, 0, 0, 255]]
        let translucent: [String: Any] = ["background_color": [0, 0, 0, 128]]
        // 1. Rank-0 block holder over a modal dialog inside a scrolled route.
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view"],
            ["op": "create", "id": 2, "kind": "view", "style": ["overflow_y": "scroll"]],
            ["op": "create", "id": 10, "kind": "view", "props": ["accessibilityRole": "dialog", "accessibilityModal": "true"]],
            ["op": "create", "id": 11, "kind": "view", "props": ["fixedHost": "block:2:2"], "style": translucent],
            ["op": "children", "id": 2, "ids": [10, 11]],
            ["op": "children", "id": 1, "ids": [2]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
            ["op": "frame", "id": 2, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "content", "id": 2, "w": 300.0, "h": 600.0],
            ["op": "frame", "id": 10, "x": 20.0, "y": 20.0, "w": 200.0, "h": 120.0],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
        ]))
        let modal = try XCTUnwrap(p.views[10])
        XCTAssertTrue(modal.accessibilityViewIsModal, "translucent fixed cover leaves dialog modal")
        p.apply(wireBatch([["op": "style", "id": 11, "style": opaque]]))
        XCTAssertFalse(modal.accessibilityViewIsModal, "opaque block-holder fixed cover disqualifies scrolled-route modal")
        p.apply(wireBatch([["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 80.0, "h": 80.0]]))
        XCTAssertTrue(modal.accessibilityViewIsModal, "partial fixed cover leaves dialog modal")

        // 2. CSS containing-block (`cb:`) holder covering the dialog.
        p.apply(wireBatch([
            ["op": "props", "id": 11, "set": ["fixedHost": "cb:2:2"]],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
        ]))
        XCTAssertFalse(modal.accessibilityViewIsModal, "opaque cb-holder fixed cover disqualifies modal")

        // 3. `viewportHolder` covering the dialog, and restoring modal when hidden.
        p.apply(wireBatch([
            ["op": "props", "id": 11, "set": ["fixedHost": "viewport:2"]],
            ["op": "frame", "id": 11, "x": 0.0, "y": 0.0, "w": 400.0, "h": 400.0],
        ]))
        XCTAssertFalse(modal.accessibilityViewIsModal, "opaque viewportHolder fixed cover disqualifies modal")
        p.apply(wireBatch([["op": "style", "id": 11, "style": ["background_color": [0, 0, 0, 255], "visibility": "hidden"]]]))
        XCTAssertTrue(modal.accessibilityViewIsModal, "hidden viewportHolder fixed cover restores modal")

        // 4. Rank-1 modal dialog under a ranked block holder (holder zPosition > dialog zPosition).
        p.apply(wireBatch([
            ["op": "create", "id": 20, "kind": "view"],
            ["op": "create", "id": 21, "kind": "view", "props": ["accessibilityRole": "dialog", "accessibilityModal": "true"]],
            ["op": "create", "id": 22, "kind": "view", "props": ["fixedHost": "block:20:20"], "style": opaque],
            ["op": "children", "id": 20, "ids": [21, 22]],
            ["op": "children", "id": 1, "ids": [20]],
            ["op": "frame", "id": 20, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "frame", "id": 21, "x": 20.0, "y": 20.0, "w": 200.0, "h": 120.0],
            ["op": "frame", "id": 22, "x": 0.0, "y": 0.0, "w": 300.0, "h": 300.0],
            ["op": "rank", "ranks": [[21, 1], [22, 10]]],
        ]))
        let rankedModal = try XCTUnwrap(p.views[21])
        let rankedHolder = try XCTUnwrap(p.views[22]?.superview as? FixedHolder)
        XCTAssertGreaterThan(rankedHolder.layer.zPosition, rankedModal.layer.zPosition)
        XCTAssertFalse(rankedModal.accessibilityViewIsModal, "ranked block holder above rank-1 dialog disqualifies modal")
        // Raising the dialog above the ranked holder restores its modal flag.
        p.apply(wireBatch([["op": "rank", "ranks": [[21, 20], [22, 10]]]]))
        XCTAssertTrue(rankedModal.accessibilityViewIsModal, "dialog ranked above block holder stays modal")
    }
}
#endif
