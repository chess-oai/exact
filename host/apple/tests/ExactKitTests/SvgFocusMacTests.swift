// macOS SVG shape `focus`, `blur`, `tabindex`, `focus(id)`, `blur(id)`,
// Enter/Space `press=` activation, shape-following focus ring rendering, and
// per-shape NSAccessibilityElement support (LLP 1055.000 D17).
#if os(macOS)
import AppKit
import QuartzCore
import XCTest
@testable import ExactCore
@testable import ExactKit
@testable import ExactSvg

final class SvgFocusMacTests: XCTestCase {
    private var window: NSWindow!
    private let identity: [Double] = [1, 0, 0, 1, 0, 0]

    override func setUp() {
        super.setUp()
        ExactSvg.install()
    }

    override func tearDown() {
        window?.close()
        window = nil
        super.tearDown()
    }

    private func poly(_ pts: [(Double, Double)]) -> [Double] {
        var out: [Double] = []
        for (i, p) in pts.enumerated() {
            out += [i == 0 ? 0 : 1, p.0, p.1]
        }
        out.append(3)
        return out
    }

    private func shape(_ props: [String: Any]) -> [String: Any] {
        var base: [String: Any] = [
            "o": 1.0, "f": [37.0, 99.0, 235.0, 255.0], "s": NSNull(),
            "w": 0.0, "cap": 0.0, "join": 0.0, "ml": 4.0, "rule": 0.0,
            "dash": [] as [Double], "ph": 0.0, "a": [] as [Any],
        ]
        for (k, v) in props { base[k] = v }
        return base
    }

    private func scene(dynTab: Int = 0, includeDyn: Bool = true) -> [String: Any] {
        // Two overlapping triangles sharing one bounding box [10..90, 10..90]:
        // tri-a (id 101) covers top-right, tri-b (id 102) covers bottom-left (tabindex=-1).
        var els: [[String: Any]] = [
            shape([
                "id": 101, "n": 101, "eid": "tri-a", "tid": "tri-a",
                "p": poly([(10, 10), (90, 10), (90, 90)]),
                "h": 1, "fc": 1, "blh": 1, "ti": 0,
            ]),
            shape([
                "id": 102, "n": 102, "eid": "tri-b", "tid": "tri-b",
                "f": [22.0, 163.0, 74.0, 255.0],
                "p": poly([(10, 10), (10, 90), (90, 90)]),
                "h": 1, "fc": 1, "blh": 1, "ti": -1,
            ]),
        ]
        if includeDyn {
            els.append(shape([
                "id": 103, "n": 103, "eid": "dyn", "tid": "dyn",
                "f": [245.0, 158.0, 11.0, 255.0],
                "p": poly([(110, 10), (150, 10), (150, 50), (110, 50)]),
                "fc": 1, "blh": 1, "ti": dynTab,
            ]))
        }
        // Positive tabindex=2 shape (must come before tabindex=0 stops in Tab order).
        els.append(shape([
            "id": 104, "n": 104, "eid": "first-pos", "tid": "first-pos",
            "f": [139.0, 92.0, 246.0, 255.0],
            "p": poly([(110, 60), (150, 60), (150, 100), (110, 100)]),
            "h": 1, "fc": 1, "blh": 1, "ti": 2,
        ]))
        // SVG text element with accessible label.
        els.append([
            "id": 105, "n": 105, "eid": "lbl", "tid": "lbl", "o": 1.0,
            "fc": 1, "blh": 1, "ti": 0, "lb": "Slice", "a": [] as [Any],
            "tx": [[
                "x": 10.0, "y": 112.0, "an": 0.0, "bl": 0.0,
                "runs": [[
                    "t": "Slice", "dx": 0.0, "dy": 0.0, "fs": 14.0, "fw": 400.0, "ff": 0.0, "it": 0.0, "ls": 0.0,
                    "f": [17.0, 17.0, 17.0, 255.0], "s": NSNull(), "w": 0.0, "cap": 0.0, "join": 0.0, "ml": 4.0,
                ]],
            ]],
        ])
        return ["box": [0.0, 0.0, 160.0, 120.0], "t": identity, "clip": 1, "els": els]
    }

    private func mount(dynTab: Int = 0) -> (Presenter, NodeView) {
        _ = NSApplication.shared
        let p = Presenter()
        window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 320, height: 260), styleMask: [.titled], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.autorecalculatesKeyViewLoop = false
        window.contentView = p.viewport
        p.apply(wireBatch([
            ["op": "create", "id": 1, "kind": "view", "handlers": ["focusin", "focusout"]],
            ["op": "create", "id": 2, "kind": "button", "props": ["id": "before", "tabIndex": "0"], "handlers": ["press"]],
            ["op": "create", "id": 3, "kind": "svg", "props": ["id": "chart", "accessibilityLabel": "Chart", "accessibilityRole": "img"]],
            ["op": "create", "id": 4, "kind": "button", "props": ["id": "after", "tabIndex": "0"], "handlers": ["press"]],
            ["op": "children", "id": 1, "ids": [2, 3, 4]],
            ["op": "roots", "ids": [1]],
            ["op": "frame", "id": 1, "x": 0.0, "y": 0.0, "w": 320.0, "h": 260.0],
            ["op": "frame", "id": 2, "x": 10.0, "y": 10.0, "w": 80.0, "h": 28.0],
            ["op": "frame", "id": 3, "x": 10.0, "y": 50.0, "w": 160.0, "h": 120.0],
            ["op": "frame", "id": 4, "x": 10.0, "y": 180.0, "w": 80.0, "h": 28.0],
            ["op": "svg", "id": 3, "scene": scene(dynTab: dynTab)],
        ]))
        p.flushKeyViewLoop()
        return (p, p.views[3]!)
    }

    private func sendKey(_ view: NSResponder, key: String, code: UInt16, shift: Bool = false) throws {
        let chars = (code == 48 && shift) ? "\u{19}" : key
        let event = try XCTUnwrap(NSEvent.keyEvent(
            with: .keyDown, location: .zero, modifierFlags: shift ? .shift : [],
            timestamp: 0, windowNumber: window.windowNumber, context: nil,
            characters: chars, charactersIgnoringModifiers: chars, isARepeat: false, keyCode: code
        ))
        view.keyDown(with: event)
    }

    private func renderLayer(_ layer: CALayer, width: Int, height: Int) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let cs = CGColorSpaceCreateDeviceRGB()
        let ctx = CGContext(
            data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )!
        // Match flipped NSView coordinates (origin at top-left).
        ctx.translateBy(x: 0, y: CGFloat(height))
        ctx.scaleBy(x: 1, y: -1)
        layer.render(in: ctx)
        return bytes
    }

    private func diffPixels(_ a: [UInt8], _ b: [UInt8], width: Int, xs: Range<Int>, ys: Range<Int>) -> Int {
        var count = 0
        for y in ys {
            for x in xs {
                let i = (y * width + x) * 4
                if a[i] != b[i] || a[i + 1] != b[i + 1] || a[i + 2] != b[i + 2] || a[i + 3] != b[i + 3] {
                    count += 1
                }
            }
        }
        return count
    }

    func testTabOrderFocusBlurCommandsAndKeyboardPress() throws {
        keyboardNavigation(true)
        let (p, svg) = mount()
        var events: [String] = []
        p.onFocus = { events.append("F:\($0)") }
        p.onBlur = { events.append("B:\($0)") }
        p.onPress = { events.append("P:\($0)") }
        p.onFocusEvent = { _, kind, name, _, _ in events.append("\(kind):\(name)") }

        // Tab loop visits positive tabindex (104) first, then tree-order stops: before (2), tri-a (101), dyn (103), lbl (105), after (4).
        // tri-b (102, tabindex=-1) is skipped by Tab.
        var visited: [UInt32] = []
        var cur = p.viewport.nextValidKeyView
        while let v = cur {
            let id = (v as? SvgKeyView)?.id ?? p.keyTarget(v)?.id ?? 0
            if visited.contains(id) { break }
            visited.append(id)
            cur = v.nextValidKeyView
        }
        XCTAssertEqual(visited, [104, 2, 101, 103, 105, 4])

        // Move focus to tri-a via key-view loop and verify Enter and Space activate `press=`.
        let triA = try XCTUnwrap(svg.svgKeyView(for: 101))
        XCTAssertTrue(window.makeFirstResponder(triA))
        XCTAssertTrue(window.firstResponder === triA)
        try sendKey(triA, key: "\r", code: 36)
        try sendKey(triA, key: " ", code: 49)
        XCTAssertTrue(events.contains("F:101"))
        XCTAssertTrue(events.contains("focusin:tri-a"))
        XCTAssertEqual(events.filter { $0 == "P:101" }.count, 2)

        // Programmatic `focus("tri-b")` reaches tabindex=-1 shape; Space presses it; `blur("tri-a")` ignores mismatch; `blur("tri-b")` clears it.
        p.focusElement(["tri-b"])
        let triB = try XCTUnwrap(svg.svgKeyView(for: 102))
        XCTAssertTrue(window.firstResponder === triB)
        try sendKey(triB, key: " ", code: 49)
        XCTAssertTrue(events.contains("B:101"))
        XCTAssertTrue(events.contains("F:102"))
        XCTAssertTrue(events.contains("P:102"))

        p.blurElement(["tri-a"])
        XCTAssertTrue(window.firstResponder === triB, "blur(other) must leave tri-b focused")
        p.blurElement(["tri-b"])
        XCTAssertFalse(window.firstResponder === triB, "blur(tri-b) must drop focus")
        XCTAssertTrue(events.contains("B:102"))

        // Non-pressable shape (`dyn`, 103) does not fire press on Enter/Space.
        p.focusElement(["dyn"])
        let dyn = try XCTUnwrap(svg.svgKeyView(for: 103))
        XCTAssertTrue(window.firstResponder === dyn)
        try sendKey(dyn, key: "\r", code: 36)
        try sendKey(dyn, key: " ", code: 49)
        XCTAssertFalse(events.contains("P:103"))

        // Dynamic tabindex=-1 removes `dyn` from Tab order; removing `dyn` from the scene drops focus cleanly.
        p.apply(wireBatch([["op": "svg", "id": 3, "scene": scene(dynTab: -1, includeDyn: true)]]))
        p.flushKeyViewLoop()
        XCTAssertFalse(dyn.canBecomeKeyView)

        p.apply(wireBatch([["op": "svg", "id": 3, "scene": scene(dynTab: 0, includeDyn: false)]]))
        XCTAssertFalse(window.firstResponder === dyn)
        XCTAssertNil(svg.svgKeyViews[103])
    }

    func testShapeFollowingFocusRingDistinguishesOverlappingTrianglesSharingOneBoundingBox() throws {
        let (p, svg) = mount()
        let layer = try XCTUnwrap(svg.layer)
        let baseline = renderLayer(layer, width: 160, height: 120)

        // Focus tri-a (top-right triangle): paints ring along top edge (y=10, x=35..55), NOT bottom edge (y=90, x=35..55).
        p.focusElement(["tri-a"])
        let pixA = renderLayer(layer, width: 160, height: 120)

        // Focus tri-b (bottom-left triangle): paints ring along bottom edge, NOT top edge.
        p.focusElement(["tri-b"])
        let pixB = renderLayer(layer, width: 160, height: 120)

        let aTop = diffPixels(baseline, pixA, width: 160, xs: 35..<55, ys: 8..<13)
        let bTop = diffPixels(baseline, pixB, width: 160, xs: 35..<55, ys: 8..<13)
        let aBot = diffPixels(baseline, pixA, width: 160, xs: 35..<55, ys: 88..<93)
        let bBot = diffPixels(baseline, pixB, width: 160, xs: 35..<55, ys: 88..<93)
        XCTAssertGreaterThan(aTop, 15, "tri-a focus ring should paint top edge")
        XCTAssertEqual(bTop, 0, "tri-b focus ring must not paint tri-a's top edge")
        XCTAssertGreaterThan(bBot, 15, "tri-b focus ring should paint bottom edge")
        XCTAssertEqual(aBot, 0, "tri-a focus ring must not paint tri-b's bottom edge")

        // Blur removes the focus ring completely.
        p.blurElement([])
        let afterBlur = renderLayer(layer, width: 160, height: 120)
        XCTAssertEqual(diffPixels(baseline, afterBlur, width: 160, xs: 0..<160, ys: 0..<120), 0)
    }

    func testPerShapeAccessibilityElementsExposeRolesFramesFocusAndPress() throws {
        let (p, svg) = mount()
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        XCTAssertEqual(svg.accessibilityRole(), .group, "named svg with interactive shapes becomes a group container")
        let children = try XCTUnwrap(svg.accessibilityChildren() as? [NSAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityIdentifier() }, ["tri-a", "tri-b", "dyn", "first-pos", "lbl"])

        let triA = children[0]
        let dyn = children[2]
        let lbl = children[4]
        XCTAssertEqual(triA.accessibilityRole(), .button)
        XCTAssertEqual(dyn.accessibilityRole(), .group)
        XCTAssertEqual(lbl.accessibilityRole(), .staticText)
        XCTAssertEqual(lbl.accessibilityLabel(), "Slice")

        for child in children {
            let frame = child.accessibilityFrame()
            XCTAssertGreaterThan(frame.width, 0, "non-empty width for \(child.accessibilityIdentifier() ?? "")")
            XCTAssertGreaterThan(frame.height, 0, "non-empty height for \(child.accessibilityIdentifier() ?? "")")
        }

        // Accessibility press activates pressable shapes and refuses non-pressable shapes.
        XCTAssertTrue(triA.accessibilityPerformPress())
        XCTAssertFalse(dyn.accessibilityPerformPress())
        XCTAssertEqual(pressed, [101])

        // Accessibility focus drives first responder and reports focused state.
        triA.setAccessibilityFocused(true)
        XCTAssertTrue(triA.isAccessibilityFocused())
        XCTAssertFalse(dyn.isAccessibilityFocused())
        triA.setAccessibilityFocused(false)
        XCTAssertFalse(triA.isAccessibilityFocused())
    }
}
#endif
