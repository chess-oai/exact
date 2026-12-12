// iOS SVG shape `focus`, `blur`, `tabindex`, `focus(id)`, `blur(id)`,
// Enter/Space `press=` activation, shape-following focus ring rendering, and
// per-shape UIAccessibilityElement support (LLP 1055.000 D17).
#if os(iOS)
import QuartzCore
import UIKit
import XCTest
@testable import ExactCore
@testable import ExactKit
@testable import ExactSvg

final class SvgFocusIOSTests: XCTestCase {
    private var window: UIWindow!
    private let identity: [Double] = [1, 0, 0, 1, 0, 0]

    override func setUp() {
        super.setUp()
        ExactSvg.install()
    }

    override func tearDown() {
        window?.isHidden = true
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
        els.append(shape([
            "id": 104, "n": 104, "eid": "first-pos", "tid": "first-pos",
            "f": [139.0, 92.0, 246.0, 255.0],
            "p": poly([(110, 60), (150, 60), (150, 100), (110, 100)]),
            "h": 1, "fc": 1, "blh": 1, "ti": 2,
        ]))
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
        let p = Presenter()
        window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 260))
        let vc = UIViewController()
        vc.view.frame = window.bounds
        p.viewport.frame = window.bounds
        vc.view.addSubview(p.viewport)
        window.rootViewController = vc
        window.makeKeyAndVisible()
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
        return (p, p.views[3]!)
    }

    private func renderLayer(_ layer: CALayer, width: Int, height: Int) -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let cs = CGColorSpaceCreateDeviceRGB()
        let ctx = CGContext(
            data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
            space: cs, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
        )!
        // Match UIKit top-left coordinates (row 0 = y 0).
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

    func testTabOrderFocusBlurCommandsAndDynamicUpdates() throws {
        let (p, svg) = mount()
        var events: [String] = []
        p.onFocus = { events.append("F:\($0)") }
        p.onBlur = { events.append("B:\($0)") }
        p.onFocusEvent = { _, kind, name, _, _ in events.append("\(kind):\(name)") }

        // Forward Tab visits: first-pos (104, tabindex=2), before (2), tri-a (101), dyn (103), lbl (105), after (4).
        // tri-b (102, tabindex=-1) is skipped.
        let expected: [UInt32] = [104, 2, 101, 103, 105, 4]
        var visited: [UInt32] = []
        for _ in expected {
            XCTAssertTrue(p.moveFocus(backward: false))
            let cur = p.focusedSvgElement()?.keyView.id ?? p.focusedNode?.id ?? 0
            visited.append(cur)
        }
        XCTAssertEqual(visited, expected)

        // Shift-Tab steps backward from after (4) -> lbl (105) -> dyn (103) -> tri-a (101).
        XCTAssertTrue(p.moveFocus(backward: true))
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 105)
        XCTAssertTrue(p.moveFocus(backward: true))
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 103)
        XCTAssertTrue(p.moveFocus(backward: true))
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 101)
        XCTAssertTrue(events.contains("F:101"))
        XCTAssertTrue(events.contains("focusin:tri-a"))

        // Programmatic `focus("tri-b")` reaches tabindex=-1 shape; `blur("tri-a")` ignores mismatch; `blur("tri-b")` drops it.
        p.focusElement(["tri-b"])
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 102)
        XCTAssertTrue(events.contains("F:102"))
        // Tab from focused tabindex=-1 `tri-b` advances to the next stop in tree order (`dyn`, 103).
        XCTAssertTrue(p.moveFocus(backward: false))
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 103)

        p.blurElement(["tri-a"])
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 103, "blur(other) must keep dyn focused")
        p.blurElement(["dyn"])
        XCTAssertNil(p.focusedSvgElement(), "blur(dyn) must drop focus")
        XCTAssertTrue(events.contains("B:103"))

        // Bare `blur()` drops focus on an SVG shape too.
        p.focusElement(["tri-a"])
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 101)
        p.blurElement([])
        XCTAssertNil(p.focusedSvgElement())
        XCTAssertTrue(events.contains("B:101"))

        // Dynamic tabindex=-1 skips `dyn` in Tab order; removing `dyn` drops its focus cleanly.
        p.focusElement(["dyn"])
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 103)
        p.apply(wireBatch([["op": "svg", "id": 3, "scene": scene(dynTab: -1, includeDyn: true)]]))
        p.focusElement(["tri-a"])
        XCTAssertTrue(p.moveFocus(backward: false))
        XCTAssertEqual(p.focusedSvgElement()?.keyView.id, 105, "dyn with tabindex=-1 must be skipped by Tab")

        p.focusElement(["dyn"])
        p.apply(wireBatch([["op": "svg", "id": 3, "scene": scene(dynTab: 0, includeDyn: false)]]))
        XCTAssertNil(p.focusedSvgElement())
        XCTAssertNil(svg.extras?.svgKeyViews[103])
    }

    func testShapeFollowingFocusRingDistinguishesOverlappingTrianglesSharingOneBoundingBox() throws {
        let (p, svg) = mount()
        let baseline = renderLayer(svg.layer, width: 160, height: 120)

        p.focusElement(["tri-a"])
        XCTAssertTrue(svg.layer.sublayers?.contains(where: { $0.name == "exact-svg-focus" }) == true, "focus ring overlay must mount on svg layer")
        let pixA = renderLayer(svg.layer, width: 160, height: 120)

        p.focusElement(["tri-b"])
        let pixB = renderLayer(svg.layer, width: 160, height: 120)

        let aTop = diffPixels(baseline, pixA, width: 160, xs: 35..<55, ys: 8..<13)
        let bTop = diffPixels(baseline, pixB, width: 160, xs: 35..<55, ys: 8..<13)
        let aBot = diffPixels(baseline, pixA, width: 160, xs: 35..<55, ys: 88..<93)
        let bBot = diffPixels(baseline, pixB, width: 160, xs: 35..<55, ys: 88..<93)
        XCTAssertGreaterThan(aTop, 15, "tri-a focus ring should paint top edge")
        XCTAssertEqual(bTop, 0, "tri-b focus ring must not paint tri-a's top edge")
        XCTAssertGreaterThan(bBot, 15, "tri-b focus ring should paint bottom edge")
        XCTAssertEqual(aBot, 0, "tri-a focus ring must not paint tri-b's bottom edge")

        p.blurElement([])
        let afterBlur = renderLayer(svg.layer, width: 160, height: 120)
        XCTAssertEqual(diffPixels(baseline, afterBlur, width: 160, xs: 0..<160, ys: 0..<120), 0)
    }

    func testPerShapeAccessibilityElementsExposeTraitsFramesLabelsAndActivate() throws {
        let (p, svg) = mount()
        var pressed: [UInt32] = []
        p.onPress = { pressed.append($0) }

        XCTAssertFalse(svg.isAccessibilityElement, "svg with interactive shapes must expose child elements")
        let children = try XCTUnwrap(svg.accessibilityElements as? [UIAccessibilityElement])
        XCTAssertEqual(children.map(\.accessibilityIdentifier), ["tri-a", "tri-b", "dyn", "first-pos", "lbl"])

        let triA = children[0]
        let dyn = children[2]
        let lbl = children[4]
        XCTAssertEqual(triA.accessibilityTraits, .button)
        XCTAssertEqual(dyn.accessibilityTraits, .none)
        XCTAssertEqual(lbl.accessibilityTraits, .staticText)
        XCTAssertEqual(lbl.accessibilityLabel, "Slice")

        for child in children {
            let frame = child.accessibilityFrameInContainerSpace
            XCTAssertGreaterThan(frame.width, 0, "non-empty width for \(child.accessibilityIdentifier ?? "")")
            XCTAssertGreaterThan(frame.height, 0, "non-empty height for \(child.accessibilityIdentifier ?? "")")
        }

        XCTAssertTrue(triA.accessibilityActivate())
        XCTAssertFalse(dyn.accessibilityActivate())
        XCTAssertEqual(pressed, [101])
    }
}
#endif
